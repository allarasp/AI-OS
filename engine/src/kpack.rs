//! Knowledge packages: what Juku learns without training the model.
//!
//! A package is a ZIP (or folder) with a `manifest.json` and any of:
//!
//! * `library/*.md`: texts. Split into passages at headings (and long
//!   sections at paragraphs), found by BM25 and placed in the prompt with
//!   their source. A file named `x.et.md` is Estonian.
//! * `recipes/*.jsonl`: reasoning recipes, one JSON object a line: a kind
//!   of question (`when`: sample phrasings, `keywords`), how to solve it
//!   (`steps`, `pitfalls`, `check`), worked `examples`, and a `method`:
//!   `direct` (the steps are guidance), `steps` (the model works through
//!   them and ends with an "Answer:" line) or `program` (the model writes a
//!   short JavaScript program, AI-OS runs it in a sandbox and the model
//!   answers from its output). The examples teach by imitation; for
//!   `program` their `work` is the program.
//! * `tables/*.txt`: data for the package's engines (`// data: NAME`).
//! * `engines/*.js`: Juhan engines (the `jengine` contract, with tests).
//! * `exam.jsonl`: questions with checkable answers (`must`, `not`, `split`
//!   dev / final). Juku takes it with and without the package; a package
//!   that does not help is turned off.
//!
//! The format is checked here, so the host tool (`tools/kpack.py`) and the
//! kernel accept exactly the same packages. docs/KNOWLEDGE_PACKAGES.md is
//! the author's guide.

use crate::json::{self, J};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const FORMAT: &str = "aios-knowledge/1";
/// Limits per package (text, after unpacking).
pub const MAX_TEXT: usize = 48 << 20;
pub const MAX_PASSAGE: usize = 1400;
/// A recipe is used when its texts cover this share of the question's words.
pub const RECIPE_COVER: f32 = 0.3;

#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub id: String,
    pub title: String,
    pub version: String,
    pub description: String,
    pub langs: Vec<String>,
    pub juhans: Vec<String>,
    pub license: String,
    pub sources: Vec<String>,
    pub author: String,
}

