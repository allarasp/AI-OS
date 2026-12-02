//! Server-sent events from the Messages API, accumulated back into the same
//! message JSON a non-streaming call returns, so history handling stays
//! identical. Meanwhile the visible text is exposed for live display.

use crate::sys::json::{self, Node};
use crate::sys::model::esc;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

enum Block {
    Text(String),
    Thinking { text: String, sig: String },
    Tool { id: String, name: String, input: String },
    Raw(String),
}

#[derive(Default)]
pub struct Acc {
    pending: Vec<u8>,
    blocks: Vec<Block>,
    model: String,
    stop: String,
    stop_details: String,
    out_tokens: u64,
    pub error: Option<String>,
    pub events: u32,
}

fn s<'a>(n: Option<&'a Node>) -> &'a str {
    n.and_then(|n| n.str()).unwrap_or("")
}

impl Acc {
    /// Feed raw bytes; returns true if the visible text changed.
    pub fn feed(&mut self, bytes: &[u8]) -> bool {
        self.pending.extend_from_slice(bytes);
        let mut changed = false;
        loop {
            let Some(p) = self.pending.windows(2).position(|w| w == b"\n\n") else { break };
            let ev: Vec<u8> = self.pending.drain(..p + 2).collect();
            let ev = String::from_utf8_lossy(&ev).into_owned();
            let mut data = String::new();
            for line in ev.lines() {
                if let Some(d) = line.strip_prefix("data:") {
                    data.push_str(d.trim_start());
                }
            }
            if data.is_empty() {
                continue;
            }
            self.events += 1;
            if let Ok(doc) = json::parse(&data) {
                changed |= self.event(&doc, &data);
            }
        }
        changed
    }

    fn event(&mut self, d: &Node, raw: &str) -> bool {
        match s(d.get("type")) {
            "message_start" => {
                self.model = s(d.path("message.model")).to_string();
                false
            }
            "content_block_start" => {
                let Some(cb) = d.get("content_block") else { return false };
                let b = match s(cb.get("type")) {
                    "text" => Block::Text(s(cb.get("text")).to_string()),
                    "thinking" => Block::Thinking { text: s(cb.get("thinking")).to_string(), sig: s(cb.get("signature")).to_string() },
                    "tool_use" => Block::Tool { id: s(cb.get("id")).to_string(), name: s(cb.get("name")).to_string(), input: String::new() },
                    _ => Block::Raw(cb.raw(raw).to_string()),
                };
                self.blocks.push(b);
                false
            }
            "content_block_delta" => {
                let Some(dl) = d.get("delta") else { return false };
                let idx = d.get("index").and_then(|n| n.num()).map(|f| f as usize).unwrap_or(self.blocks.len().saturating_sub(1));
                let Some(b) = self.blocks.get_mut(idx) else { return false };
                match (s(dl.get("type")), b) {
                    ("text_delta", Block::Text(t)) => {
                        t.push_str(s(dl.get("text")));
                        true
                    }
                    ("thinking_delta", Block::Thinking { text, .. }) => {
                        text.push_str(s(dl.get("thinking")));
                        false
                    }
                    ("signature_delta", Block::Thinking { sig, .. }) => {
                        sig.push_str(s(dl.get("signature")));
                        false
                    }
                    ("input_json_delta", Block::Tool { input, .. }) => {
                        input.push_str(s(dl.get("partial_json")));
                        false
                    }
                    _ => false,
                }
            }
            "message_delta" => {
                if let Some(r) = d.path("delta.stop_reason").and_then(|n| n.str()) {
                    self.stop = r.to_string();
                }
                if let Some(sd) = d.path("delta.stop_details") {
                    self.stop_details = sd.raw(raw).to_string();
                }
                if let Some(t) = d.path("usage.output_tokens").and_then(|n| n.num()) {
                    self.out_tokens = t as u64;
                }
                false
            }
            "error" => {
                self.error = Some(d.get("error").map(|e| e.raw(raw).to_string()).unwrap_or_else(|| raw.to_string()));
                false
            }
            _ => false,
        }
    }

    /// Text produced so far (for the live card).
    pub fn text(&self) -> String {
        let mut out = String::new();
        for b in &self.blocks {
            if let Block::Text(t) = b {
                out.push_str(t);
            }
        }
        out
    }

    pub fn thinking(&self) -> bool {
        matches!(self.blocks.last(), Some(Block::Thinking { .. }))
    }

    /// The complete message, shaped like a non-streaming response.
    pub fn to_json(&self) -> String {
        if let Some(e) = &self.error {
            return format!("{{\"type\":\"error\",\"error\":{}}}", e);
        }
        let mut c = String::from("[");
        for (i, b) in self.blocks.iter().enumerate() {
            if i > 0 {
                c.push(',');
            }
            match b {
                Block::Text(t) => c.push_str(&format!("{{\"type\":\"text\",\"text\":{}}}", esc(t))),
                Block::Thinking { text, sig } => c.push_str(&format!("{{\"type\":\"thinking\",\"thinking\":{},\"signature\":{}}}", esc(text), esc(sig))),
                Block::Tool { id, name, input } => {
                    let inp = if input.trim().is_empty() { "{}" } else { input.as_str() };
                    c.push_str(&format!("{{\"type\":\"tool_use\",\"id\":{},\"name\":{},\"input\":{}}}", esc(id), esc(name), inp))
                }
                Block::Raw(r) => c.push_str(r),
            }
        }
        c.push(']');
        format!(
            "{{\"type\":\"message\",\"model\":{},\"stop_reason\":{},\"stop_details\":{},\"usage\":{{\"output_tokens\":{}}},\"content\":{}}}",
            esc(&self.model),
            esc(&self.stop),
            if self.stop_details.is_empty() { "null" } else { &self.stop_details },
            self.out_tokens,
            c
        )
    }
}
