//! Sheets: a spreadsheet. Cells hold numbers, text or formulas
//! (`=A1*2`, `=SUM(B1:B10)`, `=IF(A1>3, "big", "small")`). Saves and opens
//! CSV (formulas are kept as written). Ctrl+K asks Claude about the sheet.

use crate::gfx::{mix, Canvas, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::ui::shell::Outcome;
use crate::ui::theme::*;
use crate::ui::Surface;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const COLS: usize = 26;
const ROWS: usize = 500;
const CW: i32 = 104;
const RH: i32 = 22;
const HDR_W: i32 = 44;
const BAR_H: i32 = 34;

#[derive(Clone, Debug, PartialEq)]
enum V {
    Empty,
    Num(f64),
    Text(String),
    Err(&'static str),
}

impl V {
    fn num(&self) -> Result<f64, &'static str> {
        match self {
            V::Num(n) => Ok(*n),
            V::Empty => Ok(0.0),
            V::Text(_) => Err("#VALUE"),
            V::Err(e) => Err(e),
        }
    }
    fn show(&self) -> String {
        match self {
            V::Empty => String::new(),
            V::Num(n) => super::calc::fmt_num(*n),
            V::Text(t) => t.clone(),
            V::Err(e) => String::from(*e),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Prompt {
    SaveAs,
    AskAi,
}

pub struct Sheet {
    cells: BTreeMap<(usize, usize), String>, // (row, col) -> raw input
    sel: (usize, usize),
    top: usize,
    left: usize,
    edit: Option<Vec<char>>,
    vol: usize,
    path: Option<String>,
    modified: bool,
    status: String,
    prompt: Option<(Prompt, Vec<char>)>,
    vis: (usize, usize),
}

pub fn col_name(c: usize) -> String {
    String::from((b'A' + c as u8) as char)
}

fn parse_ref(s: &[u8], i: &mut usize) -> Option<(usize, usize)> {
    let st = *i;
    let c = s.get(*i)?.to_ascii_uppercase();
    if !c.is_ascii_uppercase() {
        return None;
    }
    *i += 1;
    let ds = *i;
    while *i < s.len() && s[*i].is_ascii_digit() {
        *i += 1;
    }
    if *i == ds {
        *i = st;
        return None;
    }
    let row: usize = core::str::from_utf8(&s[ds..*i]).ok()?.parse().ok()?;
    if row == 0 || row > ROWS {
        *i = st;
        return None;
    }
    Some((row - 1, (c - b'A') as usize))
}

struct Ev<'a> {
    sheet: &'a Sheet,
    depth: u32,
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl Ev<'_> {
    fn value(&mut self, r: usize, c: usize) -> V {
        let Some(raw) = self.sheet.cells.get(&(r, c)) else { return V::Empty };
        let raw = raw.trim();
        if raw.is_empty() {
            return V::Empty;
        }
        if let Some(f) = raw.strip_prefix('=') {
            if self.depth > 64 {
                return V::Err("#CYCLE");
            }
            self.depth += 1;
            let mut p = P { s: f.as_bytes(), i: 0 };
            let v = match self.cmp(&mut p) {
                Ok(v) => {
                    p.ws();
                    if p.i < p.s.len() {
                        V::Err("#SYNTAX")
                    } else {
                        v
                    }
                }
                Err(e) => V::Err(e),
            };
            self.depth -= 1;
            return v;
        }
        match raw.parse::<f64>() {
            Ok(n) => V::Num(n),
            Err(_) => V::Text(raw.to_string()),
        }
    }

    fn cmp(&mut self, p: &mut P) -> Result<V, &'static str> {
        let a = self.add(p)?;
        p.ws();
        let ops: [(&[u8], u8); 6] = [(b"<=", 1), (b">=", 2), (b"<>", 3), (b"<", 4), (b">", 5), (b"=", 6)];
        for (t, k) in ops {
            if p.s[p.i..].starts_with(t) {
                p.i += t.len();
                let b = self.add(p)?;
                let r = match (&a, &b) {
                    (V::Text(x), V::Text(y)) => match k {
                        3 => x != y,
                        6 => x == y,
                        _ => return Err("#VALUE"),
                    },
                    _ => {
                        let (x, y) = (a.num()?, b.num()?);
                        match k {
                            1 => x <= y,
                            2 => x >= y,
                            3 => x != y,
                            4 => x < y,
                            5 => x > y,
                            _ => x == y,
                        }
                    }
                };
                return Ok(V::Num(if r { 1.0 } else { 0.0 }));
            }
        }
        Ok(a)
    }

    fn add(&mut self, p: &mut P) -> Result<V, &'static str> {
        let mut v = self.mul(p)?;
        loop {
            match p.peek() {
                Some(b'+') => {
                    p.i += 1;
                    v = V::Num(v.num()? + self.mul(p)?.num()?);
                }
                Some(b'-') => {
                    p.i += 1;
                    v = V::Num(v.num()? - self.mul(p)?.num()?);
                }
                Some(b'&') => {
                    p.i += 1;
                    let b = self.mul(p)?;
                    v = V::Text(format!("{}{}", v.show(), b.show()));
                }
                _ => return Ok(v),
            }
        }
    }

    fn mul(&mut self, p: &mut P) -> Result<V, &'static str> {
        let mut v = self.unary(p)?;
        loop {
            match p.peek() {
                Some(b'*') => {
                    p.i += 1;
                    v = V::Num(v.num()? * self.unary(p)?.num()?);
                }
                Some(b'/') => {
                    p.i += 1;
                    let d = self.unary(p)?.num()?;
                    if d == 0.0 {
                        return Err("#DIV/0");
                    }
                    v = V::Num(v.num()? / d);
                }
                _ => return Ok(v),
            }
        }
    }

    fn unary(&mut self, p: &mut P) -> Result<V, &'static str> {
        if p.peek() == Some(b'-') {
            p.i += 1;
            return Ok(V::Num(-self.unary(p)?.num()?));
        }
        let v = self.atom(p)?;
        if p.peek() == Some(b'%') {
            p.i += 1;
            return Ok(V::Num(v.num()? / 100.0));
        }
        Ok(v)
    }

    /// Values of an argument: a range expands to its cells.
    fn args(&mut self, p: &mut P) -> Result<Vec<V>, &'static str> {
        let mut out = Vec::new();
        p.ws();
        if p.peek() == Some(b')') {
            p.i += 1;
            return Ok(out);
        }
        loop {
            p.ws();
            let save = p.i;
            let mut j = p.i;
            let mut ranged = false;
            if let Some(a) = parse_ref(p.s, &mut j) {
                if p.s.get(j) == Some(&b':') {
                    j += 1;
                    if let Some(b) = parse_ref(p.s, &mut j) {
                        for r in a.0.min(b.0)..=a.0.max(b.0) {
                            for c in a.1.min(b.1)..=a.1.max(b.1) {
                                out.push(self.value(r, c));
                            }
                        }
                        p.i = j;
                        ranged = true;
                    }
                }
            }
            if !ranged {
                p.i = save;
                out.push(self.cmp(p)?);
            }
            match p.peek() {
                Some(b',') | Some(b';') => p.i += 1,
                Some(b')') => {
                    p.i += 1;
                    return Ok(out);
                }
                _ => return Err("#SYNTAX"),
            }
        }
    }

    fn atom(&mut self, p: &mut P) -> Result<V, &'static str> {
        match p.peek() {
            Some(b'(') => {
                p.i += 1;
                let v = self.cmp(p)?;
                if p.peek() != Some(b')') {
                    return Err("#SYNTAX");
                }
                p.i += 1;
                Ok(v)
            }
            Some(b'"') => {
                p.i += 1;
                let st = p.i;
                while p.i < p.s.len() && p.s[p.i] != b'"' {
                    p.i += 1;
                }
                let t = String::from_utf8_lossy(&p.s[st..p.i]).into_owned();
                p.i += 1;
                Ok(V::Text(t))
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let st = p.i;
                while p.i < p.s.len() && (p.s[p.i].is_ascii_digit() || p.s[p.i] == b'.') {
                    p.i += 1;
                }
                core::str::from_utf8(&p.s[st..p.i]).ok().and_then(|t| t.parse().ok()).map(V::Num).ok_or("#NUM")
            }
            Some(c) if c.is_ascii_alphabetic() => {
                // function call or cell reference
                let st = p.i;
                while p.i < p.s.len() && p.s[p.i].is_ascii_alphabetic() {
                    p.i += 1;
                }
                let name = core::str::from_utf8(&p.s[st..p.i]).unwrap_or("").to_ascii_uppercase();
                if p.peek() == Some(b'(') {
                    p.i += 1;
                    let a = self.args(p)?;
                    return func(&name, a);
                }
                p.i = st;
                let (r, c) = parse_ref(p.s, &mut p.i).ok_or("#NAME")?;
                Ok(self.value(r, c))
            }
            _ => Err("#SYNTAX"),
        }
    }
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i] == b' ' {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }
}

