// juhan: aios
// data: aios_commands
// The AI-OS guide Juhan's engine: the console's commands and settings
// (tables/aios_commands.txt, generated from the kernel source by
// tools/mk_aios_tables.py). It answers what a command or setting does and
// which setting turns a feature on or off, and check() rejects answers
// that name a command, llm/learn subcommand or setting AI-OS does not have.
// test: answer("How do I turn off prompt lookup?", "en", {}).includes("set ai_guess=off")
// test: answer("How do I turn off Juku's skills?", "en", {}).includes("set ai_skills=off")
// test: answer("Kuidas lülitada välja Juhanid?", "et", {}).includes("set ai_juhans=off")
// test: answer("How do I disable JavaScript in the browser?", "en", {}).includes("set browser_js=off")
// test: answer("How do I turn off Juku's practice?", "en", {}).includes("set ai_practice=off")
// test: answer("What does the command 'status' do?", "en", {}).includes("temperature")
// test: answer("Mis teeb käsk 'hw'?", "et", {}).includes("hardware")
// test: answer("What does 'set ai_cache' do?", "en", {}).includes("repeated question")
// test: answer("How do I change the keyboard layout in AI-OS?", "en", {}).includes("set keyboard=")
// test: answer("What is Juku?", "en", {}) === null
// test: answer("Which command shows Juku's exam scores?", "en", {}).includes("'llm exam'")
// test: answer("Mis käsuga näen Juhanite tulemusi?", "et", {}).includes("'llm juhans'")
// test: answer("How do I undo the last learned version?", "en", {}).includes("'llm rollback'")
// test: answer("How do I make AI-OS faster?", "en", {}) === null
// test: answer("Kuidas ma tean, kas Juku vastus on õige?", "et", {}) === null
// test: check("How do I see the network?", "Type `netstat -a` in the console.", "en", {}).includes("netstat")
// test: check("How do I see the network?", "Type `net` in the console.", "en", {}) === null
// test: check("How?", "Use 'set ai_turbo=on'.", "en", {}).includes("ai_turbo")
// test: check("How?", "Use 'set ai_guess=off'.", "en", {}) === null
// test: check("How?", "Run `llm frobnicate`.", "en", {}).includes("frobnicate")
// test: check("How?", "Run `learn pause`.", "en", {}) === null
// test: check("How?", "Open Settings > Wi-Fi and pick the network.", "en", {}) === null
// test: facts("How do I see the CPU temperature?", "en", {}).some(f => f.includes("'status'"))

