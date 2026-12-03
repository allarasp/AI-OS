//! Notes: a plain-text editor. Ctrl+S saves (asks for a path the first
//! time), Ctrl+K asks Claude about the document, Ctrl+O opens Files.

use crate::gfx::{mix, Canvas, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::ui::shell::Outcome;
use crate::ui::theme::*;
use crate::ui::Surface;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq)]
enum Prompt {
    SaveAs,
    AskAi,
}

pub struct Editor {
    vol: usize,
    path: Option<String>,
    lines: Vec<Vec<char>>,
    row: usize,
    col: usize,
    top: usize,
    left: usize,
    modified: bool,
    status: String,
    prompt: Option<(Prompt, Vec<char>)>,
    geom: (i32, i32, i32), // text x, text y, rows visible
    /// folder suggested by "Save as"
    pub dir: String,
    /// selection anchor (the other end is the cursor)
    anchor: Option<(usize, usize)>,
}

const LH: i32 = 20;

impl Editor {
    pub fn new(vol: usize, path: Option<String>, text: &str) -> Self {
        let mut lines: Vec<Vec<char>> = text.replace("\r\n", "\n").split('\n').map(|l| l.chars().collect()).collect();
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        let status = match &path {
            Some(p) => format!("opened {}", p),
            None => String::from("new note · Ctrl+S save · Ctrl+K ask Claude"),
        };
        Editor { vol, path, lines, row: 0, col: 0, top: 0, left: 0, modified: false, status, prompt: None, geom: (0, 0, 10), dir: String::from("/"), anchor: None }
    }

    fn text(&self) -> String {
        let mut s = String::new();
        for (i, l) in self.lines.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.extend(l.iter());
        }
        s
    }

    fn selection(&self) -> Option<((usize, usize), (usize, usize))> {
        let a = self.anchor?;
        let b = (self.row, self.col);
        if a == b {
            return None;
        }
        Some(if a < b { (a, b) } else { (b, a) })
    }

    fn selected_text(&self) -> Option<String> {
        let ((r1, c1), (r2, c2)) = self.selection()?;
        let mut s = String::new();
        for r in r1..=r2 {
            let l = &self.lines[r];
            let a = if r == r1 { c1.min(l.len()) } else { 0 };
            let b = if r == r2 { c2.min(l.len()) } else { l.len() };
            s.extend(l[a..b].iter());
            if r != r2 {
                s.push('\n');
            }
        }
        Some(s)
    }

    /// Remove the selection; returns true if there was one.
    fn delete_selection(&mut self) -> bool {
        let Some(((r1, c1), (r2, c2))) = self.selection() else {
            self.anchor = None;
            return false;
        };
        let tail: Vec<char> = self.lines[r2][c2.min(self.lines[r2].len())..].to_vec();
        self.lines[r1].truncate(c1);
        self.lines[r1].extend(tail);
        self.lines.drain(r1 + 1..=r2);
        self.row = r1;
        self.col = c1;
        self.anchor = None;
        self.modified = true;
        true
    }

    fn insert_text(&mut self, t: &str) {
        self.delete_selection();
        for c in t.chars() {
            match c {
                '\r' => {}
                '\n' => {
                    let rest = self.lines[self.row].split_off(self.col);
                    self.lines.insert(self.row + 1, rest);
                    self.row += 1;
                    self.col = 0;
                }
                c => {
                    self.lines[self.row].insert(self.col, c);
                    self.col += 1;
                }
            }
        }
        self.modified = true;
    }

    fn edit_action(&mut self, id: u32) -> Option<Outcome> {
        match id {
            1 | 2 => {
                if let Some(t) = self.selected_text() {
                    crate::ui::clip::set_text(t);
                    if id == 1 {
                        self.delete_selection();
                    }
                }
            }
            3 => {
                if let Some(t) = crate::ui::clip::text() {
                    self.insert_text(&t);
                }
            }
            4 => {
                self.anchor = Some((0, 0));
                self.row = self.lines.len() - 1;
                self.col = self.lines[self.row].len();
            }
            5 => self.prompt = Some((Prompt::AskAi, Vec::new())),
            6 => match self.path.clone() {
                Some(p) => self.save(&p),
                None => self.prompt = Some((Prompt::SaveAs, format!("{}untitled.txt", self.dir).chars().collect())),
            },
            _ => {}
        }
        self.clamp();
        None
    }

    fn save(&mut self, path: &str) {
        let data = self.text();
        match crate::fs::write(self.vol, path, data.as_bytes()) {
            Ok(()) => {
                self.path = Some(String::from(path));
                self.modified = false;
                self.status = format!("saved {} ({} bytes)", path, data.len());
                crate::ui::desk::request(crate::ui::desk::DeskReq::FilesChanged);
            }
            Err(e) => self.status = format!("not saved: {}", e),
        }
    }

    fn clamp(&mut self) {
        self.row = self.row.min(self.lines.len() - 1);
        self.col = self.col.min(self.lines[self.row].len());
        let rows = self.geom.2.max(1) as usize;
        if self.row < self.top {
            self.top = self.row;
        }
        if self.row >= self.top + rows {
            self.top = self.row + 1 - rows;
        }
    }

    fn prompt_key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        let (kind, buf) = self.prompt.as_mut()?;
        let kind = *kind;
        match ev.key {
            Key::Esc => self.prompt = None,
            Key::Backspace => {
                buf.pop();
            }
            Key::Char(c) => buf.push(c),
            Key::Enter => {
                let v: String = buf.iter().collect();
                self.prompt = None;
                match kind {
                    Prompt::SaveAs => {
                        let p = if v.starts_with('/') { v } else { format!("/{}", v) };
                        self.save(&p);
                    }
                    Prompt::AskAi => {
                        let name = self.path.clone().unwrap_or_else(|| "untitled note".into());
                        return Some(Outcome::Ai(format!("{}\n\nThe document ({}):\n---\n{}\n---", v, name, self.text())));
                    }
                }
            }
            _ => {}
        }
        None
    }
}

