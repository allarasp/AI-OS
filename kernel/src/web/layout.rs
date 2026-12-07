//! Layout: turns the DOM + computed styles into positioned boxes and text
//! (a display list). Implements block flow with sibling margin collapsing,
//! inline formatting (line breaking, alignment, inline boxes with padding
//! and backgrounds), inline-block and shrink-to-fit, flexbox (row/column,
//! wrap, grow/shrink, justify/align, gap, order), a simple grid (column
//! templates incl. fr and auto-fill), tables (auto column widths, colspan),
//! list markers, relative/absolute/fixed positioning, overflow clipping
//! and images. Floats are placed like inline blocks (side by side).

use super::dom::{Dom, Kind, NodeId};
use super::style::{Align, Display, Float, Position, Rgba, Style, WhiteSpace};
use crate::gfx::font::{self, Face};
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

#[derive(Clone, Debug)]
pub enum Item {
    Rect { x: i32, y: i32, w: i32, h: i32, color: Rgba, radius: i32 },
    Border { x: i32, y: i32, w: i32, h: i32, bw: [i32; 4], colors: [Rgba; 4], radius: i32 },
    Text { x: i32, y: i32, text: String, color: Rgba, face: Face, px: u16, underline: bool, strike: bool },
    Image { x: i32, y: i32, w: i32, h: i32, src: String },
    /// an image used as a mask: `color` shows through its alpha
    Mask { x: i32, y: i32, w: i32, h: i32, src: String, color: Rgba },
    /// pixels made during layout (inline SVG), drawn with alpha
    Raster { x: i32, y: i32, w: i32, h: i32, img: Arc<crate::web::image::Rgba>, opacity: u8 },
    ClipPush { x: i32, y: i32, w: i32, h: i32 },
    ClipPop,
}

impl Item {
    fn shift(&mut self, dx: i32, dy: i32) {
        match self {
            Item::Rect { x, y, .. } | Item::Border { x, y, .. } | Item::Text { x, y, .. } | Item::Image { x, y, .. } | Item::Mask { x, y, .. } | Item::Raster { x, y, .. } | Item::ClipPush { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Item::ClipPop => {}
        }
    }
}

/// A form control's box on the page.
#[derive(Clone, Debug)]
pub struct FieldBox {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub node: NodeId,
}

#[derive(Default, Clone)]
pub struct Frag {
    pub items: Vec<Item>,
    /// floats: painted after the in-flow blocks of their formatting context
    pub top: Vec<Item>,
    /// (x, y, w, h, href)
    pub links: Vec<(i32, i32, i32, i32, String)>,
    pub fields: Vec<FieldBox>,
    /// element boxes (node, x, y, w, h), children before their parents:
    /// for scripts (getBoundingClientRect) and finding what was clicked
    pub boxes: Vec<(NodeId, i32, i32, i32, i32)>,
}

impl Frag {
    fn shift(&mut self, dx: i32, dy: i32) {
        if dx == 0 && dy == 0 {
            return;
        }
        for i in self.items.iter_mut().chain(self.top.iter_mut()) {
            i.shift(dx, dy);
        }
        for l in self.links.iter_mut() {
            l.0 += dx;
            l.1 += dy;
        }
        for f in self.fields.iter_mut() {
            f.x += dx;
            f.y += dy;
        }
        for b in self.boxes.iter_mut() {
            b.1 += dx;
            b.2 += dy;
        }
    }
    fn append(&mut self, mut o: Frag, dx: i32, dy: i32) {
        o.shift(dx, dy);
        self.items.append(&mut o.items);
        self.top.append(&mut o.top);
        self.links.append(&mut o.links);
        self.fields.append(&mut o.fields);
        self.boxes.append(&mut o.boxes);
    }
}

pub struct Page {
    pub frag: Frag,
    pub height: i32,
    pub width: i32,
    pub bg: Rgba,
}

/// Computed styles for every element (None = not rendered) and the
/// ::before / ::after pseudo-elements that have content.
pub struct Styles {
    pub of: Vec<Option<Arc<Style>>>,
    pub before: BTreeMap<NodeId, Arc<Style>>,
    pub after: BTreeMap<NodeId, Arc<Style>>,
}

pub fn compute_styles(sheet: &super::css::Sheet, d: &Dom, media: super::css::Media) -> Styles {
    let mut styles = Styles { of: alloc::vec![None; d.nodes.len()], before: BTreeMap::new(), after: BTreeMap::new() };
    let mut root = Style::initial();
    root.display = Display::Block;
    style_tree(sheet, d, media, &mut styles, alloc::vec![(d.html, Arc::new(root))]);
    styles
}

/// Restyle only the subtrees under `roots` (a script changed them).
/// Returns false when a full restyle is needed instead.
pub fn restyle(sheet: &super::css::Sheet, d: &Dom, media: super::css::Media, styles: &mut Styles, roots: &[NodeId]) -> bool {
    styles.of.resize(d.nodes.len(), None);
    let mut roots: Vec<NodeId> = roots.iter().copied().filter(|&r| r < d.nodes.len() && d.contains(d.html, r)).collect();
    roots.sort_unstable();
    roots.dedup();
    // drop roots inside other roots
    let all = roots.clone();
    roots.retain(|&r| !all.iter().any(|&o| o != r && d.contains(o, r)));
    if roots.len() > 400 {
        return false;
    }
    for r in roots {
        // clear the old styles of the subtree
        let mut st = alloc::vec![r];
        while let Some(x) = st.pop() {
            styles.of[x] = None;
            styles.before.remove(&x);
            styles.after.remove(&x);
            st.extend(d.nodes[x].children.iter().copied());
        }
        let Some(parent) = d.parent(r).and_then(|p| styles.of[p].clone()) else { continue };
        match &d.nodes[r].kind {
            Kind::Text(_) => styles.of[r] = Some(parent),
            Kind::Element(_) => style_tree(sheet, d, media, styles, alloc::vec![(r, parent)]),
            _ => {}
        }
    }
    true
}

fn style_tree(sheet: &super::css::Sheet, d: &Dom, media: super::css::Media, styles: &mut Styles, mut st: Vec<(NodeId, Arc<Style>)>) {
    let Styles { of, before, after } = styles;
    while let Some((n, parent)) = st.pop() {
        if d.elem(n).is_none() {
            continue;
        }
        let mut s = super::style::compute(sheet, d, n, &parent, media, None);
        if n == d.html || n == d.body {
            if s.display == Display::Inline {
                s.display = Display::Block;
            }
        }
        if s.display == Display::None {
            continue;
        }
        let s = Arc::new(s);
        for (pe, map) in [("before", &mut *before), ("after", &mut *after)] {
            let ps = super::style::compute(sheet, d, n, &s, media, Some(pe));
            if ps.content.as_ref().map(|c| !c.is_empty()).unwrap_or(false) && ps.display != Display::None {
                map.insert(n, Arc::new(ps));
            }
        }
        for &c in d.nodes[n].children.iter().rev() {
            match &d.nodes[c].kind {
                Kind::Element(_) => st.push((c, s.clone())),
                Kind::Text(_) => of[c] = Some(s.clone()),
                _ => {}
            }
        }
        of[n] = Some(s);
    }
}

fn face_of(s: &Style) -> Face {
    Face { family: s.family, bold: s.bold, italic: s.italic }
}

fn px_of(s: &Style) -> u16 {
    (s.font_size + 0.5).clamp(6.0, 120.0) as u16
}

/// (line height, ascent, descent) for text in this style.
fn line_metrics(s: &Style) -> (f32, f32, f32) {
    let (a, d, normal) = font::metrics(face_of(s), px_of(s));
    let lh = s.line_height.unwrap_or(normal as f32).max(1.0);
    (lh, a as f32, d as f32)
}

fn is_block_level(s: &Style) -> bool {
    matches!(s.display, Display::Block | Display::ListItem | Display::Flex | Display::Grid | Display::Table | Display::TableCaption | Display::TableRowGroup | Display::TableRow | Display::TableCell) && s.float == Float::None
}

fn out_of_flow(s: &Style) -> bool {
    matches!(s.position, Position::Absolute | Position::Fixed)
}

/// Image size hint: (natural w, h) once loaded.
pub type ImgSize<'a> = &'a dyn Fn(&str) -> Option<(u32, u32)>;

struct Ctx<'a> {
    d: &'a Dom,
    st: &'a Styles,
    img: ImgSize<'a>,
    values: &'a BTreeMap<NodeId, String>,
    focus: Option<NodeId>,
    out: Frag,
    vw: f32,
    vh: f32,
    /// absolutely positioned boxes waiting for their containing block
    abs: Vec<Vec<(NodeId, f32, f32)>>,
    intrinsic: BTreeMap<NodeId, (f32, f32)>,
    budget: usize,
    /// the parent of the next block box has text-align: -webkit-center
    centre_next: bool,
    /// floats of the block container being laid out (content coordinates)
    fl: Vec<Fl>,
    /// floats handed to the next block box (its parent's coordinates,
    /// relative to the box's margin-box top-left); None = it starts a new
    /// block formatting context
    fl_in: Option<Vec<Fl>>,
    /// floats a non-BFC block box hands back (same coordinates)
    fl_out: Option<Vec<Fl>>,
}

/// Image source of an <img> (srcset closest to 800 px, lazy attributes, src).
pub fn img_src(e: &super::dom::Element) -> Option<String> {
    let usable = |u: &str| {
        let l = u.to_ascii_lowercase();
        let path = l.split('?').next().unwrap_or("");
        !u.is_empty() && !l.starts_with("data:") && !path.ends_with(".svg") && !path.ends_with(".webp")
    };
    for set in ["data-srcset", "srcset"] {
        if let Some(ss) = e.attr(set) {
            let mut best: Option<(u32, String)> = None;
            for cand in ss.split(',') {
                let mut it = cand.split_whitespace();
                let Some(u) = it.next() else { continue };
                if !usable(u) {
                    continue;
                }
                let d = it.next().unwrap_or("1x");
                let width = if let Some(w) = d.strip_suffix('w') { w.parse().unwrap_or(800) } else { d.trim_end_matches('x').parse::<f32>().map(|x| (x * 400.0) as u32).unwrap_or(400) };
                let score = width.abs_diff(800);
                if best.as_ref().map(|b| score < b.0).unwrap_or(true) {
                    best = Some((score, u.to_string()));
                }
            }
            if let Some((_, u)) = best {
                return Some(u);
            }
        }
    }
    for a in ["data-src", "data-lazy-src", "data-original", "src"] {
        if let Some(u) = e.attr(a) {
            if usable(u.trim()) {
                return Some(u.trim().to_string());
            }
        }
    }
    None
}

#[derive(Clone)]
enum In {
    Text { text: String, style: Arc<Style>, link: Option<String> },
    Atomic { frag: Frag, w: f32, h: f32, ml: f32, mr: f32, link: Option<String> },
    Break,
    Open { style: Arc<Style>, extra: f32 },
    Close { style: Arc<Style>, extra: f32 },
}

/// A float in the coordinates of the block container's content box.
#[derive(Clone, Copy, Debug)]
struct Fl {
    left: bool,
    x0: f32,
    x1: f32,
    top: f32,
    bottom: f32,
}

fn translate(v: &[Fl], dx: f32, dy: f32) -> Vec<Fl> {
    v.iter().map(|f| Fl { left: f.left, x0: f.x0 + dx, x1: f.x1 + dx, top: f.top + dy, bottom: f.bottom + dy }).collect()
}

/// (left inset, right inset) that floats take from a container `w` wide
/// over [top, bottom); and the lowest bottom among the floats overlapping.
fn insets(fl: &[Fl], w: f32, top: f32, bottom: f32) -> (f32, f32, Option<f32>) {
    let (mut l, mut r, mut low): (f32, f32, Option<f32>) = (0.0, 0.0, None);
    for f in fl {
        if f.bottom > top && f.top < bottom.max(top + 0.5) {
            if f.left {
                l = l.max(f.x1);
            } else {
                r = r.max(w - f.x0);
            }
            low = Some(low.map(|b: f32| b.min(f.bottom)).unwrap_or(f.bottom));
        }
    }
    (l.max(0.0), r.max(0.0), low)
}

struct Edge {
    l: f32,
    r: f32,
    t: f32,
    b: f32,
}

