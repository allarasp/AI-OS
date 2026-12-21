//! xHCI (USB 3) host controller + USB HID boot-protocol keyboard.
//!
//! The EliteDesk 800 G3 Mini has no PS/2 port, so this is how the OS gets a
//! keyboard on real hardware. Polled: the main loop drains the event ring.
//! Supports keyboards on root ports (not yet behind external hubs).
//! Devices are set up at boot and again whenever they are plugged in; one
//! that fails to answer during setup is tried again a few times.

use crate::hw::keyboard;
use crate::hw::pci::Device;
use crate::mm::regions::alloc_dma32;
use crate::sys::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

const TRB_NORMAL: u32 = 1;
const TRB_SETUP: u32 = 2;
const TRB_DATA: u32 = 3;
const TRB_STATUS: u32 = 4;
const TRB_LINK: u32 = 6;
const TRB_ENABLE_SLOT: u32 = 9;
const TRB_DISABLE_SLOT: u32 = 10;
const TRB_ADDRESS_DEVICE: u32 = 11;
const TRB_CONFIGURE_EP: u32 = 12;
const EV_TRANSFER: u32 = 32;
const EV_CMD_DONE: u32 = 33;

const RING_TRBS: usize = 256;

/// Setup attempts per plug-in (the first at boot or on the plug event).
const MAX_TRIES: u8 = 5;

/// What a root port has.
#[derive(Clone, Copy, Default)]
struct PortSt {
    /// the device's slot (0: none set up)
    slot: u8,
    /// failed setup attempts since it was plugged in
    tries: u8,
    /// when to try again (uptime ms; 0: not waiting)
    next: u64,
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Trb {
    p: u64,
    s: u32,
    c: u32,
}

struct Ring {
    base: *mut Trb,
    idx: usize,
    cycle: u32,
}

impl Ring {
    fn new() -> Option<Ring> {
        let base = alloc_dma32((RING_TRBS * 16) as u64, 4096)? as *mut Trb;
        // link TRB back to the start, toggle cycle
        unsafe {
            write_volatile(base.add(RING_TRBS - 1), Trb { p: base as u64, s: 0, c: (TRB_LINK << 10) | (1 << 1) });
        }
        Some(Ring { base, idx: 0, cycle: 1 })
    }
    fn addr(&self) -> u64 {
        self.base as u64
    }
    /// Enqueue a TRB; returns its physical address.
    fn push(&mut self, p: u64, s: u32, c: u32) -> u64 {
        let a = unsafe { self.base.add(self.idx) };
        unsafe { write_volatile(a, Trb { p, s, c: (c & !1) | self.cycle }) };
        self.idx += 1;
        if self.idx == RING_TRBS - 1 {
            // hand the link TRB over with the current cycle, then wrap
            unsafe {
                let l = self.base.add(RING_TRBS - 1);
                let mut t = read_volatile(l);
                t.c = (t.c & !1) | self.cycle;
                write_volatile(l, t);
            }
            self.idx = 0;
            self.cycle ^= 1;
        }
        a as u64
    }
}

struct Kbd {
    slot: u8,
    dci: u8,
    /// Some(layout) for a mouse; None for a boot keyboard
    mouse: Option<crate::hw::mouse::Layout>,
    mps: u16,
    /// control endpoint + interface, for SET_REPORT (keyboard LEDs)
    ep0: Option<Ring>,
    iface: u8,
    ctl_buf: u64,
    ring: Ring,
    bufs: u64,
    prev: [u8; 8],
    held: Option<(u8, u64)>,
    next_repeat: u64,
}

pub struct Xhci {
    cap: u64,
    op: u64,
    rt: u64,
    db: u64,
    ctx64: bool,
    max_ports: u32,
    dcbaa: *mut u64,
    cmd: Ring,
    ev: *mut Trb,
    ev_idx: usize,
    ev_cycle: u32,
    kbds: Vec<Kbd>,
    led_gen: u32,
    ports: Vec<PortSt>,
    /// the slot being set up by `attach` (to free it if setup fails)
    cur_slot: u8,
    pub devices: Vec<String>,
    pub name: String,
}

/// PORTSC bits that are safe to write back (power, indicator, wake):
/// never echo the write-1-to-clear bits or PED (writing 1 disables).
const PORT_KEEP: u32 = (1 << 9) | (3 << 14) | (7 << 25);

unsafe impl Send for Xhci {}

pub static XHCI: IrqLock<Vec<Xhci>> = IrqLock::new(Vec::new());

fn r32(a: u64) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
fn w32(a: u64, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}
fn w64(a: u64, v: u64) {
    w32(a, v as u32);
    w32(a + 4, (v >> 32) as u32);
}

fn wait(mut f: impl FnMut() -> bool, ms: u64) -> bool {
    let end = crate::time::uptime_ms() + ms;
    while crate::time::uptime_ms() < end {
        if f() {
            return true;
        }
        core::hint::spin_loop();
    }
    f()
}

impl Xhci {
    fn portsc(&self, port: u32) -> u64 {
        self.op + 0x400 + 0x10 * (port as u64 - 1)
    }