impl Surface for Editor {
    fn title(&self) -> String {
        let name = self.path.as_deref().map(|p| p.rsplit('/').next().unwrap_or(p)).unwrap_or("untitled");
        format!("{}{} · Notes", name, if self.modified { " •" } else { "" })
    }

    fn render(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        cv.reset_clip();
        cv.clear(BG);
        let cw = Size::S16.width();
        let gutter = 6 * cw;
        let status_h = 28;
        let rows = ((h - status_h - 8) / LH).max(1);
        self.geom = (gutter + 10, 6, rows);
        self.clamp();
        let cols = ((w - gutter - 20) / cw).max(8) as usize;
        if self.col < self.left {
            self.left = self.col;
        }
        if self.col >= self.left + cols {
            self.left = self.col + 1 - cols;
        }
        cv.fill(0, 0, gutter, h - status_h, mix(BG, PANEL, 160));
        for r in 0..rows as usize {
            let i = self.top + r;
            if i >= self.lines.len() {
                break;
            }
            let y = 6 + r as i32 * LH;
            if i == self.row {
                cv.fill(gutter, y - 1, w - gutter, LH, mix(BG, PANEL_HI, 200));
            }
            if let Some(((r1, c1), (r2, c2))) = self.selection() {
                if i >= r1 && i <= r2 {
                    let len = self.lines[i].len();
                    let a = if i == r1 { c1 } else { 0 };
                    let b = if i == r2 { c2 } else { len + 1 };
                    let (a, b) = (a.max(self.left) - self.left, b.max(self.left) - self.left);
                    if b > a {
                        cv.fill(gutter + 10 + a as i32 * cw, y - 1, (b - a) as i32 * cw, LH, mix(BG, ACCENT, 90));
                    }
                }
            }
            let num = format!("{:>4}", i + 1);
            cv.text(4, y + 1, &num, if i == self.row { DIM } else { FAINT }, Size::S16, false);
            let vis: String = self.lines[i].iter().skip(self.left).take(cols).collect();
            cv.text(gutter + 10, y + 1, &vis, TEXT, Size::S16, false);
        }
        // caret
        let cy = 6 + (self.row - self.top) as i32 * LH;
        let cx = gutter + 10 + (self.col - self.left) as i32 * cw;
        cv.fill(cx, cy, 2, LH - 2, ACCENT);
        // status bar or prompt
        let sy = h - status_h;
        cv.fill(0, sy, w, status_h, PANEL);
        cv.fill(0, sy, w, 1, BORDER);
        if let Some((kind, buf)) = &self.prompt {
            let label = match kind {
                Prompt::SaveAs => "Save as: ",
                Prompt::AskAi => "Ask Claude about this document: ",
            };
            let x = cv.text(10, sy + 6, label, AI, Size::S16, true);
            let t: String = buf.iter().collect();
            let x2 = cv.text(x, sy + 6, &t, TEXT, Size::S16, false);
            cv.fill(x2, sy + 6, 2, 16, ACCENT);
        } else {
            cv.text(10, sy + 6, &self.status, DIM, Size::S16, false);
            let pos = format!("Ln {}, Col {}", self.row + 1, self.col + 1);
            let pw = Canvas::text_width(&pos, Size::S16);
            cv.text(w - pw - 10, sy + 6, &pos, DIM, Size::S16, false);
        }
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        if self.prompt.is_some() {
            return self.prompt_key(ev);
        }
        if ev.ctrl {
            match ev.key {
                Key::Char('s') | Key::Char('S') => match self.path.clone() {
                    Some(p) => self.save(&p),
                    None => self.prompt = Some((Prompt::SaveAs, format!("{}untitled.txt", self.dir).chars().collect())),
                },
                Key::Char('k') | Key::Char('K') => self.prompt = Some((Prompt::AskAi, Vec::new())),
                Key::Char('a') | Key::Char('A') => return self.edit_action(4),
                Key::Char('c') | Key::Char('C') => return self.edit_action(2),
                Key::Char('x') | Key::Char('X') => return self.edit_action(1),
                Key::Char('v') | Key::Char('V') => return self.edit_action(3),
                Key::Char('o') | Key::Char('O') => crate::ui::desk::request(crate::ui::desk::DeskReq::OpenFiles),
                Key::Home => {
                    self.row = 0;
                    self.col = 0;
                }
                Key::End => {
                    self.row = self.lines.len() - 1;
                    self.col = self.lines[self.row].len();
                }
                _ => {}
            }
            self.clamp();
            return None;
        }
        let rows = self.geom.2.max(1) as usize;
        let moving = matches!(ev.key, Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown);
        if moving {
            if ev.shift {
                if self.anchor.is_none() {
                    self.anchor = Some((self.row, self.col));
                }
            } else {
                self.anchor = None;
            }
        } else if matches!(ev.key, Key::Backspace | Key::Delete) && self.selection().is_some() {
            self.delete_selection();
            self.clamp();
            return None;
        } else if matches!(ev.key, Key::Char(_) | Key::Enter | Key::Tab) {
            self.delete_selection();
        }
        match ev.key {
            Key::Char(c) => {
                self.lines[self.row].insert(self.col, c);
                self.col += 1;
                self.modified = true;
            }
            Key::Tab => {
                for _ in 0..4 {
                    self.lines[self.row].insert(self.col, ' ');
                }
                self.col += 4;
                self.modified = true;
            }
            Key::Enter => {
                let rest = self.lines[self.row].split_off(self.col);
                // keep the indentation
                let indent: Vec<char> = self.lines[self.row].iter().take_while(|c| **c == ' ').copied().collect();
                let n = indent.len();
                let mut l = indent;
                l.extend(rest);
                self.lines.insert(self.row + 1, l);
                self.row += 1;
                self.col = n;
                self.modified = true;
            }
            Key::Backspace => {
                if self.col > 0 {
                    self.col -= 1;
                    self.lines[self.row].remove(self.col);
                    self.modified = true;
                } else if self.row > 0 {
                    let l = self.lines.remove(self.row);
                    self.row -= 1;
                    self.col = self.lines[self.row].len();
                    self.lines[self.row].extend(l);
                    self.modified = true;
                }
            }
            Key::Delete => {
                if self.col < self.lines[self.row].len() {
                    self.lines[self.row].remove(self.col);
                    self.modified = true;
                } else if self.row + 1 < self.lines.len() {
                    let l = self.lines.remove(self.row + 1);
                    self.lines[self.row].extend(l);
                    self.modified = true;
                }
            }
            Key::Left => {
                if self.col > 0 {
                    self.col -= 1;
                } else if self.row > 0 {
                    self.row -= 1;
                    self.col = self.lines[self.row].len();
                }
            }
            Key::Right => {
                if self.col < self.lines[self.row].len() {
                    self.col += 1;
                } else if self.row + 1 < self.lines.len() {
                    self.row += 1;
                    self.col = 0;
                }
            }
            Key::Up => self.row = self.row.saturating_sub(1),
            Key::Down => self.row = (self.row + 1).min(self.lines.len() - 1),
            Key::Home => self.col = 0,
            Key::End => self.col = self.lines[self.row].len(),
            Key::PageUp => self.row = self.row.saturating_sub(rows),
            Key::PageDown => self.row = (self.row + rows).min(self.lines.len() - 1),
            _ => {}
        }
        self.clamp();
        None
    }

