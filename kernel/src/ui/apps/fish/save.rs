//! Alexi kalapüük: saving and loading (/aios/games/kala.sav). The lake
//! itself is made again from the same noise; only Alex, the boat, the
//! time, the money, the gear, the fish box, the fish book and the task
//! are kept.

use super::*;
use alloc::string::String;
use alloc::vec::Vec;

const PATH: &str = "/aios/games/kala.sav";
const MAGIC: &[u8; 4] = b"KALA";
const VERSION: u32 = 1;

struct Wr(Vec<u8>);

impl Wr {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
}

struct Rd<'a> {
    d: &'a [u8],
    p: usize,
}

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        if self.p + n > self.d.len() {
            return Err(String::from("fail on lühem kui oodatud"));
        }
        let s = &self.d[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32()?))
    }
}

pub(super) fn save(g: &Lake) -> Vec<u8> {
    let mut w = Wr(Vec::new());
    w.0.extend_from_slice(MAGIC);
    w.u32(VERSION);
    w.u32(g.day);
    w.f32(g.tod);
    w.i32(g.money);
    for v in [g.x, g.y, g.z, g.yaw, g.bx, g.bz, g.byaw] {
        w.f32(v);
    }
    w.u8(g.in_boat as u8);
    for v in [g.rod, g.reel, g.line, g.cooler, g.sel] {
        w.u8(v as u8);
    }
    w.u8(g.motor as u8 | (g.sonar as u8) << 1 | (g.lantern as u8) << 2 | (g.won as u8) << 3);
    for b in g.bait.iter() {
        w.i32(*b);
    }
    w.u32(g.fish_box.len() as u32);
    for (s, kg) in g.fish_box.iter() {
        w.u8(*s);
        w.f32(*kg);
    }
    for (n, best) in g.book.iter() {
        w.u32(*n);
        w.f32(*best);
    }
    w.u32(g.junk);
    w.u32(g.task as u32);
    w.i32(g.task_n);
    w.0
}

pub(super) fn load(g: &mut Lake, d: &[u8]) -> Result<(), String> {
    if d.len() < 8 || &d[0..4] != MAGIC {
        return Err(String::from("see ei ole Alexi kalapüügi salvestus"));
    }
    let mut r = Rd { d, p: 4 };
    if r.u32()? != VERSION {
        return Err(String::from("tundmatu salvestuse versioon"));
    }
    g.new_game();
    g.day = r.u32()?;
    g.tod = r.f32()?.clamp(0.0, 0.999);
    g.money = r.i32()?;
    let mut v = [0.0f32; 7];
    for x in v.iter_mut() {
        *x = r.f32()?;
    }
    let ok = |x: f32| x.is_finite() && (1.0..SIZE - 1.0).contains(&x);
    if ok(v[0]) && ok(v[2]) {
        g.x = v[0];
        g.y = v[1];
        g.z = v[2];
    }
    g.yaw = if v[3].is_finite() { v[3] } else { 0.0 };
    if ok(v[4]) && ok(v[5]) {
        g.bx = v[4];
        g.bz = v[5];
        g.byaw = if v[6].is_finite() { v[6] } else { 0.0 };
    }
    g.in_boat = r.u8()? != 0;
    g.rod = (r.u8()? as usize).min(ROD_NAMES.len() - 1);
    g.reel = (r.u8()? as usize).min(REEL_NAMES.len() - 1);
    g.line = (r.u8()? as usize).min(LINE_KG.len() - 1);
    g.cooler = (r.u8()? as usize).min(COOLER.len() - 1);
    g.sel = (r.u8()? as usize).min(NB - 1);
    let f = r.u8()?;
    g.motor = f & 1 != 0;
    g.sonar = f & 2 != 0;
    g.lantern = f & 4 != 0;
    g.won = f & 8 != 0;
    for b in g.bait.iter_mut() {
        *b = r.i32()?.max(0);
    }
    let n = r.u32()? as usize;
    if n > 1000 {
        return Err(String::from("vigane kalakast"));
    }
    g.fish_box.clear();
    for _ in 0..n {
        let s = r.u8()?;
        let kg = r.f32()?;
        if (s as usize) < SPECIES.len() {
            g.fish_box.push((s, kg));
        }
    }
    for b in g.book.iter_mut() {
        *b = (r.u32()?, r.f32()?);
    }
    g.junk = r.u32()?;
    g.task = (r.u32()? as usize).min(tasks::TASKS.len());
    g.task_n = r.i32()?;
    if !g.in_boat && g.w.walk_h(g.x, g.z).is_none() {
        let (sx, sz, _) = g.w.start;
        g.x = sx;
        g.z = sz;
    }
    if !g.in_boat {
        g.y = g.w.walk_h(g.x, g.z).unwrap_or(1.0);
    }
    Ok(())
}

pub(super) fn write(data: &[u8]) -> Result<(), String> {
    for d in ["/aios", "/aios/games"] {
        if crate::fs::list(0, d).is_err() {
            crate::fs::mkdir(0, d)?;
        }
    }
    crate::fs::write(0, PATH, data)
}

pub(super) fn read() -> Result<Vec<u8>, String> {
    crate::fs::read(0, PATH)
}

/// The day of the saved game, if there is one.
pub(super) fn exists() -> Option<u32> {
    let d = read().ok()?;
    if d.len() > 12 && &d[0..4] == MAGIC {
        Some(u32::from_le_bytes([d[8], d[9], d[10], d[11]]))
    } else {
        None
    }
}
