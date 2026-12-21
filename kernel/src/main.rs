//! AI-OS kernel.
//!
//! The firmware loads this single image as `\EFI\BOOT\BOOTX64.EFI`. In the
//! *firmware phase* (`efi_main`) we collect everything the firmware knows
//! (framebuffer, ACPI, SMBIOS, memory map, boot-volume config), then leave
//! the firmware for good and enter the *kernel phase* (`kernel_main`) on our
//! own stack, GDT, IDT and page tables.

#![no_std]
#![allow(dead_code, function_casts_as_integer, unused_unsafe)]
#![no_main]
#![feature(abi_x86_interrupt)]

extern crate alloc;

mod ai;
mod arch;
mod drivers;
mod fs;
mod gfx;
mod installer;
mod hw;
mod mm;
mod net;
mod sys;
mod time;
mod uefi;
mod web;
mod js;
mod ui;

use alloc::string::String;
use core::fmt::Write;
use core::sync::atomic::Ordering;
use gfx::FbInfo;
use hw::keyboard;
use uefi::{memtype, Firmware, MemoryDescriptor};

// ------------------------------------------------------------ boot hand-off

pub(crate) struct BootData {
    fb: FbInfo,
    rsdp: Option<u64>,
    smbios3: Option<u64>,
    smbios: Option<u64>,
    vendor: [u8; 64],
    vendor_len: usize,
    fw_rev: u32,
    runtime: *mut uefi::RuntimeServices,
    map_len: usize,
    desc_size: usize,
    config_len: usize,
    image: (u64, u64),
    tsc_start: u64,
    /// reserved region holding this image when it was hot-deployed
    region: (u64, u64),
    /// 0 = booted by firmware, n = n-th hot deploy since
    generation: u32,
}

const MAP_BYTES: usize = 64 * 1024;
#[repr(C, align(16))]
struct MapBuf([u8; MAP_BYTES]);
pub(crate) static mut MEMMAP: MapBuf = MapBuf([0; MAP_BYTES]);
pub(crate) static mut CONFIG_FILE: [u8; 4096] = [0; 4096];
pub(crate) static mut BOOT: BootData = BootData {
    fb: FbInfo { base: 0, size: 0, width: 0, height: 0, stride: 0, rgb: false },
    rsdp: None,
    smbios3: None,
    smbios: None,
    vendor: [0; 64],
    vendor_len: 0,
    fw_rev: 0,
    runtime: core::ptr::null_mut(),
    map_len: 0,
    desc_size: 0,
    config_len: 0,
    image: (0, 0),
    tsc_start: 0,
    region: (0, 0),
    generation: 0,
};

const KSTACK_BYTES: usize = 1024 * 1024;
#[repr(C, align(4096))]
struct KStack([u8; KSTACK_BYTES]);
static mut KSTACK: KStack = KStack([0; KSTACK_BYTES]);

static mut CRASH_FB: Option<FbInfo> = None;

