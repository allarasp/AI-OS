// juhan: math
// uses: mathjs
// The Mathematics Juhan's engine: answers what can be computed exactly
// with math.js (third_party/mathjs), without the language model:
// arithmetic, powers and factorials with big integers, derivatives,
// equations (polynomials exactly up to degree 2, numerically above),
// simplification (with polynomial division), definite integrals
// (Simpson), statistics, number theory, combinatorics, matrices, units,
// fractions, logarithms, loans and circle areas. Otherwise facts() hands
// the model what math.js computed from the question.
// test: answer("How do I compute a derivative in the AI-OS console?", "en", {}) === null
// test: answer("What is the derivative of x^3 * sin(x)?", "en", {}).includes("3 x^2 sin(x) + x^3 cos(x)")
// test: answer("Solve 3x + 7 = 25.", "en", {}) === "x = 6"
// test: answer("Solve the equation x^2 - 5x + 6 = 0.", "en", {}) === "x = 2 or x = 3"
// test: answer("Lahenda võrrand x^2 + 1 = 0", "et", {}) === "Reaalarvulisi lahendeid ei ole (x = -i või x = i)."
// test: answer("solve x^3 - 2x - 5 = 0", "en", {}).startsWith("x ≈ 2.0945514")
// test: answer("What is the standard deviation of 2, 4, 4, 4, 5, 5, 7, 9? Use the population standard deviation.", "en", {}).includes("= 2")
// test: answer("What is the sample standard deviation of 1, 2, 3, 4?", "en", {}).includes("1.290994")
// test: answer("What is the median of 7, 1, 3, 9, 4, 12?", "en", {}).includes("5.5")
// test: answer("Mis on arvude 3, 5, 10 keskmine?", "et", {}).includes("6")
// test: answer("A car drives 150 km at 60 km/h and then 150 km at 100 km/h. What is its average speed?", "en", {}) === null
// test: answer("What is the average of 4, 8 and 15?", "en", {}).includes("9")
// test: answer("Is 2027 a prime number?", "en", {}).startsWith("Yes")
// test: answer("Is 91 prime?", "en", {}).includes("7 × 13")
// test: answer("What is the greatest common divisor of 462 and 1071?", "en", {}).includes("21")
// test: answer("Kui palju on 2 astmel 64?", "et", {}).includes("18446744073709551616")
// test: answer("What is the determinant of the matrix [[2, 1], [7, 4]]?", "en", {}).includes("1")
// test: answer("Convert 72 km/h to m/s.", "en", {}).includes("20 m / s")
// test: answer("What is the integral of 2x from 0 to 3?", "en", {}).includes("= 9")
// test: answer("Mitu kombinatsiooni on 5 elemendi valimiseks 20 hulgast?", "et", {}).includes("15504")
// test: answer("A loan of 15000 euros at 6% yearly interest for 5 years: what is the monthly payment?", "en", {}).includes("289.99")
// test: answer("What is 15! (15 factorial)?", "en", {}).includes("1307674368000")
// test: answer("Simplify (x^2 - 1)/(x - 1).", "en", {}).includes("x + 1")
// test: answer("What is the area of a circle with radius 4 cm, rounded to two decimals?", "en", {}).includes("50.27")
// test: answer("Mis on 0,125 murruna?", "et", {}).includes("1/8")
// test: answer("What is log base 2 of 1024?", "en", {}).includes("10")
// test: answer("What is 17.5% of 2480?", "en", {}).includes("434")
// test: answer("arvuta (12 + 3) * 4", "et", {}).includes("60")
// test: answer("How many ways can 3 people be chosen from 12?", "en", {}).includes("220")
// test: answer("What is 2/7 rounded to 4 decimal places?", "en", {}).includes("0.2857")
// test: answer("What is sqrt(2) to 5 decimals?", "en", {}).includes("1.41421")
// test: answer("What is the lcm of 4, 6 and 10?", "en", {}).includes("60")
// test: answer("What are the prime factors of 360?", "en", {}).includes("2^3 × 3^2 × 5")
// test: answer("Tell me about the history of algebra", "en", {}) === null
// test: answer("What is the capital of France?", "en", {}) === null
// test: facts("If I have 3 apples and buy 17 more boxes of 12, how many apples?", "en", {}).length === 0
// test: facts("Explain why the derivative of x^2 is 2x", "en", {}).some(f => f.includes("2 * x"))

