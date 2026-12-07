//! The document tree: an HTML parser that builds a DOM the way browsers
//! do for real-world markup (implied <html>/<head>/<body>, optional end
//! tags of p/li/td/tr/option..., void elements, raw-text script/style,
//! misnested end tags ignored). Nodes live in one arena, addressed by index.

use super::html::decode_entities;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub type NodeId = usize;

#[derive(Clone, Debug)]
pub struct Element {
    /// lower case
    pub tag: String,
    /// names lower case, values with entities decoded
    pub attrs: Vec<(String, String)>,
}

impl Element {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    pub fn id(&self) -> Option<&str> {
        self.attr("id")
    }
    pub fn has_class(&self, c: &str) -> bool {
        self.attr("class").map(|v| v.split_ascii_whitespace().any(|x| x == c)).unwrap_or(false)
    }
}

#[derive(Clone, Debug)]
pub enum Kind {
    Document,
    Element(Element),
    Text(String),
    Comment(String),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub kind: Kind,
}

#[derive(Clone, Debug, Default)]
pub struct Dom {
    pub nodes: Vec<Node>,
    pub html: NodeId,
    pub head: NodeId,
    pub body: NodeId,
}

pub const VOID: [&str; 15] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr", "keygen"];
const RAW: [&str; 6] = ["script", "style", "textarea", "title", "xmp", "noscript"];
const HEAD_ONLY: [&str; 7] = ["title", "meta", "link", "style", "script", "base", "noscript"];
/// Opening one of these closes an open <p>.
const CLOSES_P: [&str; 33] = [
    "address", "article", "aside", "blockquote", "center", "details", "dialog", "dir", "div", "dl", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "main", "menu", "nav", "ol", "p", "pre", "section", "table", "ul",
];

impl Dom {
    pub fn elem(&self, n: NodeId) -> Option<&Element> {
        match &self.nodes[n].kind {
            Kind::Element(e) => Some(e),
            _ => None,
        }
    }
    pub fn tag(&self, n: NodeId) -> &str {
        self.elem(n).map(|e| e.tag.as_str()).unwrap_or("")
    }
    pub fn text(&self, n: NodeId) -> Option<&str> {
        match &self.nodes[n].kind {
            Kind::Text(t) => Some(t),
            _ => None,
        }
    }
    pub fn parent(&self, n: NodeId) -> Option<NodeId> {
        self.nodes[n].parent
    }
    /// Element children only.
    pub fn element_children(&self, n: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes[n].children.iter().copied().filter(move |&c| matches!(self.nodes[c].kind, Kind::Element(_)))
    }
    /// (index among element siblings, number of element siblings), 1-based index.
    pub fn sibling_pos(&self, n: NodeId) -> (usize, usize) {
        let Some(p) = self.parent(n) else { return (1, 1) };
        let mut idx = 0;
        let mut count = 0;
        for c in self.element_children(p) {
            count += 1;
            if c == n {
                idx = count;
            }
        }
        (idx, count)
    }
    /// (index, count) among element siblings of the same tag.
    pub fn type_pos(&self, n: NodeId) -> (usize, usize) {
        let Some(p) = self.parent(n) else { return (1, 1) };
        let t = self.tag(n);
        let mut idx = 0;
        let mut count = 0;
        for c in self.element_children(p) {
            if self.tag(c) == t {
                count += 1;
                if c == n {
                    idx = count;
                }
            }
        }
        (idx, count)
    }
    pub fn prev_element(&self, n: NodeId) -> Option<NodeId> {
        let p = self.parent(n)?;
        let mut prev = None;
        for c in self.element_children(p) {
            if c == n {
                return prev;
            }
            prev = Some(c);
        }
        None
    }
    /// All text below `n`, concatenated.
    pub fn text_content(&self, n: NodeId) -> String {
        let mut s = String::new();
        let mut st = alloc::vec![n];
        while let Some(x) = st.pop() {
            match &self.nodes[x].kind {
                Kind::Text(t) => s.push_str(t),
                _ => {
                    for &c in self.nodes[x].children.iter().rev() {
                        st.push(c);
                    }
                }
            }
        }
        s
    }
    /// Every element in document order.
    pub fn elements(&self) -> Vec<NodeId> {
        let mut v = Vec::new();
        let mut st = alloc::vec![0];
        while let Some(x) = st.pop() {
            if matches!(self.nodes[x].kind, Kind::Element(_)) {
                v.push(x);
            }
            for &c in self.nodes[x].children.iter().rev() {
                st.push(c);
            }
        }
        v
    }
    pub fn find_tag(&self, tag: &str) -> Option<NodeId> {
        self.elements().into_iter().find(|&n| self.tag(n) == tag)
    }
    pub fn title(&self) -> String {
        self.find_tag("title").map(|t| collapse(&self.text_content(t))).unwrap_or_default()
    }

