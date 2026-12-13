// juhan: web
// The JavaScript and web Juhan's engine. A question about what some
// JavaScript gives is answered by running it: needs() asks AI-OS for a
// "js:CODE" probe (a fresh QuickJS sandbox with no natives, 1 s), answer()
// reports the value, console output or error, with a note on the known
// pitfalls (string sort, float sums, typeof null, coercion). check()
// parses the JavaScript code blocks of the model's answer and reports
// syntax errors (parsing only: the code is not run).
// test: run("What does [1, 2, 3].map(x => x * 2) return in JavaScript?", "en").includes("[2, 4, 6]")
// test: run("What is typeof null in JavaScript?", "en").includes('"object"')
// test: run("What does 0.1 + 0.2 === 0.3 give in JavaScript, and why?", "en").includes("floating")
// test: run("What is the result of '5' + 3 in JavaScript?", "en").includes('"53"')
// test: run("What is the result of '5' - 3 in JavaScript?", "en").includes("2")
// test: run("Run in JavaScript: [3, 1, 10, 2].sort() — what is the result?", "en").includes("[1, 10, 2, 3]")
// test: run("What is the output of console.log([...\"hello\"].reverse().join(\"\"))?", "en").includes("olleh")
// test: run("What is NaN === NaN?", "en").includes("false")
// test: run("What does JSON.parse('{bad') give in JavaScript?", "en").includes("SyntaxError")
// test: eq(needs("Write a JavaScript function that removes duplicates from an array.", "en"), [])
// test: eq(needs("What does 'use strict' do?", "en"), [])
// test: eq(needs("What is 2 + 3?", "en"), [])
// test: eq(needs("What is the difference between let and var?", "en"), [])
// test: eq(needs("How do I parse JSON safely in JavaScript?", "en"), [])
// test: run("Write a JavaScript function that removes duplicates from an array.", "en") === null
// test: answer("What does [1,2].map(x => x) return?", "en", {probes: {}}) === null
// test: check("Write a function", "```js\nfunction f( {\n  return 1;\n}\n```", "en", {}).includes("SyntaxError")
// test: check("Write a function", "```js\nconst f = (a) => a * 2;\n```", "en", {}) === null
// test: check("Write a component", "```jsx\nconst A = () => <div/>;\n```", "en", {}) === null
// test: check("Explain", "Use `arr.map(f)` here.", "en", {}) === null

function say(lang, en, ee) { return lang === "et" ? ee : en; }

