//! Matrix kernel benchmark, shared by `aiengine kbench` and AI-OS's
//! `llm kbench`: multiply-accumulates per second of the forward (int8)
//! and backward (f32 GEMM) products for one layer's weights.

use crate::pool::Pool;
use crate::qwen3::Model;
use crate::tensor::{matmul, matmul_t};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// `now` returns nanoseconds. One line per matrix.
pub fn run(pool: &dyn Pool, m: &Model, b: usize, now: &dyn Fn() -> u64) -> Vec<String> {
    let l = &m.layers[m.layers.len() / 3];
    let mut out = Vec::new();
    let (mut tf, mut tb, mut macs_all) = (0f64, 0f64, 0f64);
    for (nm, w) in [("wq", &l.wq), ("wv", &l.wv), ("gate", &l.gate), ("down", &l.down)] {
        let x: Vec<f32> = (0..b * w.cols).map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5).collect();
        let dy: Vec<f32> = (0..b * w.rows).map(|i| ((i * 104729) % 1000) as f32 / 1000.0 - 0.5).collect();
        let mut o = vec![0f32; b * w.rows];
        let mut dx = vec![0f32; b * w.cols];
        let macs = (b * w.rows * w.cols) as f64;
        matmul(pool, w, &x, b, &mut o);
        let reps = 3;
        let t = now();
        for _ in 0..reps {
            matmul(pool, w, &x, b, &mut o);
        }
        let f = (now() - t) as f64 / 1e9 / reps as f64;
        let t = now();
        for _ in 0..reps {
            matmul_t(pool, w, &dy, b, &mut dx, false);
        }
        let bk = (now() - t) as f64 / 1e9 / reps as f64;
        tf += f;
        tb += bk;
        macs_all += macs;
        out.push(format!("{:<5} {} {}x{}: forward {:.1} GMAC/s ({:.1} ms), backward {:.1} GMAC/s ({:.1} ms)", nm, w.ty.name(), w.rows, w.cols, macs / f / 1e9, f * 1e3, macs / bk / 1e9, bk * 1e3));
    }
    out.push(format!("all: forward {:.1} GMAC/s, backward {:.1} GMAC/s ({} tokens, {} threads)", macs_all / tf / 1e9, macs_all / tb / 1e9, b, pool.threads()));
    out
}
