//! Knowledge packages on this machine (`aios_engine::kpack`): what Juku
//! learns without training the model. A package is imported from a ZIP or
//! a folder, checked like the host tool checks it, kept as a ZIP under
//! `/aios/know/` and loaded into memory: its library and recipes are
//! searched for every question (on the AI cores), its engines join the
//! Juhans' engines (on the UI core).
//!
//! Each package takes its exam right after the import, question by
//! question when the AI is idle: once without the package and once with
//! it. A package that does not help is turned off ("rejected"); the user
//! can turn any package on or off, examine it again or remove it.
//!
//! `/aios/know/registry.tsv`, a line per package:
//!   id  version  title  status  without  with  when  note
//! status: testing | on | off | rejected; without/with: "ok/n" or "-".
//! `/aios/know/installed/<id>.zip`: the installed copy (the imported file
//! stays where it was); `<id>.exam.tsv` next to it: the exam's results so
//! far (case, arm, ok, seconds, tools used, the answer's end).

use aios_engine::kpack::{self, Index, Method, Package, Recipe};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use crate::sys::sync::IrqLock;

pub const DIR: &str = "/aios/know";
const REGISTRY: &str = "/aios/know/registry.tsv";

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub version: String,
    pub title: String,
    pub status: String,
    pub without: Option<(u32, u32)>,
    pub with: Option<(u32, u32)>,
    pub when: String,
    pub note: String,
}

impl Entry {
    /// Used for answers (a package being examined is on between its exam
    /// questions: the exam decides afterwards).
    pub fn active(&self) -> bool {
        self.status == "on" || self.status == "testing"
    }
}

pub struct Loaded {
    pub id: String,
    pub pkg: Package,
    pub pix: Index,
    pub rix: Index,
}

static REG: IrqLock<Option<Vec<Entry>>> = IrqLock::new(None);
static PACKS: IrqLock<Vec<Arc<Loaded>>> = IrqLock::new(Vec::new());
static LOADED: AtomicBool = AtomicBool::new(false);
/// During an exam question: the package under test, and whether it may
/// be used (the "without" arm turns it off, every other package stays).
pub static ARM: IrqLock<Option<(String, bool)>> = IrqLock::new(None);

fn vol() -> usize {
    super::knowledge::data_vol()
}

fn zip_path(id: &str) -> String {
    format!("{}/installed/{}.zip", DIR, id)
}

fn exam_path(id: &str) -> String {
    format!("{}/installed/{}.exam.tsv", DIR, id)
}

