//! Multi-core: bring up the application processors and run jobs on them.
//!
//! Each AP enters a 4 KiB real-mode trampoline below 1 MiB, switches
//! straight to long mode on the kernel's own page tables, and parks in a
//! job loop. Work is handed out through a shared job slot per CPU; idle APs
//! sleep in `mwait` (or `hlt`) so they cost nothing.

use super::apic;
use core::arch::global_asm;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};

pub const MAX_CPUS: usize = 16;
const TRAMPOLINE: u64 = 0x8000;

// Layout (offsets from 0x8000):  0 jmp | 8 GDT (3 entries) | 32 GDTR |
// 40 CR3 | 48 stack | 56 entry | 64 code
global_asm!(
    ".global aios_ap_start",
    ".global aios_ap_end",
    ".global aios_ap_jmp",
    ".global aios_ap_long",
    ".code16",
    "aios_ap_start:",
    "    jmp 3f",
    ".org aios_ap_start + 8",
    "    .quad 0",
    "    .quad 0x00af9a000000ffff",
    "    .quad 0x00cf92000000ffff",
    ".org aios_ap_start + 32",
    "    .word 23",
    "    .long 0x8008",
    ".org aios_ap_start + 40",
    "    .quad 0",
    "    .quad 0",
    "    .quad 0",
    ".org aios_ap_start + 64",
    "3:  cli",
    "    cld",
    "    mov ax, cs",
    "    mov ds, ax",
    "    .byte 0x66",
    "    lgdt [32]",
    "    mov eax, cr4",
    "    or eax, 0x20 | 0x200 | 0x400",          // PAE | OSFXSR | OSXMMEXCPT
    "    mov cr4, eax",
    "    mov eax, [40]",
    "    mov cr3, eax",
    "    mov ecx, 0xC0000080",
    "    rdmsr",
    "    or eax, 0x100",                         // LME
    "    wrmsr",
    "    mov eax, cr0",
    "    or eax, 0x80000001",                    // PG | PE
    "    and eax, 0x9FFFFFFB",                   // clear CD, NW (caches on) and EM
    "    mov cr0, eax",
    "aios_ap_jmp:",
    "    .byte 0x66, 0xEA",                      // jmp far ptr16:32
    "    .long 0",                               // patched: linear address of aios_ap_long
    "    .word 0x08",
    ".code64",
    "aios_ap_long:",
    "    mov ax, 0x10",
    "    mov ds, ax",
    "    mov es, ax",
    "    mov ss, ax",
    "    mov rsp, qword ptr [0x8030]",
    "    mov rax, qword ptr [0x8038]",
    "    xor ebp, ebp",
    "    call rax",
    "4:  hlt",
    "    jmp 4b",
    "aios_ap_end:",
    ".text",
);

extern "C" {
    static aios_ap_start: u8;
    static aios_ap_end: u8;
    static aios_ap_jmp: u8;
    static aios_ap_long: u8;
}

type Job = fn(usize, u64);

struct Cpu {
    apic_id: AtomicU32,
    online: AtomicBool,
    job: AtomicPtr<()>,
    arg: AtomicU64,
    busy: AtomicBool,
    jobs_done: AtomicU64,
    idle_cycles: AtomicU64,
    since: AtomicU64,
    /// TSC when the current sleep began, 0 while awake
    asleep_at: AtomicU64,
    /// owned by a long-running service (the AI cores): run_on_all skips it
    claimed: AtomicBool,
}

static CPUS: [Cpu; MAX_CPUS] = [const {
    Cpu {
        apic_id: AtomicU32::new(0),
        online: AtomicBool::new(false),
        job: AtomicPtr::new(core::ptr::null_mut()),
        arg: AtomicU64::new(0),
        busy: AtomicBool::new(false),
        jobs_done: AtomicU64::new(0),
        idle_cycles: AtomicU64::new(0),
        since: AtomicU64::new(0),
        asleep_at: AtomicU64::new(0),
        claimed: AtomicBool::new(false),
    }
}; MAX_CPUS];

static ONLINE: AtomicUsize = AtomicUsize::new(1);
static BOOTING: AtomicUsize = AtomicUsize::new(0);
pub const VEC_WAKE: u8 = 0x40;

