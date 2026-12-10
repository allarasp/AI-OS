//! IEEE 802.11 frames a station needs: beacons and probe responses (what a
//! scan finds), open-system authentication, association, deauthentication,
//! and data frames converted to and from Ethernet (LLC/SNAP).

use alloc::string::String;
use alloc::vec::Vec;

pub type Mac = [u8; 6];

// frame control: type/subtype in the first byte
pub const FC_AUTH: u8 = 0xb0;
pub const FC_ASSOC_REQ: u8 = 0x00;
pub const FC_ASSOC_RESP: u8 = 0x10;
pub const FC_PROBE_RESP: u8 = 0x50;
pub const FC_BEACON: u8 = 0x80;
pub const FC_DISASSOC: u8 = 0xa0;
pub const FC_DEAUTH: u8 = 0xc0;
pub const FC_DATA: u8 = 0x08;
pub const FC_QOS_DATA: u8 = 0x88;
// flags (second byte)
pub const FL_TO_DS: u8 = 0x01;
pub const FL_FROM_DS: u8 = 0x02;
pub const FL_PROTECTED: u8 = 0x40;

pub const IE_SSID: u8 = 0;
pub const IE_RATES: u8 = 1;
pub const IE_DS: u8 = 3;
pub const IE_HT_CAPS: u8 = 45;
pub const IE_RSN: u8 = 48;
pub const IE_EXT_RATES: u8 = 50;
pub const IE_HT_OP: u8 = 61;
pub const IE_VENDOR: u8 = 221;

pub const CIPHER_TKIP: u32 = 0x000f_ac02;
pub const CIPHER_CCMP: u32 = 0x000f_ac04;
pub const AKM_PSK: u32 = 0x000f_ac02;
pub const AKM_PSK_SHA256: u32 = 0x000f_ac06;
pub const AKM_SAE: u32 = 0x000f_ac08;

/// Iterate the information elements of a frame body.
pub fn ies(mut b: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    core::iter::from_fn(move || {
        if b.len() < 2 {
            return None;
        }
        let (id, len) = (b[0], b[1] as usize);
        let body = b.get(2..2 + len)?;
        b = &b[2 + len..];
        Some((id, body))
    })
}

/// The RSN element (802.11-2020 9.4.2.24).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rsn {
    pub group: u32,
    pub pairwise: Vec<u32>,
    pub akm: Vec<u32>,
    pub caps: u16,
}

impl Rsn {
    pub fn parse(b: &[u8]) -> Option<Rsn> {
        if b.len() < 2 || u16::from_le_bytes([b[0], b[1]]) != 1 {
            return None;
        }
        let suite = |p: &[u8]| u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
        let mut r = Rsn { group: CIPHER_CCMP, pairwise: alloc::vec![CIPHER_CCMP], akm: alloc::vec![AKM_PSK], caps: 0 };
        let mut i = 2;
        if b.len() >= i + 4 {
            r.group = suite(&b[i..]);
            i += 4;
        }
        for list in [&mut r.pairwise, &mut r.akm] {
            if b.len() >= i + 2 {
                let n = u16::from_le_bytes([b[i], b[i + 1]]) as usize;
                i += 2;
                list.clear();
                for _ in 0..n {
                    list.push(suite(b.get(i..i + 4)?));
                    i += 4;
                }
            }
        }
        if b.len() >= i + 2 {
            r.caps = u16::from_le_bytes([b[i], b[i + 1]]);
        }
        Some(r)
    }

    /// Our element for WPA2-Personal with CCMP (pairwise and group).
    pub fn wpa2_psk_ccmp() -> Vec<u8> {
        alloc::vec![IE_RSN, 20, 1, 0, 0x00, 0x0f, 0xac, 4, 1, 0, 0x00, 0x0f, 0xac, 4, 1, 0, 0x00, 0x0f, 0xac, 2, 0, 0]
    }

