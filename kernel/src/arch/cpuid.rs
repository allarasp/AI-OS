//! CPU identification: everything the self-model needs to know about the CPU.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, Default)]
pub struct Regs {
    pub eax: u32,
    pub ebx: u32,
    pub ecx: u32,
    pub edx: u32,
}

pub fn cpuid(leaf: u32, sub: u32) -> Regs {
    let r = unsafe { core::arch::x86_64::__cpuid_count(leaf, sub) };
    Regs { eax: r.eax, ebx: r.ebx, ecx: r.ecx, edx: r.edx }
}

#[derive(Clone, Default)]
pub struct CacheInfo {
    pub level: u8,
    pub kind: &'static str,
    pub size_kb: u32,
    pub ways: u32,
    pub line: u32,
    pub shared_by: u32,
}

#[derive(Clone, Default)]
pub struct CpuInfo {
    pub vendor: String,
    pub brand: String,
    pub family: u32,
    pub model: u32,
    pub stepping: u32,
    pub logical_per_pkg: u32,
    pub base_mhz: u32,
    pub max_mhz: u32,
    pub bus_mhz: u32,
    pub tsc_hz_cpuid: u64,
    pub features: Vec<&'static str>,
    pub caches: Vec<CacheInfo>,
    pub hypervisor: Option<String>,
    pub has: Features,
}

#[derive(Clone, Copy, Default)]
pub struct Features {
    pub sse42: bool,
    pub avx: bool,
    pub avx2: bool,
    pub avx512f: bool,
    pub aes: bool,
    pub rdrand: bool,
    pub rdseed: bool,
    pub x2apic: bool,
    pub tsc_deadline: bool,
    pub invariant_tsc: bool,
    pub pdpe1gb: bool,
    pub mwait: bool,
    pub hwp: bool,
    pub hwp_epp: bool,
    pub turbo: bool,
    pub dts: bool,
    pub pat: bool,
    pub erms: bool,
    pub fsrm: bool,
    pub hypervisor: bool,
}

fn regs_str(out: &mut String, regs: &[u32]) {
    for r in regs {
        for b in r.to_le_bytes() {
            if b != 0 {
                out.push(b as char);
            }
        }
    }
}

