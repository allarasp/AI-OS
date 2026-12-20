//! Alexi talu: the block world. Blocks and their 16x16 textures (drawn
//! by code), the map (farm, trails, shop, the old house and its cellar,
//! forests) and light (sky light and lamp light spread like water, 0-15).

use alloc::vec;
use alloc::vec::Vec;

pub const WX: i32 = 128;
pub const WZ: i32 = 128;
pub const WY: i32 = 32;
/// The ground surface: you stand at y = G, blocks below it are ground.
pub const G: i32 = 8;
const N: usize = (WX * WZ * WY) as usize;

pub const AIR: u8 = 0;
pub const GRASS: u8 = 1;
pub const DIRT: u8 = 2;
pub const STONE: u8 = 3;
pub const COBBLE: u8 = 4;
pub const PLANKS: u8 = 5;
pub const LOG: u8 = 6;
pub const LEAVES: u8 = 7;
pub const GRAVEL: u8 = 8;
pub const SAND: u8 = 9;
pub const WATER: u8 = 10;
pub const BRICK: u8 = 11;
pub const ROOF: u8 = 12;
pub const GLASS: u8 = 13;
pub const FENCE: u8 = 14;
pub const GATE: u8 = 15;
pub const GATE_O: u8 = 16;
pub const DOOR: u8 = 17;
pub const DOOR_O: u8 = 18;
pub const LAMP: u8 = 19;
pub const TROUGH: u8 = 20;
pub const TROUGH_W: u8 = 21;
pub const MANGER: u8 = 22;
pub const MANGER_F: u8 = 23;
pub const HAY: u8 = 24;
pub const CHEST: u8 = 25;
pub const BED: u8 = 26;
pub const TABLE: u8 = 27;
pub const DARK: u8 = 28;
pub const BEDROCK: u8 = 29;
pub const OLDWOOD: u8 = 30;
pub const SHELF: u8 = 31;
pub const MOSSY: u8 = 32;
pub const DLEAVES: u8 = 33;
pub const ROOF2: u8 = 34;
pub const CHEST_O: u8 = 35;
pub const NB: usize = 36;

// extra textures (top faces)
const T_GRASS_TOP: usize = NB;
const T_LOG_TOP: usize = NB + 1;
const T_HAY_TOP: usize = NB + 2;
const T_TROUGH_TOP: usize = NB + 3;
const T_TROUGH_W_TOP: usize = NB + 4;
const T_MANGER_TOP: usize = NB + 5;
const T_MANGER_F_TOP: usize = NB + 6;
const T_CHEST_TOP: usize = NB + 7;
const T_BED_TOP: usize = NB + 8;
const T_TABLE_TOP: usize = NB + 9;
const T_FENCE_TOP: usize = NB + 10;
const T_LAMP_TOP: usize = NB + 11;
const T_CHEST_O_TOP: usize = NB + 12;
pub const NT: usize = NB + 13;

/// A transparent texel (rays pass through it).
pub const TR: u32 = 0x0100_0000;

/// Collision height of a block (0: you walk through it). Fences are
/// 1.5 high: nobody jumps over them except skinwalkers.
pub fn coll_h(b: u8) -> f32 {
    match b {
        AIR | WATER | GATE_O | DOOR_O => 0.0,
        FENCE | GATE => 1.5,
        _ => 1.0,
    }
}

/// Blocks light.
pub fn opaque(b: u8) -> bool {
    !matches!(b, AIR | WATER | GLASS | FENCE | GATE | GATE_O | DOOR_O | LEAVES | DLEAVES | LAMP | TABLE)
}

pub fn emit(b: u8) -> u8 {
    match b {
        LAMP => 15,
        DARK => 10,
        _ => 0,
    }
}

/// Drawn at full brightness.
pub fn emissive(b: u8) -> bool {
    matches!(b, LAMP | DARK)
}

/// How much a monster must hit a block to break it (0: never).
pub fn monster_hp(b: u8) -> f32 {
    match b {
        FENCE | GATE | GATE_O => 25.0,
        PLANKS => 45.0,
        OLDWOOD => 30.0,
        COBBLE => 140.0,
        DOOR | DOOR_O => 50.0,
        LAMP => 15.0,
        TROUGH | TROUGH_W | MANGER | MANGER_F => 25.0,
        GLASS => 10.0,
        HAY | TABLE => 20.0,
        LEAVES | DLEAVES => 10.0,
        _ => 0.0,
    }
}

