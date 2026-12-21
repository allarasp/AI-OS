//! Pointer input: a common event queue fed by USB HID mice (xHCI driver)
//! and, on machines that have one, the PS/2 aux port.

use crate::sys::sync::Ring;
use core::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Copy, Debug, Default)]
pub struct MouseEvent {
    pub dx: i32,
    pub dy: i32,
    pub wheel: i32,
    /// bit 0 left, 1 right, 2 middle
    pub buttons: u8,
}

pub static EVENTS: Ring<MouseEvent, 256> = Ring::new(MouseEvent { dx: 0, dy: 0, wheel: 0, buttons: 0 });
pub static MICE: AtomicU32 = AtomicU32::new(0);

pub static RECEIVED: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub fn push(e: MouseEvent) {
    RECEIVED.fetch_add(1, Ordering::Relaxed);
    EVENTS.push(e);
}

pub fn present() -> bool {
    MICE.load(Ordering::Relaxed) > 0
}

/// Where the fields of a HID mouse report live (from its report descriptor).
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub report_id: Option<u8>,
    pub buttons: (u32, u32), // bit offset, count
    pub x: (u32, u32),       // bit offset, bits
    pub y: (u32, u32),
    pub wheel: Option<(u32, u32)>,
}

impl Layout {
    /// Boot protocol: buttons, dx, dy (8-bit each).
    pub const BOOT: Layout = Layout { report_id: None, buttons: (0, 3), x: (8, 8), y: (16, 8), wheel: None };

    pub fn decode(&self, r: &[u8]) -> Option<MouseEvent> {
        let r = match self.report_id {
            Some(id) => {
                if r.first() != Some(&id) {
                    return None;
                }
                &r[1..]
            }
            None => r,
        };
        let bits = |off: u32, n: u32| -> u32 {
            let mut v = 0u32;
            for i in 0..n.min(32) {
                let b = off + i;
                if let Some(byte) = r.get((b / 8) as usize) {
                    v |= (((byte >> (b % 8)) & 1) as u32) << i;
                }
            }
            v
        };
        let signed = |(off, n): (u32, u32)| -> i32 {
            let v = bits(off, n);
            if n == 0 || n >= 32 {
                return v as i32;
            }
            ((v << (32 - n)) as i32) >> (32 - n)
        };
        Some(MouseEvent {
            buttons: bits(self.buttons.0, self.buttons.1.min(8)) as u8,
            dx: signed(self.x),
            dy: signed(self.y),
            wheel: self.wheel.map(signed).unwrap_or(0),
        })
    }

    /// Parse a HID report descriptor; None if it has no X/Y.
    pub fn parse(d: &[u8]) -> Option<Layout> {
        let (mut page, mut size, mut count, mut rid) = (0u32, 0u32, 0u32, None::<u8>);
        let mut usages: alloc::vec::Vec<u32> = alloc::vec::Vec::new();
        let (mut umin, mut umax) = (None::<u32>, None::<u32>);
        let mut off = 0u32;
        let (mut buttons, mut x, mut y, mut wheel) = (None, None, None, None);
        let mut x_rid = None;
        let mut i = 0;
        while i < d.len() {
            let b = d[i];
            if b == 0xfe {
                // long item
                let n = *d.get(i + 1)? as usize;
                i += 3 + n;
                continue;
            }
            let n = match b & 3 {
                3 => 4,
                k => k as usize,
            };
            let mut v = 0u32;
            for k in 0..n {
                v |= (*d.get(i + 1 + k)? as u32) << (8 * k);
            }
            let (ty, tag) = ((b >> 2) & 3, b >> 4);
            match (ty, tag) {
                (0, 8) => {
                    // Input
                    if v & 1 == 0 {
                        for k in 0..count {
                            let u = usages.get(k as usize).copied().or_else(|| umin.map(|m| (m + k).min(umax.unwrap_or(u32::MAX)))).or(usages.last().copied()).unwrap_or(0);
                            let (up, uid) = if u > 0xffff { (u >> 16, u & 0xffff) } else { (page, u) };
                            let at = off + k * size;
                            match (up, uid) {
                                (9, _) if buttons.is_none() => buttons = Some((at, count.min(8))),
                                (1, 0x30) if x.is_none() => {
                                    x = Some((at, size));
                                    x_rid = rid;
                                }
                                (1, 0x31) if y.is_none() => y = Some((at, size)),
                                (1, 0x38) if wheel.is_none() => wheel = Some((at, size)),
                                _ => {}
                            }
                        }
                    }
                    off += size * count;
                    usages.clear();
                    umin = None;
                    umax = None;
                }
                (0, _) => {
                    usages.clear();
                    umin = None;
                    umax = None;
                }
                (1, 0) => page = v,
                (1, 7) => size = v,
                (1, 9) => count = v,
                (1, 8) => {
                    if x.is_some() {
                        break; // the pointer report is complete
                    }
                    rid = Some(v as u8);
                    off = 0;
                    buttons = None;
                }
                (2, 0) => usages.push(if n == 4 { v } else { v }),
                (2, 1) => umin = Some(v),
                (2, 2) => umax = Some(v),
                _ => {}
            }
            i += 1 + n;
        }
        Some(Layout { report_id: x_rid, buttons: buttons.unwrap_or((0, 0)), x: x?, y: y?, wheel })
    }
}

pub fn count_add() {
    MICE.fetch_add(1, Ordering::Relaxed);
}

pub fn count_sub() {
    let _ = MICE.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
}
