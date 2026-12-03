//! Intel integrated graphics (Gen9: Skylake / Kaby Lake) display engine:
//! read-only inspection for now (`gpu` command), the basis of a native
//! modesetting driver.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

fn find() -> Option<u64> {
    let m = crate::hw::machine();
    let d = m.pci.iter().find(|d| d.vendor == 0x8086 && d.class == 0x03)?;
    let bar = d.bars[0] & !0xf;
    if bar == 0 {
        None
    } else {
        Some(bar)
    }
}

fn r(base: u64, off: u32) -> u32 {
    unsafe { core::ptr::read_volatile((base + off as u64) as *const u32) }
}

pub fn describe() -> Vec<String> {
    let Some(b) = find() else { return alloc::vec![String::from("no Intel graphics controller")] };
    let mut v = Vec::new();
    v.push(format!("MMIO {:#x}", b));
    for (name, t) in [("A", 0x60000u32), ("B", 0x61000), ("C", 0x62000), ("eDP", 0x6f000)] {
        let ddi = r(b, t + 0x400);
        let htot = r(b, t);
        let vtot = r(b, t + 0x0c);
        if ddi & (1 << 31) == 0 && htot == 0 {
            continue;
        }
        let hs = r(b, t + 0x08);
        let vs = r(b, t + 0x14);
        let hb = r(b, t + 0x04);
        let vb = r(b, t + 0x10);
        let mode = ["HDMI", "DVI", "DP-SST", "DP-MST", "FDI", "?", "?", "?"][((ddi >> 24) & 7) as usize];
        v.push(format!(
            "trans {}: DDI_FUNC {:08x} (on={} port={} mode={} bpc_field={} lanes={})",
            name,
            ddi,
            ddi >> 31,
            (ddi >> 28) & 7,
            mode,
            (ddi >> 20) & 7,
            ((ddi >> 1) & 7) + 1
        ));
        v.push(format!(
            "  h: active {} total {} blank {}-{} sync {}-{} | v: active {} total {} blank {}-{} sync {}-{}",
            (htot & 0xffff) + 1,
            (htot >> 16) + 1,
            (hb & 0xffff) + 1,
            (hb >> 16) + 1,
            (hs & 0xffff) + 1,
            (hs >> 16) + 1,
            (vtot & 0xffff) + 1,
            (vtot >> 16) + 1,
            (vb & 0xffff) + 1,
            (vb >> 16) + 1,
            (vs & 0xffff) + 1,
            (vs >> 16) + 1
        ));
        v.push(format!(
            "  DATA_M1 {:08x} DATA_N1 {:08x} LINK_M1 {:08x} LINK_N1 {:08x} CONF {:08x}",
            r(b, t + 0x30),
            r(b, t + 0x34),
            r(b, t + 0x40),
            r(b, t + 0x44),
            r(b, t + 0x10008)
        ));
    }
    for (name, p) in [("A", 0x70000u32), ("B", 0x71000), ("C", 0x72000)] {
        let conf = r(b, p + 0x08);
        if conf & (1 << 31) == 0 {
            continue;
        }
        let src = r(b, 0x6001c + (p - 0x70000));
        v.push(format!(
            "pipe {}: PIPECONF {:08x} PIPESRC {}x{} PLANE_CTL {:08x} STRIDE {} SIZE {:08x} SURF {:08x} OFFSET {:08x}",
            name,
            conf,
            (src >> 16) + 1,
            (src & 0xffff) + 1,
            r(b, p + 0x180),
            r(b, p + 0x188),
            r(b, p + 0x190),
            r(b, p + 0x19c),
            r(b, p + 0x1a4)
        ));
        let ps = 0x68180 + (p - 0x70000) * 0x800 / 0x1000 * 0x1000 / 0x800;
        v.push(format!("  scaler1 CTRL {:08x} WIN_POS {:08x} WIN_SZ {:08x}", r(b, ps), r(b, ps - 0x10), r(b, ps - 0x0c)));
    }
    for port in 0..5u32 {
        let c = r(b, 0x64000 + port * 0x100);
        if c & (1 << 31) != 0 {
            v.push(format!("DDI {} BUF_CTL {:08x} DP_TP_CTL {:08x}", ["A", "B", "C", "D", "E"][port as usize], c, r(b, 0x64040 + port * 0x100)));
        }
    }
    v.push(format!(
        "DPLL_CTRL1 {:08x} DPLL_CTRL2 {:08x} DPLL_STATUS {:08x} LCPLL1 {:08x} LCPLL2 {:08x}",
        r(b, 0x6c058),
        r(b, 0x6c05c),
        r(b, 0x6c060),
        r(b, 0x46010),
        r(b, 0x46014)
    ));
    for k in 1..4u32 {
        v.push(format!("DPLL{} CFGCR1 {:08x} CFGCR2 {:08x}", k, r(b, 0x6c040 + (k - 1) * 8), r(b, 0x6c044 + (k - 1) * 8)));
    }
    // how much of the global GTT the firmware filled from offset 0
    let gtt = b + (8 << 20);
    let mut n = 0u64;
    let first = unsafe { core::ptr::read_volatile(gtt as *const u64) };
    while n < 65536 {
        let e = unsafe { core::ptr::read_volatile((gtt + n * 8) as *const u64) };
        if e & 1 == 0 || (e & !0xfff) != (first & !0xfff) + n * 4096 {
            break;
        }
        n += 1;
    }
    let fb = crate::hw::machine().fb;
    v.push(format!("GGTT: {} contiguous valid pages from 0 ({} MB) -> phys {:#x}; GOP fb {:#x} size {} KB", n, n * 4096 >> 20, first & !0xfff, fb.base, fb.size >> 10));
    v.push(format!("CDCLK_CTL {:08x}  SFUSE_STRAP {:08x}", r(b, 0x46000), r(b, 0xc2014)));
    v
}

