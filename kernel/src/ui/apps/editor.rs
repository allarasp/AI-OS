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
        Editor { vol, path, lines, row: 0, col: 0, top: 0, left: 0, modified: false, status, prompt: None, geom: (0, 0, 10), dir: String::from("/") }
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
        None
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
