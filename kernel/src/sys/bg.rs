//! The service core: one application processor that runs background work
//! for the UI (today: page scripts), so a slow web page never freezes the
//! screen. The UI core hands over a job with everything it needs and keeps
//! drawing; the result comes back through a `Task`.
//!
//! The core is claimed at boot before the AI takes the rest (`bg_core=off`
//! gives it to the AI). Without it, `run` simply runs the job in place.
//! A crash on this core is contained like one on an AI core: the job is
//! lost, the machine keeps running.

use crate::sys::sync::IrqLock;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

type Job = Box<dyn FnOnce() + Send>;

static QUEUE: IrqLock<VecDeque<Job>> = IrqLock::new(VecDeque::new());
/// CPU index of the service core (0 = none)
static CORE: AtomicUsize = AtomicUsize::new(0);
static APIC: AtomicU32 = AtomicU32::new(u32::MAX);
static FAULTED: AtomicBool = AtomicBool::new(false);
static FAULT_MSG: IrqLock<[u8; 256]> = IrqLock::new([0; 256]);
static FAULT_LEN: AtomicUsize = AtomicUsize::new(0);
pub static JOBS: AtomicUsize = AtomicUsize::new(0);

/// Claim the service core (at boot, before the AI claims its cores).
pub fn init() {
    if crate::sys::config::get("bg_core").map(|v| v == "off").unwrap_or(false) {
        return;
    }
    // keep at least one core for the AI
    if crate::arch::smp::online() < 3 {
        return;
    }
    let got = crate::arch::smp::claim(1);
    let Some(&c) = got.first() else { return };
    APIC.store(crate::arch::smp::apic_of(c), Ordering::Release);
    CORE.store(c, Ordering::Release);
    crate::arch::smp::start_on(c, main_loop, 0);
    crate::info!("bg: CPU {} is the service core (page scripts)", c);
}

fn main_loop(_cpu: usize, _arg: u64) {
    loop {
        // the AI's parallel kernels first: its other cores wait for us
        if crate::ai::cores::bg_step() {
            continue;
        }
        crate::arch::interrupts_disable();
        let job = QUEUE.lock().pop_front();
        match job {
            Some(j) => {
                crate::arch::interrupts_enable();
                j();
                JOBS.fetch_add(1, Ordering::Relaxed);
            }
            None => match crate::ai::cores::bg_helping() {
                // watch the AI's job counter: a store to it or an
                // interrupt (our wake-up IPI) ends the wait
                Some(gen) => unsafe {
                    core::arch::asm!("monitor", in("rax") gen as *const _ as u64, in("ecx") 0, in("edx") 0, options(nostack));
                    if gen.load(Ordering::Acquire) == crate::ai::cores::bg_seen() && QUEUE.lock().is_empty() {
                        core::arch::asm!("sti; mwait", in("eax") 0x20u32, in("ecx") 0u32, options(nostack));
                    } else {
                        crate::arch::interrupts_enable();
                    }
                },
                // the queue was empty with interrupts off: sti;hlt is
                // atomic, so the wake-up IPI of a later push is not missed
                None => crate::arch::sti_hlt(),
            },
        }
    }
}

/// Wake the service core (it re-checks its queue and the AI's jobs).
pub fn wake() {
    let a = APIC.load(Ordering::Acquire);
    if a != u32::MAX {
        crate::arch::apic::send_ipi(a, crate::arch::smp::VEC_WAKE as u32);
    }
}

/// True when the service core exists and has not crashed.
pub fn available() -> bool {
    CORE.load(Ordering::Acquire) != 0 && !FAULTED.load(Ordering::Acquire)
}

pub fn core() -> Option<usize> {
    let c = CORE.load(Ordering::Acquire);
    if c == 0 { None } else { Some(c) }
}

pub fn on_bg_core() -> bool {
    let a = APIC.load(Ordering::Acquire);
    a != u32::MAX && crate::arch::cpuid::apic_id() == a
}

/// Contain a crash on the service core: record it and park the core.
pub fn fault(msg: &str) -> ! {
    if !FAULTED.swap(true, Ordering::SeqCst) {
        if let Some(mut b) = FAULT_MSG.try_lock() {
            let n = msg.len().min(b.len());
            b[..n].copy_from_slice(&msg.as_bytes()[..n]);
            FAULT_LEN.store(n, Ordering::Release);
        }
    }
    loop {
        unsafe { core::arch::asm!("cli; hlt") };
    }
}

pub fn faulted() -> bool {
    FAULTED.load(Ordering::Acquire)
}

pub fn fault_message() -> Option<String> {
    if !faulted() {
        return None;
    }
    let b = FAULT_MSG.lock();
    Some(String::from_utf8_lossy(&b[..FAULT_LEN.load(Ordering::Acquire)]).into_owned())
}

/// A job's result, filled in by the service core.
pub struct Task<T> {
    slot: Arc<IrqLock<Option<T>>>,
}

impl<T> Task<T> {
    /// The result, once (None while the job runs).
    pub fn take(&self) -> Option<T> {
        self.slot.lock().take()
    }
}

/// Run `f` on the service core (or right here when there is none). A redraw
/// is requested when the result is ready.
pub fn run<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Task<T> {
    let slot = Arc::new(IrqLock::new(None));
    if !available() {
        *slot.lock() = Some(f());
        return Task { slot };
    }
    let s2 = slot.clone();
    QUEUE.lock().push_back(Box::new(move || {
        let r = f();
        *s2.lock() = Some(r);
        crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
    }));
    crate::arch::apic::send_ipi(APIC.load(Ordering::Acquire), crate::arch::smp::VEC_WAKE as u32);
    Task { slot }
}
