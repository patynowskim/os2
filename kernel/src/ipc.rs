use alloc::sync::Arc;
use core::{
    future::Future,
    pin::Pin,
    sync::atomic::{AtomicBool, Ordering},
    task::{Context, Poll, Waker},
};
use crossbeam_queue::ArrayQueue;

pub struct Channel<T> {
    queue: ArrayQueue<T>,
    // State of the waker to avoid spinlocks where possible
    waker_lock: AtomicBool,
    waker: spin::Mutex<Option<Waker>>,
}

impl<T> Channel<T> {
    pub fn new(capacity: usize) -> Self {
        Channel {
            queue: ArrayQueue::new(capacity),
            waker_lock: AtomicBool::new(false),
            waker: spin::Mutex::new(None),
        }
    }

    /// Non-blocking send from inside a task or interrupt.
    /// If receiving task is waiting, it will be woken up!
    pub fn send(&self, message: T) -> Result<(), T> {
        let res = self.queue.push(message);
        if res.is_ok() {
            // Wake the sleeping task if it exists
            if let Some(waker) = self.waker.lock().take() {
                waker.wake();
            }
        }
        res
    }

    /// Asynchronous receive that tasks can `.await` on.
    pub fn receive(&self) -> ReceiveFuture<T> {
        ReceiveFuture { channel: self }
    }
}

pub struct ReceiveFuture<'a, T> {
    channel: &'a Channel<T>,
}

impl<'a, T> Future for ReceiveFuture<'a, T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // Fast path: try to pop immediately
        if let Some(msg) = self.channel.queue.pop() {
            return Poll::Ready(msg);
        }

        // Slow path: register waker
        *self.channel.waker.lock() = Some(cx.waker().clone());

        // Double-check queue to avoid race condition where a message was 
        // pushed right before we locked the waker.
        if let Some(msg) = self.channel.queue.pop() {
            // Unregister waker just to be clean
            self.channel.waker.lock().take();
            Poll::Ready(msg)
        } else {
            Poll::Pending
        }
    }
}