/// Texture of a block face: 0 side, 1 top, 2 bottom.
pub fn tex_of(b: u8, face: u8) -> usize {
    match (b, face) {
        (GRASS, 1) => T_GRASS_TOP,
        (GRASS, 2) => DIRT as usize,
        (LOG, 1 | 2) => T_LOG_TOP,
        (HAY, 1 | 2) => T_HAY_TOP,
        (TROUGH, 1) => T_TROUGH_TOP,
        (TROUGH_W, 1) => T_TROUGH_W_TOP,
        (TROUGH_W, _) => TROUGH as usize,
        (MANGER, 1) => T_MANGER_TOP,
        (MANGER_F, 1) => T_MANGER_F_TOP,
        (MANGER_F, _) => MANGER as usize,
        (CHEST, 1) => T_CHEST_TOP,
        (CHEST_O, 1) => T_CHEST_O_TOP,
        (CHEST_O, _) => CHEST as usize,
        (BED, 1) => T_BED_TOP,
        (BED, 2) => PLANKS as usize,
        (TABLE, 1 | 2) => T_TABLE_TOP,
        (FENCE | GATE | GATE_O, 1 | 2) => T_FENCE_TOP,
        (DOOR | DOOR_O, 1 | 2) => PLANKS as usize,
        (LAMP, 1 | 2) => T_LAMP_TOP,
        _ => b as usize,
    }
}

pub fn hash(x: i32, y: i32, s: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263) ^ s.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

pub fn c3(r: i32, g: i32, b: i32) -> u32 {
    ((r.clamp(0, 255) as u32) << 16) | ((g.clamp(0, 255) as u32) << 8) | b.clamp(0, 255) as u32
}

/// Add d to every channel.
pub fn var(c: u32, d: i32) -> u32 {
    c3(((c >> 16) & 255) as i32 + d, ((c >> 8) & 255) as i32 + d, (c & 255) as i32 + d)
}

fn nz(x: i32, y: i32, s: u32, amp: i32) -> i32 {
    (hash(x, y, s) % (2 * amp as u32 + 1)) as i32 - amp
}

fn planks(x: i32, y: i32, base: u32, s: u32) -> u32 {
    let board = y / 4;
    if y % 4 == 3 || (x + board * 5) % 16 == 0 {
        return var(base, -45);
    }
    var(base, nz(board, 0, s, 8) + nz(x / 3, y, s + 1, 6))
}

fn stones(x: i32, y: i32, mortar: u32, stone: u32, s: u32) -> u32 {
    let row = y / 4;
    let off = (hash(row, 0, s) % 6) as i32;
    let seg = (x + off) / 5;
    if y % 4 == 0 || (x + off) % 5 == 0 {
        var(mortar, nz(x, y, s, 6))
    } else {
        var(stone, nz(seg, row, s + 1, 14) + nz(x, y, s + 2, 7))
    }
}

