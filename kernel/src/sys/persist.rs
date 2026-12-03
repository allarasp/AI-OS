//! Persistent deploy: write a new AI-OS image onto the boot disk's EFI
//! system partition, using our own AHCI driver and a small FAT32 writer.
//!
//! Safety rules:
//! * only files that already contain an AI-OS image are replaced
//!   (`\EFI\BOOT\BOOTX64.EFI`, `\EFI\AIOS\AIOS.EFI`); nothing else on the
//!   disk is touched, so a Windows or Linux loader can never be clobbered;
//! * the new data goes to free clusters first; only then is the directory
//!   entry switched over and the old clusters freed, so an interrupted write
//!   leaves the old image intact;
//! * everything written is read back and compared before it counts.

use crate::drivers::ahci::{Disk, DISKS};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

const ESP_GUID: [u8; 16] = [0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b];
const BASIC_DATA_GUID: [u8; 16] = [0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44, 0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26, 0x99, 0xc7];
const MARKER: &[u8] = b"AI-OS: taking over the machine";

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// EFI system partitions on a disk: (first LBA, sectors).
pub fn fat_partitions(d: &mut Disk) -> Result<Vec<(u64, u64)>, String> {
    let mut s = vec![0u8; 512];
    // a whole-disk FAT32 volume without a partition table ("superfloppy")
    d.read(0, &mut s)?;
    if &s[82..90] == b"FAT32   " && le16(&s, 11) == 512 && s[510] == 0x55 && s[511] == 0xaa {
        let total = le32(&s, 32) as u64;
        return Ok(vec![(0, total)]);
    }
    d.read(1, &mut s)?;
    let mut out = Vec::new();
    if &s[0..8] == b"EFI PART" {
        let (lba, n, sz) = (le64(&s, 72), le32(&s, 80) as usize, le32(&s, 84) as usize);
        if sz < 128 || n > 1024 {
            return Err("unusual GPT".into());
        }
        let mut t = vec![0u8; (n * sz).div_ceil(512) * 512];
        d.read(lba, &mut t)?;
        for i in 0..n {
            let e = &t[i * sz..(i + 1) * sz];
            // ESP, or a basic-data partition (USB tools in "ISO mode" copy
            // the files to an ordinary FAT32 partition); the boot-file
            // marker check decides later
            if e[0..16] == ESP_GUID || e[0..16] == BASIC_DATA_GUID {
                let (first, last) = (le64(e, 32), le64(e, 40));
                out.push((first, last + 1 - first));
            }
        }
    }
    if out.is_empty() {
        // An ISO image written straight to the disk: the firmware boots
        // the El Torito EFI image inside it, so that FAT image is our ESP.
        let mut v = vec![0u8; 2048];
        d.read(17 * 4, &mut v)?;
        if v[0] == 0 && &v[1..6] == b"CD001" && v[7..30].starts_with(b"EL TORITO SPECIFICATION") {
            let cat = le32(&v, 0x47) as u64;
            d.read(cat * 4, &mut v)?;
            let mut platform = v[1];
            let mut i = 32;
            while i + 32 <= v.len() {
                let e = &v[i..i + 32];
                match e[0] {
                    0x88 if platform == 0xef => {
                        let start = le32(e, 8) as u64 * 4;
                        let mut b = vec![0u8; 512];
                        d.read(start, &mut b)?;
                        let total = if le16(&b, 19) != 0 { le16(&b, 19) as u64 } else { le32(&b, 32) as u64 };
                        out.push((start, total));
                    }
                    0x90 | 0x91 => platform = e[1],
                    0x00 => {}
                    _ => {}
                }
                if e[0] == 0x00 && i > 32 && v[i..i + 32].iter().all(|&x| x == 0) {
                    break;
                }
                i += 32;
            }
        }
    }
    if out.is_empty() || true {
        // MBR partitions of FAT/EFI types
        d.read(0, &mut s)?;
        if s[510] == 0x55 && s[511] == 0xaa {
            for i in 0..4 {
                let e = &s[446 + i * 16..462 + i * 16];
                if matches!(e[4], 0xef | 0x0b | 0x0c | 0x0e | 0x06) {
                    out.push((le32(e, 8) as u64, le32(e, 12) as u64));
                }
            }
        }
    }
    Ok(out)
}

