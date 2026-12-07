//! Running a page's scripts: the <script> elements in order (external
//! ones fetched in parallel), then DOMContentLoaded and load, timers,
//! fetch/XMLHttpRequest answers, and user events. The browser owns the
//! DOM and form values; while JavaScript runs they are lent to the shared
//! page state the native DOM functions work on, and given back after.
//! Everything runs on the UI core with a time budget per call.

use super::dom::{PageState, Shared};
use super::modules::{self, Modules};
use super::{JSValue, Js};
use crate::net::web::{self, Url};
use crate::sys::sync::IrqLock;
use crate::web::dom::{Dom, Kind, NodeId};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;

/// Memory one page's JavaScript may use.
const MEM_LIMIT: usize = 256 << 20;
/// Longest one script (or one event handler) may run.
const SCRIPT_MS: u64 = 4000;
/// Time for timers per frame.
const TIMER_MS: u64 = 30;
/// Stack for running scripts, and how much of it the engine may use.
const JS_STACK: usize = 8 << 20;
const JS_STACK_USE: usize = 7 << 20;
/// Biggest script that is run.
const MAX_SCRIPT: usize = 12 << 20;

#[derive(Clone, Copy, PartialEq)]
enum When {
    Sync,
    Defer,
    Async,
}

struct Job {
    node: NodeId,
    when: When,
    url: Option<Url>,
    /// None while downloading; Some(None) failed
    code: Option<Option<String>>,
    done: bool,
    /// an ES module: its name in the module map
    module: Option<String>,
}

type Fetched = Arc<IrqLock<Vec<(usize, Option<String>)>>>;
type NetDone = Arc<IrqLock<Vec<(u32, Result<web::Page, String>)>>>;

/// Code typed in the shell (`jspage`) for the page on screen.
pub static CONSOLE_IN: IrqLock<Vec<String>> = IrqLock::new(Vec::new());
/// The page `jspage` talks to: the one opened last.
static CONSOLE_PAGE: IrqLock<u64> = IrqLock::new(0);
static NEXT_PAGE: IrqLock<u64> = IrqLock::new(1);

/// What scripts asked of the browser.
#[derive(Default)]
pub struct Effects {
    /// the page must be laid out again
    pub relayout: bool,
    /// subtrees to restyle
    pub restyle: Vec<NodeId>,
    /// the stylesheets changed: rebuild the cascade
    pub sheets_changed: bool,
    /// go to an address (absolute), or "\0submit:<form>:<button>",
    /// "\0back", "\0forward"; bool: replace the history entry
    pub navigate: Option<(String, bool)>,
    pub scroll_to: Option<i32>,
}

pub struct PageScripts {
    id: u64,
    js: Js,
    /// the stack scripts run on
    stack: Vec<u8>,
    /// ES modules (boxed: the engine keeps a pointer to it)
    modules: modules::Shared,
    page: Shared,
    /// globalThis[Symbol.for('aios')]
    hooks: JSValue,
    jobs: Vec<Job>,
    fetched: Fetched,
    net: NetDone,
    /// uptime ms when a timer is due (shared with the waker task)
    wake: Arc<IrqLock<u64>>,
    alive: Arc<IrqLock<bool>>,
    /// uptime ms of the next timer (0 = none)
    timer_at: u64,
    /// 0 loading, 1 interactive (DOMContentLoaded sent), 2 complete
    phase: u8,
    started: u64,
    pub ran: usize,
    pub errors: usize,
    pub ms: u64,
    in_flight: usize,
    /// when to report dynamic imports that still wait (uptime ms)
    dyn_report: u64,
    /// the layout scripts last saw (View::gen)
    seen_layout: u64,
}

#[derive(PartialEq)]
enum ScriptKind {
    Classic,
    Module,
    ImportMap,
    Other,
}

fn script_kind(dom: &Dom, n: NodeId) -> ScriptKind {
    let Some(e) = dom.elem(n) else { return ScriptKind::Other };
    if e.tag != "script" {
        return ScriptKind::Other;
    }
    let ty = e.attr("type").unwrap_or("").trim().to_ascii_lowercase();
    match ty.as_str() {
        "module" => ScriptKind::Module,
        "importmap" => ScriptKind::ImportMap,
        // modules work, so the nomodule fallbacks are skipped as browsers do
        _ if e.attr("nomodule").is_some() => ScriptKind::Other,
        "" | "text/javascript" | "application/javascript" | "text/ecmascript" | "application/ecmascript" | "application/x-javascript" | "text/jscript" | "javascript" => ScriptKind::Classic,
        _ => ScriptKind::Other,
    }
}

