//! Numeric kernels: scalar reference versions and AVX2/FMA versions.
//! Every public function dispatches on `cpu::avx2()`.

use crate::cpu;
use crate::f16::{bf16_to_f32, f16_to_f32, f32_to_f16};
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

pub const QK: usize = 32;

// ---------------------------------------------------------------- activations

/// Quantize `x` (len multiple of 32) to Q8_0 blocks: int8 values in `q`,
/// one scale per block in `d` (rounded through f16 like ggml's block_q8_0).
pub fn quantize_q8(x: &[f32], q: &mut [i8], d: &mut [f32]) {
    debug_assert!(x.len() % QK == 0);
    if cpu::avx2() {
        unsafe { quantize_q8_avx2(x, q, d) }
    } else {
        for (b, xs) in x.chunks_exact(QK).enumerate() {
            let amax = xs.iter().fold(0f32, |m, v| m.max(v.abs()));
            let dd = amax / 127.0;
            let id = if dd != 0.0 { 1.0 / dd } else { 0.0 };
            d[b] = f16_to_f32(f32_to_f16(dd));
            for (i, v) in xs.iter().enumerate() {
                q[b * QK + i] = libm::roundf(v * id) as i8;
            }
        }
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn quantize_q8_avx2(x: &[f32], q: &mut [i8], d: &mut [f32]) {
    let sign = _mm256_set1_ps(-0.0);
    for b in 0..x.len() / QK {
        let p = x.as_ptr().add(b * QK);
        let v0 = _mm256_loadu_ps(p);
        let v1 = _mm256_loadu_ps(p.add(8));
        let v2 = _mm256_loadu_ps(p.add(16));
        let v3 = _mm256_loadu_ps(p.add(24));
        let mut m = _mm256_max_ps(_mm256_andnot_ps(sign, v0), _mm256_andnot_ps(sign, v1));
        m = _mm256_max_ps(m, _mm256_andnot_ps(sign, v2));
        m = _mm256_max_ps(m, _mm256_andnot_ps(sign, v3));
        let m4 = _mm_max_ps(_mm256_extractf128_ps(m, 1), _mm256_castps256_ps128(m));
        let m4 = _mm_max_ps(m4, _mm_movehl_ps(m4, m4));
        let m4 = _mm_max_ss(m4, _mm_movehdup_ps(m4));
        let amax = _mm_cvtss_f32(m4);
        let dd = amax / 127.0;
        let id = if dd != 0.0 { 127.0 / amax } else { 0.0 };
        d[b] = f16_to_f32(f32_to_f16(dd));
        let mul = _mm256_set1_ps(id);
        let r = |v| _mm256_cvtps_epi32(_mm256_round_ps(_mm256_mul_ps(v, mul), _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC));
        let (i0, i1, i2, i3) = (r(v0), r(v1), r(v2), r(v3));
        // pack 32 x i32 -> 32 x i8, then undo the lane interleave of packs
        let a = _mm256_packs_epi32(i0, i1);
        let c = _mm256_packs_epi32(i2, i3);
        let s = _mm256_packs_epi16(a, c);
        let perm = _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7);
        let s = _mm256_permutevar8x32_epi32(s, perm);
        _mm256_storeu_si256(q.as_mut_ptr().add(b * QK) as *mut __m256i, s);
    }
}

// ------------------------------------------------------------ weight dots

/// Dot product of one Q8_0 weight row (34-byte blocks) with a quantized
/// activation row.
#[inline]
pub fn dot_q8_0(w: &[u8], xq: &[i8], xd: &[f32]) -> f32 {
    let nb = xd.len();
    debug_assert!(w.len() >= nb * 34);
    if cpu::avx2() {
        unsafe { dot_q8_0_avx2(w.as_ptr(), xq.as_ptr(), xd.as_ptr(), nb) }
    } else {
        let mut s = 0f32;
        for b in 0..nb {
            let blk = &w[b * 34..b * 34 + 34];
            let dw = f16_to_f32(u16::from_le_bytes([blk[0], blk[1]]));
            let mut si = 0i32;
            for i in 0..QK {
                si += blk[2 + i] as i8 as i32 * xq[b * QK + i] as i32;
            }
            s += si as f32 * dw * xd[b];
        }
        s
    }
}

#[inline(always)]
unsafe fn hsum(v: __m256) -> f32 {
    let x = _mm_add_ps(_mm256_extractf128_ps(v, 1), _mm256_castps256_ps128(v));
    let x = _mm_add_ps(x, _mm_movehl_ps(x, x));
    let x = _mm_add_ss(x, _mm_movehdup_ps(x));
    _mm_cvtss_f32(x)
}

#[inline(always)]
unsafe fn mul_sum_i8(w: __m256i, x: __m256i) -> __m256 {
    let ax = _mm256_sign_epi8(w, w);
    let sy = _mm256_sign_epi8(x, w);
    let p16 = _mm256_maddubs_epi16(ax, sy);
    _mm256_cvtepi32_ps(_mm256_madd_epi16(p16, _mm256_set1_epi16(1)))
}

#[inline(always)]
unsafe fn h2f(p: *const u8) -> f32 {
    f16_to_f32(core::ptr::read_unaligned(p as *const u16))
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn dot_q8_0_avx2(w: *const u8, xq: *const i8, xd: *const f32, nb: usize) -> f32 {
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut b = 0;
    while b + 1 < nb {
        let p0 = w.add(b * 34);
        let p1 = w.add(b * 34 + 34);
        let d0 = _mm256_set1_ps(h2f(p0) * *xd.add(b));
        let d1 = _mm256_set1_ps(h2f(p1) * *xd.add(b + 1));
        let w0 = _mm256_loadu_si256(p0.add(2) as *const __m256i);
        let w1 = _mm256_loadu_si256(p1.add(2) as *const __m256i);
        let x0 = _mm256_loadu_si256(xq.add(b * QK) as *const __m256i);
        let x1 = _mm256_loadu_si256(xq.add(b * QK + QK) as *const __m256i);
        acc0 = _mm256_fmadd_ps(d0, mul_sum_i8(w0, x0), acc0);
        acc1 = _mm256_fmadd_ps(d1, mul_sum_i8(w1, x1), acc1);
        b += 2;
    }
    if b < nb {
        let p0 = w.add(b * 34);
        let d0 = _mm256_set1_ps(h2f(p0) * *xd.add(b));
        let w0 = _mm256_loadu_si256(p0.add(2) as *const __m256i);
        let x0 = _mm256_loadu_si256(xq.add(b * QK) as *const __m256i);
        acc0 = _mm256_fmadd_ps(d0, mul_sum_i8(w0, x0), acc0);
    }
    hsum(_mm256_add_ps(acc0, acc1))
}

/// Four activation rows against one Q8_0 weight row: the weight block is
/// loaded once per four dots (prompt processing / training batches).
pub fn dot_q8_0_x4(w: &[u8], xq: [&[i8]; 4], xd: [&[f32]; 4], out: &mut [f32; 4]) {
    if cpu::avx2() {
        unsafe { dot_q8_0_x4_avx2(w.as_ptr(), xq, xd, out) }
    } else {
        for i in 0..4 {
            out[i] = dot_q8_0(w, xq[i], xd[i]);
        }
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn dot_q8_0_x4_avx2(w: *const u8, xq: [&[i8]; 4], xd: [&[f32]; 4], out: &mut [f32; 4]) {
    let nb = xd[0].len();
    let mut acc = [_mm256_setzero_ps(); 4];
    for b in 0..nb {
        let p = w.add(b * 34);
        let dw = h2f(p);
        let wv = _mm256_loadu_si256(p.add(2) as *const __m256i);
        let ax = _mm256_sign_epi8(wv, wv);
        for i in 0..4 {
            let xv = _mm256_loadu_si256(xq[i].as_ptr().add(b * QK) as *const __m256i);
            let sy = _mm256_sign_epi8(xv, wv);
            let p16 = _mm256_maddubs_epi16(ax, sy);
            let s = _mm256_cvtepi32_ps(_mm256_madd_epi16(p16, _mm256_set1_epi16(1)));
            acc[i] = _mm256_fmadd_ps(_mm256_set1_ps(dw * *xd[i].get_unchecked(b)), s, acc[i]);
        }
    }
    for i in 0..4 {
        out[i] = hsum(acc[i]);
    }
}

pub fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    debug_assert_eq!(a.len(), b.len());
    if cpu::avx2() {
        unsafe { dot_f32_avx2(a, b) }
    } else {
        a.iter().zip(b).map(|(x, y)| x * y).sum()
    }
}

#[target_feature(enable = "avx2,fma")]
unsafe fn dot_f32_avx2(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len();
    let (pa, pb) = (a.as_ptr(), b.as_ptr());
    let mut acc = [_mm256_setzero_ps(); 4];
    let mut i = 0;
    while i + 32 <= n {
        for k in 0..4 {
            acc[k] = _mm256_fmadd_ps(_mm256_loadu_ps(pa.add(i + 8 * k)), _mm256_loadu_ps(pb.add(i + 8 * k)), acc[k]);
        }
        i += 32;
    }
    while i + 8 <= n {
        acc[0] = _mm256_fmadd_ps(_mm256_loadu_ps(pa.add(i)), _mm256_loadu_ps(pb.add(i)), acc[0]);
        i += 8;
    }
    let mut s = hsum(_mm256_add_ps(_mm256_add_ps(acc[0], acc[1]), _mm256_add_ps(acc[2], acc[3])));
    while i < n {
        s += a[i] * b[i];
        i += 1;
    }
    s
}

/// Dot of an f16 row with an f32 vector.
pub fn dot_f16(w: &[u8], x: &[f32]) -> f32 {
    if cpu::avx2() {
        unsafe { dot_f16_avx2(w.as_ptr() as *const u16, x) }
    } else {
        x.iter().enumerate().map(|(i, v)| v * f16_to_f32(u16::from_le_bytes([w[2 * i], w[2 * i + 1]]))).sum()
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn dot_f16_avx2(w: *const u16, x: &[f32]) -> f32 {
    let n = x.len();
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut i = 0;
    while i + 16 <= n {
        let w0 = _mm256_cvtph_ps(_mm_loadu_si128(w.add(i) as *const __m128i));
        let w1 = _mm256_cvtph_ps(_mm_loadu_si128(w.add(i + 8) as *const __m128i));
        acc0 = _mm256_fmadd_ps(w0, _mm256_loadu_ps(x.as_ptr().add(i)), acc0);
        acc1 = _mm256_fmadd_ps(w1, _mm256_loadu_ps(x.as_ptr().add(i + 8)), acc1);
        i += 16;
    }
    let mut s = hsum(_mm256_add_ps(acc0, acc1));
    while i < n {
        s += f16_to_f32(core::ptr::read_unaligned(w.add(i))) * x[i];
        i += 1;
    }
    s
}

pub fn dot_bf16(w: &[u8], x: &[f32]) -> f32 {
    if cpu::avx2() {
        unsafe { dot_bf16_avx2(w.as_ptr() as *const u16, x) }
    } else {
        x.iter().enumerate().map(|(i, v)| v * bf16_to_f32(u16::from_le_bytes([w[2 * i], w[2 * i + 1]]))).sum()
    }
}

#[target_feature(enable = "avx2,fma")]
unsafe fn dot_bf16_avx2(w: *const u16, x: &[f32]) -> f32 {
    let n = x.len();
    let mut acc = _mm256_setzero_ps();
    let mut i = 0;
    while i + 8 <= n {
        let h = _mm_loadu_si128(w.add(i) as *const __m128i);
        let f = _mm256_castsi256_ps(_mm256_slli_epi32(_mm256_cvtepu16_epi32(h), 16));
        acc = _mm256_fmadd_ps(f, _mm256_loadu_ps(x.as_ptr().add(i)), acc);
        i += 8;
    }
    let mut s = hsum(acc);
    while i < n {
        s += bf16_to_f32(core::ptr::read_unaligned(w.add(i))) * x[i];
        i += 1;
    }
    s
}

// ------------------------------------------------------------- vector ops

/// y += a * x
pub fn axpy(a: f32, x: &[f32], y: &mut [f32]) {
    if cpu::avx2() {
        unsafe { axpy_avx2(a, x, y) }
    } else {
        for (yi, xi) in y.iter_mut().zip(x) {
            *yi += a * xi;
        }
    }
}

#[target_feature(enable = "avx2,fma")]
unsafe fn axpy_avx2(a: f32, x: &[f32], y: &mut [f32]) {
    let n = x.len().min(y.len());
    let av = _mm256_set1_ps(a);
    let mut i = 0;
    while i + 8 <= n {
        let yv = _mm256_loadu_ps(y.as_ptr().add(i));
        _mm256_storeu_ps(y.as_mut_ptr().add(i), _mm256_fmadd_ps(av, _mm256_loadu_ps(x.as_ptr().add(i)), yv));
        i += 8;
    }
    while i < n {
        y[i] += a * x[i];
        i += 1;
    }
}

pub fn rmsnorm(out: &mut [f32], x: &[f32], w: &[f32], eps: f32) {
    let ss = dot_f32(x, x) / x.len() as f32;
    let s = 1.0 / libm::sqrtf(ss + eps);
    for i in 0..x.len() {
        out[i] = x[i] * s * w[i];
    }
}

/// In-place RMS norm (used for Qwen3's per-head q/k norms).
pub fn rmsnorm_inplace(x: &mut [f32], w: &[f32], eps: f32) {
    let ss = dot_f32(x, x) / x.len() as f32;
    let s = 1.0 / libm::sqrtf(ss + eps);
    for i in 0..x.len() {
        x[i] = x[i] * s * w[i];
    }
}

pub fn softmax(x: &mut [f32]) {
    let m = x.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
    let mut s = 0.0;
    for v in x.iter_mut() {
        *v = libm::expf(*v - m);
        s += *v;
    }
    let inv = 1.0 / s;
    for v in x.iter_mut() {
        *v *= inv;
    }
}

#[inline]
pub fn silu(x: f32) -> f32 {
    x / (1.0 + libm::expf(-x))
}

/// Dequantize one row of any supported type into f32.
pub fn dequant_row(ty: crate::gguf::GType, row: &[u8], out: &mut [f32]) {
    use crate::gguf::GType::*;
    match ty {
        F32 => {
            for (i, o) in out.iter_mut().enumerate() {
                *o = f32::from_le_bytes(row[4 * i..4 * i + 4].try_into().unwrap());
            }
        }
        F16 => {
            for (i, o) in out.iter_mut().enumerate() {
                *o = f16_to_f32(u16::from_le_bytes([row[2 * i], row[2 * i + 1]]));
            }
        }
        BF16 => {
            for (i, o) in out.iter_mut().enumerate() {
                *o = bf16_to_f32(u16::from_le_bytes([row[2 * i], row[2 * i + 1]]));
            }
        }
        Q8_0 => {
            for (b, o) in out.chunks_exact_mut(QK).enumerate() {
                let blk = &row[b * 34..];
                let d = f16_to_f32(u16::from_le_bytes([blk[0], blk[1]]));
                for i in 0..QK {
                    o[i] = blk[2 + i] as i8 as f32 * d;
                }
            }
        }
        Q4_0 => {
            for (b, o) in out.chunks_exact_mut(QK).enumerate() {
                let blk = &row[b * 18..];
                let d = f16_to_f32(u16::from_le_bytes([blk[0], blk[1]]));
                for i in 0..16 {
                    o[i] = ((blk[2 + i] & 15) as i32 - 8) as f32 * d;
                    o[i + 16] = ((blk[2 + i] >> 4) as i32 - 8) as f32 * d;
                }
            }
        }
        Q4K => crate::tensor::dequant_q4k(row, out),
        Q6K => crate::tensor::dequant_q6k(row, out),
        Q5K => crate::tensor::dequant_q5k(row, out),
        Other(_) => out.fill(0.0),
    }
}
