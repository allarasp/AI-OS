// juhan: hw
// The Electronics and hardware Juhan's engine: circuit calculations (LED
// resistors, Ohm's law and power, series and parallel, dividers, RC time
// constants, reactance, battery life), resistor colour codes both ways,
// E-series values, a component table (pinouts and key data from the
// manufacturers' datasheets), interface standards, and this computer's
// own hardware from the "sys" probe (AI-OS's system_info).
// test: answer("What is the bandwidth of DDR4-2133?", "en", {}).includes("17067 MB/s")
// test: answer("What is the bandwidth of DDR4-3200?", "en", {}).includes("25600 MB/s")
// test: answer("What resistor do I need for a red LED (2.0 V, 20 mA) on a 5 V supply?", "en", {}).includes("150 Ω")
// test: answer("What is the colour code of a 4.7 kΩ resistor with 5% tolerance?", "en", {}) === "4.7 kΩ ±5%: yellow, violet, red, gold."
// test: answer("What value is a resistor with bands brown, black, orange?", "en", {}).includes("10 kΩ")
// test: answer("Mis väärtusega on takisti triipudega punane, punane, pruun, kuldne?", "et", {}).includes("220 Ω")
// test: answer("What is the nearest E12 value to 5.1 kΩ?", "en", {}).includes("5.6 kΩ")
// test: answer("Two resistors of 220 Ω and 330 Ω in parallel: what is the total?", "en", {}).includes("132 Ω")
// test: answer("What resistance is green, blue, red, gold?", "en", {}).includes("5.6 kΩ")
// test: answer("Three 1 kΩ resistors in parallel give what resistance?", "en", {}).includes("333.3 Ω")
// test: answer("Is the ESP32 5 V tolerant?", "en", {}).includes("3.3 V")
// test: answer("100 ohm and 220 ohm in series", "en", {}).includes("320 Ω")
// test: answer("A voltage divider with R1 = 10 kΩ and R2 = 4.7 kΩ on 12 V: what is the output voltage?", "en", {}).includes("3.84 V")
// test: answer("What is the time constant of a 10 kΩ resistor with a 100 µF capacitor?", "en", {}).includes("1 s")
// test: answer("Kui suur on 2 A vool läbi 12 V lambi? Mis on võimsus?", "et", {}).includes("24 W")
// test: answer("How long will a 2000 mAh battery last at 150 mA?", "en", {}).includes("13.3 h")
// test: answer("What is the reactance of a 1 µF capacitor at 1 kHz?", "en", {}).includes("159")
// test: answer("Which CPU does this computer have?", "en", {probes: {sys: SYS}}).includes("i5-6500T")
// test: answer("How much RAM does this computer have?", "en", {probes: {sys: SYS}}).includes("12 GB")
// test: answer("What is the CPU temperature now?", "en", {probes: {sys: SYS}}).includes("41 °C")
// test: eq(needs("Mis CPU on selles arvutis?", "et"), ["sys"])
// test: eq(needs("Kui palju on SSD-l ruumi?", "et"), ["sys"])
// test: eq(needs("How much free disk space is there?", "en"), ["sys"])
// test: answer("Kui palju on SSD-l ruumi?", "et", {probes: {sys: SYS}}).includes("95,7 GB vaba")
// test: answer("How much free disk space is there?", "en", {probes: {sys: SYS}}).includes("95.7 GB free of 111.8 GB")
// test: eq(needs("How do I free disk space on Linux?", "en"), [])
// test: eq(needs("Which CPU does this computer have?", "en"), ["sys"])
// test: eq(needs("What is a resistor?", "en"), [])
// test: answer("Mis on 74HC595?", "et", {}).includes("nihkeregist")
// test: answer("What is the pinout of an LM7805 (TO-220, front view)?", "en", {}).includes("1 input")
// test: answer("What is the maximum current of a USB 2.0 port?", "en", {}).includes("500 mA")
// test: answer("How much power does a 5 V 2 A USB charger deliver?", "en", {}).includes("10 W")
// test: answer("What wire gauge (AWG) is needed for 10 A over a short run in a chassis?", "en", {}).includes("AWG")
// test: answer("Mis on DDR4-2133 maksimaalne ülekandekiirus ühe mooduli kohta?", "et", {}).includes("17")
// test: answer("What is the forward voltage of a typical silicon diode?", "en", {}).includes("0.7")
// test: answer("How does a transistor work?", "en", {}) === null
// test: facts("How do I use a 74HC595 with an Arduino?", "en", {}).some(f => f.includes("shift register"))

