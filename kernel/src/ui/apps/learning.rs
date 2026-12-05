//! Learning Center: what the local AI knows, how a learning run is going,
//! whether learning helped or was rejected, and what it costs the machine.

use crate::ai::{cores, knowledge, local};
use crate::gfx::{mix, Canvas, Size};
use crate::ui::theme::*;
use crate::ui::Surface;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub struct Learning {
    scroll: i32,
}

impl Learning {
    pub fn new() -> Self {
        Learning { scroll: 0 }
    }
}

fn num(v: f32) -> String {
    if v.abs() >= 10_000.0 { format!("{:.1e}", v) } else { format!("{:.1}", v) }
}

fn fit(s: &str, w: i32) -> String {
    let n = (w / Size::S16.width()).max(4) as usize;
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n - 1).collect();
        t.push('~');
        t
    }
}

/// Line chart of `v` in the box, scaled to [lo, hi]; optional limit line.
#[allow(clippy::too_many_arguments)]
fn chart(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, series: &[(&[f32], crate::gfx::Color)], lo: f32, hi: f32, limit: Option<(f32, crate::gfx::Color)>) {
    cv.round_rect(x, y, w, h, 8, mix(PANEL, BG, 60));
    for k in 1..4 {
        cv.fill(x + 6, y + k * h / 4, w - 12, 1, BORDER);
    }
    let span = (hi - lo).max(1e-6);
    let py = |v: f32| y + h - 6 - (((v - lo) / span).clamp(0.0, 1.0) * (h - 12) as f32) as i32;
    if let Some((l, c)) = limit {
        let yy = py(l);
        let mut xx = x + 6;
        while xx < x + w - 6 {
            cv.fill(xx, yy, 6, 1, c);
            xx += 10;
        }
    }
    for (v, c) in series {
        if v.is_empty() {
            continue;
        }
        let n = v.len().max(2) - 1;
        let px = |i: usize| x + 6 + (i as i32 * (w - 12)) / n as i32;
        for i in 1..v.len() {
            cv.line(px(i - 1), py(v[i - 1]), px(i), py(v[i]), *c);
            cv.line(px(i - 1), py(v[i - 1]) + 1, px(i), py(v[i]) + 1, *c);
        }
        let last = v.len() - 1;
        cv.circle(px(last), py(v[last]), 3, *c);
    }
}

impl Surface for Learning {
    fn title(&self) -> String {
        "Learning Center".into()
    }

    fn wheel(&mut self, lines: i32) {
        self.scroll = (self.scroll + lines * 16).clamp(0, 600);
    }