fn texel(id: usize, x: i32, y: i32) -> u32 {
    let wood = c3(162, 130, 78);
    match id {
        x_ if x_ == GRASS as usize => {
            let edge = 3 + (hash(x, 0, 9) % 3) as i32;
            if y < edge {
                var(c3(88, 150, 58), nz(x, y, 3, 14))
            } else {
                var(c3(134, 96, 67), nz(x, y, 4, 14))
            }
        }
        T_GRASS_TOP => var(c3(88, 152, 60), nz(x, y, 5, 16)),
        x_ if x_ == DIRT as usize => var(c3(134, 96, 67), nz(x, y, 6, 16)),
        x_ if x_ == STONE as usize => {
            if hash(x, y, 7) % 11 == 0 {
                c3(90, 90, 92)
            } else {
                var(c3(126, 126, 128), nz(x, y, 8, 14))
            }
        }
        x_ if x_ == COBBLE as usize => stones(x, y, c3(70, 70, 72), c3(120, 120, 122), 11),
        x_ if x_ == MOSSY as usize => {
            let c = stones(x, y, c3(60, 64, 58), c3(110, 114, 108), 12);
            if hash(x / 2, y / 2, 13) % 3 == 0 {
                var(c3(70, 110, 50), nz(x, y, 14, 12))
            } else {
                c
            }
        }
        x_ if x_ == PLANKS as usize => planks(x, y, wood, 15),
        x_ if x_ == OLDWOOD as usize => {
            if y % 4 == 3 && hash(x, y, 16) % 3 == 0 {
                c3(25, 22, 20)
            } else {
                planks(x, y, c3(112, 102, 88), 17)
            }
        }
        x_ if x_ == LOG as usize => {
            let dark = hash(x, 0, 18) % 3 == 0;
            var(if dark { c3(78, 60, 38) } else { c3(104, 82, 52) }, nz(x, y, 19, 8))
        }
        T_LOG_TOP => {
            let (dx, dy) = (x as f32 - 7.5, y as f32 - 7.5);
            let d = libm::sqrtf(dx * dx + dy * dy);
            if d > 6.8 {
                c3(96, 76, 48)
            } else if (d as i32) % 2 == 0 {
                c3(176, 144, 92)
            } else {
                c3(150, 120, 76)
            }
        }
        x_ if x_ == LEAVES as usize => {
            if hash(x, y, 20) % 7 == 0 {
                TR
            } else {
                var(c3(62, 124, 44), nz(x, y, 21, 26))
            }
        }
        x_ if x_ == DLEAVES as usize => {
            if hash(x, y, 22) % 8 == 0 {
                TR
            } else {
                var(c3(38, 78, 50), nz(x, y, 23, 18))
            }
        }
        x_ if x_ == GRAVEL as usize => match hash(x, y, 24) % 6 {
            0 => c3(92, 86, 80),
            1 => c3(168, 160, 150),
            _ => var(c3(132, 124, 114), nz(x, y, 25, 10)),
        },
        x_ if x_ == SAND as usize => var(c3(219, 207, 163), nz(x, y, 26, 10)),
        x_ if x_ == WATER as usize => {
            if (x + y * 3 + (hash(y, 0, 27) % 5) as i32) % 9 < 2 {
                c3(90, 140, 230)
            } else {
                var(c3(48, 92, 200), nz(x, y, 28, 8))
            }
        }
        x_ if x_ == BRICK as usize => {
            let row = y / 4;
            let off = if row % 2 == 0 { 0 } else { 4 };
            if y % 4 == 3 || (x + off) % 8 == 7 {
                c3(180, 175, 168)
            } else {
                var(c3(152, 62, 46), nz((x + off) / 8, row, 29, 12) + nz(x, y, 30, 6))
            }
        }
        x_ if x_ == ROOF as usize || x_ == ROOF2 as usize => {
            let base = if id == ROOF as usize { c3(122, 52, 40) } else { c3(78, 84, 100) };
            let row = y / 4;
            let off = if row % 2 == 0 { 0 } else { 2 };
            if y % 4 == 3 || (x + off) % 4 == 0 {
                var(base, -40)
            } else {
                var(base, nz((x + off) / 4, row, 31, 10) + nz(x, y, 32, 5))
            }
        }
        x_ if x_ == GLASS as usize => {
            if x == 0 || y == 0 || x == 15 || y == 15 {
                c3(210, 220, 228)
            } else if (x + y == 6 || x + y == 7 || x + y == 20) && x > 1 && y > 1 {
                c3(230, 240, 250)
            } else {
                TR
            }
        }
        x_ if x_ == FENCE as usize => {
            if (6..10).contains(&x) || (3..6).contains(&y) || (9..12).contains(&y) {
                var(c3(150, 114, 70), nz(x, y, 33, 10) + if (6..10).contains(&x) { 0 } else { -12 })
            } else {
                TR
            }
        }
        T_FENCE_TOP => {
            if (6..10).contains(&x) && (6..10).contains(&y) {
                c3(170, 134, 86)
            } else {
                TR
            }
        }
        x_ if x_ == GATE as usize => {
            if x < 2 || x > 13 || (3..6).contains(&y) || (9..12).contains(&y) || (x - y).abs() <= 1 {
                var(c3(176, 134, 82), nz(x, y, 34, 10))
            } else {
                TR
            }
        }
        x_ if x_ == GATE_O as usize => {
            if x < 2 || x > 13 {
                var(c3(176, 134, 82), nz(x, y, 34, 10))
            } else {
                TR
            }
        }
        x_ if x_ == DOOR as usize => {
            if (11..14).contains(&x) && (7..10).contains(&y) {
                c3(40, 40, 44)
            } else if x == 0 || x == 15 || x % 5 == 4 {
                c3(96, 70, 40)
            } else {
                var(c3(140, 102, 60), nz(x, y / 3, 35, 8))
            }
        }
        x_ if x_ == DOOR_O as usize => {
            if x < 2 {
                c3(120, 88, 50)
            } else {
                TR
            }
        }
        x_ if x_ == LAMP as usize => {
            let inside = (3..13).contains(&x) && (2..14).contains(&y);
            if !inside {
                TR
            } else if x == 3 || x == 12 || y == 2 || y == 13 || x == 7 {
                c3(52, 50, 54)
            } else {
                c3(255, 214 + (hash(x, y, 36) % 30) as i32, 120)
            }
        }
        T_LAMP_TOP => {
            if (4..12).contains(&x) && (4..12).contains(&y) {
                c3(52, 50, 54)
            } else {
                TR
            }
        }
        x_ if x_ == TROUGH as usize => planks(x, y, c3(120, 92, 56), 37),
        T_TROUGH_TOP | T_TROUGH_W_TOP | T_MANGER_TOP | T_MANGER_F_TOP => {
            if x < 2 || x > 13 || y < 2 || y > 13 {
                c3(120, 92, 56)
            } else {
                match id {
                    T_TROUGH_W_TOP => var(c3(56, 104, 210), nz(x, y, 38, 10)),
                    T_MANGER_F_TOP => var(c3(212, 186, 90), nz(x, y, 39, 20)),
                    _ => c3(64, 46, 30),
                }
            }
        }
        x_ if x_ == MANGER as usize => {
            if x % 4 == 0 || y < 2 || y > 13 {
                c3(118, 88, 52)
            } else {
                c3(70, 52, 34)
            }
        }
        x_ if x_ == HAY as usize => {
            if (3..5).contains(&y) || (11..13).contains(&y) {
                c3(140, 100, 50)
            } else {
                var(c3(210, 182, 84), nz(x, 0, 40, 18) + nz(x, y, 41, 6))
            }
        }
        T_HAY_TOP => var(c3(206, 178, 82), nz(x + y, x - y, 42, 20)),
        x_ if x_ == CHEST as usize => {
            if (7..10).contains(&x) && (5..9).contains(&y) {
                c3(170, 170, 176)
            } else if x == 0 || x == 15 || y == 0 || y == 15 || y == 6 {
                c3(80, 56, 30)
            } else {
                var(c3(150, 106, 54), nz(x, y, 43, 8))
            }
        }
        T_CHEST_TOP => {
            if x == 0 || x == 15 || y == 0 || y == 15 {
                c3(80, 56, 30)
            } else {
                planks(x, y, c3(150, 106, 54), 44)
            }
        }
        T_CHEST_O_TOP => {
            if x < 2 || x > 13 || y < 2 || y > 13 {
                c3(80, 56, 30)
            } else {
                c3(36, 26, 18)
            }
        }
        x_ if x_ == BED as usize => {
            if y > 9 {
                planks(x, y, wood, 45)
            } else {
                var(c3(176, 40, 40), nz(x, y, 46, 8))
            }
        }
        T_BED_TOP => {
            if y < 5 {
                var(c3(236, 236, 236), nz(x, y, 47, 6))
            } else {
                var(c3(176, 40, 40), nz(x, y, 48, 8))
            }
        }
        x_ if x_ == TABLE as usize => {
            if x < 3 || x > 12 || y < 3 {
                planks(x, y, c3(140, 104, 62), 49)
            } else {
                TR
            }
        }
        T_TABLE_TOP => planks(x, y, c3(150, 112, 66), 50),
        x_ if x_ == DARK as usize => {
            let v = hash(x / 2, y / 2, 51) % 7;
            if v == 0 || (x + y) % 7 == 0 && hash(x, y, 52) % 2 == 0 {
                c3(190, 80, 255)
            } else {
                var(c3(26, 14, 36), nz(x, y, 53, 8))
            }
        }
        x_ if x_ == BEDROCK as usize => var(c3(44, 44, 46), nz(x, y, 54, 14)),
        x_ if x_ == SHELF as usize => {
            if y % 8 == 7 || x == 0 || x == 15 {
                c3(110, 80, 46)
            } else if y % 8 < 2 {
                c3(40, 30, 20)
            } else {
                let item = hash(x / 3, y / 8, 55);
                match item % 5 {
                    0 => c3(200, 60, 50),
                    1 => c3(60, 120, 200),
                    2 => c3(220, 200, 80),
                    3 => c3(90, 170, 90),
                    _ => c3(40, 30, 20),
                }
            }
        }
        _ => c3(255, 0, 255),
    }
}

