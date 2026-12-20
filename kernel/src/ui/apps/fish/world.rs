//! Alexi kalapüük: the lake. A 1024x1024 height map with 0.5 m cells
//! (512 m a side): the ground (the lake bottom under the water), the top
//! of what stands on it (spruces and leafy trees, reeds, rocks), colours,
//! normals and flags. The water surface is at height 0 everywhere.
//!
//! Made at start from noise: a big lake with a ragged shore, a reed bay
//! in the west, a river coming in from the east, two islands (one with a
//! lighthouse), a deep hole, a rocky shore, forest hills around, and the
//! village on the south shore (Alex's cabin, the sauna, Ants's fish shop
//! with its dock).

use alloc::vec;
use alloc::vec::Vec;
use libm::{atan2f, cosf, expf, floorf, sinf, sqrtf};

pub const N: usize = 1024;
pub const CELL: f32 = 0.5;
pub const SIZE: f32 = N as f32 * CELL;
pub const MAPI: usize = 256;

pub const F_TREE: u8 = 1;
pub const F_TRUNK: u8 = 2;
pub const F_REED: u8 = 4;
pub const F_LILY: u8 = 8;
pub const F_ROCK: u8 = 16;
pub const F_PATH: u8 = 32;
pub const F_RIVER: u8 = 64;
pub const F_BAY: u8 = 128;

// places
pub const P_HOME: usize = 0;
pub const P_SHOP: usize = 1;
pub const P_BAY: usize = 2;
pub const P_ISL: usize = 3;
pub const P_ISL2: usize = 4;
pub const P_HOLE: usize = 5;
pub const P_ROCKS: usize = 6;
pub const P_RIVER: usize = 7;
pub const P_SAUNA: usize = 8;
pub const NPLACE: usize = 9;

const LC: (f32, f32) = (256.0, 236.0);
const BAY: (f32, f32, f32) = (72.0, 300.0, 46.0);
pub const HOLE: (f32, f32) = (300.0, 200.0);
const ISL1: (f32, f32, f32) = (182.0, 162.0, 22.0);
const ISL2: (f32, f32, f32) = (338.0, 306.0, 13.0);
const RIVER: [(f32, f32); 4] = [(530.0, 92.0), (472.0, 108.0), (432.0, 138.0), (398.0, 166.0)];
const ROCKS: (f32, f32) = (372.0, 112.0);

#[inline]
pub fn hash(x: i32, z: i32, s: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x27d4_eb2d) ^ (z as u32).wrapping_mul(0x1656_67b1) ^ s.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h
}

#[inline]
pub fn rnd(x: i32, z: i32, s: u32) -> f32 {
    (hash(x, z, s) >> 8) as f32 * (1.0 / 16_777_216.0)
}

pub fn vnoise(x: f32, z: f32, s: u32) -> f32 {
    let (xf, zf) = (floorf(x), floorf(z));
    let (xi, zi) = (xf as i32, zf as i32);
    let (fx, fz) = (x - xf, z - zf);
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uz = fz * fz * (3.0 - 2.0 * fz);
    let a = rnd(xi, zi, s);
    let b = rnd(xi + 1, zi, s);
    let c = rnd(xi, zi + 1, s);
    let d = rnd(xi + 1, zi + 1, s);
    a + (b - a) * ux + (c - a) * uz + (a - b - c + d) * ux * uz
}

pub fn fbm(x: f32, z: f32, oct: u32, s: u32) -> f32 {
    let (mut v, mut a, mut f, mut n) = (0.0, 0.5, 1.0, 0.0);
    for i in 0..oct {
        v += a * vnoise(x * f, z * f, s + i * 31);
        n += a;
        a *= 0.5;
        f *= 2.03;
    }
    v / n
}

pub fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn mixc(a: u32, b: u32, t: f32) -> u32 {
    crate::gfx::mix(a, b, (t.clamp(0.0, 1.0) * 255.0) as u32)
}

/// Multiply a colour by f (may brighten up to 2x).
#[inline]
pub fn mulc(c: u32, f: f32) -> u32 {
    let k = (f.clamp(0.0, 2.0) * 256.0) as u32;
    let r = (((c >> 16) & 255) * k >> 8).min(255);
    let g = (((c >> 8) & 255) * k >> 8).min(255);
    let b = ((c & 255) * k >> 8).min(255);
    (r << 16) | (g << 8) | b
}

fn vary(c: u32, r: f32, amt: f32) -> u32 {
    mulc(c, 1.0 + (r - 0.5) * amt)
}

fn dist(x: f32, z: f32, px: f32, pz: f32) -> f32 {
    let (dx, dz) = (x - px, z - pz);
    sqrtf(dx * dx + dz * dz)
}

fn seg_dist(x: f32, z: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vz) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * vx + (z - a.1) * vz) / (vx * vx + vz * vz)).clamp(0.0, 1.0);
    dist(x, z, a.0 + vx * t, a.1 + vz * t)
}

