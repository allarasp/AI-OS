//! Juhan engines on this machine (`aios_engine::jengine`): each Juhan's
//! JavaScript toolkit in a QuickJS runtime of its own, loaded on first
//! use and kept (math.js only in the Mathematics engine). They run on the
//! UI core with no natives; what they need from the machine (network
//! probes, system data) they ask for with `needs()`, and AI-OS runs those
//! probes itself, bounded (at most 6 per question, each with a time
//! limit) and logged.
use aios_engine::jengine::{self, Probe, Reply};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

const MEM: usize = 32 << 20;
const MEM_MATH: usize = 96 << 20;
const BUDGET_MS: u64 = 2000;

struct Engines(UnsafeCell<Vec<(String, crate::js::Js)>>);
unsafe impl Sync for Engines {}
/// Used by one caller at a time (`BUSY`), on the UI core.
static ENGINES: Engines = Engines(UnsafeCell::new(Vec::new()));
static BUSY: AtomicBool = AtomicBool::new(false);

/// Engines from knowledge packages (`kpacks`): (id "package.name", source,
/// the script that defines their tables).
static EXTRA: crate::sys::sync::IrqLock<Vec<(String, String, String)>> = crate::sys::sync::IrqLock::new(Vec::new());

/// Set the package engines (the packages that are on). An engine whose
/// source changed, or that is gone, is unloaded.
pub fn set_extra(list: Vec<(String, String, String)>) {
    let mut e = EXTRA.lock();
    let keep: Vec<String> = list.iter().filter(|n| e.iter().any(|o| o.0 == n.0 && o.1 == n.1)).map(|n| n.0.clone()).collect();
    let gone: Vec<String> = e.iter().filter(|o| !keep.contains(&o.0)).map(|o| o.0.clone()).collect();
    *e = list;
    drop(e);
    if gone.is_empty() || BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        return;
    }
    let v = unsafe { &mut *ENGINES.0.get() };
    v.retain(|(n, _)| !gone.contains(n));
    BUSY.store(false, Ordering::Release);
}

/// Every engine id: the Juhans' first, then the packages'.
pub fn ids() -> Vec<String> {
    let mut v: Vec<String> = jengine::ENGINES.iter().map(|(n, _)| n.to_string()).collect();
    v.extend(EXTRA.lock().iter().map(|e| e.0.clone()));
    v
}

/// (source, tables script) of an engine.
fn source_of(id: &str) -> Option<(String, String)> {
    if let Some(src) = jengine::source(id) {
        return Some((src.to_string(), jengine::tables_script(src)));
    }
    EXTRA.lock().iter().find(|e| e.0 == id).map(|e| (e.1.clone(), e.2.clone()))
}

pub fn enabled() -> bool {
    crate::sys::config::get("ai_engines").map(|v| v != "off").unwrap_or(true)
}

/// Run `f` with the loaded engine of Juhan `id`.
fn with<T>(id: &str, f: impl FnOnce(&mut crate::js::Js) -> T) -> Option<T> {
    let (src, tables) = source_of(id)?;
    let name = id.to_string();
    if BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        return None;
    }
    let v = unsafe { &mut *ENGINES.0.get() };
    if !v.iter().any(|(n, _)| *n == name) {
        let t0 = crate::time::uptime_ms();
        let math = jengine::uses_mathjs(&src);
        let mut js = crate::js::Js::new(if math { MEM_MATH } else { MEM });
        let mut ok = js.eval(aios_engine::skill::PRELUDE, "prelude.js", 1000).is_ok();
        if ok && math {
            ok = js.eval(super::compute::MATHJS, "math.js", 20_000).is_ok();
        }
        ok = ok && js.eval(jengine::HELPERS, "helpers.js", 1000).is_ok();
        ok = ok && (tables.is_empty() || js.eval(&tables, "tables.js", 5000).is_ok());
        match js.eval(&src, &format!("{}.js", name), 5000) {
            Ok(_) if ok => {
                crate::info!("engines: {} loaded in {} ms", name, crate::time::uptime_ms() - t0);
                v.push((name.clone(), js));
            }
            Ok(_) => crate::warn!("engines: {} could not load its prelude", name),
            Err(e) => crate::warn!("engines: {} did not load: {}", name, e.lines().next().unwrap_or("")),
        }
    }
    let r = v.iter_mut().find(|(n, _)| *n == name).map(|(_, js)| f(js));
    BUSY.store(false, Ordering::Release);
    r
}

