//! Settings: keyboard, mouse, time zone, display, network, Claude, remote
//! development and power. Every choice is saved in NVRAM (`config::set`)
//! and applied at once.

use crate::gfx::{mix, Canvas, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::sys::config;
use crate::ui::shell::Outcome;
use crate::ui::theme::*;
use crate::ui::Surface;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone)]
enum Act {
    Set(&'static str, String),
    Connect,
    Disconnect,
    Unpair,
    SyncTime,
    Reboot,
    Shutdown,
    Section(usize),
}

const SECTIONS: [&str; 7] = ["Keyboard", "Mouse", "Date & time", "Display", "Network", "Claude", "System"];

pub struct Settings {
    section: usize,
    hits: Vec<(i32, i32, i32, i32, Act)>,
    note: String,
}

impl Settings {
    pub fn new() -> Self {
        Settings { section: 0, hits: Vec::new(), note: String::new() }
    }
}

fn heading(cv: &mut Canvas, x: i32, y: &mut i32, t: &str) {
    cv.text(x, *y, t, TEXT, Size::S20, true);
    *y += 34;
}

fn label(cv: &mut Canvas, x: i32, y: &mut i32, t: &str) {
    cv.text(x, *y, t, DIM, Size::S16, false);
    *y += 24;
}

impl Settings {
    fn chips(&mut self, cv: &mut Canvas, x: i32, y: &mut i32, items: &[(String, bool, Act)]) {
        let mut cx = x;
        let maxw = cv.w - 20;
        for (t, on, act) in items {
            let w = Canvas::text_width(t, Size::S16) + 24;
            if cx + w > maxw {
                cx = x;
                *y += 34;
            }
            cv.round_rect(cx, *y, w, 28, 14, if *on { mix(PANEL_HI, ACCENT, 110) } else { PANEL_HI });
            cv.text(cx + 12, *y + 6, t, if *on { TEXT } else { DIM }, Size::S16, *on);
            self.hits.push((cx, *y, w, 28, act.clone()));
            cx += w + 8;
        }
        *y += 44;
    }

    fn button(&mut self, cv: &mut Canvas, x: &mut i32, y: i32, t: &str, danger: bool, act: Act) {
        let w = Canvas::text_width(t, Size::S16) + 28;
        cv.round_rect(*x, y, w, 30, 8, if danger { mix(PANEL_HI, BAD, 60) } else { mix(PANEL_HI, ACCENT, 70) });
        cv.text(*x + 14, y + 7, t, TEXT, Size::S16, true);
        self.hits.push((*x, y, w, 30, act));
        *x += w + 10;
    }
}

impl Surface for Settings {
    fn title(&self) -> String {
        "Settings".into()
    }

