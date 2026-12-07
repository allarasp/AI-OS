//! SVG: a renderer for what pages use it for (icons, logos, simple charts).
//!
//! Supported: path (every command, arcs included), rect (rounded), circle,
//! ellipse, line, polyline, polygon; g, nested svg, use/symbol; transforms;
//! viewBox with preserveAspectRatio; fill and stroke (colour, currentColor,
//! none, opacities, nonzero/evenodd, round/square caps); gradients are
//! approximated by the average of their stops. Not yet: text, images,
//! clipping, masks, filters, real gradients.
//!
//! Rendering: paths are flattened to polygons in device space; a scanline
//! rasterizer with 4 sub-rows per pixel and exact horizontal coverage gives
//! the anti-aliased mask; shapes are composited premultiplied.

use crate::web::dom::{Dom, NodeId};
use crate::web::image::Rgba;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// 2D affine transform: x' = a x + c y + e, y' = b x + d y + f
#[derive(Clone, Copy)]
struct M {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl M {
    const ID: M = M { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
    fn new(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) -> M {
        M { a, b, c, d, e, f }
    }
    /// self after o (o applies first)
    fn mul(self, o: M) -> M {
        M {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }
    fn ap(&self, p: (f32, f32)) -> (f32, f32) {
        (self.a * p.0 + self.c * p.1 + self.e, self.b * p.0 + self.d * p.1 + self.f)
    }
    fn scale(&self) -> f32 {
        libm::sqrtf((self.a * self.d - self.b * self.c).abs())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Paint {
    None,
    /// 0xAARRGGBB
    Color(u32),
    Current,
}

#[derive(Clone, Copy)]
struct St {
    fill: Paint,
    stroke: Paint,
    sw: f32,
    fill_op: f32,
    stroke_op: f32,
    opacity: f32,
    evenodd: bool,
    color: u32,
    cap: u8,
    hidden: bool,
}

struct Ctx<'a> {
    d: &'a Dom,
    ids: BTreeMap<&'a str, NodeId>,
    w: usize,
    h: usize,
    /// premultiplied RGBA
    buf: Vec<f32>,
    depth: u32,
}

/// Natural size from width/height (or the viewBox), else 300 x 150.
pub fn natural_size(d: &Dom, svg: NodeId) -> (f32, f32) {
    let e = d.elem(svg);
    let attr = |k: &str| e.and_then(|e| e.attr(k));
    let vb = attr("viewbox").and_then(view_box);
    let w = attr("width").and_then(abs_len);
    let h = attr("height").and_then(abs_len);
    match (w, h, vb) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(v)) if v.2 > 0.0 => (w, w * v.3 / v.2),
        (None, Some(h), Some(v)) if v.3 > 0.0 => (h * v.2 / v.3, h),
        (None, None, Some(v)) if v.2 > 0.0 && v.3 > 0.0 => (v.2, v.3),
        (Some(w), None, _) => (w, 150.0),
        (None, Some(h), _) => (300.0, h),
        _ => (300.0, 150.0),
    }
}

/// An absolute length (px and plain numbers; % and em: unknown).
fn abs_len(v: &str) -> Option<f32> {
    let v = v.trim();
    if v.ends_with('%') {
        return None;
    }
    let (n, unit) = split_unit(v);
    let n: f32 = n.parse().ok()?;
    Some(match unit {
        "" | "px" => n,
        "pt" => n * 4.0 / 3.0,
        "em" | "rem" => n * 16.0,
        "in" => n * 96.0,
        "cm" => n * 96.0 / 2.54,
        "mm" => n * 96.0 / 25.4,
        _ => return None,
    })
}

fn split_unit(v: &str) -> (&str, &str) {
    let i = v.find(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E' || c == '%').unwrap_or(v.len());
    // "1e3" keeps its exponent; "1em" is a unit
    let i = if v[i..].starts_with('m') && i > 0 && v.as_bytes()[i - 1] == b'e' { i - 1 } else { i };
    (v[..i].trim(), v[i..].trim())
}

fn view_box(v: &str) -> Option<(f32, f32, f32, f32)> {
    let n = nums(v);
    if n.len() == 4 && n[2] > 0.0 && n[3] > 0.0 {
        Some((n[0], n[1], n[2], n[3]))
    } else {
        None
    }
}

/// Numbers in a list ("1,2 3-4.5.5e1").
fn nums(s: &str) -> Vec<f32> {
    let mut p = PathLex { b: s.as_bytes(), i: 0 };
    let mut out = Vec::new();
    while let Some(n) = p.num() {
        out.push(n);
    }
    out
}

/// Render the `<svg>` element `svg` of `d` into `w` x `h` pixels; `color` is
/// currentColor (0xAARRGGBB).
pub fn render(d: &Dom, svg: NodeId, w: usize, h: usize, color: u32) -> Rgba {
    let (w, h) = (w.clamp(1, 4096), h.clamp(1, 4096));
    let mut ids = BTreeMap::new();
    for n in d.elements() {
        if let Some(id) = d.elem(n).and_then(|e| e.attr("id")) {
            ids.entry(id).or_insert(n);
        }
    }
    let mut cx = Ctx { d, ids, w, h, buf: vec![0.0; w * h * 4], depth: 0 };
    let st = St { fill: Paint::Color(0xff00_0000), stroke: Paint::None, sw: 1.0, fill_op: 1.0, stroke_op: 1.0, opacity: 1.0, evenodd: false, color, cap: 0, hidden: false };
    let m = viewport(d, svg, 0.0, 0.0, w as f32, h as f32);
    let st = style(&cx, svg, st);
    for c in d.element_children(svg).collect::<Vec<_>>() {
        cx.node(c, m, st);
    }
    let mut px = vec![0u8; w * h * 4];
    for i in 0..w * h {
        let a = cx.buf[i * 4 + 3];
        if a > 0.0 {
            let inv = 1.0 / a;
            for k in 0..3 {
                px[i * 4 + k] = (cx.buf[i * 4 + k] * inv * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
            px[i * 4 + 3] = (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    Rgba { w, h, px }
}

/// The transform that maps an svg element's viewBox onto (x, y, w, h).
fn viewport(d: &Dom, svg: NodeId, x: f32, y: f32, w: f32, h: f32) -> M {
    let e = d.elem(svg);
    let Some((vx, vy, vw, vh)) = e.and_then(|e| e.attr("viewbox")).and_then(view_box) else {
        // no viewBox: user units are pixels of the natural size
        let (nw, nh) = natural_size(d, svg);
        return M::new(w / nw.max(1e-3), 0.0, 0.0, h / nh.max(1e-3), x, y);
    };
    let par = e.and_then(|e| e.attr("preserveaspectratio")).unwrap_or("xMidYMid meet").trim().to_ascii_lowercase();
    if par.starts_with("none") {
        return M::new(w / vw, 0.0, 0.0, h / vh, x - vx * w / vw, y - vy * h / vh);
    }
    let (sx, sy) = (w / vw, h / vh);
    let s = if par.contains("slice") { sx.max(sy) } else { sx.min(sy) };
    let (ax, ay) = (
        if par.contains("xmin") { 0.0 } else if par.contains("xmax") { 1.0 } else { 0.5 },
        if par.contains("ymin") { 0.0 } else if par.contains("ymax") { 1.0 } else { 0.5 },
    );
    let (ox, oy) = (x + (w - vw * s) * ax, y + (h - vh * s) * ay);
    M::new(s, 0.0, 0.0, s, ox - vx * s, oy - vy * s)
}

fn parse_transform(v: &str) -> M {
    let mut m = M::ID;
    let mut rest = v;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().trim_start_matches(',').trim().to_ascii_lowercase();
        let Some(close) = rest[open..].find(')') else { break };
        let a = nums(&rest[open + 1..open + close]);
        let g = |i: usize, dflt: f32| a.get(i).copied().unwrap_or(dflt);
        let t = match name.as_str() {
            "matrix" if a.len() == 6 => M::new(a[0], a[1], a[2], a[3], a[4], a[5]),
            "translate" => M::new(1.0, 0.0, 0.0, 1.0, g(0, 0.0), g(1, 0.0)),
            "scale" => M::new(g(0, 1.0), 0.0, 0.0, g(1, g(0, 1.0)), 0.0, 0.0),
            "rotate" => {
                let r = g(0, 0.0) * core::f32::consts::PI / 180.0;
                let (s, c) = (libm::sinf(r), libm::cosf(r));
                let rot = M::new(c, s, -s, c, 0.0, 0.0);
                if a.len() >= 3 {
                    M::new(1.0, 0.0, 0.0, 1.0, a[1], a[2]).mul(rot).mul(M::new(1.0, 0.0, 0.0, 1.0, -a[1], -a[2]))
                } else {
                    rot
                }
            }
            "skewx" => M::new(1.0, 0.0, libm::tanf(g(0, 0.0) * core::f32::consts::PI / 180.0), 1.0, 0.0, 0.0),
            "skewy" => M::new(1.0, libm::tanf(g(0, 0.0) * core::f32::consts::PI / 180.0), 0.0, 1.0, 0.0, 0.0),
            _ => M::ID,
        };
        m = m.mul(t);
        rest = &rest[open + close + 1..];
    }
    m
}

impl<'a> Ctx<'a> {
    fn paint(&self, v: &str, color: u32) -> Option<Paint> {
        let v = v.trim();
        let lv = v.to_ascii_lowercase();
        if lv == "none" || lv == "transparent" {
            return Some(Paint::None);
        }
        if lv == "currentcolor" {
            return Some(Paint::Current);
        }
        if let Some(rest) = lv.strip_prefix("url(") {
            let id = rest.split(')').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'').trim_start_matches('#');
            let fallback = rest.split(')').nth(1).map(str::trim).filter(|f| !f.is_empty());
            return match self.gradient_color(id, 0) {
                Some(c) => Some(Paint::Color(c)),
                None => fallback.and_then(|f| self.paint(f, color)).or(Some(Paint::None)),
            };
        }
        crate::web::style::color(v, color).map(Paint::Color)
    }

    /// A gradient drawn as the average of its stops (for now).
    fn gradient_color(&self, id: &str, depth: u32) -> Option<u32> {
        let &g = self.ids.get(id)?;
        let e = self.d.elem(g)?;
        if !e.tag.contains("gradient") {
            return None;
        }
        let stops: Vec<NodeId> = self.d.element_children(g).filter(|&c| self.d.tag(c) == "stop").collect();
        if stops.is_empty() {
            let href = e.attr("href").or_else(|| e.attr("xlink:href"))?;
            return if depth < 4 { self.gradient_color(href.trim_start_matches('#'), depth + 1) } else { None };
        }
        let (mut r, mut gg, mut b, mut a) = (0u32, 0u32, 0u32, 0u32);
        for &s in stops.iter() {
            let se = self.d.elem(s)?;
            let mut col = se.attr("stop-color").map(String::from);
            let mut op = se.attr("stop-opacity").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(1.0);
            if let Some(sty) = se.attr("style") {
                for decl in sty.split(';') {
                    if let Some((k, v)) = decl.split_once(':') {
                        match k.trim() {
                            "stop-color" => col = Some(v.trim().into()),
                            "stop-opacity" => op = v.trim().parse().unwrap_or(op),
                            _ => {}
                        }
                    }
                }
            }
            let c = col.and_then(|c| crate::web::style::color(&c, 0xff00_0000)).unwrap_or(0xff00_0000);
            let ca = ((c >> 24) as f32 * op.clamp(0.0, 1.0)) as u32;
            r += (c >> 16) & 0xff;
            gg += (c >> 8) & 0xff;
            b += c & 0xff;
            a += ca;
        }
        let n = stops.len() as u32;
        Some((a / n) << 24 | (r / n) << 16 | (gg / n) << 8 | (b / n))
    }

    fn node(&mut self, n: NodeId, m: M, parent: St) {
        self.depth += 1;
        if self.depth > 64 {
            self.depth -= 1;
            return;
        }
        let d = self.d;
        let tag = d.tag(n).to_ascii_lowercase();
        let Some(e) = d.elem(n) else {
            self.depth -= 1;
            return;
        };
        let st = style(self, n, parent);
        let m = match e.attr("transform") {
            Some(t) => m.mul(parse_transform(t)),
            None => m,
        };
        if st.hidden && !matches!(tag.as_str(), "g" | "svg" | "use" | "a") {
            self.depth -= 1;
            return;
        }
        let num = |k: &str| e.attr(k).and_then(abs_len).unwrap_or(0.0);
        match tag.as_str() {
            "g" | "a" | "switch" => {
                if e.attr("display").map(|v| v.trim() == "none").unwrap_or(false) {
                    self.depth -= 1;
                    return;
                }
                for c in d.element_children(n).collect::<Vec<_>>() {
                    self.node(c, m, st);
                }
            }
            "svg" => {
                let (nw, nh) = natural_size(d, n);
                let vp = viewport(d, n, num("x"), num("y"), e.attr("width").and_then(abs_len).unwrap_or(nw), e.attr("height").and_then(abs_len).unwrap_or(nh));
                let m2 = m.mul(vp);
                for c in d.element_children(n).collect::<Vec<_>>() {
                    self.node(c, m2, st);
                }
            }
            "use" => {
                let href = e.attr("href").or_else(|| e.attr("xlink:href")).unwrap_or("");
                if let Some(&t) = href.strip_prefix('#').and_then(|id| self.ids.get(id)) {
                    let m2 = m.mul(M::new(1.0, 0.0, 0.0, 1.0, num("x"), num("y")));
                    if d.tag(t).eq_ignore_ascii_case("symbol") {
                        let (w, h) = (e.attr("width").and_then(abs_len), e.attr("height").and_then(abs_len));
                        let vb = d.elem(t).and_then(|te| te.attr("viewbox")).and_then(view_box);
                        let (w, h) = (w.or(vb.map(|v| v.2)).unwrap_or(100.0), h.or(vb.map(|v| v.3)).unwrap_or(100.0));
                        let m3 = m2.mul(viewport(d, t, 0.0, 0.0, w, h));
                        let st2 = style(self, t, st);
                        for c in d.element_children(t).collect::<Vec<_>>() {
                            self.node(c, m3, st2);
                        }
                    } else if t != n {
                        self.node(t, m2, st);
                    }
                }
            }
            "path" => {
                if let Some(pd) = e.attr("d") {
                    let polys = path(pd, m);
                    self.draw(&polys, false, m, st);
                }
            }
            "rect" => {
                let (x, y, w, h) = (num("x"), num("y"), num("width"), num("height"));
                if w > 0.0 && h > 0.0 {
                    let mut rx = e.attr("rx").and_then(abs_len);
                    let mut ry = e.attr("ry").and_then(abs_len);
                    if rx.is_none() {
                        rx = ry;
                    }
                    if ry.is_none() {
                        ry = rx;
                    }
                    let (rx, ry) = (rx.unwrap_or(0.0).min(w / 2.0), ry.unwrap_or(0.0).min(h / 2.0));
                    let pd = if rx > 0.0 && ry > 0.0 {
                        alloc::format!("M{} {}H{}A{} {} 0 0 1 {} {}V{}A{} {} 0 0 1 {} {}H{}A{} {} 0 0 1 {} {}V{}A{} {} 0 0 1 {} {}Z", x + rx, y, x + w - rx, rx, ry, x + w, y + ry, y + h - ry, rx, ry, x + w - rx, y + h, x + rx, rx, ry, x, y + h - ry, y + ry, rx, ry, x + rx, y)
                    } else {
                        alloc::format!("M{} {}H{}V{}H{}Z", x, y, x + w, y + h, x)
                    };
                    let polys = path(&pd, m);
                    self.draw(&polys, true, m, st);
                }
            }
            "circle" | "ellipse" => {
                let (cx, cy) = (num("cx"), num("cy"));
                let (rx, ry) = if tag == "circle" { (num("r"), num("r")) } else { (num("rx"), num("ry")) };
                if rx > 0.0 && ry > 0.0 {
                    let pd = alloc::format!("M{} {}A{} {} 0 1 1 {} {}A{} {} 0 1 1 {} {}Z", cx - rx, cy, rx, ry, cx + rx, cy, rx, ry, cx - rx, cy);
                    let polys = path(&pd, m);
                    self.draw(&polys, true, m, st);
                }
            }
            "line" => {
                let pd = alloc::format!("M{} {}L{} {}", num("x1"), num("y1"), num("x2"), num("y2"));
                let polys = path(&pd, m);
                self.draw(&polys, false, m, St { fill: Paint::None, ..st });
            }
            "polyline" | "polygon" => {
                let p = nums(e.attr("points").unwrap_or(""));
                if p.len() >= 4 {
                    let mut pd = alloc::format!("M{} {}", p[0], p[1]);
                    for c in p[2..].chunks(2).filter(|c| c.len() == 2) {
                        pd.push_str(&alloc::format!("L{} {}", c[0], c[1]));
                    }
                    if tag == "polygon" {
                        pd.push('Z');
                    }
                    let polys = path(&pd, m);
                    self.draw(&polys, tag == "polygon", m, st);
                }
            }
            _ => {}
        }
        self.depth -= 1;
    }

    fn draw(&mut self, polys: &[(Vec<(f32, f32)>, bool)], _closed_shape: bool, m: M, st: St) {
        let resolve = |p: Paint| match p {
            Paint::None => None,
            Paint::Current => Some(st.color),
            Paint::Color(c) => Some(c),
        };
        if let Some(c) = resolve(st.fill) {
            let rings: Vec<&[(f32, f32)]> = polys.iter().map(|(p, _)| p.as_slice()).filter(|p| p.len() >= 3).collect();
            if !rings.is_empty() {
                let mask = rasterize(&rings, st.evenodd, self.w, self.h);
                self.composite(&mask, c, st.fill_op * st.opacity);
            }
        }
        if let Some(c) = resolve(st.stroke) {
            let hw = st.sw * m.scale() / 2.0;
            if hw > 0.0 {
                let mut rings: Vec<Vec<(f32, f32)>> = Vec::new();
                for (p, closed) in polys.iter() {
                    stroke(p, *closed, hw, st.cap, &mut rings);
                }
                let refs: Vec<&[(f32, f32)]> = rings.iter().map(|r| r.as_slice()).collect();
                if !refs.is_empty() {
                    let mask = rasterize(&refs, false, self.w, self.h);
                    self.composite(&mask, c, st.stroke_op * st.opacity);
                }
            }
        }
    }

    fn composite(&mut self, mask: &Mask, c: u32, op: f32) {
        let a = ((c >> 24) as f32 / 255.0) * op.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let (r, g, b) = (((c >> 16) & 0xff) as f32 / 255.0, ((c >> 8) & 0xff) as f32 / 255.0, (c & 0xff) as f32 / 255.0);
        for y in 0..mask.h {
            for x in 0..mask.w {
                let cov = mask.cov[y * mask.w + x];
                if cov <= 0.0 {
                    continue;
                }
                let (px, py) = (mask.x0 + x, mask.y0 + y);
                let i = (py * self.w + px) * 4;
                let sa = a * cov.min(1.0);
                let keep = 1.0 - sa;
                self.buf[i] = r * sa + self.buf[i] * keep;
                self.buf[i + 1] = g * sa + self.buf[i + 1] * keep;
                self.buf[i + 2] = b * sa + self.buf[i + 2] * keep;
                self.buf[i + 3] = sa + self.buf[i + 3] * keep;
            }
        }
    }
}

/// Inherited presentation attributes and style="..." of `n` over `p`.
fn style(cx: &Ctx, n: NodeId, p: St) -> St {
    let mut st = p;
    st.opacity = p.opacity;
    let Some(e) = cx.d.elem(n) else { return st };
    let set = |k: &str, v: &str, st: &mut St| {
        let v = v.trim();
        match k {
            "fill" => {
                if let Some(pp) = cx.paint(v, st.color) {
                    st.fill = pp;
                }
            }
            "stroke" => {
                if let Some(pp) = cx.paint(v, st.color) {
                    st.stroke = pp;
                }
            }
            "stroke-width" => {
                if let Some(w) = abs_len(v) {
                    st.sw = w;
                }
            }
            "fill-opacity" => st.fill_op = v.parse().unwrap_or(st.fill_op),
            "stroke-opacity" => st.stroke_op = v.parse().unwrap_or(st.stroke_op),
            "opacity" => st.opacity *= v.parse::<f32>().unwrap_or(1.0).clamp(0.0, 1.0),
            "fill-rule" => st.evenodd = v == "evenodd",
            "color" => {
                if let Some(c) = crate::web::style::color(v, st.color) {
                    st.color = c;
                }
            }
            "stroke-linecap" => st.cap = match v { "round" => 1, "square" => 2, _ => 0 },
            "display" => {
                if v == "none" {
                    st.hidden = true;
                }
            }
            "visibility" => st.hidden = v == "hidden" || v == "collapse",
            _ => {}
        }
    };
    // color first: currentColor in the same element refers to it
    if let Some(v) = e.attr("color") {
        set("color", v, &mut st);
    }
    for k in ["fill", "stroke", "stroke-width", "fill-opacity", "stroke-opacity", "opacity", "fill-rule", "stroke-linecap", "display", "visibility"] {
        if let Some(v) = e.attr(k) {
            set(k, v, &mut st);
        }
    }
    if let Some(sty) = e.attr("style") {
        for decl in sty.split(';') {
            if let Some((k, v)) = decl.split_once(':') {
                set(k.trim().to_ascii_lowercase().as_str(), v.trim_end_matches("!important"), &mut st);
            }
        }
    }
    st
}

struct PathLex<'a> {
    b: &'a [u8],
    i: usize,
}

impl PathLex<'_> {
    fn skip(&mut self) {
        while self.i < self.b.len() && (self.b[self.i].is_ascii_whitespace() || self.b[self.i] == b',') {
            self.i += 1;
        }
    }
    fn num(&mut self) -> Option<f32> {
        self.skip();
        let s = self.i;
        let b = self.b;
        let mut i = self.i;
        if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
            i += 1;
        }
        let mut digits = false;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits = true;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
                digits = true;
            }
        }
        if !digits {
            return None;
        }
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let mut j = i + 1;
            if j < b.len() && (b[j] == b'-' || b[j] == b'+') {
                j += 1;
            }
            if j < b.len() && b[j].is_ascii_digit() {
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                i = j;
            }
        }
        self.i = i;
        core::str::from_utf8(&b[s..i]).ok()?.parse().ok()
    }
    /// an arc flag: one character, 0 or 1, separators optional
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        match self.b.get(self.i) {
            Some(b'0') => {
                self.i += 1;
                Some(false)
            }
            Some(b'1') => {
                self.i += 1;
                Some(true)
            }
            _ => None,
        }
    }
    fn cmd(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.b.get(self.i)?;
        if c.is_ascii_alphabetic() && c != b'e' && c != b'E' {
            self.i += 1;
            Some(c)
        } else {
            None
        }
    }
}

