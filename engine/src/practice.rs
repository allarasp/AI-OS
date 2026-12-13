//! Learning from verified results (ROADMAP phase F), JavaScript first.
//!
//! A practice task is a programming exercise with hidden tests
//! (`data/practice/js.jsonl`, written for AI-OS): the prompt, test
//! expressions that must be `true`, and a reference solution (only used to
//! check the tests themselves; never shown to the model or trained on).
//! Juku writes a solution, AI-OS runs it with the tests in QuickJS (no
//! natives, a memory and a time limit), and only a solution that passes
//! every test becomes training material: the task's prompt with that code
//! as the answer. Tasks marked `held` are never practised: Juku's score on
//! them (one greedy attempt each) measures whether the learning works.
use crate::json::{self, J};
use crate::skill::quote;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const JS: &str = include_str!("../data/practice/js.jsonl");

/// What the model is told after the task, so the answer is only code.
pub const FORMAT: &str = "Answer with the code only, in one ```javascript block.";

#[derive(Clone, Debug, Default)]
pub struct Task {
    pub id: String,
    /// held out: measured, never practised or trained on
    pub held: bool,
    pub prompt: String,
    pub tests: Vec<String>,
    pub reference: String,
}

pub fn parse(jsonl: &str) -> Vec<Task> {
    jsonl
        .lines()
        .filter_map(|l| {
            let j = json::parse(l)?;
            Some(Task {
                id: j.get("id").s()?.to_string(),
                held: j.get("split").s() == Some("held"),
                prompt: j.get("prompt").s()?.to_string(),
                tests: j.get("tests").arr().iter().filter_map(|t| t.s().map(String::from)).collect(),
                reference: j.get("ref").s().unwrap_or("").to_string(),
            })
        })
        .filter(|t| !t.tests.is_empty())
        .collect()
}

pub fn tasks() -> Vec<Task> {
    parse(JS)
}

/// The user message for a task.
pub fn ask(t: &Task) -> String {
    format!("{}\n\n{}", t.prompt, FORMAT)
}

/// The follow-up after a failed attempt.
pub fn repair(failure: &str) -> String {
    format!("The code failed a test: {}. Fix it. {}", failure.chars().take(400).collect::<String>(), FORMAT)
}

/// The training answer for verified code.
pub fn answer_text(code: &str) -> String {
    format!("```javascript\n{}\n```", code.trim())
}

/// The code in a model's answer: the first fenced block (```javascript,
/// ```js or bare), else the whole answer when it looks like code.
pub fn code_of(answer: &str) -> Option<String> {
    let a = answer.trim();
    let code = match a.split_once("```") {
        Some((_, rest)) => {
            let body = match rest.split_once('\n') {
                Some((lang, body)) if !lang.contains(' ') => body,
                _ => rest,
            };
            body.split("```").next().unwrap_or("")
        }
        None if a.contains("function") || a.contains("class ") || a.contains("=>") => a,
        None => return None,
    };
    // ES module syntax has no meaning in a plain script
    let code: Vec<String> = code
        .lines()
        .map(|l| {
            let t = l.trim_start();
            let ind = &l[..l.len() - t.len()];
            match t.strip_prefix("export default ").or_else(|| t.strip_prefix("export ")) {
                Some(r) => format!("{}{}", ind, r),
                None => l.to_string(),
            }
        })
        .collect();
    let code = code.join("\n").trim().to_string();
    (!code.is_empty()).then_some(code)
}

/// The script that runs `code` and then each test (indirect eval, so the
/// code's top-level functions and classes are in scope). Its value is a
/// JSON array: `true` for a passed test, otherwise why it failed.
pub fn script(code: &str, tests: &[String]) -> String {
    let ts: Vec<String> = tests.iter().map(|t| quote(t)).collect();
    format!(
        r#"var eq = function (a, b) {{ return JSON.stringify(a) === JSON.stringify(b); }};
var module = {{ exports: {{}} }}, exports = module.exports;
if (typeof console === "undefined") globalThis.console = {{ log: function () {{}}, error: function () {{}}, warn: function () {{}} }};
{}
;(function () {{
  var T = [{}], r = [];
  for (var i = 0; i < T.length; i++) {{
    var t = T[i];
    try {{
      var v = (0, eval)(t);
      if (v === true) {{ r.push(true); continue; }}
      var why = "it was false";
      var k = t.indexOf(" === ");
      if (k > 0 && t.indexOf("(function") !== 0) {{
        try {{ var g = (0, eval)(t.slice(0, k)); why = t.slice(0, k) + " gave " + (typeof g === "string" ? JSON.stringify(g) : String(JSON.stringify(g))); }} catch (e) {{}}
      }}
      r.push(why);
    }} catch (e) {{ r.push("it threw " + String(e)); }}
  }}
  return JSON.stringify(r);
}})()"#,
        code,
        ts.join(", ")
    )
}

/// The outcome of running a solution's tests.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub passed: usize,
    pub total: usize,
    /// the first failure, as the model should read it ("test 2: ...")
    pub failure: Option<String>,
}

impl Verdict {
    pub fn ok(&self) -> bool {
        self.total > 0 && self.passed == self.total
    }
}

/// Read the script's value (or the error that stopped it: a syntax error,
/// the time limit) into a verdict.
pub fn verdict(result: Result<&str, &str>, tests: &[String]) -> Verdict {
    let total = tests.len();
    let out = match result {
        Ok(o) => o,
        Err(e) => {
            let e = e.lines().next().unwrap_or("").trim();
            return Verdict { passed: 0, total, failure: Some(format!("the code did not run: {}", e)) };
        }
    };
    let Some(j) = json::parse(out) else {
        return Verdict { passed: 0, total, failure: Some(format!("the tests gave {}", out.chars().take(200).collect::<String>())) };
    };
    let items = j.arr();
    let mut passed = 0;
    let mut failure = None;
    for (i, it) in items.iter().enumerate() {
        match it {
            J::B(true) => passed += 1,
            other => {
                if failure.is_none() {
                    failure = Some(format!("test `{}`: {}", tests.get(i).map(|s| s.as_str()).unwrap_or(""), other.s().unwrap_or("failed")));
                }
            }
        }
    }
    Verdict { passed: if items.len() == total { passed } else { 0 }, total, failure }
}

/// One line of the verified-results file: what is trained on.
pub fn record_line(task: &Task, code: &str, attempt: usize, version: u32) -> String {
    format!(
        "{{\"task\":{},\"source\":\"aios-practice-js\",\"attempt\":{},\"version\":{},\"prompt\":{},\"answer\":{}}}",
        quote(&task.id),
        attempt,
        version,
        quote(&ask(task)),
        quote(&answer_text(code))
    )
}

/// Read the verified-results file: (task id, prompt, answer).
pub fn read_records(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|l| {
            let j = json::parse(l)?;
            Some((j.get("task").s()?.to_string(), j.get("prompt").s()?.to_string(), j.get("answer").s()?.to_string()))
        })
        .collect()
}
