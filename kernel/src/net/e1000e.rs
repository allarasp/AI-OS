//! Intel gigabit Ethernet: 8254x/82574 (e1000/e1000e) and the PCH-integrated
//! I217/I218/I219 family found in the EliteDesk 800 G3 (I219-LM).
//!
//! Polled operation with legacy descriptors: zero interrupts, zero locks on
//! the hot path. The main loop polls; at 1 Gbit/s a 64-entry ring is plenty
//! for an interactive system.

use crate::hw::pci::Device;
use alloc::vec::Vec;

const CTRL: u32 = 0x0000;
const STATUS: u32 = 0x0008;
const EERD: u32 = 0x0014;
const CTRL_EXT: u32 = 0x0018;
const IMC: u32 = 0x00d8;
const RCTL: u32 = 0x0100;
const TCTL: u32 = 0x0400;
const TIPG: u32 = 0x0410;
const IOSFPC: u32 = 0x0f28;
const RDBAL: u32 = 0x2800;
const RDBAH: u32 = 0x2804;
const RDLEN: u32 = 0x2808;
const RDH: u32 = 0x2810;
const RDT: u32 = 0x2818;
const RXDCTL: u32 = 0x2828;
const TDBAL: u32 = 0x3800;
const TDBAH: u32 = 0x3804;
const TDLEN: u32 = 0x3808;
const TDH: u32 = 0x3810;
const TDT: u32 = 0x3818;
const TXDCTL: u32 = 0x3828;
const TARC0: u32 = 0x3840;
const RFCTL: u32 = 0x5008;
const MTA: u32 = 0x5200;
const RAL0: u32 = 0x5400;
const RAH0: u32 = 0x5404;
const FWSM: u32 = 0x5b54;
const MDIC: u32 = 0x0020;
const EXTCNF_CTRL: u32 = 0x0f00;
const PHY_CTRL: u32 = 0x0f10;
const H2ME: u32 = 0x5b50;
const FEXTNVM11: u32 = 0x5bbc;
const TARC1: u32 = 0x3940;
const TXDCTL1: u32 = 0x3928;
/// PCI config: descriptor ring status (Sunrise Point+ erratum)
const PCICFG_DESC_RING_STATUS: u16 = 0xe4;
const FLUSH_DESC_REQUIRED: u32 = 0x100;

/// 256 x 2 KiB: ~30 ms of line-rate 100 Mbit/s traffic, enough to ride
/// out a full-frame redraw between polls
const N_RX: usize = 256;
const N_TX: usize = 64;
const BUF: usize = 2048;

