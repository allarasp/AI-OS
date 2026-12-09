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
    _mm_cvtss_f32(_mm_cvtph_ps(_mm_cvtsi32_si128(core::ptr::read_unaligned(p as *const u16) as i32)))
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

/// GEMM tile: 2 Q8_0 weight rows x 4 quantized activation rows -> 8 dots.
/// `x` holds 4 rows of `nb*32` int8 values at stride `xs`, `xd` their
/// block scales at stride `nb`. Each weight block and each activation block
/// is loaded once per tile.
pub fn gemm_q8_0_2x4(w0: &[u8], w1: &[u8], x: &[i8], xd: &[f32], nb: usize, out: &mut [[f32; 4]; 2]) {
    if cpu::avx2() {
        unsafe { gemm_q8_0_2x4_avx2(w0.as_ptr(), w1.as_ptr(), x.as_ptr(), xd.as_ptr(), nb, out) }
    } else {
        for t in 0..4 {
            let xq = &x[t * nb * QK..(t + 1) * nb * QK];
            let d = &xd[t * nb..(t + 1) * nb];
            out[0][t] = dot_q8_0(w0, xq, d);
            out[1][t] = dot_q8_0(w1, xq, d);
        }
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn gemm_q8_0_2x4_avx2(w0: *const u8, w1: *const u8, x: *const i8, xd: *const f32, nb: usize, out: &mut [[f32; 4]; 2]) {
    let mut a00 = _mm256_setzero_ps();
    let mut a01 = _mm256_setzero_ps();
    let mut a02 = _mm256_setzero_ps();
    let mut a03 = _mm256_setzero_ps();
    let mut a10 = _mm256_setzero_ps();
    let mut a11 = _mm256_setzero_ps();
    let mut a12 = _mm256_setzero_ps();
    let mut a13 = _mm256_setzero_ps();
    let ones = _mm256_set1_epi16(1);
    let xs = nb * QK;
    for b in 0..nb {
        let p0 = w0.add(b * 34);
        let p1 = w1.add(b * 34);
        // both weight scales in one conversion
        let sc = _mm_cvtph_ps(_mm_insert_epi16::<1>(_mm_cvtsi32_si128(core::ptr::read_unaligned(p0 as *const u16) as i32), core::ptr::read_unaligned(p1 as *const u16) as i32));
        let d0 = _mm256_set1_ps(_mm_cvtss_f32(sc));
        let d1 = _mm256_set1_ps(_mm_cvtss_f32(_mm_movehdup_ps(sc)));
        let wa = _mm256_loadu_si256(p0.add(2) as *const __m256i);
        let wb = _mm256_loadu_si256(p1.add(2) as *const __m256i);
        let aa = _mm256_sign_epi8(wa, wa);
        let ab = _mm256_sign_epi8(wb, wb);
        macro_rules! tok {
            ($t:expr, $acc0:ident, $acc1:ident) => {{
                let xv = _mm256_loadu_si256(x.add($t * xs + b * QK) as *const __m256i);
                let dx = _mm256_set1_ps(*xd.add($t * nb + b));
                let s0 = _mm256_cvtepi32_ps(_mm256_madd_epi16(_mm256_maddubs_epi16(aa, _mm256_sign_epi8(xv, wa)), ones));
                let s1 = _mm256_cvtepi32_ps(_mm256_madd_epi16(_mm256_maddubs_epi16(ab, _mm256_sign_epi8(xv, wb)), ones));
                $acc0 = _mm256_fmadd_ps(_mm256_mul_ps(d0, dx), s0, $acc0);
                $acc1 = _mm256_fmadd_ps(_mm256_mul_ps(d1, dx), s1, $acc1);
            }};
        }
        tok!(0, a00, a10);
        tok!(1, a01, a11);
        tok!(2, a02, a12);
        tok!(3, a03, a13);
    }
    out[0] = [hsum(a00), hsum(a01), hsum(a02), hsum(a03)];
    out[1] = [hsum(a10), hsum(a11), hsum(a12), hsum(a13)];
}

/// Element type of a KV cache: f32, or f16 stored as its bit pattern.
pub trait KvElem: Copy + Send + Sync + 'static {
    fn get(self) -> f32;
    fn put(v: f32) -> Self;
    /// Eight consecutive elements as f32 lanes.
    /// # Safety
    /// AVX2/F16C must be available and `p..p+8` readable.
    unsafe fn load8(p: *const Self) -> __m256;
}

impl KvElem for f32 {
    #[inline(always)]
    fn get(self) -> f32 {
        self
    }
    #[inline(always)]
    fn put(v: f32) -> Self {
        v
    }
    #[inline]
    #[target_feature(enable = "avx2,fma,f16c")]
    unsafe fn load8(p: *const f32) -> __m256 {
        _mm256_loadu_ps(p)
    }
}

impl KvElem for u16 {
    #[inline(always)]
    fn get(self) -> f32 {
        f16_to_f32(self)
    }
    #[inline(always)]
    fn put(v: f32) -> Self {
        f32_to_f16(v)
    }
    #[inline]
    #[target_feature(enable = "avx2,fma,f16c")]
    unsafe fn load8(p: *const u16) -> __m256 {
        _mm256_cvtph_ps(_mm_loadu_si128(p as *const __m128i))
    }
}

/// One attention head for one query: scores over `n` cached keys (row
/// stride `stride`, offset `off`), softmax, weighted sum of values into `o`.
pub fn attend<T: KvElem>(q: &[f32], kc: &[T], vc: &[T], n: usize, stride: usize, off: usize, scale: f32, sc: &mut [f32], o: &mut [f32]) {
    let hd = q.len();
    if cpu::avx2() && hd % 8 == 0 {
        unsafe { attend_avx2(q, kc, vc, n, stride, off, scale, sc, o) }
    } else {
        for j in 0..n {
            let k = &kc[j * stride + off..j * stride + off + hd];
            sc[j] = q.iter().zip(k).map(|(a, b)| a * b.get()).sum::<f32>() * scale;
        }
        softmax(&mut sc[..n]);
        o.fill(0.0);
        for j in 0..n {
            for (oi, v) in o.iter_mut().zip(&vc[j * stride + off..j * stride + off + hd]) {
                *oi += sc[j] * v.get();
            }
        }
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
#[allow(clippy::too_many_arguments)]
unsafe fn attend_avx2<T: KvElem>(q: &[f32], kc: &[T], vc: &[T], n: usize, stride: usize, off: usize, scale: f32, sc: &mut [f32], o: &mut [f32]) {
    let hd = q.len();
    let qp = q.as_ptr();
    let mut m = f32::NEG_INFINITY;
    let sv = _mm256_set1_ps(scale);
    let mut j = 0;
    if hd % 8 == 0 {
        while j + 8 <= n {
            let mut a = [_mm256_setzero_ps(); 8];
            let mut i = 0;
            while i < hd {
                let qv = _mm256_loadu_ps(qp.add(i));
                for k in 0..8 {
                    a[k] = _mm256_fmadd_ps(qv, T::load8(kc.as_ptr().add((j + k) * stride + off + i)), a[k]);
                }
                i += 8;
            }
            let h1 = _mm256_hadd_ps(a[0], a[1]);
            let h2 = _mm256_hadd_ps(a[2], a[3]);
            let h3 = _mm256_hadd_ps(a[4], a[5]);
            let h4 = _mm256_hadd_ps(a[6], a[7]);
            let h5 = _mm256_hadd_ps(h1, h2);
            let h6 = _mm256_hadd_ps(h3, h4);
            let sums = _mm256_add_ps(_mm256_permute2f128_ps(h5, h6, 0x20), _mm256_permute2f128_ps(h5, h6, 0x31));
            let sums = _mm256_mul_ps(sums, sv);
            _mm256_storeu_ps(sc.as_mut_ptr().add(j), sums);
            j += 8;
        }
        for k in 0..j {
            m = m.max(sc[k]);
        }
    }
    for j in j..n {
        let kp = kc.as_ptr().add(j * stride + off);
        let mut a0 = _mm256_setzero_ps();
        let mut i = 0;
        while i + 8 <= hd {
            a0 = _mm256_fmadd_ps(_mm256_loadu_ps(qp.add(i)), T::load8(kp.add(i)), a0);
            i += 8;
        }
        let s = hsum(a0) * scale;
        sc[j] = s;
        m = m.max(s);
    }
    let mv = _mm256_set1_ps(m);
    let mut sv = _mm256_setzero_ps();
    let mut j = 0;
    while j + 8 <= n {
        let e = exp8(_mm256_sub_ps(_mm256_loadu_ps(sc.as_ptr().add(j)), mv));
        _mm256_storeu_ps(sc.as_mut_ptr().add(j), e);
        sv = _mm256_add_ps(sv, e);
        j += 8;
    }
    let mut sum = hsum(sv);
    while j < n {
        let e = libm::expf(sc[j] - m);
        sc[j] = e;
        sum += e;
        j += 1;
    }
    let inv = 1.0 / sum;
    // accumulate in registers (hd <= 256 -> up to 32 ymm, so do 64 at a time)
    let mut c = 0;
    while c < hd {
        let w = (hd - c).min(64);
        let mut acc = [_mm256_setzero_ps(); 8];
        for j in 0..n {
            let p = _mm256_set1_ps(sc[j]);
            let vp = vc.as_ptr().add(j * stride + off + c);
            for k in 0..w / 8 {
                acc[k] = _mm256_fmadd_ps(p, T::load8(vp.add(8 * k)), acc[k]);
            }
        }
        let iv = _mm256_set1_ps(inv);
        for k in 0..w / 8 {
            _mm256_storeu_ps(o.as_mut_ptr().add(c + 8 * k), _mm256_mul_ps(acc[k], iv));
        }
        c += w;
    }
}

/// e^x for 8 lanes (Cephes-style range reduction + degree-6 polynomial,
/// max relative error ~2e-7 over [-87, 88]).
#[target_feature(enable = "avx2,fma")]
#[inline]
pub unsafe fn exp8(x: __m256) -> __m256 {
    let x = _mm256_min_ps(_mm256_max_ps(x, _mm256_set1_ps(-87.3)), _mm256_set1_ps(88.3));
    let n = _mm256_round_ps(_mm256_mul_ps(x, _mm256_set1_ps(core::f32::consts::LOG2_E)), _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);
    let r = _mm256_fnmadd_ps(n, _mm256_set1_ps(0.693_359_4), x);
    let r = _mm256_fnmadd_ps(n, _mm256_set1_ps(-2.121_944_4e-4), r);
    let mut p = _mm256_set1_ps(1.987_569_1e-4);
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(1.398_199_9e-3));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(8.333_452e-3));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(4.166_579_6e-2));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(1.666_666_5e-1));
    p = _mm256_fmadd_ps(p, r, _mm256_set1_ps(0.5));
    let r2 = _mm256_mul_ps(r, r);
    p = _mm256_fmadd_ps(p, r2, _mm256_add_ps(r, _mm256_set1_ps(1.0)));
    let e = _mm256_slli_epi32(_mm256_add_epi32(_mm256_cvtps_epi32(n), _mm256_set1_epi32(127)), 23);
    _mm256_mul_ps(p, _mm256_castsi256_ps(e))
}