fn runnable(dom: &Dom, n: NodeId) -> bool {
    matches!(script_kind(dom, n), ScriptKind::Classic | ScriptKind::Module)
}

/// The job for script element `n` (`added`: inserted by a script).
fn make_job(dom: &Dom, n: NodeId, base: &Url, mods: &RefCell<Modules>, added: bool) -> Job {
    let e = dom.elem(n).unwrap();
    let src = e.attr("src").map(|s| s.trim()).filter(|s| !s.is_empty());
    let module = script_kind(dom, n) == ScriptKind::Module;
    let when = if module {
        if e.attr("async").is_some() || added {
            When::Async
        } else {
            When::Defer
        }
    } else if added {
        When::Async
    } else {
        match src {
            Some(_) if e.attr("async").is_some() => When::Async,
            Some(_) if e.attr("defer").is_some() => When::Defer,
            _ => When::Sync,
        }
    };
    let mut job = Job { node: n, when, url: None, code: None, done: false, module: None };
    if module {
        let name = match src {
            Some(s) => base.join(s).map(|u| u.to_string()),
            // an inline module is named after its place, for relative imports
            None => base.join(&alloc::format!("__inline_module_{}.js", n)).map(|u| u.to_string()),
        };
        match name {
            Some(name) => {
                if src.is_some() {
                    mods.borrow_mut().want(&name);
                } else {
                    mods.borrow_mut().add_source(&name, dom.text_content(n));
                }
                job.module = Some(name);
                job.code = Some(Some(String::new()));
            }
            None => job.code = Some(None),
        }
        return job;
    }
    match src {
        Some(s) => match base.join(s) {
            Some(u) => job.url = Some(u),
            None => job.code = Some(None),
        },
        None => job.code = Some(Some(dom.text_content(n))),
    }
    job
}

impl PageScripts {
    /// Set up JavaScript for a page and start downloading its scripts.
    /// None when the page has no scripts to run.
    pub fn start(dom: &Dom, url: &Url, base: &Url, viewport: (f32, f32)) -> Option<PageScripts> {
        let scripts: Vec<NodeId> = dom.elements().into_iter().filter(|&n| runnable(dom, n)).collect();
        let has_handlers = dom.nodes.iter().any(|n| matches!(&n.kind, Kind::Element(e) if e.attrs.iter().any(|(k, _)| k.starts_with("on"))));
        if scripts.is_empty() && !has_handlers {
            return None;
        }
        let t0 = crate::time::uptime_ms();
        let mut st = PageState::new(Dom::default(), url.clone());
        st.viewport = viewport;
        let page: Shared = Rc::new(RefCell::new(st));
        let mut js = Js::new(MEM_LIMIT);
        super::dom::install(&mut js, &page);
        if let Err(e) = js.eval(super::dom::PRELUDE, "aios:prelude.js", 2000) {
            crate::warn!("js: prelude failed: {}", e);
            return None;
        }
        let hooks = match js.eval_value("globalThis[Symbol.for('aios')]", "aios:hooks", 100) {
            Ok(v) => v,
            Err(_) => return None,
        };
        let mods: modules::Shared = alloc::boxed::Box::new(RefCell::new(Modules::new(url.clone())));
        modules::install(&mut js, &mods);
        for n in dom.elements() {
            if script_kind(dom, n) == ScriptKind::ImportMap {
                mods.borrow_mut().add_import_map(&dom.text_content(n), base);
            }
        }
        let fetched: Fetched = Arc::new(IrqLock::new(Vec::new()));
        let jobs: Vec<Job> = scripts.into_iter().map(|n| make_job(dom, n, base, &mods, false)).collect();
        let alive = Arc::new(IrqLock::new(true));
        let wake = Arc::new(IrqLock::new(0u64));
        // the waker: a redraw when the next timer is due
        {
            let (alive, wake) = (alive.clone(), wake.clone());
            crate::sys::task::spawn("js-timers", async move {
                while *alive.lock() {
                    let due = *wake.lock();
                    if due != 0 && crate::time::uptime_ms() >= due {
                        *wake.lock() = 0;
                        crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
                    }
                    crate::sys::task::yield_now().await;
                }
            });
        }
        let mut ps = PageScripts { id: { let mut n = NEXT_PAGE.lock(); *n += 1; *CONSOLE_PAGE.lock() = *n; *n }, js, stack: alloc::vec![0u8; JS_STACK], modules: mods, page, hooks, jobs, fetched, net: Arc::new(IrqLock::new(Vec::new())), wake, alive, timer_at: 0, phase: 0, started: t0, ran: 0, errors: 0, ms: 0, in_flight: 0, dyn_report: 0, seen_layout: 0 };
        for i in 0..ps.jobs.len() {
            ps.fetch(i);
        }
        crate::info!("js: page set up: {} scripts ({} to fetch), {} ms", ps.jobs.len(), ps.jobs.iter().filter(|j| j.url.is_some()).count(), crate::time::uptime_ms() - t0);
        Some(ps)
    }

