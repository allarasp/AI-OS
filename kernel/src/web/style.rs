//! Computed style: the cascade (UA sheet, page sheets, style attributes,
//! !important), inheritance, custom properties (var()), shorthands and
//! value parsing (lengths incl. calc(), colours incl. rgb()/hsl()/#hex/names).

use super::css::{self, Decl, Media, Sheet};
use super::dom::{Dom, NodeId};
use crate::gfx::font::Family;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

/// A length: auto, or px + percent of the reference (covers calc(100% - 2em)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Len {
    pub auto: bool,
    pub px: f32,
    pub pct: f32,
}

impl Len {
    pub const AUTO: Len = Len { auto: true, px: 0.0, pct: 0.0 };
    pub const ZERO: Len = Len { auto: false, px: 0.0, pct: 0.0 };
    pub fn px(v: f32) -> Len {
        Len { auto: false, px: v, pct: 0.0 }
    }
    /// Resolve against a reference length; auto gives `dflt`.
    pub fn get(&self, reference: f32, dflt: f32) -> f32 {
        if self.auto {
            dflt
        } else {
            self.px + self.pct * reference / 100.0
        }
    }
    pub fn add(self, o: Len) -> Len {
        Len { auto: false, px: self.px + o.px, pct: self.pct + o.pct }
    }

