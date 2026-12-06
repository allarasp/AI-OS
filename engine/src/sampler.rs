//! Token sampling: greedy, temperature, top-k, top-p, min-p, repetition
//! penalty. Deterministic for a given seed.

use alloc::vec::Vec;

#[derive(Clone, Debug)]
pub struct Params {
    pub temperature: f32,
    pub top_k: usize,
    pub top_p: f32,
    pub min_p: f32,
    pub repeat_penalty: f32,
    pub repeat_last: usize,
}

impl Params {
    pub fn greedy() -> Params {
        Params { temperature: 0.0, top_k: 1, top_p: 1.0, min_p: 0.0, repeat_penalty: 1.0, repeat_last: 0 }
    }
    /// Qwen3's recommended settings for direct answers.
    pub fn chat() -> Params {
        Params { temperature: 0.7, top_k: 20, top_p: 0.8, min_p: 0.0, repeat_penalty: 1.05, repeat_last: 64 }
    }
    /// Qwen3's recommended settings in thinking mode.
    pub fn thinking() -> Params {
        Params { temperature: 0.6, top_k: 20, top_p: 0.95, min_p: 0.0, repeat_penalty: 1.0, repeat_last: 0 }
    }
}

pub struct Sampler {
    pub p: Params,
    state: u64,
}

impl Sampler {
    pub fn new(p: Params, seed: u64) -> Sampler {
        Sampler { p, state: seed | 1 }
    }
    fn next_f32(&mut self) -> f32 {
        // xorshift64*
        self.state ^= self.state >> 12;
        self.state ^= self.state << 25;
        self.state ^= self.state >> 27;
        ((self.state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32) / (1u64 << 24) as f32
    }

    pub fn sample(&mut self, logits: &mut [f32], recent: &[u32]) -> u32 {
        let p = &self.p;
        if p.repeat_penalty != 1.0 && p.repeat_last > 0 {
            let start = recent.len().saturating_sub(p.repeat_last);
            for &t in &recent[start..] {
                if let Some(l) = logits.get_mut(t as usize) {
                    *l = if *l > 0.0 { *l / p.repeat_penalty } else { *l * p.repeat_penalty };
                }
            }
        }
        if p.temperature <= 0.0 || p.top_k == 1 {
            return argmax(logits);
        }
        let k = if p.top_k == 0 { logits.len() } else { p.top_k.min(logits.len()) };
        let mut c: Vec<(f32, u32)> = logits.iter().enumerate().map(|(i, &l)| (l, i as u32)).collect();
        if k < c.len() {
            c.select_nth_unstable_by(k - 1, |a, b| b.0.partial_cmp(&a.0).unwrap_or(core::cmp::Ordering::Equal));
            c.truncate(k);
        }
        c.sort_unstable_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(core::cmp::Ordering::Equal));
        let m = c[0].0;
        let mut sum = 0.0;
        for e in c.iter_mut() {
            e.0 = libm::expf((e.0 - m) / p.temperature);
            sum += e.0;
        }
        for e in c.iter_mut() {
            e.0 /= sum;
        }
        if p.min_p > 0.0 {
            let thr = c[0].0 * p.min_p;
            c.retain(|e| e.0 >= thr);
        }
        if p.top_p < 1.0 {
            let mut acc = 0.0;
            let mut n = 0;
            for e in c.iter() {
                acc += e.0;
                n += 1;
                if acc >= p.top_p {
                    break;
                }
            }
            c.truncate(n.max(1));
        }
        let total: f32 = c.iter().map(|e| e.0).sum();
        let mut r = self.next_f32() * total;
        for e in &c {
            r -= e.0;
            if r <= 0.0 {
                return e.1;
            }
        }
        c.last().unwrap().1
    }
}

pub fn argmax(x: &[f32]) -> u32 {
    let mut best = 0;
    for i in 1..x.len() {
        if x[i] > x[best] {
            best = i;
        }
    }
    best as u32
}

/// log-softmax probability of `t` under `logits` (evaluation, perplexity).
pub fn log_prob(logits: &[f32], t: u32) -> f32 {
    let m = logits.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
    let s: f32 = logits.iter().map(|&l| libm::expf(l - m)).sum();
    logits[t as usize] - m - libm::logf(s)
}

/// Softmax probability of token `i` under `logits`.
pub fn prob(logits: &[f32], i: usize) -> f32 {
    let m = logits.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
    let z: f32 = logits.iter().map(|&v| libm::expf(v - m)).sum();
    libm::expf(logits[i] - m) / z
}
