//! Alexi kalapüük: the things made of triangles, built by code: the
//! cabin, the sauna, Ants's shop, the lighthouse, docks, the boat with
//! its motor and oars, Ants himself, ducks and every kind of fish.
//! Models look along +x; y is up.

use super::world::*;
use alloc::vec::Vec;
use libm::{cosf, powf, sinf, sqrtf};

pub const K_PLAIN: u8 = 0;
/// Always bright (a lamp).
pub const K_GLOW: u8 = 1;
/// A window: dark glass by day, warm light at night.
pub const K_WINDOW: u8 = 2;

#[derive(Clone, Copy)]
pub struct Tri {
    pub p: [[f32; 3]; 3],
    pub c: [u32; 3],
    pub n: [f32; 3],
    pub k: u8,
}

pub struct Mesh {
    pub t: Vec<Tri>,
    pub rad: f32,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = sqrtf(a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}

impl Mesh {
    pub fn new() -> Mesh {
        Mesh { t: Vec::new(), rad: 0.0 }
    }

    pub fn tri(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], col: u32) {
        self.t.push(Tri { p: [a, b, c], c: [col; 3], n: [0.0; 3], k: K_PLAIN });
    }

    pub fn tri3(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], ca: u32, cb: u32, cc: u32) {
        self.t.push(Tri { p: [a, b, c], c: [ca, cb, cc], n: [0.0; 3], k: K_PLAIN });
    }

    pub fn quad(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3], col: u32) {
        self.tri(a, b, c, col);
        self.tri(a, c, d, col);
    }

    /// A box: centre, half sizes; the top face may differ.
    pub fn cube(&mut self, c: [f32; 3], h: [f32; 3], side: u32, top: u32) {
        let v = |sx: f32, sy: f32, sz: f32| [c[0] + sx * h[0], c[1] + sy * h[1], c[2] + sz * h[2]];
        self.quad(v(-1.0, 1.0, -1.0), v(1.0, 1.0, -1.0), v(1.0, 1.0, 1.0), v(-1.0, 1.0, 1.0), top);
        self.quad(v(-1.0, -1.0, -1.0), v(-1.0, -1.0, 1.0), v(1.0, -1.0, 1.0), v(1.0, -1.0, -1.0), mulc(side, 0.7));
        self.quad(v(1.0, -1.0, -1.0), v(1.0, -1.0, 1.0), v(1.0, 1.0, 1.0), v(1.0, 1.0, -1.0), side);
        self.quad(v(-1.0, -1.0, -1.0), v(-1.0, 1.0, -1.0), v(-1.0, 1.0, 1.0), v(-1.0, -1.0, 1.0), side);
        self.quad(v(-1.0, -1.0, 1.0), v(-1.0, 1.0, 1.0), v(1.0, 1.0, 1.0), v(1.0, -1.0, 1.0), side);
        self.quad(v(-1.0, -1.0, -1.0), v(1.0, -1.0, -1.0), v(1.0, 1.0, -1.0), v(-1.0, 1.0, -1.0), side);
    }

    /// An upright cylinder or cone (n sides), with a top cap.
    pub fn cyl(&mut self, base: [f32; 3], r0: f32, r1: f32, h: f32, n: usize, side: u32, cap: u32) {
        for s in 0..n {
            let a0 = s as f32 / n as f32 * core::f32::consts::TAU;
            let a1 = (s + 1) as f32 / n as f32 * core::f32::consts::TAU;
            let p = |a: f32, r: f32, y: f32| [base[0] + cosf(a) * r, base[1] + y, base[2] + sinf(a) * r];
            if r1 > 0.001 {
                self.quad(p(a0, r0, 0.0), p(a1, r0, 0.0), p(a1, r1, h), p(a0, r1, h), side);
                self.tri(p(a0, r1, h), p(a1, r1, h), [base[0], base[1] + h, base[2]], cap);
            } else {
                self.tri(p(a0, r0, 0.0), p(a1, r0, 0.0), [base[0], base[1] + h, base[2]], side);
            }
        }
    }

    /// A gable roof along x over a box of half sizes hx, hz whose walls
    /// end at y0; the gable ends take the wall colour.
    pub fn roof(&mut self, c: [f32; 3], hx: f32, hz: f32, rise: f32, over: f32, col: u32, wall: u32) {
        let (x0, x1) = (c[0] - hx - over, c[0] + hx + over);
        let (z0, z1) = (c[2] - hz - over, c[2] + hz + over);
        let y0 = c[1] - over * rise / hz;
        let yr = c[1] + rise;
        self.quad([x0, y0, z0], [x1, y0, z0], [x1, yr, c[2]], [x0, yr, c[2]], col);
        self.quad([x0, y0, z1], [x0, yr, c[2]], [x1, yr, c[2]], [x1, y0, z1], mulc(col, 0.92));
        for x in [c[0] - hx, c[0] + hx] {
            self.tri([x, c[1], c[2] - hz], [x, c[1], c[2] + hz], [x, yr, c[2]], wall);
        }
    }

    /// Mark the last n triangles.
    pub fn kind_last(&mut self, n: usize, k: u8) {
        let l = self.t.len();
        for t in self.t[l.saturating_sub(n)..].iter_mut() {
            t.k = k;
        }
    }

    pub fn done(mut self) -> Mesh {
        let mut r: f32 = 0.0;
        for t in self.t.iter_mut() {
            t.n = norm(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
            for p in t.p.iter() {
                r = r.max(sqrtf(p[0] * p[0] + p[1] * p[1] + p[2] * p[2]));
            }
        }
        self.rad = r;
        self
    }
}

