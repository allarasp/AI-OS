//! Networking (placeholder until the NIC driver lands).

use crate::hw::pci::Device;

pub fn is_up() -> bool {
    false
}

pub fn status() -> &'static str {
    "no network driver yet"
}

pub fn owns(_d: &Device) -> bool {
    false
}

pub fn init() {}

pub fn poll() {}
