//! Remote development service: lets a development PC (tools/aios, e.g. driven by Claude Code)
//! drive AI-OS: run commands, follow the screen, take screenshots, read
//! logs and the self-model, type keys, and hot-deploy a new kernel image
//! straight into RAM (`sys::kexec`).
//!
//! Wire protocol on TCP port 7700 (one request per line-framed message):
//!
//!   server: AIOS-DEV 1 <nonce-hex> <build>\n
//!   client: PAIR <name>\n            -> a 6-digit code appears on screen
//!   client: CODE <digits>\n          <- OK <token>\n
//!   client: AUTH <hmac-sha256(token, nonce) hex>\n   <- OK\n
//!   then:   <VERB> <len>\n<len bytes>  <- OK|ERR <len>\n<len bytes>
//!
//! The token never crosses the wire after pairing, and pairing needs the
//! code from the physical screen. Traffic is not encrypted: LAN use only.

use super::{tcp::TcpStream, NetError, NET};
use crate::ui::{Entry, Kind};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use core::task::Poll;
use embedded_io_async::{Read, Write};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use smoltcp::socket::tcp as stcp;

pub const PORT: u16 = 7700;
pub const BUILD: &str = match option_env!("AIOS_BUILD") {
    Some(b) => b,
    None => "dev",
};

static STARTED: AtomicBool = AtomicBool::new(false);
static PAIR_FAILS: AtomicU32 = AtomicU32::new(0);
pub static SESSIONS: AtomicU32 = AtomicU32::new(0);

/// File upload staged in RAM: (volume, path, expected size, bytes).
static UPLOAD: crate::sys::sync::IrqLock<Option<(usize, String, usize, Vec<u8>)>> = crate::sys::sync::IrqLock::new(None);

fn upload(verb: &str, arg: &[u8]) -> Result<Vec<u8>, String> {
    match verb {
        // PUTB "<path> <size>": start an upload (any size; chunks follow)
        "PUTB" => {
            let t = String::from_utf8_lossy(arg).into_owned();
            let (path, size) = t.trim().rsplit_once(' ').ok_or("usage: PUTB <path> <size>")?;
            let size: usize = size.parse().map_err(|_| "bad size")?;
            let (vol, path) = crate::fs::parse_path(path);
            let free = crate::mm::regions::PHYS.lock().largest() as usize;
            if size + (512 << 20) > free {
                return Err(format!("not enough memory to stage {} MB", size >> 20));
            }
            let mut v = Vec::new();
            v.try_reserve_exact(size).map_err(|_| "out of memory")?;
            *UPLOAD.lock() = Some((vol, path, size, v));
            Ok(b"ready".to_vec())
        }
        "PUTC" => {
            let mut g = UPLOAD.lock();
            let u = g.as_mut().ok_or("no upload in progress")?;
            if u.3.len() + arg.len() > u.2 {
                return Err("more data than announced".into());
            }
            u.3.extend_from_slice(arg);
            Ok(format!("{}", u.3.len()).into_bytes())
        }
        // PUTE: write the staged file (parent folders are created)
        _ => {
            let (vol, path, size, data) = UPLOAD.lock().take().ok_or("no upload in progress")?;
            if data.len() != size {
                return Err(format!("upload incomplete: {} of {} bytes", data.len(), size));
            }
            let mut dir = String::new();
            for part in path.trim_start_matches('/').split('/').collect::<Vec<_>>().split_last().map(|(_, d)| d.to_vec()).unwrap_or_default() {
                dir.push('/');
                dir.push_str(part);
                let _ = crate::fs::mkdir(vol, &dir);
            }
            let t0 = crate::time::uptime_ms();
            crate::fs::write(vol, &path, &data)?;
            let ms = (crate::time::uptime_ms() - t0).max(1);
            crate::info!("devd: wrote {} ({} MB) in {} ms", path, size >> 20, ms);
            card(Kind::Good, vec![format!("received {} ({} MB) over the network", path, size >> 20)]);
            Ok(format!("wrote {}:{} ({} bytes, {} MB/s)", vol, path, size, (size as u64 >> 20) * 1000 / ms).into_bytes())
        }
    }
}

