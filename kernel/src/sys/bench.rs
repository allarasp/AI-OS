//! Built-in micro-benchmarks. The optimizer and the AI use them as the
//! ground truth: a change is kept only if the numbers say it helped.

use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, Default, Debug)]
pub struct Result {
    /// memcpy bandwidth, MB/s
    pub copy_mbs: u32,
    /// dependent-load latency over a working set larger than L3, picoseconds
    pub lat_ps: u32,
    /// integer throughput, million mixed ops/s
    pub int_mops: u32,
    /// L1-resident streaming sum, MB/s
    pub l1_mbs: u32,
    /// integer throughput summed over all cores
    pub mt_int_mops: u32,
    /// aggregate memcpy bandwidth with every core copying
    pub mt_copy_mbs: u32,
    pub cores: u32,
    pub took_ms: u32,
}

impl Result {
    /// Relative score against a reference (100 = same).
    pub fn score_vs(&self, base: &Result) -> u32 {
        let r = |a: u32, b: u32| if b == 0 { 1.0 } else { a as f32 / b as f32 };
        let s = (r(self.copy_mbs, base.copy_mbs) + r(base.lat_ps, self.lat_ps) + r(self.int_mops, base.int_mops) + r(self.l1_mbs, base.l1_mbs) + r(self.mt_int_mops, base.mt_int_mops) + r(self.mt_copy_mbs, base.mt_copy_mbs)) / 6.0;
        (s * 100.0) as u32
    }
}