fn line_dist(x: f32, z: f32, pts: &[(f32, f32)]) -> f32 {
    let mut d = f32::MAX;
    for w in pts.windows(2) {
        d = d.min(seg_dist(x, z, w[0], w[1]));
    }
    d
}

fn shore_r(th: f32) -> f32 {
    166.0 + 60.0 * (fbm(5.0 + 1.6 * cosf(th), 5.0 + 1.6 * sinf(th), 3, 11) - 0.5)
}

/// How far inside each part of the lake a point is (> 0 inside): the
/// main lake, the reed bay, the river.
fn lobes(x: f32, z: f32) -> (f32, f32, f32) {
    let (dx, dz) = (x - LC.0, z - LC.1);
    let r = sqrtf(dx * dx + dz * dz);
    let lm = 1.0 - r / shore_r(atan2f(dz, dx));
    let lb = 1.0 - dist(x, z, BAY.0, BAY.1) / (BAY.2 * (0.85 + 0.3 * vnoise(x / 14.0, z / 14.0, 5)));
    let lr = (1.0 - line_dist(x, z, &RIVER) / 6.0) * 0.08;
    (lm, lb, lr)
}

#[derive(Clone, Copy)]
pub struct Rect {
    pub x0: f32,
    pub z0: f32,
    pub x1: f32,
    pub z1: f32,
    pub h: f32,
}

impl Rect {
    pub fn has(&self, x: f32, z: f32, m: f32) -> bool {
        x > self.x0 - m && x < self.x1 + m && z > self.z0 - m && z < self.z1 + m
    }
}

/// Something built from triangles standing in the world.
#[derive(Clone, Copy)]
pub struct Obj {
    pub m: usize,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
}

pub struct Place {
    pub name: &'static str,
    pub x: f32,
    pub z: f32,
}

/// What the renderer needs of a cell, packed together: one cache line
/// fetch per step of a ray instead of five.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Cell {
    pub top: f32,
    pub col: u32,
    pub nrm: u16,
    pub flag: u8,
    pub ao: u8,
}

pub struct World {
    pub cells: Vec<Cell>,
    pub top: Vec<f32>,
    pub gnd: Vec<f32>,
    pub col: Vec<u32>,
    pub nrm: Vec<u16>,
    pub flag: Vec<u8>,
    pub img: Vec<u32>,
    pub objs: Vec<Obj>,
    pub decks: Vec<Rect>,
    pub solid: Vec<Rect>,
    pub places: Vec<Place>,
    pub cabin: (f32, f32),
    pub shop: (f32, f32),
    pub ants: (f32, f32),
    pub boat0: (f32, f32, f32),
    pub start: (f32, f32, f32),
    pub light: [f32; 3],
    /// how open each cell is to the sky (0 under a dense crown, 255 open)
    pub ao: Vec<u8>,
    /// the sun's shadows on a coarser grid (SH_N x SH_N, 1 m cells):
    /// 255 in the sun, 0 in the shade; built over several frames into
    /// `sh_next` for the sun direction `sh_sun`, then swapped in
    pub sh: Vec<u8>,
    pub sh_next: Vec<u8>,
    pub sh_row: usize,
    pub sh_sun: [f32; 3],
    pub sh_valid: bool,
}

/// The shadow grid: 1 m cells.
pub const SH_N: usize = 512;
const SH_CELL: f32 = SIZE / SH_N as f32;

// mesh ids (see mesh.rs)
pub const M_CABIN: usize = 0;
pub const M_SHOP: usize = 1;
pub const M_SAUNA: usize = 2;
pub const M_LIGHT: usize = 3;
pub const M_BOAT: usize = 4;
pub const M_MOTOR: usize = 5;
pub const M_OAR: usize = 6;
pub const M_ANTS: usize = 7;
pub const M_DUCK: usize = 8;
pub const M_DOCK0: usize = 9;

impl World {
    #[inline]
    pub fn idx(x: f32, z: f32) -> usize {
        let i = ((x / CELL) as i32).clamp(0, N as i32 - 1) as usize;
        let j = ((z / CELL) as i32).clamp(0, N as i32 - 1) as usize;
        j * N + i
    }

    /// The drawn height, smoothly between cell centres.
    #[inline]
    pub fn top_at(&self, x: f32, z: f32) -> f32 {
        Self::bilin(&self.top, x, z)
    }

    pub fn gnd_at(&self, x: f32, z: f32) -> f32 {
        Self::bilin(&self.gnd, x, z)
    }

    #[inline]
    fn bilin(v: &[f32], x: f32, z: f32) -> f32 {
        let gx = (x / CELL - 0.5).clamp(0.0, N as f32 - 1.001);
        let gz = (z / CELL - 0.5).clamp(0.0, N as f32 - 1.001);
        let (i, j) = (gx as usize, gz as usize);
        let (fx, fz) = (gx - i as f32, gz - j as f32);
        let k = j * N + i;
        let a = v[k];
        let b = v[k + 1];
        let c = v[k + N];
        let d = v[k + N + 1];
        let ab = a + (b - a) * fx;
        let cd = c + (d - c) * fx;
        ab + (cd - ab) * fz
    }