fn score(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once('/')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

fn fmt_score(s: Option<(u32, u32)>) -> String {
    s.map(|(a, b)| format!("{}/{}", a, b)).unwrap_or_else(|| "-".into())
}

pub fn registry() -> Vec<Entry> {
    let mut g = REG.lock();
    if g.is_none() {
        let mut v = Vec::new();
        if let Ok(b) = crate::fs::read(vol(), REGISTRY) {
            for l in String::from_utf8_lossy(&b).lines() {
                let f: Vec<&str> = l.split('\t').collect();
                if f.len() >= 8 {
                    v.push(Entry { id: f[0].into(), version: f[1].into(), title: f[2].into(), status: f[3].into(), without: score(f[4]), with: score(f[5]), when: f[6].into(), note: f[7].into() });
                }
            }
        }
        *g = Some(v);
    }
    g.clone().unwrap_or_default()
}

fn save_registry(v: &[Entry]) {
    let mut o = String::new();
    for e in v {
        o.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", e.id, e.version, e.title.replace('\t', " "), e.status, fmt_score(e.without), fmt_score(e.with), e.when, e.note.replace(['\t', '\n'], " ")));
    }
    let _ = super::knowledge::write_file(vol(), REGISTRY, o.as_bytes());
    *REG.lock() = Some(v.to_vec());
}

fn update(id: &str, f: impl FnOnce(&mut Entry)) {
    let mut v = registry();
    if let Some(e) = v.iter_mut().find(|e| e.id == id) {
        f(e);
    }
    save_registry(&v);
}

fn files_of(vol: usize, path: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    if crate::fs::list(vol, path).is_ok() {
        let root = path.trim_end_matches('/');
        let mut out = Vec::new();
        let mut stack = alloc::vec![String::from(root)];
        let mut total = 0usize;
        while let Some(d) = stack.pop() {
            for e in crate::fs::list(vol, &d)? {
                let p = format!("{}/{}", d, e.name);
                if e.dir {
                    stack.push(p);
                } else {
                    let b = crate::fs::read(vol, &p)?;
                    total += b.len();
                    if total > kpack::MAX_TEXT {
                        return Err("the package is too large".into());
                    }
                    out.push((p[root.len() + 1..].to_string(), b));
                }
            }
        }
        return Ok(out);
    }
    let data = crate::fs::read(vol, path)?;
    super::packages::unzip(&data)
}

/// Is this a knowledge package (a manifest with our format)?
pub fn is_knowledge(vol: usize, path: &str) -> bool {
    let Ok(mut files) = files_of(vol, path) else { return false };
    kpack::strip_root(&mut files);
    files.iter().any(|(p, b)| p == "manifest.json" && core::str::from_utf8(b).map(|t| t.contains(kpack::FORMAT)).unwrap_or(false))
}

fn zip_store(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    // a stored (uncompressed) ZIP: what `unzip` reads back
    let crc = |d: &[u8]| -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in d {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
            }
        }
        !c
    };
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let off = out.len() as u32;
        let c = crc(data);
        let n = name.as_bytes();
        let mut h = Vec::new();
        h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        h.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        h.extend_from_slice(&c.to_le_bytes());
        h.extend_from_slice(&(data.len() as u32).to_le_bytes());
        h.extend_from_slice(&(data.len() as u32).to_le_bytes());
        h.extend_from_slice(&(n.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&h);
        out.extend_from_slice(n);
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        central.extend_from_slice(&c.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(n.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&off.to_le_bytes());
        central.extend_from_slice(n);
    }
    let cd = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

fn index(id: &str, pkg: Package) -> Loaded {
    let pt: Vec<String> = pkg.passages.iter().map(|p| format!("{} {}", p.title, p.text)).collect();
    let rt: Vec<String> = pkg.recipes.iter().map(kpack::recipe_text).collect();
    Loaded { id: id.to_string(), pix: Index::build(&pt), rix: Index::build(&rt), pkg }
}

/// Import a package: check it, run its engines' tests, keep it, load it
/// and queue its exam. Returns lines for the user.
pub fn import(vol: usize, path: &str) -> Result<Vec<String>, String> {
    let mut files = files_of(vol, path)?;
    kpack::strip_root(&mut files);
    let pkg = kpack::parse(&files).map_err(|es| format!("not imported: {}", es.iter().take(4).cloned().collect::<Vec<_>>().join("; ")))?;
    let id = pkg.manifest.id.clone();
    // the engines' tests run here, in the kernel's QuickJS
    let engines: Vec<(String, String, String)> = pkg.engines.iter().map(|(n, src)| (format!("{}.{}", id, n), src.clone(), tables_script(&pkg, src))).collect();
    let mut lines = Vec::new();
    if !engines.is_empty() {
        let mut list = active_engines(Some(&id));
        list.extend(engines.iter().cloned());
        super::jengines::set_extra(list);
        for (eid, _, _) in &engines {
            match super::jengines::test(eid) {
                Some((ok, n, _)) if ok == n => {
                    crate::info!("know: engine {}: {}/{} tests pass", eid, ok, n);
                    lines.push(format!("engine {}: {}/{} tests pass", eid, ok, n));
                }
                Some((ok, n, fails)) => {
                    super::jengines::set_extra(active_engines(None));
                    return Err(format!("not imported: engine {} passes {}/{} of its tests (first failure: {})", eid, ok, n, fails.first().map(|f| f.chars().take(120).collect::<String>()).unwrap_or_default()));
                }
                None => {
                    super::jengines::set_extra(active_engines(None));
                    return Err(format!("not imported: engine {} does not load in the kernel", eid));
                }
            }
        }
    }
    let dv = super::knowledge::data_vol();
    super::knowledge::write_file(dv, &zip_path(&id), &zip_store(&files))?;
    let _ = crate::fs::delete(dv, &exam_path(&id));
    let m = &pkg.manifest;
    let mut reg = registry();
    reg.retain(|e| e.id != id);
    let when = super::agent::now_text().unwrap_or_default();
    reg.push(Entry { id: id.clone(), version: m.version.clone(), title: m.title.clone(), status: "testing".into(), without: None, with: None, when, note: "exam pending".into() });
    lines.insert(0, format!("knowledge package '{}' {} ({}): {} passages, {} recipes, {} engines, exam of {} questions", id, m.version, m.title, pkg.passages.len(), pkg.recipes.len(), pkg.engines.len(), pkg.exam.len()));
    for w in pkg.warnings.iter().take(3) {
        lines.push(format!("note: {}", w));
    }
    save_registry(&reg);
    let mut packs = PACKS.lock();
    packs.retain(|p| p.id != id);
    packs.push(Arc::new(index(&id, pkg)));
    drop(packs);
    super::jengines::set_extra(active_engines(None));
    lines.push("in use now; Juku takes its exam with and without it when the AI is idle (results in the Learning Center)".into());
    crate::info!("know: imported {} from {}", id, path);
    Ok(lines)
}

/// The `var TABLE_x = ...` script for an engine: the package's tables
/// first, then the built-in ones.
fn tables_script(pkg: &Package, src: &str) -> String {
    let mut out = String::new();
    for name in src.lines().filter_map(|l| l.trim().strip_prefix("// data: ")).map(str::trim) {
        if let Some((_, t)) = pkg.tables.iter().find(|(n, _)| n == name) {
            out.push_str(&format!("var TABLE_{} = {};\n", name, aios_engine::skill::quote(t)));
        }
    }
    out.push_str(&aios_engine::jengine::tables_script(src));
    out
}

/// The engines of the packages in use (`without`: leave this one out).
fn active_engines(without: Option<&str>) -> Vec<(String, String, String)> {
    let reg = registry();
    let packs = PACKS.lock().clone();
    let mut v = Vec::new();
    for p in packs.iter() {
        if Some(p.id.as_str()) == without || !reg.iter().any(|e| e.id == p.id && e.active()) {
            continue;
        }
        for (n, src) in &p.pkg.engines {
            v.push((format!("{}.{}", p.id, n), src.clone(), tables_script(&p.pkg, src)));
        }
    }
    v
}

/// Load the installed packages (once, on first use).
pub fn ensure_loaded() {
    if LOADED.swap(true, Ordering::AcqRel) {
        return;
    }
    let dv = vol();
    let mut packs = Vec::new();
    for e in registry() {
        let Ok(data) = crate::fs::read(dv, &zip_path(&e.id)) else { continue };
        let Ok(mut files) = super::packages::unzip(&data) else { continue };
        kpack::strip_root(&mut files);
        match kpack::parse(&files) {
            Ok(p) => packs.push(Arc::new(index(&e.id, p))),
            Err(es) => crate::warn!("know: {} does not load: {}", e.id, es.first().cloned().unwrap_or_default()),
        }
    }
    let n = packs.len();
    *PACKS.lock() = packs;
    super::jengines::set_extra(active_engines(None));
    if n > 0 {
        crate::info!("know: {} knowledge packages loaded", n);
    }
}

/// Packages whose knowledge may be used now (exam arms respected).
fn usable() -> Vec<Arc<Loaded>> {
    let reg = registry();
    let arm = ARM.lock().clone();
    PACKS.lock().iter().filter(|p| {
        if let Some((id, on)) = &arm {
            if *id == p.id {
                return *on;
            }
        }
        reg.iter().any(|e| e.id == p.id && e.active())
    }).cloned().collect()
}

/// May this package engine answer now?
pub fn engine_usable(engine_id: &str) -> bool {
    let Some((pkg, _)) = engine_id.split_once('.') else { return true };
    if let Some((id, on)) = ARM.lock().clone() {
        if id == pkg {
            return on;
        }
    }
    true
}

/// "knowledge package <title>" for a package engine's id.
pub fn engine_name(engine_id: &str) -> Option<String> {
    let (pkg, _) = engine_id.split_once('.')?;
    PACKS.lock().iter().find(|p| p.id == pkg).map(|p| format!("{} package", p.pkg.manifest.title))
}

/// What the packages offer for a question.
pub struct Help {
    /// passages, with their source
    pub facts: Vec<String>,
    pub recipe: Option<(String, Recipe)>,
}

pub fn core_question(q: &str) -> &str {
    kpack::core_question(q)
}

pub fn help(q: &str, lang: &str) -> Help {
    ensure_loaded();
    let q = core_question(q);
    let mut h = Help { facts: Vec::new(), recipe: None };
    if crate::sys::config::get("ai_knowledge").map(|v| v == "off").unwrap_or(false) {
        return h;
    }
    let packs = usable();
    // the best recipe over all packages
    let mut best: Option<(f32, String, Recipe)> = None;
    for p in packs.iter() {
        if let Some((r, cover)) = kpack::best_recipe(&p.pkg.recipes, &p.rix, q, lang) {
            if best.as_ref().map(|b| cover > b.0).unwrap_or(true) {
                best = Some((cover, p.pkg.manifest.title.clone(), r.clone()));
            }
        }
    }
    h.recipe = best.map(|b| (b.1, b.2));
    // passages that cover the question well: at most two, the best first
    let mut ps: Vec<(f32, String)> = Vec::new();
    for p in packs.iter() {
        for (d, _s, cover) in p.pix.search(q, 2) {
            if cover >= 0.45 {
                let x = &p.pkg.passages[d];
                let text: String = x.text.chars().take(900).collect();
                ps.push((cover, format!("From the knowledge package {} ({}): {}", p.pkg.manifest.title, x.title, text)));
            }
        }
    }
    ps.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(core::cmp::Ordering::Equal));
    h.facts = ps.into_iter().take(2).map(|x| x.1).collect();
    h
}