    // ------------------------------------------------ changes (scripts)

    /// A new node not yet in the tree.
    pub fn create(&mut self, kind: Kind) -> NodeId {
        self.nodes.push(Node { parent: None, children: Vec::new(), kind });
        self.nodes.len() - 1
    }

    pub fn create_element(&mut self, tag: &str) -> NodeId {
        self.create(Kind::Element(Element { tag: tag.to_ascii_lowercase(), attrs: Vec::new() }))
    }

    /// Is `a` an ancestor of (or the same as) `n`?
    pub fn contains(&self, a: NodeId, mut n: NodeId) -> bool {
        loop {
            if n == a {
                return true;
            }
            match self.nodes[n].parent {
                Some(p) => n = p,
                None => return false,
            }
        }
    }

    /// Take `n` out of its parent (it stays alive, detached).
    pub fn detach(&mut self, n: NodeId) {
        if let Some(p) = self.nodes[n].parent.take() {
            self.nodes[p].children.retain(|&c| c != n);
        }
    }

    /// Insert `child` into `parent` before `before` (None: at the end).
    pub fn insert(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) -> Result<(), String> {
        if child >= self.nodes.len() || parent >= self.nodes.len() {
            return Err("no such node".into());
        }
        if self.contains(child, parent) {
            return Err("HierarchyRequestError: the new child contains the parent".into());
        }
        if matches!(self.nodes[parent].kind, Kind::Text(_) | Kind::Comment(_)) {
            return Err("HierarchyRequestError: this node cannot have children".into());
        }
        self.detach(child);
        let pos = match before {
            Some(b) => match self.nodes[parent].children.iter().position(|&c| c == b) {
                Some(i) => i,
                None => return Err("NotFoundError: the reference node is not a child of this node".into()),
            },
            None => self.nodes[parent].children.len(),
        };
        self.nodes[parent].children.insert(pos, child);
        self.nodes[child].parent = Some(parent);
        Ok(())
    }

    pub fn set_attr(&mut self, n: NodeId, k: &str, v: &str) {
        if let Kind::Element(e) = &mut self.nodes[n].kind {
            let k = k.to_ascii_lowercase();
            match e.attrs.iter_mut().find(|(a, _)| *a == k) {
                Some(slot) => slot.1 = v.to_string(),
                None => e.attrs.push((k, v.to_string())),
            }
        }
    }

    pub fn remove_attr(&mut self, n: NodeId, k: &str) {
        if let Kind::Element(e) = &mut self.nodes[n].kind {
            let k = k.to_ascii_lowercase();
            e.attrs.retain(|(a, _)| *a != k);
        }
    }

    /// textContent = s: text/comment data, or an element's only child.
    pub fn set_text(&mut self, n: NodeId, s: &str) {
        match &mut self.nodes[n].kind {
            Kind::Text(t) | Kind::Comment(t) => *t = s.to_string(),
            _ => {
                for c in core::mem::take(&mut self.nodes[n].children) {
                    self.nodes[c].parent = None;
                }
                if !s.is_empty() {
                    let t = self.create(Kind::Text(s.to_string()));
                    self.nodes[n].children.push(t);
                    self.nodes[t].parent = Some(n);
                }
            }
        }
    }

