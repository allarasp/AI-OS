//! Juku's exam on this machine (ROADMAP decision 8): the score of every
//! learned version, which one to examine next, and which one is best. The
//! exam itself is `aios_engine::exam` (the host runs the same code); the
//! runner is in `local.rs` (it needs the loaded model).
//!
//! Scores live in `/aios/adapters/exam.tsv`, one line per model, version
//! (0 = the model without an adapter) and exam: when the exam's cases
//! change, its id changes and every version is examined again.
use super::knowledge as kn;
use crate::sys::sync::IrqLock;
use aios_engine::exam::Score;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const PATH: &str = "/aios/adapters/exam.tsv";
/// A new version must beat the active one by more than this many points
/// to replace it (the exam is greedy, so this is noise, not chance).
pub const MARGIN: f32 = 2.0;

#[derive(Clone)]
pub struct Mark {
    pub model: String,
    pub v: u32,
    pub exam: String,
    pub score: Score,
    pub when: String,
}

static MARKS: IrqLock<Option<Vec<Mark>>> = IrqLock::new(None);
/// The exam running now: (version, cases done, cases)
pub static RUNNING: IrqLock<Option<(u32, usize, usize)>> = IrqLock::new(None);

/// The exam's id: its name and a hash of its cases.
pub fn exam_id() -> String {
    let mut h: u32 = 0x811c9dc5;
    for b in aios_engine::exam::OS_SKILLS.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x01000193);
    }
    format!("os-skills-{:08x}", h)
}

pub fn marks() -> Vec<Mark> {
    let mut g = MARKS.lock();
    if g.is_none() {
        let t = crate::fs::read(kn::data_vol(), PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        *g = Some(
            t.lines()
                .filter_map(|l| {
                    let p: Vec<&str> = l.split('\t').collect();
                    Some(Mark { model: p.first()?.to_string(), v: p.get(1)?.parse().ok()?, exam: p.get(2)?.to_string(), score: Score::from_text(p.get(3)?)?, when: p.get(4).unwrap_or(&"").to_string() })
                })
                .collect(),
        );
    }
    g.as_ref().unwrap().clone()
}

/// Save a finished exam (replaces an older score of the same exam).
pub fn record(model: &str, v: u32, score: Score) {
    let id = exam_id();
    let mut all = marks();
    all.retain(|m| !(m.model == model && m.v == v && m.exam == id));
    all.push(Mark { model: model.into(), v, exam: id, score, when: super::agent::now_text().unwrap_or_default() });
    let mut s = String::new();
    for m in &all {
        s.push_str(&format!("{}\t{}\t{}\t{}\t{}\n", m.model, m.v, m.exam, m.score.to_text(), m.when.replace(['\t', '\n'], " ")));
    }
    *MARKS.lock() = Some(all);
    let _ = kn::write_file(kn::data_vol(), PATH, s.as_bytes());
}

/// The score of version `v` (0: no adapter) in the current exam.
pub fn score(model: &str, v: u32) -> Option<Score> {
    let id = exam_id();
    marks().into_iter().rev().find(|m| m.model == model && m.v == v && m.exam == id).map(|m| m.score)
}

/// The versions that may be active: the model alone (0), then the active
/// and kept versions, newest first.
pub fn candidates(model: &str) -> Vec<u32> {
    let mut v: Vec<u32> = kn::versions().into_iter().filter(|x| x.model == model && (x.status == "active" || x.status == "kept")).map(|x| x.v).collect();
    v.reverse();
    v.insert(0, 0);
    v
}

/// The active version (0: none).
pub fn active(model: &str) -> u32 {
    kn::active_version(model).map(|v| v.v).unwrap_or(0)
}

/// What to examine next: the active version, then the model alone (the
/// reference), then the other versions, newest first.
pub fn next_unscored(model: &str) -> Option<u32> {
    let a = active(model);
    let mut order = alloc::vec![a];
    order.extend(candidates(model).into_iter().filter(|&v| v != a));
    order.into_iter().find(|&v| score(model, v).is_none())
}

/// The best scored version (the newest of equals).
pub fn best(model: &str) -> Option<(u32, Score)> {
    let mut best: Option<(u32, Score)> = None;
    // newest first, the model alone last: the first of equals wins
    let c = candidates(model);
    for &v in c.iter().skip(1).chain(c.first()) {
        if let Some(s) = score(model, v) {
            if best.map(|(_, b)| s.points() > b.points()).unwrap_or(true) {
                best = Some((v, s));
            }
        }
    }
    best
}

/// After an exam: the version that should be active, if not the current
/// one. Only when the active version is scored too, and the best beats it
/// by more than the margin.
pub fn better_choice(model: &str) -> Option<(u32, Score, Score)> {
    let a = active(model);
    let now = score(model, a)?;
    let (b, bs) = best(model)?;
    (b != a && bs.points() > now.points() + MARGIN).then_some((b, bs, now))
}

pub fn name(v: u32) -> String {
    if v == 0 {
        "the model alone".into()
    } else {
        format!("v{}", v)
    }
}

pub fn describe(model: &str) -> Vec<String> {
    let mut out = alloc::vec![format!("Juku's exam {} (48 OS-skills cases): the best version stays active", exam_id())];
    if let Some((v, i, n)) = *RUNNING.lock() {
        out.push(format!("running now: {}, case {} of {}", name(v), i + 1, n));
    }
    let a = active(model);
    let vs = kn::versions();
    for v in candidates(model) {
        let status = if v == a { "active" } else { "kept" };
        let note = vs.iter().find(|x| x.v == v).map(|x| x.note.clone()).unwrap_or_default();
        let note = if note.is_empty() { String::new() } else { format!("  ({})", note.chars().take(48).collect::<String>()) };
        match score(model, v) {
            Some(s) => out.push(format!("{} {}: {}{}", name(v), status, s.describe(), note)),
            None => out.push(format!("{} {}: not examined yet{}", name(v), status, note)),
        }
    }
    out.push("'llm exam run [vN|base]' examines now; 'llm use vN|base' picks a version by hand".into());
    out
}
