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
    /// how far the content can scroll (content height - view height)
    max_scroll: i32,
    /// clickable areas: (x, y, w, h, shell command)
    hits: Vec<(i32, i32, i32, i32, String)>,
    /// files in /aios/learn not imported yet (refreshed every few seconds)
    new_files: Vec<String>,
    listed_ms: u64,
}

impl Learning {
    pub fn new() -> Self {
        Learning { scroll: 0, max_scroll: 1600, hits: Vec::new(), new_files: Vec::new(), listed_ms: 0 }
    }

    fn button(&mut self, cv: &mut Canvas, x: i32, y: i32, label: &str, cmd: &str) -> i32 {
        let w = label.chars().count() as i32 * Size::S16.width() + 24;
        cv.round_rect(x, y, w, 26, 8, mix(ACCENT, PANEL, 35));
        cv.text(x + 12, y + 5, label, TEXT, Size::S16, true);
        self.hits.push((x, y, w, 26, cmd.into()));
        w
    }

    /// Knowledge packages: what Juku has learned without training, each
    /// with its exam (without -> with the package) and its switches.
    fn knowledge(&mut self, cv: &mut Canvas, x: i32, w: i32, y: &mut i32) {
        use crate::ai::kpacks;
        let now = crate::time::uptime_ms();
        if now >= self.listed_ms {
            self.listed_ms = now + 3000;
            self.new_files = kpacks::waiting();
        }
        let reg = kpacks::registry();
        cv.text(x + 4, *y, &format!("KNOWLEDGE PACKAGES  ·  {} in use", reg.iter().filter(|e| e.active()).count()), DIM, Size::S16, true);
        *y += 22;
        let rows = reg.len().max(1) as i32;
        let h = 16 + rows * 70 + self.new_files.len() as i32 * 32 + 22;
        let top = *y;
        cv.round_rect(x, top, w, h, 10, PANEL);
        let mut yy = top + 8;
        if reg.is_empty() {
            cv.text(x + 12, yy, &fit("none yet: copy a package ZIP into /aios/know (tools/aios put x.zip /aios/know/) and import it here", w - 24), DIM, Size::S16, false);
            yy += 22;
            cv.text(x + 12, yy, &fit("a package adds knowledge, reasoning recipes and engines at once, without training (docs/KNOWLEDGE_PACKAGES.md)", w - 24), DIM, Size::S16, false);
            yy += 48;
        }
        for e in reg.iter() {
            let col = match e.status.as_str() {
                "on" => GOOD,
                "testing" => AI,
                "rejected" => WARN,
                _ => DIM,
            };
            cv.text(x + 12, yy, &fit(&format!("{}  {}  ·  {}", e.title, e.version, e.status), w - 330), col, Size::S16, true);
            // switches, right-aligned
            let mut bx = x + w - 12;
            let mut buttons: Vec<(&str, String)> = Vec::new();
            buttons.push(("Exam again", format!("learn exam {}", e.id)));
            buttons.push(if e.active() { ("Turn off", format!("learn off {}", e.id)) } else { ("Turn on", format!("learn on {}", e.id)) });
            for (label, cmd) in buttons.iter() {
                bx -= label.len() as i32 * Size::S16.width() + 24;
                self.button(cv, bx, yy - 4, label, cmd);
                bx -= 8;
            }
            yy += 24;
            cv.text(x + 12, yy, &fit(&e.note, w - 24), DIM, Size::S16, false);
            yy += 20;
            // the exam: without (grey) and with (green) the package
            let bw = (w - 24 - 180) / 2;
            let bar = |cv: &mut Canvas, bx: i32, s: Option<(u32, u32)>, c: crate::gfx::Color, label: &str| {
                cv.round_rect(bx, yy + 4, bw, 8, 4, BORDER);
                if let Some((ok, n)) = s.filter(|s| s.1 > 0) {
                    cv.round_rect(bx, yy + 4, (bw as u32 * ok / n) as i32, 8, 4, c);
                    cv.text(bx + bw + 8, yy, &format!("{} {}/{}", label, ok, n), c, Size::S16, false);
                } else {
                    cv.text(bx + bw + 8, yy, &format!("{} -", label), DIM, Size::S16, false);
                }
            };
            bar(cv, x + 12, e.without, DIM, "without");
            bar(cv, x + 12 + bw + 90, e.with, GOOD, "with");
            yy += 26;
        }
        let files = self.new_files.clone();
        for f in files.iter() {
            let bw = self.button(cv, x + 12, yy, "Import", &format!("learn import {}", f));
            cv.text(x + 24 + bw, yy + 4, &fit(f, w - bw - 40), TEXT, Size::S16, false);
            yy += 32;
        }
        cv.text(x + 12, yy, &fit("training packages (model training) are in the console: learn use | pause | resume | retire", w - 24), DIM, Size::S16, false);
        *y = top + h + 12;
    }