impl<'a> Ctx<'a> {
    fn style(&self, n: NodeId) -> Option<Arc<Style>> {
        self.st.of.get(n).and_then(|s| s.clone())
    }

    fn pad(s: &Style, cw: f32) -> Edge {
        Edge { t: s.padding[0].get(cw, 0.0), r: s.padding[1].get(cw, 0.0), b: s.padding[2].get(cw, 0.0), l: s.padding[3].get(cw, 0.0) }
    }

    fn bord(s: &Style) -> Edge {
        Edge { t: s.border_w[0], r: s.border_w[1], b: s.border_w[2], l: s.border_w[3] }
    }

    fn margin(s: &Style, cw: f32) -> Edge {
        Edge { t: s.margin[0].get(cw, 0.0), r: s.margin[1].get(cw, 0.0), b: s.margin[2].get(cw, 0.0), l: s.margin[3].get(cw, 0.0) }
    }

    /// Children of `n` with display: contents flattened.
    fn kids(&self, n: NodeId) -> Vec<NodeId> {
        let mut v = Vec::new();
        for &c in &self.d.nodes[n].children {
            match &self.d.nodes[c].kind {
                Kind::Element(_) => match self.style(c) {
                    Some(s) if s.display == Display::Contents => v.extend(self.kids(c)),
                    Some(_) => v.push(c),
                    None => {}
                },
                Kind::Text(_) => v.push(c),
                _ => {}
            }
        }
        v
    }

    fn has_block_child(&self, n: NodeId) -> bool {
        self.kids(n).iter().any(|&c| self.d.elem(c).is_some() && self.style(c).map(|s| is_block_level(&s) && !out_of_flow(&s)).unwrap_or(false))
    }

    /// Does this element establish a block-level box in flow?
    fn block_level(&self, n: NodeId) -> bool {
        let Some(s) = self.style(n) else { return false };
        if self.d.elem(n).is_none() || out_of_flow(&s) {
            return false;
        }
        if is_block_level(&s) {
            return true;
        }
        // an inline element holding blocks is laid out as a block
        s.display == Display::Inline && self.has_block_child(n)
    }

    // ------------------------------------------------------- intrinsic

    /// (min-content, max-content) width of an element's border box.
    fn intrinsic(&mut self, n: NodeId) -> (f32, f32) {
        if let Some(v) = self.intrinsic.get(&n) {
            return *v;
        }
        let Some(s) = self.style(n) else { return (0.0, 0.0) };
        let pb = {
            let p = Self::pad(&s, 0.0);
            let b = Self::bord(&s);
            p.l + p.r + b.l + b.r
        };
        if let Some(w) = (!s.width.auto && s.width.pct == 0.0).then(|| s.width.px) {
            let w = if s.border_box { w } else { w + pb };
            self.intrinsic.insert(n, (w, w));
            return (w, w);
        }
        let tag = self.d.tag(n);
        if tag == "img" || tag == "video" || tag == "svg" || tag == "canvas" || tag == "iframe" {
            let (w, _) = self.replaced_size(n, &s, 0.0);
            self.intrinsic.insert(n, (w + pb, w + pb));
            return (w + pb, w + pb);
        }
        if matches!(tag, "input" | "button" | "select" | "textarea") {
            let w = self.control_size(n, &s).0 + pb;
            self.intrinsic.insert(n, (w, w));
            return (w, w);
        }
        let (mut mn, mut mx) = (0.0f32, 0.0f32);
        let mut line = 0.0f32;
        let flex_row = matches!(s.display, Display::Flex | Display::InlineFlex) && s.flex_row;
        let kids = self.kids(n);
        let gap = if flex_row { s.gap_col } else { 0.0 };
        let mut first = true;
        for c in kids {
            if let Some(t) = self.d.text(c) {
                let cs = self.style(c).unwrap_or_else(|| s.clone());
                let (a, b) = self.text_intrinsic(t, &cs);
                mn = mn.max(a);
                line += b;
                continue;
            }
            let Some(cs) = self.style(c) else { continue };
            if out_of_flow(&cs) {
                continue;
            }
            let (a, b) = self.intrinsic(c);
            let m = Self::margin(&cs, 0.0);
            let (a, b) = (a + m.l + m.r, b + m.l + m.r);
            if flex_row {
                mn = mn.max(a);
                mx += b + if first { 0.0 } else { gap };
                first = false;
            } else if is_block_level(&cs) || self.block_level(c) {
                mx = mx.max(line);
                line = 0.0;
                mn = mn.max(a);
                mx = mx.max(b);
            } else {
                mn = mn.max(a);
                line += b;
            }
        }
        mx = mx.max(line).max(mn);
        let r = (mn + pb, mx + pb);
        self.intrinsic.insert(n, r);
        r
    }

    fn text_intrinsic(&self, t: &str, s: &Style) -> (f32, f32) {
        let f = face_of(s);
        let px = px_of(s);
        let text = transform(t, s.upper);
        match s.white_space {
            WhiteSpace::Pre | WhiteSpace::NoWrap => {
                let w = text.lines().map(|l| font::width_f(f, px, l)).fold(0.0f32, f32::max);
                (w, w)
            }
            _ => {
                let collapsed = super::dom::collapse(&text);
                let mx = font::width_f(f, px, &collapsed);
                let mn = collapsed.split(' ').map(|w| font::width_f(f, px, w)).fold(0.0f32, f32::max);
                (mn, mx + if t.ends_with(char::is_whitespace) { font::width_f(f, px, " ") } else { 0.0 })
            }
        }
    }

    // ---------------------------------------------------------- replaced

