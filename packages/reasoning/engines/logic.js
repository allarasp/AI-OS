// Reasoning engine (knowledge package "reasoning"): questions a 4B model
// often gets wrong although they have one exact answer, solved by
// algorithms instead of by guessing. Each part answers only when the
// whole question is understood; otherwise null and the model answers
// (with the package's recipes).
//
//   letters and words: count a letter, vowels, words; spell backwards;
//     the n-th letter of the alphabet (from either end)
//   numbers: which is larger (decimals, fractions, powers), primes after
//     or before n, how many numbers in a range are divisible by a or b
//   order: "A is taller than B ..." -> who is k-th (only when certain)
//   sequences: the next term (arithmetic, geometric, second differences,
//     Fibonacci-like, primes, squares, cubes, month and weekday initials,
//     letters at a fixed step)
//   dates and times: weekday of a date, days between dates, a weekday n
//     days later, clock time after a duration, minutes between two times,
//     leap years, age on a date
//   knights and knaves: every consistent assignment, by trying them all
//
// test: answer("How many times does the letter r appear in the word 'strawberry'?", "en", {}).startsWith("3")
// test: answer("How many r's are in strawberry?", "en", {}).startsWith("3")
// test: answer("Mitu a-tähte on sõnas „kaalukausid”?", "et", {}).startsWith("3")
// test: answer("How many letters e are in 'excellence'?", "en", {}).startsWith("4")
// test: answer("How many vowels are in the word 'banana'?", "en", {}).startsWith("3")
// test: answer("Write the word 'planet' backwards.", "en", {}).includes("tenalp")
// test: answer("Kirjuta sõna „kassipoeg” tagurpidi.", "et", {}).includes("geopissak")
// test: answer("How many words are in the sentence 'I like green apples a lot'?", "en", {}).startsWith("6")
// test: answer("What is the 3rd letter of the alphabet?", "en", {}).includes("C")
// test: answer("Counting from the end of the English alphabet, which letter is the 2nd?", "en", {}).includes("Y")
// test: answer("Which number is larger: 3.45 or 3.5?", "en", {}).startsWith("3.5 is larger")
// test: answer("Which fraction is smaller: 2/3 or 5/7?", "en", {}).startsWith("2/3 is smaller")
// test: answer("Kumb on suurem: 3^4 või 4^3?", "et", {}).startsWith("3^4 on suurem")
// test: answer("Which is larger, 7.08 or 7.8?", "en", {}).startsWith("7.8 is larger")
// test: answer("What is the smallest prime number greater than 50?", "en", {}).includes("53")
// test: answer("What is the largest prime below 30?", "en", {}).includes("29")
// test: answer("How many whole numbers from 1 to 60 are divisible by 4 or by 6?", "en", {}).startsWith("20")
// test: answer("How many integers between 1 and 50 are divisible by both 2 and 3?", "en", {}).startsWith("8")
// test: answer("Mari is taller than Jaan. Jaan is taller than Eva. Who is the shortest?", "en", {}).startsWith("Eva")
// test: answer("Lisa is older than Kai but younger than Tom. Ott is younger than Kai. Who is the second oldest?", "en", {}).startsWith("Lisa")
// test: answer("Car X is faster than car Y. Car Z is faster than car X. Which car is the slowest?", "en", {}).startsWith("Y")
// test: answer("Tom is taller than Ann. Bob is taller than Ann. Who is the tallest?", "en", {}).includes("cannot")
// test: answer("Peeter on pikem kui Liis ja Liis on pikem kui Mart. Kes on kõige lühem?", "et", {}).startsWith("Mart")
// test: answer("Jüri jooksis kiiremini kui Ants ja Ants kiiremini kui Mari. Kes jõudis kohale viimasena?", "et", {}).startsWith("Mari")
// test: answer("Sack P weighs more than sack Q. Sack R weighs less than sack Q. Which sack is the heaviest?", "en", {}).startsWith("P")
// test: answer("What is the next number: 5, 8, 11, 14, ?", "en", {}).includes("17")
// test: answer("Next number in the sequence 3, 6, 12, 24?", "en", {}).includes("48")
// test: answer("What comes next: 1, 3, 6, 10, 15, ?", "en", {}).includes("21")
// test: answer("What is the next number: 2, 2, 4, 6, 10, 16, ?", "en", {}).includes("26")
// test: answer("Mis on järgmine arv: 1, 8, 27, 64, ?", "et", {}).includes("125")
// test: answer("Next number: 7, 11, 13, 17, 19, ?", "en", {}).includes("23")
// test: answer("What letter comes next: M, T, W, T, F, S, ?", "en", {}).includes("S")
// test: answer("What letter comes next: B, E, H, K, ?", "en", {}).includes("N")
// test: answer("What letter comes next: O, N, D, J, ?", "en", {}).includes("F")
// test: answer("What day of the week was 4 July 1976?", "en", {}).startsWith("Sunday")
// test: answer("Mis nädalapäev oli 20. august 1991?", "et", {}).startsWith("teisipäev")
// test: answer("What weekday is 2030-01-01?", "en", {}).startsWith("Tuesday")
// test: answer("How many days are there from 1 March 2024 to 1 April 2024?", "en", {}).startsWith("31")
// test: answer("If today is Monday, what day of the week will it be in 10 days?", "en", {}).startsWith("Thursday")
// test: answer("Kui täna on reede, mis päev on 30 päeva pärast?", "et", {}).startsWith("pühapäev")
// test: answer("A film starts at 21:50 and lasts 1 hour 55 minutes. When does it end?", "en", {}).startsWith("23:45")
// test: answer("A night shift starts at 23:30 and lasts 8 hours. At what time does it end?", "en", {}).startsWith("07:30")
// test: answer("Buss väljub kell 9.15 ja jõuab kohale kell 11.05. Mitu minutit sõit kestab?", "et", {}).startsWith("110")
// test: answer("Is 1900 a leap year?", "en", {}).startsWith("No")
// test: answer("Kas 2024 on liigaasta?", "et", {}).startsWith("Jah")
// test: answer("How old is someone on 1 March 2026 who was born on 2 March 2000?", "en", {}).startsWith("25")
// test: answer("Knights always tell the truth and knaves always lie. A says: 'We are both knaves.' What are A and B?", "en", {}).includes("A is a knave")
// test: answer("Knights always tell the truth and knaves always lie. A says: 'We are both knaves.' What are A and B?", "en", {}).includes("B is a knight")
// test: answer("Knights always tell the truth and knaves always lie. P says: 'Q is a knight.' Q says: 'P and I are different types.' What are P and Q?", "en", {}).includes("P is a knave")
// test: answer("Knights tell the truth, knaves lie. C says: 'I am a knave.' What is C?", "en", {}).includes("No one can say")
// test: answer("What is the capital of France?", "en", {}) === null
// test: answer("How many apples are in the basket if I add 3?", "en", {}) === null
// test: answer("Who is the tallest person in the world?", "en", {}) === null
// test: answer("What is the next step in the process?", "en", {}) === null
// test: answer("How many days until Christmas?", "en", {}) === null
// test: answer("Write a function that reverses a string in Rust.", "en", {}) === null

