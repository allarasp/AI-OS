//! Juhans on this machine (phase C): the registry is `aios_engine::juhan`
//! (built in), the routing happens in `local::chat`, and each request's
//! Juhan is in its episode. This shows them with what their requests cost.
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub fn describe() -> Vec<String> {
    let st = super::episodes::stats();
    let mut out = alloc::vec![String::from("Juku's specialist profiles: each request goes to one by its keywords; its role is added to Juku's instructions")];
    for j in aios_engine::juhan::builtin() {
        let eps: Vec<&super::episodes::Episode> = st.recent.iter().filter(|e| e.juhan == j.id && e.tier.starts_with("model")).collect();
        let n = eps.len();
        let usage = if n == 0 {
            String::from("no requests yet")
        } else {
            let ok = eps.iter().filter(|e| e.ok()).count();
            let good = eps.iter().filter(|e| e.outcome == "good").count();
            let bad = eps.iter().filter(|e| e.outcome == "bad").count();
            let secs = eps.iter().map(|e| e.ms).sum::<u64>() / n as u64 / 1000;
            let mj: u64 = eps.iter().filter_map(|e| e.mj).sum();
            let measured = eps.iter().filter(|e| e.mj.is_some()).count().max(1) as u64;
            format!("{} request{}, {} answered, rated {} good / {} bad, {} s and {} each", n, if n == 1 { "" } else { "s" }, ok, good, bad, secs, super::episodes::wh(mj / measured))
        };
        let kw = if j.keywords.is_empty() { String::from("everything else") } else { format!("{} keywords, e.g. {}", j.keywords.len(), j.keywords.iter().take(4).cloned().collect::<Vec<_>>().join(", ")) };
        let archived = if j.status == "archived" { " [archived: it did not beat General on its test set]" } else { "" };
        out.push(format!("{} ({}){}: {}; {}", j.name, j.id, archived, kw, usage));
    }
    out.push("'set ai_juhans=off' answers everything as General".into());
    out
}
