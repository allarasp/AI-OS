//! Calculator: type or click an expression; it is evaluated as you go.
//! Precedence, parentheses, unary minus, %, ^. "Ask AI" hands anything the
//! calculator can't do (units, words, functions) to Claude.

use crate::gfx::{Canvas, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::ui::shell::Outcome;
use crate::ui::theme::*;
use crate::ui::Surface;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const KEYS: [[&str; 4]; 6] = [
    ["C", "(", ")", "DEL"],
    ["7", "8", "9", "/"],
    ["4", "5", "6", "*"],
    ["1", "2", "3", "-"],
    ["0", ".", "%", "+"],
    ["^", "AI", "ans", "="],
];

pub struct Calc {
    expr: String,
    result: Option<Result<f64, &'static str>>,
    history: Vec<String>,
    ans: f64,
    pressed: Option<(usize, usize)>,
    grid: (i32, i32, i32, i32), // x, y, cell w, cell h
}

impl Calc {
    pub fn new() -> Self {
        Calc { expr: String::new(), result: None, history: Vec::new(), ans: 0.0, pressed: None, grid: (0, 0, 1, 1) }
    }

    fn input(&mut self, k: &str) -> Option<Outcome> {
        match k {
            "C" => {
                self.expr.clear();
                self.result = None;
            }
            "DEL" => {
                self.expr.pop();
            }
            "=" => {
                if let Some(Ok(v)) = self.result {
                    self.history.push(format!("{} = {}", self.expr, fmt(v)));
                    if self.history.len() > 6 {
                        self.history.remove(0);
                    }
                    self.ans = v;
                    self.expr = fmt(v);
                }
            }
            "ans" => self.expr.push_str("ans"),
            "AI" => {
                if !self.expr.is_empty() {
                    return Some(Outcome::Ai(format!("Calculate, briefly, showing the result first: {}", self.expr)));
                }
            }
            k => self.expr.push_str(k),
        }
        self.result = if self.expr.trim().is_empty() { None } else { Some(eval(&self.expr, self.ans)) };
        None
    }
}

pub fn fmt_num(v: f64) -> String {
    fmt(v)
}

fn fmt(v: f64) -> String {
    if v.is_nan() {
        return "undefined".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "∞".into() } else { "-∞".into() };
    }
    if v == (v as i64) as f64 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{:.10}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    String::from(s)
}

/// Recursive-descent evaluation over f64.
pub fn eval(src: &str, ans: f64) -> Result<f64, &'static str> {
    struct P<'a> {
        s: &'a [u8],
        i: usize,
        ans: f64,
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
        fn expr(&mut self) -> Result<f64, &'static str> {
            let mut v = self.term()?;
            while let Some(c) = self.peek() {
                match c {
                    b'+' => {
                        self.i += 1;
                        v += self.term()?
                    }
                    b'-' => {
                        self.i += 1;
                        v -= self.term()?
                    }
                    _ => break,
                }
            }
            Ok(v)
        }
        fn term(&mut self) -> Result<f64, &'static str> {
            let mut v = self.power()?;
            while let Some(c) = self.peek() {
                match c {
                    b'*' | b'x' => {
                        self.i += 1;
                        v *= self.power()?
                    }
                    b'/' => {
                        self.i += 1;
                        let d = self.power()?;
                        if d == 0.0 {
                            return Err("division by zero");
                        }
                        v /= d
                    }
                    b'%' => {
                        // a % b is modulo; a trailing % means percent
                        self.i += 1;
                        match self.peek() {
                            Some(c) if c.is_ascii_digit() || c == b'(' || c == b'.' => {
                                let d = self.power()?;
                                if d == 0.0 {
                                    return Err("division by zero");
                                }
                                v %= d
                            }
                            _ => v /= 100.0,
                        }
                    }
                    _ => break,
                }
            }
            Ok(v)
        }
        fn power(&mut self) -> Result<f64, &'static str> {
            let b = self.unary()?;
            if self.peek() == Some(b'^') {
                self.i += 1;
                let e = self.power()?; // right-associative
                if e != (e as i64) as f64 || e.abs() > 1024.0 {
                    return Err("only whole exponents up to 1024");
                }
                let mut r = 1.0;
                for _ in 0..(e.abs() as i64) {
                    r *= b;
                }
                return Ok(if e < 0.0 { 1.0 / r } else { r });
            }
            Ok(b)
        }
        fn unary(&mut self) -> Result<f64, &'static str> {
            match self.peek() {
                Some(b'-') => {
                    self.i += 1;
                    Ok(-self.unary()?)
                }
                Some(b'+') => {
                    self.i += 1;
                    self.unary()
                }
                _ => self.atom(),
            }
        }
        fn atom(&mut self) -> Result<f64, &'static str> {
            match self.peek() {
                Some(b'(') => {
                    self.i += 1;
                    let v = self.expr()?;
                    if self.peek() != Some(b')') {
                        return Err("missing )");
                    }
                    self.i += 1;
                    Ok(v)
                }
                Some(b'a') if self.s[self.i..].starts_with(b"ans") => {
                    self.i += 3;
                    Ok(self.ans)
                }
                Some(c) if c.is_ascii_digit() || c == b'.' => {
                    let st = self.i;
                    while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.') {
                        self.i += 1;
                    }
                    let t = core::str::from_utf8(&self.s[st..self.i]).map_err(|_| "bad number")?;
                    t.parse::<f64>().map_err(|_| "bad number")
                }
                Some(_) => Err("not a number"),
                None => Err("incomplete"),
            }
        }
    }
    let mut p = P { s: src.as_bytes(), i: 0, ans };
    let v = p.expr()?;
    if p.peek().is_some() {
        return Err("unexpected input");
    }
    Ok(v)
}

