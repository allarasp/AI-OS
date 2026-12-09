use aios_wlan::crypto;
use aios_wlan::eapol::KeyFrame;
use aios_wlan::frames::{self, Security};
use aios_wlan::supplicant::{Event, Supplicant};
use std::collections::HashMap;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn vectors() -> HashMap<String, Vec<u8>> {
    include_str!("handshake.txt").lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), hex(v))).collect()
}

#[test]
fn psk_and_prf_match_the_standard() {
    // IEEE 802.11 Annex J.4 and J.3 (also checked with Python's hashlib)
    assert_eq!(crypto::psk(b"password", b"IEEE").to_vec(), hex("f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e"));
    assert_eq!(crypto::psk(b"ThisIsAPassword", b"ThisIsASSID").to_vec(), hex("0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af"));
    let mut out = [0u8; 64];
    crypto::prf(&[0x0b; 20], b"prefix", b"Hi There", &mut out);
    assert_eq!(out.to_vec(), hex("bcd4c650b30b9684951829e0d75f9d54b862175ed9f00606e17d8da35402ffee75df78c3d31e0f889f012120c0862beb67753e7439ae242edb8373698356cf5a"));
}

#[test]
fn aes_key_wrap_matches_rfc3394() {
    let kek: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
    let plain = hex("00112233445566778899aabbccddeeff");
    let wrapped = hex("1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5");
    assert_eq!(crypto::aes_wrap(&kek, &plain), wrapped);
    assert_eq!(crypto::aes_unwrap(&kek, &wrapped), Some(plain));
    let mut bad = wrapped.clone();
    bad[5] ^= 1;
    assert_eq!(crypto::aes_unwrap(&kek, &bad), None);
}

fn supplicant(v: &HashMap<String, Vec<u8>>) -> Supplicant {
    let pmk = crypto::psk(&v["passphrase"], &v["ssid"]);
    assert_eq!(pmk.to_vec(), v["pmk"]);
    Supplicant::new(pmk, v["spa"].clone().try_into().unwrap(), v["aa"].clone().try_into().unwrap(), v["rsn"].clone(), Some(v["rsn"].clone()))
}

#[test]
fn four_way_and_group_handshakes_match_an_independent_authenticator() {
    let v = vectors();
    let mut s = supplicant(&v);
    let snonce: [u8; 32] = v["snonce"].clone().try_into().unwrap();
    // message 1 -> exactly the reference message 2
    assert_eq!(s.on_eapol(&v["msg1"], &snonce), vec![Event::Send(v["msg2"].clone())]);
    // message 3 -> message 4, keys installed, connected
    let ev = s.on_eapol(&v["msg3"], &[0; 32]);
    assert_eq!(
        ev,
        vec![
            Event::Send(v["msg4"].clone()),
            Event::InstallPairwise(v["tk"].clone().try_into().unwrap()),
            Event::InstallGroup { index: 1, key: v["gtk1"].clone(), rsc: v["rsc"].clone().try_into().unwrap() },
            Event::Connected
        ]
    );
    assert!(s.connected());
    // a replayed message 3 is refused
    assert!(matches!(s.on_eapol(&v["msg3"], &[0; 32])[..], [Event::Rejected(_)]));
    // group rekey
    assert_eq!(s.on_eapol(&v["group1"], &[0; 32]), vec![Event::Send(v["group2"].clone()), Event::InstallGroup { index: 2, key: v["gtk2"].clone(), rsc: v["rsc"].clone().try_into().unwrap() }]);
    assert!(matches!(s.on_eapol(&v["group1"], &[0; 32])[..], [Event::Rejected(_)]));
}