// ---------------------------------------------------------------- code
var JSCTX = /\b(javascript|js|node(?:\.js)?|ecmascript|browser console|javascriptis)\b/i;
// syntax only JavaScript has (not plain arithmetic)
var JSSYN = /===|!==|=>|\btypeof\b|console\.\w+|\.\w+\(|\[[^\]]*\]|\bnew\s+[A-Z]|\b(NaN|Infinity|undefined|null|true|false)\b|`|\bMath\.|\bJSON\./;
function code(q) {
  const s = String(q).trim();
  let m;
  if ((m = s.match(/`([^`]+)`/))) return m[1];
  if ((m = s.match(/^(?:run|evaluate|eval|käivita)\s+(?:this\s+)?(?:in\s+)?(?:javascript|js)?\s*:\s*(.+?)(?:\s+[—–-]+\s+.*)?$/i))) return m[1];
  if ((m = s.match(/(?:tulemus|väljund)\s*:\s*(.+?)\??$/i))) return m[1];
  if ((m = s.match(/^(?:in\s+(?:javascript|js),\s*)?what\s+(?:does|do|will)\s+(.+?)\s+(?:return|give|evaluate to|output|print|log|produce|yield)\b/i))) return m[1];
  if ((m = s.match(/^(?:in\s+(?:javascript|js),\s*)?what(?:'s| is)\s+(?:the\s+)?(?:result|value|output)\s+of\s+(.+?)(?:\s+in\s+(?:javascript|js|node))?\s*\??$/i))) return m[1];
  if ((m = s.match(/^(?:in\s+(?:javascript|js),\s*)?what(?:'s| is)\s+(.+?)(?:\s+in\s+(?:javascript|js|node))?\s*\??$/i))) return m[1];
  if ((m = s.match(/^(?:mis on|mida annab|mida tagastab)\s+(.+?)(?:\s+javascriptis)?\s*\??$/i))) return m[1];
  return null;
}
function looksJs(c, q) {
  if (!c || c.length > 2000) return false;
  // prose: three words in a row that are not code
  const bare = c.replace(/(["'])(?:\\.|(?!\1).)*\1/g, "''");
  if (/[A-Za-z]{2,}\s+[A-Za-z]{2,}\s+[A-Za-z]{2,}/.test(bare.replace(/\b(typeof|new|in|of|instanceof|void|delete|return)\b/g, "+"))) return false;
  if (!/[()[\]'"=+\-*/<>!.%&|`]/.test(c) && !/\btypeof\b|\b(NaN|Infinity)\b/.test(c)) return false;
  return JSCTX.test(q) || JSSYN.test(c) || /(["']).*\1\s*[-+*/]|[-+*/]\s*(["'])/.test(c);
}
function needs(q, lang) {
  const c = code(q);
  return looksJs(c, q) ? ["js:" + c.replace(/\s*\?$/, "")] : [];
}

// pitfalls worth a sentence: [pattern on the code, English, Estonian]
var NOTES = [
  [/\.sort\(\s*\)/, "sort() without a compare function compares the elements as strings; for numbers use .sort((a, b) => a - b).", "sort() ilma võrdlusfunktsioonita võrdleb elemente sõnedena; arvude jaoks .sort((a, b) => a - b)."],
  [/0\.1\s*\+\s*0\.2|\d\.\d+\s*[-+]\s*\d\.\d+/, "Numbers are binary floating point (IEEE 754 doubles): 0.1 and 0.2 have no exact binary form, so their sum is 0.30000000000000004 and not exactly 0.3; compare with a tolerance like Math.abs(a - b) < Number.EPSILON.", "Arvud on kahendsüsteemi ujukomaarvud (IEEE 754): 0.1 ja 0.2 ei ole täpselt esitatavad, summa on 0.30000000000000004; võrdle tolerantsiga."],
  [/typeof\s+null/, "This is a historical bug in JavaScript kept for compatibility: null is not an object; test it with x === null.", "See on JavaScripti ajalooline viga: null ei ole objekt; kontrolli x === null."],
  [/(["'])\d*\1\s*\+|\+\s*(["'])\d*\2/, "With a string, + concatenates (the number is converted to a string).", "Sõnega teeb + liitmise asemel kokkukleepimise."],
  [/(["'])\d*\1\s*[-*/]|[-*/]\s*(["'])\d*\2/, "-, * and / convert strings to numbers first.", "-, * ja / teisendavad sõned enne arvudeks."],
  [/NaN\s*[!=]==?\s*NaN/, "NaN is not equal to anything, itself included; test with Number.isNaN(x).", "NaN ei võrdu millegagi, ka iseendaga; kontrolli Number.isNaN(x)."],
  [/==(?!=)/, "== converts types before comparing; === does not (prefer ===).", "== teisendab tüüpe enne võrdlemist, === mitte."],
  [/parseInt\(/, "parseInt reads digits from the start and stops at the first non-digit; give the radix: parseInt(s, 10).", "parseInt loeb numbreid algusest kuni esimese mittenumbrini; anna alus: parseInt(s, 10)."],
  [/Math\.(max|min)\(\s*\)/, "With no arguments Math.max() is -Infinity and Math.min() is Infinity (the identities of max and min).", "Ilma argumentideta Math.max() on -Infinity ja Math.min() Infinity."],
];

function answer(q, lang, ctx) {
  const P = (ctx && ctx.probes) || {};
  const key = Object.keys(P).find(k => k.startsWith("js:"));
  if (!key) return null;
  const c = key.slice(3), r = P[key];
  let out;
  if (r.ok) {
    const shown = r.value;
    out = r.log && r.log.length
      ? say(lang, "Running it prints:\n" + r.log.join("\n") + (r.type !== "undefined" ? "\nand the expression's value is " + shown + "." : ""), "Käivitamisel prinditakse:\n" + r.log.join("\n") + (r.type !== "undefined" ? "\nja avaldise väärtus on " + shown + "." : ""))
      : say(lang, "`" + c + "` gives " + shown + (r.type && r.type !== "object" && r.type !== "undefined" ? " (a " + r.type + ")" : "") + ".", "`" + c + "` annab " + shown + ".");
  } else {
    out = say(lang, "`" + c + "` throws " + r.error + ".", "`" + c + "` viskab vea " + r.error + ".");
  }
  const notes = NOTES.filter(n => n[0].test(c)).slice(0, 2).map(n => say(lang, n[1], n[2]));
  return out + (notes.length ? " " + notes.join(" ") : "") + say(lang, " (run in AI-OS's JavaScript engine)", " (käivitatud AI-OS-i JavaScripti mootoris)");
}

function facts(q, lang) {
  const out = [];
  for (const n of NOTES) if (n[0].test(String(q))) out.push(n[1]);
  return out.slice(0, 2);
}

// The JavaScript code blocks of an answer must parse.
function check(q, a, lang) {
  const blocks = String(a).match(/```([a-z]*)\n([\s\S]*?)```/g) || [];
  for (const b of blocks) {
    const m = b.match(/```([a-z]*)\n([\s\S]*?)```/), lang2 = m[1].toLowerCase(), c = m[2];
    if (lang2 && !/^(js|javascript|mjs|node)$/.test(lang2)) continue;
    if (!lang2 && !/\b(function|const|let|var|=>|console\.)/.test(c)) continue;
    // modules, JSX and TypeScript do not parse as a function body
    if (/^\s*(import|export)\b/m.test(c) || /<[A-Za-z][^>]*\/?>/.test(c) || /:\s*(string|number|boolean|any)\b|\binterface\s/.test(c)) continue;
    try { new Function(c.replace(/^#!.*\n/, "")); }
    catch (e) { return "your JavaScript does not parse: " + e.name + ": " + e.message; }
  }
  return null;
}
