//! HTML to a readable document: a forgiving tokenizer and a builder that
//! keeps structure (headings, paragraphs, lists, quotes, preformatted text,
//! links, emphasis, simple forms) and drops presentation. No scripts run;
//! `<noscript>` content is shown instead.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Para,
    Heading(u8),
    Item { depth: u8, marker: String },
    Pre,
    Quote,
    Rule,
    /// a text field of a form (index into Doc::forms[form].inputs)
    Field { form: usize, input: usize },
    Button { form: usize, label: String },
    /// an image: alt text, source (relative to the page), the link it
    /// sits in, and the size the page declares (0 = unknown)
    Image { alt: String, src: String, link: Option<u32>, w: u16, h: u16 },
}

#[derive(Clone, Debug, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub kind: BlockKind,
    pub indent: u8,
    pub spans: Vec<Span>,
    /// inside <main>/<article>: the reader view keeps only these when the
    /// page marks its main content
    pub main: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Input {
    pub name: String,
    pub value: String,
    pub hidden: bool,
    pub label: String,
    /// a password field: shown as dots, offered to the password vault
    pub secret: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Form {
    pub action: String,
    pub post: bool,
    pub inputs: Vec<Input>,
}

#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub title: String,
    pub blocks: Vec<Block>,
    pub links: Vec<String>,
    pub forms: Vec<Form>,
    pub base: Option<String>,
    /// <meta http-equiv="refresh" content="0; url=...">
    pub refresh: Option<String>,
}

impl Doc {
    /// Plain text, for the AI and for search.
    pub fn text(&self) -> String {
        let mut s = String::new();
        if !self.title.is_empty() {
            s.push_str("# ");
            s.push_str(&self.title);
            s.push_str("\n\n");
        }
        for b in &self.blocks {
            match &b.kind {
                BlockKind::Heading(n) => {
                    for _ in 0..*n {
                        s.push('#');
                    }
                    s.push(' ');
                }
                BlockKind::Item { marker, .. } => {
                    s.push_str(marker);
                    s.push(' ');
                }
                BlockKind::Rule => s.push_str("----"),
                BlockKind::Image { alt, .. } => {
                    if !alt.is_empty() {
                        s.push_str("[image: ");
                        s.push_str(alt);
                        s.push(']');
                    }
                }
                _ => {}
            }
            for sp in &b.spans {
                s.push_str(&sp.text);
            }
            s.push('\n');
        }
        s
    }
}

pub fn entity(name: &str) -> Option<char> {
    if let Some(n) = name.strip_prefix('#') {
        let v = if let Some(h) = n.strip_prefix('x').or_else(|| n.strip_prefix('X')) { u32::from_str_radix(h, 16).ok()? } else { n.parse().ok()? };
        return char::from_u32(v).map(|c| if c == '\u{a0}' { ' ' } else { c });
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "laquo" => '«',
        "raquo" => '»',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "bdquo" => '„',
        "bull" => '•',
        "middot" => '·',
        "deg" => '°',
        "euro" => '€',
        "pound" => '£',
        "times" => '×',
        "divide" => '÷',
        "auml" => 'ä',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "Auml" => 'Ä',
        "Ouml" => 'Ö',
        "Uuml" => 'Ü',
        "otilde" => 'õ',
        "Otilde" => 'Õ',
        "scaron" => 'š',
        "Scaron" => 'Š',
        "zcaron" => 'ž',
        "Zcaron" => 'Ž',
        "eacute" => 'é',
        "aacute" => 'á',
        "szlig" => 'ß',
        "shy" => '\u{ad}',
        "zwj" | "zwnj" => '\u{200b}',
        _ => return None,
    })
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let end = tail.find(|c: char| c == ';' || c == '&' || c == '<' || c.is_whitespace()).unwrap_or(tail.len()).min(32);
        if tail[end..].starts_with(';') {
            if let Some(c) = entity(&tail[..end]) {
                if c != '\u{ad}' && c != '\u{200b}' {
                    out.push(c);
                }
                rest = &tail[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = tail;
    }
    out.push_str(rest);
    out
}

struct Tag<'a> {
    name: String,
    close: bool,
    self_close: bool,
    attrs: &'a str,
}

