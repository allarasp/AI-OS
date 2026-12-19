//! File access for apps: FAT32 volumes on the SATA disks.
//!
//! Paths are `/dir/file.txt` within a volume; volumes are numbered in the
//! order found. Long file names are read and written. Writes use the same
//! crash-safe order as persistent deploy (new clusters, then the directory
//! entry, then free the old ones). The boot directory `/EFI` is read-only to
//! apps: only `make persist` (with its own checks) replaces boot files.

pub mod fat;

use crate::drivers::ahci::DISKS;
use crate::sys::sync::IrqLock;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use fat::Fat;

pub struct Volume {
    pub disk: usize,
    pub part: u64,
    pub label: String,
    pub size_mb: u64,
    fat: Fat,
}

pub static VOLUMES: IrqLock<Vec<Volume>> = IrqLock::new(Vec::new());

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u32,
    /// DOS date/time of last write
    pub mtime: (u16, u16),
}

static READY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Forget cached volumes (their FAT changed outside this layer).
pub fn invalidate() {
    VOLUMES.lock().clear();
    READY.store(false, core::sync::atomic::Ordering::SeqCst);
}

fn ensure() {
    if !READY.swap(true, core::sync::atomic::Ordering::SeqCst) {
        init();
    }
}

/// Discover FAT32 volumes on all disks (lazily, on first use).
fn init() {
    let mut found = Vec::new();
    {
        let mut disks = DISKS.lock();
        for d in disks.iter_mut() {
            let Ok(parts) = crate::sys::persist::fat_partitions(d) else { continue };
            for (part, len) in parts {
                if let Ok(f) = Fat::open(d, part) {
                    let label = f.label(d).unwrap_or_default();
                    found.push(Volume { disk: d.index, part, label, size_mb: len / 2048, fat: f });
                }
            }
        }
    }
    for v in &found {
        crate::info!("fs: volume {} on disk{} at LBA {} ({} MB, '{}')", VOLUMES.lock().len(), v.disk, v.part, v.size_mb, v.label);
    }
    VOLUMES.lock().extend(found);
}

pub fn volumes() -> Vec<(usize, String, u64)> {
    ensure();
    VOLUMES.lock().iter().enumerate().map(|(i, v)| (i, if v.label.is_empty() { format!("disk{}", v.disk) } else { v.label.clone() }, v.size_mb)).collect()
}

/// (volume, label, size MB, free MB) of every volume.
pub fn usage() -> Vec<(usize, String, u64, u64)> {
    ensure();
    VOLUMES.lock().iter().enumerate().map(|(i, v)| (i, if v.label.is_empty() { format!("disk{}", v.disk) } else { v.label.clone() }, v.size_mb, v.fat.free_mb())).collect()
}

fn with<R>(vol: usize, f: impl FnOnce(&mut Fat, &mut crate::drivers::ahci::Disk) -> Result<R, String>) -> Result<R, String> {
    ensure();
    let mut vols = VOLUMES.lock();
    let v = vols.get_mut(vol).ok_or("no such volume")?;
    let mut disks = DISKS.lock();
    let d = disks.iter_mut().find(|d| d.index == v.disk).ok_or("disk missing")?;
    f(&mut v.fat, d)
}

/// "2:/a/b" -> (2, "/a/b"); "/a" -> (0, "/a")
pub fn parse_path(s: &str) -> (usize, String) {
    let s = s.trim();
    if let Some((v, p)) = s.split_once(':') {
        if let Ok(n) = v.parse::<usize>() {
            return (n, String::from(if p.is_empty() { "/" } else { p }));
        }
    }
    (0, String::from(if s.is_empty() { "/" } else { s }))
}

fn protected(path: &str) -> bool {
    let p = path.trim_start_matches('/').to_ascii_lowercase();
    p == "efi" || p.starts_with("efi/")
}

pub fn list(vol: usize, path: &str) -> Result<Vec<Entry>, String> {
    with(vol, |f, d| {
        let dir = f.resolve_dir(d, path)?;
        let mut v: Vec<Entry> = f.entries(d, dir)?.into_iter().filter(|e| e.name != "." && e.name != "..").map(|e| Entry { name: e.name, dir: e.dir, size: e.size, mtime: e.mtime }).collect();
        v.sort_by(|a, b| b.dir.cmp(&a.dir).then(a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())));
        Ok(v)
    })
}