    fn render(&mut self, cv: &mut Canvas) {
        cv.reset_clip();
        cv.clear(BG);
        let st = local::status();
        let ls = knowledge::learn_state();
        let x = 14;
        let w = cv.w - 28;
        let mut y = 10 - self.scroll;
        let section = |cv: &mut Canvas, y: &mut i32, t: &str| {
            cv.text(x + 4, *y, t, DIM, Size::S16, true);
            *y += 22;
        };

        // ---- model
        section(cv, &mut y, "LOCAL MODEL");
        cv.round_rect(x, y, w, 70, 10, PANEL);
        match &st.model {
            Some(m) => {
                cv.text(x + 12, y + 8, &fit(&format!("{}  ·  {:.2}B parameters  ·  {}", m.name, m.params as f64 / 1e9, m.quant), w - 24), TEXT, Size::S16, true);
                let perf = if st.requests > 0 { format!("generation {:.1} tok/s  ·  prompt {:.0} tok/s", st.gen_tps, st.prompt_tps) } else { "no requests yet".into() };
                cv.text(x + 12, y + 28, &fit(&format!("{}  ·  {} tokens generated", perf, st.tokens_out), w - 24), DIM, Size::S16, false);
                let ad = knowledge::active_version(&m.name).map(|v| format!("learned knowledge: v{} ({} facts)", v.v, v.facts.len())).unwrap_or_else(|| "learned knowledge: none (original weights)".into());
                cv.text(x + 12, y + 48, &fit(&ad, w - 24), AI, Size::S16, false);
            }
            None => {
                cv.text(x + 12, y + 8, "no model loaded", TEXT, Size::S16, true);
                cv.text(x + 12, y + 28, &fit(&format!("state: {}  ·  type 'llm load' in the console", st.state), w - 24), DIM, Size::S16, false);
            }
        }
        y += 82;

        // ---- learning run
        section(cv, &mut y, "LEARNING");
        let ch = 150;
        cv.round_rect(x, y, w, ch + 78, 10, PANEL);
        let head = if ls.active {
            if ls.total > 0 && ls.phase == "training" || ls.phase == "evaluating" {
                format!("{}: step {} of {}  ·  {} facts, {} practice questions", ls.phase, ls.step, ls.total, ls.facts, ls.samples)
            } else {
                format!("{}  ·  {} facts", ls.phase, ls.facts)
            }
        } else if !ls.verdict.is_empty() {
            format!("last run: {}", ls.verdict)
        } else {
            "idle  ·  learns by itself when the machine is idle ('learn_idle_min')".into()
        };
        cv.text(x + 12, y + 8, &fit(&head, w - 24), if ls.active { AI } else { TEXT }, Size::S16, ls.active);
        if ls.active && ls.total > 0 {
            let pw = w - 24;
            cv.round_rect(x + 12, y + 30, pw, 6, 3, BORDER);
            cv.round_rect(x + 12, y + 30, (pw as usize * ls.step / ls.total) as i32, 6, 3, AI);
        }
        let half = (w - 36) / 2;
        // loss
        let lmax = ls.losses.iter().chain(ls.replay_losses.iter()).fold(0.5f32, |a, &b| a.max(b));
        cv.text(x + 12, y + 44, "training loss: new facts / replay", DIM, Size::S16, false);
        chart(cv, x + 12, y + 64, half, ch, &[(&ls.losses, AI), (&ls.replay_losses, ACCENT)], 0.0, lmax, None);
        // evaluation
        let kn_: Vec<f32> = ls.evals.iter().map(|e| e.1).collect();
        let rt: Vec<f32> = ls.evals.iter().map(|e| e.2).collect();
        let base = ls.base.unwrap_or((0.0, 0.0, 0.0));
        let mut k_series = Vec::new();
        let mut r_series = Vec::new();
        if ls.base.is_some() {
            k_series.push(base.0);
            r_series.push(base.1);
        }
        k_series.extend_from_slice(&kn_);
        r_series.extend_from_slice(&rt);
        let emax = k_series.iter().chain(r_series.iter()).fold(0.5f32, |a, &b| a.max(b)) * 1.1;
        cv.text(x + 24 + half, y + 44, "held-out: knowledge / retention (limit)", DIM, Size::S16, false);
        chart(cv, x + 24 + half, y + 64, half, ch, &[(&k_series, GOOD), (&r_series, WARN)], 0.0, emax, if ls.base.is_some() { Some((ls.budget.1, BAD)) } else { None });
        y += ch + 90;

        // ---- knowledge
        let facts = knowledge::facts();
        section(cv, &mut y, &format!("KNOWLEDGE  ·  {} verified facts", facts.iter().filter(|f| f.verified).count()));
        let learned: Vec<u32> = st.model.as_ref().and_then(|m| knowledge::active_version(&m.name)).map(|v| v.facts).unwrap_or_default();
        let rows = facts.len().clamp(1, 8) as i32;
        cv.round_rect(x, y, w, rows * 20 + 16, 10, PANEL);
        if facts.is_empty() {
            cv.text(x + 12, y + 8, "nothing yet: teach it with 'remember <fact>'", DIM, Size::S16, false);
        }
        for (i, f) in facts.iter().rev().take(8).enumerate() {
            let tag = if learned.contains(&f.id) { "learned" } else { "in memory" };
            let c = if learned.contains(&f.id) { GOOD } else { ACCENT };
            cv.text(x + 12, y + 8 + i as i32 * 20, &format!("#{}", f.id), DIM, Size::S16, false);
            cv.text(x + 56, y + 8 + i as i32 * 20, tag, c, Size::S16, false);
            cv.text(x + 150, y + 8 + i as i32 * 20, &fit(&f.text, w - 162), TEXT, Size::S16, false);
        }
        y += rows * 20 + 28;

        // ---- versions
        section(cv, &mut y, "VERSIONS  ·  every learned state can be rolled back");
        let vs = knowledge::versions();
        let vr = vs.len().clamp(1, 6) as i32;
        cv.round_rect(x, y, w, vr * 20 + 16, 10, PANEL);
        if vs.is_empty() {
            cv.text(x + 12, y + 8, "no learning runs yet", DIM, Size::S16, false);
        }
        for (i, v) in vs.iter().rev().take(6).enumerate() {
            let c = match v.status.as_str() {
                "active" => GOOD,
                "rejected" => WARN,
                "rolled-back" => DIM,
                _ => TEXT,
            };
            let line = format!("v{}  {:<11} {} facts  knowledge {:.2}->{:.2}  ppl {}->{}  {:.0} min", v.v, v.status, v.facts.len(), v.knowledge.0, v.knowledge.1, num(v.ppl.0), num(v.ppl.1), v.minutes);
            cv.text(x + 12, y + 8 + i as i32 * 20, &fit(&line, w - 24), c, Size::S16, false);
        }
        y += vr * 20 + 28;

        // ---- resources
        section(cv, &mut y, "RESOURCES");
        cv.round_rect(x, y, w, 50, 10, PANEL);
        let ai = cores::cores();
        let cl = if ai.is_empty() { "no AI cores claimed".to_string() } else { format!("AI cores: CPU {} (UI stays on CPU 0)", ai.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", ")) };
        cv.text(x + 12, y + 8, &fit(&cl, w - 24), TEXT, Size::S16, false);
        let mem = st.model.as_ref().map(|m| format!("model {} MB + KV cache {} MB  ·  {}", m.file_mb, m.kv_mb, aios_engine::cpu::describe())).unwrap_or_else(|| aios_engine::cpu::describe().to_string());
        cv.text(x + 12, y + 28, &fit(&mem, w - 24), DIM, Size::S16, false);
        if let Some(f) = cores::fault_message() {
            cv.text(x + 12, y + 56, &fit(&format!("AI fault (contained): {}", f), w - 24), BAD, Size::S16, true);
        }
    }
}
