//! Alexi kalapüük: the picture and everything over it: the rod and the
//! line in Alex's hands, the panels, the bars of the fight, the echo
//! sounder, the map, the shop, the fish book, the title and other screens.

use super::render::{self, Cam, Env, Item, Sky, Xf};
use super::*;
use crate::gfx::{mix, Canvas, Size};


impl Lake {
    fn view(&self) -> ([f32; 3], f32, f32) {
        if self.st == St::Title {
            let (sx, sz) = self.w.shop;
            let yaw = -core::f32::consts::FRAC_PI_2 + sinf(self.clock * 0.04) * 0.7;
            ([sx - 10.0, 7.5, sz - 16.0], yaw, -0.1)
        } else {
            (self.eye(), self.yaw, self.pitch)
        }
    }

    pub(super) fn env(&self) -> Env {
        let sun = if self.st == St::Title { mesh::norm([-0.7, 0.16, -0.3]) } else { self.sun_dir() };
        let el = sun[1];
        let dl = sstep(-0.1, 0.18, el);
        let glow_k = sstep(0.34, 0.03, el) * sstep(-0.16, 0.0, el);
        let night = 1.0 - sstep(-0.12, 0.02, el);
        let mut zen = mixc(0x060a1a, 0x3a76cc, dl);
        let mut horc = mixc(0x0e1630, 0xaccbe6, dl);
        horc = mixc(horc, 0xf09a60, glow_k * 0.8);
        zen = mixc(zen, 0x5a4a8a, glow_k * 0.35);
        let mut tint = [1.0f32, 1.0, 1.0];
        let g = [1.14, 0.92, 0.74];
        let n = [0.62, 0.76, 1.15];
        for i in 0..3 {
            tint[i] = tint[i] + (g[i] - tint[i]) * glow_k;
            tint[i] = tint[i] + (n[i] - tint[i]) * night;
        }
        let moon = mesh::norm([-sun[0], (-sun[1]).max(0.0) * 0.6 + 0.35, -sun[2] - 0.3]);
        Env {
            sun,
            moon,
            sun_k: 0.8 * sstep(-0.02, 0.25, el),
            amb: 0.17 + 0.42 * dl,
            tint,
            zen,
            horc,
            glow_k,
            sun_c: mixc(0xfff6dc, 0xffb060, glow_k),
            night,
            cloud_c: mixc(mixc(0x2a2e3e, 0xf4f4f6, dl), 0xffb890, glow_k * 0.7),
            fogc: horc,
            fog_d: 300.0 + 140.0 * dl,
            maxd: 470.0,
            deep: mixc(0x061018, 0x1a4652, dl),
            bottom: mulc(0x8a7c58, 0.25 + 0.75 * dl),
            t: self.clock,
            wind: (self.clock * 0.35, self.clock * 0.12),
            wave: if self.in_boat && self.motor { 0.026 } else { 0.02 },
            lantern: if self.lantern && night > 0.3 && self.st != St::Title { 0.9 * night } else { 0.0 },
            fixed_light: false,
        }
    }

    /// Bring the sun's shadows up to date: a pass over the shadow grid
    /// takes a few frames (all at once after a jump in time).
    fn update_shadows(&mut self, sun: [f32; 3]) {
        if sun[1] < -0.02 {
            return;
        }
        let w = &mut self.w;
        let d = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs();
        let moved = d(sun, w.sh_sun);
        let jump = !w.sh_valid || moved > 0.2;
        if w.sh_row == 0 || jump {
            if w.sh_valid && moved < 0.015 {
                return;
            }
            w.sh_sun = sun;
            w.sh_row = 0;
        }
        let rows = if jump { SH_N } else { 24 };
        let (j0, j1) = (w.sh_row, (w.sh_row + rows).min(SH_N));
        let out = w.sh_next.as_mut_ptr() as usize;
        let s_sun = w.sh_sun;
        let wr: &World = w;
        let strip = 4;
        crate::sys::lend::par((j1 - j0).div_ceil(strip), &|i| {
            let a = j0 + i * strip;
            wr.shadow_rows(s_sun, out as *mut u8, a, (a + strip).min(j1));
        });
        if j1 >= SH_N {
            core::mem::swap(&mut w.sh, &mut w.sh_next);
            w.sh_row = 0;
            w.sh_valid = true;
        } else {
            w.sh_row = j1;
        }
    }

