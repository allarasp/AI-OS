//! Live telemetry: what the machine is doing right now. Sampled by the main
//! loop; read by the UI, the optimizer and the AI.

use crate::arch::msr;
use crate::sys::sync::IrqLock;
use core::sync::atomic::{AtomicU64, Ordering};

/// TSC cycles spent halted in the idle loop.
pub static IDLE_CYCLES: AtomicU64 = AtomicU64::new(0);

pub const HIST: usize = 120;

#[derive(Clone, Copy)]
pub struct Sample {
    pub load_pct: u32,
    pub eff_mhz: u32,
    pub temp_c: Option<u32>,
    pub pkg_watts_x10: Option<u32>,
    pub mem_used: u64,
    pub frame_us: u32,
}

pub struct Telemetry {
    pub hist: [Sample; HIST],
    pub n: usize,
    pub last: Sample,
    last_tsc: u64,
    last_idle: u64,
    last_aperf: Option<(u64, u64)>,
    last_energy: Option<u64>,
    energy_unit_uj: Option<f32>,
    /// cumulative package energy (raw units) and the counter's last value,
    /// for per-request energy (the 32-bit counter wraps every few hours)
    acc: u64,
    acc_last: Option<u64>,
    tj_max: Option<u32>,
    pub samples: u64,
}

const ZERO: Sample = Sample { load_pct: 0, eff_mhz: 0, temp_c: None, pkg_watts_x10: None, mem_used: 0, frame_us: 0 };

pub static TELEMETRY: IrqLock<Telemetry> = IrqLock::new(Telemetry {
    hist: [ZERO; HIST],
    n: 0,
    last: ZERO,
    last_tsc: 0,
    last_idle: 0,
    last_aperf: None,
    last_energy: None,
    energy_unit_uj: None,
    acc: 0,
    acc_last: None,
    tj_max: None,
    samples: 0,
});

pub static FRAME_US: AtomicU64 = AtomicU64::new(0);

pub fn init() {
    let mut t = TELEMETRY.lock();
    t.last_tsc = crate::arch::rdtsc();
    if crate::hw::machine().is_virtual() {
        // Hypervisors return fabricated thermal/energy MSRs; trust none.
        return;
    }
    t.tj_max = msr::read_safe(msr::MSR_TEMPERATURE_TARGET).map(|v| ((v >> 16) & 0xff) as u32).filter(|&v| v > 50 && v < 130);
    t.energy_unit_uj = msr::read_safe(msr::MSR_RAPL_POWER_UNIT).map(|v| {
        let esu = (v >> 8) & 0x1f;
        1_000_000.0 / (1u64 << esu) as f32
    });
    t.last_energy = msr::read_safe(msr::MSR_PKG_ENERGY_STATUS).map(|v| v & 0xffff_ffff);
    t.acc_last = t.last_energy;
    t.last_aperf = aperf_mperf();
}

fn aperf_mperf() -> Option<(u64, u64)> {
    Some((msr::read_safe(msr::IA32_APERF)?, msr::read_safe(msr::IA32_MPERF)?))
}

fn accumulate(t: &mut Telemetry) -> Option<f64> {
    let unit = t.energy_unit_uj?;
    let last = t.acc_last?;
    let e = msr::read_safe(msr::MSR_PKG_ENERGY_STATUS)? & 0xffff_ffff;
    t.acc += if e >= last { e - last } else { e + (1u64 << 32) - last };
    t.acc_last = Some(e);
    Some(t.acc as f64 * unit as f64)
}

/// Package energy used since boot, in microjoules (None when the CPU's
/// RAPL counter is unavailable or untrusted, e.g. under a hypervisor).
/// Callable from any core; the difference of two readings is the energy
/// of what ran in between (the whole package, idle included).
pub fn energy_uj() -> Option<f64> {
    accumulate(&mut TELEMETRY.lock())
}

pub fn sample() {
    let mut t = TELEMETRY.lock();
    let _ = accumulate(&mut t);
    let now = crate::arch::rdtsc();
    let idle = IDLE_CYCLES.load(Ordering::Relaxed);
    let dt = now.saturating_sub(t.last_tsc).max(1);
    let di = idle.saturating_sub(t.last_idle);
    let load = 100u64.saturating_sub(di * 100 / dt) as u32;

    let mut eff_mhz = 0;
    let virt = crate::hw::machine().is_virtual();
    if let Some((a, m)) = if virt { None } else { aperf_mperf() } {
        if let Some((la, lm)) = t.last_aperf {
            let da = a.wrapping_sub(la);
            let dm = m.wrapping_sub(lm);
            if dm > 0 {
                eff_mhz = (crate::time::tsc_hz() as u128 * da as u128 / dm as u128 / 1_000_000) as u32;
            }
        }
        t.last_aperf = Some((a, m));
    }
    let temp_c = match (t.tj_max, if virt { None } else { msr::read_safe(msr::IA32_PACKAGE_THERM_STATUS).or_else(|| msr::read_safe(msr::IA32_THERM_STATUS)) }) {
        (Some(tj), Some(v)) if v & (1 << 31) != 0 => Some(tj.saturating_sub(((v >> 16) & 0x7f) as u32)),
        _ => None,
    };
    let mut watts = None;
    if let (Some(unit), Some(le)) = (t.energy_unit_uj, t.last_energy) {
        if let Some(e) = msr::read_safe(msr::MSR_PKG_ENERGY_STATUS) {
            let e = e & 0xffff_ffff;
            let de = if e >= le { e - le } else { e + (1u64 << 32) - le };
            let secs = dt as f32 / crate::time::tsc_hz() as f32;
            let w = de as f32 * unit / 1_000_000.0 / secs;
            watts = Some((w * 10.0) as u32);
            t.last_energy = Some(e);
        }
    }
    let s = Sample {
        load_pct: load.min(100),
        eff_mhz,
        temp_c,
        pkg_watts_x10: watts,
        mem_used: {
            let p = crate::mm::regions::PHYS.lock();
            p.total_bytes - p.free_bytes
        },
        frame_us: FRAME_US.load(Ordering::Relaxed) as u32,
    };
    t.last_tsc = now;
    t.last_idle = idle;
    let n = t.n;
    t.hist[n % HIST] = s;
    t.n = n + 1;
    t.last = s;
    t.samples += 1;
}

pub fn last() -> Sample {
    TELEMETRY.lock().last
}

/// Most recent `k` load samples, oldest first.
pub fn history(k: usize) -> alloc::vec::Vec<Sample> {
    let t = TELEMETRY.lock();
    let k = k.min(t.n).min(HIST);
    (t.n - k..t.n).map(|i| t.hist[i % HIST]).collect()
}
