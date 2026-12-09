//! Host tool for the AI-OS engine: correctness checks and benchmarks
//! against llama.cpp on the same machine and the same GGUF file.
//!
//!   aiengine info  <model.gguf>
//!   aiengine tok   <model.gguf> <text>
//!   aiengine gen   <model.gguf> <prompt> [-n N] [-t threads] [--chat] [--think] [--temp T] [--seed S]
//!   aiengine bench <model.gguf> [-p 512] [-n 128] [-t threads] [-r reps]
//!   aiengine ppl   <model.gguf> <text-file> [-c ctx] [-t threads]

use aios_engine::chat::{self, Msg};
use aios_engine::pool::Pool;
use aios_engine::qwen3::Model;
use aios_engine::sampler::{self, Params, Sampler};
use aios_engine::tokenizer::Utf8Stream;
use std::io::Write;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Persistent spinning workers: the same scheme the kernel uses on its AI
/// cores (no thread start-up cost per matmul).
struct SpinPool {
    n: usize,
    shared: Arc<Shared>,
}
struct Shared {
    job: AtomicPtr<()>,
    job_meta: AtomicPtr<()>,
    gen: AtomicUsize,
    done: AtomicUsize,
}

impl SpinPool {
    fn new(n: usize) -> SpinPool {
        let shared = Arc::new(Shared { job: AtomicPtr::new(std::ptr::null_mut()), job_meta: AtomicPtr::new(std::ptr::null_mut()), gen: AtomicUsize::new(0), done: AtomicUsize::new(0) });
        for i in 1..n {
            let s = shared.clone();
            std::thread::spawn(move || {
                let mut seen = 0;
                loop {
                    let mut spins = 0u32;
                    let g = loop {
                        let g = s.gen.load(Ordering::Acquire);
                        if g != seen {
                            break g;
                        }
                        spins += 1;
                        if spins > 20000 {
                            std::thread::yield_now();
                        } else {
                            std::hint::spin_loop();
                        }
                    };
                    seen = g;
                    let data = s.job.load(Ordering::Acquire);
                    let meta = s.job_meta.load(Ordering::Acquire);
                    let f: &(dyn Fn(usize) + Sync) = unsafe { std::mem::transmute((data, meta)) };
                    f(i);
                    s.done.fetch_add(1, Ordering::AcqRel);
                }
            });
        }
        SpinPool { n, shared }
    }
}

impl Pool for SpinPool {
    fn threads(&self) -> usize {
        self.n
    }
    fn run(&self, f: &(dyn Fn(usize) + Sync)) {
        if self.n == 1 {
            return f(0);
        }
        let (data, meta): (*mut (), *mut ()) = unsafe { std::mem::transmute(f) };
        self.shared.done.store(0, Ordering::Release);
        self.shared.job.store(data, Ordering::Release);
        self.shared.job_meta.store(meta, Ordering::Release);
        self.shared.gen.fetch_add(1, Ordering::AcqRel);
        f(0);
        while self.shared.done.load(Ordering::Acquire) < self.n - 1 {
            std::hint::spin_loop();
        }
    }
}


// ------------------------------------------------------------ tiny JSON

#[derive(Clone, Debug)]
enum J {
    Null,
    B(bool),
    N(f64),
    S(String),
    A(Vec<J>),
    O(Vec<(String, J)>),
}

impl J {
    fn get(&self, k: &str) -> &J {
        match self {
            J::O(v) => v.iter().find(|(kk, _)| kk == k).map(|(_, v)| v).unwrap_or(&J::Null),
            _ => &J::Null,
        }
    }
    fn s(&self) -> Option<&str> {
        if let J::S(s) = self { Some(s) } else { None }
    }
    fn arr(&self) -> &[J] {
        if let J::A(v) = self { v } else { &[] }
    }
    fn b(&self) -> bool {
        matches!(self, J::B(true))
    }
}

fn jparse(t: &str) -> Option<J> {
    let c: Vec<char> = t.chars().collect();
    let mut i = 0;
    let v = jval(&c, &mut i)?;
    Some(v)
}

fn jws(c: &[char], i: &mut usize) {
    while *i < c.len() && c[*i].is_whitespace() {
        *i += 1;
    }
}

fn jval(c: &[char], i: &mut usize) -> Option<J> {
    jws(c, i);
    match *c.get(*i)? {
        '{' => {
            *i += 1;
            let mut o = Vec::new();
            loop {
                jws(c, i);
                if c.get(*i) == Some(&'}') {
                    *i += 1;
                    return Some(J::O(o));
                }
                let J::S(k) = jval(c, i)? else { return None };
                jws(c, i);
                if c.get(*i) != Some(&':') {
                    return None;
                }
                *i += 1;
                o.push((k, jval(c, i)?));
                jws(c, i);
                if c.get(*i) == Some(&',') {
                    *i += 1;
                }
            }
        }
        '[' => {
            *i += 1;
            let mut a = Vec::new();
            loop {
                jws(c, i);
                if c.get(*i) == Some(&']') {
                    *i += 1;
                    return Some(J::A(a));
                }
                a.push(jval(c, i)?);
                jws(c, i);
                if c.get(*i) == Some(&',') {
                    *i += 1;
                }
            }
        }
        '"' => {
            *i += 1;
            let mut s = String::new();
            while *i < c.len() && c[*i] != '"' {
                if c[*i] == '\\' {
                    *i += 1;
                    match c.get(*i)? {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'u' => {
                            let h: String = c.get(*i + 1..*i + 5)?.iter().collect();
                            s.push(char::from_u32(u32::from_str_radix(&h, 16).ok()?).unwrap_or('?'));
                            *i += 4;
                        }
                        x => s.push(*x),
                    }
                } else {
                    s.push(c[*i]);
                }
                *i += 1;
            }
            *i += 1;
            Some(J::S(s))
        }
        't' => {
            *i += 4;
            Some(J::B(true))
        }
        'f' => {
            *i += 5;
            Some(J::B(false))
        }
        'n' => {
            *i += 4;
            Some(J::Null)
        }
        _ => {
            let st = *i;
            while *i < c.len() && (c[*i].is_ascii_digit() || "+-.eE".contains(c[*i])) {
                *i += 1;
            }
            c[st..*i].iter().collect::<String>().parse().ok().map(J::N)
        }
    }
}

