//! The Rust half of the C library the JavaScript engine is linked against:
//! memory allocation (on the kernel heap), the clock, and output to the
//! kernel log. Math functions come from compiler_builtins' libm; string
//! and formatting functions are in kernel/js/libc.c.

use alloc::alloc::{alloc, dealloc, realloc as re, Layout};
use core::ffi::c_void;

/// Every block carries its size in a 16-byte header (keeps 16-byte
/// alignment for doubles and SSE).
const HDR: usize = 16;

fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size.checked_add(HDR)?, 16).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn malloc(size: usize) -> *mut c_void {
    let Some(l) = layout(size.max(1)) else { return core::ptr::null_mut() };
    unsafe {
        let p = alloc(l);
        if p.is_null() {
            return p as *mut c_void;
        }
        (p as *mut usize).write(size.max(1));
        p.add(HDR) as *mut c_void
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn calloc(n: usize, size: usize) -> *mut c_void {
    let Some(total) = n.checked_mul(size) else { return core::ptr::null_mut() };
    unsafe {
        let p = malloc(total);
        if !p.is_null() {
            core::ptr::write_bytes(p as *mut u8, 0, total);
        }
        p
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(p: *mut c_void) {
    if p.is_null() {
        return;
    }
    unsafe {
        let base = (p as *mut u8).sub(HDR);
        let size = (base as *const usize).read();
        dealloc(base, layout(size).unwrap());
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn realloc(p: *mut c_void, size: usize) -> *mut c_void {
    unsafe {
        if p.is_null() {
            return malloc(size);
        }
        if size == 0 {
            free(p);
            return core::ptr::null_mut();
        }
        let base = (p as *mut u8).sub(HDR);
        let old = (base as *const usize).read();
        let Some(nl) = layout(size) else { return core::ptr::null_mut() };
        let q = re(base, layout(old).unwrap(), nl.size());
        if q.is_null() {
            return q as *mut c_void;
        }
        (q as *mut usize).write(size);
        q.add(HDR) as *mut c_void
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn malloc_usable_size(p: *mut c_void) -> usize {
    if p.is_null() {
        return 0;
    }
    unsafe { ((p as *mut u8).sub(HDR) as *const usize).read() }
}

#[unsafe(no_mangle)]
pub extern "C" fn aios_wall_us() -> i64 {
    // whole seconds from the RTC plus the sub-second part of the TSC clock
    let us = crate::time::now_us();
    crate::time::wall_now() as i64 * 1_000_000 + (us % 1_000_000) as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn aios_mono_us() -> i64 {
    crate::time::now_us() as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn aios_tz_offset_min() -> i32 {
    (crate::time::local_offset(crate::time::wall_now()) / 60) as i32
}

/// printf output from the engine (debug dumps): collected into lines.
static LINE: crate::sys::sync::IrqLock<alloc::vec::Vec<u8>> = crate::sys::sync::IrqLock::new(alloc::vec::Vec::new());

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aios_log_write(s: *const u8, n: usize) {
    let bytes = unsafe { core::slice::from_raw_parts(s, n) };
    let mut line = LINE.lock();
    for &b in bytes {
        if b == b'\n' || line.len() > 400 {
            crate::info!("js: {}", alloc::string::String::from_utf8_lossy(&line));
            line.clear();
        } else {
            line.push(b);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aios_abort_msg(s: *const u8, n: usize) -> ! {
    let msg = unsafe { alloc::string::String::from_utf8_lossy(core::slice::from_raw_parts(s, n)).into_owned() };
    panic!("JavaScript engine: {}", msg);
}

// Math functions compiler_builtins does not export.
#[unsafe(no_mangle)]
pub extern "C" fn atanh(x: f64) -> f64 {
    libm::atanh(x)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn frexp(x: f64, e: *mut i32) -> f64 {
    let (m, ex) = libm::frexp(x);
    unsafe { *e = ex };
    m
}

/// Round to the nearest integer, ties to even (the default rounding mode).
#[unsafe(no_mangle)]
pub extern "C" fn lrint(x: f64) -> i32 {
    libm::rint(x) as i32
}
