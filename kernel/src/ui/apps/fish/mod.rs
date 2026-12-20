//! Alexi kalapüük ("Alex's fishing"): a first-person fishing game in
//! Estonian. Alex has a summer cabin by a big forest lake and his
//! grandfather's old rowing boat. He fishes from the shore, the docks or
//! the boat, sells the catch to fisherman Ants at the fish shop and buys
//! better gear: rods, reels, line, baits and lures, a bigger fish box, an
//! outboard motor, an echo sounder, a lantern. Twelve kinds of catch
//! (and an old boot) want different places, depths, baits and hours. Ants
//! gives tasks; the last one is the king of the lake, the giant catfish
//! Vana Säga in the deep hole, at night.
//!
//! Fishing: hold the left button (or F) to swing, let go to cast. When
//! the bobber goes under, click. Then hold to reel in, and let go when
//! the fish pulls hard, or the line breaks (the tension bar shows it).
//!
//! The view is drawn by `render` (a height-map land, triangle models,
//! mirroring water); everything is made by code, every sound synthesized.

mod hud;
mod mesh;
mod render;
mod save;
mod sound;
mod species;
mod tasks;
mod world;

use crate::hw::keyboard::{self, Key, KeyEvent};
use crate::ui::shell::Outcome;
use crate::ui::Surface;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use libm::{atan2f, cosf, sinf, sqrtf};
use mesh::Mesh;
use render::{Frame, Ring};
use species::*;
use world::*;

/// A day lasts 12 minutes.
const DAY_LEN: f32 = 720.0;
const EYE: f32 = 1.62;

// HID usages of keys read while held
const U_W: u8 = 0x1a;
const U_A: u8 = 0x04;
const U_S: u8 = 0x16;
const U_D: u8 = 0x07;
const U_F: u8 = 0x09;
const U_SPACE: u8 = 0x2c;
const U_SHIFT: u8 = 0xe1;
const U_RIGHT: u8 = 0x4f;
const U_LEFT: u8 = 0x50;
const U_DOWN: u8 = 0x51;
const U_UP: u8 = 0x52;

const A_FWD: usize = 0;
const A_BACK: usize = 1;
const A_SL: usize = 2;
const A_SR: usize = 3;
const A_TL: usize = 4;
const A_TR: usize = 5;
const A_USE: usize = 6;
const A_JUMP: usize = 7;

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    Title,
    Intro,
    Play,
    Paused,
    Shop,
    Catch,
    Book,
    Win,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fs {
    Idle,
    Charge,
    Fly,
    Wait,
    Bite,
    Fight,
    Back,
}

struct Hook {
    sp: usize,
    w: f32,
    d: f32,
    base: f32,
    ang: f32,
    sta: f32,
    burst: f32,
    burst_to: f32,
    burst_t: f32,
    tension: f32,
    over: f32,
    seed: f32,
}

struct Duck {
    x: f32,
    z: f32,
    yaw: f32,
    male: bool,
    turn_t: f32,
    quack_t: f32,
    flee: bool,
}

struct Jump {
    x: f32,
    z: f32,
    yaw: f32,
    t: f32,
    sp: usize,
}

struct Drop {
    p: [f32; 3],
    v: [f32; 3],
    life: f32,
}

pub struct Lake {
    w: World,
    meshes: Vec<Mesh>,
    fishm: Vec<Mesh>,
    clouds: Vec<u8>,
    sin: Vec<f32>,
    fr: Frame,
    scale: i32,
    qual_t: u32,
    prof: [u64; 6],
    frame_ms: f32,
    cw: i32,
    ch: i32,
    st: St,
    focus: bool,
    last: u64,
    clock: f32,
    rng: u32,
    // Alex
    x: f32,
    z: f32,
    y: f32,
    vy: f32,
    yaw: f32,
    pitch: f32,
    bob: f32,
    step_t: f32,
    in_boat: bool,
    bx: f32,
    bz: f32,
    byaw: f32,
    bv: f32,
    brow: f32,
    row_s: bool,
    // time
    day: u32,
    tod: f32,
    // things
    money: i32,
    rod: usize,
    reel: usize,
    line: usize,
    cooler: usize,
    motor: bool,
    sonar: bool,
    lantern: bool,
    bait: [i32; NB],
    sel: usize,
    fish_box: Vec<(u8, f32)>,
    book: [(u32, f32); NBOOK],
    junk: u32,
    task: usize,
    task_n: i32,
    kinds_caught: u32,
    // fishing
    fs: Fs,
    charge: f32,
    bp: [f32; 3],
    bvel: [f32; 3],
    cast_d: f32,
    wait: f32,
    nib: f32,
    nib_t: f32,
    bite_t: f32,
    quiet_t: f32,
    hook: Option<Hook>,
    catch: Option<(usize, f32, bool, bool)>,
    catch_t: f32,
    rings: Vec<Ring>,
    drops: Vec<Drop>,
    ducks: Vec<Duck>,
    jumps: Vec<Jump>,
    jump_t: f32,
    sonar_hist: Vec<(f32, u8)>,
    sonar_t: f32,
    // screen
    msg: String,
    msg_t: f32,
    shop_sel: usize,
    map: bool,
    save_info: Option<u32>,
    mix: sound::Mixer,
    mouse_l: bool,
    mouse_prev: u8,
    pulse: [u64; 8],
    bob_scr: Option<(f32, f32)>,
    won: bool,
    tp: usize,
}

