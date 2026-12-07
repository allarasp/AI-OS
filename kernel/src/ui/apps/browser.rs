//! Browser: pages with their own CSS layout and JavaScript (QuickJS, a
//! DOM in `js::dom`/`js::page`), or a fast, script-free reader view (F9). Pages are fetched over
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
use alloc::boxed::Box;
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
    /// decoded (shrunk) image, a scaled copy for drawing, natural size
    Ready(crate::web::image::Rgba, Option<(i32, i32, Arc<crate::web::image::Rgba>)>, (u32, u32)),
    Failed,
}

type ImgDone = Arc<IrqLock<Vec<(u64, String, Result<(crate::web::image::Rgba, (u32, u32)), String>)>>>;
type CssDone = Arc<IrqLock<Vec<(u64, usize, Option<String>)>>>;
/// stylesheets a script added: (generation, address, css)
type CssLate = Arc<IrqLock<Vec<(u64, String, Option<String>)>>>;

/// The styled view of the current page: DOM, its stylesheets (document
/// order; None while a <link> is downloading), computed styles and layout.
struct Styled {
    dom: crate::web::dom::Dom,
    sheets: Vec<Option<String>>,
    waiting: usize,
    since: u64,
    styles: Option<crate::web::layout::Styles>,
    page: Option<crate::web::layout::Page>,
    values: alloc::collections::BTreeMap<usize, String>,
    focus: Option<usize>,
    laid_w: i32,
    relayout: bool,
    autofilled: bool,
    ms_style: u64,
    ms_layout: u64,
    /// no <!DOCTYPE>: quirks mode
    quirks: bool,
    /// the cascade (kept to restyle after scripts change the DOM)
    sheet: Option<crate::web::css::Sheet>,
    /// the page's JavaScript (None: no scripts, or scripts off)
    js: Option<crate::js::page::PageScripts>,
    /// stylesheet address for each entry of `sheets` (None: <style>)
    sheet_urls: Vec<Option<String>>,
    /// downloaded stylesheets by address (None: loading or failed)
    link_css: alloc::collections::BTreeMap<String, Option<String>>,
    base: Url,
    /// hash of the CSS the cascade was last built from
    sheet_hash: u64,
    /// the scripts, DOM, values and styles while they run on the service core
    flight: Option<Flight>,
    /// clicks and keys that arrived while the page was away, in order
    deferred: Vec<Deferred>,
    /// the cascade must be rebuilt once the page is back
    sheet_dirty: bool,
    /// layouts done (scripts see a new one through View::gen)
    layout_gen: u64,
    /// the layout the scripts last saw
    js_layout_gen: u64,
}

/// What a page's scripts own while they run on the service core.
struct Engine {
    js: Option<crate::js::page::PageScripts>,
    dom: crate::web::dom::Dom,
    values: alloc::collections::BTreeMap<usize, String>,
    sheet: Option<crate::web::css::Sheet>,
    styles: Option<crate::web::layout::Styles>,
    link_css: alloc::collections::BTreeMap<String, Option<String>>,
    base: Url,
    quirks: bool,
    sheet_hash: u64,
}

/// An engine on its way to or from the service core. Only one core touches
/// it at a time (its Rc handles never leave it), so sending it is sound.
struct Parcel(Box<Engine>);
unsafe impl Send for Parcel {}
impl Parcel {
    fn open(self) -> Box<Engine> {
        self.0
    }
}

/// The result of a run: the engine back, what the page asked for, whether
/// the default action may happen, script and style ms, and stylesheets
/// the document links that are not downloaded yet.
struct Landed {
    parcel: Parcel,
    fx: crate::js::page::Effects,
    ok: bool,
    ms: u64,
    style_ms: u64,
    missing: Vec<(String, Url)>,
}

enum Op {
    Pump,
    Click(usize, i32, i32),
    Input(usize, String),
    Submit(usize),
    Change(usize),
    /// rebuild the cascade from the document's stylesheets
    Restyle,
    /// the first cascade, from these stylesheet texts
    Initial(Vec<String>),
}

/// What to do once a run lands (when the page did not cancel it).
enum Then {
    Nothing,
    Click(i32, i32),
    Submit(usize),
}

struct Flight {
    task: crate::sys::bg::Task<Landed>,
    then: Then,
}

