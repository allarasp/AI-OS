//! Tunables: every knob the OS exposes to the optimizer and to the AI.
//!
//! A tunable declares its bounds up front. Nothing, human or AI, can set
//! a value outside them, and every change is journaled so it can be rolled
//! back. This contract lets an AI drive the machine safely.

use crate::arch::msr;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicI64, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    /// Harmless; trivially reversible.
    Safe,
    /// Changes hardware behaviour (performance/power); reversible.
    Hardware,
    /// Cannot be undone until reboot.
    OneWay,
}

pub struct Tunable {
    pub key: &'static str,
    pub desc: &'static str,
    pub min: i64,
    pub max: i64,
    pub choices: &'static [&'static str],
    pub risk: Risk,
    pub get: fn() -> Option<i64>,
    pub set: fn(i64) -> Result<(), &'static str>,
}

pub static UI_REFRESH_MS: AtomicI64 = AtomicI64::new(1000);
pub static IDLE_MODE: AtomicI64 = AtomicI64::new(0);

fn ui_get() -> Option<i64> {
    Some(UI_REFRESH_MS.load(Ordering::Relaxed))
}
fn ui_set(v: i64) -> Result<(), &'static str> {
    UI_REFRESH_MS.store(v, Ordering::Relaxed);
    Ok(())
}

fn tick_get() -> Option<i64> {
    Some(crate::arch::apic::TICK_HZ.load(Ordering::Relaxed) as i64)
}
fn tick_set(v: i64) -> Result<(), &'static str> {
    crate::arch::apic::start_timer(v as u32);
    Ok(())
}

fn idle_get() -> Option<i64> {
    Some(IDLE_MODE.load(Ordering::Relaxed))
}
fn idle_set(v: i64) -> Result<(), &'static str> {
    if v == 1 && !crate::hw::machine().cpu.has.mwait {
        return Err("this CPU has no MONITOR/MWAIT");
    }
    IDLE_MODE.store(v, Ordering::Relaxed);
    Ok(())
}

fn pf_get() -> Option<i64> {
    if crate::hw::machine().is_virtual() {
        return None; // hypervisors fake or ignore this MSR
    }
    msr::read_safe(msr::MSR_PREFETCH_CONTROL).map(|v| (v & 0xf) as i64)
}
fn pf_set(v: i64) -> Result<(), &'static str> {
    let cur = msr::read_safe(msr::MSR_PREFETCH_CONTROL).ok_or("prefetch control MSR not available")?;
    if msr::write_safe(msr::MSR_PREFETCH_CONTROL, (cur & !0xf) | (v as u64 & 0xf)) {
        Ok(())
    } else {
        Err("CPU rejected the write")
    }
}

fn hwp_get() -> Option<i64> {
    if !crate::hw::machine().cpu.has.hwp {
        return None;
    }
    msr::read_safe(msr::IA32_PM_ENABLE).map(|v| (v & 1) as i64)
}
fn hwp_set(v: i64) -> Result<(), &'static str> {
    let cur = hwp_get().ok_or("HWP not supported")?;
    if v == 0 && cur == 1 {
        return Err("HWP cannot be disabled once enabled (until reboot)");
    }
    if v == 1 && !msr::write_safe(msr::IA32_PM_ENABLE, 1) {
        return Err("CPU rejected the write");
    }
    Ok(())
}

fn epp_get() -> Option<i64> {
    if hwp_get()? != 1 || !crate::hw::machine().cpu.has.hwp_epp {
        return None;
    }
    msr::read_safe(msr::IA32_HWP_REQUEST).map(|v| ((v >> 24) & 0xff) as i64)
}
fn epp_set(v: i64) -> Result<(), &'static str> {
    epp_get().ok_or("enable cpu.hwp first")?;
    let cur = msr::read_safe(msr::IA32_HWP_REQUEST).ok_or("HWP request MSR unavailable")?;
    let new = (cur & !(0xff << 24)) | ((v as u64 & 0xff) << 24);
    if msr::write_safe(msr::IA32_HWP_REQUEST, new) {
        Ok(())
    } else {
        Err("CPU rejected the write")
    }
}

