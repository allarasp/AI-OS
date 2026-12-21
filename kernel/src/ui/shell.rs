//! The intent shell: commands, plus a small local intent matcher so plain
//! language works even when the AI is offline.

use super::{Entry, Kind};
use crate::sys::{bench, config, model, optimize, telemetry, tune};
use crate::hw::machine;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

pub const COMMANDS: &[(&str, &str)] = &[
    ("help", "what you can do here"),
    ("status", "live state: load, clocks, temperature, power"),
    ("hw", "hardware overview (the machine as the OS sees it)"),
    ("cpu", "processor details, caches, frequency ratios"),
    ("mem", "memory map, DIMMs, allocator"),
    ("pci", "every PCI device and its driver"),
    ("acpi", "firmware tables"),
    ("bench", "run the built-in benchmark suite"),
    ("optimize", "measure, experiment, keep what is faster"),
    ("tune", "list tunables  |  tune <key> <value>"),
    ("journal", "every change made to the system, and why"),
    ("model", "the self-model JSON the AI reasons over"),
    ("ai", "Juku's status  |  ai <question>"),
    ("net", "network status"),
    ("wifi", "the Wi-Fi card; wifi scan, wifi join <network> <password>, wifi connect [network], wifi disconnect, wifi ping [ip], wifi networks, wifi forget <network>, wifi start"),
    ("usb", "USB controllers and devices"),
    ("cpus", "per-core status (SMP)"),
    ("fetch", "fetch <host> [path]: HTTPS GET with verified TLS"),
    ("ls", "ls [path]: list a folder (volumes: 'ls 1:/path')"),
    ("cat", "cat <path>: show a text file"),
    ("rm", "rm <path>: delete a file"),
    ("js", "js <code>: run JavaScript (QuickJS-ng) · js test: engine self-test"),
    ("sound", "sound [test|stop]: speakers and headphones · play <file.wav> · volume <0-100>"),
    ("mkdir", "mkdir <path>: create a folder"),
    ("write", "write <path> <text>: create or replace a text file"),
    ("disks", "SATA disks and the AI-OS boot files on them"),
    ("learn", "learn [import <path> | packages | show|on|off|exam|remove <id>]: knowledge packages (knowledge, reasoning recipes, engines) Juku uses at once; training packages: learn use|pause|resume|save|retire"),
    ("open", "open <app | address | search words>: e.g. open err.ee"),
    ("ping", "ping [ip|host]: test the network path (default: the gateway)"),
    ("dev", "remote development from a PC (tools/aios): status, 'dev unpair'"),
    ("log", "kernel log"),
    ("clear", "clear the canvas"),
    ("reboot", "restart the machine"),
    ("shutdown", "power off"),
];

pub enum Outcome {
    Entries(Vec<Entry>),
    /// Long-running work: show the placeholder now, run on the next frame.
    Defer(Entry, String),
    Clear,
    Reboot,
    Shutdown,
    Ai(String),
}

fn e(kind: Kind, title: &str, lines: Vec<String>) -> Entry {
    Entry::new(kind, title, lines)
}

/// `llm ...`: the local AI (open-weight models on the AI cores).
fn llm(rest: &str) -> Outcome {
    use crate::ai::local;
    let (cmd, arg) = rest.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
    let card = |k: Kind, l: Vec<String>| Outcome::Entries(vec![e(k, "local AI", l)]);
    let res = match cmd {
        "" | "status" => return card(Kind::Ai, local::describe()),
        "episodes" | "energy" => return Outcome::Entries(vec![e(Kind::Ai, "Juku's episodes", crate::ai::episodes::describe())]),
        "load" => {
            let (vol, path) = if arg.is_empty() {
                match local::preferred_model() {
                    Some((v, p, _)) => (v, p),
                    None => return card(Kind::Warn, vec!["no .gguf files in /aios/models".into()]),
                }
            } else {
                crate::fs::parse_path(arg)
            };
            local::submit(local::Req::Load { vol, path: path.clone() }).map(|_| format!("loading {} on the AI cores...", path))
        }
        "unload" => local::submit(local::Req::Unload).map(|_| "unloading; the AI cores return to the system".to_string()),
        "stop" => {
            local::CANCEL.store(true, core::sync::atomic::Ordering::Relaxed);
            Ok("stopping".into())
        }
        "reset" => {
            local::reset();
            Ok("conversation cleared".into())
        }
        "bench" => local::submit(local::Req::Bench).map(|_| "benchmarking the local model...".to_string()),
        "kbench" => local::submit(local::Req::KBench).map(|_| "measuring the matrix kernels...".to_string()),
        "uicrash" => local::submit(local::Req::UiCrashTest).map(|_| "fault injection: a panic in the UI core's share of an AI job".to_string()),
        "learn" => local::submit(local::Req::Learn { auto: false }).map(|_| "learning the verified facts on the AI cores (progress: 'open learning')...".to_string()),
        "rollback" => local::submit(local::Req::Rollback).map(|_| "rolling back the last learned version...".to_string()),
        "install" => {
            // llm install <adapter.gguf> [note]
            let (p, note) = arg.split_once(' ').unwrap_or((arg, ""));
            if p.is_empty() {
                return card(Kind::Warn, vec!["usage: llm install <adapter.gguf> [note]".into()]);
            }
            let (vol, path) = crate::fs::parse_path(p);
            local::submit(local::Req::Install { vol, path, note: note.trim().to_string() }).map(|_| "installing the adapter...".to_string())
        }
        "good" | "bad" => {
            let Some((q, a)) = local::LAST_QA.lock().clone() else { return card(Kind::Warn, vec!["nothing to rate yet".into()]) };
            crate::ai::episodes::rate_last(cmd == "good");
            if cmd == "bad" {
                crate::ai::agent::log_chat(format!("rated bad\t{}\t{}", q.replace('\n', " "), a.replace('\n', " ")));
                let looked: Vec<u32> = core::mem::take(&mut *local::LAST_LOOKUP.lock());
                for id in &looked {
                    let _ = crate::ai::knowledge::forget(*id);
                }
                let mut lines = vec!["noted as a bad answer (kept out of training).".to_string()];
                if !looked.is_empty() {
                    lines.push(format!("the {} facts it saved from the article it looked up are removed", looked.len()));
                }
                lines.push("tell it the right answer, or 'remember <fact>', and it learns that instead".into());
                return card(Kind::Ai, lines);
            }
            return match crate::ai::knowledge::add_example(&q, &a) {
                Ok(n) => card(Kind::Good, vec![format!("saved as a good example ({} so far); it is trained in the next learning run", n)]),
                Err(m) => card(Kind::Warn, vec![m]),
            };
        }
        "versions" => return card(Kind::Ai, crate::ai::knowledge::describe_versions()),
        "spec" => {
            // llm spec [n]: prompt lookup measured on the first n exam cases
            let n = arg.trim().parse().unwrap_or(12);
            local::submit(local::Req::Spec { n }).map(|_| format!("measuring prompt lookup on {} exam cases, plain then with lookup (a few minutes)", n))
        }
        "juhans" | "juhan" => return Outcome::Entries(vec![e(Kind::Ai, "Juhans", crate::ai::juhans::describe())]),
        "exam" | "use" => {
            // llm exam | llm exam run [vN|base] | llm use vN|base
            let model = match local::status().model {
                Some(m) => m.name,
                None => return card(Kind::Warn, vec!["load a model first ('llm load')".into()]),
            };
            let pick = |t: &str| -> Option<u32> {
                match t.trim() {
                    "base" | "none" | "0" => Some(0),
                    t => t.trim_start_matches('v').parse().ok(),
                }
            };
            if cmd == "exam" {
                let (sub, which) = arg.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((arg, ""));
                if sub != "run" {
                    return Outcome::Entries(vec![e(Kind::Ai, "Juku's exam", crate::ai::exam::describe(&model))]);
                }
                let v = if which.is_empty() { None } else { pick(which) };
                if !which.is_empty() && v.is_none() {
                    return card(Kind::Warn, vec!["usage: llm exam run [vN|base]".into()]);
                }
                local::submit(local::Req::Exam { v }).map(|_| String::new())
            } else {
                match pick(arg) {
                    Some(v) => local::submit(local::Req::Use { v }).map(|_| String::new()),
                    None => return card(Kind::Warn, vec!["usage: llm use vN|base".into()]),
                }
            }
        }
        "think" => local::ask(arg, true).map(|_| String::new()),
        "raw" => local::submit(local::Req::Raw { text: arg.to_string(), n: 12 }).map(|_| String::new()),
        _ => local::ask(rest, false).map(|_| String::new()),
    };
    match res {
        Ok(m) if m.is_empty() => Outcome::Entries(vec![]),
        Ok(m) => card(Kind::Ai, vec![m]),
        Err(m) => card(Kind::Warn, vec![m]),
    }
}

