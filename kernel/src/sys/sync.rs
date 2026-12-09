//! Synchronisation primitives.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

/// Spinlock that also disables interrupts while held, so it is safe to share
/// between interrupt handlers and normal code on the same CPU.
pub struct IrqLock<T> {
    locked: AtomicBool,
    data: UnsafeCell<T>,
}

unsafe impl<T: Send> Sync for IrqLock<T> {}
unsafe impl<T: Send> Send for IrqLock<T> {}

pub struct Guard<'a, T> {
    lock: &'a IrqLock<T>,
    irq_was_on: bool,
}

impl<T> IrqLock<T> {
    pub const fn new(v: T) -> Self {
        IrqLock { locked: AtomicBool::new(false), data: UnsafeCell::new(v) }
    }

    pub fn lock(&self) -> Guard<'_, T> {
        let irq_was_on = crate::arch::interrupts_enabled();
        crate::arch::interrupts_disable();
        while self.locked.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            while self.locked.load(Ordering::Relaxed) {
                core::hint::spin_loop();
            }
        }
        Guard { lock: self, irq_was_on }
    }

    pub fn try_lock(&self) -> Option<Guard<'_, T>> {
        let irq_was_on = crate::arch::interrupts_enabled();
        crate::arch::interrupts_disable();
        if self.locked.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_ok() {
            Some(Guard { lock: self, irq_was_on })
        } else {
            if irq_was_on {
                crate::arch::interrupts_enable();
            }
            None
        }
    }

    /// For panic paths only.
    pub unsafe fn force_unlock(&self) {
        self.locked.store(false, Ordering::Release);
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.lock.data.get() }
    }
}
impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.lock.data.get() }
    }
}
impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        self.lock.locked.store(false, Ordering::Release);
        if self.irq_was_on {
            crate::arch::interrupts_enable();
        }
    }
}

/// Fixed-capacity single-producer/single-consumer ring (IRQ -> main loop).
pub struct Ring<T: Copy, const N: usize> {
    buf: UnsafeCell<[T; N]>,
    head: core::sync::atomic::AtomicUsize,
    tail: core::sync::atomic::AtomicUsize,
}
unsafe impl<T: Copy + Send, const N: usize> Sync for Ring<T, N> {}

impl<T: Copy, const N: usize> Ring<T, N> {
    pub const fn new(init: T) -> Self {
        Ring { buf: UnsafeCell::new([init; N]), head: core::sync::atomic::AtomicUsize::new(0), tail: core::sync::atomic::AtomicUsize::new(0) }
    }
    pub fn push(&self, v: T) -> bool {
        let h = self.head.load(Ordering::Relaxed);
        let t = self.tail.load(Ordering::Acquire);
        if h.wrapping_sub(t) >= N {
            return false;
        }
        unsafe { (*self.buf.get())[h % N] = v };
        self.head.store(h.wrapping_add(1), Ordering::Release);
        true
    }
    pub fn is_empty(&self) -> bool {
        self.head.load(Ordering::Acquire) == self.tail.load(Ordering::Acquire)
    }
    pub fn pop(&self) -> Option<T> {
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        if t == h {
            return None;
        }
        let v = unsafe { (*self.buf.get())[t % N] };
        self.tail.store(t.wrapping_add(1), Ordering::Release);
        Some(v)
    }
}
