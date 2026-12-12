//! Skills (ROADMAP phase E): small tested JavaScript functions that answer a
//! kind of request without the language model (about 0 Wh per use).
//!
//! A skill is a JavaScript file with a header of `// key: value` lines:
//! name, description, keywords (for routing), params (a JSON sketch of the
//! arguments), source, and `// test:` lines, each an expression that must
//! be `true`. The code defines `run(args, lang, now)` -> the answer text
//! ("en"/"et"; `now` is the local time, "YYYY-MM-DDTHH:MM"), and may define
//! `match(question)` -> the arguments, or null when the question is not
//! for this skill. The prelude (`data/skills/_prelude.js`: norm, num, fmt,
//! money, N) comes first. AI-OS runs skills in QuickJS with no file,
//! network or system access, a memory limit and a time limit (the kernel's
//! `ai::skills`); here they are parsed and routed.
use crate::juhan::keyword_score;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const PRELUDE: &str = include_str!("../data/skills/_prelude.js");

/// The skills that come with AI-OS.
pub const BUILTIN: &[(&str, &str)] = &[
    ("percent_of", include_str!("../data/skills/percent_of.js")),
    ("percent_change", include_str!("../data/skills/percent_change.js")),
    ("vat", include_str!("../data/skills/vat.js")),
    ("convert_units", include_str!("../data/skills/convert_units.js")),
    ("days_until", include_str!("../data/skills/days_until.js")),
    ("ohms_law", include_str!("../data/skills/ohms_law.js")),
];

#[derive(Clone, Debug, Default)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub keywords: Vec<String>,
    /// a JSON sketch of the arguments, e.g. {"percent": "number"}
    pub params: String,
    pub tests: Vec<String>,
    /// "built-in", or who made it and from what
    pub source: String,
    /// the whole file
    pub code: String,
}

impl Skill {
    /// It can recognise questions itself (`match`): then it answers
    /// without the model.
    pub fn has_match(&self) -> bool {
        self.code.contains("function match(")
    }
}

/// A valid skill name: 2-40 of a-z, 0-9 and _ , starting with a letter.
pub fn valid_name(n: &str) -> bool {
    (2..=40).contains(&n.len()) && n.starts_with(|c: char| c.is_ascii_lowercase()) && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Parse a skill file. Err names what is missing.
pub fn parse(code: &str) -> Result<Skill, String> {
    let mut s = Skill { code: code.to_string(), ..Default::default() };
    for l in code.lines() {
        let Some(h) = l.trim().strip_prefix("//") else { continue };
        let h = h.trim();
        let Some((k, v)) = h.split_once(':') else { continue };
        let v = v.trim();
        match k.trim() {
            "name" => s.name = v.to_string(),
            "description" => s.description = v.to_string(),
            "keywords" => s.keywords = v.split(',').map(|k| k.trim().to_lowercase()).filter(|k| !k.is_empty()).collect(),
            "params" => s.params = v.to_string(),
            "test" => s.tests.push(v.to_string()),
            "source" => s.source = v.to_string(),
            _ => {}
        }
    }
    if !valid_name(&s.name) {
        return Err(alloc::format!("the name '{}' must be 2-40 of a-z, 0-9 and _", s.name));
    }
    if s.description.is_empty() {
        return Err("no '// description:' line".into());
    }
    if !code.contains("function run(") {
        return Err("no 'function run(args, lang, now)'".into());
    }
    if s.tests.len() < 2 || !s.tests.iter().any(|t| t.contains("run(")) {
        return Err("at least two '// test:' lines are needed, one of them calling run(...)".into());
    }
    if s.has_match() && !s.tests.iter().any(|t| t.contains("match(")) {
        return Err("a skill with match() needs a test of match(...)".into());
    }
    if s.source.is_empty() {
        s.source = "built-in".into();
    }
    Ok(s)
}

pub fn builtin() -> Vec<Skill> {
    BUILTIN.iter().filter_map(|(_, c)| parse(c).ok()).collect()
}

/// The skills that fit a question best: keyword score > 0, best first, at
/// most `n`.
pub fn relevant<'a>(q: &str, skills: &'a [Skill], n: usize) -> Vec<&'a Skill> {
    let mut v: Vec<(f32, &Skill)> = skills.iter().map(|s| (keyword_score(q, &s.keywords), s)).filter(|(sc, _)| *sc > 0.0).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    v.into_iter().take(n).map(|(_, s)| s).collect()
}

/// One line per skill for the model: `name(params): description`.
pub fn describe(s: &Skill) -> String {
    alloc::format!("{} {}: {}", s.name, if s.params.is_empty() { "{}" } else { &s.params }, s.description)
}

/// JavaScript that tests a skill: evaluates to a JSON array with, per
/// test, true or the failure text.
pub fn test_script(s: &Skill) -> String {
    let mut js = alloc::format!("{}\n{}\n;(function(){{ const out = [];\n", PRELUDE, s.code);
    for t in &s.tests {
        // on a failure, also what the test's run(...) call returned (a
        // small model often expects a wrong number in its own test)
        let shown = match run_call(t) {
            Some(c) => alloc::format!(" + (function(){{ try {{ return '; ' + {} + ' returned ' + JSON.stringify({}); }} catch (e) {{ return ''; }} }})()", quote(&c), c),
            None => String::new(),
        };
        js.push_str(&alloc::format!("try {{ const r = ({}); out.push(r === true ? true : 'gave ' + String(r){}); }} catch (e) {{ out.push('threw ' + e); }}\n", t, shown));
    }
    js.push_str("return JSON.stringify(out); })()");
    js
}

