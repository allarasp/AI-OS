//! Juku's exam (ROADMAP decision 8): a fixed test that does not depend on
//! the model, run on every learned version, so the version that does its
//! job best stays active, whatever was trained last.
//!
//! Version 1 is the OS-skills test (`data/os_skills/bench.jsonl`, 48
//! cases): does Juku call the right tool with the right argument, answer
//! in the user's language, and use the facts from the tool result? Each
//! case is run the way the kernel runs a chat turn: after the cached
//! system prompt, greedy, with a stand-in tool result.
use crate::chat::{self, Msg};
use crate::json::{self, J};
use crate::pool::Pool;
use crate::qwen3::{Adapter, Model, Session};
use crate::sampler;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// The exam's cases, built into both the kernel and the host tool.
pub const OS_SKILLS: &str = include_str!("../data/os_skills/bench.jsonl");
/// The time every case pretends it is (the stand-in results are from then).
pub const NOW: &str = "[now: Sunday 6 December 2026, 13:30 (EET)]\n";

pub struct Case {
    pub q: String,
    /// earlier turns: (role, text)
    pub history: Vec<(String, String)>,
    /// the tool it should call (None: answer without one)
    pub tool: Option<String>,
    /// any of these must appear in the call's arguments
    pub args: Vec<String>,
    /// the stand-in tool result
    pub result: String,
    /// any of these must appear in the answer
    pub must: Vec<String>,
    /// the user writes in Estonian
    pub et: bool,
}

pub fn cases(jsonl: &str) -> Vec<Case> {
    let low = |v: &J| -> Vec<String> { v.arr().iter().filter_map(|x| x.s()).map(|x| x.to_lowercase()).collect() };
    jsonl
        .lines()
        .filter_map(json::parse)
        .filter_map(|it| {
            Some(Case {
                q: it.get("q").s()?.to_string(),
                history: it.get("history").arr().iter().filter_map(|p| Some((p.arr().first()?.s()?.to_string(), p.arr().get(1)?.s()?.to_string()))).collect(),
                tool: it.get("tool").s().map(String::from),
                args: low(it.get("arg")),
                result: it.get("result").s().unwrap_or("").to_string(),
                must: low(it.get("must")),
                et: it.get("et").b(),
            })
        })
        .collect()
}

/// What one case got right.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub tool: bool,
    /// None: the case checks no argument
    pub arg: Option<bool>,
    pub lang: bool,
    /// None: the case checks no fact
    pub fact: Option<bool>,
    pub call: Option<String>,
    pub answer: String,
}

fn english(t: &str) -> bool {
    t.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["the", "is", "are", "you", "your", "and", "of", "to", "it", "this", "that", "with", "for", "i"].contains(&w))
}

/// The tool a call names: `{"name": "x", ...}` -> x
pub fn call_name(call: &str) -> Option<String> {
    call.split("\"name\"").nth(1).and_then(|r| r.split('"').nth(1)).map(String::from)
}

/// Grade a reply: the tool call it made (if any) and its final answer.
pub fn grade(c: &Case, call: Option<&str>, answer: &str) -> Outcome {
    let name = call.and_then(call_name);
    let low = answer.to_lowercase();
    // arithmetic done right without the calculator also counts
    let tool = name == c.tool || (c.tool.as_deref() == Some("calculate") && name.is_none() && c.must.iter().any(|x| low.contains(x.as_str())));
    let arg = if c.args.is_empty() {
        None
    } else {
        let cl = call.unwrap_or("").to_lowercase();
        Some(tool && (name.is_none() || c.args.iter().any(|x| cl.contains(x.as_str()))))
    };
    let lang = if c.et { !english(answer) } else { english(answer) || !crate::reflex::is_estonian(answer) };
    let fact = if c.must.is_empty() { None } else { Some(c.must.iter().any(|x| low.contains(x.as_str()))) };
    Outcome { tool, arg, lang, fact, call: call.map(String::from), answer: answer.to_string() }
}

