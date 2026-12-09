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

* `mm::regions`: sorted free-extent list (up to 16384 pieces, binary
  search); supports big physically contiguous allocations (DMA rings, frame
  buffers) because virtual == physical. A full table would lose memory: that
  is counted (`mem`: "lost") and a boot self-test fragments a private table
  into thousands of pieces and checks that all of it comes back. (The limit
  was 512 until 2026-12-08; on-device training passed it within an hour and
  7.7 GB of freed memory was dropped.)
* `mm::heap`: segregated free lists (16 B to 4 KiB) carved from 64 KiB slabs,
  which are cut from 2 MB chunks so they do not break up free memory;
  larger allocations are whole extents. No per-object headers.

## Execution model

One event loop on the bootstrap CPU: input events (PS/2 IRQ, polled xHCI
event ring) are queued in lock-free rings; the loop drains them, polls the
network stack, polls async tasks, samples telemetry, renders when dirty, and
otherwise idles (`hlt`, `mwait` or polling: a tunable).

* **Async tasks** (`sys::task`): network work (TLS sessions, Claude
  conversations, `fetch`) are plain `async fn`s polled by the loop; leaf
  futures are socket readiness checks, so no wakers are needed.
* **Application processors** (`arch::smp`) come up through a real-mode →
  long-mode trampoline at 0x8000, share the GDT/IDT/page tables, and park in
  a job loop (`run_on_all`), sleeping in `mwait`/`hlt` until an IPI.
* **Core layout** (4 cores): CPU 0 runs the UI loop; CPU 1 is the *service
  core* (`sys::bg`, claimed at boot) that runs web pages' scripts and style
  work and, between its own jobs, joins the AI's parallel kernels as an
  extra worker (`cores::bg_step`, `bg_ai=off` stops that); the rest are the
  AI cores (`ai::cores`). `bg_core=off` gives CPU 1 to the AI outright.
  Measured on the EliteDesk, Qwen3 4B Q4_K_M, generation tok/s:
  one DIMM (single channel) 5.6 with 2 or 3 cores; 8 + 4 GB DIMMs (flex
  dual channel) 5.9 with 2 cores, 7.9 with 3, 7.8 with 2 + the shared
  service core (prompt processing 14.7 tok/s).
* **Idle UI core** (`cores::ui_step`): after `ui_ai_idle_min` minutes
  (default 5) without keyboard or mouse input, with nothing to draw, the UI
  loop joins the AI's parallel jobs as one more worker, claiming each job
  like the service core does (the AI cores never wait for an unclaimed
  job). `par_for` asks `Pool::leave` between chunks; the UI core polls USB
  there (about every 0.5 ms) and leaves as soon as input is waiting, or
  after 100 ms in one job, so the loop keeps serving the clock, network and
  remote tools. Its share runs through an assembly trampoline
  (`aios_ui_try_call`): a panic or CPU exception inside it is recorded as an
  AI fault (the AI cores park as usual) and unwinds back to the UI loop
  (`llm uicrash` injects one; the training-package test checks it).
  `ui_ai=off` disables it. The gain on the EliteDesk is not measured yet
  (expected: one more core of four for training at night).
* **Service core jobs**: the browser moves a page's whole engine (scripts,
  DOM, form values, cascade) to the service core as one parcel and keeps
  drawing the last layout; clicks and keys that arrive meanwhile are queued
  and replayed when it lands. Only one core touches a parcel at a time, so
  its `Rc` handles stay sound. A crash there is contained like an AI-core
  fault: the page reloads without scripts.

## Network and AI path

```
Claude ⇄ TLS 1.3 (embedded-tls, pinned GTS Root R4 / ISRG Root X2)
       ⇄ HTTP/1.1 (chunked) ⇄ smoltcp TCP/DHCP/DNS ⇄ e1000e/I219 driver (polled)
```

`ai::claude::converse` runs the agent loop: the first user turn carries the
self-model, requests stream over SSE (`ai::sse` rebuilds the full message so
thinking blocks and tool inputs are echoed back unchanged), tool calls are
executed against the kernel's bounded APIs, and the history is append-only.
`ai_endpoint=http://<private-ip>:port` redirects to a local mock for testing
(`tools/test_ai.sh`).

## Remote development and hot deploy

`net::devd` listens on TCP 7700. A client pairs once with a code shown on the
physical screen and receives a token (kept in NVRAM on AI-OS); every later
session proves it holds the token with HMAC-SHA256 over a server nonce.
Requests that need the UI (run a command, screenshot, deploy) go through a
queue the main loop services; the rest (log, self-model, feed of cards) are
answered from the service task directly.

`sys::kexec` boots a new image from RAM: it loads the PE sections, applies
base relocations, rewrites the original UEFI memory map (new region reserved,
old image reclaimable), stops DMA (NIC, xHCI, bus mastering), parks the APs
with INIT, switches to page tables inside the reserved region, and calls the
new `efi_main` with a versioned `Handoff` in place of the image handle. The
new kernel then runs exactly the kernel phase of a firmware boot. A panic in
a hot-deployed generation is written to NVRAM (`AiosCrash`) and reboots into
the disk image, which is an automatic rollback.

## Installer

`installer.rs` runs in the firmware phase, so it uses the firmware's own
NVMe/SATA, FAT and keyboard drivers. It either copies the image into an
existing EFI system partition and adds a UEFI boot entry (non-destructive),
or writes a fresh GPT with a 512 MiB FAT32 ESP (formatted by AI-OS itself)
after the user types `ERASE`. `tools/test_install.py` runs both paths
against an emulated NVMe disk.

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
* No PS/2 ports: keyboards are USB, handled by AI-OS's own xHCI driver
  (Intel's controller uses 64-byte contexts and needs a BIOS ownership
  handoff and scratchpad buffers, all implemented). Keyboards behind an
  external hub are not supported yet.
* The 8254 PIT may be clock-gated by firmware; AI-OS calibrates against the
  ACPI PM timer instead.
* Storage: M.2 NVMe and/or 2.5" SATA, both handled by the firmware-phase
  installer.

## Roadmap

Done: network + TLS + Claude agent loop with streaming; native xHCI keyboard;
SMP; installer; PM-timer clock calibration; remote development with hot
deploy. The long-term plan is in `ROADMAP.md`.

1. Validation on the physical EliteDesk 800 G3 Mini (I219-LM PHY/ULP quirks,
   Intel xHCI, Speed Shift and RAPL telemetry on real silicon).
2. USB hubs and mice; xHCI and NIC interrupts (MSI) instead of polling.
3. Native NVMe driver + an AI-OS data partition (persistent journal, logs,
   conversation memory).
4. Move network/AI work onto an application processor.
5. AI-generated tools: small sandboxed programs Claude writes on request,
   verified and run by the OS.
