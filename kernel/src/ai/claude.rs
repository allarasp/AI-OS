//! Claude as the OS control plane: Messages API + tool use.
//!
//! The model gets the self-model and a small set of tools that map 1:1 onto
//! the kernel's safety contract: it can observe anything, but it can only
//! act through bounded, journaled tunables and transactional experiments.

use crate::sys::json::{self, Node};
use crate::sys::model::esc;
use crate::sys::{bench, optimize, telemetry, tune};
use crate::ui::{Entry, Kind};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

pub const HOST: &str = "api.anthropic.com";

const SYSTEM: &str = "You are the AI control plane of AI-OS, an operating system written from scratch in Rust that runs directly on this PC's hardware (no Linux, no Windows underneath). You are part of the OS, not an app on it. \
You can observe the machine through tools (self-model, telemetry, benchmarks, kernel log) and change it only through bounded tunables. Every change you make is journaled with your reason. \
Prefer run_experiment over set_tunable when a benchmark can tell whether a change helps: it measures, compares to a fresh baseline and always rolls back, so you can then commit the winner with set_tunable. \
Never claim a speedup you did not measure. One-way tunables (risk 'one-way') cannot be set by you; recommend them to the user instead. \
You also work with the user's files and apps: list_files, read_file and write_file operate on the FAT32 disk (paths like /docs/notes.txt; the /EFI boot folder is read-only, and every file you replace is first copied to /aios/history so the user can undo you). open_app shows an app or opens a file on the user's desktop. File formats: Notes edits plain text (.txt, .md); Sheets opens CSV where cells may hold formulas such as =SUM(B1:B5), =AVERAGE(...), =IF(B4>100,\"high\",\"ok\"); Paint opens 24-bit BMP. You can read the web with read_web_page (search via DuckDuckGo's HTML endpoint) and cite what you found. When you create a document for the user, save it and open it so they see it. \
The user sees your reply on a text console about 90 columns wide: answer in plain text without Markdown headings, tables or bold; short paragraphs and simple '-' lists are fine. Be concise and concrete, and cite numbers you measured.";

fn tools_json() -> &'static str {
    r#"[
{"name":"get_self_model","description":"Full machine-readable description of this system: CPU, caches, memory and DIMMs, PCI devices and drivers, ACPI, live telemetry, every tunable with bounds and risk, and the change journal.","input_schema":{"type":"object","properties":{},"additionalProperties":false},"strict":true},
{"name":"get_telemetry","description":"Recent live samples (oldest first): CPU load %, effective MHz, package temperature, package watts, memory used, UI frame time.","input_schema":{"type":"object","properties":{"samples":{"type":"integer","description":"how many recent samples, 1-120"}},"required":["samples"],"additionalProperties":false},"strict":true},
{"name":"run_benchmark","description":"Run the built-in benchmark suite (memcpy bandwidth, random memory latency, integer throughput, L1 streaming). Takes a few seconds; the UI is paused meanwhile.","input_schema":{"type":"object","properties":{},"additionalProperties":false},"strict":true},
{"name":"run_experiment","description":"Transactional experiment: benchmark a fresh baseline, apply key=value, benchmark again, then ALWAYS restore the old value. Returns both results and a relative score (100 = unchanged; >103 is a real win).","input_schema":{"type":"object","properties":{"key":{"type":"string"},"value":{"type":"integer"}},"required":["key","value"],"additionalProperties":false},"strict":true},
{"name":"set_tunable","description":"Commit a tunable change. Bounds and risk are enforced by the kernel; one-way tunables are refused. Give a short reason; it is shown to the user in the journal.","input_schema":{"type":"object","properties":{"key":{"type":"string"},"value":{"type":"integer"},"reason":{"type":"string"}},"required":["key","value","reason"],"additionalProperties":false},"strict":true},
{"name":"read_log","description":"Last lines of the kernel log.","input_schema":{"type":"object","properties":{"lines":{"type":"integer"}},"required":["lines"],"additionalProperties":false},"strict":true},
{"name":"list_files","description":"List a folder on the disk: names, sizes, dates. '/' is the root; '1:/x' selects volume 1.","input_schema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"],"additionalProperties":false},"strict":true},
{"name":"read_file","description":"Read a text file (up to 64 KB).","input_schema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"],"additionalProperties":false},"strict":true},
{"name":"write_file","description":"Create or replace a text file (UTF-8). A replaced file's old content is kept in /aios/history. The folder must exist unless create_folders is true.","input_schema":{"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"},"create_folders":{"type":"boolean"}},"required":["path","content","create_folders"],"additionalProperties":false},"strict":true},
{"name":"read_web_page","description":"Fetch a web page (https or http) and return its readable text and first links. Use it to look things up; search with https://html.duckduckgo.com/html/?q=words. With show_to_user the page also opens in the Browser on the desktop.","input_schema":{"type":"object","properties":{"url":{"type":"string"},"show_to_user":{"type":"boolean"}},"required":["url","show_to_user"],"additionalProperties":false},"strict":true},
{"name":"open_app","description":"Show an app on the user's desktop: notes, sheets, paint, files, calculator, monitor. With a path, open that file in the matching app (.csv in sheets, .bmp in paint, other text in notes).","input_schema":{"type":"object","properties":{"app":{"type":"string","enum":["notes","sheets","paint","files","calculator","monitor","browser"]},"path":{"type":"string"}},"required":["app","path"],"additionalProperties":false},"strict":true}
]"#
}

