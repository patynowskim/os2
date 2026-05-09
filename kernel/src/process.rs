use alloc::vec::Vec;
use alloc::collections::VecDeque;
use core::sync::atomic::{AtomicUsize, Ordering};
use x86_64::registers::control::Cr3;
use x86_64::structures::paging::{PageTable, PhysFrame};
use spin::Mutex;
use lazy_static::lazy_static;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessState {
    Ready,
    Running,
    Blocked,
    Terminated,
}

#[derive(Debug, Clone)]
#[repr(C)]
pub struct TrapFrame {
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

impl Default for TrapFrame {
    fn default() -> Self {
        Self {
            rax: 0, rbx: 0, rcx: 0, rdx: 0,
            rsi: 0, rdi: 0, rbp: 0, r8: 0,
            r9: 0, r10: 0, r11: 0, r12: 0,
            r13: 0, r14: 0, r15: 0, rip: 0,
            cs: 0, rflags: 0, rsp: 0, ss: 0,
        }
    }
}

pub struct Process {
    pub id: usize,
    pub state: ProcessState,
    pub trap_frame: TrapFrame,
    pub page_table: PhysFrame,
    pub kernel_stack_top: u64,
    pub ipc_queue: VecDeque<Vec<u8>>,
}

static NEXT_PID: AtomicUsize = AtomicUsize::new(1);

impl Process {
    pub fn new(rip: u64, rsp: u64, page_table: PhysFrame) -> Self {
        let mut trap_frame = TrapFrame::default();
        trap_frame.rip = rip;
        trap_frame.rsp = rsp;
        trap_frame.cs = crate::arch::gdt::GDT.1.user_code_selector.0 as u64;
        trap_frame.ss = crate::arch::gdt::GDT.1.user_data_selector.0 as u64;
        trap_frame.rflags = 0x202; // IF flag enabled

        Self {
            id: NEXT_PID.fetch_add(1, Ordering::SeqCst),
            state: ProcessState::Ready,
            trap_frame,
            page_table,
            kernel_stack_top: 0, // Set later if required
            ipc_queue: VecDeque::new(),
        }
    }
}

lazy_static! {
    pub static ref SCHEDULER: Mutex<Scheduler> = Mutex::new(Scheduler::new());
}

pub struct Scheduler {
    pub processes: VecDeque<Process>,
    pub current_process: Option<Process>,
}

impl Scheduler {
    pub fn new() -> Self {
        Self {
            processes: VecDeque::new(),
            current_process: None,
        }
    }

    pub fn send_ipc(&mut self, target_pid: usize, message: alloc::vec::Vec<u8>) -> bool {
        if let Some(ref mut current) = self.current_process {
            if current.id == target_pid {
                current.ipc_queue.push_back(message);
                return true;
            }
        }
        for process in self.processes.iter_mut() {
            if process.id == target_pid {
                process.ipc_queue.push_back(message);
                // Also wake process if blocked
                if process.state == ProcessState::Blocked {
                    process.state = ProcessState::Ready;
                }
                return true;
            }
        }
        false
    }
    
    pub fn receive_ipc(&mut self) -> Option<alloc::vec::Vec<u8>> {
        if let Some(ref mut current) = self.current_process {
            return current.ipc_queue.pop_front();
        }
        None
    }

    pub fn schedule(&mut self, trap_frame: &mut TrapFrame) {
        if self.processes.is_empty() {
            return;
        }

        // We only instantiate a "process block" representing the initial
        // kernel state once, upon the first preemptive strike OUT of the kernel context.
        let mut current = self.current_process.take().unwrap_or_else(|| {
            let (cr3, _) = Cr3::read();
            Process {
                id: 0, // PID 0 is our Kernel Background / `executor.run()` thread Loop
                state: ProcessState::Running,
                trap_frame: trap_frame.clone(),
                page_table: cr3,
                kernel_stack_top: 0,
                ipc_queue: VecDeque::new(),
            }
        });

        // 1. Snapshot the interrupted hardware state into this context
        current.trap_frame = trap_frame.clone();

        // 2. Do not push Terminated processes back into the Ready queue
        if current.state != ProcessState::Terminated {
            current.state = ProcessState::Ready;
            self.processes.push_back(current);
        }

        if self.processes.is_empty() {
            // Edge case: if we terminated the only task, we shouldn't just panic.
            // Ideally we jump to a dedicated HLT idle task. We'll simply return.
            return;
        }

        // 3. Grab the next process round-robin
        let mut next = self.processes.pop_front().unwrap();
        next.state = ProcessState::Running;
        *trap_frame = next.trap_frame.clone();

        // 3. Optional: Context Switch Memory Map (Cr3)
        // If we are jumping into another user process context (diff cr3)
        let (current_cr3, _) = Cr3::read();
        if current_cr3.start_address() != next.page_table.start_address() {
            unsafe {
                Cr3::write(next.page_table, x86_64::registers::control::Cr3Flags::empty());
            }
        }

        // Keep it globally active
        self.current_process = Some(next);
    }

    pub fn add_process(&mut self, process: Process) {
        self.processes.push_back(process);
    }
}
