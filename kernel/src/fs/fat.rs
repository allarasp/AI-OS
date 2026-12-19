//! FAT32 with long file names: directory listing, read, create, replace,
//! mkdir. The whole FAT is cached in memory; changed FAT sectors are written
//! back to every FAT copy.

use crate::drivers::ahci::Disk;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

const EOC: u32 = 0x0fff_ffff;

pub struct DirEnt {
    pub name: String,
    pub short: [u8; 11],
    pub dir: bool,
    pub first: u32,
    pub size: u32,
    pub mtime: (u16, u16),
    /// byte offset of the short entry within the directory's data
    pub off: usize,
    /// byte offset of its first long-name slot (== off without one)
    pub start: usize,
    pub attr: u8,
    pub ctime: (u16, u16),
}

pub struct Fat {
    part: u64,
    spc: u64,
    fat_start: u64,
    fat_secs: u64,
    nfats: u64,
    data_start: u64,
    root: u32,
    fat: Vec<u32>,
    dirty: Vec<bool>,
    next_free: u32,
    fsinfo: u64,
    fsinfo_stale: bool,
}

impl Fat {
    pub fn open(d: &mut Disk, part: u64) -> Result<Fat, String> {
        let mut b = vec![0u8; 512];
        d.read(part, &mut b)?;
        if le16(&b, 11) != 512 || b[510] != 0x55 || b[511] != 0xaa || le16(&b, 22) != 0 || le32(&b, 36) == 0 {
            return Err("not FAT32 with 512-byte sectors".into());
        }
        let spc = b[13] as u64;
        let reserved = le16(&b, 14) as u64;
        let nfats = b[16] as u64;
        let fat_secs = le32(&b, 36) as u64;
        let total = if le16(&b, 19) != 0 { le16(&b, 19) as u64 } else { le32(&b, 32) as u64 };
        let data_start = reserved + nfats * fat_secs;
        let clusters = ((total - data_start) / spc.max(1)) as usize + 2;
        let mut raw = vec![0u8; (fat_secs * 512) as usize];
        d.read(part + reserved, &mut raw)?;
        let n = clusters.min(raw.len() / 4);
        let fat = (0..n).map(|i| le32(&raw, i * 4) & 0x0fff_ffff).collect();
        Ok(Fat { part, spc, fat_start: reserved, fat_secs, nfats, data_start, root: le32(&b, 44), fat, dirty: vec![false; fat_secs as usize], next_free: 2, fsinfo: le16(&b, 48) as u64, fsinfo_stale: false })
    }

    /// Free space in MB, counted from the FAT held in memory.
    pub fn free_mb(&self) -> u64 {
        let free = self.fat.iter().skip(2).filter(|&&c| c == 0).count() as u64;
        free * self.cbytes() as u64 >> 20
    }

    pub fn label(&self, d: &mut Disk) -> Option<String> {
        let data = self.read_chain(d, self.root).ok()?;
        for e in data.chunks(32) {
            if e[0] == 0 {
                break;
            }
            if e[0] != 0xe5 && e[11] & 0x08 != 0 && e[11] != 0x0f {
                return Some(String::from_utf8_lossy(&e[0..11]).trim().into());
            }
        }
        None
    }