fn mb(b: u64) -> String {
    if b >= 10 << 30 {
        format!("{:.1} GB", b as f32 / (1u64 << 30) as f32)
    } else if b >= 1 << 30 {
        format!("{:.2} GB", b as f32 / (1u64 << 30) as f32)
    } else {
        format!("{} MB", b >> 20)
    }
}

/// Map plain language onto a command when it is obviously one.
fn intent(s: &str) -> Option<&'static str> {
    let l = s.to_ascii_lowercase();
    let has = |w: &[&str]| w.iter().any(|x| l.contains(x));
    if has(&["faster", "optimi", "speed up", "tune the", "improve perf"]) {
        Some("optimize")
    } else if has(&["benchmark", "how fast"]) {
        Some("bench")
    } else if has(&["temperature", "how hot", "power draw", "watts", "load"]) {
        Some("status")
    } else if has(&["memory", " ram", "ram "]) {
        Some("mem")
    } else if has(&["processor", "cpu"]) {
        Some("cpu")
    } else if has(&["device", "hardware", "what is this machine", "what machine"]) {
        Some("hw")
    } else if has(&["restart", "reboot"]) {
        Some("reboot")
    } else if has(&["shut down", "shutdown", "power off", "turn off"]) {
        Some("shutdown")
    } else {
        None
    }
}

