//! Kernel log: serial port (COM1) + in-memory ring the UI and the AI can read.

use crate::sys::sync::IrqLock;
use alloc::collections::VecDeque;
use alloc::string::String;
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicBool, Ordering};

static SERIAL_OK: AtomicBool = AtomicBool::new(false);
static HEAP_READY: AtomicBool = AtomicBool::new(false);
pub static LOG: IrqLock<Option<VecDeque<String>>> = IrqLock::new(None);
const KEEP: usize = 400;

pub fn init_serial() {
    unsafe {
        use crate::arch::{inb, outb};
        let p = 0x3f8;
        outb(p + 1, 0x00);
        outb(p + 3, 0x80);
        outb(p, 0x01); // 115200
        outb(p + 1, 0x00);
        outb(p + 3, 0x03);
        outb(p + 2, 0xc7);
        outb(p + 4, 0x0b);
        // loopback test: if no UART is present (e.g. EliteDesk Mini without
        // the serial option), reads return 0xff and we stay silent.
        outb(p + 4, 0x1e);
        outb(p, 0xae);
        let ok = inb(p) == 0xae;
        outb(p + 4, 0x0f);
        SERIAL_OK.store(ok, Ordering::Relaxed);
    }
}

pub fn heap_ready() {
    *LOG.lock() = Some(VecDeque::with_capacity(KEEP));
    HEAP_READY.store(true, Ordering::Relaxed);
}

struct Serial;
impl Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if !SERIAL_OK.load(Ordering::Relaxed) {
            return Ok(());
        }
        for b in s.bytes() {
            unsafe {
                let mut spins = 0;
                while crate::arch::inb(0x3f8 + 5) & 0x20 == 0 && spins < 100_000 {
                    spins += 1;
                }
                if b == b'\n' {
                    crate::arch::outb(0x3f8, b'\r');
                }
                crate::arch::outb(0x3f8, b);
            }
        }
        Ok(())
    }
}

pub fn serial_fmt(args: fmt::Arguments) {
    let _ = Serial.write_fmt(args);
}

pub fn log(level: &str, args: fmt::Arguments) {
    let ms = crate::time::uptime_ms();
    let _ = write!(Serial, "[{:>6}.{:03}] {} {}\n", ms / 1000, ms % 1000, level, args);
    if HEAP_READY.load(Ordering::Relaxed) {
        let mut line = String::new();
        let _ = write!(line, "{:>5}.{:03} {} {}", ms / 1000, ms % 1000, level, args);
        if let Some(q) = LOG.lock().as_mut() {
            if q.len() >= KEEP {
                q.pop_front();
            }
            q.push_back(line);
        }
    }
}

pub fn tail(n: usize) -> alloc::vec::Vec<String> {
    match LOG.lock().as_ref() {
        Some(q) => q.iter().rev().take(n).rev().cloned().collect(),
        None => alloc::vec::Vec::new(),
    }
}

#[macro_export]
macro_rules! info {
    ($($t:tt)*) => { $crate::sys::log::log("INFO", format_args!($($t)*)) };
}
#[macro_export]
macro_rules! warn {
    ($($t:tt)*) => { $crate::sys::log::log("WARN", format_args!($($t)*)) };
}
