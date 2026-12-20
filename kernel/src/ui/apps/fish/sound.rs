//! Alexi kalapüük: the sounds, synthesized at start, and a small mixer:
//! several sounds at once over a quiet bed of lapping water (birds by
//! day, crickets at night, the outboard motor while it runs). Each frame
//! tops the sound card's queue up to ~80 ms ahead.

use alloc::vec::Vec;
use libm::{expf, floorf, powf, sinf};

pub const CAST: usize = 0;
pub const PLOP: usize = 1;
pub const BITE: usize = 2;
pub const SPLASH: usize = 3;
pub const SNAP: usize = 4;
pub const CATCH: usize = 5;
pub const RECORD: usize = 6;
pub const CASH: usize = 7;
pub const NO: usize = 8;
pub const ROW: usize = 9;
pub const CLICK: usize = 10;
pub const QUACK: usize = 11;
pub const BELL: usize = 12;
pub const LOSE: usize = 13;
pub const WIN: usize = 14;
pub const TASK: usize = 15;
pub const STEP: usize = 16;

const R: f32 = 48000.0;

pub fn make_sounds() -> Vec<Vec<f32>> {
    let mut seed = 0x1357_9bdfu32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    };
    // wave: 0 sine, 1 square, 2 saw, 3 noise
    let mut synth = |len: f32, f0: f32, f1: f32, wave: u8, lp: f32, amp: f32, decay: f32| -> Vec<f32> {
        let n = (len * R) as usize;
        let mut out = Vec::with_capacity(n);
        let (mut ph, mut y) = (0.0f32, 0.0f32);
        for i in 0..n {
            let t = i as f32 / R;
            let f = f0 * powf(f1 / f0, t / len);
            ph += f / R;
            ph -= floorf(ph);
            let x = match wave {
                0 => sinf(ph * core::f32::consts::TAU),
                1 => {
                    if ph < 0.5 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                2 => ph * 2.0 - 1.0,
                _ => noise(),
            };
            y += lp * (x - y);
            let att = (t / 0.004).min(1.0);
            let rel = ((len - t) / 0.015).min(1.0);
            out.push(y * amp * expf(-decay * t) * att * rel);
        }
        out
    };
    let cat = |a: Vec<f32>, b: Vec<f32>| -> Vec<f32> { a.into_iter().chain(b).collect() };
    let mixv = |a: Vec<f32>, b: Vec<f32>| -> Vec<f32> {
        let n = a.len().max(b.len());
        (0..n).map(|i| a.get(i).copied().unwrap_or(0.0) + b.get(i).copied().unwrap_or(0.0)).collect()
    };
    let silence = |len: f32| -> Vec<f32> { alloc::vec![0.0; (len * R) as usize] };
    let tune = |synth: &mut dyn FnMut(f32, f32, f32, u8, f32, f32, f32) -> Vec<f32>, notes: &[(f32, f32)]| -> Vec<f32> {
        let mut v = Vec::new();
        for &(f, l) in notes {
            let a = synth(l, f, f, 0, 1.0, 0.28, 3.0);
            let b = synth(l, f * 2.0, f * 2.0, 0, 1.0, 0.08, 6.0);
            v.extend(a.iter().zip(b.iter()).map(|(x, y)| x + y));
        }
        v
    };
    let mut v = Vec::new();
    // CAST: a whoosh
    v.push(synth(0.35, 1.0, 1.0, 3, 0.12, 0.5, 6.0));
    // PLOP
    v.push(mixv(synth(0.18, 900.0, 260.0, 0, 1.0, 0.35, 14.0), synth(0.12, 1.0, 1.0, 3, 0.25, 0.25, 25.0)));
    // BITE: a deeper bloop
    v.push(cat(synth(0.12, 420.0, 160.0, 0, 1.0, 0.45, 10.0), synth(0.16, 260.0, 120.0, 0, 1.0, 0.35, 12.0)));
    // SPLASH
    v.push(mixv(synth(0.5, 1.0, 1.0, 3, 0.2, 0.55, 5.0), synth(0.2, 500.0, 150.0, 0, 1.0, 0.15, 10.0)));
    // SNAP: the line breaks
    v.push(mixv(synth(0.05, 1.0, 1.0, 3, 0.8, 0.9, 40.0), synth(0.35, 1800.0, 700.0, 2, 0.4, 0.2, 9.0)));
    // CATCH
    v.push(tune(&mut synth, &[(523.0, 0.09), (659.0, 0.09), (784.0, 0.16)]));
    // RECORD
    v.push(tune(&mut synth, &[(523.0, 0.1), (659.0, 0.1), (784.0, 0.1), (1046.0, 0.1), (784.0, 0.1), (1046.0, 0.3)]));
    // CASH
    v.push(cat(synth(0.07, 1568.0, 1568.0, 0, 1.0, 0.3, 5.0), synth(0.3, 2093.0, 2093.0, 0, 1.0, 0.3, 6.0)));
    // NO
    v.push(cat(cat(synth(0.12, 220.0, 220.0, 1, 0.4, 0.18, 0.0), silence(0.04)), synth(0.14, 185.0, 185.0, 1, 0.4, 0.18, 0.0)));
    // ROW: an oar in the water
    v.push(mixv(synth(0.45, 1.0, 1.0, 3, 0.06, 0.35, 4.0), synth(0.3, 180.0, 90.0, 0, 1.0, 0.06, 6.0)));
    // CLICK: the reel
    v.push(synth(0.012, 1.0, 1.0, 3, 0.9, 0.35, 120.0));
    // QUACK
    let mut q = Vec::new();
    for _ in 0..2 {
        q = cat(q, synth(0.11, 600.0, 380.0, 2, 0.25, 0.3, 6.0));
        q = cat(q, silence(0.07));
    }
    v.push(q);
    // BELL (the shop door)
    v.push(mixv(synth(0.9, 1320.0, 1320.0, 0, 1.0, 0.25, 4.0), synth(0.9, 1980.0, 1980.0, 0, 1.0, 0.12, 5.0)));
    // LOSE
    v.push(tune(&mut synth, &[(392.0, 0.15), (330.0, 0.15), (262.0, 0.3)]));
    // WIN
    v.push(tune(&mut synth, &[(523.0, 0.15), (523.0, 0.1), (659.0, 0.15), (784.0, 0.3), (659.0, 0.12), (784.0, 0.12), (1046.0, 0.6)]));
    // TASK
    v.push(tune(&mut synth, &[(523.0, 0.1), (659.0, 0.1), (784.0, 0.1), (1046.0, 0.2)]));
    // STEP: on the boards
    v.push(synth(0.06, 140.0, 90.0, 0, 1.0, 0.18, 30.0));
    v
}

