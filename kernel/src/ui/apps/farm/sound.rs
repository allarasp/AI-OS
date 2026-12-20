//! Alexi talu: the sounds, synthesized at start (48 kHz stereo).

use alloc::vec::Vec;
use libm::{expf, floorf, powf, sinf};

pub const PISTOL: usize = 0;
pub const SHOTGUN: usize = 1;
pub const RIFLE: usize = 2;
pub const SWING: usize = 3;
pub const HIT: usize = 4;
pub const DIE: usize = 5;
pub const GROAN: usize = 6;
pub const SCREECH: usize = 7;
pub const COIN: usize = 8;
pub const SPLASH: usize = 9;
pub const PLACE: usize = 10;
pub const BREAK: usize = 11;
pub const MOO: usize = 12;
pub const BAA: usize = 13;
pub const CLUCK: usize = 14;
pub const BARK: usize = 15;
pub const CASH: usize = 16;
pub const HURT: usize = 17;
pub const DOOR: usize = 18;
pub const BOOM: usize = 19;
pub const BELL: usize = 20;
pub const ROOSTER: usize = 21;
pub const NO: usize = 22;
pub const HEAL: usize = 23;
pub const PICK: usize = 24;
pub const FUSE: usize = 25;
pub const SNAP: usize = 26;
pub const ROAR: usize = 27;
pub const CLANG: usize = 28;
pub const RUSTLE: usize = 29;
pub const MAGIC: usize = 30;
pub const TASK: usize = 31;

