//! WPA2 key derivation (IEEE 802.11-2020 12.7.1): PSK from a passphrase,
//! PRF-SHA1, the pairwise key hierarchy, the EAPOL-Key MIC and AES key
//! unwrap (RFC 3394) for the key data.

use aes::cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes128;
use alloc::vec::Vec;
use hmac::{Hmac, Mac};
use sha1::Sha1;

type HmacSha1 = Hmac<Sha1>;

fn hmac_sha1(key: &[u8], parts: &[&[u8]]) -> [u8; 20] {
    let mut m = <HmacSha1 as Mac>::new_from_slice(key).expect("any key length");
    for p in parts {
        m.update(p);
    }
    m.finalize().into_bytes().into()
}

/// PSK = PBKDF2-HMAC-SHA1(passphrase, SSID, 4096 iterations, 256 bits).
/// About 16k SHA-1 compressions: run it once per network, then keep it.
pub fn psk(passphrase: &[u8], ssid: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (block, chunk) in out.chunks_mut(20).enumerate() {
        let idx = (block as u32 + 1).to_be_bytes();
        let mut u = hmac_sha1(passphrase, &[ssid, &idx]);
        let mut t = u;
        for _ in 1..4096 {
            u = hmac_sha1(passphrase, &[&u]);
            for (a, b) in t.iter_mut().zip(u.iter()) {
                *a ^= b;
            }
        }
        chunk.copy_from_slice(&t[..chunk.len()]);
    }
    out
}

/// PRF-n: HMAC-SHA1(K, label || 0 || data || i) for i = 0, 1, ...
pub fn prf(key: &[u8], label: &[u8], data: &[u8], out: &mut [u8]) {
    for (i, chunk) in out.chunks_mut(20).enumerate() {
        let h = hmac_sha1(key, &[label, &[0], data, &[i as u8]]);
        chunk.copy_from_slice(&h[..chunk.len()]);
    }
}

/// The pairwise transient key for CCMP: KCK (MIC key), KEK (key data
/// encryption key) and TK (the data frames' key, installed in the card).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ptk {
    pub kck: [u8; 16],
    pub kek: [u8; 16],
    pub tk: [u8; 16],
}

pub fn ptk(pmk: &[u8; 32], aa: &[u8; 6], spa: &[u8; 6], anonce: &[u8; 32], snonce: &[u8; 32]) -> Ptk {
    let mut data = [0u8; 76];
    let (lo, hi) = if aa < spa { (aa, spa) } else { (spa, aa) };
    data[..6].copy_from_slice(lo);
    data[6..12].copy_from_slice(hi);
    let (nl, nh) = if anonce < snonce { (anonce, snonce) } else { (snonce, anonce) };
    data[12..44].copy_from_slice(nl);
    data[44..].copy_from_slice(nh);
    let mut k = [0u8; 48];
    prf(pmk, b"Pairwise key expansion", &data, &mut k);
    let mut p = Ptk { kck: [0; 16], kek: [0; 16], tk: [0; 16] };
    p.kck.copy_from_slice(&k[..16]);
    p.kek.copy_from_slice(&k[16..32]);
    p.tk.copy_from_slice(&k[32..]);
    p
}

/// EAPOL-Key MIC, key descriptor version 2 (HMAC-SHA1-128), over the whole
/// EAPOL frame with the MIC field zeroed.
pub fn mic(kck: &[u8; 16], frame: &[u8]) -> [u8; 16] {
    let h = hmac_sha1(kck, &[frame]);
    let mut m = [0u8; 16];
    m.copy_from_slice(&h[..16]);
    m
}

const KW_IV: [u8; 8] = [0xa6; 8];

/// AES key unwrap (RFC 3394) with a 128-bit KEK; None if the integrity
/// check fails (wrong key or a tampered frame).
pub fn aes_unwrap(kek: &[u8; 16], wrapped: &[u8]) -> Option<Vec<u8>> {
    if wrapped.len() < 24 || wrapped.len() % 8 != 0 {
        return None;
    }
    let n = wrapped.len() / 8 - 1;
    let cipher = Aes128::new(GenericArray::from_slice(kek));
    let mut a = [0u8; 8];
    a.copy_from_slice(&wrapped[..8]);
    let mut r: Vec<[u8; 8]> = wrapped[8..].chunks(8).map(|c| c.try_into().unwrap()).collect();
    for j in (0..6).rev() {
        for i in (0..n).rev() {
            let t = (n * j + i + 1) as u64;
            let mut b = [0u8; 16];
            for (k, x) in t.to_be_bytes().iter().enumerate() {
                b[k] = a[k] ^ x;
            }
            b[8..].copy_from_slice(&r[i]);
            let mut blk = GenericArray::from(b);
            cipher.decrypt_block(&mut blk);
            a.copy_from_slice(&blk[..8]);
            r[i].copy_from_slice(&blk[8..]);
        }
    }
    if a != KW_IV {
        return None;
    }
    Some(r.concat())
}

/// AES key wrap (RFC 3394): the authenticator's side, used by the tests and
/// by a future access-point mode.
pub fn aes_wrap(kek: &[u8; 16], plain: &[u8]) -> Vec<u8> {
    assert!(plain.len() % 8 == 0 && plain.len() >= 16);
    let n = plain.len() / 8;
    let cipher = Aes128::new(GenericArray::from_slice(kek));
    let mut a = KW_IV;
    let mut r: Vec<[u8; 8]> = plain.chunks(8).map(|c| c.try_into().unwrap()).collect();
    for j in 0..6 {
        for i in 0..n {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&a);
            b[8..].copy_from_slice(&r[i]);
            let mut blk = GenericArray::from(b);
            cipher.encrypt_block(&mut blk);
            let t = (n * j + i + 1) as u64;
            for (k, x) in t.to_be_bytes().iter().enumerate() {
                a[k] = blk[k] ^ x;
            }
            r[i].copy_from_slice(&blk[8..]);
        }
    }
    let mut out = a.to_vec();
    for x in r {
        out.extend_from_slice(&x);
    }
    out
}
