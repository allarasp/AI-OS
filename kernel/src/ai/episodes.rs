//! Juku's episodes: one record per request (decisions 10 and 11 of the
//! roadmap). What was asked, which path answered it (a reflex, the model,
//! the model with tools), which Juhan, which tools, how long it took, the
//! package energy it used and how it turned out. They are Juku's episodic
//! memory and the measurement behind every efficiency decision: Wh per
//! successful task, the share answered without the model, and whether a
//! repeated kind of task gets cheaper.
//!
//! Records are made on the AI cores and written to
//! `/aios/memory/episodes.tsv` by the UI core (`flush`). Lines:
//!   E id when tier juhan model tools memory tok_in tok_out ms mJ outcome question answer
//!   R id good|bad          (a later rating of episode id)

use crate::sys::sync::IrqLock;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const PATH: &str = "/aios/memory/episodes.tsv";

/// Started when a request begins.
pub struct Meter {
    t0: u64,
    e0: Option<f64>,
}

pub fn start() -> Meter {
    Meter { t0: crate::time::uptime_ms(), e0: crate::sys::telemetry::energy_uj() }
}

#[derive(Clone)]
pub struct Episode {
    pub id: String,
    pub when: String,
    /// "reflex", "model" or "model+tools"
    pub tier: String,
    pub juhan: String,
    pub model: String,
    pub tools: Vec<String>,
    /// memory facts were put into the prompt
    pub memory: bool,
    pub tok_in: usize,
    pub tok_out: usize,
    pub ms: u64,
    /// package energy in millijoules (None: not measurable here)
    pub mj: Option<u64>,
    /// "answered", "no answer", "stopped", "error", then "good" or "bad"
    pub outcome: String,
    pub question: String,
    /// the answer shown (shortened), for recall and the answer cache
    pub answer: String,
}

fn clean(s: &str, n: usize) -> String {
    s.replace(['\t', '\n', '\r'], " ").chars().take(n).collect()
}

impl Episode {
    fn line(&self) -> String {
        format!(
            "E\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.id,
            self.when,
            self.tier,
            clean(&self.juhan, 40),
            clean(&self.model, 80),
            self.tools.join(","),
            self.memory as u8,
            self.tok_in,
            self.tok_out,
            self.ms,
            self.mj.map(|m| m.to_string()).unwrap_or_else(|| "-".into()),
            self.outcome,
            clean(&self.question, 300),
            self.answer.replace('\t', " ").replace('\r', "").replace('\n', " / ").chars().take(1500).collect::<String>()
        )
    }

    fn parse(l: &str) -> Option<Episode> {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 14 || f[0] != "E" {
            return None;
        }
        Some(Episode {
            id: f[1].into(),
            when: f[2].into(),
            tier: f[3].into(),
            juhan: f[4].into(),
            model: f[5].into(),
            tools: f[6].split(',').filter(|t| !t.is_empty()).map(String::from).collect(),
            memory: f[7] == "1",
            tok_in: f[8].parse().unwrap_or(0),
            tok_out: f[9].parse().unwrap_or(0),
            ms: f[10].parse().unwrap_or(0),
            mj: f[11].parse().ok(),
            outcome: f[12].into(),
            question: f[13].into(),
            answer: f.get(14).map(|a| a.replace(" / ", "\n")).unwrap_or_default(),
        })
    }

    pub fn ok(&self) -> bool {
        self.outcome == "answered" || self.outcome == "good"
    }
}

/// What a finished request reports.
pub struct Done<'a> {
    pub tier: &'a str,
    pub juhan: &'a str,
    pub model: &'a str,
    pub tools: &'a [String],
    pub memory: bool,
    pub tok_in: usize,
    pub tok_out: usize,
    pub outcome: &'a str,
    pub question: &'a str,
    pub answer: &'a str,
}

static PENDING: IrqLock<Vec<String>> = IrqLock::new(Vec::new());
static LAST: IrqLock<Option<String>> = IrqLock::new(None);
/// When the latest answer came from the cache: the episode it came from.
static LAST_ORIGIN: IrqLock<Option<String>> = IrqLock::new(None);
static STATS: IrqLock<Option<Stats>> = IrqLock::new(None);

