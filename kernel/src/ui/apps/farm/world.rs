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
pub const WHEAT0: u8 = 36;
pub const WHEAT1: u8 = 37;
pub const WHEAT2: u8 = 38;
pub const WHEAT3: u8 = 39;
pub const FARMLAND: u8 = 40;
pub const FARMW: u8 = 41;
pub const LADDER: u8 = 42;
pub const GRAVE: u8 = 43;
pub const IRONFENCE: u8 = 44;
pub const TRAP: u8 = 45;
pub const ANVIL: u8 = 46;
pub const FORGE: u8 = 47;
pub const NB: usize = 48;

// extra textures (top faces, parts of shaped blocks)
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
const T_POST: usize = NB + 13;
const T_DOOR_UP: usize = NB + 14;
const T_IRON: usize = NB + 15;
const T_BARS: usize = NB + 16;
const T_PILLOW: usize = NB + 17;
const T_FARM_TOP: usize = NB + 18;
const T_FARMW_TOP: usize = NB + 19;
const T_TRAP_TOP: usize = NB + 20;
const T_FORGE_TOP: usize = NB + 21;
const T_WATER_IN: usize = NB + 22;
const T_HAY_IN: usize = NB + 23;
const T_BED_SIDE: usize = NB + 24;
const T_GRAVE_TOP: usize = NB + 25;
pub const NT: usize = NB + 26;

/// A transparent texel (rays pass through it).
pub const TR: u32 = 0x0100_0000;

/// Collision height of a block (0: you walk through it). Fences are
/// 1.5 high: nobody jumps over them except skinwalkers.
pub fn coll_h(b: u8) -> f32 {
    match b {
        AIR | WATER | GATE_O | DOOR_O | WHEAT0 | WHEAT1 | WHEAT2 | WHEAT3 | LADDER | TRAP => 0.0,
        FENCE | GATE | IRONFENCE => 1.5,
        TROUGH | TROUGH_W | MANGER | MANGER_F => 0.75,
        BED => 0.5625,
        CHEST | CHEST_O | ANVIL => 0.875,
        _ => 1.0,
    }
}

/// Drawn from parts (boxes smaller than the block), not as a cube.
pub fn shaped(b: u8) -> bool {
    matches!(
        b,
        FENCE | GATE | GATE_O | DOOR | DOOR_O | LAMP | TROUGH | TROUGH_W | MANGER | MANGER_F | CHEST | CHEST_O | BED | TABLE | WHEAT0 | WHEAT1 | WHEAT2 | WHEAT3 | LADDER | GRAVE | IRONFENCE | TRAP | ANVIL
    )
}

/// Blocks light.
pub fn opaque(b: u8) -> bool {
    !shaped(b) && !matches!(b, AIR | WATER | GLASS | LEAVES | DLEAVES)
}

pub fn emit(b: u8) -> u8 {
    match b {
        LAMP => 15,
        FORGE => 13,
        DARK => 10,
        _ => 0,
    }
}

/// Drawn at full brightness.
pub fn emissive(b: u8) -> bool {
    matches!(b, LAMP | DARK | FORGE)
}

