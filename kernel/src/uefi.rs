//! Minimal, hand-written UEFI bindings.
//!
//! AI-OS uses the firmware for exactly one thing: getting loaded and handing
//! over a description of the machine. Everything here runs in the "firmware
//! phase" before `ExitBootServices`; afterwards only `RuntimeServices`
//! (variables, reset) are touched.

#![allow(dead_code)]

use core::ffi::c_void;
use core::ptr;

pub type Handle = *mut c_void;
pub type Status = usize;
pub const SUCCESS: Status = 0;
const ERR: usize = 1 << 63;
pub const BUFFER_TOO_SMALL: Status = ERR | 5;
pub const NOT_FOUND: Status = ERR | 14;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

pub const GOP_GUID: Guid = Guid(0x9042a9de, 0x23dc, 0x4a38, [0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a]);
pub const EDID_ACTIVE_GUID: Guid = Guid(0xbd8c1056, 0x9f36, 0x44ec, [0x92, 0xa8, 0xa6, 0x33, 0x7f, 0x81, 0x79, 0x86]);
pub const EDID_DISCOVERED_GUID: Guid = Guid(0x1c0c34f6, 0xd380, 0x41fa, [0xa0, 0x49, 0x8a, 0xd0, 0x6c, 0x1a, 0x66, 0xaa]);

#[repr(C)]
pub struct EdidProtocol {
    pub size: u32,
    pub edid: *const u8,
}

/// What the firmware offered for display, recorded during the firmware
/// phase for the `hw` report.
pub struct DisplayInfo {
    pub initial: (u32, u32),
    pub modes: [(u32, u32); 48],
    pub n: usize,
    pub edid: Option<(u32, u32)>,
}
pub static mut DISPLAY: DisplayInfo = DisplayInfo { initial: (0, 0), modes: [(0, 0); 48], n: 0, edid: None };