impl Tag<'_> {
    fn attr(&self, key: &str) -> Option<String> {
        let b = self.attrs.as_bytes();
        let mut i = 0;
        while i < b.len() {
            while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
                i += 1;
            }
            let ks = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
                i += 1;
            }
            let k = &self.attrs[ks..i];
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut v = "";
            if i < b.len() && b[i] == b'=' {
                i += 1;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                    let q = b[i];
                    let vs = i + 1;
                    i = vs;
                    while i < b.len() && b[i] != q {
                        i += 1;
                    }
                    v = &self.attrs[vs..i.min(b.len())];
                    i += 1;
                } else {
                    let vs = i;
                    while i < b.len() && !b[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    v = &self.attrs[vs..i];
                }
            }
            if !k.is_empty() && k.eq_ignore_ascii_case(key) {
                return Some(decode_entities(v));
            }
            if ks == i {
                i += 1;
            }
        }
        None
    }
}

const SKIP: [&str; 13] = ["script", "style", "template", "svg", "math", "iframe", "object", "canvas", "select", "head", "datalist", "nav", "aside"];

/// Page chrome by class/id/role: navigation, menus, banners, share bars.
/// The reader view leaves these out.
fn chrome(t: &Tag) -> bool {
    if matches!(t.name.as_str(), "html" | "body" | "main" | "article") {
        return false;
    }
    if let Some(r) = t.attr("role") {
        if matches!(r.as_str(), "navigation" | "banner" | "contentinfo" | "complementary" | "search" | "menu" | "menubar" | "dialog") {
            return true;
        }
    }
    let mut ids = t.attr("class").unwrap_or_default();
    ids.push(' ');
    ids.push_str(&t.attr("id").unwrap_or_default());
    let ids = ids.to_ascii_lowercase();
    const WORDS: [&str; 22] = [
        "navbar", "navigation", "nav-", "-nav", "menu", "dropdown", "sidebar", "cookie", "consent", "banner", "noprint", "share", "social", "advert", "promo", "subscribe", "breadcrumb", "toolbar", "editsection", "skip-link", "mw-jump", "newsletter",
    ];
    ids.split_whitespace().any(|tok| WORDS.iter().any(|w| tok.contains(w)) || tok == "nav" || tok == "ad" || tok == "ads")
}
const BLOCKS: [&str; 30] = [
    "p", "div", "section", "article", "header", "footer", "main", "nav", "aside", "ul", "ol", "dl", "dt", "dd", "table", "tr", "tbody", "thead", "figure", "figcaption", "form", "address", "details", "summary", "center", "fieldset", "legend", "caption", "hgroup", "body",
];

struct Builder {
    doc: Doc,
    cur: Option<Block>,
    bold: u32,
    italic: u32,
    code: u32,
    pre: u32,
    quote: u8,
    link: Option<u32>,
    lists: Vec<(bool, u32)>, // (ordered, counter)
    skip: Vec<String>,
    in_title: bool,
    form: Option<usize>,
    heading: Option<u8>,
    cell: bool,
    label: String,
    main: u32,
    main_tags: Vec<String>,
}

impl Builder {
    fn new() -> Self {
        Builder { doc: Doc::default(), cur: None, bold: 0, italic: 0, code: 0, pre: 0, quote: 0, link: None, lists: Vec::new(), skip: Vec::new(), in_title: false, form: None, heading: None, cell: false, label: String::new(), main: 0, main_tags: Vec::new() }
    }

    fn flush(&mut self) {
        if let Some(mut b) = self.cur.take() {
            // trim trailing whitespace; drop empty blocks
            while let Some(last) = b.spans.last_mut() {
                let t = last.text.trim_end().len();
                if t == 0 {
                    b.spans.pop();
                } else {
                    last.text.truncate(t);
                    break;
                }
            }
            if !b.spans.is_empty() || !matches!(b.kind, BlockKind::Para | BlockKind::Heading(_) | BlockKind::Pre | BlockKind::Quote | BlockKind::Item { .. }) {
                self.doc.blocks.push(b);
            }
        }
    }

