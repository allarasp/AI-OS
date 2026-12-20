//! Alexi kalapüük: drawing the view.
//!
//! The land is drawn a screen column at a time (a "voxel space" height
//! map renderer): each column walks out from the eye over the height
//! map, front to back, and fills the rows each step newly covers. That
//! is cheap enough for a sharp picture on one core. Looking up and down
//! shifts the horizon. Things made of triangles (houses, docks, the boat,
//! people, ducks, fish) are drawn after the land against the same depth
//! buffer. Last comes the water: every water pixel mirrors what stands
//! above the shore line of its column (the land, the trees, the houses,
//! the sky with its sun, moon and clouds), wobbled by the waves, mixed by
//! the angle with the colour of the water and the bottom under it.

use super::mesh::*;
use super::world::*;
use alloc::vec::Vec;
use libm::{cosf, sinf, sqrtf};

pub const KS: u8 = 0;
pub const KT: u8 = 1;
pub const KW: u8 = 2;
pub const KO: u8 = 3;

pub struct Frame {
    pub buf: Vec<u32>,
    pub zb: Vec<f32>,
    pub kind: Vec<u8>,
    pub dep: Vec<u8>,
    pub w: i32,
    pub h: i32,
}

impl Frame {
    pub fn new(w: i32, h: i32) -> Frame {
        let n = (w * h) as usize;
        Frame { buf: alloc::vec![0; n], zb: alloc::vec![0.0; n], kind: alloc::vec![0; n], dep: alloc::vec![0; n], w, h }
    }
}

pub struct Cam {
    pub e: [f32; 3],
    pub fx: f32,
    pub fz: f32,
    pub rx: f32,
    pub rz: f32,
    pub focal: f32,
    pub cx: f32,
    pub hor: f32,
}

impl Cam {
    pub fn new(e: [f32; 3], yaw: f32, pitch: f32, w: i32, h: i32) -> Cam {
        let focal = w as f32 * 0.5 / 0.78;
        let (fx, fz) = (cosf(yaw), sinf(yaw));
        Cam { e, fx, fz, rx: -fz, rz: fx, focal, cx: w as f32 * 0.5, hor: h as f32 * 0.5 + libm::tanf(pitch) * focal }
    }

    /// Camera space: (right, up, forward).
    #[inline]
    pub fn to_cam(&self, p: [f32; 3]) -> [f32; 3] {
        let (x, y, z) = (p[0] - self.e[0], p[1] - self.e[1], p[2] - self.e[2]);
        [x * self.rx + z * self.rz, y, x * self.fx + z * self.fz]
    }

    /// Screen position and depth of a world point in front of the eye.
    pub fn proj(&self, p: [f32; 3]) -> Option<(f32, f32, f32)> {
        let c = self.to_cam(p);
        if c[2] < 0.05 {
            return None;
        }
        Some((self.cx + c[0] / c[2] * self.focal, self.hor - c[1] / c[2] * self.focal, c[2]))
    }
}

#[derive(Clone)]
pub struct Env {
    pub sun: [f32; 3],
    pub moon: [f32; 3],
    pub sun_k: f32,
    pub amb: f32,
    pub tint: [f32; 3],
    pub zen: u32,
    pub horc: u32,
    pub glow_k: f32,
    pub sun_c: u32,
    pub night: f32,
    pub cloud_c: u32,
    pub fogc: u32,
    pub fog_d: f32,
    pub maxd: f32,
    pub deep: u32,
    pub bottom: u32,
    pub t: f32,
    pub wind: (f32, f32),
    pub wave: f32,
    pub lantern: f32,
    pub fixed_light: bool,
}

#[inline]
pub fn lit(c: u32, r: f32, g: f32, b: f32) -> u32 {
    let cr = (((c >> 16) & 255) as f32 * r).min(255.0) as u32;
    let cg = (((c >> 8) & 255) as f32 * g).min(255.0) as u32;
    let cb = ((c & 255) as f32 * b).min(255.0) as u32;
    (cr << 16) | (cg << 8) | cb
}

#[inline]
fn fog(env: &Env, z: f32) -> f32 {
    let t = z / env.fog_d;
    (t * t * 0.6 + t * 0.15).min(1.0)
}

pub struct Sky<'a> {
    pub clouds: &'a [u8],
}

pub const CLOUD_N: usize = 128;

