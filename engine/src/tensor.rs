//! Weight views into a loaded model file and the parallel matmul.

use crate::f16::f16_to_f32;
use crate::gguf::{GType, TensorInfo};
use crate::kernels::{self, QK};
use crate::pool::{par_for, Pool, SyncPtr};
use alloc::vec;
use alloc::vec::Vec;

/// A 2-D weight matrix: `rows` rows of `cols` elements, rows contiguous
/// (ggml order: ne0 = cols, ne1 = rows).
#[derive(Clone, Copy)]
pub struct W {
    pub ty: GType,
    pub cols: usize,
    pub rows: usize,
    ptr: *const u8,
    pub row_bytes: usize,
}
unsafe impl Send for W {}
unsafe impl Sync for W {}

impl W {
    /// # Safety
    /// `base` must point at the file buffer that `t` was parsed from and
    /// outlive the view.
    pub unsafe fn from_info(base: *const u8, t: &TensorInfo) -> Result<W, alloc::string::String> {
        let (be, bb) = t.ty.block().ok_or_else(|| alloc::format!("{}: unsupported tensor type {}", t.name, t.ty.name()))?;
        let cols = t.dims[0] as usize;
        let rows = t.dims.iter().skip(1).product::<u64>() as usize;
        if cols % be != 0 {
            return Err(alloc::format!("{}: row length {} not a multiple of the block size", t.name, cols));
        }
        Ok(W { ty: t.ty, cols, rows, ptr: base.add(t.offset), row_bytes: cols / be * bb })
    }
    #[inline]
    pub fn row(&self, r: usize) -> &[u8] {
        debug_assert!(r < self.rows);
        unsafe { core::slice::from_raw_parts(self.ptr.add(r * self.row_bytes), self.row_bytes) }
    }
    pub fn dequant_row(&self, r: usize, out: &mut [f32]) {
        kernels::dequant_row(self.ty, self.row(r), &mut out[..self.cols]);
    }
    pub fn to_f32(&self) -> Vec<f32> {
        let mut v = vec![0f32; self.cols * self.rows];
        for r in 0..self.rows {
            self.dequant_row(r, &mut v[r * self.cols..(r + 1) * self.cols]);
        }
        v
    }
    pub fn bytes(&self) -> usize {
        self.rows * self.row_bytes
    }
    /// Uses the int8 activation path.
    fn q8_path(&self) -> bool {
        self.ty == GType::Q8_0
    }
}

/// Quantized copy of a batch of activation rows.
pub struct QActs {
    pub q: Vec<i8>,
    pub d: Vec<f32>,
    pub cols: usize,
}

impl QActs {
    pub fn new(x: &[f32], b: usize, cols: usize) -> QActs {
        let mut q = vec![0i8; b * cols];
        let mut d = vec![0f32; b * cols / QK];
        for t in 0..b {
            kernels::quantize_q8(&x[t * cols..(t + 1) * cols], &mut q[t * cols..(t + 1) * cols], &mut d[t * cols / QK..(t + 1) * cols / QK]);
        }
        QActs { q, d, cols }
    }
    #[inline]
    pub fn row(&self, t: usize) -> (&[i8], &[f32]) {
        let nb = self.cols / QK;
        (&self.q[t * self.cols..(t + 1) * self.cols], &self.d[t * nb..(t + 1) * nb])
    }
}

/// out[t][r] = dot(w.row(r), x[t]) for `b` activation rows of `w.cols`.
pub fn matmul(pool: &dyn Pool, w: &W, x: &[f32], b: usize, out: &mut [f32]) {
    assert!(x.len() >= b * w.cols && out.len() >= b * w.rows, "matmul shape");
    let rows = w.rows;
    let o = SyncPtr::new(out);
    let chunk = (rows / (pool.threads() * 8)).clamp(8, 256);
    if w.q8_path() {
        let qa = QActs::new(x, b, w.cols);
        let nb = w.cols / QK;
        par_for(pool, rows, chunk, &|rr| {
            let mut r = rr.start;
            // 2 rows x 4 tokens tiles while both fit
            if b >= 4 {
                while r + 2 <= rr.end {
                    let (w0, w1) = (w.row(r), w.row(r + 1));
                    let mut t = 0;
                    while t + 4 <= b {
                        let mut acc = [[0f32; 4]; 2];
                        kernels::gemm_q8_0_2x4(w0, w1, &qa.q[t * w.cols..], &qa.d[t * nb..], nb, &mut acc);
                        for i in 0..4 {
                            unsafe {
                                o.write((t + i) * rows + r, acc[0][i]);
                                o.write((t + i) * rows + r + 1, acc[1][i]);
                            }
                        }
                        t += 4;
                    }
                    for rr2 in r..r + 2 {
                        for t in t..b {
                            let (q, d) = qa.row(t);
                            unsafe { o.write(t * rows + rr2, kernels::dot_q8_0(w.row(rr2), q, d)) };
                        }
                    }
                    r += 2;
                }
            }
            for r in r..rr.end {
                let wr = w.row(r);
                for t in 0..b {
                    let (q, d) = qa.row(t);
                    unsafe { o.write(t * rows + r, kernels::dot_q8_0(wr, q, d)) };
                }
            }
        });
    } else {
        par_for(pool, rows, chunk, &|rr| {
            let mut tmp = Vec::new();
            for r in rr {
                let v = match w.ty {
                    GType::F32 => None,
                    GType::F16 | GType::BF16 => None,
                    _ => {
                        tmp.resize(w.cols, 0.0);
                        w.dequant_row(r, &mut tmp);
                        Some(())
                    }
                };
                for t in 0..b {
                    let xt = &x[t * w.cols..(t + 1) * w.cols];
                    let s = match (w.ty, v) {
                        (GType::F16, _) => kernels::dot_f16(w.row(r), xt),
                        (GType::BF16, _) => kernels::dot_bf16(w.row(r), xt),
                        (GType::F32, _) => {
                            let wr = unsafe { core::slice::from_raw_parts(w.row(r).as_ptr() as *const f32, w.cols) };
                            kernels::dot_f32(wr, xt)
                        }
                        _ => kernels::dot_f32(&tmp, xt),
                    };
                    unsafe { o.write(t * rows + r, s) };
                }
            }
        });
    }
}