pub fn detect() -> CpuInfo {
    let mut c = CpuInfo::default();
    let l0 = cpuid(0, 0);
    let max = l0.eax;
    regs_str(&mut c.vendor, &[l0.ebx, l0.edx, l0.ecx]);

    let l1 = cpuid(1, 0);
    let base_family = (l1.eax >> 8) & 0xf;
    let base_model = (l1.eax >> 4) & 0xf;
    c.family = if base_family == 0xf { base_family + ((l1.eax >> 20) & 0xff) } else { base_family };
    c.model = if base_family == 6 || base_family == 0xf { base_model | (((l1.eax >> 16) & 0xf) << 4) } else { base_model };
    c.stepping = l1.eax & 0xf;
    c.logical_per_pkg = (l1.ebx >> 16) & 0xff;

    let f = &mut c.has;
    f.sse42 = l1.ecx & (1 << 20) != 0;
    f.aes = l1.ecx & (1 << 25) != 0;
    f.avx = l1.ecx & (1 << 28) != 0;
    f.rdrand = l1.ecx & (1 << 30) != 0;
    f.x2apic = l1.ecx & (1 << 21) != 0;
    f.tsc_deadline = l1.ecx & (1 << 24) != 0;
    f.mwait = l1.ecx & (1 << 3) != 0;
    f.hypervisor = l1.ecx & (1 << 31) != 0;
    f.pat = l1.edx & (1 << 16) != 0;
    if max >= 6 {
        let l6 = cpuid(6, 0);
        f.dts = l6.eax & 1 != 0;
        f.turbo = l6.eax & (1 << 1) != 0;
        f.hwp = l6.eax & (1 << 7) != 0;
        f.hwp_epp = l6.eax & (1 << 10) != 0;
    }
    if max >= 7 {
        let l7 = cpuid(7, 0);
        f.avx2 = l7.ebx & (1 << 5) != 0;
        f.erms = l7.ebx & (1 << 9) != 0;
        f.avx512f = l7.ebx & (1 << 16) != 0;
        f.rdseed = l7.ebx & (1 << 18) != 0;
        f.fsrm = l7.edx & (1 << 4) != 0;
    }
    let ext = cpuid(0x8000_0000, 0).eax;
    if ext >= 0x8000_0001 {
        f.pdpe1gb = cpuid(0x8000_0001, 0).edx & (1 << 26) != 0;
    }
    if ext >= 0x8000_0007 {
        f.invariant_tsc = cpuid(0x8000_0007, 0).edx & (1 << 8) != 0;
    }
    if ext >= 0x8000_0004 {
        let mut b = String::new();
        for leaf in 0x8000_0002..=0x8000_0004u32 {
            let r = cpuid(leaf, 0);
            regs_str(&mut b, &[r.eax, r.ebx, r.ecx, r.edx]);
        }
        c.brand = String::from(b.trim());
    }
    if f.hypervisor {
        let h = cpuid(0x4000_0000, 0);
        let mut s = String::new();
        regs_str(&mut s, &[h.ebx, h.ecx, h.edx]);
        c.hypervisor = Some(s);
    }
    if max >= 0x15 {
        let t = cpuid(0x15, 0);
        if t.eax != 0 && t.ebx != 0 && t.ecx != 0 {
            c.tsc_hz_cpuid = t.ecx as u64 * t.ebx as u64 / t.eax as u64;
        }
    }
    if max >= 0x16 {
        let p = cpuid(0x16, 0);
        c.base_mhz = p.eax & 0xffff;
        c.max_mhz = p.ebx & 0xffff;
        c.bus_mhz = p.ecx & 0xffff;
        if c.tsc_hz_cpuid == 0 && c.base_mhz != 0 {
            c.tsc_hz_cpuid = c.base_mhz as u64 * 1_000_000;
        }
    }
    if max >= 4 && c.vendor == "GenuineIntel" {
        for i in 0..8 {
            let r = cpuid(4, i);
            let ty = r.eax & 0x1f;
            if ty == 0 {
                break;
            }
            let ways = ((r.ebx >> 22) & 0x3ff) + 1;
            let parts = ((r.ebx >> 12) & 0x3ff) + 1;
            let line = (r.ebx & 0xfff) + 1;
            let sets = r.ecx + 1;
            c.caches.push(CacheInfo {
                level: ((r.eax >> 5) & 7) as u8,
                kind: match ty {
                    1 => "data",
                    2 => "instruction",
                    _ => "unified",
                },
                size_kb: ways * parts * line * sets / 1024,
                ways,
                line,
                shared_by: ((r.eax >> 14) & 0xfff) + 1,
            });
        }
    }
    let f = c.has;
    let list: [(bool, &'static str); 18] = [
        (f.sse42, "sse4.2"),
        (f.avx, "avx"),
        (f.avx2, "avx2"),
        (f.avx512f, "avx512f"),
        (f.aes, "aes-ni"),
        (f.rdrand, "rdrand"),
        (f.rdseed, "rdseed"),
        (f.x2apic, "x2apic"),
        (f.tsc_deadline, "tsc-deadline"),
        (f.invariant_tsc, "invariant-tsc"),
        (f.pdpe1gb, "1g-pages"),
        (f.mwait, "mwait"),
        (f.hwp, "hwp"),
        (f.hwp_epp, "hwp-epp"),
        (f.turbo, "turbo"),
        (f.dts, "thermal-sensor"),
        (f.erms, "erms"),
        (f.fsrm, "fsrm"),
    ];
    for (on, name) in list {
        if on {
            c.features.push(name);
        }
    }
    c
}

/// Current CPU's initial APIC id.
pub fn apic_id() -> u32 {
    cpuid(1, 0).ebx >> 24
}
