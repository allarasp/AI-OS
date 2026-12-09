# AI-OS roadmap and long-term architecture

The goal is a complete desktop OS: desktop, browser, video, office tools,
paint, terminal, files, calculator, games, and Claude woven through all of
it. This document says how to get there without becoming a slower copy of
Linux, and in what order.

## Design decisions

### 1. One address space, isolation by construction, not by hardware rings

The kernel already runs everything in one identity-mapped address space. That
gives zero-cost system calls and zero-copy sharing. Apps will **not** be
native code in ring 3. They will be **WebAssembly components**, compiled ahead
of time to native code by the kernel and run against capability handles:

- Memory safety and isolation come from Wasm's sandbox, so a buggy app can't
  corrupt the kernel. No page-table switches and no TLB flushes.
- Any language that targets Wasm works: Rust, C/C++, Zig, AssemblyScript.
- **AI-written tools become safe.** Claude can write a small program, the
  kernel validates and compiles it, and it runs with only the capabilities the
  user granted. This is the core difference from conventional OSes: software
  that Claude writes on demand is a first-class citizen.
- Capabilities instead of a global namespace: an app gets "this document",
  "this folder", "network to youtube.com", never "the whole disk".

The first runtime is an interpreter (fast to bring up). A compiler from Wasm
to x86-64 follows once apps exist to measure.

### 2. Surfaces and intents instead of windows and menus

The desktop is a compositor of **surfaces** (app views) arranged by intent:
"edit this report while watching that video". The AI can lay surfaces out,
open the right tool for a request, and pass data between apps through typed
handles instead of the clipboard. A mouse-driven conventional layout (tiles,
floating windows, a launcher) stays available. Rendering stays software-first
on the CPU (AVX2) with damage tracking. That is enough for 1080p/1440p desktop
UI at 60 Hz on the i5-7500. A GPU driver for the HD 630 is a later
optimisation, not a prerequisite.

### 3. Every app is AI-addressable

Each app exposes its state and actions as a schema (like the self-model and
tunables today), so Claude can operate any app: "make column C a currency and
chart it", "crop the image to the face", "summarise this page". The same
bounded, journaled transaction model the kernel uses for hardware applies to
documents: every AI edit can be undone and shows who made it and why.

### 4. Storage: a versioned object store

Rather than a POSIX file system, storage is a log-structured, copy-on-write
**object store** with snapshots: instant undo for any file, safe updates, and
crash consistency without fsck. Objects carry metadata and an AI-built
semantic index ("the spreadsheet with last spring's budget"). A file-manager
view and import/export of ordinary files (FAT/exFAT USB sticks) sit on top.

### 5. Claude Code

Claude Code is a Node.js program. Running it unchanged would mean porting a
JavaScript engine plus a large Node API surface, which is a big project with
a moving target. The plan:

1. **Now:** Claude Code on your PC develops AI-OS remotely through
   `tools/aios` (done).
2. **Native coding agent:** the OS's own agent loop (already speaks the
   Messages API with tools) gets file, build and run tools over the object
   store and the Wasm runtime: a Claude Code-style environment designed for
   AI-OS.
3. **Compatibility, later:** a JavaScript engine (QuickJS-class, embedded as a
   Wasm component) plus a Node API shim, enough to run Claude Code itself.

### 6. The web and video, staged honestly

A full modern browser engine is the largest single component of any desktop
OS. The plan has stages, each useful on its own:

1. **Reader browser:** HTML5 parser, CSS subset, text layout, PNG/JPEG/WebP,
   forms, a full Mozilla CA root store. Most documentation, news and wikis
   become readable. Claude can browse with it as a tool. (Done, with
   cookies, history, bookmarks, an encrypted password vault and images.)