/// Record a finished request (any core). Returns the episode id.
pub fn record(m: Meter, d: Done) -> String {
    // a knowledge package's exam question is not the user's request
    if super::local::QUIET.load(core::sync::atomic::Ordering::Relaxed) {
        return String::new();
    }
    let ms = crate::time::uptime_ms().saturating_sub(m.t0);
    let mj = match (m.e0, crate::sys::telemetry::energy_uj()) {
        (Some(a), Some(b)) if b >= a => Some(((b - a) / 1000.0) as u64),
        _ => None,
    };
    let (y, mo, dd, h, mi, s) = crate::time::civil(crate::time::local_now());
    let id = format!("{:04}{:02}{:02}{:02}{:02}{:02}{:03}", y, mo, dd, h, mi, s, crate::time::uptime_ms() % 1000);
    let e = Episode {
        id: id.clone(),
        when: format!("{:04}-{:02}-{:02} {:02}:{:02}", y, mo, dd, h, mi),
        tier: d.tier.into(),
        juhan: d.juhan.into(),
        model: d.model.into(),
        tools: d.tools.to_vec(),
        memory: d.memory,
        tok_in: d.tok_in,
        tok_out: d.tok_out,
        ms,
        mj,
        outcome: d.outcome.into(),
        question: d.question.into(),
        answer: d.answer.into(),
    };
    crate::info!("episode {}: {} {} ms {} {}", id, e.tier, ms, mj.map(|m| format!("{} mJ", m)).unwrap_or_else(|| "energy n/a".into()), e.outcome);
    PENDING.lock().push(e.line());
    *LAST.lock() = Some(id.clone());
    *LAST_ORIGIN.lock() = e.tools.iter().find_map(|t| t.strip_prefix("cache:").map(String::from));
    id
}

/// Rate the latest episode (the user's "llm good" / "llm bad").
pub fn rate_last(good: bool) {
    if let Some(id) = LAST.lock().clone() {
        PENDING.lock().push(format!("R\t{}\t{}", id, if good { "good" } else { "bad" }));
    }
    // a bad answer from the cache: the answer it reused is bad too, so it
    // is not served again
    if let Some(origin) = LAST_ORIGIN.lock().clone().filter(|_| !good) {
        PENDING.lock().push(format!("R\t{}\tbad", origin));
    }
}

/// Totals for one tier.
#[derive(Clone, Default)]
pub struct Tier {
    pub name: String,
    pub n: u32,
    pub ok: u32,
    pub ms: u64,
    pub mj: u64,
    /// episodes with an energy measurement
    pub measured: u32,
}

#[derive(Clone, Default)]
pub struct Stats {
    pub tiers: Vec<Tier>,
    pub good: u32,
    pub bad: u32,
    pub recent: Vec<Episode>,
}

impl Stats {
    fn tier(&mut self, name: &str) -> &mut Tier {
        if let Some(i) = self.tiers.iter().position(|t| t.name == name) {
            return &mut self.tiers[i];
        }
        self.tiers.push(Tier { name: name.into(), ..Default::default() });
        self.tiers.last_mut().unwrap()
    }

    fn apply(&mut self, l: &str) {
        if let Some(e) = Episode::parse(l) {
            let ok = e.ok();
            let t = self.tier(&e.tier);
            t.n += 1;
            t.ok += ok as u32;
            t.ms += e.ms;
            if let Some(m) = e.mj {
                t.mj += m;
                t.measured += 1;
            }
            self.recent.push(e);
            if self.recent.len() > 1000 {
                self.recent.remove(0);
            }
        } else if let Some(r) = l.strip_prefix("R\t") {
            let (id, verdict) = r.split_once('\t').unwrap_or((r, ""));
            let Some(i) = self.recent.iter().rposition(|e| e.id == id) else { return };
            let was_ok = self.recent[i].ok();
            let good = verdict == "good";
            self.recent[i].outcome = verdict.to_string();
            let tier = self.recent[i].tier.clone();
            let t = self.tier(&tier);
            if was_ok && !good {
                t.ok -= 1;
            } else if !was_ok && good {
                t.ok += 1;
            }
            if good {
                self.good += 1;
            } else {
                self.bad += 1;
            }
        }
    }

    pub fn total(&self) -> u32 {
        self.tiers.iter().map(|t| t.n).sum()
    }

    /// Share of requests answered without running the language model.
    pub fn without_model(&self) -> f32 {
        let n = self.total();
        if n == 0 {
            return 0.0;
        }
        self.tiers.iter().filter(|t| !t.name.starts_with("model")).map(|t| t.n).sum::<u32>() as f32 / n as f32
    }

    /// Package Wh per successful request, over the measured ones.
    pub fn wh_per_success(&self) -> Option<f64> {
        let (mj, ok) = self.tiers.iter().fold((0u64, 0u32), |a, t| {
            if t.measured == 0 {
                return a;
            }
            // successes among measured episodes, assuming the same rate
            (a.0 + t.mj, a.1 + (t.ok as u64 * t.measured as u64 / t.n.max(1) as u64) as u32)
        });
        (ok > 0).then(|| mj as f64 / 3.6e6 / ok as f64)
    }
}

fn load() -> Stats {
    let mut st = Stats::default();
    let vol = super::knowledge::data_vol();
    if let Ok(b) = crate::fs::read(vol, PATH) {
        for l in String::from_utf8_lossy(&b).lines() {
            st.apply(l);
        }
    }
    st
}