pub fn make_tex() -> Vec<[u32; 256]> {
    let mut v = Vec::with_capacity(NT);
    for id in 0..NT {
        let mut t = [0u32; 256];
        for y in 0..16 {
            for x in 0..16 {
                t[(y * 16 + x) as usize] = texel(id, x, y);
            }
        }
        v.push(t);
    }
    v
}

pub struct World {
    pub b: Vec<u8>,
    /// light: sky in the high nibble, lamps in the low one
    pub l: Vec<u8>,
}

#[inline]
pub fn idx(x: i32, y: i32, z: i32) -> usize {
    ((y * WZ + z) * WX + x) as usize
}

#[inline]
pub fn inb(x: i32, y: i32, z: i32) -> bool {
    (0..WX).contains(&x) && (0..WY).contains(&y) && (0..WZ).contains(&z)
}

impl World {
    pub fn new() -> World {
        World { b: vec![AIR; N], l: vec![0; N] }
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32, z: i32) -> u8 {
        if inb(x, y, z) {
            self.b[idx(x, y, z)]
        } else if y < 0 {
            BEDROCK
        } else {
            AIR
        }
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, b: u8) {
        if inb(x, y, z) {
            self.b[idx(x, y, z)] = b;
        }
    }

    #[inline]
    pub fn light(&self, x: i32, y: i32, z: i32) -> u8 {
        if inb(x, y, z) {
            self.l[idx(x, y, z)]
        } else if y < 0 {
            0
        } else {
            0xf0
        }
    }

