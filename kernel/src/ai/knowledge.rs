//! What the local AI knows and how it got there: the fact memory, the
//! registry of trained adapter versions, and the live state of a learning
//! run (shown by the Learning Center). Shared by the UI core and the AI
//! cores, so everything sits behind locks and is cloned out.

use crate::sys::sync::IrqLock;
use aios_engine::memory::{Fact, Memory};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const MEMORY_PATH: &str = "/aios/memory/facts.tsv";
pub const ADAPTER_DIR: &str = "/aios/adapters";
pub const REGISTRY_PATH: &str = "/aios/adapters/registry.tsv";

static MEM: IrqLock<Option<Memory>> = IrqLock::new(None);

/// Volume for AI data: the one holding /aios/models, else volume 0.
pub fn data_vol() -> usize {
    super::local::find_models().first().map(|m| m.0).unwrap_or(0)
}

fn mkdirs(vol: usize, path: &str) {
    let mut d = String::new();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    for p in &parts[..parts.len().saturating_sub(1)] {
        d.push('/');
        d.push_str(p);
        let _ = crate::fs::mkdir(vol, &d);
    }
}

pub fn write_file(vol: usize, path: &str, data: &[u8]) -> Result<(), String> {
    mkdirs(vol, path);
    crate::fs::write(vol, path, data)
}

