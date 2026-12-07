//! ES modules for page scripts. The engine loads imports synchronously,
//! so a module's import graph is downloaded first: each module's source
//! is scanned for `import ... from "x"`, `export ... from "x"`,
//! `import "x"` and `import("x")`, and every address found is fetched.
//! A module runs once all of its static imports are here. Dynamic
//! `import()` is asynchronous in the engine: it waits for its graph and
//! is finished from `pump`. Bare specifiers ("react") go through the
//! page's <script type="importmap">.

use super::{cstr, zstr, Ctx, JSContext, JSModuleDef, JSValue, Js, EVAL_COMPILE_ONLY, EVAL_MODULE, UNDEFINED};
use crate::net::web::{self, Url};
use crate::sys::sync::IrqLock;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ffi::{c_char, c_void};

/// Most modules one page may load.
const MAX_MODULES: usize = 2000;
const MAX_SOURCE: usize = 12 << 20;

pub enum Src {
    Loading,
    /// source, static imports (absolute addresses)
    Ready(String, Vec<String>),
    Failed,
}

pub struct Modules {
    pub cache: BTreeMap<String, Src>,
    /// import map: specifier (or prefix ending in '/') -> address
    pub import_map: Vec<(String, String)>,
    pub page: Url,
    fetched: Arc<IrqLock<Vec<(String, Option<String>)>>>,
    /// dynamic imports waiting for their graph: (base, address, token)
    dyn_pending: Vec<(String, String, JSValue)>,
    /// a dynamic import started since the page last ran
    dyn_new: bool,
}

/// The end of the string or template literal starting at `i`
/// (templates: `${ ... }` parts may hold strings and templates of their own).
fn skip_str(b: &[u8], i: usize) -> usize {
    let q = b[i];
    let mut j = i + 1;
    while j < b.len() {
        let c = b[j];
        if c == b'\\' {
            j += 2;
            continue;
        }
        if c == q || (q != b'`' && c == b'\n') {
            return j + 1;
        }
        if q == b'`' && c == b'$' && b.get(j + 1) == Some(&b'{') {
            j = skip_expr(b, j + 2);
            continue;
        }
        j += 1;
    }
    b.len()
}

