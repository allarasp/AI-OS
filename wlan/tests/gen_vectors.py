#!/usr/bin/env python3
"""Independent reference for the WPA2-PSK handshake tests: an authenticator
written from IEEE 802.11-2020 12.7 with Python's hashlib/hmac and
cryptography's AES key wrap. Writes tests/handshake.txt (key=hex lines):
the AP's messages and the exact replies a correct supplicant must send."""
import hashlib
import hmac
import os
import struct
from cryptography.hazmat.primitives.keywrap import aes_key_wrap

ssid, passphrase = b"AIOS-test", b"correct horse battery staple"
aa = bytes.fromhex("021122334455")      # AP
spa = bytes.fromhex("02aabbccddee")     # station
anonce = hashlib.sha256(b"anonce").digest()
snonce = hashlib.sha256(b"snonce").digest()
gtk1 = hashlib.sha256(b"gtk1").digest()[:16]
gtk2 = hashlib.sha256(b"gtk2").digest()[:16]
rsn = bytes.fromhex("30140100000fac040100000fac040100000fac020000")

pmk = hashlib.pbkdf2_hmac("sha1", passphrase, ssid, 4096, 32)


def prf(k, label, data, n):
    out, i = b"", 0
    while len(out) < n:
        out += hmac.new(k, label + b"\0" + data + bytes([i]), hashlib.sha1).digest()
        i += 1
    return out[:n]


ptk = prf(pmk, b"Pairwise key expansion", min(aa, spa) + max(aa, spa) + min(anonce, snonce) + max(anonce, snonce), 48)
kck, kek, tk = ptk[:16], ptk[16:32], ptk[32:]


def eapol_key(info, key_len, replay, nonce, data, kck=None, rsc=bytes(8), version=2):
    body = struct.pack(">BHHQ", 2, info, key_len, replay) + nonce + bytes(16) + rsc + bytes(8) + bytes(16) + struct.pack(">H", len(data)) + data
    f = bytes([version, 3]) + struct.pack(">H", len(body)) + body
    if kck is not None:
        mic = hmac.new(kck, f, hashlib.sha1).digest()[:16]
        f = f[:81] + mic + f[97:]
    return f


def pad(d):
    if len(d) % 8 or len(d) < 16:
        d += b"\xdd" + bytes((8 - (len(d) + 1) % 8) % 8)
    return d


def gtk_kde(idx, key):
    return bytes([0xdd, 6 + len(key), 0x00, 0x0f, 0xac, 0x01, idx, 0]) + key


V2, PAIR, INST, ACK, MIC, SEC, ENC = 2, 1 << 3, 1 << 6, 1 << 7, 1 << 8, 1 << 9, 1 << 12
rsc = bytes.fromhex("0500000000000000")
out = {
    "ssid": ssid, "passphrase": passphrase, "pmk": pmk, "aa": aa, "spa": spa, "snonce": snonce,
    "rsn": rsn, "tk": tk, "gtk1": gtk1, "gtk2": gtk2, "rsc": rsc,
    "msg1": eapol_key(V2 | PAIR | ACK, 16, 1, anonce, b""),
    "msg2": eapol_key(V2 | PAIR | MIC, 0, 1, snonce, rsn, kck),
    "msg3": eapol_key(V2 | PAIR | INST | ACK | MIC | SEC | ENC, 16, 2, anonce, aes_key_wrap(kek, pad(rsn + gtk_kde(1, gtk1))), kck, rsc),
    "msg4": eapol_key(V2 | PAIR | MIC | SEC, 0, 2, bytes(32), b"", kck),
    "group1": eapol_key(V2 | ACK | MIC | SEC | ENC, 16, 3, bytes(32), aes_key_wrap(kek, pad(gtk_kde(2, gtk2))), kck, rsc),
    "group2": eapol_key(V2 | MIC | SEC, 0, 3, bytes(32), b"", kck),
}
# a message 3 with a different RSN element (a downgrade attempt)
tkip = bytes.fromhex("30140100000fac020100000fac020100000fac020000")
out["msg3_downgrade"] = eapol_key(V2 | PAIR | INST | ACK | MIC | SEC | ENC, 16, 2, anonce, aes_key_wrap(kek, pad(tkip + gtk_kde(1, gtk1))), kck, rsc)
path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "handshake.txt")
with open(path, "w") as f:
    for k, v in out.items():
        f.write(f"{k}={v.hex()}\n")
print("wrote", path)