/// g[i] = silu(g[i]) * u[i]
pub fn silu_mul(g: &mut [f32], u: &[f32]) {
    if cpu::avx2() {
        unsafe { silu_mul_avx2(g, u) }
    } else {
        for (a, b) in g.iter_mut().zip(u) {
            *a = silu(*a) * b;
        }
    }
}

#[target_feature(enable = "avx2,fma")]
unsafe fn silu_mul_avx2(g: &mut [f32], u: &[f32]) {
    let n = g.len().min(u.len());
    let one = _mm256_set1_ps(1.0);
    let neg = _mm256_set1_ps(-0.0);
    let mut i = 0;
    while i + 8 <= n {
        let x = _mm256_loadu_ps(g.as_ptr().add(i));
        let e = exp8(_mm256_xor_ps(x, neg));
        let s = _mm256_div_ps(x, _mm256_add_ps(one, e));
        _mm256_storeu_ps(g.as_mut_ptr().add(i), _mm256_mul_ps(s, _mm256_loadu_ps(u.as_ptr().add(i))));
        i += 8;
    }
    while i < n {
        g[i] = silu(g[i]) * u[i];
        i += 1;
    }
}

/// Tiled attention for several queries that share one KV head (GQA group x
/// a block of consecutive tokens). Query `i` sees keys `0..ns[i]`.
/// Keys and values are walked in blocks of 64 so each block is reused by
/// every query while it is in L1/L2. `sc` needs `qs.len() * max(ns)`.
#[allow(clippy::too_many_arguments)]
pub fn attend_group<T: KvElem>(qs: &[&[f32]], ns: &[usize], kc: &[T], vc: &[T], stride: usize, off: usize, scale: f32, sc: &mut [f32], outs: &mut [&mut [f32]]) {
    let hd = qs[0].len();
    if !(cpu::avx2() && hd % 8 == 0) {
        let nmax = ns.iter().copied().max().unwrap_or(0);
        for i in 0..qs.len() {
            attend(qs[i], kc, vc, ns[i], stride, off, scale, &mut sc[i * nmax..(i + 1) * nmax], outs[i]);
        }
        return;
    }
    unsafe { attend_group_avx2(qs, ns, kc, vc, stride, off, scale, sc, outs) }
}