/// Flatten path data into device-space polylines (closed flag each).
fn path(d: &str, m: M) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut out: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
    let mut cur: Vec<(f32, f32)> = Vec::new();
    let mut lx = PathLex { b: d.as_bytes(), i: 0 };
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    // reflected control point for S/T
    let (mut cx2, mut cy2) = (0.0f32, 0.0f32);
    let mut last = b' ';
    let mut cmd = b' ';
    let tol = 0.2;
    let finish = |cur: &mut Vec<(f32, f32)>, out: &mut Vec<(Vec<(f32, f32)>, bool)>, closed: bool| {
        if cur.len() >= 2 {
            out.push((core::mem::take(cur), closed));
        } else {
            cur.clear();
        }
    };
    loop {
        if let Some(c) = lx.cmd() {
            cmd = c;
        } else if cmd == b' ' || lx.i >= lx.b.len() {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        let before = lx.i;
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let (Some(a), Some(b)) = (lx.num(), lx.num()) else { break };
                finish(&mut cur, &mut out, false);
                x = ox + a;
                y = oy + b;
                sx = x;
                sy = y;
                cur.push(m.ap((x, y)));
                // further pairs are line-tos
                cmd = if rel { b'l' } else { b'L' };
                last = b'M';
                continue;
            }
            b'L' => {
                let (Some(a), Some(b)) = (lx.num(), lx.num()) else { break };
                x = ox + a;
                y = oy + b;
                if cur.is_empty() {
                    cur.push(m.ap((sx, sy)));
                }
                cur.push(m.ap((x, y)));
            }
            b'H' => {
                let Some(a) = lx.num() else { break };
                x = ox + a;
                if cur.is_empty() {
                    cur.push(m.ap((sx, sy)));
                }
                cur.push(m.ap((x, y)));
            }
            b'V' => {
                let Some(b) = lx.num() else { break };
                y = oy + b;
                if cur.is_empty() {
                    cur.push(m.ap((sx, sy)));
                }
                cur.push(m.ap((x, y)));
            }
            b'C' | b'S' => {
                let (x1, y1) = if cmd.to_ascii_uppercase() == b'C' {
                    let (Some(a), Some(b)) = (lx.num(), lx.num()) else { break };
                    (ox + a, oy + b)
                } else if matches!(last, b'C' | b'S') {
                    (2.0 * x - cx2, 2.0 * y - cy2)
                } else {
                    (x, y)
                };
                let (Some(a), Some(b), Some(c), Some(e)) = (lx.num(), lx.num(), lx.num(), lx.num()) else { break };
                let (x2, y2, x3, y3) = (ox + a, oy + b, ox + c, oy + e);
                if cur.is_empty() {
                    cur.push(m.ap((x, y)));
                }
                cubic(&mut cur, m.ap((x, y)), m.ap((x1, y1)), m.ap((x2, y2)), m.ap((x3, y3)), tol, 0);
                cx2 = x2;
                cy2 = y2;
                x = x3;
                y = y3;
                last = cmd.to_ascii_uppercase();
                continue;
            }
            b'Q' | b'T' => {
                let (qx, qy) = if cmd.to_ascii_uppercase() == b'Q' {
                    let (Some(a), Some(b)) = (lx.num(), lx.num()) else { break };
                    (ox + a, oy + b)
                } else if matches!(last, b'Q' | b'T') {
                    (2.0 * x - cx2, 2.0 * y - cy2)
                } else {
                    (x, y)
                };
                let (Some(a), Some(b)) = (lx.num(), lx.num()) else { break };
                let (x3, y3) = (ox + a, oy + b);
                if cur.is_empty() {
                    cur.push(m.ap((x, y)));
                }
                let c1 = (x + 2.0 / 3.0 * (qx - x), y + 2.0 / 3.0 * (qy - y));
                let c2 = (x3 + 2.0 / 3.0 * (qx - x3), y3 + 2.0 / 3.0 * (qy - y3));
                cubic(&mut cur, m.ap((x, y)), m.ap(c1), m.ap(c2), m.ap((x3, y3)), tol, 0);
                cx2 = qx;
                cy2 = qy;
                x = x3;
                y = y3;
                last = cmd.to_ascii_uppercase();
                continue;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot)) = (lx.num(), lx.num(), lx.num()) else { break };
                let (Some(large), Some(sweep)) = (lx.flag(), lx.flag()) else { break };
                let (Some(a), Some(b)) = (lx.num(), lx.num()) else { break };
                let (x3, y3) = (ox + a, oy + b);
                if cur.is_empty() {
                    cur.push(m.ap((x, y)));
                }
                arc(&mut cur, m, (x, y), rx, ry, rot, large, sweep, (x3, y3), tol);
                x = x3;
                y = y3;
            }
            b'Z' => {
                finish(&mut cur, &mut out, true);
                x = sx;
                y = sy;
                last = b'Z';
                // a number after Z is not a command: stop treating it as one
                cmd = b' ';
                continue;
            }
            _ => break,
        }
        last = cmd.to_ascii_uppercase();
        if lx.i == before {
            break;
        }
    }
    finish(&mut cur, &mut out, false);
    out
}

