// name: convert_units
// description: Convert length, mass, volume, speed and temperature units (km, miles, feet, kg, pounds, litres, gallons, km/h, mph, °C, °F).
// keywords: convert, conversion, teisenda, miles, miili, miil, km, kilometres, kilomeetrit, feet, jalga, inches, tolli, pounds, naela, kg, kilo, litres, liitrit, gallons, gallonit, fahrenheit, celsius, mph, km/h, sõlme, knots
// params: {"value": "number", "from": "string", "to": "string"}
// test: run({value: 5, from: "mi", to: "km"}, "en") === "5 mi = 8.04672 km."
// test: run({value: 100, from: "F", to: "C"}, "et") === "100 °F = 37,777778 °C."
// test: run({value: 3, from: "kg", to: "lb"}, "en") === "3 kg = 6.613868 lb."
// test: JSON.stringify(match("How many km is 5 miles?")) === '{"value":5,"from":"mi","to":"km"}'
// test: JSON.stringify(match("convert 100 F to C")) === '{"value":100,"from":"F","to":"C"}'
// test: JSON.stringify(match("Mitu kilomeetrit on 26,2 miili?")) === '{"value":26.2,"from":"mi","to":"km"}'
// test: JSON.stringify(match("6 jalga sentimeetrites")) === '{"value":6,"from":"ft","to":"cm"}'
// test: JSON.stringify(match("70 kg in pounds")) === '{"value":70,"from":"kg","to":"lb"}'
// test: match("5 apples in pears") === null
// test: run({value: 1, from: "kg", to: "km"}, "en").includes("cannot")
const U = {
  mm: ["length", 0.001], cm: ["length", 0.01], m: ["length", 1], km: ["length", 1000],
  in: ["length", 0.0254], ft: ["length", 0.3048], yd: ["length", 0.9144], mi: ["length", 1609.344], nmi: ["length", 1852],
  g: ["mass", 0.001], kg: ["mass", 1], t: ["mass", 1000], oz: ["mass", 0.028349523125], lb: ["mass", 0.45359237],
  ml: ["volume", 0.001], dl: ["volume", 0.1], l: ["volume", 1], gal: ["volume", 3.785411784], cup: ["volume", 0.2365882365],
  "m/s": ["speed", 1], "km/h": ["speed", 1 / 3.6], mph: ["speed", 0.44704], kn: ["speed", 1852 / 3600],
  C: ["temp"], F: ["temp"], K: ["temp"],
};
const ALIAS = [
  [/^(mm|millimet(?:er|re)s?|millimeet(?:er|rit|rites|riks))$/, "mm"], [/^(cm|centimet(?:er|re)s?|sentimeet(?:er|rit|rites|riks))$/, "cm"],
  [/^(km|kilomet(?:er|re)s?|kilomeet(?:er|rit|rites|riks|rid))$/, "km"], [/^(m|met(?:er|re)s?|meet(?:er|rit|rites|riks))$/, "m"],
  [/^(in|inch|inches|toll|tolli|tollides|tollis)$/, "in"], [/^(ft|foot|feet|jalg|jalga|jalgades)$/, "ft"], [/^(yd|yards?|jard|jardi)$/, "yd"],
  [/^(mi|miles?|miil|miili|miilides|miilid)$/, "mi"], [/^(nmi|nautical miles?|meremiil|meremiili)$/, "nmi"],
  [/^(g|grams?|grammes?|gramm|grammi|grammides)$/, "g"], [/^(kg|kilos?|kilograms?|kilogramm|kilogrammi|kilogrammides|kilodes)$/, "kg"],
  [/^(t|tonnes?|tons?|tonn|tonni)$/, "t"], [/^(oz|ounces?|unts|untsi)$/, "oz"], [/^(lb|lbs|pounds?|nael|naela|naeltes)$/, "lb"],
  [/^(ml|millilit(?:er|re)s?|milliliit(?:er|rit|rites))$/, "ml"], [/^(dl|detsiliit(?:er|rit)|decilit(?:er|re)s?)$/, "dl"],
  [/^(l|lit(?:er|re)s?|liit(?:er|rit|rites|rid))$/, "l"], [/^(gal|gallons?|gallon|gallonit|gallonites)$/, "gal"], [/^(cups?|tass|tassi)$/, "cup"],
  [/^(m\/s|meters per second|metres per second)$/, "m/s"], [/^(km\/h|kmh|kph|kilometers per hour|kilometres per hour)$/, "km/h"],
  [/^(mph|miles per hour)$/, "mph"], [/^(kn|knots?|sõlm|sõlme|sõlmes)$/, "kn"],
  [/^(°?c|celsius|celsiuse|celsiuses|kraadi celsiust)$/, "C"], [/^(°?f|fahrenheit|fahrenheiti|fahrenheitides|fahrenheitis)$/, "F"], [/^(k|kelvin|kelvinit|kelvinites)$/, "K"],
];
function unit(w) {
  w = String(w).trim().replace(/^°\s*/, "°");
  for (const [re, u] of ALIAS) if (re.test(w)) return u;
  return null;
}
const W = "([a-zõäöü°/]+(?: per (?:second|hour))?)";
function match(q) {
  q = norm(q).replace(/^(how many|how much|convert|what is|mitu|kui palju|teisenda)\s+/, "");
  let m = q.match(new RegExp("^" + W + "\\s+(?:is|are|on)\\s+" + N + "\\s*" + W + "$"));
  if (m && unit(m[1]) && unit(m[3])) return { value: num(m[2]), from: unit(m[3]), to: unit(m[1]) };
  m = q.match(new RegExp("^" + N + "\\s*" + W + "\\s+(?:in|to|into|in\\s+to)\\s+" + W + "$"));
  if (m && unit(m[2]) && unit(m[3])) return { value: num(m[1]), from: unit(m[2]), to: unit(m[3]) };
  // Estonian: "6 jalga sentimeetrites", "100 F celsiuses"
  m = q.match(new RegExp("^" + N + "\\s*" + W + "\\s+" + W + "$"));
  if (m && unit(m[2]) && unit(m[3]) && /(tes|tites|ites|des|ses|s)$/.test(m[3])) return { value: num(m[1]), from: unit(m[2]), to: unit(m[3]) };
  return null;
}
function temp(v, f, t) {
  const c = f === "C" ? v : f === "F" ? (v - 32) * 5 / 9 : v - 273.15;
  return t === "C" ? c : t === "F" ? c * 9 / 5 + 32 : c + 273.15;
}
function run(a, lang) {
  const f = unit(a.from) || a.from, t = unit(a.to) || a.to;
  const uf = U[f], ut = U[t];
  if (!uf || !ut || uf[0] !== ut[0]) return lang === "et" ? "Ühikut " + a.from + " ei saa teisendada ühikuks " + a.to + "." : "I cannot convert " + a.from + " to " + a.to + ".";
  const v = uf[0] === "temp" ? temp(a.value, f, t) : a.value * uf[1] / ut[1];
  const sym = (u) => (u === "C" || u === "F" ? "°" + u : u);
  return fmt(a.value, lang) + " " + sym(f) + " = " + fmt(v, lang) + " " + sym(t) + ".";
}