impl Lake {
    pub fn new() -> Lake {
        let w = World::generate();
        let meshes = mesh::build(&w);
        let fishm = SPECIES.iter().map(|s| mesh::fish(&s.look)).collect();
        let mut clouds = vec![0u8; render::CLOUD_N * render::CLOUD_N];
        let n = render::CLOUD_N;
        for j in 0..n {
            for i in 0..n {
                // tileable noise: wrap the lattice
                let mut v = 0.0;
                let mut a = 0.5;
                let mut nn = 0.0;
                for o in 0..5u32 {
                    let per = 8 << o;
                    let (x, z) = (i as f32 * per as f32 / n as f32, j as f32 * per as f32 / n as f32);
                    let (xi, zi) = (x as i32, z as i32);
                    let (fx, fz) = (x - xi as f32, z - zi as f32);
                    let (ux, uz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
                    let r = |a: i32, b: i32| rnd(a.rem_euclid(per), b.rem_euclid(per), 900 + o);
                    let s = r(xi, zi) + (r(xi + 1, zi) - r(xi, zi)) * ux;
                    let t = r(xi, zi + 1) + (r(xi + 1, zi + 1) - r(xi, zi + 1)) * ux;
                    v += a * (s + (t - s) * uz);
                    nn += a;
                    a *= 0.5;
                }
                clouds[j * n + i] = (v / nn * 255.0) as u8;
            }
        }
        let sin = (0..1024).map(|i| sinf(i as f32 / 1024.0 * core::f32::consts::TAU)).collect();
        let mut g = Lake {
            meshes,
            fishm,
            clouds,
            sin,
            fr: Frame::new(1, 1),
            scale: 2,
            qual_t: 0,
            prof: [0; 6],
            frame_ms: 20.0,
            cw: 0,
            ch: 0,
            st: St::Title,
            focus: false,
            last: 0,
            clock: 0.0,
            rng: 0x9e37_79b9 ^ crate::time::uptime_ms() as u32,
            x: 0.0,
            z: 0.0,
            y: 0.0,
            vy: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            bob: 0.0,
            step_t: 0.0,
            in_boat: false,
            bx: 0.0,
            bz: 0.0,
            byaw: 0.0,
            bv: 0.0,
            brow: 0.0,
            row_s: false,
            day: 1,
            tod: 0.1,
            money: 20,
            rod: 0,
            reel: 0,
            line: 0,
            cooler: 0,
            motor: false,
            sonar: false,
            lantern: false,
            bait: [15, 0, 0, 0, 0],
            sel: B_WORM,
            fish_box: Vec::new(),
            book: [(0, 0.0); NBOOK],
            junk: 0,
            task: 0,
            task_n: 0,
            kinds_caught: 0,
            fs: Fs::Idle,
            charge: 0.0,
            bp: [0.0; 3],
            bvel: [0.0; 3],
            cast_d: 0.0,
            wait: 0.0,
            nib: 0.0,
            nib_t: 0.0,
            bite_t: 0.0,
            quiet_t: 0.0,
            hook: None,
            catch: None,
            catch_t: 0.0,
            rings: Vec::new(),
            drops: Vec::new(),
            ducks: Vec::new(),
            jumps: Vec::new(),
            jump_t: 5.0,
            sonar_hist: Vec::new(),
            sonar_t: 0.0,
            msg: String::new(),
            msg_t: 0.0,
            shop_sel: 0,
            map: false,
            save_info: save::exists(),
            mix: sound::Mixer::new(),
            mouse_l: false,
            mouse_prev: 0,
            pulse: [0; 8],
            bob_scr: None,
            won: false,
            tp: usize::MAX,
            w,
        };
        for (i, d) in g.w.decks.clone().iter().enumerate() {
            g.w.objs.push(Obj { m: M_DOCK0 + i, x: (d.x0 + d.x1) * 0.5, y: 0.0, z: (d.z0 + d.z1) * 0.5, yaw: 0.0 });
        }
        g.new_game();
        g
    }

    fn new_game(&mut self) {
        let (sx, sz, syaw) = self.w.start;
        self.x = sx;
        self.z = sz;
        self.y = self.w.walk_h(sx, sz).unwrap_or(1.0);
        self.yaw = syaw;
        self.pitch = -0.05;
        let (bx, bz, byaw) = self.w.boat0;
        self.bx = bx;
        self.bz = bz;
        self.byaw = byaw;
        self.bv = 0.0;
        self.in_boat = false;
        self.day = 1;
        self.tod = 0.12;
        self.money = 20;
        self.rod = 0;
        self.reel = 0;
        self.line = 0;
        self.cooler = 0;
        self.motor = false;
        self.sonar = false;
        self.lantern = false;
        self.bait = [15, 0, 0, 0, 0];
        self.sel = B_WORM;
        self.fish_box.clear();
        self.book = [(0, 0.0); NBOOK];
        self.junk = 0;
        self.task = 0;
        self.task_n = 0;
        self.won = false;
        self.reset_fishing();
        self.spawn_ducks();
    }

    fn reset_fishing(&mut self) {
        self.fs = Fs::Idle;
        self.hook = None;
        self.catch = None;
        self.charge = 0.0;
        self.rings.clear();
        self.drops.clear();
        self.mix.reel = false;
    }

    fn spawn_ducks(&mut self) {
        self.ducks.clear();
        let spots = [self.w.place(P_BAY), (self.w.shop.0 - 25.0, self.w.shop.1 - 30.0), self.w.place(P_ISL2)];
        for (k, s) in spots.iter().enumerate() {
            for j in 0..3 {
                for t in 0..30 {
                    let a = self.rnd() * core::f32::consts::TAU;
                    let r = 6.0 + self.rnd() * 25.0;
                    let (x, z) = (s.0 + cosf(a) * r, s.1 + sinf(a) * r);
                    if self.w.gnd_at(x, z) < -0.5 && self.w.top_at(x, z) < 0.0 {
                        let (yaw, q) = (self.rnd() * 6.28, 5.0 + self.rnd() * 20.0);
                        self.ducks.push(Duck { x, z, yaw, male: (j + k) % 2 == 0, turn_t: 0.0, quack_t: q, flee: false });
                        break;
                    }
                    let _ = t;
                }
            }
        }
    }

    fn rnd(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    fn sfx(&mut self, i: usize) {
        self.mix.play(i, 1.0);
    }

    fn sfx_at(&mut self, i: usize, x: f32, z: f32) {
        let d = sqrtf((x - self.x).sq() + (z - self.z).sq());
        let v = (1.0 - d / 70.0).clamp(0.0, 1.0);
        if v > 0.02 {
            self.mix.play(i, v);
        }
    }

    fn say(&mut self, m: &str) {
        self.msg = String::from(m);
        self.msg_t = (3.0 + m.chars().count() as f32 / 22.0).min(9.0);
    }

    fn test_keys() -> bool {
        crate::sys::config::get("fish_test").as_deref() == Some("on")
    }

    fn mouse_turn() -> Option<f32> {
        match crate::sys::config::get("game_mouse").as_deref() {
            Some("off") => None,
            Some(v) => Some(0.0006 * v.parse::<f32>().unwrap_or(5.0).clamp(1.0, 10.0)),
            None => Some(0.003),
        }
    }

    fn held(&self, usages: &[u8], action: usize, now: u64) -> bool {
        usages.iter().any(|u| keyboard::held(*u)) || now < self.pulse[action] + 160
    }

    /// 0 at night, 1 by day.
    fn daylight(&self) -> f32 {
        let el = self.sun_dir()[1];
        sstep(-0.1, 0.18, el)
    }

    /// Summer: the sun rises at 4:30 and sets at 22:00.
    fn sun_dir(&self) -> [f32; 3] {
        let h = hour(self.tod);
        let a = (h - 4.5) / 17.5 * core::f32::consts::PI;
        mesh::norm([cosf(a), sinf(a) * 0.78, 0.35 * sinf(a).max(-0.3) + 0.12])
    }

    fn night(&self) -> bool {
        hour_bit(self.tod) == H_NIGHT
    }

    fn box_cap(&self) -> usize {
        COOLER[self.cooler]
    }

    fn eye(&self) -> [f32; 3] {
        if self.in_boat {
            let b = self.boat_bob();
            [self.bx - cosf(self.byaw) * 0.35, 0.95 + b, self.bz - sinf(self.byaw) * 0.35]
        } else {
            [self.x, self.y + EYE + sinf(self.bob) * 0.035, self.z]
        }
    }

    fn boat_bob(&self) -> f32 {
        0.03 * sinf(self.clock * 1.7) + 0.015 * sinf(self.clock * 2.9 + 1.0)
    }

    /// Where the rod's tip is.
    fn tip(&self) -> [f32; 3] {
        let e = self.eye();
        let (fx, fz) = (cosf(self.yaw), sinf(self.yaw));
        [e[0] + fx * 1.4 - fz * 0.3, e[1] + 0.9, e[2] + fz * 1.4 + fx * 0.3]
    }

    // --- the world ticking ---

    fn update(&mut self, dt: f32, now: u64) {
        self.clock += dt;
        self.msg_t -= dt;
        let active = self.focus && matches!(self.st, St::Play | St::Shop | St::Catch | St::Book | St::Win | St::Title | St::Intro);
        self.mix.day = self.daylight();
        self.mix.motor = if self.in_boat && self.motor && self.st == St::Play { (0.25 + self.bv.abs() / 7.0).min(1.0) } else { 0.0 };
        self.mix.reel = self.st == St::Play && self.fs == Fs::Fight && self.reeling(now) || self.fs == Fs::Back;
        self.mix.pump(active);
        if self.st == St::Title {
            self.yaw += dt * 0.05;
            self.update_scenery(dt);
            return;
        }
        if !matches!(self.st, St::Play | St::Catch) {
            return;
        }
        let old = hour(self.tod);
        self.tod += dt / DAY_LEN;
        if self.tod >= 1.0 {
            self.tod -= 1.0;
            self.day += 1;
        }
        let h = hour(self.tod);
        if old < 6.0 && h >= 6.0 && self.st == St::Play {
            self.morning();
        }
        if self.st == St::Play {
            self.update_move(dt, now);
            self.update_fishing(dt, now);
            self.update_sonar(dt);
        } else {
            self.catch_t += dt;
        }
        self.update_scenery(dt);
        self.task_check();
    }

    fn morning(&mut self) {
        match save::write(&save::save(self)) {
            Ok(()) => self.say(&format!("Tere hommikust! Päev {}. (Mäng salvestatud)", self.day)),
            Err(_) => self.say(&format!("Tere hommikust! Päev {}.", self.day)),
        }
    }

    fn update_scenery(&mut self, dt: f32) {
        for r in self.rings.iter_mut() {
            r.r += r.v * dt;
            r.a -= dt * 0.7;
        }
        self.rings.retain(|r| r.a > 0.0);
        for d in self.drops.iter_mut() {
            d.v[1] -= 9.8 * dt;
            d.p[0] += d.v[0] * dt;
            d.p[1] += d.v[1] * dt;
            d.p[2] += d.v[2] * dt;
            d.life -= dt;
        }
        self.drops.retain(|d| d.life > 0.0 && d.p[1] > -0.1);
        // ducks paddle about, away from Alex
        let (ex, ez) = if self.in_boat { (self.bx, self.bz) } else { (self.x, self.z) };
        let mut quack = None;
        for i in 0..self.ducks.len() {
            let r1 = self.rnd();
            let r2 = self.rnd();
            let d = &mut self.ducks[i];
            let (ddx, ddz) = (d.x - ex, d.z - ez);
            let dist = sqrtf(ddx * ddx + ddz * ddz);
            d.flee = dist < 9.0;
            let speed = if d.flee { 1.6 } else { 0.35 };
            if d.flee {
                let away = atan2f(ddz, ddx);
                let mut diff = away - d.yaw;
                while diff > core::f32::consts::PI {
                    diff -= core::f32::consts::TAU;
                }
                while diff < -core::f32::consts::PI {
                    diff += core::f32::consts::TAU;
                }
                d.yaw += diff.clamp(-3.0 * dt, 3.0 * dt);
            } else {
                d.turn_t -= dt;
                if d.turn_t < 0.0 {
                    d.turn_t = 2.0 + r1 * 5.0;
                    d.yaw += (r2 - 0.5) * 2.0;
                }
            }
            let (nx, nz) = (d.x + cosf(d.yaw) * speed * dt, d.z + sinf(d.yaw) * speed * dt);
            let k = World::idx(nx, nz);
            if self.w.gnd[k] < -0.35 && self.w.top[k] < 0.0 {
                d.x = nx;
                d.z = nz;
            } else {
                d.yaw += 2.0 + r1;
            }
            d.quack_t -= dt * if d.flee { 4.0 } else { 1.0 };
            if d.quack_t < 0.0 {
                d.quack_t = 12.0 + r2 * 30.0;
                quack = Some((d.x, d.z));
            }
        }
        if let Some((x, z)) = quack {
            if self.st == St::Play {
                self.sfx_at(sound::QUACK, x, z);
            }
        }
        // fish jumping where fish are
        for j in self.jumps.iter_mut() {
            j.t += dt;
        }
        let mut splash = Vec::new();
        for j in self.jumps.iter() {
            if j.t > 0.8 && j.t - dt <= 0.8 {
                splash.push((j.x + cosf(j.yaw) * 0.9, j.z + sinf(j.yaw) * 0.9));
            }
        }
        for (x, z) in splash {
            self.ring(x, z, 0.6);
        }
        self.jumps.retain(|j| j.t < 1.2);
        self.jump_t -= dt;
        if self.jump_t < 0.0 && self.st != St::Title {
            self.jump_t = 5.0 + self.rnd() * 9.0;
            let mut best = (0.0, 0.0, 0.0, 0usize);
            for _ in 0..4 {
                let a = self.yaw + (self.rnd() - 0.5) * 1.6;
                let r = 15.0 + self.rnd() * 60.0;
                let (x, z) = (ex + cosf(a) * r, ez + sinf(a) * r);
                if self.w.gnd_at(x, z) > -1.0 || self.w.top_at(x, z) > 0.0 {
                    continue;
                }
                let (ws, tot) = self.spot_weights(x, z, None);
                if tot > best.2 {
                    let mut sp = 0;
                    for (i, v) in ws.iter().enumerate() {
                        if *v > ws[sp] && i != JUNK && i != BOSS {
                            sp = i;
                        }
                    }
                    best = (x, z, tot, sp);
                }
            }
            if best.2 > 0.0 {
                let yaw = self.rnd() * 6.28;
                self.jumps.push(Jump { x: best.0, z: best.1, yaw, t: 0.0, sp: best.3 });
                self.ring(best.0, best.1, 0.5);
                if self.st == St::Play {
                    self.sfx_at(sound::SPLASH, best.0, best.1);
                }
            }
        }
    }

    fn ring(&mut self, x: f32, z: f32, a: f32) {
        if self.rings.len() < 12 {
            self.rings.push(Ring { x, z, r: 0.05, a, v: 0.55 });
        }
    }

    fn splash(&mut self, p: [f32; 3], n: usize, v: f32) {
        for _ in 0..n {
            let a = self.rnd() * 6.28;
            let s = v * (0.3 + self.rnd());
            let up = v * (1.0 + self.rnd() * 1.5);
            if self.drops.len() < 80 {
                self.drops.push(Drop { p: [p[0], 0.02, p[2]], v: [cosf(a) * s, up, sinf(a) * s], life: 1.2 });
            }
        }
    }

    // --- moving ---

    fn update_move(&mut self, dt: f32, now: u64) {
        let fwd = self.held(&[U_W, U_UP], A_FWD, now) as i32 - self.held(&[U_S, U_DOWN], A_BACK, now) as i32;
        let side = self.held(&[U_D], A_SR, now) as i32 - self.held(&[U_A], A_SL, now) as i32;
        let turn = self.held(&[U_RIGHT], A_TR, now) as i32 - self.held(&[U_LEFT], A_TL, now) as i32;
        self.yaw += turn as f32 * 1.9 * dt;
        let fighting = self.fs == Fs::Fight;
        if self.in_boat {
            let (acc, maxv) = if self.motor { (3.2, 7.0) } else { (1.5, 2.6) };
            let fwd = if fighting { 0 } else { fwd };
            self.bv += fwd as f32 * acc * dt;
            self.bv -= self.bv * if self.motor { 0.45 } else { 0.6 } * dt;
            self.bv = self.bv.clamp(-maxv * 0.5, maxv);
            let rate = (0.55 + self.bv.abs() * 0.12) * side as f32 * if fighting { 0.4 } else { 1.0 };
            self.byaw += rate * dt;
            self.yaw += rate * dt;
            if fwd != 0 && !self.motor {
                self.brow += dt * 2.6;
                let s = sinf(self.brow) > 0.0;
                if s && !self.row_s {
                    self.sfx(sound::ROW);
                    let (x, z) = (self.bx + cosf(self.byaw) * -0.3, self.bz + sinf(self.byaw) * -0.3);
                    let (rx, rz) = (-sinf(self.byaw) * 2.2, cosf(self.byaw) * 2.2);
                    self.ring(x + rx, z + rz, 0.4);
                    self.ring(x - rx, z - rz, 0.4);
                }
                self.row_s = s;
            }
            let (c, s) = (cosf(self.byaw), sinf(self.byaw));
            let (nx, nz) = (self.bx + c * self.bv * dt, self.bz + s * self.bv * dt);
            if self.boat_ok(self.bx, self.bz, nx, nz) {
                self.bx = nx;
                self.bz = nz;
            } else {
                if self.bv.abs() > 1.5 {
                    self.say("Põmm! Paat sõitis vastu kallast.");
                    self.sfx(sound::STEP);
                }
                self.bv = -self.bv * 0.2;
            }
            if self.bv.abs() > 1.0 && self.rnd() < dt * 3.0 {
                let (x, z) = (self.bx - c * 1.9, self.bz - s * 1.9);
                self.ring(x, z, 0.35);
            }
            if self.motor && fwd != 0 && self.rnd() < dt * 20.0 {
                self.splash([self.bx - c * 2.0, 0.0, self.bz - s * 2.0], 1, 1.0);
            }
            return;
        }
        let run = keyboard::held(U_SHIFT);
        let speed = if fighting { 1.2 } else if run { 5.5 } else { 3.3 };
        let (c, s) = (cosf(self.yaw), sinf(self.yaw));
        let mut mx = c * fwd as f32 + -s * side as f32;
        let mut mz = s * fwd as f32 + c * side as f32;
        let l = sqrtf(mx * mx + mz * mz);
        if l > 0.0 {
            mx = mx / l * speed * dt;
            mz = mz / l * speed * dt;
            self.bob += dt * if run { 11.0 } else { 8.0 };
        }
        let try_to = |me: &Lake, x: f32, z: f32| -> Option<f32> {
            let h = me.w.walk_h(x, z)?;
            if h > me.y + 0.65 {
                None
            } else {
                Some(h)
            }
        };
        if l > 0.0 {
            if try_to(self, self.x + mx, self.z + mz).is_some() {
                self.x += mx;
                self.z += mz;
            } else if try_to(self, self.x + mx, self.z).is_some() {
                self.x += mx;
            } else if try_to(self, self.x, self.z + mz).is_some() {
                self.z += mz;
            }
            self.step_t -= dt;
            if self.step_t < 0.0 && self.on_deck() {
                self.step_t = if run { 0.3 } else { 0.42 };
                self.sfx(sound::STEP);
            }
        }
        let gh = self.w.walk_h(self.x, self.z).unwrap_or(self.y);
        if self.held(&[U_SPACE], A_JUMP, now) && self.y <= gh + 0.01 {
            self.vy = 4.6;
        }
        self.vy -= 14.0 * dt;
        self.y += self.vy * dt;
        if self.y <= gh {
            self.y = gh;
            self.vy = 0.0;
        }
    }

    /// How badly the hull at (x, z) touches land: the blocked points of
    /// the bow, the middle and the stern, and how shallow they are.
    fn hull(&self, x: f32, z: f32) -> (u32, f32) {
        let (c, s) = (cosf(self.byaw), sinf(self.byaw));
        let mut n = 0;
        let mut g = 0.0;
        for o in [-1.7f32, 0.0, 1.8] {
            let (px, pz) = (x + c * o, z + s * o);
            if !self.w.boat_free(px, pz) {
                n += 1;
            }
            g += self.w.gnd_at(px, pz);
        }
        (n, g)
    }

    /// May the boat move from (x0, z0) to (x1, z1)? Always into open
    /// water, and when it is stuck already, in any way that does not make
    /// it worse (so it can back off, turn away or slide along the shore).
    fn boat_ok(&self, x0: f32, z0: f32, x1: f32, z1: f32) -> bool {
        let (n1, g1) = self.hull(x1, z1);
        if n1 == 0 {
            return true;
        }
        let (n0, g0) = self.hull(x0, z0);
        n1 < n0 || n1 == n0 && g1 < g0 - 1e-4
    }

    fn on_deck(&self) -> bool {
        self.w.decks.iter().any(|d| d.has(self.x, self.z, 0.0))
    }

    fn board(&mut self) {
        self.in_boat = true;
        self.bv = 0.0;
        self.yaw = self.byaw;
        self.pitch = -0.1;
        self.reset_fishing();
        self.say("Sa istusid paati. W ja S: sõua, A ja D: pööra. E: mine kaldale.");
    }

    fn leave_boat(&mut self) -> bool {
        let e = self.eye();
        for r in [1.2f32, 1.8, 2.4, 3.0, 3.6] {
            for k in 0..16 {
                let a = self.yaw + k as f32 / 16.0 * core::f32::consts::TAU;
                let (x, z) = (e[0] + cosf(a) * r, e[2] + sinf(a) * r);
                if let Some(h) = self.w.walk_h(x, z) {
                    if h > -0.35 {
                        self.in_boat = false;
                        self.x = x;
                        self.z = z;
                        self.y = h;
                        self.vy = 0.0;
                        self.bv = 0.0;
                        self.reset_fishing();
                        return true;
                    }
                }
            }
        }
        false
    }

    // --- fishing ---

    fn reeling(&self, now: u64) -> bool {
        self.mouse_l || self.held(&[U_F], A_USE, now)
    }

    /// How much each kind wants to bite here (and the sum). `bait`: the
    /// bait on the hook (None: any, for the echo sounder and jumps).
    fn spot_weights(&self, x: f32, z: f32, bait: Option<usize>) -> ([f32; 12], f32) {
        let mut ws = [0.0f32; 12];
        let depth = -self.w.gnd_at(x, z);
        if depth < 0.25 {
            return (ws, 0.0);
        }
        let hb = hour_bit(self.tod);
        let (ci, cj) = ((x / CELL) as i32, (z / CELL) as i32);
        let mut reeds = false;
        let mut rocks = false;
        let mut river = false;
        let mut j = -16;
        while j <= 16 {
            let mut i = -16;
            while i <= 16 {
                let (a, b) = (ci + i, cj + j);
                if a >= 0 && b >= 0 && (a as usize) < N && (b as usize) < N {
                    let f = self.w.flag[b as usize * N + a as usize];
                    reeds |= f & F_REED != 0;
                    rocks |= f & F_ROCK != 0 && i.abs() < 12 && j.abs() < 12;
                    river |= f & F_RIVER != 0;
                }
                i += 2;
            }
            j += 2;
        }
        rocks |= self.w.near_place(P_ROCKS, x, z, 50.0);
        let hole = self.w.near_place(P_HOLE, x, z, 34.0);
        river |= self.w.near_place(P_RIVER, x, z, 14.0);
        let mut tot = 0.0;
        for (i, s) in SPECIES.iter().enumerate() {
            let mut v = s.rare;
            if i == BOSS {
                v = if hole && depth > 11.0 && self.book[BOSS].0 == 0 { 1.0 } else { 0.0 };
            }
            let (d0, d1) = s.depth;
            if depth < d0 - 1.5 || depth > d1 + 1.5 {
                v = 0.0;
            } else if depth < d0 || depth > d1 {
                v *= 0.25;
            }
            if s.hours & hb == 0 {
                v = 0.0;
            }
            if let Some(b) = bait {
                if s.baits & (1 << b) == 0 {
                    v = 0.0;
                }
            }
            let here = match s.at {
                AT_REEDS => reeds,
                AT_ROCKS => rocks,
                AT_HOLE => hole,
                AT_RIVER => river,
                _ => false,
            };
            if here {
                v *= s.at_k;
            } else if s.at == AT_RIVER {
                v *= 0.03;
            }
            ws[i] = v;
            tot += v;
        }
        (ws, tot)
    }

    fn start_cast(&mut self) {
        if self.bait[self.sel] <= 0 {
            self.say(&format!("Sul pole sööta: {}. Vali teine Q-ga või osta poest.", BAIT_NAMES[self.sel]));
            self.sfx(sound::NO);
            return;
        }
        if self.fish_box.len() >= self.box_cap() {
            self.say("Kalakast on täis! Müü kalad Antsule poes.");
        }
        self.fs = Fs::Charge;
        self.charge = 0.0;
    }

    fn cast(&mut self) {
        let p = 0.15 + 0.85 * self.charge.min(1.0);
        let dist = 3.0 + p * ROD_RANGE[self.rod];
        let t = self.tip();
        let e = self.eye();
        let (fx, fz) = (cosf(self.yaw), sinf(self.yaw));
        let (tx, tz) = (e[0] + fx * dist, e[2] + fz * dist);
        let time = 0.55 + dist / 45.0;
        self.bp = t;
        self.bvel = [(tx - t[0]) / time, (0.0 - t[1] + 0.5 * 9.8 * time * time) / time, (tz - t[2]) / time];
        self.fs = Fs::Fly;
        self.sfx(sound::CAST);
    }

    fn new_wait(&mut self) {
        let (_, tot) = self.spot_weights(self.bp[0], self.bp[2], Some(self.sel));
        if tot <= 0.0 {
            self.wait = 1e9;
        } else {
            let mean = 3.0 + 36.0 / (1.0 + tot);
            let r = self.rnd().max(0.02);
            self.wait = (-libm::logf(r) * mean).clamp(1.5, 60.0);
        }
        self.nib_t = 1.0 + self.rnd() * 3.0;
        self.quiet_t = 0.0;
    }

    fn pick_fish(&mut self) -> Option<(usize, f32)> {
        let (ws, tot) = self.spot_weights(self.bp[0], self.bp[2], Some(self.sel));
        if tot <= 0.0 {
            return None;
        }
        let mut r = self.rnd() * tot;
        let mut sp = 0;
        for (i, v) in ws.iter().enumerate() {
            if *v <= 0.0 {
                continue;
            }
            sp = i;
            if r < *v {
                break;
            }
            r -= *v;
        }
        let s = &SPECIES[sp];
        let g = (self.rnd() + self.rnd() + self.rnd() - 1.5) * 1.15;
        let mut w = s.w.1 * libm::expf(g * 0.5);
        if self.rnd() < 0.04 {
            w = s.w.1 * 2.0 + self.rnd() * (s.w.2 - s.w.1 * 2.0).max(0.0);
        }
        Some((sp, w.clamp(s.w.0, s.w.2)))
    }

    fn update_fishing(&mut self, dt: f32, now: u64) {
        let hold = self.reeling(now);
        let e = self.eye();
        match self.fs {
            Fs::Idle => {}
            Fs::Charge => {
                self.charge += dt / 1.1;
                if !hold {
                    self.cast();
                }
            }
            Fs::Fly => {
                self.bvel[1] -= 9.8 * dt;
                for i in 0..3 {
                    self.bp[i] += self.bvel[i] * dt;
                }
                let g = self.w.gnd_at(self.bp[0], self.bp[2]);
                let top = self.w.top_at(self.bp[0], self.bp[2]);
                if self.bp[1] <= top.max(0.0) {
                    if g > -0.2 || top > 0.3 {
                        self.bp[1] = top.max(0.0);
                        self.say("Õngekonks jäi maale. Viska vee peale!");
                        self.fs = Fs::Back;
                    } else {
                        self.bp[1] = 0.0;
                        self.fs = Fs::Wait;
                        self.cast_d = sqrtf((self.bp[0] - e[0]).sq() + (self.bp[2] - e[2]).sq());
                        self.ring(self.bp[0], self.bp[2], 0.8);
                        self.sfx(sound::PLOP);
                        self.new_wait();
                    }
                }
            }
            Fs::Wait => {
                self.bp[1] = 0.012 * sinf(self.clock * 2.2);
                self.wait -= dt;
                self.quiet_t += dt;
                self.nib_t -= dt;
                if self.nib_t < 0.0 && self.wait < 1e8 {
                    self.nib_t = 1.5 + self.rnd() * 4.0;
                    self.nib = 0.25;
                    self.ring(self.bp[0], self.bp[2], 0.35);
                }
                if self.nib > 0.0 {
                    self.nib -= dt;
                    self.bp[1] -= 0.035;
                }
                if self.quiet_t > 25.0 && self.quiet_t - dt <= 25.0 {
                    if self.wait > 1e8 {
                        self.say(&format!("Siin ei näka. Proovi mujal, teisel ajal või teise söödaga ({} praegu).", BAIT_NAMES[self.sel]));
                    } else {
                        self.say("Kannatust... kalad on siin, aga ei võta veel.");
                    }
                }
                if self.wait <= 0.0 {
                    if let Some(f) = self.pick_fish() {
                        self.fs = Fs::Bite;
                        self.bite_t = if f.0 == BOSS { 1.6 } else { 1.25 };
                        self.hook = Some(Hook {
                            sp: f.0,
                            w: f.1,
                            d: 0.0,
                            base: 0.0,
                            ang: 0.0,
                            sta: 1.0,
                            burst: 0.8,
                            burst_to: 1.0,
                            burst_t: 0.0,
                            tension: 0.0,
                            over: 0.0,
                            seed: self.rnd() * 6.0,
                        });
                        self.ring(self.bp[0], self.bp[2], 0.9);
                        self.splash(self.bp, 4, 0.8);
                        self.sfx(sound::BITE);
                    } else {
                        self.wait = 1e9;
                    }
                }
            }
            Fs::Bite => {
                self.bp[1] = -0.14;
                self.bite_t -= dt;
                if self.bite_t <= 0.0 {
                    let lost = !LURE[self.sel] && self.rnd() < 0.5;
                    if lost {
                        self.bait[self.sel] = (self.bait[self.sel] - 1).max(0);
                        self.say("Kala sõi sööda ära ja läks! Klõpsa kiiremini, kui kork vee alla läheb.");
                    } else {
                        self.say("Kala läks ära. Järgmine kord klõpsa kohe, kui kork vee alla tõmmatakse!");
                    }
                    self.hook = None;
                    if self.bait[self.sel] > 0 {
                        self.fs = Fs::Wait;
                        self.new_wait();
                    } else {
                        self.fs = Fs::Back;
                    }
                }
            }
            Fs::Fight => self.update_fight(dt, hold, e),
            Fs::Back => {
                let t = self.tip();
                let d = [t[0] - self.bp[0], t[1] - self.bp[1], t[2] - self.bp[2]];
                let l = sqrtf(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
                if l < 1.0 {
                    self.fs = Fs::Idle;
                } else {
                    let s = (22.0 * dt / l).min(1.0);
                    for i in 0..3 {
                        self.bp[i] += d[i] * s;
                    }
                }
            }
        }
        // walking off with the line out reels it in
        if matches!(self.fs, Fs::Wait | Fs::Bite) {
            let d = sqrtf((self.bp[0] - e[0]).sq() + (self.bp[2] - e[2]).sq());
            if d > self.cast_d + 10.0 {
                self.fs = Fs::Back;
                self.hook = None;
            }
        }
    }

    fn hook_fish(&mut self) {
        let e = self.eye();
        if let Some(h) = self.hook.as_mut() {
            h.d = sqrtf((self.bp[0] - e[0]).sq() + (self.bp[2] - e[2]).sq());
            h.base = atan2f(self.bp[2] - e[2], self.bp[0] - e[0]);
        }
        if !LURE[self.sel] {
            self.bait[self.sel] = (self.bait[self.sel] - 1).max(0);
        }
        self.fs = Fs::Fight;
        let sp = self.hook.as_ref().map(|h| h.sp).unwrap_or(0);
        if sp == BOSS {
            self.say("Midagi HIIGLASLIKKU! Hoia kinni ja lase lahti, kui ta tõmbab!");
        } else {
            self.say("Konksus! Hoia klahvi all, et kerida. Lase lahti, kui kala tõmbab kõvasti!");
        }
        self.sfx(sound::SPLASH);
    }

    fn update_fight(&mut self, dt: f32, hold: bool, e: [f32; 3]) {
        let rod_k = ROD_K[self.rod];
        let line = LINE_KG[self.line];
        let reel_v = 3.4 * REEL_SPEED[self.reel];
        let drag = self.reel >= 2;
        let r1 = self.rnd();
        let r2 = self.rnd();
        let Some(h) = self.hook.as_mut() else {
            self.fs = Fs::Back;
            return;
        };
        let s = &SPECIES[h.sp];
        h.burst_t -= dt;
        if h.burst_t < 0.0 {
            h.burst_t = 0.8 + r1 * 1.8;
            h.burst_to = 0.45 + r2 * 1.25;
        }
        h.burst += (h.burst_to - h.burst) * (dt * 3.0).min(1.0);
        let pull = h.w * s.fight * 0.9 * h.burst * (0.35 + 0.65 * h.sta);
        let mut slip = false;
        if hold {
            let mut t = (pull + 0.3 * sqrtf(h.w)) / rod_k;
            let gain = reel_v * (1.0 - pull / (line * rod_k * 1.1)).max(0.15);
            if drag && t > 0.85 * line {
                t = 0.85 * line;
                slip = true;
                h.d += 1.4 * dt;
            } else {
                h.d -= gain * dt;
            }
            h.tension += (t - h.tension) * (dt * 8.0).min(1.0);
            h.sta -= dt * 0.06 / (0.4 + h.w * s.fight * 0.03);
        } else {
            let t = pull * 0.4 / rod_k;
            h.tension += (t - h.tension) * (dt * 8.0).min(1.0);
            h.d += 1.1 * h.burst * s.fight.min(2.0) * (0.3 + 0.7 * h.sta) * dt * if h.w < 0.8 { 0.3 } else { 1.0 };
            h.sta -= dt * 0.025 / (0.4 + h.w * s.fight * 0.03);
        }
        if slip {
            h.sta -= dt * 0.012;
        }
        h.sta = h.sta.max(0.0);
        h.ang += sinf(self.clock * 0.9 + h.seed) * dt * 0.5 * s.fight / h.d.max(3.0);
        h.ang = h.ang.clamp(-0.9, 0.9);
        if h.tension > line {
            h.over += dt;
        } else {
            h.over = (h.over - dt).max(0.0);
        }
        let (x, z) = (e[0] + cosf(h.base + h.ang) * h.d, e[2] + sinf(h.base + h.ang) * h.d);
        let thrash = h.burst > 1.1 && h.w > 0.3;
        let snapped = h.over > 0.2;
        let ran_out = h.d > SPOOL;
        let landed = h.d < 1.6;
        let (sp, w) = (h.sp, h.w);
        self.bp = [x, -0.05, z];
        if self.w.gnd_at(x, z) > -0.2 && !landed {
            // the fish swam to the shallows: pull it back out
            if let Some(h) = self.hook.as_mut() {
                h.ang *= 0.9;
                h.base += 0.02;
            }
        }
        if thrash && self.rnd() < dt * 6.0 {
            self.ring(x, z, 0.6);
            self.splash([x, 0.0, z], 3, 1.0);
        }
        if snapped {
            self.hook = None;
            self.fs = Fs::Idle;
            self.sfx(sound::SNAP);
            if LURE[self.sel] {
                self.bait[self.sel] = (self.bait[self.sel] - 1).max(0);
                self.say(&format!("Tamiil katkes ja {} läks kalaga kaasa! Tugevam tamiil või rull aitab.", BAIT_NAMES[self.sel].to_lowercase()));
            } else if sp == BOSS {
                self.say("Tamiil katkes! See oli midagi väga suurt... Vaja on tugevamat varustust.");
            } else {
                self.say("Tamiil katkes! Lase klahv lahti, kui pinge on punane.");
            }
        } else if ran_out {
            self.hook = None;
            self.fs = Fs::Idle;
            self.sfx(sound::SNAP);
            self.say("Tamiil sai rullilt otsa ja kala läks! Keri rohkem, kui ta väsib.");
        } else if landed {
            self.hook = None;
            self.fs = Fs::Idle;
            self.land(sp, w);
        }
    }

    fn land(&mut self, sp: usize, w: f32) {
        let night = self.night();
        if sp == JUNK {
            self.junk += 1;
            self.catch = Some((sp, w, false, false));
        } else {
            let new = self.book[sp].0 == 0;
            let rec = !new && w > self.book[sp].1;
            self.book[sp].0 += 1;
            if w > self.book[sp].1 {
                self.book[sp].1 = w;
            }
            self.catch = Some((sp, w, new, rec));
            self.task_event(tasks::EV_CATCH, sp, w, night);
        }
        self.catch_t = 0.0;
        self.st = St::Catch;
        let (_, _, new, rec) = self.catch.unwrap();
        self.sfx(if new || rec || sp == BOSS { sound::RECORD } else { sound::CATCH });
        self.splash(self.bp, 6, 1.2);
    }

    fn keep_catch(&mut self) {
        let Some((sp, w, _, _)) = self.catch.take() else {
            self.st = St::Play;
            return;
        };
        if sp == JUNK {
            self.say("Vana saabas! Viskad selle prügikasti. (Järv on nüüd puhtam!)");
        } else if sp == BOSS {
            self.fish_box.push((sp as u8, w));
            self.st = St::Win;
            self.won = true;
            self.sfx(sound::WIN);
            return;
        } else if self.fish_box.len() < self.box_cap() {
            self.fish_box.push((sp as u8, w));
            self.say(&format!("{} läks kalakasti ({}/{}).", SPECIES[sp].name, self.fish_box.len(), self.box_cap()));
        } else {
            self.say("Kalakast on täis, nii et lasid kala vabaks. Müü kalad Antsule!");
        }
        self.st = St::Play;
        self.last = 0;
    }

    fn release_catch(&mut self) {
        if let Some((sp, _, _, _)) = self.catch.take() {
            if sp != JUNK {
                self.say(&format!("Lasid kala ({}) vabaks. Ujugu tervena!", SPECIES[sp].name.to_lowercase()));
                self.ring(self.bp[0], self.bp[2], 0.7);
            } else {
                self.say("Saabas lendas tagasi järve...");
            }
        }
        self.st = St::Play;
        self.last = 0;
    }

    // --- E: talk, boat, bed ---

    fn interact(&mut self) {
        if self.st == St::Catch {
            self.keep_catch();
            return;
        }
        if self.in_boat {
            if self.fs == Fs::Fight {
                return;
            }
            if !self.leave_boat() {
                self.say("Siin ei saa paadist välja: sõua kaldale või paadisilla juurde.");
            }
            return;
        }
        let near = |a: (f32, f32), r: f32, x: f32, z: f32| sqrtf((a.0 - x).sq() + (a.1 - z).sq()) < r;
        if near(self.w.ants, 4.2, self.x, self.z) {
            self.open_shop();
            return;
        }
        if near((self.bx, self.bz), 3.4, self.x, self.z) {
            self.board();
            return;
        }
        let door = (self.w.cabin.0, self.w.cabin.1 - 3.4);
        if near(door, 3.0, self.x, self.z) {
            self.sleep();
            return;
        }
        self.say("Siin pole midagi teha. (E: paat, pood, uks kodus)");
    }

    fn open_shop(&mut self) {
        self.st = St::Shop;
        self.shop_sel = 0;
        self.sfx(sound::BELL);
        let t = self.task_hint();
        self.say(&t);
    }

    fn sleep(&mut self) {
        let h = hour(self.tod);
        if h >= 19.0 || h < 4.0 {
            // to 6 in the morning
            self.day += 1;
            self.tod = 0.0001;
            self.reset_fishing();
            self.morning();
            self.say(&format!("Magasid hästi. Päev {}, kell 6 hommikul. (Mäng salvestatud)", self.day));
        } else {
            match save::write(&save::save(self)) {
                Ok(()) => self.say("Mäng salvestatud. (Magama saab õhtul kella 19-st)"),
                Err(e) => self.say(&format!("Salvestamine ei õnnestunud: {}", e)),
            }
        }
    }

    // --- the shop ---

    fn wares(&self) -> Vec<(String, i32)> {
        let mut v = Vec::new();
        v.push((String::from("Vihmaussid (10 tk)"), 5));
        v.push((String::from("Maisiterad (10 tk)"), 5));
        v.push((String::from("Kalatükid (10 tk)"), 12));
        v.push((String::from("Lant (1 tk)"), 20));
        v.push((String::from("Vobler (1 tk)"), 45));
        for (i, p) in [(1usize, 60), (2, 150), (3, 350)] {
            v.push((format!("{} (heide {} m)", ROD_NAMES[i], ROD_RANGE[i] as i32), p));
        }
        v.push((String::from(REEL_NAMES[1]), 80));
        v.push((format!("{} (ei katke)", REEL_NAMES[2]), 200));
        for (i, p) in [(1usize, 25), (2, 70), (3, 160)] {
            v.push((String::from(LINE_NAMES[i]), p));
        }
        v.push((format!("Suurem kalakast ({} kala)", COOLER[1]), 50));
        v.push((format!("Kalakast XL ({} kala)", COOLER[2]), 120));
        v.push((String::from("Paadimootor"), 250));
        v.push((String::from("Kajalood (näitab kalu)"), 120));
        v.push((String::from("Laterna (öösel valge)"), 30));
        v
    }

    fn owned(&self, k: usize) -> bool {
        match k {
            5..=7 => self.rod >= k - 4,
            8 => self.reel >= 1,
            9 => self.reel >= 2,
            10..=12 => self.line >= k - 9,
            13 => self.cooler >= 1,
            14 => self.cooler >= 2,
            15 => self.motor,
            16 => self.sonar,
            17 => self.lantern,
            _ => false,
        }
    }

    fn buy(&mut self, k: usize) {
        let wares = self.wares();
        let Some((name, price)) = wares.get(k).cloned() else { return };
        if self.owned(k) {
            self.say("See on sul juba olemas.");
            return;
        }
        if self.money < price {
            self.say(&format!("Raha jääb puudu: {} maksab {} kr.", name, price));
            self.sfx(sound::NO);
            return;
        }
        self.money -= price;
        match k {
            0..=2 => self.bait[k] += 10,
            3 | 4 => self.bait[k] += 1,
            5..=7 => self.rod = k - 4,
            8 => self.reel = 1,
            9 => self.reel = 2,
            10..=12 => self.line = k - 9,
            13 => self.cooler = 1,
            14 => self.cooler = 2,
            15 => self.motor = true,
            16 => self.sonar = true,
            _ => self.lantern = true,
        }
        if k <= 4 {
            self.sel = k;
        }
        self.sfx(sound::CASH);
        self.say(&format!("Ostsid: {}.", name));
        self.task_event(tasks::EV_BUY, k, 0.0, false);
    }

    fn box_value(&self) -> i32 {
        self.fish_box.iter().map(|(s, w)| value(*s as usize, *w)).sum()
    }

    fn sell_all(&mut self) {
        let v = self.box_value();
        if self.fish_box.is_empty() {
            self.say("Kalakast on tühi. Mine püüa kalu!");
            self.sfx(sound::NO);
            return;
        }
        let n = self.fish_box.len();
        self.money += v;
        self.fish_box.clear();
        self.sfx(sound::CASH);
        self.say(&format!("Ants ostis {} kala ja maksis {} kr. Aitäh!", n, v));
        self.task_event(tasks::EV_SELL, n, v as f32, false);
    }

    fn start(&mut self, cont: bool) {
        if cont {
            match save::read().and_then(|d| save::load(self, &d)) {
                Ok(()) => {
                    self.st = St::Play;
                    self.last = 0;
                    self.say(&format!("Tere tagasi! Päev {}.", self.day));
                    return;
                }
                Err(e) => {
                    self.new_game();
                    self.say(&format!("Salvestatud mängu ei saanud laadida: {}", e));
                }
            }
        } else {
            self.new_game();
        }
        self.st = St::Intro;
    }

    fn teleport(&mut self) {
        self.tp = self.tp.wrapping_add(1) % NPLACE;
        let (px, pz) = self.w.place(self.tp);
        self.reset_fishing();
        if self.w.gnd_at(px, pz) < -0.5 {
            self.in_boat = true;
            self.bx = px;
            self.bz = pz;
            self.byaw = self.yaw;
        } else {
            self.in_boat = false;
            for r in 0..40 {
                let (x, z) = (px, pz - 5.0 - r as f32);
                if let Some(h) = self.w.walk_h(x, z) {
                    self.x = x;
                    self.z = z;
                    self.y = h;
                    break;
                }
            }
        }
        self.say(&format!("Test: {}", self.w.places[self.tp].name));
    }
}

impl Surface for Lake {
    fn title(&self) -> String {
        "Alexi kalapüük".into()
    }

    fn animating(&self) -> bool {
        self.focus && !matches!(self.st, St::Paused)
    }

    fn grabs_pointer(&self) -> bool {
        self.focus && self.st == St::Play && !self.map && crate::hw::mouse::present() && Self::mouse_turn().is_some()
    }

    fn pointer_motion(&mut self, dx: i32, dy: i32, wheel: i32, buttons: u8) {
        if let Some(k) = Self::mouse_turn() {
            self.yaw += dx as f32 * k;
            self.pitch = (self.pitch - dy as f32 * k).clamp(-0.85, 0.85);
        }
        self.mouse_l = buttons & 1 != 0;
        if buttons & 1 != 0 && self.mouse_prev & 1 == 0 && self.st == St::Play {
            self.use_press();
        }
        if buttons & 2 != 0 && self.mouse_prev & 2 == 0 && matches!(self.st, St::Play | St::Catch) {
            self.interact();
        }
        self.mouse_prev = buttons;
        if wheel != 0 && self.st == St::Play && self.fs == Fs::Idle {
            self.next_bait(wheel > 0);
        }
    }

    fn set_focus(&mut self, front: bool) {
        crate::sys::lend::want(front);
        if !front && self.st == St::Play {
            self.st = St::Paused;
        }
        if front && !self.focus {
            self.last = 0;
        }
        self.focus = front;
        if !front {
            self.mouse_l = false;
            self.mix.pump(false);
        }
    }

    fn render(&mut self, cv: &mut crate::gfx::Canvas) {
        cv.reset_clip();
        let now = crate::time::uptime_ms();
        if self.focus {
            let dt = if self.last == 0 { 0.0 } else { ((now - self.last) as f32 / 1000.0).min(0.05) };
            self.last = now;
            self.update(dt, now);
        }
        let t0 = crate::time::uptime_ms();
        self.draw(cv);
        let ms = (crate::time::uptime_ms() - t0) as f32;
        self.frame_ms = self.frame_ms * 0.9 + ms * 0.1;
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        let now = crate::time::uptime_ms();
        let ch = match ev.key {
            Key::Char(c) => c.to_ascii_lowercase(),
            _ => '\0',
        };
        match self.st {
            St::Title => match (ev.key, ch) {
                // Enter continues a saved game: a new one only on purpose (N)
                (Key::Enter, _) | (_, ' ') | (_, 'j') if self.save_info.is_some() => self.start(true),
                (Key::Enter, _) | (_, ' ') | (_, 'n') => self.start(false),
                _ => {}
            },
            St::Intro => {
                if matches!(ev.key, Key::Enter) || ch == ' ' {
                    self.st = St::Play;
                    self.last = 0;
                    self.say("Tere, Alex! Mine paadisillale või kaldale ja viska õng vette (hoia vasakut klahvi).");
                }
            }
            St::Play => {
                let act = match (ev.key, ch) {
                    (Key::Up, _) | (_, 'w') => Some(A_FWD),
                    (Key::Down, _) | (_, 's') => Some(A_BACK),
                    (_, 'a') => Some(A_SL),
                    (_, 'd') => Some(A_SR),
                    (Key::Left, _) => Some(A_TL),
                    (Key::Right, _) => Some(A_TR),
                    (_, ' ') => Some(A_JUMP),
                    _ => None,
                };
                if let Some(a) = act {
                    self.pulse[a] = now;
                }
                match (ev.key, ch) {
                    (Key::Esc, _) => {
                        if self.map {
                            self.map = false;
                        } else {
                            self.st = St::Paused;
                        }
                    }
                    (Key::Tab, _) | (_, 'm') => self.map = !self.map,
                    (_, 'f') => {
                        self.pulse[A_USE] = now;
                        self.use_press();
                    }
                    (_, 'e') => self.interact(),
                    (_, 'q') => {
                        if self.fs == Fs::Idle {
                            self.next_bait(true);
                        }
                    }
                    (_, 'k') => self.st = St::Book,
                    (Key::PageUp, _) => self.pitch = (self.pitch + 0.1).min(0.85),
                    (Key::PageDown, _) => self.pitch = (self.pitch - 0.1).max(-0.85),
                    (Key::F(7), _) if Self::test_keys() && ev.shift => self.tod = (self.tod + 0.125) % 1.0,
                    (Key::F(7), _) if Self::test_keys() => self.teleport(),
                    (Key::F(8), _) if Self::test_keys() => self.tod = (self.tod + 0.125) % 1.0,
                    (Key::F(9), _) if Self::test_keys() => {
                        if self.fs == Fs::Wait {
                            self.wait = 0.0;
                        }
                    }
                    (Key::F(10), _) if Self::test_keys() => self.open_shop(),
                    (Key::F(11), _) if Self::test_keys() => self.money += 100,
                    (Key::F(12), _) if Self::test_keys() => self.task_done(),
                    _ => {}
                }
            }
            St::Paused => match (ev.key, ch) {
                (Key::Esc, _) | (_, 'p') | (Key::Enter, _) => {
                    self.st = St::Play;
                    self.last = 0;
                }
                (_, 'q') => {
                    let _ = save::write(&save::save(self));
                    self.save_info = save::exists();
                    self.st = St::Title;
                }
                _ => {}
            },
            St::Shop => {
                let n = self.wares().len();
                match (ev.key, ch) {
                    (Key::Esc, _) | (_, 'e') => {
                        self.st = St::Play;
                        self.last = 0;
                    }
                    (Key::Up, _) => self.shop_sel = (self.shop_sel + n + 1) % (n + 2),
                    (Key::Down, _) => self.shop_sel = (self.shop_sel + 1) % (n + 2),
                    (Key::Left, _) | (Key::Right, _) => {
                        let half = (n + 1) / 2;
                        if self.shop_sel < n {
                            self.shop_sel = if self.shop_sel < half { (self.shop_sel + half).min(n - 1) } else { self.shop_sel - half };
                        }
                    }
                    (Key::Enter, _) | (_, ' ') => {
                        if self.shop_sel < n {
                            self.buy(self.shop_sel);
                        } else if self.shop_sel == n {
                            self.sell_all();
                        } else {
                            self.st = St::Play;
                            self.last = 0;
                        }
                    }
                    (_, 'm') => self.sell_all(),
                    _ => {}
                }
            }
            St::Catch => {
                if self.catch_t > 0.4 {
                    match (ev.key, ch) {
                        (Key::Enter, _) | (_, 'e') | (_, ' ') => self.keep_catch(),
                        (_, 'r') | (Key::Esc, _) => self.release_catch(),
                        _ => {}
                    }
                }
            }
            St::Book => {
                if matches!(ev.key, Key::Esc | Key::Enter) || ch == 'k' || ch == ' ' {
                    self.st = St::Play;
                    self.last = 0;
                }
            }
            St::Win => {
                if matches!(ev.key, Key::Enter | Key::Esc) || ch == ' ' {
                    self.st = St::Play;
                    self.last = 0;
                    self.say("Järve kuningas! Võid edasi püüda nii kaua, kui tahad.");
                }
            }
        }
        None
    }

    fn click(&mut self, x: i32, y: i32, button: u8) -> Option<Outcome> {
        match self.st {
            St::Play => {
                if button == 1 {
                    self.mouse_l = true;
                    self.use_press();
                } else {
                    self.interact();
                }
            }
            St::Paused => {
                self.st = St::Play;
                self.last = 0;
            }
            St::Shop => {
                if let Some(k) = self.shop_hit(x, y) {
                    let n = self.wares().len();
                    self.shop_sel = k;
                    if k == n {
                        self.sell_all();
                    } else if k == n + 1 {
                        self.st = St::Play;
                        self.last = 0;
                    } else {
                        self.buy(k);
                    }
                }
            }
            St::Catch => {
                if self.catch_t > 0.8 {
                    if button == 1 {
                        self.keep_catch();
                    } else {
                        self.release_catch();
                    }
                }
            }
            St::Title => self.start(false),
            St::Intro | St::Book | St::Win => {
                self.st = St::Play;
                self.last = 0;
            }
        }
        None
    }

    fn release(&mut self, _x: i32, _y: i32) -> Option<Outcome> {
        self.mouse_l = false;
        None
    }
}

impl core::ops::Drop for Lake {
    fn drop(&mut self) {
        crate::sys::lend::want(false);
    }
}

impl Lake {
    /// The left button / F pressed.
    fn use_press(&mut self) {
        match self.fs {
            Fs::Idle => self.start_cast(),
            Fs::Wait => self.fs = Fs::Back,
            Fs::Bite => self.hook_fish(),
            _ => {}
        }
    }

    fn next_bait(&mut self, up: bool) {
        for k in 1..=NB {
            let i = if up { (self.sel + k) % NB } else { (self.sel + NB * 2 - k) % NB };
            if self.bait[i] > 0 {
                self.sel = i;
                self.say(&format!("Sööt: {} ({} tk)", BAIT_NAMES[i], self.bait[i]));
                return;
            }
        }
        self.say("Sul pole muud sööta. Osta poest!");
    }
}

trait Sq {
    fn sq(self) -> f32;
}

impl Sq for f32 {
    #[inline]
    fn sq(self) -> f32 {
        self * self
    }
}
