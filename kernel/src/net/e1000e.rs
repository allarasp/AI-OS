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
const H2ME: u32 = 0x5b50;
const FEXTNVM11: u32 = 0x5bbc;
const TARC1: u32 = 0x3940;
const TXDCTL1: u32 = 0x3928;
/// PCI config: descriptor ring status (Sunrise Point+ erratum)
const PCICFG_DESC_RING_STATUS: u16 = 0xe4;
const FLUSH_DESC_REQUIRED: u32 = 0x100;

const N_RX: usize = 64;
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
    pub promisc: bool,
    tx_clean: usize,
    /// frames the hardware reported as transmitted
    pub tx_done: u64,
    tx_pending_since: u64,
    pub tx_recoveries: u32,
    pub notes: Vec<alloc::string::String>,
    pci: (u8, u8, u8),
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

    pub fn new(d: &Device) -> Option<E1000> {
        let (model, pch) = supported(d)?;
        let mmio = d.bars[0] & !0xf;
        if mmio == 0 || d.bars[0] & 1 == 1 {
            return None;
        }
        d.enable_bus_master();
        let rx = crate::mm::regions::alloc_dma32((N_RX * 16) as u64, 128)?;
        let tx = crate::mm::regions::alloc_dma32((N_TX * 16) as u64, 128)?;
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
            promisc: false,
            tx_clean: 0,
            tx_done: 0,
            tx_pending_since: 0,
            tx_recoveries: 0,
            notes: Vec::new(),
            pci: (d.bus, d.dev, d.func),
        };
        n.init();
        Some(n)
    }

    fn init(&mut self) {
        self.w(IMC, 0xffff_ffff);
        self.w(RCTL, 0);
        self.w(TCTL, 0);
        crate::time::spin_us(10_000);
        if !self.pch {
            // full MAC reset on discrete parts
            self.w(CTRL, self.r(CTRL) | (1 << 26));
            crate::time::spin_us(20_000);
            for _ in 0..1000 {
                if self.r(CTRL) & (1 << 26) == 0 {
                    break;
                }
                crate::time::spin_us(100);
            }
            self.w(IMC, 0xffff_ffff);
        }
        if self.pch {
            self.pch_prepare();
        }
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
        // PCH parts: the firmware driver disables the queues when it stops.
        // GRAN=1 (descriptor units), WTHRESH=1 so every descriptor is
        // written back promptly.
        self.w(RXDCTL, (self.r(RXDCTL) & !0x003f_3f3f) | (1 << 25) | (1 << 24) | (1 << 16));
        // EN | BAM (broadcast) | SECRC (strip CRC) | 2 KiB buffers
        self.w(RCTL, (1 << 1) | (1 << 15) | (1 << 26));

        self.w(TDBAL, self.tx as u64 as u32);
        self.w(TDBAH, (self.tx as u64 >> 32) as u32);
        self.w(TDLEN, (N_TX * 16) as u32);
        self.w(TDH, 0);
        self.w(TDT, 0);
        self.tx_next = 0;
        self.tx_clean = 0;
        // bit 22 must be set on ICH/PCH parts (Linux e1000_initialize_hw_bits_ich8lan)
        let txdctl = (self.r(TXDCTL) & !0x003f_3f3f) | (1 << 25) | (1 << 24) | (1 << 22) | (1 << 16) | 0x1f;
        self.w(TXDCTL, txdctl);
        if self.pch {
            self.w(TXDCTL1, self.r(TXDCTL1) | (1 << 22));
            // arbitration bits as Linux sets them for ICH8+ / PCH, plus the
            // Sunrise Point+ errata: IOSF Rx descriptor threshold and
            // multi-queue request (CB_MULTIQ_3_REQ)
            self.w(TARC0, self.r(TARC0) | (1 << 23) | (1 << 24) | (1 << 26) | (1 << 27) | (3 << 28));
            self.w(TARC1, (self.r(TARC1) | (1 << 24) | (1 << 26) | (1 << 30)) & !(1 << 28));
            self.w(IOSFPC, self.r(IOSFPC) | (1 << 16));
            // NFS-filter and IPv6 extension header parsing off (Linux does
            // the same to avoid descriptor corruption)
            self.w(RFCTL, self.r(RFCTL) | (1 << 6) | (1 << 7) | (1 << 16));
        }
        self.w(TIPG, 0x0060_2008);
        // EN | PSP | CT=15 | COLD=63 (full duplex) | RTLC
        self.w(TCTL, (1 << 1) | (1 << 3) | (0x0f << 4) | (0x3f << 12) | (1 << 24));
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
        // 3. Sunrise Point+ erratum: descriptor rings left hung by the
        // previous driver must be flushed with a dummy transmit
        // (Linux e1000_flush_desc_rings).
        self.w(FEXTNVM11, self.r(FEXTNVM11) | (1 << 13));
        let st = self.pci_read(PCICFG_DESC_RING_STATUS);
        if st & FLUSH_DESC_REQUIRED != 0 && self.r(TDLEN) != 0 {
            self.flush_tx_ring();
            self.notes.push("flushed a transmit ring left hung by the firmware".into());
        }
        if self.pci_read(PCICFG_DESC_RING_STATUS) & FLUSH_DESC_REQUIRED != 0 {
            self.flush_rx_ring();
            self.notes.push("flushed a receive ring left hung by the firmware".into());
        }
        self.w(RCTL, 0);
        self.w(TCTL, 0);
        crate::time::spin_us(1000);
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

    /// Restart the transmit side after a stall (flush + fresh ring).
    pub fn recover_tx(&mut self) {
        self.tx_recoveries += 1;
        self.w(TCTL, 0);
        crate::time::spin_us(1000);
        self.w(FEXTNVM11, self.r(FEXTNVM11) | (1 << 13));
        self.flush_tx_ring();
        self.w(TCTL, 0);
        unsafe {
            for i in 0..N_TX {
                *self.tx.add(i) = TxDesc { addr: self.tx_bufs + (i * BUF) as u64, len: 0, cso: 0, cmd: 0, status: 1, css: 0, special: 0 };
            }
        }
        self.w(TDH, 0);
        self.w(TDT, 0);
        self.tx_next = 0;
        self.tx_clean = 0;
        self.w(TXDCTL, self.r(TXDCTL) | (1 << 25));
        self.w(TCTL, (1 << 1) | (1 << 3) | (0x0f << 4) | (0x3f << 12) | (1 << 24));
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
