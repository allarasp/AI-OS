//! Training: LoRA adapters on a frozen (quantized) base model, a training
//! forward pass that keeps activations, a hand-written backward pass, and
//! AdamW. Gradients are verified against finite differences (`gradcheck`).
//!
//! Adapter for weight W (out x in):  y = W x + s * B (A x),  s = alpha / r,
//! A: r x in (small random init), B: out x r (zero init, so training starts
//! exactly at the base model).

use crate::gguf::{GType, Gguf, Writer};
use crate::kernels;
use crate::pool::{par_for, Pool, SyncPtr};
use crate::qwen3::{Adapter, Model, Proj};
use crate::synth::Rng;
use crate::tensor::{matmul, matmul_t};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub const PROJS: [Proj; 7] = [Proj::Q, Proj::K, Proj::V, Proj::O, Proj::Gate, Proj::Up, Proj::Down];

fn pidx(p: Proj) -> usize {
    PROJS.iter().position(|&x| x == p).unwrap()
}

fn pname(p: Proj) -> &'static str {
    match p {
        Proj::Q => "attn_q",
        Proj::K => "attn_k",
        Proj::V => "attn_v",
        Proj::O => "attn_output",
        Proj::Gate => "ffn_gate",
        Proj::Up => "ffn_up",
        Proj::Down => "ffn_down",
    }
}

/// Batches below this size apply adapters with direct dot products (each
/// value computed the same way whatever the batch size: speculative
/// decoding needs a token's logits to be the same alone and in a batch of
/// guesses); larger ones (prompts) with matrix multiplies.
pub const SMALL_BATCH: usize = 16;

#[derive(Clone)]
pub struct Lora {
    pub rows: usize,
    pub cols: usize,
    pub r: usize,
    pub a: Vec<f32>,
    pub b: Vec<f32>,
    pub ga: Vec<f32>,
    pub gb: Vec<f32>,
    ma: Vec<f32>,
    va: Vec<f32>,
    mb: Vec<f32>,
    vb: Vec<f32>,
}

impl Lora {
    fn new(rows: usize, cols: usize, r: usize, rng: &mut Rng) -> Lora {
        let sd = 1.0 / libm::sqrtf(cols as f32);
        Lora {
            rows,
            cols,
            r,
            a: (0..r * cols).map(|_| rng.normal() * sd).collect(),
            b: vec![0.0; rows * r],
            ga: vec![0.0; r * cols],
            gb: vec![0.0; rows * r],
            ma: vec![0.0; r * cols],
            va: vec![0.0; r * cols],
            mb: vec![0.0; rows * r],
            vb: vec![0.0; rows * r],
        }
    }
    /// h[t] = A x[t]  (b x r)
    fn down(&self, pool: &dyn Pool, x: &[f32], b: usize) -> Vec<f32> {
        let (r, cols) = (self.r, self.cols);
        if b < SMALL_BATCH {
            // generation and speculative checks: direct dot products, no
            // transposes, one per (token, rank) item in parallel; every
            // value is computed the same way whatever the batch size
            let mut h = vec![0f32; b * r];
            let hp = SyncPtr::new(&mut h);
            par_for(pool, b * r, 1, &|items| {
                for i in items {
                    let (t, k) = (i / r, i % r);
                    unsafe { hp.write(i, kernels::dot_f32(&self.a[k * cols..(k + 1) * cols], &x[t * cols..(t + 1) * cols])) };
                }
            });
            return h;
        }
        let at = transpose(&self.a, r, cols);
        let mut h = vec![0f32; b * r];
        pgemm(pool, b, r, cols, x, cols, &at, r, &mut h, r);
        h
    }
    /// y[t] += s * B h[t]
    fn up(&self, pool: &dyn Pool, h: &[f32], b: usize, s: f32, y: &mut [f32]) {
        let (rows, r) = (self.rows, self.r);
        if b < SMALL_BATCH {
            let yp = SyncPtr::new(y);
            par_for(pool, rows, 256, &|rr| {
                for o in rr {
                    let br = &self.b[o * r..(o + 1) * r];
                    for t in 0..b {
                        unsafe { yp.add_assign(t * rows + o, s * kernels::dot_f32(br, &h[t * r..(t + 1) * r])) };
                    }
                }
            });
            return;
        }
        let bt = transpose(&self.b, rows, r);
        let hs: Vec<f32> = h[..b * r].iter().map(|v| v * s).collect();
        pgemm(pool, b, rows, r, &hs, r, &bt, rows, y, rows);
    }
    pub fn params(&self) -> usize {
        self.a.len() + self.b.len()
    }
}

#[derive(Clone)]
pub struct LoraCfg {
    pub rank: usize,
    pub alpha: f32,
    pub targets: [bool; 7],
}

impl Default for LoraCfg {
    fn default() -> Self {
        LoraCfg { rank: 8, alpha: 16.0, targets: [true; 7] }
    }
}

/// All adapters of one model.
#[derive(Clone)]
pub struct LoraSet {
    pub cfg: LoraCfg,
    pub layers: Vec<[Option<Lora>; 7]>,
    pub step: u64,
}

impl LoraSet {
    pub fn new(m: &Model, cfg: LoraCfg, seed: u64) -> LoraSet {
        let mut rng = Rng(seed | 1);
        let layers = m
            .layers
            .iter()
            .map(|l| {
                let w = [&l.wq, &l.wk, &l.wv, &l.wo, &l.gate, &l.up, &l.down];
                core::array::from_fn(|i| if cfg.targets[i] { Some(Lora::new(w[i].rows, w[i].cols, cfg.rank, &mut rng)) } else { None })
            })
            .collect();
        LoraSet { cfg, layers, step: 0 }
    }
    pub fn scale(&self) -> f32 {
        self.cfg.alpha / self.cfg.rank as f32
    }
    pub fn params(&self) -> usize {
        self.layers.iter().flat_map(|l| l.iter().flatten()).map(|a| a.params()).sum()
    }
    fn get(&self, layer: usize, p: Proj) -> Option<&Lora> {
        self.layers[layer][pidx(p)].as_ref()
    }
    pub fn zero_grad(&mut self) {
        for a in self.layers.iter_mut().flat_map(|l| l.iter_mut().flatten()) {
            a.ga.fill(0.0);
            a.gb.fill(0.0);
        }
    }
    pub fn grad_norm(&self) -> f32 {
        let s: f32 = self.layers.iter().flat_map(|l| l.iter().flatten()).map(|a| kernels::dot_f32(&a.ga, &a.ga) + kernels::dot_f32(&a.gb, &a.gb)).sum();
        libm::sqrtf(s)
    }

