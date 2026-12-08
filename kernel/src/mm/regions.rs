//! Physical memory: a sorted list of free extents. Supports large contiguous
//! allocations (useful in an identity-mapped system: DMA buffers, frame
//! buffers and big heap blocks are all just extents).

use super::PAGE;
use crate::sys::sync::IrqLock;

/// Free extents tracked. 512 was too few: an hour of training (large
/// buffers of many sizes) fragmented memory past it, and every free that
/// could not merge was then dropped: 7.7 GB vanished on the EliteDesk.
const MAX: usize = 16384;

pub struct Regions {
    r: [(u64, u64); MAX], // (start, end) — end exclusive, page aligned
    n: usize,
    pub free_bytes: u64,
    pub total_bytes: u64,
    /// bytes dropped because the extent table was full (should stay 0)
    pub lost_bytes: u64,
}

pub static PHYS: IrqLock<Regions> = IrqLock::new(Regions { r: [(0, 0); MAX], n: 0, free_bytes: 0, total_bytes: 0, lost_bytes: 0 });

impl Regions {
    /// Add a free range (e.g. from the firmware memory map).
    pub fn add(&mut self, start: u64, end: u64) {
        let start = (start + PAGE - 1) & !(PAGE - 1);
        let end = end & !(PAGE - 1);
        // Never hand out the first megabyte: legacy structures and a future
        // home for the SMP trampoline live there.
        let start = start.max(0x10_0000);
        if end <= start {
            return;
        }
        self.total_bytes += end - start;
        self.insert(start, end);
    }

    fn insert(&mut self, start: u64, end: u64) {
        self.free_bytes += end - start;
        // insertion point: the first extent starting at or after `start`
        let (mut lo, mut hi) = (0, self.n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.r[mid].0 < start {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let i = lo;
        // merge with previous
        if i > 0 && self.r[i - 1].1 == start {
            self.r[i - 1].1 = end;
            if i < self.n && self.r[i].0 == end {
                self.r[i - 1].1 = self.r[i].1;
                self.remove(i);
            }
            return;
        }
        if i < self.n && self.r[i].0 == end {
            self.r[i].0 = start;
            return;
        }
        if self.n == MAX {
            // table full: the range is lost (counted, shown by `mem`)
            self.free_bytes -= end - start;
            self.lost_bytes += end - start;
            return;
        }
        self.r.copy_within(i..self.n, i + 1);
        self.r[i] = (start, end);
        self.n += 1;
    }

    fn remove(&mut self, i: usize) {
        self.r.copy_within(i + 1..self.n, i);
        self.n -= 1;
    }

    /// Allocate `bytes` (rounded to pages) with `align` (power of two >= 4K).
    /// `below` limits the physical address (for 32-bit DMA devices).
    pub fn alloc(&mut self, bytes: u64, align: u64, below: u64) -> Option<u64> {
        let size = (bytes + PAGE - 1) & !(PAGE - 1);
        let align = align.max(PAGE);
        for i in 0..self.n {
            let (s, e) = self.r[i];
            let a = (s + align - 1) & !(align - 1);
            if a + size <= e && a + size <= below {
                // split
                self.free_bytes -= size;
                if a == s && a + size == e {
                    self.remove(i);
                } else if a == s {
                    self.r[i].0 = a + size;
                } else if a + size == e {
                    self.r[i].1 = a;
                } else {
                    // split in the middle: keep the head, re-insert the tail
                    // (insert() re-counts the tail's bytes, so discount first)
                    self.r[i].1 = a;
                    self.free_bytes -= e - (a + size);
                    self.insert(a + size, e);
                }
                return Some(a);
            }
        }
        None
    }

    pub fn free(&mut self, addr: u64, bytes: u64) {
        let size = (bytes + PAGE - 1) & !(PAGE - 1);
        self.insert(addr, addr + size);
    }

    pub fn extents(&self) -> usize {
        self.n
    }

    pub fn largest(&self) -> u64 {
        (0..self.n).map(|i| self.r[i].1 - self.r[i].0).max().unwrap_or(0)
    }
}

/// Allocate zeroed, physically contiguous memory.
pub fn alloc_zeroed(bytes: u64, align: u64) -> Option<u64> {
    let a = PHYS.lock().alloc(bytes, align, u64::MAX)?;
    unsafe { core::ptr::write_bytes(a as *mut u8, 0, bytes as usize) };
    Some(a)
}

pub fn alloc_dma32(bytes: u64, align: u64) -> Option<u64> {
    let a = PHYS.lock().alloc(bytes, align, 0x1_0000_0000)?;
    unsafe { core::ptr::write_bytes(a as *mut u8, 0, bytes as usize) };
    Some(a)
}

/// Bookkeeping test on a private table (no memory is touched): fragment a
/// 4 GB range into thousands of pieces, far past the old 512 limit, then
/// free everything; all of it must come back as one extent.
pub fn selftest() -> Result<(), alloc::string::String> {
    use alloc::boxed::Box;
    use alloc::vec::Vec;
    let mut t: Box<Regions> = Box::new(Regions { r: [(0, 0); MAX], n: 0, free_bytes: 0, total_bytes: 0, lost_bytes: 0 });
    let base = 0x1_0000_0000u64;
    t.add(base, base + (4 << 30));
    let mut got = Vec::new();
    let mut x = 12345u64;
    for _ in 0..6000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let size = 4096 * (1 + x % 64);
        let align = if x % 5 == 0 { 64 << 10 } else { 4096 };
        let a = t.alloc(size, align, u64::MAX).ok_or("allocation failed")?;
        got.push((a, size));
    }
    for (a, s) in got.iter().step_by(2) {
        t.free(*a, *s);
    }
    if t.extents() < 2000 {
        return Err(alloc::format!("expected heavy fragmentation, got {} pieces", t.extents()));
    }
    for (a, s) in got.iter().skip(1).step_by(2) {
        t.free(*a, *s);
    }
    if t.lost_bytes != 0 || t.free_bytes != t.total_bytes || t.extents() != 1 {
        return Err(alloc::format!("after freeing all: {} pieces, {} bytes free of {}, {} lost", t.extents(), t.free_bytes, t.total_bytes, t.lost_bytes));
    }
    Ok(())
}
