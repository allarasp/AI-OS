//! Skills on this machine (ROADMAP phase E): the built-in ones
//! (`aios_engine::skill::BUILTIN`) and Juku's own in /aios/skills, run in
//! QuickJS on the UI core: a fresh runtime per call with no natives (no
//! files, network or settings), 16 MB and a time limit. A skill is saved
//! only when all its tests pass; Juku may add skills without asking (the
//! user's decision, 2026-12-09), never replace a built-in one, and a
//! replaced or archived skill stays recoverable.
use aios_engine::skill::{self, Skill};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const DIR: &str = "/aios/skills";
pub const ARCHIVE: &str = "/aios/skills/archive";
/// Time limit for one skill call or one test run.
const BUDGET_MS: u64 = 1500;
const MEM: usize = 16 << 20;

/// Local time for skills: "YYYY-MM-DDTHH:MM".
pub fn now() -> String {
    let (y, mo, d, h, mi, _) = crate::time::civil(crate::time::local_now());
    format!("{:04}-{:02}-{:02}T{:02}:{:02}", y, mo, d, h, mi)
}

/// Built-in skills, then Juku's own (a file named like a built-in one is
/// ignored).
pub fn all() -> Vec<Skill> {
    let mut v = skill::builtin();
    let vol = super::knowledge::data_vol();
    if let Ok(list) = crate::fs::list(vol, DIR) {
        let mut own: Vec<Skill> = list
            .iter()
            .filter(|e| !e.dir && e.name.ends_with(".js"))
            .filter_map(|e| crate::fs::read(vol, &format!("{}/{}", DIR, e.name)).ok())
            .filter_map(|b| skill::parse(&String::from_utf8_lossy(&b)).ok())
            .filter(|s| !v.iter().any(|b| b.name == s.name))
            .collect();
        own.sort_by(|a, b| a.name.cmp(&b.name));
        v.extend(own);
    }
    v
}

pub fn find(name: &str) -> Option<Skill> {
    all().into_iter().find(|s| s.name == name)
}

pub fn is_builtin(name: &str) -> bool {
    skill::BUILTIN.iter().any(|(n, _)| *n == name)
}

fn eval(script: &str) -> Result<String, String> {
    let mut js = crate::js::Js::new(MEM);
    js.eval(script, "skill.js", BUDGET_MS)
}

/// Run a skill's tests: Ok(number passed) or Err(the failures).
pub fn test(s: &Skill) -> Result<usize, String> {
    let out = eval(&skill::test_script(s))?;
    let j = crate::sys::json::parse(&out).map_err(|_| format!("the tests gave {}", out))?;
    let items = j.arr();
    if items.is_empty() {
        return Err(format!("the tests gave {}", out));
    }
    let mut fails = Vec::new();
    for (i, it) in items.iter().enumerate() {
        if !matches!(it.v, crate::sys::json::Value::Bool(true)) {
            fails.push(format!("test {} ({}): {}", i + 1, s.tests.get(i).map(|t| t.as_str()).unwrap_or(""), it.str().unwrap_or("failed")));
        }
    }
    if fails.is_empty() {
        Ok(items.len())
    } else {
        Err(fails.join("; "))
    }
}

/// Tier 2 of the cascade: a skill whose `match` recognises the question
/// answers it. Some((skill name, answer)).
pub fn answer(q: &str, lang: &str) -> Option<(String, String)> {
    let all = all();
    let now = now();
    for s in skill::relevant(q, &all, 3).into_iter().filter(|s| s.has_match()) {
        match eval(&skill::match_script(s, q, lang, &now)) {
            Ok(r) if r != "null" => {
                let j = crate::sys::json::parse(&r).ok()?;
                let a = j.get("answer").and_then(|v| v.str()).unwrap_or("").to_string();
                if !a.is_empty() {
                    return Some((s.name.clone(), a));
                }
            }
            Ok(_) => {}
            Err(e) => crate::warn!("skill {}: {}", s.name, e.lines().next().unwrap_or("")),
        }
    }
    None
}

/// The run_skill tool.
pub fn run(name: &str, args_json: &str, lang: &str) -> String {
    let Some(s) = find(name) else {
        let names: Vec<String> = all().into_iter().map(|s| s.name).collect();
        return format!("error: no skill '{}' (there are: {})", name, names.join(", "));
    };
    let args = if args_json.trim().is_empty() { "{}" } else { args_json };
    match eval(&skill::run_script(&s, args, lang, &now())) {
        Ok(v) => v,
        Err(e) => format!("error: {}", e.lines().next().unwrap_or("")),
    }
}

/// Skills relevant to a question, as lines for the model's prompt.
pub fn hints(q: &str) -> Vec<String> {
    let all = all();
    skill::relevant(q, &all, 2).into_iter().map(skill::describe).collect()
}