pub fn online() -> usize {
    ONLINE.load(Ordering::Acquire)
}

fn off(sym: &u8) -> u64 {
    sym as *const u8 as u64 - unsafe { &aios_ap_start as *const u8 as u64 }
}

/// Start every AP listed in `lapic_ids` (excluding ourselves).
pub fn start(lapic_ids: &[u32], low_ok: bool) -> usize {
    let me = apic::id();
    CPUS[0].apic_id.store(me, Ordering::Relaxed);
    CPUS[0].online.store(true, Ordering::Relaxed);
    let cr3 = unsafe { super::read_cr3() };
    if !low_ok || cr3 >= 0x1_0000_0000 {
        crate::warn!("smp: trampoline area or page tables not reachable; staying single-core");
        return 1;
    }
    unsafe {
        let src = &aios_ap_start as *const u8;
        let len = off(&aios_ap_end) as usize;
        core::ptr::copy_nonoverlapping(src, TRAMPOLINE as *mut u8, len);
        let t = TRAMPOLINE;
        // patch absolute addresses inside the copy
        let jmp = t + off(&aios_ap_jmp) + 2;
        core::ptr::write_unaligned(jmp as *mut u32, (t + off(&aios_ap_long)) as u32);
        core::ptr::write_unaligned((t + 40) as *mut u64, cr3);
        core::ptr::write_unaligned((t + 56) as *mut u64, ap_main as usize as u64);
    }
    let mut idx = 1;
    for &id in lapic_ids {
        if id == me || idx >= MAX_CPUS {
            continue;
        }
        let Some(stack) = crate::mm::regions::alloc_zeroed(64 * 1024, 4096) else { break };
        unsafe { core::ptr::write_unaligned((TRAMPOLINE + 48) as *mut u64, stack + 64 * 1024) };
        CPUS[idx].apic_id.store(id, Ordering::Relaxed);
        BOOTING.store(idx, Ordering::Release);
        apic::send_ipi(id, 0x4500); // INIT
        crate::time::spin_us(10_000);
        apic::send_ipi(id, 0x4600 | (TRAMPOLINE >> 12) as u32); // SIPI
        crate::time::spin_us(200);
        if !wait_online(idx, 20) {
            apic::send_ipi(id, 0x4600 | (TRAMPOLINE >> 12) as u32);
            wait_online(idx, 200);
        }
        if CPUS[idx].online.load(Ordering::Acquire) {
            idx += 1;
        } else {
            crate::warn!("smp: CPU with APIC id {} did not respond", id);
        }
    }
    ONLINE.store(idx, Ordering::Release);
    idx
}

