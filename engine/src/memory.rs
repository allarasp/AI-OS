//! Persistent knowledge memory: verified facts with their source, found by
//! BM25 lexical retrieval and placed in the prompt. Facts are exact,
//! available immediately, auditable and individually removable (the main
//! defence against poisoning); weight training consolidates them slowly.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Debug)]
pub struct Fact {
    pub id: u32,
    pub text: String,
    pub source: String,
    /// confirmed by the user or by an independent check
    pub verified: bool,
    pub uses: u32,
}

impl Fact {
    /// What kind of record this is, from its source: `user` (stated by the
    /// user), `proposed` (picked up in conversation, unconfirmed until the
    /// user confirms), `lookup` (from an encyclopedia article), `manual`
    /// (the built-in AI-OS manual), `lesson` (a correction).
    pub fn kind(&self) -> &'static str {
        match self.source.as_str() {
            "manual" => "manual",
            "lesson" => "lesson",
            "conversation" if !self.verified => "proposed",
            s if s.starts_with("Wikipedia") => "lookup",
            _ => "user",
        }
    }
    /// Trained into the model by idle learning: what the user stated or
    /// confirmed, and lessons. Lookups and the manual are only retrieved
    /// (a lookup is often off-topic; the manual changes with the system).
    pub fn trainable(&self) -> bool {
        self.verified && matches!(self.kind(), "user" | "lesson")
    }
}

/// The built-in AI-OS manual (`data/aios_manual.txt`): one entry per line,
/// `#` comments. Retrieved like facts, never stored or trained.
pub const MANUAL: &str = include_str!("../data/aios_manual.txt");
/// Manual entries get ids from here on (stored facts stay far below).
pub const MANUAL_ID: u32 = 1_000_000;

pub fn manual() -> Vec<Fact> {
    MANUAL
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .enumerate()
        .map(|(i, l)| Fact { id: MANUAL_ID + i as u32, text: l.into(), source: "manual".into(), verified: true, uses: 0 })
        .collect()
}

#[derive(Default)]
pub struct Memory {
    pub facts: Vec<Fact>,
    next: u32,
}

fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() || c == '/' || c == '.' || c == '_' || c == '-' {
            for l in c.to_lowercase() {
                cur.push(l);
            }
        } else if !cur.is_empty() {
            out.push(core::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    // trim trailing punctuation from tokens like "7700." or "folder."
    for w in out.iter_mut() {
        while w.ends_with('.') || w.ends_with('-') {
            w.pop();
        }
    }
    out.retain(|w| !w.is_empty() && !STOP.contains(&w.as_str()));
    out
}

/// The same word in another form: equal, or one starts with the other and
/// the shorter has at least 5 letters (Estonian case endings:
/// klaviatuur/klaviatuuri, paigutus/paigutust; English plurals).
pub fn same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (s, l) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    s.chars().count() >= 5 && l.starts_with(s)
}

const STOP: &[&str] = &["the", "a", "an", "is", "are", "of", "to", "in", "on", "and", "or", "what", "which", "how", "do", "does", "i", "it", "for", "my", "me", "tell", "that", "this", "be", "can", "with", "from", "by", "at", "as", "its"];

impl Memory {
    pub fn add(&mut self, text: &str, source: &str, verified: bool) -> u32 {
        let t = text.trim();
        if let Some(f) = self.facts.iter_mut().find(|f| f.text == t) {
            f.verified |= verified;
            return f.id;
        }
        self.next += 1;
        self.facts.push(Fact { id: self.next, text: t.into(), source: source.into(), verified, uses: 0 });
        self.next
    }

    /// Never hand out ids up to `id` again (ids of forgotten facts may be
    /// listed as learned by an adapter version).
    pub fn reserve(&mut self, id: u32) {
        if id < MANUAL_ID {
            self.next = self.next.max(id);
        }
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let n = self.facts.len();
        self.facts.retain(|f| f.id != id);
        self.facts.len() != n
    }

