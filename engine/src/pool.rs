//! Parallel execution. The engine never spawns threads itself: the host
//! passes a pool of OS threads, the kernel passes its AI worker cores.

use core::ops::Range;
use core::sync::atomic::{AtomicUsize, Ordering};

pub trait Pool: Sync {
    /// Number of workers (including the caller).
    fn threads(&self) -> usize;
    /// Run `f(worker)` once on every worker in parallel and return when all
    /// have finished.
    fn run(&self, f: &(dyn Fn(usize) + Sync));
    /// Asked between chunks: should `worker` stop taking chunks? (An
    /// optional helper, such as a UI core lending idle time, leaves when
    /// it is needed again; the others finish its share.)
    fn leave(&self, _worker: usize) -> bool {
        false
    }
}

/// A pool that stops handing out work once `stop()` is true: the
/// computation in progress then finishes within one parallel job, with
/// meaningless results that the caller must discard (used to give the cores
/// back mid-way through a training step when the user needs the AI).
pub struct Abortable<'a> {
    pub inner: &'a dyn Pool,
    pub stop: &'a (dyn Fn() -> bool + Sync),
}

impl Pool for Abortable<'_> {
    fn threads(&self) -> usize {
        self.inner.threads()
    }
    fn run(&self, f: &(dyn Fn(usize) + Sync)) {
        if !(self.stop)() {
            self.inner.run(f)
        }
    }
    fn leave(&self, worker: usize) -> bool {
        self.inner.leave(worker)
    }
}

/// Runs everything on the calling thread.
pub struct Serial;

impl Pool for Serial {
    fn threads(&self) -> usize {
        1
    }
    fn run(&self, f: &(dyn Fn(usize) + Sync)) {
        f(0)
    }
}

/// Parallel for over `0..n` in chunks of `chunk`, load-balanced with an
/// atomic counter (a core interrupted by the kernel just takes fewer chunks).
pub fn par_for(pool: &dyn Pool, n: usize, chunk: usize, f: &(dyn Fn(Range<usize>) + Sync)) {
    let chunk = chunk.max(1);
    if pool.threads() <= 1 || n <= chunk {
        f(0..n);
        return;
    }
    let next = AtomicUsize::new(0);
    pool.run(&|w| loop {
        if pool.leave(w) {
            break;
        }
        let s = next.fetch_add(chunk, Ordering::Relaxed);
        if s >= n {
            break;
        }
        f(s..(s + chunk).min(n));
    });
}

/// A raw pointer that may be shared between workers that write disjoint
/// elements.
#[derive(Clone, Copy)]
pub struct SyncPtr<T>(pub *mut T);
unsafe impl<T> Send for SyncPtr<T> {}
unsafe impl<T> Sync for SyncPtr<T> {}

impl<T> SyncPtr<T> {
    pub fn new(s: &mut [T]) -> Self {
        SyncPtr(s.as_mut_ptr())
    }
    /// # Safety
    /// Callers must write disjoint ranges and stay in bounds.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn slice(&self, at: usize, len: usize) -> &mut [T] {
        core::slice::from_raw_parts_mut(self.0.add(at), len)
    }
    pub unsafe fn add_assign(&self, at: usize, v: T)
    where
        T: core::ops::AddAssign,
    {
        *self.0.add(at) += v
    }
    /// The raw pointer (a method, so closures capture the whole SyncPtr).
    pub fn ptr(&self) -> *mut T {
        self.0
    }
    pub unsafe fn write(&self, at: usize, v: T) {
        self.0.add(at).write(v)
    }
}
