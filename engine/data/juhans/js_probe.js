// The "js:CODE" probe of the Juhan engines: runs CODE (direct eval, so its
// console.log is captured) and gives {ok, value, log} or {ok: false,
// error, log} as JSON text, values shown the way Node prints them. AI-OS
// runs it in a fresh QuickJS runtime with no natives for every probe.
function __jsprobe(code) {
  var log = [];
  function show(v, depth, top) {
    depth = depth || 0;
    if (typeof v === "string") return top ? JSON.stringify(v) : "'" + v.replace(/'/g, "\\'") + "'";
    if (typeof v === "number") return Object.is(v, -0) ? "-0" : String(v);
    if (typeof v === "bigint") return v + "n";
    if (typeof v === "undefined" || v === null || typeof v === "boolean") return String(v);
    if (typeof v === "symbol") return v.toString();
    if (typeof v === "function") return "[Function: " + (v.name || "(anonymous)") + "]";
    if (depth > 3) return Array.isArray(v) ? "[Array]" : "[Object]";
    if (Array.isArray(v)) return "[" + v.map(function (x) { return show(x, depth + 1); }).join(", ") + "]";
    if (v instanceof Map) return "Map(" + v.size + ") {" + Array.from(v).map(function (e) { return " " + show(e[0], depth + 1) + " => " + show(e[1], depth + 1); }).join(",") + (v.size ? " " : "") + "}";
    if (v instanceof Set) return "Set(" + v.size + ") {" + Array.from(v).map(function (x) { return " " + show(x, depth + 1); }).join(",") + (v.size ? " " : "") + "}";
    if (v instanceof Date) return isNaN(v) ? "Invalid Date" : v.toISOString();
    if (v instanceof RegExp) return String(v);
    if (v instanceof Error) return v.name + ": " + v.message;
    if (typeof Promise !== "undefined" && v instanceof Promise) return "Promise { <pending> }";
    var ks = Object.keys(v);
    return ks.length ? "{ " + ks.map(function (k) { return (/^[A-Za-z_$][\w$]*$/.test(k) ? k : JSON.stringify(k)) + ": " + show(v[k], depth + 1); }).join(", ") + " }" : "{}";
  }
  var console = { log: function () { log.push(Array.prototype.map.call(arguments, function (x) { return typeof x === "string" ? x : show(x); }).join(" ")); } };
  console.info = console.warn = console.error = console.log;
  var out;
  try {
    var v = eval(code);
    out = { ok: true, value: show(v, 0, true), type: v === null ? "null" : typeof v, log: log };
  } catch (e) {
    out = { ok: false, error: (e && e.name ? e.name + ": " + e.message : String(e)), log: log };
  }
  var s = JSON.stringify(out);
  return s.length > 4000 ? JSON.stringify({ ok: out.ok, value: String(out.value || "").slice(0, 2000) + "...", error: out.error, log: log.slice(0, 20) }) : s;
}