#[no_mangle]
pub extern "efiapi" fn efi_main(image: uefi::Handle, st: *mut uefi::SystemTable) -> uefi::Status {
    let tsc_start = arch::rdtsc();
    // Hot deploy from a running AI-OS: the "image handle" is a hand-off.
    if !image.is_null() && unsafe { core::ptr::read_volatile(image as *const u64) } == sys::kexec::MAGIC {
        unsafe { from_handoff(&*(image as *const sys::kexec::Handoff)) }
    }
    let fw = Firmware { image, st };
    fw.print("AI-OS: taking over the machine...\n");
    unsafe {
        (fw.bs().set_watchdog_timer)(0, 0, 0, core::ptr::null());
        let b = &mut *(&raw mut BOOT);
        b.tsc_start = tsc_start;

        let Some(gop) = fw.gop() else {
            fw.print("AI-OS needs a UEFI graphics framebuffer (GOP). None found.\n");
            loop {
                arch::sti_hlt();
            }
        };
        b.config_len = fw
            .read_boot_file("\\aios\\config", &mut *(&raw mut CONFIG_FILE))
            .or_else(|| fw.read_boot_file("\\EFI\\AIOS\\config", &mut *(&raw mut CONFIG_FILE)))
            .unwrap_or(0);
        // display=WxH (NVRAM via 'set', or the config file) overrides the
        // automatic choice
        let parse = |t: &str| -> Option<(u32, u32)> {
            t.lines().filter_map(|l| l.trim().strip_prefix("display=")).last().and_then(|v| {
                let (w, h) = v.trim().split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            })
        };
        let mut nv = [0u8; 4096];
        let want = uefi::Runtime((*st).runtime)
            .get_var("AiosConfig", &mut nv)
            .and_then(|n| core::str::from_utf8(&nv[..n]).ok().and_then(parse))
            .or_else(|| core::str::from_utf8(&(&*(&raw const CONFIG_FILE))[..b.config_len]).ok().and_then(parse));
        fw.choose_mode(gop, want);
        let mode = &*gop.mode;
        let info = &*mode.info;
        b.fb = FbInfo {
            base: mode.fb_base,
            size: mode.fb_size as u64,
            width: info.hres,
            height: info.vres,
            stride: info.stride,
            rgb: info.pixel_format == 0,
        };
        b.rsdp = fw.config_table(uefi::ACPI2_GUID).or_else(|| fw.config_table(uefi::ACPI1_GUID));
        b.smbios3 = fw.config_table(uefi::SMBIOS3_GUID);
        b.smbios = fw.config_table(uefi::SMBIOS_GUID);
        b.vendor_len = fw.firmware_vendor(&mut b.vendor);
        b.fw_rev = (*st).firmware_revision;
        b.runtime = (*st).runtime;
        b.image = fw.image_range();

        // Booted from a USB stick/DVD with a fixed disk present: offer to install.
        installer::offer(&fw);

        // Exit boot services. The map key changes whenever the firmware
        // allocates, so retry a few times.
        let map = &mut (*(&raw mut MEMMAP)).0;
        let mut ok = false;
        for _ in 0..8 {
            let mut size = MAP_BYTES;
            let mut key = 0usize;
            let mut dsize = 0usize;
            let mut dver = 0u32;
            if (fw.bs().get_memory_map)(&mut size, map.as_mut_ptr(), &mut key, &mut dsize, &mut dver) != uefi::SUCCESS {
                continue;
            }
            b.map_len = size;
            b.desc_size = dsize;
            if (fw.bs().exit_boot_services)(image, key) == uefi::SUCCESS {
                ok = true;
                break;
            }
        }
        if !ok {
            fw.print("AI-OS: firmware refused to hand over the machine.\n");
            loop {
                arch::sti_hlt();
            }
        }
        // From here on: no firmware boot services. Switch to our own stack.
        arch::interrupts_disable();
        let top = (&raw const KSTACK as u64) + KSTACK_BYTES as u64;
        core::arch::asm!(
            "mov rsp, {top}",
            "xor ebp, ebp",
            "call {main}",
            "ud2",
            top = in(reg) top,
            main = sym kernel_main,
            options(noreturn)
        );
    }
}

/// Second entry path: adopt the hand-off from the previous kernel, then
/// continue exactly like a firmware boot after ExitBootServices.
unsafe fn from_handoff(h: &sys::kexec::Handoff) -> ! {
    arch::interrupts_disable();
    let b = &mut *(&raw mut BOOT);
    b.fb = FbInfo { base: h.fb_base, size: h.fb_size, width: h.fb_width, height: h.fb_height, stride: h.fb_stride, rgb: h.fb_rgb != 0 };
    let opt = |v: u64| if v == 0 { None } else { Some(v) };
    b.rsdp = opt(h.rsdp);
    b.smbios3 = opt(h.smbios3);
    b.smbios = opt(h.smbios);
    b.vendor = h.vendor;
    b.vendor_len = (h.vendor_len as usize).min(64);
    b.fw_rev = h.fw_rev as u32;
    b.runtime = h.runtime as *mut uefi::RuntimeServices;
    let map = &mut (*(&raw mut MEMMAP)).0;
    let n = (h.map_len as usize).min(MAP_BYTES);
    core::ptr::copy_nonoverlapping(h.map_ptr as *const u8, map.as_mut_ptr(), n);
    b.map_len = n;
    b.desc_size = h.desc_size as usize;
    let cfg = &mut *(&raw mut CONFIG_FILE);
    let cn = (h.config_len as usize).min(cfg.len());
    core::ptr::copy_nonoverlapping(h.config_ptr as *const u8, cfg.as_mut_ptr(), cn);
    b.config_len = cn;
    b.image = (h.image_base, h.image_size);
    b.region = (h.region_base, h.region_size);
    b.generation = h.generation as u32;
    b.tsc_start = h.tsc_start;
    let top = (&raw const KSTACK as u64) + KSTACK_BYTES as u64;
    core::arch::asm!(
        "mov rsp, {top}",
        "xor ebp, ebp",
        "call {main}",
        "ud2",
        top = in(reg) top,
        main = sym kernel_main,
        options(noreturn)
    );
}

