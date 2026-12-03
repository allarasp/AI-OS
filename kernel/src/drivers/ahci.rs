//! SATA via AHCI: polled, one command slot per port, 48-bit LBA DMA.
//!
//! Enough to read and write the SSD the machine boots from (the EliteDesk
//! 800 G2/G3 Mini use a SATA M.2 or 2.5" drive behind the PCH's AHCI
//! controller). The firmware already brought the links up; we take the
//! controller over without resetting it, so the drives stay ready.

use crate::hw::pci::Device;
use crate::mm::regions::alloc_dma32;
use crate::sys::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

const CAP2: u64 = 0x24;
const BOHC: u64 = 0x28;
const GHC: u64 = 0x04;
const PI: u64 = 0x0c;

// port registers (offset from port base)
const P_CLB: u64 = 0x00;
const P_FB: u64 = 0x08;
const P_IS: u64 = 0x10;
const P_IE: u64 = 0x14;
const P_CMD: u64 = 0x18;
const P_TFD: u64 = 0x20;
const P_SIG: u64 = 0x24;
const P_SSTS: u64 = 0x28;
const P_SERR: u64 = 0x30;
const P_CI: u64 = 0x38;

const BOUNCE: usize = 1 << 20; // 1 MiB per command

fn r32(a: u64) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
fn w32(a: u64, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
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

pub struct Disk {
    port: u64,
    pub index: usize,
    pub port_no: u32,
    pub model: String,
    pub serial: String,
    pub sectors: u64,
    clb: u64,
    ctba: u64,
    buf: u64,
    pub pci: (u8, u8, u8),
}

unsafe impl Send for Disk {}

pub static DISKS: IrqLock<Vec<Disk>> = IrqLock::new(Vec::new());

fn ata_string(words: &[u16]) -> String {
    let mut s = String::new();
    for w in words {
        s.push((w >> 8) as u8 as char);
        s.push((*w & 0xff) as u8 as char);
    }
    String::from(s.trim())
}

impl Disk {
    fn reg(&self, r: u64) -> u64 {
        self.port + r
    }

    /// Issue one command in slot 0 and wait for it.
    fn issue(&mut self, cmd: u8, lba: u64, count: u16, write: bool, bytes: usize) -> Result<(), String> {
        unsafe {
            // command header 0
            let h = self.clb as *mut u32;
            let prdtl: u32 = if bytes > 0 { 1 } else { 0 };
            write_volatile(h, 5 | if write { 1 << 6 } else { 0 } | (prdtl << 16));
            write_volatile(h.add(1), 0);
            write_volatile(h.add(2), self.ctba as u32);
            write_volatile(h.add(3), (self.ctba >> 32) as u32);
            // command FIS
            let t = self.ctba as *mut u8;
            core::ptr::write_bytes(t, 0, 0x80 + 16);
            let fis = [
                0x27u8, 0x80, cmd, 0,
                lba as u8, (lba >> 8) as u8, (lba >> 16) as u8, 1 << 6,
                (lba >> 24) as u8, (lba >> 32) as u8, (lba >> 40) as u8, 0,
                count as u8, (count >> 8) as u8, 0, 0,
            ];
            core::ptr::copy_nonoverlapping(fis.as_ptr(), t, fis.len());
            if bytes > 0 {
                let prd = (self.ctba + 0x80) as *mut u32;
                write_volatile(prd, self.buf as u32);
                write_volatile(prd.add(1), (self.buf >> 32) as u32);
                write_volatile(prd.add(3), (bytes as u32 - 1) & 0x3f_ffff);
            }
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        w32(self.reg(P_IS), 0xffff_ffff);
        w32(self.reg(P_CI), 1);
        let ok = wait(|| r32(self.reg(P_CI)) & 1 == 0 || r32(self.reg(P_IS)) & (1 << 30) != 0, 10_000);
        let tfd = r32(self.reg(P_TFD));
        if !ok {
            return Err(format!("command {:#x} timed out (TFD {:#x})", cmd, tfd));
        }
        if r32(self.reg(P_IS)) & (1 << 30) != 0 || tfd & 1 != 0 {
            let e = format!("command {:#x} failed (TFD {:#x}, SERR {:#x})", cmd, tfd, r32(self.reg(P_SERR)));
            self.recover();
            return Err(e);
        }
        Ok(())
    }

    fn recover(&mut self) {
        let c = self.reg(P_CMD);
        w32(c, r32(c) & !1);
        wait(|| r32(c) & (1 << 15) == 0, 500);
        w32(self.reg(P_SERR), 0xffff_ffff);
        w32(self.reg(P_IS), 0xffff_ffff);
        w32(c, r32(c) | 1);
    }

    pub fn read(&mut self, lba: u64, out: &mut [u8]) -> Result<(), String> {
        let mut done = 0;
        while done < out.len() {
            let n = (out.len() - done).min(BOUNCE);
            let secs = n.div_ceil(512);
            self.issue(0x25, lba + (done / 512) as u64, secs as u16, false, secs * 512)?;
            unsafe { core::ptr::copy_nonoverlapping(self.buf as *const u8, out[done..].as_mut_ptr(), n) };
            done += n;
        }
        Ok(())
    }

    /// Write whole sectors (`data.len()` must be a multiple of 512).
    pub fn write(&mut self, lba: u64, data: &[u8]) -> Result<(), String> {
        if data.len() % 512 != 0 {
            return Err("unaligned write".into());
        }
        let mut done = 0;
        while done < data.len() {
            let n = (data.len() - done).min(BOUNCE);
            unsafe { core::ptr::copy_nonoverlapping(data[done..].as_ptr(), self.buf as *mut u8, n) };
            self.issue(0x35, lba + (done / 512) as u64, (n / 512) as u16, true, n)?;
            done += n;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result<(), String> {
        self.issue(0xea, 0, 0, false, 0)
    }
}

fn take_ownership(abar: u64) {
    if r32(abar + CAP2) & 1 != 0 {
        w32(abar + BOHC, r32(abar + BOHC) | 2);
        wait(|| r32(abar + BOHC) & 1 == 0, 25);
        if r32(abar + BOHC) & (1 << 4) != 0 {
            wait(|| r32(abar + BOHC) & 1 == 0, 2000);
        }
    }
    w32(abar + GHC, r32(abar + GHC) | (1 << 31)); // AHCI enable
    w32(abar + GHC, r32(abar + GHC) & !2); // interrupts off: polled
}

fn setup_port(abar: u64, p: u32, d: &Device, index: usize) -> Result<Disk, String> {
    let port = abar + 0x100 + p as u64 * 0x80;
    let ssts = r32(port + P_SSTS);
    if ssts & 0xf != 3 {
        return Err("no device".into());
    }
    if r32(port + P_SIG) != 0x0000_0101 {
        return Err(format!("not a SATA disk (signature {:#x})", r32(port + P_SIG)));
    }
    // stop the command engine before moving its memory
    let cmd = port + P_CMD;
    w32(cmd, r32(cmd) & !1);
    if !wait(|| r32(cmd) & (1 << 15) == 0, 500) {
        return Err("port did not stop".into());
    }
    w32(cmd, r32(cmd) & !(1 << 4));
    if !wait(|| r32(cmd) & (1 << 14) == 0, 500) {
        return Err("FIS receive did not stop".into());
    }
    let clb = alloc_dma32(1024, 1024).ok_or("oom")?;
    let fb = alloc_dma32(256, 256).ok_or("oom")?;
    let ctba = alloc_dma32(256, 128).ok_or("oom")?;
    let buf = alloc_dma32(BOUNCE as u64, 4096).ok_or("oom")?;
    w32(port + P_CLB, clb as u32);
    w32(port + P_CLB + 4, (clb >> 32) as u32);
    w32(port + P_FB, fb as u32);
    w32(port + P_FB + 4, (fb >> 32) as u32);
    w32(port + P_IE, 0);
    w32(port + P_SERR, 0xffff_ffff);
    w32(port + P_IS, 0xffff_ffff);
    w32(cmd, r32(cmd) | (1 << 4));
    wait(|| r32(port + P_TFD) & 0x88 == 0, 1000); // BSY/DRQ clear
    w32(cmd, r32(cmd) | 1);
    let mut disk = Disk { port, index, port_no: p, model: String::new(), serial: String::new(), sectors: 0, clb, ctba, buf, pci: (d.bus, d.dev, d.func) };
    disk.issue(0xec, 0, 0, false, 512)?; // IDENTIFY DEVICE
    let id: Vec<u16> = (0..256).map(|i| unsafe { read_volatile((buf as *const u16).add(i)) }).collect();
    disk.model = ata_string(&id[27..47]);
    disk.serial = ata_string(&id[10..20]);
    disk.sectors = if id[83] & (1 << 10) != 0 {
        id[100] as u64 | (id[101] as u64) << 16 | (id[102] as u64) << 32 | (id[103] as u64) << 48
    } else {
        id[60] as u64 | (id[61] as u64) << 16
    };
    Ok(disk)
}

pub fn init() {
    let m = crate::hw::machine();
    for d in m.pci.iter().filter(|d| d.class == 0x01 && d.subclass == 0x06 && d.prog_if == 0x01) {
        let abar = d.bars[5] & !0xf;
        if abar == 0 {
            continue;
        }
        d.enable_bus_master();
        take_ownership(abar);
        let pi = r32(abar + PI);
        for p in 0..32 {
            if pi & (1 << p) == 0 {
                continue;
            }
            let idx = DISKS.lock().len();
            match setup_port(abar, p, d, idx) {
                Ok(disk) => {
                    crate::info!("ahci: port {}: {} ({} GB, serial {})", p, disk.model, disk.sectors * 512 / 1_000_000_000, disk.serial);
                    DISKS.lock().push(disk);
                }
                Err(e) if e == "no device" => {}
                Err(e) => crate::info!("ahci: port {}: {}", p, e),
            }
        }
    }
}

/// Stop DMA before handing the machine to another kernel.
pub fn quiesce() {
    for d in DISKS.lock().iter() {
        let cmd = d.port + P_CMD;
        w32(cmd, r32(cmd) & !1);
        wait(|| r32(cmd) & (1 << 15) == 0, 500);
        w32(cmd, r32(cmd) & !(1 << 4));
        wait(|| r32(cmd) & (1 << 14) == 0, 500);
    }
}

pub fn owns(d: &Device) -> bool {
    DISKS.lock().iter().any(|k| k.pci == (d.bus, d.dev, d.func))
}

pub fn describe() -> Vec<String> {
    let g = DISKS.lock();
    if g.is_empty() {
        return alloc::vec![String::from("no SATA disks found (NVMe is not supported yet)")];
    }
    g.iter().map(|d| format!("disk{}  SATA port {}  {}  {:.1} GB  serial {}", d.index, d.port_no, d.model, d.sectors as f64 * 512.0 / 1e9, d.serial)).collect()
}