#[repr(C)]
#[derive(Clone, Copy)]
struct RxDesc {
    addr: u64,
    len: u16,
    csum: u16,
    status: u8,
    errors: u8,
    special: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TxDesc {
    addr: u64,
    len: u16,
    cso: u8,
    cmd: u8,
    status: u8,
    css: u8,
    special: u16,
}

pub struct E1000 {
    mmio: u64,
    rx: *mut RxDesc,
    tx: *mut TxDesc,
    rx_bufs: u64,
    tx_bufs: u64,
    rx_next: usize,
    tx_next: usize,
    pub mac: [u8; 6],
    pub model: &'static str,
    pub pch: bool,
    pub rx_packets: u64,
    pub tx_packets: u64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_errors: u64,
    pub rx_missed: u64,
    pub promisc: bool,
    tx_clean: usize,
    /// frames the hardware reported as transmitted
    pub tx_done: u64,
    tx_pending_since: u64,
    pub tx_recoveries: u32,
    pub notes: Vec<alloc::string::String>,
    pci: (u8, u8, u8),
    warm: bool,
}

unsafe impl Send for E1000 {}

/// Device IDs we drive. The PCH parts (I217/I218/I219) share registers with
/// the 82574 but must not be globally reset without the PHY dance; we keep
/// the PHY state the firmware left behind.
pub fn supported(d: &Device) -> Option<(&'static str, bool)> {
    if d.vendor != 0x8086 || d.class != 0x02 {
        return None;
    }
    Some(match d.device {
        0x100e | 0x100f | 0x10d3 | 0x10f6 | 0x150c => ("Intel 8254x/82574", false),
        0x153a | 0x153b => ("Intel I217", true),
        0x155a | 0x1559 | 0x15a0 | 0x15a1 | 0x15a2 | 0x15a3 => ("Intel I218", true),
        0x156f | 0x1570 | 0x15b7 | 0x15b8 | 0x15b9 | 0x15bb | 0x15bc | 0x15bd | 0x15be | 0x15d6 | 0x15d7 | 0x15d8 | 0x15e3 | 0x15d9 | 0x15fa | 0x15fb | 0x15fc
        | 0x15f9 | 0x0d4e | 0x0d4f | 0x0d4c | 0x0d4d | 0x0d53 | 0x0d55 | 0x15f4 | 0x15f5 | 0x1a1e | 0x1a1f | 0x1a1c | 0x1a1d => ("Intel I219", true),
        _ => return None,
    })
}

impl E1000 {
    fn r(&self, reg: u32) -> u32 {
        unsafe { core::ptr::read_volatile((self.mmio + reg as u64) as *const u32) }
    }
    fn w(&self, reg: u32, v: u32) {
        unsafe { core::ptr::write_volatile((self.mmio + reg as u64) as *mut u32, v) }
    }

    pub fn new(d: &Device, warm: bool) -> Option<E1000> {
        let (model, pch) = supported(d)?;
        let mmio = d.bars[0] & !0xf;
        if mmio == 0 || d.bars[0] & 1 == 1 {
            return None;
        }
        d.enable_bus_master();
        let rx = crate::mm::regions::alloc_dma32((N_RX * 16) as u64, (N_RX * 16) as u64)?;
        let tx = crate::mm::regions::alloc_dma32((N_TX * 16) as u64, (N_TX * 16) as u64)?;
        let rx_bufs = crate::mm::regions::alloc_dma32((N_RX * BUF) as u64, 4096)?;
        let tx_bufs = crate::mm::regions::alloc_dma32((N_TX * BUF) as u64, 4096)?;
        let mut n = E1000 {
            mmio,
            rx: rx as *mut RxDesc,
            tx: tx as *mut TxDesc,
            rx_bufs,
            tx_bufs,
            rx_next: 0,
            tx_next: 0,
            mac: [0; 6],
            model,
            pch,
            rx_packets: 0,
            tx_packets: 0,
            rx_bytes: 0,
            tx_bytes: 0,
            rx_errors: 0,
            rx_missed: 0,
            promisc: false,
            tx_clean: 0,
            tx_done: 0,
            tx_pending_since: 0,
            tx_recoveries: 0,
            notes: Vec::new(),
            pci: (d.bus, d.dev, d.func),
            warm,
        };
        n.init();
        n.warm = false; // later re-inits (transmit recovery) do reset
        Some(n)
    }

