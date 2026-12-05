//! Interrupt descriptor table, exception handling and IRQ dispatch.

use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Gate {
    off_lo: u16,
    sel: u16,
    ist: u8,
    attr: u8,
    off_mid: u16,
    off_hi: u32,
    _z: u32,
}

const EMPTY: Gate = Gate { off_lo: 0, sel: 0, ist: 0, attr: 0, off_mid: 0, off_hi: 0, _z: 0 };
static mut IDT: [Gate; 256] = [EMPTY; 256];

/// Vectors 32..96 are routed through this table so drivers can attach
/// handlers at runtime.
pub const IRQ_BASE: u8 = 32;
pub const IRQ_COUNT: usize = 64;
type Handler = fn();
static HANDLERS: [AtomicPtr<()>; IRQ_COUNT] = [const { AtomicPtr::new(core::ptr::null_mut()) }; IRQ_COUNT];
pub static IRQ_COUNTS: [AtomicU64; IRQ_COUNT] = [const { AtomicU64::new(0) }; IRQ_COUNT];

pub const VEC_TIMER: u8 = 32;
pub const VEC_KEYBOARD: u8 = 33;
pub const VEC_SPURIOUS: u8 = 0xff;

fn set(vec: u8, f: u64, ist: u8) {
    unsafe {
        (*(&raw mut IDT))[vec as usize] = Gate {
            off_lo: f as u16,
            sel: super::gdt::KCODE,
            ist,
            attr: 0x8e,
            off_mid: (f >> 16) as u16,
            off_hi: (f >> 32) as u32,
            _z: 0,
        };
    }
}

pub fn register(vec: u8, h: Handler) {
    let i = (vec - IRQ_BASE) as usize;
    HANDLERS[i].store(h as *mut (), Ordering::Release);
}

#[inline(always)]
fn dispatch(i: usize) {
    IRQ_COUNTS[i].fetch_add(1, Ordering::Relaxed);
    let p = HANDLERS[i].load(Ordering::Acquire);
    if !p.is_null() {
        let h: Handler = unsafe { core::mem::transmute(p) };
        h();
    }
    super::apic::eoi();
}

macro_rules! irq_stubs {
    ($($n:literal),*) => {
        const IRQ_STUBS: [extern "x86-interrupt" fn(Frame); IRQ_COUNT] = [$({
            extern "x86-interrupt" fn stub(_f: Frame) { dispatch($n) }
            stub
        }),*];
    };
}
irq_stubs!(
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
    32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61,
    62, 63
);

const NAMES: [&str; 32] = [
    "divide error",
    "debug",
    "NMI",
    "breakpoint",
    "overflow",
    "bound range",
    "invalid opcode",
    "device not available",
    "double fault",
    "coprocessor overrun",
    "invalid TSS",
    "segment not present",
    "stack fault",
    "general protection",
    "page fault",
    "reserved",
    "x87 FP",
    "alignment check",
    "machine check",
    "SIMD FP",
    "virtualization",
    "control protection",
    "reserved",
    "reserved",
    "reserved",
    "reserved",
    "reserved",
    "reserved",
    "hypervisor injection",
    "VMM communication",
    "security",
    "reserved",
];

fn fatal(vec: usize, f: &Frame, code: Option<u64>) -> ! {
    let mut extra = alloc::string::String::new();
    if vec == 14 {
        use core::fmt::Write;
        let _ = write!(extra, " addr={:#x}", super::read_cr2());
    }
    crate::crash(format_args!(
        "CPU exception #{} ({}) at rip={:#x} (img+{:#x}) rsp={:#x} code={:?}{}",
        vec, NAMES[vec], f.rip, f.rip.wrapping_sub(crate::boot_info().1), f.rsp, code, extra
    ));
}

macro_rules! exc {
    ($name:ident, $v:literal) => {
        extern "x86-interrupt" fn $name(f: Frame) {
            fatal($v, &f, None)
        }
    };
    ($name:ident, $v:literal, code) => {
        extern "x86-interrupt" fn $name(f: Frame, c: u64) {
            fatal($v, &f, Some(c))
        }
    };
}
exc!(e0, 0);
exc!(e1, 1);
exc!(e2, 2);
exc!(e3, 3);
exc!(e4, 4);
exc!(e5, 5);
exc!(e6, 6);
exc!(e7, 7);
exc!(e8, 8, code);
exc!(e10, 10, code);
exc!(e11, 11, code);
exc!(e12, 12, code);
exc!(e13, 13, code);
exc!(e14, 14, code);
exc!(e16, 16);
exc!(e17, 17, code);
exc!(e18, 18);
exc!(e19, 19);
exc!(e20, 20);

extern "x86-interrupt" fn spurious(_f: Frame) {}

// #GP entry: if the fault came from a "safe" MSR access, resume at its
// recovery label; otherwise fall through to the fatal handler.
global_asm!(
    ".global aios_gp_entry",
    "aios_gp_entry:",
    "    push rax",
    "    push rbx",
    "    mov rax, [rsp + 24]",           // faulting rip (after rbx, rax, errcode)
    "    lea rbx, [rip + aios_rdmsr_insn]",
    "    cmp rax, rbx",
    "    je 3f",
    "    lea rbx, [rip + aios_wrmsr_insn]",
    "    cmp rax, rbx",
    "    je 4f",
    "    pop rbx",
    "    pop rax",
    "    jmp {fatal}",
    "3:  lea rax, [rip + aios_rdmsr_fix]",
    "    jmp 5f",
    "4:  lea rax, [rip + aios_wrmsr_fix]",
    "5:  mov [rsp + 24], rax",
    "    pop rbx",
    "    pop rax",
    "    add rsp, 8",                    // drop error code
    "    iretq",
    fatal = sym e13,
);
extern "C" {
    fn aios_gp_entry();
}

pub fn init() {
    let excs: [(u8, u64); 19] = [
        (0, e0 as u64),
        (1, e1 as u64),
        (2, e2 as u64),
        (3, e3 as u64),
        (4, e4 as u64),
        (5, e5 as u64),
        (6, e6 as u64),
        (7, e7 as u64),
        (8, e8 as u64),
        (10, e10 as u64),
        (11, e11 as u64),
        (12, e12 as u64),
        (13, aios_gp_entry as u64),
        (14, e14 as u64),
        (16, e16 as u64),
        (17, e17 as u64),
        (18, e18 as u64),
        (19, e19 as u64),
        (20, e20 as u64),
    ];
    for (v, f) in excs {
        set(v, f, if v == 8 { super::gdt::IST_DOUBLE_FAULT } else { 0 });
    }
    for (i, s) in IRQ_STUBS.iter().enumerate() {
        set(IRQ_BASE + i as u8, *s as u64, 0);
    }
    set(VEC_SPURIOUS, spurious as u64, 0);
    load();
}

/// Load the (shared) IDT on the current CPU.
pub fn load() {
    #[repr(C, packed)]
    struct Ptr {
        limit: u16,
        base: u64,
    }
    let p = Ptr { limit: (core::mem::size_of::<[Gate; 256]>() - 1) as u16, base: &raw const IDT as u64 };
    unsafe { asm!("lidt [{}]", in(reg) &p, options(nostack)) };
}
