//! Byte-level BPE tokenizer (GPT-2 family: Qwen2/Qwen3, Llama 3) read from
//! GGUF metadata, with a hand-written matcher for the Qwen2 pre-tokenizer
//! pattern (no regex engine):
//!
//!   's|'t|'re|'ve|'m|'ll|'d | [^\r\n\pL\pN]?\pL+ | \pN | ?[^\s\pL\pN]+[\r\n]*
//!   | \s*[\r\n]+ | \s+(?!\S) | \s+

use crate::gguf::Gguf;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use hashbrown::HashMap;

pub struct Tokenizer {
    /// decoded bytes of every token (control tokens: their text)
    pieces: Vec<Vec<u8>>,
    kind: Vec<u8>,
    enc: HashMap<String, u32>,
    merges: HashMap<(u32, u32), (u32, u32)>,
    byte_tok: [u32; 256],
    /// control / user-defined tokens, longest first
    specials: Vec<(Vec<u8>, u32)>,
    pub bos: Option<u32>,
    pub eos: u32,
    pub eot: Vec<u32>,
    /// the model has a thinking mode that can be switched off with an empty
    /// `<think></think>` block (hybrid Qwen3; not Qwen3-2507 Instruct)
    pub hybrid_think: bool,
}

fn byte_to_unicode() -> [char; 256] {
    let mut t = ['\0'; 256];
    let mut n = 0u32;
    for b in 0..256u32 {
        let printable = (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b);
        t[b as usize] = if printable {
            char::from_u32(b).unwrap()
        } else {
            n += 1;
            char::from_u32(255 + n).unwrap()
        };
    }
    t
}

#[inline]
fn is_l(c: char) -> bool {
    c.is_alphabetic()
}
#[inline]
fn is_n(c: char) -> bool {
    c.is_numeric()
}
#[inline]
fn is_nl(c: char) -> bool {
    c == '\r' || c == '\n'
}

/// Split text into pre-tokens (byte ranges).
pub fn pretokenize(s: &str) -> Vec<(usize, usize)> {
    let cs: Vec<(usize, char)> = s.char_indices().collect();
    let n = cs.len();
    let at = |i: usize| if i < n { cs[i].0 } else { s.len() };
    let ch = |i: usize| if i < n { Some(cs[i].1) } else { None };
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let c = cs[i].1;
        let mut end = 0usize; // exclusive char index, 0 = no match
        // contractions
        if c == '\'' {
            let l1 = ch(i + 1).map(|c| c.to_ascii_lowercase());
            let l2 = ch(i + 2).map(|c| c.to_ascii_lowercase());
            match (l1, l2) {
                (Some('r'), Some('e')) | (Some('v'), Some('e')) | (Some('l'), Some('l')) => end = i + 3,
                (Some('s'), _) | (Some('t'), _) | (Some('m'), _) | (Some('d'), _) => end = i + 2,
                _ => {}
            }
        }
        // [^\r\n\pL\pN]?\pL+
        if end == 0 {
            let mut j = i;
            if !is_nl(c) && !is_l(c) && !is_n(c) && ch(i + 1).is_some_and(is_l) {
                j += 1;
            }
            if ch(j).is_some_and(is_l) {
                while ch(j).is_some_and(is_l) {
                    j += 1;
                }
                end = j;
            }
        }
        // \pN
        if end == 0 && is_n(c) {
            end = i + 1;
        }
        // ' ?[^\s\pL\pN]+[\r\n]*'
        if end == 0 {
            let mut j = i;
            if c == ' ' {
                j += 1;
            }
            let p = |c: char| !c.is_whitespace() && !is_l(c) && !is_n(c);
            if ch(j).is_some_and(p) {
                while ch(j).is_some_and(p) {
                    j += 1;
                }
                while ch(j).is_some_and(is_nl) {
                    j += 1;
                }
                end = j;
            }
        }
        if end == 0 && c.is_whitespace() {
            let mut j = i;
            let mut last_nl = None;
            while let Some(w) = ch(j).filter(|c| c.is_whitespace()) {
                if is_nl(w) {
                    last_nl = Some(j);
                }
                j += 1;
            }
            if let Some(k) = last_nl {
                end = k + 1; // \s*[\r\n]+
            } else if j < n && j - i >= 2 {
                end = j - 1; // \s+(?!\S): leave one space for the next word
            } else {
                end = j; // \s+
            }
        }
        if end == 0 {
            end = i + 1;
        }
        out.push((at(i), at(end)));
        i = end;
    }
    out
}

