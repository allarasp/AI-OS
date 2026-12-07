//! Images for the browser: JPEG and PNG (zune decoders, no_std), GIF
//! (first frame, own LZW decoder). Images are flattened onto the page
//! background and scaled down (area averaging) to the width they are shown
//! at, so a page's images cost width x height x 4 bytes each.

use crate::gfx::Canvas;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;

/// Refuse images whose decoded size would exceed this many pixels.
const MAX_PIXELS: usize = 40_000_000;
const MAX_SIDE: usize = 12_000;

/// Decoded RGBA (straight alpha).
pub struct Rgba {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

pub fn kind(d: &[u8]) -> &'static str {
    if d.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpeg"
    } else if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if d.starts_with(b"GIF87a") || d.starts_with(b"GIF89a") {
        "gif"
    } else if d.len() > 12 && &d[..4] == b"RIFF" && &d[8..12] == b"WEBP" {
        "webp"
    } else if d.iter().take(256).any(|&b| b == b'<') && String::from_utf8_lossy(&d[..d.len().min(512)]).contains("<svg") {
        "svg"
    } else {
        "unknown"
    }
}

fn opts() -> DecoderOptions {
    DecoderOptions::default().set_max_width(MAX_SIDE).set_max_height(MAX_SIDE)
}

fn expand(src: &[u8], comps: usize, w: usize, h: usize) -> Result<Rgba, String> {
    if src.len() < w * h * comps {
        return Err("short image data".into());
    }
    let mut px = vec![0u8; w * h * 4];
    for i in 0..w * h {
        let s = &src[i * comps..i * comps + comps];
        let (r, g, b, a) = match comps {
            1 => (s[0], s[0], s[0], 255),
            2 => (s[0], s[0], s[0], s[1]),
            3 => (s[0], s[1], s[2], 255),
            _ => (s[0], s[1], s[2], s[3]),
        };
        px[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, a]);
    }
    Ok(Rgba { w, h, px })
}

/// Decode any supported image: the pixels and the natural size (an SVG is
/// drawn larger than its natural size so it stays sharp).
pub fn decode_natural(d: &[u8]) -> Result<(Rgba, (u32, u32)), String> {
    if kind(d) == "svg" {
        return crate::web::svg::decode(d);
    }
    let img = decode(d)?;
    let nat = (img.w as u32, img.h as u32);
    Ok((img, nat))
}

/// Scale to exactly `w` x `h` keeping alpha (area average, premultiplied).
pub fn scale_rgba(img: &Rgba, w: usize, h: usize) -> Rgba {
    let (w, h) = (w.clamp(1, 4096), h.clamp(1, 4096));
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        let (sy0, sy1) = (y * img.h / h, ((y + 1) * img.h / h).max(y * img.h / h + 1));
        for x in 0..w {
            let (sx0, sx1) = (x * img.w / w, ((x + 1) * img.w / w).max(x * img.w / w + 1));
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in sy0..sy1.min(img.h) {
                let row = sy * img.w;
                for sx in sx0..sx1.min(img.w) {
                    let p = &img.px[(row + sx) * 4..(row + sx) * 4 + 4];
                    let pa = p[3] as u32;
                    r += p[0] as u32 * pa;
                    g += p[1] as u32 * pa;
                    b += p[2] as u32 * pa;
                    a += pa;
                    n += 1;
                }
            }
            if a == 0 {
                continue;
            }
            let o = (y * w + x) * 4;
            px[o] = (r / a).min(255) as u8;
            px[o + 1] = (g / a).min(255) as u8;
            px[o + 2] = (b / a).min(255) as u8;
            px[o + 3] = (a / n.max(1)).min(255) as u8;
        }
    }
    Rgba { w, h, px }
}

impl core::fmt::Debug for Rgba {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Rgba({}x{})", self.w, self.h)
    }
}

