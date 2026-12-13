// juhan: rust
// The Rust Juhan's engine: exact reference answers (primitive types' sizes
// and ranges computed with BigInt, the compiler's error codes, formatting
// traits, standard macros and attributes) and, for how-to questions, the
// standard library's idiom as a fact for the model (from the Rust
// reference, std documentation and the rustc error index).
// test: answer("What is the size of a u64 in bytes?", "en", {}).includes("8 bytes")
// test: answer("What is the maximum value of u8?", "en", {}).includes("255")
// test: answer("What is the maximum value of u128?", "en", {}).includes("340282366920938463463374607431768211455")
// test: answer("What is the default integer type in Rust?", "en", {}).includes("i32")
// test: answer("Which trait lets a type be printed with {} in Rust?", "en", {}).includes("Display")
// test: answer("Which macro prints to standard error in Rust?", "en", {}).startsWith("eprintln!")
// test: answer("Which macro creates a vector in Rust?", "en", {}).includes("vec!")
// test: answer("Which crate attribute makes a crate not use the standard library?", "en", {}).includes("#![no_std]")
// test: answer("What does 'cannot borrow as mutable more than once at a time' mean?", "en", {}).includes("E0499")
// test: answer("What does E0597 mean in Rust?", "en", {}).includes("live long enough")
// test: answer("Mis on Rustis i64 suurim väärtus?", "et", {}).includes("9223372036854775807")
// test: answer("How do I read a file to a String in Rust?", "en", {}) === null
// test: facts("How do I read a file to a String in Rust?", "en", {}).some(f => f.includes("read_to_string"))
// test: facts("Kuidas Rustis vektorit sorteerida?", "et", {}).some(f => f.includes("sort"))
// test: answer("Why is Rust popular?", "en", {}) === null
// test: answer("What does #[derive(Debug)] do?", "en", {}).includes("{:?}")

function say(lang, en, ee) { return lang === "et" ? ee : en; }

var INTS = { i8: 8, i16: 16, i32: 32, i64: 64, i128: 128, isize: 64, u8: 8, u16: 16, u32: 32, u64: 64, u128: 128, usize: 64 };
var OTHER = { f32: [4, "IEEE 754 single precision, about 7 significant digits, max about 3.4e38"], f64: [8, "IEEE 754 double precision, about 15-16 significant digits, max about 1.8e308"], char: [4, "a Unicode scalar value (U+0000..U+D7FF and U+E000..U+10FFFF)"], bool: [1, "true or false"], "()": [0, "the unit type"] };
function range(t) {
  const b = BigInt(INTS[t]);
  return t[0] === "i" ? [-(2n ** (b - 1n)), 2n ** (b - 1n) - 1n] : [0n, 2n ** b - 1n];
}

// rustc error index (doc.rust-lang.org/error_codes)
var ERR = {
  E0004: "non-exhaustive patterns: a match does not cover every possible value (add the missing arms or a _ arm)",
  E0015: "a non-const function is called in a constant or static",
  E0061: "a function was called with the wrong number of arguments",
  E0063: "a struct literal is missing a field",
  E0106: "a reference type is missing a lifetime specifier (write it, e.g. &'a str)",
  E0277: "a type does not implement a trait that is required (a trait bound is not satisfied)",
  E0308: "mismatched types: the value's type is not the type expected there",
  E0369: "a binary operator (like + or ==) is used on a type that does not implement it",
  E0373: "a closure may outlive the function but borrows a local variable (use a move closure)",
  E0382: "use of a moved value: the value was moved (its ownership went elsewhere) and is used after the move; clone it, borrow it, or restructure",
  E0384: "an immutable variable is assigned twice (declare it with let mut)",
  E0412: "a type name is not found in this scope",
  E0425: "an unresolved name: the variable or function is not found in this scope",
  E0433: "failed to resolve a path: a module or crate is not found (check the use statements and Cargo.toml)",
  E0499: "a value is borrowed as mutable more than once at a time (only one &mut borrow may be live)",
  E0502: "a value is borrowed as mutable while it is also borrowed as immutable (or the other way round)",
  E0505: "a value is moved out while it is borrowed",
  E0507: "a value is moved out of a borrow (behind a reference); clone it or take a reference",
  E0596: "a value is borrowed as mutable but it is not declared mutable (let mut, or &mut)",
  E0597: "a borrowed value does not live long enough: the reference outlives the value it points to",
  E0599: "no method with this name is found for the type (or the trait providing it is not in scope)",
  E0614: "a value that is not a pointer is dereferenced",
  E0716: "a temporary value is dropped while it is still borrowed (bind it to a variable first)",
};
var MSG = [[/more than once at a time/, "E0499"], [/as mutable because it is also borrowed as immutable|as immutable because it is also borrowed as mutable/, "E0502"], [/use of moved value|value (used|borrowed) here after move/, "E0382"], [/does not live long enough/, "E0597"], [/mismatched types/, "E0308"], [/cannot assign twice/, "E0384"], [/missing lifetime specifier/, "E0106"], [/cannot move out of/, "E0507"], [/not declared as mutable|cannot borrow .* as mutable, as it is not/, "E0596"], [/temporary value dropped while borrowed/, "E0716"], [/may outlive the current function/, "E0373"]];

