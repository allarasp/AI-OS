//! Browser: a fast, script-free reader for the web. Pages are fetched over
//! TLS (Mozilla roots), parsed into structure and laid out as readable text
//! with headings, lists, links and forms (GET and POST, with cookies, so
//! logins work on sites that do not need JavaScript). Typing words instead
//! of an address searches DuckDuckGo. Ctrl+K asks Claude about the page.
//! History, bookmarks and saved passwords (an encrypted vault locked by a
//! main password) are in `web::store`; about:history, about:bookmarks,
//! about:passwords and about:cookies manage them.

use crate::gfx::{mix, rgb, Canvas, Color, Size};
use crate::hw::keyboard::{Key, KeyEvent};
use crate::net::web::{self, Url};
use crate::sys::sync::IrqLock;
use crate::ui::shell::Outcome;
use crate::ui::theme::*;
use crate::ui::Surface;
use crate::web::html::{self, BlockKind, Doc};
use crate::web::store::{self, Login};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

const BAR: i32 = 44;
const STATUS: i32 = 24;
const HOME: &str = "about:home";

/// One laid-out line.
struct Line {
    y: i32,
    h: i32,
    x: i32,
    size: Size,
    bg: Option<Color>,
    /// (text, colour, bold, link, underline)
    runs: Vec<(String, Color, bool, Option<u32>, bool)>,
    field: Option<(usize, usize)>,
    button: Option<usize>,
    /// an image (url key into Browser::imgs) drawn w x h, and its link
    image: Option<(String, i32, Option<u32>)>,
}

type Slot = Arc<IrqLock<Option<Result<web::Page, String>>>>;

/// Images of the current page: decoded (scaled to at most IMG_MAX wide),
/// failed, or still loading; plus finished downloads waiting to be taken.
const IMG_MAX: usize = 860;
const IMG_PAGE_LIMIT: usize = 80;
const IMG_PARALLEL: usize = 4;

enum Img {
    Queued,
    Loading,
    Ready(crate::web::image::Rgba, Option<(i32, Arc<Canvas>)>),
    Failed,
}

type ImgDone = Arc<IrqLock<Vec<(u64, String, Result<crate::web::image::Rgba, String>)>>>;

/// What to do once the password vault is unlocked.
#[derive(Clone, Copy, PartialEq)]
enum After {
    Save,
    Fill,
    Show,
}

/// A question in the status bar (the main password).
struct Prompt {
    label: String,
    text: Vec<char>,
    after: After,
    /// creating the vault: the first entry, waiting for confirmation
    first: Option<Option<String>>,
}

pub struct Browser {
    url: Option<Url>,
    doc: Doc,
    lines: Vec<Line>,
    laid_w: i32,
    height: i32,
    scroll: i32,
    back: Vec<Url>,
    fwd: Vec<Url>,
    address: Vec<char>,
    editing: bool,
    loading: Option<(Slot, Url, u64)>,
    status: String,
    field: Option<(usize, usize)>,
    hits: Vec<(i32, i32, i32, i32, u32)>,
    view_h: i32,
    view_w: i32,
    /// login sent with the last POST, offered to the vault after it loads
    pending_login: Option<Login>,
    offer: Option<Login>,
    prompt: Option<Prompt>,
    /// the internal page shown (about:...), when `url` is None
    internal: String,
    imgs: alloc::collections::BTreeMap<String, Img>,
    img_order: Vec<String>,
    img_done: ImgDone,
    /// page generation: downloads of a previous page are ignored
    gen: u64,
}

impl Browser {
    pub fn new() -> Self {
        let mut b = Browser {
            url: None,
            doc: Doc::default(),
            lines: Vec::new(),
            laid_w: 0,
            height: 0,
            scroll: 0,
            back: Vec::new(),
            fwd: Vec::new(),
            address: Vec::new(),
            editing: true,
            loading: None,
            status: String::from("type an address or search words, then Enter"),
            field: None,
            hits: Vec::new(),
            view_h: 400,
            view_w: 0,
            pending_login: None,
            offer: None,
            prompt: None,
            internal: String::new(),
            imgs: alloc::collections::BTreeMap::new(),
            img_order: Vec::new(),
            img_done: Arc::new(IrqLock::new(Vec::new())),
            gen: 0,
        };
        b.home();
        for (name, r) in [("cookies", crate::net::cookies::selftest()), ("password vault", store::selftest()), ("image", crate::web::image::selftest())] {
            match r {
                Ok(()) => crate::info!("browser: {} self-test ok", name),
                Err(e) => crate::warn!("browser: {} self-test FAILED: {}", name, e),
            }
        }
        b
    }

    fn home(&mut self) {
        let page = "<h1>AI-OS Browser</h1><p>A fast, script-free reader for the web, built into AI-OS. Type an address or search words above.</p>\
            <h2>Start here</h2><ul>\
            <li><a href=\"https://en.wikipedia.org/wiki/Special:Random\">A random Wikipedia article</a></li>\
            <li><a href=\"https://et.wikipedia.org/wiki/Eesti\">Eesti (Vikipeedia)</a></li>\
            <li><a href=\"https://www.err.ee/\">ERR uudised</a></li>\
            <li><a href=\"https://lite.cnn.com/\">CNN Lite</a></li>\
            <li><a href=\"https://text.npr.org/\">NPR text</a></li>\
            <li><a href=\"https://news.ycombinator.com/\">Hacker News</a></li>\
            <li><a href=\"https://html.duckduckgo.com/html/\">DuckDuckGo search</a></li></ul>\
            <h2>Keys</h2><ul><li>Ctrl+L: address bar · Alt+Left / Backspace: back · Alt+Right: forward · F5: reload</li>\
            <li>Space / Page Down, arrows, mouse wheel: scroll · Ctrl+K: ask Claude about this page</li></ul>\
            <p>JavaScript does not run here, so pages show their content without ads or trackers. Sites that need scripts may look incomplete.</p>";
        let mut page = String::from(page);
        let bm = store::bookmarks();
        if !bm.is_empty() {
            let items: String = bm.iter().map(|(u, t)| format!("<li><a href=\"{}\">{}</a></li>", esc(u), esc(t))).collect();
            page = page.replacen("<h2>Start here</h2>", &format!("<h2>Bookmarks</h2><ul>{}</ul><h2>Start here</h2>", items), 1);
        }
        let recent = store::history("", 8);
        if !recent.is_empty() {
            let items: String = recent.iter().map(|(_, u, t)| format!("<li><a href=\"{}\">{}</a></li>", esc(u), esc(if t.is_empty() { u } else { t }))).collect();
            page = page.replacen("<h2>Keys</h2>", &format!("<h2>Recently visited</h2><ul>{}</ul><p><a href=\"about:history\">All history</a> · <a href=\"about:bookmarks\">Bookmarks</a> · <a href=\"about:passwords\">Saved passwords</a> · <a href=\"about:cookies\">Cookies</a></p><h2>Keys</h2>", items), 1);
        }
        page = page.replacen("Ctrl+K: ask Claude about this page</li>", "Ctrl+K: ask Claude about this page</li><li>Ctrl+D: bookmark · Ctrl+H: history · Ctrl+S: save the password just used · Ctrl+P: fill a saved password · Tab: next field</li>", 1);
        self.doc = html::parse(&page);
        self.internal = HOME.into();
        self.url = None;
        self.address = HOME.chars().collect();
        self.laid_w = 0;
        self.scroll = 0;
    }

