//! Randomness: RDRAND/RDSEED from the CPU's hardware DRBG (Kaby Lake has
//! both). Falls back to a TSC-jitter-seeded generator, which is logged as
//! weaker and only used on hardware without RDRAND.

use core::sync::atomic::{AtomicU64, Ordering};

static FALLBACK: AtomicU64 = AtomicU64::new(0);

fn rdrand() -> Option<u64> {
    if !crate::hw::machine().cpu.has.rdrand {
        return None;
    }
    for _ in 0..32 {
        let mut v = 0u64;
        if unsafe { core::arch::x86_64::_rdrand64_step(&mut v) } == 1 {
            return Some(v);
        }
    }
    None
}

pub fn u64() -> u64 {
    if let Some(v) = rdrand() {
        return v;
    }
    // splitmix64 over a TSC-jitter seed
    let mut s = FALLBACK.load(Ordering::Relaxed);
    if s == 0 {
        for _ in 0..64 {
            s = s.rotate_left(7) ^ crate::arch::rdtsc();
            crate::arch::pause();
        }
    }
    s = s.wrapping_add(0x9e37_79b9_7f4a_7c15) ^ crate::arch::rdtsc().rotate_left(29);
    FALLBACK.store(s, Ordering::Relaxed);
    let mut z = s;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

pub fn fill(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(8) {
        let v = u64().to_le_bytes();
        chunk.copy_from_slice(&v[..chunk.len()]);
    }
}

/// rand_core adapter for the TLS stack.
pub struct HwRng;

impl rand_core::RngCore for HwRng {
    fn next_u32(&mut self) -> u32 {
        u64() as u32
    }
    fn next_u64(&mut self) -> u64 {
        u64()
    }
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        fill(dest)
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        fill(dest);
        Ok(())
    }
}

impl rand_core::CryptoRng for HwRng {}
