//! Time keeping on the invariant TSC.

use core::sync::atomic::{AtomicU64, Ordering};

pub static TSC_HZ: AtomicU64 = AtomicU64::new(0);
static TSC_BOOT: AtomicU64 = AtomicU64::new(0);
/// Wall-clock seconds since epoch at boot (from UEFI runtime GetTime).
pub static WALL_AT_BOOT: AtomicU64 = AtomicU64::new(0);

/// Uptime counts from the moment the firmware started our image.
pub fn mark_boot_at(tsc: u64) {
    TSC_BOOT.store(tsc, Ordering::Relaxed);
}

/// Measure TSC frequency against the PIT (50 ms window).
pub fn calibrate() -> u64 {
    let mut best = u64::MAX;
    // take the minimum of a few short runs to reject SMI/VM noise
    let mut samples = [0u64; 3];
    for s in samples.iter_mut() {
        let a = crate::arch::rdtsc();
        crate::arch::pit::wait_us(20_000);
        let b = crate::arch::rdtsc();
        *s = (b - a) * 50;
        best = best.min(*s);
    }
    samples.sort_unstable();
    let hz = samples[1];
    TSC_HZ.store(hz, Ordering::Relaxed);
    hz
}

pub fn tsc_hz() -> u64 {
    TSC_HZ.load(Ordering::Relaxed).max(1)
}

pub fn uptime_ms() -> u64 {
    let hz = TSC_HZ.load(Ordering::Relaxed);
    if hz == 0 {
        return 0;
    }
    let d = crate::arch::rdtsc().saturating_sub(TSC_BOOT.load(Ordering::Relaxed));
    (d as u128 * 1000 / hz as u128) as u64
}

pub fn now_us() -> u64 {
    let d = crate::arch::rdtsc().saturating_sub(TSC_BOOT.load(Ordering::Relaxed));
    (d as u128 * 1_000_000 / tsc_hz() as u128) as u64
}

pub fn cycles_to_ns(c: u64) -> u64 {
    (c as u128 * 1_000_000_000 / tsc_hz() as u128) as u64
}

pub fn spin_us(us: u64) {
    let end = crate::arch::rdtsc() + us * tsc_hz() / 1_000_000;
    while crate::arch::rdtsc() < end {
        core::hint::spin_loop();
    }
}

/// Days-from-civil (Howard Hinnant). Converts a UEFI date to unix time.
pub fn unix_from(y: i64, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> u64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = (m as u64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe as i64 - 719468;
    days as u64 * 86400 + hh as u64 * 3600 + mm as u64 * 60 + ss as u64
}

pub fn wall_now() -> u64 {
    WALL_AT_BOOT.load(Ordering::Relaxed) + uptime_ms() / 1000
}

/// (hour, minute, second) of the current wall time, UTC.
pub fn hms() -> (u32, u32, u32) {
    let t = wall_now() % 86400;
    ((t / 3600) as u32, (t / 60 % 60) as u32, (t % 60) as u32)
}