    fn fetch(&mut self, i: usize) {
        let Some(u) = self.jobs[i].url.clone() else { return };
        if self.jobs[i].code.is_some() {
            return;
        }
        let done = self.fetched.clone();
        crate::sys::task::spawn("script", async move {
            let r = web::fetch_with_accept(&u, "*/*").await;
            let code = match r {
                Ok(p) if p.status < 400 && p.body.len() <= MAX_SCRIPT => Some(String::from_utf8_lossy(&p.body).into_owned()),
                Ok(p) => {
                    crate::warn!("js: script {} not loaded (HTTP {}, {} KB)", u.to_string(), p.status, p.body.len() / 1024);
                    None
                }
                Err(e) => {
                    crate::warn!("js: script {} not loaded: {}", u.to_string(), e);
                    None
                }
            };
            done.lock().push((i, code));
            crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
        });
    }

    /// Lend the DOM and values to scripts for the duration of `f`.
    fn with<R>(&mut self, dom: &mut Dom, values: &mut BTreeMap<NodeId, String>, view: &View, fx: &mut Effects, f: impl FnOnce(&mut Self) -> R) -> R {
        {
            let mut pg = self.page.borrow_mut();
            pg.dom = core::mem::take(dom);
            pg.values = core::mem::take(values);
            pg.boxes = view.boxes.clone();
            pg.scroll_y = view.scroll;
            pg.viewport = view.size;
        }
        let t0 = crate::time::uptime_ms();
        let mut stack = core::mem::take(&mut self.stack);
        let mut f = Some(f);
        let mut out: Option<R> = None;
        {
            let me = &mut *self;
            let mut run = || {
                me.js.set_max_stack(JS_STACK_USE);
                if let Some(f) = f.take() {
                    out = Some(f(me));
                }
                me.js.run_jobs();
                me.js.set_max_stack(256 * 1024);
            };
            super::on_stack(&mut stack, &mut run);
        }
        self.stack = stack;
        let r = out.unwrap();
        self.ms += crate::time::uptime_ms() - t0;
        let mut pg = self.page.borrow_mut();
        *dom = core::mem::take(&mut pg.dom);
        *values = core::mem::take(&mut pg.values);
        fx.relayout |= core::mem::take(&mut pg.relayout);
        fx.restyle.append(&mut pg.restyle);
        fx.sheets_changed |= core::mem::take(&mut pg.sheets_changed);
        if let Some(n) = pg.navigate.take() {
            fx.navigate = Some(n);
        }
        if let Some(y) = pg.scroll_to.take() {
            fx.scroll_to = Some(y);
        }
        // timers: performance.now() ms -> uptime ms
        let due = pg.timer_due;
        let now_ms = crate::time::now_us() / 1000;
        self.timer_at = if due == 0 { 0 } else { crate::time::uptime_ms() + due.saturating_sub(now_ms) };
        *self.wake.lock() = self.timer_at;
        let reqs = core::mem::take(&mut pg.requests);
        let new_scripts = core::mem::take(&mut pg.new_scripts);
        drop(pg);
        for r in reqs {
            self.in_flight += 1;
            let net = self.net.clone();
            crate::sys::task::spawn("xhr", async move {
                let res = web::request(&r.url, &r.method, &r.headers, &r.body).await;
                if crate::sys::config::get("js_debug").map(|v| v == "on").unwrap_or(false) {
                    match &res {
                        Ok(p) => crate::info!("js: {} {} -> {} ({} bytes)", r.method, r.url.to_string(), p.status, p.body.len()),
                        Err(e) => crate::info!("js: {} {} -> error {}", r.method, r.url.to_string(), e),
                    }
                }
                net.lock().push((r.id, res));
                crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
            });
        }
        for n in new_scripts {
            if self.jobs.iter().any(|j| j.node == n) || !runnable(dom, n) {
                continue;
            }
            let base = self.page.borrow().url.clone();
            let job = make_job(dom, n, &base, &self.modules, true);
            self.jobs.push(job);
            let i = self.jobs.len() - 1;
            self.fetch(i);
        }
        r
    }

