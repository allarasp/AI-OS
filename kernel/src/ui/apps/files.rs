//! Files: browse the FAT32 volumes, open text files in Notes.

use crate::fs::{self, Entry};
use crate::gfx::{mix, Canvas, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::ui::desk::{request, DeskReq};
use crate::ui::shell::Outcome;
use crate::ui::theme::*;
use crate::ui::{FileDrag, Surface};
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
    prompt: Option<(Prompt, Vec<char>)>,
    /// selected rows (sorted); `sel` is the cursor and always one of them
    picked: Vec<usize>,
    /// button pressed on a row: (x, y, row, was already picked)
    press: Option<(i32, i32, usize, bool)>,
    /// dragging the picked rows; pointer position in the client
    dragging: Option<(i32, i32)>,
    size: (i32, i32),
}

#[derive(Clone, Copy, PartialEq)]
enum Prompt {
    Rename,
    NewFolder,
    Delete,
}

const M_OPEN: u32 = 1;
const M_CUT: u32 = 2;
const M_COPY: u32 = 3;
const M_PASTE: u32 = 4;
const M_RENAME: u32 = 5;
const M_DELETE: u32 = 6;
const M_NEWDIR: u32 = 7;
const M_NEWNOTE: u32 = 8;
const M_REFRESH: u32 = 9;
const M_NEWWIN: u32 = 10;

/// Move (`cut`) or copy files and folders into `dst_dir` (possibly on
/// another volume; folders only within a volume). Returns how many were
/// done and the first error.
pub fn transfer(src_vol: usize, paths: &[String], dst_vol: usize, dst_dir: &str, cut: bool) -> (usize, Option<String>) {
    let child = |name: &str| if dst_dir.ends_with('/') { format!("{}{}", dst_dir, name) } else { format!("{}/{}", dst_dir, name) };
    let mut done = 0;
    for src in paths {
        let base = src.rsplit('/').next().unwrap_or(src);
        let mut dst = child(base);
        if dst == *src && src_vol == dst_vol && !cut {
            // copy into the same folder: "name (copy).ext"
            let (stem, ext) = match base.rfind('.') {
                Some(i) if i > 0 => (&base[..i], &base[i..]),
                _ => (base, ""),
            };
            dst = child(&format!("{} (copy){}", stem, ext));
        }
        if dst == *src && src_vol == dst_vol {
            continue;
        }
        let r = if src_vol == dst_vol {
            if cut {
                fs::rename(src_vol, src, &dst)
            } else {
                fs::copy(src_vol, src, &dst)
            }
        } else {
            // across volumes: files only
            fs::read(src_vol, src).and_then(|d| fs::write(dst_vol, &dst, &d)).and_then(|_| if cut { fs::delete(src_vol, src) } else { Ok(()) })
        };
        match r {
            Ok(()) => done += 1,
            Err(e) => return (done, Some(e)),
        }
    }
    (done, None)
}

/// Open a file the way a double click does (Notes, Sheets or Paint).
pub fn open_file(vol: usize, p: String, name: &str, size: u64) -> Result<(), String> {
    if size > 2 << 20 {
        return Err(format!("{} is too large to open as text", name));
    }
    let d = fs::read(vol, &p)?;
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".csv") {
        request(DeskReq::OpenSheet { vol, path: p, data: d });
    } else if lower.ends_with(".bmp") {
        request(DeskReq::OpenImage { vol, path: p, data: d });
    } else if d.iter().take(4096).any(|&b| b == 0) {
        return Err(format!("{} is not a text file ({} bytes)", name, d.len()));
    } else {
        request(DeskReq::OpenEditor { vol, path: Some(p), text: String::from_utf8_lossy(&d).into_owned() });
    }
    Ok(())
}

impl Files {
    pub fn new() -> Self {
        Self::at(0, "/")
    }

    pub fn at(vol: usize, path: &str) -> Self {
        Files { vol, path: String::from(path), entries: Vec::new(), sel: 0, top: 0, msg: String::new(), rows: 10, vol_chips: Vec::new(), last_click: (0, usize::MAX), loaded: false, prompt: None, picked: Vec::new(), press: None, dragging: None, size: (0, 0) }
    }

