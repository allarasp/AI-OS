# Wi-Fi (native, Intel M.2 card in the EliteDesk)

The EliteDesk 800 G2 DM's Wi-Fi is an M.2 card; HP fitted either the Intel
Dual Band Wireless-AC 8260 (2x2, PCI 8086:24f3) or the 3165 (1x1,
8086:3165/3166). Both are driven by Intel's "mvm" firmware interface, so one
driver covers both. To confirm on the machine: `pci` lists it.

## Layers

| Layer | Where | State |
|---|---|---|
| WPA2-Personal supplicant: PSK, PTK, EAPOL-Key MIC, 4-way and group key handshakes, AES key unwrap, downgrade check | `wlan/` (no_std crate, host-tested) | done 2026-12-09 |
| 802.11 frames: scan results (beacon/probe response, RSN), authentication, association, deauthentication, Ethernet <-> 802.11 data | `wlan/src/frames.rs` | done 2026-12-09 |
| Firmware file: TLV container (init, runtime, WoWLAN images, capability and API flags) | kernel | format checked on `iwlwifi-8000C-36.ucode` (core 33, ends exactly at the file end) |
| PCIe transport: NIC init, command queue and TX rings (TFDs), RX ring, interrupts, firmware upload with the service DMA channel, ALIVE | kernel `drivers/iwl/` | needs the card |
| Firmware commands: NVM (MAC address, channels, HT), PHY configuration and calibration, MAC/PHY contexts, binding, scan (UMAC), station and key installation, TX | kernel | needs the card |
| Link: data frames through smoltcp as a second interface (Ethernet first when it has a link), DHCP | kernel `net/` | needs the card |
| Settings: network list, password, auto-connect; the PSK (not the passphrase) stored like the Claude key | `ui/apps/settings.rs` | after the link |

Data frames are encrypted and decrypted by the card (CCMP keys installed
with the station key command), so no software CCMP is needed.

## Tests

`cargo test --release --features std` in `wlan/` (in `tools/test_all.sh`):
PSK and PRF against IEEE 802.11 Annex J, AES key wrap against RFC 3394, and
the whole 4-way handshake plus a group rekey against an independent
authenticator written in Python from the standard
(`wlan/tests/gen_vectors.py`, using hashlib and cryptography's key wrap):
the supplicant must answer byte for byte. Refused: a tampered message 3, a
wrong passphrase, a replayed message 3 or group message, and a message 3
whose RSN element differs from the beacon's (downgrade).

QEMU has no Intel Wi-Fi device, so everything below the supplicant is
developed on the EliteDesk with `make deploy` (rollback on a crash), one
verified step at a time: identify the card, upload the firmware and get
ALIVE, read the NVM, scan, then connect.

## Firmware

`iwlwifi-8000C-36.ucode` (8260) and `iwlwifi-7265D-29.ucode` (3165) from
linux-firmware (`intel/iwlwifi/`), licence "Redistributable" (Intel's
iwlwifi firmware licence: binary redistribution without modification; no
reverse engineering). It is not built into the kernel: AI-OS keeps it in
`/aios/firmware/` on the SSD (copied once with `tools/aios put`, or fetched
by AI-OS itself over HTTPS from linux-firmware when Ethernet is up).

## Not yet

WPA3-Personal (SAE; most routers offer WPA2/WPA3 transition mode, which
WPA2 joins), protected management frames, Enterprise (802.1X), 5 GHz DFS
channels, roaming, power saving, access-point mode.