/// One benchmark item, run the way the kernel runs a chat turn after the
/// cached system prompt: returns (raw first reply, final answer).
fn skills_turn(pool: &dyn Pool, m: &Model, prefix: &[u8], ad: Option<&dyn aios_engine::qwen3::Adapter>, history: &[(String, String)], q: &str, result: &str) -> (String, String, Option<String>) {
    let now = "[now: Sunday 6 December 2026, 13:30 (EET)]\n";
    let lang = |t: &str| if aios_engine::reflex::is_estonian(t) { "[The user writes in Estonian: answer in Estonian.]\n" } else { "" };
    let mut msgs: Vec<Msg> = Vec::new();
    for (role, text) in history {
        msgs.push(Msg::new(role, &if role == "user" { format!("{}{}", now, text) } else { text.clone() }));
    }
    msgs.push(Msg::new("user", &format!("{}{}{}", now, lang(q), q)));
    let calltok = chat::call_tokens(&m.tok);
    let foreign = chat::foreign_tokens(&m.tok);
    let ban_foreign = !q.chars().any(chat::foreign_script);
    let gen = |msgs: &[Msg], allow: bool| -> String {
        let mut s = m.session(4096);
        assert!(s.load_prefix(prefix, 0));
        let p = s.pos;
        let text = chat::render(&m.tok, msgs, false);
        let ids = m.tok.encode(&text, true);
        assert_eq!(&ids[..p], &s.tokens[..p], "system prompt tokens differ");
        let mut lg = m.forward_with(pool, &mut s, &ids[p..], false, ad).unwrap();
        let mut out = Vec::new();
        for _ in 0..160 {
            if !allow {
                for &t in &calltok { lg[t as usize] = f32::NEG_INFINITY; }
            }
            if ban_foreign {
                for &t in &foreign { lg[t as usize] = f32::NEG_INFINITY; }
            }
            let t = sampler::argmax(&lg);
            if m.tok.eot.contains(&t) { break; }
            out.push(t);
            lg = m.forward_with(pool, &mut s, &[t], false, ad).unwrap();
        }
        m.tok.decode(&out)
    };
    // the system prompt as messages: render() puts it first
    let sys = std::fs::read_to_string(std::env::var("AIOS_SYSTEM").unwrap()).unwrap();
    let sys_body = sys.trim_start_matches("<|im_start|>system\n").trim_end_matches('\n').trim_end_matches("<|im_end|>").to_string();
    let mut full = vec![Msg::new("system", &sys_body)];
    full.extend(msgs.iter().cloned());
    let first = gen(&full, true);
    let call = chat::tool_calls(&first).into_iter().next().map(|c| c.to_string());
    if call.is_none() {
        return (first.clone(), chat::strip_tool_calls(&first).trim().to_string(), None);
    }
    full.push(Msg::new("assistant", &first));
    full.push(Msg::new("tool", result));
    let ans = gen(&full, false);
    (first, ans.trim().to_string(), call)
}

/// JSON text in the model's own style: {"name": "x", "arguments": {"a": 1}}
fn jdump(v: &J) -> String {
    match v {
        J::Null => "null".into(),
        J::B(b) => b.to_string(),
        J::N(n) => if n.fract() == 0.0 { format!("{}", *n as i64) } else { n.to_string() },
        J::S(s) => {
            let mut o = String::from("\"");
            for c in s.chars() {
                match c {
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    '\n' => o.push_str("\\n"),
                    c => o.push(c),
                }
            }
            o.push('"');
            o
        }
        J::A(a) => format!("[{}]", a.iter().map(jdump).collect::<Vec<_>>().join(", ")),
        J::O(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", jdump(&J::S(k.clone())), jdump(v))).collect::<Vec<_>>().join(", ")),
    }
}

fn is_english(t: &str) -> bool {
    t.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["the", "is", "are", "you", "your", "and", "of", "to", "it", "this", "that", "with", "for", "i"].contains(&w))
}

