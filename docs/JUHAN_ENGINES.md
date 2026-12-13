# Juhan engines: specialists with their own tools (2026-12-13)

Juku's small model (Qwen3-4B, about 15 tokens/s on this machine) is weak at
what code does well: exact arithmetic, word forms, tables, protocols, and
the state of this machine right now. Adapter v25, trained on the V2.0
package, answered tool questions *worse* than v4: training the model to
recite facts and do mental arithmetic does not make it more reliable. So
each Juhan (specialist) gets an **engine**: deterministic code and
reference tables that answer what can be computed, looked up or measured
exactly, give the model exact facts for the rest, and check the model's
answer afterwards. The model stays the same size; nothing is trained.

## Architecture

An engine is one JavaScript file, `engine/data/juhans/engines/<id>.js`,
built into the kernel (`aios_engine::jengine::ENGINES`). AI-OS loads it
once into a QuickJS runtime of its own on the UI core (`ai::jengines`),
with no natives: an engine cannot read files, use the network or change
settings. Its header may ask for math.js (`// uses: mathjs`) or a table
(`// data: et_forms`, from `engine/data/juhans/tables/`). It defines up to
four functions:

| function | when | gives |
|---|---|---|
| `needs(q, lang)` | first | probe requests that only the kernel can do |
| `answer(q, lang, ctx)` | after the probes | the whole answer, or null |
| `facts(q, lang, ctx)` | if no answer | exact facts for the model's prompt |
| `check(q, answer, lang, ctx)` | after the model | null, or what is wrong |