/// A skill file from its parts (the save_skill tool's fields): the header
/// lines, then the code (a header the code already has is kept).
pub fn assemble(name: &str, description: &str, keywords: &str, params: &str, tests: &[String], code: &str) -> String {
    if code.trim_start().starts_with("// name:") {
        return code.to_string();
    }
    let one = |s: &str| s.replace(['\n', '\r'], " ").trim().to_string();
    let mut f = format!("// name: {}\n// description: {}\n", one(name), one(description));
    if !keywords.trim().is_empty() {
        f.push_str(&format!("// keywords: {}\n", one(keywords)));
    }
    if !params.trim().is_empty() {
        f.push_str(&format!("// params: {}\n", one(params)));
    }
    for t in tests {
        f.push_str(&format!("// test: {}\n", one(t)));
    }
    // only the body of run() written: make it the function
    if code.contains("function run(") || code.contains("function run (") {
        f.push_str(code.trim());
    } else {
        f.push_str(&format!("function run(args, lang, now) {{\n{}\n}}", code.trim()));
    }
    f.push('\n');
    f
}

/// Save a skill (the save_skill tool, `skills add`): parse, test, write.
/// `source` says who made it from what.
pub fn save(code: &str, source: &str) -> Result<String, String> {
    let mut code = code.replace("\r\n", "\n");
    if !code.lines().any(|l| l.trim_start().starts_with("// source:")) {
        code = format!("// source: {}\n{}", source, code);
    }
    let s = skill::parse(&code)?;
    if is_builtin(&s.name) {
        return Err(format!("'{}' is a built-in skill; choose another name", s.name));
    }
    let n = test(&s).map_err(|e| format!("not saved, a test failed: {}", e))?;
    let vol = super::knowledge::data_vol();
    let _ = crate::fs::mkdir(vol, DIR);
    let path = format!("{}/{}.js", DIR, s.name);
    let replaced = crate::fs::read(vol, &path).is_ok();
    crate::fs::write_versioned(vol, &path, code.as_bytes(), true).map_err(|e| e.to_string())?;
    crate::info!("skills: {} saved ({} tests pass){}", s.name, n, if replaced { ", the old version is in /aios/history" } else { "" });
    Ok(format!("skill '{}' saved: all {} tests pass{}", s.name, n, if replaced { " (it replaced the earlier version, kept in /aios/history)" } else { "" }))
}

/// Move one of Juku's skills to the archive (built-in ones stay).
pub fn archive(name: &str) -> Result<String, String> {
    if is_builtin(name) {
        return Err(format!("'{}' is built in", name));
    }
    let vol = super::knowledge::data_vol();
    let path = format!("{}/{}.js", DIR, name);
    let b = crate::fs::read(vol, &path).map_err(|_| format!("no skill '{}' of Juku's", name))?;
    let _ = crate::fs::mkdir(vol, ARCHIVE);
    crate::fs::write(vol, &format!("{}/{}.js", ARCHIVE, name), &b).map_err(|e| e.to_string())?;
    crate::fs::delete(vol, &path).map_err(|e| e.to_string())?;
    Ok(format!("skill '{}' archived ({}/{}.js)", name, ARCHIVE, name))
}

/// `skills`: the list, with how often each answered (episodes).
pub fn describe() -> Vec<String> {
    let st = super::episodes::stats();
    let mut out = alloc::vec![String::from("Skills: small tested programs; one that recognises a question answers it at once, without the language model")];
    for s in all() {
        let uses = st.recent.iter().filter(|e| e.tier == "skill" && e.tools.iter().any(|t| *t == s.name)).count();
        out.push(format!(
            "{} ({}{}): {}; {} tests; used {} time{}",
            s.name,
            if is_builtin(&s.name) { "built in" } else { "Juku's" },
            if s.has_match() { ", answers by itself" } else { "" },
            s.description,
            s.tests.len(),
            uses,
            if uses == 1 { "" } else { "s" }
        ));
    }
    out.push("'skills test' runs every test; 'skills show NAME'; 'skills learn' tries to learn one now; 'skills archive NAME' (Juku's own)".into());
    out
}

// ---------------------------------------------------- learning at idle

/// Kinds of questions already tried (a shape per line, then the result).
pub const ATTEMPTS: &str = "/aios/skills/attempts.tsv";

