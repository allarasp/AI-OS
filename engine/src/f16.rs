//! IEEE half and bfloat16 conversions.

#[inline(always)]
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let em = (h as u32) & 0x7fff;
    if em >= 0x7c00 {
        return f32::from_bits(sign | 0x7f80_0000 | ((em & 0x3ff) << 13));
    }
    // shift exponent/mantissa into place and rescale by 2^112: correct for
    // normals and subnormals alike
    let v = f32::from_bits(em << 13) * f32::from_bits(0x7780_0000);
    f32::from_bits(v.to_bits() | sign)
}

#[inline(always)]
pub fn f32_to_f16(f: f32) -> u16 {
    // round-to-nearest-even, from the classic "half" conversion
    let x = f.to_bits();
    let sign = ((x >> 16) & 0x8000) as u16;
    let mut u = x & 0x7fff_ffff;
    if u >= 0x7f80_0000 {
        return sign | 0x7c00 | if u > 0x7f80_0000 { 0x200 } else { 0 };
    }
    if u >= 0x4780_0000 {
        return sign | 0x7c00; // overflow -> inf
    }
    if u < 0x3880_0000 {
        // subnormal or zero
        let v = f32::from_bits(u) + 0.5;
        return sign | (v.to_bits() - 0x3f00_0000) as u16;
    }
    let mant_odd = (u >> 13) & 1;
    u = u.wrapping_add(0xc800_0fff).wrapping_add(mant_odd);
    sign | (u >> 13) as u16
}

#[inline(always)]
pub fn bf16_to_f32(h: u16) -> f32 {
    f32::from_bits((h as u32) << 16)
}

#[inline(always)]
pub fn f32_to_bf16(f: f32) -> u16 {
    let x = f.to_bits();
    if f.is_nan() {
        return ((x >> 16) | 0x40) as u16;
    }
    ((x + 0x7fff + ((x >> 16) & 1)) >> 16) as u16
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        for h in 0..=0xffffu16 {
            let f = f16_to_f32(h);
            if f.is_nan() { continue; }
            assert_eq!(f32_to_f16(f), h, "h={:04x} f={}", h, f);
        }
    }
}
