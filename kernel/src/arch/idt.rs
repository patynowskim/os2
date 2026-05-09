use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode};
use lazy_static::lazy_static;
use crate::serial_println;
use pic8259::ChainedPics;
use spin::Mutex;
use core::arch::global_asm;

global_asm!(r#"
.macro PUSHAQ
    push %r15
    push %r14
    push %r13
    push %r12
    push %r11
    push %r10
    push %r9
    push %r8
    push %rbp
    push %rdi
    push %rsi
    push %rdx
    push %rcx
    push %rbx
    push %rax
.endm

.macro POPAQ
    pop %rax
    pop %rbx
    pop %rcx
    pop %rdx
    pop %rsi
    pop %rdi
    pop %rbp
    pop %r8
    pop %r9
    pop %r10
    pop %r11
    pop %r12
    pop %r13
    pop %r14
    pop %r15
.endm

.global timer_wrapper
.global syscall_wrapper

timer_wrapper:
    PUSHAQ
    mov %rsp, %rdi
    call timer_interrupt_handler_rs
    POPAQ
    iretq

syscall_wrapper:
    PUSHAQ
    mov %rsp, %rdi
    call syscall_handler_rs
    POPAQ
    iretq
"#, options(att_syntax));

unsafe extern "C" {
    fn timer_wrapper();
    fn syscall_wrapper();
}

pub const PIC_1_OFFSET: u8 = 32;
pub const PIC_2_OFFSET: u8 = PIC_1_OFFSET + 8;

pub static PICS: Mutex<ChainedPics> =
    Mutex::new(unsafe { ChainedPics::new(PIC_1_OFFSET, PIC_2_OFFSET) });

#[derive(Debug, Clone, Copy)]
#[repr(u8)]
pub enum InterruptIndex {
    Timer = PIC_1_OFFSET,
    Keyboard,
    Mouse = PIC_1_OFFSET + 12,
}

impl InterruptIndex {
    fn as_u8(self) -> u8 {
        self as u8
    }

    fn as_usize(self) -> usize {
        usize::from(self.as_u8())
    }
}

lazy_static! {
    static ref IDT: InterruptDescriptorTable = {
        let mut idt = InterruptDescriptorTable::new();
        idt.breakpoint.set_handler_fn(breakpoint_handler);
        unsafe {
            idt.double_fault.set_handler_fn(double_fault_handler)
                .set_stack_index(crate::arch::gdt::DOUBLE_FAULT_IST_INDEX);
        }
        idt.page_fault.set_handler_fn(page_fault_handler);
        idt.general_protection_fault.set_handler_fn(general_protection_fault_handler);

        unsafe {
            idt[InterruptIndex::Timer.as_u8()].set_handler_addr(x86_64::VirtAddr::new(timer_wrapper as usize as u64));
        }
        idt[InterruptIndex::Keyboard.as_u8()].set_handler_fn(keyboard_interrupt_handler);
        idt[InterruptIndex::Mouse.as_u8()].set_handler_fn(mouse_interrupt_handler);

        // System Call Interface (Early IPC testing on Ring0)
        // Usually system calls are mapped to 0x80, allow Ring 3 execution via set_privilege_level
        unsafe {
            idt[0x80].set_handler_addr(x86_64::VirtAddr::new(syscall_wrapper as usize as u64))
                     .set_privilege_level(x86_64::PrivilegeLevel::Ring3);
        }
        idt
    };
}

pub fn init() {
    IDT.load();
}

extern "x86-interrupt" fn breakpoint_handler(stack_frame: InterruptStackFrame) {
    serial_println!("EXCEPTION: BREAKPOINT\n{:#?}", stack_frame);
}

extern "x86-interrupt" fn double_fault_handler(stack_frame: InterruptStackFrame, _error_code: u64) -> ! {
    panic!("EXCEPTION: DOUBLE FAULT\n{:#?}", stack_frame);
}

extern "x86-interrupt" fn page_fault_handler(stack_frame: InterruptStackFrame, error_code: PageFaultErrorCode) {
    use x86_64::registers::control::Cr2;
    serial_println!("EXCEPTION: PAGE FAULT");
    serial_println!("Accessed Address: {:?}", Cr2::read());
    serial_println!("Error Code: {:?}", error_code);
    serial_println!("{:#?}", stack_frame);
    panic!("PAGE FAULT HALT");
}

extern "x86-interrupt" fn general_protection_fault_handler(stack_frame: InterruptStackFrame, error_code: u64) {
    serial_println!("EXCEPTION: GENERAL PROTECTION FAULT");
    serial_println!("Error Code: {:#x}", error_code);
    serial_println!("{:#?}", stack_frame);
    panic!("GP FAULT HALT");
}

#[unsafe(no_mangle)]
pub static TIMER_TICKS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn timer_interrupt_handler_rs(_trap_frame: &mut crate::process::TrapFrame) {
    TIMER_TICKS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    unsafe {
        PICS.lock().notify_end_of_interrupt(InterruptIndex::Timer.as_u8());
    }

    // Call Preemptive Scheduler quickly
    crate::process::SCHEDULER.lock().schedule(_trap_frame);
}

extern "x86-interrupt" fn keyboard_interrupt_handler(_stack_frame: InterruptStackFrame) {
    use x86_64::instructions::port::Port;
    
    // Read the scan code from the PS/2 keyboard controller's data port
    let mut port = Port::new(0x60);
    let scancode: u8 = unsafe { port.read() };
    
    // Queue it up in our PC Keyboard driver asynchronously handling it via IPC!
    crate::keyboard::enqueue_scancode(scancode);

    // Tell PIC we handled the interrupt
    unsafe {
        PICS.lock()
            .notify_end_of_interrupt(InterruptIndex::Keyboard.as_u8());
    }
}

extern "x86-interrupt" fn mouse_interrupt_handler(_stack_frame: InterruptStackFrame) {
    use x86_64::instructions::port::Port;

    // Read the mouse packet from the PS/2 controller's data port
    let mut port = Port::new(0x60);
    let packet: u8 = unsafe { port.read() };

    // Queue it up in our PS/2 Mouse driver asynchronously
    crate::mouse::enqueue_packet(packet);

    // Tell PIC we handled the interrupt
    unsafe {
        PICS.lock()
            .notify_end_of_interrupt(InterruptIndex::Mouse.as_u8());
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn syscall_handler_rs(trap_frame: &mut crate::process::TrapFrame) {   
    match trap_frame.rax {
        1 => { // sys_write (fd, buf, count)
            let fd = trap_frame.rdi;
            let buf = trap_frame.rsi as *const u8;
            let count = trap_frame.rdx as usize;

            if fd == 1 || fd == 2 { // stdout / stderr
                if !buf.is_null() && count > 0 {
                    let slice = unsafe { core::slice::from_raw_parts(buf, count) };
                    if let Ok(s) = core::str::from_utf8(slice) {
                        crate::serial_print!("{}", s);
                        if let Some(mut gui_guard) = crate::gui::GUI.try_lock() {
                            if let Some(ref mut gui) = *gui_guard {
                                let mut x = crate::arch::idt::GUI_CURSOR_X.load(core::sync::atomic::Ordering::SeqCst);
                                let mut y = crate::arch::idt::GUI_CURSOR_Y.load(core::sync::atomic::Ordering::SeqCst);
                                
                                let win_width = gui.windows.get(0).map(|w| w.width).unwrap_or(600);
                                
                                for c in s.chars() {
                                    if c == '\n' {
                                        x = 10;
                                        y += 16;
                                    } else {
                                        gui.draw_char_win(0, x, y, c, 0xFFFFFF, 0x000000); // White text on black background
                                        x += 8;
                                    }
                                    if x > win_width - 10 {
                                        x = 10;
                                        y += 16;
                                    }
                                }                                  
                                                                  crate::arch::idt::GUI_CURSOR_X.store(x, core::sync::atomic::Ordering::SeqCst);
                                crate::arch::idt::GUI_CURSOR_Y.store(y, core::sync::atomic::Ordering::SeqCst);
                            }
                        }
                    } else {
                        crate::serial_print!("[KERNEL: Invalid UTF-8 Syscall Write]");
                    }
                }
            }
            trap_frame.rax = count as u64; // Return bytes written
        },
        2 => { // sys_yield
            // Forcefully give up remaining timeslice and switch immediately
            crate::process::SCHEDULER.lock().schedule(trap_frame);
            trap_frame.rax = 0; // Return success
        },
        3 => { // sys_exit
            crate::serial_println!("\n[KERNEL] Process {} Exited via Syscall.", crate::process::SCHEDULER.lock().current_process.as_ref().map(|p| p.id).unwrap_or(0));
            // Just mark it as Terminated so schedule drops it next cycle
            if let Some(ref mut proc) = crate::process::SCHEDULER.lock().current_process {
                proc.state = crate::process::ProcessState::Terminated;
            }
            crate::process::SCHEDULER.lock().schedule(trap_frame);
        },
        4 => { // sys_send (target_pid, buf, count)
            let target_pid = trap_frame.rdi as usize;
            let buf = trap_frame.rsi as *const u8;
            let count = trap_frame.rdx as usize;

            // Validate incoming IPC memory
            if !buf.is_null() && count > 0 {
                let slice = unsafe { core::slice::from_raw_parts(buf, count) };
                
                if target_pid == 0 {
                    crate::ipc_demo::KERNEL_IPC.send(alloc::vec::Vec::from(slice)).unwrap();
                    crate::serial_println!("[KERNEL IPC] Process sent {} bytes directly to KERNEL_IPC (PID 0)", count);
                    trap_frame.rax = count as u64; // Return bytes sent
                } else {
                    let mut scheduler = crate::process::SCHEDULER.lock();
                    if scheduler.send_ipc(target_pid, alloc::vec::Vec::from(slice)) {
                        crate::serial_println!("[KERNEL IPC] Process sent {} bytes to PID {}", count, target_pid);
                        trap_frame.rax = count as u64; // Return bytes sent
                    } else {
                        crate::serial_println!("[KERNEL IPC] Target PID {} not found!", target_pid);
                        trap_frame.rax = 0; // 0 indicates failure
                    }
                }
            } else {
                trap_frame.rax = 0;
            }
        },
        5 => { // sys_recv (buf_ptr, max_count)
            let buf = trap_frame.rdi as *mut u8;
            let max_count = trap_frame.rsi as usize;

            if !buf.is_null() && max_count > 0 {
                let mut scheduler = crate::process::SCHEDULER.lock();
                if let Some(msg) = scheduler.receive_ipc() {
                    let to_copy = core::cmp::min(msg.len(), max_count);
                    unsafe {
                        core::ptr::copy_nonoverlapping(msg.as_ptr(), buf, to_copy);
                    }
                    trap_frame.rax = to_copy as u64;
                } else {
                    trap_frame.rax = 0;
                }
            } else {
                trap_frame.rax = 0;
            }
        },
        6 => { // sys_map_window
            let win_id = trap_frame.rdi as usize;
            trap_frame.rax = 0; // Default fail
            if let Some(mut gui_guard) = crate::gui::GUI.try_lock() {
                if let Some(ref mut gui) = *gui_guard {
                    if win_id < gui.windows.len() {
                        trap_frame.rax = gui.windows[win_id].content.as_mut_ptr() as u64;
                    }
                }
            }
        },
        7 => { // sys_invalidate_window - update just the specific window portion on screen!
            let win_id = trap_frame.rdi as usize;
            trap_frame.rax = 0;
            if let Some(mut gui_guard) = crate::gui::GUI.try_lock() {
                if let Some(ref mut gui) = *gui_guard {
                    gui.flush_window(win_id);
                    trap_frame.rax = 1;
                }
            }
        },
        8 => { // sys_uptime_ticks - fetch hardware timer ticks
            trap_frame.rax = TIMER_TICKS.load(core::sync::atomic::Ordering::Relaxed) as u64;
        },
        _ => {
            crate::serial_println!("[KERNEL] Unknown SYSCALL Num: {} from instruction ptr: {:#x}", trap_frame.rax, trap_frame.rip);
            trap_frame.rax = (!0) as u64; // Return -1 (error)
        }
    }
}
use core::sync::atomic::{AtomicUsize, Ordering};
static GUI_CURSOR_X: AtomicUsize = AtomicUsize::new(10);
static GUI_CURSOR_Y: AtomicUsize = AtomicUsize::new(10);