    fn render_view(&mut self) -> Option<(f32, f32, f32)> {
        let (e, yaw, pitch) = self.view();
        let cam = Cam::new(e, yaw, pitch, self.fr.w, self.fr.h);
        let env = self.env();
        let t0 = crate::arch::rdtsc();
        self.update_shadows(env.sun);
        let t1 = crate::arch::rdtsc();
        let sky = Sky { clouds: &self.clouds };
        let bob = self.boat_bob();
        let fp = self.fr.ptr();
        let (fw, fh) = (fp.w, fp.h);
        let lend = crate::sys::lend::par;
        // the land and the sky, strips of columns
        let cs = 8;
        {
            let (w, cam, env, sky) = (&self.w, &cam, &env, &sky);
            lend(((fw + cs - 1) / cs) as usize, &|i| {
                let c0 = i as i32 * cs;
                render::terrain(fp, w, cam, env, sky, c0, c0 + cs);
            });
        }
        let t2 = crate::arch::rdtsc();
        // things made of triangles
        let mut items: Vec<Item> = Vec::new();
        for o in self.w.objs.iter() {
            items.push(Item { m: &self.meshes[o.m], xf: Xf::new([o.x, o.y, o.z], o.yaw, 0.0, 0.0, 1.0), hide_under: false });
        }
        let bxf = Xf::new([self.bx, bob - 0.06, self.bz], self.byaw, 0.02 * sinf(self.clock * 1.3), 0.03 * sinf(self.clock * 1.1), 1.0);
        if self.motor {
            items.push(Item { m: &self.meshes[M_MOTOR], xf: Xf::new(bxf.p, self.byaw, 0.02 * sinf(self.clock * 1.3), 0.03 * sinf(self.clock * 1.1), 1.0), hide_under: true });
        }
        let rowing = self.in_boat && !self.motor;
        for side in [-1.0f32, 1.0] {
            let xf = if rowing {
                let s = 0.5 * sinf(self.brow);
                let pv = bxf.apply([-0.3, 0.56, side * 0.7]);
                let yaw = self.byaw + side * (core::f32::consts::FRAC_PI_2 - 0.2 + s);
                Xf::new(pv, yaw, -0.32 - 0.14 * cosf(self.brow), 0.0, 1.0)
            } else {
                Xf::new(bxf.apply([-1.0, 0.4, side * 0.3]), self.byaw + side * 0.05, 0.05, 0.0, 1.0)
            };
            items.push(Item { m: &self.meshes[M_OAR], xf, hide_under: true });
        }
        items.push(Item { m: &self.meshes[M_BOAT], xf: bxf, hide_under: true });
        let duck2 = self.meshes.len() - 1;
        for d in self.ducks.iter() {
            let y = 0.015 * sinf(self.clock * 2.0 + d.x);
            items.push(Item { m: &self.meshes[if d.male { M_DUCK } else { duck2 }], xf: Xf::new([d.x, y, d.z], d.yaw, 0.0, 0.0, 1.0), hide_under: true });
        }
        for j in self.jumps.iter() {
            let u = (j.t / 0.8).min(1.0);
            let p = [j.x + cosf(j.yaw) * u * 0.9, 0.75 * sinf(core::f32::consts::PI * u) - 0.05, j.z + sinf(j.yaw) * u * 0.9];
            items.push(Item { m: &self.fishm[j.sp], xf: Xf::new(p, j.yaw, (1.0 - 2.0 * u) * 1.1, 0.0, 0.32), hide_under: true });
        }
        let rs = 16;
        {
            let (w, cam, env, items) = (&self.w, &cam, &env, &items);
            lend(((fh + rs - 1) / rs) as usize, &|i| {
                let y0 = i as i32 * rs;
                for it in items.iter() {
                    render::mesh(fp, cam, env, Some(w), it, y0, y0 + rs);
                }
            });
        }
        drop(items);
        let t3 = crate::arch::rdtsc();
        self.bob_scr = None;
        if !matches!(self.fs, Fs::Idle | Fs::Charge) && self.st != St::Title {
            let float = !matches!(self.fs, Fs::Fly | Fs::Back);
            let fight = self.fs == Fs::Fight;
            let (top, bot) = if fight { (0x2a2a2a, 0x2a2a2a) } else { (0xe02020, 0xf4f4f4) };
            let rad = 0.05 * (fw as f32 / 520.0).max(1.0).min(1.6);
            self.bob_scr = render::ball(fp, &cam, [self.bp[0], self.bp[1] + 0.03, self.bp[2]], rad, top, bot, float);
            if fight {
                // the line goes into the water there
                self.bob_scr = cam.proj([self.bp[0], 0.0, self.bp[2]]).map(|p| (p.0, p.1));
            }
        }
        for d in self.drops.iter() {
            render::ball(fp, &cam, d.p, 0.025, 0xe8f0f4, 0xd0e0e8, false);
        }
        // the water, strips of columns (after all the land: it mirrors it)
        {
            let (w, cam, env, sky, rings, sin) = (&self.w, &cam, &env, &sky, &self.rings, &self.sin);
            lend(((fw + cs - 1) / cs) as usize, &|i| {
                let c0 = i as i32 * cs;
                render::water(fp, w, cam, env, sky, rings, sin, c0, c0 + cs);
            });
        }
        let t4 = crate::arch::rdtsc();
        let us = crate::time::tsc_hz() / 1_000_000;
        for (i, d) in [t1 - t0, t2 - t1, t3 - t2, t4 - t3].iter().enumerate() {
            self.prof[i] = (self.prof[i] * 7 + d / us) / 8;
        }
        if self.st == St::Catch {
            if let Some((sp, w, _, _)) = self.catch {
                let mut env2 = env.clone();
                env2.fixed_light = true;
                for z in self.fr.zb.iter_mut() {
                    *z = 1e9;
                }
                let len = length(sp, w);
                let dist = 0.5 + len * 0.85;
                let (fx, fz) = (cosf(yaw), sinf(yaw));
                let t = self.catch_t;
                let p = [e[0] + fx * dist, e[1] - 0.05 - len * 0.08 + 0.02 * sinf(t * 2.0), e[2] + fz * dist];
                let fyaw = yaw + core::f32::consts::FRAC_PI_2 + 0.35 * sinf(t * 1.1);
                let wig = 0.12 * sinf(t * 7.0) * (1.0 - (t * 0.3).min(0.8));
                let it = Item { m: &self.fishm[sp], xf: Xf::new(p, fyaw, wig + pitch * 0.5, 0.0, len), hide_under: false };
                render::mesh(fp, &cam, &env2, None, &it, 0, fh);
            }
        }
        // where the sun is on the frame, and how much of it shows
        if env.sun[1] > -0.03 && env.sun_k > 0.02 && env.night < 0.5 {
            let sp = [e[0] + env.sun[0] * 1000.0, e[1] + env.sun[1] * 1000.0, e[2] + env.sun[2] * 1000.0];
            if let Some((sx, sy, _)) = cam.proj(sp) {
                let mut vis = 0.0;
                let mut n = 0.0;
                for (ox, oy) in [(0, 0), (-3, 0), (3, 0), (0, -3), (0, 3)] {
                    let (x, y) = (sx as i32 + ox, sy as i32 + oy);
                    n += 1.0;
                    if x < 0 || y < 0 || x >= fw || y >= fh {
                        vis += 0.5;
                    } else if self.fr.kind[(y * fw + x) as usize] == render::KS {
                        vis += 1.0;
                    }
                }
                let off = ((sx - fw as f32 * 0.5).abs() / (fw as f32 * 0.9)).max((sy - fh as f32 * 0.5).abs() / (fh as f32 * 0.9));
                let k = vis / n * (1.0 - off).max(0.0) * env.sun_k * (0.45 + 0.6 * env.glow_k);
                if k > 0.01 {
                    return Some((sx, sy, k.min(0.8)));
                }
            }
        }
        None
    }

