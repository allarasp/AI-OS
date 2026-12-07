//! CSS: stylesheet parsing (rules, @media, @supports, @layer, @import),
//! selectors (type, class, id, attribute, combinators, structural and
//! logical pseudo-classes) with specificity, and matching against the DOM.
//! Rules are indexed by their rightmost id / class / tag so a page with
//! thousands of rules and elements stays fast.

use super::dom::{Dom, NodeId};
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

#[derive(Clone, Debug)]
pub struct Decl {
    /// lower case; custom properties keep their case
    pub name: String,
    pub value: String,
    pub important: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum AttrOp {
    Exists,
    Eq,
    Word,     // ~=
    Dash,     // |=
    Prefix,   // ^=
    Suffix,   // $=
    Contains, // *=
}

#[derive(Clone, Debug, PartialEq)]
enum Pseudo {
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthChild(i32, i32, bool),  // a, b, from end
    NthOfType(i32, i32, bool), // a, b, from end
    Root,
    Empty,
    Link,
    Checked,
    Disabled,
    Enabled,
    Not(Vec<Complex>),
    Is(Vec<Complex>),
    Has(Vec<Complex>),
    /// :hover, :focus, :visited ... never match (no interaction state yet)
    Never,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<(String, AttrOp, String, bool)>,
    pseudos: Vec<Pseudo>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Comb {
    Descendant,
    Child,
    Next,
    Later,
}

/// A complex selector, stored right to left: parts[0] is the subject.
#[derive(Clone, Debug, PartialEq)]
pub struct Complex {
    parts: Vec<(Compound, Comb)>,
    /// ::before / ::after / other pseudo-element (rule applies to it)
    pub pseudo_element: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub sel: Complex,
    pub spec: (u16, u16, u16),
    pub order: u32,
    pub decls: Arc<Vec<Decl>>,
}

#[derive(Default)]
pub struct Sheet {
    pub rules: Vec<Rule>,
    by_id: BTreeMap<String, Vec<u32>>,
    by_class: BTreeMap<String, Vec<u32>>,
    by_tag: BTreeMap<String, Vec<u32>>,
    universal: Vec<u32>,
    /// @import addresses (to fetch and add)
    pub imports: Vec<String>,
}

/// What @media queries are evaluated against.
#[derive(Clone, Copy)]
pub struct Media {
    pub width: f32,
    pub height: f32,
}

// ------------------------------------------------------------- parsing

fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = match rest[i + 2..].find("*/") {
            Some(j) => &rest[i + 2 + j + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// Index of the '}' matching the '{' at `open`, honouring strings.
fn block_end(b: &[u8], open: usize) -> usize {
    let mut depth = 0;
    let mut i = open;
    let mut q = 0u8;
    while i < b.len() {
        let c = b[i];
        if q != 0 {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                q = 0;
            }
        } else if c == b'"' || c == b'\'' {
            q = c;
        } else if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    b.len()
}

/// Split at top-level `sep` (outside parentheses, brackets and strings).
pub fn split_top(s: &str, sep: u8) -> Vec<&str> {
    let b = s.as_bytes();
    let mut v = Vec::new();
    let (mut depth, mut q, mut start) = (0i32, 0u8, 0);
    for (i, &c) in b.iter().enumerate() {
        if q != 0 {
            if c == q {
                q = 0;
            }
            continue;
        }
        match c {
            b'"' | b'\'' => q = c,
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if c == sep && depth == 0 => {
                v.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    v.push(&s[start..]);
    v
}

pub fn parse_decls(s: &str) -> Vec<Decl> {
    let mut v = Vec::new();
    for d in split_top(s, b';') {
        let Some(c) = d.find(':') else { continue };
        let name = d[..c].trim();
        if name.is_empty() {
            continue;
        }
        let mut value = d[c + 1..].trim();
        let mut important = false;
        if let Some(p) = value.to_ascii_lowercase().rfind("!important") {
            important = true;
            value = value[..p].trim();
        }
        let name = if name.starts_with("--") { name.to_string() } else { name.to_ascii_lowercase() };
        v.push(Decl { name, value: value.to_string(), important });
    }
    v
}

/// Does a media query list match? (width/height ranges, screen/all,
/// prefers-color-scheme: light, prefers-reduced-motion: no-preference).
pub fn media_matches(q: &str, m: Media) -> bool {
    let q = q.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    split_top(&q, b',').iter().any(|one| {
        let one = one.trim();
        let (neg, one) = match one.strip_prefix("not ") {
            Some(r) => (true, r.trim()),
            None => (false, one),
        };
        let one = one.strip_prefix("only ").unwrap_or(one);
        let mut ok = true;
        for part in one.split(" and ") {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            if !p.starts_with('(') {
                ok &= matches!(p, "screen" | "all");
                continue;
            }
            let inner = p.strip_prefix('(').unwrap_or(p);
            let inner = inner.strip_suffix(')').unwrap_or(inner).trim();
            ok &= feature(inner, m);
        }
        ok != neg
    })
}

fn feature(f: &str, m: Media) -> bool {
    // range syntax: (width >= 600px), (400px <= width <= 800px)
    for op in [">=", "<=", ">", "<"] {
        if f.contains(op) {
            let parts: Vec<&str> = f.split(|c| c == '<' || c == '>' || c == '=').map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
            let val = |name: &str| if name.contains("height") { m.height } else { m.width };
            if parts.len() == 2 {
                let (a, b) = (parts[0], parts[1]);
                let (feat, len, feat_left) = if a.contains("width") || a.contains("height") { (a, b, true) } else { (b, a, false) };
                let Some(l) = media_len(len) else { return false };
                let v = val(feat);
                let (lt, eq) = (f.contains('<'), f.contains('='));
                return match (feat_left, lt) {
                    (true, true) => v < l || (eq && v == l),
                    (true, false) => v > l || (eq && v == l),
                    (false, true) => l < v || (eq && v == l),
                    (false, false) => l > v || (eq && v == l),
                };
            }
            if parts.len() == 3 {
                let (Some(lo), Some(hi)) = (media_len(parts[0]), media_len(parts[2])) else { return false };
                let v = val(parts[1]);
                return v >= lo.min(hi) && v <= lo.max(hi);
            }
            return false;
        }
    }
    let (k, v) = f.split_once(':').map(|(a, b)| (a.trim(), b.trim())).unwrap_or((f, ""));
    let len = media_len(v);
    match k {
        "min-width" => len.map(|l| m.width >= l).unwrap_or(false),
        "max-width" => len.map(|l| m.width <= l).unwrap_or(false),
        "min-height" => len.map(|l| m.height >= l).unwrap_or(false),
        "max-height" => len.map(|l| m.height <= l).unwrap_or(false),
        "width" => len.map(|l| m.width == l).unwrap_or(false),
        "orientation" => (v == "landscape") == (m.width >= m.height),
        "prefers-color-scheme" => v == "light",
        "prefers-reduced-motion" => v == "no-preference",
        "hover" | "any-hover" => v == "hover" || v.is_empty(),
        "pointer" | "any-pointer" => v == "fine" || v.is_empty(),
        "min-resolution" | "-webkit-min-device-pixel-ratio" | "min--moz-device-pixel-ratio" => false,
        "max-resolution" | "-webkit-max-device-pixel-ratio" => true,
        "color" => true,
        "forced-colors" | "inverted-colors" => v == "none",
        "display-mode" => v == "browser",
        _ => false,
    }
}

fn media_len(v: &str) -> Option<f32> {
    let v = v.trim();
    if v.starts_with("calc(") || v.starts_with("min(") || v.starts_with("max(") || v.starts_with("clamp(") {
        let u = super::style::Units { em: 16.0, rem: 16.0, vw: 0.0, vh: 0.0 };
        return super::style::length(v, u).filter(|l| !l.auto).map(|l| l.px);
    }
    let (num, unit) = v.split_at(v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len()));
    let n: f32 = num.trim().parse().ok()?;
    Some(match unit {
        "px" | "" => n,
        "em" | "rem" => n * 16.0,
        _ => n,
    })
}

impl Sheet {
    /// Add a stylesheet's text. `layer` orders sources (UA sheet first).
    pub fn add(&mut self, css: &str, m: Media) {
        let css = strip_comments(css);
        self.add_block(&css, m);
    }

    fn add_block(&mut self, css: &str, m: Media) {
        let b = css.as_bytes();
        let mut i = 0;
        while i < b.len() {
            while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b';' || b[i] == b'}') {
                i += 1;
            }
            if i >= b.len() {
                break;
            }
            // prelude up to '{' or ';' (statement at-rules)
            let mut j = i;
            let mut q = 0u8;
            while j < b.len() {
                let c = b[j];
                if q != 0 {
                    if c == q {
                        q = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'{' || (c == b';' && b[i] == b'@') {
                    break;
                }
                j += 1;
            }
            let prelude = css[i..j.min(b.len())].trim();
            if j >= b.len() {
                break;
            }
            if b[j] == b';' {
                // @import url(x) [media]; @charset; @layer a, b;
                if let Some(r) = prelude.strip_prefix("@import") {
                    let r = r.trim();
                    let (url, rest) = if let Some(x) = r.strip_prefix("url(") {
                        let e = x.find(')').unwrap_or(x.len());
                        (x[..e].trim().trim_matches(|c| c == '"' || c == '\''), &x[(e + 1).min(x.len())..])
                    } else {
                        let qc = r.chars().next().unwrap_or('"');
                        let x = &r[1.min(r.len())..];
                        let e = x.find(qc).unwrap_or(x.len());
                        (&x[..e], &x[(e + 1).min(x.len())..])
                    };
                    if media_matches(rest.trim().trim_start_matches("layer").trim(), m) && !url.is_empty() {
                        self.imports.push(url.to_string());
                    }
                }
                i = j + 1;
                continue;
            }
            let end = block_end(b, j);
            let body = &css[j + 1..end.min(b.len())];
            i = end + 1;
            if let Some(at) = prelude.strip_prefix('@') {
                let (name, cond) = at.split_once(|c: char| c.is_ascii_whitespace() || c == '(').map(|(a, _)| (a, &at[a.len()..])).unwrap_or((at, ""));
                match name.to_ascii_lowercase().as_str() {
                    "media" => {
                        if media_matches(cond, m) {
                            self.add_block(body, m);
                        }
                    }
                    "supports" => {
                        if !cond.contains("not ") {
                            self.add_block(body, m);
                        }
                    }
                    "layer" | "container" | "document" | "-moz-document" | "scope" => self.add_block(body, m),
                    _ => {} // font-face, keyframes, page, counter-style, property ...
                }
                continue;
            }
            let decls = Arc::new(parse_decls(body));
            if decls.is_empty() {
                continue;
            }
            for sel in split_top(prelude, b',') {
                if let Some((c, spec)) = parse_complex(sel.trim()) {
                    let idx = self.rules.len() as u32;
                    let order = idx;
                    let subj = &c.parts[0].0;
                    if let Some(id) = &subj.id {
                        self.by_id.entry(id.clone()).or_default().push(idx);
                    } else if let Some(cl) = subj.classes.first() {
                        self.by_class.entry(cl.clone()).or_default().push(idx);
                    } else if let Some(t) = &subj.tag {
                        self.by_tag.entry(t.clone()).or_default().push(idx);
                    } else {
                        self.universal.push(idx);
                    }
                    self.rules.push(Rule { sel: c, spec, order, decls: decls.clone() });
                }
            }
        }
    }

    /// Rules matching element `n` (or its pseudo-element), in cascade order
    /// (lowest priority first; !important is applied by the caller).
    pub fn matching(&self, d: &Dom, n: NodeId, pseudo: Option<&str>) -> Vec<&Rule> {
        let Some(e) = d.elem(n) else { return Vec::new() };
        let mut cand: Vec<u32> = Vec::new();
        if let Some(id) = e.id() {
            if let Some(v) = self.by_id.get(id) {
                cand.extend_from_slice(v);
            }
        }
        if let Some(cls) = e.attr("class") {
            for c in cls.split_ascii_whitespace() {
                if let Some(v) = self.by_class.get(c) {
                    cand.extend_from_slice(v);
                }
            }
        }
        if let Some(v) = self.by_tag.get(&e.tag) {
            cand.extend_from_slice(v);
        }
        cand.extend_from_slice(&self.universal);
        cand.sort_unstable();
        cand.dedup();
        let mut out: Vec<&Rule> = cand
            .iter()
            .map(|&i| &self.rules[i as usize])
            .filter(|r| r.sel.pseudo_element.as_deref() == pseudo && matches_complex(d, n, &r.sel.parts))
            .collect();
        out.sort_by(|a, b| a.spec.cmp(&b.spec).then(a.order.cmp(&b.order)));
        out
    }
}

// ------------------------------------------------------------ selectors

fn ident_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-' || b[i] == b'_' || b[i] >= 0x80 || b[i] == b'\\') {
        if b[i] == b'\\' {
            i += 1;
        }
        i += 1;
    }
    i.min(b.len())
}

fn unescape(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(n) = it.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_nth(s: &str) -> Option<(i32, i32)> {
    let s = s.trim().to_ascii_lowercase().replace(' ', "");
    let s = s.split("of").next().unwrap_or("");
    match s {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Some(p) = s.find('n') {
        let a = match &s[..p] {
            "" | "+" => 1,
            "-" => -1,
            x => x.parse().ok()?,
        };
        let b = if p + 1 < s.len() { s[p + 1..].parse().ok()? } else { 0 };
        Some((a, b))
    } else {
        Some((0, s.parse().ok()?))
    }
}

// ------------------------------------------------------------- queries

fn parse_query(sel: &str) -> Result<Vec<Complex>, String> {
    split_top(sel, b',')
        .iter()
        .map(|x| {
            let x = x.trim();
            // a leading :scope / > anchors at the element queried from
            let x = x.strip_prefix(":scope").map(|r| r.trim_start()).unwrap_or(x);
            let x = x.strip_prefix('>').map(|r| r.trim_start()).unwrap_or(x);
            parse_complex(x).map(|c| c.0).ok_or_else(|| alloc::format!("'{}' is not a valid selector", x))
        })
        .collect()
}

/// Elements below `root` (document order) matching a selector list
/// (querySelector / querySelectorAll).
pub fn select(d: &Dom, root: NodeId, sel: &str, first: bool) -> Result<Vec<NodeId>, String> {
    let list = parse_query(sel)?;
    let mut out = Vec::new();
    let mut st: Vec<NodeId> = d.nodes[root].children.iter().rev().copied().collect();
    while let Some(n) = st.pop() {
        if d.elem(n).is_some() {
            if list.iter().any(|c| c.pseudo_element.is_none() && matches_complex(d, n, &c.parts)) {
                out.push(n);
                if first {
                    break;
                }
            }
            for &c in d.nodes[n].children.iter().rev() {
                st.push(c);
            }
        }
    }
    Ok(out)
}

/// Element.matches()
pub fn matches_selector(d: &Dom, n: NodeId, sel: &str) -> Result<bool, String> {
    Ok(d.elem(n).is_some() && parse_query(sel)?.iter().any(|c| c.pseudo_element.is_none() && matches_complex(d, n, &c.parts)))
}

fn parse_list(s: &str) -> Vec<Complex> {
    split_top(s, b',').iter().filter_map(|x| parse_complex(x.trim()).map(|c| c.0)).collect()
}

/// Parse one complex selector; None if it uses something unsupported.
pub fn parse_complex(s: &str) -> Option<(Complex, (u16, u16, u16))> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut parts: Vec<(Compound, Comb)> = Vec::new();
    let mut cur = Compound::default();
    let mut started = false;
    let mut comb = Comb::Descendant;
    let mut spec = (0u16, 0u16, 0u16);
    let mut pseudo_element = None;
    let push = |parts: &mut Vec<(Compound, Comb)>, cur: &mut Compound, comb: Comb| {
        parts.push((core::mem::take(cur), comb));
    };
    while i < b.len() {
        let c = b[i];
        match c {
            b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'+' | b'~' => {
                let mut k = i;
                let mut cm = Comb::Descendant;
                while k < b.len() && matches!(b[k], b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'+' | b'~') {
                    match b[k] {
                        b'>' => cm = Comb::Child,
                        b'+' => cm = Comb::Next,
                        b'~' => cm = Comb::Later,
                        _ => {}
                    }
                    k += 1;
                }
                if started && k < b.len() {
                    push(&mut parts, &mut cur, comb);
                    comb = cm;
                    started = false;
                }
                i = k;
                continue;
            }
            b'*' => {
                started = true;
                i += 1;
            }
            b'#' => {
                let e = ident_end(b, i + 1);
                cur.id = Some(unescape(&s[i + 1..e]));
                spec.0 += 1;
                started = true;
                i = e;
            }
            b'.' => {
                let e = ident_end(b, i + 1);
                if e == i + 1 {
                    return None;
                }
                cur.classes.push(unescape(&s[i + 1..e]));
                spec.1 += 1;
                started = true;
                i = e;
            }
            b'[' => {
                let e = s[i..].find(']').map(|p| i + p)?;
                let inner = s[i + 1..e].trim();
                let (name, op, val, ci) = match inner.find(|c| c == '=') {
                    None => (inner.to_ascii_lowercase(), AttrOp::Exists, String::new(), false),
                    Some(p) => {
                        let (op, nend) = match inner.as_bytes().get(p.wrapping_sub(1)) {
                            Some(b'~') => (AttrOp::Word, p - 1),
                            Some(b'|') => (AttrOp::Dash, p - 1),
                            Some(b'^') => (AttrOp::Prefix, p - 1),
                            Some(b'$') => (AttrOp::Suffix, p - 1),
                            Some(b'*') => (AttrOp::Contains, p - 1),
                            _ => (AttrOp::Eq, p),
                        };
                        let mut v = inner[p + 1..].trim();
                        let mut ci = false;
                        if v.ends_with(" i") || v.ends_with(" I") {
                            ci = true;
                            v = v[..v.len() - 2].trim();
                        }
                        let v = v.trim_matches(|c| c == '"' || c == '\'');
                        (inner[..nend].trim().to_ascii_lowercase(), op, v.to_string(), ci)
                    }
                };
                cur.attrs.push((name, op, val, ci));
                spec.1 += 1;
                started = true;
                i = e + 1;
            }
            b':' => {
                if b.get(i + 1) == Some(&b':') {
                    let e = ident_end(b, i + 2);
                    pseudo_element = Some(s[i + 2..e].to_ascii_lowercase());
                    spec.2 += 1;
                    i = e;
                    continue;
                }
                let e = ident_end(b, i + 1);
                let name = s[i + 1..e].to_ascii_lowercase();
                let mut arg = "";
                let mut next = e;
                if b.get(e) == Some(&b'(') {
                    let mut depth = 0;
                    let mut k = e;
                    while k < b.len() {
                        if b[k] == b'(' {
                            depth += 1;
                        } else if b[k] == b')' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        k += 1;
                    }
                    arg = &s[e + 1..k.min(b.len())];
                    next = (k + 1).min(b.len());
                }
                i = next;
                started = true;
                let p = match name.as_str() {
                    // legacy single-colon pseudo-elements
                    "before" | "after" | "first-line" | "first-letter" => {
                        pseudo_element = Some(name.clone());
                        spec.2 += 1;
                        continue;
                    }
                    "first-child" => Pseudo::FirstChild,
                    "last-child" => Pseudo::LastChild,
                    "only-child" => Pseudo::OnlyChild,
                    "first-of-type" => Pseudo::FirstOfType,
                    "last-of-type" => Pseudo::LastOfType,
                    "only-of-type" => Pseudo::OnlyOfType,
                    "nth-child" => parse_nth(arg).map(|(a, b)| Pseudo::NthChild(a, b, false))?,
                    "nth-last-child" => parse_nth(arg).map(|(a, b)| Pseudo::NthChild(a, b, true))?,
                    "nth-of-type" => parse_nth(arg).map(|(a, b)| Pseudo::NthOfType(a, b, false))?,
                    "nth-last-of-type" => parse_nth(arg).map(|(a, b)| Pseudo::NthOfType(a, b, true))?,
                    "root" => Pseudo::Root,
                    "empty" => Pseudo::Empty,
                    "link" | "any-link" => Pseudo::Link,
                    "checked" => Pseudo::Checked,
                    "disabled" => Pseudo::Disabled,
                    "enabled" => Pseudo::Enabled,
                    "not" => {
                        let l = parse_list(arg);
                        // specificity of :not() is that of its most specific argument
                        if let Some(sp) = split_top(arg, b',').iter().filter_map(|x| parse_complex(x.trim()).map(|c| c.1)).max() {
                            spec = (spec.0 + sp.0, spec.1 + sp.1, spec.2 + sp.2);
                        }
                        Pseudo::Not(l)
                    }
                    "is" | "matches" | "-webkit-any" | "-moz-any" => {
                        if let Some(sp) = split_top(arg, b',').iter().filter_map(|x| parse_complex(x.trim()).map(|c| c.1)).max() {
                            spec = (spec.0 + sp.0, spec.1 + sp.1, spec.2 + sp.2);
                        }
                        Pseudo::Is(parse_list(arg))
                    }
                    "where" => Pseudo::Is(parse_list(arg)),
                    "has" => Pseudo::Has(parse_list(arg.trim_start_matches(|c| c == '>' || c == ' '))),
                    "hover" | "focus" | "focus-within" | "focus-visible" | "active" | "visited" | "target" | "placeholder-shown" | "invalid" | "indeterminate" | "fullscreen" | "modal" | "popover-open" | "open" | "defined" | "autofill" | "-webkit-autofill" => {
                        if name == "defined" {
                            continue;
                        }
                        Pseudo::Never
                    }
                    "required" | "optional" | "valid" | "read-only" | "read-write" | "lang" | "dir" | "scope" | "host" => {
                        continue;
                    }
                    _ => return None,
                };
                if !matches!(p, Pseudo::Not(_) | Pseudo::Is(_)) {
                    spec.1 += 1;
                }
                cur.pseudos.push(p);
            }
            _ if c.is_ascii_alphabetic() || c == b'-' || c == b'_' || c >= 0x80 => {
                let e = ident_end(b, i);
                cur.tag = Some(s[i..e].to_ascii_lowercase());
                spec.2 += 1;
                started = true;
                i = e;
            }
            b'|' => i += 1, // namespaces: ignore
            _ => return None,
        }
    }
    if !started && parts.is_empty() {
        if pseudo_element.is_some() {
            started = true;
        } else {
            return None;
        }
    }
    if started {
        push(&mut parts, &mut cur, comb);
    }
    // stored right to left: each part's comb links it to the part before
    // it in source order, so shift the combinators by one
    let n = parts.len();
    let mut rtl: Vec<(Compound, Comb)> = Vec::with_capacity(n);
    for k in (0..n).rev() {
        let comb_to_left = if k > 0 { parts[k].1 } else { Comb::Descendant };
        rtl.push((parts[k].0.clone(), comb_to_left));
    }
    Some((Complex { parts: rtl, pseudo_element }, spec))
}

fn attr_ok(e: &super::dom::Element, name: &str, op: &AttrOp, val: &str, ci: bool) -> bool {
    let Some(v) = e.attr(name) else { return false };
    let (v, val) = if ci { (v.to_ascii_lowercase(), val.to_ascii_lowercase()) } else { (v.to_string(), val.to_string()) };
    match op {
        AttrOp::Exists => true,
        AttrOp::Eq => v == val,
        AttrOp::Word => v.split_ascii_whitespace().any(|w| w == val),
        AttrOp::Dash => v == val || v.starts_with(&(val.clone() + "-")),
        AttrOp::Prefix => !val.is_empty() && v.starts_with(&val),
        AttrOp::Suffix => !val.is_empty() && v.ends_with(&val),
        AttrOp::Contains => !val.is_empty() && v.contains(&val),
    }
}

fn nth(a: i32, b: i32, pos: i32) -> bool {
    if a == 0 {
        return pos == b;
    }
    let k = pos - b;
    k % a == 0 && k / a >= 0
}

fn matches_compound(d: &Dom, n: NodeId, c: &Compound) -> bool {
    let Some(e) = d.elem(n) else { return false };
    if let Some(t) = &c.tag {
        if *t != e.tag {
            return false;
        }
    }
    if let Some(id) = &c.id {
        if e.id() != Some(id.as_str()) {
            return false;
        }
    }
    for cl in &c.classes {
        if !e.has_class(cl) {
            return false;
        }
    }
    for (name, op, val, ci) in &c.attrs {
        if !attr_ok(e, name, op, val, *ci) {
            return false;
        }
    }
    for p in &c.pseudos {
        let ok = match p {
            Pseudo::FirstChild => d.sibling_pos(n).0 == 1,
            Pseudo::LastChild => {
                let (i, c) = d.sibling_pos(n);
                i == c
            }
            Pseudo::OnlyChild => d.sibling_pos(n).1 == 1,
            Pseudo::FirstOfType => d.type_pos(n).0 == 1,
            Pseudo::LastOfType => {
                let (i, c) = d.type_pos(n);
                i == c
            }
            Pseudo::OnlyOfType => d.type_pos(n).1 == 1,
            Pseudo::NthChild(a, b, end) => {
                let (i, c) = d.sibling_pos(n);
                nth(*a, *b, if *end { (c - i + 1) as i32 } else { i as i32 })
            }
            Pseudo::NthOfType(a, b, end) => {
                let (i, c) = d.type_pos(n);
                nth(*a, *b, if *end { (c - i + 1) as i32 } else { i as i32 })
            }
            Pseudo::Root => n == d.html,
            Pseudo::Empty => d.nodes[n].children.iter().all(|&c| d.text(c).map(|t| t.is_empty()).unwrap_or(false)),
            Pseudo::Link => e.tag == "a" && e.attr("href").is_some(),
            Pseudo::Checked => e.attr("checked").is_some() || e.attr("selected").is_some(),
            Pseudo::Disabled => e.attr("disabled").is_some(),
            Pseudo::Enabled => e.attr("disabled").is_none() && matches!(e.tag.as_str(), "input" | "button" | "select" | "textarea"),
            Pseudo::Not(l) => !l.iter().any(|c| matches_complex(d, n, &c.parts)),
            Pseudo::Is(l) => l.iter().any(|c| matches_complex(d, n, &c.parts)),
            Pseudo::Has(l) => {
                // descendants only (the common use)
                let mut st: Vec<NodeId> = d.nodes[n].children.clone();
                let mut found = false;
                let mut budget = 4000;
                while let Some(x) = st.pop() {
                    budget -= 1;
                    if budget == 0 {
                        break;
                    }
                    if l.iter().any(|c| matches_complex(d, x, &c.parts)) {
                        found = true;
                        break;
                    }
                    st.extend_from_slice(&d.nodes[x].children);
                }
                found
            }
            Pseudo::Never => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

/// Match right to left with backtracking over descendant combinators.
fn matches_complex(d: &Dom, n: NodeId, parts: &[(Compound, Comb)]) -> bool {
    if parts.is_empty() {
        return true;
    }
    if !matches_compound(d, n, &parts[0].0) {
        return false;
    }
    if parts.len() == 1 {
        return true;
    }
    let rest = &parts[1..];
    match parts[0].1 {
        Comb::Child => d.parent(n).map(|p| matches_complex(d, p, rest)).unwrap_or(false),
        Comb::Descendant => {
            let mut p = d.parent(n);
            while let Some(x) = p {
                if d.elem(x).is_some() && matches_complex(d, x, rest) {
                    return true;
                }
                p = d.parent(x);
            }
            false
        }
        Comb::Next => d.prev_element(n).map(|p| matches_complex(d, p, rest)).unwrap_or(false),
        Comb::Later => {
            let mut p = d.prev_element(n);
            while let Some(x) = p {
                if matches_complex(d, x, rest) {
                    return true;
                }
                p = d.prev_element(x);
            }
            false
        }
    }
}

/// Self-test: parsing, specificity, matching, media queries.
pub fn selftest() -> Result<(), String> {
    let d = super::dom::parse("<div id=main class='a b'><ul><li>1</li><li class=x>2</li><li>3</li></ul><p lang=en-GB>t</p></div>");
    let m = Media { width: 1280.0, height: 800.0 };
    let mut sh = Sheet::default();
    sh.add("/* c */ #main li:nth-child(2n+1) { color: red } .a > ul li.x { color: blue !important } @media (max-width: 600px) { li { color: green } } @media screen and (min-width: 1000px) { p[lang|=en] { margin: 0 } } div:not(.zzz) p { x: y } a:hover { q: r } @font-face { font-family: f }", m);
    let lis: Vec<NodeId> = d.elements().into_iter().filter(|&n| d.tag(n) == "li").collect();
    let r0 = sh.matching(&d, lis[0], None);
    let r1 = sh.matching(&d, lis[1], None);
    let r2 = sh.matching(&d, lis[2], None);
    if r0.len() != 1 || r1.len() != 1 || r2.len() != 1 || r0[0].spec != (1, 1, 1) || !r1[0].decls[0].important {
        return Err(alloc::format!("li matches {} {} {}", r0.len(), r1.len(), r2.len()));
    }
    let p = d.find_tag("p").unwrap();
    let rp = sh.matching(&d, p, None);
    if rp.len() != 2 {
        return Err(alloc::format!("p matched {} rules", rp.len()));
    }
    if !media_matches("(width >= 1000px) and (orientation: landscape)", m) || media_matches("print", m) || media_matches("(max-width: 767px)", m) || !media_matches("screen and (max-width:calc(1300px - 1px))", m) {
        return Err("media queries".into());
    }
    Ok(())
}