var SYS = "CPU: Intel(R) Core(TM) i5-6500T CPU @ 2.50GHz (4 cores, 2500-3100 MHz), load 3%, 2500 MHz now\nmemory: 12207 MB total, 9000 MB free\nCPU temperature: 41 °C\nCPU power: 6.1 W\ncomputer: HP EliteDesk 800 G2 DM 35W\ndisk volume 0: AIOS (114472 MB, 98000 MB free)";

function et(lang) { return lang === "et"; }
function say(lang, en, ee) { return et(lang) ? ee : en; }

// ---------------------------------------------------------------- values
var PFX = { p: 1e-12, n: 1e-9, u: 1e-6, "µ": 1e-6, "μ": 1e-6, m: 1e-3, "": 1, k: 1e3, K: 1e3, M: 1e6, G: 1e9 };
// "4.7 kΩ", "4k7", "100 µF", "20 mA", "2,5 V"
function qty(s, unit) {
  const re = new RegExp("(\\d+(?:[.,]\\d+)?)\\s*([pnuµμmkKMG]?)\\s*(?:" + unit + ")(?![a-z])", "i");
  const m = String(s).match(re);
  return m ? num(m[1]) * PFX[m[2] === "K" ? "k" : m[2]] : null;
}
function all(s, unit) {
  const re = new RegExp("(\\d+(?:[.,]\\d+)?)\\s*([pnuµμmkKMG]?)\\s*(?:" + unit + ")(?![a-z])", "gi");
  const out = []; let m;
  while ((m = re.exec(String(s)))) out.push(num(m[1]) * PFX[m[2] === "K" ? "k" : m[2]]);
  return out;
}
var OHM = "Ω|ohms?|oomi?|ω|r\\b";
function eng(x, unit, lang) {
  x = Number(Number(x).toPrecision(12));
  const a = Math.abs(x);
  const [d, p] = a >= 1e9 ? [1e9, "G"] : a >= 1e6 ? [1e6, "M"] : a >= 1e3 ? [1e3, "k"] : a >= 1 || a === 0 ? [1, ""] : a >= 1e-3 ? [1e-3, "m"] : a >= 1e-6 ? [1e-6, "µ"] : a >= 1e-9 ? [1e-9, "n"] : [1e-12, "p"];
  let s = String(Number((x / d).toPrecision(4)));
  if (et(lang)) s = s.replace(".", ",");
  return s + " " + p + unit;
}
var E = {
  E6: [1.0, 1.5, 2.2, 3.3, 4.7, 6.8],
  E12: [1.0, 1.2, 1.5, 1.8, 2.2, 2.7, 3.3, 3.9, 4.7, 5.6, 6.8, 8.2],
  E24: [1.0, 1.1, 1.2, 1.3, 1.5, 1.6, 1.8, 2.0, 2.2, 2.4, 2.7, 3.0, 3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.2, 6.8, 7.5, 8.2, 9.1],
};
function nearest(x, series, up) {
  const s = E[series], k = Math.floor(Math.log10(x));
  let best = null;
  for (const dec of [k - 1, k, k + 1]) for (const v of s) {
    const c = Number((v * Math.pow(10, dec)).toPrecision(3));
    if (up && c < x * 0.999) continue;
    if (best === null || Math.abs(Math.log(c / x)) < Math.abs(Math.log(best / x))) best = c;
  }
  return best;
}
var COL = ["black", "brown", "red", "orange", "yellow", "green", "blue", "violet", "grey", "white"];
var COL_ET = ["must", "pruun", "punane", "oranž", "kollane", "roheline", "sinine", "violetne", "hall", "valge"];
var TOL = { brown: "±1%", red: "±2%", green: "±0.5%", blue: "±0.25%", violet: "±0.1%", gold: "±5%", silver: "±10%" };
var TOL_ET = { gold: "kuldne", silver: "hõbedane" };
function colourIndex(w) {
  w = w.toLowerCase();
  let i = COL.indexOf(w); if (i >= 0) return i;
  i = COL_ET.indexOf(w); if (i >= 0) return i;
  return { gray: 8, purple: 7, lilla: 7, oranz: 3, hõbe: -2, kuld: -1 }[w];
}

