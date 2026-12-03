//! Paint: brush, line, rectangle, ellipse, flood fill, eraser, colour picker,
//! undo; saves and opens 24-bit BMP files.

use crate::gfx::{mix, rgb, Canvas, Color, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::ui::shell::Outcome;
use crate::ui::theme::*;
use crate::ui::Surface;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Brush,
    Line,
    Rect,
    Ellipse,
    Fill,
    Eraser,
    Picker,
}

const TOOLS: [(Tool, &str); 7] = [(Tool::Brush, "Brush"), (Tool::Line, "Line"), (Tool::Rect, "Rect"), (Tool::Ellipse, "Oval"), (Tool::Fill, "Fill"), (Tool::Eraser, "Erase"), (Tool::Picker, "Pick")];
const SIZES: [i32; 4] = [1, 3, 7, 15];
const PALETTE: [Color; 16] = [
    rgb(0, 0, 0),
    rgb(0x55, 0x55, 0x55),
    rgb(0xaa, 0xaa, 0xaa),
    rgb(0xff, 0xff, 0xff),
    rgb(0xe5, 0x39, 0x35),
    rgb(0xfb, 0x8c, 0x00),
    rgb(0xfd, 0xd8, 0x35),
    rgb(0x43, 0xa0, 0x47),
    rgb(0x00, 0x89, 0x7b),
    rgb(0x1e, 0x88, 0xe5),
    rgb(0x39, 0x49, 0xab),
    rgb(0x8e, 0x24, 0xaa),
    rgb(0xd8, 0x1b, 0x60),
    rgb(0x6d, 0x4c, 0x41),
    rgb(0xff, 0xcc, 0xbc),
    rgb(0xb3, 0xe5, 0xfc),
];

const BAR: i32 = 76;
const STATUS: i32 = 26;

pub struct Paint {
    img: Canvas,
    tool: Tool,
    size: i32,
    color: Color,
    undo: Vec<Vec<u32>>,
    start: Option<(i32, i32)>,
    last: Option<(i32, i32)>,
    cur: (i32, i32),
    vol: usize,
    path: Option<String>,
    modified: bool,
    status: String,
    prompt: Option<Vec<char>>,
    origin: (i32, i32),
}

impl Paint {
    pub fn new(w: i32, h: i32) -> Self {
        let mut img = Canvas::new(w.max(16) as u32, h.max(16) as u32);
        img.clear(rgb(0xff, 0xff, 0xff));
        Paint {
            img,
            tool: Tool::Brush,
            size: 3,
            color: rgb(0x1e, 0x88, 0xe5),
            undo: Vec::new(),
            start: None,
            last: None,
            cur: (-1, -1),
            vol: 0,
            path: None,
            modified: false,
            status: String::from("Ctrl+S save · Ctrl+Z undo · drag to draw"),
            prompt: None,
            origin: (BAR + 8, 8),
        }
    }

    /// Open a BMP file's bytes.
    pub fn open(vol: usize, path: String, data: &[u8]) -> Result<Self, String> {
        let img = bmp_decode(data)?;
        let mut p = Paint::new(img.w, img.h);
        p.img = img;
        p.vol = vol;
        p.status = format!("opened {}", path);
        p.path = Some(path);
        Ok(p)
    }

    fn snapshot(&mut self) {
        self.undo.push(self.img.px.clone());
        if self.undo.len() > 16 {
            self.undo.remove(0);
        }
    }

    fn stamp(&mut self, x: i32, y: i32, c: Color) {
        let r = self.size / 2;
        if r == 0 {
            self.img.blend_px(x, y, c, 255);
        } else {
            self.img.circle(x, y, r, c);
        }
    }