impl Tokenizer {
    pub fn from_gguf(g: &Gguf) -> Result<Tokenizer, String> {
        let model = g.s("tokenizer.ggml.model").unwrap_or("");
        if model != "gpt2" {
            return Err(alloc::format!("tokenizer '{}' not supported (need byte-level BPE)", model));
        }
        let toks = g.get("tokenizer.ggml.tokens").and_then(|v| v.as_arr()).ok_or("no tokens in GGUF")?;
        let types = g.get("tokenizer.ggml.token_type").and_then(|v| v.as_arr());
        let merges = g.get("tokenizer.ggml.merges").and_then(|v| v.as_arr()).ok_or("no merges in GGUF")?;
        let b2u = byte_to_unicode();
        let mut u2b: HashMap<char, u8> = HashMap::new();
        for (b, c) in b2u.iter().enumerate() {
            u2b.insert(*c, b as u8);
        }
        let mut pieces = Vec::with_capacity(toks.len());
        let mut kind = Vec::with_capacity(toks.len());
        let mut enc = HashMap::with_capacity(toks.len());
        let mut specials = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            let s = t.as_str().unwrap_or("");
            let k = types.and_then(|a| a.get(i)).and_then(|v| v.as_u64()).unwrap_or(1) as u8;
            kind.push(k);
            if k == 3 || k == 4 {
                pieces.push(s.as_bytes().to_vec());
                if !s.is_empty() {
                    specials.push((s.as_bytes().to_vec(), i as u32));
                }
            } else {
                pieces.push(s.chars().map(|c| *u2b.get(&c).unwrap_or(&b'?')).collect());
            }
            enc.insert(String::from(s), i as u32);
        }
        specials.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        let mut byte_tok = [0u32; 256];
        for b in 0..256 {
            let mut s = String::new();
            s.push(b2u[b]);
            byte_tok[b] = *enc.get(&s).ok_or("tokenizer lacks byte tokens")?;
        }
        let mut mm = HashMap::with_capacity(merges.len());
        for (rank, m) in merges.iter().enumerate() {
            let m = m.as_str().unwrap_or("");
            let Some((a, b)) = m.split_once(' ') else { continue };
            let (Some(&ia), Some(&ib)) = (enc.get(a), enc.get(b)) else { continue };
            let mut ab = String::from(a);
            ab.push_str(b);
            if let Some(&iab) = enc.get(&ab) {
                mm.insert((ia, ib), (rank as u32, iab));
            }
        }
        let id = |k: &str| g.u(k).map(|v| v as u32);
        let eos = id("tokenizer.ggml.eos_token_id").unwrap_or(0);
        let mut eot = vec![eos];
        for name in ["<|im_end|>", "<|endoftext|>", "<|eot_id|>", "<|end_of_text|>", "<|im_start|>"] {
            if let Some(&t) = enc.get(name) {
                if !eot.contains(&t) {
                    eot.push(t);
                }
            }
        }
        let hybrid_think = match g.s("tokenizer.chat_template") {
            Some(t) => t.contains("enable_thinking"),
            None => specials_has_think(&pieces),
        };
        let add_bos = g.get("tokenizer.ggml.add_bos_token").map(|v| matches!(v, crate::gguf::Value::Bool(true))).unwrap_or(false);
        Ok(Tokenizer {
            pieces,
            kind,
            enc,
            merges: mm,
            byte_tok,
            specials,
            bos: if add_bos { id("tokenizer.ggml.bos_token_id") } else { None },
            eos,
            eot,
            hybrid_think,
        })
    }

    pub fn vocab_size(&self) -> usize {
        self.pieces.len()
    }

    pub fn token_id(&self, s: &str) -> Option<u32> {
        self.enc.get(s).copied()
    }

    fn bpe(&self, word: &[u8], out: &mut Vec<u32>) {
        let mut sym: Vec<u32> = word.iter().map(|&b| self.byte_tok[b as usize]).collect();
        while sym.len() > 1 {
            let mut best = (u32::MAX, 0usize, 0u32);
            for i in 0..sym.len() - 1 {
                if let Some(&(rank, id)) = self.merges.get(&(sym[i], sym[i + 1])) {
                    if rank < best.0 {
                        best = (rank, i, id);
                    }
                }
            }
            if best.0 == u32::MAX {
                break;
            }
            let (_, i, id) = best;
            sym[i] = id;
            sym.remove(i + 1);
        }
        out.extend_from_slice(&sym);
    }

    fn encode_plain(&self, s: &str, out: &mut Vec<u32>) {
        for (a, b) in pretokenize(s) {
            self.bpe(&s.as_bytes()[a..b], out);
        }
    }

    /// Encode text. With `special`, control tokens written in the text
    /// (`<|im_start|>`) become their ids; otherwise they are plain text.
    pub fn encode(&self, s: &str, special: bool) -> Vec<u32> {
        let mut out = Vec::new();
        if let Some(b) = self.bos {
            out.push(b);
        }
        if !special {
            self.encode_plain(s, &mut out);
            return out;
        }
        let bytes = s.as_bytes();
        let mut start = 0;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'<' {
                if let Some((p, id)) = self.specials.iter().find(|(p, _)| bytes[i..].starts_with(p)) {
                    self.encode_plain(&s[start..i], &mut out);
                    out.push(*id);
                    i += p.len();
                    start = i;
                    continue;
                }
            }
            i += 1;
        }
        self.encode_plain(&s[start..], &mut out);
        out
    }

    pub fn piece(&self, t: u32) -> &[u8] {
        self.pieces.get(t as usize).map(|v| v.as_slice()).unwrap_or(b"")
    }

    pub fn is_special(&self, t: u32) -> bool {
        matches!(self.kind.get(t as usize), Some(3))
    }

    pub fn decode(&self, toks: &[u32]) -> String {
        let mut b = Vec::new();
        for &t in toks {
            b.extend_from_slice(self.piece(t));
        }
        String::from_utf8_lossy(&b).into_owned()
    }
}

/// Turns a token stream into valid UTF-8 text, holding back incomplete
/// multi-byte sequences until the next token completes them.
#[derive(Default)]
pub struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        match core::str::from_utf8(&self.pending) {
            Ok(s) => {
                let r = String::from(s);
                self.pending.clear();
                r
            }
            Err(e) => {
                let ok = e.valid_up_to();
                let bad_tail = e.error_len().is_some();
                let r = String::from_utf8_lossy(&self.pending[..if bad_tail { self.pending.len() } else { ok }]).into_owned();
                if bad_tail {
                    self.pending.clear();
                } else {
                    self.pending.drain(..ok);
                }
                r
            }
        }
    }
}

fn specials_has_think(pieces: &[Vec<u8>]) -> bool {
    pieces.iter().any(|p| p.as_slice() == b"<think>")
}