fn cubic(out: &mut Vec<(f32, f32)>, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), tol: f32, depth: u32) {
    // flat enough: control points close to the chord
    let (dx, dy) = (p3.0 - p0.0, p3.1 - p0.1);
    let d1 = ((p1.0 - p3.0) * dy - (p1.1 - p3.1) * dx).abs();
    let d2 = ((p2.0 - p3.0) * dy - (p2.1 - p3.1) * dx).abs();
    if depth >= 12 || (d1 + d2) * (d1 + d2) <= tol * tol * (dx * dx + dy * dy) && (dx.abs() + dy.abs() > 0.0 || (d1 + d2) < tol) {
        out.push(p3);
        return;
    }
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let (p01, p12, p23) = (mid(p0, p1), mid(p1, p2), mid(p2, p3));
    let (p012, p123) = (mid(p01, p12), mid(p12, p23));
    let p0123 = mid(p012, p123);
    cubic(out, p0, p01, p012, p0123, tol, depth + 1);
    cubic(out, p0123, p123, p23, p3, tol, depth + 1);
}

/// An elliptical arc (SVG endpoint form) as cubic pieces of at most 90°.
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Vec<(f32, f32)>, m: M, p0: (f32, f32), rx: f32, ry: f32, rot_deg: f32, large: bool, sweep: bool, p1: (f32, f32), tol: f32) {
    use core::f32::consts::PI;
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || (p0.0 == p1.0 && p0.1 == p1.1) {
        out.push(m.ap(p1));
        return;
    }
    let phi = rot_deg * PI / 180.0;
    let (sp, cp) = (libm::sinf(phi), libm::cosf(phi));
    let (dx2, dy2) = ((p0.0 - p1.0) / 2.0, (p0.1 - p1.1) / 2.0);
    let x1 = cp * dx2 + sp * dy2;
    let y1 = -sp * dx2 + cp * dy2;
    let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lam > 1.0 {
        let s = libm::sqrtf(lam);
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut co = if den == 0.0 { 0.0 } else { libm::sqrtf((num / den).max(0.0)) };
    if large == sweep {
        co = -co;
    }
    let cxp = co * rx * y1 / ry;
    let cyp = -co * ry * x1 / rx;
    let cx = cp * cxp - sp * cyp + (p0.0 + p1.0) / 2.0;
    let cy = sp * cxp + cp * cyp + (p0.1 + p1.1) / 2.0;
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let a = libm::atan2f(ux * vy - uy * vx, ux * vx + uy * vy);
        a
    };
    let t1 = ang(1.0, 0.0, (x1 - cxp) / rx, (y1 - cyp) / ry);
    let mut dt = ang((x1 - cxp) / rx, (y1 - cyp) / ry, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
    if !sweep && dt > 0.0 {
        dt -= 2.0 * PI;
    } else if sweep && dt < 0.0 {
        dt += 2.0 * PI;
    }
    let n = libm::ceilf((dt.abs() / (PI / 2.0)).max(1.0)) as usize;
    let step = dt / n as f32;
    let k = 4.0 / 3.0 * libm::tanf(step / 4.0);
    let pt = |t: f32| {
        let (s, c) = (libm::sinf(t), libm::cosf(t));
        (cx + rx * c * cp - ry * s * sp, cy + rx * c * sp + ry * s * cp)
    };
    let dpt = |t: f32| {
        let (s, c) = (libm::sinf(t), libm::cosf(t));
        (-rx * s * cp - ry * c * sp, -rx * s * sp + ry * c * cp)
    };
    let mut t = t1;
    for _ in 0..n {
        let (a, b) = (pt(t), pt(t + step));
        let (da, db) = (dpt(t), dpt(t + step));
        let c1 = (a.0 + k * da.0, a.1 + k * da.1);
        let c2 = (b.0 - k * db.0, b.1 - k * db.1);
        cubic(out, m.ap(a), m.ap(c1), m.ap(c2), m.ap(b), tol, 0);
        t += step;
    }
    // land exactly on the end point
    if let Some(l) = out.last_mut() {
        *l = m.ap(p1);
    }
}

/// Polygons covering the stroke of one polyline (all counter-clockwise, so
/// nonzero filling unites them).
fn stroke(p: &[(f32, f32)], closed: bool, hw: f32, cap: u8, out: &mut Vec<Vec<(f32, f32)>>) {
    let pts: Vec<(f32, f32)> = p.iter().copied().fold(Vec::new(), |mut v, q| {
        if v.last().map(|l: &(f32, f32)| (l.0 - q.0).abs() > 1e-4 || (l.1 - q.1).abs() > 1e-4).unwrap_or(true) {
            v.push(q);
        }
        v
    });
    if pts.len() < 2 {
        if cap == 1 && !pts.is_empty() {
            out.push(circle(pts[0], hw));
        }
        return;
    }
    let n = pts.len();
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs {
        let (mut a, mut b) = (pts[i], pts[(i + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = libm::sqrtf(dx * dx + dy * dy);
        if len < 1e-6 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        if !closed && cap == 2 {
            if i == 0 {
                a = (a.0 - ux * hw, a.1 - uy * hw);
            }
            if i == segs - 1 {
                b = (b.0 + ux * hw, b.1 + uy * hw);
            }
        }
        let (nx, ny) = (-uy * hw, ux * hw);
        out.push(ccw(vec![(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)]));
    }
    // joins (round) and round caps
    let joins = if closed { 0..n } else { 1..n - 1 };
    for i in joins {
        out.push(circle(pts[i], hw));
    }
    if !closed && cap == 1 {
        out.push(circle(pts[0], hw));
        out.push(circle(pts[n - 1], hw));
    }
}

fn ccw(mut v: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    let mut a = 0.0;
    for i in 0..v.len() {
        let (p, q) = (v[i], v[(i + 1) % v.len()]);
        a += p.0 * q.1 - q.0 * p.1;
    }
    if a < 0.0 {
        v.reverse();
    }
    v
}

fn circle(c: (f32, f32), r: f32) -> Vec<(f32, f32)> {
    let n = ((r * 2.0) as usize).clamp(8, 64);
    (0..n)
        .map(|i| {
            let t = i as f32 / n as f32 * 2.0 * core::f32::consts::PI;
            (c.0 + r * libm::cosf(t), c.1 + r * libm::sinf(t))
        })
        .collect()
}

/// A coverage mask over the part of the image the polygons touch.
struct Mask {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    cov: Vec<f32>,
}

const SUB: usize = 4;

/// Scanline rasterizer: SUB sample rows per pixel, exact horizontal
/// coverage of each span; nonzero or even-odd winding.
fn rasterize(rings: &[&[(f32, f32)]], evenodd: bool, w: usize, h: usize) -> Mask {
    let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    // edges: (y0, y1, x at y0, dx/dy, winding)
    let mut edges: Vec<(f32, f32, f32, f32, i32)> = Vec::new();
    for r in rings {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) {
                continue;
            }
            minx = minx.min(a.0);
            maxx = maxx.max(a.0);
            miny = miny.min(a.1);
            maxy = maxy.max(a.1);
            if a.1 == b.1 {
                continue;
            }
            let (p, q, dir) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
            edges.push((p.1, q.1, p.0, (q.0 - p.0) / (q.1 - p.1), dir));
        }
    }
    let x0 = (libm::floorf(minx).max(0.0) as usize).min(w);
    let y0 = (libm::floorf(miny).max(0.0) as usize).min(h);
    let x1 = ((libm::ceilf(maxx).max(0.0) as usize) + 1).min(w);
    let y1 = ((libm::ceilf(maxy).max(0.0) as usize) + 1).min(h);
    let (mw, mh) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let mut cov = vec![0.0f32; mw * mh];
    if mw == 0 || mh == 0 || edges.is_empty() {
        return Mask { x0, y0, w: mw, h: mh, cov };
    }
    edges.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(core::cmp::Ordering::Equal));
    let mut next = 0;
    let mut active: Vec<usize> = Vec::new();
    let mut xs: Vec<(f32, i32)> = Vec::new();
    let wgt = 1.0 / SUB as f32;
    for row in 0..mh {
        let line = &mut cov[row * mw..(row + 1) * mw];
        for s in 0..SUB {
            let sy = (y0 + row) as f32 + (s as f32 + 0.5) / SUB as f32;
            while next < edges.len() && edges[next].0 <= sy {
                active.push(next);
                next += 1;
            }
            active.retain(|&e| edges[e].1 > sy);
            xs.clear();
            for &e in active.iter() {
                let ed = edges[e];
                if ed.0 <= sy {
                    xs.push((ed.2 + (sy - ed.0) * ed.3, ed.4));
                }
            }
            if xs.len() < 2 {
                continue;
            }
            xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(core::cmp::Ordering::Equal));
            let mut wind = 0i32;
            let mut start = 0.0f32;
            for &(x, dir) in xs.iter() {
                let was = if evenodd { wind & 1 != 0 } else { wind != 0 };
                wind += dir;
                let is = if evenodd { wind & 1 != 0 } else { wind != 0 };
                if !was && is {
                    start = x;
                } else if was && !is {
                    span(line, start - x0 as f32, x - x0 as f32, wgt);
                }
            }
        }
    }
    Mask { x0, y0, w: mw, h: mh, cov }
}