    fn fill(&mut self, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32, b: u8) {
        for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    self.set(x, y, z, b);
                }
            }
        }
    }

    /// Recompute all light: sky light falls straight down until a solid
    /// block and spreads sideways, losing one step per block; lamps the
    /// same from their own level.
    pub fn relight(&mut self) {
        for v in self.l.iter_mut() {
            *v = 0;
        }
        let mut q: Vec<u32> = Vec::with_capacity(1 << 19);
        for z in 0..WZ {
            for x in 0..WX {
                let mut s: i32 = 15;
                let mut y = WY - 1;
                while y >= 0 {
                    let i = idx(x, y, z);
                    let b = self.b[i];
                    if opaque(b) {
                        break;
                    }
                    if matches!(b, LEAVES | DLEAVES | WATER) {
                        s -= 2;
                        if s <= 0 {
                            break;
                        }
                    }
                    self.l[i] = (s as u8) << 4;
                    q.push(i as u32);
                    y -= 1;
                }
            }
        }
        self.spread(&mut q, 4);
        q.clear();
        for i in 0..N {
            let e = emit(self.b[i]);
            if e > 0 {
                self.l[i] = (self.l[i] & 0xf0) | e;
                q.push(i as u32);
            }
        }
        self.spread(&mut q, 0);
    }

    fn spread(&mut self, q: &mut Vec<u32>, shift: u32) {
        let mask: u8 = 0x0f << shift;
        let mut h = 0;
        while h < q.len() {
            let i = q[h] as usize;
            h += 1;
            let v = ((self.l[i] & mask) >> shift) as i32;
            if v <= 1 {
                continue;
            }
            let x = (i as i32) % WX;
            let z = ((i as i32) / WX) % WZ;
            let y = (i as i32) / (WX * WZ);
            for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                let (nx, ny, nz_) = (x + dx, y + dy, z + dz);
                if !inb(nx, ny, nz_) {
                    continue;
                }
                let j = idx(nx, ny, nz_);
                let bj = self.b[j];
                if opaque(bj) {
                    continue;
                }
                let nv = v - if matches!(bj, LEAVES | DLEAVES | WATER) { 2 } else { 1 };
                if nv > ((self.l[j] & mask) >> shift) as i32 {
                    self.l[j] = (self.l[j] & !mask) | ((nv as u8) << shift);
                    q.push(j as u32);
                }
            }
        }
    }
}

// ---------------------------------------------------------------- the map

/// A named place (shown when Alex walks in, and on the map).
pub struct Zone {
    pub name: &'static str,
    pub x0: i32,
    pub z0: i32,
    pub x1: i32,
    pub z1: i32,
}

pub const ZONES: [Zone; 9] = [
    Zone { name: "Kodu", x0: 14, z0: 76, x1: 22, z1: 84 },
    Zone { name: "Kaev", x0: 18, z0: 69, x1: 22, z1: 73 },
    Zone { name: "Laut", x0: 30, z0: 88, x1: 40, z1: 98 },
    Zone { name: "Karjamaa", x0: 26, z0: 64, x1: 52, z1: 87 },
    Zone { name: "Pood", x0: 68, z0: 16, x1: 84, z1: 28 },
    Zone { name: "Naabri maja", x0: 46, z0: 22, x1: 54, z1: 30 },
    Zone { name: "Jahionn", x0: 99, z0: 38, x1: 105, z1: 44 },
    Zone { name: "Vana maja", x0: 104, z0: 92, x1: 116, z1: 104 },
    Zone { name: "Tiik", x0: 2, z0: 47, x1: 14, z1: 58 },
];

pub const SHOP: usize = 4;
pub const BARN: usize = 2;
pub const OLD_HOUSE: usize = 7;

/// Where Alex wakes up (the bed at home).
pub const BED_SPOT: (f32, f32) = (18.5, 80.5);
/// Where monsters come out (in the old house, by the cellar).
pub const MONSTER_SPOT: (f32, f32) = (108.5, 100.5);
pub const KEEPER_SPOT: (f32, f32) = (76.5, 19.5);
/// Animals go here for the night.
pub const BARN_SPOT: (f32, f32) = (35.5, 93.5);
/// Bought animals appear here.
pub const PEN_SPOT: (f32, f32) = (40.5, 79.5);
/// The dark stone in the old house's cellar.
pub const DARK_AT: (i32, i32, i32) = (110, 3, 99);

/// Chests: position and what is inside (loot id).
pub const CHESTS: [(i32, i32, i32, u8); 4] = [(21, G, 77, 0), (47, G, 23, 1), (100, G, 43, 2), (107, 3, 101, 3)];

/// Troughs (0) and mangers (1) that are there from the start.
pub const FEEDERS: [(i32, i32, i32, u8); 6] = [(43, G, 86, 0), (44, G, 86, 0), (46, G, 86, 1), (47, G, 86, 1), (31, G, 95, 0), (31, G, 92, 1)];

/// Gravel trails (from, to), 3 wide.
const TRAILS: [(i32, i32, i32, i32); 13] = [
    (40, 63, 40, 34),
    (40, 34, 102, 34),
    (76, 29, 76, 34),
    (50, 31, 50, 34),
    (102, 34, 102, 37),
    (53, 76, 100, 76),
    (100, 76, 100, 98),
    (100, 98, 103, 98),
    (23, 80, 25, 80),
    (20, 73, 20, 75),
    (20, 74, 24, 74),
    (24, 74, 24, 79),
    (40, 63, 40, 63),
];

