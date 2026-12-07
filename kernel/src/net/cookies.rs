//! The browser's cookie jar (the essentials of RFC 6265): cookies are
//! stored per domain and path, sent back only to matching hosts (and only
//! over HTTPS when marked Secure), and those with an expiry date are kept
//! on disk in /aios/browser/cookies.tsv. Session cookies live until reboot.

use super::web::Url;
use crate::sys::sync::IrqLock;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const PATH: &str = "/aios/browser/cookies.tsv";
const MAX: usize = 3000;

#[derive(Clone, Debug, PartialEq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// lower case, no leading dot
    pub domain: String,
    /// set without a Domain attribute: only for exactly this host
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    /// unix seconds; None = session cookie
    pub expires: Option<u64>,
    /// HttpOnly: never shown to scripts (document.cookie)
    pub http_only: bool,
}

static JAR: IrqLock<Option<Vec<Cookie>>> = IrqLock::new(None);

fn vol() -> usize {
    crate::ai::knowledge::data_vol()
}

fn with<R>(f: impl FnOnce(&mut Vec<Cookie>) -> R) -> R {
    let mut g = JAR.lock();
    if g.is_none() {
        let t = crate::fs::read(vol(), PATH).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        *g = Some(parse_file(&t, crate::time::wall_now()));
    }
    f(g.as_mut().unwrap())
}

fn parse_file(t: &str, now: u64) -> Vec<Cookie> {
    t.lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('\t').collect();
            if p.len() < 7 {
                return None;
            }
            let expires = p[5].parse::<u64>().ok()?;
            if expires <= now {
                return None;
            }
            Some(Cookie { domain: p[0].into(), host_only: p[1] == "1", path: p[2].into(), secure: p[3] == "1", name: p[4].into(), expires: Some(expires), value: p[6].into(), http_only: p.get(7) == Some(&"1") })
        })
        .collect()
}

fn file_text(jar: &[Cookie], now: u64) -> String {
    let mut s = String::new();
    for c in jar.iter().filter(|c| c.expires.map(|e| e > now).unwrap_or(false)) {
        s.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", c.domain, c.host_only as u8, c.path, c.secure as u8, c.name, c.expires.unwrap(), c.value, c.http_only as u8));
    }
    s
}

fn save(jar: &[Cookie]) {
    let t = file_text(jar, crate::time::wall_now());
    let _ = crate::ai::knowledge::write_file(vol(), PATH, t.as_bytes());
}

/// The request path without the query.
fn req_path(url: &Url) -> &str {
    url.path.split('?').next().unwrap_or("/")
}

fn domain_match(host: &str, c: &Cookie) -> bool {
    host == c.domain || (!c.host_only && host.len() > c.domain.len() && host.ends_with(&c.domain) && host.as_bytes()[host.len() - c.domain.len() - 1] == b'.')
}

fn path_match(path: &str, cp: &str) -> bool {
    path == cp || (path.starts_with(cp) && (cp.ends_with('/') || path.as_bytes().get(cp.len()) == Some(&b'/')))
}

