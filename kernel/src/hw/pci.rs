//! PCI / PCIe enumeration (ECAM when available, legacy CF8/CFC otherwise).

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

static ECAM: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Default)]
pub struct Device {
    pub bus: u8,
    pub dev: u8,
    pub func: u8,
    pub vendor: u16,
    pub device: u16,
    pub class: u8,
    pub subclass: u8,
    pub prog_if: u8,
    pub revision: u8,
    pub irq_line: u8,
    pub bars: [u64; 6],
}

pub fn set_ecam(base: u64) {
    ECAM.store(base, Ordering::Relaxed);
}

pub fn read32(bus: u8, dev: u8, func: u8, off: u16) -> u32 {
    let ecam = ECAM.load(Ordering::Relaxed);
    if ecam != 0 {
        let a = ecam + ((bus as u64) << 20) + ((dev as u64) << 15) + ((func as u64) << 12) + (off as u64 & 0xffc);
        unsafe { core::ptr::read_volatile(a as *const u32) }
    } else {
        let a = 0x8000_0000u32 | (bus as u32) << 16 | (dev as u32) << 11 | (func as u32) << 8 | (off as u32 & 0xfc);
        unsafe {
            crate::arch::outl(0xcf8, a);
            crate::arch::inl(0xcfc)
        }
    }
}

pub fn write32(bus: u8, dev: u8, func: u8, off: u16, v: u32) {
    let ecam = ECAM.load(Ordering::Relaxed);
    if ecam != 0 {
        let a = ecam + ((bus as u64) << 20) + ((dev as u64) << 15) + ((func as u64) << 12) + (off as u64 & 0xffc);
        unsafe { core::ptr::write_volatile(a as *mut u32, v) }
    } else {
        let a = 0x8000_0000u32 | (bus as u32) << 16 | (dev as u32) << 11 | (func as u32) << 8 | (off as u32 & 0xfc);
        unsafe {
            crate::arch::outl(0xcf8, a);
            crate::arch::outl(0xcfc, v)
        }
    }
}

impl Device {
    pub fn read(&self, off: u16) -> u32 {
        read32(self.bus, self.dev, self.func, off)
    }
    pub fn write(&self, off: u16, v: u32) {
        write32(self.bus, self.dev, self.func, off, v)
    }
    /// Enable memory space decoding and bus mastering (DMA).
    pub fn enable_bus_master(&self) {
        let cmd = self.read(4);
        self.write(4, cmd | 0x6);
    }
    pub fn capabilities(&self) -> Vec<(u8, u16)> {
        let mut v = Vec::new();
        if self.read(4) >> 16 & 0x10 == 0 {
            return v;
        }
        let mut p = (self.read(0x34) & 0xfc) as u16;
        let mut guard = 0;
        while p != 0 && guard < 48 {
            let h = self.read(p);
            v.push((h as u8, p));
            p = ((h >> 8) & 0xfc) as u16;
            guard += 1;
        }
        v
    }
    pub fn class_name(&self) -> &'static str {
        class_name(self.class, self.subclass, self.prog_if)
    }
    pub fn name(&self) -> &'static str {
        device_name(self.vendor, self.device).unwrap_or(self.class_name())
    }
}

fn probe(bus: u8, dev: u8, func: u8) -> Option<Device> {
    let id = read32(bus, dev, func, 0);
    if id & 0xffff == 0xffff {
        return None;
    }
    let cls = read32(bus, dev, func, 8);
    let hdr = (read32(bus, dev, func, 0x0c) >> 16) as u8 & 0x7f;
    let mut d = Device {
        bus,
        dev,
        func,
        vendor: id as u16,
        device: (id >> 16) as u16,
        class: (cls >> 24) as u8,
        subclass: (cls >> 16) as u8,
        prog_if: (cls >> 8) as u8,
        revision: cls as u8,
        irq_line: read32(bus, dev, func, 0x3c) as u8,
        bars: [0; 6],
    };
    if hdr == 0 {
        let mut i = 0;
        while i < 6 {
            let b = read32(bus, dev, func, 0x10 + i as u16 * 4);
            if b & 1 == 1 {
                d.bars[i] = (b & !0x3) as u64 | 1; // I/O bar, tagged with bit 0
            } else {
                let is64 = (b >> 1) & 3 == 2;
                let mut addr = (b & !0xf) as u64;
                if is64 && i + 1 < 6 {
                    addr |= (read32(bus, dev, func, 0x10 + (i as u16 + 1) * 4) as u64) << 32;
                    d.bars[i] = addr;
                    i += 1;
                } else {
                    d.bars[i] = addr;
                }
            }
            i += 1;
        }
    }
    Some(d)
}