const WHITE: u32 = 0xe8e4d8;

fn cabin() -> Mesh {
    let mut m = Mesh::new();
    let wall = 0x8a2c20;
    m.cube([0.0, -0.3, 0.0], [3.2, 0.45, 4.2], 0x6a6660, 0x6a6660);
    m.cube([0.0, 1.5, 0.0], [3.0, 1.5, 4.0], wall, wall);
    // log lines
    for k in 1..6 {
        let y = k as f32 * 0.5;
        m.cube([3.01, y, 0.0], [0.02, 0.025, 4.0], 0x5a1c14, 0x5a1c14);
        m.cube([-3.01, y, 0.0], [0.02, 0.025, 4.0], 0x5a1c14, 0x5a1c14);
    }
    for (x, z) in [(3.0, 4.0), (3.0, -4.0), (-3.0, 4.0), (-3.0, -4.0)] {
        m.cube([x, 1.5, z], [0.14, 1.52, 0.14], WHITE, WHITE);
    }
    // the door and the step (front: +x)
    m.cube([3.04, 1.05, 0.0], [0.04, 1.05, 0.55], 0x4a3020, 0x4a3020);
    m.cube([3.08, 1.05, 0.0], [0.02, 1.1, 0.04], WHITE, WHITE);
    m.cube([3.5, 0.08, 0.0], [0.5, 0.12, 1.0], 0x7a6040, 0x8a7050);
    // windows
    for z in [-2.4, 2.4] {
        m.cube([3.03, 1.6, z], [0.04, 0.62, 0.62], WHITE, WHITE);
        m.cube([3.07, 1.6, z], [0.02, 0.5, 0.5], 0x2a3440, 0x2a3440);
        m.kind_last(12, K_WINDOW);
        m.cube([3.1, 1.6, z], [0.02, 0.5, 0.04], WHITE, WHITE);
        m.cube([3.1, 1.6, z], [0.02, 0.04, 0.5], WHITE, WHITE);
    }
    for x in [-1.5, 1.5] {
        m.cube([x, 1.6, -4.03], [0.5, 0.5, 0.04], WHITE, WHITE);
        m.cube([x, 1.6, -4.06], [0.4, 0.4, 0.02], 0x2a3440, 0x2a3440);
        m.kind_last(12, K_WINDOW);
    }
    // roof along z: build it rotated by swapping axes
    let mut r = Mesh::new();
    r.roof([0.0, 3.0, 0.0], 4.0, 3.0, 2.0, 0.5, 0x3a3634, wall);
    for t in r.t.iter() {
        let sw = |p: [f32; 3]| [p[2], p[1], p[0]];
        m.tri(sw(t.p[0]), sw(t.p[1]), sw(t.p[2]), t.c[0]);
    }
    m.cube([-1.0, 4.6, 2.0], [0.32, 0.9, 0.32], 0x8a4a3a, 0x3a2a24);
    m.done()
}