struct Fat {
    part: u64,
    spc: u64,
    fat_start: u64,
    fat_secs: u64,
    nfats: u64,
    data_start: u64,
    root: u32,
    clusters: u32,
    fat: Vec<u32>,
    dirty: Vec<bool>, // per FAT sector
    fsinfo: u64,
}

impl Fat {
    fn open(d: &mut Disk, part: u64) -> Result<Fat, String> {
        let mut b = vec![0u8; 512];
        d.read(part, &mut b)?;
        if le16(&b, 11) != 512 || b[510] != 0x55 || b[511] != 0xaa {
            return Err("not a FAT volume with 512-byte sectors".into());
        }
        if le16(&b, 22) != 0 || le32(&b, 36) == 0 {
            return Err("not FAT32".into());
        }
        let spc = b[13] as u64;
        let reserved = le16(&b, 14) as u64;
        let nfats = b[16] as u64;
        let fat_secs = le32(&b, 36) as u64;
        let total = if le16(&b, 19) != 0 { le16(&b, 19) as u64 } else { le32(&b, 32) as u64 };
        let data_start = reserved + nfats * fat_secs;
        let clusters = ((total - data_start) / spc) as u32 + 2;
        let mut raw = vec![0u8; (fat_secs * 512) as usize];
        d.read(part + reserved, &mut raw)?;
        let n = (clusters as usize).min(raw.len() / 4);
        let fat = (0..n).map(|i| le32(&raw, i * 4) & 0x0fff_ffff).collect();
        Ok(Fat {
            part,
            spc,
            fat_start: reserved,
            fat_secs,
            nfats,
            data_start,
            root: le32(&b, 44),
            clusters: n as u32,
            fat,
            dirty: vec![false; fat_secs as usize],
            fsinfo: le16(&b, 48) as u64,
        })
    }

