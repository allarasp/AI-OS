//! Driver registry: which driver (if any) owns each PCI function.

pub mod ahci;
pub mod hda;
pub mod igfx;
pub mod iwl;
pub mod xhci;

use crate::hw::pci::Device;

pub fn driver_for(d: &Device) -> &'static str {
    match (d.class, d.subclass, d.prog_if) {
        (0x03, _, _) => "gop-fb",
        (0x02, 0x00, _) if crate::net::owns(d) => "e1000e",
        (0x02, 0x80, _) if iwl::owns(d) => "iwl",
        (0x02, _, _) => "-",
        (0x06, _, _) => "bridge",
        (0x0c, 0x03, 0x30) if xhci::owns(d) => "xhci",
        (0x01, 0x06, 0x01) if ahci::owns(d) => "ahci",
        (0x04, 0x03, _) if hda::owns(d) => "hda",
        _ => "-",
    }
}
