# To do: the smaller things

Small jobs that big jobs leave behind, so they are not forgotten. Big
plans and their order live in [ROADMAP.md](ROADMAP.md); this list is for
the follow-ups, gaps and known rough edges.

How it is kept (see CLAUDE.md):
- Read before designing or starting a larger job: something here may
  belong in it.
- When a job leaves a loose end, add one line: what, why, where it came
  from (date or commit).
- When an item is done, delete it (the commit message says so; git keeps
  the history). If it grows into a project, move it to ROADMAP.md.
- Never write secrets here: no passwords, keys, network names, addresses.

## Wi-Fi ([WIFI.md](WIFI.md))

- **A-MPDU aggregation** (the biggest speed gain): TX block-ack sessions
  as initiator (ADDBA request, aggregation queues in the scheduler) and RX
  sessions (accept the AP's ADDBA, reorder buffer). Today requests are
  declined and every frame goes alone. (2026-12-10, step 7)
- **A speed test**: `wifi speed` (TCP download over Wi-Fi from the LAN and
  from the internet) to measure aggregation and rate control. (2026-12-10)
- **40 MHz and 802.11ac (VHT 80 MHz)** on 5 GHz. (2026-12-10)
- **Link loss**: missed-beacon notifications are only counted; after N in
  a row, treat the link as lost and reconnect. Test the reconnect path
  (backoff) on purpose. (2026-12-10)
- **Roaming**: the home network has two access points (2.4 GHz channels 6
  and 11); join the strongest, move when the signal gets weak. (2026-12-10)
- **Group rekey** not yet seen live (routers rekey about hourly): check
  after a long run that `wifi` still passes traffic. (2026-12-10)
- **Power saving**: the card runs without power save (CAM); measure the
  watts, then try firmware power management. (2026-12-10)
- **Scan while connected** ends the link today; needs a background scan
  (scan with the aux station while the MAC context stays). (2026-12-10)
- **Active scan** (probe requests) to find hidden networks. (2026-12-10)
- **Rate ladder** ignores the AP's supported/basic rate set and the CCK
  rates 2, 5.5, 11 Mbit/s. (2026-12-10)
- **Regulatory**: the MCC answer prints domain "00" and status 0x4 for
  "EE": check the response format (v1 vs v8). (2026-12-10)
- **WPA3-Personal (SAE)** with protected management frames (802.11w).
- **`wifi join` in the shell** cannot take network names with spaces (the
  Settings window can). (2026-12-10)
- **Firmware**: read LICENCE.iwlwifi_firmware; then let AI-OS fetch
  `iwlwifi-3168-29.ucode` itself over HTTPS instead of `tools/aios put`.

## Hardware

- **NVMe driver** (ROADMAP "Later").
- **Bluetooth / BLE**: the AC 3168 also has Bluetooth 4.2 (a USB device
  behind the xHCI; needs Intel's Bluetooth firmware loading), then BLE.
  Coexistence with Wi-Fi is already configured (BT_CONFIG). (2026-12-10)

## UI and apps

- **Fonts**: network names in non-Latin scripts show as "????" in
  Settings > Wi-Fi; the font needs more glyphs. (2026-12-10)
- **Settings > Wi-Fi**: the found-networks list shows only the rows that
  fit; make the section scroll. (2026-12-10)
- **Juku's greeting** says "Juku has no model loaded yet" even when the
  model is loaded (seen on the EliteDesk 2026-12-10).

## Development tools

- **`tools/aios`**: one tunnel per machine address; reaching the machine
  at its Wi-Fi address through the tunnel needs a second port or a
  per-host tunnel. (2026-12-10)
- **`tools/aios tap`** as a shortcut for `run "tap X Y"`. (2026-12-10)