    pub(super) fn draw(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        self.cw = w;
        self.ch = h;
        // the picture's size: full, or smaller (scaled up smoothly) when
        // frames take too long; about 30 frames a second is the aim
        const QUAL: [f32; 8] = [1.0, 0.86, 0.74, 0.64, 0.55, 0.47, 0.4, 0.34];
        self.qual_t = self.qual_t.saturating_sub(1);
        if self.qual_t == 0 {
            if self.frame_ms > 36.0 && (self.scale as usize) < QUAL.len() - 1 {
                self.scale += 1;
                self.frame_ms = 28.0;
                self.qual_t = 12;
            } else if self.scale > 0 && {
                let (a, b) = (QUAL[self.scale as usize], QUAL[self.scale as usize - 1]);
                self.frame_ms * (b * b) / (a * a) < 31.0
            } {
                self.scale -= 1;
                self.frame_ms = 28.0;
                self.qual_t = 40;
            }
        }
        let q = QUAL[(self.scale as usize).min(QUAL.len() - 1)];
        let (vw, vh) = (((w as f32 * q) as i32).max(64), ((h as f32 * q) as i32).max(48));
        if vw != self.fr.w || vh != self.fr.h {
            self.fr = Frame::new(vw, vh);
        }
        let sun = self.render_view();
        let post = render::Post { sun, sun_c: mixc(self.env().sun_c, 0xfff0d0, 0.3), sat: 1.1, vignette: 0.32 };
        let tc = crate::arch::rdtsc();
        {
            let out = cv.px.as_mut_ptr() as usize;
            let (fr, post) = (&self.fr, &post);
            let rs = 16;
            crate::sys::lend::par(((h + rs - 1) / rs) as usize, &|i| {
                let y0 = i as i32 * rs;
                render::compose(fr, out as *mut u32, w, h, post, y0, y0 + rs);
            });
        }
        let us = crate::time::tsc_hz() / 1_000_000;
        self.prof[4] = (self.prof[4] * 7 + (crate::arch::rdtsc() - tc) / us) / 8;
        if Self::test_keys() {
            let p = self.prof;
            let t = format!("pilt {}x{}, {} ms (vari {} maa {} asjad {} vesi {} kokku {} us)", vw, vh, self.frame_ms as i32, p[0], p[1], p[2], p[3], p[4]);
            cv.text(10, h - 22, &t, 0xc0c4ce, Size::S16, false);
        }
        match self.st {
            St::Title => return self.draw_title(cv),
            St::Intro => return self.draw_intro(cv),
            St::Shop => {
                self.draw_status(cv);
                return self.draw_shop(cv);
            }
            St::Book => return self.draw_book(cv),
            St::Win => return self.draw_win(cv),
            _ => {}
        }
        if self.map {
            self.draw_map(cv);
        } else {
            if self.st != St::Catch {
                self.draw_rod(cv);
            }
            cv.fill(w / 2 - 1, h / 2 - 1, 3, 3, 0xf0f0f0);
            if self.st == St::Play {
                if let Some(t) = self.hint() {
                    let tw = Canvas::text_width(&t, Size::S16);
                    cv.text(w / 2 - tw / 2 + 1, h / 2 + 23, &t, 0, Size::S16, false);
                    cv.text(w / 2 - tw / 2, h / 2 + 22, &t, 0xffffff, Size::S16, false);
                }
            }
        }
        self.draw_status(cv);
        if self.sonar && (self.in_boat || matches!(self.fs, Fs::Wait | Fs::Bite | Fs::Fight)) && !self.map {
            self.draw_sonar(cv);
        }
        self.draw_fishing(cv);
        if self.msg_t > 0.0 && self.st != St::Catch {
            let y = h - 150;
            Self::center(cv, y, &self.msg.clone(), 0xffe890, Size::S16, true);
        }
        match self.st {
            St::Catch => self.draw_catch(cv),
            St::Paused => self.draw_pause(cv),
            _ => {}
        }
    }

    fn hint(&self) -> Option<String> {
        let dist = |a: (f32, f32)| sqrtf((a.0 - self.x).sq() + (a.1 - self.z).sq());
        if self.in_boat {
            if self.fs == Fs::Idle && self.bv.abs() < 0.3 {
                return Some(String::from("Hoia vasakut klahvi: viska õng   E: mine kaldale"));
            }
            return None;
        }
        if dist(self.w.ants) < 4.2 {
            return Some(String::from("Kalur Ants  -  E: pood (müü kalad, osta varustust)"));
        }
        if dist((self.bx, self.bz)) < 3.4 {
            return Some(String::from("Paat  -  E: istu paati"));
        }
        if dist((self.w.cabin.0, self.w.cabin.1 - 3.4)) < 3.0 {
            return Some(String::from("Kodu  -  E: maga / salvesta"));
        }
        None
    }

