//! Identity-mapped page tables with per-region cache policy.
//!
//! * RAM                 -> write-back
//! * the framebuffer     -> write-combining (via PAT entry 1)
//! * everything else     -> uncached (MMIO)

use super::regions::alloc_zeroed;

const P: u64 = 1;
const RW: u64 = 1 << 1;
const PWT: u64 = 1 << 3;
const PCD: u64 = 1 << 4;
const PS: u64 = 1 << 7;
const G: u64 = 1 << 8;

const GIB: u64 = 1 << 30;
const MIB2: u64 = 2 << 20;

pub struct MapPlan<'a> {
    /// Ranges of physical RAM (any type the firmware reports as memory).
    pub ram: &'a [(u64, u64)],
    pub fb: (u64, u64),
    pub map_top: u64,
    pub huge_1g: bool,
}

/// Program PAT so that PAT index 1 (PWT=1, PCD=0) means write-combining.
/// PA0=WB PA1=WC PA2=UC- PA3=UC PA4=WB PA5=WT PA6=UC- PA7=UC
pub const PAT_VALUE: u64 = 0x06 | (0x01 << 8) | (0x07 << 16) | (0x00 << 24) | (0x06 << 32) | (0x04 << 40) | (0x07 << 48) | (0x00 << 56);

pub fn setup_pat() {
    unsafe { crate::arch::msr::write(crate::arch::msr::IA32_PAT, PAT_VALUE) };
}

fn overlaps(ranges: &[(u64, u64)], s: u64, e: u64) -> bool {
    ranges.iter().any(|&(a, b)| a < e && s < b)
}

static PML4: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static HUGE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Identity-map an MMIO range (uncached) if it is not mapped yet. Used for
/// PCI BARs that firmware placed high in the physical address space.
pub fn map_mmio(start: u64, len: u64) {
    use core::sync::atomic::Ordering;
    let pml4 = PML4.load(Ordering::Relaxed) as *mut u64;
    if pml4.is_null() || len == 0 {
        return;
    }
    let mut gib = start & !(GIB - 1);
    let end = start + len;
    while gib < end {
        let l4 = (gib >> 39) as usize & 511;
        let l3 = (gib >> 30) as usize & 511;
        unsafe {
            if *pml4.add(l4) & P == 0 {
                let Some(t) = alloc_zeroed(4096, 4096) else { return };
                *pml4.add(l4) = t | P | RW;
            }
            let pdpt = (*pml4.add(l4) & !0xfff) as *mut u64;
            if *pdpt.add(l3) & P == 0 {
                if HUGE.load(Ordering::Relaxed) {
                    *pdpt.add(l3) = gib | P | RW | PS | PCD | PWT;
                } else {
                    let Some(pd) = alloc_zeroed(4096, 4096) else { return };
                    let pd = pd as *mut u64;
                    for i in 0..512u64 {
                        *pd.add(i as usize) = (gib + i * MIB2) | P | RW | PS | PCD | PWT;
                    }
                    *pdpt.add(l3) = pd as u64 | P | RW;
                }
                core::arch::asm!("invlpg [{}]", in(reg) gib, options(nostack));
            }
        }
        gib += GIB;
    }
}

/// Make [start, start+len) write-combining (2 MiB granularity; the range
/// must lie below the fine-grained limit, e.g. a framebuffer that grew).
pub fn set_wc(start: u64, len: u64) {
    use core::sync::atomic::Ordering;
    let pml4 = PML4.load(Ordering::Relaxed) as *mut u64;
    if pml4.is_null() {
        return;
    }
    let mut a = start & !(MIB2 - 1);
    while a < start + len {
        unsafe {
            let l4 = *pml4.add((a >> 39) as usize & 511);
            if l4 & P != 0 {
                let pdpt = (l4 & !0xfff) as *mut u64;
                let l3 = *pdpt.add((a >> 30) as usize & 511);
                if l3 & P != 0 && l3 & PS == 0 {
                    let pd = (l3 & !0xfff) as *mut u64;
                    let e = pd.add((a >> 21) as usize & 511);
                    *e = (*e & !(PCD | PWT | G)) | PWT;
                }
            }
        }
        a += MIB2;
    }
    unsafe { crate::arch::write_cr3(crate::arch::read_cr3()) };
}

/// Build and activate the identity map. Returns the number of bytes of
/// page-table memory used.
pub fn build(plan: &MapPlan) -> u64 {
    let pml4 = alloc_zeroed(4096, 4096).expect("pml4") as *mut u64;
    let mut used = 4096u64;
    let top = (plan.map_top + GIB - 1) & !(GIB - 1);
    let fine_top = {
        // Use 2 MiB granularity wherever cache policy can differ: all RAM
        // and the low 4 GiB (where most MMIO and the framebuffer live).
        let ram_top = plan.ram.iter().map(|r| r.1).max().unwrap_or(0);
        let t = ram_top.max(4 * GIB).max(plan.fb.1);
        (t + GIB - 1) & !(GIB - 1)
    };
    let mut gib = 0u64;
    while gib < top {
        let l4 = (gib >> 39) as usize & 511;
        let l3 = (gib >> 30) as usize & 511;
        unsafe {
            if *pml4.add(l4) & P == 0 {
                let t = alloc_zeroed(4096, 4096).expect("pdpt");
                used += 4096;
                *pml4.add(l4) = t | P | RW;
            }
            let pdpt = (*pml4.add(l4) & !0xfff) as *mut u64;
            if gib >= fine_top && plan.huge_1g {
                *pdpt.add(l3) = gib | P | RW | PS | PCD | PWT;
            } else {
                let pd = alloc_zeroed(4096, 4096).expect("pd") as *mut u64;
                used += 4096;
                for i in 0..512u64 {
                    let a = gib + i * MIB2;
                    let flags = if overlaps(&[plan.fb], a, a + MIB2) {
                        PWT // PAT index 1 = WC
                    } else if overlaps(plan.ram, a, a + MIB2) {
                        G // write-back, global
                    } else {
                        PCD | PWT // uncached MMIO
                    };
                    *pd.add(i as usize) = a | P | RW | PS | flags;
                }
                *pdpt.add(l3) = pd as u64 | P | RW;
            }
        }
        gib += GIB;
    }
    PML4.store(pml4 as u64, core::sync::atomic::Ordering::Relaxed);
    HUGE.store(plan.huge_1g, core::sync::atomic::Ordering::Relaxed);
    unsafe {
        crate::arch::write_cr3(pml4 as u64);
        // enable global pages
        let cr4 = crate::arch::read_cr4();
        crate::arch::write_cr4(cr4 | (1 << 7));
    }
    used
}
