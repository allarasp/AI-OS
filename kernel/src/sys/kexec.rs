//! Hot deploy: boot a new AI-OS image straight from RAM, without the
//! firmware and without touching the disk.
//!
//! The running kernel loads the new PE image (sections + base relocations)
//! into a fresh region, writes a `Handoff` that carries everything the
//! firmware phase would normally collect (framebuffer, ACPI/SMBIOS, runtime
//! services, the original memory map with the new region marked reserved,
//! the config file), stops every DMA engine and the other cores, switches
//! to page tables inside the reserved region, and calls the new image's
//! `efi_main` with the handoff in place of the image handle.
//!
//! A deploy that crashes reboots into the image on disk: an automatic
//! rollback.

use crate::uefi::{memtype, MemoryDescriptor};
use alloc::string::String;
use alloc::vec::Vec;

pub const MAGIC: u64 = u64::from_le_bytes(*b"AIOSKEX1");

/// Stable layout: old kernels hand this to newer ones. Only append fields.
#[repr(C)]
pub struct Handoff {
    pub magic: u64,
    pub size: u64,
    pub fb_base: u64,
    pub fb_size: u64,
    pub fb_width: u32,
    pub fb_height: u32,
    pub fb_stride: u32,
    pub fb_rgb: u32,
    pub rsdp: u64,
    pub smbios3: u64,
    pub smbios: u64,
    pub vendor: [u8; 64],
    pub vendor_len: u64,
    pub fw_rev: u64,
    pub runtime: u64,
    pub map_ptr: u64,
    pub map_len: u64,
    pub desc_size: u64,
    pub config_ptr: u64,
    pub config_len: u64,
    pub image_base: u64,
    pub image_size: u64,
    pub region_base: u64,
    pub region_size: u64,
    pub tsc_start: u64,
    pub generation: u64,
}

struct Pe {
    entry: u32,
    image_base: u64,
    size_of_image: u32,
    size_of_headers: u32,
    sections: Vec<(u32, u32, u32, u32)>, // (va, vsize, raw_off, raw_size)
    reloc: (u32, u32),
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

fn parse(b: &[u8]) -> Result<Pe, &'static str> {
    if b.get(0..2) != Some(b"MZ") {
        return Err("not a PE image (no MZ header)");
    }
    let pe = u32_at(b, 0x3c).ok_or("truncated")? as usize;
    if b.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err("not a PE image (no PE signature)");
    }
    if u16_at(b, pe + 4) != Some(0x8664) {
        return Err("not an x86-64 image");
    }
    let nsec = u16_at(b, pe + 6).ok_or("truncated")? as usize;
    let opt_size = u16_at(b, pe + 20).ok_or("truncated")? as usize;
    let opt = pe + 24;
    if u16_at(b, opt) != Some(0x20b) {
        return Err("not a PE32+ image");
    }
    if u16_at(b, opt + 68) != Some(10) {
        return Err("not an EFI application");
    }
    let ndirs = u32_at(b, opt + 108).ok_or("truncated")?;
    let reloc = if ndirs > 5 { (u32_at(b, opt + 112 + 40).ok_or("truncated")?, u32_at(b, opt + 116 + 40).ok_or("truncated")?) } else { (0, 0) };
    let mut sections = Vec::new();
    let sh = opt + opt_size;
    for i in 0..nsec {
        let s = sh + i * 40;
        sections.push((u32_at(b, s + 12).ok_or("truncated")?, u32_at(b, s + 8).ok_or("truncated")?, u32_at(b, s + 20).ok_or("truncated")?, u32_at(b, s + 16).ok_or("truncated")?));
    }
    let p = Pe {
        entry: u32_at(b, opt + 16).ok_or("truncated")?,
        image_base: u64_at(b, opt + 24).ok_or("truncated")?,
        size_of_image: u32_at(b, opt + 56).ok_or("truncated")?,
        size_of_headers: u32_at(b, opt + 60).ok_or("truncated")?,
        sections,
        reloc,
    };
    if p.size_of_image == 0 || p.size_of_image > 64 << 20 || p.entry >= p.size_of_image {
        return Err("implausible image size");
    }
    Ok(p)
}

/// Check an image without booting it.
pub fn validate(b: &[u8]) -> Result<String, &'static str> {
    let p = parse(b)?;
    if p.reloc.1 == 0 {
        return Err("image has no relocations");
    }
    Ok(alloc::format!("PE32+ EFI image, {} KB in memory, {} sections", p.size_of_image / 1024, p.sections.len()))
}

