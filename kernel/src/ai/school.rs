//! The learning job: the local AI learns an imported training package in
//! the background, over as many sessions as it takes.
//!
//! * It runs on the AI cores whenever they have nothing else to do, one
//!   small unit of work at a time (one example encoded, one evaluation
//!   item, one training step), so a question to the AI is answered after at
//!   most the current unit; a training step in progress is abandoned at
//!   once (`Abortable` pool) and repeated later.
//! * While the machine is in use the service core stays with the pages; the
//!   AI cores keep learning (the UI core is never used).
//! * Every `learn_ckpt_min` minutes (and when paused or finished) the
//!   adapter, its optimizer state and the progress are saved, so a reboot or
//!   power cut costs at most that much work; after boot it continues.
//! * What to learn: every chapter is measured first; chapters whose
//!   validation loss is above average are picked more often; a chapter is
//!   finished when a full pass is done and its validation loss stopped
//!   improving (at most `MAX_PASSES` passes).
//! * Safety: replay of the model's own answers to general prompts is mixed
//!   in, and every evaluation round checks retention (general perplexity and
//!   the held-out replay answers) against a budget. An improvement inside the
//!   budget becomes a new version that the chat uses at once (and that
//!   `llm rollback` undoes); a round outside the budget twice in a row
//!   returns to the best weights with half the learning rate.

use super::cores::CorePool;
use super::knowledge::{self as kn, Version};
use super::packages::{self, Package, Split};
use crate::sys::sync::IrqLock;
use aios_engine::learn::{self, Example};
use aios_engine::pool::Abortable;
use aios_engine::qwen3::Model;
use aios_engine::train::{encode_chat, LoraCfg, LoraSet, Prefix};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

const MAX_PASSES: u32 = 2;
const MAX_TOKENS: usize = 768;
/// validation examples per chapter used in each evaluation round
const VAL_PER_CHAPTER: usize = 6;
const LR: f32 = 5e-5;
const WARMUP: usize = 20;
const REPLAY_EVERY: usize = 3;
/// Every 4th step also practises one of the facts (the user's, confirmed
/// ones, and those taken from looked-up articles), so they are learned
/// while a package runs.
const FACT_EVERY: usize = 4;
/// Every 3rd step also practises a tool conversation (OS skills), so a
/// package does not wear tool use away (the 2026-12-10 audit: 94% -> 62%).
const TOOLS_EVERY: usize = 3;

/// A verified fact being learned: practice questions answered by the fact.
struct FactTrain {
    id: u32,
    exs: Vec<Example>,
    trained: usize,
}

/// Counts saves (for waiting on one before a reboot).
pub static SAVES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Set by the UI (Learning Center, `learn pause`): the job waits.
pub static PAUSED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Default)]
pub struct ChapterView {
    pub name: String,
    pub trained: usize,
    pub total: usize,
    pub pass: u32,
    pub base: f32,
    pub now: f32,
    pub finished: bool,
}

/// What the Learning Center shows.
#[derive(Clone, Default)]
pub struct View {
    pub id: String,
    pub title: String,
    /// learning, paused, waiting, done, failed ("" = no package)
    pub state: String,
    pub reason: String,
    pub phase: String,
    pub step: usize,
    pub examples_done: usize,
    pub examples_total: usize,
    pub tokens: u64,
    pub train_ms: u64,
    pub tok_s: f32,
    pub eta_h: f32,
    pub chapters: Vec<ChapterView>,
    /// (step, mean validation loss, within the retention budget)
    pub scores: Vec<(usize, f32, bool)>,
    pub base_score: f32,
    pub best_score: f32,
    pub retention: (f32, f32, f32),
    pub ppl: (f32, f32, f32),
    pub final_eval: Option<(f32, f32)>,
    pub losses: Vec<f32>,
    pub saved_ago_min: Option<u64>,
    pub published: Vec<u32>,
    pub notes: Vec<String>,
}

pub static VIEW: IrqLock<View> = IrqLock::new(View {
    id: String::new(),
    title: String::new(),
    state: String::new(),
    reason: String::new(),
    phase: String::new(),
    step: 0,
    examples_done: 0,
    examples_total: 0,
    tokens: 0,
    train_ms: 0,
    tok_s: 0.0,
    eta_h: 0.0,
    chapters: Vec::new(),
    scores: Vec::new(),
    base_score: 0.0,
    best_score: 0.0,
    retention: (0.0, 0.0, 0.0),
    ppl: (0.0, 0.0, 0.0),
    final_eval: None,
    losses: Vec::new(),
    saved_ago_min: None,
    published: Vec::new(),
    notes: Vec::new(),
});

pub fn view() -> View {
    VIEW.lock().clone()
}

/// Nanoseconds from the TSC, for the engine's phase timers.
fn prof_ns() -> u64 {
    let hz = crate::time::tsc_hz().max(1);
    (crate::arch::rdtsc() as u128 * 1_000_000_000 / hz as u128) as u64
}

fn ms() -> u64 {
    crate::time::uptime_ms()
}

/// xorshift64*: deterministic, saved with the progress
fn rnd(s: &mut u64) -> u64 {
    *s ^= *s >> 12;
    *s ^= *s << 25;
    *s ^= *s >> 27;
    s.wrapping_mul(0x2545F4914F6CDD1D)
}

/// Progress that survives reboots (job.json).
#[derive(Clone, Default)]
struct Progress {
    model: String,
    status: String,
    step: usize,
    rng: u64,
    tokens: u64,
    train_ms: u64,
    lr_scale: f32,
    /// per chapter: position in this pass's order, pass number, finished
    cursor: Vec<usize>,
    pass: Vec<u32>,
    finished: Vec<bool>,
    /// per chapter validation loss: at the start, latest, best
    base: Vec<f32>,
    now: Vec<f32>,
    best_ch: Vec<f32>,
    /// rounds since the chapter last improved
    stale: Vec<u32>,
    base_score: f32,
    best_score: f32,
    base_ret: f32,
    base_ppl: f32,
    base_final: f32,
    last_ret: f32,
    last_ppl: f32,
    final_now: f32,
    over_budget: u32,
    best_version: u32,
    published: Vec<u32>,
    scores: Vec<(usize, f32, bool)>,
    /// the replay set exists (replay.jsonl)
    replay_ready: bool,
    baseline_done: bool,
    state_step: u64,
}