    fn open(&mut self, kind: BlockKind) {
        self.flush();
        let indent = self.lists.len() as u8 + self.quote;
        self.cur = Some(Block { kind, indent, spans: Vec::new(), main: self.main > 0 });
    }

    fn text(&mut self, raw: &str) {
        if self.in_title {
            self.doc.title.push_str(&decode_entities(raw));
            return;
        }
        if !self.skip.is_empty() {
            return;
        }
        let t = decode_entities(raw);
        let t = if self.pre > 0 {
            t
        } else {
            let mut s = String::with_capacity(t.len());
            let mut ws = false;
            for c in t.chars() {
                if c.is_whitespace() {
                    ws = true;
                } else {
                    if ws {
                        s.push(' ');
                    }
                    ws = false;
                    s.push(c);
                }
            }
            if ws {
                s.push(' ');
            }
            s
        };
        if t.is_empty() {
            return;
        }
        if self.cur.is_none() {
            if self.pre == 0 && t.trim().is_empty() {
                return;
            }
            let k = if self.pre > 0 {
                BlockKind::Pre
            } else if let Some(h) = self.heading {
                BlockKind::Heading(h)
            } else if self.quote > 0 {
                BlockKind::Quote
            } else {
                BlockKind::Para
            };
            self.open(k);
        }
        let b = self.cur.as_mut().unwrap();
        let t = if b.spans.is_empty() && self.pre == 0 { String::from(t.trim_start()) } else { t };
        if t.is_empty() {
            return;
        }
        let style = (self.bold > 0 || matches!(b.kind, BlockKind::Heading(_)), self.italic > 0, self.code > 0 || self.pre > 0, self.link);
        if let Some(last) = b.spans.last_mut() {
            if (last.bold, last.italic, last.code, last.link) == style {
                if last.text.ends_with(' ') && t.starts_with(' ') {
                    last.text.push_str(&t[1..]);
                } else {
                    last.text.push_str(&t);
                }
                return;
            }
        }
        b.spans.push(Span { text: t, bold: style.0, italic: style.1, code: style.2, link: style.3 });
    }

