// name: ohms_law
// description: Ohm's law and power: give any two of volts, amps, ohms, watts and get the others; for an LED give supply, led_volts and led_ma to get its series resistor.
// keywords: ohm, oomi, takisti, resistor, voltage, pinge, current, vool, amps, amprit, watts, vatti, led
// params: {"volts": "number", "amps": "number", "ohms": "number", "watts": "number", "supply": "number", "led_volts": "number", "led_ma": "number"}
// test: run({volts: 12, ohms: 6}, "en") === "12 V, 2 A, 6 Ω, 24 W."
// test: run({watts: 60, volts: 230}, "en") === "230 V, 0.26087 A, 881.67 Ω, 60 W."
// test: run({supply: 5, led_volts: 2, led_ma: 20}, "en") === "LED resistor: (5 V - 2 V) / 20 mA = 150 Ω (standard E12 value 150 Ω), it dissipates 0.06 W."
// test: run({supply: 9, led_volts: 2, led_ma: 20}, "et") === "LED-i takisti: (9 V - 2 V) / 20 mA = 350 Ω (E12 standardväärtus 390 Ω), see hajutab 0,14 W."
// test: run({volts: 5}, "en").includes("two")
const E12 = [10, 12, 15, 18, 22, 27, 33, 39, 47, 56, 68, 82];
function e12up(r) {
  const p = Math.pow(10, Math.floor(Math.log10(r)) - 1);
  for (const v of E12) if (v * p >= r * 0.9999) return v * p;
  return 100 * p;
}
function run(a, lang) {
  const n = (x) => typeof x === "number" && isFinite(x);
  if (n(a.supply) && n(a.led_volts) && n(a.led_ma)) {
    const i = a.led_ma / 1000, r = (a.supply - a.led_volts) / i, std = e12up(r), w = (a.supply - a.led_volts) * i;
    if (r <= 0) return lang === "et" ? "Toitepinge peab olema LED-i pingest suurem." : "The supply must be higher than the LED's voltage.";
    return lang === "et"
      ? "LED-i takisti: (" + fmt(a.supply, "et") + " V - " + fmt(a.led_volts, "et") + " V) / " + fmt(a.led_ma, "et") + " mA = " + fmt(r, "et", 2) + " Ω (E12 standardväärtus " + fmt(std, "et", 2) + " Ω), see hajutab " + fmt(w, "et", 2) + " W."
      : "LED resistor: (" + fmt(a.supply) + " V - " + fmt(a.led_volts) + " V) / " + fmt(a.led_ma) + " mA = " + fmt(r, "en", 2) + " Ω (standard E12 value " + fmt(std, "en", 2) + " Ω), it dissipates " + fmt(w, "en", 2) + " W.";
  }
  let V = a.volts, I = a.amps, R = a.ohms, P = a.watts;
  const have = [V, I, R, P].filter(n).length;
  if (have < 2) return lang === "et" ? "Anna kaks väärtust: volti, amprit, oomi või vatti." : "Give two values: volts, amps, ohms or watts.";
  for (let k = 0; k < 3; k++) {
    if (!n(V)) V = n(I) && n(R) ? I * R : n(P) && n(I) ? P / I : n(P) && n(R) ? Math.sqrt(P * R) : V;
    if (!n(I)) I = n(V) && n(R) ? V / R : n(P) && n(V) ? P / V : n(P) && n(R) ? Math.sqrt(P / R) : I;
    if (!n(R)) R = n(V) && n(I) ? V / I : R;
    if (!n(P)) P = n(V) && n(I) ? V * I : P;
  }
  return fmt(V, lang, 5) + " V, " + fmt(I, lang, 5) + " A, " + fmt(R, lang, 2) + " Ω, " + fmt(P, lang, 2) + " W.";
}
