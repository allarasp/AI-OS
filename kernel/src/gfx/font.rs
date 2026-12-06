//! Proportional, anti-aliased text at any size: Noto Sans / Serif / Sans
//! Mono (SIL Open Font License, assets/fonts/OFL.txt) rasterised with
//! fontdue. The font files are stored deflated in the kernel image and
//! unpacked the first time a face is used; glyph bitmaps are cached.

use super::{Canvas, Color};
use crate::sys::sync::IrqLock;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use fontdue::{Font, FontSettings};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Family {
    Sans,
    Serif,
    Mono,
}

/// A face: family, bold, italic.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Face {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

impl Face {
    pub const SANS: Face = Face { family: Family::Sans, bold: false, italic: false };

    fn slot(self) -> usize {
        match (self.family, self.bold, self.italic) {
            (Family::Sans, false, false) => 0,
            (Family::Sans, true, false) => 1,
            (Family::Sans, false, true) => 2,
            (Family::Sans, true, true) => 3,
            (Family::Serif, false, _) => 4,
            (Family::Serif, true, _) => 5,
            (Family::Mono, false, _) => 6,
            (Family::Mono, true, _) => 7,
        }
    }
}

static DATA: [&[u8]; 8] = [
    include_bytes!("../../assets/fonts/NotoSans-Regular.ttf.z"),
    include_bytes!("../../assets/fonts/NotoSans-Bold.ttf.z"),
    include_bytes!("../../assets/fonts/NotoSans-Italic.ttf.z"),
    include_bytes!("../../assets/fonts/NotoSans-BoldItalic.ttf.z"),
    include_bytes!("../../assets/fonts/NotoSerif-Regular.ttf.z"),
    include_bytes!("../../assets/fonts/NotoSerif-Bold.ttf.z"),
    include_bytes!("../../assets/fonts/NotoSansMono-Regular.ttf.z"),
    include_bytes!("../../assets/fonts/NotoSansMono-Bold.ttf.z"),
];

struct Glyph {
    w: u16,
    h: u16,
    /// offset of the bitmap's top-left from the pen position on the baseline
    xmin: i16,
    ymax: i16,
    advance: f32,
    cov: Vec<u8>,
}

struct Fonts {
    faces: [Option<Font>; 8],
    glyphs: BTreeMap<(u8, u16, char), Glyph>,
}

static FONTS: IrqLock<Option<Fonts>> = IrqLock::new(None);
const GLYPH_CACHE_MAX: usize = 12_000;

fn with<R>(f: impl FnOnce(&mut Fonts) -> R) -> R {
    let mut g = FONTS.lock();
    if g.is_none() {
        *g = Some(Fonts { faces: Default::default(), glyphs: BTreeMap::new() });
    }
    f(g.as_mut().unwrap())
}

fn font(fs: &mut Fonts, slot: usize) -> &Font {
    if fs.faces[slot].is_none() {
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(DATA[slot]).unwrap_or_default();
        let settings = FontSettings { scale: 40.0, ..FontSettings::default() };
        let f = Font::from_bytes(raw, settings).unwrap_or_else(|_| Font::from_bytes(miniz_oxide::inflate::decompress_to_vec_zlib(DATA[0]).unwrap_or_default(), FontSettings::default()).expect("built-in font"));
        fs.faces[slot] = Some(f);
    }
    fs.faces[slot].as_ref().unwrap()
}

fn glyph<'a>(fs: &'a mut Fonts, face: Face, px: u16, c: char) -> &'a Glyph {
    let slot = face.slot();
    let key = (slot as u8, px, c);
    if !fs.glyphs.contains_key(&key) {
        if fs.glyphs.len() > GLYPH_CACHE_MAX {
            fs.glyphs.clear();
        }
        let f = font(fs, slot);
        let (m, cov) = f.rasterize(c, px as f32);
        let g = Glyph { w: m.width as u16, h: m.height as u16, xmin: m.xmin as i16, ymax: (m.ymin + m.height as i32) as i16, advance: m.advance_width, cov };
        fs.glyphs.insert(key, g);
    }
    fs.glyphs.get(&key).unwrap()
}

