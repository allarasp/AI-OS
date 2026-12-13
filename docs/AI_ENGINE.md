# The native AI engine and the learning loop

AI-OS runs open-weight language models itself: no Linux, Python, PyTorch or
Ollama underneath. `engine/` is a `no_std` Rust crate that the kernel links
in. The same code also builds as a host tool, so every claim below can be
checked against llama.cpp on the same machine and the same file.

## Layers

| Layer | Where | What it does |
|---|---|---|
| Format | `engine/src/gguf.rs` | GGUF v2/v3 reader and writer (llama.cpp reads our files) |
| Kernels | `engine/src/kernels.rs`, `kquant.rs`, `tensor.rs` | Q8_0 int8 dot products (AVX2 `maddubs`), 2x4 GEMM tile; 4-bit/6-bit K-quants (Q4_K, Q6_K) as integer dots against Q8_K activations, 1-row x 4-token tiles for prompts; tiled GQA attention over an f16 KV cache; vectorized exp/SiLU, F16C; scalar fallbacks |
| Model | `engine/src/qwen3.rs` | Qwen3 (also Qwen2, Llama): batched prefill, KV cache, adapter hooks |
| Tokenizer | `engine/src/tokenizer.rs` | byte-level BPE with a hand-written Qwen2 pre-tokenizer (no regex engine) |
| Training | `engine/src/train.rs` | LoRA on all 7 projections, hand-written backward pass, AdamW, adapters saved in llama.cpp's LoRA GGUF format |
| Learning | `engine/src/learn.rs` | replay, held-out evaluation, retention budget, early stopping, rejection/rollback; self-generated practice questions |
| Memory | `engine/src/memory.rs` | facts with sources (confirmed or not), hybrid retrieval: BM25 + the model's own sentence embeddings (PromptEOL) |
| Agent | `engine/src/chat.rs`, `kernel/src/ai/agent.rs` | Qwen tool calling; tools run on CPU 0: web_search (DuckDuckGo lite), read_web_page, get_weather (open-meteo), system_info, calculate, open_app, files, remember, system_setting (bounded tunables); guard rails for a small model |
| Isolation | `kernel/src/ai/cores.rs` | the AI only runs on claimed cores (CPU 1..n); faults there are contained |
| Service | `kernel/src/ai/local.rs` | request queue, streaming chat, learning runs, idle trigger, versions |
| UI | `kernel/src/ui/apps/learning.rs` | Learning Center |

## Isolation from the kernel

* The UI, drivers and network stay on CPU 0; the AI service claims the
  other cores and the UI never waits for it. When nobody has used the
  machine for 5 minutes, CPU 0 helps with the AI's parallel jobs and leaves
  within one chunk of work when input arrives; a crash in that borrowed
  share unwinds back to the UI (see ARCHITECTURE.md, "Idle UI core").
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

### 4-bit: Qwen3-1.7B Q4_K_M (host, 4 threads, same file)

| | llama.cpp | AI-OS engine |
|---|---|---|
| generation (tg128) | 31.8 tok/s | 36.0 tok/s |
| prompt (pp512) | 122 tok/s | 77 tok/s |
| perplexity (same text, 512 windows) | 42.54 | 42.37 |
| greedy tokens | | identical |

llama.cpp repacks Q4_K into interleaved 8x8 blocks for its prompt GEMM;
that is the next step for prompt speed here.

### EliteDesk 800 G2 (i5-6500T, DDR4-2133), measured 2026-12-06

| | AI-OS, 3 AI cores (CPU 0 keeps the UI) |
|---|---|
| model upload over devd (100 Mbit link) | 609 MB in 93 s |
| model load from SSD (native AHCI) | 1.6 s (447 MB/s) |
| prompt processing (256 tokens) | 120.5 tok/s |
| generation (64 tokens) | 20.4 tok/s (weights streamed at 12.9 GB/s) |
| learning run, 3 facts (questions, replay, training, eval) | 5.6 min, accepted: held-out 2.02 -> 0.89 nats/token, ppl 20.5 -> 20.6 |

