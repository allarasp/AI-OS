# The native AI engine and the learning loop

AI-OS runs open-weight language models itself: no Linux, Python, PyTorch or
Ollama underneath. `engine/` is a `no_std` Rust crate that the kernel links
in. The same code also builds as a host tool, so every claim below can be
checked against llama.cpp on the same machine and the same file.

## Layers

| Layer | Where | What it does |
|---|---|---|
| Format | `engine/src/gguf.rs` | GGUF v2/v3 reader and writer (llama.cpp reads our files) |
| Kernels | `engine/src/kernels.rs`, `tensor.rs` | Q8_0 int8 dot products (AVX2 `maddubs`), 2x4 GEMM tile, tiled GQA attention, vectorized exp/SiLU, F16C; scalar fallbacks; K-quant (Q4_K/Q5_K/Q6_K) decoding |
| Model | `engine/src/qwen3.rs` | Qwen3 (also Qwen2, Llama): batched prefill, KV cache, adapter hooks |
| Tokenizer | `engine/src/tokenizer.rs` | byte-level BPE with a hand-written Qwen2 pre-tokenizer (no regex engine) |
| Training | `engine/src/train.rs` | LoRA on all 7 projections, hand-written backward pass, AdamW, adapters saved in llama.cpp's LoRA GGUF format |
| Learning | `engine/src/learn.rs` | replay, held-out evaluation, retention budget, early stopping, rejection/rollback; self-generated practice questions |
| Memory | `engine/src/memory.rs` | verified facts with sources, BM25 retrieval into the prompt |
| Isolation | `kernel/src/ai/cores.rs` | the AI only runs on claimed cores (CPU 1..n); faults there are contained |
| Service | `kernel/src/ai/local.rs` | request queue, streaming chat, learning runs, idle trigger, versions |
| UI | `kernel/src/ui/apps/learning.rs` | Learning Center |

## Isolation from the kernel

* The UI, drivers and network stay on CPU 0; the AI service claims the
  other cores and the UI never waits for it.
* A panic or CPU exception on an AI core is caught in `crash()`: the core is
  parked, the service stops, the rest of AI-OS keeps running (this happened
  for real during development, with a `#GP` from an optional `mwait` hint
  under QEMU, and was contained).
* Learning never edits the base model. It produces a separate adapter,
  versioned under `/aios/adapters`. `llm rollback` returns to the previous
  version.
* Not yet: hardware memory isolation. The engine shares the kernel's address
  space, so Rust's memory safety and the bounds-checked GGUF parser are the
  protection. A sandboxed (Wasm or separate page tables) engine is a later
  step.

## Correctness (host, against llama.cpp b-latest, same GGUF)

* Tokenizer: identical ids on mixed Latin/Estonian/Chinese/emoji/special
  token text.
* Qwen3-0.6B Q8_0: 40/40 greedy tokens identical; perplexity 57.01 vs
  llama.cpp 56.99 on the same text and windows (llama.cpp uses an f16 KV
  cache, we use f32).
* Training: analytic LoRA gradients match central finite differences
  (worst relative error 2.1e-3 across all projection types, including
  attention, q/k norms and RoPE).
* Adapters: llama.cpp loads an adapter trained by AI-OS and produces the
  same answer.
* Kernel vs host: the QEMU test runs a model inside AI-OS on the AI cores and
  gets token ids identical to the host engine's.

## Speed (host Ryzen 5 7535HS, 4 threads, Qwen3-0.6B Q8_0)

| | llama.cpp | AI-OS engine |
|---|---|---|
| generation (tg128) | 62.5 tok/s | 67.1 tok/s |
| prompt (pp512) | 289 tok/s | 250-267 tok/s |
| LoRA training (rank 8, all projections) | n/a | ~53 tokens/s (6 threads) |

### EliteDesk 800 G2 (i5-6500T, DDR4-2133), measured 2026-12-06

| | AI-OS, 3 AI cores (CPU 0 keeps the UI) |
|---|---|
| model upload over devd (100 Mbit link) | 609 MB in 93 s |
| model load from SSD (native AHCI) | 1.6 s (447 MB/s) |
| prompt processing (256 tokens) | 120.5 tok/s |
| generation (64 tokens) | 20.4 tok/s (weights streamed at 12.9 GB/s) |
| learning run, 3 facts (questions, replay, training, eval) | 5.6 min, accepted: held-out 2.02 -> 0.89 nats/token, ppl 20.5 -> 20.6 |

After learning (memory on), "Which TCP port...?" was answered correctly
(7700). "What processor does the computer running this OS have?" came out as
"Intel Core i5-650M": close, still wrong. Exact recall stays with memory
retrieval, and the lexical retriever missed this paraphrase.

## Learning: what was measured

Teaching Qwen3-0.6B ten facts about AI-OS:

* **Naive fine-tuning** (no replay, 6 epochs): it learned the facts, but
  general perplexity went from 74 to 202 and it broke an answer it had
  previously got right ("Is AI-OS based on Linux?" became "yes").
  Catastrophic forgetting, measured.
* **Gated learning** (base-model replay 2:1, held-out paraphrases, retention
  budget +5 % ppl / +0.10 nats, early stopping): damaging checkpoints are
  discarded. The accepted adapter improved held-out knowledge (NLL 2.41 to
  1.52) with general answers unchanged and perplexity 16.5 to 16.9. When no
  checkpoint fits the budget the run is rejected and nothing changes.
* **Memory** (retrieval): exact facts are available immediately and can be
  removed one by one. With memory, the base 0.6B answers the port, folder and
  "based on Linux?" questions correctly.

So facts go to memory first (exact, auditable, instantly revocable). The
gated weight training then consolidates them slowly. A small model cannot
absorb exact facts into its weights cheaply without risking damage, and the
gate enforces that trade-off instead of hiding it.

## Commands

```
llm load [path]     load a GGUF model from /aios/models (claims the AI cores)
llm <question>      chat (memory facts and the active adapter are used)
llm think <q>       Qwen3 thinking mode
llm bench           prompt/generation speed on this machine
remember <fact>     add a verified fact; forget <n>; memory
llm learn           learn the verified facts now (otherwise: when idle)
llm versions        learning history; llm rollback
open learning       the Learning Center
tools/aios put model.gguf /aios/models/     upload a model from the PC
```

Config: `llm_ctx` (2048), `ai_cores`, `learn_auto` (on), `learn_idle_min` (10).

## Next steps

1. EliteDesk measurements (bench, training speed, learning run duration).
2. f16 KV cache (half the memory, longer contexts); Q4_K integer kernels so
   1.7B/4B models fit and run fast.
3. Semantic retrieval (embeddings from the model's own hidden states).
4. Research loop: the browser's `read_web_page` turns pages into
   *unverified* fact candidates. A fact needs independent confirmation (a
   second source, or the user) before it is trained. Teacher outputs from
   Claude stay off by default: Anthropic's terms restrict using outputs to
   train other models, so that is the user's call after checking the terms.
5. Hardware memory isolation for the engine, and a Wasm sandbox for code the
   AI writes.
6. Pretraining small custom models from scratch (`engine/src/synth.rs`
   already builds new Qwen3-shaped models; the backward pass needs full
   weight gradients in addition to LoRA).
