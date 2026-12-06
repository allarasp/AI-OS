# AI-OS local AI, version 2: design

Status, 2026-12-06: steps 1-4 built and measured on the EliteDesk; steps
5-6 built, training and results in "Teaching it the OS" below.

| Step | Status | Measured |
|---|---|---|
| 1. reading speed | done | 10.6 -> 14.5 tok/s (EliteDesk, 4B) |
| 2. system prompt cache on disk | done | ready 11 s after boot (was ~2 min) |
| 3. reflexes | done | 0-10 ms for apps, sums, notes, time, system facts; weather 1.5-3 s |
| 4. memory: recall, home place, reply language | done | |
| 5. OS-skill data and benchmark | done | `tools/os_skills_gen.py`, `engine/data/os_skills/bench.jsonl` |
| 6. prefix-KV training, OS-skill adapter | done, shipped as v4 | tool 81% -> 96%, arguments 72% -> 94% (see "Result") |
| 7. shorter system prompt | open | |

## Why a new design

Version 1 sends every request through one general model (Qwen3-4B-2507
abliterated, Q4_K_M). Measured on the EliteDesk 800 G2 (i5-6500T, 3 AI
cores):

| | |
|---|---|
| reading (prompt) | 10 tok/s |
| writing (generation) | 4.4 tok/s |
| system prompt after boot | 1313 tokens, 2 minutes |
| "open paint", "5*60*31" | 10-30 s |
| a recipe from the web | about 2.5 minutes |
| RAM | 2381 MB model + 590 MB KV cache |

The model is good enough; the system around it wastes it. A brain runs on
about 20 W because it does not use all of itself for everything:
specialised parts work in parallel, most of it is quiet at any moment,
reflexes handle routine things, new experiences are stored at once and
consolidated during sleep. Version 2 copies that structure.

## The layers

```
 user text
    |
 1. REFLEX ------- certain and simple? --> run the action, reply from a
    |                                        template (EN/ET), < 1 s
    | not certain
 2. MEMORY ------- recall: facts, earlier exchanges, Claude's answers,
    |               the user's preferences (language, places, names)
 3. THINKER ------ Qwen3-4B + OS-skill adapter, tools, guard rails
    |
 4. SLEEP -------- when idle: consolidate memory, train the personal
                   adapter, precompute (system prompt cache)
```

### 1. Reflex layer (new)

Routine OS commands do not need a language model. A rule layer recognises
requests it is certain about and acts at once:

- open an app or a file ("open paint", "ava märkmed", "open the file you made")
- calculate ("5*60*31", "kui palju on 17 korda 23")
- notes ("make a note: ...", "tee märge: ...")
- time and date, system facts (CPU, RAM, temperature, IP address)
- weather for a named place ("weather in Tartu", "mis ilm on Tartus")

It answers from templates in the user's language (English or Estonian,
detected from the text). It only acts when the pattern and every argument
are unambiguous; anything else goes to the thinker. The thinker is told
what the reflex did, so follow-up questions work. Every reflex action is
logged and can be turned off (`ai_reflex=off`).

Goal: most everyday commands under 1 second instead of 10-60 s.

### 2. Memory layer, instant learning (extends v1)

What the old Billy-style chatbots got right: what you say changes the
system immediately. v1 already has facts (`remember`, unconfirmed until
`facts ok N`), the chat log and Claude's answers. v2 adds:

- episodic recall: earlier exchanges in /aios/memory/chats.log are
  searched like facts; the most relevant one or two go into the prompt
  ("last week you asked ...")
- preferences picked up without asking: reply language, home place
  (weather, time), names of things
- corrections apply immediately: "no, I meant Tartu" updates the
  preference and the memory now, not after the next training run

Memory is cheap (no model weights change) and takes effect immediately.

### 3. Thinker: Qwen3-4B with an OS-skill adapter

The 4B stays the thinker. Two changes:

- **OS-skill adapter.** A LoRA adapter trained on a generated dataset of
  AI-OS tasks: which tool for which request, correct arguments, answering
  from tool results, answering in Estonian when asked in Estonian, saying
  "I don't know" instead of inventing. Once the adapter carries this
  behaviour, the system prompt can shrink (shorter tool descriptions, no
  rules list), which makes every request faster.
- **Faster reading** (see Speed).

### 4. Sleep (extends v1)

When the machine is idle:

- the personal adapter trains on confirmed facts and good answers,
  starting from the OS-skill adapter (one adapter in use at a time;
  evaluation gates and rollback as in v1)
- the system prompt's KV cache is saved to disk, so after a reboot the
  model is ready in seconds instead of 2 minutes
- memory housekeeping: duplicate facts, old chat log

## Speed

