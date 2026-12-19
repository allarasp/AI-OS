//! Engine self-tests on a tiny synthetic model (no downloads needed).
use aios_engine::pool::Serial;
use aios_engine::qwen3::Model;
use aios_engine::synth::{byte_vocab, random_qwen3, Shape};

fn tiny(layers: usize, dim: usize) -> Model {
    let shape = Shape { layers, dim, heads: 4, kv_heads: 2, head_dim: dim / 4, ff: dim * 3, ctx: 4096 };
    Model::load(random_qwen3(&byte_vocab(), &shape, "test", 5)).unwrap()
}

/// Tests that switch tensor::EXACT on must not overlap.
static EXACT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn close(a: &[f32], b: &[f32], tol: f32) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol * (1.0 + y.abs()))
}

#[test]
fn batched_prompt_equals_incremental() {
    let _g = EXACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let m = tiny(2, 64);
    // longer than one 64-token batch
    let toks: Vec<u32> = (0..150u32).map(|i| (i * 37 + 11) % 256).collect();
    let mut s1 = m.session(256);
    let batched = m.forward(&Serial, &mut s1, &toks, false).unwrap();
    assert_eq!(batched.len(), m.cfg.vocab, "only the last token's logits");
    let mut s2 = m.session(256);
    let mut last = Vec::new();
    for t in &toks {
        last = m.forward(&Serial, &mut s2, &[*t], false).unwrap();
    }
    assert!(close(&batched, &last, 2e-3), "batched and incremental logits differ");
    // all-logits mode returns one row per token
    let mut s3 = m.session(256);
    let all = m.forward(&Serial, &mut s3, &toks, true).unwrap();
    assert_eq!(all.len(), toks.len() * m.cfg.vocab);
    assert!(close(&all[(toks.len() - 1) * m.cfg.vocab..], &batched, 1e-5));
}

#[test]
fn lora_gradients_match_finite_differences() {
    let _g = EXACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    aios_engine::tensor::EXACT.store(true, std::sync::atomic::Ordering::Relaxed);
    let m = tiny(2, 64);
    let toks: Vec<u32> = m.tok.encode("the quick brown fox jumps over the lazy dog", false);
    let mask: Vec<bool> = (0..toks.len()).map(|i| i >= 3).collect();
    let worst = aios_engine::train::gradcheck(&Serial, &m, &toks, &mask, 12);
    aios_engine::tensor::EXACT.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(worst < 2e-2, "worst relative error {}", worst);
}

#[test]
fn tokenizer_roundtrip_and_specials() {
    let m = tiny(1, 32);
    let text = "Tere! <|im_start|>user\nüks kaks 3.14 🤖";
    let ids = m.tok.encode(text, true);
    assert!(ids.contains(&m.tok.token_id("<|im_start|>").unwrap()));
    assert_eq!(m.tok.decode(&ids), text);
}

#[test]
fn gguf_writer_roundtrip_and_adapter() {
    let m = tiny(2, 32);
    let set = aios_engine::train::LoraSet::new(&m, aios_engine::train::LoraCfg::default(), 1);
    let bytes = set.to_gguf("qwen3", "t");
    let back = aios_engine::train::LoraSet::from_gguf(&m, &bytes).unwrap();
    assert_eq!(back.params(), set.params());
    assert_eq!(back.layers[1][3].as_ref().unwrap().a, set.layers[1][3].as_ref().unwrap().a);
}

#[test]
fn memory_retrieval() {
    let mut mem = aios_engine::memory::Memory::default();
    mem.add("The AI-OS remote development service listens on TCP port 7700.", "t", true);
    mem.add("AI-OS keeps its language models in the /aios/models folder.", "t", true);
    mem.add("The capital of Estonia is Tallinn.", "t", true);
    let hits = mem.search("which port does the dev service use", 1, 0.5);
    assert!(hits[0].1.text.contains("7700"));
    let hits = mem.search("where are models stored", 1, 0.5);
    assert!(hits[0].1.text.contains("/aios/models"));
    let back = aios_engine::memory::Memory::load(&mem.save());
    assert_eq!(back.facts.len(), 3);
}

#[test]
fn kquant_dots_match_dequant() {
    use aios_engine::f16::f32_to_f16;
    use aios_engine::kernels::{dequant_row, dot_f32, quantize_q8};
    use aios_engine::gguf::GType;
    let mut seed = 12345u64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let cols = 1024;
    let x: Vec<f32> = (0..cols).map(|_| (rnd() % 2000) as f32 / 1000.0 - 1.0).collect();
    let mut xq = vec![0i8; cols];
    let mut xd = vec![0f32; cols / 32];
    quantize_q8(&x, &mut xq, &mut xd);
    let xs: Vec<f32> = xq.chunks(32).zip(&xd).map(|(b, d)| d * b.iter().map(|&v| v as i32).sum::<i32>() as f32).collect();
    // dequantized activations: what the int path effectively multiplies
    let xa: Vec<f32> = xq.iter().enumerate().map(|(i, &q)| q as f32 * xd[i / 32]).collect();
    for (ty, bb) in [(GType::Q4K, 144usize), (GType::Q6K, 210)] {
        let mut w: Vec<u8> = (0..cols / 256 * bb).map(|_| rnd() as u8).collect();
        for b in 0..cols / 256 {
            let blk = &mut w[b * bb..(b + 1) * bb];
            let d = f32_to_f16(0.01 + (rnd() % 100) as f32 / 5000.0).to_le_bytes();
            if ty == GType::Q4K {
                blk[0..2].copy_from_slice(&d);
                blk[2..4].copy_from_slice(&f32_to_f16(0.003).to_le_bytes());
            } else {
                blk[208..210].copy_from_slice(&d);
            }
        }
        let mut wf = vec![0f32; cols];
        dequant_row(ty, &w, &mut wf);
        let want = dot_f32(&wf, &xa);
        let (s, v) = if ty == GType::Q4K {
            (aios_engine::kquant::dot_q4k_scalar(&w, &xq, &xd, &xs), aios_engine::kquant::dot_q4k(&w, &xq, &xd, &xs))
        } else {
            (aios_engine::kquant::dot_q6k_scalar(&w, &xq, &xd), aios_engine::kquant::dot_q6k(&w, &xq, &xd))
        };
        let tol = 1e-3 * want.abs().max(1.0);
        assert!((s - want).abs() < tol, "{:?} scalar {} vs {}", ty.name(), s, want);
        assert!((v - want).abs() < tol, "{:?} simd {} vs {}", ty.name(), v, want);
    }
}

