//! Reflexes: routine requests recognised without the language model.
//!
//! Only whole, unambiguous phrasings match (English and Estonian); anything
//! else returns None and goes to the model. A false "no" costs some seconds,
//! a false "yes" does the wrong thing, so the patterns are strict.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    OpenApp(&'static str),
    Calc(String),
    Note(String),
    Time,
    Date,
    Weather { place: String, tomorrow: bool },
    Cpu,
    Ram,
    Temp,
    Ip,
    /// open a web address in the browser ("ava err.ee")
    OpenUrl(String),
    /// a short verdict on the last answer ("very good, this is correct!"):
    /// rate it like 'llm good' / 'llm bad'
    Rate(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reflex {
    pub act: Act,
    pub estonian: bool,
}

/// Does the text look Estonian? Common Estonian words, or the letters
/// õäöü in a word that is not a name ("Pärnu" in English text is not).
pub fn is_estonian(q: &str) -> bool {
    const WORDS: &[&str] = &[
        "mis", "kui", "ava", "tee", "ilm", "ilma", "kell", "palju", "täna", "homme", "kus", "kes", "miks", "palun", "arvuta", "märge", "märkus", "ja", "ei", "mul", "minu", "sina", "mina", "kas", "kuidas", "milline", "praegu", "aitäh", "tere", "hea", "seda", "teha",
        "mu", "ma", "muide", "nimi", "olen", "oled", "aga", "siis", "veel", "sul", "tal", "meil", "teil", "pole", "oma", "kirjuta", "selgita", "lühidalt", "mitu", "sajab",
        // commands and everyday words without õ/ä/ö/ü ("Lisa sinna faili ...")
        "lisa", "sinna", "siia", "seal", "siin", "faili", "failist", "kausta", "otsi", "leia", "salvesta", "vaata", "kustuta", "sulge", "loe", "ütle", "jah", "nad", "sinu", "tema", "oli", "olid", "ole", "olla", "kogu", "ning", "ehk", "nii", "ka", "et", "mida", "mille", "millal", "sest", "kuna", "selle", "sellest", "internetist", "retsept", "tubli", "suurepärane",
    ];
    let words: Vec<&str> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| {
        let l = w.to_lowercase();
        WORDS.contains(&l.as_str()) || (!w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) && l.chars().any(|c| matches!(c, 'õ' | 'ä' | 'ö' | 'ü')))
    })
}

fn norm(q: &str) -> String {
    let mut s: String = q.trim().to_lowercase();
    while s.ends_with(['?', '.', '!']) {
        s.pop();
    }
    let mut s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    for p in ["please ", "palun ", "can you ", "could you ", "kas sa saad ", "kas saaksid "] {
        if let Some(r) = s.strip_prefix(p) {
            s = r.to_string();
        }
    }
    for p in [" please", " palun", " for me"] {
        if let Some(r) = s.strip_suffix(p) {
            s = r.to_string();
        }
    }
    s
}

const APPS: [(&str, &[&str]); 9] = [
    ("paint", &["paint", "joonistus", "joonistusprogramm", "joonistamine"]),
    ("notes", &["notes", "note app", "notepad", "märkmed", "märkmik", "märkmete rakendus"]),
    ("files", &["files", "file manager", "failid", "failihaldur"]),
    ("calculator", &["calculator", "calc", "kalkulaator"]),
    ("monitor", &["monitor", "system monitor", "task manager", "süsteemimonitor"]),
    ("settings", &["settings", "seaded", "sätted"]),
    ("browser", &["browser", "web browser", "brauser", "veebilehitseja", "veebibrauser"]),
    ("sheets", &["sheets", "spreadsheet", "tabel", "tabelid", "tabelarvutus"]),
    ("learning", &["learning center", "learning", "õppekeskus"]),
];