    /// The training package being learned.
    #[allow(dead_code)]
    fn package(&mut self, cv: &mut Canvas, x: i32, w: i32, y: &mut i32) {
        use crate::ai::school;
        let now = crate::time::uptime_ms();
        if now >= self.listed_ms {
            self.listed_ms = now + 3000;
            self.new_files = crate::ai::packages::listing(knowledge::data_vol()).1;
        }
        let v = school::view();
        cv.text(x + 4, *y, "TRAINING PACKAGE", DIM, Size::S16, true);
        *y += 22;
        let chapters = v.chapters.len() as i32;
        let h = if v.state.is_empty() { 74 } else { 222 + chapters * 20 };
        let top = *y;
        cv.round_rect(x, top, w, h + self.new_files.len() as i32 * 32, 10, PANEL);
        let mut yy = top + 8;
        if v.state.is_empty() {
            cv.text(x + 12, yy, &fit("no package yet: copy a ZIP, folder or JSONL into /aios/learn (tools/aios put)", w - 24), DIM, Size::S16, false);
            yy += 22;
            cv.text(x + 12, yy, &fit("and import it here; the AI learns it whenever its cores are free", w - 24), DIM, Size::S16, false);
            yy += 30;
        } else {
            let col = match v.state.as_str() {
                "learning" => AI,
                "done" => GOOD,
                "failed" => BAD,
                _ => WARN,
            };
            let head = format!("{}  ·  {}{}", v.title, v.state, if v.reason.is_empty() { String::new() } else { format!(": {}", v.reason) });
            cv.text(x + 12, yy, &fit(&head, w - 160), col, Size::S16, true);
            let paused = v.state == "paused";
            if v.state != "done" {
                let label = if paused { "Resume" } else { "Pause" };
                let bx = x + w - 12 - (label.len() as i32 * Size::S16.width() + 24);
                self.button(cv, bx, yy - 4, label, if paused { "learn resume" } else { "learn pause" });
            }
            yy += 24;
            let pw = w - 24;
            cv.round_rect(x + 12, yy, pw, 6, 3, BORDER);
            if v.examples_total > 0 {
                cv.round_rect(x + 12, yy, (pw as usize * v.examples_done.min(v.examples_total) / v.examples_total) as i32, 6, 3, col);
            }
            yy += 14;
            let line = format!("{}  ·  {} / {} examples  ·  step {}  ·  {:.1} tokens/s  ·  about {:.1} h of learning left", if v.phase.is_empty() { "-" } else { &v.phase }, v.examples_done, v.examples_total, v.step, v.tok_s, v.eta_h);
            cv.text(x + 12, yy, &fit(&line, w - 24), DIM, Size::S16, false);
            yy += 20;
            let saved = v.saved_ago_min.map(|m| format!("saved {} min ago", m)).unwrap_or_else(|| "not saved yet".into());
            let vers = if v.published.is_empty() { "no version published yet".to_string() } else { format!("published as {}", v.published.iter().map(|n| format!("v{}", n)).collect::<Vec<_>>().join(", ")) };
            let fin = v.final_eval.map(|(a, b)| format!("  ·  final evaluation {:.2} -> {:.2}", a, b)).unwrap_or_default();
            cv.text(x + 12, yy, &fit(&format!("{}  ·  {}  ·  {:.0} min of training{}", saved, vers, v.train_ms as f32 / 60_000.0, fin), w - 24), DIM, Size::S16, false);
            yy += 24;
            // charts: training loss / validation loss per evaluation round
            let half = (w - 36) / 2;
            cv.text(x + 12, yy, "training loss (recent steps)", DIM, Size::S16, false);
            cv.text(x + 24 + half, yy, "validation loss (green: inside the retention budget)", DIM, Size::S16, false);
            yy += 20;
            let lmax = v.losses.iter().fold(0.5f32, |a, &b| a.max(b));
            chart(cv, x + 12, yy, half, 70, &[(&v.losses, AI)], 0.0, lmax, None);
            let sc: Vec<f32> = v.scores.iter().map(|s| s.1).filter(|x| x.is_finite()).collect();
            let smax = sc.iter().fold(0.1f32, |a, &b| a.max(b)) * 1.1;
            let smin = sc.iter().fold(f32::MAX, |a, &b| a.min(b)) * 0.9;
            chart(cv, x + 24 + half, yy, half, 70, &[(&sc, GOOD)], if smin.is_finite() && smin < smax { smin } else { 0.0 }, smax, None);
            yy += 82;
            cv.text(x + 12, yy, "chapter", DIM, Size::S16, true);
            cv.text(x + w - 330, yy, "examples", DIM, Size::S16, true);
            cv.text(x + w - 200, yy, "loss start -> now", DIM, Size::S16, true);
            yy += 20;
            for c in v.chapters.iter() {
                let cc = if c.finished { GOOD } else { TEXT };
                cv.text(x + 12, yy, &fit(&c.name, w - 360), cc, Size::S16, false);
                cv.text(x + w - 330, yy, &format!("{}/{}{}", c.trained, c.total, if c.pass > 1 { format!(" x{}", c.pass) } else { String::new() }), cc, Size::S16, false);
                let l = if c.base.is_finite() { format!("{:.2} -> {:.2}{}", c.base, if c.now.is_finite() { c.now } else { c.base }, if c.finished { "  done" } else { "" }) } else { "not measured yet".into() };
                cv.text(x + w - 200, yy, &l, cc, Size::S16, false);
                yy += 20;
            }
            yy += 6;
        }
        let files = self.new_files.clone();
        for f in files.iter() {
            let bw = self.button(cv, x + 12, yy, "Import", &format!("learn import /aios/learn/{}", f));
            cv.text(x + 24 + bw, yy + 4, &fit(&format!("{}  (in /aios/learn)", f), w - bw - 40), TEXT, Size::S16, false);
            yy += 32;
        }
        *y = top + h + files.len() as i32 * 32 + 12;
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
    fn click(&mut self, x: i32, y: i32, _b: u8) -> Option<crate::ui::shell::Outcome> {
        let cmd = self.hits.iter().find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh).map(|h| h.4.clone())?;
        self.listed_ms = 0;
        Some(crate::ui::shell::run(&cmd))
    }