1b. **Styled pages (done, first version):** pages are drawn with their own
   CSS: a DOM tree builder, a CSS parser and cascade (selectors up to
   `:has()`/`:is()`, media queries, custom properties, `calc()`), real
   anti-aliased fonts (Noto Sans/Serif/Mono via fontdue), and a layout
   engine with block flow and margin collapsing, inline formatting, floats,
   flexbox, CSS grid (templates, named areas, auto-placement), tables,
   positioning, transforms (translate), opacity and overflow clipping.
   Form controls and links work in the styled view; F9 switches to the
   reader view. Code: `kernel/src/web/{dom,css,style,layout}.rs`,
   `kernel/src/gfx/font.rs`. SVG (done): inline `<svg>` and SVG images
   (`<img>`, CSS backgrounds, `mask-image` icons) through an anti-aliased
   path rasterizer (`kernel/src/web/svg.rs`): paths, shapes, use/symbol,
   transforms, viewBox, fill rules, strokes, currentColor; images keep
   their alpha. Not yet: SVG text, clipping, masks and real gradients,
   WebP, web fonts, CSS gradients, box shadows, scrolling inside `overflow: auto` boxes.
2. **JavaScript (done, first version):** QuickJS-ng 0.18 (MIT, vendored in
   `kernel/js/`, compiled with zig cc by `kernel/build.rs` against a small
   libc in `kernel/js/libc.c` + `kernel/src/js/libc.rs`). Page scripts run in
   order (sync, defer, async, inserted); the DOM lives in Rust
   (`web/dom.rs`) and `kernel/src/js/{dom.rs,prelude.js}` expose it:
   elements, events, timers, fetch/XHR, cookies (HttpOnly hidden),
   localStorage, URL, observers, custom elements, DOMParser, a small Intl.
   Script changes restyle incrementally (`layout::restyle`). `about:jstest`
   is the self-test; `jspage <code>` evaluates in the page from the shell;
   `set browser_js=off` turns scripts off. ES modules (done): import maps,
   static/dynamic imports, top-level await, `data:` modules; the import
   graph is prefetched by scanning sources (`js/modules.rs`), and page JS
   runs on its own 8 MB stack. Also constructable stylesheets, shadow roots
   (kept apart from the page, not drawn yet), live `childNodes`, and HTML
   comments kept in the DOM. GitHub's React pages run. Scripts and style
   work run on the service core (done): the screen no longer freezes while a
   page computes. Not yet: workers, WebSocket, canvas drawing; GitHub's
   folder view stays empty after client-side navigation.
3. **YouTube client (FreeTube-style):** talks to the video API directly, with
   no ads and no tracking. Needs AAC/Opus audio decode (Intel HDA driver) and
   software VP9/AV1 decode. dav1d-class code decodes 1080p AV1 in real time on
   4 Kaby Lake cores, so a GPU isn't required. This can arrive before stage 2
   because it doesn't need a general JS engine.

### 7. A self-managing, self-teaching AI (plan, 2026-12-07)

Goal: an OS that keeps learning (from packages the user gives it, from
research, from its own mistakes) and learns how to run its own hardware,
with every change measured, reversible and bounded by the kernel. What
already exists: bounded tunables and transactional experiments, claimed AI
cores with fault containment, a service core that lends itself to the AI,
gated LoRA learning (replay, held-out eval, retention budget, rollback),
idle-time learning, reflexes, fact memory and the Learning Center. The order,
by what each step unlocks:

1. **Training packages with resumable background learning** (first
   version done, 2026-12-07; see AI_ENGINE.md "Training packages"). Import a ZIP,
   folder, JSONL or text into `/aios/learn/<package>/` (originals kept
   unchanged, checksummed). An importer recognises messages-JSONL, Q/A text
   and plain documents, chapters, train/eval splits and metadata, removes
   duplicates and refuses train/eval overlap. Learning runs as a *job* that
   checkpoints to the SSD every few minutes: adapter, AdamW moments, step,
   dataset cursor, RNG state, eval history, written as a new file and then
   renamed, so a power cut loses minutes, never the run. It pauses within
   one step when the user needs the machine and resumes after reboot.
   Strategy: evaluate per chapter first, train weak chapters more, replay
   older material, stop a chapter when held-out loss stops falling; exact
   facts go to memory, skills and language go to weights. A package's own
   small eval sets (the V2.0 example has 8 per chapter) are topped up by
   holding out 5 % of each chapter, never trained on.
   Gaps the V2.0 package's guide found in the engine, all still true:
   `train` and `learn` cannot resume from a checkpoint; `learn` ignores
   `--rank`; there is no messages-JSONL importer, so multi-turn
   conversations are flattened into one quoted user message (needed: render
   real turns with `chat::render` and mask the loss on user and tool tokens);
   a general adapter and a tools adapter cannot be combined (needed: one
   adapter trained on both, or continued training from the active one).
   The package already ships what the gate needs (`replay_prompts.txt`,
   `retention_text.txt`, a validation set for choosing checkpoints and a
   final set kept out of selection); the importer uses them when present.
   Cost: the V2.0 example package is 9,037 conversations of about 70
   tokens, about 630k tokens per pass. A 4B step of 175 tokens took 25 s on
   the development PC (12 threads); scaled to the EliteDesk's 3 AI cores
   that is about 100 s (estimate, to be measured), so one pass is about 100
   hours of idle time with the 4B, about 40 with the 1.7B.
2. **Faster training kernels.** A 4B LoRA step needs about 3 TFLOP per 175
   tokens; the CPU's peak is about 0.3 TFLOP/s, so the estimated 100 s per step is
   about 10x slower than the hardware allows. Packing short examples into
   one sequence, int8/Q4_K matmuls in the backward pass and a cache-blocked
   GEMM are worth more than any other single step (and are measurable).
3. **Resource governor.** A deterministic controller in the kernel that
   moves cores between the UI, the service core and the AI on load, input,
   temperature and power (hysteresis, limits from `sys::tune`), plus an
   autotuner that measures thread counts and tile sizes on the actual
   machine and stores a hardware profile. The local model proposes policy
   changes from long-term telemetry; the kernel keeps the final say.
4. **Engine isolation** (page tables for the AI engine, budgets, watchdog,
   safe cancellation) before the AI changes anything on its own initiative.
5. **Research and self-directed learning** on the same job queue: failures
   and low-scoring chapters become research tasks; web facts stay
   unverified until a second source or the user confirms them.
6. **Learning Center as the control panel:** packages, chapters, progress,
   speed and time left, loss and eval, checkpoints, why learning is running
   or waiting, core allocation, temperature, accepted and rejected versions.
   Only real measurements.

**GPU compute: postponed.** The HD 530 has about 0.4 TFLOP/s fp32 (0.8
fp16), about the CPU's peak, but shares the CPU's memory bandwidth (so no
gain for generation, which is bandwidth-bound) and its 35 W power budget;
a compute driver for Gen9 (EU kernels, command streamer, GPU page tables)
is months of work for at most about 2x on prompt processing and training.
The CPU training kernels (step 2) come first; the engine keeps a backend
boundary so a discrete GPU can be added on other machines.

### 8. Juku is not the model (plan, 2026-12-09)

Juku is the AI's identity; the language model is its replaceable reasoning
engine. A model change must never lose what Juku has learned, so learning
lives in two layers:

* **Juku's record (model-independent, text, kept forever).** Already true
  today: verified facts with their sources (`/aios/memory/facts.tsv`),
  answers the user rated good (`examples.tsv`), Claude's answers
  (`claude.tsv`), conversations (`chats.log`), training packages with their
  originals (`/aios/learn/`), the adapter history with what each version
  learned (`registry.tsv`, facts per version). None of it is tied to Qwen.
* **The model's state (model-specific, rebuildable).** LoRA adapters,
  optimizer moments, replay answers, prompt caches, package progress.
  Adapters are tagged with their model; a package's progress is kept per
  model (`job@<model>.json`, `state@<model>.bin`, `replay@<model>.jsonl`,
  done 2026-12-09), so switching to a new model and back loses nothing.