    fn hook(&mut self, name: &str, args: &[JSValue]) -> Result<JSValue, String> {
        let c = self.js.ctx;
        let f = c.get(self.hooks, name);
        self.js.set_deadline(SCRIPT_MS);
        let r = c.call(f, self.hooks, args);
        self.js.set_deadline(0);
        c.free(f);
        for a in args {
            c.free(*a);
        }
        if let Err(e) = &r {
            self.errors += 1;
            crate::warn!("js: {}: {}", name, e.lines().next().unwrap_or(""));
        }
        r
    }

    fn hook_bool(&mut self, name: &str, args: &[JSValue]) -> bool {
        match self.hook(name, args) {
            Ok(v) => {
                let b = self.js.ctx.truthy(v);
                self.js.ctx.free(v);
                b
            }
            Err(_) => true,
        }
    }

    fn job_ready(&self, i: usize) -> bool {
        let j = &self.jobs[i];
        match &j.module {
            Some(m) => self.modules.borrow().ready(m),
            None => j.code.is_some(),
        }
    }

    fn run_module(&mut self, i: usize, name: String) {
        self.jobs[i].done = true;
        let page_url = self.page.borrow().url.to_string();
        let t0 = crate::time::uptime_ms();
        self.js.set_deadline(SCRIPT_MS);
        let p = modules::run(&mut self.js, &page_url, &name);
        self.js.run_jobs();
        self.js.set_deadline(0);
        let c = self.js.ctx;
        let err = if p.is_exception() {
            Some(c.take_exception())
        } else if modules::promise_state(&c, p) == 2 {
            let r = modules::promise_result(&c, p);
            let mut msg = c.to_string(r);
            if r.is_object() {
                let st = c.get(r, "stack");
                if !st.is_undefined() {
                    msg.push('\n');
                    msg.push_str(&c.to_string(st));
                }
                c.free(st);
            }
            c.free(r);
            Some(msg)
        } else {
            None
        };
        if !p.is_exception() {
            c.free(p);
        }
        if let Some(e) = err {
            self.errors += 1;
            crate::warn!("js: module {}: {}", name.chars().take(80).collect::<String>(), e.lines().take(3).collect::<Vec<_>>().join(" | ").chars().take(300).collect::<String>());
        }
        let ms = crate::time::uptime_ms() - t0;
        if ms > 200 {
            crate::info!("js: module {} ran {} ms", name.chars().take(80).collect::<String>(), ms);
        }
        self.ran += 1;
    }

    fn run_script(&mut self, i: usize) {
        if let Some(name) = self.jobs[i].module.clone() {
            self.run_module(i, name);
            return;
        }
        let Some(Some(code)) = self.jobs[i].code.take() else {
            self.jobs[i].done = true;
            return;
        };
        self.jobs[i].done = true;
        let name = self.jobs[i].url.as_ref().map(|u| u.to_string()).unwrap_or_else(|| alloc::format!("inline-{}", self.jobs[i].node));
        let node = self.jobs[i].node;
        let _ = self.hook("setCurrentScript", &[JSValue::int(node as i32)]);
        let t0 = crate::time::uptime_ms();
        match self.js.eval(&code, &name, SCRIPT_MS) {
            Ok(_) => {}
            Err(e) => {
                self.errors += 1;
                let short: String = name.chars().take(80).collect();
                crate::warn!("js: {}: {}", short, e.lines().next().unwrap_or("").chars().take(200).collect::<String>());
            }
        }
        let ms = crate::time::uptime_ms() - t0;
        if ms > 200 {
            crate::info!("js: {} ran {} ms", name.chars().take(80).collect::<String>(), ms);
        }
        let _ = self.hook("setCurrentScript", &[JSValue::int(-1)]);
        self.ran += 1;
        self.js.run_jobs();
    }

