//! Juhans: Juku's specialist profiles (ROADMAP decision 10, phase C).
//!
//! A Juhan is a profile, not an agent: a role text added to the end of
//! Juku's system prompt, keywords for routing, and a test set
//! (`data/juhans/<id>.jsonl`, the exam's format). Native code picks one
//! Juhan per request from the keywords (no language-model router); the
//! model then answers once, with that Juhan's role. `general` adds nothing.
use crate::memory::same_word;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const REGISTRY: &str = include_str!("../data/juhans.txt");

#[derive(Clone, Debug)]
pub struct Juhan {
    pub id: String,
    pub name: String,
    pub keywords: Vec<String>,
    /// the text added to the system prompt (empty for `general`)
    pub role: String,
    /// "active", or "archived" (did not beat General on its test set:
    /// routing skips it, its record stays)
    pub status: String,
}

/// The Juhans of a registry text (`[id]`, then `name:`, `keywords:`,
/// `role:` lines; `#` comments).
pub fn parse(text: &str) -> Vec<Juhan> {
    let mut out: Vec<Juhan> = Vec::new();
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with('#') || l.is_empty() {
            continue;
        }
        if let Some(id) = l.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            out.push(Juhan { id: id.trim().into(), name: id.trim().into(), keywords: Vec::new(), role: String::new(), status: "active".into() });
            continue;
        }
        let Some(j) = out.last_mut() else { continue };
        if let Some(v) = l.strip_prefix("name:") {
            j.name = v.trim().into();
        } else if let Some(v) = l.strip_prefix("keywords:") {
            j.keywords = v.split(',').map(|k| k.trim().to_lowercase()).filter(|k| !k.is_empty()).collect();
        } else if let Some(v) = l.strip_prefix("role:") {
            j.role = v.trim().into();
        } else if let Some(v) = l.strip_prefix("status:") {
            j.status = v.trim().into();
        }
    }
    out
}

pub fn builtin() -> Vec<Juhan> {
    parse(REGISTRY)
}

/// The test set of a built-in Juhan (the exam's JSONL format).
pub fn tests(id: &str) -> &'static str {
    match id {
        "aios" => include_str!("../data/juhans/aios.jsonl"),
        "rust" => include_str!("../data/juhans/rust.jsonl"),
        "web" => include_str!("../data/juhans/web.jsonl"),
        "math" => include_str!("../data/juhans/math.jsonl"),
        "net" => include_str!("../data/juhans/net.jsonl"),
        "hw" => include_str!("../data/juhans/hw.jsonl"),
        "et" => include_str!("../data/juhans/et.jsonl"),
        "research" => include_str!("../data/juhans/research.jsonl"),
        "test" => include_str!("../data/juhans/test.jsonl"),
        _ => "",
    }
}

/// The question's words, lowercase; a hyphenated word also gives its
/// first part (Estonian endings after a hyphen: CSS-iga, LED-ile).
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in s.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_' || c == '#')).filter(|w| !w.is_empty()) {
        let w = w.to_lowercase();
        if let Some((head, _)) = w.split_once('-') {
            if !head.is_empty() {
                out.push(head.to_string());
            }
        }
        out.push(w);
    }
    // a percent sign is a word of its own (15%, 25 %)
    if s.contains('%') {
        out.push("%".to_string());
    }
    out
}

/// How well a question matches a Juhan's keywords: a phrase (two or more
/// words) found in the question counts 2, a word 1. Keywords of 4 or more
/// letters also match longer forms (juku/jukule; kaabel/kaabli does not),
/// shorter ones only exactly (js, ip, cpu, led).
pub fn score(q: &str, j: &Juhan) -> f32 {
    keyword_score(q, &j.keywords)
}

/// `score` for any keyword list (lowercase keywords; Juhans and skills).
pub fn keyword_score(q: &str, keywords: &[String]) -> f32 {
    let lq = format!(" {} ", words(q).join(" "));
    let qw = words(q);
    let mut s = 0.0;
    for k in keywords {
        if k.contains(' ') {
            if lq.contains(&format!(" {} ", k)) || lq.contains(&format!(" {}", k)) {
                s += 2.0;
            }
        } else if k.chars().count() < 4 {
            if qw.iter().any(|w| w == k) {
                s += 1.0;
            }
        } else if qw.iter().any(|w| w.starts_with(k.as_str()) || same_word(w, k)) {
            s += 1.0;
        }
    }
    s
}

/// The Juhan for a question: the best keyword score among the active
/// Juhans; `general` when no keyword matches or two Juhans tie (an unclear request gets no special
/// role rather than a wrong one). Returns its index and the score.
pub fn route(q: &str, js: &[Juhan]) -> (usize, f32) {
    let general = js.iter().position(|j| j.id == "general").unwrap_or(0);
    let mut best = (general, 0.0f32);
    let mut tie = false;
    for (i, j) in js.iter().enumerate() {
        if i == general || j.status == "archived" {
            continue;
        }
        let s = score(q, j);
        if s > best.1 {
            best = (i, s);
            tie = false;
        } else if s > 0.0 && s == best.1 {
            tie = true;
        }
    }
    if tie || best.1 == 0.0 {
        (general, 0.0)
    } else {
        best
    }
}

/// The system prompt for a Juhan: Juku's prompt with the role after it.
pub fn system(base: &str, j: &Juhan) -> String {
    if j.role.is_empty() {
        base.to_string()
    } else {
        format!("{}\n\n# Your role for this request: {}\n{}", base.trim_end(), j.name, j.role)
    }
}
