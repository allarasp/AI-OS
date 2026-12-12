// node tools/skills_check.mjs [dir]: run every skill's `// test:` lines
// (the prelude first), as AI-OS does in QuickJS. Exit 1 on a failure.
import fs from "fs";
import vm from "vm";
const dir = process.argv[2] || new URL("../engine/data/skills/", import.meta.url).pathname;
const prelude = fs.readFileSync(dir + "/_prelude.js", "utf8");
let fails = 0, total = 0;
for (const f of fs.readdirSync(dir).filter((f) => f.endsWith(".js") && !f.startsWith("_")).sort()) {
  const src = fs.readFileSync(dir + "/" + f, "utf8");
  const tests = src.split("\n").filter((l) => l.startsWith("// test:")).map((l) => l.slice(8).trim());
  const ctx = vm.createContext({});
  vm.runInContext(prelude + "\n" + src, ctx);
  let ok = 0;
  for (const t of tests) {
    total++;
    let r;
    try { r = vm.runInContext("(" + t + ")", ctx); } catch (e) { r = "threw " + e; }
    if (r === true) ok++;
    else { fails++; console.log(`FAIL ${f}: ${t}\n  -> ${r}`); }
  }
  console.log(`${f}: ${ok}/${tests.length}`);
}
console.log(fails ? `${fails} of ${total} failed` : `all ${total} passed`);
process.exit(fails ? 1 : 0);