var FMT = [["{}", "Display", "std::fmt::Display (implement it by hand: fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result)"], ["{:?}", "Debug", "std::fmt::Debug (usually #[derive(Debug)]; {:#?} pretty-prints)"], ["{:x}", "LowerHex", "std::fmt::LowerHex"], ["{:X}", "UpperHex", "std::fmt::UpperHex"], ["{:b}", "Binary", "std::fmt::Binary"], ["{:o}", "Octal", "std::fmt::Octal"], ["{:e}", "LowerExp", "std::fmt::LowerExp"], ["{:p}", "Pointer", "std::fmt::Pointer"]];

// [name, what it does (words to match)]
var MACROS = [["vec!", "creates a Vec vector from elements: vec![1, 2, 3] or vec![0; n]"], ["println!", "prints a line to standard output"], ["print!", "prints to standard output without a newline"], ["eprintln!", "prints a line to standard error stderr (not stdout)"], ["eprint!", "prints to standard error stderr without a newline"],
  ["format!", "formats into a new String"], ["write!", "writes formatted text to a writer or a String (fmt::Write)"], ["writeln!", "writes formatted text with a newline to a writer"], ["panic!", "panics: stops the thread with a message"], ["assert!", "panics if a condition is false"],
  ["assert_eq!", "panics if two values are not equal (tests)"], ["assert_ne!", "panics if two values are equal (tests)"], ["debug_assert!", "an assert only in debug builds"], ["todo!", "marks unfinished code; panics when reached"], ["unimplemented!", "marks unimplemented code; panics when reached"],
  ["unreachable!", "marks code that should never be reached; panics"], ["dbg!", "prints an expression and its value to stderr for debugging and returns it"], ["matches!", "tests whether a value matches a pattern, giving a bool"], ["include_str!", "includes a file's contents as a &str at compile time"], ["include_bytes!", "includes a file's bytes at compile time"],
  ["env!", "reads an environment variable at compile time"], ["concat!", "concatenates literals into a &'static str"], ["cfg!", "tests a configuration flag at compile time, giving a bool"], ["thread_local!", "declares a thread-local static"], ["macro_rules!", "defines a declarative macro"]];
var ATTRS = [["#![no_std]", "crate attribute: the crate does not use (link) the standard library std, only core (and alloc)"], ["#![no_main]", "crate attribute: no standard main entry point"], ["#[derive(...)]", "derives trait implementations automatically, e.g. #[derive(Debug, Clone, PartialEq)]"], ["#[test]", "marks a unit test function, run by cargo test"], ["#[cfg(test)]", "compiles the item only when testing"],
  ["#[inline]", "suggests inlining a function"], ["#[repr(C)]", "C-compatible memory layout of a struct or enum"], ["#[allow(...)]", "silences a lint warning"], ["#[must_use]", "warns when the return value is ignored"], ["#[non_exhaustive]", "the type may get more fields or variants later"], ["#[deprecated]", "marks an item as deprecated"], ["#![forbid(unsafe_code)]", "crate attribute: forbids unsafe code"]];
