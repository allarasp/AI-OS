//! The AI cores: application processors claimed for local AI work.
//!
//! The bootstrap CPU keeps the UI, network and kernel services; the AI
//! never runs there, so a long generation or a training run cannot stall
//! the system. The first claimed core is the *leader* (it runs the AI
//! service loop); the others are workers that execute parallel kernels
//! (`Pool::run`) for it.
//!
//! Fault containment: a panic or CPU exception on an AI core does not take
//! the machine down. `fault()` records the message, stops the service and
//! parks the core; the rest of the OS keeps running.

use crate::sys::sync::IrqLock;
use aios_engine::pool::Pool;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};

/// The job counter, and on the same cache line a counter that only wakes
/// sleepers (MONITOR watches the whole line): `poke` wakes the workers
/// when a game starts lending without handing them an AI job.
#[repr(C, align(64))]
struct Line {
    gen: AtomicU64,
    poke: AtomicU64,
}
static LINE: Line = Line { gen: AtomicU64::new(0), poke: AtomicU64::new(0) };

/// Wake the AI's sleeping cores (they look for UI strips, see `sys::lend`).
pub fn poke() {
    LINE.poke.fetch_add(1, Ordering::AcqRel);
}
static DONE: AtomicUsize = AtomicUsize::new(0);
static JOB_DATA: AtomicUsize = AtomicUsize::new(0);
static JOB_META: AtomicUsize = AtomicUsize::new(0);
pub static RUN: AtomicBool = AtomicBool::new(false);
/// workers busy-poll instead of sleeping (set while a request runs)
pub static HOT: AtomicBool = AtomicBool::new(false);
static WORKERS: AtomicUsize = AtomicUsize::new(0);
static CORES: IrqLock<Vec<usize>> = IrqLock::new(Vec::new());
static APIC_IDS: [AtomicU32; 16] = [const { AtomicU32::new(u32::MAX) }; 16];
pub static FAULTED: AtomicBool = AtomicBool::new(false);
static FAULT_MSG: IrqLock<[u8; 256]> = IrqLock::new([0; 256]);
static FAULT_LEN: AtomicUsize = AtomicUsize::new(0);
static HAS_MWAIT: AtomicBool = AtomicBool::new(false);
/// The service core's worker id while it helps the AI (0 = it does not)
static BG_WID: AtomicUsize = AtomicUsize::new(0);
/// the last job generation the service core has seen
static BG_SEEN: AtomicU64 = AtomicU64::new(0);
/// The service core's part in the current job: it must claim the job
/// before helping, and the leader closes an unclaimed job instead of
/// waiting for it (a long page script never stalls the AI).
static BG_STATE: AtomicU8 = AtomicU8::new(BG_CLOSED);
const BG_OPEN: u8 = 0;
const BG_RUNNING: u8 = 1;
const BG_CLOSED: u8 = 2;
const BG_DONE: u8 = 3;
/// Set while the machine is in use and the AI only learns in the
/// background: the service core stays with the pages.
pub static BG_YIELD: AtomicBool = AtomicBool::new(false);

/// The UI core lends its idle time (no input for a while): it joins jobs
/// like the service core, claiming each one, and leaves between chunks as
/// soon as input arrives. Its share runs through `ui_try_call`, so a crash
/// in it stops only the AI service, never the UI.
static UI_ON: AtomicBool = AtomicBool::new(false);
static UI_STATE: AtomicU8 = AtomicU8::new(BG_CLOSED);
static UI_SEEN: AtomicU64 = AtomicU64::new(0);
static UI_IN_JOB: AtomicBool = AtomicBool::new(false);
static UI_APIC: AtomicU32 = AtomicU32::new(u32::MAX);
/// TSC at the start of the UI core's current share, and of its last input poll
static UI_JOB_T0: AtomicU64 = AtomicU64::new(0);
static UI_POLL_T: AtomicU64 = AtomicU64::new(0);
/// jobs the UI core helped with (since boot)
pub static UI_JOBS: AtomicU64 = AtomicU64::new(0);
/// The worker id the UI core runs jobs with (par_for ignores ids; this
/// one tells `leave` who is asking).
const UI_WORKER: usize = usize::MAX;
/// The longest the UI core stays in one job (the loop must keep turning:
/// clock, network, remote tools).
const UI_MAX_MS: u64 = 100;

/// Parallel pool over the AI cores (only the leader calls `run`).
pub struct CorePool;

