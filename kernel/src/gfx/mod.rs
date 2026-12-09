//! Software compositor: draw into a RAM back buffer, push dirty spans to the
//! write-combining framebuffer.

pub mod font;
pub mod logo;

use alloc::vec;
use alloc::vec::Vec;
use noto_sans_mono_bitmap::{get_raster, get_raster_width, FontWeight, RasterHeight};

#[derive(Clone, Copy)]
pub struct FbInfo {
    pub base: u64,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    /// true when the framebuffer stores pixels as R,G,B,X bytes
    pub rgb: bool,
}

pub type Color = u32;

pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

#[inline(always)]
pub fn mix(a: Color, b: Color, t: u32) -> Color {
    // t in 0..=255: 0 -> a, 255 -> b
    let it = 255 - t;
    let r = (((a >> 16) & 0xff) * it + ((b >> 16) & 0xff) * t) / 255;
    let g = (((a >> 8) & 0xff) * it + ((b >> 8) & 0xff) * t) / 255;
    let bl = ((a & 0xff) * it + (b & 0xff) * t) / 255;
    (r << 16) | (g << 8) | bl
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Size {
    S16,
    S20,
    S24,
    S32,
}

impl Size {
    fn rh(self) -> RasterHeight {
        match self {
            Size::S16 => RasterHeight::Size16,
            Size::S20 => RasterHeight::Size20,
            Size::S24 => RasterHeight::Size24,
            Size::S32 => RasterHeight::Size32,
        }
    }
    pub fn height(self) -> i32 {
        self.rh().val() as i32
    }
    pub fn width(self) -> i32 {
        get_raster_width(FontWeight::Regular, self.rh()) as i32
    }
}

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    clip: (i32, i32, i32, i32),
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Self {
        Canvas { w: w as i32, h: h as i32, px: vec![0; (w * h) as usize], clip: (0, 0, w as i32, h as i32) }
    }

    pub fn set_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.clip = (x.max(0), y.max(0), (x + w).min(self.w), (y + h).min(self.h));
    }
    pub fn reset_clip(&mut self) {
        self.clip = (0, 0, self.w, self.h);
    }

    pub fn clear(&mut self, c: Color) {
        self.px.fill(c);
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: Color) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = x.max(cx0);
        let y0 = y.max(cy0);
        let x1 = (x + w).min(cx1);
        let y1 = (y + h).min(cy1);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            self.px[row + x0 as usize..row + x1 as usize].fill(c);
        }
    }

    #[inline(always)]
    pub fn blend_px(&mut self, x: i32, y: i32, c: Color, a: u32) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        if x < cx0 || y < cy0 || x >= cx1 || y >= cy1 {
            return;
        }
        let i = (y * self.w + x) as usize;
        self.px[i] = if a >= 255 { c } else { mix(self.px[i], c, a) };
    }

    /// Filled rectangle with anti-aliased rounded corners.
    pub fn round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: Color) {
        let r = r.min(w / 2).min(h / 2).max(0);
        self.fill(x + r, y, w - 2 * r, h, c);
        self.fill(x, y + r, r, h - 2 * r, c);
        self.fill(x + w - r, y + r, r, h - 2 * r, c);
        // corners: coverage from distance to circle centre (4x supersampled)
        for dy in 0..r {
            for dx in 0..r {
                let mut cov = 0;
                for sy in 0..2 {
                    for sx in 0..2 {
                        let fx = (r - dx) as i32 * 2 - sx * 1 - 1;
                        let fy = (r - dy) as i32 * 2 - sy * 1 - 1;
                        if fx * fx + fy * fy <= (2 * r) * (2 * r) {
                            cov += 1;
                        }
                    }
                }
                if cov == 0 {
                    continue;
                }
                let a = cov * 255 / 4;
                self.blend_px(x + dx, y + dy, c, a);
                self.blend_px(x + w - 1 - dx, y + dy, c, a);
                self.blend_px(x + dx, y + h - 1 - dy, c, a);
                self.blend_px(x + w - 1 - dx, y + h - 1 - dy, c, a);
            }
        }
    }

    /// Rounded outline: draws outer rect in `border` then inner in `fill`.
    pub fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, fill: Color, border: Color) {
        self.round_rect(x, y, w, h, r, border);
        self.round_rect(x + 1, y + 1, w - 2, h - 2, (r - 1).max(0), fill);
    }

    pub fn vgradient(&mut self, x: i32, y: i32, w: i32, h: i32, top: Color, bottom: Color) {
        for i in 0..h {
            let t = if h > 1 { (i * 255 / (h - 1)) as u32 } else { 0 };
            self.fill(x, y + i, w, 1, mix(top, bottom, t));
        }
    }

    pub fn circle(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        for dy in -r..=r {
            for dx in -r..=r {
                let d2 = dx * dx + dy * dy;
                let rr = r * r;
                if d2 <= rr - r {
                    self.blend_px(cx + dx, cy + dy, c, 255);
                } else if d2 <= rr + r {
                    self.blend_px(cx + dx, cy + dy, c, 128);
                }
            }
        }
    }

    /// Anti-aliased line (Xiaolin Wu, simplified).
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Color) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let steps = dx.abs().max(dy.abs()).max(1);
        for i in 0..=steps {
            let fx = x0 * 256 + dx * 256 * i / steps;
            let fy = y0 * 256 + dy * 256 * i / steps;
            if dx.abs() >= dy.abs() {
                let y = fy >> 8;
                let f = (fy & 255) as u32;
                self.blend_px(fx >> 8, y, c, 255 - f);
                self.blend_px(fx >> 8, y + 1, c, f);
            } else {
                let x = fx >> 8;
                let f = (fx & 255) as u32;
                self.blend_px(x, fy >> 8, c, 255 - f);
                self.blend_px(x + 1, fy >> 8, c, f);
            }
        }
    }

    /// Draw text; returns the x after the last glyph.
    pub fn text(&mut self, x: i32, y: i32, s: &str, c: Color, size: Size, bold: bool) -> i32 {
        let weight = if bold { FontWeight::Bold } else { FontWeight::Regular };
        let rh = size.rh();
        let cw = get_raster_width(weight, rh) as i32;
        let mut cx = x;
        for ch in s.chars() {
            if cx >= self.clip.2 {
                break;
            }
            // glyphs the bundled font lacks are composed from others
            let (g, extra) = match get_raster(ch, weight, rh) {
                Some(g) => (Some(g), 0),
                None => match ch {
                    '€' => (get_raster('C', weight, rh), 1),
                    'ˇ' => (get_raster('v', weight, rh), 2),
                    '•' | '●' | '▪' | '■' => (None, 3),
                    '◦' | '○' | '▫' | '□' | '▣' => (None, 4),
                    '—' | '–' | '‒' | '−' => (get_raster('-', weight, rh), 0),
                    '“' | '”' | '„' | '«' | '»' => (get_raster('"', weight, rh), 0),
                    '‘' | '’' | '‚' | '′' => (get_raster('\'', weight, rh), 0),
                    '…' => (get_raster('.', weight, rh), 0),
                    '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}' => (None, 5),
                    _ => (get_raster('?', weight, rh), 0),
                },
            };
            if extra == 3 || extra == 4 {
                let h = rh.val() as i32;
                let r = (cw / 4).max(2);
                self.circle(cx + cw / 2, y + h / 2, r, c);
                if extra == 4 {
                    self.circle(cx + cw / 2, y + h / 2, r - 1, mix(c, 0, 255));
                }
            }
            if extra == 5 {
                continue; // zero-width: no advance
            }
            if let Some(g) = g {
                if cx + cw > self.clip.0 {
                    let h = g.height() as i32;
                    let lift = if extra == 2 { h / 3 } else { 0 };
                    for (gy, row) in g.rows().enumerate() {
                        for (gx, &a) in row.iter().enumerate() {
                            if a > 8 {
                                self.blend_px(cx + gx as i32, y + gy as i32 - lift, c, a as u32);
                            }
                        }
                    }
                    if extra == 1 {
                        let t = (h / 16).max(1);
                        for k in [h * 40 / 100, h * 54 / 100] {
                            self.fill(cx, y + k, cw * 3 / 4, t, c);
                        }
                    }
                }
            }
            cx += cw;
        }
        cx
    }

    pub fn text_width(s: &str, size: Size) -> i32 {
        s.chars().count() as i32 * size.width()
    }

    /// Copy another canvas in at (x, y), clipped.
    pub fn blit(&mut self, src: &Canvas, x: i32, y: i32) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = x.max(cx0);
        let x1 = (x + src.w).min(cx1);
        if x1 <= x0 {
            return;
        }
        for sy in 0..src.h {
            let dy = y + sy;
            if dy < cy0 || dy >= cy1 {
                continue;
            }
            let s = (sy * src.w + (x0 - x)) as usize;
            let d = (dy * self.w + x0) as usize;
            let n = (x1 - x0) as usize;
            self.px[d..d + n].copy_from_slice(&src.px[s..s + n]);
        }
    }

    /// Small filled diamond — the AI-OS mark.
    pub fn diamond(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        for dy in -r..=r {
            let span = r - dy.abs();
            for dx in -span..=span {
                let edge = span - dx.abs();
                let a = if edge == 0 { 140 } else { 255 };
                self.blend_px(cx + dx, cy + dy, c, a);
            }
        }
    }
}