var DERIVE = { Debug: "{:?} formatting (debug output) of the type", Clone: ".clone() to duplicate the value", Copy: "copying instead of moving (the type must also be Clone and have only Copy fields)", PartialEq: "== and != comparison", Eq: "full equality (needed for HashMap keys with Hash)", Hash: "hashing (HashMap and HashSet keys)", PartialOrd: "<, >, <=, >= comparison", Ord: "total ordering (sort(), BTreeMap keys)", Default: "Type::default() with each field's default" };

// how-to idioms (std documentation): given to the model as facts
var HOWTO = [
  [/read .*file|file .*(string|read)|faili lugeda|loe fail/, "Read a whole file: let s = std::fs::read_to_string(\"path\")?; (std::fs::read for bytes; BufReader::new(File::open(p)?).lines() line by line)"],
  [/(string|str|text).*(int|integer|number|i32|u32|f64)|parse|teisenda.*arvuks/, "Parse a string: let n: i32 = s.trim().parse()?; or s.parse::<i32>() which gives Result<i32, ParseIntError>"],
  [/sort|sorteeri/, "Sort a Vec in place: v.sort(); v.sort_unstable() (faster); v.sort_by(|a, b| a.partial_cmp(b).unwrap()) for floats; v.sort_by_key(|x| x.len()); reverse: v.sort_by(|a, b| b.cmp(a))"],
  [/index|enumerate|indeks/, "Iterate with indices: for (i, x) in v.iter().enumerate() { ... }"],
  [/hashmap|hash map|dictionary|sõnastik/, "HashMap: use std::collections::HashMap; let mut m = HashMap::new(); m.insert(k, v); m.get(&k); *m.entry(k).or_insert(0) += 1;"],
  [/thread|lõim|share data|jaga/, "Share data between threads: Arc<Mutex<T>> (or Arc<RwLock<T>>, atomics): let d = Arc::new(Mutex::new(0)); let d2 = Arc::clone(&d); thread::spawn(move || *d2.lock().unwrap() += 1);"],
  [/unit test|test\b|testi/, "Unit tests: #[cfg(test)] mod tests { use super::*; #[test] fn works() { assert_eq!(add(2, 2), 4); } } and run cargo test"],
  [/string.*&str|&str.*string/, "String is an owned, growable UTF-8 buffer on the heap; &str is a borrowed string slice (a view into a String or a literal); &String coerces to &str, s.to_string() / String::from(s) make a String"],
  [/\?\s*operator|question mark|\boperator \?/, "The ? operator: on Err(e) (or None) it returns early from the function with the error (converted with From::from), on Ok(v) it gives v; the function must return Result or Option"],
  [/unwrap_or/, "Option::unwrap_or(default) gives the value of Some, or the default for None (unwrap_or_else(|| ...) computes it lazily, unwrap_or_default() uses Default)"],
  [/lifetime/, "A lifetime is the region of code where a reference is valid; annotations like fn f<'a>(x: &'a str) -> &'a str tell the borrow checker how references' lifetimes relate (they do not change how long values live)"],
  [/move.*closure|closure.*move/, "A move closure takes ownership of the variables it captures (moved, or copied for Copy types) instead of borrowing them; needed for thread::spawn and returning closures"],
  [/vec(tor)?.*(create|new|make)|(create|new|make).*vec/, "Create a Vec: let v = vec![1, 2, 3]; or let mut v = Vec::new(); v.push(1); Vec::with_capacity(n) preallocates"],
];

