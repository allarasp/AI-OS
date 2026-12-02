//! Model-specific registers, with fault-tolerant access.
//!
//! The optimizer probes MSRs that may not exist (in a VM, or on another CPU
//! generation). `read_safe`/`write_safe` turn the resulting #GP into `None`
//! instead of a crash: the #GP stub in `idt.rs` recognises the faulting
//! instruction address and resumes at a recovery label.

use core::arch::{asm, global_asm};

pub const IA32_APIC_BASE: u32 = 0x1b;
pub const MSR_PLATFORM_INFO: u32 = 0xce;
pub const IA32_MPERF: u32 = 0xe7;
pub const IA32_APERF: u32 = 0xe8;
pub const IA32_PERF_STATUS: u32 = 0x198;
pub const IA32_PERF_CTL: u32 = 0x199;
pub const IA32_THERM_STATUS: u32 = 0x19c;
pub const IA32_MISC_ENABLE: u32 = 0x1a0;
pub const MSR_TEMPERATURE_TARGET: u32 = 0x1a2;
pub const MSR_PREFETCH_CONTROL: u32 = 0x1a4;
pub const MSR_TURBO_RATIO_LIMIT: u32 = 0x1ad;
pub const IA32_PACKAGE_THERM_STATUS: u32 = 0x1b1;
pub const IA32_PAT: u32 = 0x277;
pub const MSR_RAPL_POWER_UNIT: u32 = 0x606;
pub const MSR_PKG_ENERGY_STATUS: u32 = 0x611;
pub const MSR_PP0_ENERGY_STATUS: u32 = 0x639;
pub const MSR_DRAM_ENERGY_STATUS: u32 = 0x619;
pub const IA32_PM_ENABLE: u32 = 0x770;
pub const IA32_HWP_CAPABILITIES: u32 = 0x771;
pub const IA32_HWP_REQUEST: u32 = 0x774;
pub const IA32_TSC_DEADLINE: u32 = 0x6e0;

global_asm!(
    ".global aios_rdmsr_safe",
    ".global aios_rdmsr_insn",
    ".global aios_rdmsr_fix",
    ".global aios_wrmsr_safe",
    ".global aios_wrmsr_insn",
    ".global aios_wrmsr_fix",
    // sysv64: edi = msr, rsi = *mut u64 ; returns eax = 1 ok / 0 fault
    "aios_rdmsr_safe:",
    "    mov ecx, edi",
    "aios_rdmsr_insn:",
    "    rdmsr",
    "    shl rdx, 32",
    "    or rax, rdx",
    "    mov [rsi], rax",
    "    mov eax, 1",
    "    ret",
    "aios_rdmsr_fix:",
    "    xor eax, eax",
    "    ret",
    // sysv64: edi = msr, rsi = value ; returns eax = 1 ok / 0 fault
    "aios_wrmsr_safe:",
    "    mov ecx, edi",
    "    mov eax, esi",
    "    mov rdx, rsi",
    "    shr rdx, 32",
    "aios_wrmsr_insn:",
    "    wrmsr",
    "    mov eax, 1",
    "    ret",
    "aios_wrmsr_fix:",
    "    xor eax, eax",
    "    ret",
);

extern "sysv64" {
    fn aios_rdmsr_safe(msr: u32, out: *mut u64) -> u32;
    fn aios_wrmsr_safe(msr: u32, val: u64) -> u32;
}

pub fn read_safe(msr: u32) -> Option<u64> {
    let mut v = 0u64;
    if unsafe { aios_rdmsr_safe(msr, &mut v) } == 1 {
        Some(v)
    } else {
        None
    }
}

pub fn write_safe(msr: u32, val: u64) -> bool {
    unsafe { aios_wrmsr_safe(msr, val) == 1 }
}

#[inline]
pub unsafe fn read(msr: u32) -> u64 {
    let (lo, hi): (u32, u32);
    asm!("rdmsr", in("ecx") msr, out("eax") lo, out("edx") hi, options(nomem, nostack, preserves_flags));
    ((hi as u64) << 32) | lo as u64
}

#[inline]
pub unsafe fn write(msr: u32, v: u64) {
    asm!("wrmsr", in("ecx") msr, in("eax") v as u32, in("edx") (v >> 32) as u32, options(nostack, preserves_flags));
}