fn skip_expr(b: &[u8], mut j: usize) -> usize {
    let mut depth = 1;
    while j < b.len() {
        match b[j] {
            b'"' | b'\'' | b'`' => {
                j = skip_str(b, j);
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
        j += 1;
    }
    b.len()
}

/// Static and dynamic import specifiers in a module's source.
pub fn scan(src: &str) -> (Vec<String>, Vec<String>) {
    let b = src.as_bytes();
    let (mut stat, mut dynm) = (Vec::new(), Vec::new());
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c == b'.';
    let mut i = 0;
    while i < b.len() {
        // skip string literals (a "https://..." is not a comment)
        if b[i] == b'"' || b[i] == b'\'' || b[i] == b'`' {
            i = skip_str(b, i);
            continue;
        }
        // a regular expression literal: '/' where an expression starts
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] != b'/' && b[i + 1] != b'*' {
            let mut k = i;
            while k > 0 && b[k - 1].is_ascii_whitespace() {
                k -= 1;
            }
            let prev = if k == 0 { b'(' } else { b[k - 1] };
            let kw_before = src[..k].ends_with("return") || src[..k].ends_with("typeof") || src[..k].ends_with("case");
            if matches!(prev, b'(' | b',' | b'=' | b':' | b'[' | b'!' | b'&' | b'|' | b'?' | b'{' | b'}' | b';' | b'+' | b'-' | b'*' | b'%' | b'<' | b'>' | b'~' | b'^') || kw_before {
                let mut j = i + 1;
                let mut class = false;
                while j < b.len() && b[j] != b'\n' {
                    match b[j] {
                        b'\\' => j += 1,
                        b'[' => class = true,
                        b']' => class = false,
                        b'/' if !class => break,
                        _ => {}
                    }
                    j += 1;
                }
                i = j + 1;
                continue;
            }
        }
        // skip comments
        if b[i] == b'/' && i + 1 < b.len() {
            if b[i + 1] == b'/' {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if b[i + 1] == b'*' {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
        }
        let kw = if b[i..].starts_with(b"from") {
            Some((4, false))
        } else if b[i..].starts_with(b"import") {
            Some((6, true))
        } else {
            None
        };
        if let Some((n, is_import)) = kw {
            if (i == 0 || !ident(b[i - 1])) && i + n < b.len() && !ident(b[i + n]) {
                let mut j = i + n;
                while j < b.len() && (b[j] == b' ' || b[j] == b'\t' || b[j] == b'\n' || b[j] == b'\r') {
                    j += 1;
                }
                let mut dynamic = false;
                if is_import && j < b.len() && b[j] == b'(' {
                    dynamic = true;
                    j += 1;
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                }
                if j < b.len() && (b[j] == b'"' || b[j] == b'\'' || (dynamic && b[j] == b'`')) {
                    let q = b[j];
                    let s = j + 1;
                    let mut e = s;
                    while e < b.len() && b[e] != q && b[e] != b'\n' && e - s < 400 {
                        e += 1;
                    }
                    if e < b.len() && b[e] == q && e > s {
                        let spec = &src[s..e];
                        if !(q == b'`' && spec.contains("${")) {
                            if dynamic {
                                dynm.push(spec.to_string());
                            } else {
                                stat.push(spec.to_string());
                            }
                        }
                    }
                    i = e + 1;
                    continue;
                }
            }
            i += n;
            continue;
        }
        i += 1;
    }
    (stat, dynm)
}

impl Modules {
    pub fn new(page: Url) -> Modules {
        Modules { cache: BTreeMap::new(), import_map: Vec::new(), page, fetched: Arc::new(IrqLock::new(Vec::new())), dyn_pending: Vec::new(), dyn_new: false }
    }

    /// Read a <script type="importmap"> ({"imports": {...}}).
    pub fn add_import_map(&mut self, json: &str, base: &Url) {
        let Ok(v) = crate::sys::json::parse(json) else { return };
        let Some(imports) = v.get("imports") else { return };
        for (k, t) in imports.obj().iter() {
            if let Some(t) = t.str() {
                let target = if t.starts_with("data:") { Some(t.to_string()) } else { base.join(t).map(|u| u.to_string()) };
                if let Some(u) = target {
                    self.import_map.push((k.clone(), u));
                }
            }
        }
        // longest prefixes first
        self.import_map.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    }

    /// The address of `spec` imported from module `base`.
    pub fn resolve(&self, spec: &str, base: &str) -> Option<String> {
        for (k, v) in &self.import_map {
            if spec == k {
                return Some(v.clone());
            }
            if k.ends_with('/') && spec.starts_with(k.as_str()) {
                return Some(alloc::format!("{}{}", v, &spec[k.len()..]));
            }
        }
        if spec.starts_with("data:") {
            return Some(spec.to_string());
        }
        let relative = spec.starts_with('/') || spec.starts_with("./") || spec.starts_with("../");
        let absolute = spec.starts_with("https://") || spec.starts_with("http://");
        if !relative && !absolute {
            return None;
        }
        let b = Url::parse(base).unwrap_or_else(|| self.page.clone());
        b.join(spec).map(|u| u.to_string())
    }

    /// Start downloading a module (if not known yet).
    pub fn want(&mut self, url: &str) {
        if self.cache.contains_key(url) {
            return;
        }
        if self.cache.len() >= MAX_MODULES {
            // fail it rather than leave importers waiting forever
            crate::warn!("js: module {} not loaded: over {} modules", url, MAX_MODULES);
            self.cache.insert(url.to_string(), Src::Failed);
            return;
        }
        if let Some(rest) = url.strip_prefix("data:") {
            // data:text/javascript,<percent-encoded source> (or ;base64)
            let (meta, body) = rest.split_once(',').unwrap_or(("", ""));
            let src = if meta.ends_with(";base64") { b64(body).map(|b| String::from_utf8_lossy(&b).into_owned()) } else { Some(percent_decode(body)) };
            match src {
                Some(s) => self.add_source(url, s),
                None => {
                    self.cache.insert(url.to_string(), Src::Failed);
                }
            }
            return;
        }
        let Some(u) = Url::parse(url) else {
            self.cache.insert(url.to_string(), Src::Failed);
            return;
        };
        self.cache.insert(url.to_string(), Src::Loading);
        let done = self.fetched.clone();
        let key = url.to_string();
        crate::sys::task::spawn("module", async move {
            let r = web::fetch_with_accept(&u, "*/*").await;
            let src = match r {
                Ok(p) if p.status < 400 && p.body.len() <= MAX_SOURCE => Some(String::from_utf8_lossy(&p.body).into_owned()),
                Ok(p) => {
                    crate::warn!("js: module {} not loaded (HTTP {})", key, p.status);
                    None
                }
                Err(e) => {
                    crate::warn!("js: module {} not loaded: {}", key, e);
                    None
                }
            };
            done.lock().push((key, src));
            crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
        });
    }

    /// Add a module whose source is already known (inline <script type=module>).
    pub fn add_source(&mut self, name: &str, src: String) {
        let (stat, dynm) = scan(&src);
        let deps: Vec<String> = stat.iter().filter_map(|s| self.resolve(s, name)).collect();
        for d in deps.iter() {
            self.want(d);
        }
        // dynamic imports are fetched ahead too (bundles name their chunks)
        for s in dynm {
            if let Some(u) = self.resolve(&s, name) {
                self.want(&u);
            }
        }
        self.cache.insert(name.to_string(), Src::Ready(src, deps));
    }

    /// Take finished downloads; true if any arrived.
    pub fn poll(&mut self) -> bool {
        let got: Vec<_> = core::mem::take(&mut *self.fetched.lock());
        let any = !got.is_empty();
        for (url, src) in got {
            match src {
                Some(s) => self.add_source(&url, s),
                None => {
                    self.cache.insert(url, Src::Failed);
                }
            }
        }
        any
    }

    /// Are `url` and everything it imports statically here (or failed)?
    pub fn ready(&self, url: &str) -> bool {
        let mut seen: Vec<&str> = Vec::new();
        let mut st: Vec<&str> = alloc::vec![url];
        while let Some(u) = st.pop() {
            if seen.contains(&u) {
                continue;
            }
            seen.push(u);
            match self.cache.get(u) {
                None | Some(Src::Loading) => return false,
                Some(Src::Failed) => {}
                Some(Src::Ready(_, deps)) => st.extend(deps.iter().map(|d| d.as_str())),
            }
        }
        true
    }

    /// Fetched sources wait to be taken in by `poll`.
    pub fn arrived(&self) -> bool {
        !self.fetched.lock().is_empty()
    }

    pub fn has_dynamic(&self) -> bool {
        !self.dyn_pending.is_empty()
    }

    /// What waiting dynamic imports still lack (for the log).
    pub fn waiting_report(&self) -> String {
        let mut out = String::new();
        for (_, u, _) in self.dyn_pending.iter().take(4) {
            let mut seen: Vec<&str> = Vec::new();
            let mut st: Vec<&str> = alloc::vec![u.as_str()];
            let mut missing: Vec<&str> = Vec::new();
            while let Some(x) = st.pop() {
                if seen.contains(&x) {
                    continue;
                }
                seen.push(x);
                match self.cache.get(x) {
                    None | Some(Src::Loading) => missing.push(x),
                    Some(Src::Failed) => {}
                    Some(Src::Ready(_, deps)) => st.extend(deps.iter().map(|d| d.as_str())),
                }
            }
            out.push_str(&alloc::format!("{} waits for {:?}; ", u.rsplit('/').next().unwrap_or(""), missing.iter().map(|m| m.rsplit('/').next().unwrap_or("")).take(5).collect::<Vec<_>>()));
        }
        out
    }

    /// A dynamic import started since the last call (it may be ready now).
    pub fn take_new_dynamic(&mut self) -> bool {
        core::mem::take(&mut self.dyn_new)
    }

    pub fn new_dynamic(&self) -> bool {
        self.dyn_new
    }

    pub fn loading(&self) -> usize {
        self.cache.values().filter(|s| matches!(s, Src::Loading)).count()
    }
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The module state the engine's callbacks reach through their opaque pointer.
pub type Shared = Box<RefCell<Modules>>;

unsafe extern "C" fn normalize(ctx: *mut JSContext, base: *const c_char, name: *const c_char, opaque: *mut c_void) -> *mut c_char {
    let m = unsafe { &*(opaque as *const RefCell<Modules>) };
    let (base, name) = unsafe { (cstr(base), cstr(name)) };
    let r = m.borrow().resolve(&name, &base);
    match r {
        Some(u) => {
            let z = zstr(&u);
            unsafe { super::js_strdup(ctx, z.as_ptr() as *const c_char) }
        }
        None => {
            Ctx(ctx).throw(&alloc::format!("Failed to resolve module specifier \"{}\" (no import map entry)", name));
            core::ptr::null_mut()
        }
    }
}

unsafe extern "C" fn loader(ctx: *mut JSContext, name: *const c_char, opaque: *mut c_void) -> *mut JSModuleDef {
    let m = unsafe { &*(opaque as *const RefCell<Modules>) };
    let name = unsafe { cstr(name) };
    let src = match m.borrow().cache.get(&name) {
        Some(Src::Ready(s, _)) => Some(s.clone()),
        _ => None,
    };
    let c = Ctx(ctx);
    let Some(src) = src else {
        c.throw(&alloc::format!("could not load module {}", name));
        return core::ptr::null_mut();
    };
    let code = zstr(&src);
    let file = zstr(&name);
    unsafe {
        let v = super::JS_Eval(ctx, code.as_ptr() as *const c_char, src.len(), file.as_ptr() as *const c_char, EVAL_MODULE | EVAL_COMPILE_ONLY);
        if v.is_exception() {
            return core::ptr::null_mut();
        }
        let def = v.u as *mut JSModuleDef;
        let meta = super::JS_GetImportMeta(ctx, def);
        if meta.is_object() {
            c.set(meta, "url", c.string(&name));
        }
        c.free(meta);
        c.free(v);
        def
    }
}

unsafe extern "C" fn dyn_import(ctx: *mut JSContext, base: *const c_char, spec: *const c_char, token: JSValue, _attrs: JSValue, opaque: *mut c_void) {
    let m = unsafe { &*(opaque as *const RefCell<Modules>) };
    let (base, spec) = unsafe { (cstr(base), cstr(spec)) };
    let r = m.borrow().resolve(&spec, &base);
    match r {
        Some(u) => {
            let mut mm = m.borrow_mut();
            mm.want(&u);
            mm.dyn_pending.push((base, u, token));
            mm.dyn_new = true;
            crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
        }
        None => {
            let c = Ctx(ctx);
            c.throw(&alloc::format!("Failed to resolve module specifier \"{}\"", spec));
            unsafe {
                let e = super::JS_GetException(ctx);
                super::JS_FinishDynamicImport(ctx, token, super::EXCEPTION, e);
            }
        }
    }
}

/// Connect the engine to `m` (which must outlive `js`).
pub fn install(js: &mut Js, m: &Shared) {
    let p = &**m as *const RefCell<Modules> as *mut c_void;
    unsafe {
        super::JS_SetModuleLoaderFunc(js.runtime(), Some(normalize), Some(loader), p);
        super::JS_SetDynamicImportFunc(js.runtime(), Some(dyn_import), p);
    }
}

/// Load and run module `url` (its graph must be ready). Returns the
/// evaluation promise (the caller frees it).
pub fn run(js: &mut Js, base: &str, url: &str) -> JSValue {
    let (b, u) = (zstr(base), zstr(url));
    js.enter();
    unsafe { super::JS_LoadModule(js.ctx.0, b.as_ptr() as *const c_char, u.as_ptr() as *const c_char, UNDEFINED) }
}

/// Finish the dynamic imports whose graphs have arrived.
pub fn finish_dynamic(js: &mut Js, m: &Shared) -> usize {
    let ready: Vec<(String, String, JSValue)> = {
        let mut mm = m.borrow_mut();
        let pend = core::mem::take(&mut mm.dyn_pending);
        let (r, keep): (Vec<_>, Vec<_>) = pend.into_iter().partition(|(_, u, _)| mm.ready(u));
        mm.dyn_pending = keep;
        r
    };
    let n = ready.len();
    for (base, url, token) in ready {
        let p = run(js, &base, &url);
        unsafe {
            if p.is_exception() {
                let e = super::JS_GetException(js.ctx.0);
                super::JS_FinishDynamicImport(js.ctx.0, token, super::EXCEPTION, e);
            } else {
                super::JS_FinishDynamicImport(js.ctx.0, token, p, UNDEFINED);
            }
        }
    }
    n
}

/// Drop tokens of imports that never finished (before the engine goes).
pub fn release(js: &mut Js, m: &Shared) {
    let pend = core::mem::take(&mut m.borrow_mut().dyn_pending);
    for (_, _, t) in pend {
        js.ctx.free(t);
    }
}

/// Promise state: 0 pending, 1 fulfilled, 2 rejected (else not a promise).
pub fn promise_state(c: &Ctx, p: JSValue) -> i32 {
    unsafe { super::JS_PromiseState(c.0, p) }
}

pub fn promise_result(c: &Ctx, p: JSValue) -> JSValue {
    unsafe { super::JS_PromiseResult(c.0, p) }
}

/// Self-test of the import scanner on the shapes real bundles use.
pub fn selftest() -> Result<(), String> {
    let src = r#"import*as a from"./a.js";const u="https://x.org/";const t=`/u${b?`/${c}`:""}`;
// import "./commented.js"
const re=/["'\/]/g;export{x}from'./b.js';import"./c.js";const l=()=>import("./lazy.js");
/* from "./nope.js" */ const s="from './nope2.js'";import{d}from "./d.js""#;
    let (st, dy) = scan(src);
    let want = ["./a.js", "./b.js", "./c.js", "./d.js"];
    if st != want {
        return Err(alloc::format!("static imports {:?}, want {:?}", st, want));
    }
    if dy != ["./lazy.js"] {
        return Err(alloc::format!("dynamic imports {:?}", dy));
    }
    let mut m = Modules::new(Url::parse("https://example.org/app/page.html").unwrap());
    m.add_import_map(r#"{"imports": {"react": "/js/react.js", "lib/": "https://cdn.example.org/lib/"}}"#, &Url::parse("https://example.org/app/page.html").unwrap());
    let r = |s: &str| m.resolve(s, "https://example.org/app/main.js");
    if r("react").as_deref() != Some("https://example.org/js/react.js") || r("lib/x.js").as_deref() != Some("https://cdn.example.org/lib/x.js") || r("../y.js").as_deref() != Some("https://example.org/y.js") || r("vue").is_some() {
        return Err(alloc::format!("resolve: {:?} {:?} {:?}", r("react"), r("lib/x.js"), r("../y.js")));
    }
    Ok(())
}
