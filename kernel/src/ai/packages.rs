//! Training packages: material the user gives the local AI to learn from.
//!
//! A package is a ZIP archive, a folder or a single JSONL / text file. The
//! importer reads it (the original is never changed), recognises what is
//! training data and what is evaluation data, removes duplicates, refuses
//! training examples that also appear in the evaluation data, and writes a
//! compact copy to `/aios/learn/<id>/data.jsonl`, which the learning job
//! (`school`) works from.
//!
//! Understood formats, best first (a package that has the first kind is
//! read only in that kind, since packages often hold the same material in
//! several renderings):
//! 1. chat JSONL: `{"messages":[{"role","content"},...]}` per line, with
//!    optional `split` (train / validation / eval / test / final),
//!    `chapter` and `paired_case`; also prompt/response, instruction/output
//!    and question/answer objects;
//! 2. `Q: ... / A: ...` text blocks.
//!
//! Folders named audit, source*, original*, tools or scripts are skipped:
//! they hold reports, builder inputs and earlier versions, not the data.

use crate::sys::json::{self, Node};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Split {
    Train,
    /// used to choose checkpoints and to decide what to learn
    Val,
    /// kept out of every decision; only reported
    Final,
}

impl Split {
    fn code(self) -> &'static str {
        match self {
            Split::Train => "t",
            Split::Val => "v",
            Split::Final => "f",
        }
    }
    fn from_code(s: &str) -> Split {
        match s {
            "v" => Split::Val,
            "f" => Split::Final,
            _ => Split::Train,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Conv {
    pub chapter: u16,
    pub split: Split,
    /// (role, content): user / assistant / tool
    pub msgs: Vec<(String, String)>,
}

#[derive(Clone, Default, Debug)]
pub struct Package {
    pub id: String,
    pub title: String,
    pub source: String,
    pub sha256: String,
    pub chapters: Vec<String>,
    pub convs: Vec<Conv>,
    /// what the importer did (shown in the Learning Center)
    pub notes: Vec<String>,
}

impl Package {
    pub fn count(&self, ch: Option<u16>, sp: Split) -> usize {
        self.convs.iter().filter(|c| c.split == sp && ch.map(|x| x == c.chapter).unwrap_or(true)).count()
    }
}

pub const ROOT: &str = "/aios/learn";

// ------------------------------------------------------------------ zip

const MAX_TOTAL: usize = 256 << 20;
const MAX_ENTRY: usize = 64 << 20;

/// The files of a ZIP archive (stored or deflated), names and contents.
pub fn unzip(z: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let u16at = |i: usize| -> Result<usize, String> { z.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(|| "zip: truncated".to_string()) };
    let u32at = |i: usize| -> Result<usize, String> { z.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| "zip: truncated".to_string()) };
    if z.len() < 22 {
        return Err("zip: too short".into());
    }
    let lo = z.len().saturating_sub(22 + 65535);
    let eocd = (lo..=z.len() - 22).rev().find(|&i| z[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]).ok_or("zip: no end of central directory (not a ZIP file?)")?;
    let n = u16at(eocd + 10)?;
    let mut p = u32at(eocd + 16)?;
    let mut out = Vec::new();
    let mut total = 0usize;
    for _ in 0..n {
        if u32at(p)? != 0x0201_4b50 {
            return Err("zip: bad central directory".into());
        }
        let method = u16at(p + 10)?;
        let csize = u32at(p + 20)?;
        let usize_ = u32at(p + 24)?;
        let (nl, el, cl) = (u16at(p + 28)?, u16at(p + 30)?, u16at(p + 32)?);
        let local = u32at(p + 42)?;
        let name = String::from_utf8_lossy(z.get(p + 46..p + 46 + nl).ok_or("zip: truncated name")?).into_owned();
        p += 46 + nl + el + cl;
        if name.ends_with('/') {
            continue;
        }
        if usize_ > MAX_ENTRY || total + usize_ > MAX_TOTAL {
            return Err(format!("zip: {} is too large ({} MB unpacked)", name, usize_ >> 20));
        }
        if u32at(local)? != 0x0403_4b50 {
            return Err(format!("zip: bad local header for {}", name));
        }
        let start = local + 30 + u16at(local + 26)? + u16at(local + 28)?;
        let data = z.get(start..start + csize).ok_or_else(|| format!("zip: {} is truncated", name))?;
        let body = match method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_ENTRY).map_err(|_| format!("zip: {} does not inflate", name))?,
            m => return Err(format!("zip: {} uses compression method {} (only stored and deflate are supported)", name, m)),
        };
        total += body.len();
        out.push((name, body));
    }
    Ok(out)
}

