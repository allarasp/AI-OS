//! Hardware discovery. Everything found here becomes part of the self-model.

pub mod acpi;
pub mod keyboard;
pub mod mouse;
pub mod pci;
pub mod smbios;

use crate::arch::cpuid::CpuInfo;
use crate::gfx::FbInfo;
use crate::mm::MemStats;
use alloc::string::String;
use alloc::vec::Vec;

pub struct Machine {
    pub cpu: CpuInfo,
    pub acpi: Option<acpi::Acpi>,
    pub smbios: Option<smbios::Smbios>,
    pub pci: Vec<pci::Device>,
    pub mem: MemStats,
    pub fb: FbInfo,
    pub firmware: String,
    pub firmware_rev: u32,
    pub tsc_hz: u64,
    pub lapic_ticks_per_ms: u32,
    pub x2apic: bool,
    pub avx_enabled: bool,
    pub boot_ms: u64,
    pub pagetable_bytes: u64,
    pub image: (u64, u64),
    pub keyboard: &'static str,
}

static mut MACHINE: Option<Machine> = None;

/// Install the machine description. Called exactly once during boot, before
/// anything can read it.
pub unsafe fn install(m: Machine) {
    *(&raw mut MACHINE) = Some(m);
}

pub fn machine() -> &'static Machine {
    unsafe { (*(&raw const MACHINE)).as_ref().expect("machine not discovered yet") }
}

pub fn machine_mut() -> &'static mut Machine {
    unsafe { (*(&raw mut MACHINE)).as_mut().expect("machine not discovered yet") }
}

impl Machine {
    pub fn cores(&self) -> usize {
        self.acpi.as_ref().map(|a| a.lapic_ids.len()).filter(|&n| n > 0).unwrap_or(1)
    }

    pub fn product(&self) -> String {
        match &self.smbios {
            Some(s) if !s.product.is_empty() => {
                // "HP" + "HP EliteDesk ..." -> "HP EliteDesk ..."
                if s.manufacturer.is_empty() || s.product.starts_with(s.manufacturer.as_str()) {
                    return s.product.clone();
                }
                let mut p = s.manufacturer.clone();
                p.push(' ');
                p.push_str(&s.product);
                p
            }
            _ => String::from("Unknown x86-64 PC"),
        }
    }

    pub fn is_virtual(&self) -> bool {
        self.cpu.has.hypervisor
    }

    pub fn find_pci(&self, class: u8, sub: u8) -> Option<&pci::Device> {
        self.pci.iter().find(|d| d.class == class && d.subclass == sub)
    }
}