    pub fn is_pct(&self) -> bool {
        !self.auto && self.pct != 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Display {
    None,
    Block,
    Inline,
    InlineBlock,
    Flex,
    InlineFlex,
    Grid,
    ListItem,
    Table,
    TableRowGroup,
    TableRow,
    TableCell,
    TableCaption,
    Contents,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Float {
    None,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Start,
    End,
    Center,
    Stretch,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
    Baseline,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WhiteSpace {
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
}

/// 0xAARRGGBB
pub type Rgba = u32;
pub const TRANSPARENT: Rgba = 0;

#[derive(Clone, Debug)]
pub struct Style {
    pub display: Display,
    pub position: Position,
    pub float: Float,
    pub clear: bool,
    pub inset: [Len; 4], // top right bottom left
    pub width: Len,
    pub height: Len,
    pub min_width: Len,
    pub min_height: Len,
    pub max_width: Len,
    pub max_height: Len,
    pub margin: [Len; 4],
    pub padding: [Len; 4],
    pub border_w: [f32; 4],
    pub border_c: [Rgba; 4],
    pub radius: f32,
    pub border_box: bool,
    pub color: Rgba,
    pub bg: Rgba,
    pub bg_image: Option<String>,
    /// mask-image: the box's background shows through this image's alpha
    pub mask_image: Option<String>,
    pub family: Family,
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    /// None = normal; Some(px)
    pub line_height: Option<f32>,
    pub text_align: u8, // 0 left 1 center 2 right 3 justify 4 -webkit-center (also centres blocks)
    pub underline: bool,
    pub strike: bool,
    pub upper: u8, // 0 none 1 upper 2 lower 3 capitalize
    pub white_space: WhiteSpace,
    pub hidden: bool,
    pub opacity: f32,
    pub clip: bool,
    pub list_style: u8, // 0 none 1 disc 2 decimal 3 circle 4 square
    pub flex_row: bool,
    pub flex_reverse: bool,
    pub flex_wrap: bool,
    pub justify: Align,
    pub align_items: Align,
    pub align_self: Option<Align>,
    pub grow: f32,
    pub shrink: f32,
    pub basis: Len,
    pub gap_row: f32,
    pub gap_col: f32,
    pub order: i32,
    pub vmiddle: bool,
    /// grid container definition (display: grid)
    pub grid: Option<Arc<GridDef>>,
    /// placement of a grid item
    pub grid_at: Option<Arc<GridAt>>,
    pub content: Option<String>,
    pub z: i32,
    /// transform: translate(x, y) (percentages of the box's own size)
    pub translate: Option<(Len, Len)>,
    pub vars: Arc<BTreeMap<String, String>>,
}

impl Style {
    pub fn initial() -> Style {
        Style {
            display: Display::Inline,
            position: Position::Static,
            float: Float::None,
            clear: false,
            inset: [Len::AUTO; 4],
            width: Len::AUTO,
            height: Len::AUTO,
            min_width: Len::ZERO,
            min_height: Len::ZERO,
            max_width: Len::AUTO,
            max_height: Len::AUTO,
            margin: [Len::ZERO; 4],
            padding: [Len::ZERO; 4],
            border_w: [0.0; 4],
            border_c: [0xff00_0000; 4],
            radius: 0.0,
            border_box: false,
            color: 0xff20_2124,
            bg: TRANSPARENT,
            bg_image: None,
            mask_image: None,
            family: Family::Sans,
            font_size: 16.0,
            bold: false,
            italic: false,
            line_height: None,
            text_align: 0,
            underline: false,
            strike: false,
            upper: 0,
            white_space: WhiteSpace::Normal,
            hidden: false,
            opacity: 1.0,
            clip: false,
            list_style: 1,
            flex_row: true,
            flex_reverse: false,
            flex_wrap: false,
            justify: Align::Start,
            align_items: Align::Stretch,
            align_self: None,
            grow: 0.0,
            shrink: 1.0,
            basis: Len::AUTO,
            gap_row: 0.0,
            gap_col: 0.0,
            order: 0,
            vmiddle: false,
            grid: None,
            grid_at: None,
            content: None,
            z: 0,
            translate: None,
            vars: Arc::new(BTreeMap::new()),
        }
    }

    /// The inherited part of `self` as a child's starting style.
    pub fn inherit(&self) -> Style {
        let mut s = Style::initial();
        s.color = self.color;
        s.family = self.family;
        s.font_size = self.font_size;
        s.bold = self.bold;
        s.italic = self.italic;
        s.line_height = self.line_height;
        s.text_align = self.text_align;
        s.upper = self.upper;
        s.white_space = self.white_space;
        s.hidden = self.hidden;
        s.list_style = self.list_style;
        s.vars = self.vars.clone();
        s
    }
}

/// The browser's default styles (from the HTML spec's rendering section).
/// Extra UA rules for documents without a doctype (quirks mode).
pub const QUIRKS_CSS: &str = "table { text-align: start; white-space: normal; line-height: normal; font-weight: normal; font-size: medium; font-style: normal } img { vertical-align: bottom }";

pub const UA_CSS: &str = "
html, address, blockquote, body, center, dialog, div, figure, figcaption, footer, form, header, hr, legend, listing, main, p, plaintext, pre, search, xmp, article, aside, h1, h2, h3, h4, h5, h6, hgroup, nav, section, dl, dt, dd, ol, ul, menu, dir, details, summary, fieldset, optgroup, address { display: block }
head, script, style, link, meta, title, template, noscript, datalist, param, area, base, [hidden], input[type=hidden], dialog:not([open]), source, track, map, colgroup, col, iframe, object, embed, canvas, audio:not([controls]) { display: none }
body { margin: 8px; line-height: normal }
p, blockquote, figure, dl, ul, ol, menu, pre, fieldset { margin-top: 1em; margin-bottom: 1em }
blockquote, figure { margin-left: 40px; margin-right: 40px }
dd { margin-left: 40px }
h1 { font-size: 2em; margin: 0.67em 0; font-weight: bold }
h2 { font-size: 1.5em; margin: 0.83em 0; font-weight: bold }
h3 { font-size: 1.17em; margin: 1em 0; font-weight: bold }
h4 { margin: 1.33em 0; font-weight: bold }
h5 { font-size: 0.83em; margin: 1.67em 0; font-weight: bold }
h6 { font-size: 0.67em; margin: 2.33em 0; font-weight: bold }
ul, ol, menu, dir { padding-left: 40px }
ul ul, ol ul, ul ol, ol ol { margin-top: 0; margin-bottom: 0 }
ol { list-style-type: decimal }
ul ul, ol ul { list-style-type: circle }
li { display: list-item }
table { display: table; border-spacing: 2px }
thead, tbody, tfoot { display: table-row-group }
tr { display: table-row }
td, th { display: table-cell; padding: 1px; vertical-align: middle }
th { font-weight: bold; text-align: center }
caption { display: table-caption; text-align: center }
b, strong, th { font-weight: bold }
i, cite, em, var, dfn, address { font-style: italic }
pre, code, kbd, samp, tt, xmp, plaintext, listing { font-family: monospace }
pre, xmp, plaintext, listing { white-space: pre }
code, kbd, samp, tt { font-size: 0.9em }
small { font-size: 0.83em }
big { font-size: 1.17em }
sub, sup { font-size: 0.83em }
a:link { color: #1a0dab; text-decoration: underline }
u, ins { text-decoration: underline }
s, strike, del { text-decoration: line-through }
mark { background-color: #ff0; color: #000 }
hr { border: 1px solid #ccc; margin: 0.5em 0 }
center { text-align: -webkit-center }
img, video, input, button, select, textarea, svg, progress, meter { display: inline-block }
button, input, select, textarea { font-size: 13.33px; padding: 2px 6px; border: 1px solid #767676; background-color: #fff; color: #000 }
button, input[type=submit], input[type=button], input[type=reset] { background-color: #efefef; border-radius: 3px }
textarea { white-space: pre-wrap }
summary { display: block; font-weight: bold }
";

// ------------------------------------------------------------- values

fn named_color(n: &str) -> Option<u32> {
    Some(match n {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "orange" => 0xffa500,
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "maroon" => 0x800000,
        "purple" => 0x800080,
        "fuchsia" | "magenta" => 0xff00ff,
        "lime" => 0x00ff00,
        "olive" => 0x808000,
        "navy" => 0x000080,
        "teal" => 0x008080,
        "aqua" | "cyan" => 0x00ffff,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "dimgray" | "dimgrey" => 0x696969,
        "gainsboro" => 0xdcdcdc,
        "whitesmoke" => 0xf5f5f5,
        "darkblue" => 0x00008b,
        "darkred" => 0x8b0000,
        "darkgreen" => 0x006400,
        "lightblue" => 0xadd8e6,
        "skyblue" => 0x87ceeb,
        "steelblue" => 0x4682b4,
        "royalblue" => 0x4169e1,
        "dodgerblue" => 0x1e90ff,
        "cornflowerblue" => 0x6495ed,
        "lightgreen" => 0x90ee90,
        "pink" => 0xffc0cb,
        "gold" => 0xffd700,
        "brown" => 0xa52a2a,
        "beige" => 0xf5f5dc,
        "ivory" => 0xfffff0,
        "crimson" => 0xdc143c,
        "tomato" => 0xff6347,
        "coral" => 0xff7f50,
        "salmon" => 0xfa8072,
        "indigo" => 0x4b0082,
        "violet" => 0xee82ee,
        "tan" => 0xd2b48c,
        "khaki" => 0xf0e68c,
        "lightyellow" => 0xffffe0,
        "aliceblue" => 0xf0f8ff,
        "ghostwhite" => 0xf8f8ff,
        "snow" => 0xfffafa,
        "linen" => 0xfaf0e6,
        "slategray" | "slategrey" => 0x708090,
        "darkslategray" | "darkslategrey" => 0x2f4f4f,
        "lightslategray" => 0x778899,
        "midnightblue" => 0x191970,
        "seagreen" => 0x2e8b57,
        "forestgreen" => 0x228b22,
        "firebrick" => 0xb22222,
        "darkorange" => 0xff8c00,
        "orangered" => 0xff4500,
        "chocolate" => 0xd2691e,
        "rebeccapurple" => 0x663399,
        _ => return None,
    })
}

fn num(s: &str) -> Option<f32> {
    s.trim().parse::<f32>().ok()
}

fn pct_or_num(s: &str, scale: f32) -> Option<f32> {
    let s = s.trim();
    if let Some(p) = s.strip_suffix('%') {
        Some(num(p)? * scale / 100.0)
    } else {
        num(s)
    }
}

fn hsl(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    // h mod 360 without fmod (no libm in the kernel)
    let turns = h / 360.0;
    let whole = turns as i32 as f32;
    let h = turns - whole + if turns < whole { 1.0 } else { 0.0 };
    if s == 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |t: f32| {
        let t = if t < 0.0 { t + 1.0 } else if t > 1.0 { t - 1.0 } else { t };
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

pub fn color(v: &str, current: Rgba) -> Option<Rgba> {
    let v = v.trim().to_ascii_lowercase();
    if v == "transparent" {
        return Some(TRANSPARENT);
    }
    if v == "currentcolor" {
        return Some(current);
    }
    if let Some(inner) = v.strip_prefix("light-dark(").and_then(|r| r.strip_suffix(')')) {
        // the light scheme: the first argument (commas inside rgb() skipped)
        let mut depth = 0;
        for (i, c) in inner.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 0 => return color(&inner[..i], current),
                _ => {}
            }
        }
        return None;
    }
    if let Some(h) = v.strip_prefix('#') {
        let x = |s: &str| u32::from_str_radix(s, 16).ok();
        let d = |c: &str| x(c).map(|n| n * 17);
        return match h.len() {
            3 => Some(0xff00_0000 | d(&h[0..1])? << 16 | d(&h[1..2])? << 8 | d(&h[2..3])?),
            4 => Some(d(&h[3..4])? << 24 | d(&h[0..1])? << 16 | d(&h[1..2])? << 8 | d(&h[2..3])?),
            6 => Some(0xff00_0000 | x(h)?),
            8 => Some(x(&h[6..8])? << 24 | x(&h[0..6])?),
            _ => None,
        };
    }
    if let Some(n) = named_color(&v) {
        return Some(0xff00_0000 | n);
    }
    let (f, args) = v.split_once('(')?;
    let args = args.trim_end_matches(')');
    let parts: Vec<&str> = args.split(|c| c == ',' || c == ' ' || c == '/').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if parts.len() < 3 {
        return None;
    }
    let alpha = parts.get(3).and_then(|a| pct_or_num(a, 1.0)).unwrap_or(1.0).clamp(0.0, 1.0);
    let (r, g, b) = match f {
        "rgb" | "rgba" => (pct_or_num(parts[0], 255.0)?, pct_or_num(parts[1], 255.0)?, pct_or_num(parts[2], 255.0)?),
        "hsl" | "hsla" => {
            let h = num(parts[0].trim_end_matches("deg"))?;
            let (r, g, b) = hsl(h, pct_or_num(parts[1], 1.0)?.min(1.0), pct_or_num(parts[2], 1.0)?.min(1.0));
            (r * 255.0, g * 255.0, b * 255.0)
        }
        _ => return None,
    };
    let c = |x: f32| (x.clamp(0.0, 255.0) + 0.5) as u32;
    Some(((alpha * 255.0 + 0.5) as u32) << 24 | c(r) << 16 | c(g) << 8 | c(b))
}

/// Context for resolving relative units.
#[derive(Clone, Copy)]
pub struct Units {
    pub em: f32,
    pub rem: f32,
    pub vw: f32,
    pub vh: f32,
}

/// One length token: "12px", "50%", "1.5em", "0".
fn len_token(t: &str, u: Units) -> Option<Len> {
    let t = t.trim();
    if t == "auto" {
        return Some(Len::AUTO);
    }
    if t == "0" {
        return Some(Len::ZERO);
    }
    let split = t.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(t.len());
    let n: f32 = t[..split].parse().ok()?;
    let unit = &t[split..];
    let px = match unit {
        "px" | "" => n,
        "%" => return Some(Len { auto: false, px: 0.0, pct: n }),
        "em" => n * u.em,
        "rem" => n * u.rem,
        "ex" | "ch" => n * u.em * 0.5,
        "vw" | "svw" | "lvw" | "dvw" => n * u.vw / 100.0,
        "vh" | "svh" | "lvh" | "dvh" => n * u.vh / 100.0,
        "vmin" => n * u.vw.min(u.vh) / 100.0,
        "vmax" => n * u.vw.max(u.vh) / 100.0,
        "pt" => n * 4.0 / 3.0,
        "pc" => n * 16.0,
        "in" => n * 96.0,
        "cm" => n * 96.0 / 2.54,
        "mm" => n * 96.0 / 25.4,
        "q" => n * 96.0 / 101.6,
        _ => return None,
    };
    Some(Len::px(px))
}

/// calc()/min()/max()/clamp() over px + % (min/max of mixed % resolve
/// conservatively by px only when percentages differ).
fn calc(expr: &str, u: Units) -> Option<Len> {
    let e = expr.trim();
    // tokens: numbers with units, + - * / and parentheses
    let toks = tokenize_calc(e);
    let mut pos = 0;
    let v = calc_sum(&toks, &mut pos, u)?;
    Some(v)
}

#[derive(Debug, Clone)]
enum CT {
    Val(String),
    Op(char),
    Open,
    Close,
    Func(String),
    Comma,
}

fn tokenize_calc(s: &str) -> Vec<CT> {
    let b = s.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'(' {
            v.push(CT::Open);
            i += 1;
        } else if c == b')' {
            v.push(CT::Close);
            i += 1;
        } else if c == b',' {
            v.push(CT::Comma);
            i += 1;
        } else if (c == b'+' || c == b'-') && !(i + 1 < b.len() && (b[i + 1].is_ascii_digit() || b[i + 1] == b'.') && matches!(v.last(), None | Some(CT::Op(_)) | Some(CT::Open) | Some(CT::Comma) | Some(CT::Func(_)))) {
            v.push(CT::Op(c as char));
            i += 1;
        } else if c == b'*' || c == b'/' {
            v.push(CT::Op(c as char));
            i += 1;
        } else {
            let st = i;
            i += 1;
            while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'(' | b')' | b',' | b'*' | b'/') && !((b[i] == b'+' || b[i] == b'-') && b[i - 1] != b'e') {
                i += 1;
            }
            let w = &s[st..i];
            if i < b.len() && b[i] == b'(' {
                v.push(CT::Func(w.to_ascii_lowercase()));
                i += 1;
            } else {
                v.push(CT::Val(w.to_string()));
            }
        }
    }
    v
}

fn lin_add(a: Len, b: Len, sign: f32) -> Len {
    Len { auto: false, px: a.px + sign * b.px, pct: a.pct + sign * b.pct }
}

fn calc_sum(t: &[CT], p: &mut usize, u: Units) -> Option<Len> {
    let mut acc = calc_prod(t, p, u)?;
    while let Some(CT::Op(o)) = t.get(*p) {
        if *o != '+' && *o != '-' {
            break;
        }
        let sign = if *o == '+' { 1.0 } else { -1.0 };
        *p += 1;
        let r = calc_prod(t, p, u)?;
        acc = lin_add(acc, r, sign);
    }
    Some(acc)
}

fn calc_prod(t: &[CT], p: &mut usize, u: Units) -> Option<Len> {
    let mut acc = calc_atom(t, p, u)?;
    while let Some(CT::Op(o)) = t.get(*p) {
        if *o != '*' && *o != '/' {
            break;
        }
        let o = *o;
        *p += 1;
        let r = calc_atom(t, p, u)?;
        // one side must be a plain number (stored as px with no unit)
        if o == '*' {
            if r.pct == 0.0 && is_plain(t, *p - 1) {
                acc = Len { auto: false, px: acc.px * r.px, pct: acc.pct * r.px };
            } else {
                acc = Len { auto: false, px: r.px * acc.px, pct: r.pct * acc.px };
            }
        } else if r.px != 0.0 {
            acc = Len { auto: false, px: acc.px / r.px, pct: acc.pct / r.px };
        }
    }
    Some(acc)
}

fn is_plain(t: &[CT], i: usize) -> bool {
    matches!(t.get(i), Some(CT::Val(v)) if v.parse::<f32>().is_ok())
}

fn calc_atom(t: &[CT], p: &mut usize, u: Units) -> Option<Len> {
    match t.get(*p)?.clone() {
        CT::Open => {
            *p += 1;
            let v = calc_sum(t, p, u)?;
            if let Some(CT::Close) = t.get(*p) {
                *p += 1;
            }
            Some(v)
        }
        CT::Func(f) => {
            *p += 1;
            let mut args = alloc::vec![calc_sum(t, p, u)?];
            while let Some(CT::Comma) = t.get(*p) {
                *p += 1;
                args.push(calc_sum(t, p, u)?);
            }
            if let Some(CT::Close) = t.get(*p) {
                *p += 1;
            }
            // percentages are resolved against a typical 1000 px container
            // when min/max have to choose between mixed terms
            let est = |l: &Len| l.px + l.pct * 10.0;
            let pick = |want_min: bool, a: &[Len]| -> Len { *a.iter().reduce(|x, y| if (est(x) <= est(y)) == want_min { x } else { y }).unwrap() };
            Some(match f.as_str() {
                "calc" | "-webkit-calc" => args[0],
                "min" => pick(true, &args),
                "max" => pick(false, &args),
                "clamp" if args.len() == 3 => {
                    let v = pick(false, &[args[0], args[1]]);
                    pick(true, &[v, args[2]])
                }
                _ => args[0],
            })
        }
        CT::Val(v) => {
            *p += 1;
            if let Ok(n) = v.parse::<f32>() {
                return Some(Len::px(n));
            }
            len_token(&v, u)
        }
        _ => None,
    }
}

pub fn length(v: &str, u: Units) -> Option<Len> {
    let v = v.trim();
    if v.contains('(') {
        return calc(v, u);
    }
    len_token(v, u)
}

/// Replace var(--x, fallback) recursively.
pub fn subst_vars(v: &str, vars: &BTreeMap<String, String>, depth: u32) -> String {
    if !v.contains("var(") || depth > 8 {
        return v.to_string();
    }
    let mut out = String::new();
    let mut rest = v;
    while let Some(i) = rest.find("var(") {
        out.push_str(&rest[..i]);
        let b = rest.as_bytes();
        let (mut d, mut k) = (0, i + 3);
        while k < b.len() {
            if b[k] == b'(' {
                d += 1;
            } else if b[k] == b')' {
                d -= 1;
                if d == 0 {
                    break;
                }
            }
            k += 1;
        }
        let inner = &rest[i + 4..k.min(rest.len())];
        let (name, fb) = match css::split_top(inner, b',').as_slice() {
            [n] => (n.trim(), None),
            [n, ..] => (n.trim(), Some(inner[n.len() + 1..].trim())),
            [] => ("", None),
        };
        let val = vars.get(name).map(|s| s.as_str()).or(fb).unwrap_or("");
        out.push_str(&subst_vars(val, vars, depth + 1));
        rest = &rest[(k + 1).min(rest.len())..];
    }
    out.push_str(rest);
    out
}

fn four<T: Copy>(vals: &[T]) -> Option<[T; 4]> {
    Some(match vals.len() {
        1 => [vals[0]; 4],
        2 => [vals[0], vals[1], vals[0], vals[1]],
        3 => [vals[0], vals[1], vals[2], vals[1]],
        4 => [vals[0], vals[1], vals[2], vals[3]],
        _ => return None,
    })
}

fn words(v: &str) -> Vec<&str> {
    css::split_top(v, b' ').into_iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect()
}

fn border_width(t: &str, u: Units) -> Option<f32> {
    match t {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => length(t, u).filter(|l| !l.auto && l.pct == 0.0).map(|l| l.px),
    }
}

fn align(v: &str) -> Option<Align> {
    Some(match v.trim().trim_start_matches("safe ").trim_start_matches("unsafe ") {
        "flex-start" | "start" | "left" | "self-start" | "normal" | "top" => Align::Start,
        "flex-end" | "end" | "right" | "self-end" | "bottom" => Align::End,
        "center" => Align::Center,
        "stretch" => Align::Stretch,
        "space-between" => Align::SpaceBetween,
        "space-around" => Align::SpaceAround,
        "space-evenly" => Align::SpaceEvenly,
        "baseline" | "first baseline" | "last baseline" => Align::Baseline,
        _ => return None,
    })
}

fn url_of(v: &str) -> Option<String> {
    let i = v.find("url(")?;
    let r = &v[i + 4..];
    let e = r.find(')')?;
    let u = r[..e].trim().trim_matches(|c| c == '"' || c == '\'');
    if u.is_empty() || u.starts_with("data:") {
        None
    } else {
        Some(u.to_string())
    }
}

/// Apply one declaration (after var() substitution) to `s`.
fn apply(s: &mut Style, name: &str, v: &str, parent: &Style, u: Units) {
    let v = v.trim();
    let lv = v.to_ascii_lowercase();
    if lv == "inherit" {
        inherit_prop(s, name, parent);
        return;
    }
    if lv == "initial" || lv == "unset" || lv == "revert" || lv == "revert-layer" {
        if lv == "unset" || lv == "revert" {
            inherit_prop(s, name, parent);
        }
        return;
    }
    let lenv = || length(&lv, u);
    match name {
        "display" => {
            s.display = match lv.split_whitespace().last().unwrap_or("") {
                "none" => Display::None,
                "block" | "flow-root" | "flow" => {
                    if lv.starts_with("inline") {
                        Display::InlineBlock
                    } else {
                        Display::Block
                    }
                }
                "inline" => Display::Inline,
                "inline-block" => Display::InlineBlock,
                "flex" | "-webkit-box" | "-webkit-flex" | "-ms-flexbox" => {
                    if lv.starts_with("inline") {
                        Display::InlineFlex
                    } else {
                        Display::Flex
                    }
                }
                "inline-flex" | "-webkit-inline-box" | "-webkit-inline-flex" => Display::InlineFlex,
                "grid" | "-ms-grid" => {
                    if lv.starts_with("inline") {
                        Display::InlineBlock
                    } else {
                        Display::Grid
                    }
                }
                "inline-grid" => Display::InlineBlock,
                "list-item" => Display::ListItem,
                "table" | "inline-table" => Display::Table,
                "table-row-group" | "table-header-group" | "table-footer-group" => Display::TableRowGroup,
                "table-row" => Display::TableRow,
                "table-cell" => Display::TableCell,
                "table-caption" => Display::TableCaption,
                "contents" => Display::Contents,
                "table-column" | "table-column-group" => Display::None,
                _ => s.display,
            }
        }
        "position" => {
            s.position = match lv.as_str() {
                "relative" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                "sticky" | "-webkit-sticky" => Position::Sticky,
                _ => Position::Static,
            }
        }
        "float" => {
            s.float = match lv.as_str() {
                "left" | "inline-start" => Float::Left,
                "right" | "inline-end" => Float::Right,
                _ => Float::None,
            }
        }
        "clear" => s.clear = lv != "none",
        "top" | "right" | "bottom" | "left" => {
            if let Some(l) = lenv() {
                let i = ["top", "right", "bottom", "left"].iter().position(|x| *x == name).unwrap();
                s.inset[i] = l;
            }
        }
        "inset" => {
            let w: Vec<Len> = words(&lv).iter().filter_map(|t| length(t, u)).collect();
            if let Some(f) = four(&w) {
                s.inset = f;
            }
        }
        "width" | "inline-size" => s.width = lenv().unwrap_or(s.width),
        "height" | "block-size" => s.height = lenv().unwrap_or(s.height),
        "min-width" | "min-inline-size" => s.min_width = lenv().map(|l| if l.auto { Len::ZERO } else { l }).unwrap_or(s.min_width),
        "min-height" | "min-block-size" => s.min_height = lenv().map(|l| if l.auto { Len::ZERO } else { l }).unwrap_or(s.min_height),
        "max-width" | "max-inline-size" => s.max_width = if lv == "none" { Len::AUTO } else { lenv().unwrap_or(s.max_width) },
        "max-height" | "max-block-size" => s.max_height = if lv == "none" { Len::AUTO } else { lenv().unwrap_or(s.max_height) },
        "margin" | "padding" => {
            let w: Vec<Len> = words(&lv).iter().filter_map(|t| length(t, u)).collect();
            if let Some(f) = four(&w) {
                if name == "margin" {
                    s.margin = f;
                } else {
                    s.padding = f.map(|l| if l.auto { Len::ZERO } else { l });
                }
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left" | "margin-block-start" | "margin-block-end" | "margin-inline-start" | "margin-inline-end" | "padding-block-start" | "padding-block-end" | "padding-inline-start" | "padding-inline-end" => {
            let side = if name.ends_with("top") || name.ends_with("block-start") {
                0
            } else if name.ends_with("right") || name.ends_with("inline-end") {
                1
            } else if name.ends_with("bottom") || name.ends_with("block-end") {
                2
            } else {
                3
            };
            if let Some(l) = lenv() {
                if name.starts_with("margin") {
                    s.margin[side] = l;
                } else {
                    s.padding[side] = if l.auto { Len::ZERO } else { l };
                }
            }
        }
        "margin-block" | "margin-inline" | "padding-block" | "padding-inline" => {
            let w: Vec<Len> = words(&lv).iter().filter_map(|t| length(t, u)).collect();
            if let Some(&a) = w.first() {
                let b = *w.get(1).unwrap_or(&a);
                let (i, j) = if name.ends_with("block") { (0, 2) } else { (3, 1) };
                let arr = if name.starts_with("margin") { &mut s.margin } else { &mut s.padding };
                arr[i] = a;
                arr[j] = b;
            }
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" | "border-block" | "border-inline" | "border-block-start" | "border-block-end" | "border-inline-start" | "border-inline-end" => {
            let sides: &[usize] = match name {
                "border-top" | "border-block-start" => &[0],
                "border-right" | "border-inline-end" => &[1],
                "border-bottom" | "border-block-end" => &[2],
                "border-left" | "border-inline-start" => &[3],
                "border-block" => &[0, 2],
                "border-inline" => &[1, 3],
                _ => &[0, 1, 2, 3],
            };
            let (mut w, mut c, mut none) = (3.0, s.color, false);
            for t in words(&lv) {
                if t == "none" || t == "hidden" {
                    none = true;
                } else if let Some(x) = border_width(t, u) {
                    w = x;
                } else if let Some(x) = color(t, s.color) {
                    c = x;
                }
            }
            for &i in sides {
                s.border_w[i] = if none { 0.0 } else { w };
                s.border_c[i] = c;
            }
        }
        "border-width" => {
            let w: Vec<f32> = words(&lv).iter().filter_map(|t| border_width(t, u)).collect();
            if let Some(f) = four(&w) {
                s.border_w = f;
            }
        }
        "border-color" => {
            let w: Vec<Rgba> = words(&lv).iter().filter_map(|t| color(t, s.color)).collect();
            if let Some(f) = four(&w) {
                s.border_c = f;
            }
        }
        "border-style" => {
            let w: Vec<bool> = words(&lv).iter().map(|t| *t == "none" || *t == "hidden").collect();
            if let Some(f) = four(&w) {
                for i in 0..4 {
                    if f[i] {
                        s.border_w[i] = 0.0;
                    } else if s.border_w[i] == 0.0 {
                        s.border_w[i] = 3.0;
                    }
                }
            }
        }
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
            let i = ["top", "right", "bottom", "left"].iter().position(|x| name.contains(x)).unwrap();
            if let Some(w) = border_width(&lv, u) {
                s.border_w[i] = w;
            }
        }
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            let i = ["top", "right", "bottom", "left"].iter().position(|x| name.contains(x)).unwrap();
            if let Some(c) = color(&lv, s.color) {
                s.border_c[i] = c;
            }
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            let i = ["top", "right", "bottom", "left"].iter().position(|x| name.contains(x)).unwrap();
            if lv == "none" || lv == "hidden" {
                s.border_w[i] = 0.0;
            } else if s.border_w[i] == 0.0 {
                s.border_w[i] = 3.0;
            }
        }
        "border-radius" => {
            if let Some(l) = words(&lv).first().and_then(|t| length(t.split('/').next().unwrap_or(""), u)) {
                s.radius = if l.pct >= 50.0 { 9999.0 } else { l.get(0.0, 0.0) };
            }
        }
        "box-sizing" => s.border_box = lv == "border-box",
        "color" => s.color = color(&lv, parent.color).unwrap_or(s.color),
        "background-color" => s.bg = color(&lv, s.color).unwrap_or(s.bg),
        "background" => {
            if lv == "none" {
                s.bg = TRANSPARENT;
                s.bg_image = None;
                return;
            }
            s.bg_image = url_of(v);
            // the colour is the last layer's colour token
            let last = css::split_top(&lv, b',').last().copied().unwrap_or("");
            s.bg = TRANSPARENT;
            for t in words(last) {
                if let Some(c) = color(t, s.color) {
                    s.bg = c;
                }
            }
            if s.bg == TRANSPARENT && lv.contains("gradient(") {
                s.bg = gradient_color(&lv, s.color);
            }
        }
        "mask-image" | "-webkit-mask-image" | "mask" | "-webkit-mask" => {
            s.mask_image = if lv == "none" { None } else { url_of(v) };
        }
        "background-image" => {
            s.bg_image = url_of(v);
            if s.bg_image.is_none() && lv.contains("gradient(") && s.bg == TRANSPARENT {
                s.bg = gradient_color(&lv, s.color);
            }
        }
        "font-size" => {
            s.font_size = match lv.as_str() {
                "xx-small" => 9.0,
                "x-small" => 10.0,
                "small" => 13.0,
                "medium" => 16.0,
                "large" => 18.0,
                "x-large" => 24.0,
                "xx-large" => 32.0,
                "xxx-large" => 48.0,
                "smaller" => parent.font_size / 1.2,
                "larger" => parent.font_size * 1.2,
                _ => {
                    // em and % refer to the parent's font size here
                    let pu = Units { em: parent.font_size, ..u };
                    match length(&lv, pu) {
                        Some(l) if !l.auto => l.px + l.pct * parent.font_size / 100.0,
                        _ => s.font_size,
                    }
                }
            }
            .clamp(1.0, 200.0)
        }
        "font-weight" => {
            s.bold = match lv.as_str() {
                "bold" | "bolder" => true,
                "normal" | "lighter" => false,
                n => n.parse::<u32>().map(|w| w >= 600).unwrap_or(s.bold),
            }
        }
        "font-style" => s.italic = lv.starts_with("italic") || lv.starts_with("oblique"),
        "font-family" => s.family = family(&lv),
        "font" => {
            // [style] [weight] size[/line-height] family
            let ws = words(&lv);
            for (k, t) in ws.iter().enumerate() {
                if *t == "italic" || *t == "oblique" {
                    s.italic = true;
                } else if *t == "bold" || t.parse::<u32>().map(|w| w >= 600).unwrap_or(false) {
                    s.bold = true;
                } else if t.chars().next().map(|c| c.is_ascii_digit() || c == '.').unwrap_or(false) || t.contains("px") || t.contains("em") {
                    let (sz, lh) = t.split_once('/').unwrap_or((t, ""));
                    let pu = Units { em: parent.font_size, ..u };
                    if let Some(l) = length(sz, pu) {
                        if !l.auto {
                            s.font_size = (l.px + l.pct * parent.font_size / 100.0).clamp(1.0, 200.0);
                        }
                    }
                    if !lh.is_empty() {
                        apply(s, "line-height", lh, parent, u);
                    }
                    s.family = family(&ws[k + 1..].join(" "));
                    break;
                }
            }
        }
        "line-height" => {
            s.line_height = match lv.as_str() {
                "normal" => None,
                _ => {
                    if let Ok(n) = lv.parse::<f32>() {
                        Some(n * s.font_size)
                    } else {
                        let eu = Units { em: s.font_size, ..u };
                        length(&lv, eu).map(|l| l.px + l.pct * s.font_size / 100.0)
                    }
                }
            }
        }
        "text-align" => {
            s.text_align = match lv.as_str() {
                "center" => 1,
                "-webkit-center" | "-moz-center" => 4,
                "right" | "end" | "-webkit-right" => 2,
                "justify" => 3,
                _ => 0,
            }
        }
        "text-decoration" | "text-decoration-line" => {
            s.underline = lv.contains("underline");
            s.strike = lv.contains("line-through");
        }
        "text-transform" => {
            s.upper = match lv.as_str() {
                "uppercase" => 1,
                "lowercase" => 2,
                "capitalize" => 3,
                _ => 0,
            }
        }
        "white-space" | "white-space-collapse" => {
            s.white_space = match lv.as_str() {
                "nowrap" => WhiteSpace::NoWrap,
                "pre" => WhiteSpace::Pre,
                "pre-wrap" | "break-spaces" | "preserve" => WhiteSpace::PreWrap,
                "pre-line" | "preserve-breaks" => WhiteSpace::PreLine,
                _ => WhiteSpace::Normal,
            }
        }
        "text-wrap" | "text-wrap-mode" => {
            if lv == "nowrap" {
                s.white_space = WhiteSpace::NoWrap;
            }
        }
        "visibility" => s.hidden = lv == "hidden" || lv == "collapse",
        "opacity" => s.opacity = pct_or_num(&lv, 1.0).unwrap_or(1.0).clamp(0.0, 1.0),
        "overflow" | "overflow-x" | "overflow-y" => {
            if name == "overflow" || name == "overflow-y" {
                s.clip = lv.split_whitespace().any(|w| w != "visible");
            }
        }
        "list-style" | "list-style-type" => {
            for t in words(&lv) {
                s.list_style = match t {
                    "none" => 0,
                    "disc" => 1,
                    "decimal" | "decimal-leading-zero" | "lower-alpha" | "upper-alpha" | "lower-roman" | "upper-roman" | "lower-latin" | "upper-latin" => 2,
                    "circle" => 3,
                    "square" => 4,
                    _ => continue,
                };
            }
        }
        "flex-direction" => {
            s.flex_row = lv.starts_with("row");
            s.flex_reverse = lv.ends_with("reverse");
        }
        "flex-wrap" => s.flex_wrap = lv.starts_with("wrap"),
        "flex-flow" => {
            for t in words(&lv) {
                if t.starts_with("row") || t.starts_with("column") {
                    apply(s, "flex-direction", t, parent, u);
                } else {
                    apply(s, "flex-wrap", t, parent, u);
                }
            }
        }
        "justify-content" => s.justify = align(&lv).unwrap_or(s.justify),
        "align-items" => s.align_items = align(&lv).map(|a| if lv == "normal" { Align::Stretch } else { a }).unwrap_or(s.align_items),
        "align-self" => s.align_self = if lv == "auto" { None } else { align(&lv) },
        "place-items" => {
            if let Some(a) = words(&lv).first().and_then(|t| align(t)) {
                s.align_items = a;
            }
        }
        "place-content" => {
            let w = words(&lv);
            if let Some(a) = w.get(1).or(w.first()).and_then(|t| align(t)) {
                s.justify = a;
            }
        }
        "flex-grow" => s.grow = num(&lv).unwrap_or(s.grow).max(0.0),
        "flex-shrink" => s.shrink = num(&lv).unwrap_or(s.shrink).max(0.0),
        "flex-basis" => s.basis = if lv == "content" { Len::AUTO } else { lenv().unwrap_or(s.basis) },
        "flex" => {
            match lv.as_str() {
                "none" => {
                    s.grow = 0.0;
                    s.shrink = 0.0;
                    s.basis = Len::AUTO;
                }
                "auto" => {
                    s.grow = 1.0;
                    s.shrink = 1.0;
                    s.basis = Len::AUTO;
                }
                _ => {
                    let w = words(&lv);
                    let mut nums = Vec::new();
                    let mut basis = None;
                    for t in &w {
                        if let Ok(n) = t.parse::<f32>() {
                            nums.push(n);
                        } else if let Some(l) = length(t, u) {
                            basis = Some(l);
                        }
                    }
                    s.grow = nums.first().copied().unwrap_or(1.0);
                    s.shrink = nums.get(1).copied().unwrap_or(1.0);
                    // a single number means flex: N 1 0
                    s.basis = basis.unwrap_or(if nums.len() == w.len() && nums.len() <= 2 { Len::ZERO } else { Len::AUTO });
                    if nums.len() == 3 {
                        s.basis = Len::px(nums[2]);
                    }
                }
            }
        }
        "gap" | "grid-gap" => {
            let w: Vec<f32> = words(&lv).iter().filter_map(|t| length(t, u)).map(|l| l.get(0.0, 0.0)).collect();
            if let Some(&r) = w.first() {
                s.gap_row = r;
                s.gap_col = *w.get(1).unwrap_or(&r);
            }
        }
        "row-gap" | "grid-row-gap" => s.gap_row = lenv().map(|l| l.get(0.0, 0.0)).unwrap_or(s.gap_row),
        "column-gap" | "grid-column-gap" => s.gap_col = lenv().map(|l| l.get(0.0, 0.0)).unwrap_or(s.gap_col),
        "order" => s.order = lv.parse().unwrap_or(0),
        "vertical-align" => s.vmiddle = lv == "middle",
        "grid-template-columns" => grid_mut(s).cols = grid_tracks(&lv, u),
        "transform" | "translate" => {
            let mut tx = Len::ZERO;
            let mut ty = Len::ZERO;
            let mut any = false;
            if name == "translate" {
                let w = words(&lv);
                if let Some(a) = w.first().and_then(|t| length(t, u)) {
                    tx = a;
                    ty = w.get(1).and_then(|t| length(t, u)).unwrap_or(Len::ZERO);
                    any = true;
                }
            } else {
                for f in words(&lv) {
                    let Some((fname, args)) = f.split_once('(') else { continue };
                    let args: Vec<Len> = args.trim_end_matches(')').split(',').filter_map(|a| length(a.trim(), u)).collect();
                    match fname {
                        "translate" | "translate3d" => {
                            tx = tx.add(args.first().copied().unwrap_or(Len::ZERO));
                            ty = ty.add(args.get(1).copied().unwrap_or(Len::ZERO));
                            any = true;
                        }
                        "translatex" => {
                            tx = tx.add(args.first().copied().unwrap_or(Len::ZERO));
                            any = true;
                        }
                        "translatey" => {
                            ty = ty.add(args.first().copied().unwrap_or(Len::ZERO));
                            any = true;
                        }
                        _ => {}
                    }
                }
            }
            s.translate = any.then_some((tx, ty));
        }
        "grid-template-rows" => grid_mut(s).rows = grid_tracks(&lv, u),
        "grid-auto-rows" => grid_mut(s).auto_row = grid_tracks(&lv, u).tracks.first().copied().unwrap_or(Track::Auto),
        "grid-template-areas" => grid_mut(s).areas = grid_areas(&lv),
        "grid-template" | "grid" => {
            if lv == "none" {
                s.grid = None;
            } else {
                let g = grid_mut(s);
                let (rows, cols) = match lv.split_once('/') {
                    Some((r, c)) => (r, Some(c)),
                    None => (lv.as_str(), None),
                };
                if rows.contains('"') || rows.contains('\'') {
                    g.areas = grid_areas(rows);
                    // sizes after each area string
                    let mut sizes = String::new();
                    let mut q: Option<char> = None;
                    for c in rows.chars() {
                        match q {
                            Some(e) if c == e => q = None,
                            Some(_) => {}
                            None if c == '"' || c == '\'' => {
                                q = Some(c);
                                sizes.push(' ');
                            }
                            None => sizes.push(c),
                        }
                    }
                    g.rows = grid_tracks(&sizes, u);
                } else if !rows.contains("auto-flow") {
                    g.rows = grid_tracks(rows, u);
                }
                if let Some(c) = cols {
                    if !c.contains("auto-flow") {
                        g.cols = grid_tracks(c, u);
                    }
                }
            }
        }
        "grid-area" => {
            let parts: Vec<&str> = lv.split('/').map(|p| p.trim()).collect();
            let a = at_mut(s);
            if parts.len() == 1 && !parts[0].is_empty() && parts[0].chars().next().map(|c| c.is_alphabetic() || c == '_' || c == '-').unwrap_or(false) && parts[0] != "auto" && !parts[0].starts_with("span") {
                a.area = Some(parts[0].to_string());
            } else {
                a.row.0 = grid_line(parts.first().copied().unwrap_or("auto"));
                a.col.0 = grid_line(parts.get(1).copied().unwrap_or("auto"));
                a.row.1 = grid_line(parts.get(2).copied().unwrap_or("auto"));
                a.col.1 = grid_line(parts.get(3).copied().unwrap_or("auto"));
            }
        }
        "grid-column" | "grid-row" => {
            let (a0, a1) = match lv.split_once('/') {
                Some((x, y)) => (grid_line(x.trim()), grid_line(y.trim())),
                None => (grid_line(lv.trim()), GridLine::Auto),
            };
            let a = at_mut(s);
            if name == "grid-column" { a.col = (a0, a1) } else { a.row = (a0, a1) }
        }
        "grid-column-start" => at_mut(s).col.0 = grid_line(lv.trim()),
        "grid-column-end" => at_mut(s).col.1 = grid_line(lv.trim()),
        "grid-row-start" => at_mut(s).row.0 = grid_line(lv.trim()),
        "grid-row-end" => at_mut(s).row.1 = grid_line(lv.trim()),
        "content" => {
            s.content = if lv == "none" || lv == "normal" {
                None
            } else {
                let mut out = String::new();
                for t in words(v) {
                    if let Some(q) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')).or_else(|| t.strip_prefix('\'').and_then(|x| x.strip_suffix('\''))) {
                        out.push_str(&css_unescape(q));
                    }
                }
                Some(out)
            }
        }
        "z-index" => s.z = lv.parse().unwrap_or(0),
        _ => {}
    }
}

/// "\201C" style escapes in content strings.
fn css_unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut hex = String::new();
        while let Some(&h) = it.peek() {
            if h.is_ascii_hexdigit() && hex.len() < 6 {
                hex.push(h);
                it.next();
            } else {
                break;
            }
        }
        if hex.is_empty() {
            if let Some(n) = it.next() {
                out.push(n);
            }
        } else {
            if it.peek() == Some(&' ') {
                it.next();
            }
            if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                out.push(ch);
            }
        }
    }
    out
}

/// A gradient shown as its first colour stop (until gradients are drawn).
fn gradient_color(v: &str, cur: Rgba) -> Rgba {
    let Some(i) = v.find("gradient(") else { return TRANSPARENT };
    let inner = &v[i + 9..];
    for part in css::split_top(inner, b',') {
        for t in words(part) {
            if let Some(c) = color(t.trim_end_matches(')'), cur) {
                return c;
            }
        }
    }
    TRANSPARENT
}

/// A grid track size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Track {
    Fixed(Len),
    Fr(f32),
    /// auto, min-content, max-content, fit-content: sized by the content
    Auto,
}