/// Parse one Set-Cookie header received from `url` at time `now`.
/// Returns the cookie and whether it deletes (expires) an existing one.
pub fn parse_set_cookie(url: &Url, h: &str, now: u64) -> Option<Cookie> {
    let mut parts = h.split(';');
    let (name, value) = parts.next()?.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let host = url.host.to_ascii_lowercase();
    let mut c = Cookie { name: name.into(), value: value.trim().trim_matches('"').into(), domain: host.clone(), host_only: true, path: String::new(), secure: false, expires: None, http_only: false };
    let mut max_age: Option<i64> = None;
    for a in parts {
        let (k, v) = a.split_once('=').map(|(k, v)| (k.trim(), v.trim())).unwrap_or((a.trim(), ""));
        match k.to_ascii_lowercase().as_str() {
            "domain" => {
                let d = v.trim_start_matches('.').to_ascii_lowercase();
                if d.is_empty() {
                    continue;
                }
                // a site may only set cookies for itself or a parent domain,
                // and never for a bare top-level domain like "ee"
                if !d.contains('.') || !(host == d || host.ends_with(&format!(".{}", d))) {
                    return None;
                }
                c.domain = d;
                c.host_only = false;
            }
            "path" if v.starts_with('/') => c.path = v.into(),
            "secure" => c.secure = true,
            "httponly" => c.http_only = true,
            "max-age" => max_age = v.parse().ok(),
            "expires" => {
                if c.expires.is_none() {
                    c.expires = parse_date(v);
                }
            }
            _ => {}
        }
    }
    if let Some(m) = max_age {
        c.expires = Some(if m <= 0 { 0 } else { now + m as u64 });
    }
    if c.path.is_empty() {
        // default path: the request path's directory
        let p = req_path(url);
        c.path = match p.rfind('/') {
            Some(0) | None => "/".into(),
            Some(i) => p[..i].into(),
        };
    }
    if c.secure && !url.https {
        return None;
    }
    Some(c)
}

/// "Wed, 21 Oct 2026 07:28:00 GMT" (also with dashes or a 2-digit year).
pub fn parse_date(s: &str) -> Option<u64> {
    const MON: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let (mut day, mut mon, mut year, mut hms) = (None, None, None, None);
    for tok in s.split(|c: char| c == ' ' || c == '-' || c == ',').filter(|t| !t.is_empty()) {
        let lt = tok.to_ascii_lowercase();
        if hms.is_none() && tok.contains(':') {
            let v: Vec<u32> = tok.split(':').filter_map(|x| x.parse().ok()).collect();
            if v.len() == 3 {
                hms = Some((v[0], v[1], v[2]));
            }
        } else if mon.is_none() && lt.len() >= 3 && MON.contains(&&lt[..3]) {
            mon = MON.iter().position(|m| *m == &lt[..3]).map(|i| i as u32 + 1);
        } else if let Ok(n) = tok.parse::<u32>() {
            if day.is_none() && tok.len() <= 2 && (1..=31).contains(&n) {
                day = Some(n);
            } else if year.is_none() {
                year = Some(if n < 70 { 2000 + n } else if n < 100 { 1900 + n } else { n });
            }
        }
    }
    let (h, m, sec) = hms.unwrap_or((0, 0, 0));
    Some(crate::time::unix_from(year? as i64, mon?, day?, h, m, sec))
}

/// Store the cookies a response from `url` set.
pub fn store(url: &Url, headers: &[(String, String)]) {
    let now = crate::time::wall_now();
    let new: Vec<Cookie> = headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).filter_map(|(_, v)| parse_set_cookie(url, v, now)).collect();
    if new.is_empty() {
        return;
    }
    with(|jar| {
        let mut persist = false;
        for c in new {
            persist |= c.expires.is_some();
            jar.retain(|o| !(o.name == c.name && o.domain == c.domain && o.path == c.path));
            if c.expires.map(|e| e > now).unwrap_or(true) {
                jar.push(c);
            }
        }
        if jar.len() > MAX {
            let n = jar.len() - MAX;
            jar.drain(..n);
        }
        if persist {
            save(jar);
        }
    });
}

/// document.cookie: the cookies for `url` that scripts may see.
pub fn script_cookies(url: &Url) -> String {
    let host = url.host.to_ascii_lowercase();
    let path = req_path(url).to_string();
    let now = crate::time::wall_now();
    with(|jar| {
        let mut m: Vec<&Cookie> = jar.iter().filter(|c| !c.http_only && domain_match(&host, c) && path_match(&path, &c.path) && (url.https || !c.secure) && c.expires.map(|e| e > now).unwrap_or(true)).collect();
        m.sort_by(|a, b| b.path.len().cmp(&a.path.len()));
        m.iter().map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; ")
    })
}