| Change | Expected gain | Notes |
|---|---|---|
| Matrix kernels for reading: process tokens in blocks that fit the L2 cache, reuse each loaded activation for several weight rows | up to 1.6x reading (llama.cpp's speed on this CPU) | today every weight row re-reads the activations of all tokens from L3/RAM |
| System prompt KV cache saved to disk | boot wait 2 min -> about 1 s | 1313 tokens x 147 KB = 190 MB, read at 360 MB/s |
| Shorter system prompt (after the OS-skill adapter) | less to read at boot and per request | |
| Reflex layer | 10-60 s -> under 1 s for routine commands | |
| Later: 0.6B drafts, 4B verifies (speculative decoding) | 1.5-2x writing | +600 MB RAM; not in this round |

Where the time goes today: writing is limited by memory bandwidth (each
token reads the whole 2.4 GB model; 4.4 tok/s = 10.5 GB/s); reading is
limited by arithmetic, and our kernel is about 1.6x slower than
llama.cpp's on the same CPU.

## Teaching it the OS

### Training data (generated, reproducible)

`engine/data/os_skills/` holds a generator: templates in English and
Estonian for every tool (open, notes, files, calculate, weather, search,
system facts, remember) with varied wording, places, file names and
numbers. Each example is a complete exchange in the real format:
user -> tool call -> tool result -> final answer.

- tool calls and arguments come from the templates (exact by construction)
- final answers come from the 4B itself, generated from the tool results
  and kept only if they pass checks: right language, contains the key
  numbers and names from the result, no invented actions (self-training
  with rejection)
- no Claude output is used as training data (Anthropic's terms restrict
  using outputs to train other models; Claude's answers stay reference
  memory only)

### Training in the real context (prefix-KV training)

The real conversation starts with a 1300-token system prompt. Training
whole sequences that long would need about 9 GB for attention caches. The
system prompt never changes, so v2 treats it as a fixed prefix:

- the system prompt's keys and values are computed once by the base model
  (without adapter)
- each training example (100-300 tokens) attends to that fixed prefix; the
  adapter only learns on the conversation part
- at inference the system prompt is also computed without the adapter (it
  is cached anyway), so training and use see exactly the same thing

### Where it trains

Measured with the current engine: one 4B training step of 175 tokens takes
25 s on the development PC (12 threads, 4.3 GB RAM). The EliteDesk (3 AI
cores) would need about 100 s per step: a 400-step run would take about
11 hours.

- The OS-skill adapter is built on the development PC with `aiengine`
  from the generator (reproducible), tested, and shipped to the device as
  /aios/adapters/os-skills.gguf.
- Personal learning on the device stays small (facts and rated answers,
  dozens of steps) and runs overnight, starting from the OS-skill adapter.

### Measuring it

A fixed benchmark of OS tasks in English and Estonian
(`engine/data/os_skills/bench.jsonl`), never used for training, run with
`aiengine agent` before and after:

- right tool and arguments (%)
- answer in the user's language (%)
- invented actions or facts (count)
- time to answer on the EliteDesk

The adapter is kept only if the benchmark improves and general retention
(the v1 gates) holds.

### Result (2026-12-06)

Training: 172 generated examples; the 4B wrote its own answers, 13 failed
the checks and were dropped; 159 trained for one pass (rank 8, lr 2e-4)
in 94 minutes on the development PC (12 threads). Adapter: 66 MB.

Benchmark (48 tasks, 20 in Estonian, none used for training, greedy):

| | base 4B | 4B + OS skills v1 |
|---|---|---|
| right tool | 81% (39/48) | 96% (46/48) |
| right arguments | 72% (26/36) | 94% (34/36) |
| reply language | 100% | 100% |
| facts in answer | 90% (26/29) | 93% (27/29) |

Fixed: remembering things the user says (0/3 -> 3/3), Estonian requests
for the file manager and notes, searching instead of guessing the current
president, follow-ups ("Aga homme?"). Still wrong: "Kas homme Roomas
sajab?" (searches instead of the weather tool), "Mis failid on märkmete
kaustas?" (opens Notes instead of listing /notes). General-knowledge
questions in the benchmark still pass.

The answers' Estonian is the model's own, so self-training does not
improve its grammar; that needs better Estonian examples.

Installed on the EliteDesk with `llm install /aios/adapters/os-skills-v1.gguf`
(v4 in the registry); personal learning now starts from it.

## Build order

1. Reading speed (kernels), with tests that compare against the scalar
   reference, then the benchmark numbers.
2. System prompt KV cache on disk.
3. Reflex layer, with EN/ET templates.
4. Memory: episodic recall, preferences, reply language.
5. OS-skill dataset generator and benchmark.
6. Prefix-KV training; train on the PC; ship; measure; keep or reject.
7. Shrink the system prompt once the adapter carries the behaviour.

Each step is measured on the EliteDesk and committed separately.

## Not in this round

- training a new model from scratch (not feasible: Qwen3-4B was trained
  on about 36 trillion tokens on thousands of GPUs)
- 1.58-bit (BitNet) models: promising for CPUs, but weaker than the 4B
  and need new kernels; an experiment for later
- speculative decoding: after the reading speed work
