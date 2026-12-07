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
    /// h[t] = A x[t]   (b x r)
    fn down(&self, x: &[f32], b: usize) -> Vec<f32> {
        let mut h = vec![0f32; b * self.r];
        for t in 0..b {
            let xt = &x[t * self.cols..(t + 1) * self.cols];
            for k in 0..self.r {
                h[t * self.r + k] = kernels::dot_f32(&self.a[k * self.cols..(k + 1) * self.cols], xt);
            }
        }
        h
    }
    /// y[t] += s * B h[t]
    fn up(&self, pool: &dyn Pool, h: &[f32], b: usize, s: f32, y: &mut [f32]) {
        let (rows, r) = (self.rows, self.r);
        let yp = SyncPtr::new(y);
        par_for(pool, rows, 256, &|rr| {
            for o in rr {
                let br = &self.b[o * r..(o + 1) * r];
                for t in 0..b {
                    let v = kernels::dot_f32(br, &h[t * r..(t + 1) * r]);
                    unsafe { yp.add_assign(t * rows + o, s * v) };
                }
            }
        });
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
            let h = a.down(x, b);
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

pub fn step_with(pool: &dyn Pool, m: &Model, lora: &mut LoraSet, prefix: Option<&Prefix>, toks: &[u32], mask: &[bool], grads: bool) -> StepStats {
    let c = &m.cfg;
    let t_n = toks.len();
    let (d, hd, nh, nkv) = (c.dim, c.head_dim, c.n_head, c.n_kv);
    let (qd, kvd, ff) = (nh * hd, nkv * hd, c.ff);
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
        for t in 0..t_n {
            lc.inv1[t] = rms_fwd(&x[t * d..(t + 1) * d], &l.attn_norm, c.eps, &mut lc.n1[t * d..(t + 1) * d]);
        }
        matmul(pool, &l.wq, &lc.n1, t_n, &mut lc.q);
        matmul(pool, &l.wk, &lc.n1, t_n, &mut lc.k);
        matmul(pool, &l.wv, &lc.n1, t_n, &mut lc.v);
        apply(li, Proj::Q, &lc.n1, &mut lc.q);
        apply(li, Proj::K, &lc.n1, &mut lc.k);
        apply(li, Proj::V, &lc.n1, &mut lc.v);
        for t in 0..t_n {
            for (bias, v, w) in [(&l.bq, &mut lc.q, qd), (&l.bk, &mut lc.k, kvd), (&l.bv, &mut lc.v, kvd)] {
                if let Some(bb) = bias {
                    for i in 0..w {
                        v[t * w + i] += bb[i];
                    }
                }
            }
            for h in 0..nh {
                let s = &mut lc.q[t * qd + h * hd..t * qd + (h + 1) * hd];
                if let Some(nw) = &l.q_norm {
                    let src: Vec<f32> = s.to_vec();
                    lc.qinv[t * nh + h] = rms_fwd(&src, nw, c.eps, s);
                }
                lc.qn[t * qd + h * hd..t * qd + (h + 1) * hd].copy_from_slice(s);
                m.rope(s, &cs[t]);
            }
            for h in 0..nkv {
                let s = &mut lc.k[t * kvd + h * hd..t * kvd + (h + 1) * hd];
                if let Some(nw) = &l.k_norm {
                    let src: Vec<f32> = s.to_vec();
                    lc.kinv[t * nkv + h] = rms_fwd(&src, nw, c.eps, s);
                }
                lc.kn[t * kvd + h * hd..t * kvd + (h + 1) * hd].copy_from_slice(s);
                m.rope(s, &cs[t]);
            }
        }
        // attention (prefix + causal), one head per work item
        {
            let (q, k, v) = (&lc.q, &lc.k, &lc.v);
            let (pk, pv) = match prefix {
                Some(p) => (&p.k[li][..], &p.v[li][..]),
                None => (&[][..], &[][..]),
            };
            let lp = SyncPtr::new(&mut lc.lse);
            let ap = SyncPtr::new(&mut lc.att);
            par_for(pool, nh, 1, &|hs| {
                let mut pr = vec![0f32; pn + t_n];
                for h in hs {
                    let kvh = h / group;
                    for t in 0..t_n {
                        let qh = &q[t * qd + h * hd..t * qd + (h + 1) * hd];
                        let n = pn + t + 1;
                        for j in 0..n {
                            let kj = if j < pn { &pk[j * kvd + kvh * hd..j * kvd + (kvh + 1) * hd] } else { &k[(j - pn) * kvd + kvh * hd..(j - pn) * kvd + (kvh + 1) * hd] };
                            pr[j] = kernels::dot_f32(qh, kj) * scale;
                        }
                        let mx = pr[..n].iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
                        let mut sum = 0f32;
                        for x in pr[..n].iter_mut() {
                            *x = libm::expf(*x - mx);
                            sum += *x;
                        }
                        unsafe { lp.slice(h * t_n + t, 1)[0] = mx + libm::logf(sum) };
                        let o = unsafe { ap.slice(t * qd + h * hd, hd) };
                        o.fill(0.0);
                        for j in 0..n {
                            let vj = if j < pn { &pv[j * kvd + kvh * hd..j * kvd + (kvh + 1) * hd] } else { &v[(j - pn) * kvd + kvh * hd..(j - pn) * kvd + (kvh + 1) * hd] };
                            kernels::axpy(pr[j] / sum, vj, o);
                        }
                    }
                }
            });
        }
        let mut tmp = vec![0f32; t_n * d];
        matmul(pool, &l.wo, &lc.att, t_n, &mut tmp);
        apply(li, Proj::O, &lc.att, &mut tmp);
        for i in 0..t_n * d {
            x[i] += tmp[i];
        }
        lc.x_mid = x.clone();
        for t in 0..t_n {
            lc.inv2[t] = rms_fwd(&x[t * d..(t + 1) * d], &l.ffn_norm, c.eps, &mut lc.n2[t * d..(t + 1) * d]);
        }
        matmul(pool, &l.gate, &lc.n2, t_n, &mut lc.g);
        matmul(pool, &l.up, &lc.n2, t_n, &mut lc.u);
        apply(li, Proj::Gate, &lc.n2, &mut lc.g);
        apply(li, Proj::Up, &lc.n2, &mut lc.u);
        for i in 0..t_n * ff {
            lc.act[i] = kernels::silu(lc.g[i]) * lc.u[i];
        }
        matmul(pool, &l.down, &lc.act, t_n, &mut tmp);
        apply(li, Proj::Down, &lc.act, &mut tmp);
        for i in 0..t_n * d {
            x[i] += tmp[i];
        }
        caches.push(lc);
    }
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
    let mut loss = 0f64;
    for (ri, &t) in rows.iter().enumerate() {
        let lg = &mut logits[ri * v..(ri + 1) * v];
        let target = toks[t + 1] as usize;
        let mx = lg.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
        let mut s = 0f32;
        for z in lg.iter_mut() {
            *z = libm::expf(*z - mx);
            s += *z;
        }
        loss -= (libm::logf(lg[target] / s)) as f64;
        // dlogits = (softmax - onehot) / nr
        let k = 1.0 / (s * nr as f32);
        for z in lg.iter_mut() {
            *z *= k;
        }
        lg[target] -= 1.0 / nr as f32;
    }
    let loss = (loss / nr as f64) as f32;
    if !grads {
        return StepStats { loss, tokens: nr };
    }
    // ------------------------------------------------------------ backward
    let mut dnf = vec![0f32; nr * d];
    matmul_t(pool, &m.out, &logits, nr, &mut dnf, false);
    drop(logits);
    let mut dx = vec![0f32; t_n * d];
    for (ri, &t) in rows.iter().enumerate() {
        rms_back(&x[t * d..(t + 1) * d], invf[ri], &m.out_norm, &dnf[ri * d..(ri + 1) * d], &mut dx[t * d..(t + 1) * d]);
    }
    for li in (0..c.n_layer).rev() {
        let l = &m.layers[li];
        let lc = &caches[li];
        // --- MLP: x_out = x_mid + Down(act)
        let mut dact = vec![0f32; t_n * ff];
        matmul_t(pool, &l.down, &dx, t_n, &mut dact, false);
        lora_back(pool, lora, li, Proj::Down, sc, &lc.act, &dx, t_n, &mut dact);
        let mut dg = vec![0f32; t_n * ff];
        let mut du = vec![0f32; t_n * ff];
        for i in 0..t_n * ff {
            let g = lc.g[i];
            let sg = 1.0 / (1.0 + libm::expf(-g));
            du[i] = dact[i] * g * sg;
            dg[i] = dact[i] * lc.u[i] * sg * (1.0 + g * (1.0 - sg));
        }
        drop(dact);
        let mut dn2 = vec![0f32; t_n * d];
        matmul_t(pool, &l.gate, &dg, t_n, &mut dn2, false);
        matmul_t(pool, &l.up, &du, t_n, &mut dn2, true);
        lora_back(pool, lora, li, Proj::Gate, sc, &lc.n2, &dg, t_n, &mut dn2);
        lora_back(pool, lora, li, Proj::Up, sc, &lc.n2, &du, t_n, &mut dn2);
        drop(dg);
        drop(du);
        // dx_mid = dx + rmsnorm'(dn2)
        let mut dxm = dx.clone();
        for t in 0..t_n {
            rms_back(&lc.x_mid[t * d..(t + 1) * d], lc.inv2[t], &l.ffn_norm, &dn2[t * d..(t + 1) * d], &mut dxm[t * d..(t + 1) * d]);
        }
        // --- attention: x_mid = x_in + O(att)
        let mut datt = vec![0f32; t_n * qd];
        matmul_t(pool, &l.wo, &dxm, t_n, &mut datt, false);
        lora_back(pool, lora, li, Proj::O, sc, &lc.att, &dxm, t_n, &mut datt);
        let mut dq = vec![0f32; t_n * qd];
        let mut dk = vec![0f32; t_n * kvd];
        let mut dv = vec![0f32; t_n * kvd];
        {
            let (dqp, dkp, dvp) = (SyncPtr::new(&mut dq), SyncPtr::new(&mut dk), SyncPtr::new(&mut dv));
            let datt = &datt;
            let (pk, pv) = match prefix {
                Some(p) => (&p.k[li][..], &p.v[li][..]),
                None => (&[][..], &[][..]),
            };
            par_for(pool, nkv, 1, &|ks| {
                let mut dp = vec![0f32; pn + t_n];
                let mut pr = vec![0f32; pn + t_n];
                for kvh in ks {
                    let kj = |j: usize| if j < pn { &pk[j * kvd + kvh * hd..j * kvd + (kvh + 1) * hd] } else { &lc.k[(j - pn) * kvd + kvh * hd..(j - pn) * kvd + (kvh + 1) * hd] };
                    let vj = |j: usize| if j < pn { &pv[j * kvd + kvh * hd..j * kvd + (kvh + 1) * hd] } else { &lc.v[(j - pn) * kvd + kvh * hd..(j - pn) * kvd + (kvh + 1) * hd] };
                    for h in kvh * group..(kvh + 1) * group {
                        for t in 0..t_n {
                            let n = pn + t + 1;
                            let qh = &lc.q[t * qd + h * hd..t * qd + (h + 1) * hd];
                            let lse = lc.lse[h * t_n + t];
                            let da = &datt[t * qd + h * hd..t * qd + (h + 1) * hd];
                            let mut dot = 0f32;
                            for j in 0..n {
                                pr[j] = libm::expf(kernels::dot_f32(qh, kj(j)) * scale - lse);
                                dp[j] = kernels::dot_f32(da, vj(j));
                                dot += dp[j] * pr[j];
                                if j >= pn {
                                    kernels::axpy(pr[j], da, unsafe { dvp.slice((j - pn) * kvd + kvh * hd, hd) });
                                }
                            }
                            let dqh = unsafe { dqp.slice(t * qd + h * hd, hd) };
                            for j in 0..n {
                                let ds = pr[j] * (dp[j] - dot) * scale;
                                if ds != 0.0 {
                                    kernels::axpy(ds, kj(j), dqh);
                                    if j >= pn {
                                        kernels::axpy(ds, qh, unsafe { dkp.slice((j - pn) * kvd + kvh * hd, hd) });
                                    }
                                }
                            }
                        }
                    }
                }
            });
        }
        drop(datt);
        // RoPE and q/k norm backward -> gradients wrt the projections
        for t in 0..t_n {
            let ncs = neg_sin(&cs[t]);
            for h in 0..nh {
                let g = &mut dq[t * qd + h * hd..t * qd + (h + 1) * hd];
                m.rope(g, &ncs);
                if let Some(nw) = &l.q_norm {
                    let inv = lc.qinv[t * nh + h];
                    // pre-norm q = qn / (inv * w)
                    let pre: Vec<f32> = (0..hd).map(|i| lc.qn[t * qd + h * hd + i] / (inv * nw[i])).collect();
                    let mut out = vec![0f32; hd];
                    rms_back(&pre, inv, nw, g, &mut out);
                    g.copy_from_slice(&out);
                }
            }
            for h in 0..nkv {
                let g = &mut dk[t * kvd + h * hd..t * kvd + (h + 1) * hd];
                m.rope(g, &ncs);
                if let Some(nw) = &l.k_norm {
                    let inv = lc.kinv[t * nkv + h];
                    let pre: Vec<f32> = (0..hd).map(|i| lc.kn[t * kvd + h * hd + i] / (inv * nw[i])).collect();
                    let mut out = vec![0f32; hd];
                    rms_back(&pre, inv, nw, g, &mut out);
                    g.copy_from_slice(&out);
                }
            }
        }
        let mut dn1 = vec![0f32; t_n * d];
        matmul_t(pool, &l.wq, &dq, t_n, &mut dn1, false);
        matmul_t(pool, &l.wk, &dk, t_n, &mut dn1, true);
        matmul_t(pool, &l.wv, &dv, t_n, &mut dn1, true);
        lora_back(pool, lora, li, Proj::Q, sc, &lc.n1, &dq, t_n, &mut dn1);
        lora_back(pool, lora, li, Proj::K, sc, &lc.n1, &dk, t_n, &mut dn1);
        lora_back(pool, lora, li, Proj::V, sc, &lc.n1, &dv, t_n, &mut dn1);
        dx = dxm;
        for t in 0..t_n {
            rms_back(&lc.x_in[t * d..(t + 1) * d], lc.inv1[t], &l.attn_norm, &dn1[t * d..(t + 1) * d], &mut dx[t * d..(t + 1) * d]);
        }
    }
    StepStats { loss, tokens: nr }
}