pub fn decode(d: &[u8]) -> Result<Rgba, String> {
    match kind(d) {
        "jpeg" => {
            let mut dec = zune_jpeg::JpegDecoder::new_with_options(d, opts().jpeg_set_out_colorspace(ColorSpace::RGB));
            dec.decode_headers().map_err(|e| format!("jpeg: {:?}", e))?;
            let info = dec.info().ok_or("jpeg: no header")?;
            let (w, h) = (info.width as usize, info.height as usize);
            if w * h > MAX_PIXELS {
                return Err(format!("image too large ({}x{})", w, h));
            }
            let out = dec.decode().map_err(|e| format!("jpeg: {:?}", e))?;
            let comps = dec.get_output_colorspace().map(|c| c.num_components()).unwrap_or(3);
            expand(&out, comps, w, h)
        }
        "png" => {
            let mut dec = zune_png::PngDecoder::new_with_options(d, opts().png_set_strip_to_8bit(true));
            dec.decode_headers().map_err(|e| format!("png: {:?}", e))?;
            let (w, h) = dec.get_dimensions().ok_or("png: no header")?;
            if w * h > MAX_PIXELS {
                return Err(format!("image too large ({}x{})", w, h));
            }
            let out = match dec.decode().map_err(|e| format!("png: {:?}", e))? {
                zune_core::result::DecodingResult::U8(v) => v,
                zune_core::result::DecodingResult::U16(v) => v.iter().map(|x| (x >> 8) as u8).collect(),
                _ => return Err("png: unsupported sample type".into()),
            };
            let comps = dec.get_colorspace().map(|c| c.num_components()).unwrap_or(4);
            expand(&out, comps, w, h)
        }
        "gif" => gif(d),
        k => Err(format!("{} images are not supported yet", k)),
    }
}

/// Scale (area average) to at most `max_w` wide and flatten onto `bg`.
pub fn to_canvas(img: &Rgba, max_w: usize, max_h: usize, bg: u32) -> Canvas {
    let mut w = img.w.min(max_w).max(1);
    let mut h = (img.h * w / img.w.max(1)).max(1);
    if h > max_h {
        h = max_h;
        w = (img.w * h / img.h.max(1)).max(1);
    }
    scale(img, w, h, bg)
}

/// Scale to exactly `w` x `h` (capped at 4096 a side) over `bg`.
pub fn to_canvas_exact(img: &Rgba, w: usize, h: usize, bg: u32) -> Canvas {
    scale(img, w.clamp(1, 4096), h.clamp(1, 4096), bg)
}

fn scale(img: &Rgba, w: usize, h: usize, bg: u32) -> Canvas {
    let mut cv = Canvas::new(w as u32, h as u32);
    let (br, bgc, bb) = ((bg >> 16) & 0xff, (bg >> 8) & 0xff, bg & 0xff);
    for y in 0..h {
        let (sy0, sy1) = (y * img.h / h, ((y + 1) * img.h / h).max(y * img.h / h + 1));
        for x in 0..w {
            let (sx0, sx1) = (x * img.w / w, ((x + 1) * img.w / w).max(x * img.w / w + 1));
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in sy0..sy1.min(img.h) {
                let row = sy * img.w;
                for sx in sx0..sx1.min(img.w) {
                    let p = &img.px[(row + sx) * 4..(row + sx) * 4 + 4];
                    let pa = p[3] as u32;
                    r += p[0] as u32 * pa;
                    g += p[1] as u32 * pa;
                    b += p[2] as u32 * pa;
                    a += pa;
                    n += 1;
                }
            }
            let n = n.max(1);
            // average of premultiplied colour, then over the background
            let av = a / n;
            let (r, g, b) = (r / n / 255, g / n / 255, b / n / 255);
            let out = |c: u32, bgc: u32| (c + bgc * (255 - av) / 255).min(255);
            cv.px[y * w + x] = out(r, br) << 16 | out(g, bgc) << 8 | out(b, bb);
        }
    }
    cv
}

/// Shrink to at most `max_w` wide (area average, alpha kept).
pub fn shrink(img: Rgba, max_w: usize) -> Rgba {
    if img.w <= max_w {
        return img;
    }
    let w = max_w.max(1);
    let h = (img.h * w / img.w).max(1);
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        let (sy0, sy1) = (y * img.h / h, ((y + 1) * img.h / h).max(y * img.h / h + 1).min(img.h));
        for x in 0..w {
            let (sx0, sx1) = (x * img.w / w, ((x + 1) * img.w / w).max(x * img.w / w + 1).min(img.w));
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let o = (sy * img.w + sx) * 4;
                    let pa = img.px[o + 3] as u32;
                    r += img.px[o] as u32 * pa;
                    g += img.px[o + 1] as u32 * pa;
                    b += img.px[o + 2] as u32 * pa;
                    a += pa;
                    n += 1;
                }
            }
            let o = (y * w + x) * 4;
            if a > 0 {
                px[o] = (r / a) as u8;
                px[o + 1] = (g / a) as u8;
                px[o + 2] = (b / a) as u8;
            }
            px[o + 3] = (a / n.max(1)) as u8;
        }
    }
    Rgba { w, h, px }
}