    /// Content size of an image-like element for a containing width.
    fn replaced_size(&self, n: NodeId, s: &Style, cw: f32) -> (f32, f32) {
        let e = self.d.elem(n).unwrap();
        let attr = |k: &str| e.attr(k).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok());
        let natural = if e.tag == "img" { img_src(e).and_then(|u| (self.img)(&u)).map(|(w, h)| (w as f32, h as f32)) } else { None };
        let (aw, ah) = (attr("width"), attr("height"));
        let ratio = natural.map(|(w, h)| h / w.max(1.0)).or(match (aw, ah) {
            (Some(w), Some(h)) if w > 0.0 => Some(h / w),
            _ => None,
        });
        let css_w = (!s.width.auto).then(|| s.width.get(cw, 0.0));
        let css_h = (!s.height.auto && !s.height.is_pct()).then(|| s.height.px);
        let (mut w, mut h) = match (css_w, css_h) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, ratio.map(|r| w * r).or(ah).unwrap_or(w * 0.75)),
            (None, Some(h)) => (ratio.map(|r| h / r.max(0.01)).or(aw).unwrap_or(h), h),
            (None, None) => {
                let w = natural.map(|n| n.0).or(aw).unwrap_or(if e.tag == "img" { 0.0 } else { 300.0 });
                (w, ratio.map(|r| w * r).or(ah).unwrap_or(if e.tag == "img" { 0.0 } else { 150.0 }))
            }
        };
        if !s.max_width.auto && cw > 0.0 {
            let mw = s.max_width.get(cw, w);
            if w > mw {
                h = h * mw / w.max(1.0);
                w = mw;
            }
        }
        if !s.max_height.auto && !s.max_height.is_pct() && h > s.max_height.px {
            let mh = s.max_height.px;
            w = w * mh / h.max(1.0);
            h = mh;
        }
        (w.max(0.0), h.max(0.0))
    }

    fn control_size(&self, n: NodeId, s: &Style) -> (f32, f32) {
        let e = self.d.elem(n).unwrap();
        let f = face_of(s);
        let px = px_of(s);
        let (lh, _, _) = line_metrics(s);
        let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
        if e.tag == "input" && (ty == "checkbox" || ty == "radio") {
            return (13.0, 13.0);
        }
        let label = self.control_label(n);
        let text_w = font::width_f(f, px, &label);
        let w = match e.tag.as_str() {
            "button" => text_w,
            "select" => text_w + 18.0,
            "textarea" => font::width_f(f, px, "m") * e.attr("cols").and_then(|c| c.parse().ok()).unwrap_or(20.0),
            _ if matches!(ty.as_str(), "submit" | "button" | "reset") => text_w,
            _ => font::width_f(f, px, "m") * e.attr("size").and_then(|c| c.parse().ok()).unwrap_or(16.0),
        };
        let h = if e.tag == "textarea" { lh * e.attr("rows").and_then(|c| c.parse().ok()).unwrap_or(2.0) } else { lh };
        (w, h)
    }

    /// Text a control shows.
    fn control_label(&self, n: NodeId) -> String {
        let e = self.d.elem(n).unwrap();
        let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
        match e.tag.as_str() {
            "button" => super::dom::collapse(&self.d.text_content(n)),
            "select" => {
                let opts: Vec<NodeId> = self.d.elements().into_iter().filter(|&o| self.d.tag(o) == "option" && self.is_inside(o, n)).collect();
                let chosen = self.values.get(&n).cloned();
                let sel = opts.iter().find(|&&o| chosen.as_deref().map(|c| self.d.elem(o).and_then(|e| e.attr("value")).map(|v| v == c).unwrap_or(false)).unwrap_or(false) || (chosen.is_none() && self.d.elem(o).and_then(|e| e.attr("selected")).is_some())).or(opts.first());
                sel.map(|&o| super::dom::collapse(&self.d.text_content(o))).unwrap_or_default()
            }
            _ if matches!(ty.as_str(), "submit" | "button" | "reset") => e.attr("value").map(|v| v.to_string()).unwrap_or_else(|| String::from(if ty == "reset" { "Reset" } else { "Submit" })),
            "textarea" => self.values.get(&n).cloned().unwrap_or_else(|| self.d.text_content(n)),
            _ => {
                let v = self.values.get(&n).cloned().unwrap_or_else(|| e.attr("value").unwrap_or("").to_string());
                if ty == "password" {
                    v.chars().map(|_| '•').collect()
                } else {
                    v
                }
            }
        }
    }

    fn is_inside(&self, mut n: NodeId, anc: NodeId) -> bool {
        while let Some(p) = self.d.parent(n) {
            if p == anc {
                return true;
            }
            n = p;
        }
        false
    }

    // ------------------------------------------------------------ boxes

    /// Lay out element `n` as a block-level box whose margin box starts at
    /// (0, 0) with `cw` available. Returns the fragment, the border-box
    /// size and its offset inside the margin box.
    fn layout_box(&mut self, n: NodeId, cw: f32, ch: Option<f32>, shrink: bool, forced_w: Option<f32>, forced_h: Option<f32>) -> (Frag, f32, f32, Edge) {
        let s = self.style(n).unwrap();
        let parent_centres = core::mem::take(&mut self.centre_next);
        let fl_in = self.fl_in.take();
        self.fl_out = None;
        let m = Self::margin(&s, cw);
        let p = Self::pad(&s, cw);
        let b = Self::bord(&s);
        let pb_w = p.l + p.r + b.l + b.r;
        let pb_h = p.t + p.b + b.t + b.b;
        let is_replaced = matches!(self.d.tag(n), "img" | "video" | "svg" | "canvas" | "iframe" | "input" | "button" | "select" | "textarea");
        // used border-box width
        let avail = (cw - m.l - m.r).max(0.0);
        let mut w = if let Some(fw) = forced_w {
            fw
        } else if !s.width.auto {
            let v = s.width.get(cw, 0.0);
            if s.border_box { v } else { v + pb_w }
        } else if is_replaced {
            let content = if matches!(self.d.tag(n), "input" | "button" | "select" | "textarea") { self.control_size(n, &s).0 } else { self.replaced_size(n, &s, cw).0 };
            content + pb_w
        } else if shrink {
            let (mn, mx) = self.intrinsic(n);
            mx.min(avail).max(mn)
        } else {
            avail
        };
        if forced_w.is_none() {
            if !s.max_width.auto {
                let v = s.max_width.get(cw, w);
                let v = if s.border_box { v } else { v + pb_w };
                w = w.min(v);
            }
            let mn = s.min_width.get(cw, 0.0);
            let mn = if s.border_box || mn == 0.0 { mn } else { mn + pb_w };
            w = w.max(mn);
        }
        let w = w.max(pb_w);
        // auto horizontal margins centre a block with a set width
        let mut m = m;
        if !shrink && forced_w.is_none() && (!s.width.auto || !s.max_width.auto || is_replaced || s.display == Display::Table) && is_block_level(&s) {
            let free = cw - w - m.l - m.r;
            if free > 0.0 {
                // text-align: -webkit-center (<center>, align=center) centres blocks
                let centre = parent_centres && !s.margin[3].auto && !s.margin[1].auto && s.margin[3].px == 0.0 && s.margin[1].px == 0.0;
                match (s.margin[3].auto || centre, s.margin[1].auto || centre) {
                    (true, true) => {
                        m.l += free / 2.0;
                    }
                    (true, false) => m.l += free,
                    _ => {}
                }
            }
        }
        let inner_w = (w - pb_w).max(0.0);
        let explicit_h = forced_h.or_else(|| if !s.height.auto && (!s.height.is_pct() || ch.is_some()) {
            let v = s.height.get(ch.unwrap_or(0.0), 0.0);
            Some(if s.border_box { v } else { v + pb_h })
        } else {
            None
        });
        let inner_h_def = explicit_h.map(|h| (h - pb_h).max(0.0));
        let positioned = s.position != Position::Static;
        if positioned {
            self.abs.push(Vec::new());
        }
        let mut f = Frag::default();
        let bg_at = f.items.len();
        f.items.push(Item::Rect { x: 0, y: 0, w: 0, h: 0, color: 0, radius: 0 });
        let cx = m.l + b.l + p.l;
        let cy = m.t + b.t + p.t;
        if s.clip {
            f.items.push(Item::ClipPush { x: (m.l + b.l) as i32, y: (m.t + b.t) as i32, w: (w - b.l - b.r) as i32, h: 0 });
        }
        // content
        // a plain block in flow shares its parent's floats; anything else
        // (overflow clip, flex/grid/table, floats, inline-blocks...) starts
        // a new block formatting context that contains its own floats
        let shares = fl_in.is_some() && !s.clip && matches!(s.display, Display::Block | Display::ListItem) && s.float == Float::None && !out_of_flow(&s);
        let saved_fl = core::mem::take(&mut self.fl);
        let mut fl_back: Option<Vec<Fl>> = None;
        let content_h = if is_replaced {
            let tag = self.d.tag(n).to_string();
            let (rw, rh) = if matches!(tag.as_str(), "input" | "button" | "select" | "textarea") { self.control_size(n, &s) } else { self.replaced_size(n, &s, cw) };
            let rh = if let Some(ih) = inner_h_def { ih } else if !s.width.auto && rw > 0.0 && tag == "img" { rh * inner_w / rw } else { rh };
            self.replaced(&mut f, n, &s, cx, cy, inner_w, rh);
            rh
        } else {
            let saved = core::mem::take(&mut self.out);
            let h = match s.display {
                Display::Flex | Display::InlineFlex => self.flex(n, &s, inner_w, inner_h_def),
                Display::Grid => self.grid(n, &s, inner_w, inner_h_def),
                Display::Table => self.table(n, &s, inner_w),
                _ => {
                    self.fl = if shares { translate(fl_in.as_deref().unwrap_or(&[]), -cx, -cy) } else { Vec::new() };
                    let hh = self.flow(n, &s, inner_w, inner_h_def, !shares);
                    if shares {
                        fl_back = Some(translate(&self.fl, cx, cy));
                    }
                    hh
                }
            };
            let inner = core::mem::replace(&mut self.out, saved);
            f.append(inner, cx as i32, cy as i32);
            h
        };
        self.fl = saved_fl;
        let mut h = match explicit_h {
            Some(h) => h,
            None => content_h + pb_h,
        };
        if explicit_h.is_none() {
            if !s.min_height.auto && (!s.min_height.is_pct() || ch.is_some()) {
                let v = s.min_height.get(ch.unwrap_or(0.0), 0.0);
                h = h.max(if s.border_box { v } else { v + pb_h });
            }
        }
        if !s.max_height.auto && !s.max_height.is_pct() {
            let v = s.max_height.px;
            h = h.min(if s.border_box { v } else { v + pb_h });
        }
        // background and border now that the size is known
        let (bx, by) = ((m.l) as i32, (m.t) as i32);
        if !s.hidden {
            if let Some(u) = &s.mask_image {
                // the background colour shows only through the mask
                if s.bg >> 24 != 0 {
                    f.items[bg_at] = Item::Mask { x: bx, y: by, w: w as i32, h: h as i32, src: u.clone(), color: s.bg };
                }
            } else if s.bg >> 24 != 0 {
                f.items[bg_at] = Item::Rect { x: bx, y: by, w: w as i32, h: h as i32, color: s.bg, radius: s.radius as i32 };
            }
            if b.l + b.r + b.t + b.b > 0.0 {
                let border = Item::Border { x: bx, y: by, w: w as i32, h: h as i32, bw: [b.t as i32, b.r as i32, b.b as i32, b.l as i32], colors: s.border_c, radius: s.radius as i32 };
                f.items.insert(bg_at + 1, border);
            }
            if let Some(u) = &s.bg_image {
                f.items.insert(bg_at + 1, Item::Image { x: bx + b.l as i32, y: by + b.t as i32, w: (w - b.l - b.r) as i32, h: (h - b.t - b.b) as i32, src: u.clone() });
            }
        }
        if !shares {
            // a formatting context paints its floats above its own blocks
            let mut t = core::mem::take(&mut f.top);
            f.items.append(&mut t);
        }
        if s.clip {
            if let Some(Item::ClipPush { h: ch, .. }) = f.items.iter_mut().skip(bg_at).find(|i| matches!(i, Item::ClipPush { .. })) {
                *ch = (h - b.t - b.b) as i32;
            }
            f.items.push(Item::ClipPop);
        }
        // absolutely positioned descendants with this box as container
        if positioned {
            let list = self.abs.pop().unwrap_or_default();
            let cb = (m.l + b.l, m.t + b.t, w - b.l - b.r, h - b.t - b.b);
            for (an, sx, sy) in list {
                let af = self.place_abs(an, cb, sx + cx, sy + cy);
                f.append(af, 0, 0);
            }
        }
        if s.opacity < 0.999 {
            // opacity applies to the whole subtree
            if s.opacity < 0.02 {
                f.items.retain(|i| matches!(i, Item::ClipPush { .. } | Item::ClipPop));
                f.top.clear();
                f.links.clear();
                f.fields.clear();
            } else {
                for it in f.items.iter_mut().chain(f.top.iter_mut()) {
                    match it {
                        Item::Rect { color, .. } | Item::Text { color, .. } | Item::Mask { color, .. } => *color = alpha(*color, s.opacity),
                        Item::Border { colors, .. } => *colors = colors.map(|c| alpha(c, s.opacity)),
                        Item::Raster { opacity, .. } => *opacity = (*opacity as f32 * s.opacity.clamp(0.0, 1.0)) as u8,
                        _ => {}
                    }
                }
            }
        }
        if s.hidden {
            // keep the space; drop own text/backgrounds but children that
            // are visible again would need per-item flags: drop everything
            f.items.retain(|i| matches!(i, Item::ClipPush { .. } | Item::ClipPop));
            f.top.clear();
            f.links.clear();
        }
        if s.position == Position::Relative || s.position == Position::Sticky {
            let dx = if !s.inset[3].auto { s.inset[3].get(cw, 0.0) } else if !s.inset[1].auto { -s.inset[1].get(cw, 0.0) } else { 0.0 };
            let dy = if !s.inset[0].auto { s.inset[0].get(ch.unwrap_or(0.0), 0.0) } else if !s.inset[2].auto { -s.inset[2].get(ch.unwrap_or(0.0), 0.0) } else { 0.0 };
            f.shift(dx as i32, dy as i32);
        }
        if let Some((tx, ty)) = s.translate {
            f.shift(tx.get(w, 0.0) as i32, ty.get(h, 0.0) as i32);
        }
        f.boxes.push((n, bx, by, w as i32, h as i32));
        if let Some(e) = self.d.elem(n) {
            if e.tag == "a" {
                if let Some(href) = e.attr("href") {
                    f.links.push((bx, by, w as i32, h as i32, href.to_string()));
                }
            }
        }
        // list marker
        if s.display == Display::ListItem && s.list_style != 0 {
            let marker = match s.list_style {
                2 => alloc::format!("{}.", self.d.sibling_pos(n).0),
                3 => String::from("◦"),
                4 => String::from("▪"),
                _ => String::from("•"),
            };
            let (lh, a, de) = line_metrics(&s);
            let mw = font::width_f(face_of(&s), px_of(&s), &marker);
            let ty = cy + (lh - a - de) / 2.0;
            f.items.push(Item::Text { x: (cx - mw - 8.0) as i32, y: ty as i32, text: marker, color: s.color, face: face_of(&s), px: px_of(&s), underline: false, strike: false });
        }
        let _ = inner_w;
        self.fl_out = fl_back;
        (f, w, h, Edge { l: m.l, r: m.r, t: m.t, b: m.b })
    }

    fn place_abs(&mut self, n: NodeId, cb: (f32, f32, f32, f32), sx: f32, sy: f32) -> Frag {
        let s = self.style(n).unwrap();
        let (cbx, cby, cbw, cbh) = if s.position == Position::Fixed { (0.0, 0.0, self.vw, self.vh) } else { cb };
        let l = (!s.inset[3].auto).then(|| s.inset[3].get(cbw, 0.0));
        let r = (!s.inset[1].auto).then(|| s.inset[1].get(cbw, 0.0));
        let t = (!s.inset[0].auto).then(|| s.inset[0].get(cbh, 0.0));
        let bo = (!s.inset[2].auto).then(|| s.inset[2].get(cbh, 0.0));
        let fw = if s.width.auto {
            match (l, r) {
                (Some(l), Some(r)) => Some((cbw - l - r).max(0.0)),
                _ => None,
            }
        } else {
            None
        };
        let fh = if s.height.auto {
            match (t, bo) {
                (Some(t), Some(b)) => Some((cbh - t - b).max(0.0)),
                _ => None,
            }
        } else {
            None
        };
        let (mut f, w, h, m) = self.layout_box(n, cbw, Some(cbh), fw.is_none(), fw.map(|v| v - 0.0), fh);
        let x = match (l, r) {
            (Some(l), _) => cbx + l,
            (None, Some(r)) => cbx + cbw - r - w - m.l - m.r,
            _ => sx,
        };
        let y = match (t, bo) {
            (Some(t), _) => cby + t,
            (None, Some(b)) => cby + cbh - b - h - m.t - m.b,
            _ => sy,
        };
        f.shift(x as i32, y as i32);
        f
    }

    fn replaced(&mut self, f: &mut Frag, n: NodeId, s: &Style, x: f32, y: f32, w: f32, h: f32) {
        let e = self.d.elem(n).unwrap();
        match e.tag.as_str() {
            "img" => {
                if let Some(src) = img_src(e) {
                    if w > 0.0 && h > 0.0 {
                        f.items.push(Item::Image { x: x as i32, y: y as i32, w: w as i32, h: h as i32, src });
                    }
                }
            }
            "svg" => {
                let (iw, ih) = ((w + 0.5) as usize, (h + 0.5) as usize);
                if iw > 0 && ih > 0 && iw * ih <= 4_000_000 {
                    let img = crate::web::svg::render(self.d, n, iw, ih, s.color | 0xff00_0000);
                    f.items.push(Item::Raster { x: x as i32, y: y as i32, w: iw as i32, h: ih as i32, img: Arc::new(img), opacity: 255 });
                }
            }
            "input" | "button" | "select" | "textarea" => {
                let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
                if e.tag == "input" && (ty == "checkbox" || ty == "radio") {
                    let on = self.values.get(&n).map(|v| v == "on").unwrap_or(e.attr("checked").is_some());
                    f.items.push(Item::Rect { x: x as i32, y: y as i32, w: w as i32, h: h as i32, color: 0xffffffff, radius: if ty == "radio" { 7 } else { 2 } });
                    f.items.push(Item::Border { x: x as i32, y: y as i32, w: w as i32, h: h as i32, bw: [1; 4], colors: [0xff767676; 4], radius: if ty == "radio" { 7 } else { 2 } });
                    if on {
                        f.items.push(Item::Rect { x: x as i32 + 3, y: y as i32 + 3, w: w as i32 - 6, h: h as i32 - 6, color: 0xff1a73e8, radius: if ty == "radio" { 4 } else { 1 } });
                    }
                } else {
                    let label = self.control_label(n);
                    let placeholder = label.is_empty() && e.attr("placeholder").is_some();
                    let shown = if placeholder { e.attr("placeholder").unwrap_or("").to_string() } else { label };
                    let color = if placeholder { alpha(s.color, 0.5) } else { s.color };
                    let (lh, a, d) = line_metrics(s);
                    let ty_ = y + ((lh.min(h)) - a - d) / 2.0;
                    f.items.push(Item::ClipPush { x: x as i32, y: y as i32, w: w as i32 + 1, h: h as i32 + 1 });
                    let end = font::width(face_of(s), px_of(s), &shown);
                    f.items.push(Item::Text { x: x as i32, y: ty_ as i32, text: shown, color, face: face_of(s), px: px_of(s), underline: false, strike: false });
                    if e.tag == "select" {
                        f.items.push(Item::Text { x: (x + w - 12.0) as i32, y: ty_ as i32, text: "▾".into(), color: s.color, face: face_of(s), px: px_of(s), underline: false, strike: false });
                    }
                    if self.focus == Some(n) {
                        f.items.push(Item::Rect { x: x as i32 + end + 1, y: ty_ as i32, w: 1, h: (a + d) as i32, color: s.color, radius: 0 });
                    }
                    f.items.push(Item::ClipPop);
                }
                f.fields.push(FieldBox { x: x as i32 - 4, y: y as i32 - 3, w: w as i32 + 8, h: h as i32 + 6, node: n });
            }
            _ => {
                // video/iframe/canvas/svg: a placeholder panel
                f.items.push(Item::Rect { x: x as i32, y: y as i32, w: w as i32, h: h as i32, color: 0x18808080, radius: 4 });
            }
        }
    }

    // ------------------------------------------------------------- flow

    /// Block container: stack block children; runs of inline content become
    /// line boxes. Returns content height.
    fn flow(&mut self, n: NodeId, s: &Arc<Style>, w: f32, h: Option<f32>, bfc: bool) -> f32 {
        let kids = self.kids(n);
        let mut y = 0.0f32;
        let mut prev_mb: Option<f32> = None;
        let mut run: Vec<NodeId> = Vec::new();
        let has_before = self.st.before.contains_key(&n);
        let has_after = self.st.after.contains_key(&n);
        let mut items: Vec<Option<NodeId>> = Vec::new();
        if has_before {
            items.push(None);
        }
        for c in kids {
            items.push(Some(c));
        }
        if has_after {
            items.push(None);
        }
        let total = items.len();
        for (k, it) in items.into_iter().enumerate() {
            let pseudo = it.is_none();
            let c = it.unwrap_or(n);
            if pseudo {
                // clearfix: a ::before/::after with clear
                let ps = if k == 0 && has_before { self.st.before.get(&n) } else { self.st.after.get(&n) };
                if ps.map(|p| p.clear && p.display != Display::Inline).unwrap_or(false) {
                    if !run.is_empty() {
                        let hh = self.inline_run(n, s, &run, w, y + prev_mb.unwrap_or(0.0), false);
                        if hh > 0.0 {
                            y += prev_mb.take().unwrap_or(0.0) + hh;
                        }
                        run.clear();
                    }
                    y = self.clear_y(y);
                    continue;
                }
            }
            if !pseudo && self.d.elem(c).is_some() {
                let cs = self.style(c).unwrap();
                if cs.float != Float::None && !out_of_flow(&cs) && self.d.tag(c) != "br" {
                    if !run.is_empty() {
                        let hh = self.inline_run(n, s, &run, w, y + prev_mb.unwrap_or(0.0), false);
                        if hh > 0.0 {
                            y += prev_mb.take().unwrap_or(0.0) + hh;
                        }
                        run.clear();
                    }
                    self.budget = self.budget.saturating_sub(1);
                    if self.budget == 0 {
                        break;
                    }
                    let top = if cs.clear { self.clear_y(y) } else { y };
                    self.place_float(c, &cs, w, top);
                    continue;
                }
                if out_of_flow(&cs) {
                    // remember the static position for later
                    let sy = y + prev_mb.unwrap_or(0.0);
                    match self.abs.last_mut() {
                        Some(v) => v.push((c, 0.0, sy)),
                        None => {
                            // no positioned ancestor: the page is the container
                            let f = self.place_abs(c, (0.0, 0.0, self.vw, self.vh), 0.0, sy);
                            self.out.append(f, 0, 0);
                        }
                    }
                    continue;
                }
                if self.block_level(c) {
                    if !run.is_empty() {
                        let hh = self.inline_run(n, s, &run, w, y + prev_mb.unwrap_or(0.0), k == 1 && has_before);
                        if hh > 0.0 {
                            y += prev_mb.take().unwrap_or(0.0) + hh;
                        }
                        run.clear();
                    }
                    self.budget = self.budget.saturating_sub(1);
                    if self.budget == 0 {
                        break;
                    }
                    if cs.clear {
                        let cy = self.clear_y(y + prev_mb.unwrap_or(0.0));
                        if cy > y + prev_mb.unwrap_or(0.0) {
                            y = cy;
                            prev_mb = None;
                        }
                    }
                    self.centre_next = s.text_align == 4;
                    // the margin collapsing below is only known after layout;
                    // estimate the box's top for the floats it sees
                    let est = y + prev_mb.map(|pm| pm.max(cs.margin[0].get(w, 0.0)) - cs.margin[0].get(w, 0.0)).unwrap_or(0.0);
                    let plain = !cs.clip && matches!(cs.display, Display::Block | Display::ListItem);
                    let (ox, cw) = if !plain && !self.fl.is_empty() {
                        // a new formatting context goes beside the floats
                        let (l, r, _) = insets(&self.fl, w, est, est + 1.0);
                        (l, (w - l - r).max(0.0))
                    } else {
                        (0.0, w)
                    };
                    self.fl_in = if plain && !self.fl.is_empty() { Some(translate(&self.fl, 0.0, -est)) } else if plain { Some(Vec::new()) } else { None };
                    let (f, _bw, bh, m) = self.layout_box(c, cw, h, false, None, None);
                    self.fl_in = None;
                    // collapse this block's top margin with the previous bottom margin
                    let collapse = match prev_mb {
                        Some(pm) => pm.max(m.t) - m.t,
                        None => 0.0,
                    };
                    if let Some(back) = self.fl_out.take() {
                        self.fl = translate(&back, 0.0, y + collapse);
                    }
                    self.out.append(f, ox as i32, (y + collapse) as i32);
                    y += collapse + m.t + bh;
                    prev_mb = Some(m.b);
                    let _ = total;
                    continue;
                }
            }
            if pseudo {
                // ::before first, ::after last: inline text
                run.push(usize::MAX - if k == 0 && has_before { 0 } else { 1 });
            } else {
                run.push(c);
            }
        }
        if !run.is_empty() {
            let hh = self.inline_run(n, s, &run, w, y + prev_mb.unwrap_or(0.0), has_before);
            if hh > 0.0 {
                y += prev_mb.take().unwrap_or(0.0) + hh;
            }
        }
        let mut end = y + prev_mb.unwrap_or(0.0);
        if bfc {
            // a formatting context root grows to contain its floats
            end = self.fl.iter().map(|f| f.bottom).fold(end, f32::max);
        }
        end
    }

    /// The y below all current floats (for `clear`).
    fn clear_y(&self, y: f32) -> f32 {
        self.fl.iter().map(|f| f.bottom).fold(y, f32::max)
    }

    /// Lay out a floated child and place it at or below `top`.
    fn place_float(&mut self, c: NodeId, cs: &Style, w: f32, top: f32) {
        let (f, bw, bh, m) = self.layout_box(c, w, None, true, None, None);
        let (fw, fh) = (bw + m.l + m.r, bh + m.t + m.b);
        let left = cs.float == Float::Left;
        let mut y = top;
        for _ in 0..64 {
            let (l, r, low) = insets(&self.fl, w, y, y + fh.max(1.0));
            if fw <= w - l - r || low.is_none() {
                break;
            }
            y = low.unwrap().max(y + 1.0);
        }
        let (l, r, _) = insets(&self.fl, w, y, y + fh.max(1.0));
        let x = if left { l } else { (w - r - fw).max(0.0) };
        let mut f = f;
        f.shift(x as i32, y as i32);
        self.out.top.append(&mut f.items);
        self.out.top.append(&mut f.top);
        self.out.links.append(&mut f.links);
        self.out.fields.append(&mut f.fields);
        self.fl.push(Fl { left, x0: x, x1: x + fw, top: y, bottom: y + fh });
    }

    /// Collect inline content of `nodes` (children of block `owner`).
    fn collect(&mut self, owner: NodeId, nodes: &[NodeId], w: f32, link: Option<String>, out: &mut Vec<In>) {
        for &c in nodes {
            if c == usize::MAX || c == usize::MAX - 1 {
                let map = if c == usize::MAX { &self.st.before } else { &self.st.after };
                if let Some(ps) = map.get(&owner).cloned() {
                    if let Some(t) = ps.content.clone() {
                        out.push(In::Text { text: t, style: ps, link: link.clone() });
                    }
                }
                continue;
            }
            if let Some(t) = self.d.text(c) {
                if let Some(cs) = self.style(c) {
                    out.push(In::Text { text: t.to_string(), style: cs, link: link.clone() });
                }
                continue;
            }
            let Some(cs) = self.style(c) else { continue };
            if out_of_flow(&cs) {
                match self.abs.last_mut() {
                    Some(v) => v.push((c, 0.0, 0.0)),
                    None => {
                        let f = self.place_abs(c, (0.0, 0.0, self.vw, self.vh), 0.0, 0.0);
                        self.out.append(f, 0, 0);
                    }
                }
                continue;
            }
            let e = self.d.elem(c).unwrap();
            if e.tag == "br" {
                out.push(In::Break);
                continue;
            }
            // inline links carry their <a> node ("node\0href") until the end
            let my_link = if e.tag == "a" { e.attr("href").map(|h| alloc::format!("{}\u{0}{}", c, h)).or(link.clone()) } else { link.clone() };
            let atomic = matches!(cs.display, Display::InlineBlock | Display::InlineFlex | Display::Block | Display::Flex | Display::Grid | Display::Table | Display::ListItem | Display::TableCell | Display::TableRow | Display::TableRowGroup | Display::TableCaption) || cs.float != Float::None || matches!(e.tag.as_str(), "img" | "input" | "button" | "select" | "textarea" | "video" | "svg" | "canvas" | "iframe");
            if atomic {
                self.budget = self.budget.saturating_sub(1);
                if self.budget == 0 {
                    return;
                }
                let (f, bw, bh, m) = self.layout_box(c, w, None, true, None, None);
                let mut f = f;
                // the box's own link area is added by layout_box for <a>;
                // an atomic inside a link gets the link
                if let (Some(l), true) = (&my_link, e.tag != "a") {
                    f.links.push((m.l as i32, m.t as i32, bw as i32, bh as i32, l.clone()));
                }
                out.push(In::Atomic { frag: f, w: bw + m.l + m.r, h: bh + m.t + m.b, ml: 0.0, mr: 0.0, link: None });
                continue;
            }
            // inline box: padding/border/margin on the sides, background per line
            let p = Self::pad(&cs, w);
            let b = Self::bord(&cs);
            let m = Self::margin(&cs, w);
            let decorated = cs.bg >> 24 != 0 || b.l + b.r + b.t + b.b > 0.0;
            if decorated || p.l + m.l + b.l > 0.0 {
                out.push(In::Open { style: cs.clone(), extra: p.l + b.l + m.l });
            }
            let mut kids: Vec<NodeId> = Vec::new();
            if self.st.before.contains_key(&c) {
                kids.push(usize::MAX);
            }
            kids.extend(self.kids(c));
            if self.st.after.contains_key(&c) {
                kids.push(usize::MAX - 1);
            }
            // pseudo markers refer to `owner`: collect with c as the owner
            self.collect(c, &kids, w, my_link, out);
            if decorated || p.r + m.r + b.r > 0.0 {
                out.push(In::Close { style: cs.clone(), extra: p.r + b.r + m.r });
            }
        }
    }

    /// Lay out a run of inline content at vertical offset `y0`; returns height.
    fn inline_run(&mut self, owner: NodeId, s: &Arc<Style>, nodes: &[NodeId], w: f32, y0: f32, _first: bool) -> f32 {
        let mut items = Vec::new();
        self.collect(owner, nodes, w, None, &mut items);
        // all-whitespace runs between blocks produce nothing
        let visible = items.iter().any(|i| match i {
            In::Text { text, style, .. } => !text.trim().is_empty() || matches!(style.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap),
            _ => true,
        });
        if !visible {
            return 0.0;
        }
        self.lines(s, items, w, y0)
    }

    fn lines(&mut self, s: &Arc<Style>, items: Vec<In>, w: f32, y0: f32) -> f32 {
        // pieces: words, spaces, atomics, breaks, box edges
        enum P {
            Word { text: String, style: Arc<Style>, link: Option<String>, w: f32 },
            Space { style: Arc<Style>, link: Option<String>, w: f32 },
            Atom { frag: Frag, w: f32, h: f32 },
            Break,
            Open { style: Arc<Style>, extra: f32 },
            Close { style: Arc<Style>, extra: f32 },
        }
        let mut ps: Vec<P> = Vec::new();
        let mut last_space = true;
        for it in items {
            match it {
                In::Text { text, style, link } => {
                    let f = face_of(&style);
                    let px = px_of(&style);
                    let text = transform(&text, style.upper);
                    let space_w = font::width_f(f, px, " ");
                    match style.white_space {
                        WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine => {
                            let pre_line = style.white_space == WhiteSpace::PreLine;
                            for (li, line) in text.split('\n').enumerate() {
                                if li > 0 {
                                    ps.push(P::Break);
                                }
                                let line = if pre_line { super::dom::collapse(line) } else { line.replace('\t', "        ") };
                                if line.is_empty() {
                                    continue;
                                }
                                if style.white_space == WhiteSpace::Pre {
                                    let lw = font::width_f(f, px, &line);
                                    ps.push(P::Word { text: line, style: style.clone(), link: link.clone(), w: lw });
                                } else {
                                    for (k, word) in line.split(' ').enumerate() {
                                        if k > 0 {
                                            ps.push(P::Space { style: style.clone(), link: link.clone(), w: space_w });
                                        }
                                        if !word.is_empty() {
                                            ps.push(P::Word { text: word.to_string(), style: style.clone(), link: link.clone(), w: font::width_f(f, px, word) });
                                        }
                                    }
                                }
                            }
                            last_space = false;
                        }
                        _ => {
                            let nowrap = style.white_space == WhiteSpace::NoWrap;
                            let mut word = String::new();
                            let flush = |word: &mut String, ps: &mut Vec<P>| {
                                if !word.is_empty() {
                                    let ww = font::width_f(f, px, word);
                                    ps.push(P::Word { text: core::mem::take(word), style: style.clone(), link: link.clone(), w: ww });
                                }
                            };
                            for ch in text.chars() {
                                if ch.is_whitespace() && ch != '\u{a0}' {
                                    flush(&mut word, &mut ps);
                                    if !last_space {
                                        if nowrap {
                                            word.push(' ');
                                        } else {
                                            ps.push(P::Space { style: style.clone(), link: link.clone(), w: space_w });
                                        }
                                        last_space = true;
                                    }
                                } else {
                                    word.push(ch);
                                    last_space = false;
                                }
                            }
                            flush(&mut word, &mut ps);
                        }
                    }
                }
                In::Atomic { frag, w, h, .. } => {
                    ps.push(P::Atom { frag, w, h });
                    last_space = false;
                }
                In::Break => {
                    ps.push(P::Break);
                    last_space = true;
                }
                In::Open { style, extra } => ps.push(P::Open { style, extra }),
                In::Close { style, extra } => ps.push(P::Close { style, extra }),
            }
        }
        // place pieces into lines
        struct Placed {
            x: f32,
            w: f32,
            kind: u8, // 0 text, 1 atom, 2 open, 3 close
            text: String,
            style: Option<Arc<Style>>,
            link: Option<String>,
            frag: Option<Frag>,
            h: f32,
        }
        fn line_box(s: &Style, line: &[Placed]) -> (f32, f32) {
            let (strut_lh, strut_a, strut_d) = line_metrics(s);
            let half = (strut_lh - strut_a - strut_d) / 2.0;
            let mut asc = half + strut_a;
            let mut desc = strut_lh - asc;
            for p in line {
                match p.kind {
                    0 => {
                        let st = p.style.as_ref().unwrap();
                        let (lh, a, d) = line_metrics(st);
                        let hl = (lh - a - d) / 2.0;
                        asc = asc.max(hl + a);
                        desc = desc.max(lh - hl - a);
                    }
                    1 => asc = asc.max(p.h),
                    _ => {}
                }
            }
            (asc, desc)
        }
        let strut = line_metrics(s).0;
        // where a line starting at `y` goes: (y, left offset, width)
        let fl = core::mem::take(&mut self.fl);
        let place = |mut y: f32| -> (f32, f32, f32) {
            for _ in 0..64 {
                let (l, r, low) = insets(&fl, w, y, y + strut);
                let room = w - l - r;
                if room >= 40.0_f32.min(w) || low.is_none() {
                    return (y, l, room.max(1.0));
                }
                y = low.unwrap().max(y + 1.0);
            }
            (y, 0.0, w.max(1.0))
        };
        // lines and their (y, left, width)
        let mut lines: Vec<Vec<Placed>> = alloc::vec![Vec::new()];
        let mut meta: Vec<(f32, f32, f32)> = alloc::vec![place(y0)];
        let mut x = 0.0f32;
        let mut avail = meta[0].2;
        let mut i = 0;
        macro_rules! newline {
            ($blank:expr) => {{
                let last = lines.last_mut().unwrap();
                while last.last().map(|p| p.text == " ").unwrap_or(false) {
                    last.pop();
                }
                let (ly, _, _) = *meta.last().unwrap();
                let h = if last.is_empty() { if $blank { strut } else { 0.0 } } else { let (a, d) = line_box(s, last); a + d };
                lines.push(Vec::new());
                let m = place(ly + h);
                meta.push(m);
                avail = m.2;
                x = 0.0;
            }};
        }
        while i < ps.len() {
            let p = &mut ps[i];
            let line = lines.last_mut().unwrap();
            match p {
                P::Break => {
                    newline!(true);
                }
                P::Space { style, link, w } => {
                    if !line.is_empty() {
                        line.push(Placed { x, w: *w, kind: 0, text: " ".into(), style: Some(style.clone()), link: link.clone(), frag: None, h: 0.0 });
                        x += *w;
                    }
                }
                P::Word { text, style, link, w: ww } => {
                    let nowrap = matches!(style.white_space, WhiteSpace::Pre | WhiteSpace::NoWrap);
                    if x + *ww > avail && line.iter().any(|p| p.kind != 2) && !nowrap {
                        newline!(false);
                        continue;
                    }
                    if *ww > avail && !nowrap && text.chars().count() > 1 {
                        // a word longer than the line: break it
                        let f = face_of(style);
                        let px = px_of(style);
                        let mut part = String::new();
                        let mut rest = String::new();
                        let mut acc = 0.0f32;
                        let mut over = false;
                        for ch in text.chars() {
                            let cw = font::width_f(f, px, ch.encode_utf8(&mut [0u8; 4]));
                            if !over && (acc + cw <= avail - x || part.is_empty()) {
                                part.push(ch);
                                acc += cw;
                            } else {
                                over = true;
                                rest.push(ch);
                            }
                        }
                        if !rest.is_empty() {
                            let rw = font::width_f(f, px, &rest);
                            let (st, lk) = (style.clone(), link.clone());
                            line.push(Placed { x, w: acc, kind: 0, text: part, style: Some(st.clone()), link: lk.clone(), frag: None, h: 0.0 });
                            newline!(false);
                            ps[i] = P::Word { text: rest, style: st, link: lk, w: rw };
                            continue;
                        }
                    }
                    line.push(Placed { x, w: *ww, kind: 0, text: core::mem::take(text), style: Some(style.clone()), link: link.clone(), frag: None, h: 0.0 });
                    x += *ww;
                }
                P::Atom { frag, w: aw, h } => {
                    if x + *aw > avail && line.iter().any(|p| p.kind != 2) {
                        newline!(false);
                        continue;
                    }
                    line.push(Placed { x, w: *aw, kind: 1, text: String::new(), style: None, link: None, frag: Some(core::mem::take(frag)), h: *h });
                    x += *aw;
                }
                P::Open { style, extra } => {
                    line.push(Placed { x, w: *extra, kind: 2, text: String::new(), style: Some(style.clone()), link: None, frag: None, h: 0.0 });
                    x += *extra;
                }
                P::Close { style, extra } => {
                    line.push(Placed { x, w: *extra, kind: 3, text: String::new(), style: Some(style.clone()), link: None, frag: None, h: 0.0 });
                    x += *extra;
                }
            }
            i += 1;
        }
        // vertical metrics and emission
        self.fl = fl;
        let mut open_boxes: Vec<(Arc<Style>, f32)> = Vec::new();
        let mut bottom = y0;
        for (li, mut line) in lines.into_iter().enumerate() {
            let (ly, left, lw) = meta[li];
            while line.last().map(|p| p.text == " ").unwrap_or(false) {
                line.pop();
            }
            if line.is_empty() {
                // a blank line made by <br>: the next line's y accounts for it
                if let Some(nm) = meta.get(li + 1) {
                    bottom = bottom.max(nm.0);
                }
                continue;
            }
            let (asc, desc) = line_box(s, &line);
            let lh = asc + desc;
            let base = ly + asc;
            let used: f32 = line.last().map(|p| p.x + p.w).unwrap_or(0.0) - line.first().map(|p| p.x).unwrap_or(0.0);
            let x0 = line.first().map(|p| p.x).unwrap_or(0.0);
            let shift = left
                + match s.text_align {
                    1 | 4 => (lw - used) / 2.0,
                    2 => lw - used,
                    _ => 0.0,
                }
                .max(0.0)
                - x0;
            // inline box backgrounds: from open to close (or line end)
            let mut bgs: Vec<Item> = Vec::new();
            let mut starts: Vec<f32> = open_boxes.iter().map(|_| 0.0).collect();
            let line_end = used + x0;
            let mut runs: Vec<Item> = Vec::new();
            let mut cur: Option<(i32, i32, String, Arc<Style>, Option<String>, f32)> = None;
            let flush_text = |cur: &mut Option<(i32, i32, String, Arc<Style>, Option<String>, f32)>, runs: &mut Vec<Item>, links: &mut Vec<(i32, i32, i32, i32, String)>| {
                if let Some((tx, ty, text, st, link, tw)) = cur.take() {
                    if let Some(l) = link {
                        let (lhh, _, _) = line_metrics(&st);
                        links.push((tx, ty - ((lhh - font::metrics(face_of(&st), px_of(&st)).2 as f32) / 2.0) as i32, tw as i32, lhh as i32, l));
                    }
                    if !st.hidden {
                        runs.push(Item::Text { x: tx, y: ty, text, color: if st.display == Display::Inline { alpha(st.color, st.opacity) } else { st.color }, face: face_of(&st), px: px_of(&st), underline: st.underline, strike: st.strike });
                    }
                }
            };
            let mut links: Vec<(i32, i32, i32, i32, String)> = Vec::new();
            for p in line.iter_mut() {
                let px_ = p.x + shift;
                match p.kind {
                    0 => {
                        let st = p.style.clone().unwrap();
                        let (_, a, _) = line_metrics(&st);
                        let ty = (base - a) as i32;
                        let same = cur.as_ref().map(|c| Arc::ptr_eq(&c.3, &st) && c.4 == p.link && c.1 == ty).unwrap_or(false);
                        if same {
                            let c = cur.as_mut().unwrap();
                            c.2.push_str(&p.text);
                            c.5 = px_ + p.w - c.0 as f32;
                        } else {
                            flush_text(&mut cur, &mut runs, &mut links);
                            cur = Some((px_ as i32, ty, p.text.clone(), st, p.link.clone(), p.w));
                        }
                    }
                    1 => {
                        flush_text(&mut cur, &mut runs, &mut links);
                        if let Some(f) = p.frag.take() {
                            let ay = base - p.h;
                            let mut f = f;
                            f.shift(px_ as i32, ay as i32);
                            runs.append(&mut f.items);
                            runs.append(&mut f.top);
                            links.append(&mut f.links);
                            self.out.fields.append(&mut f.fields);
                        }
                    }
                    2 => {
                        flush_text(&mut cur, &mut runs, &mut links);
                        open_boxes.push((p.style.clone().unwrap(), 0.0));
                        starts.push(px_ + p.w);
                    }
                    _ => {
                        flush_text(&mut cur, &mut runs, &mut links);
                        if let (Some((st, _)), Some(sx)) = (open_boxes.pop(), starts.pop()) {
                            bgs.push(inline_bg(&st, sx, px_, base, w));
                        }
                    }
                }
            }
            flush_text(&mut cur, &mut runs, &mut links);
            // boxes still open continue on the next line
            for (k, (st, _)) in open_boxes.iter().enumerate() {
                let sx = starts.get(k).copied().unwrap_or(0.0);
                bgs.push(inline_bg(st, sx, line_end + shift, base, w));
            }
            self.out.items.append(&mut bgs);
            self.out.items.append(&mut runs);
            self.out.links.append(&mut links);
            bottom = bottom.max(ly + lh);
        }
        bottom - y0
    }

    // -------------------------------------------------------------- flex

    fn flex(&mut self, n: NodeId, s: &Arc<Style>, w: f32, h: Option<f32>) -> f32 {
        let mut kids: Vec<NodeId> = Vec::new();
        for c in self.kids(n) {
            if let Some(t) = self.d.text(c) {
                if t.trim().is_empty() {
                    continue;
                }
            }
            if let Some(cs) = self.style(c) {
                if self.d.elem(c).is_some() && out_of_flow(&cs) {
                    match self.abs.last_mut() {
                        Some(v) => v.push((c, 0.0, 0.0)),
                        None => {
                            let f = self.place_abs(c, (0.0, 0.0, self.vw, self.vh), 0.0, 0.0);
                            self.out.append(f, 0, 0);
                        }
                    }
                    continue;
                }
            }
            kids.push(c);
        }
        kids.sort_by_key(|&c| if self.d.elem(c).is_some() { self.style(c).map(|s| s.order).unwrap_or(0) } else { 0 });
        if s.flex_reverse {
            kids.reverse();
        }
        if !s.flex_row {
            // column: stack items; stretch to the width unless aligned
            let mut y = 0.0;
            let mut first = true;
            for c in kids {
                if !first {
                    y += s.gap_row;
                }
                first = false;
                if self.d.text(c).is_some() {
                    let hh = self.inline_run(n, s, &[c], w, y, false);
                    y += hh;
                    continue;
                }
                let cs = self.style(c).unwrap();
                let al = cs.align_self.unwrap_or(s.align_items);
                let shrink = al != Align::Stretch || !cs.width.auto;
                let (mut f, bw, bh, m) = self.layout_box(c, w, h, shrink, None, None);
                let free = w - bw - m.l - m.r;
                let dx = match al {
                    Align::Center if free > 0.0 => free / 2.0,
                    Align::End if free > 0.0 => free,
                    _ => 0.0,
                };
                f.shift(dx as i32, y as i32);
                self.out.append(f, 0, 0);
                y += bh + m.t + m.b;
            }
            if let Some(hh) = h {
                if y < hh && matches!(s.justify, Align::Center | Align::End) {
                    // move everything down: rare enough to approximate
                }
            }
            return y;
        }
        // row: hypothetical main sizes
        struct It {
            n: NodeId,
            base: f32,
            min: f32,
            grow: f32,
            shrink: f32,
            size: f32,
            text: bool,
        }
        let mut items: Vec<It> = Vec::new();
        for &c in &kids {
            if let Some(t) = self.d.text(c) {
                let cs = self.style(c).unwrap_or_else(|| s.clone());
                let (mn, mx) = self.text_intrinsic(t, &cs);
                items.push(It { n: c, base: mx, min: mn, grow: 0.0, shrink: 1.0, size: mx, text: true });
                continue;
            }
            let cs = self.style(c).unwrap();
            let m = Self::margin(&cs, w);
            let (imn, imx) = self.intrinsic(c);
            let pb = {
                let p = Self::pad(&cs, w);
                let b = Self::bord(&cs);
                p.l + p.r + b.l + b.r
            };
            let base = if !cs.basis.auto {
                let v = cs.basis.get(w, 0.0);
                if cs.border_box { v } else { v + pb }
            } else if !cs.width.auto {
                let v = cs.width.get(w, 0.0);
                if cs.border_box { v } else { v + pb }
            } else {
                imx
            };
            let mut min = if !cs.min_width.auto && cs.min_width.get(w, 0.0) > 0.0 { cs.min_width.get(w, 0.0) } else if cs.clip { 0.0 } else { imn.min(base.max(imn)) };
            if !cs.width.auto && cs.basis.auto {
                min = min.min(base);
            }
            let mut base = base;
            if !cs.max_width.auto {
                base = base.min(cs.max_width.get(w, base) + if cs.border_box { 0.0 } else { pb });
            }
            items.push(It { n: c, base: base + m.l + m.r, min: min + m.l + m.r, grow: cs.grow, shrink: cs.shrink, size: base + m.l + m.r, text: false });
        }
        // lines
        let gap = s.gap_col;
        let mut lines: Vec<(usize, usize)> = Vec::new();
        let mut start = 0;
        let mut acc = 0.0;
        for (k, it) in items.iter().enumerate() {
            let add = it.base + if k > start { gap } else { 0.0 };
            if s.flex_wrap && k > start && acc + add > w {
                lines.push((start, k));
                start = k;
                acc = it.base;
            } else {
                acc += add;
            }
        }
        lines.push((start, items.len()));
        let mut y = 0.0;
        for (li, (a, b)) in lines.iter().copied().enumerate() {
            if li > 0 {
                y += s.gap_row;
            }
            let count = b - a;
            if count == 0 {
                continue;
            }
            let used: f32 = items[a..b].iter().map(|i| i.base).sum::<f32>() + gap * (count as f32 - 1.0);
            let free = w - used;
            if free > 0.0 {
                let g: f32 = items[a..b].iter().map(|i| i.grow).sum();
                for it in items[a..b].iter_mut() {
                    it.size = it.base + if g > 0.0 { free * it.grow / g } else { 0.0 };
                }
            } else {
                let sh: f32 = items[a..b].iter().map(|i| i.shrink * i.base).sum();
                for it in items[a..b].iter_mut() {
                    it.size = if sh > 0.0 { (it.base + free * it.shrink * it.base / sh).max(it.min) } else { it.base };
                }
            }
            // lay out each item at its size
            let mut frags: Vec<(Frag, f32, f32, bool)> = Vec::new();
            let mut line_h = 0.0f32;
            for it in items[a..b].iter() {
                if it.text {
                    let saved = core::mem::take(&mut self.out);
                    let hh = self.inline_run(n, s, &[it.n], it.size.max(1.0), 0.0, false);
                    let f = core::mem::replace(&mut self.out, saved);
                    line_h = line_h.max(hh);
                    frags.push((f, it.size, hh, false));
                    continue;
                }
                let cs = self.style(it.n).unwrap();
                let m = Self::margin(&cs, w);
                let bw = (it.size - m.l - m.r).max(0.0);
                let (f, _, bh, _) = self.layout_box(it.n, it.size, h, false, Some(bw), None);
                let stretch = cs.align_self.unwrap_or(s.align_items) == Align::Stretch && cs.height.auto;
                line_h = line_h.max(bh + m.t + m.b);
                frags.push((f, it.size, bh + m.t + m.b, stretch));
            }
            if lines.len() == 1 {
                if let Some(hh) = h {
                    line_h = line_h.max(hh);
                }
            }
            // stretch: re-lay out with the line's height
            for (k, it) in items[a..b].iter().enumerate() {
                if frags[k].3 && frags[k].2 < line_h && !it.text {
                    let cs = self.style(it.n).unwrap();
                    let m = Self::margin(&cs, w);
                    let bw = (it.size - m.l - m.r).max(0.0);
                    let (f, _, bh, _) = self.layout_box(it.n, it.size, h, false, Some(bw), Some(line_h - m.t - m.b));
                    frags[k] = (f, it.size, bh + m.t + m.b, true);
                }
            }
            let total: f32 = frags.iter().map(|f| f.1).sum::<f32>() + gap * (count as f32 - 1.0);
            let free = (w - total).max(0.0);
            let (mut x, between) = match s.justify {
                Align::Center => (free / 2.0, 0.0),
                Align::End => (free, 0.0),
                Align::SpaceBetween if count > 1 => (0.0, free / (count as f32 - 1.0)),
                Align::SpaceAround => (free / count as f32 / 2.0, free / count as f32),
                Align::SpaceEvenly => (free / (count as f32 + 1.0), free / (count as f32 + 1.0)),
                _ => (0.0, 0.0),
            };
            for (k, (f, fw, fh, _)) in frags.into_iter().enumerate() {
                let al = if items[a + k].text { s.align_items } else { self.style(items[a + k].n).and_then(|c| c.align_self).unwrap_or(s.align_items) };
                let dy = match al {
                    Align::Center => (line_h - fh) / 2.0,
                    Align::End => line_h - fh,
                    _ => 0.0,
                };
                self.out.append(f, x as i32, (y + dy) as i32);
                x += fw + gap + between;
            }
            y += line_h;
        }
        y
    }

    // -------------------------------------------------------------- grid

    fn grid(&mut self, n: NodeId, s: &Arc<Style>, w: f32, h: Option<f32>) -> f32 {
        use super::style::{GridDef, GridLine, Track};
        let def: Arc<GridDef> = s.grid.clone().unwrap_or_else(|| Arc::new(GridDef::default()));
        let mut kids: Vec<NodeId> = Vec::new();
        for c in self.kids(n) {
            if self.d.elem(c).is_none() {
                continue;
            }
            let Some(cs) = self.style(c) else { continue };
            if out_of_flow(&cs) {
                match self.abs.last_mut() {
                    Some(v) => v.push((c, 0.0, 0.0)),
                    None => {
                        let f = self.place_abs(c, (0.0, 0.0, self.vw, self.vh), 0.0, 0.0);
                        self.out.append(f, 0, 0);
                    }
                }
                continue;
            }
            kids.push(c);
        }
        kids.sort_by_key(|&c| self.style(c).map(|s| s.order).unwrap_or(0));
        let (gc, gr) = (s.gap_col, s.gap_row);
        // explicit columns, auto-fill expanded for this width
        let mut cols: Vec<Track> = def.cols.tracks.clone();
        if let Some((at, minw, t)) = def.cols.auto_fill {
            let fixed: f32 = cols.iter().map(|t| if let Track::Fixed(l) = t { l.get(w, 0.0) + gc } else { gc }).sum();
            let count = (((w - fixed + gc) / (minw.max(1.0) + gc)) as usize).clamp(1, 64);
            let rep = if let Track::Fixed(_) = t { t } else { Track::Fr(1.0) };
            for _ in 0..count {
                cols.insert(at.min(cols.len()), rep);
            }
        }
        let areas = &def.areas;
        let ncols_x = cols.len().max(areas.iter().map(|r| r.len()).max().unwrap_or(0));
        let nrows_x = def.rows.tracks.len().max(areas.len());
        // a named area's (row0, row1, col0, col1)
        let area = |name: &str| -> Option<(usize, usize, usize, usize)> {
            let (mut r0, mut r1, mut c0, mut c1) = (usize::MAX, 0, usize::MAX, 0);
            for (ri, row) in areas.iter().enumerate() {
                for (ci, cell) in row.iter().enumerate() {
                    if cell == name {
                        r0 = r0.min(ri);
                        r1 = r1.max(ri + 1);
                        c0 = c0.min(ci);
                        c1 = c1.max(ci + 1);
                    }
                }
            }
            (r0 != usize::MAX).then_some((r0, r1, c0, c1))
        };
        // resolve one axis: Some((start, end)) or None + span for auto
        let axis = |l0: &GridLine, l1: &GridLine, count: usize, is_col: bool| -> (Option<(usize, usize)>, usize) {
            let line = |l: &GridLine, end: bool| -> Option<i32> {
                match l {
                    GridLine::N(k) if *k > 0 => Some(k - 1),
                    GridLine::N(k) if *k < 0 => Some((count as i32 + 1 + k).max(0)),
                    GridLine::Name(nm) => {
                        let (base, want_end) = if let Some(b) = nm.strip_suffix("-start") { (b, false) } else if let Some(b) = nm.strip_suffix("-end") { (b, true) } else { (nm.as_str(), end) };
                        area(base).map(|(r0, r1, c0, c1)| (if is_col { if want_end { c1 } else { c0 } } else if want_end { r1 } else { r0 }) as i32)
                    }
                    _ => None,
                }
            };
            let span = |l: &GridLine| if let GridLine::Span(k) = l { Some(*k as usize) } else { None };
            match (line(l0, false), line(l1, true)) {
                (Some(a), Some(b)) => {
                    let (a, b) = if b > a { (a, b) } else if b < a { (b, a) } else { (a, a + 1) };
                    (Some((a as usize, b as usize)), 0)
                }
                (Some(a), None) => (Some((a as usize, a as usize + span(l1).unwrap_or(1))), 0),
                (None, Some(b)) => {
                    let k = span(l0).unwrap_or(1) as i32;
                    (Some(((b - k).max(0) as usize, b.max(1) as usize)), 0)
                }
                (None, None) => (None, span(l0).or(span(l1)).unwrap_or(1)),
            }
        };
        struct It {
            n: NodeId,
            c: (usize, usize),
            r: (usize, usize),
        }
        let mut placed: Vec<Option<It>> = Vec::new();
        let mut want: Vec<(NodeId, Option<(usize, usize)>, usize, Option<(usize, usize)>, usize)> = Vec::new();
        for &c in &kids {
            let cs = self.style(c).unwrap();
            let (cr, cspan, rr, rspan) = match cs.grid_at.as_deref() {
                Some(at) => {
                    if let Some((r0, r1, c0, c1)) = at.area.as_deref().and_then(|a| area(a)) {
                        (Some((c0, c1)), 1, Some((r0, r1)), 1)
                    } else {
                        let (cr, cspan) = axis(&at.col.0, &at.col.1, ncols_x, true);
                        let (rr, rspan) = axis(&at.row.0, &at.row.1, nrows_x, false);
                        (cr, cspan, rr, rspan)
                    }
                }
                None => (None, 1, None, 1),
            };
            want.push((c, cr, cspan, rr, rspan));
        }
        let ncols = want.iter().filter_map(|w| w.1.map(|c| c.1)).max().unwrap_or(0).max(ncols_x).max(1).min(200);
        let mut used: Vec<Vec<bool>> = Vec::new();
        let mark = |used: &mut Vec<Vec<bool>>, c: (usize, usize), r: (usize, usize)| {
            while used.len() < r.1 {
                used.push(alloc::vec![false; ncols]);
            }
            for row in used[r.0..r.1].iter_mut() {
                for cell in row[c.0.min(ncols)..c.1.min(ncols)].iter_mut() {
                    *cell = true;
                }
            }
        };
        let free = |used: &Vec<Vec<bool>>, c: (usize, usize), r: (usize, usize)| -> bool {
            (r.0..r.1).all(|ri| ri >= used.len() || (c.0..c.1.min(ncols)).all(|ci| !used[ri][ci]))
        };
        placed.resize_with(want.len(), || None);
        // pass 1: fully definite; pass 2: definite row; pass 3: the rest
        for pass in 0..3 {
            let mut cursor = (0usize, 0usize); // (row, col)
            for (k, wt) in want.iter().enumerate() {
                if placed[k].is_some() {
                    continue;
                }
                let (c, cr, cspan, rr, rspan) = (wt.0, wt.1, wt.2.min(ncols), wt.3, wt.4.max(1));
                match (pass, cr, rr) {
                    (0, Some(cr), Some(rr)) => {
                        mark(&mut used, cr, rr);
                        placed[k] = Some(It { n: c, c: cr, r: rr });
                    }
                    (1, cr, Some(rr)) => {
                        let cr = cr.unwrap_or_else(|| {
                            let mut c0 = 0;
                            while c0 + cspan < ncols && !free(&used, (c0, c0 + cspan), rr) {
                                c0 += 1;
                            }
                            (c0, c0 + cspan)
                        });
                        mark(&mut used, cr, rr);
                        placed[k] = Some(It { n: c, c: cr, r: rr });
                    }
                    (2, cr, None) => {
                        let (cr, rr) = match cr {
                            Some(cr) => {
                                let mut r0 = cursor.0;
                                while !free(&used, cr, (r0, r0 + rspan)) {
                                    r0 += 1;
                                }
                                cursor = (r0, cr.1);
                                (cr, (r0, r0 + rspan))
                            }
                            None => {
                                let (mut r0, mut c0) = cursor;
                                loop {
                                    if c0 + cspan > ncols {
                                        r0 += 1;
                                        c0 = 0;
                                        continue;
                                    }
                                    if free(&used, (c0, c0 + cspan), (r0, r0 + rspan)) {
                                        break;
                                    }
                                    c0 += 1;
                                }
                                cursor = (r0, c0 + cspan);
                                ((c0, c0 + cspan), (r0, r0 + rspan))
                            }
                        };
                        mark(&mut used, cr, rr);
                        placed[k] = Some(It { n: c, c: cr, r: rr });
                    }
                    _ => {}
                }
            }
        }
        let items: Vec<It> = placed.into_iter().flatten().collect();
        let nrows = items.iter().map(|i| i.r.1).max().unwrap_or(0).max(nrows_x);
        // column widths
        let track_of = |i: usize| cols.get(i).copied().unwrap_or(Track::Auto);
        let mut widths = alloc::vec![0.0f32; ncols];
        let mut maxw = alloc::vec![0.0f32; ncols];
        let gaps = gc * (ncols as f32 - 1.0);
        for i in 0..ncols {
            if let Track::Fixed(l) = track_of(i) {
                widths[i] = l.get(w, 0.0);
                maxw[i] = widths[i];
            }
        }
        for it in &items {
            if it.c.1 - it.c.0 == 1 && track_of(it.c.0) == Track::Auto {
                let cs = self.style(it.n).unwrap();
                let m = Self::margin(&cs, w);
                let (mn, mx) = self.intrinsic(it.n);
                widths[it.c.0] = widths[it.c.0].max(mn + m.l + m.r);
                maxw[it.c.0] = maxw[it.c.0].max(mx + m.l + m.r);
            }
        }
        let autos: Vec<usize> = (0..ncols).filter(|&i| track_of(i) == Track::Auto).collect();
        let frs: f32 = (0..ncols).map(|i| if let Track::Fr(f) = track_of(i) { f } else { 0.0 }).sum();
        let mut room = w - gaps - widths.iter().sum::<f32>();
        // grow auto tracks towards their max-content
        let want_more: f32 = autos.iter().map(|&i| maxw[i] - widths[i]).sum();
        if room > 0.0 && want_more > 0.0 {
            let k = (room / want_more).min(1.0);
            for &i in &autos {
                widths[i] += (maxw[i] - widths[i]) * k;
            }
            room -= want_more * k;
        }
        if room > 0.0 {
            if frs > 0.0 {
                for i in 0..ncols {
                    if let Track::Fr(f) = track_of(i) {
                        widths[i] = room * f / frs;
                    }
                }
            } else if !autos.is_empty() {
                for &i in &autos {
                    widths[i] += room / autos.len() as f32;
                }
            }
        }
        let mut xs = alloc::vec![0.0f32; ncols + 1];
        for i in 0..ncols {
            xs[i + 1] = xs[i] + widths[i] + if i + 1 < ncols { gc } else { 0.0 };
        }
        let span_w = |c: (usize, usize)| (xs[c.1.min(ncols)] - xs[c.0.min(ncols)] - if c.1 < ncols { gc } else { 0.0 }).max(0.0);
        // lay out items, then size rows
        let row_track = |i: usize| def.rows.tracks.get(i).copied().unwrap_or(def.auto_row);
        let mut heights = alloc::vec![0.0f32; nrows];
        for (i, hh) in heights.iter_mut().enumerate() {
            if let Track::Fixed(l) = row_track(i) {
                if !l.is_pct() || h.is_some() {
                    *hh = l.get(h.unwrap_or(0.0), 0.0);
                }
            }
        }
        let mut frags: Vec<(Frag, f32)> = Vec::new();
        for it in &items {
            let aw = span_w(it.c);
            let (f, _, bh, m) = self.layout_box(it.n, aw, None, false, None, None);
            let need = bh + m.t + m.b;
            frags.push((f, need));
            if it.r.1 - it.r.0 == 1 {
                if !matches!(row_track(it.r.0), Track::Fixed(_)) {
                    heights[it.r.0] = heights[it.r.0].max(need);
                }
            }
        }
        for (k, it) in items.iter().enumerate() {
            if it.r.1 - it.r.0 > 1 {
                let have: f32 = heights[it.r.0..it.r.1].iter().sum::<f32>() + gr * (it.r.1 - it.r.0 - 1) as f32;
                if frags[k].1 > have {
                    heights[it.r.1 - 1] += frags[k].1 - have;
                }
            }
        }
        if let Some(ch) = h {
            let fr_rows: f32 = (0..nrows).map(|i| if let Track::Fr(f) = row_track(i) { f } else { 0.0 }).sum();
            let rest = ch - heights.iter().sum::<f32>() - gr * (nrows as f32 - 1.0).max(0.0);
            if fr_rows > 0.0 && rest > 0.0 {
                for i in 0..nrows {
                    if let Track::Fr(f) = row_track(i) {
                        heights[i] += rest * f / fr_rows;
                    }
                }
            }
        }
        let mut ys = alloc::vec![0.0f32; nrows + 1];
        for i in 0..nrows {
            ys[i + 1] = ys[i] + heights[i] + if i + 1 < nrows { gr } else { 0.0 };
        }
        for (k, it) in items.iter().enumerate() {
            let ah = ys[it.r.1.min(nrows)] - ys[it.r.0.min(nrows)] - if it.r.1 < nrows { gr } else { 0.0 };
            let cs = self.style(it.n).unwrap();
            let al = cs.align_self.unwrap_or(s.align_items);
            let (mut f, need) = core::mem::take(&mut frags[k]);
            let decorated = cs.bg >> 24 != 0 || cs.border_w.iter().any(|&b| b > 0.0);
            if al == Align::Stretch && cs.height.auto && decorated && need + 0.5 < ah {
                let m = Self::margin(&cs, w);
                let (f2, _, _, _) = self.layout_box(it.n, span_w(it.c), None, false, None, Some(ah - m.t - m.b));
                f = f2;
            }
            let dy = match al {
                Align::Center => ((ah - need) / 2.0).max(0.0),
                Align::End => (ah - need).max(0.0),
                _ => 0.0,
            };
            self.out.append(f, xs[it.c.0.min(ncols)] as i32, (ys[it.r.0.min(nrows)] + dy) as i32);
        }
        ys[nrows]
    }

    // ------------------------------------------------------------- table

    fn table(&mut self, n: NodeId, s: &Arc<Style>, w: f32) -> f32 {
        // rows: direct tr children and those inside row groups
        let mut rows: Vec<NodeId> = Vec::new();
        let mut caption: Vec<NodeId> = Vec::new();
        for c in self.kids(n) {
            if self.d.elem(c).is_none() {
                continue;
            }
            match self.style(c).map(|cs| cs.display) {
                Some(Display::TableRow) => rows.push(c),
                Some(Display::TableRowGroup) => {
                    for r in self.kids(c) {
                        if self.d.elem(r).is_some() && self.style(r).map(|x| x.display == Display::TableRow).unwrap_or(false) {
                            rows.push(r);
                        }
                    }
                }
                Some(Display::TableCaption) => caption.push(c),
                _ => {}
            }
        }
        let cells: Vec<Vec<(NodeId, usize)>> = rows
            .iter()
            .map(|&r| self.kids(r).into_iter().filter(|&c| self.d.elem(c).is_some()).map(|c| (c, self.d.elem(c).and_then(|e| e.attr("colspan")).and_then(|v| v.trim().parse().ok()).unwrap_or(1usize).clamp(1, 50))).collect())
            .collect();
        let ncol = cells.iter().map(|r| r.iter().map(|c| c.1).sum::<usize>()).max().unwrap_or(0).max(1).min(60);
        let spacing = if s.border_w.iter().all(|&b| b == 0.0) { 2.0 } else { 2.0 };
        let mut mins = alloc::vec![0.0f32; ncol];
        let mut maxs = alloc::vec![0.0f32; ncol];
        let mut fixed: Vec<Option<f32>> = alloc::vec![None; ncol];
        for row in &cells {
            let mut col = 0;
            for &(c, span) in row {
                if col >= ncol {
                    break;
                }
                let (mn, mx) = self.intrinsic(c);
                let cs = self.style(c).unwrap();
                if span == 1 {
                    mins[col] = mins[col].max(mn);
                    maxs[col] = maxs[col].max(mx);
                    if !cs.width.auto && !cs.width.is_pct() {
                        fixed[col] = Some(fixed[col].unwrap_or(0.0).max(cs.width.px));
                    }
                } else {
                    let per = mx / span as f32;
                    for k in col..(col + span).min(ncol) {
                        maxs[k] = maxs[k].max(per);
                        mins[k] = mins[k].max(mn / span as f32);
                    }
                }
                col += span;
            }
        }
        for k in 0..ncol {
            if let Some(f) = fixed[k] {
                maxs[k] = maxs[k].max(f);
                mins[k] = mins[k].max(f.min(maxs[k]));
            }
        }
        let gaps = spacing * (ncol as f32 + 1.0);
        let avail = (w - gaps).max(0.0);
        let sum_max: f32 = maxs.iter().sum();
        let sum_min: f32 = mins.iter().sum();
        let want_full = !s.width.auto;
        let widths: Vec<f32> = if sum_max <= avail && !want_full {
            maxs.clone()
        } else if sum_max <= avail {
            // stretch proportionally to max widths
            maxs.iter().map(|m| m + (avail - sum_max) * if sum_max > 0.0 { m / sum_max } else { 1.0 / ncol as f32 }).collect()
        } else if sum_min >= avail {
            mins.clone()
        } else {
            let extra = avail - sum_min;
            let room: f32 = maxs.iter().zip(&mins).map(|(a, b)| a - b).sum();
            mins.iter().zip(&maxs).map(|(mn, mx)| mn + if room > 0.0 { extra * (mx - mn) / room } else { 0.0 }).collect()
        };
        let mut y = 0.0;
        for c in caption {
            let (f, _, bh, m) = self.layout_box(c, w, None, false, None, None);
            self.out.append(f, 0, y as i32);
            y += bh + m.t + m.b;
        }
        y += spacing;
        for (ri, row) in cells.iter().enumerate() {
            let mut frags = Vec::new();
            let mut rh = 0.0f32;
            let mut col = 0;
            let mut xs = Vec::new();
            let mut x = spacing;
            for &(c, span) in row {
                if col >= ncol {
                    break;
                }
                let cw: f32 = widths[col..(col + span).min(ncol)].iter().sum::<f32>() + spacing * (span.min(ncol - col) as f32 - 1.0);
                let (f, _, bh, m) = self.layout_box(c, cw, None, false, Some(cw), None);
                rh = rh.max(bh + m.t + m.b);
                frags.push((c, f, cw, bh));
                xs.push(x);
                x += cw + spacing;
                col += span;
            }
            // cells take the row's height (backgrounds), content stays top/middle
            let row_style = self.style(rows[ri]);
            if let Some(rs) = &row_style {
                if rs.bg >> 24 != 0 {
                    self.out.items.push(Item::Rect { x: 0, y: y as i32, w: w as i32, h: rh as i32, color: rs.bg, radius: 0 });
                }
            }
            for (k, (c, f, cw, bh)) in frags.into_iter().enumerate() {
                let cs = self.style(c).unwrap();
                let (f, dy) = if bh < rh {
                    let (f2, _, _, _) = self.layout_box(c, cw, None, false, Some(cw), Some(rh));
                    let _ = f;
                    // re-laid out at full height: content is at the top; middle-align it
                    (f2, 0.0)
                } else {
                    (f, 0.0)
                };
                let _ = cs;
                self.out.append(f, xs[k] as i32, (y + dy) as i32);
            }
            y += rh + spacing;
        }
        y
    }
}