What happens on a model change today: the new model has no adapter, so
every verified fact is retrained by idle learning and every package starts
from its first chapter: the record is the curriculum. What is still
missing, to be built when a second real model arrives (it needs two models
to test with):

1. **Model fingerprint** instead of the name (architecture, dimensions,
   tokenizer hash, file hash), so two quantizations of a model are told apart.
2. **Juku's exam.** A fixed, model-independent evaluation built from the
   record: fact questions, package eval sets, OS-skill and tool-use tasks,
   the user's rated examples. Run on the old and the new model, it shows
   what the new model already knows (skip it) and what it lacks (the
   migration curriculum), and later shows whether the migration worked.
3. **Distillation before the switch.** While the old model is still loaded,
   it answers the curriculum's questions (and its replay prompts); the
   answers are stored as text in the record. Text works across any two
   models (sequence-level distillation). Models with the same tokenizer
   (the Qwen3 family) can also use the teacher's top-k token probabilities,
   which teach more per example.
4. **Lessons, not just data.** Corrections ("llm bad", a user's fix),
   failures and what fixed them are kept as short lessons in the record,
   so a new model is trained on them too.

Worth doing now: only the part that prevents loss (per-model progress,
done). The rest is built with the first model change, probably the MoE
teacher below.

### 9. Models larger than RAM (evaluation, 2026-12-09)

The limit is not compute but bytes per token: a weight that is not in RAM
has to come from the SSD for every token that uses it. The EliteDesk's SATA
SSD reads at most about 0.5 GB/s (SATA III; our AHCI driver's real rate is
still to be measured), RAM about 25-30 GB/s. Estimates for 12 GB of RAM
(about 9 GB left for weights):

| Model (Q4) | File | Read per token | Not in RAM | Estimate |
|---|---|---|---|---|
| Dense 60 GB (about 110B) | 60 GB | 60 GB | about 51 GB | about 100 s per token: unusable |
| Qwen3-30B-A3B (MoE, 128 experts, 8 active) | about 18.6 GB | about 2 GB | experts partly | about 1 token/s; all in RAM with 32 GB: about 6 tokens/s |
| Qwen3-Next-80B-A3B (512 experts, 10 active, linear attention) | about 45 GB | about 1.5 GB | most experts | about 0.5 tokens/s, plus new attention kernels |
| GPT-OSS-120B (MXFP4, 5.1B active) | about 63 GB | about 3 GB | most experts | about 0.2 tokens/s, plus MXFP4 and sliding-window attention |

Conclusions:

* **Dense models larger than RAM are not worth it** on this machine:
  streaming layer by layer cannot beat the SSD's bandwidth, and prefetching
  only hides compute time, which is small by comparison.
* **MoE models are.** Only a few experts are used per token, usage is
  skewed, and a usage-driven expert cache in RAM turns most reads into hits.
  Qwen3-30B-A3B is the right first target: same tokenizer and nearly the
  same architecture as today's Qwen3-4B (attention is unchanged; the FFN
  becomes a router plus experts), so it can teach the 4B token by token.
* **Throughput, not latency.** A slow model is useful as an overnight
  teacher: generating for many questions at once shares each expert read
  among all of them (the FlexGen idea), so the SSD cost per answer falls
  with the batch size. Interactive chat stays on the fast model.
* **The cheapest speed-up is RAM.** The 800 G2 DM takes 2 x 16 GB DDR4
  SO-DIMMs; with 32 GB, Qwen3-30B-A3B fits completely and runs at about 4B
  speed (it reads about 2 GB per token, like the 4B).

