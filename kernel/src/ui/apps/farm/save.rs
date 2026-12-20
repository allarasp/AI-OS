//! Alexi talu: saving and loading the game (/aios/games/talu.sav). The
//! world is stored run-length coded; animals, the dog, troughs and
//! mangers, Alex and his things as plain numbers. Monsters and coins on
//! the ground are not kept: the game saves by day (bed, morning).
//!
//! Version 2 (the field, the smithy, the tower, the graveyard) adds four
//! inventory items, the smith's upgrades and the neighbour's tasks. A
//! version 1 save still loads: its map gets the new places built in.

use super::world::*;
use super::*;
use alloc::string::String;
use alloc::vec::Vec;

const PATH: &str = "/aios/games/talu.sav";
const MAGIC: &[u8; 4] = b"TALU";
const VERSION: u32 = 2;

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

pub(super) fn save(f: &Farm) -> Vec<u8> {
    let mut w = Wr(Vec::with_capacity(64 * 1024));
    w.0.extend_from_slice(MAGIC);
    w.u32(VERSION);
    w.u32(f.day);
    w.f32(f.tod);
    w.i32(f.money);
    w.f32(f.hp);
    w.f32(f.armor);
    w.f32(f.p.x);
    w.f32(f.p.y);
    w.f32(f.p.z);
    w.f32(f.yaw);
    w.f32(f.pitch);
    for v in f.inv.iter() {
        w.i32(*v);
    }
    for b in [f.bucket, f.lantern, f.pump, f.feeder, f.guns[0], f.guns[1], f.guns[2], f.dark_alive, f.won_shown] {
        w.u8(b as u8);
    }
    w.u8(f.gun as u8);
    w.u8(f.blk as u8);
    w.u8(f.slot as u8);
    w.u32(f.kills);
    // the world, run-length coded
    let mut runs: Vec<(u16, u8)> = Vec::new();
    for &b in f.w.b.iter() {
        match runs.last_mut() {
            Some(r) if r.1 == b && r.0 < u16::MAX => r.0 += 1,
            _ => runs.push((1, b)),
        }
    }
    w.u32(runs.len() as u32);
    for (n, b) in runs {
        w.0.extend_from_slice(&n.to_le_bytes());
        w.u8(b);
    }
    w.u32(f.feeders.len() as u32);
    for fd in f.feeders.iter() {
        w.u8(fd.x as u8);
        w.u8(fd.y as u8);
        w.u8(fd.z as u8);
        w.u8(fd.kind);
        w.f32(fd.lvl);
    }
    let keep: Vec<&Ent> = f.ents.iter().filter(|e| !e.dead && (e.k.animal() || e.k == EK::Dog)).collect();
    w.u32(keep.len() as u32);
    for e in keep {
        w.u8(match e.k {
            EK::Cow => 0,
            EK::Sheep => 1,
            EK::Chicken => 2,
            _ => 3,
        });
        w.f32(e.b.x);
        w.f32(e.b.y);
        w.f32(e.b.z);
        w.f32(e.a);
        w.f32(e.hp);
        w.f32(e.hunger);
        w.f32(e.thirst);
        w.u8(e.product as u8);
    }
    // version 2
    w.u32(f.task as u32);
    w.i32(f.task_n);
    for u in f.ups.iter() {
        w.u8(*u as u8);
    }
    w.u32(f.disg_day);
    w.0
}

pub(super) fn load(f: &mut Farm, d: &[u8]) -> Result<(), String> {
    let mut r = Rd { d, p: 0 };
    if r.take(4)? != MAGIC {
        return Err(String::from("see ei ole Alexi talu salvestus"));
    }
    let version = r.u32()?;
    if version == 0 || version > VERSION {
        return Err(String::from("tundmatu salvestuse versioon"));
    }
    f.day = r.u32()?;
    f.tod = r.f32()?;
    f.money = r.i32()?;
    f.hp = r.f32()?;
    f.armor = r.f32()?;
    f.p = Body { x: r.f32()?, y: r.f32()?, z: r.f32()?, vy: 0.0, ground: false };
    f.yaw = r.f32()?;
    f.pitch = r.f32()?;
    f.inv = [0; NI];
    for i in 0..if version == 1 { NI_V1 } else { NI } {
        f.inv[i] = r.i32()?;
    }
    let mut flags = [false; 9];
    for v in flags.iter_mut() {
        *v = r.u8()? != 0;
    }
    [f.bucket, f.lantern, f.pump, f.feeder, f.guns[0], f.guns[1], f.guns[2], f.dark_alive, f.won_shown] = flags;
    f.gun = (r.u8()? as usize).min(2);
    f.blk = (r.u8()? as usize).min(BUILD.len() - 1);
    f.slot = (r.u8()? as usize).min(NSLOT - 1);
    f.kills = r.u32()?;
    let nruns = r.u32()? as usize;
    let mut blocks = Vec::with_capacity(f.w.b.len());
    for _ in 0..nruns {
        let b = r.take(2)?;
        let n = u16::from_le_bytes([b[0], b[1]]) as usize;
        let v = r.u8()?;
        if v as usize >= NB {
            return Err(String::from("vigane plokk"));
        }
        blocks.extend(core::iter::repeat_n(v, n));
    }
    if blocks.len() != f.w.b.len() {
        return Err(String::from("maailma suurus ei klapi"));
    }
    f.w.b = blocks;
    let nf = r.u32()? as usize;
    f.feeders.clear();
    for _ in 0..nf.min(4096) {
        let (x, y, z, kind) = (r.u8()? as i32, r.u8()? as i32, r.u8()? as i32, r.u8()?);
        let lvl = r.f32()?;
        f.feeders.push(Feeder { x, y, z, kind, lvl });
    }
    let ne = r.u32()? as usize;
    f.ents.clear();
    for _ in 0..ne.min(4096) {
        let k = match r.u8()? {
            0 => EK::Cow,
            1 => EK::Sheep,
            2 => EK::Chicken,
            _ => EK::Dog,
        };
        let (x, y, z) = (r.f32()?, r.f32()?, r.f32()?);
        let mut e = Ent::new(k, x, y, z);
        e.a = r.f32()?;
        e.hp = r.f32()?;
        e.hunger = r.f32()?;
        e.thirst = r.f32()?;
        e.product = r.u8()? != 0;
        f.ents.push(e);
    }
    if version >= 2 {
        f.task = (r.u32()? as usize).min(tasks::TASKS.len());
        f.task_n = r.i32()?;
        for u in f.ups.iter_mut() {
            *u = r.u8()? != 0;
        }
        f.disg_day = r.u32()?;
    } else {
        // the first version's map: build the new places in, hand out
        // the new start things
        let wd = core::mem::replace(&mut f.w, World::new());
        f.w = extend(wd);
        f.inv[I_SEEDS] = 6;
        f.task = 0;
        f.task_n = 0;
        f.ups = [false; NUP];
        f.disg_day = 0;
    }
    f.add_keeper();
    f.scan_crops();
    f.blood = false;
    f.parts.clear();
    f.dmg.clear();
    f.spawn_z = 0;
    f.spawn_s = 0;
    f.dyn_t = 0.0;
    f.w.relight();
    f.walk_dirty = true;
    f.topc_dirty = true;
    f.flow_t = 0.0;
    f.zone = usize::MAX;
    f.automap = false;
    f.hurt_t = 0.0;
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
