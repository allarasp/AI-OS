//! What the browser keeps on disk: history, bookmarks and saved passwords.
//!
//! Passwords are kept in /aios/browser/passwords.vault, encrypted with
//! AES-256-GCM under a key derived from the user's main password
//! (PBKDF2-HMAC-SHA256, 200 000 rounds, random salt). The main password is
//! never stored; the key stays in memory until reboot or `lock()`. Without
//! the main password the file reveals nothing, not even which sites it holds.

use crate::sys::sync::IrqLock;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use hmac::{Hmac, Mac};
use sha2::Sha256;

pub const HISTORY: &str = "/aios/browser/history.tsv";
pub const BOOKMARKS: &str = "/aios/browser/bookmarks.tsv";
pub const VAULT: &str = "/aios/browser/passwords.vault";
const MAGIC: &[u8; 8] = b"AIOSPW1\n";
const ROUNDS: u32 = 200_000;
const HISTORY_MAX: usize = 2000;

fn vol() -> usize {
    crate::ai::knowledge::data_vol()
}

fn read_text(path: &str) -> String {
    crate::fs::read(vol(), path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

// ------------------------------------------------------------- history

/// (unix time, url, title)
static HIST: IrqLock<Option<Vec<(u64, String, String)>>> = IrqLock::new(None);

fn with_hist<R>(f: impl FnOnce(&mut Vec<(u64, String, String)>) -> R) -> R {
    let mut g = HIST.lock();
    if g.is_none() {
        let v = read_text(HISTORY)
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(3, '\t');
                Some((p.next()?.parse().ok()?, p.next()?.to_string(), p.next().unwrap_or("").to_string()))
            })
            .collect();
        *g = Some(v);
    }
    f(g.as_mut().unwrap())
}

fn save_hist(v: &[(u64, String, String)]) {
    let mut s = String::new();
    for (t, u, ti) in v {
        s.push_str(&format!("{}\t{}\t{}\n", t, u, ti));
    }
    let _ = crate::ai::knowledge::write_file(vol(), HISTORY, s.as_bytes());
}

pub fn add_history(url: &str, title: &str) {
    if crate::sys::config::get("browser_history").map(|v| v == "off").unwrap_or(false) {
        return;
    }
    with_hist(|v| {
        // reloading the page just visited does not add a second line
        if v.last().map(|l| l.1 == url).unwrap_or(false) {
            v.pop();
        }
        v.push((crate::time::wall_now(), clean(url), clean(title)));
        if v.len() > HISTORY_MAX {
            let n = v.len() - HISTORY_MAX;
            v.drain(..n);
        }
        save_hist(v);
    });
}

/// Newest first; `query` filters by words in the address or title.
pub fn history(query: &str, n: usize) -> Vec<(u64, String, String)> {
    let q = query.to_lowercase();
    with_hist(|v| v.iter().rev().filter(|(_, u, t)| q.is_empty() || u.to_lowercase().contains(&q) || t.to_lowercase().contains(&q)).take(n).cloned().collect())
}

pub fn clear_history() {
    with_hist(|v| {
        v.clear();
        save_hist(v);
    });
}

// ----------------------------------------------------------- bookmarks

pub fn bookmarks() -> Vec<(String, String)> {
    read_text(BOOKMARKS).lines().filter_map(|l| l.split_once('\t').map(|(u, t)| (u.to_string(), t.to_string()))).collect()
}

fn save_bookmarks(v: &[(String, String)]) {
    let s: String = v.iter().map(|(u, t)| format!("{}\t{}\n", u, t)).collect();
    let _ = crate::ai::knowledge::write_file(vol(), BOOKMARKS, s.as_bytes());
}

/// Add a bookmark, or remove it if it exists. Returns true when added.
pub fn toggle_bookmark(url: &str, title: &str) -> bool {
    let mut v = bookmarks();
    let had = v.len();
    v.retain(|(u, _)| u != url);
    let added = v.len() == had;
    if added {
        v.push((clean(url), clean(if title.is_empty() { url } else { title })));
    }
    save_bookmarks(&v);
    added
}

pub fn is_bookmarked(url: &str) -> bool {
    bookmarks().iter().any(|(u, _)| u == url)
}

pub fn remove_bookmark(i: usize) {
    let mut v = bookmarks();
    if i < v.len() {
        v.remove(i);
        save_bookmarks(&v);
    }
}

// --------------------------------------------------------------- vault

#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    pub host: String,
    pub user: String,
    pub pass: String,
}

struct Vault {
    key: [u8; 32],
    salt: [u8; 16],
    logins: Vec<Login>,
}

static VAULT_KEY: IrqLock<Option<Vault>> = IrqLock::new(None);

/// PBKDF2-HMAC-SHA256 with one output block (32 bytes).
pub fn pbkdf2(pass: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    let prf = <Hmac::<Sha256> as Mac>::new_from_slice(pass).expect("hmac takes any key length");
    let mut m = prf.clone();
    m.update(salt);
    m.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = m.finalize().into_bytes().into();
    let mut out = u;
    for _ in 1..rounds {
        let mut m = prf.clone();
        m.update(&u);
        u = m.finalize().into_bytes().into();
        for (o, x) in out.iter_mut().zip(u.iter()) {
            *o ^= x;
        }
    }
    out
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    for c in b.chunks_mut(8) {
        let r = crate::sys::rng::u64().to_le_bytes();
        c.copy_from_slice(&r[..c.len()]);
    }
    b
}

fn encode_logins(v: &[Login]) -> String {
    v.iter().map(|l| format!("{}\t{}\t{}\n", clean(&l.host), clean(&l.user), clean(&l.pass))).collect()
}