    pub fn navigate(&mut self, input: &str) {
        let input = input.trim();
        if input.is_empty() {
            return;
        }
        if input == HOME {
            if let Some(u) = self.url.take() {
                self.back.push(u);
            }
            self.home();
            return;
        }
        if input.starts_with("about:") {
            if let Some(u) = self.url.take() {
                self.back.push(u);
            }
            self.about(input);
            return;
        }
        let url = Url::parse(input)
            .or_else(|| if !input.contains(' ') && input.contains('.') { Url::parse(&format!("https://{}", input)) } else { None })
            .unwrap_or_else(|| Url::parse(&format!("https://html.duckduckgo.com/html/?q={}", web::encode(input))).unwrap());
        self.go(url, true);
    }

    fn go(&mut self, url: Url, push: bool) {
        // DuckDuckGo result links point at a redirector: go straight there
        let url = if url.host.ends_with("duckduckgo.com") && url.path.starts_with("/l/") {
            url.path.split(|c| c == '?' || c == '&').find_map(|kv| kv.strip_prefix("uddg=")).and_then(|v| Url::parse(&web::decode(v))).unwrap_or(url)
        } else {
            url
        };
        if push {
            if let Some(u) = self.url.clone() {
                self.back.push(u);
            }
            self.fwd.clear();
        }
        self.load(url, None);
    }

    fn load(&mut self, url: Url, post: Option<String>) {
        self.offer = None;
        self.address = url.to_string().chars().collect();
        self.editing = false;
        self.status = format!("loading {} ...", url.host);
        let slot: Slot = Arc::new(IrqLock::new(None));
        let s2 = slot.clone();
        let u2 = url.clone();
        crate::sys::task::spawn("browser", async move {
            let r = web::fetch(&u2, post).await;
            *s2.lock() = Some(r);
            crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
        });
        self.loading = Some((slot, url, crate::time::uptime_ms()));
    }

    fn poll(&mut self) {
        self.poll_images();
        let Some((slot, url, t0)) = &self.loading else { return };
        let Some(r) = slot.lock().take() else { return };
        let (url, ms) = (url.clone(), crate::time::uptime_ms() - *t0);
        self.loading = None;
        match r {
            Ok(p) => {
                let ct = p.content_type.to_ascii_lowercase();
                let text = String::from_utf8_lossy(&p.body).into_owned();
                self.doc = if ct.contains("html") || ct.is_empty() || ct.contains("xml") {
                    html::parse(&text)
                } else if ct.starts_with("text/") || ct.contains("json") {
                    html::parse(&format!("<pre>{}</pre>", text.replace('&', "&amp;").replace('<', "&lt;")))
                } else {
                    html::parse(&format!("<h1>{}</h1><p>This is a {} file ({} KB). The browser shows web pages and text.</p>", p.url.path, p.content_type, p.body.len() / 1024))
                };
                if self.doc.title.is_empty() {
                    self.doc.title = p.url.host.clone();
                }
                self.status = format!("{} · {} KB · {} ms{}", if p.status == 200 { String::from("done") } else { format!("HTTP {}", p.status) }, p.body.len() / 1024, ms, if p.secure { " · secure" } else { " · not encrypted" });
                crate::info!("browser: {} HTTP {} {} KB {} ms, {} blocks, {} links", p.url.to_string(), p.status, p.body.len() / 1024, ms, self.doc.blocks.len(), self.doc.links.len());
                self.address = p.url.to_string().chars().collect();
                if p.status < 400 {
                    store::add_history(&p.url.to_string(), &self.doc.title);
                }
                let host = p.url.host.clone();
                self.url = Some(p.url);
                self.internal.clear();
                self.scroll = 0;
                self.laid_w = 0;
                self.field = None;
                self.start_images();
                if let Some(l) = self.pending_login.take() {
                    if p.status < 400 {
                        let known = store::logins_for(&l.host).map(|v| v.contains(&l)).unwrap_or(false);
                        if !known {
                            self.status = format!("Ctrl+S saves the password for {} on {}", if l.user.is_empty() { "this login" } else { &l.user }, l.host);
                            self.offer = Some(l);
                        }
                    }
                } else if self.has_password_field() {
                    match store::logins_for(&host) {
                        Some(v) if !v.is_empty() => self.fill(&v[0]),
                        None if store::vault_exists() => self.status = String::from("this page asks for a password: Ctrl+P fills a saved one"),
                        _ => {}
                    }
                }
                if let Some(r) = self.doc.refresh.clone() {
                    if let Some(next) = self.url.as_ref().and_then(|u| u.join(&r)) {
                        self.go(next, false);
                    }
                }
            }
            Err(e) => {
                self.pending_login = None;
                self.status = format!("could not load {}: {}", url.host, e);
                self.doc = html::parse(&format!("<h1>Page not loaded</h1><p>{}</p><p>{}</p>", url.to_string().replace('<', "&lt;"), e.replace('<', "&lt;")));
                self.laid_w = 0;
            }
        }
    }