    fn cbytes(&self) -> usize {
        self.spc as usize * 512
    }
    fn lba(&self, c: u32) -> u64 {
        self.part + self.data_start + (c as u64 - 2) * self.spc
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
        let ch = self.chain(first);
        let mut out = vec![0u8; ch.len() * self.cbytes()];
        // read runs of contiguous clusters in one command
        let mut i = 0;
        while i < ch.len() {
            let mut j = i + 1;
            while j < ch.len() && ch[j] == ch[j - 1] + 1 && (j - i) * self.cbytes() < (1 << 20) {
                j += 1;
            }
            let cb = self.cbytes();
            d.read(self.lba(ch[i]), &mut out[i * cb..j * cb])?;
            i = j;
        }
        Ok(out)
    }
    fn alloc(&mut self, n: usize) -> Result<Vec<u32>, String> {
        let mut v = Vec::with_capacity(n);
        let len = self.fat.len() as u32;
        let mut c = self.next_free.max(2);
        let mut scanned = 0u32;
        while v.len() < n && scanned < len {
            if c >= len {
                c = 2;
            }
            if self.fat[c as usize] == 0 {
                v.push(c);
            }
            c += 1;
            scanned += 1;
        }
        if v.len() < n {
            return Err("the disk is full".into());
        }
        self.next_free = c;
        Ok(v)
    }
    fn flush_fat(&mut self, d: &mut Disk) -> Result<(), String> {
        let mut raw = vec![0u8; 512];
        // the FSInfo free-cluster hint becomes unknown (allowed by the spec)
        if !self.fsinfo_stale && self.fsinfo != 0 && self.fsinfo != 0xffff && self.dirty.iter().any(|&x| x) {
            d.read(self.part + self.fsinfo, &mut raw)?;
            if le32(&raw, 0) == 0x4161_5252 {
                raw[488..496].copy_from_slice(&[0xff; 8]);
                d.write(self.part + self.fsinfo, &raw)?;
            }
            self.fsinfo_stale = true;
        }
        for s in 0..self.fat_secs as usize {
            if !self.dirty[s] {
                continue;
            }
            d.read(self.part + self.fat_start + s as u64, &mut raw)?;
            for i in 0..128 {
                let c = s * 128 + i;
                if c < self.fat.len() {
                    let v = (le32(&raw, i * 4) & 0xf000_0000) | self.fat[c];
                    raw[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            for f in 0..self.nfats {
                d.write(self.part + self.fat_start + f * self.fat_secs + s as u64, &raw)?;
            }
            self.dirty[s] = false;
        }
        Ok(())
    }

    /// Write `data` into freshly allocated clusters; returns the chain.
    fn store(&mut self, d: &mut Disk, data: &[u8]) -> Result<Vec<u32>, String> {
        let cb = self.cbytes();
        let need = data.len().div_ceil(cb);
        let cl = self.alloc(need)?;
        for (i, &c) in cl.iter().enumerate() {
            let mut b = vec![0u8; cb];
            let src = &data[i * cb..((i + 1) * cb).min(data.len())];
            b[..src.len()].copy_from_slice(src);
            d.write(self.lba(c), &b)?;
        }
        for w in cl.windows(2) {
            self.set(w[0], w[1]);
        }
        if let Some(&l) = cl.last() {
            self.set(l, EOC);
        }
        Ok(cl)
    }

    pub fn entries(&self, d: &mut Disk, dir: u32) -> Result<Vec<DirEnt>, String> {
        let data = self.read_chain(d, dir)?;
        let mut out = Vec::new();
        let mut lfn: Vec<(u8, [u16; 13])> = Vec::new();
        let mut lfn_start = 0usize;
        for (k, e) in data.chunks(32).enumerate() {
            if e[0] == 0 {
                break;
            }
            if e[0] == 0xe5 {
                lfn.clear();
                continue;
            }
            if e[11] == 0x0f {
                let mut u = [0u16; 13];
                for (j, o) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30].iter().enumerate() {
                    u[j] = le16(e, *o);
                }
                if lfn.is_empty() {
                    lfn_start = k * 32;
                }
                lfn.push((e[0] & 0x1f, u));
                continue;
            }
            if e[11] & 0x08 != 0 {
                lfn.clear();
                continue; // volume label
            }
            let mut short = [0u8; 11];
            short.copy_from_slice(&e[0..11]);
            let start = if lfn.is_empty() { k * 32 } else { lfn_start };
            let name = if !lfn.is_empty() {
                lfn.sort_by_key(|l| l.0);
                let units: Vec<u16> = lfn.iter().flat_map(|l| l.1.iter().copied()).take_while(|&c| c != 0 && c != 0xffff).collect();
                String::from_utf16_lossy(&units)
            } else {
                let base = String::from_utf8_lossy(&e[0..8]).trim_end().to_string();
                let ext = String::from_utf8_lossy(&e[8..11]).trim_end().to_string();
                let lower = e[12];
                let base = if lower & 0x08 != 0 { base.to_ascii_lowercase() } else { base };
                let ext = if lower & 0x10 != 0 { ext.to_ascii_lowercase() } else { ext };
                if ext.is_empty() { base } else { alloc::format!("{}.{}", base, ext) }
            };
            lfn.clear();
            out.push(DirEnt {
                name,
                short,
                dir: e[11] & 0x10 != 0,
                first: (le16(e, 20) as u32) << 16 | le16(e, 26) as u32,
                size: le32(e, 28),
                mtime: (le16(e, 24), le16(e, 22)),
                off: k * 32,
                start,
                attr: e[11],
                ctime: (le16(e, 16), le16(e, 14)),
            });
        }
        Ok(out)
    }

    fn lookup(&self, d: &mut Disk, dir: u32, name: &str) -> Result<Option<DirEnt>, String> {
        Ok(self.entries(d, dir)?.into_iter().find(|e| e.name.eq_ignore_ascii_case(name)))
    }

    pub fn resolve_dir(&self, d: &mut Disk, path: &str) -> Result<u32, String> {
        let mut dir = self.root;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            let e = self.lookup(d, dir, part)?.ok_or_else(|| alloc::format!("{}: not found", part))?;
            if !e.dir {
                return Err(alloc::format!("{}: not a folder", part));
            }
            dir = if e.first == 0 { self.root } else { e.first };
        }
        Ok(dir)
    }

    fn split(path: &str) -> (&str, &str) {
        let p = path.trim_end_matches('/');
        match p.rfind('/') {
            Some(i) => (&p[..i], &p[i + 1..]),
            None => ("", p),
        }
    }

    pub fn read_file(&self, d: &mut Disk, path: &str) -> Result<Vec<u8>, String> {
        let (dirp, name) = Self::split(path);
        let dir = self.resolve_dir(d, dirp)?;
        let e = self.lookup(d, dir, name)?.ok_or("file not found")?;
        if e.dir {
            return Err("that is a folder".into());
        }
        let mut data = self.read_chain(d, e.first)?;
        data.truncate(e.size as usize);
        Ok(data)
    }

    /// File size in bytes.
    pub fn file_size(&self, d: &mut Disk, path: &str) -> Result<u64, String> {
        let (dirp, name) = Self::split(path);
        let dir = self.resolve_dir(d, dirp)?;
        let e = self.lookup(d, dir, name)?.ok_or("file not found")?;
        if e.dir {
            return Err("that is a folder".into());
        }
        Ok(e.size as u64)
    }

    /// Read `out.len()` bytes starting at byte `off` (clamped to the file);
    /// returns the number of bytes read. Lets big files (models) be read in
    /// pieces without holding the disk for seconds.
    pub fn read_range(&self, d: &mut Disk, path: &str, off: u64, out: &mut [u8]) -> Result<usize, String> {
        let (dirp, name) = Self::split(path);
        let dir = self.resolve_dir(d, dirp)?;
        let e = self.lookup(d, dir, name)?.ok_or("file not found")?;
        if e.dir {
            return Err("that is a folder".into());
        }
        let size = e.size as u64;
        if off >= size {
            return Ok(0);
        }
        let want = (out.len() as u64).min(size - off) as usize;
        let cb = self.cbytes();
        let ch = self.chain(e.first);
        let mut done = 0usize;
        let mut tmp = Vec::new();
        while done < want {
            let pos = off as usize + done;
            let ci = pos / cb;
            let within = pos % cb;
            if ci >= ch.len() {
                return Err("file shorter than its directory entry".into());
            }
            // extend over contiguous clusters (max 4 MiB per command)
            let mut cj = ci + 1;
            while cj < ch.len() && ch[cj] == ch[cj - 1] + 1 && (cj - ci) * cb < (4 << 20) && (cj - ci) * cb < within + (want - done) {
                cj += 1;
            }
            let span = (cj - ci) * cb;
            let take = (span - within).min(want - done);
            if within == 0 && take == span {
                d.read(self.lba(ch[ci]), &mut out[done..done + span])?;
            } else {
                tmp.resize(span, 0);
                d.read(self.lba(ch[ci]), &mut tmp)?;
                out[done..done + take].copy_from_slice(&tmp[within..within + take]);
            }
            done += take;
        }
        Ok(done)
    }

    /// Patch the short entry at `off` in directory `dir` (read-modify-write
    /// of one sector).
    fn patch_entry(&self, d: &mut Disk, dir: u32, off: usize, f: impl FnOnce(&mut [u8])) -> Result<(), String> {
        let cb = self.cbytes();
        let chain = self.chain(dir);
        let c = *chain.get(off / cb).ok_or("directory too short")?;
        let lba = self.lba(c) + ((off % cb) / 512) as u64;
        let mut s = vec![0u8; 512];
        d.read(lba, &mut s)?;
        f(&mut s[off % 512..off % 512 + 32]);
        d.write(lba, &s)
    }

    pub fn write_file(&mut self, d: &mut Disk, path: &str, data: &[u8]) -> Result<(), String> {
        let (dirp, name) = Self::split(path);
        if name.is_empty() {
            return Err("no file name".into());
        }
        let dir = self.resolve_dir(d, dirp)?;
        let now = super::dos_now();
        match self.lookup(d, dir, name)? {
            Some(e) if e.dir => Err("a folder with that name exists".into()),
            Some(e) => {
                let fresh = if data.is_empty() { Vec::new() } else { self.store(d, data)? };
                self.flush_fat(d)?;
                let first = fresh.first().copied().unwrap_or(0);
                self.patch_entry(d, dir, e.off, |x| {
                    x[20..22].copy_from_slice(&((first >> 16) as u16).to_le_bytes());
                    x[26..28].copy_from_slice(&(first as u16).to_le_bytes());
                    x[28..32].copy_from_slice(&(data.len() as u32).to_le_bytes());
                    x[22..24].copy_from_slice(&now.1.to_le_bytes());
                    x[24..26].copy_from_slice(&now.0.to_le_bytes());
                })?;
                for c in self.chain(e.first) {
                    if !fresh.contains(&c) {
                        self.set(c, 0);
                    }
                }
                self.flush_fat(d)?;
                d.flush()
            }
            None => {
                let fresh = if data.is_empty() { Vec::new() } else { self.store(d, data)? };
                self.flush_fat(d)?;
                self.add_entry(d, dir, name, 0x20, fresh.first().copied().unwrap_or(0), data.len() as u32, now)?;
                d.flush()
            }
        }
    }

    pub fn mkdir(&mut self, d: &mut Disk, path: &str) -> Result<(), String> {
        let (dirp, name) = Self::split(path);
        let parent = self.resolve_dir(d, dirp)?;
        if self.lookup(d, parent, name)?.is_some() {
            return Err("that name exists".into());
        }
        let now = super::dos_now();
        let c = self.alloc(1)?[0];
        self.set(c, EOC);
        let mut b = vec![0u8; self.cbytes()];
        let dot = |b: &mut [u8], n: &[u8; 11], cl: u32| {
            b[0..11].copy_from_slice(n);
            b[11] = 0x10;
            b[20..22].copy_from_slice(&((cl >> 16) as u16).to_le_bytes());
            b[26..28].copy_from_slice(&(cl as u16).to_le_bytes());
            b[22..24].copy_from_slice(&now.1.to_le_bytes());
            b[24..26].copy_from_slice(&now.0.to_le_bytes());
        };
        dot(&mut b[0..32], b".          ", c);
        dot(&mut b[32..64], b"..         ", if parent == self.root { 0 } else { parent });
        d.write(self.lba(c), &b)?;
        self.flush_fat(d)?;
        self.add_entry(d, parent, name, 0x10, c, 0, now)?;
        d.flush()
    }

    /// Add a directory entry (long name + 8.3 alias), growing the
    /// directory by a cluster if it is full.
    fn add_entry(&mut self, d: &mut Disk, dir: u32, name: &str, attr: u8, first: u32, size: u32, now: (u16, u16)) -> Result<(), String> {
        if name.len() > 255 || name.contains(|c: char| "\\/:*?\"<>|".contains(c) || (c as u32) < 32) {
            return Err("invalid file name".into());
        }
        let existing = self.entries(d, dir)?;
        let short = short_alias(name, &existing);
        let units: Vec<u16> = name.encode_utf16().collect();
        let nlfn = units.len().div_ceil(13);
        let need = nlfn + 1;
        let cb = self.cbytes();
        // find `need` consecutive free slots
        let mut data = self.read_chain(d, dir)?;
        let slots = data.len() / 32;
        let mut start = None;
        let mut run = 0;
        for k in 0..slots {
            let b0 = data[k * 32];
            if b0 == 0 || b0 == 0xe5 {
                run += 1;
                if run == need {
                    start = Some(k + 1 - need);
                    break;
                }
            } else {
                run = 0;
            }
        }
        let start = match start {
            Some(s) => s,
            None => {
                // extend the directory with a zeroed cluster
                let c = self.alloc(1)?[0];
                d.write(self.lba(c), &vec![0u8; cb])?;
                let last = *self.chain(dir).last().ok_or("bad directory")?;
                self.set(c, EOC);
                self.set(last, c);
                self.flush_fat(d)?;
                let s = slots - run;
                data.extend(core::iter::repeat_n(0u8, cb));
                s
            }
        };
        let sum = short.iter().fold(0u8, |s, &c| s.rotate_right(1).wrapping_add(c));
        for k in 0..nlfn {
            let ord = (nlfn - k) as u8;
            let e = &mut data[(start + k) * 32..(start + k + 1) * 32];
            e.fill(0);
            e[0] = ord | if k == 0 { 0x40 } else { 0 };
            e[11] = 0x0f;
            e[13] = sum;
            let base = (ord as usize - 1) * 13;
            for (j, o) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30].iter().enumerate() {
                let u = match units.get(base + j) {
                    Some(&u) => u,
                    None if base + j == units.len() => 0,
                    None => 0xffff,
                };
                e[*o..*o + 2].copy_from_slice(&u.to_le_bytes());
            }
        }
        {
            let e = &mut data[(start + nlfn) * 32..(start + nlfn + 1) * 32];
            e.fill(0);
            e[0..11].copy_from_slice(&short);
            e[11] = attr;
            e[14..16].copy_from_slice(&now.1.to_le_bytes());
            e[16..18].copy_from_slice(&now.0.to_le_bytes());
            e[18..20].copy_from_slice(&now.0.to_le_bytes());
            e[20..22].copy_from_slice(&((first >> 16) as u16).to_le_bytes());
            e[22..24].copy_from_slice(&now.1.to_le_bytes());
            e[24..26].copy_from_slice(&now.0.to_le_bytes());
            e[26..28].copy_from_slice(&(first as u16).to_le_bytes());
            e[28..32].copy_from_slice(&size.to_le_bytes());
        }
        // write back only the sectors that changed
        let chain = self.chain(dir);
        let (a, b) = (start * 32 / 512, ((start + need) * 32).div_ceil(512));
        for s in a..b {
            let off = s * 512;
            let c = chain[off / cb];
            d.write(self.lba(c) + ((off % cb) / 512) as u64, &data[off..off + 512])?;
        }
        Ok(())
    }
}