    pub fn new(d: &Device) -> Result<Xhci, String> {
        let base = d.bars[0] & !0xf;
        if base == 0 {
            return Err("no MMIO BAR".into());
        }
        d.enable_bus_master();
        let caplen = r32(base) & 0xff;
        let hcs1 = r32(base + 4);
        let hcs2 = r32(base + 8);
        let hcc1 = r32(base + 0x10);
        let op = base + caplen as u64;
        let mut x = Xhci {
            cap: base,
            op,
            rt: base + (r32(base + 0x18) & !0x1f) as u64,
            db: base + (r32(base + 0x14) & !0x3) as u64,
            ctx64: hcc1 & (1 << 2) != 0,
            max_ports: hcs1 >> 24,
            dcbaa: core::ptr::null_mut(),
            cmd: Ring::new().ok_or("out of memory")?,
            ev: core::ptr::null_mut(),
            ev_idx: 0,
            ev_cycle: 1,
            kbds: Vec::new(),
            led_gen: 0,
            ports: vec![PortSt::default(); (hcs1 >> 24) as usize + 1],
            cur_slot: 0,
            devices: Vec::new(),
            name: String::from(d.name()),
        };
        x.bios_handoff(hcc1);

        // stop + reset
        w32(op, r32(op) & !1);
        wait(|| r32(op + 4) & 1 != 0, 100);
        w32(op, r32(op) | 2);
        if !wait(|| r32(op) & 2 == 0 && r32(op + 4) & (1 << 11) == 0, 1000) {
            return Err("controller reset timed out".into());
        }
        let max_slots = hcs1 & 0xff;
        w32(op + 0x38, (r32(op + 0x38) & !0xff) | max_slots);

        // device context base address array (+ scratchpad buffers)
        let dcbaa = alloc_dma32(2048, 4096).ok_or("out of memory")? as *mut u64;
        let n_scratch = (((hcs2 >> 21) & 0x1f) << 5) | ((hcs2 >> 27) & 0x1f);
        if n_scratch > 0 {
            let arr = alloc_dma32(n_scratch as u64 * 8, 4096).ok_or("out of memory")? as *mut u64;
            for i in 0..n_scratch as usize {
                unsafe { *arr.add(i) = alloc_dma32(4096, 4096).ok_or("out of memory")? };
            }
            unsafe { *dcbaa = arr as u64 };
        }
        x.dcbaa = dcbaa;
        w64(op + 0x30, dcbaa as u64);
        w64(op + 0x18, x.cmd.addr() | 1);

        // event ring: one segment
        let ev = alloc_dma32((RING_TRBS * 16) as u64, 4096).ok_or("out of memory")?;
        let erst = alloc_dma32(64, 64).ok_or("out of memory")? as *mut u64;
        unsafe {
            *erst = ev;
            *(erst.add(1) as *mut u32) = RING_TRBS as u32;
        }
        x.ev = ev as *mut Trb;
        let ir0 = x.rt + 0x20;
        w32(ir0 + 0x08, 1); // ERSTSZ
        w64(ir0 + 0x18, ev); // ERDP
        w64(ir0 + 0x10, erst as u64); // ERSTBA
        w32(ir0, 0); // IMAN: interrupts off (polled)

        w32(op, r32(op) | 1); // run
        if !wait(|| r32(op + 4) & 1 == 0, 100) {
            return Err("controller did not start".into());
        }
        crate::info!("xhci: {} ports, {} slots, {}-byte contexts, {} scratchpads", x.max_ports, max_slots, if x.ctx64 { 64 } else { 32 }, n_scratch);
        crate::time::spin_us(100_000); // let ports settle (USB debounce time)
        for p in 1..=x.max_ports {
            let ps = x.portsc(p);
            let sc = r32(ps);
            // the connection is known now: forget the change flag
            w32(ps, (sc & PORT_KEEP) | (1 << 17));
            if sc & 1 != 0 {
                x.try_attach(p, false);
            }
        }
        Ok(x)
    }

