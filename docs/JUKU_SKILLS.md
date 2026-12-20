# What Juku should know and may use

Every feature of AI-OS that a person can use is something Juku should be
able to explain, and maybe operate. This list keeps that in step with the
system: each new app, setting, command or tool gets an entry, and the
entry says what Juku must learn and what it may do.

How it is kept (see CLAUDE.md):
- When a user-visible feature lands, add or update its entry in the same
  commit, and its line in the built-in manual
  (`engine/data/aios_manual.txt`), which Juku retrieves when asked.
- Three questions per entry: **teach** (facts and examples for its
  training data, `engine/data/`), **tool** (a function Juku may call, with
  its bounds), **permission** (allowed / ask the user first / never).
- When a part is done, mark it done in the entry. Delete the entry only
  when the feature is gone.
- Secrets never reach Juku: the Wi-Fi keys folder is already closed to
  its tools (`fs::is_private`).

Where Juku stands today: 12 tools in the chat (`TOOLS` in
`kernel/src/ai/agent.rs`): `web_search`, `read_web_page`, `get_weather`,
`system_info`, `open_app` (notes, sheets, paint, files, calculator,
monitor, browser, learning), `list_files`, `read_file`, `write_file`,
`make_note`, `remember`, `calculate`, `system_setting` (list/set, bounded
and journaled through `sys::tune`). Plus the tiers in front of the model:
reflexes (open an app, calculate, the time), the answer cache, and the
encyclopedia lookup. The optimizer's tools (`get_self_model`,
`get_telemetry`, `run_benchmark`, `run_experiment`, `set_tunable`,
`read_log`) are in `kernel/src/ai/tools.rs`. Facts:
`engine/data/aios_facts.txt` (29 lines); skills: `engine/data/os_skills/`
(172 training examples, 48-case benchmark `bench.jsonl`). Adapter v15
(package AI_OS_Training_Dataset_V2_0) is active.

## Test ride and audit (2026-12-10, adapter v15)

What the big training (package V2.0, 13 chapters, 1344 min) changed,
measured on the 112 held-out exam questions of the package and the 48-case
OS-skills benchmark (host, same model and adapter), and 20 questions on
the EliteDesk:
- **Better**: answers about 4 times shorter (29.6k -> 7.5k characters on
  the exam, none cut off at 120 tokens against 27 for the base); honest
  self-checks ("the unchanged mean hides a 20-point drop" right, the base
  got it wrong); English math correct and short; some Estonian grammar
  ("kaks taskulampi").
- **Worse**: tool use 79% (base) and 94% (os-skills-v1) -> 62%; the
  model talks about tools ("use system_info") instead of calling them;
  English questions answered in Estonian (fixed with a language hint);
  answers copied from the previous turn; Estonian math wrong ("+5%",
  "1/5").
- **Not learned**: how to use AI-OS. It invented the answers for Wi-Fi,
  keyboard layout and deploy; the package teaches the training pipeline,
  not the user's commands.
- **Speed**: per token the adapter makes it slower (generation 8.4 -> 6
  tok/s, prompt 24 -> 15 tok/s); per answer faster because answers are
  short (exam 883 s -> 379 s on the host). See TODO "Adapter speed".

## Waiting to be taught or built

### Using its tools (2026-12-10)
- **Teach**: call the tool, never tell the user to call it: "how hot is
  it", "free memory", "IP address" -> `system_info`, then answer from the
  result. Done 2026-12-11: package learning practises the 172 OS-skills
  tool conversations (every 3rd step), and Juku's exam (the 48 OS-skills
  cases) keeps the best version active. Still to do: tool-call examples
  for `system_setting`, `make_note`, `remember` in more variants.
- **Teach** `system_setting`: list first, then set with the exact key
  (`cpu.turbo`, not "turbo"); report what the kernel answered. Allowed
  when the user asks for the change; otherwise ask first.

### Who Juku is (2026-12-10)
- **Teach**: Juku, the AI of AI-OS, a local open-weight model on this
  CPU, not Claude or ChatGPT; who built AI-OS. The encyclopedia must not
  answer questions about Juku (fixed in `reflex::lookup_topic`). In the
  manual since 2026-12-11; Juku still embroiders the name's origin.

