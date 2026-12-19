//! Tools for the local model. The model runs on the AI cores; networking,
//! files and the desktop belong to the UI core (CPU 0). A tool call is
//! handed over through a one-slot mailbox and executed by `poll()` in the
//! main loop (network tools as async tasks), and the AI core waits for the
//! result. The local model gets no path to tunables or the kernel.

use crate::sys::json::{self, Node};
use crate::sys::sync::IrqLock;
use crate::ui::{Entry, Kind};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

/// Function schemas in the format Qwen is trained on, one per line.
pub const TOOLS: &str = r#"{"type":"function","function":{"name":"web_search","description":"Search the internet (DuckDuckGo). Returns titles, links and snippets. Use it for anything current or anything you are not sure about.","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}}
{"type":"function","function":{"name":"read_web_page","description":"Read the text of a web page.","parameters":{"type":"object","properties":{"url":{"type":"string"}},"required":["url"]}}}
{"type":"function","function":{"name":"get_weather","description":"Current weather and a 3-day forecast for a place.","parameters":{"type":"object","properties":{"place":{"type":"string","description":"city name, e.g. Tallinn"}},"required":["place"]}}}
{"type":"function","function":{"name":"system_info","description":"Live facts about this computer: date and time, CPU, memory, temperature, power, disks, network, AI state.","parameters":{"type":"object","properties":{}}}}
{"type":"function","function":{"name":"open_app","description":"Open an app on the user's desktop, or open a file (give its path) in the matching app.","parameters":{"type":"object","properties":{"app":{"type":"string","enum":["notes","sheets","paint","files","calculator","monitor","browser","learning"]},"path":{"type":"string","description":"optional file to open"}},"required":["app"]}}}
{"type":"function","function":{"name":"list_files","description":"List a folder on the disk ('/' is the root).","parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}}
{"type":"function","function":{"name":"read_file","description":"Read a text file from the disk.","parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}}
{"type":"function","function":{"name":"write_file","description":"Create or replace a text file (the old version is kept in /aios/history).","parameters":{"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}}}
{"type":"function","function":{"name":"make_note","description":"Save a note for the user (shopping list, reminder, idea) and show it in the Notes app. Put the whole note text in text.","parameters":{"type":"object","properties":{"text":{"type":"string"},"name":{"type":"string","description":"optional short file name"}},"required":["text"]}}}
{"type":"function","function":{"name":"remember","description":"Save a lasting fact the user told you about themselves, their preferences or this computer, or a correction of something you got wrong. Write it as one complete sentence.","parameters":{"type":"object","properties":{"fact":{"type":"string"}},"required":["fact"]}}}
{"type":"function","function":{"name":"calculate","description":"Evaluate a math expression exactly, e.g. 17*23, (1200-350)/12, 2^10, sqrt(2), 5 inch to cm, derivative('x^3', 'x'), simplify('2x+3x'), det([[1,2],[3,4]]). Use it for every calculation.","parameters":{"type":"object","properties":{"expression":{"type":"string"}},"required":["expression"]}}}
{"type":"function","function":{"name":"run_skill","description":"Run one of your tested skills (exact and instant). The skills that fit are listed with the question.","parameters":{"type":"object","properties":{"name":{"type":"string"},"args":{"type":"object"}},"required":["name","args"]}}}
{"type":"function","function":{"name":"save_skill","description":"Save a new skill when the user asks you to make one. code is JavaScript defining function run(args, lang, now) that returns the answer as text (args is an object, lang is en or et). tests are at least two JavaScript expressions that must be true, e.g. run({weight: 70, height: 175}, \"en\").includes(\"22.9\"). It is saved only if all tests pass; tell the user the result.","parameters":{"type":"object","properties":{"name":{"type":"string","description":"a-z, 0-9 and _"},"description":{"type":"string"},"keywords":{"type":"string","description":"comma-separated words that questions for it contain"},"params":{"type":"string","description":"the arguments, e.g. {\"weight\": \"kg\", \"height\": \"cm\"}"},"code":{"type":"string"},"tests":{"type":"array","items":{"type":"string"}}},"required":["name","description","code","tests"]}}}
{"type":"function","function":{"name":"system_setting","description":"See or change this computer's hardware settings (CPU power and speed, timers). action list shows every setting with its value and allowed range; action set changes one (bounded by the kernel, logged, undoable). Give a short reason.","parameters":{"type":"object","properties":{"action":{"type":"string","enum":["list","set"]},"key":{"type":"string"},"value":{"type":"string"},"reason":{"type":"string"}},"required":["action"]}}}"#;

/// Short status line for each tool, shown while it runs.
pub fn activity(name: &str) -> &'static str {
    match name {
        "web_search" => "searching the web",
        "read_web_page" => "reading a web page",
        "get_weather" => "checking the weather",
        "system_info" => "checking the system",
        "open_app" => "opening an app",
        "list_files" | "read_file" => "reading files",
        "write_file" => "writing a file",
        "remember" => "remembering",
        "make_note" => "saving a note",
        "system_setting" => "checking system settings",
        "encyclopedia" => "looking it up",
        "calculate" => "calculating",
        "run_skill" | "skill_answer" => "running a skill",
        "save_skill" => "testing a new skill",
        "practice_test" => "testing practice code",
        "juhan_pre" => "checking with the specialist's tools",
        "juhan_check" => "checking the answer",
        "run_js" => "running its program",
        _ => "using a tool",
    }
}

struct Call {
    id: u64,
    name: String,
    args: String,
}

static REQ: IrqLock<Option<Call>> = IrqLock::new(None);
static RES: IrqLock<Option<(u64, String)>> = IrqLock::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);
/// Lines for the chat log, written by the UI core.
static LOG: IrqLock<Vec<String>> = IrqLock::new(Vec::new());
/// The language of the current question, for run_skill ("en"/"et").
static SKILL_LANG: IrqLock<String> = IrqLock::new(String::new());

/// On an AI core: run a tool on the UI core and wait for its result.
/// `stop` is polled so a cancelled request does not hang the leader.
pub fn call(name: &str, args: &str, stop: &dyn Fn() -> bool) -> String {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    *REQ.lock() = Some(Call { id, name: name.into(), args: args.into() });
    let t0 = crate::time::uptime_ms();
    loop {
        {
            let mut r = RES.lock();
            if r.as_ref().map(|x| x.0) == Some(id) {
                return r.take().unwrap().1;
            }
        }
        if stop() || crate::time::uptime_ms() - t0 > 45_000 {
            return format!("error: {} did not finish in time", name);
        }
        core::hint::spin_loop();
    }
}

fn reply(id: u64, s: String) {
    *RES.lock() = Some((id, s));
}

fn post(e: Entry) {
    super::OUTBOX.lock().push(e);
}

/// Append to the local chat log (persisted by the UI core).
pub fn log_chat(line: String) {
    if super::local::QUIET.load(core::sync::atomic::Ordering::Relaxed) {
        return;
    }
    LOG.lock().push(line);
}

/// Main loop (UI core): execute a pending tool call, flush the chat log.
pub fn poll() {
    super::episodes::flush();
    let lines = core::mem::take(&mut *LOG.lock());
    if !lines.is_empty() {
        let vol = super::knowledge::data_vol();
        let path = "/aios/memory/chats.log";
        let mut old = crate::fs::read(vol, path).unwrap_or_default();
        if old.len() > 4 << 20 {
            old.drain(..old.len() - (3 << 20));
        }
        for l in lines {
            old.extend_from_slice(l.as_bytes());
            old.push(b'\n');
        }
        let _ = super::knowledge::write_file(vol, path, &old);
    }
    let Some(c) = REQ.lock().take() else { return };
    crate::info!("llm: tool {} {}", c.name, c.args.chars().take(200).collect::<String>());
    let args = json::parse(&c.args).unwrap_or(Node { v: json::Value::Obj(vec![]), start: 0, end: 0 });
    let s = |k: &str| args.get(k).and_then(|n| n.str()).unwrap_or("").trim().to_string();
    match c.name.as_str() {
        "web_search" => {
            let q = s("query");
            crate::sys::task::spawn("llm-search", async move { reply(c.id, web_search(&q).await) });
        }
        "encyclopedia" => {
            let (q, lang) = (s("query"), s("lang"));
            crate::sys::task::spawn("llm-wiki", async move { reply(c.id, encyclopedia(&q, &lang).await) });
        }
        "read_web_page" => {
            let u = s("url");
            crate::sys::task::spawn("llm-page", async move { reply(c.id, format!("Page text (answer the user's question from it with the concrete details, e.g. ingredients and steps):\n{}", read_page(&u, 3000).await)) });
        }
        "get_weather" => {
            let p = s("place");
            let et = s("lang") == "et";
            // a reflex wants one short sentence (today, or tomorrow)
            let short = match s("short").as_str() {
                "today" => Some(false),
                "tomorrow" => Some(true),
                _ => None,
            };
            crate::sys::task::spawn("llm-weather", async move { reply(c.id, weather(&p, et, short).await) });
        }
        "system_info" => reply(c.id, system_info()),
        // tier 2 (chat, before the model): a skill's answer, or the skills
        // that fit as hints
        "skill_answer" => {
            let (q, lang) = (s("q"), s("lang"));
            *SKILL_LANG.lock() = lang.clone();
            let out = match super::skills::answer(&q, &lang) {
                Some((name, a)) => format!("{{\"skill\":{},\"answer\":{}}}", crate::sys::model::esc(&name), crate::sys::model::esc(&a)),
                None => {
                    let h: Vec<String> = super::skills::hints(&q).iter().map(|x| crate::sys::model::esc(x)).collect();
                    format!("{{\"hints\":[{}]}}", h.join(","))
                }
            };
            reply(c.id, out)
        }
        // learning skills at idle (local.rs): the candidate, the result
        "skill_candidate" => reply(c.id, super::skills::candidate()),
        // a Juhan's engine before the model (probes, answer or facts) and
        // its check of the model's answer
        "juhan_pre" => {
            let (id, q, lang) = (s("juhan"), s("q"), s("lang"));
            crate::sys::task::spawn("juhan-pre", async move { reply(c.id, super::jengines::pre(id, q, lang).await) });
        }
        "juhan_check" => {
            let r = super::jengines::check(&s("juhan"), &s("q"), &s("answer"), &s("lang")).unwrap_or_default();
            reply(c.id, r)
        }
        // a knowledge package recipe of method "program": the model's
        // program, in a fresh sandbox with no natives (1 s, 16 MB)
        "run_js" => {
            let r = super::jengines::run_js(&s("code"));
            reply(c.id, r)
        }
        // phase F: a practice solution against its task's hidden tests
        "practice_test" => {
            let out = match super::practice::task(&s("task")) {
                Some(t) => {
                    let v = super::practice::test(&t, &s("code"));
                    if v.ok() {
                        format!("pass {}/{}", v.passed, v.total)
                    } else {
                        format!("fail {}/{}: {}", v.passed, v.total, v.failure.unwrap_or_default())
                    }
                }
                None => "fail: no such task".into(),
            };
            reply(c.id, out)
        }
        "skill_learn" => {
            let shape = s("shape");
            let ex: Vec<(String, String)> = args
                .get("examples")
                .map(|e| e.arr().iter().filter_map(|x| Some((x.get("q")?.str()?.to_string(), x.get("a")?.str()?.to_string()))).collect())
                .unwrap_or_default();
            let code = args.get("code").and_then(|n| n.str()).unwrap_or("").to_string();
            let out = match super::skills::learn(&code, &ex, &shape) {
                Ok(m) => {
                    post(Entry::new(Kind::Ai, "Juku learned a skill", vec![m.clone(), format!("from questions like \"{}\"; it now answers them without the language model ('skills' lists them, 'skills archive NAME' removes one)", shape)]));
                    m
                }
                Err(e) => format!("error: {}", e),
            };
            crate::info!("skills: learning \"{}\": {}", shape, out);
            super::skills::attempted(&shape, &out);
            reply(c.id, out)
        }
        "run_skill" => {
            let raw = args.get("args").map(|a| a.raw(&c.args).to_string()).unwrap_or_else(|| "{}".into());
            let lang = SKILL_LANG.lock().clone();
            reply(c.id, super::skills::run(&s("name"), &raw, if lang.is_empty() { "en" } else { &lang }))
        }
        "save_skill" => {
            let tests: Vec<String> = args.get("tests").map(|t| t.arr().iter().filter_map(|x| x.str().map(String::from)).collect()).unwrap_or_default();
            let code = super::skills::assemble(&s("name"), &s("description"), &s("keywords"), &s("params"), &tests, args.get("code").and_then(|n| n.str()).unwrap_or(""));
            crate::info!("skills: save_skill asked for:\n{}", code.chars().take(3000).collect::<String>());
            let out = match super::skills::save(&code, &format!("Juku, asked in chat on {}", now_text().unwrap_or_default())) {
                Ok(m) => {
                    post(Entry::new(Kind::Ai, "Juku made a skill", vec![m.clone(), "'skills' lists the skills; 'skills archive NAME' removes one".into()]));
                    m
                }
                Err(e) => format!("error: the skill was NOT saved: {}", e),
            };
            crate::info!("skills: save_skill: {}", out);
            reply(c.id, out)
        }
        "calculate" => {
            // the native calculator first (instant); math.js for the rest
            let raw = s("expression");
            let e = raw.replace(['x', '×'], "*").replace('÷', "/").replace(',', ".");
            reply(c.id, match crate::ui::apps::calc::eval(&e, 0.0) {
                Ok(v) => format!("{} = {}", e, crate::ui::apps::calc::fmt_num(v)),
                Err(m) => match super::compute::evaluate(&raw.replace('×', "*").replace('÷', "/")) {
                    Ok(v) => format!("{} = {}", raw, v),
                    Err(m2) => format!("error: {} ({})", m2, m),
                },
            })
        }
        "open_app" => {
            let app = s("app");
            let out = if app == "learning" {
                crate::ui::desk::request(crate::ui::desk::DeskReq::OpenApp(crate::ui::desk::AppId::Learning));
                "learning is open".into()
            } else {
                let n = json::parse(&format!("{{\"app\":{},\"path\":{}}}", crate::sys::model::esc(&app), crate::sys::model::esc(&s("path")))).unwrap();
                super::tools::run_tool("open_app", &n).0
            };
            reply(c.id, out)
        }
        "list_files" | "read_file" => {
            let (mut out, _, _) = super::tools::run_tool(&c.name, &args);
            if out.len() > 8000 {
                let mut cut = 8000;
                while !out.is_char_boundary(cut) {
                    cut -= 1;
                }
                out.truncate(cut);
                out.push_str("\n[truncated]");
            }
            reply(c.id, out)
        }
        "write_file" => {
            let n = json::parse(&format!("{{\"path\":{},\"content\":{},\"create_folders\":true}}", crate::sys::model::esc(&s("path")), crate::sys::model::esc(args.get("content").and_then(|n| n.str()).unwrap_or("")))).unwrap();
            let (out, err, card) = super::tools::run_tool("write_file", &n);
            if let Some(mut e) = card {
                e.title = "Juku wrote a file".into();
                post(e);
            }
            reply(c.id, if err { format!("error: {}", out) } else { out })
        }
        "make_note" => {
            let text = args.get("text").and_then(|n| n.str()).unwrap_or("").trim().to_string();
            if text.is_empty() {
                reply(c.id, "error: the note text is empty; put the note in text".into());
                return;
            }
            let base: String = {
                let n = s("name");
                let src = if n.is_empty() { text.clone() } else { n };
                let w: String = src.split_whitespace().take(4).collect::<Vec<_>>().join("_");
                w.chars().filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-').take(40).collect()
            };
            let base = if base.is_empty() { "note".to_string() } else { base.trim_end_matches(".txt").to_string() };
            let path = format!("/notes/{}.txt", base);
            let vol = 0;
            match crate::fs::write_versioned(vol, &path, format!("{}\n", text).as_bytes(), true) {
                Ok(_) => {
                    crate::ui::desk::request(crate::ui::desk::DeskReq::FilesChanged);
                    crate::ui::desk::request(crate::ui::desk::DeskReq::OpenEditor { vol, path: Some(path.clone()), text: format!("{}\n", text) });
                    post(Entry::new(Kind::Ai, "Juku saved a note", vec![path.clone(), text.chars().take(120).collect()]));
                    reply(c.id, format!("saved {} and opened it in Notes", path))
                }
                Err(e) => reply(c.id, format!("error: {}", e)),
            }
        }
        "remember" => {
            let f = s("fact");
            if let Some(place) = aios_engine::reflex::home_place(&f) {
                crate::sys::config::set("home_city", &place);
                crate::info!("llm: home place is now {}", place);
            }
            let out = match super::knowledge::propose(&f) {
                Ok(id) => {
                    post(Entry::new(Kind::Ai, "memory", vec![format!("noted #{}: {}", id, f), format!("unconfirmed: used in answers, learned only after 'facts ok {}' ('forget {}' drops it)", id, id)]));
                    format!("saved as fact #{} (the user can confirm it)", id)
                }
                Err(e) => format!("error: {}", e),
            };
            reply(c.id, out)
        }
        "system_setting" => {
            let out = system_setting(&s("action"), &s("key"), &s("value"), &s("reason"));
            reply(c.id, out)
        }
        other => reply(c.id, format!("error: unknown tool {}", other)),
    }
}

// ---------------------------------------------------------------- tools

fn pct_decode(s: &str) -> String {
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
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn pct_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else if b == b' ' {
            o.push('+');
        } else {
            o.push_str(&format!("%{:02X}", b));
        }
    }
    o
}

fn strip_tags(s: &str) -> String {
    let mut o = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => o.push(c),
            _ => {}
        }
    }
    let o = o.replace("&amp;", "&").replace("&quot;", "\"").replace("&#x27;", "'").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ");
    o.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// DuckDuckGo's lite page: `result-link` anchors and `result-snippet` cells.
pub fn parse_ddg_lite(html: &str, max: usize) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut rest = html;
    while out.len() < max {
        let Some(i) = rest.find("class='result-link'") else { break };
        let head = &rest[..i];
        let href = head.rfind("href=\"").map(|h| &head[h + 6..]).and_then(|h| h.split('"').next()).unwrap_or("");
        let url = match href.find("uddg=") {
            Some(u) => pct_decode(href[u + 5..].split('&').next().unwrap_or("")),
            None => href.trim_start_matches("//").to_string(),
        };
        let after = &rest[i..];
        let title = after.find('>').map(|a| &after[a + 1..]).and_then(|t| t.split("</a>").next()).map(strip_tags).unwrap_or_default();
        let snippet = after
            .find("result-snippet")
            .map(|sn| &after[sn..])
            .and_then(|sn| sn.find('>').map(|a| &sn[a + 1..]))
            .and_then(|sn| sn.split("</td>").next())
            .map(strip_tags)
            .unwrap_or_default();
        if !url.contains("duckduckgo.com/y.js") && !title.is_empty() {
            out.push((title, url, snippet));
        }
        rest = &after[19..];
    }
    out
}

async fn web_search(q: &str) -> String {
    if q.is_empty() {
        return "error: empty query".into();
    }
    if !crate::net::is_up() {
        return "error: no network connection".into();
    }
    let Some(url) = crate::net::web::Url::parse(&format!("https://lite.duckduckgo.com/lite/?q={}", pct_encode(q))) else { return "error: bad query".into() };
    match crate::net::web::get(&url).await {
        Ok(p) => {
            let html = String::from_utf8_lossy(&p.body);
            let r = parse_ddg_lite(&html, 6);
            if r.is_empty() {
                return format!("no results (HTTP {})", p.status);
            }
            let mut s = String::new();
            for (i, (t, u, sn)) in r.iter().enumerate() {
                s.push_str(&format!("{}. {}\n   {}\n   {}\n", i + 1, t, u, sn));
            }
            s
        }
        Err(e) => format!("error: {}", e),
    }
}

/// The introduction of the best-matching Wikipedia article: Estonian
/// Wikipedia first for Estonian questions, then English. Empty when
/// nothing matches (the model then answers without it).
async fn encyclopedia(q: &str, lang: &str) -> String {
    if q.is_empty() || !crate::net::is_up() {
        return String::new();
    }
    // the article's title must contain every search word (first 4 letters),
    // so an unrelated full-text hit is never presented as the answer
    let fits = |query: &str, title: &str| {
        let t = title.to_lowercase();
        query.split(' ').all(|w| t.contains(w.to_lowercase().chars().take(4).collect::<String>().as_str()))
    };
    // Estonian case endings ("Tartu ülikoolist" -> "Tartu ülikooli")
    let stripped: String = q
        .split(' ')
        .map(|w| {
            for e in ["sse", "st", "lt", "ga", "ks", "le", "ni", "na", "ta"] {
                if w.chars().count() > 5 && w.ends_with(e) {
                    return &w[..w.len() - e.len()];
                }
            }
            w
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut queries = vec![q.to_string()];
    if stripped != q {
        queries.push(stripped);
    }
    // only the names, if a stray word kept the others from matching
    let names = q.split(' ').filter(|w| w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)).collect::<Vec<_>>().join(" ");
    if !names.is_empty() && !queries.contains(&names) {
        queries.push(names);
    }
    let langs: &[&str] = if lang == "et" { &["et", "en"] } else { &["en"] };
    for l in langs {
        for query in &queries {
            let url = format!(
                "https://{}.wikipedia.org/w/api.php?action=query&format=json&generator=search&gsrsearch={}&gsrlimit=3&prop=extracts&exintro=1&explaintext=1&exchars=1200&exlimit=3&redirects=1",
                l,
                pct_encode(query)
            );
            let Ok((_, n)) = get_json(&url).await else { continue };
            let Some(pages) = n.get("query").and_then(|q| q.get("pages")) else { continue };
            // the search order is in "index"
            let mut hits: Vec<(f64, &str, &str)> = pages
                .obj()
                .iter()
                .map(|(_, pg)| (pg.get("index").and_then(|i| i.num()).unwrap_or(9.0), pg.get("title").and_then(|t| t.str()).unwrap_or(""), pg.get("extract").and_then(|t| t.str()).unwrap_or("").trim()))
                .collect();
            hits.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(core::cmp::Ordering::Equal));
            for (_, title, text) in hits {
                if fits(query, title) && text.len() > 40 && !text.contains("may refer to") && !text.contains("võib tähendada") {
                    crate::info!("llm: encyclopedia: {} ({}.wikipedia, query \"{}\")", title, l, query);
                    return format!("Wikipedia ({}), \"{}\": {}", l, title, text);
                }
            }
        }
    }
    crate::info!("llm: encyclopedia: nothing that matches \"{}\"", q);
    String::new()
}

async fn read_page(raw: &str, max: usize) -> String {
    let Some(url) = crate::net::web::Url::parse(raw).or_else(|| crate::net::web::Url::parse(&format!("https://{}", raw))) else {
        return format!("error: not a URL: {}", raw);
    };
    match crate::net::web::get(&url).await {
        Ok(p) => {
            let text = String::from_utf8_lossy(&p.body).into_owned();
            let mut t = crate::web::html::parse(&text).text();
            if t.len() > max {
                let mut cut = max;
                while !t.is_char_boundary(cut) {
                    cut -= 1;
                }
                t.truncate(cut);
                t.push_str("\n[truncated]");
            }
            format!("{} (HTTP {})\n{}", p.url.to_string(), p.status, t)
        }
        Err(e) => format!("error: {}", e),
    }
}

fn wmo(code: i64) -> &'static str {
    match code {
        0 => "clear sky",
        1 => "mainly clear",
        2 => "partly cloudy",
        3 => "overcast",
        45 | 48 => "fog",
        51 | 53 | 55 => "drizzle",
        56 | 57 => "freezing drizzle",
        61 | 63 | 65 => "rain",
        66 | 67 => "freezing rain",
        71 | 73 | 75 | 77 => "snow",
        80..=82 => "rain showers",
        85 | 86 => "snow showers",
        95..=99 => "thunderstorm",
        _ => "unknown",
    }
}

async fn get_json(url: &str) -> Result<(String, Node), String> {
    let u = crate::net::web::Url::parse(url).ok_or("bad url")?;
    let p = crate::net::web::get(&u).await?;
    let t = String::from_utf8_lossy(&p.body).into_owned();
    let n = json::parse(&t).map_err(|_| format!("unreadable reply (HTTP {})", p.status))?;
    Ok((t, n))
}

async fn weather(place: &str, et: bool, short: Option<bool>) -> String {
    if !crate::net::is_up() {
        return if et { "Võrguühendust pole, ilma ei saa vaadata.".into() } else { "error: no network connection".into() };
    }
    let home_city = crate::sys::config::get("home_city").filter(|v| !v.is_empty()).unwrap_or_else(|| "Tallinn".into());
    let place = if place.is_empty() { home_city.as_str() } else { place };
    // the model may write a place in a grammatical case ("Tartus" = in
    // Tartu): also try the stem without common Estonian case endings
    let mut forms: Vec<String> = vec![place.to_string()];
    for suf in ["sse", "st", "lt", "le", "ni", "ga", "s", "l"] {
        if place.chars().count() > suf.len() + 3 && place.ends_with(suf) {
            forms.push(place[..place.len() - suf.len()].to_string());
            break;
        }
    }
    let home = crate::sys::config::get("home_country").unwrap_or_default();
    let mut best: Option<(f64, Node)> = None;
    for (fi, f) in forms.iter().enumerate() {
        let Ok((_, g)) = get_json(&format!("https://geocoding-api.open-meteo.com/v1/search?name={}&count=10&language=en", pct_encode(f))).await else { continue };
        for n in g.get("results").map(|r| r.arr().to_vec()).unwrap_or_default() {
            let name = n.get("name").and_then(|v| v.str()).unwrap_or("");
            let country = n.get("country").and_then(|v| v.str()).unwrap_or("");
            let pop = n.get("population").and_then(|p| p.num()).unwrap_or(0.0);
            // exact name and the user's own country count most; size breaks ties
            let score = if name.eq_ignore_ascii_case(f) { 4.0 } else { 0.0 } + if !home.is_empty() && country.eq_ignore_ascii_case(&home) { 3.0 } else { 0.0 } - fi as f64 * 0.5 + ((pop as u64).max(1).ilog10() as f64) * 0.1;
            if best.as_ref().map(|b| score > b.0).unwrap_or(true) {
                best = Some((score, n));
            }
        }
    }
    let Some((_, r)) = best else { return if et { format!("Kohta nimega {} ei leidnud.", place) } else { format!("no place called {}", place) } };
    let r = &r;
    let (lat, lon) = (r.get("latitude").and_then(|n| n.num()).unwrap_or(0.0), r.get("longitude").and_then(|n| n.num()).unwrap_or(0.0));
    let name = format!("{}, {}", r.get("name").and_then(|n| n.str()).unwrap_or(place), r.get("country").and_then(|n| n.str()).unwrap_or(""));
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.3}&longitude={:.3}&current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m,relative_humidity_2m&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum&timezone=auto&forecast_days=3",
        lat, lon
    );
    let (_, w) = match get_json(&url).await {
        Ok(w) => w,
        Err(e) => return format!("error: {}", e),
    };
    let cur = |k: &str| w.path(&format!("current.{}", k)).and_then(|n| n.num()).unwrap_or(f64::NAN);
    let cond = |c: f64| if et { wmo_et(c as i64) } else { wmo(c as i64) };
    let name = if et { name.replace("Estonia", "Eesti") } else { name };
    let d = |k: &str| w.path(&format!("daily.{}", k)).map(|n| n.arr().to_vec()).unwrap_or_default();
    let (days, codes, hi, lo, pr) = (d("time"), d("weather_code"), d("temperature_2m_max"), d("temperature_2m_min"), d("precipitation_sum"));
    let day = |i: usize| -> (f64, f64, f64, f64) {
        let g = |v: &Vec<Node>, dflt: f64| v.get(i).and_then(|n| n.num()).unwrap_or(dflt);
        (g(&codes, -1.0), g(&lo, f64::NAN), g(&hi, f64::NAN), g(&pr, 0.0))
    };
    if let Some(tomorrow) = short {
        let short_name = name.split(',').next().unwrap_or(&name).trim().to_string();
        if tomorrow && days.len() > 1 {
            let (c, l, h, p) = day(1);
            return if et {
                format!("Homme {}: {}, {:.0}..{:.0} °C, sademeid {:.1} mm.", short_name, cond(c), l, h, p)
            } else {
                format!("Tomorrow in {}: {}, {:.0} to {:.0} °C, precipitation {:.1} mm.", short_name, cond(c), l, h, p)
            };
        }
        let (c, l, h, _) = day(0);
        return if et {
            format!("{} praegu: {:.0} °C (tundub {:.0} °C), {}, tuul {:.0} km/h. Täna {:.0}..{:.0} °C.", short_name, cur("temperature_2m"), cur("apparent_temperature"), cond(cur("weather_code")), cur("wind_speed_10m"), l, h)
        } else {
            format!("{} now: {:.0} °C (feels like {:.0} °C), {}, wind {:.0} km/h. Today {:.0} to {:.0} °C, {}.", short_name, cur("temperature_2m"), cur("apparent_temperature"), cond(cur("weather_code")), cur("wind_speed_10m"), l, h, cond(c))
        };
    }
    let mut s = format!(
        "{} now ({}): {:.0} °C (feels {:.0} °C), {}, wind {:.0} km/h, humidity {:.0}%\n",
        name,
        w.path("current.time").and_then(|n| n.str()).unwrap_or(""),
        cur("temperature_2m"),
        cur("apparent_temperature"),
        cond(cur("weather_code")),
        cur("wind_speed_10m"),
        cur("relative_humidity_2m")
    );
    for i in 0..days.len() {
        let (c, l, h, p) = day(i);
        s.push_str(&format!("{}: {}, {:.0}..{:.0} °C, precipitation {:.1} mm\n", days[i].str().unwrap_or(""), cond(c), l, h, p));
    }
    s.push_str("(source: open-meteo.com)");
    s
}