pub fn run(line: &str) -> Outcome {
    let line = line.trim();
    let (cmd, rest) = match line.split_once(' ') {
        Some((c, r)) => (c, r.trim()),
        None => (line, ""),
    };
    let cmd_l = cmd.to_ascii_lowercase();
    match cmd_l.as_str() {
        "help" | "?" => {
            let mut v: Vec<String> = COMMANDS.iter().map(|(c, d)| format!("{:<10} {}", c, d)).collect();
            v.push(String::new());
            v.push("Or just type what you want: \"make this faster\", \"how hot is the CPU?\".".to_string());
            v.push("Keys: PgUp/PgDn scroll, Up/Down history, Tab completes, Ctrl+L clears.".to_string());
            Outcome::Entries(vec![e(Kind::System, "AI-OS help", v)])
        }
        "status" => Outcome::Entries(vec![status()]),
        "hw" | "hardware" => Outcome::Entries(vec![hw()]),
        "cpu" => Outcome::Entries(vec![cpu()]),
        "mem" | "memory" => Outcome::Entries(vec![mem()]),
        "pci" | "devices" => Outcome::Entries(vec![pci()]),
        "acpi" => Outcome::Entries(vec![acpi()]),
        "wifi" | "wlan" if rest.starts_with("join ") || rest == "join" => Outcome::Entries(vec![e(Kind::System, "Wi-Fi network", crate::drivers::iwl::join_cmd(rest[4..].trim()))]),
        "wifi" | "wlan" if rest.starts_with("forget ") => Outcome::Entries(vec![e(Kind::System, "Wi-Fi network", crate::drivers::iwl::forget_cmd(rest[7..].trim()))]),
        "wifi" | "wlan" if rest == "connect" || rest.starts_with("connect ") => Outcome::Entries(vec![e(Kind::System, "Wi-Fi connect", crate::drivers::iwl::connect_cmd(rest[7..].trim()))]),
        "wifi" | "wlan" if rest.starts_with("uplink test") => {
            let secs: u64 = rest["uplink test".len()..].trim().parse().unwrap_or(60).clamp(10, 600);
            if crate::drivers::iwl::link_mac().is_none() {
                return Outcome::Entries(vec![e(Kind::Warn, "Wi-Fi uplink test", vec!["not connected (wifi connect first)".into()])]);
            }
            crate::net::force_wifi_for(secs * 1000);
            crate::sys::task::spawn("wifi uplink test", async move {
                // wait for the lease over Wi-Fi, then the whole path out
                let t0 = crate::time::uptime_ms();
                while !(crate::net::is_up() && crate::net::WIFI_UPLINK.load(core::sync::atomic::Ordering::Relaxed)) {
                    if crate::time::uptime_ms() - t0 > 20_000 {
                        crate::warn!("uplink test: no lease over Wi-Fi within 20 s");
                        return;
                    }
                    crate::sys::task::yield_now().await;
                }
                crate::info!("uplink test: {} after {} ms", crate::net::status(), crate::time::uptime_ms() - t0);
                let t1 = crate::time::uptime_ms();
                match crate::net::https::request("GET", "example.com", "/", &[], &[], |_| {}).await {
                    Ok(r) => crate::info!("uplink test: https://example.com/ over Wi-Fi: HTTP {}, {} bytes, {} ms, certificate verified", r.status, r.body.len(), crate::time::uptime_ms() - t1),
                    Err(e) => crate::warn!("uplink test: fetch over Wi-Fi failed: {}", e),
                }
            });
            Outcome::Entries(vec![e(Kind::System, "Wi-Fi uplink test", vec![format!("the network runs over Wi-Fi for {} s, then returns to Ethernet; results in the log", secs)])])
        }
        "wifi" | "wlan" if rest == "disconnect" => Outcome::Entries(vec![e(Kind::System, "Wi-Fi", crate::drivers::iwl::disconnect_cmd())]),
        "wifi" | "wlan" if rest == "ping" || rest.starts_with("ping ") => {
            let target = rest[4..].trim();
            let ip = if target.is_empty() { crate::net::wlan::gateway() } else { target.parse().ok() };
            let Some(ip) = ip else {
                return Outcome::Entries(vec![e(Kind::Warn, "Wi-Fi ping", vec!["no address over Wi-Fi yet (wifi shows the state); usage: wifi ping [ip]".into()])]);
            };
            crate::sys::task::spawn("wifi ping", async move {
                let lines = crate::net::wlan::ping(ip, 4).await;
                let ok = lines.iter().any(|l| l.starts_with("reply"));
                crate::ai::OUTBOX.lock().push(e(if ok { Kind::Good } else { Kind::Warn }, "Wi-Fi ping", lines));
            });
            Outcome::Entries(vec![])
        }
        "wifi" | "wlan" if rest == "networks" => Outcome::Entries(vec![e(Kind::System, "saved Wi-Fi networks", crate::drivers::iwl::saved_list())]),
        "wifi" | "wlan" if rest == "scan" => Outcome::Entries(vec![e(Kind::System, "Wi-Fi networks", crate::drivers::iwl::scan())]),
        "wifi" | "wlan" if rest == "start" => Outcome::Entries(vec![e(Kind::System, "Wi-Fi bring-up", crate::drivers::iwl::start())]),
        "wifi" | "wlan" => Outcome::Entries(vec![e(Kind::System, "Wi-Fi", crate::drivers::iwl::describe())]),
        "net" | "network" if rest == "phy" => Outcome::Entries(vec![e(Kind::System, "network PHY", crate::net::phy_report())]),
        "net" | "network" => Outcome::Entries(vec![e(Kind::System, "network", {
            let mut v = crate::net::describe();
            v.push(format!("AI: {}", crate::ai::status_line()));
            v
        })]),
        "ls" | "dir" => {
            let (vol, path) = crate::fs::parse_path(rest);
            match crate::fs::list(vol, &path) {
                Ok(v) => {
                    let mut lines: Vec<String> = v
                        .iter()
                        .map(|e| if e.dir { format!("{:<40} {:>10}  {}", format!("{}/", e.name), "", crate::fs::fmt_time(e.mtime)) } else { format!("{:<40} {:>10}  {}", e.name, e.size, crate::fs::fmt_time(e.mtime)) })
                        .collect();
                    if lines.is_empty() {
                        lines.push("(empty)".into());
                    }
                    let vols = crate::fs::volumes();
                    let label = vols.get(vol).map(|v| v.1.clone()).unwrap_or_default();
                    Outcome::Entries(vec![e(Kind::System, &format!("{}:{}  ({})", vol, if path.is_empty() { "/" } else { &path }, label), lines)])
                }
                Err(er) => Outcome::Entries(vec![e(Kind::Error, "ls", vec![er])]),
            }
        }
        "cat" | "type" => {
            let (vol, path) = crate::fs::parse_path(rest);
            match crate::fs::read(vol, &path) {
                Ok(d) => {
                    let t = String::from_utf8_lossy(&d[..d.len().min(16384)]).into_owned();
                    let mut lines: Vec<String> = t.lines().map(String::from).collect();
                    if d.len() > 16384 {
                        lines.push(format!("... ({} bytes total)", d.len()));
                    }
                    Outcome::Entries(vec![e(Kind::System, &path, lines)])
                }
                Err(er) => Outcome::Entries(vec![e(Kind::Error, "cat", vec![er])]),
            }
        }
        "sound" | "play" | "volume" => {
            use crate::drivers::hda;
            let card = |k: Kind, l: Vec<String>| Outcome::Entries(vec![e(k, "sound", l)]);
            let r: Result<String, String> = match (cmd, rest.trim()) {
                ("sound", "") => return card(Kind::System, hda::describe()),
                ("sound", "test") => hda::chime().map(|_| "playing a test chime (C-E-G-C)".into()),
                ("sound", "stop") => {
                    hda::stop();
                    Ok("stopped".into())
                }
                ("volume", "") => Ok(format!("volume {}%", hda::volume())),
                ("volume", v) => match v.trim_end_matches('%').parse::<u8>() {
                    Ok(n) if n <= 100 => hda::set_volume(n).map(|_| format!("volume {}%", n)),
                    _ => Err("volume takes 0-100".into()),
                },
                ("play", p) if !p.is_empty() => {
                    let (vol, path) = crate::fs::parse_path(p);
                    crate::fs::read(vol, &path).and_then(|b| hda::decode_wav(&b)).and_then(|f| {
                        let secs = f.len() as f32 / hda::RATE as f32;
                        hda::play(f).map(|_| format!("playing {} ({:.1} s)", path, secs))
                    })
                }
                _ => Err("usage: sound [test|stop] · play <file.wav> · volume <0-100>".into()),
            };
            match r {
                Ok(m) => card(Kind::Good, vec![m]),
                Err(er) => card(Kind::Error, vec![er]),
            }
        }
        "engines" | "engine" => {
            // the Juhans' engines: tests in the kernel's QuickJS
            let mut lines = Vec::new();
            for id in crate::ai::jengines::ids() {
                let id = id.as_str();
                let t0 = crate::time::uptime_ms();
                match crate::ai::jengines::test(id) {
                    Some((ok, n, fails)) => {
                        crate::info!("engines: {} {}/{} tests pass", id, ok, n);
                        lines.push(format!("{}: {}/{} tests pass ({} ms){}", id, ok, n, crate::time::uptime_ms() - t0, if fails.is_empty() { String::new() } else { " FAILED".into() }));
                        for f in fails.iter().take(3) {
                            lines.push(format!("  failed: {}", f.chars().take(160).collect::<String>()));
                        }
                    }
                    None => lines.push(format!("{}: could not run its tests", id)),
                }
            }
            lines.push("each Juhan's engine answers what it can compute, look up or measure without the language model; 'set ai_engines=off' turns them off".into());
            Outcome::Entries(vec![e(Kind::Ai, "Juhan engines", lines)])
        }
        "practice" => {
            // phase F: verifiable practice and learning from what passes
            let card = |k: Kind, l: Vec<String>| Outcome::Entries(vec![e(k, "practice", l)]);
            match rest.trim() {
                "now" => {
                    crate::ai::local::PRACTICE_NOW.store(true, core::sync::atomic::Ordering::Relaxed);
                    crate::ai::local::kick();
                    card(Kind::Ai, vec!["Juku practises now (the AI cores; a question to Juku goes first); 'practice' shows the progress".into()])
                }
                "" => {
                    let model = crate::ai::local::status().model.map(|m| m.name).unwrap_or_default();
                    card(Kind::Ai, crate::ai::practice::describe(&model))
                }
                _ => card(Kind::Warn, vec!["usage: practice [now]".into()]),
            }
        }
        "math" => {
            // math.js: units, derivatives, simplification, matrices
            let card = |k: Kind, l: Vec<String>| Outcome::Entries(vec![e(k, "math", l)]);
            if rest.trim().is_empty() {
                return card(Kind::Warn, vec!["usage: math <expression>, e.g. math 5 inch to cm, math derivative('x^3', 'x')".into()]);
            }
            match crate::ai::compute::evaluate(rest.trim()) {
                Ok(v) => card(Kind::Good, vec![format!("{} = {}", rest.trim(), v)]),
                Err(er) => card(Kind::Error, vec![er]),
            }
        }
        "skills" | "skill" => {
            // skills | skills test | skills show NAME | skills add PATH | skills archive NAME
            use crate::ai::skills as sk;
            let (sub, arg) = rest.trim().split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest.trim(), ""));
            let card = |k: Kind, l: Vec<String>| Outcome::Entries(vec![e(k, "skills", l)]);
            match sub {
                "" | "list" => Outcome::Entries(vec![e(Kind::Ai, "skills", sk::describe())]),
                "test" => {
                    let mut lines = Vec::new();
                    let mut bad = 0;
                    for s in sk::all() {
                        match sk::test(&s) {
                            Ok(n) => lines.push(format!("{}: {} tests pass", s.name, n)),
                            Err(er) => {
                                bad += 1;
                                lines.push(format!("{}: FAILED {}", s.name, er));
                            }
                        }
                    }
                    card(if bad == 0 { Kind::Good } else { Kind::Error }, lines)
                }
                "show" => match sk::find(arg) {
                    Some(s) => card(Kind::Ai, s.code.lines().map(String::from).collect()),
                    None => card(Kind::Warn, vec![format!("no skill '{}'", arg)]),
                },
                "add" => match crate::fs::read(0, arg).map_err(String::from).and_then(|b| sk::save(&String::from_utf8_lossy(&b), &format!("the user, from {}", arg))) {
                    Ok(m) => card(Kind::Good, vec![m]),
                    Err(er) => card(Kind::Warn, vec![er]),
                },
                "learn" => match crate::ai::local::submit(crate::ai::local::Req::SkillLearn) {
                    Ok(_) => card(Kind::Ai, vec!["looking for a kind of question to turn into a skill (the result comes as a card; a few minutes)".into()]),
                    Err(er) => card(Kind::Warn, vec![er]),
                },
                "archive" | "forget" => match sk::archive(arg) {
                    Ok(m) => card(Kind::Good, vec![m]),
                    Err(er) => card(Kind::Warn, vec![er]),
                },
                _ => card(Kind::Warn, vec!["usage: skills [test | show NAME | add PATH | learn | archive NAME]".into()]),
            }
        }
        "js" => {
            // a fresh engine per command; `js test` runs the self-test
            let card = |k: Kind, l: Vec<String>| Outcome::Entries(vec![e(k, "javascript", l)]);
            let src = rest.trim();
            if src.is_empty() || src == "test" {
                let t0 = crate::time::uptime_ms();
                return match crate::js::selftest() {
                    Ok(()) => card(Kind::Good, vec![format!("QuickJS-ng {}: self-test ok ({} ms)", crate::js::version(), crate::time::uptime_ms() - t0)]),
                    Err(er) => card(Kind::Error, vec![format!("self-test failed: {}", er)]),
                };
            }
            let mut js = crate::js::Js::new(64 << 20);
            let t0 = crate::time::uptime_ms();
            let r = js.eval(src, "shell.js", 5000);
            js.run_jobs();
            let ms = crate::time::uptime_ms() - t0;
            match r {
                Ok(v) => card(Kind::Good, vec![v, format!("{} ms", ms)]),
                Err(er) => card(Kind::Error, er.lines().map(String::from).collect()),
            }
        }
        "jspage" => {
            // evaluate in the browser's current page; the answer is logged
            crate::js::page::CONSOLE_IN.lock().push(String::from(rest.trim()));
            crate::ui::desk::request(crate::ui::desk::DeskReq::Redraw);
            Outcome::Entries(vec![e(Kind::System, "javascript", vec![String::from("sent to the page (answer in the log as 'js> ...')")])])
        }
        "rm" | "del" => {
            let (vol, path) = crate::fs::parse_path(rest);
            match crate::fs::delete(vol, &path) {
                Ok(()) => {
                    crate::ui::desk::request(crate::ui::desk::DeskReq::FilesChanged);
                    Outcome::Entries(vec![e(Kind::Good, "rm", vec![format!("deleted {}", path)])])
                }
                Err(er) => Outcome::Entries(vec![e(Kind::Error, "rm", vec![er])]),
            }
        }
        "mkdir" => {
            let (vol, path) = crate::fs::parse_path(rest);
            match crate::fs::mkdir(vol, &path) {
                Ok(()) => Outcome::Entries(vec![e(Kind::Good, "mkdir", vec![format!("created {}", path)])]),
                Err(er) => Outcome::Entries(vec![e(Kind::Error, "mkdir", vec![er])]),
            }
        }
        "write" => {
            let (p, text) = rest.split_once(' ').unwrap_or((rest, ""));
            let (vol, path) = crate::fs::parse_path(p);
            let body = text.replace("\\n", "\n");
            match crate::fs::write(vol, &path, body.as_bytes()) {
                Ok(()) => Outcome::Entries(vec![e(Kind::Good, "write", vec![format!("{} ({} bytes)", path, body.len())])]),
                Err(er) => Outcome::Entries(vec![e(Kind::Error, "write", vec![er])]),
            }
        }
        "gpu" => Outcome::Entries(vec![e(Kind::System, "display engine", crate::drivers::igfx::describe())]),
        "disks" | "disk" | "storage" => {
            let mut v = crate::drivers::ahci::describe();
            v.extend(crate::sys::persist::partitions());
            for (d, part, path, size) in crate::sys::persist::locate() {
                v.push(format!("disk{}  AI-OS boot file {} ({} KB, partition at LBA {})", d, path, size / 1024, part));
            }
            Outcome::Entries(vec![e(Kind::System, "storage", v)])
        }
        "open" | "browse" => {
            use crate::ui::desk::{request, AppId, DeskReq};
            let app = match rest.to_ascii_lowercase().as_str() {
                "" | "browser" | "web" => Some(AppId::Browser),
                "files" => Some(AppId::Files),
                "notes" => Some(AppId::Notes),
                "sheets" => Some(AppId::Sheets),
                "paint" => Some(AppId::Paint),
                "calculator" | "calc" => Some(AppId::Calc),
                "monitor" => Some(AppId::Monitor),
                "settings" => Some(AppId::Settings),
                "circuits" => Some(AppId::Circuits),
                "core breach" | "breach" | "game" | "shooter" | "doom" => Some(AppId::Breach),
                "alexi talu" | "talu" | "farm" | "farm game" | "alex" => Some(AppId::Farm),
                "alexi kalapüük" | "kalapüük" | "kala" | "kalad" | "fishing" | "fish" | "fishing game" | "kalapuuk" => Some(AppId::Fish),
                "learning" | "learning center" | "learn" => Some(AppId::Learning),
                "juku" | "console" => Some(AppId::Console),
                _ => None,
            };
            // a folder: a Files window there; a file: open it like Files does
            if rest.starts_with('/') || rest.as_bytes().get(1..3) == Some(b":/") {
                let (vol, path) = crate::fs::parse_path(rest);
                if crate::fs::list(vol, &path).is_ok() {
                    request(DeskReq::OpenFilesAt { vol, path });
                    return Outcome::Entries(vec![]);
                }
                if let Ok(sz) = crate::fs::size(vol, &path) {
                    let name = path.rsplit('/').next().unwrap_or("").to_string();
                    return match crate::ui::apps::files::open_file(vol, path, &name, sz) {
                        Ok(()) => Outcome::Entries(vec![]),
                        Err(er) => Outcome::Entries(vec![e(Kind::Warn, "open", vec![er])]),
                    };
                }
            }
            // "open it", "open the file you made": language, not an address
            let addressy = rest.starts_with("about:") || rest.contains("://") || (rest.contains('.') && !rest.contains(' ')) || rest.is_empty();
            if app.is_none() && !addressy && crate::ai::local::status().model.is_some() {
                return llm(line);
            }
            match app {
                Some(a) => request(DeskReq::OpenApp(a)),
                None => request(DeskReq::OpenUrl(String::from(rest))),
            }
            Outcome::Entries(vec![])
        }
        "tap" => {
            // tap X Y: a left click at screen point (X, Y) (remote testing)
            let mut it = rest.split_whitespace().map(|v| v.parse::<i32>());
            match (it.next(), it.next()) {
                (Some(Ok(x)), Some(Ok(y))) => {
                    crate::ui::desk::request(crate::ui::desk::DeskReq::Tap(x, y));
                    Outcome::Entries(vec![])
                }
                _ => Outcome::Entries(vec![Entry::new(Kind::Warn, "tap", vec![String::from("usage: tap X Y")])]),
            }
        }
        "drag" => {
            // drag X1 Y1 X2 Y2: press at one point, move, release at another (remote testing)
            let v: Vec<i32> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            if v.len() == 4 {
                crate::ui::desk::request(crate::ui::desk::DeskReq::DragTo(v[0], v[1], v[2], v[3]));
                Outcome::Entries(vec![])
            } else {
                Outcome::Entries(vec![Entry::new(Kind::Warn, "drag", vec![String::from("usage: drag X1 Y1 X2 Y2")])])
            }
        }
        "get" | "curl" => {
            let Some(url) = crate::net::web::Url::parse(rest).or_else(|| crate::net::web::Url::parse(&format!("https://{}", rest))) else {
                return Outcome::Entries(vec![e(Kind::Error, "get", vec!["usage: get <url>".into()])]);
            };
            crate::sys::task::spawn("get", async move {
                let t0 = crate::time::uptime_ms();
                let card = match crate::net::web::get(&url).await {
                    Ok(p) => {
                        let mut v = vec![format!("HTTP {} · {} · {} bytes · {} ms{}", p.status, p.content_type, p.body.len(), crate::time::uptime_ms() - t0, if p.secure { " · TLS verified" } else { " · not encrypted" })];
                        v.push(format!("final URL {}", p.url.to_string()));
                        v.extend(String::from_utf8_lossy(&p.body[..p.body.len().min(600)]).lines().take(5).map(|l| l.chars().take(120).collect::<String>()));
                        e(Kind::Good, &url.to_string(), v)
                    }
                    Err(er) => e(Kind::Error, &url.to_string(), vec![er]),
                };
                crate::ai::OUTBOX.lock().push(card);
            });
            Outcome::Entries(vec![])
        }
        "ping" => {
            let target = String::from(if rest.is_empty() { "" } else { rest });
            let target = if target.is_empty() {
                match crate::net::gateway() {
                    Some(g) => g,
                    None => return Outcome::Entries(vec![e(Kind::Warn, "ping", vec![crate::net::status(), "usage: ping <ip or host>".into()])]),
                }
            } else {
                target
            };
            if !crate::net::is_up() {
                return Outcome::Entries(vec![e(Kind::Warn, "ping", vec![crate::net::status()])]);
            }
            crate::sys::task::spawn("ping", async move {
                let lines = crate::net::ping(&target, 4).await;
                let ok = lines.iter().any(|l| l.starts_with("reply"));
                crate::ai::OUTBOX.lock().push(e(if ok { Kind::Good } else { Kind::Warn }, &format!("ping {}", target), lines));
            });
            Outcome::Entries(vec![])
        }
        "fetch" => {
            // accepts "host [path]" or a full "https://host/path" URL
            let mut it = rest.split_whitespace();
            let first = it.next().unwrap_or("example.com");
            let first = first.strip_prefix("https://").or_else(|| first.strip_prefix("http://")).unwrap_or(first);
            let (h, p) = match first.find('/') {
                Some(i) => (&first[..i], &first[i..]),
                None => (first, "/"),
            };
            let host = String::from(h);
            let path = String::from(it.next().unwrap_or(p));
            if !crate::net::is_up() {
                return Outcome::Entries(vec![e(Kind::Warn, "fetch", vec![crate::net::status()])]);
            }
            crate::sys::task::spawn("fetch", async move {
                let t0 = crate::time::uptime_ms();
                let r = crate::net::https::request("GET", &host, &path, &[], &[], |_| {}).await;
                let ms = crate::time::uptime_ms() - t0;
                let card = match r {
                    Ok(r) => {
                        let mut v = vec![format!("HTTP {} · {} bytes · {} ms · TLS 1.3, certificate verified", r.status, r.body.len(), ms)];
                        if let Some(ct) = r.header("content-type") {
                            v.push(format!("content-type: {}", ct));
                        }
                        v.extend(r.text().lines().take(6).map(|l| l.chars().take(160).collect::<String>()));
                        e(Kind::Good, &format!("https://{}{}", host, path), v)
                    }
                    Err(err) => e(Kind::Error, &format!("https://{}{}", host, path), vec![err]),
                };
                crate::info!("fetch {}{} done in {} ms", host, path, ms);
                crate::ai::OUTBOX.lock().push(card);
            });
            Outcome::Entries(vec![])
        }
        "cpus" | "smp" => {
            let hz = crate::time::tsc_hz();
            let mut v: Vec<String> = crate::arch::smp::stats()
                .iter()
                .enumerate()
                .map(|(i, (id, jobs, idle))| {
                    if i == 0 {
                        format!("cpu0  apic {:<3} main loop, UI, drivers, network, AI", id)
                    } else {
                        format!("cpu{}  apic {:<3} worker: {} jobs run, idle {}%", i, id, jobs, idle)
                    }
                })
                .collect();
            v.push(format!("{} of {} CPUs online, TSC {} MHz", crate::arch::smp::online(), machine().cores(), hz / 1_000_000));
            v.push(crate::sys::lend::status());
            Outcome::Entries(vec![e(Kind::System, "processors", v)])
        }
        "usb" => Outcome::Entries(vec![e(Kind::System, "USB", crate::drivers::xhci::describe())]),
        "log" => Outcome::Entries(vec![e(Kind::System, "kernel log", crate::sys::log::tail(40))]),
        "model" => {
            let j = model::self_model();
            let mut lines = vec![format!("{} bytes. This is exactly what the AI receives:", j.len())];
            lines.extend(pretty(&j).lines().map(String::from));
            Outcome::Entries(vec![e(Kind::System, "self-model", lines)])
        }
        "bench" => Outcome::Defer(e(Kind::System, "benchmark", vec!["running memory, latency and integer benchmarks...".into()]), "!bench".into()),
        "!bench" => {
            let r = bench::run();
            Outcome::Entries(vec![e(
                Kind::Good,
                "benchmark",
                vec![
                    format!("memcpy bandwidth   {:>7} MB/s", r.copy_mbs),
                    format!("memory latency     {:>4}.{} ns   (random, > L3)", r.lat_ps / 1000, r.lat_ps % 1000 / 100),
                    format!("integer throughput {:>7} Mops/s", r.int_mops),
                    format!("L1 streaming       {:>7} MB/s", r.l1_mbs),
                    format!("all {} cores: integer {} Mops/s ({:.1}x), memcpy {} MB/s", r.cores, r.mt_int_mops, r.mt_int_mops as f32 / r.int_mops.max(1) as f32, r.mt_copy_mbs),
                    format!("took {} ms", r.took_ms),
                ],
            )])
        }
        "optimize" | "optimise" => Outcome::Defer(
            e(Kind::System, "optimizer", vec!["measuring baseline, then running experiments; each one is rolled back unless it wins...".into()]),
            "!optimize".into(),
        ),
        "!optimize" => {
            let r = optimize::optimize();
            Outcome::Entries(vec![e(Kind::Good, "optimizer report", r.lines)])
        }
        "tune" => {
            if rest.is_empty() {
                Outcome::Entries(vec![tunables()])
            } else {
                let mut it = rest.split_whitespace();
                let key = it.next().unwrap_or("");
                let val = it.next().unwrap_or("");
                let Some(t) = tune::find(key) else {
                    return Outcome::Entries(vec![e(Kind::Error, "tune", vec![format!("unknown tunable '{}'. Type 'tune' to list them.", key)])]);
                };
                let Some(v) = tune::parse_value(t, val) else {
                    return Outcome::Entries(vec![e(Kind::Error, "tune", vec![format!("'{}' is not a valid value for {}", val, key)])]);
                };
                match tune::apply(t.key, v, "user", "manual") {
                    Ok(from) => Outcome::Entries(vec![e(
                        Kind::Good,
                        "tune",
                        vec![format!("{}: {} -> {}", t.key, from.map(|f| tune::fmt_value(t, f)).unwrap_or("-".into()), tune::fmt_value(t, v))],
                    )]),
                    Err(err) => Outcome::Entries(vec![e(Kind::Error, "tune", vec![err])]),
                }
            }
        }
        "dev" | "remote" => {
            if rest == "crashtest" {
                // exercises crash capture and (for hot-deployed builds) rollback
                panic!("crash test requested from the command line");
            }
            if rest == "unpair" {
                crate::net::devd::unpair();
                return Outcome::Entries(vec![e(Kind::Good, "remote development", vec!["pairing revoked: remote tools must pair again".into()])]);
            }
            let mut v = crate::net::devd::describe();
            if let Some(c) = crate::last_crash() {
                v.push(format!("last crash  {}", c));
            }
            Outcome::Entries(vec![e(Kind::System, "remote development", v)])
        }
        "journal" => {
            let j = tune::JOURNAL.lock();
            let mut v: Vec<String> = j
                .iter()
                .map(|c| format!("{:>6}.{:01}s  {:<16} {:>5} -> {:<5} by {:<9} {}", c.at_ms / 1000, c.at_ms % 1000 / 100, c.key, c.from.map(|f| format!("{}", f)).unwrap_or("-".into()), c.to, c.by, c.reason))
                .collect();
            if v.is_empty() {
                v.push("no changes yet: the system is running on its boot defaults".into());
            }
            Outcome::Entries(vec![e(Kind::System, "change journal", v)])
        }
        "ai" | "juku" => {
            if rest.is_empty() {
                llm("")
            } else {
                Outcome::Ai(rest.to_string())
            }
        }
        "llm" | "local" => llm(rest),
        "learn" | "study" => learn_cmd(rest),
        "remember" => match crate::ai::knowledge::remember(rest, "user") {
            Ok(id) => Outcome::Entries(vec![e(Kind::Good, "memory", vec![format!("remembered as fact #{}; the local AI uses it from now on", id), "it is learned into the model's weights when the machine is idle (or now: 'llm learn')".into()])]),
            Err(m) => Outcome::Entries(vec![e(Kind::Warn, "memory", vec![m])]),
        },
        "forget" => match rest.trim_start_matches('#').parse::<u32>().map_err(|_| String::from("usage: forget <fact number>")).and_then(crate::ai::knowledge::forget) {
            Ok(true) => Outcome::Entries(vec![e(Kind::Good, "memory", vec![format!("fact #{} removed (it is also left out of the next learning run)", rest.trim_start_matches('#'))])]),
            Ok(false) => Outcome::Entries(vec![e(Kind::Warn, "memory", vec!["no such fact".into()])]),
            Err(m) => Outcome::Entries(vec![e(Kind::Warn, "memory", vec![m])]),
        },
        "facts" | "knowledge" if rest.starts_with("ok ") || rest.starts_with("confirm ") => {
            let n = rest.split_whitespace().nth(1).unwrap_or("").trim_start_matches('#');
            match n.parse::<u32>().map_err(|_| String::from("usage: facts ok <number>")).and_then(crate::ai::knowledge::confirm) {
                Ok(true) => Outcome::Entries(vec![e(Kind::Good, "memory", vec![format!("fact #{} confirmed; it is learned into the model when the machine is idle", n)])]),
                Ok(false) => Outcome::Entries(vec![e(Kind::Warn, "memory", vec!["no such fact".into()])]),
                Err(m) => Outcome::Entries(vec![e(Kind::Warn, "memory", vec![m])]),
            }
        }
        "facts" | "knowledge" => {
            let f = crate::ai::knowledge::facts();
            let mut v: Vec<String> = f
                .iter()
                .map(|x| {
                    let used = crate::ai::knowledge::usage(x.id).map(|u| format!(", used {}x", u.0)).unwrap_or_default();
                    let kind = match x.kind() {
                        "user" => "yours",
                        "proposed" => "unconfirmed: 'facts ok <n>'",
                        "lookup" => "encyclopedia, not trained",
                        k => k,
                    };
                    format!("#{} {}  ({}{})", x.id, x.text, kind, used)
                })
                .collect();
            if v.is_empty() {
                v.push("no facts yet: 'remember <fact>' teaches the local AI".into());
            }
            v.push(format!("plus the built-in AI-OS manual ({} entries); unused encyclopedia facts are archived after {} days", aios_engine::memory::manual().len(), crate::ai::knowledge::FORGET_DAYS));
            Outcome::Entries(vec![e(Kind::Ai, "memory", v)])
        }
        "set" => match rest.split_once('=') {
            Some((k, v)) => {
                let ok = config::set(k.trim(), v.trim());
                Outcome::Entries(vec![e(if ok { Kind::Good } else { Kind::Warn }, "config", vec![format!("{} = {} ({})", k.trim(), v.trim(), if ok { "saved" } else { "not persisted" })])])
            }
            None => Outcome::Entries(vec![e(Kind::Error, "config", vec!["usage: set key=value".into()])]),
        },
        "clear" | "cls" => Outcome::Clear,
        "reboot" | "restart" => Outcome::Reboot,
        "shutdown" | "poweroff" => Outcome::Shutdown,
        "" => Outcome::Entries(vec![]),
        _ => {
            // Juku (the local model) answers anything that isn't a command
            let local_up = crate::ai::local::status().model.is_some() || crate::ai::local::busy();
            if local_up {
                return llm(line);
            }
            if let Some(c) = intent(line) {
                let mut out = run(c);
                if let Outcome::Entries(ref mut v) = out {
                    if let Some(first) = v.first_mut() {
                        first.title = format!("{}  (understood as '{}')", first.title, c);
                    }
                }
                if let Outcome::Defer(ref mut en, _) = out {
                    en.title = format!("{}  (understood as '{}')", en.title, c);
                }
                return out;
            }
            Outcome::Entries(vec![e(
                Kind::Warn,
                "not understood (yet)",
                vec![
                    format!("'{}' isn't a command, and Juku has no model loaded.", line),
                    crate::ai::status_line(),
                    "Type 'help' for commands.".into(),
                ],
            )])
        }
    }
}