fn shop() -> Mesh {
    let mut m = Mesh::new();
    let wood = 0x9a7650;
    let dark = 0x6a4e34;
    m.cube([0.0, -0.2, 0.0], [2.4, 0.3, 2.6], 0x6a6660, 0x6a6660);
    // back and sides
    m.cube([-2.2, 1.3, 0.0], [0.15, 1.3, 2.5], wood, wood);
    m.cube([0.0, 1.3, -2.4], [2.3, 1.3, 0.12], wood, wood);
    m.cube([0.0, 1.3, 2.4], [2.3, 1.3, 0.12], wood, wood);
    // front: the counter and the posts
    m.cube([1.95, 0.55, 0.0], [0.3, 0.55, 2.3], dark, 0xb08a5c);
    m.cube([2.2, 1.8, 2.3], [0.1, 1.8, 0.1], dark, dark);
    m.cube([2.2, 1.8, -2.3], [0.1, 1.8, 0.1], dark, dark);
    // a sloping roof
    m.quad([-2.6, 2.7, -2.8], [-2.6, 2.7, 2.8], [2.9, 3.6, 2.8], [2.9, 3.6, -2.8], 0x3a5a7a);
    m.tri([-2.3, 2.6, -2.45], [2.3, 2.6, -2.45], [2.3, 3.5, -2.45], wood);
    m.tri([-2.3, 2.6, 2.45], [2.3, 3.5, 2.45], [2.3, 2.6, 2.45], wood);
    // the sign with a fish on it
    m.cube([2.95, 3.9, 0.0], [0.05, 0.45, 1.8], 0xf0eadc, 0xf0eadc);
    let f = 0x2a5a9a;
    m.tri([3.02, 3.9, -0.9], [3.02, 4.15, 0.0], [3.02, 3.65, 0.0], f);
    m.tri([3.02, 4.15, 0.0], [3.02, 3.9, 0.9], [3.02, 3.65, 0.0], f);
    m.tri([3.02, 3.9, 0.9], [3.02, 4.15, 1.3], [3.02, 3.65, 1.3], f);
    m.cube([3.02, 3.98, -0.55], [0.01, 0.05, 0.05], 0xffffff, 0xffffff);
    // a lamp
    m.cube([2.5, 2.75, 1.6], [0.1, 0.12, 0.1], 0xffe090, 0xffe090);
    m.kind_last(12, K_GLOW);
    // barrels and fishing rods by the wall
    m.cyl([2.8, 0.0, 2.9], 0.38, 0.38, 0.9, 8, 0x7a5232, 0x5a3a22);
    m.cyl([2.9, 0.0, -3.0], 0.38, 0.38, 0.9, 8, 0x7a5232, 0x5a3a22);
    for k in 0..4 {
        let z = -1.5 + k as f32 * 0.35;
        m.tri([-1.9, 0.1, z], [-1.9, 0.1, z + 0.05], [-1.2, 2.4, z + 0.03], 0x303030);
    }
    m.done()
}