    /// Copy `n` (with `deep`, its subtree) from `src` into this tree,
    /// detached; returns the copy.
    pub fn import(&mut self, src: &Dom, n: NodeId, deep: bool) -> NodeId {
        let id = self.create(match &src.nodes[n].kind {
            Kind::Document => Kind::Element(Element { tag: "template".into(), attrs: Vec::new() }),
            k => k.clone(),
        });
        if deep {
            for &c in src.nodes[n].children.iter() {
                let cc = self.import(src, c, true);
                self.nodes[id].children.push(cc);
                self.nodes[cc].parent = Some(id);
            }
        }
        id
    }

    /// cloneNode(deep)
    pub fn clone_node(&mut self, n: NodeId, deep: bool) -> NodeId {
        let id = self.create(self.nodes[n].kind.clone());
        if deep {
            for c in self.nodes[n].children.clone() {
                let cc = self.clone_node(c, true);
                self.nodes[id].children.push(cc);
                self.nodes[cc].parent = Some(id);
            }
        }
        id
    }

    /// Parse an HTML fragment (innerHTML) in the context of `context_tag`;
    /// returns its top-level nodes, detached, in this tree.
    pub fn parse_fragment(&mut self, html: &str, context_tag: &str) -> Vec<NodeId> {
        // table parts need their context or <tr>/<td> would be dropped
        let (open, close, depth) = match context_tag {
            "table" => ("<table>", "</table>", 1),
            "tbody" | "thead" | "tfoot" => ("<table><tbody>", "</tbody></table>", 2),
            "tr" => ("<table><tbody><tr>", "</tr></tbody></table>", 3),
            "select" => ("<select>", "</select>", 1),
            _ => ("", "", 0),
        };
        // a leading marker keeps head-only elements (<style>, <script>) in the body
        let src = alloc::format!("<!doctype html><html><head></head><body><aios-frag>{}{}{}</aios-frag></body></html>", open, html, close);
        let frag = parse(&src);
        let mut at = frag.element_children(frag.body).next().unwrap_or(frag.body);
        for _ in 0..depth {
            match frag.element_children(at).next() {
                Some(c) => at = c,
                None => break,
            }
        }
        let tops: Vec<NodeId> = frag.nodes[at].children.clone();
        tops.into_iter().map(|c| self.import(&frag, c, true)).collect()
    }

    /// Serialize `n` as HTML (outer: including the element itself).
    pub fn serialize(&self, n: NodeId, outer: bool) -> String {
        let mut out = String::new();
        if outer {
            self.ser(n, &mut out);
        } else {
            for &c in &self.nodes[n].children {
                self.ser(c, &mut out);
            }
        }
        out
    }

    fn ser(&self, n: NodeId, out: &mut String) {
        match &self.nodes[n].kind {
            Kind::Text(t) => {
                let raw = self.nodes[n].parent.map(|p| matches!(self.tag(p), "script" | "style" | "xmp" | "noscript")).unwrap_or(false);
                if raw {
                    out.push_str(t);
                } else {
                    for c in t.chars() {
                        match c {
                            '&' => out.push_str("&amp;"),
                            '<' => out.push_str("&lt;"),
                            '>' => out.push_str("&gt;"),
                            '\u{a0}' => out.push_str("&nbsp;"),
                            c => out.push(c),
                        }
                    }
                }
            }
            Kind::Comment(t) => {
                out.push_str("<!--");
                out.push_str(t);
                out.push_str("-->");
            }
            Kind::Document => {
                for &c in &self.nodes[n].children {
                    self.ser(c, out);
                }
            }
            Kind::Element(e) => {
                out.push('<');
                out.push_str(&e.tag);
                for (k, v) in &e.attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    for c in v.chars() {
                        match c {
                            '&' => out.push_str("&amp;"),
                            '"' => out.push_str("&quot;"),
                            c => out.push(c),
                        }
                    }
                    out.push('"');
                }
                out.push('>');
                if VOID.contains(&e.tag.as_str()) {
                    return;
                }
                for &c in &self.nodes[n].children {
                    self.ser(c, out);
                }
                out.push_str("</");
                out.push_str(&e.tag);
                out.push('>');
            }
        }
    }

    fn add(&mut self, parent: NodeId, kind: Kind) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node { parent: Some(parent), children: Vec::new(), kind });
        self.nodes[parent].children.push(id);
        id
    }
}

pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Attributes of a start tag (`rest` is everything after the tag name).
fn parse_attrs(rest: &str) -> Vec<(String, String)> {
    let b = rest.as_bytes();
    let mut v: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let ks = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'>' && !(b[i] == b'/' && i + 1 >= b.len()) {
            i += 1;
        }
        if i == ks {
            i += 1;
            continue;
        }
        let k = rest[ks..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                val = decode_entities(&rest[vs..i]);
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                val = decode_entities(&rest[vs..i]);
            }
        }
        if !v.iter().any(|(n, _)| *n == k) {
            v.push((k, val));
        }
    }
    v
}

struct Builder {
    dom: Dom,
    /// open elements, innermost last
    stack: Vec<NodeId>,
    body_started: bool,
}

impl Builder {
    fn cur(&self) -> NodeId {
        *self.stack.last().unwrap()
    }

    fn in_scope(&self, tag: &str, stop: &[&str]) -> Option<usize> {
        for (i, &n) in self.stack.iter().enumerate().rev() {
            let t = self.dom.tag(n);
            if t == tag {
                return Some(i);
            }
            if stop.contains(&t) {
                return None;
            }
        }
        None
    }

    fn close_to(&mut self, idx: usize) {
        // never pop html/body
        let keep = 2.max(1);
        self.stack.truncate(idx.max(keep));
    }

    fn close_if_open(&mut self, tag: &str, stop: &[&str]) {
        if let Some(i) = self.in_scope(tag, stop) {
            self.close_to(i);
        }
    }

    fn start_body(&mut self) {
        if !self.body_started {
            self.body_started = true;
            self.stack.truncate(1);
            self.stack.push(self.dom.body);
        }
    }

    fn text(&mut self, t: &str) {
        if t.is_empty() {
            return;
        }
        if !self.body_started {
            if t.trim().is_empty() {
                return;
            }
            self.start_body();
        }
        let cur = self.cur();
        // merge with a preceding text node
        if let Some(&last) = self.dom.nodes[cur].children.last() {
            if let Kind::Text(s) = &mut self.dom.nodes[last].kind {
                s.push_str(t);
                return;
            }
        }
        self.dom.add(cur, Kind::Text(t.to_string()));
    }

    /// Comments are kept: scripts index childNodes and expect them.
    fn comment(&mut self, t: &str) {
        let cur = self.cur();
        self.dom.add(cur, Kind::Comment(t.to_string()));
    }

