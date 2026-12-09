# AI-OS

**An AI-native operating system, written from scratch in Rust.** Not Linux, not
BSD, not Windows: its own kernel, drivers, network stack, desktop, web browser
and AI engine. It boots directly from UEFI on a bare x86-64 PC. It is developed
on, and runs every day on, an **HP EliteDesk 800 G2 Desktop Mini** (Intel Core
i5-6500T, 4 cores, Skylake; 12 GB DDR4; Intel HD Graphics 530).

The core idea: the AI is part of the operating system, not an app on top of
it. The kernel keeps a complete, machine-readable model of itself (hardware,
live telemetry, every tunable knob with its bounds). Two AIs use it:

- **Juku**, the local AI: it runs on the machine itself, in AI-OS's own
  inference engine on dedicated CPU cores, and learns on the device. Juku is
  the AI's identity whatever language model runs underneath (today Qwen3 4B).
  The name comes from JUKU, the Estonian school computer of the 1980s, and
  the proverb *"Mida Juku ei õpi, seda Juhan ei tea"* (what little Juku does
  not learn, grown-up Juhan will not know);
- **Claude** (optional, with an API key), for harder questions, reachable
  from the same Juku window.

Either can reason about the machine and change it, but only through bounded,
journaled, benchmark-verified transactions that the kernel enforces.

![AI-OS: the desktop with the browser showing Wikipedia](docs/screenshot.png)

## What works today

### System

| Area | Status |
|---|---|
| Boot | Single-image UEFI boot (`BOOTX64.EFI`), hybrid ISO for USB/DVD, installer (alongside another OS or on an erased disk) |
| CPU and memory | Own GDT/TSS/IDT, LAPIC/x2APIC + IOAPIC, calibrated TSC, all cores via INIT-SIPI, identity-mapped address space, extent allocator and slab heap |
| Core layout | CPU 0 runs the UI; CPU 1 is a **service core** for web pages' scripts and style work that also helps the AI when it has nothing to do; CPUs 2-3 are **AI cores**. After 5 minutes without input the UI core lends its time to the AI too and leaves within a chunk of work (about a millisecond) when input arrives. A fault on a service or AI core, or in the UI core's borrowed share, is contained: the UI keeps running |
| Discovery | CPUID, ACPI (MADT, MCFG, FADT, HPET, `\_S5`), PCIe (ECAM), SMBIOS (model, BIOS, DIMMs) |
| Self-model | JSON description of the whole machine (`model` command): what the AIs see |
| Tunables | Bounded, journaled knobs: timer rate, idle strategy (hlt/mwait/poll), turbo, P-states, Speed Shift (HWP/EPP), hardware prefetchers |
| Optimizer | Transactional experiments: snapshot, change, benchmark, keep only measured wins |
| Telemetry | Load, effective MHz (APERF/MPERF), package temperature, RAPL power |
| Storage | Native AHCI (SATA) driver, GPT/MBR partitions, FAT32 with long names; crash-safe replacement of the boot files (`make persist`) |
| Display | Intel Gen9 display engine: native 1600x900 even though the firmware only offers 1024x768 (the plane is resized and the pipe scaler turned off) |
| Input | Native xHCI USB host driver, HID keyboards and mice (report descriptors, wheel); PS/2; US and Estonian layouts with dead keys |
| Sound | Intel HD Audio: codec graph routing, 48 kHz stereo, headphone detection |
| Network | Intel I219-LM (e1000e) driver, smoltcp TCP/IP: DHCP, DNS, NTP |
| TLS | TLS 1.3 (ECDSA + RSA). The Claude API is pinned to its two roots; the browser trusts the Mozilla root store (full chain, validity and hostname checks) |

### Desktop and apps

Compositor with windows (drag, resize, maximize, Alt+Tab), dock, right-click
menus, clipboard, power menu, desktop icons (the `/Desktop` folder) and
drag-and-drop: dragging files between Files windows, folders and the desktop
moves them. Apps: **Juku** (the AI and command window), **Browser**, **Files**
(any number of windows, multi-select with Ctrl/Shift), **Notes** (text
editor), **Sheets** (spreadsheet with formulas and CSV), **Paint**,
**Calculator**, **System monitor**, **Learning Center**, **Settings**, and
**Circuits** (an original wiring puzzle game). Ctrl+K in Notes, Sheets and the
browser asks the AI about what is on screen.

### Web browser

| Area | Status |
|---|---|
| Networking | HTTPS/HTTP, redirects, gzip, cookies, POST forms and logins, history, bookmarks, a password vault |
| Styled view | HTML parser, CSS cascade (selectors, variables, media queries), real fonts, block/inline/float/flexbox/grid/table layout, positioning, transforms, opacity, clipping |
| Images | JPEG, PNG, GIF; **SVG** (inline, as images, and CSS `mask-image` icons) with an anti-aliased rasterizer; transparency kept |
| JavaScript | QuickJS-ng with a DOM, events, timers, `fetch`, storage, observers, shadow roots, **ES modules** with import maps and dynamic `import()`. Scripts run on the service core, so a slow page never freezes the screen |
| Reader view | F9: the page's main content only, without its chrome |

