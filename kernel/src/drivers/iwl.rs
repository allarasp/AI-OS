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
use alloc::collections::VecDeque;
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
const HBUS_TARG_MEM_WADDR: u64 = 0x410;
const HBUS_TARG_MEM_WDAT: u64 = 0x418;
const HBUS_TARG_WRPTR: u64 = 0x460;
const FH_TX_CHICKEN_BITS: u64 = 0x1e98;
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
const SCD_BASE: u32 = 0xa0_2c00;
const SCD_SRAM_BASE_ADDR: u32 = SCD_BASE;
const SCD_DRAM_BASE_ADDR: u32 = SCD_BASE + 0x8;
const SCD_AGGR_SEL: u32 = SCD_BASE + 0x248;
const SCD_EN_CTRL: u32 = SCD_BASE + 0x254;
const SCD_CHAINEXT_EN: u32 = SCD_BASE + 0x244;
/// the command queue and its FIFO (mvm DQA: queue 0, FIFO 7)
const CMD_QUEUE: u32 = 0;
const CMD_FIFO: u32 = 7;
const CMD_SLOTS: usize = 32;
const CMD_BUF: usize = 4096;
const NVM_ACCESS_CMD: u8 = 0x88;
const INIT_COMPLETE_NOTIF: u8 = 0x04;
const PHY_CONFIGURATION_CMD: u8 = 0x6a;
const CALIB_RES_NOTIF_PHY_DB: u8 = 0x6b;
const PHY_DB_CMD: u8 = 0x6c;
const TX_ANT_CONFIGURATION_CMD: u8 = 0x98;
const BT_CONFIG: u8 = 0x9b;
const SCAN_OFFLOAD_REQUEST_CMD: u8 = 0x51;
const SCAN_OFFLOAD_COMPLETE: u8 = 0x6d;
const REPLY_RX_PHY_CMD: u8 = 0xc0;
const REPLY_RX_MPDU_CMD: u8 = 0xc1;
const PHY_CONTEXT_CMD: u8 = 0x08;
const ADD_STA: u8 = 0x18;
const TX_CMD: u8 = 0x1c;
const SCD_QUEUE_CFG: u8 = 0x1d;
const MAC_CONTEXT_CMD: u8 = 0x28;
const TIME_EVENT_CMD: u8 = 0x29;
const TIME_EVENT_NOTIFICATION: u8 = 0x2a;
const BINDING_CONTEXT_CMD: u8 = 0x2b;
const TIME_QUOTA_CMD: u8 = 0x2c;
const ADD_STA_KEY: u8 = 0x17;
/// the access point's station and its queue (DQA: BSS client queue 4, VO FIFO)
const AP_STA: u8 = 1;
/// the auxiliary station (scans, off-channel frames): station 0, queue 1, MCAST FIFO
const AUX_STA: u8 = 0;
const AUX_QUEUE: u32 = 1;
const POWER_TABLE_CMD: u8 = 0x77;
const SF_CFG_CMD: u8 = 0xd1;
const MCC_UPDATE_CMD: u8 = 0xc8;
const AP_QUEUE: u32 = 4;
const AP_FIFO: u8 = 3;
const DATA_SLOTS: usize = 64;
const DATA_BUF: usize = 2048;
/// channel slots in the LMAC scan request (TLV 31 of this firmware)
const SCAN_CHANNEL_SLOTS: usize = 40;
const CHANNELS_24: [u8; 13] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];
const CHANNELS_5: [u8; 17] = [36, 40, 44, 48, 52, 56, 60, 64, 100, 104, 108, 112, 116, 120, 124, 128, 132];
/// firmware image TLV types and their ucode_type in DEF_CALIB
const IMG_REGULAR: (u32, u32) = (19, 0);
const IMG_INIT: (u32, u32) = (20, 1);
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
    /// the command queue's own TFD ring, its command buffers, and the
    /// scheduler's byte-count tables (31 x 640 bytes)
    cmd_tfd: u64,
    cmd_bufs: u64,
    bc: u64,
    /// the access point queue's TFD ring and frame buffers
    q4_tfd: u64,
    q4_bufs: u64,
}

/// Driver-side ring positions while the firmware runs.
#[derive(Default)]
struct Rings {
    cmd_write: u32,
    q4_write: u32,
    rx_read: u32,
    rx_write: u32,
    /// packets already taken from a receive buffer, not yet consumed
    pending: alloc::collections::VecDeque<(u8, u8, u16, Vec<u8>)>,
    /// while a link runs: packets a command saw while waiting for its own
    /// answer (TX responses, data), for poll_link
    keep: bool,
    held: alloc::collections::VecDeque<(u8, u8, u16, Vec<u8>)>,
}

pub struct Card {
    pub pci: (u8, u8, u8),
    pub name: &'static str,
    pub fw_file: &'static str,
    base: u64,
    dma: Option<Dma>,
    pub mac: Option<[u8; 6]>,
    /// the running firmware's error table (from ALIVE)
    err_table: u32,
    /// networks from the last scan
    pub networks: Vec<aios_wlan::frames::Bss>,
    /// the connection, while the card stays up after `wifi connect`
    link: Option<Link>,
    pub hw_rev: u32,
    pub clock_us: Option<u64>,
    pub rf_kill: bool,
    pub notes: Vec<String>,
}

static CARD: IrqLock<Option<Card>> = IrqLock::new(None);

/// What association needs from a beacon: (association id, DTIM period,
/// beacon TSF, firmware time of its arrival, DTIM count).
type AssocSync = (u16, u8, u64, u32, u8);

/// MAC_CONTEXT_CMD (148 bytes) for a BSS station: `action` 1 add, 2 modify.
/// Unassociated it lets beacons through; associated it carries the DTIM
/// timing (as Intel's iwl_mvm_set_fw_dtim_tbtt computes it).
/// A 48-bit packet number from 8 little-endian bytes (RSC).
fn pn48(b: &[u8]) -> u64 {
    let mut v = 0u64;
    for (i, x) in b.iter().take(6).enumerate() {
        v |= (*x as u64) << (8 * i);
    }
    v
}

fn mac_ctx_cmd(action: u32, own: &[u8; 6], bss: &aios_wlan::frames::Bss, assoc: Option<AssocSync>) -> Vec<u8> {
    let mut m = alloc::vec![0u8; 148];
    let p32 = |m: &mut Vec<u8>, at: usize, v: u32| m[at..at + 4].copy_from_slice(&v.to_le_bytes());
    p32(&mut m, 4, action);
    p32(&mut m, 8, 5); // BSS station
    m[16..22].copy_from_slice(own);
    m[24..30].copy_from_slice(&bss.bssid);
    p32(&mut m, 32, if bss.channel <= 14 { 0xf } else { 0 }); // ACK rates: 1, 2, 5.5, 11
    p32(&mut m, 36, 0x15); // 6, 12, 24 Mbit/s
    // EDCA defaults in the firmware's order BK, BE, VI, VO
    for (i, (cwmin, cwmax, aifs, txop)) in [(15u16, 1023u16, 7u8, 0u16), (15, 1023, 3, 0), (7, 15, 2, 3008), (3, 7, 2, 1504)].iter().enumerate() {
        let at = 60 + i * 8;
        m[at..at + 2].copy_from_slice(&cwmin.to_le_bytes());
        m[at + 2..at + 4].copy_from_slice(&cwmax.to_le_bytes());
        m[at + 4] = *aifs;
        m[at + 5] = 1 << i;
        m[at + 6..at + 8].copy_from_slice(&txop.to_le_bytes());
    }
    if bss.capability & 0x20 != 0 {
        p32(&mut m, 44, 1 << 5); // short preamble
    }
    if bss.capability & 0x400 != 0 {
        p32(&mut m, 48, 1 << 4); // short slot
    }
    p32(&mut m, 56, if bss.wmm { 1 } else { 0 } | if bss.ht { 2 } else { 0 });
    let bi = bss.beacon_interval as u32;
    p32(&mut m, 116, bi);
    p32(&mut m, 132, 1); // listen interval
    match assoc {
        None => p32(&mut m, 52, (1 << 2) | (1 << 6)), // group frames, beacons
        Some((aid, period, tsf, sys_ts, count)) => {
            p32(&mut m, 52, 1 << 2);
            let offs = count as u32 * bi * 1024;
            p32(&mut m, 100, 1); // associated
            p32(&mut m, 104, sys_ts.wrapping_add(offs));
            m[108..116].copy_from_slice(&tsf.wrapping_add(offs as u64).to_le_bytes());
            p32(&mut m, 124, bi * period.max(1) as u32);
            p32(&mut m, 136, aid as u32);
            p32(&mut m, 140, sys_ts);
        }
    }
    m
}

/// TX frames on queue 4 not yet answered by a TX response (each has one of
/// DATA_SLOTS buffers)
const TX_INFLIGHT_MAX: u32 = 32;
const LQ_CMD: u8 = 0x4e;
const ANT_A: u32 = 1 << 14;

/// Rate control on the host (the 7000-series firmware only walks the table
/// it is given): a ladder of rates, the current one first in the table,
/// then each lower one. Every 40 frames (or second): down on failures or
/// many retries, up when nearly every frame goes through at once.
struct RateCtl {
    ladder: Vec<(u32, &'static str)>,
    cur: usize,
    ht: bool,
    n: u32,
    fails: u32,
    retries: u32,
    t0: u64,
    /// no probing up before this time (after a step down)
    hold: u64,
}

impl RateCtl {
    fn new(bss: &aios_wlan::frames::Bss) -> RateCtl {
        let band24 = bss.channel <= 14;
        let mut ladder: Vec<(u32, &'static str)> = Vec::new();
        if band24 {
            ladder.push((10 | (1 << 9) | ANT_A, "1 Mbit/s"));
        }
        if bss.ht {
            ladder.push((13 | ANT_A, "6 Mbit/s"));
            for (m, name) in ["MCS0 6.5", "MCS1 13", "MCS2 19.5", "MCS3 26", "MCS4 39", "MCS5 52", "MCS6 58.5", "MCS7 65"].iter().enumerate() {
                ladder.push((m as u32 | (1 << 8) | ANT_A, name));
            }
        } else {
            for (code, name) in [(13u32, "6 Mbit/s"), (15, "9 Mbit/s"), (5, "12 Mbit/s"), (7, "18 Mbit/s"), (9, "24 Mbit/s"), (11, "36 Mbit/s"), (1, "48 Mbit/s"), (3, "54 Mbit/s")] {
                ladder.push((code | ANT_A, name));
            }
        }
        // start in the middle, higher with a strong signal
        let top = ladder.len() - 1;
        let cur = if bss.signal > -55 { top - 2 } else if bss.signal > -70 { top - 4 } else { top / 3 };
        RateCtl { ladder, cur, ht: bss.ht, n: 0, fails: 0, retries: 0, t0: crate::time::uptime_ms(), hold: 0 }
    }

    fn name(&self) -> &'static str {
        self.ladder[self.cur].1
    }

    /// LQ_CMD (88 bytes) for the access point's station.
    fn lq(&self) -> Vec<u8> {
        let mut q = alloc::vec![0u8; 88];
        q[0] = AP_STA;
        q[6] = 1; // single stream: antenna A
        q[7] = 3;
        q[12..14].copy_from_slice(&4000u16.to_le_bytes()); // aggregation time limit
        q[14] = 3;
        q[15] = 63;
        let mut rates = Vec::new();
        for _ in 0..if self.ht { 3 } else { 2 } {
            rates.push(self.ladder[self.cur].0);
        }
        for i in (0..self.cur).rev() {
            rates.push(self.ladder[i].0);
        }
        while rates.len() < 16 {
            rates.push(self.ladder[0].0);
        }
        for (i, r) in rates.iter().take(16).enumerate() {
            q[20 + i * 4..24 + i * 4].copy_from_slice(&r.to_le_bytes());
        }
        q
    }