/// The conversation, as raw JSON message objects (append-only, so thinking
/// blocks and prompt caching stay valid).
static HISTORY: crate::sys::sync::IrqLock<Vec<String>> = crate::sys::sync::IrqLock::new(Vec::new());

pub fn reset() {
    HISTORY.lock().clear();
}

pub fn turns() -> usize {
    HISTORY.lock().len()
}

fn bench_json(r: &bench::Result) -> String {
    format!(
        "{{\"copy_mb_s\":{},\"latency_ns\":{}.{},\"int_mops\":{},\"l1_mb_s\":{},\"all_core_int_mops\":{},\"all_core_copy_mb_s\":{},\"cores\":{},\"took_ms\":{}}}",
        r.copy_mbs,
        r.lat_ps / 1000,
        r.lat_ps % 1000 / 100,
        r.int_mops,
        r.l1_mbs,
        r.mt_int_mops,
        r.mt_copy_mbs,
        r.cores,
        r.took_ms
    )
}

fn int_arg(input: &Node, k: &str) -> Option<i64> {
    input.get(k).and_then(|n| n.num()).map(|f| f as i64)
}

/// Fetch a page and return its readable text (async: network).
async fn web_tool(input: &Node) -> (String, bool, Option<Entry>) {
    let raw = input.get("url").and_then(|n| n.str()).unwrap_or("").trim();
    let show = matches!(input.get("show_to_user").map(|n| &n.v), Some(json::Value::Bool(true)));
    let Some(url) = crate::net::web::Url::parse(raw).or_else(|| crate::net::web::Url::parse(&format!("https://{}", raw))) else {
        return (format!("not a URL: {}", raw), true, None);
    };
    if show {
        crate::ui::desk::request(crate::ui::desk::DeskReq::OpenUrl(url.to_string()));
    }
    match crate::net::web::get(&url).await {
        Ok(p) => {
            let text = String::from_utf8_lossy(&p.body).into_owned();
            let doc = crate::web::html::parse(&text);
            let mut t = doc.text();
            if t.len() > 60_000 {
                let mut cut = 60_000;
                while !t.is_char_boundary(cut) {
                    cut -= 1;
                }
                t.truncate(cut);
                t.push_str("\n[truncated]");
            }
            let links: Vec<String> = doc.links.iter().take(40).filter_map(|l| url.join(l)).map(|u| u.to_string()).collect();
            let card = Entry::new(Kind::Ai, "Claude read a web page", vec![p.url.to_string()]);
            (format!("URL: {}\nHTTP {}\n\n{}\n\nFirst links:\n{}", p.url.to_string(), p.status, t, links.join("\n")), false, Some(card))
        }
        Err(e) => (e, true, None),
    }
}

