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
        *g = Some(Memory::load(&text));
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
/// for a question): kept as verified facts with the source named, so they
/// are used in later answers (also offline) and trained like the user's
/// own. Already known texts are not added twice; at most 300 such facts.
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

/// Facts for retrieval (all, with ids), cloned.
pub fn all_facts() -> Vec<Fact> {
    facts()
}

/// Hybrid retrieval with embeddings computed by the caller's model.
pub fn search_hybrid(query: &str, q: &[f32], embs: &[(u32, Vec<f32>)], k: usize) -> String {
    with_mem(|m| {
        let hits = m.search_hybrid(query, q, embs, k);
        Memory::format(&hits)
    })
}

// ------------------------------------------------- Claude's answers
//
// What Claude answered is kept so the local model can look it up later
// (the same question is not paid for twice). It is reference material in
// the prompt, never training data.

pub const CLAUDE_PATH: &str = "/aios/memory/claude.tsv";

fn clean_field(s: &str) -> String {
    s.replace('\t', " ").replace('\n', " / ")
}

pub fn add_claude_answer(q: &str, a: &str) {
    let (q, a) = (q.trim(), a.trim());
    if q.is_empty() || a.len() < 2 {
        return;
    }
    let vol = data_vol();
    let mut t = crate::fs::read(vol, CLAUDE_PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let a: String = a.chars().take(1500).collect();
    t.push_str(&format!("{}\t{}\n", clean_field(q), clean_field(&a)));
    // keep the newest 500
    let lines: Vec<&str> = t.lines().collect();
    let keep = if lines.len() > 500 { lines[lines.len() - 500..].join("\n") + "\n" } else { t.clone() };
    let _ = write_file(vol, CLAUDE_PATH, keep.as_bytes());
}

pub fn claude_answers() -> Vec<(String, String)> {
    let t = crate::fs::read(data_vol(), CLAUDE_PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    t.lines().filter_map(|l| l.split_once('\t')).map(|(q, a)| (q.to_string(), a.replace(" / ", "\n"))).collect()
}

fn content_words(s: &str) -> Vec<String> {
    let mut w: Vec<String> = s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 2).map(|w| w.to_lowercase()).collect();
    w.sort();
    w.dedup();
    w
}

/// The earlier Claude answer whose question shares most of its words with
/// `query` (at least 60 %).
pub fn claude_lookup(query: &str) -> Option<(String, String)> {
    let qw = content_words(query);
    let mut best: Option<(f32, (String, String))> = None;
    for (q, a) in claude_answers() {
        let w = content_words(&q);
        let shared = qw.iter().filter(|x| w.contains(x)).count() as f32;
        let overlap = if qw.is_empty() || w.is_empty() { 0.0 } else { shared / (qw.len().max(w.len()) as f32) };
        let score = overlap;
        if score >= 0.6 && best.as_ref().map(|b| score > b.0).unwrap_or(true) {
            best = Some((score, (q, a)));
        }
    }
    best.map(|b| b.1)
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
    let r = with_mem(|m| m.remove(id));
    save_mem()?;
    Ok(r)
}

pub fn facts() -> Vec<Fact> {
    with_mem(|m| m.facts.clone())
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

/// Verified facts that the active adapter has not learned yet.
pub fn unlearned(model: &str) -> Vec<Fact> {
    let known: Vec<u32> = active_version(model).map(|v| v.facts).unwrap_or_default();
    facts().into_iter().filter(|f| f.verified && !known.contains(&f.id)).collect()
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