fn func(name: &str, a: Vec<V>) -> Result<V, &'static str> {
    let nums = || -> Result<Vec<f64>, &'static str> {
        let mut v = Vec::new();
        for x in &a {
            match x {
                V::Num(n) => v.push(*n),
                V::Err(e) => return Err(e),
                _ => {}
            }
        }
        Ok(v)
    };
    Ok(match name {
        "SUM" => V::Num(nums()?.iter().sum()),
        "AVERAGE" | "AVG" => {
            let n = nums()?;
            if n.is_empty() {
                return Err("#DIV/0");
            }
            V::Num(n.iter().sum::<f64>() / n.len() as f64)
        }
        "MIN" => V::Num(nums()?.into_iter().fold(f64::INFINITY, f64::min)),
        "MAX" => V::Num(nums()?.into_iter().fold(f64::NEG_INFINITY, f64::max)),
        "COUNT" => V::Num(nums()?.len() as f64),
        "COUNTA" => V::Num(a.iter().filter(|v| **v != V::Empty).count() as f64),
        "ABS" => V::Num(a.first().ok_or("#ARGS")?.num()?.abs()),
        "ROUND" => {
            let x = a.first().ok_or("#ARGS")?.num()?;
            let d = a.get(1).map(|v| v.num()).transpose()?.unwrap_or(0.0).clamp(0.0, 10.0) as i32;
            let mut m = 1.0;
            for _ in 0..d {
                m *= 10.0;
            }
            let y = x * m;
            let r = if y >= 0.0 { (y + 0.5) as i64 } else { (y - 0.5) as i64 };
            V::Num(r as f64 / m)
        }
        "IF" => {
            let c = a.first().ok_or("#ARGS")?.num()?;
            if c != 0.0 {
                a.get(1).cloned().unwrap_or(V::Num(1.0))
            } else {
                a.get(2).cloned().unwrap_or(V::Num(0.0))
            }
        }
        _ => return Err("#NAME"),
    })
}