#[test]
fn tool_call_parsing() {
    use aios_engine::chat::{strip_tool_calls, tool_calls};
    let a = "Sure.\n<tool_call>\n{\"name\": \"open_app\", \"arguments\": {\"app\": \"paint\"}}\n</tool_call>";
    assert_eq!(tool_calls(a), vec!["{\"name\": \"open_app\", \"arguments\": {\"app\": \"paint\"}}"]);
    assert_eq!(strip_tool_calls(a), "Sure.");
    let b = "<tool>\n{\"name\": \"remember\", \"arguments\": {\"fact\": \"x {y}\"}}\n</tool>";
    assert_eq!(tool_calls(b).len(), 1);
    let c = "ok {\"name\": \"calculate\", \"arguments\": {\"expression\": \"1+1\"}} done";
    assert_eq!(tool_calls(c), vec!["{\"name\": \"calculate\", \"arguments\": {\"expression\": \"1+1\"}}"]);
    assert_eq!(strip_tool_calls(c), "ok  done");
    assert!(tool_calls("no calls {\"a\": 1}").is_empty());
}

#[test]
fn reflexes() {
    use aios_engine::reflex::{reflex, Act};
    let a = |q: &str| reflex(q).map(|r| r.act);
    assert_eq!(a("Open Paint please."), Some(Act::OpenApp("paint")));
    assert_eq!(a("ava märkmed"), Some(Act::OpenApp("notes")));
    assert_eq!(a("open the file you made"), None);
    assert_eq!(a("How much is 5*60*31?"), Some(Act::Calc("5*60*31".into())));
    assert_eq!(a("kui palju on 17 korda 23"), Some(Act::Calc("17*23".into())));
    assert_eq!(a("What is the capital of France?"), None);
    assert_eq!(a("make a note: Poest on vaja kurki."), Some(Act::Note("Poest on vaja kurki.".into())));
    assert_eq!(a("Tee märge: osta piima"), Some(Act::Note("osta piima".into())));
    assert_eq!(a("Mis ilm on täna Tartus?"), Some(Act::Weather { place: "Tartus".into(), tomorrow: false }));
    assert_eq!(a("What's the weather in New York tomorrow?"), Some(Act::Weather { place: "New York".into(), tomorrow: true }));
    assert_eq!(a("what's the weather"), Some(Act::Weather { place: "".into(), tomorrow: false }));
    assert_eq!(a("what is the weather going to do to my plants"), None);
    assert_eq!(a("What CPU does this machine have?"), Some(Act::Cpu));
    assert_eq!(a("how much RAM do I need for a 4B model"), None);
    assert_eq!(a("mis kell on"), Some(Act::Time));
    assert_eq!(a("How to make pancakes?"), None);
    assert!(reflex("Mis ilm on täna Tartus?").unwrap().estonian);
    assert!(!reflex("Open Paint please.").unwrap().estonian);
    // seen on the machine: the model answered these with the text "llm good"
    // and "Ava err.ee" with a question instead of the page
    assert_eq!(a("Ava err.ee"), Some(Act::OpenUrl("https://err.ee".into())));
    assert_eq!(a("open https://example.com/a?b=1"), Some(Act::OpenUrl("https://example.com/a?b=1".into())));
    assert_eq!(a("open test1.txt"), None);
    assert_eq!(a("Good job. You are so much smarter now!"), Some(Act::Rate(true)));
    assert_eq!(a("very good! this is correct!"), Some(Act::Rate(true)));
    assert_eq!(a("Tubli, õige vastus!"), Some(Act::Rate(true)));
    assert_eq!(a("That's wrong."), Some(Act::Rate(false)));
    assert_eq!(a("See on vale."), Some(Act::Rate(false)));
    assert_eq!(a("Is this correct?"), None);
    assert_eq!(a("Correct the spelling in my note"), None);
    assert_eq!(a("Good morning"), None);
    assert_eq!(a("What is the correct way to declare a constant in Rust and why does it matter so much"), None);
}

#[test]
fn estonian_detection() {
    use aios_engine::reflex::is_estonian;
    assert!(!is_estonian("Is it going to rain in Pärnu today?"));
    assert!(!is_estonian("I see, thanks."));
    assert!(is_estonian("Kas Pärnus sajab täna vihma?"));
    assert!(is_estonian("Muide, mu koera nimi on Muki."));
    assert!(is_estonian("Selgita lühidalt, mis on protsessor."));
    assert!(!is_estonian("What is the capital of Japan?"));
    // seen on the machine: Estonian without õ/ä/ö/ü was taken for English
    assert!(is_estonian("Lisa sinna test1.txt faili pannkoogi retsept."));
    assert!(is_estonian("Lisa sinna pannkoogi valmistamise retsept (otsi retsept internetist)."));
    assert!(!is_estonian("Do you need to see the recipe?"));
    assert!(!is_estonian("Can you make me arduino uno Blink test code?"));
}

#[test]
fn prefix_training_matches_full_sequence() {
    use aios_engine::train::{step, step_with, LoraCfg, LoraSet, Prefix};
    let _g = EXACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    aios_engine::tensor::EXACT.store(true, std::sync::atomic::Ordering::Relaxed);
    let m = tiny(2, 64);
    let pre: Vec<u32> = m.tok.encode("a fixed system prompt that never changes", false);
    let sample: Vec<u32> = m.tok.encode(" and the conversation after it", false);
    let mut s = m.session(256);
    m.forward(&Serial, &mut s, &pre, false).unwrap();
    let px = Prefix::from_session(&s);
    // with B = 0 the adapter changes nothing: the loss over the sample must
    // be the same as training the whole sequence (prefix K/V are f16)
    let mut set = LoraSet::new(&m, LoraCfg { rank: 4, alpha: 8.0, targets: [true; 7] }, 3);
    let mask_s: Vec<bool> = (0..sample.len()).map(|i| i >= 1).collect();
    let a = step_with(&Serial, &m, &mut set, Some(&px), &sample, &mask_s, false).loss;
    let all: Vec<u32> = pre.iter().chain(sample.iter()).copied().collect();
    let mask_all: Vec<bool> = (0..all.len()).map(|i| i >= pre.len() + 1).collect();
    let b = step(&Serial, &m, &mut set, &all, &mask_all, false).loss;
    assert!((a - b).abs() < 2e-3 * (1.0 + b.abs()), "prefix loss {} vs full {}", a, b);
    // and its gradients are right
    let worst = aios_engine::train::gradcheck_with(&Serial, &m, Some(&px), &sample, &mask_s, 12);
    aios_engine::tensor::EXACT.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(worst < 2e-2, "worst relative error {}", worst);
}