    fn init(&mut self) {
        self.w(IMC, 0xffff_ffff);
        self.w(RCTL, 0);
        self.w(TCTL, 0);
        crate::time::spin_us(10_000);
        if self.pch {
            // undocumented FEXTNVM11 bit: without it a reset can hang the
            // whole datapath on I219 (iPXE INTEL_RST_HANG, Linux MULR fix)
            self.w(FEXTNVM11, self.r(FEXTNVM11) | (1 << 13));
            self.pch_prepare();
        }
        // MAC reset: the only reliable way to clear transmit/receive rings
        // the firmware's driver left behind. On PCH parts the PHY is left
        // alone (its reset is broken there: iPXE INTEL_NO_PHY_RST).
        // I219: a transmit ring that was ever programmed only restarts after
        // a MAC reset, even if it was cleanly disabled (measured on hardware)
        self.mac_reset();
        // Tell the management engine a driver is now in charge.
        self.w(CTRL_EXT, self.r(CTRL_EXT) | (1 << 28));
        // Link up, auto-speed detection; clear PHY reset / link reset.
        let ctrl = (self.r(CTRL) | (1 << 6) | (1 << 5)) & !((1 << 31) | (1 << 3));
        self.w(CTRL, ctrl);

        self.read_mac();
        // The firmware's UNDI driver may leave extended Rx descriptors on;
        // we use the legacy format.
        self.w(RFCTL, self.r(RFCTL) & !(1 << 15));
        for i in 0..128 {
            self.w(MTA + i * 4, 0);
        }

        // queues must be disabled (and seen disabled) before their base,
        // length, head or tail change (iPXE intel_disable_ring)
        for q in [RXDCTL, TXDCTL] {
            self.w(q, self.r(q) & !(1 << 25));
            for _ in 0..1000 {
                if self.r(q) & (1 << 25) == 0 {
                    break;
                }
                crate::time::spin_us(100);
            }
        }
        unsafe {
            for i in 0..N_RX {
                *self.rx.add(i) = RxDesc { addr: self.rx_bufs + (i * BUF) as u64, len: 0, csum: 0, status: 0, errors: 0, special: 0 };
            }
            for i in 0..N_TX {
                *self.tx.add(i) = TxDesc { addr: self.tx_bufs + (i * BUF) as u64, len: 0, cso: 0, cmd: 0, status: 1, css: 0, special: 0 };
            }
        }
        self.w(RDBAL, self.rx as u64 as u32);
        self.w(RDBAH, (self.rx as u64 >> 32) as u32);
        self.w(RDLEN, (N_RX * 16) as u32);
        self.w(RDH, 0);
        self.w(RDT, (N_RX - 1) as u32);
        self.rx_next = 0;
        // Queue enable (bit 25) is ignored by the 82574 but required on the
        // PCH parts.
        self.w(RXDCTL, self.r(RXDCTL) | (1 << 25));
        // EN | BAM (broadcast) | SECRC (strip CRC) | 2 KiB buffers
        self.w(RCTL, (1 << 1) | (1 << 15) | (1 << 26));

        self.w(TDBAL, self.tx as u64 as u32);
        self.w(TDBAH, (self.tx as u64 >> 32) as u32);
        self.w(TDLEN, (N_TX * 16) as u32);
        self.w(TDH, 0);
        self.w(TDT, 0);
        self.tx_next = 0;
        self.tx_clean = 0;
        // queue enable only, as iPXE (known good on I219 after firmware)
        self.w(TXDCTL, self.r(TXDCTL) | (1 << 25));
        if !self.pch {
            self.w(TIPG, 0x0060_2008);
        }
        // EN | PSP | CT=15 | COLD=0x40
        self.w(TCTL, (self.r(TCTL) & !((0xff << 4) | (0x3ff << 12))) | (1 << 1) | (1 << 3) | (0x0f << 4) | (0x40 << 12));
    }

    fn pci_read(&self, off: u16) -> u32 {
        crate::hw::pci::read32(self.pci.0, self.pci.1, self.pci.2, off & !3) >> ((off & 3) * 8)
    }