#[target_feature(enable = "avx2,fma,f16c")]
#[allow(clippy::too_many_arguments)]
unsafe fn attend_group_avx2<T: KvElem>(qs: &[&[f32]], ns: &[usize], kc: &[T], vc: &[T], stride: usize, off: usize, scale: f32, sc: &mut [f32], outs: &mut [&mut [f32]]) {
    const KB: usize = 64;
    let hd = qs[0].len();
    let nq = qs.len();
    let nmax = ns.iter().copied().max().unwrap_or(0);
    let sv = _mm256_set1_ps(scale);
    // scores
    let mut jb = 0;
    while jb < nmax {
        let je = (jb + KB).min(nmax);
        for qi in 0..nq {
            let n = ns[qi].min(je);
            if n <= jb {
                continue;
            }
            let qp = qs[qi].as_ptr();
            let row = sc.as_mut_ptr().add(qi * nmax);
            let mut j = jb;
            while j + 8 <= n {
                let mut a = [_mm256_setzero_ps(); 8];
                let mut i = 0;
                while i < hd {
                    let qv = _mm256_loadu_ps(qp.add(i));
                    for k in 0..8 {
                        a[k] = _mm256_fmadd_ps(qv, T::load8(kc.as_ptr().add((j + k) * stride + off + i)), a[k]);
                    }
                    i += 8;
                }
                let h1 = _mm256_hadd_ps(a[0], a[1]);
                let h2 = _mm256_hadd_ps(a[2], a[3]);
                let h3 = _mm256_hadd_ps(a[4], a[5]);
                let h4 = _mm256_hadd_ps(a[6], a[7]);
                let h5 = _mm256_hadd_ps(h1, h2);
                let h6 = _mm256_hadd_ps(h3, h4);
                let sums = _mm256_add_ps(_mm256_permute2f128_ps(h5, h6, 0x20), _mm256_permute2f128_ps(h5, h6, 0x31));
                _mm256_storeu_ps(row.add(j), _mm256_mul_ps(sums, sv));
                j += 8;
            }
            while j < n {
                let kp = kc.as_ptr().add(j * stride + off);
                let mut a0 = _mm256_setzero_ps();
                let mut i = 0;
                while i < hd {
                    a0 = _mm256_fmadd_ps(_mm256_loadu_ps(qp.add(i)), T::load8(kp.add(i)), a0);
                    i += 8;
                }
                *row.add(j) = hsum(a0) * scale;
                j += 1;
            }
        }
        jb = je;
    }
    // softmax per query (normalisation folded into the output scale)
    let mut inv = [0f32; 64];
    for qi in 0..nq {
        let n = ns[qi];
        let row = &mut sc[qi * nmax..qi * nmax + n];
        let m = row.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
        let mv = _mm256_set1_ps(m);
        let mut svv = _mm256_setzero_ps();
        let mut j = 0;
        while j + 8 <= n {
            let e = exp8(_mm256_sub_ps(_mm256_loadu_ps(row.as_ptr().add(j)), mv));
            _mm256_storeu_ps(row.as_mut_ptr().add(j), e);
            svv = _mm256_add_ps(svv, e);
            j += 8;
        }
        let mut sum = hsum(svv);
        while j < n {
            let e = libm::expf(row[j] - m);
            row[j] = e;
            sum += e;
            j += 1;
        }
        inv[qi] = 1.0 / sum;
        outs[qi].fill(0.0);
    }
    // weighted values, key blocks outer so each V block serves all queries
    let mut jb = 0;
    while jb < nmax {
        let je = (jb + KB).min(nmax);
        for qi in 0..nq {
            let n = ns[qi].min(je);
            if n <= jb {
                continue;
            }
            let o = outs[qi].as_mut_ptr();
            let row = sc.as_ptr().add(qi * nmax);
            let mut c = 0;
            while c < hd {
                let w = (hd - c).min(64);
                let mut acc = [_mm256_setzero_ps(); 8];
                for k in 0..w / 8 {
                    acc[k] = _mm256_loadu_ps(o.add(c + 8 * k));
                }
                for j in jb..n {
                    let p = _mm256_set1_ps(*row.add(j));
                    let vp = vc.as_ptr().add(j * stride + off + c);
                    for k in 0..w / 8 {
                        acc[k] = _mm256_fmadd_ps(p, T::load8(vp.add(8 * k)), acc[k]);
                    }
                }
                for k in 0..w / 8 {
                    _mm256_storeu_ps(o.add(c + 8 * k), acc[k]);
                }
                c += w;
            }
        }
        jb = je;
    }
    for qi in 0..nq {
        let iv = _mm256_set1_ps(inv[qi]);
        let o = outs[qi].as_mut_ptr();
        let mut c = 0;
        while c < hd {
            _mm256_storeu_ps(o.add(c), _mm256_mul_ps(_mm256_loadu_ps(o.add(c)), iv));
            c += 8;
        }
    }
}

