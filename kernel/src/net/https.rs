//! HTTPS client: TLS 1.3 (embedded-tls) over our TCP stack, with pinned
//! root certificates and full chain + hostname verification, plus a small
//! HTTP/1.1 implementation (Content-Length and chunked bodies).

use super::tcp::TcpStream;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use embedded_tls::pki::CertVerifier;
use embedded_tls::{Aes128GcmSha256, Certificate, CertificateRef, CertificateVerifyRef, CryptoProvider, TlsConfig, TlsConnection, TlsContext, TlsError, TlsVerifier};

/// Trust anchors. api.anthropic.com chains to GTS Root R4 (Google Trust
/// Services, ECDSA P-384); ISRG Root X2 (Let's Encrypt ECDSA) is kept as a
/// second anchor. Both expire in 2036+.
static ROOTS: &[(&str, &[u8])] = &[
    ("GTS Root R4", include_bytes!("../../certs/gts_root_r4.der")),
    ("ISRG Root X2", include_bytes!("../../certs/isrg_root_x2.der")),
];

pub struct WallClock;
impl embedded_tls::TlsClock for WallClock {
    fn now() -> Option<u64> {
        let t = crate::time::wall_now();
        if t > 1_700_000_000 {
            Some(t)
        } else {
            None
        }
    }
}

// ----------------------------------------------------------------- DER walk

/// Read one TLV; returns (tag, content, rest).
fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *b.first()?;
    let l0 = *b.get(1)? as usize;
    let (len, hdr) = if l0 < 0x80 {
        (l0, 2)
    } else {
        let n = l0 & 0x7f;
        if n == 0 || n > 3 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | *b.get(2 + i)? as usize;
        }
        (len, 2 + n)
    };
    let body = b.get(hdr..hdr + len)?;
    Some((tag, body, &b[hdr + len..]))
}

/// (issuer, subject) raw Name encodings of an X.509 certificate.
fn names(cert: &[u8]) -> Option<(&[u8], &[u8])> {
    let (_, certseq, _) = tlv(cert)?;
    let (_, tbs, _) = tlv(certseq)?;
    let mut r = tbs;
    let (tag, _, rest) = tlv(r)?;
    if tag == 0xa0 {
        r = rest; // explicit version
    }
    let (_, _, r) = tlv(r)?; // serial
    let (_, _, r) = tlv(r)?; // signature algorithm
    let issuer_start = r;
    let (_, _, r2) = tlv(r)?;
    let issuer = &issuer_start[..issuer_start.len() - r2.len()];
    let (_, _, r3) = tlv(r2)?; // validity
    let (_, _, r4) = tlv(r3)?;
    let subject = &r3[..r3.len() - r4.len()];
    Some((issuer, subject))
}

/// Mozilla's root store (tools/update_roots.py): [u16 name][name][u16 len][DER]...
static WEB_ROOTS: &[u8] = include_bytes!("../../certs/roots.bin");

/// Which certificate authorities a connection trusts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// only the two roots that serve api.anthropic.com (the API key never
    /// depends on the rest of the web PKI)
    Pinned,
    /// the full Mozilla root store, for browsing
    Web,
}

fn web_roots() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    let mut i = 0usize;
    core::iter::from_fn(move || {
        let b = WEB_ROOTS;
        if i + 2 > b.len() {
            return None;
        }
        let nl = u16::from_le_bytes([b[i], b[i + 1]]) as usize;
        let name = core::str::from_utf8(b.get(i + 2..i + 2 + nl)?).unwrap_or("?");
        let j = i + 2 + nl;
        let dl = u16::from_le_bytes([*b.get(j)?, *b.get(j + 1)?]) as usize;
        let der = b.get(j + 2..j + 2 + dl)?;
        i = j + 2 + dl;
        Some((name, der))
    })
}

