//! Intel Wi-Fi (iwlwifi "mvm" family; the EliteDesk has an AC 3168,
//! 8086:24fb). Bring-up in verified steps (docs/WIFI.md):
//! 1. at boot: find the card, read its revision, power the MAC up (the
//!    "APM" sequence), read the radio kill switch, power it down again;
//! 2. `wifi start`: the receive ring, the first-boot ("INIT") firmware
//!    uploaded through the service DMA channel, the card's CPU released,
//!    its ALIVE notification read from the receive ring, then stopped.
//! Register offsets and sequences follow Intel's iwlwifi driver (dual
//! BSD/GPL: iwl-csr.h, iwl-fh.h, iwl-prph.h, pcie/trans.c, pcie/rx.c).
//! All DMA memory is below 4 GB; interrupts stay masked (AI-OS polls).

use crate::hw::pci::Device;
use crate::sys::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// control and status registers (BAR 0)
const CSR_HW_IF_CONFIG: u64 = 0x000;
const CSR_INT_COALESCING: u64 = 0x004;
const CSR_INT: u64 = 0x008;
const CSR_FH_INT_STATUS: u64 = 0x010;
const HBUS_TARG_MEM_RADDR: u64 = 0x40c;
const HBUS_TARG_MEM_RDAT: u64 = 0x41c;
const FH_INT_TX_MASK: u32 = 0x3;
const CSR_UCODE_DRV_GP1_CLR: u64 = 0x05c;
const CSR_MBOX_SET: u64 = 0x088;
const CSR_MAC_SHADOW_REG_CTRL: u64 = 0x0a8;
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
const HW_IF_PCI_OWN_SET: u32 = 0x0040_0000;
const RESET_SW: u32 = 0x80;
const RESET_MASTER_DISABLED: u32 = 0x100;
const RESET_STOP_MASTER: u32 = 0x200;
const INT_ALIVE: u32 = 1;
const INT_FH_TX: u32 = 1 << 27;
const INT_FH_RX: u32 = 1 << 31;
const GIO_DIS_L0S_EXIT_TIMER: u32 = 0x2000_0000;

// flow handler (DMA) registers
const FH_TFDIB_CTRL0_SRVC: u64 = 0x1900 + 0x8 * 9;
const FH_TFDIB_CTRL1_SRVC: u64 = 0x1900 + 0x8 * 9 + 4;
const FH_KW_MEM_ADDR: u64 = 0x197c;
const FH_SRVC_SRAM_ADDR: u64 = 0x19c8;
const FH_RSCSR_STTS_WPTR: u64 = 0x1bc0;
const FH_RSCSR_RBDCB_BASE: u64 = 0x1bc4;
const FH_RSCSR_WPTR: u64 = 0x1bc8;
const FH_RSCSR_RDPTR: u64 = 0x1bcc;
const FH_RCSR_CONFIG: u64 = 0x1c00;
const FH_RCSR_RBDCB_WPTR: u64 = 0x1c08;
const FH_RCSR_FLUSH_RB_REQ: u64 = 0x1c10;
const FH_TCSR_CONFIG_SRVC: u64 = 0x1d00 + 0x20 * 9;
const FH_TCSR_BUF_STS_SRVC: u64 = 0x1d00 + 0x20 * 9 + 8;
const FH_TSSR_TX_STATUS: u64 = 0x1eb0;
const FH_TB_MAX: usize = 0x2_0000;
const RX_BUFS: usize = 64;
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
const APMG_PS_CTRL: u32 = 0x300c;
const APMG_RTC_INT_RFKILL: u32 = 0x1000_0000;
const SCD_TXFACT: u32 = 0xa0_2c10;
const SCD_GP_CTRL: u32 = 0xa0_2c00 + 0x1a8;
const LMPM_CHICK: u32 = 0xa0_1ff8;
const FW_EXT_START: u32 = 0x4_0000;
const FW_EXT_END: u32 = 0x5_7fff;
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

