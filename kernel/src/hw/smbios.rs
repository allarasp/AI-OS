//! SMBIOS: who made this machine, which BIOS, which DIMMs.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Default)]
pub struct Dimm {
    pub locator: String,
    pub size_mb: u32,
    pub speed_mts: u16,
    pub configured_mts: u16,
    pub manufacturer: String,
    pub part: String,
}

#[derive(Clone, Default)]
pub struct Smbios {
    pub bios_vendor: String,
    pub bios_version: String,
    pub bios_date: String,
    pub manufacturer: String,
    pub product: String,
    pub serial_present: bool,
    pub cpu_socket: String,
    pub cpu_max_mhz: u16,
    pub cpu_cur_mhz: u16,
    pub dimms: Vec<Dimm>,
}

unsafe fn rd<T: Copy>(a: u64) -> T {
    core::ptr::read_unaligned(a as *const T)
}

unsafe fn strings(p: u64, len: u8) -> (Vec<String>, u64) {
    let mut s = p + len as u64;
    let mut out = Vec::new();
    if rd::<u8>(s) == 0 && rd::<u8>(s + 1) == 0 {
        return (out, s + 2); // no strings: just the double NUL
    }
    loop {
        let start = s;
        while rd::<u8>(s) != 0 {
            s += 1;
        }
        let bytes = core::slice::from_raw_parts(start as *const u8, (s - start) as usize);
        out.push(bytes.iter().map(|&c| if c.is_ascii() && c >= 0x20 { c as char } else { '?' }).collect());
        s += 1;
        if rd::<u8>(s) == 0 {
            s += 1;
            break;
        }
    }
    (out, s)
}

fn pick(v: &[String], i: u8) -> String {
    if i == 0 {
        return String::new();
    }
    v.get(i as usize - 1).map(|s| String::from(s.trim())).unwrap_or_default()
}

/// `v3` is the SMBIOS 3 entry point (64-bit), `v2` the legacy one.
pub fn parse(v3: Option<u64>, v2: Option<u64>) -> Option<Smbios> {
    unsafe {
        let (table, len) = if let Some(e) = v3 {
            (rd::<u64>(e + 0x10), rd::<u32>(e + 0x0c) as u64)
        } else if let Some(e) = v2 {
            (rd::<u32>(e + 0x18) as u64, rd::<u16>(e + 0x16) as u64)
        } else {
            return None;
        };
        let mut s = Smbios::default();
        let mut p = table;
        let end = table + len;
        while p + 4 <= end {
            let ty: u8 = rd(p);
            let l: u8 = rd(p + 1);
            if l < 4 {
                break;
            }
            let (strs, next) = strings(p, l);
            match ty {
                0 => {
                    s.bios_vendor = pick(&strs, rd(p + 4));
                    s.bios_version = pick(&strs, rd(p + 5));
                    s.bios_date = pick(&strs, rd(p + 8));
                }
                1 => {
                    s.manufacturer = pick(&strs, rd(p + 4));
                    s.product = pick(&strs, rd(p + 5));
                    s.serial_present = rd::<u8>(p + 7) != 0;
                }
                4 => {
                    s.cpu_socket = pick(&strs, rd(p + 4));
                    s.cpu_max_mhz = rd(p + 0x14);
                    s.cpu_cur_mhz = rd(p + 0x16);
                }
                17 if l >= 0x1b => {
                    let size: u16 = rd(p + 0x0c);
                    let mut mb = if size == 0x7fff && l >= 0x20 {
                        rd::<u32>(p + 0x1c)
                    } else if size & 0x8000 != 0 {
                        (size & 0x7fff) as u32 / 1024
                    } else {
                        size as u32
                    };
                    if size == 0xffff {
                        mb = 0;
                    }
                    if mb > 0 {
                        s.dimms.push(Dimm {
                            locator: pick(&strs, rd(p + 0x10)),
                            size_mb: mb,
                            speed_mts: rd(p + 0x15),
                            configured_mts: if l >= 0x22 { rd(p + 0x20) } else { 0 },
                            manufacturer: pick(&strs, rd(p + 0x17)),
                            part: pick(&strs, rd(p + 0x1a)),
                        });
                    }
                }
                127 => break,
                _ => {}
            }
            p = next;
        }
        Some(s)
    }
}