impl Pool for CorePool {
    fn threads(&self) -> usize {
        let bg = BG_WID.load(Ordering::Relaxed) != 0 && !BG_YIELD.load(Ordering::Relaxed);
        1 + WORKERS.load(Ordering::Relaxed) + bg as usize + UI_ON.load(Ordering::Relaxed) as usize
    }
    fn leave(&self, w: usize) -> bool {
        // a game in front: its picture strips go first (see sys::lend)
        if w != UI_WORKER {
            crate::sys::lend::help();
        }
        w == UI_WORKER && ui_should_leave()
    }
    // Every parallel job is a `par_for` that hands out chunks from a shared
    // counter, so a worker that never joins just leaves its chunks to the
    // others: that is what lets the service core join only when it is free.
    fn run(&self, f: &(dyn Fn(usize) + Sync)) {
        let n = WORKERS.load(Ordering::Relaxed);
        let bg = BG_WID.load(Ordering::Relaxed) != 0;
        let ui = UI_ON.load(Ordering::Acquire);
        if n == 0 && !bg && !ui {
            return f(0);
        }
        let (data, meta): (usize, usize) = unsafe { core::mem::transmute(f) };
        DONE.store(0, Ordering::Release);
        JOB_DATA.store(data, Ordering::Release);
        JOB_META.store(meta, Ordering::Release);
        // data first, then the claim state, then the generation: whatever
        // job the service core claims, it reads that job's data
        BG_STATE.store(if bg { BG_OPEN } else { BG_CLOSED }, Ordering::Release);
        UI_STATE.store(if ui { BG_OPEN } else { BG_CLOSED }, Ordering::Release);
        LINE.gen.fetch_add(1, Ordering::AcqRel);
        f(0);
        let check = || {
            if FAULTED.load(Ordering::Relaxed) {
                // a worker died mid-job: our stack data may still be in use,
                // so never return into the computation
                park();
            }
            if bg && crate::sys::bg::faulted() {
                // the service core crashed while helping: same containment
                fault("the service core crashed during an AI job");
            }
        };
        while DONE.load(Ordering::Acquire) < n {
            check();
            core::hint::spin_loop();
        }
        if bg && BG_STATE.compare_exchange(BG_OPEN, BG_CLOSED, Ordering::AcqRel, Ordering::Acquire).is_err() {
            // it claimed the job: wait until it has left it
            while BG_STATE.load(Ordering::Acquire) != BG_DONE {
                check();
                core::hint::spin_loop();
            }
        }
        if ui && UI_STATE.compare_exchange(BG_OPEN, BG_CLOSED, Ordering::AcqRel, Ordering::Acquire).is_err() {
            // the UI core claimed it: it leaves within a chunk of input
            while UI_STATE.load(Ordering::Acquire) != BG_DONE {
                check();
                core::hint::spin_loop();
            }
        }
    }
}

fn park() -> ! {
    loop {
        unsafe { core::arch::asm!("cli; hlt") };
    }
}

/// Sleep until `a` changes from `old` (MONITOR/MWAIT when available; a
/// write by another core wakes us without an interrupt).
pub fn wait_change(a: &AtomicU64, old: u64) {
    if crate::sys::lend::wanted() && !ui_in_job() {
        // a game in front: help it draw, poll instead of sleeping
        if !crate::sys::lend::help() {
            for _ in 0..64 {
                core::hint::spin_loop();
            }
        }
        return;
    }
    if HOT.load(Ordering::Relaxed) || !HAS_MWAIT.load(Ordering::Relaxed) {
        for _ in 0..64 {
            core::hint::spin_loop();
        }
        return;
    }
    unsafe {
        core::arch::asm!("monitor", in("rax") a as *const _ as u64, in("ecx") 0, in("edx") 0, options(nostack));
        if a.load(Ordering::Acquire) == old && RUN.load(Ordering::Acquire) {
            // ecx = 0: the "interrupts as break events" extension is optional
            // (QEMU's TCG CPU raises #GP for it); interrupts are on anyway
            core::arch::asm!("sti; mwait", in("eax") 0x20u32, in("ecx") 0u32, options(nostack));
        }
    }
}

fn worker(_cpu: usize, wid: u64) {
    let mut seen = LINE.gen.load(Ordering::Acquire);
    while RUN.load(Ordering::Acquire) && !FAULTED.load(Ordering::Relaxed) {
        let g = LINE.gen.load(Ordering::Acquire);
        if g != seen {
            seen = g;
            if !RUN.load(Ordering::Acquire) {
                break;
            }
            let (data, meta) = (JOB_DATA.load(Ordering::Acquire), JOB_META.load(Ordering::Acquire));
            let f: &(dyn Fn(usize) + Sync) = unsafe { core::mem::transmute((data, meta)) };
            f(wid as usize);
            DONE.fetch_add(1, Ordering::AcqRel);
            continue;
        }
        wait_change(&LINE.gen, g);
    }
}

