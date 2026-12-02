//! The local optimizer: measures, experiments, keeps what works.
//!
//! Every experiment is a transaction: snapshot -> change -> benchmark ->
//! commit if the gain clears the noise floor, otherwise roll back. The AI
//! planner (when online) proposes experiments in exactly the same form, so
//! it inherits the same safety net.

use super::bench;
use super::tune;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Minimum relative improvement (percent) before a change is kept.
pub const NOISE_PCT: u32 = 3;

pub struct Trial {
    pub key: &'static str,
    pub value: i64,
    pub score: u32,
}

pub struct Report {
    pub baseline: bench::Result,
    pub final_: bench::Result,
    pub lines: Vec<String>,
    pub kept: Vec<(&'static str, i64)>,
}

/// Run a single transactional experiment.
pub fn experiment(key: &'static str, value: i64, base: &bench::Result, by: &'static str, lines: &mut Vec<String>) -> Option<(bench::Result, u32)> {
    let t = tune::find(key)?;
    let before = (t.get)()?;
    if before == value {
        return None;
    }
    if let Err(e) = tune::apply(key, value, by, "experiment") {
        lines.push(format!("  {} = {}: skipped ({})", key, tune::fmt_value(t, value), e));
        return None;
    }
    let r = bench::run();
    let s = r.score_vs(base);
    lines.push(format!("  {} = {:<8} score {:>3}   copy {} MB/s  lat {} ns  int {} Mops", key, tune::fmt_value(t, value), s, r.copy_mbs, r.lat_ps / 1000, r.int_mops));
    // always restore; the caller commits the winner explicitly
    let _ = tune::apply(key, before, by, "restore after experiment");
    Some((r, s))
}

pub fn optimize() -> Report {
    let mut lines = Vec::new();
    let m = crate::hw::machine();
    let baseline = bench::run();
    lines.push(format!(
        "baseline: copy {} MB/s, latency {}.{:01} ns, int {} Mops, L1 {} MB/s ({} ms)",
        baseline.copy_mbs,
        baseline.lat_ps / 1000,
        baseline.lat_ps % 1000 / 100,
        baseline.int_mops,
        baseline.l1_mbs,
        baseline.took_ms
    ));
    let mut kept = Vec::new();

    // 1. Policy decisions that benchmarks cannot see (power, latency).
    if m.cpu.has.mwait && tune::IDLE_MODE.load(core::sync::atomic::Ordering::Relaxed) == 0 && !m.is_virtual() {
        if tune::apply("cpu.idle", 1, "optimizer", "mwait idles with lower wake latency").is_ok() {
            lines.push(String::from("policy: cpu.idle = mwait (faster wake-up, deeper sleep)"));
            kept.push(("cpu.idle", 1));
        }
    }
    if tune::find("sched.tick_hz").and_then(|t| (t.get)()) != Some(100) {
        if tune::apply("sched.tick_hz", 100, "optimizer", "input is interrupt-driven; fewer ticks save power").is_ok() {
            lines.push(String::from("policy: sched.tick_hz = 100 (input is interrupt-driven; 60% fewer wakeups)"));
            kept.push(("sched.tick_hz", 100));
        }
    }
    if tune::find("cpu.turbo").and_then(|t| (t.get)()) == Some(0) {
        if tune::apply("cpu.turbo", 1, "optimizer", "performance priority").is_ok() {
            lines.push(String::from("policy: cpu.turbo = on"));
            kept.push(("cpu.turbo", 1));
        }
    }
    if tune::find("cpu.hwp").and_then(|t| (t.get)()) == Some(1) {
        if tune::apply("cpu.epp", 0x40, "optimizer", "performance-leaning balance").is_ok() {
            lines.push(String::from("policy: cpu.epp = 64 (performance-leaning Speed Shift)"));
            kept.push(("cpu.epp", 0x40));
        }
    } else if let Some((_, _, turbo)) = tune::ratio_bounds() {
        if tune::find("cpu.ratio").and_then(|t| (t.get)()).is_some() {
            if tune::apply("cpu.ratio", turbo, "optimizer", "request max turbo ratio").is_ok() {
                lines.push(format!("policy: cpu.ratio = {} (request {} MHz turbo)", turbo, turbo * 100));
                kept.push(("cpu.ratio", turbo));
            }
        }
    }

    // 2. Measured experiments: hardware prefetcher configuration.
    if let Some(cur) = tune::find("cpu.prefetch_off").and_then(|t| (t.get)()) {
        lines.push(String::from("experiment: hardware prefetchers"));
        let mut best = (cur, 100u32);
        for v in [0i64, 1, 2, 4, 8, 3] {
            if let Some((_, s)) = experiment("cpu.prefetch_off", v, &baseline, "optimizer", &mut lines) {
                if s > best.1 {
                    best = (v, s);
                }
            }
        }
        if best.0 != cur && best.1 >= 100 + NOISE_PCT {
            let _ = tune::apply("cpu.prefetch_off", best.0, "optimizer", "measured win");
            lines.push(format!("  -> keep cpu.prefetch_off = {} (+{}%)", best.0, best.1 - 100));
            kept.push(("cpu.prefetch_off", best.0));
        } else {
            lines.push(String::from("  -> current prefetcher setup is already best; unchanged"));
        }
    } else {
        lines.push(String::from("experiment: prefetchers not controllable here (virtual machine or locked MSR)"));
    }

    if tune::find("cpu.hwp").and_then(|t| (t.get)()) == Some(0) {
        lines.push(String::from("suggestion: 'tune cpu.hwp on' hands P-states to the CPU (Speed Shift): typically faster ramp-up and lower idle power. One-way until reboot, so it needs your confirmation."));
    }

    let final_ = bench::run();
    lines.push(format!("final score vs baseline: {}", final_.score_vs(&baseline)));
    Report { baseline, final_, lines, kept }
}
