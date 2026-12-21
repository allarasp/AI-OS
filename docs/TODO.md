# To do: the smaller things

Small jobs that big jobs leave behind, so they are not forgotten. Big
plans and their order live in [ROADMAP.md](ROADMAP.md); this list is for
the follow-ups, gaps and known rough edges.

How it is kept (see CLAUDE.md):
- Read before designing or starting a larger job: something here may
  belong in it.
- When a job leaves a loose end, add one line: what, why, where it came
  from (date or commit).
- When an item is done, delete it (the commit message says so; git keeps
  the history). If it grows into a project, move it to ROADMAP.md.
- Never write secrets here: no passwords, keys, network names, addresses.

## Wi-Fi ([WIFI.md](WIFI.md))

- **A-MPDU aggregation** (the biggest speed gain): TX block-ack sessions
  as initiator (ADDBA request, aggregation queues in the scheduler) and RX
  sessions (accept the AP's ADDBA, reorder buffer). Today requests are
  declined and every frame goes alone. (2026-12-10, step 7)
- **A speed test**: `wifi speed` (TCP download over Wi-Fi from the LAN and
  from the internet) to measure aggregation and rate control. (2026-12-10)
- **40 MHz and 802.11ac (VHT 80 MHz)** on 5 GHz. (2026-12-10)
- **Link loss**: missed-beacon notifications are only counted; after N in
  a row, treat the link as lost and reconnect. Test the reconnect path
  (backoff) on purpose. (2026-12-10)
- **Roaming**: the home network has two access points (2.4 GHz channels 6
  and 11); join the strongest, move when the signal gets weak. (2026-12-10)
- **Group rekey** not yet seen live (routers rekey about hourly): check
  after a long run that `wifi` still passes traffic. (2026-12-10)
- **Power saving**: the card runs without power save (CAM); measure the
  watts, then try firmware power management. (2026-12-10)
- **Scan while connected** ends the link today; needs a background scan
  (scan with the aux station while the MAC context stays). (2026-12-10)
- **Active scan** (probe requests) to find hidden networks. (2026-12-10)
- **Rate ladder** ignores the AP's supported/basic rate set and the CCK
  rates 2, 5.5, 11 Mbit/s. (2026-12-10)
- **Regulatory**: the MCC answer prints domain "00" and status 0x4 for
  "EE": check the response format (v1 vs v8). (2026-12-10)
- **WPA3-Personal (SAE)** with protected management frames (802.11w).
- **`wifi join` in the shell** cannot take network names with spaces (the
  Settings window can). (2026-12-10)
- **Firmware**: read LICENCE.iwlwifi_firmware; then let AI-OS fetch
  `iwlwifi-3168-29.ucode` itself over HTTPS instead of `tools/aios put`.

## Juku (from the test ride and audit, 2026-12-10)

- **Juku's exam, next parts**: today it is the 48 OS-skills cases. Add
  the package exam questions (graded by key facts) and the user's rated
  answers, and a few AI-OS how-to questions, so knowledge counts as well
  as tool use (ROADMAP decision 8). Also run the exam before a new version
  is made active, not after (today a worse version is active for about
  10 minutes until its exam ends). An exam in progress is kept in memory
  only: a reboot or deploy starts that version's exam again. (2026-12-11)
- **Adapter speed**: with adapter v15 active, chat generation runs at
  5.6-6.4 tok/s and prompts at 14-18 tok/s; without it (`llm bench`) 8.4
  and 24.4. Rank 8 is about 1% of the work, so the cost comes from how it
  runs: `Lora::down` is single-threaded for generation, each
  projection is a separate pool dispatch (7 per layer), and prompts
  transpose and allocate A and B on every call (`engine/src/train.rs`).
  Pre-transpose at load (frozen copies for inference), fuse the down step
  into one parallel job per layer. Goal: under 5% slower than the base.
- **Learning blocks questions**: the replay phase of a learning run (48
  generations) does not check `stop_wanted()`, so a question waited about
  2.5 min. Check between replay prompts and between training steps.
- **KV prefix lost after learning**: the first question after a learning
  run reprocessed 2351 tokens (system prompt and history, about 140 s).
  Keep the system prompt's KV prefix (`save_prefix`) and restore it.
- **Repetition**: twice an answer copied the previous answer word for
  word ("How do I connect to Wi-Fi?" got the end of "Mis on AI-OS?").
  Add a guard (n-gram overlap with the last assistant turn: retry with a
  repetition penalty or without that turn).
- **Manual answers still slip**: with the manual retrieved, the how-to
  answers are right, but Juku still adds details of its own ("Settings >
  System > CPU settings" for turbo; "made in a 1980s Estonian school").
  Test with Juku's exam knowledge part, then teach "only what the memory
  says" for how-tos. (2026-12-11)
- **Lessons**: `llm bad` plus the user's correction should become a
  `lesson` record (kind exists, nothing writes it yet), retrieved with
  similar questions and trained. (2026-12-11)
- **`llm bench --adapter`**: the benchmark measures the base model only;
  report both, so the adapter's cost is visible.
- **NVMe driver** (ROADMAP "Later").
- **Bluetooth / BLE**: the AC 3168 also has Bluetooth 4.2 (a USB device
  behind the xHCI; needs Intel's Bluetooth firmware loading), then BLE.
  Coexistence with Wi-Fi is already configured (BT_CONFIG). (2026-12-10)

## Juhans (phase C, 2026-12-11)

- Harder test sets for rust, math and research: General already scores
  96-100 on them, so they cannot show whether the role helps.
- The testing Juhan is archived (71 vs General 79): rewrite its role
  (less checklist, more "reproduce, then one failing test") and measure
  again, or merge it into rust.
- Juhan evaluation on the device (like the exam, at idle) instead of only
  `aiengine juhans` on the PC; then Juku may archive and restore Juhans
  itself (decision 10).
- Embedding routing only if keyword routing measures poorly on real
  requests (`llm juhans` shows each Juhan's requests and ratings).
- The Estonian Juhan's own adapter (decision 10: the first use of adapter
  training for language). (Its dictionary is done: the engine's Wiktionary
  table, 2026-12-13.)

## Juhan engines (2026-12-13, docs/JUHAN_ENGINES.md)

- Engines (and skills) answer only with a model loaded: `Req::Chat` stops
  at "no model loaded" before any tier. A model-free path would make the
  exact answers work on the smallest machines too.
- Research check: citations must come from the pages the tools read; needs
  the tool results in check()'s ctx (today it gets the question and the
  answer only).
- Routing: 90 of the 155 benchmark questions reach their own Juhan
  (`cargo test juhan_bench_routing -- --nocapture` lists the misses;
  research 0/15). The engines no longer depend on it (capability
  dispatch), but the model's role prompt does.
- The AI-OS guide answers "which command" questions from the manual only
  when two rare words match; single words ("disks", "journal") are refused
  because they also gave wrong answers ("clock" → CPU clocks). Per-command
  descriptions of the `llm`/`learn` subcommands would let it answer those.
- Estonian: a case question in context ("kollane maja või kollase maja,
  kui küsime: mille ees?") is not answered; the engine knows the forms but
  not which case a question word asks for.
- Measure the fixes made after the 0d89503 run on the machine (private
  address, "mooduli", VAT rate, manual retrieval).
- Estonian: full verb conjugation (all persons, conditional, quotative)
  from the same Wiktionary extract; the comma rule is a heuristic, measure
  it on real text.
- Engines as tools the model can call (`ask_engine`) for parts of a larger
  question, not only whole questions.

## From the user's tests (2026-12-19)

- Juku answers Estonian requests in English after reading an English or
  mixed page (the pancake recipe); the answer language should follow the
  question, also after tools.
- A recipe saved from a page listed kitchen tools as ingredients: the
  model's reading of pages is weak; a page-to-recipe/structured extract
  (like the engines) would be more reliable than the model's summary.
- The model sometimes asks a needless follow-up ("Kas soovite, et ma
  avaksin ...?") after doing the task.

## Knowledge packages (2026-12-19, docs/KNOWLEDGE_PACKAGES.md)

- **Program recipes cost a second generation** (the program, then the
  answer): measured median 57 s per exam question with the reasoning
  package vs 28 s without. Maybe skip the answer pass when the program's
  output is a single number and the recipe says so. (2026-12-19)
- **Per-recipe stats in `learn show`**: the exam TSV already records the
  tools (recipe id) per question; show which recipes win and which lose.
  (2026-12-19)
- **Re-measure the reasoning package** after the empty-answer fix: exam
  1 was 63 -> 79 of 94 (7 losses, all a program then a garbled tool
  round); with tools barred after a program, exam 2 was 63 -> 81 (final
  36 -> 47 of 56), but 4 answers came out empty (the model ended at once
  when its wanted tool call was banned). Now the first token cannot end
  the answer and an empty answer falls back to the program's output.
  (2026-12-19)
- **Subscript digits in answers**: "Answer: 10,00₀" and "1000₀" seen twice
  in exam 2 (the last 0 as U+2080). Find where it comes from (sampler,
  foreign-script mask, prompt lookup) rather than patching the text.
  (2026-12-19)
- **work-together recipe**: the printer question (24 and 16 pages per
  minute) got a program that mixed rates and times; add an example with
  rates in units per minute, not jobs per hour. (2026-12-19)
- **Packages from other AIs**: try the prompt in KNOWLEDGE_PACKAGES.md on
  one topic (Estonian grammar or home electrics) and see what needs
  fixing in the format or the prompt. (2026-12-19)
- **Recipe matching is by words**: a new phrasing ("A bakery sells rolls
  at 4 for €1.40...") ties three recipes at 25% and gets none. Match by
  meaning with the model's embeddings (recipes embedded at load, the
  question once), BM25 as the fallback. (2026-12-19)
- **Library passages compete for the prompt** with the manual and memory
  facts: no budget across them yet. (2026-12-19)

## Speculative decoding (phase D, 2026-12-12)

- A draft model that predicts Juku well: Qwen3-0.6B kept 44% of guesses
  and gave 0.98x. Distil one from Juku's own answers (episodes rated good,
  the exam's practice), or train a few extra heads on the 4B (Medusa-like);
  measure with `aiengine spec --draft`.
- Prompt lookup saves time, not energy (1.05 vs 1.06 Wh on 12 cases):
  find where the check passes spend (k guesses cost more than the weight
  reads predict) before longer guesses.
- Q4_K/Q6_K/Q8_0 are exact alone vs batched; other weight types (Q5_K,
  F16 models) are not checked yet (`aiengine batchdiff <model>`).

## Skills (phase E, 2026-12-12)

- Skills made in chat fail mostly on the model's own expected numbers:
  let save_skill compute an expected value with calculate first, or offer
  the user "run() gives 22.9 for 70 kg / 175 cm: keep it?".
- Learned skills match only the exact wording of their shape: merge
  shapes that differ in a word ("what is"/"what's"), and an Estonian
  shape with an English one when run() gives the same numbers.
- Skills used rarely or rated bad (an episode of tier skill rated bad)
  should be archived by the daily sweep, like facts.
- The repetition guard (decoding): the model repeated a regex fragment
  until the token limit when writing a whole skill.
- math.js for skills too (a skill may call math.evaluate), once a skill
  needs it.
- A learned skill's wording is not checked, only its numbers: the first
  one (poweranswer) says "5 korda 4 korda on 625" in Estonian. Check the
  Estonian sentence (the Estonian Juhan, or a fixed template per language).

## Learning from verified results (phase F, 2026-12-12)

- Fact learning's retention budget (+0.10 nats on the model's own replay
  answers) rejects every run since v17 (v18-v23; on the PC with
  Qwen3-0.6B too): recalibrate it (compare with the exam, or measure
  retention on held-out exam cases), so facts can be learned again. The
  repetition after every boot is fixed (2026-12-13).
- Practice material that teaches: train only on repaired solutions and
  harder tasks (v25 trained on 63 first answers got worse, 26 -> 23 of 31);
  sample several solutions (temperature) and train on the shortest
  passing one; fewer tool conversations in the mix, or none.
- Practice training is not checkpointed: a question during the run
  cancels it and the next idle time starts over (as fact learning).
- More verified material: mathematics (answers checked by math.js),
  "what does this print" questions computed in QuickJS, Test262 (BSD) and
  MDN examples (CC0) for JavaScript, AI-OS commands checked by running
  them in a QEMU-like dry run.
- The held-out set has 31 tasks; v4 already solves most of them. Add
  harder tasks (multi-function, parsing, algorithms with edge cases) so
  progress can show; Learning Center page for practice.

## Development tools (flaky)

- test_learnpkg.py "progress after switching back" failed once inside
  test_all.sh (2026-12-11) and passed alone: the 300 s wait for the second
  "resumed" line is too tight under load; find what delays it.

## UI and apps

- **Fonts**: network names in non-Latin scripts show as "????" in
  Settings > Wi-Fi; the font needs more glyphs. (2026-12-10)
- **Settings > Wi-Fi**: the found-networks list shows only the rows that
  fit; make the section scroll. (2026-12-10)
- **Juku's greeting** says "Juku has no model loaded yet" even when the
  model is loaded (seen on the EliteDesk 2026-12-10).

## Development tools

- **`tools/aios`**: one tunnel per machine address; reaching the machine
  at its Wi-Fi address through the tunnel needs a second port or a
  per-host tunnel. (2026-12-10)
- **`tools/aios tap`** as a shortcut for `run "tap X Y"`. (2026-12-10)

## Core Breach (the shooter game, 2026-12-19)

- **Mouse look up/down**: the mouse turns left/right only; looking up and
  down would shift the horizon (y-shearing). (2026-12-19)
- **Sounds cut each other**: the HDA queue plays one stream, so each sound
  stops the last. Mix short effects into the queue instead. (2026-12-19)
- **More levels**: the maps are ASCII in `ui/apps/breach.rs`; a level file
  format (/aios/games/breach/*.txt) would let users and Juku make levels.
  (2026-12-19)
- **Alexi talu and Core Breach on more cores** (2026-12-20): core lending
  (`sys::lend`: AI workers and free cores take strips of a frame while a
  game is in front) is used by Alexi kalapüük only; the farm's ray loop
  and the shooter could split their columns with `lend::par` the same way
  and call `lend::want` from `set_focus`.
- **Alexi kalapüük: more** (2026-12-20): the game shipped with 11 fish, a
  boat, shop, tasks and the boss. Ideas the son may ask for next: weather
  (rain rings, wind waves, fog mornings), ice fishing in winter, a
  fishing contest with Ants, a trophy wall in the cabin, net fishing for
  bait. The picture size adapts (34-100% of the window, aim ~30 fps); at
  full screen on the EliteDesk it runs at about 75%: the land march
  (`render::terrain`) is most of the frame and is the next thing to speed
  up.
- **USB port 7 on the EliteDesk** (2026-12-21): an internal device there
  never answers GET_DESCRIPTOR (probably the AC 3168's Bluetooth); setup
  now retries 5 times (~11 s after boot, each try stalls the UI ~0.5 s)
  and gives up. Find out what it is and skip it, or move USB setup off the
  UI core. (The same day: the Dell keyboard sometimes misses SET_ADDRESS
  at boot: retries and hot-plug fixed the dead keyboard/mouse.)
- **Remote keys**: `tools/aios keys` sends F1-F12 as '\ue011'..'\ue01c'
  (2026-12-20); the arrow codes were garbled before that day (the shell
  passed real characters, which were re-read as Latin-1): fixed in the tool.