/// Called by the service core between its own jobs: run the AI's current
/// parallel job if there is a new one. True when it ran one.
pub fn bg_step() -> bool {
    let wid = BG_WID.load(Ordering::Acquire);
    if wid == 0 {
        return false;
    }
    let g = LINE.gen.load(Ordering::Acquire);
    if g == BG_SEEN.load(Ordering::Acquire) {
        return false;
    }
    BG_SEEN.store(g, Ordering::Release);
    if !RUN.load(Ordering::Acquire) || FAULTED.load(Ordering::Relaxed) || BG_YIELD.load(Ordering::Relaxed) {
        return false;
    }
    if BG_STATE.compare_exchange(BG_OPEN, BG_RUNNING, Ordering::AcqRel, Ordering::Acquire).is_err() {
        // the AI cores finished it already
        return false;
    }
    let (data, meta) = (JOB_DATA.load(Ordering::Acquire), JOB_META.load(Ordering::Acquire));
    let f: &(dyn Fn(usize) + Sync) = unsafe { core::mem::transmute((data, meta)) };
    f(wid);
    BG_STATE.store(BG_DONE, Ordering::Release);
    true
}

// ------------------------------------------------- the UI core's idle help

core::arch::global_asm!(
    // ui_try_call(buf, f, arg) -> u64, System V ABI (rdi, rsi, rdx)
    // Calls f(arg) and returns 0; ui_unwind(buf) instead makes this call
    // return 1 (callee-saved registers and the stack pointer restored).
    ".global aios_ui_try_call",
    "aios_ui_try_call:",
    "mov [rdi], rbx",
    "mov [rdi + 8], rbp",
    "mov [rdi + 16], r12",
    "mov [rdi + 24], r13",
    "mov [rdi + 32], r14",
    "mov [rdi + 40], r15",
    "mov [rdi + 48], rsp",
    "push rdi",
    "mov rdi, rdx",
    "call rsi",
    "pop rdi",
    "xor eax, eax",
    "ret",
    ".global aios_ui_unwind",
    "aios_ui_unwind:",
    "mov rbx, [rdi]",
    "mov rbp, [rdi + 8]",
    "mov r12, [rdi + 16]",
    "mov r13, [rdi + 24]",
    "mov r14, [rdi + 32]",
    "mov r15, [rdi + 40]",
    "mov rsp, [rdi + 48]",
    "mov eax, 1",
    "ret",
);

// sysv64 explicitly: on this (UEFI-derived) target "C" means the Windows
// x64 convention, with other argument and callee-saved registers
extern "sysv64" {
    fn aios_ui_try_call(buf: *mut [u64; 7], f: extern "sysv64" fn(usize), arg: usize) -> u64;
    fn aios_ui_unwind(buf: *const [u64; 7]) -> !;
}

static mut UI_JMP: [u64; 7] = [0; 7];

static UI_CRASH_TEST: AtomicBool = AtomicBool::new(false);

/// Fault injection (`llm uicrash`): the next share the UI core runs panics.
pub fn arm_ui_crash_test() {
    UI_CRASH_TEST.store(true, Ordering::Release);
}

pub fn ui_crash_test_armed() -> bool {
    UI_CRASH_TEST.load(Ordering::Acquire)
}

extern "sysv64" fn ui_job(_arg: usize) {
    if UI_CRASH_TEST.swap(false, Ordering::AcqRel) {
        panic!("UI-core crash test (llm uicrash)");
    }
    let (data, meta) = (JOB_DATA.load(Ordering::Acquire), JOB_META.load(Ordering::Acquire));
    let f: &(dyn Fn(usize) + Sync) = unsafe { core::mem::transmute((data, meta)) };
    f(UI_WORKER);
}

/// Should the UI core leave the job it helps with? Input waiting (USB is
/// polled here, about every 0.5 ms), or it has been in it too long.
fn ui_should_leave() -> bool {
    let now = crate::arch::rdtsc();
    let hz = crate::time::tsc_hz();
    if now.wrapping_sub(UI_POLL_T.load(Ordering::Relaxed)) > hz / 2000 {
        UI_POLL_T.store(now, Ordering::Relaxed);
        crate::drivers::xhci::poll();
    }
    !UI_ON.load(Ordering::Relaxed)
        || !crate::hw::keyboard::EVENTS.is_empty()
        || !crate::hw::mouse::EVENTS.is_empty()
        || now.wrapping_sub(UI_JOB_T0.load(Ordering::Relaxed)) > hz / 1000 * UI_MAX_MS
}

