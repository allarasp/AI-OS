// Runs the `// test:` lines of every Juhan engine (engine/data/juhans/engines)
// in a fresh vm context, the way the kernel loads them (prelude, math.js
// when the header says `// uses: mathjs`, each `// data: NAME` table as
// TABLE_NAME, the engine). Prints failures and
// the load and per-call times.  node tools/engines_check.mjs [id ...]
import fs from "fs";
import vm from "vm";
import path from "path";
const root = path.join(path.dirname(new URL(import.meta.url).pathname), "..");
// --pkg DIR: a knowledge package's engines (DIR/engines, tables from DIR/tables first)
const pkgAt = process.argv.indexOf("--pkg");
const pkg = pkgAt > 0 ? process.argv[pkgAt + 1] : null;
const dir = pkg ? path.join(pkg, "engines") : path.join(root, "engine/data/juhans/engines");
const prelude = fs.readFileSync(path.join(root, "engine/data/skills/_prelude.js"), "utf8");
const mathjs = fs.readFileSync(path.join(root, "third_party/mathjs/math.js"), "utf8");
const bench = process.argv.includes("--bench");
const only = process.argv.slice(2).filter(a => !a.startsWith("--") && a !== pkg);
const jsprobe = fs.readFileSync(path.join(root, "engine/data/juhans/js_probe.js"), "utf8");
// engine/src/jengine.rs TEST_HELPERS
const testHelpers = `function run(q, lang) {
  var p = {}, n = typeof needs === "function" ? needs(q, lang) : [];
  for (var i = 0; i < n.length; i++) if (n[i].slice(0, 3) === "js:") p[n[i]] = JSON.parse(__jsprobe(n[i].slice(3)));
  return answer(q, lang, { probes: p });
}`;
// the "js:" probe as AI-OS runs it: a fresh context per probe
function runJs(code) { const c = {}; vm.createContext(c); vm.runInContext(jsprobe, c); return JSON.parse(vm.runInContext("__jsprobe(" + JSON.stringify(code) + ")", c, { timeout: 1000 })); }
const loaded = [];
let fails = 0, total = 0;
for (const f of fs.readdirSync(dir).filter(f => f.endsWith(".js")).sort()) {
  const id = f.slice(0, -3);
  if (only.length && !only.includes(id)) continue;
  const src = fs.readFileSync(path.join(dir, f), "utf8");
  const ctx = {}; vm.createContext(ctx);
  const t0 = performance.now();
  vm.runInContext(prelude, ctx);
  vm.runInContext("var eq = function (a, b) { return JSON.stringify(a) === JSON.stringify(b); };", ctx);
  if (/^\/\/ uses: mathjs/m.test(src)) vm.runInContext(mathjs, ctx);
  for (const m of src.matchAll(/^\/\/ data: (\w+)$/gm)) {
    const own = pkg && [".txt", ".tsv"].map(x => path.join(pkg, "tables", m[1] + x)).find(fs.existsSync);
    ctx["TABLE_" + m[1]] = fs.readFileSync(own || path.join(root, "engine/data/juhans/tables", m[1] + ".txt"), "utf8");
  }
  vm.runInContext(src, ctx, { filename: f });
  vm.runInContext(jsprobe + "\n" + testHelpers, ctx);
  const load = performance.now() - t0;
  loaded.push([id, ctx]);
  const tests = src.split("\n").filter(l => l.startsWith("// test: ")).map(l => l.slice(9));
  const t1 = performance.now();
  let ok = 0;
  for (const t of tests) {
    total++;
    let r;
    try { r = vm.runInContext(t, ctx, { timeout: 3000 }); } catch (e) { r = "threw " + e; }
    if (r === true) ok++;
    else {
      fails++;
      const call = t.match(/^((?:answer|facts|check|needs)\(.*?\))(?:\.|\s===|\s!==)/);
      let got = "";
      if (call) { try { got = JSON.stringify(vm.runInContext(call[1], ctx)); } catch (e) { got = "threw " + e; } }
      console.log(`  ${id}: FAIL ${t}\n      gave ${got || r}`);
    }
  }
  const per = tests.length ? (performance.now() - t1) / tests.length : 0;
  console.log(`${id}: ${ok}/${tests.length} tests pass (load ${load.toFixed(0)} ms, ${per.toFixed(1)} ms per test)`);
}
console.log(fails ? `${fails} of ${total} failed` : `all ${total} pass`);
// --bench: the Juhan benchmark's questions through capability dispatch
// (every engine's answer() in turn, no probes: those need the machine),
// graded like tools/juhan_bench.py
if (bench) {
  const bdir = path.join(root, "engine/data/juhans/bench");
  const norm = s => s.toLowerCase().replace(/[\u00a0\u2009\u202f]/g, " ").replace(/(\d)[ ,](?=\d{3}\b)/g, "$1");
  let all = 0, ans = 0, good = 0, bad = [];
  const sets = {};
  for (const f of fs.readdirSync(bdir).filter(f => f.endsWith(".jsonl")).sort())
    for (const line of fs.readFileSync(path.join(bdir, f), "utf8").split("\n").filter(Boolean)) {
      const c = JSON.parse(line), set = f === "holdout.jsonl" ? "holdout-" + c.set : f.slice(0, -6);
      (sets[set] = sets[set] || []).push(c);
    }
  for (const set of Object.keys(sets)) {
    let n = 0, a = 0, g = 0, us = 0;
    for (const c of sets[set]) {
      n++;
      const lang = c.et ? "et" : "en";
      let r = null, who = null; const t0 = performance.now();
      for (const [id, ctx] of loaded) {
        try {
          const ns = vm.runInContext(`typeof needs === "function" ? needs(${JSON.stringify(c.q)}, ${JSON.stringify(lang)}) : []`, ctx), pr = {};
          for (const n of ns) if (n.startsWith("js:")) { try { pr[n] = runJs(n.slice(3)); } catch (e) { pr[n] = { ok: false, error: "timeout" }; } }
          r = vm.runInContext(`answer(${JSON.stringify(c.q)}, ${JSON.stringify(lang)}, {probes: ${JSON.stringify(pr)}})`, ctx, { timeout: 3000 });
        } catch (e) { r = null; }
        if (typeof r === "string" && r.trim()) { who = id; break; }
        r = null;
      }
      us += performance.now() - t0;
      if (!r) { if (process.argv.includes("--misses") && c.must.length) console.log("  MISS " + set + " " + c.q); continue; }
      a++;
      // an off-domain question (no must groups) must not be answered at all
      const ok = c.must.length > 0 && c.must.every(grp => grp.some(x => norm(r).includes(norm(x))));
      if (ok) g++; else bad.push(`${set} [${who}] ${c.q}\n      -> ${r.slice(0, 200)}`);
    }
    console.log(`bench ${set.padEnd(9)} answered by an engine ${a}/${n}, correct ${g}  (${(us / n).toFixed(1)} ms per question)`);
    all += n; ans += a; good += g;
  }
  console.log(`bench total: ${ans}/${all} answered without the model, ${good} correct, ${ans - good} wrong`);
  for (const b of bad) console.log("  WRONG " + b);
}
process.exit(fails ? 1 : 0);