    fn stroke(&mut self, a: (i32, i32), b: (i32, i32), c: Color) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let n = dx.abs().max(dy.abs()).max(1);
        for i in 0..=n {
            self.stamp(a.0 + dx * i / n, a.1 + dy * i / n, c);
        }
    }

    fn rect(cv: &mut Canvas, a: (i32, i32), b: (i32, i32), t: i32, c: Color) {
        let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
        let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
        let t = t.max(1);
        cv.fill(x0, y0, x1 - x0 + 1, t, c);
        cv.fill(x0, y1 - t + 1, x1 - x0 + 1, t, c);
        cv.fill(x0, y0, t, y1 - y0 + 1, c);
        cv.fill(x1 - t + 1, y0, t, y1 - y0 + 1, c);
    }

    fn ellipse(cv: &mut Canvas, a: (i32, i32), b: (i32, i32), t: i32, c: Color) {
        let (cx, cy) = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
        let (rx, ry) = (((b.0 - a.0).abs() / 2).max(1), ((b.1 - a.1).abs() / 2).max(1));
        let steps = 4 * (rx + ry).max(8);
        // integer-only parametric walk using a rotating unit vector
        let (mut ux, mut uy) = (1.0f32, 0.0f32);
        let ang = 2.0 * core::f32::consts::PI / steps as f32;
        let (ca, sa) = (cos(ang), sin(ang));
        let r = (t / 2).max(0);
        for _ in 0..=steps {
            let (px, py) = (cx + (ux * rx as f32) as i32, cy + (uy * ry as f32) as i32);
            if r == 0 {
                cv.blend_px(px, py, c, 255);
            } else {
                cv.circle(px, py, r, c);
            }
            let nx = ux * ca - uy * sa;
            uy = ux * sa + uy * ca;
            ux = nx;
        }
    }

    fn flood(&mut self, x: i32, y: i32, c: Color) {
        let (w, h) = (self.img.w, self.img.h);
        if x < 0 || y < 0 || x >= w || y >= h {
            return;
        }
        let target = self.img.px[(y * w + x) as usize];
        if target == c {
            return;
        }
        let mut stack = vec![(x, y)];
        while let Some((sx, sy)) = stack.pop() {
            let row = (sy * w) as usize;
            let mut l = sx;
            while l > 0 && self.img.px[row + l as usize - 1] == target {
                l -= 1;
            }
            let mut r = sx;
            while r + 1 < w && self.img.px[row + r as usize + 1] == target {
                r += 1;
            }
            for xx in l..=r {
                self.img.px[row + xx as usize] = c;
                for ny in [sy - 1, sy + 1] {
                    if ny >= 0 && ny < h && self.img.px[(ny * w + xx) as usize] == target {
                        // push only the start of each run
                        if xx == l || self.img.px[(ny * w + xx - 1) as usize] != target {
                            stack.push((xx, ny));
                        }
                    }
                }
            }
        }
    }

    fn save(&mut self, path: &str) {
        let data = bmp_encode(&self.img);
        match crate::fs::write(self.vol, path, &data) {
            Ok(()) => {
                self.path = Some(String::from(path));
                self.modified = false;
                self.status = format!("saved {} ({} KB)", path, data.len() / 1024);
                crate::ui::desk::request(crate::ui::desk::DeskReq::FilesChanged);
            }
            Err(e) => self.status = format!("not saved: {}", e),
        }
    }

    fn to_img(&self, x: i32, y: i32) -> (i32, i32) {
        (x - self.origin.0, y - self.origin.1)
    }
}

fn sin(x: f32) -> f32 {
    // range-reduced Taylor series; plenty for drawing
    let pi = core::f32::consts::PI;
    let mut x = x % (2.0 * pi);
    if x > pi {
        x -= 2.0 * pi;
    }
    if x < -pi {
        x += 2.0 * pi;
    }
    let x2 = x * x;
    x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0))))
}
fn cos(x: f32) -> f32 {
    sin(x + core::f32::consts::FRAC_PI_2)
}

impl Surface for Paint {
    fn title(&self) -> String {
        let name = self.path.as_deref().map(|p| p.rsplit('/').next().unwrap_or(p)).unwrap_or("untitled");
        format!("{}{} · Paint", name, if self.modified { " •" } else { "" })
    }