#[derive(Clone, Debug)]
pub struct Passage {
    /// "file title > section"
    pub title: String,
    pub text: String,
    pub lang: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Direct,
    Steps,
    Program,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Method::Direct => "direct",
            Method::Steps => "steps",
            Method::Program => "program",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Example {
    pub q: String,
    pub work: String,
    pub answer: String,
}

#[derive(Clone, Debug)]
pub struct Recipe {
    pub id: String,
    pub title: String,
    pub lang: String,
    pub when: Vec<String>,
    pub keywords: Vec<String>,
    /// phrases (lowercase) that pick this recipe when the question
    /// contains them: "does it follow", "can we conclude"
    pub patterns: Vec<String>,
    pub method: Method,
    pub steps: Vec<String>,
    pub pitfalls: Vec<String>,
    pub check: String,
    pub examples: Vec<Example>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Dev,
    Final,
}

#[derive(Clone, Debug)]
pub struct Case {
    pub q: String,
    pub must: Vec<Vec<String>>,
    pub not: Vec<String>,
    pub lang: String,
    pub kind: String,
    pub split: Split,
}

#[derive(Clone, Debug, Default)]
pub struct Package {
    pub manifest: Manifest,
    pub passages: Vec<Passage>,
    pub recipes: Vec<Recipe>,
    pub tables: Vec<(String, String)>,
    pub engines: Vec<(String, String)>,
    pub exam: Vec<Case>,
    /// not fatal: shown by the checker and on import
    pub warnings: Vec<String>,
}

// ------------------------------------------------------------------ parse

fn strs(v: &J) -> Vec<String> {
    match v {
        J::S(s) => alloc::vec![s.clone()],
        _ => v.arr().iter().filter_map(|x| x.s().map(String::from)).collect(),
    }
}

fn slug_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 48 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !s.starts_with('-')
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The package's files, paths relative to its root (a single top folder,
/// as zip tools often add, is removed).
pub fn strip_root(files: &mut Vec<(String, Vec<u8>)>) {
    let tops: Vec<&str> = files.iter().map(|(p, _)| p.split('/').next().unwrap_or("")).collect();
    if let Some(t) = tops.first().map(|s| s.to_string()) {
        let all_under = files.iter().all(|(p, _)| p.starts_with(&format!("{}/", t)));
        if all_under && !files.iter().any(|(p, _)| p == "manifest.json") {
            for (p, _) in files.iter_mut() {
                *p = p[t.len() + 1..].to_string();
            }
        }
    }
}

/// Read and check a package. Errors make it unusable; warnings do not.
pub fn parse(files: &[(String, Vec<u8>)]) -> Result<Package, Vec<String>> {
    let mut errs = Vec::new();
    let mut p = Package::default();
    let total: usize = files.iter().map(|(_, b)| b.len()).sum();
    if total > MAX_TEXT {
        errs.push(format!("the package is {} MB; at most {} MB", total >> 20, MAX_TEXT >> 20));
    }
    let text = |path: &str, b: &[u8], errs: &mut Vec<String>| -> Option<String> {
        match core::str::from_utf8(b) {
            Ok(s) => Some(s.trim_start_matches('\u{feff}').replace("\r\n", "\n")),
            Err(_) => {
                errs.push(format!("{}: not UTF-8 text", path));
                None
            }
        }
    };
    // manifest
    match files.iter().find(|(p, _)| p == "manifest.json") {
        None => errs.push("manifest.json is missing".into()),
        Some((_, b)) => match text("manifest.json", b, &mut errs).and_then(|t| json::parse(&t)) {
            None => errs.push("manifest.json is not valid JSON".into()),
            Some(m) => {
                if m.get("format").s() != Some(FORMAT) {
                    errs.push(format!("manifest.json: \"format\" must be \"{}\"", FORMAT));
                }
                let g = |k: &str| m.get(k).s().unwrap_or("").trim().to_string();
                p.manifest = Manifest { id: g("id"), title: g("title"), version: g("version"), description: g("description"), langs: strs(m.get("languages")), juhans: strs(m.get("juhans")), license: g("license"), sources: strs(m.get("sources")), author: g("author") };
                if !slug_ok(&p.manifest.id) {
                    errs.push("manifest.json: \"id\" must be lowercase letters, digits and dashes (at most 48)".into());
                }
                for (k, v) in [("title", &p.manifest.title), ("version", &p.manifest.version), ("description", &p.manifest.description), ("license", &p.manifest.license)] {
                    if v.is_empty() {
                        errs.push(format!("manifest.json: \"{}\" is required", k));
                    }
                }
                if p.manifest.sources.is_empty() {
                    p.warnings.push("manifest.json: no \"sources\": say where the material comes from".into());
                }
            }
        },
    }
    let default_lang = p.manifest.langs.first().cloned().unwrap_or_else(|| "en".into());
    let mut names: Vec<(String, Vec<u8>)> = files.to_vec();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, b) in &names {
        if path == "manifest.json" || path.ends_with('/') || base(path).starts_with('.') {
            continue;
        }
        let top = path.split('/').next().unwrap_or("");
        match top {
            "library" if path.ends_with(".md") || path.ends_with(".txt") => {
                if let Some(t) = text(path, b, &mut errs) {
                    let lang = if path.ends_with(".et.md") || path.ends_with(".et.txt") { "et".to_string() } else if path.ends_with(".en.md") || path.ends_with(".en.txt") { "en".to_string() } else { default_lang.clone() };
                    let n0 = p.passages.len();
                    split_doc(&t, base(path), &lang, &mut p.passages);
                    if p.passages.len() == n0 {
                        p.warnings.push(format!("{}: no text", path));
                    }
                }
            }
            "recipes" if path.ends_with(".jsonl") => {
                if let Some(t) = text(path, b, &mut errs) {
                    for (i, line) in t.lines().enumerate() {
                        if line.trim().is_empty() {
                            continue;
                        }
                        match recipe(line, &default_lang) {
                            Ok(r) => {
                                if p.recipes.iter().any(|x| x.id == r.id) {
                                    errs.push(format!("{}:{}: recipe id \"{}\" is used twice", path, i + 1, r.id));
                                }
                                p.recipes.push(r);
                            }
                            Err(e) => errs.push(format!("{}:{}: {}", path, i + 1, e)),
                        }
                    }
                }
            }
            "tables" if path.ends_with(".txt") || path.ends_with(".tsv") => {
                if let Some(t) = text(path, b, &mut errs) {
                    let name = base(path).trim_end_matches(".txt").trim_end_matches(".tsv").to_string();
                    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        errs.push(format!("{}: a table name is letters, digits and _", path));
                    }
                    p.tables.push((name, t));
                }
            }
            "engines" if path.ends_with(".js") => {
                if let Some(t) = text(path, b, &mut errs) {
                    let name = base(path).trim_end_matches(".js").to_string();
                    if !slug_ok(&name) {
                        errs.push(format!("{}: an engine name is lowercase letters, digits and -", path));
                    }
                    if !t.contains("function answer") && !t.contains("function facts") && !t.contains("function check") {
                        errs.push(format!("{}: an engine defines answer(), facts() or check()", path));
                    }
                    if crate::jengine::tests(&t).is_empty() {
                        errs.push(format!("{}: an engine needs \"// test: \" lines", path));
                    }
                    for d in t.lines().filter_map(|l| l.trim().strip_prefix("// data: ")) {
                        if !names.iter().any(|(q, _)| q.starts_with("tables/") && (base(q) == format!("{}.txt", d.trim()) || base(q) == format!("{}.tsv", d.trim()))) && !crate::jengine::TABLES.iter().any(|(n, _)| *n == d.trim()) {
                            errs.push(format!("{}: table {} is not in the package", path, d.trim()));
                        }
                    }
                    p.engines.push((name, t));
                }
            }
            _ if path == "exam.jsonl" => {
                if let Some(t) = text(path, b, &mut errs) {
                    for (i, line) in t.lines().enumerate() {
                        if line.trim().is_empty() {
                            continue;
                        }
                        match case(line, &default_lang) {
                            Ok(c) => p.exam.push(c),
                            Err(e) => errs.push(format!("exam.jsonl:{}: {}", i + 1, e)),
                        }
                    }
                }
            }
            "README.md" | "LICENSE" | "LICENSE.txt" | "NOTICE" => {}
            _ if top == "sources" || top == "tools" || top == "build" => {}
            _ => p.warnings.push(format!("{}: not part of the format, ignored", path)),
        }
    }
    if p.passages.is_empty() && p.recipes.is_empty() && p.engines.is_empty() {
        errs.push("the package has no library, recipes or engines".into());
    }
    if p.exam.len() < 20 {
        p.warnings.push(format!("exam.jsonl has {} questions: with fewer than 20 the measurement says little", p.exam.len()));
    }
    // an exam question that is also a worked example measures memory, not learning
    for c in &p.exam {
        let cq = squash(&c.q);
        for r in &p.recipes {
            if r.examples.iter().any(|e| squash(&e.q) == cq) || r.when.iter().any(|w| squash(w) == cq) {
                errs.push(format!("exam question \"{}\" is also in recipe {}: keep the exam separate", short(&c.q), r.id));
            }
        }
    }
    if errs.is_empty() {
        Ok(p)
    } else {
        Err(errs)
    }
}