/// Quantize a weight row to Q8_0 blocks (ggml layout: f16 scale + 32 i8).
pub fn quantize_row_q8_0(x: &[f32], out: &mut alloc::vec::Vec<u8>) {
    for xs in x.chunks_exact(QK) {
        let amax = xs.iter().fold(0f32, |m, v| m.max(v.abs()));
        let d = amax / 127.0;
        let id = if d != 0.0 { 1.0 / d } else { 0.0 };
        out.extend_from_slice(&f32_to_f16(d).to_le_bytes());
        for v in xs {
            out.push(libm::roundf(v * id) as i8 as u8);
        }
    }
}

/// acc[t][..] += a[t] * w[..] for every t (w is a short block, e.g. 32).
pub fn outer_acc(w: &[f32], a: &[f32], acc: &mut [f32]) {
    let n = w.len();
    if cpu::avx2() && n % 8 == 0 && n <= 256 {
        unsafe { outer_acc_avx2(w, a, acc) }
    } else {
        for (t, &x) in a.iter().enumerate() {
            if x != 0.0 {
                for i in 0..n {
                    acc[t * n + i] += x * w[i];
                }
            }
        }
    }
}

#[target_feature(enable = "avx2,fma")]
unsafe fn outer_acc_avx2(w: &[f32], a: &[f32], acc: &mut [f32]) {
    let n = w.len();
    if n == 32 {
        let w0 = _mm256_loadu_ps(w.as_ptr());
        let w1 = _mm256_loadu_ps(w.as_ptr().add(8));
        let w2 = _mm256_loadu_ps(w.as_ptr().add(16));
        let w3 = _mm256_loadu_ps(w.as_ptr().add(24));
        for (t, &x) in a.iter().enumerate() {
            let xv = _mm256_set1_ps(x);
            let p = acc.as_mut_ptr().add(t * 32);
            _mm256_storeu_ps(p, _mm256_fmadd_ps(xv, w0, _mm256_loadu_ps(p)));
            _mm256_storeu_ps(p.add(8), _mm256_fmadd_ps(xv, w1, _mm256_loadu_ps(p.add(8))));
            _mm256_storeu_ps(p.add(16), _mm256_fmadd_ps(xv, w2, _mm256_loadu_ps(p.add(16))));
            _mm256_storeu_ps(p.add(24), _mm256_fmadd_ps(xv, w3, _mm256_loadu_ps(p.add(24))));
        }
        return;
    }
    for (t, &x) in a.iter().enumerate() {
        let xv = _mm256_set1_ps(x);
        let p = acc.as_mut_ptr().add(t * n);
        let mut i = 0;
        while i < n {
            _mm256_storeu_ps(p.add(i), _mm256_fmadd_ps(xv, _mm256_loadu_ps(w.as_ptr().add(i)), _mm256_loadu_ps(p.add(i))));
            i += 8;
        }
    }
}