pub fn status() -> Entry {
    let s = telemetry::last();
    let m = machine();
    let mut v = vec![
        format!("load          {}%", s.load_pct),
        format!(
            "core clock    {}",
            if s.eff_mhz > 0 { format!("{} MHz (measured, APERF/MPERF)", s.eff_mhz) } else { "not observable (virtualised)".into() }
        ),
        format!("temperature   {}", s.temp_c.map(|t| format!("{} °C", t)).unwrap_or("no sensor".into())),
        format!("package power {}", s.pkg_watts_x10.map(|w| format!("{}.{} W (RAPL)", w / 10, w % 10)).unwrap_or("no sensor".into())),
        format!("memory        {} used of {}", mb(s.mem_used), mb(m.mem.total_usable)),
        format!("timer         {} Hz, idle via {}", crate::arch::apic::TICK_HZ.load(core::sync::atomic::Ordering::Relaxed), ["hlt", "mwait", "poll"][tune::IDLE_MODE.load(core::sync::atomic::Ordering::Relaxed) as usize]),
        format!("frame time    {} us", s.frame_us),
    ];
    let up = crate::time::uptime_ms() / 1000;
    v.push(format!("uptime        {}h {:02}m {:02}s (booted in {} ms)", up / 3600, up / 60 % 60, up % 60, m.boot_ms));
    e(Kind::System, "status", v)
}