/// All dNSName entries of a certificate's subjectAltName.
fn san_names(cert: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let Some((_, certseq, _)) = tlv(cert) else { return out };
    let Some((_, tbs, _)) = tlv(certseq) else { return out };
    let mut r = tbs;
    while let Some((tag, body, rest)) = tlv(r) {
        if tag == 0xa3 {
            // [3] extensions: SEQUENCE OF Extension
            let Some((_, exts, _)) = tlv(body) else { break };
            let mut e = exts;
            while let Some((_, ext, more)) = tlv(e) {
                if let Some((0x06, oid, after)) = tlv(ext) {
                    if oid == [0x55, 0x1d, 0x11] {
                        let mut v = after;
                        if let Some((0x01, _, a2)) = tlv(v) {
                            v = a2; // critical flag
                        }
                        if let Some((0x04, octets, _)) = tlv(v) {
                            if let Some((_, names, _)) = tlv(octets) {
                                let mut g = names;
                                while let Some((t, val, gr)) = tlv(g) {
                                    if t == 0x82 {
                                        if let Ok(n) = core::str::from_utf8(val) {
                                            out.push(String::from(n));
                                        }
                                    }
                                    g = gr;
                                }
                            }
                        }
                    }
                }
                e = more;
            }
        }
        r = rest;
    }
    out
}

/// RFC 6125: exact match, or "*." covering exactly one leftmost label.
fn host_matches(pattern: &str, host: &str) -> bool {
    let (p, h) = (pattern.to_ascii_lowercase(), host.to_ascii_lowercase());
    if let Some(rest) = p.strip_prefix("*.") {
        match h.split_once('.') {
            Some((label, hrest)) => !label.is_empty() && hrest == rest && rest.contains('.'),
            None => false,
        }
    } else {
        p == h
    }
}

pub struct ChainVerifier {
    host: String,
    trust: Trust,
    inner: Option<CertVerifier<'static, Aes128GcmSha256, WallClock, 8192>>,
    pub anchor: &'static str,
}

impl ChainVerifier {
    pub fn new(trust: Trust) -> Self {
        ChainVerifier { host: String::new(), trust, inner: None, anchor: "" }
    }
}

impl TlsVerifier<Aes128GcmSha256> for ChainVerifier {
    fn set_hostname_verification(&mut self, hostname: &str) -> Result<(), TlsError> {
        self.host = String::from(hostname);
        Ok(())
    }

    fn verify_certificate(&mut self, transcript: &<Aes128GcmSha256 as embedded_tls::TlsCipherSuite>::Hash, mut cert: CertificateRef) -> Result<(), TlsError> {
        fn x509<'a>(e: &embedded_tls::CertificateEntryRef<'a>) -> Option<&'a [u8]> {
            match e {
                embedded_tls::CertificateEntryRef::X509(c) => Some(c),
                _ => None,
            }
        }
        // hostname: checked here against every SAN (embedded-tls keeps only
        // the first three, which is not enough for large sites)
        let leaf = cert.entries.first().and_then(x509).ok_or(TlsError::InvalidCertificate)?;
        let sans = san_names(leaf);
        let Some(matched) = sans.iter().find(|n| host_matches(n, &self.host)) else {
            crate::warn!("tls: {} is not among the certificate's {} names", self.host, sans.len());
            return Err(TlsError::InvalidCertificate);
        };
        // embedded-tls verifies the chain and validity; give it a name its
        // own (truncated) SAN list is sure to contain
        let first = sans.first().cloned().unwrap_or_default();
        let inner_host = if let Some(rest) = first.strip_prefix("*.") { format!("aios.{}", rest) } else { first };
        let _ = matched;
        // the first certificate in the chain issued by a trusted root
        let pinned = ROOTS.iter().copied();
        let candidates: Vec<(&'static str, &'static [u8])> = if self.trust == Trust::Pinned { pinned.collect() } else { web_roots().collect() };
        let mut found: Option<(usize, &'static str, &'static [u8])> = None;
        'outer: for (j, e) in cert.entries.iter().enumerate() {
            let Some(c) = x509(e) else { continue };
            let Some((issuer, _)) = names(c) else { continue };
            for &(name, der) in &candidates {
                if names(der).map(|(_, subj)| subj == issuer).unwrap_or(false) {
                    found = Some((j, name, der));
                    break 'outer;
                }
            }
        }
        if let Some((j, name, der)) = found {
            cert.entries.truncate(j + 1);
            let mut v = CertVerifier::new(Certificate::X509(der));
            v.set_hostname_verification(&inner_host)?;
            match v.verify_certificate(transcript, cert) {
                Ok(()) => {
                    self.inner = Some(v);
                    self.anchor = name;
                    return Ok(());
                }
                Err(e) => {
                    crate::warn!("tls: {}: chain to {} failed: {:?}", self.host, name, e);
                    return Err(TlsError::InvalidCertificate);
                }
            }
        }
        cert.entries.clear();
        crate::warn!("tls: {}: no trusted chain ({})", self.host, if self.trust == Trust::Pinned { "pinned roots" } else { "Mozilla roots" });
        Err(TlsError::InvalidCertificate)
    }

    fn verify_signature(&mut self, verify: CertificateVerifyRef) -> Result<(), TlsError> {
        self.inner.as_mut().ok_or(TlsError::InvalidCertificate)?.verify_signature(verify)
    }
}

