//! Intel Wi-Fi (iwlwifi "mvm" family; the EliteDesk has an AC 3168,
//! 8086:24fb). Step 1 of the bring-up (docs/WIFI.md): find the card, reach
//! its registers, read the hardware revision, power up the device's MAC
//! (the "APM" sequence), check the radio kill switch, and power it down
//! again. Firmware upload and the radio come in the next steps, each
//! verified on the machine. Register offsets are from Intel's published
//! iwlwifi interface (iwl-csr.h, iwl-prph.h).

use crate::hw::pci::Device;
use crate::sys::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// control and status registers (BAR 0)
const CSR_HW_IF_CONFIG: u64 = 0x000;
const CSR_INT_MASK: u64 = 0x00c;
const CSR_RESET: u64 = 0x020;
const CSR_GP_CNTRL: u64 = 0x024;
const CSR_HW_REV: u64 = 0x028;
const CSR_GIO_CHICKEN_BITS: u64 = 0x100;
const CSR_DBG_HPET_MEM: u64 = 0x240;
const HBUS_TARG_PRPH_WADDR: u64 = 0x444;
const HBUS_TARG_PRPH_RADDR: u64 = 0x448;
const HBUS_TARG_PRPH_WDAT: u64 = 0x44c;
const HBUS_TARG_PRPH_RDAT: u64 = 0x450;

const HW_IF_HAP_WAKE_L1A: u32 = 0x0008_0000;
const RESET_SW: u32 = 0x80;
const GP_MAC_CLOCK_READY: u32 = 0x1;
const GP_INIT_DONE: u32 = 0x4;
const GP_MAC_ACCESS_REQ: u32 = 0x8;
const GP_GOING_TO_SLEEP: u32 = 0x10;
const GP_HW_RF_KILL_SW: u32 = 0x0800_0000;
const GIO_L1A_NO_L0S_RX: u32 = 0x0080_0000;

// periphery registers (through the HBUS window)
const APMG_CLK_EN: u32 = 0x3004;
const APMG_PCIDEV_STT: u32 = 0x3048;
const APMG_RTC_INT_STT: u32 = 0x3060;
const APMG_CLK_DMA: u32 = 0x200;
const APMG_L1_ACT_DIS: u32 = 0x800;

/// PCI ids of the mvm family this driver is written for.
pub fn supported(vendor: u16, device: u16) -> Option<&'static str> {
    if vendor != 0x8086 {
        return None;
    }
    Some(match device {
        0x24fb => "Intel Dual Band Wireless-AC 3168",
        0x3165 | 0x3166 => "Intel Dual Band Wireless-AC 3165",
        0x095a | 0x095b => "Intel Dual Band Wireless-AC 7265",
        0x24f3 | 0x24f4 => "Intel Dual Band Wireless-AC 8260",
        _ => return None,
    })
}

pub struct Card {
    pub pci: (u8, u8, u8),
    pub name: &'static str,
    base: u64,
    pub hw_rev: u32,
    pub clock_us: Option<u64>,
    pub rf_kill: bool,
    pub notes: Vec<String>,
}

static CARD: IrqLock<Option<Card>> = IrqLock::new(None);

fn r32(a: u64) -> u32 {
    unsafe { core::ptr::read_volatile(a as *const u32) }
}
fn w32(a: u64, v: u32) {
    unsafe { core::ptr::write_volatile(a as *mut u32, v) }
}

impl Card {
    fn r(&self, off: u64) -> u32 {
        r32(self.base + off)
    }
    fn w(&self, off: u64, v: u32) {
        w32(self.base + off, v)
    }
    fn set(&self, off: u64, bits: u32) {
        self.w(off, self.r(off) | bits)
    }
    fn clear(&self, off: u64, bits: u32) {
        self.w(off, self.r(off) & !bits)
    }

    /// Wait until (reg & mask) == want; microseconds taken.
    fn poll(&self, off: u64, mask: u32, want: u32, max_us: u64) -> Option<u64> {
        let mut t = 0;
        while t <= max_us {
            if self.r(off) & mask == want {
                return Some(t);
            }
            crate::time::spin_us(10);
            t += 10;
        }
        None
    }

    /// Keep the MAC awake for periphery access.
    fn grab(&self) -> bool {
        self.set(CSR_GP_CNTRL, GP_MAC_ACCESS_REQ);
        self.poll(CSR_GP_CNTRL, GP_MAC_CLOCK_READY | GP_GOING_TO_SLEEP, GP_MAC_CLOCK_READY, 15_000).is_some()
    }
    fn release(&self) {
        self.clear(CSR_GP_CNTRL, GP_MAC_ACCESS_REQ);
    }
    fn prph_read(&self, addr: u32) -> u32 {
        self.w(HBUS_TARG_PRPH_RADDR, (addr & 0x000f_ffff) | (3 << 24));
        self.r(HBUS_TARG_PRPH_RDAT)
    }
    fn prph_write(&self, addr: u32, v: u32) {
        self.w(HBUS_TARG_PRPH_WADDR, (addr & 0x000f_ffff) | (3 << 24));
        self.w(HBUS_TARG_PRPH_WDAT, v);
    }