function say(lang, en, ee) { return lang === "et" ? ee : en; }
var TXT = typeof TABLE_aios_commands === "string" ? TABLE_aios_commands : "";
var CMDS = [], WORDS = {}, LLM = {}, LEARN = {}, SETS = [], MAN = [];
TXT.split("\n").forEach(function (line) {
  const k = line[0], r = line.slice(1);
  if (k === "C") { const [c, d] = r.split("|"); CMDS.push([c, d]); WORDS[c.split(" ")[0]] = 1; }
  else if (k === "W") WORDS[r] = 1;
  else if (k === "L") LLM[r] = 1;
  else if (k === "R") LEARN[r] = 1;
  else if (k === "M") MAN.push(r);
  else if (k === "S") { const i = r.indexOf("|"); SETS.push([r.slice(0, i), r.slice(i + 1)]); }
});
// words that say nothing about which feature is meant
var STOP = /^(how|do|does|can|could|i|me|my|the|a|an|to|of|in|on|off|turn|switch|disable|enable|stop|start|keep|keeping|from|is|it|ai|aios|ai-os|juku|juku's|what|which|setting|settings|change|set|kuidas|lülitada|lülita|välja|sisse|peatada|keela|luba|mis|millega|kas|ja|the|should|want|computer|this|that|be|must|long|before|after|with|for|its)$/;
var SYN = { "juhanid": "juhans", "juhanite": "juhans", "skills": "skills", "oskused": "skills", "oskusi": "skills", "history": "history", "ajalugu": "history", "clock": "clock", "kell": "clock", "network": "network", "idle": "idle", "learning": "learning", "õppimine": "learning", "practice": "practice", "harjutamine": "practice" };

function settingFor(q) {
  const ws = (String(q).toLowerCase().match(/[a-zõäöü'_-]+/g) || []).map(w => w.replace(/'s$/, "")).map(w => SYN[w] || w).filter(w => w.length > 2 && !STOP.test(w));
  if (!ws.length) return null;
  let best = null, bs = 0, tie = false;
  for (const [k, d] of SETS) {
    const hay = (k.replace(/_/g, " ") + " " + d).toLowerCase();
    // a word of the setting's own name counts a little more (breaks ties
    // like "skills": ai_skills before ai_skill_learn)
    const keyw = k.split("_");
    const sc = ws.filter(w => hay.includes(w) || hay.includes(w.replace(/s$/, ""))).length + 0.5 * ws.filter(w => keyw.includes(w)).length;
    if (sc > bs) { best = [k, d]; bs = sc; tie = false; } else if (sc === bs && sc > 0) tie = true;
  }
  // every content word of the question must fit the setting
  return best && !tie && bs >= ws.length ? best : null;
}

// "which command / how do I ...": the manual line that fits the question's
// words clearly best (at least two of them, and more than any other line)
var MSTOP = /^(which|what|command|commands|käsk|käsuga|käsu|käske|show|shows|näitab|näen|näha|vaatan|vaadata|kuidas|milline|mille|where|kust|kus|juku|jukul|jukut|juku's|ai-os|aios|there|have|does|with|from|into|that|this|mida|kuna|ning|kas|olen|saan|teha|make|want)$/;
function stem(w) { return w.slice(0, Math.max(4, Math.min(w.length - 1, 5))); }
function manualFor(q) {
  const ws = (String(q).toLowerCase().match(/[a-zõäöü'-]+/g) || []).map(w => w.replace(/'s$/, "")).filter(w => w.length > 2 && !MSTOP.test(w) && !STOP.test(w));
  // a line matches a word when one of its words starts with the word's stem
  const lines = MAN.map(x => " " + (x.toLowerCase().match(/[a-zõäöü0-9-]+/g) || []).join(" ")), N = lines.length;
  // a word found in many lines says little: weight each by its rarity
  const idf = ws.map(w => { const df = lines.filter(h => h.includes(" " + stem(w))).length; return df ? Math.log((N + 1) / df) : 0; });
  let best = null, bs = 0, second = 0, bn = 0;
  lines.forEach((h, i) => {
    let sc = 0, n = 0;
    ws.forEach((w, j) => { if (idf[j] && h.includes(" " + stem(w))) { sc += idf[j]; n++; } });
    if (sc > bs) { second = bs; bs = sc; best = MAN[i]; bn = n; } else if (sc > second) second = sc;
  });
  return bn >= 2 && bs >= 3 && bs > 1.3 * second ? best : null;
}

function answer(q, lang) {
  const s = String(q), l = s.toLowerCase();
  let m;
  // "what does command X do"
  if ((m = s.match(/(?:command|käsk|käsu)\s+['"`„]?([a-z][a-z0-9_-]*)['"`”]?/i)) && /what does|what is|mis teeb|mida teeb|mis on/.test(l)) {
    const c = CMDS.find(x => x[0] === m[1].toLowerCase() || x[0].split(" ")[0] === m[1].toLowerCase());
    if (c) return say(lang, "'" + c[0] + "': " + c[1] + ".", "'" + c[0] + "': " + c[1] + " (see 'help').");
  }
  // "what does set X do"
  if ((m = s.match(/\bset\s+([a-z_0-9]+)/i)) && /what|mis|mida/.test(l)) {
    const st = SETS.find(x => x[0] === m[1].toLowerCase());
    if (st) return say(lang, "'set " + st[0] + "=...' sets " + st[1] + ".", "'set " + st[0] + "=...': " + st[1] + ".");
  }
  // "how do I turn off / disable X", "how long idle before learning"
  const off = /turn off|switch off|disable|stop .*(from|keeping)|keela|lülita.* välja|lülitada välja|välja lülitada/.test(l), on = /turn on|switch on|enable|lülita.* sisse/.test(l);
  if (off || on || /how (do i )?change|kuidas muuta/.test(l)) {
    const st = settingFor(s);
    if (st) {
      const onoff = /\(on\/off\)/.test(st[1]);
      if (onoff && (off || on)) return say(lang, "Type 'set " + st[0] + "=" + (off ? "off" : "on") + "' in the console (" + st[1].replace(/\s*\(on\/off\).*$/, "") + ").", "Kirjuta konsooli 'set " + st[0] + "=" + (off ? "off" : "on") + "' (" + st[1].replace(/\s*\(on\/off\).*$/, "") + ").");
      if (!onoff) return say(lang, "Type 'set " + st[0] + "=VALUE' in the console: " + st[1] + ".", "Kirjuta konsooli 'set " + st[0] + "=VÄÄRTUS': " + st[1] + ".");
    }
  }
  // only about AI-OS itself: the manual also names Rust, maths, networks
  if (/\b(command|which|how (do|can) i|milline|kuidas)\b|käsk|käsu/.test(l) && /ai-?os|juku|juhan|console|konsool|command|käsk|käsu|learned|õpitud|\bllm\b/.test(l)) {
    const line = manualFor(s);
    if (line) return say(lang, "From the AI-OS manual: " + line, "AI-OS-i juhendist: " + line);
  }
  return null;
}

function facts(q, lang) {
  const l = String(q).toLowerCase(), out = [];
  for (const [c, d] of CMDS) if (new RegExp("\\b" + c.split(" ")[0] + "\\b").test(l) || d.toLowerCase().split(/[^a-z]+/).filter(w => w.length > 4).some(w => l.includes(w))) out.push("console command '" + c + "': " + d);
  const st = settingFor(q);
  if (st) out.push("setting 'set " + st[0] + "=...': " + st[1]);
  return out.slice(0, 4);
}

// Every console command quoted in the answer must exist.
function check(q, a, lang) {
  const t = String(a), bad = [];
  const quoted = (t.match(/`([^`\n]{1,60})`|'([a-z][a-z0-9_ =.-]{1,50})'/g) || []).map(x => x.slice(1, -1).trim());
  for (const c of quoted) {
    const w = c.split(/\s+/), cmd = w[0].toLowerCase();
    if (!/^[a-z][a-z0-9_-]*$/.test(cmd)) continue;
    if (cmd === "set") {
      const k = (w[1] || "").split("=")[0];
      if (k && !SETS.some(x => x[0] === k)) bad.push("there is no setting '" + k + "'");
      continue;
    }
    if (cmd === "llm" && w[1] && !LLM[w[1]]) { bad.push("'llm " + w[1] + "' is not an llm subcommand (they are: " + Object.keys(LLM).join(", ") + ")"); continue; }
    if ((cmd === "learn" || cmd === "study") && w[1] && !LEARN[w[1]] && !/^[A-Z<]/.test(w[1])) { bad.push("'learn " + w[1] + "' is not a learn subcommand (they are: " + Object.keys(LEARN).join(", ") + ")"); continue; }
    // a single quoted word that is no command may be a value, a file or an app: only flag command-shaped ones (with arguments or backticks)
    if (!WORDS[cmd] && (w.length > 1 || /`/.test(t)) && /^[a-z]{2,}$/.test(cmd)) bad.push("AI-OS has no console command '" + cmd + "'");
  }
  return bad.length ? bad.slice(0, 2).join("; ") + " (the console's commands: 'help')" : null;
}
