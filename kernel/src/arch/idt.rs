use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode};
use lazy_static::lazy_static;
use crate::serial_println;
use pic8259::ChainedPics;
use spin::Mutex;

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
        
        idt[InterruptIndex::Timer.as_u8()].set_handler_fn(timer_interrupt_handler);
        idt[InterruptIndex::Keyboard.as_u8()].set_handler_fn(keyboard_interrupt_handler);
        idt[InterruptIndex::Mouse.as_u8()].set_handler_fn(mouse_interrupt_handler);
        
        // System Call Interface (Early IPC testing on Ring0)
        // Usually system calls are mapped to 0x80, allow Ring 3 execution via set_privilege_level
        idt[0x80].set_handler_fn(syscall_handler)
                 .set_privilege_level(x86_64::PrivilegeLevel::Ring3);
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

extern "x86-interrupt" fn timer_interrupt_handler(_stack_frame: InterruptStackFrame) {
    // Print to serial console
    crate::serial_print!(".");

    // Hardware GUI ticks
    static mut TICK_COUNT: usize = 0;
    
    let limit = unsafe {
        TICK_COUNT += 1;
        TICK_COUNT % 600 // loop visually
    };
    
    // Draw small visual dots onto the GUI without deadlocking
    if let Some(mut gui) = crate::gui::GUI.try_lock() {
        if let Some(context) = gui.as_mut() {
            context.draw_rect(105 + (limit / 10), 105 + (limit / 4), 3, 3, 0xFFFFFF); // White ticks bouncing across window
        }
    }

    unsafe {
        PICS.lock()
            .notify_end_of_interrupt(InterruptIndex::Timer.as_u8());
    }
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

extern "x86-interrupt" fn syscall_handler(stack_frame: InterruptStackFrame) {   
    crate::serial_println!("[KERNEL] SYSCALL RECEIVED FROM RING 3!\n    Instruction ptr at: {:#x}", stack_frame.instruction_pointer.as_u64());

    // In a real OS you would inspect registers (RAX, RDI, RSI)
    // to map to IPC message channels and service handlers!
}