fn fl(v: &[f32]) -> String {
    v.iter().map(|x| if x.is_finite() { format!("{:.4}", x) } else { "null".into() }).collect::<Vec<_>>().join(",")
}

impl Progress {
    fn to_json(&self) -> String {
        use crate::sys::model::esc;
        let us = |v: &[usize]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
        let u32s = |v: &[u32]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
        format!(
            "{{\"model\":{},\"status\":{},\"step\":{},\"rng\":\"{}\",\"tokens\":{},\"train_ms\":{},\"lr_scale\":{},\"cursor\":[{}],\"pass\":[{}],\"finished\":[{}],\"base\":[{}],\"now\":[{}],\"best_ch\":[{}],\"stale\":[{}],\"base_score\":{},\"best_score\":{},\"base_ret\":{},\"base_ppl\":{},\"base_final\":{},\"last_ret\":{},\"last_ppl\":{},\"final_now\":{},\"over_budget\":{},\"best_version\":{},\"published\":[{}],\"scores\":[{}],\"replay_ready\":{},\"baseline_done\":{},\"state_step\":{}}}",
            esc(&self.model), esc(&self.status), self.step, self.rng, self.tokens, self.train_ms, self.lr_scale,
            us(&self.cursor), u32s(&self.pass), self.finished.iter().map(|b| if *b { "true" } else { "false" }).collect::<Vec<_>>().join(","),
            fl(&self.base), fl(&self.now), fl(&self.best_ch), u32s(&self.stale),
            fl(&[self.base_score]), fl(&[self.best_score]), fl(&[self.base_ret]), fl(&[self.base_ppl]), fl(&[self.base_final]), fl(&[self.last_ret]), fl(&[self.last_ppl]), fl(&[self.final_now]),
            self.over_budget, self.best_version, u32s(&self.published),
            self.scores.iter().map(|(s, v, w)| format!("[{},{},{}]", s, fl(&[*v]), w)).collect::<Vec<_>>().join(","),
            self.replay_ready, self.baseline_done, self.state_step
        )
    }

    fn from_json(t: &str) -> Option<Progress> {
        let j = crate::sys::json::parse(t).ok()?;
        let n = |k: &str| j.get(k).and_then(|v| v.num()).unwrap_or(0.0);
        let f = |k: &str| j.get(k).and_then(|v| v.num()).map(|x| x as f32).unwrap_or(f32::INFINITY);
        let fa = |k: &str| j.get(k).map(|v| v.arr().iter().map(|x| x.num().map(|y| y as f32).unwrap_or(f32::INFINITY)).collect()).unwrap_or_default();
        let ua = |k: &str| j.get(k).map(|v| v.arr().iter().map(|x| x.num().unwrap_or(0.0) as usize).collect()).unwrap_or_default();
        let ba = |k: &str| j.get(k).map(|v| v.arr().iter().map(|x| matches!(x.v, crate::sys::json::Value::Bool(true))).collect()).unwrap_or_default();
        let b = |k: &str| j.get(k).map(|x| matches!(x.v, crate::sys::json::Value::Bool(true))).unwrap_or(false);
        Some(Progress {
            model: j.get("model")?.str()?.into(),
            status: j.get("status").and_then(|v| v.str()).unwrap_or("").into(),
            step: n("step") as usize,
            rng: j.get("rng").and_then(|v| v.str()).and_then(|s| s.parse().ok()).unwrap_or(1),
            tokens: n("tokens") as u64,
            train_ms: n("train_ms") as u64,
            lr_scale: n("lr_scale") as f32,
            cursor: ua("cursor"),
            pass: ua("pass").into_iter().map(|x| x as u32).collect(),
            finished: ba("finished"),
            base: fa("base"),
            now: fa("now"),
            best_ch: fa("best_ch"),
            stale: ua("stale").into_iter().map(|x| x as u32).collect(),
            base_score: f("base_score"),
            best_score: f("best_score"),
            base_ret: f("base_ret"),
            base_ppl: f("base_ppl"),
            base_final: f("base_final"),
            last_ret: f("last_ret"),
            last_ppl: f("last_ppl"),
            final_now: f("final_now"),
            over_budget: n("over_budget") as u32,
            best_version: n("best_version") as u32,
            published: ua("published").into_iter().map(|x| x as u32).collect(),
            scores: j.get("scores").map(|v| v.arr().iter().filter_map(|x| Some((x.arr().first()?.num()? as usize, x.arr().get(1)?.num().unwrap_or(f64::INFINITY) as f32, matches!(x.arr().get(2)?.v, crate::sys::json::Value::Bool(true))))).collect()).unwrap_or_default(),
            replay_ready: b("replay_ready"),
            baseline_done: b("baseline_done"),
            state_step: n("state_step") as u64,
        })
    }
}

enum EvalKind {
    Val(u16),
    Final,
    Retention,
}

/// An evaluation round in progress (one item per tick).
struct Round {
    items: Vec<(EvalKind, usize)>,
    pos: usize,
    sums: Vec<(f32, usize)>,
    fin: (f32, usize),
    ret: (f32, usize),
    baseline: bool,
    with_final: bool,
}

