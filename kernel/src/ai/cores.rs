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

static GEN: AtomicU64 = AtomicU64::new(0);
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

/// Parallel pool over the AI cores (only the leader calls `run`).
pub struct CorePool;

impl Pool for CorePool {
    fn threads(&self) -> usize {
        let bg = BG_WID.load(Ordering::Relaxed) != 0 && !BG_YIELD.load(Ordering::Relaxed);
        1 + WORKERS.load(Ordering::Relaxed) + bg as usize
    }
    // Every parallel job is a `par_for` that hands out chunks from a shared
    // counter, so a worker that never joins just leaves its chunks to the
    // others: that is what lets the service core join only when it is free.
    fn run(&self, f: &(dyn Fn(usize) + Sync)) {
        let n = WORKERS.load(Ordering::Relaxed);
        let bg = BG_WID.load(Ordering::Relaxed) != 0;
        if n == 0 && !bg {
            return f(0);
        }
        let (data, meta): (usize, usize) = unsafe { core::mem::transmute(f) };
        DONE.store(0, Ordering::Release);
        JOB_DATA.store(data, Ordering::Release);
        JOB_META.store(meta, Ordering::Release);
        // data first, then the claim state, then the generation: whatever
        // job the service core claims, it reads that job's data
        BG_STATE.store(if bg { BG_OPEN } else { BG_CLOSED }, Ordering::Release);
        GEN.fetch_add(1, Ordering::AcqRel);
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
    let mut seen = GEN.load(Ordering::Acquire);
    while RUN.load(Ordering::Acquire) && !FAULTED.load(Ordering::Relaxed) {
        let g = GEN.load(Ordering::Acquire);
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
        wait_change(&GEN, g);
    }
}

/// Called by the service core between its own jobs: run the AI's current
/// parallel job if there is a new one. True when it ran one.
pub fn bg_step() -> bool {
    let wid = BG_WID.load(Ordering::Acquire);
    if wid == 0 {
        return false;
    }
    let g = GEN.load(Ordering::Acquire);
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

/// The service core helps the AI: sleep watching for its next job.
pub fn bg_helping() -> Option<&'static AtomicU64> {
    if BG_WID.load(Ordering::Acquire) != 0 && HAS_MWAIT.load(Ordering::Relaxed) && !BG_YIELD.load(Ordering::Relaxed) {
        Some(&GEN)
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
    BG_SEEN.store(GEN.load(Ordering::Acquire), Ordering::Release);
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
    GEN.fetch_add(1, Ordering::AcqRel);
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
        GEN.fetch_add(1, Ordering::AcqRel);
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
