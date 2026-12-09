//! WPA2-Personal supplicant: the station's side of the 4-way handshake and
//! the group key handshake (802.11-2020 12.7.6, 12.7.7) for CCMP. Pure
//! state machine: the driver feeds it EAPOL frames and carries out the
//! events (send a frame, install a key in the card).

use crate::crypto::{self, Ptk};
use crate::eapol::*;
use crate::frames::Mac;
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// send this EAPOL frame to the AP (ethertype 0x888e)
    Send(Vec<u8>),
    /// the pairwise temporal key (CCMP) for unicast frames
    InstallPairwise([u8; 16]),
    /// a group key for broadcast/multicast frames, with its index and the
    /// receive sequence counter to start from
    InstallGroup { index: u8, key: Vec<u8>, rsc: [u8; 8] },
    /// the 4-way handshake completed: the link is secure
    Connected,
    /// a frame was rejected (bad MIC, replay, mismatch): it is ignored
    Rejected(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Waiting,
    Msg1Seen,
    Done,
}

pub struct Supplicant {
    pmk: [u8; 32],
    own: Mac,
    ap: Mac,
    /// our RSN element as sent in the association request
    own_rsn: Vec<u8>,
    /// the AP's RSN element from its beacon / probe response (whole IE)
    ap_rsn: Option<Vec<u8>>,
    anonce: [u8; 32],
    snonce: [u8; 32],
    ptk: Option<Ptk>,
    replay: Option<u64>,
    state: State,
}

impl Supplicant {
    pub fn new(pmk: [u8; 32], own: Mac, ap: Mac, own_rsn: Vec<u8>, ap_rsn: Option<Vec<u8>>) -> Self {
        Supplicant { pmk, own, ap, own_rsn, ap_rsn, anonce: [0; 32], snonce: [0; 32], ptk: None, replay: None, state: State::Waiting }
    }

    pub fn connected(&self) -> bool {
        self.state == State::Done
    }

    fn fresh(&self, replay: u64) -> bool {
        self.replay.map(|r| replay > r).unwrap_or(true)
    }

    /// Handle an EAPOL frame from the AP. `snonce` must be 32 fresh random
    /// bytes (used only if this frame starts a handshake).
    pub fn on_eapol(&mut self, raw: &[u8], snonce: &[u8; 32]) -> Vec<Event> {
        let Some(k) = KeyFrame::parse(raw) else {
            return alloc::vec![Event::Rejected("not an RSN EAPOL-Key frame")];
        };
        if k.info & KI_VERSION_MASK != KI_VERSION_2 {
            return alloc::vec![Event::Rejected("unsupported key descriptor version")];
        }
        let pairwise = k.info & KI_PAIRWISE != 0;
        let has_mic = k.info & KI_MIC != 0;
        if k.info & KI_ACK == 0 || k.info & KI_REQUEST != 0 {
            return alloc::vec![Event::Rejected("not a message from the authenticator")];
        }
        match (pairwise, has_mic) {
            (true, false) => self.msg1(&k, snonce),
            (true, true) => self.msg3(raw, &k),
            (false, true) => self.group(raw, &k),
            _ => alloc::vec![Event::Rejected("unexpected EAPOL-Key frame")],
        }
    }

    fn msg1(&mut self, k: &KeyFrame, snonce: &[u8; 32]) -> Vec<Event> {
        if !self.fresh(k.replay) && self.state == State::Done {
            return alloc::vec![Event::Rejected("replayed message 1")];
        }
        // a retransmitted message 1 keeps the same SNonce
        if self.state != State::Msg1Seen || k.nonce != self.anonce {
            self.snonce = *snonce;
        }
        self.anonce = k.nonce;
        let ptk = crypto::ptk(&self.pmk, &self.ap, &self.own, &self.anonce, &self.snonce);
        let m2 = KeyFrame { version: k.version, info: KI_VERSION_2 | KI_PAIRWISE | KI_MIC, key_len: 0, replay: k.replay, nonce: self.snonce, iv: [0; 16], rsc: [0; 8], mic: [0; 16], data: self.own_rsn.clone() };
        let f = m2.build_signed(&ptk.kck);
        self.ptk = Some(ptk);
        self.state = State::Msg1Seen;
        alloc::vec![Event::Send(f)]
    }

