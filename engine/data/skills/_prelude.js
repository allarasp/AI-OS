// Shared by every skill (built-in and Juku's own): small helpers.
// norm(q): lowercase, single spaces, no trailing ?!. ; num("12,5") -> 12.5;
// fmt(x, lang, d): at most d decimals (6), Estonian decimal comma;
// money(x, lang): two decimals with the euro sign; N: a number pattern.
function norm(q) { return String(q).toLowerCase().replace(/\s+/g, " ").trim().replace(/[\s?!.]+$/, ""); }
function num(s) { return s == null ? NaN : Number(String(s).replace(/\s/g, "").replace(",", ".")); }
function fmt(x, lang, d) {
  d = d === undefined ? 6 : d;
  let v = Number(Number(x).toFixed(d));
  if (Object.is(v, -0)) v = 0;
  let s = Math.abs(v) >= 1e15 ? Number(x).toPrecision(6) : String(v);
  return lang === "et" ? s.replace(".", ",") : s;
}
function money(x, lang) { const s = Number(x).toFixed(2); return lang === "et" ? s.replace(".", ",") + " €" : "€" + s; }
const N = "(-?\\d+(?:[.,]\\d+)?)";
