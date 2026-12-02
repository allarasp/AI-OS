//! Legacy 8254 PIT, used only as a reference clock to calibrate the TSC and
//! LAPIC timer, and the 8259 PIC, which we mask entirely.

use super::{inb, outb};

/// Busy-wait `us` microseconds using PIT channel 2 (gate via port 0x61).
/// Returns false if the PIT never finished (clock-gated by firmware).
pub fn wait_us(us: u32) -> bool {
    let count = (1_193_182u64 * us as u64 / 1_000_000).clamp(1, 0xffff) as u16;
    unsafe {
        let p61 = inb(0x61);
        outb(0x61, (p61 & !0x02) | 0x01); // gate on, speaker off
        outb(0x43, 0b1011_0000); // ch2, lobyte/hibyte, mode 0, binary
        outb(0x42, count as u8);
        outb(0x42, (count >> 8) as u8);
        // restart counting by toggling the gate
        let g = inb(0x61) & !0x01;
        outb(0x61, g);
        outb(0x61, g | 0x01);
        let mut guard = 0u32;
        let mut done = true;
        while inb(0x61) & 0x20 == 0 {
            core::hint::spin_loop();
            guard += 1;
            // a port read takes ~0.1-1 us; generous bound, only a dead PIT hits it
            if guard > us.saturating_mul(50).max(10_000) {
                done = false;
                break;
            }
        }
        outb(0x61, p61);
        done
    }
}

pub fn disable_pic() {
    unsafe {
        // remap to 0x20/0x28 so any spurious legacy IRQ cannot alias exceptions
        outb(0x20, 0x11);
        outb(0xa0, 0x11);
        outb(0x21, 0x20);
        outb(0xa1, 0x28);
        outb(0x21, 4);
        outb(0xa1, 2);
        outb(0x21, 1);
        outb(0xa1, 1);
        outb(0x21, 0xff);
        outb(0xa1, 0xff);
    }
}