fn call(id: &str, func: &str, q: &str, lang: &str, ctx: &str, answer: Option<&str>) -> Reply {
    let src = jengine::call(func, q, lang, ctx, answer);
    match with(id, |js| js.eval(&src, "call.js", BUDGET_MS)) {
        Some(Ok(t)) => {
            let r = jengine::reply(&t);
            if let Reply::Error(e) = &r {
                crate::warn!("engines: {}.{}: {}", id, func, e);
            }
            r
        }
        Some(Err(e)) => {
            crate::warn!("engines: {}.{} failed: {}", id, func, e.lines().next().unwrap_or(""));
            Reply::None
        }
        None => Reply::None,
    }
}

/// The engine's tests: (passed, total, failures).
pub fn test(id: &str) -> Option<(usize, usize, Vec<String>)> {
    let (src, _) = source_of(id)?;
    let out = with(id, |js| js.eval(&jengine::test_script(&src), "tests.js", 20_000))?.ok()?;
    let j = aios_engine::json::parse(&out)?;
    let items = j.arr();
    let fails: Vec<String> = items.iter().filter_map(|x| x.s().map(String::from)).collect();
    Some((items.len() - fails.len(), items.len(), fails))
}

// ------------------------------------------------------------------ probes

fn net_json() -> String {
    use crate::sys::model::esc;
    let up = crate::net::is_up();
    let st = crate::net::status();
    let (ip, prefix, gw, dns, link) = crate::net::summary();
    format!(
        "{{\"up\":{},\"link\":{},\"ip\":{},\"prefix\":{},\"gateway\":{},\"dns\":{},\"wifi\":{},\"cable\":{}}}",
        up && ip.is_some(),
        esc(if up { &link } else { &st }),
        esc(&ip.unwrap_or_default()),
        prefix,
        esc(&gw.unwrap_or_default()),
        esc(&dns.unwrap_or_default()),
        // the Wi-Fi card can be associated while the traffic goes over the cable
        crate::drivers::iwl::link_mac().is_some(),
        crate::net::ethernet_link()
    )
}

fn err(e: impl core::fmt::Display) -> String {
    format!("{{\"ok\":false,\"error\":{}}}", crate::sys::model::esc(&e.to_string()))
}

async fn run_probe(p: &Probe) -> String {
    use crate::sys::task::timeout;
    let t0 = crate::time::uptime_ms();
    let ms = || crate::time::uptime_ms() - t0;
    match p {
        Probe::Net => net_json(),
        Probe::Sys => crate::sys::model::esc(&super::agent::system_info()),
        Probe::Dns(h) => match timeout(6000, crate::net::resolve(h)).await {
            Some(Ok(ip)) => format!("{{\"ok\":true,\"ip\":\"{}\",\"ms\":{}}}", ip, ms()),
            Some(Err(e)) => err(e),
            None => err("timeout"),
        },
        Probe::Ping(h) => {
            let target = if h == "gw" { crate::net::gateway().unwrap_or_default() } else { h.clone() };
            if target.is_empty() {
                return err("no gateway");
            }
            let lines = timeout(8000, crate::net::ping(&target, 3)).await.unwrap_or_default();
            let times: Vec<f32> = lines.iter().filter_map(|l| l.split(" time ").nth(1).and_then(|t| t.trim_end_matches(" ms").trim().parse::<f32>().ok())).collect();
            if times.is_empty() {
                return err(lines.last().cloned().unwrap_or_else(|| "no replies".into()));
            }
            let avg = times.iter().sum::<f32>() / times.len() as f32;
            let mn = times.iter().cloned().fold(f32::MAX, f32::min);
            let mx = times.iter().cloned().fold(0.0, f32::max);
            format!("{{\"ok\":true,\"sent\":3,\"received\":{},\"avg_ms\":{:.1},\"min_ms\":{:.1},\"max_ms\":{:.1},\"ms\":{}}}", times.len(), avg, mn, mx, ms())
        }
        Probe::Tcp(h, port) => {
            let ip = match timeout(6000, crate::net::resolve(h)).await {
                Some(Ok(ip)) => ip,
                Some(Err(e)) => return err(e),
                None => return err("DNS timeout"),
            };
            match timeout(6000, crate::net::connect(ip, *port)).await {
                Some(Ok(s)) => {
                    drop(s);
                    format!("{{\"ok\":true,\"ip\":\"{}\",\"ms\":{}}}", ip, ms())
                }
                Some(Err(e)) => err(e),
                None => err("no answer in 6 s"),
            }
        }
        Probe::Js(code) => run_js(code),
        Probe::Http(h) => match timeout(10_000, crate::net::https::request("GET", h, "/", &[], &[], |_| {})).await {
            Some(Ok(r)) => format!("{{\"ok\":true,\"status\":{},\"ms\":{}}}", r.status, ms()),
            Some(Err(e)) => err(e),
            None => err("no answer in 10 s"),
        },
    }
}

