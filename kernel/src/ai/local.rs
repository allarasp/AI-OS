//! The local AI service: open-weight models (Qwen3 GGUF) run natively by
//! the AI-OS engine on the AI cores. No network, no API key.
//!
//! The UI posts requests and never waits; the leader core runs them and
//! streams text back through the same live card Claude uses.

use super::cores::{self, CorePool};
use crate::sys::sync::IrqLock;
use crate::ui::{Entry, Kind};
use aios_engine::chat::{self, Msg};
use aios_engine::qwen3::{Model, Session};
use aios_engine::sampler::{Params, Sampler};
use aios_engine::tokenizer::Utf8Stream;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// System prompt for local chat; training uses the same one so learned
/// answers appear in the same setting.
pub const SYSTEM: &str = "You are the built-in assistant of AI-OS, an operating system written from scratch in Rust. You run locally on this machine's CPU. Answer concisely.";
const GENERAL_PROMPTS: &str = include_str!("../../../engine/data/general_prompts.txt");
const GENERAL_TEXT: &str = include_str!("../../../engine/data/general_text.txt");

/// Set when the user needs the AI while it is learning: the run stops
/// (nothing is changed) and is retried later.
pub static PREEMPT: AtomicBool = AtomicBool::new(false);
/// Uptime of the last keyboard/mouse input (main loop).
pub static LAST_INPUT_MS: AtomicU64 = AtomicU64::new(0);
static AUTO_TRIED: IrqLock<Vec<u32>> = IrqLock::new(Vec::new());
static NEXT_AUTO_CHECK: AtomicU64 = AtomicU64::new(0);

pub enum Req {
    Load { vol: usize, path: String },
    /// learn the verified facts in memory (auto = started by the idle timer)
    Learn { auto: bool },
    Rollback,
    Unload,
    Chat { msgs: Vec<Msg>, think: bool, max_tokens: usize },
    /// greedy completion of raw text (no chat template); tokens are logged
    Raw { text: String, n: usize },
    Bench,
}

#[derive(Clone, Default)]
pub struct ModelInfo {
    pub name: String,
    pub arch: String,
    pub path: String,
    pub params: u64,
    pub quant: String,
    pub file_mb: u64,
    pub layers: usize,
    pub dim: usize,
    pub ctx: usize,
    pub kv_mb: u64,
}

#[derive(Clone, Default)]
pub struct Status {
    /// "off", "starting", "loading", "ready", "busy", "error"
    pub state: String,
    pub detail: String,
    pub model: Option<ModelInfo>,
    pub load_done: u64,
    pub load_total: u64,
    pub prompt_tps: f32,
    pub gen_tps: f32,
    pub tokens_out: u64,
    pub requests: u64,
    pub cores: usize,
}

static STATUS: IrqLock<Status> = IrqLock::new(Status {
    state: String::new(),
    detail: String::new(),
    model: None,
    load_done: 0,
    load_total: 0,
    prompt_tps: 0.0,
    gen_tps: 0.0,
    tokens_out: 0,
    requests: 0,
    cores: 0,
});
static QUEUE: IrqLock<VecDeque<Req>> = IrqLock::new(VecDeque::new());
static QSEQ: AtomicU64 = AtomicU64::new(0);
pub static CANCEL: AtomicBool = AtomicBool::new(false);
/// conversation kept for follow-up questions (`llm reset` clears it)
static HISTORY: IrqLock<Vec<Msg>> = IrqLock::new(Vec::new());

pub fn status() -> Status {
    let mut s = STATUS.lock().clone();
    if s.state.is_empty() {
        s.state = "off".into();
    }
    if let Some(m) = cores::fault_message() {
        s.state = "error".into();
        s.detail = format!("AI core fault (contained; the rest of AI-OS is unaffected): {}", m);
    }
    s
}

fn set(f: impl FnOnce(&mut Status)) {
    f(&mut STATUS.lock());
}

fn post(e: Entry) {
    super::OUTBOX.lock().push(e);
}