fn sauna() -> Mesh {
    let mut m = Mesh::new();
    let wall = 0x4a3a2e;
    m.cube([0.0, -0.2, 0.0], [1.9, 0.3, 1.9], 0x6a6660, 0x6a6660);
    m.cube([0.0, 1.1, 0.0], [1.7, 1.1, 1.7], wall, wall);
    for k in 1..5 {
        m.cube([1.71, k as f32 * 0.45, 0.0], [0.02, 0.025, 1.7], 0x2e241c, 0x2e241c);
    }
    m.cube([1.73, 0.9, 0.0], [0.03, 0.9, 0.45], 0x2a1e16, 0x2a1e16);
    m.cube([1.72, 1.6, 1.1], [0.03, 0.25, 0.3], 0x202830, 0x202830);
    m.kind_last(12, K_WINDOW);
    m.roof([0.0, 2.2, 0.0], 1.7, 1.7, 1.1, 0.35, 0x2a2826, wall);
    m.cyl([-0.8, 2.4, -0.6], 0.18, 0.18, 1.3, 6, 0x505050, 0x202020);
    m.done()
}

fn lighthouse() -> Mesh {
    let mut m = Mesh::new();
    let bands = 5;
    let hgt = 13.0;
    for b in 0..bands {
        let (y0, y1) = (b as f32 / bands as f32 * hgt, (b + 1) as f32 / bands as f32 * hgt);
        let r = |y: f32| 1.9 - y / hgt * 0.75;
        m.cyl([0.0, y0, 0.0], r(y0), r(y1), y1 - y0, 12, if b % 2 == 0 { 0xf0f0ea } else { 0xc02a24 }, 0x404040);
    }
    m.cyl([0.0, hgt, 0.0], 1.75, 1.75, 0.18, 12, 0x303030, 0x404040);
    m.cyl([0.0, hgt + 0.18, 0.0], 0.95, 0.95, 1.3, 10, 0xfff2b0, 0xfff2b0);
    m.kind_last(30, K_WINDOW);
    m.cyl([0.0, hgt + 1.48, 0.0], 1.15, 0.0, 1.3, 10, 0xb0201c, 0xb0201c);
    m.cube([1.92, 0.9, 0.0], [0.04, 0.9, 0.45], 0x3a2a20, 0x3a2a20);
    m.done()
}

/// The rowing boat: 3.6 m long, bow at +x.
fn boat() -> Mesh {
    let mut m = Mesh::new();
    let ns = 10;
    let half = 1.8;
    let sect = |i: usize| -> [[f32; 3]; 5] {
        let x = -half + i as f32 / ns as f32 * half * 2.0;
        let t = (x + half) / (half * 2.0);
        // full width in the middle, pointed bow, a flat stern
        let wd = 0.72 * powf((1.0 - powf(((x - 0.2) / 1.6).clamp(-1.0, 1.0), 2.0)).max(0.0), 0.55).max(if t < 0.1 { 0.45 } else { 0.0 });
        let sheer = 0.5 + 0.18 * powf(t, 4.0);
        let keel = -0.18 + 0.15 * powf(t, 3.0);
        [[x, sheer, -wd], [x, 0.08, -wd * 0.8], [x, keel, 0.0], [x, 0.08, wd * 0.8], [x, sheer, wd]]
    };
    let out_c = [0xf2f0e8, 0xe8e6dc, 0xe8e6dc, 0xf2f0e8];
    for i in 0..ns {
        let (a, b) = (sect(i), sect(i + 1));
        for s in 0..4 {
            let c = if s == 0 || s == 3 { 0x2a5a9a } else { out_c[s] };
            m.quad(a[s], b[s], b[s + 1], a[s + 1], c);
        }
        // the inside, a little in, wooden
        let inn = |p: [f32; 3]| [p[0], p[1] + 0.02, p[2] * 0.94];
        for s in 0..4 {
            m.quad(inn(a[s]), inn(a[s + 1]), inn(b[s + 1]), inn(b[s]), if s == 1 || s == 2 { 0x8a6a46 } else { 0xa07c52 });
        }
        // gunwales
        for s in [0usize, 4] {
            let (p, q) = (a[s], b[s]);
            m.quad([p[0], p[1] + 0.03, p[2]], [q[0], q[1] + 0.03, q[2]], [q[0], q[1] + 0.03, q[2] * 0.88], [p[0], p[1] + 0.03, p[2] * 0.88], 0x6a4a2e);
        }
    }
    let st = sect(0);
    m.quad(st[0], st[1], st[3], st[4], 0xd8d6cc);
    m.tri(st[1], st[2], st[3], 0xd8d6cc);
    // floor boards and seats
    m.cube([0.0, 0.0, 0.0], [1.3, 0.02, 0.4], 0x7a5a3a, 0x8a6a46);
    for x in [-1.2, -0.3, 0.8] {
        m.cube([x, 0.36, 0.0], [0.16, 0.03, 0.62], 0x6a4a2e, 0x8a6440);
    }
    m.done()
}