fn short(s: &str) -> String {
    let t: String = s.chars().take(60).collect();
    if t.len() < s.len() { format!("{}...", t) } else { t }
}

fn squash(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn recipe(line: &str, lang: &str) -> Result<Recipe, String> {
    let j = json::parse(line).ok_or("not valid JSON")?;
    let g = |k: &str| j.get(k).s().unwrap_or("").trim().to_string();
    let id = g("id");
    if !slug_ok(&id) {
        return Err("\"id\" must be lowercase letters, digits and dashes".into());
    }
    let method = match g("method").as_str() {
        "" | "direct" => Method::Direct,
        "steps" => Method::Steps,
        "program" => Method::Program,
        m => return Err(format!("method \"{}\": use direct, steps or program", m)),
    };
    let mut examples = Vec::new();
    for e in j.get("examples").arr() {
        let x = Example { q: e.get("q").s().unwrap_or("").to_string(), work: e.get("work").s().unwrap_or("").to_string(), answer: e.get("answer").s().unwrap_or("").to_string() };
        if x.q.is_empty() || x.answer.is_empty() {
            return Err("every example needs \"q\" and \"answer\"".into());
        }
        if method == Method::Program && !x.work.contains("console.log") {
            return Err("a program example's \"work\" is JavaScript that prints its result with console.log".into());
        }
        examples.push(x);
    }
    let r = Recipe {
        title: g("title"),
        lang: if g("lang").is_empty() { lang.to_string() } else { g("lang") },
        when: strs(j.get("when")),
        keywords: strs(j.get("keywords")),
        patterns: strs(j.get("patterns")).iter().map(|p| words_of(p)).filter(|p| p.chars().count() >= 4).collect(),
        method,
        steps: strs(j.get("steps")),
        pitfalls: strs(j.get("pitfalls")),
        check: g("check"),
        examples,
        id,
    };
    if r.title.is_empty() {
        return Err("\"title\" is required".into());
    }
    if r.when.len() < 2 {
        return Err("\"when\" needs at least 2 sample questions (they decide when the recipe is used)".into());
    }
    if r.steps.is_empty() {
        return Err("\"steps\" is required".into());
    }
    if r.examples.is_empty() {
        return Err("at least one worked example is required".into());
    }
    Ok(r)
}

fn case(line: &str, lang: &str) -> Result<Case, String> {
    let j = json::parse(line).ok_or("not valid JSON")?;
    let q = j.get("q").s().unwrap_or("").trim().to_string();
    if q.is_empty() {
        return Err("\"q\" is required".into());
    }
    let must: Vec<Vec<String>> = j.get("must").arr().iter().map(strs).filter(|g| !g.is_empty()).collect();
    if must.is_empty() {
        return Err("\"must\" is required: a list of groups, each a list of accepted answers".into());
    }
    let split = match j.get("split").s().unwrap_or("final") {
        "dev" => Split::Dev,
        "final" => Split::Final,
        s => return Err(format!("split \"{}\": use dev or final", s)),
    };
    Ok(Case { q, must, not: strs(j.get("not")), lang: j.get("lang").s().unwrap_or(lang).to_string(), kind: j.get("kind").s().unwrap_or("").to_string(), split })
}

/// Markdown into passages: one per section, long sections cut at
/// paragraphs. The title path keeps the headings above.
fn split_doc(t: &str, file: &str, lang: &str, out: &mut Vec<Passage>) {
    let stem = file.split('.').next().unwrap_or(file).replace(['-', '_'], " ");
    let mut heads: Vec<(usize, String)> = Vec::new();
    let mut body = String::new();
    let flush = |heads: &[(usize, String)], body: &mut String, out: &mut Vec<Passage>| {
        let b = body.trim();
        if !b.is_empty() {
            let title = if heads.is_empty() { stem.clone() } else { heads.iter().map(|h| h.1.as_str()).collect::<Vec<_>>().join(" > ") };
            let mut cur = String::new();
            for para in b.split("\n\n") {
                if !cur.is_empty() && cur.len() + para.len() > MAX_PASSAGE {
                    out.push(Passage { title: title.clone(), text: cur.trim().to_string(), lang: lang.to_string() });
                    cur.clear();
                }
                cur.push_str(para);
                cur.push_str("\n\n");
            }
            if !cur.trim().is_empty() {
                out.push(Passage { title, text: cur.trim().to_string(), lang: lang.to_string() });
            }
        }
        body.clear();
    };
    let mut in_code = false;
    for line in t.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        }
        let level = if in_code { 0 } else { line.chars().take_while(|&c| c == '#').count() };
        if level > 0 && level <= 4 && line[level..].starts_with(' ') {
            flush(&heads, &mut body, out);
            heads.retain(|h| h.0 < level);
            heads.push((level, line[level..].trim().to_string()));
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    flush(&heads, &mut body, out);
}

// ------------------------------------------------------------------ search

const STOP: &[&str] = &[
    "the", "a", "an", "of", "to", "in", "on", "at", "is", "are", "was", "were", "be", "and", "or", "it", "its", "this", "that", "what", "which", "who", "how", "do", "does", "did", "i", "you", "for", "with", "by", "as", "from", "if", "can", "will", "there", "my", "me", "your", "we", "they", "he", "she",
    "ja", "on", "ei", "kas", "mis", "kes", "kui", "see", "et", "ka", "oli", "olen", "mul", "ma", "sa", "mida", "mille", "kuidas", "milline", "seda", "selle", "need", "nad", "või", "aga", "siis",
];

/// Words of a text for search: lowercase, numbers kept, English plural and
/// verb endings removed, long words cut to 6 letters (covers most Estonian
/// case endings: "kotletti" and "kotlette" -> "kotlet").
pub fn terms(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in s.split(|c: char| !(c.is_alphanumeric())) {
        if w.is_empty() {
            continue;
        }
        let l = w.to_lowercase();
        if STOP.contains(&l.as_str()) {
            continue;
        }
        let mut t: &str = &l;
        for suf in ["ing", "ies", "es", "ed", "s"] {
            if t.chars().count() > suf.len() + 3 && t.ends_with(suf) {
                t = &t[..t.len() - suf.len()];
                break;
            }
        }
        let t: String = t.chars().take(6).collect();
        if t.chars().count() >= 2 || t.chars().all(|c| c.is_ascii_digit()) {
            out.push(t);
        }
    }
    out
}

/// A BM25 index over a package's passages and recipes (documents 0..n).
#[derive(Clone, Debug, Default)]
pub struct Index {
    docs: Vec<Vec<(u32, u16)>>,
    len: Vec<u16>,
    vocab: hashbrown::HashMap<String, u32>,
    df: Vec<u32>,
    avg: f32,
}

impl Index {
    pub fn build(texts: &[String]) -> Index {
        let mut ix = Index::default();
        let mut total = 0usize;
        for t in texts {
            let mut tf: Vec<(u32, u16)> = Vec::new();
            let ts = terms(t);
            for w in &ts {
                let n = ix.vocab.len() as u32;
                let id = *ix.vocab.entry(w.clone()).or_insert(n);
                if id as usize == ix.df.len() {
                    ix.df.push(0);
                }
                match tf.iter_mut().find(|x| x.0 == id) {
                    Some(x) => x.1 = x.1.saturating_add(1),
                    None => tf.push((id, 1)),
                }
            }
            for (id, _) in &tf {
                ix.df[*id as usize] += 1;
            }
            total += ts.len();
            ix.len.push(ts.len().min(u16::MAX as usize) as u16);
            ix.docs.push(tf);
        }
        ix.avg = if texts.is_empty() { 1.0 } else { (total as f32 / texts.len() as f32).max(1.0) };
        ix
    }

    /// (document, score, share of the query's weight matched), best first.
    /// The share (0..1) says how much of the question the document covers.
    pub fn search(&self, query: &str, k: usize) -> Vec<(usize, f32, f32)> {
        let n = self.docs.len() as f32;
        let mut q: Vec<(u32, f32)> = Vec::new();
        let mut qw = 0.0;
        for w in terms(query) {
            // numbers change from question to question: they say nothing
            // about which text fits
            if w.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let idf = match self.vocab.get(&w) {
                Some(&id) => {
                    let df = self.df[id as usize] as f32;
                    let idf = libm::logf(1.0 + (n - df + 0.5) / (df + 0.5));
                    if !q.iter().any(|x| x.0 == id) {
                        q.push((id, idf));
                    }
                    idf
                }
                // an unknown word still counts in the question's weight, as
                // a word found in one document would
                None => libm::logf(1.0 + (n - 0.5) / 1.5),
            };
            qw += idf;
        }
        let (k1, b) = (1.2f32, 0.75f32);
        let mut out: Vec<(usize, f32, f32)> = Vec::new();
        for (d, tf) in self.docs.iter().enumerate() {
            let (mut s, mut cover) = (0.0f32, 0.0f32);
            for (id, idf) in &q {
                if let Some(&(_, f)) = tf.iter().find(|x| x.0 == *id) {
                    let f = f as f32;
                    s += idf * f * (k1 + 1.0) / (f + k1 * (1.0 - b + b * self.len[d] as f32 / self.avg));
                    cover += idf;
                }
            }
            if s > 0.0 {
                out.push((d, s, if qw > 0.0 { cover / qw } else { 0.0 }));
            }
        }
        out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(core::cmp::Ordering::Equal));
        out.truncate(k);
        out
    }
}