impl Fat {
    /// Mark a directory entry (and its long-name slots) deleted.
    fn remove_entry(&self, d: &mut Disk, dir: u32, e: &DirEnt) -> Result<(), String> {
        let mut off = e.start;
        while off <= e.off {
            self.patch_entry(d, dir, off, |x| x[0] = 0xe5)?;
            off += 32;
        }
        Ok(())
    }

    fn lookup_path(&self, d: &mut Disk, path: &str) -> Result<(u32, DirEnt), String> {
        let (dirp, name) = Self::split(path);
        let dir = self.resolve_dir(d, dirp)?;
        let e = self.lookup(d, dir, name)?.ok_or_else(|| alloc::format!("{}: not found", name))?;
        Ok((dir, e))
    }

    /// Delete a file, or a folder with everything in it.
    pub fn delete(&mut self, d: &mut Disk, path: &str) -> Result<(), String> {
        let (dir, e) = self.lookup_path(d, path)?;
        if e.dir {
            if e.first == 0 || e.first == self.root {
                return Err("cannot delete the root".into());
            }
            for c in self.entries(d, e.first)? {
                if c.name == "." || c.name == ".." {
                    continue;
                }
                self.delete(d, &alloc::format!("{}/{}", path.trim_end_matches('/'), c.name))?;
            }
        }
        self.remove_entry(d, dir, &e)?;
        for c in self.chain(e.first) {
            self.set(c, 0);
        }
        self.flush_fat(d)?;
        d.flush()
    }