fn inline_bg(st: &Style, x0: f32, x1: f32, base: f32, _w: f32) -> Item {
    let (_, a, d) = line_metrics(st);
    let p_t = st.padding[0].get(0.0, 0.0);
    let p_b = st.padding[2].get(0.0, 0.0);
    let y = base - a - p_t - st.border_w[0];
    let h = a + d + p_t + p_b + st.border_w[0] + st.border_w[2];
    if st.bg >> 24 != 0 {
        Item::Rect { x: x0 as i32 - st.padding[3].get(0.0, 0.0) as i32 - st.border_w[3] as i32, y: y as i32, w: (x1 - x0 + st.padding[3].get(0.0, 0.0) + st.padding[1].get(0.0, 0.0) + st.border_w[1] + st.border_w[3]) as i32, h: h as i32, color: alpha(st.bg, st.opacity), radius: st.radius as i32 }
    } else {
        Item::Border {
            x: x0 as i32 - st.padding[3].get(0.0, 0.0) as i32 - st.border_w[3] as i32,
            y: y as i32,
            w: (x1 - x0 + st.padding[3].get(0.0, 0.0) + st.padding[1].get(0.0, 0.0) + st.border_w[1] + st.border_w[3]) as i32,
            h: h as i32,
            bw: [st.border_w[0] as i32, st.border_w[1] as i32, st.border_w[2] as i32, st.border_w[3] as i32],
            colors: st.border_c,
            radius: st.radius as i32,
        }
    }
}