    /// Undo what the firmware / management engine may have left behind on
    /// the PCH-integrated MAC before we take it over.
    fn pch_prepare(&mut self) {
        // 1. Ultra-low-power mode: ask the ME to release the PHY.
        if self.r(FWSM) & (1 << 15) != 0 {
            let h = self.r(H2ME);
            if h & (1 << 11) != 0 || self.r(FWSM) & (1 << 10) != 0 {
                self.w(H2ME, (h & !(1 << 11)) | (1 << 12));
                for _ in 0..30 {
                    if self.r(FWSM) & (1 << 10) == 0 {
                        break;
                    }
                    crate::time::spin_us(10_000);
                }
                self.w(H2ME, self.r(H2ME) & !(1 << 12));
                self.notes.push("asked the management engine to leave ultra-low-power mode".into());
            }
        }
        // 2. PHY forced onto SMBus (ME-only data path): back to the MAC.
        let ext = self.r(CTRL_EXT);
        if ext & (1 << 11) != 0 {
            self.w(CTRL_EXT, ext & !(1 << 11));
            self.notes.push("PHY was forced to SMBus; switched back to the MAC".into());
        }
        // 3. note whether the firmware left the rings hung (the MAC reset
        // below clears that state)
        if self.pci_read(PCICFG_DESC_RING_STATUS) & FLUSH_DESC_REQUIRED != 0 {
            self.notes.push("firmware left the descriptor rings hung; cleared by MAC reset".into());
        }
        self.w(RCTL, 0);
        self.w(TCTL, 0);
        crate::time::spin_us(1000);
    }

    fn mac_reset(&mut self) {
        let ctrl = self.r(CTRL);
        self.w(CTRL, ctrl | (1 << 26));
        crate::time::spin_us(20_000);
        for _ in 0..1000 {
            if self.r(CTRL) & (1 << 26) == 0 {
                break;
            }
            crate::time::spin_us(100);
        }
        // link up, auto-speed; clear link reset and forced speed/duplex
        let c = (ctrl | (1 << 6) | (1 << 5)) & !((1 << 3) | (1 << 11) | (1 << 12) | (1 << 26) | (1 << 31));
        self.w(CTRL, c);
        crate::time::spin_us(20_000);
        self.w(IMC, 0xffff_ffff);
    }