fn ms() -> u64 {
    crate::time::uptime_ms()
}

/// Queue a request, starting the AI cores if needed.
pub fn submit(r: Req) -> Result<(), String> {
    if cores::FAULTED.load(Ordering::Relaxed) {
        return Err("the AI cores faulted earlier; restart AI-OS to use local AI again".into());
    }
    if !cores::running() {
        cores::reap();
        let want = crate::sys::config::get("ai_cores").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
        let n = cores::start(want, leader);
        if n == 0 {
            return Err("no free CPU cores for the AI (it never runs on the UI core)".into());
        }
        set(|s| {
            s.state = "starting".into();
            s.cores = n;
        });
    }
    if matches!(r, Req::Chat { .. } | Req::Raw { .. } | Req::Bench) && super::knowledge::LEARN.lock().active {
        PREEMPT.store(true, Ordering::Release);
    }
    QUEUE.lock().push_back(r);
    QSEQ.fetch_add(1, Ordering::AcqRel);
    Ok(())
}

/// Called by the main loop: start learning by itself when the machine has
/// been idle for a while and there are verified facts it has not learned.
pub fn maybe_auto_learn() {
    let now = ms();
    if now < NEXT_AUTO_CHECK.load(Ordering::Relaxed) {
        return;
    }
    NEXT_AUTO_CHECK.store(now + 5000, Ordering::Relaxed);
    if crate::sys::config::get("learn_auto").map(|v| v == "off").unwrap_or(false) {
        return;
    }
    let idle_min: u64 = crate::sys::config::get("learn_idle_min").and_then(|v| v.parse().ok()).unwrap_or(10);
    if now.saturating_sub(LAST_INPUT_MS.load(Ordering::Relaxed)) < idle_min * 60_000 {
        return;
    }
    let st = status();
    let Some(m) = st.model else { return };
    if st.state != "ready" || !QUEUE.lock().is_empty() {
        return;
    }
    let ids: Vec<u32> = super::knowledge::unlearned(&m.name).iter().map(|f| f.id).collect();
    if ids.is_empty() || *AUTO_TRIED.lock() == ids {
        return;
    }
    *AUTO_TRIED.lock() = ids;
    crate::info!("learn: idle for {} min with new facts; starting a learning run", idle_min);
    let _ = submit(Req::Learn { auto: true });
}

pub fn busy() -> bool {
    matches!(status().state.as_str(), "loading" | "busy" | "starting") || !QUEUE.lock().is_empty()
}

/// Ask a question in the ongoing local conversation.
pub fn ask(prompt: &str, think: bool) -> Result<(), String> {
    let s = status();
    if s.model.is_none() && !QUEUE.lock().iter().any(|r| matches!(r, Req::Load { .. })) {
        return Err("no local model loaded: 'llm load' first (models live in /aios/models)".into());
    }
    let msgs = {
        let mut h = HISTORY.lock();
        h.push(Msg::new("user", prompt));
        h.clone()
    };
    CANCEL.store(false, Ordering::Relaxed);
    let max_tokens = crate::sys::config::get("llm_max_tokens").and_then(|v| v.parse().ok()).unwrap_or(if think { 2048 } else { 768 });
    submit(Req::Chat { msgs, think, max_tokens })
}

pub fn reset() {
    HISTORY.lock().clear();
}

/// Model files found in /aios/models on every volume: (vol, path, MB).
pub fn find_models() -> Vec<(usize, String, u64)> {
    let mut v = Vec::new();
    for (vol, _, _) in crate::fs::volumes() {
        if let Ok(es) = crate::fs::list(vol, "/aios/models") {
            for e in es {
                if !e.dir && e.name.to_ascii_lowercase().ends_with(".gguf") {
                    v.push((vol, format!("/aios/models/{}", e.name), e.size as u64 >> 20));
                }
            }
        }
    }
    v
}

// ------------------------------------------------------------- leader core

struct Loaded {
    m: Model,
    s: Session,
    vol: usize,
    adapter: Option<(u32, aios_engine::train::LoraSet)>,
}

