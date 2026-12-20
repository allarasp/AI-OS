//! Alexi talu: drawing the 3D view. The world: one ray per pixel walks
//! the block grid (the first non-transparent texel wins, water tints what
//! is under it). Animals, monsters, coins and sparks: boxes rasterized
//! into the same depth buffer.

use super::world::*;
use super::*;
use alloc::vec::Vec;
use libm::{cosf, fabsf, floorf, powf, sinf, sqrtf};

pub(super) struct Cam {
    pub e: [f32; 3],
    pub f: [f32; 3],
    pub r: [f32; 3],
    pub u: [f32; 3],
    pub focal: f32,
    pub cx: f32,
    pub cy: f32,
}

pub(super) struct Env {
    sky_top: u32,
    pub sky_hor: u32,
    maxd: f32,
    fog0: f32,
    amb: f32,
    lan_r: f32,
    lan_k: f32,
    sun: [f32; 3],
    moon: [f32; 3],
    stars: bool,
    water: u32,
    moon_c: u32,
    lut: [u16; 64],
    ytop: i32,
}

/// One box of a model: centre, yaw, half sizes, colour, pattern.
pub(super) struct Bx {
    c: [f32; 3],
    a: f32,
    h: [f32; 3],
    col: u32,
    pat: u8,
}

fn lerp_c(a: u32, b: u32, t: f32) -> u32 {
    mix(a, b, (t.clamp(0.0, 1.0) * 255.0) as u32)
}

impl Farm {
    pub(super) fn camera(&self) -> Cam {
        let (e, yaw, pitch) = if self.st == St::Title {
            let th = self.yaw;
            let (cx, cz) = (40.0, 80.0);
            ([cx + cosf(th) * 30.0, G as f32 + 13.0, cz + sinf(th) * 30.0], th + core::f32::consts::PI, -0.33)
        } else {
            let mut e = self.eye();
            e[1] += sinf(self.bob) * 0.04;
            (e, self.yaw, self.pitch)
        };
        let f = [cosf(yaw) * cosf(pitch), sinf(pitch), sinf(yaw) * cosf(pitch)];
        let r = [-sinf(yaw), 0.0, cosf(yaw)];
        let u = [r[1] * f[2] - r[2] * f[1], r[2] * f[0] - r[0] * f[2], r[0] * f[1] - r[1] * f[0]];
        let focal = self.vw as f32 * 0.5 / 0.72;
        Cam { e, f, r, u, focal, cx: self.vw as f32 * 0.5, cy: self.vh as f32 * 0.5 }
    }

    pub(super) fn env(&self) -> Env {
        let dl = if self.st == St::Title { 1.0 } else { self.daylight() };
        let tod = if self.st == St::Title { 0.3 } else { self.tod };
        let glow = (1.0 - fabsf(tod - 0.63) / 0.05).clamp(0.0, 1.0) + (1.0 - fabsf(if tod > 0.5 { tod - 1.0 } else { tod } + 0.005) / 0.035).clamp(0.0, 1.0);
        let sky_top = lerp_c(0x080a1a, 0x5a94e6, dl);
        let mut sky_hor = lerp_c(0x161a30, 0xb0d0f0, dl);
        sky_hor = lerp_c(sky_hor, 0xf08c50, glow * 0.75);
        let maxd = 30.0 + 26.0 * dl;
        let sun_p = (tod / NIGHT).min(1.0) * core::f32::consts::PI;
        let sun = norm([cosf(sun_p), sinf(sun_p), 0.3]);
        let moon_p = ((tod - NIGHT) / (1.0 - NIGHT)).clamp(0.0, 1.0) * core::f32::consts::PI;
        let moon = norm([cosf(moon_p), sinf(moon_p), -0.3]);
        let mut lut = [0u16; 64];
        for (i, v) in lut.iter_mut().enumerate() {
            let l = (i as f32 / 4.0).min(15.0);
            *v = (powf(0.84, 15.0 - l).max(0.035) * 256.0) as u16;
        }
        let night = self.st != St::Title && dl < 0.5;
        let blood = self.blood && self.st != St::Title;
        let (sky_top, sky_hor) = if blood { (lerp_c(sky_top, 0x3a0608, 0.7), lerp_c(sky_hor, 0x5a1010, 0.7)) } else { (sky_top, sky_hor) };
        Env {
            sky_top,
            sky_hor,
            maxd,
            fog0: maxd * 0.5,
            amb: 0.3 + 0.7 * dl,
            lan_r: if self.lantern { 14.0 } else { 7.0 },
            lan_k: if self.lantern { 13.0 } else { 9.0 },
            sun,
            moon,
            stars: night,
            water: lerp_c(0x0c1830, 0x3060c0, dl),
            moon_c: if blood { 0xe03020 } else { 0xdcdcea },
            lut,
            ytop: G + 14,
        }
    }

