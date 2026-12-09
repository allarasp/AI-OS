//! Integer dot products of K-quant weight rows (Q4_K, Q6_K) with Q8_0
//! quantized activations. Both K-quants are built from 32-element runs that
//! line up with the 32-element activation blocks, so no Q8_K activation
//! format is needed: Q4_K's offsets use per-block activation sums.

use crate::cpu;
use crate::f16::f16_to_f32;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

#[inline]
fn scale_min(j: usize, q: &[u8]) -> (u8, u8) {
    if j < 4 {
        (q[j] & 63, q[j + 4] & 63)
    } else {
        ((q[j + 4] & 0xF) | ((q[j - 4] >> 6) << 4), (q[j + 4] >> 4) | ((q[j] >> 6) << 4))
    }
}

/// `xs[b]` = xd[b] * sum of the 32 int8 values of activation block b.
pub fn dot_q4k(w: &[u8], xq: &[i8], xd: &[f32], xs: &[f32]) -> f32 {
    if cpu::avx2() {
        unsafe { dot_q4k_avx2(w, xq, xd, xs) }
    } else {
        dot_q4k_scalar(w, xq, xd, xs)
    }
}

pub fn dot_q4k_scalar(w: &[u8], xq: &[i8], xd: &[f32], xs: &[f32]) -> f32 {
    let mut acc = 0f32;
    for bi in 0..xd.len() / 8 {
        let b = &w[bi * 144..bi * 144 + 144];
        let d = f16_to_f32(u16::from_le_bytes([b[0], b[1]]));
        let dmin = f16_to_f32(u16::from_le_bytes([b[2], b[3]]));
        let sc = &b[4..16];
        for j in 0..4 {
            let (s1, m1) = scale_min(2 * j, sc);
            let (s2, m2) = scale_min(2 * j + 1, sc);
            let q = &b[16 + j * 32..16 + j * 32 + 32];
            let ab = bi * 8 + 2 * j;
            let (a0, a1) = (&xq[ab * 32..ab * 32 + 32], &xq[ab * 32 + 32..ab * 32 + 64]);
            let (mut s0, mut s1i) = (0i32, 0i32);
            for l in 0..32 {
                s0 += (q[l] & 0xF) as i32 * a0[l] as i32;
                s1i += (q[l] >> 4) as i32 * a1[l] as i32;
            }
            acc += d * (s1 as f32 * xd[ab] * s0 as f32 + s2 as f32 * xd[ab + 1] * s1i as f32) - dmin * (m1 as f32 * xs[ab] + m2 as f32 * xs[ab + 1]);
        }
    }
    acc
}

#[target_feature(enable = "avx2,fma")]
unsafe fn dot_q4k_avx2(w: &[u8], xq: &[i8], xd: &[f32], xs: &[f32]) -> f32 {
    let m4 = _mm256_set1_epi8(0x0F);
    let ones = _mm256_set1_epi16(1);
    let mut acc = _mm256_setzero_ps();
    let mut mins = 0f32;
    let xp = xq.as_ptr() as *const __m256i;
    for bi in 0..xd.len() / 8 {
        let b = w.as_ptr().add(bi * 144);
        let d = f16_to_f32(u16::from_le_bytes([*b, *b.add(1)]));
        let dmin = f16_to_f32(u16::from_le_bytes([*b.add(2), *b.add(3)]));
        let sc = core::slice::from_raw_parts(b.add(4), 12);
        for j in 0..4 {
            let (s1, m1) = scale_min(2 * j, sc);
            let (s2, m2) = scale_min(2 * j + 1, sc);
            let ab = bi * 8 + 2 * j;
            let qv = _mm256_loadu_si256(b.add(16 + j * 32) as *const __m256i);
            let lo = _mm256_and_si256(qv, m4);
            let hi = _mm256_and_si256(_mm256_srli_epi16(qv, 4), m4);
            let p0 = _mm256_madd_epi16(_mm256_maddubs_epi16(lo, _mm256_loadu_si256(xp.add(ab))), ones);
            let p1 = _mm256_madd_epi16(_mm256_maddubs_epi16(hi, _mm256_loadu_si256(xp.add(ab + 1))), ones);
            acc = _mm256_fmadd_ps(_mm256_cvtepi32_ps(p0), _mm256_set1_ps(d * s1 as f32 * *xd.get_unchecked(ab)), acc);
            acc = _mm256_fmadd_ps(_mm256_cvtepi32_ps(p1), _mm256_set1_ps(d * s2 as f32 * *xd.get_unchecked(ab + 1)), acc);
            mins += dmin * (m1 as f32 * *xs.get_unchecked(ab) + m2 as f32 * *xs.get_unchecked(ab + 1));
        }
    }
    hsum(acc) - mins
}