    /// The best facts for `query` (BM25), at most `k`, above `min_score`.
    pub fn search(&self, query: &str, k: usize, min_score: f32) -> Vec<(f32, &Fact)> {
        let q = words(query);
        if q.is_empty() || self.facts.is_empty() {
            return Vec::new();
        }
        let docs: Vec<Vec<String>> = self.facts.iter().map(|f| words(&f.text)).collect();
        let n = docs.len() as f32;
        let avg = docs.iter().map(|d| d.len()).sum::<usize>() as f32 / n;
        let (k1, b) = (1.2f32, 0.75f32);
        // document frequency of each query word (with the same matching)
        let df: Vec<f32> = q.iter().map(|w| docs.iter().filter(|d| d.iter().any(|x| same_word(w, x))).count() as f32).collect();
        let mut scored: Vec<(f32, &Fact)> = docs
            .iter()
            .zip(&self.facts)
            .map(|(d, f)| {
                let mut s = 0.0;
                for (w, &dfw) in q.iter().zip(&df) {
                    let tf = d.iter().filter(|x| same_word(w, x)).count() as f32;
                    if tf == 0.0 {
                        continue;
                    }
                    let idf = libm::logf(1.0 + (n - dfw + 0.5) / (dfw + 0.5));
                    s += idf * tf * (k1 + 1.0) / (tf + k1 * (1.0 - b + b * d.len() as f32 / avg));
                }
                (s, f)
            })
            .filter(|(s, _)| *s >= min_score)
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(core::cmp::Ordering::Equal));
        scored.truncate(k);
        scored
    }

    /// Hybrid retrieval: BM25 (exact words, names, numbers) blended with
    /// cosine similarity of embeddings (meaning: "CPU" finds "processor").
    /// `embs` holds unit vectors for some facts by id; `q` the query's.
    pub fn search_hybrid(&self, query: &str, q: &[f32], embs: &[(u32, Vec<f32>)], k: usize) -> Vec<(f32, &Fact)> {
        let lex = self.search(query, self.facts.len(), 0.0);
        let lmax = lex.iter().map(|x| x.0).fold(0f32, f32::max).max(1e-6);
        let mut cos: Vec<(u32, f32)> = embs.iter().map(|(id, e)| (*id, e.iter().zip(q).map(|(a, b)| a * b).sum::<f32>())).collect();
        // centre cosine scores: decoder embeddings are all fairly similar,
        // what matters is how far a fact stands out from the rest
        let mean = if cos.is_empty() { 0.0 } else { cos.iter().map(|c| c.1).sum::<f32>() / cos.len() as f32 };
        let cmax = cos.iter().map(|c| c.1 - mean).fold(0f32, f32::max).max(1e-6);
        for c in cos.iter_mut() {
            c.1 = ((c.1 - mean) / cmax).max(0.0);
        }
        let mut scored: Vec<(f32, &Fact)> = self
            .facts
            .iter()
            .map(|f| {
                let l = lex.iter().find(|x| x.1.id == f.id).map(|x| x.0 / lmax).unwrap_or(0.0);
                let c = cos.iter().find(|x| x.0 == f.id).map(|x| x.1).unwrap_or(0.0);
                (0.5 * l + 0.5 * c, f)
            })
            .filter(|(s, _)| *s >= 0.35)
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(core::cmp::Ordering::Equal));
        scored.truncate(k);
        scored
    }

    /// Prompt text for a list of facts, or empty.
    pub fn format(hits: &[(f32, &Fact)]) -> String {
        if hits.is_empty() {
            return String::new();
        }
        let mut s = String::from("Facts from this system's memory (use them when relevant):\n");
        for (_, f) in hits {
            s.push_str(&format!("- {}{}\n", f.text, if f.verified { "" } else { " (unconfirmed)" }));
        }
        s
    }

    /// System-prompt text with the relevant facts, or empty.
    pub fn context(&self, query: &str, k: usize) -> String {
        let hits = self.search(query, k, 1.0);
        if hits.is_empty() {
            return String::new();
        }
        let mut s = String::from("Facts from this system's verified memory (use them when relevant):\n");
        for (_, f) in hits {
            s.push_str(&format!("- {}\n", f.text));
        }
        s
    }

    /// One fact per line: `id<TAB>verified<TAB>source<TAB>text`. The
    /// built-in manual is not saved.
    pub fn save(&self) -> String {
        let mut s = String::new();
        for f in self.facts.iter().filter(|f| f.source != "manual") {
            s.push_str(&format!("{}\t{}\t{}\t{}\n", f.id, if f.verified { 1 } else { 0 }, f.source.replace('\t', " "), f.text.replace(['\t', '\n'], " ")));
        }
        s
    }

    pub fn load(text: &str) -> Memory {
        let mut m = Memory::default();
        for l in text.lines() {
            let p: Vec<&str> = l.splitn(4, '\t').collect();
            if p.len() == 4 {
                let id = p[0].parse().unwrap_or(0);
                m.facts.push(Fact { id, text: p[3].into(), source: p[2].into(), verified: p[1] == "1", uses: 0 });
                m.next = m.next.max(id);
            }
        }
        m
    }
}