function say(lang, en, et) { return lang === "et" ? et : en; }
var L = "a-zA-ZõäöüšžÕÄÖÜŠŽ";
function words(s) { return String(s).toLowerCase(); }
var ORD = { first: 1, second: 2, third: 3, fourth: 4, fifth: 5, sixth: 6, seventh: 7, eighth: 8, ninth: 9, tenth: 10, last: -1,
  esimene: 1, teine: 2, kolmas: 3, neljas: 4, viies: 5, kuues: 6, seitsmes: 7, kaheksas: 8, üheksas: 9, kümnes: 10, viimane: -1,
  esimesena: 1, teisena: 2, kolmandana: 3, neljandana: 4, viiendana: 5, viimasena: -1 };
function ordinal(t) {
  var m = t.match(/\b(\d+)(?:st|nd|rd|th|\.)/);
  if (m) return +m[1];
  for (var k in ORD) if (new RegExp("(^|[^" + L + "])" + k + "($|[^" + L + "])", "i").test(t)) return ORD[k];
  return 0;
}

// ------------------------------------------------------------ letters
function lettersAnswer(q, l, lang) {
  var m;
  // "how many (times does the letter) r ... in (the word) 'strawberry'"
  if ((m = q.match(new RegExp("how many (?:times does (?:the )?(?:letter )?|letters? |)['\"]?([" + L + "])['\"]?(?:'s|s)? (?:appear |occur |are there |are |is |do you see )?in (?:the word |the name )?['\"“„‘]?([" + L + "-]{2,})", "i")))) {
    var ch = m[1].toLowerCase(), w = m[2];
    if (/^(vowel|letter|word|time|apple)/i.test(w)) return null;
    var n = w.toLowerCase().split(ch).length - 1;
    return say(lang, n + " (the letter " + ch + " appears " + n + " time" + (n === 1 ? "" : "s") + " in \"" + w + "\": " + spell(w, ch) + ").", "");
  }
  if ((m = q.match(new RegExp("mitu ([" + L + "])[- ]?tähte (?:on )?(?:sõnas|sõnes|nimes) [„\"']?([" + L + "-]{2,})", "i")))) {
    var c2 = m[1].toLowerCase(), w2 = m[2];
    var k = w2.toLowerCase().split(c2).length - 1;
    return k + " (sõnas „" + w2 + "” on " + k + " " + c2 + "-tähte: " + spell(w2, c2) + ").";
  }
  if ((m = q.match(new RegExp("how many vowels(?: \\(([a-z, ]+)\\))? (?:are |are there )?in (?:the word )?['\"“„]?([" + L + "]{2,})", "i")))) {
    var set = m[1] ? m[1].replace(/[^a-z]/g, "") : "aeiou", w3 = m[2];
    var n3 = w3.toLowerCase().split("").filter(function (c) { return set.indexOf(c) >= 0; }).length;
    return n3 + " (the vowels " + set.split("").join(", ") + " in \"" + w3 + "\": " + w3.toLowerCase().split("").filter(function (c) { return set.indexOf(c) >= 0; }).join(", ") + ").";
  }
  if ((m = q.match(new RegExp("mitu täishäälikut (?:on )?sõnas [„\"']?([" + L + "]{2,})", "i")))) {
    var v = w = m[1], set2 = "aeiouõäöü";
    var got = v.toLowerCase().split("").filter(function (c) { return set2.indexOf(c) >= 0; });
    return got.length + " (täishäälikud sõnas „" + v + "”: " + got.join(", ") + ").";
  }
  if ((m = q.match(new RegExp("(?:write|spell|print|type)\\s+(?:the word\\s+)?['\"“„‘]?([" + L + "]{2,})['\"”’]?\\s+backwards", "i"))) || (m = q.match(new RegExp("reverse (?:the word |the letters of )['\"“„‘]?([" + L + "]{2,})", "i")))) {
    return "\"" + m[1] + "\" backwards is \"" + m[1].split("").reverse().join("") + "\".";
  }
  if ((m = q.match(new RegExp("kirjuta (?:sõna )?[„\"']?([" + L + "]{2,})[”\"']? tagurpidi", "i")))) {
    return "„" + m[1] + "” tagurpidi on „" + m[1].split("").reverse().join("") + "”.";
  }
  if ((m = q.match(/how many words (?:are |are there )?in (?:this |the )?sentence:?\s*['"“„‘](.+?)['"”’]\s*\??$/i))) {
    var ws = m[1].trim().split(/\s+/).filter(function (x) { return /[\wÀ-ɏ]/.test(x); });
    return ws.length + " words (" + ws.join(" | ") + ").";
  }
  // the n-th letter of the alphabet, from A or from Z
  if (/letter/.test(l) && /alphabet/.test(l) && /which|what/.test(l)) {
    var n4 = ordinal(l);
    if (n4 > 0 && n4 <= 26) {
      var back = /backward|from the end|from z\b|reverse|counting back/.test(l);
      var letter = String.fromCharCode(back ? 90 - n4 + 1 : 64 + n4);
      return (back ? "Counting back from Z, the " : "The ") + nth(n4) + " letter is " + letter + (back ? " (Z, Y, X, ... : " + seq(90, -1, n4) + ")." : " (" + seq(65, 1, n4) + ").");
    }
  }
  return null;
}
function spell(w, ch) { return w.split("").map(function (c) { return c.toLowerCase() === ch ? "[" + c + "]" : c; }).join(""); }
function seq(start, step, n) { var o = []; for (var i = 0; i < n; i++) o.push(String.fromCharCode(start + i * step)); return o.join(", "); }
function nth(n) { return n + (n % 10 === 1 && n % 100 !== 11 ? "st" : n % 10 === 2 && n % 100 !== 12 ? "nd" : n % 10 === 3 && n % 100 !== 13 ? "rd" : "th"); }

// ------------------------------------------------------------ numbers
function value(t) {
  t = t.trim().replace(/,(\d)/g, ".$1");
  var m;
  if ((m = t.match(/^(-?\d+(?:\.\d+)?)\s*\/\s*(\d+(?:\.\d+)?)$/))) return +m[2] ? +m[1] / +m[2] : NaN;
  if ((m = t.match(/^(-?\d+(?:\.\d+)?)\s*(?:\^|\*\*)\s*(-?\d+(?:\.\d+)?)$/))) return Math.pow(+m[1], +m[2]);
  if ((m = t.match(/^(-?\d+(?:\.\d+)?)\s*%$/))) return +m[1] / 100;
  if (/^-?\d+(?:\.\d+)?$/.test(t)) return +t;
  return NaN;
}
function isPrime(n) { if (n < 2 || n % 1) return false; for (var i = 2; i * i <= n; i++) if (n % i === 0) return false; return true; }
var NUM = "-?\\d+(?:[.,]\\d+)?(?:\\s*(?:\\/|\\^|\\*\\*)\\s*-?\\d+(?:[.,]\\d+)?)?%?";
function numbersAnswer(q, l, lang) {
  var m;
  if ((m = q.match(new RegExp("(?:which|what)(?: number| fraction| value| one)? is (larger|bigger|greater|higher|smaller|less|lower)\\b[^0-9-]*?(" + NUM + ")\\s+or\\s+(" + NUM + ")\\s*\\??\\s*$", "i"))) ||
      (m = q.match(new RegExp("(?:which|what) is (larger|bigger|greater|smaller)[,:]?\\s*(" + NUM + ")\\s+or\\s+(" + NUM + ")", "i")))) {
    var a = value(m[2]), b = value(m[3]);
    if (isNaN(a) || isNaN(b)) return null;
    var big = /larg|big|great|high/.test(m[1].toLowerCase());
    if (a === b) return m[2] + " and " + m[3] + " are equal (" + fmt(a) + ").";
    var pick = (a > b) === big ? m[2] : m[3], other = pick === m[2] ? m[3] : m[2];
    return pick.trim() + " is " + (big ? "larger" : "smaller") + " than " + other.trim() + " (" + fmt(value(pick)) + (big ? " > " : " < ") + fmt(value(other)) + ")." + (/^\d+\.\d+$/.test(m[2].trim()) && /^\d+\.\d+$/.test(m[3].trim()) ? " Compare decimals digit by digit after the point: " + pad(m[2].trim(), m[3].trim()) + "." : "");
  }
  if ((m = q.match(new RegExp("kumb on (suurem|väiksem)[,:]?\\s*(" + NUM + ")\\s+või\\s+(" + NUM + ")", "i")))) {
    var x = value(m[2]), y = value(m[3]);
    if (isNaN(x) || isNaN(y)) return null;
    var bg = /suurem/i.test(m[1]);
    if (x === y) return m[2] + " ja " + m[3] + " on võrdsed (" + fmt(x) + ").";
    var pk = (x > y) === bg ? m[2] : m[3], ot = pk === m[2] ? m[3] : m[2];
    return pk.trim() + " on " + (bg ? "suurem" : "väiksem") + " kui " + ot.trim() + " (" + fmt(value(pk)).replace(".", ",") + (bg ? " > " : " < ") + fmt(value(ot)).replace(".", ",") + ").";
  }
  if ((m = l.match(/(smallest|first|next|largest|biggest|greatest|last) prime(?: number)? (greater than|larger than|bigger than|above|after|over|less than|smaller than|below|under|before) (\d+)/))) {
    var up = /greater|larger|bigger|above|after|over/.test(m[2]), n = +m[3], k = n;
    if (n > 1e7) return null;
    do { k += up ? 1 : -1; } while (k > 1 && !isPrime(k));
    if (!up && k < 2) return "There is no prime below " + n + ".";
    return "The " + (up ? "smallest prime greater than " : "largest prime less than ") + n + " is " + k + ".";
  }
  // how many numbers in a range are divisible by a or/and b
  if ((m = l.match(/how many (?:whole |natural |positive )?(?:numbers|integers)(?: are there)? (?:from|between) (\d+) (?:to|and) (\d+)(?: \(?inclusive\)?)?(?: are| is)? (?:divisible|multiples) (?:by|of) (?:both )?(\d+) (or|and) (?:by )?(\d+)/))) {
    var lo = +m[1], hi = +m[2], p = +m[3], r = +m[5], both = m[4] === "and";
    if (hi - lo > 1e7 || !p || !r) return null;
    var cnt = 0;
    for (var i = lo; i <= hi; i++) { var dp = i % p === 0, dr = i % r === 0; if (both ? dp && dr : dp || dr) cnt++; }
    var cp = Math.floor(hi / p) - Math.floor((lo - 1) / p), cr = Math.floor(hi / r) - Math.floor((lo - 1) / r), lcm = p * r / gcd(p, r), cb = Math.floor(hi / lcm) - Math.floor((lo - 1) / lcm);
    return cnt + (both ? " (divisible by both means divisible by " + lcm + ": " + cb + " numbers from " + lo + " to " + hi + ")." : " (by " + p + ": " + cp + ", by " + r + ": " + cr + ", by both, i.e. by " + lcm + ": " + cb + "; " + cp + " + " + cr + " - " + cb + " = " + cnt + ").");
  }
  return null;
}
function gcd(a, b) { return b ? gcd(b, a % b) : a; }
function fmt(x) { return String(+x.toFixed(10)); }
function pad(a, b) { var da = a.split(".")[1].length, db = b.split(".")[1].length, n = Math.max(da, db); return a.split(".")[0] + "." + (a.split(".")[1] + "0000000000").slice(0, n) + " vs " + b.split(".")[0] + "." + (b.split(".")[1] + "0000000000").slice(0, n); }

// ------------------------------------------------------------ order
// comparative -> [dimension, +1 when the subject has more of it]
var COMP = {
  taller: ["height", 1], shorter: ["height", -1], higher: ["height", 1], lower: ["height", -1],
  older: ["age", 1], younger: ["age", -1], faster: ["speed", 1], slower: ["speed", -1], quicker: ["speed", 1],
  heavier: ["weight", 1], lighter: ["weight", -1], "weighs more": ["weight", 1], "weighs less": ["weight", -1],
  bigger: ["size", 1], larger: ["size", 1], smaller: ["size", -1], longer: ["length", 1],
  richer: ["wealth", 1], poorer: ["wealth", -1], stronger: ["strength", 1], weaker: ["strength", -1],
  "earns more": ["wealth", 1], "earns less": ["wealth", -1], "costs more": ["price", 1], "costs less": ["price", -1], "more expensive": ["price", 1], cheaper: ["price", -1],
  pikem: ["height", 1], lühem: ["height", -1], kõrgem: ["height", 1], madalam: ["height", -1], vanem: ["age", 1], noorem: ["age", -1],
  kiiremini: ["speed", 1], kiirem: ["speed", 1], aeglasemalt: ["speed", -1], aeglasem: ["speed", -1], raskem: ["weight", 1], kergem: ["weight", -1],
  suurem: ["size", 1], väiksem: ["size", -1], rikkam: ["wealth", 1], vaesem: ["wealth", -1], tugevam: ["strength", 1], nõrgem: ["strength", -1], kallim: ["price", 1], odavam: ["price", -1]
};
// superlative words in the question -> [dimension, +1 max / -1 min]
var SUP = {
  tallest: ["height", 1], shortest: ["height", -1], highest: ["height", 1], lowest: ["height", -1], oldest: ["age", 1], youngest: ["age", -1],
  fastest: ["speed", 1], slowest: ["speed", -1], heaviest: ["weight", 1], lightest: ["weight", -1], biggest: ["size", 1], largest: ["size", 1], smallest: ["size", -1],
  longest: ["length", 1], richest: ["wealth", 1], poorest: ["wealth", -1], strongest: ["strength", 1], weakest: ["strength", -1], cheapest: ["price", -1], "most expensive": ["price", 1],
  "kõige pikem": ["height", 1], "kõige lühem": ["height", -1], "kõige vanem": ["age", 1], "kõige noorem": ["age", -1], "kõige kiirem": ["speed", 1], "kõige aeglasem": ["speed", -1],
  "kõige raskem": ["weight", 1], "kõige kergem": ["weight", -1], "kõige suurem": ["size", 1], "kõige väiksem": ["size", -1], "kõige rikkam": ["wealth", 1], "kõige odavam": ["price", -1], "kõige kallim": ["price", 1]
};
function orderAnswer(q, l, lang) {
  var compWords = Object.keys(COMP).sort(function (a, b) { return b.length - a.length; }).join("|");
  var name = "((?:(?:box|car|sack|bag|ball|book|team|tower|city|river|dog|cat|player|runner|house|tree)\\s+)?[A-ZÕÄÖÜ][" + L + "]*)";
  // "X is taller than Y", "X weighs more than Y", "but younger than Z" (same subject), "X jooksis kiiremini kui Y"
  var sentences = q.replace(/\s+/g, " ").split(/(?<=[.;!?])\s+|,\s*(?:and|ja)\s+|\s+(?:and|ja)\s+(?=[A-ZÕÄÖÜ])/);
  var rel = [], dims = {}, names = {};
  for (var si = 0; si < sentences.length; si++) {
    var s = sentences[si], subj = null;
    var re = new RegExp(name + "(?:\\s+(?:is|was|are|on|oli|runs|ran|jooksis|jookseb|sõitis|sõidab|ujus|ujub|lõpetas|weighs|earns|costs|finished|is a bit|is much))?\\s+(?:a bit |much |veidi |palju )?(" + compWords + ")\\s+(?:than|kui)\\s+" + name, "g");
    var mm, found = false;
    while ((mm = re.exec(s))) {
      found = true;
      var a = clean(mm[1]), c = COMP[mm[2].toLowerCase()], b = clean(mm[3]);
      if (!c || a === b) continue;
      subj = a;
      rel.push(c[1] > 0 ? [a, b, c[0]] : [b, a, c[0]]);
      dims[c[0]] = 1; names[a] = 1; names[b] = 1;
    }
    // "... but younger than Z": the last subject
    var bt = new RegExp("(?:but|aga|ning)\\s+(" + compWords + ")\\s+(?:than|kui)\\s+" + name, "g");
    while (subj && (mm = bt.exec(s))) {
      var c2 = COMP[mm[1].toLowerCase()], b2 = clean(mm[2]);
      rel.push(c2[1] > 0 ? [subj, b2, c2[0]] : [b2, subj, c2[0]]);
      dims[c2[0]] = 1; names[b2] = 1;
    }
    // elided verb: "Mart kiiremini kui Liis" handled by the main pattern
  }
  var ds = Object.keys(dims);
  if (rel.length < 2 || ds.length !== 1) return null;
  var dim = ds[0], all = Object.keys(names);
  // what is asked: a superlative, or the k-th by a superlative or a race place
  var want = 0, pos = 0, supWords = Object.keys(SUP).sort(function (a, b) { return b.length - a.length; });
  for (var i = 0; i < supWords.length; i++) {
    if (new RegExp("(^|[^" + L + "])" + supWords[i] + "($|[^" + L + "])", "i").test(l) && SUP[supWords[i]][0] === dim) { want = SUP[supWords[i]][1]; break; }
  }
  var k = ordinal(l.replace(/\d+(?:st|nd|rd|th)? (?:place|koht)/, ""));
  if (!want && dim === "speed" && /(finish|arrive|place|cross|jõudis|lõpetas|kohale|koht)/.test(l)) want = 1;
  if (!want) return null;
  if (!/\b(who|which|kes|milline|mis)\b/.test(l)) return null;
  pos = k === 0 ? 1 : k;
  // ancestors (more) and descendants (less) of each name
  var more = {}, less = {};
  all.forEach(function (n) { more[n] = {}; less[n] = {}; });
  var changed = true;
  rel.forEach(function (r) { less[r[0]][r[1]] = 1; more[r[1]][r[0]] = 1; });
  while (changed) {
    changed = false;
    all.forEach(function (a) {
      Object.keys(less[a]).forEach(function (b) {
        Object.keys(less[b]).forEach(function (c) { if (!less[a][c]) { less[a][c] = 1; more[c][a] = 1; changed = true; } });
      });
    });
  }
  if (all.some(function (a) { return less[a][a]; })) return say(lang, "These statements contradict each other (a cycle), so no order fits them.", "Need väited on omavahel vastuolus (ring), ükski järjestus ei sobi.");
  var n = all.length;
  if (pos === -1) pos = n;
  if (pos > n) return null;
  // the k-th from the top (want=1) is certain when exactly k-1 are above it and n-k below
  var hit = all.filter(function (a) {
    var above = Object.keys(want > 0 ? more[a] : less[a]).length, below = Object.keys(want > 0 ? less[a] : more[a]).length;
    return above === pos - 1 && below === n - pos;
  });
  var order = all.slice().sort(function (a, b) { return Object.keys(more[a]).length - Object.keys(more[b]).length; });
  var dimEn = { height: "tallest", age: "oldest", speed: "fastest", weight: "heaviest", size: "largest", length: "longest", wealth: "richest", strength: "strongest", price: "most expensive" }[dim];
  if (hit.length !== 1) return say(lang, "That cannot be decided from these statements: they do not fix who is in that position.", "Nende väidete põhjal ei saa seda otsustada: need ei määra, kes sellel kohal on.");
  var chain = isTotal(all, less) ? " (order from the " + dimEn + ": " + order.join(" > ") + ")" : "";
  return say(lang, hit[0] + chain + ".", hit[0] + (chain ? " (järjestus: " + order.join(" > ") + ")" : "") + ".");
}
function clean(n) { return n.replace(/^(box|car|sack|bag|ball|book|team|tower|city|river|dog|cat|player|runner|house|tree)\s+/i, "").trim(); }
function isTotal(all, less) { for (var i = 0; i < all.length; i++) for (var j = i + 1; j < all.length; j++) if (!less[all[i]][all[j]] && !less[all[j]][all[i]]) return false; return true; }

// ------------------------------------------------------------ sequences
var MONTHS = "JFMAMJJASOND", DAYS = "MTWTFSS", DAYS_ET = "ETKNRLP";
function sequenceAnswer(q, l, lang) {
  if (!/(next|järgmine|järgmised|comes after|continue|what comes|jätka)/.test(l)) return null;
  var m = q.match(/((?:-?\d+(?:[.,]\d+)?\s*,\s*){3,}-?\d+(?:[.,]\d+)?)/);
  if (m) {
    var xs = m[1].split(/\s*,\s*/).map(function (t) { return +t.replace(",", "."); });
    var r = nextTerm(xs);
    if (!r) return null;
    return say(lang, "The next number is " + fmt(r[0]) + " (" + r[1] + ").", "Järgmine arv on " + fmt(r[0]).replace(".", ",") + " (" + r[2] + ").");
  }
  var lm = q.match(/((?:\b[A-ZÕÄÖÜ]\b\s*,\s*){3,}\b[A-ZÕÄÖÜ]\b)/);
  if (lm) {
    var s = lm[1].replace(/[\s,]/g, "");
    var tries = [[MONTHS, "the initials of the months: January, February, ...", "kuude algustähed (inglise keeles)"], [DAYS, "the initials of the weekdays from Monday", "nädalapäevade algustähed (inglise keeles)"], [DAYS_ET, "nädalapäevade algustähed", "nädalapäevade algustähed"]];
    for (var i = 0; i < tries.length; i++) {
      var cyc = tries[i][0] + tries[i][0];
      var at = cyc.indexOf(s);
      if (at >= 0 && s.length >= 4) return say(lang, "The next letter is " + cyc[at + s.length] + " (" + tries[i][1] + ").", "Järgmine täht on " + cyc[at + s.length] + " (" + tries[i][2] + ").");
    }
    var codes = s.split("").map(function (c) { return c.charCodeAt(0); });
    var d = codes[1] - codes[0], ok = codes.every(function (c, j) { return j === 0 || c - codes[j - 1] === d; });
    if (ok && d !== 0) {
      var nx = codes[codes.length - 1] + d;
      if (nx >= 65 && nx <= 90) return say(lang, "The next letter is " + String.fromCharCode(nx) + " (each letter is " + Math.abs(d) + " place" + (Math.abs(d) === 1 ? "" : "s") + (d > 0 ? " later" : " earlier") + " in the alphabet).", "Järgmine täht on " + String.fromCharCode(nx) + " (iga täht on tähestikus " + Math.abs(d) + " kohta " + (d > 0 ? "edasi" : "tagasi") + ").");
    }
  }
  return null;
}
function nextTerm(xs) {
  var n = xs.length, i, d = [];
  for (i = 1; i < n; i++) d.push(xs[i] - xs[i - 1]);
  var near = function (a, b) { return Math.abs(a - b) < 1e-9 * Math.max(1, Math.abs(a)); };
  if (d.every(function (x) { return near(x, d[0]); })) return [xs[n - 1] + d[0], "each time " + (d[0] >= 0 ? "+" : "") + fmt(d[0]), "iga kord " + (d[0] >= 0 ? "+" : "") + fmt(d[0])];
  if (xs.every(function (x) { return x !== 0; })) {
    var r = xs[1] / xs[0];
    if (xs.every(function (x, j) { return j === 0 || near(x / xs[j - 1], r); })) return [xs[n - 1] * r, "each time ×" + fmt(r), "iga kord ×" + fmt(r)];
  }
  if (n >= 4 && xs.every(function (x, j) { return j < 2 || near(x, xs[j - 1] + xs[j - 2]); })) return [xs[n - 1] + xs[n - 2], "each number is the sum of the two before it", "iga arv on kahe eelneva summa"];
  if (xs.every(function (x) { return x > 1 && x % 1 === 0; }) && xs.every(isPrime)) {
    var consecutive = true;
    for (i = 1; i < n; i++) { var p = xs[i - 1] + 1; while (!isPrime(p)) p++; if (p !== xs[i]) consecutive = false; }
    if (consecutive) { var q = xs[n - 1] + 1; while (!isPrime(q)) q++; return [q, "consecutive prime numbers", "järjestikused algarvud"]; }
  }
  var cube = xs.every(function (x) { var c = Math.round(Math.cbrt(x)); return c * c * c === x; }) && xs.every(function (x, j) { return j === 0 || Math.round(Math.cbrt(x)) === Math.round(Math.cbrt(xs[j - 1])) + 1; });
  if (cube) { var c = Math.round(Math.cbrt(xs[n - 1])) + 1; return [c * c * c, "cubes: " + (c - 1) + "³, then " + c + "³", "kuubid: " + (c - 1) + "³, siis " + c + "³"]; }
  if (n >= 4) {
    var d2 = [];
    for (i = 1; i < d.length; i++) d2.push(d[i] - d[i - 1]);
    if (d2.every(function (x) { return near(x, d2[0]); }) && !near(d2[0], 0)) {
      var nd = d[d.length - 1] + d2[0];
      return [xs[n - 1] + nd, "the differences " + d.map(fmt).join(", ") + " grow by " + fmt(d2[0]) + ", so next +" + fmt(nd), "vahed " + d.map(fmt).join(", ") + " kasvavad " + fmt(d2[0]) + " võrra, seega järgmine +" + fmt(nd)];
    }
    // Fibonacci-like on the differences is not tried: too many rules fit short lists
  }
  return null;
}

// ------------------------------------------------------------ dates
var MON_EN = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
var MON_ET = ["jaanuar", "veebruar", "märts", "aprill", "mai", "juuni", "juuli", "august", "september", "oktoober", "november", "detsember"];
var WD_EN = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
var WD_ET = ["pühapäev", "esmaspäev", "teisipäev", "kolmapäev", "neljapäev", "reede", "laupäev"];
function month(w) {
  w = w.toLowerCase();
  for (var i = 0; i < 12; i++) if (w.indexOf(MON_EN[i].slice(0, 3)) === 0 && MON_EN[i].indexOf(w.replace(/\.$/, "")) === 0 || w.indexOf(MON_ET[i].slice(0, 4)) === 0) return i;
  return -1;
}
function dates(q) {
  var out = [], m, re = new RegExp("(\\d{4})-(\\d{2})-(\\d{2})|(\\d{1,2})\\.?\\s+(?:of\\s+)?([" + L + "]{3,}\\.?)(?:il|s|st)?\\s+(\\d{4})|([" + L + "]{3,})\\s+(\\d{1,2})(?:st|nd|rd|th)?,?\\s+(\\d{4})", "g");
  while ((m = re.exec(q))) {
    var y, mo, d;
    if (m[1]) { y = +m[1]; mo = +m[2] - 1; d = +m[3]; }
    else if (m[4]) { d = +m[4]; mo = month(m[5]); y = +m[6]; }
    else { mo = month(m[7]); d = +m[8]; y = +m[9]; }
    if (mo < 0 || d < 1 || d > 31) continue;
    var t = Date.UTC(y, mo, d);
    if (new Date(t).getUTCDate() !== d) continue;
    out.push({ t: t, y: y, mo: mo, d: d, at: m.index });
  }
  return out;
}
function fmtDate(x, lang) { return lang === "et" ? x.d + ". " + MON_ET[x.mo] + " " + x.y : x.d + " " + MON_EN[x.mo][0].toUpperCase() + MON_EN[x.mo].slice(1) + " " + x.y; }
function weekdayIndex(w) {
  w = w.toLowerCase();
  for (var i = 0; i < 7; i++) if (w === WD_EN[i].toLowerCase() || w === WD_ET[i]) return i;
  return -1;
}
function leap(y) { return y % 4 === 0 && (y % 100 !== 0 || y % 400 === 0); }
function datesAnswer(q, l, lang) {
  var m, ds = dates(q);
  if (/(day of the week|weekday|which day|what day|nädalapäev|mis päev)/.test(l) && ds.length === 1 && !/(days? (?:from|after|later)|päeva pärast)/.test(l)) {
    var x = ds[0], wd = new Date(x.t).getUTCDay();
    return say(lang, WD_EN[wd] + " (" + fmtDate(x, lang) + ").", WD_ET[wd] + " (" + fmtDate(x, lang) + ").");
  }
  if (ds.length === 2 && /(how many days|mitu päeva|days between|days from|days are there)/.test(l)) {
    var n = Math.round(Math.abs(ds[1].t - ds[0].t) / 86400000);
    return say(lang, n + " days (from " + fmtDate(ds[0], lang) + " to " + fmtDate(ds[1], lang) + ", counting one of the two end days; " + (n + 1) + " counting both).", n + " päeva (" + fmtDate(ds[0], lang) + " kuni " + fmtDate(ds[1], lang) + ", üks otspäev arvestatud; mõlemaga " + (n + 1) + ").");
  }
  if (ds.length === 2 && /(how old|kui vana|age)/.test(l) && /(born|sündis|sündinud)/.test(l)) {
    var b = /(born|sündis|sündinud)/.exec(l), birth = ds[0].at > ds[1].at === (b && b.index < ds[1].at) ? ds[0] : ds[1];
    // the birth date is the one after "born"
    var bi = l.search(/born|sündis|sündinud/);
    birth = Math.abs(ds[0].at - bi) < Math.abs(ds[1].at - bi) ? ds[0] : ds[1];
    var on = birth === ds[0] ? ds[1] : ds[0];
    var age = on.y - birth.y - ((on.mo < birth.mo || on.mo === birth.mo && on.d < birth.d) ? 1 : 0);
    if (age < 0) return null;
    return say(lang, age + " years old (on " + fmtDate(on, lang) + "; born " + fmtDate(birth, lang) + ", the birthday " + (age === on.y - birth.y ? "has passed" : "has not come yet") + " that year).", age + " aastane (" + fmtDate(on, lang) + "; sündinud " + fmtDate(birth, lang) + ", sel aastal on sünnipäev " + (age === on.y - birth.y ? "juba olnud" : "alles tulemas") + ").");
  }
  // "if today is Wednesday, what day is it in/after 100 days"
  if ((m = l.match(/(?:today is|täna on) ([a-zõäöü]+)/)) && weekdayIndex(m[1]) >= 0) {
    var k = l.match(/(\d+) (?:days?|päeva)/);
    if (k && /(from today|from now|later|after|in \d+ days|pärast|hiljem)/.test(l)) {
      var start = weekdayIndex(m[1]), add = +k[1], end = ((start + add) % 7 + 7) % 7, back = /\bago\b|tagasi|eest\b/.test(l);
      if (back) end = ((start - add) % 7 + 7) % 7;
      return say(lang, WD_EN[end] + " (" + add + " days = " + Math.floor(add / 7) + " weeks and " + (add % 7) + " days" + (back ? " back" : "") + " from " + WD_EN[start] + ").", WD_ET[end] + " (" + add + " päeva = " + Math.floor(add / 7) + " nädalat ja " + (add % 7) + " päeva " + (back ? "tagasi " : "pärast ") + WD_ET[start] + "a).");
    }
  }
  // clock time after a duration
  var tm = q.match(/(?:at|kell|from)\s+(\d{1,2})[:.](\d{2})/i);
  if (tm && /(last|lasts|takes|kestab|kestis|for \d)/.test(l) && /(end|finish|over|lõpeb|lõppeb|lõpp|what time|mis kell)/.test(l)) {
    var h = l.match(/(\d+(?:[.,]\d+)?) ?(?:hours?|h\b|tundi|tund)/), mi = l.match(/(\d+) ?(?:minutes?|min\b|minutit)/);
    if (!h && !mi) return null;
    var dur = (h ? Math.round(+h[1].replace(",", ".") * 60) : 0) + (mi ? +mi[1] : 0);
    var t0 = +tm[1] * 60 + +tm[2], t1 = t0 + dur, days = Math.floor(t1 / 1440), e = t1 % 1440;
    var hh = ("0" + Math.floor(e / 60)).slice(-2) + ":" + ("0" + (e % 60)).slice(-2);
    return say(lang, hh + (days ? " the next day" : "") + " (" + tm[1] + ":" + tm[2] + " + " + Math.floor(dur / 60) + " h " + (dur % 60) + " min).", hh + (days ? " järgmisel päeval" : "") + " (" + tm[1] + ":" + tm[2] + " + " + Math.floor(dur / 60) + " h " + (dur % 60) + " min).");
  }
  // minutes between two clock times
  var two = q.match(/(\d{1,2})[:.](\d{2})\D+?(\d{1,2})[:.](\d{2})/);
  if (two && /(how many minutes|how long|mitu minutit|kui kaua|how many hours|mitu tundi)/.test(l) && !/(last|lasts|kestab \d)/.test(l)) {
    var a1 = +two[1] * 60 + +two[2], a2 = +two[3] * 60 + +two[4], diff = a2 - a1;
    if (diff < 0) diff += 1440;
    var hoursQ = /(how many hours|mitu tundi)/.test(l);
    return say(lang, (hoursQ ? fmt(diff / 60) + " hours" : diff + " minutes") + " (" + Math.floor(diff / 60) + " h " + (diff % 60) + " min, from " + two[1] + ":" + two[2] + " to " + two[3] + ":" + two[4] + ").", (hoursQ ? fmt(diff / 60).replace(".", ",") + " tundi" : diff + " minutit") + " (" + Math.floor(diff / 60) + " h " + (diff % 60) + " min, " + two[1] + ":" + two[2] + " kuni " + two[3] + ":" + two[4] + ").");
  }
  if ((m = l.match(/(?:is|was|will) (\d{4}) (?:be )?a leap year|kas (\d{4})(?:\. aasta)? (?:on|oli|tuleb) liigaasta/))) {
    var y = +(m[1] || m[2]), lp = leap(y);
    var why = y % 400 === 0 ? "divisible by 400" : y % 100 === 0 ? "divisible by 100 but not by 400" : y % 4 === 0 ? "divisible by 4 and not by 100" : "not divisible by 4";
    var whyEt = y % 400 === 0 ? "jagub 400-ga" : y % 100 === 0 ? "jagub 100-ga, aga mitte 400-ga" : y % 4 === 0 ? "jagub 4-ga ja mitte 100-ga" : "ei jagu 4-ga";
    return say(lang, (lp ? "Yes" : "No") + ", " + y + " is " + (lp ? "" : "not ") + "a leap year (" + why + ").", (lp ? "Jah" : "Ei") + ", " + y + " " + (lp ? "on" : "ei ole") + " liigaasta (" + whyEt + ").");
  }
  return null;
}

// ------------------------------------------------------------ knights and knaves
function knightsAnswer(q, l, lang) {
  if (!/knight|knave|truth-teller|liar|rüütel|valetaja/.test(l)) return null;
  var says = [], m, re = /\b([A-Z][a-z]*)\s+(?:says|said|claims|ütleb|väidab)\s*:?\s*['"“„‘]([^'"”’]+)['"”’]/g;
  while ((m = re.exec(q))) says.push([m[1], m[2].trim().replace(/[.!]$/, "")]);
  if (!says.length) return null;
  var people = {};
  says.forEach(function (s) { people[s[0]] = 1; });
  // people named in the question ("What are A and B?")
  var named = q.match(/(?:[Ww]hat|[Ww]ho|[Ww]hich) (?:are|is) ([A-Z][a-z]*)(?:,? (?:and|or) ([A-Z][a-z]*))?/);
  if (named) { people[named[1]] = 1; if (named[2]) people[named[2]] = 1; }
  says.forEach(function (s) { (s[1].match(/\b[A-Z][a-z]*\b/g) || []).forEach(function (w) { if (w !== "I" && w !== "We" && w.length <= 8 && !/^(Both|Neither|At|One|Exactly|All|None|The|He|She)$/.test(w)) people[w] = 1; }); });
  var ps = Object.keys(people);
  if (ps.length > 6) return null;
  var fs = [];
  for (var i = 0; i < says.length; i++) {
    var f = statement(says[i][0], says[i][1], ps);
    if (!f) return null;
    fs.push([says[i][0], f]);
  }
  var sols = [];
  for (var mask = 0; mask < (1 << ps.length); mask++) {
    var kn = {};
    ps.forEach(function (p, j) { kn[p] = !!(mask & (1 << j)); });
    if (fs.every(function (x) { return x[1](kn) === kn[x[0]]; })) sols.push(kn);
  }
  var desc = function (kn) { return ps.map(function (p) { return p + " is a " + (kn[p] ? "knight" : "knave"); }).join(", "); };
  if (!sols.length) return say(lang, "No one can say that consistently: a knight would be lying and a knave would be telling the truth, so the situation is impossible (no assignment of knights and knaves fits).", "Keegi ei saa seda järjekindlalt öelda: rüütel valetaks ja valetaja räägiks tõtt, seega selline olukord on võimatu.");
  if (sols.length === 1) return say(lang, desc(sols[0]) + ". (Checked all " + (1 << ps.length) + " possibilities: only this one makes every knight's statement true and every knave's false.)", ps.map(function (p) { return p + " on " + (sols[0][p] ? "rüütel" : "valetaja"); }).join(", ") + ".");
  var fixed = ps.filter(function (p) { return sols.every(function (s) { return s[p] === sols[0][p]; }); });
  return say(lang, "Not fully determined: " + sols.length + " assignments fit (" + sols.map(desc).join("; ") + ")" + (fixed.length ? "; certain: " + fixed.map(function (p) { return p + " is a " + (sols[0][p] ? "knight" : "knave"); }).join(", ") : "") + ".", "Ei ole üheselt määratud: sobib " + sols.length + " lahendust.");
}
// a statement by `who` as a function of the assignment, or null
function statement(who, s, ps) {
  var t = s.toLowerCase().replace(/\s+/g, " ").trim();
  var other = function (n) { return n === "i" || n === "me" ? who : ps.filter(function (p) { return p.toLowerCase() === n; })[0]; };
  var m;
  if ((m = t.match(/^(i|[a-z]+) (?:am|is) (?:a )?(knight|knave|truth-teller|liar)$/))) {
    var p = other(m[1]), v = /knight|truth/.test(m[2]);
    return p ? function (k) { return k[p] === v; } : null;
  }
  if ((m = t.match(/^(?:we are|(i|[a-z]+) and (i|[a-z]+) are) both (knights|knaves)$/))) {
    var a = m[1] ? other(m[1]) : who, b = m[2] ? other(m[2]) : ps.filter(function (x) { return x !== who; })[0], v2 = m[3] === "knights";
    if (!m[1] && ps.length !== 2) return null;
    return a && b ? function (k) { return k[a] === v2 && k[b] === v2; } : null;
  }
  if ((m = t.match(/^at least one of us is a (knight|knave)$/)) && ps.length === 2) {
    var o = ps.filter(function (x) { return x !== who; })[0], v3 = m[1] === "knight";
    return function (k) { return k[who] === v3 || k[o] === v3; };
  }
  if ((m = t.match(/^(?:we are|(i|[a-z]+) and (i|[a-z]+) are) (?:of )?(?:the )?(same|different)(?: types?| kinds?)?$/))) {
    var a2 = m[1] ? other(m[1]) : who, b2 = m[2] ? other(m[2]) : ps.filter(function (x) { return x !== who; })[0], same = m[3] === "same";
    if (!m[1] && ps.length !== 2) return null;
    return a2 && b2 ? function (k) { return (k[a2] === k[b2]) === same; } : null;
  }
  if ((m = t.match(/^([a-z]+) (?:is lying|lies|is a liar)$/))) { var p4 = other(m[1]); return p4 ? function (k) { return !k[p4]; } : null; }
  if ((m = t.match(/^([a-z]+) (?:is telling the truth|tells the truth)$/))) { var p5 = other(m[1]); return p5 ? function (k) { return k[p5]; } : null; }
  return null;
}

// ------------------------------------------------------------ the contract
function answer(q, lang) {
  var s = String(q).replace(/\n\((?:End with|Lõpeta)[^)]*\)\s*$/, "").trim(), l = s.toLowerCase();
  var parts = [knightsAnswer, lettersAnswer, numbersAnswer, datesAnswer, sequenceAnswer, orderAnswer];
  for (var i = 0; i < parts.length; i++) {
    var r = parts[i](s, l, lang);
    if (r) return r;
  }
  return null;
}
