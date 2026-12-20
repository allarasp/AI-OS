//! The local AI service: open-weight models (Qwen3 GGUF) run natively by
//! the AI-OS engine on the AI cores. No network, no API key.
//!
//! The UI posts requests and never waits; the leader core runs them and
//! streams text back through a live card.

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
pub const SYSTEM: &str = "You are Juku, the built-in AI of AI-OS, an operating system written from scratch in Rust. You run locally on this machine's CPU. Answer concisely.";
const GENERAL_PROMPTS: &str = include_str!("../../../engine/data/general_prompts.txt");
const GENERAL_TEXT: &str = include_str!("../../../engine/data/general_text.txt");

/// Set when the user needs the AI while it is learning: the run stops
/// (nothing is changed) and is retried later.
pub static PREEMPT: AtomicBool = AtomicBool::new(false);
/// Uptime of the last keyboard/mouse input (main loop).
pub static LAST_INPUT_MS: AtomicU64 = AtomicU64::new(0);
static AUTO_TRIED: IrqLock<Vec<u32>> = IrqLock::new(Vec::new());
static NEXT_AUTO_CHECK: AtomicU64 = AtomicU64::new(0);
static SWEPT_DAY: AtomicU64 = AtomicU64::new(0);

pub enum Req {
    Load { vol: usize, path: String },
    /// learn the verified facts in memory (auto = started by the idle timer)
    Learn { auto: bool },
    Rollback,
    /// make a trained adapter file (e.g. the OS skills) the active version
    Install { vol: usize, path: String, note: String },
    Unload,
    Chat { msgs: Vec<Msg>, think: bool, max_tokens: usize },
    /// greedy completion of raw text (no chat template); tokens are logged
    Raw { text: String, n: usize },
    Bench,
    /// matrix kernel speeds (forward int8, backward f32) on the AI cores
    KBench,
    /// fault injection: panic inside the UI core's share of a job
    UiCrashTest,
    /// import a training package (ZIP, folder, JSONL, text) and learn it
    Import { vol: usize, path: String },
    /// learn this imported package from now on
    UsePackage { id: String },
    /// stop learning the active package for good (its progress is kept;
    /// 'learn use <id>' brings it back)
    RetirePackage { reason: String },
    /// save the package job now (before a reboot)
    SaveJob,
    /// Juku's exam on a version now (None: the active one; 0: no adapter)
    Exam { v: Option<u32> },
    /// measure prompt lookup on the first n exam cases (off, then on)
    Spec { n: usize },
    /// try to learn a skill now (`skills learn`)
    SkillLearn,
    /// make a version active by hand (0: the model without an adapter)
    Use { v: u32 },
}

/// An exam in progress: it runs one case at a time when the AI cores are
/// free, gives way to questions, and resumes where it stopped.
struct ExamRun {
    v: u32,
    cases: Vec<aios_engine::exam::Case>,
    next: usize,
    score: aios_engine::exam::Score,
    /// the adapter under test when it is not the active one
    set: Option<aios_engine::train::LoraSet>,
    started_ms: u64,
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
/// The Juhan of the ongoing conversation.
static LAST_JUHAN: IrqLock<String> = IrqLock::new(String::new());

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
    // an exam question (knowledge packages) is not shown
    if QUIET.load(Ordering::Relaxed) {
        return;
    }
    super::OUTBOX.lock().push(e);
}

/// While a knowledge package's exam question runs: nothing is shown,
/// logged or recorded as the user's, and no cached answer is reused.
pub static QUIET: AtomicBool = AtomicBool::new(false);

pub fn post_entry(e: Entry) {
    post(e)
}

/// A request for the AI is waiting (background learning gives way).
pub fn ai_wanted() -> bool {
    !QUEUE.lock().is_empty()
}

/// Before a reboot or power-off: save the learning job's progress (waits
/// up to `max_ms`; a training step in progress is abandoned).
pub fn save_learning(max_ms: u64) {
    let v = super::school::view();
    if v.state.is_empty() || v.state == "done" || !cores::running() {
        return;
    }
    let before = super::school::SAVES.load(Ordering::Acquire);
    if submit(Req::SaveJob).is_err() {
        return;
    }
    let t0 = ms();
    while ms() - t0 < max_ms && super::school::SAVES.load(Ordering::Acquire) == before {
        core::hint::spin_loop();
    }
    crate::info!("learn: progress {} before power-off ({} ms)", if super::school::SAVES.load(Ordering::Acquire) != before { "saved" } else { "not saved" }, ms() - t0);
}

/// Wake the AI leader (it sleeps when it has nothing to do).
pub fn kick() {
    QSEQ.fetch_add(1, Ordering::AcqRel);
}

fn ms() -> u64 {
    crate::time::uptime_ms()
}

/// Wake the leader without a request (it then sees a game asking for
/// help with its picture, see sys::lend).
pub fn poke() {
    QSEQ.fetch_add(1, Ordering::AcqRel);
}