    fn render(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        cv.reset_clip();
        cv.clear(mix(BG, PANEL, 120));
        // toolbar
        cv.fill(0, 0, BAR, h - STATUS, PANEL);
        let mut y = 8;
        for (t, name) in TOOLS {
            let on = t == self.tool;
            cv.round_rect(6, y, BAR - 12, 24, 6, if on { mix(PANEL_HI, ACCENT, 90) } else { PANEL_HI });
            cv.text(12, y + 4, name, if on { TEXT } else { DIM }, Size::S16, on);
            y += 28;
        }
        y += 4;
        for s in SIZES {
            let on = s == self.size;
            cv.round_rect(6, y, BAR - 12, 18, 5, if on { mix(PANEL_HI, ACCENT, 90) } else { PANEL_HI });
            cv.fill(14, y + 9 - (s.min(13) / 2), BAR - 28, s.min(13).max(1), TEXT);
            y += 22;
        }
        y += 6;
        for (i, c) in PALETTE.iter().enumerate() {
            let (px, py) = (8 + (i as i32 % 2) * 30, y + (i as i32 / 2) * 22);
            cv.round_rect(px, py, 26, 18, 4, if *c == self.color { ACCENT } else { BORDER });
            cv.round_rect(px + 2, py + 2, 22, 14, 3, *c);
        }
        y += 8 * 22 + 6;
        cv.round_rect(8, y, BAR - 16, 26, 6, BORDER);
        cv.round_rect(10, y + 2, BAR - 20, 22, 5, self.color);
        // image with shadow
        let (ox, oy) = self.origin;
        cv.set_clip(BAR, 0, w - BAR, h - STATUS);
        cv.fill(ox + 3, oy + 3, self.img.w, self.img.h, rgb(0x05, 0x06, 0x0b));
        cv.blit(&self.img, ox, oy);
        // shape preview
        if let (Some(a), true) = (self.start, matches!(self.tool, Tool::Line | Tool::Rect | Tool::Ellipse)) {
            let (a, b) = ((a.0 + ox, a.1 + oy), (self.cur.0 + ox, self.cur.1 + oy));
            match self.tool {
                Tool::Line => {
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let n = dx.abs().max(dy.abs()).max(1);
                    let r = self.size / 2;
                    for i in 0..=n {
                        let (px, py) = (a.0 + dx * i / n, a.1 + dy * i / n);
                        if r == 0 {
                            cv.blend_px(px, py, self.color, 255);
                        } else {
                            cv.circle(px, py, r, self.color);
                        }
                    }
                }
                Tool::Rect => Paint::rect(cv, a, b, self.size, self.color),
                _ => Paint::ellipse(cv, a, b, self.size, self.color),
            }
        }
        cv.reset_clip();
        // status / prompt
        let sy = h - STATUS;
        cv.fill(0, sy, w, STATUS, PANEL);
        cv.fill(0, sy, w, 1, BORDER);
        if let Some(buf) = &self.prompt {
            let x = cv.text(10, sy + 5, "Save as: ", AI, Size::S16, true);
            let t: String = buf.iter().collect();
            let x2 = cv.text(x, sy + 5, &t, TEXT, Size::S16, false);
            cv.fill(x2, sy + 5, 2, 16, ACCENT);
        } else {
            cv.text(10, sy + 5, &self.status, DIM, Size::S16, false);
            let info = format!("{}x{}", self.img.w, self.img.h);
            let iw = Canvas::text_width(&info, Size::S16);
            cv.text(w - iw - 10, sy + 5, &info, FAINT, Size::S16, false);
        }
    }

    fn click(&mut self, x: i32, y: i32, b: u8) -> Option<Outcome> {
        if x < BAR {
            // toolbar hit-testing mirrors render()
            let mut ty = 8;
            for (t, _) in TOOLS {
                if y >= ty && y < ty + 24 {
                    self.tool = t;
                    return None;
                }
                ty += 28;
            }
            ty += 4;
            for s in SIZES {
                if y >= ty && y < ty + 18 {
                    self.size = s;
                    return None;
                }
                ty += 22;
            }
            ty += 6;
            if y >= ty && y < ty + 8 * 22 {
                let i = ((y - ty) / 22 * 2 + (x - 8) / 30).clamp(0, 15) as usize;
                self.color = PALETTE[i];
            }
            return None;
        }
        let p = self.to_img(x, y);
        let c = if b == 2 { rgb(0xff, 0xff, 0xff) } else { self.color };
        match self.tool {
            Tool::Picker => {
                if p.0 >= 0 && p.1 >= 0 && p.0 < self.img.w && p.1 < self.img.h {
                    self.color = self.img.px[(p.1 * self.img.w + p.0) as usize];
                    self.tool = Tool::Brush;
                }
            }
            Tool::Fill => {
                self.snapshot();
                self.flood(p.0, p.1, c);
                self.modified = true;
            }
            Tool::Brush | Tool::Eraser => {
                self.snapshot();
                let c = if self.tool == Tool::Eraser { rgb(0xff, 0xff, 0xff) } else { c };
                self.stamp(p.0, p.1, c);
                self.last = Some(p);
                self.modified = true;
            }
            _ => {
                self.start = Some(p);
                self.cur = p;
            }
        }
        None
    }

    fn drag(&mut self, x: i32, y: i32) {
        let p = self.to_img(x, y);
        self.cur = p;
        if let Some(l) = self.last {
            let c = if self.tool == Tool::Eraser { rgb(0xff, 0xff, 0xff) } else { self.color };
            self.stroke(l, p, c);
            self.last = Some(p);
        }
    }