/// Turn the UI core's help on or off (the main loop decides: idle long
/// enough, nothing to draw).
pub fn set_ui_help(on: bool) {
    let on = on && RUN.load(Ordering::Acquire) && !FAULTED.load(Ordering::Relaxed) && HAS_MWAIT.load(Ordering::Relaxed);
    if UI_ON.swap(on, Ordering::AcqRel) != on && on {
        UI_APIC.store(crate::arch::cpuid::apic_id(), Ordering::Release);
        UI_SEEN.store(LINE.gen.load(Ordering::Acquire), Ordering::Release);
    }
}

/// True on the UI core while it runs an AI job.
pub fn ui_in_job() -> bool {
    UI_IN_JOB.load(Ordering::Acquire) && crate::arch::cpuid::apic_id() == UI_APIC.load(Ordering::Acquire)
}

pub fn ui_helping() -> bool {
    UI_ON.load(Ordering::Relaxed)
}

/// Called by the UI loop while it helps: run its share of the AI's
/// current job if there is a new one. True when it ran one.
pub fn ui_step() -> bool {
    if !UI_ON.load(Ordering::Acquire) {
        return false;
    }
    let g = LINE.gen.load(Ordering::Acquire);
    if g == UI_SEEN.load(Ordering::Acquire) {
        return false;
    }
    UI_SEEN.store(g, Ordering::Release);
    if !RUN.load(Ordering::Acquire) || FAULTED.load(Ordering::Relaxed) {
        return false;
    }
    if UI_STATE.compare_exchange(BG_OPEN, BG_RUNNING, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return false;
    }
    UI_JOB_T0.store(crate::arch::rdtsc(), Ordering::Relaxed);
    UI_IN_JOB.store(true, Ordering::Release);
    let r = unsafe { aios_ui_try_call(&raw mut UI_JMP, ui_job, 0) };
    UI_IN_JOB.store(false, Ordering::Release);
    crate::arch::interrupts_enable();
    if r != 0 {
        UI_ON.store(false, Ordering::Release);
    }
    UI_JOBS.fetch_add(1, Ordering::Relaxed);
    UI_STATE.store(BG_DONE, Ordering::Release);
    true
}

/// The UI core is waiting for the AI's next job: sleep until the job
/// counter changes or an interrupt arrives.
pub fn ui_wait() {
    unsafe {
        crate::arch::interrupts_disable();
        core::arch::asm!("monitor", in("rax") &LINE.gen as *const _ as u64, in("ecx") 0, in("edx") 0, options(nostack));
        if LINE.gen.load(Ordering::Acquire) == UI_SEEN.load(Ordering::Acquire) && UI_ON.load(Ordering::Acquire) {
            core::arch::asm!("sti; mwait", in("eax") 0x20u32, in("ecx") 0u32, options(nostack));
        } else {
            crate::arch::interrupts_enable();
        }
    }
}

/// From the crash path: a crash on the UI core while it runs an AI job is
/// the AI's. Record it as an AI fault (the AI cores park, the service
/// stops) and return the UI core to its loop. Returns only if it was not.
pub fn ui_job_crashed(msg: &str) {
    if !ui_in_job() {
        return;
    }
    UI_IN_JOB.store(false, Ordering::Release);
    if !FAULTED.swap(true, Ordering::SeqCst) {
        // no allocation here: the crash may have happened inside the heap
        if let Some(mut b) = FAULT_MSG.try_lock() {
            let mut n = 0;
            for part in ["on the UI core while it helped: ", msg] {
                let k = part.len().min(b.len() - n);
                b[n..n + k].copy_from_slice(&part.as_bytes()[..k]);
                n += k;
            }
            FAULT_LEN.store(n, Ordering::Release);
        }
        RUN.store(false, Ordering::Release);
        LINE.gen.fetch_add(1, Ordering::AcqRel);
    }
    UI_ON.store(false, Ordering::Release);
    unsafe { aios_ui_unwind(&raw const UI_JMP) }
}

/// The service core helps the AI: sleep watching for its next job.
pub fn bg_helping() -> Option<&'static AtomicU64> {
    if BG_WID.load(Ordering::Acquire) != 0 && HAS_MWAIT.load(Ordering::Relaxed) && !BG_YIELD.load(Ordering::Relaxed) {
        Some(&LINE.gen)
    } else {
        None
    }
}

