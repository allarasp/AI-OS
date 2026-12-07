//! Continual learning with guard rails.
//!
//! New knowledge is learned as a LoRA adapter on top of a frozen base, and
//! it is only kept if independent evaluation says it helped without
//! damaging what the model already knew:
//!
//! * replay: the base model's own answers to general prompts are mixed into
//!   every training step (self-distillation), which anchors old behaviour;
//! * knowledge eval: held-out paraphrases, scored by answer log-likelihood;
//! * retention eval: perplexity on general text and the likelihood of the
//!   base model's answers to held-out general prompts;
//! * early stopping keeps the best checkpoint inside the retention budget;
//!   if there is none the adapter is rejected (rollback = keep the old one).

use crate::chat::{render, Msg};
use crate::pool::Pool;
use crate::qwen3::{Adapter, Model};
use crate::sampler;
use crate::train::{self, LoraCfg, LoraSet, Sample};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone)]
pub struct Example {
    pub toks: Vec<u32>,
    pub mask: Vec<bool>,
}

fn ad(l: Option<&LoraSet>) -> Option<&dyn Adapter> {
    l.map(|x| x as &dyn Adapter)
}

/// Greedy answer to a chat prompt.
pub fn answer(pool: &dyn Pool, m: &Model, lora: Option<&LoraSet>, system: &str, q: &str, max: usize) -> String {
    let mut msgs = Vec::new();
    if !system.is_empty() {
        msgs.push(Msg::new("system", system));
    }
    msgs.push(Msg::new("user", q));
    let ids = m.tok.encode(&render(&m.tok, &msgs, false), true);
    let mut s = m.session(ids.len() + max + 8);
    let Ok(mut lg) = m.forward_with(pool, &mut s, &ids, false, ad(lora)) else { return String::new() };
    let mut out = Vec::new();
    for _ in 0..max {
        let t = sampler::argmax(&lg);
        if m.tok.eot.contains(&t) {
            break;
        }
        out.push(t);
        match m.forward_with(pool, &mut s, &[t], false, ad(lora)) {
            Ok(v) => lg = v,
            Err(_) => break,
        }
    }
    String::from(m.tok.decode(&out).trim())
}

/// The base model's own answers to `prompts`, as training/eval examples.
pub fn replay_set(pool: &dyn Pool, m: &Model, system: &str, prompts: &[String], max: usize) -> Vec<Example> {
    replay_set_with(pool, m, None, system, prompts, max)
}

/// The current model's (base + `lora`) own answers to `prompts`.
pub fn replay_set_with(pool: &dyn Pool, m: &Model, lora: Option<&LoraSet>, system: &str, prompts: &[String], max: usize) -> Vec<Example> {
    prompts
        .iter()
        .map(|q| {
            let a = answer(pool, m, lora, system, q, max);
            let (toks, mask) = train::encode_sample(m, system, &Sample { prompt: q.clone(), response: a });
            Example { toks, mask }
        })
        .collect()
}