/// Facts from a reference text (an encyclopedia introduction): its first
/// `max` sentences, each made to stand alone by naming the subject. A dot
/// after a number ("1265. aastal", Estonian ordinals) or before a lowercase
/// letter does not end a sentence.
pub fn source_facts(title: &str, text: &str, max: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut i = 0;
    let mut depth = 0i32;
    while i < chars.len() && out.len() < max {
        let c = chars[i];
        cur.push(if c == '\n' { ' ' } else { c });
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ => {}
        }
        // "O.S.", "J. R.": a single letter before the dot is an abbreviation
        let initial = i > 0 && chars[i - 1].is_alphabetic() && (i < 2 || !chars[i - 2].is_alphabetic());
        let end = match c {
            '\n' => true,
            '.' | '!' | '?' if depth > 0 || initial => false,
            '.' | '!' | '?' => {
                let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
                let prev_digit = i > 0 && chars[i - 1].is_ascii_digit();
                let spaced = chars.get(i + 1).map(|c| c.is_whitespace()).unwrap_or(true);
                spaced && !prev_digit && next.map(|n| n.is_uppercase() || n.is_ascii_digit()).unwrap_or(true)
            }
            _ => false,
        };
        if end {
            depth = 0;
        }
        if end || i + 1 == chars.len() {
            let s = cur.split_whitespace().collect::<Vec<_>>().join(" ");
            cur.clear();
            let n = s.chars().count();
            if (25..=320).contains(&n) && !s.ends_with(':') && !s.contains("...") && !s.contains('…') {
                let lower = s.to_lowercase();
                // the title's last word (a person's surname) names the subject
                let key = title.split('(').next().unwrap_or(title).split(|c: char| c == ' ' || c == ',').filter(|w| !w.is_empty()).last().unwrap_or(title).to_lowercase();
                out.push(if lower.contains(&key.chars().take(4).collect::<String>()) { s } else { format!("{}: {}", title, s) });
            }
        }
        i += 1;
    }
    out
}

// ------------------------------------------------------------ answer cache

/// A question reduced to its words (lowercase, punctuation dropped), for
/// recognising the same question asked again.
pub fn normalize_question(s: &str) -> String {
    let mut out = String::new();
    for w in s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(w.chars().flat_map(|c| c.to_lowercase()));
    }
    out
}

/// Words whose answer changes with time or with the machine's state: such
/// a question is never answered from an earlier answer.
const TIME_WORDS: &[&str] = &[
    // English
    "now", "today", "tonight", "tomorrow", "yesterday", "current", "currently", "latest", "recent", "recently", "news",
    "weather", "forecast", "price", "prices", "cost", "time", "date", "week", "month", "year", "score", "status", "running",
    "temperature", "load", "free", "memory", "cpu", "disk", "network", "battery", "my", "me", "mine", "this", "here",
    // Estonian
    "nüüd", "täna", "praegu", "homme", "eile", "hetkel", "viimased", "viimane", "uudised", "ilm", "ilma", "ilmateade",
    "hind", "hinnad", "hinda", "kell", "kuupäev", "nädal", "nädalal", "kuu", "aasta", "olek", "temperatuur", "mälu",
    "protsessor", "ketas", "võrk", "minu", "mu", "mind", "see", "siin",
];

pub fn time_dependent(question: &str) -> bool {
    let q = normalize_question(question);
    q.split(' ').any(|w| TIME_WORDS.contains(&w) || w.chars().any(|c| c.is_ascii_digit()) && w.len() == 4)
}

/// May an answer to `question` be reused later? Only standalone questions
/// of a few words whose answer does not depend on time or on this machine.
pub fn cacheable(question: &str) -> bool {
    let q = normalize_question(question);
    q.split(' ').count() >= 3 && q.chars().count() <= 200 && !time_dependent(question)
}
