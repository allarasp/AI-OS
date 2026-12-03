//! Files: browse the FAT32 volumes, open text files in Notes.

use crate::fs::{self, Entry};
use crate::gfx::{mix, Canvas, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::ui::desk::{request, DeskReq};
use crate::ui::shell::Outcome;
use crate::ui::theme::*;
use crate::ui::Surface;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const ROW: i32 = 22;
const HEAD: i32 = 76;

pub struct Files {
    vol: usize,
    path: String,
    entries: Vec<Entry>,
    sel: usize,
    top: usize,
    msg: String,
    rows: usize,
    vol_chips: Vec<(i32, i32, usize)>,
    last_click: (u64, usize),
    loaded: bool,
}

impl Files {
    pub fn new() -> Self {
        Files { vol: 0, path: String::from("/"), entries: Vec::new(), sel: 0, top: 0, msg: String::new(), rows: 10, vol_chips: Vec::new(), last_click: (0, usize::MAX), loaded: false }
    }

    pub fn refresh(&mut self) {
        match fs::list(self.vol, &self.path) {
            Ok(v) => {
                self.entries = v;
                self.msg = format!("{} items", self.entries.len());
            }
            Err(e) => {
                self.entries.clear();
                self.msg = e;
            }
        }
        self.sel = self.sel.min(self.entries.len().saturating_sub(1));
        self.loaded = true;
    }

    fn child(&self, name: &str) -> String {
        if self.path.ends_with('/') {
            format!("{}{}", self.path, name)
        } else {
            format!("{}/{}", self.path, name)
        }
    }

    fn up(&mut self) {
        let p = self.path.trim_end_matches('/');
        self.path = match p.rfind('/') {
            Some(0) | None => String::from("/"),
            Some(i) => String::from(&p[..i]),
        };
        self.sel = 0;
        self.top = 0;
        self.refresh();
    }

    fn open_sel(&mut self) {
        let Some(e) = self.entries.get(self.sel).cloned() else { return };
        let p = self.child(&e.name);
        if e.dir {
            self.path = p;
            self.sel = 0;
            self.top = 0;
            self.refresh();
            return;
        }
        if e.size > 2 << 20 {
            self.msg = format!("{} is too large to open as text", e.name);
            return;
        }
        match fs::read(self.vol, &p) {
            Ok(d) if e.name.to_ascii_lowercase().ends_with(".csv") => {
                request(DeskReq::OpenSheet { vol: self.vol, path: p, data: d });
            }
            Ok(d) if e.name.to_ascii_lowercase().ends_with(".bmp") => {
                request(DeskReq::OpenImage { vol: self.vol, path: p, data: d });
            }
            Ok(d) => {
                let binary = d.iter().take(4096).filter(|&&b| b == 0).count() > 0;
                if binary {
                    self.msg = format!("{} is not a text file ({} bytes)", e.name, d.len());
                } else {
                    request(DeskReq::OpenEditor { vol: self.vol, path: Some(p), text: String::from_utf8_lossy(&d).into_owned() });
                }
            }
            Err(er) => self.msg = er,
        }
    }
}

impl Surface for Files {
    fn title(&self) -> String {
        format!("Files · {}:{}", self.vol, self.path)
    }

    fn render(&mut self, cv: &mut Canvas) {
        if !self.loaded {
            self.refresh();
        }
        let (w, h) = (cv.w, cv.h);
        cv.reset_clip();
        cv.clear(BG);
        // volumes
        self.vol_chips.clear();
        let mut x = 10;
        for (i, label, mb) in fs::volumes() {
            let t = if mb >= 1024 { format!("{} · {} GB", label, (mb + 512) / 1024) } else { format!("{} · {} MB", label, mb) };
            let tw = Canvas::text_width(&t, Size::S16) + 20;
            cv.round_rect(x, 8, tw, 26, 13, if i == self.vol { mix(PANEL_HI, ACCENT, 60) } else { PANEL });
            cv.text(x + 10, 13, &t, if i == self.vol { TEXT } else { DIM }, Size::S16, false);
            self.vol_chips.push((x, tw, i));
            x += tw + 8;
        }
        if self.vol_chips.is_empty() {
            cv.text(12, 13, "no FAT32 volumes found", WARN, Size::S16, false);
        }
        // path + column header
        cv.round_rect(10, 40, w - 20, 26, 8, PANEL);
        cv.text(20, 45, &self.path, TEXT, Size::S16, true);
        let size_x = w - 230;
        let date_x = w - 150;
        cv.text(20, HEAD - 2, "Name", FAINT, Size::S16, false);
        cv.text(size_x, HEAD - 2, "Size", FAINT, Size::S16, false);
        cv.text(date_x, HEAD - 2, "Modified", FAINT, Size::S16, false);
        let list_y = HEAD + 20;
        let status_h = 26;
        self.rows = ((h - list_y - status_h - 4) / ROW).max(1) as usize;
        if self.sel < self.top {
            self.top = self.sel;
        }
        if self.sel >= self.top + self.rows {
            self.top = self.sel + 1 - self.rows;
        }
        let name_cols = ((size_x - 50) / Size::S16.width()).max(8) as usize;
        for r in 0..self.rows {
            let i = self.top + r;
            let Some(e) = self.entries.get(i) else { break };
            let y = list_y + r as i32 * ROW;
            if i == self.sel {
                cv.round_rect(8, y - 2, w - 16, ROW, 6, mix(PANEL, ACCENT, 50));
            }
            // icon
            if e.dir {
                cv.round_rect(18, y + 4, 16, 11, 2, WARN);
                cv.fill(18, y + 2, 7, 3, WARN);
            } else {
                cv.round_rect(20, y + 2, 12, 15, 2, DIM);
                cv.fill(22, y + 6, 8, 1, BG);
                cv.fill(22, y + 9, 8, 1, BG);
            }
            let name: String = e.name.chars().take(name_cols).collect();
            cv.text(42, y + 1, &name, if e.dir { TEXT } else { TEXT }, Size::S16, e.dir);
            if !e.dir {
                let s = if e.size >= 1 << 20 { format!("{:.1} MB", e.size as f32 / 1048576.0) } else if e.size >= 1024 { format!("{} KB", e.size / 1024) } else { format!("{} B", e.size) };
                cv.text(size_x, y + 1, &s, DIM, Size::S16, false);
            }
            cv.text(date_x, y + 1, &fs::fmt_time(e.mtime), DIM, Size::S16, false);
        }
        let sy = h - status_h;
        cv.fill(0, sy, w, status_h, PANEL);
        cv.text(10, sy + 5, &self.msg, DIM, Size::S16, false);
        let hint = "Enter open · Backspace up · N new note";
        let hw = Canvas::text_width(hint, Size::S16);
        if hw + Canvas::text_width(&self.msg, Size::S16) + 40 < w {
            cv.text(w - hw - 10, sy + 5, hint, FAINT, Size::S16, false);
        }
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        match ev.key {
            Key::Up => self.sel = self.sel.saturating_sub(1),
            Key::Down => self.sel = (self.sel + 1).min(self.entries.len().saturating_sub(1)),
            Key::PageUp => self.sel = self.sel.saturating_sub(self.rows),
            Key::PageDown => self.sel = (self.sel + self.rows).min(self.entries.len().saturating_sub(1)),
            Key::Home => self.sel = 0,
            Key::End => self.sel = self.entries.len().saturating_sub(1),
            Key::Enter => self.open_sel(),
            Key::Backspace => self.up(),
            Key::F(5) => self.refresh(),
            Key::Char('n') | Key::Char('N') => {
                let dir = if self.path.ends_with('/') { self.path.clone() } else { format!("{}/", self.path) };
                request(DeskReq::NewNote { vol: self.vol, dir });
            }
            _ => {}
        }
        None
    }

    fn click(&mut self, x: i32, y: i32, _b: u8) -> Option<Outcome> {
        if y < 36 {
            if let Some(&(_, _, v)) = self.vol_chips.iter().find(|(cx, cw, _)| x >= *cx && x < cx + cw) {
                self.vol = v;
                self.path = String::from("/");
                self.sel = 0;
                self.top = 0;
                self.refresh();
            }
            return None;
        }
        let list_y = HEAD + 20;
        if y >= list_y {
            let i = self.top + ((y - list_y) / ROW) as usize;
            if i < self.entries.len() {
                let now = crate::time::uptime_ms();
                if self.last_click.1 == i && now - self.last_click.0 < 450 {
                    self.sel = i;
                    self.open_sel();
                    self.last_click = (0, usize::MAX);
                } else {
                    self.sel = i;
                    self.last_click = (now, i);
                }
            }
        } else if (40..66).contains(&y) {
            self.up();
        }
        None
    }

    fn files_changed(&mut self) {
        self.refresh();
    }

    fn wheel(&mut self, lines: i32) {
        let n = self.entries.len();
        let t = (self.top as i32 - lines).clamp(0, n.saturating_sub(self.rows) as i32);
        self.top = t as usize;
        self.sel = self.sel.clamp(self.top, (self.top + self.rows).saturating_sub(1).min(n.saturating_sub(1)));
    }
}