pub fn dot_q6k(w: &[u8], xq: &[i8], xd: &[f32]) -> f32 {
    if cpu::avx2() {
        unsafe { dot_q6k_avx2(w, xq, xd) }
    } else {
        dot_q6k_scalar(w, xq, xd)
    }
}

pub fn dot_q6k_scalar(w: &[u8], xq: &[i8], xd: &[f32]) -> f32 {
    let mut acc = 0f32;
    for bi in 0..xd.len() / 8 {
        let b = &w[bi * 210..bi * 210 + 210];
        let d = f16_to_f32(u16::from_le_bytes([b[208], b[209]]));
        for n in 0..2 {
            let ql = &b[n * 64..];
            let qh = &b[128 + n * 32..];
            let sc = &b[192 + n * 8..];
            for r in 0..4 {
                let ab = bi * 8 + n * 4 + r;
                let a = &xq[ab * 32..ab * 32 + 32];
                let mut s = 0i32;
                for l in 0..32 {
                    let q = match r {
                        0 => (ql[l] & 0xF) | ((qh[l] & 3) << 4),
                        1 => (ql[l + 32] & 0xF) | (((qh[l] >> 2) & 3) << 4),
                        2 => (ql[l] >> 4) | (((qh[l] >> 4) & 3) << 4),
                        _ => (ql[l + 32] >> 4) | (((qh[l] >> 6) & 3) << 4),
                    } as i32
                        - 32;
                    s += q * a[l] as i32 * sc[2 * r + l / 16] as i8 as i32;
                }
                acc += d * xd[ab] * s as f32;
            }
        }
    }
    acc
}

#[target_feature(enable = "avx2,fma")]
unsafe fn dot_q6k_avx2(w: &[u8], xq: &[i8], xd: &[f32]) -> f32 {
    let m4 = _mm256_set1_epi8(0x0F);
    let m2 = _mm256_set1_epi8(3);
    let k32 = _mm256_set1_epi8(32);
    let mut acc = _mm256_setzero_ps();
    let xp = xq.as_ptr() as *const __m256i;
    for bi in 0..xd.len() / 8 {
        let b = w.as_ptr().add(bi * 210);
        let d = f16_to_f32(u16::from_le_bytes([*b.add(208), *b.add(209)]));
        for n in 0..2 {
            let ql_a = _mm256_loadu_si256(b.add(n * 64) as *const __m256i);
            let ql_b = _mm256_loadu_si256(b.add(n * 64 + 32) as *const __m256i);
            let qh = _mm256_loadu_si256(b.add(128 + n * 32) as *const __m256i);
            let sc = b.add(192 + n * 8) as *const i8;
            let q = [
                _mm256_or_si256(_mm256_and_si256(ql_a, m4), _mm256_slli_epi16(_mm256_and_si256(qh, m2), 4)),
                _mm256_or_si256(_mm256_and_si256(ql_b, m4), _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 2), m2), 4)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(ql_a, 4), m4), _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 4), m2), 4)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(ql_b, 4), m4), _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 6), m2), 4)),
            ];
            for (r, qr) in q.iter().enumerate() {
                let ab = bi * 8 + n * 4 + r;
                let a = _mm256_loadu_si256(xp.add(ab));
                let p = _mm256_sub_epi16(_mm256_maddubs_epi16(*qr, a), _mm256_maddubs_epi16(k32, a));
                let s = _mm256_set_m128i(_mm_set1_epi16(*sc.add(2 * r + 1) as i16), _mm_set1_epi16(*sc.add(2 * r) as i16));
                let p = _mm256_madd_epi16(p, s);
                acc = _mm256_fmadd_ps(_mm256_cvtepi32_ps(p), _mm256_set1_ps(d * *xd.get_unchecked(ab)), acc);
            }
        }
    }
    hsum(acc)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn hsum(v: __m256) -> f32 {
    let s = _mm_add_ps(_mm256_castps256_ps128(v), _mm256_extractf128_ps(v, 1));
    let s = _mm_add_ps(s, _mm_movehl_ps(s, s));
    let s = _mm_add_ss(s, _mm_movehdup_ps(s));
    _mm_cvtss_f32(s)
}