/// Run JavaScript in a fresh runtime with no natives: the code cannot
/// reach the engines, files, network or settings. JSON: {ok, value, type,
/// log} or {ok: false, error, log}.
pub fn run_js(code: &str) -> String {
    let mut js = crate::js::Js::new(16 << 20);
    if js.eval(jengine::JS_PROBE, "js_probe.js", 1000).is_err() {
        return err("the JavaScript sandbox did not start");
    }
    match js.eval(&format!("__jsprobe({})", aios_engine::skill::quote(code)), "probe.js", 1000) {
        Ok(t) => t,
        Err(e) => err(e.lines().next().unwrap_or("error")),
    }
}

/// One engine's turn before the model: its probes, then its answer or
/// (None) its facts.
async fn pre_one(id: &str, q: &str, lang: &str) -> (Option<String>, Vec<String>, usize) {
    use crate::sys::model::esc;
    let needs = match with(id, |js| js.eval(&jengine::call("needs", q, lang, "{}", None), "call.js", BUDGET_MS)) {
        Some(Ok(t)) => t,
        _ => "[]".into(),
    };
    let ps = jengine::probes(&needs);
    let mut ctx = String::from("{\"probes\":{");
    for (i, p) in ps.iter().enumerate() {
        let r = run_probe(p).await;
        crate::info!("engines: {} probe {} -> {}", id, p.key(), r.chars().take(160).collect::<String>());
        if i > 0 {
            ctx.push(',');
        }
        ctx.push_str(&format!("{}:{}", esc(&p.key()), r));
    }
    ctx.push_str("}}");
    if let Reply::Text(a) = call(id, "answer", q, lang, &ctx, None) {
        return (Some(a), Vec::new(), ps.len());
    }
    let mut facts = match call(id, "facts", q, lang, &ctx, None) {
        Reply::List(v) => v,
        Reply::Text(t) => alloc::vec![t],
        _ => Vec::new(),
    };
    // what the probes found is a fact too
    if !ps.is_empty() {
        facts.push(format!("measured by AI-OS just now: {}", &ctx[11..ctx.len() - 2]));
    }
    (None, facts, ps.len())
}

/// Before the model: the routed Juhan's engine first, then (capability
/// dispatch: keyword routing misses many questions an engine can answer
/// exactly) the other engines. The first exact answer wins; the facts come
/// from the routed engine. Runs as a task on the UI core; the reply is
/// JSON: {"answer": ..., "engine": id, "probes": n} or {"facts": [...]}.
pub async fn pre(id: String, q: String, lang: String) -> String {
    use crate::sys::model::esc;
    super::kpacks::ensure_loaded();
    let all = ids();
    let mut order: Vec<&str> = Vec::new();
    if has(&id) {
        order.push(&id);
    }
    order.extend(all.iter().map(|n| n.as_str()).filter(|n| *n != id && super::kpacks::engine_usable(n)));
    let mut facts = Vec::new();
    let mut probes = 0;
    for (k, e) in order.iter().enumerate() {
        let (a, f, p) = pre_one(e, &q, &lang).await;
        probes += p;
        if let Some(a) = a {
            return format!("{{\"answer\":{},\"engine\":{},\"probes\":{}}}", esc(&a), esc(e), probes);
        }
        if k == 0 && *e == id {
            facts = f;
        }
    }
    let fs: Vec<String> = facts.iter().take(6).map(|f| esc(f)).collect();
    format!("{{\"facts\":[{}],\"probes\":{}}}", fs.join(","), probes)
}

/// After the model: what is wrong with its answer, if anything.
pub fn check(id: &str, q: &str, answer: &str, lang: &str) -> Option<String> {
    match call(id, "check", q, lang, "{\"probes\":{}}", Some(answer)) {
        Reply::Text(t) => Some(t),
        _ => None,
    }
}

pub fn has(id: &str) -> bool {
    jengine::source(id).is_some()
}
