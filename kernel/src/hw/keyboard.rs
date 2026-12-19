//! Keyboard input: one translation path for USB HID and PS/2.
//!
//! Both drivers report HID usage codes plus modifier state; `translate`
//! turns them into keys using the selected layout (US or Estonian), Caps
//! Lock, Num Lock, AltGr and dead keys (ˇ ~ ´ `). Lock state is global, so
//! the USB driver can mirror it on the keyboard LEDs.

use crate::arch::{inb, outb};
use crate::sys::sync::Ring;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    None,
    Char(char),
    Enter,
    Backspace,
    Delete,
    Insert,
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
    pub shift: bool,
}

pub static EVENTS: Ring<KeyEvent, 128> = Ring::new(KeyEvent { key: Key::None, ctrl: false, alt: false, shift: false });
pub static PS2_PRESENT: AtomicBool = AtomicBool::new(false);

/// Keys held down right now, by HID usage (games read this; typing uses
/// EVENTS). USB reports and PS/2 make/break codes both keep it.
static HELD: [core::sync::atomic::AtomicU64; 4] = [const { core::sync::atomic::AtomicU64::new(0) }; 4];

pub fn set_held(usage: u8, down: bool) {
    let (w, b) = ((usage >> 6) as usize, 1u64 << (usage & 63));
    if down {
        HELD[w].fetch_or(b, Ordering::Relaxed);
    } else {
        HELD[w].fetch_and(!b, Ordering::Relaxed);
    }
}

/// Is the key with this HID usage held down?
pub fn held(usage: u8) -> bool {
    HELD[(usage >> 6) as usize].load(Ordering::Relaxed) & (1u64 << (usage & 63)) != 0
}

static SHIFT: AtomicBool = AtomicBool::new(false);
static CTRL: AtomicBool = AtomicBool::new(false);
static ALT: AtomicBool = AtomicBool::new(false);
static ALTGR: AtomicBool = AtomicBool::new(false);
static CAPS: AtomicBool = AtomicBool::new(false);
static NUM: AtomicBool = AtomicBool::new(true);
static E0: AtomicBool = AtomicBool::new(false);
/// 0 = US, 1 = Estonian
static LAYOUT: AtomicU8 = AtomicU8::new(0);
/// pending dead key (char as u32, 0 = none)
static DEAD: AtomicU32 = AtomicU32::new(0);
/// bumped whenever a lock key changes (the USB driver updates LEDs)
pub static LED_GEN: AtomicU32 = AtomicU32::new(1);

pub const LAYOUTS: [(&str, &str); 2] = [("us", "English (US)"), ("ee", "Estonian")];

pub fn set_layout(code: &str) {
    let i = LAYOUTS.iter().position(|l| l.0 == code).unwrap_or(0);
    LAYOUT.store(i as u8, Ordering::Relaxed);
    DEAD.store(0, Ordering::Relaxed);
}

pub fn layout() -> &'static str {
    LAYOUTS[LAYOUT.load(Ordering::Relaxed) as usize % LAYOUTS.len()].0
}

pub fn caps() -> bool {
    CAPS.load(Ordering::Relaxed)
}
pub fn num() -> bool {
    NUM.load(Ordering::Relaxed)
}
/// HID LED report: bit 0 Num Lock, bit 1 Caps Lock.
pub fn leds() -> u8 {
    num() as u8 | (caps() as u8) << 1
}

pub fn push(key: Key) {
    EVENTS.push(KeyEvent { key, ctrl: CTRL.load(Ordering::Relaxed), alt: ALT.load(Ordering::Relaxed), shift: SHIFT.load(Ordering::Relaxed) });
}

/// Modifier state from a USB boot report's modifier byte.
pub fn set_hid_modifiers(m: u8) {
    let ee = LAYOUT.load(Ordering::Relaxed) == 1;
    CTRL.store(m & 0x11 != 0, Ordering::Relaxed);
    SHIFT.store(m & 0x22 != 0, Ordering::Relaxed);
    // right Alt is AltGr on European layouts
    ALT.store(m & 0x04 != 0 || (!ee && m & 0x40 != 0), Ordering::Relaxed);
    ALTGR.store(ee && m & 0x40 != 0, Ordering::Relaxed);
}

/// True for keys that must not auto-repeat (locks).
pub fn is_lock(usage: u8) -> bool {
    matches!(usage, 0x39 | 0x53 | 0x47)
}

/// Handle a key press given as a HID usage code.
pub fn press(usage: u8) {
    let k = translate(usage);
    if k != Key::None {
        push(k);
    }
}

