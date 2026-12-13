//! Juhan engines: each specialist's deterministic toolkit (a JavaScript
//! module with its tables, `data/juhans/engines/<id>.js`), run by AI-OS in
//! a QuickJS runtime of its own with no natives. The module may define:
//!
//! * `needs(q, lang)` -> probe requests that only the kernel can do
//!   ("net", "sys", "dns:HOST", "ping:HOST", "tcp:HOST:PORT", "http:HOST");
//!   at most [`MAX_PROBES`], validated here ([`probes`]).
//! * `answer(q, lang, ctx)` -> the full answer, or null: the request is
//!   answered without the language model.
//! * `facts(q, lang, ctx)` -> exact facts for the model's prompt.
//! * `check(q, answer, lang, ctx)` -> null, or what is wrong with the
//!   model's answer (one repair round follows).
//!
//! `ctx` is `{probes: {request: result}}`. A header line `// uses: mathjs`
//! loads math.js first, `// data: NAME` a table of [`TABLES`]; `// test:` lines are the module's tests.
use crate::skill::quote;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const ENGINES: &[(&str, &str)] = &[
    ("math", include_str!("../data/juhans/engines/math.js")),
    ("net", include_str!("../data/juhans/engines/net.js")),
    ("hw", include_str!("../data/juhans/engines/hw.js")),
    ("et", include_str!("../data/juhans/engines/et.js")),
    ("web", include_str!("../data/juhans/engines/web.js")),
    ("rust", include_str!("../data/juhans/engines/rust.js")),
    ("aios", include_str!("../data/juhans/engines/aios.js")),
];

/// The "js:CODE" probe's runner (`__jsprobe(code)`): AI-OS evaluates it in
/// a fresh runtime for every probe, so the code cannot touch an engine.
pub const JS_PROBE: &str = include_str!("../data/juhans/js_probe.js");
/// The longest code a "js:" probe may run.
pub const JS_PROBE_MAX: usize = 2000;

/// Tables an engine loads with `// data: NAME` (as the string TABLE_NAME).
pub const TABLES: &[(&str, &str)] = &[
    ("et_forms", include_str!("../data/juhans/tables/et_forms.txt")),
    ("aios_commands", include_str!("../data/juhans/tables/aios_commands.txt")),
];

/// The script that defines the tables `src` asks for.
pub fn tables_script(src: &str) -> String {
    let mut out = String::new();
    for name in src.lines().filter_map(|l| l.strip_prefix("// data: ")).map(str::trim) {
        if let Some((_, t)) = TABLES.iter().find(|(n, _)| *n == name) {
            out.push_str(&format!("var TABLE_{} = {};\n", name, quote(t)));
        }
    }
    out
}

/// Probe requests honoured per question.
pub const MAX_PROBES: usize = 6;

/// Defined before every engine: the call wrapper and the tests' helper.
pub const HELPERS: &str = r#"var eq = function (a, b) { return JSON.stringify(a) === JSON.stringify(b); };
function __call(f, a, b, c, d) {
  var fn = globalThis[f];
  if (typeof fn !== "function") return null;
  try { var r = fn(a, b, c, d); return r === undefined ? null : r; } catch (e) { return { error: String(e) }; }
}
"#;

/// For the engines' tests only: `run(q, lang)` = needs(), the "js:" probes
/// (here in the engine's own runtime: test code is trusted), answer().
pub const TEST_HELPERS: &str = r#"function run(q, lang) {
  var p = {}, n = typeof needs === "function" ? needs(q, lang) : [];
  for (var i = 0; i < n.length; i++) if (n[i].slice(0, 3) === "js:") p[n[i]] = JSON.parse(__jsprobe(n[i].slice(3)));
  return answer(q, lang, { probes: p });
}
"#;

pub fn source(id: &str) -> Option<&'static str> {
    ENGINES.iter().find(|(n, _)| *n == id).map(|(_, s)| *s)
}

pub fn uses_mathjs(src: &str) -> bool {
    src.lines().any(|l| l.trim() == "// uses: mathjs")
}

pub fn tests(src: &str) -> Vec<String> {
    src.lines().filter_map(|l| l.strip_prefix("// test: ")).map(String::from).collect()
}

/// The expression that calls `func` and gives its result as JSON text.
pub fn call(func: &str, q: &str, lang: &str, ctx_json: &str, answer: Option<&str>) -> String {
    match answer {
        Some(a) => format!("JSON.stringify(__call({}, {}, {}, {}, {}))", quote(func), quote(q), quote(a), quote(lang), ctx_json),
        None => format!("JSON.stringify(__call({}, {}, {}, {}))", quote(func), quote(q), quote(lang), ctx_json),
    }
}