/// Mean negative log-likelihood of the masked (answer) tokens.
pub fn answer_nll(pool: &dyn Pool, m: &Model, lora: Option<&LoraSet>, e: &Example) -> f32 {
    let mut s = m.session(e.toks.len() + 8);
    let Ok(lg) = m.forward_with(pool, &mut s, &e.toks, true, ad(lora)) else { return f32::INFINITY };
    let v = m.cfg.vocab;
    let (mut nll, mut n) = (0f32, 0);
    for i in 0..e.toks.len() - 1 {
        if e.mask[i + 1] {
            nll -= sampler::log_prob(&lg[i * v..(i + 1) * v], e.toks[i + 1]);
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { nll / n as f32 }
}

/// `answer_nll` after a saved context (the system prompt's KV cache, as
/// `Session::save_prefix` wrote it with `key`): the example is scored in
/// the setting it is used in.
pub fn answer_nll_after(pool: &dyn Pool, m: &Model, lora: Option<&LoraSet>, prefix: &[u8], key: u64, prefix_len: usize, e: &Example) -> f32 {
    let mut s = m.session(prefix_len + e.toks.len() + 8);
    if !s.load_prefix(prefix, key) {
        return f32::INFINITY;
    }
    let Ok(lg) = m.forward_with(pool, &mut s, &e.toks, true, ad(lora)) else { return f32::INFINITY };
    let v = m.cfg.vocab;
    let (mut nll, mut n) = (0f32, 0);
    for i in 0..e.toks.len().saturating_sub(1) {
        if e.mask[i + 1] {
            nll -= sampler::log_prob(&lg[i * v..(i + 1) * v], e.toks[i + 1]);
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { nll / n as f32 }
}

/// Perplexity of plain text in windows of `ctx` (scores the second half of
/// each window).
pub fn text_ppl(pool: &dyn Pool, m: &Model, lora: Option<&LoraSet>, toks: &[u32], ctx: usize) -> f32 {
    let v = m.cfg.vocab;
    let (mut nll, mut n) = (0f64, 0usize);
    for c in toks.chunks_exact(ctx) {
        let mut s = m.session(ctx);
        let Ok(lg) = m.forward_with(pool, &mut s, c, true, ad(lora)) else { continue };
        for i in ctx / 2..ctx - 1 {
            nll -= sampler::log_prob(&lg[i * v..(i + 1) * v], c[i + 1]) as f64;
            n += 1;
        }
    }
    libm::exp(nll / n.max(1) as f64) as f32
}

pub struct EvalSet {
    pub knowledge: Vec<Example>,
    pub retention: Vec<Example>,
    pub text: Vec<u32>,
    pub ctx: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Report {
    /// mean answer NLL on held-out knowledge questions (lower is better)
    pub knowledge: f32,
    /// mean NLL of the base model's answers on held-out general prompts
    pub retention: f32,
    /// perplexity on general text
    pub ppl: f32,
}

pub fn evaluate(pool: &dyn Pool, m: &Model, lora: Option<&LoraSet>, e: &EvalSet) -> Report {
    let mean = |v: &[Example]| v.iter().map(|x| answer_nll(pool, m, lora, x)).sum::<f32>() / v.len().max(1) as f32;
    Report { knowledge: mean(&e.knowledge), retention: mean(&e.retention), ppl: text_ppl(pool, m, lora, &e.text, e.ctx) }
}

#[derive(Clone)]
pub struct LearnCfg {
    pub steps: usize,
    pub lr: f32,
    pub rank: usize,
    /// replay examples per new example in each optimizer step
    pub replay_per_new: usize,
    pub eval_every: usize,
    /// allowed relative perplexity increase on general text
    pub max_ppl_increase: f32,
    /// allowed increase of retention NLL (nats per token)
    pub max_retention_increase: f32,
    /// required decrease of knowledge NLL (nats per token)
    pub min_knowledge_gain: f32,
}

impl Default for LearnCfg {
    fn default() -> Self {
        LearnCfg { steps: 60, lr: 2e-4, rank: 8, replay_per_new: 1, eval_every: 10, max_ppl_increase: 0.05, max_retention_increase: 0.10, min_knowledge_gain: 0.2 }
    }
}

/// Progress events; the callback returns false to cancel.
pub enum Progress<'a> {
    Step { step: usize, total: usize, loss: f32, replay_loss: f32 },
    Eval { step: usize, report: &'a Report, within: bool },
}

pub enum Verdict {
    Accepted { step: usize, report: Report },
    Rejected { reason: String, best: Option<Report> },
    Cancelled,
}

/// Train an adapter on `new` (with replay) and gate it. Returns the
/// accepted adapter, the verdict and the evaluation history.
#[allow(clippy::too_many_arguments)]
pub fn learn(pool: &dyn Pool, m: &Model, new: &[Example], replay: &[Example], eval: &EvalSet, base: &Report, cfg: &LearnCfg, progress: &mut dyn FnMut(Progress) -> bool) -> (Option<LoraSet>, Verdict, Vec<(usize, Report)>) {
    learn_from(pool, m, None, new, replay, eval, base, cfg, progress)
}

/// As `learn`, continuing from an existing adapter (e.g. the OS skills)
/// instead of a fresh one, so what it already learned is kept.
#[allow(clippy::too_many_arguments)]
pub fn learn_from(pool: &dyn Pool, m: &Model, init: Option<&LoraSet>, new: &[Example], replay: &[Example], eval: &EvalSet, base: &Report, cfg: &LearnCfg, progress: &mut dyn FnMut(Progress) -> bool) -> (Option<LoraSet>, Verdict, Vec<(usize, Report)>) {
    let mut set = match init {
        Some(s) => {
            let mut s = s.clone();
            s.zero_grad();
            s
        }
        None => LoraSet::new(m, LoraCfg { rank: cfg.rank, alpha: 2.0 * cfg.rank as f32, targets: [true; 7] }, 11),
    };
    let mut best: Option<(usize, Report, LoraSet)> = None;
    let mut hist = Vec::new();
    let mut ri = 0;
    let ok = |r: &Report| r.ppl <= base.ppl * (1.0 + cfg.max_ppl_increase) && r.retention <= base.retention + cfg.max_retention_increase;
    for st in 1..=cfg.steps {
        set.zero_grad();
        let e = &new[(st - 1) % new.len()];
        let r = train::step(pool, m, &mut set, &e.toks, &e.mask, true);
        let mut rl = 0.0;
        for _ in 0..cfg.replay_per_new {
            if replay.is_empty() {
                break;
            }
            let x = &replay[ri % replay.len()];
            ri += 1;
            rl += train::step(pool, m, &mut set, &x.toks, &x.mask, true).loss;
        }
        let lr = cfg.lr * (1.0 - (st - 1) as f32 / cfg.steps as f32).max(0.1);
        set.adam(lr, 0.0, 1.0);
        if !progress(Progress::Step { step: st, total: cfg.steps, loss: r.loss, replay_loss: rl / cfg.replay_per_new.max(1) as f32 }) {
            return (None, Verdict::Cancelled, hist);
        }
        if st % cfg.eval_every == 0 || st == cfg.steps {
            let rep = evaluate(pool, m, Some(&set), eval);
            let within = ok(&rep);
            hist.push((st, rep));
            if !progress(Progress::Eval { step: st, report: &rep, within }) {
                return (None, Verdict::Cancelled, hist);
            }
            if within && best.as_ref().map(|b| rep.knowledge < b.1.knowledge).unwrap_or(true) {
                best = Some((st, rep, set.clone()));
            }
        }
    }
    match best {
        Some((st, rep, s)) if base.knowledge - rep.knowledge >= cfg.min_knowledge_gain => (Some(s), Verdict::Accepted { step: st, report: rep }, hist),
        Some((_, rep, _)) => (None, Verdict::Rejected { reason: format!("knowledge gain {:.3} below the required {:.3}", base.knowledge - rep.knowledge, cfg.min_knowledge_gain), best: Some(rep) }, hist),
        None => (None, Verdict::Rejected { reason: "every checkpoint damaged general ability beyond the retention budget".into(), best: None }, hist),
    }
}

/// Let the model write `n` different questions that `fact` answers
/// (training data it generates for itself). Falls back to a generic
/// question when the model's output is unusable.
pub fn questions_for(pool: &dyn Pool, m: &Model, fact: &str, n: usize, seed: u64) -> Vec<String> {
    for attempt in 0..3 {
        let qs = questions_once(pool, m, fact, n, seed + attempt * 7919);
        if qs.len() >= 2 || attempt == 2 {
            return qs;
        }
    }
    Vec::new()
}

fn questions_once(pool: &dyn Pool, m: &Model, fact: &str, n: usize, seed: u64) -> Vec<String> {
    let q = format!(
        "Write {} different short questions that are answered by the fact below. Write one question per line, nothing else.\n\nFact: {}",
        n, fact
    );
    let ids = m.tok.encode(&render(&m.tok, &[Msg::new("user", &q)], false), true);
    let mut s = m.session(ids.len() + 200);
    let mut smp = sampler::Sampler::new(sampler::Params { temperature: 0.7, top_k: 20, top_p: 0.9, min_p: 0.0, repeat_penalty: 1.0, repeat_last: 0 }, seed);
    let mut out = Vec::new();
    if let Ok(mut lg) = m.forward(pool, &mut s, &ids, false) {
        for _ in 0..160 {
            let t = smp.sample(&mut lg, &[]);
            if m.tok.eot.contains(&t) {
                break;
            }
            out.push(t);
            match m.forward(pool, &mut s, &[t], false) {
                Ok(v) => lg = v,
                Err(_) => break,
            }
        }
    }
    let text = m.tok.decode(&out);
    let mut qs: Vec<String> = text
        .lines()
        .map(|l| l.trim().trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ')' || c == '-' || c == '*' || c == ' ').trim().to_string())
        .filter(|l| l.ends_with('?') && l.len() > 8 && l.len() < 200)
        .collect();
    qs.dedup();
    qs.truncate(n);
    if qs.is_empty() {
        let head: Vec<&str> = fact.split_whitespace().take(6).collect();
        qs.push(format!("What do you know about {}?", head.join(" ").trim_end_matches(|c: char| !c.is_alphanumeric())));
    }
    qs
}