fn motor() -> Mesh {
    let mut m = Mesh::new();
    m.cube([-1.95, 0.72, 0.0], [0.18, 0.22, 0.16], 0x202020, 0x303030);
    m.cube([-1.88, 0.95, 0.0], [0.2, 0.06, 0.17], 0xc02020, 0xd03030);
    m.cube([-1.98, 0.2, 0.0], [0.04, 0.4, 0.04], 0x404040, 0x404040);
    m.cube([-1.98, -0.22, 0.0], [0.12, 0.05, 0.05], 0x303030, 0x303030);
    m.cube([-1.6, 0.8, 0.0], [0.25, 0.02, 0.02], 0x202020, 0x202020);
    m.done()
}

/// An oar along +x from its pivot (0,0,0).
fn oar() -> Mesh {
    let mut m = Mesh::new();
    m.cube([0.6, 0.0, 0.0], [1.1, 0.025, 0.025], 0xb08a58, 0xc09a68);
    m.cube([1.85, 0.0, 0.0], [0.28, 0.01, 0.08], 0xa07a4a, 0xb08a58);
    m.cube([-0.55, 0.0, 0.0], [0.12, 0.03, 0.03], 0x6a4a2e, 0x6a4a2e);
    m.done()
}

fn person(shirt: u32, cap: u32) -> Mesh {
    let mut m = Mesh::new();
    let skin = 0xe0b090;
    m.cube([0.0, 0.45, 0.13], [0.1, 0.45, 0.1], 0x2a3450, 0x2a3450);
    m.cube([0.0, 0.45, -0.13], [0.1, 0.45, 0.1], 0x2a3450, 0x2a3450);
    m.cube([0.03, 0.05, 0.13], [0.14, 0.05, 0.1], 0x302418, 0x302418);
    m.cube([0.03, 0.05, -0.13], [0.14, 0.05, 0.1], 0x302418, 0x302418);
    m.cube([0.0, 1.2, 0.0], [0.15, 0.33, 0.27], shirt, shirt);
    for k in 0..3 {
        m.cube([0.152, 1.0 + k as f32 * 0.2, 0.0], [0.005, 0.02, 0.27], mulc(shirt, 0.6), mulc(shirt, 0.6));
    }
    m.cube([0.0, 1.2, 0.36], [0.08, 0.32, 0.08], shirt, shirt);
    m.cube([0.0, 1.2, -0.36], [0.08, 0.32, 0.08], shirt, shirt);
    m.cube([0.0, 0.85, 0.36], [0.07, 0.06, 0.07], skin, skin);
    m.cube([0.0, 0.85, -0.36], [0.07, 0.06, 0.07], skin, skin);
    m.cube([0.0, 1.68, 0.0], [0.15, 0.16, 0.15], skin, skin);
    m.cube([0.16, 1.62, 0.0], [0.03, 0.1, 0.13], 0xa09a90, 0xa09a90);
    m.cube([0.155, 1.72, 0.06], [0.01, 0.02, 0.025], 0x202020, 0x202020);
    m.cube([0.155, 1.72, -0.06], [0.01, 0.02, 0.025], 0x202020, 0x202020);
    m.cube([0.0, 1.86, 0.0], [0.17, 0.04, 0.17], cap, cap);
    m.cube([0.0, 1.92, 0.0], [0.12, 0.05, 0.12], cap, cap);
    m.cube([0.2, 1.84, 0.0], [0.08, 0.015, 0.14], cap, cap);
    m.done()
}