/// "err.ee", "www.example.com/x", "https://..." as an https address; not
/// file names ("test1.txt") or words.
fn web_address(u: &str) -> Option<String> {
    if u.contains(char::is_whitespace) || u.is_empty() {
        return None;
    }
    if u.starts_with("http://") || u.starts_with("https://") {
        return Some(u.to_string());
    }
    let host = u.split('/').next().unwrap_or("");
    let tld = host.rsplit('.').next().unwrap_or("");
    let ok = host.contains('.')
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && (2..=6).contains(&tld.len())
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && !["txt", "md", "json", "csv", "rs", "js", "html", "htm", "png", "jpg", "gif", "bmp", "wav", "zip", "gguf", "py", "sh", "efi", "pdf", "toml", "log"].contains(&tld);
    if ok { Some(format!("https://{}", u)) } else { None }
}

/// A short message that only praises or faults the last answer: Some(true)
/// for praise, Some(false) for "wrong"; None for anything else (questions,
/// longer messages, greetings).
fn verdict(s: &str) -> Option<bool> {
    let t: String = s.chars().map(|c| if c.is_alphanumeric() || c == '\'' || c == ' ' { c } else { ' ' }).collect();
    let t = format!(" {} ", t.split_whitespace().collect::<Vec<_>>().join(" "));
    if s.contains('?') || t.split_whitespace().count() > 9 {
        return None;
    }
    const BAD: &[&str] = &[" wrong ", " incorrect ", " not correct ", " not right ", " bad answer ", " that's not it ", " vale ", " pole õige ", " ei ole õige ", " halb vastus ", " valesti "];
    const GOOD: &[&str] = &[" good job ", " well done ", " very good ", " correct ", " that's right ", " this is right ", " right answer ", " great answer ", " excellent ", " perfect ", " smarter ", " good answer ", " tubli ", " väga hea ", " õige ", " hästi tehtud ", " suurepärane ", " hea vastus ", " täpselt nii ", " super "];
    if BAD.iter().any(|w| t.contains(w)) {
        return Some(false);
    }
    // "correct the spelling ..." is a request, not a verdict
    if t.starts_with(" correct ") && t.split_whitespace().count() > 2 {
        return None;
    }
    if GOOD.iter().any(|w| t.contains(w)) {
        return Some(true);
    }
    None
}

fn app(rest: &str) -> Option<&'static str> {
    let mut r = rest.trim();
    for p in ["the ", "app ", "rakendus "] {
        r = r.strip_prefix(p).unwrap_or(r);
    }
    for p in [" app", " rakendus", " program", " programm"] {
        r = r.strip_suffix(p).unwrap_or(r);
    }
    APPS.iter().find(|(_, names)| names.contains(&r)).map(|(id, _)| *id)
}

fn calc_expr(s: &str) -> Option<String> {
    let mut e = String::from(" ") + s + " ";
    for (w, op) in [(" times ", "*"), (" korda ", "*"), (" multiplied by ", "*"), (" plus ", "+"), (" pluss ", "+"), (" minus ", "-"), (" miinus ", "-"), (" divided by ", "/"), (" jagatud ", "/"), (" jagada ", "/")] {
        e = e.replace(w, op);
    }
    let e: String = e.trim().replace(['×', 'x'], "*").replace('÷', "/").replace(',', ".");
    let ok = !e.is_empty()
        && e.chars().all(|c| c.is_ascii_digit() || " .+-*/()%^".contains(c))
        && e.chars().any(|c| c.is_ascii_digit())
        && e.trim_start_matches('-').chars().any(|c| "+-*/%^".contains(c));
    if ok {
        Some(e.split_whitespace().collect::<Vec<_>>().join(""))
    } else {
        None
    }
}

/// The original text after the first occurrence of `lower_prefix`
/// (matched case-insensitively), keeping the original spelling.
fn after(orig: &str, lower_prefix: &str) -> Option<String> {
    let o = orig.to_lowercase();
    if o.len() != orig.len() {
        return None;
    }
    let i = o.find(lower_prefix)? + lower_prefix.len();
    orig.get(i..).map(|t| t.trim().to_string())
}

fn place_ok(p: &str) -> bool {
    let w: Vec<&str> = p.split_whitespace().collect();
    !w.is_empty() && w.len() <= 3 && p.chars().all(|c| c.is_alphabetic() || c == ' ' || c == '-')
}

