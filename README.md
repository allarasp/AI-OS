# AI-OS

**An AI-native operating system, written from scratch in Rust.** Not Linux, not
BSD, not Windows: its own kernel, its own drivers, its own UI. It boots directly
from UEFI on a bare x86-64 PC, and its primary target is the **HP EliteDesk 800
G3 Mini** (Intel Core i5-7500, Kaby Lake).

The core idea: the AI is the **control plane** of the operating system, not an
app running on top of it. The kernel keeps a complete, machine-readable model of
itself (hardware, live telemetry, every tunable knob with its bounds) and
exposes it to Claude. Claude can reason about the machine and change it, but only
through bounded, journaled, benchmark-verified transactions the kernel enforces.

![AI-OS status](docs/screenshot.png)

## What works today

| Area | Status |
|---|---|
| Boot | Single-image UEFI boot (`BOOTX64.EFI`), hybrid ISO for DVD/USB, ~190 ms from firmware hand-off to UI |
| CPU | Own GDT/TSS/IDT, exception handling, fault-tolerant MSR probing, SSE/AVX state |
| Interrupts & time | LAPIC (xAPIC/x2APIC) + IOAPIC, PIT-calibrated TSC and LAPIC timer |
| Memory | Identity-mapped single address space, PAT write-combining framebuffer, extent allocator, slab heap |
| Discovery | CPUID (features, caches, frequency), ACPI (MADT, MCFG, FADT, HPET, `\_S5`), PCI/PCIe (ECAM), SMBIOS (model, BIOS, DIMMs) |
| Self-model | JSON description of the whole system (`model` command): what the AI sees |
| Tunables | Bounded knobs: timer rate, idle strategy (hlt/mwait/poll), turbo, P-state ratio, Speed Shift (HWP/EPP), HW prefetchers |
| Optimizer | Transactional experiments: snapshot → change → benchmark → keep only measured wins |
| Telemetry | Load, effective MHz (APERF/MPERF), package temperature, RAPL power: real sensors on real hardware |
| UI | Conversational canvas + live self-model panel, anti-aliased text, ~4 ms frames |
| Input | Native xHCI USB 3 host driver + HID boot keyboard (64-byte contexts, BIOS handoff); PS/2 too |
| SMP | All cores via INIT-SIPI trampoline; job system; idle cores in mwait; all-core benchmarks |
| Installer | From the USB stick: add AI-OS alongside an existing OS (non-destructive) or erase a disk (GPT + FAT32 ESP), UEFI boot entry; uses firmware drivers so it works on any NVMe/SATA disk |
| Clocks | TSC calibrated against the ACPI PM timer (PIT and CPUID fallbacks: Kaby Lake firmware may clock-gate the PIT) |
| Config | `key=value` from `\aios\config` on the boot drive and UEFI NVRAM (persists without a disk driver) |
| Network | Intel e1000e / I219-LM driver (polled), smoltcp IPv4: DHCP, DNS, TCP |
| TLS | TLS 1.3 (embedded-tls, ECDSA + RSA). Two trust modes: the Claude API is **pinned** to its two roots (GTS Root R4, ISRG Root X2); the browser trusts the **Mozilla root store** (113 roots, `tools/update_roots.py`). Full chain, validity and hostname checks (all SAN names, RFC 6125 wildcards) |
| Browser | Script-free reader: HTTPS/HTTP, redirects, gzip, HTML parser with reader view (main content, page chrome removed), headings/lists/links/quotes/code, GET forms, DuckDuckGo search from the address bar, back/forward, right-click menu, Ctrl+K asks Claude about the page; `open <url>` from the console; Claude has a `read_web_page` tool |
| Remote development | Port 7700 service for Claude Code on your PC: pair with an on-screen code, run commands, follow the screen, screenshots, logs, and **hot deploy** a new kernel from RAM in ~2 s with automatic rollback if it crashes (`tools/aios`) |
| Display | Native panel resolution on Intel Gen9 graphics: when the firmware only scales a small mode up (HP GOP offers 1024x768 on a 1600x900 monitor), AI-OS resizes the plane and turns the pipe scaler off; `gpu` shows the display engine state |
| Desktop | Compositor with windows (drag, resize, maximize, Alt+Tab), dock, mouse cursor; apps: Claude console, Files, Notes (text editor), Sheets (spreadsheet: formulas, ranges, SUM/AVERAGE/MIN/MAX/COUNT/ROUND/IF, CSV), Paint (brush, shapes, fill, undo, BMP), Calculator, System monitor, Circuits (an original wiring puzzle game); Ctrl+K in Notes and Sheets asks Claude about the document |
| Input | USB HID mice (report descriptors, wheel) and keyboards via the native xHCI driver; layouts US and Estonian (AltGr, dead keys ˇ ~ ´ `), Caps/Num Lock with keyboard LEDs, numeric keypad |
| Shell UX | Right-click menus (desktop, title bars, Files: open/cut/copy/paste/rename/delete/new folder; Notes: cut/copy/paste/select all), clipboard, power menu in the top bar, Settings app (keyboard, mouse speed, time zone with EU summer time, display, network, Claude, remote development, restart/shut down) |
| Files | FAT32 with long file names: browse, read, create, replace, mkdir; `/EFI` read-only to apps; `ls`, `cat`, `mkdir`, `write` commands |
| Time | Wall clock set by NTP when the network comes up (the target's RTC was years off) |
| Storage | Native AHCI (SATA) driver; GPT/MBR/El Torito partition discovery; FAT32 writer that replaces only AI-OS boot files, crash-safe ordering, read-back verification (`disks`, `make persist`) |
| Claude | Messages API agent loop (`claude-opus-5-5`, adaptive thinking, server-side refusal fallback). Tools: `get_self_model`, `get_telemetry`, `run_benchmark`, `run_experiment`, `set_tunable`, `read_log`, plus files and apps: `list_files`, `read_file`, `write_file` (replaced files are versioned in `/aios/history`), `open_app`. Multi-turn, append-only history |
| Local AI | Native inference engine in Rust (`engine/`, no Linux/Python/Ollama): GGUF, Qwen3/Qwen2/Llama, AVX2 int8 kernels, tiled GQA attention, BPE tokenizer. Same output as llama.cpp (tokens, perplexity) and faster decoding on the same machine (67 vs 62 tok/s, Qwen3-0.6B). Runs only on the AI cores (CPU 1..n); faults there are contained. `llm` commands, `tools/aios put` to upload models. See [docs/AI_ENGINE.md](docs/AI_ENGINE.md) |
| Learning | LoRA training on the device (hand-written backward pass, gradient-checked), verified fact memory with retrieval (`remember`), gated continual learning (replay, held-out eval, retention budget, rejection, versioned adapters, `llm rollback`), self-generated practice questions, learning when idle, Learning Center app |

### Next
See [docs/ROADMAP.md](docs/ROADMAP.md): persistence (NVMe/AHCI + own file
system), mouse and a desktop, an app runtime, then the applications.

## Try it

```sh
make            # kernel + build/aios.iso
make run        # boot in QEMU with a window
make test       # headless boot test + screenshots (tools/harness.py)
python3 tools/test_install.py   # installer end-to-end (NVMe disk in QEMU)
tools/test_remote.sh            # remote development: pair, deploy x2, crash rollback
tools/test_ai.sh                # Claude agent loop against a local mock
tools/test_persist.sh           # write a kernel to an emulated SATA SSD, reboot from it
```

Requirements: Rust nightly (`rust-toolchain.toml` pins it), `mtools`, `xorriso`,
`qemu-system-x86_64` and OVMF for testing.

### On the EliteDesk 800 G3 Mini
1. `make`, then write `build/aios.iso` to a USB stick (`make usb DEV=/dev/sdX`,
   or Rufus/balenaEtcher in "DD image" mode on Windows).
2. In BIOS setup (F10): **Secure Boot off**, UEFI boot on, Legacy USB support on.
3. Boot from the stick (F9 boot menu). Press **I** within 5 seconds to install
   to the internal SSD (alongside Windows, or erase the disk), or let it start
   from the stick.
4. Link Claude: type `connect`. AI-OS shows an address and a 6-digit code;
   open the address on a phone or PC on the same network, enter the code and
   paste an API key from console.anthropic.com. The key is stored in NVRAM.
   (Or type `connect sk-ant-...`, or put `anthropic_key=sk-ant-...` in
   `\aios\config` on the EFI partition.) Claude.ai / Claude Code subscription
   logins are not available to third-party systems, so an API key is needed.

If the network stays at "waiting for DHCP", run `net`: the traffic, errors and
register lines show whether frames are being sent and received.

## Remote development from Claude Code

AI-OS runs a development service on TCP port 7700 once the network is up.
From your PC (WSL works; the PC only makes outgoing connections):

```sh
tools/aios pair 192.168.1.50     # AI-OS shows a 6-digit code; type it here once
tools/aios run status            # any AI-OS command, output as text
tools/aios shot screen.png       # screenshot
tools/aios log 50                # kernel log
make deploy                      # build + hot-boot the new kernel from RAM (≈2 s)
make persist                     # write it to the machine's SSD and reboot into it
tools/aios crash                 # if a deployed build crashed: its message
```

A hot-deployed build runs from RAM. If it crashes, the machine reboots into
the image on disk (automatic rollback) and the crash message is kept in NVRAM.
Pairing needs the code from the physical screen; afterwards each session
authenticates with HMAC-SHA256 challenge-response (the token never crosses the
wire). Traffic is not encrypted: use it on your own network. `dev` shows the
status on AI-OS, `dev unpair` revokes access, `set dev off` disables it.
`CLAUDE.md` tells Claude Code how to use all of this.

## Commands

`help` · `status` · `hw` · `cpu` · `mem` · `pci` · `acpi` · `bench` ·
`optimize` · `tune [key value]` · `journal` · `model` · `ai [question]` ·
`connect [key]` · `dev` · `net` · `fetch <host> [path]` · `log` · `clear` · `reboot` · `shutdown`

Plain language works too ("make this faster", "how hot is the CPU?"). Without
the AI it is matched locally; with Claude connected it goes to the model.

## Testing the AI loop without a key

`tools/mock_claude.py` is a scripted Messages API mock that validates what the
OS sends (headers, role alternation, verbatim thinking-block echo, tool
results). Put this in `config.local` (git-ignored), build, and boot:

```
anthropic_key=sk-ant-test-000000000000000000000
ai_endpoint=http://10.0.2.2:8765
```

`ai_endpoint` only accepts private addresses, so a real key can never be sent
in clear text over the internet. Remove `config.local` before building a
release ISO.

## Design

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## License

MIT