/// Work that needs the UI (it owns the canvas and the command line).
pub enum Req {
    Run(String),
    Shot,
    Boot(Vec<u8>),
}
pub static REQS: crate::sys::sync::IrqLock<Vec<(u32, Req)>> = crate::sys::sync::IrqLock::new(Vec::new());
pub static RESP: crate::sys::sync::IrqLock<Vec<(u32, Result<Vec<u8>, String>)>> = crate::sys::sync::IrqLock::new(Vec::new());
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

async fn via_ui(r: Req) -> Result<Vec<u8>, String> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    REQS.lock().push((id, r));
    let deadline = crate::time::uptime_ms() + 30_000;
    core::future::poll_fn(|_| {
        let mut g = RESP.lock();
        if let Some(i) = g.iter().position(|(i, _)| *i == id) {
            return Poll::Ready(g.swap_remove(i).1);
        }
        if crate::time::uptime_ms() > deadline {
            return Poll::Ready(Err("UI did not answer".into()));
        }
        Poll::Pending
    })
    .await
}

pub fn token() -> Option<String> {
    crate::sys::config::get("dev_token").filter(|t| t.len() >= 32)
}

pub fn enabled() -> bool {
    crate::sys::config::get("dev").map(|v| v != "off").unwrap_or(true)
}

/// Start listening once the network is up (called from the main loop).
pub fn maybe_start() {
    if STARTED.load(Ordering::Relaxed) || !enabled() || !super::is_up() {
        return;
    }
    STARTED.store(true, Ordering::Relaxed);
    crate::sys::task::spawn("devd", async {
        loop {
            match accept().await {
                Ok(s) => {
                    // serve it concurrently; listen again at once so the next
                    // client is never refused
                    SESSIONS.fetch_add(1, Ordering::Relaxed);
                    crate::sys::task::spawn("devd-session", session(s));
                }
                Err(_) => crate::sys::task::yield_now().await,
            }
        }
    });
    if let Some(ip) = NET.lock().as_ref().and_then(|n| n.ip) {
        crate::info!("devd: remote development on {}:{} ({})", ip.address(), PORT, if token().is_some() { "paired" } else { "not paired yet" });
    }
}

pub fn describe() -> Vec<String> {
    let ip = NET.lock().as_ref().and_then(|n| n.ip).map(|i| format!("{}", i.address()));
    let b = crate::boot_info();
    vec![
        match (enabled(), ip) {
            (false, _) => "remote development is off ('set dev on' enables it)".into(),
            (true, None) => "waiting for the network".into(),
            (true, Some(ip)) => format!("listening on {}:{}", ip, PORT),
        },
        format!("paired    {}", if token().is_some() { "yes ('dev unpair' revokes access)" } else { "no: on your PC run  tools/aios pair <this-ip>" }),
        format!("sessions  {} since boot", SESSIONS.load(Ordering::Relaxed)),
        format!("build     {}  ({})", BUILD, if b.0 == 0 { "booted from disk".to_string() } else { format!("hot-deployed, generation {}", b.0) }),
    ]
}

pub fn unpair() {
    crate::sys::config::set("dev_token", "");
    PAIR_FAILS.store(0, Ordering::Relaxed);
}