pub fn reflex(q: &str) -> Option<Reflex> {
    let s = norm(q);
    let et = is_estonian(q);
    let r = |act| Some(Reflex { act, estonian: et });
    if s.is_empty() || s.len() > 200 {
        return None;
    }

    // open an app
    for v in ["open ", "launch ", "start ", "show ", "ava ", "käivita ", "näita "] {
        if let Some(rest) = s.strip_prefix(v) {
            if let Some(a) = app(rest) {
                return r(Act::OpenApp(a));
            }
        }
    }

    // open a web address: "ava err.ee", "open https://example.com/x"
    for v in ["open ", "go to ", "ava ", "mine "] {
        if let Some(rest) = s.strip_prefix(v) {
            let mut u = rest.trim();
            for p in ["the website ", "the page ", "website ", "page ", "veebileht ", "lehekülg ", "leht "] {
                u = u.strip_prefix(p).unwrap_or(u);
            }
            if let Some(url) = web_address(u) {
                return r(Act::OpenUrl(url));
            }
        }
    }

    // a verdict on the last answer
    if let Some(good) = verdict(&s).filter(|_| !q.contains('?')) {
        return r(Act::Rate(good));
    }

    // a note: the text keeps its original spelling and case
    for p in ["make a note:", "take a note:", "write a note:", "add a note:", "new note:", "note:", "make a note that", "note that", "tee märge:", "tee märkus:", "kirjuta märge:", "uus märge:", "märge:", "märkus:", "pane kirja:", "make a note", "take a note", "tee märge", "tee märkus"] {
        if s.starts_with(p) {
            let text = strip_polite(&after(q, p).unwrap_or_else(|| s[p.len()..].to_string()));
            let text = text.trim().trim_start_matches(':').trim().to_string();
            if text.chars().filter(|c| c.is_alphanumeric()).count() >= 2 {
                return r(Act::Note(text));
            }
        }
    }

    // arithmetic
    let mut e = s.as_str();
    for p in ["how much is ", "what is ", "what's ", "calculate ", "compute ", "kui palju on ", "mis on ", "arvuta ", "palju on "] {
        if let Some(rest) = e.strip_prefix(p) {
            e = rest;
            break;
        }
    }
    if let Some(x) = calc_expr(e) {
        return r(Act::Calc(x));
    }

    // time and date
    const TIME: [&str; 9] = ["what time is it", "what's the time", "what is the time", "time now", "mis kell on", "mis kell praegu on", "mis kell on praegu", "palju kell on", "kui palju kell on"];
    const DATE: [&str; 12] = ["what day is it", "what is the date", "what's the date", "what's today's date", "what is today's date", "what day is today", "today's date", "mis kuupäev on", "mis kuupäev täna on", "mis päev täna on", "mis päev on", "mis kuupäev on täna"];
    if TIME.contains(&s.as_str()) {
        return r(Act::Time);
    }
    if DATE.contains(&s.as_str()) {
        return r(Act::Date);
    }

    // weather
    if let Some(w) = weather(&s, q) {
        return r(w);
    }

    // this computer
    let this = ["", " does this machine have", " does this computer have", " does this pc have", " is in this machine", " is in this computer", " do i have", " is this", " does it have"];
    let any = |heads: &[&str]| heads.iter().any(|h| this.iter().any(|t| s == alloc::format!("{}{}", h, t)));
    if any(&["what cpu", "which cpu", "what processor", "which processor", "what's the cpu", "what is the cpu"]) || ["mis protsessor mul on", "mis protsessor siin on", "mis protsessor see on", "milline protsessor mul on", "mis protsessor"].contains(&s.as_str()) {
        return r(Act::Cpu);
    }
    if any(&["how much ram", "how much memory", "how much ram is free", "how much memory is free"]) || ["kui palju mälu on", "kui palju mälu mul on", "palju mälu on", "kui palju mälu on vaba", "kui palju ram-i on"].contains(&s.as_str()) {
        return r(Act::Ram);
    }
    if ["cpu temperature", "what is the cpu temperature", "what's the cpu temperature", "how hot is the cpu", "how warm is the cpu", "protsessori temperatuur", "kui kuum on protsessor", "kui soe on protsessor"].contains(&s.as_str()) {
        return r(Act::Temp);
    }
    if ["what is my ip", "what's my ip", "what is my ip address", "what's my ip address", "ip address", "my ip", "what is the ip address", "mis on minu ip", "mis on mu ip", "mis on minu ip aadress", "ip aadress"].contains(&s.as_str()) {
        return r(Act::Ip);
    }
    None
}