Tested regularly on Wikipedia, GitHub, Hacker News, DuckDuckGo and Angular
sites.

### Local AI (`engine/`, see [docs/AI_ENGINE.md](docs/AI_ENGINE.md))

| Area | Status |
|---|---|
| Inference | Own engine in Rust, no Linux/Python/llama.cpp at run time: GGUF, Qwen3/Qwen2/Llama, AVX2 int8 and 4-bit (Q4_K/Q6_K) kernels, tiled attention, BPE tokenizer. Output matches llama.cpp (tokens and perplexity) |
| Default model | Qwen3-4B Instruct Q4_K_M, about 8 tokens/s on the EliteDesk with dual-channel memory |
| Assistant | Tools for files, apps, the web, the weather and the system; answers in English or Estonian |
| Reflexes | Common requests are answered instantly by templates, without the model |
| Memory | Verified facts with retrieval: available immediately, removable one by one |
| Learning | LoRA training on the device (hand-written backward pass, gradient-checked). Gated: base-model replay, held-out evaluation and a retention budget; a run that would damage what the model already knows is rejected. Versioned adapters with rollback. Learns when the machine is idle |
| Training packages | Import a ZIP, folder or JSONL in the Learning Center; the AI learns it in the background whenever its cores are free, chapter by chapter, and resumes after reboots and power cuts |
| OS skills | An adapter trained on generated AI-OS tasks: right tool 81% to 96%, right arguments 72% to 94% on a 48-task English/Estonian benchmark |

### Claude (optional)

Messages API agent loop (`claude-opus-5-5`, streaming, adaptive thinking).
Tools: self-model, telemetry, benchmarks, experiments, tunables, logs, files
(replaced files are versioned in `/aios/history`), apps.

## Roadmap

Next: native Wi-Fi, then the web browser: `<video>` and a YouTube client.
Also: a resource manager that moves cores between the UI, services and the
AI as the load changes (the idle UI core already helps), and memory
isolation for the AI engine. See
[docs/ROADMAP.md](docs/ROADMAP.md).

## Try it

```sh
make            # kernel + build/aios.iso
make run        # boot in QEMU with a window
make test       # headless boot test + screenshots (tools/harness.py)
tools/test_all.sh   # full regression suite in QEMU (about 15 minutes)
```

Requirements: Rust nightly (`rust-toolchain.toml` pins it), `mtools`,
`xorriso`, `qemu-system-x86_64` and OVMF for testing.

### On a real PC

AI-OS has drivers for the hardware of the EliteDesk 800 G2 (Intel SATA,
I219 network, Gen9 graphics, xHCI, HD Audio); other Intel PCs of the
Skylake/Kaby Lake generation are the most likely to work.

1. `make`, then write `build/aios.iso` to a USB stick (`make usb DEV=/dev/sdX`,
   or Rufus/balenaEtcher in "DD image" mode on Windows).
2. In the firmware setup: **Secure Boot off**, UEFI boot on.
3. Boot from the stick. Press **I** within 5 seconds to install to the
   internal disk, or let it start from the stick.
4. The local AI needs a model file: upload a GGUF with `tools/aios put`
   (see below) and load it with `llm load`.
5. Optional, Claude: type `connect`. AI-OS shows an address and a 6-digit
   code; open the address on a phone or PC on the same network, enter the
   code and paste an API key from console.anthropic.com. The key is stored in
   NVRAM. (Claude.ai and Claude Code subscription logins are not available to
   third-party systems, so an API key is needed.)

If the network stays at "waiting for DHCP", run `net`: the traffic, error and
register lines show whether frames are being sent and received.

## Remote development from Claude Code

AI-OS runs a development service on TCP port 7700 once the network is up.
From your PC (WSL works; the PC only makes outgoing connections):

```sh
tools/aios pair 192.168.1.50     # AI-OS shows a 6-digit code; type it here once
tools/aios run status            # any AI-OS command, output as text
tools/aios shot screen.png       # screenshot
tools/aios log 50                # kernel log
tools/aios put model.gguf /aios/models/   # upload a model to the SSD
make deploy                      # build + hot-boot the new kernel from RAM (about 2 s)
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
`optimize` · `tune [key value]` · `journal` · `model` · `open <url>` ·
`llm ...` · `remember <fact>` · `facts` · `ai [question]` · `connect [key]` ·
`dev` · `net` · `disks` · `ls` · `cat` · `log` · `reboot` · `shutdown`

Plain language works too ("make this faster", "how hot is the CPU?",
"mis kell on?"): reflexes answer the common ones instantly, the local AI
the rest, and Claude if it is connected and the question needs it.

## Testing the Claude loop without a key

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

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and for the AI
[docs/AI_ENGINE.md](docs/AI_ENGINE.md) and
[docs/AI_V2_DESIGN.md](docs/AI_V2_DESIGN.md).

## License

MIT
