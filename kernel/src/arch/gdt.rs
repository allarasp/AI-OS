//! Global descriptor table + TSS (for a dedicated double-fault stack).

use core::arch::asm;
use core::mem::size_of;

#[repr(C, packed)]
struct Tss {
    _r0: u32,
    rsp: [u64; 3],
    _r1: u64,
    ist: [u64; 7],
    _r2: u64,
    _r3: u16,
    iomap: u16,
}

static mut TSS: Tss = Tss { _r0: 0, rsp: [0; 3], _r1: 0, ist: [0; 7], _r2: 0, _r3: 0, iomap: size_of::<Tss>() as u16 };

#[repr(C, align(16))]
struct Stack([u8; 32 * 1024]);
static mut DF_STACK: Stack = Stack([0; 32 * 1024]);

static mut GDT: [u64; 5] = [
    0,
    0x00af_9a00_0000_ffff, // 0x08: kernel code, 64-bit
    0x00cf_9200_0000_ffff, // 0x10: kernel data
    0,                     // 0x18: TSS low
    0,                     // 0x20: TSS high
];

pub const KCODE: u16 = 0x08;
pub const KDATA: u16 = 0x10;
pub const TSS_SEL: u16 = 0x18;
pub const IST_DOUBLE_FAULT: u8 = 1;

#[repr(C, packed)]
struct Pointer {
    limit: u16,
    base: u64,
}

pub fn init() {
    unsafe {
        let stack_top = (&raw const DF_STACK as u64) + size_of::<Stack>() as u64;
        (*(&raw mut TSS)).ist[0] = stack_top;
        let base = &raw const TSS as u64;
        let limit = (size_of::<Tss>() - 1) as u64;
        let low = (limit & 0xffff)
            | ((base & 0xff_ffff) << 16)
            | (0x89u64 << 40)
            | (((limit >> 16) & 0xf) << 48)
            | (((base >> 24) & 0xff) << 56);
        let gdt = &mut *(&raw mut GDT);
        gdt[3] = low;
        gdt[4] = base >> 32;
        let ptr = Pointer { limit: (size_of::<[u64; 5]>() - 1) as u16, base: gdt.as_ptr() as u64 };
        asm!(
            "lgdt [{p}]",
            "push {cs}",
            "lea {tmp}, [rip + 2f]",
            "push {tmp}",
            "retfq",
            "2:",
            "mov ds, {ds:x}",
            "mov es, {ds:x}",
            "mov ss, {ds:x}",
            "xor {tmp:e}, {tmp:e}",
            "mov fs, {tmp:x}",
            "mov gs, {tmp:x}",
            "ltr {tss:x}",
            p = in(reg) &ptr,
            cs = in(reg) KCODE as u64,
            ds = in(reg) KDATA as u64,
            tss = in(reg) TSS_SEL as u64,
            tmp = out(reg) _,
        );
    }
}

/// Load the shared GDT on an application processor (no TSS: the
/// descriptor can only be loaded by one CPU).
pub fn init_ap() {
    unsafe {
        let gdt = &*(&raw const GDT);
        let ptr = Pointer { limit: (size_of::<[u64; 5]>() - 1) as u16, base: gdt.as_ptr() as u64 };
        asm!(
            "lgdt [{p}]",
            "push {cs}",
            "lea {tmp}, [rip + 2f]",
            "push {tmp}",
            "retfq",
            "2:",
            "mov ds, {ds:x}",
            "mov es, {ds:x}",
            "mov ss, {ds:x}",
            p = in(reg) &ptr,
            cs = in(reg) KCODE as u64,
            ds = in(reg) KDATA as u64,
            tmp = out(reg) _,
        );
    }
}
