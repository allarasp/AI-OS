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
The user sees your reply on a text console about 90 columns wide: answer in plain text without Markdown headings, tables or bold; short paragraphs and simple '-' lists are fine. Be concise and concrete, and cite numbers you measured.";

fn tools_json() -> &'static str {
    r#"[
{"name":"get_self_model","description":"Full machine-readable description of this system: CPU, caches, memory and DIMMs, PCI devices and drivers, ACPI, live telemetry, every tunable with bounds and risk, and the change journal.","input_schema":{"type":"object","properties":{},"additionalProperties":false},"strict":true},
{"name":"get_telemetry","description":"Recent live samples (oldest first): CPU load %, effective MHz, package temperature, package watts, memory used, UI frame time.","input_schema":{"type":"object","properties":{"samples":{"type":"integer","description":"how many recent samples, 1-120"}},"required":["samples"],"additionalProperties":false},"strict":true},
{"name":"run_benchmark","description":"Run the built-in benchmark suite (memcpy bandwidth, random memory latency, integer throughput, L1 streaming). Takes a few seconds; the UI is paused meanwhile.","input_schema":{"type":"object","properties":{},"additionalProperties":false},"strict":true},
{"name":"run_experiment","description":"Transactional experiment: benchmark a fresh baseline, apply key=value, benchmark again, then ALWAYS restore the old value. Returns both results and a relative score (100 = unchanged; >103 is a real win).","input_schema":{"type":"object","properties":{"key":{"type":"string"},"value":{"type":"integer"}},"required":["key","value"],"additionalProperties":false},"strict":true},
{"name":"set_tunable","description":"Commit a tunable change. Bounds and risk are enforced by the kernel; one-way tunables are refused. Give a short reason; it is shown to the user in the journal.","input_schema":{"type":"object","properties":{"key":{"type":"string"},"value":{"type":"integer"},"reason":{"type":"string"}},"required":["key","value","reason"],"additionalProperties":false},"strict":true},
{"name":"read_log","description":"Last lines of the kernel log.","input_schema":{"type":"object","properties":{"lines":{"type":"integer"}},"required":["lines"],"additionalProperties":false},"strict":true}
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

/// Execute one tool call. Returns (result text, is_error, card for the UI).
fn run_tool(name: &str, input: &Node) -> (String, bool, Option<Entry>) {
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
            let title = if calls.is_empty() { format!("Claude  ({}, {:.1}s, {} tokens)", used_model, ms as f32 / 1000.0, out_tok) } else { String::from("Claude") };
            post(Entry::new(Kind::Ai, &title, lines));
        }
        match stop.as_str() {
            "tool_use" if !calls.is_empty() => {
                let mut results = Vec::new();
                for (id, name, input) in calls {
                    super::set_activity(&format!("running {}", name));
                    crate::info!("ai: tool {} {}", name, input.raw(&text));
                    let (out, is_err, card) = run_tool(&name, &input);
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