/// The job in memory (owned by the AI leader).
pub struct Job {
    vol: usize,
    pkg: Package,
    prog: Progress,
    /// encoded conversations (None = too long or not encoded yet)
    exs: Vec<Option<Example>>,
    encoded: usize,
    /// per chapter: training example indices; validation subset
    train: Vec<Vec<usize>>,
    val: Vec<Vec<usize>>,
    fin: Vec<usize>,
    replay_q: Vec<String>,
    replay: Vec<Example>,
    held: Vec<Example>,
    replay_ans: Vec<String>,
    text: Vec<u32>,
    set: Option<LoraSet>,
    px: Option<Prefix>,
    ready: bool,
    round: Option<Round>,
    last_save: u64,
    opened: u64,
    losses: Vec<f32>,
    facts: Vec<FactTrain>,
    facts_seen: u64,
    /// the last 30 steps: (ms, tokens), for the current speed
    recent: Vec<(u64, usize)>,
    /// training time when the last evaluation round started
    eval_mark: u64,
    /// tool-use practice (`aios_engine::exam::practice`), encoded on first use
    tools: Vec<Example>,
}

/// The pieces of the loaded model the job uses.
pub struct Ctx<'a> {
    pub pool: &'a CorePool,
    pub m: &'a Model,
    pub adapter: &'a mut Option<(u32, LoraSet)>,
    /// the system prompt's KV cache: bytes, key, tokens (None: the model
    /// has none, e.g. its context is too small; training then uses the
    /// conversation alone)
    pub prefix: Option<&'a (Vec<u8>, u64, usize)>,
}

fn job_path(id: &str, f: &str) -> String {
    format!("{}/{}", packages::dir(id), f)
}

/// The files of a job that belong to one model: its progress, its adapter
/// and optimizer state, and its own answers kept for replay.
const MODEL_FILES: [&str; 3] = ["job.json", "state.bin", "replay.jsonl"];

fn model_slug(model: &str) -> String {
    let s: String = model.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    s.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-").chars().take(48).collect()
}

/// A job's progress is per model: when the model changes, the previous
/// model's files are set aside under its name (`job@<model>.json`, ...)
/// and the new model's are brought back if it learned this package
/// before, so switching models (and back) never loses learning. A model
/// without saved files starts the package from the beginning: that is
/// how a new model relearns what Juku learned before.
fn switch_model(vol: usize, id: &str, model: &str) {
    let prev = crate::fs::read(vol, &job_path(id, "job.json")).ok().and_then(|b| Progress::from_json(&String::from_utf8_lossy(&b))).map(|p| p.model);
    if prev.as_deref() == Some(model) {
        return;
    }
    let keyed = |m: &str, f: &str| {
        let (stem, ext) = f.split_once('.').unwrap_or((f, ""));
        job_path(id, &format!("{}@{}.{}", stem, model_slug(m), ext))
    };
    // the files there belong to another model: set them aside under its name
    if let Some(prev) = prev.as_deref().filter(|p| !p.is_empty()) {
        for f in MODEL_FILES {
            let from = job_path(id, f);
            if crate::fs::size(vol, &from).is_ok() {
                let to = keyed(prev, f);
                let _ = crate::fs::delete(vol, &to);
                if let Err(e) = crate::fs::rename(vol, &from, &to) {
                    crate::warn!("learn: could not set aside {} of {}: {}", f, prev, e);
                }
            }
        }
    }
    // this model learned the package before (even if the last model never
    // saved anything): bring its files back
    let mut back = 0;
    for f in MODEL_FILES {
        let k = keyed(model, f);
        if crate::fs::size(vol, &k).is_ok() {
            let _ = crate::fs::delete(vol, &job_path(id, f));
            if crate::fs::rename(vol, &k, &job_path(id, f)).is_ok() {
                back += 1;
            }
        }
    }
    if back > 0 {
        crate::info!("learn: package {}: model is {}; its earlier progress with this model is back", id, model);
    } else if let Some(prev) = prev.filter(|p| !p.is_empty()) {
        crate::info!("learn: package {}: model changed from {} to {}; it starts the package from the beginning (the earlier model's progress is kept aside)", id, prev, model);
    }
}

/// The package to learn: /aios/learn/active names it.
pub fn active_id(vol: usize) -> Option<String> {
    crate::fs::read(vol, &format!("{}/active", packages::ROOT)).ok().map(|b| String::from_utf8_lossy(&b).trim().to_string()).filter(|s| !s.is_empty())
}

pub fn set_active(vol: usize, id: &str) -> Result<(), String> {
    // a package chosen again is no longer retired
    let _ = crate::fs::delete(vol, &job_path(id, "retired.txt"));
    kn::write_file(vol, &format!("{}/active", packages::ROOT), id.as_bytes())
}

/// Stop learning package `id` for good: no package is active after this,
/// and its directory records why (retired.txt). Progress stays.
pub fn retire(vol: usize, id: &str, why: &str) -> Result<(), String> {
    kn::write_file(vol, &job_path(id, "retired.txt"), why.as_bytes())?;
    {
        let mut v = VIEW.lock();
        v.state.clear();
        v.phase.clear();
        v.reason.clear();
        v.chapters.clear();
    }
    kn::write_file(vol, &format!("{}/active", packages::ROOT), b"")
}

pub fn retired(vol: usize, id: &str) -> Option<String> {
    crate::fs::read(vol, &job_path(id, "retired.txt")).ok().map(|b| String::from_utf8_lossy(&b).trim().to_string())
}

fn stop_wanted() -> bool {
    super::local::ai_wanted() || PAUSED.load(Ordering::Acquire) || !super::cores::RUN.load(Ordering::Acquire)
}