/// The instruction that goes with a recipe of method `steps`.
pub fn steps_instruction(lang: &str) -> &'static str {
    if lang == "et" {
        "Lahenda samm-sammult selle meetodi järgi (lühidalt), kontrolli tulemust ja kirjuta viimasele reale „Vastus: …”."
    } else {
        "Work through the method's steps briefly, check the result, and give the final answer on the last line as \"Answer: ...\"."
    }
}

pub fn method_of(r: &Recipe) -> Method {
    r.method
}

// ------------------------------------------------------------------ exam

/// The next exam question to run: (package, case index, with the package?).
/// Arms alternate per question (without, then with), so the scores so far
/// are always comparable.
pub fn next_exam() -> Option<(String, usize, bool, kpack::Case)> {
    ensure_loaded();
    if crate::sys::config::get("ai_knowledge_exam").map(|v| v == "off").unwrap_or(false) {
        return None;
    }
    let reg = registry();
    let e = reg.iter().find(|e| e.status == "testing")?;
    let p = PACKS.lock().iter().find(|p| p.id == e.id).cloned()?;
    let done = results(&e.id);
    for (i, c) in p.pkg.exam.iter().enumerate() {
        for arm in [false, true] {
            if !done.iter().any(|r| r.0 == i && r.1 == arm) {
                return Some((e.id.clone(), i, arm, c.clone()));
            }
        }
    }
    None
}