enum Deferred {
    Click(i32, i32),
    Key(KeyEvent),
}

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
    styled: Option<Styled>,
    css_done: CssDone,
    css_late: CssLate,
    /// reader view (F9) instead of the page's own styling
    reader: bool,
    /// the next page loads without scripts (they crashed the service core)
    no_js_once: bool,
    /// visible links of the styled view in screen coordinates
    shits: Vec<(i32, i32, i32, i32, String)>,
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
            styled: None,
            css_done: Arc::new(IrqLock::new(Vec::new())),
            css_late: Arc::new(IrqLock::new(Vec::new())),
            no_js_once: false,
            reader: crate::sys::config::get("browser_view").map(|v| v == "reader").unwrap_or(false),
            shits: Vec::new(),
        };
        b.home();
        // once per boot: they take ~200 ms of the UI core
        static TESTED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
        if TESTED.swap(true, core::sync::atomic::Ordering::Relaxed) {
            return b;
        }
        for (name, r) in [("cookies", crate::net::cookies::selftest()), ("password vault", store::selftest()), ("image", crate::web::image::selftest()), ("dom", crate::web::dom::selftest()), ("css", crate::web::css::selftest()), ("style", crate::web::style::selftest()), ("font", crate::gfx::font::selftest()), ("layout", crate::web::layout::selftest()), ("javascript", crate::js::selftest()), ("js modules", crate::js::modules::selftest()), ("svg", crate::web::svg::selftest())] {
            match r {
                Ok(()) => crate::info!("browser: {} self-test ok", name),
                Err(e) => crate::warn!("browser: {} self-test FAILED: {}", name, e),
            }
        }
        b
    }

    fn home(&mut self) {
        let page = "<h1>AI-OS Browser</h1><p>A web browser built into AI-OS. Type an address or search words above.</p>\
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
            <p>Pages run their JavaScript (QuickJS). F9 switches to the script-free reader view; 'set browser_js=off' in the terminal turns scripts off. <a href=\"about:jstest\">JavaScript self-test</a></p>";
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
        self.styled = None;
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
        self.poll_css();
        self.land();
        if self.styled_ready() {
            self.pump_js();
        }
        let Some((slot, url, t0)) = &self.loading else { return };
        let Some(r) = slot.lock().take() else { return };
        let (url, ms) = (url.clone(), crate::time::uptime_ms() - *t0);
        self.loading = None;
        match r {
            Ok(p) => {
                let ct = p.content_type.to_ascii_lowercase();
                let text = String::from_utf8_lossy(&p.body).into_owned();
                self.styled = None;
                self.doc = if ct.contains("html") || ct.is_empty() || ct.contains("xml") {
                    self.start_styled(&text, &p.url);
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
                if self.styled.is_some() {
                    self.status = format!("{} · F9: reader view", self.status);
                }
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
                        Some(Img::Ready(img, _, _)) => {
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
        self.view_h = h - BAR - STATUS;
        let styled = !self.reader && self.styled_ready();
        if !styled && self.laid_w != w {
            self.layout(w);
        }
        if styled {
            self.render_styled(cv, w);
        }
        self.scroll = self.scroll.clamp(0, (self.height - self.view_h).max(0));
        // page
        self.hits.clear();
        cv.set_clip(0, BAR, w, self.view_h);
        let lines: &[Line] = if styled { &[] } else { &self.lines };
        for (li, l) in lines.iter().enumerate() {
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
                if let Some(Img::Ready(rgba, cache, _)) = self.imgs.get_mut(key) {
                    if cache.as_ref().map(|c| c.0 != *iw).unwrap_or(true) {
                        let mut w = rgba.w.min(*iw as usize).max(1);
                        let mut h = (rgba.h * w / rgba.w.max(1)).max(1);
                        if h > 1200 {
                            h = 1200;
                            w = (rgba.w * h / rgba.h.max(1)).max(1);
                        }
                        *cache = Some((*iw, 0, Arc::new(crate::web::image::scale_rgba(rgba, w, h))));
                    }
                    if let Some((_, _, c)) = cache {
                        blit_alpha(cv, c, l.x, y, 255);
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
        if ev.key == Key::F(9) {
            self.reader = !self.reader;
            crate::sys::config::apply("browser_view", if self.reader { "reader" } else { "styled" });
            self.laid_w = 0;
            self.status = String::from(if self.reader { "reader view (F9: the page's own look)" } else { "the page's own look (F9: reader view)" });
            return None;
        }
        if !self.editing && self.styled_key(&ev) {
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
        if !self.reader && self.styled_ready() {
            self.styled_click(x, y);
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

/// The cascade from the document's current <style> and <link> elements.
/// None when their text is unchanged since `hash`. Links not downloaded yet
/// are marked loading in `link_css` and listed in `missing`.
fn cascade(dom: &crate::web::dom::Dom, link_css: &mut alloc::collections::BTreeMap<String, Option<String>>, base: &Url, quirks: bool, media: crate::web::css::Media, hash: &mut u64, missing: &mut Vec<(String, Url)>) -> Option<crate::web::css::Sheet> {
    let mut texts: Vec<String> = Vec::new();
    for n in dom.elements() {
        let Some(e) = dom.elem(n) else { continue };
        if e.attr("media").map(|m| !crate::web::css::media_matches(m, media)).unwrap_or(false) {
            continue;
        }
        if e.tag == "style" {
            texts.push(dom.text_content(n));
        } else if e.tag == "link" && e.attr("rel").map(|r| r.to_ascii_lowercase().split_whitespace().any(|w| w == "stylesheet")).unwrap_or(false) && e.attr("disabled").is_none() {
            let Some(u) = e.attr("href").and_then(|h| base.join(h)) else { continue };
            let key = u.to_string();
            match link_css.get(&key) {
                Some(Some(css)) => texts.push(css.clone()),
                Some(None) => {}
                None => {
                    link_css.insert(key.clone(), None);
                    missing.push((key, u));
                }
            }
        }
    }
    // FNV-1a over the texts: nothing new, nothing to do
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for t in texts.iter() {
        for &b in t.as_bytes().iter().chain(b"\x00".iter()) {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    if h == *hash {
        return None;
    }
    *hash = h;
    let mut sheet = crate::web::css::Sheet::default();
    sheet.add(crate::web::style::UA_CSS, media);
    if quirks {
        sheet.add(crate::web::style::QUIRKS_CSS, media);
    }
    for t in texts.iter() {
        sheet.add(t, media);
    }
    Some(sheet)
}

fn is_in(d: &crate::web::dom::Dom, mut n: usize, anc: usize) -> bool {
    while let Some(p) = d.parent(n) {
        if p == anc {
            return true;
        }
        n = p;
    }
    false
}

/// Fill with alpha blending (rounded corners when opaque).
/// Draw straight-alpha pixels over the canvas.
fn blit_alpha(cv: &mut Canvas, img: &crate::web::image::Rgba, x: i32, y: i32, opacity: u8) {
    for j in 0..img.h {
        for i in 0..img.w {
            let p = &img.px[(j * img.w + i) * 4..(j * img.w + i) * 4 + 4];
            let a = p[3] as u32 * opacity as u32 / 255;
            if a == 0 {
                continue;
            }
            let c = (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
            cv.blend_px(x + i as i32, y + j as i32, c, a);
        }
    }
}

fn fill_rgba(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, c: u32, radius: i32) {
    if w <= 0 || h <= 0 {
        return;
    }
    let a = c >> 24;
    if a == 0 {
        return;
    }
    if a == 0xff {
        if radius > 0 {
            cv.round_rect(x, y, w, h, radius.min(w / 2).min(h / 2), c & 0xff_ffff);
        } else {
            cv.fill(x, y, w, h, c & 0xff_ffff);
        }
        return;
    }
    for yy in y..y + h {
        for xx in x..x + w {
            cv.blend_px(xx, yy, c & 0xff_ffff, a);
        }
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

const CSS_WAIT_MS: u64 = 6000;

impl Browser {
    // ------------------------------------------------------ styled view

    /// Parse the page into a DOM and fetch its stylesheets.
    fn start_styled(&mut self, text: &str, url: &Url) {
        use crate::web::dom::Kind;
        let t0 = crate::time::uptime_ms();
        let quirks = !text.trim_start().get(..9).map(|h| h.eq_ignore_ascii_case("<!doctype")).unwrap_or(false);
        let dom = crate::web::dom::parse(text);
        let base = dom.find_tag("base").and_then(|b| dom.elem(b).and_then(|e| e.attr("href")).and_then(|h| url.join(h))).unwrap_or_else(|| url.clone());
        let media = crate::web::css::Media { width: self.view_w.max(800) as f32, height: self.view_h.max(600) as f32 };
        let mut sheets = Vec::new();
        let mut sheet_urls: Vec<Option<String>> = Vec::new();
        let mut waiting = 0;
        for n in dom.elements() {
            let Some(e) = dom.elem(n) else { continue };
            let media_ok = e.attr("media").map(|m| crate::web::css::media_matches(m, media)).unwrap_or(true);
            if e.tag == "style" && media_ok {
                let css: String = dom.nodes[n].children.iter().filter_map(|&c| if let Kind::Text(t) = &dom.nodes[c].kind { Some(t.as_str()) } else { None }).collect();
                sheets.push(Some(css));
                sheet_urls.push(None);
            } else if e.tag == "link" && media_ok && e.attr("rel").map(|r| r.to_ascii_lowercase().split_whitespace().any(|w| w == "stylesheet")).unwrap_or(false) && !e.attr("rel").unwrap_or("").contains("alternate") {
                let Some(u) = e.attr("href").and_then(|h| base.join(h)) else { continue };
                let idx = sheets.len();
                sheets.push(None);
                sheet_urls.push(Some(u.to_string()));
                waiting += 1;
                let (done, gen) = (self.css_done.clone(), self.gen + 1);
                crate::sys::task::spawn("css", async move {
                    let r = web::fetch_with_accept(&u, "text/css,*/*;q=0.1").await.ok().filter(|p| p.status < 400).map(|p| String::from_utf8_lossy(&p.body).into_owned());
                    // one level of @import
                    let r = match r {
                        Some(css) if css.contains("@import") => {
                            let mut sh = crate::web::css::Sheet::default();
                            sh.add(&css, crate::web::css::Media { width: 1280.0, height: 800.0 });
                            let mut pre = String::new();
                            for imp in sh.imports.iter().take(8) {
                                if let Some(iu) = u.join(imp) {
                                    if let Ok(p) = web::fetch_with_accept(&iu, "text/css,*/*;q=0.1").await {
                                        pre.push_str(&String::from_utf8_lossy(&p.body));
                                        pre.push('\n');
                                    }
                                }
                            }
                            Some(pre + &css)
                        }
                        r => r,
                    };
                    done.lock().push((gen, idx, r));
                    crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
                });
            }
        }
        crate::info!("browser: dom {} nodes, {} stylesheets ({} to fetch), {} ms", dom.nodes.len(), sheets.len(), waiting, crate::time::uptime_ms() - t0);
        let js = if crate::sys::config::get("browser_js").map(|v| v == "off").unwrap_or(false) || core::mem::take(&mut self.no_js_once) {
            None
        } else {
            crate::js::page::PageScripts::start(&dom, url, &base, (self.view_w.max(320) as f32, self.view_h.max(200) as f32))
        };
        self.styled = Some(Styled { dom, sheets, waiting, since: crate::time::uptime_ms(), styles: None, page: None, values: alloc::collections::BTreeMap::new(), focus: None, laid_w: 0, relayout: true, autofilled: false, ms_style: 0, ms_layout: 0, quirks, sheet: None, js, sheet_urls, link_css: alloc::collections::BTreeMap::new(), base, sheet_hash: 0, flight: None, deferred: Vec::new(), sheet_dirty: false, layout_gen: 0, js_layout_gen: 0 });
    }

    fn poll_css(&mut self) {
        let done: Vec<_> = core::mem::take(&mut *self.css_done.lock());
        let gen = self.gen;
        let Some(st) = self.styled.as_mut() else { return };
        for (g, idx, css) in done {
            if g != gen {
                continue;
            }
            if let Some(slot) = st.sheets.get_mut(idx) {
                if slot.is_none() {
                    *slot = Some(css.unwrap_or_default());
                    st.waiting = st.waiting.saturating_sub(1);
                }
            }
        }
        if st.styles.is_none() && st.flight.is_none() && (st.waiting == 0 || crate::time::uptime_ms() - st.since > CSS_WAIT_MS) {
            for (i, u) in st.sheet_urls.iter().enumerate() {
                if let Some(u) = u {
                    st.link_css.insert(u.clone(), st.sheets.get(i).cloned().flatten());
                }
            }
            let texts: Vec<String> = st.sheets.iter().flatten().cloned().collect();
            self.launch(Op::Initial(texts), Then::Nothing);
        }
        // stylesheets scripts added
        let late: Vec<_> = core::mem::take(&mut *self.css_late.lock());
        let mut any = false;
        if let Some(st) = self.styled.as_mut() {
            for (g, u, css) in late {
                if g == gen {
                    st.link_css.insert(u, css);
                    any = true;
                }
            }
        }
        if any {
            self.rebuild_sheet();
        }
    }

    /// Build the cascade again from the document's current <style> and
    /// <link> elements (scripts added or changed some), then restyle.
    fn rebuild_sheet(&mut self) {
        let Some(st) = self.styled.as_mut() else { return };
        if st.flight.is_some() {
            st.sheet_dirty = true;
            return;
        }
        if st.sheet.is_none() {
            return;
        }
        self.launch(Op::Restyle, Then::Nothing);
    }

    /// What scripts see of the layout: element boxes, viewport, scroll.
    fn js_view(&self) -> crate::js::page::View {
        let mut boxes = alloc::collections::BTreeMap::new();
        if let Some(p) = self.styled.as_ref().and_then(|s| s.page.as_ref()) {
            for &(n, x, y, w, h) in p.frag.boxes.iter() {
                // the first box of a node is its first (inline) fragment
                boxes.entry(n).or_insert((x, y, w, h));
            }
        }
        let gen = self.styled.as_ref().map(|s| s.layout_gen).unwrap_or(0);
        crate::js::page::View { gen, boxes, size: (self.view_w.max(320) as f32, self.view_h.max(200) as f32), scroll: self.scroll }
    }

    /// Hand the page to its scripts on the service core when they have work.
    fn pump_js(&mut self) {
        // a pending layout goes first, or busy scripts would starve it
        let work = self.styled.as_ref().map(|s| s.flight.is_none() && !s.relayout && s.js.as_ref().map(|j| j.has_work() || s.layout_gen != s.js_layout_gen).unwrap_or(false)).unwrap_or(false);
        if let Some(st) = self.styled.as_mut() {
            if work {
                st.js_layout_gen = st.layout_gen;
            }
        }
        if work {
            self.launch(Op::Pump, Then::Nothing);
        }
    }

    /// Send the page (scripts, DOM, values, styles) to the service core to
    /// run `op` and restyle what it changed. False: nothing to run it on
    /// (a script event without scripts), or the page is away already.
    fn launch(&mut self, op: Op, then: Then) -> bool {
        let view = self.js_view();
        let media = crate::web::css::Media { width: self.view_w.max(320) as f32, height: self.view_h.max(200) as f32 };
        let Some(st) = self.styled.as_mut() else { return false };
        let needs_js = !matches!(op, Op::Restyle | Op::Initial(_));
        if st.flight.is_some() || (needs_js && st.js.is_none()) {
            return false;
        }
        let eng = Box::new(Engine {
            js: st.js.take(),
            dom: core::mem::take(&mut st.dom),
            values: core::mem::take(&mut st.values),
            sheet: st.sheet.take(),
            styles: st.styles.take(),
            link_css: core::mem::take(&mut st.link_css),
            base: st.base.clone(),
            quirks: st.quirks,
            sheet_hash: st.sheet_hash,
        });
        let parcel = Parcel(eng);
        let task = crate::sys::bg::run(move || {
            let mut e = parcel.open();
            let t0 = crate::time::uptime_ms();
            let mut missing = Vec::new();
            let en = &mut *e;
            let (ok, mut fx) = match (op, en.js.as_mut()) {
                (Op::Restyle, _) => (true, crate::js::page::Effects { sheets_changed: true, ..Default::default() }),
                (Op::Initial(texts), _) => {
                    let mut sheet = crate::web::css::Sheet::default();
                    sheet.add(crate::web::style::UA_CSS, media);
                    if en.quirks {
                        sheet.add(crate::web::style::QUIRKS_CSS, media);
                    }
                    for t in texts.iter() {
                        sheet.add(t, media);
                    }
                    en.styles = Some(crate::web::layout::compute_styles(&sheet, &en.dom, media));
                    crate::info!("browser: styles: {} rules, {} ms", sheet.rules.len(), crate::time::uptime_ms() - t0);
                    en.sheet = Some(sheet);
                    (true, crate::js::page::Effects { relayout: true, ..Default::default() })
                }
                (_, None) => (true, Default::default()),
                (op, Some(js)) => {
                    let (dom, values) = (&mut en.dom, &mut en.values);
                    match op {
                        Op::Pump => (true, js.pump(dom, values, &view)),
                        Op::Click(n, x, y) => js.click(dom, values, &view, n, x, y),
                        Op::Input(n, k) => (true, js.input(dom, values, &view, n, &k)),
                        Op::Submit(n) => js.submit(dom, values, &view, n),
                        Op::Change(n) => (true, js.change(dom, values, &view, n)),
                        Op::Restyle | Op::Initial(_) => (true, Default::default()),
                    }
                }
            };
            let t1 = crate::time::uptime_ms();
            if fx.sheets_changed {
                if en.sheet.is_some() {
                    if let Some(sheet) = cascade(&en.dom, &mut en.link_css, &en.base, en.quirks, media, &mut en.sheet_hash, &mut missing) {
                        let t2 = crate::time::uptime_ms();
                        en.styles = Some(crate::web::layout::compute_styles(&sheet, &en.dom, media));
                        en.sheet = Some(sheet);
                        crate::info!("browser: stylesheets changed: parsed in {} ms, restyled in {} ms", t2 - t1, crate::time::uptime_ms() - t2);
                    }
                }
                fx.sheets_changed = false;
                fx.relayout = true;
                fx.restyle.clear();
            } else if !fx.restyle.is_empty() {
                if let (Some(sheet), Some(styles)) = (en.sheet.as_ref(), en.styles.as_mut()) {
                    if !crate::web::layout::restyle(sheet, &en.dom, media, styles, &fx.restyle) {
                        en.styles = Some(crate::web::layout::compute_styles(sheet, &en.dom, media));
                    }
                }
                fx.relayout = true;
                fx.restyle.clear();
            }
            Landed { parcel: Parcel(e), fx, ok, ms: t1 - t0, style_ms: crate::time::uptime_ms() - t1, missing }
        });
        st.flight = Some(Flight { task, then });
        true
    }

    /// Take the page back from the service core when its run is over: do
    /// what the scripts asked, then the default action, then queued input.
    fn land(&mut self) {
        let Some(st) = self.styled.as_mut() else { return };
        let Some(f) = st.flight.as_ref() else { return };
        let Some(Landed { parcel, fx, ok, ms, style_ms: ms2, missing }) = f.task.take() else {
            if crate::sys::bg::faulted() {
                // the page went down with the core: load it again, no scripts
                let msg = crate::sys::bg::fault_message().unwrap_or_default();
                crate::warn!("browser: page scripts crashed the service core: {}", msg);
                self.styled = None;
                self.no_js_once = true;
                self.status = String::from("this page's scripts crashed: reloaded without scripts");
                if let Some(u) = self.url.clone() {
                    self.load(u, None);
                }
            }
            return;
        };
        let then = st.flight.take().unwrap().then;
        let e = *parcel.open();
        st.js = e.js;
        st.dom = e.dom;
        st.values = e.values;
        st.sheet = e.sheet;
        st.styles = e.styles;
        st.link_css = e.link_css;
        st.sheet_hash = e.sheet_hash;
        let gen = self.gen;
        for (key, u) in missing {
            let late = self.css_late.clone();
            crate::sys::task::spawn("css", async move {
                let r = web::fetch_with_accept(&u, "text/css,*/*;q=0.1").await.ok().filter(|p| p.status < 400).map(|p| String::from_utf8_lossy(&p.body).into_owned());
                late.lock().push((gen, key, r));
                crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
            });
        }
        if ms + ms2 > 60 || crate::sys::config::get("js_debug").map(|v| v == "on").unwrap_or(false) {
            crate::info!("browser: scripts {} ms, restyle {} ms (service core){}", ms, ms2, if fx.relayout { ", relayout" } else { "" });
        }
        // history.pushState: show the page's new address (no load)
        if let Some(u) = st.js.as_ref().map(|j| j.url()) {
            if self.url.as_ref().map(|c| c.to_string() != u.to_string()).unwrap_or(false) {
                if !self.editing {
                    self.address = u.to_string().chars().collect();
                }
                self.url = Some(u);
            }
        }
        self.js_effects(fx);
        if let Some(st) = self.styled.as_mut() {
            if core::mem::take(&mut st.sheet_dirty) {
                self.rebuild_sheet();
            }
        }
        match then {
            Then::Click(x, y) if ok => {
                self.click_default(x, y);
            }
            Then::Submit(n) if ok => self.submit_dom(n, None),
            _ => {}
        }
        let queued = self.styled.as_mut().map(|s| core::mem::take(&mut s.deferred)).unwrap_or_default();
        for ev in queued {
            match ev {
                Deferred::Click(x, y) => {
                    self.styled_click(x, y);
                }
                Deferred::Key(k) => {
                    self.styled_key(&k);
                }
            }
        }
    }

    fn away(&self) -> bool {
        self.styled.as_ref().map(|s| s.flight.is_some()).unwrap_or(false)
    }

    fn defer(&mut self, ev: Deferred) {
        if let Some(st) = self.styled.as_mut() {
            if st.deferred.len() < 64 {
                st.deferred.push(ev);
            }
        }
    }

    /// Do what scripts asked: restyle after DOM changes, navigate, scroll.
    fn js_effects(&mut self, fx: crate::js::page::Effects) {
        if fx.sheets_changed {
            self.rebuild_sheet();
        } else if !fx.restyle.is_empty() {
            let media = crate::web::css::Media { width: self.view_w.max(320) as f32, height: self.view_h.max(200) as f32 };
            if let Some(st) = self.styled.as_mut() {
                if let (Some(sheet), Some(styles)) = (st.sheet.as_ref(), st.styles.as_mut()) {
                    if !crate::web::layout::restyle(sheet, &st.dom, media, styles, &fx.restyle) {
                        st.styles = Some(crate::web::layout::compute_styles(sheet, &st.dom, media));
                    }
                }
            }
        }
        if fx.relayout || fx.sheets_changed || !fx.restyle.is_empty() {
            if let Some(st) = self.styled.as_mut() {
                st.relayout = true;
            }
        }
        if let Some(y) = fx.scroll_to {
            self.scroll = y;
        }
        if let Some((to, _replace)) = fx.navigate {
            if let Some(rest) = to.strip_prefix("\u{0}submit:") {
                let mut it = rest.split(':').map(|v| v.parse::<i64>().unwrap_or(-1));
                let (f, b) = (it.next().unwrap_or(-1), it.next().unwrap_or(-1));
                if f >= 0 {
                    self.submit_dom(f as usize, if b >= 0 { Some(b as usize) } else { None });
                }
            } else if to == "\u{0}back" {
                self.back();
            } else if to == "\u{0}forward" {
                self.forward();
            } else if !to.starts_with("javascript:") {
                // a same-document link (#...) does not load
                let same = self.url.as_ref().map(|u| {
                    let a = u.to_string();
                    let strip = |s: &str| s.split('#').next().unwrap_or("").to_string();
                    strip(&a) == strip(&to) && to.contains('#')
                });
                if same != Some(true) {
                    self.follow_href(&to);
                }
            }
        }
    }

    /// The element under client point (x, y) in the styled view.
    fn node_at(&self, x: i32, y: i32) -> Option<usize> {
        let p = self.styled.as_ref()?.page.as_ref()?;
        let py = y - BAR + self.scroll;
        if let Some(f) = p.frag.fields.iter().rev().find(|f| x >= f.x && x < f.x + f.w && py >= f.y && py < f.y + f.h) {
            return Some(f.node);
        }
        p.frag.boxes.iter().filter(|b| x >= b.1 && x < b.1 + b.3 && py >= b.2 && py < b.2 + b.4).min_by_key(|b| b.3 as i64 * b.4 as i64).map(|b| b.0)
    }

    fn styled_ready(&self) -> bool {
        self.styled.as_ref().map(|s| s.styles.is_some() || (s.flight.is_some() && s.page.is_some())).unwrap_or(false)
    }

    /// Lay out (if needed) and draw the styled page into the content area.
    fn render_styled(&mut self, cv: &mut Canvas, w: i32) {
        use crate::web::layout::Item;
        let base = self.base();
        // while the scripts have the DOM, the last layout stays on screen
        let need = self.styled.as_ref().map(|s| s.flight.is_none() && (s.relayout || s.laid_w != w)).unwrap_or(false);
        if need {
            let t0 = crate::time::uptime_ms();
            let imgs = &self.imgs;
            let size = |src: &str| -> Option<(u32, u32)> {
                let u = base.as_ref()?.join(src)?.to_string();
                match imgs.get(&u) {
                    Some(Img::Ready(_, _, nat)) => Some(*nat),
                    _ => None,
                }
            };
            let st = self.styled.as_mut().unwrap();
            let page = crate::web::layout::layout(&st.dom, st.styles.as_ref().unwrap(), (w - 10) as f32, self.view_h as f32, &size, &st.values, st.focus);
            st.ms_layout = crate::time::uptime_ms() - t0;
            st.layout_gen += 1;
            if st.page.is_none() {
                crate::info!("browser: layout {} items, {} links, height {} px, {} ms", page.frag.items.len(), page.frag.links.len(), page.height, st.ms_layout);
            }
            st.page = Some(page);
            st.laid_w = w;
            st.relayout = false;
            // images the layout refers to
            let srcs: Vec<String> = st.page.as_ref().unwrap().frag.items.iter().filter_map(|i| match i { Item::Image { src, .. } | Item::Mask { src, .. } => Some(src.clone()), _ => None }).collect();
            let need_fill = !st.autofilled;
            st.autofilled = true;
            self.queue_images(srcs);
            if need_fill {
                self.autofill_dom();
            }
        }
        let Some(st) = self.styled.as_ref() else { return };
        let Some(page) = st.page.as_ref() else { return };
        self.height = page.height;
        self.scroll = self.scroll.clamp(0, (self.height - self.view_h).max(0));
        let top = BAR - self.scroll;
        let (vy0, vy1) = (BAR, BAR + self.view_h);
        cv.set_clip(0, BAR, w, self.view_h);
        cv.fill(0, BAR, w, self.view_h, page.bg & 0xff_ffff);
        let mut clips: Vec<(i32, i32, i32, i32)> = alloc::vec![(0, vy0, w, vy1)];
        let set = |cv: &mut Canvas, c: (i32, i32, i32, i32)| cv.set_clip(c.0, c.1, (c.2 - c.0).max(0), (c.3 - c.1).max(0));
        self.shits.clear();
        for l in page.frag.links.iter() {
            let y = l.1 + top;
            if y + l.3 >= vy0 && y <= vy1 {
                self.shits.push((l.0, y, l.2, l.3, l.4.clone()));
            }
        }
        for it in page.frag.items.iter() {
            match it {
                Item::ClipPush { x, y, w: cw, h } => {
                    let cur = *clips.last().unwrap();
                    let c = (cur.0.max(*x), cur.1.max(y + top), cur.2.min(x + cw), cur.3.min(y + top + h));
                    clips.push(c);
                    set(cv, c);
                    continue;
                }
                Item::ClipPop => {
                    if clips.len() > 1 {
                        clips.pop();
                    }
                    set(cv, *clips.last().unwrap());
                    continue;
                }
                _ => {}
            }
            let clip = *clips.last().unwrap();
            if clip.2 <= clip.0 || clip.3 <= clip.1 {
                continue;
            }
            match it {
                Item::Rect { x, y, w: rw, h, color, radius } => {
                    let y = y + top;
                    if y > vy1 || y + h < vy0 || color >> 24 == 0 {
                        continue;
                    }
                    fill_rgba(cv, *x, y, *rw, *h, *color, *radius);
                }
                Item::Border { x, y, w: bw_, h, bw, colors, radius } => {
                    let y = y + top;
                    if y > vy1 || y + h < vy0 {
                        continue;
                    }
                    if *radius > 0 && bw.iter().all(|&b| b == bw[0]) && colors.iter().all(|&c| c == colors[0]) && colors[0] >> 24 == 0xff && bw[0] > 0 {
                        // ring: outer rounded rect minus inner (approximate with edges)
                    }
                    fill_rgba(cv, *x, y, *bw_, bw[0], colors[0], 0);
                    fill_rgba(cv, x + bw_ - bw[1], y, bw[1], *h, colors[1], 0);
                    fill_rgba(cv, *x, y + h - bw[2], *bw_, bw[2], colors[2], 0);
                    fill_rgba(cv, *x, y, bw[3], *h, colors[3], 0);
                }
                Item::Text { x, y, text, color, face, px, underline, strike } => {
                    let y = y + top;
                    if y > vy1 || y + (*px as i32) * 2 < vy0 || color >> 24 == 0 {
                        continue;
                    }
                    let c = color & 0xff_ffff;
                    let end = crate::gfx::font::draw(cv, *x, y, text, c, *face, *px);
                    if *underline || *strike {
                        let (a, _, _) = crate::gfx::font::metrics(*face, *px);
                        let ly = if *underline { y + a + 2 } else { y + a * 2 / 3 };
                        cv.fill(*x, ly, end - x, 1.max(*px as i32 / 14), c);
                    }
                }
                Item::Image { x, y, w: iw, h, src } => {
                    let y = y + top;
                    if y > vy1 || y + h < vy0 || *iw <= 0 || *h <= 0 {
                        continue;
                    }
                    let key = base.as_ref().and_then(|b| b.join(src)).map(|u| u.to_string()).unwrap_or_default();
                    if let Some(Img::Ready(rgba, cache, _)) = self.imgs.get_mut(&key) {
                        if cache.as_ref().map(|c| c.0 != *iw || c.1 != *h).unwrap_or(true) {
                            *cache = Some((*iw, *h, Arc::new(crate::web::image::scale_rgba(rgba, *iw as usize, *h as usize))));
                        }
                        if let Some((_, _, c)) = cache {
                            blit_alpha(cv, c, *x, y, 255);
                        }
                    }
                }
                Item::Mask { x, y, w: iw, h, src, color } => {
                    let y = y + top;
                    if y > vy1 || y + h < vy0 || *iw <= 0 || *h <= 0 {
                        continue;
                    }
                    let key = base.as_ref().and_then(|b| b.join(src)).map(|u| u.to_string()).unwrap_or_default();
                    if let Some(Img::Ready(rgba, cache, _)) = self.imgs.get_mut(&key) {
                        if cache.as_ref().map(|c| c.0 != *iw || c.1 != *h).unwrap_or(true) {
                            *cache = Some((*iw, *h, Arc::new(crate::web::image::scale_rgba(rgba, *iw as usize, *h as usize))));
                        }
                        if let Some((_, _, c)) = cache {
                            let (ca, rgb) = (color >> 24, color & 0xff_ffff);
                            for j in 0..c.h {
                                for i in 0..c.w {
                                    let a = c.px[(j * c.w + i) * 4 + 3] as u32 * ca / 255;
                                    if a > 0 {
                                        cv.blend_px(x + i as i32, y + j as i32, rgb, a);
                                    }
                                }
                            }
                        }
                    }
                }
                Item::Raster { x, y, w: _, h, img, opacity } => {
                    let y = y + top;
                    if y > vy1 || y + h < vy0 {
                        continue;
                    }
                    blit_alpha(cv, img, *x, y, *opacity);
                }
                _ => {}
            }
        }
        cv.reset_clip();
    }

    fn queue_images(&mut self, srcs: Vec<String>) {
        let Some(base) = self.base() else { return };
        for src in srcs {
            if self.img_order.len() >= IMG_PAGE_LIMIT * 2 {
                break;
            }
            if let Some(u) = base.join(&src) {
                let k = u.to_string();
                if !self.imgs.contains_key(&k) {
                    self.imgs.insert(k.clone(), Img::Queued);
                    self.img_order.push(k);
                }
            }
        }
        self.pump_images();
    }

    /// Click in the styled view (client coordinates). True when handled.
    fn styled_click(&mut self, x: i32, y: i32) -> bool {
        if self.away() {
            self.defer(Deferred::Click(x, y));
            return true;
        }
        // the page's scripts see the click first; the default action
        // follows when they land without cancelling it
        if self.styled.as_ref().map(|s| s.js.is_some()).unwrap_or(false) {
            if let Some(n) = self.node_at(x, y) {
                if self.launch(Op::Click(n, x, y - BAR), Then::Click(x, y)) {
                    return true;
                }
            }
        }
        self.click_default(x, y)
    }

    /// What a click does when no script cancelled it.
    fn click_default(&mut self, x: i32, y: i32) -> bool {
        let Some(st) = self.styled.as_ref() else { return false };
        let Some(page) = st.page.as_ref() else { return false };
        let py = y - BAR + self.scroll;
        // form controls first
        if let Some(f) = page.frag.fields.iter().rev().find(|f| x >= f.x && x < f.x + f.w && py >= f.y && py < f.y + f.h) {
            let n = f.node;
            let (tag, ty) = {
                let e = st.dom.elem(n).unwrap();
                (e.tag.clone(), e.attr("type").unwrap_or("text").to_ascii_lowercase())
            };
            let st = self.styled.as_mut().unwrap();
            match (tag.as_str(), ty.as_str()) {
                ("input", "checkbox") => {
                    let on = st.values.get(&n).map(|v| v == "on").unwrap_or(st.dom.elem(n).and_then(|e| e.attr("checked")).is_some());
                    st.values.insert(n, String::from(if on { "off" } else { "on" }));
                }
                ("input", "radio") => {
                    let name = st.dom.elem(n).and_then(|e| e.attr("name")).unwrap_or("").to_string();
                    for o in st.dom.elements() {
                        if st.dom.elem(o).map(|e| e.tag == "input" && e.attr("type") == Some("radio") && e.attr("name") == Some(name.as_str())).unwrap_or(false) {
                            st.values.insert(o, String::from("off"));
                        }
                    }
                    st.values.insert(n, String::from("on"));
                }
                ("input", "submit") | ("input", "image") | ("button", _) if ty != "button" && ty != "reset" => {
                    st.focus = None;
                    self.submit_dom(n, Some(n));
                    return true;
                }
                ("select", _) => {
                    // cycle to the next option
                    let opts: Vec<usize> = st.dom.elements().into_iter().filter(|&o| st.dom.tag(o) == "option" && is_in(&st.dom, o, n)).collect();
                    let cur = st.values.get(&n).cloned();
                    let val = |o: usize| st.dom.elem(o).and_then(|e| e.attr("value").map(String::from)).unwrap_or_else(|| crate::web::dom::collapse(&st.dom.text_content(o)));
                    let pos = cur.as_ref().and_then(|c| opts.iter().position(|&o| val(o) == *c)).or_else(|| opts.iter().position(|&o| st.dom.elem(o).and_then(|e| e.attr("selected")).is_some())).unwrap_or(0);
                    if let Some(&o) = opts.get((pos + 1) % opts.len().max(1)) {
                        let v = val(o);
                        st.values.insert(n, v);
                        st.relayout = true;
                        self.launch(Op::Change(n), Then::Nothing);
                        return true;
                    }
                }
                _ => st.focus = Some(n),
            }
            st.relayout = true;
            return true;
        }
        if let Some(st) = self.styled.as_mut() {
            if st.focus.take().is_some() {
                st.relayout = true;
            }
        }
        let hit = self.shits.iter().rev().find(|l| x >= l.0 && x < l.0 + l.2 && y >= l.1 && y < l.1 + l.3).map(|l| l.4.clone());
        if let Some(href) = hit {
            self.follow_href(&href);
            return true;
        }
        false
    }

    fn follow_href(&mut self, href: &str) {
        if href.starts_with('#') || href.starts_with("javascript:") {
            return;
        }
        if href.starts_with("about:") {
            self.navigate(href);
            return;
        }
        match self.base().and_then(|b| b.join(href)).or_else(|| Url::parse(href)) {
            Some(u) => self.go(u, true),
            None => self.status = format!("cannot open {}", href),
        }
    }

    /// Typing into the focused control of the styled view. True when handled.
    fn styled_key(&mut self, ev: &KeyEvent) -> bool {
        if self.reader || !self.styled_ready() {
            return false;
        }
        if self.away() {
            // keys queue behind a queued Tab or click: they may be for the
            // field those will focus
            let focused = self.styled.as_ref().map(|s| s.focus.is_some() || !s.deferred.is_empty()).unwrap_or(false);
            if focused || ev.key == Key::Tab {
                self.defer(Deferred::Key(*ev));
                return true;
            }
            return false;
        }
        let Some(st) = self.styled.as_mut() else { return false };
        if st.focus.is_none() && ev.key == Key::Tab {
            // Tab from the page: the first text field (a login form's first)
            let fields: Vec<usize> = st.page.as_ref().map(|p| p.frag.fields.iter().map(|f| f.node).collect()).unwrap_or_default();
            let texty = |n: usize| st.dom.elem(n).map(|e| e.tag == "textarea" || (e.tag == "input" && matches!(e.attr("type").unwrap_or("text").to_ascii_lowercase().as_str(), "text" | "email" | "search" | "tel" | "url" | "password" | "number"))).unwrap_or(false);
            let has_pw = |n: usize| st.dom.elem(n).map(|e| e.attr("type").map(|t| t.eq_ignore_ascii_case("password")).unwrap_or(false)).unwrap_or(false);
            let first_pw = fields.iter().position(|&f| has_pw(f));
            let pick = match first_pw {
                Some(p) => fields[..p].iter().rev().find(|&&f| texty(f)).or(Some(&fields[p])).copied(),
                None => fields.iter().find(|&&f| texty(f)).copied(),
            };
            if let Some(f) = pick {
                st.focus = Some(f);
                st.relayout = true;
                return true;
            }
            return false;
        }
        let Some(n) = st.focus else { return false };
        let default = st.dom.elem(n).and_then(|e| e.attr("value")).unwrap_or("").to_string();
        match ev.key {
            Key::Char(c) if !ev.ctrl => {
                st.values.entry(n).or_insert(default).push(c);
                st.relayout = true;
                let mut b = [0u8; 4];
                self.launch(Op::Input(n, String::from(&*c.encode_utf8(&mut b))), Then::Nothing);
                return true;
            }
            Key::Backspace => {
                st.values.entry(n).or_insert(default).pop();
                st.relayout = true;
                self.launch(Op::Input(n, String::from("Backspace")), Then::Nothing);
                return true;
            }
            Key::Enter if st.dom.tag(n) != "textarea" => {
                st.focus = None;
                st.relayout = true;
                if !self.launch(Op::Submit(n), Then::Submit(n)) {
                    self.submit_dom(n, None);
                }
                return true;
            }
            Key::Enter => st.values.entry(n).or_insert(default).push('\n'),
            Key::Tab => {
                let fields: Vec<usize> = st.page.as_ref().map(|p| p.frag.fields.iter().map(|f| f.node).collect()).unwrap_or_default();
                let i = fields.iter().position(|&f| f == n).map(|i| (i + 1) % fields.len()).unwrap_or(0);
                st.focus = fields.get(i).copied();
            }
            Key::Esc => st.focus = None,
            _ => return false,
        }
        st.relayout = true;
        true
    }

    /// Submit the form that contains `n` (optionally via a submit button).
    fn submit_dom(&mut self, n: usize, button: Option<usize>) {
        let Some(st) = self.styled.as_ref() else { return };
        if st.flight.is_some() {
            return;
        }
        let d = &st.dom;
        let mut f = n;
        loop {
            if d.tag(f) == "form" {
                break;
            }
            match d.parent(f) {
                Some(p) => f = p,
                None => {
                    self.status = String::from("this field is not part of a form");
                    return;
                }
            }
        }
        let form = d.elem(f).unwrap();
        let post = form.attr("method").map(|m| m.eq_ignore_ascii_case("post")).unwrap_or(false);
        let action = form.attr("action").unwrap_or("").to_string();
        let mut pairs: Vec<(String, String)> = Vec::new();
        let mut login: Option<Login> = None;
        let mut last_text = String::new();
        for c in d.elements().into_iter().filter(|&c| is_in(d, c, f)) {
            let e = d.elem(c).unwrap();
            let Some(name) = e.attr("name").map(String::from) else { continue };
            if e.attr("disabled").is_some() {
                continue;
            }
            let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
            let val = st.values.get(&c).cloned();
            match e.tag.as_str() {
                "input" => match ty.as_str() {
                    "submit" | "image" | "button" | "reset" => {
                        if button == Some(c) {
                            pairs.push((name, e.attr("value").unwrap_or("").to_string()));
                        }
                    }
                    "checkbox" | "radio" => {
                        let on = val.map(|v| v == "on").unwrap_or(e.attr("checked").is_some());
                        if on {
                            pairs.push((name, e.attr("value").unwrap_or("on").to_string()));
                        }
                    }
                    "file" => {}
                    _ => {
                        let v = val.unwrap_or_else(|| e.attr("value").unwrap_or("").to_string());
                        if ty == "password" && !v.is_empty() {
                            login = Some(Login { host: String::new(), user: last_text.clone(), pass: v.clone() });
                        } else if ty != "hidden" && !v.is_empty() {
                            last_text = v.clone();
                        }
                        pairs.push((name, v));
                    }
                },
                "button" => {
                    if button == Some(c) {
                        pairs.push((name, e.attr("value").unwrap_or("").to_string()));
                    }
                }
                "textarea" => pairs.push((name, val.unwrap_or_else(|| d.text_content(c)))),
                "select" => {
                    let opts: Vec<usize> = d.elements().into_iter().filter(|&o| d.tag(o) == "option" && is_in(d, o, c)).collect();
                    let ov = |o: usize| d.elem(o).and_then(|e| e.attr("value").map(String::from)).unwrap_or_else(|| crate::web::dom::collapse(&d.text_content(o)));
                    let v = val.or_else(|| opts.iter().find(|&&o| d.elem(o).and_then(|e| e.attr("selected")).is_some()).or(opts.first()).map(|&o| ov(o)));
                    if let Some(v) = v {
                        pairs.push((name, v));
                    }
                }
                _ => {}
            }
        }
        let q: Vec<String> = pairs.iter().map(|(k, v)| format!("{}={}", web::encode(k), web::encode(v))).collect();
        let base = self.base();
        let target = if action.is_empty() { base.clone() } else { base.as_ref().and_then(|b| b.join(&action)).or_else(|| Url::parse(&action)) };
        let Some(mut u) = target else { return };
        if let Some(mut l) = login {
            l.host = u.host.clone();
            self.pending_login = Some(l);
        }
        if let Some(c) = self.url.clone() {
            self.back.push(c);
        }
        self.fwd.clear();
        if post {
            self.load(u, Some(q.join("&")));
        } else {
            let p = u.path.split('?').next().unwrap_or("/").to_string();
            u.path = format!("{}?{}", p, q.join("&"));
            self.load(u, None);
        }
    }

    /// Fill a saved login into the styled page's password form.
    fn autofill_dom(&mut self) {
        let host = self.url.as_ref().map(|u| u.host.clone()).unwrap_or_default();
        let Some(st) = self.styled.as_mut() else { return };
        if st.flight.is_some() {
            return;
        }
        let inputs: Vec<usize> = st.dom.elements().into_iter().filter(|&n| st.dom.tag(n) == "input").collect();
        let Some(pi) = inputs.iter().position(|&n| st.dom.elem(n).and_then(|e| e.attr("type")).map(|t| t.eq_ignore_ascii_case("password")).unwrap_or(false)) else { return };
        match store::logins_for(&host) {
            Some(v) if !v.is_empty() => {
                let l = v[0].clone();
                st.values.insert(inputs[pi], l.pass.clone());
                if let Some(&ui) = inputs[..pi].iter().rev().find(|&&n| st.dom.elem(n).map(|e| !matches!(e.attr("type").unwrap_or("text").to_ascii_lowercase().as_str(), "hidden" | "checkbox" | "radio" | "submit" | "button")).unwrap_or(false)) {
                    st.values.insert(ui, l.user.clone());
                }
                st.relayout = true;
                self.status = format!("filled the saved password{} · Enter in a field logs in", if l.user.is_empty() { String::new() } else { format!(" for {}", l.user) });
            }
            None if store::vault_exists() => self.status = String::from("this page asks for a password: Ctrl+P fills a saved one"),
            _ => {}
        }
    }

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
                        Ok(p) => crate::web::image::decode_natural(&p.body).map(|(img, nat)| (crate::web::image::shrink(img, IMG_MAX), nat)),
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
                Ok((img, nat)) => {
                    self.imgs.insert(key, Img::Ready(img, None, nat));
                }
                Err(e) => {
                    crate::info!("browser: image {}: {}", key, e);
                    self.imgs.insert(key, Img::Failed);
                }
            }
            let _ = ok;
        }
        if let Some(st) = self.styled.as_mut() {
            st.relayout = true;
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
        if page == "about:jstest" {
            // the JavaScript self-test page, styled and scripted
            let url = Url::parse("https://aios.invalid/jstest").unwrap();
            let text = include_str!("jstest.html");
            self.styled = None;
            self.start_styled(text, &url);
            self.doc = html::parse(text);
            self.url = Some(url);
            self.start_images();
            self.internal.clear();
            self.address = page.chars().collect();
            self.editing = false;
            self.laid_w = 0;
            self.scroll = 0;
            self.field = None;
            self.status = String::from("JavaScript self-test");
            return;
        }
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
        self.styled = None;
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
