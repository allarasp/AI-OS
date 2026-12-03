//! Circuits: a wiring puzzle. Power flows from the core in the middle;
//! click tiles to rotate them (left click clockwise, right click back)
//! until every node is lit. Each puzzle is a random spanning tree, so it
//! always has a solution. Levels grow from 5x5 to 9x9.

use crate::gfx::{mix, rgb, Canvas, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::ui::shell::Outcome;
use crate::ui::theme::*;
use crate::ui::Surface;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

const N: u8 = 1;
const E: u8 = 2;
const S: u8 = 4;
const W: u8 = 8;

pub struct Circuits {
    n: usize,
    tiles: Vec<u8>,
    level: u32,
    moves: u32,
    started: u64,
    solved_at: Option<u64>,
    geom: (i32, i32, i32), // x0, y0, cell
    lit: Vec<bool>,
}

fn rot(m: u8) -> u8 {
    ((m << 1) | (m >> 3)) & 15
}

impl Circuits {
    pub fn new() -> Self {
        let mut c = Circuits { n: 5, tiles: Vec::new(), level: 1, moves: 0, started: 0, solved_at: None, geom: (0, 0, 40), lit: Vec::new() };
        c.generate();
        c
    }

    fn generate(&mut self) {
        let n = (4 + self.level as usize).min(9);
        self.n = n;
        let mut t = vec![0u8; n * n];
        let mut seen = vec![false; n * n];
        let start = (n / 2) * n + n / 2;
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(&cur) = stack.last() {
            let (r, c) = (cur / n, cur % n);
            let mut opts: Vec<(usize, u8, u8)> = Vec::new();
            if r > 0 && !seen[cur - n] {
                opts.push((cur - n, N, S));
            }
            if c + 1 < n && !seen[cur + 1] {
                opts.push((cur + 1, E, W));
            }
            if r + 1 < n && !seen[cur + n] {
                opts.push((cur + n, S, N));
            }
            if c > 0 && !seen[cur - 1] {
                opts.push((cur - 1, W, E));
            }
            if opts.is_empty() {
                stack.pop();
                continue;
            }
            let (nx, a, b) = opts[(crate::sys::rng::u64() % opts.len() as u64) as usize];
            t[cur] |= a;
            t[nx] |= b;
            seen[nx] = true;
            stack.push(nx);
        }
        // scramble
        for m in t.iter_mut() {
            for _ in 0..crate::sys::rng::u64() % 4 {
                *m = rot(*m);
            }
        }
        self.tiles = t;
        self.moves = 0;
        self.started = crate::time::uptime_ms();
        self.solved_at = None;
        self.light();
        if self.lit.iter().all(|&l| l) {
            // scrambled into a solution by chance: twist the core
            let c = start;
            self.tiles[c] = rot(self.tiles[c]);
            self.light();
        }
    }

    fn light(&mut self) {
        let n = self.n;
        let mut lit = vec![false; n * n];
        let start = (n / 2) * n + n / 2;
        let mut q = vec![start];
        lit[start] = true;
        while let Some(cur) = q.pop() {
            let (r, c) = (cur / n, cur % n);
            let m = self.tiles[cur];
            let nb: [(bool, isize, u8, u8); 4] = [(r > 0, -(n as isize), N, S), (c + 1 < n, 1, E, W), (r + 1 < n, n as isize, S, N), (c > 0, -1, W, E)];
            for (ok, d, a, b) in nb {
                if ok && m & a != 0 {
                    let nx = (cur as isize + d) as usize;
                    if self.tiles[nx] & b != 0 && !lit[nx] {
                        lit[nx] = true;
                        q.push(nx);
                    }
                }
            }
        }
        self.lit = lit;
        if self.solved_at.is_none() && self.lit.iter().all(|&l| l) {
            self.solved_at = Some(crate::time::uptime_ms());
        }
    }

    /// Solved? (for tests and the AI)
    pub fn solved(&self) -> bool {
        self.solved_at.is_some()
    }
}

impl Surface for Circuits {
    fn title(&self) -> String {
        format!("Circuits · level {}", self.level)
    }

    fn render(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        cv.reset_clip();
        cv.clear(rgb(0x08, 0x0a, 0x12));
        let n = self.n as i32;
        let top = 40;
        let cell = ((w - 24).min(h - top - 40) / n).clamp(24, 72);
        let x0 = (w - cell * n) / 2;
        let y0 = top + (h - top - 40 - cell * n) / 2;
        self.geom = (x0, y0, cell);
        let secs = (self.solved_at.unwrap_or_else(crate::time::uptime_ms) - self.started) / 1000;
        let lit = self.lit.iter().filter(|&&l| l).count();
        let hud = format!("level {}   lit {}/{}   moves {}   {}:{:02}", self.level, lit, self.lit.len(), self.moves, secs / 60, secs % 60);
        cv.text(14, 12, &hud, DIM, Size::S16, false);
        let on = rgb(0x7d, 0xcf, 0xff);
        let off = rgb(0x2e, 0x35, 0x4d);
        for i in 0..self.tiles.len() {
            let (r, c) = ((i / self.n) as i32, (i % self.n) as i32);
            let (x, y) = (x0 + c * cell, y0 + r * cell);
            cv.round_rect(x + 2, y + 2, cell - 4, cell - 4, 8, if self.lit[i] { mix(PANEL, on, 30) } else { PANEL });
            let m = self.tiles[i];
            let (cx, cy) = (x + cell / 2, y + cell / 2);
            let t = (cell / 9).max(3);
            let col = if self.lit[i] { on } else { off };
            if m & N != 0 {
                cv.fill(cx - t / 2, y, t, cell / 2, col);
            }
            if m & S != 0 {
                cv.fill(cx - t / 2, cy, t, cell / 2, col);
            }
            if m & W != 0 {
                cv.fill(x, cy - t / 2, cell / 2, t, col);
            }
            if m & E != 0 {
                cv.fill(cx, cy - t / 2, cell / 2, t, col);
            }
            let core = r == n / 2 && c == n / 2;
            if core {
                cv.diamond(cx, cy, cell / 4, AI);
                cv.diamond(cx, cy, cell / 8, TEXT);
            } else if m.count_ones() == 1 {
                cv.circle(cx, cy, cell / 6, if self.lit[i] { GOOD } else { off });
            } else {
                cv.circle(cx, cy, t / 2 + 1, col);
            }
        }
        if self.solved() {
            let msg = format!("All nodes powered in {} moves.  Press N for level {}.", self.moves, self.level + 1);
            let mw = Canvas::text_width(&msg, Size::S16) + 24;
            cv.round_rect((w - mw) / 2, h - 34, mw, 26, 10, mix(PANEL_HI, GOOD, 70));
            cv.text((w - mw) / 2 + 12, h - 29, &msg, TEXT, Size::S16, true);
        } else {
            let hint = "click: rotate · right click: back · N: new puzzle";
            cv.text((w - Canvas::text_width(hint, Size::S16)) / 2, h - 28, hint, FAINT, Size::S16, false);
        }
    }

    fn click(&mut self, x: i32, y: i32, b: u8) -> Option<Outcome> {
        let (x0, y0, cell) = self.geom;
        if self.solved() || x < x0 || y < y0 {
            return None;
        }
        let (c, r) = (((x - x0) / cell) as usize, ((y - y0) / cell) as usize);
        if r < self.n && c < self.n {
            let i = r * self.n + c;
            let turns = if b == 2 { 3 } else { 1 };
            for _ in 0..turns {
                self.tiles[i] = rot(self.tiles[i]);
            }
            self.moves += 1;
            self.light();
        }
        None
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        if let Key::Char('n') | Key::Char('N') = ev.key {
            if self.solved() {
                self.level += 1;
            }
            self.generate();
        }
        None
    }
}