#[test]
fn tampered_wrong_password_and_downgrade_are_refused() {
    let v = vectors();
    let snonce: [u8; 32] = v["snonce"].clone().try_into().unwrap();
    // a flipped bit in message 3
    let mut s = supplicant(&v);
    s.on_eapol(&v["msg1"], &snonce);
    let mut m3 = v["msg3"].clone();
    let n = m3.len();
    m3[n - 3] ^= 0x40;
    assert!(matches!(s.on_eapol(&m3, &[0; 32])[..], [Event::Rejected(_)]));
    assert!(!s.connected());
    // an RSN element in message 3 that differs from the beacon's
    let mut s = supplicant(&v);
    s.on_eapol(&v["msg1"], &snonce);
    assert_eq!(s.on_eapol(&v["msg3_downgrade"], &[0; 32]), vec![Event::Rejected("message 3: RSN element differs from the beacon")]);
    // the wrong passphrase: message 3's MIC does not verify
    let mut s = Supplicant::new(crypto::psk(b"wrong password", &v["ssid"]), v["spa"].clone().try_into().unwrap(), v["aa"].clone().try_into().unwrap(), v["rsn"].clone(), None);
    s.on_eapol(&v["msg1"], &snonce);
    assert_eq!(s.on_eapol(&v["msg3"], &[0; 32]), vec![Event::Rejected("message 3: bad MIC")]);
}

#[test]
fn eapol_frames_round_trip() {
    let v = vectors();
    for k in ["msg1", "msg2", "msg3", "msg4", "group1", "group2"] {
        let f = KeyFrame::parse(&v[k]).unwrap();
        assert_eq!(f.build(), v[k], "{}", k);
    }
}

#[test]
fn beacon_parse_and_data_frames() {
    // a beacon: header, fixed fields, SSID, rates, DS channel 6, RSN, WMM
    let mut b = vec![0x80, 0, 0, 0];
    b.extend_from_slice(&[0xff; 6]);
    b.extend_from_slice(&[2, 0x11, 0x22, 0x33, 0x44, 0x55]);
    b.extend_from_slice(&[2, 0x11, 0x22, 0x33, 0x44, 0x55]);
    b.extend_from_slice(&[0, 0]);
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&100u16.to_le_bytes());
    b.extend_from_slice(&0x0431u16.to_le_bytes());
    b.extend_from_slice(&[0, 4, b'h', b'o', b'm', b'e']);
    b.extend_from_slice(&[1, 8, 0x82, 0x84, 0x8b, 0x96, 0x0c, 0x12, 0x18, 0x24]);
    b.extend_from_slice(&[50, 4, 0x30, 0x48, 0x60, 0x6c]);
    b.extend_from_slice(&[3, 1, 6]);
    b.extend_from_slice(&frames::Rsn::wpa2_psk_ccmp());
    b.extend_from_slice(&[221, 7, 0x00, 0x50, 0xf2, 0x02, 0x00, 0x01, 0x80]);
    let bss = frames::parse_bss(&b, -51).unwrap();
    assert_eq!((bss.ssid.as_str(), bss.channel, bss.security, bss.wmm, bss.rates.len()), ("home", 6, Security::Wpa2Psk, true, 12));
    let own = [2, 0xaa, 0xbb, 0xcc, 0xdd, 0xee];
    let req = frames::assoc_request(&own, &bss, &frames::Rsn::wpa2_psk_ccmp(), &[], 7);
    assert_eq!(&req[4..10], &bss.bssid);
    // Ethernet -> 802.11 (ToDS) and an AP's FromDS frame -> Ethernet
    let eth: Vec<u8> = [[0xff; 6].as_slice(), &own, &[0x08, 0x06], b"arp payload"].concat();
    let d = frames::data_from_ethernet(&eth, &bss.bssid, true, 1).unwrap();
    assert_eq!((d[0], d[1], &d[26..32]), (0x88, 0x01, &[0xaa, 0xaa, 0x03, 0, 0, 0][..]));
    let mut rx = d.clone();
    rx[1] = 0x02; // FromDS: addr1 = us, addr2 = BSSID, addr3 = source
    rx[4..10].copy_from_slice(&own);
    rx[10..16].copy_from_slice(&bss.bssid);
    rx[16..22].copy_from_slice(&[0x02, 9, 9, 9, 9, 9]);
    let e = frames::ethernet_from_data(&rx).unwrap();
    assert_eq!((&e[..6], &e[6..12], &e[12..14], &e[14..]), (&own[..], &[0x02, 9, 9, 9, 9, 9][..], &[0x08, 0x06][..], &b"arp payload"[..]));
}