impl Sky<'_> {
    fn cloud(&self, u: f32, v: f32) -> f32 {
        let (fu, fv) = (libm::floorf(u), libm::floorf(v));
        let (iu, iv) = (fu as i32, fv as i32);
        let (tu, tv) = (u - fu, v - fv);
        let m = CLOUD_N as i32 - 1;
        let at = |a: i32, b: i32| self.clouds[((b & m) as usize) * CLOUD_N + (a & m) as usize] as f32;
        let a = at(iu, iv) + (at(iu + 1, iv) - at(iu, iv)) * tu;
        let b = at(iu, iv + 1) + (at(iu + 1, iv + 1) - at(iu, iv + 1)) * tu;
        (a + (b - a) * tv) * (1.0 / 255.0)
    }

    /// The colour of the sky in a direction (dx, dy, dz normalized).
    pub fn at(&self, env: &Env, dx: f32, dy: f32, dz: f32) -> u32 {
        let mut c = mixc(env.horc, env.zen, sstep(0.0, 0.5, dy));
        if dy < 0.0 {
            c = mulc(env.horc, 0.9);
        }
        let sd = dx * env.sun[0] + dy * env.sun[1] + dz * env.sun[2];
        if env.glow_k > 0.0 {
            let g = ((sd + 0.3) / 1.3).max(0.0);
            let g = g * g * g * g * env.glow_k * (1.0 - sstep(0.0, 0.45, dy));
            c = mixc(c, 0xff8a48, g);
        }
        if env.sun[1] > -0.05 {
            if sd > 0.993 {
                let h = (sd - 0.993) / 0.007;
                c = mixc(c, env.sun_c, h * h * 0.7);
            }
            if sd > 0.9996 {
                c = env.sun_c;
            }
        }
        if env.night > 0.0 {
            let md = dx * env.moon[0] + dy * env.moon[1] + dz * env.moon[2];
            if md > 0.9997 {
                return mixc(c, 0xe8e8f0, env.night);
            }
            if md > 0.997 {
                c = mixc(c, 0x5a6480, (md - 0.997) / 0.0027 * 0.5 * env.night);
            }
        }
        if dy > 0.012 {
            let inv = 1.0 / dy;
            let (u, v) = (dx * inv * 18.0 + env.wind.0, dz * inv * 18.0 + env.wind.1);
            let d = self.cloud(u, v);
            let cov = sstep(0.5, 0.74, d) * sstep(0.012, 0.12, dy);
            if env.night > 0.2 && dy > 0.05 && cov < 0.5 {
                let h = hash((u * 9.0) as i32, (v * 9.0) as i32, 99);
                if h % 1000 < 3 {
                    let b = (0.4 + (h >> 20) as f32 / 4096.0 * 0.6) * env.night * (1.0 - cov * 2.0);
                    c = mixc(c, 0xffffff, b);
                }
            }
            if cov > 0.0 {
                let cc = mulc(env.cloud_c, 1.08 - (d - 0.5) * 0.7);
                c = mixc(c, cc, cov * 0.92);
            }
        }
        c
    }
}

/// Raw access to a frame for strips drawn on several cores at once.
/// Every strip writes only its own pixels (columns for the land and the
/// water, rows for the triangles); the water's mirror reads pixels above
/// the shore line, finished by the land pass before the water starts.
#[derive(Clone, Copy)]
pub struct Fp {
    buf: *mut u32,
    zb: *mut f32,
    kind: *mut u8,
    dep: *mut u8,
    pub w: i32,
    pub h: i32,
}

unsafe impl Send for Fp {}
unsafe impl Sync for Fp {}

impl Fp {
    #[inline]
    fn put(&self, i: usize, c: u32, z: f32, k: u8) {
        unsafe {
            *self.buf.add(i) = c;
            *self.zb.add(i) = z;
            *self.kind.add(i) = k;
        }
    }
    #[inline]
    pub fn buf(&self, i: usize) -> u32 {
        unsafe { *self.buf.add(i) }
    }
    #[inline]
    pub fn set_buf(&self, i: usize, c: u32) {
        unsafe { *self.buf.add(i) = c }
    }
    #[inline]
    pub fn zb(&self, i: usize) -> f32 {
        unsafe { *self.zb.add(i) }
    }
    #[inline]
    pub fn set_zb(&self, i: usize, z: f32) {
        unsafe { *self.zb.add(i) = z }
    }
    #[inline]
    pub fn kind(&self, i: usize) -> u8 {
        unsafe { *self.kind.add(i) }
    }
    #[inline]
    fn dep(&self, i: usize) -> u8 {
        unsafe { *self.dep.add(i) }
    }
    #[inline]
    fn set_dep(&self, i: usize, d: u8) {
        unsafe { *self.dep.add(i) = d }
    }
}

impl Frame {
    pub fn ptr(&mut self) -> Fp {
        Fp { buf: self.buf.as_mut_ptr(), zb: self.zb.as_mut_ptr(), kind: self.kind.as_mut_ptr(), dep: self.dep.as_mut_ptr(), w: self.w, h: self.h }
    }
}

/// The haze colour looking along (dx, dz): warmer toward the sun.
#[inline]
pub fn haze(env: &Env, dx: f32, dz: f32) -> u32 {
    let l = sqrtf(dx * dx + dz * dz).max(1e-4);
    let hs = sqrtf(env.sun[0] * env.sun[0] + env.sun[2] * env.sun[2]).max(1e-4);
    let s = ((dx * env.sun[0] + dz * env.sun[2]) / (l * hs)).max(0.0);
    let s2 = s * s;
    let k = s2 * s2 * (0.25 + 0.5 * env.glow_k) * (1.0 - env.night) * sstep(-0.08, 0.05, env.sun[1]);
    mixc(env.fogc, mixc(env.sun_c, 0xffd8a0, 0.4), k)
}

#[inline]
fn hash3(a: f32, b: f32, c: f32, s: u32) -> u32 {
    hash(a as i32 ^ ((c as i32).wrapping_mul(7919)), b as i32, s)
}

#[inline]
fn is_grass(c: u32) -> bool {
    let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
    g > r + 8 && g > b + 16
}

