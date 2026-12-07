//! Compiles the JavaScript engine (QuickJS-ng, kernel/js/quickjs) and its
//! small C library (kernel/js/libc.c, glue.c) into a COFF static library
//! with `zig cc` (clang) for the kernel's UEFI/win64 target.
//!
//! zig: $ZIG, else ~/.local/aios-tools/zig-*/zig, else `zig` on PATH.

use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCES: &[&str] = &["js/libc.c", "js/glue.c", "js/quickjs/dtoa.c", "js/quickjs/libregexp.c", "js/quickjs/libunicode.c", "js/quickjs/quickjs.c"];

fn zig() -> PathBuf {
    if let Ok(z) = std::env::var("ZIG") {
        return z.into();
    }
    if let Ok(home) = std::env::var("HOME") {
        let tools = Path::new(&home).join(".local/aios-tools");
        if let Ok(rd) = std::fs::read_dir(&tools) {
            let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.file_name().map(|n| n.to_string_lossy().starts_with("zig-")).unwrap_or(false)).collect();
            dirs.sort();
            if let Some(d) = dirs.pop() {
                return d.join("zig");
            }
        }
    }
    "zig".into()
}

fn main() {
    println!("cargo:rerun-if-changed=js");
    println!("cargo:rerun-if-env-changed=ZIG");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let zig = zig();
    let mut objs = Vec::new();
    for src in SOURCES {
        let obj = out.join(Path::new(src).file_stem().unwrap()).with_extension("obj");
        let st = Command::new(&zig)
            .args(["cc", "-target", "x86_64-uefi-msvc", "-c", "-O2", "-g0"])
            // no OS: no red zone (interrupts), no stack probes, no SSE beyond SSE2
            .args(["-ffreestanding", "-fno-stack-protector", "-mno-red-zone", "-mno-stack-arg-probe", "-fno-builtin-printf"])
            // QuickJS's single-threaded, OS-less configuration
            .args(["-U_WIN32", "-U_WIN64", "-U_MSC_VER", "-D__wasi__", "-DNDEBUG", "-DCONFIG_VERSION=\"aios\""])
            .args(["-Wno-implicit-function-declaration", "-Wno-int-conversion", "-w"])
            .arg("-Ijs/include")
            .arg(src)
            .arg("-o")
            .arg(&obj)
            .status()
            .unwrap_or_else(|e| panic!("cannot run {} ({}): install zig (see build.rs)", zig.display(), e));
        assert!(st.success(), "compiling {} failed", src);
        objs.push(obj);
    }
    let lib = out.join("libqjs.a");
    let _ = std::fs::remove_file(&lib);
    let st = Command::new(&zig).args(["ar", "rcs"]).arg(&lib).args(&objs).status().expect("zig ar");
    assert!(st.success(), "zig ar failed");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=qjs");
}