/// document.cookie = "...": scripts cannot set or replace HttpOnly cookies.
pub fn store_script(url: &Url, set: &str) {
    let now = crate::time::wall_now();
    let Some(c) = parse_set_cookie(url, set, now) else { return };
    if c.http_only {
        return;
    }
    let blocked = with(|jar| jar.iter().any(|o| o.http_only && o.name == c.name && o.domain == c.domain && o.path == c.path));
    if !blocked {
        store(url, &[(String::from("set-cookie"), String::from(set))]);
    }
}

/// The Cookie header to send to `url`, if any.
pub fn header_for(url: &Url) -> Option<String> {
    let host = url.host.to_ascii_lowercase();
    let path = req_path(url).to_string();
    let now = crate::time::wall_now();
    with(|jar| {
        let mut m: Vec<&Cookie> = jar.iter().filter(|c| domain_match(&host, c) && path_match(&path, &c.path) && (url.https || !c.secure) && c.expires.map(|e| e > now).unwrap_or(true)).collect();
        // longer paths first, as browsers do
        m.sort_by(|a, b| b.path.len().cmp(&a.path.len()));
        if m.is_empty() {
            None
        } else {
            Some(m.iter().map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; "))
        }
    })
}

/// (number of cookies, sites) for the cookie page.
pub fn summary() -> Vec<(String, usize)> {
    with(|jar| {
        let mut v: Vec<(String, usize)> = Vec::new();
        for c in jar.iter() {
            match v.iter_mut().find(|(d, _)| *d == c.domain) {
                Some(e) => e.1 += 1,
                None => v.push((c.domain.clone(), 1)),
            }
        }
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v
    })
}

/// Forget every cookie of `domain` (and its subdomains), or all when None.
pub fn clear(domain: Option<&str>) {
    with(|jar| {
        match domain {
            Some(d) => jar.retain(|c| !(c.domain == d || c.domain.ends_with(&format!(".{}", d)))),
            None => jar.clear(),
        }
        save(jar);
    });
}

/// Self-test for the boot test suite (`test cookies`).
pub fn selftest() -> Result<(), String> {
    let u = Url::parse("https://www.example.ee/login/form?x=1").unwrap();
    let now = 1_800_000_000;
    let c = parse_set_cookie(&u, "sid=abc; Path=/; Secure; HttpOnly", now).ok_or("sid")?;
    if c.domain != "www.example.ee" || !c.host_only || c.path != "/" || !c.secure || c.expires.is_some() {
        return Err(format!("sid parsed as {:?}", c));
    }
    let d = parse_set_cookie(&u, "pref=et; Domain=.example.ee; Max-Age=3600", now).ok_or("pref")?;
    if d.domain != "example.ee" || d.host_only || d.expires != Some(now + 3600) || d.path != "/login" {
        return Err(format!("pref parsed as {:?}", d));
    }
    if parse_set_cookie(&u, "x=1; Domain=other.ee", now).is_some() || parse_set_cookie(&u, "x=1; Domain=ee", now).is_some() {
        return Err("accepted a cookie for a foreign domain".into());
    }
    if parse_date("Wed, 21 Oct 2026 07:28:00 GMT") != Some(crate::time::unix_from(2026, 10, 21, 7, 28, 0)) || parse_date("Sun, 06-Nov-94 08:49:37 GMT") != Some(crate::time::unix_from(1994, 11, 6, 8, 49, 37)) {
        return Err("date parsing".into());
    }
    if !domain_match("shop.example.ee", &d) || domain_match("badexample.ee", &d) || domain_match("shop.example.ee", &c) {
        return Err("domain matching".into());
    }
    if !path_match("/login/x", "/login") || path_match("/loginx", "/login") || !path_match("/a", "/") {
        return Err("path matching".into());
    }
    let text = file_text(&[c.clone(), d.clone()], now);
    let back = parse_file(&text, now);
    if back != [d] {
        return Err("only cookies with an expiry date should be saved".into());
    }
    Ok(())
}
