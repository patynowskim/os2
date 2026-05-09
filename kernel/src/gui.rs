use x86_64::{
    structures::paging::{Mapper, Page, PageTableFlags, PhysFrame, Size4KiB, FrameAllocator},
    PhysAddr, VirtAddr,
};
use spin::Mutex;
use font8x8::UnicodeFonts;
use alloc::vec::Vec;
use alloc::string::String;

pub static GUI: Mutex<Option<GuiContext>> = Mutex::new(None);

pub struct Window {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub title: String,
    pub bg_color: u32,
    pub content: Vec<u32>, // Backing buffer for window content
}

pub struct GuiContext {
    framebuffer: &'static mut [u8],
    pub width: usize,
    pub height: usize,
    pitch: usize,
    bpp: usize,
    pub windows: Vec<Window>,
    pub bg_color: u32,
    pub mouse_x: usize,
    pub mouse_y: usize,
    pub mouse_color: u32,
    pub mouse_saved_pixels: [u32; 25],
}

impl GuiContext {
    pub fn new(
        address: u64,
        width: usize,
        height: usize,
        pitch: usize,
        bpp: usize,
    ) -> Self {
        let size = height * pitch;
        let framebuffer = unsafe {
            core::slice::from_raw_parts_mut(address as *mut u8, size)
        };

        Self {
            framebuffer,
            width,
            height,
            pitch,
            bpp,
            windows: Vec::new(),
            bg_color: 0x008080,
            mouse_x: width / 2,
            mouse_y: height / 2,
            mouse_color: 0xFFFFFF,
            mouse_saved_pixels: [0; 25],
        }
    }

    pub fn draw_pixel(&mut self, x: usize, y: usize, color: u32) {
        if x >= self.width || y >= self.height {
            return;
        }

        let byte_offset = y * self.pitch + x * (self.bpp / 8);

        self.framebuffer[byte_offset] = (color & 0xFF) as u8;             // B
        self.framebuffer[byte_offset + 1] = ((color >> 8) & 0xFF) as u8;  // G
        self.framebuffer[byte_offset + 2] = ((color >> 16) & 0xFF) as u8; // R
    }

    pub fn get_pixel(&self, x: usize, y: usize) -> u32 {
        if x >= self.width || y >= self.height {
            return 0;
        }

        let byte_offset = y * self.pitch + x * (self.bpp / 8);

        let b = self.framebuffer[byte_offset] as u32;
        let g = self.framebuffer[byte_offset + 1] as u32;
        let r = self.framebuffer[byte_offset + 2] as u32;
        
        (r << 16) | (g << 8) | b
    }

    pub fn save_mouse_bg(&mut self) {
        let mut idx = 0;
        for dy in 0..5 {
            for dx in 0..5 {
                self.mouse_saved_pixels[idx] = self.get_pixel(self.mouse_x + dx, self.mouse_y + dy);
                idx += 1;
            }
        }
    }

    pub fn restore_mouse_bg(&mut self) {
        let mut idx = 0;
        for dy in 0..5 {
            for dx in 0..5 {
                let color = self.mouse_saved_pixels[idx];
                self.draw_pixel(self.mouse_x + dx, self.mouse_y + dy, color);
                idx += 1;
            }
        }
    }

    pub fn hide_cursor(&mut self) {
        self.restore_mouse_bg();
    }

    pub fn show_cursor(&mut self) {
        self.save_mouse_bg();
        self.draw_rect(self.mouse_x, self.mouse_y, 5, 5, self.mouse_color);
    }

    pub fn update_mouse_pos(&mut self, x: usize, y: usize, color: u32) {
        self.hide_cursor();

        self.mouse_x = x;
        self.mouse_y = y;
        self.mouse_color = color;

        self.show_cursor();
    }

    pub fn draw_rect(&mut self, x: usize, y: usize, width: usize, height: usize, color: u32) {
        for curr_y in y..y + height {
            for curr_x in x..x + width {
                self.draw_pixel(curr_x, curr_y, color);
            }
        }
    }

    pub fn draw_char(&mut self, x: usize, y: usize, c: char, fg_color: u32, bg_color: u32) {
        if let Some(glyph) = font8x8::BASIC_FONTS.get(c) {
            for (curr_y, row) in glyph.iter().enumerate() {
                for curr_x in 0..8 {
                    if (*row & (1 << curr_x)) != 0 {
                        self.draw_pixel(x + curr_x, y + curr_y, fg_color);
                    } else if bg_color != 0 {
                        // Background (0 = transparent)
                        self.draw_pixel(x + curr_x, y + curr_y, bg_color);
                    }
                }
            }
        }
    }

    pub fn fill_screen(&mut self, color: u32) {
        self.draw_rect(0, 0, self.width, self.height, color);
    }

    pub fn add_window(&mut self, title: &str, x: usize, y: usize, width: usize, height: usize, bg_color: u32) -> usize {
        let win = Window {
            x, y, width, height, title: String::from(title), bg_color,
            content: alloc::vec![bg_color; width * height],
        };
        self.windows.push(win);
        self.windows.len() - 1 // Return window ID
    }

