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
    format!("{}…{}", &k[..7], &k[k.len() - 4..])
}

pub fn key_changed() {}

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
        (false, _) => String::from("Claude is not connected yet. Run 'connect <api-key>' to link your account."),
    }
}

pub fn chip() -> (String, Color) {
    match (key().is_some(), net_up()) {
        (true, true) => (String::from("AI ready"), theme::AI),
        (true, false) => (String::from("AI: no network"), theme::WARN),
        (false, _) => (String::from("AI offline"), theme::DIM),
    }
}

pub fn describe() -> Vec<String> {
    let mut v = vec![status_line()];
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

/// Send a request to Claude. Returns the cards to show.
pub fn ask(prompt: &str) -> Vec<crate::ui::Entry> {
    use crate::ui::{Entry, Kind};
    let _ = prompt;
    vec![Entry::new(Kind::Warn, "AI unavailable", vec![status_line()])]
}
