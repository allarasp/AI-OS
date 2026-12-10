//! Settings: keyboard, mouse, time zone, display, network, Juku and remote
//! development, power. Every choice is saved in NVRAM (`config::set`)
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
    Unpair,
    SyncTime,
    Reboot,
    Shutdown,
    Section(usize),
    WifiConnect(String),
    WifiForget(String),
    WifiJoin(String),
    WifiDisconnect,
    WifiScan,
    WifiCancel,
}

const SECTIONS: [&str; 8] = ["Keyboard", "Mouse", "Date & time", "Display", "Network", "Wi-Fi", "Juku", "System"];
const WIFI: usize = 5;

pub struct Settings {
    section: usize,
    hits: Vec<(i32, i32, i32, i32, Act)>,
    note: String,
    /// the network a password is being typed for, and the password (shown
    /// as dots, wiped after use)
    pw_for: Option<String>,
    pw: String,
}

impl Settings {
    pub fn new() -> Self {
        Settings { section: 0, hits: Vec::new(), note: String::new(), pw_for: None, pw: String::new() }
    }

    fn wipe_pw(&mut self) {
        // overwrite the bytes before letting the buffer go
        unsafe { self.pw.as_bytes_mut().fill(0) };
        self.pw.clear();
        self.pw_for = None;
    }

