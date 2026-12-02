//! Installer: runs in the firmware phase, before AI-OS takes over, so it can
//! use the firmware's own (machine-proven) disk, FAT and keyboard drivers.
//!
//! Booted from removable media with a fixed disk present, AI-OS offers to
//! install itself:
//!   A) alongside an existing OS: copy into the existing EFI system
//!      partition and add a UEFI boot entry (non-destructive)
//!   E) erase the disk: new GPT + 512 MiB FAT32 EFI system partition
//!      (the rest stays free for AI-OS data), requires typing ERASE

use crate::uefi::*;
use core::fmt::Write;
use core::ptr;

struct Buf {
    b: [u8; 256],
    n: usize,
}
impl Write for Buf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &c in s.as_bytes() {
            if self.n < self.b.len() {
                self.b[self.n] = c;
                self.n += 1;
            }
        }
        Ok(())
    }
}

macro_rules! say {
    ($fw:expr, $($t:tt)*) => {{
        let mut b = Buf { b: [0; 256], n: 0 };
        let _ = write!(b, $($t)*);
        $fw.print(core::str::from_utf8(&b.b[..b.n]).unwrap_or(""));
    }};
}

const WHITE: usize = 0x0f;
const GRAY: usize = 0x07;
const CYAN: usize = 0x0b;
const YELLOW: usize = 0x0e;
const RED: usize = 0x0c;
const GREEN: usize = 0x0a;

const ESP_TYPE: [u8; 16] = [0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b];

/// Device path bytes up to (not including) the end node.
fn dp_bytes(fw: &Firmware, h: Handle) -> &'static [u8] {
    let Some(p) = fw.proto::<u8>(h, &DEVICE_PATH_GUID) else { return &[] };
    unsafe {
        let mut q = p;
        loop {
            let ty = *q;
            let len = u16::from_le_bytes([*q.add(2), *q.add(3)]) as usize;
            if ty == 0x7f || len < 4 {
                break;
            }
            q = q.add(len);
        }
        core::slice::from_raw_parts(p, q.offset_from(p) as usize)
    }
}

fn bus_kind(dp: &[u8]) -> &'static str {
    let mut i = 0;
    let mut kind = "disk";
    while i + 4 <= dp.len() {
        let (ty, sub) = (dp[i], dp[i + 1]);
        let len = u16::from_le_bytes([dp[i + 2], dp[i + 3]]) as usize;
        if ty == 3 {
            kind = match sub {
                0x17 => "NVMe SSD",
                0x12 => "SATA disk",
                0x05 => "USB disk",
                0x02 | 0x01 => "SCSI disk",
                _ => kind,
            };
        }
        if len < 4 {
            break;
        }
        i += len;
    }
    kind
}

struct Disk {
    h: Handle,
    bio: *mut BlockIo,
    bytes: u64,
}

fn disks(fw: &Firmware, out: &mut [Option<Disk>; 8]) -> usize {
    let boot_dp = dp_bytes(fw, fw.boot_device());
    let mut n = 0;
    for &h in fw.handles(&BLOCK_IO_GUID) {
        let Some(bio) = fw.proto::<BlockIo>(h, &BLOCK_IO_GUID) else { continue };
        let m = unsafe { &*(*bio).media };
        if m.logical_partition != 0 || m.present == 0 || m.read_only != 0 || m.removable != 0 {
            continue;
        }
        let bytes = (m.last_block + 1) * m.block_size as u64;
        if bytes < (1 << 30) {
            continue;
        }
        let dp = dp_bytes(fw, h);
        if !dp.is_empty() && boot_dp.starts_with(dp) {
            continue; // the medium we booted from
        }
        if n < out.len() {
            out[n] = Some(Disk { h, bio, bytes });
            n += 1;
        }
    }
    n
}

