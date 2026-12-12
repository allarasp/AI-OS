//! Chat prompt formatting (ChatML for Qwen; Llama 3 headers).

use crate::tokenizer::Tokenizer;
use alloc::string::String;

#[derive(Clone, Debug)]
pub struct Msg {
    pub role: String,
    pub content: String,
}

impl Msg {
    pub fn new(role: &str, content: &str) -> Msg {
        Msg { role: role.into(), content: content.into() }
    }
}

/// Render a conversation and open the assistant's turn. With
/// `think == false` on Qwen3 an empty thinking block is pre-filled so the
/// model answers directly.
pub fn render(tok: &Tokenizer, msgs: &[Msg], think: bool) -> String {
    let mut s = String::new();
    if tok.token_id("<|im_start|>").is_some() {
        let mut i = 0;
        while i < msgs.len() {
            let m = &msgs[i];
            if m.role == "tool" {
                // consecutive tool results share one user turn (Qwen template)
                s.push_str("<|im_start|>user");
                while i < msgs.len() && msgs[i].role == "tool" {
                    s.push_str("\n<tool_response>\n");
                    s.push_str(&msgs[i].content);
                    s.push_str("\n</tool_response>");
                    i += 1;
                }
                s.push_str("<|im_end|>\n");
                continue;
            }
            s.push_str("<|im_start|>");
            s.push_str(&m.role);
            s.push('\n');
            s.push_str(&m.content);
            s.push_str("<|im_end|>\n");
            i += 1;
        }
        s.push_str("<|im_start|>assistant\n");
        if !think && tok.hybrid_think {
            s.push_str("<think>\n\n</think>\n\n");
        }
    } else {
        s.push_str("<|begin_of_text|>");
        for m in msgs {
            s.push_str("<|start_header_id|>");
            s.push_str(&m.role);
            s.push_str("<|end_header_id|>\n\n");
            s.push_str(&m.content);
            s.push_str("<|eot_id|>");
        }
        s.push_str("<|start_header_id|>assistant<|end_header_id|>\n\n");
    }
    s
}

/// The tools section Qwen2.5/Qwen3 are trained on, appended to the system
/// prompt. `tools` holds one JSON function schema per line.
pub fn tools_block(tools: &str) -> String {
    let mut s = String::from("\n\n# Tools\n\nYou may call one or more functions to assist with the user query.\n\nYou are provided with function signatures within <tools></tools> XML tags:\n<tools>");
    for l in tools.lines().filter(|l| !l.trim().is_empty()) {
        s.push('\n');
        s.push_str(l.trim());
    }
    s.push_str("\n</tools>\n\nFor each function call, return a json object with function name and arguments within <tool_call></tool_call> XML tags:\n<tool_call>\n{\"name\": <function-name>, \"arguments\": <args-json-object>}\n</tool_call>");
    s
}

/// Byte ranges of tool calls in generated text: `<tool_call>..</tool_call>`,
/// the `<tool>..</tool>` slip small models make, or a bare JSON object with
/// "name" and "arguments". Returns (whole span, JSON span).
fn call_spans(text: &str) -> alloc::vec::Vec<(core::ops::Range<usize>, core::ops::Range<usize>)> {
    let mut v = alloc::vec::Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let tagged = [("<tool_call>", "</tool_call>"), ("<tool>", "</tool>")].iter().find_map(|(o, c)| rest.find(o).map(|a| (a, *o, *c)));
        let bare = rest.find("{\"name\"");
        match (tagged, bare) {
            (Some((a, o, c)), b) if b.map(|b| a <= b).unwrap_or(true) => {
                let js = i + a + o.len();
                let (je, end) = match text[js..].find(c) {
                    Some(e) => (js + e, js + e + c.len()),
                    None => (text.len(), text.len()),
                };
                v.push((i + a..end, js..je));
                i = end;
            }
            (_, Some(b)) => {
                // balanced braces from the bare object's start
                let st = i + b;
                let mut depth = 0i32;
                let mut instr = false;
                let mut esc = false;
                let mut end = text.len();
                for (k, ch) in text[st..].char_indices() {
                    if instr {
                        match (esc, ch) {
                            (true, _) => esc = false,
                            (false, '\\') => esc = true,
                            (false, '"') => instr = false,
                            _ => {}
                        }
                        continue;
                    }
                    match ch {
                        '"' => instr = true,
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = st + k + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if text[st..end].contains("\"arguments\"") {
                    v.push((st..end, st..end));
                }
                i = end;
            }
            _ => break,
        }
    }
    v
}

/// The JSON of each tool call in generated text.
pub fn tool_calls(text: &str) -> alloc::vec::Vec<&str> {
    call_spans(text).into_iter().map(|(_, j)| text[j].trim()).collect()
}

/// Generated text without its tool calls (what the user should see).
pub fn strip_tool_calls(text: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for (w, _) in call_spans(text) {
        out.push_str(&text[last..w.start]);
        last = w.end;
    }
    out.push_str(&text[last..]);
    out.trim().into()
}

/// A tool call the policy let through.
pub struct Call {
    pub name: String,
    pub args: String,
}

fn content_words(s: &str) -> alloc::vec::Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2)
        .map(|w| w.to_lowercase())
        .filter(|w| !["the", "and", "you", "your", "user", "this", "that", "with", "for", "are", "has", "have", "who", "what"].contains(&w.as_str()))
        .collect()
}