    /// Rename and/or move within the volume (same clusters, new entry).
    pub fn rename(&mut self, d: &mut Disk, from: &str, to: &str) -> Result<(), String> {
        let (sdir, e) = self.lookup_path(d, from)?;
        let (tdirp, tname) = Self::split(to);
        let tdir = self.resolve_dir(d, tdirp)?;
        if self.lookup(d, tdir, tname)?.is_some() {
            return Err(alloc::format!("{} already exists", tname));
        }
        if e.dir {
            // a folder cannot move into itself
            let mut p = tdir;
            for _ in 0..64 {
                if p == e.first {
                    return Err("cannot move a folder into itself".into());
                }
                if p == self.root {
                    break;
                }
                match self.lookup(d, p, "..")? {
                    Some(up) => p = if up.first == 0 { self.root } else { up.first },
                    None => break,
                }
            }
        }
        self.add_entry(d, tdir, tname, e.attr & 0x3f, e.first, e.size, e.mtime)?;
        self.remove_entry(d, sdir, &e)?;
        if e.dir && sdir != tdir {
            // fix the moved folder's ".." entry
            if let Some(dd) = self.lookup(d, e.first, "..")? {
                let parent = if tdir == self.root { 0 } else { tdir };
                self.patch_entry(d, e.first, dd.off, |x| {
                    x[20..22].copy_from_slice(&((parent >> 16) as u16).to_le_bytes());
                    x[26..28].copy_from_slice(&(parent as u16).to_le_bytes());
                })?;
            }
        }
        self.flush_fat(d)?;
        d.flush()
    }