#[derive(Clone, Debug, Default)]
pub struct Tracks {
    pub tracks: Vec<Track>,
    /// repeat(auto-fill|auto-fit, ...): the repeated track's minimum
    pub auto_fill: Option<(usize, f32, Track)>,
}

#[derive(Clone, Debug, Default)]
pub struct GridDef {
    pub cols: Tracks,
    pub rows: Tracks,
    pub auto_row: Track,
    pub areas: Vec<Vec<String>>,
}

impl Default for Track {
    fn default() -> Self {
        Track::Auto
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum GridLine {
    Auto,
    /// 1-based line number; negative counts from the end
    N(i32),
    Span(u32),
    /// a named area edge (`name-start`/`name-end` or the area name)
    Name(String),
}

#[derive(Clone, Debug)]
pub struct GridAt {
    pub area: Option<String>,
    pub col: (GridLine, GridLine),
    pub row: (GridLine, GridLine),
}

fn grid_mut(s: &mut Style) -> &mut GridDef {
    Arc::make_mut(s.grid.get_or_insert_with(|| Arc::new(GridDef::default())))
}

fn at_mut(s: &mut Style) -> &mut GridAt {
    Arc::make_mut(s.grid_at.get_or_insert_with(|| Arc::new(GridAt { area: None, col: (GridLine::Auto, GridLine::Auto), row: (GridLine::Auto, GridLine::Auto) })))
}

fn grid_line(t: &str) -> GridLine {
    let t = t.trim();
    if t.is_empty() || t == "auto" {
        return GridLine::Auto;
    }
    if let Some(n) = t.strip_prefix("span") {
        return GridLine::Span(n.trim().parse().unwrap_or(1).clamp(1, 1000));
    }
    match t.parse::<i32>() {
        Ok(n) => GridLine::N(n.clamp(-1000, 1000)),
        Err(_) => GridLine::Name(t.to_string()),
    }
}

fn grid_areas(v: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut cur: Option<(char, String)> = None;
    for c in v.chars() {
        match &mut cur {
            Some((q, buf)) if c == *q => {
                rows.push(buf.split_whitespace().map(|w| w.to_string()).collect::<Vec<_>>());
                cur = None;
            }
            Some((_, buf)) => buf.push(c),
            None if c == '"' || c == '\'' => cur = Some((c, String::new())),
            None => {}
        }
    }
    rows.retain(|r: &Vec<String>| !r.is_empty());
    rows
}

fn grid_tracks(v: &str, u: Units) -> Tracks {
    let mut out = Tracks::default();
    for t in words(v) {
        if let Some(r) = t.strip_prefix("repeat(") {
            let r = r.strip_suffix(')').unwrap_or(r);
            if let Some((n, what)) = r.split_once(',') {
                let what: Vec<&str> = words(what.trim()).into_iter().filter(|w| !w.starts_with('[')).collect();
                if let Ok(count) = n.trim().parse::<usize>() {
                    for _ in 0..count.clamp(1, 48) {
                        for w in &what {
                            out.tracks.push(track(w, u));
                        }
                    }
                } else if let Some(w) = what.first() {
                    out.auto_fill = Some((out.tracks.len(), track_min(w, u), track(w, u)));
                }
            }
        } else if !t.starts_with('[') && t != "none" {
            out.tracks.push(track(t, u));
        }
    }
    out
}

fn track(t: &str, u: Units) -> Track {
    if let Some(f) = t.strip_suffix("fr") {
        if let Ok(v) = f.parse::<f32>() {
            return Track::Fr(v.max(0.0));
        }
    }
    if let Some(inner) = t.strip_prefix("minmax(").and_then(|r| r.strip_suffix(')')) {
        if let Some((a, b)) = inner.split_once(',') {
            let max = track(b.trim(), u);
            return match max {
                Track::Auto => match track(a.trim(), u) {
                    Track::Fixed(l) => Track::Fixed(l),
                    _ => Track::Auto,
                },
                m => m,
            };
        }
    }
    if t.starts_with("fit-content") {
        return Track::Auto;
    }
    match t {
        "auto" | "min-content" | "max-content" => Track::Auto,
        _ => length(t, u).map(Track::Fixed).unwrap_or(Track::Auto),
    }
}

fn track_min(t: &str, u: Units) -> f32 {
    if t.starts_with("minmax(") {
        let inner = t.trim_start_matches("minmax(").trim_end_matches(')');
        if let Some((a, _)) = inner.split_once(',') {
            return length(a.trim(), u).map(|l| l.get(1000.0, 200.0)).unwrap_or(200.0);
        }
    }
    length(t, u).map(|l| l.get(1000.0, 200.0)).unwrap_or(200.0)
}

pub fn family(v: &str) -> Family {
    for f in v.split(',') {
        let f = f.trim().trim_matches(|c| c == '"' || c == '\'').to_ascii_lowercase();
        if f.contains("mono") || f == "courier" || f == "courier new" || f.contains("consol") || f == "menlo" || f.contains("code") {
            return Family::Mono;
        }
        if f == "serif" || f.contains("times") || f.contains("georgia") || f.contains("garamond") || (f.contains("serif") && !f.contains("sans")) || f.contains("palatino") || f.contains("cambria") {
            return Family::Serif;
        }
        if f == "sans-serif" || f.contains("sans") || f.contains("arial") || f.contains("helvetica") || f.contains("roboto") || f.contains("system-ui") || f.contains("-apple-system") || f.contains("segoe") || f.contains("verdana") || f.contains("inter") {
            return Family::Sans;
        }
    }
    Family::Sans
}

fn inherit_prop(s: &mut Style, name: &str, p: &Style) {
    match name {
        "color" => s.color = p.color,
        "font-size" => s.font_size = p.font_size,
        "font-weight" => s.bold = p.bold,
        "font-style" => s.italic = p.italic,
        "font-family" => s.family = p.family,
        "line-height" => s.line_height = p.line_height,
        "text-align" => s.text_align = p.text_align,
        "white-space" => s.white_space = p.white_space,
        "background-color" | "background" => s.bg = p.bg,
        "display" => s.display = p.display,
        "visibility" => s.hidden = p.hidden,
        _ => {}
    }
}

/// Style attribute hints from presentational HTML (width=, bgcolor=, align=...).
fn presentational(d: &Dom, n: NodeId) -> Vec<Decl> {
    let Some(e) = d.elem(n) else { return Vec::new() };
    let mut v = Vec::new();
    let mut push = |k: &str, val: String| v.push(Decl { name: k.into(), value: val, important: false });
    let dim = |x: &str| if x.ends_with('%') { x.to_string() } else { alloc::format!("{}px", x.trim_end_matches("px")) };
    if let Some(w) = e.attr("width").filter(|w| w.trim().chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)) {
        push("width", dim(w.trim()));
    }
    if let Some(h) = e.attr("height").filter(|w| w.trim().chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)) {
        if e.tag != "td" && e.tag != "tr" {
            push("height", dim(h.trim()));
        }
    }
    if let Some(c) = e.attr("bgcolor") {
        push("background-color", c.to_string());
    }
    if let Some(c) = e.attr("color").filter(|_| e.tag == "font") {
        push("color", c.to_string());
    }
    if let Some(a) = e.attr("align") {
        match e.tag.as_str() {
            "img" | "table" => {}
            _ => push("text-align", if a.eq_ignore_ascii_case("center") { "-webkit-center".to_string() } else { a.to_string() }),
        }
        if e.tag == "table" && a.eq_ignore_ascii_case("center") {
            push("margin-left", "auto".into());
            push("margin-right", "auto".into());
        }
    }
    if let Some(b) = e.attr("border").filter(|_| e.tag == "table" || e.tag == "img") {
        if b != "0" {
            push("border", alloc::format!("{}px solid #888", b));
        }
    }
    if let Some(p) = e.attr("cellpadding").filter(|_| e.tag == "table") {
        push("--cellpadding", p.to_string());
    }
    if e.tag == "body" {
        if let Some(c) = e.attr("text") {
            push("color", c.to_string());
        }
        if let Some(c) = e.attr("link") {
            push("--link", c.to_string());
        }
    }
    v
}