    fn tag(&mut self, t: &Tag) {
        let n = t.name.as_str();
        // <head> may end implicitly: any body element closes it
        if self.skip.len() == 1 && self.skip[0] == "head" && !t.close && !matches!(n, "title" | "meta" | "link" | "style" | "script" | "base" | "noscript" | "template") {
            self.skip.clear();
        }
        // skipped subtrees
        if !self.skip.is_empty() {
            if t.close && self.skip.last().map(|s| s == n).unwrap_or(false) {
                self.skip.pop();
            } else if !t.close && !t.self_close && SKIP.contains(&n) && self.skip.last().map(|s| s == n).unwrap_or(false) {
                self.skip.push(String::from(n));
            }
            if n == "title" && !t.close {
                self.in_title = true;
            } else if n == "title" {
                self.in_title = false;
            }
            if n == "meta" {
                self.meta(t);
            }
            if n == "base" {
                self.doc.base = t.attr("href");
            }
            return;
        }
        if !t.close && !t.self_close && !matches!(n, "br" | "hr" | "img" | "input" | "meta" | "link" | "base" | "wbr" | "source" | "col") {
            let style = t.attr("style").unwrap_or_default().to_ascii_lowercase().replace(' ', "");
            if t.attr("hidden").is_some() || t.attr("aria-hidden").map(|v| v == "true").unwrap_or(false) || style.contains("display:none") || style.contains("visibility:hidden") || chrome(t) {
                self.skip.push(String::from(n));
                return;
            }
            if n == "main" || n == "article" || t.attr("role").map(|r| r == "main").unwrap_or(false) {
                self.flush();
                self.main += 1;
                self.main_tags.push(String::from(n));
            }
        }
        if t.close && self.main_tags.last().map(|m| m == n).unwrap_or(false) {
            self.flush();
            self.main_tags.pop();
            self.main = self.main.saturating_sub(1);
        }
        if t.close {
            match n {
                "b" | "strong" => self.bold = self.bold.saturating_sub(1),
                "i" | "em" | "cite" | "var" => self.italic = self.italic.saturating_sub(1),
                "code" | "kbd" | "samp" | "tt" => self.code = self.code.saturating_sub(1),
                "a" => self.link = None,
                "pre" => {
                    self.pre = self.pre.saturating_sub(1);
                    self.flush();
                }
                "blockquote" => {
                    self.quote = self.quote.saturating_sub(1);
                    self.flush();
                }
                "ul" | "ol" => {
                    self.lists.pop();
                    self.flush();
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    self.heading = None;
                    self.flush();
                }
                "form" => {
                    self.flush();
                    self.form = None;
                }
                "td" | "th" => self.cell = false,
                "title" => self.in_title = false,
                "li" => self.flush(),
                _ if BLOCKS.contains(&n) => self.flush(),
                _ => {}
            }
            return;
        }
        match n {
            _ if SKIP.contains(&n) && !t.self_close => {
                if n == "head" {
                    // keep scanning head for title/meta/base
                }
                self.skip.push(String::from(n));
            }
            "title" => self.in_title = true,
            "meta" => self.meta(t),
            "base" => self.doc.base = t.attr("href"),
            "br" => {
                if self.pre > 0 {
                    self.text("\n");
                } else if let Some(b) = &self.cur {
                    let k = b.kind.clone();
                    self.flush();
                    let k = match k {
                        BlockKind::Item { depth, .. } => BlockKind::Item { depth, marker: String::new() },
                        k => k,
                    };
                    self.open(k);
                }
            }
            "hr" => {
                self.open(BlockKind::Rule);
                self.flush();
            }
            "b" | "strong" => self.bold += 1,
            "i" | "em" | "cite" | "var" => self.italic += 1,
            "code" | "kbd" | "samp" | "tt" => self.code += 1,
            "a" => {
                if let Some(h) = t.attr("href") {
                    self.doc.links.push(h);
                    self.link = Some(self.doc.links.len() as u32 - 1);
                }
            }
            "pre" => {
                self.pre += 1;
                self.open(BlockKind::Pre);
            }
            "blockquote" => {
                self.quote += 1;
                self.open(BlockKind::Quote);
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.push((n == "ol", 0));
            }
            "li" => {
                let depth = self.lists.len().max(1) as u8;
                let marker = match self.lists.last_mut() {
                    Some((true, c)) => {
                        *c += 1;
                        alloc::format!("{}.", c)
                    }
                    _ => String::from(if depth == 1 { "•" } else { "◦" }),
                };
                self.open(BlockKind::Item { depth, marker });
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let lvl = n.as_bytes()[1] - b'0';
                self.heading = Some(lvl);
                self.open(BlockKind::Heading(lvl));
            }
            "td" | "th" => {
                if self.cell {
                    self.text(" ");
                }
                if self.cur.as_ref().map(|b| !b.spans.is_empty()).unwrap_or(false) {
                    self.text(" · ");
                }
                self.cell = true;
                if n == "th" {
                    self.bold += 1;
                    // closed at </th> by the generic rule below is not
                    // tracked; keep it simple: th text is bold until </tr>
                }
            }
            "tr" => {
                self.flush();
                self.bold = 0;
            }
            "img" => {
                let alt = t.attr("alt").unwrap_or_default();
                let dim = |k: &str| t.attr(k).and_then(|v| v.trim_end_matches("px").trim().parse::<u32>().ok()).unwrap_or(0);
                let (w, h) = (dim("width"), dim("height"));
                let src = pick_src(t);
                let tiny = (w > 0 && w <= 2) || (h > 0 && h <= 2);
                if let Some(src) = src.filter(|_| !tiny) {
                    self.flush();
                    self.doc.blocks.push(Block { kind: BlockKind::Image { alt: String::from(alt.trim()), src, link: self.link, w: w.min(9999) as u16, h: h.min(9999) as u16 }, indent: self.lists.len() as u8, spans: Vec::new(), main: self.main > 0 });
                } else if !alt.trim().is_empty() && !tiny {
                    self.text(&alloc::format!("[{}]", alt.trim()));
                }
            }
            "form" => {
                self.flush();
                let action = t.attr("action").unwrap_or_default();
                let post = t.attr("method").map(|m| m.eq_ignore_ascii_case("post")).unwrap_or(false);
                self.doc.forms.push(Form { action, post, inputs: Vec::new() });
                self.form = Some(self.doc.forms.len() - 1);
            }
            "label" => self.label.clear(),
            "input" | "textarea" | "button" => self.input(t),
            _ if BLOCKS.contains(&n) => self.flush(),
            _ => {}
        }
    }