fn wmo_et(code: i64) -> &'static str {
    match code {
        0 => "selge",
        1 => "peamiselt selge",
        2 => "vahelduv pilvisus",
        3 => "pilves",
        45 | 48 => "udu",
        51 | 53 | 55 => "uduvihm",
        56 | 57 => "jäätuv uduvihm",
        61 | 63 | 65 => "vihm",
        66 | 67 => "jäätuv vihm",
        71 | 73 | 75 | 77 => "lumesadu",
        80..=82 => "vihmahood",
        85 | 86 => "lumehood",
        95..=99 => "äike",
        _ => "teadmata",
    }
}

pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const DAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];

/// "Saturday 6 December 2026, 10:42 (EET)", or None before the clock is set.
/// (weekday index into DAYS, day, month index 0-11, year, hour, minute)
/// Earlier exchanges from the chat log that share the most words with
/// `query` (user question and the answer that followed), newest first among
/// equals; at most `k`.
pub fn recall(query: &str, k: usize) -> Vec<(String, String, String)> {
    let vol = super::knowledge::data_vol();
    let t = crate::fs::read(vol, "/aios/memory/chats.log").map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let words = |s: &str| -> Vec<String> {
        let mut w: Vec<String> = s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 3).map(|w| w.to_lowercase()).collect();
        w.sort();
        w.dedup();
        w
    };
    let stop = ["earlier", "yesterday", "remember", "what", "when", "which", "about", "mäletad", "eile", "varem", "küsisin", "rääkisime", "ütlesin"];
    let qw: Vec<String> = words(query).into_iter().filter(|w| !stop.contains(&w.as_str())).collect();
    let lines: Vec<&str> = t.lines().collect();
    let mut hits: Vec<(usize, usize)> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let p: Vec<&str> = l.splitn(3, '\t').collect();
        if p.len() < 3 || p[1] != "user" {
            continue;
        }
        let a = lines.get(i + 1).map(|n| n.splitn(3, '\t').collect::<Vec<_>>()).unwrap_or_default();
        let ans = if a.len() >= 3 && a[1] == "assistant" { a[2] } else { "" };
        let w = words(&format!("{} {}", p[2], ans));
        let shared = qw.iter().filter(|x| w.contains(x)).count();
        if shared > 0 {
            hits.push((shared, i));
        }
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    // the question just asked is the newest line: skip it
    hits.into_iter()
        .filter(|(_, i)| *i + 1 < lines.len())
        .take(k)
        .map(|(_, i)| {
            let p: Vec<&str> = lines[i].splitn(3, '\t').collect();
            let a: Vec<&str> = lines.get(i + 1).map(|n| n.splitn(3, '\t').collect()).unwrap_or_default();
            let ans = if a.len() >= 3 { a[2].split('\t').next().unwrap_or("").chars().take(300).collect() } else { String::new() };
            (p[0].to_string(), p[2].chars().take(200).collect(), ans)
        })
        .collect()
}