impl Loaded {
    fn ad(&self) -> Option<&dyn aios_engine::qwen3::Adapter> {
        self.adapter.as_ref().map(|a| &a.1 as &dyn aios_engine::qwen3::Adapter)
    }
}

/// Activate the registry's active adapter for this model, if any.
fn activate_saved(l: &mut Loaded) {
    if let Some(v) = super::knowledge::active_version(&l.m.cfg.name) {
        match crate::fs::read(l.vol, &super::knowledge::adapter_path(v.v)).map_err(String::from).and_then(|b| aios_engine::train::LoraSet::from_gguf(&l.m, &b)) {
            Ok(set) => {
                crate::info!("llm: learned adapter v{} active ({} facts)", v.v, v.facts.len());
                l.adapter = Some((v.v, set));
            }
            Err(e) => crate::warn!("llm: adapter v{} unusable: {}", v.v, e),
        }
    }
}

fn leader(_cpu: usize, _arg: u64) {
    let pool = CorePool;
    let mut cur: Option<Loaded> = None;
    set(|s| s.state = "ready".into());
    let mut seen = QSEQ.load(Ordering::Acquire);
    while cores::RUN.load(Ordering::Acquire) {
        let req = QUEUE.lock().pop_front();
        let Some(req) = req else {
            let q = QSEQ.load(Ordering::Acquire);
            if q == seen {
                cores::wait_change(&QSEQ, q);
            }
            seen = QSEQ.load(Ordering::Acquire);
            continue;
        };
        cores::HOT.store(true, Ordering::Relaxed);
        match req {
            Req::Load { vol, path } => {
                cur = None; // free the old model first
                set(|s| s.model = None);
                match load(vol, &path) {
                    Ok(mut l) => {
                        activate_saved(&mut l);
                        let info = info(&l, &path);
                        post(Entry::new(Kind::Good, "local AI", vec![
                            format!("{} loaded: {:.2}B parameters, {}, {} MB", info.name, info.params as f64 / 1e9, info.quant, info.file_mb),
                            format!("{} layers, dim {}, context {} tokens (KV cache {} MB)", info.layers, info.dim, info.ctx, info.kv_mb),
                            format!("runs on {} AI cores; the UI core stays free. Ask with 'llm <question>'.", status().cores),
                            match &l.adapter {
                                Some((v, _)) => format!("learned knowledge: adapter v{} active", v),
                                None => "learned knowledge: none yet ('remember <fact>', then 'llm learn')".into(),
                            },
                        ]));
                        set(|s| s.model = Some(info));
                        cur = Some(l);
                    }
                    Err(e) => post(Entry::new(Kind::Error, "local AI", vec![format!("could not load {}: {}", path, e)])),
                }
            }
            Req::Unload => {
                cur = None;
                set(|s| s.model = None);
                cores::stop();
            }
            Req::Chat { msgs, think, max_tokens } => match cur.as_mut() {
                Some(l) => chat(&pool, l, &msgs, think, max_tokens),
                None => post(Entry::new(Kind::Warn, "local AI", vec!["no model loaded".into()])),
            },
            Req::Learn { auto } => match cur.as_mut() {
                Some(l) => learn_run(&pool, l, auto),
                None => post(Entry::new(Kind::Warn, "learning", vec!["load a model first ('llm load')".into()])),
            },
            Req::Rollback => match cur.as_mut() {
                Some(l) => rollback(l),
                None => post(Entry::new(Kind::Warn, "learning", vec!["load a model first ('llm load')".into()])),
            },
            Req::Raw { text, n } => match cur.as_mut() {
                Some(l) => raw(&pool, l, &text, n),
                None => post(Entry::new(Kind::Warn, "local AI", vec!["no model loaded".into()])),
            },
            Req::Bench => match cur.as_mut() {
                Some(l) => bench(&pool, l),
                None => post(Entry::new(Kind::Warn, "local AI", vec!["no model loaded".into()])),
            },
        }
        cores::HOT.store(false, Ordering::Relaxed);
        set(|s| {
            s.state = if cores::RUN.load(Ordering::Acquire) { "ready".into() } else { "off".into() };
            s.detail.clear();
        });
    }
    drop(cur);
    set(|s| {
        s.state = "off".into();
        s.model = None;
        s.cores = 0;
    });
}

