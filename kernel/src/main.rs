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
pub mod process;

// We need an extern crate for the core allocator
extern crate alloc;

// Include the multiboot entry point and early bootstub assembly
global_asm!(include_str!("boot.s"), options(att_syntax));

#[unsafe(no_mangle)]
pub extern "C" fn kernel_main(magic: u32, _info_ptr: u32) -> ! {
    // Test serial port
    serial_println!("Hello from GFOS2 Kernel over serial port!");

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
        serial_println!("Task 1: Sending an IPC message...");
        ipc_demo::send("Hello from Task 1 via Async Channel!");
    }));

    // Spawn task 2: Inter-Process Communication receiver & Window Manager Daemon
    executor.spawn(task::Task::new(async {
        serial_println!("Task 2: Window Manager Daemon listening on KERNEL_IPC (PID 0)...");
        loop {
            let message = ipc_demo::KERNEL_IPC.receive().await;
            if let Ok(s) = core::str::from_utf8(&message) {
                if s.starts_with("WM:DRAW_RECT:") {
                    // Primitive IPC drawing protocol -> WM:DRAW_RECT:x:y:w:h:color
                    let parts: alloc::vec::Vec<&str> = s.split(':').collect();
                    if parts.len() == 7 {
                        if let (Ok(x), Ok(y), Ok(w), Ok(h), Ok(c)) = (
                            parts[2].parse::<usize>(), parts[3].parse::<usize>(),
                            parts[4].parse::<usize>(), parts[5].parse::<usize>(),
                            parts[6].parse::<u32>()
                        ) {
                            if let Some(mut gui) = gui::GUI.try_lock() {
                                if let Some(context) = gui.as_mut() {
                                    for dy in 0..h {
                                        for dx in 0..w {
                                            context.draw_pixel_win(0, x + dx, y + dy, c);
                                        }
                                    }
                                    context.render_compositor();
                                }
                            }
                        }
                    }
                } else {
                    serial_println!("[KERNEL IPC DAEMON] Received from User Space: {}", s);
                    let response = alloc::format!("Daemon Reply: I read '{}'", s);
                    process::SCHEDULER.lock().send_ipc(1, response.into_bytes());
                }
            } else {
                serial_println!("[KERNEL IPC DAEMON] Received Binary Payload: {} bytes", message.len());
            }
        }
    }));

    // Spawn task 3: Interactive PC Keyboard Typist mapped to the GUI Desktop!
    executor.spawn(task::Task::new(async {
        serial_println!("Graphical Keyboard Driver routing to PID 1...");

        loop {
            match keyboard::await_key().await {
                pc_keyboard::DecodedKey::Unicode(character) => {
                    let mut b = [0; 4];
                    let s = character.encode_utf8(&mut b);
                    process::SCHEDULER.lock().send_ipc(1, alloc::vec::Vec::from(s.as_bytes()));
                }
                pc_keyboard::DecodedKey::RawKey(key) => {}
            }
        }
    }));

    // Unified Mouse Driver Task: Updates Kernel Cursor & Routes Input to User Space
    executor.spawn(task::Task::new(async {
        serial_println!("Graphical Mouse Driver initialized...");
        loop {
            let (dx, dy, l, r, m) = mouse::MOUSE_QUEUE.receive().await;

            let color = if l { 0xFF0000 } else { 0xFFFFFF };

            {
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

            let msg = alloc::format!("WM_MOUSE:{}:{}:{}:{}:{}", dx, dy, l as u8, r as u8, m as u8);
            process::SCHEDULER.lock().send_ipc(1, msg.into_bytes());
        }
    }));

    serial_println!("Loading RAM Disk ELF...");
    if let Some(mut ramdisk) = fs::RAMDISK.try_lock() {
        if let Some(rd) = ramdisk.as_ref() {
            if let Some(elf_data) = rd.read_file("/raw") {
                serial_println!("Found ELF binary in RAM Disk! Size: {} bytes", elf_data.len());
                let mut mapper_guard = mapper;
                let mut frame_alloc_guard = frame_allocator;
                let entry = elf::load_elf(elf_data, &mut mapper_guard, &mut frame_alloc_guard).unwrap();

                let stack_end_addr = 0x7FFFFFFF0000u64;
                for i in 0..16 {
                    let page_addr = x86_64::VirtAddr::new(stack_end_addr - (i + 1) * 4096);
                    let stack_page = x86_64::structures::paging::Page::<x86_64::structures::paging::Size4KiB>::containing_address(page_addr);
                    let stack_frame = frame_alloc_guard.allocate_frame().unwrap();
                    let flags = x86_64::structures::paging::PageTableFlags::PRESENT
                              | x86_64::structures::paging::PageTableFlags::WRITABLE
                              | x86_64::structures::paging::PageTableFlags::USER_ACCESSIBLE;

                    unsafe {
                        match mapper_guard.map_to(stack_page, stack_frame, flags, &mut frame_alloc_guard) {
                            Ok(tlb) => tlb.flush(),
                            Err(x86_64::structures::paging::mapper::MapToError::PageAlreadyMapped(_)) => {
                                mapper_guard.update_flags(stack_page, flags).unwrap().flush();
                            }
                            Err(e) => panic!("Failed to map stack page: {:?}", e),
                        }
                    }
                }

                serial_println!("ELF successfully mapped to Ring 3 (User Space) at {:#x}!", entry);

                let (cr3, _) = x86_64::registers::control::Cr3::read();
                let user_process = process::Process::new(entry, stack_end_addr - 8, cr3);
                process::SCHEDULER.lock().add_process(user_process);
                serial_println!("Added ELF to Scheduler.");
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
        pub static ref KERNEL_IPC: Channel<alloc::vec::Vec<u8>> = Channel::new(100);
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