/// The text a recipe is found by: its title, sample questions, keywords.
pub fn recipe_text(r: &Recipe) -> String {
    format!("{} {} {}", r.title, r.when.join(" "), r.keywords.join(" "))
}

/// The question without an instruction about the answer's form ("(End
/// with a line ...)", "Answer in one word."): those words say nothing
/// about which method fits.
pub fn core_question(q: &str) -> &str {
    let t = q.trim_end();
    for mark in ["\n(End with", "\n(Lõpeta", " (End with", " (Lõpeta"] {
        if let Some(i) = t.rfind(mark) {
            return &t[..i];
        }
    }
    t
}

/// A recipe for a question: the one whose sample questions fit it best,
/// if it fits clearly (covers enough of the question and beats the next).
pub fn best_recipe<'a>(recipes: &'a [Recipe], ix: &Index, q: &str, lang: &str) -> Option<(&'a Recipe, f32)> {
    let lang_ok = |r: &Recipe| r.lang == "any" || r.lang == lang || recipes_have_no_lang(recipes, lang);
    // a recipe's pattern in the question decides (the longest pattern; on a
    // tie, the better search score)
    let sq = words_of(q);
    let mut best: Option<(usize, usize)> = None;
    for (i, r) in recipes.iter().enumerate().filter(|(_, r)| lang_ok(r)) {
        if let Some(n) = r.patterns.iter().filter(|p| sq.contains(p.as_str())).map(|p| p.chars().count()).max() {
            if best.map(|b| n > b.1).unwrap_or(true) {
                best = Some((i, n));
            } else if best.map(|b| n == b.1).unwrap_or(false) {
                let hits = ix.search(q, recipes.len());
                let sc = |k: usize| hits.iter().find(|h| h.0 == k).map(|h| h.1).unwrap_or(0.0);
                if sc(i) > sc(best.unwrap().0) {
                    best = Some((i, n));
                }
            }
        }
    }
    if let Some((i, _)) = best {
        return Some((&recipes[i], 1.0));
    }
    let hits = ix.search(q, 4);
    let ok: Vec<&(usize, f32, f32)> = hits.iter().filter(|h| recipes.get(h.0).map(|r| r.lang == "any" || r.lang == lang || recipes_have_no_lang(recipes, lang)).unwrap_or(false)).collect();
    let first = ok.first()?;
    let second = ok.get(1).map(|h| h.1).unwrap_or(0.0);
    if first.2 >= RECIPE_COVER && first.1 >= 1.15 * second {
        Some((&recipes[first.0], first.2))
    } else {
        None
    }
}

