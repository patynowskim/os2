use crate::ipc::Channel;
use alloc::sync::Arc;
use lazy_static::lazy_static;
use pc_keyboard::{layouts, DecodedKey, HandleControl, Keyboard, ScancodeSet1};
use spin::Mutex;
use x86_64::instructions::port::Port;

lazy_static! {
    pub static ref KEYBOARD_QUEUE: Channel<DecodedKey> = Channel::new(100);
    static ref KEYBOARD: Mutex<Keyboard<layouts::Us104Key, ScancodeSet1>> =
        Mutex::new(Keyboard::new(ScancodeSet1::new(), layouts::Us104Key, HandleControl::Ignore));
}

/// Push a scancode directly from the Interrupt Handler
pub(crate) fn enqueue_scancode(scancode: u8) {
    let mut keyboard = KEYBOARD.lock();
    if let Ok(Some(key_event)) = keyboard.add_byte(scancode) {
        if let Some(key) = keyboard.process_keyevent(key_event) {
            // Push via non-blocking async IPC!
            let _ = KEYBOARD_QUEUE.send(key);
        }
    }
}

/// Read asynchronously mapped keys.
pub async fn await_key() -> DecodedKey {
    KEYBOARD_QUEUE.receive().await
}