pub const ACPI2_GUID: Guid = Guid(0x8868e871, 0xe4f1, 0x11d3, [0xbc, 0x22, 0x00, 0x80, 0xc7, 0x3c, 0x88, 0x81]);
pub const ACPI1_GUID: Guid = Guid(0xeb9d2d30, 0x2d88, 0x11d3, [0x9a, 0x16, 0x00, 0x90, 0x27, 0x3f, 0xc1, 0x4d]);
pub const SMBIOS3_GUID: Guid = Guid(0xf2fd1544, 0x9794, 0x4a2c, [0x99, 0x2e, 0xe5, 0xbb, 0xcf, 0x20, 0xe3, 0x94]);
pub const SMBIOS_GUID: Guid = Guid(0xeb9d2d31, 0x2d88, 0x11d3, [0x9a, 0x16, 0x00, 0x90, 0x27, 0x3f, 0xc1, 0x4d]);
pub const LOADED_IMAGE_GUID: Guid = Guid(0x5b1b31a1, 0x9562, 0x11d2, [0x8e, 0x3f, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
pub const SIMPLE_FS_GUID: Guid = Guid(0x964e5b22, 0x6459, 0x11d2, [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
pub const FILE_INFO_GUID: Guid = Guid(0x09576e92, 0x6d3f, 0x11d2, [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
/// Vendor GUID under which AI-OS keeps its persistent NVRAM variables.
pub const AIOS_VAR_GUID: Guid = Guid(0x5a1c0de5, 0xa105, 0x4e0f, [0x9a, 0x1e, 0x41, 0x49, 0x2d, 0x4f, 0x53, 0x01]);

#[repr(C)]
pub struct TableHeader {
    pub signature: u64,
    pub revision: u32,
    pub header_size: u32,
    pub crc32: u32,
    pub reserved: u32,
}

#[repr(C)]
pub struct SystemTable {
    pub hdr: TableHeader,
    pub firmware_vendor: *const u16,
    pub firmware_revision: u32,
    pub console_in_handle: Handle,
    pub con_in: *mut c_void,
    pub console_out_handle: Handle,
    pub con_out: *mut SimpleTextOutput,
    pub std_err_handle: Handle,
    pub std_err: *mut SimpleTextOutput,
    pub runtime: *mut RuntimeServices,
    pub boot: *mut BootServices,
    pub n_tables: usize,
    pub tables: *const ConfigurationTable,
}

#[repr(C)]
pub struct ConfigurationTable {
    pub guid: Guid,
    pub table: *mut c_void,
}

#[repr(C)]
pub struct SimpleTextOutput {
    pub reset: extern "efiapi" fn(*mut SimpleTextOutput, bool) -> Status,
    pub output_string: extern "efiapi" fn(*mut SimpleTextOutput, *const u16) -> Status,
    test_string: usize,
    query_mode: usize,
    set_mode: usize,
    pub set_attribute: extern "efiapi" fn(*mut SimpleTextOutput, usize) -> Status,
    pub clear_screen: extern "efiapi" fn(*mut SimpleTextOutput) -> Status,
}

#[repr(C)]
pub struct SimpleTextInput {
    pub reset: extern "efiapi" fn(*mut SimpleTextInput, bool) -> Status,
    pub read_key_stroke: extern "efiapi" fn(*mut SimpleTextInput, *mut InputKey) -> Status,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct InputKey {
    pub scan: u16,
    pub unicode: u16,
}

pub const BLOCK_IO_GUID: Guid = Guid(0x964e5b21, 0x6459, 0x11d2, [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
pub const DEVICE_PATH_GUID: Guid = Guid(0x09576e91, 0x6d3f, 0x11d2, [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
pub const GLOBAL_VAR_GUID: Guid = Guid(0x8be4df61, 0x93ca, 0x11d2, [0xaa, 0x0d, 0x00, 0xe0, 0x98, 0x03, 0x2b, 0x8c]);

#[repr(C)]
pub struct BlockMedia {
    pub media_id: u32,
    pub removable: u8,
    pub present: u8,
    pub logical_partition: u8,
    pub read_only: u8,
    pub write_caching: u8,
    pad: [u8; 3],
    pub block_size: u32,
    pub io_align: u32,
    pad2: u32,
    pub last_block: u64,
}

#[repr(C)]
pub struct BlockIo {
    pub revision: u64,
    pub media: *mut BlockMedia,
    pub reset: extern "efiapi" fn(*mut BlockIo, bool) -> Status,
    pub read_blocks: extern "efiapi" fn(*mut BlockIo, u32, u64, usize, *mut u8) -> Status,
    pub write_blocks: extern "efiapi" fn(*mut BlockIo, u32, u64, usize, *const u8) -> Status,
    pub flush_blocks: extern "efiapi" fn(*mut BlockIo) -> Status,
}

#[repr(C)]
pub struct BootServices {
    pub hdr: TableHeader,
    raise_tpl: usize,
    restore_tpl: usize,
    pub allocate_pages: extern "efiapi" fn(u32, u32, usize, *mut u64) -> Status,
    pub free_pages: extern "efiapi" fn(u64, usize) -> Status,
    pub get_memory_map: extern "efiapi" fn(*mut usize, *mut u8, *mut usize, *mut usize, *mut u32) -> Status,
    pub allocate_pool: extern "efiapi" fn(u32, usize, *mut *mut u8) -> Status,
    pub free_pool: extern "efiapi" fn(*mut u8) -> Status,
    create_event: usize,
    set_timer: usize,
    wait_for_event: usize,
    signal_event: usize,
    close_event: usize,
    check_event: usize,
    install_protocol_interface: usize,
    reinstall_protocol_interface: usize,
    uninstall_protocol_interface: usize,
    pub handle_protocol: extern "efiapi" fn(Handle, *const Guid, *mut *mut c_void) -> Status,
    reserved: usize,
    register_protocol_notify: usize,
    locate_handle: usize,
    locate_device_path: usize,
    install_configuration_table: usize,
    load_image: usize,
    start_image: usize,
    exit: usize,
    unload_image: usize,
    pub exit_boot_services: extern "efiapi" fn(Handle, usize) -> Status,
    get_next_monotonic_count: usize,
    pub stall: extern "efiapi" fn(usize) -> Status,
    pub set_watchdog_timer: extern "efiapi" fn(usize, u64, usize, *const u16) -> Status,
    pub connect_controller: extern "efiapi" fn(Handle, *const Handle, *const c_void, bool) -> Status,
    pub disconnect_controller: extern "efiapi" fn(Handle, Handle, Handle) -> Status,
    open_protocol: usize,
    close_protocol: usize,
    open_protocol_information: usize,
    protocols_per_handle: usize,
    pub locate_handle_buffer: extern "efiapi" fn(u32, *const Guid, *const c_void, *mut usize, *mut *mut Handle) -> Status,
    pub locate_protocol: extern "efiapi" fn(*const Guid, *mut c_void, *mut *mut c_void) -> Status,
    install_multiple: usize,
    uninstall_multiple: usize,
    pub calculate_crc32: extern "efiapi" fn(*const u8, usize, *mut u32) -> Status,
}

#[repr(C)]
pub struct RuntimeServices {
    pub hdr: TableHeader,
    pub get_time: extern "efiapi" fn(*mut Time, *mut c_void) -> Status,
    set_time: usize,
    get_wakeup_time: usize,
    set_wakeup_time: usize,
    set_virtual_address_map: usize,
    convert_pointer: usize,
    pub get_variable: extern "efiapi" fn(*const u16, *const Guid, *mut u32, *mut usize, *mut u8) -> Status,
    get_next_variable_name: usize,
    pub set_variable: extern "efiapi" fn(*const u16, *const Guid, u32, usize, *const u8) -> Status,
    get_next_high_monotonic_count: usize,
    pub reset_system: extern "efiapi" fn(u32, Status, usize, *const c_void) -> !,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Time {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pad1: u8,
    pub nanosecond: u32,
    pub time_zone: i16,
    pub daylight: u8,
    pad2: u8,
}

#[repr(C)]
pub struct Gop {
    query_mode: usize,
    set_mode: extern "efiapi" fn(*mut Gop, u32) -> Status,
    blt: usize,
    pub mode: *mut GopMode,
}

#[repr(C)]
pub struct GopMode {
    pub max_mode: u32,
    pub mode: u32,
    pub info: *mut GopModeInfo,
    pub size_of_info: usize,
    pub fb_base: u64,
    pub fb_size: usize,
}

#[repr(C)]
pub struct GopModeInfo {
    pub version: u32,
    pub hres: u32,
    pub vres: u32,
    /// 0 = RGBX, 1 = BGRX, 2 = bitmask, 3 = blt only
    pub pixel_format: u32,
    pub masks: [u32; 4],
    pub stride: u32,
}

#[repr(C)]
pub struct LoadedImage {
    revision: u32,
    parent: Handle,
    system_table: *mut SystemTable,
    pub device_handle: Handle,
    file_path: *mut c_void,
    reserved: *mut c_void,
    load_options_size: u32,
    load_options: *mut c_void,
    pub image_base: *mut c_void,
    pub image_size: u64,
}

#[repr(C)]
pub struct SimpleFs {
    revision: u64,
    pub open_volume: extern "efiapi" fn(*mut SimpleFs, *mut *mut File) -> Status,
}

#[repr(C)]
pub struct File {
    revision: u64,
    pub open: extern "efiapi" fn(*mut File, *mut *mut File, *const u16, u64, u64) -> Status,
    pub close: extern "efiapi" fn(*mut File) -> Status,
    pub delete: extern "efiapi" fn(*mut File) -> Status,
    pub read: extern "efiapi" fn(*mut File, *mut usize, *mut u8) -> Status,
    pub write: extern "efiapi" fn(*mut File, *mut usize, *const u8) -> Status,
    get_position: usize,
    set_position: usize,
    get_info: extern "efiapi" fn(*mut File, *const Guid, *mut usize, *mut u8) -> Status,
}

/// UEFI memory types we care about.
pub mod memtype {
    pub const LOADER_CODE: u32 = 1;
    pub const LOADER_DATA: u32 = 2;
    pub const BOOT_CODE: u32 = 3;
    pub const BOOT_DATA: u32 = 4;
    pub const RUNTIME_CODE: u32 = 5;
    pub const RUNTIME_DATA: u32 = 6;
    pub const CONVENTIONAL: u32 = 7;
    pub const ACPI_RECLAIM: u32 = 9;
    pub const ACPI_NVS: u32 = 10;
    pub const MMIO: u32 = 11;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryDescriptor {
    pub ty: u32,
    pad: u32,
    pub phys: u64,
    pub virt: u64,
    pub pages: u64,
    pub attr: u64,
}

/// Encode an ASCII string as a NUL-terminated UCS-2 buffer on the stack.
pub fn ucs2<const N: usize>(s: &str) -> [u16; N] {
    let mut out = [0u16; N];
    for (i, b) in s.bytes().take(N - 1).enumerate() {
        out[i] = b as u16;
    }
    out
}

pub struct Firmware {
    pub image: Handle,
    pub st: *mut SystemTable,
}

impl Firmware {
    pub fn bs(&self) -> &BootServices {
        unsafe { &*(*self.st).boot }
    }

    pub fn print(&self, s: &str) {
        let mut buf = [0u16; 256];
        let mut n = 0;
        for c in s.chars() {
            if c == '\n' {
                buf[n] = '\r' as u16;
                n += 1;
            }
            buf[n] = c as u16;
            n += 1;
            if n >= buf.len() - 3 {
                break;
            }
        }
        buf[n] = 0;
        unsafe {
            let out = (*self.st).con_out;
            if !out.is_null() {
                ((*out).output_string)(out, buf.as_ptr());
            }
        }
    }

    pub fn config_table(&self, guid: Guid) -> Option<u64> {
        unsafe {
            let st = &*self.st;
            for i in 0..st.n_tables {
                let t = &*st.tables.add(i);
                if t.guid == guid {
                    return Some(t.table as u64);
                }
            }
        }
        None
    }

    pub fn firmware_vendor(&self, out: &mut [u8; 64]) -> usize {
        let mut n = 0;
        unsafe {
            let mut p = (*self.st).firmware_vendor;
            while !p.is_null() && *p != 0 && n < out.len() {
                let c = *p;
                out[n] = if c < 128 { c as u8 } else { b'?' };
                n += 1;
                p = p.add(1);
            }
        }
        n
    }

    pub fn gop(&self) -> Option<&'static mut Gop> {
        let mut p: *mut c_void = ptr::null_mut();
        let st = (self.bs().locate_protocol)(&GOP_GUID, ptr::null_mut(), &mut p);
        if st != SUCCESS || p.is_null() {
            return None;
        }
        Some(unsafe { &mut *(p as *mut Gop) })
    }

    /// Pick the graphics mode: `want` (from config `display=WxH`), else
    /// the monitor's preferred mode from EDID, else the firmware's current
    /// mode if reasonable, else the largest mode up to 2560x1600.
    pub fn choose_mode(&self, gop: &mut Gop, want: Option<(u32, u32)>) {
        unsafe {
            let d = &mut *(&raw mut DISPLAY);
            let mode = &*gop.mode;
            let cur = &*mode.info;
            d.initial = (cur.hres, cur.vres);
            let qm: extern "efiapi" fn(*mut Gop, u32, *mut usize, *mut *mut GopModeInfo) -> Status =
                core::mem::transmute(gop.query_mode);
            let mut modes: [(u32, u32, u32); 48] = [(0, 0, 0); 48];
            let mut n = 0;
            for m in 0..mode.max_mode {
                let mut sz = 0usize;
                let mut info: *mut GopModeInfo = ptr::null_mut();
                if qm(gop, m, &mut sz, &mut info) != SUCCESS || info.is_null() {
                    continue;
                }
                let i = &*info;
                if i.pixel_format > 1 || n == modes.len() {
                    continue;
                }
                modes[n] = (m, i.hres, i.vres);
                n += 1;
            }
            d.n = n;
            for k in 0..n {
                d.modes[k] = (modes[k].1, modes[k].2);
            }
            d.edid = self.edid_preferred();
            let find = |w: u32, h: u32| modes[..n].iter().find(|m| m.1 == w && m.2 == h).map(|m| m.0);
            let pick = want
                .and_then(|(w, h)| find(w, h))
                .or_else(|| d.edid.and_then(|(w, h)| find(w, h)))
                .or_else(|| if cur.hres >= 1280 && cur.hres <= 2560 { Some(mode.mode) } else { None })
                .or_else(|| modes[..n].iter().filter(|m| m.1 <= 2560 && m.2 <= 1600).max_by_key(|m| m.1 as u64 * m.2 as u64).map(|m| m.0));
            if let Some(m) = pick {
                if m != mode.mode {
                    (gop.set_mode)(gop, m);
                }
            }
        }
    }

    /// Preferred resolution from the monitor's EDID (first detailed timing).
    fn edid_preferred(&self) -> Option<(u32, u32)> {
        for g in [&EDID_ACTIVE_GUID, &EDID_DISCOVERED_GUID] {
            for &h in self.handles(&GOP_GUID) {
                let Some(p) = self.proto::<EdidProtocol>(h, g) else { continue };
                let e = unsafe { &*p };
                if e.size < 128 || e.edid.is_null() {
                    continue;
                }
                let b = unsafe { core::slice::from_raw_parts(e.edid, e.size as usize) };
                let t = &b[54..72];
                let clock = u16::from_le_bytes([t[0], t[1]]);
                if clock == 0 {
                    continue;
                }
                let w = t[2] as u32 | ((t[4] as u32 & 0xf0) << 4);
                let hh = t[5] as u32 | ((t[7] as u32 & 0xf0) << 4);
                if w > 0 && hh > 0 {
                    return Some((w, hh));
                }
            }
        }
        None
    }

    pub fn proto<T>(&self, h: Handle, g: &Guid) -> Option<*mut T> {
        let mut p: *mut c_void = ptr::null_mut();
        if (self.bs().handle_protocol)(h, g, &mut p) == SUCCESS && !p.is_null() {
            Some(p as *mut T)
        } else {
            None
        }
    }

    pub fn handles(&self, g: &Guid) -> &'static [Handle] {
        let mut n = 0usize;
        let mut buf: *mut Handle = ptr::null_mut();
        if (self.bs().locate_handle_buffer)(2, g, ptr::null(), &mut n, &mut buf) != SUCCESS || buf.is_null() {
            return &[];
        }
        unsafe { core::slice::from_raw_parts(buf, n) }
    }

    pub fn alloc(&self, size: usize) -> Option<&'static mut [u8]> {
        let mut p: *mut u8 = ptr::null_mut();
        if (self.bs().allocate_pool)(memtype::LOADER_DATA, size, &mut p) != SUCCESS || p.is_null() {
            return None;
        }
        Some(unsafe { core::slice::from_raw_parts_mut(p, size) })
    }

    pub fn boot_device(&self) -> Handle {
        self.proto::<LoadedImage>(self.image, &LOADED_IMAGE_GUID).map(|li| unsafe { (*li).device_handle }).unwrap_or(ptr::null_mut())
    }

    pub fn key(&self) -> Option<InputKey> {
        unsafe {
            let ci = (*self.st).con_in as *mut SimpleTextInput;
            if ci.is_null() {
                return None;
            }
            let mut k = InputKey::default();
            if ((*ci).read_key_stroke)(ci, &mut k) == SUCCESS {
                Some(k)
            } else {
                None
            }
        }
    }

    pub fn color(&self, attr: usize) {
        unsafe {
            let out = (*self.st).con_out;
            if !out.is_null() {
                ((*out).set_attribute)(out, attr);
            }
        }
    }

    pub fn clear(&self) {
        unsafe {
            let out = (*self.st).con_out;
            if !out.is_null() {
                ((*out).clear_screen)(out);
            }
        }
    }

    pub fn stall_ms(&self, ms: usize) {
        (self.bs().stall)(ms * 1000);
    }

    pub fn crc32(&self, d: &[u8]) -> u32 {
        let mut c = 0u32;
        (self.bs().calculate_crc32)(d.as_ptr(), d.len(), &mut c);
        c
    }

    /// Read a file from the volume we were booted from (e.g. `\aios\config`).
    /// Returns the number of bytes read into `buf`.
    pub fn read_boot_file(&self, path: &str, buf: &mut [u8]) -> Option<usize> {
        unsafe {
            let mut li: *mut c_void = ptr::null_mut();
            if (self.bs().handle_protocol)(self.image, &LOADED_IMAGE_GUID, &mut li) != SUCCESS {
                return None;
            }
            let li = &*(li as *mut LoadedImage);
            let mut fs: *mut c_void = ptr::null_mut();
            if (self.bs().handle_protocol)(li.device_handle, &SIMPLE_FS_GUID, &mut fs) != SUCCESS {
                return None;
            }
            let fs = fs as *mut SimpleFs;
            let mut root: *mut File = ptr::null_mut();
            if ((*fs).open_volume)(fs, &mut root) != SUCCESS {
                return None;
            }
            let name: [u16; 128] = ucs2(path);
            let mut f: *mut File = ptr::null_mut();
            let st = ((*root).open)(root, &mut f, name.as_ptr(), 1, 0);
            ((*root).close)(root);
            if st != SUCCESS {
                return None;
            }
            let mut n = buf.len();
            let st = ((*f).read)(f, &mut n, buf.as_mut_ptr());
            ((*f).close)(f);
            if st != SUCCESS {
                return None;
            }
            Some(n)
        }
    }

    pub fn image_range(&self) -> (u64, u64) {
        unsafe {
            let mut li: *mut c_void = ptr::null_mut();
            if (self.bs().handle_protocol)(self.image, &LOADED_IMAGE_GUID, &mut li) != SUCCESS {
                return (0, 0);
            }
            let li = &*(li as *mut LoadedImage);
            (li.image_base as u64, li.image_size)
        }
    }
}

/// Runtime services survive ExitBootServices. We never call
/// SetVirtualAddressMap, so they keep running identity-mapped.
pub struct Runtime(pub *mut RuntimeServices);
unsafe impl Send for Runtime {}
unsafe impl Sync for Runtime {}

impl Runtime {
    pub fn get_var(&self, name: &str, buf: &mut [u8]) -> Option<usize> {
        if self.0.is_null() {
            return None;
        }
        let n: [u16; 64] = ucs2(name);
        let mut size = buf.len();
        let mut attr = 0u32;
        let st = unsafe { ((*self.0).get_variable)(n.as_ptr(), &AIOS_VAR_GUID, &mut attr, &mut size, buf.as_mut_ptr()) };
        if st == SUCCESS {
            Some(size)
        } else {
            None
        }
    }

    /// Persist a non-volatile variable (NV | BS | RT).
    pub fn set_var(&self, name: &str, data: &[u8]) -> bool {
        if self.0.is_null() {
            return false;
        }
        let n: [u16; 64] = ucs2(name);
        let st = unsafe { ((*self.0).set_variable)(n.as_ptr(), &AIOS_VAR_GUID, 0x7, data.len(), data.as_ptr()) };
        st == SUCCESS
    }

    pub fn time(&self) -> Option<Time> {
        if self.0.is_null() {
            return None;
        }
        let mut t = Time::default();
        let st = unsafe { ((*self.0).get_time)(&mut t, ptr::null_mut()) };
        if st == SUCCESS {
            Some(t)
        } else {
            None
        }
    }

    /// 0 = cold reset, 1 = warm reset, 2 = shutdown
    pub fn reset(&self, kind: u32) -> ! {
        unsafe { ((*self.0).reset_system)(kind, SUCCESS, 0, ptr::null()) }
    }
}