/// DMA memory for the card (below 4 GB, kept for the card's lifetime).
struct Dma {
    rbd: u64,
    stts: u64,
    bufs: u64,
    kw: u64,
    chunk: u64,
    /// a zeroed TFD ring (256 x 128 bytes) every TX queue points at until
    /// queues are really used
    tfd: u64,
}

pub struct Card {
    pub pci: (u8, u8, u8),
    pub name: &'static str,
    pub fw_file: &'static str,
    base: u64,
    dma: Option<Dma>,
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
        self.set(CSR_GIO_CHICKEN_BITS, GIO_DIS_L0S_EXIT_TIMER);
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
        self.prph_write(APMG_RTC_INT_STT, APMG_RTC_INT_RFKILL);
        // power source: the main supply (iwl_pcie_set_pwr)
        let ps = self.prph_read(APMG_PS_CTRL);
        self.prph_write(APMG_PS_CTRL, ps & !0x0300_0000);
        let clk = self.prph_read(APMG_CLK_EN);
        self.release();
        self.notes.push(format!("periphery: clock enable {:#x}, PCI device state {:#x}", clk, pcidev));
        if clk & APMG_CLK_DMA == 0 {
            return Err(format!("the DMA clock did not start ({:#x})", clk));
        }
        Ok(())
    }

    /// Back to the reset state (radio and MAC off): stop bus mastering
    /// first, so the card no longer touches host memory.
    fn apm_stop(&self) {
        self.set(CSR_RESET, RESET_STOP_MASTER);
        let _ = self.poll(CSR_RESET, RESET_MASTER_DISABLED, RESET_MASTER_DISABLED, 100);
        self.set(CSR_RESET, RESET_SW);
        crate::time::spin_us(5000);
        self.clear(CSR_GP_CNTRL, GP_INIT_DONE);
    }
}