// ------------------------------------------------- Q8_K activations

/// Activations quantized per 256 values (llama.cpp's Q8_K): int8 values,
/// one scale per 256, and the int sum of every 32 values (for Q4_K mins).
pub struct Q8K {
    pub q: alloc::vec::Vec<i8>,
    pub d: alloc::vec::Vec<f32>,
    /// sum of each 16 quantized values (as llama.cpp's block_q8_K.bsums)
    pub bs: alloc::vec::Vec<i16>,
    pub cols: usize,
}

impl Q8K {
    pub fn new(x: &[f32], b: usize, cols: usize) -> Q8K {
        let nb = cols / 256;
        let mut q = alloc::vec![0i8; b * cols];
        let mut d = alloc::vec![0f32; b * nb];
        let mut bs = alloc::vec![0i16; b * nb * 16];
        for blk in 0..b * nb {
            let xs = &x[blk * 256..blk * 256 + 256];
            let amax = xs.iter().fold(0f32, |m, v| m.max(v.abs()));
            let dd = amax / 127.0;
            let id = if amax > 0.0 { 127.0 / amax } else { 0.0 };
            d[blk] = dd;
            let qq = &mut q[blk * 256..blk * 256 + 256];
            if cpu::avx2() {
                unsafe { quant_256_avx2(xs, qq, id) };
            } else {
                for i in 0..256 {
                    qq[i] = libm::roundf(xs[i] * id) as i8;
                }
            }
            for j in 0..16 {
                bs[blk * 16 + j] = qq[j * 16..j * 16 + 16].iter().map(|&v| v as i32).sum::<i32>() as i16;
            }
        }
        Q8K { q, d, bs, cols }
    }
    #[inline]
    pub fn row(&self, t: usize) -> (&[i8], &[f32], &[i16]) {
        let nb = self.cols / 256;
        (&self.q[t * self.cols..(t + 1) * self.cols], &self.d[t * nb..(t + 1) * nb], &self.bs[t * nb * 16..(t + 1) * nb * 16])
    }
}

#[target_feature(enable = "avx2,fma")]
unsafe fn quant_256_avx2(x: &[f32], q: &mut [i8], id: f32) {
    let mul = _mm256_set1_ps(id);
    let perm = _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7);
    for c in 0..8 {
        let p = x.as_ptr().add(c * 32);
        let r = |v| _mm256_cvtps_epi32(_mm256_round_ps(_mm256_mul_ps(v, mul), _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC));
        let (i0, i1, i2, i3) = (r(_mm256_loadu_ps(p)), r(_mm256_loadu_ps(p.add(8))), r(_mm256_loadu_ps(p.add(16))), r(_mm256_loadu_ps(p.add(24))));
        let s = _mm256_packs_epi16(_mm256_packs_epi32(i0, i1), _mm256_packs_epi32(i2, i3));
        _mm256_storeu_si256(q.as_mut_ptr().add(c * 32) as *mut __m256i, _mm256_permutevar8x32_epi32(s, perm));
    }
}

