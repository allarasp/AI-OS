//! Learning from verified results (ROADMAP phase F), the record on disk.
//!
//! Juku practises the JavaScript tasks of `aios_engine::practice` while the
//! machine is idle (the AI cores write, the UI core tests in QuickJS with
//! no natives, 32 MB and 3 s). Files in /aios/practice:
//!
//! * `verified.jsonl`: solutions that passed every test, with their task
//!   and the version that wrote them: the training material.
//! * `attempts.tsv`: task, version, attempt, result, time, why it failed.
//! * `scores.tsv`: the held-out score of a version (one greedy attempt per
//!   held task): model, version, passed, total, the tasks passed.
//! * `trained.tsv`: training runs: version made, parent, solutions used,
//!   verdict.
use aios_engine::practice::{self as pr, Task, Verdict};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

pub const DIR: &str = "/aios/practice";
const MEM: usize = 32 << 20;
const BUDGET_MS: u64 = 3000;
/// Verified solutions needed for a training run (it starts when every
/// task was tried by the active version and some solutions are new).
pub const BATCH: usize = 20;
/// Attempts per task and version (the first, then two repairs).
pub const ATTEMPTS: usize = 3;

fn path(f: &str) -> String {
    format!("{}/{}", DIR, f)
}

fn read(f: &str) -> String {
    crate::fs::read(super::knowledge::data_vol(), &path(f)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn append(f: &str, line: &str) {
    let vol = super::knowledge::data_vol();
    let _ = crate::fs::mkdir(vol, DIR);
    let mut t = read(f);
    t.push_str(line.trim_end());
    t.push('\n');
    let _ = super::knowledge::write_file(vol, &path(f), t.as_bytes());
}

pub fn task(id: &str) -> Option<Task> {
    pr::tasks().into_iter().find(|t| t.id == id)
}

/// On the UI core: run `code` against the task's tests.
pub fn test(task: &Task, code: &str) -> Verdict {
    let mut js = crate::js::Js::new(MEM);
    let out = js.eval(&pr::script(code, &task.tests), "practice.js", BUDGET_MS);
    pr::verdict(out.as_deref().map_err(|e| e.as_str()), &task.tests)
}

/// (task id, prompt, answer) of every verified solution.
pub fn verified() -> Vec<(String, String, String)> {
    pr::read_records(&read("verified.jsonl"))
}

pub fn add_verified(task: &Task, code: &str, attempt: usize, v: u32) {
    append("verified.jsonl", &pr::record_line(task, code, attempt, v));
}

pub fn add_attempt(task: &str, v: u32, attempt: usize, ok: bool, ms: u64, why: &str) {
    append("attempts.tsv", &format!("{}\t{}\t{}\t{}\t{}\t{}", task, v, attempt, if ok { "pass" } else { "fail" }, ms, why.replace(['\t', '\n'], " ").chars().take(300).collect::<String>()));
}

/// The next training task to practise with version `v`: not solved yet,
/// not tried by `v` yet.
pub fn next_task(v: u32) -> Option<Task> {
    let solved: Vec<String> = verified().into_iter().map(|r| r.0).collect();
    let att = read("attempts.tsv");
    let tried: Vec<&str> = att.lines().filter_map(|l| {
        let p: Vec<&str> = l.split('\t').collect();
        (p.len() >= 2 && p[1].parse::<u32>().ok() == Some(v)).then_some(p[0])
    }).collect();
    pr::tasks().into_iter().find(|t| !t.held && !solved.contains(&t.id) && !tried.contains(&t.id.as_str()))
}

/// The held-out score of version `v`: (passed, total).
pub fn score(model: &str, v: u32) -> Option<(usize, usize)> {
    read("scores.tsv").lines().rev().find_map(|l| {
        let p: Vec<&str> = l.split('\t').collect();
        (p.len() >= 4 && p[0] == model && p[1].parse::<u32>().ok() == Some(v)).then(|| (p[2].parse().unwrap_or(0), p[3].parse().unwrap_or(0)))
    })
}

pub fn record_score(model: &str, v: u32, passed: &[String], total: usize) {
    append("scores.tsv", &format!("{}\t{}\t{}\t{}\t{}", model, v, passed.len(), total, passed.join(",")));
}

/// Solutions used by the training runs so far.
pub fn trained_count() -> usize {
    read("trained.tsv").lines().filter_map(|l| l.split('\t').nth(2)?.parse().ok()).max().unwrap_or(0)
}

/// The training run that made `v` (parent version, verdict), if any.
pub fn trained_from(v: u32) -> Option<(u32, String)> {
    read("trained.tsv").lines().rev().find_map(|l| {
        let p: Vec<&str> = l.split('\t').collect();
        (p.len() >= 4 && p[0].parse::<u32>().ok() == Some(v)).then(|| (p[1].parse().unwrap_or(0), p[3].to_string()))
    })
}

pub fn record_training(v: u32, parent: u32, used: usize, verdict: &str) {
    append("trained.tsv", &format!("{}\t{}\t{}\t{}", v, parent, used, verdict.replace(['\t', '\n'], " ")));
}

/// For `practice`: what Juku practised and how its versions score.
pub fn describe(model: &str) -> Vec<String> {
    let all = pr::tasks();
    let train = all.iter().filter(|t| !t.held).count();
    let held = all.len() - train;
    let ver = verified();
    let att = read("attempts.tsv");
    let tries = att.lines().count();
    let fixed = read("verified.jsonl").lines().filter(|l| !l.contains("\"attempt\":1,")).count();
    let mut out = vec![
        format!("JavaScript: {} of {} practice tasks solved and verified by their tests ({} attempts; {} solved only after a repair)", ver.len(), train, tries, fixed),
        format!("{} more tasks are held out: they measure each version and are never trained on", held),
    ];
    let sc = read("scores.tsv");
    for l in sc.lines().filter(|l| l.starts_with(&format!("{}\t", model))) {
        let p: Vec<&str> = l.split('\t').collect();
        if p.len() >= 4 {
            let v: u32 = p[1].parse().unwrap_or(0);
            let how = match trained_from(v) {
                Some((parent, verdict)) => format!(" (trained from {} on verified solutions: {})", super::exam::name(parent), verdict),
                None => String::new(),
            };
            out.push(format!("  {}: {} of {} held-out tasks{}", super::exam::name(v), p[2], p[3], how));
        }
    }
    let new = ver.len().saturating_sub(trained_count());
    out.push(format!("{} verified solutions not trained on yet; a training run starts when every task was tried (at least {} solutions)", new, BATCH));
    out.push("'practice now' starts at once; 'set ai_practice=off' stops practising".into());
    out
}