    fn release(&mut self, x: i32, y: i32) -> Option<Outcome> {
        let p = self.to_img(x, y);
        if let Some(a) = self.start.take() {
            self.snapshot();
            let c = self.color;
            match self.tool {
                Tool::Line => self.stroke(a, p, c),
                Tool::Rect => Paint::rect(&mut self.img, a, p, self.size, c),
                Tool::Ellipse => Paint::ellipse(&mut self.img, a, p, self.size, c),
                _ => {}
            }
            self.modified = true;
        }
        self.last = None;
        None
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        if let Some(buf) = self.prompt.as_mut() {
            match ev.key {
                Key::Esc => self.prompt = None,
                Key::Backspace => {
                    buf.pop();
                }
                Key::Char(c) => buf.push(c),
                Key::Enter => {
                    let mut v: String = buf.iter().collect();
                    self.prompt = None;
                    if !v.starts_with('/') {
                        v.insert(0, '/');
                    }
                    if !v.to_ascii_lowercase().ends_with(".bmp") {
                        v.push_str(".bmp");
                    }
                    self.save(&v);
                }
                _ => {}
            }
            return None;
        }
        if ev.ctrl {
            match ev.key {
                Key::Char('z') | Key::Char('Z') => {
                    if let Some(px) = self.undo.pop() {
                        self.img.px = px;
                        self.modified = true;
                    }
                }
                Key::Char('s') | Key::Char('S') => match self.path.clone() {
                    Some(p) => self.save(&p),
                    None => self.prompt = Some("/drawing.bmp".chars().collect()),
                },
                _ => {}
            }
            return None;
        }
        match ev.key {
            Key::Char('b') => self.tool = Tool::Brush,
            Key::Char('l') => self.tool = Tool::Line,
            Key::Char('r') => self.tool = Tool::Rect,
            Key::Char('o') => self.tool = Tool::Ellipse,
            Key::Char('f') => self.tool = Tool::Fill,
            Key::Char('e') => self.tool = Tool::Eraser,
            Key::Char('i') => self.tool = Tool::Picker,
            Key::Char(c) if ('1'..='4').contains(&c) => self.size = SIZES[(c as u8 - b'1') as usize],
            _ => {}
        }
        None
    }
}

/// 24-bit bottom-up BMP.
pub fn bmp_encode(img: &Canvas) -> Vec<u8> {
    let (w, h) = (img.w as u32, img.h as u32);
    let stride = (w * 3).div_ceil(4) * 4;
    let size = 54 + stride * h;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&(stride * h).to_le_bytes());
    b.extend_from_slice(&2835u32.to_le_bytes());
    b.extend_from_slice(&2835u32.to_le_bytes());
    b.extend_from_slice(&[0; 8]);
    for y in (0..h).rev() {
        let row = &img.px[(y * w) as usize..((y + 1) * w) as usize];
        for &p in row {
            b.extend_from_slice(&[p as u8, (p >> 8) as u8, (p >> 16) as u8]);
        }
        for _ in 0..(stride - w * 3) {
            b.push(0);
        }
    }
    b
}

pub fn bmp_decode(d: &[u8]) -> Result<Canvas, String> {
    let rd32 = |o: usize| -> Result<u32, String> { d.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| String::from("truncated BMP")) };
    if d.get(0..2) != Some(b"BM") {
        return Err("not a BMP file".into());
    }
    let off = rd32(10)? as usize;
    let w = rd32(18)? as i32;
    let hraw = rd32(22)? as i32;
    let bpp = d.get(28).copied().unwrap_or(0) as u32 | (d.get(29).copied().unwrap_or(0) as u32) << 8;
    let comp = rd32(30)?;
    if !(bpp == 24 || bpp == 32) || !(comp == 0 || comp == 3) || w <= 0 || w > 8192 || hraw == 0 || hraw.abs() > 8192 {
        return Err(format!("unsupported BMP ({} bpp, compression {})", bpp, comp));
    }
    let h = hraw.abs();
    let bytes = (bpp / 8) as usize;
    let stride = (w as usize * bytes).div_ceil(4) * 4;
    let mut img = Canvas::new(w as u32, h as u32);
    for y in 0..h as usize {
        let src_y = if hraw > 0 { h as usize - 1 - y } else { y };
        let row = d.get(off + src_y * stride..off + src_y * stride + w as usize * bytes).ok_or("truncated BMP")?;
        for x in 0..w as usize {
            let p = &row[x * bytes..x * bytes + 3];
            img.px[y * w as usize + x] = (p[2] as u32) << 16 | (p[1] as u32) << 8 | p[0] as u32;
        }
    }
    Ok(img)
}