fn with_mem<R>(f: impl FnOnce(&mut Memory) -> R) -> R {
    let mut g = MEM.lock();
    if g.is_none() {
        let text = crate::fs::read(data_vol(), MEMORY_PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let mut m = Memory::load(&text);
        // ids of forgotten facts are not reused: versions list learned ids
        // (the registry is read without the memory lock held)
        drop(g);
        let used = versions().iter().flat_map(|v| v.facts.clone()).max().unwrap_or(0);
        let stats = with_stats(|v| v.iter().map(|x| x.0).filter(|&i| i < aios_engine::memory::MANUAL_ID).max().unwrap_or(0));
        m.reserve(used.max(stats));
        g = MEM.lock();
        if g.is_some() {
            return f(g.as_mut().unwrap());
        }
        // the built-in manual: retrieved like facts, never saved or trained
        m.facts.extend(aios_engine::memory::manual());
        *g = Some(m);
    }
    f(g.as_mut().unwrap())
}

fn save_mem() -> Result<(), String> {
    let text = with_mem(|m| m.save());
    write_file(data_vol(), MEMORY_PATH, text.as_bytes())
}

/// A fact stated by the user (verified by definition).
pub fn remember(text: &str, source: &str) -> Result<u32, String> {
    let t = text.trim();
    if t.len() < 8 {
        return Err("that is too short to be a fact".into());
    }
    let id = with_mem(|m| m.add(t, source, true));
    save_mem()?;
    Ok(id)
}

/// A fact the local model picked up in conversation: kept unconfirmed
/// (used in answers, marked as such; not trained) until the user confirms.
pub fn propose(text: &str) -> Result<u32, String> {
    let t = text.trim();
    if t.len() < 8 || t.len() > 400 {
        return Err("a fact must be one sentence".into());
    }
    let id = with_mem(|m| m.add(t, "conversation", false));
    save_mem()?;
    Ok(id)
}

/// Facts taken from a reference source (an encyclopedia article looked up
/// for a question): kept with the source named, so they are used in later
/// answers (also offline). They are not trained (an article is often off
/// the question's topic) and are archived when unused for FORGET_DAYS.
/// Already known texts are not added twice; at most 300 such facts.
pub fn add_from_source(texts: &[String], source: &str) -> Vec<u32> {
    let n = with_mem(|m| m.facts.iter().filter(|f| f.source.starts_with("Wikipedia")).count());
    if n >= 300 || texts.is_empty() {
        return Vec::new();
    }
    let ids: Vec<u32> = with_mem(|m| {
        let before = m.facts.len();
        let ids = texts.iter().map(|t| m.add(t, source, true)).collect::<Vec<_>>();
        if m.facts.len() == before {
            Vec::new()
        } else {
            ids
        }
    });
    if !ids.is_empty() {
        let _ = save_mem();
    }
    ids
}

/// The user confirms a fact (it becomes training material).
pub fn confirm(id: u32) -> Result<bool, String> {
    let r = with_mem(|m| match m.facts.iter_mut().find(|f| f.id == id) {
        Some(f) => {
            f.verified = true;
            true
        }
        None => false,
    });
    save_mem()?;
    Ok(r)
}

/// Records for retrieval (stored facts and the manual), cloned.
pub fn all_facts() -> Vec<Fact> {
    with_mem(|m| m.facts.clone())
}

/// Hybrid retrieval with embeddings computed by the caller's model. The
/// records it returns count as used (forgetting keeps what is used).
pub fn search_hybrid(query: &str, q: &[f32], embs: &[(u32, Vec<f32>)], k: usize) -> String {
    let (text, ids) = with_mem(|m| {
        let hits = m.search_hybrid(query, q, embs, k);
        (Memory::format(&hits), hits.iter().map(|h| h.1.id).collect::<Vec<u32>>())
    });
    touch(&ids);
    text
}

// ------------------------------------------- usage and forgetting

/// Per record: id, times used, day first seen, day last used (days since
/// 1970). A separate file, so facts.tsv keeps its format.
pub const STATS_PATH: &str = "/aios/memory/stats.tsv";
/// Encyclopedia facts not used for this many days are archived.
pub const FORGET_DAYS: u32 = 60;
pub const ARCHIVE_PATH: &str = "/aios/memory/archive.tsv";

static STATS: IrqLock<Option<Vec<(u32, u32, u32, u32)>>> = IrqLock::new(None);

fn today() -> u32 {
    (crate::time::wall_now() / 86_400) as u32
}

fn with_stats<R>(f: impl FnOnce(&mut Vec<(u32, u32, u32, u32)>) -> R) -> R {
    let mut g = STATS.lock();
    if g.is_none() {
        let t = crate::fs::read(data_vol(), STATS_PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        *g = Some(
            t.lines()
                .filter_map(|l| {
                    let p: Vec<u32> = l.split('\t').filter_map(|x| x.parse().ok()).collect();
                    (p.len() == 4).then(|| (p[0], p[1], p[2], p[3]))
                })
                .collect(),
        );
    }
    f(g.as_mut().unwrap())
}

fn save_stats() {
    let s = with_stats(|v| v.iter().map(|(a, b, c, d)| format!("{}\t{}\t{}\t{}\n", a, b, c, d)).collect::<String>());
    let _ = write_file(data_vol(), STATS_PATH, s.as_bytes());
}

/// Records were put into a prompt.
pub fn touch(ids: &[u32]) {
    if ids.is_empty() || crate::time::wall_now() < 1_600_000_000 {
        return;
    }
    let d = today();
    with_stats(|v| {
        for &id in ids {
            match v.iter_mut().find(|x| x.0 == id) {
                Some(x) => {
                    x.1 += 1;
                    x.3 = d;
                }
                None => v.push((id, 1, d, d)),
            }
        }
    });
    save_stats();
}

/// Times used and the last day, per record id.
pub fn usage(id: u32) -> Option<(u32, u32)> {
    with_stats(|v| v.iter().find(|x| x.0 == id).map(|x| (x.1, x.3)))
}

/// Forgetting: encyclopedia facts unused for FORGET_DAYS days move to the
/// archive (kept as text, out of retrieval). The user's facts and lessons
/// are never archived. Returns how many were archived.
pub fn sweep() -> usize {
    if crate::time::wall_now() < 1_600_000_000 {
        return 0;
    }
    let d = today();
    let lookups: Vec<Fact> = facts().into_iter().filter(|f| f.kind() == "lookup").collect();
    let mut old = Vec::new();
    with_stats(|v| {
        for f in &lookups {
            match v.iter().find(|x| x.0 == f.id) {
                // first seen now: the clock starts today
                None => v.push((f.id, 0, d, d)),
                Some(x) if d.saturating_sub(x.3) > FORGET_DAYS => old.push(f.clone()),
                Some(_) => {}
            }
        }
        v.retain(|x| !old.iter().any(|f| f.id == x.0));
    });
    if !old.is_empty() {
        let vol = data_vol();
        let mut a = crate::fs::read(vol, ARCHIVE_PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        for f in &old {
            a.push_str(&format!("{}\t{}\t{}\tarchived on day {}, unused for {} days\n", f.id, f.source.replace('\t', " "), f.text.replace(['\t', '\n'], " "), d, FORGET_DAYS));
            with_mem(|m| m.remove(f.id));
        }
        let _ = write_file(vol, ARCHIVE_PATH, a.as_bytes());
        let _ = save_mem();
        crate::info!("memory: {} unused encyclopedia facts archived", old.len());
    }
    save_stats();
    old.len()
}

fn content_words(s: &str) -> Vec<String> {
    let mut w: Vec<String> = s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 2).map(|w| w.to_lowercase()).collect();
    w.sort();
    w.dedup();
    w
}

// ------------------------------------------------- examples from usage

pub const EXAMPLES_PATH: &str = "/aios/memory/examples.tsv";

/// A question and an answer the user rated good: training material.
pub fn add_example(q: &str, a: &str) -> Result<usize, String> {
    let vol = data_vol();
    let mut t = crate::fs::read(vol, EXAMPLES_PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let clean = |s: &str| s.replace('\\', "\\\\").replace('\t', " ").replace('\n', "\\n");
    t.push_str(&format!("{}\t{}\n", clean(q), clean(a)));
    write_file(vol, EXAMPLES_PATH, t.as_bytes())?;
    Ok(t.lines().count())
}

pub fn examples() -> Vec<(String, String)> {
    let t = crate::fs::read(data_vol(), EXAMPLES_PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let un = |s: &str| {
        let mut o = String::new();
        let mut esc = false;
        for c in s.chars() {
            match (esc, c) {
                (true, 'n') => {
                    o.push('\n');
                    esc = false;
                }
                (true, c) => {
                    o.push(c);
                    esc = false;
                }
                (false, '\\') => esc = true,
                (false, c) => o.push(c),
            }
        }
        o
    };
    t.lines().filter_map(|l| l.split_once('\t')).map(|(q, a)| (un(q), un(a))).collect()
}

pub fn forget(id: u32) -> Result<bool, String> {
    if id >= aios_engine::memory::MANUAL_ID {
        return Err("that is part of the built-in AI-OS manual (docs: engine/data/aios_manual.txt)".into());
    }
    let r = with_mem(|m| m.remove(id));
    save_mem()?;
    Ok(r)
}

/// The stored facts (the user's, lookups, lessons), without the manual.
pub fn facts() -> Vec<Fact> {
    with_mem(|m| m.facts.iter().filter(|f| f.kind() != "manual").cloned().collect())
}

/// Facts relevant to `query` (lexical only), ready for the prompt.
pub fn context(query: &str) -> String {
    with_mem(|m| m.context(query, 3))
}

// ------------------------------------------------------------ versions

#[derive(Clone, Default)]
pub struct Version {
    pub v: u32,
    /// active, kept, rejected, rolled-back
    pub status: String,
    pub model: String,
    pub facts: Vec<u32>,
    pub step: usize,
    pub knowledge: (f32, f32),
    pub retention: (f32, f32),
    pub ppl: (f32, f32),
    pub minutes: f32,
    pub note: String,
}

static VERSIONS: IrqLock<Option<Vec<Version>>> = IrqLock::new(None);

fn parse_versions(t: &str) -> Vec<Version> {
    let f = |s: &str| s.parse::<f32>().unwrap_or(0.0);
    t.lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('\t').collect();
            if p.len() < 13 {
                return None;
            }
            Some(Version {
                v: p[0].parse().ok()?,
                status: p[1].into(),
                model: p[2].into(),
                facts: p[3].split(',').filter_map(|x| x.parse().ok()).collect(),
                step: p[4].parse().unwrap_or(0),
                knowledge: (f(p[5]), f(p[6])),
                retention: (f(p[7]), f(p[8])),
                ppl: (f(p[9]), f(p[10])),
                minutes: f(p[11]),
                note: p[12].into(),
            })
        })
        .collect()
}

pub fn versions() -> Vec<Version> {
    let mut g = VERSIONS.lock();
    if g.is_none() {
        let t = crate::fs::read(data_vol(), REGISTRY_PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        *g = Some(parse_versions(&t));
    }
    g.as_ref().unwrap().clone()
}

pub fn save_versions(v: Vec<Version>) -> Result<(), String> {
    let mut s = String::new();
    for x in &v {
        let ids: Vec<String> = x.facts.iter().map(|i| i.to_string()).collect();
        s.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:.3}\t{:.3}\t{:.1}\t{}\n",
            x.v, x.status, x.model, ids.join(","), x.step, x.knowledge.0, x.knowledge.1, x.retention.0, x.retention.1, x.ppl.0, x.ppl.1, x.minutes, x.note.replace(['\t', '\n'], " ")
        ));
    }
    *VERSIONS.lock() = Some(v);
    write_file(data_vol(), REGISTRY_PATH, s.as_bytes())
}

