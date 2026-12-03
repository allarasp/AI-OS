//! Local APIC (xAPIC or x2APIC) and I/O APIC.

use super::msr;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

static X2: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0xfee0_0000);
/// LAPIC timer ticks per millisecond (divide-by-16), measured at boot.
pub static TICKS_PER_MS: AtomicU32 = AtomicU32::new(0);
pub static TICK_HZ: AtomicU32 = AtomicU32::new(250);
/// Monotonic counter of timer interrupts.
pub static JIFFIES: AtomicU64 = AtomicU64::new(0);

const ID: u32 = 0x20;
const EOI: u32 = 0xb0;
const SVR: u32 = 0xf0;
const LVT_TIMER: u32 = 0x320;
const TIMER_INIT: u32 = 0x380;
const TIMER_CUR: u32 = 0x390;
const TIMER_DIV: u32 = 0x3e0;

fn read(reg: u32) -> u32 {
    if X2.load(Ordering::Relaxed) {
        unsafe { msr::read(0x800 + (reg >> 4)) as u32 }
    } else {
        unsafe { core::ptr::read_volatile((BASE.load(Ordering::Relaxed) + reg as u64) as *const u32) }
    }
}

fn write(reg: u32, v: u32) {
    if X2.load(Ordering::Relaxed) {
        unsafe { msr::write(0x800 + (reg >> 4), v as u64) }
    } else {
        unsafe { core::ptr::write_volatile((BASE.load(Ordering::Relaxed) + reg as u64) as *mut u32, v) }
    }
}

pub fn eoi() {
    write(EOI, 0);
}

pub fn id() -> u32 {
    if X2.load(Ordering::Relaxed) {
        read(ID)
    } else {
        read(ID) >> 24
    }
}

pub fn is_x2apic() -> bool {
    X2.load(Ordering::Relaxed)
}

pub fn init() {
    unsafe {
        let base = msr::read(msr::IA32_APIC_BASE);
        X2.store(base & (1 << 10) != 0, Ordering::Relaxed);
        BASE.store(base & 0xf_ffff_f000, Ordering::Relaxed);
        msr::write(msr::IA32_APIC_BASE, base | (1 << 11));
    }
    write(SVR, 0x100 | super::idt::VEC_SPURIOUS as u32);
    // Calibrate the timer against the (already calibrated) TSC: 10 ms.
    write(TIMER_DIV, 0x3);
    write(LVT_TIMER, 1 << 16); // masked
    write(TIMER_INIT, u32::MAX);
    crate::time::spin_us(10_000);
    let elapsed = u32::MAX - read(TIMER_CUR);
    write(TIMER_INIT, 0);
    TICKS_PER_MS.store((elapsed / 10).max(1), Ordering::Relaxed);
}

/// Enable the local APIC on an application processor (no timer).
pub fn init_ap() {
    unsafe {
        let base = msr::read(msr::IA32_APIC_BASE);
        if X2.load(Ordering::Relaxed) && base & (1 << 10) == 0 {
            msr::write(msr::IA32_APIC_BASE, base | (1 << 10) | (1 << 11));
        }
    }
    write(SVR, 0x100 | super::idt::VEC_SPURIOUS as u32);
    write(0x80, 0); // TPR: accept everything
}

/// Send an inter-processor interrupt (`icr_low` = vector | delivery mode).
pub fn send_ipi(dest: u32, icr_low: u32) {
    if X2.load(Ordering::Relaxed) {
        unsafe { msr::write(0x830, ((dest as u64) << 32) | icr_low as u64) };
    } else {
        write(0x310, dest << 24);
        write(0x300, icr_low);
        for _ in 0..100_000 {
            if read(0x300) & (1 << 12) == 0 {
                break;
            }
            core::hint::spin_loop();
        }
    }
}

/// Mask and stop the local timer.
pub fn stop() {
    write(LVT_TIMER, 1 << 16);
    write(TIMER_INIT, 0);
}

pub fn start_timer(hz: u32) {
    let hz = hz.clamp(10, 2000);
    TICK_HZ.store(hz, Ordering::Relaxed);
    let count = TICKS_PER_MS.load(Ordering::Relaxed) as u64 * 1000 / hz as u64;
    write(TIMER_DIV, 0x3);
    write(LVT_TIMER, (1 << 17) | super::idt::VEC_TIMER as u32); // periodic
    write(TIMER_INIT, count.max(1) as u32);
}

pub fn timer_irq() {
    JIFFIES.fetch_add(1, Ordering::Relaxed);
}

// ---------------------------------------------------------------- I/O APIC

pub struct IoApic {
    pub base: u64,
    pub gsi_base: u32,
}

impl IoApic {
    fn reg(&self, r: u32) -> *mut u32 {
        (self.base + r as u64) as *mut u32
    }
    fn read(&self, idx: u32) -> u32 {
        unsafe {
            core::ptr::write_volatile(self.reg(0), idx);
            core::ptr::read_volatile(self.reg(0x10))
        }
    }
    fn write(&self, idx: u32, v: u32) {
        unsafe {
            core::ptr::write_volatile(self.reg(0), idx);
            core::ptr::write_volatile(self.reg(0x10), v);
        }
    }
    pub fn max_entries(&self) -> u32 {
        ((self.read(1) >> 16) & 0xff) + 1
    }
    pub fn mask_all(&self) {
        for i in 0..self.max_entries() {
            self.write(0x10 + 2 * i, 1 << 16);
        }
    }
    /// Route a GSI to `vector` on the CPU with `apic_id`.
    pub fn route(&self, gsi: u32, vector: u8, apic_id: u32, level: bool, active_low: bool) {
        let i = gsi - self.gsi_base;
        let mut lo = vector as u32;
        if active_low {
            lo |= 1 << 13;
        }
        if level {
            lo |= 1 << 15;
        }
        self.write(0x10 + 2 * i + 1, apic_id << 24);
        self.write(0x10 + 2 * i, lo);
    }
}
