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

pub static CALIBRATION: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

pub fn calibration_source() -> &'static str {
    ["none", "ACPI PM timer", "PIT", "CPUID"][CALIBRATION.load(Ordering::Relaxed) as usize]
}

/// Read the ACPI PM timer (3.579545 MHz), masked to 24 bits so both the
/// 24- and 32-bit variants wrap the same way.
fn pm_read(port: u16) -> u32 {
    unsafe { crate::arch::inl(port) & 0xff_ffff }
}

/// Measure TSC cycles over `ticks` PM-timer ticks. None if the timer is dead.
fn pm_window(port: u16, ticks: u32) -> Option<u64> {
    let start = pm_read(port);
    // wait for an edge so we start at a tick boundary
    let mut guard = 0u32;
    let mut t0 = start;
    while t0 == start {
        t0 = pm_read(port);
        guard += 1;
        if guard > 5_000_000 {
            return None;
        }
    }
    let c0 = crate::arch::rdtsc();
    loop {
        let t = pm_read(port);
        let elapsed = t.wrapping_sub(t0) & 0xff_ffff;
        if elapsed >= ticks {
            return Some(crate::arch::rdtsc() - c0);
        }
        guard += 1;
        if guard > 200_000_000 {
            return None;
        }
    }
}

/// Measure the TSC frequency. Preference: ACPI PM timer (always clocked),
/// then the PIT (which Skylake-era firmware may clock-gate, so it has a
/// timeout), then the frequency CPUID reports.
pub fn calibrate(pm_port: Option<u16>, cpuid_hz: u64) -> u64 {
    let mut hz = 0u64;
    if let Some(port) = pm_port {
        // 3 x 20 ms windows, take the median
        let mut v = [0u64; 3];
        let mut ok = true;
        for x in v.iter_mut() {
            match pm_window(port, 71_591) {
                Some(c) => *x = c * 50,
                None => ok = false,
            }
        }
        if ok {
            v.sort_unstable();
            hz = v[1];
            CALIBRATION.store(1, Ordering::Relaxed);
        }
    }
    if hz == 0 {
        let mut v = [0u64; 3];
        let mut ok = true;
        for x in v.iter_mut() {
            let a = crate::arch::rdtsc();
            if !crate::arch::pit::wait_us(20_000) {
                ok = false;
                break;
            }
            *x = (crate::arch::rdtsc() - a) * 50;
        }
        if ok {
            v.sort_unstable();
            hz = v[1];
            CALIBRATION.store(2, Ordering::Relaxed);
        }
    }
    if hz == 0 && cpuid_hz != 0 {
        hz = cpuid_hz;
        CALIBRATION.store(3, Ordering::Relaxed);
    }
    if hz == 0 {
        hz = 2_000_000_000; // last resort, keeps the system usable
    }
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