/// Run one case in `s`, whose first `prefix_len` tokens must be the system
/// prompt (`system`, without its ChatML wrapper). The session's other
/// tokens are replaced. None when `stop` asked to stop.
#[allow(clippy::too_many_arguments)]
pub fn run(pool: &dyn Pool, m: &Model, s: &mut Session, system: &str, ad: Option<&dyn Adapter>, c: &Case, stop: &dyn Fn() -> bool) -> Option<Outcome> {
    run_with(pool, m, s, system, ad, c, "", stop)
}

/// `run` with memory facts in the user's message, as the kernel puts them
/// (`[now]`, `[facts]`, the language hint, the question).
#[allow(clippy::too_many_arguments)]
pub fn run_with(pool: &dyn Pool, m: &Model, s: &mut Session, system: &str, ad: Option<&dyn Adapter>, c: &Case, facts: &str, stop: &dyn Fn() -> bool) -> Option<Outcome> {
    run_guess(pool, m, s, system, ad, c, facts, stop, None)
}

/// `run_with` with a guesser for speculative decoding (`None`: prompt
/// lookup when `spec::LOOKUP` is on).
#[allow(clippy::too_many_arguments)]
pub fn run_guess(pool: &dyn Pool, m: &Model, s: &mut Session, system: &str, ad: Option<&dyn Adapter>, c: &Case, facts: &str, stop: &dyn Fn() -> bool, mut guesser: Option<&mut dyn crate::spec::Guess>) -> Option<Outcome> {
    let lang = if crate::reflex::is_estonian(&c.q) { "[The user writes in Estonian: answer in Estonian.]\n" } else { "" };
    let mut msgs = alloc::vec![Msg::new("system", system)];
    for (role, text) in &c.history {
        msgs.push(Msg::new(role, &if role == "user" { format!("{}{}", NOW, text) } else { text.clone() }));
    }
    let facts = if facts.trim().is_empty() { String::new() } else { format!("[{}]\n", facts.trim_end()) };
    msgs.push(Msg::new("user", &format!("{}{}{}{}", NOW, facts, lang, c.q)));
    let calltok = chat::call_tokens(&m.tok);
    let foreign = chat::foreign_tokens(&m.tok);
    let ban_foreign = !c.q.chars().any(chat::foreign_script);
    let mut gen = |msgs: &[Msg], allow: bool| -> Option<String> {
        let ids = m.tok.encode(&chat::render(&m.tok, msgs, false), true);
        let common = s.tokens.iter().zip(ids.iter()).take_while(|(a, b)| a == b).count().min(ids.len() - 1);
        s.truncate(common);
        let lg = m.forward_with(pool, s, &ids[common..], false, ad).ok()?;
        let mask = |lg: &mut [f32]| {
            if !allow {
                for &t in &calltok {
                    lg[t as usize] = f32::NEG_INFINITY;
                }
            }
            if ban_foreign {
                for &t in &foreign {
                    lg[t as usize] = f32::NEG_INFINITY;
                }
            }
        };
        let out = match guesser.as_mut() {
            Some(g) => crate::spec::decode_with(pool, m, s, ad, lg, 160, &mask, &mut |lg, _| sampler::argmax(lg), stop, Some(&mut **g))?,
            None => crate::spec::decode(pool, m, s, ad, lg, 160, &mask, &mut |lg, _| sampler::argmax(lg), stop)?,
        };
        Some(m.tok.decode(&out))
    };
    let first = gen(&msgs, true)?;
    let call = chat::tool_calls(&first).into_iter().next().map(|c| c.to_string());
    let answer = match &call {
        None => chat::strip_tool_calls(&first).trim().to_string(),
        Some(_) => {
            msgs.push(Msg::new("assistant", &first));
            msgs.push(Msg::new("tool", &c.result));
            gen(&msgs, false)?.trim().to_string()
        }
    };
    Some(grade(c, call.as_deref(), &answer))
}

/// The totals of an exam run.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Score {
    pub n: u32,
    pub tool: u32,
    pub arg: u32,
    pub arg_n: u32,
    pub lang: u32,
    pub fact: u32,
    pub fact_n: u32,
}

