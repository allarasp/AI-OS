# AI-OS: notes for Claude Code

From-scratch AI-native OS in Rust (`no_std`, UEFI, x86-64). The user's
machine (verified live): **HP EliteDesk 800 G2 DM 35W**, i5-6500T (Skylake,
4C/4T, 2.5/3.1 GHz), 12 GB DDR4-2133 (8 + 4 GB DIMMs), Intel AC 3168 Wi-Fi (M.2), Intel I219-LM (link is 100 Mbit/s: the
switch/cable side offers no gigabit), Intel xHCI (Dell USB keyboard, USB
mouse), SATA SSD "INTENSO" 120 GB behind AHCI with one 114 GB FAT32
partition holding `\EFI\BOOT\BOOTX64.EFI`. HP GOP offers only 1024x768 but
drives the DP link at the monitor's native 1600x900 through the pipe scaler;
AI-OS switches the plane to 1600x900 at boot (`drivers/igfx.rs`, `gpu`). Usually at 192.168.1.235. See
`docs/ARCHITECTURE.md` for the design and `docs/ROADMAP.md` for the plan.

## Build and test (WSL, no sudo/KVM)

- `make` builds `kernel/target/x86_64-aios/release/aios.efi`,
  `build/esp.img` and `build/aios.iso`. `make kernel` builds only the EFI image.
- QEMU/OVMF/xorriso live in `~/.local/aios-tools` (TCG, no KVM: boots take
  ~10 s of wall time).
- `tools/harness.py --cmd status --cmd hw` boots the ISO headless, types
  commands, writes screenshots + `serial.log` to `build/test/`.
- Regression suite, run before pushing: `tools/test_all.sh` (all must PASS)
- Never `pkill -f <pattern>` where the pattern also appears in your own
  command line (it kills the shell). Use `pgrep -ax qemu-system-x86` and kill
  by PID.

## The real machine (remote development)

`tools/aios` talks to AI-OS on port 7700 (pairing token in
`~/.config/aios/devices.json`; `AIOS_HOST` overrides the default machine).

- `tools/aios info` — build, generation, uptime, AI/network state
- `tools/aios run <cmd>` — run an AI-OS shell command, get the cards as text
- `tools/aios ask <prompt>` — ask Juku (the on-device AI) and wait
- `tools/aios shot out.png` — screenshot (then Read the PNG to look at it)
- `tools/aios log [N]`, `tools/aios model`, `tools/aios feed --since N --wait S`
- `tools/aios keys 'text\n'` — type into the UI
- Away from home: `devices.json` has `"via": "incomecompass-tailscale"` (an
  SSH host alias in `~/.ssh/config`: the IncomeCompass VM, 192.168.1.141 on
  the LAN, reached over Tailscale). When the machine is not directly
  reachable, `tools/aios` (and so `make deploy`/`persist`) tunnels port 7700
  through it on 127.0.0.1:17700 by itself; `--via HOST`/`AIOS_VIA` force it.
- `make deploy` — build and hot-boot the new kernel from RAM (~2.3 s). The
  disk image is untouched: a crash reboots into it (rollback) and
  `tools/aios crash` returns the panic message. Use this for every
  experiment.
- `make persist` — write the kernel to the SSD (native AHCI + FAT32, only
  AI-OS boot files are replaced, verified by read-back) and reboot through
  the firmware (~10 s). Needed for firmware-phase changes (`efi_main`, GOP
  mode, installer). Only persist builds that already ran fine via `make deploy`
  and passed the regression suite: a broken disk image needs a USB reflash.
- UI testing: `tools/aios run "tap X Y"` clicks at screen coordinates (take
  a `shot` first to find them); `tools/aios keys` types into the focused
  window, with `\ue000`-`\ue003` for the arrow keys up/down/left/right and
  `\ue011`-`\ue01c` for F1-F12.
- Wi-Fi: AI-OS joins the saved network by itself 3 s after boot (also after
  each `make deploy`; the old kernel stops the card first). `wifi uplink
  test N` moves the main stack to Wi-Fi for N s (the Ethernet address goes
  silent meanwhile, `tools/aios` reconnects after). Never print or commit
  Wi-Fi passwords, keys, network names or MAC addresses.
- Pairing (`tools/aios pair <ip>`) needs the 6-digit code from the AI-OS
  screen: ask the user to read it out.


## Native AI (`engine/`, see docs/AI_ENGINE.md)

- `engine/` is `no_std` and shared by the kernel and the host tool
  `engine/target/release/aiengine` (`cargo build --release --features std`
  in `engine/`): `gen`, `bench`, `ppl`, `tok`, `train`, `learn`, `ask`,
  `gradcheck`, `mktiny`. Compare against llama.cpp in `~/aios-ref/llama.cpp`
  (model: `~/aios-ref/models/Qwen3-0.6B-Q8_0.gguf`).
- `cargo test --release --features std` in `engine/` (in test_all.sh).
- The kernel target is `kernel/x86_64-aios.json` (hard float; the stock UEFI
  target is soft-float). Kernel code may use f32 freely.
- AI work runs only on claimed cores (`ai::cores`); never block the UI core.

## Notes lists (read and update them; they keep the wider picture)

- `docs/TODO.md`: the smaller jobs and loose ends. Read it before designing
  or starting a larger job. When work leaves a follow-up (like Wi-Fi
  aggregation after rate control), add one line with what, why and the
  date; delete items when done (say so in the commit); move items that grow
  into projects to `docs/ROADMAP.md`.
- `docs/JUKU_SKILLS.md`: what Juku must be taught and may use. Every
  user-visible feature (app, setting, command, tool) gets an entry in the
  same commit: what to teach, which tool with which bounds, and the
  permission (allowed / ask the user / never). Also its line in
  `engine/data/aios_manual.txt` (Juku's built-in manual, retrieved).
- At the end of each larger job, check both lists before committing.

## Conventions

- Hardware access goes through bounded, journaled tunables (`sys::tune`);
  the AI must never get a path around them.
- The `Handoff` struct in `sys/kexec.rs` is an ABI between kernel versions:
  only append fields.
- The dev protocol (`net/devd.rs`) and `tools/aios` must stay compatible.
- Commit messages end with the Co-Authored-By line from the session.