/// Non-turbo max ratio, from MSR_PLATFORM_INFO.
pub fn ratio_bounds() -> Option<(i64, i64, i64)> {
    let p = msr::read_safe(msr::MSR_PLATFORM_INFO)?;
    let max_nt = ((p >> 8) & 0xff) as i64;
    let min = ((p >> 40) & 0xff) as i64;
    let turbo = msr::read_safe(msr::MSR_TURBO_RATIO_LIMIT).map(|v| (v & 0xff) as i64).unwrap_or(max_nt);
    if max_nt == 0 {
        return None;
    }
    Some((min.max(1), max_nt, turbo.max(max_nt)))
}

fn ratio_get() -> Option<i64> {
    if crate::hw::machine().is_virtual() || hwp_get() == Some(1) {
        return None;
    }
    ratio_bounds()?;
    msr::read_safe(msr::IA32_PERF_CTL).map(|v| ((v >> 8) & 0xff) as i64)
}
fn ratio_set(v: i64) -> Result<(), &'static str> {
    let (min, _, turbo) = ratio_bounds().ok_or("P-state control unavailable")?;
    if v < min || v > turbo {
        return Err("ratio outside what this CPU supports");
    }
    let cur = msr::read_safe(msr::IA32_PERF_CTL).ok_or("PERF_CTL unavailable")?;
    if msr::write_safe(msr::IA32_PERF_CTL, (cur & !0xff00) | ((v as u64) << 8)) {
        Ok(())
    } else {
        Err("CPU rejected the write")
    }
}

fn turbo_get() -> Option<i64> {
    if !crate::hw::machine().cpu.has.turbo && crate::hw::machine().is_virtual() {
        return None;
    }
    let v = msr::read_safe(msr::IA32_MISC_ENABLE)?;
    Some(if v & (1 << 38) != 0 { 0 } else { 1 })
}
fn turbo_set(v: i64) -> Result<(), &'static str> {
    let cur = msr::read_safe(msr::IA32_MISC_ENABLE).ok_or("MISC_ENABLE unavailable")?;
    let new = if v == 1 { cur & !(1 << 38) } else { cur | (1 << 38) };
    if msr::write_safe(msr::IA32_MISC_ENABLE, new) {
        Ok(())
    } else {
        Err("CPU rejected the write")
    }
}

pub static TUNABLES: &[Tunable] = &[
    Tunable {
        key: "ui.refresh_ms",
        desc: "How often live telemetry is sampled and redrawn (ms)",
        min: 100,
        max: 5000,
        choices: &[],
        risk: Risk::Safe,
        get: ui_get,
        set: ui_set,
    },
    Tunable {
        key: "sched.tick_hz",
        desc: "Timer interrupt frequency. Lower = fewer wakeups, less power",
        min: 50,
        max: 1000,
        choices: &[],
        risk: Risk::Safe,
        get: tick_get,
        set: tick_set,
    },
    Tunable {
        key: "cpu.idle",
        desc: "How the CPU waits when there is nothing to do",
        min: 0,
        max: 2,
        choices: &["hlt", "mwait", "poll"],
        risk: Risk::Safe,
        get: idle_get,
        set: idle_set,
    },
    Tunable {
        key: "cpu.prefetch_off",
        desc: "Bitmask of hardware prefetchers to disable (L2, L2-adjacent, DCU, DCU-IP)",
        min: 0,
        max: 15,
        choices: &[],
        risk: Risk::Hardware,
        get: pf_get,
        set: pf_set,
    },
    Tunable {
        key: "cpu.turbo",
        desc: "Allow Turbo Boost above base frequency",
        min: 0,
        max: 1,
        choices: &["off", "on"],
        risk: Risk::Hardware,
        get: turbo_get,
        set: turbo_set,
    },
    Tunable {
        key: "cpu.ratio",
        desc: "Requested P-state multiplier (x100 MHz) when HWP is off",
        min: 1,
        max: 60,
        choices: &[],
        risk: Risk::Hardware,
        get: ratio_get,
        set: ratio_set,
    },
    Tunable {
        key: "cpu.hwp",
        desc: "Hand frequency control to the CPU (Intel Speed Shift)",
        min: 0,
        max: 1,
        choices: &["off", "on"],
        risk: Risk::OneWay,
        get: hwp_get,
        set: hwp_set,
    },
    Tunable {
        key: "cpu.epp",
        desc: "Speed Shift energy/performance preference: 0 = fastest, 255 = most frugal",
        min: 0,
        max: 255,
        choices: &[],
        risk: Risk::Hardware,
        get: epp_get,
        set: epp_set,
    },
];