pub(crate) fn memory_map() -> impl Iterator<Item = MemoryDescriptor> {
    let b = unsafe { &*(&raw const BOOT) };
    let base = unsafe { (*(&raw const MEMMAP)).0.as_ptr() };
    let n = b.map_len / b.desc_size.max(1);
    let ds = b.desc_size;
    (0..n).map(move |i| unsafe { core::ptr::read_unaligned(base.add(i * ds) as *const MemoryDescriptor) })
}

extern "sysv64" fn kernel_main() -> ! {
    let b = unsafe { &*(&raw const BOOT) };
    unsafe { *(&raw mut CRASH_FB) = Some(b.fb) };

    // CPU tables first: from now on faults are ours to handle.
    arch::gdt::init();
    arch::idt::init();
    arch::pit::disable_pic();
    let avx = arch::enable_simd();
    sys::log::init_serial();
    sys::log::serial_fmt(format_args!("\nAI-OS {} kernel phase\n", env!("CARGO_PKG_VERSION")));

    // --- physical memory: conventional memory first (firmware page tables
    // and our current state may still live in boot-services memory).
    let mut stats = mm::MemStats::default();
    let mut ram: [(u64, u64); 256] = [(0, 0); 256];
    let mut nram = 0;
    {
        let mut phys = mm::regions::PHYS.lock();
        for d in memory_map() {
            let start = d.phys;
            let end = d.phys + d.pages * 4096;
            match d.ty {
                memtype::CONVENTIONAL => phys.add(start, end),
                memtype::RUNTIME_CODE | memtype::RUNTIME_DATA => stats.runtime_services += end - start,
                memtype::ACPI_RECLAIM | memtype::ACPI_NVS => stats.acpi += end - start,
                memtype::MMIO => stats.mmio += end - start,
                _ => {}
            }
            if matches!(d.ty, 1..=7 | 9 | 10) {
                stats.top_of_ram = stats.top_of_ram.max(end);
                if nram < ram.len() {
                    // merge adjacent RAM ranges
                    if nram > 0 && ram[nram - 1].1 == start {
                        ram[nram - 1].1 = end;
                    } else {
                        ram[nram] = (start, end);
                        nram += 1;
                    }
                }
            }
        }
    }

    // --- our own page tables (identity map, WB RAM / WC framebuffer / UC MMIO)
    let huge = arch::cpuid::cpuid(0x8000_0001, 0).edx & (1 << 26) != 0;
    mm::paging::setup_pat();
    let pt_bytes = mm::paging::build(&mm::paging::MapPlan {
        ram: &ram[..nram],
        fb: (b.fb.base, b.fb.base + b.fb.size),
        map_top: 64 << 30,
        huge_1g: huge,
    });

    // --- now boot-services memory is ours too
    {
        let mut phys = mm::regions::PHYS.lock();
        for d in memory_map() {
            if d.ty == memtype::BOOT_CODE || d.ty == memtype::BOOT_DATA {
                phys.add(d.phys, d.phys + d.pages * 4096);
            }
        }
        stats.total_usable = phys.total_bytes;
    }
    sys::log::heap_ready();

    // --- discovery + clocks (the PM timer location comes from ACPI)
    let cpu = arch::cpuid::detect();
    let acpi = b.rsdp.and_then(hw::acpi::parse);
    time::calibrate(acpi.as_ref().and_then(|a| a.pm_timer_port), cpu.tsc_hz_cpuid);
    time::mark_boot_at(b.tsc_start);
    info!("TSC {} MHz (calibrated against {})", time::tsc_hz() / 1_000_000, time::calibration_source());
    info!("CPU: {} ({} {:#x}/{:#x})", cpu.brand, cpu.vendor, cpu.family, cpu.model);
    let mut max_bus = 255u8;
    if let Some(a) = &acpi {
        info!("ACPI: {} tables, {} CPUs, {} IOAPICs", a.tables.len(), a.lapic_ids.len(), a.ioapics.len());
        if let Some(e) = a.ecam.iter().find(|e| e.1 == 0) {
            hw::pci::set_ecam(e.0);
            max_bus = e.3;
        }
    }
    let pci = hw::pci::scan(max_bus);
    hw::pci::map_bars(&pci);
    info!("PCI: {} functions", pci.len());
    // native resolution when the firmware only scaled a small mode up
    let mut fb = b.fb;
    match drivers::igfx::native_mode(&pci, &mut fb) {
        Ok(true) => {
            info!("display: native {}x{} (firmware drew {}x{} through the scaler)", fb.width, fb.height, b.fb.width, b.fb.height);
            unsafe {
                (*(&raw mut BOOT)).fb = fb;
                *(&raw mut CRASH_FB) = Some(fb);
            }
        }
        Ok(false) => {}
        Err(e) => warn!("display: staying at the firmware mode: {}", e),
    }
    let smbios = hw::smbios::parse(b.smbios3, b.smbios);
    if let Some(s) = &smbios {
        info!("SMBIOS: {} {} / BIOS {} {}", s.manufacturer, s.product, s.bios_vendor, s.bios_version);
    }

    // --- interrupts
    arch::apic::init();
    let bsp = arch::apic::id();
    let mut kbd = "none";
    if let Some(a) = &acpi {
        for io in &a.ioapics {
            let ioa = arch::apic::IoApic { base: io.1, gsi_base: io.2 };
            ioa.mask_all();
        }
        if keyboard::init_ps2() {
            let (gsi, level, low) = a.irq_to_gsi(1);
            if let Some(io) = a.ioapics.iter().find(|i| gsi >= i.2) {
                let ioa = arch::apic::IoApic { base: io.1, gsi_base: io.2 };
                ioa.route(gsi, arch::idt::VEC_KEYBOARD, bsp, level, low);
                kbd = "PS/2 keyboard (i8042)";
            }
        }
    }
    // --- other cores (trampoline page at 0x8000 must be RAM the firmware gave us)
    let low_ok = memory_map().any(|d| matches!(d.ty, memtype::CONVENTIONAL | memtype::BOOT_CODE | memtype::BOOT_DATA | memtype::LOADER_CODE | memtype::LOADER_DATA) && d.phys <= 0x8000 && d.phys + d.pages * 4096 >= 0x9000);
    arch::smp::init_wake_vector();
    let cpus = acpi.as_ref().map(|a| arch::smp::start(&a.lapic_ids, low_ok)).unwrap_or(1);
    info!("SMP: {} CPUs online", cpus);
    arch::idt::register(arch::idt::VEC_TIMER, arch::apic::timer_irq);
    arch::idt::register(arch::idt::VEC_KEYBOARD, keyboard::ps2_irq);
    arch::apic::start_timer(250);
    arch::interrupts_enable();
    info!("LAPIC {} ({} ticks/ms), timer 250 Hz", if arch::apic::is_x2apic() { "x2APIC" } else { "xAPIC" }, arch::apic::TICKS_PER_MS.load(Ordering::Relaxed));

    // --- configuration and wall clock
    unsafe { *(&raw mut sys::config::RUNTIME) = uefi::Runtime(b.runtime) };
    if b.config_len > 0 {
        let raw: &[u8] = unsafe { core::slice::from_raw_parts(&raw const CONFIG_FILE as *const u8, b.config_len) };
        if let Ok(t) = core::str::from_utf8(raw) {
            sys::config::load_text(t);
            info!("config: loaded \\aios\\config from boot volume");
        }
    }
    sys::config::load_nvram();
    sys::config::apply_all();
    sys::bg::init();
    {
        let mut buf = [0u8; 512];
        if let Some(n) = sys::config::runtime().get_var("AiosCrash", &mut buf) {
            let m = String::from_utf8_lossy(&buf[..n]).into_owned();
            warn!("previous session crashed: {}", m);
            *LAST_CRASH.lock() = Some(m);
            sys::config::runtime().set_var("AiosCrash", &[]);
        }
    }
    if b.generation > 0 {
        info!("hot-deployed build {} (generation {})", net::devd::BUILD, b.generation);
    }
    if let Some(t) = sys::config::runtime().time() {
        time::WALL_AT_BOOT.store(time::unix_from(t.year as i64, t.month as u32, t.day as u32, t.hour as u32, t.minute as u32, t.second as u32), Ordering::Relaxed);
    }

    let mut firmware = String::new();
    for &c in &b.vendor[..b.vendor_len] {
        firmware.push(c as char);
    }
    unsafe {
        hw::install(hw::Machine {
            cpu,
            acpi,
            smbios,
            pci,
            mem: stats,
            fb,
            firmware,
            firmware_rev: b.fw_rev,
            tsc_hz: time::tsc_hz(),
            lapic_ticks_per_ms: arch::apic::TICKS_PER_MS.load(Ordering::Relaxed),
            x2apic: arch::apic::is_x2apic(),
            avx_enabled: avx,
            boot_ms: 0,
            pagetable_bytes: pt_bytes,
            image: b.image,
            keyboard: kbd,
        });
    }
    net::init();
    drivers::xhci::init();
    drivers::ahci::init();
    drivers::hda::init();
    drivers::iwl::init();
    let usb_kbds = drivers::xhci::keyboards();
    if usb_kbds > 0 {
        hw::machine_mut().keyboard = if kbd == "none" { "USB keyboard (xHCI, native driver)" } else { "USB keyboard (xHCI) + PS/2" };
    }
    sys::telemetry::init();
    hw::machine_mut().boot_ms = time::uptime_ms();
    info!("boot complete in {} ms (firmware hand-off to UI)", hw::machine().boot_ms);

    let mut app = ui::App::new(gfx::Screen { info: fb });
    if let Some(cmd) = sys::config::get("autorun") {
        for c in cmd.split(';') {
            if let Some(o) = app.submit(c) {
                handle(&mut app, o);
            }
            app.run_pending();
        }
    }
    match mm::regions::selftest() {
        Ok(()) => info!("mem: allocator self-test ok"),
        Err(e) => warn!("mem: allocator self-test FAILED: {}", e),
    }
    sys::log::serial_fmt(format_args!("AIOS-READY\n"));
    run_loop(app)
}