/// The first `run(...)` call in a test expression, parentheses balanced
/// (strings respected).
pub fn run_call(t: &str) -> Option<String> {
    let start = t.find("run(")?;
    if start > 0 && t[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.') {
        return None;
    }
    let mut depth = 0i32;
    let mut quote_ch: Option<char> = None;
    let mut prev = ' ';
    for (i, c) in t[start..].char_indices() {
        match quote_ch {
            Some(q) => {
                if c == q && prev != '\\' {
                    quote_ch = None;
                }
            }
            None => match c {
                '"' | '\'' | '`' => quote_ch = Some(c),
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(t[start..start + i + 1].to_string());
                    }
                }
                _ => {}
            },
        }
        prev = c;
    }
    None
}

/// JavaScript that tries a skill's `match` on a question and runs it:
/// evaluates to null, or JSON {"args": ..., "answer": "..."}.
pub fn match_script(s: &Skill, q: &str, lang: &str, now: &str) -> String {
    alloc::format!(
        "{}\n{}\n;(function(){{ const a = match({}); if (a == null) return null; return JSON.stringify({{args: a, answer: String(run(a, {}, {}))}}); }})()",
        PRELUDE,
        s.code,
        quote(q),
        quote(lang),
        quote(now)
    )
}

/// JavaScript that runs a skill with arguments given as JSON text.
pub fn run_script(s: &Skill, args_json: &str, lang: &str, now: &str) -> String {
    // a model often writes numbers as strings ("9"): those become numbers
    alloc::format!(
        "{}\n{}\n;(function(){{ const A = JSON.parse({}); for (const k in A) if (typeof A[k] === 'string' && /^\\s*-?\\d+(?:[.,]\\d+)?\\s*$/.test(A[k])) A[k] = num(A[k]); return String(run(A, {}, {})); }})()",
        PRELUDE,
        s.code,
        quote(args_json),
        quote(lang),
        quote(now)
    )
}

/// A JavaScript string literal.
pub fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\u{2028}' => o.push_str("\\u2028"),
            '\u{2029}' => o.push_str("\\u2029"),
            c if (c as u32) < 0x20 => o.push_str(&alloc::format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

// ---------------------------------------- skills learned from questions

/// A question's shape: lowercase words with every number as #.
pub fn shape(q: &str) -> String {
    let mut out = String::new();
    let mut in_num = false;
    for c in q.to_lowercase().chars() {
        if c.is_ascii_digit() || (in_num && (c == '.' || c == ',')) {
            if !in_num {
                out.push('#');
                in_num = true;
            }
            continue;
        }
        in_num = false;
        if c == '%' {
            // a word of its own: "12,5%" and "12,5 %" have one shape
            out.push_str(" % ");
        } else if c.is_alphanumeric() || c == '#' {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The last number in a text, normalised ("1,024" -> "1024" in English,
/// "12,5" -> "12.5" and "1 024" -> "1024" in Estonian), for checking a
/// learned skill against the model's earlier answers.
pub fn last_number(t: &str, lang: &str) -> Option<String> {
    let c: Vec<char> = t.chars().collect();
    let digits3 = |i: usize| i + 3 <= c.len() && c[i..i + 3].iter().all(|x| x.is_ascii_digit()) && c.get(i + 3).map(|x| !x.is_ascii_digit()).unwrap_or(true);
    let mut last = None;
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut raw = String::new();
        while i < c.len() {
            let ch = c[i];
            if ch.is_ascii_digit() {
                raw.push(ch);
            } else if (ch == '.' || ch == ',') && c.get(i + 1).map(|x| x.is_ascii_digit()).unwrap_or(false) {
                raw.push(ch);
            } else if (ch == ' ' || ch == '\u{a0}') && lang == "et" && digits3(i + 1) {
                // a thousands space
            } else {
                break;
            }
            i += 1;
        }
        let n = if lang == "et" { raw.replace(',', ".") } else { raw.replace(',', "") };
        last = Some(n);
    }
    last
}

/// A `match` function for a question shape (`shape`): the question,
/// normalised the same way, must have exactly that shape; its numbers are
/// the arguments x1, x2, ... in order.
pub fn shape_match(shape: &str) -> String {
    let mut re = String::new();
    for (i, tok) in shape.split(' ').enumerate() {
        if i > 0 {
            re.push(' ');
        }
        for ch in tok.chars() {
            if ch == '#' {
                re.push_str("(\\d+(?:\\u0001\\d+)?)");
            } else if ch.is_alphanumeric() {
                re.push(ch);
            } else {
                re.push_str(&format!("\\u{{{:x}}}", ch as u32));
            }
        }
    }
    let n = shape.matches('#').count();
    let args: Vec<String> = (1..=n).map(|k| format!("x{}: num(m[{}].replace(\"\\u0001\", \".\"))", k, k)).collect();
    format!(
        "// match: the question's shape \"{}\" (made by AI-OS); its numbers are x1, x2, ... in order\nfunction match(q) {{\n  const s = String(q).toLowerCase().replace(/(\\d)[.,](?=\\d)/g, \"$1\\u0001\").replace(/%/g, \" % \").replace(/[^\\p{{L}}\\p{{N}}%\\u0001]+/gu, \" \").trim();\n  const m = s.match(/^{}$/u);\n  return m ? {{ {} }} : null;\n}}\n",
        shape,
        re,
        args.join(", ")
    )
}