fn smooth_noise(x: i32, z: i32, cell: i32, s: u32) -> f32 {
    let (gx, gz) = (x.div_euclid(cell), z.div_euclid(cell));
    let (fx, fz) = ((x.rem_euclid(cell)) as f32 / cell as f32, (z.rem_euclid(cell)) as f32 / cell as f32);
    let v = |a: i32, b: i32| (hash(a, b, s) % 1000) as f32 / 1000.0;
    let sm = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sz) = (sm(fx), sm(fz));
    let a = v(gx, gz) + (v(gx + 1, gz) - v(gx, gz)) * sx;
    let b = v(gx, gz + 1) + (v(gx + 1, gz + 1) - v(gx, gz + 1)) * sx;
    a + (b - a) * sz
}

struct Gen {
    w: World,
    /// columns kept flat and free of trees
    mask: Vec<bool>,
    surf: Vec<i32>,
}

impl Gen {
    fn mark(&mut self, x0: i32, z0: i32, x1: i32, z1: i32, m: i32) {
        for z in (z0 - m).max(0)..=(z1 + m).min(WZ - 1) {
            for x in (x0 - m).max(0)..=(x1 + m).min(WX - 1) {
                self.mask[(z * WX + x) as usize] = true;
            }
        }
    }

    fn masked(&self, x: i32, z: i32) -> bool {
        !(0..WX).contains(&x) || !(0..WZ).contains(&z) || self.mask[(z * WX + x) as usize]
    }

    /// A house: floor, walls (lower row `base`, the rest `wall`), log
    /// corners, a gable roof with its ridge along x.
    #[allow(clippy::too_many_arguments)]
    fn house(&mut self, x0: i32, z0: i32, x1: i32, z1: i32, h: i32, base: u8, wall: u8, roof: u8, floor: u8, corners: u8) {
        let w = &mut self.w;
        w.fill(x0, G - 1, z0, x1, G - 1, z1, floor);
        w.fill(x0, G, z0, x1, G + h + 8, z1, AIR);
        for y in G..G + h {
            let b = if y == G { base } else { wall };
            for x in x0..=x1 {
                w.set(x, y, z0, b);
                w.set(x, y, z1, b);
            }
            for z in z0..=z1 {
                w.set(x0, y, z, b);
                w.set(x1, y, z, b);
            }
            for (x, z) in [(x0, z0), (x1, z0), (x0, z1), (x1, z1)] {
                w.set(x, y, z, corners);
            }
        }
        let mut k = 0;
        loop {
            let (za, zb) = (z0 - 1 + k, z1 + 1 - k);
            if za > zb {
                break;
            }
            let y = G + h + k;
            for x in x0 - 1..=x1 + 1 {
                w.set(x, y, za, roof);
                w.set(x, y, zb, roof);
            }
            for z in za + 1..zb {
                w.set(x0, y, z, wall);
                w.set(x1, y, z, wall);
            }
            k += 1;
        }
    }

    fn door(&mut self, x: i32, z: i32, b: u8) {
        self.w.set(x, G, z, b);
        self.w.set(x, G + 1, z, b);
    }

    fn lamp_post(&mut self, x: i32, z: i32) {
        self.w.set(x, G, z, LOG);
        self.w.set(x, G + 1, z, LOG);
        self.w.set(x, G + 2, z, LAMP);
    }

    fn tree(&mut self, x: i32, z: i32, spruce: bool, r: u32) {
        let s = self.surf[(z * WX + x) as usize];
        if self.w.get(x, s - 1, z) != GRASS {
            return;
        }
        let w = &mut self.w;
        if spruce {
            let th = 6 + (r % 3) as i32;
            for y in s..s + th {
                w.set(x, y, z, LOG);
            }
            for (k, rad) in [2i32, 2, 1, 2, 1, 1, 0].iter().enumerate() {
                let y = s + 2 + k as i32;
                for dz in -rad..=*rad {
                    for dx in -rad..=*rad {
                        if dx * dx + dz * dz <= rad * rad + 1 && w.get(x + dx, y, z + dz) == AIR {
                            w.set(x + dx, y, z + dz, DLEAVES);
                        }
                    }
                }
            }
            w.set(x, s + th, z, DLEAVES);
        } else {
            let th = 4 + (r % 2) as i32;
            for y in s..s + th {
                w.set(x, y, z, LOG);
            }
            for (k, rad) in [2i32, 2, 1, 1].iter().enumerate() {
                let y = s + th - 2 + k as i32;
                for dz in -rad..=*rad {
                    for dx in -rad..=*rad {
                        let corner = dx.abs() == *rad && dz.abs() == *rad;
                        if corner && hash(x + dx, z + dz, r) % 2 == 0 {
                            continue;
                        }
                        if w.get(x + dx, y, z + dz) == AIR {
                            w.set(x + dx, y, z + dz, LEAVES);
                        }
                    }
                }
            }
        }
    }
}

