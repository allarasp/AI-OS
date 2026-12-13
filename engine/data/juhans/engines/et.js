// juhan: et
// data: et_forms
// The Estonian language Juhan's engine: word forms from a table of 4486
// nouns and adjectives and 676 verbs (Wiktionary, CC BY-SA 4.0: see
// tables/et_forms.txt), the 14 cases in both numbers built from the
// genitive stems, comparison, verb forms; comma rules before conjunctions
// and the small-letter rule for weekdays, months and languages.
// test: answer("Mis on sõna „kahvel” omastav ja osastav?", "et", {}).includes("kahvli") && answer("Mis on sõna „kahvel” omastav ja osastav?", "et", {}).includes("kahvlit")
// test: answer("Mis on sõna „tuba” mitmuse osastav?", "et", {}).includes("tube")
// test: answer("Mis on verbi „minema” da-infinitiiv?", "et", {}).includes("minna")
// test: answer("Mis on sõna „käsi” ainsuse omastav?", "et", {}).includes("käe")
// test: answer("Mis on sõna „inimene” mitmuse omastav?", "et", {}).includes("inimeste")
// test: answer("Mis on sõna „jõgi” osastav?", "et", {}).includes("jõge")
// test: answer("Pane sõna „laud” seesütlevasse käändesse.", "et", {}).includes("lauas")
// test: answer("Mis on „ilus” keskvõrre?", "et", {}).includes("ilusam")
// test: answer("Mis on „hea” ülivõrre?", "et", {}).includes("parim")
// test: answer("Kirjuta sõna „tänav” mitmuse nimetav.", "et", {}).includes("tänavad")
// test: answer("Mis on sõna „vesi” osastav?", "et", {}).includes("vett")
// test: answer("Kääna sõna „maja” kaasaütlevas.", "et", {}).includes("majaga")
// test: answer("Mis on sõna „kahvel” omastav ja osastav?", "et", {}) === "Sõna „kahvel” omastav on „kahvli”, osastav on „kahvlit”."
// test: answer("Mis on sõna „kass” mitmuse alalütlev?", "et", {}).includes("kassidel")
// test: answer("Pööra „tegema” lihtminevikus ainsuse esimeses isikus.", "et", {}).includes("tegin")
// test: answer("Moodusta eitav olevik: „tegema”", "et", {}).includes("ei tee")
// test: answer("Moodusta eitav lihtminevik: „minema”", "et", {}).includes("ei läinud")
// test: answer("What is the genitive of the Estonian word 'mees'?", "en", {}).includes("mehe")
// test: answer("Paranda lause: „Ma ei tea kas ta tuleb.”", "et", {}).includes("tea, kas")
// test: answer("Paranda: „Ta ütles et tuleb homme.”", "et", {}).includes("ütles, et")
// test: answer("Kuidas on õige: „kolmapäeval” või „Kolmapäeval” lause keskel?", "et", {}).includes("väikese")
// test: answer("Paranda: „Ta jäi haigeks nii et ei tulnud.”", "et", {}) === null
// test: answer("Kas „kuni” ees on vaja koma lauses „Oota kuni ma tulen”?", "et", {}).includes("koma")
// test: answer("Mis on sõna „xyzzy” omastav?", "et", {}) === null
// test: answer("Tõlgi eesti keelde: „The computer is running slowly.”", "et", {}) === null
// test: facts("Tõlgi eesti keelde: „The computer is running slowly.”", "et", {}).some(f => f.includes("arvuti"))
// test: check("Mis on sõna „süda” omastav?", "Sõna „süda” omastav on „süda”.", "et", {}) !== null
// test: check("Mis on sõna „süda” omastav?", "Omastav on „südame”.", "et", {}) === null

// ---------------------------------------------------------------- table
var T = typeof TABLE_et_forms === "string" ? TABLE_et_forms : "";
function row(kind, w) {
  const k = "\n" + kind + w + "|", i = T.indexOf(k);
  if (i < 0) return null;
  const e = T.indexOf("\n", i + 1);
  return T.slice(i + 2, e < 0 ? T.length : e).split("|");
}
function noun(w) { return row("N", w); }
function verb(w) { return row("V", w); }
function v1(x) { return String(x || "").split("/")[0]; }
function alts(x) { return String(x || "").split("/").filter(Boolean).join("” või „"); }