/// How much a monster must hit a block to break it (0: never).
pub fn monster_hp(b: u8) -> f32 {
    match b {
        FENCE | GATE | GATE_O => 25.0,
        IRONFENCE => 110.0,
        PLANKS => 45.0,
        OLDWOOD => 30.0,
        COBBLE => 140.0,
        DOOR | DOOR_O => 50.0,
        LAMP | LADDER => 15.0,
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
        (FARMLAND, 1) => T_FARM_TOP,
        (FARMW, 1) => T_FARMW_TOP,
        (FARMLAND | FARMW, _) => DIRT as usize,
        (FORGE, 1) => T_FORGE_TOP,
        (FORGE, 2) => COBBLE as usize,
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
        // rails: horizontal grain
        x_ if x_ == FENCE as usize || x_ == GATE as usize || x_ == GATE_O as usize => {
            let base = if id == FENCE as usize { c3(150, 114, 70) } else { c3(170, 130, 80) };
            var(base, nz(x / 5, y, 33, 8) + if y % 3 == 0 { -10 } else { 0 })
        }
        // posts and legs: vertical grain
        T_POST => var(c3(138, 102, 60), nz(x, y / 5, 34, 7) + if x % 4 == 0 { -16 } else { 0 }),
        T_FENCE_TOP => {
            let (dx, dy) = (x as f32 - 7.5, y as f32 - 7.5);
            let r = libm::sqrtf(dx * dx + dy * dy) as i32;
            var(c3(176, 140, 90), if r % 3 == 0 { -14 } else { 0 })
        }
        // the lower half of a door: boards, a brace, the handle
        x_ if x_ == DOOR as usize || x_ == DOOR_O as usize => {
            if (12..14).contains(&x) && (1..4).contains(&y) {
                c3(40, 40, 44)
            } else if x == 0 || x == 15 || y == 15 {
                c3(90, 64, 36)
            } else if (x - (15 - y)).abs() <= 1 && (2..14).contains(&x) {
                var(c3(116, 84, 48), nz(x, y, 35, 5))
            } else if x % 4 == 3 {
                c3(104, 76, 42)
            } else {
                var(c3(146, 108, 64), nz(x, y / 3, 35, 8))
            }
        }
        // the upper half: a small window
        T_DOOR_UP => {
            if x == 0 || x == 15 || y == 0 {
                c3(90, 64, 36)
            } else if (3..13).contains(&x) && (3..10).contains(&y) {
                if x == 3 || x == 12 || y == 3 || y == 9 || x == 7 || x == 8 || y == 6 {
                    c3(96, 70, 40)
                } else {
                    var(c3(150, 190, 214), if x + y == 9 || x + y == 10 { 40 } else { 0 })
                }
            } else if x % 4 == 3 {
                c3(104, 76, 42)
            } else {
                var(c3(146, 108, 64), nz(x, y / 3, 36, 8))
            }
        }
        T_IRON => var(c3(74, 76, 84), nz(x, y, 37, 6) + if (x + y) % 7 == 0 { 18 } else { 0 }),
        T_BARS => {
            if x % 4 == 1 || x % 4 == 2 || y == 1 || y == 2 || y == 13 || y == 14 {
                var(c3(64, 66, 74), if x % 4 == 1 { 16 } else { 0 })
            } else {
                TR
            }
        }
        T_PILLOW => var(c3(236, 236, 230), nz(x, y, 47, 6)),
        T_BED_SIDE => {
            if y < 11 {
                var(c3(176, 40, 40), nz(x, y, 46, 8) + if y == 10 { -30 } else { 0 })
            } else {
                planks(x, y, c3(150, 112, 66), 45)
            }
        }
        T_FARM_TOP | T_FARMW_TOP => {
            let base = if id == T_FARM_TOP { c3(112, 78, 50) } else { c3(72, 50, 34) };
            var(base, nz(x, y, 56, 9) + if y % 4 == 0 { -22 } else if y % 4 == 2 { 8 } else { 0 })
        }
        T_TRAP_TOP => {
            let (dx, dy) = (x as f32 - 7.5, y as f32 - 7.5);
            let r = libm::sqrtf(dx * dx + dy * dy);
            if r < 2.2 {
                c3(150, 120, 60)
            } else if r > 4.2 && r < 5.8 && (x + y) % 2 == 0 {
                c3(200, 204, 212)
            } else if r > 5.8 {
                c3(84, 86, 94)
            } else {
                c3(56, 58, 64)
            }
        }
        x_ if x_ == FORGE as usize => {
            if (4..12).contains(&x) && (7..15).contains(&y) {
                match hash(x, y, 57) % 4 {
                    0 => c3(255, 230, 120),
                    1 => c3(255, 140, 30),
                    _ => c3(220, 80, 20),
                }
            } else {
                stones(x, y, c3(50, 46, 44), c3(96, 90, 86), 58)
            }
        }
        T_FORGE_TOP => {
            if (4..12).contains(&x) && (4..12).contains(&y) {
                if hash(x, y, 59) % 3 == 0 {
                    c3(255, 200, 80)
                } else {
                    c3(200, 60, 16)
                }
            } else {
                stones(x, y, c3(50, 46, 44), c3(96, 90, 86), 60)
            }
        }
        T_WATER_IN => {
            if (x * 3 + y * 5) % 11 == 0 {
                c3(110, 160, 240)
            } else {
                var(c3(52, 100, 206), nz(x, y, 61, 8))
            }
        }
        T_HAY_IN => var(c3(214, 186, 88), nz(x + y, x - y, 62, 22)),
        x_ if x_ == GRAVE as usize => {
            if ((7..9).contains(&x) && (4..12).contains(&y)) || ((5..11).contains(&x) && (6..8).contains(&y)) {
                c3(70, 70, 76)
            } else if hash(x / 2, y / 2, 63) % 5 == 0 {
                var(c3(90, 116, 70), nz(x, y, 64, 10))
            } else {
                var(c3(128, 128, 134), nz(x, y, 65, 10))
            }
        }
        T_GRAVE_TOP => var(c3(132, 132, 138), nz(x, y, 66, 10)),
        x_ if x_ == LADDER as usize => {
            if (2..4).contains(&x) || (12..14).contains(&x) {
                var(c3(128, 94, 56), nz(x, y / 4, 67, 6))
            } else if y % 4 == 1 {
                var(c3(150, 112, 66), nz(x, y, 68, 6))
            } else {
                TR
            }
        }
        x_ if (WHEAT0 as usize..=WHEAT3 as usize).contains(&x_) => {
            let stage = (id - WHEAT0 as usize) as i32;
            if hash(x, 0, 69) % 3 == 0 {
                return TR;
            }
            let top = [12, 8, 4, 1][stage as usize] + (hash(x, 1, 70) % 3) as i32;
            if y < top {
                TR
            } else if stage == 3 && y < top + 5 {
                if (x + y) % 2 == 0 {
                    c3(196, 150, 50)
                } else {
                    c3(232, 196, 90)
                }
            } else {
                let c = [c3(84, 168, 52), c3(96, 160, 48), c3(160, 176, 64), c3(208, 178, 76)][stage as usize];
                var(c, nz(x, y, 71, 10))
            }
        }
        x_ if x_ == LAMP as usize => {
            if x == 4 || x == 11 || y == 6 || y == 15 || x == 8 {
                c3(52, 50, 54)
            } else {
                c3(255, 214 + (hash(x, y, 36) % 30) as i32, 120)
            }
        }
        T_LAMP_TOP => var(c3(56, 54, 58), nz(x, y, 72, 6)),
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
        T_BED_TOP => var(c3(176, 40, 40), nz(x, y, 48, 8) + if x == 1 || x == 14 { -26 } else { 0 }),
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

// ---------------------------------------------------------------- shaped blocks

/// One box of a shaped block, in block units (0..1 inside the cell).
#[derive(Clone, Copy)]
pub struct Sp {
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    pub side: u16,
    pub top: u16,
    pub glow: bool,
}

pub const MAXP: usize = 12;

pub struct Parts {
    pub n: usize,
    pub p: [Sp; MAXP],
}

impl Parts {
    pub fn new() -> Parts {
        Parts { n: 0, p: [Sp { lo: [0.0; 3], hi: [0.0; 3], side: 0, top: 0, glow: false }; MAXP] }
    }

    /// A box in sixteenths of a block.
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32, side: usize, top: usize, glow: bool) {
        if self.n < MAXP {
            let f = |v: i32| v as f32 / 16.0;
            self.p[self.n] = Sp { lo: [f(x0), f(y0), f(z0)], hi: [f(x1), f(y1), f(z1)], side: side as u16, top: top as u16, glow };
            self.n += 1;
        }
    }

    /// A box given along an axis: a (along), c (across); along x or z.
    #[allow(clippy::too_many_arguments)]
    fn ax(&mut self, along_x: bool, a0: i32, a1: i32, y0: i32, y1: i32, c0: i32, c1: i32, side: usize, top: usize) {
        if along_x {
            self.add(a0, y0, c0, a1, y1, c1, side, top, false);
        } else {
            self.add(c0, y0, a0, c1, y1, a1, side, top, false);
        }
    }
}

fn fence_link(n: u8) -> bool {
    matches!(n, FENCE | GATE | GATE_O | IRONFENCE) || (opaque(n) && !matches!(n, GRASS | DIRT | STONE | GRAVEL | SAND | FARMLAND | FARMW | BEDROCK))
}

fn is_door(n: u8) -> bool {
    matches!(n, DOOR | DOOR_O)
}

/// The boxes a shaped block is made of; `nb(dx, dy, dz)` gives the
/// neighbouring blocks (fences join, doors turn with their wall).
pub fn shape(b: u8, nb: &dyn Fn(i32, i32, i32) -> u8, out: &mut Parts) {
    out.n = 0;
    let wood = FENCE as usize;
    match b {
        FENCE => {
            out.add(6, 0, 6, 10, 16, 10, T_POST, T_FENCE_TOP, false);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if fence_link(nb(dx, 0, dz)) {
                    let (a0, a1) = if dx + dz > 0 { (10, 16) } else { (0, 6) };
                    for (y0, y1) in [(6, 9), (12, 15)] {
                        out.ax(dx != 0, a0, a1, y0, y1, 7, 9, wood, T_FENCE_TOP);
                    }
                }
            }
        }
        IRONFENCE => {
            out.add(7, 0, 7, 9, 16, 9, T_IRON, T_IRON, false);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if fence_link(nb(dx, 0, dz)) {
                    let (a0, a1) = if dx + dz > 0 { (9, 16) } else { (0, 7) };
                    out.ax(dx != 0, a0, a1, 0, 16, 7, 9, T_BARS, T_IRON);
                }
            }
        }
        GATE | GATE_O => {
            let along_x = fence_link(nb(1, 0, 0)) || fence_link(nb(-1, 0, 0)) || !(fence_link(nb(0, 0, 1)) || fence_link(nb(0, 0, -1)));
            let g = GATE as usize;
            if b == GATE {
                out.ax(along_x, 0, 2, 4, 16, 7, 9, T_POST, T_FENCE_TOP);
                out.ax(along_x, 14, 16, 4, 16, 7, 9, T_POST, T_FENCE_TOP);
                out.ax(along_x, 2, 14, 6, 9, 7, 9, g, T_FENCE_TOP);
                out.ax(along_x, 2, 14, 12, 15, 7, 9, g, T_FENCE_TOP);
                out.ax(along_x, 7, 9, 9, 12, 7, 9, g, T_FENCE_TOP);
            } else {
                // both wings swung open against the posts
                for (a0, a1) in [(0, 2), (14, 16)] {
                    out.ax(along_x, a0, a1, 4, 16, 14, 16, T_POST, T_FENCE_TOP);
                    out.ax(along_x, a0, a1, 6, 9, 7, 14, g, T_FENCE_TOP);
                    out.ax(along_x, a0, a1, 12, 15, 7, 14, g, T_FENCE_TOP);
                }
            }
        }
        DOOR | DOOR_O => {
            let along_x = opaque(nb(1, 0, 0)) || opaque(nb(-1, 0, 0)) || is_door(nb(1, 0, 0)) || is_door(nb(-1, 0, 0));
            let t = if is_door(nb(0, -1, 0)) { T_DOOR_UP } else { DOOR as usize };
            if b == DOOR {
                out.ax(along_x, 0, 16, 0, 16, 0, 3, t, PLANKS as usize);
            } else {
                // hinged on the side away from its partner (double doors)
                let partner_lo = if along_x { is_door(nb(-1, 0, 0)) } else { is_door(nb(0, 0, -1)) };
                let (a0, a1) = if partner_lo { (13, 16) } else { (0, 3) };
                out.ax(along_x, a0, a1, 0, 16, 0, 16, t, PLANKS as usize);
            }
        }
        LAMP => {
            let l = LAMP as usize;
            if nb(0, -1, 0) == AIR {
                out.add(7, 12, 7, 9, 16, 9, T_IRON, T_IRON, false);
                out.add(3, 10, 3, 13, 12, 13, T_LAMP_TOP, T_LAMP_TOP, false);
                out.add(4, 2, 4, 12, 10, 12, l, T_LAMP_TOP, true);
                out.add(5, 1, 5, 11, 2, 11, T_IRON, T_IRON, false);
            } else {
                out.add(4, 0, 4, 12, 9, 12, l, T_LAMP_TOP, true);
                out.add(3, 9, 3, 13, 11, 13, T_LAMP_TOP, T_LAMP_TOP, false);
                out.add(6, 11, 6, 10, 13, 10, T_IRON, T_IRON, false);
            }
        }
        TROUGH | TROUGH_W | MANGER | MANGER_F => {
            let manger = matches!(b, MANGER | MANGER_F);
            let (y0, side) = if manger { (5, MANGER as usize) } else { (0, TROUGH as usize) };
            let top = TROUGH as usize;
            if manger {
                for (x, z) in [(2, 2), (12, 2), (2, 12), (12, 12)] {
                    out.add(x, 0, z, x + 2, 5, z + 2, T_POST, T_POST, false);
                }
            }
            out.add(1, y0, 1, 15, y0 + 2, 15, side, top, false);
            out.add(1, y0, 1, 3, 12, 15, side, top, false);
            out.add(13, y0, 1, 15, 12, 15, side, top, false);
            out.add(3, y0, 1, 13, 12, 3, side, top, false);
            out.add(3, y0, 13, 13, 12, 15, side, top, false);
            if b == TROUGH_W {
                out.add(3, 2, 3, 13, 9, 13, T_WATER_IN, T_WATER_IN, false);
            }
            if b == MANGER_F {
                out.add(3, 7, 3, 13, 11, 13, T_HAY_IN, T_HAY_IN, false);
            }
        }
        CHEST => out.add(1, 0, 1, 15, 14, 15, CHEST as usize, T_CHEST_TOP, false),
        CHEST_O => {
            out.add(1, 0, 1, 15, 12, 15, CHEST as usize, T_CHEST_O_TOP, false);
            out.add(1, 12, 13, 15, 16, 15, T_CHEST_TOP, T_CHEST_TOP, false);
        }
        BED => {
            out.add(0, 2, 0, 16, 9, 16, T_BED_SIDE, T_BED_TOP, false);
            for (x, z) in [(0, 0), (14, 0), (0, 14), (14, 14)] {
                out.add(x, 0, z, x + 2, 2, z + 2, T_POST, T_POST, false);
            }
            if nb(0, 0, -1) == BED {
                out.add(2, 9, 10, 14, 11, 15, T_PILLOW, T_PILLOW, false);
            } else if nb(-1, 0, 0) == BED {
                out.add(10, 9, 2, 15, 11, 14, T_PILLOW, T_PILLOW, false);
            }
        }
        TABLE => {
            out.add(0, 13, 0, 16, 16, 16, T_TABLE_TOP, T_TABLE_TOP, false);
            for (x, z) in [(1, 1), (13, 1), (1, 13), (13, 13)] {
                out.add(x, 0, z, x + 2, 13, z + 2, T_POST, T_POST, false);
            }
        }
        WHEAT0 | WHEAT1 | WHEAT2 | WHEAT3 => {
            let t = b as usize;
            for c in [3, 12] {
                out.add(c, 0, 0, c + 1, 16, 16, t, t, false);
                out.add(0, 0, c, 16, 16, c + 1, t, t, false);
            }
        }
        LADDER => {
            // on the wall it leans on: the one side that is solid, looking
            // down the ladder if more are (where it goes through a floor)
            let l = LADDER as usize;
            let sides = [(1, 0), (-1, 0), (0, 1), (0, -1)];
            let mut pick: Option<(i32, i32)> = None;
            let mut first: Option<(i32, i32)> = None;
            let mut dy = 0;
            while dy > -8 && (dy == 0 || nb(0, dy, 0) == LADDER) {
                let mut n = 0;
                let mut one = (0, 0);
                for &(dx, dz) in sides.iter() {
                    if opaque(nb(dx, dy, dz)) {
                        n += 1;
                        one = (dx, dz);
                    }
                }
                if n == 1 {
                    pick = Some(one);
                    break;
                }
                if n > 0 && first.is_none() {
                    first = Some(one);
                }
                dy -= 1;
            }
            match pick.or(first).unwrap_or((0, 1)) {
                (1, _) => out.add(15, 0, 0, 16, 16, 16, l, l, false),
                (-1, _) => out.add(0, 0, 0, 1, 16, 16, l, l, false),
                (_, -1) => out.add(0, 0, 0, 16, 16, 1, l, l, false),
                _ => out.add(0, 0, 15, 16, 16, 16, l, l, false),
            }
        }
        GRAVE => {
            out.add(2, 0, 4, 14, 2, 12, MOSSY as usize, MOSSY as usize, false);
            out.add(3, 2, 6, 13, 13, 10, GRAVE as usize, T_GRAVE_TOP, false);
        }
        TRAP => out.add(2, 0, 2, 14, 2, 14, T_IRON, T_TRAP_TOP, false),
        ANVIL => {
            out.add(3, 0, 4, 13, 4, 12, T_IRON, T_IRON, false);
            out.add(5, 4, 6, 11, 9, 10, T_IRON, T_IRON, false);
            out.add(1, 9, 5, 15, 14, 11, T_IRON, T_IRON, false);
        }
        _ => out.add(0, 0, 0, 16, 16, 16, b as usize, tex_of(b, 1), false),
    }
}