/// UI core: append the pending records to the file, update the totals.
pub fn flush() {
    let lines = core::mem::take(&mut *PENDING.lock());
    if lines.is_empty() {
        return;
    }
    let vol = super::knowledge::data_vol();
    let mut old = crate::fs::read(vol, PATH).unwrap_or_default();
    if STATS.lock().is_none() {
        let mut st = Stats::default();
        for l in String::from_utf8_lossy(&old).lines() {
            st.apply(l);
        }
        *STATS.lock() = Some(st);
    }
    // keep the newest ~1.5 MB (whole lines)
    if old.len() > 2 << 20 {
        let cut = old.len() - (3 << 19);
        let start = old[cut..].iter().position(|&b| b == b'\n').map(|i| cut + i + 1).unwrap_or(cut);
        old.drain(..start);
    }
    {
        let mut g = STATS.lock();
        let st = g.as_mut().unwrap();
        for l in &lines {
            st.apply(l);
            old.extend_from_slice(l.as_bytes());
            old.push(b'\n');
        }
    }
    if let Err(e) = super::knowledge::write_file(vol, PATH, &old) {
        crate::warn!("episodes: could not save: {}", e);
    }
}

/// The totals (UI core; reads the file the first time).
pub fn stats() -> Stats {
    if STATS.lock().is_none() {
        let st = load();
        let mut g = STATS.lock();
        if g.is_none() {
            *g = Some(st);
        }
    }
    let mut st = STATS.lock().clone().unwrap_or_default();
    // records not written yet count too
    for l in PENDING.lock().iter() {
        st.apply(l);
    }
    st
}

pub fn wh(mj: u64) -> String {
    let wh = mj as f64 / 3.6e6;
    if wh >= 0.1 {
        format!("{:.2} Wh", wh)
    } else {
        format!("{:.1} mWh", wh * 1000.0)
    }
}

pub fn secs(ms: u64) -> String {
    if ms >= 10_000 {
        format!("{} s", ms / 1000)
    } else {
        format!("{:.1} s", ms as f32 / 1000.0)
    }
}

/// Lines for the console ('llm episodes').
pub fn describe() -> Vec<String> {
    let st = stats();
    let n = st.total();
    if n == 0 {
        return alloc::vec!["no episodes yet: every request to Juku is recorded here".into()];
    }
    let mut v = alloc::vec![format!(
        "{} requests  ·  {:.0} % without the language model  ·  rated good {}, bad {}",
        n,
        st.without_model() * 100.0,
        st.good,
        st.bad
    )];
    for t in &st.tiers {
        let energy = if t.measured > 0 { format!(", {} per request", wh(t.mj / t.measured as u64)) } else { String::new() };
        v.push(format!("{}: {} ({} ok), {} per request{}", t.name, t.n, t.ok, secs(t.ms / t.n.max(1) as u64), energy));
    }
    v.push(match st.wh_per_success() {
        Some(w) => format!("{:.3} Wh per successful request (package energy, idle included)", w),
        None => "energy: not measured on this machine (no trusted RAPL counter)".into(),
    });
    for e in st.recent.iter().rev().take(5) {
        v.push(format!("  {} {} [{}] {} {}: {}", e.when, e.tier, e.juhan, secs(e.ms), e.outcome, e.question.chars().take(60).collect::<String>()));
    }
    v
}

/// An earlier answer to the same question that may be reused: (episode id,
/// when, answer). Only for questions whose answer does not depend on time
/// or on this machine, answered by the model (with at most an encyclopedia
/// lookup), never rated bad; a rated-good answer is preferred.
pub fn cached(question: &str) -> Option<(String, String, String)> {
    if !aios_engine::memory::cacheable(question) {
        return None;
    }
    if STATS.lock().is_none() {
        let st = load();
        let mut g = STATS.lock();
        if g.is_none() {
            *g = Some(st);
        }
    }
    let q = aios_engine::memory::normalize_question(question);
    let mut st = STATS.lock().clone().unwrap_or_default();
    for l in PENDING.lock().iter() {
        st.apply(l);
    }
    let fits = |e: &&Episode| {
        e.tier.starts_with("model")
            && e.ok()
            && !e.answer.trim().is_empty()
            && e.tools.iter().all(|t| t == "encyclopedia")
            && aios_engine::memory::normalize_question(&e.question) == q
    };
    // the latest verdict on this question counts: a later bad rating of any
    // answer to it stops reuse of all of them
    if st.recent.iter().rev().find(|e| aios_engine::memory::normalize_question(&e.question) == q && e.tier != "cache").map(|e| e.outcome == "bad").unwrap_or(false) {
        return None;
    }
    // only answers the user rated good: an unrated answer of a small model
    // may be wrong, and replaying it would repeat the mistake (2026-12-10
    // audit)
    let best = st.recent.iter().rev().filter(fits).find(|e| e.outcome == "good")?;
    Some((best.id.clone(), best.when.clone(), best.answer.clone()))
}