/// Lowercase, punctuation to spaces, single spaces, with a space at both
/// ends (so patterns match whole words).
fn words_of(s: &str) -> String {
    let mut o = String::from(" ");
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_alphanumeric() || c == '%' {
            o.push(c);
        } else if !o.ends_with(' ') {
            o.push(' ');
        }
    }
    if !o.ends_with(' ') {
        o.push(' ');
    }
    o
}

fn recipes_have_no_lang(recipes: &[Recipe], lang: &str) -> bool {
    !recipes.iter().any(|r| r.lang == lang)
}

/// What the model is told about a recipe (in the prompt's facts).
pub fn recipe_prompt(r: &Recipe, pkg: &str) -> String {
    let mut s = format!("Method for this kind of question ({}, from the knowledge package {}):", r.title, pkg);
    for (i, st) in r.steps.iter().enumerate() {
        s.push_str(&format!("\n{}. {}", i + 1, st));
    }
    if !r.pitfalls.is_empty() {
        s.push_str(&format!("\nCommon mistakes: {}", r.pitfalls.join("; ")));
    }
    if !r.check.is_empty() {
        s.push_str(&format!("\nCheck: {}", r.check));
    }
    for e in r.examples.iter().take(2) {
        s.push_str(&format!("\nWorked example. Question: {}", e.q));
        if !e.work.is_empty() {
            s.push_str(&format!("\nWork: {}", e.work));
        }
        s.push_str(&format!("\nAnswer: {}", e.answer));
    }
    s
}