    fn input(&mut self, t: &Tag) {
        let Some(f) = self.form else {
            if t.name == "button" {
                return;
            }
            return;
        };
        let style = t.attr("style").unwrap_or_default().to_ascii_lowercase().replace(' ', "");
        let invisible = t.attr("hidden").is_some() || style.contains("display:none");
        let ty = t.attr("type").unwrap_or_else(|| String::from(if t.name == "button" { "submit" } else { "text" })).to_ascii_lowercase();
        let name = t.attr("name").unwrap_or_default();
        let value = t.attr("value").unwrap_or_default();
        match ty.as_str() {
            _ if invisible => self.doc.forms[f].inputs.push(Input { name, value, hidden: true, label: String::new(), secret: false }),
            "hidden" => self.doc.forms[f].inputs.push(Input { name, value, hidden: true, label: String::new(), secret: false }),
            "submit" | "image" => {
                self.flush();
                let label = if value.is_empty() { String::from("Submit") } else { value };
                if !name.is_empty() {
                    self.doc.forms[f].inputs.push(Input { name, value: label.clone(), hidden: true, label: String::new(), secret: false });
                }
                self.doc.blocks.push(Block { kind: BlockKind::Button { form: f, label }, indent: 0, spans: Vec::new(), main: self.main > 0 });
            }
            "checkbox" | "radio" => {
                // no widget yet: a box that is ticked in the page is sent
                if !name.is_empty() && t.attr("checked").is_some() {
                    let value = if value.is_empty() { String::from("on") } else { value };
                    self.doc.forms[f].inputs.push(Input { name, value, hidden: true, label: String::new(), secret: false });
                }
            }
            "text" | "search" | "email" | "url" | "tel" | "number" | "textarea" | "password" | "" => {
                if name.is_empty() {
                    return;
                }
                self.flush();
                let secret = ty == "password";
                let label = t.attr("placeholder").or_else(|| t.attr("aria-label")).unwrap_or_else(|| String::from(if secret { "password" } else { name.as_str() }));
                self.doc.forms[f].inputs.push(Input { name, value: if secret { String::new() } else { value }, hidden: false, label, secret });
                let input = self.doc.forms[f].inputs.len() - 1;
                self.doc.blocks.push(Block { kind: BlockKind::Field { form: f, input }, indent: 0, spans: Vec::new(), main: self.main > 0 });
            }
            _ => {}
        }
    }

    fn meta(&mut self, t: &Tag) {
        if t.attr("http-equiv").map(|v| v.eq_ignore_ascii_case("refresh")).unwrap_or(false) {
            if let Some(c) = t.attr("content") {
                if let Some(i) = c.to_ascii_lowercase().find("url=") {
                    let u = c[i + 4..].trim().trim_matches(|ch| ch == '\'' || ch == '"');
                    self.doc.refresh = Some(String::from(u));
                }
            }
        }
    }
}