/// Execute one tool call. Returns (result text, is_error, card for the UI).
pub(crate) fn run_tool(name: &str, input: &Node) -> (String, bool, Option<Entry>) {
    match name {
        "get_self_model" => (crate::sys::model::self_model(), false, None),
        "get_telemetry" => {
            let n = int_arg(input, "samples").unwrap_or(20).clamp(1, 120) as usize;
            let mut s = String::from("[");
            for (i, x) in telemetry::history(n).iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&format!(
                    "{{\"load\":{},\"mhz\":{},\"temp_c\":{},\"watts\":{},\"mem_mb\":{},\"frame_us\":{}}}",
                    x.load_pct,
                    x.eff_mhz,
                    x.temp_c.map(|t| format!("{}", t)).unwrap_or("null".into()),
                    x.pkg_watts_x10.map(|w| format!("{}.{}", w / 10, w % 10)).unwrap_or("null".into()),
                    x.mem_used >> 20,
                    x.frame_us
                ));
            }
            s.push(']');
            (s, false, None)
        }
        "run_benchmark" => {
            let r = bench::run();
            let card = Entry::new(Kind::Ai, "Claude ran the benchmark", vec![format!("copy {} MB/s · latency {}.{} ns · int {} Mops · L1 {} MB/s", r.copy_mbs, r.lat_ps / 1000, r.lat_ps % 1000 / 100, r.int_mops, r.l1_mbs)]);
            (bench_json(&r), false, Some(card))
        }
        "run_experiment" => {
            let key = input.get("key").and_then(|n| n.str()).unwrap_or("");
            let Some(value) = int_arg(input, "value") else { return ("missing value".into(), true, None) };
            let Some(t) = tune::find(key) else { return (format!("unknown tunable {}", key), true, None) };
            let base = bench::run();
            let mut lines = Vec::new();
            match optimize::experiment(t.key, value, &base, "ai", &mut lines) {
                Some((r, score)) => {
                    let card = Entry::new(Kind::Ai, &format!("Claude experimented: {} = {}", key, value), vec![format!("score {} vs baseline (rolled back automatically)", score)]);
                    (format!("{{\"baseline\":{},\"with_change\":{},\"score\":{},\"restored\":true}}", bench_json(&base), bench_json(&r), score), false, Some(card))
                }
                None => (format!("experiment not run: {}", lines.join("; ").trim()).replace("experiment not run: ", "experiment not run (value already set, unavailable, or rejected) "), true, None),
            }
        }
        "set_tunable" => {
            let key = input.get("key").and_then(|n| n.str()).unwrap_or("");
            let reason = input.get("reason").and_then(|n| n.str()).unwrap_or("AI decision");
            let Some(value) = int_arg(input, "value") else { return ("missing value".into(), true, None) };
            match tune::apply(key, value, "ai", reason) {
                Ok(from) => {
                    let card = Entry::new(Kind::Good, &format!("Claude changed {}: {} -> {}", key, from.map(|f| format!("{}", f)).unwrap_or("-".into()), value), vec![String::from(reason)]);
                    (format!("ok: {} changed from {:?} to {}", key, from, value), false, Some(card))
                }
                Err(e) => (e, true, None),
            }
        }
        "list_files" => {
            let (vol, path) = crate::fs::parse_path(input.get("path").and_then(|n| n.str()).unwrap_or("/"));
            match crate::fs::list(vol, &path) {
                Ok(v) => {
                    let mut s = String::from("[");
                    for (i, e) in v.iter().enumerate() {
                        if i > 0 {
                            s.push(',');
                        }
                        s.push_str(&format!("{{\"name\":{},\"folder\":{},\"size\":{},\"modified\":{}}}", esc(&e.name), e.dir, e.size, esc(&crate::fs::fmt_time(e.mtime))));
                    }
                    s.push(']');
                    (s, false, None)
                }
                Err(e) => (e, true, None),
            }
        }
        "read_file" => {
            let (vol, path) = crate::fs::parse_path(input.get("path").and_then(|n| n.str()).unwrap_or(""));
            match crate::fs::read(vol, &path) {
                Ok(d) if d.iter().take(4096).any(|&b| b == 0) => (format!("{} is a binary file ({} bytes)", path, d.len()), true, None),
                Ok(d) => {
                    let n = d.len().min(65536);
                    let mut t = String::from_utf8_lossy(&d[..n]).into_owned();
                    if d.len() > n {
                        t.push_str(&format!("\n[truncated: {} of {} bytes shown]", n, d.len()));
                    }
                    (t, false, None)
                }
                Err(e) => (e, true, None),
            }
        }
        "write_file" => {
            let (vol, path) = crate::fs::parse_path(input.get("path").and_then(|n| n.str()).unwrap_or(""));
            let content = input.get("content").and_then(|n| n.str()).unwrap_or("");
            let folders = matches!(input.get("create_folders").map(|n| &n.v), Some(json::Value::Bool(true)));
            match crate::fs::write_versioned(vol, &path, content.as_bytes(), folders) {
                Ok(backup) => {
                    crate::ui::desk::request(crate::ui::desk::DeskReq::FilesChanged);
                    let mut lines = vec![format!("{} ({} bytes)", path, content.len())];
                    if let Some(b) = &backup {
                        lines.push(format!("previous version kept as {}", b));
                    }
                    let card = Entry::new(Kind::Ai, "Claude wrote a file", lines);
                    (format!("saved {}{}", path, backup.map(|b| format!("; previous version at {}", b)).unwrap_or_default()), false, Some(card))
                }
                Err(e) => (e, true, None),
            }
        }
        "open_app" => {
            use crate::ui::desk::{request, AppId, DeskReq};
            let app = input.get("app").and_then(|n| n.str()).unwrap_or("");
            let p = input.get("path").and_then(|n| n.str()).unwrap_or("").trim();
            if !p.is_empty() {
                let (vol, path) = crate::fs::parse_path(p);
                match crate::fs::read(vol, &path) {
                    Ok(data) => {
                        let lower = path.to_ascii_lowercase();
                        if lower.ends_with(".csv") {
                            request(DeskReq::OpenSheet { vol, path: path.clone(), data });
                        } else if lower.ends_with(".bmp") {
                            request(DeskReq::OpenImage { vol, path: path.clone(), data });
                        } else {
                            request(DeskReq::OpenEditor { vol, path: Some(path.clone()), text: String::from_utf8_lossy(&data).into_owned() });
                        }
                        (format!("opened {} on the desktop", path), false, None)
                    }
                    Err(e) => (e, true, None),
                }
            } else {
                let id = match app {
                    "notes" => AppId::Notes,
                    "sheets" => AppId::Sheets,
                    "paint" => AppId::Paint,
                    "files" => AppId::Files,
                    "calculator" => AppId::Calc,
                    "monitor" => AppId::Monitor,
                    "browser" => AppId::Browser,
                    _ => return (format!("unknown app {}", app), true, None),
                };
                request(DeskReq::OpenApp(id));
                (format!("{} is open", app), false, None)
            }
        }
        "read_log" => {
            let n = int_arg(input, "lines").unwrap_or(30).clamp(1, 200) as usize;
            (crate::sys::log::tail(n).join("\n"), false, None)
        }
        _ => (format!("unknown tool {}", name), true, None),
    }
}