pub fn hw() -> Entry {
    let m = machine();
    let mut v = vec![
        format!("machine   {}", m.product()),
        format!("cpu       {} ({} cores)", m.cpu.brand, m.cores()),
        format!("memory    {} usable", mb(m.mem.total_usable)),
        format!("display   {}x{} via UEFI GOP framebuffer (write-combining)", m.fb.width, m.fb.height),
        {
            let d = unsafe { &*(&raw const crate::uefi::DISPLAY) };
            let modes: Vec<String> = d.modes[..d.n].iter().map(|m| format!("{}x{}", m.0, m.1)).collect();
            if d.n == 0 {
                "modes     (not recorded: hot-deployed kernel)".into()
            } else {
                format!("modes     {}  | monitor prefers {}  | firmware started at {}x{}  ('set display=WxH' + reboot)", modes.join(" "), d.edid.map(|e| format!("{}x{}", e.0, e.1)).unwrap_or("? (no EDID)".into()), d.initial.0, d.initial.1)
            }
        },
        format!("firmware  {} rev {:#x}", m.firmware, m.firmware_rev),
        {
            // live: USB devices may be set up (or plugged in) after boot
            let usb = crate::drivers::xhci::keyboards();
            let kb = if usb > 0 && !m.keyboard.starts_with("USB") { "USB keyboard (xHCI) + PS/2" } else { m.keyboard };
            format!("input     {}; {} USB keyboard(s), mouse {}", kb, usb, if crate::hw::mouse::present() { "yes" } else { "no" })
        },
    ];
    if let Some(s) = &m.smbios {
        v.push(format!("bios      {} {} ({})", s.bios_vendor, s.bios_version, s.bios_date));
        for d in &s.dimms {
            v.push(format!("dimm      {}: {} MB {} MT/s {} {}", d.locator, d.size_mb, d.configured_mts.max(d.speed_mts), d.manufacturer, d.part));
        }
    }
    for d in &m.pci {
        let drv = crate::drivers::driver_for(d);
        if matches!(d.class, 0x01 | 0x02 | 0x03) || (d.class == 0x0c && d.subclass == 0x03) {
            v.push(format!("{:<9} {} [{}]", short_class(d.class), d.name(), drv));
        }
    }
    if m.is_virtual() {
        v.push(format!("note      running under a hypervisor ({})", m.cpu.hypervisor.clone().unwrap_or_default()));
    }
    e(Kind::System, "hardware", v)
}