    fn start(&mut self, tag: &str, attrs: Vec<(String, String)>) -> Option<NodeId> {
        match tag {
            "html" => {
                merge_attrs(&mut self.dom, 1, attrs);
                return None;
            }
            "head" => return None,
            "body" => {
                merge_attrs(&mut self.dom, 3, attrs);
                self.start_body();
                return None;
            }
            _ => {}
        }
        if !self.body_started && HEAD_ONLY.contains(&tag) {
            let head = self.dom.head;
            let n = self.dom.add(head, Kind::Element(Element { tag: tag.to_string(), attrs }));
            return Some(n);
        }
        self.start_body();
        const BTN_SCOPE: [&str; 10] = ["button", "table", "td", "th", "caption", "html", "marquee", "object", "template", "applet"];
        if CLOSES_P.contains(&tag) {
            self.close_if_open("p", &BTN_SCOPE);
        }
        match tag {
            "li" => self.close_if_open("li", &["ul", "ol", "menu", "table", "html"]),
            "dt" | "dd" => {
                self.close_if_open("dt", &["dl", "table", "html"]);
                self.close_if_open("dd", &["dl", "table", "html"]);
            }
            "option" => self.close_if_open("option", &["select", "datalist", "optgroup", "html"]),
            "optgroup" => {
                self.close_if_open("option", &["select", "html"]);
                self.close_if_open("optgroup", &["select", "html"]);
            }
            "tr" => {
                self.close_if_open("tr", &["table", "html"]);
                self.close_if_open("td", &["table", "html"]);
                self.close_if_open("th", &["table", "html"]);
            }
            "td" | "th" => {
                self.close_if_open("td", &["tr", "table", "html"]);
                self.close_if_open("th", &["tr", "table", "html"]);
            }
            "thead" | "tbody" | "tfoot" => {
                for t in ["thead", "tbody", "tfoot", "tr", "td", "th"] {
                    self.close_if_open(t, &["table", "html"]);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if matches!(self.dom.tag(self.cur()), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                    self.stack.pop();
                }
            }
            "a" => self.close_if_open("a", &["html", "table", "td"]),
            _ => {}
        }
        // a <tr> straight in a <table> gets an implied <tbody>
        if tag == "tr" && self.dom.tag(self.cur()) == "table" {
            let cur = self.cur();
            let tb = self.dom.add(cur, Kind::Element(Element { tag: "tbody".into(), attrs: Vec::new() }));
            self.stack.push(tb);
        }
        let cur = self.cur();
        let n = self.dom.add(cur, Kind::Element(Element { tag: tag.to_string(), attrs }));
        Some(n)
    }

    fn end(&mut self, tag: &str) {
        match tag {
            "html" | "body" | "head" => return,
            "p" => {
                if self.in_scope("p", &["button", "table", "td", "th", "html"]).is_none() {
                    // </p> with no open <p> makes an empty paragraph
                    self.start("p", Vec::new());
                }
            }
            _ => {}
        }
        if let Some(i) = self.in_scope(tag, &["html"]) {
            if i >= 2 || !self.body_started {
                self.close_to(i);
            }
        }
    }
}

fn merge_attrs(d: &mut Dom, n: NodeId, attrs: Vec<(String, String)>) {
    if let Kind::Element(e) = &mut d.nodes[n].kind {
        for (k, v) in attrs {
            if e.attr(&k).is_none() {
                e.attrs.push((k, v));
            }
        }
    }
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    if n.len() > h.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

/// Parse a page into a tree.
pub fn parse(src: &str) -> Dom {
    let mut dom = Dom { nodes: alloc::vec![Node { parent: None, children: Vec::new(), kind: Kind::Document }], html: 1, head: 2, body: 3 };
    let e = |t: &str| Kind::Element(Element { tag: t.into(), attrs: Vec::new() });
    dom.add(0, e("html"));
    dom.add(1, e("head"));
    dom.add(1, e("body"));
    let mut b = Builder { dom, stack: alloc::vec![1, 2], body_started: false };
    let bytes = src.as_bytes();
    let (mut i, mut text_start) = (0, 0);
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let next = bytes.get(i + 1).copied().unwrap_or(0);
        if !(next.is_ascii_alphabetic() || next == b'/' || next == b'!' || next == b'?') {
            i += 1;
            continue;
        }
        if text_start < i {
            b.text(&decode_entities(&src[text_start..i]));
        }
        if src[i..].starts_with("<!--") {
            let end = src[i + 4..].find("-->").map(|p| i + 4 + p).unwrap_or(bytes.len());
            b.comment(&src[i + 4..end]);
            i = (end + 3).min(bytes.len());
            text_start = i;
            continue;
        }
        if next == b'!' || next == b'?' {
            i = src[i..].find('>').map(|p| i + p + 1).unwrap_or(bytes.len());
            text_start = i;
            continue;
        }
        // find the end of the tag, honouring quoted attribute values
        let mut j = i + 1;
        let mut q = 0u8;
        while j < bytes.len() {
            let c = bytes[j];
            if q != 0 {
                if c == q {
                    q = 0;
                }
            } else if c == b'"' || c == b'\'' {
                // quotes only start inside attributes (after '=')
                if j > 0 && (bytes[j - 1] == b'=' || bytes[j - 1].is_ascii_whitespace() && bytes[..j].iter().rev().find(|x| !x.is_ascii_whitespace()) == Some(&b'=')) {
                    q = c;
                }
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        let inner = &src[i + 1..j.min(bytes.len())];
        i = (j + 1).min(bytes.len());
        text_start = i;
        let close = inner.starts_with('/');
        let body = if close { &inner[1..] } else { inner };
        let name_end = body.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').unwrap_or(body.len());
        let name = body[..name_end].to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        if close {
            b.end(&name);
            continue;
        }
        let self_close = body.trim_end().ends_with('/');
        let foreign = self_close && b.stack.iter().any(|&s| matches!(b.dom.tag(s), "svg" | "math"));
        let attrs = parse_attrs(&body[name_end..]);
        let node = b.start(&name, attrs);
        let Some(node) = node else { continue };
        if VOID.contains(&name.as_str()) || foreign || (self_close && matches!(name.as_str(), "svg" | "path" | "circle" | "rect" | "use" | "g" | "line" | "polyline" | "polygon" | "stop" | "ellipse" | "symbol" | "image")) {
            continue;
        }
        if RAW.contains(&name.as_str()) {
            // raw text up to the matching end tag
            let close_tag = alloc::format!("</{}", name);
            let end = find_ci(&src[i..], &close_tag).map(|p| i + p).unwrap_or(bytes.len());
            let raw = &src[i..end];
            if !raw.is_empty() {
                let t = if matches!(name.as_str(), "title" | "textarea") { decode_entities(raw) } else { raw.to_string() };
                b.dom.add(node, Kind::Text(t));
            }
            i = src[end..].find('>').map(|p| end + p + 1).unwrap_or(bytes.len());
            text_start = i;
            continue;
        }
        b.stack.push(node);
    }
    if text_start < bytes.len() {
        b.text(&decode_entities(&src[text_start..]));
    }
    b.dom
}

/// Self-test of the tree builder on markup browsers repair.
pub fn selftest() -> Result<(), String> {
    let d = parse("<!doctype html><title>T &amp; t</title><p>one<p>two<ul><li>a<li>b</ul><table><tr><td>x<td>y</table><div class=\"a b\" id=k>z</div><script>if (a<b) {}</script><br>end");
    let body = d.body;
    let tags: Vec<&str> = d.element_children(body).map(|n| d.tag(n)).collect();
    if tags != ["p", "p", "ul", "table", "div", "script", "br"] {
        return Err(alloc::format!("body children {:?}", tags));
    }
    if d.title() != "T & t" {
        return Err(alloc::format!("title {:?}", d.title()));
    }
    let ul = d.find_tag("ul").unwrap();
    if d.element_children(ul).count() != 2 {
        return Err("li auto-close".into());
    }
    let tbody = d.find_tag("tbody").ok_or("no implied tbody")?;
    let tr = d.element_children(tbody).next().ok_or("no tr")?;
    if d.element_children(tr).count() != 2 {
        return Err("td auto-close".into());
    }
    let div = d.find_tag("div").unwrap();
    let e = d.elem(div).unwrap();
    if !e.has_class("b") || e.id() != Some("k") {
        return Err("attributes".into());
    }
    let sc = d.find_tag("script").unwrap();
    if d.text_content(sc) != "if (a<b) {}" {
        return Err("raw script text".into());
    }
    Ok(())
}
