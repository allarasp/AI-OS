//! The Juku / AI-OS mark (a small computer with a prompt), drawn as
//! anti-aliased strokes from distance functions so it is sharp at any size.
//! Geometry in the units of the original 82x79 SVG icon.

use super::font::{self, Face};
use super::{rgb, Canvas, Color};
use alloc::string::ToString;

pub const GREEN: Color = rgb(0x81, 0xe6, 0xae);
pub const PALE: Color = rgb(0xe1, 0xf9, 0xe9);
pub const GREY: Color = rgb(0x9e, 0xb4, 0xaa);

/// Icon size in its own units.
pub const W: f32 = 82.0;
pub const H: f32 = 79.0;

fn seg(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (bax, bay) = (b.0 - a.0, b.1 - a.1);
    let (pax, pay) = (px - a.0, py - a.1);
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    let (dx, dy) = (pax - bax * h, pay - bay * h);
    libm::sqrtf(dx * dx + dy * dy)
}

/// Distance to the outline of a rounded rectangle.
fn rrect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let qx = libm::fabsf(px - cx) - (w / 2.0 - r);
    let qy = libm::fabsf(py - cy) - (h / 2.0 - r);
    let out = libm::sqrtf(qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0));
    libm::fabsf(out + qx.max(qy).min(0.0) - r)
}

/// Distance from icon-space point to the nearest stroke centre line
/// (negative inside the small "power" dot).
fn dist(x: f32, y: f32) -> f32 {
    let mut d = rrect(x, y, 4.0, 4.0, 74.0, 62.0, 8.0);
    d = d.min(rrect(x, y, 12.0, 12.0, 58.0, 46.0, 4.0));
    for (a, b) in [((22.0, 25.0), (30.0, 33.0)), ((30.0, 33.0), (22.0, 41.0)), ((38.0, 41.0), (54.0, 41.0)), ((32.0, 66.0), (32.0, 75.0)), ((50.0, 66.0), (50.0, 75.0)), ((23.0, 75.0), (59.0, 75.0))] {
        d = d.min(seg(x, y, a, b));
    }
    let (dx, dy) = (x - 64.0, y - 52.0);
    d.min(libm::sqrtf(dx * dx + dy * dy) - 1.5)
}

/// Draw the icon with its top-left at (x, y), `size` px wide. `alpha`
/// 0..=255 fades it into what is underneath.
pub fn icon(cv: &mut Canvas, x: i32, y: i32, size: i32, color: Color, alpha: u32) {
    let s = size as f32 / W; // px per unit
    let hw = 1.25 * s.max(0.9 / 1.25); // half the stroke, at least ~1 px wide
    let h = (H * s) as i32 + 2;
    for py in -1..h {
        for px in -1..size + 2 {
            let d = dist((px as f32 + 0.5) / s, (py as f32 + 0.5) / s) * s;
            let cov = (hw + 0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                cv.blend_px(x + px, y + py, color, (cov * alpha as f32) as u32);
            }
        }
    }
}

/// Height of the icon drawn `size` px wide.
pub fn icon_h(size: i32) -> i32 {
    (H * size as f32 / W) as i32
}

fn spaced(cv: &mut Canvas, cx: i32, y: i32, s: &str, color: Color, face: Face, px: u16, gap: i32) {
    let w: i32 = s.chars().map(|c| font::width(face, px, c.encode_utf8(&mut [0; 4]))).sum::<i32>() + gap * (s.chars().count() as i32 - 1);
    let mut x = cx - w / 2;
    for c in s.chars() {
        let t = c.encode_utf8(&mut [0; 4]).to_string();
        x = font::draw(cv, x, y, &t, color, face, px) + gap;
    }
}

/// The full mark: icon, JUKU, and the two lines under it, centred on `cx`
/// with its top at `y`. `k` scales the whole thing (1.0 = the SVG's size).
pub fn full(cv: &mut Canvas, cx: i32, y: i32, k: f32, fade: u32) {
    let size = (W * k) as i32;
    icon(cv, cx - size / 2, y, size, GREEN, fade);
    let bold = Face { bold: true, ..Face::SANS };
    let t = |c: Color, cv: &Canvas, x: i32, y: i32| super::mix(cv.px[(y.clamp(0, cv.h - 1) * cv.w + x.clamp(0, cv.w - 1)) as usize], c, fade);
    let ty = y + (H * k) as i32 + (12.0 * k) as i32;
    let c1 = t(PALE, cv, cx, ty);
    spaced(cv, cx, ty, "JUKU", c1, bold, (42.0 * k) as u16, (12.0 * k) as i32);
    let ty2 = ty + (60.0 * k) as i32;
    let c2 = t(GREEN, cv, cx, ty2);
    spaced(cv, cx, ty2, "THE INTELLIGENCE WITHIN AI-OS", c2, Face::SANS, (10.0 * k) as u16, (2.0 * k) as i32);
    let ty3 = ty2 + (21.0 * k) as i32;
    let c3 = t(GREY, cv, cx, ty3);
    spaced(cv, cx, ty3, "Always curious. Always learning.", c3, Face::SANS, (11.0 * k) as u16, 0);
}
