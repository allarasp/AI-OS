//! The AI-OS user interface.
//!
//! `desk` is the compositor (wallpaper, top bar, windows, dock, cursor);
//! every window shows a `Surface`. The first surface is the `Console`: a
//! conversational stream of cards (you, the system, the AI) with an intent
//! bar where you type a command or just say what you want.

pub mod apps;
pub mod clip;
pub mod desk;
pub mod shell;
pub mod theme;

pub use desk::App;

use crate::sys::{telemetry, tune};
use crate::gfx::{Canvas, Color, Size};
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

/// A window's content.
pub trait Surface {
    fn title(&self) -> String;
    /// Draw the whole client area.
    fn render(&mut self, cv: &mut Canvas);
    fn key(&mut self, _ev: KeyEvent) -> Option<shell::Outcome> {
        None
    }
    /// Mouse button pressed at client coordinates.
    fn click(&mut self, _x: i32, _y: i32, _button: u8) -> Option<shell::Outcome> {
        None
    }
    fn wheel(&mut self, _lines: i32) {}
    /// True while the surface wants a new frame continuously (a game);
    /// asked of the window in front only.
    fn animating(&self) -> bool {
        false
    }
    /// Told before each render whether its window is the one in front.
    fn set_focus(&mut self, _front: bool) {}
    /// True while the surface holds the mouse (a game's mouse look): the
    /// pointer is hidden and stays put, and every move goes to
    /// `pointer_motion` as relative counts. Asked of the window in front.
    fn grabs_pointer(&self) -> bool {
        false
    }
    fn pointer_motion(&mut self, _dx: i32, _dy: i32, _wheel: i32, _buttons: u8) {}
    /// Pointer moved while a button pressed inside the client is held.
    fn drag(&mut self, _x: i32, _y: i32) {}
    /// The button was released (client coordinates, may be outside).
    fn release(&mut self, _x: i32, _y: i32) -> Option<shell::Outcome> {
        None
    }
    /// Items for a right-click menu at client coordinates: (label, id);
    /// an empty label is a separator.
    fn context_menu(&mut self, _x: i32, _y: i32) -> Vec<(String, u32)> {
        Vec::new()
    }
    fn menu_action(&mut self, _id: u32) -> Option<shell::Outcome> {
        None
    }
    /// Files on disk changed (refresh listings).
    fn files_changed(&mut self) {}
    /// Files being dragged out of this surface (the desktop shows them
    /// under the pointer and can drop them on another window).
    fn drag_payload(&self) -> Option<FileDrag> {
        None
    }
    /// Files from elsewhere were dropped at client coordinates; true if
    /// the surface took them.
    fn drop_files(&mut self, _d: &FileDrag, _x: i32, _y: i32) -> bool {
        false
    }
}

/// Files dragged between windows and the desktop (always a move).
#[derive(Clone)]
pub struct FileDrag {
    pub vol: usize,
    pub paths: Vec<String>,
}

pub struct Console {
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
    pub live: Option<Entry>,
}

impl Console {
    pub fn new() -> Self {
        let mut a = Console {
            entries: Vec::new(),
            input: Vec::new(),
            cursor: 0,
            history: Vec::new(),
            hist_pos: 0,
            scroll: 0,
            dirty: true,
            pending: None,
            caret_on: true,
            canvas: Canvas::new(0, 0),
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
        self.entries.push(Entry::new(Kind::Ai, "Tere! I am Juku, the AI of this machine.", lines));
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

    /// Insert text at the input cursor (newlines become spaces).
    pub fn paste(&mut self, t: &str) {
        for c in t.chars() {
            let c = if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c };
            self.input.insert(self.cursor, c);
            self.cursor += 1;
        }
        self.dirty = true;
    }

    /// Text of the most recent AI or system answer.
    pub fn last_answer(&self) -> Option<String> {
        self.entries.iter().rev().find(|e| e.kind != Kind::User).map(|e| {
            let mut t = e.title.clone();
            for l in &e.lines {
                t.push('\n');
                t.push_str(l);
            }
            t
        })
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.scroll = 0;
        self.dirty = true;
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
            Key::Char('v') | Key::Char('V') if ev.ctrl => {
                if let Some(t) = clip::text() {
                    self.paste(&t);
                }
            }
            Key::Char('c') | Key::Char('C') if ev.ctrl => {
                if let Some(t) = self.last_answer() {
                    clip::set_text(t);
                }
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
        // never echo or remember secrets: a Wi-Fi password or key is shown
        // as dots and kept out of the history
        let secret = shell::secret_prefix(line);
        if secret.is_none() && self.history.last().map(|h| h.as_str()) != Some(line) {
            self.history.push(line.to_string());
        }
        self.hist_pos = self.history.len();
        let shown = match secret {
            Some(keep) => format!("{} ••••••••", &line[..keep]),
            None => line.to_string(),
        };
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

    /// Draw into the window's canvas (borrowed for the duration).
    pub fn render_into(&mut self, cv: &mut Canvas) {
        core::mem::swap(&mut self.canvas, cv);
        let w = self.canvas.w;
        let h = self.canvas.h;
        self.canvas.reset_clip();
        self.canvas.clear(BG);
        self.draw_stream(0, 0, w, h - INPUT_H);
        self.draw_input(0, h - INPUT_H, w);
        core::mem::swap(&mut self.canvas, cv);
        self.dirty = false;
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
            let hint = "Ask Juku anything, or type a command ('help' lists everything)";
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

}

impl Surface for Console {
    fn title(&self) -> String {
        String::from("Juku")
    }
    fn render(&mut self, cv: &mut Canvas) {
        self.render_into(cv);
    }
    fn key(&mut self, ev: KeyEvent) -> Option<shell::Outcome> {
        Console::key(self, ev)
    }
    fn wheel(&mut self, lines: i32) {
        self.scroll = (self.scroll + lines).max(0);
        self.dirty = true;
    }
}

pub fn trunc(s: &str, n: i32) -> String {
    let n = n.max(4) as usize;
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n - 1).collect();
        t.push('~');
        t
    }
}