fn span(line: &mut [f32], a: f32, b: f32, wgt: f32) {
    let n = line.len() as f32;
    let (a, b) = (a.clamp(0.0, n), b.clamp(0.0, n));
    if b <= a {
        return;
    }
    let (ia, ib) = (a as usize, b as usize);
    if ia == ib {
        line[ia.min(line.len() - 1)] += (b - a) * wgt;
        return;
    }
    line[ia] += (ia as f32 + 1.0 - a) * wgt;
    for v in line.iter_mut().take(ib).skip(ia + 1) {
        *v += wgt;
    }
    if ib < line.len() {
        line[ib] += (b - ib as f32) * wgt;
    }
}

/// Decode an SVG file: the image at up to 2x its natural size (sharp when
/// scaled down), and the natural size.
pub fn decode(data: &[u8]) -> Result<(Rgba, (u32, u32)), String> {
    let text = String::from_utf8_lossy(data);
    let d = crate::web::dom::parse(&text);
    let svg = d.find_tag("svg").ok_or("svg: no <svg> element")?;
    let (nw, nh) = natural_size(&d, svg);
    let (nw, nh) = (nw.clamp(1.0, 4096.0), nh.clamp(1.0, 4096.0));
    let s = (1024.0 / nw.max(nh)).min(2.0).max(0.05);
    let img = render(&d, svg, libm::roundf(nw * s).max(1.0) as usize, libm::roundf(nh * s).max(1.0) as usize, 0xff00_0000);
    Ok((img, (libm::roundf(nw) as u32, libm::roundf(nh) as u32)))
}