/// The expression that runs an engine's tests: a JSON array of `true` or
/// the failing test's text.
pub fn test_script(src: &str) -> String {
    let ts: Vec<String> = tests(src).iter().map(|t| quote(t)).collect();
    format!(
        "{}\n{}\n(function () {{ var T = [{}], r = []; for (var i = 0; i < T.length; i++) {{ try {{ r.push((0, eval)(T[i]) === true ? true : T[i]); }} catch (e) {{ r.push(T[i] + ' threw ' + e); }} }} return JSON.stringify(r); }})()",
        JS_PROBE,
        TEST_HELPERS,
        ts.join(", ")
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum Probe {
    /// this computer's network: link, address, gateway, DNS
    Net,
    /// system_info: CPU, memory, temperature, power
    Sys,
    Dns(String),
    /// "gw": the gateway
    Ping(String),
    Tcp(String, u16),
    /// HTTPS GET / of a host: the status
    Http(String),
    /// JavaScript to run in a fresh sandbox (the web Juhan)
    Js(String),
}

impl Probe {
    pub fn key(&self) -> String {
        match self {
            Probe::Net => "net".into(),
            Probe::Sys => "sys".into(),
            Probe::Dns(h) => format!("dns:{}", h),
            Probe::Ping(h) => format!("ping:{}", h),
            Probe::Tcp(h, p) => format!("tcp:{}:{}", h, p),
            Probe::Http(h) => format!("http:{}", h),
            Probe::Js(c) => format!("js:{}", c),
        }
    }
}

/// A host name or IPv4 address an engine may probe: letters, digits, dots
/// and hyphens only, at most 253 characters, with a dot (no "localhost"
/// tricks: the special name "gw" is the gateway).
pub fn valid_host(h: &str) -> bool {
    h == "gw" || (!h.is_empty() && h.len() <= 253 && h.contains('.') && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') && !h.starts_with('-') && !h.starts_with('.'))
}

/// The probe requests of `needs()` (a JSON array of strings): the valid
/// ones, without repeats, at most [`MAX_PROBES`].
pub fn probes(needs_json: &str) -> Vec<Probe> {
    let Some(j) = crate::json::parse(needs_json) else { return Vec::new() };
    let mut out: Vec<Probe> = Vec::new();
    for x in j.arr() {
        let Some(s) = x.s() else { continue };
        let p = match s.split_once(':') {
            None if s == "net" => Some(Probe::Net),
            None if s == "sys" => Some(Probe::Sys),
            Some(("dns", h)) if valid_host(h) && h != "gw" => Some(Probe::Dns(h.to_ascii_lowercase())),
            Some(("ping", h)) if valid_host(h) => Some(Probe::Ping(h.to_ascii_lowercase())),
            Some(("http", h)) if valid_host(h) && h != "gw" => Some(Probe::Http(h.to_ascii_lowercase())),
            Some(("js", c)) if !c.trim().is_empty() && c.len() <= JS_PROBE_MAX => Some(Probe::Js(c.to_string())),
            Some(("tcp", r)) => r.rsplit_once(':').and_then(|(h, p)| (valid_host(h) && h != "gw").then(|| p.parse::<u16>().ok().filter(|&p| p > 0).map(|p| Probe::Tcp(h.to_ascii_lowercase(), p))).flatten()),
            _ => None,
        };
        if let Some(p) = p {
            if !out.contains(&p) && out.len() < MAX_PROBES {
                out.push(p);
            }
        }
    }
    out
}

/// What `answer`/`facts`/`check` returned (the JSON text of the call).
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    None,
    Text(String),
    List(Vec<String>),
    Error(String),
}

pub fn reply(json_text: &str) -> Reply {
    match crate::json::parse(json_text) {
        Some(crate::json::J::S(s)) if !s.trim().is_empty() => Reply::Text(s),
        Some(crate::json::J::A(v)) => Reply::List(v.iter().filter_map(|x| x.s().map(|s| s.to_string())).filter(|s| !s.trim().is_empty()).collect()),
        Some(o @ crate::json::J::O(_)) => match o.get("error").s() {
            Some(e) => Reply::Error(e.to_string()),
            None => Reply::None,
        },
        _ => Reply::None,
    }
}