    /// Run whatever is ready: scripts in order, network answers, timers.
    /// Called every frame; returns what the page asked for.
    pub fn pump(&mut self, dom: &mut Dom, values: &mut BTreeMap<NodeId, String>, view: &View) -> Effects {
        let mut fx = Effects::default();
        for (i, code) in core::mem::take(&mut *self.fetched.lock()) {
            if let Some(j) = self.jobs.get_mut(i) {
                j.code = Some(code);
            }
        }
        let typed: Vec<String> = if *CONSOLE_PAGE.lock() == self.id { core::mem::take(&mut *CONSOLE_IN.lock()) } else { Vec::new() };
        for code in typed {
            let (r, f2) = self.eval(dom, values, view, &code);
            match r {
                Ok(v) => crate::info!("js> {}", v.chars().take(600).collect::<String>()),
                Err(e) => crate::warn!("js> error: {}", e.lines().next().unwrap_or("")),
            }
            fx.relayout |= f2.relayout;
            fx.restyle.extend(f2.restyle);
            fx.sheets_changed |= f2.sheets_changed;
            if f2.navigate.is_some() {
                fx.navigate = f2.navigate;
            }
        }
        if self.modules.borrow().has_dynamic() && crate::time::uptime_ms() > self.dyn_report {
            if self.dyn_report != 0 {
                crate::warn!("js: dynamic imports waiting: {}", self.modules.borrow().waiting_report());
            }
            self.dyn_report = crate::time::uptime_ms() + 10_000;
        }
        let net: Vec<_> = core::mem::take(&mut *self.net.lock());
        let timers_due = self.timer_at != 0 && crate::time::uptime_ms() >= self.timer_at;
        let arrived = self.modules.borrow_mut().poll();
        let mods_arrived = (arrived || self.modules.borrow_mut().take_new_dynamic()) && self.modules.borrow().has_dynamic();
        let laid_out = view.gen != self.seen_layout && self.phase >= 1;
        self.seen_layout = view.gen;
        let work = laid_out || mods_arrived || !net.is_empty() || self.phase < 2 || self.jobs.iter().any(|j| !j.done && j.code.is_some()) || timers_due || self.js.jobs_pending();
        if !work {
            return fx;
        }
        self.with(dom, values, view, &mut fx, |me| {
            // scripts: sync and defer in document order (sync first), async when here
            let frame_end = crate::time::uptime_ms() + 300;
            loop {
                let next = me.jobs.iter().position(|j| !j.done && j.when == When::Sync).or_else(|| me.jobs.iter().position(|j| !j.done && j.when == When::Defer));
                match next {
                    Some(i) if me.job_ready(i) => me.run_script(i),
                    _ => break,
                }
                if crate::time::uptime_ms() > frame_end {
                    break;
                }
            }
            while let Some(i) = (0..me.jobs.len()).find(|&i| !me.jobs[i].done && me.jobs[i].when == When::Async && me.job_ready(i)) {
                me.run_script(i);
                if crate::time::uptime_ms() > frame_end {
                    break;
                }
            }
            if mods_arrived {
                modules::finish_dynamic(&mut me.js, &me.modules);
            }
            let mut ordered_left = me.jobs.iter().any(|j| !j.done && j.when != When::Async);
            if ordered_left && crate::time::uptime_ms() - me.started > 25_000 {
                // a script that never arrives does not hold the page forever
                ordered_left = false;
                for j in me.jobs.iter_mut().filter(|j| !j.done) {
                    j.done = true;
                }
            }
            if me.phase == 0 && !ordered_left {
                me.phase = 1;
                let s = me.js.ctx.string("interactive");
                let _ = me.hook("readyState", &[s]);
            }
            let waited = crate::time::uptime_ms() - me.started;
            if me.phase == 1 && (!me.jobs.iter().any(|j| !j.done) || waited > 15_000) {
                me.phase = 2;
                let s = me.js.ctx.string("complete");
                let _ = me.hook("readyState", &[s]);
                crate::info!("js: page loaded: {} scripts run, {} errors, {} ms of script time", me.ran, me.errors, me.ms);
            }
            for (id, res) in net {
                me.in_flight = me.in_flight.saturating_sub(1);
                let c = me.js.ctx;
                let args = match res {
                    Ok(p) => {
                        let h = c.new_array();
                        let mut i = 0;
                        for (k, v) in p.headers.iter() {
                            c.set_index(h, i, c.string(k));
                            c.set_index(h, i + 1, c.string(v));
                            i += 2;
                        }
                        [JSValue::int(id as i32), JSValue::int(p.status as i32), c.string(&p.url.to_string()), h, c.string(&String::from_utf8_lossy(&p.body)), super::NULL]
                    }
                    Err(e) => [JSValue::int(id as i32), JSValue::int(0), c.string(""), c.new_array(), c.string(""), c.string(&e)],
                };
                let _ = me.hook("deliver", &args);
            }
            if timers_due {
                let _ = me.hook("runTimers", &[JSValue::int(TIMER_MS as i32)]);
            }
            if laid_out {
                let _ = me.hook("laidOut", &[]);
            }
        });
        fx
    }