fn xorshift(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

pub struct Sizes {
    pub copy_bytes: usize,
    pub chase_bytes: usize,
    pub chase_steps: usize,
    pub int_iters: u64,
}

pub fn sizes() -> Sizes {
    if crate::hw::machine().is_virtual() {
        Sizes { copy_bytes: 8 << 20, chase_bytes: 16 << 20, chase_steps: 300_000, int_iters: 5_000_000 }
    } else {
        Sizes { copy_bytes: 32 << 20, chase_bytes: 64 << 20, chase_steps: 4_000_000, int_iters: 100_000_000 }
    }
}

pub fn run() -> Result {
    let sz = sizes();
    let t0 = crate::arch::rdtsc();
    let mut r = Result::default();
    let hz = crate::time::tsc_hz() as u128;

    // --- memcpy bandwidth (best of 3)
    {
        let src = vec![0x5au8; sz.copy_bytes];
        let mut dst = vec![0u8; sz.copy_bytes];
        let mut best = u64::MAX;
        for _ in 0..3 {
            let a = crate::arch::rdtsc();
            dst.copy_from_slice(&src);
            let b = crate::arch::rdtsc();
            core::hint::black_box(&dst);
            best = best.min(b - a);
        }
        r.copy_mbs = (sz.copy_bytes as u128 * hz / best.max(1) as u128 / 1_000_000) as u32;
    }

    // --- dependent-load latency: one random cycle (Sattolo) through memory
    {
        let n = sz.chase_bytes / 8;
        let mut next: Vec<u64> = (0..n as u64).collect();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        // use 64-byte strides so every hop is a new cache line
        let lines = n / 8;
        let mut order: Vec<u32> = (0..lines as u32).collect();
        for i in (1..lines).rev() {
            let j = (xorshift(&mut seed) % i as u64) as usize;
            order.swap(i, j);
        }
        for i in 0..lines {
            let from = order[i] as usize * 8;
            let to = order[(i + 1) % lines] as usize * 8;
            next[from] = to as u64;
        }
        let mut p = order[0] as usize * 8;
        let a = crate::arch::rdtsc();
        for _ in 0..sz.chase_steps {
            p = unsafe { *next.get_unchecked(p) } as usize;
        }
        let b = crate::arch::rdtsc();
        core::hint::black_box(p);
        r.lat_ps = ((b - a) as u128 * 1_000_000_000_000 / hz / sz.chase_steps as u128) as u32;
    }

    // --- integer throughput: 4 independent dependency chains
    {
        let (mut a, mut b, mut c, mut d) = (1u64, 2u64, 3u64, 4u64);
        let s = crate::arch::rdtsc();
        for i in 0..sz.int_iters {
            a = a.wrapping_mul(0x9e37_79b9).wrapping_add(i);
            b = (b ^ (b >> 7)).wrapping_add(a);
            c = c.rotate_left(13) ^ i;
            d = d.wrapping_add(c ^ 0x5555);
        }
        let e = crate::arch::rdtsc();
        core::hint::black_box((a, b, c, d));
        r.int_mops = (sz.int_iters as u128 * 4 * hz / (e - s).max(1) as u128 / 1_000_000) as u32;
    }

    // --- L1-resident sum (core clock / vector units)
    {
        let buf = vec![1u64; 2048]; // 16 KiB
        let reps = sz.int_iters / 2000;
        let s = crate::arch::rdtsc();
        let mut acc = 0u64;
        for _ in 0..reps {
            acc = acc.wrapping_add(core::hint::black_box(&buf).iter().fold(0u64, |x, y| x.wrapping_add(*y)));
        }
        let e = crate::arch::rdtsc();
        core::hint::black_box(acc);
        r.l1_mbs = ((reps as u128 * 16384) * hz / (e - s).max(1) as u128 / 1_000_000) as u32;
    }

    // --- all cores
    let (ops, cores) = all_cores_int(sz.int_iters / 2);
    r.mt_int_mops = ops;
    r.cores = cores as u32;
    r.mt_copy_mbs = all_cores_copy(sz.copy_bytes / 2);

    r.took_ms = ((crate::arch::rdtsc() - t0) as u128 * 1000 / hz) as u32;
    r
}

use core::sync::atomic::{AtomicU64, Ordering};
static CYC: [AtomicU64; crate::arch::smp::MAX_CPUS] = [const { AtomicU64::new(0) }; crate::arch::smp::MAX_CPUS];

fn int_job(cpu: usize, iters: u64) {
    let (mut a, mut b, mut c, mut d) = (1u64 + cpu as u64, 2u64, 3u64, 4u64);
    let s = crate::arch::rdtsc();
    for i in 0..iters {
        a = a.wrapping_mul(0x9e37_79b9).wrapping_add(i);
        b = (b ^ (b >> 7)).wrapping_add(a);
        c = c.rotate_left(13) ^ i;
        d = d.wrapping_add(c ^ 0x5555);
    }
    core::hint::black_box((a, b, c, d));
    CYC[cpu].store(crate::arch::rdtsc() - s, Ordering::Release);
}

/// Returns (total Mops/s, cores used).
fn all_cores_int(iters: u64) -> (u32, usize) {
    let n = crate::arch::smp::run_on_all(int_job, iters);
    let hz = crate::time::tsc_hz() as u128;
    let mut total = 0u128;
    for c in CYC.iter().take(n) {
        let cyc = c.load(Ordering::Acquire).max(1) as u128;
        total += iters as u128 * 4 * hz / cyc / 1_000_000;
    }
    (total as u32, n)
}

static COPY_BUFS: crate::sys::sync::IrqLock<Vec<(u64, u64)>> = crate::sys::sync::IrqLock::new(Vec::new());
static COPY_LEN: AtomicU64 = AtomicU64::new(0);

fn copy_job(cpu: usize, _: u64) {
    let (src, dst) = COPY_BUFS.lock()[cpu];
    let len = COPY_LEN.load(Ordering::Acquire) as usize;
    let s = crate::arch::rdtsc();
    unsafe { core::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, len) };
    CYC[cpu].store(crate::arch::rdtsc() - s, Ordering::Release);
}

/// Aggregate copy bandwidth, MB/s, all cores copying private buffers.
fn all_cores_copy(per_core: usize) -> u32 {
    let n = crate::arch::smp::online();
    let mut bufs = Vec::new();
    for _ in 0..n {
        let (Some(a), Some(b)) = (crate::mm::regions::alloc_zeroed(per_core as u64, 4096), crate::mm::regions::alloc_zeroed(per_core as u64, 4096)) else { break };
        bufs.push((a, b));
    }
    if bufs.len() < n {
        for (a, b) in bufs {
            crate::mm::regions::PHYS.lock().free(a, per_core as u64);
            crate::mm::regions::PHYS.lock().free(b, per_core as u64);
        }
        return 0;
    }
    *COPY_BUFS.lock() = bufs;
    COPY_LEN.store(per_core as u64, Ordering::Release);
    crate::arch::smp::run_on_all(copy_job, 0);
    let hz = crate::time::tsc_hz() as u128;
    let slowest = CYC.iter().take(n).map(|c| c.load(Ordering::Acquire)).max().unwrap_or(1).max(1) as u128;
    let total = (per_core * n) as u128 * hz / slowest / 1_000_000;
    for (a, b) in core::mem::take(&mut *COPY_BUFS.lock()) {
        crate::mm::regions::PHYS.lock().free(a, per_core as u64);
        crate::mm::regions::PHYS.lock().free(b, per_core as u64);
    }
    total as u32
}
