// name: percent_of
// description: A percentage of a number, e.g. 15% of 240.
// keywords: percent, protsent, %
// params: {"percent": "number", "of": "number"}
// test: run({percent: 15, of: 240}, "en") === "15% of 240 is 36."
// test: run({percent: 12.5, of: 80}, "et") === "12,5% arvust 80 on 10."
// test: JSON.stringify(match("Mis on 15% 240-st?")) === '{"percent":15,"of":240}'
// test: JSON.stringify(match("what is 15 % of 240")) === '{"percent":15,"of":240}'
// test: JSON.stringify(match("palju on 7,5% 1200st")) === '{"percent":7.5,"of":1200}'
// test: match("15% more than 240") === null
// test: match("15% of my salary") === null
function match(q) {
  q = norm(q);
  let m = q.match(new RegExp("^(?:what(?:'s| is)|how much is|calculate|mis on|kui palju on|palju on|arvuta)?\\s*" + N + "\\s*%\\s*(?:of|arvust)?\\s*" + N + "(?:\\s*-?\\s*(?:st|ist|est|ust|s))?$"));
  if (!m) return null;
  return { percent: num(m[1]), of: num(m[2]) };
}
function run(a, lang) {
  const v = a.percent * a.of / 100;
  return lang === "et" ? fmt(a.percent, "et") + "% arvust " + fmt(a.of, "et") + " on " + fmt(v, "et") + "."
                       : fmt(a.percent) + "% of " + fmt(a.of) + " is " + fmt(v) + ".";
}