// ------------------------------------------------------------------ GIF

/// First frame of a GIF (87a/89a), with transparency.
pub fn gif(d: &[u8]) -> Result<Rgba, String> {
    let rd16 = |i: usize| -> usize { d.get(i).copied().unwrap_or(0) as usize | (d.get(i + 1).copied().unwrap_or(0) as usize) << 8 };
    if d.len() < 13 {
        return Err("gif: too short".into());
    }
    let (sw, sh) = (rd16(6), rd16(8));
    if sw == 0 || sh == 0 || sw * sh > MAX_PIXELS {
        return Err("gif: bad size".into());
    }
    let flags = d[10];
    let mut i = 13;
    let mut global: Vec<[u8; 3]> = Vec::new();
    if flags & 0x80 != 0 {
        let n = 2usize << (flags & 7);
        global = (0..n).map(|k| [d.get(i + 3 * k).copied().unwrap_or(0), d.get(i + 3 * k + 1).copied().unwrap_or(0), d.get(i + 3 * k + 2).copied().unwrap_or(0)]).collect();
        i += 3 * n;
    }
    let mut transparent: Option<u8> = None;
    let mut px = vec![0u8; sw * sh * 4];
    while i < d.len() {
        match d[i] {
            0x21 => {
                // extension: graphic control holds the transparent index
                if d.get(i + 1) == Some(&0xf9) && d.get(i + 2) == Some(&4) && d.get(i + 3).map(|f| f & 1 != 0).unwrap_or(false) {
                    transparent = d.get(i + 6).copied();
                }
                i += 2;
                while i < d.len() && d[i] != 0 {
                    i += d[i] as usize + 1;
                }
                i += 1;
            }
            0x2c => {
                let (fx, fy, fw, fh) = (rd16(i + 1), rd16(i + 3), rd16(i + 5), rd16(i + 7));
                let lf = *d.get(i + 9).ok_or("gif: truncated")?;
                i += 10;
                let mut pal = global.clone();
                if lf & 0x80 != 0 {
                    let n = 2usize << (lf & 7);
                    pal = (0..n).map(|k| [d.get(i + 3 * k).copied().unwrap_or(0), d.get(i + 3 * k + 1).copied().unwrap_or(0), d.get(i + 3 * k + 2).copied().unwrap_or(0)]).collect();
                    i += 3 * n;
                }
                let min = *d.get(i).ok_or("gif: truncated")? as u32;
                i += 1;
                let mut data = Vec::new();
                while i < d.len() && d[i] != 0 {
                    let n = d[i] as usize;
                    data.extend_from_slice(&d[i + 1..(i + 1 + n).min(d.len())]);
                    i += n + 1;
                }
                let idx = lzw(&data, min, fw * fh)?;
                // interlaced frames store rows in four passes
                let rows: Vec<usize> = if lf & 0x40 != 0 { (0..fh).step_by(8).chain((4..fh).step_by(8)).chain((2..fh).step_by(4)).chain((1..fh).step_by(2)).collect() } else { (0..fh).collect() };
                for (k, &c) in idx.iter().enumerate() {
                    let (row, x) = (rows[(k / fw.max(1)).min(rows.len() - 1)], k % fw.max(1));
                    let (px_x, px_y) = (fx + x, fy + row);
                    if px_x >= sw || px_y >= sh || Some(c) == transparent {
                        continue;
                    }
                    let p = pal.get(c as usize).copied().unwrap_or([0, 0, 0]);
                    let o = (px_y * sw + px_x) * 4;
                    px[o..o + 4].copy_from_slice(&[p[0], p[1], p[2], 255]);
                }
                return Ok(Rgba { w: sw, h: sh, px });
            }
            _ => break,
        }
    }
    Err("gif: no image".into())
}

