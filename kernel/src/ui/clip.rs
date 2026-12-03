//! The clipboard, shared by all apps.

use crate::sys::sync::IrqLock;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone)]
pub enum Clip {
    Empty,
    Text(String),
    Files { vol: usize, paths: Vec<String>, cut: bool },
}

pub static CLIP: IrqLock<Clip> = IrqLock::new(Clip::Empty);

pub fn set_text(t: String) {
    *CLIP.lock() = Clip::Text(t);
}

pub fn text() -> Option<String> {
    match &*CLIP.lock() {
        Clip::Text(t) => Some(t.clone()),
        _ => None,
    }
}

pub fn get() -> Clip {
    CLIP.lock().clone()
}

pub fn set(c: Clip) {
    *CLIP.lock() = c;
}