fn alpha(c: Rgba, opacity: f32) -> Rgba {
    if opacity >= 1.0 {
        return c;
    }
    let a = ((c >> 24) as f32 * opacity) as u32;
    (a << 24) | (c & 0xff_ffff)
}

fn transform(t: &str, mode: u8) -> String {
    match mode {
        1 => t.to_uppercase(),
        2 => t.to_lowercase(),
        3 => {
            let mut out = String::with_capacity(t.len());
            let mut start = true;
            for c in t.chars() {
                if start && c.is_alphabetic() {
                    out.extend(c.to_uppercase());
                } else {
                    out.push(c);
                }
                start = c.is_whitespace();
            }
            out
        }
        _ => t.to_string(),
    }
}

/// Lay out the whole document for a viewport.
pub fn layout(d: &Dom, st: &Styles, vw: f32, vh: f32, img: ImgSize, values: &BTreeMap<NodeId, String>, focus: Option<NodeId>) -> Page {
    let mut c = Ctx { d, st, img, values, focus, out: Frag::default(), vw, vh, abs: Vec::new(), intrinsic: BTreeMap::new(), budget: 60_000, centre_next: false, fl: Vec::new(), fl_in: None, fl_out: None };
    // canvas background: <html>'s, else <body>'s (propagated), else white
    let bg_of = |n: NodeId| st.of.get(n).and_then(|s| s.as_ref()).map(|s| s.bg).unwrap_or(0);
    let mut bg = bg_of(d.html);
    if bg >> 24 == 0 {
        bg = bg_of(d.body);
    }
    if bg >> 24 == 0 {
        bg = 0xffff_ffff;
    }
    let height = if st.of.get(d.html).and_then(|s| s.as_ref()).is_some() {
        let (f, _, h, m) = c.layout_box(d.html, vw, Some(vh), false, None, None);
        c.out.append(f, 0, 0);
        h + m.t + m.b
    } else {
        0.0
    };
    let mut t = core::mem::take(&mut c.out.top);
    c.out.items.append(&mut t);
    // the document is as tall as its content, even when html/body have a
    // fixed height (height: 100% with overflowing content)
    let mut bottom = height;
    for it in c.out.items.iter() {
        let b = match it {
            Item::Rect { y, h, .. } | Item::Border { y, h, .. } | Item::Image { y, h, .. } | Item::Mask { y, h, .. } | Item::Raster { y, h, .. } => y + h,
            Item::Text { y, px, .. } => y + *px as i32 * 3 / 2,
            _ => 0,
        };
        bottom = bottom.max(b as f32);
    }
    let page_h = (bottom + 8.0).max(vh) as i32;
    let mut frag = c.out;
    let mut extra = Vec::new();
    for l in frag.links.iter_mut() {
        if let Some((n, href)) = l.4.split_once('\u{0}') {
            if let Ok(n) = n.parse::<NodeId>() {
                extra.push((n, l.0, l.1, l.2, l.3));
            }
            l.4 = href.to_string();
        }
    }
    // inline boxes come before the blocks that contain them
    extra.append(&mut frag.boxes);
    frag.boxes = extra;
    Page { frag, height: page_h, width: vw as i32, bg }
}

