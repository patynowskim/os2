use xmas_elf::{ElfFile, program::{ProgramHeader, ProgramHeader64, Type}};
use x86_64::{
    structures::paging::{Mapper, Page, PageTableFlags, PhysFrame, Size4KiB, FrameAllocator, OffsetPageTable},
    PhysAddr, VirtAddr,
};

pub fn load_elf(
    elf_data: &[u8],
    mapper: &mut impl Mapper<Size4KiB>,
    frame_allocator: &mut impl FrameAllocator<Size4KiB>,
) -> Result<u64, &'static str> {
    let elf = ElfFile::new(elf_data).map_err(|_| "Failed to parse ELF file")?;
    
    // We only support statically linked, PIC/or at least loadable static ELF for now
    crate::serial_println!("Loading ELF binary! Entry point: {:#x}", elf.header.pt2.entry_point());

    for prg in elf.program_iter() {
        if prg.get_type() == Ok(Type::Load) {
            let start_vaddr = VirtAddr::new(prg.virtual_addr());
            let size = prg.mem_size() as u64;
            
            let start_page = Page::containing_address(start_vaddr);
            let end_page = Page::containing_address(start_vaddr + size - 1u64);
            
            // Map the memory
            for page in Page::range_inclusive(start_page, end_page) {
                // In a real OS you would dynamically allocate these frames, but for simplicity
                // we allocate physical frames and copy data over
                if let Some(frame) = frame_allocator.allocate_frame() {
                    let mut flags = PageTableFlags::PRESENT;

                    if prg.flags().is_write() {
                        flags |= PageTableFlags::WRITABLE;
                    }
                    // For user-space
                    flags |= PageTableFlags::USER_ACCESSIBLE;

                    unsafe {
                        match mapper.map_to(page, frame, flags, frame_allocator) {
                            Ok(tlb) => tlb.flush(),
                            Err(x86_64::structures::paging::mapper::MapToError::ParentEntryHugePage) => {
                                crate::serial_println!("Huge page error: {:?}", page);
                                return Err("Huge page mapping conflict");
                            }
                            Err(x86_64::structures::paging::mapper::MapToError::PageAlreadyMapped(_)) => {
                                match mapper.update_flags(page, flags) {
                                    Ok(tlb) => tlb.flush(),
                                    Err(_) => {
                                        crate::serial_println!("Warning: Could not update flags for page {:?}", page);
                                    }
                                }
                            }
                            Err(e) => {
                                crate::serial_println!("Map error for page {:?}: {:?}", page, e);
                                // Don't return error right now, just observe it to see if it boots
                            }
                        }
                    }
                } else {
                    return Err("OOM during ELF load");
                }
            }
            
            // Copy data over (in our simplistic kernel, we trust identity-mapped physical memory)
            // If physically mapped to zero:
            unsafe {
                let file_offset = prg.offset() as usize;
                let file_size = prg.file_size() as usize;
                
                let dest = core::slice::from_raw_parts_mut(
                    start_vaddr.as_u64() as *mut u8,
                    size as usize
                );
                
                // Copy actual file data
                dest[0..file_size].copy_from_slice(&elf_data[file_offset..file_offset + file_size]);
                
                // Zero out the rest (BSS) if mem_size > file_size
                if file_size < size as usize {
                    dest[file_size..].fill(0);
                }
            }
        }
    }
    
    Ok(elf.header.pt2.entry_point())
}

pub unsafe fn jump_to_userspace(entry_point: u64, stack_top: u64) {
    use x86_64::instructions::interrupts;
    use x86_64::instructions::segmentation::{Segment, DS, ES, FS, GS};

    interrupts::disable();

    let ds = crate::arch::gdt::GDT.1.user_data_selector.0 as u64;
    let cs = crate::arch::gdt::GDT.1.user_code_selector.0 as u64;

    unsafe {
        DS::set_reg(crate::arch::gdt::GDT.1.user_data_selector);
        ES::set_reg(crate::arch::gdt::GDT.1.user_data_selector);
        FS::set_reg(crate::arch::gdt::GDT.1.user_data_selector);
        GS::set_reg(crate::arch::gdt::GDT.1.user_data_selector);

        core::arch::asm!(
            "push {ds}",
            "push {stack}",
            "push 0x202", // rflags with IF set
            "push {cs}",
            "push {entry}",
            "iretq",
            ds = in(reg) ds,
            stack = in(reg) stack_top,
            cs = in(reg) cs,
            entry = in(reg) entry_point,
        );
    }
    loop {}
}