fn ceil(x: f32) -> i32 {
    let t = x as i32;
    if (t as f32) < x { t + 1 } else { t }
}

/// (ascent, descent as a positive number, recommended line height) in px.
pub fn metrics(face: Face, px: u16) -> (i32, i32, i32) {
    with(|fs| {
        let f = font(fs, face.slot());
        match f.horizontal_line_metrics(px as f32) {
            Some(m) => (ceil(m.ascent), ceil(-m.descent), ceil(m.new_line_size)),
            None => (px as i32, px as i32 / 4, px as i32 * 5 / 4),
        }
    })
}

/// Width of `s` in pixels (fractional advances summed, then rounded).
pub fn width(face: Face, px: u16, s: &str) -> i32 {
    with(|fs| {
        let mut w = 0.0f32;
        for c in s.chars() {
            w += glyph(fs, face, px, c).advance;
        }
        (w + 0.5) as i32
    })
}

/// Exact (fractional) width of `s`: what `draw` advances by.
pub fn width_f(face: Face, px: u16, s: &str) -> f32 {
    with(|fs| s.chars().map(|c| glyph(fs, face, px, c).advance).sum())
}

/// Per-character advances (for wrapping and cursor placement).
pub fn advances(face: Face, px: u16, s: &str, out: &mut Vec<f32>) {
    with(|fs| {
        out.clear();
        for c in s.chars() {
            out.push(glyph(fs, face, px, c).advance);
        }
    })
}

/// Draw `s` with its top at `y` (the baseline is at y + ascent). Returns
/// the x after the text. Faux bold/italic are not needed: every style has
/// its own face (serif and mono italic fall back to upright).
pub fn draw(cv: &mut Canvas, x: i32, y: i32, s: &str, color: Color, face: Face, px: u16) -> i32 {
    let (ascent, _, _) = metrics(face, px);
    let base = y + ascent;
    with(|fs| {
        let mut pen = x as f32;
        for c in s.chars() {
            if c == ' ' || c == '\u{a0}' {
                pen += glyph(fs, face, px, ' ').advance;
                continue;
            }
            let g = glyph(fs, face, px, c);
            let gx = (pen + 0.5) as i32 + g.xmin as i32;
            let gy = base - g.ymax as i32;
            for row in 0..g.h as i32 {
                let line = &g.cov[(row as usize) * g.w as usize..(row as usize + 1) * g.w as usize];
                for (col, &a) in line.iter().enumerate() {
                    if a != 0 {
                        cv.blend_px(gx + col as i32, gy + row, color, a as u32);
                    }
                }
            }
            pen += g.advance;
        }
        (pen + 0.5) as i32
    })
}

/// Self-test: faces load, widths are proportional, drawing marks pixels.
pub fn selftest() -> Result<(), alloc::string::String> {
    let w_i = width(Face::SANS, 20, "iiiiiiiiii");
    let w_m = width(Face::SANS, 20, "mmmmmmmmmm");
    if w_i <= 0 || w_m <= w_i * 2 {
        return Err(alloc::format!("sans widths i={} m={}", w_i, w_m));
    }
    let mono = Face { family: Family::Mono, bold: false, italic: false };
    if width(mono, 20, "iiii") != width(mono, 20, "mmmm") {
        return Err("mono is not monospaced".into());
    }
    let mut cv = Canvas::new(200, 40);
    let end = draw(&mut cv, 2, 2, "Tere õhtust", 0xffffff, Face::SANS, 20);
    let lit = cv.px.iter().filter(|&&p| p != 0).count();
    if end <= 2 || lit < 50 {
        return Err(alloc::format!("drawing lit {} pixels", lit));
    }
    Ok(())
}