/// (case, with, ok, seconds) of the package's exam so far.
pub fn results(id: &str) -> Vec<(usize, bool, bool, u32)> {
    let Ok(b) = crate::fs::read(vol(), &exam_path(id)) else { return Vec::new() };
    String::from_utf8_lossy(&b).lines().filter_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        Some((f.first()?.parse().ok()?, *f.get(1)? == "with", *f.get(2)? == "1", f.get(3)?.parse().ok()?))
    }).collect()
}

/// Record an exam answer; when the exam is complete, decide.
/// (tools: what the answer used, e.g. "recipe:pace,program"; tail: the
/// answer's end, for reading why an answer failed)
pub fn record_exam(id: &str, case: usize, with: bool, ok: bool, secs: u32, tools: &str, tail: &str) -> Option<String> {
    let dv = vol();
    let mut t = crate::fs::read(dv, &exam_path(id)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    t.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\n", case, if with { "with" } else { "without" }, if ok { 1 } else { 0 }, secs, tools, tail.replace(['\t', '\n'], " ")));
    let _ = super::knowledge::write_file(dv, &exam_path(id), t.as_bytes());
    let rs = results(id);
    let n = PACKS.lock().iter().find(|p| p.id == id).map(|p| p.pkg.exam.len()).unwrap_or(0);
    let count = |arm: bool| -> (u32, u32) { let v: Vec<_> = rs.iter().filter(|r| r.1 == arm).collect(); (v.iter().filter(|r| r.2).count() as u32, v.len() as u32) };
    let (wo, w) = (count(false), count(true));
    let complete = wo.1 as usize >= n && w.1 as usize >= n;
    let mut verdict = None;
    update(id, |e| {
        e.without = Some(wo);
        e.with = Some(w);
        if complete {
            // kept when it helps: at least one more right answer, and none of
            // the final questions worse overall
            let gain = w.0 as i64 - wo.0 as i64;
            if gain >= 1 {
                e.status = "on".into();
                e.note = format!("exam: {} -> {} of {} with the package", wo.0, w.0, w.1);
            } else {
                e.status = "rejected".into();
                e.note = format!("exam: {} -> {} of {}: no gain, turned off", wo.0, w.0, w.1);
            }
            verdict = Some(e.note.clone());
        } else {
            e.note = format!("exam running: {} of {} questions", w.1.min(wo.1), n);
        }
    });
    if verdict.is_some() {
        super::jengines::set_extra(active_engines(None));
    }
    verdict
}

/// The user's commands: on, off, exam again, remove.
pub fn set_status(id: &str, status: &str) -> Result<(), String> {
    if !registry().iter().any(|e| e.id == id) {
        return Err(format!("no knowledge package '{}'", id));
    }
    if status == "testing" {
        let _ = crate::fs::delete(vol(), &exam_path(id));
    }
    update(id, |e| {
        e.status = status.to_string();
        e.note = match status {
            "testing" => "exam pending".into(),
            "off" => "turned off by the user".into(),
            "on" => "turned on by the user".into(),
            _ => e.note.clone(),
        };
    });
    super::jengines::set_extra(active_engines(None));
    Ok(())
}

pub fn remove(id: &str) -> Result<(), String> {
    let mut reg = registry();
    if !reg.iter().any(|e| e.id == id) {
        return Err(format!("no knowledge package '{}'", id));
    }
    reg.retain(|e| e.id != id);
    save_registry(&reg);
    let dv = vol();
    let _ = crate::fs::delete(dv, &zip_path(id));
    let _ = crate::fs::delete(dv, &exam_path(id));
    PACKS.lock().retain(|p| p.id != id);
    super::jengines::set_extra(active_engines(None));
    Ok(())
}

/// A package's contents and exam, for `learn show`.
pub fn describe(id: &str) -> Vec<String> {
    ensure_loaded();
    let Some(e) = registry().into_iter().find(|e| e.id == id) else { return alloc::vec![format!("no knowledge package '{}'", id)] };
    let mut v = alloc::vec![format!("{} {} \"{}\": {}  ·  {}", e.id, e.version, e.title, e.status, e.note)];
    if let Some(p) = PACKS.lock().iter().find(|p| p.id == id).cloned() {
        let m = &p.pkg.manifest;
        v.push(m.description.clone());
        v.push(format!("{} passages, {} recipes ({} programs, {} step by step), {} engines, {} tables; licence {}", p.pkg.passages.len(), p.pkg.recipes.len(), p.pkg.recipes.iter().filter(|r| r.method == Method::Program).count(), p.pkg.recipes.iter().filter(|r| r.method == Method::Steps).count(), p.pkg.engines.len(), p.pkg.tables.len(), m.license));
        let rs = results(id);
        let mut kinds: Vec<(String, u32, u32, u32)> = Vec::new();
        for (i, c) in p.pkg.exam.iter().enumerate() {
            let k = match kinds.iter_mut().find(|k| k.0 == c.kind) {
                Some(k) => k,
                None => {
                    kinds.push((c.kind.clone(), 0, 0, 0));
                    kinds.last_mut().unwrap()
                }
            };
            k.3 += 1;
            if rs.iter().any(|r| r.0 == i && !r.1 && r.2) {
                k.1 += 1;
            }
            if rs.iter().any(|r| r.0 == i && r.1 && r.2) {
                k.2 += 1;
            }
        }
        if !rs.is_empty() {
            v.push("exam by kind: without -> with the package".into());
            for k in kinds {
                v.push(format!("  {:<12} {:>3} -> {:>3} of {}", k.0, k.1, k.2, k.3));
            }
        }
    }
    v
}

/// Knowledge package files waiting in /aios/know (copy them there with
/// `tools/aios put x.zip /aios/know/`).
pub fn waiting() -> Vec<String> {
    let dv = vol();
    let reg = registry();
    let mut v = Vec::new();
    for d in [DIR] {
        if let Ok(list) = crate::fs::list(dv, d) {
            for e in list {
                let lower = e.name.to_lowercase();
                if !e.dir && lower.ends_with(".zip") {
                    let p = format!("{}/{}", d, e.name);
                    // already installed: "<id>.zip", "<id>-1.0.0.zip"
                    if reg.iter().any(|r| lower.starts_with(&format!("{}.", r.id)) || lower.starts_with(&format!("{}-", r.id))) {
                        continue;
                    }
                    v.push(p);
                }
            }
        }
    }
    v
}
