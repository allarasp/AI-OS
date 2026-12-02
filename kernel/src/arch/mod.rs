//! x86-64 architecture support.

pub mod apic;
pub mod cpuid;
pub mod gdt;
pub mod idt;
pub mod msr;
pub mod pit;
pub mod smp;

use core::arch::asm;

#[inline(always)]
pub unsafe fn outb(port: u16, v: u8) {
    asm!("out dx, al", in("dx") port, in("al") v, options(nomem, nostack, preserves_flags));
}
#[inline(always)]
pub unsafe fn inb(port: u16) -> u8 {
    let v: u8;
    asm!("in al, dx", out("al") v, in("dx") port, options(nomem, nostack, preserves_flags));
    v
}
#[inline(always)]
pub unsafe fn outl(port: u16, v: u32) {
    asm!("out dx, eax", in("dx") port, in("eax") v, options(nomem, nostack, preserves_flags));
}
#[inline(always)]
pub unsafe fn inl(port: u16) -> u32 {
    let v: u32;
    asm!("in eax, dx", out("eax") v, in("dx") port, options(nomem, nostack, preserves_flags));
    v
}
#[inline(always)]
pub unsafe fn outw(port: u16, v: u16) {
    asm!("out dx, ax", in("dx") port, in("ax") v, options(nomem, nostack, preserves_flags));
}

#[inline(always)]
pub fn rdtsc() -> u64 {
    unsafe { core::arch::x86_64::_rdtsc() }
}

#[inline(always)]
pub fn interrupts_enable() {
    unsafe { asm!("sti", options(nomem, nostack)) }
}
#[inline(always)]
pub fn interrupts_disable() {
    unsafe { asm!("cli", options(nomem, nostack)) }
}
#[inline(always)]
pub fn interrupts_enabled() -> bool {
    let f: u64;
    unsafe { asm!("pushfq; pop {}", out(reg) f, options(nomem, preserves_flags)) };
    f & (1 << 9) != 0
}

/// Run `f` with interrupts disabled, restoring the previous state.
#[inline]
pub fn without_interrupts<R>(f: impl FnOnce() -> R) -> R {
    let was = interrupts_enabled();
    if was {
        interrupts_disable();
    }
    let r = f();
    if was {
        interrupts_enable();
    }
    r
}

/// Atomically enable interrupts and halt until the next one.
#[inline(always)]
pub fn sti_hlt() {
    unsafe { asm!("sti; hlt", options(nomem, nostack)) }
}

#[inline(always)]
pub fn pause() {
    core::hint::spin_loop();
}

pub unsafe fn read_cr3() -> u64 {
    let v: u64;
    asm!("mov {}, cr3", out(reg) v, options(nomem, nostack));
    v
}
pub unsafe fn write_cr3(v: u64) {
    asm!("mov cr3, {}", in(reg) v, options(nostack));
}
pub unsafe fn read_cr0() -> u64 {
    let v: u64;
    asm!("mov {}, cr0", out(reg) v, options(nomem, nostack));
    v
}
pub unsafe fn write_cr0(v: u64) {
    asm!("mov cr0, {}", in(reg) v, options(nostack));
}
pub unsafe fn read_cr4() -> u64 {
    let v: u64;
    asm!("mov {}, cr4", out(reg) v, options(nomem, nostack));
    v
}
pub unsafe fn write_cr4(v: u64) {
    asm!("mov cr4, {}", in(reg) v, options(nostack));
}
pub fn read_cr2() -> u64 {
    let v: u64;
    unsafe { asm!("mov {}, cr2", out(reg) v, options(nomem, nostack)) };
    v
}

/// Enable SSE/AVX state so Rust code (and the optimizer) can use vector
/// instructions freely. Returns true if AVX was enabled.
pub fn enable_simd() -> bool {
    unsafe {
        let mut cr0 = read_cr0();
        cr0 &= !(1 << 2); // EM
        cr0 |= 1 << 1; // MP
        write_cr0(cr0);
        let mut cr4 = read_cr4();
        cr4 |= (1 << 9) | (1 << 10); // OSFXSR | OSXMMEXCPT
        let f = cpuid::cpuid(1, 0);
        let has_xsave = f.ecx & (1 << 26) != 0;
        let has_avx = f.ecx & (1 << 28) != 0;
        if has_xsave {
            cr4 |= 1 << 18; // OSXSAVE
        }
        write_cr4(cr4);
        if has_xsave && has_avx {
            // XCR0: x87 | SSE | AVX
            asm!("xsetbv", in("ecx") 0u32, in("eax") 0b111u32, in("edx") 0u32, options(nomem, nostack));
            return true;
        }
        false
    }
}
