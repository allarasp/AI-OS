//! Core lending for the UI: a frame's parallel work (strips of the
//! picture) runs on the UI core and on whatever other cores can help.
//!
//! While a game is in front (`want(true)`):
//! - cores nobody has claimed are claimed for helping and given back when
//!   the game goes to the back, closes, or the AI wants to start;
//! - the AI's own cores take UI strips first: between the chunks of their
//!   own parallel jobs (`CorePool::leave`) and while they wait for work.
//!   So while a game is played the AI runs slower, it never stops.
//!
//! The UI core never waits for a helper that has not started: strips are
//! handed out from a counter, so whoever comes takes the next one and the
//! UI core does the rest itself. It only waits for strips in progress.
//! A helper that crashed (the AI core fault path parks it) is given up
//! after a while, and lending is turned off until the next boot.

use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// A game is in front and wants help.
static WANT: AtomicBool = AtomicBool::new(false);
/// A job is open for helpers.
static OPEN: AtomicBool = AtomicBool::new(false);
static DATA: AtomicUsize = AtomicUsize::new(0);
static META: AtomicUsize = AtomicUsize::new(0);
static NEXT: AtomicUsize = AtomicUsize::new(0);
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// helpers inside the open job
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
/// a helper never came back: no more lending
static BROKEN: AtomicBool = AtomicBool::new(false);
/// cores claimed for helping (not the AI's)
static OWN_RUN: AtomicBool = AtomicBool::new(false);
static OWN: crate::sys::sync::IrqLock<alloc::vec::Vec<usize>> = crate::sys::sync::IrqLock::new(alloc::vec::Vec::new());
/// strips run by helpers, by the UI core (since boot; for `lend` stats)
pub static HELPED: AtomicU64 = AtomicU64::new(0);
pub static SELF_RUN: AtomicU64 = AtomicU64::new(0);
/// helpers that took part in the last job
pub static LAST_HELPERS: AtomicUsize = AtomicUsize::new(0);
static JOINED: AtomicUsize = AtomicUsize::new(0);

/// Is a game in front asking for cores? (The AI's cores then poll
/// instead of sleeping between jobs.)
#[inline]
pub fn wanted() -> bool {
    WANT.load(Ordering::Relaxed)
}

/// A game comes to the front (true) or leaves it (false).
pub fn want(on: bool) {
    if BROKEN.load(Ordering::Relaxed) {
        return;
    }
    if crate::sys::config::get("game_cores").as_deref() == Some("off") {
        WANT.store(false, Ordering::Release);
        give_back();
        return;
    }
    if WANT.swap(on, Ordering::AcqRel) == on {
        return;
    }
    if on {
        claim_free();
        // the AI's cores may sleep in MWAIT: wake them to poll for strips
        crate::ai::cores::poke();
        crate::ai::local::poke();
    } else {
        give_back();
    }
}

/// Claim the cores nobody uses and start helpers on them.
fn claim_free() {
    let mut own = OWN.lock();
    if !own.is_empty() {
        return;
    }
    let got = crate::arch::smp::claim(usize::MAX);
    if got.is_empty() {
        return;
    }
    OWN_RUN.store(true, Ordering::Release);
    for &c in got.iter() {
        crate::arch::smp::start_on(c, own_helper, 0);
    }
    *own = got;
}

/// Stop the helpers on claimed cores and give the cores back (they
/// leave within one strip). Called when the game leaves the front and
/// before the AI claims cores.
pub fn give_back() {
    OWN_RUN.store(false, Ordering::Release);
    let mut own = OWN.lock();
    if own.is_empty() {
        return;
    }
    let end = crate::time::uptime_ms() + 500;
    for &c in own.iter() {
        while crate::arch::smp::busy(c) && crate::time::uptime_ms() < end {
            core::hint::spin_loop();
        }
        if !crate::arch::smp::busy(c) {
            crate::arch::smp::release(c);
        }
    }
    own.clear();
}

fn own_helper(_cpu: usize, _arg: u64) {
    while OWN_RUN.load(Ordering::Acquire) {
        if !help() {
            for _ in 0..32 {
                core::hint::spin_loop();
            }
        }
    }
}

/// Run `f(i)` for every i in 0..n, on this core and any helpers.
pub fn par(n: usize, f: &(dyn Fn(usize) + Sync)) {
    if n == 0 {
        return;
    }
    if !WANT.load(Ordering::Relaxed) || BROKEN.load(Ordering::Relaxed) || n == 1 {
        for i in 0..n {
            f(i);
        }
        return;
    }
    let (data, meta): (usize, usize) = unsafe { core::mem::transmute(f) };
    DATA.store(data, Ordering::SeqCst);
    META.store(meta, Ordering::SeqCst);
    COUNT.store(n, Ordering::SeqCst);
    NEXT.store(0, Ordering::SeqCst);
    JOINED.store(0, Ordering::SeqCst);
    OPEN.store(true, Ordering::SeqCst);
    loop {
        let i = NEXT.fetch_add(1, Ordering::AcqRel);
        if i >= n {
            break;
        }
        f(i);
        SELF_RUN.fetch_add(1, Ordering::Relaxed);
    }
    OPEN.store(false, Ordering::SeqCst);
    let t0 = crate::arch::rdtsc();
    let limit = crate::time::tsc_hz() / 4;
    while ACTIVE.load(Ordering::SeqCst) != 0 {
        if crate::arch::rdtsc().wrapping_sub(t0) > limit {
            // a helper is gone (crashed and parked): never wait again
            BROKEN.store(true, Ordering::SeqCst);
            WANT.store(false, Ordering::SeqCst);
            crate::warn!("lend: a helper core did not finish its strip; core lending is off");
            break;
        }
        core::hint::spin_loop();
    }
    LAST_HELPERS.store(JOINED.load(Ordering::Relaxed), Ordering::Relaxed);
}

/// Called by other cores when they can spare a moment: take strips of
/// the open job, if any. True when it ran some.
#[inline]
pub fn help() -> bool {
    if !OPEN.load(Ordering::Acquire) {
        return false;
    }
    help_slow()
}

#[inline(never)]
fn help_slow() -> bool {
    ACTIVE.fetch_add(1, Ordering::SeqCst);
    if !OPEN.load(Ordering::SeqCst) {
        ACTIVE.fetch_sub(1, Ordering::SeqCst);
        return false;
    }
    JOINED.fetch_add(1, Ordering::Relaxed);
    let (data, meta) = (DATA.load(Ordering::SeqCst), META.load(Ordering::SeqCst));
    let f: &(dyn Fn(usize) + Sync) = unsafe { core::mem::transmute((data, meta)) };
    let n = COUNT.load(Ordering::SeqCst);
    let mut ran = false;
    loop {
        let i = NEXT.fetch_add(1, Ordering::AcqRel);
        if i >= n {
            break;
        }
        f(i);
        ran = true;
        HELPED.fetch_add(1, Ordering::Relaxed);
    }
    ACTIVE.fetch_sub(1, Ordering::SeqCst);
    ran
}

/// For `lend` in the shell and the monitor.
pub fn status() -> alloc::string::String {
    alloc::format!(
        "core lending: {}, {} own helper cores, helpers in the last frame: {}, strips by helpers {} / by the UI core {}",
        if BROKEN.load(Ordering::Relaxed) { "off (a helper failed)" } else if wanted() { "on (a game is in front)" } else { "idle" },
        OWN.lock().len(),
        LAST_HELPERS.load(Ordering::Relaxed),
        HELPED.load(Ordering::Relaxed),
        SELF_RUN.load(Ordering::Relaxed)
    )
}