pub struct Screen {
    pub info: FbInfo,
}

impl Screen {
    /// Copy a rectangle of the canvas to the hardware framebuffer.
    pub fn present(&self, cv: &Canvas, x: i32, y: i32, w: i32, h: i32) {
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = ((x + w) as usize).min(self.info.width as usize).min(cv.w as usize);
        let y1 = ((y + h) as usize).min(self.info.height as usize).min(cv.h as usize);
        if x1 <= x0 {
            return;
        }
        let fb = self.info.base as *mut u32;
        for yy in y0..y1 {
            let src = &cv.px[yy * cv.w as usize + x0..yy * cv.w as usize + x1];
            let dst = unsafe { fb.add(yy * self.info.stride as usize + x0) };
            if self.info.rgb {
                for (i, &p) in src.iter().enumerate() {
                    let s = ((p & 0xff) << 16) | (p & 0xff00) | ((p >> 16) & 0xff);
                    unsafe { dst.add(i).write_volatile(s) };
                }
            } else {
                unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), dst, src.len()) };
            }
        }
    }

    pub fn present_all(&self, cv: &Canvas) {
        self.present(cv, 0, 0, cv.w, cv.h);
    }
}

/// Emergency drawing straight into the framebuffer (no heap, no canvas).
pub fn panic_paint(fb: &FbInfo, msg: &str) {
    let base = fb.base as *mut u32;
    let put = |x: usize, y: usize, c: u32| {
        if x < fb.width as usize && y < fb.height as usize {
            let c = if fb.rgb { ((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff) } else { c };
            unsafe { base.add(y * fb.stride as usize + x).write_volatile(c) };
        }
    };
    let bh = 170usize.min(fb.height as usize);
    let top = (fb.height as usize).saturating_sub(bh) / 2;
    for y in top..top + bh {
        for x in 0..fb.width as usize {
            put(x, y, 0x2a0f18);
        }
    }
    for x in 0..fb.width as usize {
        put(x, top, 0xf7768e);
    }
    let draw = |text: &str, x0: usize, y0: usize, color: u32, size: RasterHeight| {
        let cw = get_raster_width(FontWeight::Regular, size);
        let max = (fb.width as usize).saturating_sub(x0 + 40) / cw;
        let mut line = 0;
        let mut col = 0;
        for ch in text.chars() {
            if col >= max {
                col = 0;
                line += 1;
            }
            if let Some(g) = get_raster(ch, FontWeight::Regular, size) {
                for (gy, row) in g.rows().enumerate() {
                    for (gx, &a) in row.iter().enumerate() {
                        if a > 96 {
                            put(x0 + col * cw + gx, y0 + line * (size.val() + 4) + gy, color);
                        }
                    }
                }
            }
            col += 1;
        }
    };
    draw("AI-OS stopped to protect your system", 40, top + 24, 0xf7768e, RasterHeight::Size24);
    draw(msg, 40, top + 66, 0xe6e6f0, RasterHeight::Size16);
    draw("Details were written to the serial log. Press the power button to restart.", 40, top + bh - 30, 0x9aa5ce, RasterHeight::Size16);
}