    /// Copy a file or folder (recursively) to `to`.
    pub fn copy(&mut self, d: &mut Disk, from: &str, to: &str) -> Result<(), String> {
        let (_, e) = self.lookup_path(d, from)?;
        if e.dir {
            self.mkdir(d, to)?;
            for c in self.entries(d, e.first)? {
                if c.name == "." || c.name == ".." {
                    continue;
                }
                self.copy(d, &alloc::format!("{}/{}", from.trim_end_matches('/'), c.name), &alloc::format!("{}/{}", to.trim_end_matches('/'), c.name))?;
            }
            Ok(())
        } else {
            let data = self.read_file(d, from)?;
            self.write_file(d, to, &data)
        }
    }
}

/// An 8.3 alias unique within the directory: NAME~N.EXT
fn short_alias(name: &str, existing: &[DirEnt]) -> [u8; 11] {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    };
    let clean = |s: &str, n: usize| -> Vec<u8> { s.bytes().filter(|c| c.is_ascii_alphanumeric() || b"$%'-_@~`!(){}^#&".contains(c)).map(|c| c.to_ascii_uppercase()).take(n).collect() };
    let base = clean(stem, 8);
    let ext = clean(ext, 3);
    let mut out = [b' '; 11];
    for (i, c) in ext.iter().enumerate() {
        out[8 + i] = *c;
    }
    for n in 1..999_999u32 {
        let tail = alloc::format!("~{}", n);
        let keep = (8 - tail.len()).min(base.len());
        let mut s = [b' '; 11];
        s[8..].copy_from_slice(&out[8..]);
        let base = if base.is_empty() { b"FILE".to_vec() } else { base.clone() };
        let keep = keep.min(base.len());
        s[..keep].copy_from_slice(&base[..keep]);
        s[keep..keep + tail.len()].copy_from_slice(tail.as_bytes());
        if !existing.iter().any(|e| e.short == s) {
            return s;
        }
    }
    out
}

use alloc::string::ToString;