fn w(base: u64, off: u32, v: u32) {
    unsafe { core::ptr::write_volatile((base + off as u64) as *mut u32, v) }
}

/// The firmware often renders a small mode and lets the pipe scaler stretch
/// it to the panel's native timings. If so, switch the plane to the native
/// size and turn the scaler off: same link, same timings, no modeset.
/// Updates `fb` and returns true on success.
pub fn native_mode(devs: &[crate::hw::pci::Device], fb: &mut crate::gfx::FbInfo) -> Result<bool, String> {
    let Some(d) = devs.iter().find(|d| d.vendor == 0x8086 && d.class == 0x03) else { return Ok(false) };
    // Gen9 display engine only (Skylake / Kaby Lake / Coffee Lake IDs 0x19xx, 0x59xx, 0x3exx, 0x9bxx)
    if !matches!(d.device >> 8, 0x19 | 0x59 | 0x3e | 0x9b | 0x87) {
        return Ok(false);
    }
    let b = d.bars[0] & !0xf;
    if b == 0 {
        return Ok(false);
    }
    // pipe A driving transcoder A (the common single-display case)
    let ddi = r(b, 0x60400);
    if ddi & (1 << 31) == 0 || r(b, 0x70008) & (1 << 31) == 0 || r(b, 0x70180) & (1 << 31) == 0 {
        return Ok(false);
    }
    let (aw, ah) = ((r(b, 0x60000) & 0xffff) + 1, (r(b, 0x6000c) & 0xffff) + 1);
    let src = r(b, 0x6001c);
    let (sw, sh) = ((src >> 16) + 1, (src & 0xffff) + 1);
    if (sw, sh) == (aw, ah) || aw > 4096 || ah > 2304 || aw < 640 {
        return Ok(false);
    }
    // linear 32bpp plane scanning out from GTT offset 0 (what GOP sets up)
    let ctl = r(b, 0x70180);
    if (ctl >> 24) & 0xf != 4 || r(b, 0x7019c) != 0 || (fb.width, fb.height) != (sw, sh) {
        return Err(format!("unexpected plane setup (PLANE_CTL {:08x})", ctl));
    }
    let bytes = aw as u64 * ah as u64 * 4;
    // enough of the GTT must be mapped behind the aperture
    let gtt = b + (8 << 20);
    let first = unsafe { core::ptr::read_volatile(gtt as *const u64) } & !0xfff;
    for i in 0..bytes.div_ceil(4096) {
        let e = unsafe { core::ptr::read_volatile((gtt + i * 8) as *const u64) };
        if e & 1 == 0 || (e & !0xfff) != first + i * 4096 {
            return Err(format!("GTT covers only {} KB", i * 4));
        }
    }
    crate::mm::paging::set_wc(fb.base, bytes);
    unsafe { core::ptr::write_bytes(fb.base as *mut u8, 0, bytes as usize) };
    w(b, 0x6001c, ((aw - 1) << 16) | (ah - 1)); // PIPESRC
    w(b, 0x68180, 0); // scaler 1 off
    w(b, 0x68170, 0);
    w(b, 0x68174, 0);
    w(b, 0x68280, 0); // scaler 2 off
    w(b, 0x70188, aw * 4 / 64); // PLANE_STRIDE (64-byte units)
    w(b, 0x7018c, 0); // PLANE_POS
    w(b, 0x70190, ((ah - 1) << 16) | (aw - 1)); // PLANE_SIZE
    w(b, 0x7019c, 0); // PLANE_SURF: arms the update at the next vblank
    *fb = crate::gfx::FbInfo { base: fb.base, size: bytes, width: aw, height: ah, stride: aw, rgb: fb.rgb };
    Ok(true)
}
