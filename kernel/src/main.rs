#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

use font8x8::UnicodeFonts;
use core::panic::PanicInfo;
use core::arch::global_asm;
use x86_64::structures::paging::{FrameAllocator, Mapper};

pub mod serial;
pub mod arch;
pub mod memory;
pub mod allocator;
pub mod ipc;
pub mod task;
pub mod gui;
pub mod keyboard;
pub mod mouse;
pub mod fs;
pub mod elf;

// We need an extern crate for the core allocator
extern crate alloc;

// Include the multiboot entry point and early bootstub assembly
global_asm!(include_str!("boot.s"), options(att_syntax));

#[unsafe(no_mangle)]
pub extern "C" fn kernel_main(magic: u32, _info_ptr: u32) -> ! {
    // Test serial port
    serial_println!("Hello from OS2 Kernel over serial port!");

    serial_println!("Initializing Architecture Foundation (GDT/IDT)...");
    arch::init();

    if magic != 0x36d76289 {
        serial_println!("ERROR: Invalid Multiboot magic! Expected 0x36d76289, got {:#x}", magic);
        panic!("Invalid Multiboot magic!");
    } else {
        serial_println!("Multiboot magic verified.");
    }
    serial_println!("Multiboot Info pointer: {:#x}", _info_ptr);

    
    // We can parse Multiboot2 tags here using the multiboot2 crate
    let boot_info = unsafe { multiboot2::BootInformation::load(_info_ptr as *const _) }.expect("Failed to parse Multiboot2 info!");
    let memory_map_tag = boot_info.memory_map_tag().expect("Memory map tag required");
    
    serial_println!("Memory areas:");
    for area in memory_map_tag.memory_areas() {
        serial_println!(
            "    start: {:#x}, end: {:#x}, size: {} KB",
            area.start_address(),
            area.end_address(),
            (area.end_address() - area.start_address()) / 1024
        );
    }
    
    // Initialize our memory structures
    let phys_mem_offset = x86_64::VirtAddr::new(0); // Assuming identity physical memory mapping!
    let mut mapper = unsafe { memory::init(phys_mem_offset) };
    let mut frame_allocator = unsafe { memory::BootInfoFrameAllocator::init(&boot_info) };
    serial_println!("Memory allocator successfully initialized!");

    serial_println!("Initializing Heap Allocator...");
    allocator::init_heap(&mut mapper, &mut frame_allocator)
        .expect("Heap initialization failed");

    serial_println!("Initializing RAM Disk Filesystem...");
    fs::init(&boot_info);

    // Set up GUI from framebuffer
    if let Some(Ok(framebuffer_tag)) = boot_info.framebuffer_tag() {
        serial_println!(
            "Framebuffer found: {}x{} with {}bpp",
            framebuffer_tag.width(),
            framebuffer_tag.height(),
            framebuffer_tag.bpp()
        );
        
        gui::init(
            framebuffer_tag.address(),
            framebuffer_tag.width() as usize,
            framebuffer_tag.height() as usize,
            framebuffer_tag.pitch() as usize,
            framebuffer_tag.bpp() as usize,
            &mut mapper,
            &mut frame_allocator,
        );
        serial_println!("GUI Subsystem Started.");
        
        serial_println!("Trying to lock GUI...");
        if let Some(mut gui) = gui::GUI.try_lock() {
            serial_println!("GUI locked.");
            if let Some(context) = gui.as_mut() {
                serial_println!("Adding window...");
                context.add_window("Terminal", 50, 50, 600, 400, 0xC0C0C0);
                serial_println!("Window added. Rendering compositor...");
                context.render_compositor();
                serial_println!("Compositor rendered.");
            }
        }
    } else {
        serial_println!("WARNING: No Framebuffer Tag provided by bootloader!");
    }

    use alloc::{boxed::Box, vec, vec::Vec, rc::Rc};
    
    let heap_value = Box::new(42);
    serial_println!("Heap value at {:p}", heap_value);

    let mut vec = Vec::new();
    for i in 0..500 {
        vec.push(i);
    }
    serial_println!("Vec at {:p}", vec.as_slice());
    
    serial_println!("Dynamic allocations working nicely!");

    serial_println!("Initializing PS/2 Mouse Controller...");
    mouse::init();

    serial_println!("Initializing Async Task Executor...");
    let mut executor = task::executor::Executor::new();

    // Spawn task 1: Syscall demo and Message producer
    executor.spawn(task::Task::new(async {
        serial_println!("Task 1: I'm going to cause a software interrupt...");
        unsafe { core::arch::asm!("int $0x80"); }
        serial_println!("Task 1: Interrupt returned! Sending an IPC message...");
        ipc_demo::send("Hello from Task 1 via Async Channel!");
    }));

    // Spawn task 2: Inter-Process Communication receiver
    executor.spawn(task::Task::new(async {
        serial_println!("Task 2: Receiving message...");
        let message = ipc_demo::receive().await;
        serial_println!("Task 2: Received -> {}", message);
    }));

    // Spawn task 3: Interactive PC Keyboard Typist mapped to the GUI Desktop!
    executor.spawn(task::Task::new(async {
        serial_println!("Graphical Keyboard Driver listening...");

        let mut x_pos = 10;
        let mut y_pos = 10;

        loop {
            match keyboard::await_key().await {
                pc_keyboard::DecodedKey::Unicode(character) => {
                    serial_print!("{}", character); // Output to Serial Console first

                    // Draw text inside Window 0
                    if let Some(mut gui) = gui::GUI.try_lock() {
                        if let Some(context) = gui.as_mut() {
                            if character == '\n' {
                                x_pos = 10;
                                y_pos += 10; // next line
                            } else {
                                // We know "Terminal" is win_id 0
                                let bg = 0xC0C0C0;
                                if let Some(glyph) = font8x8::BASIC_FONTS.get(character) {
                                    for (curr_y, row) in glyph.iter().enumerate() {
                                        for curr_x in 0..8 {
                                            let color = if (*row & (1 << curr_x)) != 0 { 0x000000 } else { bg };
                                            context.draw_pixel_win(0, x_pos + curr_x, y_pos + curr_y, color);
                                        }
                                    }
                                }
                                x_pos += 8; // Advance cursor!
                                // For performance, we could just blit the character directly instead of redrawing everything,
                                // but for now we redraw compositor.
                                context.render_compositor();
                            }
                        }
                    }
                }
                pc_keyboard::DecodedKey::RawKey(key) => {
                    serial_print!("{:?}", key);
                }
            }
        }
    }));

    // Spawn task 4: Mouse Driver rendering the cursor via Compositor
    executor.spawn(task::Task::new(async {
        serial_println!("Mouse Driver listening...");
        loop {
            let (dx, dy, left, _right, _mid) = mouse::MOUSE_QUEUE.receive().await;

            let color = if left { 0xFF0000 } else { 0xFFFFFF };

            // Lock and update the cursor position
            let mut mx = mouse::MOUSE_X.lock();
            let mut my = mouse::MOUSE_Y.lock();

            *mx = (*mx + dx).clamp(0, 799);
            *my = (*my + dy).clamp(0, 599);

            if let Some(mut gui) = gui::GUI.try_lock() {
                if let Some(context) = gui.as_mut() {
                    context.update_mouse_pos(*mx as usize, *my as usize, color);
                }
            }
        }
    }));

    serial_println!("Loading RAM Disk ELF...");
    if let Some(mut ramdisk) = fs::RAMDISK.try_lock() {
        if let Some(rd) = ramdisk.as_ref() {
            if let Some(elf_data) = rd.read_file("/raw") {
                serial_println!("Found ELF binary in RAM Disk! Size: {} bytes", elf_data.len());
                let entry = elf::load_elf(elf_data, &mut mapper, &mut frame_allocator).unwrap();
                
                let stack_addr = x86_64::VirtAddr::new(0x7FFFFFFF0000u64);
                let stack_page = x86_64::structures::paging::Page::<x86_64::structures::paging::Size4KiB>::containing_address(stack_addr);
                let stack_frame = frame_allocator.allocate_frame().unwrap();
                let flags = x86_64::structures::paging::PageTableFlags::PRESENT 
                          | x86_64::structures::paging::PageTableFlags::WRITABLE 
                          | x86_64::structures::paging::PageTableFlags::USER_ACCESSIBLE;
                
                unsafe {
                    match mapper.map_to(stack_page, stack_frame, flags, &mut frame_allocator) {
                        Ok(tlb) => tlb.flush(),
                        Err(x86_64::structures::paging::mapper::MapToError::PageAlreadyMapped(_)) => {
                            mapper.update_flags(stack_page, flags).unwrap().flush();
                        }
                        Err(e) => panic!("Failed to map stack page: {:?}", e),
                    }
                }
                
                serial_println!("ELF successfully mapped to Ring 3 (User Space) at {:#x}!", entry);
                // unsafe {
                //     elf::jump_to_userspace(entry, stack_addr.as_u64() + 4096);
                // }
                serial_println!("(Bypassed automatic jump into Ring 3 so the async Executor can start!)");
            } else {
                serial_println!("Failed to read /raw from RAM Disk!");
            }
        }
    }

    serial_println!("Starting Executor loops...");
    executor.run();
}

pub mod ipc_demo {
    use crate::ipc::Channel;
    use alloc::sync::Arc;
    use lazy_static::lazy_static;

    lazy_static! {
        pub static ref MSG_QUEUE: Channel<&'static str> = Channel::new(10);
    }

    pub fn send(msg: &'static str) {
        MSG_QUEUE.send(msg).expect("Failed to send MSG")
    }

    pub async fn receive() -> &'static str {
        MSG_QUEUE.receive().await
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    serial_println!("[PANIC] {}", info);
    loop {
        x86_64::instructions::hlt();    
    }
}