    /// Set a device up; on failure free its slot and plan another try.
    fn try_attach(&mut self, port: u32, reset: bool) -> bool {
        self.cur_slot = 0;
        let pi = port as usize;
        match self.attach(port, reset) {
            Ok(()) => {
                self.ports[pi] = PortSt { slot: self.cur_slot, tries: 0, next: 0 };
                true
            }
            Err(e) => {
                self.free_slot(self.cur_slot);
                self.cur_slot = 0;
                let pre = format!("port {}:", port);
                self.devices.retain(|d| !d.starts_with(&pre));
                let st = &mut self.ports[pi];
                st.slot = 0;
                st.tries += 1;
                if st.tries < MAX_TRIES {
                    // 0.5 s, 1 s, 2 s, 4 s
                    st.next = crate::time::uptime_ms() + (250u64 << st.tries.min(4));
                    crate::warn!("xhci: port {}: {} (try {} of {}, trying again)", port, e, st.tries, MAX_TRIES);
                } else {
                    st.next = 0;
                    crate::warn!("xhci: port {}: {} (gave up; plug it in again to retry)", port, e);
                }
                false
            }
        }
    }

    fn free_slot(&mut self, slot: u8) {
        if slot == 0 {
            return;
        }
        let _ = self.command(0, 0, (TRB_DISABLE_SLOT << 10) | ((slot as u32) << 24));
        unsafe { *self.dcbaa.add(slot as usize) = 0 };
    }

    /// The device on a port went away: forget it.
    fn detach(&mut self, port: u32) {
        let pi = port as usize;
        let slot = self.ports[pi].slot;
        self.ports[pi] = PortSt::default();
        let pre = format!("port {}:", port);
        self.devices.retain(|d| !d.starts_with(&pre));
        if slot == 0 {
            return;
        }
        for k in self.kbds.iter().filter(|k| k.slot == slot) {
            if k.mouse.is_some() {
                crate::hw::mouse::count_sub();
            } else {
                // let go of any key it was holding
                for &u in &k.prev[2..8] {
                    if u > 3 {
                        keyboard::set_held(u, false);
                    }
                }
                keyboard::set_hid_modifiers(0);
            }
        }
        self.kbds.retain(|k| k.slot != slot);
        self.free_slot(slot);
        crate::info!("xhci: port {}: device unplugged", port);
    }

    /// Plug and unplug, and the retries of devices that failed setup.
    fn hotplug(&mut self) {
        let now = crate::time::uptime_ms();
        for p in 1..=self.max_ports {
            let pi = p as usize;
            let ps = self.portsc(p);
            let sc = r32(ps);
            if sc & (1 << 17) != 0 {
                // connect status changed: ack it, then see what is there
                w32(ps, (sc & PORT_KEEP) | (1 << 17));
                if self.ports[pi].slot != 0 || self.ports[pi].tries > 0 {
                    self.detach(p);
                }
                if sc & 1 != 0 {
                    // give it the debounce time before setting it up
                    self.ports[pi].next = now + 150;
                    crate::info!("xhci: port {}: device plugged in", p);
                }
                continue;
            }
            let st = self.ports[pi];
            if sc & 1 == 0 {
                if st.slot != 0 {
                    self.detach(p);
                }
                continue;
            }
            if st.slot == 0 && st.next != 0 && now >= st.next {
                // a fresh plug-in gets a normal setup, a retry a port reset
                self.try_attach(p, st.tries > 0);
            }
        }
    }