    /// Power up the device's MAC (iwl_pcie_apm_init for the 7000 family).
    fn apm_init(&mut self) -> Result<(), String> {
        self.set(CSR_GIO_CHICKEN_BITS, GIO_L1A_NO_L0S_RX);
        self.set(CSR_DBG_HPET_MEM, 0xffff_0000);
        self.set(CSR_HW_IF_CONFIG, HW_IF_HAP_WAKE_L1A);
        self.set(CSR_GP_CNTRL, GP_INIT_DONE);
        self.clock_us = self.poll(CSR_GP_CNTRL, GP_MAC_CLOCK_READY, GP_MAC_CLOCK_READY, 25_000);
        if self.clock_us.is_none() {
            return Err("the MAC clock did not become ready".into());
        }
        if !self.grab() {
            return Err("no access to the periphery registers".into());
        }
        self.prph_write(APMG_CLK_EN, APMG_CLK_DMA);
        crate::time::spin_us(20);
        let pcidev = self.prph_read(APMG_PCIDEV_STT);
        self.prph_write(APMG_PCIDEV_STT, pcidev | APMG_L1_ACT_DIS);
        self.prph_write(APMG_RTC_INT_STT, 0xffff_ffff);
        let clk = self.prph_read(APMG_CLK_EN);
        self.release();
        self.notes.push(format!("periphery: clock enable {:#x}, PCI device state {:#x}", clk, pcidev));
        if clk & APMG_CLK_DMA == 0 {
            return Err(format!("the DMA clock did not start ({:#x})", clk));
        }
        Ok(())
    }

    /// Back to the reset state (radio and MAC off).
    fn apm_stop(&self) {
        self.clear(CSR_GP_CNTRL, GP_INIT_DONE);
        self.set(CSR_RESET, RESET_SW);
        crate::time::spin_us(20);
    }
}

fn probe(d: &Device, name: &'static str) -> Result<Card, String> {
    let base = d.bars[0] & !0xf;
    if base == 0 {
        return Err("no register BAR".into());
    }
    d.enable_bus_master();
    let mut c = Card { pci: (d.bus, d.dev, d.func), name, base, hw_rev: 0, clock_us: None, rf_kill: false, notes: Vec::new() };
    c.w(CSR_INT_MASK, 0); // interrupts stay off: AI-OS polls
    c.hw_rev = c.r(CSR_HW_REV);
    if c.hw_rev == 0xffff_ffff {
        return Err("the card does not answer (all ones)".into());
    }
    // a clean start: software reset, then power up
    c.set(CSR_RESET, RESET_SW);
    crate::time::spin_us(20);
    c.apm_init()?;
    c.rf_kill = c.r(CSR_GP_CNTRL) & GP_HW_RF_KILL_SW == 0;
    c.apm_stop();
    Ok(c)
}

pub fn init() {
    let m = crate::hw::machine();
    for d in m.pci.iter() {
        let Some(name) = supported(d.vendor, d.device) else { continue };
        match probe(d, name) {
            Ok(c) => {
                crate::info!("wifi: {} at {:02x}:{:02x}.{}, hardware revision {:#x}, MAC clock ready in {} us, radio {}", c.name, d.bus, d.dev, d.func, c.hw_rev, c.clock_us.unwrap_or(0), if c.rf_kill { "switched off (RF kill)" } else { "enabled" });
                *CARD.lock() = Some(c);
                return;
            }
            Err(e) => crate::warn!("wifi: {} at {:02x}:{:02x}.{}: {}", name, d.bus, d.dev, d.func, e),
        }
    }
}

pub fn owns(d: &Device) -> bool {
    CARD.lock().as_ref().map(|c| c.pci == (d.bus, d.dev, d.func)).unwrap_or(false)
}

/// Lines for the `wifi` command.
pub fn describe() -> Vec<String> {
    let g = CARD.lock();
    let Some(c) = g.as_ref() else {
        let found: Vec<String> = crate::hw::machine().pci.iter().filter(|d| d.class == 0x02 && d.subclass == 0x80).map(|d| format!("{:04x}:{:04x} at {:02x}:{:02x}.{}", d.vendor, d.device, d.bus, d.dev, d.func)).collect();
        return if found.is_empty() { alloc::vec!["no Wi-Fi card found".into()] } else { alloc::vec![format!("Wi-Fi card(s) without a driver: {}", found.join(", "))] };
    };
    let mut v = alloc::vec![
        format!("{} at {:02x}:{:02x}.{}", c.name, c.pci.0, c.pci.1, c.pci.2),
        format!("hardware revision {:#x} (type {:#x}, step {})", c.hw_rev, (c.hw_rev >> 4) & 0xfff, c.hw_rev & 0x3),
        format!("power-up: MAC clock ready in {} us", c.clock_us.unwrap_or(0)),
        format!("radio: {}", if c.rf_kill { "switched off by the hardware kill switch" } else { "enabled" }),
    ];
    v.extend(c.notes.iter().cloned());
    v.push("next steps: firmware upload, scan, connect (docs/WIFI.md)".into());
    v
}