/// Size of a memory BAR (by the standard write-ones probe), in bytes.
fn bar_size(bus: u8, dev: u8, func: u8, i: usize) -> u64 {
    let off = 0x10 + i as u16 * 4;
    let orig = read32(bus, dev, func, off);
    if orig & 1 == 1 {
        return 0;
    }
    let cmd = read32(bus, dev, func, 4);
    write32(bus, dev, func, 4, cmd & !0x3); // decode off while probing
    write32(bus, dev, func, off, 0xffff_ffff);
    let lo = read32(bus, dev, func, off) & !0xf;
    write32(bus, dev, func, off, orig);
    let mut mask = lo as u64 | 0xffff_ffff_0000_0000;
    if (orig >> 1) & 3 == 2 && i < 5 {
        let orig_hi = read32(bus, dev, func, off + 4);
        write32(bus, dev, func, off + 4, 0xffff_ffff);
        let hi = read32(bus, dev, func, off + 4);
        write32(bus, dev, func, off + 4, orig_hi);
        mask = ((hi as u64) << 32) | lo as u64;
    }
    write32(bus, dev, func, 4, cmd);
    if mask == 0 || lo == 0 && mask >> 32 == 0 {
        return 0;
    }
    (!mask).wrapping_add(1)
}

/// Make every memory BAR reachable through the identity map.
pub fn map_bars(devs: &[Device]) {
    for d in devs {
        for i in 0..6 {
            let b = d.bars[i];
            if b == 0 || b & 1 == 1 {
                continue;
            }
            let size = bar_size(d.bus, d.dev, d.func, i).max(4096);
            crate::mm::paging::map_mmio(b, size);
        }
    }
}

pub fn scan(max_bus: u8) -> Vec<Device> {
    let mut v = Vec::new();
    for bus in 0..=max_bus {
        for dev in 0..32 {
            let Some(d) = probe(bus, dev, 0) else { continue };
            let multi = (read32(bus, dev, 0, 0x0c) >> 16) & 0x80 != 0;
            v.push(d);
            if multi {
                for f in 1..8 {
                    if let Some(d) = probe(bus, dev, f) {
                        v.push(d);
                    }
                }
            }
        }
    }
    v
}

pub fn class_name(c: u8, s: u8, p: u8) -> &'static str {
    match (c, s, p) {
        (0x01, 0x01, _) => "IDE controller",
        (0x01, 0x06, _) => "SATA controller (AHCI)",
        (0x01, 0x08, 0x02) => "NVMe SSD controller",
        (0x01, 0x08, _) => "NVM controller",
        (0x01, _, _) => "storage controller",
        (0x02, 0x00, _) => "Ethernet controller",
        (0x02, 0x80, _) => "network controller",
        (0x02, _, _) => "network controller",
        (0x03, 0x00, _) => "VGA display controller",
        (0x03, _, _) => "display controller",
        (0x04, 0x01, _) | (0x04, 0x03, _) => "audio controller",
        (0x04, _, _) => "multimedia controller",
        (0x05, _, _) => "memory controller",
        (0x06, 0x00, _) => "host bridge",
        (0x06, 0x01, _) => "ISA/LPC bridge",
        (0x06, 0x04, _) => "PCI bridge",
        (0x06, _, _) => "bridge",
        (0x07, 0x00, _) => "serial controller",
        (0x07, _, _) => "communication controller",
        (0x08, _, _) => "system peripheral",
        (0x0c, 0x03, 0x30) => "USB 3 controller (xHCI)",
        (0x0c, 0x03, 0x20) => "USB 2 controller (EHCI)",
        (0x0c, 0x03, _) => "USB controller",
        (0x0c, 0x05, _) => "SMBus controller",
        (0x0c, _, _) => "serial bus controller",
        (0x10, _, _) => "encryption controller",
        (0x11, _, _) => "signal processing controller",
        _ => "device",
    }
}