fn info(l: &Loaded, path: &str) -> ModelInfo {
    let c = &l.m.cfg;
    ModelInfo {
        name: c.name.clone(),
        arch: c.arch.clone(),
        path: path.to_string(),
        params: l.m.params,
        quant: l.m.quant.clone(),
        file_mb: l.m.file_bytes as u64 >> 20,
        layers: c.n_layer,
        dim: c.dim,
        ctx: l.s.ctx,
        kv_mb: l.s.bytes() as u64 >> 20,
    }
}

fn load(vol: usize, path: &str) -> Result<Loaded, String> {
    let size = crate::fs::size(vol, path)?;
    let free = crate::mm::regions::PHYS.lock().largest();
    if size + (64 << 20) > free {
        return Err(format!("not enough contiguous memory ({} MB file, {} MB free)", size >> 20, free >> 20));
    }
    set(|s| {
        s.state = "loading".into();
        s.detail = path.to_string();
        s.load_done = 0;
        s.load_total = size;
    });
    let t0 = ms();
    let mut data = vec![0u8; size as usize];
    let chunk = 8 << 20;
    let mut off = 0usize;
    while off < data.len() {
        let end = (off + chunk).min(data.len());
        let n = crate::fs::read_range(vol, path, off as u64, &mut data[off..end])?;
        if n == 0 {
            return Err("unexpected end of file".into());
        }
        off += n;
        set(|s| s.load_done = off as u64);
    }
    let t_read = ms() - t0;
    let m = Model::load(data)?;
    let ctx = crate::sys::config::get("llm_ctx").and_then(|v| v.parse().ok()).unwrap_or(2048usize);
    let kv = m.kv_bytes_per_token() as u64 * ctx as u64;
    let free = crate::mm::regions::PHYS.lock().largest();
    if kv + (256 << 20) > free {
        return Err(format!("not enough memory for a {}-token KV cache ({} MB)", ctx, kv >> 20));
    }
    let s = m.session(ctx);
    let _ = &s;
    crate::info!("llm: loaded {} ({} MB) in {} ms (disk read {} ms, {} MB/s)", m.cfg.name, size >> 20, ms() - t0, t_read, if t_read > 0 { (size >> 20) * 1000 / t_read } else { 0 });
    Ok(Loaded { m, s, vol, adapter: None })
}

fn lines_of(text: &str, footer: Option<String>) -> Vec<String> {
    let mut v: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    if v.is_empty() {
        v.push("...".into());
    }
    if let Some(f) = footer {
        v.push(String::new());
        v.push(f);
    }
    v
}