/// The image address to load: srcset (the candidate closest to 800 px
/// wide, skipping WebP and SVG), lazy-loading attributes, then src.
fn pick_src(t: &Tag) -> Option<String> {
    let usable = |u: &str| {
        let l = u.to_ascii_lowercase();
        let path = l.split('?').next().unwrap_or("");
        !u.is_empty() && !l.starts_with("data:") && !path.ends_with(".svg") && !path.ends_with(".webp")
    };
    for set in ["data-srcset", "srcset"] {
        if let Some(ss) = t.attr(set) {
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
                    best = Some((score, String::from(u)));
                }
            }
            if let Some((_, u)) = best {
                return Some(u);
            }
        }
    }
    for a in ["data-src", "data-lazy-src", "data-original", "src"] {
        if let Some(u) = t.attr(a) {
            let u = String::from(u.trim());
            if usable(&u) {
                return Some(u);
            }
        }
    }
    None
}

/// Parse a page.
pub fn parse(src: &str) -> Doc {
    let mut b = Builder::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        // flush text before the tag
        if text_start < i {
            b.text(&src[text_start..i]);
        }
        if src[i..].starts_with("<!--") {
            i = src[i + 4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(bytes.len());
            text_start = i;
            continue;
        }
        if src[i..].starts_with("<!") || src[i..].starts_with("<?") {
            i = src[i..].find('>').map(|p| i + p + 1).unwrap_or(bytes.len());
            text_start = i;
            continue;
        }
        let close = bytes.get(i + 1) == Some(&b'/');
        let ns = i + 1 + close as usize;
        let mut j = ns;
        while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b':') {
            j += 1;
        }
        if j == ns {
            // a lone '<' in text
            i += 1;
            continue;
        }
        let name = src[ns..j].to_ascii_lowercase();
        // find the end of the tag, respecting quotes
        let mut k = j;
        let mut q = 0u8;
        while k < bytes.len() {
            let c = bytes[k];
            if q != 0 {
                if c == q {
                    q = 0;
                }
            } else if c == b'"' || c == b'\'' {
                q = c;
            } else if c == b'>' {
                break;
            }
            k += 1;
        }
        let self_close = k > 0 && bytes.get(k - 1) == Some(&b'/');
        let attrs = &src[j..k.min(bytes.len())];
        let tag = Tag { name: name.clone(), close, self_close, attrs };
        b.tag(&tag);
        i = (k + 1).min(bytes.len());
        // raw text elements: skip to their end tag
        if !close && (name == "script" || name == "style" || name == "textarea" || name == "title") {
            let end = alloc::format!("</{}", name);
            let lower_tail = &src[i..];
            let p = find_ci(lower_tail, &end).unwrap_or(lower_tail.len());
            if name == "title" {
                b.doc.title.push_str(&decode_entities(lower_tail[..p].trim()));
                b.in_title = false;
            } else if name == "textarea" {
                if let Some(f) = b.form {
                    if let Some(inp) = b.doc.forms[f].inputs.last_mut() {
                        inp.value = decode_entities(&lower_tail[..p]);
                    }
                }
            }
            i += p;
            if name != "title" && name != "textarea" {
                // the close tag is processed normally (pops the skip stack)
            }
        }
        text_start = i;
    }
    if text_start < bytes.len() {
        b.text(&src[text_start..]);
    }
    b.flush();
    let mut doc = b.doc;
    doc.title = String::from(doc.title.trim());
    // reader view: when the page marks its main content, keep just that
    let main_chars: usize = doc.blocks.iter().filter(|b| b.main).map(|b| b.spans.iter().map(|s| s.text.len()).sum::<usize>()).sum();
    if main_chars > 400 {
        doc.blocks.retain(|b| b.main);
    }
    if doc.blocks.is_empty() && !src.trim_start().starts_with('<') {
        // plain text
        doc.blocks = src.lines().map(|l| Block { kind: BlockKind::Pre, indent: 0, spans: vec![Span { text: String::from(l), code: true, ..Default::default() }], main: false }).collect();
    }
    doc
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}
