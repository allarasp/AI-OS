//! Memory management.
//!
//! AI-OS is a single-address-space system: all physical memory is identity
//! mapped once at boot, and isolation comes from Rust's type system rather
//! than from per-process page tables. That removes TLB shootdowns, page-table
//! switches and copy-in/copy-out from every hot path.

pub mod heap;
pub mod paging;
pub mod regions;

pub const PAGE: u64 = 4096;

#[derive(Clone, Copy, Default)]
pub struct MemStats {
    pub total_usable: u64,
    pub firmware_reserved: u64,
    pub runtime_services: u64,
    pub acpi: u64,
    pub mmio: u64,
    pub top_of_ram: u64,
}