    fn wifi(&mut self, cv: &mut Canvas, x: i32, y: &mut i32) {
        heading(cv, x, y, "Wi-Fi");
        if !crate::drivers::iwl::card_present() {
            label(cv, x, y, "No supported Wi-Fi card.");
            return;
        }
        let status = crate::drivers::iwl::link_lines();
        match &status {
            Some(l) => {
                for (i, t) in l.iter().enumerate() {
                    cv.text(x, *y, t, if i == 0 { TEXT } else { DIM }, Size::S16, i == 0);
                    *y += 24;
                }
                let addr = if crate::net::WIFI_UPLINK.load(core::sync::atomic::Ordering::Relaxed) {
                    alloc::vec![format!("carries the network (no Ethernet link): {}", crate::net::status())]
                } else {
                    crate::net::wlan::describe()
                };
                for l in addr {
                    cv.text(x, *y, &l, DIM, Size::S16, false);
                    *y += 22;
                }
                *y += 6;
                let mut bx = x;
                self.button(cv, &mut bx, *y, "Disconnect", true, Act::WifiDisconnect);
                *y += 44;
            }
            None => {
                label(cv, x, y, "Not connected.");
                let mut bx = x;
                self.button(cv, &mut bx, *y, "Scan for networks", false, Act::WifiScan);
                *y += 44;
            }
        }
        label(cv, x, y, "Connect automatically at start and after a lost link");
        let auto = crate::drivers::iwl::auto_enabled();
        self.chips(cv, x, y, &[(String::from("On"), auto, Act::Set("wifi_auto", "on".into())), (String::from("Off"), !auto, Act::Set("wifi_auto", "off".into()))]);
        label(cv, x, y, "Saved networks (only a key derived from the password is stored)");
        let saved = crate::drivers::iwl::saved_names();
        if saved.is_empty() {
            cv.text(x, *y, "none yet: join one below", FAINT, Size::S16, false);
            *y += 28;
        }
        for n in &saved {
            cv.text(x, *y + 7, n, TEXT, Size::S16, true);
            let mut bx = x + 240;
            if status.is_none() {
                self.button(cv, &mut bx, *y, "Connect", false, Act::WifiConnect(n.clone()));
            }
            self.button(cv, &mut bx, *y, "Forget", true, Act::WifiForget(n.clone()));
            *y += 38;
        }
        *y += 8;
        if let Some(net) = self.pw_for.clone() {
            label(cv, x, y, &format!("Password for '{}' (Enter to save and connect, Esc to cancel)", net));
            let w = 360;
            cv.round_rect(x, *y, w, 30, 6, PANEL_HI);
            let dots: String = core::iter::repeat('•').take(self.pw.chars().count()).collect();
            cv.text(x + 10, *y + 7, &format!("{}|", dots), TEXT, Size::S16, false);
            let mut bx = x + w + 10;
            self.button(cv, &mut bx, *y, "Cancel", false, Act::WifiCancel);
            *y += 44;
        }
        let found = crate::drivers::iwl::last_scan();
        if !found.is_empty() {
            label(cv, x, y, "Networks found in the last scan");
            for (n, ch, sig, secured) in found.iter().take(8) {
                if *y > cv.h - 70 {
                    break; // the rows that fit (the window can be enlarged)
                }
                cv.text(x, *y + 7, &format!("{:>4} dBm  ch {:>3}  {}", sig, ch, if *secured { "WPA2" } else { "open" }), DIM, Size::S16, false);
                cv.text(x + 190, *y + 7, n, TEXT, Size::S16, false);
                if !saved.contains(n) && *secured {
                    let mut bx = x + 450;
                    self.button(cv, &mut bx, *y, "Join", false, Act::WifiJoin(n.clone()));
                }
                *y += 36;
            }
        }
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
            WIFI => self.wifi(cv, x, &mut y),
            6 => {
                heading(cv, x, &mut y, "Juku");
                label(cv, x, &mut y, &crate::ai::status_line());
                label(cv, x, &mut y, "Runs on this machine only. The Learning Center shows what it learns.");
                y += 26;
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
            Act::Unpair => {
                crate::net::devd::unpair();
                self.note = String::from("remote pairing revoked");
            }
            Act::SyncTime => {
                crate::net::resync_time();
                self.note = String::from("syncing with pool.ntp.org...");
            }
            Act::WifiConnect(n) => {
                let log = crate::drivers::iwl::connect_cmd(&n);
                self.note = if crate::drivers::iwl::link_mac().is_some() {
                    format!("connected to '{}'", n)
                } else {
                    log.iter().rev().find(|l| l.starts_with("stopped")).cloned().unwrap_or("could not connect".into())
                };
            }
            Act::WifiForget(n) => {
                self.note = crate::drivers::iwl::forget_cmd(&n).join(" ");
            }
            Act::WifiJoin(n) => {
                self.wipe_pw();
                self.pw_for = Some(n);
            }
            Act::WifiCancel => self.wipe_pw(),
            Act::WifiDisconnect => {
                self.note = crate::drivers::iwl::disconnect_cmd().join(" ");
            }
            Act::WifiScan => {
                let log = crate::drivers::iwl::scan();
                self.note = log.first().cloned().unwrap_or_default();
            }
            Act::Reboot => return Some(Outcome::Reboot),
            Act::Shutdown => return Some(Outcome::Shutdown),
        }
        None
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        if self.section == WIFI && self.pw_for.is_some() {
            match ev.key {
                Key::Char(c) if self.pw.len() < 63 => self.pw.push(c),
                Key::Backspace => {
                    self.pw.pop();
                }
                Key::Esc => self.wipe_pw(),
                Key::Enter => {
                    let net = self.pw_for.clone().unwrap_or_default();
                    let r = crate::drivers::iwl::save_network(&net, &self.pw);
                    self.wipe_pw();
                    self.note = match r {
                        Ok(_) => {
                            crate::drivers::iwl::connect_cmd(&net);
                            if crate::drivers::iwl::link_mac().is_some() {
                                format!("saved and connected to '{}'", net)
                            } else {
                                format!("saved '{}', but connecting failed (wrong password?)", net)
                            }
                        }
                        Err(e) => e,
                    };
                }
                _ => {}
            }
            return None;
        }
        match ev.key {
            Key::Up => self.section = self.section.saturating_sub(1),
            Key::Down => self.section = (self.section + 1).min(SECTIONS.len() - 1),
            _ => {}
        }
        None
    }
}