    fn draw_rod(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w as f32, cv.h as f32);
        let base = (w * 0.84, h * 1.04);
        let mut tip = (w * 0.63, h * 0.38);
        let mut bend = 12.0;
        let line = LINE_KG[self.line];
        let mut tr = 0.0;
        match self.fs {
            Fs::Charge => {
                let c = self.charge.min(1.0);
                tip = (tip.0 + (w * 0.93 - tip.0) * c, tip.1 + (h * 0.1 - tip.1) * c);
                bend = 14.0 + 10.0 * c;
            }
            Fs::Fight => {
                if let Some(hk) = self.hook.as_ref() {
                    tr = (hk.tension / line).min(1.3);
                    let dir = self.bob_scr.map(|p| ((p.0 * self.cw as f32 / self.fr.w.max(1) as f32 - tip.0) / w).clamp(-0.5, 0.5)).unwrap_or(0.0);
                    tip = (tip.0 + dir * 120.0 * tr, tip.1 + 70.0 * tr);
                    bend = 14.0 + 80.0 * tr;
                }
            }
            Fs::Bite => {
                tip.1 += 10.0 * sinf(self.clock * 30.0);
            }
            _ => {
                tip.1 += 3.0 * sinf(self.clock * 1.3);
            }
        }
        // a curve from the hand to the tip, bent away to the right
        let (dx, dy) = (tip.0 - base.0, tip.1 - base.1);
        let l = sqrtf(dx * dx + dy * dy).max(1.0);
        let (px, py) = (-dy / l, dx / l);
        let ctrl = ((base.0 + tip.0) * 0.5 - px * bend, (base.1 + tip.1) * 0.5 - py * bend);
        let col = [0xc8a860u32, 0x3a7a46, 0x2a2e34, 0x1e4a8a][self.rod];
        let n = 24;
        let mut prev = base;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let a = (1.0 - t) * (1.0 - t);
            let b = 2.0 * (1.0 - t) * t;
            let c = t * t;
            let p = (a * base.0 + b * ctrl.0 + c * tip.0, a * base.1 + b * ctrl.1 + c * tip.1);
            let th = (7.0 * (1.0 - t) + 2.0) as i32;
            for o in -th / 2..=th / 2 {
                let shade = if o < 0 { mix(col, 0xffffff, 50) } else { col };
                cv.line(prev.0 as i32 + o, prev.1 as i32, p.0 as i32 + o, p.1 as i32, shade);
            }
            if self.rod == 0 && k % 5 == 0 {
                cv.fill(p.0 as i32 - th / 2 - 1, p.1 as i32, th + 2, 2, 0x8a6a30);
            }
            prev = p;
        }
        // the reel and the hand
        let rp = (base.0 + (tip.0 - base.0) * 0.12 + 18.0, base.1 + (tip.1 - base.1) * 0.12);
        cv.circle(rp.0 as i32, rp.1 as i32, 17, 0x505660);
        cv.circle(rp.0 as i32, rp.1 as i32, 12, [0x8a8e96, 0xc0302a, 0xd0a020][self.reel]);
        cv.circle(rp.0 as i32, rp.1 as i32, 4, 0x303030);
        let sp = if self.mix.reel { self.clock * 18.0 } else { 0.6 };
        cv.line(rp.0 as i32, rp.1 as i32, (rp.0 + cosf(sp) * 15.0) as i32, (rp.1 + sinf(sp) * 15.0) as i32, 0x202020);
        let hx = (base.0 + (tip.0 - base.0) * 0.06) as i32;
        let hy = (base.1 + (tip.1 - base.1) * 0.06) as i32;
        cv.round_rect(hx - 26, hy - 16, 52, 40, 12, 0xd8a880);
        cv.round_rect(hx - 26, hy - 2, 52, 30, 10, 0x2a6a3a);
        // the line
        if let Some((bx, by)) = self.bob_scr {
            let s = self.cw as f32 / self.fr.w.max(1) as f32;
            let end = (bx * s, by * s);
            let sag = if self.fs == Fs::Fight { 30.0 * (1.0 - tr.min(1.0)) } else { 50.0 };
            let mid = ((tip.0 + end.0) * 0.5, (tip.1 + end.1) * 0.5 + sag);
            let mut prev = tip;
            for k in 1..=16 {
                let t = k as f32 / 16.0;
                let a = (1.0 - t) * (1.0 - t);
                let b = 2.0 * (1.0 - t) * t;
                let c = t * t;
                let p = (a * tip.0 + b * mid.0 + c * end.0, a * tip.1 + b * mid.1 + c * end.1);
                cv.line(prev.0 as i32, prev.1 as i32, p.0 as i32, p.1 as i32, if tr > 0.85 { 0xff9090 } else { 0xe6e6e0 });
                prev = p;
            }
        } else if matches!(self.fs, Fs::Idle | Fs::Charge) {
            cv.line(tip.0 as i32, tip.1 as i32, tip.0 as i32, tip.1 as i32 + 40, 0xe6e6e0);
            cv.circle(tip.0 as i32, tip.1 as i32 + 44, 5, 0xe02020);
            cv.fill(tip.0 as i32 - 4, tip.1 as i32 + 44, 9, 4, 0xf4f4f4);
        }
    }

    fn panel_text(cv: &mut Canvas, x: i32, y: i32, t: &str, c: u32) {
        cv.text(x + 1, y + 1, t, 0, Size::S16, true);
        cv.text(x, y, t, c, Size::S16, true);
    }

    fn draw_status(&self, cv: &mut Canvas) {
        let h = hour(self.tod);
        let (hh, mm) = (h as i32, ((h - (h as i32) as f32) * 60.0) as i32);
        let phase = match hour_bit(self.tod) {
            H_DAWN => "hommik",
            H_DAY => "päev",
            H_DUSK => "õhtu",
            _ => "öö",
        };
        let task = self.task_line();
        let pw = 330;
        let ph = if task.is_some() { 112 } else { 92 };
        cv.panel(10, 10, pw, ph, 8, 0x1a1e28, 0x3a4050);
        let (x, mut y) = (20, 18);
        Self::panel_text(cv, x, y, &format!("Päev {}   {:02}:{:02}   {}", self.day, hh, mm, phase), 0xf0f0f0);
        y += 22;
        cv.circle(x + 7, y + 8, 7, 0xe0b030);
        cv.circle(x + 7, y + 8, 4, 0xf0d060);
        Self::panel_text(cv, x + 20, y, &format!("{} kr", self.money), 0xffe070);
        let fb = format!("Kalakast: {}/{}", self.fish_box.len(), self.box_cap());
        Self::panel_text(cv, x + 120, y, &fb, if self.fish_box.len() >= self.box_cap() { 0xff8080 } else { 0xc8e8ff });
        y += 22;
        Self::panel_text(cv, x, y, &format!("Sööt: {} ({})   Q: vaheta", BAIT_NAMES[self.sel], self.bait[self.sel]), if self.bait[self.sel] > 0 { 0xd0f0b0 } else { 0xff9090 });
        y += 22;
        if let Some(t) = task {
            Self::panel_text(cv, x, y, &format!("Ants: {}", t), 0x9ce0ff);
        }
    }

    fn draw_fishing(&self, cv: &mut Canvas) {
        if self.st != St::Play || self.map {
            return;
        }
        let (w, h) = (cv.w, cv.h);
        let y = h - 110;
        match self.fs {
            Fs::Charge => {
                let c = self.charge.min(1.0);
                let bw = 300;
                cv.panel(w / 2 - bw / 2 - 4, y - 4, bw + 8, 30, 6, 0x1a1e28, 0x3a4050);
                let fill = (bw as f32 * c) as i32;
                cv.fill(w / 2 - bw / 2, y, fill, 22, mix(0x40c060, 0xffd040, (c * 255.0) as u32));
                let m = (3.0 + (0.15 + 0.85 * c) * ROD_RANGE[self.rod]) as i32;
                Self::center(cv, y + 3, &format!("Viske jõud: {} m  (lase lahti!)", m), 0xffffff, Size::S16, true);
            }
            Fs::Wait => {
                Self::center(cv, y, "Oota, kuni kork vee alla läheb...   (klõps: keri sisse)", 0xd0d8e0, Size::S16, false);
            }
            Fs::Bite => {
                let c = if (self.clock * 8.0) as i32 % 2 == 0 { 0xffe040 } else { 0xff5030 };
                Self::center(cv, y - 30, "NÄKKAB!  KLÕPSA!", c, Size::S32, true);
            }
            Fs::Fight => {
                if let Some(hk) = self.hook.as_ref() {
                    let line = LINE_KG[self.line];
                    let r = (hk.tension / line).clamp(0.0, 1.0);
                    let bw = 360;
                    let x0 = w / 2 - bw / 2;
                    cv.panel(x0 - 6, y - 30, bw + 12, 76, 8, 0x1a1e28, 0x3a4050);
                    cv.text(x0, y - 24, "Pinge", 0xf0f0f0, Size::S16, true);
                    let d = format!("Kala: {:.0} m", hk.d);
                    cv.text(x0 + bw - Canvas::text_width(&d, Size::S16), y - 24, &d, 0xc8e8ff, Size::S16, true);
                    cv.fill(x0, y, bw, 18, 0x30343e);
                    let col = if r < 0.6 { 0x40c060 } else if r < 0.85 { 0xf0c030 } else { 0xf03a2a };
                    cv.fill(x0, y, (bw as f32 * r) as i32, 18, col);
                    cv.fill(x0 + (bw as f32 * 0.85) as i32, y - 2, 2, 22, 0xffffff);
                    // the fish's strength
                    cv.fill(x0, y + 24, bw, 6, 0x30343e);
                    cv.fill(x0, y + 24, (bw as f32 * hk.sta) as i32, 6, 0x6aa0e0);
                    let tip = if r > 0.85 { ("LASE LAHTI!", 0xff6050) } else if self.reel >= 2 && r > 0.7 { ("Pidur laseb tamiili...", 0xf0c030) } else { ("Hoia klahvi all, et kerida", 0xd0d8e0) };
                    Self::center(cv, y + 36, tip.0, tip.1, Size::S16, true);
                    if hk.sp == BOSS {
                        Self::center(cv, y - 64, "VANA SÄGA!", 0xff7050, Size::S24, true);
                    }
                }
            }
            _ => {}
        }
    }

    fn draw_sonar(&self, cv: &mut Canvas) {
        let (pw, ph) = (220, 150);
        let (x0, y0) = (cv.w - pw - 10, 10);
        cv.panel(x0, y0, pw, ph, 8, 0x0a1a24, 0x2a5a6a);
        cv.text(x0 + 8, y0 + 4, "Kajalood", 0x8ae0f0, Size::S16, true);
        let (gx, gy, gw, gh) = (x0 + 8, y0 + 26, pw - 16, ph - 34);
        cv.fill(gx, gy, gw, gh, 0x0c2a3a);
        let n = self.sonar_hist.len();
        let maxd = 16.0;
        for (i, (d, fish)) in self.sonar_hist.iter().enumerate() {
            let x = gx + gw - (n - i) as i32 * 2;
            if x < gx {
                continue;
            }
            let bot = (gy as f32 + (*d / maxd).min(1.0) * gh as f32) as i32;
            cv.fill(x, bot, 2, gy + gh - bot, 0x8a6a3a);
            cv.fill(x, bot, 2, 2, 0xe0c080);
            for k in 0..*fish {
                let fy = gy + 6 + ((hash(i as i32, k as i32, 3) % 1000) as f32 / 1000.0 * (bot - gy - 10).max(1) as f32) as i32;
                if (i + k as usize * 3) % 7 == 0 {
                    cv.fill(x - 3, fy, 7, 3, 0xffe040);
                }
            }
        }
        if let Some((d, _)) = self.sonar_hist.last() {
            let t = format!("{:.1} m", d);
            cv.text(x0 + pw - 10 - Canvas::text_width(&t, Size::S16), y0 + 4, &t, 0xffffff, Size::S16, true);
        }
    }

    pub(super) fn update_sonar(&mut self, dt: f32) {
        if !self.sonar {
            return;
        }
        self.sonar_t -= dt;
        if self.sonar_t > 0.0 {
            return;
        }
        self.sonar_t = 0.12;
        let (x, z) = if matches!(self.fs, Fs::Wait | Fs::Bite | Fs::Fight) { (self.bp[0], self.bp[2]) } else if self.in_boat { (self.bx, self.bz) } else { return };
        let d = (-self.w.gnd_at(x, z)).max(0.0);
        let (_, tot) = self.spot_weights(x, z, None);
        let r = self.rnd();
        let fish = if r < (tot / 40.0).min(0.9) { 1 + (r * 4.0) as u8 } else { 0 };
        self.sonar_hist.push((d, fish));
        if self.sonar_hist.len() > 110 {
            self.sonar_hist.remove(0);
        }
    }

    fn draw_map(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        Self::dim(cv, 150);
        let size = ((h - 80).min(w - 40) / MAPI as i32 * MAPI as i32).max(MAPI as i32);
        let k = size / MAPI as i32;
        let (x0, y0) = (w / 2 - size / 2, 30);
        for j in 0..MAPI as i32 {
            for i in 0..MAPI as i32 {
                cv.fill(x0 + i * k, y0 + j * k, k, k, self.w.img[(j * MAPI as i32 + i) as usize]);
            }
        }
        let to = |x: f32, z: f32| (x0 + (x / SIZE * size as f32) as i32, y0 + (z / SIZE * size as f32) as i32);
        let goal = self.task_place();
        for (i, p) in self.w.places.iter().enumerate() {
            let (px, py) = to(p.x, p.z);
            let tw = Canvas::text_width(p.name, Size::S16);
            let blink = goal == Some(i) && (self.clock * 3.0) as i32 % 2 == 0;
            if goal == Some(i) {
                cv.panel(px - tw / 2 - 6, py - 12, tw + 12, 24, 6, if blink { 0x6a5a10 } else { 0x2a2a18 }, 0xffe040);
            }
            cv.text(px - tw / 2 + 1, py - 7, p.name, 0, Size::S16, true);
            cv.text(px - tw / 2, py - 8, p.name, if goal == Some(i) { 0xffe040 } else { 0xffffff }, Size::S16, true);
        }
        let (bx, by) = to(self.bx, self.bz);
        cv.fill(bx - 4, by - 2, 9, 5, 0xf0f0f0);
        let (ex, ez) = if self.in_boat { (self.bx, self.bz) } else { (self.x, self.z) };
        let (px, py) = to(ex, ez);
        cv.circle(px, py, 6, 0xffd030);
        cv.line(px, py, px + (cosf(self.yaw) * 14.0) as i32, py + (sinf(self.yaw) * 14.0) as i32, 0xffd030);
        Self::center(cv, y0 + size + 10, "Kaart   -   kollane: Alex, valge: paat   (Tab: sulge)", 0xe0e0e0, Size::S16, false);
    }

    pub(super) fn shop_rect(w: i32, h: i32) -> (i32, i32, i32, i32) {
        let pw = 760.min(w - 20);
        let ph = 560.min(h - 20);
        (w / 2 - pw / 2, h / 2 - ph / 2, pw, ph)
    }

    fn shop_row(w: i32, h: i32, k: usize, n: usize) -> (i32, i32, i32, i32) {
        let (px, py, pw, _) = Self::shop_rect(w, h);
        let half = (n + 1) / 2;
        let col = (k >= half) as i32;
        let row = if k >= half { k - half } else { k } as i32;
        let cw = (pw - 48) / 2;
        (px + 16 + col * (cw + 16), py + 74 + row * 34, cw, 30)
    }

    fn shop_buttons(w: i32, h: i32) -> [(i32, i32, i32, i32); 2] {
        let (px, py, pw, ph) = Self::shop_rect(w, h);
        let bw = (pw - 48) / 2;
        [(px + 16, py + ph - 56, bw, 40), (px + 32 + bw, py + ph - 56, bw, 40)]
    }

    pub(super) fn shop_hit(&self, x: i32, y: i32) -> Option<usize> {
        let (w, h) = (self.cw, self.ch);
        let n = self.wares().len();
        for k in 0..n {
            let (rx, ry, rw, rh) = Self::shop_row(w, h, k, n);
            if x >= rx && x < rx + rw && y >= ry && y < ry + rh {
                return Some(k);
            }
        }
        let b = Self::shop_buttons(w, h);
        for (i, r) in b.iter().enumerate() {
            if x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3 {
                return Some(n + i);
            }
        }
        None
    }

    fn draw_shop(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        Self::dim(cv, 120);
        let wares = self.wares();
        let n = wares.len();
        let (px, py, pw, ph) = Self::shop_rect(w, h);
        cv.panel(px, py, pw, ph, 12, 0x1e2028, 0x4a7aa0);
        cv.text(px + 16, py + 12, "Kalapood  -  kalur Ants", 0xffe8a0, Size::S24, true);
        let m = format!("{} kr", self.money);
        cv.text(px + pw - 20 - Canvas::text_width(&m, Size::S24), py + 12, &m, 0xffe070, Size::S24, true);
        cv.text(px + 16, py + 44, "Klõpsa, et osta (või nooled ja Enter). Esc: sulge.", 0x9098a8, Size::S16, false);
        for (k, (name, price)) in wares.iter().enumerate() {
            let (x, y, rw, rh) = Self::shop_row(w, h, k, n);
            let owned = self.owned(k);
            let afford = self.money >= *price;
            let sel = k == self.shop_sel;
            cv.round_rect(x, y, rw, rh, 5, if sel { 0x3a4258 } else { 0x272a33 });
            let c = if owned { 0x70d080 } else if afford { 0xf0f0f0 } else { 0x80848e };
            cv.text(x + 10, y + 6, name, c, Size::S16, sel);
            let p = if owned { String::from("olemas") } else { format!("{} kr", price) };
            let pc = if owned { 0x70d080 } else if afford { 0xffe070 } else { 0xa06060 };
            cv.text(x + rw - 10 - Canvas::text_width(&p, Size::S16), y + 6, &p, pc, Size::S16, true);
        }
        let b = Self::shop_buttons(w, h);
        let v = self.box_value();
        let sell = format!("Müü kõik kalad: {} tk  (+{} kr)", self.fish_box.len(), v);
        let sel = self.shop_sel == n;
        cv.round_rect(b[0].0, b[0].1, b[0].2, b[0].3, 6, if sel { 0x3a6a40 } else if v > 0 { 0x2a5030 } else { 0x2a2c33 });
        cv.text(b[0].0 + 12, b[0].1 + 11, &sell, 0xffffff, Size::S16, true);
        cv.round_rect(b[1].0, b[1].1, b[1].2, b[1].3, 6, if self.shop_sel == n + 1 { 0x5a3a48 } else { 0x44303a });
        let t = "Sulge (Esc)";
        cv.text(b[1].0 + b[1].2 / 2 - Canvas::text_width(t, Size::S16) / 2, b[1].1 + 11, t, 0xffffff, Size::S16, true);
        let gear = format!("Sul on: {}, {}, {}", ROD_NAMES[self.rod], REEL_NAMES[self.reel].to_lowercase(), LINE_NAMES[self.line].to_lowercase());
        cv.text(px + 16, b[0].1 - 84, &gear, 0xa8b0c0, Size::S16, false);
        if self.msg_t > 0.0 {
            let mut lines = Vec::new();
            Self::wrap(&self.msg, pw - 32, &mut lines);
            for (i, l) in lines.iter().take(2).enumerate() {
                cv.text(px + 16, b[0].1 - 30 + i as i32 * 18 - (lines.len().min(2) as i32 - 1) * 18, l, 0xffe080, Size::S16, true);
            }
        }
    }

    fn wrap(t: &str, w: i32, out: &mut Vec<String>) {
        let mut cur = String::new();
        for word in t.split(' ') {
            let try_s = if cur.is_empty() { String::from(word) } else { format!("{} {}", cur, word) };
            if Canvas::text_width(&try_s, Size::S16) > w && !cur.is_empty() {
                out.push(core::mem::take(&mut cur));
                cur = String::from(word);
            } else {
                cur = try_s;
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }

    /// A little side view of a fish for the book and the catch card.
    fn fish_icon(cv: &mut Canvas, sp: usize, cx: i32, cy: i32, len: i32, known: bool) {
        let l = &SPECIES[sp].look;
        if l.pat == 9 {
            let c = if known { 0x4a3628 } else { 0x202228 };
            cv.fill(cx - len / 3, cy, len * 2 / 3, len / 6, c);
            cv.fill(cx - len / 3, cy - len / 3, len / 5, len / 3, c);
            return;
        }
        let a = len as f32 * 0.42;
        let b = (len as f32 * l.hgt * 0.5).max(3.0);
        for dy in -(b as i32)..=(b as i32) {
            let v = dy as f32 / b;
            let half = a * sqrtf((1.0 - v * v).max(0.0));
            let c = if !known {
                0x202228
            } else if v < -0.3 {
                l.back
            } else if v < 0.4 {
                l.side
            } else {
                l.belly
            };
            cv.fill(cx - half as i32, cy + dy, (half * 2.0) as i32 + 1, 1, c);
            if known && l.pat == 1 && v < 0.3 {
                for k in 0..5 {
                    let x = cx - (a * 0.6) as i32 + k * (a * 0.3) as i32;
                    if (x - cx).abs() < half as i32 {
                        cv.fill(x, cy + dy, 3, 1, mix(l.side, 0, 140));
                    }
                }
            }
        }
        let tc = if known { l.fin } else { 0x202228 };
        let tx = cx - a as i32;
        for k in 0..(len / 5) {
            let hh = k * 2 / 3 + 1;
            cv.fill(tx - k, cy - hh, 1, hh * 2, tc);
        }
        if known {
            cv.circle(cx + (a * 0.72) as i32, cy - (b * 0.2) as i32, 2, 0x101010);
        }
    }

    fn draw_book(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        Self::dim(cv, 170);
        Self::center(cv, 16, "Kalaraamat", 0xffe8a0, Size::S32, true);
        let (cols, cwd, chh) = (4, ((w - 60) / 4).min(240), 150.min((h - 110) / 3));
        let x0 = w / 2 - (cols * cwd + (cols - 1) * 10) / 2;
        for sp in 0..NBOOK {
            let (cx, cy) = (x0 + (sp as i32 % cols) * (cwd + 10), 64 + (sp as i32 / cols) * (chh + 10));
            let (n, best) = self.book[sp];
            let known = n > 0;
            cv.panel(cx, cy, cwd, chh, 8, 0x1e2230, if known { 0x5a8a5a } else { 0x3a3e4a });
            Self::fish_icon(cv, sp, cx + cwd / 2, cy + 40, (cwd as f32 * 0.55) as i32, known);
            let name = if known { SPECIES[sp].name } else { "???" };
            cv.text(cx + 10, cy + 72, name, if sp == BOSS { 0xff9070 } else { 0xffffff }, Size::S16, true);
            if known {
                cv.text(cx + 10, cy + 92, &format!("Püütud: {}", n), 0xc8d0e0, Size::S16, false);
                cv.text(cx + 10, cy + 110, &format!("Rekord: {:.2} kg", best), 0xffe070, Size::S16, false);
            } else {
                let mut lines = Vec::new();
                Self::wrap(SPECIES[sp].tip, cwd - 20, &mut lines);
                for (i, l) in lines.iter().take(3).enumerate() {
                    cv.text(cx + 10, cy + 92 + i as i32 * 17, l, 0x8a92a4, Size::S16, false);
                }
            }
        }
        let caught = (0..NBOOK).filter(|i| self.book[*i].0 > 0).count();
        Self::center(cv, h - 30, &format!("Liike püütud: {} / {}   Vanu saapaid: {}   (K või Esc: sulge)", caught, NBOOK, self.junk), 0xd0d4e0, Size::S16, false);
    }

    fn draw_catch(&self, cv: &mut Canvas) {
        let Some((sp, w, new, rec)) = self.catch else { return };
        let (cw, ch) = (cv.w, cv.h);
        let (pw, ph) = (560.min(cw - 20), 132);
        let (x0, y0) = (cw / 2 - pw / 2, ch - ph - 16);
        cv.panel(x0, y0, pw, ph, 10, 0x1a1e28, if sp == BOSS { 0xff7050 } else { 0x5a8ac0 });
        let s = &SPECIES[sp];
        cv.text(x0 + 16, y0 + 10, s.name, 0xffffff, Size::S32, true);
        if sp == JUNK {
            cv.text(x0 + 16, y0 + 52, "Keegi on vana saapa järve visanud!", 0xd0d4e0, Size::S16, false);
            cv.text(x0 + 16, y0 + 100, "E või klõps: viska prügikasti", 0xffd060, Size::S16, true);
            return;
        }
        let len = length(sp, w) * 100.0;
        cv.text(x0 + 16, y0 + 52, &format!("{:.2} kg    {:.0} cm    {} kr", w, len, value(sp, w)), 0xffe070, Size::S20, true);
        let flag = if sp == BOSS {
            "JÄRVE KUNINGAS!"
        } else if new {
            "UUS LIIK kalaraamatus!"
        } else if rec {
            "UUS REKORD!"
        } else {
            ""
        };
        if !flag.is_empty() {
            let c = if (self.clock * 4.0) as i32 % 2 == 0 { 0x80ff80 } else { 0xffff80 };
            cv.text(x0 + pw - 16 - Canvas::text_width(flag, Size::S20), y0 + 14, flag, c, Size::S20, true);
        }
        let full = self.fish_box.len() >= self.box_cap();
        let keep = if full { "Kast on täis!  R: lase vabaks" } else { "E / klõps: pane kasti     R / parem klõps: lase vabaks" };
        cv.text(x0 + 16, y0 + 100, keep, if full { 0xff9090 } else { 0xffd060 }, Size::S16, true);
    }

    const CONTROLS: [&'static str; 6] = [
        "Hiir: vaata ringi     W A S D: kõnni (paadis: sõua ja pööra)     Shift: jookse",
        "Vasak klahv või F: hoia all ja lase lahti = viska; kork vee all = klõpsa",
        "Kala konksus: hoia all = keri, lase lahti, kui pinge on punane",
        "Parem klahv või E: paat, pood, uks     Q või ratas: vaheta sööta",
        "Tab: kaart     K: kalaraamat     Esc: paus (ja hiir vabaks)",
        "Kodus magamine ja iga hommik salvestavad mängu",
    ];

    fn draw_title(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        Self::dim(cv, 70);
        let k = if w >= 900 { 3 } else { 2 };
        Self::big_text(cv, h / 9, "ALEXI KALAPÜÜK", 0x8ad8ff, k);
        let y = h / 9 + (Size::S32.height() + 4) * k + 12;
        Self::center(cv, y, "Püüa kalu, müü need Antsule ja osta parem varustus!", 0xf0f0f0, Size::S20, true);
        for (i, l) in Self::CONTROLS.iter().enumerate() {
            Self::center(cv, y + 46 + i as i32 * 22, l, 0xe0e4f0, Size::S16, false);
        }
        let y2 = y + 46 + Self::CONTROLS.len() as i32 * 22 + 24;
        let blink = (self.clock * 2.0) as i32 % 2 == 0;
        if let Some(d) = self.save_info {
            if blink {
                Self::center(cv, y2, &format!("Enter: jätka mängu (päev {})", d), 0xffd060, Size::S24, true);
            }
            Self::center(cv, y2 + 40, "N: uus mäng (salvestatud mäng kaob hommikul)", 0x90e0ff, Size::S20, true);
        } else if blink {
            Self::center(cv, y2, "Enter: uus mäng", 0xffd060, Size::S24, true);
        }
    }

    fn draw_intro(&self, cv: &mut Canvas) {
        let h = cv.h;
        Self::dim(cv, 170);
        let lines = [
            ("Alex sai vanaisalt suvemaja suure metsajärve ääres.", 0xffffff),
            ("Paadisilla kõrval ootab vanaisa vana sõudepaat.", 0xffffff),
            ("Kalur Ants poes ostab kalu ja müüb sööta, õngi ja muud varustust.", 0xffffff),
            ("Igal kalal on oma koht, sügavus, sööt ja kellaaeg: vaata kalaraamatut (K).", 0xc8e8ff),
            ("Räägitakse, et Sügava augu põhjas elab hiiglaslik Vana Säga...", 0xff9a80),
            ("Kas Alexist saab järve kuningas?", 0x90ff90),
        ];
        for (i, (t, c)) in lines.iter().enumerate() {
            Self::center(cv, h / 5 + i as i32 * 34, t, *c, Size::S20, true);
        }
        if (self.clock * 2.0) as i32 % 2 == 0 {
            Self::center(cv, h / 5 + lines.len() as i32 * 34 + 40, "Enter: alusta", 0xffd060, Size::S24, true);
        }
    }

    fn draw_pause(&self, cv: &mut Canvas) {
        let h = cv.h;
        Self::dim(cv, 140);
        Self::center(cv, h / 4, "PAUS", 0xffffff, Size::S32, true);
        for (i, l) in Self::CONTROLS.iter().enumerate() {
            Self::center(cv, h / 4 + 56 + i as i32 * 22, l, 0xc8ccd8, Size::S16, false);
        }
        let y = h / 4 + 70 + Self::CONTROLS.len() as i32 * 22;
        Self::center(cv, y, "Esc: jätka     Q: menüüsse (salvestab)", 0xffd060, Size::S16, true);
        let done = self.task.min(tasks::TASKS.len());
        let line = match self.task_line() {
            Some(t) => format!("Antsu ülesanded: {} / {} tehtud.  Praegu: {}", done, tasks::TASKS.len(), t),
            None => format!("Antsu ülesanded: kõik {} tehtud!", tasks::TASKS.len()),
        };
        Self::center(cv, y + 40, &line, 0x9ce0ff, Size::S16, false);
        let gear = format!("{}, {}, {}", ROD_NAMES[self.rod], REEL_NAMES[self.reel].to_lowercase(), LINE_NAMES[self.line].to_lowercase());
        Self::center(cv, y + 64, &gear, 0xc8ccd8, Size::S16, false);
    }

    fn draw_win(&self, cv: &mut Canvas) {
        let h = cv.h;
        Self::dim(cv, 150);
        let k = if cv.w >= 900 { 2 } else { 1 };
        Self::big_text(cv, h / 5, "JÄRVE KUNINGAS!", 0xffd040, k);
        let y = h / 5 + (Size::S32.height() + 4) * k + 30;
        Self::center(cv, y, "Alex püüdis Vana Säga, järve suurima kala!", 0xffffff, Size::S24, true);
        Self::center(cv, y + 40, "Kogu küla tuli vaatama. Ants maksab sulle 1000 kr.", 0xc8e8ff, Size::S20, true);
        Self::center(cv, y + 90, "Enter: püüa edasi", 0xffd060, Size::S20, true);
    }

    pub(super) fn center(cv: &mut Canvas, y: i32, t: &str, c: u32, size: Size, bold: bool) {
        let x = cv.w / 2 - Canvas::text_width(t, size) / 2;
        cv.text(x + 2, y + 2, t, 0x000000, size, bold);
        cv.text(x, y, t, c, size, bold);
    }

    /// Big text: drawn at 32 px, scaled up `k` times.
    fn big_text(cv: &mut Canvas, y: i32, t: &str, c: u32, k: i32) {
        let tw = Canvas::text_width(t, Size::S32) + 4;
        let th = Size::S32.height() + 4;
        let mut tmp = Canvas::new(tw as u32, th as u32);
        tmp.clear(0);
        tmp.text(2, 2, t, c, Size::S32, true);
        let x0 = cv.w / 2 - tw * k / 2;
        for sy in 0..th * k {
            let dy = y + sy;
            if dy < 0 || dy >= cv.h {
                continue;
            }
            for sx in 0..tw * k {
                let dx = x0 + sx;
                if dx < 0 || dx >= cv.w {
                    continue;
                }
                let v = tmp.px[((sy / k) * tw + sx / k) as usize];
                if v != 0 {
                    if dy + k < cv.h && dx + k < cv.w {
                        let j = ((dy + k) * cv.w + dx + k) as usize;
                        cv.px[j] = mix(cv.px[j], 0, 160);
                    }
                    cv.px[(dy * cv.w + dx) as usize] = v;
                }
            }
        }
    }

    fn dim(cv: &mut Canvas, a: u32) {
        for v in cv.px.iter_mut() {
            *v = mix(*v, 0x000000, a);
        }
    }
}
