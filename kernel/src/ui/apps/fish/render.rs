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

/// The land and the sky.
pub fn terrain(fr: &mut Frame, w: &World, cam: &Cam, env: &Env, sky: &Sky) {
    let (fw, fh) = (fr.w, fr.h);
    let (ex, ey, ez) = (cam.e[0], cam.e[1], cam.e[2]);
    let f = cam.focal;
    let hor = cam.hor;
    let lantern = env.lantern;
    for c in 0..fw {
        let u = (c as f32 + 0.5 - cam.cx) / f;
        let (dx, dz) = (cam.fx + cam.rx * u, cam.fz + cam.rz * u);
        let mut ybuf = fh;
        let mut z = 0.12;
        while ybuf > 0 && z < env.maxd {
            let (wx, wz) = (ex + dx * z, ez + dz * z);
            if wx < 0.0 || wz < 0.0 || wx >= SIZE || wz >= SIZE {
                break;
            }
            let k = World::idx(wx, wz);
            // near reeds are single stalks with water between them
            let mut stalk = 0u32;
            let ht = if w.flag[k] & F_REED != 0 && z < 45.0 {
                let h = hash((wx * 7.0) as i32, (wz * 7.0) as i32, 23);
                if h % 3 == 0 {
                    stalk = h | 1;
                    w.top[k] * (0.55 + ((h >> 8) & 255) as f32 * (0.6 / 255.0))
                } else {
                    w.gnd[k]
                }
            } else if z < 70.0 {
                w.top_at(wx, wz)
            } else {
                w.top[k]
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
                        fr.kind[i] = KW;
                        fr.dep[i] = d;
                        fr.zb[i] = if rr > 0.01 { (ey * f / rr).min(z * 1.5) } else { z };
                    }
                } else {
                    let (nx, nz) = World::unpack(w.nrm[k]);
                    let ny = sqrtf((1.0 - nx * nx - nz * nz).max(0.0));
                    let diff = (nx * env.sun[0] + ny * env.sun[1] + nz * env.sun[2]).max(0.0);
                    let l = env.amb + env.sun_k * diff;
                    let mut warm = 0.0;
                    if lantern > 0.0 && z < 14.0 {
                        let q = 1.0 - z / 14.0;
                        warm = q * q * lantern;
                    }
                    let mut col = w.col[k];
                    if stalk != 0 {
                        col = mixc(0x5a8a30, 0xb8ac60, ((stalk >> 16) & 255) as f32 / 255.0);
                    }
                    if z < 16.0 {
                        let h = hash((wx * 5.0) as i32, (wz * 5.0) as i32, 17);
                        col = mulc(col, 0.9 + (h & 255) as f32 * (0.2 / 255.0));
                    }
                    let fg = fog(env, z);
                    let flags = w.flag[k];
                    if flags & (F_TREE | F_REED) != 0 {
                        let g = w.gnd[k].max(0.0);
                        let span = (ht - g).max(0.1);
                        let spruce = flags & F_TREE != 0 && col & 0xff00 < 0x5000;
                        for r in r0..ybuf {
                            let hr = ey + (hor - r as f32 - 0.5) * z / f;
                            let a = ((hr - g) / span).clamp(0.0, 1.0);
                            let mut k2 = 0.5 + 0.5 * a;
                            if spruce && ((hr - g) * 1.3) % 1.0 < 0.22 {
                                k2 *= 0.8;
                            }
                            let ll = l * k2;
                            let cc = if stalk & 6 == 0 && hr > ht - 0.2 { 0x4a2e1a } else { col };
                            let mut p = lit(cc, ll * env.tint[0] + warm, ll * env.tint[1] + warm * 0.75, ll * env.tint[2] + warm * 0.45);
                            p = mixc(p, env.fogc, fg);
                            let i = (r * fw + c) as usize;
                            fr.buf[i] = p;
                            fr.kind[i] = KT;
                            fr.zb[i] = z;
                        }
                    } else {
                        let mut p = lit(col, l * env.tint[0] + warm, l * env.tint[1] + warm * 0.75, l * env.tint[2] + warm * 0.45);
                        p = mixc(p, env.fogc, fg);
                        for r in r0..ybuf {
                            let i = (r * fw + c) as usize;
                            fr.buf[i] = p;
                            fr.kind[i] = KT;
                            fr.zb[i] = z;
                        }
                    }
                }
                ybuf = r0;
            }
            z += 0.03 + z * 0.011;
        }
        // the sky above
        let hl2 = 1.0 + u * u;
        for r in 0..ybuf {
            let v = (hor - r as f32 - 0.5) / f;
            let len = 1.0 / sqrtf(hl2 + v * v);
            let i = (r * fw + c) as usize;
            fr.buf[i] = sky.at(env, dx * len, v * len, dz * len);
            fr.kind[i] = KS;
            fr.zb[i] = 1e9;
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
        // R = Yaw * Pitch * Roll, as columns acting on (x, y, z)
        // Roll about x: (x, y cr - z sr, y sr + z cr)
        // Pitch about z: (x cp - y sp, x sp + y cp, z)
        // Yaw: (x cy - z sy, y, x sy + z cy)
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

/// Draw a mesh. `hide_under` hides what is below the water surface (a
/// boat's hull).
pub fn mesh(fr: &mut Frame, cam: &Cam, env: &Env, m: &Mesh, xf: &Xf, hide_under: bool) {
    let cc = cam.to_cam(xf.p);
    let rad = m.rad * xf.s;
    if cc[2] + rad < 0.05 || cc[2] - rad > env.maxd {
        return;
    }
    let k = cam.cx / cam.focal * 1.15;
    if cc[0].abs() - rad > (cc[2] + rad) * k {
        return;
    }
    let light_dir = if env.fixed_light { norm([cam.rx * -0.4 - cam.fx * 0.6, 0.7, cam.rz * -0.4 - cam.fz * 0.6]) } else { env.sun };
    for t in m.t.iter() {
        let w = [xf.apply(t.p[0]), xf.apply(t.p[1]), xf.apply(t.p[2])];
        let mut n = xf.dir(t.n);
        let to_eye = [cam.e[0] - w[0][0], cam.e[1] - w[0][1], cam.e[2] - w[0][2]];
        if n[0] * to_eye[0] + n[1] * to_eye[1] + n[2] * to_eye[2] < 0.0 {
            n = [-n[0], -n[1], -n[2]];
        }
        let diff = (n[0] * light_dir[0] + n[1] * light_dir[1] + n[2] * light_dir[2]).max(0.0);
        let (l, tint) = if env.fixed_light { (0.55 + 0.6 * diff, [1.0, 1.0, 1.0]) } else { (env.amb + env.sun_k * diff + 0.08 * n[1].max(0.0), env.tint) };
        let mut vs = [V { x: 0.0, y: 0.0, z: 0.0, c: [0.0; 3] }; 3];
        for i in 0..3 {
            let p = cam.to_cam(w[i]);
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
            let fc = if env.fixed_light { base } else { mixc(base, env.fogc, fog(env, p[2])) };
            vs[i] = V { x: p[0], y: p[1], z: p[2], c: unpack_c(fc) };
        }
        clip_draw(fr, cam, &vs, hide_under);
    }
}

fn clip_draw(fr: &mut Frame, cam: &Cam, v: &[V; 3], hide_under: bool) {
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
        raster(fr, cam, &poly[0], &poly[i], &poly[i + 1], hide_under, water_y);
    }
}