impl Job {
    /// Open the active package's job for `model` (resuming saved progress).
    pub fn open(vol: usize, model: &str) -> Result<Option<Job>, String> {
        let Some(id) = active_id(vol) else { return Ok(None) };
        let pkg = packages::load(vol, &id)?;
        let nch = pkg.chapters.len();
        switch_model(vol, &id, model);
        let mut prog = crate::fs::read(vol, &job_path(&id, "job.json")).ok().and_then(|b| Progress::from_json(&String::from_utf8_lossy(&b))).filter(|p| p.model == model && p.cursor.len() == nch).unwrap_or_default();
        if prog.model.is_empty() {
            prog = Progress {
                model: model.into(),
                status: "learning".into(),
                rng: 0x9E37_79B9_7F4A_7C15 ^ pkg.convs.len() as u64,
                lr_scale: 1.0,
                cursor: alloc::vec![0; nch],
                pass: alloc::vec![0; nch],
                finished: alloc::vec![false; nch],
                base: alloc::vec![f32::INFINITY; nch],
                now: alloc::vec![f32::INFINITY; nch],
                best_ch: alloc::vec![f32::INFINITY; nch],
                stale: alloc::vec![0; nch],
                base_score: f32::INFINITY,
                best_score: f32::INFINITY,
                ..Default::default()
            };
        }
        if prog.status == "done" {
            PAUSED.store(false, Ordering::Release);
        }
        let mut train = alloc::vec![Vec::new(); nch];
        let mut val = alloc::vec![Vec::new(); nch];
        let mut fin = Vec::new();
        for (i, c) in pkg.convs.iter().enumerate() {
            match c.split {
                Split::Train => train[c.chapter as usize].push(i),
                Split::Val => {
                    if val[c.chapter as usize].len() < VAL_PER_CHAPTER {
                        val[c.chapter as usize].push(i)
                    }
                }
                Split::Final => fin.push(i),
            }
        }
        let n = pkg.convs.len();
        let replay_q: Vec<String> = include_str!("../../../engine/data/general_prompts.txt").lines().filter_map(|q| q.strip_prefix("Q: ").map(String::from)).collect();
        let j = Job { vol, pkg, prog, exs: (0..n).map(|_| None).collect(), encoded: 0, train, val, fin, replay_q, replay: Vec::new(), held: Vec::new(), replay_ans: Vec::new(), text: Vec::new(), set: None, px: None, ready: false, round: None, last_save: ms(), opened: ms(), losses: Vec::new(), facts: Vec::new(), facts_seen: 0, recent: Vec::new(), eval_mark: u64::MAX, tools: Vec::new() };
        crate::info!("learn: package {} for {}: {} conversations, step {}", j.pkg.id, model, n, j.prog.step);
        Ok(Some(j))
    }

    pub fn id(&self) -> &str {
        &self.pkg.id
    }

    pub fn done(&self) -> bool {
        self.prog.status == "done"
    }

    /// Order of chapter `c` in pass `p` (deterministic shuffle).
    fn order(&self, c: usize) -> Vec<usize> {
        let mut v = self.train[c].clone();
        let mut s = 0x2545_F491_4F6C_DD1D ^ ((c as u64) << 32) ^ self.prog.pass[c] as u64 ^ self.pkg.convs.len() as u64;
        for i in (1..v.len()).rev() {
            let k = (rnd(&mut s) % (i as u64 + 1)) as usize;
            v.swap(i, k);
        }
        v
    }

    fn publish_view(&self, state: &str, reason: &str, phase: &str) {
        let p = &self.prog;
        let total: usize = self.train.iter().map(|t| t.len()).sum();
        let done: usize = (0..self.train.len()).map(|c| if p.finished[c] { self.train[c].len() } else { (p.pass[c] as usize * self.train[c].len() + p.cursor[c]).min(self.train[c].len() * MAX_PASSES as usize) }).sum();
        // the current speed (last 30 steps); the average since the start
        // would hide every speed-up
        let (rms, rtok) = self.recent.iter().fold((0u64, 0usize), |a, r| (a.0 + r.0, a.1 + r.1));
        let tok_s = if self.recent.len() >= 5 && rms > 0 {
            rtok as f32 * 1000.0 / rms as f32
        } else if p.train_ms > 0 {
            p.tokens as f32 * 1000.0 / p.train_ms as f32
        } else {
            0.0
        };
        let remaining: usize = (0..self.train.len()).filter(|&c| !p.finished[c]).map(|c| self.train[c].len().saturating_sub(if p.pass[c] == 0 { p.cursor[c] } else { self.train[c].len() })).sum();
        let ms_per_ex = if self.recent.len() >= 5 {
            rms as f32 / self.recent.len() as f32
        } else if p.step > 0 {
            p.train_ms as f32 / p.step as f32
        } else {
            0.0
        };
        let mut v = VIEW.lock();
        v.id = self.pkg.id.clone();
        v.title = self.pkg.title.clone();
        v.state = state.into();
        v.reason = reason.into();
        v.phase = phase.into();
        v.step = p.step;
        v.examples_done = done;
        v.examples_total = total;
        v.tokens = p.tokens;
        v.train_ms = p.train_ms;
        v.tok_s = tok_s;
        v.eta_h = remaining as f32 * ms_per_ex / 3_600_000.0;
        v.chapters = (0..self.train.len()).map(|c| ChapterView { name: self.pkg.chapters[c].clone(), trained: if p.pass[c] > 0 { self.train[c].len() } else { p.cursor[c] }, total: self.train[c].len(), pass: p.pass[c], base: p.base[c], now: p.now[c], finished: p.finished[c] }).collect();
        v.scores = p.scores.clone();
        v.base_score = p.base_score;
        v.best_score = p.best_score;
        v.retention = (p.base_ret, p.last_ret, p.base_ret + 0.10);
        v.ppl = (p.base_ppl, p.last_ppl, p.base_ppl * 1.05);
        v.final_eval = if p.status == "done" && p.final_now.is_finite() { Some((p.base_final, p.final_now)) } else { None };
        v.losses = self.losses.clone();
        v.saved_ago_min = Some((ms() - self.last_save) / 60_000);
        v.published = p.published.clone();
        v.notes = self.pkg.notes.clone();
    }

    pub fn show_waiting(&self, reason: &str) {
        let st = if self.done() { "done" } else if PAUSED.load(Ordering::Acquire) { "paused" } else { "waiting" };
        self.publish_view(st, if self.done() { "" } else { reason }, "");
    }