pub fn now_parts() -> Option<(usize, u32, usize, i64, u32, u32)> {
    if crate::time::wall_now() < 1_600_000_000 {
        return None;
    }
    let t = crate::time::local_now();
    let (y, mo, d, h, mi, _) = crate::time::civil(t);
    Some((((t / 86400) % 7) as usize, d, (mo as usize).saturating_sub(1).min(11), y, h, mi))
}

pub fn now_text() -> Option<String> {
    let w = crate::time::wall_now();
    if w < 1_600_000_000 {
        return None;
    }
    let t = crate::time::local_now();
    let (y, mo, d, h, mi, _) = crate::time::civil(t);
    Some(format!("{} {} {} {}, {:02}:{:02} ({})", DAYS[((t / 86400) % 7) as usize], d, MONTHS[(mo as usize).saturating_sub(1).min(11)], y, h, mi, crate::time::zone_label()))
}

pub fn system_info() -> String {
    let m = crate::hw::machine();
    let tl = crate::sys::telemetry::last();
    let p = crate::mm::regions::PHYS.lock();
    let (free, total) = (p.free_bytes, p.total_bytes);
    drop(p);
    let mut v = vec![
        format!("date and time: {}", now_text().unwrap_or_else(|| "unknown (clock not set yet)".into())),
        format!("uptime: {} min", crate::time::uptime_ms() / 60_000),
        format!("computer: {}", m.product()),
        format!("CPU: {} ({} cores, {}-{} MHz), load {}%, {} MHz now", m.cpu.brand.trim(), m.cores(), m.cpu.base_mhz, m.cpu.max_mhz, tl.load_pct, tl.eff_mhz),
        format!("memory: {} MB total, {} MB free", total >> 20, free >> 20),
    ];
    if let Some(t) = tl.temp_c {
        v.push(format!("CPU temperature: {} °C", t));
    }
    if let Some(w) = tl.pkg_watts_x10 {
        v.push(format!("CPU power: {}.{} W", w / 10, w % 10));
    }
    for (vol, label, mb, free) in crate::fs::usage().iter().take(4) {
        v.push(format!("disk volume {}: {} ({} MB, {} MB free)", vol, label, mb, free));
    }
    v.push(format!("network: {}", crate::net::status()));
    let st = super::local::status();
    if let Some(md) = &st.model {
        v.push(format!("local AI: {} on {} cores, {:.1} tok/s", md.name, st.cores, st.gen_tps));
    }
    v.push("operating system: AI-OS (written from scratch in Rust, no Linux)".into());
    v.join("\n")
}

