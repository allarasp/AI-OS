//! Keyboard input: a common event queue fed by the PS/2 driver (and, later,
//! USB HID).

use crate::arch::{inb, outb};
use crate::sys::sync::Ring;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    None,
    Char(char),
    Enter,
    Backspace,
    Delete,
    Tab,
    Esc,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

#[derive(Clone, Copy, Debug)]
pub struct KeyEvent {
    pub key: Key,
    pub ctrl: bool,
    pub alt: bool,
}

pub static EVENTS: Ring<KeyEvent, 128> = Ring::new(KeyEvent { key: Key::None, ctrl: false, alt: false });
pub static PS2_PRESENT: AtomicBool = AtomicBool::new(false);

static SHIFT: AtomicBool = AtomicBool::new(false);
static CTRL: AtomicBool = AtomicBool::new(false);
static ALT: AtomicBool = AtomicBool::new(false);
static CAPS: AtomicBool = AtomicBool::new(false);
static E0: AtomicBool = AtomicBool::new(false);
static LAYOUT: AtomicU8 = AtomicU8::new(0);

pub fn push(key: Key) {
    EVENTS.push(KeyEvent { key, ctrl: CTRL.load(Ordering::Relaxed), alt: ALT.load(Ordering::Relaxed) });
}

fn wait_write() -> bool {
    for _ in 0..100_000 {
        if unsafe { inb(0x64) } & 2 == 0 {
            return true;
        }
    }
    false
}

/// Initialise the i8042. Returns false if there is no controller.
pub fn init_ps2() -> bool {
    unsafe {
        if inb(0x64) == 0xff {
            return false;
        }
        // flush
        for _ in 0..32 {
            if inb(0x64) & 1 == 0 {
                break;
            }
            inb(0x60);
        }
        if !wait_write() {
            return false;
        }
        outb(0x64, 0x20); // read config byte
        let mut cfg = 0x45u8;
        for _ in 0..100_000 {
            if inb(0x64) & 1 != 0 {
                cfg = inb(0x60);
                break;
            }
        }
        cfg |= 0x01 | 0x40; // IRQ1 + translation to set 1
        cfg &= !0x10; // enable clock of port 1
        wait_write();
        outb(0x64, 0x60);
        wait_write();
        outb(0x60, cfg);
        wait_write();
        outb(0x64, 0xae); // enable port 1
    }
    PS2_PRESENT.store(true, Ordering::Relaxed);
    true
}

pub fn ps2_irq() {
    let status = unsafe { inb(0x64) };
    if status & 1 == 0 {
        return;
    }
    let sc = unsafe { inb(0x60) };
    if status & 0x20 != 0 {
        return; // mouse byte
    }
    scancode(sc);
}

const US: [u8; 0x3a] = *b"\x00\x1b1234567890-=\x08\tqwertyuiop[]\n\x00asdfghjkl;'`\x00\\zxcvbnm,./\x00*\x00 ";
const US_SHIFT: [u8; 0x3a] = *b"\x00\x1b!@#$%^&*()_+\x08\tQWERTYUIOP{}\n\x00ASDFGHJKL:\"~\x00|ZXCVBNM<>?\x00*\x00 ";

fn scancode(sc: u8) {
    if sc == 0xe0 {
        E0.store(true, Ordering::Relaxed);
        return;
    }
    let ext = E0.swap(false, Ordering::Relaxed);
    let release = sc & 0x80 != 0;
    let code = sc & 0x7f;
    match code {
        0x2a | 0x36 => {
            SHIFT.store(!release, Ordering::Relaxed);
            return;
        }
        0x1d => {
            CTRL.store(!release, Ordering::Relaxed);
            return;
        }
        0x38 => {
            ALT.store(!release, Ordering::Relaxed);
            return;
        }
        _ => {}
    }
    if release {
        return;
    }
    let key = if ext {
        match code {
            0x48 => Key::Up,
            0x50 => Key::Down,
            0x4b => Key::Left,
            0x4d => Key::Right,
            0x47 => Key::Home,
            0x4f => Key::End,
            0x49 => Key::PageUp,
            0x51 => Key::PageDown,
            0x53 => Key::Delete,
            0x1c => Key::Enter,
            0x35 => Key::Char('/'),
            _ => Key::None,
        }
    } else {
        match code {
            0x3a => {
                CAPS.fetch_xor(true, Ordering::Relaxed);
                Key::None
            }
            0x01 => Key::Esc,
            0x0e => Key::Backspace,
            0x0f => Key::Tab,
            0x1c => Key::Enter,
            0x3b..=0x44 => Key::F(code - 0x3a),
            0x57 => Key::F(11),
            0x58 => Key::F(12),
            0x48 => Key::Up,
            0x50 => Key::Down,
            0x4b => Key::Left,
            0x4d => Key::Right,
            c if (c as usize) < US.len() => {
                let shift = SHIFT.load(Ordering::Relaxed);
                let mut ch = if shift { US_SHIFT[c as usize] } else { US[c as usize] } as char;
                if CAPS.load(Ordering::Relaxed) && ch.is_ascii_alphabetic() {
                    ch = if shift { ch.to_ascii_lowercase() } else { ch.to_ascii_uppercase() };
                }
                if ch == '\0' {
                    Key::None
                } else {
                    Key::Char(ch)
                }
            }
            _ => Key::None,
        }
    };
    let _ = LAYOUT.load(Ordering::Relaxed);
    if key != Key::None {
        push(key);
    }
}

/// Map a USB HID usage code to a key (used by the USB keyboard driver).
pub fn from_hid(usage: u8, shift: bool) -> Key {
    match usage {
        0x04..=0x1d => {
            let c = (b'a' + usage - 0x04) as char;
            let upper = shift ^ CAPS.load(Ordering::Relaxed);
            Key::Char(if upper { c.to_ascii_uppercase() } else { c })
        }
        0x1e..=0x27 => {
            let n = b"1234567890"[(usage - 0x1e) as usize];
            let s = b"!@#$%^&*()"[(usage - 0x1e) as usize];
            Key::Char((if shift { s } else { n }) as char)
        }
        0x28 => Key::Enter,
        0x29 => Key::Esc,
        0x2a => Key::Backspace,
        0x2b => Key::Tab,
        0x2c => Key::Char(' '),
        0x2d..=0x38 => {
            let n = b"-=[]\\#;'`,./"[(usage - 0x2d) as usize];
            let s = b"_+{}|~:\"~<>?"[(usage - 0x2d) as usize];
            Key::Char((if shift { s } else { n }) as char)
        }
        0x39 => {
            CAPS.fetch_xor(true, Ordering::Relaxed);
            Key::None
        }
        0x3a..=0x45 => Key::F(usage - 0x39),
        0x4a => Key::Home,
        0x4b => Key::PageUp,
        0x4c => Key::Delete,
        0x4d => Key::End,
        0x4e => Key::PageDown,
        0x4f => Key::Right,
        0x50 => Key::Left,
        0x51 => Key::Down,
        0x52 => Key::Up,
        _ => Key::None,
    }
}

pub fn set_modifiers(ctrl: bool, alt: bool) {
    CTRL.store(ctrl, Ordering::Relaxed);
    ALT.store(alt, Ordering::Relaxed);
}
