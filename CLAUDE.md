# AI-OS: notes for Claude Code

From-scratch AI-native OS in Rust (`no_std`, UEFI, x86-64). Target machine:
HP EliteDesk 800 G3 Mini (i5-7500, Q270, I219-LM, xHCI). See
`docs/ARCHITECTURE.md` for the design and `docs/ROADMAP.md` for the plan.

## Build and test (WSL, no sudo/KVM)

- `make` builds `kernel/target/x86_64-unknown-uefi/release/aios.efi`,
  `build/esp.img` and `build/aios.iso`. `make kernel` builds only the EFI image.
- QEMU/OVMF/xorriso live in `~/.local/aios-tools` (TCG, no KVM: boots take
  ~10 s of wall time).
- `tools/harness.py --cmd status --cmd hw` boots the ISO headless, types
  commands, writes screenshots + `serial.log` to `build/test/`.
- Regression suite, run before pushing:
  `make iso && tools/test_ai.sh && python3 tools/test_install.py && tools/test_remote.sh`
- Never `pkill -f <pattern>` where the pattern also appears in your own
  command line (it kills the shell). Use `pgrep -ax qemu-system-x86` and kill
  by PID.

## The real machine (remote development)

`tools/aios` talks to AI-OS on port 7700 (pairing token in
`~/.config/aios/devices.json`; `AIOS_HOST` overrides the default machine).

- `tools/aios info` — build, generation, uptime, AI/network state
- `tools/aios run <cmd>` — run an AI-OS shell command, get the cards as text
- `tools/aios ask <prompt>` — talk to the on-device Claude agent and wait
- `tools/aios shot out.png` — screenshot (then Read the PNG to look at it)
- `tools/aios log [N]`, `tools/aios model`, `tools/aios feed --since N --wait S`
- `tools/aios keys 'text\n'` — type into the UI
- `make deploy` — build and hot-boot the new kernel from RAM (~2 s). The disk
  image is untouched: a crash reboots into it (rollback) and
  `tools/aios crash` returns the panic message. A power cycle also returns to
  the disk image.
- Pairing (`tools/aios pair <ip>`) needs the 6-digit code from the AI-OS
  screen: ask the user to read it out.

Deployed builds are for testing; updating the disk image still means
reflashing (until the native NVMe/AHCI driver lands, see the roadmap).

## Conventions

- Hardware access goes through bounded, journaled tunables (`sys::tune`);
  the AI must never get a path around them.
- The `Handoff` struct in `sys/kexec.rs` is an ABI between kernel versions:
  only append fields.
- The dev protocol (`net/devd.rs`) and `tools/aios` must stay compatible.
- Commit messages end with the Co-Authored-By line from the session.
