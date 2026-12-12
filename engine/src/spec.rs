//! Speculative decoding (ROADMAP phase D): guess the next tokens cheaply,
//! check all the guesses with one forward pass of the model (a pass over k
//! tokens costs far less than k passes: the weights are read once), keep
//! the ones the model agrees with.
//!
//! The check is exact for any sampler: at each guessed position the token
//! is sampled from the model's own logits as usual; the guess is kept only
//! when the sample equals it, and the first sample that differs is used as
//! the next token. The guesses are deterministic, so the output has the
//! same distribution as plain decoding (greedy: the same text).
//!
//! Guesses come from prompt lookup (the conversation itself: tool results,
//! facts, quoted text and code are often repeated) or a draft model.
use alloc::vec::Vec;

/// Prompt lookup: when the last `n` tokens (n from `max_n` down to
/// `min_n`) occurred earlier in `hist`, the tokens that followed the most
/// recent such occurrence, at most `k`; never one of `stop` (end tokens).
pub fn lookup(hist: &[u32], k: usize, max_n: usize, min_n: usize, stop: &[u32]) -> Vec<u32> {
    let len = hist.len();
    if k == 0 {
        return Vec::new();
    }
    for n in (min_n.max(1)..=max_n).rev() {
        if len <= n {
            continue;
        }
        let tail = &hist[len - n..];
        // the most recent earlier occurrence (not the tail itself)
        let mut i = len - n;
        while i > 0 {
            i -= 1;
            if &hist[i..i + n] == tail {
                let start = i + n;
                let mut out = Vec::new();
                for &t in &hist[start..len.min(start + k)] {
                    if stop.contains(&t) {
                        break;
                    }
                    out.push(t);
                }
                if !out.is_empty() {
                    return out;
                }
            }
        }
    }
    Vec::new()
}

/// Check guesses against the model's logits: `rows[j]` are the logits after
/// the j-th fed token (the last real token, then the guesses), `sample`
/// draws a token from a row given how many guesses are accepted before it.
/// Returns the number of guesses accepted and the token sampled after them
/// (from the row after the last accepted guess; `None` when all were
/// accepted and the row after them is the caller's next logits).
pub fn verify(rows: &mut [f32], vocab: usize, guess: &[u32], sample: &mut dyn FnMut(&mut [f32], usize) -> u32) -> (usize, Option<u32>) {
    for (j, &g) in guess.iter().enumerate() {
        let x = sample(&mut rows[j * vocab..(j + 1) * vocab], j);
        if x != g {
            return (j, Some(x));
        }
    }
    (guess.len(), None)
}

/// How long to guess: grows while guesses are accepted, shrinks when they
/// are not (a rejected guess costs about a tenth of a token's time per
/// guessed token, measured).
#[derive(Clone, Debug)]
pub struct Budget {
    pub k: usize,
    pub min: usize,
    pub max: usize,
    /// guesses checked and accepted (for statistics)
    pub tried: usize,
    pub kept: usize,
    pub passes: usize,
}

impl Budget {
    pub fn new(min: usize, max: usize) -> Self {
        Budget { k: min.max(1), min: min.max(1), max, tried: 0, kept: 0, passes: 0 }
    }

    pub fn record(&mut self, tried: usize, kept: usize) {
        self.tried += tried;
        self.kept += kept;
        self.passes += 1;
        if tried > 0 && kept == tried {
            self.k = (self.k + 2).min(self.max);
        } else if kept == 0 {
            self.k = (self.k / 2).max(self.min);
        }
    }

    pub fn rate(&self) -> f32 {
        if self.tried == 0 {
            0.0
        } else {
            self.kept as f32 / self.tried as f32
        }
    }
}

use crate::pool::Pool;
use crate::qwen3::{Adapter, Model, Session};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Prompt lookup on or off for `decode` (on; `aiengine spec` compares).
pub static LOOKUP: AtomicBool = AtomicBool::new(true);
/// Totals over all `decode` calls: guesses checked, kept, forward passes,
/// tokens produced.
pub static TRIED: AtomicUsize = AtomicUsize::new(0);
pub static KEPT: AtomicUsize = AtomicUsize::new(0);
pub static PASSES: AtomicUsize = AtomicUsize::new(0);
pub static TOKENS: AtomicUsize = AtomicUsize::new(0);

/// Prompt lookup settings: n-grams of NGRAM_MAX down to NGRAM_MIN tokens,
/// K_MIN to K_MAX guessed tokens (`aiengine spec` sweeps them).
pub static NGRAM_MAX: AtomicUsize = AtomicUsize::new(4);
pub static NGRAM_MIN: AtomicUsize = AtomicUsize::new(2);
pub static K_MIN: AtomicUsize = AtomicUsize::new(2);
pub static K_MAX: AtomicUsize = AtomicUsize::new(10);

/// A source of guesses: the conversation so far (with the token just
/// drawn last) -> at most `k` guessed next tokens.
pub trait Guess {
    fn guess(&mut self, hist: &[u32], k: usize) -> Vec<u32>;
}

/// Prompt lookup as a guesser.
pub struct Lookup {
    pub stop: Vec<u32>,
}

impl Guess for Lookup {
    fn guess(&mut self, hist: &[u32], k: usize) -> Vec<u32> {
        lookup(hist, k, NGRAM_MAX.load(Ordering::Relaxed), NGRAM_MIN.load(Ordering::Relaxed), &self.stop)
    }
}