/// Find a mounted FAT volume on `disk` that has an \EFI directory.
fn esp_on(fw: &Firmware, disk: Handle) -> Option<Handle> {
    let ddp = dp_bytes(fw, disk);
    for &h in fw.handles(&SIMPLE_FS_GUID) {
        let dp = dp_bytes(fw, h);
        if ddp.is_empty() || !dp.starts_with(ddp) || dp.len() == ddp.len() {
            continue;
        }
        let Some(fs) = fw.proto::<SimpleFs>(h, &SIMPLE_FS_GUID) else { continue };
        unsafe {
            let mut root: *mut File = ptr::null_mut();
            if ((*fs).open_volume)(fs, &mut root) != SUCCESS {
                continue;
            }
            let name: [u16; 8] = ucs2("\\EFI");
            let mut d: *mut File = ptr::null_mut();
            let ok = ((*root).open)(root, &mut d, name.as_ptr(), 1, 0) == SUCCESS;
            if ok {
                ((*d).close)(d);
            }
            ((*root).close)(root);
            if ok {
                return Some(h);
            }
        }
    }
    None
}

fn wait_key(fw: &Firmware) -> InputKey {
    loop {
        if let Some(k) = fw.key() {
            return k;
        }
        fw.stall_ms(10);
    }
}

fn read_line(fw: &Firmware, buf: &mut [u8; 16]) -> usize {
    let mut n = 0;
    loop {
        let k = wait_key(fw);
        match k.unicode {
            13 | 10 => {
                fw.print("\n");
                return n;
            }
            8 if n > 0 => {
                n -= 1;
                fw.print("\u{8} \u{8}");
            }
            c if (0x20..0x7f).contains(&c) && n < buf.len() => {
                buf[n] = c as u8;
                n += 1;
                let s = [c as u8];
                fw.print(core::str::from_utf8(&s).unwrap_or(""));
            }
            _ => {
                if k.scan == 0x17 {
                    return 0; // Esc
                }
            }
        }
    }
}

/// Called from efi_main. Returns normally to continue booting AI-OS.
pub fn offer(fw: &Firmware) {
    // Only when booted from removable media (USB stick / DVD).
    let Some(bbio) = fw.proto::<BlockIo>(fw.boot_device(), &BLOCK_IO_GUID) else { return };
    if unsafe { (*(*bbio).media).removable } == 0 {
        return;
    }
    let mut list: [Option<Disk>; 8] = Default::default();
    let n = disks(fw, &mut list);
    if n == 0 {
        return;
    }
    fw.color(CYAN);
    fw.print("\nAI-OS installer: ");
    fw.color(GRAY);
    fw.print("press I to install AI-OS on this computer's disk, any other key or wait 5 s to just start it.\n");
    let mut chosen = false;
    for _ in 0..500 {
        if let Some(k) = fw.key() {
            chosen = k.unicode == b'i' as u16 || k.unicode == b'I' as u16;
            break;
        }
        fw.stall_ms(10);
    }
    if !chosen {
        return;
    }
    fw.clear();
    fw.color(WHITE);
    fw.print("AI-OS installer\n===============\n\n");
    fw.color(GRAY);
    for (i, d) in list.iter().take(n).enumerate() {
        let d = d.as_ref().unwrap();
        let gb = d.bytes / 1_000_000_000;
        let esp = esp_on(fw, d.h).is_some();
        say!(fw, "  {}) {} {} GB{}\n", i + 1, bus_kind(dp_bytes(fw, d.h)), gb, if esp { "  (has an EFI system partition)" } else { "" });
    }
    fw.print("\nChoose a disk number (Esc to cancel): ");
    let k = wait_key(fw);
    let idx = (k.unicode as usize).wrapping_sub('1' as usize);
    if idx >= n {
        fw.print("\ncancelled\n");
        return;
    }
    let disk = list[idx].take().unwrap();
    say!(fw, "{}\n\n", idx + 1);
    let esp = esp_on(fw, disk.h);
    if esp.is_some() {
        fw.print("  A) Add AI-OS alongside what is installed (keeps all data, adds a boot entry)\n");
    }
    fw.color(RED);
    fw.print("  E) Erase the WHOLE disk and install AI-OS\n");
    fw.color(GRAY);
    fw.print("\nChoice (Esc to cancel): ");
    let c = wait_key(fw).unicode as u8;
    say!(fw, "{}\n", c as char);
    let target = match c {
        b'a' | b'A' if esp.is_some() => esp,
        b'e' | b'E' => {
            fw.color(YELLOW);
            fw.print("\nEverything on this disk will be destroyed. Type ERASE and press Enter: ");
            fw.color(GRAY);
            let mut b = [0u8; 16];
            let len = read_line(fw, &mut b);
            if &b[..len] != b"ERASE" {
                fw.print("not confirmed; nothing was changed\n");
                fw.stall_ms(1500);
                return;
            }
            match erase_and_format(fw, &disk) {
                Ok(h) => Some(h),
                Err(e) => {
                    fw.color(RED);
                    say!(fw, "\nInstallation failed: {}\n", e);
                    fw.color(GRAY);
                    fw.print("Press any key to start AI-OS from the USB drive.\n");
                    wait_key(fw);
                    return;
                }
            }
        }
        _ => {
            fw.print("cancelled\n");
            return;
        }
    };
    let Some(fs_handle) = target else { return };
    match copy_and_register(fw, fs_handle, c == b'e' || c == b'E') {
        Ok(num) => {
            fw.color(GREEN);
            say!(fw, "\nAI-OS is installed (boot entry Boot{:04X}).\n", num);
            fw.color(GRAY);
            fw.print("Remove the USB drive and press any key to restart into AI-OS.\n");
            wait_key(fw);
            unsafe { ((*(*fw.st).runtime).reset_system)(0, SUCCESS, 0, ptr::null()) };
        }
        Err(e) => {
            fw.color(RED);
            say!(fw, "\nCopying failed: {}\n", e);
            fw.color(GRAY);
            fw.print("Press any key to start AI-OS from the USB drive.\n");
            wait_key(fw);
        }
    }
}

