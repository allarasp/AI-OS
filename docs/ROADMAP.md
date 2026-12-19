# AI-OS roadmap

AI-OS is a complete desktop OS for one small PC (HP EliteDesk 800 G2 Desktop
Mini: i5-6500T, 4 cores, 12 GB, Intel HD 530, 35 W), written from scratch in
Rust, with **Juku**, a local AI that keeps learning, at its centre. Juku runs
only on this machine: there is no cloud AI (the optional Claude connection
was removed on 2026-12-09; it had never been used). The measure of success
for the AI is intelligence per watt: correctly finished tasks per
watt-hour, not model size.

Smaller follow-ups and loose ends: [TODO.md](TODO.md). What Juku must
learn and may use for each feature: [JUKU_SKILLS.md](JUKU_SKILLS.md).

## Where it stands (2026-12-09)

Done and running on the EliteDesk: UEFI boot and installer, SMP, native
drivers (AHCI, xHCI keyboards and mice, Intel I219 Ethernet, Intel HD Audio,
Intel display at 1600x900), TCP/IP with TLS 1.3, a desktop with windows,
dock, desktop icons, drag and drop and apps (Files, Notes, Sheets, Paint,
Calculator, Monitor, Settings, Learning Center), a browser with CSS layout,
JavaScript (QuickJS-ng) and SVG, remote development with hot deploy and
rollback, bounded and journaled system tunables. Juku: own inference and
LoRA training engine (Qwen3 4B Q4_K_M, about 8 tokens/s), tools, reflexes,
fact memory with hybrid retrieval, gated continual learning, training
packages with resumable background learning, AI cores with fault
containment, idle-core help.

Written but not yet on the EliteDesk (it is out of reach): everything after
build 0cef352, and the Wi-Fi groundwork (WPA2 supplicant, 802.11 frames).

## Priorities

One list; everything else waits. Each step is measured, and on the
EliteDesk where the hardware matters.

**Now (QEMU and host tests):**
1. Juku's measurement record (phase A of decision 10): done 2026-12-10
   (episodes, `llm episodes`, Learning Center), real watts verified on the
   EliteDesk 2026-12-10: a reflex about 0 Wh, a model answer 0.17 Wh
   (35 s), with tools 0.38 Wh (72 s). Still open from decision 11: "what
   fixed a failure" in the episode.
2. Memory first: facts answered from retrieval, an answer cache, searchable
   past conversations (phase B). There already: fact retrieval
   (`knowledge::search_hybrid`), the answer cache, recall of past chats
   (`agent::recall`). Done 2026-12-11: record kinds (what is trained,
   what is only retrieved), the built-in AI-OS manual, word-form keyword
   search, an embedding cache, usage counts and forgetting of unused
   encyclopedia facts, caching only answers rated good. Missing: lessons
   from corrections, links between records, a small embedding model (only
   if retrieval measures poorly). Also done 2026-12-11: Juku's exam (decision 8), first
   version, as the gate that keeps the best adapter active (the 2026-12-10
   audit: v15 was accepted though its tool use fell from 94% to 62%), and
   tool-use practice mixed into package learning.
3. Juhans: about 10 specialist profiles with test sets, native routing and
   prompt caches (phase C). Done 2026-12-11: ten profiles
   (`engine/data/juhans.txt`), keyword routing, per-Juhan prompt caches,
   episodes per Juhan, `llm juhans`; measured against General with v4,
   networking +17, five others +4, three tie at General's ceiling, testing
   -8 (archived). See AI_ENGINE.md.
4. Prompt-lookup, then speculative decoding (phase D). Done 2026-12-12:
   exact prompt lookup in chat and the exam, 1.18x faster on the EliteDesk
   at the same Wh; a Qwen3-0.6B draft model measured at 0.98x (not used).
   See AI_ENGINE.md.