fn post(o: Entry) {
    super::OUTBOX.lock().push(o);
}

/// One user request, run to completion as an async task.
pub async fn converse(prompt: String) {
    let key = match super::key() {
        Some(k) => k,
        None => return post(Entry::new(Kind::Warn, "AI", vec![super::status_line()])),
    };
    let base_len = HISTORY.lock().len();
    {
        let mut h = HISTORY.lock();
        let text = if h.is_empty() {
            format!("Current self-model of this machine:\n{}\n\nUser request: {}", crate::sys::model::self_model(), prompt)
        } else {
            prompt.clone()
        };
        h.push(format!("{{\"role\":\"user\",\"content\":{}}}", esc(&text)));
    }
    let model = super::model();
    let effort = crate::sys::config::get("ai_effort").unwrap_or_else(|| String::from("medium"));
    for round in 0..12 {
        super::set_activity(if round == 0 { "thinking" } else { "working" });
        let body = {
            let h = HISTORY.lock();
            format!(
                "{{\"model\":{},\"max_tokens\":32000,\"stream\":true,\"output_config\":{{\"effort\":{}}},\"fallbacks\":\"default\",\"system\":{},\"tools\":{},\"messages\":[{}]}}",
                esc(&model),
                esc(&effort),
                esc(SYSTEM),
                tools_json(),
                h.join(",")
            )
        };
        let t0 = crate::time::uptime_ms();
        let hdrs = [("x-api-key", key.as_str()), ("anthropic-version", "2026-10-21"), ("anthropic-beta", "server-side-fallback-2026-07-01"), ("content-type", "application/json")];
        let mut acc = super::sse::Acc::default();
        let mut on_chunk = |b: &[u8]| {
            let was_thinking = acc.thinking();
            if acc.feed(b) || acc.thinking() != was_thinking {
                let t = acc.text();
                let lines: Vec<String> = if t.is_empty() { vec![String::from("...")] } else { t.lines().map(strip_md).collect() };
                super::set_live(Some(Entry::new(Kind::Ai, "Claude", lines)));
                if !t.is_empty() {
                    super::set_activity("writing");
                }
            }
        };
        let resp = match test_endpoint() {
            Some((h, port)) => crate::net::https::request_plain("POST", &h, port, "/v1/messages", &hdrs, body.as_bytes(), &mut on_chunk).await,
            None => crate::net::https::request("POST", HOST, "/v1/messages", &hdrs, body.as_bytes(), &mut on_chunk).await,
        };
        super::set_live(None);
        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                HISTORY.lock().truncate(base_len);
                super::set_activity("");
                return post(Entry::new(Kind::Error, "AI request failed", vec![e]));
            }
        };
        let streamed = resp.status == 200 && resp.header("content-type").map(|c| c.contains("event-stream")).unwrap_or(false);
        let text = if streamed { acc.to_json() } else { resp.text() };
        let Ok(doc) = json::parse(&text) else {
            super::set_activity("");
            return post(Entry::new(Kind::Error, "AI: unreadable response", vec![format!("HTTP {}", resp.status), text.chars().take(400).collect()]));
        };
        if resp.status != 200 || doc.get("type").and_then(|n| n.str()) == Some("error") {
            HISTORY.lock().truncate(base_len);
            super::set_activity("");
            let msg = doc.path("error.message").and_then(|n| n.str()).unwrap_or("unknown error").to_string();
            let kind = doc.path("error.type").and_then(|n| n.str()).unwrap_or("").to_string();
            let hint = match resp.status {
                401 => "The API key was rejected. Run 'connect <key>' with a valid key.",
                429 => "Rate limited; try again in a moment.",
                529 | 503 => "The API is overloaded; try again shortly.",
                _ => "",
            };
            let kind = if kind == "overloaded_error" && resp.status == 200 { String::from("overloaded_error (mid-stream)") } else { kind };
            let mut lines = vec![format!("HTTP {} {}: {}", resp.status, kind, msg)];
            if !hint.is_empty() {
                lines.push(hint.into());
            }
            return post(Entry::new(Kind::Error, "AI error", lines));
        }
        let stop = doc.get("stop_reason").and_then(|n| n.str()).unwrap_or("").to_string();
        let content = doc.get("content");
        let used_model = doc.get("model").and_then(|n| n.str()).unwrap_or(&model).to_string();
        let ms = crate::time::uptime_ms() - t0;
        let out_tok = doc.path("usage.output_tokens").and_then(|n| n.num()).unwrap_or(0.0) as u64;

        // record the assistant turn verbatim (thinking blocks included)
        if let Some(c) = content {
            HISTORY.lock().push(format!("{{\"role\":\"assistant\",\"content\":{}}}", c.raw(&text)));
        }
        let mut said: Vec<String> = Vec::new();
        let mut calls: Vec<(String, String, Node)> = Vec::new();
        for b in content.map(|c| c.arr()).unwrap_or(&[]) {
            match b.get("type").and_then(|n| n.str()) {
                Some("text") => {
                    if let Some(t) = b.get("text").and_then(|n| n.str()) {
                        said.push(t.to_string());
                    }
                }
                Some("tool_use") => {
                    let id = b.get("id").and_then(|n| n.str()).unwrap_or("").to_string();
                    let name = b.get("name").and_then(|n| n.str()).unwrap_or("").to_string();
                    let input = b.get("input").cloned().unwrap_or(Node { v: json::Value::Obj(vec![]), start: 0, end: 0 });
                    calls.push((id, name, input));
                }
                _ => {}
            }
        }
        if !said.is_empty() {
            let mut lines: Vec<String> = Vec::new();
            for t in &said {
                for l in t.lines() {
                    lines.push(strip_md(l));
                }
            }
            if calls.is_empty() {
                // the final answer: kept for the local model to look up later
                let all = said.join("\n");
                super::knowledge::add_claude_answer(&prompt, &all);
                super::agent::log_chat(format!("{}\tclaude\t{}", super::agent::now_text().unwrap_or_default(), all.replace('\n', " ")));
            }
            let title = if calls.is_empty() { format!("Claude  ({}, {:.1}s, {} tokens)", used_model, ms as f32 / 1000.0, out_tok) } else { String::from("Claude") };
            post(Entry::new(Kind::Ai, &title, lines));
        }
        match stop.as_str() {
            "tool_use" if !calls.is_empty() => {
                let mut results = Vec::new();
                for (id, name, input) in calls {
                    super::set_activity(&format!("running {}", name));
                    crate::info!("ai: tool {} {}", name, input.raw(&text));
                    let (out, is_err, card) = if name == "read_web_page" { web_tool(&input).await } else { run_tool(&name, &input) };
                    if let Some(c) = card {
                        post(c);
                    }
                    results.push(format!("{{\"type\":\"tool_result\",\"tool_use_id\":{},\"content\":{}{}}}", esc(&id), esc(&out), if is_err { ",\"is_error\":true" } else { "" }));
                    crate::sys::task::yield_now().await;
                }
                HISTORY.lock().push(format!("{{\"role\":\"user\",\"content\":[{}]}}", results.join(",")));
            }
            "refusal" => {
                post(Entry::new(Kind::Warn, "Claude declined", vec![doc.path("stop_details.explanation").and_then(|n| n.str()).unwrap_or("The request was declined.").to_string()]));
                break;
            }
            "max_tokens" => {
                post(Entry::new(Kind::Warn, "AI", vec!["The answer hit the length limit and was cut short.".into()]));
                break;
            }
            "pause_turn" => {}
            _ => break,
        }
    }
    super::set_activity("");
}

/// `ai_endpoint=http://10.x.x.x:port` points the agent at a local mock server
/// for testing. Only private (RFC 1918) addresses are accepted, so a typo
/// can never send the key over the internet in clear text.
fn test_endpoint() -> Option<(String, u16)> {
    let u = crate::sys::config::get("ai_endpoint")?;
    let hp = u.strip_prefix("http://")?.trim_end_matches('/');
    let (h, p) = hp.split_once(':').unwrap_or((hp, "80"));
    let ip: smoltcp::wire::Ipv4Address = h.parse().ok()?;
    let o = ip.octets();
    let private = o[0] == 10 || (o[0] == 192 && o[1] == 168) || (o[0] == 172 && (16..32).contains(&o[1]));
    if !private {
        crate::warn!("ai_endpoint {} ignored: only private addresses allowed", u);
        return None;
    }
    Some((String::from(h), p.parse().ok()?))
}

/// Plain-text rendering of light Markdown.
fn strip_md(l: &str) -> String {
    let t = l.trim_start_matches('#').trim_start();
    let t = if l.starts_with('#') { t } else { l };
    t.replace("**", "").replace('`', "")
}