pub struct Provider {
    rng: crate::sys::rng::HwRng,
    verifier: ChainVerifier,
}

impl CryptoProvider for Provider {
    type CipherSuite = Aes128GcmSha256;
    type Signature = p256::ecdsa::DerSignature;
    fn rng(&mut self) -> impl embedded_tls::CryptoRngCore {
        &mut self.rng
    }
    fn verifier(&mut self) -> Result<&mut impl TlsVerifier<Aes128GcmSha256>, TlsError> {
        Ok(&mut self.verifier)
    }
}

// ----------------------------------------------------------------- HTTP

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(h, _)| h.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

fn tls_err(e: TlsError) -> String {
    match e {
        TlsError::InvalidCertificate => String::from("TLS: server certificate failed verification (check the system clock)"),
        e => format!("TLS: {:?}", e),
    }
}

/// HTTPS request to the Claude API (pinned roots); `on_chunk` sees body
/// bytes as they arrive.
pub async fn request(method: &str, host: &str, path: &str, headers: &[(&str, &str)], body: &[u8], on_chunk: impl FnMut(&[u8])) -> Result<Response, String> {
    request_with(Trust::Pinned, method, host, 443, path, headers, body, on_chunk).await
}

/// HTTPS request with a chosen trust store and port.
#[allow(clippy::too_many_arguments)]
pub async fn request_with(trust: Trust, method: &str, host: &str, port: u16, path: &str, headers: &[(&str, &str)], body: &[u8], on_chunk: impl FnMut(&[u8])) -> Result<Response, String> {
    let ip = super::resolve(host).await.map_err(|e| format!("{} ({})", e, host))?;
    let tcp = super::connect(ip, port).await.map_err(|e| format!("{} ({}:{})", e, ip, port))?;
    let mut rbuf = vec![0u8; 16_640].into_boxed_slice();
    let mut wbuf = vec![0u8; 16_640].into_boxed_slice();
    let mut tls: TlsConnection<'_, TcpStream, Aes128GcmSha256> = TlsConnection::new(tcp, &mut rbuf, &mut wbuf);
    let config = TlsConfig::new().with_server_name(host);
    let provider = Provider { rng: crate::sys::rng::HwRng, verifier: ChainVerifier::new(trust) };
    let t0 = crate::time::uptime_ms();
    tls.open(TlsContext::new(&config, provider)).await.map_err(tls_err)?;
    let t1 = crate::time::uptime_ms();
    let r = exchange(&mut tls, method, host, path, headers, body, on_chunk).await;
    let t2 = crate::time::uptime_ms();
    // the response is complete; the close_notify is a courtesy, so do not
    // wait long for it (some servers never acknowledge it)
    let _ = crate::sys::task::timeout(500, tls.close()).await;
    let t3 = crate::time::uptime_ms();
    if t3 - t0 > 3000 {
        crate::info!("https {}: handshake {} ms, exchange {} ms, close {} ms ({})", host, t1 - t0, t2 - t1, t3 - t2, r.as_ref().map(|x| x.body.len()).unwrap_or(0));
    }
    r
}