fn duck(male: bool) -> Mesh {
    let mut m = Mesh::new();
    let body = if male { 0x9a8a78 } else { 0x8a6a4a };
    let head = if male { 0x1a6a3a } else { 0x7a5a3a };
    m.cube([0.0, 0.1, 0.0], [0.2, 0.08, 0.11], body, mulc(body, 1.1));
    m.cube([-0.2, 0.14, 0.0], [0.06, 0.04, 0.06], 0x3a3a3a, 0x3a3a3a);
    m.cube([0.18, 0.24, 0.0], [0.06, 0.07, 0.05], head, head);
    if male {
        m.cube([0.17, 0.165, 0.0], [0.04, 0.012, 0.045], 0xffffff, 0xffffff);
    }
    m.cube([0.27, 0.22, 0.0], [0.045, 0.015, 0.03], 0xe0a020, 0xe0a020);
    m.done()
}

fn dock(r: &Rect) -> Mesh {
    let mut m = Mesh::new();
    // built around its own centre; placed at the rectangle's centre
    let (cx, cz) = (0.0f32, 0.0f32);
    let along_z = r.z1 - r.z0 > r.x1 - r.x0;
    let len = if along_z { r.z1 - r.z0 } else { r.x1 - r.x0 };
    let wid = if along_z { r.x1 - r.x0 } else { r.z1 - r.z0 };
    let n = (len / 0.4) as i32;
    for k in 0..n {
        let t = -len * 0.5 + (k as f32 + 0.5) * len / n as f32;
        let c = if k % 3 == 0 { 0x8a6a44 } else if k % 3 == 1 { 0x7e6040 } else { 0x92724a };
        let (px, pz) = if along_z { (cx, cz + t) } else { (cx + t, cz) };
        let h = if along_z { [wid * 0.5, 0.05, len / n as f32 * 0.45] } else { [len / n as f32 * 0.45, 0.05, wid * 0.5] };
        m.cube([px, r.h - 0.05, pz], h, mulc(c, 0.8), c);
    }
    let posts = (len / 2.5) as i32 + 1;
    for k in 0..=posts {
        let t = -len * 0.5 + k as f32 * len / posts as f32;
        for s in [-1.0, 1.0] {
            let (px, pz) = if along_z { (cx + s * wid * 0.5, cz + t) } else { (cx + t, cz + s * wid * 0.5) };
            m.cyl([px, -2.5, pz], 0.11, 0.11, r.h + 2.6, 6, 0x5a4430, 0x6a5440);
        }
    }
    m.done()
}

/// How a kind of fish looks.
pub struct Look {
    pub back: u32,
    pub side: u32,
    pub belly: u32,
    pub fin: u32,
    /// 0 plain, 1 perch bars, 2 pike spots, 3 eel, 4 catfish, 5 gold,
    /// 6 trout, 7 tench, 8 roach, 9 boot
    pub pat: u8,
    pub hgt: f32,
    pub wid: f32,
}