fn pages(fw: &Firmware, bytes: usize) -> Result<&'static mut [u8], &'static str> {
    let n = bytes.div_ceil(4096);
    let mut a = 0u64;
    if (fw.bs().allocate_pages)(0, memtype::LOADER_DATA, n, &mut a) != SUCCESS {
        return Err("out of memory");
    }
    let s = unsafe { core::slice::from_raw_parts_mut(a as *mut u8, n * 4096) };
    s.fill(0);
    Ok(s)
}

fn guid_bytes(seed: u64) -> [u8; 16] {
    let mut g = [0u8; 16];
    let mut x = seed ^ crate::arch::rdtsc();
    for b in g.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = x as u8;
    }
    g[7] = (g[7] & 0x0f) | 0x40; // version 4
    g[8] = (g[8] & 0x3f) | 0x80;
    g
}

fn rand_seed() -> u64 {
    let mut v = 0u64;
    if crate::arch::cpuid::cpuid(1, 0).ecx & (1 << 30) != 0 {
        unsafe { core::arch::x86_64::_rdrand64_step(&mut v) };
    }
    v ^ crate::arch::rdtsc()
}

fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

fn write(bio: *mut BlockIo, lba: u64, data: &[u8]) -> Result<(), &'static str> {
    let m = unsafe { &*(*bio).media };
    if unsafe { ((*bio).write_blocks)(bio, m.media_id, lba, data.len(), data.as_ptr()) } != SUCCESS {
        return Err("disk write failed");
    }
    Ok(())
}