/// Self-test: shapes, paths with arcs and curves, use/symbol, currentColor.
pub fn selftest() -> Result<(), String> {
    let src = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10" viewBox="0 0 40 20">
        <defs><symbol id="s" viewBox="0 0 10 10"><rect width="10" height="10"/></symbol></defs>
        <rect x="0" y="0" width="20" height="20" fill="#ff0000"/>
        <path d="M20 0h20v20H20z M25 5h10v10H25z" fill="currentColor" fill-rule="evenodd"/>
        <circle cx="10" cy="10" r="4" fill="none" stroke="#00f" stroke-width="2"/>
        <use href="#s" x="0" y="0" width="4" height="4" fill="#0f0"/>
    </svg>"##;
    let (img, nat) = decode(src.as_bytes())?;
    if nat != (20, 10) || img.w != 40 || img.h != 20 {
        return Err(alloc::format!("size {:?} raster {}x{}", nat, img.w, img.h));
    }
    let px = |x: usize, y: usize| {
        let i = (y * img.w + x) * 4;
        (img.px[i], img.px[i + 1], img.px[i + 2], img.px[i + 3])
    };
    // red square (left), green corner from the symbol
    if px(5, 15) != (255, 0, 0, 255) {
        return Err(alloc::format!("red rect: {:?}", px(5, 15)));
    }
    if px(1, 1) != (0, 255, 0, 255) {
        return Err(alloc::format!("use/symbol: {:?}", px(1, 1)));
    }
    // evenodd hole in the right square, its frame in currentColor (black)
    if px(30, 10).3 != 0 || px(21, 1) != (0, 0, 0, 255) {
        return Err(alloc::format!("evenodd: hole {:?} frame {:?}", px(30, 10), px(21, 1)));
    }
    // the circle's stroke is blue at radius 4, its inside stays red
    let (r, _, b, _) = px(10, 6);
    if b < 200 || r > 60 {
        return Err(alloc::format!("stroke: {:?}", px(10, 6)));
    }
    if px(10, 10) != (255, 0, 0, 255) {
        return Err(alloc::format!("circle inside: {:?}", px(10, 10)));
    }
    // an arc path: a half disc
    let d = crate::web::dom::parse(r#"<svg viewBox="0 0 10 10"><path d="M0 5a5 5 0 0 1 10 0z"/></svg>"#);
    let s = d.find_tag("svg").ok_or("no svg")?;
    let img = render(&d, s, 10, 10, 0xff00_0000);
    let a = |x: usize, y: usize| img.px[(y * 10 + x) * 4 + 3];
    if a(5, 2) != 255 || a(5, 8) != 0 || a(0, 0) > 40 {
        return Err(alloc::format!("arc: {} {} {}", a(5, 2), a(5, 8), a(0, 0)));
    }
    Ok(())
}
