// name: percent_change
// description: The percentage change from one value to another, e.g. from 80 to 100 is +25%.
// keywords: percent change, percentage change, protsent, muutus, kasv, kasvas, langes, increase, decrease, %
// params: {"from": "number", "to": "number"}
// test: run({from: 80, to: 100}, "en") === "From 80 to 100 is a change of +25%."
// test: run({from: 200, to: 150}, "et") === "Muutus 200-lt 150-le on -25%."
// test: JSON.stringify(match("What is the percentage change from 80 to 100?")) === '{"from":80,"to":100}'
// test: JSON.stringify(match("Mitu protsenti on muutus 80-lt 100-le?")) === '{"from":80,"to":100}'
// test: JSON.stringify(match("palk tõusis 1500-lt 1650-le, mitu protsenti see on")) === '{"from":1500,"to":1650}'
// test: match("from 80 to 100") === null
function match(q) {
  q = norm(q);
  if (!/(percent|protsent|%)/.test(q)) return null;
  let m = q.match(new RegExp("from\\s+" + N + "\\s+to\\s+" + N + "(?!\\s*(?:%|percent))")) ||
          q.match(new RegExp(N + "\\s*-?\\s*(?:lt|ilt|elt|ult|st|ist|est)\\s+" + N + "\\s*-?\\s*(?:le|ile|ele|ule|ni|ini)\\b"));
  if (!m) return null;
  return { from: num(m[1]), to: num(m[2]) };
}
function run(a, lang) {
  if (a.from === 0) return lang === "et" ? "Nullist muutust protsentides arvutada ei saa." : "A change from zero has no percentage.";
  const p = (a.to - a.from) / Math.abs(a.from) * 100;
  const s = (p > 0 ? "+" : "") + fmt(p, lang, 2) + "%";
  return lang === "et" ? "Muutus " + fmt(a.from, "et") + "-lt " + fmt(a.to, "et") + "-le on " + s + "."
                       : "From " + fmt(a.from) + " to " + fmt(a.to) + " is a change of " + s + ".";
}