pub struct Mixer {
    snd: Vec<Vec<f32>>,
    voices: Vec<(usize, usize, f32)>,
    /// 0..1: how hard the motor runs (0 = off)
    pub motor: f32,
    /// 0..1: daylight (birds) versus night (crickets)
    pub day: f32,
    pub reel: bool,
    rng: u32,
    ph: f32,
    ph2: f32,
    lp: f32,
    lp2: f32,
    wave_ph: f32,
    bird: (f32, f32, f32, usize),
    reel_t: usize,
    cricket: f32,
}

impl Mixer {
    pub fn new() -> Mixer {
        Mixer {
            snd: make_sounds(),
            voices: Vec::new(),
            motor: 0.0,
            day: 1.0,
            reel: false,
            rng: 0x2468_1357,
            ph: 0.0,
            ph2: 0.0,
            lp: 0.0,
            lp2: 0.0,
            wave_ph: 0.0,
            bird: (0.0, 0.0, 0.0, 0),
            reel_t: 0,
            cricket: 0.0,
        }
    }

    pub fn play(&mut self, i: usize, vol: f32) {
        if self.voices.len() < 12 {
            self.voices.push((i, 0, vol));
        }
    }

    fn noise(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    /// Keep ~80 ms queued while the game is in front.
    pub fn pump(&mut self, active: bool) {
        if !crate::drivers::hda::present() {
            self.voices.clear();
            return;
        }
        if !active {
            self.voices.clear();
            return;
        }
        let mut guard = 0;
        while crate::drivers::hda::queued_ms() < 80 && guard < 8 {
            guard += 1;
            let chunk = self.gen(960);
            let _ = crate::drivers::hda::play(chunk);
        }
    }

    fn gen(&mut self, n: usize) -> Vec<(i16, i16)> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let mut s = 0.0f32;
            // lapping water: slow swells of soft noise
            self.wave_ph += 0.23 / R;
            if self.wave_ph > 1.0 {
                self.wave_ph -= 1.0;
            }
            let sw = 0.5 + 0.5 * sinf(self.wave_ph * core::f32::consts::TAU);
            let nz = self.noise();
            self.lp += 0.025 * (nz - self.lp);
            s += self.lp * 0.09 * (0.4 + sw);
            // the motor
            if self.motor > 0.01 {
                let f = 38.0 + 30.0 * self.motor;
                self.ph += f / R;
                if self.ph > 1.0 {
                    self.ph -= 1.0;
                }
                self.lp2 += 0.08 * (nz - self.lp2);
                let saw = self.ph * 2.0 - 1.0;
                s += (saw * 0.12 + self.lp2 * 0.25) * (0.35 + 0.65 * self.motor);
            }
            // birds by day: a few chirps now and then
            if self.bird.3 > 0 {
                self.bird.3 -= 1;
                self.ph2 += self.bird.0 / R;
                if self.ph2 > 1.0 {
                    self.ph2 -= 1.0;
                }
                let k = (self.bird.3 % 4800) as f32 / 4800.0;
                self.bird.0 = self.bird.1 * (1.0 + 0.25 * sinf(k * 40.0));
                let env = if k > 0.55 { 0.0 } else { sinf(k / 0.55 * core::f32::consts::PI) };
                s += sinf(self.ph2 * core::f32::consts::TAU) * 0.05 * env * self.bird.2;
            } else if (self.rng & 0x3ffff) < 1 {
                let r = (self.rng >> 16) as f32 / 65536.0;
                if self.day > 0.5 {
                    self.bird = (2400.0 + r * 1800.0, 2400.0 + r * 1800.0, self.day, 4800 * (2 + (self.rng >> 28) as usize % 3));
                } else {
                    self.bird = (900.0, 520.0 + r * 80.0, 1.0 - self.day, 9600);
                }
            }
            // crickets at night
            if self.day < 0.5 {
                self.cricket += 4300.0 / R;
                if self.cricket > 1.0 {
                    self.cricket -= 1.0;
                }
                let pulse = ((self.wave_ph * 230.0) as i32 % 3 == 0) as i32 as f32;
                s += sinf(self.cricket * core::f32::consts::TAU) * 0.012 * pulse * (1.0 - self.day * 2.0);
            }
            // the reel ticks
            if self.reel {
                self.reel_t += 1;
                if self.reel_t >= 2600 {
                    self.reel_t = 0;
                    if self.voices.len() < 12 {
                        self.voices.push((CLICK, 0, 0.6));
                    }
                }
            }
            for v in self.voices.iter_mut() {
                let d = &self.snd[v.0];
                if v.1 < d.len() {
                    s += d[v.1] * v.2;
                    v.1 += 1;
                }
            }
            let x = (s.clamp(-1.0, 1.0) * 28000.0) as i16;
            out.push((x, x));
        }
        let snd = &self.snd;
        self.voices.retain(|v| v.1 < snd[v.0].len());
        out
    }
}
