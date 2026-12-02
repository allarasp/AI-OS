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
| TLS | TLS 1.3 (embedded-tls) with **pinned roots** (GTS Root R4, ISRG Root X2), full chain + hostname + validity checks |
| Claude | Messages API agent loop (`claude-opus-5-5`, adaptive thinking, server-side refusal fallback). Tools: `get_self_model`, `get_telemetry`, `run_benchmark`, `run_experiment`, `set_tunable`, `read_log`. Multi-turn, append-only history |

### Next
- Streaming AI responses; AI-written sandboxed tools
- USB hubs and mice; native NVMe driver for an AI-OS data partition
- Validation on the physical EliteDesk (I219-LM PHY quirks, Speed Shift tuning)

## Try it

```sh
make            # kernel + build/aios.iso
make run        # boot in QEMU with a window
make test       # headless boot test + screenshots (tools/harness.py)
python3 tools/test_install.py   # installer end-to-end (NVMe disk in QEMU)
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

## Commands

`help` · `status` · `hw` · `cpu` · `mem` · `pci` · `acpi` · `bench` ·
`optimize` · `tune [key value]` · `journal` · `model` · `ai [question]` ·
`connect [key]` · `net` · `fetch <host> [path]` · `log` · `clear` · `reboot` · `shutdown`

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