/// Q4_K row x up to 4 Q8_K activation rows (`n` of them) -> out[..n].
/// The weight nibbles and scales are decoded once for all rows.
pub fn dot_q4k_q8k(w: &[u8], a: &[(&[i8], &[f32], &[i16])], out: &mut [f32]) {
    if cpu::avx2() {
        unsafe { dot_q4k_q8k_avx2(w, a, out) }
    } else {
        for (t, (q, d, bs)) in a.iter().enumerate() {
            let mut acc = 0f32;
            for bi in 0..d.len() {
                let b = &w[bi * 144..bi * 144 + 144];
                let dw = f16_to_f32(u16::from_le_bytes([b[0], b[1]]));
                let mw = f16_to_f32(u16::from_le_bytes([b[2], b[3]]));
                let (mut si, mut mi) = (0i32, 0i32);
                for j in 0..8 {
                    let (sc, m) = scale_min(j, &b[4..16]);
                    let qs = &b[16 + (j / 2) * 32..16 + (j / 2) * 32 + 32];
                    let x = &q[bi * 256 + j * 32..bi * 256 + j * 32 + 32];
                    let s: i32 = (0..32).map(|l| (if j % 2 == 0 { qs[l] & 0xF } else { qs[l] >> 4 }) as i32 * x[l] as i32).sum();
                    si += sc as i32 * s;
                    mi += m as i32 * (bs[bi * 16 + 2 * j] as i32 + bs[bi * 16 + 2 * j + 1] as i32);
                }
                acc += d[bi] * (dw * si as f32 - mw * mi as f32);
            }
            out[t] = acc;
        }
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn dot_q4k_q8k_avx2(w: &[u8], a: &[(&[i8], &[f32], &[i16])], out: &mut [f32]) {
    match a.len() {
        4 => dot_q4k_q8k_n::<4>(w, a, out),
        3 => dot_q4k_q8k_n::<3>(w, a, out),
        2 => dot_q4k_q8k_n::<2>(w, a, out),
        _ => dot_q4k_q8k_n::<1>(w, a, out),
    }
}

/// Q4_K row x NT Q8_K rows (NT constant: the sums stay in registers).
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn dot_q4k_q8k_n<const NT: usize>(w: &[u8], a: &[(&[i8], &[f32], &[i16])], out: &mut [f32]) {
    let n = NT;
    let xs: [*const i8; NT] = core::array::from_fn(|t| a[t].0.as_ptr());
    let m4 = _mm256_set1_epi8(0x0F);
    let mut acc = [_mm256_setzero_ps(); NT];
    for bi in 0..a[0].1.len() {
        let b = w.as_ptr().add(bi * 144);
        let dd = _mm_cvtph_ps(_mm_cvtsi32_si128((b as *const i32).read_unaligned()));
        let (dw, mw) = (_mm_cvtss_f32(dd), _mm_cvtss_f32(_mm_shuffle_ps(dd, dd, 1)));
        let (sc, mn) = unpack_scales(core::slice::from_raw_parts(b.add(4), 12));
        // mins: one 16 x i16 multiply-add per token instead of 8 scalar ones
        let mn16 = mins16(&mn);
        let mut sumi = [_mm256_setzero_si256(); NT];
        for j in 0..4 {
            let qv = _mm256_loadu_si256(b.add(16 + j * 32) as *const __m256i);
            let lo = _mm256_and_si256(qv, m4);
            let hi = _mm256_and_si256(_mm256_srli_epi16(qv, 4), m4);
            let (s0, s1) = (_mm256_set1_epi16(sc[2 * j] as i16), _mm256_set1_epi16(sc[2 * j + 1] as i16));
            for t in 0..n {
                let xp = xs[t].add(bi * 256 + j * 64) as *const __m256i;
                let p0 = _mm256_madd_epi16(_mm256_maddubs_epi16(lo, _mm256_loadu_si256(xp)), s0);
                let p1 = _mm256_madd_epi16(_mm256_maddubs_epi16(hi, _mm256_loadu_si256(xp.add(1))), s1);
                sumi[t] = _mm256_add_epi32(sumi[t], _mm256_add_epi32(p0, p1));
            }
        }
        for t in 0..n {
            let dy = *a[t].1.get_unchecked(bi);
            acc[t] = _mm256_fmadd_ps(_mm256_set1_ps(dw * dy), _mm256_cvtepi32_ps(sumi[t]), acc[t]);
            let mi = _mm256_madd_epi16(mn16, _mm256_loadu_si256(a[t].2.as_ptr().add(bi * 16) as *const __m256i));
            acc[t] = _mm256_fmadd_ps(_mm256_set1_ps(-mw * dy), _mm256_cvtepi32_ps(mi), acc[t]);
        }
    }
    for t in 0..n {
        out[t] = hsum(acc[t]);
    }
}

/// Q6_K row x up to 4 Q8_K activation rows.
pub fn dot_q6k_q8k(w: &[u8], a: &[(&[i8], &[f32], &[i16])], out: &mut [f32]) {
    if cpu::avx2() {
        unsafe { dot_q6k_q8k_avx2(w, a, out) }
    } else {
        for (t, (q, d, _)) in a.iter().enumerate() {
            let mut acc = 0f32;
            for bi in 0..d.len() {
                let b = &w[bi * 210..bi * 210 + 210];
                let dw = f16_to_f32(u16::from_le_bytes([b[208], b[209]]));
                let mut si = 0i32;
                for n in 0..2 {
                    let (ql, qh, sc) = (&b[n * 64..], &b[128 + n * 32..], &b[192 + n * 8..]);
                    for r in 0..4 {
                        let x = &q[bi * 256 + n * 128 + r * 32..];
                        for l in 0..32 {
                            let v = match r {
                                0 => (ql[l] & 0xF) | ((qh[l] & 3) << 4),
                                1 => (ql[l + 32] & 0xF) | (((qh[l] >> 2) & 3) << 4),
                                2 => (ql[l] >> 4) | (((qh[l] >> 4) & 3) << 4),
                                _ => (ql[l + 32] >> 4) | (((qh[l] >> 6) & 3) << 4),
                            } as i32
                                - 32;
                            si += v * x[l] as i32 * sc[2 * r + l / 16] as i8 as i32;
                        }
                    }
                }
                acc += dw * d[bi] * si as f32;
            }
            out[t] = acc;
        }
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn dot_q6k_q8k_avx2(w: &[u8], a: &[(&[i8], &[f32], &[i16])], out: &mut [f32]) {
    match a.len() {
        4 => dot_q6k_q8k_n::<4>(w, a, out),
        3 => dot_q6k_q8k_n::<3>(w, a, out),
        2 => dot_q6k_q8k_n::<2>(w, a, out),
        _ => dot_q6k_q8k_n::<1>(w, a, out),
    }
}

/// Q6_K row x NT Q8_K rows; NT is a constant so the per-token sums stay
/// in registers.
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn dot_q6k_q8k_n<const NT: usize>(w: &[u8], a: &[(&[i8], &[f32], &[i16])], out: &mut [f32]) {
    let nt = NT;
    let xs: [*const i8; NT] = core::array::from_fn(|t| a[t].0.as_ptr());
    let m4 = _mm256_set1_epi8(0x0F);
    let m2 = _mm256_set1_epi8(3);
    let mut acc = [_mm256_setzero_ps(); NT];
    for bi in 0..a[0].1.len() {
        let b = w.as_ptr().add(bi * 210);
        let dw = _mm_cvtss_f32(_mm_cvtph_ps(_mm_cvtsi32_si128((b.add(208) as *const u16).read_unaligned() as i32)));
        let mut sumi = [_mm256_setzero_si256(); NT];
        for n in 0..2 {
            let ql_a = _mm256_loadu_si256(b.add(n * 64) as *const __m256i);
            let ql_b = _mm256_loadu_si256(b.add(n * 64 + 32) as *const __m256i);
            let qh = _mm256_loadu_si256(b.add(128 + n * 32) as *const __m256i);
            let sc = b.add(192 + n * 8) as *const i8;
            let q = [
                _mm256_or_si256(_mm256_and_si256(ql_a, m4), _mm256_slli_epi16(_mm256_and_si256(qh, m2), 4)),
                _mm256_or_si256(_mm256_and_si256(ql_b, m4), _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 2), m2), 4)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(ql_a, 4), m4), _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 4), m2), 4)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(ql_b, 4), m4), _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 6), m2), 4)),
            ];
            for (r, qr) in q.iter().enumerate() {
                let s = _mm256_set_m128i(_mm_set1_epi16(*sc.add(2 * r + 1) as i16), _mm_set1_epi16(*sc.add(2 * r) as i16));
                for t in 0..nt {
                    let x = _mm256_loadu_si256(xs[t].add(bi * 256 + n * 128 + r * 32) as *const __m256i);
                    sumi[t] = _mm256_add_epi32(sumi[t], _mm256_madd_epi16(_mm256_maddubs_epi16(*qr, x), s));
                }
            }
        }
        // the -32 offset of every weight: 32 * sum(scale_k * sum16_k)
        let sc16 = _mm256_cvtepi8_epi16(_mm_loadu_si128(b.add(192) as *const __m128i));
        for t in 0..nt {
            let dy = dw * *a[t].1.get_unchecked(bi);
            let off = _mm256_madd_epi16(sc16, _mm256_loadu_si256(a[t].2.as_ptr().add(bi * 16) as *const __m256i));
            acc[t] = _mm256_fmadd_ps(_mm256_set1_ps(dy), _mm256_cvtepi32_ps(sumi[t]), acc[t]);
            acc[t] = _mm256_fmadd_ps(_mm256_set1_ps(-32.0 * dy), _mm256_cvtepi32_ps(off), acc[t]);
        }
    }
    for t in 0..nt {
        out[t] = hsum(acc[t]);
    }
}