pub fn read(vol: usize, path: &str) -> Result<Vec<u8>, String> {
    with(vol, |f, d| f.read_file(d, path))
}

pub fn size(vol: usize, path: &str) -> Result<u64, String> {
    with(vol, |f, d| f.file_size(d, path))
}

/// Read part of a file (see `Fat::read_range`).
pub fn read_range(vol: usize, path: &str, off: u64, out: &mut [u8]) -> Result<usize, String> {
    with(vol, |f, d| f.read_range(d, path, off, out))
}

/// Folders that hold secrets (saved Wi-Fi keys): never readable by the AI.
pub fn is_private(path: &str) -> bool {
    let p = path.trim_start_matches('/').to_ascii_lowercase();
    p == "aios/wifi" || p.starts_with("aios/wifi/")
}

pub fn write(vol: usize, path: &str, data: &[u8]) -> Result<(), String> {
    if protected(path) {
        return Err("the /EFI folder holds the boot files and is read-only".into());
    }
    with(vol, |f, d| f.write_file(d, path, data))
}

/// Write for the AI: optional parent creation, and the previous content of
/// a replaced file is kept under /aios/history (returned).
pub fn write_versioned(vol: usize, path: &str, data: &[u8], create_folders: bool) -> Result<Option<String>, String> {
    if protected(path) {
        return Err("the /EFI folder holds the boot files and is read-only".into());
    }
    let path = if path.starts_with('/') { String::from(path) } else { format!("/{}", path) };
    if create_folders {
        let mut acc = String::new();
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        for p in &parts[..parts.len().saturating_sub(1)] {
            acc.push('/');
            acc.push_str(p);
            if list(vol, &acc).is_err() {
                mkdir(vol, &acc)?;
            }
        }
    }
    let mut backup = None;
    if let Ok(old) = read(vol, &path) {
        if old == data {
            return Ok(None);
        }
        for d in ["/aios", "/aios/history"] {
            if list(vol, d).is_err() {
                mkdir(vol, d)?;
            }
        }
        let (date, time) = dos_now();
        let flat: String = path.trim_start_matches('/').chars().map(|c| if c == '/' { '_' } else { c }).collect();
        let b = format!("/aios/history/{}-{:04x}{:04x}-{}", 1980 + (date >> 9), date & 0x1ff, time, flat);
        write(vol, &b, &old)?;
        backup = Some(b);
    }
    write(vol, &path, data)?;
    Ok(backup)
}

pub fn delete(vol: usize, path: &str) -> Result<(), String> {
    if protected(path) || path.trim_matches('/').is_empty() {
        return Err("that is protected".into());
    }
    with(vol, |f, d| f.delete(d, path))
}

pub fn rename(vol: usize, from: &str, to: &str) -> Result<(), String> {
    if protected(from) || protected(to) {
        return Err("the /EFI folder holds the boot files and is read-only".into());
    }
    with(vol, |f, d| f.rename(d, from, to))
}

pub fn copy(vol: usize, from: &str, to: &str) -> Result<(), String> {
    if protected(to) {
        return Err("the /EFI folder holds the boot files and is read-only".into());
    }
    with(vol, |f, d| f.copy(d, from, to))
}

pub fn mkdir(vol: usize, path: &str) -> Result<(), String> {
    if protected(path) {
        return Err("the /EFI folder holds the boot files and is read-only".into());
    }
    with(vol, |f, d| f.mkdir(d, path))
}

/// Format a DOS date/time.
pub fn fmt_time(t: (u16, u16)) -> String {
    let (date, time) = t;
    if date == 0 {
        return String::from("-");
    }
    format!("{}-{:02}-{:02} {:02}:{:02}", 1980 + (date >> 9), (date >> 5) & 15, date & 31, time >> 11, (time >> 5) & 63)
}

/// Current local time as a DOS date/time (FAT stores local time).
pub fn dos_now() -> (u16, u16) {
    let (y, m, d, h, mi, sec) = crate::time::civil(crate::time::local_now());
    let date = (((y - 1980).clamp(0, 127) as u16) << 9) | ((m as u16) << 5) | d as u16;
    let time = ((h as u16) << 11) | ((mi as u16) << 5) | (sec / 2) as u16;
    (date, time)
}