impl Sheet {
    pub fn new() -> Self {
        Sheet {
            cells: BTreeMap::new(),
            sel: (0, 0),
            top: 0,
            left: 0,
            edit: None,
            vol: 0,
            path: None,
            modified: false,
            status: String::from("type to edit · Enter commit · = formula · Ctrl+S save · Ctrl+K ask Claude"),
            prompt: None,
            vis: (10, 6),
        }
    }

    pub fn open_csv(vol: usize, path: String, data: &[u8]) -> Self {
        let mut s = Sheet::new();
        let text = String::from_utf8_lossy(data);
        for (r, line) in text.lines().enumerate().take(ROWS) {
            for (c, field) in csv_split(line).into_iter().enumerate().take(COLS) {
                if !field.is_empty() {
                    s.cells.insert((r, c), field);
                }
            }
        }
        s.vol = vol;
        s.status = format!("opened {}", path);
        s.path = Some(path);
        s
    }

    fn value(&self, r: usize, c: usize) -> V {
        Ev { sheet: self, depth: 0 }.value(r, c)
    }

    fn to_csv(&self, computed: bool) -> String {
        let (mut mr, mut mc) = (0, 0);
        for &(r, c) in self.cells.keys() {
            mr = mr.max(r + 1);
            mc = mc.max(c + 1);
        }
        let mut out = String::new();
        for r in 0..mr {
            for c in 0..mc {
                if c > 0 {
                    out.push(',');
                }
                let v = if computed { self.value(r, c).show() } else { self.cells.get(&(r, c)).cloned().unwrap_or_default() };
                if v.contains(',') || v.contains('"') {
                    out.push('"');
                    out.push_str(&v.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(&v);
                }
            }
            out.push('\n');
        }
        out
    }

    fn save(&mut self, path: &str) {
        let data = self.to_csv(false);
        match crate::fs::write(self.vol, path, data.as_bytes()) {
            Ok(()) => {
                self.path = Some(path.to_string());
                self.modified = false;
                self.status = format!("saved {} ({} bytes)", path, data.len());
                crate::ui::desk::request(crate::ui::desk::DeskReq::FilesChanged);
            }
            Err(e) => self.status = format!("not saved: {}", e),
        }
    }

    fn commit(&mut self) {
        if let Some(e) = self.edit.take() {
            let t: String = e.iter().collect();
            if t.trim().is_empty() {
                self.cells.remove(&self.sel);
            } else {
                self.cells.insert(self.sel, t);
            }
            self.modified = true;
        }
    }

    fn follow(&mut self) {
        let (rows, cols) = self.vis;
        if self.sel.0 < self.top {
            self.top = self.sel.0;
        }
        if self.sel.0 >= self.top + rows {
            self.top = self.sel.0 + 1 - rows;
        }
        if self.sel.1 < self.left {
            self.left = self.sel.1;
        }
        if self.sel.1 >= self.left + cols {
            self.left = self.sel.1 + 1 - cols;
        }
    }
}

fn csv_split(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut q = false;
    let mut it = line.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '"' if q && it.peek() == Some(&'"') => {
                cur.push('"');
                it.next();
            }
            '"' => q = !q,
            ',' if !q => out.push(core::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

impl Surface for Sheet {
    fn title(&self) -> String {
        let name = self.path.as_deref().map(|p| p.rsplit('/').next().unwrap_or(p)).unwrap_or("untitled");
        format!("{}{} · Sheets", name, if self.modified { " •" } else { "" })
    }

    fn render(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        cv.reset_clip();
        cv.clear(BG);
        let status_h = 26;
        let rows = ((h - BAR_H - RH - status_h) / RH).max(1) as usize;
        let cols = ((w - HDR_W) / CW).max(1) as usize + 1;
        self.vis = (rows, cols.saturating_sub(1).max(1));
        self.follow();
        // formula bar
        cv.fill(0, 0, w, BAR_H, PANEL);
        let addr = format!("{}{}", col_name(self.sel.1), self.sel.0 + 1);
        cv.round_rect(6, 6, 56, 22, 6, PANEL_HI);
        cv.text(14, 9, &addr, ACCENT, Size::S16, true);
        let raw: String = match &self.edit {
            Some(e) => e.iter().collect(),
            None => self.cells.get(&self.sel).cloned().unwrap_or_default(),
        };
        cv.round_rect(68, 6, w - 74, 22, 6, if self.edit.is_some() { mix(PANEL_HI, ACCENT, 50) } else { PANEL_HI });
        let fx = cv.text(76, 9, "fx ", FAINT, Size::S16, false);
        let ex = cv.text(fx, 9, &raw, TEXT, Size::S16, false);
        if self.edit.is_some() {
            cv.fill(ex, 9, 2, 16, ACCENT);
        }
        // headers
        let gy = BAR_H;
        cv.fill(0, gy, w, RH, PANEL_HI);
        for k in 0..cols {
            let c = self.left + k;
            if c >= COLS {
                break;
            }
            let x = HDR_W + k as i32 * CW;
            let on = c == self.sel.1;
            if on {
                cv.fill(x, gy, CW, RH, mix(PANEL_HI, ACCENT, 60));
            }
            cv.text(x + CW / 2 - 4, gy + 3, &col_name(c), if on { TEXT } else { DIM }, Size::S16, on);
        }
        for k in 0..rows {
            let r = self.top + k;
            let y = gy + RH + k as i32 * RH;
            let on = r == self.sel.0;
            cv.fill(0, y, HDR_W, RH, if on { mix(PANEL_HI, ACCENT, 60) } else { PANEL_HI });
            let t = format!("{}", r + 1);
            cv.text(HDR_W - 8 - Canvas::text_width(&t, Size::S16), y + 3, &t, if on { TEXT } else { DIM }, Size::S16, on);
            for kc in 0..cols {
                let c = self.left + kc;
                if c >= COLS {
                    break;
                }
                let x = HDR_W + kc as i32 * CW;
                cv.fill(x + CW - 1, y, 1, RH, BORDER);
                let v = self.value(r, c);
                let txt = v.show();
                if !txt.is_empty() {
                    let maxc = ((CW - 10) / Size::S16.width()) as usize;
                    let t: String = txt.chars().take(maxc).collect();
                    let (tx, col) = match v {
                        V::Num(_) => (x + CW - 6 - Canvas::text_width(&t, Size::S16), TEXT),
                        V::Err(_) => (x + 5, BAD),
                        _ => (x + 5, TEXT),
                    };
                    let col = if self.cells.get(&(r, c)).map(|s| s.starts_with('=')).unwrap_or(false) && col == TEXT { CYAN } else { col };
                    cv.text(tx, y + 3, &t, col, Size::S16, false);
                }
            }
            cv.fill(HDR_W, y + RH - 1, w - HDR_W, 1, BORDER);
        }
        // selection
        if self.sel.0 >= self.top && self.sel.1 >= self.left {
            let x = HDR_W + (self.sel.1 - self.left) as i32 * CW;
            let y = gy + RH + (self.sel.0 - self.top) as i32 * RH;
            for (dx, dy, ww, hh) in [(0, 0, CW, 2), (0, RH - 2, CW, 2), (0, 0, 2, RH), (CW - 2, 0, 2, RH)] {
                cv.fill(x + dx - 1, y + dy - 1, ww + 1, hh, ACCENT);
            }
        }
        // status / prompt
        let sy = h - status_h;
        cv.fill(0, sy, w, status_h, PANEL);
        if let Some((k, buf)) = &self.prompt {
            let label = if *k == Prompt::SaveAs { "Save as: " } else { "Ask Claude about this sheet: " };
            let x = cv.text(10, sy + 5, label, AI, Size::S16, true);
            let t: String = buf.iter().collect();
            let x2 = cv.text(x, sy + 5, &t, TEXT, Size::S16, false);
            cv.fill(x2, sy + 5, 2, 16, ACCENT);
        } else {
            cv.text(10, sy + 5, &self.status, DIM, Size::S16, false);
        }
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
                    if kind == Prompt::SaveAs {
                        let mut p = if v.starts_with('/') { v } else { format!("/{}", v) };
                        if !p.to_ascii_lowercase().ends_with(".csv") {
                            p.push_str(".csv");
                        }
                        self.save(&p);
                    } else {
                        let name = self.path.clone().unwrap_or_else(|| "untitled sheet".into());
                        return Some(Outcome::Ai(format!(
                            "{}\n\nThe spreadsheet ({}), as written (formulas start with =):\n---\n{}---\nComputed values:\n---\n{}---",
                            v,
                            name,
                            self.to_csv(false),
                            self.to_csv(true)
                        )));
                    }
                }
                _ => {}
            }
            return None;
        }
        if ev.ctrl {
            match ev.key {
                Key::Char('s') | Key::Char('S') => {
                    self.commit();
                    match self.path.clone() {
                        Some(p) => self.save(&p),
                        None => self.prompt = Some((Prompt::SaveAs, "/sheet.csv".chars().collect())),
                    }
                }
                Key::Char('k') | Key::Char('K') => {
                    self.commit();
                    self.prompt = Some((Prompt::AskAi, Vec::new()));
                }
                _ => {}
            }
            return None;
        }
        if let Some(e) = self.edit.as_mut() {
            match ev.key {
                Key::Char(c) => e.push(c),
                Key::Backspace => {
                    e.pop();
                }
                Key::Esc => self.edit = None,
                Key::Enter | Key::Down => {
                    self.commit();
                    self.sel.0 = (self.sel.0 + 1).min(ROWS - 1);
                }
                Key::Tab | Key::Right => {
                    self.commit();
                    self.sel.1 = (self.sel.1 + 1).min(COLS - 1);
                }
                Key::Up => {
                    self.commit();
                    self.sel.0 = self.sel.0.saturating_sub(1);
                }
                Key::Left => {
                    self.commit();
                    self.sel.1 = self.sel.1.saturating_sub(1);
                }
                _ => {}
            }
            return None;
        }
        match ev.key {
            Key::Char(c) => self.edit = Some(alloc::vec![c]),
            Key::F(2) | Key::Enter => self.edit = Some(self.cells.get(&self.sel).map(|s| s.chars().collect()).unwrap_or_default()),
            Key::Delete | Key::Backspace => {
                if self.cells.remove(&self.sel).is_some() {
                    self.modified = true;
                }
            }
            Key::Up => self.sel.0 = self.sel.0.saturating_sub(1),
            Key::Down => self.sel.0 = (self.sel.0 + 1).min(ROWS - 1),
            Key::Left => self.sel.1 = self.sel.1.saturating_sub(1),
            Key::Right | Key::Tab => self.sel.1 = (self.sel.1 + 1).min(COLS - 1),
            Key::PageUp => self.sel.0 = self.sel.0.saturating_sub(self.vis.0),
            Key::PageDown => self.sel.0 = (self.sel.0 + self.vis.0).min(ROWS - 1),
            Key::Home => self.sel.1 = 0,
            _ => {}
        }
        None
    }

    fn click(&mut self, x: i32, y: i32, _b: u8) -> Option<Outcome> {
        if y < BAR_H + RH || x < HDR_W {
            return None;
        }
        self.commit();
        let r = self.top + ((y - BAR_H - RH) / RH) as usize;
        let c = self.left + ((x - HDR_W) / CW) as usize;
        if r < ROWS && c < COLS {
            self.sel = (r, c);
        }
        None
    }

    fn wheel(&mut self, lines: i32) {
        let t = (self.top as i32 - lines).clamp(0, (ROWS - self.vis.0) as i32);
        self.top = t as usize;
        if self.sel.0 < self.top {
            self.sel.0 = self.top;
        } else if self.sel.0 >= self.top + self.vis.0 {
            self.sel.0 = self.top + self.vis.0 - 1;
        }
    }
}