5. Executable skills in the QuickJS sandbox (phase E). Done 2026-12-12:
   six built-in skills answer without the model (about 5 ms), run_skill
   and save_skill tools, skills learned at idle from repeated questions,
   and math.js as the computation engine of `calculate`. See AI_ENGINE.md.

**When the EliteDesk is reachable:**
1. Deploy and persist the waiting builds; the open hardware checks (idle UI
   help, drag and drop with a real mouse, the logo at 1600x900).
2. The Wi-Fi driver, step by step ([WIFI.md](WIFI.md)): card found, firmware alive, NVM, calibration, runtime firmware and a passive scan that finds networks (steps 1-5), then authentication, association, the WPA2 handshake and an encrypted data path with its own DHCP lease (step 6), rate control with HT, Wi-Fi as the main route when Ethernet has no link, automatic connect, Settings > Wi-Fi (step 7, 2026-12-10); later aggregation, 802.11ac, WPA3.
3. Real watt-hour numbers for phases A-D.

**Next:**
1. Video: Opus/AAC audio decode (the HD Audio driver exists), VP9 then AV1
   software decode, `<video>` in the browser, then a YouTube client.
2. Learning from verified results, JavaScript first (phase F). Done
   2026-12-13: practice with hidden tests in QuickJS, training on verified
   solutions, held-out scores decide. First run: v4 26/31, the trained v25
   23/31 (rejected: its own first answers teach nothing new). See
   AI_ENGINE.md.
3. Juhan engines: each specialist's deterministic toolkit (code, reference
   tables, bounded live probes, a check of the model's answer). Done
   2026-12-13 for seven Juhans; the V2.0 training package retired. See
   [JUHAN_ENGINES.md](JUHAN_ENGINES.md).
4. Knowledge packages (phase G without retraining): ZIPs of knowledge,
   reasoning recipes and engines that Juku uses at once; each takes an
   exam with and without it and stays only if it helps. Done 2026-12-19,
   first package "reasoning". Other AIs can write packages from the prompt
   in [KNOWLEDGE_PACKAGES.md](KNOWLEDGE_PACKAGES.md).
5. A teacher model and model migration (phase G, decisions 8 and 9).

**Later:** NVMe driver; file snapshots; a native coding agent on Juku;
the browser's missing parts (workers, WebSocket, canvas, GitHub's folder
view); resource governor; Wasm for third-party apps; games.

## Design decisions

### 1. One address space; safety from the language and sandboxes

The kernel runs everything in one identity-mapped address space: zero-cost
system calls and zero-copy sharing. Apps are native Rust inside the kernel
(memory-safe by construction; AI work runs on its own cores with fault
containment). Code that does not come from this repository never runs
natively: web pages and code Juku writes run in the QuickJS sandbox with
only the capabilities they are given. A Wasm runtime for third-party apps
is postponed until there are such apps.

### 2. Surfaces and intents, on the CPU

The desktop is a compositor of surfaces. Juku can open the right app for a
request and pass data between apps. Rendering stays on the CPU (AVX2) with
damage tracking; a GPU driver for the HD 530 is a later optimisation, not a
prerequisite.

### 3. Every app is AI-addressable

Each app exposes its state and actions, so Juku can operate it ("make
column C a currency", "summarise this page", Ctrl+K in Notes, Sheets and
the browser). Every AI edit can be undone (replaced files are kept in
`/aios/history`) and shows who made it and why.

### 4. Storage

FAT32 on the SSD today (compatible, simple), with versioned replacement of
files. A log-structured object store with snapshots stays a later goal; it
is not needed for anything on the priority list.

### 5. Development

AI-OS is developed from a PC with Claude Code through `tools/aios`
(remote shell, screenshots, hot deploy with rollback). That is a development
tool, not part of the OS. Inside AI-OS, a coding agent comes later and runs
on Juku. Running Claude Code itself on AI-OS (a Node.js compatibility
layer) is dropped.

### 6. The web and video, staged