// case: [Estonian name stems, English names, singular suffix after the genitive, plural]
var CASES = [
  ["nimetav", "nominative", 0], ["omastav", "genitive", 1], ["osastav", "partitive", 2], ["sisseütlev", "illative", 3],
  ["seesütlev", "inessive", "s"], ["seestütlev", "elative", "st"], ["alaleütlev", "allative", "le"], ["alalütlev", "adessive", "l"],
  ["alaltütlev", "ablative", "lt"], ["saav", "translative", "ks"], ["rajav", "terminative", "ni"], ["olev", "essive", "na"],
  ["ilmaütlev", "abessive", "ta"], ["kaasaütlev", "comitative", "ga"],
];
function form(r, c, plural) {
  const s = c[2];
  if (!plural) {
    if (s === 0) return r[0];
    if (typeof s === "number") return r[s];
    return v1(r[1]).split("/")[0] + s;
  }
  if (s === 0) return r[4];
  if (s === 1) return r[5];
  if (s === 2) return r[6];
  if (s === 3) return v1(r[5]) + "sse";
  return v1(r[5]) + s;
}
function word(q) {
  const m = String(q).match(/[„“"'«‘]([a-zõäöüšž-]+)[”"'»’]/i) || String(q).match(/\b(?:sõna|verbi|tegusõna|omadussõna|word|verb)\s+([a-zõäöüšž-]+)/i);
  return m ? m[1].toLowerCase() : null;
}
function wantPlural(l) { return /mitmus|plural/.test(l); }
function wantSingular(l) { return /ainsus|singular/.test(l); }

// ---------------------------------------------------------------- answer
function nounAnswer(q, l, w, r, lang) {
  if (/keskvõrre|comparative/.test(l) && r[7]) return "„" + w + "” keskvõrre on „" + alts(r[7]) + "”" + (/ülivõrre|superlative/.test(l) && r[8] ? ", ülivõrre „" + alts(r[8]) + "”." : ".");
  if (/ülivõrre|superlative/.test(l) && r[8]) return "„" + w + "” ülivõrre on „" + alts(r[8]) + "” (keskvõrre „" + alts(r[7]) + "”).";
  const want = CASES.filter(c => new RegExp("(^|[^a-zõäöü])(" + c[0].slice(0, -1) + "|" + c[1] + ")").test(l) && !(c[0] === "olev" && /olevik/.test(l)));
  if (!want.length) return null;
  const pl = wantPlural(l), sg = wantSingular(l), out = [];
  for (const c of want) {
    if (!pl || sg) out.push((pl ? "ainsuse " : "") + c[0] + " on „" + alts(form(r, c, false)) + "”");
    if (pl) out.push("mitmuse " + c[0] + " on „" + alts(form(r, c, true)) + "”");
  }
  const en = lang === "en";
  return en ? "Estonian „" + w + "”: " + out.join(", ") + "." : "Sõna „" + w + "” " + out.join(", ") + ".";
}
function verbAnswer(q, l, w, r) {
  const neg = /eitav|eitus|negative|ei\s/.test(l);
  if (/da-|da\s+tegevusnimi|da-infinitiiv|da infinitiiv/.test(l)) return "Verbi „" + w + "” da-tegevusnimi on „" + alts(r[1]) + "” (ma-tegevusnimi „" + w + "”).";
  if (/lihtminevik|past/.test(l)) return neg ? "Eitav lihtminevik: „ei " + alts(r[5]) + "” (ma ei " + v1(r[5]) + ")." : "Lihtminevik, ainsuse 1. isik: „" + alts(r[3]) + "”.";
  if (/olevik|present/.test(l)) { const stem = v1(r[2]).replace(/n$/, ""); return neg ? "Eitav olevik: „ei " + stem + "” (ma ei " + stem + ")." : "Olevik: ma " + v1(r[2]) + ", sa " + stem + "d, ta " + stem + "b, me " + stem + "me, te " + stem + "te, nad " + stem + "vad."; }
  if (/käskiv|imperative/.test(l)) return "Ainsuse käskiv kõneviis: „" + alts(r[4]) + "”.";
  if (/umbisikuline|impersonal/.test(l)) return "Umbisikuline tegumood: „" + alts(r[6]) + "” (kesksõna „" + alts(r[7]) + "”).";
  if (/kesksõna|participle/.test(l)) return "Kesksõnad: „" + alts(r[5]) + "” (nud) ja „" + alts(r[7]) + "” (tud).";
  return null;
}

var CONJ = ["et", "kas", "kui", "sest", "kuni", "kuigi", "ehkki", "nagu", "mis", "kes", "millal", "kus", "kuhu", "kuidas", "miks", "kuna"];
var LOWER = ["esmaspäev", "teisipäev", "kolmapäev", "neljapäev", "reede", "laupäev", "pühapäev", "jaanuar", "veebruar", "märts", "aprill", "mai", "juuni", "juuli", "august", "september", "oktoober", "november", "detsember"];

function quoted(q) { const m = (String(q).match(/[„“"][^”"]+[”"]/g) || []).map(x => x.slice(1, -1)).sort((a, b) => b.length - a.length); return m.length ? m[0] : null; }

function commaFix(s) {
  let out = s, fixed = [];
  for (const c of CONJ) {
    if (c === "nagu" || c === "kui") continue; // comparison: "suur nagu karu" has no comma
    const re = new RegExp("([a-zõäöü])\\s+(" + c + ")\\s", "g");
    out = out.replace(re, (all, a, b, i) => {
      const before = out.slice(0, i + 1).trim();
      if (!before || /(^|\s)(ja|ning|ega|või|ehk|nii|selleks|ilma|enne|juhul|kohe|niipea|sellepärast)$/.test(before)) return all;
      fixed.push(b);
      return a + ", " + b + " ";
    });
  }
  return [out, fixed];
}

function answer(q, lang, ctx) {
  const s = String(q), l = s.toLowerCase();
  // ---- small letter for weekdays, months
  const lw = LOWER.find(x => l.includes(x));
  if (lw && /(suur|väike)\w*\s+täh|õige|kumb|kas\b/.test(l) && /„[A-ZÕÄÖÜ]/.test(s)) {
    const w = (s.match(new RegExp("[„“\"](" + lw + "\\w*)", "i")) || [, lw])[1].toLowerCase();
    return "Õige on „" + w + "”: nädalapäevad ja kuude nimed kirjutatakse eesti keeles väikese algustähega (lause alguses muidugi suurega).";
  }
  // ---- commas before conjunctions
  if (/paranda|koma|kirjavahemärk|punctuat|comma|kirjuta õigesti|kirjuta lause õigesti/.test(l)) {
    const t = quoted(s);
    if (t) {
      const [fixed, cs] = commaFix(t);
      if (cs.length) return "Õige: „" + fixed + "” Kõrvallause ette, mis algab sõnaga „" + cs[0] + "”, käib koma.";
      if (/koma/.test(l)) {
        const c = CONJ.find(x => new RegExp("\\b" + x + "\\b").test(t.toLowerCase()));
        if (c) return "Jah, koma on vaja: „" + commaFix(t.replace(/,/g, ""))[0] + "” Sidesõna „" + c + "” alustab kõrvallauset, mille ette käib koma.";
      }
    }
  }
  // ---- word forms
  const w = word(s);
  if (w && /kään|vorm|omastav|osastav|nimetav|ütlev|saav|rajav|olev|mitmus|ainsus|võrre|tegevusnimi|infinitiiv|pööra|olevik|minevik|käskiv|eitav|kesksõna|umbisikuline|genitive|partitive|plural|case|comparative|superlative|infinitive|tense|participle|imperative|nominative|inessive|illative|elative|allative|adessive|ablative|translative|essive|comitative|abessive|terminative/.test(l)) {
    const v = verb(w), n = noun(w);
    if (v && (/tegevusnimi|infinitiiv|pööra|olevik|minevik|käskiv|eitav|kesksõna|umbisikuline|verb|tegusõna|infinitive|tense|participle|imperative/.test(l) || !n)) { const a = verbAnswer(s, l, w, v); if (a) return a; }
    if (n) return nounAnswer(s, l, w, n, lang);
  }
  return null;
}

// a small glossary of computer terms for the model's translations
var GLOSS = [["computer", "arvuti"], ["router", "ruuter"], ["restart", "taaskäivita"], ["slowly", "aeglaselt"], ["slow", "aeglane"], ["running", "töötab"], ["network", "võrk"], ["password", "parool"], ["file", "fail"], ["folder", "kaust"], ["screen", "ekraan"], ["keyboard", "klaviatuur"], ["mouse", "hiir"], ["update", "uuendus / uuenda"], ["settings", "seaded"], ["download", "laadi alla"], ["upload", "laadi üles"], ["printer", "printer"], ["memory", "mälu"], ["disk", "ketas"], ["error", "viga"], ["connection", "ühendus"], ["internet", "internet"], ["please", "palun"], ["battery", "aku"], ["charger", "laadija"], ["cable", "kaabel"], ["install", "paigalda"], ["delete", "kustuta"], ["save", "salvesta"], ["open", "ava"], ["close", "sulge"], ["turn off", "lülita välja"], ["turn on", "lülita sisse"]];

function facts(q, lang) {
  const l = String(q).toLowerCase(), out = [];
  if (/tõlgi|translate|eesti keel|in estonian/.test(l)) {
    const g = GLOSS.filter(x => new RegExp("\\b" + x[0] + "\\b").test(l));
    if (g.length) out.push("Estonian terms: " + g.map(x => x[0] + " = " + x[1]).join(", "));
  }
  const w = word(q), n = w && noun(w);
  if (n) out.push("„" + w + "”: omastav " + alts(n[1]) + ", osastav " + alts(n[2]) + ", mitmuse nimetav " + alts(n[4]) + ", mitmuse omastav " + alts(n[5]) + ", mitmuse osastav " + alts(n[6]));
  const v = w && verb(w);
  if (v) out.push("„" + w + "”: da " + alts(v[1]) + ", olevik " + alts(v[2]) + ", lihtminevik " + alts(v[3]) + ", käskiv " + alts(v[4]) + ", nud " + alts(v[5]));
  return out;
}

// The form the model gives must be the table's form.
function check(q, a, lang) {
  const exp = answer(q, lang, {});
  if (!exp) return null;
  const want = (exp.match(/„([^”]+)”/g) || []).map(x => x.slice(1, -1)).filter(x => x !== word(q));
  if (!want.length) return null;
  const t = String(a).toLowerCase();
  const ok = want.some(x => x.split("” või „").some(y => t.includes(y.toLowerCase())));
  return ok ? null : "the correct form is " + want.join(", ") + " (Wiktionary)";
}