/// The best candidate for a new skill: a shape with numbers that the model
/// answered at least 3 times (not rated bad), that no skill answers and
/// that was not tried before. JSON {"shape": .., "examples": [{"q", "a"}]}
/// or "" when there is none.
pub fn candidate() -> String {
    let st = super::episodes::stats();
    let vol = super::knowledge::data_vol();
    let tried = crate::fs::read(vol, ATTEMPTS).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    // a kind is tried up to 3 times (the model's attempts differ)
    let all_tried: Vec<&str> = tried.lines().filter_map(|l| l.split('\t').next()).collect();
    let tried: Vec<&str> = all_tried.iter().copied().filter(|s| all_tried.iter().filter(|x| *x == s).count() >= 3 || tried.lines().any(|l| l.starts_with(&format!("{}\t", s)) && l.contains("saved"))).collect();
    let mut groups: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for e in st.recent.iter().filter(|e| e.tier.starts_with("model") && (e.outcome == "answered" || e.outcome == "good") && !e.answer.is_empty()) {
        let sh = skill::shape(&e.question);
        if !sh.contains('#') || sh.len() < 6 || tried.contains(&sh.as_str()) {
            continue;
        }
        match groups.iter_mut().find(|g| g.0 == sh) {
            Some(g) => {
                if !g.1.iter().any(|x| x.0 == e.question) {
                    g.1.push((e.question.clone(), e.answer.clone()));
                }
            }
            None => groups.push((sh, alloc::vec![(e.question.clone(), e.answer.clone())])),
        }
    }
    groups.retain(|g| g.1.len() >= 3);
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    for (sh, ex) in groups {
        let lang = if aios_engine::reflex::is_estonian(&ex[0].0) { "et" } else { "en" };
        if answer(&ex[0].0, lang).is_some() {
            continue; // a skill answers it already
        }
        let items: Vec<String> = ex.iter().take(5).map(|(q, a)| format!("{{\"q\":{},\"a\":{}}}", crate::sys::model::esc(q), crate::sys::model::esc(a))).collect();
        return format!("{{\"shape\":{},\"examples\":[{}]}}", crate::sys::model::esc(&sh), items.join(","));
    }
    String::new()
}

/// Remember that a shape was tried (and how it went).
pub fn attempted(shape: &str, result: &str) {
    let vol = super::knowledge::data_vol();
    let _ = crate::fs::mkdir(vol, DIR);
    let mut b = crate::fs::read(vol, ATTEMPTS).unwrap_or_default();
    b.extend_from_slice(format!("{}\t{}\t{}\n", shape, now(), result.replace(['\t', '\n'], " ")).as_bytes());
    let _ = crate::fs::write(vol, ATTEMPTS, &b);
}

/// Save a skill written at idle. The model wrote name, description and
/// run(a, lang); AI-OS adds match() for the question shape and tests made
/// from the earlier questions: match() recognises each, run() gives the
/// number the model gave then, another kind of question is not matched.
pub fn learn(model_text: &str, examples: &[(String, String)], shape: &str) -> Result<String, String> {
    let field = |k: &str| model_text.lines().find_map(|l| l.trim().strip_prefix("//").map(str::trim).and_then(|x| x.strip_prefix(k)).map(|v| v.trim_start_matches(':').trim().to_string()));
    let mut name = field("name").unwrap_or_default().to_lowercase().replace([' ', '-'], "_");
    if !skill::valid_name(&name) || is_builtin(&name) || find(&name).is_some() {
        let base: String = shape.split(' ').filter(|w| w.len() > 2 && !w.contains('#')).take(4).collect::<Vec<_>>().join("_");
        name = format!("{}_{}", if base.is_empty() { "skill" } else { &base }, shape.len() % 97).chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_').take(40).collect();
    }
    let description = field("description").filter(|d| !d.is_empty()).unwrap_or_else(|| format!("Answers questions like \"{}\"", shape));
    let start = model_text.find("function run(").ok_or("the model wrote no function run(a, lang)")?;
    // the function: up to its closing brace at depth 0
    let mut depth = 0i32;
    let mut end = None;
    let mut seen = false;
    for (i, ch) in model_text[start..].char_indices() {
        match ch {
            '{' => {
                depth += 1;
                seen = true;
            }
            '}' => {
                depth -= 1;
                if seen && depth == 0 {
                    end = Some(start + i + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let run = &model_text[start..end.ok_or("the function run() is not complete")?];
    let n = shape.matches('#').count();
    let keywords: Vec<&str> = shape.split(' ').filter(|w| w.len() > 2 && !w.contains('#') && !["what", "how", "much", "the", "mis", "kui", "palju"].contains(w)).collect();
    let mut f = format!("// name: {}\n// description: {}\n// keywords: {}\n// params: {{{}}}\n", name, description.replace('\n', " "), keywords.join(", "), (1..=n).map(|k| format!("\"x{}\": \"number\"", k)).collect::<Vec<_>>().join(", "));
    for (q, a) in examples.iter().take(4) {
        let lang = if aios_engine::reflex::is_estonian(q) { "et" } else { "en" };
        f.push_str(&format!("// test: match({}) !== null\n", skill::quote(q)));
        if let Some(num) = skill::last_number(a, lang) {
            f.push_str(&format!(
                "// test: (function(){{ const r = String(run(match({}), {})).replace(/(\\d)[ ,](?=\\d{{3}}\\b)/g, \"$1\"); return r.includes({}) || r.includes({}); }})()\n",
                skill::quote(q),
                skill::quote(lang),
                skill::quote(&num),
                skill::quote(&num.replace('.', ","))
            ));
        }
    }
    f.push_str("// test: match(\"tell me a joke about 3 cats\") === null\n");
    f.push_str(&skill::shape_match(shape));
    f.push_str(run);
    f.push('\n');
    save(&f, &format!("learned by Juku at idle from {} earlier questions like \"{}\"", examples.len(), shape))
}
