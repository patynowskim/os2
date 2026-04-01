#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

use core::panic::PanicInfo;
use core::arch::global_asm;

pub mod serial;
pub mod arch;
pub mod memory;

// Include the multiboot entry point and early bootstub assembly
global_asm!(include_str!("boot.s"), options(att_syntax));

#[unsafe(no_mangle)]
pub extern "C" fn kernel_main(magic: u32, _info_ptr: u32) -> ! {
    // Test serial port
    serial_println!("Hello from OS2 Kernel over serial port!");

    serial_println!("Initializing Architecture Foundation (GDT/IDT)...");
    arch::init();

    // We expect the GRUB multiboot2 magic
    if magic != 0x36d76289 {
        serial_println!("ERROR: Invalid Multiboot magic! Expected 0x36d76289, got {:#x}", magic);
        panic!("Invalid Multiboot magic!");
    } else {
        serial_println!("Multiboot magic verified.");
    }

    
    // We can parse Multiboot2 tags here using the multiboot2 crate

    serial_println!("Halting system.");
    loop {}
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    serial_println!("[PANIC] {}", info);
    loop {}
}