fn short_class(c: u8) -> &'static str {
    match c {
        0x01 => "storage",
        0x02 => "network",
        0x03 => "display",
        0x0c => "usb",
        _ => "device",
    }
}

pub fn cpu() -> Entry {
    let m = machine();
    let c = &m.cpu;
    let mut v = vec![
        format!("{}", c.brand),
        format!("{} family {:#x} model {:#x} stepping {}", c.vendor, c.family, c.model, c.stepping),
        format!("{} cores, TSC {} MHz (calibrated against {}), base {} MHz, max {} MHz", m.cores(), m.tsc_hz / 1_000_000, crate::time::calibration_source(), c.base_mhz, c.max_mhz),
        format!("features: {}", c.features.join(" ")),
    ];
    for k in &c.caches {
        v.push(format!("L{} {:<11} {:>6} KB  {:>2}-way  shared by {}", k.level, k.kind, k.size_kb, k.ways, k.shared_by));
    }
    if let Some((min, nt, t)) = tune::ratio_bounds() {
        v.push(format!("ratios: min {}00 MHz, base {}00 MHz, max turbo {}00 MHz", min, nt, t));
    }
    v.push(format!("APIC: {} , LAPIC timer {} kHz", if m.x2apic { "x2APIC" } else { "xAPIC" }, m.lapic_ticks_per_ms));
    v.push(format!("AVX state {}", if m.avx_enabled { "enabled" } else { "not available" }));
    e(Kind::System, "processor", v)
}