    fn base(&self) -> Option<Url> {
        let u = self.url.clone()?;
        match &self.doc.base {
            Some(b) => u.join(b),
            None => Some(u),
        }
    }

    fn follow(&mut self, link: u32) {
        let Some(href) = self.doc.links.get(link as usize).cloned() else { return };
        if href.starts_with('#') {
            return;
        }
        if href.starts_with("about:") {
            self.navigate(&href);
            return;
        }
        let target = match self.base() {
            Some(b) => b.join(&href),
            None => Url::parse(&href),
        };
        match target {
            Some(u) => self.go(u, true),
            None => self.status = format!("cannot open {}", href),
        }
    }

    fn submit(&mut self, form: usize) {
        let Some(f) = self.doc.forms.get(form).cloned() else { return };
        let q: Vec<String> = f.inputs.iter().filter(|i| !i.name.is_empty()).map(|i| format!("{}={}", web::encode(&i.name), web::encode(&i.value))).collect();
        if f.action.starts_with("about:") {
            let a = f.action.split('?').next().unwrap_or("").to_string();
            self.navigate(&format!("{}?{}", a, q.join("&")));
            return;
        }
        let base = self.base();
        let action = if f.action.is_empty() { base.clone() } else { base.as_ref().and_then(|b| b.join(&f.action)).or_else(|| Url::parse(&f.action)) };
        let Some(mut u) = action else { return };
        if f.post {
            // remember the login (shown to the vault only if it succeeds)
            self.pending_login = None;
            if let Some(pi) = f.inputs.iter().position(|i| i.secret && !i.value.is_empty()) {
                let user = f.inputs[..pi].iter().rev().find(|i| !i.hidden && !i.secret && !i.value.is_empty()).map(|i| i.value.clone()).unwrap_or_default();
                self.pending_login = Some(Login { host: u.host.clone(), user, pass: f.inputs[pi].value.clone() });
            }
            if let Some(c) = self.url.clone() {
                self.back.push(c);
            }
            self.fwd.clear();
            self.load(u, Some(q.join("&")));
            return;
        }
        let p = u.path.split('?').next().unwrap_or("/").to_string();
        u.path = format!("{}?{}", p, q.join("&"));
        self.go(u, true);
    }

    /// Lay the document out for a content width.
    fn layout(&mut self, w: i32) {
        let col_w = w.min(900);
        let left = (w - col_w) / 2 + 20;
        let mut lines = Vec::new();
        let mut y = 12;
        let link_c = rgb(0x8a, 0xb4, 0xff);
        if !self.doc.title.is_empty() && self.url.is_some() {
            let size = Size::S24;
            for chunk in wrap(&self.doc.title, ((col_w - 40) / size.width()).max(10) as usize) {
                lines.push(Line { y, h: 32, x: left, size, bg: None, runs: alloc::vec![(chunk, TEXT, true, None, false)], field: None, button: None, image: None });
                y += 32;
            }
            y += 10;
        }
        for (bi, b) in self.doc.blocks.iter().enumerate() {
            let (size, lh, gap_before, gap_after) = match b.kind {
                BlockKind::Heading(1) => (Size::S24, 32, 16, 6),
                BlockKind::Heading(2) => (Size::S20, 28, 14, 4),
                BlockKind::Heading(_) => (Size::S16, 22, 10, 2),
                BlockKind::Item { .. } => (Size::S16, 21, 1, 1),
                _ => (Size::S16, 21, 6, 6),
            };
            y += gap_before;
            let indent = b.indent.min(6) as i32 * 24 + if matches!(b.kind, BlockKind::Quote) { 20 } else { 0 };
            let x0 = left + indent;
            let cols = (((col_w - 40 - indent) / size.width()).max(10)) as usize;
            match &b.kind {
                BlockKind::Rule => {
                    lines.push(Line { y: y + 6, h: 1, x: left, size, bg: Some(BORDER), runs: Vec::new(), field: None, button: None, image: None });
                    y += 14;
                    continue;
                }
                BlockKind::Image { alt, src, link, w: aw, h: ah } => {
                    let avail = (col_w - 40 - indent).max(40);
                    let key = self.base().and_then(|b| b.join(src)).map(|u| u.to_string()).unwrap_or_default();
                    match self.imgs.get(&key) {
                        Some(Img::Ready(img, _)) => {
                            let w = (img.w as i32).min(avail);
                            let h = ((img.h as i64 * w as i64 / img.w.max(1) as i64) as i32).clamp(1, 1200);
                            lines.push(Line { y, h, x: x0, size, bg: None, runs: Vec::new(), field: None, button: None, image: Some((key, w, *link)) });
                            y += h + 10;
                        }
                        Some(Img::Failed) | None if alt.is_empty() => {}
                        Some(Img::Failed) | None => {
                            lines.push(Line { y, h: lh, x: x0, size, bg: None, runs: alloc::vec![(format!("▣ {}", alt), FAINT, false, *link, false)], field: None, button: None, image: None });
                            y += lh + gap_after;
                        }
                        Some(_) => {
                            // loading: reserve the declared size, or one line
                            let (w, h) = if *aw > 0 && *ah > 0 {
                                let w = (*aw as i32).min(avail);
                                (w, (*ah as i64 * w as i64 / *aw as i64) as i32)
                            } else {
                                (avail.min(240), lh)
                            };
                            lines.push(Line { y, h: h.max(lh), x: x0, size, bg: Some(PANEL), runs: alloc::vec![(if alt.is_empty() { String::from("loading image") } else { alt.clone() }, FAINT, false, *link, false)], field: None, button: None, image: None });
                            let _ = w;
                            y += h.max(lh) + 10;
                        }
                    }
                    continue;
                }
                BlockKind::Field { form, input } => {
                    let inp = &self.doc.forms[*form].inputs[*input];
                    let t = if inp.value.is_empty() { inp.label.clone() } else { shown(inp) };
                    lines.push(Line { y, h: 28, x: x0, size, bg: None, runs: alloc::vec![(t, if inp.value.is_empty() { FAINT } else { TEXT }, false, None, false)], field: Some((*form, *input)), button: None, image: None });
                    y += 34;
                    continue;
                }
                BlockKind::Button { form, label } => {
                    lines.push(Line { y, h: 28, x: x0, size, bg: None, runs: alloc::vec![(label.clone(), TEXT, true, None, false)], field: None, button: Some(*form), image: None });
                    y += 36;
                    continue;
                }
                _ => {}
            }
            // flow the spans into lines
            let mut cur: Vec<(String, Color, bool, Option<u32>, bool)> = Vec::new();
            let mut used = 0usize;
            let mut first = true;
            let marker = if let BlockKind::Item { marker, .. } = &b.kind { Some(marker.clone()) } else { None };
            let mut emit = |cur: &mut Vec<(String, Color, bool, Option<u32>, bool)>, y: &mut i32, first: &mut bool| {
                let mut runs = core::mem::take(cur);
                if *first {
                    if let Some(m) = &marker {
                        if !m.is_empty() {
                            runs.insert(0, (format!("{} ", m), DIM, false, None, false));
                        }
                    }
                }
                let bg = match b.kind {
                    BlockKind::Pre => Some(mix(BG, PANEL, 200)),
                    _ => None,
                };
                let x = if matches!(b.kind, BlockKind::Item { .. }) && !*first { x0 + 2 * size.width() } else { x0 };
                lines.push(Line { y: *y, h: lh, x, size, bg, runs, field: None, button: None, image: None });
                *y += lh;
                *first = false;
                let _ = bi;
            };
            for sp in &b.spans {
                let color = if sp.link.is_some() {
                    link_c
                } else if sp.code {
                    rgb(0xe0, 0xc0, 0x90)
                } else if matches!(b.kind, BlockKind::Quote) || sp.italic {
                    mix(TEXT, DIM, 120)
                } else {
                    TEXT
                };
                let pre = matches!(b.kind, BlockKind::Pre);
                let mut text = sp.text.as_str();
                if pre {
                    for (k, part) in text.split('\n').enumerate() {
                        if k > 0 {
                            emit(&mut cur, &mut y, &mut first);
                            used = 0;
                        }
                        let p: String = part.chars().take(cols).collect();
                        used += p.chars().count();
                        cur.push((p, color, sp.bold, sp.link, sp.link.is_some()));
                    }
                    continue;
                }
                while !text.is_empty() {
                    let room = cols.saturating_sub(used);
                    let n = text.chars().count();
                    if n <= room {
                        used += n;
                        cur.push((String::from(text), color, sp.bold, sp.link, sp.link.is_some()));
                        break;
                    }
                    // break at the last space that fits
                    let cut_byte = text.char_indices().nth(room).map(|(i, _)| i).unwrap_or(text.len());
                    let brk = text[..cut_byte].rfind(' ');
                    match brk {
                        Some(p) if p > 0 => {
                            cur.push((String::from(&text[..p]), color, sp.bold, sp.link, sp.link.is_some()));
                            text = &text[p + 1..];
                        }
                        _ if used > 0 => {}
                        _ => {
                            cur.push((String::from(&text[..cut_byte]), color, sp.bold, sp.link, sp.link.is_some()));
                            text = &text[cut_byte..];
                        }
                    }
                    emit(&mut cur, &mut y, &mut first);
                    used = 0;
                }
            }
            if !cur.is_empty() || first {
                emit(&mut cur, &mut y, &mut first);
            }
            y += gap_after;
        }
        self.height = y + 40;
        self.lines = lines;
        self.laid_w = w;
    }