    fn cluster_lba(&self, c: u32) -> u64 {
        self.part + self.data_start + (c as u64 - 2) * self.spc
    }
    fn cbytes(&self) -> usize {
        self.spc as usize * 512
    }
    fn chain(&self, mut c: u32) -> Vec<u32> {
        let mut v = Vec::new();
        while c >= 2 && c < 0x0fff_fff8 && (c as usize) < self.fat.len() && v.len() < self.fat.len() {
            v.push(c);
            c = self.fat[c as usize];
        }
        v
    }
    fn set(&mut self, c: u32, v: u32) {
        self.fat[c as usize] = v;
        self.dirty[c as usize * 4 / 512] = true;
    }
    fn read_chain(&self, d: &mut Disk, first: u32) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        for c in self.chain(first) {
            let mut b = vec![0u8; self.cbytes()];
            d.read(self.cluster_lba(c), &mut b)?;
            out.extend_from_slice(&b);
        }
        Ok(out)
    }
    /// Find a short-name entry in a directory: (dir cluster, entry offset
    /// in the chain's data, first cluster, size).
    fn find(&self, d: &mut Disk, dir: u32, name: &[u8; 11]) -> Result<Option<(u32, usize, u32, u32)>, String> {
        let data = self.read_chain(d, dir)?;
        for off in (0..data.len()).step_by(32) {
            let e = &data[off..off + 32];
            if e[0] == 0 {
                break;
            }
            if e[0] == 0xe5 || e[11] == 0x0f {
                continue;
            }
            if &e[0..11] == name {
                let first = (le16(e, 20) as u32) << 16 | le16(e, 26) as u32;
                return Ok(Some((dir, off, first, le32(e, 28))));
            }
        }
        Ok(None)
    }
    fn write_fat(&mut self, d: &mut Disk) -> Result<(), String> {
        let mut raw = vec![0u8; 512];
        for s in 0..self.fat_secs as usize {
            if !self.dirty[s] {
                continue;
            }
            // keep the reserved top 4 bits of each entry as on disk
            d.read(self.part + self.fat_start + s as u64, &mut raw)?;
            for i in 0..128 {
                let c = s * 128 + i;
                if c < self.fat.len() {
                    let old = le32(&raw, i * 4);
                    let v = (old & 0xf000_0000) | self.fat[c];
                    raw[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            for f in 0..self.nfats {
                d.write(self.part + self.fat_start + f * self.fat_secs + s as u64, &raw)?;
            }
            self.dirty[s] = false;
        }
        // free-cluster hint in FSInfo: mark unknown
        if self.fsinfo != 0 && self.fsinfo != 0xffff {
            d.read(self.part + self.fsinfo, &mut raw)?;
            if le32(&raw, 0) == 0x4161_5252 {
                raw[488..496].copy_from_slice(&[0xff; 8]);
                d.write(self.part + self.fsinfo, &raw)?;
            }
        }
        Ok(())
    }
}

fn short(name: &str) -> [u8; 11] {
    let mut out = [b' '; 11];
    let (base, ext) = name.split_once('.').unwrap_or((name, ""));
    for (i, c) in base.bytes().take(8).enumerate() {
        out[i] = c.to_ascii_uppercase();
    }
    for (i, c) in ext.bytes().take(3).enumerate() {
        out[8 + i] = c.to_ascii_uppercase();
    }
    out
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Replace one file's contents. The file must already be an AI-OS image.
fn replace(d: &mut Disk, fat: &mut Fat, dir: u32, entry_off: usize, old_first: u32, image: &[u8]) -> Result<(), String> {
    let cb = fat.cbytes();
    let need = image.len().div_ceil(cb);
    // 1. new data into free clusters
    let mut fresh = Vec::with_capacity(need);
    for c in 2..fat.clusters {
        if fresh.len() == need {
            break;
        }
        if fat.fat[c as usize] == 0 {
            fresh.push(c);
        }
    }
    if fresh.len() < need {
        return Err(format!("not enough free space on the EFI partition ({} clusters needed)", need));
    }
    for (i, &c) in fresh.iter().enumerate() {
        let mut b = vec![0u8; cb];
        let src = &image[i * cb..((i + 1) * cb).min(image.len())];
        b[..src.len()].copy_from_slice(src);
        d.write(fat.cluster_lba(c), &b)?;
    }
    // verify the data before anything points at it
    for (i, &c) in fresh.iter().enumerate() {
        let mut b = vec![0u8; cb];
        d.read(fat.cluster_lba(c), &mut b)?;
        let src = &image[i * cb..((i + 1) * cb).min(image.len())];
        if &b[..src.len()] != src {
            return Err("read-back mismatch in new data".into());
        }
    }
    // 2. chain them
    for w in fresh.windows(2) {
        fat.set(w[0], w[1]);
    }
    fat.set(*fresh.last().unwrap(), 0x0fff_ffff);
    fat.write_fat(d)?;
    // 3. switch the directory entry over
    let chain = fat.chain(dir);
    let ci = entry_off / cb;
    let lba = fat.cluster_lba(chain[ci]) + ((entry_off % cb) / 512) as u64;
    let mut s = vec![0u8; 512];
    d.read(lba, &mut s)?;
    let o = entry_off % 512;
    let first = fresh[0];
    s[o + 20..o + 22].copy_from_slice(&((first >> 16) as u16).to_le_bytes());
    s[o + 26..o + 28].copy_from_slice(&(first as u16).to_le_bytes());
    s[o + 28..o + 32].copy_from_slice(&(image.len() as u32).to_le_bytes());
    d.write(lba, &s)?;
    // 4. free the old clusters
    for c in fat.chain(old_first) {
        if !fresh.contains(&c) {
            fat.set(c, 0);
        }
    }
    fat.write_fat(d)?;
    d.flush()
}

/// Partition overview for diagnostics.
pub fn partitions() -> Vec<String> {
    let mut v = Vec::new();
    let mut disks = DISKS.lock();
    for d in disks.iter_mut() {
        match fat_partitions(d) {
            Ok(p) if p.is_empty() => v.push(format!("disk{}  no FAT/EFI partitions found", d.index)),
            Ok(p) => {
                for (start, len) in p {
                    let kind = match Fat::open(d, start) {
                        Ok(_) => String::from("FAT32"),
                        Err(e) => e,
                    };
                    v.push(format!("disk{}  partition at LBA {} ({} MB): {}", d.index, start, len / 2048, kind));
                }
            }
            Err(e) => v.push(format!("disk{}  {}", d.index, e)),
        }
    }
    v
}

/// AI-OS boot files found on the disks: (disk, partition LBA, path, size).
pub fn locate() -> Vec<(usize, u64, &'static str, u32)> {
    let mut out = Vec::new();
    let mut disks = DISKS.lock();
    for d in disks.iter_mut() {
        let Ok(parts) = fat_partitions(d) else { continue };
        for (part, _) in parts {
            let Ok(fat) = Fat::open(d, part) else { continue };
            for (path, dirs, file) in [("\\EFI\\BOOT\\BOOTX64.EFI", ["EFI", "BOOT"], "BOOTX64.EFI"), ("\\EFI\\AIOS\\AIOS.EFI", ["EFI", "AIOS"], "AIOS.EFI")] {
                let mut dir = fat.root;
                let mut ok = true;
                for name in dirs {
                    match fat.find(d, dir, &short(name)) {
                        Ok(Some((_, _, c, _))) => dir = c,
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if !ok {
                    continue;
                }
                if let Ok(Some((_, _, first, size))) = fat.find(d, dir, &short(file)) {
                    if let Ok(data) = fat.read_chain(d, first) {
                        if contains(&data[..(size as usize).min(data.len())], MARKER) {
                            out.push((d.index, part, path, size));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Write `image` over every AI-OS boot file on every disk. Returns what was
/// updated.
pub fn install(image: &[u8]) -> Result<Vec<String>, String> {
    crate::sys::kexec::validate(image).map_err(String::from)?;
    if !contains(image, MARKER) {
        return Err("image is not an AI-OS kernel".into());
    }
    let targets = locate();
    if targets.is_empty() {
        return Err("no AI-OS boot file found on any SATA disk".into());
    }
    let mut report = Vec::new();
    let mut disks = DISKS.lock();
    for (di, part, path, old_size) in targets {
        let d = disks.iter_mut().find(|d| d.index == di).ok_or("disk vanished")?;
        let mut fat = Fat::open(d, part)?;
        let dirs: [&str; 2] = if path.contains("AIOS\\AIOS") { ["EFI", "AIOS"] } else { ["EFI", "BOOT"] };
        let file = if path.contains("AIOS\\AIOS") { "AIOS.EFI" } else { "BOOTX64.EFI" };
        let mut dir = fat.root;
        for name in dirs {
            dir = fat.find(d, dir, &short(name))?.ok_or("directory vanished")?.2;
        }
        let (dcl, off, first, _) = fat.find(d, dir, &short(file))?.ok_or("file vanished")?;
        replace(d, &mut fat, dcl, off, first, image)?;
        // final check through a fresh view of the volume
        let fat2 = Fat::open(d, part)?;
        let (_, _, f2, sz2) = fat2.find(d, dir, &short(file))?.ok_or("file missing after write")?;
        let back = fat2.read_chain(d, f2)?;
        if sz2 as usize != image.len() || &back[..image.len()] != image {
            return Err(format!("{}: verification failed after write", path));
        }
        report.push(format!("disk{} {}: {} KB -> {} KB, verified", di, path, old_size / 1024, image.len() / 1024));
    }
    drop(disks);
    // the file layer caches FATs: they changed underneath it
    crate::fs::invalidate();
    Ok(report)
}