pub fn mem() -> Entry {
    let m = machine();
    let p = crate::mm::regions::PHYS.lock();
    let (free, total, ext, largest, lost) = (p.free_bytes, p.total_bytes, p.extents(), p.largest(), p.lost_bytes);
    drop(p);
    let mut v = vec![
        format!("usable RAM        {}", mb(total)),
        format!("free              {}  in {} extents (largest {})", mb(free), ext, mb(largest)),
        format!("heap live         {}  ({} allocations so far)", mb(crate::mm::heap::ALLOCATED.load(core::sync::atomic::Ordering::Relaxed)), crate::mm::heap::ALLOCS.load(core::sync::atomic::Ordering::Relaxed)),
        format!("small-object slabs {}", mb(crate::mm::heap::SLAB_BYTES.load(core::sync::atomic::Ordering::Relaxed))),
        format!("lost (table full) {}", mb(lost)),
        format!("firmware runtime  {}", mb(m.mem.runtime_services)),
        format!("ACPI              {}", mb(m.mem.acpi)),
        format!("top of RAM        {:#x}", m.mem.top_of_ram),
        format!("page tables       {} KB (identity map, 2M/1G pages)", m.pagetable_bytes / 1024),
        format!("kernel image      {} KB at {:#x}", m.image.1 / 1024, m.image.0),
    ];
    if let Some(s) = &m.smbios {
        for d in &s.dimms {
            v.push(format!("{}: {} MB @ {} MT/s  {}", d.locator, d.size_mb, d.configured_mts.max(d.speed_mts), d.part));
        }
    }
    e(Kind::System, "memory", v)
}

pub fn pci() -> Entry {
    let m = machine();
    let v = m
        .pci
        .iter()
        .map(|d| format!("{:02x}:{:02x}.{}  {:04x}:{:04x}  {:<34} {}", d.bus, d.dev, d.func, d.vendor, d.device, d.name(), crate::drivers::driver_for(d)))
        .collect();
    e(Kind::System, &format!("{} PCI devices", m.pci.len()), v)
}

pub fn acpi() -> Entry {
    let m = machine();
    let Some(a) = &m.acpi else {
        return e(Kind::Warn, "ACPI", vec!["no ACPI tables found".into()]);
    };
    let mut v = vec![
        format!("OEM {} rev {}", a.oem, a.revision),
        format!("tables: {}", a.tables.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join(" ")),
        format!("CPUs (LAPIC ids): {:?}", a.lapic_ids),
        format!("IOAPICs: {}", a.ioapics.iter().map(|i| format!("#{} @{:#x} gsi {}", i.0, i.1, i.2)).collect::<Vec<_>>().join(", ")),
        format!("PCIe ECAM: {}", a.ecam.iter().map(|e| format!("{:#x} bus {}-{}", e.0, e.2, e.3)).collect::<Vec<_>>().join(", ")),
        format!("HPET {}  PM timer {}  8042 {}  S5 {:?}", a.hpet.map(|h| format!("{:#x}", h)).unwrap_or("-".into()), a.pm_timer_port.map(|p| format!("{:#x}", p)).unwrap_or("-".into()), a.has_8042, a.s5),
    ];
    if let Some(r) = a.reset_reg {
        v.push(format!("reset register: space {} addr {:#x} value {:#x}", r.0, r.1, r.2));
    }
    e(Kind::System, "ACPI", v)
}

pub fn tunables() -> Entry {
    let mut v = Vec::new();
    for t in tune::TUNABLES {
        let cur = (t.get)();
        let range = if t.choices.is_empty() { format!("{}..{}", t.min, t.max) } else { t.choices.join("|") };
        let risk = match t.risk {
            tune::Risk::Safe => "",
            tune::Risk::Hardware => " [hw]",
            tune::Risk::OneWay => " [one-way]",
        };
        v.push(format!("{:<17} {:<7} {:<14} {}{}", t.key, cur.map(|c| tune::fmt_value(t, c)).unwrap_or("n/a".into()), range, t.desc, risk));
    }
    v.push(String::new());
    v.push("set with: tune <key> <value>    (every change is journaled; see 'journal')".into());
    e(Kind::System, "tunables", v)
}

/// Indent JSON for display (does not validate). Objects and arrays of
/// objects are broken over lines; flat arrays stay on one line.
pub fn pretty(j: &str) -> String {
    let b: Vec<char> = j.chars().collect();
    let mut o = String::with_capacity(j.len() * 2);
    // stack of (is_object, breaks_lines)
    let mut st: Vec<(bool, bool)> = Vec::new();
    let mut in_str = false;
    let mut esc = false;
    let nl = |o: &mut String, d: usize| {
        o.push('\n');
        for _ in 0..d {
            o.push_str("  ");
        }
    };
    for i in 0..b.len() {
        let c = b[i];
        if in_str {
            o.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                o.push(c);
            }
            '{' | '[' => {
                o.push(c);
                let brk = c == '{' || matches!(b.get(i + 1), Some('{') | Some('['));
                st.push((c == '{', brk));
                if brk {
                    nl(&mut o, st.len());
                }
            }
            '}' | ']' => {
                let (_, brk) = st.pop().unwrap_or((false, false));
                if brk {
                    nl(&mut o, st.len());
                }
                o.push(c);
            }
            ',' => {
                o.push(',');
                match st.last() {
                    Some(&(_, true)) => nl(&mut o, st.len()),
                    _ => o.push(' '),
                }
            }
            ':' => o.push_str(": "),
            c => o.push(c),
        }
    }
    o
}