/// Adapter backward for y += s * B (A x): accumulate dA, dB; dx += s Aᵀ Bᵀ dy.
#[allow(clippy::too_many_arguments)]
fn lora_back(pool: &dyn Pool, set: &mut LoraSet, li: usize, p: Proj, s: f32, x: &[f32], dy: &[f32], b: usize, dx: &mut [f32]) {
    let Some(a) = set.layers[li][pidx(p)].as_mut() else { return };
    let (rows, cols, r) = (a.rows, a.cols, a.r);
    let h = a.down(x, b);
    // dh = s * Bᵀ dy   (b x r)
    let mut dh = vec![0f32; b * r];
    for t in 0..b {
        let dyt = &dy[t * rows..(t + 1) * rows];
        for o in 0..rows {
            let g = dyt[o];
            if g != 0.0 {
                for k in 0..r {
                    dh[t * r + k] += s * g * a.b[o * r + k];
                }
            }
        }
    }
    // dB[o][k] += s * sum_t dy[t][o] h[t][k]
    {
        let gbp = SyncPtr::new(&mut a.gb);
        par_for(pool, rows, 256, &|rr| {
            for o in rr {
                let gb = unsafe { gbp.slice(o * r, r) };
                for t in 0..b {
                    let g = dy[t * rows + o] * s;
                    if g != 0.0 {
                        for k in 0..r {
                            gb[k] += g * h[t * r + k];
                        }
                    }
                }
            }
        });
    }
    // dA[k] += sum_t dh[t][k] x[t];  dx[t] += sum_k dh[t][k] A[k]
    for k in 0..r {
        let ga = &mut a.ga[k * cols..(k + 1) * cols];
        for t in 0..b {
            let g = dh[t * r + k];
            if g != 0.0 {
                kernels::axpy(g, &x[t * cols..(t + 1) * cols], ga);
                kernels::axpy(g, &a.a[k * cols..(k + 1) * cols], &mut dx[t * cols..(t + 1) * cols]);
            }
        }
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