async fn accept() -> Result<TcpStream, NetError> {
    let h = {
        let mut g = NET.lock();
        let n = g.as_mut().ok_or(NetError::NoNetwork)?;
        let mut s = stcp::Socket::new(stcp::SocketBuffer::new(vec![0u8; 256 * 1024]), stcp::SocketBuffer::new(vec![0u8; 128 * 1024]));
        s.set_nagle_enabled(false);
        s.set_timeout(Some(smoltcp::time::Duration::from_secs(60)));
        s.listen(PORT).map_err(|_| NetError::ConnectFailed)?;
        n.sockets.add(s)
    };
    core::future::poll_fn(|_| {
        let mut g = NET.lock();
        let Some(n) = g.as_mut() else { return Poll::Ready(Err(NetError::NoNetwork)) };
        let s = n.sockets.get_mut::<stcp::Socket>(h);
        if s.is_active() && s.may_send() {
            Poll::Ready(Ok(()))
        } else {
            Poll::Pending
        }
    })
    .await?;
    Ok(TcpStream { h, closed: false })
}

struct Conn {
    s: TcpStream,
    buf: Vec<u8>,
}

impl Conn {
    async fn fill(&mut self) -> bool {
        let mut tmp = [0u8; 4096];
        match self.s.read(&mut tmp).await {
            Ok(0) | Err(_) => false,
            Ok(n) => {
                self.buf.extend_from_slice(&tmp[..n]);
                true
            }
        }
    }
    async fn line(&mut self) -> Option<String> {
        loop {
            if let Some(p) = self.buf.iter().position(|&c| c == b'\n') {
                let l: Vec<u8> = self.buf.drain(..=p).collect();
                return Some(String::from_utf8_lossy(&l).trim().to_string());
            }
            if self.buf.len() > 4096 || !self.fill().await {
                return None;
            }
        }
    }
    async fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        while self.buf.len() < n {
            if !self.fill().await {
                return None;
            }
        }
        Some(self.buf.drain(..n).collect())
    }
    async fn send(&mut self, b: &[u8]) -> bool {
        self.s.write_all(b).await.is_ok()
    }
    async fn reply(&mut self, r: Result<Vec<u8>, String>) -> bool {
        let (tag, body) = match r {
            Ok(b) => ("OK", b),
            Err(e) => ("ERR", e.into_bytes()),
        };
        self.send(format!("{} {}\n", tag, body.len()).as_bytes()).await && self.send(&body).await && self.s.flush().await.is_ok()
    }
}

fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push_str(&format!("{:02x}", x));
    }
    s
}

fn remote(s: &TcpStream) -> String {
    NET.lock()
        .as_mut()
        .and_then(|n| n.sockets.get::<stcp::Socket>(s.h).remote_endpoint())
        .map(|e| format!("{}", e.addr))
        .unwrap_or_else(|| "?".into())
}

fn card(kind: Kind, lines: Vec<String>) {
    crate::ai::OUTBOX.lock().push(Entry::new(kind, "remote development", lines));
}