// ------------------------------------------------------------ f32 GEMM

/// C[m×n] += A[m×k] · B[k×n], row-major with leading dimensions. The
/// training backward pass (gradients through frozen weights) and attention
/// are built on it.
///
/// # Safety
/// `a`, `b` and `c` must be valid for the given shapes and strides, and
/// nothing else may write the touched part of `c` concurrently.
#[allow(clippy::too_many_arguments)]
pub unsafe fn gemm_nn(m: usize, n: usize, k: usize, a: *const f32, lda: usize, b: *const f32, ldb: usize, c: *mut f32, ldc: usize) {
    if m == 0 || n == 0 || k == 0 {
        return;
    }
    let mut j = 0;
    if cpu::avx2() {
        while j + 16 <= n {
            let mut i = 0;
            while i + 6 <= m {
                gemm_kern::<6, 2>(k, a.add(i * lda), lda, b.add(j), ldb, c.add(i * ldc + j), ldc);
                i += 6;
            }
            for r in i..m {
                gemm_kern::<1, 2>(k, a.add(r * lda), lda, b.add(j), ldb, c.add(r * ldc + j), ldc);
            }
            j += 16;
        }
        if j + 8 <= n {
            let mut i = 0;
            while i + 6 <= m {
                gemm_kern::<6, 1>(k, a.add(i * lda), lda, b.add(j), ldb, c.add(i * ldc + j), ldc);
                i += 6;
            }
            for r in i..m {
                gemm_kern::<1, 1>(k, a.add(r * lda), lda, b.add(j), ldb, c.add(r * ldc + j), ldc);
            }
            j += 8;
        }
    }
    // remaining columns (or no AVX2): plain loops, k outermost per row
    if j < n {
        for i in 0..m {
            let cr = c.add(i * ldc);
            for p in 0..k {
                let av = *a.add(i * lda + p);
                if av != 0.0 {
                    let br = b.add(p * ldb);
                    for jj in j..n {
                        *cr.add(jj) += av * *br.add(jj);
                    }
                }
            }
        }
    }
}