fn compose(dead: char, c: char) -> Option<char> {
    let t: &[(char, char)] = match dead {
        'ˇ' => &[('s', 'š'), ('S', 'Š'), ('z', 'ž'), ('Z', 'Ž'), ('c', 'č'), ('C', 'Č'), ('e', 'ě'), ('r', 'ř'), ('n', 'ň')],
        '~' => &[('o', 'õ'), ('O', 'Õ'), ('a', 'ã'), ('A', 'Ã'), ('n', 'ñ'), ('N', 'Ñ')],
        '´' => &[('e', 'é'), ('E', 'É'), ('a', 'á'), ('A', 'Á'), ('o', 'ó'), ('O', 'Ó'), ('i', 'í'), ('u', 'ú'), ('y', 'ý')],
        '`' => &[('e', 'è'), ('E', 'È'), ('a', 'à'), ('A', 'À'), ('o', 'ò'), ('i', 'ì'), ('u', 'ù')],
        _ => &[],
    };
    t.iter().find(|p| p.0 == c).map(|p| p.1)
}

/// Translate a HID usage to a key with the current layout and modifiers.
pub fn translate(usage: u8) -> Key {
    let shift = SHIFT.load(Ordering::Relaxed);
    let altgr = ALTGR.load(Ordering::Relaxed);
    let caps = CAPS.load(Ordering::Relaxed);
    let ee = LAYOUT.load(Ordering::Relaxed) == 1;
    // locks
    match usage {
        0x39 => {
            CAPS.fetch_xor(true, Ordering::Relaxed);
            LED_GEN.fetch_add(1, Ordering::Relaxed);
            return Key::None;
        }
        0x53 => {
            NUM.fetch_xor(true, Ordering::Relaxed);
            LED_GEN.fetch_add(1, Ordering::Relaxed);
            return Key::None;
        }
        _ => {}
    }
    // keypad
    if (0x54..=0x63).contains(&usage) {
        let numlock = NUM.load(Ordering::Relaxed);
        return match usage {
            0x54 => Key::Char('/'),
            0x55 => Key::Char('*'),
            0x56 => Key::Char('-'),
            0x57 => Key::Char('+'),
            0x58 => Key::Enter,
            0x59..=0x61 if numlock => Key::Char((b'1' + usage - 0x59) as char),
            0x62 if numlock => Key::Char('0'),
            0x63 if numlock => Key::Char(if ee { ',' } else { '.' }),
            0x59 => Key::End,
            0x5a => Key::Down,
            0x5b => Key::PageDown,
            0x5c => Key::Left,
            0x5e => Key::Right,
            0x5f => Key::Home,
            0x60 => Key::Up,
            0x61 => Key::PageUp,
            0x62 => Key::Insert,
            0x63 => Key::Delete,
            _ => Key::None,
        };
    }
    let special = match usage {
        0x28 => Some(Key::Enter),
        0x29 => Some(Key::Esc),
        0x2a => Some(Key::Backspace),
        0x2b => Some(Key::Tab),
        0x3a..=0x45 => Some(Key::F(usage - 0x39)),
        0x49 => Some(Key::Insert),
        0x4a => Some(Key::Home),
        0x4b => Some(Key::PageUp),
        0x4c => Some(Key::Delete),
        0x4d => Some(Key::End),
        0x4e => Some(Key::PageDown),
        0x4f => Some(Key::Right),
        0x50 => Some(Key::Left),
        0x51 => Some(Key::Down),
        0x52 => Some(Key::Up),
        _ => None,
    };
    if let Some(k) = special {
        DEAD.store(0, Ordering::Relaxed);
        return k;
    }
    // printable: (normal, shifted, altgr); '\0' = nothing
    let (n, s, g): (char, char, char) = if (0x04..=0x1d).contains(&usage) {
        let c = (b'a' + usage - 0x04) as char;
        let g = if ee {
            match c {
                'e' => '€',
                's' => if shift { 'Š' } else { 'š' },
                'z' => if shift { 'Ž' } else { 'ž' },
                _ => '\0',
            }
        } else {
            '\0'
        };
        (c, c.to_ascii_uppercase(), g)
    } else if ee {
        match usage {
            0x1e => ('1', '!', '\0'),
            0x1f => ('2', '"', '@'),
            0x20 => ('3', '#', '£'),
            0x21 => ('4', '¤', '$'),
            0x22 => ('5', '%', '€'),
            0x23 => ('6', '&', '\0'),
            0x24 => ('7', '/', '{'),
            0x25 => ('8', '(', '['),
            0x26 => ('9', ')', ']'),
            0x27 => ('0', '=', '}'),
            0x2c => (' ', ' ', ' '),
            0x2d => ('+', '?', '\\'),
            0x2e => ('´', '`', '\0'), // dead keys
            0x2f => ('ü', 'Ü', '\0'),
            0x30 => ('õ', 'Õ', '§'),
            0x31 | 0x32 => ('\'', '*', '½'),
            0x33 => ('ö', 'Ö', '\0'),
            0x34 => ('ä', 'Ä', '^'),
            0x35 => ('ˇ', '~', '\0'), // dead keys
            0x36 => (',', ';', '<'),
            0x37 => ('.', ':', '>'),
            0x38 => ('-', '_', '\0'),
            0x64 => ('<', '>', '|'),
            _ => ('\0', '\0', '\0'),
        }
    } else {
        match usage {
            0x1e..=0x27 => {
                let i = (usage - 0x1e) as usize;
                (b"1234567890"[i] as char, b"!@#$%^&*()"[i] as char, '\0')
            }
            0x2c => (' ', ' ', ' '),
            0x2d..=0x38 => {
                let i = (usage - 0x2d) as usize;
                (b"-=[]\\#;'`,./"[i] as char, b"_+{}|~:\"~<>?"[i] as char, '\0')
            }
            0x64 => ('\\', '|', '\0'),
            _ => ('\0', '\0', '\0'),
        }
    };
    let mut c = if altgr { g } else if shift { s } else { n };
    if c == '\0' {
        return Key::None;
    }
    // Caps Lock flips the case of letters (including ä ö ü õ š ž)
    if caps && !altgr && c.is_alphabetic() {
        let lower = n;
        let upper = s;
        if lower.is_alphabetic() && upper.is_alphabetic() {
            c = if shift { lower } else { upper };
        }
    }
    // dead keys on the Estonian layout
    let is_dead = ee && !altgr && matches!(c, 'ˇ' | '~' | '´' | '`') && matches!(usage, 0x35 | 0x2e);
    let pending = char::from_u32(DEAD.swap(0, Ordering::Relaxed)).filter(|&d| d != '\0');
    if let Some(d) = pending {
        if c == ' ' {
            return Key::Char(d);
        }
        if let Some(x) = compose(d, c) {
            return Key::Char(x);
        }
        // not combinable: emit the accent itself, then this key
        push(Key::Char(d));
        if is_dead {
            DEAD.store(c as u32, Ordering::Relaxed);
            return Key::None;
        }
        return Key::Char(c);
    }
    if is_dead {
        DEAD.store(c as u32, Ordering::Relaxed);
        return Key::None;
    }
    Key::Char(c)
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

/// Set-1 scancode -> HID usage.
const SET1: [u8; 0x59] = [
    0, 0x29, 0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2e, 0x2a, 0x2b, // 00-0f
    0x14, 0x1a, 0x08, 0x15, 0x17, 0x1c, 0x18, 0x0c, 0x12, 0x13, 0x2f, 0x30, 0x28, 0, 0x04, 0x16, // 10-1f
    0x07, 0x09, 0x0a, 0x0b, 0x0d, 0x0e, 0x0f, 0x33, 0x34, 0x35, 0, 0x31, 0x1d, 0x1b, 0x06, 0x19, // 20-2f
    0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0, 0x55, 0, 0x2c, 0x39, 0x3a, 0x3b, 0x3c, 0x3d, 0x3e, // 30-3f
    0x3f, 0x40, 0x41, 0x42, 0x43, 0x53, 0x47, 0x5f, 0x60, 0x61, 0x56, 0x5c, 0x5d, 0x5e, 0x57, 0x59, // 40-4f
    0x5a, 0x5b, 0x62, 0x63, 0, 0, 0x64, 0x44, 0x45, // 50-58
];

fn scancode(sc: u8) {
    if sc == 0xe0 {
        E0.store(true, Ordering::Relaxed);
        return;
    }
    let ext = E0.swap(false, Ordering::Relaxed);
    let release = sc & 0x80 != 0;
    let code = sc & 0x7f;
    let ee = LAYOUT.load(Ordering::Relaxed) == 1;
    match (ext, code) {
        (false, 0x2a) | (false, 0x36) => {
            SHIFT.store(!release, Ordering::Relaxed);
            return;
        }
        (_, 0x1d) => {
            CTRL.store(!release, Ordering::Relaxed);
            return;
        }
        (false, 0x38) => {
            ALT.store(!release, Ordering::Relaxed);
            return;
        }
        (true, 0x38) => {
            if ee {
                ALTGR.store(!release, Ordering::Relaxed);
            } else {
                ALT.store(!release, Ordering::Relaxed);
            }
            return;
        }
        _ => {}
    }
    let usage = if ext {
        match code {
            0x1c => 0x58,
            0x35 => 0x54,
            0x47 => 0x4a,
            0x48 => 0x52,
            0x49 => 0x4b,
            0x4b => 0x50,
            0x4d => 0x4f,
            0x4f => 0x4d,
            0x50 => 0x51,
            0x51 => 0x4e,
            0x52 => 0x49,
            0x53 => 0x4c,
            _ => 0,
        }
    } else {
        SET1.get(code as usize).copied().unwrap_or(0)
    };
    if usage != 0 {
        set_held(usage, !release);
    }
    if release {
        return;
    }
    if usage != 0 {
        press(usage);
    }
}

/// Modifier keys held right now: (ctrl, shift).
pub fn mods() -> (bool, bool) {
    (CTRL.load(Ordering::Relaxed), SHIFT.load(Ordering::Relaxed))
}
