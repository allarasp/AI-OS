//! A minimal cooperative executor. Tasks are `async` blocks polled from the
//! main loop each iteration; leaf futures (sockets) simply return `Pending`
//! until their hardware has progressed, so no wakers are needed.

use crate::sys::sync::IrqLock;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};

type Task = Pin<Box<dyn Future<Output = ()>>>;

struct Slot {
    name: String,
    fut: Task,
}

// Tasks only ever run on the main loop's CPU.
struct Tasks(Vec<Slot>);
unsafe impl Send for Tasks {}

static TASKS: IrqLock<Tasks> = IrqLock::new(Tasks(Vec::new()));
static NEW: IrqLock<Tasks> = IrqLock::new(Tasks(Vec::new()));

pub fn spawn(name: &str, f: impl Future<Output = ()> + 'static) {
    NEW.lock().0.push(Slot { name: String::from(name), fut: Box::pin(f) });
}

pub fn count() -> usize {
    TASKS.lock().0.len() + NEW.lock().0.len()
}

pub fn names() -> Vec<String> {
    TASKS.lock().0.iter().map(|s| s.name.clone()).collect()
}

/// Poll every task once. Returns true if any task is still alive.
pub fn poll_all() -> bool {
    // take the list out so tasks can spawn new tasks while running
    let mut list = core::mem::take(&mut TASKS.lock().0);
    list.append(&mut NEW.lock().0);
    let mut cx = Context::from_waker(Waker::noop());
    list.retain_mut(|s| s.fut.as_mut().poll(&mut cx).is_pending());
    let alive = !list.is_empty();
    let mut g = TASKS.lock();
    list.append(&mut g.0);
    g.0 = list;
    alive
}

/// Yield once to the main loop.
pub async fn yield_now() {
    let mut first = true;
    core::future::poll_fn(|_| {
        if first {
            first = false;
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await
}

/// Run `f` for at most `ms` milliseconds; None if it did not finish.
pub async fn timeout<F: Future>(ms: u64, f: F) -> Option<F::Output> {
    let deadline = crate::time::uptime_ms() + ms;
    let mut f = Box::pin(f);
    core::future::poll_fn(move |cx| match f.as_mut().poll(cx) {
        core::task::Poll::Ready(v) => core::task::Poll::Ready(Some(v)),
        core::task::Poll::Pending if crate::time::uptime_ms() > deadline => core::task::Poll::Ready(None),
        core::task::Poll::Pending => core::task::Poll::Pending,
    })
    .await
}