fn decode_logins(t: &str) -> Vec<Login> {
    t.lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.splitn(3, '\t').collect();
            (p.len() == 3).then(|| Login { host: p[0].into(), user: p[1].into(), pass: p[2].into() })
        })
        .collect()
}

/// Encrypt the vault contents: MAGIC | salt 16 | nonce 12 | ciphertext+tag.
pub fn seal(key: &[u8; 32], salt: &[u8; 16], nonce: [u8; 12], plain: &[u8]) -> Vec<u8> {
    let c = Aes256Gcm::new_from_slice(key).unwrap();
    let ct = c.encrypt(Nonce::from_slice(&nonce), plain).unwrap_or_default();
    let mut out = Vec::with_capacity(36 + ct.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

/// Decrypt a vault file with `pass`. Err on a wrong password or damage.
pub fn open(data: &[u8], pass: &str, rounds: u32) -> Result<([u8; 32], [u8; 16], Vec<u8>), String> {
    if data.len() < 8 + 16 + 12 + 16 || &data[..8] != MAGIC {
        return Err("the password file is damaged".into());
    }
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&data[8..24]);
    let key = pbkdf2(pass.as_bytes(), &salt, rounds);
    let c = Aes256Gcm::new_from_slice(&key).unwrap();
    let plain = c.decrypt(Nonce::from_slice(&data[24..36]), &data[36..]).map_err(|_| String::from("wrong main password"))?;
    Ok((key, salt, plain))
}

fn save_vault(v: &Vault) -> Result<(), String> {
    let data = seal(&v.key, &v.salt, random::<12>(), encode_logins(&v.logins).as_bytes());
    crate::ai::knowledge::write_file(vol(), VAULT, &data)
}

pub fn vault_exists() -> bool {
    crate::fs::read(vol(), VAULT).map(|d| d.starts_with(MAGIC)).unwrap_or(false)
}

pub fn unlocked() -> bool {
    VAULT_KEY.lock().is_some()
}

/// Unlock the vault, or create it with this main password if there is none.
pub fn unlock(pass: &str) -> Result<(), String> {
    if pass.chars().count() < 6 {
        return Err("the main password needs at least 6 characters".into());
    }
    let v = match crate::fs::read(vol(), VAULT) {
        Ok(d) if d.starts_with(MAGIC) => {
            let (key, salt, plain) = open(&d, pass, ROUNDS)?;
            Vault { key, salt, logins: decode_logins(&String::from_utf8_lossy(&plain)) }
        }
        _ => {
            let salt = random::<16>();
            let v = Vault { key: pbkdf2(pass.as_bytes(), &salt, ROUNDS), salt, logins: Vec::new() };
            save_vault(&v)?;
            crate::info!("browser: password vault created");
            v
        }
    };
    *VAULT_KEY.lock() = Some(v);
    Ok(())
}

pub fn lock() {
    if let Some(mut v) = VAULT_KEY.lock().take() {
        v.key = [0; 32];
        for l in v.logins.iter_mut() {
            l.pass.clear();
        }
    }
}

/// Saved logins for a host (None when the vault is locked).
pub fn logins_for(host: &str) -> Option<Vec<Login>> {
    VAULT_KEY.lock().as_ref().map(|v| v.logins.iter().filter(|l| l.host == host).cloned().collect())
}

pub fn logins() -> Option<Vec<Login>> {
    VAULT_KEY.lock().as_ref().map(|v| v.logins.clone())
}

/// Save or update a login. Needs the vault unlocked.
pub fn save_login(l: Login) -> Result<bool, String> {
    let mut g = VAULT_KEY.lock();
    let v = g.as_mut().ok_or("the password vault is locked")?;
    let new = !v.logins.iter().any(|o| o.host == l.host && o.user == l.user);
    v.logins.retain(|o| !(o.host == l.host && o.user == l.user));
    v.logins.push(l);
    save_vault(v)?;
    Ok(new)
}

pub fn delete_login(i: usize) -> Result<(), String> {
    let mut g = VAULT_KEY.lock();
    let v = g.as_mut().ok_or("the password vault is locked")?;
    if i < v.logins.len() {
        v.logins.remove(i);
    }
    save_vault(v)
}

/// Self-test for the browser test (runs when the Browser opens).
pub fn selftest() -> Result<(), String> {
    // RFC 7914 / RFC 6070-style PBKDF2-HMAC-SHA256 vector
    let k = pbkdf2(b"password", b"salt", 2);
    let want = [0xae, 0x4d, 0x0c, 0x95, 0xaf, 0x6b, 0x46, 0xd3, 0x2d, 0x0a, 0xdf, 0xf9, 0x28, 0xf0, 0x6d, 0xd0, 0x2a, 0x30, 0x3f, 0x8e, 0xf3, 0xc2, 0x51, 0xdf, 0xd6, 0xe2, 0xd8, 0x5a, 0x95, 0x47, 0x4c, 0x43];
    if k != want {
        return Err("PBKDF2 does not match the reference vector".into());
    }
    let logins = alloc::vec![Login { host: "example.ee".into(), user: "mari".into(), pass: "s3cret\u{f5}".into() }];
    let salt = [7u8; 16];
    let key = pbkdf2(b"main pass", &salt, 10);
    let sealed = seal(&key, &salt, [1; 12], encode_logins(&logins).as_bytes());
    if sealed.windows(6).any(|w| w == b"s3cret" || w == b"exampl") {
        return Err("vault contents are not encrypted".into());
    }
    let (_, _, plain) = open(&sealed, "main pass", 10)?;
    if decode_logins(&String::from_utf8_lossy(&plain)) != logins {
        return Err("vault round trip".into());
    }
    if open(&sealed, "wrong pass", 10).is_ok() {
        return Err("a wrong main password opened the vault".into());
    }
    Ok(())
}
