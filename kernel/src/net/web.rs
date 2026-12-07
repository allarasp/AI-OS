//! Fetching web pages: URLs, redirects, gzip, plain HTTP and HTTPS (with
//! the Mozilla root store).

use super::https::{self, Response, Trust};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    pub https: bool,
    pub host: String,
    pub port: u16,
    /// path + query, always starting with '/'
    pub path: String,
}

impl Url {
    pub fn parse(s: &str) -> Option<Url> {
        let s = s.trim();
        let (https, rest) = if let Some(r) = s.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = s.strip_prefix("http://") {
            (false, r)
        } else {
            return None;
        };
        let (hostport, path) = match rest.find(|c| c == '/' || c == '?' || c == '#') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let hostport = hostport.rsplit('@').next().unwrap_or(hostport);
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => (h, p.parse().ok()?),
            _ => (hostport, if https { 443 } else { 80 }),
        };
        if host.is_empty() {
            return None;
        }
        let path = path.split('#').next().unwrap_or("/");
        let path = if path.starts_with('?') { format!("/{}", path) } else if path.is_empty() { String::from("/") } else { String::from(path) };
        Some(Url { https, host: host.to_ascii_lowercase(), port, path })
    }

    pub fn to_string(&self) -> String {
        let default = if self.https { 443 } else { 80 };
        if self.port == default {
            format!("{}://{}{}", if self.https { "https" } else { "http" }, self.host, self.path)
        } else {
            format!("{}://{}:{}{}", if self.https { "https" } else { "http" }, self.host, self.port, self.path)
        }
    }

    /// Resolve a link found on this page.
    pub fn join(&self, href: &str) -> Option<Url> {
        let href = href.trim();
        if href.starts_with("http://") || href.starts_with("https://") {
            return Url::parse(href);
        }
        if let Some(r) = href.strip_prefix("//") {
            return Url::parse(&format!("{}://{}", if self.https { "https" } else { "http" }, r));
        }
        if href.starts_with('#') || href.is_empty() {
            return Some(self.clone());
        }
        let scheme_like = href.split(|c| c == '/' || c == '?').next().unwrap_or("").contains(':');
        if scheme_like {
            return None; // mailto:, javascript:, data: ...
        }
        let base = self.path.split(|c| c == '?' || c == '#').next().unwrap_or("/");
        let joined = if href.starts_with('/') {
            String::from(href)
        } else if href.starts_with('?') {
            format!("{}{}", base, href)
        } else {
            let dir = &base[..base.rfind('/').map(|i| i + 1).unwrap_or(1)];
            format!("{}{}", dir, href)
        };
        // normalise . and ..
        let (p, q) = match joined.find(|c| c == '?' || c == '#') {
            Some(i) => (&joined[..i], &joined[i..]),
            None => (joined.as_str(), ""),
        };
        let mut parts: Vec<&str> = Vec::new();
        for seg in p.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s),
            }
        }
        let mut path = String::from("/");
        path.push_str(&parts.join("/"));
        if p.ends_with('/') && !path.ends_with('/') {
            path.push('/');
        }
        path.push_str(q.split('#').next().unwrap_or(""));
        Some(Url { https: self.https, host: self.host.clone(), port: self.port, path })
    }
}

/// Percent-encode a form/query value.
pub fn encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{:02X}", b)),
        }
    }
    o
}

pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                if let Ok(v) = u8::from_str_radix(core::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    out.push(v);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub struct Page {
    pub url: Url,
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub secure: bool,
    /// response headers (lower-case names)
    pub headers: Vec<(String, String)>,
}

fn gunzip(d: &[u8]) -> Option<Vec<u8>> {
    if d.len() < 18 || d[0] != 0x1f || d[1] != 0x8b || d[2] != 8 {
        return None;
    }
    let flags = d[3];
    let mut i = 10;
    if flags & 4 != 0 {
        let xl = u16::from_le_bytes([d[i], d[i + 1]]) as usize;
        i += 2 + xl;
    }
    for bit in [8u8, 16] {
        if flags & bit != 0 {
            while i < d.len() && d[i] != 0 {
                i += 1;
            }
            i += 1;
        }
    }
    if flags & 2 != 0 {
        i += 2;
    }
    miniz_oxide::inflate::decompress_to_vec_with_limit(d.get(i..)?, 64 << 20).ok()
}

/// Inflate a gzip or zlib/deflate body if the server compressed it.
pub fn decode_body(r: &Response) -> Vec<u8> {
    match r.header("content-encoding").map(|v| v.to_ascii_lowercase()) {
        Some(e) if e.contains("gzip") => gunzip(&r.body).unwrap_or_else(|| r.body.clone()),
        Some(e) if e.contains("deflate") => miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&r.body, 64 << 20)
            .or_else(|_| miniz_oxide::inflate::decompress_to_vec_with_limit(&r.body, 64 << 20))
            .unwrap_or_else(|_| r.body.clone()),
        _ => r.body.clone(),
    }
}

/// GET a URL, following up to 8 redirects.
pub async fn get(url: &Url) -> Result<Page, String> {
    fetch(url, None).await
}

