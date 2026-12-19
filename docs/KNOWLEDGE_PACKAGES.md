# Knowledge packages

A knowledge package teaches Juku without training the model. It is a ZIP
(or a folder) of text: knowledge to look things up in, **recipes** (methods
for kinds of questions, with worked examples), optional **engines** (small
JavaScript programs that answer a kind of question exactly) and an **exam**
that measures whether the package helps. Importing one takes seconds; it is
in use at once. The model's weights do not change, so a package can be
turned off or removed at any time, and a bad package costs nothing.

Training packages (`learn use|pause|resume|retire`, docs/AI_ENGINE.md)
still exist for training the adapter; the Learning Center shows knowledge
packages.

## How Juku uses a package

For every question (not in `think` mode):

1. **Engines** run with the Juhans' engines, before the model. An engine
   that understands the whole question answers it exactly, without the model
   ("answered by the Reasoning and problem solving package engine").
2. **Recipes**: the recipe that fits the question best is put in the
   model's prompt: its steps, the common mistakes, how to check, and two
   worked examples. By method:
   - `direct`: just the guidance.
   - `steps`: the model is told to work through the steps briefly, check,
     and end with "Answer: ...".
   - `program`: the model first writes a short JavaScript program for the
     question (shown the recipe's examples); AI-OS runs it in an empty
     sandbox (1 s, 16 MB, no files, no network, no natives) and gives the
     model the program and its output. One retry with the error message.
     Arithmetic is then exact; the model checks that the program models
     the question.
3. **Library**: up to two passages that cover the question well (BM25
   search, at least 45% of the question's weight) go into the prompt with
   their source.

The answer card's footer names what was used (`recipe:average-speed`,
`program`, `library`).

## The exam decides

Right after the import, Juku takes the package's exam when the AI is idle,
one question at a time, alternating: the question without the package,
then with it. Nothing is shown or logged as yours meanwhile, cached
answers are not used. When all questions have both answers:

- at least one more right answer with the package: the package stays **on**;
- otherwise it is **rejected** (turned off; `learn on <id>` overrides).

The Learning Center shows each package with two bars (without / with) and
the switches. `learn show <id>` gives the scores by kind of question.

## Commands

| command | what it does |
|---|---|
| `learn import /aios/know/x.zip` | check, install, use, then examine a package (a folder works too) |
| `learn packages` | the packages, their state and exam scores; ZIPs waiting in /aios/know |
| `learn show <id>` | contents and the exam by kind |
| `learn on <id>` / `learn off <id>` | use it or not |
| `learn exam <id>` | take the exam again (in use meanwhile) |
| `learn remove <id>` | uninstall |
| `set ai_knowledge=off` | no package help at all; `ai_knowledge_exam=off` pauses exams |

From the PC: `tools/aios put build/kpacks/x-1.0.0.zip /aios/know/`, then
`tools/aios run "learn import /aios/know/x-1.0.0.zip"`, or press Import in
the Learning Center.

## The format: aios-knowledge/1

```
manifest.json
library/*.md          knowledge (English), *.et.md Estonian
recipes/*.jsonl       one recipe per line
engines/*.js          optional, the Juhan engine contract
tables/*.txt|*.tsv    optional data for engines (// data: NAME)
exam.jsonl            the exam, at least 20 questions (better 60+)
sources/ tools/       not packed: your notes, generators
```

### manifest.json

```json
{
  "format": "aios-knowledge/1",
  "id": "home-electrics",
  "title": "Home electrics",
  "version": "1.0.0",
  "description": "What it teaches and for which questions.",
  "license": "CC0-1.0",
  "author": "who made it",
  "languages": ["en", "et"],
  "juhans": ["general"],
  "sources": ["where the knowledge comes from"]
}
```

`id`: lowercase letters, digits and dashes. `sources` and `license` are
required: only use text you may use.

### library

Markdown split at headings into passages of at most 1400 characters; a
passage's title is its heading path ("Wiring > Earthing"). Write facts and
explanations, one topic per section, headings that name the topic in the
words people ask with. Long sections are split; short sections are best.

### recipes

```json
{"id": "average-speed",
 "title": "Average speed over several legs",
 "lang": "any",
 "when": ["I cycle 20 km at 10 km/h and 20 km at 20 km/h. Average speed?",
          "Sõitsin 60 km kiirusega 30 km/h ja 60 km kiirusega 60 km/h. Keskmine kiirus?"],
 "keywords": ["average speed", "km/h", "keskmine kiirus"],
 "patterns": ["average speed", "keskmine kiirus"],
 "method": "program",
 "steps": ["Time of each leg = distance / speed.", "Average = total distance / total time."],
 "pitfalls": ["(v1 + v2) / 2 is wrong for equal distances"],
 "check": "The average lies between the slowest and fastest speed.",
 "examples": [{"q": "A bus goes 120 km at 40 km/h and 120 km at 80 km/h. Average speed?",
               "work": "const time = 120/40 + 120/80;\nconsole.log(240 / time);",
               "answer": "53.33 km/h"}]}
```

- `when` (at least 2): sample questions in the words people use. With
  `title` and `keywords` they decide when the recipe is used.
- `patterns` (optional): phrases that pick the recipe whenever the question
  contains them (whole words, case ignored, the longest wins). For kinds
  recognised by structure words that search ignores: "does it follow",
  "can we conclude", "at least one". Keep them specific: "in a row" would
  also catch "books stand in a row"; "times in a row" does not.
- `lang`: `any` (default for a package with several languages), `en` or `et`.
- `method`: `direct`, `steps` or `program`. Use `program` whenever the
  answer is computed: counting, money, rates, dates, searching puzzles.
  Each program example's `work` must print its result with `console.log`.
- At least one example; the first two are shown to the model. Examples are
  the strongest part: make them short, typical and correct.

### engines

The Juhan engine contract (docs/JUHAN_ENGINES.md): `answer(q, lang, ctx)`
returns a full answer or null; optional `facts`, `needs`, `check`. Every
engine needs `// test:` lines; they run at import in the kernel and a
failing engine stops the import. Answer only when the whole question is
understood: a null costs nothing, a wrong exact answer costs trust. Test
with `node tools/engines_check.mjs --pkg DIR`.

### exam.jsonl

```json
{"q": "A car drives 100 km at 50 km/h and 100 km at 100 km/h. Average speed in km/h?",
 "must": [["#66.67", "200/3"]], "not": ["75"], "kind": "rate", "lang": "en", "split": "final"}
```

- `must`: groups that must all match; each group lists accepted answers.
  `#N` is a number (0.2% tolerance, fractions evaluated, "1 234,5" read
  right). Words match as whole words. Only the part after the last
  "Answer:" / "Vastus:" is graded when there is one.
- `not`: answers that fail the case (catches "yes and no").
- `split`: `dev` for questions you tune the package on, `final` for the
  ones you never look at while writing it. Report the final score.
- **Never** put an exam question (or a close copy) in a recipe or the
  library: the check rejects exact copies; near copies only fool you.

## Checking and measuring on the PC

```
tools/kpack.py check DIR            same checks as the import
tools/kpack.py search DIR "question" passages and the recipe it gets
tools/kpack.py recipes DIR          which recipe each exam question gets
tools/kpack.py build DIR            build/kpacks/<id>-<version>.zip
tools/kpack.py exam DIR --label L   ask the machine every exam question
```

## Making a package with another AI

Paste the prompt below into a strong model (Claude, ChatGPT, Gemini) with
the topic filled in. Ask for the files one at a time if the answer gets
long. Then run `tools/kpack.py check` and `recipes`, fix what they report,
and import. Check the facts and the exam answers yourself or by program:
the exam is only as good as its answers.

````text
You are writing a knowledge package for Juku, a small local AI assistant
(Qwen3-4B, a 4-billion-parameter model) in the operating system AI-OS. The
package does not train the model: AI-OS searches it for every question and
puts the best-fitting material into the model's prompt. Your goal: make Juku
answer questions on TOPIC correctly that it now gets wrong.

TOPIC: <the topic, e.g. "home electrics in Estonia: fuses, cables, RCDs,
safety rules, typical calculations">
LANGUAGES: English and Estonian (Estonian questions are common).

Produce these files, each in its own code block with its path as the
heading.

1. manifest.json
   {"format": "aios-knowledge/1", "id": "<lowercase-dashes>", "title": "...",
    "version": "1.0.0", "description": "<what it teaches, 2-3 sentences>",
    "license": "CC0-1.0", "author": "<you>", "languages": ["en","et"],
    "juhans": ["general"], "sources": ["<where the facts come from>"]}

2. library/<name>.md (English) and library/<name>.et.md (Estonian):
   the facts and explanations a 4B model lacks or confuses. One topic per
   section, a heading naming the topic in the words people ask with, at
   most ~1000 characters per section. Concrete numbers, rules, definitions,
   standard values, typical mistakes. No filler, no marketing.

3. recipes/<name>.jsonl, ONE JSON OBJECT PER LINE, 20-50 recipes, one per
   kind of question in the topic:
   {"id": "lowercase-dashes", "title": "...", "lang": "any",
    "when": ["3-5 sample questions in the words users use, some in Estonian"],
    "keywords": ["words that mark this kind of question, both languages"],
    "patterns": ["optional: phrases that ALWAYS mean this kind, e.g. 'voltage drop'"],
    "method": "program" | "steps" | "direct",
    "steps": ["the method as 2-5 short imperative steps"],
    "pitfalls": ["the typical wrong moves"],
    "check": "how to verify an answer of this kind",
    "examples": [{"q": "a NEW typical question", "work": "...", "answer": "..."}]}
   - method "program" for anything computed: the "work" of every example
     is a short JavaScript program with named variables that prints the
     result with console.log (no input, no libraries). The model will
     write such a program for the user's question and AI-OS runs it.
   - method "steps" for reasoning without much arithmetic: "work" is the
     worked reasoning in 1-4 sentences.
   - method "direct" for advice and look-ups.
   - 2 examples per recipe, correct to the last digit. Prefer typical,
     everyday wording.

4. engines/<name>.js (optional, only for kinds of questions that a plain
   algorithm answers exactly, like a unit table or a formula with clearly
   stated inputs): a function answer(q, lang) returning a complete answer
   string or null when it does not fully understand q. Plain ES5-style
   JavaScript, no libraries. 15+ lines "// test: <JS expression that is
   true>" at the top, including questions it must answer null to.

5. exam.jsonl, ONE JSON OBJECT PER LINE, 60-100 questions a user might
   ask, covering every recipe kind, about a fifth in Estonian:
   {"q": "...", "must": [["accepted", "alternatives"], ["second required part"]],
    "not": ["answers that are wrong even if a must matches"],
    "kind": "<short kind name>", "lang": "en"|"et", "split": "dev"|"final"}
   - "#12.5" in must means the number 12.5 (0.2% tolerance).
   - About 40% "dev", 60% "final".
   - The exam questions must be DIFFERENT problems from every recipe
     example and sample question (other numbers, other situations): the
     exam measures whether the methods transfer.
   - Include questions a small model typically gets wrong; the exam is
     worthless if the model already gets everything right.
   - Verify every answer (by calculation or a program).

Quality bar: every fact checkable, every example and exam answer verified,
nothing copied from copyrighted text, recipes that a 4B model can follow
literally.
````
