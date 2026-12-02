# AI-OS architecture

## Principles

1. **The AI is the control plane.** Conventional systems bolt an assistant onto
   a shell. AI-OS gives the model a first-class view of the machine (the
   *self-model*) and a first-class, safe way to change it (*tunables* +
   *transactions*). Every subsystem is designed to be observable and steerable.
2. **The kernel holds the safety boundary, not the model.** Every knob
   declares its bounds and risk class. The AI can never exceed a bound, can
   never take a one-way action without the user, and every change lands in a
   journal with who made it and why. Measured experiments roll back unless
   the benchmarks show a win.
3. **Do less.** One address space, one image, no processes to switch, no
   syscalls to marshal, no disk needed to boot or persist settings. Startup is
   firmware → kernel → UI in about 0.2 s.
4. **Specialise for the hardware actually present.** Discovery runs on every
   boot; the optimizer tunes for the exact CPU, memory and devices found.

## Boot: firmware phase → kernel phase

```
UEFI firmware
  └─ loads \EFI\BOOT\BOOTX64.EFI  (the entire OS, ~600 KB)
       efi_main  ── firmware phase ─────────────────────────────
         · disable watchdog, choose GOP mode, record framebuffer
         · locate ACPI RSDP and SMBIOS tables
         · read \aios\config from the boot volume
         · GetMemoryMap + ExitBootServices
         · switch to our own 1 MiB stack
       kernel_main ── kernel phase ─────────────────────────────
         · GDT/TSS (IST stack for #DF), IDT, mask legacy PIC
         · physical allocator from conventional memory
         · build identity page tables, PAT: framebuffer = WC
         · reclaim boot-services memory → heap online
         · calibrate TSC & LAPIC timer against the PIT
         · discovery: CPUID, ACPI, PCI(e), SMBIOS
         · IOAPIC routing, PS/2, LAPIC periodic timer
         · config from NVRAM, wall clock from UEFI runtime
         · UI + event loop
```

UEFI *runtime* services stay usable afterwards (we never call
`SetVirtualAddressMap`; the identity map keeps their code reachable). AI-OS uses
them for persistent configuration (NVRAM variables) and for reset/power-off.

## Memory: single address space

All RAM and the low 64 GiB of physical address space are identity-mapped once
at boot: RAM write-back with global pages, the framebuffer write-combining,
everything else uncached. There are no per-process page tables. Isolation comes
from Rust's type and memory safety. Future third-party code will run in a
sandboxed interpreter/VM, not in hardware rings.

* `mm::regions`: sorted free-extent list; supports big physically contiguous
  allocations (DMA rings, frame buffers) because virtual == physical.
* `mm::heap`: segregated free lists (16 B to 4 KiB) carved from 64 KiB slabs;
  larger allocations are whole extents. No per-object headers.

## Execution model

One event loop on the bootstrap CPU: input events from IRQ handlers are queued
in lock-free rings, the loop drains them, samples telemetry, renders when
dirty, and otherwise idles (`hlt`, `mwait` or polling: a tunable). Long work
(benchmarks, optimizer) is deferred one frame so the UI shows progress first.
SMP will add per-core run loops with work stealing; the APs currently sit
parked by the firmware.

## The self-model

`sys::model::self_model()` renders the whole system as compact JSON:

* `machine`: product, firmware, BIOS
* `cpu`: brand, family/model, cores, TSC, features, caches, ratio limits
* `memory`: usable/used, DIMMs (size, speed, part numbers)
* `pci`: every function, class, name, bound driver
* `acpi`: tables, IOAPICs, HPET, S5
* `live`: load, effective MHz, temperature, package watts, timer rate
* `tunables`: key, value, min, max, choices, risk, description
* `journal`: the last changes with author and reason

This JSON is the AI's context. Type `model` to see exactly what it sees.

## Tunables and transactions

```rust
pub struct Tunable { key, desc, min, max, choices, risk, get, set }
```

`tune::apply()` is the only way to change one. It checks availability on this
machine, bounds, and risk class (`Safe`, `Hardware`, `OneWay`; the AI is never
allowed `OneWay`), applies the change, and journals it. `optimize::experiment()`
wraps this into a transaction: snapshot, change, benchmark, restore, and the
caller commits only if the score beats the noise floor (3%).

Current knobs: `ui.refresh_ms`, `sched.tick_hz`, `cpu.idle`,
`cpu.prefetch_off`, `cpu.turbo`, `cpu.ratio`, `cpu.hwp`, `cpu.epp`.

## Hardware notes: HP EliteDesk 800 G3 Mini

* i5-7500: 4C/4T Kaby Lake, 3.4 GHz base / 3.8 GHz turbo, AVX2, HWP (Speed
  Shift), RAPL energy counters, digital thermal sensor. All exposed live.
* Q270 PCH: xHCI USB 3.0, AHCI SATA, Intel I219-LM gigabit Ethernet.
* No PS/2 ports: keyboards are USB. Until the native xHCI driver lands, AI-OS
  relies on the firmware's legacy USB emulation (enable "Legacy USB support").
* Storage: M.2 NVMe and/or 2.5" SATA. The installer will copy the single
  image to the SSD's EFI system partition and add a UEFI boot entry.

## Roadmap

1. Network: Intel e1000e/I219-LM driver → smoltcp TCP/IP → DHCP/DNS.
2. TLS 1.3 + HTTP/1.1 → Anthropic Messages API with tool use: the AI calls
   `get_self_model`, `run_benchmark`, `set_tunable`, `run_experiment`.
3. Native xHCI + USB HID keyboard/mouse.
4. SMP: per-core event loops; benchmarks and AI work off the UI core.
5. NVMe/AHCI + installer to SSD.
6. AI-generated tools: small sandboxed programs Claude writes on request,
   verified and run by the OS.