pub fn find(key: &str) -> Option<&'static Tunable> {
    TUNABLES.iter().find(|t| t.key == key)
}

/// A journal entry: every change ever made, with who asked and why.
#[derive(Clone)]
pub struct Change {
    pub at_ms: u64,
    pub key: &'static str,
    pub from: Option<i64>,
    pub to: i64,
    pub by: &'static str,
    pub reason: String,
}

pub static JOURNAL: crate::sys::sync::IrqLock<Vec<Change>> = crate::sys::sync::IrqLock::new(Vec::new());

pub fn parse_value(t: &Tunable, s: &str) -> Option<i64> {
    if let Some(i) = t.choices.iter().position(|c| c.eq_ignore_ascii_case(s)) {
        return Some(i as i64);
    }
    match s {
        "true" | "yes" => return Some(1),
        "false" | "no" => return Some(0),
        _ => {}
    }
    if let Some(h) = s.strip_prefix("0x") {
        return i64::from_str_radix(h, 16).ok();
    }
    s.parse().ok()
}

pub fn fmt_value(t: &Tunable, v: i64) -> String {
    if v >= 0 && (v as usize) < t.choices.len() {
        String::from(t.choices[v as usize])
    } else {
        alloc::format!("{}", v)
    }
}

/// The single entry point for changing a tunable.
pub fn apply(key: &str, v: i64, by: &'static str, reason: &str) -> Result<Option<i64>, String> {
    let t = find(key).ok_or_else(|| alloc::format!("no tunable named '{}'", key))?;
    let from = (t.get)();
    if from.is_none() && key != "cpu.hwp" {
        return Err(alloc::format!("{} is not available on this machine", key));
    }
    let max = if t.choices.is_empty() { t.max } else { (t.choices.len() as i64 - 1).min(t.max) };
    if v < t.min || v > max {
        return Err(alloc::format!("{} must be within {}..{}", key, t.min, max));
    }
    if t.risk == Risk::OneWay && by == "ai" {
        return Err(alloc::format!("{} is one-way; it needs explicit confirmation from the user", key));
    }
    (t.set)(v).map_err(String::from)?;
    crate::info!("tune {} {:?} -> {} by {} ({})", key, from, v, by, reason);
    JOURNAL.lock().push(Change { at_ms: crate::time::uptime_ms(), key: t.key, from, to: v, by, reason: String::from(reason) });
    Ok(from)
}

/// Snapshot of all current values (for transactional rollback).
pub fn snapshot() -> Vec<(&'static str, Option<i64>)> {
    TUNABLES.iter().map(|t| (t.key, (t.get)())).collect()
}

pub fn restore(snap: &[(&'static str, Option<i64>)], by: &'static str) {
    for (k, v) in snap {
        if let (Some(v), Some(t)) = (v, find(k)) {
            if (t.get)() != Some(*v) && t.risk != Risk::OneWay {
                let _ = apply(k, *v, by, "rollback");
            }
        }
    }
}
