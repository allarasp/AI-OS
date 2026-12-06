//! Decoder-only transformer as used by Qwen3 (and Qwen2 / Llama, which
//! differ only in biases, q/k norms and RoPE layout).
//!
//! Per layer:  h = x + Wo·attn(rope(norm_q(Wq·n(x))), rope(norm_k(Wk·n(x))), Wv·n(x))
//!             x' = h + Wdown·(silu(Wgate·n(h)) ⊙ Wup·n(h))

use crate::gguf::Gguf;
use crate::kernels::{self};
use crate::pool::{par_for, Pool, SyncPtr};
use crate::tensor::{matmul, vector, W};
use crate::tokenizer::Tokenizer;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Debug)]
pub struct Config {
    pub arch: String,
    pub name: String,
    pub n_layer: usize,
    pub dim: usize,
    pub n_head: usize,
    pub n_kv: usize,
    pub head_dim: usize,
    pub ff: usize,
    pub vocab: usize,
    pub eps: f32,
    pub rope_base: f32,
    pub ctx_train: usize,
    /// rotate halves (NEOX, Qwen) instead of adjacent pairs (Llama)
    pub rope_neox: bool,
}

pub struct Layer {
    pub attn_norm: Vec<f32>,
    pub wq: W,
    pub wk: W,
    pub wv: W,
    pub wo: W,
    pub bq: Option<Vec<f32>>,
    pub bk: Option<Vec<f32>>,
    pub bv: Option<Vec<f32>>,
    pub q_norm: Option<Vec<f32>>,
    pub k_norm: Option<Vec<f32>>,
    pub ffn_norm: Vec<f32>,
    pub gate: W,
    pub up: W,
    pub down: W,
}