    fn unwrap_data(&self, k: &KeyFrame) -> Option<Vec<u8>> {
        let ptk = self.ptk.as_ref()?;
        if k.info & KI_ENCRYPTED == 0 {
            return None;
        }
        crypto::aes_unwrap(&ptk.kek, &k.data)
    }

    fn gtk_event(data: &[u8], rsc: [u8; 8]) -> Option<Event> {
        key_data(data).into_iter().find_map(|e| match e {
            // GTK KDE: key id (bits 0-1), Tx bit, reserved byte, the key
            KeyData::Kde(1, b) if b.len() >= 2 + 16 => Some(Event::InstallGroup { index: b[0] & 3, key: b[2..].to_vec(), rsc }),
            _ => None,
        })
    }

    fn msg3(&mut self, raw: &[u8], k: &KeyFrame) -> Vec<Event> {
        let Some(ptk) = self.ptk.clone() else {
            return alloc::vec![Event::Rejected("message 3 before message 1")];
        };
        if k.info & (KI_INSTALL | KI_SECURE) != (KI_INSTALL | KI_SECURE) {
            return alloc::vec![Event::Rejected("message 3 without install/secure")];
        }
        if !KeyFrame::verify(raw, &ptk.kck) {
            return alloc::vec![Event::Rejected("message 3: bad MIC")];
        }
        if k.nonce != self.anonce {
            return alloc::vec![Event::Rejected("message 3: ANonce differs from message 1")];
        }
        if !self.fresh(k.replay) && self.state == State::Done {
            return alloc::vec![Event::Rejected("replayed message 3")];
        }
        let Some(data) = self.unwrap_data(k) else {
            return alloc::vec![Event::Rejected("message 3: key data does not decrypt")];
        };
        // downgrade protection: the RSN element must be the one the AP
        // advertised in its beacon
        if let Some(ap_rsn) = &self.ap_rsn {
            let rsn = key_data(&data).into_iter().find_map(|e| match e {
                KeyData::Ie(48, b) => Some(b),
                _ => None,
            });
            if rsn != Some(&ap_rsn[2..]) {
                return alloc::vec![Event::Rejected("message 3: RSN element differs from the beacon")];
            }
        }
        self.replay = Some(k.replay);
        let m4 = KeyFrame { version: k.version, info: KI_VERSION_2 | KI_PAIRWISE | KI_MIC | KI_SECURE, key_len: 0, replay: k.replay, nonce: [0; 32], iv: [0; 16], rsc: [0; 8], mic: [0; 16], data: Vec::new() };
        let mut ev = alloc::vec![Event::Send(m4.build_signed(&ptk.kck)), Event::InstallPairwise(ptk.tk)];
        ev.extend(Self::gtk_event(&data, k.rsc));
        self.state = State::Done;
        ev.push(Event::Connected);
        ev
    }

    fn group(&mut self, raw: &[u8], k: &KeyFrame) -> Vec<Event> {
        let Some(ptk) = self.ptk.clone().filter(|_| self.state == State::Done) else {
            return alloc::vec![Event::Rejected("group key before the 4-way handshake")];
        };
        if !KeyFrame::verify(raw, &ptk.kck) {
            return alloc::vec![Event::Rejected("group message 1: bad MIC")];
        }
        if !self.fresh(k.replay) {
            return alloc::vec![Event::Rejected("replayed group message")];
        }
        let Some(ev) = self.unwrap_data(k).and_then(|d| Self::gtk_event(&d, k.rsc)) else {
            return alloc::vec![Event::Rejected("group message 1 without a GTK")];
        };
        self.replay = Some(k.replay);
        let m2 = KeyFrame { version: k.version, info: KI_VERSION_2 | KI_MIC | KI_SECURE, key_len: 0, replay: k.replay, nonce: [0; 32], iv: [0; 16], rsc: [0; 8], mic: [0; 16], data: Vec::new() };
        alloc::vec![Event::Send(m2.build_signed(&ptk.kck)), ev]
    }
}