    fn save(&mut self, cx: &Ctx) {
        let t0 = ms();
        if let Some(set) = &self.set {
            let bytes = set.save_state();
            self.prog.state_step = set.step;
            if let Err(e) = kn::write_file(self.vol, &job_path(&self.pkg.id, "state.bin"), &bytes) {
                crate::warn!("learn: could not save the training state: {}", e);
                return;
            }
        }
        let _ = kn::write_file(self.vol, &job_path(&self.pkg.id, "job.json"), self.prog.to_json().as_bytes());
        self.last_save = ms();
        VIEW.lock().saved_ago_min = Some(0);
        SAVES.fetch_add(1, Ordering::AcqRel);
        let _ = cx;
        crate::info!("learn: saved at step {} ({} ms)", self.prog.step, ms() - t0);
    }

    /// Save now (pause, shutdown) if anything changed since the last save.
    pub fn checkpoint(&mut self, cx: &Ctx) {
        if self.set.is_some() && self.prog.state_step != self.set.as_ref().map(|s| s.step).unwrap_or(0) {
            self.save(cx);
        } else {
            // nothing new: still tell a waiting reboot that it may go on
            SAVES.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// One unit of work. Returns false when there is nothing to do.
    pub fn tick(&mut self, cx: &mut Ctx) -> bool {
        if self.done() {
            self.publish_view("done", "", "finished");
            return false;
        }
        if PAUSED.load(Ordering::Acquire) {
            self.checkpoint(cx);
            self.publish_view("paused", "paused by you", "");
            return false;
        }
        if let Some(t) = crate::sys::telemetry::last().temp_c {
            if t >= 90 {
                self.publish_view("waiting", &format!("the CPU is at {} °C; continues below 90 °C", t), "");
                return false;
            }
        }
        // 1. encode the conversations (a few hundred per tick)
        if self.encoded < self.exs.len() {
            let end = (self.encoded + 200).min(self.exs.len());
            for i in self.encoded..end {
                let (toks, mask) = encode_chat(cx.m, &self.pkg.convs[i].msgs);
                if toks.len() <= MAX_TOKENS && mask.iter().any(|&b| b) {
                    self.exs[i] = Some(Example { toks, mask });
                }
            }
            self.encoded = end;
            self.publish_view("learning", "", &format!("reading the package ({} / {})", self.encoded, self.exs.len()));
            if self.encoded == self.exs.len() {
                crate::info!("learn: {} conversations encoded in {} ms", self.exs.len(), ms() - self.opened);
                let long = self.exs.iter().filter(|e| e.is_none()).count();
                if long > 0 {
                    self.pkg.notes.push(format!("{} conversations longer than {} tokens are skipped", long, MAX_TOKENS));
                }
                for t in self.train.iter_mut().chain(self.val.iter_mut()) {
                    t.retain(|&i| self.exs[i].is_some());
                }
                self.fin.retain(|&i| self.exs[i].is_some());
                // chapters without training data have nothing to learn
                for c in 0..self.train.len() {
                    if self.train[c].is_empty() {
                        self.prog.finished[c] = true;
                    }
                }
            }
            return true;
        }
        // 2. the training prefix and the adapter (resumed or fresh)
        if !self.ready {
            self.ready = true;
            if let Some(pf) = cx.prefix {
                let mut s = cx.m.session(pf.2 + 8);
                if s.load_prefix(&pf.0, pf.1) {
                    self.px = Some(Prefix::from_session(&s));
                }
            }
            if self.px.is_none() {
                crate::info!("learn: no system prompt cache for this model: training on the conversations alone");
            }
            let mut set = match cx.adapter.as_ref() {
                Some((_, a)) => {
                    let mut s = a.clone();
                    s.reset_optimizer();
                    s
                }
                None => LoraSet::new(cx.m, LoraCfg { rank: 8, alpha: 16.0, targets: [true; 7] }, 23),
            };
            if self.prog.step > 0 {
                match crate::fs::read(self.vol, &job_path(&self.pkg.id, "state.bin")).map_err(String::from).and_then(|b| set.load_state(&b)) {
                    Ok(()) => crate::info!("learn: resumed {} at step {} (optimizer step {})", self.pkg.id, self.prog.step, set.step),
                    Err(e) => crate::warn!("learn: saved training state not usable ({}); continuing from the active adapter", e),
                }
            }
            self.set = Some(set);
            self.text = cx.m.tok.encode(include_str!("../../../engine/data/general_text.txt"), false);
            self.text.truncate(512);
            return true;
        }
        // 3. replay: the current model's own answers to general prompts
        if self.replay.len() + self.held.len() < self.replay_q.len().min(60) {
            if self.prog.replay_ready && self.replay.is_empty() && self.held.is_empty() {
                if let Ok(b) = crate::fs::read(self.vol, &job_path(&self.pkg.id, "replay.jsonl")) {
                    let t = String::from_utf8_lossy(&b).into_owned();
                    let ans: Vec<String> = t.lines().map(|l| l.replace("\\n", "\n")).collect();
                    if ans.len() == self.replay_q.len().min(60) {
                        for (i, a) in ans.iter().enumerate() {
                            self.add_replay(cx, i, a);
                        }
                        self.prog.replay_ready = true;
                        crate::info!("learn: replay answers loaded from disk");
                        return true;
                    }
                }
            }
            let i = self.replay.len() + self.held.len();
            let start = cx.adapter.as_ref().map(|a| &a.1);
            let a = learn::answer(cx.pool, cx.m, start, super::local::SYSTEM, &self.replay_q[i], 48);
            if stop_wanted() {
                return false;
            }
            self.add_replay(cx, i, &a);
            self.publish_view("learning", "", &format!("recording what it already knows ({} / {})", i + 1, self.replay_q.len().min(60)));
            if self.replay.len() + self.held.len() == self.replay_q.len().min(60) {
                // keep the answers: a resumed job anchors to the same ones
                let all: Vec<String> = self.replay_ans.iter().map(|a| a.replace('\n', "\\n")).collect();
                let _ = kn::write_file(self.vol, &job_path(&self.pkg.id, "replay.jsonl"), all.join("\n").as_bytes());
                crate::info!("learn: replay answers recorded ({} ms since the job opened)", ms() - self.opened);
                self.prog.replay_ready = true;
            }
            return true;
        }
        // 4. evaluation rounds (the first one is the baseline)
        if self.round.is_none() && !self.prog.baseline_done {
            self.start_round(true, true);
        }
        if self.round.is_some() {
            return self.eval_tick(cx);
        }
        // 5. new facts to learn alongside (one per tick: questions take time)
        if ms() - self.facts_seen > 60_000 {
            let have: Vec<u32> = self.facts.iter().map(|f| f.id).collect();
            match kn::unlearned(&cx.m.cfg.name).into_iter().find(|f| !have.contains(&f.id)) {
                Some(f) => {
                    let qs = learn::questions_for(cx.pool, cx.m, &f.text, 3, 17 + f.id as u64);
                    if stop_wanted() {
                        return false;
                    }
                    let exs: Vec<Example> = qs
                        .iter()
                        .filter_map(|q| {
                            let (toks, mask) = encode_chat(cx.m, &[("user".to_string(), q.clone()), ("assistant".to_string(), f.text.clone())]);
                            (toks.len() <= MAX_TOKENS && mask.iter().any(|&b| b)).then_some(Example { toks, mask })
                        })
                        .collect();
                    crate::info!("learn: fact {} joins the training ({} practice questions): {}", f.id, exs.len(), f.text.chars().take(80).collect::<String>());
                    self.facts.push(FactTrain { id: f.id, exs, trained: 0 });
                    self.publish_view("learning", "", "preparing new facts");
                    return true;
                }
                None => {
                    // forgotten facts leave the training
                    let ids: Vec<u32> = kn::facts().iter().filter(|f| f.verified).map(|f| f.id).collect();
                    self.facts.retain(|f| ids.contains(&f.id));
                    self.facts_seen = ms();
                }
            }
        }
        // 6. training
        self.train_step(cx)
    }

    fn add_replay(&mut self, cx: &Ctx, i: usize, a: &str) {
        let msgs = alloc::vec![("user".to_string(), self.replay_q[i].clone()), ("assistant".to_string(), a.to_string())];
        let (toks, mask) = encode_chat(cx.m, &msgs);
        let e = Example { toks, mask };
        self.replay_ans.push(a.to_string());
        if i % 4 == 3 {
            self.held.push(e);
        } else {
            self.replay.push(e);
        }
    }

    fn start_round(&mut self, baseline: bool, with_final: bool) {
        let mut items = Vec::new();
        for c in 0..self.val.len() {
            for &i in &self.val[c] {
                items.push((EvalKind::Val(c as u16), i));
            }
        }
        for i in 0..self.held.len().min(12) {
            items.push((EvalKind::Retention, i));
        }
        if with_final {
            for &i in &self.fin {
                items.push((EvalKind::Final, i));
            }
        }
        self.round = Some(Round { items, pos: 0, sums: alloc::vec![(0.0, 0); self.val.len()], fin: (0.0, 0), ret: (0.0, 0), baseline, with_final });
    }

    fn eval_tick(&mut self, cx: &mut Ctx) -> bool {
        let lora = if self.round.as_ref().map(|r| r.baseline).unwrap_or(false) { cx.adapter.as_ref().map(|a| &a.1) } else { self.set.as_ref() };
        let r = self.round.as_ref().unwrap();
        if r.pos < r.items.len() {
            let (kind, i) = &r.items[r.pos];
            let stop = || stop_wanted();
            let pool = Abortable { inner: cx.pool, stop: &stop };
            let nll = match kind {
                EvalKind::Retention => learn::answer_nll(&pool, cx.m, lora, &self.held[*i]),
                _ => match cx.prefix.filter(|_| self.px.is_some()) {
                    Some(pf) => learn::answer_nll_after(&pool, cx.m, lora, &pf.0, pf.1, pf.2, self.exs[*i].as_ref().unwrap()),
                    None => learn::answer_nll(&pool, cx.m, lora, self.exs[*i].as_ref().unwrap()),
                },
            };
            if stop_wanted() {
                return false;
            }
            let (pos, total) = (r.pos + 1, r.items.len());
            let r = self.round.as_mut().unwrap();
            match r.items[r.pos].0 {
                EvalKind::Val(c) => {
                    r.sums[c as usize].0 += nll;
                    r.sums[c as usize].1 += 1;
                }
                EvalKind::Final => {
                    r.fin.0 += nll;
                    r.fin.1 += 1;
                }
                EvalKind::Retention => {
                    r.ret.0 += nll;
                    r.ret.1 += 1;
                }
            }
            r.pos += 1;
            let what = if r.baseline { "measuring what it knows before learning" } else { "evaluating" };
            self.publish_view("learning", "", &format!("{} ({} / {})", what, pos, total));
            return true;
        }
        // the general-text perplexity, then the verdict
        let stop = || stop_wanted();
        let pool = Abortable { inner: cx.pool, stop: &stop };
        let ppl = learn::text_ppl(&pool, cx.m, lora, &self.text, 256);
        if stop_wanted() {
            return false;
        }
        let r = self.round.take().unwrap();
        let mean = |s: (f32, usize)| if s.1 == 0 { f32::INFINITY } else { s.0 / s.1 as f32 };
        let per: Vec<f32> = r.sums.iter().map(|s| mean(*s)).collect();
        let scored: Vec<f32> = per.iter().copied().filter(|x| x.is_finite()).collect();
        let score = if scored.is_empty() { f32::INFINITY } else { scored.iter().sum::<f32>() / scored.len() as f32 };
        let ret = mean(r.ret);
        let p = &mut self.prog;
        if r.baseline {
            p.base = per.clone();
            p.now = per.clone();
            p.best_ch = per;
            p.base_score = score;
            p.best_score = score;
            p.base_ret = ret;
            p.base_ppl = ppl;
            p.last_ret = ret;
            p.last_ppl = ppl;
            p.base_final = mean(r.fin);
            p.baseline_done = true;
            p.scores.push((0, score, true));
            crate::info!("learn: baseline: validation {:.3}, retention {:.3}, ppl {:.2}, final {:.3}", score, ret, ppl, p.base_final);
            self.save(cx);
            return true;
        }
        p.last_ret = ret;
        p.last_ppl = ppl;
        if r.with_final {
            p.final_now = mean(r.fin);
        }
        let within = ppl <= p.base_ppl * 1.05 && ret <= p.base_ret + 0.10;
        p.scores.push((p.step, score, within));
        for c in 0..per.len() {
            if !per[c].is_finite() {
                continue;
            }
            p.now[c] = per[c];
            if per[c] < p.best_ch[c] - 0.01 {
                p.best_ch[c] = per[c];
                p.stale[c] = 0;
            } else {
                p.stale[c] += 1;
            }
            // learned enough: a full pass done and no progress for two rounds
            if p.pass[c] >= 1 && p.stale[c] >= 2 {
                p.finished[c] = true;
            }
        }
        crate::info!("learn: step {}: validation {:.3} (best {:.3}), retention {:.3}, ppl {:.2}{}", p.step, score, p.best_score, ret, ppl, if within { "" } else { " (over budget)" });
        if within {
            p.over_budget = 0;
            if score < p.best_score - 0.02 {
                p.best_score = score;
                self.publish(cx, score, ret, ppl);
            }
        } else {
            p.over_budget += 1;
            if p.over_budget >= 2 {
                // back to the best weights, more gently
                let best = if p.best_version != 0 { crate::fs::read(self.vol, &kn::adapter_path(p.best_version)).ok().and_then(|b| LoraSet::from_gguf(cx.m, &b).ok()) } else { cx.adapter.as_ref().map(|a| a.1.clone()) };
                if let (Some(b), Some(set)) = (best, self.set.as_mut()) {
                    set.set_weights(&b);
                }
                p.lr_scale *= 0.5;
                p.over_budget = 0;
                crate::info!("learn: twice over the retention budget: back to the best weights, learning rate x{:.2}", p.lr_scale);
            }
        }
        if (0..self.train.len()).all(|c| self.prog.finished[c]) {
            if r.with_final {
                self.prog.status = "done".into();
                self.save(cx);
                let p = &self.prog;
                super::local::post_entry(crate::ui::Entry::new(crate::ui::Kind::Good, "learning", alloc::vec![
                    format!("finished learning {}", self.pkg.title),
                    format!("validation {:.2} -> {:.2} nats/token; final evaluation (never used for decisions) {:.2} -> {:.2}", p.base_score, p.best_score, p.base_final, p.final_now),
                    format!("{} versions published; 'llm rollback' undoes the latest", p.published.len()),
                ]));
            } else {
                self.start_round(false, true);
            }
        } else {
            self.save(cx);
        }
        true
    }

    fn publish(&mut self, cx: &mut Ctx, score: f32, ret: f32, ppl: f32) {
        let Some(set) = self.set.as_ref() else { return };
        let mut vs = kn::versions();
        let next = vs.iter().map(|v| v.v).max().unwrap_or(0) + 1;
        let bytes = set.to_gguf(&cx.m.cfg.arch, &format!("aios-package-{}-v{}", self.pkg.id, next));
        if let Err(e) = kn::write_file(self.vol, &kn::adapter_path(next), &bytes) {
            crate::warn!("learn: could not save version v{}: {}", next, e);
            return;
        }
        let model = cx.m.cfg.name.clone();
        for v in vs.iter_mut().filter(|v| v.model == model && v.status == "active") {
            v.status = "kept".into();
        }
        // facts it has learned: those of the version it continues from, and
        // the ones practised at least twice per question since
        let mut facts: Vec<u32> = kn::active_version(&model).map(|v| v.facts).unwrap_or_default();
        for f in self.facts.iter().filter(|f| !f.exs.is_empty() && f.trained >= 2 * f.exs.len()) {
            if !facts.contains(&f.id) {
                facts.push(f.id);
            }
        }
        let p = &self.prog;
        vs.push(Version { v: next, status: "active".into(), model: model.clone(), facts, step: p.step, knowledge: (p.base_score, score), retention: (p.base_ret, ret), ppl: (p.base_ppl, ppl), minutes: p.train_ms as f32 / 60_000.0, note: format!("package {} at step {}", self.pkg.title, p.step) });
        let _ = kn::save_versions(vs);
        let mut w = set.weights_only();
        w.reset_optimizer();
        *cx.adapter = Some((next, w));
        self.prog.best_version = next;
        self.prog.published.push(next);
        crate::info!("learn: v{} published (validation {:.3} -> {:.3})", next, self.prog.base_score, score);
    }

    /// Pick the next chapter: unfinished chapters with examples left in
    /// this pass, weighted by size and by how far above average its
    /// validation loss is.
    fn pick(&mut self) -> Option<usize> {
        let p = &self.prog;
        let live: Vec<usize> = (0..self.train.len()).filter(|&c| !p.finished[c] && !self.train[c].is_empty()).collect();
        if live.is_empty() {
            return None;
        }
        let fin: Vec<f32> = live.iter().map(|&c| p.now[c]).filter(|x| x.is_finite()).collect();
        let avg = if fin.is_empty() { 0.0 } else { fin.iter().sum::<f32>() / fin.len() as f32 };
        let w: Vec<f32> = live.iter().map(|&c| libm::sqrtf(self.train[c].len() as f32) * (1.0 + (p.now[c] - avg).max(0.0).min(3.0))).collect();
        let total: f32 = w.iter().sum();
        let mut x = (rnd(&mut self.prog.rng) % 1_000_000) as f32 / 1_000_000.0 * total;
        for (k, &c) in live.iter().enumerate() {
            if x < w[k] {
                return Some(c);
            }
            x -= w[k];
        }
        live.last().copied()
    }

    fn train_step(&mut self, cx: &mut Ctx) -> bool {
        let Some(c) = self.pick() else {
            // every chapter finished: the closing evaluation (with the final set)
            self.start_round(false, true);
            return true;
        };
        let order = self.order(c);
        let i = order[self.prog.cursor[c].min(order.len() - 1)];
        let t0 = ms();
        cx_bg_yield();
        let prof = crate::sys::config::get("learn_prof").map(|v| v == "on").unwrap_or(false);
        aios_engine::train::PROF_CLOCK.store(if prof { prof_ns as fn() -> u64 as usize } else { 0 }, Ordering::Relaxed);
        for p in aios_engine::train::PROF.iter() {
            p.store(0, Ordering::Relaxed);
        }
        let stop = || stop_wanted();
        let pool = Abortable { inner: cx.pool, stop: &stop };
        let px = self.px.as_ref();
        let set = self.set.as_mut().unwrap();
        set.zero_grad();
        let e = self.exs[i].as_ref().unwrap();
        let r = aios_engine::train::step_with(&pool, cx.m, set, px, &e.toks, &e.mask, true);
        let mut toks = e.toks.len();
        if self.prog.step % REPLAY_EVERY == REPLAY_EVERY - 1 && !self.replay.is_empty() && !stop_wanted() {
            let x = &self.replay[(self.prog.step / REPLAY_EVERY) % self.replay.len()];
            aios_engine::train::step(&pool, cx.m, set, &x.toks, &x.mask, true);
            toks += x.toks.len();
        }
        if self.prog.step % TOOLS_EVERY == 0 && !stop_wanted() {
            if self.tools.is_empty() {
                self.tools = aios_engine::exam::practice().iter().map(|t| {
                    let (toks, mask) = encode_chat(cx.m, t);
                    Example { toks, mask }
                }).collect();
            }
            if !self.tools.is_empty() {
                let x = &self.tools[(self.prog.step / TOOLS_EVERY) % self.tools.len()];
                aios_engine::train::step_with(&pool, cx.m, set, px, &x.toks, &x.mask, true);
                toks += x.toks.len();
            }
        }
        if self.prog.step % FACT_EVERY == 1 && !stop_wanted() {
            let least = (0..self.facts.len()).filter(|&k| !self.facts[k].exs.is_empty()).min_by_key(|&k| self.facts[k].trained);
            if let Some(k) = least {
                let f = &mut self.facts[k];
                let x = &f.exs[f.trained % f.exs.len()];
                aios_engine::train::step_with(&pool, cx.m, set, px, &x.toks, &x.mask, true);
                toks += x.toks.len();
                f.trained += 1;
            }
        }
        if stop_wanted() || !r.loss.is_finite() {
            // abandoned mid-way: nothing is applied, the example comes again
            set.zero_grad();
            return false;
        }
        let warm = ((set.step + 1) as f32 / WARMUP as f32).min(1.0);
        set.adam(LR * warm * self.prog.lr_scale.max(0.05), 0.0, 1.0);
        let p = &mut self.prog;
        p.step += 1;
        p.tokens += toks as u64;
        p.train_ms += ms() - t0;
        p.cursor[c] += 1;
        if p.cursor[c] >= self.train[c].len() {
            p.cursor[c] = 0;
            p.pass[c] += 1;
            if p.pass[c] >= MAX_PASSES {
                p.finished[c] = true;
            }
        }
        self.recent.push((ms() - t0, toks));
        if self.recent.len() > 30 {
            self.recent.remove(0);
        }
        self.losses.push(r.loss);
        if self.losses.len() > 200 {
            self.losses.remove(0);
        }
        // evaluation rounds: every `learn_eval_steps` steps if set (tests),
        // otherwise after `learn_eval_min` minutes of training (default 45:
        // a round of ~100 items takes about 14 minutes on the EliteDesk)
        if self.eval_mark == u64::MAX {
            self.eval_mark = self.prog.train_ms;
        }
        let due = match crate::sys::config::get("learn_eval_steps").and_then(|v| v.parse::<usize>().ok()) {
            Some(n) => self.prog.step % n.max(5) == 0,
            None => {
                let min: u64 = crate::sys::config::get("learn_eval_min").and_then(|v| v.parse().ok()).unwrap_or(45);
                self.prog.train_ms - self.eval_mark >= min.max(1) * 60_000
            }
        };
        if due {
            self.eval_mark = self.prog.train_ms;
            self.start_round(false, false);
        }
        let ckpt_min: u64 = crate::sys::config::get("learn_ckpt_min").and_then(|v| v.parse().ok()).unwrap_or(20);
        if ms() - self.last_save >= ckpt_min.max(1) * 60_000 {
            self.save(cx);
        }
        let (free, ext) = {
            let p = crate::mm::regions::PHYS.lock();
            (p.free_bytes >> 20, p.extents())
        };
        crate::info!("learn: step {} chapter {} loss {:.3} ({} tokens, {} ms; {} MB free in {} pieces)", self.prog.step, c, r.loss, toks, ms() - t0, free, ext);
        if prof {
            let v: Vec<u64> = aios_engine::train::PROF.iter().map(|p| p.load(Ordering::Relaxed) / 1_000_000).collect();
            crate::info!("learn: phases ms: fwd mm {} attn {} head {} | bwd mm {} attn {} | adapters {} other {} | helpers {}", v[0], v[1], v[2], v[3], v[4], v[5], v[6], match (crate::ai::cores::bg_helping_now(), crate::ai::cores::ui_helping()) {
                (true, true) => "service and UI cores help",
                (true, false) => "service core helps",
                (false, true) => "UI core helps",
                _ => "AI cores only",
            });
        }
        self.publish_view("learning", "", "training");
        true
    }
}

/// While the machine is in use, the service core stays with the pages.
fn cx_bg_yield() {
    let recent = ms().saturating_sub(super::local::LAST_INPUT_MS.load(Ordering::Relaxed)) < 60_000;
    super::cores::set_bg_yield(recent);
}
