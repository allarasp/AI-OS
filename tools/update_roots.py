#!/usr/bin/env python3
"""Fetch Mozilla's trusted root certificates (curl's extract of the NSS
store, https://curl.se/docs/caextract.html) and pack them for the kernel:
kernel/certs/roots.bin = repeated [u16 name length][name][u16 DER length][DER].
The data is the Mozilla CA list (MPL 2.0)."""
import base64
import re
import struct
import sys
import urllib.request

URL = "https://curl.se/ca/cacert.pem"
pem = urllib.request.urlopen(URL, timeout=30).read().decode()
out = bytearray()
n = 0
for m in re.finditer(r"\n([^\n]+)\n=+\n(?:#[^\n]*\n)*-----BEGIN CERTIFICATE-----\n(.*?)-----END CERTIFICATE-----", pem, re.S):
    name = m.group(1).strip().encode()[:200]
    der = base64.b64decode("".join(m.group(2).split()))
    out += struct.pack("<H", len(name)) + name + struct.pack("<H", len(der)) + der
    n += 1
date = re.search(r"Certificate data from Mozilla as of: (.*)", pem)
open("kernel/certs/roots.bin", "wb").write(out)
print(f"{n} roots, {len(out)} bytes ({date.group(1) if date else 'date unknown'})")