/// Compute the style of element `n` given its parent's computed style.
pub fn compute(sheet: &Sheet, d: &Dom, n: NodeId, parent: &Style, media: Media, pseudo: Option<&str>) -> Style {
    let mut s = parent.inherit();
    let rules = sheet.matching(d, n, pseudo);
    let mut decls: Vec<&Decl> = Vec::new();
    let pres = if pseudo.is_none() { presentational(d, n) } else { Vec::new() };
    let inline: Vec<Decl> = if pseudo.is_none() { d.elem(n).and_then(|e| e.attr("style")).map(css::parse_decls).unwrap_or_default() } else { Vec::new() };
    // order: presentational hints, rules, inline; then !important rules, important inline
    for x in &pres {
        decls.push(x);
    }
    for r in &rules {
        for x in r.decls.iter().filter(|x| !x.important) {
            decls.push(x);
        }
    }
    for x in inline.iter().filter(|x| !x.important) {
        decls.push(x);
    }
    for r in &rules {
        for x in r.decls.iter().filter(|x| x.important) {
            decls.push(x);
        }
    }
    for x in inline.iter().filter(|x| x.important) {
        decls.push(x);
    }
    // custom properties first (they may be used by anything)
    if decls.iter().any(|x| x.name.starts_with("--")) {
        let mut vars = (*s.vars).clone();
        for x in decls.iter().filter(|x| x.name.starts_with("--")) {
            let v = subst_vars(&x.value, &vars, 0);
            vars.insert(x.name.clone(), v);
        }
        s.vars = Arc::new(vars);
    }
    // font-size first: em units of other properties depend on it
    let root_em = 16.0;
    let mut units = Units { em: s.font_size, rem: root_em, vw: media.width, vh: media.height };
    for x in decls.iter().filter(|x| x.name == "font-size" || x.name == "font") {
        let v = subst_vars(&x.value, &s.vars, 0);
        apply(&mut s, &x.name, &v, parent, units);
    }
    units.em = s.font_size;
    for x in decls.iter().filter(|x| !x.name.starts_with("--") && x.name != "font-size") {
        let v = subst_vars(&x.value, &s.vars, 0);
        if x.name == "font" {
            continue;
        }
        apply(&mut s, &x.name, &v, parent, units);
    }
    // links get a colour unless the page set one
    if let Some(e) = d.elem(n) {
        if e.tag == "a" && e.attr("href").is_none() && !decls.iter().any(|x| x.name == "color") {
            s.color = parent.color;
        }
        if s.position == Position::Absolute || s.position == Position::Fixed || s.float != Float::None {
            // blockified
            s.display = match s.display {
                Display::Inline | Display::InlineBlock => Display::Block,
                Display::InlineFlex => Display::Flex,
                x => x,
            };
        }
    }
    s
}