impl Surface for Calc {
    fn title(&self) -> String {
        "Calculator".into()
    }

    fn render(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        cv.reset_clip();
        cv.clear(BG);
        // display
        let dh = 96;
        cv.round_rect(10, 10, w - 20, dh, 12, PANEL);
        for (i, hline) in self.history.iter().rev().take(1).enumerate() {
            let t: String = hline.chars().rev().take(((w - 40) / Size::S16.width()) as usize).collect::<Vec<_>>().into_iter().rev().collect();
            let tw = Canvas::text_width(&t, Size::S16);
            cv.text(w - 22 - tw, 16 + i as i32 * 18, &t, FAINT, Size::S16, false);
        }
        let shown: String = {
            let max = ((w - 40) / Size::S20.width()) as usize;
            let c: Vec<char> = self.expr.chars().collect();
            c[c.len().saturating_sub(max)..].iter().collect()
        };
        let ew = Canvas::text_width(&shown, Size::S20);
        cv.text(w - 22 - ew, 36, &shown, DIM, Size::S20, false);
        let (rtxt, rcol) = match &self.result {
            None => (String::from("0"), TEXT),
            Some(Ok(v)) => (fmt(*v), TEXT),
            Some(Err(e)) => (String::from(*e), FAINT),
        };
        let big = if rtxt.chars().count() as i32 * Size::S32.width() < w - 40 { Size::S32 } else { Size::S20 };
        let rw = Canvas::text_width(&rtxt, big);
        cv.text(w - 22 - rw, 62, &rtxt, rcol, big, true);
        // keys
        let gx = 10;
        let gy = dh + 22;
        let cw = (w - 20 - 3 * 8) / 4;
        let ch = ((h - gy - 10) - 5 * 8) / 6;
        self.grid = (gx, gy, cw, ch);
        for (r, row) in KEYS.iter().enumerate() {
            for (c, k) in row.iter().enumerate() {
                let x = gx + c as i32 * (cw + 8);
                let y = gy + r as i32 * (ch + 8);
                let op = matches!(*k, "/" | "*" | "-" | "+" | "^" | "%");
                let (bg, fg) = match *k {
                    "=" => (ACCENT, BG),
                    "AI" => (crate::gfx::mix(PANEL_HI, AI, 70), TEXT),
                    "C" | "DEL" => (PANEL_HI, WARN),
                    _ if op => (PANEL_HI, ACCENT),
                    _ => (PANEL, TEXT),
                };
                let bg = if self.pressed == Some((r, c)) { crate::gfx::mix(bg, TEXT, 60) } else { bg };
                cv.round_rect(x, y, cw, ch, 10, bg);
                let tw = Canvas::text_width(k, Size::S20);
                cv.text(x + (cw - tw) / 2, y + (ch - 22) / 2, k, fg, Size::S20, true);
            }
        }
        self.pressed = None;
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        match ev.key {
            Key::Char(c) if "0123456789.+-*/()%^".contains(c) => self.input(&format!("{}", c)),
            Key::Char('x') => self.input("*"),
            Key::Char('=') | Key::Enter => self.input("="),
            Key::Backspace => self.input("DEL"),
            Key::Esc | Key::Delete => self.input("C"),
            Key::Char('a') => self.input("ans"),
            Key::Char('?') => self.input("AI"),
            _ => None,
        }
    }

    fn click(&mut self, x: i32, y: i32, _b: u8) -> Option<Outcome> {
        let (gx, gy, cw, ch) = self.grid;
        if x < gx || y < gy {
            return None;
        }
        let (c, r) = (((x - gx) / (cw + 8)) as usize, ((y - gy) / (ch + 8)) as usize);
        if r < 6 && c < 4 && (x - gx) % (cw + 8) < cw && (y - gy) % (ch + 8) < ch {
            self.pressed = Some((r, c));
            return self.input(KEYS[r][c]);
        }
        None
    }
}