    /// One 512-byte dummy descriptor through our own ring.
    fn flush_tx_ring(&mut self) {
        unsafe {
            for i in 0..N_TX {
                *self.tx.add(i) = TxDesc { addr: self.tx_bufs + (i * BUF) as u64, len: 0, cso: 0, cmd: 0, status: 0, css: 0, special: 0 };
            }
            let d = &mut *self.tx;
            d.len = 512;
            d.cmd = 1 << 1; // IFCS
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.w(TDBAL, self.tx as u64 as u32);
        self.w(TDBAH, (self.tx as u64 >> 32) as u32);
        self.w(TDLEN, (N_TX * 16) as u32);
        self.w(TDH, 0);
        self.w(TDT, 0);
        self.w(TCTL, self.r(TCTL) | (1 << 1));
        self.w(TDT, 1);
        crate::time::spin_us(250);
    }

    fn flush_rx_ring(&mut self) {
        let rctl = self.r(RCTL);
        self.w(RCTL, rctl & !(1 << 1));
        crate::time::spin_us(150);
        let rxdctl = (self.r(RXDCTL) & 0xffff_c000) | 0x1f | (1 << 8) | (1 << 24);
        self.w(RXDCTL, rxdctl);
        self.w(RCTL, rctl | (1 << 1));
        crate::time::spin_us(150);
        self.w(RCTL, rctl & !(1 << 1));
    }

    /// Account for frames the hardware finished; detect a stuck transmitter.
    fn reap(&mut self) {
        while self.tx_clean != self.tx_next {
            let st = unsafe { core::ptr::read_volatile(&(*self.tx.add(self.tx_clean)).status) };
            if st & 1 == 0 {
                break;
            }
            self.tx_done += 1;
            self.tx_clean = (self.tx_clean + 1) % N_TX;
            self.tx_pending_since = crate::time::uptime_ms();
        }
    }

    /// Milliseconds the oldest queued frame has waited (0 if none).
    pub fn tx_stalled_ms(&mut self) -> u64 {
        self.reap();
        if self.tx_clean == self.tx_next {
            0
        } else {
            crate::time::uptime_ms().saturating_sub(self.tx_pending_since)
        }
    }

    /// Restart after a transmit stall: full MAC reset and fresh rings.
    pub fn recover_tx(&mut self) {
        self.tx_recoveries += 1;
        let promisc = self.promisc;
        self.init();
        if promisc {
            self.set_promisc(true);
        }
    }

    fn read_mac(&mut self) {
        let lo = self.r(RAL0);
        let hi = self.r(RAH0);
        if lo != 0 && lo != 0xffff_ffff {
            self.mac = [lo as u8, (lo >> 8) as u8, (lo >> 16) as u8, (lo >> 24) as u8, hi as u8, (hi >> 8) as u8];
            // the address filter only matches when Address Valid is set;
            // firmware may have cleared it when it stopped
            self.w(RAH0, (hi & 0xffff) | (1 << 31));
        } else {
            // EEPROM words 0..2 (82574 EERD format)
            for i in 0..3u32 {
                self.w(EERD, 1 | (i << 2));
                let mut v = 0;
                for _ in 0..10_000 {
                    v = self.r(EERD);
                    if v & 2 != 0 {
                        break;
                    }
                }
                let word = (v >> 16) as u16;
                self.mac[i as usize * 2] = word as u8;
                self.mac[i as usize * 2 + 1] = (word >> 8) as u8;
            }
            let m = self.mac;
            self.w(RAL0, u32::from_le_bytes([m[0], m[1], m[2], m[3]]));
            self.w(RAH0, u16::from_le_bytes([m[4], m[5]]) as u32 | (1 << 31));
        }
    }

    /// Frames the card dropped because no receive descriptor was free
    /// (MPC is clear-on-read, so accumulate).
    pub fn missed(&mut self) -> u64 {
        self.rx_missed += self.r(0x4010) as u64;
        self.rx_missed
    }

    pub fn link_up(&self) -> bool {
        self.r(STATUS) & 2 != 0
    }

    pub fn speed_mbps(&self) -> u32 {
        match (self.r(STATUS) >> 6) & 3 {
            0 => 10,
            1 => 100,
            _ => 1000,
        }
    }

    /// Accept every unicast/multicast frame (fallback when the address
    /// filter is suspected; smoltcp filters by MAC itself).
    pub fn set_promisc(&mut self, on: bool) {
        let r = self.r(RCTL);
        self.w(RCTL, if on { r | (1 << 3) | (1 << 4) } else { r & !((1 << 3) | (1 << 4)) });
        self.promisc = on;
    }

    /// Stop all DMA (before handing the machine to a new kernel).
    pub fn stop(&self) {
        self.w(IMC, 0xffff_ffff);
        self.w(RCTL, 0);
        self.w(TCTL, 0);
        for q in [RXDCTL, TXDCTL] {
            self.w(q, self.r(q) & !(1 << 25));
            for _ in 0..1000 {
                if self.r(q) & (1 << 25) == 0 {
                    break;
                }
                crate::time::spin_us(100);
            }
        }
    }

    /// Take the software/firmware semaphore that guards PHY access on PCH.
    fn swflag(&self, take: bool) -> bool {
        if !self.pch {
            return true;
        }
        if !take {
            self.w(EXTCNF_CTRL, self.r(EXTCNF_CTRL) & !(1 << 5));
            return true;
        }
        for _ in 0..1000 {
            if self.r(EXTCNF_CTRL) & (1 << 5) == 0 {
                break;
            }
            crate::time::spin_us(100);
        }
        self.w(EXTCNF_CTRL, self.r(EXTCNF_CTRL) | (1 << 5));
        for _ in 0..1000 {
            if self.r(EXTCNF_CTRL) & (1 << 5) != 0 {
                return true;
            }
            crate::time::spin_us(100);
        }
        false
    }

    fn mdic(&self, op: u32, reg: u32, data: u16) -> Option<u16> {
        let phy = if self.pch { 2 } else { 1 };
        self.w(MDIC, (data as u32) | (reg << 16) | (phy << 21) | (op << 26));
        for _ in 0..2000 {
            let v = self.r(MDIC);
            if v & (1 << 28) != 0 {
                return if v & (1 << 30) != 0 { None } else { Some(v as u16) };
            }
            crate::time::spin_us(50);
        }
        None
    }

    /// Read a PHY register (page 0 / IEEE registers).
    pub fn phy_read(&self, reg: u32) -> Option<u16> {
        if !self.swflag(true) {
            return None;
        }
        let r = self.mdic(2, reg, 0);
        self.swflag(false);
        r
    }

    pub fn phy_write(&self, reg: u32, v: u16) -> bool {
        if !self.swflag(true) {
            return false;
        }
        let r = self.mdic(1, reg, v).is_some();
        self.swflag(false);
        r
    }

    pub fn phy_ctrl(&self) -> u32 {
        self.r(PHY_CTRL)
    }

    /// Raw register snapshot for diagnostics.
    pub fn regs(&self) -> alloc::string::String {
        alloc::format!(
            "CTRL {:08x} STATUS {:08x} RCTL {:08x} TCTL {:08x} RXDCTL {:08x} TXDCTL {:08x} RDH/T {}/{} TDH/T {}/{} RAH {:08x} FWSM {:08x}",
            self.r(CTRL),
            self.r(STATUS),
            self.r(RCTL),
            self.r(TCTL),
            self.r(RXDCTL),
            self.r(TXDCTL),
            self.r(RDH),
            self.r(RDT),
            self.r(TDH),
            self.r(TDT),
            self.r(RAH0),
            self.r(FWSM)
        )
    }

    pub fn me_present(&self) -> bool {
        self.pch && self.r(FWSM) & (1 << 15) != 0
    }

    /// Pop one received frame (copied out so the descriptor can be recycled
    /// immediately).
    pub fn recv(&mut self) -> Option<Vec<u8>> {
        let i = self.rx_next;
        let d = unsafe { core::ptr::read_volatile(self.rx.add(i)) };
        if d.status & 1 == 0 {
            return None;
        }
        let len = d.len as usize;
        let ok = d.status & 2 != 0 && d.errors == 0 && len <= BUF;
        if !ok {
            self.rx_errors += 1;
        }
        let frame = if ok {
            let src = unsafe { core::slice::from_raw_parts((self.rx_bufs + (i * BUF) as u64) as *const u8, len) };
            Some(src.to_vec())
        } else {
            None
        };
        unsafe {
            core::ptr::write_volatile(&mut (*self.rx.add(i)).status, 0);
        }
        self.w(RDT, i as u32);
        self.rx_next = (i + 1) % N_RX;
        if let Some(f) = &frame {
            self.rx_packets += 1;
            self.rx_bytes += f.len() as u64;
        }
        frame.or_else(|| self.recv())
    }

    pub fn can_send(&mut self) -> bool {
        self.reap();
        let d = unsafe { core::ptr::read_volatile(self.tx.add(self.tx_next)) };
        d.status & 1 != 0
    }

    pub fn send_with<R>(&mut self, len: usize, f: impl FnOnce(&mut [u8]) -> R) -> R {
        let i = self.tx_next;
        let len = len.min(BUF);
        let buf = unsafe { core::slice::from_raw_parts_mut((self.tx_bufs + (i * BUF) as u64) as *mut u8, len) };
        let r = f(buf);
        unsafe {
            let d = &mut *self.tx.add(i);
            d.len = len as u16;
            d.cmd = (1 << 0) | (1 << 1) | (1 << 3); // EOP | IFCS | RS
            core::ptr::write_volatile(&mut d.status, 0);
        }
        if self.tx_clean == self.tx_next {
            self.tx_pending_since = crate::time::uptime_ms();
        }
        self.tx_next = (i + 1) % N_TX;
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.w(TDT, self.tx_next as u32);
        self.tx_packets += 1;
        self.tx_bytes += len as u64;
        r
    }
}