    /// Draw the world and everything in it into `buf` / `zb`.
    pub(super) fn render_view(&mut self) {
        let cam = self.camera();
        let env = self.env();
        let (vw, vh) = (self.vw, self.vh);
        {
            let w = &self.w;
            let tex = &self.tex;
            let buf = &mut self.buf;
            let zb = &mut self.zb;
            let mut ps = Parts::new();
            for py in 0..vh {
                let v = (cam.cy - py as f32 - 0.5) / cam.focal;
                let base = [cam.f[0] + cam.u[0] * v, cam.f[1] + cam.u[1] * v, cam.f[2] + cam.u[2] * v];
                let row = (py * vw) as usize;
                for px in 0..vw {
                    let u = (px as f32 + 0.5 - cam.cx) / cam.focal;
                    let d = [base[0] + cam.r[0] * u, base[1] + cam.r[1] * u, base[2] + cam.r[2] * u];
                    let (c, t) = trace(w, tex, &cam.e, &d, &env, &mut ps);
                    buf[row + px as usize] = c;
                    zb[row + px as usize] = t;
                }
            }
        }
        // the boxes
        let mut boxes: Vec<(Bx, f32, bool)> = Vec::with_capacity(256);
        for e in self.ents.iter() {
            let (dx, dz) = (e.b.x - cam.e[0], e.b.z - cam.e[2]);
            let depth = dx * cam.f[0] + dz * cam.f[2];
            if depth < -3.0 || dx * dx + dz * dz > env.maxd * env.maxd {
                continue;
            }
            let start = boxes.len();
            let mut tmp = Vec::new();
            model(e, self.clock, &mut tmp);
            let hurt = e.hurt > 0.0 && e.hurt < 50.0;
            for b in tmp {
                boxes.push((b, 0.0, hurt));
            }
            let lv = self.w.light(floorf(e.b.x) as i32, floorf(e.b.y + 0.5) as i32, floorf(e.b.z) as i32);
            let dist = sqrtf(dx * dx + dz * dz);
            let br = bright(&env, lv, dist);
            for b in boxes[start..].iter_mut() {
                b.1 = br;
            }
        }
        for p in self.parts.iter() {
            let lv = self.w.light(floorf(p.x) as i32, floorf(p.y) as i32, floorf(p.z) as i32);
            let (dx, dz) = (p.x - cam.e[0], p.z - cam.e[2]);
            let br = bright(&env, lv, sqrtf(dx * dx + dz * dz)).max(if p.col == 0xffc040 || p.col == 0xff9020 { 1.0 } else { 0.0 });
            boxes.push((Bx { c: [p.x, p.y, p.z], a: 0.0, h: [p.s, p.s, p.s], col: p.col, pat: 12 }, br, false));
        }
        if self.dyn_t > 0.0 {
            let (x, y, z) = DARK_AT;
            boxes.push((Bx { c: [x as f32 + 0.5, y as f32 + 2.2, z as f32 + 0.5], a: 0.3, h: [0.08, 0.2, 0.08], col: 0xc02020, pat: 12 }, 1.0, false));
        }
        for (b, br, hurt) in boxes.iter() {
            let (dx, dy, dz) = (b.c[0] - cam.e[0], b.c[1] - cam.e[1], b.c[2] - cam.e[2]);
            let depth = dx * cam.f[0] + dy * cam.f[1] + dz * cam.f[2];
            let fogk = ((depth - env.fog0) / (env.maxd - env.fog0)).clamp(0.0, 1.0);
            draw_box(&mut self.buf, &mut self.zb, vw, vh, &cam, b, *br, fogk, env.sky_hor, *hurt);
        }
    }
}

