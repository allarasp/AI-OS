//! Tool implementations shared by Juku's agent (`agent.rs`): files, apps,
//! the self-model, telemetry, benchmarks and the kernel's bounded, journaled
//! tunables. Changes to the system go only through `tune` (bounds, risk,
//! journal, undo).

use crate::sys::json::{self, Node};
use crate::sys::model::esc;
use crate::sys::{bench, optimize, telemetry, tune};
use crate::ui::{Entry, Kind};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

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
pub(crate) fn run_tool(name: &str, input: &Node) -> (String, bool, Option<Entry>) {
    // secrets (saved Wi-Fi keys) are never shown to or changed by the AI
    if let Some(p) = input.get("path").and_then(|n| n.str()) {
        if crate::fs::is_private(&crate::fs::parse_path(p).1) {
            return ("that folder holds private keys and is not available to Juku".into(), true, None);
        }
    }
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
            let card = Entry::new(Kind::Ai, "Juku ran the benchmark", vec![format!("copy {} MB/s · latency {}.{} ns · int {} Mops · L1 {} MB/s", r.copy_mbs, r.lat_ps / 1000, r.lat_ps % 1000 / 100, r.int_mops, r.l1_mbs)]);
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
                    let card = Entry::new(Kind::Ai, &format!("Juku experimented: {} = {}", key, value), vec![format!("score {} vs baseline (rolled back automatically)", score)]);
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
                    let card = Entry::new(Kind::Good, &format!("Juku changed {}: {} -> {}", key, from.map(|f| format!("{}", f)).unwrap_or("-".into()), value), vec![String::from(reason)]);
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
                    let card = Entry::new(Kind::Ai, "Juku wrote a file", lines);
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
