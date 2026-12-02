//! Kernel heap: segregated free lists for small objects, physical extents
//! for large ones. No headers, O(1) small alloc/free.

use super::regions::PHYS;
use crate::sys::sync::IrqLock;
use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicU64, Ordering};

const CLASSES: [usize; 9] = [16, 32, 64, 128, 256, 512, 1024, 2048, 4096];
const SLAB: u64 = 64 * 1024;

struct Lists {
    free: [usize; CLASSES.len()],
}

pub struct Heap {
    lists: IrqLock<Lists>,
}

pub static ALLOCATED: AtomicU64 = AtomicU64::new(0);
pub static SLAB_BYTES: AtomicU64 = AtomicU64::new(0);
pub static ALLOCS: AtomicU64 = AtomicU64::new(0);

#[global_allocator]
pub static HEAP: Heap = Heap { lists: IrqLock::new(Lists { free: [0; CLASSES.len()] }) };

fn class(l: &Layout) -> Option<usize> {
    let s = l.size().max(l.align());
    CLASSES.iter().position(|&c| c >= s)
}

unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        match class(&l) {
            Some(c) => {
                let mut g = self.lists.lock();
                if g.free[c] == 0 {
                    let Some(slab) = PHYS.lock().alloc(SLAB, 4096, u64::MAX) else {
                        return core::ptr::null_mut();
                    };
                    SLAB_BYTES.fetch_add(SLAB, Ordering::Relaxed);
                    let sz = CLASSES[c] as u64;
                    let n = SLAB / sz;
                    // thread the slab into a free list
                    for i in 0..n {
                        let p = slab + i * sz;
                        let next = if i + 1 < n { p + sz } else { 0 };
                        *(p as *mut usize) = next as usize;
                    }
                    g.free[c] = slab as usize;
                }
                let p = g.free[c];
                g.free[c] = *(p as *const usize);
                ALLOCATED.fetch_add(CLASSES[c] as u64, Ordering::Relaxed);
                p as *mut u8
            }
            None => {
                let size = l.size() as u64;
                match PHYS.lock().alloc(size, l.align() as u64, u64::MAX) {
                    Some(a) => {
                        ALLOCATED.fetch_add((size + 4095) & !4095, Ordering::Relaxed);
                        a as *mut u8
                    }
                    None => core::ptr::null_mut(),
                }
            }
        }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        match class(&l) {
            Some(c) => {
                let mut g = self.lists.lock();
                *(p as *mut usize) = g.free[c];
                g.free[c] = p as usize;
                ALLOCATED.fetch_sub(CLASSES[c] as u64, Ordering::Relaxed);
            }
            None => {
                let size = l.size() as u64;
                PHYS.lock().free(p as u64, size);
                ALLOCATED.fetch_sub((size + 4095) & !4095, Ordering::Relaxed);
            }
        }
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        // Same size class or same page count: nothing to do.
        let nl = Layout::from_size_align_unchecked(new, l.align());
        match (class(&l), class(&nl)) {
            (Some(a), Some(b)) if a == b => return p,
            (None, None) if (l.size() + 4095) / 4096 == (new + 4095) / 4096 => return p,
            _ => {}
        }
        let q = self.alloc(nl);
        if !q.is_null() {
            core::ptr::copy_nonoverlapping(p, q, l.size().min(new));
            self.dealloc(p, l);
        }
        q
    }
}
