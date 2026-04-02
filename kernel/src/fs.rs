use alloc::vec::Vec;
use alloc::string::String;
use spin::Mutex;

pub static RAMDISK: Mutex<Option<RamDisk>> = Mutex::new(None);

pub struct RamDisk {
    data: &'static [u8],
}

impl RamDisk {
    pub fn new(data: &'static [u8]) -> Self {
        Self { data }
    }

    /// Very rudimentary file search, assuming a basic tar format
    pub fn read_file(&self, name: &str) -> Option<&'static [u8]> {
        // A real TAR parser would go here. For now, let's just return
        // the raw data if requested "/initrd" or similar.
        if name == "/raw" {
            return Some(self.data);
        }
        
        let mut offset = 0;
        while offset + 512 <= self.data.len() {
            let header = &self.data[offset..offset+512];
            
            // Check if end of archive (two zero blocks)
            if header[0] == 0 {
                break;
            }
            
            // Extract filename (bytes 0-99)
            let mut file_len = 0;
            while file_len < 100 && header[file_len] != 0 {
                file_len += 1;
            }
            
            if let Ok(file_name) = core::str::from_utf8(&header[0..file_len]) {
                // Extract file size (bytes 124-135, octal ascii string)
                let mut size_str_len = 0;
                while size_str_len < 11 && header[124 + size_str_len] != 0 && header[124 + size_str_len] != b' ' {
                    size_str_len += 1;
                }
                
                if let Ok(size_str) = core::str::from_utf8(&header[124..124+size_str_len]) {
                    if let Ok(size) = usize::from_str_radix(size_str.trim(), 8) {
                        let content_start = offset + 512;
                        let content_end = content_start + size;
                        
                        if file_name == name || alloc::format!("/{}", file_name) == name {
                            if content_end <= self.data.len() {
                                return Some(&self.data[content_start..content_end]);
                            }
                        }
                        
                        // Round up to next 512 byte boundary
                        let blocks = (size + 511) / 512;
                        offset += 512 + (blocks * 512);
                        continue;
                    }
                }
            }
            // Fallback: corrupt header
            break;
        }
        
        None
    }
}

pub fn init(boot_info: &multiboot2::BootInformation) {
    if let Some(module_tag) = boot_info.module_tags().next() {
        let start = module_tag.start_address() as usize;
        let end = module_tag.end_address() as usize;
        
        let data = unsafe { core::slice::from_raw_parts(start as *const u8, end - start) };
        *RAMDISK.lock() = Some(RamDisk::new(data));
        crate::serial_println!("RAM Disk initialized from Multiboot module! Size: {} bytes", data.len());
    } else {
        crate::serial_println!("WARNING: No Multiboot module found for RAM Disk!");
    }
}