/// The land and the sky, for screen columns c0..c1.
pub fn terrain(fr: Fp, w: &World, cam: &Cam, env: &Env, sky: &Sky, c0: i32, c1: i32) {
    let (fw, fh) = (fr.w, fr.h);
    let (ex, ey, ez) = (cam.e[0], cam.e[1], cam.e[2]);
    let f = cam.focal;
    let hor = cam.hor;
    let lantern = env.lantern;
    let sun_up = env.sun_k > 0.01;
    // finer steps at full resolution
    let gain = (0.011 * 520.0 / fw as f32).clamp(0.005, 0.011);
    for c in c0..c1.min(fw) {
        let u = (c as f32 + 0.5 - cam.cx) / f;
        let (dx, dz) = (cam.fx + cam.rx * u, cam.fz + cam.rz * u);
        let fogc = haze(env, dx, dz);
        let mut ybuf = fh;
        let mut z = 0.12;
        while ybuf > 0 && z < env.maxd {
            let (wx, wz) = (ex + dx * z, ez + dz * z);
            if wx < 0.0 || wz < 0.0 || wx >= SIZE || wz >= SIZE {
                break;
            }
            let k = World::idx(wx, wz);
            let cl = w.cells[k];
            let flags = cl.flag;
            // near reeds are single stalks with water between them, near
            // meadows are grass blades
            let mut stalk = 0u32;
            let mut blade = 0u32;
            let ht = if flags & F_REED != 0 && z < 45.0 {
                let h = hash((wx * 7.0) as i32, (wz * 7.0) as i32, 23);
                if h % 3 == 0 {
                    stalk = h | 1;
                    cl.top * (0.55 + ((h >> 8) & 255) as f32 * (0.6 / 255.0))
                } else {
                    w.gnd[k]
                }
            } else if z < 16.0 && flags & (F_TREE | F_TRUNK | F_ROCK | F_PATH | F_RIVER | F_BAY | F_REED) == 0 && w.gnd[k] > 0.12 && is_grass(cl.col) {
                let g = w.ctop_at(wx, wz);
                let h = hash((wx * 13.0) as i32, (wz * 13.0) as i32, 29);
                if h % 5 < 3 {
                    blade = h | 1;
                    let fade = ((16.0 - z) / 6.0).min(1.0);
                    g + (0.03 + ((h >> 8) & 255) as f32 * (0.2 / 255.0)) * fade
                } else {
                    g
                }
            } else if z < 70.0 {
                w.ctop_at(wx, wz)
            } else {
                cl.top
            };
            let top = if ht < 0.0 { 0.0 } else { ht };
            let rowf = hor - (top - ey) * f / z;
            if rowf < ybuf as f32 {
                let r0 = if rowf < 0.0 { 0 } else { rowf as i32 };
                if ht < 0.0 {
                    let d = ((-ht) * 16.0).min(255.0) as u8;
                    for r in r0..ybuf {
                        let i = (r * fw + c) as usize;
                        let rr = r as f32 + 0.5 - hor;
                        fr.put(i, 0, if rr > 0.01 { (ey * f / rr).min(z * 1.5) } else { z }, KW);
                        fr.set_dep(i, d);
                    }
                } else {
                    let (nx, nz) = World::unpack(cl.nrm);
                    let ny = sqrtf((1.0 - nx * nx - nz * nz).max(0.0));
                    let diff = (nx * env.sun[0] + ny * env.sun[1] + nz * env.sun[2]).max(0.0);
                    let shade = if !sun_up { 1.0 } else if z < 90.0 { w.sh_at(wx, wz) } else { w.sh[(((wz / SIZE) * SH_N as f32) as usize).min(SH_N - 1) * SH_N + (((wx / SIZE) * SH_N as f32) as usize).min(SH_N - 1)] as f32 * (1.0 / 255.0) };
                    let ao = (cl.ao as f32 * (1.0 / 255.0));
                    let l = env.amb * (0.45 + 0.55 * ao) + env.sun_k * diff * shade;
                    let mut warm = 0.0;
                    if lantern > 0.0 && z < 14.0 {
                        let q = 1.0 - z / 14.0;
                        warm = q * q * lantern;
                    }
                    let mut col = cl.col;
                    if stalk != 0 {
                        col = mixc(0x5a8a30, 0xb8ac60, ((stalk >> 16) & 255) as f32 / 255.0);
                    } else if blade != 0 {
                        col = mixc(mulc(col, 0.85), mixc(col, 0xc8c060, 0.35), ((blade >> 16) & 255) as f32 / 255.0);
                    } else if z < 40.0 && flags & F_TREE == 0 {
                        // smooth colours between cells, and a fine grain
                        let gx = wx / CELL - 0.5;
                        let gz = wz / CELL - 0.5;
                        let (fx, fz) = (gx - libm::floorf(gx), gz - libm::floorf(gz));
                        let i0 = World::idx(wx - CELL * 0.5, wz - CELL * 0.5);
                        let k1 = if i0 % N + 1 < N { i0 + 1 } else { i0 };
                        let k2 = if i0 + N < N * N { i0 + N } else { i0 };
                        let k3 = if k2 % N + 1 < N { k2 + 1 } else { k2 };
                        let a = mixc(w.cells[i0].col, w.cells[k1].col, fx);
                        let b = mixc(w.cells[k2].col, w.cells[k3].col, fx);
                        col = mixc(a, b, fz);
                    }
                    if z < 24.0 && stalk == 0 {
                        let h = hash((wx * 9.0) as i32, (wz * 9.0) as i32, 17);
                        let h2 = hash((wx * 2.3) as i32, (wz * 2.3) as i32, 18);
                        col = mulc(col, 0.88 + (h & 255) as f32 * (0.16 / 255.0) + ((h2 & 255) as f32 - 128.0) * (0.0006));
                    }
                    let fg = fog(env, z);
                    if flags & (F_TREE | F_REED) != 0 || blade != 0 {
                        let g = if blade != 0 { w.ctop_at(wx, wz).min(top - 0.02) } else { w.gnd[k].max(0.0) };
                        let span = (ht - g).max(0.05);
                        let spruce = flags & F_TREE != 0 && col & 0xff00 < 0x5000;
                        let leafy = flags & F_TREE != 0 && z < 60.0;
                        for r in r0..ybuf {
                            let hr = ey + (hor - r as f32 - 0.5) * z / f;
                            let a = ((hr - g) / span).clamp(0.0, 1.0);
                            let mut k2 = if blade != 0 { 0.55 + 0.6 * a } else { 0.5 + 0.5 * a };
                            if spruce && ((hr - g) * 1.3) % 1.0 < 0.22 {
                                k2 *= 0.8;
                            }
                            if leafy {
                                // clumps of leaves and needles, dark gaps
                                let n1 = hash3(wx * 2.2, hr * 2.2, wz * 2.2, 31) & 255;
                                let n2 = hash3(wx * 6.0, hr * 6.0, wz * 6.0, 32) & 255;
                                k2 *= 0.7 + n1 as f32 * (0.4 / 255.0) + n2 as f32 * (0.18 / 255.0);
                            }
                            let ll = env.amb * (0.45 + 0.55 * ao) * k2 + env.sun_k * diff * shade * (0.35 + 0.65 * k2);
                            let cc = if stalk & 6 == 0 && stalk != 0 && hr > ht - 0.2 { 0x4a2e1a } else { col };
                            let mut p = lit(cc, ll * env.tint[0] + warm, ll * env.tint[1] + warm * 0.75, ll * env.tint[2] + warm * 0.45);
                            p = mixc(p, fogc, fg);
                            fr.put((r * fw + c) as usize, p, z, KT);
                        }
                    } else {
                        let mut p = lit(col, l * env.tint[0] + warm, l * env.tint[1] + warm * 0.75, l * env.tint[2] + warm * 0.45);
                        p = mixc(p, fogc, fg);
                        for r in r0..ybuf {
                            fr.put((r * fw + c) as usize, p, z, KT);
                        }
                    }
                }
                ybuf = r0;
            }
            z += 0.02 + z * gain;
        }
        // the sky above
        let hl2 = 1.0 + u * u;
        for r in 0..ybuf {
            let v = (hor - r as f32 - 0.5) / f;
            let len = 1.0 / sqrtf(hl2 + v * v);
            fr.put((r * fw + c) as usize, sky.at(env, dx * len, v * len, dz * len), 1e9, KS);
        }
    }
}

