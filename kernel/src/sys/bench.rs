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
    pub took_ms: u32,
}

impl Result {
    /// Relative score against a reference (100 = same).
    pub fn score_vs(&self, base: &Result) -> u32 {
        let r = |a: u32, b: u32| if b == 0 { 1.0 } else { a as f32 / b as f32 };
        let s = (r(self.copy_mbs, base.copy_mbs) + r(base.lat_ps, self.lat_ps) + r(self.int_mops, base.int_mops) + r(self.l1_mbs, base.l1_mbs)) / 4.0;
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

    r.took_ms = ((crate::arch::rdtsc() - t0) as u128 * 1000 / hz) as u32;
    r
}