### Using AI-OS (2026-12-10)
- **Done 2026-12-11 (retrieval)**: `engine/data/aios_manual.txt`, the
  built-in manual in Juku's memory. Every new user-visible feature adds
  its manual line in the same commit (Estonian key words in brackets).
- **Teach** the user-facing how-tos as facts and examples: keyboard
  layout (Settings > Keyboard), Wi-Fi (see the Wi-Fi entry), the apps and
  how to open them, the Learning Center, what to check when the internet
  does not work (`net`, cable, Wi-Fi, gateway ping). The facts file now
  says 12 GB of RAM (it said 8).


### Wi-Fi (2026-12-10)
- **Teach**: commands `wifi`, `wifi scan`, `wifi connect [network]`,
  `wifi disconnect`, `wifi ping [ip]`, `wifi networks`, `wifi join`,
  `wifi forget`; Settings > Wi-Fi; automatic connect at start and after a
  lost link; Wi-Fi takes over the network when Ethernet has no link; only
  a key derived from the password is stored, never the password. Today
  Juku's facts and examples say nothing about Wi-Fi.
- **Tool**: add the uplink (Ethernet or Wi-Fi), Wi-Fi signal, rate and
  traffic counters to `system_info` (read-only, allowed) rather than a new
  tool: in the test ride Juku already struggled to call `system_info`.