fn handle(app: &mut ui::App, o: ui::shell::Outcome) {
    match o {
        ui::shell::Outcome::Reboot => {
            info!("reboot requested");
            app.push(ui::Entry::new(ui::Kind::System, "restarting...", alloc::vec![]));
            app.render();
            ai::local::save_learning(15_000);
            reboot()
        }
        ui::shell::Outcome::Shutdown => {
            info!("shutdown requested");
            app.push(ui::Entry::new(ui::Kind::System, "powering off...", alloc::vec![]));
            app.render();
            ai::local::save_learning(15_000);
            shutdown()
        }
        ui::shell::Outcome::Entries(v) => {
            if !v.is_empty() {
                app.show_console();
                for e in v {
                    app.push(e);
                }
            }
        }
        ui::shell::Outcome::Ai(prompt) => {
            app.show_console();
            if let Err(m) = ai::local::ask(&prompt, false) {
                app.push(ui::Entry::new(ui::Kind::Warn, "Juku", alloc::vec![m]));
            }
        }
        _ => {}
    }
}

/// Requests from the remote development service that need the UI.
fn service_remote(app: &mut ui::App) {
    let reqs: alloc::vec::Vec<_> = core::mem::take(&mut *net::devd::REQS.lock());
    for (id, r) in reqs {
        let res = match r {
            net::devd::Req::Run(cmd) => {
                let before = ui::FEED_SEQ.load(Ordering::Relaxed);
                if let Some(o) = app.submit(&cmd) {
                    handle(app, o);
                }
                app.run_pending();
                Ok(net::devd::render_feed(before).into_bytes())
            }
            net::devd::Req::Shot => Ok(app.snapshot()),
            net::devd::Req::Boot(image) => {
                app.push(ui::Entry::new(ui::Kind::System, "deploying a new build...", alloc::vec![alloc::format!("{} KB received over the network; hot-booting it now", image.len() / 1024)]));
                app.render();
                ai::local::save_learning(15_000);
                match sys::kexec::boot(&image) {
                    Err(e) => Err(alloc::string::String::from(e)),
                    Ok(never) => match never {},
                }
            }
        };
        net::devd::RESP.lock().push((id, res));
    }
}