/// Write a GPT with one 512 MiB EFI system partition and format it FAT32.
/// Returns the SimpleFileSystem handle of the new partition.
fn erase_and_format(fw: &Firmware, d: &Disk) -> Result<Handle, &'static str> {
    let m = unsafe { &*(*d.bio).media };
    let bs = m.block_size as u64;
    if bs != 512 && bs != 4096 {
        return Err("unsupported sector size");
    }
    let last = m.last_block;
    let ent_bytes = 128 * 128u64;
    let ent_secs = ent_bytes / bs;
    let start = (1 << 20) / bs;
    let secs = (512 << 20) / bs;
    let end = start + secs - 1;
    if end + ent_secs + 2 >= last {
        return Err("disk too small");
    }
    fw.print("\nWriting partition table... ");
    let blk = pages(fw, 64 * 1024)?;
    let seed = rand_seed();

    // protective MBR
    let mbr = &mut blk[..bs as usize];
    mbr.fill(0);
    mbr[446 + 1] = 0x00;
    mbr[446 + 2] = 0x02;
    mbr[446 + 4] = 0xee;
    mbr[446 + 5] = 0xff;
    mbr[446 + 6] = 0xff;
    mbr[446 + 7] = 0xff;
    put32(mbr, 446 + 8, 1);
    put32(mbr, 446 + 12, last.min(0xffff_ffff) as u32);
    mbr[510] = 0x55;
    mbr[511] = 0xaa;
    write(d.bio, 0, mbr)?;

    // partition entries
    let ents = pages(fw, ent_bytes as usize)?;
    let ents = &mut ents[..ent_bytes as usize];
    ents[..16].copy_from_slice(&ESP_TYPE);
    ents[16..32].copy_from_slice(&guid_bytes(seed));
    put64(ents, 32, start);
    put64(ents, 40, end);
    for (i, c) in "EFI System (AI-OS)".encode_utf16().enumerate() {
        put16(ents, 56 + i * 2, c);
    }
    let ent_crc = fw.crc32(ents);
    let disk_guid = guid_bytes(seed.rotate_left(17));
    let header = |me: u64, alt: u64, ents_lba: u64, out: &mut [u8]| {
        out.fill(0);
        out[..8].copy_from_slice(b"EFI PART");
        put32(out, 8, 0x0001_0000);
        put32(out, 12, 92);
        put64(out, 24, me);
        put64(out, 32, alt);
        put64(out, 40, 2 + ent_secs);
        put64(out, 48, last - 1 - ent_secs);
        out[56..72].copy_from_slice(&disk_guid);
        put64(out, 72, ents_lba);
        put32(out, 80, 128);
        put32(out, 84, 128);
        put32(out, 88, ent_crc);
    };
    let hb = &mut blk[..bs as usize];
    header(1, last, 2, hb);
    let c = fw.crc32(&hb[..92]);
    put32(hb, 16, c);
    write(d.bio, 1, hb)?;
    write(d.bio, 2, ents)?;
    write(d.bio, last - ent_secs, ents)?;
    let hb = &mut blk[..bs as usize];
    header(last, 1, last - ent_secs, hb);
    let c = fw.crc32(&hb[..92]);
    put32(hb, 16, c);
    write(d.bio, last, hb)?;
    fw.print("ok\nFormatting FAT32... ");

    // FAT32 inside the partition
    let spc = (4096 / bs) as u32; // 4 KiB clusters
    let reserved = 32u32;
    let total = secs as u32;
    let fatsz = (((total - reserved) / spc + 2) * 4).div_ceil(bs as u32);
    let bootsec = &mut blk[..bs as usize];
    bootsec.fill(0);
    bootsec[..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
    bootsec[3..11].copy_from_slice(b"AIOS    ");
    put16(bootsec, 11, bs as u16);
    bootsec[13] = spc as u8;
    put16(bootsec, 14, reserved as u16);
    bootsec[16] = 2;
    bootsec[21] = 0xf8;
    put16(bootsec, 24, 63);
    put16(bootsec, 26, 255);
    put32(bootsec, 28, start as u32);
    put32(bootsec, 32, total);
    put32(bootsec, 36, fatsz);
    put32(bootsec, 44, 2); // root cluster
    put16(bootsec, 48, 1); // FSInfo
    put16(bootsec, 50, 6); // backup boot sector
    bootsec[64] = 0x80;
    bootsec[66] = 0x29;
    put32(bootsec, 67, seed as u32);
    bootsec[71..82].copy_from_slice(b"AI-OS      ");
    bootsec[82..90].copy_from_slice(b"FAT32   ");
    bootsec[bs as usize - 2] = 0x55;
    bootsec[bs as usize - 1] = 0xaa;
    // (512-byte signature position is fixed at 510 for 512-byte sectors;
    // for 4K sectors write it there too)
    bootsec[510] = 0x55;
    bootsec[511] = 0xaa;
    write(d.bio, start, bootsec)?;
    write(d.bio, start + 6, bootsec)?;
    let fsinfo = &mut blk[..bs as usize];
    fsinfo.fill(0);
    put32(fsinfo, 0, 0x4161_5252);
    put32(fsinfo, 484, 0x6141_7272);
    put32(fsinfo, 488, 0xffff_ffff);
    put32(fsinfo, 492, 0xffff_ffff);
    put32(fsinfo, 508, 0xaa55_0000);
    write(d.bio, start + 1, fsinfo)?;
    write(d.bio, start + 7, fsinfo)?;

    // FATs + root cluster: zero them, then set the first entries
    let zero = pages(fw, 64 * 1024)?;
    let chunk = (64 * 1024 / bs) as u64;
    let fat_start = start + reserved as u64;
    let zero_end = fat_start + 2 * fatsz as u64 + spc as u64;
    let mut lba = fat_start;
    while lba < zero_end {
        let n = chunk.min(zero_end - lba);
        write(d.bio, lba, &zero[..(n * bs) as usize])?;
        lba += n;
    }
    let f0 = &mut blk[..bs as usize];
    f0.fill(0);
    put32(f0, 0, 0x0fff_fff8);
    put32(f0, 4, 0x0fff_ffff);
    put32(f0, 8, 0x0fff_ffff);
    write(d.bio, fat_start, f0)?;
    write(d.bio, fat_start + fatsz as u64, f0)?;
    unsafe { ((*d.bio).flush_blocks)(d.bio) };
    fw.print("ok\nMounting... ");

    // let the firmware rescan partitions and mount the new FAT volume
    (fw.bs().disconnect_controller)(d.h, ptr::null_mut(), ptr::null_mut());
    (fw.bs().connect_controller)(d.h, ptr::null(), ptr::null(), true);
    let ddp = dp_bytes(fw, d.h);
    for &h in fw.handles(&SIMPLE_FS_GUID) {
        let dp = dp_bytes(fw, h);
        if !ddp.is_empty() && dp.starts_with(ddp) && dp.len() > ddp.len() {
            fw.print("ok\n");
            return Ok(h);
        }
    }
    Err("the new partition could not be mounted")
}