/// MR rows × (NV × 8) columns of C, accumulated in registers over k.
#[target_feature(enable = "avx2,fma")]
unsafe fn gemm_kern<const MR: usize, const NV: usize>(k: usize, a: *const f32, lda: usize, b: *const f32, ldb: usize, c: *mut f32, ldc: usize) {
    let mut acc = [[_mm256_setzero_ps(); NV]; MR];
    for p in 0..k {
        let br = b.add(p * ldb);
        let mut bv = [_mm256_setzero_ps(); NV];
        for v in 0..NV {
            bv[v] = _mm256_loadu_ps(br.add(v * 8));
        }
        for r in 0..MR {
            let av = _mm256_broadcast_ss(&*a.add(r * lda + p));
            for v in 0..NV {
                acc[r][v] = _mm256_fmadd_ps(av, bv[v], acc[r][v]);
            }
        }
    }
    for r in 0..MR {
        for v in 0..NV {
            let cp = c.add(r * ldc + v * 8);
            _mm256_storeu_ps(cp, _mm256_add_ps(_mm256_loadu_ps(cp), acc[r][v]));
        }
    }
}

// ------------------------------------------- vector helpers for training

/// x *= s; returns max(x).
pub fn scale_max(x: &mut [f32], s: f32) -> f32 {
    if cpu::avx2() {
        unsafe { scale_max_avx2(x, s) }
    } else {
        x.iter_mut().fold(f32::NEG_INFINITY, |m, v| {
            *v *= s;
            m.max(*v)
        })
    }
}