fn probe(d: &Device, name: &'static str) -> Result<Card, String> {
    let base = d.bars[0] & !0xf;
    if base == 0 {
        return Err("no register BAR".into());
    }
    d.enable_bus_master();
    // the PCIe root port above the card forwards its DMA only with bus
    // mastering on (firmware leaves it off when nothing used the card)
    let mut notes = Vec::new();
    for b in crate::hw::machine().pci.iter().filter(|b| b.class == 0x06 && b.subclass == 0x04) {
        let buses = b.read(0x18);
        if (buses >> 8) & 0xff == d.bus as u32 {
            let before = b.read(4) & 0xffff;
            b.enable_bus_master();
            notes.push(format!("bridge {:02x}:{:02x}.{} command {:#x} -> {:#x}", b.bus, b.dev, b.func, before, b.read(4) & 0xffff));
        }
    }
    let fw_file = match d.device {
        0x24fb => "iwlwifi-3168-29.ucode",
        _ => "",
    };
    let mut c = Card { pci: (d.bus, d.dev, d.func), name, fw_file, base, dma: None, hw_rev: 0, clock_us: None, rf_kill: false, notes };
    c.w(CSR_INT_MASK, 0); // interrupts stay off: AI-OS polls
    c.hw_rev = c.r(CSR_HW_REV);
    if c.hw_rev == 0xffff_ffff {
        return Err("the card does not answer (all ones)".into());
    }
    // a clean start: software reset (5 ms, as Intel's driver), then power up
    c.set(CSR_RESET, RESET_SW);
    crate::time::spin_us(5000);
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
            Ok(mut c) => {
                // reserve the DMA memory now: later the model's weights may
                // fill everything below 4 GB
                if let Err(e) = c.dma() {
                    crate::warn!("wifi: {}", e);
                }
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

// ------------------------------------------------------------ step 2

fn rd32(a: u64) -> u32 {
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    unsafe { core::ptr::read_volatile(a as *const u32) }
}

/// The firmware file from /aios/firmware/ on any volume.
fn read_firmware(name: &str) -> Result<Vec<u8>, String> {
    for (vol, _, _) in crate::fs::volumes() {
        if let Ok(d) = crate::fs::read(vol, &format!("/aios/firmware/{}", name)) {
            return Ok(d);
        }
    }
    Err(format!("{} is not in /aios/firmware/ (copy it there with 'tools/aios put')", name))
}

/// The sections of one firmware image (TLV type 19 regular, 20 INIT) up to
/// the CPU separator: (device address, bytes).
fn image_sections(fw: &[u8], tlv: u32) -> Result<Vec<(u32, &[u8])>, String> {
    if fw.len() < 88 || fw[4..8] != [0x49, 0x57, 0x4c, 0x0a] {
        return Err("not an iwlwifi TLV firmware file".into());
    }
    let mut v = Vec::new();
    let mut off = 88;
    let mut done = false;
    while off + 8 <= fw.len() {
        let t = u32::from_le_bytes(fw[off..off + 4].try_into().unwrap());
        let l = u32::from_le_bytes(fw[off + 4..off + 8].try_into().unwrap()) as usize;
        let body = fw.get(off + 8..off + 8 + l).ok_or("truncated firmware file")?;
        if t == tlv && !done && l >= 4 {
            let addr = u32::from_le_bytes(body[..4].try_into().unwrap());
            if addr == 0xffff_cccc || addr == 0xaaaa_bbbb {
                done = true;
            } else {
                v.push((addr, &body[4..]));
            }
        }
        off += 8 + ((l + 3) & !3);
    }
    if v.is_empty() {
        return Err(format!("no sections of image type {}", tlv));
    }
    Ok(v)
}

/// The PHY_SKU value of the firmware file (TLV 23): radio type, step, dash.
fn phy_sku(fw: &[u8]) -> Option<u32> {
    let mut off = 88;
    while off + 8 <= fw.len() {
        let t = u32::from_le_bytes(fw[off..off + 4].try_into().ok()?);
        let l = u32::from_le_bytes(fw[off + 4..off + 8].try_into().ok()?) as usize;
        if t == 23 && l == 4 {
            return Some(u32::from_le_bytes(fw.get(off + 8..off + 12)?.try_into().ok()?));
        }
        off += 8 + ((l + 3) & !3);
    }
    None
}

impl Card {
    /// iwl_mvm_nic_config: the radio configuration from the firmware's
    /// PHY_SKU and the MAC step, written before the upload.
    fn nic_config(&mut self, phy: u32) {
        let (ty, step, dash) = (phy & 3, (phy >> 2) & 3, (phy >> 4) & 3);
        let val = (self.hw_rev & 0xf) | ty << 10 | step << 14 | dash << 12 | 0x200;
        let mask = 0xf | 0xc00 | 0xc000 | 0x3000 | 0x200 | 0x100;
        let v = self.r(CSR_HW_IF_CONFIG);
        self.w(CSR_HW_IF_CONFIG, (v & !mask) | val);
        if self.grab() {
            let ps = self.prph_read(APMG_PS_CTRL);
            self.prph_write(APMG_PS_CTRL, ps | 0x0040_0000);
            self.release();
        }
    }

    /// Words of the card's own memory (HBUS_TARG_MEM), for error tables.
    fn sram_words(&self, addr: u32, n: usize) -> Vec<u32> {
        if !self.grab() {
            return Vec::new();
        }
        self.w(HBUS_TARG_MEM_RADDR, addr);
        let v = (0..n).map(|_| self.r(HBUS_TARG_MEM_RDAT)).collect();
        self.release();
        v
    }

    fn dma(&mut self) -> Result<&Dma, String> {
        if self.dma.is_none() {
            let a = |n: usize, al: u64| crate::mm::regions::alloc_dma32(n as u64, al).ok_or("no DMA memory below 4 GB");
            self.dma = Some(Dma { rbd: a(256 * 4, 256)?, stts: a(16, 16)?, bufs: a(RX_BUFS * 4096, 4096)?, kw: a(4096, 4096)?, chunk: a(FH_TB_MAX, 4096)?, tfd: a(256 * 128, 256)? });
        }
        Ok(self.dma.as_ref().unwrap())
    }

    /// The receive ring (iwl_pcie_rx_hw_init for one queue, 4 KB buffers).
    fn rx_init(&mut self) -> Result<(), String> {
        let (rbd, stts, bufs) = {
            let d = self.dma()?;
            (d.rbd, d.stts, d.bufs)
        };
        unsafe {
            core::ptr::write_bytes(stts as *mut u8, 0, 16);
            for i in 0..RX_BUFS {
                core::ptr::write_volatile((rbd as *mut u32).add(i), ((bufs + i as u64 * 4096) >> 8) as u32);
                core::ptr::write_bytes((bufs + i as u64 * 4096) as *mut u8, 0, 16);
            }
        }
        if !self.grab() {
            return Err("no access to the card (receive setup)".into());
        }
        self.w(FH_RCSR_CONFIG, 0);
        self.w(FH_RCSR_RBDCB_WPTR, 0);
        self.w(FH_RCSR_FLUSH_RB_REQ, 0);
        self.w(FH_RSCSR_RDPTR, 0);
        self.w(FH_RSCSR_WPTR, 0);
        self.w(FH_RSCSR_RBDCB_BASE, (rbd >> 8) as u32);
        self.w(FH_RSCSR_STTS_WPTR, (stts >> 4) as u32);
        // enable, ignore RXF empty, interrupts to host, 4 KB buffers,
        // RB timeout 0x11, 256 descriptors
        self.w(FH_RCSR_CONFIG, 0x8000_0000 | 0x4 | 0x1000 | (0x11 << 4) | (8 << 20));
        // hand the card the buffers (a multiple of 8)
        self.w(FH_RSCSR_WPTR, RX_BUFS as u32 & !7);
        self.release();
        unsafe { core::ptr::write_volatile((self.base + CSR_INT_COALESCING) as *mut u8, 0x40) };
        Ok(())
    }

    /// Transmit side, as far as the first boot needs: the keep-warm page,
    /// the scheduler's FIFOs off.
    fn tx_init(&mut self) -> Result<(), String> {
        let (kw, tfd) = {
            let d = self.dma()?;
            (d.kw, d.tfd)
        };
        if !self.grab() {
            return Err("no access to the card (transmit setup)".into());
        }
        self.prph_write(SCD_TXFACT, 0);
        self.w(FH_KW_MEM_ADDR, (kw >> 4) as u32);
        for q in 0..31u64 {
            let reg = match q {
                0..=15 => 0x19d0 + 4 * q,
                16..=19 => 0x1bf0 + 4 * (q - 16),
                _ => 0x1b20 + 4 * (q - 20),
            };
            self.w(reg, (tfd >> 8) as u32);
        }
        let g = self.prph_read(SCD_GP_CTRL);
        self.prph_write(SCD_GP_CTRL, g | (1 << 18) | 1);
        self.release();
        // shadow registers (7000 family)
        self.set(CSR_MAC_SHADOW_REG_CTRL, 0x800f_ffff);
        Ok(())
    }

    /// One chunk through the service DMA channel (iwl_pcie_load_firmware_chunk).
    fn load_chunk(&mut self, dst: u32, data: &[u8]) -> Result<u64, String> {
        let buf = self.dma()?.chunk;
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), buf as *mut u8, data.len()) };
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.w(CSR_FH_INT_STATUS, FH_INT_TX_MASK);
        self.w(CSR_INT, INT_FH_TX);
        if self.r(CSR_INT) & INT_FH_TX != 0 {
            return Err(format!("the upload-done bit stays set (FH_INT {:#x})", self.r(CSR_FH_INT_STATUS)));
        }
        if !self.grab() {
            return Err("no access to the card (firmware upload)".into());
        }
        self.w(FH_TCSR_CONFIG_SRVC, 0); // pause
        self.w(FH_SRVC_SRAM_ADDR, dst);
        self.w(FH_TFDIB_CTRL0_SRVC, buf as u32);
        self.w(FH_TFDIB_CTRL1_SRVC, (((buf >> 32) as u32 & 0xf) << 28) | data.len() as u32);
        self.w(FH_TCSR_BUF_STS_SRVC, (1 << 20) | (1 << 12) | 0x3);
        self.w(FH_TCSR_CONFIG_SRVC, 0x8000_0000 | 0x0010_0000); // enable, interrupt at the end
        self.release();
        match self.poll(CSR_INT, INT_FH_TX, INT_FH_TX, 5_000_000) {
            Some(us) => {
                self.w(CSR_FH_INT_STATUS, FH_INT_TX_MASK);
                self.w(CSR_INT, INT_FH_TX);
                Ok(us)
            }
            None => Err(format!("chunk to {:#x} ({} bytes) did not complete: CSR_INT {:#x}, TX status {:#x}", dst, data.len(), self.r(CSR_INT), self.r(FH_TSSR_TX_STATUS))),
        }
    }

    fn load_image(&mut self, secs: &[(u32, &[u8])], log: &mut Vec<String>) -> Result<(), String> {
        for (i, (addr, data)) in secs.iter().enumerate() {
            let ext = *addr >= FW_EXT_START && *addr <= FW_EXT_END;
            let mut us = 0;
            for (k, chunk) in data.chunks(FH_TB_MAX).enumerate() {
                let dst = addr + (k * FH_TB_MAX) as u32;
                if ext {
                    if !self.grab() {
                        return Err("no access to the card".into());
                    }
                    let v = self.prph_read(LMPM_CHICK);
                    self.prph_write(LMPM_CHICK, v | 1);
                    self.release();
                }
                let r = self.load_chunk(dst, chunk);
                if ext && self.grab() {
                    let v = self.prph_read(LMPM_CHICK);
                    self.prph_write(LMPM_CHICK, v & !1);
                    self.release();
                }
                us += r?;
            }
            log.push(format!("section {}: {} KB to {:#x}{} in {} us", i, data.len() / 1024, addr, if ext { " (extended)" } else { "" }, us));
        }
        Ok(())
    }

    /// The first notification in the receive ring: (command, payload).
    fn wait_rx(&self, max_ms: u64) -> Option<(u8, u8, Vec<u8>)> {
        let d = self.dma.as_ref()?;
        for _ in 0..max_ms * 10 {
            let closed = rd32(d.stts) & 0xfff;
            if closed > 0 {
                let b = d.bufs;
                let len_flags = rd32(b);
                let len = (len_flags & 0x3fff) as usize;
                let hdr = rd32(b + 4);
                let payload: Vec<u8> = (0..len.min(128).saturating_sub(4)).map(|i| unsafe { core::ptr::read_volatile((b + 8 + i as u64) as *const u8) }).collect();
                return Some((hdr as u8, (hdr >> 8) as u8, payload));
            }
            crate::time::spin_us(100);
        }
        None
    }

    fn stop(&self) {
        if self.grab() {
            self.w(FH_RCSR_CONFIG, 0);
            self.release();
        }
        self.w(CSR_INT_MASK, 0);
        self.w(CSR_INT, 0xffff_ffff);
        self.apm_stop();
    }

    /// Step 2: boot the INIT firmware and read its ALIVE notification.
    fn boot_init(&mut self, log: &mut Vec<String>) -> Result<(), String> {
        if self.fw_file.is_empty() {
            return Err("no firmware file is known for this card yet".into());
        }
        let fw = read_firmware(self.fw_file)?;
        let secs = image_sections(&fw, 20)?;
        log.push(format!("{}: {} KB, INIT image of {} sections", self.fw_file, fw.len() / 1024, secs.len()));
        // take the card from the firmware/management engine
        self.set(CSR_HW_IF_CONFIG, HW_IF_PCI_OWN_SET);
        if self.poll(CSR_HW_IF_CONFIG, HW_IF_PCI_OWN_SET, HW_IF_PCI_OWN_SET, 200).is_none() {
            return Err("the card is not ready (another agent owns it)".into());
        }
        self.set(CSR_MBOX_SET, 1 << 5);
        // start_hw: a full software reset, then own the card again
        self.set(CSR_RESET, RESET_SW);
        crate::time::spin_us(5000);
        self.set(CSR_HW_IF_CONFIG, HW_IF_PCI_OWN_SET);
        if self.poll(CSR_HW_IF_CONFIG, HW_IF_PCI_OWN_SET, HW_IF_PCI_OWN_SET, 200).is_none() {
            return Err("the card is not ready after its reset".into());
        }
        self.set(CSR_MBOX_SET, 1 << 5);
        self.w(CSR_INT_MASK, 0);
        self.w(CSR_INT, 0xffff_ffff);
        self.w(CSR_UCODE_DRV_GP1_CLR, 0x2);
        self.w(CSR_UCODE_DRV_GP1_CLR, 0x4);
        self.w(CSR_INT, 0xffff_ffff);
        self.apm_init()?;
        let phy = phy_sku(&fw).ok_or("the firmware file has no PHY_SKU")?;
        self.nic_config(phy);
        log.push(format!("radio config from PHY_SKU {:#x}: HW_IF_CONFIG {:#x}", phy, self.r(CSR_HW_IF_CONFIG)));
        self.rx_init()?;
        self.tx_init()?;
        log.push(format!("before upload: RESET {:#x}, GP_CNTRL {:#x}, INT {:#x}, PCI command {:#x}", self.r(CSR_RESET), self.r(CSR_GP_CNTRL), self.r(CSR_INT), crate::hw::pci::read32(self.pci.0, self.pci.1, self.pci.2, 4) & 0xffff));
        self.load_image(&secs, log)?;
        // release the card's CPU
        let t0 = crate::time::uptime_ms();
        self.w(CSR_RESET, 0);
        match self.wait_rx(2000) {
            Some((cmd, group, p)) => {
                let status = if p.len() >= 2 { u16::from_le_bytes([p[0], p[1]]) } else { 0 };
                log.push(format!("notification {:#x} (group {}) after {} ms, status {:#06x}{}; CSR_INT {:#x}", cmd, group, crate::time::uptime_ms() - t0, status, if cmd == 1 && status == 0xcafe { " = ALIVE" } else { "" }, self.r(CSR_INT)));
                if cmd == 1 && p.len() >= 40 {
                    let w = |i: usize| u32::from_le_bytes(p[i..i + 4].try_into().unwrap());
                    log.push(format!("firmware {}.{}, error table at {:#x}", w(4), w(8), w(20)));
                    if status != 0xcafe {
                        let e = self.sram_words(w(20), 12);
                        if e.len() == 12 {
                            log.push(format!("error {:#x}: hw status {:#x} {:#x}, branch {:#x}, interrupt {:#x} {:#x}, data {:#x} {:#x} {:#x}", e[1], e[2], e[3], e[4], e[5], e[6], e[7], e[8], e[9]));
                        }
                    }
                }
                if cmd != 1 || status != 0xcafe {
                    return Err("the first notification is not ALIVE with status OK".into());
                }
                Ok(())
            }
            None => Err(format!("no notification within 2 s (CSR_INT {:#x}, GP_CNTRL {:#x}, FH_RX bit {})", self.r(CSR_INT), self.r(CSR_GP_CNTRL), self.r(CSR_INT) & INT_FH_RX != 0)),
        }
    }
}

/// `wifi start`: step 2 of the bring-up. The card is stopped afterwards.
pub fn start() -> Vec<String> {
    let mut g = CARD.lock();
    let Some(c) = g.as_mut() else { return alloc::vec!["no supported Wi-Fi card".into()] };
    let mut log = Vec::new();
    let t0 = crate::time::uptime_ms();
    let r = c.boot_init(&mut log);
    c.stop();
    match r {
        Ok(()) => log.push(format!("the firmware is alive ({} ms in all); the card is stopped again", crate::time::uptime_ms() - t0)),
        Err(e) => log.push(format!("stopped: {}", e)),
    }
    for l in &log {
        crate::info!("wifi: {}", l);
    }
    log
}