    fn row_at(&self, y: i32) -> Option<usize> {
        let list_y = HEAD + 20;
        if y < list_y || y >= self.size.1 - 26 {
            return None;
        }
        let i = self.top + ((y - list_y) / ROW) as usize;
        (i < self.entries.len()).then_some(i)
    }

    fn picked_paths(&self) -> Vec<String> {
        let mut v: Vec<String> = self.picked.iter().filter_map(|&i| self.entries.get(i)).map(|e| self.child(&e.name)).collect();
        if v.is_empty() {
            v.extend(self.sel_path());
        }
        v
    }

    fn pick_one(&mut self, i: usize) {
        self.sel = i;
        self.picked.clear();
        self.picked.push(i);
    }

    /// Move `d` into `dir` on this window's volume; reports in the status line.
    fn take(&mut self, d: &FileDrag, dir: &str) {
        let (n, err) = transfer(d.vol, &d.paths, self.vol, dir, true);
        self.refresh();
        self.msg = match err {
            Some(e) => e,
            None => format!("moved {} item(s) to {}", n, dir),
        };
        if n > 0 {
            request(DeskReq::FilesChanged);
        }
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
        self.picked.retain(|&i| i < self.entries.len());
        self.loaded = true;
    }

    fn child(&self, name: &str) -> String {
        if self.path.ends_with('/') {
            format!("{}{}", self.path, name)
        } else {
            format!("{}/{}", self.path, name)
        }
    }

    fn sel_path(&self) -> Option<String> {
        self.entries.get(self.sel).map(|e| self.child(&e.name))
    }

    fn act(&mut self, id: u32) {
        match id {
            M_OPEN => self.open_sel(),
            M_CUT | M_COPY => {
                let paths = self.picked_paths();
                if !paths.is_empty() {
                    self.msg = if paths.len() == 1 { format!("{} {}", if id == M_CUT { "cut" } else { "copied" }, paths[0]) } else { format!("{} {} items", if id == M_CUT { "cut" } else { "copied" }, paths.len()) };
                    crate::ui::clip::set(crate::ui::clip::Clip::Files { vol: self.vol, paths, cut: id == M_CUT });
                }
            }
            M_PASTE => self.paste(),
            M_RENAME => {
                if let Some(e) = self.entries.get(self.sel) {
                    self.prompt = Some((Prompt::Rename, e.name.chars().collect()));
                }
            }
            M_DELETE => {
                if self.entries.get(self.sel).is_some() {
                    self.prompt = Some((Prompt::Delete, Vec::new()));
                }
            }
            M_NEWDIR => self.prompt = Some((Prompt::NewFolder, "New folder".chars().collect())),
            M_NEWNOTE => {
                let dir = if self.path.ends_with('/') { self.path.clone() } else { format!("{}/", self.path) };
                request(DeskReq::NewNote { vol: self.vol, dir });
            }
            M_NEWWIN => request(DeskReq::OpenFilesAt { vol: self.vol, path: self.path.clone() }),
            _ => self.refresh(),
        }
    }

    fn paste(&mut self) {
        let crate::ui::clip::Clip::Files { vol, paths, cut } = crate::ui::clip::get() else {
            self.msg = String::from("nothing to paste");
            return;
        };
        let (done, err) = transfer(vol, &paths, self.vol, &self.path.clone(), cut);
        if cut && done > 0 {
            crate::ui::clip::set(crate::ui::clip::Clip::Empty);
        }
        self.refresh();
        if let Some(e) = err {
            self.msg = e;
        } else if done > 0 {
            self.msg = format!("{} {} item(s)", if cut { "moved" } else { "pasted" }, done);
        }
        if done > 0 {
            request(DeskReq::FilesChanged);
        }
    }

