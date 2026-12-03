//! Persistent configuration as `key=value` lines.
//!
//! Sources, later ones winning:
//!   1. `\aios\config` on the boot volume (handy for first setup: put your
//!      API key on the USB stick)
//!   2. the `AiosConfig` UEFI NVRAM variable (what `set`/`connect` write)
//!
//! NVRAM survives reinstalls and needs no disk driver.

use crate::sys::sync::IrqLock;
use crate::uefi::Runtime;
use alloc::string::String;
use alloc::vec::Vec;

pub static CONFIG: IrqLock<Vec<(String, String)>> = IrqLock::new(Vec::new());
pub static mut RUNTIME: Runtime = Runtime(core::ptr::null_mut());

pub fn runtime() -> &'static Runtime {
    unsafe { &*(&raw const RUNTIME) }
}

pub fn load_text(text: &str) {
    let mut c = CONFIG.lock();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            if let Some(e) = c.iter_mut().find(|e| e.0 == k) {
                e.1 = String::from(v);
            } else {
                c.push((String::from(k), String::from(v)));
            }
        }
    }
}

pub fn get(k: &str) -> Option<String> {
    CONFIG.lock().iter().find(|e| e.0 == k).map(|e| e.1.clone())
}

/// Settings that take effect immediately when changed.
pub fn apply(k: &str, v: &str) {
    match k {
        "keyboard" => crate::hw::keyboard::set_layout(v),
        "timezone" => crate::time::set_zone(v),
        "mouse_speed" => crate::ui::desk::set_mouse_speed(v.parse().unwrap_or(2)),
        _ => {}
    }
}

/// Apply every live setting (after loading the config at boot).
pub fn apply_all() {
    let items: Vec<(String, String)> = CONFIG.lock().clone();
    for (k, v) in items {
        apply(&k, &v);
    }
}

pub fn set(k: &str, v: &str) -> bool {
    apply(k, v);
    {
        let mut c = CONFIG.lock();
        if let Some(e) = c.iter_mut().find(|e| e.0 == k) {
            e.1 = String::from(v);
        } else {
            c.push((String::from(k), String::from(v)));
        }
    }
    persist()
}

pub fn persist() -> bool {
    let mut s = String::new();
    for (k, v) in CONFIG.lock().iter() {
        s.push_str(k);
        s.push('=');
        s.push_str(v);
        s.push('\n');
    }
    runtime().set_var("AiosConfig", s.as_bytes())
}

pub fn load_nvram() {
    let mut buf = alloc::vec![0u8; 8192];
    if let Some(n) = runtime().get_var("AiosConfig", &mut buf) {
        if let Ok(t) = core::str::from_utf8(&buf[..n]) {
            load_text(t);
        }
    }
}