**Probes.** AI-OS runs what `needs()` asks for, validated and bounded in
native code (`jengine::probes`): at most 6 per question, each with a time
limit, logged. `net` (this computer's address, gateway, DNS, link), `sys`
(system_info: CPU, memory, temperature, power), `dns:HOST` (6 s),
`ping:HOST` (3 echoes, 8 s; `gw` is the gateway), `tcp:HOST:PORT` (connect
only, 6 s), `http:HOST` (HTTPS GET /, the status, 10 s), `js:CODE` (at most
2000 characters, run in a **fresh** QuickJS runtime with no natives, 16 MB,
1 s, so user code can never touch an engine). Host names must be names or
IPv4 addresses with a dot; nothing else passes.

**The chat path** (`ai::local::chat`), after the reflex and skill tiers:

1. The question goes to the routed Juhan's engine, then to every other
   engine (capability dispatch: keyword routing sends about 40% of the
   benchmark's questions to General, but an engine knows exactly what it
   can answer). The first exact answer is shown at once, marked "its tools,
   no language model"; the episode's tier is `engine`.
2. Otherwise the routed engine's facts (and its probe results) go into the
   prompt, next to the skill hints.
3. The model's final answer goes to the routed engine's `check()`. A
   problem it finds (a wrong port, a wrong word form, a console command
   AI-OS does not have, JavaScript that does not parse) goes back to the
   model as one more round; the episode lists `check:<id>`.

`set ai_engines=off` turns the engines off; `engines` runs every engine's
tests in the kernel's QuickJS.

**Tests at three levels.** Every engine carries `// test:` lines (182 now):
`node tools/engines_check.mjs` runs them as the kernel loads them (and
`--bench` puts the benchmark's questions through the dispatch);
`cargo test juhan_engines` does the same from the engine crate;
`tools/test_engines.py` runs them in the kernel's QuickJS in QEMU (in
test_all.sh). `tools/juhan_bench.py` measures the whole chat path on the
real machine.

## The Juhans, one by one

- **Mathematics** (`math.js`, math.js 15.3): derivatives, equations (exact
  linear and quadratic, numeric otherwise), simplification with polynomial
  division, definite integrals (Simpson), statistics, gcd/lcm, primes and
  factorisation, combinations, big-integer powers and factorials, logs,
  annuity loans, matrices, units, percentages, rounding, plain arithmetic,
  in English and Estonian. Facts: values and derivatives of the
  expressions in the question. A guard keeps prose ("a derivative in the
  console") out of the parser.
- **Networking** (`net.js`): live diagnosis with probes, in the order a
  technician would (link, gateway, DNS, HTTPS: "the gateway answers but
  DNS fails"), reachability, latency, name lookups, this computer's
  address; subnet calculator (network, broadcast, hosts, masks, membership),
  private ranges, IANA ports (41 services) both ways, HTTP status codes with
  their meaning, 802.11n/ac/ax PHY rates. Check: a port claimed for a
  service must be its port.
- **Electronics and hardware** (`hw.js`): LED resistors (next E12 value,
  power), resistor colour codes both ways, E6/E12/E24, series and parallel
  (R and C), dividers, Ohm's law and power, RC time constants, reactance,
  battery life, USB power, DDR bandwidth, AWG, forward voltages; 22 parts
  from their datasheets (74HC595, LM7805, LM317, NE555, AMS1117, LM358,
  transistors, diodes, ATmega328P, ESP32, ESP8266, DS18B20, DHT22, HC-SR04,
  ULN2003, L298N, TP4056, I/O expanders); this computer's CPU, memory,
  temperature and power from the `sys` probe.
- **Estonian** (`et.js` + `tables/et_forms.txt`, Wiktionary, CC BY-SA 4.0):
  all 14 cases in both numbers for 4486 nouns and adjectives (stored forms
  plus the regular endings on the genitive stems), comparison, 676 verbs
  (da-infinitive, present with negation, past with negation, imperative,
  participles, impersonal); commas before subordinate clauses (et, kas,
  kuni, mis, ...; not after "nii", "selleks", ...); small letters for
  weekdays and months; a glossary of computer terms for translations.
  Check: the form the model gives must be the table's.
- **JavaScript and web** (`web.js`): "what does this code give" is
  answered by running it (`js:` probe, values printed as Node prints them,
  console output, errors) with a note on the known pitfalls (string sort,
  float sums, typeof null, coercion, NaN, parseInt, Math.max()). Check: the
  JavaScript code blocks of the model's answer must parse (parsing only:
  nothing is run).
- **Rust programmer** (`rust.js`): exact sizes and ranges of the primitive
  types (BigInt), the rustc error index (23 codes) and its messages,
  formatting traits, 25 macros, attributes and derives; for how-to
  questions the standard library's idiom as a fact (files, parsing,
  sorting, maps, threads, tests, String and &str, ?, lifetimes, closures).
- **AI-OS guide** (`aios.js` + `tables/aios_commands.txt`, generated from
  the kernel source): what each console command and setting does, which
  setting turns a feature on or off ("turn off prompt lookup" gives `set
  ai_guess=off`). Check: every console command, `llm` or `learn`
  subcommand and setting named in the model's answer must exist.
- **Research**: no engine. Its questions are open (current events, sources)
  and its tools are already web search and reading pages; a citation check
  needs the tool results, which check() does not see yet (TODO).
- **General**: no engine of its own; capability dispatch gives it every
  engine.

## Measurements

**Correctness without the model** (Node, `engines_check.mjs --bench`; no
probes there, so live network and hardware questions are not counted):

| set | questions | answered by an engine | correct |
|---|---|---|---|
| benchmark (written with the engines) | 155 | 84 | 84 |
| held out, math/net/hw/et, first run | 45 | 39 | 39 |
| held out, web/rust/aios, first run | 28 | 23 | 23 |
| held out, outside every engine | 19 | 0 | (none answered: correct) |

The held-out questions were written before the engines were tuned on them
and measured once untouched (the "first run" rows); the misses were then
fixed (now 73 of the 74 in-domain held-out questions, all correct; the
one left needs a description of an `llm` subcommand). One held-out question was mislabelled
by hand as outside every engine ("what does 2 ** 10 return in JavaScript"
is the web engine's) and moved. No engine has given a wrong answer to a
benchmark or held-out question.

**Cost.** In Node a question through all seven engines takes 1-4 ms. In
the kernel (QEMU without KVM, much slower than the machine): engine loads
5-40 ms, math.js 850 ms (once); all engines resident take about 22 MB.
The tables add 432 KB (word forms) and 6 KB (commands) to the kernel.

**On the machine** (`tools/juhan_bench.py`, the whole chat path, adapter v4):
see the results section below.

## The V2.0 training package: retired

Adapter versions trained on it scored below the model alone on the exam,
and it made tool use worse (v25 against v4). Its chapters, judged as
material for engines and tables:

- Chapter 1 (Estonian word forms, 2560 templated answers): replaced by the
  Wiktionary table, which covers more words and all forms; the two agree on
  all 70 words they share.
- Chapter 6 (2626 templated arithmetic answers): teaches mental arithmetic,
  the opposite of tool use; the math engine computes these exactly.
- Chapter 5 (AI-OS facts): stale (it calls speculative decoding a later
  experiment); the AI-OS guide's table is generated from the code instead.
- Chapters 4 and 11 (hardware, troubleshooting): reasoning examples, not
  reference data, some of them stale (the G2/G3 confusion); the net
  engine's measured diagnosis and the hw engine's datasheet values cover
  the useful part.
- Chapter 13 (crude humour): not useful.

`learn retire [reason]` stops learning the active package (progress and
versions stay; `learn use <id>` brings it back). The package was retired
on the machine with it.
