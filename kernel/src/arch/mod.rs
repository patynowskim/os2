pub mod gdt;
pub mod idt;

pub fn init() {
    gdt::init();
    idt::init();
    unsafe {
        let mut pics = idt::PICS.lock();
        pics.initialize();
        // Unmask Timer (IRQ0), Keyboard (IRQ1), Cascade (IRQ2) on Master PIC
        // Unmask Mouse (IRQ12, which is IRQ4 on Slave PIC)
        pics.write_masks(0b11111000, 0b11101111);
    }
    x86_64::instructions::interrupts::enable();
}