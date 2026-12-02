//! Physical memory: a sorted list of free extents. Supports large contiguous
//! allocations (useful in an identity-mapped system: DMA buffers, frame
//! buffers and big heap blocks are all just extents).

use super::PAGE;
use crate::sys::sync::IrqLock;

const MAX: usize = 512;

pub struct Regions {
    r: [(u64, u64); MAX], // (start, end) — end exclusive, page aligned
    n: usize,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

pub static PHYS: IrqLock<Regions> = IrqLock::new(Regions { r: [(0, 0); MAX], n: 0, free_bytes: 0, total_bytes: 0 });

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
        // find insertion point
        let mut i = 0;
        while i < self.n && self.r[i].0 < start {
            i += 1;
        }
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
            // drop the smallest fragment rather than fail
            self.free_bytes -= end - start;
            return;
        }
        let mut j = self.n;
        while j > i {
            self.r[j] = self.r[j - 1];
            j -= 1;
        }
        self.r[i] = (start, end);
        self.n += 1;
    }

    fn remove(&mut self, i: usize) {
        for j in i..self.n - 1 {
            self.r[j] = self.r[j + 1];
        }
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