async fn session(s: TcpStream) {
    let peer = remote(&s);
    let mut c = Conn { s, buf: Vec::new() };
    let mut nonce = [0u8; 16];
    crate::sys::rng::fill(&mut nonce);
    let nonce = hex(&nonce);
    if !c.send(format!("AIOS-DEV 1 {} {}\n", nonce, BUILD).as_bytes()).await {
        return;
    }
    // --- authentication
    let Some(l) = c.line().await else { return };
    let (verb, arg) = l.split_once(' ').unwrap_or((l.as_str(), ""));
    match verb {
        "AUTH" => {
            let ok = token().map(|t| {
                let mut m = <Hmac<Sha256> as Mac>::new_from_slice(t.as_bytes()).unwrap();
                m.update(nonce.as_bytes());
                hex(&m.finalize().into_bytes()) == arg.trim().to_ascii_lowercase()
            });
            if ok != Some(true) {
                crate::warn!("devd: failed authentication from {}", peer);
                // slow down guessing
                let t = crate::time::uptime_ms() + 1000;
                while crate::time::uptime_ms() < t {
                    crate::sys::task::yield_now().await;
                }
                let _ = c.send(b"ERR not paired or wrong token\n").await;
                return;
            }
            let _ = c.send(b"OK\n").await;
        }
        "PAIR" => {
            if PAIR_FAILS.load(Ordering::Relaxed) >= 5 {
                let _ = c.send(b"ERR pairing locked after 5 wrong codes; run 'dev unpair' on AI-OS to reset\n").await;
                return;
            }
            let code = format!("{:06}", crate::sys::rng::u64() % 1_000_000);
            let name: String = arg.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(48).collect();
            card(
                Kind::Ai,
                vec![
                    format!("{} ({}) asks for remote access to this machine.", peer, if name.is_empty() { "unknown tool" } else { &name }),
                    format!("Pairing code:   {}", code),
                    "Enter it on that computer only if you started this request.".into(),
                ],
            );
            crate::sys::log::serial_fmt(format_args!("devd: pairing code {}\n", code));
            let _ = c.send(b"CODE?\n").await;
            let Some(l) = c.line().await else { return };
            if l.strip_prefix("CODE ").map(|x| x.trim()) != Some(code.as_str()) {
                PAIR_FAILS.fetch_add(1, Ordering::Relaxed);
                card(Kind::Warn, vec![format!("pairing from {} failed: wrong code", peer)]);
                let _ = c.send(b"ERR wrong code\n").await;
                return;
            }
            let t = token().unwrap_or_else(|| {
                let mut b = [0u8; 24];
                crate::sys::rng::fill(&mut b);
                let t = hex(&b);
                crate::sys::config::set("dev_token", &t);
                t
            });
            card(Kind::Good, vec![format!("{} ({}) is now paired for remote development.", peer, name), "Type 'dev' to see status or 'dev unpair' to revoke.".into()]);
            crate::info!("devd: paired {} ({})", peer, name);
            let _ = c.send(format!("OK {}\n", t).as_bytes()).await;
            let _ = c.s.flush().await;
            return;
        }
        _ => {
            let _ = c.send(b"ERR expected AUTH or PAIR\n").await;
            return;
        }
    }

    // --- requests
    loop {
        let Some(l) = c.line().await else { return };
        let (verb, len) = l.split_once(' ').unwrap_or((l.as_str(), "0"));
        let len: usize = len.trim().parse().unwrap_or(0);
        if len > 32 << 20 {
            let _ = c.reply(Err("payload too large".into())).await;
            return;
        }
        let Some(arg) = c.bytes(len).await else { return };
        let text = String::from_utf8_lossy(&arg).into_owned();
        let r: Result<Vec<u8>, String> = match verb {
            "INFO" => Ok(info().into_bytes()),
            "RUN" => via_ui(Req::Run(text)).await,
            "FEED" => Ok(feed(&text).await.into_bytes()),
            "SHOT" => via_ui(Req::Shot).await,
            "LOG" => Ok(crate::sys::log::tail(text.trim().parse().unwrap_or(200)).join("\n").into_bytes()),
            "MODEL" => Ok(crate::sys::model::self_model().into_bytes()),
            "KEYS" => {
                keys(&text).await;
                Ok(b"ok".to_vec())
            }
            "CRASH" => Ok(crate::last_crash().unwrap_or_default().into_bytes()),
            "PUTB" | "PUTC" | "PUTE" => upload(verb, &arg),
            "GET" => {
                let (vol, path) = crate::fs::parse_path(text.trim());
                match crate::fs::read(vol, &path) {
                    Ok(b) if b.len() <= 256 << 20 => Ok(b),
                    Ok(_) => Err("file larger than 256 MB".into()),
                    Err(e) => Err(e),
                }
            }
            "BOOT" => match crate::sys::kexec::validate(&arg) {
                Err(e) => Err(e.into()),
                Ok(desc) => {
                    let _ = c.reply(Ok(format!("booting: {}", desc).into_bytes())).await;
                    // let the reply drain before the network goes away
                    let t = crate::time::uptime_ms() + 300;
                    while crate::time::uptime_ms() < t {
                        crate::sys::task::yield_now().await;
                    }
                    drop(c);
                    let _ = via_ui(Req::Boot(arg)).await;
                    return;
                }
            },
            "PERSIST" => match crate::sys::persist::install(&arg) {
                Ok(lines) => {
                    card(Kind::Good, {
                        let mut v = vec![format!("new build written to disk ({} KB)", arg.len() / 1024)];
                        v.extend(lines.iter().cloned());
                        v
                    });
                    Ok(lines.join("\n").into_bytes())
                }
                Err(e) => Err(e),
            },
            "REBOOT" => {
                let _ = c.reply(Ok(b"rebooting".to_vec())).await;
                let _ = via_ui(Req::Run("reboot".into())).await;
                return;
            }
            "BYE" => return,
            _ => Err(format!("unknown request {}", verb)),
        };
        if !c.reply(r).await {
            return;
        }
    }
}