/// The 8 mins as 16 x i16, each twice (one per 16-value sum).
#[inline(always)]
unsafe fn mins16(mn: &[u8; 8]) -> __m256i {
    let dup = _mm_shuffle_epi8(_mm_loadl_epi64(mn.as_ptr() as *const __m128i), _mm_setr_epi8(0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7));
    _mm256_cvtepu8_epi16(dup)
}

/// The 8 six-bit scales and 8 mins of a Q4_K block (llama.cpp's bit trick).
#[inline(always)]
fn unpack_scales(sc: &[u8]) -> ([u8; 8], [u8; 8]) {
    const K1: u32 = 0x3f3f3f3f;
    const K2: u32 = 0x0f0f0f0f;
    const K3: u32 = 0x03030303;
    let mut u = [u32::from_le_bytes([sc[0], sc[1], sc[2], sc[3]]), u32::from_le_bytes([sc[4], sc[5], sc[6], sc[7]]), u32::from_le_bytes([sc[8], sc[9], sc[10], sc[11]]), 0];
    u[3] = ((u[2] >> 4) & K2) | (((u[1] >> 6) & K3) << 4);
    let aux = u[1] & K1;
    u[1] = (u[2] & K2) | (((u[0] >> 6) & K3) << 4);
    u[2] = aux;
    u[0] &= K1;
    let s = [u[0].to_le_bytes(), u[1].to_le_bytes()];
    let m = [u[2].to_le_bytes(), u[3].to_le_bytes()];
    ([s[0][0], s[0][1], s[0][2], s[0][3], s[1][0], s[1][1], s[1][2], s[1][3]], [m[0][0], m[0][1], m[0][2], m[0][3], m[1][0], m[1][1], m[1][2], m[1][3]])
}

