//! System monitor: the self-model at a glance (what the AI sees), live load
//! graph, per-core activity, memory, tunables and the AI's recent decisions.

use crate::gfx::{mix, Canvas, Size};
use crate::hw::machine;
use crate::sys::{telemetry, tune};
use crate::ui::theme::*;
use crate::ui::Surface;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub struct Monitor;

fn trunc(s: &str, w: i32) -> String {
    let n = (w / Size::S16.width()).max(4) as usize;
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n - 1).collect();
        t.push('~');
        t
    }
}

impl Surface for Monitor {
    fn title(&self) -> String {
        "System monitor".into()
    }

    fn render(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        cv.reset_clip();
        cv.clear(BG);
        let m = machine();
        let s = telemetry::last();
        let x = 12;
        let w = w - 24;
        let mut cy = 10;
        let section = |cv: &mut Canvas, cy: &mut i32, t: &str| {
            cv.text(x + 4, *cy, t, DIM, Size::S16, true);
            *cy += 22;
        };

        section(cv, &mut cy, "SELF-MODEL");
        cv.round_rect(x, cy, w, 74, 10, PANEL);
        cv.text(x + 12, cy + 8, &trunc(&m.product(), w - 24), TEXT, Size::S16, true);
        cv.text(x + 12, cy + 28, &trunc(&m.cpu.brand, w - 24), DIM, Size::S16, false);
        let feats = format!("{} cores · {} MHz · {} MB · {} PCI devices", m.cores(), m.tsc_hz / 1_000_000, m.mem.total_usable >> 20, m.pci.len());
        cv.text(x + 12, cy + 48, &trunc(&feats, w - 24), DIM, Size::S16, false);
        cy += 86;

        section(cv, &mut cy, "LIVE");
        let gh = 80;
        cv.round_rect(x, cy, w, gh + 40, 10, PANEL);
        let hist = telemetry::history(60);
        let (gx, gy, gw) = (x + 12, cy + 10, w - 24);
        for k in 0..=4 {
            cv.fill(gx, gy + k * gh / 4, gw, 1, BORDER);
        }
        if hist.len() >= 2 {
            let n = hist.len() as i32;
            let off = (60 - n).max(0);
            let px = |i: i32| gx + i * gw / 59;
            let mut prev: Option<(i32, i32)> = None;
            for (i, sm) in hist.iter().enumerate() {
                let xx = px(i as i32 + off);
                let yy = gy + gh - (sm.load_pct as i32 * gh / 100);
                cv.fill(xx, yy, 2, gy + gh - yy, mix(PANEL, ACCENT, 60));
                if let Some((a, b)) = prev {
                    cv.line(a, b, xx, yy, ACCENT);
                }
                prev = Some((xx, yy));
            }
        }
        let mut info = format!("load {}%", s.load_pct);
        if s.eff_mhz > 0 {
            info.push_str(&format!(" · {} MHz", s.eff_mhz));
        }
        if let Some(t) = s.temp_c {
            info.push_str(&format!(" · {}°C", t));
        }
        if let Some(wt) = s.pkg_watts_x10 {
            info.push_str(&format!(" · {}.{} W", wt / 10, wt % 10));
        }
        info.push_str(&format!(" · frame {} us", s.frame_us));
        cv.text(x + 12, cy + gh + 16, &trunc(&info, w - 24), TEXT, Size::S16, false);
        cy += gh + 52;

        section(cv, &mut cy, "CORES");
        let cores = crate::arch::smp::stats();
        let ch = 14 + cores.len() as i32 * 20;
        cv.round_rect(x, cy, w, ch, 10, PANEL);
        for (i, (id, jobs, idle)) in cores.iter().enumerate() {
            let ry = cy + 8 + i as i32 * 20;
            let label = if i == 0 { format!("cpu{} ui+net+ai", i) } else { format!("cpu{} worker", i) };
            cv.text(x + 12, ry, &label, DIM, Size::S16, false);
            let bx = x + 12 + 17 * Size::S16.width();
            let bw = w - (bx - x) - 110;
            let busy = if i == 0 { s.load_pct as i32 } else { 100 - (*idle as i32).min(100) };
            cv.round_rect(bx, ry + 4, bw.max(10), 8, 4, BORDER);
            cv.round_rect(bx, ry + 4, (bw * busy.clamp(0, 100) / 100).max(6), 8, 4, if busy > 80 { WARN } else { GOOD });
            cv.text(x + w - 96, ry, &format!("{} jobs", jobs), FAINT, Size::S16, false);
            let _ = id;
        }
        cy += ch + 12;

        section(cv, &mut cy, "MEMORY");
        cv.round_rect(x, cy, w, 46, 10, PANEL);
        let total = m.mem.total_usable.max(1);
        let used = s.mem_used.min(total);
        let bw = w - 24;
        cv.round_rect(x + 12, cy + 10, bw, 8, 4, BORDER);
        cv.round_rect(x + 12, cy + 10, ((bw as u64 * used / total) as i32).max(8), 8, 4, GOOD);
        cv.text(x + 12, cy + 24, &format!("{} MB used of {} MB", used >> 20, total >> 20), DIM, Size::S16, false);
        cy += 58;

        if cy + 60 < h {
            section(cv, &mut cy, "TUNABLES");
            let rows: Vec<(String, String, bool)> = tune::TUNABLES
                .iter()
                .filter_map(|t| {
                    let v = (t.get)()?;
                    let changed = tune::JOURNAL.lock().iter().any(|c| c.key == t.key);
                    Some((t.key.to_string(), tune::fmt_value(t, v), changed))
                })
                .collect();
            let room = ((h - cy - 16) / 20).max(0) as usize;
            let rows = &rows[..rows.len().min(room)];
            let th = rows.len() as i32 * 20 + 14;
            cv.round_rect(x, cy, w, th, 10, PANEL);
            for (k, (key, val, changed)) in rows.iter().enumerate() {
                let ry = cy + 7 + k as i32 * 20;
                cv.text(x + 12, ry, key, DIM, Size::S16, false);
                let vw = Canvas::text_width(val, Size::S16);
                cv.text(x + w - 12 - vw, ry, val, if *changed { GOOD } else { TEXT }, Size::S16, *changed);
            }
            cy += th + 12;
        }

        let j = tune::JOURNAL.lock();
        let items: Vec<String> = j.iter().rev().filter(|c| c.reason != "restore after experiment" && c.reason != "experiment").take(6).map(|c| format!("{} {} -> {} ({})", c.by, c.key, c.to, c.reason)).collect();
        drop(j);
        if !items.is_empty() && cy + 60 < h {
            section(cv, &mut cy, "RECENT DECISIONS");
            let room = ((h - cy - 16) / 20).max(0) as usize;
            let items = &items[..items.len().min(room)];
            let jh = items.len() as i32 * 20 + 14;
            cv.round_rect(x, cy, w, jh, 10, PANEL);
            for (k, it) in items.iter().enumerate() {
                cv.text(x + 12, cy + 7 + k as i32 * 20, &trunc(it, w - 24), DIM, Size::S16, false);
            }
        }
    }
}
