//! EAPOL-Key frames (IEEE 802.1X-2010, 802.11-2020 12.7.2): the messages of
//! the 4-way and group key handshakes. Carried in data frames with the
//! LLC/SNAP ethertype 0x888e.

use alloc::vec::Vec;

pub const ETHERTYPE: u16 = 0x888e;

// key information bits
pub const KI_VERSION_MASK: u16 = 0x0007;
/// HMAC-SHA1-128 MIC + AES key wrap (WPA2 with CCMP)
pub const KI_VERSION_2: u16 = 2;
pub const KI_PAIRWISE: u16 = 1 << 3;
pub const KI_INSTALL: u16 = 1 << 6;
pub const KI_ACK: u16 = 1 << 7;
pub const KI_MIC: u16 = 1 << 8;
pub const KI_SECURE: u16 = 1 << 9;
pub const KI_ERROR: u16 = 1 << 10;
pub const KI_REQUEST: u16 = 1 << 11;
pub const KI_ENCRYPTED: u16 = 1 << 12;

/// Byte offset of the MIC in a whole EAPOL frame (4-byte EAPOL header +
/// 77 bytes of the key descriptor before it).
pub const MIC_OFFSET: usize = 4 + 77;
const BODY_FIXED: usize = 95;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyFrame {
    /// EAPOL protocol version of the header (1 or 2); replies echo the AP's
    pub version: u8,
    pub info: u16,
    pub key_len: u16,
    pub replay: u64,
    pub nonce: [u8; 32],
    pub iv: [u8; 16],
    pub rsc: [u8; 8],
    pub mic: [u8; 16],
    pub data: Vec<u8>,
}

impl KeyFrame {
    /// Parse an EAPOL frame (the payload after LLC/SNAP). Only RSN key
    /// descriptors (type 2) are accepted.
    pub fn parse(f: &[u8]) -> Option<KeyFrame> {
        if f.len() < 4 + BODY_FIXED || f[1] != 3 {
            return None;
        }
        let body_len = u16::from_be_bytes([f[2], f[3]]) as usize;
        let b = f.get(4..4 + body_len)?;
        if b.len() < BODY_FIXED || b[0] != 2 {
            return None;
        }
        let dlen = u16::from_be_bytes([b[93], b[94]]) as usize;
        let data = b.get(BODY_FIXED..BODY_FIXED + dlen)?.to_vec();
        Some(KeyFrame {
            version: f[0],
            info: u16::from_be_bytes([b[1], b[2]]),
            key_len: u16::from_be_bytes([b[3], b[4]]),
            replay: u64::from_be_bytes(b[5..13].try_into().unwrap()),
            nonce: b[13..45].try_into().unwrap(),
            iv: b[45..61].try_into().unwrap(),
            rsc: b[61..69].try_into().unwrap(),
            mic: b[77..93].try_into().unwrap(),
            data,
        })
    }

    /// The whole EAPOL frame.
    pub fn build(&self) -> Vec<u8> {
        let body = BODY_FIXED + self.data.len();
        let mut v = Vec::with_capacity(4 + body);
        v.extend_from_slice(&[self.version, 3]);
        v.extend_from_slice(&(body as u16).to_be_bytes());
        v.push(2);
        v.extend_from_slice(&self.info.to_be_bytes());
        v.extend_from_slice(&self.key_len.to_be_bytes());
        v.extend_from_slice(&self.replay.to_be_bytes());
        v.extend_from_slice(&self.nonce);
        v.extend_from_slice(&self.iv);
        v.extend_from_slice(&self.rsc);
        v.extend_from_slice(&[0; 8]);
        v.extend_from_slice(&self.mic);
        v.extend_from_slice(&(self.data.len() as u16).to_be_bytes());
        v.extend_from_slice(&self.data);
        v
    }

    /// Build with the MIC computed over the frame (MIC field zero).
    pub fn build_signed(&self, kck: &[u8; 16]) -> Vec<u8> {
        let mut k = self.clone();
        k.mic = [0; 16];
        let mut f = k.build();
        let m = crate::crypto::mic(kck, &f);
        f[MIC_OFFSET..MIC_OFFSET + 16].copy_from_slice(&m);
        f
    }

    /// Check the MIC of a received frame (given as received).
    pub fn verify(raw: &[u8], kck: &[u8; 16]) -> bool {
        if raw.len() < MIC_OFFSET + 16 {
            return false;
        }
        let mut z = raw.to_vec();
        z[MIC_OFFSET..MIC_OFFSET + 16].fill(0);
        // only the EAPOL frame itself counts (some drivers pad)
        let n = 4 + u16::from_be_bytes([raw[2], raw[3]]) as usize;
        if n > z.len() {
            return false;
        }
        let m = crate::crypto::mic(kck, &z[..n]);
        // constant-time compare
        m.iter().zip(&raw[MIC_OFFSET..MIC_OFFSET + 16]).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
    }
}

/// Key data elements: (tag, body) for IEs, and KDEs (tag 0xdd with an OUI
/// and data type) as ("kde", type, body).
pub enum KeyData<'a> {
    Ie(u8, &'a [u8]),
    /// OUI 00-0f-ac, data type, body after the type
    Kde(u8, &'a [u8]),
    Padding,
}

pub fn key_data(d: &[u8]) -> Vec<KeyData<'_>> {
    let mut v = Vec::new();
    let mut i = 0;
    while i + 2 <= d.len() {
        let (t, l) = (d[i], d[i + 1] as usize);
        if t == 0xdd && l == 0 {
            // padding starts here
            v.push(KeyData::Padding);
            break;
        }
        let Some(body) = d.get(i + 2..i + 2 + l) else { break };
        if t == 0xdd && l >= 4 && body[..3] == [0x00, 0x0f, 0xac] {
            v.push(KeyData::Kde(body[3], &body[4..]));
        } else {
            v.push(KeyData::Ie(t, body));
        }
        i += 2 + l;
    }
    v
}
