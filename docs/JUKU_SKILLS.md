# What Juku should know and may use

Every feature of AI-OS that a person can use is something Juku should be
able to explain, and maybe operate. This list keeps that in step with the
system: each new app, setting, command or tool gets an entry, and the
entry says what Juku must learn and what it may do.

How it is kept (see CLAUDE.md):
- When a user-visible feature lands, add or update its entry in the same
  commit.
- Three questions per entry: **teach** (facts and examples for its
  training data, `engine/data/`), **tool** (a function Juku may call, with
  its bounds), **permission** (allowed / ask the user first / never).
- When a part is done, mark it done in the entry. Delete the entry only
  when the feature is gone.
- Secrets never reach Juku: the Wi-Fi keys folder is already closed to
  its tools (`fs::is_private`).

Where Juku stands today: 10 tools (`kernel/src/ai/tools.rs`):
`get_self_model`, `get_telemetry`, `run_benchmark`, `run_experiment`,
`set_tunable` (bounded, journaled), `list_files`, `read_file`, `write_file`,
`open_app`, `read_log`. Facts: `engine/data/aios_facts.txt` (29 lines);
skills: `engine/data/os_skills/` (172 training examples).

## Waiting to be taught or built

### Wi-Fi (2026-12-10)
- **Teach**: commands `wifi`, `wifi scan`, `wifi connect [network]`,
  `wifi disconnect`, `wifi ping [ip]`, `wifi networks`, `wifi join`,
  `wifi forget`; Settings > Wi-Fi; automatic connect at start and after a
  lost link; Wi-Fi takes over the network when Ethernet has no link; only
  a key derived from the password is stored, never the password. Today
  Juku's facts and examples say nothing about Wi-Fi.
- **Tool** `get_network_status` (read-only): uplink (Ethernet or Wi-Fi),
  address, gateway, Wi-Fi signal, rate, traffic counters. Allowed.
- **Tool** `wifi_connect` / `wifi_disconnect` to saved networks: ask the
  user first (it can drop the user's connection).
- **Never**: passwords or keys (the folder is closed to Juku), joining a
  new network, `wifi uplink test`.

### Settings (2026-12-10)
- **Teach**: the sections (Keyboard, Mouse, Date & time, Display,
  Network, Wi-Fi, Juku, System) and what each changes.
- **Tool** `set_setting` with an allowlist (keyboard layout, time zone,
  mouse speed, `wifi_auto`): ask the user first; through `config::set` so
  it is saved and applied like a click.
- **Never**: revoking remote pairing, restart or shutdown without the
  user's explicit request.

### Network diagnostics
- **Teach**: `net`, `ping`, `fetch`, what DHCP, gateway and DNS mean, how
  to read the diagnosis line.
- **Tool** `ping` (read-only, rate-limited): allowed.

### Remote development (dev aids)
- **Teach**: what `tools/aios` is, pairing, hot deploy and rollback, so
  Juku can explain them.
- **Never**: `tap`, `keys`, deploy, persist (they act as the user or
  replace the system).

### Learning Center and episodes
- **Teach**: what the Learning Center shows, `llm episodes`, how learning
  is gated (so Juku can explain its own learning honestly).

## Done

(entries move here with the date when taught and the tools exist)