fn raster(fr: &mut Frame, cam: &Cam, a: &V, b: &V, c: &V, hide_under: bool, water_y: f32) {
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
    let y0 = (libm::floorf(ay.min(by).min(cy)) as i32).max(0);
    let y1 = (libm::ceilf(ay.max(by).max(cy)) as i32).min(fr.h - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    // y of the water at a given depth (for hulls)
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
                if z < fr.zb[i] && !(hide_under && fy > wy(iz)) {
                    let r = w0 * a.c[0] + w1 * b.c[0] + w2 * c.c[0];
                    let g = w0 * a.c[1] + w1 * b.c[1] + w2 * c.c[1];
                    let bl = w0 * a.c[2] + w1 * b.c[2] + w2 * c.c[2];
                    fr.buf[i] = ((r as u32).min(255) << 16) | ((g as u32).min(255) << 8) | (bl as u32).min(255);
                    fr.zb[i] = z;
                    fr.kind[i] = KO;
                }
            }
            w0 += d0;
            w1 += d1;
        }
    }
}

/// A round blob (a bobber, a splash drop); `float` hides its part under
/// the water; two colours: top and bottom half.
pub fn ball(fr: &mut Frame, cam: &Cam, p: [f32; 3], rad: f32, top: u32, bot: u32, float: bool) -> Option<(f32, f32)> {
    let (sx, sy, z) = cam.proj(p)?;
    let r = (rad * cam.focal / z).max(0.7);
    let wl = cam.hor + cam.e[1] * cam.focal / z;
    let (x0, x1) = (((sx - r) as i32).max(0), ((sx + r) as i32 + 1).min(fr.w - 1));
    let (y0, y1) = (((sy - r) as i32).max(0), ((sy + r) as i32 + 1).min(fr.h - 1));
    for y in y0..=y1 {
        let fy = y as f32 + 0.5;
        if float && fy > wl {
            break;
        }
        for x in x0..=x1 {
            let fx = x as f32 + 0.5;
            let (ddx, ddy) = (fx - sx, fy - sy);
            if ddx * ddx + ddy * ddy > r * r {
                continue;
            }
            let i = (y * fr.w + x) as usize;
            if z < fr.zb[i] {
                fr.buf[i] = if fy < sy { top } else { bot };
                fr.zb[i] = z;
                fr.kind[i] = KO;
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

/// The water: reflections, waves, the bottom, lilies, rings.
pub fn water(fr: &mut Frame, w: &World, cam: &Cam, env: &Env, sky: &Sky, rings: &[Ring], sin: &[f32]) {
    let (fw, fh) = (fr.w, fr.h);
    let (ex, ey, ez) = (cam.e[0], cam.e[1], cam.e[2]);
    let f = cam.focal;
    let hor = cam.hor;
    let t = env.t;
    let st = |x: f32| sin[((x * 162.974_6) as i32 & 1023) as usize];
    let foam = mixc(env.horc, 0xffffff, 0.6);
    for c in 0..fw {
        let u = (c as f32 + 0.5 - cam.cx) / f;
        let (dx, dz) = (cam.fx + cam.rx * u, cam.fz + cam.rz * u);
        let hl2 = 1.0 + u * u;
        let mut axis = -1i32;
        for r in 0..fh {
            let i = (r * fw + c) as usize;
            if fr.kind[i] != KW {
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
            let (nx, nz) = (s1 * amp, s2 * amp);
            let off_r = (nz * f * 0.9) as i32;
            let off_c = (nx * f * 0.5) as i32;
            let sr = (2 * axis - 1 - r + off_r).min(axis - 1);
            let sc = (c + off_c).clamp(0, fw - 1);
            let refl = if sr >= 0 {
                let j = (sr * fw + sc) as usize;
                fr.buf[j]
            } else {
                let v = (hor - sr as f32 - 0.5) / f;
                let len = 1.0 / sqrtf(hl2 + v * v);
                sky.at(env, dx * len, v * len, dz * len)
            };
            let depth = fr.dep[i] as f32 * (1.0 / 16.0);
            let base = mixc(env.bottom, env.deep, depth / (depth + 1.6));
            let s = rr / f;
            let cs = s / sqrtf(1.0 + s * s);
            let q = 1.0 - cs;
            let fres = (0.12 + 0.88 * q * q * q + nz * 3.0).clamp(0.05, 0.97);
            let mut col = mixc(base, refl, fres);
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
                        col = lit(if h % 7 == 0 && d2 < 0.006 { if h % 2 == 0 { 0xf8f0f0 } else { 0xf0a0c0 } } else { 0x3a7a2a }, l * env.tint[0], l * env.tint[1], l * env.tint[2]);
                    }
                }
            }
            for g in rings.iter() {
                let (ddx, ddz) = (wx - g.x, wz - g.z);
                let d = sqrtf(ddx * ddx + ddz * ddz);
                let wdt = 0.05 + g.r * 0.03 + zr * 0.004;
                if (d - g.r).abs() < wdt {
                    col = mixc(col, foam, g.a * 0.55);
                }
            }
            fr.buf[i] = mixc(col, env.fogc, fog(env, zr));
        }
    }
}