// --------------------------------------------------------------- import

fn skipped_dir(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    parts[..parts.len().saturating_sub(1)].iter().any(|d| {
        let d = d.to_ascii_lowercase();
        d.starts_with("audit") || d.starts_with("source") || d.starts_with("original") || d == "tools" || d.starts_with("script") || d.starts_with("__macosx") || d.starts_with('.')
    })
}

fn stem(path: &str) -> &str {
    let f = path.rsplit('/').next().unwrap_or(path);
    let f = f.strip_suffix(".jsonl").or_else(|| f.strip_suffix(".txt")).or_else(|| f.strip_suffix(".json")).unwrap_or(f);
    f.strip_suffix(".qa").unwrap_or(f)
}

const EVAL_WORDS: [&str; 6] = ["eval", "hindamine", "test", "valid", "holdout", "final"];

/// A file name's split, chapter label and readable chapter name.
fn name_info(path: &str) -> (Option<Split>, Option<u32>, String) {
    let s = stem(path);
    let l = s.to_ascii_lowercase();
    let split = if l.contains("valid") {
        Some(Split::Val)
    } else if l.contains("final") || l.contains("test") || l.contains("holdout") {
        Some(Split::Final)
    } else if l.contains("eval") || l.contains("hindamine") {
        Some(Split::Val)
    } else if l.contains("train") || l.contains("treening") {
        Some(Split::Train)
    } else {
        None
    };
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    let num = digits.parse().ok();
    let mut name = s.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_' || c == '-' || c == ' ').to_string();
    for suf in ["_treening", "_train", "_training", "_hindamine", "_eval", "_evaluation", "_test", "_validation", "_valid"] {
        if let Some(n) = name.strip_suffix(suf) {
            name = n.to_string();
        }
    }
    (split, num, name.replace('_', " "))
}

fn msg_of(n: &Node) -> Option<(String, String)> {
    let role = n.get("role")?.str()?.to_ascii_lowercase();
    let content = match n.get("content") {
        Some(c) if c.str().is_some() => c.str()?.to_string(),
        // [{"type":"text","text":...}] content
        Some(c) => c.arr().iter().filter_map(|p| p.get("text").and_then(|t| t.str())).collect::<Vec<_>>().join(""),
        None => return None,
    };
    let role = match role.as_str() {
        "user" | "human" => "user",
        "assistant" | "gpt" | "model" | "bot" => "assistant",
        "tool" | "function" | "ipython" => "tool",
        // system prompts belong to the runtime, which has its own
        "system" => return Some(("system".into(), content)),
        _ => return None,
    };
    Some((role.into(), content))
}

/// One JSON record as a conversation.
fn conv_of(r: &Node) -> Option<Vec<(String, String)>> {
    if let Some(m) = r.get("messages").or_else(|| r.get("conversations")) {
        let mut v: Vec<(String, String)> = m.arr().iter().filter_map(msg_of).filter(|x| x.0 != "system").collect();
        if v.is_empty() {
            // ShareGPT: {"from","value"}
            v = m.arr().iter().filter_map(|x| {
                let role = match x.get("from")?.str()? { "human" | "user" => "user", "gpt" | "assistant" => "assistant", _ => return None };
                Some((role.to_string(), x.get("value")?.str()?.to_string()))
            }).collect();
        }
        return Some(v);
    }
    let pick = |keys: &[&str]| keys.iter().find_map(|k| r.get(k).and_then(|v| v.str()).map(String::from));
    let q = pick(&["prompt", "question", "instruction", "input", "q"])?;
    let a = pick(&["response", "answer", "output", "completion", "a"])?;
    // alpaca: instruction + input
    let q = match (r.get("instruction").and_then(|v| v.str()), r.get("input").and_then(|v| v.str())) {
        (Some(i), Some(x)) if !x.trim().is_empty() => format!("{}\n\n{}", i, x),
        _ => q,
    };
    Some(alloc::vec![("user".into(), q), ("assistant".into(), a)])
}

fn valid(msgs: &[(String, String)]) -> Result<(), &'static str> {
    if msgs.len() < 2 {
        return Err("fewer than two turns");
    }
    if msgs[0].0 != "user" {
        return Err("does not start with the user");
    }
    if msgs.last().map(|m| m.0.as_str()) != Some("assistant") {
        return Err("does not end with an answer");
    }
    if msgs.iter().any(|m| m.1.trim().is_empty()) {
        return Err("an empty turn");
    }
    let total: usize = msgs.iter().map(|m| m.1.len()).sum();
    if total > 6000 {
        return Err("longer than 6000 characters");
    }
    Ok(())
}

