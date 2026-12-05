//! Runtime CPU feature detection (works without std).

use core::sync::atomic::{AtomicU8, Ordering};

static LEVEL: AtomicU8 = AtomicU8::new(0); // 0 unknown, 1 scalar, 2 avx2+fma

fn xcr0() -> u64 {
    let (a, d): (u32, u32);
    unsafe { core::arch::asm!("xgetbv", in("ecx") 0u32, out("eax") a, out("edx") d, options(nomem, nostack)) };
    ((d as u64) << 32) | a as u64
}

fn detect() -> u8 {
    use core::arch::x86_64::__cpuid_count;
    let l1 = __cpuid_count(1, 0);
    let osxsave = l1.ecx & (1 << 27) != 0;
    let fma = l1.ecx & (1 << 12) != 0;
    let avx = l1.ecx & (1 << 28) != 0;
    let f16c = l1.ecx & (1 << 29) != 0;
    if !(osxsave && avx && fma && f16c) {
        return 1;
    }
    if xcr0() & 0b110 != 0b110 {
        return 1; // the OS has not enabled YMM state
    }
    let l7 = __cpuid_count(7, 0);
    if l7.ebx & (1 << 5) != 0 { 2 } else { 1 }
}

/// True when AVX2 + FMA + F16C are usable.
#[inline]
pub fn avx2() -> bool {
    let mut l = LEVEL.load(Ordering::Relaxed);
    if l == 0 {
        l = detect();
        LEVEL.store(l, Ordering::Relaxed);
    }
    l == 2
}

/// Force the scalar paths (tests compare both).
pub fn force_scalar(on: bool) {
    LEVEL.store(if on { 1 } else { detect() }, Ordering::Relaxed);
}

pub fn describe() -> &'static str {
    if avx2() { "avx2+fma+f16c" } else { "scalar" }
}
