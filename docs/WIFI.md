# Wi-Fi (native, Intel M.2 card in the EliteDesk)

The EliteDesk's Wi-Fi card, read from the machine on 2026-12-10 (`pci`):
**Intel Dual Band Wireless-AC 3168** (PCI 8086:24fb at 01:00.0; 1x1
802.11ac, 2.4 and 5 GHz; its Bluetooth part is a USB device). It belongs to
Intel's 7000 family and is driven through the "mvm" firmware interface, the
same one as the 3165, 7265 and 8260, so the driver can cover those later.

## Layers

| Layer | Where | State |
|---|---|---|
| WPA2-Personal supplicant: PSK, PTK, EAPOL-Key MIC, 4-way and group key handshakes, AES key unwrap, downgrade check | `wlan/` (no_std crate, host-tested) | done 2026-12-09 |
| 802.11 frames: scan results (beacon/probe response, RSN), authentication, association, deauthentication, Ethernet <-> 802.11 data | `wlan/src/frames.rs` | done 2026-12-09 |
| Firmware file: TLV container (init, runtime, WoWLAN images, capability and API flags) | kernel | format checked on `iwlwifi-3168-29.ucode` (core 26, 1 MB, ends exactly at the file end) |
| Step 1: find the card, register access, hardware revision, power-up (APM), RF-kill state; `wifi` command | kernel `drivers/iwl.rs` | verified on the EliteDesk 2026-12-10: revision 0x220, MAC clock ready in 60 us, radio enabled |
| Step 2: ownership, NIC init with the radio configuration from PHY_SKU, RX ring, TX ring bases, shadow registers, INIT image uploaded through the service DMA channel, ALIVE; `wifi start` | kernel `drivers/iwl.rs` | verified 2026-12-10: 3 sections (315 KB) in 2.2 ms, ALIVE status 0xCAFE 3 ms after release, firmware 29.0bd893f3 |
| Step 3: scheduler start, command queue 0 (FIFO 7) with TFDs, host commands, responses from the RX ring (several packets per buffer, buffers recycled), NVM read (NVM_ACCESS_CMD), MAC address | kernel `drivers/iwl.rs` | verified 2026-12-10: 13 sections read in 1 ms, NVM version 0xd05, the card's MAC address |
| Step 4: INIT image: Bluetooth coexistence (BT_CONFIG), NVM, TX antennas, PHY configuration with the INIT calibration triggers, calibration results (CALIB_RES_NOTIF_PHY_DB) until INIT_COMPLETE; then the runtime image: antennas, the results back (PHY_DB_CMD: config, non-channel, PAPD and TX power groups), PHY configuration, coexistence | kernel `drivers/iwl.rs` | verified 2026-12-10: calibration in 17 ms (15 results), runtime firmware configured, 85 ms for the whole bring-up |
| Step 5: passive LMAC scan (SCAN_OFFLOAD_REQUEST_CMD; this firmware has no UMAC scan capability), 2.4 GHz 1-13 and 5 GHz 36-64, 100-132; beacons from REPLY_RX_PHY_CMD + REPLY_RX_MPDU_CMD parsed by `wlan::frames::parse_bss`; `wifi scan` | kernel `drivers/iwl.rs` | verified 2026-12-10: 30 channels in 3.6 s, 6 networks on 2.4 and 5 GHz with signal and security. Passive: the card transmits nothing |
| Step 6a: the rest of Intel's runtime bring-up (smart FIFO, DQA, auxiliary station with its queue, 3 PHY contexts, device power, regulatory domain via MCC_UPDATE), then PHY context on the AP's channel, MAC context (BSS station), binding, per-MAC power, the AP as station 1 with TX queue 4 (VO FIFO), a time event for air time, an open-system authentication frame (TX_CMD v6 + scheduler byte count); `wifi connect [network]` | kernel `drivers/iwl.rs` | verified 2026-12-10: TX status 1 with no retries, the access point's answer after 2 ms |
| Step 6b-c: association request (WPA2-PSK/CCMP RSN element), time quota for the binding, the 4-way handshake with `wlan::supplicant` (EAPOL as data frames on queue 4), pairwise and group keys into the card (ADD_STA_KEY v1), deauthentication when the session ends | kernel `drivers/iwl.rs` | verified 2026-12-10: associated in 3 ms, handshake complete in 29 ms with the downgrade check on, 2 keys installed |
| Step 6d: the card stays up after the handshake; MAC context associated with the DTIM timing of the next beacon; data frames encrypted by the card (TX command with the pairwise key, CCMP header and packet number from the host) and decrypted by it (the host checks the MIC status and the packet number per TID and for group frames; unprotected frames other than EAPOL are dropped); group rekeys through the supplicant; a separate smoltcp interface with its own DHCP lease (`net/wlan.rs`), so Ethernet is never disturbed; `wifi ping`, `wifi disconnect` | kernel `drivers/iwl.rs`, `net/wlan.rs` | verified 2026-12-10: DHCP lease over Wi-Fi, gateway pings 4/4 in 4 ms, pings from another LAN machine answered, 154 s with no failed TX, no missed beacons |
| Step 7a: rate control on the host (LQ_CMD table, the current rate first then each lower one, walked by the firmware on retries; every 40 frames or second: down on failures or retries, up when nearly every frame goes through at once, no probing up for 10 s after a step down), HT one stream 20 MHz (HT capabilities in the association request, MCS 0-7, short guard interval), block-ack requests declined (no aggregation yet) | kernel `drivers/iwl.rs` | verified 2026-12-10: started at MCS3, settled at MCS5 (52 Mbit/s) under load, 299/300 large pings, no failed TX |
| Step 7b: Wi-Fi as the main route: when Ethernet has no link the main stack moves to the Wi-Fi link (its MAC address, a new DHCP lease) and back when the cable returns; the side interface stands aside meanwhile. `wifi uplink test N` forces it for N seconds | kernel `net/mod.rs` | verified 2026-12-10: lease in 24 ms, HTTPS to example.com over Wi-Fi (certificate verified), the dev port reachable at the Wi-Fi address, back on Ethernet after the test |
| Step 7c: automatic connect at start (3 s after boot) and after a lost link (backoff 30 s doubling to 10 min; `wifi disconnect` stops it until `wifi connect`); the channel each network was joined on is remembered, so a connect scans one channel (0.1 s) instead of all (3.6 s); the card is stopped (with a deauthentication) before a hot deploy | kernel `drivers/iwl.rs`, `sys/kexec.rs` | verified 2026-12-10: connected 299 ms after the automatic start |
| Step 7d: Settings, Wi-Fi: status and address, disconnect, scan, automatic connect on/off (`wifi_auto`), saved networks (connect, forget), networks from the last scan with Join and a masked password field (the password is wiped from memory after use; only the derived key is stored) | `ui/apps/settings.rs` | verified 2026-12-10 on the EliteDesk |
| Next: A-MPDU aggregation (block-ack sessions) for speed, 40 MHz and 802.11ac (VHT) on 5 GHz, WPA3 (SAE), roaming between access points | kernel | later |
| Settings: network list, password, auto-connect; the PSK (not the passphrase) stored, never the passphrase itself | `ui/apps/settings.rs` | after the link |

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