    /// Where Alex can stand: the ground, a dock, or nothing (deep water,
    /// a house, a tree trunk).
    pub fn walk_h(&self, x: f32, z: f32) -> Option<f32> {
        if x < 2.0 || z < 2.0 || x > SIZE - 2.0 || z > SIZE - 2.0 {
            return None;
        }
        for d in self.decks.iter() {
            if d.has(x, z, 0.0) {
                return Some(d.h);
            }
        }
        for s in self.solid.iter() {
            if s.has(x, z, 0.3) {
                return None;
            }
        }
        let k = Self::idx(x, z);
        if self.flag[k] & (F_TRUNK | F_ROCK) != 0 && self.top[k] > self.gnd[k] + 0.6 || self.flag[k] & F_TREE != 0 && self.top[k] > self.gnd[k] + 1.2 {
            return None;
        }
        let g = self.gnd_at(x, z);
        if g < -0.55 {
            return None;
        }
        Some(if self.flag[k] & F_ROCK != 0 { self.top[k].max(g) } else { g.max(-0.3) })
    }

    /// Can the boat's hull be here? Deep enough water, no rock or island
    /// above the water, no dock; reeds bend aside.
    pub fn boat_free(&self, x: f32, z: f32) -> bool {
        if x < 3.0 || z < 3.0 || x > SIZE - 3.0 || z > SIZE - 3.0 {
            return false;
        }
        let k = Self::idx(x, z);
        let reed = self.flag[k] & F_REED != 0;
        self.gnd_at(x, z) < -0.3 && (reed || self.top[k] < 0.05) && !self.decks.iter().any(|d| d.has(x, z, 0.4))
    }

    pub fn place(&self, k: usize) -> (f32, f32) {
        (self.places[k].x, self.places[k].z)
    }

    pub fn near_place(&self, k: usize, x: f32, z: f32, r: f32) -> bool {
        let p = &self.places[k];
        dist(x, z, p.x, p.z) < r
    }

    /// The first point on a line from inside the lake out where the
    /// ground rises above the water.
    fn shore_along(&self, x0: f32, z0: f32, dx: f32, dz: f32) -> (f32, f32) {
        let mut t = 0.0;
        while t < 400.0 {
            let (x, z) = (x0 + dx * t, z0 + dz * t);
            if self.gnd[Self::idx(x, z)] > 0.0 {
                return (x, z);
            }
            t += 0.5;
        }
        (x0, z0)
    }