/// Self-test: colours, lengths, calc, var(), cascade order.
pub fn selftest() -> Result<(), String> {
    let u = Units { em: 16.0, rem: 16.0, vw: 1000.0, vh: 800.0 };
    if color("#0f0", 0) != Some(0xff00ff00) || color("rgb(255 0 0 / 50%)", 0) != Some(0x80ff0000) || color("hsl(240, 100%, 50%)", 0) != Some(0xff0000ff) || color("rebeccapurple", 0) != Some(0xff663399) {
        return Err("colours".into());
    }
    let c = length("calc(100% - 2em)", u).ok_or("calc")?;
    if c.pct != 100.0 || c.px != -32.0 {
        return Err(alloc::format!("calc gave {:?}", c));
    }
    let m = length("max(10px, 2rem)", u).ok_or("max")?;
    if m.px != 32.0 {
        return Err("max()".into());
    }
    let mut vars = BTreeMap::new();
    vars.insert(String::from("--a"), String::from("4px"));
    if subst_vars("var(--a) var(--b, 2px)", &vars, 0) != "4px 2px" {
        return Err("var()".into());
    }
    let d = super::dom::parse("<div id=x style='color: red'><p class=c>t</p></div>");
    let mut sh = Sheet::default();
    let media = Media { width: 1000.0, height: 800.0 };
    sh.add(UA_CSS, media);
    sh.add("#x { color: blue !important; --gap: 12px } .c { margin: var(--gap) 0; font-size: 2em } p { margin: 0 }", media);
    let root = Style::initial();
    let div = d.find_tag("div").unwrap();
    let sd = compute(&sh, &d, div, &root, media, None);
    if sd.color != 0xff0000ff || sd.display != Display::Block {
        return Err(alloc::format!("div color {:x}", sd.color));
    }
    let p = d.find_tag("p").unwrap();
    let sp = compute(&sh, &d, p, &sd, media, None);
    if sp.margin[0].px != 12.0 || sp.font_size != 32.0 || sp.color != 0xff0000ff {
        return Err(alloc::format!("p margin {:?} size {}", sp.margin[0], sp.font_size));
    }
    Ok(())
}
