// name: vat
// description: Estonian VAT (24% since 1 July 2025): add it to a net price, or split a price that includes it.
// keywords: vat, käibemaks, käibemaksu, käibemaksuga, käibemaksuta, km
// params: {"amount": "number", "includes_vat": "boolean", "rate": "number"}
// test: run({amount: 100, includes_vat: false}, "en") === "€100.00 + 24% VAT (€24.00) = €124.00."
// test: run({amount: 124, includes_vat: true}, "et") === "124,00 € sisaldab käibemaksu 24,00 € (24%); ilma käibemaksuta 100,00 €."
// test: JSON.stringify(match("add VAT to 100 euros")) === '{"amount":100,"includes_vat":false}'
// test: JSON.stringify(match("Kui palju on 250 eurot koos käibemaksuga?")) === '{"amount":250,"includes_vat":false}'
// test: JSON.stringify(match("palju on 124 ilma käibemaksuta")) === '{"amount":124,"includes_vat":true}'
// test: JSON.stringify(match("how much VAT is in 62 euros")) === '{"amount":62,"includes_vat":true}'
// test: match("what is VAT") === null
// test: JSON.stringify(match("Mis on 23% käibemaks summast 1250 eurot?")) === '{"amount":1250,"includes_vat":false,"rate":23}'
// test: run({amount: 1250, includes_vat: false, rate: 23}, "et") === "1250,00 € + käibemaks 23% (287,50 €) = 1537,50 €."
const RATE = 24;
function match(q) {
  q = norm(q);
  if (!/(vat|käibemaks)/.test(q)) return null;
  // a rate named in the question ("23% VAT") overrides the Estonian one
  const pr = q.match(/(\d+(?:[.,]\d+)?)\s*%/);
  if (pr) q = q.replace(pr[0], " ");
  const m = q.match(new RegExp(N + "\\s*(?:€|eur|euro|euros|eurot|eurole|euro)?(?=\\s|$)"));
  if (!m) return null;
  const amount = num(m[1]);
  // a price that already includes VAT: "without VAT", "VAT in", "ilma käibemaksuta", "sisaldab"
  const includes = /(without vat|excluding vat|vat (?:is )?in|ex vat|ilma käibemaksuta|käibemaksuta|sisaldab|käibemaks sees|käibemaksu sees)/.test(q);
  return pr ? { amount, includes_vat: includes, rate: num(pr[1]) } : { amount, includes_vat: includes };
}
function run(a, lang) {
  const RATE = a.rate > 0 && a.rate < 100 ? a.rate : 24, r = RATE / 100;
  if (a.includes_vat) {
    const net = a.amount / (1 + r), vat = a.amount - net;
    return lang === "et" ? money(a.amount, "et") + " sisaldab käibemaksu " + money(vat, "et") + " (" + RATE + "%); ilma käibemaksuta " + money(net, "et") + "."
                         : money(a.amount) + " includes " + money(vat) + " VAT (" + RATE + "%); without VAT " + money(net) + ".";
  }
  const vat = a.amount * r;
  return lang === "et" ? money(a.amount, "et") + " + käibemaks " + RATE + "% (" + money(vat, "et") + ") = " + money(a.amount + vat, "et") + "."
                       : money(a.amount) + " + " + RATE + "% VAT (" + money(vat) + ") = " + money(a.amount + vat) + ".";
}