    /// Take the controller from the BIOS (USB legacy support capability).
    fn bios_handoff(&self, hcc1: u32) {
        let mut off = ((hcc1 >> 16) & 0xffff) as u64 * 4;
        let mut guard = 0;
        while off != 0 && guard < 32 {
            let a = self.cap + off;
            let v = r32(a);
            if v & 0xff == 1 {
                w32(a, v | (1 << 24)); // OS owned
                if !wait(|| r32(a) & (1 << 16) == 0, 1000) {
                    crate::warn!("xhci: BIOS did not release the controller");
                }
                // disable SMIs on USB events
                // clear the SMI enables (low half), ack pending SMI status (RW1C)
                w32(a + 4, (r32(a + 4) & !0xffff) | 0xe000_0000);
                return;
            }
            let next = (v >> 8) & 0xff;
            if next == 0 {
                break;
            }
            off += next as u64 * 4;
            guard += 1;
        }
    }

    fn ring_db(&self, slot: u8, target: u8) {
        w32(self.db + slot as u64 * 4, target as u32);
    }

    /// Next event, if any.
    fn next_event(&mut self) -> Option<Trb> {
        let t = unsafe { read_volatile(self.ev.add(self.ev_idx)) };
        if t.c & 1 != self.ev_cycle {
            return None;
        }
        self.ev_idx += 1;
        if self.ev_idx == RING_TRBS {
            self.ev_idx = 0;
            self.ev_cycle ^= 1;
        }
        let erdp = self.ev as u64 + (self.ev_idx * 16) as u64;
        w64(self.rt + 0x20 + 0x18, erdp | (1 << 3));
        Some(t)
    }

    fn wait_event(&mut self, ty: u32, trb: u64, ms: u64) -> Result<Trb, String> {
        let end = crate::time::uptime_ms() + ms;
        loop {
            while let Some(e) = self.next_event() {
                let et = (e.c >> 10) & 0x3f;
                if et == ty && (trb == 0 || e.p == trb) {
                    let code = e.s >> 24;
                    if code != 1 && code != 13 {
                        return Err(format!("completion code {}", code));
                    }
                    return Ok(e);
                }
                if et == EV_TRANSFER {
                    self.handle_transfer(e);
                }
            }
            if crate::time::uptime_ms() > end {
                return Err(format!("timeout waiting for event {}", ty));
            }
            core::hint::spin_loop();
        }
    }

    fn command(&mut self, p: u64, s: u32, c: u32) -> Result<Trb, String> {
        let a = self.cmd.push(p, s, c);
        self.ring_db(0, 0);
        self.wait_event(EV_CMD_DONE, a, 500)
    }

    fn csz(&self) -> usize {
        if self.ctx64 {
            64
        } else {
            32
        }
    }