fn norm(v: [f32; 3]) -> [f32; 3] {
    let l = sqrtf(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// Brightness (0..1) from a light value and the distance to Alex (his
/// lantern).
fn bright(env: &Env, lv: u8, dist: f32) -> f32 {
    let mut l = ((lv >> 4) as f32 * env.amb).max((lv & 15) as f32);
    if dist < env.lan_r {
        l = l.max(env.lan_k * (1.0 - dist / env.lan_r));
    }
    env.lut[((l * 4.0) as usize).min(60)] as f32 / 256.0
}

fn sky(env: &Env, d: &[f32; 3]) -> u32 {
    let l = sqrtf(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    let n = [d[0] / l, d[1] / l, d[2] / l];
    let mut c = if n[1] > 0.0 { lerp_c(env.sky_hor, env.sky_top, n[1] * 1.8) } else { env.sky_hor };
    let ds = n[0] * env.sun[0] + n[1] * env.sun[1] + n[2] * env.sun[2];
    if env.sun[1] > -0.05 {
        if ds > 0.9975 {
            return 0xfff4c8;
        }
        if ds > 0.985 {
            c = lerp_c(c, 0xffe0a0, (ds - 0.985) / 0.0125 * 0.6);
        }
    }
    if env.stars {
        let dm = n[0] * env.moon[0] + n[1] * env.moon[1] + n[2] * env.moon[2];
        if dm > 0.9985 {
            return env.moon_c;
        }
        if dm > 0.996 && env.moon_c != 0xdcdcea {
            c = lerp_c(c, env.moon_c, (dm - 0.996) / 0.0025 * 0.5);
        }
        if n[1] > 0.02 {
            let q = hash((n[0] * 260.0) as i32 + (n[2] * 260.0) as i32 * 1031, (n[1] * 260.0) as i32, 5);
            if q % 260 == 0 {
                return 0xc8c8d8;
            }
        }
    }
    c
}

#[inline]
fn fog(env: &Env, c: u32, t: f32) -> u32 {
    if t <= env.fog0 {
        c
    } else {
        mix(c, env.sky_hor, (((t - env.fog0) / (env.maxd - env.fog0)).min(1.0) * 255.0) as u32)
    }
}

/// Cast one ray: (colour, depth).
/// The colour of a hit on a part of a shaped block.
#[allow(clippy::too_many_arguments)]
fn shade_part(w: &World, env: &Env, cell: [i32; 3], h: (f32, usize, i32, u32, bool), water_t: f32) -> (u32, f32) {
    let (t, ax, sign, c, glow) = h;
    let br = if glow { 1.0 } else { bright(env, w.light(cell[0], cell[1], cell[2]), t) };
    let fs = match (ax, sign) {
        (1, 1) => 1.0,
        (1, _) => 0.55,
        (0, _) => 0.8,
        _ => 0.66,
    };
    let mut c = shade(c, (br * fs * 256.0) as u32);
    if water_t >= 0.0 && water_t < t {
        c = mix(c, shade(env.water, (bright(env, w.light(cell[0], cell[1] + 1, cell[2]), t) * 300.0) as u32), 150);
    }
    (fog(env, c, t), t)
}

fn trace(w: &World, tex: &[[u32; 256]], o: &[f32; 3], d: &[f32; 3], env: &Env, ps: &mut Parts) -> (u32, f32) {
    let (ox, oy, oz) = (o[0], o[1], o[2]);
    let (dx, dy, dz) = (d[0], d[1], d[2]);
    let (mut ix, mut iy, mut iz) = (floorf(ox) as i32, floorf(oy) as i32, floorf(oz) as i32);
    let sx = if dx > 0.0 { 1 } else { -1 };
    let sy = if dy > 0.0 { 1 } else { -1 };
    let sz = if dz > 0.0 { 1 } else { -1 };
    let tdx = if dx != 0.0 { fabsf(1.0 / dx) } else { 1e30 };
    let tdy = if dy != 0.0 { fabsf(1.0 / dy) } else { 1e30 };
    let tdz = if dz != 0.0 { fabsf(1.0 / dz) } else { 1e30 };
    let mut tmx = if dx > 0.0 { (ix as f32 + 1.0 - ox) * tdx } else { (ox - ix as f32) * tdx };
    let mut tmy = if dy > 0.0 { (iy as f32 + 1.0 - oy) * tdy } else { (oy - iy as f32) * tdy };
    let mut tmz = if dz > 0.0 { (iz as f32 + 1.0 - oz) * tdz } else { (oz - iz as f32) * tdz };
    let mut water_t = -1.0f32;
    let maxd = env.maxd;
    // the cell the eye is in (an open door, a ladder, wheat)
    let b0 = w.get(ix, iy, iz);
    if shaped(b0) {
        shape_at(w, ix, iy, iz, b0, ps);
        if let Some(h) = hit_parts(ps, tex, [ix, iy, iz], o, d, false) {
            return shade_part(w, env, [ix, iy, iz], h, -1.0);
        }
    }
    loop {
        let axis;
        let t;
        if tmx < tmy {
            if tmx < tmz {
                ix += sx;
                t = tmx;
                tmx += tdx;
                axis = 0;
            } else {
                iz += sz;
                t = tmz;
                tmz += tdz;
                axis = 2;
            }
        } else if tmy < tmz {
            iy += sy;
            t = tmy;
            tmy += tdy;
            axis = 1;
        } else {
            iz += sz;
            t = tmz;
            tmz += tdz;
            axis = 2;
        }
        if t > maxd {
            let c = if water_t >= 0.0 { fog(env, env.water, water_t) } else { env.sky_hor };
            return (c, if water_t >= 0.0 { water_t } else { f32::MAX });
        }
        if (ix as u32) >= WX as u32 || (iz as u32) >= WZ as u32 || (iy >= env.ytop && sy > 0) {
            return (sky(env, d), f32::MAX);
        }
        if iy >= WY {
            continue;
        }
        if iy < 0 {
            return (0x101010, t);
        }
        let b = w.b[idx(ix, iy, iz)];
        if b == AIR {
            continue;
        }
        if b == WATER {
            if water_t < 0.0 {
                water_t = t;
            }
            continue;
        }
        if shaped(b) {
            shape_at(w, ix, iy, iz, b, ps);
            match hit_parts(ps, tex, [ix, iy, iz], o, d, false) {
                Some(h) => return shade_part(w, env, [ix, iy, iz], h, water_t),
                None => continue,
            }
        }
        let face = if axis == 1 {
            if sy < 0 {
                1
            } else {
                2
            }
        } else {
            0
        };
        let fr = |v: f32| v - floorf(v);
        let (u, v) = match axis {
            0 => (fr(oz + dz * t), 1.0 - fr(oy + dy * t)),
            1 => (fr(ox + dx * t), fr(oz + dz * t)),
            _ => (fr(ox + dx * t), 1.0 - fr(oy + dy * t)),
        };
        let tx = ((u * 16.0) as usize).min(15);
        let ty = ((v * 16.0) as usize).min(15);
        let c = tex[tex_of(b, face)][ty * 16 + tx];
        if c == TR {
            continue;
        }
        let (lx, ly, lz) = match axis {
            0 => (ix - sx, iy, iz),
            1 => (ix, iy - sy, iz),
            _ => (ix, iy, iz - sz),
        };
        let br = if emissive(b) { 1.0 } else { bright(env, w.light(lx, ly, lz), t) };
        let fs = match axis {
            0 => 0.8,
            1 => {
                if face == 1 {
                    1.0
                } else {
                    0.55
                }
            }
            _ => 0.66,
        };
        let mut c = shade(c, (br * fs * 256.0) as u32);
        if water_t >= 0.0 {
            c = mix(c, shade(env.water, (bright(env, w.light(ix, iy + 1, iz), t) * 300.0) as u32), 150);
        }
        return (fog(env, c, t), t);
    }
}

// ---------------------------------------------------------------- models

fn bx(out: &mut Vec<Bx>, e: &Ent, l: [f32; 3], h: [f32; 3], col: u32, pat: u8) {
    let (s, c) = (sinf(e.a), cosf(e.a));
    // model right (+x) is (-sin, cos), forward (+z) is (cos, sin)
    let x = e.b.x - s * l[0] + c * l[2];
    let z = e.b.z + c * l[0] + s * l[2];
    out.push(Bx { c: [x, e.b.y + l[1], z], a: e.a, h, col, pat });
}

fn model(e: &Ent, clock: f32, out: &mut Vec<Bx>) {
    let sw = sinf(e.walk) * 0.5;
    match e.k {
        EK::Cow => {
            let w = 0xf0eee8;
            bx(out, e, [0.0, 0.95, 0.0], [0.42, 0.36, 0.68], w, 1);
            bx(out, e, [0.0, 1.22, 0.86], [0.25, 0.24, 0.22], w, 3);
            bx(out, e, [0.2, 1.5, 0.86], [0.05, 0.07, 0.05], 0xe6dcbe, 12);
            bx(out, e, [-0.2, 1.5, 0.86], [0.05, 0.07, 0.05], 0xe6dcbe, 12);
            bx(out, e, [0.0, 0.56, -0.25], [0.14, 0.06, 0.14], 0xe8a8a0, 12);
            for (lx, lz, ph) in [(0.25, 0.48, 1.0), (-0.25, 0.48, -1.0), (0.25, -0.48, -1.0), (-0.25, -0.48, 1.0)] {
                bx(out, e, [lx, 0.3, lz + sw * 0.25 * ph], [0.1, 0.3, 0.1], w, 1);
            }
        }
        EK::Skin if e.disg => {
            // a sheep, nearly: too long legs, too still a face, eyes that
            // catch the light
            let wool = 0xdcd6c8;
            bx(out, e, [0.0, 0.95, 0.0], [0.38, 0.32, 0.52], wool, 2);
            bx(out, e, [0.0, 1.14, 0.62], [0.17, 0.19, 0.17], 0x4a4440, 16);
            bx(out, e, [0.0, 1.32, 0.6], [0.19, 0.06, 0.15], wool, 2);
            for (lx, lz, ph) in [(0.2, 0.34, 1.0), (-0.2, 0.34, -1.0), (0.2, -0.34, -1.0), (-0.2, -0.34, 1.0)] {
                bx(out, e, [lx, 0.33, lz + sw * 0.22 * ph], [0.07, 0.33, 0.07], 0x3a322c, 12);
            }
        }
        EK::Sheep => {
            let wool = 0xe4e0d4;
            bx(out, e, [0.0, 0.85, 0.0], [0.38, 0.32, 0.52], wool, 2);
            bx(out, e, [0.0, 1.02, 0.62], [0.17, 0.19, 0.17], 0x5a544e, 4);
            bx(out, e, [0.0, 1.2, 0.6], [0.19, 0.06, 0.15], wool, 2);
            for (lx, lz, ph) in [(0.2, 0.34, 1.0), (-0.2, 0.34, -1.0), (0.2, -0.34, -1.0), (-0.2, -0.34, 1.0)] {
                bx(out, e, [lx, 0.27, lz + sw * 0.22 * ph], [0.08, 0.27, 0.08], 0x4a4440, 12);
            }
        }
        EK::Chicken => {
            let w = 0xf2f2ea;
            let peck = if e.walk == 0.0 && sinf(e.t * 1.7) > 0.8 { -0.08 } else { 0.0 };
            bx(out, e, [0.0, 0.38, 0.0], [0.18, 0.16, 0.22], w, 0);
            bx(out, e, [0.0, 0.62 + peck, 0.17], [0.1, 0.12, 0.09], w, 5);
            bx(out, e, [0.0, 0.6 + peck, 0.29], [0.05, 0.03, 0.04], 0xf0aa28, 12);
            bx(out, e, [0.0, 0.77 + peck, 0.17], [0.03, 0.04, 0.06], 0xd02020, 12);
            bx(out, e, [0.0, 0.52 + peck, 0.25], [0.025, 0.04, 0.02], 0xd02020, 12);
            bx(out, e, [0.2, 0.4, -0.02], [0.03, 0.12, 0.16], 0xe0e0d6, 0);
            bx(out, e, [-0.2, 0.4, -0.02], [0.03, 0.12, 0.16], 0xe0e0d6, 0);
            bx(out, e, [0.07, 0.11, sw * 0.12], [0.025, 0.11, 0.025], 0xe8c030, 12);
            bx(out, e, [-0.07, 0.11, -sw * 0.12], [0.025, 0.11, 0.025], 0xe8c030, 12);
        }
        EK::Zombie => {
            let skin = 0x60966a;
            bx(out, e, [0.13, 0.4, sw * 0.25], [0.12, 0.4, 0.12], 0x3c3c82, 0);
            bx(out, e, [-0.13, 0.4, -sw * 0.25], [0.12, 0.4, 0.12], 0x3c3c82, 0);
            bx(out, e, [0.0, 1.15, 0.0], [0.26, 0.35, 0.14], 0x32788c, 11);
            bx(out, e, [0.36, 1.38, 0.32 + sw * 0.08], [0.1, 0.1, 0.35], skin, 0);
            bx(out, e, [-0.36, 1.38, 0.32 - sw * 0.08], [0.1, 0.1, 0.35], skin, 0);
            bx(out, e, [0.0, 1.73, 0.0], [0.24, 0.24, 0.24], skin, 6);
        }
        EK::Skin => {
            let pale = 0xaa9a86;
            let fur = 0x463a30;
            let lean = 0.15;
            bx(out, e, [0.12, 0.6, sw * 0.45], [0.08, 0.6, 0.08], fur, 0);
            bx(out, e, [-0.12, 0.6, -sw * 0.45], [0.08, 0.6, 0.08], fur, 0);
            bx(out, e, [0.0, 1.55, lean], [0.2, 0.42, 0.13], pale, 14);
            bx(out, e, [0.0, 1.7, lean - 0.16], [0.24, 0.3, 0.05], fur, 0);
            bx(out, e, [0.3, 1.25, 0.1 - sw * 0.3], [0.07, 0.62, 0.07], pale, 0);
            bx(out, e, [-0.3, 1.25, 0.1 + sw * 0.3], [0.07, 0.62, 0.07], pale, 0);
            bx(out, e, [0.0, 2.2, lean + 0.14], [0.16, 0.2, 0.25], 0xd8ceb8, 7);
            for s in [1.0f32, -1.0] {
                bx(out, e, [0.13 * s, 2.52, lean + 0.05], [0.03, 0.13, 0.03], 0x5a4a3a, 12);
                bx(out, e, [0.22 * s, 2.6, lean + 0.05], [0.08, 0.025, 0.025], 0x5a4a3a, 12);
                bx(out, e, [0.28 * s, 2.68, lean + 0.05], [0.025, 0.06, 0.025], 0x5a4a3a, 12);
            }
        }
        EK::Boss => {
            // the giant: a zombie twice as big, with a crown of bones
            let skin = 0x4e7a54;
            let k = 1.7;
            let m = |v: [f32; 3]| [v[0] * k, v[1] * k, v[2] * k];
            bx(out, e, m([0.14, 0.4, sw * 0.2]), m([0.13, 0.4, 0.13]), 0x2c2c5a, 0);
            bx(out, e, m([-0.14, 0.4, -sw * 0.2]), m([0.13, 0.4, 0.13]), 0x2c2c5a, 0);
            bx(out, e, m([0.0, 1.15, 0.0]), m([0.3, 0.36, 0.17]), 0x3a2a22, 11);
            bx(out, e, m([0.4, 1.36, 0.3 + sw * 0.06]), m([0.11, 0.11, 0.36]), skin, 0);
            bx(out, e, m([-0.4, 1.36, 0.3 - sw * 0.06]), m([0.11, 0.11, 0.36]), skin, 0);
            bx(out, e, m([0.0, 1.74, 0.0]), m([0.25, 0.25, 0.25]), skin, 17);
            for (x, h) in [(-0.18, 0.08), (0.0, 0.12), (0.18, 0.08)] {
                bx(out, e, m([x, 2.06 + h * 0.5, 0.0]), m([0.04, h, 0.04]), 0xe8e0c8, 12);
            }
        }
        EK::Malle => {
            bx(out, e, [0.0, 0.45, 0.0], [0.27, 0.45, 0.2], 0x6a2a3a, 0);
            bx(out, e, [0.0, 1.15, 0.0], [0.25, 0.32, 0.15], 0xd8c8a0, 0);
            bx(out, e, [0.0, 0.85, 0.17], [0.2, 0.3, 0.02], 0xf0f0e8, 12);
            bx(out, e, [0.35, 1.12, 0.0], [0.09, 0.34, 0.09], 0xd8c8a0, 0);
            bx(out, e, [-0.35, 1.12, 0.0], [0.09, 0.34, 0.09], 0xd8c8a0, 0);
            bx(out, e, [0.0, 1.72, 0.0], [0.23, 0.23, 0.23], 0xecc0a0, 18);
            bx(out, e, [0.0, 1.9, -0.02], [0.26, 0.1, 0.26], 0xb02830, 12);
        }
        EK::Smith => {
            bx(out, e, [0.13, 0.4, 0.0], [0.13, 0.4, 0.13], 0x3a3430, 0);
            bx(out, e, [-0.13, 0.4, 0.0], [0.13, 0.4, 0.13], 0x3a3430, 0);
            bx(out, e, [0.0, 1.15, 0.0], [0.3, 0.37, 0.17], 0x8a4a2a, 0);
            bx(out, e, [0.0, 1.0, 0.18], [0.24, 0.42, 0.02], 0x4a3020, 12);
            bx(out, e, [0.4, 1.12, 0.0], [0.11, 0.36, 0.11], 0xd8a080, 0);
            bx(out, e, [-0.4, 1.12, 0.0], [0.11, 0.36, 0.11], 0xd8a080, 0);
            bx(out, e, [0.0, 1.73, 0.0], [0.24, 0.24, 0.24], 0xe0a888, 19);
            // the hammer
            bx(out, e, [0.42, 0.78, 0.12], [0.03, 0.18, 0.03], 0x6a4a2a, 12);
            bx(out, e, [0.42, 0.62, 0.12], [0.08, 0.05, 0.05], 0x505258, 12);
        }
        EK::Keeper => {
            bx(out, e, [0.12, 0.4, 0.0], [0.12, 0.4, 0.12], 0x5a4030, 0);
            bx(out, e, [-0.12, 0.4, 0.0], [0.12, 0.4, 0.12], 0x5a4030, 0);
            bx(out, e, [0.0, 1.15, 0.0], [0.26, 0.36, 0.15], 0x3a62a8, 15);
            bx(out, e, [0.36, 1.12, 0.0], [0.1, 0.36, 0.1], 0x3a62a8, 0);
            bx(out, e, [-0.36, 1.12, 0.0], [0.1, 0.36, 0.1], 0x3a62a8, 0);
            bx(out, e, [0.0, 1.73, 0.0], [0.24, 0.24, 0.24], 0xe8b896, 8);
            bx(out, e, [0.0, 2.0, 0.0], [0.27, 0.04, 0.27], 0x6a4a2a, 12);
            bx(out, e, [0.0, 2.08, 0.0], [0.17, 0.06, 0.17], 0x6a4a2a, 12);
        }
        EK::Dog => {
            let c = 0x8c5f37;
            let down = e.hp <= 0.0;
            let y = if down { -0.2 } else { 0.0 };
            bx(out, e, [0.0, 0.5 + y, 0.0], [0.16, 0.15, 0.36], c, 0);
            bx(out, e, [0.0, 0.68 + y, 0.42], [0.14, 0.13, 0.14], c, 9);
            bx(out, e, [0.0, 0.62 + y, 0.6], [0.07, 0.06, 0.06], 0x5a3a20, 12);
            bx(out, e, [0.1, 0.84 + y, 0.4], [0.04, 0.05, 0.03], 0x4a2e18, 12);
            bx(out, e, [-0.1, 0.84 + y, 0.4], [0.04, 0.05, 0.03], 0x4a2e18, 12);
            let wag = sinf(clock * 14.0) * 0.08;
            bx(out, e, [wag, 0.64 + y, -0.44], [0.03, 0.03, 0.12], c, 12);
            if !down {
                for (lx, lz, ph) in [(0.1, 0.24, 1.0), (-0.1, 0.24, -1.0), (0.1, -0.24, -1.0), (-0.1, -0.24, 1.0)] {
                    bx(out, e, [lx, 0.18, lz + sw * 0.2 * ph], [0.05, 0.18, 0.05], c, 0);
                }
            }
        }
        EK::Coin => {
            let bob = sinf(clock * 3.0 + e.a) * 0.05;
            bx(out, e, [0.0, 0.2 + bob, 0.0], [0.14, 0.14, 0.03], 0xf0c030, 10);
        }
    }
    if e.k.animal() && e.product {
        let y = e.k.size().1 + 0.35 + sinf(clock * 2.5) * 0.08;
        let (col, h) = match e.k {
            EK::Cow => (0xffffff, [0.08, 0.13, 0.08]),
            EK::Sheep => (0xf0ece0, [0.13, 0.1, 0.13]),
            _ => (0xf2e2c0, [0.07, 0.09, 0.07]),
        };
        out.push(Bx { c: [e.b.x, e.b.y + y, e.b.z], a: clock, h, col, pat: 13 });
    }
}

/// Pattern of a model box face at (u, v): (colour, emissive).
fn bpat(pat: u8, face: usize, u: f32, v: f32, col: u32) -> (u32, bool) {
    let (qx, qy) = ((u * 8.0) as i32, (v * 8.0) as i32);
    let front = face == 4;
    let inr = |a: f32, b: f32, x: f32| x >= a && x < b;
    let eyes = |v0: f32, v1: f32| inr(v0, v1, v) && (inr(0.14, 0.34, u) || inr(0.66, 0.86, u));
    match pat {
        0 => (var(col, (hash(qx, qy, face as u32) % 13) as i32 - 6), false),
        1 => {
            if hash(qx / 2 + face as i32 * 7, qy / 2, 3) % 3 == 0 {
                (0x26221f, false)
            } else {
                (col, false)
            }
        }
        2 => (var(col, (hash(qx, qy, face as u32 + 20) % 25) as i32 - 12), false),
        3 => {
            if front {
                if eyes(0.2, 0.4) {
                    (0x141414, false)
                } else if v > 0.6 {
                    if v > 0.74 && (inr(0.28, 0.4, u) || inr(0.6, 0.72, u)) {
                        (0x502828, false)
                    } else {
                        (0xe2aaa0, false)
                    }
                } else {
                    bpat(1, face, u, v, col)
                }
            } else {
                bpat(1, face, u, v, col)
            }
        }
        4 | 5 | 9 => {
            if front && eyes(if pat == 5 { 0.3 } else { 0.25 }, if pat == 5 { 0.46 } else { 0.42 }) {
                (0x101010, false)
            } else if front && pat == 9 && v > 0.55 && inr(0.35, 0.65, u) {
                (0x181010, false)
            } else {
                (var(col, (hash(qx, qy, 40) % 11) as i32 - 5), false)
            }
        }
        6 => {
            if front && (eyes(0.3, 0.52) || (inr(0.7, 0.82, v) && inr(0.28, 0.72, u))) {
                (0x142014, false)
            } else if face == 2 && hash(qx, qy, 41) % 2 == 0 {
                (0x3a5a30, false)
            } else {
                (var(col, (hash(qx, qy, 42) % 21) as i32 - 10), false)
            }
        }
        7 => {
            if front && eyes(0.22, 0.42) {
                (0xff3c28, true)
            } else if front && v > 0.62 {
                if inr(0.62, 0.7, v) && qx % 2 == 0 {
                    (0xe8e0d0, false)
                } else {
                    (0x30241c, false)
                }
            } else {
                (var(col, (hash(qx, qy, 43) % 17) as i32 - 8), false)
            }
        }
        8 => {
            if face == 2 || face == 5 || (v < 0.22 && face != 3) {
                (0x5a3c1e, false)
            } else if front && eyes(0.36, 0.5) {
                (0x283048, false)
            } else if front && inr(0.64, 0.72, v) && inr(0.24, 0.76, u) {
                (0x6a4424, false)
            } else {
                (col, false)
            }
        }
        10 => {
            if !(0.15..0.85).contains(&u) || !(0.15..0.85).contains(&v) {
                (0xb08818, true)
            } else if (inr(0.3, 0.42, u) && inr(0.25, 0.75, v)) || ((u - 0.42 - (0.5 - v).abs() * 0.5).abs() < 0.07 && inr(0.25, 0.75, v)) {
                (0xfff0a0, true)
            } else {
                (col, true)
            }
        }
        11 => {
            if hash(qx, qy, face as u32 + 9) % 6 == 0 {
                (0x60966a, false)
            } else {
                (var(col, (hash(qx, qy, 44) % 15) as i32 - 7), false)
            }
        }
        13 => (col, true),
        16 => {
            if front && eyes(0.3, 0.42) {
                (0xff3020, true)
            } else {
                (var(col, (hash(qx, qy, 46) % 9) as i32 - 4), false)
            }
        }
        17 => {
            if front && eyes(0.28, 0.46) {
                (0xffe040, true)
            } else if front && inr(0.66, 0.84, v) && inr(0.2, 0.8, u) {
                if qx % 2 == 0 {
                    (0xe8e0c8, false)
                } else {
                    (0x200a08, false)
                }
            } else {
                (var(col, (hash(qx, qy, 47) % 21) as i32 - 10), false)
            }
        }
        18 => {
            if face == 2 || face == 5 || (v < 0.3 && face != 3) {
                (0xb02830, false)
            } else if front && eyes(0.4, 0.52) {
                (0x30405a, false)
            } else if front && inr(0.7, 0.76, v) && inr(0.35, 0.65, u) {
                (0xb05050, false)
            } else {
                (col, false)
            }
        }
        19 => {
            if face == 2 || (v < 0.2 && face != 3) {
                (0x3a2a1c, false)
            } else if front && eyes(0.3, 0.42) {
                (0x202020, false)
            } else if front && v > 0.55 {
                (var(0x6a4428, (hash(qx, qy, 48) % 11) as i32 - 5), false)
            } else {
                (col, false)
            }
        }
        14 => {
            if front && qy % 2 == 0 && inr(0.2, 0.8, u) {
                (0x5a4a3c, false)
            } else {
                (var(col, (hash(qx, qy, 45) % 11) as i32 - 5), false)
            }
        }
        15 => {
            if front && inr(0.2, 0.8, u) && v > 0.15 {
                (0xece8e0, false)
            } else {
                (col, false)
            }
        }
        _ => (col, false),
    }
}

#[derive(Clone, Copy)]
struct V {
    x: f32,
    y: f32,
    w: f32,
    u: f32,
    v: f32,
}

struct Sh {
    pat: u8,
    face: usize,
    col: u32,
    br: f32,
    fogk: f32,
    fogc: u32,
    hurt: bool,
}

const FACES: [([usize; 4], usize); 6] = [([3, 7, 5, 1], 0), ([6, 2, 0, 4], 1), ([2, 3, 7, 6], 2), ([0, 1, 5, 4], 3), ([7, 6, 4, 5], 4), ([2, 3, 1, 0], 5)];

#[allow(clippy::too_many_arguments)]
fn draw_box(buf: &mut [u32], zb: &mut [f32], vw: i32, vh: i32, cam: &Cam, b: &Bx, br: f32, fogk: f32, fogc: u32, hurt: bool) {
    let (s, c) = (sinf(b.a), cosf(b.a));
    let r = [-s, 0.0, c];
    let f = [c, 0.0, s];
    let mut wc = [[0.0f32; 3]; 8];
    let mut cc = [[0.0f32; 3]; 8];
    for k in 0..8 {
        let sx = if k & 1 != 0 { b.h[0] } else { -b.h[0] };
        let sy = if k & 2 != 0 { b.h[1] } else { -b.h[1] };
        let sz = if k & 4 != 0 { b.h[2] } else { -b.h[2] };
        let p = [b.c[0] + r[0] * sx + f[0] * sz, b.c[1] + sy, b.c[2] + r[2] * sx + f[2] * sz];
        wc[k] = p;
        let q = [p[0] - cam.e[0], p[1] - cam.e[1], p[2] - cam.e[2]];
        cc[k] = [q[0] * cam.r[0] + q[1] * cam.r[1] + q[2] * cam.r[2], q[0] * cam.u[0] + q[1] * cam.u[1] + q[2] * cam.u[2], q[0] * cam.f[0] + q[1] * cam.f[1] + q[2] * cam.f[2]];
    }
    if cc.iter().all(|p| p[2] < 0.05) {
        return;
    }
    let normals = [r, [-r[0], 0.0, -r[2]], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], f, [-f[0], 0.0, -f[2]]];
    for (ci, face) in FACES.iter() {
        let n = normals[*face];
        let p0 = wc[ci[0]];
        let toward = n[0] * (p0[0] - cam.e[0]) + n[1] * (p0[1] - cam.e[1]) + n[2] * (p0[2] - cam.e[2]);
        if toward >= 0.0 {
            continue;
        }
        let fs = if n[1] > 0.5 {
            1.0
        } else if n[1] < -0.5 {
            0.55
        } else {
            0.66 + 0.14 * fabsf(n[0])
        };
        let uv = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        // clip against the near plane
        let mut poly: [[f32; 5]; 8] = [[0.0; 5]; 8];
        let mut np = 0;
        for k in 0..4 {
            let a = cc[ci[k]];
            let bq = cc[ci[(k + 1) % 4]];
            let (ua, ub) = (uv[k], uv[(k + 1) % 4]);
            let near = 0.05;
            if a[2] >= near {
                poly[np] = [a[0], a[1], a[2], ua.0, ua.1];
                np += 1;
            }
            if (a[2] >= near) != (bq[2] >= near) {
                let t = (near - a[2]) / (bq[2] - a[2]);
                poly[np] = [a[0] + (bq[0] - a[0]) * t, a[1] + (bq[1] - a[1]) * t, near, ua.0 + (ub.0 - ua.0) * t, ua.1 + (ub.1 - ua.1) * t];
                np += 1;
            }
        }
        if np < 3 {
            continue;
        }
        let mut vs = [V { x: 0.0, y: 0.0, w: 0.0, u: 0.0, v: 0.0 }; 8];
        for k in 0..np {
            let p = poly[k];
            let w = 1.0 / p[2];
            vs[k] = V { x: cam.cx + p[0] * w * cam.focal, y: cam.cy - p[1] * w * cam.focal, w, u: p[3] * w, v: p[4] * w };
        }
        let sh = Sh { pat: b.pat, face: *face, col: b.col, br: br * fs, fogk, fogc, hurt };
        for k in 1..np - 1 {
            tri(buf, zb, vw, vh, vs[0], vs[k], vs[k + 1], &sh);
        }
    }
}

fn tri(buf: &mut [u32], zb: &mut [f32], vw: i32, vh: i32, a: V, b: V, c: V, sh: &Sh) {
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if fabsf(area) < 1e-4 {
        return;
    }
    let (b, c, area) = if area < 0.0 { (c, b, -area) } else { (b, c, area) };
    let minx = (floorf(a.x.min(b.x).min(c.x)) as i32).max(0);
    let maxx = (a.x.max(b.x).max(c.x) as i32).min(vw - 1);
    let miny = (floorf(a.y.min(b.y).min(c.y)) as i32).max(0);
    let maxy = (a.y.max(b.y).max(c.y) as i32).min(vh - 1);
    if minx > maxx || miny > maxy {
        return;
    }
    let inv = 1.0 / area;
    for py in miny..=maxy {
        let fy = py as f32 + 0.5;
        for px in minx..=maxx {
            let fx = px as f32 + 0.5;
            let e0 = (c.x - b.x) * (fy - b.y) - (c.y - b.y) * (fx - b.x);
            let e1 = (a.x - c.x) * (fy - c.y) - (a.y - c.y) * (fx - c.x);
            let e2 = (b.x - a.x) * (fy - a.y) - (b.y - a.y) * (fx - a.x);
            if e0 < 0.0 || e1 < 0.0 || e2 < 0.0 {
                continue;
            }
            let (l0, l1, l2) = (e0 * inv, e1 * inv, e2 * inv);
            let w = l0 * a.w + l1 * b.w + l2 * c.w;
            let z = 1.0 / w;
            let i = (py * vw + px) as usize;
            if z >= zb[i] {
                continue;
            }
            let u = ((l0 * a.u + l1 * b.u + l2 * c.u) * z).clamp(0.0, 0.999);
            let v = ((l0 * a.v + l1 * b.v + l2 * c.v) * z).clamp(0.0, 0.999);
            let (mut col, em) = bpat(sh.pat, sh.face, u, v, sh.col);
            if sh.hurt {
                col = mix(col, 0xff2020, 130);
            }
            col = shade(col, ((if em { 1.0 } else { sh.br }) * 256.0) as u32);
            if sh.fogk > 0.0 {
                col = mix(col, sh.fogc, (sh.fogk * 255.0) as u32);
            }
            buf[i] = col;
            zb[i] = z;
        }
    }
}