fn chat(pool: &CorePool, l: &mut Loaded, msgs: &[Msg], think: bool, max_tokens: usize) {
    let title = format!("{} (local)", l.m.cfg.name);
    set(|s| {
        s.state = "busy".into();
        s.detail = "reading the prompt".into();
        s.requests += 1;
    });
    // the system prompt, plus verified facts relevant to the latest question
    let mut full = vec![Msg::new("system", SYSTEM)];
    full.extend_from_slice(msgs);
    if let Some(last) = full.last_mut() {
        let ctx = super::knowledge::context(&last.content);
        if !ctx.is_empty() {
            last.content = format!("{}\n{}", ctx, last.content);
        }
    }
    let prompt = chat::render(&l.m.tok, &full, think);
    let ids = l.m.tok.encode(&prompt, true);
    // reuse the KV cache for the shared prefix of the conversation
    let common = l.s.tokens.iter().zip(ids.iter()).take_while(|(a, b)| a == b).count().min(ids.len().saturating_sub(1));
    l.s.truncate(common);
    if ids.len() + 8 >= l.s.ctx {
        l.s.reset();
        reset();
        post(Entry::new(Kind::Warn, &title, vec![format!("the conversation no longer fits the {}-token context; starting over", l.s.ctx)]));
        return;
    }
    super::set_live(Some(Entry::new(Kind::Ai, &title, vec!["reading...".into()])));
    let t0 = ms();
    let ad = l.adapter.as_ref().map(|a| &a.1 as &dyn aios_engine::qwen3::Adapter);
    let mut logits = match l.m.forward_with(pool, &mut l.s, &ids[common..], false, ad) {
        Ok(v) => v,
        Err(e) => {
            super::set_live(None);
            post(Entry::new(Kind::Error, &title, vec![e]));
            return;
        }
    };
    let t_prompt = ms() - t0;
    let new_prompt = ids.len() - common;
    let mut smp = Sampler::new(if think { Params::thinking() } else { Params::chat() }, crate::arch::rdtsc());
    let mut out = Utf8Stream::default();
    let mut text = String::new();
    let mut n = 0;
    let t1 = ms();
    let mut last_ui = 0;
    set(|s| s.detail = "writing".into());
    let mut stopped = "";
    while n < max_tokens {
        if CANCEL.load(Ordering::Relaxed) || !cores::RUN.load(Ordering::Acquire) {
            stopped = " (stopped)";
            break;
        }
        let t = smp.sample(&mut logits, &l.s.tokens);
        if l.m.tok.eot.contains(&t) {
            // keep the end-of-turn token in the cache so the next turn
            // continues the same prefix
            let _ = l.m.forward_with(pool, &mut l.s, &[t], false, ad);
            break;
        }
        n += 1;
        text.push_str(&out.push(l.m.tok.piece(t)));
        if l.s.pos + 1 >= l.s.ctx {
            stopped = " (context full)";
            break;
        }
        logits = match l.m.forward_with(pool, &mut l.s, &[t], false, ad) {
            Ok(v) => v,
            Err(_) => break,
        };
        if ms() - last_ui > 80 {
            last_ui = ms();
            super::set_live(Some(Entry::new(Kind::Ai, &title, lines_of(&text, None))));
        }
    }
    let t_gen = (ms() - t1).max(1);
    let ptps = if t_prompt > 0 { new_prompt as f32 * 1000.0 / t_prompt as f32 } else { 0.0 };
    let gtps = n as f32 * 1000.0 / t_gen as f32;
    set(|s| {
        s.prompt_tps = ptps;
        s.gen_tps = gtps;
        s.tokens_out += n as u64;
    });
    // remember the answer without the thinking part
    let answer = match text.find("</think>") {
        Some(i) => text[i + 8..].trim().to_string(),
        None => text.trim().to_string(),
    };
    HISTORY.lock().push(Msg::new("assistant", &answer));
    super::set_live(None);
    let footer = format!(
        "{} tokens at {:.1} tok/s, prompt {} new tokens at {:.0} tok/s, {} cores{}{}",
        n, gtps, new_prompt, ptps, status().cores,
        l.adapter.as_ref().map(|a| format!(", learned v{}", a.0)).unwrap_or_default(),
        stopped
    );
    post(Entry::new(Kind::Ai, &title, lines_of(text.trim(), Some(footer))));
}

// ------------------------------------------------------------- learning

fn learn_set(f: impl FnOnce(&mut super::knowledge::LearnState)) {
    f(&mut super::knowledge::LEARN.lock());
}

fn stop_wanted() -> bool {
    PREEMPT.load(Ordering::Acquire) || !cores::RUN.load(Ordering::Acquire)
}