/// Queue a request, starting the AI cores if needed.
pub fn submit(r: Req) -> Result<(), String> {
    if cores::FAULTED.load(Ordering::Relaxed) {
        return Err("the AI cores faulted earlier; restart AI-OS to use local AI again".into());
    }
    if !cores::running() {
        // cores lent to a game go back first (the game then borrows from
        // the AI's cores instead)
        crate::sys::lend::give_back();
        cores::reap();
        let want = crate::sys::config::get("ai_cores").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
        let n = cores::start(want, leader);
        if n == 0 {
            return Err("no free CPU cores for the AI (it only borrows the UI core when the machine is idle)".into());
        }
        set(|s| {
            s.state = "starting".into();
            s.cores = n;
        });
    }
    if matches!(r, Req::Chat { .. } | Req::Raw { .. } | Req::Bench | Req::KBench | Req::UiCrashTest) && super::knowledge::LEARN.lock().active {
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
    // forgetting, once a day (needs the clock from the internet)
    let day = crate::time::wall_now() / 86_400;
    if crate::time::wall_now() > 1_600_000_000 && SWEPT_DAY.swap(day, Ordering::Relaxed) != day {
        super::knowledge::sweep();
    }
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
    // a package job wakes the leader now and then (temperature, resume)
    if matches!(super::school::view().state.as_str(), "waiting" | "learning") {
        kick();
        return;
    }
    let ids: Vec<u32> = super::knowledge::unlearned(&m.name).iter().map(|f| f.id).collect();
    if ids.is_empty() || *AUTO_TRIED.lock() == ids {
        return;
    }
    // the same facts were already tried and rejected (also before a
    // reboot): wait for a change ('llm learn' still tries at once)
    if super::knowledge::versions().iter().any(|v| v.model == m.name && v.status == "rejected" && ids.iter().all(|i| v.facts.contains(i))) {
        *AUTO_TRIED.lock() = ids;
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
    // the question joins the history when its turn actually starts, so
    // questions typed while the AI is busy are answered in order
    let msgs = vec![Msg::new("user", prompt)];
    // a question is use, also when it comes from the dev link or an app:
    // idle learning must not start in the middle of a conversation
    LAST_INPUT_MS.store(ms(), Ordering::Relaxed);
    CANCEL.store(false, Ordering::Relaxed);
    let max_tokens = crate::sys::config::get("llm_max_tokens").and_then(|v| v.parse().ok()).unwrap_or(if think { 2048 } else { 768 });
    submit(Req::Chat { msgs, think, max_tokens })
}

pub fn reset() {
    HISTORY.lock().clear();
}

/// The model to load by default: `llm_model` from the config if it names
/// one of the files, else the largest that fits comfortably in memory.
pub fn preferred_model() -> Option<(usize, String, u64)> {
    let ms = find_models();
    if let Some(want) = crate::sys::config::get("llm_model") {
        if let Some(m) = ms.iter().find(|m| m.1.contains(want.as_str())) {
            return Some(m.clone());
        }
    }
    let free_mb = crate::mm::regions::PHYS.lock().free_bytes >> 20;
    ms.iter().filter(|m| m.2 * 2 < free_mb).max_by_key(|m| m.2).cloned().or_else(|| ms.first().cloned())
}

static AUTOLOAD_DONE: AtomicBool = AtomicBool::new(false);

/// Main loop: load the preferred model a few seconds after boot
/// (config `llm_autoload=off` disables it).
pub fn maybe_autoload() {
    if AUTOLOAD_DONE.load(Ordering::Relaxed) || ms() < 4000 {
        return;
    }
    AUTOLOAD_DONE.store(true, Ordering::Relaxed);
    if crate::sys::config::get("llm_autoload").map(|v| v == "off").unwrap_or(false) || status().model.is_some() || busy() {
        return;
    }
    if let Some((vol, path, _)) = preferred_model() {
        crate::info!("llm: loading {} at boot", path);
        let _ = submit(Req::Load { vol, path });
    }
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
    /// memory-fact embeddings for retrieval by meaning
    embs: Vec<(u32, Vec<f32>)>,
    /// tokens of scripts the user is not writing in (language drift guard)
    foreign: Vec<u32>,
    /// tokens that open or close a tool call (masked in answer rounds)
    calltok: Vec<u32>,
    vol: usize,
    adapter: Option<(u32, aios_engine::train::LoraSet)>,
    /// the system prompt's KV cache (bytes, key, tokens), for training in
    /// the setting the chat uses
    prefix: Option<(Vec<u8>, u64, usize)>,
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
    let mut job: Option<super::school::Job> = None;
    let mut exam: Option<ExamRun> = None;
    let mut practice: Option<PracticeScore> = None;
    set(|s| s.state = "ready".into());
    let mut seen = QSEQ.load(Ordering::Acquire);
    while cores::RUN.load(Ordering::Acquire) {
        let req = QUEUE.lock().pop_front();
        let Some(req) = req else {
            // a game in front: no learning in the background, the cores
            // help draw the game (questions are still answered)
            if crate::sys::lend::wanted() {
                let q = QSEQ.load(Ordering::Acquire);
                if q == seen {
                    cores::wait_change(&QSEQ, q);
                }
                seen = QSEQ.load(Ordering::Acquire);
                continue;
            }
            // nothing asked: a knowledge package's exam, one question at a
            // time, without and with the package (quietly: not shown, not
            // the user's statistics)
            if let Some(l) = cur.as_mut() {
                if let Some((id, i, with, case)) = super::kpacks::next_exam() {
                    cores::HOT.store(true, Ordering::Relaxed);
                    let t0 = ms();
                    *super::kpacks::ARM.lock() = Some((id.clone(), with));
                    QUIET.store(true, Ordering::Relaxed);
                    let saved = core::mem::take(&mut *HISTORY.lock());
                    let saved_qa = LAST_QA.lock().take();
                    LAST_TOOLS.lock().clear();
                    let q = aios_engine::kpack::exam_question(&case);
                    chat(&pool, l, &[Msg::new("user", &q)], false, 768);
                    let answer = LAST_QA.lock().take().map(|x| x.1).unwrap_or_default();
                    *HISTORY.lock() = saved;
                    *LAST_QA.lock() = saved_qa;
                    QUIET.store(false, Ordering::Relaxed);
                    *super::kpacks::ARM.lock() = None;
                    cores::HOT.store(false, Ordering::Relaxed);
                    set(|s| s.state = "ready".into());
                    let ok = aios_engine::kpack::grade(&case, &answer);
                    let secs = ((ms() - t0) / 1000) as u32;
                    crate::info!("know: exam {} q{} {}: {} in {} s", id, i, if with { "with" } else { "without" }, if ok { "right" } else { "wrong" }, secs);
                    let used = core::mem::take(&mut *LAST_TOOLS.lock()).join(",");
                    let tail: String = answer.trim().chars().rev().take(160).collect::<Vec<_>>().into_iter().rev().collect::<String>().replace(['\n', '\t'], " ");
                    crate::info!("know: exam {} q{} {} answer ...{} [{}]", id, i, if with { "with" } else { "without" }, tail, used);
                    if let Some(v) = super::kpacks::record_exam(&id, i, with, ok, secs, &used, &tail) {
                        crate::info!("know: {} {}", id, v);
                        post(Entry::new(Kind::Good, "knowledge package", vec![format!("'{}': {}", id, v)]));
                    }
                    continue;
                }
            }
            // nothing asked: Juku's exam on versions without a score, one
            // case at a time; package learning waits for it (the scores
            // decide which version answers, an exam takes about 9 min)
            if let Some(l) = cur.as_mut() {
                if exam.is_none() && crate::sys::config::get("ai_exam").map(|v| v != "off").unwrap_or(true) {
                    if let Some(v) = super::exam::next_unscored(&l.m.cfg.name) {
                        exam = exam_start(l, v);
                    }
                }
                if exam.is_some() {
                    cores::HOT.store(true, Ordering::Relaxed);
                    let finished = exam_step(&pool, l, exam.as_mut().unwrap());
                    cores::HOT.store(false, Ordering::Relaxed);
                    if finished {
                        exam_finish(l, exam.take().unwrap());
                    }
                    continue;
                }
            }
            // nothing asked for a while: turn a kind of question the model
            // keeps answering into a skill (at most every 6 hours)
            if let Some(l) = cur.as_mut() {
                if skill_learn_due() {
                    cores::HOT.store(true, Ordering::Relaxed);
                    let _ = skill_promote(&pool, l);
                    cores::HOT.store(false, Ordering::Relaxed);
                    continue;
                }
            }
            // nothing asked for a while: practise verifiable tasks, learn
            // from the solutions that pass (phase F)
            if let Some(l) = cur.as_mut() {
                if practice_due() {
                    cores::HOT.store(true, Ordering::Relaxed);
                    let worked = practice_tick(&pool, l, &mut practice);
                    cores::HOT.store(false, Ordering::Relaxed);
                    if worked {
                        continue;
                    }
                    PRACTICE_NOW.store(false, Ordering::Relaxed);
                }
            }
            // nothing asked: learn the active package, one unit at a time
            if let (Some(l), Some(j)) = (cur.as_mut(), job.as_mut()) {
                let mut cx = super::school::Ctx { pool: &pool, m: &l.m, adapter: &mut l.adapter, prefix: l.prefix.as_ref() };
                cores::HOT.store(true, Ordering::Relaxed);
                let worked = j.tick(&mut cx);
                cores::HOT.store(false, Ordering::Relaxed);
                if worked {
                    continue;
                }
                if ai_wanted() {
                    j.show_waiting("you are using the AI; it continues afterwards");
                    continue;
                }
            }
            cores::set_bg_yield(false);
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
                practice = None;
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
                        warm(&pool, &mut l);
                        job = open_job(&l);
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
                Some(l) => {
                    learn_run(&pool, l, auto);
                    // learning used the session; the system prompt comes back from its cache
                    warm(&pool, l);
                }
                None => post(Entry::new(Kind::Warn, "learning", vec!["load a model first ('llm load')".into()])),
            },
            Req::Install { vol, path, note } => match cur.as_mut() {
                Some(l) => {
                    install(l, vol, &path, &note);
                    warm(&pool, l);
                }
                None => post(Entry::new(Kind::Warn, "learning", vec!["load a model first ('llm load')".into()])),
            },
            Req::Rollback => match cur.as_mut() {
                Some(l) => {
                    rollback(l);
                    warm(&pool, l);
                }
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
            Req::UiCrashTest => {
                // the next job the UI core joins panics inside its share;
                // short jobs for up to 10 s in case nothing else is running
                super::cores::arm_ui_crash_test();
                let end = ms() + 10_000;
                while ms() < end && super::cores::ui_crash_test_armed() {
                    aios_engine::pool::par_for(&pool, 64, 1, &|_| crate::time::spin_us(200));
                }
                crate::info!("llm: uicrash: the UI core did not join in 10 s");
            }
            Req::KBench => match cur.as_ref() {
                Some(l) => {
                    let now = || {
                        let hz = crate::time::tsc_hz().max(1);
                        (crate::arch::rdtsc() as u128 * 1_000_000_000 / hz as u128) as u64
                    };
                    let lines = aios_engine::kbench::run(&pool, &l.m, 120, &now);
                    for x in &lines {
                        crate::info!("kbench: {}", x);
                    }
                    post(Entry::new(Kind::Good, "matrix kernels", lines));
                }
                None => post(Entry::new(Kind::Warn, "local AI", vec!["no model loaded".into()])),
            },
            Req::Import { vol, path } => {
                set(|s| {
                    s.state = "busy".into();
                    s.detail = "importing a training package".into();
                });
                match super::packages::import(vol, &path) {
                    Ok(p) => {
                        let dv = super::knowledge::data_vol();
                        let first = super::school::active_id(dv).is_none() || job.as_ref().map(|j| j.done()).unwrap_or(true);
                        let mut lines = vec![format!("imported {} as package '{}'", path, p.id)];
                        lines.extend(p.notes.iter().cloned());
                        if first {
                            let _ = super::school::set_active(dv, &p.id);
                            lines.push("the AI learns it whenever its cores are free; progress in the Learning Center".into());
                            if let Some(l) = cur.as_ref() {
                                job = open_job(l);
                            }
                        } else {
                            lines.push(format!("queued: 'learn use {}' learns it next", p.id));
                        }
                        post(Entry::new(Kind::Good, "learning", lines));
                    }
                    Err(e) => post(Entry::new(Kind::Error, "learning", vec![format!("could not import {}: {}", path, e)])),
                }
            }
            Req::UsePackage { id } => {
                let dv = super::knowledge::data_vol();
                if let (Some(l), Some(j)) = (cur.as_mut(), job.as_mut()) {
                    j.checkpoint(&super::school::Ctx { pool: &pool, m: &l.m, adapter: &mut l.adapter, prefix: l.prefix.as_ref() });
                }
                match super::packages::load(dv, &id) {
                    Ok(_) => {
                        let _ = super::school::set_active(dv, &id);
                        job = cur.as_ref().and_then(open_job);
                        post(Entry::new(Kind::Good, "learning", vec![format!("now learning package '{}'", id)]));
                    }
                    Err(e) => post(Entry::new(Kind::Error, "learning", vec![format!("no package '{}': {}", id, e)])),
                }
            }
            Req::RetirePackage { reason } => {
                let dv = super::knowledge::data_vol();
                if let (Some(l), Some(j)) = (cur.as_mut(), job.as_mut()) {
                    j.checkpoint(&super::school::Ctx { pool: &pool, m: &l.m, adapter: &mut l.adapter, prefix: l.prefix.as_ref() });
                }
                match super::school::active_id(dv) {
                    Some(id) => {
                        let when = super::agent::now_text().unwrap_or_default();
                        let _ = super::school::retire(dv, &id, &format!("{}\t{}\n", when, reason));
                        job = None;
                        crate::info!("learn: package {} retired: {}", id, reason);
                        post(Entry::new(Kind::Good, "learning", vec![format!("package '{}' retired: it is no longer learned (its progress and versions are kept; 'learn use {}' brings it back)", id, id)]));
                    }
                    None => post(Entry::new(Kind::Warn, "learning", vec!["no package is being learned".into()])),
                }
            }
            Req::SaveJob => {
                if let (Some(l), Some(j)) = (cur.as_mut(), job.as_mut()) {
                    j.checkpoint(&super::school::Ctx { pool: &pool, m: &l.m, adapter: &mut l.adapter, prefix: l.prefix.as_ref() });
                }
            }
            Req::Exam { v } => match cur.as_mut() {
                Some(l) => {
                    let v = v.unwrap_or_else(|| super::exam::active(&l.m.cfg.name));
                    if exam.as_ref().map(|x| x.v != v).unwrap_or(true) {
                        exam = exam_start(l, v);
                    }
                    if exam.is_some() {
                        post(Entry::new(Kind::Ai, "Juku's exam", vec![format!("examining {} (48 cases) whenever the AI cores are free; 'llm exam' shows the scores", super::exam::name(v))]));
                    }
                }
                None => post(Entry::new(Kind::Warn, "Juku's exam", vec!["load a model first ('llm load')".into()])),
            },
            Req::SkillLearn => match cur.as_mut() {
                Some(l) => {
                    let r = skill_promote(&pool, l);
                    if !r.contains("saved") {
                        post(Entry::new(Kind::Ai, "skills", vec![r]));
                    }
                }
                None => post(Entry::new(Kind::Warn, "skills", vec!["load a model first ('llm load')".into()])),
            },
            Req::Spec { n } => match cur.as_mut() {
                Some(l) => spec_measure(&pool, l, n),
                None => post(Entry::new(Kind::Warn, "prompt lookup", vec!["load a model first ('llm load')".into()])),
            },
            Req::Use { v } => match cur.as_mut() {
                Some(l) => match activate(l, v) {
                    Ok(()) => post(Entry::new(Kind::Good, "learning", vec![format!("{} is active now", super::exam::name(v))])),
                    Err(e) => post(Entry::new(Kind::Warn, "learning", vec![e])),
                },
                None => post(Entry::new(Kind::Warn, "learning", vec!["load a model first ('llm load')".into()])),
            },
        }
        cores::HOT.store(false, Ordering::Relaxed);
        set(|s| {
            s.state = if cores::RUN.load(Ordering::Acquire) { "ready".into() } else { "off".into() };
            s.detail.clear();
        });
    }
    drop(job);
    drop(cur);
    set(|s| {
        s.state = "off".into();
        s.model = None;
        s.cores = 0;
    });
}

/// The active package's learning job for the loaded model, if any.
fn open_job(l: &Loaded) -> Option<super::school::Job> {
    match super::school::Job::open(super::knowledge::data_vol(), &l.m.cfg.name) {
        Ok(j) => j,
        Err(e) => {
            crate::warn!("learn: package job not opened: {}", e);
            None
        }
    }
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
    let ctx = crate::sys::config::get("llm_ctx").and_then(|v| v.parse().ok()).unwrap_or(4096usize);
    let kv = m.kv_bytes_per_token() as u64 * ctx as u64;
    let free = crate::mm::regions::PHYS.lock().largest();
    if kv + (256 << 20) > free {
        return Err(format!("not enough memory for a {}-token KV cache ({} MB)", ctx, kv >> 20));
    }
    let s = m.session(ctx);
    let _ = &s;
    crate::info!("llm: loaded {} ({} MB) in {} ms (disk read {} ms, {} MB/s)", m.cfg.name, size >> 20, ms() - t0, t_read, if t_read > 0 { (size >> 20) * 1000 / t_read } else { 0 });
    let foreign = chat::foreign_tokens(&m.tok);
    let calltok = chat::call_tokens(&m.tok);
    Ok(Loaded { m, s, embs: Vec::new(), foreign, calltok, vol, adapter: None, prefix: None })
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

/// "Huihui Qwen3 4B Instruct 2507 Abliterated" -> "Qwen3 4B"
fn short_model(name: &str) -> String {
    let w: Vec<&str> = name.split_whitespace().collect();
    match w.iter().position(|x| x.chars().any(|c| c.is_ascii_digit()) && x.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)) {
        Some(i) if i + 1 < w.len() && w[i + 1].ends_with(['B', 'b', 'M']) => format!("{} {}", w[i], w[i + 1]),
        Some(i) => String::from(w[i]),
        None => String::from(name),
    }
}

/// The chat system prompt: who it is, where it runs, how to use the tools.
/// Constant for a boot, so the KV cache of the prefix is reused.
fn chat_system(model: &str) -> String {
    let m = crate::hw::machine();
    let gb = (crate::mm::regions::PHYS.lock().total_bytes + (1 << 29)) >> 30;
    let base = format!(
        "You are Juku, the built-in AI of AI-OS, an operating system written from scratch in Rust that runs directly on this computer ({1}, {2}, {3} GB RAM); there is no Linux or Windows underneath. Your name comes from JUKU, the Estonian school computer of the 1980s, and the proverb 'Mida Juku ei õpi, seda Juhan ei tea': you keep learning on this machine. Underneath you run on {0}, an open-weight language model, locally on this computer's own CPU, privately; you are not the operating system itself. \
Use your tools: open apps when the user asks, use system_info for facts about this computer, and use web_search, read_web_page or get_weather for anything current (weather, news, prices, recent events) or anything you are unsure of. \
Never make up current information or details about this computer: if it did not come from a tool, the conversation or the memory facts, say that you don't know. \
When the user tells you a lasting fact about themselves or this computer, or corrects you, call remember. Use system_setting to see or change this computer's hardware settings when the user asks. \
Each user message starts with the current time and possibly memory facts in [brackets]. Reply in the user's language, concisely, in plain text.",
        model,
        m.product(),
        m.cpu.brand.trim(),
        gb
    );
    format!("{}{}{}", base, chat::tools_block(super::agent::TOOLS), include_str!("../../../engine/data/agent_rules.txt"))
}

/// Put a Juhan's system prompt into the session, processed without the
/// adapter like the general one (`warm`). The part after the general
/// prompt (the role, about 100 tokens, about 7 s) is kept on disk per
/// prompt in /aios/cache/juhan/, so a switch costs a load (about 0.6 s).
fn juhan_system(pool: &CorePool, l: &mut Loaded, system: &str) {
    let text = format!("<|im_start|>system\n{}<|im_end|>\n", system);
    let ids = l.m.tok.encode(&text, true);
    if l.s.tokens.len() >= ids.len() && l.s.tokens[..ids.len()] == ids[..] {
        return;
    }
    let key = fnv(&[text.as_bytes(), l.m.cfg.name.as_bytes(), &(l.m.file_bytes as u64).to_le_bytes()]);
    let path = format!("/aios/cache/juhan/{:016x}.kv", key);
    if let Ok(d) = crate::fs::read(l.vol, &path) {
        if l.s.load_prefix(&d, key) && l.s.tokens == ids {
            return;
        }
    }
    // start from the general prompt when the session no longer holds it
    let general = l.prefix.as_ref().map(|p| p.2).unwrap_or(0);
    let mut common = l.s.tokens.iter().zip(ids.iter()).take_while(|(a, b)| a == b).count();
    if common < general.saturating_sub(8) {
        if let Some((d, k, _)) = l.prefix.as_ref().map(|p| (p.0.clone(), p.1, p.2)) {
            if l.s.load_prefix(&d, k) {
                common = l.s.tokens.iter().zip(ids.iter()).take_while(|(a, b)| a == b).count();
            }
        }
    }
    l.s.truncate(common);
    let t0 = ms();
    set(|s| s.detail = "reading its role".into());
    if l.m.forward_with(pool, &mut l.s, &ids[common..], false, None).is_err() {
        l.s.reset();
        return;
    }
    if ids.len() - common > 32 {
        let _ = crate::fs::mkdir(l.vol, "/aios/cache/juhan");
        let bytes = l.s.save_prefix(key);
        let _ = crate::fs::write(l.vol, &path, &bytes);
        crate::info!("juhan: role prompt ({} tokens) ready in {} ms, cached", ids.len() - common, ms() - t0);
    }
}

/// The disk caches of the Juhans' prompts that the current prompts no
/// longer use (after a change of the prompt, the model or a role).
fn juhan_cache_cleanup(l: &Loaded) {
    let base = chat_system(&l.m.cfg.name);
    let keep: Vec<String> = aios_engine::juhan::builtin()
        .iter()
        .map(|j| {
            let text = format!("<|im_start|>system\n{}<|im_end|>\n", aios_engine::juhan::system(&base, j));
            format!("{:016x}.kv", fnv(&[text.as_bytes(), l.m.cfg.name.as_bytes(), &(l.m.file_bytes as u64).to_le_bytes()]))
        })
        .collect();
    if let Ok(list) = crate::fs::list(l.vol, "/aios/cache/juhan") {
        for e in list {
            if e.name.ends_with(".kv") && !keep.contains(&e.name) {
                let _ = crate::fs::delete(l.vol, &format!("/aios/cache/juhan/{}", e.name));
            }
        }
    }
}

/// Process the system prompt right after loading, so the first question
/// only pays for its own tokens (the chat reuses this cached prefix).
fn warm(pool: &CorePool, l: &mut Loaded) {
    if l.m.tok.token_id("<|im_start|>").is_none() {
        return;
    }
    set(|s| {
        s.state = "busy".into();
        s.detail = "reading its instructions".into();
    });
    let t0 = ms();
    juhan_cache_cleanup(l);
    let text = format!("<|im_start|>system\n{}<|im_end|>\n", chat_system(&l.m.cfg.name));
    let ids = l.m.tok.encode(&text, true);
    l.s.reset();
    // the system prompt is processed by the base model alone (no learned
    // adapter): its cache then survives learning runs and rollbacks, and
    // it matches what the adapter was trained against
    let key = {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in text.bytes().chain(l.m.cfg.name.bytes()).chain((l.m.file_bytes as u64).to_le_bytes()) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        h
    };
    let path = format!("/aios/cache/{:016x}.kv", key);
    // the exact prompt, for training and benchmarks on the development PC
    let _ = crate::fs::mkdir(l.vol, "/aios/cache");
    let _ = crate::fs::write(l.vol, "/aios/cache/system_prompt.txt", text.as_bytes());
    if let Ok(data) = crate::fs::read(l.vol, &path) {
        if l.s.load_prefix(&data, key) && l.s.tokens == ids {
            crate::info!("llm: system prompt ({} tokens) loaded from cache in {} ms", ids.len(), ms() - t0);
            l.prefix = Some((data, key, ids.len()));
            fact_embeddings(pool, l);
            return;
        }
        l.s.reset();
    }
    if ids.len() + 64 > l.s.ctx {
        crate::info!("llm: the system prompt ({} tokens) does not fit the context ({}); chatting without it", ids.len(), l.s.ctx);
        l.s.reset();
        fact_embeddings(pool, l);
        return;
    }
    if l.m.forward_with(pool, &mut l.s, &ids, false, None).is_ok() {
        crate::info!("llm: system prompt ({} tokens) ready in {} ms", ids.len(), ms() - t0);
        let t1 = ms();
        let _ = crate::fs::mkdir(l.vol, "/aios/cache");
        // old caches of other prompts or models are of no use
        if let Ok(list) = crate::fs::list(l.vol, "/aios/cache") {
            for e in list {
                if e.name.ends_with(".kv") && !path.ends_with(&e.name) {
                    let _ = crate::fs::delete(l.vol, &format!("/aios/cache/{}", e.name));
                }
            }
        }
        let bytes = l.s.save_prefix(key);
        l.prefix = Some((bytes.clone(), key, ids.len()));
        match crate::fs::write(l.vol, &path, &bytes) {
            Ok(()) => crate::info!("llm: system prompt cache saved ({} ms)", ms() - t1),
            Err(e) => crate::info!("llm: system prompt cache not saved: {}", e),
        }
    }
    fact_embeddings(pool, l);
}

/// Remove tool-call markup from text shown to the user.
fn visible(text: &str) -> String {
    let t = chat::strip_tool_calls(text);
    match t.find("<tool_call>") {
        Some(i) => t[..i].trim().to_string(),
        None => t,
    }
}

/// Light Markdown to plain text for the console (bold, headings, code).
fn plain(t: &str) -> String {
    t.lines()
        .map(|l| {
            let s = l.trim_start_matches('#').trim_start();
            let s = if l.starts_with('#') { s } else { l };
            s.replace("**", "").replace('`', "")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fnv(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for p in parts {
        for &b in *p {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// Embeddings of the memory records (facts and the manual) for this model:
/// computed once and kept on disk by text hash
/// (/aios/memory/emb-<model>.bin), so a boot does not recompute them
/// (about 2 s each on the EliteDesk).
fn fact_embeddings(pool: &CorePool, l: &mut Loaded) {
    let facts = super::knowledge::all_facts();
    l.embs.retain(|(id, _)| facts.iter().any(|f| f.id == *id));
    if facts.iter().all(|f| l.embs.iter().any(|(id, _)| *id == f.id)) {
        return;
    }
    let key = fnv(&[l.m.cfg.name.as_bytes(), &(l.m.file_bytes as u64).to_le_bytes()]);
    let path = format!("/aios/memory/emb-{:016x}.bin", key);
    // the file: [text hash u64][n u32][n x f32] ...
    let mut cache: Vec<(u64, Vec<f32>)> = Vec::new();
    if let Ok(b) = crate::fs::read(l.vol, &path) {
        let mut i = 0;
        while i + 12 <= b.len() {
            let h = u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
            let n = u32::from_le_bytes(b[i + 8..i + 12].try_into().unwrap()) as usize;
            i += 12;
            if i + 4 * n > b.len() {
                break;
            }
            cache.push((h, b[i..i + 4 * n].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()));
            i += 4 * n;
        }
    }
    let mut computed = 0;
    for f in &facts {
        if l.embs.iter().any(|(id, _)| *id == f.id) {
            continue;
        }
        let h = fnv(&[f.text.as_bytes()]);
        let e = match cache.iter().find(|c| c.0 == h) {
            Some(c) => c.1.clone(),
            None => {
                computed += 1;
                l.m.embed(pool, &f.text)
            }
        };
        l.embs.push((f.id, e));
    }
    if computed > 0 {
        let mut out = Vec::new();
        for f in &facts {
            if let Some((_, e)) = l.embs.iter().find(|(id, _)| *id == f.id) {
                out.extend_from_slice(&fnv(&[f.text.as_bytes()]).to_le_bytes());
                out.extend_from_slice(&(e.len() as u32).to_le_bytes());
                for v in e {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        let _ = super::knowledge::write_file(l.vol, &path, &out);
        crate::info!("memory: {} embeddings computed, {} records cached", computed, facts.len());
    }
}

/// Run a recognised routine request without the model. Returns false when
/// the action did not work out as expected (the model then takes over).
fn reflex(l: &mut Loaded, title: &str, question: &str, rx: aios_engine::reflex::Reflex, think: bool, stop: &dyn Fn() -> bool) -> bool {
    use aios_engine::reflex::Act;
    let t0 = ms();
    let et = rx.estonian;
    let call = |name: &str, args: String| -> (String, String, String) {
        let r = super::agent::call(name, &args, stop);
        (name.to_string(), args, r)
    };
    let pick = |en: String, ee: String| if et { ee } else { en };
    let line = |info: &str, head: &str| info.lines().find(|x| x.starts_with(head)).map(|x| x[head.len()..].trim().to_string());
    let (tool, reply): (Option<(String, String, String)>, String) = match &rx.act {
        Act::OpenApp(a) => {
            let c = call("open_app", format!("{{\"app\": \"{}\"}}", a));
            if !c.2.contains("is open") {
                return false;
            }
            let name = match *a {
                "paint" => "Paint",
                "notes" => if et { "Märkmed" } else { "Notes" },
                "files" => if et { "Failid" } else { "Files" },
                "calculator" => if et { "Kalkulaator" } else { "Calculator" },
                "monitor" => "Monitor",
                "settings" => if et { "Seaded" } else { "Settings" },
                "browser" => if et { "Brauser" } else { "Browser" },
                "sheets" => if et { "Tabelid" } else { "Sheets" },
                _ => if et { "Õppekeskus" } else { "Learning Center" },
            };
            (Some(c), pick(format!("Opened {}.", name), format!("Avasin rakenduse {}.", name)))
        }
        Act::OpenUrl(u) => {
            crate::ui::desk::request(crate::ui::desk::DeskReq::OpenUrl(u.clone()));
            let host = u.trim_start_matches("https://").trim_start_matches("http://").to_string();
            (None, pick(format!("Opened {} in the Browser.", host), format!("Avasin brauseris {}.", host)))
        }
        Act::Rate(good) => {
            // a verdict on the previous answer, like 'llm good' / 'llm bad'
            if LAST_QA.lock().is_none() {
                return false;
            }
            super::episodes::rate_last(*good);
            if *good {
                (None, pick("Thank you! I noted that answer as good: good answers become training examples.".into(), "Aitäh! Märkisin selle vastuse heaks: head vastused lähevad õppimisse.".into()))
            } else {
                if let Some((q, a)) = LAST_QA.lock().clone() {
                    super::agent::log_chat(format!("rated bad\t{}\t{}", q.replace('\n', " "), a.replace('\n', " ")));
                }
                for id in core::mem::take(&mut *LAST_LOOKUP.lock()) {
                    let _ = super::knowledge::forget(id);
                }
                (None, pick("Noted as a bad answer: it is kept out of training. Tell me the right answer and I will learn that instead.".into(), "Märkisin selle vastuse halvaks: seda õppimiseks ei kasutata. Ütle mulle õige vastus, siis õpin seda.".into()))
            }
        }
        Act::Calc(e) => {
            let c = call("calculate", format!("{{\"expression\": {}}}", crate::sys::model::esc(e)));
            if c.2.starts_with("error") {
                return false;
            }
            let r = c.2.clone();
            (Some(c), r)
        }
        Act::Note(t) => {
            let c = call("make_note", format!("{{\"text\": {}}}", crate::sys::model::esc(t)));
            let Some(path) = c.2.strip_prefix("saved ").and_then(|r| r.split(' ').next()).map(String::from) else { return false };
            (Some(c), pick(format!("Saved the note as {} and opened it in Notes.", path), format!("Märge salvestatud ({}) ja avatud märkmetes.", path)))
        }
        Act::Time | Act::Date => {
            let Some((wd, d, mo, y, h, mi)) = super::agent::now_parts() else { return false };
            const DAYS_ET: [&str; 7] = ["neljapäev", "reede", "laupäev", "pühapäev", "esmaspäev", "teisipäev", "kolmapäev"];
            const MONTHS_ET: [&str; 12] = ["jaanuar", "veebruar", "märts", "aprill", "mai", "juuni", "juuli", "august", "september", "oktoober", "november", "detsember"];
            let en_date = format!("{} {} {} {}", super::agent::DAYS[wd], d, super::agent::MONTHS[mo], y);
            let et_date = format!("{} {}. {} {}", DAYS_ET[wd], d, MONTHS_ET[mo], y);
            let r = if rx.act == Act::Time {
                pick(format!("It is {:02}:{:02} ({}).", h, mi, en_date), format!("Kell on {:02}:{:02} ({}).", h, mi, et_date))
            } else {
                pick(format!("Today is {}.", en_date), format!("Täna on {}.", et_date))
            };
            (None, r)
        }
        Act::Weather { place, tomorrow } => {
            let c = call("get_weather", format!("{{\"place\": {}, \"lang\": \"{}\", \"short\": \"{}\"}}", crate::sys::model::esc(place), if et { "et" } else { "en" }, if *tomorrow { "tomorrow" } else { "today" }));
            if c.2.starts_with("error") || c.2.starts_with("no place") {
                return false;
            }
            let r = c.2.clone();
            (Some(c), r)
        }
        Act::Cpu | Act::Ram | Act::Temp | Act::Ip => {
            let info = super::agent::system_info();
            let r = match rx.act {
                Act::Cpu => line(&info, "CPU:").map(|v| pick(format!("This computer has an {}.", v), format!("Selles arvutis on {}.", v.replace("cores", "tuuma").replace("load", "koormus").replace("now", "praegu")))),
                Act::Ram => line(&info, "memory:").map(|v| pick(format!("Memory: {}.", v), format!("Mälu: {}.", v.replace("total", "kokku").replace("free", "vaba")))),
                Act::Temp => line(&info, "CPU temperature:").map(|v| pick(format!("The CPU is at {}.", v), format!("Protsessori temperatuur on {}.", v))),
                _ => line(&info, "network:").map(|v| pick(format!("Network: {}.", v), format!("Võrk: {}.", v))),
            };
            let Some(r) = r else { return false };
            (None, r)
        }
    };
    // the turn is kept like a model turn, so follow-up questions work
    let prefill = if !think && l.m.tok.hybrid_think { "<think>\n\n</think>\n\n" } else { "" };
    let now = super::agent::now_text().unwrap_or_else(|| "unknown".into());
    {
        let mut h = HISTORY.lock();
        if let Some(last) = h.last_mut() {
            last.content = format!("[now: {}]\n{}", now, question);
        }
        if let Some((name, args, result)) = &tool {
            h.push(Msg::new("assistant", &format!("{}<tool_call>\n{{\"name\": \"{}\", \"arguments\": {}}}\n</tool_call>", prefill, name, args)));
            h.push(Msg::new("tool", &result.chars().take(900).collect::<String>()));
        }
        h.push(Msg::new("assistant", &format!("{}{}", prefill, reply)));
    }
    super::agent::log_chat(format!("{}\tuser\t{}", now, question.replace('\n', " ")));
    super::agent::log_chat(format!("{}\tassistant\t{}\t[reflex{}]", now, reply.replace('\n', " "), tool.as_ref().map(|t| format!(": {}", t.0)).unwrap_or_default()));
    *LAST_QA.lock() = Some((question.to_string(), reply.clone()));
    crate::info!("llm: reflex {:?} in {} ms", rx.act, ms() - t0);
    super::set_live(None);
    post(Entry::new(Kind::Ai, title, lines_of(&reply, Some(format!("instant (no model)  ·  {} ms", ms() - t0)))));
    true
}

/// Text from the model for a separate prompt (the chat's session is reset
/// and its cached prefix restored afterwards). Greedy: for programs.
fn gen_plain(pool: &CorePool, l: &mut Loaded, system: &str, user: &str, max: usize, stop: &dyn Fn() -> bool) -> Option<String> {
    let msgs = vec![Msg::new("system", system), Msg::new("user", user)];
    let ids = l.m.tok.encode(&chat::render(&l.m.tok, &msgs, false), true);
    l.s.reset();
    let ad = l.adapter.as_ref().map(|a| &a.1 as &dyn aios_engine::qwen3::Adapter);
    let out = l.m.forward_with(pool, &mut l.s, &ids, false, ad).ok().and_then(|lg| aios_engine::spec::decode(pool, &l.m, &mut l.s, ad, lg, max, &|_| {}, &mut |lg, _| aios_engine::sampler::argmax(lg), stop));
    let text = out.map(|o| l.m.tok.decode(&o));
    l.s.reset();
    if let Some((b, k, _)) = l.prefix.as_ref().map(|p| (p.0.clone(), p.1, p.2)) {
        let _ = l.s.load_prefix(&b, k);
    }
    text
}

/// A recipe of method "program": the model writes a JavaScript program for
/// the question, AI-OS runs it in the sandbox (one retry with the error).
/// (program, its output)
fn program(pool: &CorePool, l: &mut Loaded, question: &str, r: &aios_engine::kpack::Recipe, lang: &str, stop: &dyn Fn() -> bool) -> Option<(String, String)> {
    let system = "You write short JavaScript programs that compute the exact answer to a question. Reply with only one ```js code block and nothing else. The program declares the given values, computes step by step with clear variable names, and prints the final result with console.log. No input, no network, no files, no external libraries.";
    let mut user = format!("Method: {}\n", r.title);
    for (i, st) in r.steps.iter().enumerate() {
        user.push_str(&format!("{}. {}\n", i + 1, st));
    }
    if !r.pitfalls.is_empty() {
        user.push_str(&format!("Avoid: {}\n", r.pitfalls.join("; ")));
    }
    for e in r.examples.iter().take(2) {
        user.push_str(&format!("\nQuestion: {}\n```js\n{}\n```\n", e.q, e.work.trim()));
    }
    user.push_str(&format!("\nQuestion: {}\n", super::kpacks::core_question(question)));
    let _ = lang;
    let mut attempt = user.clone();
    for _ in 0..2 {
        let t = gen_plain(pool, l, system, &attempt, 400, stop)?;
        let code = code_block(&t)?;
        let r = super::agent::call("run_js", &format!("{{\"code\":{}}}", crate::sys::model::esc(&code)), stop);
        let j = crate::sys::json::parse(&r).ok()?;
        let ok = matches!(j.get("ok"), Some(crate::sys::json::Node { v: crate::sys::json::Value::Bool(true), .. }));
        if ok {
            // the sandbox gives the printed lines as an array
            let log = j.get("log").map(|v| v.arr().iter().filter_map(|x| x.str()).collect::<Vec<_>>().join("\n")).unwrap_or_default().trim().to_string();
            let val = j.get("value").and_then(|v| v.str()).unwrap_or("").trim().to_string();
            let out = if !log.is_empty() { log } else { val };
            if !out.is_empty() && out != "undefined" {
                crate::info!("llm: program for \"{}\" printed {}", question.chars().take(60).collect::<String>(), out.chars().take(80).collect::<String>());
                return Some((code, out.chars().take(600).collect()));
            }
        }
        let e = j.get("error").and_then(|v| v.str()).unwrap_or("it printed nothing").to_string();
        crate::info!("llm: program failed: {}", e.chars().take(120).collect::<String>());
        attempt = format!("{}\nThis program failed:\n```js\n{}\n```\nError: {}\nWrite a corrected program.", user, code, e);
    }
    None
}

/// The code of the first ``` block (or all of the text if it has none and
/// looks like code).
fn code_block(t: &str) -> Option<String> {
    let t = t.trim();
    if let Some(i) = t.find("```") {
        let rest = &t[i + 3..];
        let rest = rest.split_once('\n').map(|x| x.1).unwrap_or(rest);
        let end = rest.find("```").unwrap_or(rest.len());
        let c = rest[..end].trim().to_string();
        return if c.is_empty() { None } else { Some(c) };
    }
    if t.contains("console.log") { Some(t.to_string()) } else { None }
}

/// The file a request asks the answer to be saved in: "... ja lisa see
/// faili test2.txt", "save it to notes/x.md". Only a named .txt/.md file
/// with a save verb; a bare name goes to /aios/notes.
fn save_target(q: &str) -> Option<String> {
    let l = q.to_lowercase();
    let verb = ["lisa", "salvesta", "kirjuta", "pane", "add", "save", "write", "append", "put"].iter().any(|v| l.split(|c: char| !c.is_alphanumeric()).any(|w| w == *v));
    if !verb {
        return None;
    }
    let name = q.split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '„' || c == '”' || c == '(' || c == ')' || c == ',')
        .map(|w| w.trim_end_matches(['.', '!', '?', ':', ';']))
        .find(|w| (w.ends_with(".txt") || w.ends_with(".md")) && w.len() > 4 && !w.contains(".."))?;
    Some(if name.contains('/') || name.contains(':') { name.to_string() } else { format!("/aios/notes/{}", name) })
}

/// Facts saved from the last answer's lookup ('llm bad' removes them).
pub static LAST_LOOKUP: IrqLock<Vec<u32>> = IrqLock::new(Vec::new());

/// The last question and answer, for 'llm good' / 'llm bad'.
pub static LAST_QA: IrqLock<Option<(String, String)>> = IrqLock::new(None);
/// The tools the last model answer used (a package exam records them).
pub static LAST_TOOLS: IrqLock<Vec<String>> = IrqLock::new(Vec::new());

/// The language of a question: Some("et"), Some("en") or None (unclear).
/// Estonian unless common English words are there ("on" and "is" are
/// words of both: "on a 9 V battery" is English).
fn question_lang(q: &str) -> Option<&'static str> {
    let l = format!(" {} ", q.to_lowercase());
    let english = [" the ", " how ", " what ", " is ", " are ", " do ", " does ", " you ", " i ", " my ", " can ", " please ", " which ", " why ", " need ", " for "].iter().filter(|w| l.contains(*w)).count();
    let estonian = aios_engine::reflex::is_estonian(q);
    if estonian && english < 2 {
        Some("et")
    } else if english > 0 {
        Some("en")
    } else if estonian {
        Some("et")
    } else {
        None
    }
}

fn chat(pool: &CorePool, l: &mut Loaded, _msgs: &[Msg], think: bool, max_tokens: usize) {
    let meter = super::episodes::start();
    let model_name = l.m.cfg.name.clone();
    let title = format!("Juku  ({}, local)", short_model(&l.m.cfg.name));
    set(|s| {
        s.state = "busy".into();
        s.detail = "reading the prompt".into();
        s.requests += 1;
    });
    let stop = || CANCEL.load(Ordering::Relaxed) || !cores::RUN.load(Ordering::Acquire);
    // the latest user message gets the time and the relevant memory facts;
    // it is stored that way so the next turn's prompt shares the prefix
    let question = _msgs.last().map(|m| m.content.clone()).unwrap_or_default();
    HISTORY.lock().push(Msg::new("user", &question));
    LAST_LOOKUP.lock().clear();
    // routine requests: act at once, no model
    if crate::sys::config::get("ai_reflex").map(|v| v != "off").unwrap_or(true) {
        if let Some(rx) = aios_engine::reflex::reflex(&question) {
            if reflex(l, &title, &question, rx, think, &stop) {
                super::episodes::record(meter, super::episodes::Done { tier: "reflex", juhan: "general", model: &model_name, tools: &[], memory: false, tok_in: 0, tok_out: 0, outcome: "answered", question: &question, answer: &LAST_QA.lock().as_ref().map(|x| x.1.clone()).unwrap_or_default() });
                return;
            }
        }
    }
    // tier 2: a skill that recognises the question answers it at once,
    // without the model; otherwise the skills that fit go into the prompt
    let mut skill_hints: Vec<String> = Vec::new();
    if !think && crate::sys::config::get("ai_skills").map(|v| v != "off").unwrap_or(true) {
        let lang = question_lang(&question).unwrap_or("en");
        let t0 = ms();
        let r = super::agent::call("skill_answer", &format!("{{\"q\":{},\"lang\":\"{}\"}}", crate::sys::model::esc(&question), lang), &stop);
        if let Ok(j) = crate::sys::json::parse(&r) {
            if let (Some(name), Some(answer)) = (j.get("skill").and_then(|v| v.str()), j.get("answer").and_then(|v| v.str())) {
                let (name, answer) = (name.to_string(), answer.to_string());
                let now = super::agent::now_text().unwrap_or_else(|| "unknown".into());
                super::agent::log_chat(format!("{}\tuser\t{}", now, question.replace('\n', " ")));
                super::agent::log_chat(format!("{}\tassistant\t{}\t[skill {}]", now, answer.replace('\n', " "), name));
                HISTORY.lock().push(Msg::new("assistant", &answer));
                *LAST_QA.lock() = Some((question.clone(), answer.clone()));
                let tools = vec![name.clone()];
                super::episodes::record(meter, super::episodes::Done { tier: "skill", juhan: "general", model: &model_name, tools: &tools, memory: false, tok_in: 0, tok_out: 0, outcome: "answered", question: &question, answer: &answer });
                super::set_live(None);
                post(Entry::new(Kind::Ai, &title, lines_of(&answer, Some(format!("answered by the skill '{}' in {} ms, without the language model", name, ms() - t0)))));
                set(|s| s.state = "ready".into());
                return;
            }
            skill_hints = j.get("hints").map(|h| h.arr().iter().filter_map(|x| x.str().map(String::from)).collect()).unwrap_or_default();
        }
    }
    // the routed Juhan's engine: an exact answer without the model, or
    // exact facts (computed, looked up, measured) for the model's prompt
    let mut engine_facts: Vec<String> = Vec::new();
    let mut engine_id = String::new();
    if !think && super::jengines::enabled() && crate::sys::config::get("ai_juhans").map(|v| v != "off").unwrap_or(true) {
        let js = aios_engine::juhan::builtin();
        let (i, _) = aios_engine::juhan::route(&question, &js);
        let id = js[i].id.clone();
        {
            let lang = question_lang(&question).unwrap_or("en");
            let t0 = ms();
            super::set_live(Some(Entry::new(Kind::Ai, &title, vec![format!("{}: checking with the specialists' tools...", js[i].name)])));
            let r = super::agent::call("juhan_pre", &format!("{{\"juhan\":{},\"q\":{},\"lang\":\"{}\"}}", crate::sys::model::esc(&id), crate::sys::model::esc(&question), lang), &stop);
            if let Ok(j) = crate::sys::json::parse(&r) {
                let probes = j.get("probes").and_then(|v| v.num()).unwrap_or(0.0) as usize;
                if let Some(answer) = j.get("answer").and_then(|v| v.str()).map(String::from) {
                    let id = j.get("engine").and_then(|v| v.str()).unwrap_or(&id).to_string();
                    let name = js.iter().find(|x| x.id == id).map(|x| x.name.clone()).or_else(|| super::kpacks::engine_name(&id)).unwrap_or_else(|| id.clone());
                    let now = super::agent::now_text().unwrap_or_else(|| "unknown".into());
                    super::agent::log_chat(format!("{}\tuser\t{}", now, question.replace('\n', " ")));
                    super::agent::log_chat(format!("{}\tassistant\t{}\t[engine {}]", now, answer.replace('\n', " "), id));
                    HISTORY.lock().push(Msg::new("assistant", &answer));
                    *LAST_QA.lock() = Some((question.clone(), answer.clone()));
                    crate::info!("llm: engine {} answered", id);
                    let tools = vec![format!("engine:{}", id)];
                    *LAST_TOOLS.lock() = tools.clone();
                    super::episodes::record(meter, super::episodes::Done { tier: "engine", juhan: &id, model: &model_name, tools: &tools, memory: false, tok_in: 0, tok_out: 0, outcome: "answered", question: &question, answer: &answer });
                    super::set_live(None);
                    let how = if probes > 0 { format!(", {} measurement{}", probes, if probes == 1 { "" } else { "s" }) } else { String::new() };
                    let title = format!("Juku · {}  (its tools, no language model)", name);
                    post(Entry::new(Kind::Ai, &title, lines_of(&answer, Some(format!("answered by the {} engine in {} ms{}, without the language model", name, ms() - t0, how)))));
                    set(|s| s.state = "ready".into());
                    return;
                }
                engine_facts = j.get("facts").map(|h| h.arr().iter().filter_map(|x| x.str().map(String::from)).collect()).unwrap_or_default();
                if super::jengines::has(&id) {
                    engine_id = id;
                }
            }
        }
    }
    // knowledge packages: passages that fit the question, and a recipe
    // (a method with worked examples) for its kind of question
    let mut pkg_facts: Vec<String> = Vec::new();
    let mut pkg_tools: Vec<String> = Vec::new();
    // a package program already computed the answer exactly: a further tool
    // round on top of it garbled answers on the exam (7 of 7 losses)
    let mut program_out: Option<String> = None;
    if !think {
        let lang = question_lang(&question).unwrap_or("en");
        let h = super::kpacks::help(&question, lang);
        pkg_facts = h.facts;
        if !pkg_facts.is_empty() {
            pkg_tools.push("library".into());
        }
        if let Some((pkg, r)) = h.recipe {
            pkg_tools.push(format!("recipe:{}", r.id));
            let mut text = aios_engine::kpack::recipe_prompt(&r, &pkg);
            if r.method == aios_engine::kpack::Method::Program {
                super::set_live(Some(Entry::new(Kind::Ai, &title, vec![format!("{}: writing a program to compute it...", r.title)])));
                match program(pool, l, &question, &r, lang, &stop) {
                    Some((code, out)) => {
                        pkg_tools.push("program".into());
                        program_out = Some(out.trim().to_string());
                        text = format!("{}\n\nAI-OS ran this program for the question:\n```js\n{}\n```\nIts output: {}\nThe output is exact if the program models the question correctly: check that it does. {}", text, code.trim(), out.trim(), super::kpacks::steps_instruction(lang));
                    }
                    None => text = format!("{}\n{}", text, super::kpacks::steps_instruction(lang)),
                }
            } else if r.method == aios_engine::kpack::Method::Steps {
                text = format!("{}\n{}", text, super::kpacks::steps_instruction(lang));
            }
            pkg_facts.push(text);
        }
    }
    // the same question answered before, and its answer cannot have changed
    if crate::sys::config::get("ai_cache").map(|v| v != "off").unwrap_or(true) && !QUIET.load(Ordering::Relaxed) {
        if let Some((origin, when, answer)) = super::episodes::cached(&question) {
            let now = super::agent::now_text().unwrap_or_else(|| "unknown".into());
            super::agent::log_chat(format!("{}\tuser\t{}", now, question.replace('\n', " ")));
            super::agent::log_chat(format!("{}\tassistant\t{}\t[from memory]", now, answer.replace('\n', " ")));
            HISTORY.lock().push(Msg::new("assistant", &answer));
            *LAST_QA.lock() = Some((question.clone(), answer.clone()));
            let tools = vec![format!("cache:{}", origin)];
            super::episodes::record(meter, super::episodes::Done { tier: "cache", juhan: "general", model: &model_name, tools: &tools, memory: false, tok_in: 0, tok_out: 0, outcome: "answered", question: &question, answer: &answer });
            super::set_live(None);
            post(Entry::new(Kind::Ai, &title, lines_of(&answer, Some(format!("from memory: answered on {}  ·  'llm bad' if it is wrong", when)))));
            set(|s| s.state = "ready".into());
            return;
        }
    }
    super::set_live(Some(Entry::new(Kind::Ai, &title, vec!["thinking...".into()])));
    fact_embeddings(pool, l);
    let facts = if l.embs.is_empty() {
        String::new()
    } else {
        let q = l.m.embed(pool, &question);
        super::knowledge::search_hybrid(&question, &q, &l.embs, 3)
    };
    let used_memory = !facts.trim().is_empty();
    let mut looked_up = false;
    // asked about earlier conversations: the matching exchanges from the log
    let facts = if aios_engine::reflex::wants_recall(&question) {
        let r = super::agent::recall(&question, 3);
        if r.is_empty() {
            format!("{}{}No earlier conversation about this was found in the chat log.", facts, if facts.is_empty() { "" } else { "\n" })
        } else {
            let mut f = facts;
            f.push_str(if f.is_empty() { "Earlier conversations from the chat log:" } else { "\nEarlier conversations from the chat log:" });
            for (when, q, a) in r {
                f.push_str(&format!("\n- {}: the user asked \"{}\"; the answer was \"{}\"", when, q, a));
            }
            f
        }
    } else {
        facts
    };
    // a knowledge question about a name or a concept: look it up first (a
    // small model rarely knows what it does not know, and invents)
    let facts = match aios_engine::reflex::lookup_topic(&question).filter(|_| crate::sys::config::get("ai_lookup").map(|v| v != "off").unwrap_or(true)) {
        Some(topic) => {
            super::set_live(Some(Entry::new(Kind::Ai, &title, vec!["looking it up...".into()])));
            let lang = if aios_engine::reflex::is_estonian(&question) { "et" } else { "en" };
            let args = format!("{{\"query\":\"{}\",\"lang\":\"{}\"}}", topic.replace(['"', '\\'], ""), lang);
            let r = super::agent::call("encyclopedia", &args, &stop);
            if r.is_empty() || r.starts_with("error") {
                facts
            } else {
                looked_up = true;
                // learn from it: the article's first sentences become facts
                // (the answer below is not stored: it may contain mistakes)
                if let Some((head, text)) = r.split_once("\": ") {
                    let title = head.split_once(", \"").map(|x| x.1).unwrap_or("");
                    let new = aios_engine::memory::source_facts(title, text, 3);
                    let ids = super::knowledge::add_from_source(&new, &format!("Wikipedia: {}", title));
                    if !ids.is_empty() {
                        crate::info!("llm: learned {} facts from Wikipedia \"{}\" (facts {:?})", ids.len(), title, ids);
                    }
                    *LAST_LOOKUP.lock() = ids;
                }
                format!("{}{}{} -- answer from this text; do not add facts that are not in it.", facts, if facts.is_empty() { "" } else { "\n" }, r)
            }
        }
        None => facts,
    };
    let facts = if skill_hints.is_empty() {
        facts
    } else {
        format!("{}{}Skills that may fit (call run_skill with the name and args): {}", facts, if facts.is_empty() { "" } else { "\n" }, skill_hints.join("; "))
    };
    let facts = if engine_facts.is_empty() {
        facts
    } else {
        format!("{}{}{}", facts, if facts.is_empty() { "" } else { "\n" }, engine_facts.join("\n"))
    };
    let facts = if pkg_facts.is_empty() {
        facts
    } else {
        format!("{}{}{}", facts, if facts.is_empty() { "" } else { "\n" }, pkg_facts.join("\n"))
    };
    let now = super::agent::now_text().unwrap_or_else(|| "unknown".into());
    {
        // a 4B model often answers Estonian questions in English, and the
        // adapter trained on Estonian packages answers English ones in Estonian
        let lang = match question_lang(&question) {
            Some("et") => "[The user writes in Estonian: answer in Estonian.]\n",
            Some(_) => "[The user writes in English: answer in English.]\n",
            None => "",
        };
        let mut h = HISTORY.lock();
        if let Some(last) = h.last_mut() {
            last.content = format!("[now: {}]\n{}{}{}{}", now, if facts.is_empty() { "" } else { "[" }, facts.trim_end(), if facts.is_empty() { "" } else { "]\n" }, format!("{}{}", lang, question));
        }
    }
    super::agent::log_chat(format!("{}\tuser\t{}", now, question.replace('\n', " ")));
    let mut system = chat_system(&l.m.cfg.name);
    // a model whose context cannot hold the instructions gets a short version
    // (warm() said so when it loaded)
    if l.prefix.is_none() && l.m.tok.encode(&system, true).len() + 512 > l.s.ctx {
        system = String::from("You are Juku, the built-in AI of AI-OS. Answer briefly.");
    }
    // the Juhan for this request (phase C): native routing by keywords; its
    // role goes after the system prompt, which the session then holds
    // (processed without the adapter, cached on disk per Juhan)
    let (juhan_id, juhan_name) = if l.prefix.is_some() && crate::sys::config::get("ai_juhans").map(|v| v != "off").unwrap_or(true) {
        let js = aios_engine::juhan::builtin();
        let (mut i, _) = aios_engine::juhan::route(&question, &js);
        let last = LAST_JUHAN.lock().clone();
        let earlier = HISTORY.lock().len() > 1;
        if earlier {
            match js.iter().position(|j| j.id == last) {
                // a follow-up with no topic words of its own ("and in
                // English?") stays with the Juhan of the conversation
                Some(k) if js[i].id == "general" => i = k,
                // another specialist: a new topic. The new role changes the
                // system prompt, so the old turns would be read again (about
                // a minute for a few turns); start afresh instead
                Some(k) if k != i => {
                    let mut h = HISTORY.lock();
                    let keep = h.pop();
                    h.clear();
                    h.extend(keep);
                    crate::info!("juhan: {} -> {}: a new topic, the conversation starts afresh", last, js[i].id);
                }
                _ => {}
            }
        }
        *LAST_JUHAN.lock() = js[i].id.clone();
        system = aios_engine::juhan::system(&system, &js[i]);
        juhan_system(pool, l, &system);
        (js[i].id.clone(), js[i].name.clone())
    } else {
        ("general".to_string(), "General".to_string())
    };
    let title = if juhan_id == "general" { title } else { format!("Juku · {}  ({}, local)", juhan_name, short_model(&l.m.cfg.name)) };
    let ad = l.adapter.as_ref().map(|a| &a.1 as &dyn aios_engine::qwen3::Adapter);
    let params = if think {
        Params::thinking()
    } else {
        // steadier tool decisions than Qwen's default 0.7 (measured)
        let mut p = Params::chat();
        p.temperature = crate::sys::config::get("llm_temp").and_then(|v| v.parse().ok()).unwrap_or(0.3);
        p
    };
    let mut smp = Sampler::new(params, crate::arch::rdtsc());
    let lookup = crate::sys::config::get("ai_guess").map(|v| v != "off").unwrap_or(true);
    aios_engine::spec::LOOKUP.store(lookup, Ordering::Relaxed);
    let mut sb = aios_engine::spec::Budget::new(aios_engine::spec::K_MIN.load(Ordering::Relaxed), aios_engine::spec::K_MAX.load(Ordering::Relaxed).min(aios_engine::train::SMALL_BATCH - 2));
    let tc_tok = l.m.tok.token_id("<tool_call>");
    let ban_foreign = !question.chars().any(chat::foreign_script);
    let mut used: Vec<String> = Vec::new();
    let mut prev: Vec<String> = Vec::new();
    let prefill = if !think && l.m.tok.hybrid_think { "<think>\n\n</think>\n\n" } else { "" };
    let mut tools_used: Vec<String> = pkg_tools.clone();
    let turn_start = HISTORY.lock().len().saturating_sub(1);
    let (mut n, mut new_prompt, mut t_prompt) = (0usize, 0usize, 0u64);
    let t_start = ms();
    let mut stopped = "";
    let mut answer = String::new();
    let mut no_tools = program_out.is_some();
    let mut checked = false;
    for round in 0..4 {
        let allow = chat::tools_allowed(round, &prev) && !no_tools;
        // render; drop the oldest turns if the conversation outgrew the context
        let ids = loop {
            let mut full = vec![Msg::new("system", &system)];
            full.extend(HISTORY.lock().iter().cloned());
            let ids = l.m.tok.encode(&chat::render(&l.m.tok, &full, think), true);
            if ids.len() + 256 < l.s.ctx {
                break Some(ids);
            }
            let mut h = HISTORY.lock();
            if h.len() <= 1 {
                break None;
            }
            h.remove(0);
            while h.len() > 1 && h[0].role != "user" {
                h.remove(0);
            }
        };
        let Some(ids) = ids else {
            super::set_live(None);
            reset();
            post(Entry::new(Kind::Warn, &title, vec![format!("that message does not fit the {}-token context", l.s.ctx)]));
            super::episodes::record(meter, super::episodes::Done { tier: "model", juhan: &juhan_id, model: &model_name, tools: &tools_used, memory: used_memory, tok_in: new_prompt, tok_out: n, outcome: "error", question: &question, answer: "" });
            return;
        };
        let common = l.s.tokens.iter().zip(ids.iter()).take_while(|(a, b)| a == b).count().min(ids.len().saturating_sub(1));
        l.s.truncate(common);
        let t0 = ms();
        let mut logits = match l.m.forward_with(pool, &mut l.s, &ids[common..], false, ad) {
            Ok(v) => v,
            Err(e) => {
                super::set_live(None);
                post(Entry::new(Kind::Error, &title, vec![e]));
                super::episodes::record(meter, super::episodes::Done { tier: "model", juhan: &juhan_id, model: &model_name, tools: &tools_used, memory: used_memory, tok_in: new_prompt, tok_out: n, outcome: "error", question: &question, answer: "" });
                return;
            }
        };
        t_prompt += ms() - t0;
        new_prompt += ids.len() - common;
        set(|s| s.detail = "writing".into());
        let mut out = Utf8Stream::default();
        let mut text = String::new();
        let mut last_ui = 0;
        let budget = max_tokens.saturating_sub(n).max(64);
        let mut k = 0;
        if allow && round == 0 {
            if let Some(tool) = chat::obvious_tool(&question) {
                let pre = format!("<tool_call>\n{{\"name\": \"{}\", \"arguments\": {{", tool);
                let pids = l.m.tok.encode(&pre, true);
                if let Ok(v) = l.m.forward_with(pool, &mut l.s, &pids, false, ad) {
                    logits = v;
                    text.push_str(&pre);
                    k = 1;
                }
            }
        }
        let calltok = if allow { Vec::new() } else { l.calltok.clone() };
        let foreign = if ban_foreign { l.foreign.clone() } else { Vec::new() };
        let mask = |lg: &mut [f32]| {
            for &t in calltok.iter().chain(foreign.iter()) {
                lg[t as usize] = f32::NEG_INFINITY;
            }
        };
        // a token already drawn from checked logits (prompt lookup)
        let mut next: Option<u32> = None;
        while k < budget {
            if stop() {
                stopped = " (stopped)";
                break;
            }
            let t = match next.take() {
                Some(x) => x,
                None => {
                    mask(&mut logits);
                    // with tools barred the model, wanting a call, would
                    // otherwise end at once with an empty answer
                    if !allow && k == 0 {
                        for &e in l.m.tok.eot.iter() {
                            logits[e as usize] = f32::NEG_INFINITY;
                        }
                    }
                    // a 1.7B model often says "let me check" instead of
                    // checking: start with a tool call when the model itself
                    // gives one real probability (an obvious tool was already
                    // prefilled above)
                    let nudge = allow && round == 0 && k == 0 && tc_tok.map(|tc| aios_engine::sampler::prob(&logits, tc as usize) >= 0.08).unwrap_or(false);
                    if nudge {
                        tc_tok.unwrap()
                    } else {
                        smp.sample(&mut logits, &l.s.tokens)
                    }
                }
            };
            if l.m.tok.eot.contains(&t) {
                let _ = l.m.forward_with(pool, &mut l.s, &[t], false, ad);
                break;
            }
            k += 1;
            text.push_str(&out.push(l.m.tok.piece(t)));
            if l.s.pos + 1 >= l.s.ctx {
                stopped = " (context full)";
                break;
            }
            // prompt lookup (phase D): guess the tokens after `t` from the
            // conversation, check them in the same pass; a guess is kept
            // only when the sampler, drawing as always, picks it
            let room = budget.saturating_sub(k).min(l.s.ctx.saturating_sub(l.s.pos + 2));
            let guess = if lookup && room > 0 {
                let mut h = l.s.tokens.clone();
                h.push(t);
                aios_engine::spec::lookup(&h, sb.k.min(room), aios_engine::spec::NGRAM_MAX.load(Ordering::Relaxed), aios_engine::spec::NGRAM_MIN.load(Ordering::Relaxed), &l.m.tok.eot)
            } else {
                Vec::new()
            };
            let base = l.s.pos;
            let mut feed = vec![t];
            feed.extend_from_slice(&guess);
            let mut rows = match l.m.forward_with(pool, &mut l.s, &feed, !guess.is_empty(), ad) {
                Ok(v) => v,
                Err(_) => break,
            };
            if guess.is_empty() {
                logits = rows;
            } else {
                let v = l.m.cfg.vocab;
                let (kept, nx) = {
                    let hist = &l.s.tokens;
                    aios_engine::spec::verify(&mut rows, v, &guess, &mut |row, j| {
                        mask(row);
                        smp.sample(row, &hist[..base + 1 + j])
                    })
                };
                sb.record(guess.len(), kept);
                for &g in &guess[..kept] {
                    k += 1;
                    text.push_str(&out.push(l.m.tok.piece(g)));
                }
                l.s.truncate(base + 1 + kept);
                match nx {
                    Some(x) => next = Some(x),
                    None => logits = rows[kept * v..(kept + 1) * v].to_vec(),
                }
            }
            if ms() - last_ui > 80 {
                last_ui = ms();
                let v = visible(&text);
                let shown = if text.contains("<tool_call>") { format!("{}\n({}...)", v, "preparing a tool call") } else { v };
                super::set_live(Some(Entry::new(Kind::Ai, &title, lines_of(shown.trim(), None))));
            }
        }
        n += k;
        HISTORY.lock().push(Msg::new("assistant", &format!("{}{}", prefill, text)));
        let raw = chat::tool_calls(&text);
        let get = |c: &str| -> Option<(String, String)> {
            let j = crate::sys::json::parse(c).ok()?;
            let name = j.get("name").and_then(|v| v.str())?.to_string();
            let args = j.get("arguments").map(|a| a.raw(c).to_string()).unwrap_or_else(|| "{}".into());
            Some((name, args))
        };
        let mut calls = chat::screen_calls(&raw, &question, &used, &get);
        // a web address given to open_app means "read this page" (and show it)
        for c in calls.iter_mut() {
            if c.name == "open_app" && (c.args.contains("\"http") || c.args.contains("www.")) {
                if let Some(u) = crate::sys::json::parse(&c.args).ok().and_then(|j| j.get("path").and_then(|v| v.str()).map(String::from)) {
                    crate::ui::desk::request(crate::ui::desk::DeskReq::OpenUrl(u.clone()));
                    c.name = "read_web_page".into();
                    c.args = format!("{{\"url\":{}}}", crate::sys::model::esc(&u));
                }
            }
        }
        // after a search, the only follow-up is reading one of the results,
        // or saving what was found when the user asked for that ("search
        // a recipe and add it to test1.txt"; on the machine the save was
        // refused and the answer claimed it was done)
        if round > 0 {
            let lq = question.to_lowercase();
            let save = ["file", "save", "write", "note", "fail", "salvesta", "kirjuta", "lisa", "märge", "märkme", ".txt", ".md"].iter().any(|w| lq.contains(w));
            calls.retain(|c| c.name == "read_web_page" || (save && (c.name == "write_file" || c.name == "make_note")));
        }
        let shown = visible(match text.find("</think>") {
            Some(i) => &text[i + 8..],
            None => &text,
        });
        if !shown.is_empty() {
            answer = plain(&shown);
        }
        // the Juhan engine checks the final answer once; a problem it finds
        // goes back to the model for one more round
        if raw.is_empty() && stopped.is_empty() && !shown.is_empty() && !engine_id.is_empty() && !checked && round < 3 {
            checked = true;
            let lang = question_lang(&question).unwrap_or("en");
            let r = super::agent::call("juhan_check", &format!("{{\"juhan\":{},\"q\":{},\"answer\":{},\"lang\":\"{}\"}}", crate::sys::model::esc(&engine_id), crate::sys::model::esc(&question), crate::sys::model::esc(&answer), lang), &stop);
            if !r.trim().is_empty() {
                crate::info!("engines: {} check: {}", engine_id, r);
                tools_used.push(format!("check:{}", engine_id));
                // the answer is already in the history (pushed above)
                HISTORY.lock().push(Msg::new("user", &format!("[AI-OS check of your answer: {}. Answer the question again, correctly, without mentioning this check.]", r.trim())));
                prev = vec!["(check)".into()];
                no_tools = true;
                continue;
            }
        }
        if raw.is_empty() || (calls.is_empty() && !allow) || round == 3 || !stopped.is_empty() {
            break;
        }
        if calls.is_empty() {
            // a call we refuse: discard it and let the model answer without
            // tools (an error message would only make it talk about tools)
            crate::info!("llm: refused tool call {}", raw.first().map(|r| r.chars().take(160).collect::<String>()).unwrap_or_default());
            HISTORY.lock().pop();
            prev = vec!["(refused)".into()];
            no_tools = true;
            continue;
        }
        prev = calls.iter().map(|c| c.name.clone()).collect();
        for c in calls {
            set(|s| s.detail = super::agent::activity(&c.name).into());
            super::set_live(Some(Entry::new(Kind::Ai, &title, vec![format!("{}...", super::agent::activity(&c.name))])));
            tools_used.push(c.name.clone());
            used.push(c.name.clone());
            let mut r = super::agent::call(&c.name, &c.args, &stop);
            if r.len() > 6000 {
                let mut cut = 6000;
                while !r.is_char_boundary(cut) {
                    cut -= 1;
                }
                r.truncate(cut);
                r.push_str("\n[truncated]");
            }
            HISTORY.lock().push(Msg::new("tool", &r));
        }
    }
    // keep this turn's tool calls but only the start of each result: the
    // model needs to know what it did (paths, links) in later turns, but
    // long tool output confuses a small model and fills the context
    // still nothing after a package program: its output is the answer
    if answer.trim().is_empty() && stopped.is_empty() {
        if let Some(out) = program_out.as_ref().filter(|o| !o.is_empty()) {
            crate::info!("know: no answer from the model, the program's output is the answer");
            answer = format!("{}: {}", if question_lang(&question) == Some("et") { "Vastus" } else { "Answer" }, out);
        }
    }
    {
        let mut h = HISTORY.lock();
        if h.len() > turn_start + 1 {
            for m in h[turn_start + 1..].iter_mut() {
                if m.role == "tool" && m.content.len() > 900 {
                    let mut cut = 900;
                    while !m.content.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    m.content.truncate(cut);
                    m.content.push_str("\n[...]");
                }
            }
            let last_is_answer = h.last().map(|m| m.role == "assistant" && !m.content.contains("<tool_call>")).unwrap_or(false);
            if !last_is_answer {
                h.push(Msg::new("assistant", &format!("{}{}", prefill, if answer.is_empty() { "(no answer)" } else { &answer })));
            }
        }
    }
    // "search a recipe and add it to test2.txt": the model often answers
    // without the last step (seen on the machine). The request names the
    // file and asks for it, so AI-OS saves the answer itself and says so.
    if let Some(path) = save_target(&question).filter(|_| !QUIET.load(Ordering::Relaxed) && !answer.trim().is_empty() && !tools_used.iter().any(|t| t == "write_file" || t == "make_note")) {
        let (vol, p) = crate::fs::parse_path(&path);
        let old = crate::fs::read(vol, &p).ok().map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let text = if old.trim().is_empty() { format!("{}\n", answer.trim()) } else { format!("{}\n\n{}\n", old.trim_end(), answer.trim()) };
        match crate::fs::write_versioned(vol, &p, text.as_bytes(), false) {
            Ok(_) => {
                crate::ui::desk::request(crate::ui::desk::DeskReq::FilesChanged);
                crate::info!("llm: saved the answer to {} (the request asked for it)", p);
                tools_used.push("write_file".into());
                answer.push_str(&if question_lang(&question) == Some("et") { format!("\n\n(AI-OS salvestas selle vastuse faili {}.)", p) } else { format!("\n\n(AI-OS saved this answer to {}.)", p) });
            }
            Err(e) => crate::info!("llm: could not save the answer to {}: {}", p, e),
        }
    }
    // a small model sometimes says it did something it did not do
    let claims = ["has been saved", "have saved", "i saved", "is saved", "has been created", "is open", "has been opened", "i opened", "salvestatud", "avatud"];
    if tools_used.is_empty() && claims.iter().any(|c| answer.to_lowercase().contains(c)) {
        answer.push_str("\n\n(Note from AI-OS: no tool was used, so nothing was actually saved or opened.)");
    } else {
        // a search was made, but no file written: "I will now update
        // test1.txt" / "on lisatud" is not true either
        let saves = ["has been saved", "have saved", "i saved", "is saved", "has been added", "i added", "i have added", "updated", "will now update", "will now add", "salvestatud", "lisatud", "lisasin", "uuendatud"];
        let wrote = tools_used.iter().any(|t| t == "write_file" || t == "make_note");
        let lq = question.to_lowercase();
        let asked = ["file", "save", "write", "note", "fail", "salvesta", "kirjuta", "lisa", "märge", "märkme", ".txt", ".md"].iter().any(|w| lq.contains(w));
        if asked && !wrote && saves.iter().any(|c| answer.to_lowercase().contains(c)) {
            answer.push_str(if question_lang(&question) == Some("et") { "\n\n(AI-OS-i märkus: faili ei kirjutatud, seega midagi ei salvestatud.)" } else { "\n\n(Note from AI-OS: no file was written, so nothing was saved.)" });
        }
    }
    let total = (ms() - t_start).max(1);
    let t_gen = total.saturating_sub(t_prompt).max(1);
    let ptps = if t_prompt > 0 { new_prompt as f32 * 1000.0 / t_prompt as f32 } else { 0.0 };
    let gtps = n as f32 * 1000.0 / t_gen as f32;
    set(|s| {
        s.prompt_tps = ptps;
        s.gen_tps = gtps;
        s.tokens_out += n as u64;
    });
    super::set_live(None);
    super::agent::log_chat(format!("{}\tassistant\t{}{}", now, answer.replace('\n', " "), if tools_used.is_empty() { String::new() } else { format!("\t[tools: {}]", tools_used.join(", ")) }));
    {
        let mut tools = tools_used.clone();
        if looked_up {
            tools.insert(0, "encyclopedia".into());
        }
        tools.dedup();
        let outcome = if !stopped.is_empty() { "stopped" } else if answer.is_empty() { "no answer" } else { "answered" };
        let tier = if tools.is_empty() { "model" } else { "model+tools" };
        super::episodes::record(meter, super::episodes::Done { tier, juhan: &juhan_id, model: &model_name, tools: &tools, memory: used_memory, tok_in: new_prompt, tok_out: n, outcome, question: &question, answer: &answer });
    }
    *LAST_QA.lock() = Some((question, answer.clone()));
    *LAST_TOOLS.lock() = tools_used.clone();
    let mut footer = format!(
        "{} tokens at {:.1} tok/s{}, prompt {} new tokens at {:.0} tok/s{}{}",
        n, gtps,
        if sb.kept > 0 { format!(" ({} guessed from the conversation)", sb.kept) } else { String::new() },
        new_prompt, ptps,
        l.adapter.as_ref().map(|a| format!(", learned v{}", a.0)).unwrap_or_default(),
        stopped
    );
    if sb.tried > 0 {
        crate::info!("llm: prompt lookup kept {}/{} guesses in {} checks", sb.kept, sb.tried, sb.passes);
    }
    if !tools_used.is_empty() {
        tools_used.dedup();
        footer = format!("used {}  ·  {}", tools_used.join(", "), footer);
    }
    post(Entry::new(Kind::Ai, &title, lines_of(if answer.is_empty() { "(no answer)" } else { &answer }, Some(footer))));
}

// ------------------------------------------------------------- learning

fn learn_set(f: impl FnOnce(&mut super::knowledge::LearnState)) {
    f(&mut super::knowledge::LEARN.lock());
}

fn stop_wanted() -> bool {
    // a game in front stops a learning run too (it starts again later)
    PREEMPT.load(Ordering::Acquire) || !cores::RUN.load(Ordering::Acquire) || crate::sys::lend::wanted()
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
    // answers the user rated good: trained as they are
    for (q, a) in kn::examples().iter().rev().take(32) {
        new.push(ex(l, q, a));
    }
    learn_set(|s| s.samples = new.len());
    learn_set(|s| s.phase = "recording what it already knows (replay)".into());
    let prompts: Vec<String> = GENERAL_PROMPTS.lines().filter_map(|q| q.strip_prefix("Q: ").map(String::from)).collect();
    // "what it knows now" is the base model plus the active adapter (the OS
    // skills and earlier learning): replay, the baseline and the new adapter
    // all start from it, so nothing learned before is thrown away
    let current = l.adapter.as_ref().map(|a| a.1.clone());
    let all = learn::replay_set_with(pool, &l.m, current.as_ref(), SYSTEM, &prompts, 48);
    if stop_wanted() {
        return finish("interrupted: you needed the AI; it will try again when the machine is idle".into());
    }
    let (replay, keep) = all.split_at(all.len() * 3 / 4);
    let text = l.m.tok.encode(GENERAL_TEXT, false);
    let eval = EvalSet { knowledge: held, retention: keep.to_vec(), text: text[..text.len().min(512)].to_vec(), ctx: 256 };
    learn_set(|s| s.phase = "measuring the base model".into());
    let base = learn::evaluate(pool, &l.m, current.as_ref(), &eval);
    let cfg = LearnCfg { steps: (new.len() * 4).clamp(20, 120), lr: 1e-4, rank: 8, replay_per_new: 2, eval_every: 10, ..LearnCfg::default() };
    learn_set(|s| {
        s.base = Some((base.knowledge, base.retention, base.ppl));
        s.budget = (base.ppl * (1.0 + cfg.max_ppl_increase), base.retention + cfg.max_retention_increase);
        s.phase = "training".into();
        s.total = cfg.steps;
    });
    let (set, verdict, _) = learn::learn_from(pool, &l.m, current.as_ref(), &new, replay, &eval, &base, &cfg, &mut |p| {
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

/// Register a trained adapter file as the next version and activate it.
fn install(l: &mut Loaded, vol: usize, path: &str, note: &str) {
    use super::knowledge::{self as kn, Version};
    let bytes = match crate::fs::read(vol, path) {
        Ok(b) => b,
        Err(e) => return post(Entry::new(Kind::Error, "learning", vec![format!("{}: {}", path, e)])),
    };
    let set = match aios_engine::train::LoraSet::from_gguf(&l.m, &bytes) {
        Ok(s) => s,
        Err(e) => return post(Entry::new(Kind::Error, "learning", vec![format!("not an adapter for {}: {}", l.m.cfg.name, e)])),
    };
    let model = l.m.cfg.name.clone();
    let mut vs = kn::versions();
    let next = vs.iter().map(|v| v.v).max().unwrap_or(0) + 1;
    if let Err(e) = kn::write_file(l.vol, &kn::adapter_path(next), &bytes) {
        return post(Entry::new(Kind::Error, "learning", vec![format!("could not save the adapter: {}", e)]));
    }
    for v in vs.iter_mut().filter(|v| v.model == model && v.status == "active") {
        v.status = "kept".into();
    }
    vs.push(Version { v: next, status: "active".into(), model, facts: Vec::new(), step: 0, knowledge: (0.0, 0.0), retention: (0.0, 0.0), ppl: (0.0, 0.0), minutes: 0.0, note: note.into() });
    let _ = kn::save_versions(vs);
    l.adapter = Some((next, set));
    post(Entry::new(Kind::Good, "learning", vec![format!("installed {} as v{} ({}); 'llm rollback' undoes it", path, next, if note.is_empty() { "adapter" } else { note })]));
}

/// Make version `v` the active one (0: the model without an adapter).
/// The registry keeps every version; only the statuses change.
fn activate(l: &mut Loaded, v: u32) -> Result<(), String> {
    use super::knowledge as kn;
    let model = l.m.cfg.name.clone();
    let mut vs = kn::versions();
    let set = if v == 0 {
        None
    } else {
        let x = vs.iter().find(|x| x.v == v && x.model == model).ok_or_else(|| format!("no version v{} for {}", v, model))?;
        if x.status == "rejected" {
            return Err(format!("v{} was rejected when it was trained", v));
        }
        Some(crate::fs::read(l.vol, &kn::adapter_path(v)).map_err(String::from).and_then(|b| aios_engine::train::LoraSet::from_gguf(&l.m, &b))?)
    };
    for x in vs.iter_mut().filter(|x| x.model == model) {
        if x.status == "active" {
            x.status = "kept".into();
        }
        if x.v == v {
            x.status = "active".into();
        }
    }
    kn::save_versions(vs)?;
    l.adapter = set.map(|s| (v, s));
    // what was computed with the old adapter is stale; the system prompt
    // (processed without an adapter) stays
    let keep = l.prefix.as_ref().map(|p| p.2).unwrap_or(0).min(l.s.pos);
    l.s.truncate(keep);
    crate::info!("llm: {} active", super::exam::name(v));
    Ok(())
}

fn exam_start(l: &Loaded, v: u32) -> Option<ExamRun> {
    if l.prefix.is_none() {
        return None; // the exam needs the chat's system prompt
    }
    let set = if v == 0 || l.adapter.as_ref().map(|a| a.0) == Some(v) {
        None
    } else {
        match crate::fs::read(l.vol, &super::knowledge::adapter_path(v)).map_err(String::from).and_then(|b| aios_engine::train::LoraSet::from_gguf(&l.m, &b)) {
            Ok(s) => Some(s),
            Err(e) => {
                crate::warn!("exam: v{} not loadable: {}", v, e);
                // a zero score keeps it from being examined again and chosen
                super::exam::record(&l.m.cfg.name, v, aios_engine::exam::Score::default());
                return None;
            }
        }
    };
    let cases = aios_engine::exam::cases(aios_engine::exam::OS_SKILLS);
    crate::info!("exam: {} starts ({} cases)", super::exam::name(v), cases.len());
    *super::exam::RUNNING.lock() = Some((v, 0, cases.len()));
    Some(ExamRun { v, cases, next: 0, score: Default::default(), set, started_ms: ms() })
}

/// One case. True when the exam is finished.
fn exam_step(pool: &CorePool, l: &mut Loaded, x: &mut ExamRun) -> bool {
    if x.next >= x.cases.len() {
        return true;
    }
    // the session must start with the system prompt as the chat has it
    // (processed without an adapter)
    let Some((bytes, key, n)) = l.prefix.as_ref().map(|p| (p.0.clone(), p.1, p.2)) else { return true };
    let system = chat_system(&l.m.cfg.name);
    // (after a Juhan's request the session holds that Juhan's prompt)
    let want = l.m.tok.encode(&format!("<|im_start|>system\n{}<|im_end|>\n", system), true);
    if l.s.tokens.len() < n || want.len() < n || l.s.tokens[..n] != want[..n] {
        if !l.s.load_prefix(&bytes, key) {
            return true;
        }
    }
    // the adapter under test: the active one, a loaded other one, or none
    let ad: Option<&dyn aios_engine::qwen3::Adapter> = if x.v == 0 {
        None
    } else if let Some(s) = x.set.as_ref() {
        Some(s)
    } else {
        l.adapter.as_ref().filter(|a| a.0 == x.v).map(|a| &a.1 as &dyn aios_engine::qwen3::Adapter)
    };
    let t0 = ms();
    let stop = || ai_wanted() || !cores::RUN.load(Ordering::Acquire);
    let c = &x.cases[x.next];
    let Some(o) = aios_engine::exam::run(pool, &l.m, &mut l.s, &system, ad, c, &stop) else {
        return false; // a question came: resume this case later
    };
    // the exam's turns are not the user's conversation
    let keep = n.min(l.s.pos);
    l.s.truncate(keep);
    x.score.add(&o);
    x.next += 1;
    *super::exam::RUNNING.lock() = Some((x.v, x.next, x.cases.len()));
    let mark = |b: bool| if b { "ok" } else { "--" };
    crate::info!(
        "exam: {} case {}/{} tool {} arg {} lang {} fact {} {} ms",
        super::exam::name(x.v),
        x.next,
        x.cases.len(),
        mark(o.tool),
        mark(o.arg.unwrap_or(true)),
        mark(o.lang),
        mark(o.fact.unwrap_or(true)),
        ms() - t0
    );
    x.next >= x.cases.len()
}

/// `llm spec [n]`: the first n exam cases with plain decoding, then with
/// prompt lookup (the active adapter, the chat's system prompt): time,
/// tokens per second, package energy and whether the answers are the same
/// (they must be: greedy decoding, exact checks).
fn spec_measure(pool: &CorePool, l: &mut Loaded, n: usize) {
    use aios_engine::spec;
    use core::sync::atomic::Ordering::Relaxed;
    let Some((bytes, key, plen)) = l.prefix.as_ref().map(|p| (p.0.clone(), p.1, p.2)) else {
        post(Entry::new(Kind::Warn, "prompt lookup", vec!["needs the chat's system prompt (a model that fits it)".into()]));
        return;
    };
    let system = chat_system(&l.m.cfg.name);
    if !l.s.load_prefix(&bytes, key) {
        return;
    }
    let cases: Vec<_> = aios_engine::exam::cases(aios_engine::exam::OS_SKILLS).into_iter().take(n.max(1)).collect();
    let ad = l.adapter.as_ref().map(|a| &a.1 as &dyn aios_engine::qwen3::Adapter);
    let stop = || CANCEL.load(Ordering::Relaxed) || !cores::RUN.load(Ordering::Acquire);
    let was = spec::LOOKUP.load(Relaxed);
    let mut runs = Vec::new();
    for on in [false, true] {
        spec::LOOKUP.store(on, Relaxed);
        for c in [&spec::TRIED, &spec::KEPT, &spec::PASSES, &spec::TOKENS] {
            c.store(0, Relaxed);
        }
        set(|s| s.detail = format!("measuring prompt lookup ({})", if on { "on" } else { "off" }));
        let (t0, e0) = (ms(), crate::sys::telemetry::energy_uj());
        let mut answers = Vec::new();
        for (i, c) in cases.iter().enumerate() {
            l.s.truncate(plen);
            let Some(o) = aios_engine::exam::run(pool, &l.m, &mut l.s, &system, ad, c, &stop) else {
                spec::LOOKUP.store(was, Relaxed);
                l.s.truncate(plen);
                post(Entry::new(Kind::Warn, "prompt lookup", vec!["stopped".into()]));
                return;
            };
            crate::info!("spec: lookup {} case {}/{}", if on { "on" } else { "off" }, i + 1, cases.len());
            answers.push(format!("{:?}|{}", o.call, o.answer));
        }
        let msec = (ms() - t0).max(1);
        let mj = match (e0, crate::sys::telemetry::energy_uj()) {
            (Some(a), Some(b)) if b > a => Some(((b - a) / 1000.0) as u64),
            _ => None,
        };
        let tok = spec::TOKENS.load(Relaxed);
        runs.push((answers, msec, mj, tok, spec::PASSES.load(Relaxed), spec::KEPT.load(Relaxed), spec::TRIED.load(Relaxed)));
    }
    spec::LOOKUP.store(was, Relaxed);
    l.s.truncate(plen);
    let same = runs[0].0.iter().zip(&runs[1].0).filter(|(a, b)| a == b).count();
    let mut lines = Vec::new();
    for (i, r) in runs.iter().enumerate() {
        let per = r.2.map(|mj| format!(", {} ({:.1} J per 100 tokens)", super::episodes::wh(mj), mj as f64 / r.3.max(1) as f64 / 10.0)).unwrap_or_default();
        lines.push(format!(
            "lookup {}: {} tokens in {:.1} s ({:.2} tok/s, prompts included), {} passes{}{}",
            if i == 0 { "off" } else { "on" },
            r.3,
            r.1 as f64 / 1000.0,
            r.3 as f64 * 1000.0 / r.1 as f64,
            r.4,
            if r.6 > 0 { format!(", guesses kept {}/{}", r.5, r.6) } else { String::new() },
            per
        ));
    }
    lines.push(format!("same answers {}/{}; {:.2}x faster", same, cases.len(), runs[0].1 as f64 / runs[1].1 as f64));
    for l2 in &lines {
        crate::info!("spec: {}", l2);
    }
    post(Entry::new(Kind::Ai, "prompt lookup", lines));
}

/// When the last try to learn a skill was (uptime ms; 0: not yet).
static SKILL_TRY_MS: AtomicU64 = AtomicU64::new(0);
const SKILL_EVERY_MS: u64 = 6 * 3600 * 1000;

/// Learning a skill is due: idle as long as before idle learning
/// (learn_idle_min), and 6 hours since the last try.
fn skill_learn_due() -> bool {
    if crate::sys::config::get("ai_skill_learn").map(|v| v == "off").unwrap_or(false) || ai_wanted() {
        return false;
    }
    let now = ms();
    let last = SKILL_TRY_MS.load(Ordering::Relaxed);
    if last != 0 && now - last < SKILL_EVERY_MS {
        return false;
    }
    let idle_min: u64 = crate::sys::config::get("learn_idle_min").and_then(|v| v.parse().ok()).unwrap_or(10);
    now.saturating_sub(LAST_INPUT_MS.load(Ordering::Relaxed)) >= idle_min * 60_000
}

/// Write a skill for the best candidate (`skills::candidate`): the model,
/// without the adapter, in its own prompt; the UI core then tests it
/// (with tests made from the earlier answers) and saves it.
fn skill_promote(pool: &CorePool, l: &mut Loaded) -> String {
    SKILL_TRY_MS.store(ms().max(1), Ordering::Relaxed);
    let stop = || ai_wanted() || !cores::RUN.load(Ordering::Acquire);
    let c = super::agent::call("skill_candidate", "{}", &stop);
    let none = || {
        let m = String::from("no kind of question to learn yet (3 alike with numbers, answered by the model, that no skill answers and that was not tried)");
        crate::info!("skills: {}", m);
        m
    };
    let Ok(j) = crate::sys::json::parse(&c) else { return none() };
    let Some(shape) = j.get("shape").and_then(|v| v.str()).map(String::from) else { return none() };
    let ex: Vec<(String, String)> = j.get("examples").map(|e| e.arr().iter().filter_map(|x| Some((x.get("q")?.str()?.to_string(), x.get("a")?.str()?.to_string()))).collect()).unwrap_or_default();
    crate::info!("skills: writing a skill for \"{}\" ({} earlier questions)", shape, ex.len());
    set(|s| s.detail = "writing a skill".into());
    let n = shape.matches('#').count();
    let names: Vec<String> = (1..=n).map(|k| format!("a.x{}", k)).collect();
    let mut user = format!("Questions like these were answered before:\n");
    for (q, a) in &ex {
        user.push_str(&format!("- Q: {}\n  A: {}\n", q, a.replace('\n', " ").chars().take(300).collect::<String>()));
    }
    user.push_str(&format!(
        "\nWrite a JavaScript function run(a, lang) that answers such a question. The numbers in the question, in order, are {}. Return the answer as one short sentence: in Estonian when lang is \"et\", otherwise in English. Use fmt(x, lang) to write a number.\n\nStart with two comment lines, then the function, in one ```javascript block:\n// name: a short name (a-z, 0-9 and _)\n// description: what it computes, in one sentence\nfunction run(a, lang) {{\n  ...\n}}",
        names.join(", ")
    ));
    let msgs = vec![Msg::new("system", "You are a careful JavaScript programmer."), Msg::new("user", &user)];
    let ids = l.m.tok.encode(&chat::render(&l.m.tok, &msgs, false), true);
    l.s.reset();
    let text = l.m.forward_with(pool, &mut l.s, &ids, false, None).ok().and_then(|lg| {
        let out = aios_engine::spec::decode(pool, &l.m, &mut l.s, None, lg, 500, &|_| {}, &mut |lg, _| aios_engine::sampler::argmax(lg), &stop)?;
        Some(l.m.tok.decode(&out))
    });
    // the chat's system prompt back in the session
    l.s.reset();
    if let Some((b, k, _)) = l.prefix.as_ref().map(|p| (p.0.clone(), p.1, p.2)) {
        let _ = l.s.load_prefix(&b, k);
    }
    let Some(text) = text else {
        crate::info!("skills: writing interrupted; it tries again later");
        SKILL_TRY_MS.store(0, Ordering::Relaxed);
        return "interrupted: it tries again when the machine is idle".into();
    };
    crate::info!("skills: the model wrote:\n{}", text.chars().take(4000).collect::<String>());
    // the first fenced block (```javascript, ```js or a bare ```), or all
    let code = match text.split_once("```") {
        Some((_, rest)) => rest.split_once('\n').map(|x| x.1).unwrap_or(rest).split("```").next().unwrap_or(""),
        None => &text,
    }
    .trim();
    let _ = n;
    let items: Vec<String> = ex.iter().map(|(q, a)| format!("{{\"q\":{},\"a\":{}}}", crate::sys::model::esc(q), crate::sys::model::esc(a))).collect();
    let args = format!("{{\"shape\":{},\"code\":{},\"examples\":[{}]}}", crate::sys::model::esc(&shape), crate::sys::model::esc(code), items.join(","));
    let r = super::agent::call("skill_learn", &args, &|| !cores::RUN.load(Ordering::Acquire));
    crate::info!("skills: {}", r);
    format!("questions like \"{}\": {}", shape, r)
}

// ------------------------------------------------ phase F: practice

/// `practice now`: practise without waiting for the idle time.
pub static PRACTICE_NOW: AtomicBool = AtomicBool::new(false);

/// A held-out scoring run in progress (one task per idle tick).
struct PracticeScore {
    v: u32,
    set: Option<aios_engine::train::LoraSet>,
    tasks: Vec<aios_engine::practice::Task>,
    next: usize,
    passed: Vec<String>,
}

fn practice_due() -> bool {
    if crate::sys::config::get("ai_practice").map(|v| v == "off").unwrap_or(false) || ai_wanted() {
        return false;
    }
    if PRACTICE_NOW.load(Ordering::Relaxed) {
        return true;
    }
    let idle_min: u64 = crate::sys::config::get("learn_idle_min").and_then(|v| v.parse().ok()).unwrap_or(10);
    ms().saturating_sub(LAST_INPUT_MS.load(Ordering::Relaxed)) >= idle_min * 60_000
}

/// The model's answer to a practice conversation (greedy, Juku's short
/// system prompt, the given adapter); the chat's system prompt is put
/// back afterwards. None when a question came.
fn practice_gen(pool: &CorePool, l: &mut Loaded, set: Option<&aios_engine::train::LoraSet>, use_active: bool, turns: &[(String, String)]) -> Option<String> {
    let mut msgs = vec![Msg::new("system", SYSTEM)];
    for (r, t) in turns {
        msgs.push(Msg::new(r, t));
    }
    let ids = l.m.tok.encode(&chat::render(&l.m.tok, &msgs, false), true);
    let stop = || ai_wanted() || !cores::RUN.load(Ordering::Acquire);
    l.s.reset();
    let ad: Option<&dyn aios_engine::qwen3::Adapter> = match set {
        Some(s) => Some(s),
        None if use_active => l.adapter.as_ref().map(|a| &a.1 as &dyn aios_engine::qwen3::Adapter),
        None => None,
    };
    let out = l.m.forward_with(pool, &mut l.s, &ids, false, ad).ok().and_then(|lg| aios_engine::spec::decode(pool, &l.m, &mut l.s, ad, lg, 700, &|_| {}, &mut |lg, _| aios_engine::sampler::argmax(lg), &stop));
    let text = out.map(|o| l.m.tok.decode(&o));
    l.s.reset();
    if let Some((b, k, _)) = l.prefix.as_ref().map(|p| (p.0.clone(), p.1, p.2)) {
        let _ = l.s.load_prefix(&b, k);
    }
    text
}

/// Test code on the UI core: (passed, why it failed).
fn practice_check(task: &aios_engine::practice::Task, answer: &str) -> (bool, String) {
    let Some(code) = aios_engine::practice::code_of(answer) else {
        return (false, "the answer has no code".into());
    };
    let args = format!("{{\"task\":{},\"code\":{}}}", crate::sys::model::esc(&task.id), crate::sys::model::esc(&code));
    let r = super::agent::call("practice_test", &args, &|| !cores::RUN.load(Ordering::Acquire));
    (r.starts_with("pass"), r.split_once(": ").map(|x| x.1.to_string()).unwrap_or(r))
}

/// One unit of practice. False when there is nothing to do.
fn practice_tick(pool: &CorePool, l: &mut Loaded, st: &mut Option<PracticeScore>) -> bool {
    use super::knowledge as kn;
    use super::practice as pr;
    let model = l.m.cfg.name.clone();
    // 1. a scoring run: one held-out task, one greedy attempt
    if let Some(x) = st.as_mut() {
        if x.next < x.tasks.len() {
            let t = x.tasks[x.next].clone();
            let use_active = false;
            set(|s| s.detail = format!("practice: scoring {} ({}/{})", super::exam::name(x.v), x.next + 1, x.tasks.len()));
            let t0 = ms();
            let Some(ans) = practice_gen(pool, l, x.set.as_ref(), use_active, &[("user".into(), aios_engine::practice::ask(&t))]) else { return true };
            let (ok, why) = practice_check(&t, &ans);
            crate::info!("practice: {} held-out {} {} ({} ms){}", super::exam::name(x.v), t.id, if ok { "pass" } else { "fail" }, ms() - t0, if ok { String::new() } else { format!(": {}", why.chars().take(160).collect::<String>()) });
            if ok {
                x.passed.push(t.id.clone());
            }
            x.next += 1;
            return true;
        }
        let x = st.take().unwrap();
        pr::record_score(&model, x.v, &x.passed, x.tasks.len());
        crate::info!("practice: {} solves {} of {} held-out tasks", super::exam::name(x.v), x.passed.len(), x.tasks.len());
        return true;
    }
    let active = super::exam::active(&model);
    let trial = kn::versions().into_iter().find(|v| v.model == model && v.status == "trial");
    // 2. scores: the active version (the reference), then a trial version
    for v in core::iter::once(active).chain(trial.as_ref().map(|t| t.v)) {
        if pr::score(&model, v).is_none() {
            // its own copy of the adapter: the active one may change
            // while the run goes on (a learning run, the exam)
            let set = if v == 0 {
                None
            } else {
                match crate::fs::read(l.vol, &kn::adapter_path(v)).map_err(String::from).and_then(|b| aios_engine::train::LoraSet::from_gguf(&l.m, &b)) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        crate::warn!("practice: v{} not loadable: {}", v, e);
                        pr::record_score(&model, v, &[], 0);
                        return true;
                    }
                }
            };
            let tasks: Vec<_> = aios_engine::practice::tasks().into_iter().filter(|t| t.held).collect();
            crate::info!("practice: scoring {} on {} held-out tasks", super::exam::name(v), tasks.len());
            *st = Some(PracticeScore { v, set, tasks, next: 0, passed: Vec::new() });
            return true;
        }
    }
    // 3. a scored trial version: kept only if it solves more held-out tasks
    if let Some(t) = trial {
        let parent = pr::trained_from(t.v).map(|x| x.0).unwrap_or(active);
        let (now, total) = pr::score(&model, t.v).unwrap_or((0, 0));
        let (before, _) = pr::score(&model, parent).unwrap_or((0, 0));
        if now > before && total > 0 {
            let r = activate(l, t.v);
            let msg = format!("v{} solves {} of {} held-out JavaScript tasks against {} for {}", t.v, now, total, before, super::exam::name(parent));
            pr::record_training(t.v, parent, pr::trained_count(), &format!("kept: {} -> {} of {}", before, now, total));
            post(Entry::new(Kind::Good, "practice", vec![
                msg,
                match r {
                    Ok(()) => format!("v{} is active; Juku's exam checks next that its OS skills did not suffer ('llm rollback' undoes it)", t.v),
                    Err(e) => format!("but it could not be activated: {}", e),
                },
            ]));
        } else {
            let mut vs = kn::versions();
            for x in vs.iter_mut().filter(|x| x.v == t.v) {
                x.status = "rejected".into();
                x.note = format!("practice: {} of {} held-out tasks, {} before", now, total, before);
            }
            let _ = kn::save_versions(vs);
            pr::record_training(t.v, parent, pr::trained_count(), &format!("rejected: {} -> {} of {}", before, now, total));
            post(Entry::new(Kind::Warn, "practice", vec![format!("v{} (trained on verified solutions) solves {} of {} held-out tasks against {} for {}: not kept", t.v, now, total, before, super::exam::name(parent))]));
        }
        return true;
    }
    // 4. practise the next task: a first attempt, then up to two repairs;
    // 5. when every task was tried by this version and there are enough
    // new verified solutions (the ones found by a repair are what it does
    // not do yet): a training run
    let Some(task) = pr::next_task(active) else {
        let n = pr::verified().len();
        if n >= pr::BATCH && n > pr::trained_count() {
            practice_train(pool, l, active);
            warm(pool, l);
            return true;
        }
        return false;
    };
    set(|s| s.detail = format!("practice: {}", task.id));
    let mut turns = vec![("user".to_string(), aios_engine::practice::ask(&task))];
    for attempt in 1..=pr::ATTEMPTS {
        let t0 = ms();
        let Some(ans) = practice_gen(pool, l, None, true, &turns) else { return true };
        let (ok, why) = practice_check(&task, &ans);
        let took = ms() - t0;
        pr::add_attempt(&task.id, active, attempt, ok, took, &why);
        crate::info!("practice: {} attempt {} {} ({} ms){}", task.id, attempt, if ok { "pass" } else { "fail" }, took, if ok { String::new() } else { format!(": {}", why.chars().take(160).collect::<String>()) });
        if ok {
            if let Some(code) = aios_engine::practice::code_of(&ans) {
                pr::add_verified(&task, &code, attempt, active);
            }
            return true;
        }
        turns.push(("assistant".into(), ans));
        turns.push(("user".into(), aios_engine::practice::repair(&why)));
    }
    true
}

/// Train a version on the verified solutions (from the active one, with
/// replay of its own answers and the tool conversations, under the
/// retention budget). It becomes a trial version; its held-out score
/// decides whether it is kept.
fn practice_train(pool: &CorePool, l: &mut Loaded, parent: u32) {
    use super::knowledge::{self as kn, Version};
    use super::practice as pr;
    use aios_engine::learn::{self, EvalSet, Example, LearnCfg, Progress, Verdict};
    use aios_engine::train::{encode_chat, encode_sample, Sample};
    PREEMPT.store(false, Ordering::Release);
    let recs = pr::verified();
    let model = l.m.cfg.name.clone();
    let t0 = ms();
    crate::info!("practice: training on {} verified solutions (from {})", recs.len(), super::exam::name(parent));
    learn_set(|s| {
        *s = Default::default();
        s.active = true;
        s.phase = "practice: training on verified solutions".into();
        s.started_ms = t0;
    });
    let ex = |l: &Loaded, q: &str, a: &str| {
        let (toks, mask) = encode_sample(&l.m, SYSTEM, &Sample { prompt: q.into(), response: a.into() });
        Example { toks, mask }
    };
    let mut new = Vec::new();
    let mut held = Vec::new();
    for (i, (_, q, a)) in recs.iter().enumerate() {
        if i % 5 == 4 { held.push(ex(l, q, a)) } else { new.push(ex(l, q, a)) }
    }
    learn_set(|s| s.samples = new.len());
    let prompts: Vec<String> = GENERAL_PROMPTS.lines().filter_map(|q| q.strip_prefix("Q: ").map(String::from)).collect();
    let current = l.adapter.as_ref().map(|a| a.1.clone());
    learn_set(|s| s.phase = "practice: recording what it already knows (replay)".into());
    let all = learn::replay_set_with(pool, &l.m, current.as_ref(), SYSTEM, &prompts, 48);
    if stop_wanted() {
        learn_set(|s| s.active = false);
        crate::info!("practice: training interrupted; it starts again when the machine is idle");
        return;
    }
    let (rp, keep) = all.split_at(all.len() * 3 / 4);
    // replay alternates the model's own answers and tool conversations
    let tools: Vec<Example> = aios_engine::exam::practice().iter().take(24).map(|t| {
        let (toks, mask) = encode_chat(&l.m, t);
        Example { toks, mask }
    }).collect();
    let mut replay = Vec::new();
    for i in 0..rp.len().max(tools.len()) {
        if let Some(x) = rp.get(i) { replay.push(x.clone()); }
        if let Some(x) = tools.get(i) { replay.push(x.clone()); }
    }
    let text = l.m.tok.encode(GENERAL_TEXT, false);
    let eval = EvalSet { knowledge: held, retention: keep.to_vec(), text: text[..text.len().min(512)].to_vec(), ctx: 256 };
    learn_set(|s| s.phase = "practice: measuring the current version".into());
    let base = learn::evaluate(pool, &l.m, current.as_ref(), &eval);
    // the gates that decide are the held-out score (next) and Juku's exam
    // (after activation); here only general text must not get worse than
    // 5% perplexity. The replay budget of fact learning (+0.10 nats on the
    // model's own answers) rejects every run (measured 2026-12-12, v18-v24,
    // also on the PC with Qwen3-0.6B before phase D): +0.30 here.
    let cfg = LearnCfg { steps: (new.len() * 2).clamp(30, 80), lr: 1e-4, rank: 8, replay_per_new: 1, eval_every: 10, min_knowledge_gain: -1.0, max_retention_increase: 0.30, ..LearnCfg::default() };
    learn_set(|s| {
        s.base = Some((base.knowledge, base.retention, base.ppl));
        s.budget = (base.ppl * (1.0 + cfg.max_ppl_increase), base.retention + cfg.max_retention_increase);
        s.phase = "practice: training".into();
        s.total = cfg.steps;
    });
    let (set, verdict, _) = learn::learn_from(pool, &l.m, current.as_ref(), &new, &replay, &eval, &base, &cfg, &mut |p| {
        match p {
            Progress::Step { step, loss, replay_loss, .. } => {
                crate::info!("practice: step {} loss {:.3} replay {:.3}", step, loss, replay_loss);
                learn_set(|s| {
                    s.step = step;
                    s.losses.push(loss);
                    s.replay_losses.push(replay_loss);
                    s.phase = "practice: training".into();
                })
            }
            Progress::Eval { step, report, within } => {
                crate::info!("practice: step {} eval: solutions {:.3} (from {:.3}), retention {:.3} (from {:.3}), perplexity {:.2} (from {:.2}) {}", step, report.knowledge, base.knowledge, report.retention, base.retention, report.ppl, base.ppl, if within { "within budget" } else { "over budget" });
                learn_set(|s| {
                    s.evals.push((step, report.knowledge, report.retention, report.ppl, within));
                    s.phase = "practice: evaluating".into();
                })
            }
        }
        !stop_wanted()
    });
    let minutes = (ms() - t0) as f32 / 60_000.0;
    let mut vs = kn::versions();
    let next = vs.iter().map(|v| v.v).max().unwrap_or(0) + 1;
    let finish = |v: String| {
        crate::info!("practice: {}", v);
        learn_set(|s| {
            s.active = false;
            s.phase = "done".into();
            s.verdict = v;
            s.finished_ms = ms();
        });
    };
    match verdict {
        Verdict::Accepted { step, report } => {
            let set = set.unwrap();
            let bytes = set.to_gguf(&l.m.cfg.arch, &format!("aios-learned-v{}", next));
            if let Err(e) = kn::write_file(l.vol, &kn::adapter_path(next), &bytes) {
                return finish(format!("could not save the adapter: {}", e));
            }
            vs.push(Version { v: next, status: "trial".into(), model, facts: Vec::new(), step, knowledge: (base.knowledge, report.knowledge), retention: (base.retention, report.retention), ppl: (base.ppl, report.ppl), minutes, note: format!("practice: {} verified JavaScript solutions", recs.len()) });
            let _ = kn::save_versions(vs);
            pr::record_training(next, parent, recs.len(), "trained; the held-out score decides");
            post(Entry::new(Kind::Ai, "practice", vec![
                format!("trained v{} on {} verified JavaScript solutions ({:.0} min)", next, recs.len(), minutes),
                format!("practised solutions: {:.2} -> {:.2} nats/token; general ability: retention {:.2} -> {:.2}, perplexity {:.1} -> {:.1}", base.knowledge, report.knowledge, base.retention, report.retention, base.ppl, report.ppl),
                "next: it is scored on the held-out tasks; it is kept only if it solves more".into(),
            ]));
            finish(format!("trained v{} (trial)", next));
        }
        Verdict::Rejected { reason, best } => {
            let r = best.unwrap_or(base);
            vs.push(Version { v: next, status: "rejected".into(), model, facts: Vec::new(), step: 0, knowledge: (base.knowledge, r.knowledge), retention: (base.retention, r.retention), ppl: (base.ppl, r.ppl), minutes, note: format!("practice: {}", reason) });
            let _ = kn::save_versions(vs);
            pr::record_training(next, parent, recs.len(), &format!("rejected in training: {}", reason));
            post(Entry::new(Kind::Warn, "practice", vec![format!("training on {} verified solutions rejected: {}", recs.len(), reason), "nothing was changed".into()]));
            finish(format!("v{} rejected: {}", next, reason));
        }
        Verdict::Cancelled => {
            learn_set(|s| s.active = false);
            crate::info!("practice: training interrupted; it starts again when the machine is idle");
        }
    }
}

fn exam_finish(l: &mut Loaded, x: ExamRun) {
    use super::exam as ex;
    *ex::RUNNING.lock() = None;
    let model = l.m.cfg.name.clone();
    ex::record(&model, x.v, x.score);
    let min = (ms() - x.started_ms) / 60_000;
    crate::info!("exam: {} {} ({} min)", ex::name(x.v), x.score.describe(), min);
    let mut lines = vec![format!("{}: {} ({} min)", ex::name(x.v), x.score.describe(), min)];
    if let Some((v, best, now)) = ex::better_choice(&model) {
        let from = ex::active(&model);
        match activate(l, v) {
            Ok(()) => lines.push(format!("{} scores {:.0} against {:.0} for {}: {} is active now ('llm use' changes it)", ex::name(v), best.points(), now.points(), ex::name(from), ex::name(v))),
            Err(e) => lines.push(format!("{} would be better, but: {}", ex::name(v), e)),
        }
    }
    post(Entry::new(Kind::Ai, "Juku's exam", lines));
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
    v.push("commands: llm load [path], llm <question>, llm think <question>, llm stop, llm reset, llm bench, llm unload, llm versions, llm exam [run vN|base], llm use vN|base, llm juhans".into());
    v
}