function answer(q, lang) {
  const s = String(q), l = s.toLowerCase();
  if (!/\brust|\b[iu](8|16|32|64|128|size)\b|\bf(32|64)\b|\be0\d{3}\b|\bborrow|macro|makro|trait|crate|derive|#\[|cargo/.test(l)) return null;
  let m;
  // error codes and messages
  if ((m = s.match(/\b(E0\d{3})\b/i))) {
    const c = m[1].toUpperCase();
    if (ERR[c]) return say(lang, "Rust error " + c + ": " + ERR[c] + ".", "Rusti viga " + c + ": " + ERR[c] + ".");
  }
  for (const [re, c] of MSG) if (re.test(l)) return say(lang, "That is rustc error " + c + ": " + ERR[c] + ".", "See on rustc viga " + c + ": " + ERR[c] + ".");
  // primitive types
  if ((m = l.match(/\b([iu](?:8|16|32|64|128|size)|f32|f64|char|bool)\b/))) {
    const t = m[1];
    if (/size|bytes|bits|how big|baiti|suurus|mitu baiti/.test(l) && !/max|min/.test(l)) {
      if (INTS[t]) return say(lang, t + " is " + INTS[t] / 8 + " bytes (" + INTS[t] + " bits)" + (/size/.test(t) ? " on a 64-bit target (pointer-sized: 4 bytes on 32-bit)" : "") + ".", t + " on " + INTS[t] / 8 + " baiti (" + INTS[t] + " bitti).");
      if (OTHER[t]) return say(lang, t + " is " + OTHER[t][0] + " bytes: " + OTHER[t][1] + ".", t + " on " + OTHER[t][0] + " baiti.");
    }
    if (INTS[t] && /max|min|range|largest|smallest|suurim|vähim|ulatus|vahemik/.test(l)) {
      const [lo, hi] = range(t);
      if (/max|largest|suurim/.test(l) && !/min|smallest|vähim/.test(l)) return say(lang, t + "::MAX = " + hi + ".", t + "::MAX = " + hi + ".");
      if (/min|smallest|vähim/.test(l) && !/max|largest|suurim/.test(l)) return say(lang, t + "::MIN = " + lo + ".", t + "::MIN = " + lo + ".");
      return say(lang, t + " ranges from " + lo + " to " + hi + ".", t + " vahemik on " + lo + " kuni " + hi + ".");
    }
  }
  if (/default (integer|int)|vaikimisi täisarv/.test(l)) return say(lang, "The default integer type is i32 (an integer literal with no other constraint is i32).", "Vaikimisi täisarvutüüp on i32.");
  if (/default (float|floating)|vaikimisi ujukoma/.test(l)) return say(lang, "The default floating-point type is f64.", "Vaikimisi ujukomatüüp on f64.");
  // formatting traits
  for (const [spec, tr, full] of FMT) if (l.includes(spec.toLowerCase()) && /trait|print|format|vorming|implement/.test(l)) return say(lang, "Formatting with " + spec + " needs the trait " + tr + ": " + full + ".", spec + " vormindamiseks on vaja traiti " + tr + ": " + full + ".");
  // derive
  if ((m = s.match(/derive\((\w+)\)/))) if (DERIVE[m[1]]) return say(lang, "#[derive(" + m[1] + ")] generates an implementation of the " + m[1] + " trait, which gives " + DERIVE[m[1]] + ".", "#[derive(" + m[1] + ")] loob traidi " + m[1] + " implementatsiooni: " + DERIVE[m[1]] + ".");
  // which macro / attribute
  const which = (tab, re) => {
    if (!re.test(l)) return null;
    const ws = (l.replace(/\b(which|what|macro|makro|attribute|atribuut|rust|does|the|a|an|in|to|is|crate|makes|creates|lets|use|kas)\b/g, " ").match(/[a-z]{3,}/g) || []);
    let best = null, bs = 0, tie = false;
    for (const [n, d] of tab) { const sc = ws.filter(w => d.toLowerCase().includes(w) || n.includes(w)).length - (/without/.test(d) && !/without|newline|no new/.test(l) ? 0.5 : 0); if (sc > bs) { best = [n, d]; bs = sc; tie = false; } else if (sc === bs && sc > 0) tie = true; }
    return best && !tie && bs >= Math.min(2, ws.length) ? best : null;
  };
  let w = which(MACROS, /which macro|what macro|milline makro|mis makro/);
  if (w) return say(lang, w[0] + ": " + w[1] + ".", w[0] + ": " + w[1] + ".");
  w = which(ATTRS, /which (crate )?attribute|what (crate )?attribute|milline atribuut/);
  if (w) return say(lang, w[0] + ": " + w[1] + ".", w[0] + ": " + w[1] + ".");
  return null;
}

function facts(q, lang) {
  const l = String(q).toLowerCase();
  return HOWTO.filter(h => h[0].test(l)).map(h => h[1]).slice(0, 3);
}