/// (hot-deploy generation, image base)
pub fn boot_info() -> (u32, u64) {
    let b = unsafe { &*(&raw const BOOT) };
    (b.generation, b.image.0)
}

static LAST_CRASH: sys::sync::IrqLock<Option<String>> = sys::sync::IrqLock::new(None);

pub fn last_crash() -> Option<String> {
    LAST_CRASH.lock().clone()
}

fn run_loop(mut app: ui::App) -> ! {
    let mut live_seen = 0u64;
    let mut next_sample = 0u64;
    let mut next_caret = 0u64;
    let mut next_anim = 0u64;
    let mut iter_start = time::uptime_ms();
    loop {
        // a UI loop turn over 150 ms is a visible freeze: say so
        {
            let now = time::uptime_ms();
            let took = now - iter_start;
            if took > 150 && now > 15_000 {
                warn!("ui: the screen froze for {} ms", took);
            }
            iter_start = now;
        }
        while let Some(ev) = keyboard::EVENTS.pop() {
            ai::local::LAST_INPUT_MS.store(time::uptime_ms(), Ordering::Relaxed);
            if let Some(o) = app.key(ev) {
                handle(&mut app, o);
            }
        }
        // pointer: coalesce motion with unchanged buttons into one event
        let mut acc: Option<hw::mouse::MouseEvent> = None;
        while let Some(ev) = hw::mouse::EVENTS.pop() {
            ai::local::LAST_INPUT_MS.store(time::uptime_ms(), Ordering::Relaxed);
            match acc.as_mut() {
                Some(a) if a.buttons == ev.buttons && ev.wheel == 0 && a.wheel == 0 => {
                    a.dx += ev.dx;
                    a.dy += ev.dy;
                }
                _ => {
                    if let Some(a) = acc.take() {
                        if let Some(o) = app.pointer(a) {
                            handle(&mut app, o);
                        }
                    }
                    acc = Some(ev);
                }
            }
        }
        if let Some(a) = acc {
            if let Some(o) = app.pointer(a) {
                handle(&mut app, o);
            }
        }
        if app.pending() && !app.dirty {
            app.run_pending();
        }
        net::devd::maybe_start();
        ai::local::maybe_auto_learn();
        ai::local::maybe_autoload();
        ai::agent::poll();
        ai::cores::reap();
        net::maybe_sync_time();
        service_remote(&mut app);
        app.service();
        drivers::xhci::poll();
        drivers::xhci::hotplug();
        drivers::hda::poll();
        drivers::iwl::maybe_autoconnect();
        net::poll();
        if sys::task::poll_all() {
            net::poll();
        }
        let lv = ai::live_version();
        if lv != live_seen {
            live_seen = lv;
            app.set_live(ai::live());
        }
        {
            let mut out = ai::OUTBOX.lock();
            if !out.is_empty() {
                for e in out.drain(..) {
                    app.push(e);
                }
            }
        }
        let now = time::uptime_ms();
        if now >= next_sample {
            sys::telemetry::sample();
            app.dirty = true;
            next_sample = now + sys::tune::UI_REFRESH_MS.load(Ordering::Relaxed) as u64;
        }
        // a game in front: about 60 frames a second
        if now >= next_anim && app.animating() {
            app.dirty = true;
            next_anim = now + 16;
        }
        if now >= next_caret {
            app.tick_caret();
            next_caret = now + 530;
        }
        if app.dirty {
            app.render();
            continue;
        }
        // nothing to draw and nobody at the machine for a while: lend the
        // UI core to the AI until the next input
        let help = ui_help_wanted(now);
        ai::cores::set_ui_help(help);
        if help {
            if !ai::cores::ui_step() {
                // asleep (mwait) until AI work or an interrupt: idle time
                // for the load figure, like idle() below
                let t0 = arch::rdtsc();
                ai::cores::ui_wait();
                sys::telemetry::IDLE_CYCLES.fetch_add(arch::rdtsc() - t0, Ordering::Relaxed);
            }
            continue;
        }
        idle();
    }
}