/// The `system_setting` tool: the kernel's tunables, read or changed through
/// `tune::apply` (bounds, risk, journal). One-way settings stay with the user.
pub fn system_setting(action: &str, key: &str, value: &str, reason: &str) -> String {
    use crate::sys::tune;
    if action != "set" {
        let mut v = Vec::new();
        for t in tune::TUNABLES.iter() {
            let cur = (t.get)().map(|x| tune::fmt_value(t, x)).unwrap_or_else(|| "not available".into());
            let range = if t.choices.is_empty() { format!("{}..{}", t.min, t.max) } else { t.choices.join("/") };
            let note = if t.risk == tune::Risk::OneWay { ", needs the user" } else { "" };
            v.push(format!("{} = {} ({}; {}{})", t.key, cur, range, t.desc, note));
        }
        return v.join("\n");
    }
    let Some(t) = tune::find(key.trim()) else { return format!("error: no setting named '{}' (use action list)", key) };
    let Some(n) = tune::parse_value(t, value.trim()) else { return format!("error: '{}' is not a valid value for {}", value, t.key) };
    let why = if reason.trim().is_empty() { "Juku" } else { reason.trim() };
    match tune::apply(t.key, n, "ai", why) {
        Ok(from) => {
            let old = from.map(|f| tune::fmt_value(t, f)).unwrap_or_else(|| "-".into());
            post(Entry::new(Kind::Good, &format!("Juku changed {}: {} -> {}", t.key, old, tune::fmt_value(t, n)), vec![why.to_string(), "'journal' lists every change; 'tune <key> <value>' sets it back".into()]));
            format!("ok: {} changed from {} to {}", t.key, old, tune::fmt_value(t, n))
        }
        Err(e) => format!("error: {}", e),
    }
}
