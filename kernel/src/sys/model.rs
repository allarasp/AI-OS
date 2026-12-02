//! The self-model: a complete, machine-readable description of this system:
//! hardware, live state, tunables with bounds, and the change journal.
//! It is what the AI "sees" when it reasons about the machine.

use super::{telemetry, tune};
use crate::hw::machine;
use alloc::format;
use alloc::string::String;
use core::fmt::Write;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn opt<T: core::fmt::Display>(v: Option<T>) -> String {
    match v {
        Some(v) => format!("{}", v),
        None => String::from("null"),
    }
}

pub fn self_model() -> String {
    let m = machine();
    let mut j = String::with_capacity(8192);
    j.push('{');
    let _ = write!(j, "\"os\":{{\"name\":\"AI-OS\",\"version\":{},\"uptime_ms\":{}}},", esc(env!("CARGO_PKG_VERSION")), crate::time::uptime_ms());
    let _ = write!(j, "\"machine\":{{\"product\":{},\"virtual\":{},\"firmware\":{}", esc(&m.product()), m.is_virtual(), esc(&m.firmware));
    if let Some(s) = &m.smbios {
        let _ = write!(j, ",\"bios\":{},\"bios_date\":{}", esc(&format!("{} {}", s.bios_vendor, s.bios_version)), esc(&s.bios_date));
    }
    j.push_str("},");

    let c = &m.cpu;
    let _ = write!(
        j,
        "\"cpu\":{{\"brand\":{},\"vendor\":{},\"family\":{},\"model\":{},\"stepping\":{},\"cores\":{},\"cores_online\":{},\"tsc_mhz\":{},\"base_mhz\":{},\"max_mhz\":{},\"hypervisor\":{},\"features\":[",
        esc(&c.brand),
        esc(&c.vendor),
        c.family,
        c.model,
        c.stepping,
        m.cores(),
        crate::arch::smp::online(),
        m.tsc_hz / 1_000_000,
        c.base_mhz,
        c.max_mhz,
        match &c.hypervisor {
            Some(h) => esc(h),
            None => String::from("null"),
        }
    );
    for (i, f) in c.features.iter().enumerate() {
        if i > 0 {
            j.push(',');
        }
        j.push_str(&esc(f));
    }
    j.push_str("],\"caches\":[");
    for (i, k) in c.caches.iter().enumerate() {
        if i > 0 {
            j.push(',');
        }
        let _ = write!(j, "{{\"level\":{},\"type\":\"{}\",\"kb\":{},\"ways\":{},\"shared_by\":{}}}", k.level, k.kind, k.size_kb, k.ways, k.shared_by);
    }
    if let Some((min, nt, turbo)) = tune::ratio_bounds() {
        let _ = write!(j, "],\"ratios\":{{\"min\":{},\"max_non_turbo\":{},\"max_turbo\":{}}}}},", min, nt, turbo);
    } else {
        j.push_str("]},");
    }

    let _ = write!(
        j,
        "\"memory\":{{\"usable_bytes\":{},\"used_bytes\":{},\"top_of_ram\":{},\"page_table_bytes\":{},\"dimms\":[",
        m.mem.total_usable,
        telemetry::last().mem_used,
        m.mem.top_of_ram,
        m.pagetable_bytes
    );
    if let Some(s) = &m.smbios {
        for (i, d) in s.dimms.iter().enumerate() {
            if i > 0 {
                j.push(',');
            }
            let _ = write!(j, "{{\"slot\":{},\"mb\":{},\"mts\":{},\"configured_mts\":{},\"part\":{}}}", esc(&d.locator), d.size_mb, d.speed_mts, d.configured_mts, esc(&d.part));
        }
    }
    j.push_str("]},");

    let _ = write!(j, "\"display\":{{\"width\":{},\"height\":{},\"stride\":{},\"frame_us\":{}}},", m.fb.width, m.fb.height, m.fb.stride, telemetry::last().frame_us);

    j.push_str("\"pci\":[");
    for (i, d) in m.pci.iter().enumerate() {
        if i > 0 {
            j.push(',');
        }
        let _ = write!(
            j,
            "{{\"bdf\":\"{:02x}:{:02x}.{}\",\"id\":\"{:04x}:{:04x}\",\"class\":{},\"name\":{},\"driver\":{}}}",
            d.bus,
            d.dev,
            d.func,
            d.vendor,
            d.device,
            esc(d.class_name()),
            esc(d.name()),
            esc(crate::drivers::driver_for(d))
        );
    }
    j.push_str("],");

    if let Some(a) = &m.acpi {
        let _ = write!(j, "\"acpi\":{{\"oem\":{},\"tables\":[", esc(&a.oem));
        for (i, t) in a.tables.iter().enumerate() {
            if i > 0 {
                j.push(',');
            }
            j.push_str(&esc(&t.0));
        }
        let _ = write!(j, "],\"ioapics\":{},\"hpet\":{},\"s5\":{}}},", a.ioapics.len(), a.hpet.is_some(), a.s5.is_some());
    }

    let s = telemetry::last();
    let _ = write!(
        j,
        "\"live\":{{\"load_pct\":{},\"effective_mhz\":{},\"temp_c\":{},\"package_watts\":{},\"timer_hz\":{}}},",
        s.load_pct,
        if s.eff_mhz > 0 { format!("{}", s.eff_mhz) } else { String::from("null") },
        opt(s.temp_c),
        opt(s.pkg_watts_x10.map(|w| format!("{}.{}", w / 10, w % 10))),
        crate::arch::apic::TICK_HZ.load(core::sync::atomic::Ordering::Relaxed)
    );

    j.push_str("\"tunables\":[");
    let mut first = true;
    for t in tune::TUNABLES {
        let Some(v) = (t.get)() else { continue };
        if !first {
            j.push(',');
        }
        first = false;
        let _ = write!(
            j,
            "{{\"key\":\"{}\",\"value\":{},\"min\":{},\"max\":{},\"risk\":\"{}\",\"desc\":{}",
            t.key,
            v,
            t.min,
            if t.choices.is_empty() { t.max } else { t.choices.len() as i64 - 1 },
            match t.risk {
                tune::Risk::Safe => "safe",
                tune::Risk::Hardware => "hardware",
                tune::Risk::OneWay => "one-way",
            },
            esc(t.desc)
        );
        if !t.choices.is_empty() {
            j.push_str(",\"choices\":[");
            for (i, c) in t.choices.iter().enumerate() {
                if i > 0 {
                    j.push(',');
                }
                j.push_str(&esc(c));
            }
            j.push(']');
        }
        j.push('}');
    }
    j.push_str("],\"journal\":[");
    for (i, c) in tune::JOURNAL.lock().iter().rev().take(20).enumerate() {
        if i > 0 {
            j.push(',');
        }
        let _ = write!(j, "{{\"t_ms\":{},\"key\":\"{}\",\"from\":{},\"to\":{},\"by\":\"{}\",\"why\":{}}}", c.at_ms, c.key, opt(c.from), c.to, c.by, esc(&c.reason));
    }
    j.push_str("]}");
    j
}