    pub fn draw_pixel_win(&mut self, win_id: usize, x: usize, y: usize, color: u32) {
        if let Some(win) = self.windows.get_mut(win_id) {
            if x < win.width && y < win.height {
                win.content[y * win.width + x] = color;
            }
        }
    }

    pub fn draw_char_win(&mut self, win_id: usize, x: usize, y: usize, c: char, fg_color: u32, bg_color: u32) {
        let (win_x, win_TITLE_y) = if let Some(win) = self.windows.get(win_id) {
            (win.x, win.y + 30) // title_h = 30
        } else {
            return;
        };

        self.hide_cursor();

        if let Some(glyph) = font8x8::BASIC_FONTS.get(c) {
            for (curr_y, row) in glyph.iter().enumerate() {
                for curr_x in 0..8 {
                    if (*row & (1 << curr_x)) != 0 {
                        self.draw_pixel_win(win_id, x + curr_x, y + curr_y, fg_color);
                        self.draw_pixel(win_x + x + curr_x, win_TITLE_y + y + curr_y, fg_color);
                    } else if bg_color != 0 {
                        self.draw_pixel_win(win_id, x + curr_x, y + curr_y, bg_color);
                        self.draw_pixel(win_x + x + curr_x, win_TITLE_y + y + curr_y, bg_color);
                    }
                }
            }
        }

        self.show_cursor();
    }

    pub fn flush_window(&mut self, win_idx: usize) {
        self.hide_cursor();

        if win_idx >= self.windows.len() { 
            self.show_cursor();
            return; 
        }
        let (x, y, width, height) = {
            let win = &self.windows[win_idx];
            (win.x, win.y, win.width, win.height)
        };

        // Draw window content layer only!
        let title_h = 30;
        let bpp_bytes = self.bpp / 8;
        for curr_y in 0..height {
            let dest_y = y + title_h + curr_y;
            if dest_y >= self.height { break; }
            let mut byte_offset = dest_y * self.pitch + x * bpp_bytes;
            let win_content_row_offset = curr_y * width;
            for curr_x in 0..width {
                if x + curr_x >= self.width { break; }
                let color = self.windows[win_idx].content[win_content_row_offset + curr_x];
                self.framebuffer[byte_offset] = (color & 0xFF) as u8;
                self.framebuffer[byte_offset + 1] = ((color >> 8) & 0xFF) as u8;
                self.framebuffer[byte_offset + 2] = ((color >> 16) & 0xFF) as u8;
                byte_offset += bpp_bytes;
            }
        }

        self.show_cursor();
    }

    pub fn render_compositor(&mut self) {
        // Render desktop background
        self.fill_screen(self.bg_color);

        // Render all windows from back to front
        for win_idx in 0..self.windows.len() {
            // Borrow the window properties temporarily
            let (x, y, width, height, title) = {
                let win = &self.windows[win_idx];
                (win.x, win.y, win.width, win.height, win.title.clone())
            };
            
            // Draw title bar
            let title_h = 30;
            self.draw_rect(x, y, width, title_h, 0x000080);
            
            // Draw title text
            let mut text_x = x + 10;
            for c in title.chars() {
                self.draw_char(text_x, y + 11, c, 0xFFFFFF, 0x000080);
                text_x += 8;
            }
            
            // Draw window content layer
            let bpp_bytes = self.bpp / 8;
            for curr_y in 0..height {
                let dest_y = y + title_h + curr_y;
                if dest_y >= self.height { break; }
                let mut byte_offset = dest_y * self.pitch + x * bpp_bytes;
                let win_content_row_offset = curr_y * width;
                for curr_x in 0..width {
                    if x + curr_x >= self.width { break; }
                    let color = self.windows[win_idx].content[win_content_row_offset + curr_x];
                    self.framebuffer[byte_offset] = (color & 0xFF) as u8;
                    self.framebuffer[byte_offset + 1] = ((color >> 8) & 0xFF) as u8;
                    self.framebuffer[byte_offset + 2] = ((color >> 16) & 0xFF) as u8;
                    byte_offset += bpp_bytes;
                }
            }
        }

        // Render mouse cursor on top of everything
        self.save_mouse_bg();
        self.draw_rect(self.mouse_x, self.mouse_y, 5, 5, self.mouse_color);
    }
}

pub fn init(
    framebuffer_addr: u64,
    width: usize,
    height: usize,
    pitch: usize,
    bpp: usize,
    mapper: &mut impl Mapper<Size4KiB>,
    frame_allocator: &mut impl FrameAllocator<Size4KiB>,
) {
    let size = height * pitch;
    let start_page = Page::containing_address(VirtAddr::new(framebuffer_addr));
    let end_page = Page::containing_address(VirtAddr::new(framebuffer_addr + size as u64 - 1));

    // Map framebuffer pages using physical addresses directly mapped to identical virtual addresses
    for page in Page::range_inclusive(start_page, end_page) {
        let frame: PhysFrame = PhysFrame::containing_address(PhysAddr::new(page.start_address().as_u64()));
        let flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE;
        unsafe {
            // Ignore error if it's already mapped by the bootloader identity map
            let _ = mapper.map_to(page, frame, flags, frame_allocator).map(|t| t.flush());
        }
    }

    let context = GuiContext::new(framebuffer_addr, width, height, pitch, bpp);

    *GUI.lock() = Some(context);
}