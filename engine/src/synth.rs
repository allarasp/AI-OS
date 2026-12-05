//! Building new models: a deterministic random-weight Qwen3-architecture
//! model with a donor's tokenizer (tests, and the starting point for
//! training a model from scratch).

use crate::gguf::{GType, Gguf, Writer};
use crate::kernels::quantize_row_q8_0;
use alloc::format;
use alloc::vec::Vec;

pub struct Shape {
    pub layers: usize,
    pub dim: usize,
    pub heads: usize,
    pub kv_heads: usize,
    pub head_dim: usize,
    pub ff: usize,
    pub ctx: usize,
}

pub struct Rng(pub u64);
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// uniform in [-1, 1)
    pub fn uniform(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
    /// approximately standard normal (sum of 4 uniforms, variance-corrected)
    pub fn normal(&mut self) -> f32 {
        (self.uniform() + self.uniform() + self.uniform() + self.uniform()) * 0.866_025_4
    }
}

fn mat(w: &mut Writer, rng: &mut Rng, name: &str, cols: usize, rows: usize, std: f32) {
    let mut data = Vec::with_capacity(rows * cols / 32 * 34);
    let mut row = alloc::vec![0f32; cols];
    for _ in 0..rows {
        for v in row.iter_mut() {
            *v = rng.normal() * std;
        }
        quantize_row_q8_0(&row, &mut data);
    }
    w.tensor(name, &[cols as u64, rows as u64], GType::Q8_0, data);
}

fn ones(w: &mut Writer, name: &str, n: usize) {
    let mut d = Vec::with_capacity(n * 4);
    for _ in 0..n {
        d.extend_from_slice(&1f32.to_le_bytes());
    }
    w.tensor(name, &[n as u64], GType::F32, d);
}

/// A minimal byte-level BPE vocabulary (256 byte tokens, a few merges,
/// ChatML specials) for self-contained tests.
pub fn byte_vocab() -> Gguf {
    use crate::gguf::Value;
    let b2u = {
        let mut t = alloc::vec::Vec::new();
        let mut n = 0u32;
        for b in 0..256u32 {
            let printable = (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b);
            t.push(if printable { char::from_u32(b).unwrap() } else { n += 1; char::from_u32(255 + n).unwrap() });
        }
        t
    };
    let mut toks: Vec<alloc::string::String> = b2u.iter().map(|c| { let mut s = alloc::string::String::new(); s.push(*c); s }).collect();
    let mut types = alloc::vec![1u64; 256];
    let merges = ["\u{120} t", "h e", "\u{120}t he", "i n", "\u{120} a", "e r", "o n"];
    let mut mv = Vec::new();
    for m in merges {
        let (a, b) = m.split_once(' ').unwrap();
        toks.push(alloc::format!("{}{}", a, b));
        types.push(1);
        mv.push(Value::Str(m.into()));
    }
    for sp in ["<|endoftext|>", "<|im_start|>", "<|im_end|>", "<think>", "</think>"] {
        toks.push(sp.into());
        types.push(3);
    }
    let eos = toks.len() as u64 - 3;
    let kv = alloc::vec![
        (alloc::string::String::from("tokenizer.ggml.model"), Value::Str("gpt2".into())),
        ("tokenizer.ggml.pre".into(), Value::Str("qwen2".into())),
        ("tokenizer.ggml.tokens".into(), Value::Arr(toks.into_iter().map(Value::Str).collect())),
        ("tokenizer.ggml.token_type".into(), Value::Arr(types.into_iter().map(|t| Value::I(t as i64)).collect())),
        ("tokenizer.ggml.merges".into(), Value::Arr(mv)),
        ("tokenizer.ggml.eos_token_id".into(), Value::U(eos)),
        ("tokenizer.ggml.add_bos_token".into(), Value::Bool(false)),
    ];
    let kv_ty = alloc::vec![(8, 0), (8, 0), (9, 8), (9, 5), (9, 8), (4, 0), (7, 0)];
    Gguf { version: 3, kv, kv_ty, tensors: Vec::new(), data_start: 0 }
}

/// A new Qwen3-architecture GGUF with random weights and `donor`'s
/// tokenizer.
pub fn random_qwen3(donor: &Gguf, s: &Shape, name: &str, seed: u64) -> Vec<u8> {
    let mut w = Writer::new();
    w.str("general.architecture", "qwen3");
    w.str("general.name", name);
    w.u32("general.alignment", 32);
    w.u32("general.file_type", 7);
    w.u32("qwen3.block_count", s.layers as u32);
    w.u32("qwen3.context_length", s.ctx as u32);
    w.u32("qwen3.embedding_length", s.dim as u32);
    w.u32("qwen3.feed_forward_length", s.ff as u32);
    w.u32("qwen3.attention.head_count", s.heads as u32);
    w.u32("qwen3.attention.head_count_kv", s.kv_heads as u32);
    w.u32("qwen3.attention.key_length", s.head_dim as u32);
    w.u32("qwen3.attention.value_length", s.head_dim as u32);
    w.f32("qwen3.rope.freq_base", 1_000_000.0);
    w.f32("qwen3.attention.layer_norm_rms_epsilon", 1e-6);
    w.copy_kv(donor, |k| k.starts_with("tokenizer.") && k != "tokenizer.chat_template");
    let vocab = donor.get("tokenizer.ggml.tokens").and_then(|v| v.as_arr()).map(|a| a.len()).unwrap_or(0);
    let mut rng = Rng(seed | 1);
    let emb_std = 1.0;
    mat(&mut w, &mut rng, "token_embd.weight", s.dim, vocab, emb_std);
    ones(&mut w, "output_norm.weight", s.dim);
    let qd = s.heads * s.head_dim;
    let kvd = s.kv_heads * s.head_dim;
    for l in 0..s.layers {
        let p = |x: &str| format!("blk.{}.{}", l, x);
        ones(&mut w, &p("attn_norm.weight"), s.dim);
        ones(&mut w, &p("ffn_norm.weight"), s.dim);
        ones(&mut w, &p("attn_q_norm.weight"), s.head_dim);
        ones(&mut w, &p("attn_k_norm.weight"), s.head_dim);
        mat(&mut w, &mut rng, &p("attn_q.weight"), s.dim, qd, 0.15);
        mat(&mut w, &mut rng, &p("attn_k.weight"), s.dim, kvd, 0.15);
        mat(&mut w, &mut rng, &p("attn_v.weight"), s.dim, kvd, 0.15);
        mat(&mut w, &mut rng, &p("attn_output.weight"), qd, s.dim, 0.15);
        mat(&mut w, &mut rng, &p("ffn_gate.weight"), s.dim, s.ff, 0.15);
        mat(&mut w, &mut rng, &p("ffn_up.weight"), s.dim, s.ff, 0.15);
        mat(&mut w, &mut rng, &p("ffn_down.weight"), s.ff, s.dim, 0.15);
    }
    w.to_bytes()
}