/// GIF's variable-width LZW.
fn lzw(data: &[u8], min: u32, max_out: usize) -> Result<Vec<u8>, String> {
    if !(1..=11).contains(&min) {
        return Err("gif: bad code size".into());
    }
    let clear = 1u32 << min;
    let end = clear + 1;
    // dictionary as (prefix code, last byte, first byte, length)
    let mut prefix = vec![0u16; 4096];
    let mut suffix = vec![0u8; 4096];
    let mut first = vec![0u8; 4096];
    let mut len = vec![0u16; 4096];
    for c in 0..clear {
        suffix[c as usize] = c as u8;
        first[c as usize] = c as u8;
        len[c as usize] = 1;
    }
    let mut size = min + 1;
    let mut next = end + 1;
    let mut prev: Option<u32> = None;
    let mut out = Vec::with_capacity(max_out);
    let (mut bits, mut nbits, mut pos) = (0u32, 0u32, 0usize);
    let mut tmp = [0u8; 4096];
    loop {
        while nbits < size {
            if pos >= data.len() {
                return Ok(out);
            }
            bits |= (data[pos] as u32) << nbits;
            pos += 1;
            nbits += 8;
        }
        let code = bits & ((1 << size) - 1);
        bits >>= size;
        nbits -= size;
        if code == clear {
            size = min + 1;
            next = end + 1;
            prev = None;
            continue;
        }
        if code == end || out.len() >= max_out {
            return Ok(out);
        }
        match prev {
            None => {
                if code >= next {
                    return Err("gif: bad first code".into());
                }
                emit(code, &prefix, &suffix, &len, &mut out, &mut tmp);
            }
            Some(p) => {
                let known = code < next;
                let f = if known { first[code as usize] } else { first[p as usize] };
                if next < 4096 {
                    prefix[next as usize] = p as u16;
                    suffix[next as usize] = f;
                    first[next as usize] = first[p as usize];
                    len[next as usize] = len[p as usize] + 1;
                    next += 1;
                    if next == 1 << size && size < 12 {
                        size += 1;
                    }
                }
                if !known && code != next - 1 {
                    return Err("gif: bad code".into());
                }
                emit(code, &prefix, &suffix, &len, &mut out, &mut tmp);
            }
        }
        prev = Some(code);
    }
}

fn emit(c: u32, prefix: &[u16], suffix: &[u8], len: &[u16], out: &mut Vec<u8>, tmp: &mut [u8; 4096]) {
    let n = len[c as usize] as usize;
    let mut k = c;
    for j in (0..n).rev() {
        tmp[j] = suffix[k as usize];
        k = prefix[k as usize] as u32;
    }
    out.extend_from_slice(&tmp[..n]);
}

/// Self-test: a 2x2 GIF and a 1x1 PNG.
pub fn selftest() -> Result<(), String> {
    // 2x2 GIF: red, green / blue, transparent (index 3)
    let gif_bytes: &[u8] = &[
        0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x02, 0x00, 0x02, 0x00, 0x81, 0x00, 0x00, // header, 4-colour table
        0xff, 0x00, 0x00, 0x00, 0xff, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, // palette
        0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x03, 0x00, // GCE, transparent index 3
        0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x00, // image descriptor
        0x02, 0x03, 0x44, 0x34, 0x05, 0x00, 0x3b, // LZW min 2: codes clear,0,1,2,3,end
    ];
    let g = gif(gif_bytes)?;
    let px = |i: usize| [g.px[i * 4], g.px[i * 4 + 1], g.px[i * 4 + 2], g.px[i * 4 + 3]];
    if (g.w, g.h) != (2, 2) || px(0) != [255, 0, 0, 255] || px(1) != [0, 255, 0, 255] || px(2) != [0, 0, 255, 255] || px(3)[3] != 0 {
        return Err(format!("gif decoded as {:?}", g.px));
    }
    // 1x1 opaque PNG, colour (10, 20, 30)
    let png_bytes: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xe0, 0x12, 0x91, 0x03, 0x00, 0x00, 0x68, 0x00, 0x3d, 0x54, 0x08, 0xa3, 0xf7, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    let p = decode(png_bytes)?;
    if (p.w, p.h) != (1, 1) || p.px != [10, 20, 30, 255] {
        return Err(format!("png decoded as {:?}", p.px));
    }
    let c = to_canvas(&g, 1, 1, 0);
    if c.w != 1 || c.h != 1 {
        return Err("scaling".into());
    }
    Ok(())
}
