use x86_64::structures::paging::{PageTable, OffsetPageTable, FrameAllocator, Size4KiB, PhysFrame};
use x86_64::{VirtAddr, PhysAddr};
use multiboot2::{BootInformation, MemoryArea, MemoryAreaType};

/// Initialize a new OffsetPageTable.
///
/// This function is unsafe because the caller must guarantee that the
/// complete physical memory is mapped to virtual memory at the passed
/// `physical_memory_offset`.
pub unsafe fn init(physical_memory_offset: VirtAddr) -> OffsetPageTable<'static> {
    unsafe {
        let level_4_table = active_level_4_table(physical_memory_offset);
        OffsetPageTable::new(level_4_table, physical_memory_offset)
    }
}

unsafe fn active_level_4_table(physical_memory_offset: VirtAddr) -> &'static mut PageTable {
    use x86_64::registers::control::Cr3;

    let (level_4_table_frame, _) = Cr3::read();
    
    let phys = level_4_table_frame.start_address();
    let virt = physical_memory_offset + phys.as_u64();
    let page_table_ptr: *mut PageTable = virt.as_mut_ptr();
    
    unsafe { &mut *page_table_ptr }
}

/// A Frame Allocator that returns usable frames from the load's memory map.
pub struct BootInfoFrameAllocator {
    memory_areas: &'static [MemoryArea],
    next: usize,
}

impl BootInfoFrameAllocator {
    /// Create a FrameAllocator from the passed multiboot2 boot information.
    ///
    /// This function is unsafe because the caller must guarantee that the passed
    /// memory map is valid. The main requirement is that all frames that are marked
    /// as `USABLE` in it are really unused.
    pub unsafe fn init(boot_info: &BootInformation) -> Self {
        let memory_map_tag = boot_info.memory_map_tag().expect("Memory map tag required");
        let memory_areas = memory_map_tag.memory_areas();
        
        let areas_ptr = memory_areas.as_ptr();
        let areas_len = memory_areas.len();
        // The multiboot info is in a static region of memory provided by GRUB
        let static_areas = unsafe { core::slice::from_raw_parts(areas_ptr, areas_len) };

        BootInfoFrameAllocator {
            memory_areas: static_areas,
            next: 0,
        }
    }

    /// Returns an iterator over the usable frames specified in the memory map.
    fn usable_frames(&self) -> impl Iterator<Item = PhysFrame> {
        let regions = self.memory_areas.iter();
        let usable_regions = regions.filter(|r| r.typ() == MemoryAreaType::Available);
        
        let addr_ranges = usable_regions.filter_map(|r| {
            let start = core::cmp::max(r.start_address(), 0x1000000);
            if start < r.end_address() {
                Some(start..r.end_address())
            } else {
                None
            }
        });
        
        let frame_addresses = addr_ranges.flat_map(|r| r.step_by(4096));
        
        frame_addresses.map(|addr| PhysFrame::containing_address(PhysAddr::new(addr)))
    }
}

unsafe impl FrameAllocator<Size4KiB> for BootInfoFrameAllocator {
    fn allocate_frame(&mut self) -> Option<PhysFrame> {
        let frame = self.usable_frames().nth(self.next);
        self.next += 1;
        if let Some(f) = frame {
            // Zero the frame so it's safe to use as a page table (or anything else)
            // identity mapped
            unsafe {
                let ptr = f.start_address().as_u64() as *mut u8;
                core::ptr::write_bytes(ptr, 0, 4096);
            }
        }
        frame
    }
}