#[test]
fn chat_encoding_targets_only_assistant_turns() {
    let m = tiny(1, 32);
    let s = |r: &str, c: &str| (r.to_string(), c.to_string());
    let msgs = vec![s("user", "hi"), s("assistant", "<tool_call>\n{}\n</tool_call>"), s("tool", "ok"), s("assistant", "done"), s("user", "more?"), s("assistant", "yes")];
    let (toks, mask) = aios_engine::train::encode_chat(&m, &msgs);
    assert_eq!(toks.len(), mask.len());
    // the targets, decoded, are exactly the assistant turns with end markers
    let tgt: Vec<u32> = toks.iter().zip(&mask).filter(|x| *x.1).map(|x| *x.0).collect();
    assert_eq!(m.tok.decode(&tgt), "<tool_call>\n{}\n</tool_call><|im_end|>done<|im_end|>yes<|im_end|>");
    // the whole sequence is what the chat template renders (tool results in
    // a user turn), and it ends with the last target
    let text = m.tok.decode(&toks);
    assert!(text.starts_with("<|im_start|>user\nhi<|im_end|>\n<|im_start|>assistant\n"));
    assert!(text.contains("<|im_start|>user\n<tool_response>\nok\n</tool_response><|im_end|>"));
    assert!(*mask.last().unwrap());
}

#[test]
fn training_state_roundtrip_continues_identically() {
    use aios_engine::train::{step, LoraCfg, LoraSet};
    let _g = EXACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let m = tiny(2, 64);
    let toks: Vec<u32> = m.tok.encode("resume me exactly where I stopped", false);
    let mask: Vec<bool> = (0..toks.len()).map(|i| i >= 2).collect();
    let mut a = LoraSet::new(&m, LoraCfg { rank: 4, alpha: 8.0, targets: [true; 7] }, 3);
    for _ in 0..3 {
        a.zero_grad();
        step(&Serial, &m, &mut a, &toks, &mask, true);
        a.adam(1e-3, 0.0, 1.0);
    }
    let saved = a.save_state();
    let mut b = LoraSet::new(&m, LoraCfg { rank: 4, alpha: 8.0, targets: [true; 7] }, 99);
    b.load_state(&saved).unwrap();
    assert_eq!(b.step, a.step);
    // a damaged state is refused
    let mut bad = saved.clone();
    bad[100] ^= 1;
    assert!(LoraSet::new(&m, LoraCfg { rank: 4, alpha: 8.0, targets: [true; 7] }, 1).load_state(&bad).is_err());
    // one more step from both: the same loss and (up to bf16 moments) weights
    a.zero_grad();
    b.zero_grad();
    let ra = step(&Serial, &m, &mut a, &toks, &mask, true);
    let rb = step(&Serial, &m, &mut b, &toks, &mask, true);
    assert!((ra.loss - rb.loss).abs() < 1e-6, "loss {} vs {}", ra.loss, rb.loss);
    a.adam(1e-3, 0.0, 1.0);
    b.adam(1e-3, 0.0, 1.0);
    let wa = &a.layers[0][0].as_ref().unwrap().b;
    let wb = &b.layers[0][0].as_ref().unwrap().b;
    let diff = wa.iter().zip(wb).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
    assert!(diff < 1e-4, "weights differ by {}", diff);
}

#[test]
fn abortable_pool_stops_work() {
    use aios_engine::pool::{par_for, Abortable, Pool};
    use std::sync::atomic::{AtomicUsize, Ordering};
    // two workers, run one after the other
    struct Two;
    impl Pool for Two {
        fn threads(&self) -> usize {
            2
        }
        fn run(&self, f: &(dyn Fn(usize) + Sync)) {
            f(0);
            f(1);
        }
    }
    let n = AtomicUsize::new(0);
    let stop = || true;
    par_for(&Abortable { inner: &Two, stop: &stop }, 10, 1, &|r| {
        n.fetch_add(r.len(), Ordering::Relaxed);
    });
    let go = || false;
    par_for(&Abortable { inner: &Two, stop: &go }, 10, 1, &|r| {
        n.fetch_add(r.len() * 100, Ordering::Relaxed);
    });
    assert_eq!(n.load(Ordering::Relaxed), 1000);
}

#[test]
fn encyclopedia_lookup_topics() {
    use aios_engine::reflex::lookup_topic;
    assert_eq!(lookup_topic("Mis sa oskad Paide kohta öelda?").as_deref(), Some("Paide"));
    assert_eq!(lookup_topic("who was Lydia Koidula?").as_deref(), Some("Lydia Koidula"));
    assert_eq!(lookup_topic("mis on fotosüntees").as_deref(), Some("fotosüntees"));
    assert_eq!(lookup_topic("Räägi mulle Tartu ülikoolist").as_deref(), Some("Tartu ülikoolist"));
    assert_eq!(lookup_topic("Kus asub Saaremaa?").as_deref(), Some("Saaremaa"));
    for q in ["mis kell on?", "kui palju mälu on?", "ava notes", "kirjuta luuletus", "what is 17*23", "mis ilm Tallinnas on?", "mis on sinu nimi?", "tere", "what is in my documents folder?", "kas sa mäletad mida ma eile küsisin?", "mis on AI-OS?", "Kes sind tegi? Kas sa oled Claude?", "Internet ei tööta. Mida ma peaksin kontrollima?", "What is the Learning Center?", "Are you ChatGPT?", "How do I connect to Wi-Fi?"] {
        assert_eq!(lookup_topic(q), None, "{}", q);
    }
}