// ---------------------------------------------------------------- tables
// [names, English, Estonian]: from the manufacturers' datasheets
var PARTS = [
  [["74hc595", "595"], "74HC595: 8-bit serial-in, parallel-out shift register with output latches (2-6 V). Pins: 1-7 and 15 outputs Q1-Q7 and Q0, 8 GND, 9 Q7' serial out (for daisy-chaining), 10 /MR reset, 11 SHCP shift clock, 12 STCP latch clock, 13 /OE output enable, 14 DS data in, 16 VCC. Each output about 6 mA continuous (70 mA for the whole chip).",
   "74HC595: 8-bitine nihkeregister (jadasisend, paralleelväljund, väljundlukuga), toide 2-6 V. Viigud: 14 DS andmed, 11 SHCP nihketakt, 12 STCP lukutakt, 13 /OE, 10 /MR, 9 Q7' järgmisele kiibile, 8 GND, 16 VCC, väljundid Q0-Q7 (15, 1-7)."],
  [["7805", "lm7805", "78xx"], "LM7805: fixed 5 V linear regulator, up to 1.5 A with a heatsink, input 7-25 V (dropout about 2 V). TO-220 pinout, front view (text facing you, pins down) left to right: 1 input, 2 ground, 3 output. Add 0.33 µF on the input and 0.1 µF on the output. Power lost as heat: (Vin - 5 V) × I.",
   "LM7805: 5 V lineaarne pingeregulaator kuni 1,5 A (jahutiga), sisend 7-25 V. TO-220 viigud eestvaates vasakult: 1 sisend, 2 maa, 3 väljund. Kondensaatorid 0,33 µF sisendil ja 0,1 µF väljundil."],
  [["lm317"], "LM317: adjustable linear regulator 1.25-37 V, up to 1.5 A. TO-220 front view: 1 adjust, 2 output, 3 input. Vout = 1.25 V × (1 + R2/R1), typically R1 = 240 Ω.", "LM317: reguleeritav pingeregulaator 1,25-37 V, kuni 1,5 A. Viigud: 1 adjust, 2 väljund, 3 sisend. Vout = 1,25 V × (1 + R2/R1)."],
  [["ne555", "555"], "NE555 timer: 4.5-16 V. Pins: 1 GND, 2 trigger, 3 output, 4 reset, 5 control voltage, 6 threshold, 7 discharge, 8 VCC. Astable: f = 1.44 / ((R1 + 2·R2)·C); high time 0.693·(R1+R2)·C, low time 0.693·R2·C. Monostable pulse: 1.1·R·C.", "NE555 taimer: 4,5-16 V. Viigud: 1 GND, 2 trigger, 3 väljund, 4 reset, 5 control, 6 threshold, 7 discharge, 8 VCC. Astabiilne: f = 1,44 / ((R1 + 2·R2)·C)."],
  [["ams1117", "1117"], "AMS1117: low-dropout regulator (1.1 V at 800 mA), fixed 3.3 V or 5 V versions or adjustable, up to 800 mA. SOT-223: 1 GND/adjust, 2 output (also the tab), 3 input. Needs 10 µF tantalum or suitable capacitors on the output.", "AMS1117: madala pingelangusega regulaator (nt 3,3 V), kuni 800 mA. Viigud: 1 GND, 2 väljund, 3 sisend."],
  [["lm358"], "LM358: dual op-amp, single supply 3-32 V, inputs down to ground, output not rail-to-rail (about VCC - 1.5 V). Pins: 1 out A, 2 -in A, 3 +in A, 4 GND, 5 +in B, 6 -in B, 7 out B, 8 VCC.", "LM358: kahekordne operatsioonivõimendi, toide 3-32 V. Viigud: 1 väljund A, 2 -A, 3 +A, 4 GND, 5 +B, 6 -B, 7 väljund B, 8 VCC."],
  [["2n2222", "pn2222"], "2N2222: NPN transistor, 40 V, 600-800 mA, hFE about 100. TO-92 (PN2222, flat side facing you, pins down): emitter, base, collector. Base resistor for switching: (Vdrive - 0.7 V) / (Ic / 10).", "2N2222: NPN-transistor, 40 V, kuni 600-800 mA. TO-92 (PN2222): emitter, baas, kollektor."],
  [["bc547"], "BC547: NPN transistor, 45 V, 100 mA, hFE 110-800. TO-92, flat side facing you: collector, base, emitter.", "BC547: NPN-transistor, 45 V, 100 mA. TO-92 lameda poolega sinu poole: kollektor, baas, emitter."],
  [["irlz44n"], "IRLZ44N: logic-level N-channel MOSFET, 55 V, 47 A, RDS(on) 22 mΩ at VGS = 5 V; driven directly from 5 V logic. TO-220: gate, drain, source.", "IRLZ44N: loogikataseme N-kanaliga MOSFET, 55 V, 47 A; juhitav 5 V loogikaga. Viigud: gate, drain, source."],
  [["1n4007", "1n400"], "1N4007: rectifier diode, 1000 V, 1 A, forward voltage about 1.1 V at 1 A; the band marks the cathode.", "1N4007: alaldusdiood, 1000 V, 1 A; triip tähistab katoodi."],
  [["1n4148"], "1N4148: small-signal fast switching diode, 100 V, 200 mA continuous (300 mA in some datasheets), 4 ns, forward voltage about 0.7-1 V.", "1N4148: kiire signaaldiood, 100 V, 200 mA."],
  [["atmega328", "arduino uno"], "ATmega328P (Arduino Uno): 8-bit AVR at 16 MHz (5 V), 32 KB flash, 2 KB SRAM, 1 KB EEPROM, 23 I/O pins, 6 ADC channels (10-bit), 20 mA recommended (40 mA absolute) per pin, 200 mA for the whole chip.", "ATmega328P (Arduino Uno): 8-bitine AVR, 16 MHz, 32 KB flash, 2 KB SRAM, 6 ADC-kanalit; kuni 20 mA viigu kohta."],
  [["esp32"], "ESP32: dual-core 240 MHz with Wi-Fi 802.11 b/g/n and Bluetooth 4.2/BLE, 3.3 V logic (pins are not 5 V tolerant), 520 KB SRAM, 12-bit ADC (ADC2 unusable while Wi-Fi is on), about 40 mA per pin max; peak current about 500 mA during Wi-Fi transmit.", "ESP32: kahetuumaline 240 MHz, Wi-Fi ja Bluetooth, 3,3 V loogika (viigud ei talu 5 V), Wi-Fi saatmisel kuni ~500 mA."],
  [["esp8266"], "ESP8266: 80/160 MHz with Wi-Fi 802.11 b/g/n, 3.3 V logic (not 5 V tolerant), one 10-bit ADC (0-1 V on the bare chip), about 170 mA during transmit.", "ESP8266: Wi-Fi mikrokontroller, 3,3 V loogika, üks ADC (0-1 V)."],
  [["ds18b20"], "DS18B20: 1-Wire digital thermometer, -55 to +125 °C, ±0.5 °C from -10 to +85 °C, 3.0-5.5 V; needs a 4.7 kΩ pull-up on the data line. TO-92, flat side facing you: GND, DQ (data), VDD.", "DS18B20: 1-Wire digitaalne termomeeter, -55...+125 °C, ±0,5 °C; andmeliinile 4,7 kΩ pull-up. Viigud: GND, DQ, VDD."],
  [["dht22", "am2302"], "DHT22 (AM2302): temperature and humidity sensor, -40 to 80 °C ±0.5 °C, 0-100% RH ±2-5%, 3.3-6 V, one reading every 2 s, single-wire protocol with a 10 kΩ pull-up.", "DHT22: temperatuuri- ja niiskusandur, -40...80 °C, lugemine iga 2 s järel, 10 kΩ pull-up."],
  [["hc-sr04"], "HC-SR04: ultrasonic distance sensor, 2-400 cm, 5 V; a 10 µs pulse on TRIG, the ECHO pulse width in µs / 58 = distance in cm. ECHO is 5 V: divide it for 3.3 V boards.", "HC-SR04: ultraheli kaugusandur 2-400 cm, 5 V; kaugus cm = ECHO impulsi kestus µs / 58."],
  [["uln2003"], "ULN2003: seven Darlington drivers, 500 mA per channel, 50 V, with flyback diodes (COM pin to the load supply); inputs work from 5 V logic. Used for relays and small stepper motors (28BYJ-48).", "ULN2003: seitse Darlingtoni võtit, 500 mA kanali kohta, sisseehitatud kaitsedioodid; releed ja 28BYJ-48 samm-mootor."],
  [["l298n", "l298"], "L298N: dual H-bridge, up to 46 V and 2 A per channel; about 2 V drop (bipolar), so it wastes power at low voltages. Modules have a 5 V regulator usable up to 12 V input.", "L298N: kahekordne H-sild, kuni 46 V ja 2 A kanali kohta; umbes 2 V pingelang."],
  [["tp4056"], "TP4056: single-cell Li-ion charger, 4.2 V ±1%, charge current set by RPROG (1.2 kΩ = 1 A), input 4.5-5.5 V. It has no load sharing or over-discharge protection unless the module adds a DW01 protection chip.", "TP4056: ühe Li-ion elemendi laadija, 4,2 V, vool RPROG-iga (1,2 kΩ = 1 A)."],
  [["pcf8574"], "PCF8574: 8-bit I2C I/O expander, 2.5-6 V, addresses 0x20-0x27 (PCF8574A: 0x38-0x3F), quasi-bidirectional pins (sink 25 mA, weak source).", "PCF8574: 8-bitine I2C sisend-väljundlaiendi, aadressid 0x20-0x27."],
  [["mcp23017"], "MCP23017: 16-bit I2C I/O expander, 1.8-5.5 V, addresses 0x20-0x27, 25 mA per pin, interrupt outputs INTA/INTB.", "MCP23017: 16-bitine I2C laiendi, aadressid 0x20-0x27."],
];
var STD = [
  [/usb\s*2(\.0)?/, "USB 2.0: 5 V, 500 mA per port (100 mA before enumeration); a dedicated charging port (BC 1.2) up to 1.5 A.", "USB 2.0: 5 V, 500 mA pordi kohta (enne loendamist 100 mA); laadimisport (BC 1.2) kuni 1,5 A."],
  [/usb\s*3(\.\d)?/, "USB 3.x: 5 V, 900 mA per port; BC 1.2 charging up to 1.5 A.", "USB 3.x: 5 V, 900 mA pordi kohta."],
  [/usb[- ]?c|type-c/, "USB-C: 5 V at 1.5 A or 3 A by the Type-C current advertisement; USB Power Delivery up to 20 V × 5 A = 100 W (PD 3.1 EPR: 48 V, 240 W) with a 5 A e-marked cable.", "USB-C: 5 V, 1,5 A või 3 A; USB Power Delivery kuni 100 W (PD 3.1: 240 W)."],
];
// AWG: [gauge, mm², chassis-wiring ampacity A (single conductor in free air)]
var AWG = [[24, 0.205, 3.5], [22, 0.326, 7], [20, 0.518, 11], [18, 0.823, 16], [16, 1.31, 22], [14, 2.08, 32], [12, 3.31, 41], [10, 5.26, 55]];

