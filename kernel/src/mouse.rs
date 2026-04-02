use crate::ipc::Channel;
use spin::Mutex;
use x86_64::instructions::port::Port;
use lazy_static::lazy_static;

lazy_static! {
    pub static ref MOUSE_QUEUE: Channel<(i32, i32, bool, bool, bool)> = Channel::new(100);
    static ref MOUSE_STATE: Mutex<MouseState> = Mutex::new(MouseState::new());
}

pub static MOUSE_X: spin::Mutex<i32> = spin::Mutex::new(400);
pub static MOUSE_Y: spin::Mutex<i32> = spin::Mutex::new(300);

struct MouseState {
    cycle: u8,
    packet: [u8; 3],
}

impl MouseState {
    pub const fn new() -> Self {
        Self {
            cycle: 0,
            packet: [0; 3],
        }
    }

    pub fn process_byte(&mut self, byte: u8) {
        match self.cycle {
            0 => {
                // Ensure bit 3 of the first byte is set. If not, out of sync!
                if (byte & 0x08) != 0 {
                    self.packet[0] = byte;
                    self.cycle = 1;
                }
            }
            1 => {
                self.packet[1] = byte;
                self.cycle = 2;
            }
            2 => {
                self.packet[2] = byte;
                self.cycle = 0; // ready for next packet

                let b0 = self.packet[0];
                let b1 = self.packet[1];
                let b2 = self.packet[2];

                // X Delta (if X sign bit is 1, fill upper byte with 1s)
                let x_delta = if (b0 & 0x10) != 0 {
                    (b1 as i32) - 256
                } else {
                    b1 as i32
                };

                // Y Delta is inverted in screen space.
                let y_delta = if (b0 & 0x20) != 0 {
                    (b2 as i32) - 256
                } else {
                    b2 as i32
                };

                let left_btn = (b0 & 0x01) != 0;
                let right_btn = (b0 & 0x02) != 0;
                let mid_btn = (b0 & 0x04) != 0;

                // Push via non-blocking IPC
                let _ = MOUSE_QUEUE.send((x_delta, -y_delta, left_btn, right_btn, mid_btn));
            }
            _ => self.cycle = 0,
        }
    }
}

pub fn init() {
    let mut port_64 = Port::<u8>::new(0x64);
    let mut port_60 = Port::<u8>::new(0x60);

    unsafe {
        // 1. Flush any pending output bytes from PS/2 Controller before doing config
        while (port_64.read() & 1) == 1 {
            port_60.read();
        }

        // 2. Enable Auxiliary Device & Keyboard
        wait_write(&mut port_64);
        port_64.write(0xA8); // Enable Mouse
        wait_write(&mut port_64);
        port_64.write(0xAE); // Enable Keyboard

        // 3. Read Compaq Status Byte
        wait_write(&mut port_64);
        port_64.write(0x20);
        wait_read(&mut port_64);
        let mut status = port_60.read();

        // 4. Enable IRQ1 (bit 0) and IRQ12 (bit 1), clear clock disables (bits 4, 5)
        status |= 0x03; // Enable IRQs
        status &= !0x30; // Clear disable clocks

        // 5. Write Compaq Status Byte
        wait_write(&mut port_64);
        port_64.write(0x60);
        wait_write(&mut port_64);
        port_60.write(status);

        // 6. Tell mouse to use default settings
        write_mouse(&mut port_64, &mut port_60, 0xF6);

        // 7. Tell mouse to enable data reporting
        write_mouse(&mut port_64, &mut port_60, 0xF4);

        // 8. Flush again
        while (port_64.read() & 1) == 1 {
            port_60.read(); // Read any leftover ACKs or data
        }
    }
}

fn wait_write(port_64: &mut Port<u8>) {
    let mut timeout = 100_000;
    while timeout > 0 {
        if (unsafe { port_64.read() } & 2) == 0 {
            break;
        }
        timeout -= 1;
    }
}

fn wait_read(port_64: &mut Port<u8>) {
    let mut timeout = 100_000;
    while timeout > 0 {
        if (unsafe { port_64.read() } & 1) == 1 {
            break;
        }
        timeout -= 1;
    }
}

fn write_mouse(port_64: &mut Port<u8>, port_60: &mut Port<u8>, data: u8) {
    wait_write(port_64);
    unsafe { port_64.write(0xD4); } // Send to Aux
    wait_write(port_64);
    unsafe { port_60.write(data); }
    wait_read(port_64);
    unsafe { port_60.read(); } // Read ACK
}

/// Push a packet byte dynamically from the IRQ12 handler
pub(crate) fn enqueue_packet(byte: u8) {
    MOUSE_STATE.lock().process_byte(byte);
}