fn strip_polite(t: &str) -> String {
    let mut t = t.trim().to_string();
    for p in [" please", " palun"] {
        if t.to_lowercase().ends_with(p) {
            t.truncate(t.len() - p.len());
        }
    }
    t
}

fn weather(s: &str, orig: &str) -> Option<Act> {
    let tomorrow = s.contains("tomorrow") || s.contains("homme");
    // English: "...weather (like) (today|tomorrow) in X (today|now|tomorrow)"
    for h in ["what's the weather like", "what is the weather like", "how is the weather", "how's the weather", "what's the weather", "what is the weather", "weather forecast", "weather"] {
        if let Some(rest) = s.strip_prefix(h) {
            let mut rest = rest.trim();
            for p in ["today", "tomorrow", "now", "like"] {
                rest = rest.strip_prefix(p).unwrap_or(rest).trim();
            }
            if rest.is_empty() {
                return Some(Act::Weather { place: String::new(), tomorrow });
            }
            let rest = rest.strip_prefix("in ").or_else(|| rest.strip_prefix("for ")).or_else(|| rest.strip_prefix("at "))?;
            let mut place = rest.trim();
            for p in [" today", " tomorrow", " now", " right now"] {
                place = place.strip_suffix(p).unwrap_or(place);
            }
            return if place_ok(place) { Some(Act::Weather { place: cased(orig, place), tomorrow }) } else { None };
        }
    }
    // Estonian: "mis ilm on (täna|homme|praegu) Tartus", "milline ilm on Tartus", "ilm Tartus"
    for h in ["mis ilm on", "milline ilm on", "missugune ilm on", "kuidas ilm on", "mis ilm tuleb", "milline ilm tuleb", "ilm"] {
        if let Some(rest) = s.strip_prefix(h) {
            let mut rest = rest.trim();
            for p in ["täna", "homme", "praegu", "õues"] {
                rest = rest.strip_prefix(p).unwrap_or(rest).trim();
            }
            for p in [" täna", " homme", " praegu"] {
                rest = rest.strip_suffix(p).unwrap_or(rest).trim();
            }
            if rest.is_empty() {
                return Some(Act::Weather { place: String::new(), tomorrow });
            }
            return if place_ok(rest) { Some(Act::Weather { place: cased(orig, rest), tomorrow }) } else { None };
        }
    }
    None
}

/// `lower` as it is written in `orig` (keeps "Tartu", not "tartu").
fn cased(orig: &str, lower: &str) -> String {
    let o = orig.to_lowercase();
    match o.find(lower) {
        Some(i) if orig.is_char_boundary(i) && orig.is_char_boundary(i + lower.len()) && o.len() == orig.len() => orig[i..i + lower.len()].to_string(),
        _ => {
            let mut c = lower.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        }
    }
}

/// "I live in Tartu" / "elan Tartus" -> "Tartu" / "Tartus" (the weather
/// lookup handles Estonian case endings).
pub fn home_place(fact: &str) -> Option<String> {
    let l = fact.to_lowercase();
    for p in ["i live in ", "lives in ", "i'm from ", "i am from ", "elan ", "elab ", "elame ", "olen pärit "] {
        if let Some(i) = l.find(p) {
            let rest = fact.get(i + p.len()..)?;
            let w: String = rest.split(|c: char| !(c.is_alphabetic() || c == '-')).next()?.to_string();
            if w.chars().count() >= 3 && w.chars().next()?.is_uppercase() {
                return Some(w);
            }
        }
    }
    None
}