/// `learn`: training packages (see ai::packages, ai::school).
fn learn_cmd(rest: &str) -> Outcome {
    use crate::ai::{local, packages, school};
    let (sub, arg) = rest.trim().split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest.trim(), ""));
    let ok = |l: Vec<String>| Outcome::Entries(vec![e(Kind::Good, "learning", l)]);
    let err = |m: String| Outcome::Entries(vec![e(Kind::Error, "learning", vec![m])]);
    match sub {
        "import" | "add" => {
            if arg.is_empty() {
                return err("usage: learn import <zip, folder, .jsonl or .txt> (e.g. /aios/learn/package.zip)".into());
            }
            let (vol, path) = crate::fs::parse_path(arg);
            let vol = if arg.contains(':') { vol } else { crate::ai::knowledge::data_vol() };
            // a knowledge package (manifest.json, docs/KNOWLEDGE_PACKAGES.md):
            // checked and loaded here, in use at once
            if crate::ai::kpacks::is_knowledge(vol, &path) {
                return match crate::ai::kpacks::import(vol, &path) {
                    Ok(lines) => ok(lines),
                    Err(m) => err(m),
                };
            }
            match local::submit(local::Req::Import { vol, path }) {
                Ok(()) => ok(vec!["importing on the AI cores...".into()]),
                Err(m) => err(m),
            }
        }
        // knowledge packages
        "packages" | "know" | "knowledge" => {
            crate::ai::kpacks::ensure_loaded();
            let reg = crate::ai::kpacks::registry();
            let mut lines: Vec<String> = reg.iter().map(|e| format!("{}  {}  \"{}\"  {}  ·  {}", e.id, e.version, e.title, e.status, e.note)).collect();
            if lines.is_empty() {
                lines.push("no knowledge packages yet: copy a ZIP to /aios/know (tools/aios put x.zip /aios/know/) and 'learn import /aios/know/x.zip'".into());
            }
            for w in crate::ai::kpacks::waiting() {
                lines.push(format!("waiting: {} ('learn import {}')", w, w));
            }
            lines.push("learn show|on|off|exam|remove <id>".into());
            Outcome::Entries(vec![e(Kind::Ai, "knowledge packages", lines)])
        }
        "show" => Outcome::Entries(vec![e(Kind::Ai, "knowledge package", crate::ai::kpacks::describe(arg))]),
        "on" | "off" | "exam" => {
            let status = match sub { "on" => "on", "off" => "off", _ => "testing" };
            match crate::ai::kpacks::set_status(arg, status) {
                Ok(()) => ok(vec![match sub {
                    "on" => format!("'{}' is in use", arg),
                    "off" => format!("'{}' is not used ('learn on {}' brings it back)", arg, arg),
                    _ => format!("'{}' takes its exam again when the AI is idle (in use meanwhile)", arg),
                }]),
                Err(m) => err(m),
            }
        }
        "remove" | "delete" => match crate::ai::kpacks::remove(arg) {
            Ok(()) => ok(vec![format!("knowledge package '{}' removed", arg)]),
            Err(m) => err(m),
        },
        "use" | "start" => match local::submit(local::Req::UsePackage { id: arg.to_string() }) {
            Ok(()) => ok(vec![format!("switching to package '{}'...", arg)]),
            Err(m) => err(m),
        },
        "retire" => {
            let reason = if arg.is_empty() { "retired by the user" } else { arg };
            match local::submit(local::Req::RetirePackage { reason: reason.to_string() }) {
                Ok(()) => ok(vec!["retiring the active package...".into()]),
                Err(m) => err(m),
            }
        }
        "pause" | "stop" => {
            school::PAUSED.store(true, core::sync::atomic::Ordering::Release);
            local::kick();
            ok(vec!["learning paused (progress is saved); 'learn resume' continues".into()])
        }
        "resume" | "continue" => {
            school::PAUSED.store(false, core::sync::atomic::Ordering::Release);
            local::kick();
            ok(vec!["learning continues when the AI cores are free".into()])
        }
        "save" => match local::submit(local::Req::SaveJob) {
            Ok(()) => ok(vec!["saving the learning progress...".into()]),
            Err(m) => err(m),
        },
        "selftest" => match packages::selftest() {
            Ok(()) => {
                crate::info!("learn: package importer self-test ok");
                ok(vec!["package importer self-test ok".into()])
            }
            Err(m) => {
                crate::warn!("learn: package importer self-test FAILED: {}", m);
                err(format!("package importer self-test FAILED: {}", m))
            }
        },
        _ => {
            let v = school::view();
            let dv = crate::ai::knowledge::data_vol();
            let (ids, new) = packages::listing(dv);
            let mut l = Vec::new();
            if v.state.is_empty() {
                l.push(match school::active_id(dv) {
                    Some(id) => format!("package '{}' is active; it starts when a model is loaded", id),
                    None => "no package is being learned".into(),
                });
            } else {
                l.push(format!("{}: {}{}", v.title, v.state, if v.reason.is_empty() { String::new() } else { format!(" ({})", v.reason) }));
                if !v.phase.is_empty() {
                    l.push(v.phase.clone());
                }
                l.push(format!("step {}  ·  {} / {} examples  ·  {:.1} tokens/s  ·  about {:.1} h left", v.step, v.examples_done, v.examples_total, v.tok_s, v.eta_h));
                if v.base_score.is_finite() && v.base_score > 0.0 {
                    l.push(format!("validation loss {:.3} at the start, best {:.3}; retention {:.3} (limit {:.3}), perplexity {:.2} (limit {:.2})", v.base_score, v.best_score, v.retention.1, v.retention.2, v.ppl.1, v.ppl.2));
                }
                if let Some(m) = v.saved_ago_min {
                    l.push(format!("last saved {} min ago; versions published: {:?}", m, v.published));
                }
                for c in v.chapters.iter() {
                    l.push(format!("  {:<34} {:>4}/{:<4} pass {}  loss {:.2} -> {:.2}{}", c.name, c.trained, c.total, c.pass, c.base, c.now, if c.finished { "  finished" } else { "" }));
                }
            }
            if !ids.is_empty() {
                let shown: Vec<String> = ids.iter().map(|id| match school::retired(dv, id) { Some(_) => format!("{} (retired)", id), None => id.clone() }).collect();
                l.push(format!("imported: {}", shown.join(", ")));
            }
            if !new.is_empty() {
                l.push(format!("in /aios/learn, not imported yet: {} ('learn import /aios/learn/<name>')", new.join(", ")));
            }
            Outcome::Entries(vec![e(Kind::Ai, "learning", l)])
        }
    }
}

/// For a line that carries a secret (`wifi join <network> <password>`): how
/// many bytes may be shown (the command and the network name).
pub fn secret_prefix(line: &str) -> Option<usize> {
    let mut it = line.split_whitespace();
    let cmd = it.next()?;
    if !(cmd == "wifi" || cmd == "wlan") || it.next()? != "join" {
        return None;
    }
    let ssid = it.next()?;
    it.next()?; // there is a secret after the name
    let end = line.find(ssid)? + ssid.len();
    Some(end)
}