/// A placement: world = p + m * local.
pub struct Xf {
    pub p: [f32; 3],
    pub m: [[f32; 3]; 3],
    pub s: f32,
}

impl Xf {
    /// Turned by yaw (about y), then pitched nose up (about the model's
    /// z) and rolled (about its x), scaled by s.
    pub fn new(p: [f32; 3], yaw: f32, pitch: f32, roll: f32, s: f32) -> Xf {
        let (cy, sy) = (cosf(yaw), sinf(yaw));
        let (cp, sp) = (cosf(pitch), sinf(pitch));
        let (cr, sr) = (cosf(roll), sinf(roll));
        let col = |x: f32, y: f32, z: f32| -> [f32; 3] {
            let (y1, z1) = (y * cr - z * sr, y * sr + z * cr);
            let (x2, y2) = (x * cp - y1 * sp, x * sp + y1 * cp);
            [(x2 * cy - z1 * sy) * s, y2 * s, (x2 * sy + z1 * cy) * s]
        };
        Xf { p, m: [col(1.0, 0.0, 0.0), col(0.0, 1.0, 0.0), col(0.0, 0.0, 1.0)], s }
    }

    #[inline]
    pub fn apply(&self, v: [f32; 3]) -> [f32; 3] {
        let m = &self.m;
        [
            self.p[0] + m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
            self.p[1] + m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
            self.p[2] + m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
        ]
    }

    fn dir(&self, v: [f32; 3]) -> [f32; 3] {
        let m = &self.m;
        norm([
            m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
            m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
            m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
        ])
    }
}

#[derive(Clone, Copy)]
struct V {
    x: f32,
    y: f32,
    z: f32,
    c: [f32; 3],
}

fn unpack_c(c: u32) -> [f32; 3] {
    [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32]
}

/// Something to draw with triangles.
pub struct Item<'a> {
    pub m: &'a Mesh,
    pub xf: Xf,
    pub hide_under: bool,
}