unsafe fn open(dir: *mut File, path: &str, create: bool, is_dir: bool) -> Result<*mut File, &'static str> {
    let name: [u16; 64] = ucs2(path);
    let mut f: *mut File = ptr::null_mut();
    let mode = if create { 0x8000_0000_0000_0003 } else { 1 };
    if ((*dir).open)(dir, &mut f, name.as_ptr(), mode, if is_dir { 0x10 } else { 0 }) != SUCCESS {
        return Err("cannot open or create a file on the target");
    }
    Ok(f)
}

unsafe fn write_file(root: *mut File, path: &str, data: &[u8]) -> Result<(), &'static str> {
    // replace any existing file
    if let Ok(f) = open(root, path, false, false) {
        ((*f).delete)(f);
    }
    let f = open(root, path, true, false)?;
    let mut n = data.len();
    let st = ((*f).write)(f, &mut n, data.as_ptr());
    ((*f).close)(f);
    if st != SUCCESS || n != data.len() {
        return Err("write to the target failed (disk full?)");
    }
    Ok(())
}

fn copy_and_register(fw: &Firmware, fs_h: Handle, fallback_path: bool) -> Result<u16, &'static str> {
    fw.print("Copying AI-OS... ");
    let img = fw.alloc(16 << 20).ok_or("out of memory")?;
    let n = fw.read_boot_file("\\EFI\\BOOT\\BOOTX64.EFI", img).ok_or("cannot read the AI-OS image from the boot drive")?;
    let cfg = fw.alloc(4096).ok_or("out of memory")?;
    let cn = fw.read_boot_file("\\aios\\config", cfg).unwrap_or(0);
    let fs = fw.proto::<SimpleFs>(fs_h, &SIMPLE_FS_GUID).ok_or("target is not a file system")?;
    unsafe {
        let mut root: *mut File = ptr::null_mut();
        if ((*fs).open_volume)(fs, &mut root) != SUCCESS {
            return Err("cannot open the target volume");
        }
        for d in ["\\EFI", "\\EFI\\AIOS", "\\EFI\\BOOT"] {
            if d == "\\EFI\\BOOT" && !fallback_path {
                continue;
            }
            let h = open(root, d, true, true)?;
            ((*h).close)(h);
        }
        write_file(root, "\\EFI\\AIOS\\AIOS.EFI", &img[..n])?;
        if cn > 0 {
            write_file(root, "\\EFI\\AIOS\\config", &cfg[..cn])?;
        }
        if fallback_path {
            // the removable-media fallback path makes the disk bootable even
            // if the firmware forgets our NVRAM boot entry
            write_file(root, "\\EFI\\BOOT\\BOOTX64.EFI", &img[..n])?;
        }
        ((*root).close)(root);
    }
    fw.print("ok\nAdding boot entry... ");

    // EFI_LOAD_OPTION: attrs, path length, description, device path
    let opt = fw.alloc(1024).ok_or("out of memory")?;
    let dp = dp_bytes(fw, fs_h);
    let file = "\\EFI\\AIOS\\AIOS.EFI";
    let file_node_len = 4 + (file.len() + 1) * 2;
    let path_len = dp.len() + file_node_len + 4;
    let mut o = 0;
    put32(opt, 0, 1); // LOAD_OPTION_ACTIVE
    put16(opt, 4, path_len as u16);
    o += 6;
    for c in "AI-OS".encode_utf16().chain(core::iter::once(0)) {
        put16(opt, o, c);
        o += 2;
    }
    opt[o..o + dp.len()].copy_from_slice(dp);
    o += dp.len();
    opt[o] = 4;
    opt[o + 1] = 4;
    put16(opt, o + 2, file_node_len as u16);
    o += 4;
    for c in file.encode_utf16().chain(core::iter::once(0)) {
        put16(opt, o, c);
        o += 2;
    }
    opt[o..o + 4].copy_from_slice(&[0x7f, 0xff, 4, 0]);
    o += 4;

    let rt = unsafe { &*(*fw.st).runtime };
    // reuse an existing "AI-OS" entry, else take the first free number
    let mut num = None;
    let mut buf = [0u8; 512];
    for i in 0..0x100u16 {
        let name = boot_name(i);
        let mut size = buf.len();
        let mut attr = 0;
        let st = (rt.get_variable)(name.as_ptr(), &GLOBAL_VAR_GUID, &mut attr, &mut size, buf.as_mut_ptr());
        if st == SUCCESS {
            let desc: [u16; 6] = [b'A' as u16, b'I' as u16, b'-' as u16, b'O' as u16, b'S' as u16, 0];
            let same = size >= 18 && (0..6).all(|k| u16::from_le_bytes([buf[6 + k * 2], buf[7 + k * 2]]) == desc[k]);
            if same {
                num = Some(i);
                break;
            }
        } else if st == NOT_FOUND && num.is_none() {
            num = Some(i);
        }
    }
    let num = num.ok_or("no free boot entry")?;
    let name = boot_name(num);
    if (rt.set_variable)(name.as_ptr(), &GLOBAL_VAR_GUID, 7, o, opt.as_ptr()) != SUCCESS {
        return Err("the firmware refused the boot entry");
    }
    // BootOrder: put AI-OS first
    let bo: [u16; 16] = ucs2("BootOrder");
    let mut order = [0u8; 256];
    let mut size = order.len();
    let mut attr = 0;
    if (rt.get_variable)(bo.as_ptr(), &GLOBAL_VAR_GUID, &mut attr, &mut size, order.as_mut_ptr()) != SUCCESS {
        size = 0;
    }
    let mut new = [0u8; 258];
    put16(&mut new, 0, num);
    let mut k = 2;
    for i in (0..size).step_by(2) {
        let v = u16::from_le_bytes([order[i], order[i + 1]]);
        if v != num && k + 2 <= new.len() {
            put16(&mut new, k, v);
            k += 2;
        }
    }
    (rt.set_variable)(bo.as_ptr(), &GLOBAL_VAR_GUID, 7, k, new.as_ptr());
    fw.print("ok\n");
    Ok(num)
}

fn boot_name(n: u16) -> [u16; 9] {
    let hex = b"0123456789ABCDEF";
    let mut s = [0u16; 9];
    for (i, c) in "Boot".bytes().enumerate() {
        s[i] = c as u16;
    }
    for i in 0..4 {
        s[4 + i] = hex[((n >> (12 - 4 * i)) & 0xf) as usize] as u16;
    }
    s
}