Plan, after Wi-Fi and video, in this order: (1) measure the AHCI read rate
with deep queues (NCQ) and large requests; (2) `qwen3moe` in the engine
(router, experts as separate tensors, batched expert GEMMs); (3) a weight
residency manager in the kernel: weights addressed by tensor and expert,
resident set chosen by measured usage (frequency plus recency), budgeted
against the rest of the system, asynchronous reads on the service core
with double buffering; (4) teacher mode at night: batch generation for
Juku's curriculum, answers saved to the record, the 4B trained on them; (5)
a router that picks the model by task difficulty and free resources.
Speculative work (predicting the next layer's experts as PowerInfer
predicts active neurons, LLM in a Flash's row-column bundling) only once the
simple cache is measured.

### 10. Intelligence per watt: a cascade, Juhans as profiles (plan, 2026-12-09)

Goal: the most correct answers and finished tasks per watt-hour on small
hardware, not the biggest model. Measured costs on the EliteDesk set the
frame: a reflex answer costs nothing measurable; a 200-token answer from the
4B takes about 30 s at about 25 W (about 0.2 Wh); a training pass over a
large package takes days. So the cheapest reliable path should answer, and
the model should run only when it adds something.

**Measure first.** Every request records which tier answered, energy (RAPL
package energy, which AI-OS already reads), latency and the outcome (user
rating, a test that passed, a fact confirmed). Learning Center shows Wh per
successful task, the share solved without a language model, and the same
per specialist. Every later step must move these numbers.

**The cascade** (cheapest first, escalate on low confidence or failed
verification):

0. Reflexes, executable skills, calculators and symbolic tools (exist in
   part: reflexes, calculator, system_info).
1. Memory: retrieval over facts and documents (exists for facts), a semantic
   answer cache for questions that do not depend on time.
2. The local model with the right specialist's context, tools and adapter.
3. A larger local teacher (the MoE model of decision 9) offline at night.
4. Claude, when connected and allowed.

**Juhans: yes, but as data, not as 100 talking agents.** A Juhan is a
profile in a model-independent registry (decision 8): role, routing
description, retrieval scope (its documents and facts), tools and
permissions, skill library, curriculum sources, eval set, optional LoRA
adapter, history. A native router (keywords, embeddings, past success)
picks one Juhan per request, and the local model answers once with that
Juhan's context. Rejected: agents that talk to each other through the model
for every request. On one 4B model each hand-off costs a full prompt and an
answer (prompt processing about 19 tokens/s, generation 6-8), and errors
compound in small models; three calls cost three times the energy for a
less reliable answer. Juku itself plans only multi-step tasks, calling
Juhans like tools. Also rejected: 100 predefined Juhans. A Juhan without
an eval set cannot show that it helps, and near-duplicate profiles make
routing worse. Start with about 10, each with an eval set: AI-OS/kernel,
Rust, JavaScript/web, mathematics, networking, electronics/hardware,
Estonian language, research (web and Wikipedia), testing, general. Juku
proposes new ones from routing misses and failed tasks; a Juhan that does
not beat the general one on its eval set is merged or archived.

**Learning: verified examples, skills over weights.**
* Facts belong in retrieval, not in weights: retrieval is exact, instant
  and survives a model change. LoRA training goes to skills, language and
  tool use, where retrieval cannot help. (Today's fact training stays until
  measurement shows which is better per Wh.)
* Executable skills: a task solved once (a conversion, a data transform, a
  system query) becomes a QuickJS function with tests, run in a sandbox with
  limited capabilities and offered to the router as a tool. Reused only
  while its tests pass.
* Open-source learning starts where results can be verified inside AI-OS:
  JavaScript (QuickJS runs Test262 and MDN examples natively), then AI-OS's
  own code and tests. Commits that fix a bug together with a test are the
  best examples. Rules: permissive licences only, provenance kept with
  every example, eval sets split by time and by repository (no
  contamination), code from the web never runs outside the sandbox. At
  about 500k training tokens a day, curation and teacher-written examples
  (Claude, later the MoE teacher) are worth more per Wh than raw repositories.

**Model-level efficiency, judged by Wh:**
* Speculative decoding with Qwen3-0.6B as the draft model (same tokenizer):
  generation is limited by memory bandwidth, the draft reads about a quarter
  of the bytes, verifying several tokens costs about one pass; expected
  1.5-2x tokens per joule. Worth doing. Prompt-lookup drafting (from the
  context itself) is free and comes first.
* Prompt and KV caches per Juhan (about 190 MB per 1,300-token prefix for
  the 4B), conversation reuse: worth it.
* MoE (decision 9): a 30B-A3B model costs about the same energy per token as
  the 4B and is much stronger. With 32 GB of RAM this is likely the largest
  single gain in intelligence per watt, larger than any number of Juhans on
  the 4B.
* Deferred: BitNet and state-space models (no open model at Qwen3-4B's
  quality with Estonian and tool use; AI-OS will not pretrain one), pruning
  and unstructured sparsity (no speed-up on CPUs), lower than 4-bit weights
  (quality loss larger than the gain).

Order: (1) the measurement layer; (2) Juhan registry and native router with
about 10 profiles and their eval sets, retrieval scopes and a semantic
cache; (3) prompt-lookup then speculative decoding; (4) executable skill
library; (5) verified learning from JavaScript sources; (6) the MoE teacher
and model migration (decisions 8 and 9).

## Milestones

| # | Milestone | Contents |
|---|---|---|
| 1 | Remote development (done) | Port 7700 service, pairing, screenshots, hot deploy with rollback, `tools/aios`, `CLAUDE.md` |
| 2 | Persistence | AHCI driver and `make persist` (done, verified on the EliteDesk); NVMe driver; object store on a data partition; journal, logs and conversations survive reboots |
| 3 | Desktop (first version done: compositor, windows, dock, USB mouse, Files, Notes, Calculator, Monitor) | Native Intel display: native resolution done (plane + scaler); next: page flipping/vsync and full modesetting, USB hubs, HID mouse/keyboard (report-descriptor parsing), PS/2 mouse; compositor with surfaces, cursor, damage tracking; UI toolkit (layout, text editing, scrolling, theming) |
| 4 | App runtime | Wasm interpreter + capability API (surfaces, input, storage, network); app launcher; first apps: terminal, file manager, calculator |
| 5 | Creative and office | Text/document editor (rich text, styles, export to .docx/PDF), spreadsheet (formula engine, charts, .xlsx import/export), paint (layers, brushes, selections), all AI-addressable |
| 6 | Media | Intel HDA audio, PNG/JPEG/WebP, Opus/AAC, VP9/AV1 software decode, video player, YouTube client |
| 7 | Web | Reader browser with full CA root store, images, POST forms, cookies, history, bookmarks, password vault (done); styled view from page CSS: fonts, cascade, block/inline/float/flex/grid/table layout (done); JavaScript with a DOM and ES modules, scripts on a service core (done); SVG (done); next: `<video>` |
| 7b | Native AI (first version done) | Own inference engine and training (LoRA), gated continual learning, memory, Learning Center ([AI_ENGINE.md](AI_ENGINE.md)); next: f16 KV cache, Q4_K kernels for 1.7B/4B models, semantic retrieval, web research into unverified facts, engine memory isolation, from-scratch pretraining |
| 7d | Wi-Fi (started, [WIFI.md](WIFI.md)) | Intel 8260/3165 M.2 card: WPA2 supplicant and 802.11 frames done and host-tested; PCIe transport, firmware upload, scan, connect and the network interface on the EliteDesk |
| 7c | Self-managing AI (started, see decision 7) | Training packages with resumable background learning (done); service core yields to pages while in use (done); faster training kernels; resource governor and hardware profile; engine isolation; research queue; Learning Center as control panel |
| 8 | Native coding agent | Claude Code-style environment over the object store and Wasm toolchain; then the Node compatibility layer |
| 9 | Games | Small native titles on the toolkit; later a Wasm game API with audio and gamepad |
| ∞ | Optimisation | Wasm→x86-64 compiler, interrupts instead of polling (MSI-X), per-core work placement by the AI, GPU compute (postponed: see decision 7) |

Across all milestones: the AI has a live model of the system, every change is
bounded and journaled, and each step is measured on the real EliteDesk.
