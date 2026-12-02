//! Pairing page: link Claude from a phone or PC on the same network instead
//! of typing a 100-character key on the AI-OS keyboard.
//!
//! `connect` (no argument) starts a tiny HTTP server on port 80 and shows a
//! one-time 6-digit code on screen. The browser form posts the code and the
//! key; a wrong code five times, or ten minutes, closes the server.

use super::{tcp::TcpStream, NetError, NET};
use crate::ui::{Entry, Kind};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::Poll;
use embedded_io_async::{Read, Write};
use smoltcp::socket::tcp as stcp;

static RUNNING: AtomicBool = AtomicBool::new(false);
const PORT: u16 = 80;
const LIFETIME_MS: u64 = 10 * 60 * 1000;

fn post(kind: Kind, lines: Vec<String>) {
    crate::ai::OUTBOX.lock().push(Entry::new(kind, "connect Claude", lines));
}

/// Start the pairing server; returns the lines to show, or None if the
/// network is not up.
pub fn start() -> Option<Vec<String>> {
    let ip = NET.lock().as_ref().and_then(|n| n.ip)?;
    let code = format!("{:06}", crate::sys::rng::u64() % 1_000_000);
    let url = format!("http://{}/", ip.address());
    if !RUNNING.swap(true, Ordering::SeqCst) {
        let c = code.clone();
        crate::sys::task::spawn("pair", async move {
            serve(c).await;
            RUNNING.store(false, Ordering::SeqCst);
        });
    } else {
        return Some(vec![String::from("pairing page is already open; run 'connect' after it closes for a new code")]);
    }
    Some(vec![
        format!("On a phone or PC on this network, open   {}", url),
        format!("and enter the code   {}   with your API key.", code),
        String::from("The page closes after 10 minutes or once the key is saved."),
        String::from("Or type it here:  connect sk-ant-..."),
    ])
}

async fn accept(deadline: u64) -> Result<TcpStream, NetError> {
    let h = {
        let mut g = NET.lock();
        let n = g.as_mut().ok_or(NetError::NoNetwork)?;
        let mut s = stcp::Socket::new(stcp::SocketBuffer::new(vec![0u8; 8192]), stcp::SocketBuffer::new(vec![0u8; 8192]));
        s.set_timeout(Some(smoltcp::time::Duration::from_secs(20)));
        s.listen(PORT).map_err(|_| NetError::ConnectFailed)?;
        n.sockets.add(s)
    };
    let r = core::future::poll_fn(|_| {
        let mut g = NET.lock();
        let Some(n) = g.as_mut() else { return Poll::Ready(Err(NetError::NoNetwork)) };
        let s = n.sockets.get_mut::<stcp::Socket>(h);
        if s.is_active() && s.may_send() {
            Poll::Ready(Ok(()))
        } else if crate::time::uptime_ms() > deadline {
            Poll::Ready(Err(NetError::Timeout))
        } else {
            Poll::Pending
        }
    })
    .await;
    match r {
        Ok(()) => Ok(TcpStream { h, closed: false }),
        Err(e) => {
            if let Some(n) = NET.lock().as_mut() {
                n.sockets.remove(h);
            }
            Err(e)
        }
    }
}