    fn render(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        cv.reset_clip();
        cv.clear(BG);
        self.hits.clear();
        // sidebar
        let sw = 170;
        cv.fill(0, 0, sw, h, PANEL);
        for (i, s) in SECTIONS.iter().enumerate() {
            let y = 12 + i as i32 * 34;
            if i == self.section {
                cv.round_rect(8, y, sw - 16, 28, 8, mix(PANEL_HI, ACCENT, 80));
            }
            cv.text(20, y + 6, s, if i == self.section { TEXT } else { DIM }, Size::S16, i == self.section);
            self.hits.push((8, y, sw - 16, 28, Act::Section(i)));
        }
        let x = sw + 24;
        let mut y = 18;
        cv.set_clip(sw, 0, w - sw, h);
        match self.section {
            0 => {
                heading(cv, x, &mut y, "Keyboard");
                label(cv, x, &mut y, "Layout");
                let cur = crate::hw::keyboard::layout();
                let items: Vec<(String, bool, Act)> = crate::hw::keyboard::LAYOUTS.iter().map(|(c, n)| (String::from(*n), *c == cur, Act::Set("keyboard", String::from(*c)))).collect();
                self.chips(cv, x, &mut y, &items);
                label(cv, x, &mut y, &format!("Caps Lock {}   ·   Num Lock {}", if crate::hw::keyboard::caps() { "on" } else { "off" }, if crate::hw::keyboard::num() { "on" } else { "off" }));
                y += 6;
                let tips = [
                    "Estonian: AltGr+2 @  AltGr+7 {  AltGr+8 [  AltGr+e €  AltGr+s š  AltGr+z ž",
                    "The key left of 1 is ˇ (then s/z gives š/ž); Shift+it is ~ (then o gives õ).",
                    "Shortcuts: Ctrl+C/X/V copy, cut, paste · Alt+Tab switch window · Ctrl+M maximize",
                ];
                for t in tips {
                    cv.text(x, y, t, FAINT, Size::S16, false);
                    y += 22;
                }
            }
            1 => {
                heading(cv, x, &mut y, "Mouse");
                label(cv, x, &mut y, "Pointer speed");
                let cur = crate::ui::desk::mouse_speed();
                let names = ["Slow", "Normal", "Faster", "Fast", "Fastest"];
                let items: Vec<(String, bool, Act)> = (1..=5u32).map(|v| (String::from(names[v as usize - 1]), v == cur, Act::Set("mouse_speed", format!("{}", v)))).collect();
                self.chips(cv, x, &mut y, &items);
                label(cv, x, &mut y, "Right-click windows, files and the desktop for more actions.");
            }
            2 => {
                heading(cv, x, &mut y, "Date & time");
                let (yy, mo, d, hh, mm, ss) = crate::time::civil(crate::time::local_now());
                cv.text(x, y, &format!("{:02}:{:02}:{:02}", hh, mm, ss), TEXT, Size::S32, true);
                y += 42;
                label(cv, x, &mut y, &format!("{}-{:02}-{:02}   {}   (set from the internet with NTP)", yy, mo, d, crate::time::zone_label()));
                y += 4;
                label(cv, x, &mut y, "Time zone");
                let cur = config::get("timezone").unwrap_or_else(|| "UTC".into());
                let items: Vec<(String, bool, Act)> = crate::time::ZONES.iter().map(|(c, n)| (String::from(*n), *c == cur, Act::Set("timezone", String::from(*c)))).collect();
                self.chips(cv, x, &mut y, &items);
                let mut bx = x;
                self.button(cv, &mut bx, y, "Sync now", false, Act::SyncTime);
            }
            3 => {
                heading(cv, x, &mut y, "Display");
                let m = crate::hw::machine();
                label(cv, x, &mut y, &format!("{} x {} pixels, 32-bit colour, software compositor", m.fb.width, m.fb.height));
                let dinfo = unsafe { &*(&raw const crate::uefi::DISPLAY) };
                if let Some((ew, eh)) = dinfo.edid {
                    label(cv, x, &mut y, &format!("Monitor's preferred mode: {} x {}", ew, eh));
                }
                if dinfo.n > 0 {
                    label(cv, x, &mut y, &format!("Firmware started at {} x {}", dinfo.initial.0, dinfo.initial.1));
                }
                label(cv, x, &mut y, &format!("Frame time {} µs", crate::sys::telemetry::last().frame_us));
            }
            4 => {
                heading(cv, x, &mut y, "Network");
                for l in crate::net::describe().iter().take(9) {
                    cv.text(x, y, l, DIM, Size::S16, false);
                    y += 22;
                }
            }
            5 => {
                heading(cv, x, &mut y, "Claude");
                label(cv, x, &mut y, &crate::ai::status_line());
                if let Some(k) = crate::ai::key() {
                    label(cv, x, &mut y, &format!("API key {}", crate::ai::mask(&k)));
                }
                y += 6;
                let mut bx = x;
                self.button(cv, &mut bx, y, "Link with phone", false, Act::Connect);
                if crate::ai::key().is_some() {
                    self.button(cv, &mut bx, y, "Disconnect", true, Act::Disconnect);
                }
                y += 50;
                heading(cv, x, &mut y, "Remote development");
                for l in crate::net::devd::describe() {
                    cv.text(x, y, &l, DIM, Size::S16, false);
                    y += 22;
                }
                y += 6;
                if crate::net::devd::token().is_some() {
                    let mut bx = x;
                    self.button(cv, &mut bx, y, "Revoke pairing", true, Act::Unpair);
                }
            }
            _ => {
                heading(cv, x, &mut y, "System");
                let m = crate::hw::machine();
                for l in [
                    format!("{}", m.product()),
                    format!("{}", m.cpu.brand),
                    format!("{} MB memory · {} cores", m.mem.total_usable >> 20, m.cores()),
                    format!("AI-OS {} · build {}", env!("CARGO_PKG_VERSION"), crate::net::devd::BUILD),
                    format!("up {} min · booted in {} ms", crate::time::uptime_ms() / 60000, m.boot_ms),
                ] {
                    cv.text(x, y, &l, DIM, Size::S16, false);
                    y += 22;
                }
                y += 14;
                let mut bx = x;
                self.button(cv, &mut bx, y, "Restart", false, Act::Reboot);
                self.button(cv, &mut bx, y, "Shut down", true, Act::Shutdown);
            }
        }
        if !self.note.is_empty() {
            cv.text(x, h - 28, &self.note, GOOD, Size::S16, false);
        }
        cv.reset_clip();
    }

    fn click(&mut self, x: i32, y: i32, _b: u8) -> Option<Outcome> {
        let hit = self.hits.iter().find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh).map(|h| h.4.clone())?;
        self.note.clear();
        match hit {
            Act::Section(i) => self.section = i,
            Act::Set(k, v) => {
                let ok = config::set(k, &v);
                self.note = if ok { String::from("saved") } else { String::from("applied (could not save to NVRAM)") };
            }
            Act::Connect => return Some(crate::ui::shell::run("connect")),
            Act::Disconnect => {
                config::set("anthropic_key", "");
                crate::ai::key_changed();
                self.note = String::from("Claude disconnected");
            }
            Act::Unpair => {
                crate::net::devd::unpair();
                self.note = String::from("remote pairing revoked");
            }
            Act::SyncTime => {
                crate::net::resync_time();
                self.note = String::from("syncing with pool.ntp.org...");
            }
            Act::Reboot => return Some(Outcome::Reboot),
            Act::Shutdown => return Some(Outcome::Shutdown),
        }
        None
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        match ev.key {
            Key::Up => self.section = self.section.saturating_sub(1),
            Key::Down => self.section = (self.section + 1).min(SECTIONS.len() - 1),
            _ => {}
        }
        None
    }
}