    /// AdamW step with global-norm clipping. Returns the gradient norm.
    pub fn adam(&mut self, lr: f32, wd: f32, clip: f32) -> f32 {
        let gn = self.grad_norm();
        let cs = if gn > clip && gn > 0.0 { clip / gn } else { 1.0 };
        self.step += 1;
        let (b1, b2, eps) = (0.9f32, 0.999f32, 1e-8f32);
        let bc1 = 1.0 - libm::powf(b1, self.step as f32);
        let bc2 = 1.0 - libm::powf(b2, self.step as f32);
        for a in self.layers.iter_mut().flat_map(|l| l.iter_mut().flatten()) {
            let upd = |p: &mut [f32], g: &[f32], m: &mut [f32], v: &mut [f32]| {
                for i in 0..p.len() {
                    let gi = g[i] * cs;
                    m[i] = b1 * m[i] + (1.0 - b1) * gi;
                    v[i] = b2 * v[i] + (1.0 - b2) * gi * gi;
                    let mh = m[i] / bc1;
                    let vh = v[i] / bc2;
                    p[i] -= lr * (mh / (libm::sqrtf(vh) + eps) + wd * p[i]);
                }
            };
            upd(&mut a.a, &a.ga, &mut a.ma, &mut a.va);
            upd(&mut a.b, &a.gb, &mut a.mb, &mut a.vb);
        }
        gn
    }

    /// Everything needed to continue training exactly where it stopped:
    /// the adapter in f32 and the AdamW moments in bf16 (half the size; the
    /// moments only steer the step size), the step count and a checksum.
    pub fn save_state(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.extend_from_slice(b"AIOSLST1");
        o.extend_from_slice(&(self.cfg.rank as u32).to_le_bytes());
        o.extend_from_slice(&self.cfg.alpha.to_le_bytes());
        o.extend_from_slice(&self.step.to_le_bytes());
        o.extend_from_slice(&(self.layers.len() as u32).to_le_bytes());
        let mut mask = 0u32;
        for (i, t) in self.cfg.targets.iter().enumerate() {
            mask |= (*t as u32) << i;
        }
        o.extend_from_slice(&mask.to_le_bytes());
        for a in self.layers.iter().flat_map(|l| l.iter().flatten()) {
            o.extend_from_slice(&(a.rows as u32).to_le_bytes());
            o.extend_from_slice(&(a.cols as u32).to_le_bytes());
            for v in [&a.a, &a.b] {
                for x in v.iter() {
                    o.extend_from_slice(&x.to_le_bytes());
                }
            }
            for v in [&a.ma, &a.va, &a.mb, &a.vb] {
                for x in v.iter() {
                    o.extend_from_slice(&((x.to_bits() >> 16) as u16).to_le_bytes());
                }
            }
        }
        let h = checksum(&o);
        o.extend_from_slice(&h.to_le_bytes());
        o
    }

    /// Restore `save_state` output into a set of the same shape.
    pub fn load_state(&mut self, d: &[u8]) -> Result<(), String> {
        if d.len() < 36 || &d[..8] != b"AIOSLST1" {
            return Err("not a training state".into());
        }
        let (body, tail) = d.split_at(d.len() - 8);
        if checksum(body) != u64::from_le_bytes(tail.try_into().unwrap()) {
            return Err("training state is damaged (checksum)".into());
        }
        let u32at = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
        let rank = u32at(8) as usize;
        let alpha = f32::from_le_bytes(d[12..16].try_into().unwrap());
        let step = u64::from_le_bytes(d[16..24].try_into().unwrap());
        let nl = u32at(24) as usize;
        let mask = u32at(28);
        let targets: [bool; 7] = core::array::from_fn(|i| mask & (1 << i) != 0);
        if rank != self.cfg.rank || nl != self.layers.len() || targets != self.cfg.targets {
            return Err(format!("training state has rank {} / {} layers, the adapter rank {} / {} layers", rank, nl, self.cfg.rank, self.layers.len()));
        }
        let mut i = 32;
        for a in self.layers.iter_mut().flat_map(|l| l.iter_mut().flatten()) {
            if body.len() < i + 8 || u32at(i) as usize != a.rows || u32at(i + 4) as usize != a.cols {
                return Err("training state does not match the model".into());
            }
            i += 8;
            let need = (a.a.len() + a.b.len()) * 4 + (a.ma.len() + a.va.len() + a.mb.len() + a.vb.len()) * 2;
            if body.len() < i + need {
                return Err("training state is truncated".into());
            }
            for v in [&mut a.a, &mut a.b] {
                for x in v.iter_mut() {
                    *x = f32::from_le_bytes(body[i..i + 4].try_into().unwrap());
                    i += 4;
                }
            }
            for v in [&mut a.ma, &mut a.va, &mut a.mb, &mut a.vb] {
                for x in v.iter_mut() {
                    *x = f32::from_bits((u16::from_le_bytes([body[i], body[i + 1]]) as u32) << 16);
                    i += 2;
                }
            }
        }
        if i != body.len() {
            return Err("training state has extra data".into());
        }
        self.cfg.alpha = alpha;
        self.step = step;
        Ok(())
    }

    /// The adapter without optimizer moments (smaller; for "best so far").
    pub fn weights_only(&self) -> LoraSet {
        let mut s = self.clone();
        for a in s.layers.iter_mut().flat_map(|l| l.iter_mut().flatten()) {
            for v in [&mut a.ga, &mut a.gb, &mut a.ma, &mut a.va, &mut a.mb, &mut a.vb] {
                *v = Vec::new();
            }
        }
        s
    }

    /// Copy adapter weights from `w` (same shape), keeping our moments.
    pub fn set_weights(&mut self, w: &LoraSet) {
        for (a, b) in self.layers.iter_mut().flat_map(|l| l.iter_mut().flatten()).zip(w.layers.iter().flat_map(|l| l.iter().flatten())) {
            a.a.copy_from_slice(&b.a);
            a.b.copy_from_slice(&b.b);
        }
    }

    /// Fresh optimizer moments and gradient buffers (after `weights_only`,
    /// or to start a new phase from a loaded adapter).
    pub fn reset_optimizer(&mut self) {
        for a in self.layers.iter_mut().flat_map(|l| l.iter_mut().flatten()) {
            let (na, nb) = (a.a.len(), a.b.len());
            a.ga = vec![0.0; na];
            a.ma = vec![0.0; na];
            a.va = vec![0.0; na];
            a.gb = vec![0.0; nb];
            a.mb = vec![0.0; nb];
            a.vb = vec![0.0; nb];
        }
        self.step = 0;
    }