/// The user asks about earlier conversations.
pub fn wants_recall(q: &str) -> bool {
    let l = q.to_lowercase();
    ["earlier", "yesterday", "last time", "before", "remember when", "do you remember", "did i ask", "did i say", "we talked", "eile", "varem", "eelmine kord", "mäletad", "kas sa mäletad", "küsisin", "rääkisime", "ütlesin"].iter().any(|w| l.contains(w))
}

/// A knowledge question about a named thing or a concept ("Mis sa oskad
/// Paide kohta öelda?", "who was Lydia Koidula", "mis on fotosüntees"):
/// returns the search words for an encyclopedia lookup. A small model does
/// not know what it does not know, so these are looked up before it answers
/// instead of relying on it to call web_search.
pub fn lookup_topic(q: &str) -> Option<String> {
    let l = q.trim().to_lowercase();
    if l.is_empty() || l.len() > 200 || wants_recall(q) {
        return None;
    }
    // about this machine, its apps, Juku itself, the user or the
    // conversation, or a fault to fix: not encyclopedic
    const LOCAL: &[&str] = &[
        "ai-os", "arvuti", "computer", "this machine", "protsessor", "cpu", "mälu", "memory", "ram", "disk", "ketas", "fail", "file", "kaust", "folder", "temperatuur", "temperature", "ilm", "weather", "kell", "time is it", "kuupäev", "date", "sinu nimi", "your name", "minu", "my ", "mind", "me ", "sa ise", "yourself", "märge", "note", "network",
        "juku", "sind ", "sinu", "sa oled", "oled sa", "are you", "you are", "made you", "your ", "learning center", "õppekeskus", "settings", "seaded", "seadistus", "wifi", "wi-fi",
        "ei tööta", "ei käi", "katki", "not working", "doesn't work", "does not work", "broken", "won't", " error", " viga",
    ];
    if LOCAL.iter().any(|w| l.contains(w)) {
        return None;
    }
    let words: Vec<&str> = q.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '\'')).filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > 14 || words.iter().any(|w| w.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    // a name: a capitalised word that does not start a sentence
    let named = q.split(['.', '!', '?']).any(|sentence| {
        sentence.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '\'')).filter(|w| !w.is_empty()).skip(1).any(|w| w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) && w.chars().count() > 1 && !["I", "AI", "OK"].contains(&w))
    });
    const ASK: [&str; 26] = [
        "mis on ", "kes on ", "kes oli ", "kus asub ", "kus on ", "millal ", "what is ", "what was ", "who is ", "who was ", "where is ", "when did ", "when was ", "tell me about ", "räägi ", "mida tead ", "mida sa tead ", "mis sa tead ", "mis sa oskad ", "what do you know ", "kohta", " about ", "explain ", "selgita ", "what are ", "mis olid ",
    ];
    let asks = ASK.iter().any(|p| l.starts_with(p) || (p.starts_with(' ') || *p == "kohta") && l.contains(p.trim_end()));
    if !(asks || named && q.trim_end().ends_with('?')) {
        return None;
    }
    const STOP: [&str; 64] = [
        "mis", "on", "kes", "oli", "kus", "asub", "millal", "what", "is", "was", "who", "where", "when", "did", "tell", "me", "about", "räägi", "mulle", "mida", "tead", "sa", "sina", "oskad", "öelda", "kohta", "you", "know", "do", "the", "a", "an", "of", "palun", "please", "explain", "selgita", "are", "olid", "ja", "and", "lühidalt", "briefly", "midagi", "something", "can", "kas", "mind", "sellest", "see", "seda", "it", "how", "kuidas", "miks", "why", "in", "eesti", "keeles", "say", "rohkem", "more", "veidi", "natuke",
    ];
    let keep: Vec<&str> = words.iter().copied().filter(|w| !STOP.contains(&w.to_lowercase().as_str())).collect();
    if keep.is_empty() || keep.len() > 6 {
        return None;
    }
    Some(keep.join(" "))
}