/// GET, or POST a form body (`application/x-www-form-urlencoded`), with
/// the cookie jar: cookies matching each request are sent and every
/// response's Set-Cookie headers are stored. A POST answered with a
/// 301/302/303 redirect continues as a GET, as browsers do.
pub async fn fetch(url: &Url, post: Option<String>) -> Result<Page, String> {
    fetch_with(url, post, "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5").await
}

/// GET with a custom Accept header (stylesheets, scripts).
pub async fn fetch_with_accept(url: &Url, accept: &str) -> Result<Page, String> {
    fetch_with(url, None, accept).await
}

/// GET an image. Asks for formats the browser decodes (no WebP/AVIF), so
/// CDNs that negotiate send JPEG or PNG.
pub async fn fetch_image(url: &Url) -> Result<Page, String> {
    fetch_with(url, None, "image/jpeg,image/png,image/gif;q=0.9,*/*;q=0.1").await
}

/// A script's request (fetch / XMLHttpRequest): any method, its own
/// headers and body, with cookies and redirects (303 and POST 301/302
/// become GET, 307/308 keep the method and body).
pub async fn request(url: &Url, method: &str, headers: &[(String, String)], body: &[u8]) -> Result<Page, String> {
    let mut url = url.clone();
    let mut method = method.to_ascii_uppercase();
    let mut body = body.to_vec();
    for _ in 0..8 {
        let cookie = super::cookies::header_for(&url);
        let mut hdrs: Vec<(&str, &str)> = Vec::new();
        let has = |k: &str| headers.iter().any(|(h, _)| h.eq_ignore_ascii_case(k));
        if !has("accept") {
            hdrs.push(("Accept", "*/*"));
        }
        hdrs.push(("Accept-Encoding", "gzip, deflate"));
        if !has("accept-language") {
            hdrs.push(("Accept-Language", "et,en;q=0.8"));
        }
        for (k, v) in headers {
            // the browser owns these
            if matches!(k.to_ascii_lowercase().as_str(), "host" | "cookie" | "content-length" | "accept-encoding" | "connection" | "transfer-encoding") {
                continue;
            }
            hdrs.push((k.as_str(), v.as_str()));
        }
        if let Some(c) = &cookie {
            hdrs.push(("Cookie", c));
        }
        let r = if url.https {
            https::request_with(Trust::Web, &method, &url.host, url.port, &url.path, &hdrs, &body, |_| {}).await?
        } else {
            https::request_plain(&method, &url.host, url.port, &url.path, &hdrs, &body, |_| {}).await?
        };
        super::cookies::store(&url, &r.headers);
        if matches!(r.status, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc) = r.header("location") {
                url = url.join(loc).ok_or_else(|| format!("cannot follow redirect to {}", loc))?;
                if r.status == 303 || (method == "POST" && matches!(r.status, 301 | 302)) {
                    method = String::from("GET");
                    body.clear();
                }
                continue;
            }
        }
        let ct = r.header("content-type").unwrap_or("").to_string();
        let data = decode_body(&r);
        let headers = r.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("set-cookie")).map(|(k, v)| (k.to_ascii_lowercase(), v.clone())).collect();
        return Ok(Page { secure: url.https, url, status: r.status, content_type: ct, body: data, headers });
    }
    Err(String::from("too many redirects"))
}

async fn fetch_with(url: &Url, post: Option<String>, accept: &str) -> Result<Page, String> {
    let mut url = url.clone();
    let mut post = post;
    for _ in 0..8 {
        let cookie = super::cookies::header_for(&url);
        let origin = format!("{}://{}", if url.https { "https" } else { "http" }, url.host);
        let mut hdrs: Vec<(&str, &str)> = alloc::vec![("Accept", accept), ("Accept-Encoding", "gzip, deflate"), ("Accept-Language", "et,en;q=0.8")];
        if let Some(c) = &cookie {
            hdrs.push(("Cookie", c));
        }
        let (method, body): (&str, &[u8]) = match &post {
            Some(b) => {
                hdrs.push(("Content-Type", "application/x-www-form-urlencoded"));
                hdrs.push(("Origin", &origin));
                ("POST", b.as_bytes())
            }
            None => ("GET", &[]),
        };
        let r = if url.https {
            https::request_with(Trust::Web, method, &url.host, url.port, &url.path, &hdrs, body, |_| {}).await?
        } else {
            https::request_plain(method, &url.host, url.port, &url.path, &hdrs, body, |_| {}).await?
        };
        super::cookies::store(&url, &r.headers);
        if matches!(r.status, 301 | 302 | 303 | 307 | 308) {
            let loc = r.header("location").ok_or("redirect without a location")?;
            url = url.join(loc).ok_or_else(|| format!("cannot follow redirect to {}", loc))?;
            if !matches!(r.status, 307 | 308) {
                post = None;
            }
            continue;
        }
        let ct = r.header("content-type").unwrap_or("").to_string();
        let body = decode_body(&r);
        let headers = r.headers.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.clone())).collect();
        return Ok(Page { secure: url.https, url, status: r.status, content_type: ct, body, headers });
    }
    Err(String::from("too many redirects"))
}