/// Draw meshes into screen rows y0..y1. `hide_under` hides what is below
/// the water surface (a boat's hull). `w` gives the trees' shadows.
pub fn mesh(fr: Fp, cam: &Cam, env: &Env, w: Option<&World>, it: &Item, y0: i32, y1: i32) {
    let (m, xf, hide_under) = (it.m, &it.xf, it.hide_under);
    let cc = cam.to_cam(xf.p);
    let rad = m.rad * xf.s;
    if cc[2] + rad < 0.05 || cc[2] - rad > env.maxd {
        return;
    }
    let k = cam.cx / cam.focal * 1.15;
    if cc[0].abs() - rad > (cc[2] + rad) * k {
        return;
    }
    // the band test: the bounding sphere's rows
    if cc[2] > rad + 0.1 {
        let sy = cam.hor - cc[1] / cc[2] * cam.focal;
        let sr = rad / (cc[2] - rad) * cam.focal + 2.0;
        if sy + sr < y0 as f32 || sy - sr > y1 as f32 {
            return;
        }
    }
    let light_dir = if env.fixed_light { norm([cam.rx * -0.4 - cam.fx * 0.6, 0.7, cam.rz * -0.4 - cam.fz * 0.6]) } else { env.sun };
    let shade = match w {
        Some(w) if !env.fixed_light && env.sun_k > 0.01 => w.sh_at(xf.p[0], xf.p[2]),
        _ => 1.0,
    };
    let fogc = haze(env, cc[0] * cam.rx + cc[2] * cam.fx, cc[0] * cam.rz + cc[2] * cam.fz);
    for t in m.t.iter() {
        let wv = [xf.apply(t.p[0]), xf.apply(t.p[1]), xf.apply(t.p[2])];
        let mut n = xf.dir(t.n);
        let to_eye = [cam.e[0] - wv[0][0], cam.e[1] - wv[0][1], cam.e[2] - wv[0][2]];
        if n[0] * to_eye[0] + n[1] * to_eye[1] + n[2] * to_eye[2] < 0.0 {
            n = [-n[0], -n[1], -n[2]];
        }
        let diff = (n[0] * light_dir[0] + n[1] * light_dir[1] + n[2] * light_dir[2]).max(0.0);
        let (l, tint) = if env.fixed_light { (0.55 + 0.6 * diff, [1.0, 1.0, 1.0]) } else { (env.amb * (0.8 + 0.25 * n[1].max(0.0)) + env.sun_k * diff * shade, env.tint) };
        // a little sky light from above and a warm bounce from the sun side
        let mut vs = [V { x: 0.0, y: 0.0, z: 0.0, c: [0.0; 3] }; 3];
        for i in 0..3 {
            let p = cam.to_cam(wv[i]);
            let base = match t.k {
                K_GLOW => t.c[i],
                K_WINDOW => {
                    if env.night > 0.3 {
                        mixc(lit(t.c[i], l * tint[0], l * tint[1], l * tint[2]), 0xffc860, env.night)
                    } else {
                        lit(t.c[i], l * tint[0], l * tint[1], l * tint[2])
                    }
                }
                _ => {
                    let mut warm = 0.0;
                    if env.lantern > 0.0 && p[2] < 12.0 {
                        let q = 1.0 - p[2] / 12.0;
                        warm = q * q * env.lantern;
                    }
                    lit(t.c[i], l * tint[0] + warm, l * tint[1] + warm * 0.75, l * tint[2] + warm * 0.45)
                }
            };
            let fc = if env.fixed_light { base } else { mixc(base, fogc, fog(env, p[2])) };
            vs[i] = V { x: p[0], y: p[1], z: p[2], c: unpack_c(fc) };
        }
        clip_draw(fr, cam, &vs, hide_under, y0, y1);
    }
}

fn clip_draw(fr: Fp, cam: &Cam, v: &[V; 3], hide_under: bool, y0: i32, y1: i32) {
    const NEAR: f32 = 0.06;
    let inside = [v[0].z >= NEAR, v[1].z >= NEAR, v[2].z >= NEAR];
    let n_in = inside.iter().filter(|b| **b).count();
    if n_in == 0 {
        return;
    }
    let lerp = |a: &V, b: &V| -> V {
        let t = (NEAR - a.z) / (b.z - a.z);
        V {
            x: a.x + (b.x - a.x) * t,
            y: a.y + (b.y - a.y) * t,
            z: NEAR,
            c: [a.c[0] + (b.c[0] - a.c[0]) * t, a.c[1] + (b.c[1] - a.c[1]) * t, a.c[2] + (b.c[2] - a.c[2]) * t],
        }
    };
    let mut poly: [V; 4] = [v[0]; 4];
    let mut np = 0;
    for i in 0..3 {
        let (a, b) = (&v[i], &v[(i + 1) % 3]);
        let (ia, ib) = (a.z >= NEAR, b.z >= NEAR);
        if ia {
            poly[np] = *a;
            np += 1;
        }
        if ia != ib {
            poly[np] = lerp(a, b);
            np += 1;
        }
    }
    let water_y = -cam.e[1];
    for i in 1..np.saturating_sub(1) {
        raster(fr, cam, &poly[0], &poly[i], &poly[i + 1], hide_under, water_y, y0, y1);
    }
}