pub fn make_sounds() -> Vec<Vec<(i16, i16)>> {
    const R: f32 = 48000.0;
    let mut seed = 0x2468_ace1u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    };
    // wave: 0 sine, 1 square, 2 saw, 3 noise; vib: vibrato depth (0..1)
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
    let to = |v: Vec<f32>| -> Vec<(i16, i16)> {
        v.into_iter()
            .map(|s| {
                let s = (s.clamp(-1.0, 1.0) * 30000.0) as i16;
                (s, s)
            })
            .collect()
    };
    let cat = |a: Vec<f32>, b: Vec<f32>| -> Vec<f32> { a.into_iter().chain(b).collect() };
    let mixv = |a: Vec<f32>, b: Vec<f32>| -> Vec<f32> {
        let n = a.len().max(b.len());
        (0..n).map(|i| a.get(i).copied().unwrap_or(0.0) + b.get(i).copied().unwrap_or(0.0)).collect()
    };
    let silence = |len: f32| -> Vec<f32> { alloc::vec![0.0; (len * R) as usize] };
    let mut v = Vec::new();
    // PISTOL
    let a = synth(0.14, 1.0, 1.0, 3, 0.45, 0.7, 22.0);
    let b = synth(0.1, 320.0, 110.0, 1, 0.5, 0.25, 20.0);
    v.push(to(mixv(a, b)));
    // SHOTGUN
    let a = synth(0.4, 1.0, 1.0, 3, 0.22, 0.95, 8.0);
    let b = synth(0.2, 140.0, 50.0, 2, 0.3, 0.3, 10.0);
    v.push(to(mixv(a, b)));
    // RIFLE
    let a = synth(0.3, 1.0, 1.0, 3, 0.55, 0.8, 12.0);
    let b = synth(0.25, 220.0, 60.0, 2, 0.4, 0.3, 8.0);
    v.push(to(mixv(a, b)));
    // SWING
    v.push(to(synth(0.14, 1.0, 1.0, 3, 0.08, 0.5, 14.0)));
    // HIT
    let a = synth(0.1, 190.0, 80.0, 1, 0.4, 0.3, 18.0);
    let b = synth(0.08, 1.0, 1.0, 3, 0.4, 0.3, 30.0);
    v.push(to(mixv(a, b)));
    // DIE
    v.push(to(synth(0.55, 260.0, 45.0, 2, 0.25, 0.45, 3.5)));
    // GROAN
    let a = synth(0.5, 120.0, 95.0, 2, 0.06, 0.6, 1.5);
    let b = synth(0.4, 100.0, 70.0, 2, 0.06, 0.5, 2.0);
    v.push(to(cat(a, b)));
    // SCREECH
    let a = synth(0.6, 700.0, 1500.0, 2, 0.35, 0.3, 2.5);
    let b = synth(0.6, 1.0, 1.0, 3, 0.5, 0.12, 3.0);
    let c = synth(0.6, 1050.0, 1800.0, 1, 0.2, 0.1, 2.5);
    v.push(to(mixv(mixv(a, b), c)));
    // COIN
    let a = synth(0.05, 988.0, 988.0, 1, 0.5, 0.18, 0.0);
    let b = synth(0.14, 1319.0, 1319.0, 1, 0.5, 0.18, 6.0);
    v.push(to(cat(a, b)));
    // SPLASH
    v.push(to(synth(0.45, 1.0, 1.0, 3, 0.18, 0.6, 6.0)));
    // PLACE
    let a = synth(0.07, 1.0, 1.0, 3, 0.3, 0.5, 40.0);
    let b = synth(0.07, 220.0, 120.0, 0, 1.0, 0.4, 30.0);
    v.push(to(mixv(a, b)));
    // BREAK
    v.push(to(synth(0.18, 1.0, 1.0, 3, 0.35, 0.7, 14.0)));
    // MOO
    let a = synth(0.25, 120.0, 150.0, 2, 0.05, 0.7, 0.5);
    let b = synth(0.6, 150.0, 105.0, 2, 0.05, 0.7, 1.5);
    v.push(to(cat(a, b)));
    // BAA
    let mut baa = Vec::new();
    for k in 0..6 {
        baa = cat(baa, synth(0.07, 330.0 - k as f32 * 8.0, 320.0 - k as f32 * 8.0, 1, 0.12, 0.3 - k as f32 * 0.03, 0.0));
    }
    v.push(to(baa));
    // CLUCK
    let mut cl = Vec::new();
    for k in 0..3 {
        cl = cat(cl, synth(0.05, 760.0 - k as f32 * 60.0, 480.0, 1, 0.25, 0.25, 20.0));
        cl = cat(cl, silence(0.06));
    }
    v.push(to(cl));
    // BARK
    let a = synth(0.11, 520.0, 260.0, 2, 0.3, 0.45, 8.0);
    let b = synth(0.13, 480.0, 240.0, 2, 0.3, 0.45, 8.0);
    v.push(to(cat(cat(a, silence(0.08)), b)));
    // CASH
    let a = synth(0.07, 1568.0, 1568.0, 0, 1.0, 0.3, 5.0);
    let b = synth(0.3, 2093.0, 2093.0, 0, 1.0, 0.3, 6.0);
    v.push(to(cat(a, b)));
    // HURT
    v.push(to(synth(0.2, 220.0, 120.0, 2, 0.3, 0.45, 8.0)));
    // DOOR
    let a = synth(0.18, 1.0, 1.0, 3, 0.06, 0.6, 10.0);
    let b = synth(0.18, 90.0, 60.0, 2, 0.2, 0.25, 8.0);
    v.push(to(mixv(a, b)));
    // BOOM
    let a = synth(1.2, 1.0, 1.0, 3, 0.04, 1.0, 3.0);
    let b = synth(1.0, 70.0, 28.0, 0, 1.0, 0.6, 3.0);
    v.push(to(mixv(a, b)));
    // BELL
    let a = synth(1.4, 440.0, 440.0, 0, 1.0, 0.35, 2.0);
    let b = synth(1.4, 1108.0, 1108.0, 0, 1.0, 0.15, 3.0);
    let c = synth(1.4, 220.0, 220.0, 0, 1.0, 0.2, 1.5);
    v.push(to(mixv(mixv(a, b), c)));
    // ROOSTER
    let a = synth(0.12, 560.0, 700.0, 1, 0.2, 0.25, 0.0);
    let b = synth(0.12, 700.0, 760.0, 1, 0.2, 0.25, 0.0);
    let c = synth(0.5, 900.0, 520.0, 1, 0.2, 0.25, 1.5);
    v.push(to(cat(cat(a, b), c)));
    // NO
    let a = synth(0.12, 220.0, 220.0, 1, 0.4, 0.2, 0.0);
    let b = synth(0.14, 185.0, 185.0, 1, 0.4, 0.2, 0.0);
    v.push(to(cat(cat(a, silence(0.04)), b)));
    // HEAL
    v.push(to(synth(0.35, 523.0, 1046.0, 0, 1.0, 0.35, 2.0)));
    // PICK
    let a = synth(0.05, 880.0, 880.0, 1, 0.5, 0.18, 0.0);
    let b = synth(0.09, 1320.0, 1320.0, 1, 0.5, 0.18, 0.0);
    v.push(to(cat(a, b)));
    // FUSE
    v.push(to(synth(0.8, 1.0, 1.0, 3, 0.6, 0.25, 0.8)));
    // SNAP: a trap shuts
    let a = synth(0.06, 1.0, 1.0, 3, 0.7, 0.9, 30.0);
    let b = synth(0.25, 1400.0, 900.0, 1, 0.3, 0.2, 14.0);
    v.push(to(mixv(a, b)));
    // ROAR: the giant
    let a = synth(1.3, 90.0, 55.0, 2, 0.08, 0.8, 1.2);
    let b = synth(1.3, 1.0, 1.0, 3, 0.05, 0.4, 1.5);
    let c = synth(1.3, 135.0, 80.0, 1, 0.05, 0.3, 1.2);
    v.push(to(mixv(mixv(a, b), c)));
    // CLANG: hammer on the anvil, twice
    let mut cl = Vec::new();
    for _ in 0..2 {
        let a = synth(0.22, 1760.0, 1750.0, 0, 1.0, 0.3, 14.0);
        let b = synth(0.22, 2637.0, 2630.0, 0, 1.0, 0.18, 18.0);
        let c = synth(0.05, 1.0, 1.0, 3, 0.6, 0.3, 50.0);
        cl = cat(cl, mixv(mixv(a, b), c));
        cl = cat(cl, silence(0.08));
    }
    v.push(to(cl));
    // RUSTLE: wheat cut
    v.push(to(synth(0.3, 1.0, 1.0, 3, 0.7, 0.3, 9.0)));
    // MAGIC: a skin falls off
    let a = synth(0.7, 1200.0, 200.0, 2, 0.3, 0.3, 2.5);
    let b = synth(0.7, 1.0, 1.0, 3, 0.15, 0.3, 3.0);
    v.push(to(mixv(a, b)));
    // TASK: a little tune
    let mut t = Vec::new();
    for f in [523.0f32, 659.0, 784.0, 1046.0] {
        t = cat(t, synth(0.11, f, f, 0, 1.0, 0.3, 4.0));
    }
    v.push(to(t));
    v
}