/// A fish one unit long (nose at +x 0.5, tail at -0.5).
pub fn fish(l: &Look) -> Mesh {
    let mut m = Mesh::new();
    if l.pat == 9 {
        // an old boot
        m.cube([0.0, 0.08, 0.0], [0.28, 0.08, 0.1], 0x3a2a1e, 0x4a3628);
        m.cube([-0.18, 0.32, 0.0], [0.1, 0.18, 0.1], 0x3a2a1e, 0x4a3628);
        m.cube([0.0, -0.01, 0.0], [0.29, 0.015, 0.105], 0x1a1410, 0x1a1410);
        return m.done();
    }
    let (ns, na) = (24usize, 10usize);
    let eel = l.pat == 3;
    let env = |t: f32| -> f32 {
        if eel {
            sstep(0.0, 0.25, t) * sstep(1.02, 0.85, t) * 0.8 + 0.2 * sstep(0.0, 0.05, t)
        } else {
            let e = sinf(core::f32::consts::PI * powf(t, 0.8)).max(0.0);
            powf(e, 0.75) * (0.25 + 0.75 * sstep(0.0, 0.3, t))
        }
    };
    let colour = |t: f32, ph: f32, ia: usize| -> u32 {
        let v = (1.0 - cosf(ph)) * 0.5;
        let mut c = mixc(l.back, l.side, sstep(0.05, 0.5, v));
        c = mixc(c, l.belly, sstep(0.55, 0.85, v));
        match l.pat {
            1 => {
                let b = (t * 7.0) % 1.0;
                if b < 0.32 && v < 0.62 && t > 0.15 && t < 0.85 {
                    c = mulc(c, 0.45);
                }
            }
            2 => {
                if v > 0.15 && v < 0.65 && hash((t * 22.0) as i32, ia as i32, 9) % 3 == 0 {
                    c = mixc(c, 0xe8e0a0, 0.6);
                }
            }
            4 => {
                c = mulc(c, 0.75 + 0.5 * rnd((t * 16.0) as i32, ia as i32, 5));
            }
            5 => {
                c = mixc(c, 0xfff0a0, 0.25 * sinf(t * 40.0 + ph * 3.0).max(0.0));
            }
            6 => {
                if v > 0.35 && v < 0.55 {
                    c = mixc(c, 0xe07a8a, 0.55);
                }
                if v < 0.5 && hash((t * 30.0) as i32, ia as i32, 7) % 4 == 0 {
                    c = mulc(c, 0.4);
                }
            }
            _ => {}
        }
        c
    };
    let point = |i: usize, a: usize| -> [f32; 3] {
        let t = i as f32 / ns as f32;
        let ph = a as f32 / na as f32 * core::f32::consts::TAU;
        let e = env(t);
        let mut y = cosf(ph) * l.hgt * 0.5 * e;
        if l.pat == 4 && cosf(ph) < 0.0 {
            y *= 0.6;
        }
        [t - 0.5, y, sinf(ph) * l.wid * 0.5 * e]
    };
    for i in 0..ns {
        for a in 0..na {
            let (t0, t1) = (i as f32 / ns as f32, (i + 1) as f32 / ns as f32);
            let ph0 = a as f32 / na as f32 * core::f32::consts::TAU;
            let ph1 = (a + 1) as f32 / na as f32 * core::f32::consts::TAU;
            let (p00, p10, p11, p01) = (point(i, a), point(i + 1, a), point(i + 1, a + 1), point(i, a + 1));
            let (c00, c10, c11, c01) = (colour(t0, ph0, a), colour(t1, ph0, a), colour(t1, ph1, a + 1), colour(t0, ph1, a + 1));
            m.tri3(p00, p10, p11, c00, c10, c11);
            m.tri3(p00, p11, p01, c00, c11, c01);
        }
    }
    let hh = l.hgt * 0.5;
    let fin = l.fin;
    // tail
    let tx = -0.5;
    let ty = env(0.04) * hh;
    if eel {
        m.tri([tx, 0.0, 0.0], [tx + 0.25, hh * 0.9, 0.0], [tx + 0.25, -hh * 0.9, 0.0], fin);
    } else {
        m.tri([tx + 0.02, ty, 0.0], [tx - 0.17, hh * 1.0, 0.0], [tx - 0.08, 0.0, 0.0], fin);
        m.tri([tx + 0.02, -ty, 0.0], [tx - 0.08, 0.0, 0.0], [tx - 0.17, -hh * 1.0, 0.0], fin);
        m.tri([tx + 0.02, ty, 0.0], [tx - 0.08, 0.0, 0.0], [tx + 0.02, -ty, 0.0], fin);
    }
    // the back fin(s)
    let top = |t: f32| env(t) * hh;
    if l.pat == 1 {
        m.tri([-0.05, top(0.45), 0.0], [0.12, top(0.62) + hh * 0.55, 0.0], [0.2, top(0.7), 0.0], 0x4a4a40);
        m.tri([-0.2, top(0.3), 0.0], [-0.12, top(0.38) + hh * 0.4, 0.0], [-0.02, top(0.48), 0.0], fin);
    } else if l.pat == 2 {
        m.tri([-0.38, top(0.12), 0.0], [-0.3, top(0.2) + hh * 0.5, 0.0], [-0.24, top(0.26), 0.0], fin);
    } else if eel {
        m.tri([-0.45, top(0.05), 0.0], [-0.1, top(0.4) + hh * 0.3, 0.0], [0.1, top(0.6), 0.0], fin);
    } else if l.pat != 4 {
        m.tri([-0.12, top(0.38), 0.0], [0.02, top(0.52) + hh * 0.65, 0.0], [0.1, top(0.6), 0.0], fin);
    } else {
        m.tri([-0.05, top(0.45), 0.0], [0.02, top(0.52) + hh * 0.25, 0.0], [0.06, top(0.56), 0.0], fin);
        // a long low fin underneath
        m.tri([-0.45, -top(0.05), 0.0], [-0.05, -top(0.45) - hh * 0.2, 0.0], [0.0, -top(0.5), 0.0], fin);
    }
    // belly fins
    let w2 = l.wid * 0.5;
    for s in [-1.0f32, 1.0] {
        m.tri([0.2, -hh * 0.3, s * w2 * 0.7], [0.08, -hh * 0.75, s * w2 * 1.6], [0.12, -hh * 0.45, s * w2 * 0.6], fin);
        m.tri([-0.05, -hh * 0.75, s * w2 * 0.3], [-0.16, -hh * 1.05, s * w2 * 0.7], [-0.12, -hh * 0.8, s * w2 * 0.2], fin);
    }
    // eyes
    let ex: f32 = if eel { 0.44 } else { 0.38 };
    let et = (ex + 0.5).min(0.98);
    let ey = env(et) * hh * 0.25;
    let ez = env(et) * w2 * 0.85;
    let er = (l.hgt * 0.06).max(0.012);
    for s in [-1.0f32, 1.0] {
        m.cube([ex, ey, s * ez], [er * 0.8, er, er * 0.3], 0xf0f0e0, 0xf0f0e0);
        m.cube([ex + er * 0.2, ey, s * (ez + er * 0.25)], [er * 0.45, er * 0.55, er * 0.15], 0x101010, 0x101010);
    }
    if l.pat == 4 {
        // whiskers
        for s in [-1.0f32, 1.0] {
            m.tri([0.48, -hh * 0.05, s * w2 * 0.3], [0.75, -hh * 0.6, s * w2 * 1.6], [0.48, -hh * 0.12, s * w2 * 0.32], 0x2a2a24);
        }
    }
    m.done()
}

pub fn build(w: &World) -> Vec<Mesh> {
    let mut v = alloc::vec![cabin(), shop(), sauna(), lighthouse(), boat(), motor(), oar(), person(0xa83228, 0xd0b030), duck(true)];
    for d in w.decks.iter() {
        v.push(dock(d));
    }
    v.push(duck(false));
    v
}