fn wait_online(idx: usize, ms: u64) -> bool {
    let end = crate::time::uptime_ms() + ms;
    while crate::time::uptime_ms() < end {
        if CPUS[idx].online.load(Ordering::Acquire) {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

extern "sysv64" fn ap_main() -> ! {
    let idx = BOOTING.load(Ordering::Acquire);
    super::gdt::init_ap();
    super::idt::load();
    super::enable_simd();
    unsafe { super::msr::write(super::msr::IA32_PAT, crate::mm::paging::PAT_VALUE) };
    apic::init_ap();
    CPUS[idx].since.store(super::rdtsc(), Ordering::Relaxed);
    CPUS[idx].online.store(true, Ordering::Release);
    let me = &CPUS[idx];
    loop {
        let j = me.job.swap(core::ptr::null_mut(), Ordering::AcqRel);
        if !j.is_null() {
            let f: Job = unsafe { core::mem::transmute(j) };
            f(idx, me.arg.load(Ordering::Acquire));
            me.jobs_done.fetch_add(1, Ordering::Relaxed);
            me.busy.store(false, Ordering::Release);
            continue;
        }
        let t0 = super::rdtsc();
        me.asleep_at.store(t0, Ordering::Relaxed);
        // Sleep until an IPI arrives. With MONITOR/MWAIT we watch our own
        // job slot, so a plain store also wakes us; deepest C-state hint.
        if crate::sys::tune::IDLE_MODE.load(Ordering::Relaxed) == 1 {
            unsafe {
                core::arch::asm!("monitor", in("rax") &me.job as *const _ as u64, in("ecx") 0, in("edx") 0, options(nostack));
                if me.job.load(Ordering::Acquire).is_null() {
                    core::arch::asm!("sti; mwait", in("eax") 0x20u32, in("ecx") 1u32, options(nostack));
                }
            }
        } else {
            super::sti_hlt();
        }
        me.asleep_at.store(0, Ordering::Relaxed);
        me.idle_cycles.fetch_add(super::rdtsc() - t0, Ordering::Relaxed);
    }
}

fn wake_irq() {}

pub fn init_wake_vector() {
    super::idt::register(VEC_WAKE, wake_irq);
}

/// Run `f(cpu_index, arg)` on every online CPU (including this one) and wait
/// for all of them. Returns the number of CPUs used.
pub fn run_on_all(f: Job, arg: u64) -> usize {
    let n = online();
    let mut used = 1;
    for i in 1..n {
        let c = &CPUS[i];
        if c.claimed.load(Ordering::Acquire) {
            continue;
        }
        used += 1;
        c.arg.store(arg, Ordering::Release);
        c.busy.store(true, Ordering::Release);
        c.job.store(f as *mut (), Ordering::Release);
        apic::send_ipi(c.apic_id.load(Ordering::Relaxed), VEC_WAKE as u32);
    }
    f(0, arg);
    for i in 1..n {
        if CPUS[i].claimed.load(Ordering::Acquire) {
            continue;
        }
        let end = crate::time::uptime_ms() + 30_000;
        while CPUS[i].busy.load(Ordering::Acquire) {
            if crate::time::uptime_ms() > end {
                crate::warn!("smp: CPU {} did not finish its job", i);
                break;
            }
            core::hint::spin_loop();
        }
    }
    used
}

/// Take `want` idle application processors for a long-running service.
/// Returns their CPU indices (possibly fewer than asked).
pub fn claim(want: usize) -> alloc::vec::Vec<usize> {
    let mut got = alloc::vec::Vec::new();
    for i in 1..online() {
        if got.len() == want {
            break;
        }
        let c = &CPUS[i];
        if !c.busy.load(Ordering::Acquire) && c.claimed.compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            got.push(i);
        }
    }
    got
}

/// Start `f(idx, arg)` on a claimed CPU; the job may run indefinitely.
pub fn start_on(idx: usize, f: Job, arg: u64) {
    let c = &CPUS[idx];
    c.arg.store(arg, Ordering::Release);
    c.busy.store(true, Ordering::Release);
    c.job.store(f as *mut (), Ordering::Release);
    apic::send_ipi(c.apic_id.load(Ordering::Relaxed), VEC_WAKE as u32);
}

/// True while the job started with `start_on` is still running.
pub fn busy(idx: usize) -> bool {
    CPUS[idx].busy.load(Ordering::Acquire)
}

/// Give a claimed CPU back (its job must have returned).
pub fn release(idx: usize) {
    CPUS[idx].claimed.store(false, Ordering::Release);
}

pub fn apic_of(idx: usize) -> u32 {
    CPUS[idx].apic_id.load(Ordering::Relaxed)
}

pub fn claimed(idx: usize) -> bool {
    CPUS[idx].claimed.load(Ordering::Relaxed)
}

/// (apic id, jobs run, idle percent since the core came online)
pub fn stats() -> alloc::vec::Vec<(u32, u64, u64)> {
    let now = super::rdtsc();
    (0..online())
        .map(|i| {
            let c = &CPUS[i];
            let span = now.saturating_sub(c.since.load(Ordering::Relaxed)).max(1);
            let a = c.asleep_at.load(Ordering::Relaxed);
            let idle = c.idle_cycles.load(Ordering::Relaxed) + if a != 0 { now.saturating_sub(a) } else { 0 };
            (c.apic_id.load(Ordering::Relaxed), c.jobs_done.load(Ordering::Relaxed), (idle as u128 * 100 / span as u128).min(100) as u64)
        })
        .collect()
}