#[test]
fn facts_from_a_reference_text() {
    use aios_engine::memory::source_facts;
    let t = "Paide on linn Kesk-Eestis, Järva maakonna ja Paide linna nimelise omavalitsusüksuse keskus.\n2019. aasta alguse seisuga elas linnas 7905 inimest. 2000. aasta rahvaloenduse andmetel oli Paide elanikest eestlasi 90,1%, venelasi 5,3%.\nAsulakohta on kirjalikes allikates esmamainitud 1265. aastal. Paide sai linnaõigused 1291. aastal.";
    let f = source_facts("Paide", t, 3);
    assert_eq!(f.len(), 3, "{:?}", f);
    assert_eq!(f[0], "Paide on linn Kesk-Eestis, Järva maakonna ja Paide linna nimelise omavalitsusüksuse keskus.");
    assert_eq!(f[1], "Paide: 2019. aasta alguse seisuga elas linnas 7905 inimest.");
    assert!(f[2].starts_with("2000. aasta rahvaloenduse") || f[2].starts_with("Paide: 2000."), "{}", f[2]);
    let k = source_facts("Lydia Koidula", "Lydia Emilie Florentine Jannsen (24 December [O.S. 12 December] 1843 – 11 August [O.S. 30 July] 1886), known by her pen name Lydia Koidula, was an Estonian poet. Her father was J. V. Jannsen, a journalist.", 3);
    assert_eq!(k.len(), 2, "{:?}", k);
    assert!(k[0].ends_with("was an Estonian poet."), "{}", k[0]);
    assert!(k[1].ends_with("J. V. Jannsen, a journalist."), "{}", k[1]);
    let e = source_facts("Lydia Koidula", "Lydia Koidula (24 December 1843 – 11 August 1886) was an Estonian poet. Her sobriquet means Lydia of the Dawn.", 3);
    assert_eq!(e, vec!["Lydia Koidula (24 December 1843 – 11 August 1886) was an Estonian poet.".to_string(), "Lydia Koidula: Her sobriquet means Lydia of the Dawn.".to_string()]);
}

#[test]
fn gemm_matches_naive() {
    use aios_engine::kernels::gemm_nn;
    let mut seed = 1u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
    };
    for &(m, n, k) in &[(1, 1, 1), (7, 23, 5), (13, 64, 33), (6, 16, 64), (20, 9, 3), (121, 256, 64)] {
        let (lda, ldb, ldc) = (k + 3, n + 5, n + 2);
        let a: Vec<f32> = (0..m * lda).map(|_| rnd()).collect();
        let b: Vec<f32> = (0..k * ldb).map(|_| rnd()).collect();
        let c0: Vec<f32> = (0..m * ldc).map(|_| rnd()).collect();
        let mut c = c0.clone();
        unsafe { gemm_nn(m, n, k, a.as_ptr(), lda, b.as_ptr(), ldb, c.as_mut_ptr(), ldc) };
        for i in 0..m {
            for j in 0..ldc {
                let want = if j < n { c0[i * ldc + j] + (0..k).map(|p| a[i * lda + p] * b[p * ldb + j]).sum::<f32>() } else { c0[i * ldc + j] };
                assert!((c[i * ldc + j] - want).abs() < 1e-4, "{}x{}x{} at {},{}: {} vs {}", m, n, k, i, j, c[i * ldc + j], want);
            }
        }
    }
}

#[test]
fn vector_exp_and_silu_are_accurate() {
    let xs: Vec<f32> = (0..20001).map(|i| -80.0 + i as f32 * 0.008).collect();
    let mut e = xs.clone();
    aios_engine::kernels::exp_shift_sum(&mut e, 0.0);
    let mut worst = 0f32;
    for (i, &x) in xs.iter().enumerate() {
        let r = libm::expf(x);
        worst = worst.max(((e[i] - r) / r).abs());
    }
    assert!(worst < 1e-6, "exp8 worst relative error {}", worst);
    let g: Vec<f32> = (0..4001).map(|i| -20.0 + i as f32 * 0.01).collect();
    let u = vec![1.0f32; g.len()];
    let mut a = g.clone();
    aios_engine::kernels::silu_mul(&mut a, &u);
    let mut ws = 0f32;
    for (i, &x) in g.iter().enumerate() {
        let r = x / (1.0 + libm::expf(-x));
        ws = ws.max((a[i] - r).abs() / r.abs().max(1e-3));
    }
    assert!(ws < 1e-5, "silu worst error {}", ws);
}

#[test]
fn par_for_covers_everything_when_a_helper_leaves() {
    use aios_engine::pool::{par_for, Pool};
    use std::sync::atomic::{AtomicUsize, Ordering};
    // worker 1 runs first and leaves after a few chunks; worker 0 finishes
    struct Leaver(AtomicUsize);
    impl Pool for Leaver {
        fn threads(&self) -> usize {
            2
        }
        fn run(&self, f: &(dyn Fn(usize) + Sync)) {
            f(1);
            f(0);
        }
        fn leave(&self, w: usize) -> bool {
            w == 1 && self.0.fetch_add(1, Ordering::Relaxed) >= 3
        }
    }
    let p = Leaver(AtomicUsize::new(0));
    let hits: Vec<AtomicUsize> = (0..1000).map(|_| AtomicUsize::new(0)).collect();
    par_for(&p, 1000, 7, &|r| {
        for i in r {
            hits[i].fetch_add(1, Ordering::Relaxed);
        }
    });
    assert!(hits.iter().all(|h| h.load(Ordering::Relaxed) == 1));
}

#[test]
fn answer_cache_rules() {
    use aios_engine::memory::{cacheable, normalize_question, time_dependent};
    assert_eq!(normalize_question("  What is RUST?! "), "what is rust");
    assert_eq!(normalize_question("Mis on Tartu?"), normalize_question("mis on tartu"));
    assert!(cacheable("What is the capital of Estonia?"));
    assert!(cacheable("Mis on fotosüntees?"));
    assert!(!cacheable("hello"));
    assert!(time_dependent("What is the weather in Tartu?"));
    assert!(time_dependent("Mis kell on?"));
    assert!(time_dependent("How hot is my CPU now"));
    assert!(time_dependent("Kes võitis 2026 valimised?"));
    assert!(!time_dependent("How does a transistor work?"));
}

