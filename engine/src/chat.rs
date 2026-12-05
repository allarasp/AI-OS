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
        for m in msgs {
            s.push_str("<|im_start|>");
            s.push_str(&m.role);
            s.push('\n');
            s.push_str(&m.content);
            s.push_str("<|im_end|>\n");
        }
        s.push_str("<|im_start|>assistant\n");
        if !think && tok.token_id("<think>").is_some() {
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