    pub fn mfp_required(&self) -> bool {
        self.caps & 0x40 != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WPA2-Personal with CCMP: what this supplicant does
    Wpa2Psk,
    /// WPA3-Personal only (SAE): not yet supported
    Wpa3Sae,
    /// WEP, TKIP-only, Enterprise, ...: not supported
    Other,
}

/// A network found by a scan.
#[derive(Clone, Debug)]
pub struct Bss {
    pub bssid: Mac,
    pub ssid: String,
    pub channel: u8,
    pub capability: u16,
    pub beacon_interval: u16,
    pub security: Security,
    pub rsn: Option<Rsn>,
    /// the RSN element exactly as advertised (id, length, body), for the
    /// handshake's downgrade check
    pub rsn_ie: Option<Vec<u8>>,
    /// supported + extended rates, as advertised (basic-rate bit included)
    pub rates: Vec<u8>,
    pub ht: bool,
    pub wmm: bool,
    /// signal strength from the receiver, dBm
    pub signal: i8,
}

/// Parse a beacon or probe response (the whole frame, MAC header first).
pub fn parse_bss(f: &[u8], signal: i8) -> Option<Bss> {
    if f.len() < 24 + 12 || !(f[0] == FC_BEACON || f[0] == FC_PROBE_RESP) {
        return None;
    }
    let bssid: Mac = f[16..22].try_into().ok()?;
    let body = &f[24..];
    let beacon_interval = u16::from_le_bytes([body[8], body[9]]);
    let capability = u16::from_le_bytes([body[10], body[11]]);
    let mut b = Bss { bssid, ssid: String::new(), channel: 0, capability, beacon_interval, security: Security::Open, rsn: None, rsn_ie: None, rates: Vec::new(), ht: false, wmm: false, signal };
    for (id, e) in ies(&body[12..]) {
        match id {
            IE_SSID => b.ssid = String::from_utf8_lossy(e).into_owned(),
            IE_RATES | IE_EXT_RATES => b.rates.extend_from_slice(e),
            IE_DS if !e.is_empty() => b.channel = e[0],
            IE_HT_CAPS => b.ht = true,
            IE_RSN => {
                b.rsn = Rsn::parse(e);
                let mut ie = alloc::vec![IE_RSN, e.len() as u8];
                ie.extend_from_slice(e);
                b.rsn_ie = Some(ie);
            }
            IE_VENDOR if e.len() >= 5 && e[..5] == [0x00, 0x50, 0xf2, 0x02, 0x00] => b.wmm = true,
            _ => {}
        }
    }
    let privacy = capability & 0x10 != 0;
    b.security = match &b.rsn {
        Some(r) if r.akm.contains(&AKM_PSK) && r.pairwise.contains(&CIPHER_CCMP) && r.group == CIPHER_CCMP => Security::Wpa2Psk,
        Some(r) if r.akm.contains(&AKM_SAE) => Security::Wpa3Sae,
        Some(_) => Security::Other,
        None if privacy => Security::Other,
        None => Security::Open,
    };
    Some(b)
}

fn header(fc: u8, flags: u8, a1: &Mac, a2: &Mac, a3: &Mac, seq: u16) -> Vec<u8> {
    let mut v = Vec::with_capacity(64);
    v.extend_from_slice(&[fc, flags, 0, 0]);
    v.extend_from_slice(a1);
    v.extend_from_slice(a2);
    v.extend_from_slice(a3);
    v.extend_from_slice(&(seq << 4).to_le_bytes());
    v
}

/// Open-system authentication request (transaction 1).
pub fn auth_request(own: &Mac, bssid: &Mac, seq: u16) -> Vec<u8> {
    let mut v = header(FC_AUTH, 0, bssid, own, bssid, seq);
    v.extend_from_slice(&[0, 0, 1, 0, 0, 0]);
    v
}

/// Status of an authentication response to us (Some(0) = success).
pub fn auth_response_status(f: &[u8], own: &Mac) -> Option<u16> {
    if f.len() < 30 || f[0] != FC_AUTH || f[4..10] != own[..] {
        return None;
    }
    let seq = u16::from_le_bytes([f[26], f[27]]);
    (seq == 2).then(|| u16::from_le_bytes([f[28], f[29]]))
}

/// Association request for `bss`. `rsn` is our RSN element (empty for an
/// open network), `ht_caps` the card's HT capabilities element body (empty
/// for legacy rates only).
pub fn assoc_request(own: &Mac, bss: &Bss, rsn: &[u8], ht_caps: &[u8], seq: u16) -> Vec<u8> {
    let mut v = header(FC_ASSOC_REQ, 0, &bss.bssid, own, &bss.bssid, seq);
    // ESS, privacy as the AP, short preamble and slot time if it offers them
    let cap = 0x0001 | (bss.capability & (0x0010 | 0x0020 | 0x0400));
    v.extend_from_slice(&cap.to_le_bytes());
    v.extend_from_slice(&10u16.to_le_bytes()); // listen interval (beacons)
    v.push(IE_SSID);
    v.push(bss.ssid.len() as u8);
    v.extend_from_slice(bss.ssid.as_bytes());
    let (r1, r2) = bss.rates.split_at(bss.rates.len().min(8));
    v.extend_from_slice(&[IE_RATES, r1.len() as u8]);
    v.extend_from_slice(r1);
    if !r2.is_empty() {
        v.extend_from_slice(&[IE_EXT_RATES, r2.len() as u8]);
        v.extend_from_slice(r2);
    }
    v.extend_from_slice(rsn);
    if bss.ht && !ht_caps.is_empty() {
        v.extend_from_slice(&[IE_HT_CAPS, ht_caps.len() as u8]);
        v.extend_from_slice(ht_caps);
    }
    if bss.wmm {
        // WMM information element: version 1, no U-APSD
        v.extend_from_slice(&[IE_VENDOR, 7, 0x00, 0x50, 0xf2, 0x02, 0x00, 0x01, 0x00]);
    }
    v
}

/// (status, association id) of an association response to us.
pub fn assoc_response(f: &[u8], own: &Mac) -> Option<(u16, u16)> {
    if f.len() < 30 || f[0] != FC_ASSOC_RESP || f[4..10] != own[..] {
        return None;
    }
    let status = u16::from_le_bytes([f[26], f[27]]);
    let aid = u16::from_le_bytes([f[28], f[29]]) & 0x3fff;
    Some((status, aid))
}

/// Deauthentication or disassociation addressed to us: the reason code.
pub fn deauth_reason(f: &[u8], own: &Mac) -> Option<u16> {
    if f.len() < 26 || !(f[0] == FC_DEAUTH || f[0] == FC_DISASSOC) || f[4..10] != own[..] {
        return None;
    }
    Some(u16::from_le_bytes([f[24], f[25]]))
}

pub fn deauth(own: &Mac, bssid: &Mac, reason: u16, seq: u16) -> Vec<u8> {
    let mut v = header(FC_DEAUTH, 0, bssid, own, bssid, seq);
    v.extend_from_slice(&reason.to_le_bytes());
    v
}

const SNAP: [u8; 6] = [0xaa, 0xaa, 0x03, 0x00, 0x00, 0x00];

/// An Ethernet frame (dst, src, type, payload) to an 802.11 data frame to
/// the AP (ToDS). `qos`: QoS data with TID 0, as WMM/HT networks expect.
/// The card adds the CCMP header and MIC when a key is installed.
pub fn data_from_ethernet(eth: &[u8], bssid: &Mac, qos: bool, seq: u16) -> Option<Vec<u8>> {
    if eth.len() < 14 {
        return None;
    }
    let dst: Mac = eth[..6].try_into().ok()?;
    let src: Mac = eth[6..12].try_into().ok()?;
    let mut v = header(if qos { FC_QOS_DATA } else { FC_DATA }, FL_TO_DS, bssid, &src, &dst, seq);
    if qos {
        v.extend_from_slice(&[0, 0]);
    }
    v.extend_from_slice(&SNAP);
    v.extend_from_slice(&eth[12..]);
    Some(v)
}

/// A received data frame from the AP (FromDS, already decrypted by the
/// card, CCMP header removed) to an Ethernet frame.
pub fn ethernet_from_data(f: &[u8]) -> Option<Vec<u8>> {
    if f.len() < 24 || f[0] & 0x0c != 0x08 || f[1] & (FL_TO_DS | FL_FROM_DS) != FL_FROM_DS {
        return None;
    }
    let qos = f[0] & 0x80 != 0;
    let mut hdr = 24 + if qos { 2 } else { 0 };
    if qos && f[1] & 0x80 != 0 {
        hdr += 4; // HT control
    }
    let body = f.get(hdr..)?;
    if body.len() < 8 || body[..6] != SNAP {
        return None;
    }
    let mut e = Vec::with_capacity(body.len() + 6);
    e.extend_from_slice(&f[4..10]); // dst = addr1
    e.extend_from_slice(&f[16..22]); // src = addr3
    e.extend_from_slice(&body[6..]);
    Some(e)
}