// ---------------------------------------------------------------- probes
function needs(q, lang) {
  const l = String(q).toLowerCase();
  if (!/linux|windows|mac\b|how do i|kuidas/.test(l) && /\b(ssd|disk|drive|ketas|ketta|kettal|kõvaketas|ssd-l)\b.*\b(space|free|full|ruumi|vaba|täis)|\b(space|ruumi|vaba ruum)\b.*\b(ssd|disk|drive|ketta|kettal|ssd-l)\b|disk space|kettaruum/.test(l)) return ["sys"];
  if (/(this|my|selle|minu|mu)\s+(computer|machine|pc|arvuti)|\bcpu temp|protsessori temp|\b(how much|kui palju|mitu)\b.*\b(ram|memory|mälu)\b.*\b(have|on)\b|^(which|what|mis|milline) (cpu|protsessor)|temperature now|temperatuur praegu/.test(l)) return ["sys"];
  return [];
}
function sysField(sys, re) { const m = String(sys).match(re); return m ? m[1] : null; }

// ---------------------------------------------------------------- answer
function answer(q, lang, ctx) {
  const s = String(q), l = s.toLowerCase(), P = (ctx && ctx.probes) || {};
  let m;
  // ---- this computer
  if (P.sys) {
    const sys = P.sys;
    if (/\b(ssd|disk|drive|ketas|ketta|kettal|kõvaketas|ssd-l)\b|space|ruum/.test(l)) {
      const vs = [...String(sys).matchAll(/disk volume (\d+): ([^(\n]*) \((\d+) MB, (\d+) MB free\)/g)];
      if (vs.length) {
        const g = x => (Number(x) / 1024).toFixed(1);
        const en = vs.map(v => g(v[4]) + " GB free of " + g(v[3]) + " GB on volume " + v[1] + " (" + v[2].trim() + ")").join("; ");
        const ee = vs.map(v => g(v[4]).replace(".", ",") + " GB vaba " + g(v[3]).replace(".", ",") + " GB-st, köide " + v[1] + " (" + v[2].trim() + ")").join("; ");
        return say(lang, "Disk space: " + en + ".", "Kettaruum: " + ee + ".");
      }
    }
    if (/temp/.test(l)) { const t = sysField(sys, /CPU temperature: ([^\n]+)/); if (t) return say(lang, "The CPU temperature is " + t + " now.", "Protsessori temperatuur on praegu " + t + "."); }
    if (/\bcpu\b|processor|protsessor/.test(l)) { const c = sysField(sys, /CPU: (.+?) \(\d+ cores/), d = sysField(sys, /CPU: .+? \((\d+ cores[^)]*)\)/); if (c) { const n = c.replace(/\(R\)|\(TM\)/g, "").replace(/\s+/g, " ").trim(); return say(lang, "This computer has an " + n + " (" + d + ").", "Selles arvutis on " + n + " (" + d + ")."); } }
    if (/\bram\b|memory|mälu/.test(l)) { const t = Number(sysField(sys, /memory: (\d+) MB total/)); if (t) { const gb = Math.round(t / 1024); return say(lang, "This computer has " + gb + " GB of RAM (" + t + " MB usable by AI-OS, " + sysField(sys, /(\d+) MB free/) + " MB free now).", "Selles arvutis on " + gb + " GB mälu (" + sysField(sys, /(\d+) MB free/) + " MB praegu vaba)."); } }
    if (/power|võimsus|watt/.test(l)) { const w = sysField(sys, /CPU power: ([^\n]+)/); if (w) return say(lang, "The CPU package uses " + w + " now.", "Protsessor tarbib praegu " + w + "."); }
  }
  // ---- LED series resistor
  if (/\bled\b/.test(l) && /resist|takist/.test(l)) {
    const vs = all(s, "v|volts?|volti?"), i = qty(s, "a|amps?|amprit?") || 0.02;
    if (vs.length >= 2) {
      const vsup = Math.max(...vs), vf = Math.min(...vs), r = (vsup - vf) / i, e = nearest(r, "E12", true), p = i * i * e;
      return say(lang, "R = (" + eng(vsup, "V") + " - " + eng(vf, "V") + ") / " + eng(i, "A") + " = " + eng(r, "Ω") + "; use " + eng(e, "Ω") + " (the next E12 value), which gives " + eng((vsup - vf) / e, "A") + " and dissipates " + eng(p, "W") + " (a 1/4 W resistor is fine" + (p > 0.25 ? " only if under 0.25 W: use 1/2 W" : "") + ").",
        "R = (" + eng(vsup, "V", lang) + " - " + eng(vf, "V", lang) + ") / " + eng(i, "A", lang) + " = " + eng(r, "Ω", lang) + "; kasuta " + eng(e, "Ω", lang) + " (järgmine E12 väärtus), vool " + eng((vsup - vf) / e, "A", lang) + ", võimsus " + eng(p, "W", lang) + ".");
    }
  }
  // ---- colour code: bands -> value
  const words = l.match(/[a-zõäöü]+/g) || [];
  const bands = words.map(colourIndex).filter(x => x !== undefined);
  if (bands.length >= 3 && /band|colou?r|triip|värv|resist|takist/.test(l)) {
    const v = (bands[0] * 10 + bands[1]) * Math.pow(10, bands[2] >= 0 ? bands[2] : bands[2] === -1 ? -1 : -2);
    let tol = "";
    if (bands.length >= 4) { const w = words.filter(x => colourIndex(x) !== undefined)[3]; const t = TOL[w] || TOL[{ kuldne: "gold", kuld: "gold", hõbedane: "silver", hõbe: "silver", pruun: "brown", punane: "red", roheline: "green" }[w]]; if (t) tol = " " + t; }
    return say(lang, "That is " + eng(v, "Ω") + tol + ".", "See on " + eng(v, "Ω", lang) + tol + ".");
  }
  // ---- colour code: value -> bands
  if (/colou?r code|colou?r bands|värvikood|triibud/.test(l)) {
    const r = qty(s, OHM);
    if (r) {
      const k = Math.floor(Math.log10(r)) - 1, d = Math.round(r / Math.pow(10, k));
      const t = (m = l.match(/(\d+(?:[.,]\d+)?)\s*%/)) ? { "1": "brown", "2": "red", "5": "gold", "10": "silver" }[String(num(m[1]))] : "gold";
      const c = [COL[Math.floor(d / 10)], COL[d % 10], k >= 0 ? COL[k] : k === -1 ? "gold" : "silver", t];
      const cEt = c.map(x => COL_ET[COL.indexOf(x)] || TOL_ET[x] || x);
      return say(lang, eng(r, "Ω") + " " + (TOL[t] || "") + ": " + c.join(", ") + ".", eng(r, "Ω", lang) + " " + (TOL[t] || "") + ": " + cEt.join(", ") + ".");
    }
  }
  // ---- E-series
  if ((m = l.match(/\b(e6|e12|e24)\b/))) {
    const r = qty(s, OHM + "|f|h") || qty(s, "");
    if (r) { const se = m[1].toUpperCase(), up = nearest(r, se, true), any = nearest(r, se, false); const unit = /f\b|farad/.test(l) ? "F" : "Ω";
      return say(lang, "The nearest " + se + " value to " + eng(r, unit) + " is " + eng(any, unit) + (up !== any ? "; the next one up is " + eng(up, unit) : "") + ".", "Lähim " + se + " väärtus on " + eng(any, unit, lang) + (up !== any ? "; järgmine suurem " + eng(up, unit, lang) : "") + "."); }
  }
  // ---- voltage divider
  if (/divider|jagur|pingejagur/.test(l)) {
    const rs = all(s, OHM), v = qty(s, "v|volts?|volti?");
    if (rs.length >= 2 && v) { const vo = v * rs[1] / (rs[0] + rs[1]); return say(lang, "Vout = Vin × R2 / (R1 + R2) = " + eng(v, "V") + " × " + eng(rs[1], "Ω") + " / " + eng(rs[0] + rs[1], "Ω") + " = " + vo.toFixed(2) + " V (without load).", "Vout = Vin × R2 / (R1 + R2) = " + vo.toFixed(2).replace(".", ",") + " V (koormuseta)."); }
  }
  // ---- series and parallel
  if (/parallel|rööbi|paralleel|series|jada/.test(l)) {
    let rs = all(s, OHM);
    // "three 1 kΩ resistors": the same value n times
    const cnt = (m = l.match(/\b(two|three|four|five|six|kaks|kolm|neli|viis|kuus|[2-9])\s+(?:equal\s+|identical\s+|võrdset\s+)?\d/)) ? ({ two: 2, three: 3, four: 4, five: 5, six: 6, kaks: 2, kolm: 3, neli: 4, viis: 5, kuus: 6 }[m[1]] || Number(m[1])) : 0;
    if (rs.length === 1 && cnt > 1) rs = Array(cnt).fill(rs[0]);
    if (rs.length >= 2) {
      if (/parallel|rööbi|paralleel/.test(l)) { const t = 1 / rs.reduce((a, x) => a + 1 / x, 0); return say(lang, rs.map(x => eng(x, "Ω")).join(" ∥ ") + " = " + eng(t, "Ω") + ".", rs.map(x => eng(x, "Ω", lang)).join(" ∥ ") + " = " + eng(t, "Ω", lang) + "."); }
      const t = rs.reduce((a, x) => a + x, 0); return say(lang, rs.map(x => eng(x, "Ω")).join(" + ") + " = " + eng(t, "Ω") + " in series.", "Jadamisi " + eng(t, "Ω", lang) + ".");
    }
    const cs = all(s, "f|farads?");
    if (cs.length >= 2) {
      const par = /parallel|rööbi|paralleel/.test(l), t = par ? cs.reduce((a, x) => a + x, 0) : 1 / cs.reduce((a, x) => a + 1 / x, 0);
      return say(lang, (par ? "In parallel: " : "In series: ") + eng(t, "F") + ".", (par ? "Rööbiti: " : "Jadamisi: ") + eng(t, "F", lang) + ".");
    }
  }
  // ---- RC time constant
  if (/time constant|ajakonstant|\brc\b/.test(l)) {
    const r = qty(s, OHM), c = qty(s, "f|farad");
    if (r && c) { const t = r * c; return say(lang, "τ = R × C = " + eng(r, "Ω") + " × " + eng(c, "F") + " = " + eng(t, "s") + " (63% charged after τ, over 99% after 5τ = " + eng(5 * t, "s") + ").", "τ = R × C = " + eng(t, "s", lang) + " (5τ = " + eng(5 * t, "s", lang) + ")."); }
  }
  // ---- reactance
  if (/reactance|reaktiiv|impedan/.test(l)) {
    const f = qty(s, "hz"), c = qty(s, "f(?!r)|farad"), h = qty(s, "h(?!z)|henry");
    if (f && c) { const x = 1 / (2 * Math.PI * f * c); return say(lang, "Xc = 1 / (2π f C) = " + eng(x, "Ω") + ".", "Xc = 1 / (2π f C) = " + eng(x, "Ω", lang) + "."); }
    if (f && h) { const x = 2 * Math.PI * f * h; return say(lang, "XL = 2π f L = " + eng(x, "Ω") + ".", "XL = 2π f L = " + eng(x, "Ω", lang) + "."); }
  }
  // ---- battery life
  if (/battery|aku|patarei/.test(l) && /last|kestab|how long|kaua/.test(l)) {
    const cap = qty(s, "ah"), i = qty(s, "a(?!h)|amps?");
    if (cap && i) { const h = cap / i; return say(lang, "About " + (Math.round(h * 10) / 10) + " h (" + eng(cap, "Ah") + " / " + eng(i, "A") + "); in practice plan for 70-80% of that.", "Umbes " + String(Math.round(h * 10) / 10).replace(".", ",") + " h; tegelikult arvesta 70-80%-ga."); }
  }
  // ---- standards
  for (const [re, en, ee] of STD) if (re.test(l) && /current|vool|max|power|mA|amp|võimsus/.test(l) && !/charger|laadija/.test(l)) return say(lang, en, ee);
  if ((m = l.match(/ddr(\d)-(\d{3,4})/))) {
    // the rates are multiples of 100/3 MT/s: DDR4-2133 is 2133⅓, 2666 is 2666⅔
    const mts = Number(m[2]), exact = Math.round(mts * 3 / 100) * 100 / 3, mb = Math.round((Math.abs(exact - mts) < 1 ? exact : mts) * 8);
    return say(lang, "DDR" + m[1] + "-" + mts + ": " + mts + " MT/s × 8 bytes = " + mb + " MB/s ≈ " + (mb / 1000).toFixed(1) + " GB/s per module (64-bit channel); dual channel doubles it.", "DDR" + m[1] + "-" + mts + ": " + mts + " MT/s × 8 baiti = " + mb + " MB/s ≈ " + (mb / 1000).toFixed(1).replace(".", ",") + " GB/s mooduli kohta; kahe kanaliga kaks korda rohkem.");
  }
  if (/\bawg\b|wire gauge|juhtme ristlõige|ristlõige/.test(l)) {
    const a = qty(s, "a|amps?|amprit?");
    if (a) { const g = AWG.slice().reverse().find(x => x[2] >= a * 1.25) || AWG[AWG.length - 1]; return say(lang, "For " + a + " A use at least " + g[0] + " AWG (" + g[1] + " mm², about " + g[2] + " A in chassis wiring); with 25% margin. Long runs, bundles or mains wiring need thicker wire (and local rules).", a + " A jaoks kasuta vähemalt " + g[0] + " AWG (" + g[1] + " mm²); pikemate juhtmete või kimpude puhul jämedamat."); }
  }
  if (/forward voltage|päripinge/.test(l)) {
    return say(lang, "Typical forward voltages: silicon diode about 0.6-0.7 V (1N4148, 1N4007 up to 1 V at full current), Schottky 0.2-0.45 V, germanium 0.3 V; LEDs: red 1.8-2.2 V, yellow/green 2.0-2.4 V, blue/white 2.8-3.4 V.", "Tüüpilised päripinged: ränidiood 0,6-0,7 V, Schottky 0,2-0,45 V; LED: punane 1,8-2,2 V, sinine/valge 2,8-3,4 V.");
  }
  // ---- Ohm's law and power with two given quantities
  const V = qty(s, "v|volts?|volti?"), I = qty(s, "a|amps?|amprit?|ampers?"), R = qty(s, OHM), W = qty(s, "w|watts?|vatti?");
  if (/power|võimsus|watt|deliver|annab/.test(l) || /charger|laadija/.test(l)) {
    if (V && I) return say(lang, "P = V × I = " + eng(V, "V") + " × " + eng(I, "A") + " = " + eng(V * I, "W") + ".", "P = U × I = " + eng(V, "V", lang) + " × " + eng(I, "A", lang) + " = " + eng(V * I, "W", lang) + ".");
    if (I && R) return say(lang, "P = I² × R = " + eng(I * I * R, "W") + ".", "P = I² × R = " + eng(I * I * R, "W", lang) + ".");
    if (V && R) return say(lang, "P = V² / R = " + eng(V * V / R, "W") + ".", "P = U² / R = " + eng(V * V / R, "W", lang) + ".");
  }
  if (/current|vool/.test(l) && V && R) return say(lang, "I = V / R = " + eng(V / R, "A") + ".", "I = U / R = " + eng(V / R, "A", lang) + ".");
  if (/resist|takist/.test(l) && V && I && !/led/.test(l)) return say(lang, "R = V / I = " + eng(V / I, "Ω") + ".", "R = U / I = " + eng(V / I, "Ω", lang) + ".");
  if (/voltage|pinge/.test(l) && I && R) return say(lang, "V = I × R = " + eng(I * R, "V") + ".", "U = I × R = " + eng(I * R, "V", lang) + ".");
  // ---- components
  const part = PARTS.find(p => p[0].some(n => new RegExp("\\b" + n.replace(/[-]/g, "\\-") + "\\b").test(l)));
  if (part && /^(what|mis|tell|describe|pinout|pin|which|kirjelda|räägi)|pinout|viigud|what is|mis on|tolerant|talub|voltage|pinge/.test(l)) return say(lang, part[1], part[2]);
  return null;
}

function facts(q, lang) {
  const l = String(q).toLowerCase();
  return PARTS.filter(p => p[0].some(n => new RegExp("\\b" + n + "\\b").test(l))).map(p => p[1]).slice(0, 2);
}
