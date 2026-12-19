//! Juku, the built-in AI: the local model (`local`) on the AI cores, its
//! tools (`agent`, `tools`), memory (`knowledge`) and learning (`school`,
//! `packages`). Everything runs on this machine; there is no cloud AI.

use crate::gfx::Color;
use crate::ui::theme;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub mod agent;
pub mod cores;
pub mod episodes;
pub mod exam;
pub mod juhans;
pub mod skills;
pub mod compute;
pub mod practice;
pub mod jengines;
pub mod kpacks;
pub mod knowledge;
pub mod local;
pub mod packages;
pub mod school;
pub mod tools;

/// Cards produced by AI tasks, drained into the UI by the main loop.
pub static OUTBOX: crate::sys::sync::IrqLock<Vec<crate::ui::Entry>> = crate::sys::sync::IrqLock::new(Vec::new());
static ACTIVITY: crate::sys::sync::IrqLock<String> = crate::sys::sync::IrqLock::new(String::new());

pub fn set_activity(s: &str) {
    *ACTIVITY.lock() = String::from(s);
}

static LIVE: crate::sys::sync::IrqLock<(u64, Option<crate::ui::Entry>)> = crate::sys::sync::IrqLock::new((0, None));

/// The card currently being streamed (None when idle).
pub fn set_live(e: Option<crate::ui::Entry>) {
    if local::QUIET.load(core::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let mut g = LIVE.lock();
    g.0 += 1;
    g.1 = e;
}

pub fn live_version() -> u64 {
    LIVE.lock().0
}

pub fn live() -> Option<crate::ui::Entry> {
    LIVE.lock().1.clone()
}

/// What Juku is doing now ("" when idle).
pub fn activity() -> String {
    let a = ACTIVITY.lock().clone();
    if !a.is_empty() {
        return a;
    }
    match local::status().state.as_str() {
        "busy" => String::from("working"),
        "loading" | "starting" => String::from("loading the model"),
        _ if local::busy() => String::from("working"),
        _ => String::new(),
    }
}

pub fn net_up() -> bool {
    crate::net::is_up()
}

/// One line for status screens.
pub fn status_line() -> String {
    let st = local::status();
    match &st.model {
        Some(m) => format!("Juku is ready ({}, local)", m.name),
        None => String::from("Juku has no model loaded yet ('llm' shows how to load one)."),
    }
}

/// The top-bar chip: what Juku is doing right now.
pub fn chip() -> (String, Color) {
    let a = activity();
    if !a.is_empty() {
        return (format!("Juku: {}...", a), theme::AI);
    }
    if local::status().model.is_some() {
        (String::from("Juku ready"), theme::AI)
    } else {
        (String::from("Juku: no model"), theme::DIM)
    }
}