// ------------------------------------------------------------------ grading

/// Lowercase, digit groups joined ("1 024", "1,024"), decimal commas as
/// points, punctuation as spaces except inside numbers and . / ^ : between
/// characters ("9.9", "5/8", "2^10", "1:15").
pub fn norm(s: &str) -> String {
    let c: Vec<char> = s.to_lowercase().replace(['\u{a0}', '\u{202f}'], " ").replace(['’', '‘'], "'").chars().collect();
    let mut out = String::new();
    let n = c.len();
    let mut i = 0;
    while i < n {
        let ch = c[i];
        let prev = if i > 0 { c[i - 1] } else { ' ' };
        let next = c.get(i + 1).copied().unwrap_or(' ');
        // thousands separator: digit [ ,] three digits and no fourth
        if (ch == ' ' || ch == ',') && prev.is_ascii_digit() && i + 3 < n + 1 && c.get(i + 1..i + 4).map(|g| g.iter().all(|x| x.is_ascii_digit())).unwrap_or(false) && !c.get(i + 4).map(|x| x.is_ascii_digit()).unwrap_or(false) && (ch == ' ' || !c.get(i + 4).map(|x| *x == '.').unwrap_or(false)) {
            // "1,5" stays a decimal (only one digit after the comma)
            i += 1;
            continue;
        }
        if ch == ',' && prev.is_ascii_digit() && next.is_ascii_digit() {
            out.push('.');
        } else if ch.is_alphanumeric() || ch == '\'' && prev.is_alphanumeric() && next.is_alphanumeric() {
            out.push(ch);
        } else if matches!(ch, '.' | '/' | '^' | ':' | '%') && prev.is_alphanumeric() && (next.is_alphanumeric() || ch == '%') {
            out.push(ch);
        } else if ch == '-' && next.is_ascii_digit() && !prev.is_alphanumeric() {
            out.push('-');
        } else {
            out.push(' ');
        }
        i += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The part of an answer that is graded: after the last "Answer:" /
/// "Vastus:", if there is one, else all of it.
pub fn segment(answer: &str) -> String {
    let l = answer.to_lowercase();
    let mut at = None;
    for m in ["answer:", "vastus:", "final answer:", "lõplik vastus:"] {
        if let Some(i) = l.rfind(m) {
            if at.map(|(j, _)| i > j).unwrap_or(true) {
                at = Some((i, m.len()));
            }
        }
    }
    match at {
        Some((i, k)) => answer[i + k..].to_string(),
        None => answer.to_string(),
    }
}

/// Numbers in normalised text, fractions as their value ("3/28").
pub fn numbers(t: &str) -> Vec<f64> {
    let mut v = Vec::new();
    for w in t.split(' ') {
        let w = w.trim_end_matches(['.', ':', '%']);
        let lead: String = w.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '/').collect();
        if lead.is_empty() {
            continue;
        }
        if let Some((a, b)) = lead.split_once('/') {
            if let (Ok(a), Ok(b)) = (a.parse::<f64>(), b.parse::<f64>()) {
                if b != 0.0 {
                    v.push(a / b);
                }
                continue;
            }
        }
        if let Ok(x) = lead.trim_end_matches('.').parse::<f64>() {
            v.push(x);
        }
    }
    v
}

fn matches(seg: &str, alt: &str) -> bool {
    if let Some(n) = alt.strip_prefix('#') {
        let Ok(x) = n.trim().parse::<f64>() else { return false };
        let tol = 1e-9 + 0.002 * x.abs().max(1.0);
        return numbers(seg).iter().any(|y| (y - x).abs() <= tol);
    }
    let a = norm(alt);
    if a.is_empty() {
        return false;
    }
    // whole words: " a " in " seg "
    format!(" {} ", seg).contains(&format!(" {} ", a))
}

/// Is `answer` right for `case`? Every `must` group needs one accepted
/// answer, and nothing in `not` may appear.
pub fn grade(c: &Case, answer: &str) -> bool {
    let seg = norm(&segment(answer));
    c.must.iter().all(|g| g.iter().any(|a| matches(&seg, a))) && !c.not.iter().any(|a| matches(&seg, a))
}

/// The exam question as asked (both with and without the package): the
/// final answer on its own line, so it can be graded.
pub fn exam_question(c: &Case) -> String {
    if c.lang == "et" {
        format!("{}\n(Lõpeta reaga „Vastus: <lõplik vastus>”.)", c.q)
    } else {
        format!("{}\n(End with a line \"Answer: <final answer>\".)", c.q)
    }
}

/// Parse an exam line (for the host tool).
pub fn parse_case(line: &str) -> Result<Case, String> {
    case(line, "en")
}