/// Guard rails for a small model's tool use: at most one call per tool per
/// round, no tool already used in this request, and `remember` only for
/// facts that actually come from the user's message (no invented memories).
/// `raw` is the JSON of each call, `get` extracts (name, arguments JSON).
pub fn screen_calls(raw: &[&str], user: &str, used: &[String], get: &dyn Fn(&str) -> Option<(String, String)>) -> alloc::vec::Vec<Call> {
    let mut out: alloc::vec::Vec<Call> = alloc::vec::Vec::new();
    let uw = content_words(user);
    for r in raw {
        let Some((name, args)) = get(r) else { continue };
        if out.iter().any(|c| c.name == name) || used.contains(&name) {
            continue;
        }
        let mut args = args;
        if name == "write_file" && !["file", "save", "fail", "salvest", "kirjuta faili", "store it", "write it to", "note", "märkme"].iter().any(|k| user.to_lowercase().contains(k)) {
            continue;
        }
        if name == "remember" {
            // most of the fact must come from the user's own words; else
            // store what the user actually said (no invented memories)
            let fw = content_words(&args.replace("\"fact\"", ""));
            let shared = fw.iter().filter(|w| uw.iter().any(|u| u.starts_with(w.as_str()) || w.starts_with(u.as_str()))).count();
            if fw.is_empty() || shared * 10 < fw.len() * 7 {
                let said: String = user.lines().last().unwrap_or(user).trim().chars().take(300).collect();
                if content_words(&said).len() < 2 {
                    continue;
                }
                args = alloc::format!("{{\"fact\": \"The user said: {}\"}}", json_escape(&said));
            }
        }
        out.push(Call { name, args });
        if out.len() >= 2 {
            break;
        }
    }
    out
}

/// May the model call tools in round `round` (0-based), given the tools of
/// the previous round? A search may be followed by reading one page; a
/// skill that was not saved may be fixed and saved again (twice);
/// otherwise the model answers after one round of tools.
pub fn tools_allowed(round: usize, prev: &[String]) -> bool {
    round == 0 || (round == 1 && prev.iter().any(|n| n == "web_search")) || (round <= 2 && prev.iter().any(|n| n == "save_skill"))
}

/// The tool a question obviously needs (English and Estonian keywords).
/// The reply is then started with that call, so a small model can neither
/// skip the tool nor pick the wrong one; it only writes the arguments.
pub fn obvious_tool(q: &str) -> Option<&'static str> {
    let q = q.to_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| q.contains(k));
    if has(&["my name is", "i live in", "i am from", "i like ", "i prefer", "call me ", "mu nimi on", "minu nimi on", "ma elan", "mulle meeldib", "ma eelistan"]) {
        return Some("remember");
    }
    if has(&["make a note", "write a note", "take a note", "note:", "add a note", "shopping list", "tee märge", "märkus", "märkmesse", "ostunimekiri"]) {
        return Some("make_note");
    }
    if has(&["save it to", "save to ", "save this", "create a file", "make a file", "make file", "write a file", "tee fail", "salvesta", "kirjuta faili"]) {
        return Some("write_file");
    }
    if has(&["open ", "ava "]) && has(&[" file", " it", "fail", "seda"]) {
        return Some("open_app");
    }
    if has(&["weather", "forecast", "temperature outside", "ilm ", "ilma", "ilmateade", "ilmaennustus", "sajab", "kraadi väljas"]) {
        return Some("get_weather");
    }
    const APPS: &[&str] = &["paint", "notes", "sheets", "files", "calculator", "monitor", "browser", "learning", "kalkulaator", "märkmed"];
    if has(&["open ", "start ", "launch ", "ava ", "käivita"]) && has(APPS) {
        return Some("open_app");
    }
    if has(&["how to make", "how do i make", "recipe for", "kuidas teha"]) && !has(&["number", "first", "that ", "this ", "esimene", "seda"]) {
        return Some("web_search");
    }
    if has(&["news", "latest", "price of", "current price", "stock price", "exchange rate", "who is the", "who won", "who is president", "score of", "uudis", "hind", "kes on ", "kes võitis", "president", "prime minister", "peaminister"]) {
        return Some("web_search");
    }
    None
}

fn json_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => {}
            c => o.push(c),
        }
    }
    o
}

/// Scripts small Qwen models drift into (CJK, kana, Hangul, Thai, Arabic,
/// Hebrew, Devanagari...).
pub fn foreign_script(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x06FF | 0x0900..=0x0DFF | 0x0E00..=0x0EFF | 0x1100..=0x11FF | 0x2E80..=0x2FFF | 0x3040..=0x30FF | 0x3100..=0x318F | 0x31A0..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Token ids whose text contains a foreign script: banned while the user
/// writes in Latin/Cyrillic so the model cannot drift into Chinese/Korean.
/// Tokens that start or end a tool call, including a bare JSON object
/// (`{"`): masked when the model must answer in words. Without this a model
/// that is denied `<tool_call>` writes the call as text instead.
pub fn call_tokens(tok: &Tokenizer) -> alloc::vec::Vec<u32> {
    let mut v = alloc::vec::Vec::new();
    for id in 0..tok.vocab_size() as u32 {
        if let Ok(s) = core::str::from_utf8(tok.piece(id)) {
            if s.contains("<tool_call>") || s.contains("</tool_call>") || s.contains("<tool_response>") || s.trim_start().starts_with("{\"") || s.trim_start().starts_with("{\n") {
                v.push(id);
            }
        }
    }
    v
}

pub fn foreign_tokens(tok: &Tokenizer) -> alloc::vec::Vec<u32> {
    let mut v = alloc::vec::Vec::new();
    for id in 0..tok.vocab_size() as u32 {
        let p = tok.piece(id);
        if let Ok(s) = core::str::from_utf8(p) {
            if s.chars().any(foreign_script) {
                v.push(id);
            }
        } else if p.iter().any(|&b| b >= 0xE3 && b <= 0xED) {
            // partial UTF-8 of a 3-byte CJK/Hangul character
            v.push(id);
        }
    }
    v
}
