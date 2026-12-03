//! The AI-OS surface: one conversational canvas instead of windows.
//!
//!  ┌ top bar: mark · live chips · clock ───────────────────────────────┐
//!  │ canvas: a stream of cards (you, the system,   │ self-model panel │
//!  │ the AI), scrollable                           │ live graphs,     │
//!  │                                               │ tunables, journal│
//!  └ intent bar: type a command or just say what you want ─────────────┘

pub mod shell;
pub mod theme;

use crate::sys::{telemetry, tune};
use crate::gfx::{Canvas, Color, Screen, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::hw::machine;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use theme::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    User,
    System,
    Ai,
    Good,
    Warn,
    Error,
}

impl Kind {
    fn color(self) -> Color {
        match self {
            Kind::User => DIM,
            Kind::System => ACCENT,
            Kind::Ai => AI,
            Kind::Good => GOOD,
            Kind::Warn => WARN,
            Kind::Error => BAD,
        }
    }
}

#[derive(Clone)]
pub struct Entry {
    pub kind: Kind,
    pub title: String,
    pub lines: Vec<String>,
    pub at_ms: u64,
}

/// Every card shown, as text with a sequence number: what remote tools
/// (the dev service) read to follow the screen.
pub static FEED: crate::sys::sync::IrqLock<alloc::collections::VecDeque<(u64, String)>> = crate::sys::sync::IrqLock::new(alloc::collections::VecDeque::new());
pub static FEED_SEQ: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

fn feed(e: &Entry) {
    let tag = match e.kind {
        Kind::User => "»",
        Kind::System => "system",
        Kind::Ai => "ai",
        Kind::Good => "ok",
        Kind::Warn => "warn",
        Kind::Error => "error",
    };
    let mut t = format!("[{}] {}", tag, e.title);
    for l in &e.lines {
        t.push_str("\n    ");
        t.push_str(l);
    }
    let seq = FEED_SEQ.fetch_add(1, core::sync::atomic::Ordering::Relaxed) + 1;
    let mut f = FEED.lock();
    f.push_back((seq, t));
    while f.len() > 300 {
        f.pop_front();
    }
}

impl Entry {
    pub fn new(kind: Kind, title: &str, lines: Vec<String>) -> Self {
        Entry { kind, title: title.to_string(), lines, at_ms: crate::time::uptime_ms() }
    }
}

const TOP: i32 = 40;
const INPUT_H: i32 = 56;
const PAD: i32 = 16;
const LH: i32 = 20; // body line height (16px font)

pub struct App {
    pub entries: Vec<Entry>,
    input: Vec<char>,
    cursor: usize,
    history: Vec<String>,
    hist_pos: usize,
    scroll: i32, // lines scrolled up from the bottom
    pub dirty: bool,
    pub pending: Option<String>,
    caret_on: bool,
    canvas: Canvas,
    screen: Screen,
    side_w: i32,
    pub live: Option<Entry>,
}

impl App {
    pub fn new(screen: Screen) -> Self {
        let w = screen.info.width;
        let h = screen.info.height;
        let side_w = if w >= 1200 { (w as i32 * 30 / 100).clamp(380, 560) } else { 0 };
        let mut a = App {
            entries: Vec::new(),
            input: Vec::new(),
            cursor: 0,
            history: Vec::new(),
            hist_pos: 0,
            scroll: 0,
            dirty: true,
            pending: None,
            caret_on: true,
            canvas: Canvas::new(w, h),
            screen,
            side_w,
            live: None,
        };
        a.welcome();
        a
    }

    fn welcome(&mut self) {
        let m = machine();
        let mut lines = vec![
            format!("I am running directly on {}.", m.product()),
            format!(
                "{} with {} cores, {} MB of usable memory, {} PCI devices. Booted in {} ms.",
                m.cpu.brand,
                m.cores(),
                m.mem.total_usable >> 20,
                m.pci.len(),
                m.boot_ms
            ),
            String::new(),
            "Ask me things in plain language, or type 'help'. Try:  optimize  ·  status  ·  hw  ·  model".to_string(),
        ];
        lines.push(crate::ai::status_line());
        self.entries.push(Entry::new(Kind::Ai, "Hello. This machine is now AI-native.", lines));
    }

    pub fn push(&mut self, e: Entry) {
        feed(&e);
        self.entries.push(e);
        if self.entries.len() > 200 {
            self.entries.remove(0);
        }
        self.scroll = 0;
        self.dirty = true;
    }