    /// One TX result; true when the rate changed (send a new table).
    fn record(&mut self, ok: bool, retries: u8) -> bool {
        self.n += 1;
        self.retries += retries as u32;
        if !ok {
            self.fails += 1;
        }
        let now = crate::time::uptime_ms();
        if self.n < 40 && !(self.n >= 10 && now - self.t0 > 1000) {
            return false;
        }
        let before = self.cur;
        if (self.fails * 10 > self.n || self.retries >= self.n) && self.cur > 0 {
            self.cur -= 1;
            self.hold = now + 10_000;
        } else if now >= self.hold && self.fails == 0 && self.retries * 5 < self.n && self.cur + 1 < self.ladder.len() {
            self.cur += 1;
        }
        self.n = 0;
        self.fails = 0;
        self.retries = 0;
        self.t0 = now;
        self.cur != before
    }
}

/// A joined network: the card runs, frames move through `poll_link`.
struct Link {
    rings: Rings,
    bss: aios_wlan::frames::Bss,
    own: [u8; 6],
    /// management frames: 1 Mbit/s CCK on 2.4 GHz, 6 Mbit/s OFDM on 5 GHz
    rate_mgmt: u32,
    sup: aios_wlan::supplicant::Supplicant,
    /// the pairwise key (the TX command carries it for CCMP)
    tk: [u8; 16],
    tx_pn: u64,
    /// last packet number per TID (16: non-QoS) and for group frames
    rx_pn: [u64; 17],
    group_pn: u64,
    rx_queue: VecDeque<Vec<u8>>,
    inflight: u32,
    rc: RateCtl,
    rate_changes: u32,
    since: u64,
    pub rx_frames: u64,
    pub tx_frames: u64,
    pub tx_failed: u64,
    pub dropped: u64,
    pub missed_beacons: u32,
}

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
    let mut c = Card { pci: (d.bus, d.dev, d.func), name, fw_file, base, dma: None, mac: None, err_table: 0, link: None, networks: Vec::new(), hw_rev: 0, clock_us: None, rf_kill: false, notes };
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
    drop(g);
    match link_lines() {
        Some(l) => {
            v.extend(l);
            v.extend(crate::net::wlan::describe());
        }
        None => v.push("not connected (wifi connect [network])".into()),
    }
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

/// The default calibration triggers (TLV 22) of one image: (flow, event).
fn def_calib(fw: &[u8], ucode_type: u32) -> (u32, u32) {
    let mut off = 88;
    while off + 8 <= fw.len() {
        let t = u32::from_le_bytes(fw[off..off + 4].try_into().unwrap());
        let l = u32::from_le_bytes(fw[off + 4..off + 8].try_into().unwrap()) as usize;
        if t == 22 && l == 12 && off + 20 <= fw.len() {
            let w = |i: usize| u32::from_le_bytes(fw[off + 8 + i..off + 12 + i].try_into().unwrap());
            if w(0) == ucode_type {
                return (w(4), w(8));
            }
        }
        off += 8 + ((l + 3) & !3);
    }
    (0, 0)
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

    /// The firmware's error record: name, program counters, data, and the
    /// last host command it handled.
    fn fw_error(&self) -> String {
        let e = self.sram_words(self.err_table, 40);
        if e.len() < 40 || e[0] == 0 {
            return "no error record".into();
        }
        let name = match e[1] & !0xf000_0000 {
            0x34 => "NMI_INTERRUPT_WDG",
            0x35 => "SYSASSERT",
            0x38 | 0x39 => "BAD_COMMAND",
            0x3d => "FATAL_ERROR",
            0x46 => "NMI_TRM_HW_ERR",
            0x4c => "NMI_INTERRUPT_TRM",
            0x5c => "NMI_INTERRUPT_WDG_RXF_FULL",
            0x64 => "NMI_INTERRUPT_WDG_NO_RBD_RXF_FULL",
            0x66 => "NMI_INTERRUPT_HOST",
            0x70 => "NMI_INTERRUPT_LMAC_FATAL",
            0x84 => "NMI_INTERRUPT_UNKNOWN",
            _ => "ADVANCED_SYSASSERT",
        };
        format!("firmware error {:#x} {}: pc {:#x}, branch {:#x}, interrupt {:#x} {:#x}, data {:#x} {:#x} {:#x}, last command {:#x} (id {:#x})", e[1], name, e[20], e[4], e[5], e[6], e[7], e[8], e[9], e[23], e[29])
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
            self.dma = Some(Dma { rbd: a(256 * 4, 256)?, stts: a(16, 16)?, bufs: a(RX_BUFS * 4096, 4096)?, kw: a(4096, 4096)?, chunk: a(FH_TB_MAX, 4096)?, tfd: a(256 * 128, 256)?, cmd_tfd: a(256 * 128, 256)?, cmd_bufs: a(CMD_SLOTS * CMD_BUF, 64)?, bc: a(31 * 640, 1024)?, q4_tfd: a(256 * 128, 256)?, q4_bufs: a(DATA_SLOTS * DATA_BUF, 64)? });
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
        let (kw, tfd, cmd_tfd, q4_tfd, bc) = {
            let d = self.dma()?;
            (d.kw, d.tfd, d.cmd_tfd, d.q4_tfd, d.bc)
        };
        unsafe {
            core::ptr::write_bytes(cmd_tfd as *mut u8, 0, 256 * 128);
            core::ptr::write_bytes(q4_tfd as *mut u8, 0, 256 * 128);
            core::ptr::write_bytes(bc as *mut u8, 0, 31 * 640);
        }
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
            let ring = if q == CMD_QUEUE as u64 {
                cmd_tfd
            } else if q == AP_QUEUE as u64 {
                q4_tfd
            } else {
                tfd
            };
            self.w(reg, (ring >> 8) as u32);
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

    // ------------------------------------------------------------ step 3

    /// iwl_pcie_tx_start: the scheduler and the command queue, after ALIVE.
    /// Called with MAC access held.
    fn tx_start(&mut self) -> Result<u32, String> {
        let bc = self.dma()?.bc;
        let scd = self.prph_read(SCD_SRAM_BASE_ADDR);
        // clear context, TX status and translation data (0x600..0x81c)
        self.w(HBUS_TARG_MEM_WADDR, scd + 0x600);
        for _ in 0..(0x81c - 0x600) / 4 {
            self.w(HBUS_TARG_MEM_WDAT, 0);
        }
        self.prph_write(SCD_DRAM_BASE_ADDR, (bc >> 10) as u32);
        self.prph_write(SCD_CHAINEXT_EN, 0);
        // iwl_trans_ac_txq_enable for the command queue
        let q = CMD_QUEUE;
        self.prph_write(SCD_EN_CTRL, 0);
        self.prph_write(SCD_BASE + 0x10c + q * 4, 1 << 19); // inactive
        let agg = self.prph_read(SCD_AGGR_SEL);
        self.prph_write(SCD_AGGR_SEL, agg & !(1 << q));
        self.w(HBUS_TARG_WRPTR, q << 8);
        self.prph_write(SCD_BASE + 0x68 + q * 4, 0); // read pointer = ssn 0
        self.w(HBUS_TARG_MEM_WADDR, scd + 0x600 + q * 8);
        self.w(HBUS_TARG_MEM_WDAT, 0);
        self.w(HBUS_TARG_MEM_WADDR, scd + 0x600 + q * 8 + 4);
        self.w(HBUS_TARG_MEM_WDAT, 64 | (64 << 16)); // window, frame limit
        self.prph_write(SCD_BASE + 0x10c + q * 4, (1 << 3) | (CMD_FIFO << 0) | (1 << 4) | 0x017f_0000);
        self.prph_write(SCD_EN_CTRL, 1 << q);
        // all FIFOs, all DMA channels with credit, auto retry
        self.prph_write(SCD_TXFACT, 0xff);
        for ch in 0..8u64 {
            self.w(0x1d00 + 0x20 * ch, 0x8000_0000 | 0x8);
        }
        let cb = self.r(FH_TX_CHICKEN_BITS);
        self.w(FH_TX_CHICKEN_BITS, cb | 0x2);
        let st = self.prph_read(APMG_PCIDEV_STT);
        self.prph_write(APMG_PCIDEV_STT, st & !APMG_L1_ACT_DIS);
        Ok(scd)
    }

    /// Send a host command on the command queue (MAC access held).
    fn send_cmd(&mut self, rings: &mut Rings, id: u8, payload: &[u8]) -> Result<u16, String> {
        self.send_cmd_g(rings, 0, id, payload)
    }

    /// A host command; group != 0 uses the wide header (8 bytes).
    fn send_cmd_g(&mut self, rings: &mut Rings, group: u8, id: u8, payload: &[u8]) -> Result<u16, String> {
        let (cmd_tfd, cmd_bufs) = {
            let d = self.dma.as_ref().ok_or("no DMA memory")?;
            (d.cmd_tfd, d.cmd_bufs)
        };
        let idx = rings.cmd_write & 0xff;
        let slot = (idx as usize) % CMD_SLOTS;
        let buf = cmd_bufs + (slot * CMD_BUF) as u64;
        let seq = ((CMD_QUEUE as u16 & 0x1f) << 8) | idx as u16;
        let hl = if group != 0 { 8 } else { 4 };
        let len = hl + payload.len();
        if len >= CMD_BUF {
            return Err("command too long".into());
        }
        unsafe {
            let b = buf as *mut u8;
            *b = id;
            *b.add(1) = group;
            core::ptr::copy_nonoverlapping(seq.to_le_bytes().as_ptr(), b.add(2), 2);
            if group != 0 {
                core::ptr::copy_nonoverlapping((payload.len() as u16).to_le_bytes().as_ptr(), b.add(4), 2);
                *b.add(6) = 0;
                *b.add(7) = 0;
            }
            core::ptr::copy_nonoverlapping(payload.as_ptr(), b.add(hl), payload.len());
            // the TFD: up to 20 bytes in the first buffer, the rest in a second
            let tfd = (cmd_tfd + idx as u64 * 128) as *mut u8;
            core::ptr::write_bytes(tfd, 0, 128);
            let tb = |n: usize, addr: u64, l: usize| {
                let p = tfd.add(4 + n * 6);
                core::ptr::copy_nonoverlapping((addr as u32).to_le_bytes().as_ptr(), p, 4);
                let hi = ((l as u16) << 4) | ((addr >> 32) as u16 & 0xf);
                core::ptr::copy_nonoverlapping(hi.to_le_bytes().as_ptr(), p.add(4), 2);
                *tfd.add(3) = (n + 1) as u8;
            };
            let first = len.min(20);
            tb(0, buf, first);
            if len > first {
                tb(1, buf + first as u64, len - first);
            }
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        rings.cmd_write = (rings.cmd_write + 1) & 0xff;
        self.w(HBUS_TARG_WRPTR, rings.cmd_write | (CMD_QUEUE << 8));
        Ok(seq)
    }

    /// The next packet from the receive ring: (cmd, group, sequence, payload).
    /// Every packet of a buffer is taken (they are 64-byte aligned, ended by
    /// 0x55550000), then the buffer goes back to the card further along the
    /// ring.
    fn next_rx(&mut self, rings: &mut Rings, max_ms: u64) -> Option<(u8, u8, u16, Vec<u8>)> {
        if let Some(p) = rings.pending.pop_front() {
            return Some(p);
        }
        let (stts, rbd) = {
            let d = self.dma.as_ref()?;
            (d.stts, d.rbd)
        };
        for _ in 0..max_ms * 10 {
            let closed = rd32(stts) & 0xfff;
            if closed & 0xff != rings.rx_read {
                self.take_rb(rings, rbd);
                if let Some(p) = rings.pending.pop_front() {
                    return Some(p);
                }
                continue;
            }
            crate::time::spin_us(100);
        }
        None
    }

    /// The next packet if one is there now (no waiting).
    fn poll_rx(&mut self, rings: &mut Rings) -> Option<(u8, u8, u16, Vec<u8>)> {
        if let Some(p) = rings.held.pop_front() {
            return Some(p);
        }
        if let Some(p) = rings.pending.pop_front() {
            return Some(p);
        }
        let (stts, rbd) = {
            let d = self.dma.as_ref()?;
            (d.stts, d.rbd)
        };
        if rd32(stts) & 0xff != rings.rx_read {
            self.take_rb(rings, rbd);
        }
        rings.pending.pop_front()
    }

    fn take_rb(&mut self, rings: &mut Rings, rbd: u64) {
        let i = rings.rx_read as u64;
        let ba = (rd32(rbd + i * 4) as u64) << 8;
        let mut off = 0u64;
        while off + 8 < 4096 {
            let len_flags = rd32(ba + off);
            if len_flags == 0x5555_0000 || len_flags == 0 {
                break;
            }
            let len = (len_flags & 0x3fff) as u64; // header + payload
            if len < 4 || off + 4 + len > 4096 {
                break;
            }
            let hdr = rd32(ba + off + 4);
            let payload: Vec<u8> = (0..len - 4).map(|k| unsafe { core::ptr::read_volatile((ba + off + 8 + k) as *const u8) }).collect();
            rings.pending.push_back((hdr as u8, (hdr >> 8) as u8, (hdr >> 16) as u16, payload));
            off += (len + 4 + 63) & !63;
        }
        self.recycle(rings, rbd);
    }

    /// Give the buffer of descriptor rx_read back, RX_BUFS descriptors on.
    fn recycle(&mut self, rings: &mut Rings, rbd: u64) {
        let i = rings.rx_read as usize;
        unsafe {
            let ba = core::ptr::read_volatile((rbd as *const u32).add(i));
            core::ptr::write_bytes((((ba as u64) << 8)) as *mut u8, 0, 16);
            core::ptr::write_volatile((rbd as *mut u32).add((i + RX_BUFS) & 0xff), ba);
        }
        rings.rx_read = (rings.rx_read + 1) & 0xff;
        rings.rx_write = (rings.rx_read + RX_BUFS as u32) & 0xff;
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.w(FH_RSCSR_WPTR, rings.rx_write & !7);
    }

    /// A command and its response (other notifications are logged and skipped).
    fn command(&mut self, rings: &mut Rings, id: u8, payload: &[u8], log: &mut Vec<String>) -> Result<Vec<u8>, String> {
        self.command_g(rings, 0, id, payload, log)
    }

    fn command_g(&mut self, rings: &mut Rings, group: u8, id: u8, payload: &[u8], log: &mut Vec<String>) -> Result<Vec<u8>, String> {
        let seq = self.send_cmd_g(rings, group, id, payload)?;
        let t0 = crate::time::uptime_ms();
        while crate::time::uptime_ms() - t0 < 2000 {
            match self.next_rx(rings, 100) {
                Some((c, _, sq, p)) if c == id && sq == seq => return Ok(p),
                Some(pk) if rings.keep => {
                    if rings.held.len() < 512 {
                        rings.held.push_back(pk);
                    }
                }
                Some((c, g, sq, p)) => {
                    if log.len() < 40 {
                        log.push(format!("notification {:#x} (group {}, seq {:#x}, {} bytes)", c, g, sq, p.len()));
                    }
                }
                None => {}
            }
            if self.r(CSR_INT) & (1 << 25) != 0 {
                return Err(format!("the firmware reported an error after command {:#x}: {}", id, self.fw_error()));
            }
        }
        Err(format!("no answer to command {:#x} within 2 s (CSR_INT {:#x}, TX status {:#x})", id, self.r(CSR_INT), self.r(FH_TSSR_TX_STATUS)))
    }

    /// One NVM section, read in 2 KB chunks.
    fn nvm_section(&mut self, rings: &mut Rings, sec: u16, log: &mut Vec<String>) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        loop {
            let mut c = Vec::with_capacity(8);
            c.extend_from_slice(&[0, 0]); // read, from the cache
            c.extend_from_slice(&sec.to_le_bytes());
            c.extend_from_slice(&(out.len() as u16).to_le_bytes());
            c.extend_from_slice(&2048u16.to_le_bytes());
            let r = self.command(rings, NVM_ACCESS_CMD, &c, log)?;
            if r.len() < 8 {
                return Err("short NVM answer".into());
            }
            let len = u16::from_le_bytes([r[2], r[3]]) as usize;
            let status = u16::from_le_bytes([r[6], r[7]]);
            if status != 0 {
                if out.is_empty() {
                    return Ok(out); // the section does not exist
                }
                break;
            }
            out.extend_from_slice(&r[8..(8 + len).min(r.len())]);
            if len < 2048 || out.len() >= 16384 {
                break;
            }
        }
        Ok(out)
    }

    /// After ALIVE (MAC access held): the scheduler, then fresh ring state
    /// with the ALIVE buffer (descriptor 0) given back.
    fn rings_after_alive(&mut self, log: &mut Vec<String>) -> Result<Rings, String> {
        let scd = self.tx_start()?;
        log.push(format!("scheduler at SRAM {:#x}, command queue {} on FIFO {}", scd, CMD_QUEUE, CMD_FIFO));
        let mut rings = Rings { rx_write: RX_BUFS as u32, ..Default::default() };
        let rbd = self.dma.as_ref().map(|d| d.rbd).unwrap_or(0);
        self.recycle(&mut rings, rbd);
        Ok(rings)
    }

    fn bt_config(&mut self, rings: &mut Rings, log: &mut Vec<String>) -> Result<(), String> {
        // mode "NW", modules: MPLUT (the firmware has it), SYNC2SCO, high band
        let modules: u32 = (1 << 0) | (1 << 2) | (1 << 4);
        let mut c = Vec::new();
        c.extend_from_slice(&1u32.to_le_bytes());
        c.extend_from_slice(&modules.to_le_bytes());
        self.command(rings, BT_CONFIG, &c, log)?;
        Ok(())
    }

    fn tx_ant(&mut self, rings: &mut Rings, phy: u32, log: &mut Vec<String>) -> Result<(), String> {
        let valid = (phy >> 16) & 0xf;
        self.command(rings, TX_ANT_CONFIGURATION_CMD, &valid.to_le_bytes(), log)?;
        Ok(())
    }

    fn phy_cfg(&mut self, rings: &mut Rings, phy: u32, calib: (u32, u32), log: &mut Vec<String>) -> Result<(), String> {
        let mut c = Vec::new();
        c.extend_from_slice(&phy.to_le_bytes());
        c.extend_from_slice(&calib.0.to_le_bytes()); // flow trigger
        c.extend_from_slice(&calib.1.to_le_bytes()); // event trigger
        self.command(rings, PHY_CONFIGURATION_CMD, &c, log)?;
        Ok(())
    }

    /// The INIT image (alive): Bluetooth coexistence, NVM, antennas, PHY
    /// configuration, then the calibration results until INIT_COMPLETE.
    fn init_phase(&mut self, fw: &[u8], log: &mut Vec<String>) -> Result<Vec<(u16, Vec<u8>)>, String> {
        if !self.grab() {
            return Err("no access to the card after ALIVE".into());
        }
        let r = (|| {
            let mut rings = self.rings_after_alive(log)?;
            let phy = phy_sku(fw).unwrap_or(0);
            self.bt_config(&mut rings, log)?;
            self.read_nvm(&mut rings, log)?;
            if self.r(CSR_GP_CNTRL) & GP_HW_RF_KILL_SW == 0 {
                return Err("the radio is switched off (RF kill): no calibration".into());
            }
            self.tx_ant(&mut rings, phy, log)?;
            let calib = def_calib(fw, IMG_INIT.1);
            self.phy_cfg(&mut rings, phy, calib, log)?;
            log.push(format!("calibration started (PHY config {:#x}, triggers {:#x}/{:#x})", phy, calib.0, calib.1));
            let t0 = crate::time::uptime_ms();
            let mut db: Vec<(u16, Vec<u8>)> = Vec::new();
            loop {
                if crate::time::uptime_ms() - t0 > 4000 {
                    return Err(format!("no INIT_COMPLETE within 4 s ({} calibration results)", db.len()));
                }
                if self.r(CSR_INT) & (1 << 25) != 0 {
                    return Err("the firmware reported an error during calibration".into());
                }
                match self.next_rx(&mut rings, 100) {
                    Some((CALIB_RES_NOTIF_PHY_DB, _, _, p)) if p.len() >= 4 => {
                        let ty = u16::from_le_bytes([p[0], p[1]]);
                        let n = u16::from_le_bytes([p[2], p[3]]) as usize;
                        db.push((ty, p[4..(4 + n).min(p.len())].to_vec()));
                    }
                    Some((INIT_COMPLETE_NOTIF, _, _, _)) => break,
                    Some((c, g, _, p)) => log.push(format!("notification {:#x} (group {}, {} bytes)", c, g, p.len())),
                    None => {}
                }
            }
            let mut kinds = [0usize; 6];
            for (t, _) in &db {
                kinds[(*t as usize).min(5)] += 1;
            }
            log.push(format!("calibration complete in {} ms: {} results (config {}, non-channel {}, PAPD groups {}, TX power groups {})", crate::time::uptime_ms() - t0, db.len(), kinds[1], kinds[2], kinds[4], kinds[5]));
            Ok(db)
        })();
        self.release();
        r
    }

    /// The runtime image (alive): antennas, the calibration results (in
    /// Intel's order: config, non-channel, PAPD groups, TX power groups), the
    /// PHY configuration, Bluetooth coexistence.
    /// On success MAC access stays held (stop() ends the session).
    fn rt_phase(&mut self, fw: &[u8], db: &[(u16, Vec<u8>)], log: &mut Vec<String>) -> Result<Rings, String> {
        if !self.grab() {
            return Err("no access to the card after ALIVE".into());
        }
        let r = (|| {
            let mut rings = self.rings_after_alive(log)?;
            let phy = phy_sku(fw).unwrap_or(0);
            self.sf_cfg(&mut rings, 3, log)?;
            self.tx_ant(&mut rings, phy, log)?;
            let mut sent = 0;
            for ty in [1u16, 2, 4, 5] {
                let mut group: Vec<&(u16, Vec<u8>)> = db.iter().filter(|(t, _)| *t == ty).collect();
                // channel groups by their id (the first 16-bit word)
                group.sort_by_key(|(_, d)| if d.len() >= 2 { u16::from_le_bytes([d[0], d[1]]) } else { 0 });
                if (ty == 1 || ty == 2) && group.is_empty() {
                    return Err(format!("calibration result type {} is missing", ty));
                }
                for (_, d) in group {
                    let mut c = Vec::with_capacity(4 + d.len());
                    c.extend_from_slice(&ty.to_le_bytes());
                    c.extend_from_slice(&(d.len() as u16).to_le_bytes());
                    c.extend_from_slice(d);
                    self.command(&mut rings, PHY_DB_CMD, &c, log)?;
                    sent += 1;
                }
            }
            log.push(format!("{} calibration results handed to the runtime firmware", sent));
            let calib = def_calib(fw, IMG_REGULAR.1);
            self.phy_cfg(&mut rings, phy, calib, log)?;
            self.bt_config(&mut rings, log)?;
            log.push("runtime firmware configured: antennas, PHY, Bluetooth coexistence".into());
            self.rt_up(&mut rings, phy, log)?;
            Ok(rings)
        })();
        if r.is_err() {
            self.release();
        }
        r
    }

    /// Step 5: a passive LMAC scan (the card only listens for beacons; no
    /// frame is transmitted), 2.4 GHz channels 1-13 and 5 GHz 36-64, 100-132.
    /// `only`: scan just these channels (a known network's), else all.
    fn scan(&mut self, rings: &mut Rings, phy: u32, log: &mut Vec<String>, only: Option<&[u8]>) -> Result<(), String> {
        let chans: Vec<u8> = match only {
            Some(c) => c.to_vec(),
            None => CHANNELS_24.iter().chain(CHANNELS_5.iter()).copied().collect(),
        };
        let rx_ant = ((phy >> 20) & 0xf) as u16;
        let mut c = alloc::vec![0u8; 764 + SCAN_CHANNEL_SLOTS * 12 + 528];
        let put32 = |c: &mut Vec<u8>, at: usize, v: u32| c[at..at + 4].copy_from_slice(&v.to_le_bytes());
        let put16 = |c: &mut Vec<u8>, at: usize, v: u16| c[at..at + 2].copy_from_slice(&v.to_le_bytes());
        c[4] = chans.len() as u8;
        c[5] = 10; // active dwell
        c[6] = 110; // passive dwell
        c[7] = 44; // fragmented dwell
        c[8] = 90; // extended dwell
        put16(&mut c, 10, (rx_ant << 1) | (rx_ant << 7) | (rx_ant << 4) | 1);
        put32(&mut c, 12, 0x1 | 0x2 | 0x80); // pass all, passive, extended dwell
        // max_out_time, suspend_time: 0 (not associated)
        put32(&mut c, 24, 1); // flags: band of the first channel (2.4 GHz)
        put32(&mut c, 28, (1 << 2) | (1 << 6)); // accept group, foreign beacons
        // two TX commands (2.4 / 5 GHz probes): unused in a passive scan
        let ant_a = 1u32 << 14;
        put32(&mut c, 32, (1 << 13) | (1 << 12));
        put32(&mut c, 36, 10 | (1 << 9) | ant_a); // 1 Mbit/s CCK
        c[40] = 0xff;
        put32(&mut c, 44, (1 << 13) | (1 << 12));
        put32(&mut c, 48, 13 | ant_a); // 6 Mbit/s OFDM
        c[52] = 0xff;
        // direct_scan[20] stays empty (56..736)
        put32(&mut c, 736, 6); // priority EXT_6
        put32(&mut c, 740, 1); // one iteration
        // delay 0; schedule[0]: delay 0, 1 iteration, full scan multiplier 1
        c[750] = 1;
        c[751] = 1;
        // channel configurations
        for (i, ch) in chans.iter().enumerate() {
            let at = 764 + i * 12;
            put32(&mut c, at, 1 << 28); // partial scan bit, no SSIDs
            put16(&mut c, at + 4, *ch as u16);
            put16(&mut c, at + 6, 1);
        }
        // probe request template (not sent while passive): header + empty SSID
        let pr = 764 + SCAN_CHANNEL_SLOTS * 12;
        put16(&mut c, pr, 0);
        put16(&mut c, pr + 2, 26);
        let mac = self.mac.unwrap_or([0; 6]);
        let buf = pr + 16;
        c[buf] = 0x40; // probe request
        c[buf + 4..buf + 10].copy_from_slice(&[0xff; 6]);
        c[buf + 10..buf + 16].copy_from_slice(&mac);
        c[buf + 16..buf + 22].copy_from_slice(&[0xff; 6]);
        // c[buf+24] = 0 (SSID element), c[buf+25] = 0 (length)
        let r = self.command(rings, SCAN_OFFLOAD_REQUEST_CMD, &c, log)?;
        let st = if r.len() >= 4 { u32::from_le_bytes(r[..4].try_into().unwrap()) } else { 0 };
        if st != 0 {
            return Err(format!("the scan request was refused (status {:#x})", st));
        }
        log.push(format!("passive scan of {} channels started", chans.len()));
        let t0 = crate::time::uptime_ms();
        let mut found: Vec<aios_wlan::frames::Bss> = Vec::new();
        let mut frames = 0;
        let mut last_phy: Option<(u16, i8)> = None;
        loop {
            if crate::time::uptime_ms() - t0 > 15_000 {
                return Err(format!("the scan did not complete within 15 s ({} frames)", frames));
            }
            if self.r(CSR_INT) & (1 << 25) != 0 {
                return Err("the firmware reported an error during the scan".into());
            }
            match self.next_rx(rings, 100) {
                Some((REPLY_RX_PHY_CMD, _, _, p)) if p.len() >= 32 => {
                    let ch = u16::from_le_bytes([p[22], p[23]]);
                    let e = u32::from_le_bytes(p[28..32].try_into().unwrap()); // non_cfg_phy[1]: energy A/B
                    let ea = (e & 0xff) as i32;
                    let eb = ((e >> 8) & 0xff) as i32;
                    let energy = [ea, eb].into_iter().filter(|x| *x > 0).min().unwrap_or(0);
                    last_phy = Some((ch, if energy > 0 { (-energy).max(-127) as i8 } else { -100 }));
                }
                Some((REPLY_RX_MPDU_CMD, _, _, p)) if p.len() >= 4 => {
                    frames += 1;
                    let n = u16::from_le_bytes([p[0], p[1]]) as usize;
                    let f = &p[4..(4 + n).min(p.len())];
                    let (ch, sig) = last_phy.unwrap_or((0, -100));
                    if let Some(mut b) = aios_wlan::frames::parse_bss(f, sig) {
                        if b.channel == 0 {
                            b.channel = ch as u8;
                        }
                        match found.iter_mut().find(|x| x.bssid == b.bssid) {
                            Some(x) => {
                                if b.signal > x.signal {
                                    x.signal = b.signal;
                                }
                            }
                            None => found.push(b),
                        }
                    }
                }
                Some((SCAN_OFFLOAD_COMPLETE, _, _, p)) => {
                    let status = p.get(2).copied().unwrap_or(0);
                    log.push(format!("scan complete in {} ms (status {}): {} frames, {} networks", crate::time::uptime_ms() - t0, status, frames, found.len()));
                    break;
                }
                Some((c, g, _, p)) => {
                    if log.len() < 80 {
                        log.push(format!("notification {:#x} (group {}, {} bytes)", c, g, p.len()));
                    }
                }
                None => {}
            }
        }
        found.sort_by(|a, b| b.signal.cmp(&a.signal));
        for b in &found {
            let sec = match b.security {
                aios_wlan::frames::Security::Open => "open",
                aios_wlan::frames::Security::Wpa2Psk => "WPA2",
                aios_wlan::frames::Security::Wpa3Sae => "WPA3 only",
                aios_wlan::frames::Security::Other => "other security",
            };
            let name = if b.ssid.is_empty() || b.ssid.bytes().all(|x| x == 0) { "(hidden)".into() } else { b.ssid.clone() };
            log.push(format!("  {:>4} dBm  ch {:>3}  {:<9}  {}", b.signal, b.channel, sec, name));
        }
        self.networks = found;
        Ok(())
    }

    /// The rest of Intel's runtime bring-up (iwl_mvm_up) that joining needs:
    /// DQA mode, the auxiliary station with its queue, three PHY contexts
    /// (channel 1 until one is used), device power (no power saving).
    fn rt_up(&mut self, rings: &mut Rings, phy: u32, log: &mut Vec<String>) -> Result<(), String> {
        let status = |r: &[u8]| if r.len() >= 4 { u32::from_le_bytes(r[..4].try_into().unwrap()) } else { 0 };
        self.command_g(rings, 5, 0, &0u32.to_le_bytes(), log)?;
        // aux station: its queue first (transport + scheduler), then the station
        self.w(HBUS_TARG_WRPTR, AUX_QUEUE << 8);
        let q = [0u8, AUX_STA, 8, AUX_QUEUE as u8, 1, 0, 5, 64, 0, 0, 0, 0];
        self.command(rings, SCD_QUEUE_CFG, &q, log)?;
        let mut st = alloc::vec![0u8; 44];
        st[2..4].copy_from_slice(&0xffffu16.to_le_bytes());
        st[4..8].copy_from_slice(&4u32.to_le_bytes()); // MAC_INDEX_AUX, color 0
        st[16] = AUX_STA;
        st[40..44].copy_from_slice(&(1u32 << AUX_QUEUE).to_le_bytes());
        let r = self.command(rings, ADD_STA, &st, log)?;
        if status(&r) != 1 {
            return Err(format!("adding the auxiliary station failed (status {:#x})", status(&r)));
        }
        for id in 0..3u32 {
            let ph = Self::phy_ctx_cmd(id, 1, phy, 1);
            self.command(rings, PHY_CONTEXT_CMD, &ph, log)?;
        }
        self.command(rings, POWER_TABLE_CMD, &[0, 0, 0, 0], log)?;
        // regulatory (LAR): ask the firmware's current domain, then set Estonia
        for (cc, src) in [(*b"ZZ", 0x10u8), (*b"EE", 1)] {
            let mut m = alloc::vec![0u8; 28];
            m[0..2].copy_from_slice(&(((cc[0] as u16) << 8) | cc[1] as u16).to_le_bytes());
            m[2] = src;
            let r = self.command(rings, MCC_UPDATE_CMD, &m, log)?;
            if r.len() >= 8 {
                let mcc = u16::from_le_bytes([r[4], r[5]]);
                log.push(format!("regulatory {}: status {:#x}, domain {}{}", core::str::from_utf8(&cc).unwrap_or("?"), status(&r), (mcc >> 8) as u8 as char, (mcc & 0xff) as u8 as char));
            }
        }
        log.push("DQA, auxiliary station, 3 PHY contexts, device power set".into());
        Ok(())
    }

    /// Smart FIFO (SF_CFG v2, 92 bytes): state 3 = INIT_OFF, 2 = UNINIT;
    /// unassociated watermarks and default timeouts.
    fn sf_cfg(&mut self, rings: &mut Rings, state: u32, log: &mut Vec<String>) -> Result<(), String> {
        let mut w: Vec<u32> = alloc::vec![state, 4096, 8192];
        w.extend(core::iter::repeat(1_000_000).take(10));
        for _ in 0..5 {
            w.extend([400u32, 160]);
        }
        let b: Vec<u8> = w.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.command(rings, SF_CFG_CMD, &b, log)?;
        Ok(())
    }

    /// PHY_CONTEXT_CMD v1 (36 bytes): context `id` on `channel`, 20 MHz.
    fn phy_ctx_cmd(id: u32, action: u32, phy: u32, channel: u8) -> Vec<u8> {
        let mut ph = alloc::vec![0u8; 36];
        ph[0..4].copy_from_slice(&id.to_le_bytes());
        ph[4..8].copy_from_slice(&action.to_le_bytes());
        ph[16] = if channel <= 14 { 1 } else { 0 };
        ph[17] = channel;
        let valid_tx = (phy >> 16) & 0xf;
        let valid_rx = (phy >> 20) & 0xf;
        ph[20..24].copy_from_slice(&valid_tx.to_le_bytes());
        ph[24..28].copy_from_slice(&((valid_rx << 1) | (1 << 10) | (1 << 12)).to_le_bytes());
        ph
    }

    /// A frame on the access point's queue (DQA queue 4): the TX command
    /// (format v6) and the 802.11 frame in one buffer, the byte-count table
    /// entry for the scheduler, then the write pointer. Returns the sequence
    /// its TX response carries.
    fn send_frame(&mut self, rings: &mut Rings, frame: &[u8], rate: u32, pm_timeout: u16) -> Result<u16, String> {
        self.send_frame_k(rings, frame, Some(rate), pm_timeout, None)
    }

    /// `ccm`: encrypt with this pairwise key (the frame carries the CCMP
    /// header with its packet number; the card appends the MIC).
    /// `rate` None: the station's rate table (LQ_CMD), walked on retries.
    fn send_frame_k(&mut self, rings: &mut Rings, frame: &[u8], rate: Option<u32>, pm_timeout: u16, ccm: Option<&[u8; 16]>) -> Result<u16, String> {
        let (tfd_ring, bufs, bc) = {
            let d = self.dma.as_ref().ok_or("no DMA memory")?;
            (d.q4_tfd, d.q4_bufs, d.bc)
        };
        let idx = rings.q4_write & 0xff;
        let buf = bufs + ((idx as usize % DATA_SLOTS) * DATA_BUF) as u64;
        let seq = ((AP_QUEUE as u16) << 8) | idx as u16;
        let len = 4 + 56 + frame.len();
        if len >= DATA_BUF {
            return Err("frame too long".into());
        }
        let mut c = alloc::vec![0u8; len];
        c[0] = TX_CMD;
        c[2..4].copy_from_slice(&seq.to_le_bytes());
        let t = 4;
        c[t..t + 2].copy_from_slice(&(frame.len() as u16).to_le_bytes());
        // ACK expected, the firmware assigns the sequence number
        let sta_rate = if rate.is_none() { 1u32 << 4 } else { 0 };
        c[t + 4..t + 8].copy_from_slice(&((1u32 << 3) | (1 << 13) | sta_rate).to_le_bytes());
        c[t + 12..t + 16].copy_from_slice(&rate.unwrap_or(0).to_le_bytes());
        c[t + 16] = AP_STA;
        if let Some(k) = ccm {
            c[t + 17] = 2; // TX_CMD_SEC_CCM
            c[t + 20..t + 36].copy_from_slice(k);
        }
        c[t + 40..t + 44].copy_from_slice(&0xffff_ffffu32.to_le_bytes()); // life time
        c[t + 49] = 60; // RTS retries
        c[t + 50] = 15; // data retries
        c[t + 51] = 8; // TID: management
        c[t + 52..t + 54].copy_from_slice(&pm_timeout.to_le_bytes());
        c[t + 56..].copy_from_slice(frame);
        unsafe {
            core::ptr::copy_nonoverlapping(c.as_ptr(), buf as *mut u8, len);
            let tfd = (tfd_ring + idx as u64 * 128) as *mut u8;
            core::ptr::write_bytes(tfd, 0, 128);
            let tb = |n: usize, addr: u64, l: usize| {
                let p = tfd.add(4 + n * 6);
                core::ptr::copy_nonoverlapping((addr as u32).to_le_bytes().as_ptr(), p, 4);
                let hi = ((l as u16) << 4) | ((addr >> 32) as u16 & 0xf);
                core::ptr::copy_nonoverlapping(hi.to_le_bytes().as_ptr(), p.add(4), 2);
                *tfd.add(3) = (n + 1) as u8;
            };
            tb(0, buf, 20);
            tb(1, buf + 20, len - 20);
            // scheduler byte count: (frame + CRC + delimiter) in dwords, station
            let mic = if ccm.is_some() { 8 } else { 0 };
            let ent = ((((frame.len() + mic + 8) + 3) / 4) as u16) | ((AP_STA as u16) << 12);
            let q = AP_QUEUE as u64 * 320;
            core::ptr::write_volatile((bc as *mut u16).add((q + idx as u64) as usize), ent);
            if idx < 64 {
                core::ptr::write_volatile((bc as *mut u16).add((q + 256 + idx as u64) as usize), ent);
            }
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        rings.q4_write = (rings.q4_write + 1) & 0xff;
        self.w(HBUS_TARG_WRPTR, rings.q4_write | (AP_QUEUE << 8));
        Ok(seq)
    }

    /// Wait for packets until `f` returns Some (other packets are logged).
    fn wait_for<T>(&mut self, rings: &mut Rings, ms: u64, what: &str, log: &mut Vec<String>, mut f: impl FnMut(u8, u8, u16, &[u8]) -> Option<T>) -> Result<T, String> {
        let t0 = crate::time::uptime_ms();
        while crate::time::uptime_ms() - t0 < ms {
            if self.r(CSR_INT) & (1 << 25) != 0 {
                return Err(format!("the firmware reported an error while waiting for {}: {}", what, self.fw_error()));
            }
            if let Some((c, g, sq, p)) = self.next_rx(rings, 50) {
                if let Some(v) = f(c, g, sq, &p) {
                    return Ok(v);
                }
                if !matches!(c, REPLY_RX_PHY_CMD | REPLY_RX_MPDU_CMD) && log.len() < 120 {
                    log.push(format!("notification {:#x} (group {}, {} bytes)", c, g, p.len()));
                }
            }
        }
        Err(format!("no {} within {} ms", what, ms))
    }

    /// Step 6: join the network. So far: contexts, station, queue, time on
    /// the channel, then open-system authentication.
    fn deauth_now(&mut self, rings: &mut Rings, bss: &aios_wlan::frames::Bss) {
        if let Some(own) = self.mac {
            let rate = if bss.channel <= 14 { 10 | (1 << 9) | (1 << 14) } else { 13 | (1 << 14) };
            let f = aios_wlan::frames::deauth(&own, &bss.bssid, 3, 0);
            if self.send_frame(rings, &f, rate, 2).is_ok() {
                let _ = self.wait_for(rings, 300, "the deauthentication TX", &mut Vec::new(), |c, _, _, _| (c == TX_CMD).then(|| ()));
            }
        }
    }

    /// Join, then mark the MAC context associated with the DTIM timing of
    /// the next beacon. On failure the access point is told we leave.
    fn connect(&mut self, mut rings: Rings, phy: u32, bss: &aios_wlan::frames::Bss, psk: &[u8; 32], log: &mut Vec<String>) -> Result<Link, String> {
        let r = self.join(&mut rings, phy, bss, psk, log).and_then(|(sup, tk, aid, gpn)| {
            let own = self.mac.ok_or("no MAC address")?;
            // the next beacon: TSF, the firmware's time of arrival, TIM
            let mut sys_ts = 0u32;
            let bssid = bss.bssid;
            let (tsf, ts, count, period) = self.wait_for(&mut rings, 1500, "a beacon after association", log, |c, _, _, p| {
                if c == REPLY_RX_PHY_CMD && p.len() >= 8 {
                    sys_ts = u32::from_le_bytes([p[4], p[5], p[6], p[7]]);
                }
                if c != REPLY_RX_MPDU_CMD || p.len() < 4 {
                    return None;
                }
                let n = u16::from_le_bytes([p[0], p[1]]) as usize;
                let f = &p[4..(4 + n).min(p.len())];
                if f.len() < 36 || f[0] != 0x80 || f[16..22] != bssid {
                    return None;
                }
                let tsf = u64::from_le_bytes(f[24..32].try_into().unwrap());
                let tim = aios_wlan::frames::ies(&f[36..]).find(|(id, _)| *id == 5).map(|(_, e)| e.to_vec())?;
                (tim.len() >= 2).then(|| (tsf, sys_ts, tim[0], tim[1]))
            })?;
            let m = mac_ctx_cmd(2, &own, bss, Some((aid, period, tsf, ts, count)));
            self.command(&mut rings, MAC_CONTEXT_CMD, &m, log)?;
            log.push(format!("MAC context associated (DTIM period {}, beacon interval {} TU)", period, bss.beacon_interval));
            let band24 = bss.channel <= 14;
            let rc = RateCtl::new(bss);
            self.command(&mut rings, LQ_CMD, &rc.lq(), log)?;
            log.push(format!("rate table set: starting at {}{}", rc.name(), if bss.ht { " (HT)" } else { "" }));
            Ok((sup, tk, gpn, own, band24, rc))
        });
        match r {
            Ok((sup, tk, gpn, own, band24, rc)) => Ok(Link {
                rings: Rings { keep: true, ..rings },
                bss: bss.clone(),
                own,
                rate_mgmt: if band24 { 10 | (1 << 9) | (1 << 14) } else { 13 | (1 << 14) },
                sup,
                tk,
                tx_pn: 0,
                rx_pn: [0; 17],
                group_pn: gpn,
                rx_queue: VecDeque::new(),
                inflight: 0,
                rc,
                rate_changes: 0,
                since: crate::time::uptime_ms(),
                rx_frames: 0,
                tx_frames: 0,
                tx_failed: 0,
                dropped: 0,
                missed_beacons: 0,
            }),
            Err(e) => {
                self.deauth_now(&mut rings, bss);
                log.push("deauthenticated (leaving)".into());
                Err(e)
            }
        }
    }

    /// Leave the network and stop the card.
    pub fn disconnect(&mut self) {
        if let Some(mut l) = self.link.take() {
            let bss = l.bss.clone();
            self.deauth_now(&mut l.rings, &bss);
        }
        self.release();
        self.stop();
    }

    pub fn linked(&self) -> bool {
        self.link.is_some()
    }

    pub fn link_can_send(&self) -> bool {
        self.link.as_ref().map(|l| l.inflight < TX_INFLIGHT_MAX).unwrap_or(false)
    }

    pub fn link_recv(&mut self) -> Option<Vec<u8>> {
        self.link.as_mut()?.rx_queue.pop_front()
    }

    /// An Ethernet frame out, encrypted with the pairwise key.
    pub fn link_send(&mut self, eth: &[u8]) -> bool {
        let Some(mut l) = self.link.take() else { return false };
        let ok = self.send_on(&mut l, eth);
        self.link = Some(l);
        ok
    }

    fn send_on(&mut self, l: &mut Link, eth: &[u8]) -> bool {
        if l.inflight >= TX_INFLIGHT_MAX {
            return false;
        }
        let Some(mut f) = aios_wlan::frames::data_from_ethernet(eth, &l.bss.bssid, false, 0) else { return false };
        l.tx_pn += 1;
        let pn = l.tx_pn;
        let hdr = [pn as u8, (pn >> 8) as u8, 0, 0x20, (pn >> 16) as u8, (pn >> 24) as u8, (pn >> 32) as u8, (pn >> 40) as u8];
        f.splice(24..24, hdr);
        f[1] |= 0x40; // protected
        let tk = l.tk;
        match self.send_frame_k(&mut l.rings, &f, None, 0, Some(&tk)) {
            Ok(_) => {
                l.inflight += 1;
                l.tx_frames += 1;
                true
            }
            Err(_) => false,
        }
    }

    /// Move frames: TX responses, received data (decrypted by the card,
    /// checked here: MIC status and packet-number replay), EAPOL to the
    /// supplicant (group rekeys), deauthentication. Ends the link when the
    /// access point sends us away or the firmware fails.
    pub fn poll_link(&mut self) {
        let Some(mut l) = self.link.take() else { return };
        let mut down: Option<String> = None;
        if self.r(CSR_INT) & (1 << 25) != 0 {
            down = Some(self.fw_error());
        }
        let mut n = 0;
        while down.is_none() && n < 64 {
            let Some((c, _, sq, p)) = self.poll_rx(&mut l.rings) else { break };
            n += 1;
            match c {
                TX_CMD if (sq >> 8) as u32 == AP_QUEUE => {
                    l.inflight = l.inflight.saturating_sub(1);
                    let ok = p.len() >= 38 && u16::from_le_bytes([p[36], p[37]]) & 0xff == 1;
                    if !ok {
                        l.tx_failed += 1;
                    }
                    if l.rc.record(ok, p.get(3).copied().unwrap_or(0)) {
                        let q = l.rc.lq();
                        let mut log = Vec::new();
                        if self.command(&mut l.rings, LQ_CMD, &q, &mut log).is_ok() {
                            l.rate_changes += 1;
                        }
                    }
                }
                0xa2 => l.missed_beacons += 1, // MISSED_BEACONS_NOTIFICATION
                REPLY_RX_MPDU_CMD if p.len() >= 4 => {
                    let len = u16::from_le_bytes([p[0], p[1]]) as usize;
                    if p.len() < 4 + len {
                        continue;
                    }
                    let f = &p[4..4 + len];
                    let status = if p.len() >= 8 + len { u32::from_le_bytes(p[4 + len..8 + len].try_into().unwrap()) } else { 0 };
                    if let Some(reason) = aios_wlan::frames::deauth_reason(f, &l.own) {
                        if f[16..22] == l.bss.bssid {
                            down = Some(format!("the access point ended the connection (reason {})", reason));
                        }
                        continue;
                    }
                    // block-ack session requests: declined (no aggregation yet),
                    // so the access point sends single frames
                    if f.len() >= 31 && f[0] == 0xd0 && f[24] == 3 && f[25] == 0 && f[4..10] == l.own && f[10..16] == l.bss.bssid {
                        let mut a = Vec::with_capacity(33);
                        a.extend_from_slice(&[0xd0, 0, 0, 0]);
                        a.extend_from_slice(&l.bss.bssid);
                        a.extend_from_slice(&l.own);
                        a.extend_from_slice(&l.bss.bssid);
                        a.extend_from_slice(&[0, 0]);
                        a.extend_from_slice(&[3, 1, f[26], 37, 0, f[27], f[28], 0, 0]);
                        let rate = l.rate_mgmt;
                        if self.send_frame(&mut l.rings, &a, rate, 0).is_ok() {
                            l.inflight += 1;
                        }
                        continue;
                    }
                    if f.len() < 24 || f[0] & 0x0c != 0x08 || f[16..22] != l.bss.bssid && f[10..16] != l.bss.bssid {
                        continue;
                    }
                    match self.rx_data(&mut l, f, status) {
                        Some(eth) if eth.len() >= 14 && eth[12..14] == [0x88, 0x8e] => self.eapol_on_link(&mut l, &eth),
                        Some(eth) => {
                            l.rx_frames += 1;
                            if l.rx_queue.len() < 128 {
                                l.rx_queue.push_back(eth);
                            } else {
                                l.dropped += 1;
                            }
                        }
                        None => {}
                    }
                }
                _ => {}
            }
        }
        match down {
            None => self.link = Some(l),
            Some(why) => {
                crate::warn!("wifi: link down: {}", why);
                self.link = None;
                self.release();
                self.stop();
            }
        }
    }

    /// A received data frame to Ethernet: protected frames must have been
    /// decrypted with a good MIC and carry a fresh packet number; the only
    /// unprotected frames taken are EAPOL.
    fn rx_data(&mut self, l: &mut Link, f: &[u8], status: u32) -> Option<Vec<u8>> {
        let qos = f[0] & 0x80 != 0;
        let mut hl = 24 + if qos { 2 } else { 0 };
        if qos && f[1] & 0x80 != 0 {
            hl += 4;
        }
        if f[1] & 0x40 == 0 {
            let e = aios_wlan::frames::ethernet_from_data(f)?;
            if e.len() >= 14 && e[12..14] == [0x88, 0x8e] {
                return Some(e);
            }
            l.dropped += 1;
            return None;
        }
        if status & 0x700 != 0x200 || status & (1 << 6) == 0 || f.len() < hl + 16 {
            l.dropped += 1;
            return None;
        }
        let iv = &f[hl..hl + 8];
        let pn = iv[0] as u64 | (iv[1] as u64) << 8 | (iv[4] as u64) << 16 | (iv[5] as u64) << 24 | (iv[6] as u64) << 32 | (iv[7] as u64) << 40;
        let last = if f[4] & 1 != 0 {
            &mut l.group_pn
        } else {
            let tid = if qos { (f[24] & 0xf) as usize } else { 16 };
            &mut l.rx_pn[tid.min(16)]
        };
        if pn <= *last && *last != 0 {
            l.dropped += 1;
            return None;
        }
        *last = pn;
        let mut plain = Vec::with_capacity(f.len());
        plain.extend_from_slice(&f[..hl]);
        plain.extend_from_slice(&f[hl + 8..f.len() - 8]);
        plain[1] &= !0x40;
        aios_wlan::frames::ethernet_from_data(&plain)
    }

    fn eapol_on_link(&mut self, l: &mut Link, eth: &[u8]) {
        let mut snonce = [0u8; 32];
        crate::sys::rng::fill(&mut snonce);
        use aios_wlan::supplicant::Event;
        for ev in l.sup.on_eapol(&eth[14..], &snonce) {
            match ev {
                Event::Send(body) => {
                    let mut e = Vec::with_capacity(14 + body.len());
                    e.extend_from_slice(&l.bss.bssid);
                    e.extend_from_slice(&l.own);
                    e.extend_from_slice(&[0x88, 0x8e]);
                    e.extend_from_slice(&body);
                    self.send_on(l, &e);
                }
                Event::InstallGroup { index, key, rsc } => {
                    let mut log = Vec::new();
                    if self.install_key(&mut l.rings, 1, 2 | (1 << 3) | ((index as u16 & 3) << 8) | (1 << 14), &key, &rsc, &mut log).is_ok() {
                        l.group_pn = pn48(&rsc);
                        crate::info!("wifi: group key renewed");
                    }
                }
                Event::InstallPairwise(k) => {
                    let mut log = Vec::new();
                    if self.install_key(&mut l.rings, 0, 2 | (1 << 3), &k, &[0; 8], &mut log).is_ok() {
                        l.tk = k;
                        l.tx_pn = 0;
                        l.rx_pn = [0; 17];
                    }
                }
                Event::Rejected(why) => crate::warn!("wifi: EAPOL frame ignored: {}", why),
                Event::Connected => {}
            }
        }
    }

    /// A key into the firmware (ADD_STA_KEY v1, 64 bytes) for the access
    /// point's station: CCMP, `rsc` the receive packet number to start from.
    fn install_key(&mut self, rings: &mut Rings, offset: u8, flags: u16, key: &[u8], rsc: &[u8; 8], log: &mut Vec<String>) -> Result<(), String> {
        let mut k = alloc::vec![0u8; 64];
        k[0] = AP_STA;
        k[1] = offset;
        k[2..4].copy_from_slice(&flags.to_le_bytes());
        k[4..4 + key.len().min(32)].copy_from_slice(&key[..key.len().min(32)]);
        // PN0, PN1, a 2-byte hole, PN2..PN5 (format v1)
        k[36] = rsc[0];
        k[37] = rsc[1];
        k[40..44].copy_from_slice(&rsc[2..6]);
        let r = self.command(rings, ADD_STA_KEY, &k, log)?;
        let st = if r.len() >= 4 { u32::from_le_bytes(r[..4].try_into().unwrap()) } else { 0 };
        if st != 1 {
            return Err(format!("installing a key failed (status {:#x})", st));
        }
        Ok(())
    }

    fn join(&mut self, rings: &mut Rings, phy: u32, bss: &aios_wlan::frames::Bss, psk: &[u8; 32], log: &mut Vec<String>) -> Result<(aios_wlan::supplicant::Supplicant, [u8; 16], u16, u64), String> {
        let own = self.mac.ok_or("no MAC address")?;
        let band24 = bss.channel <= 14;
        log.push(format!("joining '{}' at {:02x?} on channel {} ({} dBm)", bss.ssid, bss.bssid, bss.channel, bss.signal));
        // PHY context 0 to the access point's channel
        let ph = Self::phy_ctx_cmd(0, 2, phy, bss.channel);
        self.command(rings, PHY_CONTEXT_CMD, &ph, log)?;
        self.sf_cfg(rings, 2, log)?;
        // MAC context 0: a BSS station, not associated, beacons let through
        let p32 = |m: &mut Vec<u8>, at: usize, v: u32| m[at..at + 4].copy_from_slice(&v.to_le_bytes());
        let m = mac_ctx_cmd(1, &own, bss, None);
        self.command(rings, MAC_CONTEXT_CMD, &m, log)?;
        // binding 0: MAC 0 on PHY 0
        let mut b = alloc::vec![0u8; 24];
        p32(&mut b, 4, 1);
        p32(&mut b, 12, 0xffff_ffff);
        p32(&mut b, 16, 0xffff_ffff);
        self.command(rings, BINDING_CONTEXT_CMD, &b, log)?;
        // per-MAC power before anything else (Intel: "otherwise fw will
        // complain"): no power saving, keep-alive 25 s
        let mut pw = alloc::vec![0u8; 40];
        pw[6..8].copy_from_slice(&25u16.to_le_bytes());
        self.command(rings, 0xa9, &pw, log)?;
        log.push("MAC context, PHY context and binding added".into());
        // the access point as station 0
        let mut st = alloc::vec![0u8; 44];
        st[2..4].copy_from_slice(&0xffffu16.to_le_bytes()); // no aggregation
        st[8..14].copy_from_slice(&bss.bssid);
        st[16] = AP_STA;
        let r = self.command(rings, ADD_STA, &st, log)?;
        let _ = AUX_STA;
        let status = |r: &[u8]| if r.len() >= 4 { u32::from_le_bytes(r[..4].try_into().unwrap()) } else { 0 };
        if status(&r) != 1 {
            return Err(format!("adding the station failed (status {:#x})", status(&r)));
        }
        // its queue: 4, management TID 8, VO FIFO
        self.w(HBUS_TARG_WRPTR, AP_QUEUE << 8);
        let q = [0u8, AP_STA, 8, AP_QUEUE as u8, 1, 0, AP_FIFO, 64, 0, 0, 0, 0];
        self.command(rings, SCD_QUEUE_CFG, &q, log)?;
        st[0] = 1; // modify
        st[17] = 1 << 7; // queues
        st[40..44].copy_from_slice(&(1u32 << AP_QUEUE).to_le_bytes());
        let r = self.command(rings, ADD_STA, &st, log)?;
        if status(&r) != 1 {
            return Err(format!("giving the station its queue failed (status {:#x})", status(&r)));
        }
        log.push(format!("station {} with queue {} added", AP_STA, AP_QUEUE));
        // time on the channel: an "aggressive association" time event
        let mut te = alloc::vec![0u8; 36];
        p32(&mut te, 4, 1);
        let bi = (bss.beacon_interval as u32).max(100);
        p32(&mut te, 16, bi / 2); // max delay
        p32(&mut te, 24, 1); // interval
        p32(&mut te, 28, 1000); // duration, TU (~1 s: auth, assoc, 4-way handshake)
        te[32] = 1;
        te[34..36].copy_from_slice(&(0x1u16 | 0x2 | 0x800).to_le_bytes());
        let r = self.command(rings, TIME_EVENT_CMD, &te, log)?;
        if status(&r) != 0 {
            return Err(format!("the time event was refused (status {:#x})", status(&r)));
        }
        self.wait_for(rings, 1500, "the time event start", log, |c, _, _, p| (c == TIME_EVENT_NOTIFICATION && p.len() >= 24).then(|| ()))?;
        log.push("on the channel (time event started)".into());
        // open-system authentication
        let rate = if band24 { 10 | (1 << 9) | (1 << 14) } else { 13 | (1 << 14) };
        let auth = aios_wlan::frames::auth_request(&own, &bss.bssid, 0);
        let seq = self.send_frame(rings, &auth, rate, 2)?;
        let mut tx_status = None;
        let mut auth_status = None;
        let t0 = crate::time::uptime_ms();
        self.wait_for(rings, 1500, "the authentication answer", log, |c, _, sq, p| {
            if c == TX_CMD && sq == seq && p.len() >= 38 {
                tx_status = Some((u16::from_le_bytes([p[36], p[37]]) & 0xff, p[3]));
            }
            if c == REPLY_RX_MPDU_CMD && p.len() >= 4 {
                let n = u16::from_le_bytes([p[0], p[1]]) as usize;
                let f = &p[4..(4 + n).min(p.len())];
                if let Some(st) = aios_wlan::frames::auth_response_status(f, &own) {
                    auth_status = Some(st);
                }
            }
            (auth_status.is_some() && tx_status.is_some()).then(|| ())
        }).map_err(|e| format!("{} (TX status {:?})", e, tx_status))?;
        let (ts, retries) = tx_status.unwrap_or((0, 0));
        log.push(format!("authentication frame sent (TX status {:#x}, {} retries); answer after {} ms: status {}", ts, retries, crate::time::uptime_ms() - t0, auth_status.unwrap_or(0xffff)));
        if auth_status != Some(0) {
            return Err(format!("the access point refused authentication (status {})", auth_status.unwrap_or(0xffff)));
        }
        log.push("authenticated".into());

        // 6b: association (WPA2-PSK, CCMP; legacy rates for now)
        let own_rsn = aios_wlan::frames::Rsn::wpa2_psk_ccmp();
        // HT (802.11n) one stream, 20 MHz: short guard interval, SM power
        // save off, MCS 0-7, A-MPDU up to 64 KB
        let mut ht = alloc::vec![0u8; 26];
        ht[0] = 0x2c;
        ht[2] = 0x03;
        ht[3] = 0xff;
        ht[15] = 0x01;
        let req = aios_wlan::frames::assoc_request(&own, bss, &own_rsn, &ht, 0);
        let seq = self.send_frame(rings, &req, rate, 3)?;
        let mut tx_status = None;
        let mut resp = None;
        let t0 = crate::time::uptime_ms();
        self.wait_for(rings, 1500, "the association answer", log, |c, _, sq, p| {
            if c == TX_CMD && sq == seq && p.len() >= 38 {
                tx_status = Some(u16::from_le_bytes([p[36], p[37]]) & 0xff);
            }
            if c == REPLY_RX_MPDU_CMD && p.len() >= 4 {
                let n = u16::from_le_bytes([p[0], p[1]]) as usize;
                let f = &p[4..(4 + n).min(p.len())];
                if let Some(a) = aios_wlan::frames::assoc_response(f, &own) {
                    resp = Some(a);
                }
            }
            resp.is_some().then(|| ())
        }).map_err(|e| format!("{} (TX status {:?})", e, tx_status))?;
        let (st, aid) = resp.unwrap_or((0xffff, 0));
        log.push(format!("association answer after {} ms: status {}, association id {}", crate::time::uptime_ms() - t0, st, aid));
        if st != 0 {
            return Err(format!("the access point refused association (status {})", st));
        }
        // the binding gets all the air time
        let mut q = alloc::vec![0u8; 48];
        p32(&mut q, 4, 128);
        for i in 1..4 {
            p32(&mut q, i * 12, 0xffff_ffff);
        }
        self.command(rings, TIME_QUOTA_CMD, &q, log)?;
        log.push("associated".into());

        // 6c: the 4-way handshake (EAPOL as data frames), then the keys
        let mut sup = aios_wlan::supplicant::Supplicant::new(*psk, own, bss.bssid, own_rsn, bss.rsn_ie.clone());
        let t0 = crate::time::uptime_ms();
        let mut keys = 0;
        let mut eapol_in = 0;
        let mut tk = [0u8; 16];
        let mut gpn = 0u64;
        loop {
            if crate::time::uptime_ms() - t0 > 4000 {
                return Err(format!("the handshake did not finish within 4 s ({} EAPOL frames received)", eapol_in));
            }
            if self.r(CSR_INT) & (1 << 25) != 0 {
                return Err(format!("the firmware reported an error during the handshake: {}", self.fw_error()));
            }
            let Some((c, _, _, p)) = self.next_rx(rings, 50) else { continue };
            if c != REPLY_RX_MPDU_CMD || p.len() < 4 {
                continue;
            }
            let n = u16::from_le_bytes([p[0], p[1]]) as usize;
            let f = &p[4..(4 + n).min(p.len())];
            if let Some(reason) = aios_wlan::frames::deauth_reason(f, &own) {
                return Err(format!("the access point sent us away (reason {}); a wrong password gives reason 15 or 2", reason));
            }
            let Some(e) = aios_wlan::frames::ethernet_from_data(f) else { continue };
            if e.len() < 14 || e[12..14] != [0x88, 0x8e] {
                continue;
            }
            eapol_in += 1;
            let mut snonce = [0u8; 32];
            crate::sys::rng::fill(&mut snonce);
            for ev in sup.on_eapol(&e[14..], &snonce) {
                use aios_wlan::supplicant::Event;
                match ev {
                    Event::Send(body) => {
                        let mut eth = Vec::with_capacity(14 + body.len());
                        eth.extend_from_slice(&bss.bssid);
                        eth.extend_from_slice(&own);
                        eth.extend_from_slice(&[0x88, 0x8e]);
                        eth.extend_from_slice(&body);
                        let d = aios_wlan::frames::data_from_ethernet(&eth, &bss.bssid, false, 0).ok_or("bad EAPOL frame")?;
                        self.send_frame(rings, &d, rate, 0)?;
                        log.push(format!("EAPOL message {} received, message {} sent", eapol_in * 2 - 1, eapol_in * 2));
                    }
                    Event::InstallPairwise(k) => {
                        self.install_key(rings, 0, 2 | (1 << 3), &k, &[0; 8], log)?;
                        tk = k;
                        keys += 1;
                    }
                    Event::InstallGroup { index, key, rsc } => {
                        self.install_key(rings, 1, 2 | (1 << 3) | ((index as u16 & 3) << 8) | (1 << 14), &key, &rsc, log)?;
                        gpn = pn48(&rsc);
                        keys += 1;
                    }
                    Event::Rejected(why) => log.push(format!("EAPOL frame ignored: {}", why)),
                    Event::Connected => {
                        log.push(format!("WPA2 handshake complete in {} ms, {} keys installed: the link is secure", crate::time::uptime_ms() - t0, keys));
                        return Ok((sup, tk, aid, gpn));
                    }
                }
            }
        }
    }

    /// The NVM: all sections, the version and the MAC address.
    fn read_nvm(&mut self, rings: &mut Rings, log: &mut Vec<String>) -> Result<(), String> {
        let t0 = crate::time::uptime_ms();
        let mut sizes = Vec::new();
        let mut hw = Vec::new();
        let mut sw = Vec::new();
        for sec in 0..13u16 {
            let d = self.nvm_section(rings, sec, log)?;
            if !d.is_empty() {
                sizes.push(format!("{}:{}", sec, d.len()));
            }
            match sec {
                0 => hw = d,
                1 => sw = d,
                _ => {}
            }
        }
        log.push(format!("NVM read in {} ms, sections (number:bytes) {}", crate::time::uptime_ms() - t0, sizes.join(" ")));
        if sw.len() >= 2 {
            log.push(format!("NVM version {:#x} (Intel's driver needs at least {:#x} for the 3168)", u16::from_le_bytes([sw[0], sw[1]]), 0xd01));
        }
        if hw.len() >= 0x2a + 6 {
            let a = &hw[0x2a..0x30];
            let mac = [a[1], a[0], a[3], a[2], a[5], a[4]];
            self.mac = Some(mac);
            log.push(format!("MAC address {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]));
        }
        Ok(())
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
    fn boot_image(&mut self, fw: &[u8], img: (u32, u32), log: &mut Vec<String>) -> Result<(), String> {
        let fw = fw;
        let secs = image_sections(fw, img.0)?;
        log.push(format!("{} image: {} sections", if img == IMG_INIT { "INIT" } else { "runtime" }, secs.len()));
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
        let phy = phy_sku(fw).ok_or("the firmware file has no PHY_SKU")?;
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
                    self.err_table = w(20);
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

enum Mode {
    Scan,
    Connect(String, [u8; 32]),
}

/// The bring-up (INIT firmware, NVM, calibration, runtime firmware), then a
/// scan, and for Connect the steps of joining the network. The card is
/// stopped afterwards.
fn session(mode: Mode) -> Vec<String> {
    session_with(mode, true)
}

/// `full_scan_ok` false: a known network that is not on its channel is
/// given up at once (automatic retries stay short).
fn session_with(mode: Mode, full_scan_ok: bool) -> Vec<String> {
    let mut g = CARD.lock();
    let Some(c) = g.as_mut() else { return alloc::vec!["no supported Wi-Fi card".into()] };
    let mut log = Vec::new();
    if c.link.is_some() {
        c.disconnect();
        log.push("the previous connection was ended first".into());
    }
    let t0 = crate::time::uptime_ms();
    let r = (|| {
        if c.fw_file.is_empty() {
            return Err("no firmware file is known for this card yet".into());
        }
        let fw = read_firmware(c.fw_file)?;
        log.push(format!("{}: {} KB", c.fw_file, fw.len() / 1024));
        c.boot_image(&fw, IMG_INIT, &mut log)?;
        let db = c.init_phase(&fw, &mut log)?;
        c.stop();
        c.boot_image(&fw, IMG_REGULAR, &mut log)?;
        let mut rings = c.rt_phase(&fw, &db, &mut log)?;
        let phy = phy_sku(&fw).unwrap_or(0);
        // a known network: its last channel first (a 0.1 s scan, not 3.6 s)
        let known = match &mode {
            Mode::Connect(ssid, _) => remembered_channel(ssid),
            Mode::Scan => None,
        };
        let only = known.map(|ch| alloc::vec![ch]);
        if let Err(e) = c.scan(&mut rings, phy, &mut log, only.as_deref()) {
            c.release();
            return Err(e);
        }
        if let Mode::Connect(ssid, _) = &mode {
            if known.is_some() && !c.networks.iter().any(|b| &b.ssid == ssid) {
                if !full_scan_ok {
                    c.release();
                    return Err(format!("'{}' is not on its usual channel", ssid));
                }
                log.push("not on its usual channel: scanning all".into());
                if let Err(e) = c.scan(&mut rings, phy, &mut log, None) {
                    c.release();
                    return Err(e);
                }
            }
        }
        if let Mode::Connect(ssid, psk) = &mode {
            let bss = c.networks.iter().filter(|b| &b.ssid == ssid).max_by_key(|b| b.signal).cloned();
            let Some(bss) = bss else {
                c.release();
                return Err(format!("'{}' was not found in the scan", ssid));
            };
            match c.connect(rings, phy, &bss, psk, &mut log) {
                Ok(l) => {
                    if known != Some(bss.channel) {
                        remember_channel(ssid, bss.channel);
                    }
                    return Ok(Some(l));
                }
                Err(e) => {
                    c.release();
                    return Err(e);
                }
            }
        }
        c.release();
        Ok(None)
    })();
    match r {
        Ok(Some(l)) => {
            log.push(format!("connected in {} ms; the card stays up (wifi disconnect ends it)", crate::time::uptime_ms() - t0));
            c.link = Some(l);
        }
        Ok(None) => {
            c.stop();
            log.push(format!("done ({} ms in all); the card is stopped again", crate::time::uptime_ms() - t0));
        }
        Err(e) => {
            c.stop();
            log.push(format!("stopped: {}", e));
        }
    }
    for l in &log {
        crate::info!("wifi: {}", l);
    }
    log
}

/// `wifi start`: the whole bring-up log, ending with a scan.
pub fn start() -> Vec<String> {
    session(Mode::Scan)
}

/// `wifi connect [network]`: join a saved network (the steps verified so far).
pub fn connect_cmd(ssid: &str) -> Vec<String> {
    USER_OFF.store(false, core::sync::atomic::Ordering::Relaxed);
    connect_with(ssid, true)
}

fn connect_with(ssid: &str, full_scan_ok: bool) -> Vec<String> {
    let nets = saved();
    let pick = if ssid.is_empty() { nets.first().cloned() } else { nets.iter().find(|(s, _)| s == ssid).cloned() };
    crate::net::wlan::stop();
    match pick {
        Some((s, k)) => {
            let mut log = session_with(Mode::Connect(s, k), full_scan_ok);
            if link_mac().is_some() {
                log.push(if crate::net::ethernet_link() {
                    "DHCP over Wi-Fi starts beside Ethernet (wifi shows the address; wifi ping tests the path)".into()
                } else {
                    "DHCP over Wi-Fi starts: Wi-Fi carries the network (no Ethernet link)".into()
                });
            }
            log
        }
        None => alloc::vec!["that network is not saved (wifi join <network> <password>)".into()],
    }
}

/// Channels where saved networks were last joined (not secret; beside
/// the keys in the private folder).
const CHANNELS_FILE: &str = "/aios/wifi/channels.tsv";

fn remembered_channel(ssid: &str) -> Option<u8> {
    let b = crate::fs::read(crate::ai::knowledge::data_vol(), CHANNELS_FILE).ok()?;
    String::from_utf8_lossy(&b).lines().find_map(|l| {
        let (s, c) = l.split_once('\t')?;
        if s == ssid { c.trim().parse().ok() } else { None }
    })
}

fn remember_channel(ssid: &str, ch: u8) {
    let vol = crate::ai::knowledge::data_vol();
    let old = crate::fs::read(vol, CHANNELS_FILE).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut text: String = old.lines().filter(|l| l.split('\t').next() != Some(ssid)).map(|l| format!("{}\n", l)).collect();
    text.push_str(&format!("{}\t{}\n", ssid, ch));
    let _ = crate::fs::mkdir(vol, "/aios/wifi");
    let _ = crate::fs::write(vol, CHANNELS_FILE, text.as_bytes());
}

/// `wifi disconnect` was used: no automatic reconnecting until `wifi connect`
static USER_OFF: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static AUTO: IrqLock<(u64, u64, u32)> = IrqLock::new((0, 0, 0)); // next try (ms), backoff (ms), attempts

pub fn auto_enabled() -> bool {
    crate::sys::config::get("wifi_auto").as_deref() != Some("off")
}

/// From the main loop: connect to the first saved network at boot (after
/// 3 s, when the screen is up), and again with backoff when the link is
/// lost: 30 s doubling to 10 min. Retries scan only the usual channel,
/// except every 5th, so a missing network costs 0.1 s, not 3.6 s.
pub fn maybe_autoconnect() {
    use core::sync::atomic::Ordering;
    let now = crate::time::uptime_ms();
    if now < 3000 || USER_OFF.load(Ordering::Relaxed) || !auto_enabled() {
        return;
    }
    {
        let a = AUTO.lock();
        if now < a.0 {
            return;
        }
    }
    let present = match CARD.try_lock() {
        Some(g) => match g.as_ref() {
            Some(c) => c.link.is_some(),
            None => return, // no card
        },
        None => return, // busy
    };
    if present {
        let mut a = AUTO.lock();
        a.1 = 0;
        a.2 = 0;
        a.0 = now + 2000;
        return;
    }
    if saved().is_empty() {
        AUTO.lock().0 = now + 60_000;
        return;
    }
    let attempts = AUTO.lock().2;
    let log = connect_with("", attempts % 5 == 0);
    let ok = link_mac().is_some();
    crate::info!("wifi: automatic connect {}", if ok { "succeeded" } else { "failed" });
    let mut a = AUTO.lock();
    if ok {
        a.1 = 0;
        a.2 = 0;
        a.0 = now + 2000;
    } else {
        a.1 = if a.1 == 0 { 30_000 } else { (a.1 * 2).min(600_000) };
        a.2 += 1;
        a.0 = crate::time::uptime_ms() + a.1;
        if let Some(l) = log.last() {
            crate::info!("wifi: next try in {} s ({})", a.1 / 1000, l);
        }
    }
}

/// `wifi disconnect`
pub fn disconnect_cmd() -> Vec<String> {
    USER_OFF.store(true, core::sync::atomic::Ordering::Relaxed);
    crate::net::wlan::stop();
    let mut g = CARD.lock();
    match g.as_mut() {
        Some(c) if c.link.is_some() => {
            c.disconnect();
            alloc::vec!["disconnected; the card is stopped".into()]
        }
        _ => alloc::vec!["not connected".into()],
    }
}

/// Run `f` on the card if it holds a link and is not busy (a session
/// running on the card keeps it locked).
pub fn with_link<R>(f: impl FnOnce(&mut Card) -> R) -> Option<R> {
    let mut g = CARD.try_lock()?;
    let c = g.as_mut()?;
    if c.link.is_none() {
        return None;
    }
    Some(f(c))
}

/// Before a hot deploy or reboot: the card must not keep writing received
/// frames into memory the next kernel owns. Leaves the network politely.
pub fn quiesce() {
    let mut g = CARD.lock();
    if let Some(c) = g.as_mut() {
        if c.link.is_some() {
            c.disconnect();
        } else {
            c.stop();
        }
    }
}

/// The link's MAC address while connected (None when not, or busy).
pub fn link_mac() -> Option<[u8; 6]> {
    CARD.try_lock()?.as_ref()?.link.as_ref().map(|l| l.own)
}

/// True while a Wi-Fi command holds the card.
pub fn busy() -> bool {
    CARD.try_lock().is_none()
}

/// Two lines about the connection, if there is one: where and how fast,
/// then the traffic.
pub fn link_lines() -> Option<Vec<String>> {
    let g = CARD.try_lock()?;
    let l = g.as_ref()?.link.as_ref()?;
    Some(alloc::vec![
        format!("connected to '{}' · channel {} · {} dBm · {}{}", l.bss.ssid, l.bss.channel, l.bss.signal, l.rc.name(), if l.rc.ht { " Mbit/s (HT)" } else { "" }),
        format!("up {} s · received {} · sent {} ({} failed) · {} dropped", (crate::time::uptime_ms() - l.since) / 1000, l.rx_frames, l.tx_frames, l.tx_failed, l.dropped),
        format!("{} rate changes · {} missed beacons", l.rate_changes, l.missed_beacons),
    ])
}

/// `wifi scan`: the whole bring-up, then only the networks found.
pub fn scan() -> Vec<String> {
    let log = start();
    let mut out: Vec<String> = log.iter().filter(|l| l.starts_with("scan complete") || l.starts_with("  ") || l.starts_with("stopped:")).cloned().collect();
    if out.is_empty() {
        out = log;
    }
    out
}

// ------------------------------------------------------------ saved networks

/// Saved networks: `ssid <TAB> psk-hex` lines. Only the derived WPA2 key
/// (PBKDF2 of the password and the network name) is stored, never the
/// password.
const NETWORKS: &str = "/aios/wifi/networks.tsv";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

pub fn saved() -> Vec<(String, [u8; 32])> {
    let vol = crate::ai::knowledge::data_vol();
    let Ok(b) = crate::fs::read(vol, NETWORKS) else { return Vec::new() };
    String::from_utf8_lossy(&b)
        .lines()
        .filter_map(|l| {
            let (ssid, k) = l.split_once('\t')?;
            let k: [u8; 32] = unhex(k.trim())?.try_into().ok()?;
            Some((String::from(ssid), k))
        })
        .collect()
}

fn save_all(v: &[(String, [u8; 32])]) -> Result<(), String> {
    let vol = crate::ai::knowledge::data_vol();
    let _ = crate::fs::mkdir(vol, "/aios/wifi");
    let text: String = v.iter().map(|(s, k)| format!("{}\t{}\n", s, hex(k))).collect();
    crate::fs::write(vol, NETWORKS, text.as_bytes())
}

/// `wifi join <network> <password | psk:64 hex digits>` (network names
/// with spaces are not supported yet).
pub fn join_cmd(args: &str) -> Vec<String> {
    let mut it = args.splitn(2, char::is_whitespace);
    let (Some(ssid), Some(secret)) = (it.next(), it.next()) else {
        return alloc::vec!["usage: wifi join <network> <password>".into()];
    };
    match save_network(ssid, secret.trim()) {
        Ok(m) | Err(m) => alloc::vec![m],
    }
}

/// Save a network: the password (8-63 characters) or `psk:<64 hex>` becomes
/// the derived key; the password itself is not kept.
pub fn save_network(ssid: &str, secret: &str) -> Result<String, String> {
    let key: [u8; 32] = if let Some(h) = secret.strip_prefix("psk:") {
        unhex(h).and_then(|v| v.try_into().ok()).ok_or("a psk: key is 64 hexadecimal digits")?
    } else {
        if secret.len() < 8 || secret.len() > 63 {
            return Err("a WPA2 password has 8 to 63 characters".into());
        }
        aios_wlan::crypto::psk(secret.as_bytes(), ssid.as_bytes())
    };
    let mut v = saved();
    v.retain(|(s, _)| s != ssid);
    v.push((String::from(ssid), key));
    save_all(&v).map_err(|e| format!("could not save: {}", e))?;
    Ok(format!("saved '{}' (only the derived key is stored, not the password)", ssid))
}

/// Saved network names, in order (the first is joined automatically).
pub fn saved_names() -> Vec<String> {
    saved().into_iter().map(|(s, _)| s).collect()
}

/// Networks from the last scan: name, channel, signal (dBm), secured.
pub fn last_scan() -> Vec<(String, u8, i8, bool)> {
    let Some(g) = CARD.try_lock() else { return Vec::new() };
    let Some(c) = g.as_ref() else { return Vec::new() };
    let mut v: Vec<(String, u8, i8, bool)> = Vec::new();
    for b in &c.networks {
        if b.ssid.is_empty() {
            continue;
        }
        match v.iter_mut().find(|e| e.0 == b.ssid) {
            Some(e) if e.2 >= b.signal => {}
            Some(e) => *e = (b.ssid.clone(), b.channel, b.signal, b.capability & 0x10 != 0),
            None => v.push((b.ssid.clone(), b.channel, b.signal, b.capability & 0x10 != 0)),
        }
    }
    v.sort_by_key(|e| -(e.2 as i32));
    v
}

pub fn card_present() -> bool {
    CARD.lock().is_some()
}

pub fn forget_cmd(ssid: &str) -> Vec<String> {
    let mut v = saved();
    let n = v.len();
    v.retain(|(s, _)| s != ssid);
    if v.len() == n {
        return alloc::vec![format!("'{}' is not saved", ssid)];
    }
    match save_all(&v) {
        Ok(()) => alloc::vec![format!("forgot '{}'", ssid)],
        Err(e) => alloc::vec![format!("could not save: {}", e)],
    }
}

pub fn saved_list() -> Vec<String> {
    let v = saved();
    if v.is_empty() {
        return alloc::vec!["no saved networks (wifi join <network> <password>)".into()];
    }
    v.iter().map(|(s, _)| s.clone()).collect()
}