/// Self-test: a small page lays out with wrapping, flex and a table.
pub fn selftest() -> Result<(), String> {
    let html = "<html><body style='margin:0'><div style='display:flex;gap:10px'><div style='width:100px;height:20px;background:red'></div><div style='flex:1;background:blue'>x</div></div><p style='width:120px;margin:0'>one two three four five six seven</p><table><tr><td>a</td><td>bbbbbb</td></tr></table><div style='width:300px'><div style='float:right;width:100px;height:60px;background:#00ff00'></div><p style='margin:0'>flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo flo</p></div><div style='display:grid;grid-template-columns:100px 1fr;column-gap:10px;grid-template-areas:\"a b\" \"c c\"'><div style='grid-area:c;background:#ff00ff;height:10px'></div><div style='background:#00ffff;height:10px'></div><div style='background:#ffff00;height:20px'></div></div></body></html>";
    let d = super::dom::parse(html);
    let mut sh = super::css::Sheet::default();
    let media = super::css::Media { width: 800.0, height: 600.0 };
    sh.add(super::style::UA_CSS, media);
    let st = compute_styles(&sh, &d, media);
    let none = |_: &str| None;
    let p = layout(&d, &st, 800.0, 600.0, &none, &BTreeMap::new(), None);
    let rects: Vec<(i32, i32, i32, i32, Rgba)> = p.frag.items.iter().filter_map(|i| if let Item::Rect { x, y, w, h, color, .. } = i { if color >> 24 != 0 { Some((*x, *y, *w, *h, *color)) } else { None } } else { None }).collect();
    let red = rects.iter().find(|r| r.4 == 0xffff0000).ok_or("no red box")?;
    let blue = rects.iter().find(|r| r.4 == 0xff0000ff).ok_or("no blue box")?;
    if red.2 != 100 || blue.0 != 110 || blue.2 != 690 {
        return Err(alloc::format!("flex: red {:?} blue {:?}", red, blue));
    }
    let lines: Vec<i32> = p.frag.items.iter().filter_map(|i| if let Item::Text { y, text, .. } = i { if text.contains("one") || text.contains("seven") { Some(*y) } else { None } } else { None }).collect();
    if lines.len() < 2 || lines[0] == lines[lines.len() - 1] {
        return Err(alloc::format!("paragraph did not wrap: {:?}", lines));
    }
    let a = p.frag.items.iter().find_map(|i| if let Item::Text { x, text, .. } = i { (text == "a").then_some(*x) } else { None }).ok_or("no cell a")?;
    let b = p.frag.items.iter().find_map(|i| if let Item::Text { x, text, .. } = i { (text == "bbbbbb").then_some(*x) } else { None }).ok_or("no cell b")?;
    if b <= a + 5 {
        return Err("table cells overlap".into());
    }
    let mag = rects.iter().find(|r| r.4 == 0xffff00ff).ok_or("no grid area c")?;
    let cyan = rects.iter().find(|r| r.4 == 0xff00ffff).ok_or("no grid item 2")?;
    let yel = rects.iter().find(|r| r.4 == 0xffffff00).ok_or("no grid item 3")?;
    if cyan.2 != 100 || yel.0 != 110 || yel.2 != 690 || yel.1 != cyan.1 || mag.2 != 800 || mag.1 < cyan.1 + 20 {
        return Err(alloc::format!("grid: c {:?} 2 {:?} 3 {:?}", mag, cyan, yel));
    }
    let green = rects.iter().find(|r| r.4 == 0xff00ff00).ok_or("no float")?;
    let flo: Vec<(i32, i32)> = p.frag.items.iter().filter_map(|i| if let Item::Text { x, y, text, .. } = i { text.starts_with("flo").then_some((*x + font::width(Face::SANS, 16, text), *y)) } else { None }).collect();
    if green.0 < 150 || flo.is_empty() || flo.iter().any(|&(end, y)| y < green.1 + green.3 - 5 && end > green.0 + 2) || !flo.iter().any(|&(_, y)| y >= green.1 + green.3 - 5) {
        return Err(alloc::format!("float {:?} text {:?}", green, flo));
    }
    Ok(())
}