fn info() -> String {
    let m = crate::hw::machine();
    let (generation, _) = crate::boot_info();
    let net = super::status();
    format!(
        "build={}\ngeneration={}\nuptime_ms={}\nmachine={} {}\ncpu={}\nai={}\nai_activity={}\nnet={}\nfeed_seq={}\n",
        BUILD,
        generation,
        crate::time::uptime_ms(),
        m.smbios.as_ref().map(|s| s.manufacturer.as_str()).unwrap_or(""),
        m.smbios.as_ref().map(|s| s.product.as_str()).unwrap_or(""),
        m.cpu.brand,
        crate::ai::status_line(),
        crate::ai::activity(),
        net,
        crate::ui::FEED_SEQ.load(Ordering::Relaxed),
    )
}

/// Feed entries after `since`, waiting up to `timeout` ms for the first.
async fn feed(arg: &str) -> String {
    let mut it = arg.split_whitespace();
    let since: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let timeout: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0).min(120_000);
    let deadline = crate::time::uptime_ms() + timeout;
    while crate::ui::FEED_SEQ.load(Ordering::Relaxed) <= since && crate::time::uptime_ms() < deadline {
        crate::sys::task::yield_now().await;
    }
    render_feed(since)
}

pub fn render_feed(since: u64) -> String {
    let mut out = String::new();
    for (seq, t) in crate::ui::FEED.lock().iter().filter(|(s, _)| *s > since) {
        out.push_str(&format!("#{}\n{}\n", seq, t));
    }
    out
}

async fn keys(t: &str) {
    use crate::hw::keyboard::{KeyEvent, Key, EVENTS};
    let mut ch = t.chars();
    while let Some(c) = ch.next() {
        let k = match c {
            '\n' | '\r' => Key::Enter,
            '\u{8}' => Key::Backspace,
            '\t' => Key::Tab,
            '\u{1b}' => Key::Esc,
            // private-use characters for the arrow keys (tools/aios keys '\ue001')
            '\u{e000}' => Key::Up,
            '\u{e001}' => Key::Down,
            '\u{e002}' => Key::Left,
            '\u{e003}' => Key::Right,
            // and F1-F12 ('\ue011'..'\ue01c')
            '\u{e011}'..='\u{e01c}' => Key::F((c as u32 - 0xe010) as u8),
            c => Key::Char(c),
        };
        // other control characters are Ctrl+letter (\x13 = Ctrl+S)
        let (k, ctrl) = match c {
            '\u{1}'..='\u{1a}' if !matches!(c, '\n' | '\r' | '\u{8}' | '\t') => (Key::Char((b'a' + c as u8 - 1) as char), true),
            _ => (k, false),
        };
        let ev = KeyEvent { key: k, ctrl, alt: false, shift: false };
        // the ring is shared with the PS/2 interrupt; wait while it is full
        while !crate::arch::without_interrupts(|| EVENTS.push(ev)) {
            crate::sys::task::yield_now().await;
        }
    }
}