/// Low-rank adapter hooks: the training code installs these. `apply`
/// adds the adapter contribution for weight `which` of `layer`
/// to `out` (b rows of `w.rows`).
pub trait Adapter: Sync {
    fn apply(&self, pool: &dyn Pool, layer: usize, which: Proj, x: &[f32], b: usize, out: &mut [f32]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proj {
    Q,
    K,
    V,
    O,
    Gate,
    Up,
    Down,
}

pub struct Model {
    pub cfg: Config,
    pub tok: Tokenizer,
    pub embd: W,
    pub out: W,
    pub out_norm: Vec<f32>,
    pub layers: Vec<Layer>,
    pub(crate) inv_freq: Vec<f32>,
    pub file_bytes: usize,
    pub weight_bytes: usize,
    pub params: u64,
    /// dominant weight type, e.g. "Q8_0"
    pub quant: String,
    // keeps the file alive: every W points into it
    _data: Vec<u8>,
}

/// One conversation's state: the KV cache and how much of it is filled.
pub struct Session {
    pub pos: usize,
    pub ctx: usize,
    /// keys and values in f16 (half the memory of f32; llama.cpp's default)
    pub k: Vec<Vec<u16>>,
    pub v: Vec<Vec<u16>>,
    pub tokens: Vec<u32>,
}

impl Session {
    /// The first `pos` positions (keys, values, tokens) as bytes, tagged
    /// with `key` (what produced them: model, prompt text).
    pub fn save_prefix(&self, key: u64) -> Vec<u8> {
        let n = self.pos;
        let kvd = if n == 0 { 0 } else { self.k.first().map(|k| k.len() / self.ctx).unwrap_or(0) };
        let mut o = Vec::with_capacity(32 + n * 4 + self.k.len() * 2 * n * kvd * 2);
        o.extend_from_slice(b"AIOSKV1\0");
        o.extend_from_slice(&key.to_le_bytes());
        o.extend_from_slice(&(n as u64).to_le_bytes());
        o.extend_from_slice(&((self.k.len() as u64) << 32 | kvd as u64).to_le_bytes());
        for &t in &self.tokens[..n] {
            o.extend_from_slice(&t.to_le_bytes());
        }
        for l in self.k.iter().chain(self.v.iter()) {
            for &x in &l[..n * kvd] {
                o.extend_from_slice(&x.to_le_bytes());
            }
        }
        o
    }
    /// Restore a prefix saved by `save_prefix` if `key` and the shape match.
    pub fn load_prefix(&mut self, data: &[u8], key: u64) -> bool {
        let u64at = |i: usize| data.get(i..i + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
        if data.len() < 32 || &data[..8] != b"AIOSKV1\0" || u64at(8) != Some(key) {
            return false;
        }
        let n = u64at(16).unwrap() as usize;
        let shape = u64at(24).unwrap();
        let (layers, kvd) = ((shape >> 32) as usize, (shape & 0xffff_ffff) as usize);
        if layers != self.k.len() || n > self.ctx || self.k.first().map(|k| k.len() / self.ctx) != Some(kvd) || data.len() != 32 + n * 4 + layers * 2 * n * kvd * 2 {
            return false;
        }
        self.tokens.clear();
        for i in 0..n {
            self.tokens.push(u32::from_le_bytes(data[32 + i * 4..36 + i * 4].try_into().unwrap()));
        }
        let mut off = 32 + n * 4;
        for l in self.k.iter_mut().chain(self.v.iter_mut()) {
            for (d, b) in l[..n * kvd].iter_mut().zip(data[off..off + n * kvd * 2].chunks_exact(2)) {
                *d = u16::from_le_bytes([b[0], b[1]]);
            }
            off += n * kvd * 2;
        }
        self.pos = n;
        true
    }
    pub fn bytes(&self) -> usize {
        self.k.iter().chain(self.v.iter()).map(|v| v.len() * 2).sum()
    }
    pub fn reset(&mut self) {
        self.pos = 0;
        self.tokens.clear();
    }
    /// Forget everything after `n` tokens (rewind for a shared prefix).
    pub fn truncate(&mut self, n: usize) {
        if n < self.pos {
            self.pos = n;
            self.tokens.truncate(n);
        }
    }
}

const MAX_BATCH: usize = 64;

/// Optional phase timing (host builds): matmul, attention, other.
#[cfg(feature = "std")]
pub mod prof {
    use std::sync::atomic::{AtomicU64, Ordering};
    pub static T: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    pub fn on() -> bool { std::env::var_os("AIOS_PROF").is_some() }
    pub fn add(i: usize, t: std::time::Instant) { T[i].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed); }
    pub fn report() -> String {
        let v: Vec<f64> = T.iter().map(|a| a.load(Ordering::Relaxed) as f64 / 1e9).collect();
        format!("matmul {:.2}s attention {:.2}s norm/rope {:.2}s logits {:.2}s", v[0], v[1], v[2], v[3])
    }
}
macro_rules! timed {
    ($i:expr, $e:expr) => {{
        #[cfg(feature = "std")]
        let __t = std::time::Instant::now();
        let r = $e;
        #[cfg(feature = "std")]
        prof::add($i, __t);
        r
    }};
}

/// out[t] = rmsnorm(x[t]) * w for every row, rows in parallel.
fn norm_rows(pool: &dyn Pool, out: &mut [f32], x: &[f32], w: &[f32], eps: f32, d: usize) {
    let b = x.len() / d;
    let op = SyncPtr::new(out);
    par_for(pool, b, 8, &|r| {
        for t in r {
            kernels::rmsnorm(unsafe { op.slice(t * d, d) }, &x[t * d..(t + 1) * d], w, eps);
        }
    });
}

impl Model {
    pub fn load(data: Vec<u8>) -> Result<Model, String> {
        let g = Gguf::parse(&data)?;
        let arch = g.arch();
        if !["qwen3", "qwen2", "llama"].contains(&arch.as_str()) {
            return Err(format!("architecture '{}' not supported yet (qwen3, qwen2, llama)", arch));
        }
        let k = |s: &str| format!("{}.{}", arch, s);
        let need = |s: &str| g.u(&k(s)).map(|v| v as usize).ok_or_else(|| format!("missing {}", k(s)));
        let dim = need("embedding_length")?;
        let n_head = need("attention.head_count")?;
        let tok = Tokenizer::from_gguf(&g)?;
        let cfg = Config {
            arch: arch.clone(),
            name: g.s("general.name").unwrap_or(&arch).to_string(),
            n_layer: need("block_count")?,
            dim,
            n_head,
            n_kv: g.u(&k("attention.head_count_kv")).map(|v| v as usize).unwrap_or(n_head),
            head_dim: g.u(&k("attention.key_length")).map(|v| v as usize).unwrap_or(dim / n_head),
            ff: need("feed_forward_length")?,
            vocab: tok.vocab_size(),
            eps: g.f(&k("attention.layer_norm_rms_epsilon")).unwrap_or(1e-6) as f32,
            rope_base: g.f(&k("rope.freq_base")).unwrap_or(10000.0) as f32,
            ctx_train: g.u(&k("context_length")).unwrap_or(4096) as usize,
            rope_neox: arch != "llama",
        };
        let base = data.as_ptr();
        let t = |name: &str| g.tensor(name).ok_or_else(|| format!("missing tensor {}", name));
        let w = |name: &str| -> Result<W, String> { unsafe { W::from_info(base, t(name)?) } };
        let v = |name: &str| -> Result<Vec<f32>, String> { vector(base, t(name)?) };
        let ov = |name: &str| -> Option<Vec<f32>> { g.tensor(name).and_then(|ti| vector(base, ti).ok()) };
        let embd = w("token_embd.weight")?;
        let out = if g.tensor("output.weight").is_some() { w("output.weight")? } else { embd };
        let mut layers = Vec::with_capacity(cfg.n_layer);
        for i in 0..cfg.n_layer {
            let p = |s: &str| format!("blk.{}.{}", i, s);
            layers.push(Layer {
                attn_norm: v(&p("attn_norm.weight"))?,
                wq: w(&p("attn_q.weight"))?,
                wk: w(&p("attn_k.weight"))?,
                wv: w(&p("attn_v.weight"))?,
                wo: w(&p("attn_output.weight"))?,
                bq: ov(&p("attn_q.bias")),
                bk: ov(&p("attn_k.bias")),
                bv: ov(&p("attn_v.bias")),
                q_norm: ov(&p("attn_q_norm.weight")),
                k_norm: ov(&p("attn_k_norm.weight")),
                ffn_norm: v(&p("ffn_norm.weight"))?,
                gate: w(&p("ffn_gate.weight"))?,
                up: w(&p("ffn_up.weight"))?,
                down: w(&p("ffn_down.weight"))?,
            });
        }
        let l0 = &layers[0];
        if l0.wq.rows != cfg.n_head * cfg.head_dim || l0.wk.rows != cfg.n_kv * cfg.head_dim || l0.wq.cols != dim {
            return Err("attention shapes do not match the metadata".into());
        }
        let hd = cfg.head_dim;
        let inv_freq = (0..hd / 2).map(|i| libm::pow(cfg.rope_base as f64, -2.0 * i as f64 / hd as f64) as f32).collect();
        let weight_bytes = layers
            .iter()
            .map(|l| l.wq.bytes() + l.wk.bytes() + l.wv.bytes() + l.wo.bytes() + l.gate.bytes() + l.up.bytes() + l.down.bytes())
            .sum::<usize>()
            + embd.bytes()
            + if out.bytes() == embd.bytes() && g.tensor("output.weight").is_none() { 0 } else { out.bytes() };
        let params = g.tensors.iter().map(|t| t.elems()).sum();
        let mut by_type: Vec<(String, usize)> = Vec::new();
        for t in &g.tensors {
            let n = t.ty.name();
            match by_type.iter_mut().find(|e| e.0 == n) {
                Some(e) => e.1 += t.bytes,
                None => by_type.push((n, t.bytes)),
            }
        }
        by_type.sort_by(|a, b| b.1.cmp(&a.1));
        let quant = by_type.first().map(|e| e.0.clone()).unwrap_or_default();
        Ok(Model { cfg, tok, embd, out, out_norm: v("output_norm.weight")?, layers, inv_freq, file_bytes: data.len(), weight_bytes, params, quant, _data: data })
    }

    /// Bytes of weights read per generated token (roughly what bounds
    /// decode speed on a memory-bandwidth-limited machine).
    pub fn bytes_per_token(&self) -> usize {
        let per: usize = self.layers.iter().map(|l| l.wq.bytes() + l.wk.bytes() + l.wv.bytes() + l.wo.bytes() + l.gate.bytes() + l.up.bytes() + l.down.bytes()).sum();
        per + self.out.bytes()
    }

    pub fn kv_bytes_per_token(&self) -> usize {
        self.cfg.n_layer * 2 * self.cfg.n_kv * self.cfg.head_dim * 2
    }

    pub fn session(&self, ctx: usize) -> Session {
        let ctx = ctx.min(self.cfg.ctx_train).max(16);
        let kvd = self.cfg.n_kv * self.cfg.head_dim;
        Session {
            pos: 0,
            ctx,
            k: (0..self.cfg.n_layer).map(|_| vec![0u16; ctx * kvd]).collect(),
            v: (0..self.cfg.n_layer).map(|_| vec![0u16; ctx * kvd]).collect(),
            tokens: Vec::new(),
        }
    }

    pub(crate) fn rope(&self, v: &mut [f32], cs: &[(f32, f32)]) {
        let h = v.len() / 2;
        if self.cfg.rope_neox {
            for i in 0..h {
                let (c, s) = cs[i];
                let (a, b) = (v[i], v[i + h]);
                v[i] = a * c - b * s;
                v[i + h] = a * s + b * c;
            }
        } else {
            for i in 0..h {
                let (c, s) = cs[i];
                let (a, b) = (v[2 * i], v[2 * i + 1]);
                v[2 * i] = a * c - b * s;
                v[2 * i + 1] = a * s + b * c;
            }
        }
    }

    /// Run `toks` through the model starting at `s.pos`. Returns logits for
    /// the last token, or for every token when `all_logits` (evaluation).
    pub fn forward(&self, pool: &dyn Pool, s: &mut Session, toks: &[u32], all_logits: bool) -> Result<Vec<f32>, String> {
        self.forward_with(pool, s, toks, all_logits, None)
    }

    pub fn forward_with(&self, pool: &dyn Pool, s: &mut Session, toks: &[u32], all_logits: bool, ad: Option<&dyn Adapter>) -> Result<Vec<f32>, String> {
        if s.pos + toks.len() > s.ctx {
            return Err(format!("context full ({} tokens)", s.ctx));
        }
        let mut logits = Vec::new();
        for chunk in toks.chunks(MAX_BATCH) {
            let l = self.forward_batch(pool, s, chunk, all_logits, ad, false);
            if all_logits {
                logits.extend_from_slice(&l);
            } else {
                // only the very last token's logits are wanted
                logits = l;
            }
        }
        Ok(logits)
    }

    fn forward_batch(&self, pool: &dyn Pool, s: &mut Session, toks: &[u32], all_logits: bool, ad: Option<&dyn Adapter>, hidden: bool) -> Vec<f32> {
        let c = &self.cfg;
        let b = toks.len();
        let (d, hd, nh, nkv) = (c.dim, c.head_dim, c.n_head, c.n_kv);
        let qd = nh * hd;
        let kvd = nkv * hd;
        let pos0 = s.pos;
        let mut x = vec![0f32; b * d];
        for (t, &tok) in toks.iter().enumerate() {
            self.embd.dequant_row((tok as usize).min(self.embd.rows - 1), &mut x[t * d..(t + 1) * d]);
        }
        // rotary tables for the batch positions
        let cs: Vec<Vec<(f32, f32)>> = (0..b)
            .map(|t| {
                let p = (pos0 + t) as f32;
                self.inv_freq.iter().map(|f| {
                    let a = p * f;
                    (libm::cosf(a), libm::sinf(a))
                }).collect()
            })
            .collect();
        let mut xb = vec![0f32; b * d];
        let mut q = vec![0f32; b * qd];
        let mut kk = vec![0f32; b * kvd];
        let mut vv = vec![0f32; b * kvd];
        let mut att = vec![0f32; b * qd];
        let mut tmp = vec![0f32; b * d];
        let mut g = vec![0f32; b * c.ff];
        let mut u = vec![0f32; b * c.ff];
        let scale = 1.0 / libm::sqrtf(hd as f32);
        for (li, l) in self.layers.iter().enumerate() {
            timed!(2, norm_rows(pool, &mut xb, &x, &l.attn_norm, c.eps, d));
            timed!(0, {
                matmul(pool, &l.wq, &xb, b, &mut q);
                matmul(pool, &l.wk, &xb, b, &mut kk);
                matmul(pool, &l.wv, &xb, b, &mut vv);
            });
            if let Some(a) = ad {
                a.apply(pool, li, Proj::Q, &xb, b, &mut q);
                a.apply(pool, li, Proj::K, &xb, b, &mut kk);
                a.apply(pool, li, Proj::V, &xb, b, &mut vv);
            }
            timed!(2, {
                let (qp, kp, vp) = (SyncPtr::new(&mut q), SyncPtr::new(&mut kk), SyncPtr::new(&mut vv));
                let (kcp, vcp) = (SyncPtr::new(&mut s.k[li]), SyncPtr::new(&mut s.v[li]));
                let cs = &cs;
                par_for(pool, b, 4, &|r| {
                    for t in r {
                        let (q, kk, vv) = unsafe { (qp.slice(t * qd, qd), kp.slice(t * kvd, kvd), vp.slice(t * kvd, kvd)) };
                        let add = |v: &mut [f32], bias: &Option<Vec<f32>>| {
                            if let Some(bb) = bias {
                                for (x, y) in v.iter_mut().zip(bb) {
                                    *x += y;
                                }
                            }
                        };
                        add(q, &l.bq);
                        add(kk, &l.bk);
                        add(vv, &l.bv);
                        for h in 0..nh {
                            let qh = &mut q[h * hd..(h + 1) * hd];
                            if let Some(n) = &l.q_norm {
                                kernels::rmsnorm_inplace(qh, n, c.eps);
                            }
                            self.rope(qh, &cs[t]);
                        }
                        for h in 0..nkv {
                            let kh = &mut kk[h * hd..(h + 1) * hd];
                            if let Some(n) = &l.k_norm {
                                kernels::rmsnorm_inplace(kh, n, c.eps);
                            }
                            self.rope(kh, &cs[t]);
                        }
                        let p = pos0 + t;
                        unsafe {
                            for (d, &v) in kcp.slice(p * kvd, kvd).iter_mut().zip(kk.iter()) {
                                *d = crate::f16::f32_to_f16(v);
                            }
                            for (d, &v) in vcp.slice(p * kvd, kvd).iter_mut().zip(vv.iter()) {
                                *d = crate::f16::f32_to_f16(v);
                            }
                        }
                    }
                });
            });
            // attention: one work item = one KV head x a block of tokens, so
            // every query of the GQA group and the block shares K/V reads
            timed!(1, {
                let kc = &s.k[li];
                let vc = &s.v[li];
                let ap = SyncPtr::new(&mut att);
                let q = &q;
                let group = nh / nkv;
                let tb = (32 / group).max(1).min(b);
                let nblk = b.div_ceil(tb);
                par_for(pool, nkv * nblk, 1, &|r| {
                    let mut sc = vec![0f32; tb * group * (pos0 + b)];
                    for item in r {
                        let (kvh, blk) = (item / nblk, item % nblk);
                        let t0 = blk * tb;
                        let t1 = (t0 + tb).min(b);
                        let mut qs: Vec<&[f32]> = Vec::with_capacity((t1 - t0) * group);
                        let mut ns = Vec::with_capacity((t1 - t0) * group);
                        let mut outs: Vec<&mut [f32]> = Vec::with_capacity((t1 - t0) * group);
                        for t in t0..t1 {
                            for h in kvh * group..(kvh + 1) * group {
                                qs.push(&q[t * qd + h * hd..t * qd + (h + 1) * hd]);
                                ns.push(pos0 + t + 1);
                                outs.push(unsafe { ap.slice(t * qd + h * hd, hd) });
                            }
                        }
                        kernels::attend_group(&qs, &ns, kc, vc, kvd, kvh * hd, scale, &mut sc, &mut outs);
                    }
                });
            });
            timed!(0, matmul(pool, &l.wo, &att, b, &mut tmp));
            if let Some(a) = ad {
                a.apply(pool, li, Proj::O, &att, b, &mut tmp);
            }
            for i in 0..b * d {
                x[i] += tmp[i];
            }
            timed!(2, norm_rows(pool, &mut xb, &x, &l.ffn_norm, c.eps, d));
            timed!(0, {
                matmul(pool, &l.gate, &xb, b, &mut g);
                matmul(pool, &l.up, &xb, b, &mut u);
            });
            if let Some(a) = ad {
                a.apply(pool, li, Proj::Gate, &xb, b, &mut g);
                a.apply(pool, li, Proj::Up, &xb, b, &mut u);
            }
            timed!(2, {
                let gp = SyncPtr::new(&mut g);
                let u = &u;
                par_for(pool, b * c.ff, 4096, &|r| kernels::silu_mul(unsafe { gp.slice(r.start, r.len()) }, &u[r]));
            });
            timed!(0, matmul(pool, &l.down, &g, b, &mut tmp));
            if let Some(a) = ad {
                a.apply(pool, li, Proj::Down, &g, b, &mut tmp);
            }
            for i in 0..b * d {
                x[i] += tmp[i];
            }
        }
        s.pos += b;
        s.tokens.extend_from_slice(toks);
        let rows: Vec<usize> = if all_logits { (0..b).collect() } else { vec![b - 1] };
        let mut xn = vec![0f32; rows.len() * d];
        for (i, &t) in rows.iter().enumerate() {
            kernels::rmsnorm(&mut xn[i * d..(i + 1) * d], &x[t * d..(t + 1) * d], &self.out_norm, c.eps);
        }
        if hidden {
            return xn;
        }
        let mut logits = vec![0f32; rows.len() * self.out.rows];
        timed!(3, matmul(pool, &self.out, &xn, rows.len(), &mut logits));
        logits
    }

    /// Sentence embedding from the model itself ("PromptEOL", Jiang et al.
    /// 2023): the final hidden state after a prompt that asks for the
    /// meaning in one word. Unit length, for cosine similarity.
    pub fn embed(&self, pool: &dyn Pool, text: &str) -> Vec<f32> {
        let t: String = text.chars().take(600).collect();
        let p = format!("This sentence : \"{}\" means in one word:\"", t.trim());
        let ids = self.tok.encode(&p, false);
        let mut s = self.session(ids.len() + 1);
        let mut h = Vec::new();
        for (i, chunk) in ids.chunks(MAX_BATCH).enumerate() {
            let last = (i + 1) * MAX_BATCH >= ids.len();
            let v = self.forward_batch(pool, &mut s, chunk, false, None, last);
            if last {
                h = v;
            }
        }
        let n = libm::sqrtf(h.iter().map(|v| v * v).sum::<f32>()).max(1e-12);
        h.iter_mut().for_each(|v| *v /= n);
        h
    }
}
