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

pub enum Req {
    Load { vol: usize, path: String },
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
    QUEUE.lock().push_back(r);
    QSEQ.fetch_add(1, Ordering::AcqRel);
    Ok(())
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
        if h.is_empty() {
            h.push(Msg::new("system", "You are the built-in assistant of AI-OS, an operating system written from scratch in Rust. You run locally on this machine's CPU. Answer concisely."));
        }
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
                    Ok(l) => {
                        let info = info(&l, &path);
                        post(Entry::new(Kind::Good, "local AI", vec![
                            format!("{} loaded: {:.2}B parameters, {}, {} MB", info.name, info.params as f64 / 1e9, info.quant, info.file_mb),
                            format!("{} layers, dim {}, context {} tokens (KV cache {} MB)", info.layers, info.dim, info.ctx, info.kv_mb),
                            format!("runs on {} AI cores; the UI core stays free. Ask with 'llm <question>'.", status().cores),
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
    crate::info!("llm: loaded {} ({} MB) in {} ms (disk read {} ms, {} MB/s)", m.cfg.name, size >> 20, ms() - t0, t_read, if t_read > 0 { (size >> 20) * 1000 / t_read } else { 0 });
    Ok(Loaded { m, s })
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
    let prompt = chat::render(&l.m.tok, msgs, think);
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
    let mut logits = match l.m.forward(pool, &mut l.s, &ids[common..], false) {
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
            let _ = l.m.forward(pool, &mut l.s, &[t], false);
            break;
        }
        n += 1;
        text.push_str(&out.push(l.m.tok.piece(t)));
        if l.s.pos + 1 >= l.s.ctx {
            stopped = " (context full)";
            break;
        }
        logits = match l.m.forward(pool, &mut l.s, &[t], false) {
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
    let footer = format!("{} tokens at {:.1} tok/s, prompt {} new tokens at {:.0} tok/s, {} cores{}", n, gtps, new_prompt, ptps, status().cores, stopped);
    post(Entry::new(Kind::Ai, &title, lines_of(text.trim(), Some(footer))));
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