    fn finish_prompt(&mut self, kind: Prompt, v: String) {
        let v = String::from(v.trim());
        let r = match kind {
            Prompt::Rename => match self.sel_path() {
                Some(p) if !v.is_empty() => fs::rename(self.vol, &p, &self.child(&v)),
                _ => return,
            },
            Prompt::NewFolder => {
                if v.is_empty() {
                    return;
                }
                fs::mkdir(self.vol, &self.child(&v))
            }
            Prompt::Delete => match (self.sel_path(), v.as_str()) {
                (Some(p), "y" | "Y" | "yes") => fs::delete(self.vol, &p),
                _ => {
                    self.msg = String::from("not deleted");
                    return;
                }
            },
        };
        self.refresh();
        match r {
            Ok(()) => {
                self.msg = String::from("done");
                request(DeskReq::FilesChanged);
            }
            Err(e) => self.msg = e,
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
        self.picked.clear();
        self.refresh();
    }

    fn open_sel(&mut self) {
        let Some(e) = self.entries.get(self.sel).cloned() else { return };
        let p = self.child(&e.name);
        if e.dir {
            self.path = p;
            self.sel = 0;
            self.top = 0;
            self.picked.clear();
            self.refresh();
            return;
        }
        if let Err(er) = open_file(self.vol, p, &e.name, e.size as u64) {
            self.msg = er;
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
        self.size = (w, h);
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
            let target = self.dragging.and_then(|(_, dy)| self.row_at(dy)) == Some(i) && e.dir && !self.picked.contains(&i);
            if target {
                cv.round_rect(8, y - 2, w - 16, ROW, 6, mix(PANEL, GOOD, 90));
            } else if i == self.sel || self.picked.contains(&i) {
                cv.round_rect(8, y - 2, w - 16, ROW, 6, mix(PANEL, ACCENT, if i == self.sel { 50 } else { 35 }));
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
        if let Some((kind, buf)) = &self.prompt {
            let name = self.entries.get(self.sel).map(|e| e.name.as_str()).unwrap_or("");
            let label = match kind {
                Prompt::Rename => String::from("Rename to: "),
                Prompt::NewFolder => String::from("New folder name: "),
                Prompt::Delete => format!("Delete '{}'{}? type y and Enter: ", name, if self.entries.get(self.sel).map(|e| e.dir).unwrap_or(false) { " and everything in it" } else { "" }),
            };
            let x = cv.text(10, sy + 5, &label, if *kind == Prompt::Delete { WARN } else { AI }, Size::S16, true);
            let t: String = buf.iter().collect();
            let x2 = cv.text(x, sy + 5, &t, TEXT, Size::S16, false);
            cv.fill(x2, sy + 5, 2, 16, ACCENT);
            return;
        }
        cv.text(10, sy + 5, &self.msg, DIM, Size::S16, false);
        let hint = "Enter open · Backspace up · drag to move · right-click for more";
        let hw = Canvas::text_width(hint, Size::S16);
        if hw + Canvas::text_width(&self.msg, Size::S16) + 40 < w {
            cv.text(w - hw - 10, sy + 5, hint, FAINT, Size::S16, false);
        }
    }

    fn context_menu(&mut self, x: i32, y: i32) -> Vec<(String, u32)> {
        let list_y = HEAD + 20;
        let on_item = if y >= list_y {
            let i = self.top + ((y - list_y) / ROW) as usize;
            if i < self.entries.len() {
                if !self.picked.contains(&i) {
                    self.pick_one(i);
                }
                self.sel = i;
                true
            } else {
                false
            }
        } else {
            false
        };
        let can_paste = matches!(crate::ui::clip::get(), crate::ui::clip::Clip::Files { .. });
        let mut v: Vec<(String, u32)> = Vec::new();
        if on_item {
            v.push(("Open".into(), M_OPEN));
            v.push((String::new(), 0));
            v.push(("Cut".into(), M_CUT));
            v.push(("Copy".into(), M_COPY));
        }
        if can_paste {
            v.push(("Paste".into(), M_PASTE));
        }
        if on_item {
            v.push(("Rename".into(), M_RENAME));
            v.push(("Delete".into(), M_DELETE));
        }
        v.push((String::new(), 0));
        v.push(("New folder".into(), M_NEWDIR));
        v.push(("New note".into(), M_NEWNOTE));
        v.push(("Refresh".into(), M_REFRESH));
        v.push(("New window".into(), M_NEWWIN));
        v
    }

    fn menu_action(&mut self, id: u32) -> Option<Outcome> {
        self.act(id);
        None
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        if let Some((kind, buf)) = self.prompt.as_mut() {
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
                    self.finish_prompt(kind, v);
                }
                _ => {}
            }
            return None;
        }
        if ev.ctrl {
            match ev.key {
                Key::Char('c') | Key::Char('C') => self.act(M_COPY),
                Key::Char('x') | Key::Char('X') => self.act(M_CUT),
                Key::Char('v') | Key::Char('V') => self.act(M_PASTE),
                Key::Char('n') | Key::Char('N') => self.act(M_NEWWIN),
                Key::Char('a') | Key::Char('A') => self.picked = (0..self.entries.len()).collect(),
                _ => {}
            }
            return None;
        }
        let before = self.sel;
        let r = self.nav_key(ev);
        if self.sel != before {
            let s = self.sel;
            self.pick_one(s);
        }
        r
    }

    fn click(&mut self, x: i32, y: i32, _b: u8) -> Option<Outcome> {
        self.click_at(x, y)
    }

    fn drag(&mut self, x: i32, y: i32) {
        if let Some((px, py, _, _)) = self.press {
            if self.dragging.is_some() || (x - px).abs() + (y - py).abs() > 6 {
                self.dragging = Some((x, y));
            }
        }
    }

    fn release(&mut self, x: i32, y: i32) -> Option<Outcome> {
        let press = self.press.take();
        if self.dragging.take().is_some() {
            // dropped on a folder in this same window: move into it
            if let Some(i) = self.row_at(y).filter(|_| x >= 0 && x < self.size.0) {
                let e = self.entries[i].clone();
                if e.dir && !self.picked.contains(&i) {
                    let d = FileDrag { vol: self.vol, paths: self.picked_paths() };
                    let dir = self.child(&e.name);
                    self.take(&d, &dir);
                }
            }
        } else if let Some((_, _, i, true)) = press {
            // a plain click on one of several picked rows picks just it
            let (ctrl, shift) = crate::hw::keyboard::mods();
            if !ctrl && !shift {
                self.pick_one(i);
            }
        }
        None
    }

    fn drag_payload(&self) -> Option<FileDrag> {
        self.dragging?;
        let paths = self.picked_paths();
        (!paths.is_empty()).then_some(FileDrag { vol: self.vol, paths })
    }

    fn drop_files(&mut self, d: &FileDrag, x: i32, y: i32) -> bool {
        // onto a folder row: into it; anywhere else: into this folder
        let dir = match self.row_at(y).filter(|_| x >= 0) {
            Some(i) if self.entries[i].dir => self.child(&self.entries[i].name.clone()),
            _ => self.path.clone(),
        };
        self.take(d, &dir);
        true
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

impl Files {
    fn nav_key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        match ev.key {
            Key::Delete => self.act(M_DELETE),
            Key::F(2) => self.act(M_RENAME),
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

    fn click_at(&mut self, x: i32, y: i32) -> Option<Outcome> {
        if y < 36 {
            if let Some(&(_, _, v)) = self.vol_chips.iter().find(|(cx, cw, _)| x >= *cx && x < cx + cw) {
                self.vol = v;
                self.path = String::from("/");
                self.sel = 0;
                self.top = 0;
                self.picked.clear();
                self.refresh();
            }
            return None;
        }
        if let Some(i) = self.row_at(y) {
            let (ctrl, shift) = crate::hw::keyboard::mods();
            let now = crate::time::uptime_ms();
            let was = self.picked.contains(&i);
            if ctrl {
                if was {
                    self.picked.retain(|&k| k != i);
                } else {
                    self.picked.push(i);
                    self.picked.sort_unstable();
                }
                self.sel = i;
            } else if shift {
                let (a, b) = (self.sel.min(i), self.sel.max(i));
                self.picked = (a..=b).collect();
                self.sel = i;
            } else if self.last_click.1 == i && now - self.last_click.0 < 450 {
                self.pick_one(i);
                self.open_sel();
                self.last_click = (0, usize::MAX);
                return None;
            } else {
                if !was {
                    self.pick_one(i);
                }
                self.sel = i;
                self.last_click = (now, i);
            }
            self.press = Some((x, y, i, was && self.picked.len() > 1));
        } else if (40..66).contains(&y) {
            self.up();
        } else if y >= HEAD + 20 {
            // empty space below the list
            self.picked.clear();
        }
        None
    }
}
