//! ACPI static tables: just enough to find CPUs, interrupt routing, PCIe
//! ECAM, HPET and the reset register. No AML interpreter.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Default)]
pub struct Iso {
    pub source: u8,
    pub gsi: u32,
    pub flags: u16,
}

#[derive(Clone, Default)]
pub struct Acpi {
    pub oem: String,
    pub revision: u8,
    pub tables: Vec<(String, u64, u32)>,
    pub lapic_ids: Vec<u32>,
    pub ioapics: Vec<(u8, u64, u32)>,
    pub isos: Vec<Iso>,
    pub ecam: Vec<(u64, u16, u8, u8)>,
    pub hpet: Option<u64>,
    pub pm_timer_port: Option<u16>,
    pub reset_reg: Option<(u8, u64, u8)>,
    pub century_reg: u8,
    pub sci_irq: u16,
    pub has_8042: bool,
    pub s5: Option<(u8, u8)>,
    pub pm1a_cnt: Option<u16>,
}

unsafe fn rd<T: Copy>(a: u64) -> T {
    core::ptr::read_unaligned(a as *const T)
}

fn sig(a: u64) -> String {
    let b: [u8; 4] = unsafe { rd(a) };
    b.iter().map(|&c| if c.is_ascii_graphic() { c as char } else { '?' }).collect()
}

pub fn parse(rsdp: u64) -> Option<Acpi> {
    unsafe {
        let s: [u8; 8] = rd(rsdp);
        if &s != b"RSD PTR " {
            return None;
        }
        let mut a = Acpi::default();
        let oem: [u8; 6] = rd(rsdp + 9);
        a.oem = oem.iter().map(|&c| c as char).collect::<String>().trim().into();
        a.revision = rd(rsdp + 15);
        let (root, entry) = if a.revision >= 2 { (rd::<u64>(rsdp + 24), 8) } else { (rd::<u32>(rsdp + 16) as u64, 4) };
        let len: u32 = rd(root + 4);
        let n = (len as u64 - 36) / entry;
        a.has_8042 = true;
        for i in 0..n {
            let t = if entry == 8 { rd::<u64>(root + 36 + i * 8) } else { rd::<u32>(root + 36 + i * 4) as u64 };
            if t == 0 {
                continue;
            }
            let name = sig(t);
            let tlen: u32 = rd(t + 4);
            match name.as_str() {
                "APIC" => parse_madt(&mut a, t, tlen),
                "MCFG" => {
                    let mut p = t + 44;
                    while p + 16 <= t + tlen as u64 {
                        a.ecam.push((rd(p), rd(p + 8), rd(p + 10), rd(p + 11)));
                        p += 16;
                    }
                }
                "HPET" => a.hpet = Some(rd(t + 44)),
                "FACP" => parse_fadt(&mut a, t, tlen),
                _ => {}
            }
            a.tables.push((name, t, tlen));
        }
        Some(a)
    }
}

unsafe fn parse_madt(a: &mut Acpi, t: u64, len: u32) {
    let mut p = t + 44;
    let end = t + len as u64;
    while p + 2 <= end {
        let ty: u8 = rd(p);
        let l: u8 = rd(p + 1);
        if l < 2 {
            break;
        }
        match ty {
            0 => {
                let flags: u32 = rd(p + 4);
                if flags & 3 != 0 {
                    a.lapic_ids.push(rd::<u8>(p + 3) as u32);
                }
            }
            1 => a.ioapics.push((rd(p + 2), rd::<u32>(p + 4) as u64, rd(p + 8))),
            2 => a.isos.push(Iso { source: rd(p + 3), gsi: rd(p + 4), flags: rd(p + 8) }),
            9 => {
                let flags: u32 = rd(p + 8);
                if flags & 3 != 0 {
                    a.lapic_ids.push(rd(p + 4));
                }
            }
            _ => {}
        }
        p += l as u64;
    }
}

unsafe fn parse_fadt(a: &mut Acpi, t: u64, len: u32) {
    a.sci_irq = rd(t + 46);
    let pm1a_cnt: u32 = rd(t + 64);
    if pm1a_cnt != 0 {
        a.pm1a_cnt = Some(pm1a_cnt as u16);
    }
    let pm_tmr: u32 = rd(t + 76);
    if pm_tmr != 0 {
        a.pm_timer_port = Some(pm_tmr as u16);
    }
    a.century_reg = rd(t + 108);
    if len >= 116 {
        let boot_arch: u16 = rd(t + 109);
        a.has_8042 = boot_arch & 2 != 0;
    }
    let flags: u32 = if len >= 116 { rd(t + 112) } else { 0 };
    if len >= 129 && flags & (1 << 10) != 0 {
        let space: u8 = rd(t + 116);
        let addr: u64 = rd(t + 120);
        let val: u8 = rd(t + 128);
        a.reset_reg = Some((space, addr, val));
    }
    // Find \_S5 in the DSDT by pattern (no AML interpreter needed).
    let dsdt = if len >= 148 { rd::<u64>(t + 140) } else { 0 };
    let dsdt = if dsdt != 0 { dsdt } else { rd::<u32>(t + 40) as u64 };
    if dsdt != 0 {
        let dlen: u32 = rd(dsdt + 4);
        let body = core::slice::from_raw_parts(dsdt as *const u8, dlen as usize);
        if let Some(i) = body.windows(4).position(|w| w == b"_S5_") {
            // NameOp _S5_ PackageOp PkgLength NumElements (BytePrefix? value)...
            let mut j = i + 4;
            if body.get(j) == Some(&0x12) {
                j += 1;
                let pkglen_bytes = (body[j] >> 6) as usize + 1;
                j += pkglen_bytes + 1;
                let mut take = || -> u8 {
                    if body[j] == 0x0a {
                        j += 1;
                    }
                    let v = body[j];
                    j += 1;
                    v
                };
                let a5 = take();
                let b5 = take();
                a.s5 = Some((a5, b5));
            }
        }
    }
}

impl Acpi {
    pub fn irq_to_gsi(&self, irq: u8) -> (u32, bool, bool) {
        for i in &self.isos {
            if i.source == irq {
                let polarity = i.flags & 3;
                let trigger = (i.flags >> 2) & 3;
                return (i.gsi, trigger == 3, polarity == 3);
            }
        }
        (irq as u32, false, false)
    }
}