    fn click(&mut self, x: i32, y: i32, _b: u8) -> Option<Outcome> {
        let (tx, ty, rows) = self.geom;
        let r = ((y - ty) / LH).clamp(0, rows - 1) as usize + self.top;
        self.row = r.min(self.lines.len() - 1);
        self.col = (((x - tx).max(0) + Size::S16.width() / 2) / Size::S16.width()) as usize + self.left;
        self.clamp();
        if _b == 1 {
            self.anchor = Some((self.row, self.col));
        }
        None
    }

    fn drag(&mut self, x: i32, y: i32) {
        let anchor = self.anchor;
        let (tx, ty, rows) = self.geom;
        let r = ((y - ty) / LH).clamp(0, rows - 1) as usize + self.top;
        self.row = r.min(self.lines.len() - 1);
        self.col = (((x - tx).max(0) + Size::S16.width() / 2) / Size::S16.width()) as usize + self.left;
        self.clamp();
        self.anchor = anchor;
    }

    fn context_menu(&mut self, _x: i32, _y: i32) -> Vec<(String, u32)> {
        let has_sel = self.selection().is_some();
        let mut v: Vec<(String, u32)> = Vec::new();
        if has_sel {
            v.push(("Cut".into(), 1));
            v.push(("Copy".into(), 2));
        }
        if crate::ui::clip::text().is_some() {
            v.push(("Paste".into(), 3));
        }
        v.push(("Select all".into(), 4));
        v.push((String::new(), 0));
        v.push(("Ask Claude about this...".into(), 5));
        v.push(("Save".into(), 6));
        v
    }

    fn menu_action(&mut self, id: u32) -> Option<Outcome> {
        self.edit_action(id)
    }

    fn wheel(&mut self, lines: i32) {
        let n = self.lines.len();
        let t = self.top as i32 - lines;
        self.top = t.clamp(0, n.saturating_sub(1) as i32) as usize;
        let rows = self.geom.2.max(1) as usize;
        if self.row < self.top {
            self.row = self.top;
        } else if self.row >= self.top + rows {
            self.row = self.top + rows - 1;
        }
        self.row = self.row.min(n - 1);
        let _ = vec![0u8; 0];
    }
}