    /// GGUF adapter in llama.cpp's LoRA format (general.type = adapter).
    pub fn to_gguf(&self, arch: &str, name: &str) -> Vec<u8> {
        let mut w = Writer::new();
        w.str("general.architecture", arch);
        w.str("general.type", "adapter");
        w.str("general.name", name);
        w.str("adapter.type", "lora");
        w.f32("adapter.lora.alpha", self.cfg.alpha);
        w.u32("aios.lora.step", self.step as u32);
        let f32s = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
        for (li, l) in self.layers.iter().enumerate() {
            for (pi, a) in l.iter().enumerate() {
                if let Some(a) = a {
                    let base = format!("blk.{}.{}.weight", li, pname(PROJS[pi]));
                    w.tensor(&format!("{}.lora_a", base), &[a.cols as u64, a.r as u64], GType::F32, f32s(&a.a));
                    w.tensor(&format!("{}.lora_b", base), &[a.r as u64, a.rows as u64], GType::F32, f32s(&a.b));
                }
            }
        }
        w.to_bytes()
    }

    pub fn from_gguf(m: &Model, data: &[u8]) -> Result<LoraSet, String> {
        let g = Gguf::parse(data)?;
        if g.s("general.type") != Some("adapter") {
            return Err("not a LoRA adapter".into());
        }
        let alpha = g.f("adapter.lora.alpha").unwrap_or(16.0) as f32;
        let mut rank = 0;
        let mut targets = [false; 7];
        for (pi, p) in PROJS.iter().enumerate() {
            if let Some(t) = g.tensor(&format!("blk.0.{}.weight.lora_a", pname(*p))) {
                targets[pi] = true;
                rank = t.dims[1] as usize;
            }
        }
        if rank == 0 {
            return Err("adapter has no tensors for layer 0".into());
        }
        let mut set = LoraSet::new(m, LoraCfg { rank, alpha, targets }, 1);
        set.step = g.u("aios.lora.step").unwrap_or(0);
        let rd = |name: &str, n: usize| -> Result<Vec<f32>, String> {
            let t = g.tensor(name).ok_or_else(|| format!("missing {}", name))?;
            if t.ty != GType::F32 || t.elems() as usize != n {
                return Err(format!("{}: wrong type or shape", name));
            }
            Ok(data[t.offset..t.offset + n * 4].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect())
        };
        for (li, l) in set.layers.iter_mut().enumerate() {
            for (pi, a) in l.iter_mut().enumerate() {
                if let Some(a) = a {
                    let base = format!("blk.{}.{}.weight", li, pname(PROJS[pi]));
                    a.a = rd(&format!("{}.lora_a", base), a.a.len())?;
                    a.b = rd(&format!("{}.lora_b", base), a.b.len())?;
                }
            }
        }
        Ok(set)
    }
}

impl Adapter for LoraSet {
    fn apply(&self, pool: &dyn Pool, layer: usize, which: Proj, x: &[f32], b: usize, out: &mut [f32]) {
        if let Some(a) = self.get(layer, which) {
            let h = a.down(pool, x, b);
            a.up(pool, &h, b, self.scale(), out);
        }
    }
}

// --------------------------------------------------------------- training

struct LayerCache {
    x_in: Vec<f32>,
    n1: Vec<f32>,
    inv1: Vec<f32>,
    /// q/k after their norm, before RoPE; inverse rms per head
    qn: Vec<f32>,
    qinv: Vec<f32>,
    kn: Vec<f32>,
    kinv: Vec<f32>,
    q: Vec<f32>,
    k: Vec<f32>,
    v: Vec<f32>,
    /// log-sum-exp of each attention row, [head][t]: the probabilities are
    /// recomputed from it in the backward pass instead of being stored
    lse: Vec<f32>,
    att: Vec<f32>,
    x_mid: Vec<f32>,
    n2: Vec<f32>,
    inv2: Vec<f32>,
    g: Vec<f32>,
    u: Vec<f32>,
    act: Vec<f32>,
}