    fn title(&self) -> String {
        "Learning Center".into()
    }

    fn wheel(&mut self, lines: i32) {
        // wheel up (positive) shows what is above, like every other app
        self.scroll = (self.scroll - lines * 16).clamp(0, self.max_scroll);
    }

    fn render(&mut self, cv: &mut Canvas) {
        cv.reset_clip();
        cv.clear(BG);
        let st = local::status();
        let ls = knowledge::learn_state();
        let x = 14;
        let w = cv.w - 28;
        let mut y = 10 - self.scroll;
        self.hits.clear();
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

        // ---- knowledge packages (training packages: console only)
        self.knowledge(cv, x, w, &mut y);

        // ---- learning run
        section(cv, &mut y, "LEARNING FACTS");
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

        // ---- efficiency: what each request cost (Juku's episodes)
        let es = crate::ai::episodes::stats();
        section(cv, &mut y, &format!("EFFICIENCY  ·  {} requests recorded", es.total()));
        let rows = es.tiers.len().max(1) as i32;
        cv.round_rect(x, y, w, 52 + rows * 20, 10, PANEL);
        if es.total() == 0 {
            cv.text(x + 12, y + 8, &fit("no requests yet: every question to Juku is measured here", w - 24), DIM, Size::S16, false);
        } else {
            let head = format!("{:.0} % answered without the language model  ·  rated good {}, bad {}", es.without_model() * 100.0, es.good, es.bad);
            cv.text(x + 12, y + 8, &fit(&head, w - 24), TEXT, Size::S16, true);
            for (i, t) in es.tiers.iter().enumerate() {
                let energy = if t.measured > 0 { format!("  ·  {} each", crate::ai::episodes::wh(t.mj / t.measured as u64)) } else { String::new() };
                let line = format!("{:<12} {:>5} requests  {:>5} ok  ·  {} each{}", t.name, t.n, t.ok, crate::ai::episodes::secs(t.ms / t.n.max(1) as u64), energy);
                cv.text(x + 12, y + 30 + i as i32 * 20, &fit(&line, w - 24), DIM, Size::S16, false);
            }
            let foot = match es.wh_per_success() {
                Some(wh) => format!("{:.3} Wh per successful request (whole CPU package, idle included)", wh),
                None => "energy not measured here (no trusted RAPL counter)".into(),
            };
            cv.text(x + 12, y + 30 + rows * 20, &fit(&foot, w - 24), AI, Size::S16, false);
        }
        y += 64 + rows * 20;

        // ---- resources
        section(cv, &mut y, "RESOURCES");
        cv.round_rect(x, y, w, 50, 10, PANEL);
        let ai = cores::cores();
        let cl = if ai.is_empty() { "no AI cores claimed".to_string() } else { format!("AI cores: CPU {}  ·  CPU 0 (UI) {}", ai.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", "), if cores::ui_helping() { "is helping (idle)" } else { "helps after 5 idle minutes" }) };
        cv.text(x + 12, y + 8, &fit(&cl, w - 24), TEXT, Size::S16, false);
        let mem = st.model.as_ref().map(|m| format!("model {} MB + KV cache {} MB  ·  {}", m.file_mb, m.kv_mb, aios_engine::cpu::describe())).unwrap_or_else(|| aios_engine::cpu::describe().to_string());
        cv.text(x + 12, y + 28, &fit(&mem, w - 24), DIM, Size::S16, false);
        if let Some(f) = cores::fault_message() {
            cv.text(x + 12, y + 56, &fit(&format!("AI fault (contained): {}", f), w - 24), BAD, Size::S16, true);
        }
        let content_h = y + 80 + self.scroll;
        self.max_scroll = (content_h - cv.h).max(0);
        self.scroll = self.scroll.min(self.max_scroll);
    }
}