/// The shape of a block standing alone (the hotbar icons): fences and
/// gates joined left and right, doors in a wall, ladders on a wall.
pub fn icon_shape(b: u8, out: &mut Parts) {
    let nb = |dx: i32, dy: i32, dz: i32| -> u8 {
        match b {
            FENCE | IRONFENCE | GATE if dz == 0 && dy == 0 && dx != 0 => FENCE,
            DOOR if dz == 0 && dy == 0 && dx != 0 => COBBLE,
            LADDER if dz == 1 => COBBLE,
            LAMP if dy == -1 => LOG,
            _ => AIR,
        }
    };
    shape(b, &nb, out);
}

/// The shape of the block at a cell of the world.
pub fn shape_at(w: &World, x: i32, y: i32, z: i32, b: u8, out: &mut Parts) {
    let nb = |dx: i32, dy: i32, dz: i32| w.get(x + dx, y + dy, z + dz);
    shape(b, &nb, out);
}

/// A ray's first hit on the parts of the block at `cell`: distance, the
/// face (axis, normal sign), the texel and whether the part glows.
/// `solid`: see-through texels count as hits too (aiming at a fence).
pub fn hit_parts(ps: &Parts, tex: &[[u32; 256]], cell: [i32; 3], o: &[f32; 3], d: &[f32; 3], solid: bool) -> Option<(f32, usize, i32, u32, bool)> {
    let mut best: Option<(f32, usize, i32, u32, bool)> = None;
    for p in &ps.p[..ps.n] {
        let (mut t0, mut t1, mut ax) = (0.0f32, f32::MAX, 3usize);
        let mut ok = true;
        for a in 0..3 {
            let lo = cell[a] as f32 + p.lo[a];
            let hi = cell[a] as f32 + p.hi[a];
            if d[a].abs() < 1e-9 {
                if o[a] < lo || o[a] > hi {
                    ok = false;
                    break;
                }
                continue;
            }
            let (mut ta, mut tb) = ((lo - o[a]) / d[a], (hi - o[a]) / d[a]);
            if ta > tb {
                core::mem::swap(&mut ta, &mut tb);
            }
            if ta > t0 {
                t0 = ta;
                ax = a;
            }
            t1 = t1.min(tb);
            if t0 > t1 {
                ok = false;
                break;
            }
        }
        if !ok || ax == 3 || best.is_some_and(|b| t0 >= b.0) {
            continue;
        }
        let l = |a: usize| ((o[a] + d[a] * t0) - cell[a] as f32).clamp(0.0, 0.999);
        let (u, v) = match ax {
            0 => (l(2), 1.0 - l(1)),
            1 => (l(0), l(2)),
            _ => (l(0), 1.0 - l(1)),
        };
        let t = if ax == 1 { p.top } else { p.side } as usize;
        let c = tex[t][((v * 16.0) as usize).min(15) * 16 + ((u * 16.0) as usize).min(15)];
        if c == TR && !solid {
            continue;
        }
        let sign = if d[ax] > 0.0 { -1 } else { 1 };
        best = Some((t0, ax, sign, c, p.glow));
    }
    best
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

pub const ZONES: [Zone; 14] = [
    Zone { name: "Kodu", x0: 14, z0: 76, x1: 22, z1: 84 },
    Zone { name: "Kaev", x0: 18, z0: 69, x1: 22, z1: 73 },
    Zone { name: "Laut", x0: 30, z0: 88, x1: 40, z1: 98 },
    Zone { name: "Karjamaa", x0: 26, z0: 64, x1: 52, z1: 87 },
    Zone { name: "Pood", x0: 68, z0: 16, x1: 84, z1: 28 },
    Zone { name: "Naabri maja", x0: 46, z0: 22, x1: 54, z1: 30 },
    Zone { name: "Jahionn", x0: 99, z0: 38, x1: 105, z1: 44 },
    Zone { name: "Vana maja", x0: 104, z0: 92, x1: 116, z1: 104 },
    Zone { name: "Tiik", x0: 2, z0: 47, x1: 14, z1: 58 },
    Zone { name: "Põld", x0: 6, z0: 88, x1: 18, z1: 100 },
    Zone { name: "Ait", x0: 7, z0: 103, x1: 13, z1: 108 },
    Zone { name: "Sepikoda", x0: 58, z0: 38, x1: 66, z1: 45 },
    Zone { name: "Vahitorn", x0: 55, z0: 68, x1: 59, z1: 72 },
    Zone { name: "Kalmistu", x0: 14, z0: 18, x1: 28, z1: 30 },
];

pub const BARN: usize = 2;
pub const SHOP: usize = 4;
pub const NEIGHBOUR: usize = 5;
pub const HUNTER: usize = 6;
pub const OLD_HOUSE: usize = 7;
pub const FIELD: usize = 9;
pub const SMITHY: usize = 11;
pub const TOWER: usize = 12;
pub const GRAVEYARD: usize = 13;

/// Where Alex wakes up (the bed at home).
pub const BED_SPOT: (f32, f32) = (18.5, 80.5);
/// Where monsters come out (in the old house, by the cellar).
pub const MONSTER_SPOT: (f32, f32) = (108.5, 100.5);
/// The second door of the night (from night 3): the graveyard.
pub const GRAVE_SPOT: (f32, f32) = (21.5, 24.5);
pub const KEEPER_SPOT: (f32, f32) = (76.5, 19.5);
pub const MALLE_SPOT: (f32, f32) = (51.5, 27.5);
pub const SMITH_SPOT: (f32, f32) = (63.5, 42.5);
/// Animals go here for the night.
pub const BARN_SPOT: (f32, f32) = (35.5, 93.5);
/// Bought animals appear here.
pub const PEN_SPOT: (f32, f32) = (40.5, 79.5);
/// The dark stone in the old house's cellar.
pub const DARK_AT: (i32, i32, i32) = (110, 3, 99);

/// Chests: position and what is inside (loot id).
pub const CHESTS: [(i32, i32, i32, u8); 6] = [(21, G, 77, 0), (47, G, 23, 1), (100, G, 43, 2), (107, 3, 101, 3), (12, G, 107, 4), (15, G, 29, 5)];

/// Troughs (0) and mangers (1) that are there from the start.
pub const FEEDERS: [(i32, i32, i32, u8); 6] = [(43, G, 86, 0), (44, G, 86, 0), (46, G, 86, 1), (47, G, 86, 1), (31, G, 95, 0), (31, G, 92, 1)];

/// Gravel trails (from, to), 3 wide.
const TRAILS: [(i32, i32, i32, i32); 19] = [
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
    // added with the field, the smithy, the tower and the graveyard
    (40, 34, 40, 24),
    (40, 24, 29, 24),
    (62, 35, 62, 37),
    (24, 80, 24, 92),
    (24, 92, 19, 92),
    (57, 73, 57, 74),
];
/// The first trail of the second map version.
const TRAILS_V2: usize = 13;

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

    /// Flat grass and nothing above it (old maps: room for new places).
    fn clear(&mut self, x0: i32, z0: i32, x1: i32, z1: i32) {
        for z in z0.max(1)..=z1.min(WZ - 2) {
            for x in x0.max(1)..=x1.min(WX - 2) {
                for y in G..WY {
                    self.w.set(x, y, z, AIR);
                }
                if !matches!(self.w.get(x, G - 1, z), WATER) {
                    self.w.set(x, G - 1, z, GRASS);
                    for y in G - 4..G - 1 {
                        self.w.set(x, y, z, DIRT);
                    }
                }
            }
        }
    }

    fn trail(&mut self, t: (i32, i32, i32, i32)) {
        let (x0, z0, x1, z1) = t;
        for z in z0.min(z1) - 1..=z0.max(z1) + 1 {
            for x in x0.min(x1) - 1..=x0.max(x1) + 1 {
                if self.w.get(x, G - 1, z) == GRASS && hash(x, z, 60) % 9 != 0 {
                    self.w.set(x, G - 1, z, GRAVEL);
                }
            }
        }
    }

    /// The places of the second map version: the wheat field and the
    /// granary, the smithy, the watchtower and the graveyard.
    fn add_v2(&mut self) {
        for z in &ZONES[FIELD..] {
            self.clear(z.x0 - 1, z.z0 - 1, z.x1 + 1, z.z1 + 1);
        }
        for &t in &TRAILS[TRAILS_V2..] {
            let (x0, z0, x1, z1) = t;
            self.clear(x0.min(x1) - 1, z0.min(z1) - 1, x0.max(x1) + 1, z0.max(z1) + 1);
        }
        for &t in &TRAILS[TRAILS_V2..] {
            self.trail(t);
        }
        // the field: fence around, farmland, a ditch of water, wheat on
        // the west half
        for x in 6..=18 {
            self.w.set(x, G, 88, FENCE);
            self.w.set(x, G, 100, FENCE);
        }
        for z in 88..=100 {
            self.w.set(6, G, z, FENCE);
            self.w.set(18, G, z, FENCE);
        }
        self.w.set(18, G, 92, GATE);
        self.w.set(10, G, 100, GATE);
        for z in 89..=99 {
            for x in 7..=17 {
                if x == 12 {
                    self.w.set(x, G - 1, z, WATER);
                    self.w.set(x, G - 2, z, WATER);
                    self.w.set(x, G - 3, z, SAND);
                } else {
                    self.w.set(x, G - 1, z, FARMLAND);
                    if x < 12 {
                        self.w.set(x, G, z, WHEAT0 + (hash(x, z, 80) % 4) as u8);
                    }
                }
            }
        }
        // the granary
        self.house(7, 103, 13, 108, 3, PLANKS, PLANKS, ROOF, PLANKS, LOG);
        self.door(10, 103, DOOR);
        self.w.set(7, G + 1, 105, GLASS);
        self.w.set(13, G + 1, 105, GLASS);
        for &(x, y, z) in &[(8, G, 107), (8, G, 106), (8, G + 1, 107), (9, G, 107)] {
            self.w.set(x, y, z, HAY);
        }
        self.w.set(12, G, 107, CHEST);
        // the smithy: a forge with its chimney, an anvil
        self.house(58, 38, 66, 45, 4, COBBLE, PLANKS, ROOF2, COBBLE, LOG);
        self.door(62, 38, DOOR);
        for &(x, z) in &[(58, 41), (66, 41), (60, 45), (64, 45)] {
            self.w.set(x, G + 1, z, GLASS);
        }
        self.w.set(59, G, 43, FORGE);
        self.w.set(59, G, 44, FORGE);
        for y in G + 1..G + 11 {
            self.w.set(59, y, 43, COBBLE);
            self.w.set(59, y, 44, COBBLE);
        }
        self.w.set(61, G, 43, ANVIL);
        self.w.set(65, G, 44, TABLE);
        self.w.set(62, G + 3, 41, LAMP);
        self.lamp_post(60, 36);
        // the watchtower: four posts and a ladder up to a platform with a
        // railing and a roof
        for &(x, z) in &[(56, 69), (57, 69), (58, 69), (56, 71), (58, 71)] {
            for y in G..G + 5 {
                self.w.set(x, y, z, LOG);
            }
        }
        for y in G..G + 5 {
            self.w.set(57, y, 70, LADDER);
        }
        self.w.fill(55, G + 5, 68, 59, G + 5, 72, PLANKS);
        self.w.set(57, G + 5, 70, AIR);
        for x in 55..=59 {
            for z in 68..=72 {
                let corner = (x == 55 || x == 59) && (z == 68 || z == 72);
                let edge = x == 55 || x == 59 || z == 68 || z == 72;
                if corner {
                    for y in G + 6..G + 9 {
                        self.w.set(x, y, z, LOG);
                    }
                } else if edge {
                    self.w.set(x, G + 6, z, FENCE);
                }
            }
        }
        self.w.fill(54, G + 9, 67, 60, G + 9, 73, ROOF);
        self.w.set(57, G + 8, 70, LAMP);
        // the graveyard: a low stone wall, graves, a dead tree
        for x in 14..=28 {
            for z in [18, 30] {
                self.w.set(x, G, z, if hash(x, z, 81) % 3 == 0 { MOSSY } else { COBBLE });
            }
        }
        for z in 18..=30 {
            for x in [14, 28] {
                self.w.set(x, G, z, if hash(x, z, 82) % 3 == 0 { MOSSY } else { COBBLE });
            }
        }
        self.w.set(28, G, 24, GATE);
        for x in [17, 20, 23, 26] {
            for z in [20, 22, 26, 28] {
                if hash(x, z, 83) % 5 != 0 {
                    self.w.set(x, G, z, GRAVE);
                }
            }
        }
        for y in G..G + 5 {
            self.w.set(16, y, 24, LOG);
        }
        self.w.set(15, G + 3, 24, LOG);
        self.w.set(17, G + 4, 24, LOG);
        self.w.set(17, G + 4, 25, LOG);
        self.w.set(15, G, 29, CHEST);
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
    g.add_v2();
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

/// Add the places of the second map version to a map saved by the first.
pub fn extend(w: World) -> World {
    let mut g = Gen { w, mask: vec![false; (WX * WZ) as usize], surf: vec![G; (WX * WZ) as usize] };
    g.add_v2();
    let mut w = g.w;
    w.relight();
    w
}