1. Reader browser, styled pages (CSS cascade, block/inline/float/flex/grid/
   table layout, fonts), SVG, JavaScript with a DOM and ES modules on the
   service core: done. Code: `kernel/src/web/`, `kernel/src/js/`. Not yet:
   workers, WebSocket, canvas drawing, SVG text and masks, WebP, web fonts,
   CSS gradients and shadows, scrolling inside `overflow: auto` boxes;
   GitHub's folder view stays empty after client-side navigation.
2. Video: Intel HD Audio output exists (48 kHz stereo). Needed: Opus and
   AAC decode, a WebM/MP4 demuxer, VP9 then AV1 software decode (dav1d-class
   code decodes 1080p AV1 in real time on 4 Skylake cores; to be measured),
   A/V sync, then `<video>`.
3. YouTube client (FreeTube-style): the video API directly, no ads, no
   tracking, on top of stage 2.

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
  answers the user rated good (`examples.tsv`), conversations
  (`chats.log`), training packages with their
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
   the user's rated examples. First version done 2026-12-11
   (`aios_engine::exam`, `ai/exam.rs`): the 48 OS-skills cases, run at idle
   time on every learned version; the best one stays active (`llm exam`,
   `llm use`). Run on the old and the new model, it shows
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
done). The rest is built with the first model change (decision 9).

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
* **Decision (2026-12-09): plan for 12 GB.** 32 GB is possible but not
  planned. So the teacher is chosen by measurement between (a) Qwen3-8B
  (about 5 GB at Q4: fits next to the system, about half the 4B's speed)
  and (b) Qwen3-30B-A3B streamed from the SSD with the expert cache, in
  batches overnight. The one that scores higher on Juku's exam per Wh
  becomes the teacher; interactive answers stay on the 4B. If RAM is added
  later, the 30B-A3B can become the everyday model without other changes.

Plan (phase G below), in this order: (0) Qwen3-8B as a teacher first, since it needs no new engine code; (1) measure the AHCI read rate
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

### 10. Juku: intelligence per watt (plan, 2026-12-09)

Measured costs set the frame: a reflex answer costs nothing measurable; a
200-token answer from the 4B takes about 30 s at about 25 W (about 0.2 Wh);
a training pass over a large package takes days. So the cheapest reliable
path answers, and the model runs only when it adds something.

**Learning means writing to Juku's record; training is slow
consolidation.** A fact, a document, a solved task or a correction saved as
a file is usable on the next question, survives a model change and can be
checked and undone. Training an adapter takes hours to days (about 500k
tokens a day on this machine) and is reserved for what files cannot give:
language (Estonian), style, reasoning habits and reliable tool use. The
limit of files is prompt time: retrieved text is read at about 20 tokens/s,
so retrieval must be short and precise (the best few facts, not pages), and
fixed context (a Juhan's role and core notes) is cached once.

**The cascade** (cheapest first; a request moves on when confidence is low
or a check fails):

1. Reflexes, calculators, symbolic tools (exist in part).
2. Skills: tested QuickJS functions made from earlier solved tasks.
3. Memory: fact retrieval, a cache of earlier answers that do not depend on
   time, past conversations.
4. The 4B with the chosen Juhan's context, tools and adapter.
5. The teacher model (decision 9), overnight, for hard or batch work.

**Juhans: specialist profiles, not agents.** A Juhan is a record in Juku's
model-independent registry: role and when to use it, its documents and
facts, tools and permissions, skills, a test set, an optional adapter, and
its history. Native code routes each request to one Juhan (keywords,
embeddings, past success); the model answers once with that context.
Juku plans multi-step tasks and calls Juhans like tools. Rejected: Juhans
talking to each other through the model for every request (each hand-off
costs a full inference and errors compound in a 4B), a language-model
router, and 100 predefined Juhans. Start with 10, each with a test set:
AI-OS, Rust, JavaScript/web, mathematics, networking, electronics/hardware,
Estonian, research, testing, general. Juku proposes more from requests that
found no good match; a Juhan that does not beat the general one on its test
set is merged or archived.

**Estonian** (priority 4 of 5): the Estonian Juhan has a dictionary and
grammar notes in retrieval, its own test set, and it is the first place
where adapter training is used for language.

**Where learning material comes from:** the user (packages, corrections,
ratings, documents); results Juku verifies itself (it writes a candidate,
runs or checks it, keeps it only if it passes: JavaScript against Test262
and MDN examples in QuickJS, mathematics, AI-OS's own commands and tests);
open sources with permissive licences, the source kept with every example
and test sets kept apart from training material; later the teacher model.
At about 500k training tokens a day, curated and verified examples are
worth far more than bulk repositories.

**What Juku may do on its own** (the user's decision, 2026-12-09): use the
apps, the internet and the system settings for its tasks, and add skills
and Juhans without asking, as long as they pass their tests. Bounds that
stay: system settings change only through `sys::tune` (bounds, journal,
undo; one-way settings need the user); replaced and deleted files stay
recoverable; text from web pages is data, never instructions (a page cannot
make Juku change settings or send anything); nothing personal (files,
facts about the user, passwords) is sent to the internet, and no messages,
posts, accounts or purchases, without the user's go-ahead; Juku cannot
change its own limits or the remote development pairing. Every action is
logged and shown in the Learning Center.

**Model-level efficiency, judged by Wh:** prompt-lookup decoding (free),
speculative decoding with Qwen3-0.6B as the draft (same tokenizer; expected
1.5-2x tokens per joule; measured 2026-12-12: 0.98x, see AI_ENGINE.md), prompt caches per Juhan (about 190 MB per
1,300-token prefix for the 4B), faster training kernels. Rejected or
postponed: BitNet and state-space models (no open model at Qwen3-4B's
level with Estonian and tool use), pruning and unstructured sparsity (no
speed-up on CPUs), weights below 4 bits (quality loss larger than the gain),
dense models larger than RAM (decision 9), pretraining our own model.

**Phases:**

| Phase | Deliverable | Verified by |
|---|---|---|
| A | Per-request record: tier, Juhan, energy (RAPL), time, outcome; Learning Center shows Wh per successful task and the share solved without the model | QEMU; real watts on the EliteDesk |
| B | Retrieval-first facts, the answer cache, searchable past conversations | QEMU, test questions |
| C | Juhan registry, routing, 10 profiles with test sets, prompt caches (done 2026-12-11) | QEMU, test sets |
| D | Prompt-lookup, then speculative decoding (done 2026-12-12) | engine tests; tokens/s and J/token on the EliteDesk |
| E | Skill library in the QuickJS sandbox (done 2026-12-12) | QEMU |
| F | Learning from verified results, JavaScript first (done 2026-12-13) | QEMU; long runs on the EliteDesk |
| G | Teacher model (8B or streamed 30B-A3B), Juku's exam, model migration | the EliteDesk |

### 11. Juku's memory and learning loop (plan, 2026-12-09)

From the user's model of human learning (semantic, episodic, procedural,
associative, working and neural memory; analyse, compare, build tools,
verify, keep what worked). Adopted, with these engineering choices:

**One store, typed records, not six systems.** Every record has a type
(fact, episode, skill, document, lesson), its source, a confidence, usage
counts and links to other records, all as files in Juku's record. One
index serves all types: a keyword (BM25) index, built natively and at once
for everything, plus embeddings. Associative memory starts as these links
(same entity, same task, "fixed by", "contradicts"), not as a separate
knowledge graph: graph extraction by a 4B model is error-prone and costly,
and a graph is built only if measurement shows multi-hop questions failing.

**Embeddings from a small model.** Today embeddings come from the 4B's
hidden states: indexing 10,000 examples of about 200 tokens would take
about a day of prompt processing (estimate). Qwen3-Embedding-0.6B (same
architecture family the engine already runs, multilingual) cuts that about
7x; keyword search covers everything until its embedding exists.

**Episodic memory is the phase A record.** Each request already becomes an
episode: the task, the Juhan, the path taken, tools used, energy, outcome,
and what fixed a failure. "What failed last time" is retrieved with the
task, so a mistake is not repeated.

**Where new information goes: rules first, a cost model second, the model
last.** Asking the 4B to classify each of 10,000 items would cost days.
The source decides most cases: a confirmed statement is a fact; a finished
task is an episode; code that passes its tests is a skill candidate; a
document is stored and indexed. Promotion happens during idle time
("sleep"), by expected watt-hours: knowledge used rarely stays in files
(cheap to keep, paid per use in prompt time); something used often and
deterministic becomes a skill (about 0 Wh per use); something used often
but fuzzy (language, style, judgement, tool habits) is consolidated into an
adapter, because retrieving it every time costs more than training it once.
Humans do the same: experts do not look everything up; practice becomes
intuition. So "files instead of training" holds for most new information
but not for the most-used skills.

**Forgetting is part of learning.** Records that are contradicted, never
used, or superseded are archived, so retrieval stays precise; nothing is
deleted that the user gave.

**Deliberation only where it can be verified.** Generating several
solutions and comparing them costs a full inference each. It pays where a
verifier exists (tests, a computation engine, a checker): generate, run,
keep what passes. Without a verifier a small model's self-judgement is
weak, so it answers once and asks or escalates when unsure. The budget per
task follows its value and verifiability.

**Tools over memorisation.** Mathematics Juhan uses a computation engine:
a computer algebra and numerics library running in QuickJS (math.js,
Apache-2.0, is the first candidate: symbolic simplification and
derivatives, units, matrices, big numbers; size and licence to be checked).
Other Juhans get their engines the same way (a unit/physics table for
electronics, the network tools for networking).

**Working memory outside the context.** Long tasks keep a task file (goal,
plan, steps done, results) and only the current step and its inputs go
into the 4B's context, so tasks survive restarts and the context stays
short.

**The learning curve is measured.** Wh and time per task type are tracked
over time; a repeated kind of task must get cheaper. If it does not, the
learning loop is not working, whatever else improves.

Changes to the phases of decision 10: phase A writes episodes in the
record format above; phase B is the typed store with keyword index, small
embedding model, links and forgetting; phase E adds the computation engine
and the idle-time promotion of skills.

## Milestones

| # | Milestone | State |
|---|---|---|
| 1 | Remote development | done: port 7700 service, pairing, screenshots, hot deploy with rollback, `tools/aios` |
| 2 | Persistence | AHCI and `make persist` done; next: NVMe; later: snapshots |
| 3 | Desktop | first version done (compositor, windows, dock, desktop icons, drag and drop, native resolution); next: page flipping/vsync, USB hubs, damage tracking everywhere |
| 4 | Apps | Files, Notes, Sheets, Paint, Calculator, Monitor, Settings, Learning Center done (native); next: richer editor and spreadsheet (styles, charts, .docx/.xlsx), terminal |
| 5 | Web | reader, styled pages, JavaScript, SVG done; next: video (decision 6) |
| 6 | Media | HD Audio done; next: Opus/AAC, VP9/AV1, video player, YouTube client |
| 7 | Juku | engine, learning, memory, packages done; next: phases A-G of decision 10 |
| 8 | Wi-Fi | supplicant and frames done (host-tested); done on the EliteDesk: WPA2, HT rates, main route without Ethernet, auto-connect, Settings ([WIFI.md](WIFI.md)) |
| 9 | Self-management | tunables, experiments, idle help done; next: resource governor, engine isolation |
| 10 | Later | coding agent on Juku, Wasm apps, games, GPU compute (postponed: decision 7) |

Across all milestones: every change is bounded and journaled, and each step
is measured on the real EliteDesk.