/// Split descriptors so that [start, end) gets type `ty`.
fn retype(map: &mut Vec<MemoryDescriptor>, start: u64, end: u64, ty: u32) {
    let mut out = Vec::with_capacity(map.len() + 4);
    for d in map.iter() {
        let (ds, de) = (d.phys, d.phys + d.pages * 4096);
        if de <= start || ds >= end {
            out.push(*d);
            continue;
        }
        let mut piece = |a: u64, b: u64, t: u32| {
            if b > a {
                let mut n = *d;
                n.phys = a;
                n.pages = (b - a) / 4096;
                n.ty = t;
                out.push(n);
            }
        };
        piece(ds, start.max(ds), d.ty);
        piece(start.max(ds), end.min(de), ty);
        piece(end.min(de), de, d.ty);
    }
    *map = out;
}

const PT_PAGES: u64 = 2 + 64; // PML4 + PDPT + 64 PDs: 0..64 GiB in 2 MiB pages

/// Boot `image`. Returns only on validation/allocation failure.
pub fn boot(image: &[u8]) -> Result<core::convert::Infallible, &'static str> {
    let pe = parse(image)?;
    if pe.reloc.1 == 0 {
        return Err("image has no relocations");
    }
    let b = unsafe { &*(&raw const crate::BOOT) };
    let mut map: Vec<MemoryDescriptor> = crate::memory_map().collect();
    let orig: &[u8] = unsafe { core::slice::from_raw_parts(&raw const crate::CONFIG_FILE as *const u8, b.config_len) };
    // carry the DHCP lease over so the new kernel is reachable at once
    let mut cfg = String::new();
    for l in String::from_utf8_lossy(orig).lines() {
        if !l.trim_start().starts_with("net_lease=") {
            cfg.push_str(l);
            cfg.push('\n');
        }
    }
    if let Some(l) = crate::net::lease_string() {
        cfg.push_str("net_lease=");
        cfg.push_str(&l);
        cfg.push('\n');
    }
    let config: &[u8] = cfg.as_bytes();

    let img_bytes = ((pe.size_of_image as u64) + 0xfff) & !0xfff;
    let map_bytes = (((map.len() + 8) * b.desc_size) as u64 + 0xfff) & !0xfff;
    let total = img_bytes + PT_PAGES * 4096 + 4096 + map_bytes + 4096;
    let region = crate::mm::regions::PHYS.lock().alloc(total, 2 << 20, u64::MAX).ok_or("not enough contiguous memory")?;
    unsafe { core::ptr::write_bytes(region as *mut u8, 0, total as usize) };
    let load = region;
    let pt = region + img_bytes;
    let handoff = pt + PT_PAGES * 4096;
    let map_at = handoff + 4096;
    let cfg_at = map_at + map_bytes;

    // --- load sections and relocate
    unsafe {
        let hdr = (pe.size_of_headers as usize).min(image.len());
        core::ptr::copy_nonoverlapping(image.as_ptr(), load as *mut u8, hdr);
        for &(va, vsize, off, raw) in &pe.sections {
            let n = if vsize == 0 { raw } else { raw.min(vsize) } as usize;
            if (va as u64 + n as u64) > img_bytes || off as usize + n > image.len() {
                return Err("section outside the image");
            }
            core::ptr::copy_nonoverlapping(image.as_ptr().add(off as usize), (load + va as u64) as *mut u8, n);
        }
        let delta = load.wrapping_sub(pe.image_base);
        let (mut at, end) = (pe.reloc.0 as u64, (pe.reloc.0 + pe.reloc.1) as u64);
        while at + 8 <= end {
            let page = *((load + at) as *const u32) as u64;
            let size = *((load + at + 4) as *const u32) as u64;
            if size < 8 {
                break;
            }
            let mut e = at + 8;
            while e < at + size {
                let ent = *((load + e) as *const u16);
                let (ty, off) = (ent >> 12, (ent & 0xfff) as u64);
                match ty {
                    0 => {}
                    10 => {
                        let p = (load + page + off) as *mut u64;
                        p.write_unaligned(p.read_unaligned().wrapping_add(delta));
                    }
                    3 => {
                        let p = (load + page + off) as *mut u32;
                        p.write_unaligned(p.read_unaligned().wrapping_add(delta as u32));
                    }
                    _ => return Err("unsupported relocation type"),
                }
                e += 2;
            }
            at += size;
        }
    }

    // --- memory map for the new kernel: our region reserved; the region
    // we run from now becomes boot-services memory (reclaimed once the new
    // kernel has its own stack and page tables)
    let (old_base, old_size) = if b.region.1 != 0 { b.region } else { b.image };
    if old_size != 0 {
        retype(&mut map, old_base & !0xfff, (old_base + old_size + 0xfff) & !0xfff, memtype::BOOT_DATA);
    }
    retype(&mut map, region, region + total, memtype::LOADER_DATA);
    if map.len() * b.desc_size > map_bytes as usize {
        return Err("memory map too large");
    }
    unsafe {
        for (i, d) in map.iter().enumerate() {
            core::ptr::write_unaligned((map_at as usize + i * b.desc_size) as *mut MemoryDescriptor, *d);
        }
        core::ptr::copy_nonoverlapping(config.as_ptr(), cfg_at as *mut u8, config.len().min(4096));
        let h = &mut *(handoff as *mut Handoff);
        *h = Handoff {
            magic: MAGIC,
            size: core::mem::size_of::<Handoff>() as u64,
            fb_base: b.fb.base,
            fb_size: b.fb.size,
            fb_width: b.fb.width,
            fb_height: b.fb.height,
            fb_stride: b.fb.stride,
            fb_rgb: b.fb.rgb as u32,
            rsdp: b.rsdp.unwrap_or(0),
            smbios3: b.smbios3.unwrap_or(0),
            smbios: b.smbios.unwrap_or(0),
            vendor: b.vendor,
            vendor_len: b.vendor_len as u64,
            fw_rev: b.fw_rev as u64,
            runtime: b.runtime as u64,
            map_ptr: map_at,
            map_len: (map.len() * b.desc_size) as u64,
            desc_size: b.desc_size as u64,
            config_ptr: cfg_at,
            config_len: config.len().min(4096) as u64,
            image_base: load,
            image_size: pe.size_of_image as u64,
            region_base: region,
            region_size: total,
            tsc_start: 0,
            generation: b.generation as u64 + 1,
        };
        // identity map 0..64 GiB, 2 MiB pages, write-back
        let pml4 = pt as *mut u64;
        let pdpt = (pt + 4096) as *mut u64;
        *pml4 = (pt + 4096) | 3;
        for i in 0..64u64 {
            let pd = pt + 8192 + i * 4096;
            *pdpt.add(i as usize) = pd | 3;
            for j in 0..512u64 {
                *((pd + j * 8) as *mut u64) = (i << 30) | (j << 21) | 0x83;
            }
        }
    }

    crate::info!("kexec: generation {} at {:#x} ({} KB), handing over", b.generation + 1, load, total / 1024);
    // --- stop the world: DMA engines, other cores, interrupts
    crate::arch::interrupts_disable();
    crate::drivers::xhci::quiesce();
    crate::drivers::ahci::quiesce();
    crate::net::wlan::stop();
    crate::drivers::iwl::quiesce();
    crate::net::quiesce();
    for d in &crate::hw::machine().pci {
        let cmd = d.read(0x04);
        d.write(0x04, cmd & !0x4); // bus master off
    }
    crate::arch::apic::stop();
    if let Some(a) = &crate::hw::machine().acpi {
        let me = crate::arch::apic::id();
        for &id in a.lapic_ids.iter().filter(|&&id| id != me) {
            crate::arch::apic::send_ipi(id, 0x4500); // INIT: park in wait-for-SIPI
        }
        for io in &a.ioapics {
            crate::arch::apic::IoApic { base: io.1, gsi_base: io.2 }.mask_all();
        }
    }
    crate::time::spin_us(10_000);
    unsafe {
        (*(handoff as *mut Handoff)).tsc_start = crate::arch::rdtsc();
        let entry = load + pe.entry as u64;
        core::arch::asm!(
            // flush global TLB entries by toggling CR4.PGE, switch tables
            "mov rax, cr4",
            "mov rcx, rax",
            "and rcx, ~0x80",
            "mov cr4, rcx",
            "mov cr3, r8",
            "mov cr4, rax",
            // efi_main(handle = handoff, system_table = null), Win64 ABI
            "and rsp, ~0xf",
            "sub rsp, 32",
            "mov rcx, r9",
            "xor edx, edx",
            "call r10",
            "ud2",
            in("r8") pt,
            in("r9") handoff,
            in("r10") entry,
            options(noreturn)
        );
    }
}