    fn attach(&mut self, port: u32, reset: bool) -> Result<(), String> {
        let ps = self.portsc(port);
        // USB2 ports need an explicit reset; USB3 ports enable themselves
        // (a retry resets either kind, to start the device over)
        if reset || r32(ps) & 2 == 0 {
            const KEEP: u32 = PORT_KEEP;
            w32(ps, (r32(ps) & KEEP) | (1 << 4));
            if !wait(|| r32(ps) & (1 << 21) != 0, 500) {
                return Err("port reset timed out".into());
            }
            // ack PRC, WRC and CSC (a reset may flag a connect change)
            w32(ps, (r32(ps) & KEEP) | (1 << 21) | (1 << 19) | (1 << 17));
            // reset recovery (USB 2.0 asks for 10 ms; slow keyboards like more)
            crate::time::spin_us(50_000);
        }
        let sc = r32(ps);
        if sc & 2 == 0 {
            return Err("port not enabled after reset".into());
        }
        let speed = (sc >> 10) & 0xf;
        let mps0: u32 = match speed {
            1 | 2 => 8,  // full / low
            3 => 64,      // high
            _ => 512,     // super
        };

        let ev = self.command(0, 0, TRB_ENABLE_SLOT << 10)?;
        let slot = (ev.c >> 24) as u8;
        self.cur_slot = slot;
        let csz = self.csz();
        let out = alloc_dma32(32 * csz as u64, 4096).ok_or("oom")?;
        unsafe { *self.dcbaa.add(slot as usize) = out };
        let input = alloc_dma32(33 * csz as u64, 4096).ok_or("oom")?;
        let mut ep0 = Ring::new().ok_or("oom")?;
        unsafe {
            let ctl = input as *mut u32;
            *ctl.add(1) = 0b11; // add slot + EP0
            let slotc = (input + csz as u64) as *mut u32;
            *slotc = (1 << 27) | (speed << 20);
            *slotc.add(1) = port << 16;
            let ep = (input + 2 * csz as u64) as *mut u32;
            *ep.add(1) = (3 << 1) | (4 << 3) | (mps0 << 16); // CErr=3, control
            *(ep.add(2) as *mut u64) = ep0.addr() | 1;
            *ep.add(4) = 8;
        }
        self.command(input, 0, (TRB_ADDRESS_DEVICE << 10) | ((slot as u32) << 24)).map_err(|e| format!("set address: {}", e))?;
        // SET_ADDRESS recovery time
        crate::time::spin_us(10_000);

        let buf = alloc_dma32(4096, 4096).ok_or("oom")?;
        // device descriptor
        self.control(slot, &mut ep0, 0x80, 6, 0x0100, 0, 18, buf).map_err(|e| format!("device descriptor: {}", e))?;
        let dd = unsafe { core::slice::from_raw_parts(buf as *const u8, 18) };
        let (vid, pid) = (u16::from_le_bytes([dd[8], dd[9]]), u16::from_le_bytes([dd[10], dd[11]]));
        // configuration descriptor (header, then full)
        self.control(slot, &mut ep0, 0x80, 6, 0x0200, 0, 9, buf).map_err(|e| format!("configuration: {}", e))?;
        let total = unsafe { u16::from_le_bytes([*(buf as *const u8).add(2), *(buf as *const u8).add(3)]) }.min(1024);
        self.control(slot, &mut ep0, 0x80, 6, 0x0200, 0, total, buf).map_err(|e| format!("configuration: {}", e))?;
        let cfg = unsafe { core::slice::from_raw_parts(buf as *const u8, total as usize) }.to_vec();
        let cfg_value = cfg[5];

        // find a boot keyboard interface and its interrupt-IN endpoint
        let mut i = 0;
        let mut found: Option<(u8, u8, u16, u8)> = None; // iface, ep addr, mps, interval
        let mut cur_iface: Option<u8> = None;
        let mut is_mouse = false;
        let mut cur_mouse = false;
        let mut hid_len = 0u16;
        let mut cur_hid_len = 0u16;
        let mut class_desc = String::from("device");
        while i + 2 <= cfg.len() {
            let len = cfg[i] as usize;
            if len < 2 || i + len > cfg.len() {
                break;
            }
            match cfg[i + 1] {
                4 => {
                    let (cls, sub, proto) = (cfg[i + 5], cfg[i + 6], cfg[i + 7]);
                    // boot keyboards and mice (boot or report protocol)
                    cur_mouse = cls == 3 && proto == 2;
                    cur_iface = if cls == 3 && ((sub == 1 && proto == 1) || proto == 2) { Some(cfg[i + 2]) } else { None };
                    class_desc = match (cls, proto) {
                        (3, 1) => "keyboard".into(),
                        (3, 2) => "mouse".into(),
                        (3, _) => "HID device".into(),
                        (8, _) => "mass storage".into(),
                        (9, _) => "hub".into(),
                        (0xe0, _) => "wireless".into(),
                        _ => format!("class {:#x}", cls),
                    };
                }
                0x21 if len >= 9 => cur_hid_len = u16::from_le_bytes([cfg[i + 7], cfg[i + 8]]),
                5 => {
                    if let (Some(ifc), None) = (cur_iface, found) {
                        let addr = cfg[i + 2];
                        if addr & 0x80 != 0 && cfg[i + 3] & 3 == 3 {
                            found = Some((ifc, addr, u16::from_le_bytes([cfg[i + 4], cfg[i + 5]]) & 0x7ff, cfg[i + 6]));
                            is_mouse = cur_mouse;
                            hid_len = cur_hid_len;
                        }
                    }
                }
                _ => {}
            }
            i += len;
        }
        self.devices.push(format!("port {}: {:04x}:{:04x} {} ({})", port, vid, pid, class_desc, ["?", "full", "low", "high", "super", "super+"].get(speed as usize).unwrap_or(&"?")));
        let Some((ifc, ep_addr, mps, interval)) = found else {
            return Ok(()); // not a keyboard; leave it addressed
        };
        self.control(slot, &mut ep0, 0x00, 9, cfg_value as u16, 0, 0, buf).map_err(|e| format!("set configuration: {}", e))?;
        let mut layout = None;
        if is_mouse {
            // report protocol with the device's own layout (gives the wheel);
            // boot protocol if the descriptor can't be understood
            let n = hid_len.clamp(1, 1024);
            if hid_len > 0 && self.control(slot, &mut ep0, 0x81, 6, 0x2200, ifc as u16, n, buf).is_ok() {
                let d = unsafe { core::slice::from_raw_parts(buf as *const u8, n as usize) }.to_vec();
                layout = crate::hw::mouse::Layout::parse(&d);
            }
            if layout.is_some() {
                let _ = self.control(slot, &mut ep0, 0x21, 0x0b, 1, ifc as u16, 0, buf); // SET_PROTOCOL report
            } else {
                let _ = self.control(slot, &mut ep0, 0x21, 0x0b, 0, ifc as u16, 0, buf);
                layout = Some(crate::hw::mouse::Layout::BOOT);
            }
        } else {
            let _ = self.control(slot, &mut ep0, 0x21, 0x0b, 0, ifc as u16, 0, buf); // SET_PROTOCOL boot
        }
        let _ = self.control(slot, &mut ep0, 0x21, 0x0a, 0, ifc as u16, 0, buf); // SET_IDLE 0

        // configure the interrupt IN endpoint
        let epn = (ep_addr & 0xf) as u32;
        let dci = (epn * 2 + 1) as u8;
        let ring = Ring::new().ok_or("oom")?;
        // xHCI interval is 2^n * 125us
        let ival = if speed >= 3 { (interval.clamp(1, 16) - 1) as u32 } else { (31 - (interval.max(1) as u32 * 8).leading_zeros()).clamp(3, 10) };
        unsafe {
            core::ptr::write_bytes(input as *mut u8, 0, 33 * csz);
            let ctl = input as *mut u32;
            *ctl.add(1) = 1 | (1 << dci);
            let slotc = (input + csz as u64) as *mut u32;
            *slotc = ((dci as u32) << 27) | (speed << 20);
            *slotc.add(1) = port << 16;
            let ep = (input + (dci as u64 + 1) * csz as u64) as *mut u32;
            *ep = ival << 16;
            *ep.add(1) = (3 << 1) | (7 << 3) | ((mps as u32) << 16); // interrupt IN
            *(ep.add(2) as *mut u64) = ring.addr() | 1;
            *ep.add(4) = (mps as u32) << 16 | 8;
        }
        self.command(input, 0, (TRB_CONFIGURE_EP << 10) | ((slot as u32) << 24)).map_err(|e| format!("configure endpoint: {}", e))?;
        let bufs = alloc_dma32(4096, 4096).ok_or("oom")?;
        let xfer = if layout.is_some() { mps.clamp(1, 64) } else { 8 };
        let mut k = Kbd { slot, dci, mouse: layout, mps: xfer, ep0: Some(ep0), iface: ifc, ctl_buf: buf, ring, bufs, prev: [0; 8], held: None, next_repeat: 0 };
        for n in 0..16u64 {
            k.ring.push(bufs + n * 64, xfer as u32, (TRB_NORMAL << 10) | (1 << 5) | (1 << 2));
        }
        self.ring_db(slot, dci);
        if let Some(l) = layout {
            crate::hw::mouse::count_add();
            crate::info!("xhci: USB mouse {:04x}:{:04x} on port {} ({})", vid, pid, port, if l.wheel.is_some() { "report protocol, wheel" } else { "boot protocol" });
        } else {
            crate::info!("xhci: USB keyboard {:04x}:{:04x} on port {} (slot {}, ep {:#x})", vid, pid, port, slot, ep_addr);
        }
        self.kbds.push(k);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn control(&mut self, slot: u8, ring: &mut Ring, rt: u8, req: u8, val: u16, idx: u16, len: u16, buf: u64) -> Result<(), String> {
        let setup = rt as u64 | (req as u64) << 8 | (val as u64) << 16 | (idx as u64) << 32 | (len as u64) << 48;
        let input = rt & 0x80 != 0;
        let trt = if len == 0 { 0 } else if input { 3 } else { 2 };
        ring.push(setup, 8, (TRB_SETUP << 10) | (1 << 6) | (trt << 16));
        if len > 0 {
            ring.push(buf, len as u32, (TRB_DATA << 10) | ((input as u32) << 16));
        }
        let st = ring.push(0, 0, (TRB_STATUS << 10) | (1 << 5) | (((!input || len == 0) as u32) << 16));
        self.ring_db(slot, 1);
        // a device may take up to 500 ms to answer a standard request
        let ms = if rt == 0x21 && req == 0x09 { 150 } else { 500 };
        self.wait_event(EV_TRANSFER, st, ms).map(|_| ())
    }

    fn handle_transfer(&mut self, e: Trb) {
        let slot = (e.c >> 24) as u8;
        let dci = ((e.c >> 16) & 0x1f) as u8;
        let Some(k) = self.kbds.iter_mut().find(|k| k.slot == slot && k.dci == dci) else { return };
        let code = e.s >> 24;
        // the event points at the TRB; recover which buffer it used
        let trb = unsafe { read_volatile(e.p as *const Trb) };
        if code == 1 || code == 13 {
            if let Some(l) = k.mouse {
                let got = (k.mps as u32).saturating_sub(e.s & 0xff_ffff) as usize;
                let r = unsafe { core::slice::from_raw_parts(trb.p as *const u8, got.max(3)) };
                if let Some(ev) = l.decode(r) {
                    crate::hw::mouse::push(ev);
                }
            } else {
                let r = unsafe { core::ptr::read_volatile(trb.p as *const [u8; 8]) };
                process_report(k, &r);
            }
        }
        // recycle the buffer
        k.ring.push(trb.p, k.mps as u32, (TRB_NORMAL << 10) | (1 << 5) | (1 << 2));
        let (s, d) = (k.slot, k.dci);
        self.ring_db(s, d);
    }

    pub fn poll(&mut self) {
        while let Some(e) = self.next_event() {
            if (e.c >> 10) & 0x3f == EV_TRANSFER {
                self.handle_transfer(e);
            }
        }
        // typematic repeat in software
        let now = crate::time::uptime_ms();
        for k in &mut self.kbds {
            if k.mouse.is_some() {
                continue;
            }
            if let Some((usage, since)) = k.held {
                if now > since + 450 && now >= k.next_repeat {
                    keyboard::press(usage);
                    k.next_repeat = now + 35;
                }
            }
        }
        // mirror Caps/Num Lock on the keyboard LEDs
        let gen = keyboard::LED_GEN.load(core::sync::atomic::Ordering::Relaxed);
        if gen != self.led_gen {
            self.led_gen = gen;
            for i in 0..self.kbds.len() {
                if self.kbds[i].mouse.is_some() {
                    continue;
                }
                let Some(mut ep0) = self.kbds[i].ep0.take() else { continue };
                let (slot, iface, buf) = (self.kbds[i].slot, self.kbds[i].iface, self.kbds[i].ctl_buf);
                unsafe { core::ptr::write_volatile(buf as *mut u8, keyboard::leds()) };
                // SET_REPORT(output, id 0), one byte
                let _ = self.control(slot, &mut ep0, 0x21, 0x09, 0x0200, iface as u16, 1, buf);
                self.kbds[i].ep0 = Some(ep0);
            }
        }
    }

    pub fn keyboards(&self) -> usize {
        self.kbds.iter().filter(|k| k.mouse.is_none()).count()
    }
}

fn process_report(k: &mut Kbd, r: &[u8; 8]) {
    keyboard::set_hid_modifiers(r[0]);
    for &u in &k.prev[2..8] {
        if u > 3 && !r[2..8].contains(&u) {
            keyboard::set_held(u, false);
        }
    }
    for &u in &r[2..8] {
        if u > 3 {
            keyboard::set_held(u, true);
        }
    }
    let mut newest = None;
    for &u in &r[2..8] {
        if u > 3 && !k.prev[2..8].contains(&u) {
            keyboard::press(u);
            if !keyboard::is_lock(u) {
                newest = Some(u);
            }
        }
    }
    let now = crate::time::uptime_ms();
    if let Some(u) = newest {
        k.held = Some((u, now));
        k.next_repeat = 0;
    } else if let Some((u, _)) = k.held {
        if !r[2..8].contains(&u) {
            k.held = None;
        }
    }
    k.prev = *r;
}

/// Stop every controller's DMA (before handing the machine to a new kernel).
pub fn quiesce() {
    for x in XHCI.lock().iter() {
        w32(x.op, r32(x.op) & !1); // USBCMD.R/S = 0
        wait(|| r32(x.op + 4) & 1 != 0, 50); // USBSTS.HCH
    }
}

pub fn init() {
    let m = crate::hw::machine();
    for d in m.pci.iter().filter(|d| d.class == 0x0c && d.subclass == 0x03 && d.prog_if == 0x30) {
        match Xhci::new(d) {
            Ok(x) => XHCI.lock().push(x),
            Err(e) => crate::warn!("xhci {:02x}:{:02x}.{}: {}", d.bus, d.dev, d.func, e),
        }
    }
}

pub fn poll() {
    if let Some(mut g) = XHCI.try_lock() {
        for x in g.iter_mut() {
            x.poll();
        }
    }
}

/// Plug-in, unplug and setup retries: from the main loop only (a setup
/// can take a while), at most every 250 ms.
pub fn hotplug() {
    static NEXT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    let now = crate::time::uptime_ms();
    if now < NEXT.load(core::sync::atomic::Ordering::Relaxed) {
        return;
    }
    NEXT.store(now + 250, core::sync::atomic::Ordering::Relaxed);
    if let Some(mut g) = XHCI.try_lock() {
        for x in g.iter_mut() {
            x.hotplug();
        }
    }
}

pub fn keyboards() -> usize {
    XHCI.lock().iter().map(|x| x.keyboards()).sum()
}

pub fn describe() -> Vec<String> {
    let g = XHCI.lock();
    let mut v = Vec::new();
    for x in g.iter() {
        v.push(format!("{}: {} ports, {} keyboard(s), {} mouse/mice", x.name, x.max_ports, x.keyboards(), x.kbds.len() - x.keyboards()));
        for d in &x.devices {
            v.push(format!("  {}", d));
        }
    }
    if v.is_empty() {
        v.push(String::from("no xHCI controller driven"));
    }
    if crate::hw::mouse::present() {
        v.push(format!("mouse reports received: {}", crate::hw::mouse::RECEIVED.load(core::sync::atomic::Ordering::Relaxed)));
    }
    v
}

pub fn owns(d: &Device) -> bool {
    d.class == 0x0c && d.subclass == 0x03 && d.prog_if == 0x30 && !XHCI.lock().is_empty()
}