impl Score {
    pub fn add(&mut self, o: &Outcome) {
        self.n += 1;
        self.tool += o.tool as u32;
        self.lang += o.lang as u32;
        if let Some(a) = o.arg {
            self.arg_n += 1;
            self.arg += a as u32;
        }
        if let Some(f) = o.fact {
            self.fact_n += 1;
            self.fact += f as u32;
        }
    }
    fn pc(a: u32, b: u32) -> f32 {
        if b == 0 {
            100.0
        } else {
            100.0 * a as f32 / b as f32
        }
    }
    /// One number, 0-100: the mean of tool, argument, fact and language.
    pub fn points(&self) -> f32 {
        if self.n == 0 {
            return 0.0;
        }
        (Self::pc(self.tool, self.n) + Self::pc(self.arg, self.arg_n) + Self::pc(self.fact, self.fact_n) + Self::pc(self.lang, self.n)) / 4.0
    }
    /// "48/38/26/36/48/25/29": n, tool, arg, arg_n, lang, fact, fact_n
    pub fn to_text(&self) -> String {
        format!("{}/{}/{}/{}/{}/{}/{}", self.n, self.tool, self.arg, self.arg_n, self.lang, self.fact, self.fact_n)
    }
    pub fn from_text(t: &str) -> Option<Score> {
        let v: Vec<u32> = t.split('/').filter_map(|x| x.parse().ok()).collect();
        if v.len() != 7 {
            return None;
        }
        Some(Score { n: v[0], tool: v[1], arg: v[2], arg_n: v[3], lang: v[4], fact: v[5], fact_n: v[6] })
    }
    pub fn describe(&self) -> String {
        format!(
            "{:.0} points: tool {:.0}%, argument {:.0}%, facts {:.0}%, language {:.0}% ({} cases)",
            self.points(),
            Self::pc(self.tool, self.n),
            Self::pc(self.arg, self.arg_n),
            Self::pc(self.fact, self.fact_n),
            Self::pc(self.lang, self.n),
            self.n
        )
    }
}

/// Tool-use practice for training (never the exam's cases): the OS-skills
/// training conversations with the model's own checked answers, as
/// (role, content) turns for `train::encode_chat`. Package learning mixes
/// these in, so a package does not wear tool use away (the 2026-12-10
/// audit: tool use fell from 94% to 62% over a package).
pub fn practice() -> Vec<Vec<(String, String)>> {
    let answers: Vec<String> = include_str!("../data/os_skills/train.jsonl.answers").split('\n').map(|a| a.replace("\\n", "\n")).collect();
    let mut out = Vec::new();
    for (i, line) in include_str!("../data/os_skills/train.jsonl").lines().enumerate() {
        let (Some(it), Some(ans)) = (json::parse(line), answers.get(i)) else { continue };
        let Some(q) = it.get("q").s() else { continue };
        let et = it.get("et").b();
        let ans = ans.trim();
        // the checks the adapter's training used: not empty, no tool markup,
        // not rambling, the user's language
        if ans.is_empty() || ans.contains("<tool_call>") || ans.len() > 900 || (if et { english(ans) } else { !english(ans) }) {
            continue;
        }
        let mut turns = Vec::new();
        for p in it.get("history").arr() {
            let (Some(role), Some(text)) = (p.arr().first().and_then(|x| x.s()), p.arr().get(1).and_then(|x| x.s())) else { continue };
            turns.push((role.to_string(), if role == "user" { format!("{}{}", NOW, text) } else { text.to_string() }));
        }
        let lang = if crate::reflex::is_estonian(q) { "[The user writes in Estonian: answer in Estonian.]\n" } else { "" };
        turns.push(("user".to_string(), format!("{}{}{}", NOW, lang, q)));
        match it.get("call") {
            J::Null => {}
            c => {
                turns.push(("assistant".to_string(), format!("<tool_call>\n{}\n</tool_call>", json::dump(c))));
                turns.push(("tool".to_string(), it.get("result").s().unwrap_or("").to_string()));
            }
        }
        turns.push(("assistant".to_string(), ans.to_string()));
        out.push(turns);
    }
    out
}