/// Let the service core help the AI (false) or keep it for the pages
/// (true). It sleeps in hlt while yielding, so it is woken to help again.
pub fn set_bg_yield(y: bool) {
    if BG_YIELD.swap(y, Ordering::AcqRel) && !y && BG_WID.load(Ordering::Acquire) != 0 {
        crate::sys::bg::wake();
    }
}

pub fn bg_helping_now() -> bool {
    BG_WID.load(Ordering::Acquire) != 0 && !BG_YIELD.load(Ordering::Relaxed)
}

pub fn bg_seen() -> u64 {
    BG_SEEN.load(Ordering::Acquire)
}

/// Claim up to `want` cores and start `leader` on the first one.
/// Returns the number of AI cores (0 = none free).
pub fn start(want: usize, leader: fn(usize, u64)) -> usize {
    if RUN.load(Ordering::Acquire) || FAULTED.load(Ordering::Relaxed) {
        return 0;
    }
    let f = crate::arch::cpuid::cpuid(1, 0);
    HAS_MWAIT.store(f.ecx & (1 << 3) != 0, Ordering::Relaxed);
    let got = crate::arch::smp::claim(want);
    if got.is_empty() {
        return 0;
    }
    for (i, &c) in got.iter().enumerate().take(APIC_IDS.len()) {
        APIC_IDS[i].store(crate::arch::smp::apic_of(c), Ordering::Relaxed);
    }
    // the service core helps with the parallel kernels between its own
    // jobs (memory is fast enough that a third core pays off)
    let bg = HAS_MWAIT.load(Ordering::Relaxed) && crate::sys::bg::available() && crate::sys::config::get("bg_ai").map(|v| v != "off").unwrap_or(true);
    BG_SEEN.store(LINE.gen.load(Ordering::Acquire), Ordering::Release);
    BG_WID.store(if bg { got.len() } else { 0 }, Ordering::Release);
    BG_STATE.store(BG_CLOSED, Ordering::Release);
    WORKERS.store(got.len() - 1, Ordering::Relaxed);
    RUN.store(true, Ordering::Release);
    if bg {
        // it may be asleep in hlt, deaf to the job counter
        crate::sys::bg::wake();
    }
    for (i, &c) in got.iter().enumerate().skip(1) {
        crate::arch::smp::start_on(c, worker, i as u64);
    }
    crate::arch::smp::start_on(got[0], leader, 0);
    let n = got.len();
    *CORES.lock() = got;
    n
}

/// Ask the leader and workers to finish; `reap` gives the cores back.
pub fn stop() {
    RUN.store(false, Ordering::Release);
    BG_WID.store(0, Ordering::Release);
    LINE.gen.fetch_add(1, Ordering::AcqRel);
}

/// Called from the main loop: release cores whose jobs have returned.
pub fn reap() -> bool {
    if RUN.load(Ordering::Acquire) || FAULTED.load(Ordering::Relaxed) {
        return false;
    }
    let mut g = CORES.lock();
    if g.is_empty() || g.iter().any(|&c| crate::arch::smp::busy(c)) {
        return false;
    }
    for &c in g.iter() {
        crate::arch::smp::release(c);
    }
    g.clear();
    for a in APIC_IDS.iter() {
        a.store(u32::MAX, Ordering::Relaxed);
    }
    true
}

pub fn cores() -> Vec<usize> {
    CORES.lock().clone()
}

pub fn running() -> bool {
    RUN.load(Ordering::Acquire)
}

/// True when the calling CPU is one of the AI cores.
pub fn on_ai_core() -> bool {
    let me = crate::arch::cpuid::apic_id();
    APIC_IDS.iter().any(|a| a.load(Ordering::Relaxed) == me)
}

/// Contain a crash on an AI core: record it, stop the service, park.
pub fn fault(msg: &str) -> ! {
    if !FAULTED.swap(true, Ordering::SeqCst) {
        if let Some(mut b) = FAULT_MSG.try_lock() {
            let n = msg.len().min(b.len());
            b[..n].copy_from_slice(&msg.as_bytes()[..n]);
            FAULT_LEN.store(n, Ordering::Release);
        }
        RUN.store(false, Ordering::Release);
        LINE.gen.fetch_add(1, Ordering::AcqRel);
    }
    park()
}

pub fn fault_message() -> Option<String> {
    if !FAULTED.load(Ordering::Acquire) {
        return None;
    }
    let b = FAULT_MSG.lock();
    Some(String::from_utf8_lossy(&b[..FAULT_LEN.load(Ordering::Acquire)]).into_owned())
}