/// RMS norm of `t_n` rows of `d` in parallel; inverse rms per row.
#[allow(clippy::too_many_arguments)]
fn rms_rows(pool: &dyn Pool, x: &[f32], w: &[f32], eps: f32, d: usize, t_n: usize, out: &mut [f32], inv: &mut [f32]) {
    let (op, ip) = (SyncPtr::new(out), SyncPtr::new(inv));
    par_for(pool, t_n, 4, &|tr| {
        for t in tr {
            unsafe { ip.write(t, rms_fwd(&x[t * d..(t + 1) * d], w, eps, op.slice(t * d, d))) };
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn rms_back_rows(pool: &dyn Pool, x: &[f32], inv: &[f32], w: &[f32], dy: &[f32], d: usize, t_n: usize, dx: &mut [f32]) {
    let dp = SyncPtr::new(dx);
    par_for(pool, t_n, 4, &|tr| {
        for t in tr {
            rms_back(&x[t * d..(t + 1) * d], inv[t], w, &dy[t * d..(t + 1) * d], unsafe { dp.slice(t * d, d) });
        }
    });
}

/// x += y, in parallel.
fn add_rows(pool: &dyn Pool, x: &mut [f32], y: &[f32]) {
    let xp = SyncPtr::new(x);
    par_for(pool, y.len(), 16384, &|r| {
        let xs = unsafe { xp.slice(r.start, r.len()) };
        for (a, b) in xs.iter_mut().zip(&y[r]) {
            *a += b;
        }
    });
}

fn rms_fwd(x: &[f32], w: &[f32], eps: f32, out: &mut [f32]) -> f32 {
    let inv = 1.0 / libm::sqrtf(kernels::dot_f32(x, x) / x.len() as f32 + eps);
    for i in 0..x.len() {
        out[i] = x[i] * inv * w[i];
    }
    inv
}

/// dx += d(rmsnorm(x) * w)/dx applied to dy.
fn rms_back(x: &[f32], inv: f32, w: &[f32], dy: &[f32], dx: &mut [f32]) {
    let n = x.len() as f32;
    let mut s = 0.0;
    for i in 0..x.len() {
        s += dy[i] * w[i] * x[i];
    }
    let c = inv * inv * inv * s / n;
    for i in 0..x.len() {
        dx[i] += inv * w[i] * dy[i] - c * x[i];
    }
}

fn rope_tables(m: &Model, p0: usize, n: usize) -> Vec<Vec<(f32, f32)>> {
    (p0..p0 + n)
        .map(|t| m.inv_freq.iter().map(|f| {
            let a = t as f32 * f;
            (libm::cosf(a), libm::sinf(a))
        }).collect())
        .collect()
}

fn neg_sin(cs: &[(f32, f32)]) -> Vec<(f32, f32)> {
    cs.iter().map(|&(c, s)| (c, -s)).collect()
}

pub struct StepStats {
    pub loss: f32,
    pub tokens: usize,
}

/// Loss (mean cross-entropy over target positions) and, unless
/// `grads == false`, accumulate LoRA gradients. `mask[i]` says whether
/// token i is a training target (predicted from tokens < i).
pub fn step(pool: &dyn Pool, m: &Model, lora: &mut LoraSet, toks: &[u32], mask: &[bool], grads: bool) -> StepStats {
    step_with(pool, m, lora, None, toks, mask, grads)
}

/// A fixed context before the training tokens (a system prompt), computed
/// by the base model alone: its keys (after norm and RoPE) and values per
/// layer, `n` positions. It gets no gradients; the adapter learns how the
/// conversation after it should go, exactly as it is used at inference.
pub struct Prefix {
    pub n: usize,
    pub k: Vec<Vec<f32>>,
    pub v: Vec<Vec<f32>>,
}

impl Prefix {
    pub fn from_session(s: &crate::qwen3::Session) -> Prefix {
        let n = s.pos;
        let kvd = if n == 0 { 0 } else { s.k[0].len() / s.ctx };
        let conv = |l: &Vec<u16>| l[..n * kvd].iter().map(|&h| crate::f16::f16_to_f32(h)).collect::<Vec<f32>>();
        Prefix { n, k: s.k.iter().map(conv).collect(), v: s.v.iter().map(conv).collect() }
    }
}

/// Per-phase time of training steps (host profiling: set `PROF_CLOCK`).
/// 0 fwd matmul, 1 fwd attention, 2 head + loss, 3 bwd matmul_t,
/// 4 bwd attention, 5 adapters (fwd + bwd), 6 everything else.
pub static PROF: [core::sync::atomic::AtomicU64; 7] = [const { core::sync::atomic::AtomicU64::new(0) }; 7];
pub static PROF_CLOCK: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

struct Prof {
    clock: Option<fn() -> u64>,
    last: u64,
}

impl Prof {
    fn new() -> Prof {
        let c = PROF_CLOCK.load(core::sync::atomic::Ordering::Relaxed);
        let clock: Option<fn() -> u64> = if c == 0 { None } else { Some(unsafe { core::mem::transmute::<usize, fn() -> u64>(c) }) };
        Prof { clock, last: clock.map(|f| f()).unwrap_or(0) }
    }
    #[inline]
    fn lap(&mut self, phase: usize) {
        if let Some(f) = self.clock {
            let n = f();
            PROF[phase].fetch_add(n - self.last, core::sync::atomic::Ordering::Relaxed);
            self.last = n;
        }
    }
}

pub fn step_with(pool: &dyn Pool, m: &Model, lora: &mut LoraSet, prefix: Option<&Prefix>, toks: &[u32], mask: &[bool], grads: bool) -> StepStats {
    let mut pf = Prof::new();
    let c = &m.cfg;
    let t_n = toks.len();
    let (d, hd, nh, nkv) = (c.dim, c.head_dim, c.n_head, c.n_kv);
    let (qd, kvd, ff) = (nh * hd, nkv * hd, c.ff);
    assert!(hd <= 512, "head size {} above 512", hd);
    let group = nh / nkv;
    let scale = 1.0 / libm::sqrtf(hd as f32);
    let pn = prefix.map(|p| p.n).unwrap_or(0);
    let cs = rope_tables(m, pn, t_n);
    let mut x = vec![0f32; t_n * d];
    for (t, &tok) in toks.iter().enumerate() {
        m.embd.dequant_row((tok as usize).min(m.embd.rows - 1), &mut x[t * d..(t + 1) * d]);
    }
    let sc = lora.scale();
    let ad: &LoraSet = lora;
    let apply = |li: usize, p: Proj, inp: &[f32], out: &mut [f32]| ad.apply(pool, li, p, inp, t_n, out);
    let mut caches: Vec<LayerCache> = Vec::with_capacity(c.n_layer);
    for (li, l) in m.layers.iter().enumerate() {
        let mut lc = LayerCache {
            x_in: x.clone(),
            n1: vec![0.0; t_n * d],
            inv1: vec![0.0; t_n],
            qn: vec![0.0; t_n * qd],
            qinv: vec![1.0; t_n * nh],
            kn: vec![0.0; t_n * kvd],
            kinv: vec![1.0; t_n * nkv],
            q: vec![0.0; t_n * qd],
            k: vec![0.0; t_n * kvd],
            v: vec![0.0; t_n * kvd],
            lse: vec![0.0; nh * t_n],
            att: vec![0.0; t_n * qd],
            x_mid: vec![],
            n2: vec![0.0; t_n * d],
            inv2: vec![0.0; t_n],
            g: vec![0.0; t_n * ff],
            u: vec![0.0; t_n * ff],
            act: vec![0.0; t_n * ff],
        };
        rms_rows(pool, &x, &l.attn_norm, c.eps, d, t_n, &mut lc.n1, &mut lc.inv1);
        pf.lap(6);
        matmul(pool, &l.wq, &lc.n1, t_n, &mut lc.q);
        matmul(pool, &l.wk, &lc.n1, t_n, &mut lc.k);
        matmul(pool, &l.wv, &lc.n1, t_n, &mut lc.v);
        pf.lap(0);
        apply(li, Proj::Q, &lc.n1, &mut lc.q);
        apply(li, Proj::K, &lc.n1, &mut lc.k);
        apply(li, Proj::V, &lc.n1, &mut lc.v);
        pf.lap(5);
        {
            let (qp, kp, vp) = (SyncPtr::new(&mut lc.q), SyncPtr::new(&mut lc.k), SyncPtr::new(&mut lc.v));
            let (qnp, knp, qip, kip) = (SyncPtr::new(&mut lc.qn), SyncPtr::new(&mut lc.kn), SyncPtr::new(&mut lc.qinv), SyncPtr::new(&mut lc.kinv));
            let cs = &cs;
            par_for(pool, t_n, 4, &|tr| {
                let mut src = [0f32; 512];
                for t in tr {
                    let (q, k, v) = unsafe { (qp.slice(t * qd, qd), kp.slice(t * kvd, kvd), vp.slice(t * kvd, kvd)) };
                    for (bias, vv) in [(&l.bq, &mut *q), (&l.bk, &mut *k), (&l.bv, &mut *v)] {
                        if let Some(bb) = bias {
                            for (a, b) in vv.iter_mut().zip(bb) {
                                *a += b;
                            }
                        }
                    }
                    for (heads, vv, nw, np, ip, w) in [(nh, &mut *q, &l.q_norm, qnp, qip, qd), (nkv, &mut *k, &l.k_norm, knp, kip, kvd)] {
                        for h in 0..heads {
                            let s = &mut vv[h * hd..(h + 1) * hd];
                            if let Some(nw) = nw {
                                src[..hd].copy_from_slice(s);
                                unsafe { ip.write(t * heads + h, rms_fwd(&src[..hd], nw, c.eps, s)) };
                            }
                            unsafe { np.slice(t * w + h * hd, hd).copy_from_slice(s) };
                            m.rope(s, &cs[t]);
                        }
                    }
                }
            });
        }
        // attention (prefix + causal) as GEMMs, one head per work item
        pf.lap(6);
        {
            let kv = kv_layout(pool, prefix.map(|p| (&p.k[li][..], &p.v[li][..])), &lc.k, &lc.v, pn, t_n, nkv, hd, false);
            let n_all = pn + t_n;
            let (q, kt, vc) = (&lc.q, &kv.kt, &kv.vc);
            let lp = SyncPtr::new(&mut lc.lse);
            let ap = SyncPtr::new(&mut lc.att);
            par_for(pool, nh, 1, &|hs| {
                let mut sc = vec![0f32; t_n * n_all];
                for h in hs {
                    let kvh = h / group;
                    sc.fill(0.0);
                    unsafe { kernels::gemm_nn(t_n, n_all, hd, q.as_ptr().add(h * hd), qd, kt[kvh].as_ptr(), n_all, sc.as_mut_ptr(), n_all) };
                    for t in 0..t_n {
                        let n = pn + t + 1;
                        let row = &mut sc[t * n_all..(t + 1) * n_all];
                        let mx = kernels::scale_max(&mut row[..n], scale);
                        let sum = kernels::exp_shift_sum(&mut row[..n], mx);
                        let inv = 1.0 / sum;
                        for x in row[..n].iter_mut() {
                            *x *= inv;
                        }
                        row[n..].fill(0.0);
                        unsafe { lp.write(h * t_n + t, mx + libm::logf(sum)) };
                    }
                    unsafe { kernels::gemm_nn(t_n, hd, n_all, sc.as_ptr(), n_all, vc[kvh].as_ptr(), hd, ap.ptr().add(h * hd), qd) };
                }
            });
        }
        pf.lap(1);
        let mut tmp = vec![0f32; t_n * d];
        matmul(pool, &l.wo, &lc.att, t_n, &mut tmp);
        pf.lap(0);
        apply(li, Proj::O, &lc.att, &mut tmp);
        pf.lap(5);
        add_rows(pool, &mut x, &tmp);
        lc.x_mid = x.clone();
        rms_rows(pool, &x, &l.ffn_norm, c.eps, d, t_n, &mut lc.n2, &mut lc.inv2);
        pf.lap(6);
        matmul(pool, &l.gate, &lc.n2, t_n, &mut lc.g);
        matmul(pool, &l.up, &lc.n2, t_n, &mut lc.u);
        pf.lap(0);
        apply(li, Proj::Gate, &lc.n2, &mut lc.g);
        apply(li, Proj::Up, &lc.n2, &mut lc.u);
        pf.lap(5);
        {
            let ap = SyncPtr::new(&mut lc.act);
            let (g, u) = (&lc.g, &lc.u);
            par_for(pool, t_n * ff, 8192, &|r| kernels::silu_mul_to(&g[r.clone()], &u[r.clone()], unsafe { ap.slice(r.start, r.len()) }));
        }
        pf.lap(6);
        matmul(pool, &l.down, &lc.act, t_n, &mut tmp);
        pf.lap(0);
        apply(li, Proj::Down, &lc.act, &mut tmp);
        pf.lap(5);
        add_rows(pool, &mut x, &tmp);
        caches.push(lc);
    }
    pf.lap(6);
    // loss on target rows only
    let rows: Vec<usize> = (0..t_n.saturating_sub(1)).filter(|&i| mask[i + 1]).collect();
    let nr = rows.len();
    if nr == 0 {
        return StepStats { loss: 0.0, tokens: 0 };
    }
    let mut nf = vec![0f32; nr * d];
    let mut invf = vec![0f32; nr];
    for (ri, &t) in rows.iter().enumerate() {
        invf[ri] = rms_fwd(&x[t * d..(t + 1) * d], &m.out_norm, c.eps, &mut nf[ri * d..(ri + 1) * d]);
    }
    let v = m.out.rows;
    let mut logits = vec![0f32; nr * v];
    matmul(pool, &m.out, &nf, nr, &mut logits);
    let mut row_loss = vec![0f32; nr];
    {
        let (lp, rl) = (SyncPtr::new(&mut logits), SyncPtr::new(&mut row_loss));
        let rows = &rows;
        par_for(pool, nr, 1, &|rr| {
            for ri in rr {
                let lg = unsafe { lp.slice(ri * v, v) };
                let target = toks[rows[ri] + 1] as usize;
                let mx = kernels::scale_max(lg, 1.0);
                let s = kernels::exp_shift_sum(lg, mx);
                unsafe { rl.write(ri, -libm::logf(lg[target] / s)) };
                // dlogits = (softmax - onehot) / nr
                let k = 1.0 / (s * nr as f32);
                for z in lg.iter_mut() {
                    *z *= k;
                }
                lg[target] -= 1.0 / nr as f32;
            }
        });
    }
    let loss: f64 = row_loss.iter().map(|&l| l as f64).sum();
    let loss = (loss / nr as f64) as f32;
    if !grads {
        return StepStats { loss, tokens: nr };
    }
    // ------------------------------------------------------------ backward
    let mut dnf = vec![0f32; nr * d];
    matmul_t(pool, &m.out, &logits, nr, &mut dnf, false);
    pf.lap(2);
    drop(logits);
    let mut dx = vec![0f32; t_n * d];
    for (ri, &t) in rows.iter().enumerate() {
        rms_back(&x[t * d..(t + 1) * d], invf[ri], &m.out_norm, &dnf[ri * d..(ri + 1) * d], &mut dx[t * d..(t + 1) * d]);
    }
    for li in (0..c.n_layer).rev() {
        let l = &m.layers[li];
        let lc = &caches[li];
        // --- MLP: x_out = x_mid + Down(act)
        pf.lap(6);
        let mut dact = vec![0f32; t_n * ff];
        matmul_t(pool, &l.down, &dx, t_n, &mut dact, false);
        pf.lap(3);
        lora_back(pool, lora, li, Proj::Down, sc, &lc.act, &dx, t_n, &mut dact);
        pf.lap(5);
        let mut dg = vec![0f32; t_n * ff];
        let mut du = vec![0f32; t_n * ff];
        {
            let (gp, up) = (SyncPtr::new(&mut dg), SyncPtr::new(&mut du));
            let dact = &dact;
            par_for(pool, t_n * ff, 8192, &|r| unsafe { kernels::silu_back(&lc.g[r.clone()], &lc.u[r.clone()], &dact[r.clone()], gp.slice(r.start, r.len()), up.slice(r.start, r.len())) });
        }
        drop(dact);
        let mut dn2 = vec![0f32; t_n * d];
        pf.lap(6);
        matmul_t(pool, &l.gate, &dg, t_n, &mut dn2, false);
        matmul_t(pool, &l.up, &du, t_n, &mut dn2, true);
        pf.lap(3);
        lora_back(pool, lora, li, Proj::Gate, sc, &lc.n2, &dg, t_n, &mut dn2);
        lora_back(pool, lora, li, Proj::Up, sc, &lc.n2, &du, t_n, &mut dn2);
        pf.lap(5);
        drop(dg);
        drop(du);
        // dx_mid = dx + rmsnorm'(dn2)
        let mut dxm = dx.clone();
        rms_back_rows(pool, &lc.x_mid, &lc.inv2, &l.ffn_norm, &dn2, d, t_n, &mut dxm);
        // --- attention: x_mid = x_in + O(att)
        pf.lap(6);
        let mut datt = vec![0f32; t_n * qd];
        matmul_t(pool, &l.wo, &dxm, t_n, &mut datt, false);
        pf.lap(3);
        lora_back(pool, lora, li, Proj::O, sc, &lc.att, &dxm, t_n, &mut datt);
        pf.lap(5);
        let mut dq = vec![0f32; t_n * qd];
        let mut dk = vec![0f32; t_n * kvd];
        let mut dv = vec![0f32; t_n * kvd];
        {
            // per head: P again from the saved log-sum-exp, then
            // dP = dA·Vᵀ, dS = P∘(dP − rowsum(P∘dP))·scale,
            // dQ = dS·K, dK = dSᵀ·Q and dV = Pᵀ·dA for the conversation's
            // own positions (the prefix gets no gradient)
            let kv = kv_layout(pool, prefix.map(|p| (&p.k[li][..], &p.v[li][..])), &lc.k, &lc.v, pn, t_n, nkv, hd, true);
            let n_all = pn + t_n;
            let mut dkh = vec![0f32; nh * t_n * hd];
            let mut dvh = vec![0f32; nh * t_n * hd];
            let (dqp, dkp, dvp) = (SyncPtr::new(&mut dq), SyncPtr::new(&mut dkh), SyncPtr::new(&mut dvh));
            let (q, lse, datt) = (&lc.q, &lc.lse, &datt);
            par_for(pool, nh, 1, &|hs| {
                let mut pm = vec![0f32; t_n * n_all];
                let mut dp = vec![0f32; t_n * n_all];
                let mut tr = vec![0f32; t_n * t_n];
                for h in hs {
                    let kvh = h / group;
                    pm.fill(0.0);
                    dp.fill(0.0);
                    unsafe {
                        kernels::gemm_nn(t_n, n_all, hd, q.as_ptr().add(h * hd), qd, kv.kt[kvh].as_ptr(), n_all, pm.as_mut_ptr(), n_all);
                        kernels::gemm_nn(t_n, n_all, hd, datt.as_ptr().add(h * hd), qd, kv.vt[kvh].as_ptr(), n_all, dp.as_mut_ptr(), n_all);
                    }
                    for t in 0..t_n {
                        let n = pn + t + 1;
                        let l = lse[h * t_n + t];
                        let (pr, dr) = (&mut pm[t * n_all..(t + 1) * n_all], &mut dp[t * n_all..(t + 1) * n_all]);
                        let dot = kernels::exp_affine_dot(&mut pr[..n], &dr[..n], scale, l);
                        pr[n..].fill(0.0);
                        // dp becomes dS
                        for j in 0..n {
                            dr[j] = pr[j] * (dr[j] - dot) * scale;
                        }
                        dr[n..].fill(0.0);
                    }
                    unsafe {
                        // dQ_h = dS · K (into dq's columns of head h)
                        kernels::gemm_nn(t_n, hd, n_all, dp.as_ptr(), n_all, kv.kc[kvh].as_ptr(), hd, dqp.ptr().add(h * hd), qd);
                        // dK_h = dS[:, pn..]ᵀ · Q_h
                        for t in 0..t_n {
                            for j in 0..t_n {
                                tr[j * t_n + t] = dp[t * n_all + pn + j];
                            }
                        }
                        kernels::gemm_nn(t_n, hd, t_n, tr.as_ptr(), t_n, q.as_ptr().add(h * hd), qd, dkp.ptr().add(h * t_n * hd), hd);
                        // dV_h = P[:, pn..]ᵀ · dA_h
                        for t in 0..t_n {
                            for j in 0..t_n {
                                tr[j * t_n + t] = pm[t * n_all + pn + j];
                            }
                        }
                        kernels::gemm_nn(t_n, hd, t_n, tr.as_ptr(), t_n, datt.as_ptr().add(h * hd), qd, dvp.ptr().add(h * t_n * hd), hd);
                    }
                }
            });
            for h in 0..nh {
                let kvh = h / group;
                for t in 0..t_n {
                    for i in 0..hd {
                        dk[t * kvd + kvh * hd + i] += dkh[(h * t_n + t) * hd + i];
                        dv[t * kvd + kvh * hd + i] += dvh[(h * t_n + t) * hd + i];
                    }
                }
            }
        }
        pf.lap(4);
        drop(datt);
        // RoPE and q/k norm backward -> gradients wrt the projections
        {
            let (dqp, dkp) = (SyncPtr::new(&mut dq), SyncPtr::new(&mut dk));
            let cs = &cs;
            par_for(pool, t_n, 4, &|tr| {
                let (mut pre, mut out) = ([0f32; 512], [0f32; 512]);
                for t in tr {
                    let ncs = neg_sin(&cs[t]);
                    for (heads, gp, nw, xn, inv, w) in [(nh, dqp, &l.q_norm, &lc.qn, &lc.qinv, qd), (nkv, dkp, &l.k_norm, &lc.kn, &lc.kinv, kvd)] {
                        for h in 0..heads {
                            let g = unsafe { gp.slice(t * w + h * hd, hd) };
                            m.rope(g, &ncs);
                            if let Some(nw) = nw {
                                let iv = inv[t * heads + h];
                                // pre-norm value = normed / (inv * w)
                                for i in 0..hd {
                                    pre[i] = xn[t * w + h * hd + i] / (iv * nw[i]);
                                }
                                out[..hd].fill(0.0); // rms_back adds into its output
                                rms_back(&pre[..hd], iv, nw, g, &mut out[..hd]);
                                g.copy_from_slice(&out[..hd]);
                            }
                        }
                    }
                }
            });
        }
        let mut dn1 = vec![0f32; t_n * d];
        pf.lap(6);
        matmul_t(pool, &l.wq, &dq, t_n, &mut dn1, false);
        matmul_t(pool, &l.wk, &dk, t_n, &mut dn1, true);
        matmul_t(pool, &l.wv, &dv, t_n, &mut dn1, true);
        pf.lap(3);
        lora_back(pool, lora, li, Proj::Q, sc, &lc.n1, &dq, t_n, &mut dn1);
        lora_back(pool, lora, li, Proj::K, sc, &lc.n1, &dk, t_n, &mut dn1);
        lora_back(pool, lora, li, Proj::V, sc, &lc.n1, &dv, t_n, &mut dn1);
        pf.lap(5);
        dx = dxm;
        rms_back_rows(pool, &lc.x_in, &lc.inv1, &l.attn_norm, &dn1, d, t_n, &mut dx);
    }
    pf.lap(6);
    StepStats { loss, tokens: nr }
}

/// Keys and values of one layer (prefix, then the conversation) laid out
/// per KV head for the attention GEMMs: Kᵀ (hd × n) and V (n × hd); for
/// the backward pass also K (n × hd) and Vᵀ (hd × n).
struct KvLayout {
    kt: Vec<Vec<f32>>,
    vc: Vec<Vec<f32>>,
    kc: Vec<Vec<f32>>,
    vt: Vec<Vec<f32>>,
}

#[allow(clippy::too_many_arguments)]
fn kv_layout(pool: &dyn Pool, pre: Option<(&[f32], &[f32])>, k: &[f32], v: &[f32], pn: usize, t_n: usize, nkv: usize, hd: usize, backward: bool) -> KvLayout {
    let kvd = nkv * hd;
    let n = pn + t_n;
    let (pk, pv) = pre.unwrap_or((&[], &[]));
    fn row<'a>(src_p: &'a [f32], src: &'a [f32], j: usize, h: usize, pn: usize, kvd: usize, hd: usize) -> &'a [f32] {
        if j < pn {
            &src_p[j * kvd + h * hd..j * kvd + (h + 1) * hd]
        } else {
            &src[(j - pn) * kvd + h * hd..(j - pn) * kvd + (h + 1) * hd]
        }
    }
    let mut out = KvLayout { kt: vec![Vec::new(); nkv], vc: vec![Vec::new(); nkv], kc: vec![Vec::new(); nkv], vt: vec![Vec::new(); nkv] };
    {
        let (ktp, vcp, kcp, vtp) = (SyncPtr::new(&mut out.kt), SyncPtr::new(&mut out.vc), SyncPtr::new(&mut out.kc), SyncPtr::new(&mut out.vt));
        par_for(pool, nkv, 1, &|hs| {
            for h in hs {
                let mut kt = vec![0f32; hd * n];
                let mut a = vec![0f32; n * hd];
                for j in 0..n {
                    let kr = row(pk, k, j, h, pn, kvd, hd);
                    for i in 0..hd {
                        kt[i * n + j] = kr[i];
                    }
                }
                if backward {
                    let mut vt = vec![0f32; hd * n];
                    for j in 0..n {
                        a[j * hd..(j + 1) * hd].copy_from_slice(row(pk, k, j, h, pn, kvd, hd));
                        let vr = row(pv, v, j, h, pn, kvd, hd);
                        for i in 0..hd {
                            vt[i * n + j] = vr[i];
                        }
                    }
                    unsafe {
                        kcp.write(h, a);
                        vtp.write(h, vt);
                    }
                } else {
                    for j in 0..n {
                        a[j * hd..(j + 1) * hd].copy_from_slice(row(pv, v, j, h, pn, kvd, hd));
                    }
                    unsafe { vcp.write(h, a) };
                }
                unsafe { ktp.write(h, kt) };
            }
        });
    }
    out
}

/// Adapter backward for y += s * B (A x): accumulate dA, dB; dx += s Aᵀ Bᵀ dy.
#[allow(clippy::too_many_arguments)]
fn lora_back(pool: &dyn Pool, set: &mut LoraSet, li: usize, p: Proj, s: f32, x: &[f32], dy: &[f32], b: usize, dx: &mut [f32]) {
    let Some(a) = set.layers[li][pidx(p)].as_mut() else { return };
    let (rows, cols, r) = (a.rows, a.cols, a.r);
    let h = a.down(pool, x, b);
    // dh = s * dy B   (b x r)
    let mut dh = vec![0f32; b * r];
    pgemm(pool, b, r, rows, dy, rows, &a.b, r, &mut dh, r);
    for v in dh.iter_mut() {
        *v *= s;
    }
    // dB (rows x r) += s * dyᵀ h
    let dyt = transpose(&dy[..b * rows], b, rows);
    let hs: Vec<f32> = h.iter().map(|v| v * s).collect();
    pgemm(pool, rows, r, b, &dyt, b, &hs, r, &mut a.gb, r);
    // dA (r x cols) += dhᵀ x;  dx (b x cols) += dh A
    let dht = transpose(&dh, b, r);
    pgemm(pool, r, cols, b, &dht, b, &x[..b * cols], cols, &mut a.ga, cols);
    pgemm(pool, b, cols, r, &dh, r, &a.a, cols, dx, cols);
}

/// Row-major m x n -> n x m.
fn transpose(x: &[f32], m: usize, n: usize) -> Vec<f32> {
    let mut t = vec![0f32; m * n];
    for i in 0..m {
        for j in 0..n {
            t[j * m + i] = x[i * n + j];
        }
    }
    t
}

/// Parallel C (m x n) += A (m x k) · B (k x n): split over columns when
/// there are many, otherwise over rows.
#[allow(clippy::too_many_arguments)]
fn pgemm(pool: &dyn Pool, m: usize, n: usize, k: usize, a: &[f32], lda: usize, b: &[f32], ldb: usize, c: &mut [f32], ldc: usize) {
    let cp = SyncPtr::new(c);
    if n >= 256 {
        let nb = n.div_ceil(64);
        par_for(pool, nb, 1, &|bs| {
            for blk in bs {
                let j0 = blk * 64;
                let w = 64.min(n - j0);
                unsafe { kernels::gemm_nn(m, w, k, a.as_ptr(), lda, b.as_ptr().add(j0), ldb, cp.ptr().add(j0), ldc) };
            }
        });
    } else {
        let chunk = m.div_ceil(pool.threads() * 4).max(6);
        par_for(pool, m, chunk, &|rr| unsafe { kernels::gemm_nn(rr.len(), n, k, a.as_ptr().add(rr.start * lda), lda, b.as_ptr(), ldb, cp.ptr().add(rr.start * ldc), ldc) });
    }
}

/// Compare analytic LoRA gradients with central finite differences on a
/// few random parameters. Returns the worst relative error.
pub fn gradcheck(pool: &dyn Pool, m: &Model, toks: &[u32], mask: &[bool], probes: usize) -> f32 {
    gradcheck_with(pool, m, None, toks, mask, probes)
}

pub fn gradcheck_with(pool: &dyn Pool, m: &Model, prefix: Option<&Prefix>, toks: &[u32], mask: &[bool], probes: usize) -> f32 {
    let mut set = LoraSet::new(m, LoraCfg { rank: 4, alpha: 8.0, targets: [true; 7] }, 3);
    // make B non-zero so every path carries gradient
    let mut rng = Rng(99);
    for a in set.layers.iter_mut().flat_map(|l| l.iter_mut().flatten()) {
        for v in a.b.iter_mut() {
            *v = rng.normal() * 0.05;
        }
    }
    set.zero_grad();
    step_with(pool, m, &mut set, prefix, toks, mask, true);
    let mut worst = 0f32;
    let nl = set.layers.len();
    for i in 0..probes {
        let li = (rng.next_u64() as usize) % nl;
        let pi = (rng.next_u64() as usize) % 7;
        let use_b = i % 2 == 0;
        let n = {
            let a = set.layers[li][pi].as_ref().unwrap();
            if use_b { a.b.len() } else { a.a.len() }
        };
        let idx = (rng.next_u64() as usize) % n;
        fn pick(s: &mut LoraSet, li: usize, pi: usize, use_b: bool, idx: usize) -> &mut f32 {
            let a = s.layers[li][pi].as_mut().unwrap();
            if use_b { &mut a.b[idx] } else { &mut a.a[idx] }
        }
        let get = |s: &mut LoraSet| -> *mut f32 { pick(s, li, pi, use_b, idx) as *mut f32 };
        let analytic = {
            let a = set.layers[li][pi].as_ref().unwrap();
            if use_b { a.gb[idx] } else { a.ga[idx] }
        };
        let eps = 1e-2;
        let orig = unsafe { *get(&mut set) };
        unsafe { *get(&mut set) = orig + eps };
        let lp = step_with(pool, m, &mut set, prefix, toks, mask, false).loss;
        unsafe { *get(&mut set) = orig - eps };
        let lm = step_with(pool, m, &mut set, prefix, toks, mask, false).loss;
        unsafe { *get(&mut set) = orig };
        let numeric = (lp - lm) / (2.0 * eps);
        let rel = libm::fabsf(numeric - analytic) / (libm::fabsf(numeric) + libm::fabsf(analytic) + 1e-4);
        worst = worst.max(rel);
        #[cfg(feature = "std")]
        std::eprintln!("  layer {} {:>11} {} [{}]: analytic {:+.6e} numeric {:+.6e} rel {:.2e}", li, pname(PROJS[pi]), if use_b { "B" } else { "A" }, idx, analytic, numeric, rel);
    }
    worst
}

// ---------------------------------------------------------------- datasets

#[derive(Clone, Debug)]
pub struct Sample {
    pub prompt: String,
    pub response: String,
}

/// Parse "Q: ...\nA: ..." blocks separated by blank lines.
pub fn parse_qa(text: &str) -> Vec<Sample> {
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut q = String::new();
        let mut a = String::new();
        let mut in_a = false;
        for line in block.lines() {
            if let Some(r) = line.strip_prefix("Q: ") {
                q = r.into();
                in_a = false;
            } else if let Some(r) = line.strip_prefix("A: ") {
                a = r.into();
                in_a = true;
            } else if in_a {
                a.push('\n');
                a.push_str(line);
            }
        }
        if !q.is_empty() && !a.is_empty() {
            out.push(Sample { prompt: q, response: a });
        }
    }
    out
}

/// FNV-1a over 8-byte words (a checksum for saved states, not security).
pub fn checksum(d: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut it = d.chunks_exact(8);
    for c in &mut it {
        h = (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x100000001b3);
    }
    for &b in it.remainder() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// Tokens and loss mask of a whole conversation after a system prompt that
/// is already in the context (the prefix): every assistant turn is a
/// target (its text and end marker), user and tool turns are context. The
/// turns are rendered exactly as the chat renders them (ChatML; an empty
/// thinking block before each answer on hybrid-thinking Qwen3).
/// `msgs` holds (role, content) with roles user / assistant / tool.
pub fn encode_chat(m: &Model, msgs: &[(String, String)]) -> (Vec<u32>, Vec<bool>) {
    let mut toks = Vec::new();
    let mut mask = Vec::new();
    let mut push = |text: &str, target: bool, toks: &mut Vec<u32>, mask: &mut Vec<bool>| {
        let ids = m.tok.encode(text, true);
        mask.extend(core::iter::repeat(target).take(ids.len()));
        toks.extend(ids);
    };
    if m.tok.token_id("<|im_start|>").is_none() {
        // other templates: the last exchange only, through the chat renderer
        let q = msgs.iter().rev().find(|x| x.0 == "user").map(|x| x.1.clone()).unwrap_or_default();
        let a = msgs.iter().rev().find(|x| x.0 == "assistant").map(|x| x.1.clone()).unwrap_or_default();
        return encode_sample(m, "", &Sample { prompt: q, response: a });
    }
    let think = if m.tok.hybrid_think { "<think>\n\n</think>\n\n" } else { "" };
    let mut i = 0;
    while i < msgs.len() {
        let (role, content) = (&msgs[i].0, &msgs[i].1);
        match role.as_str() {
            "assistant" => {
                push(&format!("<|im_start|>assistant\n{}", think), false, &mut toks, &mut mask);
                push(&format!("{}<|im_end|>", content), true, &mut toks, &mut mask);
                push("\n", false, &mut toks, &mut mask);
                i += 1;
            }
            "tool" => {
                let mut t = String::from("<|im_start|>user");
                while i < msgs.len() && msgs[i].0 == "tool" {
                    t.push_str("\n<tool_response>\n");
                    t.push_str(&msgs[i].1);
                    t.push_str("\n</tool_response>");
                    i += 1;
                }
                t.push_str("<|im_end|>\n");
                push(&t, false, &mut toks, &mut mask);
            }
            _ => {
                push(&format!("<|im_start|>{}\n{}<|im_end|>\n", role, content), false, &mut toks, &mut mask);
                i += 1;
            }
        }
    }
    // nothing after the last answer is trained
    while mask.last() == Some(&false) {
        mask.pop();
        toks.pop();
    }
    (toks, mask)
}

/// Tokens and loss mask for one chat sample (loss only on the response).
pub fn encode_sample(m: &Model, system: &str, s: &Sample) -> (Vec<u32>, Vec<bool>) {
    use crate::chat::{render, Msg};
    let mut msgs = Vec::new();
    if !system.is_empty() {
        msgs.push(Msg::new("system", system));
    }
    msgs.push(Msg::new("user", &s.prompt));
    let p = render(&m.tok, &msgs, false);
    let mut toks = m.tok.encode(&p, true);
    let n = toks.len();
    let mut resp = s.response.clone();
    resp.push_str(if m.tok.token_id("<|im_end|>").is_some() { "<|im_end|>" } else { "<|eot_id|>" });
    toks.extend(m.tok.encode(&resp, true));
    let mask = (0..toks.len()).map(|i| i >= n).collect();
    (toks, mask)
}