/// Read one HTTP request (headers + body by Content-Length), max 16 KiB.
async fn read_request(s: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    let deadline = crate::time::uptime_ms() + 15_000;
    loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..p]).into_owned();
            let mut lines = head.lines();
            let mut first = lines.next()?.split_whitespace();
            let method = String::from(first.next()?);
            let path = String::from(first.next()?);
            let len = lines
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                .unwrap_or(0)
                .min(8192);
            while buf.len() < p + 4 + len {
                let n = s.read(&mut tmp).await.ok()?;
                if n == 0 || crate::time::uptime_ms() > deadline {
                    return None;
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            return Some((method, path, buf[p + 4..p + 4 + len].to_vec()));
        }
        if buf.len() > 16384 || crate::time::uptime_ms() > deadline {
            return None;
        }
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let h = core::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                match h {
                    Some(v) => {
                        out.push(v);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn field(body: &str, name: &str) -> String {
    body.split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| url_decode(v).trim().into())
        .unwrap_or_default()
}

const STYLE: &str = "body{font-family:system-ui,sans-serif;background:#0d1017;color:#e6e9ef;max-width:30rem;margin:3rem auto;padding:0 1rem}\
h1{font-size:1.4rem}input{width:100%;box-sizing:border-box;padding:.7rem;margin:.3rem 0 1rem;font-size:1rem;border-radius:.5rem;border:1px solid #39404f;background:#161b26;color:inherit}\
button{padding:.7rem 1.4rem;font-size:1rem;border:0;border-radius:.5rem;background:#8b7cf6;color:#fff}p{color:#a7afbf;line-height:1.5}a{color:#b3a8ff}";

fn page(msg: &str) -> String {
    format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'><title>AI-OS: connect Claude</title><style>{}</style>\
<h1>Connect Claude to AI-OS</h1>{}<form method=post>\
<label>Code shown on the AI-OS screen<input name=code inputmode=numeric autocomplete=off required></label>\
<label>Anthropic API key<input name=key type=password placeholder='sk-ant-...' autocomplete=off required></label>\
<button>Save key</button></form>\
<p>Create a key at <a href='https://console.anthropic.com/settings/keys'>console.anthropic.com</a>. \
AI-OS stores it in this computer's firmware memory (NVRAM). This page is plain HTTP on your local network, so use it only on a network you trust.</p>",
        STYLE, msg
    )
}

async fn respond(s: &mut TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status,
        body.len()
    );
    let _ = s.write_all(head.as_bytes()).await;
    let _ = s.write_all(body.as_bytes()).await;
    let _ = s.flush().await;
}

async fn serve(code: String) {
    let deadline = crate::time::uptime_ms() + LIFETIME_MS;
    let mut wrong = 0;
    crate::info!("pair: listening on port {} (code {})", PORT, code);
    loop {
        let mut s = match accept(deadline).await {
            Ok(s) => s,
            Err(NetError::Timeout) => {
                post(Kind::Warn, vec![String::from("pairing page closed (10 minutes passed). Run 'connect' for a new code.")]);
                return;
            }
            Err(e) => {
                post(Kind::Error, vec![format!("pairing page failed: {}", e)]);
                return;
            }
        };
        let Some((method, path, body)) = read_request(&mut s).await else { continue };
        if path != "/" && !path.starts_with("/?") {
            respond(&mut s, "404 Not Found", "not found").await;
            continue;
        }
        if method != "POST" {
            respond(&mut s, "200 OK", &page("")).await;
            continue;
        }
        let body = String::from_utf8_lossy(&body).into_owned();
        let (c, key) = (field(&body, "code"), field(&body, "key"));
        if c != code {
            wrong += 1;
            crate::warn!("pair: wrong code ({}/5)", wrong);
            if wrong >= 5 {
                respond(&mut s, "403 Forbidden", &page("<p><b>Too many wrong codes. The pairing page is now closed.</b></p>")).await;
                post(Kind::Warn, vec![String::from("pairing page closed after 5 wrong codes. Run 'connect' for a new code.")]);
                return;
            }
            respond(&mut s, "403 Forbidden", &page("<p><b>That code does not match the one on the AI-OS screen.</b></p>")).await;
            continue;
        }
        if !key.starts_with("sk-ant-") || key.len() < 30 || key.contains(char::is_whitespace) {
            respond(&mut s, "400 Bad Request", &page("<p><b>That does not look like an Anthropic API key (it should start with sk-ant-).</b></p>")).await;
            continue;
        }
        let ok = crate::sys::config::set("anthropic_key", &key);
        crate::ai::key_changed();
        respond(
            &mut s,
            "200 OK",
            &format!(
                "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'><title>AI-OS</title><style>{}</style><h1>Done</h1><p>Claude is now connected to AI-OS. You can close this page.</p>",
                STYLE
            ),
        )
        .await;
        post(
            Kind::Good,
            vec![
                format!("key {} received from the pairing page{}", crate::ai::mask(&key), if ok { " and saved to NVRAM" } else { " (this session only: NVRAM write failed)" }),
                crate::ai::status_line(),
            ],
        );
        crate::info!("pair: key saved");
        return;
    }
}