pub fn active_version(model: &str) -> Option<Version> {
    versions().into_iter().filter(|v| v.status == "active" && v.model == model).last()
}

pub fn adapter_path(v: u32) -> String {
    format!("{}/v{}.gguf", ADAPTER_DIR, v)
}

// ------------------------------------------------------- learning state

#[derive(Clone, Default)]
pub struct LearnState {
    pub active: bool,
    pub phase: String,
    pub step: usize,
    pub total: usize,
    pub losses: Vec<f32>,
    pub replay_losses: Vec<f32>,
    /// (step, knowledge, retention, ppl, within budget)
    pub evals: Vec<(usize, f32, f32, f32, bool)>,
    pub base: Option<(f32, f32, f32)>,
    pub budget: (f32, f32),
    pub facts: usize,
    pub samples: usize,
    pub verdict: String,
    pub started_ms: u64,
    pub finished_ms: u64,
}

pub static LEARN: IrqLock<LearnState> = IrqLock::new(LearnState {
    active: false,
    phase: String::new(),
    step: 0,
    total: 0,
    losses: Vec::new(),
    replay_losses: Vec::new(),
    evals: Vec::new(),
    base: None,
    budget: (0.0, 0.0),
    facts: 0,
    samples: 0,
    verdict: String::new(),
    started_ms: 0,
    finished_ms: 0,
});

pub fn learn_state() -> LearnState {
    LEARN.lock().clone()
}

/// Trainable facts (`Fact::trainable`: the user's own, confirmed, and
/// lessons) that the active adapter has not learned yet.
pub fn unlearned(model: &str) -> Vec<Fact> {
    let known: Vec<u32> = active_version(model).map(|v| v.facts).unwrap_or_default();
    facts().into_iter().filter(|f| f.trainable() && !known.contains(&f.id)).collect()
}

pub fn describe_versions() -> Vec<String> {
    let v = versions();
    if v.is_empty() {
        return alloc::vec!["no learning runs yet ('llm learn' after 'remember <fact>')".into()];
    }
    v.iter()
        .rev()
        .take(8)
        .map(|x| {
            format!(
                "v{} {}: {} facts, knowledge {:.2}->{:.2}, retention {:.2}->{:.2}, ppl {:.1}->{:.1}, {:.0} min{}",
                x.v, x.status, x.facts.len(), x.knowledge.0, x.knowledge.1, x.retention.0, x.retention.1, x.ppl.0, x.ppl.1, x.minutes,
                if x.note.is_empty() { String::new() } else { format!(" ({})", x.note) }
            )
        })
        .collect()
}