fn content_key(msgs: &[(String, String)]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for (r, c) in msgs {
        for b in r.bytes().chain([0u8]).chain(c.split_whitespace().flat_map(|w| w.bytes().chain([b' ']))).chain([1u8]) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// Q:/A: blocks (blank-line separated; answers may span lines).
fn qa_blocks(text: &str) -> Vec<Vec<(String, String)>> {
    aios_engine::train::parse_qa(&text.replace("\r\n", "\n")).into_iter().map(|s| alloc::vec![("user".into(), s.prompt), ("assistant".into(), s.response)]).collect()
}

/// Build a package from named files (a ZIP's entries, a folder's files).
pub fn build(title: &str, source: &str, files: &[(String, Vec<u8>)]) -> Result<Package, String> {
    let mut pkg = Package { title: title.into(), source: source.into(), ..Default::default() };
    let mut skipped_files = 0;
    // chapter label -> index; names from file names
    let mut ch_index: BTreeMap<String, u16> = BTreeMap::new();
    let mut ch_names: BTreeMap<u32, String> = BTreeMap::new();
    for (path, _) in files.iter() {
        if skipped_dir(path) {
            continue;
        }
        if let (_, Some(n), name) = name_info(path) {
            if !name.is_empty() && !name.to_ascii_lowercase().starts_with("combined") {
                ch_names.entry(n).or_insert(name);
            }
        }
    }
    let mut chapter = |label: String, pkg: &mut Package| -> u16 {
        if let Some(&i) = ch_index.get(&label) {
            return i;
        }
        let i = pkg.chapters.len() as u16;
        pkg.chapters.push(label.clone());
        ch_index.insert(label, i);
        i
    };
    let mut raw: Vec<(u16, Split, Vec<(String, String)>)> = Vec::new();
    let mut invalid: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut chat_files = 0;
    // 1. chat JSONL
    for (path, data) in files.iter() {
        if skipped_dir(path) || !(path.ends_with(".jsonl") || path.ends_with(".json")) {
            continue;
        }
        let text = String::from_utf8_lossy(data);
        let (fsplit, fnum, fname) = name_info(path);
        let mut got = 0;
        for line in text.lines().filter(|l| l.trim_start().starts_with('{')) {
            let Ok(r) = json::parse(line) else { continue };
            let Some(mut msgs) = conv_of(&r) else { continue };
            msgs.retain(|m| m.0 != "system");
            if let Err(why) = valid(&msgs) {
                *invalid.entry(why).or_default() += 1;
                continue;
            }
            got += 1;
            let split = match r.get("split").and_then(|v| v.str()).map(|s| s.to_ascii_lowercase()) {
                Some(s) if s.starts_with("train") => Split::Train,
                Some(s) if s.starts_with("valid") || s == "dev" => Split::Val,
                Some(s) if s == "test" || s == "final" || s == "holdout" => Split::Final,
                Some(s) if s.starts_with("eval") => match r.get("paired_case").and_then(|v| v.num()) {
                    // paired evaluation cases: the first half chooses, the rest reports
                    Some(c) if c >= 2.0 => Split::Final,
                    _ => Split::Val,
                },
                _ => fsplit.unwrap_or(Split::Train),
            };
            let label = match r.get("chapter") {
                Some(c) if c.num().is_some() => {
                    let n = c.num().unwrap() as u32;
                    ch_names.get(&n).map(|nm| format!("{:02} {}", n, nm)).unwrap_or_else(|| format!("chapter {}", n))
                }
                Some(c) if c.str().is_some() => c.str().unwrap().to_string(),
                _ => match fnum {
                    Some(n) => format!("{:02} {}", n, fname),
                    None if !fname.is_empty() && !EVAL_WORDS.iter().any(|w| fname.to_ascii_lowercase().contains(w)) => fname.clone(),
                    None => "general".into(),
                },
            };
            let ci = chapter(label, &mut pkg);
            raw.push((ci, split, msgs));
        }
        if got > 0 {
            chat_files += 1;
        } else {
            skipped_files += 1;
        }
    }
    // 2. Q/A text, only when there was no chat data
    if raw.is_empty() {
        for (path, data) in files.iter() {
            if skipped_dir(path) || !path.ends_with(".txt") {
                continue;
            }
            let text = String::from_utf8_lossy(data);
            let blocks = qa_blocks(&text);
            if blocks.is_empty() {
                skipped_files += 1;
                continue;
            }
            chat_files += 1;
            let (fsplit, fnum, fname) = name_info(path);
            let label = match fnum {
                Some(n) => format!("{:02} {}", n, fname),
                None => if fname.is_empty() { "general".into() } else { fname },
            };
            let ci = chapter(label, &mut pkg);
            for b in blocks {
                if let Err(why) = valid(&b) {
                    *invalid.entry(why).or_default() += 1;
                    continue;
                }
                raw.push((ci, fsplit.unwrap_or(Split::Train), b));
            }
        }
    } else {
        let others = files.iter().filter(|(p, _)| !skipped_dir(p) && p.ends_with(".txt")).count();
        if others > 0 {
            pkg.notes.push(format!("{} text files not read: the chat JSONL files hold the material", others));
        }
    }
    if raw.is_empty() {
        return Err("no training data found (chat JSONL or Q:/A: text)".into());
    }
    // 3. duplicates, and evaluation examples never trained on
    let mut eval_keys = BTreeMap::new();
    for (_, sp, m) in raw.iter() {
        if *sp != Split::Train {
            eval_keys.insert(content_key(m), ());
        }
    }
    let mut seen = BTreeMap::new();
    let (mut dups, mut overlap) = (0, 0);
    for (ci, sp, m) in raw {
        let k = content_key(&m);
        if sp == Split::Train && eval_keys.contains_key(&k) {
            overlap += 1;
            continue;
        }
        if seen.insert(k, ()).is_some() {
            dups += 1;
            continue;
        }
        pkg.convs.push(Conv { chapter: ci, split: sp, msgs: m });
    }
    // 4. hold out 5 % of each chapter's training examples (by content, so
    //    the choice is the same on every import)
    let mut held = 0;
    for ci in 0..pkg.chapters.len() as u16 {
        let n = pkg.count(Some(ci), Split::Train);
        let want = if n >= 40 { n / 20 } else if n >= 10 { 2 } else { 0 };
        let mut idx: Vec<(u64, usize)> = pkg.convs.iter().enumerate().filter(|(_, c)| c.chapter == ci && c.split == Split::Train).map(|(i, c)| (content_key(&c.msgs).wrapping_mul(0x9E3779B97F4A7C15), i)).collect();
        idx.sort();
        for &(_, i) in idx.iter().take(want) {
            pkg.convs[i].split = Split::Val;
            held += 1;
        }
    }
    let tr = pkg.count(None, Split::Train);
    let va = pkg.count(None, Split::Val);
    let fi = pkg.count(None, Split::Final);
    pkg.notes.insert(0, format!("{} chapters from {} files: {} training, {} validation ({} held out from training), {} final evaluation", pkg.chapters.len(), chat_files, tr, va, held, fi));
    if dups > 0 {
        pkg.notes.push(format!("{} duplicates removed (the same conversation in several files)", dups));
    }
    if overlap > 0 {
        pkg.notes.push(format!("{} training examples dropped: they are also evaluation examples", overlap));
    }
    for (why, n) in invalid {
        pkg.notes.push(format!("{} records skipped: {}", n, why));
    }
    if skipped_files > 0 {
        pkg.notes.push(format!("{} files without usable records", skipped_files));
    }
    Ok(pkg)
}

fn slug(s: &str) -> String {
    let mut o: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    while o.contains("--") {
        o = o.replace("--", "-");
    }
    let o = o.trim_matches('-');
    o.chars().take(40).collect::<String>().trim_end_matches('-').to_string()
}

fn sha256_hex(d: &[u8]) -> String {
    use sha2::Digest;
    let h = sha2::Sha256::digest(d);
    h.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Read the files of `path` on `vol`: a ZIP, a folder (recursively) or one
/// file. Returns the files and the hash of the original (ZIP / file).
fn gather(vol: usize, path: &str) -> Result<(Vec<(String, Vec<u8>)>, String), String> {
    let is_dir = crate::fs::list(vol, path).is_ok();
    if is_dir {
        let mut out = Vec::new();
        let mut stack = alloc::vec![String::from(path.trim_end_matches('/'))];
        while let Some(d) = stack.pop() {
            for e in crate::fs::list(vol, &d)? {
                let p = format!("{}/{}", d, e.name);
                if e.dir {
                    if out.len() < 4096 {
                        stack.push(p);
                    }
                } else if e.name.ends_with(".jsonl") || e.name.ends_with(".json") || e.name.ends_with(".txt") {
                    let rel = p[path.trim_end_matches('/').len() + 1..].to_string();
                    out.push((rel, crate::fs::read(vol, &p)?));
                }
            }
        }
        return Ok((out, String::new()));
    }
    let data = crate::fs::read(vol, path)?;
    let hash = sha256_hex(&data);
    if data.starts_with(b"PK\x03\x04") || path.to_ascii_lowercase().ends_with(".zip") {
        return Ok((unzip(&data)?, hash));
    }
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    Ok((alloc::vec![(name, data)], hash))
}

/// Import `path` (on `vol`) as a package and save it under /aios/learn.
pub fn import(vol: usize, path: &str) -> Result<Package, String> {
    let (files, sha) = gather(vol, path)?;
    let base = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
    let title = base.strip_suffix(".zip").or_else(|| base.strip_suffix(".ZIP")).unwrap_or(base).to_string();
    let mut pkg = build(&title, &format!("{}:{}", vol, path), &files)?;
    pkg.sha256 = sha;
    pkg.id = slug(&title);
    if pkg.id.is_empty() {
        pkg.id = "package".into();
    }
    save(super::knowledge::data_vol(), &pkg)?;
    crate::info!("learn: imported {} as {}: {}", path, pkg.id, pkg.notes.join("; "));
    Ok(pkg)
}

pub fn dir(id: &str) -> String {
    format!("{}/{}", ROOT, id)
}

fn save(vol: usize, p: &Package) -> Result<(), String> {
    use crate::sys::model::esc;
    let mut o = String::new();
    o.push_str(&format!(
        "{{\"aios_package\":1,\"id\":{},\"title\":{},\"source\":{},\"sha256\":{},\"chapters\":[{}],\"notes\":[{}]}}\n",
        esc(&p.id),
        esc(&p.title),
        esc(&p.source),
        esc(&p.sha256),
        p.chapters.iter().map(|c| esc(c)).collect::<Vec<_>>().join(","),
        p.notes.iter().map(|c| esc(c)).collect::<Vec<_>>().join(",")
    ));
    for c in p.convs.iter() {
        o.push_str(&format!("{{\"c\":{},\"s\":\"{}\",\"m\":[{}]}}\n", c.chapter, c.split.code(), c.msgs.iter().map(|(r, t)| format!("[{},{}]", esc(r), esc(t))).collect::<Vec<_>>().join(",")));
    }
    super::knowledge::write_file(vol, &format!("{}/data.jsonl", dir(&p.id)), o.as_bytes())
}

/// Load a saved package.
pub fn load(vol: usize, id: &str) -> Result<Package, String> {
    let data = crate::fs::read(vol, &format!("{}/data.jsonl", dir(id)))?;
    let text = String::from_utf8_lossy(&data);
    let mut lines = text.lines();
    let head = json::parse(lines.next().ok_or("empty package")?).map_err(|_| "bad package header")?;
    let s = |k: &str| head.get(k).and_then(|v| v.str()).unwrap_or("").to_string();
    let list = |k: &str| head.get(k).map(|v| v.arr().iter().filter_map(|x| x.str().map(String::from)).collect()).unwrap_or_default();
    let mut p = Package { id: s("id"), title: s("title"), source: s("source"), sha256: s("sha256"), chapters: list("chapters"), notes: list("notes"), convs: Vec::new() };
    for l in lines {
        let Ok(r) = json::parse(l) else { continue };
        let msgs = r.get("m").map(|m| m.arr().iter().filter_map(|x| Some((x.arr().first()?.str()?.to_string(), x.arr().get(1)?.str()?.to_string()))).collect()).unwrap_or_default();
        p.convs.push(Conv { chapter: r.get("c").and_then(|v| v.num()).unwrap_or(0.0) as u16, split: Split::from_code(r.get("s").and_then(|v| v.str()).unwrap_or("t")), msgs });
    }
    Ok(p)
}

/// Imported packages (ids) and files in /aios/learn that could be imported.
pub fn listing(vol: usize) -> (Vec<String>, Vec<String>) {
    let mut ids = Vec::new();
    let mut new = Vec::new();
    if let Ok(list) = crate::fs::list(vol, ROOT) {
        for e in list.iter() {
            if e.dir && crate::fs::size(vol, &format!("{}/{}/data.jsonl", ROOT, e.name)).is_ok() {
                ids.push(e.name.clone());
            }
        }
        for e in list.iter() {
            let l = e.name.to_ascii_lowercase();
            let candidate = (!e.dir && (l.ends_with(".zip") || l.ends_with(".jsonl") || l.ends_with(".txt"))) || (e.dir && !ids.contains(&e.name));
            if candidate && !ids.iter().any(|id| *id == slug(e.name.trim_end_matches(".zip").trim_end_matches(".ZIP"))) {
                new.push(e.name.clone());
            }
        }
    }
    (ids, new)
}

/// Self-test: a stored ZIP with chat JSONL in two chapters plus a skipped
/// audit folder; splits, duplicates and the evaluation overlap rule.
pub fn selftest() -> Result<(), String> {
    fn zip_stored(files: &[(&str, &str)]) -> Vec<u8> {
        let mut z = Vec::new();
        let mut cd = Vec::new();
        for (name, body) in files {
            let off = z.len() as u32;
            let crc = 0u32; // not checked by the reader
            let h = |v: &mut Vec<u8>, central: bool| {
                v.extend_from_slice(if central { &[0x50, 0x4b, 1, 2, 20, 0] } else { &[0x50, 0x4b, 3, 4] });
                v.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                v.extend_from_slice(&crc.to_le_bytes());
                v.extend_from_slice(&(body.len() as u32).to_le_bytes());
                v.extend_from_slice(&(body.len() as u32).to_le_bytes());
                v.extend_from_slice(&(name.len() as u16).to_le_bytes());
                v.extend_from_slice(&[0, 0]);
                if central {
                    v.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                    v.extend_from_slice(&off.to_le_bytes());
                }
                v.extend_from_slice(name.as_bytes());
            };
            h(&mut z, false);
            z.extend_from_slice(body.as_bytes());
            h(&mut cd, true);
        }
        let cd_off = z.len() as u32;
        let n = files.len() as u16;
        z.extend_from_slice(&cd);
        z.extend_from_slice(&[0x50, 0x4b, 5, 6, 0, 0, 0, 0]);
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        z.extend_from_slice(&cd_off.to_le_bytes());
        z.extend_from_slice(&[0, 0]);
        z
    }
    let rec = |q: &str, a: &str, ch: u32, split: &str| format!("{{\"messages\":[{{\"role\":\"user\",\"content\":\"{}\"}},{{\"role\":\"assistant\",\"content\":\"{}\"}}],\"chapter\":{},\"split\":\"{}\"}}\n", q, a, ch, split);
    let mut train1 = String::new();
    for i in 0..12 {
        train1.push_str(&rec(&format!("q{}", i), "a", 1, "train"));
    }
    train1.push_str(&rec("shared", "x", 1, "train"));
    let eval1 = format!("{}{}", rec("shared", "x", 1, "eval"), rec("e2", "y", 1, "eval"));
    let train2 = rec("tool?", "yes", 2, "train");
    let combined = format!("{}{}", train1, train2);
    let audit = rec("excluded", "no", 1, "train");
    let z = zip_stored(&[("p/chapters/01_Grammar_train.jsonl", &train1), ("p/chapters/01_Grammar_eval.jsonl", &eval1), ("p/chapters/02_Tools_train.jsonl", &train2), ("p/combined_train.jsonl", &combined), ("p/audit/excluded.jsonl", &audit), ("p/README.txt", "Q: not read\nA: chat data wins")]);
    let files = unzip(&z)?;
    if files.len() != 6 {
        return Err(format!("unzip: {} files", files.len()));
    }
    let p = build("t", "test", &files)?;
    if p.chapters != ["01 Grammar", "02 Tools"] {
        return Err(format!("chapters {:?}", p.chapters));
    }
    // 12 + 1 train in ch1 ("shared" dropped: it is an eval example), 2 of
    // them held out; 1 in ch2; 2 eval; combined_train adds only duplicates
    let (t, v) = (p.count(None, Split::Train), p.count(None, Split::Val));
    if t != 11 || v != 4 || p.convs.iter().any(|c| c.msgs[0].1 == "excluded" || c.msgs[0].1 == "not read") {
        return Err(format!("splits: train {} val {} notes {:?}", t, v, p.notes));
    }
    if !p.notes.iter().any(|n| n.contains("duplicates")) || !p.notes.iter().any(|n| n.contains("also evaluation")) {
        return Err(format!("notes {:?}", p.notes));
    }
    Ok(())
}