- **Tool** `wifi_connect` / `wifi_disconnect` to saved networks: ask the
  user first (it can drop the user's connection).
- **Never**: passwords or keys (the folder is closed to Juku), joining a
  new network, `wifi uplink test`.

### Settings (2026-12-10)
- **Teach**: the sections (Keyboard, Mouse, Date & time, Display,
  Network, Wi-Fi, Juku, System) and what each changes.
- **Tool** `set_setting` with an allowlist (keyboard layout, time zone,
  mouse speed, `wifi_auto`): ask the user first; through `config::set` so
  it is saved and applied like a click.
- **Never**: revoking remote pairing, restart or shutdown without the
  user's explicit request.

### Network diagnostics
- **Teach**: `net`, `ping`, `fetch`, what DHCP, gateway and DNS mean, how
  to read the diagnosis line.
- **Tool** `ping` (read-only, rate-limited): allowed.

### Remote development (dev aids)
- **Teach**: what `tools/aios` is, pairing, hot deploy and rollback, so
  Juku can explain them.
- **Never**: `tap`, `keys`, deploy, persist (they act as the user or
  replace the system).

### Practice: learning from verified results (2026-12-12)
- **Teach**: `practice` shows what Juku practised (JavaScript tasks with
  hidden tests), how each version scores on the held-out tasks and the
  training runs; `practice now` starts at once; `set ai_practice=off`
  stops it. In the manual.
- **Juku may** practise at idle and train trial versions from solutions
  that pass every test, without asking (the user's decision, 2026-12-09:
  learn from verified results). A trial version becomes active only when
  it solves more held-out tasks; Juku's exam then checks its OS skills
  and the best version stays active; `llm rollback` undoes it.
- **Never**: train on held-out tasks or on code that failed a test.

### Skills and math.js (2026-12-12)
- **Teach**: what a skill is (a small tested program answering a kind of
  question at once), the built-in ones, `skills`, `skills test`,
  `skills learn`, `skills archive NAME`, `set ai_skills=off`; `math <expr>`
  and what calculate can do (units, derivatives, simplify, matrices). In
  the manual.
- **Juku may** run skills (run_skill), save new ones when the user asks
  (save_skill) and learn them at idle, without asking, as long as all their
  tests pass (the user's decision, 2026-12-09); never replace a built-in
  skill; archiving its own skills is the user's command.
- **Sandbox**: no files, network or settings; 16 MB and 1.5 s per call.

### Prompt lookup (2026-12-12)
- **Teach**: answers can be written faster by guessing tokens from the
  conversation; the text is the same as without; the footer says how many
  tokens were guessed; `set ai_guess=off`; `llm spec` measures it. In the
  manual.
- **Juku may** not change `ai_guess` itself (a speed setting of the user's).

### Juhans (2026-12-11)
- **Teach**: what a Juhan is (a specialist profile, not another AI), the
  ten profiles, `llm juhans`, `set ai_juhans=off`. In the manual.
- **Juku may** add Juhans and change roles without asking once they beat
  General on their test set (ROADMAP decision 10); not yet built: today
  they are edited in `engine/data/juhans.txt`.

### Juhan engines (2026-12-13)
- **Teach**: each Juhan has an engine (docs/JUHAN_ENGINES.md): exact
  answers from code and tables, shown as "its tools, no language model";
  facts in the prompt; a check of Juku's answer with one repair round.
  `engines` runs their tests; `set ai_engines=off` turns them off. In the
  manual. The AI-OS guide also answers "which command / how do I" from the
  manual's best-matching line. Measured on the machine: benchmark 119 →
  146 of 155 correct, held-out 54 → 73 of 74, 0.22 → 0.09 Wh per request.
- **Tools and bounds**: an engine asks for probes, AI-OS runs them: this
  computer's network and system data, DNS, 3 pings, one TCP connect, one
  HTTPS GET of / per host named in the question, JavaScript in a fresh
  sandbox; at most 6 per question, each with a time limit. Engines have
  no natives (no files, settings or network of their own).
- **Juku may** use them on every request without asking (read-only).
- **Never**: probes beyond the hosts the question names; no port scans
  (one port per host, 6 probes per question, enforced in native code).

### From the user's tests (2026-12-19)
- **Verdicts rate answers**: a short message that only praises or faults
  the last answer ("very good, this is correct!", "see on vale") rates it
  like `llm good`/`llm bad`, without the model (it used to type "llm good"
  as its answer, after up to 2 minutes, and rate nothing).
- **Web addresses**: "ava err.ee" / "open example.com" opens the page.
- **Saving what it finds**: a request that names a .txt/.md file and says
  add/save gets the answer saved there by AI-OS when the model did not
  write it (append, the old version kept); a save claim without a write is
  flagged. After a search, write_file/make_note are allowed when the
  request asks to save.
- **Measured answers**: free disk space (counted from the FAT), Wi-Fi or
  cable (both links reported), Estonian "mis CPU".
- **Estonian without õ/ä/ö/ü** ("Lisa sinna faili ...") is detected.

### Retiring a training package (2026-12-13)
- **Teach**: `learn retire [reason]` stops learning the active package for
  good (its progress and versions stay); `learn use <id>` brings it back.
  In the manual.
- **Ask the user** before retiring or choosing a package: the user decides
  what Juku learns.

### Knowledge packages (docs/KNOWLEDGE_PACKAGES.md)
- **Teach**: what a knowledge package is (knowledge, recipes, engines; no
  training), how to import one (/aios/know, `learn import`, the Learning
  Center's Import button), the package exam (without vs with, rejected
  when it does not help), `learn packages|show|on|off|exam|remove`, and
  that answers name the recipe and program used. In the manual.
- **Tools**: the package engines run with the Juhans' engines (same
  sandbox and bounds); a `program` recipe's code runs in `run_js` (empty
  QuickJS context, 1 s, 16 MB, no natives): **allowed**, it can touch
  nothing. After a program ran, the answer gets no further tool round
  (an extra calculate/run_skill round garbled answers); if the model
  still gives nothing, the program's output is the answer.
- **Measured** (2026-12-19, reasoning 1.0.0, exam on the machine): 63 ->
  79 of 94 with the package (second run 81), held-out final split 35 ->
  48 of 56; dates
  4 -> 8, letters 2 -> 6, traps 2 -> 5, plans 2 -> 4, critical 3 -> 5.
- **Ask the user** before importing, turning off or removing a package;
  **never** as a tool call: the user decides what Juku knows.

### Core Breach, the shooter game (2026-12-19)
- **Teach**: what it is (a first-person shooter: three levels, robots,
  keycards, an exit switch), how to open it (dock, `open breach`, also
  "game"/"doom") and the controls (mouse look; Esc frees the mouse). In
  the manual.
- **Settings**: `game_mouse` (1-10, off): **allowed** when the user asks
  for faster or slower turning.
- **Tools**: `open` with the app name only: **allowed** when the user asks
  to play. Juku does not play it and reads nothing from it.

### Alexi talu, the farm game (2026-12-20)
- **Teach**: what it is (a first-person block-world farm game in Estonian:
  feed and water cows, sheep and chickens, build fences and sheds, sell
  milk, eggs and wool; at night zombies and skinwalkers come from the old
  house and Alex defends the animals; dynamite on the dark stone in the
  old house's cellar wins), how to open it (dock, `open talu`, also
  "farm"/"alex"), the controls and that the bed and every morning save
  the game (/aios/games/talu.sav). Since the second version: the
  neighbour Malle gives 16 tasks one after another (shown top left and
  blinking on the map), the wheat field (seeds in slot 8, water the
  farmland, harvest ripe wheat for feed), the smith Priidu (weapon and
  axe upgrades, an iron helmet, iron fences, bear traps), the watchtower
  with a ladder, the graveyard (zombies rise there from night 3), every
  5th night a blood moon with the giant zombie, and from day 2 a
  skinwalker that hides among the sheep at dusk (red eyes; hit it before
  night). Old saves load and get the new places. In the manual.
- **Settings**: `game_mouse` as for Core Breach: **allowed** on request.
  `farm_test` (test keys F7 places/next day, F8 time, F9 a monster, F10
  the shops, F11 the giant or a disguised skinwalker, F12 finishes the
  task): **ask the
  user** first (it lets a player skip the night and spawn monsters for
  coins); it is for testing.
- **Tools**: `open` with the app name only: **allowed** when the user asks
  to play. The save file: Juku may read it on request, **never** writes it.
  Juku does not play the game.

### Alexi kalapüük, the fishing game (2026-12-20)
- **Teach**: what it is (a first-person fishing game in Estonian at a
  forest lake: fish from the shore, the docks or the rowing boat, sell
  the catch to fisherman Ants, buy baits, lures, rods, reels, line, fish
  boxes, a motor, an echo sounder and a lantern), how to open it (dock,
  `open kala`, also "kalapüük"/"fishing"), the controls (hold and let go
  to cast, click on the bite, hold to reel, let go when the tension is
  red), where and when each fish bites (the fish book K has a tip for
  each), Ants's 12 tasks ending with the giant catfish Vana Säga in the
  deep hole at night, and that sleeping in the cabin and every morning
  save the game (/aios/games/kala.sav). In the manual.
- **Settings**: `game_mouse` as for Core Breach: **allowed** on request.
  `fish_test` (test keys F7 places, F8 +3 hours, F9 a bite now, F10 the
  shop, F11 +100 kr, F12 finishes the task): **ask the user** first (it
  gives free money and fish); it is for testing.
- **Tools**: `open` with the app name only: **allowed** when the user asks
  to play. The save file: Juku may read it on request, **never** writes it.
  Juku does not play the game.

### Core lending to games (2026-12-20)
- **Teach**: while a game window is in front, the AI cores help draw it
  (the picture is sharper and smoother), background learning pauses and
  starts again later, questions are still answered (a bit slower); `cpus`
  shows the lending state. `game_cores=off` keeps games on one core.
- **Settings**: `game_cores`: **allowed** on request (it only moves work
  between the game and the AI).

### Learning Center, episodes and the exam
- **Teach**: what the Learning Center shows, `llm episodes`, how learning
  is gated, Juku's exam (`llm exam`: every learned version is tested on
  48 tool-use cases and the best stays active; `llm use vN|base` picks one
  by hand), so Juku can explain its own learning honestly.
- **Never**: `llm use`, `llm rollback`, `llm exam run` as tools: the
  user decides about Juku's own versions.

## Done

(entries move here with the date when taught and the tools exist)