## What step 2 taught

Each of these failed on the real card before it worked, so each is needed:

- The PCIe root port above the card (00:1c.0) had bus mastering off, so
  the card's DMA reads never reached memory. AI-OS now turns it on.
- After each chunk, both CSR_INT and the FH interrupt status (0x010) must
  be acknowledged. Otherwise the "upload done" bit reappears at once and
  the next chunk is not waited for.
- DMA memory is reserved at boot, when the card is found: once the model
  is loaded, nothing may be left below 4 GB.
- Without the radio configuration (PHY_SKU written into HW_IF_CONFIG), the
  TX ring bases and the shadow registers, the firmware still answers
  ALIVE, but with status 0xDEAD and error 0x1044 in its error table.

## What step 6a taught

- Sending the time event before the rest of Intel's runtime bring-up made
  the firmware's watchdog fire (NMI_INTERRUPT_WDG). What was missing: smart
  FIFO (SF_CFG, sent first), DQA, the auxiliary station, the PHY contexts,
  device and per-MAC power, and the regulatory update (MCC). With them in
  Linux's order, the time event starts at once.
- Command sizes must be exact: per-MAC power is 40 bytes, the time event
  36. The firmware asserts on a wrong size (error 0x1034).
- The firmware's error table (address from ALIVE) names the failure and the
  last host command; `wifi` errors now print it.

## Firmware

`iwlwifi-3168-29.ucode` (version 29.0bd893f3.0) from linux-firmware
(`intel/iwlwifi/`), listed in its WHENCE file as "Redistributable. See
LICENCE.iwlwifi_firmware" (the licence text itself is still to be read
before AI-OS fetches the file). It is not built into the kernel: AI-OS keeps it in
`/aios/firmware/` on the SSD (copied once with `tools/aios put`, or fetched
by AI-OS itself over HTTPS from linux-firmware when Ethernet is up).

## Not yet

WPA3-Personal (SAE; most routers offer WPA2/WPA3 transition mode, which
WPA2 joins), protected management frames, Enterprise (802.1X), 5 GHz DFS
channels, roaming, power saving, access-point mode.