Qwen3-4B-Instruct-2507 abliterated Q4_K_M (the default since 2026-12-06,
the largest model that fits in half the free RAM): generation 4.4 tok/s,
prompt 10 tok/s, 2381 MB + 590 MB KV cache; the 1313-token system prompt
takes 2 minutes once after boot. Much better tool use and answers than the
1.7B; replies take 10 s (short) to 2.5 min (a recipe from the web).

Qwen3-1.7B abliterated Q4_K_M (the previous default): generation 12.6
tok/s, prompt 28 tok/s, 1056 MB + 448 MB KV cache (f16, 4096 tokens). The
1170-token system prompt with the tool list is processed once after loading
(43 s) and reused for every question.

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

## The assistant (local model with tools)

Free text in the console goes to the local model when one is loaded (it
loads at boot: the largest model in /aios/models, or `llm_model`). It sees
the current time and the relevant memory facts with every question, and it
can act through tools that run on CPU 0. A 1.7B model needs guard rails;
each one was added after watching it fail on the real machine:

- obvious tools are started for it (weather, news/people/prices, "open X",
  "my name is..."); the model writes the arguments
- if the model gives a tool call 8 % probability at the first token, it gets
  the call (it otherwise says "let me check" and doesn't)
- after one round of tools it must answer (the tool-call token is masked),
  except that a search may be followed by reading one page
- `remember` only stores facts built from the user's own words; otherwise
  the user's sentence itself. Such facts stay unconfirmed until `facts ok N`
- `write_file` only when the user asks for a file
- tokens of CJK/Hangul/etc. scripts are masked while the user writes Latin
  text (small Qwen models drift into Chinese or Korean)
- old tool output is dropped from the conversation after each turn
- temperature 0.3 (`llm_temp`) for steadier tool decisions

What it still does badly (measured): Estonian (it understands simple
Estonian but answers in English or broken Estonian), long reasoning, and
mixing up turns.

Learned knowledge never changes the model file: each learning run writes a
LoRA adapter (/aios/adapters/vN.gguf, a few MB) on top of the frozen base
model, recorded in /aios/adapters/registry.tsv per model name. Switching to
another model starts without adapters; `llm rollback` returns to the previous
version.

Learning from use: every exchange goes to /aios/memory/chats.log;
`llm good` saves the last answer as a training example, `llm bad` marks it;
confirmed facts and good examples are trained by the gated learner when the
machine is idle.

## Reflexes, recall and the OS-skill adapter (v2)

See docs/AI_V2_DESIGN.md. In short:

- `engine/src/reflex.rs` recognises routine requests (open an app,
  arithmetic, notes, time, date, weather, CPU/RAM/temperature/IP) in
  English and Estonian; the kernel runs them without the model and answers
  from templates. `ai_reflex=off` turns this off.
- The system prompt's KV cache lives in /aios/cache/<hash>.kv (190 MB) and
  /aios/cache/system_prompt.txt holds the exact text.
- `aiengine skills <model> <system_prompt.txt> [bench.jsonl] [--adapter a]`
  is the OS-skills benchmark (Juku's exam, `aios_engine::exam`, the same
  code the kernel runs); `aiengine skills-train <model>
  <system_prompt.txt> <train.jsonl> --out a.gguf` trains the OS-skill
  adapter: the model writes its own final answers (kept only if they pass
  checks), then LoRA trains the model's turns after the fixed system prompt
  (`train::step_with` with a `Prefix`; attention probabilities are
  recomputed in the backward pass, so memory does not grow with the prefix).
- `llm install <adapter.gguf> [note]` makes a trained adapter the active
  version; personal learning continues from the active adapter.
- `tools/aios get <path>` downloads a file from the device.

## Training packages (background learning, 2026-12-07)

Material the user gives the AI to learn from: a ZIP, a folder, chat JSONL
(`{"messages":[...]}`, also prompt/response and question/answer objects)
or `Q:`/`A:` text. Copy it into `/aios/learn` (`tools/aios put pkg.zip
/aios/learn/`) and press Import in the Learning Center (or `learn import
<path>`).

* **Import** (`ai/packages.rs`): the original stays untouched. Folders
  named audit, source*, original*, tools and scripts are skipped; chat
  JSONL wins over other renderings of the same material; duplicates are
  removed; a training example that is also an evaluation example is
  dropped; `split` (train / validation / eval / test / final, with
  `paired_case` halves) and `chapter` are honoured, and 5 % of each
  chapter's training examples are held out. The V2.0 example package:
  9,037 training conversations became 8,589 training + 448 held out, 56
  validation and 56 final evaluation; 9,261 duplicate copies removed.
* **The job** (`ai/school.rs`) runs on the AI cores whenever no request is
  waiting, one unit of work at a time; a question stops a training step
  mid-way (the `Abortable` pool) and it is repeated afterwards. While the
  machine is in use, the service core stays with the pages. Multi-turn
  conversations are trained after the real system prompt (prefix KV) with
  loss only on the assistant's turns (`train::encode_chat`), continuing
  from the active adapter.
* **Strategy:** the model's own answers to general prompts are recorded
  first (replay, 1 step in 3) and every chapter is measured (validation
  loss, retention, perplexity, the final set). Chapters above the average
  loss are picked more often; a chapter is finished after a full pass once
  its loss stops improving (at most two passes). After 45 minutes
  of training (`learn_eval_min`) an evaluation round runs; an improvement inside the
  retention budget is published as a new version (used by the chat at
  once, `llm rollback` undoes it); twice over budget returns to the best
  weights with half the learning rate. The final set is only reported.
* **Persistence:** every 20 minutes (`learn_ckpt_min`), on `learn save`,
  before reboot, shutdown and hot deploy: the adapter in f32 and the
  AdamW moments in bf16 (`LoraSet::save_state`, 132 MB for the 4B, written
  in about 0.5 s, checksummed), the progress (chapter cursors, RNG, scores)
  and the replay answers. FAT32 replacement writes the new clusters before
  switching the directory entry, so a power cut leaves the old or the new
  state. After boot the job continues where it was (tested in QEMU with a
  killed VM, `tools/test_learnpkg.py`, and on the EliteDesk).

Measured on the EliteDesk (Qwen3-4B Q4_K_M, 2 AI cores + service core):
recording the replay answers 5.5 min and the baseline (152 items) 16 min,
once per package; training 2.1 tokens/s at first, 5.1-5.4 tokens/s after
the speed-up below (2026-12-09).

**Training speed-up (2026-12-09).** `aiengine trainprof <model>` times one
step by phase (`set learn_prof=on` logs the same on the device). A 120-token
step after the 1314-token system prompt on 3 threads went from 57 s to
12.6 s on the host (loss and gradient equal to rounding):

| phase | before | after | change |
|---|---|---|---|
| backward through frozen weights | 20.7 s | 4.1 s | `kernels::gemm_nn` (6x16 AVX2 register tiles) on dequantized 64-row tiles; narrow matrices split by rows into private sums, so every weight is dequantized once |
| attention fwd + bwd | 18.3 s | 4.1 s | per head as GEMMs (QKᵀ, softmax, PV; dP, dS, dQ, dK, dV), K/V laid out per KV head once per layer, per-head dK/dV summed afterwards |
| adapters | 2.6 s | 0.5 s | LoRA forward/backward as parallel GEMMs (generation keeps the direct path) |
| forward matmul | 6.2 s | ~5 s | 8 weight rows per group reuse 4 tokens' activations from L1 (prompt processing on the EliteDesk 9.9 -> 10.8 tok/s) |

**Second round (same day).** `llm kbench` (and `aiengine kbench`) measure
the matrix kernels on the machine itself. On the EliteDesk it showed the
Q6_K forward kernel (half of the layers' V and FFN-down weights and the
output layer in Q4_K_M) at 17 GMAC/s against 52 for Q4_K: its token count
was a run-time value, so the per-token sums lived in memory, and its block
scale went through a software f16 conversion. With the token count as a
const generic and F16C: 43-44 GMAC/s; the whole forward 27 -> 47 GMAC/s
(identical perplexity and tokens). Chat prompt processing on the EliteDesk:
9.9 -> 18.7 tok/s. The per-token loops of the training step (norms, RoPE,
q/k-norm backward, SiLU and its backward, residuals, the loss softmax) now
run on all AI cores with the vector `exp8` and without per-head
allocations (1.75 s -> 0.3 s per step). Training on the EliteDesk: 6.0-6.3
tokens/s with the service core helping (2.1 at first). Note: the int8
activation rounding makes the forward sensitive to any change in the order
of additions; loss and gradient move by up to a few percent between
equally valid versions (the gradient checks stay exact).

Evaluation rounds (~14 min for ~100 items) now run after 45 minutes of
training (`learn_eval_min`) instead of every 60 steps, and the Learning
Center shows the speed of the last 30 steps. Next: the backward and forward
matrix products are ~70 % of a step; an int8 backward (transposed requantized
weights) or a faster Q4_K kernel are the remaining big levers.

## Encyclopedia lookup (2026-12-08)

A 4B model rarely knows what it does not know: asked about Paide it
invented that the town lies "next to Pärnu and Tartu" instead of calling
`web_search`. Knowledge questions about a name or a concept are therefore
looked up before the model answers (`reflex::lookup_topic` picks the
questions and the search words; questions about this computer, the user,
the time, the weather or earlier chats are left alone). The UI core fetches
the introduction of the best Wikipedia article (Estonian Wikipedia first for
Estonian questions, then English) and the text goes into the question's
context with the instruction to answer from it. The article's title must
contain every search word, so an unrelated full-text hit is never used; the
search is retried without Estonian case endings and with the names alone.
Nothing found: the model answers as before. `set ai_lookup=off` turns it
off.

**It learns from what it looks up.** The article's first three sentences
(`memory::source_facts`, each made to stand alone by naming the subject)
are saved as verified facts with the source named ("Wikipedia: Paide"):
used in later answers at once, also without the network, and trained into
the model. The model's own answer is not saved: it may contain mistakes.
`llm bad` after such an answer removes the facts from that lookup; `facts`
lists them and `forget <n>` removes one. At most 300 facts from articles.

While a training package runs, the facts are learned inside the package
job: each new verified fact gets three practice questions and every 4th
step also trains one of them (least practised first); a published version
records the facts practised at least twice per question. Without a package
job, the idle learning run learns them as before.

## Commands

```
llm load [path]     load a GGUF model from /aios/models (claims the AI cores)
llm <question>      chat (memory facts and the active adapter are used)
llm think <q>       Qwen3 thinking mode
llm bench           prompt/generation speed on this machine
remember <fact>     add a verified fact; forget <n>; facts; facts ok <n>
llm good | llm bad  rate the last answer (good ones become training data)
llm episodes        what each request cost: path, time, energy, outcome
llm learn           learn the verified facts now (otherwise: when idle)
llm versions        learning history; llm rollback
llm exam            Juku's exam scores per version; llm exam run [vN|base]
llm use vN|base     make a version (or the model alone) active by hand
llm juhans          the specialist profiles and what their requests cost
llm spec [n]        prompt lookup measured on n exam cases (plain, then on)
skills              the skills (built in and Juku's), their tests and uses
skills test|show NAME|add PATH|learn|archive NAME
math <expression>   math.js: units, derivatives, simplify, matrices
practice [now]      phase F: practice tasks, held-out scores, training runs
learn import <path> import a training package; learn: status
learn pause|resume  pause the package job; learn save; learn use <id>
open learning       the Learning Center
tools/aios put model.gguf /aios/models/     upload a model from the PC
```

Config: `llm_model`, `llm_autoload` (on), `llm_ctx` (4096), `llm_temp` (0.3),
`ai_route` (local), `home_country` (weather place names), `ai_cores`,
`learn_auto` (on), `learn_idle_min` (10), `learn_eval_min` (45; or
`learn_eval_steps` for a fixed step count), `learn_ckpt_min` (20),
`learn_prof` (off), `ai_exam` (on: examine new versions when idle), `ai_juhans` (on), `ai_guess` (on: prompt lookup decoding; `ai_lookup` is the encyclopedia), `ai_skills` (on: tier-2 skills), `ai_skill_learn` (on: learn skills at idle), `ai_practice` (on: practise at idle), `ui_ai` (on: the idle UI core helps), `ui_ai_idle_min` (5).

The local AI's name is **Juku**, whatever model runs underneath: the chat
system prompt introduces it (and the model under it), answers are titled
"Juku (model, local)". Changing the prompt changes the prefix the training
job caches; it is re-encoded on the next start.

## Next steps

1. EliteDesk measurements (bench, training speed, learning run duration).
2. f16 KV cache (half the memory, longer contexts); Q4_K integer kernels so
   1.7B/4B models fit and run fast.
3. Semantic retrieval (embeddings from the model's own hidden states).
4. Research loop: the browser's `read_web_page` turns pages into
   *unverified* fact candidates. A fact needs independent confirmation (a
   second source, or the user) before it is trained.
5. Hardware memory isolation for the engine, and a Wasm sandbox for code the
   AI writes.
6. Pretraining small custom models from scratch (`engine/src/synth.rs`
   already builds new Qwen3-shaped models; the backward pass needs full
   weight gradients in addition to LoRA).

## Episodes: what each request costs (phase A, 2026-12-10)

Every request to Juku becomes an episode in `/aios/memory/episodes.tsv`
(`ai/episodes.rs`): when, the path that answered it (`reflex`, `model`,
`model+tools`), the Juhan (`general` until phase C), the model, tools used
(`encyclopedia` when Wikipedia was consulted), whether memory facts were in
the prompt, prompt and generated tokens, time, package energy and the
outcome (`answered`, `no answer`, `stopped`, `error`; a later `llm good` or
`llm bad` adds a rating line). Energy is the difference of the CPU's RAPL
package counter over the request, accumulated across the counter's
wrap-around (`sys::telemetry::energy_uj`); it covers the whole package,
idle and the UI included, and is absent under a hypervisor. Records are
made on the AI cores and written by the UI core; the file keeps its newest
~1.5 MB. `llm episodes` and the Learning Center's EFFICIENCY panel show the
share answered without the model, time and energy per request by path, and
Wh per successful request. These numbers decide the later phases.

### Answer cache (phase B, first part, 2026-12-10)

Episodes keep the answer (shortened to 1,500 characters). When a question
is asked again (same words after lowercasing and dropping punctuation),
Juku answers with the earlier answer at once, marked "from memory", and
records a `cache` episode. Only standalone questions of three or more
words qualify, and never ones whose answer depends on time or on this
machine (words such as now, today, weather, price, my, CPU, täna, praegu,
ilm, kell: `aios_engine::memory::time_dependent`). Only answers made by the
model (with at most an encyclopedia lookup) that the user rated good are
reused (since 2026-12-11: unrated answers were replayed wrong in the
audit); `llm bad` on a cached answer also marks the
answer it reused, so it is not served again. `set ai_cache=off` turns it
off. A model whose context cannot hold Juku's instructions now chats with a
one-line version instead of failing.

## Juku's exam (2026-12-11)

The 2026-12-10 audit found that a long package run (V2.0, 22 hours) was
accepted although it erased tool use: on the 48 OS-skills cases the model
alone scored 79% right tool, the OS-skills adapter (v4) 94%, the package
result (v15) 62%. Training was gated only on knowledge, retention and
perplexity. Two changes:

- **The exam** (`aios_engine::exam`, the kernel's runner in `ai/local.rs`,
  scores in `/aios/adapters/exam.tsv` by `ai/exam.rs`): the 48 OS-skills
  cases, each run like a chat turn after the cached system prompt (greedy,
  stand-in tool results), graded for the right tool, the right argument,
  the user's language and the facts from the result; one score of 0-100
  (their mean). When the AI cores are free, every version of the loaded
  model without a score is examined (the active one, then the model alone,
  then the others, newest first), one case at a time (about 11 s per case
  on the EliteDesk, 9 min per version); package learning waits meanwhile;
  a question interrupts it and the case is run again later.
  After each exam the best version becomes active if it beats the active
  one by more than 2 points. The exam's id is a hash of its cases: new
  cases mean a new round of exams.
- **Tool practice in package learning**: every 3rd training step also
  trains one of the OS-skills tool conversations (`exam::practice()`: the
  172 training conversations with the model's own checked answers, never
  the exam's cases), in the chat's setting (after the system prompt).

## Juku's memory: kinds, the manual, forgetting (phase B, 2026-12-11)

- **Kinds** (`Fact::kind`, from the source, so `facts.tsv` keeps its
  format): `user` (stated by the user), `proposed` (picked up in
  conversation, unconfirmed), `lookup` (encyclopedia), `manual`, `lesson`.
  Only `user` (confirmed) and `lesson` records are trained
  (`Fact::trainable`); lookups and the manual are only retrieved.
- **The AI-OS manual** (`engine/data/aios_manual.txt`): 29 short
  how-to entries (Wi-Fi, keyboard layout, apps, Settings, learning, the
  exam, the network checks), retrieved like facts (ids from 1,000,000),
  never stored or trained, with Estonian key words in brackets for the
  keyword search. In the audit Juku invented these answers.
- **Keyword search** matches word forms: a word matches another that
  starts with it when the shorter has 5 or more letters (klaviatuur /
  klaviatuuri, network / networks).
- **Embedding cache**: the records' embeddings (from the loaded model) are
  kept in `/aios/memory/emb-<model>.bin` by text hash, so a boot does not
  recompute them.
- **Usage and forgetting**: retrieval counts uses per record
  (`/aios/memory/stats.tsv`: id, uses, first day, last day). Once a day,
  encyclopedia facts unused for 60 days move to `/aios/memory/archive.tsv`.
  The user's facts and lessons are never archived. `facts` shows each
  fact's kind and uses.
- **A small embedding model** (decision 11) is not used yet: the loaded
  model's embeddings work for a few hundred records; measure retrieval
  first, then decide.

## Juhans: specialist profiles (phase C, 2026-12-11)

`engine/data/juhans.txt` holds ten profiles: general, AI-OS guide, Rust,
JavaScript and web, mathematics, networking, electronics and hardware,
Estonian, research, testing. A Juhan is a role text (how to work in its
field: which tools, what to check, what never to invent) and keywords in
English and Estonian (`aios_engine::juhan`).

- **Routing** is native: keyword phrases count 2, words 1; keywords of 4
  or more letters match longer forms (juku/Jukule), the part before a
  hyphen counts (CSS-iga); no match or a tie between two specialists means
  General. A follow-up without topic words stays with the conversation's
  Juhan; a different specialist starts the conversation afresh (its role
  changes the system prompt, and re-reading the old turns costs about a
  minute).
- **Prompt**: the role goes after Juku's system prompt ("# Your role for
  this request"), processed without the adapter like the rest of it. The
  role's tokens (90-110, about 7 s) are processed once and the whole
  prefix is kept in `/aios/cache/juhan/<hash>.kv` (about 230 MB each,
  loaded in about 0.6 s); caches of changed prompts are deleted at load.
- **Episodes** record the Juhan; the answer's title names it ("Juku ·
  Rust programmer"); `llm juhans` shows requests, answers, ratings, time
  and Wh per Juhan.
- **Status**: `status: archived` in the registry: routing skips the
  Juhan, `llm juhans` still lists it. Results with v4 (2026-12-11):
  aios 88→92, rust 96→96, web 96→100, math 92→92, net 67→83, hw 75→79,
  et 79→83, research 100→100, test 79→71 (archived).
- **Test sets**: `engine/data/juhans/<id>.jsonl` (the exam's format, 5-6
  cases each). `aiengine juhans <model> <system_prompt.txt> [--adapter a]`
  answers each set with General and with the Juhan (with the manual facts
  the kernel would retrieve) and prints both scores: a Juhan that does not
  beat General is merged or archived (decision 10).

## Speculative decoding (phase D, 2026-12-12)

`aios_engine::spec`. Guess the next tokens cheaply, check the guesses in
one forward pass (k tokens cost far less than k passes: the weights are
read once; on the PC 4 tokens cost 1.4x one, 6 cost 2.1x), keep those the
model agrees with.

- **Exact**: at each guessed position the token is drawn from the model's
  own logits with the usual sampler; a guess is kept only when the draw
  equals it, and the first different draw is the next token. The output
  has the distribution of plain decoding; greedy gives the same text.
  This needs a token's logits to be bit-identical alone and inside a
  batch, which they were not: the one-row Q6_K and Q8_0 kernels summed in
  a different order than the batched ones, and adapters switched to
  matrix multiplies at 8 tokens; 0.2-0.6 logit differences flipped
  near-ties. Fixed (same arithmetic in both, no speed change measured);
  adapters use direct dot products below `train::SMALL_BATCH` (16), so a
  check pass holds at most 14 guesses. `aiengine batchdiff` shows it.
- **Prompt lookup** (on in chat and the exam; `ai_guess=off`): when the
  last 4..2 tokens occurred earlier in the conversation (system prompt,
  facts, tool results, quoted text), guess what followed them. Guess length
  adapts (2..10: longer while all are kept, halved when none are). The
  answer's footer says how many tokens were guessed.
- **Measured** (12 exam cases, v4, greedy): the PC 1.20x; the EliteDesk
  252.8 s -> 214.1 s (1.18x), 40% of guesses kept, the same 12 answers,
  1.05 vs 1.06 Wh: faster at the same energy (the check passes draw more
  power for a shorter time). `aiengine spec` and `llm spec` measure it.
- **Draft model** (`spec::Draft`, Qwen3-0.6B Q8_0 guessing greedily, after
  lookup): on the PC 998 -> 436 passes of the 4B, but 0.98x: the draft's
  own tokens cost what was saved (44% of guesses kept; a base 0.6B predicts
  the 4B with its adapter poorly). Not used in the kernel.

## Skills and the computation engine (phase E, 2026-12-12)

**Skills** (`aios_engine::skill`, kernel `ai::skills`) are tier 2 of the
cascade: small JavaScript programs with tests that answer a kind of
question without the language model (about 5 ms, about 40 mJ, against a
minute and about 1 Wh for the model).

- **Format**: a `.js` file with `// name:`, `// description:`,
  `// keywords:`, `// params:`, `// source:` and `// test:` lines (each an
  expression that must be `true`); `run(args, lang, now)` returns the
  answer text; `match(question)` (optional) returns the arguments or null.
  The prelude (`data/skills/_prelude.js`: norm, num, fmt, money, N) comes
  first.
- **Built in** (`engine/data/skills/`, 45 tests): percent_of,
  percent_change, vat (24%), convert_units, days_until, ohms_law (also an
  LED's series resistor). `node tools/skills_check.mjs` runs their tests on
  the PC; `skills test` in AI-OS's QuickJS; the engine test checks the
  generated scripts in Node.
- **Sandbox**: a fresh QuickJS runtime per call on the UI core, no natives
  (no files, network or settings), 16 MB, 1.5 s.
- **Use**: chat asks the skills first (`skill_answer` on the UI core); a
  skill whose `match` recognises the question answers ("answered by the
  skill 'vat' in 5 ms, without the language model", episode tier `skill`).
  Otherwise the skills whose keywords fit are listed in the prompt and the
  model may call `run_skill` (numbers given as strings are converted).
- **Juku's own skills** (`/aios/skills/<name>.js`, `skills archive` moves
  them to `/aios/skills/archive`; a replaced one is kept in
  /aios/history; built-in names cannot be taken):
  - `save_skill` when the user asks: fields name, description, keywords,
    params, code (a bare function body becomes run()), tests. Saved only
    if every test passes; a failing test says what run() returned, and the
    model may fix and retry twice. Measured: the 4B writes correct code but
    often wrong expected numbers in its tests (BMI: right formula, tests
    expecting 28.6 instead of 22.9): the check refuses such a skill.
  - **Learned at idle** (`skills learn` now; otherwise after
    `learn_idle_min` idle minutes, at most every 6 hours): a question shape
    (numbers as #) the model answered at least 3 times, not rated bad,
    that no skill answers, tried at most 3 times
    (`/aios/skills/attempts.tsv`). AI-OS makes `match()` from the shape
    (exactly that wording; its numbers are x1, x2, ...); the model (no
    adapter) writes only name, description and `run(a, lang)`; the tests
    come from the earlier answers (match recognises each question, run
    gives the number the model gave, a joke is not matched). A first
    version that asked the model for the whole file failed: it repeated a
    regex fragment until the token limit.
- **Exam**: with run_skill and save_skill in the tool list, v4 scores 93
  (92 before; tool 94%).

**Computation engine**: math.js 15.3.0 (`third_party/mathjs`, Apache-2.0,
654 KB) in one QuickJS runtime kept on the UI core (loaded on first use,
232 ms on the EliteDesk; 96 MB, 3 s per evaluation; a busy flag instead of
a lock, so interrupts stay on). `calculate` tries the native calculator
first and math.js for the rest: units (5 inch to cm), derivative('x^3',
'x'), simplify, matrices, complex and big numbers. `math <expr>` in the
console.

## Learning from verified results (phase F, 2026-12-12)

Juku practises tasks it can check itself and learns only from what passes
(`aios_engine::practice`, kernel `ai::practice`, the practice loop in
`ai::local`).

- **Tasks**: 101 JavaScript exercises written for AI-OS
  (`engine/data/practice/js.jsonl`, made by `tools/mk_practice_js.py`):
  a prompt, test expressions that must be true, a reference solution. The
  engine test runs every reference against its tests in Node (all pass)
  and an empty solution (none pass). 31 tasks are held out: never
  practised or trained on, they score each version (one greedy attempt
  each).
- **Practice** (idle, `learn_idle_min`; `practice now`): the active
  version writes a solution (greedy, Juku's short system prompt); the UI
  core runs it with the hidden tests in QuickJS (no natives, 32 MB, 3 s);
  a failure goes back as "The code failed a test: ...", up to two
  repairs. A passing solution goes to `/aios/practice/verified.jsonl`
  with its task and version; every attempt to `attempts.tsv`.
- **Training**: when every task was tried and there are new solutions
  (at least 20): LoRA from the active version on the verified solutions
  (prompt -> the code), replay alternating its own answers and the tool
  conversations, 80 steps at most, general-text perplexity within 5%.
  The result is a trial version; it becomes active only if it solves more
  held-out tasks than its parent, then Juku's exam checks its OS skills.
- **First run on the EliteDesk** (2026-12-12/13): v4 solves 26 of 31
  held-out tasks (10-37 s each); it solved 65 of 70 practice tasks
  (2 only after a repair; 82 attempts in about 50 min). Training on the
  65 (73 min) made v25: 23 of 31, rejected. The practised solutions got
  less likely (0.016 -> 0.027 nats/token), its own replay answers too
  (0.205 -> 0.317), general text better (perplexity 11.6 -> 10.6): with
  63 of 65 solutions being its own first answers there was nothing new to
  learn, and the mixed-in tool conversations moved it. Conclusion: the
  loop and its gates work; useful material must be what the model does
  not do yet (repairs on harder tasks, a teacher in phase G).
- **Fact learning, found on the way**: every automatic fact run since
  v17 was rejected by its retention budget (+0.10 nats on the model's own
  answers; also on the PC with Qwen3-0.6B, before and after phase D) and
  repeated after every boot (35 min each). It now waits until the facts
  change; the budget itself is a TODO item.

## Juhan engines (2026-12-13)

Each Juhan has a deterministic engine (JavaScript and tables in its own
QuickJS runtime, bounded probes run by the kernel): exact answers without
the model, facts for the prompt, and a check of the model's answer with
one repair round. Design, per-Juhan review and measurements:
[JUHAN_ENGINES.md](JUHAN_ENGINES.md).
