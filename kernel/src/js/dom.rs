//! The bridge between a page's scripts and the browser: the page state
//! scripts share with the browser (the DOM, form values, pending network
//! requests, timers, navigation), and the native functions the
//! JavaScript side of the DOM (prelude.js) is built on. Nodes are passed
//! to JavaScript as numbers (their index in the DOM arena).

use super::{Ctx, JSValue, Js, NULL, UNDEFINED};
use crate::net::web::Url;
use crate::web::dom::{Dom, Kind, NodeId};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

/// A request a script made (fetch / XMLHttpRequest).
pub struct NetReq {
    pub id: u32,
    pub method: String,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// What the browser and a page's scripts share.
pub struct PageState {
    pub dom: Dom,
    /// form control values typed by the user or set by scripts
    pub values: BTreeMap<NodeId, String>,
    pub url: Url,
    /// the page must be laid out again
    pub relayout: bool,
    /// subtrees whose styles must be recomputed
    pub restyle: Vec<NodeId>,
    /// a <style> or stylesheet <link> came, went or changed
    pub sheets_changed: bool,
    /// a script asked to go to another page (url, replace)
    pub navigate: Option<(String, bool)>,
    /// requests to start
    pub requests: Vec<NetReq>,
    /// the earliest timer, in uptime ms (0 = none)
    pub timer_due: u64,
    /// element boxes from the last layout (page coordinates)
    pub boxes: BTreeMap<NodeId, (i32, i32, i32, i32)>,
    pub viewport: (f32, f32),
    pub scroll_y: i32,
    /// a script set window.scrollTo
    pub scroll_to: Option<i32>,
    /// scripts that were added to the document (to load and run)
    pub new_scripts: Vec<NodeId>,
    pub console: u32,
}

pub type Shared = Rc<RefCell<PageState>>;

/// localStorage, per origin, for this boot.
static STORAGE: crate::sys::sync::IrqLock<BTreeMap<String, BTreeMap<String, String>>> = crate::sys::sync::IrqLock::new(BTreeMap::new());

impl PageState {
    pub fn new(dom: Dom, url: Url) -> PageState {
        PageState { dom, values: BTreeMap::new(), url, relayout: false, restyle: Vec::new(), sheets_changed: false, navigate: None, requests: Vec::new(), timer_due: 0, boxes: BTreeMap::new(), viewport: (1024.0, 768.0), scroll_y: 0, scroll_to: None, new_scripts: Vec::new(), console: 0 }
    }

    /// A script changed node `n` (restyle: its subtree's styles too).
    /// Changes to nodes outside the document change nothing on screen.
    pub fn touched(&mut self, n: NodeId, restyle: bool) {
        if !self.dom.contains(0, n) {
            return;
        }
        self.relayout = true;
        if restyle {
            self.restyle.push(n);
        }
        let styley = |d: &Dom, x: NodeId| d.tag(x) == "style" || (d.tag(x) == "link" && d.elem(x).and_then(|e| e.attr("rel")).map(|r| r.to_ascii_lowercase().contains("stylesheet")).unwrap_or(false));
        let mut x = Some(n);
        while let Some(y) = x {
            if styley(&self.dom, y) {
                self.sheets_changed = true;
                return;
            }
            x = self.dom.parent(y);
        }
        if self.dom.elem(n).is_some() && !self.dom.nodes[n].children.is_empty() && crate::web::css::select(&self.dom, n, "style, link", true).map(|v| !v.is_empty()).unwrap_or(false) {
            self.sheets_changed = true;
        }
    }