/// Build the whole map.
pub fn generate() -> World {
    let mut g = Gen { w: World::new(), mask: vec![false; (WX * WZ) as usize], surf: vec![G; (WX * WZ) as usize] };
    for z in &ZONES {
        g.mark(z.x0, z.z0, z.x1, z.z1, 2);
    }
    for &(x0, z0, x1, z1) in TRAILS.iter() {
        g.mark(x0.min(x1), z0.min(z1), x0.max(x1), z0.max(z1), 2);
    }
    // terrain: gentle hills away from the farm, the trails and the houses
    for z in 0..WZ {
        for x in 0..WX {
            let mut s = G;
            if !g.masked(x, z) {
                let near = (-2..=2).any(|d| g.masked(x + d, z) || g.masked(x, z + d));
                let n = smooth_noise(x, z, 14, 77) * 0.7 + smooth_noise(x, z, 6, 78) * 0.3;
                if !near && n > 0.66 {
                    s += 1;
                    if n > 0.76 {
                        s += 1;
                    }
                }
            }
            g.surf[(z * WX + x) as usize] = s;
            let w = &mut g.w;
            w.set(x, 0, z, BEDROCK);
            for y in 1..s - 4 {
                w.set(x, y, z, STONE);
            }
            for y in s - 4..s - 1 {
                w.set(x, y, z, DIRT);
            }
            w.set(x, s - 1, z, GRASS);
        }
    }
    // trails
    for &(x0, z0, x1, z1) in TRAILS.iter() {
        for z in z0.min(z1) - 1..=z0.max(z1) + 1 {
            for x in x0.min(x1) - 1..=x0.max(x1) + 1 {
                if g.w.get(x, G - 1, z) == GRASS && hash(x, z, 60) % 9 != 0 {
                    g.w.set(x, G - 1, z, GRAVEL);
                }
            }
        }
    }
    // the pond
    for z in 47..=58 {
        for x in 2..=14 {
            let (dx, dz) = ((x as f32 - 8.0) / 5.5, (z as f32 - 52.5) / 4.6);
            let d = dx * dx + dz * dz;
            if d < 0.75 {
                g.w.set(x, G - 1, z, WATER);
                g.w.set(x, G - 2, z, WATER);
                g.w.set(x, G - 3, z, SAND);
            } else if d < 1.2 {
                g.w.set(x, G - 1, z, SAND);
            }
        }
    }
    // home
    g.house(14, 76, 22, 84, 4, COBBLE, PLANKS, ROOF, PLANKS, LOG);
    g.door(22, 80, DOOR);
    for x in [17, 19] {
        g.w.set(x, G + 1, 76, GLASS);
        g.w.set(x, G + 1, 84, GLASS);
    }
    g.w.set(14, G + 1, 80, GLASS);
    g.w.set(15, G, 82, BED);
    g.w.set(15, G, 83, BED);
    g.w.set(21, G, 77, CHEST);
    g.w.set(18, G, 77, TABLE);
    g.w.set(17, G, 77, TABLE);
    g.w.set(18, G + 3, 80, LAMP);
    g.lamp_post(24, 78);
    // the well
    g.w.fill(19, G, 70, 21, G, 72, COBBLE);
    g.w.fill(20, G - 5, 71, 20, G - 5, 71, COBBLE);
    g.w.fill(20, G - 4, 71, 20, G, 71, AIR);
    g.w.fill(20, G - 4, 71, 20, G - 1, 71, WATER);
    g.w.fill(19, G + 1, 70, 19, G + 2, 70, LOG);
    g.w.fill(21, G + 1, 72, 21, G + 2, 72, LOG);
    g.w.fill(19, G + 3, 70, 21, G + 3, 72, PLANKS);
    // the pen: fence around, gates, troughs and mangers
    for x in 26..=52 {
        g.w.set(x, G, 64, FENCE);
        if !(30..=40).contains(&x) {
            g.w.set(x, G, 88, FENCE);
        }
    }
    for z in 64..=88 {
        g.w.set(26, G, z, FENCE);
        g.w.set(52, G, z, FENCE);
    }
    g.w.set(40, G, 64, GATE);
    g.w.set(26, G, 80, GATE);
    g.w.set(52, G, 76, GATE);
    for &(x, y, z, k) in FEEDERS.iter() {
        g.w.set(x, y, z, if k == 0 { TROUGH } else { MANGER_F });
    }
    g.lamp_post(38, 62);
    g.lamp_post(54, 74);
    // the barn
    g.house(30, 88, 40, 98, 5, COBBLE, PLANKS, ROOF, PLANKS, LOG);
    g.door(35, 88, DOOR_O);
    g.door(36, 88, DOOR_O);
    for z in [92, 94] {
        g.w.set(30, G + 2, z, GLASS);
        g.w.set(40, G + 2, z, GLASS);
    }
    for &(x, y, z) in &[(38, G, 97), (39, G, 97), (39, G, 96), (39, G + 1, 97), (38, G, 89), (39, G, 89)] {
        g.w.set(x, y, z, HAY);
    }
    g.w.set(35, G + 4, 93, LAMP);
    // the shop
    g.house(68, 16, 84, 28, 5, BRICK, BRICK, ROOF2, PLANKS, BRICK);
    g.door(76, 28, DOOR);
    for x in [71, 72, 80, 81] {
        g.w.fill(x, G + 1, 28, x, G + 2, 28, GLASS);
    }
    for z in [20, 24] {
        g.w.fill(68, G + 1, z, 68, G + 2, z, GLASS);
        g.w.fill(84, G + 1, z, 84, G + 2, z, GLASS);
    }
    g.w.fill(69, G, 17, 83, G + 2, 17, SHELF);
    g.w.fill(70, G, 22, 82, G, 22, PLANKS);
    g.w.fill(69, G, 18, 69, G + 1, 18, HAY);
    g.w.set(83, G, 18, CHEST_O);
    for &(x, z) in &[(72, 24), (80, 24), (76, 19)] {
        g.w.set(x, G + 4, z, LAMP);
    }
    g.lamp_post(74, 30);
    g.lamp_post(78, 30);
    // the neighbour's house, long empty
    g.house(46, 22, 54, 30, 4, OLDWOOD, OLDWOOD, ROOF, OLDWOOD, LOG);
    g.door(50, 30, DOOR_O);
    for &(x, y, z) in &[(47, G + 1, 22), (52, G + 2, 22), (46, G + 1, 26), (54, G + 2, 25), (48, G + 1, 30)] {
        g.w.set(x, y, z, AIR);
    }
    g.w.set(47, G, 23, CHEST);
    g.w.set(53, G, 23, BED);
    g.w.set(53, G, 24, BED);
    g.w.set(49, G, 26, TABLE);
    // the hunter's cabin
    g.house(99, 38, 105, 44, 4, LOG, LOG, ROOF, PLANKS, LOG);
    g.door(102, 38, DOOR);
    g.w.set(99, G + 1, 41, GLASS);
    g.w.set(105, G + 1, 41, GLASS);
    g.w.set(100, G, 43, CHEST);
    g.w.set(104, G, 43, TABLE);
    // the old house: mossy, broken, a cellar with the dark stone
    g.house(104, 92, 116, 104, 5, MOSSY, OLDWOOD, ROOF, OLDWOOD, LOG);
    g.w.fill(104, G, 97, 104, G + 1, 98, AIR);
    for z in 93..104 {
        for y in G + 1..G + 4 {
            for x in [104, 116] {
                if hash(x, y * 31 + z, 61) % 6 == 0 {
                    g.w.set(x, y, z, AIR);
                }
            }
        }
    }
    for x in 105..116 {
        for y in G + 1..G + 4 {
            for z in [92, 104] {
                if hash(x, y * 31 + z, 62) % 6 == 0 {
                    g.w.set(x, y, z, AIR);
                }
            }
        }
    }
    g.w.fill(105, 2, 92, 116, 2, 104, STONE);
    g.w.fill(106, 3, 93, 115, 6, 103, AIR);
    for i in 0..5 {
        let z = 94 + i;
        let h = 7 - i;
        for y in 3..h {
            g.w.set(115, y, z, COBBLE);
        }
        for y in h..=7 {
            g.w.set(115, y, z, AIR);
        }
    }
    g.w.set(DARK_AT.0, DARK_AT.1, DARK_AT.2, DARK);
    g.w.set(DARK_AT.0, DARK_AT.1 + 1, DARK_AT.2, DARK);
    g.w.set(107, 3, 101, CHEST);
    g.w.set(108, G, 94, TABLE);
    // trees: dark spruce forest around the old house and in the north-east,
    // a ring at the map's edge, oaks here and there
    let mut seed = 0x9e37_79b9u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..2600 {
        let r = rnd();
        let (x, z) = ((r % WX as u32) as i32, ((r >> 8) % WZ as u32) as i32);
        let forest = (x > 86 && z > 80) || (x > 84 && z < 30) || x < 5 || z < 5 || x > 122 || z > 122 || (x > 56 && x < 96 && z > 84);
        let p = rnd() % 100;
        if p >= if forest { 40 } else { 3 } {
            continue;
        }
        if (-3..=3).any(|d| g.masked(x + d, z) || g.masked(x, z + d)) {
            continue;
        }
        let crowded = (-2..=2).any(|dz| (-2..=2).any(|dx| g.w.get(x + dx, g.surf[(z * WX + x) as usize], z + dz) == LOG));
        if crowded {
            continue;
        }
        let spruce = (x > 86 && z > 74) || (x > 84 && z < 30) || (forest && rnd() % 3 == 0);
        g.tree(x, z, spruce, rnd());
    }
    let mut w = g.w;
    w.relight();
    w
}