/// One learning run: self-generated practice questions for every verified
/// fact, base-model replay, a baseline evaluation, gated LoRA training.
fn learn_run(pool: &CorePool, l: &mut Loaded, auto: bool) {
    use super::knowledge::{self as kn, Version};
    use aios_engine::learn::{self, EvalSet, Example, LearnCfg, Progress, Verdict};
    use aios_engine::train::{encode_sample, Sample};
    PREEMPT.store(false, Ordering::Release);
    let model = l.m.cfg.name.clone();
    if kn::unlearned(&model).is_empty() {
        if !auto {
            post(Entry::new(Kind::Ai, "learning", vec!["nothing new to learn: every verified fact is already in the active adapter".into(), "teach it with 'remember <fact>'".into()]));
        }
        return;
    }
    let facts: Vec<_> = kn::facts().into_iter().filter(|f| f.verified).collect();
    let t0 = ms();
    learn_set(|s| {
        *s = Default::default();
        s.active = true;
        s.phase = "writing practice questions".into();
        s.facts = facts.len();
        s.started_ms = t0;
    });
    set(|s| {
        s.state = "busy".into();
        s.detail = "learning".into();
    });
    let finish = |verdict: String| {
        crate::info!("learn: {}", verdict);
        learn_set(|s| {
            s.active = false;
            s.phase = "done".into();
            s.verdict = verdict;
            s.finished_ms = ms();
        });
    };
    let ex = |l: &Loaded, q: &str, a: &str| {
        let (toks, mask) = encode_sample(&l.m, SYSTEM, &Sample { prompt: q.into(), response: a.into() });
        Example { toks, mask }
    };
    let mut new = Vec::new();
    let mut held = Vec::new();
    for (i, f) in facts.iter().enumerate() {
        if stop_wanted() {
            return finish("interrupted: you needed the AI; it will try again when the machine is idle".into());
        }
        let qs = learn::questions_for(pool, &l.m, &f.text, 3, 17 + i as u64);
        crate::info!("learn: fact {} -> {} questions", f.id, qs.len());
        let (tr, ev): (&[String], &String) = if qs.len() >= 2 { (&qs[..qs.len() - 1], &qs[qs.len() - 1]) } else { (&qs[..], &qs[0]) };
        for q in tr {
            new.push(ex(l, q, &f.text));
        }
        held.push(ex(l, ev, &f.text));
        learn_set(|s| s.samples = new.len());
    }
    learn_set(|s| s.phase = "recording what it already knows (replay)".into());
    let prompts: Vec<String> = GENERAL_PROMPTS.lines().filter_map(|q| q.strip_prefix("Q: ").map(String::from)).collect();
    let all = learn::replay_set(pool, &l.m, SYSTEM, &prompts, 48);
    if stop_wanted() {
        return finish("interrupted: you needed the AI; it will try again when the machine is idle".into());
    }
    let (replay, keep) = all.split_at(all.len() * 3 / 4);
    let text = l.m.tok.encode(GENERAL_TEXT, false);
    let eval = EvalSet { knowledge: held, retention: keep.to_vec(), text: text[..text.len().min(512)].to_vec(), ctx: 256 };
    learn_set(|s| s.phase = "measuring the base model".into());
    let base = learn::evaluate(pool, &l.m, None, &eval);
    let cfg = LearnCfg { steps: (new.len() * 4).clamp(20, 120), lr: 1e-4, rank: 8, replay_per_new: 2, eval_every: 10, ..LearnCfg::default() };
    learn_set(|s| {
        s.base = Some((base.knowledge, base.retention, base.ppl));
        s.budget = (base.ppl * (1.0 + cfg.max_ppl_increase), base.retention + cfg.max_retention_increase);
        s.phase = "training".into();
        s.total = cfg.steps;
    });
    let (set, verdict, _) = learn::learn(pool, &l.m, &new, replay, &eval, &base, &cfg, &mut |p| {
        match p {
            Progress::Step { step, loss, replay_loss, .. } => learn_set(|s| {
                s.step = step;
                s.losses.push(loss);
                s.replay_losses.push(replay_loss);
                s.phase = "training".into();
            }),
            Progress::Eval { step, report, within } => learn_set(|s| {
                s.evals.push((step, report.knowledge, report.retention, report.ppl, within));
                s.phase = "evaluating".into();
            }),
        }
        !stop_wanted()
    });
    let minutes = (ms() - t0) as f32 / 60_000.0;
    let mut vs = kn::versions();
    let next = vs.iter().map(|v| v.v).max().unwrap_or(0) + 1;
    let ids: Vec<u32> = facts.iter().map(|f| f.id).collect();
    match verdict {
        Verdict::Accepted { step, report } => {
            let set = set.unwrap();
            let bytes = set.to_gguf(&l.m.cfg.arch, &format!("aios-learned-v{}", next));
            if let Err(e) = kn::write_file(l.vol, &kn::adapter_path(next), &bytes) {
                post(Entry::new(Kind::Error, "learning", vec![format!("could not save the adapter: {}", e)]));
                return finish(format!("failed to save: {}", e));
            }
            for v in vs.iter_mut().filter(|v| v.model == model && v.status == "active") {
                v.status = "kept".into();
            }
            vs.push(Version { v: next, status: "active".into(), model: model.clone(), facts: ids, step, knowledge: (base.knowledge, report.knowledge), retention: (base.retention, report.retention), ppl: (base.ppl, report.ppl), minutes, note: String::new() });
            let _ = kn::save_versions(vs);
            l.adapter = Some((next, set));
            let msg = format!("learned {} facts as v{} (checkpoint from step {})", facts.len(), next, step);
            post(Entry::new(Kind::Good, "learning", vec![
                msg.clone(),
                format!("held-out questions: {:.2} -> {:.2} nats/token (lower is better)", base.knowledge, report.knowledge),
                format!("general ability kept: retention {:.2} -> {:.2}, perplexity {:.1} -> {:.1}", base.retention, report.retention, base.ppl, report.ppl),
                format!("{:.1} minutes on the AI cores; 'llm rollback' undoes it", minutes),
            ]));
            *AUTO_TRIED.lock() = Vec::new();
            finish(msg);
        }
        Verdict::Rejected { reason, best } => {
            let r = best.unwrap_or(base);
            vs.push(Version { v: next, status: "rejected".into(), model, facts: ids, step: 0, knowledge: (base.knowledge, r.knowledge), retention: (base.retention, r.retention), ppl: (base.ppl, r.ppl), minutes, note: reason.clone() });
            let _ = kn::save_versions(vs);
            post(Entry::new(Kind::Warn, "learning", vec![format!("attempt v{} rejected: {}", next, reason), "nothing was changed; the previous knowledge stays active".into()]));
            finish(format!("v{} rejected: {}", next, reason));
        }
        Verdict::Cancelled => finish("interrupted: you needed the AI; it will try again when the machine is idle".into()),
    }
}