    pub fn origin(&self) -> String {
        alloc::format!("{}://{}{}", if self.url.https { "https" } else { "http" }, self.url.host, if self.url.port == 443 || self.url.port == 80 { String::new() } else { alloc::format!(":{}", self.url.port) })
    }
}

fn num(c: &Ctx, a: &[JSValue], i: usize) -> f64 {
    a.get(i).map(|v| c.to_f64(*v)).unwrap_or(f64::NAN)
}

fn arg_str(c: &Ctx, a: &[JSValue], i: usize) -> String {
    match a.get(i) {
        Some(v) if !v.is_undefined() && !v.is_null() => c.to_string(*v),
        _ => String::new(),
    }
}

fn ids(c: &Ctx, v: impl IntoIterator<Item = NodeId>) -> JSValue {
    let arr = c.new_array();
    for (i, n) in v.into_iter().enumerate() {
        c.set_index(arr, i as u32, JSValue::int(n as i32));
    }
    arr
}

fn strs(c: &Ctx, v: &[String]) -> JSValue {
    let arr = c.new_array();
    for (i, s) in v.iter().enumerate() {
        c.set_index(arr, i as u32, c.string(s));
    }
    arr
}

/// Valid node id argument, or an error for the script.
fn node(c: &Ctx, a: &[JSValue], i: usize, d: &Dom) -> Result<NodeId, String> {
    let v = num(c, a, i);
    if v >= 0.0 && (v as usize) < d.nodes.len() {
        Ok(v as usize)
    } else {
        Err(String::from("not a node of this document"))
    }
}

/// Register the native functions (global `__n_*`) on `js`.
pub fn install(js: &mut Js, page: &Shared) {
    macro_rules! native {
        ($name:expr, $n:expr, |$p:ident, $c:ident, $a:ident| $body:expr) => {{
            let pg = page.clone();
            js.function($name, $n, move |$c, _this, $a| {
                let $p = &pg;
                $body
            });
        }};
    }
    // ---- tree
    native!("__n_kind", 1, |p, c, a| {
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        Ok(JSValue::int(match d.nodes[n].kind {
            Kind::Element(_) => 1,
            Kind::Text(_) => 3,
            Kind::Comment(_) => 8,
            Kind::Document => 9,
        }))
    });
    native!("__n_tag", 1, |p, c, a| {
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        Ok(c.string(d.tag(n)))
    });
    native!("__n_parent", 1, |p, c, a| {
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        Ok(JSValue::int(d.parent(n).map(|x| x as i32).unwrap_or(-1)))
    });
    native!("__n_kids", 2, |p, c, a| {
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        let only_el = a.get(1).map(|v| c.truthy(*v)).unwrap_or(false);
        Ok(if only_el { ids(c, d.element_children(n)) } else { ids(c, d.nodes[n].children.iter().copied()) })
    });
    native!("__n_sib", 3, |p, c, a| {
        // sibling: dir +1 next / -1 previous; elements only when flag set
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        let dir = num(c, a, 1);
        let only_el = a.get(2).map(|v| c.truthy(*v)).unwrap_or(false);
        let Some(par) = d.parent(n) else { return Ok(JSValue::int(-1)) };
        let kids = &d.nodes[par].children;
        let Some(i) = kids.iter().position(|&k| k == n) else { return Ok(JSValue::int(-1)) };
        let mut j = i as i64;
        loop {
            j += if dir < 0.0 { -1 } else { 1 };
            if j < 0 || j >= kids.len() as i64 {
                return Ok(JSValue::int(-1));
            }
            let k = kids[j as usize];
            if !only_el || d.elem(k).is_some() {
                return Ok(JSValue::int(k as i32));
            }
        }
    });
    native!("__n_data", 1, |p, c, a| {
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        Ok(match &d.nodes[n].kind {
            Kind::Text(t) | Kind::Comment(t) => c.string(t),
            _ => NULL,
        })
    });
    native!("__n_text", 1, |p, c, a| {
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        Ok(c.string(&d.text_content(n)))
    });
    native!("__n_set_text", 2, |p, c, a| {
        let s = arg_str(c, a, 1);
        let mut pg = p.borrow_mut();
        let n = node(c, a, 0, &pg.dom)?;
        let same = match &pg.dom.nodes[n].kind {
            Kind::Text(t) | Kind::Comment(t) => *t == s,
            _ => pg.dom.nodes[n].children.len() == 1 && pg.dom.text(pg.dom.nodes[n].children[0]) == Some(s.as_str()),
        };
        if same {
            return Ok(UNDEFINED);
        }
        pg.dom.set_text(n, &s);
        let el = pg.dom.elem(n).is_some();
        pg.touched(n, el);
        Ok(UNDEFINED)
    });
    native!("__n_attr", 2, |p, c, a| {
        let k = arg_str(c, a, 1).to_ascii_lowercase();
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        Ok(match d.elem(n).and_then(|e| e.attr(&k)) {
            Some(v) => c.string(v),
            None => NULL,
        })
    });
    native!("__n_attrs", 1, |p, c, a| {
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        let flat: Vec<String> = d.elem(n).map(|e| e.attrs.iter().flat_map(|(k, v)| [k.clone(), v.clone()]).collect()).unwrap_or_default();
        Ok(strs(c, &flat))
    });
    native!("__n_set_attr", 3, |p, c, a| {
        let (k, v) = (arg_str(c, a, 1), arg_str(c, a, 2));
        let mut pg = p.borrow_mut();
        let n = node(c, a, 0, &pg.dom)?;
        if pg.dom.elem(n).and_then(|e| e.attr(&k.to_ascii_lowercase())) == Some(v.as_str()) {
            return Ok(UNDEFINED);
        }
        pg.dom.set_attr(n, &k, &v);
        pg.touched(n, true);
        Ok(UNDEFINED)
    });
    native!("__n_rm_attr", 2, |p, c, a| {
        let k = arg_str(c, a, 1);
        let mut pg = p.borrow_mut();
        let n = node(c, a, 0, &pg.dom)?;
        if pg.dom.elem(n).and_then(|e| e.attr(&k.to_ascii_lowercase())).is_none() {
            return Ok(UNDEFINED);
        }
        pg.dom.remove_attr(n, &k);
        pg.touched(n, true);
        Ok(UNDEFINED)
    });
    // ---- creating and moving nodes
    native!("__n_create", 2, |p, c, a| {
        // kind 1 element (arg = tag), 3 text, 8 comment (arg = data)
        let k = num(c, a, 0) as i32;
        let s = arg_str(c, a, 1);
        let mut pg = p.borrow_mut();
        let id = match k {
            1 => pg.dom.create_element(&s),
            8 => pg.dom.create(Kind::Comment(s)),
            _ => pg.dom.create(Kind::Text(s)),
        };
        Ok(JSValue::int(id as i32))
    });
    native!("__n_insert", 3, |p, c, a| {
        let mut pg = p.borrow_mut();
        let par = node(c, a, 0, &pg.dom)?;
        let child = node(c, a, 1, &pg.dom)?;
        let before = num(c, a, 2);
        let before = if before >= 0.0 { Some(node(c, a, 2, &pg.dom)?) } else { None };
        pg.dom.insert(par, child, before)?;
        // a script added to the document runs
        if pg.dom.contains(0, child) {
            let scripts: Vec<NodeId> = core::iter::once(child).chain(crate::web::css::select(&pg.dom, child, "script", false).unwrap_or_default()).filter(|&s| pg.dom.tag(s) == "script").collect();
            pg.new_scripts.extend(scripts);
        }
        pg.touched(child, true);
        Ok(UNDEFINED)
    });
    native!("__n_remove", 1, |p, c, a| {
        let mut pg = p.borrow_mut();
        let n = node(c, a, 0, &pg.dom)?;
        // a removed stylesheet: check before it leaves the document
        pg.touched(n, false);
        pg.dom.detach(n);
        Ok(UNDEFINED)
    });
    native!("__n_clone", 2, |p, c, a| {
        let deep = a.get(1).map(|v| c.truthy(*v)).unwrap_or(false);
        let mut pg = p.borrow_mut();
        let n = node(c, a, 0, &pg.dom)?;
        Ok(JSValue::int(pg.dom.clone_node(n, deep) as i32))
    });
    native!("__n_html", 2, |p, c, a| {
        let outer = a.get(1).map(|v| c.truthy(*v)).unwrap_or(false);
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        Ok(c.string(&d.serialize(n, outer)))
    });
    native!("__n_parse", 2, |p, c, a| {
        // parse an HTML fragment for a context element: detached nodes
        let html = arg_str(c, a, 0);
        let ctx_tag = arg_str(c, a, 1);
        let mut pg = p.borrow_mut();
        let nodes = pg.dom.parse_fragment(&html, &ctx_tag);
        Ok(ids(c, nodes))
    });
    // ---- queries
    native!("__n_query", 3, |p, c, a| {
        let sel = arg_str(c, a, 1);
        let first = a.get(2).map(|v| c.truthy(*v)).unwrap_or(false);
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        let r = crate::web::css::select(d, n, &sel, first).map_err(|e| alloc::format!("SyntaxError: {}", e))?;
        Ok(ids(c, r))
    });
    native!("__n_matches", 2, |p, c, a| {
        let sel = arg_str(c, a, 1);
        let d = &p.borrow().dom;
        let n = node(c, a, 0, d)?;
        Ok(JSValue::bool(crate::web::css::matches_selector(d, n, &sel).map_err(|e| alloc::format!("SyntaxError: {}", e))?))
    });
    native!("__n_by_id", 2, |p, c, a| {
        let id = arg_str(c, a, 1);
        let d = &p.borrow().dom;
        let root = node(c, a, 0, d)?;
        let mut st = alloc::vec![root];
        while let Some(x) = st.pop() {
            if x != root && d.elem(x).and_then(|e| e.attr("id")) == Some(id.as_str()) {
                return Ok(JSValue::int(x as i32));
            }
            for &k in d.nodes[x].children.iter().rev() {
                st.push(k);
            }
        }
        Ok(JSValue::int(-1))
    });
    native!("__n_by_tag", 2, |p, c, a| {
        // getElementsByTagName / ByClassName: kind in arg 2 ("tag" / "class")
        let name = arg_str(c, a, 1).to_ascii_lowercase();
        let d = &p.borrow().dom;
        let root = node(c, a, 0, d)?;
        let mut out = Vec::new();
        let mut st: Vec<NodeId> = d.nodes[root].children.iter().rev().copied().collect();
        while let Some(x) = st.pop() {
            if let Some(e) = d.elem(x) {
                if name == "*" || e.tag == name {
                    out.push(x);
                }
                for &k in d.nodes[x].children.iter().rev() {
                    st.push(k);
                }
            }
        }
        Ok(ids(c, out))
    });
    // ---- form values
    native!("__n_value", 1, |p, c, a| {
        let pg = p.borrow();
        let n = node(c, a, 0, &pg.dom)?;
        let v = match pg.values.get(&n) {
            Some(v) => v.clone(),
            None => match pg.dom.tag(n) {
                "textarea" => pg.dom.text_content(n),
                "select" => {
                    let opts = crate::web::css::select(&pg.dom, n, "option", false).unwrap_or_default();
                    let pick = opts.iter().find(|&&o| pg.dom.elem(o).and_then(|e| e.attr("selected")).is_some()).or(opts.first());
                    pick.map(|&o| pg.dom.elem(o).and_then(|e| e.attr("value").map(String::from)).unwrap_or_else(|| crate::web::dom::collapse(&pg.dom.text_content(o)))).unwrap_or_default()
                }
                _ => pg.dom.elem(n).and_then(|e| e.attr("value")).unwrap_or("").to_string(),
            },
        };
        Ok(c.string(&v))
    });
    native!("__n_set_value", 2, |p, c, a| {
        let v = arg_str(c, a, 1);
        let mut pg = p.borrow_mut();
        let n = node(c, a, 0, &pg.dom)?;
        if pg.values.get(&n) != Some(&v) {
            pg.values.insert(n, v);
            pg.touched(n, false);
        }
        Ok(UNDEFINED)
    });
    native!("__n_checked", 1, |p, c, a| {
        let pg = p.borrow();
        let n = node(c, a, 0, &pg.dom)?;
        let on = pg.values.get(&n).map(|v| v == "on").unwrap_or(pg.dom.elem(n).and_then(|e| e.attr("checked")).is_some());
        Ok(JSValue::bool(on))
    });
    native!("__n_set_checked", 2, |p, c, a| {
        let on = a.get(1).map(|v| c.truthy(*v)).unwrap_or(false);
        let mut pg = p.borrow_mut();
        let n = node(c, a, 0, &pg.dom)?;
        // only checkboxes and radio buttons have a checked state (the
        // values map holds text for the other controls)
        let ty = pg.dom.elem(n).and_then(|e| e.attr("type")).unwrap_or("").to_ascii_lowercase();
        if ty != "checkbox" && ty != "radio" {
            return Ok(UNDEFINED);
        }
        let v = String::from(if on { "on" } else { "off" });
        if pg.values.get(&n) != Some(&v) {
            pg.values.insert(n, v);
            pg.touched(n, false);
        }
        Ok(UNDEFINED)
    });
    // ---- geometry from the last layout
    native!("__n_rect", 1, |p, c, a| {
        let pg = p.borrow();
        let n = node(c, a, 0, &pg.dom)?;
        let (x, y, w, h) = pg.boxes.get(&n).copied().unwrap_or((0, 0, 0, 0));
        let arr = c.new_array();
        for (i, v) in [x, y - pg.scroll_y, w, h].into_iter().enumerate() {
            c.set_index(arr, i as u32, JSValue::int(v));
        }
        Ok(arr)
    });
    native!("__n_viewport", 0, |p, c, _a| {
        let pg = p.borrow();
        let arr = c.new_array();
        c.set_index(arr, 0, JSValue::num(pg.viewport.0 as f64));
        c.set_index(arr, 1, JSValue::num(pg.viewport.1 as f64));
        c.set_index(arr, 2, JSValue::int(pg.scroll_y));
        Ok(arr)
    });
    native!("__n_scroll_to", 1, |p, c, a| {
        let y = num(c, a, 0);
        if y.is_finite() {
            p.borrow_mut().scroll_to = Some(y.max(0.0) as i32);
        }
        Ok(UNDEFINED)
    });
    native!("__n_media", 1, |p, c, a| {
        let q = arg_str(c, a, 0);
        let (w, h) = p.borrow().viewport;
        Ok(JSValue::bool(crate::web::css::media_matches(&q, crate::web::css::Media { width: w, height: h })))
    });
    // ---- window services
    native!("__n_log", 2, |p, c, a| {
        let level = arg_str(c, a, 0);
        let msg = arg_str(c, a, 1);
        let mut pg = p.borrow_mut();
        pg.console += 1;
        // the first messages of a page, short
        if pg.console <= 30 {
            let line: String = msg.chars().take(300).collect();
            if level == "error" {
                crate::warn!("console.error: {}", line);
            } else {
                crate::info!("console.{}: {}", level, line);
            }
        }
        Ok(UNDEFINED)
    });
    native!("__n_url", 0, |p, c, _a| {
        Ok(c.string(&p.borrow().url.to_string()))
    });
    native!("__n_navigate", 2, |p, c, a| {
        let u = arg_str(c, a, 0);
        let replace = a.get(1).map(|v| c.truthy(*v)).unwrap_or(false);
        p.borrow_mut().navigate = Some((u, replace));
        Ok(UNDEFINED)
    });
    native!("__n_set_url", 1, |p, c, a| {
        // history.pushState / replaceState: the address changes, no load
        let u = arg_str(c, a, 0);
        let mut pg = p.borrow_mut();
        if let Some(nu) = pg.url.join(&u) {
            if nu.host == pg.url.host {
                pg.url = nu;
            }
        }
        Ok(UNDEFINED)
    });
    native!("__n_cookie", 0, |p, c, _a| {
        let url = p.borrow().url.clone();
        Ok(c.string(&crate::net::cookies::script_cookies(&url)))
    });
    native!("__n_set_cookie", 1, |p, c, a| {
        let s = arg_str(c, a, 0);
        let url = p.borrow().url.clone();
        crate::net::cookies::store_script(&url, &s);
        Ok(UNDEFINED)
    });
    native!("__n_storage", 3, |p, c, a| {
        // op: get / set / remove / clear / keys
        let op = arg_str(c, a, 0);
        let k = arg_str(c, a, 1);
        let origin = p.borrow().origin();
        let mut all = STORAGE.lock();
        let m = all.entry(origin).or_default();
        Ok(match op.as_str() {
            "get" => m.get(&k).map(|v| c.string(v)).unwrap_or(NULL),
            "set" => {
                let v = arg_str(c, a, 2);
                if m.values().map(|v| v.len()).sum::<usize>() + v.len() > 5 << 20 {
                    return Err("QuotaExceededError: localStorage is full".into());
                }
                m.insert(k, v);
                UNDEFINED
            }
            "remove" => {
                m.remove(&k);
                UNDEFINED
            }
            "clear" => {
                m.clear();
                UNDEFINED
            }
            _ => strs(c, &m.keys().cloned().collect::<Vec<_>>()),
        })
    });
    native!("__n_request", 5, |p, c, a| {
        // (id, method, url, [name, value, ...], body)
        let id = num(c, a, 0) as u32;
        let method = arg_str(c, a, 1);
        let u = arg_str(c, a, 2);
        let mut headers = Vec::new();
        if let Some(h) = a.get(3) {
            let n = c.to_f64(c.get(*h, "length")) as u32;
            let mut i = 0;
            while i + 1 < n {
                let (kv, vv) = (c.get_index(*h, i), c.get_index(*h, i + 1));
                headers.push((c.to_string(kv), c.to_string(vv)));
                c.free(kv);
                c.free(vv);
                i += 2;
            }
        }
        let body = arg_str(c, a, 4).into_bytes();
        let mut pg = p.borrow_mut();
        let url = pg.url.join(&u).or_else(|| Url::parse(&u)).ok_or_else(|| alloc::format!("TypeError: bad URL {}", u))?;
        pg.requests.push(NetReq { id, method, url, headers, body });
        Ok(UNDEFINED)
    });
    native!("__n_wake", 1, |p, c, a| {
        // the timer queue's earliest deadline (performance.now() ms)
        let t = num(c, a, 0);
        let mut pg = p.borrow_mut();
        pg.timer_due = if t.is_finite() && t >= 0.0 { (t as u64).max(1) } else { 0 };
        Ok(UNDEFINED)
    });
    native!("__n_now", 0, |_p, _c, _a| {
        Ok(JSValue::num(crate::time::now_us() as f64 / 1000.0))
    });
}

/// Base64 helpers for atob/btoa are in the prelude; this is the prelude.
pub const PRELUDE: &str = include_str!("prelude.js");
