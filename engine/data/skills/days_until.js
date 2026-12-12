// name: days_until
// description: How many days until a date or a holiday (Christmas Eve, New Year, Midsummer, Independence Day), from today.
// keywords: days until, how many days, päeva, mitu päeva, jõuludeni, jõulud, christmas, new year, uue aastani, jaanipäev, jaanipäevani
// params: {"date": "string (YYYY-MM-DD, or a holiday name)"}
// test: run({date: "2026-12-24"}, "en", "2026-12-06T13:30") === "18 days until 24 December 2026."
// test: run({date: "christmas"}, "et", "2026-12-06T13:30") === "Jõululaupäevani (24. detsember 2026) on 18 päeva."
// test: run({date: "new year"}, "en", "2026-12-31T08:00") === "1 day until New Year (1 January 2027)."
// test: run({date: "christmas"}, "en", "2026-12-24T10:00") === "Christmas Eve (24 December 2026) is today."
// test: run({date: "2027-06-24"}, "et", "2026-12-06T13:30") === "Kuupäevani 24.06.2027 on 200 päeva."
// test: JSON.stringify(match("How many days until Christmas?")) === '{"date":"christmas"}'
// test: JSON.stringify(match("Mitu päeva on jõuludeni?")) === '{"date":"christmas"}'
// test: JSON.stringify(match("mitu päeva on 1. märtsini")) === '{"date":"03-01"}'
// test: JSON.stringify(match("how many days until 2027-06-24")) === '{"date":"2027-06-24"}'
// test: match("how many days are in a year") === null
const HOL = {
  // date, English name, Estonian name, its terminative ("until ...")
  christmas: ["12-24", "Christmas Eve", "Jõululaupäev", "Jõululaupäevani"], "new year": ["01-01", "New Year", "Uus aasta", "Uue aastani"],
  midsummer: ["06-24", "Midsummer Day", "Jaanipäev", "Jaanipäevani"], independence: ["02-24", "Independence Day", "Vabariigi aastapäev", "Vabariigi aastapäevani"],
  victory: ["06-23", "Victory Day", "Võidupüha", "Võidupühani"],
};
const MON_EN = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const MON_ET = ["jaanuar", "veebruar", "märts", "aprill", "mai", "juuni", "juuli", "august", "september", "oktoober", "november", "detsember"];
function match(q) {
  q = norm(q);
  if (!/(days until|days till|days to|days left until|päeva .*(?:ni|ini)\b|päeva on|päeva jäänud)/.test(q)) return null;
  if (/(christmas|jõulu)/.test(q)) return { date: "christmas" };
  if (/(new year|uue aasta|uusaasta|aastavahetus)/.test(q)) return { date: "new year" };
  if (/(midsummer|jaanipäev|jaanilaupäev)/.test(q)) return { date: "midsummer" };
  if (/(independence day|vabariigi aastapäev|iseseisvuspäev)/.test(q)) return { date: "independence" };
  if (/(victory day|võidupüha)/.test(q)) return { date: "victory" };
  let m = q.match(/(\d{4})-(\d{2})-(\d{2})/);
  if (m) return { date: m[0] };
  m = q.match(/(\d{1,2})\.?\s+([a-zõäöü]+)/);
  if (m) {
    const w = m[2];
    for (let i = 0; i < 12; i++) {
      if (w.startsWith(MON_EN[i]) || w.startsWith(MON_ET[i]) || (w.length >= 3 && MON_EN[i].startsWith(w))) {
        return { date: String(i + 1).padStart(2, "0") + "-" + String(m[1]).padStart(2, "0") };
      }
    }
  }
  return null;
}
function run(a, lang, now) {
  const today = new Date(String(now).slice(0, 10) + "T00:00:00Z");
  let key = String(a.date).toLowerCase(), name = null, until = null, md = null, y = null;
  if (HOL[key]) { md = HOL[key][0]; name = lang === "et" ? HOL[key][2] : HOL[key][1]; until = HOL[key][3]; }
  else if (/^\d{4}-\d{2}-\d{2}$/.test(key)) { y = Number(key.slice(0, 4)); md = key.slice(5); }
  else if (/^\d{2}-\d{2}$/.test(key)) md = key;
  else return lang === "et" ? "Ma ei tunne seda kuupäeva: " + a.date : "I do not know that date: " + a.date;
  if (y === null) {
    y = today.getUTCFullYear();
    if (new Date(y + "-" + md + "T00:00:00Z") < today) y += 1;
  }
  const d = new Date(y + "-" + md + "T00:00:00Z");
  const n = Math.round((d - today) / 86400000);
  const mi = d.getUTCMonth(), day = d.getUTCDate();
  const when = lang === "et" ? day + ". " + MON_ET[mi] + " " + y : day + " " + MON_EN[mi][0].toUpperCase() + MON_EN[mi].slice(1) + " " + y;
  if (lang === "et") {
    const dd = String(day).padStart(2, "0") + "." + String(mi + 1).padStart(2, "0") + "." + y;
    const label = name ? name + " (" + when + ")" : dd;
    if (n === 0) return label + " on täna.";
    if (n < 0) return label + " oli " + (-n) + " päev" + (n === -1 ? "" : "a") + " tagasi.";
    return (name ? until + " (" + when + ")" : "Kuupäevani " + dd) + " on " + n + " päev" + (n === 1 ? "" : "a") + ".";
  }
  const what = name ? name + " (" + when + ")" : when;
  if (n === 0) return what + " is today.";
  if (n < 0) return what + " was " + (-n) + " day" + (n === -1 ? "" : "s") + " ago.";
  return n + " day" + (n === 1 ? "" : "s") + " until " + what + ".";
}