    /// Screen contents for remote tools: u32 width, u32 height, then runs
    /// of (count 1..=255, r, g, b).
    pub fn snapshot(&self) -> Vec<u8> {
        let cv = &self.canvas;
        let mut out = Vec::with_capacity(64 * 1024);
        out.extend_from_slice(&(cv.w as u32).to_le_bytes());
        out.extend_from_slice(&(cv.h as u32).to_le_bytes());
        let px = &cv.px;
        let mut i = 0;
        while i < px.len() {
            let p = px[i];
            let mut n = 1;
            while n < 255 && i + n < px.len() && px[i + n] == p {
                n += 1;
            }
            out.extend_from_slice(&[n as u8, (p >> 16) as u8, (p >> 8) as u8, p as u8]);
            i += n;
        }
        out
    }

    pub fn tick_caret(&mut self) {
        self.caret_on = !self.caret_on;
        self.dirty = true;
    }

    /// Returns a command for the kernel (reboot/shutdown/ai) if any.
    pub fn key(&mut self, ev: KeyEvent) -> Option<shell::Outcome> {
        self.dirty = true;
        self.caret_on = true;
        match ev.key {
            Key::Char('l') | Key::Char('L') if ev.ctrl => {
                self.entries.clear();
            }
            Key::Char('u') if ev.ctrl => {
                self.input.clear();
                self.cursor = 0;
            }
            Key::Char(c) => {
                self.input.insert(self.cursor, c);
                self.cursor += 1;
            }
            Key::Backspace => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.input.remove(self.cursor);
                }
            }
            Key::Delete => {
                if self.cursor < self.input.len() {
                    self.input.remove(self.cursor);
                }
            }
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(self.input.len()),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = self.input.len(),
            Key::Esc => {
                self.input.clear();
                self.cursor = 0;
            }
            Key::Up => {
                if self.hist_pos > 0 {
                    self.hist_pos -= 1;
                    self.input = self.history[self.hist_pos].chars().collect();
                    self.cursor = self.input.len();
                }
            }
            Key::Down => {
                if self.hist_pos + 1 < self.history.len() {
                    self.hist_pos += 1;
                    self.input = self.history[self.hist_pos].chars().collect();
                } else {
                    self.hist_pos = self.history.len();
                    self.input.clear();
                }
                self.cursor = self.input.len();
            }
            Key::PageUp => self.scroll += 10,
            Key::PageDown => self.scroll = (self.scroll - 10).max(0),
            Key::Tab => {
                let s: String = self.input.iter().collect();
                if let Some((c, _)) = shell::COMMANDS.iter().find(|(c, _)| c.starts_with(s.as_str()) && !s.is_empty()) {
                    self.input = c.chars().collect();
                    self.input.push(' ');
                    self.cursor = self.input.len();
                }
            }
            Key::Enter => {
                let line: String = self.input.iter().collect();
                self.input.clear();
                self.cursor = 0;
                return self.submit(&line);
            }
            _ => {}
        }
        None
    }

    pub fn submit(&mut self, line: &str) -> Option<shell::Outcome> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        if self.history.last().map(|h| h.as_str()) != Some(line) {
            self.history.push(line.to_string());
        }
        self.hist_pos = self.history.len();
        // never echo secrets
        let shown = if line.starts_with("connect ") { format!("connect {}", crate::ai::mask(&line[8..])) } else { line.to_string() };
        self.push(Entry::new(Kind::User, &shown, vec![]));
        match shell::run(line) {
            shell::Outcome::Entries(v) => {
                for e in v {
                    self.push(e);
                }
                None
            }
            shell::Outcome::Defer(e, cmd) => {
                self.push(e);
                self.pending = Some(cmd);
                None
            }
            shell::Outcome::Clear => {
                self.entries.clear();
                None
            }
            o => Some(o),
        }
    }

    /// Run deferred work (after the placeholder has been drawn).
    pub fn run_pending(&mut self) {
        if let Some(cmd) = self.pending.take() {
            if let shell::Outcome::Entries(v) = shell::run(&cmd) {
                // replace the placeholder
                self.entries.pop();
                FEED.lock().pop_back();
                for e in v {
                    self.push(e);
                }
            }
        }
    }

    // ------------------------------------------------------------ drawing

    pub fn render(&mut self) {
        let t0 = crate::arch::rdtsc();
        let w = self.canvas.w;
        let h = self.canvas.h;
        let side_w = self.side_w;
        {
            let cv = &mut self.canvas;
            cv.reset_clip();
            cv.clear(BG);
        }
        self.draw_top(w);
        let main_w = if side_w > 0 { w - side_w - PAD } else { w };
        self.draw_stream(0, TOP, main_w, h - TOP - INPUT_H);
        if side_w > 0 {
            self.draw_side(w - side_w - PAD, TOP + 8, side_w, h - TOP - INPUT_H - 8);
        }
        self.draw_input(0, h - INPUT_H, main_w);
        self.screen.present_all(&self.canvas);
        let us = crate::time::cycles_to_ns(crate::arch::rdtsc() - t0) / 1000;
        telemetry::FRAME_US.store(us, core::sync::atomic::Ordering::Relaxed);
        self.dirty = false;
    }

    fn draw_top(&mut self, w: i32) {
        let cv = &mut self.canvas;
        cv.vgradient(0, 0, w, TOP, BG_TOP, BG);
        cv.fill(0, TOP - 1, w, 1, BORDER);
        cv.diamond(PAD + 8, TOP / 2, 8, ACCENT);
        cv.diamond(PAD + 8, TOP / 2, 4, AI);
        let x = cv.text(PAD + 24, 10, "AI-OS", TEXT, Size::S20, true);
        let _ = cv.text(x + 10, 13, env!("CARGO_PKG_VERSION"), DIM, Size::S16, false);

        let s = telemetry::last();
        let m = machine();
        let mut chips: Vec<(String, Color)> = vec![
            (format!("CPU {}%", s.load_pct), if s.load_pct > 80 { WARN } else { TEXT }),
            (format!("MEM {}/{} MB", s.mem_used >> 20, m.mem.total_usable >> 20), TEXT),
        ];
        if s.eff_mhz > 0 {
            chips.push((format!("{} MHz", s.eff_mhz), TEXT));
        }
        if let Some(t) = s.temp_c {
            chips.push((format!("{}°C", t), if t > 85 { BAD } else if t > 70 { WARN } else { TEXT }));
        }
        if let Some(wt) = s.pkg_watts_x10 {
            chips.push((format!("{}.{} W", wt / 10, wt % 10), TEXT));
        }
        let (ai_txt, ai_col) = crate::ai::chip();
        chips.push((ai_txt, ai_col));
        let mut cx = 200;
        for (t, c) in chips {
            let tw = Canvas::text_width(&t, Size::S16) + 20;
            cv.round_rect(cx, 8, tw, 24, 12, PANEL_HI);
            cv.text(cx + 10, 12, &t, c, Size::S16, false);
            cx += tw + 8;
        }
        let (hh, mm, ss) = crate::time::hms();
        let clock = format!("{:02}:{:02}:{:02} UTC", hh, mm, ss);
        let cw = Canvas::text_width(&clock, Size::S16);
        cv.text(w - PAD - cw, 12, &clock, DIM, Size::S16, false);
    }

    fn draw_stream(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let cw = Size::S16.width();
        let inner_w = w - 2 * PAD - 24;
        let cols = (inner_w / cw).max(20) as usize;
        // lay out all entries into lines (bottom-up visible window)
        struct L<'a> {
            text: &'a str,
            kind: Kind,
            title: bool,
            first: bool,
            last: bool,
        }
        let mut lines: Vec<L> = Vec::new();
        for e in self.entries.iter().chain(self.live.iter()) {
            let start = lines.len();
            lines.push(L { text: &e.title, kind: e.kind, title: true, first: true, last: false });
            for l in &e.lines {
                if l.is_empty() {
                    lines.push(L { text: "", kind: e.kind, title: false, first: false, last: false });
                    continue;
                }
                let mut rest: &str = l;
                while !rest.is_empty() {
                    let n = rest.char_indices().nth(cols).map(|(i, _)| i).unwrap_or(rest.len());
                    // prefer breaking at a space
                    let cut = if n < rest.len() { rest[..n].rfind(' ').filter(|&p| p > n / 2).map(|p| p + 1).unwrap_or(n) } else { n };
                    lines.push(L { text: &rest[..cut], kind: e.kind, title: false, first: false, last: false });
                    rest = &rest[cut..];
                }
            }
            let n = lines.len();
            if n > start {
                lines[n - 1].last = true;
            }
        }
        // each card: 10px top pad, lines, 10px bottom pad, 10px gap
        let visible = (h - PAD) / LH;
        let max_scroll = (lines.len() as i32 + (self.entries.len() + self.live.is_some() as usize) as i32 * 2 - visible).max(0);
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }
        let cv = &mut self.canvas;
        cv.set_clip(x, y, w, h);
        let mut cy = y + h - 8 + self.scroll * LH;
        let mut i = lines.len();
        // walk backwards drawing cards
        while i > 0 && cy > y {
            // find card start
            let end = i;
            let mut s = i - 1;
            while !lines[s].first {
                s -= 1;
            }
            let n = (end - s) as i32;
            let card_h = n * LH + 16;
            let top = cy - card_h;
            if top < y + h && cy > y {
                let kind = lines[s].kind;
                let user = kind == Kind::User;
                let bg = if user { BG } else { PANEL };
                if !user {
                    cv.round_rect(x + PAD, top, w - 2 * PAD, card_h, 10, bg);
                    cv.round_rect(x + PAD, top + 8, 3, card_h - 16, 1, kind.color());
                }
                for (k, l) in lines[s..end].iter().enumerate() {
                    let ly = top + 8 + k as i32 * LH;
                    if l.title {
                        if user {
                            let tx = cv.text(x + PAD + 4, ly + 2, "» ", ACCENT, Size::S16, true);
                            cv.text(tx, ly + 2, l.text, TEXT, Size::S16, true);
                        } else {
                            cv.text(x + PAD + 16, ly + 2, l.text, kind.color(), Size::S16, true);
                        }
                    } else {
                        cv.text(x + PAD + 16, ly + 2, l.text, TEXT, Size::S16, false);
                    }
                }
                let _ = lines[end - 1].last;
            }
            cy = top - 10;
            i = s;
        }
        if self.scroll > 0 {
            let t = format!("scrolled {} lines up · PgDn to return", self.scroll);
            let tw = Canvas::text_width(&t, Size::S16) + 20;
            cv.round_rect(x + w - PAD - tw, y + 8, tw, 24, 12, PANEL_HI);
            cv.text(x + w - PAD - tw + 10, y + 12, &t, WARN, Size::S16, false);
        }
        cv.reset_clip();
    }

    fn draw_input(&mut self, x: i32, y: i32, w: i32) {
        let cv = &mut self.canvas;
        let bx = x + PAD;
        let bw = w - 2 * PAD;
        cv.panel(bx, y + 6, bw, INPUT_H - 14, 14, PANEL, if self.pending.is_some() { WARN } else { BORDER });
        let tx = cv.text(bx + 14, y + 18, "»", ACCENT, Size::S20, true) + 10;
        let cw = Size::S20.width();
        let max = ((bw - (tx - bx) - 20) / cw).max(1) as usize;
        let start = self.cursor.saturating_sub(max.saturating_sub(1));
        if self.input.is_empty() {
            let hint = if crate::ai::ready() { "Ask anything. Claude can see and tune this machine." } else { "Type a command or say what you want ('help' lists everything)" };
            cv.text(tx + 8, y + 17, hint, FAINT, Size::S20, false);
        } else {
            let vis: String = self.input[start..].iter().take(max).collect();
            cv.text(tx, y + 17, &vis, TEXT, Size::S20, false);
        }
        if self.caret_on {
            let cx = tx + (self.cursor - start) as i32 * cw;
            cv.fill(cx, y + 17, 2, 22, ACCENT);
        }
    }

    fn draw_side(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let m = machine();
        let s = telemetry::last();
        let cv = &mut self.canvas;
        cv.set_clip(x, y, w, h);
        let mut cy = y;
        let section = |cv: &mut Canvas, cy: &mut i32, title: &str| {
            cv.text(x + 4, *cy, title, DIM, Size::S16, true);
            *cy += 24;
        };

        section(cv, &mut cy, "SELF-MODEL");
        // machine card
        cv.round_rect(x, cy, w, 92, 10, PANEL);
        cv.text(x + 14, cy + 10, &trunc(&m.product(), (w - 28) / Size::S16.width()), TEXT, Size::S16, true);
        cv.text(x + 14, cy + 32, &trunc(&m.cpu.brand, (w - 28) / Size::S16.width()), DIM, Size::S16, false);
        let feats = format!("{} cores · {} MHz TSC · {}", m.cores(), m.tsc_hz / 1_000_000, if m.cpu.has.avx2 { "AVX2" } else if m.cpu.has.avx { "AVX" } else { "SSE" });
        cv.text(x + 14, cy + 52, &trunc(&feats, (w - 28) / Size::S16.width()), DIM, Size::S16, false);
        let dev = format!("{} PCI devices · {}x{}", m.pci.len(), m.fb.width, m.fb.height);
        cv.text(x + 14, cy + 70, &dev, DIM, Size::S16, false);
        cy += 104;

        // live graph
        section(cv, &mut cy, "LIVE");
        let gh = 96;
        cv.round_rect(x, cy, w, gh + 44, 10, PANEL);
        let hist = telemetry::history(60);
        let gx = x + 12;
        let gy = cy + 10;
        let gw = w - 24;
        for k in 0..=4 {
            cv.fill(gx, gy + k * gh / 4, gw, 1, BORDER);
        }
        if hist.len() >= 2 {
            let n = hist.len() as i32;
            let px = |i: i32| gx + i * gw / 59.max(n - 1).max(1);
            let off = 60 - n;
            let mut prev: Option<(i32, i32)> = None;
            for (i, sm) in hist.iter().enumerate() {
                let xx = px(i as i32 + off.max(0));
                let yy = gy + gh - (sm.load_pct as i32 * gh / 100);
                // area fill
                cv.fill(xx, yy, 2, gy + gh - yy, crate::gfx::mix(PANEL, ACCENT, 60));
                if let Some((px0, py0)) = prev {
                    cv.line(px0, py0, xx, yy, ACCENT);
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
            info.push_str(&format!(" · {}.{}W", wt / 10, wt % 10));
        }
        info.push_str(&format!(" · frame {}us", s.frame_us));
        cv.text(x + 14, cy + gh + 18, &trunc(&info, (w - 28) / Size::S16.width()), TEXT, Size::S16, false);
        cy += gh + 56;

        // memory bar
        section(cv, &mut cy, "MEMORY");
        cv.round_rect(x, cy, w, 50, 10, PANEL);
        let total = m.mem.total_usable.max(1);
        let used = s.mem_used.min(total);
        let bw = w - 28;
        cv.round_rect(x + 14, cy + 12, bw, 8, 4, BORDER);
        cv.round_rect(x + 14, cy + 12, ((bw as u64 * used / total) as i32).max(8), 8, 4, GOOD);
        cv.text(x + 14, cy + 26, &format!("{} MB used of {} MB", used >> 20, total >> 20), DIM, Size::S16, false);
        cy += 62;

        // tunables
        section(cv, &mut cy, "TUNABLES");
        let rows: Vec<(String, String, bool)> = tune::TUNABLES
            .iter()
            .filter_map(|t| {
                let v = (t.get)()?;
                let changed = tune::JOURNAL.lock().iter().any(|c| c.key == t.key);
                Some((t.key.to_string(), tune::fmt_value(t, v), changed))
            })
            .collect();
        let th = rows.len() as i32 * 20 + 16;
        cv.round_rect(x, cy, w, th, 10, PANEL);
        for (k, (key, val, changed)) in rows.iter().enumerate() {
            let ry = cy + 8 + k as i32 * 20;
            cv.text(x + 14, ry, key, DIM, Size::S16, false);
            let vw = Canvas::text_width(val, Size::S16);
            cv.text(x + w - 14 - vw, ry, val, if *changed { GOOD } else { TEXT }, Size::S16, *changed);
        }
        cy += th + 12;

        // journal
        let j = tune::JOURNAL.lock();
        if !j.is_empty() && cy + 60 < y + h {
            drop(j);
            section(cv, &mut cy, "RECENT DECISIONS");
            let j = tune::JOURNAL.lock();
            let room = ((y + h - cy - 16) / 20).max(0) as usize;
            let items: Vec<String> = j.iter().rev().filter(|c| c.reason != "restore after experiment" && c.reason != "experiment").take(room.min(6)).map(|c| format!("{} {} -> {} ({})", c.by, c.key, c.to, c.reason)).collect();
            drop(j);
            let jh = items.len() as i32 * 20 + 16;
            cv.round_rect(x, cy, w, jh, 10, PANEL);
            for (k, it) in items.iter().enumerate() {
                cv.text(x + 14, cy + 8 + k as i32 * 20, &trunc(it, (w - 28) / Size::S16.width()), DIM, Size::S16, false);
            }
        }
        cv.reset_clip();
    }
}

fn trunc(s: &str, n: i32) -> String {
    let n = n.max(4) as usize;
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n - 1).collect();
        t.push('~');
        t
    }
}