fn arg<T: std::str::FromStr>(a: &[String], flag: &str, d: T) -> T {
    a.iter().position(|x| x == flag).and_then(|i| a.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(d)
}

fn load(path: &str) -> Model {
    let t = Instant::now();
    let data = std::fs::read(path).expect("read model");
    let m = Model::load(data).unwrap_or_else(|e| panic!("load: {}", e));
    eprintln!(
        "loaded {} ({}, {} layers, dim {}, {} heads/{} kv, ff {}, vocab {}{}) {:.0} MB in {:.2}s, {}",
        m.cfg.name, m.cfg.arch, m.cfg.n_layer, m.cfg.dim, m.cfg.n_head, m.cfg.n_kv, m.cfg.ff, m.cfg.vocab, if m.tok.hybrid_think { ", hybrid thinking" } else { "" },
        m.file_bytes as f64 / 1e6, t.elapsed().as_secs_f64(), aios_engine::cpu::describe()
    );
    m
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: aiengine info|tok|gen|bench|ppl <model.gguf> ...");
        std::process::exit(2);
    }
    if a.iter().any(|x| x == "--scalar") {
        aios_engine::cpu::force_scalar(true);
    }
    let threads = arg(&a, "-t", std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4));
    let pool = SpinPool::new(threads);
    match a[1].as_str() {
        "info" => {
            let data = std::fs::read(&a[2]).unwrap();
            let g = aios_engine::gguf::Gguf::parse(&data).unwrap();
            for (k, v) in &g.kv {
                let s = format!("{:?}", v);
                println!("{} = {}", k, if s.len() > 100 { format!("{}...", &s[..100]) } else { s });
            }
            let mut types = std::collections::BTreeMap::new();
            for t in &g.tensors {
                *types.entry(t.ty.name()).or_insert(0usize) += t.bytes;
            }
            println!("tensors: {} {:?}", g.tensors.len(), types);
            for t in g.tensors.iter().take(16) {
                println!("  {} {:?} {:?}", t.name, t.dims, t.ty);
            }
        }
        "tok" => {
            let m = load(&a[2]);
            let ids = m.tok.encode(&a[3], true);
            println!("{:?}", ids);
            println!("{:?}", m.tok.decode(&ids));
        }
        "gen" => {
            let m = load(&a[2]);
            let n: usize = arg(&a, "-n", 64);
            let chat = a.iter().any(|x| x == "--chat");
            let think = a.iter().any(|x| x == "--think");
            let temp: f32 = arg(&a, "--temp", 0.0);
            let prompt = if chat { chat::render(&m.tok, &[Msg::new("user", &a[3])], think) } else { a[3].clone() };
            let ids = m.tok.encode(&prompt, true);
            let mut s = m.session(4096);
            let mut smp = Sampler::new(if temp > 0.0 { Params { temperature: temp, ..Params::chat() } } else { Params::greedy() }, arg(&a, "--seed", 42));
            let t0 = Instant::now();
            let mut logits = m.forward(&pool, &mut s, &ids, false).unwrap();
            let tp = t0.elapsed().as_secs_f64();
            let mut out = Utf8Stream::default();
            let mut gen = Vec::new();
            let t1 = Instant::now();
            for _ in 0..n {
                let t = smp.sample(&mut logits, &s.tokens);
                gen.push(t);
                if m.tok.eot.contains(&t) {
                    break;
                }
                print!("{}", out.push(m.tok.piece(t)));
                std::io::stdout().flush().ok();
                logits = m.forward(&pool, &mut s, &[t], false).unwrap();
            }
            let tg = t1.elapsed().as_secs_f64();
            println!();
            eprintln!("tokens: {:?}", gen);
            eprintln!(
                "prompt {} tok in {:.3}s ({:.1} tok/s), generated {} tok in {:.3}s ({:.2} tok/s), {} threads",
                ids.len(), tp, ids.len() as f64 / tp, gen.len(), tg, gen.len() as f64 / tg, threads
            );
        }
        "bench" => {
            let m = load(&a[2]);
            let pp: usize = arg(&a, "-p", 512);
            let tg: usize = arg(&a, "-n", 128);
            let reps: usize = arg(&a, "-r", 3);
            let toks: Vec<u32> = (0..pp).map(|i| (1000 + i * 7) as u32 % m.cfg.vocab as u32).collect();
            let mut best_pp = 0f64;
            let mut best_tg = 0f64;
            for _ in 0..reps {
                let mut s = m.session(pp + tg + 8);
                let t = Instant::now();
                m.forward(&pool, &mut s, &toks, false).unwrap();
                best_pp = best_pp.max(pp as f64 / t.elapsed().as_secs_f64());
                let mut s = m.session(tg + 8);
                let t = Instant::now();
                let mut tok = 1000u32;
                for _ in 0..tg {
                    let l = m.forward(&pool, &mut s, &[tok], false).unwrap();
                    tok = sampler::argmax(&l);
                }
                best_tg = best_tg.max(tg as f64 / t.elapsed().as_secs_f64());
            }
            if aios_engine::qwen3::prof::on() { eprintln!("{}", aios_engine::qwen3::prof::report()); }
            println!("model={} threads={} pp{}={:.1} tok/s tg{}={:.2} tok/s ({})", m.cfg.name, threads, pp, best_pp, tg, best_tg, aios_engine::cpu::describe());
        }
        "ppl" => {
            let m = load(&a[2]);
            let text = std::fs::read_to_string(&a[3]).unwrap();
            let ctx: usize = arg(&a, "-c", 512);
            let lora = a.iter().position(|x| x == "--lora").and_then(|i| a.get(i + 1)).map(|p| aios_engine::train::LoraSet::from_gguf(&m, &std::fs::read(p).unwrap()).unwrap());
            let ids = m.tok.encode(&text, false);
            let chunks: usize = arg(&a, "--chunks", 8);
            let (mut nll, mut cnt) = (0f64, 0usize);
            let t = Instant::now();
            for c in ids.chunks_exact(ctx).take(chunks) {
                let mut s = m.session(ctx);
                let l = m.forward_with(&pool, &mut s, c, true, lora.as_ref().map(|l| l as &dyn aios_engine::qwen3::Adapter)).unwrap();
                let v = m.cfg.vocab;
                // score the second half of each window (like llama-perplexity)
                for i in ctx / 2..ctx - 1 {
                    nll -= sampler::log_prob(&l[i * v..(i + 1) * v], c[i + 1]) as f64;
                    cnt += 1;
                }
                eprint!("[{:.4}]", (nll / cnt as f64).exp());
            }
            eprintln!();
            println!("perplexity {:.4} over {} tokens ({:.1}s)", (nll / cnt as f64).exp(), cnt, t.elapsed().as_secs_f64());
        }
        "mktiny" => {
            // aiengine mktiny <donor.gguf> <out.gguf> [--layers 2 --dim 128 --ff 384 --name "..."]
            let g = if a[2] == "bytes" {
                aios_engine::synth::byte_vocab()
            } else {
                let data = std::fs::read(&a[2]).unwrap();
                aios_engine::gguf::Gguf::parse(&data).unwrap()
            };
            let dim = arg(&a, "--dim", 128usize);
            let shape = aios_engine::synth::Shape { layers: arg(&a, "--layers", 2), dim, heads: 4, kv_heads: 2, head_dim: dim / 4, ff: arg(&a, "--ff", dim * 3), ctx: 4096 };
            let name = a.iter().position(|x| x == "--name").and_then(|i| a.get(i + 1)).map(|s| s.as_str()).unwrap_or("AIOS tiny test");
            let out = aios_engine::synth::random_qwen3(&g, &shape, name, arg(&a, "--seed", 7));
            std::fs::write(&a[3], &out).unwrap();
            println!("wrote {} ({} bytes)", a[3], out.len());
        }
        "kbench" => {
            // aiengine kbench <model> [--b 120] [-t threads]
            static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            let m = load(&a[2]);
            let now = || START.get_or_init(Instant::now).elapsed().as_nanos() as u64;
            for l in aios_engine::kbench::run(&pool, &m, arg(&a, "--b", 120), &now) {
                println!("{}", l);
            }
        }
        "l1bench" => {
            // kernel speed with weights and activations in L1 (8 rows, 4 tokens)
            let m = load(&a[2]);
            let w = &m.layers[12].gate;
            let x: Vec<f32> = (0..4 * w.cols).map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5).collect();
            let qa = aios_engine::kquant::Q8K::new(&x, 4, w.cols);
            let rows: Vec<&[u8]> = (0..8).map(|r| w.row(r)).collect();
            let act: [(&[i8], &[f32], &[i16]); 4] = core::array::from_fn(|i| qa.row(i));
            let mut res = [0f32; 4];
            let reps = 20000;
            let t = Instant::now();
            let mut sink = 0f32;
            for i in 0..reps {
                aios_engine::kquant::dot_q4k_q8k(rows[i % 8], &act, &mut res);
                sink += res[0];
            }
            let s = t.elapsed().as_secs_f64();
            println!("Q4K in L1: {:.1} GMAC/s ({})", (reps * 4 * w.cols) as f64 / s / 1e9, sink);
            let w = &m.layers[12].down;
            let x: Vec<f32> = (0..4 * w.cols).map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5).collect();
            let qa = aios_engine::kquant::Q8K::new(&x, 4, w.cols);
            let rows: Vec<&[u8]> = (0..2).map(|r| w.row(r)).collect();
            let act: [(&[i8], &[f32], &[i16]); 4] = core::array::from_fn(|i| qa.row(i));
            let t = Instant::now();
            for i in 0..reps / 4 {
                aios_engine::kquant::dot_q6k_q8k(rows[i % 2], &act, &mut res);
                sink += res[0];
            }
            let s = t.elapsed().as_secs_f64();
            println!("Q6K in L1: {:.1} GMAC/s ({})", (reps / 4 * 4 * w.cols) as f64 / s / 1e9, sink);
        }
        "dqbench" => {
            // aiengine dqbench <model>: single-thread dequantization speed per type
            let m = load(&a[2]);
            let mut buf = vec![0f32; 1 << 16];
            for l in m.layers.iter().take(4) {
                for (nm, w) in [("wq", &l.wq), ("down", &l.down), ("wv", &l.wv)] {
                    let t = Instant::now();
                    let mut n = 0usize;
                    for r in 0..w.rows {
                        let row = w.row(r);
                        aios_engine::kernels::dequant_row(w.ty, row, &mut buf[..w.cols]);
                        n += w.cols;
                    }
                    let s = t.elapsed().as_secs_f64();
                    println!("{} {:?}: {:.2} ns/value", nm, w.ty.name(), s * 1e9 / n as f64);
                }
            }
        }
        "trainprof" => {
            // aiengine trainprof <model> [--tokens 120] [--prefix 1314] [--reps 2] [-t threads]
            use std::sync::atomic::Ordering;
            static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            fn now_ns() -> u64 {
                START.get_or_init(Instant::now).elapsed().as_nanos() as u64
            }
            let m = load(&a[2]);
            let n: usize = arg(&a, "--tokens", 120);
            let pn: usize = arg(&a, "--prefix", 1314);
            let reps: usize = arg(&a, "--reps", 2);
            let text = include_str!("../../data/general_text.txt").repeat(4);
            let ids = m.tok.encode(&text, false);
            let prefix = if pn > 0 {
                let mut s = m.session(pn + 8);
                m.forward_with(&pool, &mut s, &ids[..pn], false, None).unwrap();
                Some(aios_engine::train::Prefix::from_session(&s))
            } else {
                None
            };
            let toks: Vec<u32> = ids[pn..pn + n].to_vec();
            let mask: Vec<bool> = (0..n).map(|i| i >= n / 3).collect();
            let mut set = aios_engine::train::LoraSet::new(&m, aios_engine::train::LoraCfg { rank: 8, alpha: 16.0, targets: [true; 7] }, 7);
            set.zero_grad();
            aios_engine::train::step_with(&pool, &m, &mut set, prefix.as_ref(), &toks, &mask, true);
            aios_engine::train::PROF_CLOCK.store(now_ns as fn() -> u64 as usize, Ordering::Relaxed);
            let t0 = Instant::now();
            let mut last_loss = 0f32;
            for _ in 0..reps {
                set.zero_grad();
                last_loss = aios_engine::train::step_with(&pool, &m, &mut set, prefix.as_ref(), &toks, &mask, true).loss;
            }
            let gn = set.adam(0.0, 0.0, 1e9);
            println!("gradient norm {:.6}", gn);
            let total = t0.elapsed().as_secs_f64() / reps as f64;
            let names = ["fwd matmul", "fwd attention", "head + loss", "bwd matmul_t", "bwd attention", "adapters", "other"];
            println!("{} tokens after a {}-token prefix: {:.2} s/step, {:.1} tok/s, loss {:.4}", n, pn, total, n as f64 / total, last_loss);
            for (i, nm) in names.iter().enumerate() {
                let s = aios_engine::train::PROF[i].load(Ordering::Relaxed) as f64 / 1e9 / reps as f64;
                println!("  {:<14} {:>7.2} s  {:>5.1} %", nm, s, 100.0 * s / total);
            }
        }
        "train" => {
            // aiengine train <model> <qa.txt> --out adapter.gguf [--steps 60 --lr 2e-4 --rank 8]
            let m = load(&a[2]);
            let data = aios_engine::train::parse_qa(&std::fs::read_to_string(&a[3]).unwrap());
            let sys = "You are the built-in assistant of AI-OS, an operating system written from scratch in Rust. You run locally on this machine's CPU. Answer concisely.";
            let enc: Vec<_> = data.iter().map(|s| aios_engine::train::encode_sample(&m, sys, s)).collect();
            let steps: usize = arg(&a, "--steps", 60);
            let lr: f32 = arg(&a, "--lr", 2e-4);
            let rank: usize = arg(&a, "--rank", 8);
            let mut set = aios_engine::train::LoraSet::new(&m, aios_engine::train::LoraCfg { rank, alpha: 2.0 * rank as f32, targets: [true; 7] }, 7);
            eprintln!("{} samples, {} trainable parameters (rank {})", enc.len(), set.params(), rank);
            let t0 = Instant::now();
            let mut toks_seen = 0;
            for st in 0..steps {
                let (t, mk) = &enc[st % enc.len()];
                set.zero_grad();
                let r = aios_engine::train::step(&pool, &m, &mut set, t, mk, true);
                let cur_lr = lr * (1.0 - st as f32 / steps as f32).max(0.1);
                let gn = set.adam(cur_lr, 0.0, 1.0);
                toks_seen += t.len();
                if st % 5 == 0 || st == steps - 1 {
                    eprintln!("step {:>4} loss {:.4} grad-norm {:.3} lr {:.2e}  {:.1} tok/s", st, r.loss, gn, cur_lr, toks_seen as f64 / t0.elapsed().as_secs_f64());
                }
            }
            let out = a.iter().position(|x| x == "--out").and_then(|i| a.get(i + 1)).cloned().unwrap_or("adapter.gguf".into());
            std::fs::write(&out, set.to_gguf(&m.cfg.arch, "aios-facts")).unwrap();
            println!("trained {} steps in {:.1}s, adapter written to {}", steps, t0.elapsed().as_secs_f64(), out);
        }
        "learn" => {
            // aiengine learn <model> <facts.txt> <eval.txt> <general_prompts.txt> <general_text.txt> [--out a.gguf]
            use aios_engine::learn::{self, EvalSet, Example, LearnCfg, Verdict};
            let m = load(&a[2]);
            let sys = "You are the built-in assistant of AI-OS, an operating system written from scratch in Rust. You run locally on this machine's CPU. Answer concisely.";
            let ex = |path: &str| -> Vec<Example> {
                aios_engine::train::parse_qa(&std::fs::read_to_string(path).unwrap()).iter().map(|s| {
                    let (toks, mask) = aios_engine::train::encode_sample(&m, sys, s);
                    Example { toks, mask }
                }).collect()
            };
            let new = ex(&a[3]);
            let knowledge = ex(&a[4]);
            let prompts: Vec<String> = std::fs::read_to_string(&a[5]).unwrap().lines().filter_map(|l| l.strip_prefix("Q: ").map(String::from)).collect();
            let t0 = Instant::now();
            let all_replay = learn::replay_set(&pool, &m, sys, &prompts, 60);
            let (replay, held) = all_replay.split_at(all_replay.len() * 3 / 4);
            eprintln!("replay: {} base-model answers for training, {} held out ({:.1}s)", replay.len(), held.len(), t0.elapsed().as_secs_f64());
            let text = m.tok.encode(&std::fs::read_to_string(&a[6]).unwrap(), false);
            let eval = EvalSet { knowledge, retention: held.to_vec(), text: text[..text.len().min(4 * 512)].to_vec(), ctx: 512 };
            let base = learn::evaluate(&pool, &m, None, &eval);
            eprintln!("base: knowledge {:.3} retention {:.3} ppl {:.2}", base.knowledge, base.retention, base.ppl);
            let cfg = LearnCfg { steps: arg(&a, "--steps", 60), lr: arg(&a, "--lr", 2e-4), replay_per_new: arg(&a, "--replay", 1), eval_every: arg(&a, "--eval-every", 10), ..LearnCfg::default() };
            let (set, verdict, _) = learn::learn(&pool, &m, &new, replay, &eval, &base, &cfg, &mut |p| {
                if let learn::Progress::Eval { step, report, within } = p {
                    eprintln!("step {:>3}: eval knowledge {:.3} retention {:.3} ppl {:.2} {}", step, report.knowledge, report.retention, report.ppl, if within { "ok" } else { "over budget" });
                }
                true
            });
            match verdict {
                Verdict::Accepted { step, report } => println!("ACCEPTED checkpoint from step {}: knowledge {:.3} -> {:.3}, retention {:.3} -> {:.3}, ppl {:.2} -> {:.2} ({:.0}s)", step, base.knowledge, report.knowledge, base.retention, report.retention, base.ppl, report.ppl, t0.elapsed().as_secs_f64()),
                Verdict::Rejected { reason, .. } => println!("REJECTED (rolled back): {}", reason),
                Verdict::Cancelled => println!("cancelled"),
            }
            if let (Some(s), Some(out)) = (set, a.iter().position(|x| x == "--out").and_then(|i| a.get(i + 1))) {
                std::fs::write(out, s.to_gguf(&m.cfg.arch, "aios-learned")).unwrap();
                println!("adapter written to {}", out);
            }
        }
        "questions" => {
            let m = load(&a[2]);
            for s in aios_engine::train::parse_qa(&std::fs::read_to_string(&a[3]).unwrap()).iter().take(4) {
                println!("FACT: {}", s.response);
                for q in aios_engine::learn::questions_for(&pool, &m, &s.response, 3, 5) {
                    println!("   Q: {}", q);
                }
            }
        }
        "skills-train" => {
            // aiengine skills-train <model> <system_prompt.txt> <train.jsonl> --out a.gguf [--epochs 1 --lr 2e-4 --rank 8]
            // 1. the model writes the final answers itself (after the given tool
            //    call and result); answers that fail the checks are dropped
            // 2. LoRA training of the model's turns after the fixed system prompt
            use aios_engine::train::{LoraCfg, LoraSet, Prefix};
            let m = load(&a[2]);
            let sys = std::fs::read_to_string(&a[3]).unwrap();
            let sys_body = sys.trim_start_matches("<|im_start|>system\n").trim_end_matches('\n').trim_end_matches("<|im_end|>").to_string();
            let t0 = Instant::now();
            let mut s0 = m.session(4096);
            let pre_ids = m.tok.encode(&sys, true);
            m.forward_with(&pool, &mut s0, &pre_ids, false, None).unwrap();
            let prefix_bytes = s0.save_prefix(0);
            let px = Prefix::from_session(&s0);
            drop(s0);
            let pn = px.n;
            eprintln!("system prompt {} tokens in {:.1}s", pn, t0.elapsed().as_secs_f64());
            let calltok = chat::call_tokens(&m.tok);
            let foreign = chat::foreign_tokens(&m.tok);
            let now = "[now: Sunday 6 December 2026, 13:30 (EET)]\n";
            let lang = |t: &str| if aios_engine::reflex::is_estonian(t) { "[The user writes in Estonian: answer in Estonian.]\n" } else { "" };
            let generate = |text: &str, allow: bool, ban_foreign: bool| -> String {
                let mut s = m.session(4096);
                assert!(s.load_prefix(&prefix_bytes, 0));
                let ids = m.tok.encode(text, true);
                assert_eq!(&ids[..pn], &pre_ids[..], "system prompt tokens differ");
                let mut lg = m.forward_with(&pool, &mut s, &ids[pn..], false, None).unwrap();
                let mut out = Vec::new();
                for _ in 0..200 {
                    if !allow { for &t in &calltok { lg[t as usize] = f32::NEG_INFINITY; } }
                    if ban_foreign { for &t in &foreign { lg[t as usize] = f32::NEG_INFINITY; } }
                    let t = sampler::argmax(&lg);
                    if m.tok.eot.contains(&t) { break; }
                    out.push(t);
                    lg = m.forward_with(&pool, &mut s, &[t], false, None).unwrap();
                }
                m.tok.decode(&out).trim().to_string()
            };
            // ---- 1. answers (cached next to the training file)
            let cache = format!("{}.answers", a[4]);
            let mut answers: Vec<String> = std::fs::read_to_string(&cache).map(|t| t.lines().map(|l| l.replace("\\n", "\n")).collect()).unwrap_or_default();
            let items: Vec<J> = std::fs::read_to_string(&a[4]).unwrap().lines().map(|l| jparse(l).unwrap()).collect();
            let mut samples: Vec<(Vec<u32>, Vec<bool>)> = Vec::new();
            let (mut dropped, mut mismatch) = (0, 0);
            for (idx, it) in items.iter().enumerate() {
                let q = it.get("q").s().unwrap();
                let et = it.get("et").b();
                let mut msgs = vec![Msg::new("system", &sys_body)];
                for p in it.get("history").arr() {
                    let (role, text) = (p.arr()[0].s().unwrap(), p.arr()[1].s().unwrap());
                    msgs.push(Msg::new(role, &if role == "user" { format!("{}{}", now, text) } else { text.to_string() }));
                }
                msgs.push(Msg::new("user", &format!("{}{}{}", now, lang(q), q)));
                let ctx1 = chat::render(&m.tok, &msgs, false);
                let call = match it.get("call") { J::Null => None, c => Some(format!("<tool_call>\n{}\n</tool_call>", jdump(c))) };
                let result = it.get("result").s().unwrap_or("").to_string();
                let ctx2 = format!("\n<|im_start|>user\n<tool_response>\n{}\n</tool_response><|im_end|>\n<|im_start|>assistant\n", result);
                let answer = if idx < answers.len() {
                    answers[idx].clone()
                } else {
                    let ban = !q.chars().any(chat::foreign_script);
                    let ans = match &call {
                        Some(c) => generate(&format!("{}{}<|im_end|>{}", ctx1, c, ctx2), false, ban),
                        None => generate(&ctx1, false, ban),
                    };
                    answers.push(ans.clone());
                    std::fs::write(&cache, answers.iter().map(|a| a.replace('\n', "\\n")).collect::<Vec<_>>().join("\n")).unwrap();
                    eprintln!("[{}/{}] {:.0}s  {}  ->  {}", idx + 1, items.len(), t0.elapsed().as_secs_f64(), q, ans.replace('\n', " ").chars().take(120).collect::<String>());
                    ans
                };
                // checks: the user's language, not empty, numbers from the tool result
                let name = it.get("call").get("name").s().unwrap_or("");
                let nums: Vec<String> = result.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).filter(|w| w.chars().filter(|c| c.is_ascii_digit()).count() >= 1 && w.len() <= 8).map(|w| w.trim_matches('.').to_string()).collect();
                let lang_ok = if et { !is_english(&answer) } else { is_english(&answer) };
                let num_ok = !matches!(name, "get_weather" | "calculate" | "system_info") || nums.iter().any(|n| !n.is_empty() && answer.contains(n.as_str()));
                if answer.is_empty() || answer.contains("<tool_call>") || !lang_ok || !num_ok || answer.len() > 900 {
                    dropped += 1;
                    eprintln!("  dropped ({}{}): {}", if lang_ok { "" } else { "language " }, if num_ok { "" } else { "facts" }, q);
                    continue;
                }
                // ---- tokens: context | target | context | target
                let mut segs: Vec<(String, bool)> = vec![(ctx1.clone(), false)];
                if let Some(c) = &call {
                    segs.push((format!("{}<|im_end|>", c), true));
                    segs.push((ctx2.clone(), false));
                }
                segs.push((format!("{}<|im_end|>", answer), true));
                let mut toks = Vec::new();
                let mut mask = Vec::new();
                for (text, tgt) in &segs {
                    let ids = m.tok.encode(text, true);
                    mask.extend(std::iter::repeat(*tgt).take(ids.len()));
                    toks.extend(ids);
                }
                let whole: String = segs.iter().map(|s| s.0.as_str()).collect();
                if m.tok.encode(&whole, true) != toks || toks[..pn] != pre_ids[..] {
                    mismatch += 1;
                    continue;
                }
                samples.push((toks[pn..].to_vec(), mask[pn..].to_vec()));
            }
            eprintln!("{} training samples ({} dropped by the checks, {} tokenization mismatches), answers in {:.0}s", samples.len(), dropped, mismatch, t0.elapsed().as_secs_f64());
            // ---- 2. training
            let epochs: usize = arg(&a, "--epochs", 1);
            let lr: f32 = arg(&a, "--lr", 2e-4);
            let rank: usize = arg(&a, "--rank", 8);
            let mut set = LoraSet::new(&m, LoraCfg { rank, alpha: 2.0 * rank as f32, targets: [true; 7] }, 7);
            let total = epochs * samples.len();
            let mut order: Vec<usize> = (0..samples.len()).collect();
            let mut rng = 12345u64;
            let t1 = Instant::now();
            let mut avg = 0f32;
            for st in 0..total {
                if st % samples.len() == 0 {
                    for i in (1..order.len()).rev() {
                        rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17;
                        order.swap(i, (rng % (i as u64 + 1)) as usize);
                    }
                }
                let (t, mk) = &samples[order[st % samples.len()]];
                set.zero_grad();
                let r = aios_engine::train::step_with(&pool, &m, &mut set, Some(&px), t, mk, true);
                let warm = ((st + 1) as f32 / 10.0).min(1.0);
                let cur_lr = lr * warm * (1.0 - st as f32 / total as f32).max(0.1);
                let gn = set.adam(cur_lr, 0.0, 1.0);
                avg = if st == 0 { r.loss } else { 0.9 * avg + 0.1 * r.loss };
                eprintln!("step {:>4}/{} loss {:.3} (avg {:.3}) grad {:.2} lr {:.1e}  {} tokens  {:.0}s", st + 1, total, r.loss, avg, gn, cur_lr, t.len(), t1.elapsed().as_secs_f64());
            }
            let out = a.iter().position(|x| x == "--out").and_then(|i| a.get(i + 1)).cloned().unwrap_or("os-skills.gguf".into());
            std::fs::write(&out, set.to_gguf(&m.cfg.arch, "aios-os-skills")).unwrap();
            println!("trained {} steps on {} samples in {:.0}s, adapter written to {}", total, samples.len(), t1.elapsed().as_secs_f64(), out);
        }
        "skills" => {
            // aiengine skills <model> <system_prompt.txt> <bench.jsonl> [--adapter a.gguf] [--only N]
            // the OS-skills benchmark: right tool, right argument, answer in
            // the user's language with the facts from the tool result
            let m = load(&a[2]);
            std::env::set_var("AIOS_SYSTEM", &a[3]);
            let sys = std::fs::read_to_string(&a[3]).unwrap();
            let lora = a.iter().position(|x| x == "--adapter").map(|i| aios_engine::train::LoraSet::from_gguf(&m, &std::fs::read(&a[i + 1]).unwrap()).unwrap());
            let ad = lora.as_ref().map(|l| l as &dyn aios_engine::qwen3::Adapter);
            let only: usize = arg(&a, "--only", usize::MAX);
            let t0 = Instant::now();
            let mut s0 = m.session(4096);
            let ids = m.tok.encode(&sys, true);
            m.forward_with(&pool, &mut s0, &ids, false, None).unwrap();
            let prefix = s0.save_prefix(0);
            eprintln!("system prompt {} tokens in {:.1}s", ids.len(), t0.elapsed().as_secs_f64());
            let (mut n, mut tool_ok, mut arg_ok, mut arg_n, mut lang_ok, mut must_ok, mut must_n, mut reflexed) = (0, 0, 0, 0, 0, 0, 0, 0);
            for line in std::fs::read_to_string(&a[4]).unwrap().lines().take(only) {
                let it = jparse(line).expect("bench line");
                let q = it.get("q").s().unwrap().to_string();
                if aios_engine::reflex::reflex(&q).is_some() {
                    reflexed += 1;
                }
                let hist: Vec<(String, String)> = it.get("history").arr().iter().map(|p| (p.arr()[0].s().unwrap().to_string(), p.arr()[1].s().unwrap().to_string())).collect();
                let want = it.get("tool").s().map(String::from);
                let ti = Instant::now();
                let (first, ans, call) = skills_turn(&pool, &m, &prefix, ad, &hist, &q, it.get("result").s().unwrap_or(""));
                let name = call.as_ref().and_then(|c| c.split("\"name\"").nth(1)).and_then(|r| r.split('"').nth(1)).map(String::from);
                n += 1;
                let must0: Vec<String> = it.get("must").arr().iter().filter_map(|v| v.s()).map(|v| v.to_lowercase()).collect();
                // arithmetic done right without the calculator also counts
                let tok = name == want || (want.as_deref() == Some("calculate") && name.is_none() && must0.iter().any(|x| ans.to_lowercase().contains(x.as_str())));
                tool_ok += tok as usize;
                let args: Vec<String> = it.get("arg").arr().iter().filter_map(|v| v.s()).map(|v| v.to_lowercase()).collect();
                let mut aok = true;
                if !args.is_empty() {
                    arg_n += 1;
                    let c = call.clone().unwrap_or_default().to_lowercase();
                    aok = tok && (name.is_none() || args.iter().any(|x| c.contains(x.as_str())));
                    arg_ok += aok as usize;
                }
                let et = it.get("et").b();
                let english = ans.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["the", "is", "are", "you", "your", "and", "of", "to", "it", "this", "that", "with", "for", "i"].contains(&w));
                let lok = if et { !english } else { english || !aios_engine::reflex::is_estonian(&ans) };
                lang_ok += lok as usize;
                let must: Vec<String> = it.get("must").arr().iter().filter_map(|v| v.s()).map(|v| v.to_lowercase()).collect();
                let mut mok = true;
                if !must.is_empty() {
                    must_n += 1;
                    mok = must.iter().any(|x| ans.to_lowercase().contains(x.as_str()));
                    must_ok += mok as usize;
                }
                let mark = |b: bool| if b { "ok" } else { "--" };
                println!("{:>2} tool {} arg {} lang {} fact {}  {:>4.1}s  {}\n      call: {}\n      answer: {}", n, mark(tok), mark(aok), mark(lok), mark(mok), ti.elapsed().as_secs_f64(), q, call.as_deref().unwrap_or(if first.contains("tool_call") { "(malformed)" } else { "-" }).replace('\n', " "), ans.replace('\n', " ").chars().take(220).collect::<String>());
            }
            let pc = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
            println!("\nRESULT  tool {:.0}% ({}/{})  argument {:.0}% ({}/{})  language {:.0}% ({}/{})  facts {:.0}% ({}/{})  [{} of {} would be reflexes]  {:.0}s",
                pc(tool_ok, n), tool_ok, n, pc(arg_ok, arg_n), arg_ok, arg_n, pc(lang_ok, n), lang_ok, n, pc(must_ok, must_n), must_ok, must_n, reflexed, n, t0.elapsed().as_secs_f64());
        }
        "agent" => {
            // aiengine agent <model> "<question>"... : tool-calling dry run with
            // stand-in tool results (the kernel prompt and tool list)
            use aios_engine::chat::{self, Msg};
            let m = load(&a[2]);
            let tools = include_str!("../../data/agent_tools.jsonl");
            let sys = format!("You are the built-in assistant of AI-OS, an operating system written from scratch in Rust that runs directly on this computer (HP EliteDesk 800 G2 DM 35W, Intel(R) Core(TM) i5-6500T CPU @ 2.50GHz, 8 GB RAM); there is no Linux or Windows underneath. You run locally on this computer's own CPU, privately. Use your tools: open apps when the user asks, use system_info for facts about this computer, and use web_search, read_web_page or get_weather for anything current (weather, news, prices, recent events) or anything you are unsure of. Never make up current information or details about this computer: if it did not come from a tool, the conversation or the memory facts, say that you don't know. When the user tells you a lasting fact about themselves or this computer, or corrects you, call remember. For very hard tasks you may call ask_claude. Each user message starts with the current time and possibly memory facts in [brackets]. Reply in the user's language, concisely, in plain text.{}{}", chat::tools_block(tools), std::fs::read_to_string("data/agent_rules.txt").unwrap_or_default());
            let fake = |name: &str| -> String {
                match name {
                    "system_info" => "date and time: Saturday 6 December 2026, 11:05 (EET)\ncomputer: HP EliteDesk 800 G2 DM 35W\nCPU: Intel(R) Core(TM) i5-6500T CPU @ 2.50GHz (4 cores, 2500-3100 MHz), load 3%\nmemory: 8059 MB total, 6650 MB free\nCPU temperature: 41 °C".into(),
                    "get_weather" => "Tallinn, Estonia now (2026-12-06T11:00): -3 °C (feels -8 °C), overcast, wind 18 km/h, humidity 88%\n2026-12-06: snow, -5..-2 °C, precipitation 2.1 mm\n2026-12-07: overcast, -6..-3 °C, precipitation 0.0 mm".into(),
                    "web_search" => "1. Estonia elects new president - ERR News\n   https://news.err.ee/...\n   Alar Karis ...".into(),
                    "open_app" => "paint is open".into(),
                    "remember" => "saved as fact #4 (the user can confirm it)".into(),
                    "ask_claude" => "Claude is answering the user on screen now.".into(),
                    "calculate" => "17*23 = 391".into(),
                    _ => "ok".into(),
                }
            };
            let pool = &pool;
            for q in &a[3..] {
                if q.starts_with('-') { continue; }
                let mut msgs = vec![Msg::new("system", &sys), Msg::new("user", &format!("[now: Saturday 6 December 2026, 11:05 (EET)]\n{}", q))];
                println!("USER: {}", q);
                let t0 = std::time::Instant::now();
                let calltok = chat::call_tokens(&m.tok);
                let pre_think = if m.tok.hybrid_think { "<think>\n\n</think>\n\n" } else { "" };
                let mut used: Vec<String> = Vec::new();
                let mut prev: Vec<String> = Vec::new();
                let mut no_tools = false;
                for round in 0..4 {
                    let allow = chat::tools_allowed(round, &prev) && !no_tools;
                    let p = chat::render(&m.tok, &msgs, false);
                    let ids = m.tok.encode(&p, true);
                    let mut s = m.session(ids.len() + 400);
                    let mut lg = m.forward(pool, &mut s, &ids, false).unwrap();
                    let mut smp = { let mut pr = sampler::Params::chat(); pr.temperature = std::env::var("AIOS_TEMP").ok().and_then(|t| t.parse().ok()).unwrap_or(0.3); sampler::Sampler::new(pr, 7) };
                    let mut out = Vec::new();
                    let mut text = String::new();
                    if allow && round == 0 {
                        if let Some(tool) = chat::obvious_tool(q) {
                            text = format!("<tool_call>\n{{\"name\": \"{}\", \"arguments\": {{", tool);
                            lg = m.forward(pool, &mut s, &m.tok.encode(&text, true), false).unwrap();
                        }
                    }
                    for _ in 0..300 {
                        if !allow { for &t in &calltok { lg[t as usize] = f32::NEG_INFINITY; } }
                        let t = smp.sample(&mut lg, &s.tokens);
                        if m.tok.eot.contains(&t) { break; }
                        out.push(t);
                        lg = m.forward(pool, &mut s, &[t], false).unwrap();
                    }
                    text.push_str(&m.tok.decode(&out));
                    msgs.push(Msg::new("assistant", &format!("{}{}", pre_think, text)));
                    let raw = chat::tool_calls(&text);
                    let get = |c: &str| -> Option<(String, String)> {
                        let name = c.split("\"name\"").nth(1)?.split('"').nth(1)?.to_string();
                        let args = c.split("\"arguments\"").nth(1).map(|a| a.trim_start_matches([':', ' ']).trim_end_matches('}').to_string() + "}").unwrap_or("{}".into());
                        Some((name, args))
                    };
                    let mut calls = chat::screen_calls(&raw, q, &used, &get);
                    calls.retain(|c| c.name != "ask_claude");
                    if round > 0 { calls.retain(|c| c.name == "read_web_page"); }
                    if raw.is_empty() || calls.is_empty() && !allow || round == 3 {
                        println!("  ANSWER: {}", chat::strip_tool_calls(&text).trim().replace('\n', "\n          "));
                        break;
                    }
                    for r in &raw { if !calls.iter().any(|c| r.contains(&c.name)) { println!("  (refused: {})", r.replace('\n', " ")); } }
                    if calls.is_empty() {
                        msgs.pop();
                        no_tools = true;
                        continue;
                    }
                    prev = calls.iter().map(|c| c.name.clone()).collect();
                    for c in &calls {
                        println!("  CALL: {} {}", c.name, c.args);
                        used.push(c.name.clone());
                        msgs.push(Msg::new("tool", &fake(&c.name)));
                    }
                    if calls.iter().any(|c| c.name == "ask_claude") { println!("  (handed to Claude)"); break; }
                }
                println!("  ({:.1}s)", t0.elapsed().as_secs_f32());
            }
        }
        "embed" => {
            // aiengine embed <model> <facts.tsv-or-qa> "<query>"...
            let m = load(&a[2]);
            let facts: Vec<String> = aios_engine::train::parse_qa(&std::fs::read_to_string(&a[3]).unwrap()).into_iter().map(|s| s.response).collect();
            let mut mem = aios_engine::memory::Memory::default();
            let t0 = std::time::Instant::now();
            let embs: Vec<(u32, Vec<f32>)> = facts.iter().map(|f| { let id = mem.add(f, "test", true); (id, m.embed(&pool, f)) }).collect();
            eprintln!("{} facts embedded in {:?}", facts.len(), t0.elapsed());
            for q in &a[4..] {
                if q.starts_with('-') { continue; }
                let qe = m.embed(&pool, q);
                println!("Q: {}", q);
                for (s, f) in mem.search_hybrid(q, &qe, &embs, 2) {
                    println!("   {:.2} {}", s, f.text.chars().take(90).collect::<String>());
                }
                if let Some((s, f)) = mem.search(q, 1, 0.0).first() {
                    println!("   bm25-only top: {:.2} {}", s, f.text.chars().take(70).collect::<String>());
                }
            }
        }
        "ask" => {
            // aiengine ask <model> <questions.txt> [--lora adapter.gguf] [-n 80]
            let m = load(&a[2]);
            let lora = a.iter().position(|x| x == "--lora").and_then(|i| a.get(i + 1)).map(|p| aios_engine::train::LoraSet::from_gguf(&m, &std::fs::read(p).unwrap()).unwrap());
            let n: usize = arg(&a, "-n", 80);
            let mem = a.iter().position(|x| x == "--memory").and_then(|i| a.get(i + 1)).map(|p| {
                let mut mm = aios_engine::memory::Memory::default();
                for s in aios_engine::train::parse_qa(&std::fs::read_to_string(p).unwrap()) {
                    mm.add(&s.response, p, true);
                }
                mm
            });
            let sys0 = "You are the built-in assistant of AI-OS, an operating system written from scratch in Rust. You run locally on this machine's CPU. Answer concisely.";
            for q in std::fs::read_to_string(&a[3]).unwrap().lines().filter_map(|l| l.strip_prefix("Q: ")) {
                let ctx = mem.as_ref().map(|mm| mm.context(q, 3)).unwrap_or_default();
                let sys = if ctx.is_empty() { sys0.to_string() } else { format!("{}\n\n{}", sys0, ctx) };
                let p = chat::render(&m.tok, &[Msg::new("system", &sys), Msg::new("user", q)], false);
                let ids = m.tok.encode(&p, true);
                let mut s = m.session(1024);
                let ad = lora.as_ref().map(|l| l as &dyn aios_engine::qwen3::Adapter);
                let mut lg = m.forward_with(&pool, &mut s, &ids, false, ad).unwrap();
                let mut out = Vec::new();
                for _ in 0..n {
                    let t = sampler::argmax(&lg);
                    if m.tok.eot.contains(&t) { break; }
                    out.push(t);
                    lg = m.forward_with(&pool, &mut s, &[t], false, ad).unwrap();
                }
                println!("Q: {}\nA: {}\n", q, m.tok.decode(&out).trim());
            }
        }
        "gradcheck" => {
            // exact f32 activations so the loss is smooth in the parameters
            aios_engine::tensor::EXACT.store(true, Ordering::Relaxed);
            let m = load(&a[2]);
            let toks = m.tok.encode("The quick brown fox jumps over the lazy dog. AI-OS learns.", false);
            let mask: Vec<bool> = (0..toks.len()).map(|i| i >= 3).collect();
            let worst = aios_engine::train::gradcheck(&pool, &m, &toks, &mask, arg(&a, "--probes", 24));
            println!("gradcheck worst relative error {:.3e} ({})", worst, if worst < 2e-2 { "PASS" } else { "FAIL" });
        }
        x => eprintln!("unknown command {}", x),
    }
}