/// Read a 1-D f32/f16/bf16 tensor (norm weights) into a vector.
pub fn vector(base: *const u8, t: &TensorInfo) -> Result<Vec<f32>, alloc::string::String> {
    let w = unsafe { W::from_info(base, t)? };
    Ok(w.to_f32())
}

// ------------------------------------------------------------------ K-quants

fn scale_min_k4(j: usize, q: &[u8]) -> (u8, u8) {
    if j < 4 {
        (q[j] & 63, q[j + 4] & 63)
    } else {
        ((q[j + 4] & 0xF) | ((q[j - 4] >> 6) << 4), (q[j + 4] >> 4) | ((q[j] >> 6) << 4))
    }
}

pub fn dequant_q4k(row: &[u8], out: &mut [f32]) {
    for (bi, y) in out.chunks_exact_mut(256).enumerate() {
        let b = &row[bi * 144..bi * 144 + 144];
        let d = f16_to_f32(u16::from_le_bytes([b[0], b[1]]));
        let dmin = f16_to_f32(u16::from_le_bytes([b[2], b[3]]));
        let sc = &b[4..16];
        let qs = &b[16..144];
        let mut is = 0;
        for j in 0..4 {
            let (s1, m1) = scale_min_k4(is, sc);
            let (s2, m2) = scale_min_k4(is + 1, sc);
            let (d1, m1) = (d * s1 as f32, dmin * m1 as f32);
            let (d2, m2) = (d * s2 as f32, dmin * m2 as f32);
            let q = &qs[j * 32..j * 32 + 32];
            for l in 0..32 {
                y[j * 64 + l] = d1 * (q[l] & 0xF) as f32 - m1;
                y[j * 64 + 32 + l] = d2 * (q[l] >> 4) as f32 - m2;
            }
            is += 2;
        }
    }
}

pub fn dequant_q5k(row: &[u8], out: &mut [f32]) {
    for (bi, y) in out.chunks_exact_mut(256).enumerate() {
        let b = &row[bi * 176..bi * 176 + 176];
        let d = f16_to_f32(u16::from_le_bytes([b[0], b[1]]));
        let dmin = f16_to_f32(u16::from_le_bytes([b[2], b[3]]));
        let sc = &b[4..16];
        let qh = &b[16..48];
        let qs = &b[48..176];
        let (mut u1, mut u2) = (1u8, 2u8);
        let mut is = 0;
        for j in 0..4 {
            let (s1, m1) = scale_min_k4(is, sc);
            let (s2, m2) = scale_min_k4(is + 1, sc);
            let (d1, m1) = (d * s1 as f32, dmin * m1 as f32);
            let (d2, m2) = (d * s2 as f32, dmin * m2 as f32);
            let ql = &qs[j * 32..j * 32 + 32];
            for l in 0..32 {
                y[j * 64 + l] = d1 * ((ql[l] & 0xF) + if qh[l] & u1 != 0 { 16 } else { 0 }) as f32 - m1;
                y[j * 64 + 32 + l] = d2 * ((ql[l] >> 4) + if qh[l] & u2 != 0 { 16 } else { 0 }) as f32 - m2;
            }
            is += 2;
            u1 <<= 2;
            u2 <<= 2;
        }
    }
}

pub fn dequant_q6k(row: &[u8], out: &mut [f32]) {
    for (bi, y) in out.chunks_exact_mut(256).enumerate() {
        let b = &row[bi * 210..bi * 210 + 210];
        let d = f16_to_f32(u16::from_le_bytes([b[208], b[209]]));
        for n in 0..2 {
            let ql = &b[n * 64..];
            let qh = &b[128 + n * 32..];
            let sc = &b[192 + n * 8..];
            let y = &mut y[n * 128..];
            for l in 0..32 {
                let is = l / 16;
                let q1 = ((ql[l] & 0xF) | ((qh[l] & 3) << 4)) as i32 - 32;
                let q2 = ((ql[l + 32] & 0xF) | (((qh[l] >> 2) & 3) << 4)) as i32 - 32;
                let q3 = ((ql[l] >> 4) | (((qh[l] >> 4) & 3) << 4)) as i32 - 32;
                let q4 = ((ql[l + 32] >> 4) | (((qh[l] >> 6) & 3) << 4)) as i32 - 32;
                y[l] = d * (sc[is] as i8 as f32) * q1 as f32;
                y[l + 32] = d * (sc[is + 2] as i8 as f32) * q2 as f32;
                y[l + 64] = d * (sc[is + 4] as i8 as f32) * q3 as f32;
                y[l + 96] = d * (sc[is + 6] as i8 as f32) * q4 as f32;
            }
        }
    }
}