    fn scroll_by(&mut self, d: i32) {
        self.scroll = (self.scroll + d).clamp(0, (self.height - self.view_h).max(0));
    }
}

fn wrap(s: &str, cols: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for w in s.split_whitespace() {
        if !cur.is_empty() && cur.chars().count() + 1 + w.chars().count() > cols {
            out.push(core::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(w);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

impl Surface for Browser {
    fn title(&self) -> String {
        if self.loading.is_some() {
            return String::from("Loading... · Browser");
        }
        let t: String = self.doc.title.chars().take(60).collect();
        if t.is_empty() {
            String::from("Browser")
        } else {
            format!("{} · Browser", t)
        }
    }

    fn render(&mut self, cv: &mut Canvas) {
        self.poll();
        let (w, h) = (cv.w, cv.h);
        cv.reset_clip();
        cv.clear(BG);
        self.view_w = w;
        if self.laid_w != w {
            self.layout(w);
        }
        self.view_h = h - BAR - STATUS;
        self.scroll = self.scroll.clamp(0, (self.height - self.view_h).max(0));
        // page
        self.hits.clear();
        cv.set_clip(0, BAR, w, self.view_h);
        for (li, l) in self.lines.iter().enumerate() {
            let y = BAR + l.y - self.scroll;
            if y + l.h < BAR || y > BAR + self.view_h {
                continue;
            }
            if let Some(bg) = l.bg {
                if l.runs.is_empty() {
                    cv.fill(l.x, y, (w - 2 * l.x).max(10), l.h, bg);
                } else {
                    cv.fill(l.x - 6, y, (w - 2 * l.x + 12).max(10), l.h, bg);
                }
            }
            if let Some((f, i)) = l.field {
                let on = self.field == Some((f, i));
                cv.round_rect(l.x, y, 420.min(w - l.x - 20), l.h, 8, if on { mix(PANEL_HI, ACCENT, 70) } else { PANEL_HI });
                let inp = &self.doc.forms[f].inputs[i];
                let (t, c) = if inp.value.is_empty() && !on { (inp.label.clone(), FAINT) } else { (shown(inp), TEXT) };
                let ex = cv.text(l.x + 10, y + 6, &t, c, Size::S16, false);
                if on {
                    cv.fill(ex, y + 6, 2, 16, ACCENT);
                }
                self.hits.push((l.x, y, 420, l.h, 0x8000_0000 | (f as u32) << 16 | i as u32));
                continue;
            }
            if let Some((key, iw, link)) = &l.image {
                if let Some(Img::Ready(rgba, cache)) = self.imgs.get_mut(key) {
                    if cache.as_ref().map(|c| c.0 != *iw).unwrap_or(true) {
                        *cache = Some((*iw, Arc::new(crate::web::image::to_canvas(rgba, *iw as usize, 1200, BG))));
                    }
                    if let Some((_, c)) = cache {
                        cv.blit(c, l.x, y);
                    }
                }
                if let Some(lk) = link {
                    self.hits.push((l.x, y, *iw, l.h, *lk));
                }
                continue;
            }
            if let Some(f) = l.button {
                let tw = Canvas::text_width(&l.runs[0].0, Size::S16) + 28;
                cv.round_rect(l.x, y, tw, l.h, 8, mix(PANEL_HI, ACCENT, 100));
                cv.text(l.x + 14, y + 6, &l.runs[0].0, TEXT, Size::S16, true);
                self.hits.push((l.x, y, tw, l.h, 0x4000_0000 | f as u32));
                continue;
            }
            let mut x = l.x;
            let ty = y + (l.h - l.size.height()) / 2;
            for (t, c, bold, link, ul) in &l.runs {
                let nx = cv.text(x, ty, t, *c, l.size, *bold);
                if *ul {
                    cv.fill(x, ty + l.size.height() - 1, nx - x, 1, mix(BG, *c, 140));
                }
                if let Some(lk) = link {
                    self.hits.push((x, y, nx - x, l.h, *lk));
                }
                x = nx;
            }
            let _ = li;
        }
        cv.reset_clip();
        // scrollbar
        if self.height > self.view_h {
            let th = (self.view_h * self.view_h / self.height).max(24);
            let ty = BAR + (self.view_h - th) * self.scroll / (self.height - self.view_h).max(1);
            cv.round_rect(w - 8, ty, 5, th, 2, BORDER);
        }
        // toolbar
        cv.fill(0, 0, w, BAR, PANEL);
        cv.fill(0, BAR - 1, w, 1, BORDER);
        let btn = |cv: &mut Canvas, x: i32, label: &str, on: bool| {
            cv.round_rect(x, 8, 30, 28, 8, if on { PANEL_HI } else { PANEL });
            cv.text(x + 11, 13, label, if on { TEXT } else { FAINT }, Size::S16, true);
        };
        btn(cv, 8, "<", !self.back.is_empty() || self.url.is_some());
        btn(cv, 42, ">", !self.fwd.is_empty());
        btn(cv, 76, if self.loading.is_some() { "x" } else { "R" }, true);
        let ax = 112;
        cv.round_rect(ax, 7, w - ax - 10, 30, 15, if self.editing { mix(PANEL_HI, ACCENT, 60) } else { PANEL_HI });
        let secure = self.url.as_ref().map(|u| u.https).unwrap_or(true);
        let lock_c = if self.url.is_none() { DIM } else if secure { GOOD } else { WARN };
        cv.circle(ax + 16, 22, 4, lock_c);
        let addr: String = self.address.iter().collect();
        let maxc = ((w - ax - 50) / Size::S16.width()) as usize;
        let shown: String = if addr.chars().count() > maxc { addr.chars().skip(addr.chars().count() - maxc).collect() } else { addr };
        let ex = cv.text(ax + 28, 13, &shown, if self.editing { TEXT } else { DIM }, Size::S16, false);
        if self.editing {
            cv.fill(ex, 13, 2, 16, ACCENT);
        }
        if self.loading.is_some() {
            let t = ((crate::time::uptime_ms() / 4) % (w as u64)) as i32;
            cv.fill(t.min(w - 60), BAR - 3, 60, 2, ACCENT);
        }
        // status
        let sy = h - STATUS;
        cv.fill(0, sy, w, STATUS, PANEL);
        if let Some(p) = &self.prompt {
            cv.fill(0, sy, w, STATUS, mix(PANEL, ACCENT, 50));
            let ex = cv.text(10, sy + 4, &p.label, TEXT, Size::S16, true);
            let dots: String = p.text.iter().map(|_| '•').collect();
            let ex = cv.text(ex + 12, sy + 4, &dots, TEXT, Size::S16, false);
            cv.fill(ex, sy + 4, 2, 16, ACCENT);
        } else {
            let star = self.url.as_ref().map(|u| store::is_bookmarked(&u.to_string())).unwrap_or(false);
            let ex = cv.text(10, sy + 4, &self.status, DIM, Size::S16, false);
            if star {
                cv.text(ex + 12, sy + 4, "★ bookmarked", ACCENT, Size::S16, false);
            }
        }
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        if self.prompt.is_some() {
            self.prompt_key(ev);
            return None;
        }
        if ev.ctrl {
            match ev.key {
                Key::Char('d') | Key::Char('D') => {
                    if let Some(u) = self.url.clone() {
                        let added = store::toggle_bookmark(&u.to_string(), &self.doc.title);
                        self.status = String::from(if added { "bookmarked (on the start page and about:bookmarks)" } else { "bookmark removed" });
                    }
                }
                Key::Char('h') | Key::Char('H') => self.navigate("about:history"),
                Key::Char('s') | Key::Char('S') => {
                    if self.offer.is_some() {
                        self.with_vault(After::Save);
                    } else {
                        self.status = String::from("no new password to save: log in on a page first");
                    }
                }
                Key::Char('p') | Key::Char('P') => {
                    if self.has_password_field() {
                        self.with_vault(After::Fill);
                    } else {
                        self.status = String::from("this page has no password field");
                    }
                }
                Key::Char('l') | Key::Char('L') => {
                    self.editing = true;
                    self.field = None;
                    self.address.clear();
                }
                Key::Char('k') | Key::Char('K') => {
                    let text: String = self.doc.text().chars().take(40_000).collect();
                    let url = self.url.as_ref().map(|u| u.to_string()).unwrap_or_default();
                    return Some(Outcome::Ai(format!("Summarise this web page for me and point out anything notable. Page: {}\n---\n{}\n---", url, text)));
                }
                Key::Char('r') | Key::Char('R') => {
                    if let Some(u) = self.url.clone() {
                        self.go(u, false);
                    }
                }
                _ => {}
            }
            return None;
        }
        if ev.alt {
            match ev.key {
                Key::Left => self.back(),
                Key::Right => self.forward(),
                _ => {}
            }
            return None;
        }
        if let Some((f, i)) = self.field {
            match ev.key {
                Key::Char(c) => self.doc.forms[f].inputs[i].value.push(c),
                Key::Backspace => {
                    self.doc.forms[f].inputs[i].value.pop();
                }
                Key::Enter => {
                    self.field = None;
                    self.submit(f);
                }
                Key::Tab => {
                    let next = self.doc.forms[f].inputs.iter().enumerate().skip(i + 1).find(|(_, x)| !x.hidden).map(|(j, _)| j);
                    self.field = next.map(|j| (f, j)).or(Some((f, i)));
                }
                Key::Esc => self.field = None,
                _ => {}
            }
            return None;
        }
        if self.editing {
            match ev.key {
                Key::Char(c) => self.address.push(c),
                Key::Backspace => {
                    self.address.pop();
                }
                Key::Enter => {
                    let a: String = self.address.iter().collect();
                    self.navigate(&a);
                }
                Key::Esc => {
                    self.editing = false;
                    self.address = self.url.as_ref().map(|u| u.to_string()).unwrap_or_else(|| HOME.into()).chars().collect();
                }
                _ => {}
            }
            return None;
        }
        let page = (self.view_h - 40).max(40);
        match ev.key {
            Key::Tab => {
                // first visible field of the page (a login form first)
                let pick = |secret_form: bool| self.doc.forms.iter().enumerate().filter(|(_, f)| !secret_form || f.inputs.iter().any(|i| i.secret)).find_map(|(fi, f)| f.inputs.iter().position(|i| !i.hidden).map(|ii| (fi, ii)));
                self.field = pick(true).or_else(|| pick(false));
            }
            Key::Down => self.scroll_by(40),
            Key::Up => self.scroll_by(-40),
            Key::PageDown | Key::Char(' ') => self.scroll_by(page),
            Key::PageUp => self.scroll_by(-page),
            Key::Home => self.scroll = 0,
            Key::End => self.scroll = self.height,
            Key::Backspace => self.back(),
            Key::F(5) => {
                if let Some(u) = self.url.clone() {
                    self.go(u, false);
                }
            }
            _ => {}
        }
        None
    }

    fn click(&mut self, x: i32, y: i32, b: u8) -> Option<Outcome> {
        if y < BAR {
            match x {
                8..=38 => self.back(),
                42..=72 => self.forward(),
                76..=106 => {
                    if self.loading.take().is_some() {
                        self.status = String::from("stopped");
                    } else if let Some(u) = self.url.clone() {
                        self.go(u, false);
                    }
                }
                _ => {
                    self.editing = true;
                    self.field = None;
                }
            }
            return None;
        }
        self.editing = false;
        self.field = None;
        if b != 1 {
            return None;
        }
        let hit = self.hits.iter().find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh).map(|h| h.4);
        match hit {
            Some(v) if v & 0x8000_0000 != 0 => self.field = Some((((v >> 16) & 0x7fff) as usize, (v & 0xffff) as usize)),
            Some(v) if v & 0x4000_0000 != 0 => self.submit((v & 0xffff) as usize),
            Some(link) => self.follow(link),
            None => {}
        }
        None
    }

    fn wheel(&mut self, lines: i32) {
        self.scroll_by(-lines * 22);
    }

    fn context_menu(&mut self, x: i32, y: i32) -> Vec<(String, u32)> {
        let mut v: Vec<(String, u32)> = Vec::new();
        if let Some(link) = self.hits.iter().find(|(hx, hy, hw, hh, l)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh && l & 0xc000_0000 == 0).map(|h| h.4) {
            v.push(("Open link".into(), 100 + link));
            v.push(("Copy link address".into(), 200_000 + link));
            v.push((String::new(), 0));
        }
        v.push(("Back".into(), 1));
        v.push(("Forward".into(), 2));
        v.push(("Reload".into(), 3));
        v.push((String::new(), 0));
        v.push(("Copy page address".into(), 4));
        v.push(("Copy page text".into(), 5));
        v.push(("Ask Claude about this page".into(), 6));
        v
    }

    fn menu_action(&mut self, id: u32) -> Option<Outcome> {
        match id {
            1 => self.back(),
            2 => self.forward(),
            3 => {
                if let Some(u) = self.url.clone() {
                    self.go(u, false);
                }
            }
            4 => crate::ui::clip::set_text(self.address.iter().collect()),
            5 => crate::ui::clip::set_text(self.doc.text()),
            6 => {
                return self.key(KeyEvent { key: Key::Char('k'), ctrl: true, alt: false, shift: false });
            }
            id if id >= 200_000 => {
                if let Some(h) = self.doc.links.get((id - 200_000) as usize) {
                    let full = self.base().and_then(|b| b.join(h)).map(|u| u.to_string()).unwrap_or_else(|| h.clone());
                    crate::ui::clip::set_text(full);
                }
            }
            id if id >= 100 => self.follow(id - 100),
            _ => {}
        }
        None
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// A field's text as shown: dots for passwords.
fn shown(i: &html::Input) -> String {
    if i.secret {
        i.value.chars().map(|_| '•').collect()
    } else {
        i.value.clone()
    }
}

fn ago(t: u64) -> String {
    let d = crate::time::wall_now().saturating_sub(t);
    match d {
        0..=59 => String::from("just now"),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86399 => format!("{} h ago", d / 3600),
        _ => format!("{} days ago", d / 86400),
    }
}

impl Browser {
    /// Queue the page's images (first IMG_PAGE_LIMIT, each once).
    fn start_images(&mut self) {
        self.gen += 1;
        self.imgs.clear();
        self.img_order.clear();
        let Some(base) = self.base() else { return };
        for b in &self.doc.blocks {
            if let BlockKind::Image { src, .. } = &b.kind {
                if let Some(u) = base.join(src) {
                    let k = u.to_string();
                    if !self.imgs.contains_key(&k) && self.img_order.len() < IMG_PAGE_LIMIT {
                        self.imgs.insert(k.clone(), Img::Queued);
                        self.img_order.push(k);
                    }
                }
            }
        }
        self.pump_images();
    }

    fn pump_images(&mut self) {
        let mut busy = self.imgs.values().filter(|i| matches!(i, Img::Loading)).count();
        for k in self.img_order.iter() {
            if busy >= IMG_PARALLEL {
                break;
            }
            let Some(slot) = self.imgs.get_mut(k) else { continue };
            if !matches!(slot, Img::Queued) {
                continue;
            }
            *slot = Img::Loading;
            busy += 1;
            let (done, gen, key) = (self.img_done.clone(), self.gen, k.clone());
            crate::sys::task::spawn("image", async move {
                let r = match Url::parse(&key) {
                    Some(u) => match web::fetch_image(&u).await {
                        Ok(p) if p.status >= 400 => Err(format!("HTTP {}", p.status)),
                        Ok(p) if p.body.len() > 12 << 20 => Err(String::from("larger than 12 MB")),
                        Ok(p) => crate::web::image::decode(&p.body).map(|img| crate::web::image::shrink(img, IMG_MAX)),
                        Err(e) => Err(e),
                    },
                    None => Err(String::from("bad address")),
                };
                done.lock().push((gen, key, r));
                crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
            });
        }
    }

    fn poll_images(&mut self) {
        let done: Vec<_> = core::mem::take(&mut *self.img_done.lock());
        if done.is_empty() {
            return;
        }
        for (gen, key, r) in done {
            if gen != self.gen {
                continue;
            }
            let ok = r.is_ok();
            match r {
                Ok(img) => {
                    self.imgs.insert(key, Img::Ready(img, None));
                }
                Err(e) => {
                    crate::info!("browser: image {}: {}", key, e);
                    self.imgs.insert(key, Img::Failed);
                }
            }
            let _ = ok;
        }
        // keep the text the reader is looking at in place while images
        // above it change height: remember the first visible block
        let anchor = self.lines.iter().find(|l| l.y + l.h > self.scroll).map(|l| l.y);
        let before = self.scroll;
        self.laid_w = 0;
        if self.view_w > 0 {
            let old: Vec<i32> = self.lines.iter().map(|l| l.y).collect();
            self.layout(self.view_w);
            if let (Some(a), true) = (anchor, before > 0) {
                if let Some(i) = old.iter().position(|&y| y == a) {
                    if let Some(l) = self.lines.get(i) {
                        self.scroll = before + (l.y - a);
                    }
                }
            }
        }
        let ready = self.imgs.values().filter(|i| matches!(i, Img::Ready(..))).count();
        let pending = self.imgs.values().filter(|i| matches!(i, Img::Queued | Img::Loading)).count();
        if pending > 0 {
            self.status = format!("loading images: {} of {}", ready, ready + pending);
        } else if self.status.starts_with("loading images") {
            let failed = self.imgs.values().filter(|i| matches!(i, Img::Failed)).count();
            crate::info!("browser: images done: {} shown, {} failed", ready, failed);
            self.status = format!("{} images", ready);
        }
        self.pump_images();
    }

    fn has_password_field(&self) -> bool {
        self.doc.forms.iter().any(|f| f.inputs.iter().any(|i| i.secret))
    }

    /// Put a saved login into the page's password form.
    fn fill(&mut self, l: &Login) {
        for f in self.doc.forms.iter_mut() {
            let Some(pi) = f.inputs.iter().position(|i| i.secret) else { continue };
            f.inputs[pi].value = l.pass.clone();
            if let Some(ui) = f.inputs[..pi].iter().rposition(|i| !i.hidden && !i.secret) {
                f.inputs[ui].value = l.user.clone();
            }
            self.laid_w = 0;
            self.status = format!("filled the saved password{} · Enter on a field logs in", if l.user.is_empty() { String::new() } else { format!(" for {}", l.user) });
            return;
        }
    }

    /// Run `after` now if the vault is open, otherwise ask for the main password first.
    fn with_vault(&mut self, after: After) {
        if store::unlocked() {
            self.vault_action(after);
        } else if store::vault_exists() {
            self.prompt = Some(Prompt { label: String::from("Main password (Esc cancels):"), text: Vec::new(), after, first: None });
        } else {
            self.prompt = Some(Prompt { label: String::from("New main password for saved passwords (6+ characters):"), text: Vec::new(), after, first: Some(None) });
        }
    }

    fn prompt_key(&mut self, ev: KeyEvent) {
        let Some(p) = self.prompt.as_mut() else { return };
        match ev.key {
            Key::Char(c) if !ev.ctrl => p.text.push(c),
            Key::Backspace => {
                p.text.pop();
            }
            Key::Esc => {
                self.prompt = None;
                self.status = String::from("cancelled");
            }
            Key::Enter => {
                let mut p = self.prompt.take().unwrap();
                let text: String = p.text.iter().collect();
                for c in p.text.iter_mut() {
                    *c = '\0';
                }
                match p.first.take() {
                    Some(None) => {
                        if text.chars().count() < 6 {
                            self.status = String::from("the main password needs at least 6 characters");
                            return;
                        }
                        self.prompt = Some(Prompt { label: String::from("Type the new main password again:"), text: Vec::new(), after: p.after, first: Some(Some(text)) });
                        return;
                    }
                    Some(Some(first)) if first != text => {
                        self.status = String::from("the two main passwords were different; nothing saved");
                        return;
                    }
                    _ => {}
                }
                match store::unlock(&text) {
                    Ok(()) => self.vault_action(p.after),
                    Err(e) => self.status = e,
                }
            }
            _ => {}
        }
    }

    fn vault_action(&mut self, after: After) {
        match after {
            After::Save => {
                if let Some(l) = self.offer.take() {
                    let who = if l.user.is_empty() { l.host.clone() } else { format!("{} on {}", l.user, l.host) };
                    self.status = match store::save_login(l) {
                        Ok(true) => format!("password saved for {} (encrypted)", who),
                        Ok(false) => format!("password updated for {}", who),
                        Err(e) => e,
                    };
                }
            }
            After::Fill => {
                let host = self.url.as_ref().map(|u| u.host.clone()).unwrap_or_default();
                match store::logins_for(&host) {
                    Some(v) if !v.is_empty() => {
                        // Ctrl+P again cycles through several accounts
                        let cur = self.doc.forms.iter().flat_map(|f| f.inputs.iter()).find(|i| i.secret).map(|i| i.value.clone()).unwrap_or_default();
                        let k = v.iter().position(|l| l.pass == cur).map(|k| (k + 1) % v.len()).unwrap_or(0);
                        let l = v[k].clone();
                        self.fill(&l);
                    }
                    _ => self.status = format!("no saved password for {}", host),
                }
            }
            After::Show => self.about("about:passwords"),
        }
    }

    /// The browser's own pages.
    fn about(&mut self, addr: &str) {
        let (page, q) = addr.split_once('?').unwrap_or((addr, ""));
        let arg = |k: &str| q.split('&').find_map(|kv| kv.strip_prefix(k).and_then(|r| r.strip_prefix('=').or(if r.is_empty() { Some("") } else { None }))).map(web::decode);
        let body = match page {
            "about:history" => {
                if arg("clear").is_some() {
                    store::clear_history();
                }
                let query = arg("q").unwrap_or_default();
                let items: String = store::history(&query, 300)
                    .iter()
                    .map(|(t, u, ti)| format!("<li><a href=\"{}\">{}</a> <small>· {} · {}</small></li>", esc(u), esc(if ti.is_empty() { u } else { ti }), esc(&Url::parse(u).map(|x| x.host).unwrap_or_default()), ago(*t)))
                    .collect();
                format!(
                    "<h1>History</h1><form action=\"about:history\"><input name=\"q\" value=\"{}\" placeholder=\"search history\"><input type=\"submit\" value=\"Search\"></form><ul>{}</ul><p><a href=\"about:history?clear\">Clear all history</a> · stored in {} · turn off with 'set browser_history=off' in the terminal</p>",
                    esc(&query),
                    if items.is_empty() { String::from("<li>nothing yet</li>") } else { items },
                    store::HISTORY
                )
            }
            "about:bookmarks" => {
                if let Some(i) = arg("del").and_then(|v| v.parse().ok()) {
                    store::remove_bookmark(i);
                }
                let items: String = store::bookmarks().iter().enumerate().map(|(i, (u, t))| format!("<li><a href=\"{}\">{}</a> <small>· <a href=\"about:bookmarks?del={}\">remove</a></small></li>", esc(u), esc(t), i)).collect();
                format!("<h1>Bookmarks</h1><ul>{}</ul><p>Ctrl+D on a page adds or removes it.</p>", if items.is_empty() { String::from("<li>none yet</li>") } else { items })
            }
            "about:passwords" => {
                if arg("lock").is_some() {
                    store::lock();
                }
                if arg("unlock").is_some() && !store::unlocked() {
                    self.with_vault(After::Show);
                }
                if let Some(i) = arg("del").and_then(|v| v.parse().ok()) {
                    let _ = store::delete_login(i);
                }
                match store::logins() {
                    Some(v) => {
                        let items: String = v.iter().enumerate().map(|(i, l)| format!("<li><b>{}</b> · {} <small>· <a href=\"about:passwords?del={}\">delete</a></small></li>", esc(&l.host), esc(if l.user.is_empty() { "(no user name)" } else { &l.user }), i)).collect();
                        format!("<h1>Saved passwords</h1><p>Unlocked until reboot. <a href=\"about:passwords?lock\">Lock now</a></p><ul>{}</ul><p>Encrypted with AES-256-GCM under your main password in {}. The main password itself is not stored anywhere: if it is forgotten, the saved passwords cannot be recovered.</p>", if items.is_empty() { String::from("<li>none yet: log in on a site, then Ctrl+S</li>") } else { items }, store::VAULT)
                    }
                    None if store::vault_exists() => String::from("<h1>Saved passwords</h1><p>The vault is locked. <a href=\"about:passwords?unlock\">Unlock it</a> with your main password.</p>"),
                    None => String::from("<h1>Saved passwords</h1><p>No passwords saved yet. After you log in on a site, press Ctrl+S: the browser asks for a main password once and keeps the passwords encrypted with it.</p>"),
                }
            }
            "about:cookies" => {
                if let Some(d) = arg("clear") {
                    crate::net::cookies::clear(if d.is_empty() { None } else { Some(&d) });
                }
                let items: String = crate::net::cookies::summary().iter().map(|(d, n)| format!("<li>{} · {} cookie{} <small>· <a href=\"about:cookies?clear={}\">delete</a></small></li>", esc(d), n, if *n == 1 { "" } else { "s" }, web::encode(d))).collect();
                format!("<h1>Cookies</h1><p>Sites keep you logged in with cookies. Cookies with an expiry date are kept in {}; the rest are forgotten at reboot.</p><ul>{}</ul><p><a href=\"about:cookies?clear\">Delete all cookies</a></p>", crate::net::cookies::PATH, if items.is_empty() { String::from("<li>none</li>") } else { items })
            }
            _ => format!("<h1>Unknown page</h1><p>{}</p><p><a href=\"about:home\">Start page</a></p>", esc(addr)),
        };
        self.doc = html::parse(&body);
        self.url = None;
        self.internal = page.into();
        if self.prompt.is_none() {
            self.status = String::new();
        }
        self.address = page.chars().collect();
        self.editing = false;
        self.laid_w = 0;
        self.scroll = 0;
        self.field = None;
    }

    fn back(&mut self) {
        if let Some(u) = self.back.pop() {
            if let Some(c) = self.url.clone() {
                self.fwd.push(c);
            }
            self.go(u, false);
        } else if self.url.is_some() {
            if let Some(c) = self.url.take() {
                self.fwd.push(c);
            }
            self.home();
        }
    }

    fn forward(&mut self) {
        if let Some(u) = self.fwd.pop() {
            if let Some(c) = self.url.clone() {
                self.back.push(c);
            }
            self.go(u, false);
        }
    }
}