fn rollback(l: &mut Loaded) {
    use super::knowledge as kn;
    let model = l.m.cfg.name.clone();
    let mut vs = kn::versions();
    let Some(i) = vs.iter().rposition(|v| v.model == model && v.status == "active") else {
        return post(Entry::new(Kind::Warn, "learning", vec!["no learned version is active".into()]));
    };
    vs[i].status = "rolled-back".into();
    let from = vs[i].v;
    l.adapter = None;
    let mut to = None;
    if let Some(j) = vs[..i].iter().rposition(|v| v.model == model && v.status == "kept") {
        if let Ok(set) = crate::fs::read(l.vol, &kn::adapter_path(vs[j].v)).map_err(String::from).and_then(|b| aios_engine::train::LoraSet::from_gguf(&l.m, &b)) {
            vs[j].status = "active".into();
            to = Some(vs[j].v);
            l.adapter = Some((vs[j].v, set));
        }
    }
    let _ = kn::save_versions(vs);
    l.s.reset();
    post(Entry::new(Kind::Good, "learning", vec![format!(
        "rolled back v{}; {}",
        from,
        match to {
            Some(v) => format!("v{} is active again", v),
            None => "the model is back to its original weights".into(),
        }
    )]));
}

fn raw(pool: &CorePool, l: &mut Loaded, text: &str, n: usize) {
    set(|s| {
        s.state = "busy".into();
        s.detail = "completion".into();
    });
    let mut s = l.m.session(n + 512);
    let ids = l.m.tok.encode(text, true);
    let t0 = ms();
    let mut toks = Vec::new();
    match l.m.forward(pool, &mut s, &ids, false) {
        Ok(mut lg) => {
            for _ in 0..n {
                let t = aios_engine::sampler::argmax(&lg);
                toks.push(t);
                match l.m.forward(pool, &mut s, &[t], false) {
                    Ok(v) => lg = v,
                    Err(_) => break,
                }
            }
        }
        Err(e) => return post(Entry::new(Kind::Error, "local AI", vec![e])),
    }
    let dt = ms() - t0;
    crate::info!("llm: raw prompt {:?} -> tokens {:?} ({} ms, {})", ids, toks, dt, aios_engine::cpu::describe());
    post(Entry::new(Kind::Ai, "local AI (greedy)", vec![format!("{}{}", text, l.m.tok.decode(&toks)), format!("{} tokens in {} ms", toks.len(), dt)]));
}