/// One Q4_K row x one Q8_K activation row (the generation path).
pub fn dot_q4k_q8k_1(w: &[u8], q: &[i8], d: &[f32], bs: &[i16]) -> f32 {
    if cpu::avx2() {
        unsafe { dot_q4k_q8k_1_avx2(w, q, d, bs) }
    } else {
        let mut o = [0f32; 4];
        dot_q4k_q8k(w, &[(q, d, bs)], &mut o);
        o[0]
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn dot_q4k_q8k_1_avx2(w: &[u8], q: &[i8], d: &[f32], bs: &[i16]) -> f32 {
    let m4 = _mm256_set1_epi8(0x0F);
    let mut acc = _mm256_setzero_ps();
    let xp = q.as_ptr() as *const __m256i;
    for bi in 0..d.len() {
        let b = w.as_ptr().add(bi * 144);
        let dd = _mm_cvtph_ps(_mm_cvtsi32_si128((b as *const i32).read_unaligned()));
        let (dw, mw) = (_mm_cvtss_f32(dd), _mm_cvtss_f32(_mm_shuffle_ps(dd, dd, 1)));
        let (sc, mn) = unpack_scales(core::slice::from_raw_parts(b.add(4), 12));
        let mut sumi = _mm256_setzero_si256();
        for j in 0..4 {
            let qv = _mm256_loadu_si256(b.add(16 + j * 32) as *const __m256i);
            let lo = _mm256_and_si256(qv, m4);
            let hi = _mm256_and_si256(_mm256_srli_epi16(qv, 4), m4);
            let x = xp.add(bi * 8 + 2 * j);
            let p0 = _mm256_madd_epi16(_mm256_maddubs_epi16(lo, _mm256_loadu_si256(x)), _mm256_set1_epi16(sc[2 * j] as i16));
            let p1 = _mm256_madd_epi16(_mm256_maddubs_epi16(hi, _mm256_loadu_si256(x.add(1))), _mm256_set1_epi16(sc[2 * j + 1] as i16));
            sumi = _mm256_add_epi32(sumi, _mm256_add_epi32(p0, p1));
        }
        let dy = *d.get_unchecked(bi);
        acc = _mm256_fmadd_ps(_mm256_set1_ps(dw * dy), _mm256_cvtepi32_ps(sumi), acc);
        let mi = _mm256_madd_epi16(mins16(&mn), _mm256_loadu_si256(bs.as_ptr().add(bi * 16) as *const __m256i));
        acc = _mm256_fmadd_ps(_mm256_set1_ps(-mw * dy), _mm256_cvtepi32_ps(mi), acc);
    }
    hsum(acc)
}

/// One Q6_K row x one Q8_K activation row.
pub fn dot_q6k_q8k_1(w: &[u8], q: &[i8], d: &[f32], bs: &[i16]) -> f32 {
    if cpu::avx2() {
        unsafe { dot_q6k_q8k_1_avx2(w, q, d) }
    } else {
        let mut o = [0f32; 4];
        dot_q6k_q8k(w, &[(q, d, bs)], &mut o);
        o[0]
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn dot_q6k_q8k_1_avx2(w: &[u8], q: &[i8], d: &[f32]) -> f32 {
    let m4 = _mm256_set1_epi8(0x0F);
    let m2 = _mm256_set1_epi8(3);
    let k32 = _mm256_set1_epi8(32);
    let mut acc = _mm256_setzero_ps();
    for bi in 0..d.len() {
        let b = w.as_ptr().add(bi * 210);
        let dw = _mm_cvtss_f32(_mm_cvtph_ps(_mm_cvtsi32_si128((b.add(208) as *const u16).read_unaligned() as i32)));
        let mut sumi = _mm256_setzero_si256();
        for n in 0..2 {
            let ql_a = _mm256_loadu_si256(b.add(n * 64) as *const __m256i);
            let ql_b = _mm256_loadu_si256(b.add(n * 64 + 32) as *const __m256i);
            let qh = _mm256_loadu_si256(b.add(128 + n * 32) as *const __m256i);
            let sc = b.add(192 + n * 8) as *const i8;
            let q4 = [
                _mm256_or_si256(_mm256_and_si256(ql_a, m4), _mm256_slli_epi16(_mm256_and_si256(qh, m2), 4)),
                _mm256_or_si256(_mm256_and_si256(ql_b, m4), _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 2), m2), 4)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(ql_a, 4), m4), _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 4), m2), 4)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(ql_b, 4), m4), _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(qh, 6), m2), 4)),
            ];
            let xb = q.as_ptr().add(bi * 256 + n * 128);
            for r in 0..4 {
                let s = _mm256_set_m128i(_mm_set1_epi16(*sc.add(2 * r + 1) as i16), _mm_set1_epi16(*sc.add(2 * r) as i16));
                let x = _mm256_loadu_si256(xb.add(r * 32) as *const __m256i);
                let p = _mm256_sub_epi16(_mm256_maddubs_epi16(q4[r], x), _mm256_maddubs_epi16(k32, x));
                sumi = _mm256_add_epi32(sumi, _mm256_madd_epi16(p, s));
            }
        }
        acc = _mm256_fmadd_ps(_mm256_set1_ps(dw * *d.get_unchecked(bi)), _mm256_cvtepi32_ps(sumi), acc);
    }
    hsum(acc)
}