#[target_feature(enable = "avx2,fma")]
unsafe fn scale_max_avx2(x: &mut [f32], s: f32) -> f32 {
    let n = x.len();
    let sv = _mm256_set1_ps(s);
    let mut mv = _mm256_set1_ps(f32::NEG_INFINITY);
    let mut i = 0;
    while i + 8 <= n {
        let v = _mm256_mul_ps(_mm256_loadu_ps(x.as_ptr().add(i)), sv);
        _mm256_storeu_ps(x.as_mut_ptr().add(i), v);
        mv = _mm256_max_ps(mv, v);
        i += 8;
    }
    let mut lanes = [0f32; 8];
    _mm256_storeu_ps(lanes.as_mut_ptr(), mv);
    let mut m = lanes.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
    while i < n {
        x[i] *= s;
        m = m.max(x[i]);
        i += 1;
    }
    m
}

/// x = e^(x - shift); returns the sum.
pub fn exp_shift_sum(x: &mut [f32], shift: f32) -> f32 {
    if cpu::avx2() {
        unsafe { exp_affine_avx2(x, None, 1.0, shift) }
    } else {
        x.iter_mut().fold(0.0, |s, v| {
            *v = libm::expf(*v - shift);
            s + *v
        })
    }
}

/// p = e^(p * scale - shift); returns sum(p * d).
pub fn exp_affine_dot(p: &mut [f32], d: &[f32], scale: f32, shift: f32) -> f32 {
    if cpu::avx2() {
        unsafe { exp_affine_avx2(p, Some(d), scale, shift) }
    } else {
        let mut s = 0f32;
        for (v, &g) in p.iter_mut().zip(d) {
            *v = libm::expf(*v * scale - shift);
            s += *v * g;
        }
        s
    }
}

#[target_feature(enable = "avx2,fma")]
unsafe fn exp_affine_avx2(x: &mut [f32], d: Option<&[f32]>, scale: f32, shift: f32) -> f32 {
    let n = x.len();
    let (sv, hv) = (_mm256_set1_ps(scale), _mm256_set1_ps(shift));
    let mut acc = _mm256_setzero_ps();
    let mut i = 0;
    while i + 8 <= n {
        let e = exp8(_mm256_fmsub_ps(_mm256_loadu_ps(x.as_ptr().add(i)), sv, hv));
        _mm256_storeu_ps(x.as_mut_ptr().add(i), e);
        acc = match d {
            Some(d) => _mm256_fmadd_ps(e, _mm256_loadu_ps(d.as_ptr().add(i)), acc),
            None => _mm256_add_ps(acc, e),
        };
        i += 8;
    }
    let mut s = hsum(acc);
    while i < n {
        x[i] = libm::expf(x[i] * scale - shift);
        s += x[i] * d.map(|d| d[i]).unwrap_or(1.0);
        i += 1;
    }
    s
}

/// act = silu(g) * u
pub fn silu_mul_to(g: &[f32], u: &[f32], act: &mut [f32]) {
    act.copy_from_slice(g);
    silu_mul(act, u);
}

/// Backward of act = silu(g) * u: du = dact * silu(g), dg = dact * u * silu'(g).
pub fn silu_back(g: &[f32], u: &[f32], dact: &[f32], dg: &mut [f32], du: &mut [f32]) {
    let n = g.len();
    let mut i = 0;
    if cpu::avx2() {
        unsafe {
            let one = _mm256_set1_ps(1.0);
            let neg = _mm256_set1_ps(-0.0);
            while i + 8 <= n {
                let gv = _mm256_loadu_ps(g.as_ptr().add(i));
                let sg = _mm256_div_ps(one, _mm256_add_ps(one, exp8(_mm256_xor_ps(gv, neg))));
                let da = _mm256_loadu_ps(dact.as_ptr().add(i));
                _mm256_storeu_ps(du.as_mut_ptr().add(i), _mm256_mul_ps(da, _mm256_mul_ps(gv, sg)));
                // dact * u * sg * (1 + g (1 - sg))
                let t = _mm256_fmadd_ps(gv, _mm256_sub_ps(one, sg), one);
                let v = _mm256_mul_ps(_mm256_mul_ps(da, _mm256_loadu_ps(u.as_ptr().add(i))), _mm256_mul_ps(sg, t));
                _mm256_storeu_ps(dg.as_mut_ptr().add(i), v);
                i += 8;
            }
        }
    }
    while i < n {
        let sg = 1.0 / (1.0 + libm::expf(-g[i]));
        du[i] = dact[i] * g[i] * sg;
        dg[i] = dact[i] * u[i] * sg * (1.0 + g[i] * (1.0 - sg));
        i += 1;
    }
}