#[allow(clippy::too_many_arguments)]
fn raster(fr: Fp, cam: &Cam, a: &V, b: &V, c: &V, hide_under: bool, water_y: f32, by0: i32, by1: i32) {
    let f = cam.focal;
    let sp = |v: &V| -> (f32, f32, f32) { (cam.cx + v.x / v.z * f, cam.hor - v.y / v.z * f, 1.0 / v.z) };
    let (ax, ay, aiz) = sp(a);
    let (bx, by, biz) = sp(b);
    let (cx, cy, ciz) = sp(c);
    let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
    if area.abs() < 1e-4 {
        return;
    }
    let inv = 1.0 / area;
    let x0 = (libm::floorf(ax.min(bx).min(cx)) as i32).max(0);
    let x1 = (libm::ceilf(ax.max(bx).max(cx)) as i32).min(fr.w - 1);
    let y0 = (libm::floorf(ay.min(by).min(cy)) as i32).max(0).max(by0);
    let y1 = (libm::ceilf(ay.max(by).max(cy)) as i32).min(fr.h - 1).min(by1 - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    let wy = |iz: f32| cam.hor - water_y * iz * f;
    for py in y0..=y1 {
        let fy = py as f32 + 0.5;
        let fx0 = x0 as f32 + 0.5;
        let mut w0 = ((cx - bx) * (fy - by) - (cy - by) * (fx0 - bx)) * inv;
        let mut w1 = ((ax - cx) * (fy - cy) - (ay - cy) * (fx0 - cx)) * inv;
        let d0 = -(cy - by) * inv;
        let d1 = -(ay - cy) * inv;
        let row = (py * fr.w) as usize;
        for px in x0..=x1 {
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let iz = w0 * aiz + w1 * biz + w2 * ciz;
                let z = 1.0 / iz;
                let i = row + px as usize;
                if z < fr.zb(i) && !(hide_under && fy > wy(iz)) {
                    let r = w0 * a.c[0] + w1 * b.c[0] + w2 * c.c[0];
                    let g = w0 * a.c[1] + w1 * b.c[1] + w2 * c.c[1];
                    let bl = w0 * a.c[2] + w1 * b.c[2] + w2 * c.c[2];
                    fr.put(i, ((r as u32).min(255) << 16) | ((g as u32).min(255) << 8) | (bl as u32).min(255), z, KO);
                }
            }
            w0 += d0;
            w1 += d1;
        }
    }
}

/// A round blob (a bobber, a splash drop); `float` hides its part under
/// the water; two colours: top and bottom half.
pub fn ball(fr: Fp, cam: &Cam, p: [f32; 3], rad: f32, top: u32, bot: u32, float: bool) -> Option<(f32, f32)> {
    let (sx, sy, z) = cam.proj(p)?;
    let r = (rad * cam.focal / z).max(0.7);
    let wl = cam.hor + cam.e[1] * cam.focal / z;
    let (x0, x1) = (((sx - r) as i32).max(0), ((sx + r) as i32 + 1).min(fr.w - 1));
    let (y0, y1) = (((sy - r) as i32).max(0), ((sy + r) as i32 + 1).min(fr.h - 1));
    for y in y0..=y1 {
        let fy = y as f32 + 0.5;
        if float && fy > wl {
            continue;
        }
        for x in x0..=x1 {
            let fx = x as f32 + 0.5;
            let (ddx, ddy) = (fx - sx, fy - sy);
            if ddx * ddx + ddy * ddy > r * r {
                continue;
            }
            let i = (y * fr.w + x) as usize;
            if z < fr.zb(i) {
                // a highlight up and left
                let hl = ((-ddx - ddy) / (r * 1.4)).max(0.0);
                let base = if fy < sy { top } else { bot };
                fr.put(i, mixc(base, 0xffffff, hl * hl * 0.6), z, KO);
            }
        }
    }
    Some((sx, sy))
}

pub struct Ring {
    pub x: f32,
    pub z: f32,
    pub r: f32,
    pub a: f32,
    pub v: f32,
}