/// A small model of the same tokenizer (Qwen3-0.6B for the 4B) guessing
/// greedily; it keeps its own session in step with the conversation
/// (common prefix, so a rejected guess costs nothing later). Prompt lookup
/// goes first when `lookup` is set (free when it finds something).
pub struct Draft<'a> {
    pub pool: &'a dyn Pool,
    pub m: &'a Model,
    pub s: Session,
    pub stop: Vec<u32>,
    pub lookup: bool,
    /// guesses that came from the draft model / from lookup
    pub drafted: usize,
    pub looked_up: usize,
}

impl Guess for Draft<'_> {
    fn guess(&mut self, hist: &[u32], k: usize) -> Vec<u32> {
        if self.lookup {
            let g = lookup(hist, k, NGRAM_MAX.load(Ordering::Relaxed), NGRAM_MIN.load(Ordering::Relaxed), &self.stop);
            if !g.is_empty() {
                self.looked_up += g.len();
                return g;
            }
        }
        if hist.len() + k + 1 >= self.s.ctx {
            return Vec::new();
        }
        let common = self.s.tokens.iter().zip(hist.iter()).take_while(|(a, b)| a == b).count().min(hist.len() - 1);
        self.s.truncate(common);
        let Ok(mut lg) = self.m.forward(self.pool, &mut self.s, &hist[common..], false) else { return Vec::new() };
        let mut out = Vec::new();
        while out.len() < k {
            let t = crate::sampler::argmax(&lg);
            if self.stop.contains(&t) {
                break;
            }
            out.push(t);
            if out.len() < k {
                match self.m.forward(self.pool, &mut self.s, &[t], false) {
                    Ok(v) => lg = v,
                    Err(_) => break,
                }
            }
        }
        self.drafted += out.len();
        out
    }
}

/// Generate up to `max` tokens after `logits` (the logits after the
/// prompt, already in `s`), with prompt lookup when `LOOKUP` is on.
/// `mask` edits each row before `pick` draws from it (`pick` gets the
/// tokens before the drawn one, for repetition penalties). Stops at an end
/// token (not fed) or a full context; `None` when `stop` says so or the
/// model fails.
#[allow(clippy::too_many_arguments)]
pub fn decode(pool: &dyn Pool, m: &Model, s: &mut Session, ad: Option<&dyn Adapter>, logits: Vec<f32>, max: usize, mask: &dyn Fn(&mut [f32]), pick: &mut dyn FnMut(&mut [f32], &[u32]) -> u32, stop: &dyn Fn() -> bool) -> Option<Vec<u32>> {
    let mut g = Lookup { stop: m.tok.eot.clone() };
    let on = LOOKUP.load(Ordering::Relaxed);
    decode_with(pool, m, s, ad, logits, max, mask, pick, stop, if on { Some(&mut g) } else { None })
}

/// `decode` with any guesser (`None`: plain decoding).
#[allow(clippy::too_many_arguments)]
pub fn decode_with(pool: &dyn Pool, m: &Model, s: &mut Session, ad: Option<&dyn Adapter>, mut logits: Vec<f32>, max: usize, mask: &dyn Fn(&mut [f32]), pick: &mut dyn FnMut(&mut [f32], &[u32]) -> u32, stop: &dyn Fn() -> bool, mut guesser: Option<&mut dyn Guess>) -> Option<Vec<u32>> {
    let v = m.cfg.vocab;
    let eot = m.tok.eot.clone();
    // a check pass (the token and its guesses) stays below the adapter's
    // small-batch size, where results do not depend on the batch size
    let k_max = K_MAX.load(Ordering::Relaxed).min(crate::train::SMALL_BATCH - 2);
    let mut b = Budget::new(K_MIN.load(Ordering::Relaxed), k_max);
    let mut out = Vec::new();
    let mut next: Option<u32> = None;
    while out.len() < max {
        if stop() {
            return None;
        }
        let t = match next.take() {
            Some(x) => x,
            None => {
                mask(&mut logits);
                pick(&mut logits, &s.tokens)
            }
        };
        if eot.contains(&t) || s.pos + 1 >= s.ctx {
            break;
        }
        out.push(t);
        let room = (max - out.len()).min(s.ctx.saturating_sub(s.pos + 2));
        let guess = match guesser.as_mut() {
            Some(g) if room > 0 => {
                let mut h = s.tokens.clone();
                h.push(t);
                g.guess(&h, b.k.min(room))
            }
            _ => Vec::new(),
        };
        let base = s.pos;
        let mut feed = alloc::vec![t];
        feed.extend_from_slice(&guess);
        let mut rows = m.forward_with(pool, s, &feed, !guess.is_empty(), ad).ok()?;
        PASSES.fetch_add(1, Ordering::Relaxed);
        if guess.is_empty() {
            logits = rows;
            continue;
        }
        let (kept, nx) = {
            let hist = &s.tokens;
            verify(&mut rows, v, &guess, &mut |row, j| {
                mask(row);
                pick(row, &hist[..base + 1 + j])
            })
        };
        b.record(guess.len(), kept);
        out.extend_from_slice(&guess[..kept]);
        s.truncate(base + 1 + kept);
        match nx {
            Some(x) => next = Some(x),
            None => logits = rows[kept * v..(kept + 1) * v].to_vec(),
        }
    }
    TRIED.fetch_add(b.tried, Ordering::Relaxed);
    KEPT.fetch_add(b.kept, Ordering::Relaxed);
    TOKENS.fetch_add(out.len(), Ordering::Relaxed);
    Some(out)
}