    pub fn generate() -> World {
        let nn = N * N;
        let mut w = World {
            top: vec![0.0; nn],
            gnd: vec![0.0; nn],
            col: vec![0; nn],
            nrm: vec![0; nn],
            flag: vec![0; nn],
            img: vec![0; MAPI * MAPI],
            objs: Vec::new(),
            decks: Vec::new(),
            solid: Vec::new(),
            places: Vec::new(),
            cabin: (0.0, 0.0),
            shop: (0.0, 0.0),
            ants: (0.0, 0.0),
            boat0: (0.0, 0.0, 0.0),
            start: (0.0, 0.0, 0.0),
            light: [0.0; 3],
            ao: vec![255; nn],
            cells: Vec::new(),
            sh: vec![255; SH_N * SH_N],
            sh_next: vec![255; SH_N * SH_N],
            sh_row: 0,
            sh_sun: [0.0, 1.0, 0.0],
            sh_valid: false,
        };
        let mut lk = vec![0.0f32; nn];
        // the ground
        for j in 0..N {
            for i in 0..N {
                let (x, z) = ((i as f32 + 0.5) * CELL, (j as f32 + 0.5) * CELL);
                let (lm, lb, lr) = lobes(x, z);
                let l = lm.max(lb).max(lr);
                let k = j * N + i;
                lk[k] = l;
                let mut g;
                if l > 0.0 {
                    let mut d: f32 = 0.0;
                    if lm > 0.0 {
                        let hd = dist(x, z, HOLE.0, HOLE.1);
                        d = d.max(0.3 + 13.0 * sstep(0.0, 0.45, lm) * (0.75 + 0.5 * fbm(x / 45.0, z / 45.0, 3, 5)) + 9.0 * expf(-hd * hd / 800.0));
                    }
                    if lb > 0.0 {
                        d = d.max(0.25 + 2.0 * sstep(0.0, 0.7, lb));
                    }
                    if lr > 0.0 {
                        d = d.max(0.25 + 1.6 * sstep(0.0, 0.08, lr));
                        w.flag[k] |= F_RIVER;
                    }
                    if lb > lm && lb > 0.0 {
                        w.flag[k] |= F_BAY;
                    }
                    g = -d + (vnoise(x / 3.0, z / 3.0, 9) - 0.5) * 0.15;
                } else {
                    let t = -l;
                    let nz = fbm(x / 70.0, z / 70.0, 4, 3) - 0.5;
                    g = 0.35 + 18.0 * t + 60.0 * t * t + nz * (2.0 + 30.0 * t) * sstep(0.0, 0.12, t);
                    g = g.min(42.0);
                }
                for (cx, cz, r) in [ISL1, ISL2] {
                    let d = dist(x, z, cx, cz) / r;
                    if d < 1.3 {
                        let gi = 6.0 * (1.0 - d * d) - 1.6 + (fbm(x / 9.0, z / 9.0, 2, 7) - 0.5) * 1.6;
                        if gi > g {
                            g = gi;
                        }
                    }
                }
                let e = (1.0 - x.min(z).min(SIZE - x).min(SIZE - z) / 45.0).max(0.0);
                g += 30.0 * e * e;
                w.gnd[k] = g;
            }
        }
        // the village on the south shore
        let (_, zs) = w.shore_along(256.0, LC.1, 0.0, 1.0);
        let (_, zs_shop) = w.shore_along(282.0, LC.1, 0.0, 1.0);
        let (_, zs_sauna) = w.shore_along(214.0, LC.1, 0.0, 1.0);
        w.cabin = (238.0, zs + 24.0);
        w.shop = (282.0, zs_shop + 9.0);
        let sauna = (214.0, zs_sauna + 6.0);
        for (c, r, lv) in [(w.cabin, 17.0f32, 1.3f32), (w.shop, 11.0, 0.9), (sauna, 7.0, 0.8)] {
            let ri = (r / CELL) as i32;
            let (ci, cj) = ((c.0 / CELL) as i32, (c.1 / CELL) as i32);
            for dj in -ri..=ri {
                for di in -ri..=ri {
                    let (i, j) = (ci + di, cj + dj);
                    if i < 0 || j < 0 || i >= N as i32 || j >= N as i32 {
                        continue;
                    }
                    let k = j as usize * N + i as usize;
                    let d = dist((i as f32 + 0.5) * CELL, (j as f32 + 0.5) * CELL, c.0, c.1);
                    let t = sstep(r, r * 0.55, d);
                    if w.gnd[k] > -0.2 {
                        w.gnd[k] = w.gnd[k] * (1.0 - t) + lv * t;
                    }
                }
            }
        }
        // paths
        let paths: [[(f32, f32); 3]; 2] = [
            [(w.cabin.0, w.cabin.1 - 5.0), ((w.cabin.0 + w.shop.0) * 0.5, (w.cabin.1 + w.shop.1) * 0.5 - 3.0), (w.shop.0 - 2.0, w.shop.1 - 4.0)],
            [(w.cabin.0 - 3.0, w.cabin.1 - 5.0), ((w.cabin.0 + sauna.0) * 0.5, (w.cabin.1 + sauna.1) * 0.5 - 2.0), (sauna.0 + 2.0, sauna.1)],
        ];
        for p in paths.iter() {
            let (mut x0, mut z0, mut x1, mut z1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for q in p.iter() {
                x0 = x0.min(q.0);
                z0 = z0.min(q.1);
                x1 = x1.max(q.0);
                z1 = z1.max(q.1);
            }
            let (i0, j0) = (((x0 - 2.0) / CELL) as i32, ((z0 - 2.0) / CELL) as i32);
            let (i1, j1) = (((x1 + 2.0) / CELL) as i32, ((z1 + 2.0) / CELL) as i32);
            for j in j0.max(0)..=j1.min(N as i32 - 1) {
                for i in i0.max(0)..=i1.min(N as i32 - 1) {
                    let (x, z) = ((i as f32 + 0.5) * CELL, (j as f32 + 0.5) * CELL);
                    let k = j as usize * N + i as usize;
                    if line_dist(x, z, p) < 0.9 + vnoise(x, z, 33) * 0.4 && w.gnd[k] > 0.0 {
                        w.flag[k] |= F_PATH;
                    }
                }
            }
        }
        w.top.copy_from_slice(&w.gnd);
        w.normals();
        // ground colours
        for j in 0..N {
            for i in 0..N {
                let k = j * N + i;
                let (x, z) = ((i as f32 + 0.5) * CELL, (j as f32 + 0.5) * CELL);
                let g = w.gnd[k];
                let n = fbm(x / 7.0, z / 7.0, 2, 13);
                let fine = rnd(i as i32, j as i32, 14);
                let c = if g < 0.0 {
                    let d = -g;
                    vary(mixc(0xb4a476, 0x4a4632, sstep(1.0, 6.0, d + (n - 0.5) * 2.0)), fine, 0.12)
                } else {
                    let ny = w.ny(k);
                    let slope = 1.0 - ny;
                    let near = lk[k] > -0.035 || (g < 0.7 && (dist(x, z, ISL1.0, ISL1.1) < ISL1.2 || dist(x, z, ISL2.0, ISL2.1) < ISL2.2));
                    let mut c = mixc(0x4a8630, 0x76a03c, n);
                    c = mixc(c, 0x6a744a, sstep(18.0, 34.0, g));
                    if near && g < 0.9 {
                        c = mixc(0xd4c290, c, sstep(0.5, 0.9, g));
                    }
                    c = mixc(c, 0x7e7a70, sstep(0.38, 0.62, slope));
                    if w.flag[k] & F_PATH != 0 {
                        c = mixc(0x9c8662, 0x8a765a, n);
                    }
                    vary(c, fine, 0.16)
                };
                w.col[k] = c;
            }
        }
        // the lighthouse island's top
        let mut light = [ISL1.0, 0.0, ISL1.1];
        for dj in -12..=12 {
            for di in -12..=12 {
                let (x, z) = (ISL1.0 + di as f32 * 0.5, ISL1.1 + dj as f32 * 0.5);
                let g = w.gnd[Self::idx(x, z)];
                if g > light[1] {
                    light = [x, g, z];
                }
            }
        }
        w.light = light;
        // trees
        let clear: [(f32, f32, f32); 5] = [(w.cabin.0, w.cabin.1, 15.0), (w.shop.0, w.shop.1, 12.0), (sauna.0, sauna.1, 6.0), (light[0], light[2], 6.0), ((w.cabin.0 + w.shop.0) * 0.5, w.cabin.1 - 8.0, 14.0)];
        let step = 3.2;
        let ng = (SIZE / step) as i32;
        for gj in 0..ng {
            for gi in 0..ng {
                let x = (gi as f32 + 0.15 + 0.7 * rnd(gi, gj, 41)) * step;
                let z = (gj as f32 + 0.15 + 0.7 * rnd(gi, gj, 40)) * step;
                let k = Self::idx(x, z);
                let g = w.gnd[k];
                if g < 0.55 || w.flag[k] & F_PATH != 0 || clear.iter().any(|c| dist(x, z, c.0, c.1) < c.2 + 4.0) {
                    continue;
                }
                if 1.0 - w.ny(k) > 0.5 {
                    continue;
                }
                let mut dens = fbm(x / 55.0, z / 55.0, 3, 21);
                if dist(x, z, ISL2.0, ISL2.1) < ISL2.2 {
                    dens = 0.85;
                } else if dist(x, z, ISL1.0, ISL1.1) < ISL1.2 {
                    dens = 0.4;
                }
                if lk[k] > -0.04 {
                    dens *= 0.75;
                }
                if rnd(gi, gj, 42) > (dens - 0.28) * 2.4 {
                    continue;
                }
                let spruce = rnd(gi, gj, 43) < 0.72 || g > 9.0;
                let r = rnd(gi, gj, 44);
                if spruce {
                    let h = 8.0 + r * 9.0;
                    w.stamp_tree(x, z, h, h * 0.2 + 0.4, true, gi, gj);
                } else {
                    let h = 6.0 + r * 5.0;
                    w.stamp_tree(x, z, h, h * 0.36, false, gi, gj);
                }
            }
        }
        // reeds and water lilies (none by the docks: the boat and the
        // casts need open water there)
        let (iix, iiz) = w.shore_along(ISL1.0, ISL1.1 + 40.0, 0.0, -1.0);
        let open = [(282.0 - 9.0, zs_shop - 28.0, 282.0 + 9.0, zs_shop + 4.0), (214.0 - 7.0, zs_sauna - 14.0, 214.0 + 7.0, zs_sauna + 3.0), (iix - 7.0, iiz - 3.0, iix + 7.0, iiz + 16.0)];
        for j in 0..N {
            for i in 0..N {
                let k = j * N + i;
                let g = w.gnd[k];
                if g > -0.1 || g < -2.2 {
                    continue;
                }
                let (x, z) = ((i as f32 + 0.5) * CELL, (j as f32 + 0.5) * CELL);
                if open.iter().any(|o| x > o.0 && x < o.2 && z > o.1 && z < o.3) {
                    continue;
                }
                let bay = w.flag[k] & F_BAY != 0;
                let reedy = bay || fbm(x / 25.0, z / 25.0, 2, 61) > 0.63;
                if g > -1.2 && reedy && fbm(x / 8.0, z / 8.0, 2, 62) > 0.47 {
                    let r = rnd(i as i32, j as i32, 64);
                    w.top[k] = 0.7 + r * 1.1;
                    w.col[k] = mixc(0x6a8a36, 0xb4a85e, rnd(i as i32, j as i32, 65));
                    w.flag[k] |= F_REED;
                } else if bay && g < -0.35 && fbm(x / 6.0, z / 6.0, 2, 63) > 0.58 {
                    w.flag[k] |= F_LILY;
                }
            }
        }
        // rocks: a rocky shore in the north-east, a few others
        for k in 0..220 {
            let (x, z) = if k < 140 {
                let a = rnd(k, 0, 71) * core::f32::consts::TAU;
                let rr = sqrtf(rnd(k, 1, 71)) * 45.0;
                (ROCKS.0 + cosf(a) * rr, ROCKS.1 + sinf(a) * rr)
            } else {
                let a = rnd(k, 0, 72) * core::f32::consts::TAU;
                let r = shore_r(a) + (rnd(k, 1, 72) - 0.5) * 10.0;
                (LC.0 + cosf(a) * r, LC.1 + sinf(a) * r)
            };
            let g = w.gnd[Self::idx(x, z)];
            if !(-1.6..=3.0).contains(&g) || clear.iter().any(|c| dist(x, z, c.0, c.1) < c.2) {
                continue;
            }
            w.stamp_rock(x, z, 0.5 + rnd(k, 2, 73) * 1.4, k);
        }
        w.normals();
        w.occlusion();
        w.pack();
        // the buildings and docks
        let cabin = w.cabin;
        let shop = w.shop;
        w.objs.push(Obj { m: M_CABIN, x: cabin.0, y: w.gnd_at(cabin.0, cabin.1), z: cabin.1, yaw: -core::f32::consts::FRAC_PI_2 });
        w.solid.push(Rect { x0: cabin.0 - 4.2, z0: cabin.1 - 3.2, x1: cabin.0 + 4.2, z1: cabin.1 + 3.2, h: 0.0 });
        w.objs.push(Obj { m: M_SHOP, x: shop.0, y: w.gnd_at(shop.0, shop.1), z: shop.1, yaw: -core::f32::consts::FRAC_PI_2 });
        w.solid.push(Rect { x0: shop.0 - 2.7, z0: shop.1 - 2.2, x1: shop.0 + 2.7, z1: shop.1 + 2.2, h: 0.0 });
        w.ants = (shop.0, shop.1 - 1.2);
        w.objs.push(Obj { m: M_ANTS, x: w.ants.0, y: w.gnd_at(shop.0, shop.1) + 0.05, z: w.ants.1, yaw: -core::f32::consts::FRAC_PI_2 });
        w.objs.push(Obj { m: M_SAUNA, x: sauna.0, y: w.gnd_at(sauna.0, sauna.1), z: sauna.1, yaw: -core::f32::consts::FRAC_PI_2 });
        w.solid.push(Rect { x0: sauna.0 - 1.8, z0: sauna.1 - 1.8, x1: sauna.0 + 1.8, z1: sauna.1 + 1.8, h: 0.0 });
        w.objs.push(Obj { m: M_LIGHT, x: light[0], y: light[1] - 0.2, z: light[2], yaw: 0.0 });
        w.solid.push(Rect { x0: light[0] - 1.7, z0: light[2] - 1.7, x1: light[0] + 1.7, z1: light[2] + 1.7, h: 0.0 });
        let dz = zs_shop;
        w.decks.push(Rect { x0: shop.0 - 1.2, z0: dz - 20.0, x1: shop.0 + 1.2, z1: dz + 3.0, h: 0.55 });
        let (ix, iz) = w.shore_along(ISL1.0, ISL1.1 + 40.0, 0.0, -1.0);
        w.decks.push(Rect { x0: ix - 1.0, z0: iz - 1.0, x1: ix + 1.0, z1: iz + 9.0, h: 0.5 });
        w.decks.push(Rect { x0: sauna.0 - 0.8, z0: zs_sauna - 7.0, x1: sauna.0 + 0.8, z1: sauna.1 - 1.9, h: 0.5 });
        w.boat0 = (shop.0 + 2.6, dz - 14.0, -core::f32::consts::FRAC_PI_2);
        let sz = cabin.1 - 6.5;
        w.start = (cabin.0, sz, atan2f(dz - 10.0 - sz, shop.0 - cabin.0));
        // places
        let (rx, rz) = RIVER[2];
        let places: [(&str, f32, f32); NPLACE] = [
            ("Kodu", cabin.0, cabin.1),
            ("Kalapood", shop.0, shop.1),
            ("Pilliroolaht", BAY.0 + 8.0, BAY.1 - 4.0),
            ("Majakasaar", ISL1.0, ISL1.1),
            ("Väike saar", ISL2.0, ISL2.1),
            ("Sügav auk", HOLE.0, HOLE.1),
            ("Kivine kallas", ROCKS.0, ROCKS.1),
            ("Jõesuue", rx, rz),
            ("Saun", sauna.0, sauna.1),
        ];
        for (name, x, z) in places {
            w.places.push(Place { name, x, z });
        }
        w.make_map();
        w
    }

    /// The upward part of a cell's normal.
    pub fn ny(&self, k: usize) -> f32 {
        let (nx, nz) = Self::unpack(self.nrm[k]);
        sqrtf((1.0 - nx * nx - nz * nz).max(0.0))
    }

    #[inline]
    pub fn unpack(v: u16) -> (f32, f32) {
        ((v as u8 as i8) as f32 * (1.0 / 127.0), ((v >> 8) as u8 as i8) as f32 * (1.0 / 127.0))
    }

    /// Ambient occlusion: how much higher land and crowns stand around a
    /// cell (the ground under trees, the inside of a crown, the foot of
    /// a hill get less of the sky's light).
    fn occlusion(&mut self) {
        const DIRS: [(f32, f32); 8] = [(1.0, 0.0), (0.707, 0.707), (0.0, 1.0), (-0.707, 0.707), (-1.0, 0.0), (-0.707, -0.707), (0.0, -1.0), (0.707, -0.707)];
        let mut ao = vec![255u8; N * N];
        for j in 0..N {
            for i in 0..N {
                let k = j * N + i;
                let h0 = self.top[k].max(0.0);
                let mut occ = 0.0;
                for (dx, dz) in DIRS.iter() {
                    for (r, wgt) in [(2.0f32, 0.6f32), (5.0, 0.4)] {
                        let (si, sj) = (i as i32 + (dx * r) as i32, j as i32 + (dz * r) as i32);
                        if si < 0 || sj < 0 || si >= N as i32 || sj >= N as i32 {
                            continue;
                        }
                        let h = self.top[sj as usize * N + si as usize].max(0.0);
                        let rise = (h - h0) / (r * CELL);
                        occ += wgt * (rise * 0.7).clamp(0.0, 1.0);
                    }
                }
                ao[k] = (255.0 * (1.0 - occ / 8.0 * 0.85)) as u8;
            }
        }
        self.ao = ao;
    }

    fn pack(&mut self) {
        self.cells = (0..N * N).map(|k| Cell { top: self.top[k], col: self.col[k], nrm: self.nrm[k], flag: self.flag[k], ao: self.ao[k] }).collect();
    }

    /// The drawn height from the packed cells, smoothly between centres.
    #[inline]
    pub fn ctop_at(&self, x: f32, z: f32) -> f32 {
        let gx = (x / CELL - 0.5).clamp(0.0, N as f32 - 1.001);
        let gz = (z / CELL - 0.5).clamp(0.0, N as f32 - 1.001);
        let (i, j) = (gx as usize, gz as usize);
        let (fx, fz) = (gx - i as f32, gz - j as f32);
        let k = j * N + i;
        let c = &self.cells;
        let a = c[k].top;
        let b = c[k + 1].top;
        let cc = c[k + N].top;
        let d = c[k + N + 1].top;
        let ab = a + (b - a) * fx;
        let cd = cc + (d - cc) * fx;
        ab + (cd - ab) * fz
    }

    /// Sun visibility (0..1) at a point, smoothly between shadow cells.
    #[inline]
    pub fn sh_at(&self, x: f32, z: f32) -> f32 {
        let gx = (x / SH_CELL - 0.5).clamp(0.0, SH_N as f32 - 1.001);
        let gz = (z / SH_CELL - 0.5).clamp(0.0, SH_N as f32 - 1.001);
        let (i, j) = (gx as usize, gz as usize);
        let (fx, fz) = (gx - i as f32, gz - j as f32);
        let k = j * SH_N + i;
        let v = &self.sh;
        let a = v[k] as f32;
        let b = v[k + 1] as f32;
        let c = v[k + SH_N] as f32;
        let d = v[k + SH_N + 1] as f32;
        let ab = a + (b - a) * fx;
        let cd = c + (d - c) * fx;
        (ab + (cd - ab) * fz) * (1.0 / 255.0)
    }

    /// Ambient occlusion (0..1) at a cell.
    #[inline]
    pub fn ao_k(&self, k: usize) -> f32 {
        self.ao[k] as f32 * (1.0 / 255.0)
    }

    /// The sun's shadows for shadow rows j0..j1, into `out` (the
    /// `sh_next` grid; rows are disjoint, so strips may run on several
    /// cores at once).
    pub fn shadow_rows(&self, sun: [f32; 3], out: *mut u8, j0: usize, j1: usize) {
        let hl = sqrtf(sun[0] * sun[0] + sun[2] * sun[2]).max(1e-4);
        let (sx, sz) = (sun[0] / hl, sun[2] / hl);
        let slope = (sun[1] / hl).max(0.04);
        for j in j0..j1.min(SH_N) {
            for i in 0..SH_N {
                let (x, z) = ((i as f32 + 0.5) * SH_CELL, (j as f32 + 0.5) * SH_CELL);
                let k0 = Self::idx(x, z);
                // the ground under a crown is shaded by its own crown
                let h0 = if self.flag[k0] & F_TREE != 0 { self.top[k0] - 0.3 } else { self.top[k0].max(0.0) + 0.05 };
                let mut vis = 1.0f32;
                let mut d = 0.7f32;
                while d < 34.0 {
                    let need = h0 + slope * d;
                    if need > 26.0 {
                        break;
                    }
                    let h = self.top[Self::idx(x + sx * d, z + sz * d)];
                    if h > need {
                        vis = vis.min(1.0 - ((h - need) / 1.2).min(1.0));
                        if vis <= 0.0 {
                            break;
                        }
                    }
                    d += 0.45 + d * 0.04;
                }
                unsafe { *out.add(j * SH_N + i) = (vis.max(0.0) * 255.0) as u8 };
            }
        }
    }

    fn normals(&mut self) {
        for j in 0..N {
            for i in 0..N {
                let k = j * N + i;
                let l = self.top[if i > 0 { k - 1 } else { k }];
                let r = self.top[if i + 1 < N { k + 1 } else { k }];
                let u = self.top[if j > 0 { k - N } else { k }];
                let d = self.top[if j + 1 < N { k + N } else { k }];
                let (nx, nz) = ((l - r) / (2.0 * CELL), (u - d) / (2.0 * CELL));
                let len = sqrtf(nx * nx + nz * nz + 1.0);
                let (px, pz) = ((nx / len * 127.0) as i8 as u8 as u16, (nz / len * 127.0) as i8 as u8 as u16);
                self.nrm[k] = px | (pz << 8);
            }
        }
    }

    fn stamp_tree(&mut self, x: f32, z: f32, h: f32, r: f32, spruce: bool, gi: i32, gj: i32) {
        let ri = (r / CELL) as i32 + 1;
        let (ci, cj) = ((x / CELL) as i32, (z / CELL) as i32);
        let g0 = self.gnd[Self::idx(x, z)];
        let tone = rnd(gi, gj, 46);
        let base = if spruce { mixc(0x1c3820, 0x2e4c26, tone) } else { mixc(0x3a6a28, 0x648c32, tone) };
        for dj in -ri..=ri {
            for di in -ri..=ri {
                let (i, j) = (ci + di, cj + dj);
                if i < 0 || j < 0 || i >= N as i32 || j >= N as i32 {
                    continue;
                }
                let (px, pz) = ((i as f32 + 0.5) * CELL, (j as f32 + 0.5) * CELL);
                let d = dist(px, pz, x, z);
                if d >= r {
                    continue;
                }
                let rr = d / r;
                let jit = rnd(i, j, 44);
                let th = if spruce {
                    g0 + 0.6 + (h - 0.6) * (1.0 - rr) - jit * 0.6
                } else {
                    let cy = g0 + h * 0.62;
                    cy + h * 0.38 * sqrtf(1.0 - rr * rr) - jit * 0.4
                };
                let k = j as usize * N + i as usize;
                if th > self.top[k] {
                    self.top[k] = th;
                    self.col[k] = vary(base, rnd(i, j, 45), 0.35);
                    self.flag[k] |= F_TREE;
                }
                if d < 0.5 {
                    self.flag[k] |= F_TRUNK;
                }
            }
        }
    }

    fn stamp_rock(&mut self, x: f32, z: f32, r: f32, seed: i32) {
        let ri = (r / CELL) as i32 + 1;
        let (ci, cj) = ((x / CELL) as i32, (z / CELL) as i32);
        let g0 = self.gnd[Self::idx(x, z)];
        let base = mixc(0x6c6a64, 0x948e84, rnd(seed, 3, 74));
        let hk = 0.55 + rnd(seed, 4, 74) * 0.4;
        for dj in -ri..=ri {
            for di in -ri..=ri {
                let (i, j) = (ci + di, cj + dj);
                if i < 0 || j < 0 || i >= N as i32 || j >= N as i32 {
                    continue;
                }
                let (px, pz) = ((i as f32 + 0.5) * CELL, (j as f32 + 0.5) * CELL);
                let rr = dist(px, pz, x, z) / r;
                if rr >= 1.0 {
                    continue;
                }
                let th = g0 - 0.15 + r * hk * sqrtf(1.0 - rr * rr);
                let k = j as usize * N + i as usize;
                if th > self.top[k] {
                    self.top[k] = th;
                    let moss = if th > 0.2 && rr < 0.5 { 0.35 * rnd(i, j, 75) } else { 0.0 };
                    self.col[k] = mixc(vary(base, rnd(i, j, 76), 0.25), 0x5a7034, moss);
                    self.flag[k] |= F_ROCK;
                    self.flag[k] &= !F_REED;
                }
            }
        }
    }

    fn make_map(&mut self) {
        let s = N / MAPI;
        for j in 0..MAPI {
            for i in 0..MAPI {
                let k = (j * s + s / 2) * N + i * s + s / 2;
                let (g, t) = (self.gnd[k], self.top[k]);
                let c = if t < 0.0 {
                    if self.flag[k] & F_LILY != 0 {
                        0x4a8a3a
                    } else {
                        mixc(0x6ab0d0, 0x123a68, sstep(0.0, 13.0, -g))
                    }
                } else {
                    let (nx, _) = Self::unpack(self.nrm[k]);
                    mulc(self.col[k], 0.95 + nx * 0.9)
                };
                self.img[j * MAPI + i] = c;
            }
        }
    }
}
