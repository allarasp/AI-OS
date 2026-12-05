//! Engine self-tests on a tiny synthetic model (no downloads needed).
use aios_engine::pool::Serial;
use aios_engine::qwen3::Model;
use aios_engine::synth::{byte_vocab, random_qwen3, Shape};

fn tiny(layers: usize, dim: usize) -> Model {
    let shape = Shape { layers, dim, heads: 4, kv_heads: 2, head_dim: dim / 4, ff: dim * 3, ctx: 4096 };
    Model::load(random_qwen3(&byte_vocab(), &shape, "test", 5)).unwrap()
}

fn close(a: &[f32], b: &[f32], tol: f32) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol * (1.0 + y.abs()))
}

#[test]
fn batched_prompt_equals_incremental() {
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