/// Should the UI core help the AI now? (`ui_ai=off` never; otherwise after
/// `ui_ai_idle_min` minutes without keyboard or mouse input, default 5.)
fn ui_help_wanted(now: u64) -> bool {
    static NEXT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    static IDLE_MS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(u64::MAX);
    if now >= NEXT.load(Ordering::Relaxed) {
        NEXT.store(now + 5000, Ordering::Relaxed);
        let ms = if sys::config::get("ui_ai").map(|v| v == "off").unwrap_or(false) {
            u64::MAX
        } else {
            sys::config::get("ui_ai_idle_min").and_then(|v| v.parse::<u64>().ok()).unwrap_or(5).max(1) * 60_000
        };
        IDLE_MS.store(ms, Ordering::Relaxed);
    }
    ai::cores::running() && now.saturating_sub(ai::local::LAST_INPUT_MS.load(Ordering::Relaxed)) >= IDLE_MS.load(Ordering::Relaxed)
}

fn idle() {
    let t0 = arch::rdtsc();
    match sys::tune::IDLE_MODE.load(Ordering::Relaxed) {
        1 => unsafe {
            // Wake on interrupt even with IF=0 (ecx bit 0), then let it run.
            static WATCH: u64 = 0;
            arch::interrupts_disable();
            core::arch::asm!("monitor", in("rax") &WATCH as *const u64 as u64, in("ecx") 0, in("edx") 0, options(nostack));
            core::arch::asm!("mwait", in("eax") 0u32, in("ecx") 1u32, options(nostack));
            arch::interrupts_enable();
        },
        2 => {
            let end = t0 + time::tsc_hz() / 2000;
            while arch::rdtsc() < end {
                arch::pause();
            }
        }
        _ => arch::sti_hlt(),
    }
    sys::telemetry::IDLE_CYCLES.fetch_add(arch::rdtsc() - t0, Ordering::Relaxed);
}

