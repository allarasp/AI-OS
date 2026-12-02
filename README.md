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
| Input | PS/2 keyboard (USB keyboards via firmware legacy emulation) |
| Config | `key=value` from `\aios\config` on the boot drive and UEFI NVRAM (persists without a disk driver) |

### In progress
- **Network + Claude:** e1000e/I219-LM driver, TCP/IP, TLS 1.3, Messages API with tool use
- **Native USB (xHCI + HID)** so the keyboard works without firmware emulation
- **SMP:** use all 4 cores
- **Installer:** write AI-OS to the internal SSD and register a UEFI boot entry

## Try it

```sh
make            # kernel + build/aios.iso
make run        # boot in QEMU with a window
make test       # headless boot test + screenshots (tools/harness.py)
```

Requirements: Rust nightly (`rust-toolchain.toml` pins it), `mtools`, `xorriso`,
`qemu-system-x86_64` and OVMF for testing.

### On the EliteDesk 800 G3 Mini
1. `make`, then write `build/aios.iso` to a USB stick (`make usb DEV=/dev/sdX`,
   or Rufus/balenaEtcher in "DD image" mode on Windows).
2. In BIOS setup (F10): **Secure Boot off**, UEFI boot on, Legacy USB support on.
3. Boot from the stick (F9 boot menu).
4. Optionally, before booting, put `anthropic_key=sk-ant-...` into
   `\aios\config` on the stick's EFI partition, or run `connect sk-ant-...` once
   in AI-OS (stored in NVRAM).

## Commands

`help` · `status` · `hw` · `cpu` · `mem` · `pci` · `acpi` · `bench` ·
`optimize` · `tune [key value]` · `journal` · `model` · `ai [question]` ·
`connect <key>` · `log` · `clear` · `reboot` · `shutdown`

Plain language works too ("make this faster", "how hot is the CPU?"). Without
the AI it is matched locally; with Claude connected it goes to the model.

## Design

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## License

MIT