fn bench(pool: &CorePool, l: &mut Loaded) {
    set(|s| {
        s.state = "busy".into();
        s.detail = "benchmark".into();
    });
    let saved = core::mem::replace(&mut l.s, l.m.session(256 + 64 + 8));
    let toks: Vec<u32> = (0..256u32).map(|i| (1000 + i * 7) % l.m.cfg.vocab as u32).collect();
    let t0 = ms();
    let _ = l.m.forward(pool, &mut l.s, &toks, false);
    let pp = 256.0 * 1000.0 / (ms() - t0).max(1) as f32;
    let mut tok = 1000u32;
    let t1 = ms();
    for _ in 0..64 {
        if let Ok(lg) = l.m.forward(pool, &mut l.s, &[tok], false) {
            tok = aios_engine::sampler::argmax(&lg);
        }
    }
    let tg = 64.0 * 1000.0 / (ms() - t1).max(1) as f32;
    l.s = saved;
    let bw = l.m.bytes_per_token() as f32 * tg / 1e9;
    post(Entry::new(Kind::Good, "local AI benchmark", vec![
        format!("{}: prompt processing {:.1} tok/s (256 tokens), generation {:.2} tok/s (64 tokens)", l.m.cfg.name, pp, tg),
        format!("{} AI cores, {}, weights streamed at {:.1} GB/s during generation", status().cores, aios_engine::cpu::describe(), bw),
    ]));
}

// ------------------------------------------------------------------ shell

pub fn describe() -> Vec<String> {
    let s = status();
    let mut v = Vec::new();
    match &s.model {
        Some(m) => {
            v.push(format!("{} ({}, {:.2}B params, {}, {} MB) on {} AI cores", m.name, m.arch, m.params as f64 / 1e9, m.quant, m.file_mb, s.cores));
            v.push(format!("context {} tokens, KV cache {} MB, file {}", m.ctx, m.kv_mb, m.path));
        }
        None => v.push(format!("no model loaded (state: {})", s.state)),
    }
    if s.state == "loading" && s.load_total > 0 {
        v.push(format!("loading {}: {} / {} MB", s.detail, s.load_done >> 20, s.load_total >> 20));
    } else if !s.detail.is_empty() {
        v.push(format!("{}: {}", s.state, s.detail));
    }
    if s.requests > 0 {
        v.push(format!("last request: prompt {:.0} tok/s, generation {:.1} tok/s; {} tokens generated in total", s.prompt_tps, s.gen_tps, s.tokens_out));
    }
    let found = find_models();
    if found.is_empty() {
        v.push("no models in /aios/models yet (tools/aios put <file.gguf> /aios/models/)".into());
    } else {
        for (vol, p, mb) in found.iter().take(6) {
            v.push(format!("  {}:{} ({} MB)", vol, p, mb));
        }
    }
    v.push("commands: llm load [path], llm <question>, llm think <question>, llm stop, llm reset, llm bench, llm unload".into());
    v
}