var M = math;

// ---------------------------------------------------------------- helpers
function et(lang) { return lang === "et"; }
function say(lang, en, ee) { return et(lang) ? ee : en; }
// text -> math.js syntax: Unicode operators, implicit "2x", decimal commas
function mexpr(s) {
  return String(s)
    .replace(/[×·]/g, "*").replace(/÷/g, "/").replace(/−/g, "-")
    .replace(/²/g, "^2").replace(/³/g, "^3").replace(/√\s*\(/g, "sqrt(").replace(/√\s*(\d+(?:\.\d+)?)/g, "sqrt($1)")
    .replace(/(\d),(\d)/g, "$1.$2")
    .replace(/\bln\(/g, "log(")
    .trim();
}
// text that can be a formula: besides function names, only one- and
// two-letter names (variables), so prose like "in the console" is not one
function looksMath(t) {
  const rest = String(t).toLowerCase().replace(/\b(a?sinh?|a?cosh?|a?tanh?|exp|log\d*|ln|sqrt|abs|pi|cbrt)\b/g, " ");
  return /[a-z0-9]/.test(rest) && !/[a-z]{3,}/.test(rest);
}
// a number as text: integers exactly, others to 10 significant digits
function show(v, lang) {
  let s;
  if (typeof v === "number") {
    if (Number.isInteger(v) && Math.abs(v) < 1e21) s = String(v);
    else s = String(Number(v.toPrecision(10)));
  } else if (v && v.isBigNumber) {
    s = v.isInteger() ? v.toFixed(0) : M.format(v, { precision: 20 });
  } else if (v && v.isFraction) {
    s = M.format(v);
  } else {
    s = M.format(v, { precision: 10 });
  }
  return et(lang) && /^-?\d+\.\d+$/.test(s) ? s.replace(".", ",") : s;
}
// pretty expression text: "3 * x ^ 2 * sin(x)" -> "3 x^2 sin(x)"
function pretty(node) {
  return node.toString().replace(/ \^ /g, "^").replace(/(\d|\)|[a-z]) \* (?=[a-z(])/gi, "$1 ").replace(/(\w) \* (\w)/g, "$1 $2");
}
function list(s) {
  const xs = String(s).match(/-?\d+(?:[.,]\d+)?/g) || [];
  return xs.map(num);
}
function vars(node) {
  const v = new Set();
  node.traverse(function (n) { if (n.isSymbolNode && !M[n.name] && n.name !== "e" && n.name !== "pi" && n.name !== "i") v.add(n.name); });
  return [...v];
}
// polynomial coefficients (lowest first) of an expression in one variable
function coeffs(s) {
  try {
    const r = M.rationalize(s, {}, true);
    if (r.denominator && r.denominator.toString() !== "1") return null;
    return r.coefficients.map(Number);
  } catch (e) { return null; }
}
function polyText(c, v) {
  const parts = [];
  for (let k = c.length - 1; k >= 0; k--) {
    const a = c[k];
    if (Math.abs(a) < 1e-12) continue;
    const mag = Math.abs(a), sign = a < 0 ? "-" : "+";
    const coef = k === 0 ? show(mag) : (mag === 1 ? "" : show(mag) + " ");
    const pw = k === 0 ? "" : (k === 1 ? v : v + "^" + k);
    parts.push([sign, (coef + pw).trim()]);
  }
  if (!parts.length) return "0";
  return parts.map((p, i) => i === 0 ? (p[0] === "-" ? "-" : "") + p[1] : " " + p[0] + " " + p[1]).join("");
}
// polynomial division: quotient and remainder (lowest-first arrays)
function pdiv(n, d) {
  n = n.slice(); const q = new Array(Math.max(n.length - d.length + 1, 1)).fill(0);
  while (n.length >= d.length && n.some(x => Math.abs(x) > 1e-12)) {
    const k = n.length - d.length, f = n[n.length - 1] / d[d.length - 1];
    q[k] = f;
    for (let i = 0; i < d.length; i++) n[i + k] -= f * d[i];
    n.pop();
  }
  return [q, n];
}
// real roots of f in [lo, hi]: sign changes on a grid, then bisection
function roots(f, lo, hi) {
  const out = [], steps = 4000, h = (hi - lo) / steps;
  let x0 = lo, y0 = f(x0);
  for (let i = 1; i <= steps; i++) {
    const x1 = lo + i * h, y1 = f(x1);
    if (!isFinite(y0) || !isFinite(y1)) { x0 = x1; y0 = y1; continue; }
    if (y0 === 0) out.push(x0);
    else if (y0 * y1 < 0) {
      let a = x0, b = x1, fa = y0;
      for (let k = 0; k < 80; k++) { const m = (a + b) / 2, fm = f(m); if (fa * fm <= 0) b = m; else { a = m; fa = fm; } }
      out.push((a + b) / 2);
    }
    x0 = x1; y0 = y1;
  }
  return out.filter((r, i) => i === 0 || Math.abs(r - out[i - 1]) > 1e-9);
}

// --------------------------------------------------------------- solvers
function solve(eq, lang) {
  const sides = eq.split("=");
  if (sides.length !== 2) return null;
  const e = "(" + mexpr(sides[0]) + ") - (" + mexpr(sides[1]) + ")";
  let node;
  try { node = M.parse(e); } catch (x) { return null; }
  const vs = vars(node);
  if (vs.length !== 1) return null;
  const v = vs[0];
  const c = coeffs(e);
  if (c && c.length === 2) {
    const x = -c[0] / c[1];
    return v + " = " + show(Number.isInteger(x) ? x : M.fraction(x).valueOf() === x ? M.format(M.fraction(x)) : x, lang);
  }
  if (c && c.length === 3) {
    const [cc, b, a] = c, d = b * b - 4 * a * cc;
    if (d < 0) {
      const re = -b / (2 * a), im = Math.sqrt(-d) / (2 * a);
      const z = (s) => (re === 0 ? "" : show(re) + " ") + (re === 0 ? (s < 0 ? "-" : "") : (s < 0 ? "- " : "+ ")) + (Math.abs(im) === 1 ? "" : show(Math.abs(im))) + "i";
      return say(lang, "No real solutions (" + v + " = " + z(-1) + " or " + v + " = " + z(1) + ").", "Reaalarvulisi lahendeid ei ole (" + v + " = " + z(-1) + " või " + v + " = " + z(1) + ").");
    }
    const r = [(-b - Math.sqrt(d)) / (2 * a), (-b + Math.sqrt(d)) / (2 * a)].sort((p, q) => p - q);
    if (d === 0) return v + " = " + show(r[0], lang);
    return r.map(x => v + " = " + show(x, lang)).join(say(lang, " or ", " või "));
  }
  // numerically: real roots in [-1000, 1000]
  let f;
  try { const cf = node.compile(); f = x => { const s = {}; s[v] = x; return cf.evaluate(s); }; } catch (x) { return null; }
  const rs = roots(f, -1000, 1000);
  if (!rs.length) return say(lang, "No real solution between -1000 and 1000.", "Reaalarvulist lahendit vahemikus -1000 kuni 1000 ei leitud.");
  return rs.map(x => v + " ≈ " + show(x, lang)).join(say(lang, " or ", " või ")) + say(lang, " (numerically)", " (numbriliselt)");
}

function integral(e, a, b) {
  const node = M.parse(mexpr(e)), vs = vars(node);
  if (vs.length > 1) return null;
  const v = vs[0] || "x", cf = node.compile();
  const f = x => { const s = {}; s[v] = x; return cf.evaluate(s); };
  const n = 2000, h = (b - a) / n;
  let s = f(a) + f(b);
  for (let i = 1; i < n; i++) s += f(a + i * h) * (i % 2 ? 4 : 2);
  const r = s * h / 3;
  return Math.abs(r - Math.round(r)) < 1e-9 ? Math.round(r) : r;
}

function factorText(n) {
  const fs = [];
  let m = n;
  for (let p = 2; p * p <= m; p++) { let k = 0; while (m % p === 0) { m /= p; k++; } if (k) fs.push(k > 1 ? p + "^" + k : String(p)); }
  if (m > 1) fs.push(String(m));
  return fs.join(" × ");
}

// ---------------------------------------------------------------- answer
// The question, cleaned: lower case, no question words at the end.
function clean(q) {
  return String(q).replace(/\s+/g, " ").trim().replace(/[?!.]+$/, "").replace(/\?\s*(use|kasuta).*$/i, "");
}

function answer(q, lang) {
  const s = clean(q), l = s.toLowerCase();
  let m;
  // derivative
  if ((m = l.match(/(?:derivative|tuletis)\s+(?:of\s+|funktsioonist\s+)?(.+?)(?:\s+(?:with respect to|wrt|by|muutuja)\s+([a-z]))?$/))) {
    if (looksMath(m[1].replace(/[.?!]+$/, ""))) try {
      const node = M.parse(mexpr(m[1])), v = m[2] || vars(node)[0] || "x";
      const d = M.derivative(node, v);
      return say(lang, "The derivative of " + pretty(node) + " with respect to " + v + " is " + pretty(d) + ".", "Avaldise " + pretty(node) + " tuletis muutuja " + v + " järgi on " + pretty(d) + ".");
    } catch (e) { return null; }
  }
  // equations
  if ((m = s.match(/^(?:solve|lahenda|find|leia)\s*(?:the\s+)?(?:equation|võrrand)?\s*:?\s*(.+=.+?)(?:\s+for\s+[a-z])?$/i)) || (/=/.test(s) && /^[\dxyz\s+\-*/^().,=a-z²³]+$/i.test(s) && /[xyz]/i.test(s) && (m = [s, s]))) {
    return solve(m[1], lang);
  }
  // simplify (with polynomial division)
  if ((m = s.match(/^(?:simplify|lihtsusta)\s+(.+)$/i))) {
    const e = mexpr(m[1]);
    try {
      const r = M.rationalize(e, {}, true);
      const num_ = r.numerator, den = r.denominator;
      const vs = vars(M.parse(e));
      if (vs.length === 1 && den && den.toString() !== "1") {
        const cn = coeffs(num_.toString()), cd = coeffs(den.toString());
        if (cn && cd) {
          const [qq, rem] = pdiv(cn, cd);
          if (rem.every(x => Math.abs(x) < 1e-12)) return say(lang, pretty(M.parse(e)) + " = " + polyText(qq, vs[0]) + " (for " + vs[0] + " where " + pretty(den) + " ≠ 0).", pretty(M.parse(e)) + " = " + polyText(qq, vs[0]) + " (kui " + pretty(den) + " ≠ 0).");
        }
      }
      return pretty(M.parse(e)) + " = " + pretty(M.simplify(e)) + ".";
    } catch (x) { return null; }
  }
  // definite integral
  if ((m = l.match(/(?:integral|integraal)\s+(?:of\s+)?(.+?)\s+(?:from|vahemikus|alates)\s+(-?[\d.,]+)\s+(?:to|kuni|ja)\s+(-?[\d.,]+)/))) {
    try {
      const r = integral(m[1], num(m[2]), num(m[3]));
      if (r === null) return null;
      return say(lang, "∫ " + pretty(M.parse(mexpr(m[1]))) + " from " + m[2] + " to " + m[3] + " = " + show(r, lang) + ".", "∫ " + pretty(M.parse(mexpr(m[1]))) + " vahemikus " + m[2] + " kuni " + m[3] + " = " + show(r, lang) + ".");
    } catch (x) { return null; }
  }
  // statistics over a list of numbers
  const xs = list(s);
  // only a plain list of numbers: "150 km at 60 km/h" is a word problem
  // (an average speed is total distance / total time, not a mean)
  const measured = /\d\s*(?:km|m|cm|mm|h|min|s|kg|g|l|ml|€|eur|euros?|%|mph|kmh|tundi|minutit)\b|\d\s*€|speed|kiirus|\bper\b|\/h\b/i.test(s);
  if (xs.length >= 2 && !measured) {
    if (/standard deviation|standardhälve|std\b/.test(l)) {
      const sample = /sample|valimi/.test(l);
      const v = M.std(xs, sample ? "unbiased" : "uncorrected");
      return say(lang, "The " + (sample ? "sample" : "population") + " standard deviation of " + xs.join(", ") + " is σ = " + show(v, lang) + ".", (sample ? "Valimi" : "Populatsiooni") + " standardhälve on σ = " + show(v, lang) + ".");
    }
    if (/\bvariance\b|dispersioon/.test(l)) {
      const sample = /sample|valimi/.test(l);
      return say(lang, "The variance is " + show(M.variance(xs, sample ? "unbiased" : "uncorrected"), lang) + ".", "Dispersioon on " + show(M.variance(xs, sample ? "unbiased" : "uncorrected"), lang) + ".");
    }
    if (/median|mediaan/.test(l)) return say(lang, "The median of " + xs.join(", ") + " is " + show(M.median(xs), lang) + ".", "Mediaan on " + show(M.median(xs), lang) + ".");
    if (/\b(mean|average)\b|keskmine/.test(l)) return say(lang, "The mean of " + xs.join(", ") + " is " + show(M.mean(xs), lang) + ".", "Keskmine on " + show(M.mean(xs), lang) + ".");
    if (/\bmode\b|(^|[^a-zõäöü])mood([^a-zõäöü]|$)/.test(l)) return say(lang, "The mode is " + M.mode(xs).join(", ") + ".", "Mood on " + M.mode(xs).join(", ") + ".");
    if (/greatest common divisor|\bgcd\b|suurim ühistegur|süt/.test(l)) return say(lang, "The greatest common divisor of " + xs.join(" and ") + " is " + M.gcd(...xs) + ".", "Suurim ühistegur on " + M.gcd(...xs) + ".");
    if (/least common multiple|\blcm\b|vähim ühiskordne|vük/.test(l)) return say(lang, "The least common multiple of " + xs.join(", ") + " is " + M.lcm(...xs) + ".", "Vähim ühiskordne on " + M.lcm(...xs) + ".");
  }
  // combinations and permutations: "choose 5 from 20", "20 choose 5"
  if (/combination|kombinatsioon|choose|chosen|valimiseks|valida|ways to (pick|choose)|ways can .* be (picked|chosen|selected)/.test(l) && !/order|järjest/.test(l) && xs.length === 2) {
    const n = Math.max(...xs), k = Math.min(...xs);
    return say(lang, "C(" + n + ", " + k + ") = " + M.combinations(n, k) + " combinations.", "C(" + n + ", " + k + ") = " + M.combinations(n, k) + " kombinatsiooni.");
  }
  if (/permutation|permutatsioon|arrangements/.test(l) && xs.length === 2) {
    const n = Math.max(...xs), k = Math.min(...xs);
    return "P(" + n + ", " + k + ") = " + M.permutations(n, k) + ".";
  }
  // primes
  if ((m = l.match(/(?:is|kas)\s+(\d+)\s+(?:a\s+)?(?:prime|algarv)/))) {
    const n = Number(m[1]);
    if (!Number.isSafeInteger(n)) return null;
    if (M.isPrime(n)) return say(lang, "Yes, " + n + " is a prime number.", "Jah, " + n + " on algarv.");
    return say(lang, "No, " + n + " is not prime: " + n + " = " + factorText(n) + ".", "Ei, " + n + " ei ole algarv: " + n + " = " + factorText(n) + ".");
  }
  if ((m = l.match(/(?:prime factors?|factori[sz]e|algtegur\w*)\s+(?:of\s+)?(\d+)/)) || (m = l.match(/(\d+)\s+algtegur/))) {
    const n = Number(m[1]);
    return Number.isSafeInteger(n) && n > 1 ? n + " = " + factorText(n) : null;
  }
  // factorial
  if ((m = l.match(/(\d+)\s*!/)) || (m = l.match(/(?:factorial of|faktoriaal)\s+(\d+)/)) || (m = l.match(/(\d+)\s+factorial/))) {
    const n = Number(m[1]);
    if (n > 500) return null;
    return n + "! = " + M.factorial(M.bignumber(n)).toFixed(0);
  }
  // powers: "2 to the power of 64", "2 astmel 64", "2^64"
  if ((m = l.match(/(-?\d+(?:[.,]\d+)?)\s*(?:to the power of|astmel|\*\*|\^)\s*(\d+)\s*$/)) || (m = l.match(/(?:what is|how much is|mis on|kui palju on|arvuta)\s+(-?\d+(?:[.,]\d+)?)\s*(?:to the power of|astmel|\^|\*\*)\s*(\d+)/))) {
    const b = num(m[1]), e = Number(m[2]);
    if (Number.isInteger(b) && e <= 4096) return show(b) + "^" + e + " = " + M.bignumber(b).pow(e).toFixed(0);
    return show(b, lang) + "^" + e + " = " + show(Math.pow(b, e), lang);
  }
  // logarithms
  if ((m = l.match(/log(?:arithm)?\s*(?:base|alusel)\s*(\d+(?:[.,]\d+)?)\s*(?:of\s+)?(\d+(?:[.,]\d+)?)/)) || (m = l.match(/log_?(\d+)\s*\(?\s*(\d+(?:[.,]\d+)?)/))) {
    return "log" + m[1] + "(" + m[2] + ") = " + show(M.log(num(m[2]), num(m[1])), lang);
  }
  // loans (annuity)
  if (/loan|laen|mortgage|kodulaen/.test(l) && /month|kuu/.test(l) && (m = l.match(/(\d[\d ,.]*)\s*(?:euros?|eur|€|dollars?|\$)?[^%\d]*?(\d+(?:[.,]\d+)?)\s*%[^\d]*?(\d+)\s*(years?|aasta\w*|months?|kuu\w*)/))) {
    const p = num(m[1].replace(/[ ,](?=\d{3}\b)/g, "")), r = num(m[2]) / 1200, n = /month|kuu/.test(m[4]) ? Number(m[3]) : Number(m[3]) * 12;
    const pay = r === 0 ? p / n : p * r / (1 - Math.pow(1 + r, -n));
    const total = pay * n;
    return say(lang, "The monthly payment is " + pay.toFixed(2) + " (" + n + " payments, " + total.toFixed(2) + " in total, " + (total - p).toFixed(2) + " interest).", "Igakuine makse on " + pay.toFixed(2).replace(".", ",") + " (" + n + " makset, kokku " + total.toFixed(2).replace(".", ",") + ", intressi " + (total - p).toFixed(2).replace(".", ",") + ").");
  }
  // circles
  if ((m = l.match(/area of a circle with (?:a )?(radius|diameter) (?:of )?(\d+(?:[.,]\d+)?)\s*([a-zµ]*)/)) || (m = l.match(/ringi pindala.*?(raadius|läbimõõt)\w*\s*(?:on\s+)?(\d+(?:[.,]\d+)?)\s*([a-zµ]*)/))) {
    let r = num(m[2]); if (/diameter|läbimõõt/.test(m[1])) r /= 2;
    const a = Math.PI * r * r, u = m[3] ? " " + m[3] + "²" : "";
    return say(lang, "A = πr² = π × " + show(r) + "² ≈ " + a.toFixed(2) + u + ".", "A = πr² ≈ " + a.toFixed(2).replace(".", ",") + u + ".");
  }
  // fractions: "0.125 as a fraction"
  if ((m = l.match(/(-?\d+[.,]\d+)\s*(?:as a fraction|murruna|harilikuks murruks)/))) {
    return show(num(m[1]), lang) + " = " + M.format(M.fraction(num(m[1])));
  }
  // decimals: "sqrt(2) to 5 decimals"
  if ((m = s.match(/^(?:what is|mis on|arvuta)?\s*(.+?)\s+(?:rounded\s+to|to|with|ümardatult)\s+(\d+)\s+(?:decimals?|decimal places|kohta|komakohta|komakohani)$/i))) {
    try { const v = M.evaluate(mexpr(m[1])); if (typeof v === "number") return pretty(M.parse(mexpr(m[1]))) + " ≈ " + v.toFixed(Number(m[2])); } catch (x) {}
  }
  // matrices
  if ((m = s.match(/(determinant|inverse|transpose|determinant|pöördmaatriks|determinanti?)\D*?(\[\s*\[.*\]\s*\])/i))) {
    try {
      const A = JSON.parse(m[2]);
      if (/determinant/i.test(m[1])) return "det " + JSON.stringify(A) + " = " + show(M.det(A), lang);
      if (/inverse|pöörd/i.test(m[1])) return M.format(M.inv(A), { precision: 10 });
      return JSON.stringify(M.transpose(A));
    } catch (x) { return null; }
  }
  // units: "convert 72 km/h to m/s", "how many inches is 30 cm"
  if ((m = s.match(/^(?:convert|teisenda|how much is|what is)?\s*(-?\d+(?:[.,]\d+)?\s*[a-zA-Z°µ/^0-9]+)\s+(?:to|in|into|->|=)\s+([a-zA-Z°µ/^0-9]+)$/i))) {
    try { const v = M.evaluate(mexpr(m[1]) + " to " + m[2]); return mexpr(m[1]) + " = " + M.format(v, { precision: 10 }); } catch (x) {}
  }
  // plain arithmetic: "what is 17.5% of 2480", "arvuta (12 + 3) * 4"
  if ((m = l.match(/(-?\d+(?:[.,]\d+)?)\s*%\s*(?:of|arvust|summast)\s+(-?\d+(?:[.,]\d+)?)/))) {
    const v = num(m[1]) * num(m[2]) / 100;
    return say(lang, m[1] + "% of " + m[2] + " is " + show(v, lang) + ".", m[1] + "% arvust " + m[2] + " on " + show(v, lang) + ".");
  }
  if ((m = s.match(/^(?:what is|what's|calculate|compute|evaluate|how much is|mis on|arvuta|kui palju on|leia)\s+([\d\s+\-*/^().,×÷−²³√%a-z]+)$/i))) {
    const e = mexpr(m[1]);
    if (!/\d/.test(e) || /[a-z]{2,}/i.test(e.replace(/sqrt|sin|cos|tan|log|exp|abs|pi/g, ""))) return null;
    try {
      const v = M.evaluate(e);
      if (typeof v !== "number" && !(v && (v.isBigNumber || v.isFraction || v.isComplex))) return null;
      return pretty(M.parse(e)) + " = " + show(v, lang);
    } catch (x) { return null; }
  }
  return null;
}

// What math.js can compute from a question it does not answer outright:
// expressions in it and derivatives of the functions it names.
function facts(q, lang) {
  const out = [];
  const exprs = String(q).match(/[\dxy][\dxy\s+\-*/^().×÷²³]*[+\-*/^×÷²³][\dxy\s+\-*/^().×÷²³]*/gi) || [];
  for (const e of exprs.slice(0, 3)) {
    const t = mexpr(e.trim());
    if (t.length < 3) continue;
    try {
      const node = M.parse(t), vs = vars(node);
      if (vs.length === 0) out.push("computed with math.js: " + t + " = " + show(node.evaluate()));
      else if (vs.length === 1) {
        out.push("computed with math.js: derivative of " + t + " with respect to " + vs[0] + " = " + M.derivative(node, vs[0]).toString());
      }
    } catch (x) {}
  }
  return out;
}