/// Names for the devices we expect on an HP EliteDesk 800 G3 Mini (Kaby Lake
/// + 200-series PCH) and in the QEMU test machine.
pub fn device_name(v: u16, d: u16) -> Option<&'static str> {
    Some(match (v, d) {
        (0x8086, 0x1912) => "Intel HD Graphics 530",
        (0x8086, 0x191f) => "Intel Skylake host bridge",
        (0x8086, 0xa12f) => "Intel 100-series xHCI USB 3.0",
        (0x8086, 0xa102) => "Intel 100-series SATA AHCI",
        (0x8086, 0xa170) => "Intel 100-series HD Audio",
        (0x8086, 0xa13a) => "Intel 100-series ME interface",
        (0x8086, 0xa121) => "Intel 100-series PMC",
        (0x8086, 0xa123) => "Intel 100-series SMBus",
        (0x8086, 0xa146) => "Intel Q170 LPC",
        (0x8086, 0x24fb) => "Intel Dual Band Wireless-AC 3168",
        (0x8086, 0x5912) => "Intel HD Graphics 630",
        (0x8086, 0x591f) => "Intel Kaby Lake host bridge",
        (0x8086, 0x5904) | (0x8086, 0x5910) | (0x8086, 0x590c) => "Intel Kaby Lake host bridge",
        (0x8086, 0xa2af) => "Intel 200-series xHCI USB 3.0",
        (0x8086, 0xa2ba) | (0x8086, 0xa2bb) => "Intel 200-series ME interface",
        (0x8086, 0xa282) => "Intel 200-series SATA AHCI",
        (0x8086, 0xa2a1) => "Intel 200-series PMC",
        (0x8086, 0xa2a3) => "Intel 200-series SMBus",
        (0x8086, 0xa2f0) => "Intel 200-series HD Audio",
        (0x8086, 0xa2c6) | (0x8086, 0xa2c5) | (0x8086, 0xa2c8) | (0x8086, 0xa2c4) => "Intel 200-series LPC",
        (0x8086, 0x15b7) | (0x8086, 0x15d7) | (0x8086, 0x15e3) | (0x8086, 0x15b8) => "Intel I219-LM Gigabit Ethernet",
        (0x8086, 0x10d3) => "Intel 82574L Gigabit Ethernet (e1000e)",
        (0x8086, 0x100e) => "Intel 82540EM Gigabit Ethernet (e1000)",
        (0x8086, 0x29c0) => "QEMU Q35 host bridge",
        (0x8086, 0x2918) => "Intel ICH9 LPC bridge",
        (0x8086, 0x2922) => "Intel ICH9 AHCI",
        (0x8086, 0x2930) => "Intel ICH9 SMBus",
        (0x1b36, 0x000d) => "QEMU xHCI USB controller",
        (0x1b36, 0x0010) => "QEMU NVMe controller",
        (0x1234, 0x1111) => "QEMU standard VGA",
        (0x1af4, 0x1000) => "virtio network",
        (0x1af4, 0x1001) => "virtio block",
        (0x144d, _) => "Samsung NVMe SSD",
        (0x10ec, 0xc821) | (0x10ec, 0xb822) => "Realtek Wi-Fi (M.2 option)",
        (0x8086, 0x24fd) => "Intel Wireless 8265",
        _ => return None,
    })
}
