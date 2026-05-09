#![no_std]

use core::arch::asm;

#[inline(always)]
pub fn sys_write(fd: u64, buf: &[u8]) -> usize {
    let mut ret: usize;
    unsafe {
        asm!("int 0x80", inout("rax") 1u64 => ret, in("rdi") fd, in("rsi") buf.as_ptr(), in("rdx") buf.len(), options(nostack, preserves_flags));
    }
    ret
}

#[inline(always)]
pub fn sys_yield() {
    unsafe { asm!("int 0x80", in("rax") 2, options(nostack, preserves_flags)); }
}

#[inline(always)]
pub fn sys_exit() -> ! {
    unsafe { asm!("int 0x80", in("rax") 3, options(noreturn)); }
}

#[inline(always)]
pub fn sys_send(target_pid: u64, buf: &[u8]) -> usize {
    let mut ret: usize;
    unsafe {
        asm!("int 0x80", inout("rax") 4u64 => ret, in("rdi") target_pid, in("rsi") buf.as_ptr(), in("rdx") buf.len(), options(nostack, preserves_flags));
    }
    ret
}

#[inline(always)]
pub fn sys_recv(buf: &mut [u8]) -> usize {
    let mut ret: usize;
    unsafe {
        asm!("int 0x80", inout("rax") 5u64 => ret, in("rdi") buf.as_mut_ptr(), in("rsi") buf.len(), options(nostack, preserves_flags));
    }
    ret
}

#[inline(always)]
pub fn sys_map_window(win_id: usize) -> *mut u32 {
    let mut ret: u64;
    unsafe {
        asm!("int 0x80", inout("rax") 6u64 => ret, in("rdi") win_id, options(nostack, preserves_flags));
    }
    ret as *mut u32
}

#[inline(always)]
pub fn sys_invalidate_window(win_id: usize) {
    unsafe {
        asm!("int 0x80", inout("rax") 7u64 => _, in("rdi") win_id, options(nostack, preserves_flags));
    }
}

#[inline(always)]
pub fn sys_uptime() -> u64 {
    let mut ret: u64;
    unsafe {
        asm!("int 0x80", inout("rax") 8u64 => ret, options(nostack, preserves_flags));
    }
    ret
}

pub struct Printer;
impl core::fmt::Write for Printer {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        sys_write(1, s.as_bytes());
        Ok(())
    }
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        let _ = core::fmt::Write::write_fmt(&mut $crate::Printer, core::format_args!($($arg)*));
    };
}

#[macro_export]
macro_rules! println {
    () => ($crate::print!("\n"));
    ($($arg:tt)*) => ($crate::print!("{}\n", core::format_args!($($arg)*)));
}

pub struct SharedWindow {
    id: usize,
    width: usize,
    height: usize,
    buffer: *mut u32,
}

impl SharedWindow {
    pub fn new(id: usize, width: usize, height: usize) -> Self {
        let ptr = sys_map_window(id);
        Self { id, width, height, buffer: ptr }
    }
    pub fn ready(&self) -> bool { !self.buffer.is_null() }
    pub fn draw_pixel(&mut self, x: usize, y: usize, color: u32) {
        if x < self.width && y < self.height && self.ready() {
            unsafe { *self.buffer.add(y * self.width + x) = color; }
        }
    }
    pub fn draw_rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        for dy in 0..h {
            for dx in 0..w { self.draw_pixel(x + dx, y + dy, color); }
        }
    }
    pub fn invalidate(&self) { sys_invalidate_window(self.id); }
}

pub enum Event {
    Mouse { dx: i32, dy: i32, buttons: u8 },
    Key(char),
    Unknown,
}

pub struct EventQueue {
    buffer: [u8; 1024],
    len: usize,
    pos: usize,
}

impl EventQueue {
    pub const fn new() -> Self {
        Self { buffer: [0; 1024], len: 0, pos: 0 }
    }

    pub fn poll(&mut self) -> Option<Event> {
        if self.pos >= self.len {
            self.len = sys_recv(&mut self.buffer);
            self.pos = 0;
            if self.len == 0 {
                return None;
            }
        }

        if let Ok(msg) = core::str::from_utf8(&self.buffer[self.pos..self.len]) {
            if msg.starts_with("WM_MOUSE:") {
                let end_idx = msg.find('\n').unwrap_or(msg.len());
                let mouse_msg = &msg[..end_idx];
                self.pos += end_idx + if end_idx < msg.len() { 1 } else { 0 };

                let mut parts = mouse_msg.split(':');
                parts.next(); // Skip WM_MOUSE
                if let (Some(dxi), Some(dyi), Some(l_str)) = (parts.next(), parts.next(), parts.next()) {
                    if let (Ok(dx), Ok(dy), Ok(buttons)) = (dxi.parse::<i32>(), dyi.parse::<i32>(), l_str.parse::<u8>()) {
                        return Some(Event::Mouse { dx, dy, buttons });
                    }
                }
            } else if let Some(c) = msg.chars().next() {
                self.pos += c.len_utf8();
                return Some(Event::Key(c));
            }
        }
        
        self.pos = self.len;
        Some(Event::Unknown)
    }
}