/// Plain HTTP. Only used for local test endpoints (never for real API keys
/// over the internet: callers restrict it to private addresses).
pub async fn request_plain(method: &str, host: &str, port: u16, path: &str, headers: &[(&str, &str)], body: &[u8], on_chunk: impl FnMut(&[u8])) -> Result<Response, String> {
    let ip = super::resolve(host).await.map_err(|e| format!("{} ({})", e, host))?;
    let mut tcp = super::connect(ip, port).await.map_err(|e| format!("{} ({}:{})", e, ip, port))?;
    exchange(&mut tcp, method, host, path, headers, body, on_chunk).await
}

async fn exchange<S>(s: &mut S, method: &str, host: &str, path: &str, headers: &[(&str, &str)], body: &[u8], mut on_chunk: impl FnMut(&[u8])) -> Result<Response, String>
where
    S: embedded_io_async::Read + embedded_io_async::Write,
    S::Error: core::fmt::Debug,
{
    let e = |x: S::Error| format!("I/O: {:?}", x);
    let mut req = format!("{} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: AI-OS/{}\r\nContent-Length: {}\r\nConnection: close\r\n", method, path, host, env!("CARGO_PKG_VERSION"), body.len());
    for (k, v) in headers {
        req.push_str(k);
        req.push_str(": ");
        req.push_str(v);
        req.push_str("\r\n");
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).await.map_err(e)?;
    s.write_all(body).await.map_err(e)?;
    s.flush().await.map_err(e)?;

    // --- headers
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = Box::new([0u8; 8192]);
    let hdr_end = loop {
        if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        let n = s.read(&mut buf[..]).await.map_err(e)?;
        if n == 0 {
            return Err(String::from("connection closed before response headers"));
        }
        raw.extend_from_slice(&buf[..n]);
        if raw.len() > 64 * 1024 {
            return Err(String::from("response headers too large"));
        }
    };
    let head = String::from_utf8_lossy(&raw[..hdr_end]).into_owned();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (String::from(k.trim()), String::from(v.trim()))).collect();
    let mut resp = Response { status, headers, body: Vec::new() };
    let rest: Vec<u8> = raw[hdr_end + 4..].to_vec();
    let chunked = resp.header("transfer-encoding").map(|v| v.to_ascii_lowercase().contains("chunked")).unwrap_or(false);
    let length: Option<usize> = resp.header("content-length").and_then(|v| v.parse().ok());

    if chunked {
        let mut pending = rest;
        loop {
            let Some(p) = pending.windows(2).position(|w| w == b"\r\n") else {
                let n = s.read(&mut buf[..]).await.map_err(e)?;
                if n == 0 {
                    break;
                }
                pending.extend_from_slice(&buf[..n]);
                continue;
            };
            let size_s = String::from_utf8_lossy(&pending[..p]).into_owned();
            let size = usize::from_str_radix(size_s.split(';').next().unwrap_or("").trim(), 16).map_err(|_| String::from("bad chunk size"))?;
            if size == 0 {
                break;
            }
            while pending.len() < p + 2 + size + 2 {
                let n = s.read(&mut buf[..]).await.map_err(e)?;
                if n == 0 {
                    return Err(String::from("connection closed mid-chunk"));
                }
                pending.extend_from_slice(&buf[..n]);
            }
            let chunk = &pending[p + 2..p + 2 + size];
            on_chunk(chunk);
            resp.body.extend_from_slice(chunk);
            pending.drain(..p + 2 + size + 2);
        }
    } else {
        on_chunk(&rest);
        resp.body = rest;
        loop {
            if let Some(l) = length {
                if resp.body.len() >= l {
                    break;
                }
            }
            // without a length, the end of the body is the end of the
            // connection; servers often skip TLS close_notify, so a read
            // error here means the same thing
            let n = match s.read(&mut buf[..]).await {
                Ok(n) => n,
                Err(_) if length.is_none() => 0,
                Err(x) => return Err(e(x)),
            };
            if n == 0 {
                break;
            }
            on_chunk(&buf[..n]);
            resp.body.extend_from_slice(&buf[..n]);
            if resp.body.len() > 16 << 20 {
                return Err(String::from("response larger than 16 MB"));
            }
        }
    }
    Ok(resp)
}
