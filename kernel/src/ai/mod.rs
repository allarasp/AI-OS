//! The AI control plane.
//!
//! Claude is connected through the Anthropic Messages API. The OS sends the
//! self-model plus a set of tools (read telemetry, run benchmarks, propose
//! tunable changes) and executes the tool calls it gets back, under the same
//! bounds and journal as every other change.

use crate::sys::config;
use crate::gfx::Color;
use crate::ui::theme;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub fn key() -> Option<String> {
    config::get("anthropic_key").filter(|k| k.len() > 20)
}

pub fn mask(k: &str) -> String {
    let k = k.trim();
    if k.len() <= 12 {
        return String::from("****");
    }
    format!("{}...{}", &k[..7], &k[k.len() - 4..])
}

pub mod agent;
pub mod claude;
pub mod cores;
pub mod knowledge;
pub mod local;
pub mod packages;
pub mod school;
pub mod sse;

pub fn key_changed() {
    claude::reset();
}

/// Cards produced by AI tasks, drained into the UI by the main loop.
pub static OUTBOX: crate::sys::sync::IrqLock<Vec<crate::ui::Entry>> = crate::sys::sync::IrqLock::new(Vec::new());
static ACTIVITY: crate::sys::sync::IrqLock<String> = crate::sys::sync::IrqLock::new(String::new());

pub fn set_activity(s: &str) {
    *ACTIVITY.lock() = String::from(s);
}

static LIVE: crate::sys::sync::IrqLock<(u64, Option<crate::ui::Entry>)> = crate::sys::sync::IrqLock::new((0, None));

/// The card currently being streamed (None when idle).
pub fn set_live(e: Option<crate::ui::Entry>) {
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

pub fn activity() -> String {
    ACTIVITY.lock().clone()
}

pub fn net_up() -> bool {
    crate::net::is_up()
}

pub fn ready() -> bool {
    key().is_some() && net_up()
}

pub fn status_line() -> String {
    match (key().is_some(), net_up()) {
        (true, true) => String::from("Claude is connected: anything that isn't a command goes to the AI."),
        (true, false) => format!("Claude key present; waiting for network ({}).", crate::net::status()),
        (false, _) => String::from("Claude is not connected yet. Type 'connect' to link it from your phone, or 'connect sk-ant-...'."),
    }
}

pub fn chip() -> (String, Color) {
    let a = activity();
    if !a.is_empty() {
        return (format!("Claude: {}...", a), theme::AI);
    }
    match (key().is_some(), net_up()) {
        (true, true) => (String::from("AI ready"), theme::AI),
        (true, false) => (String::from("AI: no network"), theme::WARN),
        (false, _) => (String::from("AI offline"), theme::DIM),
    }
}

pub fn describe() -> Vec<String> {
    let mut v = vec![status_line()];
    v.push(format!("conversation: {} messages (\'ai reset\' starts over)", claude::turns()));
    v.push(format!("model: {}", model()));
    v.push(format!("network: {}", crate::net::status()));
    if let Some(k) = key() {
        v.push(format!("key: {}", mask(&k)));
    }
    v.push(String::from("The AI sees the self-model (type 'model') and may only act through bounded, journaled tunables."));
    v
}

pub fn model() -> String {
    config::get("ai_model").unwrap_or_else(|| String::from("claude-opus-5-5"))
}

/// Send a request to Claude. The conversation runs as a background task;
/// its cards arrive through OUTBOX.
pub fn ask(prompt: &str) -> Vec<crate::ui::Entry> {
    use crate::ui::{Entry, Kind};
    if key().is_none() || !net_up() {
        return vec![Entry::new(Kind::Warn, "AI unavailable", vec![status_line()])];
    }
    if !activity().is_empty() {
        return vec![Entry::new(Kind::Warn, "AI busy", vec![String::from("Claude is still working on the previous request.")])];
    }
    set_activity("connecting");
    crate::sys::task::spawn("claude", claude::converse(String::from(prompt)));
    vec![]
}