pub fn reboot() -> ! {
    // UEFI runtime reset is the most reliable path on real firmware; fall
    // back to the ACPI reset register, then the 0xCF9 reset control.
    if !sys::config::runtime().0.is_null() {
        sys::config::runtime().reset(0);
    }
    unsafe {
        arch::outb(0xcf9, 0x06);
    }
    loop {
        arch::sti_hlt();
    }
}

pub fn shutdown() -> ! {
    if !sys::config::runtime().0.is_null() {
        sys::config::runtime().reset(2);
    }
    // ACPI S5 via PM1a_CNT as a fallback
    if let Some(a) = &hw::machine().acpi {
        if let (Some(port), Some((typ, _))) = (a.pm1a_cnt, a.s5) {
            unsafe { arch::outw(port, ((typ as u16) << 10) | (1 << 13)) };
        }
    }
    loop {
        arch::sti_hlt();
    }
}

// ------------------------------------------------------------ failure path

struct FixedBuf {
    buf: [u8; 512],
    len: usize,
}
impl Write for FixedBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &c in s.as_bytes() {
            if self.len < self.buf.len() {
                self.buf[self.len] = c;
                self.len += 1;
            }
        }
        Ok(())
    }
}

pub fn crash(args: core::fmt::Arguments) -> ! {
    arch::interrupts_disable();
    let mut fb = FixedBuf { buf: [0; 512], len: 0 };
    let _ = fb.write_fmt(args);
    let msg = core::str::from_utf8(&fb.buf[..fb.len]).unwrap_or("(unprintable)");
    // the UI core lending idle time to the AI: the AI's fault, back to the UI
    if ai::cores::ui_in_job() {
        sys::log::serial_fmt(format_args!("\n*** AI job fault on the UI core (contained): {}\n", msg));
        ai::cores::ui_job_crashed(msg);
    }
    // a fault on an AI core stops only the AI service, not the machine
    if ai::cores::on_ai_core() {
        sys::log::serial_fmt(format_args!("\n*** AI core fault (contained): {}\n", msg));
        ai::cores::fault(msg);
    }
    if sys::bg::on_bg_core() {
        sys::log::serial_fmt(format_args!("\n*** service core fault (contained): {}\n", msg));
        sys::bg::fault(msg);
    }
    sys::log::serial_fmt(format_args!("\n*** AI-OS CRASH: {}\n", msg));
    if let Some(info) = unsafe { *(&raw const CRASH_FB) } {
        gfx::panic_paint(&info, msg);
    }
    static IN_CRASH: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    if !IN_CRASH.swap(true, Ordering::SeqCst) {
        let generation = unsafe { (*(&raw const BOOT)).generation };
        // keep the message for the next boot (remote tools read it)
        let mut rec = FixedBuf { buf: [0; 512], len: 0 };
        let _ = write!(rec, "build {} gen {} at {} ms: {}", net::devd::BUILD, generation, time::uptime_ms(), msg);
        sys::config::runtime().set_var("AiosCrash", &rec.buf[..rec.len]);
        if generation > 0 {
            // a hot-deployed build crashed: roll back to the image on disk
            sys::log::serial_fmt(format_args!("rolling back to the disk image in 5 s\n"));
            time::spin_us(5_000_000);
            reboot();
        }
    }
    loop {
        unsafe { core::arch::asm!("cli; hlt") };
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    crash(format_args!("panic: {}", info))
}