#[test]
fn exam_cases_and_grading() {
    use aios_engine::exam::{self, Score};
    let cs = exam::cases(exam::OS_SKILLS);
    assert_eq!(cs.len(), 48, "the built-in exam has 48 cases");
    let weather = cs.iter().find(|c| c.tool.as_deref() == Some("get_weather") && !c.et).unwrap();
    // right tool and argument, facts from the result, English
    let o = exam::grade(weather, Some(r#"{"name": "get_weather", "arguments": {"place": "Pärnu"}}"#), "Yes, light rain is expected today.");
    assert!(o.tool && o.arg == Some(true) && o.lang && o.fact == Some(true), "{:?}", o);
    // telling the user to use a tool is not using it (the v15 failure)
    let o = exam::grade(weather, None, "Use get_weather to check the forecast.");
    assert!(!o.tool && o.arg == Some(false));
    // wrong language
    let o = exam::grade(weather, Some(r#"{"name": "get_weather", "arguments": {"place": "Pärnu"}}"#), "Jah, täna sajab Pärnus vihma.");
    assert!(!o.lang);
    let mut s = Score::default();
    for c in cs.iter().take(3) {
        s.add(&exam::grade(c, None, "no idea"));
    }
    assert_eq!(Score::from_text(&s.to_text()), Some(s));
    assert!(s.points() < 50.0);
    assert_eq!(exam::call_name(r#"{"name": "open_app", "arguments": {}}"#).as_deref(), Some("open_app"));
}

#[test]
fn exam_practice_is_tool_conversations() {
    let p = aios_engine::exam::practice();
    assert!(p.len() > 120, "most of the 172 training conversations pass the checks ({})", p.len());
    let calls = p.iter().filter(|t| t.iter().any(|(r, c)| r == "assistant" && c.starts_with("<tool_call>"))).count();
    assert!(calls > 100, "{} with a tool call", calls);
    // no exam case is practised in the same context
    let exam: Vec<String> = aios_engine::exam::cases(aios_engine::exam::OS_SKILLS).iter().filter(|c| c.history.is_empty()).map(|c| c.q.clone()).collect();
    assert!(p.iter().all(|t| t.len() > 2 || !exam.iter().any(|q| t[0].1.ends_with(q.as_str()))));
}

#[test]
fn memory_kinds_and_manual() {
    use aios_engine::memory::{manual, Memory, MANUAL_ID};
    let man = manual();
    assert!(man.len() >= 25 && man[0].id == MANUAL_ID && man.iter().all(|f| f.kind() == "manual" && !f.trainable()));
    let mut m = Memory::load("1\t1\tuser\tThe dev port is 7700.\n2\t1\tWikipedia: Paide\tPaide is a town.\n3\t0\tconversation\tThe user likes tea.\n");
    let k: Vec<&str> = m.facts.iter().map(|f| f.kind()).collect();
    assert_eq!(k, ["user", "lookup", "proposed"]);
    assert_eq!(m.facts.iter().filter(|f| f.trainable()).count(), 1, "only the user's own fact is trained");
    m.facts.extend(man);
    assert!(!m.save().contains("manual"), "the manual is never saved");
    // the manual answers how-to questions, also in Estonian
    let hit = |q: &str| m.search(q, 1, 0.0).first().map(|h| h.1.text.clone()).unwrap_or_default();
    assert!(hit("How do I change the keyboard layout?").contains("Settings > Keyboard"));
    assert!(hit("Kuidas ma vahetan klaviatuuri paigutust?").contains("Settings > Keyboard"));
    assert!(hit("How do I connect to Wi-Fi?").contains("Settings > Wi-Fi"));
    assert!(hit("Internet ei tööta, mida kontrollida?").contains("'net'"));
}

#[test]
fn juhan_routing() {
    use aios_engine::juhan::{builtin, route, tests};
    let js = builtin();
    assert_eq!(js.len(), 10);
    assert!(js.iter().all(|j| j.id == "general" || (!j.role.is_empty() && !j.keywords.is_empty())));
    let cases = [
        ("How do I change the keyboard layout?", "aios"),
        ("Kuidas ma õpetan Jukule uue fakti?", "aios"),
        ("Where is the Learning Center?", "aios"),
        ("Why does the borrow checker complain about my struct?", "rust"),
        ("How do I add serde to my cargo project?", "rust"),
        ("How do I parse JSON in JavaScript?", "web"),
        ("Kuidas teha CSS-iga keskele joondatud div?", "web"),
        ("Mis on 15% 240-st, arvuta palun", "math"),
        ("What is the probability of two sixes?", "math"),
        ("Solve the equation 3x + 7 = 22", "math"),
        ("Internet ei tööta, ruuter vilgub", "net"),
        ("What is my IP address?", "net"),
        ("Why is my Wi-Fi signal so weak?", "net"),
        ("How hot is the CPU right now?", "hw"),
        ("Millise takisti panen LED-ile?", "hw"),
        ("Paranda mu lause grammatika", "et"),
        ("Translate this into Estonian please", "et"),
        ("Find out the latest news about Tallinn", "research"),
        ("Kes on Eesti president?", "research"),
        ("My test fails in CI but passes locally", "general"),
        ("Tere!", "general"),
        ("Write me a short poem about winter", "general"),
        ("Räägi üks nali", "general"),
    ];
    let mut wrong = Vec::new();
    for (q, want) in cases {
        let got = &js[route(q, &js).0].id;
        if got != want {
            wrong.push(format!("{} -> {} (want {})", q, got, want));
        }
    }
    assert!(wrong.is_empty(), "{:#?}", wrong);
    // each active Juhan's own test questions route to it
    for j in js.iter().filter(|j| j.id != "general") {
        let cases = aios_engine::exam::cases(tests(&j.id));
        assert!(cases.len() >= 5, "{} has a test set", j.id);
        for c in cases.iter().filter(|_| j.status != "archived") {
            assert_eq!(js[route(&c.q, &js).0].id, j.id, "{}", c.q);
        }
    }
}

#[test]
fn prompt_lookup_guesses() {
    use aios_engine::spec::{lookup, verify, Budget};
    // the last 3 tokens [7 8 9] occurred before: guess what followed
    let h = [1, 7, 8, 9, 4, 5, 6, 2, 3, 7, 8, 9];
    assert_eq!(lookup(&h, 3, 4, 2, &[]), vec![4, 5, 6]);
    assert_eq!(lookup(&h, 10, 4, 2, &[6]), vec![4, 5], "stops before an end token");
    // the most recent occurrence wins
    let h = [7, 8, 1, 7, 8, 2, 7, 8];
    assert_eq!(lookup(&h, 1, 4, 2, &[]), vec![2]);
    assert!(lookup(&[1, 2, 3, 4], 4, 4, 2, &[]).is_empty(), "no repeat, no guess");
    // verify keeps guesses while the sampler agrees, returns its first
    // different draw
    let v = 4;
    let mut rows = vec![0f32; 3 * v];
    for (j, best) in [2usize, 1, 3].iter().enumerate() {
        rows[j * v + best] = 5.0;
    }
    let argmax = |r: &mut [f32], _j: usize| r.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0 as u32;
    assert_eq!(verify(&mut rows.clone(), v, &[2, 1], &mut |r, j| argmax(r, j)), (2, None));
    assert_eq!(verify(&mut rows.clone(), v, &[2, 0], &mut |r, j| argmax(r, j)), (1, Some(1)));
    assert_eq!(verify(&mut rows, v, &[3], &mut |r, j| argmax(r, j)), (0, Some(2)));
    let mut b = Budget::new(2, 10);
    b.record(2, 2);
    assert_eq!(b.k, 4, "all kept: guess longer");
    b.record(4, 0);
    assert_eq!(b.k, 2, "none kept: guess shorter");
}

#[test]
fn prompt_lookup_decodes_the_same_text() {
    // greedy decoding with prompt lookup must give exactly the tokens of
    // plain decoding: guesses are checked against the model's own logits,
    // and a token's logits are the same alone and in a batch
    use aios_engine::spec::{decode, LOOKUP, KEPT};
    use std::sync::atomic::Ordering::Relaxed;
    let _g = EXACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let m = tiny(2, 64);
    // a repetitive prompt: the tiny random model tends to repeat it
    let prompt: Vec<u32> = (0..120u32).map(|i| [11, 22, 33, 44, 55, 66][(i % 6) as usize] + (i / 60)).collect();
    let mut runs = Vec::new();
    for on in [false, true] {
        LOOKUP.store(on, Relaxed);
        let kept0 = KEPT.load(Relaxed);
        let mut s = m.session(512);
        let lg = m.forward(&Serial, &mut s, &prompt, false).unwrap();
        let out = decode(&Serial, &m, &mut s, None, lg, 80, &|_| {}, &mut |l, _| aios_engine::sampler::argmax(l), &|| false).unwrap();
        assert_eq!(s.tokens.len(), prompt.len() + out.len(), "the session holds the prompt and every produced token, no rejected guesses");
        runs.push((out, KEPT.load(Relaxed) - kept0));
    }
    LOOKUP.store(true, Relaxed);
    assert_eq!(runs[0].0, runs[1].0);
    assert!(runs[1].1 > 0, "some guesses were kept ({:?})", &runs[1].0[..20]);
}

#[test]
fn skills_parse_route_and_run() {
    use aios_engine::skill::{builtin, match_script, parse, relevant, run_script, test_script};
    let all = builtin();
    assert_eq!(all.len(), aios_engine::skill::BUILTIN.len(), "every built-in skill parses");
    for (q, want) in [
        ("Mis on 15% 240-st?", "percent_of"),
        ("How many km is 5 miles?", "convert_units"),
        ("Mitu päeva on jõuludeni?", "days_until"),
        ("add VAT to 100 euros", "vat"),
        ("What resistor do I need for an LED?", "ohms_law"),
    ] {
        let r = relevant(q, &all, 2);
        assert!(r.iter().any(|s| s.name == want), "{} -> {:?}", q, r.iter().map(|s| &s.name).collect::<Vec<_>>());
    }
    assert!(relevant("Tell me a joke", &all, 3).is_empty());
    // a skill needs a name, a description, run(), tests
    assert!(parse("// name: x\nfunction run(){}").is_err());
    assert!(parse("// name: ok_name\n// description: d\n// test: run({}) === 1\nfunction run(a){return 1}").is_err(), "two tests");
    assert!(parse("// name: Bad-Name\n// description: d\n// test: run({}) === 1\n// test: true\nfunction run(a){return 1}").is_err());
    assert!(parse("// name: two\n// description: d\n// test: run({}) === 1\n// test: 1 + 1 === 2\nfunction run(a){return 1}").is_ok());
    assert_eq!(aios_engine::skill::run_call(r#"run({w: 70, h: f(1)}, "en (x)").includes("28.6")"#).as_deref(), Some(r#"run({w: 70, h: f(1)}, "en (x)")"#));
    assert_eq!(aios_engine::skill::run_call("rerun(1) === 2"), None);
    // the scripts the kernel runs in QuickJS, checked in Node when it is here
    let node = std::process::Command::new("node").arg("--version").output().is_ok();
    if !node {
        eprintln!("node not found: the skill scripts are checked in QEMU only");
        return;
    }
    let eval = |js: &str| -> String {
        let p = std::env::temp_dir().join(format!("aios-skill-{}.js", std::process::id()));
        std::fs::write(&p, format!("const vm = require('vm'); console.log(vm.runInNewContext({}));", serde_like_quote(js))).unwrap();
        let o = std::process::Command::new("node").arg(&p).output().unwrap();
        let _ = std::fs::remove_file(&p);
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    for s in &all {
        let r = eval(&test_script(s));
        assert!(!r.is_empty() && r.trim_matches(['[', ']']).split(',').all(|x| x == "true"), "{}: {}", s.name, r);
    }
    // a failing test says what run() returned
    let wrong = parse("// name: bmi\n// description: d\n// test: run({weight: 70, height: 175}, \"en\").includes(\"28.6\")\n// test: 1 === 1\nfunction run(a){ return (a.weight * 1e4 / (a.height * a.height)).toFixed(1); }").unwrap();
    let r = eval(&test_script(&wrong));
    assert!(r.contains("returned \\\"22.9\\\"") && r.ends_with(",true]"), "{}", r);
    // a skill learned from questions: shape, match() made from it, numbers
    use aios_engine::skill::{last_number, shape, shape_match};
    assert_eq!(shape("What is 2 to the power of 10?"), "what is # to the power of #");
    assert_eq!(shape("Mis on 12,5% 240-st?"), "mis on # % # st");
    assert_eq!(shape("Mis on 12,5 %  240-st?"), "mis on # % # st");
    assert_eq!(last_number("2 to the power of 10 is 1,024.", "en").as_deref(), Some("1024"));
    assert_eq!(last_number("Vastus on 1 024,5.", "et").as_deref(), Some("1024.5"));
    assert_eq!(last_number("It is 12.5 now", "et").as_deref(), Some("12.5"));
    let m = format!("{}\n{}", aios_engine::skill::PRELUDE, shape_match(&shape("Mis on 12,5% 240-st?")));
    assert_eq!(eval(&format!("{}\nJSON.stringify([match('MIS ON 7,5 %  1200-st'), match('mis on 3% 4-st?'), match('mis on 3% 4 st ja veel')])", m)), r#"[{"x1":7.5,"x2":1200},{"x1":3,"x2":4},null]"#);
    let m = format!("{}\n{}", aios_engine::skill::PRELUDE, shape_match("what is # to the power of #"));
    assert_eq!(eval(&format!("{}\nJSON.stringify([match('What is 2 to the power of 10?'), match('what is 2 to the power of')])", m)), r#"[{"x1":2,"x2":10},null]"#);
    let pct = all.iter().find(|s| s.name == "percent_of").unwrap();
    assert_eq!(eval(&match_script(pct, "Mis on 15% 240-st?", "et", "2026-12-06T13:30")), r#"{"args":{"percent":15,"of":240},"answer":"15% arvust 240 on 36."}"#);
    assert_eq!(eval(&match_script(pct, "Tell me a \"joke\"\n", "en", "")), "null");
    assert_eq!(eval(&run_script(pct, r#"{"percent": 50, "of": 3}"#, "en", "")), "50% of 3 is 1.5.");
    assert_eq!(eval(&run_script(pct, r#"{"percent": "12,5", "of": " 80 "}"#, "en", "")), "12.5% of 80 is 10.", "numbers given as strings");
}

/// A JavaScript string literal (for the Node check).
fn serde_like_quote(s: &str) -> String {
    aios_engine::skill::quote(s)
}

/// Phase F: every practice task parses, its reference solution passes all
/// its tests and an empty solution fails them (checked in Node when it is
/// here); code extraction and the verdict.
#[test]
fn practice_tasks_are_sound() {
    use aios_engine::practice::{code_of, script, tasks, verdict};
    let all = tasks();
    assert!(all.len() >= 100, "{} tasks", all.len());
    let held = all.iter().filter(|t| t.held).count();
    assert!(held >= 25 && held < all.len() / 2, "{} held out", held);
    let mut ids: Vec<&str> = all.iter().map(|t| t.id.as_str()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "task ids are unique");
    assert_eq!(code_of("Here:\n```javascript\nfunction f(){}\n```\nDone").as_deref(), Some("function f(){}"));
    assert_eq!(code_of("```\nexport function f(){}\n```").as_deref(), Some("function f(){}"));
    assert_eq!(code_of("const f = x => x;").as_deref(), Some("const f = x => x;"));
    assert_eq!(code_of("I cannot do that."), None);
    let tests = vec!["f(1) === 2".to_string(), "f(2) === 4".to_string()];
    assert!(verdict(Ok("[true,true]"), &tests).ok());
    let v = verdict(Ok("[true,\"f(2) gave 3\"]"), &tests);
    assert_eq!((v.passed, v.ok()), (1, false));
    assert!(v.failure.unwrap().contains("f(2) gave 3"));
    assert!(verdict(Err("SyntaxError: unexpected token"), &tests).failure.unwrap().contains("SyntaxError"));
    if std::process::Command::new("node").arg("--version").output().is_err() {
        eprintln!("node not found: practice tests are checked in QEMU only");
        return;
    }
    let p = std::env::temp_dir().join(format!("aios-practice-{}.js", std::process::id()));
    let mut js = String::from("const vm = require('vm'); const out = [];\n");
    for t in &all {
        js.push_str(&format!("try {{ out.push(vm.runInNewContext({}, {{}}, {{timeout: 3000}})); }} catch (e) {{ out.push(JSON.stringify(['error ' + e])); }}\n", aios_engine::skill::quote(&script(&t.reference, &t.tests))));
        js.push_str(&format!("try {{ out.push(vm.runInNewContext({}, {{}}, {{timeout: 3000}})); }} catch (e) {{ out.push(JSON.stringify(['error ' + e])); }}\n", aios_engine::skill::quote(&script("", &t.tests))));
    }
    js.push_str("console.log(out.join('\\n'));\n");
    std::fs::write(&p, js).unwrap();
    let o = std::process::Command::new("node").arg(&p).output().unwrap();
    let _ = std::fs::remove_file(&p);
    let text = String::from_utf8_lossy(&o.stdout).to_string();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), all.len() * 2, "{}", String::from_utf8_lossy(&o.stderr));
    let mut bad = Vec::new();
    for (i, t) in all.iter().enumerate() {
        let good = verdict(Ok(lines[2 * i]), &t.tests);
        if !good.ok() {
            bad.push(format!("{}: reference fails: {:?}", t.id, good.failure));
        }
        if verdict(Ok(lines[2 * i + 1]), &t.tests).passed > 0 {
            bad.push(format!("{}: an empty solution passes a test", t.id));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Juhan engines: probe requests are validated and bounded; every engine
/// loads with its prelude and passes its own tests (in Node, when it is
/// here: the kernel runs the same scripts in QuickJS).
#[test]
fn juhan_engines() {
    use aios_engine::jengine::{probes, reply, tables_script, test_script, uses_mathjs, Probe, Reply, ENGINES, HELPERS};
    assert_eq!(probes(r#"["net","dns:Example.com","tcp:example.com:443","ping:gw","http:example.com"]"#), vec![Probe::Net, Probe::Dns("example.com".into()), Probe::Tcp("example.com".into(), 443), Probe::Ping("gw".into()), Probe::Http("example.com".into())]);
    assert!(probes(r#"["dns:localhost","dns:a b.com","tcp:x.com:0","tcp:x.com:99999","file:/etc","dns:-x.com","http:gw"]"#).is_empty());
    assert_eq!(probes(r#"["net","net","sys","dns:a.ee","dns:b.ee","dns:c.ee","dns:d.ee","dns:e.ee"]"#).len(), 6);
    assert_eq!(reply(r#""text""#), Reply::Text("text".into()));
    assert_eq!(reply("null"), Reply::None);
    assert_eq!(reply(r#"["a",""]"#), Reply::List(vec!["a".into()]));
    assert_eq!(reply(r#"{"error":"x"}"#), Reply::Error("x".into()));
    if std::process::Command::new("node").arg("--version").output().is_err() {
        eprintln!("node not found: the engines are tested in QEMU only");
        return;
    }
    let mathjs = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../third_party/mathjs/math.js")).unwrap();
    for (id, src) in ENGINES {
        let mut js = String::from("const vm = require('vm'); const c = {}; vm.createContext(c);\n");
        let tables = tables_script(src);
        for part in [aios_engine::skill::PRELUDE, if uses_mathjs(src) { &mathjs } else { "" }, HELPERS, &tables, src] {
            js.push_str(&format!("vm.runInContext({}, c);\n", aios_engine::skill::quote(part)));
        }
        js.push_str(&format!("console.log(vm.runInContext({}, c, {{timeout: 20000}}));\n", aios_engine::skill::quote(&test_script(src))));
        let p = std::env::temp_dir().join(format!("aios-engine-{}-{}.js", id, std::process::id()));
        std::fs::write(&p, js).unwrap();
        let o = std::process::Command::new("node").arg(&p).output().unwrap();
        let _ = std::fs::remove_file(&p);
        let out = String::from_utf8_lossy(&o.stdout).to_string();
        let j = aios_engine::json::parse(out.trim()).unwrap_or_else(|| panic!("{}: {}", id, String::from_utf8_lossy(&o.stderr)));
        let fails: Vec<&str> = j.arr().iter().filter_map(|x| x.s()).collect();
        assert!(fails.is_empty(), "{}: failing tests: {:?}", id, fails);
        assert!(j.arr().len() >= 10, "{}: too few tests", id);
    }
}

/// The engine benchmark's questions: how many are routed to their own
/// Juhan (prints the misses; the floor guards against a routing change for
/// the worse).
#[test]
fn juhan_bench_routing() {
    use aios_engine::juhan::{builtin, route};
    let js = builtin();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/data/juhans/bench");
    let mut total = (0, 0);
    for id in ["math", "net", "hw", "et", "web", "rust", "aios", "research"] {
        let Ok(t) = std::fs::read_to_string(format!("{}/{}.jsonl", dir, id)) else { continue };
        let qs: Vec<String> = t.lines().filter_map(aios_engine::json::parse).filter_map(|j| j.get("q").s().map(String::from)).collect();
        let mut miss = Vec::new();
        let n = qs.iter().filter(|q| { let ok = js[route(q, &js).0].id == id; if !ok { miss.push(format!("{} -> {}", q, js[route(q, &js).0].id)); } ok }).count();
        println!("{:<9} routed here {}/{}", id, n, qs.len());
        for m in miss { println!("    {}", m); }
        total = (total.0 + n, total.1 + qs.len());
    }
    // today's level (2026-12-13: 90/155); capability dispatch keeps the
    // engines independent of it, but it still picks the model's role prompt
    assert!(total.0 >= 88, "routing got worse: {}/{}", total.0, total.1);
}

#[test]
fn kpack_grading() {
    use aios_engine::kpack::{grade, norm, parse_case};
    let c = |s: &str| parse_case(s).unwrap();
    assert_eq!(norm("Price: 1 024,50 € and 9.9."), "price 1024.50 and 9.9");
    assert_eq!(norm("It's 5/8, 2^10, 01:15!"), "it's 5/8 2^10 01:15");
    let bat = c(r##"{"q":"bat","must":[["#5"]],"not":["#10","#0.1"]}"##);
    assert!(grade(&bat, "The ball costs 5 cents."));
    assert!(grade(&bat, "x + (x + 100) = 110, so x = 5.\nAnswer: 5 cents"));
    assert!(!grade(&bat, "The ball costs 10 cents."));
    assert!(!grade(&bat, "It is 0.10 €"));
    assert!(!grade(&bat, "50"));
    let money = c(r##"{"q":"m","must":[["#4.6"]]}"##);
    assert!(grade(&money, "Vastus: 4,60 €"));
    assert!(!grade(&money, "Sain tagasi 5,40 €.\nVastus: 5,40 €"));
    let word = c(r##"{"q":"w","must":[["no","not necessarily"]],"not":["yes"]}"##);
    assert!(grade(&word, "No. Answer: not necessarily"));
    assert!(!grade(&word, "Yes, it follows."));
    assert!(!grade(&word, "Nothing follows from that, nope")); // "no" only as a word
    let order = c(r##"{"q":"o","must":[["yellow red black blue green"]]}"##);
    assert!(grade(&order, "Answer: Yellow, red, black, blue, green."));
    assert!(grade(&order, "yellow → red → black → blue → green"));
    let frac = c(r##"{"q":"f","must":[["3/28","#0.107"]]}"##);
    assert!(grade(&frac, "P = 3/8 · 2/7 = 6/56 = 3/28"));
    assert!(grade(&frac, "about 10.7%, i.e. 0.107"));
    let big = c(r##"{"q":"b","must":[["#604800"]]}"##);
    assert!(grade(&big, "604,800 seconds"));
    assert!(grade(&big, "604 800 sekundit"));
    let time = c(r##"{"q":"t","must":[["1:15","01:15"]]}"##);
    assert!(grade(&time, "It ends at 01:15 the next day."));
    assert!(!grade(&time, "It ends at 11:15."));
}

#[test]
fn kpack_package_checks() {
    use aios_engine::kpack::{parse, best_recipe, recipe_text, Index};
    let f = |p: &str, s: &str| (p.to_string(), s.as_bytes().to_vec());
    let man = r#"{"format":"aios-knowledge/1","id":"t","title":"T","version":"1","description":"d","license":"CC0","sources":["x"]}"#;
    let rec = r#"{"id":"ratio","title":"Ratios and proportions","when":["How much flour for 10 people if 4 need 300 g?","If 3 pens cost 2 euros, what do 27 cost?"],"keywords":["ratio","proportion","per"],"method":"program","steps":["find the rate per unit","multiply"],"examples":[{"q":"5 apples cost 2 euros; 20 apples?","work":"console.log(20 * 2 / 5)","answer":"8 euros"}]}"#;
    let p = parse(&[f("manifest.json", man), f("recipes/r.jsonl", rec), f("library/how.md", "# Ratios\n\nA ratio compares.\n\n## Unit rate\n\nDivide first.")]).unwrap();
    assert_eq!(p.passages.len(), 2);
    assert_eq!(p.passages[1].title, "Ratios > Unit rate");
    let ix = Index::build(&p.recipes.iter().map(recipe_text).collect::<Vec<_>>());
    assert!(best_recipe(&p.recipes, &ix, "A cake for 6 people needs 450 g flour; how much for 10 people?", "en").is_some());
    assert!(best_recipe(&p.recipes, &ix, "Who wrote Kalevipoeg?", "en").is_none());
    // a program example without console.log, and an exam question copied from an example
    let bad = rec.replace("console.log(20 * 2 / 5)", "20*2/5");
    assert!(parse(&[f("manifest.json", man), f("recipes/r.jsonl", &bad)]).is_err());
    let exam = r##"{"q":"5 apples cost 2 euros; 20 apples?","must":[["#8"]]}"##;
    assert!(parse(&[f("manifest.json", man), f("recipes/r.jsonl", rec), f("exam.jsonl", exam)]).is_err());
    // patterns pick a recipe by its structure words (whole words, the longest wins)
    let syl = r#"{"id":"syl","title":"Syllogisms","when":["All A are B. Some B are C. Are some A C?","No A are B; all C are A."],"patterns":["does it follow"],"steps":["draw circles"],"examples":[{"q":"All x are y. Is z?","answer":"no"}]}"#;
    let p = parse(&[f("manifest.json", man), f("recipes/r.jsonl", &format!("{}\n{}", rec, syl))]).unwrap();
    let ix = Index::build(&p.recipes.iter().map(recipe_text).collect::<Vec<_>>());
    assert_eq!(best_recipe(&p.recipes, &ix, "Some cats are black. All black things absorb heat. Does it follow, that some cats absorb heat?", "en").map(|r| r.0.id.as_str()), Some("syl"));
    assert!(best_recipe(&p.recipes, &ix, "Does it followers count?", "en").map(|r| r.0.id != "syl").unwrap_or(true));
}