/// The water for screen columns c0..c1: reflections, waves, sun
/// glints, the bottom with its light patterns, lilies, rings.
#[allow(clippy::too_many_arguments)]
pub fn water(fr: Fp, w: &World, cam: &Cam, env: &Env, sky: &Sky, rings: &[Ring], sin: &[f32], c0: i32, c1: i32) {
    let (fw, fh) = (fr.w, fr.h);
    let (ex, ey, ez) = (cam.e[0], cam.e[1], cam.e[2]);
    let f = cam.focal;
    let hor = cam.hor;
    let t = env.t;
    let st = |x: f32| sin[((x * 162.974_6) as i32 & 1023) as usize];
    let foam = mixc(env.horc, 0xffffff, 0.6);
    let sun_up = env.sun[1] > -0.03 && env.sun_k > 0.01;
    let glint_c = mixc(env.sun_c, 0xffffff, 0.3);
    let moon_on = env.night > 0.4;
    let pscale = fw as f32 / 520.0;
    for c in c0..c1.min(fw) {
        let u = (c as f32 + 0.5 - cam.cx) / f;
        let (dx, dz) = (cam.fx + cam.rx * u, cam.fz + cam.rz * u);
        let fogc = haze(env, dx, dz);
        let hl2 = 1.0 + u * u;
        let mut axis = -1i32;
        for r in 0..fh {
            let i = (r * fw + c) as usize;
            if fr.kind(i) != KW {
                axis = -1;
                continue;
            }
            if axis < 0 {
                axis = r;
            }
            let rr = r as f32 + 0.5 - hor;
            let zr = if rr > 0.01 { (ey * f / rr).min(env.maxd) } else { env.maxd };
            let (wx, wz) = (ex + dx * zr, ez + dz * zr);
            let amp = env.wave / (1.0 + zr * 0.03);
            let s1 = st(wx * 1.1 + t * 1.6 + st(wz * 0.37) * 1.4) + 0.5 * st(wx * 2.9 - wz * 1.7 + t * 2.7);
            let s2 = st(wz * 1.4 - t * 1.3 + st(wx * 0.29) * 1.6) + 0.5 * st(wz * 3.3 + wx * 1.3 - t * 2.2);
            // fine ripples near the eye
            let (s3, s4) = if zr < 30.0 { (0.35 * st(wx * 7.3 + wz * 2.1 + t * 3.9), 0.35 * st(wz * 6.7 - wx * 2.6 - t * 3.4)) } else { (0.0, 0.0) };
            let (nx, nz) = ((s1 + s3) * amp, (s2 + s4) * amp);
            let off_r = (nz * f * 0.9) as i32;
            let off_c = (nx * f * 0.5) as i32;
            let sr = (2 * axis - 1 - r + off_r).min(axis - 1);
            let sc = (c + off_c).clamp(0, fw - 1);
            let sky_dir = |row: i32| {
                let v = (hor - row as f32 - 0.5) / f;
                let len = 1.0 / sqrtf(hl2 + v * v);
                sky.at(env, dx * len, v * len, dz * len)
            };
            let refl = if sr >= 0 {
                let j = (sr * fw + sc) as usize;
                if fr.kind(j) != KS && fr.zb(j) < zr * 0.45 {
                    // what stands above the shore line here is in front
                    // of this water (a dock, the boat): mirror the far view
                    let hr = (2.0 * hor - r as f32) as i32 + off_r;
                    if hr >= 0 && hr < axis {
                        let j2 = (hr * fw + sc) as usize;
                        if fr.kind(j2) == KS || fr.zb(j2) >= zr * 0.45 {
                            fr.buf(j2)
                        } else {
                            sky_dir(sr)
                        }
                    } else {
                        sky_dir(sr)
                    }
                } else {
                    fr.buf(j)
                }
            } else {
                sky_dir(sr)
            };
            let depth = fr.dep(i) as f32 * (1.0 / 16.0);
            let mut base = mixc(env.bottom, env.deep, depth / (depth + 1.6));
            if depth < 1.6 && zr < 35.0 && sun_up {
                // light patterns on a shallow bottom
                let ca = st(wx * 2.3 + st(wz * 1.7 + t * 0.9) * 1.2 + t * 0.7);
                let cb = st(wz * 2.6 + st(wx * 1.5 - t * 0.8) * 1.2 - t * 0.6);
                let cst = (1.0 - (ca + cb).abs()).max(0.0);
                let cst = cst * cst * cst * (1.0 - depth / 1.6) * (1.0 - zr / 35.0) * env.sun_k;
                base = mixc(base, 0xf0f0c8, cst * 0.45);
            }
            if sun_up && zr < 120.0 {
                let sh = w.sh_at(wx, wz);
                base = mulc(base, 0.65 + 0.35 * sh);
            }
            let s = rr / f;
            let cs = s / sqrtf(1.0 + s * s);
            let q = 1.0 - cs;
            let fres = (0.12 + 0.88 * q * q * q + nz * 3.0).clamp(0.05, 0.97);
            let mut col = mixc(base, refl, fres);
            // the sun (or moon) glittering on the waves
            if sun_up || moon_on {
                let ld = if sun_up { env.sun } else { env.moon };
                if ld[1] > 0.0 {
                    let gx = (s1 + s3 * 1.6) * 0.09;
                    let gz = (s2 + s4 * 1.6) * 0.09;
                    let il = 1.0 / sqrtf(gx * gx + 1.0 + gz * gz);
                    let n = [gx * il, il, gz * il];
                    let vl = 1.0 / sqrtf(hl2 + s * s);
                    let v = [dx * vl, -s * vl, dz * vl];
                    let dn = v[0] * n[0] + v[1] * n[1] + v[2] * n[2];
                    let rf = [v[0] - 2.0 * dn * n[0], v[1] - 2.0 * dn * n[1], v[2] - 2.0 * dn * n[2]];
                    let sd = (rf[0] * ld[0] + rf[1] * ld[1] + rf[2] * ld[2]).max(0.0);
                    let mut p = sd * sd;
                    p *= p;
                    p *= p;
                    p *= p;
                    p *= p;
                    p *= p; // ^64
                    let p = p * p; // ^128
                    if p > 0.02 {
                        let k = if sun_up { (p * 1.6 * env.sun_k).min(1.0) * sh_gl(w, wx, wz) } else { (p * 0.8 * env.night).min(0.7) };
                        col = mixc(col, if sun_up { glint_c } else { 0xd8e0f0 }, k);
                    }
                }
            }
            if depth < 0.18 {
                col = mixc(col, foam, (0.18 - depth) * 2.0 * (0.6 + 0.4 * s1.abs()));
            }
            if zr < 90.0 {
                let k = World::idx(wx, wz);
                if w.flag[k] & F_LILY != 0 {
                    let (gx, gz) = (wx / CELL, wz / CELL);
                    let (fx, fz) = (gx - libm::floorf(gx) - 0.5, gz - libm::floorf(gz) - 0.5);
                    let h = hash(gx as i32, gz as i32, 81);
                    let rad = 0.28 + (h & 15) as f32 * 0.01;
                    let d2 = fx * fx + fz * fz;
                    if d2 < rad * rad && !(fx > 0.0 && fz.abs() < 0.04) {
                        let l = env.amb + env.sun_k * 0.9;
                        let leaf = mixc(0x2e6a22, 0x5a9a3a, (d2 / (rad * rad)) * 0.6 + ((h >> 8) & 255) as f32 / 700.0);
                        col = lit(if h % 7 == 0 && d2 < 0.006 { if h % 2 == 0 { 0xf8f0f0 } else { 0xf0a0c0 } } else { leaf }, l * env.tint[0], l * env.tint[1], l * env.tint[2]);
                    }
                }
            }
            for g in rings.iter() {
                let (ddx, ddz) = (wx - g.x, wz - g.z);
                let d = sqrtf(ddx * ddx + ddz * ddz);
                let wdt = 0.04 + g.r * 0.03 + zr * 0.004 / pscale;
                if (d - g.r).abs() < wdt {
                    col = mixc(col, foam, g.a * 0.55);
                }
            }
            fr.set_buf(i, mixc(col, fogc, fog(env, zr)));
        }
    }
}