    /// A click on `node` at viewport (x, y). False: the page cancelled
    /// the default action (do not follow the link / submit).
    pub fn click(&mut self, dom: &mut Dom, values: &mut BTreeMap<NodeId, String>, view: &View, node: NodeId, x: i32, y: i32) -> (bool, Effects) {
        let mut fx = Effects::default();
        let ok = self.with(dom, values, view, &mut fx, |me| me.hook_bool("click", &[JSValue::int(node as i32), JSValue::int(x), JSValue::int(y)]));
        (ok, fx)
    }

    /// A key typed into `node` (its value already changed).
    pub fn input(&mut self, dom: &mut Dom, values: &mut BTreeMap<NodeId, String>, view: &View, node: NodeId, key: &str) -> Effects {
        let mut fx = Effects::default();
        self.with(dom, values, view, &mut fx, |me| {
            let k = me.js.ctx.string(key);
            me.hook_bool("input", &[JSValue::int(node as i32), k])
        });
        fx
    }

    /// A control's value was changed by a click (checkbox, select).
    pub fn change(&mut self, dom: &mut Dom, values: &mut BTreeMap<NodeId, String>, view: &View, node: NodeId) -> Effects {
        let mut fx = Effects::default();
        self.with(dom, values, view, &mut fx, |me| {
            let _ = me.hook("change", &[JSValue::int(node as i32)]);
        });
        fx
    }

    /// Enter in a field: false if the page handled the submit itself.
    pub fn submit(&mut self, dom: &mut Dom, values: &mut BTreeMap<NodeId, String>, view: &View, node: NodeId) -> (bool, Effects) {
        let mut fx = Effects::default();
        let ok = self.with(dom, values, view, &mut fx, |me| me.hook_bool("submit", &[JSValue::int(node as i32)]));
        (ok, fx)
    }

    /// Evaluate code in the page (the shell's `js` on a page, tests).
    pub fn eval(&mut self, dom: &mut Dom, values: &mut BTreeMap<NodeId, String>, view: &View, code: &str) -> (Result<String, String>, Effects) {
        let mut fx = Effects::default();
        let r = self.with(dom, values, view, &mut fx, |me| me.js.eval(code, "console", SCRIPT_MS));
        (r, fx)
    }

    /// True when `pump` has something to do (scripts, answers, timers,
    /// modules, console input): only then is the page handed over.
    pub fn has_work(&self) -> bool {
        self.phase < 2
            || !self.fetched.lock().is_empty()
            || !self.net.lock().is_empty()
            || (self.timer_at != 0 && crate::time::uptime_ms() >= self.timer_at)
            || self.modules.borrow().arrived()
            || self.modules.borrow().new_dynamic()
            || self.jobs.iter().any(|j| !j.done && j.code.is_some())
            || self.js.jobs_pending()
            || (*CONSOLE_PAGE.lock() == self.id && !CONSOLE_IN.lock().is_empty())
    }

    /// The page's address (history.pushState changes it without a load).
    pub fn url(&self) -> Url {
        self.page.borrow().url.clone()
    }

    pub fn summary(&self) -> String {
        alloc::format!("{} scripts, {} run, {} errors, {} ms", self.jobs.len(), self.ran, self.errors, self.ms)
    }
}

/// Layout facts lent to scripts.
pub struct View {
    /// layouts done so far (a new one: size observers are told)
    pub gen: u64,
    pub boxes: BTreeMap<NodeId, (i32, i32, i32, i32)>,
    pub size: (f32, f32),
    pub scroll: i32,
}

impl Drop for PageScripts {
    fn drop(&mut self) {
        *self.alive.lock() = false;
        self.js.ctx.free(self.hooks);
        modules::release(&mut self.js, &self.modules);
    }
}