#[inline]
fn sh_gl(w: &World, x: f32, z: f32) -> f32 {
    w.sh_at(x, z)
}

/// The last touch, for output rows y0..y1 of a canvas `cw` x `ch`: scale
/// the frame up (bilinear), add the sun's glare, grade the colours a
/// little, darken the corners.
pub struct Post {
    /// the sun on the frame (frame pixels) and how strong its glare is
    pub sun: Option<(f32, f32, f32)>,
    pub sun_c: u32,
    pub sat: f32,
    pub vignette: f32,
}

#[allow(clippy::too_many_arguments)]
pub fn compose(fr: &Frame, out: *mut u32, cw: i32, ch: i32, p: &Post, y0: i32, y1: i32) {
    let (vw, vh) = (fr.w, fr.h);
    let src = &fr.buf;
    let same = vw == cw && vh == ch;
    // 16.16 fixed point steps
    let sx = ((vw as i64) << 16) / cw as i64;
    let sy = ((vh as i64) << 16) / ch as i64;
    let (sr, sg, sb) = (((p.sun_c >> 16) & 255) as f32, ((p.sun_c >> 8) & 255) as f32, (p.sun_c & 255) as f32);
    let (gx, gy, gk) = p.sun.map(|s| (s.0 * cw as f32 / vw as f32, s.1 * ch as f32 / vh as f32, s.2)).unwrap_or((0.0, 0.0, 0.0));
    let gr = cw as f32 * 0.09;
    let grad = 1.0 / (gr * gr);
    // the glare reaches about this far (where it falls under 1/256)
    let reach = if gk > 0.0 { gr * libm::sqrtf((gk * 0.25 * 256.0 / 0.15).max(1.0)) } else { 0.0 };
    let (hw, hh) = (cw as f32 * 0.5, ch as f32 * 0.5);
    let sat = (p.sat * 256.0) as i32;
    // vignette factors (x/256) per column for this canvas
    let mut vx = [0u16; 4096];
    let cwn = (cw as usize).min(4096);
    for (x, v) in vx.iter_mut().enumerate().take(cwn) {
        let d = (x as f32 - hw) / hw;
        *v = ((1.0 - p.vignette * d * d * 0.45) * 256.0) as u16;
    }
    for y in y0..y1.min(ch) {
        let fy0 = ((y as i64 * sy) + (sy >> 1) - 32768).max(0);
        let (iy, ty) = (((fy0 >> 16) as i32).min(vh - 1), ((fy0 & 0xffff) >> 8) as u32);
        let iy2 = (iy + 1).min(vh - 1);
        let r0 = (iy * vw) as usize;
        let r1 = (iy2 * vw) as usize;
        let dyv = (y as f32 - hh) / hh;
        let vy = ((1.0 - p.vignette * dyv * dyv * 0.7) * 256.0) as i32;
        let gdy = y as f32 - gy;
        let row = unsafe { core::slice::from_raw_parts_mut(out.add((y * cw) as usize), cw as usize) };
        let glare_row = gk > 0.0 && gdy.abs() < reach;
        let mut fx0 = (sx >> 1) - 32768;
        for x in 0..cwn {
            let c = if same {
                src[r0 + x]
            } else {
                let f = fx0.max(0);
                let (ix, tx) = (((f >> 16) as i32).min(vw - 1), ((f & 0xffff) >> 8) as u32);
                let ix2 = (ix + 1).min(vw - 1) as usize;
                let ix = ix as usize;
                let a = mix8(src[r0 + ix], src[r0 + ix2], tx);
                let b = mix8(src[r1 + ix], src[r1 + ix2], tx);
                mix8(a, b, ty)
            };
            fx0 += sx;
            let mut r = ((c >> 16) & 255) as i32;
            let mut g = ((c >> 8) & 255) as i32;
            let mut b = (c & 255) as i32;
            // a bit more colour
            let l = (r * 77 + g * 141 + b * 38) >> 8;
            r = l + (((r - l) * sat) >> 8);
            g = l + (((g - l) * sat) >> 8);
            b = l + (((b - l) * sat) >> 8);
            if glare_row {
                let gdx = x as f32 - gx;
                if gdx.abs() < reach {
                    let d2 = (gdx * gdx + gdy * gdy) * grad;
                    let k = gk / (1.0 + d2 * 3.0) + gk * 0.25 / (1.0 + d2 * 0.15);
                    r += (sr * k) as i32;
                    g += (sg * k) as i32;
                    b += (sb * k) as i32;
                }
            }
            let v = (vy * vx[x] as i32) >> 8;
            row[x] = (((r * v) >> 8).clamp(0, 255) as u32) << 16 | (((g * v) >> 8).clamp(0, 255) as u32) << 8 | ((b * v) >> 8).clamp(0, 255) as u32;
        }
    }
}

#[inline]
fn mix8(a: u32, b: u32, t: u32) -> u32 {
    let it = 256 - t;
    let rb = ((a & 0xff00ff) * it + (b & 0xff00ff) * t) >> 8 & 0xff00ff;
    let g = ((a & 0x00ff00) * it + (b & 0x00ff00) * t) >> 8 & 0x00ff00;
    rb | g
}
