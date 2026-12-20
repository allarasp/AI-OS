//! Alexi talu ("Alex's farm"): a first-person block-world farm game, in
//! Estonian. Alex keeps cows, sheep and chickens: by day he feeds them,
//! carries water from the well, builds fences and sheds, sells milk, eggs
//! and wool at the shop; at night zombies and skinwalkers come out of the
//! old house in the forest and Alex defends the animals with his guns.
//! Killed monsters drop coins (kroons) to spend at the shop. The way to
//! win: dynamite on the dark stone in the old house's cellar.
//!
//! Everything is drawn by code (block textures, animals and monsters made
//! of boxes) and every sound is synthesized. The world is a 128x32x128
//! block grid drawn by casting a ray per pixel at a low resolution; the
//! boxes are rasterized against the same depth buffer.
//!
//! Controls: the mouse looks around (held while playing, Esc lets it go),
//! W A S D move, Space jumps, Shift runs, the left button (or F) uses the
//! item in hand (shoot, chop, pour, feed), the right button (or E) opens,
//! takes, talks and places blocks, 1-7 or the wheel pick the slot, Q
//! switches the gun or the block type, Tab shows the map.

mod hud;
mod render;
mod save;
mod sound;
mod tasks;
mod world;

use crate::gfx::{mix, Canvas};
use crate::hw::keyboard::{self, Key, KeyEvent};
use crate::ui::shell::Outcome;
use crate::ui::Surface;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use libm::{atan2f, cosf, fabsf, floorf, sinf, sqrtf};
use world::*;

const DAY_LEN: f32 = 420.0;
const DUSK: f32 = 0.6;
const NIGHT: f32 = 0.66;
const DAWN: f32 = 0.975;
const REACH: f32 = 5.0;
const EYE: f32 = 1.62;
const UNREACH: u16 = u16::MAX;

// inventory
const I_FEED: usize = 0;
const I_FENCE: usize = 1;
const I_GATE: usize = 2;
const I_PLANKS: usize = 3;
const I_STONE: usize = 4;
const I_DOOR: usize = 5;
const I_LAMP: usize = 6;
const I_TROUGH: usize = 7;
const I_MANGER: usize = 8;
const I_MED: usize = 9;
const I_DYN: usize = 10;
const I_BULLETS: usize = 11;
const I_SHELLS: usize = 12;
const I_MILK: usize = 13;
const I_EGGS: usize = 14;
const I_WOOL: usize = 15;
const I_SEEDS: usize = 16;
const I_IRONF: usize = 17;
const I_TRAP: usize = 18;
const I_LADDER: usize = 19;
const NI: usize = 20;
/// The inventory of the first save version.
const NI_V1: usize = 16;

// hotbar slots
const S_AXE: usize = 0;
const S_GUN: usize = 1;
const S_BUCKET: usize = 2;
const S_FEED: usize = 3;
const S_BUILD: usize = 4;
const S_MED: usize = 5;
const S_DYN: usize = 6;
const S_SEEDS: usize = 7;
const NSLOT: usize = 8;

/// Building blocks: (inventory item, block, name).
const BUILD: [(usize, u8, &str); 11] = [
    (I_FENCE, FENCE, "Aed"),
    (I_GATE, GATE, "Värav"),
    (I_PLANKS, PLANKS, "Lauad"),
    (I_STONE, COBBLE, "Kivi"),
    (I_DOOR, DOOR, "Uks"),
    (I_LAMP, LAMP, "Lamp"),
    (I_TROUGH, TROUGH, "Küna"),
    (I_MANGER, MANGER, "Sõim"),
    (I_IRONF, IRONFENCE, "Raudaed"),
    (I_TRAP, TRAP, "Karupüünis"),
    (I_LADDER, LADDER, "Redel"),
];

// the smith's upgrades
const UP_AXE: usize = 0;
const UP_PISTOL: usize = 1;
const UP_SHOTGUN: usize = 2;
const UP_RIFLE: usize = 3;
const UP_HELMET: usize = 4;
const NUP: usize = 5;

/// Guns: name, damage, cooldown (s), pellets, spread, ammo item.
const GUNS: [(&str, f32, f32, u32, f32, usize); 3] = [
    ("Püstol", 15.0, 0.38, 1, 0.012, I_BULLETS),
    ("Haavlipüss", 8.0, 0.95, 8, 0.075, I_SHELLS),
    ("Vintpüss", 48.0, 0.75, 1, 0.003, I_BULLETS),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EK {
    Cow,
    Sheep,
    Chicken,
    Zombie,
    Skin,
    Coin,
    Keeper,
    Dog,
    Boss,
    Malle,
    Smith,
}

impl EK {
    fn animal(self) -> bool {
        matches!(self, EK::Cow | EK::Sheep | EK::Chicken)
    }
    fn monster(self) -> bool {
        matches!(self, EK::Zombie | EK::Skin | EK::Boss)
    }
    /// People who stand in their houses and talk.
    fn npc(self) -> bool {
        matches!(self, EK::Keeper | EK::Malle | EK::Smith)
    }
    /// half width, height
    fn size(self) -> (f32, f32) {
        match self {
            EK::Cow => (0.45, 1.45),
            EK::Sheep => (0.4, 1.25),
            EK::Chicken => (0.22, 0.75),
            EK::Zombie => (0.3, 1.9),
            EK::Skin => (0.3, 2.45),
            EK::Coin => (0.15, 0.3),
            EK::Keeper | EK::Malle | EK::Smith => (0.3, 1.85),
            EK::Dog => (0.25, 0.8),
            EK::Boss => (0.55, 3.3),
        }
    }
    fn speed(self) -> f32 {
        match self {
            EK::Cow => 1.2,
            EK::Sheep => 1.3,
            EK::Chicken => 1.7,
            EK::Zombie => 1.6,
            EK::Skin => 4.6,
            EK::Dog => 5.0,
            EK::Boss => 1.35,
            _ => 0.0,
        }
    }
    fn max_hp(self) -> f32 {
        match self {
            EK::Cow => 60.0,
            EK::Sheep => 40.0,
            EK::Chicken => 16.0,
            EK::Zombie => 40.0,
            EK::Skin => 70.0,
            EK::Dog => 80.0,
            EK::Boss => 700.0,
            _ => 1.0,
        }
    }
    fn name(self) -> &'static str {
        match self {
            EK::Cow => "Lehm",
            EK::Sheep => "Lammas",
            EK::Chicken => "Kana",
            EK::Zombie => "Zombi",
            EK::Skin => "Skinwalker",
            EK::Coin => "Münt",
            EK::Keeper => "Poodnik Mart",
            EK::Dog => "Koer Muri",
            EK::Boss => "Hiidzombi",
            EK::Malle => "Naabrinaine Malle",
            EK::Smith => "Sepp Priidu",
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Body {
    x: f32,
    y: f32,
    z: f32,
    vy: f32,
    ground: bool,
}

#[derive(Clone)]
struct Ent {
    k: EK,
    b: Body,
    a: f32,
    hp: f32,
    /// animation clock, walk phase
    t: f32,
    walk: f32,
    /// wander goal and its timer
    gx: f32,
    gz: f32,
    gt: f32,
    hunger: f32,
    thirst: f32,
    product: bool,
    cool: f32,
    hurt: f32,
    /// pushed back by a hit
    kx: f32,
    kz: f32,
    val: i32,
    dead: bool,
    /// time without moving (monsters: unstick)
    stuck: f32,
    /// a skinwalker that looks like a sheep (until the night)
    disg: bool,
    /// held by a trap (seconds left)
    trap: f32,
}

impl Ent {
    fn new(k: EK, x: f32, y: f32, z: f32) -> Ent {
        Ent {
            k,
            b: Body { x, y, z, vy: 0.0, ground: false },
            a: 0.0,
            hp: k.max_hp(),
            t: 0.0,
            walk: 0.0,
            gx: x,
            gz: z,
            gt: 0.0,
            hunger: 85.0,
            thirst: 85.0,
            product: false,
            cool: 0.0,
            hurt: 0.0,
            kx: 0.0,
            kz: 0.0,
            val: 0,
            dead: false,
            stuck: 0.0,
            disg: false,
            trap: 0.0,
        }
    }
}

struct Part {
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    life: f32,
    col: u32,
    s: f32,
}

#[derive(Clone, Copy)]
struct Feeder {
    x: i32,
    y: i32,
    z: i32,
    /// 0 trough (water), 1 manger (feed)
    kind: u8,
    lvl: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    Title,
    Intro,
    Play,
    Paused,
    Shop,
    Dead,
    Won,
    Lost,
}

/// What the player is looking at.
#[derive(Clone, Copy)]
struct Look {
    hit: bool,
    t: f32,
    x: i32,
    y: i32,
    z: i32,
    nx: i32,
    ny: i32,
    nz: i32,
    ent: Option<usize>,
}

#[derive(Clone, Copy)]
enum Buy {
    Item(usize, i32),
    Gun(usize),
    Animal(EK),
    Armor(f32),
    Lantern,
    Pump,
    Feeder,
    Up(usize),
}

struct Ware {
    name: &'static str,
    price: i32,
    buy: Buy,
}

const WARES: [Ware; 25] = [
    Ware { name: "Sööt (5 kotti)", price: 10, buy: Buy::Item(I_FEED, 5) },
    Ware { name: "Seemned (10 tk)", price: 8, buy: Buy::Item(I_SEEDS, 10) },
    Ware { name: "Aed (8 tk)", price: 12, buy: Buy::Item(I_FENCE, 8) },
    Ware { name: "Värav", price: 6, buy: Buy::Item(I_GATE, 1) },
    Ware { name: "Lauad (10 tk)", price: 15, buy: Buy::Item(I_PLANKS, 10) },
    Ware { name: "Kivid (10 tk)", price: 25, buy: Buy::Item(I_STONE, 10) },
    Ware { name: "Uks", price: 8, buy: Buy::Item(I_DOOR, 1) },
    Ware { name: "Lamp", price: 10, buy: Buy::Item(I_LAMP, 1) },
    Ware { name: "Redel (4 tk)", price: 10, buy: Buy::Item(I_LADDER, 4) },
    Ware { name: "Küna (vesi)", price: 12, buy: Buy::Item(I_TROUGH, 1) },
    Ware { name: "Sõim (sööt)", price: 12, buy: Buy::Item(I_MANGER, 1) },
    Ware { name: "Kana", price: 15, buy: Buy::Animal(EK::Chicken) },
    Ware { name: "Lammas", price: 40, buy: Buy::Animal(EK::Sheep) },
    Ware { name: "Lehm", price: 70, buy: Buy::Animal(EK::Cow) },
    Ware { name: "Valvekoer Muri", price: 120, buy: Buy::Animal(EK::Dog) },
    Ware { name: "Haavlipüss", price: 150, buy: Buy::Gun(1) },
    Ware { name: "Vintpüss", price: 300, buy: Buy::Gun(2) },
    Ware { name: "Padrunid (20 tk)", price: 10, buy: Buy::Item(I_BULLETS, 20) },
    Ware { name: "Haavlid (10 tk)", price: 12, buy: Buy::Item(I_SHELLS, 10) },
    Ware { name: "Ravim (+40 elu)", price: 15, buy: Buy::Item(I_MED, 1) },
    Ware { name: "Soomusvest (+50)", price: 50, buy: Buy::Armor(50.0) },
    Ware { name: "Latern (valgus öösel)", price: 40, buy: Buy::Lantern },
    Ware { name: "Automaatpump", price: 180, buy: Buy::Pump },
    Ware { name: "Söödaautomaat", price: 180, buy: Buy::Feeder },
    Ware { name: "Dünamiit", price: 400, buy: Buy::Item(I_DYN, 1) },
];

/// The smith sells upgrades, iron fences and traps.
const SMITH_WARES: [Ware; 7] = [
    Ware { name: "Teritatud kirves (2x tugevam)", price: 60, buy: Buy::Up(UP_AXE) },
    Ware { name: "Püstoli täiendus (kiirem, tugevam)", price: 90, buy: Buy::Up(UP_PISTOL) },
    Ware { name: "Haavlipüssi täiendus (12 haavlit)", price: 140, buy: Buy::Up(UP_SHOTGUN) },
    Ware { name: "Vintpüssi sihik (+50% kahju)", price: 160, buy: Buy::Up(UP_RIFLE) },
    Ware { name: "Raudkiiver (-25% haiget)", price: 100, buy: Buy::Up(UP_HELMET) },
    Ware { name: "Raudaed (6 tk, väga tugev)", price: 30, buy: Buy::Item(I_IRONF, 6) },
    Ware { name: "Karupüünis (3 tk)", price: 30, buy: Buy::Item(I_TRAP, 3) },
];

const PRICE_MILK: i32 = 6;
const PRICE_EGG: i32 = 2;
const PRICE_WOOL: i32 = 8;

// HID usages of the keys read while held
const U_W: u8 = 0x1a;
const U_A: u8 = 0x04;
const U_S: u8 = 0x16;
const U_D: u8 = 0x07;
const U_F: u8 = 0x09;
const U_SPACE: u8 = 0x2c;
const U_RIGHT: u8 = 0x4f;
const U_LEFT: u8 = 0x50;
const U_DOWN: u8 = 0x51;
const U_UP: u8 = 0x52;

// actions with a short pulse (key events from remote tools have no "held")
const A_FWD: usize = 0;
const A_BACK: usize = 1;
const A_SL: usize = 2;
const A_SR: usize = 3;
const A_TL: usize = 4;
const A_TR: usize = 5;
const A_USE: usize = 6;
const A_JUMP: usize = 7;

pub struct Farm {
    st: St,
    w: World,
    tex: Vec<[u32; 256]>,
    snd: Vec<Vec<(i16, i16)>>,
    // the player
    p: Body,
    yaw: f32,
    pitch: f32,
    hp: f32,
    armor: f32,
    slot: usize,
    gun: usize,
    guns: [bool; 3],
    blk: usize,
    inv: [i32; NI],
    bucket: bool,
    lantern: bool,
    pump: bool,
    feeder: bool,
    ups: [bool; NUP],
    money: i32,
    // the world's life
    ents: Vec<Ent>,
    parts: Vec<Part>,
    feeders: Vec<Feeder>,
    /// growing wheat: position and time in its stage
    crops: Vec<(i32, i32, i32, f32)>,
    crop_t: f32,
    dmg: Vec<(usize, f32)>,
    chop: (usize, i32),
    walk: Vec<i8>,
    walk_dirty: bool,
    flow_z: Vec<u16>,
    flow_s: Vec<u16>,
    flow_home: Vec<u16>,
    flow_t: f32,
    tod: f32,
    day: u32,
    spawn_z: u32,
    spawn_s: u32,
    spawn_t: f32,
    dark_alive: bool,
    /// tonight is a blood moon (every fifth night): the giant comes
    blood: bool,
    /// the evening a skinwalker hid among the sheep
    disg_day: u32,
    // the neighbour's tasks: which one, how far
    task: usize,
    task_n: i32,
    /// which shop is open (0 Mart, 1 the smith)
    shop: usize,
    dyn_t: f32,
    won_shown: bool,
    kills: u32,
    // the view
    buf: Vec<u32>,
    zb: Vec<f32>,
    vw: i32,
    vh: i32,
    scale: i32,
    /// the window's size at the last frame (for clicks)
    cw: i32,
    ch: i32,
    frame_ms: f32,
    topc: Vec<u32>,
    topc_dirty: bool,
    // input and effects
    last: u64,
    focus: bool,
    mouse_l: bool,
    mouse_prev: u8,
    pulse: [u64; 8],
    rng: u32,
    msg: String,
    msg_t: f32,
    zone: usize,
    zone_t: f32,
    look: Look,
    hurt_t: f32,
    swing_t: f32,
    cool: f32,
    flash_t: f32,
    hit_t: f32,
    step_s: f32,
    bob: f32,
    automap: bool,
    clock: f32,
    shop_sel: usize,
    /// the last place F7 went to (test keys)
    tp: usize,
    sound_t: f32,
    save_info: Option<u32>,
}

impl Farm {
    pub fn new() -> Farm {
        let mut f = Farm {
            st: St::Title,
            w: World::new(),
            tex: make_tex(),
            snd: sound::make_sounds(),
            p: Body::default(),
            yaw: 0.0,
            pitch: 0.0,
            hp: 100.0,
            armor: 0.0,
            slot: S_GUN,
            gun: 0,
            guns: [true, false, false],
            blk: 0,
            inv: [0; NI],
            bucket: false,
            lantern: false,
            pump: false,
            feeder: false,
            ups: [false; NUP],
            money: 0,
            ents: Vec::new(),
            parts: Vec::new(),
            feeders: Vec::new(),
            crops: Vec::new(),
            crop_t: 0.0,
            dmg: Vec::new(),
            chop: (usize::MAX, 0),
            walk: vec![-1; (WX * WZ) as usize],
            walk_dirty: true,
            flow_z: vec![UNREACH; (WX * WZ) as usize],
            flow_s: vec![UNREACH; (WX * WZ) as usize],
            flow_home: vec![UNREACH; (WX * WZ) as usize],
            flow_t: 0.0,
            tod: 0.0,
            day: 1,
            spawn_z: 0,
            spawn_s: 0,
            spawn_t: 0.0,
            dark_alive: true,
            blood: false,
            disg_day: 0,
            task: 0,
            task_n: 0,
            shop: 0,
            dyn_t: 0.0,
            won_shown: false,
            kills: 0,
            buf: Vec::new(),
            zb: Vec::new(),
            vw: 0,
            vh: 0,
            scale: 0,
            cw: 0,
            ch: 0,
            frame_ms: 0.0,
            topc: vec![0; (WX * WZ) as usize],
            topc_dirty: true,
            last: 0,
            focus: false,
            mouse_l: false,
            mouse_prev: 0,
            pulse: [0; 8],
            rng: (crate::arch::rdtsc() as u32) | 1,
            msg: String::new(),
            msg_t: 0.0,
            zone: usize::MAX,
            zone_t: 0.0,
            look: Look { hit: false, t: 0.0, x: 0, y: 0, z: 0, nx: 0, ny: 0, nz: 0, ent: None },
            hurt_t: 0.0,
            swing_t: 0.0,
            cool: 0.0,
            flash_t: 0.0,
            hit_t: 0.0,
            step_s: 0.0,
            bob: 0.0,
            automap: false,
            clock: 0.0,
            shop_sel: 0,
            tp: usize::MAX,
            sound_t: 0.0,
            save_info: save::exists(),
        };
        f.new_game();
        f
    }

    /// A fresh farm: the map, the starting animals and things.
    fn new_game(&mut self) {
        self.w = generate();
        self.p = Body { x: BED_SPOT.0, y: G as f32, z: BED_SPOT.1, vy: 0.0, ground: true };
        self.yaw = 0.0;
        self.pitch = 0.0;
        self.hp = 100.0;
        self.armor = 0.0;
        self.slot = S_BUCKET;
        self.gun = 0;
        self.guns = [true, false, false];
        self.blk = 0;
        self.inv = [0; NI];
        self.inv[I_FEED] = 6;
        self.inv[I_FENCE] = 10;
        self.inv[I_GATE] = 1;
        self.inv[I_PLANKS] = 10;
        self.inv[I_LAMP] = 2;
        self.inv[I_BULLETS] = 40;
        self.inv[I_MED] = 1;
        self.inv[I_SEEDS] = 6;
        self.bucket = false;
        self.lantern = false;
        self.pump = false;
        self.feeder = false;
        self.ups = [false; NUP];
        self.money = 30;
        self.ents.clear();
        self.parts.clear();
        self.dmg.clear();
        self.feeders = FEEDERS.iter().map(|&(x, y, z, k)| Feeder { x, y, z, kind: k, lvl: if k == 1 { 60.0 } else { 0.0 } }).collect();
        for &(k, x, z) in &[
            (EK::Cow, 36.5, 74.5),
            (EK::Cow, 44.5, 78.5),
            (EK::Sheep, 32.5, 70.5),
            (EK::Sheep, 34.5, 72.5),
            (EK::Sheep, 46.5, 70.5),
            (EK::Chicken, 30.5, 84.5),
            (EK::Chicken, 31.5, 83.5),
            (EK::Chicken, 48.5, 84.5),
            (EK::Chicken, 49.5, 82.5),
        ] {
            self.ents.push(Ent::new(k, x, G as f32, z));
        }
        self.add_keeper();
        self.tod = 0.02;
        self.day = 1;
        self.spawn_z = 0;
        self.spawn_s = 0;
        self.dark_alive = true;
        self.blood = false;
        self.disg_day = 0;
        self.task = 0;
        self.task_n = 0;
        self.dyn_t = 0.0;
        self.won_shown = false;
        self.kills = 0;
        self.scan_crops();
        self.walk_dirty = true;
        self.topc_dirty = true;
        self.flow_t = 0.0;
        self.automap = false;
        self.zone = usize::MAX;
    }

    /// The people: Mart in the shop, Malle at home, Priidu at his forge.
    fn add_keeper(&mut self) {
        use core::f32::consts::{FRAC_PI_2, PI};
        for (k, (x, z), a) in [(EK::Keeper, KEEPER_SPOT, FRAC_PI_2), (EK::Malle, MALLE_SPOT, PI), (EK::Smith, SMITH_SPOT, -FRAC_PI_2)] {
            let mut e = Ent::new(k, x, G as f32, z);
            e.a = a;
            self.ents.push(e);
        }
    }

    /// Find the growing wheat in the world (a new game, a loaded one).
    fn scan_crops(&mut self) {
        self.crops.clear();
        for y in G - 1..G + 6 {
            for z in 0..WZ {
                for x in 0..WX {
                    if (WHEAT0..WHEAT3).contains(&self.w.get(x, y, z)) {
                        let t = (hash(x, z, 90) % 40) as f32;
                        self.crops.push((x, y, z, t));
                    }
                }
            }
        }
    }

    /// The next building block Alex has some of.
    fn next_block(&mut self) {
        let n = BUILD.len();
        self.blk = (1..=n).map(|k| (self.blk + k) % n).find(|&b| self.inv[BUILD[b].0] > 0).unwrap_or((self.blk + 1) % n);
    }

    fn rnd(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    fn sfx(&self, i: usize) {
        if crate::drivers::hda::present() {
            crate::drivers::hda::stop();
            let _ = crate::drivers::hda::play(self.snd[i].iter().copied());
        }
    }

    fn say(&mut self, m: &str) {
        self.msg = String::from(m);
        self.msg_t = (3.0 + m.chars().count() as f32 / 22.0).min(9.0);
    }

    fn mouse_turn() -> Option<f32> {
        match crate::sys::config::get("game_mouse").as_deref() {
            Some("off") => None,
            Some(v) => Some(0.0006 * v.parse::<f32>().unwrap_or(5.0).clamp(1.0, 10.0)),
            None => Some(0.003),
        }
    }

    fn test_keys() -> bool {
        crate::sys::config::get("farm_test").as_deref() == Some("on")
    }

    fn night(&self) -> bool {
        self.tod >= NIGHT && self.tod < DAWN
    }

    /// 0 at night, 1 by day.
    fn daylight(&self) -> f32 {
        let t = self.tod;
        if t < DUSK {
            1.0
        } else if t < NIGHT {
            1.0 - (t - DUSK) / (NIGHT - DUSK)
        } else if t < DAWN {
            0.0
        } else {
            (t - DAWN) / (1.0 - DAWN)
        }
    }

    fn clock_str(&self) -> String {
        let m = ((6.0 + self.tod * 24.0) * 60.0) as i32 % (24 * 60);
        format!("{:02}:{:02}", m / 60, m % 60)
    }

    fn eye(&self) -> [f32; 3] {
        [self.p.x, self.p.y + EYE - self.step_s, self.p.z]
    }

    fn view_dir(&self) -> [f32; 3] {
        [cosf(self.yaw) * cosf(self.pitch), sinf(self.pitch), sinf(self.yaw) * cosf(self.pitch)]
    }

    // ------------------------------------------------------------ physics

    /// Does a body (half width hw, height h) at x,y,z overlap a block?
    fn hits(&self, x: f32, y: f32, z: f32, hw: f32, h: f32) -> bool {
        if x - hw < 0.5 || z - hw < 0.5 || x + hw > WX as f32 - 0.5 || z + hw > WZ as f32 - 0.5 {
            return true;
        }
        let (x0, x1) = (floorf(x - hw) as i32, floorf(x + hw) as i32);
        let (z0, z1) = (floorf(z - hw) as i32, floorf(z + hw) as i32);
        let (y0, y1) = (floorf(y - 0.5) as i32, floorf(y + h) as i32);
        for by in y0..=y1 {
            for bz in z0..=z1 {
                for bx in x0..=x1 {
                    let ch = coll_h(self.w.get(bx, by, bz));
                    if ch > 0.0 && y < by as f32 + ch - 0.001 && y + h > by as f32 + 0.001 {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The highest block top under a body that is not above `ymax`.
    fn support(&self, x: f32, z: f32, hw: f32, ymax: f32) -> f32 {
        let (x0, x1) = (floorf(x - hw) as i32, floorf(x + hw) as i32);
        let (z0, z1) = (floorf(z - hw) as i32, floorf(z + hw) as i32);
        let mut best = -10.0f32;
        let yb = floorf(ymax) as i32;
        for by in yb - 3..=yb {
            for bz in z0..=z1 {
                for bx in x0..=x1 {
                    let ch = coll_h(self.w.get(bx, by, bz));
                    if ch > 0.0 {
                        let top = by as f32 + ch;
                        if top <= ymax + 0.01 && top > best {
                            best = top;
                        }
                    }
                }
            }
        }
        best
    }

    fn in_water(&self, b: &Body) -> bool {
        self.w.get(floorf(b.x) as i32, floorf(b.y + 0.4) as i32, floorf(b.z) as i32) == WATER
    }

    /// Standing in a ladder (feet or body, or just above its top).
    fn on_ladder(&self, b: &Body) -> bool {
        let (x, z) = (floorf(b.x) as i32, floorf(b.z) as i32);
        [b.y + 0.1, b.y + 1.0, b.y - 0.4].iter().any(|&y| self.w.get(x, floorf(y) as i32, z) == LADDER)
    }

    /// Move a body: gravity, then dx and dz with stepping up to `step`.
    /// Returns true if the horizontal move was blocked.
    fn phys(&self, b: &mut Body, hw: f32, h: f32, dx: f32, dz: f32, step: f32, dt: f32) -> bool {
        let ladder = self.on_ladder(b);
        let water = self.in_water(b) || ladder;
        if !ladder {
            b.vy -= if water { 6.0 } else { 24.0 } * dt;
        }
        if water {
            b.vy = b.vy.max(-2.5);
        }
        let ny = b.y + b.vy * dt;
        if self.hits(b.x, ny, b.z, hw, h) {
            if b.vy < 0.0 {
                let s = self.support(b.x, b.z, hw, b.y);
                if s > -5.0 && !self.hits(b.x, s, b.z, hw, h) {
                    b.y = s;
                }
                b.ground = true;
            }
            b.vy = 0.0;
        } else {
            b.y = ny;
            b.ground = false;
        }
        if b.y < 1.0 {
            b.y = G as f32;
            b.vy = 0.0;
        }
        let mut blocked = false;
        for axis in 0..2 {
            let (mx, mz) = if axis == 0 { (dx, 0.0) } else { (0.0, dz) };
            if mx == 0.0 && mz == 0.0 {
                continue;
            }
            let (nx, nz) = (b.x + mx, b.z + mz);
            if !self.hits(nx, b.y, nz, hw, h) {
                b.x = nx;
                b.z = nz;
                continue;
            }
            let mut moved = false;
            if (b.ground || water) && step > 0.0 {
                for up in [0.5f32, 1.0, 1.5, 2.0] {
                    if up > step + 0.01 {
                        break;
                    }
                    if !self.hits(nx, b.y + up, nz, hw, h) && !self.hits(b.x, b.y + up, b.z, hw, h) {
                        b.x = nx;
                        b.z = nz;
                        b.y += up;
                        moved = true;
                        break;
                    }
                }
            }
            if !moved {
                blocked = true;
            }
        }
        blocked
    }

    // ------------------------------------------------------------ rays

    /// Walk the blocks along a ray. `bullet`: pass air, water and the
    /// see-through parts of fences, leaves and glass. Returns the hit
    /// distance, the block and the face normal.
    fn ray(&self, o: [f32; 3], d: [f32; 3], maxd: f32, bullet: bool) -> Option<(f32, [i32; 3], [i32; 3])> {
        let (mut ix, mut iy, mut iz) = (floorf(o[0]) as i32, floorf(o[1]) as i32, floorf(o[2]) as i32);
        let st = |v: f32| if v > 0.0 { 1 } else { -1 };
        let (sx, sy, sz) = (st(d[0]), st(d[1]), st(d[2]));
        let td = |v: f32| if v != 0.0 { fabsf(1.0 / v) } else { f32::MAX };
        let (tdx, tdy, tdz) = (td(d[0]), td(d[1]), td(d[2]));
        let tm = |o: f32, i: i32, s: i32, t: f32| if s > 0 { (i as f32 + 1.0 - o) * t } else { (o - i as f32) * t };
        let (mut tmx, mut tmy, mut tmz) = (tm(o[0], ix, sx, tdx), tm(o[1], iy, sy, tdy), tm(o[2], iz, sz, tdz));
        let mut t;
        let mut n;
        let mut ps = Parts::new();
        let b0 = self.w.get(ix, iy, iz);
        if shaped(b0) {
            shape_at(&self.w, ix, iy, iz, b0, &mut ps);
            if let Some(h) = hit_parts(&ps, &self.tex, [ix, iy, iz], &o, &d, !bullet) {
                return Some((h.0, [ix, iy, iz], Self::normal(h.1, h.2)));
            }
        }
        loop {
            if tmx < tmy && tmx < tmz {
                ix += sx;
                t = tmx;
                tmx += tdx;
                n = [-sx, 0, 0];
            } else if tmy < tmz {
                iy += sy;
                t = tmy;
                tmy += tdy;
                n = [0, -sy, 0];
            } else {
                iz += sz;
                t = tmz;
                tmz += tdz;
                n = [0, 0, -sz];
            }
            if t > maxd || !inb(ix, iy.max(0), iz) || iy >= WY {
                return None;
            }
            let b = self.w.get(ix, iy, iz);
            if b == AIR {
                continue;
            }
            if shaped(b) {
                shape_at(&self.w, ix, iy, iz, b, &mut ps);
                match hit_parts(&ps, &self.tex, [ix, iy, iz], &o, &d, !bullet) {
                    Some(h) => return Some((h.0, [ix, iy, iz], Self::normal(h.1, h.2))),
                    None => continue,
                }
            }
            if bullet {
                if b == WATER {
                    continue;
                }
                let face = if n[1] > 0 { 1 } else if n[1] < 0 { 2 } else { 0 };
                let p = [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
                let fr = |v: f32| v - floorf(v);
                let (u, v) = if n[0] != 0 {
                    (fr(p[2]), 1.0 - fr(p[1]))
                } else if n[1] != 0 {
                    (fr(p[0]), fr(p[2]))
                } else {
                    (fr(p[0]), 1.0 - fr(p[1]))
                };
                let tx = ((u * 16.0) as usize).min(15);
                let ty = ((v * 16.0) as usize).min(15);
                if self.tex[tex_of(b, face)][ty * 16 + tx] == TR {
                    continue;
                }
            }
            return Some((t, [ix, iy, iz], n));
        }
    }

    fn normal(axis: usize, sign: i32) -> [i32; 3] {
        let mut n = [0; 3];
        n[axis] = sign;
        n
    }

    /// Nearest entity hit by a ray (filter decides which count).
    fn ray_ent(&self, o: [f32; 3], d: [f32; 3], maxd: f32, f: impl Fn(&Ent) -> bool) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        for (i, e) in self.ents.iter().enumerate() {
            if e.dead || !f(e) {
                continue;
            }
            let (hw, h) = e.k.size();
            let hw = hw + 0.08;
            let lo = [e.b.x - hw, e.b.y, e.b.z - hw];
            let hi = [e.b.x + hw, e.b.y + h, e.b.z + hw];
            let (mut t0, mut t1) = (0.0f32, maxd);
            let mut ok = true;
            for a in 0..3 {
                if fabsf(d[a]) < 1e-6 {
                    if o[a] < lo[a] || o[a] > hi[a] {
                        ok = false;
                        break;
                    }
                } else {
                    let (mut ta, mut tb) = ((lo[a] - o[a]) / d[a], (hi[a] - o[a]) / d[a]);
                    if ta > tb {
                        core::mem::swap(&mut ta, &mut tb);
                    }
                    t0 = t0.max(ta);
                    t1 = t1.min(tb);
                    if t0 > t1 {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && best.map_or(true, |(_, bt)| t0 < bt) {
                best = Some((i, t0));
            }
        }
        best
    }

    fn update_look(&mut self) {
        let (o, d) = (self.eye(), self.view_dir());
        let mut l = Look { hit: false, t: REACH, x: 0, y: 0, z: 0, nx: 0, ny: 0, nz: 0, ent: None };
        if let Some((t, c, n)) = self.ray(o, d, REACH, false) {
            l = Look { hit: true, t, x: c[0], y: c[1], z: c[2], nx: n[0], ny: n[1], nz: n[2], ent: None };
        }
        if let Some((i, t)) = self.ray_ent(o, d, 4.0, |e| e.k != EK::Coin) {
            if t < l.t {
                l.ent = Some(i);
                l.hit = false;
            }
        }
        self.look = l;
    }

    // ------------------------------------------------------------ blocks

    fn feeder_at(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        self.feeders.iter().position(|f| f.x == x && f.y == y && f.z == z)
    }

    fn set_feeder_block(&mut self, i: usize) {
        let f = self.feeders[i];
        let b = match (f.kind, f.lvl > 0.5) {
            (0, false) => TROUGH,
            (0, true) => TROUGH_W,
            (_, false) => MANGER,
            (_, true) => MANGER_F,
        };
        if self.w.get(f.x, f.y, f.z) != b {
            self.w.set(f.x, f.y, f.z, b);
            self.topc_dirty = true;
        }
    }

    fn blocks_changed(&mut self) {
        self.w.relight();
        self.walk_dirty = true;
        self.topc_dirty = true;
        self.flow_t = 0.0;
    }

    /// Remove a block (both halves of a door); the player gets the
    /// building item back.
    fn break_block(&mut self, x: i32, y: i32, z: i32, by_player: bool) {
        let b = self.w.get(x, y, z);
        if b == AIR {
            return;
        }
        self.w.set(x, y, z, AIR);
        if matches!(b, DOOR | DOOR_O) {
            for dy in [-1, 1] {
                if matches!(self.w.get(x, y + dy, z), DOOR | DOOR_O) {
                    self.w.set(x, y + dy, z, AIR);
                }
            }
        }
        if let Some(i) = self.feeder_at(x, y, z) {
            let f = self.feeders.remove(i);
            if by_player && f.kind == 1 {
                self.inv[I_FEED] += (f.lvl / 50.0) as i32;
            }
        }
        let i = idx(x, y, z);
        self.dmg.retain(|d| d.0 != i);
        let col = match b {
            LEAVES | DLEAVES => 0x3e7c2c,
            WHEAT0..=WHEAT3 => 0xc8b050,
            IRONFENCE | TRAP => 0x505258,
            COBBLE => 0x787878,
            LAMP => 0xffd070,
            _ => 0x9a7a4c,
        };
        for _ in 0..10 {
            self.part(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5, col, 2.5, 0.12);
        }
        if by_player {
            let give: Option<(usize, i32)> = match b {
                FENCE => Some((I_FENCE, 1)),
                GATE | GATE_O => Some((I_GATE, 1)),
                PLANKS | OLDWOOD => Some((I_PLANKS, 1)),
                LOG => Some((I_PLANKS, 3)),
                TABLE => Some((I_PLANKS, 2)),
                COBBLE => Some((I_STONE, 1)),
                DOOR | DOOR_O => Some((I_DOOR, 1)),
                LAMP => Some((I_LAMP, 1)),
                TROUGH | TROUGH_W => Some((I_TROUGH, 1)),
                MANGER | MANGER_F => Some((I_MANGER, 1)),
                HAY => Some((I_FEED, 2)),
                IRONFENCE => Some((I_IRONF, 1)),
                TRAP => Some((I_TRAP, 1)),
                LADDER => Some((I_LADDER, 1)),
                WHEAT0 | WHEAT1 | WHEAT2 => Some((I_SEEDS, 1)),
                WHEAT3 => Some((I_FEED, 1)),
                _ => None,
            };
            if let Some((it, n)) = give {
                self.inv[it] += n;
                let name = match it {
                    I_FENCE => "aed",
                    I_GATE => "värav",
                    I_PLANKS => "lauad",
                    I_STONE => "kivi",
                    I_DOOR => "uks",
                    I_LAMP => "lamp",
                    I_TROUGH => "küna",
                    I_MANGER => "sõim",
                    I_IRONF => "raudaed",
                    I_TRAP => "püünis",
                    I_LADDER => "redel",
                    I_SEEDS => "seeme",
                    _ => "sööt",
                };
                self.say(&format!("+{} {}", n, name));
            }
        }
        self.sfx(sound::BREAK);
        self.blocks_changed();
    }

    /// How many axe hits a block takes (0: the axe can't break it).
    fn hardness(b: u8) -> i32 {
        match b {
            LEAVES | DLEAVES | LAMP | GLASS | WHEAT0 | WHEAT1 | WHEAT2 | WHEAT3 | TRAP | LADDER => 1,
            FENCE | GATE | GATE_O | TROUGH | TROUGH_W | MANGER | MANGER_F | HAY | TABLE | OLDWOOD => 2,
            IRONFENCE => 6,
            PLANKS | DOOR | DOOR_O => 3,
            LOG => 4,
            COBBLE => 5,
            _ => 0,
        }
    }

    fn monster_hits_block(&mut self, x: i32, y: i32, z: i32, d: f32) -> bool {
        let b = self.w.get(x, y, z);
        let hp = monster_hp(b);
        if hp <= 0.0 {
            return false;
        }
        let i = idx(x, y, z);
        let k = match self.dmg.iter().position(|e| e.0 == i) {
            Some(k) => k,
            None => {
                self.dmg.push((i, hp));
                self.dmg.len() - 1
            }
        };
        self.dmg[k].1 -= d;
        self.part(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5, 0x9a7a4c, 2.0, 0.1);
        if self.dmg[k].1 <= 0.0 {
            self.break_block(x, y, z, false);
            if matches!(b, FENCE | GATE | GATE_O | DOOR | DOOR_O | PLANKS | IRONFENCE) {
                self.say("Zombid lõhuvad aeda! Kaitse loomi!");
            }
        }
        true
    }

    fn place(&mut self) -> bool {
        let l = self.look;
        if !l.hit {
            return false;
        }
        let (item, b, name) = BUILD[self.blk];
        if self.inv[item] <= 0 {
            self.say(&format!("{} on otsas. Osta poest juurde.", name));
            self.sfx(sound::NO);
            return true;
        }
        let (x, y, z) = (l.x + l.nx, l.y + l.ny, l.z + l.nz);
        let tall = b == DOOR;
        let free = |w: &World, y: i32| matches!(w.get(x, y, z), AIR | WATER) && inb(x, y, z);
        if !free(&self.w, y) || (tall && !free(&self.w, y + 1)) {
            return true;
        }
        if b == TRAP && coll_h(self.w.get(x, y - 1, z)) < 1.0 {
            self.say("Püünis tuleb panna maa peale.");
            return true;
        }
        // not into the player or a creature
        let h = if tall { 2.0 } else { coll_h(b).max(1.0) };
        let overlaps = |bx: f32, by: f32, bz: f32, hw: f32, hh: f32| {
            bx + hw > x as f32 && bx - hw < x as f32 + 1.0 && bz + hw > z as f32 && bz - hw < z as f32 + 1.0 && by + hh > y as f32 && by < y as f32 + h
        };
        if overlaps(self.p.x, self.p.y, self.p.z, 0.3, 1.8) || self.ents.iter().any(|e| !e.dead && e.k != EK::Coin && overlaps(e.b.x, e.b.y, e.b.z, e.k.size().0, e.k.size().1)) {
            return true;
        }
        self.w.set(x, y, z, b);
        if tall {
            self.w.set(x, y + 1, z, b);
        }
        if b == TROUGH || b == MANGER {
            self.feeders.push(Feeder { x, y, z, kind: if b == TROUGH { 0 } else { 1 }, lvl: 0.0 });
        }
        self.inv[item] -= 1;
        self.sfx(sound::PLACE);
        self.swing_t = 0.25;
        self.blocks_changed();
        self.task_event(tasks::BUILD, 1);
        true
    }

    // ------------------------------------------------------------ things

    fn part(&mut self, x: f32, y: f32, z: f32, col: u32, sp: f32, s: f32) {
        let (a, b, c) = (self.rnd() - 0.5, self.rnd(), self.rnd() - 0.5);
        let life = 0.5 + self.rnd() * 0.5;
        self.parts.push(Part { x, y, z, vx: a * sp, vy: b * sp, vz: c * sp, life, col, s });
    }

    fn drop_coins(&mut self, x: f32, y: f32, z: f32, n: i32, val: i32) {
        for _ in 0..n {
            let mut c = Ent::new(EK::Coin, x, y + 0.8, z);
            c.val = val;
            c.b.vy = 4.0 + self.rnd() * 2.0;
            c.kx = (self.rnd() - 0.5) * 3.0;
            c.kz = (self.rnd() - 0.5) * 3.0;
            c.a = self.rnd() * 6.0;
            self.ents.push(c);
        }
    }

    /// A skinwalker drops its sheep skin.
    fn reveal(&mut self, i: usize) {
        if !self.ents[i].disg {
            return;
        }
        self.ents[i].disg = false;
        self.ents[i].cool = 0.6;
        let (x, y, z) = (self.ents[i].b.x, self.ents[i].b.y + 1.0, self.ents[i].b.z);
        for _ in 0..24 {
            let c = if self.rnd() < 0.5 { 0x30282a } else { 0xe4e0d4 };
            self.part(x, y, z, c, 3.0, 0.12);
        }
        self.sfx(sound::MAGIC);
        self.say("See polnud lammas! Skinwalker!");
    }

    fn hurt_monster(&mut self, i: usize, d: f32, dir: [f32; 3]) {
        if self.ents[i].disg {
            self.reveal(i);
        }
        let e = &mut self.ents[i];
        e.hp -= d;
        e.hurt = 0.2;
        let push = if e.k == EK::Boss { 0.6 } else { 3.0 };
        e.kx += dir[0] * push;
        e.kz += dir[2] * push;
        let (x, y, z) = (e.b.x, e.b.y + 1.2, e.b.z);
        let col = match e.k {
            EK::Zombie => 0x4a8030,
            EK::Boss => 0x305a24,
            _ => 0x501818,
        };
        let dead = e.hp <= 0.0;
        let k = e.k;
        for _ in 0..5 {
            self.part(x, y, z, col, 2.5, 0.1);
        }
        self.hit_t = 0.15;
        if dead {
            self.ents[i].dead = true;
            self.kills += 1;
            for _ in 0..if k == EK::Boss { 50 } else { 14 } {
                self.part(x, y - 0.4, z, col, 3.5, 0.14);
            }
            match k {
                EK::Zombie => self.drop_coins(x, y - 1.2, z, 3, 3),
                EK::Boss => {
                    self.drop_coins(x, y - 1.2, z, 15, 10);
                    self.say("Hiidzombi on alistatud! Korja mündid!");
                    self.task_event(tasks::BOSS, 1);
                }
                _ => {
                    self.drop_coins(x, y - 1.2, z, 5, 5);
                    self.task_event(tasks::SKIN, 1);
                }
            }
            self.task_event(tasks::KILL, 1);
            self.sfx(sound::DIE);
        } else {
            self.sfx(sound::HIT);
        }
    }

    /// A gun with the smith's upgrades: name, damage, cooldown, pellets,
    /// spread, ammunition.
    fn gun_stats(&self, g: usize) -> (&'static str, f32, f32, u32, f32, usize) {
        let (name, mut dmg, mut cd, mut pellets, spread, ammo) = GUNS[g];
        match g {
            0 if self.ups[UP_PISTOL] => {
                dmg *= 1.6;
                cd = 0.26;
            }
            1 if self.ups[UP_SHOTGUN] => {
                pellets = 12;
                cd = 0.75;
            }
            2 if self.ups[UP_RIFLE] => dmg *= 1.5,
            _ => {}
        }
        (name, dmg, cd, pellets, spread, ammo)
    }

    fn fire(&mut self) {
        let (name, dmgv, cd, pellets, spread, ammo) = self.gun_stats(self.gun);
        if self.inv[ammo] <= 0 {
            self.say(&format!("{}: laskemoon on otsas! Osta poest.", name));
            self.sfx(sound::NO);
            self.cool = 0.5;
            return;
        }
        self.inv[ammo] -= 1;
        self.cool = cd;
        self.flash_t = 0.08;
        self.swing_t = 0.2;
        self.sfx([sound::PISTOL, sound::SHOTGUN, sound::RIFLE][self.gun]);
        let o = self.eye();
        let d0 = self.view_dir();
        for _ in 0..pellets {
            let mut d = [d0[0] + (self.rnd() - 0.5) * spread * 2.0, d0[1] + (self.rnd() - 0.5) * spread * 2.0, d0[2] + (self.rnd() - 0.5) * spread * 2.0];
            let l = sqrtf(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
            for v in d.iter_mut() {
                *v /= l;
            }
            let wall = self.ray(o, d, 60.0, true).map_or(60.0, |h| h.0);
            if let Some((i, t)) = self.ray_ent(o, d, wall, |e| e.k.monster()) {
                self.hurt_monster(i, dmgv, d);
                // the rifle goes through into the next one
                if self.gun == 2 {
                    let o2 = [o[0] + d[0] * (t + 0.7), o[1] + d[1] * (t + 0.7), o[2] + d[2] * (t + 0.7)];
                    if let Some((j, _)) = self.ray_ent(o2, d, wall - t, |e| e.k.monster()) {
                        if j != i {
                            self.hurt_monster(j, dmgv * 0.7, d);
                        }
                    }
                }
            } else if wall < 60.0 {
                let p = [o[0] + d[0] * wall, o[1] + d[1] * wall, o[2] + d[2] * wall];
                self.part(p[0], p[1], p[2], 0xb0a890, 1.2, 0.05);
            }
        }
    }

    /// Left button / F: use what is in hand.
    fn use_item(&mut self, edge: bool) {
        if self.cool > 0.0 {
            return;
        }
        match self.slot {
            S_AXE => {
                self.cool = 0.42;
                self.swing_t = 0.3;
                let (o, d) = (self.eye(), self.view_dir());
                let wall = self.ray(o, d, 3.0, false).map_or(3.0, |h| h.0);
                if let Some((i, _)) = self.ray_ent(o, d, wall.min(2.8), |e| e.k.monster()) {
                    self.hurt_monster(i, if self.ups[UP_AXE] { 32.0 } else { 16.0 }, d);
                    return;
                }
                self.sfx(sound::SWING);
                let l = self.look;
                if l.hit && l.t < 4.5 {
                    let b = self.w.get(l.x, l.y, l.z);
                    let mut hard = Self::hardness(b);
                    if hard == 0 {
                        return;
                    }
                    if self.ups[UP_AXE] {
                        hard = (hard + 1) / 2;
                    }
                    let i = idx(l.x, l.y, l.z);
                    if self.chop.0 != i {
                        self.chop = (i, 0);
                    }
                    self.chop.1 += 1;
                    self.part(l.x as f32 + 0.5, l.y as f32 + 0.5, l.z as f32 + 0.5, 0x9a7a4c, 1.5, 0.08);
                    if self.chop.1 >= hard {
                        self.chop = (usize::MAX, 0);
                        self.break_block(l.x, l.y, l.z, true);
                    }
                }
            }
            S_GUN => self.fire(),
            S_SEEDS => {
                if edge {
                    self.plant();
                    self.cool = 0.15;
                }
            }
            S_BUILD => {
                if edge {
                    self.place();
                    self.cool = 0.15;
                }
            }
            _ => {
                if edge {
                    self.interact(true);
                    self.cool = 0.15;
                }
            }
        }
    }

    /// Right button / E (and the left button for bucket, feed, medicine
    /// and dynamite): open, take, give, talk; or place a block.
    fn interact(&mut self, from_use: bool) {
        let l = self.look;
        if self.slot == S_MED && from_use {
            if self.inv[I_MED] <= 0 {
                self.say("Ravimit pole. Pood müüb.");
            } else if self.hp >= 100.0 {
                self.say("Alex on terve.");
            } else {
                self.inv[I_MED] -= 1;
                self.hp = (self.hp + 40.0).min(100.0);
                self.sfx(sound::HEAL);
                self.say("Ravim: +40 elu");
            }
            return;
        }
        if let Some(i) = l.ent {
            let k = self.ents[i].k;
            if self.ents[i].disg {
                self.reveal(i);
                return;
            }
            match k {
                EK::Keeper => return self.open_shop(0),
                EK::Smith => return self.open_shop(1),
                EK::Malle => return self.talk_malle(),
                _ => {}
            }
            if k == EK::Dog {
                self.say("Muri liputab saba.");
                self.sfx(sound::BARK);
                return;
            }
            if k.animal() {
                self.animal_action(i);
                return;
            }
        }
        if l.hit {
            let b = self.w.get(l.x, l.y, l.z);
            match b {
                DOOR | DOOR_O => {
                    // both halves of a tall door, and the other wing of a
                    // double door (the barn's)
                    let nb = if b == DOOR { DOOR_O } else { DOOR };
                    for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                        for dy in -1..=1 {
                            if matches!(self.w.get(l.x + dx, l.y + dy, l.z + dz), DOOR | DOOR_O) {
                                self.w.set(l.x + dx, l.y + dy, l.z + dz, nb);
                            }
                        }
                    }
                    self.sfx(sound::DOOR);
                    self.blocks_changed();
                    return;
                }
                GATE | GATE_O => {
                    self.w.set(l.x, l.y, l.z, if b == GATE { GATE_O } else { GATE });
                    self.sfx(sound::DOOR);
                    self.blocks_changed();
                    return;
                }
                WHEAT0 | WHEAT1 | WHEAT2 | WHEAT3 => {
                    if self.bucket && b != WHEAT3 {
                        self.water_field(l.x, l.y - 1, l.z);
                    } else if b == WHEAT3 {
                        self.harvest(l.x, l.y, l.z);
                    } else {
                        let g = self.crops.iter().find(|c| c.0 == l.x && c.1 == l.y && c.2 == l.z).map_or(0.0, |c| c.3);
                        let pct = (((b - WHEAT0) as f32 * Self::STAGE + g) / (3.0 * Self::STAGE) * 100.0).min(99.0) as i32;
                        let wet = if self.crop_wet(l.x, l.y, l.z) { "" } else { " Kasta ämbriga, siis kasvab kiiremini." };
                        self.say(&format!("Nisu kasvab: {}%.{}", pct, wet));
                    }
                    return;
                }
                FARMLAND | FARMW if self.bucket && b == FARMLAND => {
                    self.water_field(l.x, l.y, l.z);
                    return;
                }
                FARMLAND | FARMW | GRASS | DIRT if self.slot == S_SEEDS => {
                    self.plant();
                    return;
                }
                WATER => {
                    if self.slot == S_BUCKET || from_use || !self.bucket {
                        if self.bucket {
                            self.say("Ämber on juba täis. Vala see künasse.");
                        } else {
                            self.bucket = true;
                            self.slot = S_BUCKET;
                            self.sfx(sound::SPLASH);
                            self.say("Ämber on täis vett.");
                        }
                        return;
                    }
                }
                TROUGH | TROUGH_W | MANGER | MANGER_F => {
                    if let Some(i) = self.feeder_at(l.x, l.y, l.z) {
                        let f = self.feeders[i];
                        if f.kind == 0 {
                            if self.bucket {
                                self.bucket = false;
                                self.feeders[i].lvl = (f.lvl + 50.0).min(100.0);
                                self.sfx(sound::SPLASH);
                                self.say(&format!("Küna: vett {}%", self.feeders[i].lvl as i32));
                                self.task_event(tasks::WATER, 1);
                            } else {
                                self.say(&format!("Küna: vett {}%. Too kaevust ämbriga vett.", f.lvl as i32));
                            }
                        } else if self.inv[I_FEED] > 0 && f.lvl < 99.0 {
                            self.inv[I_FEED] -= 1;
                            self.feeders[i].lvl = (f.lvl + 50.0).min(100.0);
                            self.sfx(sound::PLACE);
                            self.say(&format!("Sõim: sööta {}%", self.feeders[i].lvl as i32));
                            self.task_event(tasks::FEED, 1);
                        } else {
                            self.say(&format!("Sõim: sööta {}%{}", f.lvl as i32, if self.inv[I_FEED] == 0 { ". Sööt on otsas, osta poest." } else { "" }));
                        }
                        self.set_feeder_block(i);
                        return;
                    }
                }
                CHEST => {
                    self.open_chest(l.x, l.y, l.z);
                    return;
                }
                CHEST_O => {
                    self.say("Kirst on tühi.");
                    return;
                }
                BED => {
                    if self.night() {
                        self.say("Öösel ei saa magada: loomad vajavad kaitset!");
                    } else {
                        self.hp = self.hp.max(100.0);
                        self.do_save();
                    }
                    return;
                }
                DARK => {
                    if self.inv[I_DYN] > 0 {
                        self.inv[I_DYN] -= 1;
                        self.dyn_t = 5.0;
                        self.say("Dünamiit süüdatud! Jookse eemale!");
                        self.sfx(sound::FUSE);
                    } else {
                        self.say("Pimeduse kivi. Selle lõhkumiseks on vaja dünamiiti (pood, 400 kr).");
                    }
                    return;
                }
                _ => {}
            }
        }
        if (self.zone == SHOP || self.zone == SMITHY) && !from_use {
            self.open_shop(if self.zone == SHOP { 0 } else { 1 });
            return;
        }
        if !from_use && self.slot == S_BUILD {
            self.place();
            return;
        }
        if from_use {
            match self.slot {
                S_BUCKET => self.say(if self.bucket { "Vala vesi künasse või anna loomale." } else { "Täida ämber kaevust või tiigist." }),
                S_FEED => self.say("Anna sööta loomale või pane sõime."),
                S_DYN => self.say("Dünamiit on vana maja keldris oleva pimeduse kivi jaoks."),
                S_SEEDS => self.say("Külva seemned põllule (muru või muld sobib ka): klõpsa maa peal."),
                _ => {}
            }
        }
    }

    fn animal_action(&mut self, i: usize) {
        let e = self.ents[i].clone();
        let name = e.k.name();
        if e.product {
            self.ents[i].product = false;
            let (it, n, what) = match e.k {
                EK::Cow => (I_MILK, 1, "piima"),
                EK::Sheep => (I_WOOL, 1, "villa"),
                _ => (I_EGGS, 2, "muna"),
            };
            self.inv[it] += n;
            self.sfx(sound::PICK);
            self.say(&format!("{}: +{} {}. Müü poes!", name, n, what));
            self.task_event(tasks::COLLECT, n);
            return;
        }
        if self.slot == S_FEED || (self.slot != S_BUCKET && e.hunger < e.thirst) {
            if self.inv[I_FEED] <= 0 {
                self.say("Sööt on otsas. Osta poest.");
                return;
            }
            if e.hunger > 92.0 {
                self.say(&format!("{} on kõht täis.", name));
                return;
            }
            self.inv[I_FEED] -= 1;
            self.ents[i].hunger = 100.0;
            self.sfx(Self::voice(e.k));
            self.say(&format!("{} sõi kõhu täis.", name));
            self.task_event(tasks::FEED, 1);
            return;
        }
        if self.bucket {
            if e.thirst > 92.0 {
                self.say(&format!("{} ei ole janu.", name));
                return;
            }
            self.bucket = false;
            self.ents[i].thirst = 100.0;
            self.sfx(sound::SPLASH);
            self.say(&format!("{} jõi.", name));
            return;
        }
        self.sfx(Self::voice(e.k));
        self.say(&format!("{}: kõht {}%, janu {}%", name, (100.0 - e.hunger).max(0.0) as i32, (100.0 - e.thirst).max(0.0) as i32));
    }

    fn voice(k: EK) -> usize {
        match k {
            EK::Cow => sound::MOO,
            EK::Sheep => sound::BAA,
            EK::Chicken => sound::CLUCK,
            _ => sound::BARK,
        }
    }

    fn open_chest(&mut self, x: i32, y: i32, z: i32) {
        let loot = CHESTS.iter().find(|c| c.0 == x && c.1 == y && c.2 == z).map(|c| c.3).unwrap_or(9);
        let text = match loot {
            0 => {
                self.inv[I_FEED] += 4;
                self.inv[I_BULLETS] += 20;
                self.money += 20;
                "Vanaisa kirst: 4 kotti sööta, 20 padrunit, 20 kr"
            }
            1 => {
                self.inv[I_PLANKS] += 12;
                self.inv[I_FEED] += 4;
                self.money += 25;
                "Naabri kirst: 12 lauda, 4 kotti sööta, 25 kr"
            }
            2 => {
                self.guns[1] = true;
                self.inv[I_SHELLS] += 16;
                self.money += 30;
                self.gun = 1;
                self.slot = S_GUN;
                "Jahimehe kirst: HAAVLIPÜSS, 16 haavlit, 30 kr!"
            }
            3 => {
                self.money += 80;
                self.inv[I_SHELLS] += 10;
                self.inv[I_MED] += 2;
                "Keldri kirst: 80 kr, 10 haavlit, 2 ravimit"
            }
            4 => {
                self.inv[I_SEEDS] += 12;
                self.inv[I_FEED] += 4;
                "Aida kirst: 12 seemet, 4 kotti sööta"
            }
            5 => {
                self.money += 40;
                self.inv[I_TRAP] += 2;
                self.inv[I_BULLETS] += 20;
                "Vana kirst: 40 kr, 2 karupüünist, 20 padrunit"
            }
            _ => "Kirst on tühi.",
        };
        self.w.set(x, y, z, CHEST_O);
        self.sfx(sound::COIN);
        self.say(text);
    }

    fn open_shop(&mut self, which: usize) {
        if self.shop != which {
            self.shop_sel = 0;
        }
        self.shop = which;
        self.st = St::Shop;
        self.sfx(sound::DOOR);
    }

    /// The wares of the open shop.
    fn wares(&self) -> &'static [Ware] {
        if self.shop == 1 {
            &SMITH_WARES
        } else {
            &WARES
        }
    }

    fn buy(&mut self, n: usize) {
        let ware = &self.wares()[n];
        let (price, name, buy) = (ware.price, ware.name, ware.buy);
        match buy {
            Buy::Gun(g) if self.guns[g] => {
                self.say("See relv on sul juba olemas.");
                return;
            }
            Buy::Lantern if self.lantern => {
                self.say("Latern on sul juba olemas.");
                return;
            }
            Buy::Pump if self.pump => {
                self.say("Automaatpump on juba olemas.");
                return;
            }
            Buy::Feeder if self.feeder => {
                self.say("Söödaautomaat on juba olemas.");
                return;
            }
            Buy::Animal(EK::Dog) if self.ents.iter().any(|e| e.k == EK::Dog) => {
                self.say("Muri on juba sinu juures.");
                return;
            }
            Buy::Armor(_) if self.armor >= 100.0 => {
                self.say("Soomus on juba täis.");
                return;
            }
            Buy::Up(u) if self.ups[u] => {
                self.say("See täiendus on sul juba olemas.");
                return;
            }
            Buy::Up(UP_SHOTGUN) if !self.guns[1] => {
                self.say("Priidu: Sul pole haavlipüssi. Leia see jahionnist või osta Mardi poest.");
                return;
            }
            Buy::Up(UP_RIFLE) if !self.guns[2] => {
                self.say("Priidu: Sul pole vintpüssi. Mart müüb seda.");
                return;
            }
            _ => {}
        }
        if self.money < price {
            self.say(&format!("Raha ei jätku: {} maksab {} kr.", name, price));
            self.sfx(sound::NO);
            return;
        }
        self.money -= price;
        match buy {
            Buy::Item(it, k) => self.inv[it] += k,
            Buy::Gun(g) => {
                self.guns[g] = true;
                self.gun = g;
                let it = GUNS[g].5;
                self.inv[it] += if g == 1 { 10 } else { 10 };
            }
            Buy::Animal(k) => {
                let (x, z) = if k == EK::Dog { (self.p.x, self.p.z) } else { PEN_SPOT };
                let mut e = Ent::new(k, x + self.rnd() - 0.5, G as f32 + 0.5, z + self.rnd() - 0.5);
                e.hunger = 100.0;
                e.thirst = 100.0;
                self.ents.push(e);
            }
            Buy::Armor(a) => self.armor = (self.armor + a).min(100.0),
            Buy::Lantern => self.lantern = true,
            Buy::Pump => self.pump = true,
            Buy::Feeder => self.feeder = true,
            Buy::Up(u) => {
                self.ups[u] = true;
                self.task_event(tasks::SMITH, 1);
            }
        }
        self.sfx(sound::CASH);
        let extra = match buy {
            Buy::Animal(EK::Dog) => " Muri tuleb sinuga kaasa.",
            Buy::Animal(_) => " Loom ootab karjamaal.",
            Buy::Pump => " Künad täituvad nüüd ise.",
            Buy::Feeder => " Sõimed täituvad ise (sööt läheb sinu kotist).",
            Buy::Up(_) => " Priidu tagub ja lihvib: valmis!",
            Buy::Item(I_TRAP, _) => " Pane püünis koletiste teele (ehitus, 5).",
            _ => "",
        };
        if matches!(buy, Buy::Up(_)) {
            self.sfx(sound::CLANG);
        }
        self.say(&format!("Ostsid: {}.{}", name, extra));
    }

    fn sell_all(&mut self) {
        let v = self.inv[I_MILK] * PRICE_MILK + self.inv[I_EGGS] * PRICE_EGG + self.inv[I_WOOL] * PRICE_WOOL;
        if v == 0 {
            self.say("Pole midagi müüa. Too piima, mune ja villa.");
            return;
        }
        self.inv[I_MILK] = 0;
        self.inv[I_EGGS] = 0;
        self.inv[I_WOOL] = 0;
        self.money += v;
        self.sfx(sound::CASH);
        self.say(&format!("Müüsid tooted: +{} kr", v));
        self.task_event(tasks::SELL, v);
    }

    // ------------------------------------------------------------ the field

    /// Seconds a wheat stage takes (half that on watered land).
    const STAGE: f32 = 60.0;

    /// Watered land, or water near it.
    fn crop_wet(&self, x: i32, y: i32, z: i32) -> bool {
        if self.w.get(x, y - 1, z) == FARMW {
            return true;
        }
        (-4..=4).any(|dz| (-4..=4).any(|dx| self.w.get(x + dx, y - 1, z + dz) == WATER))
    }

    /// Sow a seed where Alex looks (grass and dirt turn into a field), or
    /// harvest ripe wheat and sow again.
    fn plant(&mut self) {
        let l = self.look;
        if !l.hit {
            self.say("Külva seemned põllule: vaata maa poole ja klõpsa.");
            return;
        }
        let b = self.w.get(l.x, l.y, l.z);
        if b == WHEAT3 {
            self.harvest(l.x, l.y, l.z);
            if self.inv[I_SEEDS] > 0 {
                self.sow(l.x, l.y - 1, l.z);
            }
            return;
        }
        if (WHEAT0..WHEAT3).contains(&b) {
            self.say("Siin juba kasvab nisu.");
            return;
        }
        if !matches!(b, GRASS | DIRT | FARMLAND | FARMW) || l.ny != 1 || self.w.get(l.x, l.y + 1, l.z) != AIR {
            self.say("Seemneid saab külvata maa peale (muru, muld või põld).");
            self.sfx(sound::NO);
            return;
        }
        if self.inv[I_SEEDS] <= 0 {
            self.say("Seemned on otsas. Mart müüb seemneid, küps nisu annab neid juurde.");
            self.sfx(sound::NO);
            return;
        }
        self.sow(l.x, l.y, l.z);
        let wet = if self.crop_wet(l.x, l.y + 1, l.z) { "" } else { " Kasta ämbriga, siis kasvab kiiremini." };
        self.say(&format!("Külvatud! Seemneid: {}.{}", self.inv[I_SEEDS], wet));
    }

    /// One seed into the ground at x, y, z (the ground block).
    fn sow(&mut self, x: i32, y: i32, z: i32) {
        if matches!(self.w.get(x, y, z), GRASS | DIRT) {
            self.w.set(x, y, z, FARMLAND);
        }
        self.w.set(x, y + 1, z, WHEAT0);
        self.inv[I_SEEDS] -= 1;
        self.crops.push((x, y + 1, z, 0.0));
        self.sfx(sound::PLACE);
        self.swing_t = 0.25;
        self.topc_dirty = true;
        self.task_event(tasks::PLANT, 1);
    }

    fn harvest(&mut self, x: i32, y: i32, z: i32) {
        self.w.set(x, y, z, AIR);
        if self.w.get(x, y - 1, z) == FARMW {
            self.w.set(x, y - 1, z, FARMLAND);
        }
        self.crops.retain(|c| !(c.0 == x && c.1 == y && c.2 == z));
        let seeds = 1 + (self.rnd() < 0.5) as i32;
        self.inv[I_FEED] += 1;
        self.inv[I_SEEDS] += seeds;
        for _ in 0..8 {
            self.part(x as f32 + 0.5, y as f32 + 0.4, z as f32 + 0.5, 0xd8b850, 2.0, 0.07);
        }
        self.sfx(sound::RUSTLE);
        self.swing_t = 0.25;
        self.topc_dirty = true;
        self.say(&format!("Nisu lõigatud: +1 kott sööta, +{} seemet", seeds));
        self.task_event(tasks::HARVEST, 1);
    }

    /// Pour the bucket on the field: the land around turns wet.
    fn water_field(&mut self, x: i32, y: i32, z: i32) {
        for dz in -1..=1 {
            for dx in -1..=1 {
                if self.w.get(x + dx, y, z + dz) == FARMLAND {
                    self.w.set(x + dx, y, z + dz, FARMW);
                }
            }
        }
        self.bucket = false;
        self.sfx(sound::SPLASH);
        self.topc_dirty = true;
        for _ in 0..10 {
            self.part(x as f32 + 0.5, y as f32 + 1.2, z as f32 + 0.5, 0x5080e0, 2.0, 0.06);
        }
        self.say("Põld on kastetud: nisu kasvab nüüd kaks korda kiiremini.");
    }

    fn update_crops(&mut self, dt: f32) {
        self.crop_t += dt;
        if self.crop_t < 0.5 {
            return;
        }
        let step = self.crop_t;
        self.crop_t = 0.0;
        let mut k = 0;
        while k < self.crops.len() {
            let (x, y, z, t) = self.crops[k];
            let b = self.w.get(x, y, z);
            if !(WHEAT0..WHEAT3).contains(&b) {
                self.crops.swap_remove(k);
                continue;
            }
            let t = t + step * if self.crop_wet(x, y, z) { 2.0 } else { 1.0 };
            if t >= Self::STAGE {
                self.w.set(x, y, z, b + 1);
                self.topc_dirty = true;
                self.crops[k].3 = 0.0;
            } else {
                self.crops[k].3 = t;
            }
            k += 1;
        }
    }

    // ------------------------------------------------------------ walking maps

    fn rebuild_walk(&mut self) {
        for z in 0..WZ {
            for x in 0..WX {
                let mut v: i8 = -1;
                for y in G - 1..=G + 3 {
                    let below = coll_h(self.w.get(x, y - 1, z));
                    if (below - 1.0).abs() < 0.01 && coll_h(self.w.get(x, y, z)) == 0.0 && coll_h(self.w.get(x, y + 1, z)) == 0.0 && self.w.get(x, y, z) != WATER {
                        v = y as i8;
                        break;
                    }
                }
                if v < 0 && matches!(self.w.get(x, G, z), FENCE | GATE) {
                    v = -2;
                }
                self.walk[(z * WX + x) as usize] = v;
            }
        }
        self.walk_dirty = false;
    }

    /// Breadth-first distances (in cells) to the sources over walkable
    /// cells; `jump`: skinwalkers, who leap fences and 2-block steps.
    fn flow(&self, src: &[(i32, i32)], jump: bool) -> Vec<u16> {
        let mut d = vec![UNREACH; (WX * WZ) as usize];
        let mut q: Vec<u32> = Vec::with_capacity(4096);
        let floor = |x: i32, z: i32| -> Option<i32> {
            let v = self.walk[(z * WX + x) as usize];
            if v >= 0 {
                Some(v as i32)
            } else if v == -2 && jump {
                Some(G)
            } else {
                None
            }
        };
        for &(x, z) in src {
            if (0..WX).contains(&x) && (0..WZ).contains(&z) {
                let i = (z * WX + x) as usize;
                if d[i] != 0 {
                    d[i] = 0;
                    q.push(i as u32);
                }
            }
        }
        let mut h = 0;
        let maxstep = if jump { 2 } else { 1 };
        while h < q.len() {
            let i = q[h] as usize;
            h += 1;
            let (x, z) = (i as i32 % WX, i as i32 / WX);
            let cf = floor(x, z).unwrap_or(G);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, nz) = (x + dx, z + dz);
                if !(1..WX - 1).contains(&nx) || !(1..WZ - 1).contains(&nz) {
                    continue;
                }
                let j = (nz * WX + nx) as usize;
                if d[j] != UNREACH {
                    continue;
                }
                if let Some(nf) = floor(nx, nz) {
                    if (nf - cf).abs() <= maxstep {
                        d[j] = d[i] + 1;
                        q.push(j as u32);
                    }
                }
            }
        }
        d
    }

    fn update_flows(&mut self) {
        if self.walk_dirty {
            self.rebuild_walk();
        }
        let animals: Vec<(i32, i32)> = self.ents.iter().filter(|e| !e.dead && e.k.animal()).map(|e| (floorf(e.b.x) as i32, floorf(e.b.z) as i32)).collect();
        let src = if animals.is_empty() { vec![(floorf(self.p.x) as i32, floorf(self.p.z) as i32)] } else { animals };
        if self.ents.iter().any(|e| e.k.monster() && !e.dead) {
            self.flow_z = self.flow(&src, false);
            self.flow_s = self.flow(&src, true);
        }
        let z = &ZONES[BARN];
        let mut home = Vec::new();
        for zz in z.z0 + 2..z.z1 - 1 {
            for xx in z.x0 + 2..z.x1 - 1 {
                home.push((xx, zz));
            }
        }
        self.flow_home = self.flow(&home, false);
    }

    /// Steer along a flow field: the centre of the lowest neighbour cell.
    fn follow(&self, f: &[u16], x: f32, z: f32) -> Option<(f32, f32)> {
        let (cx, cz) = (floorf(x) as i32, floorf(z) as i32);
        if !(1..WX - 1).contains(&cx) || !(1..WZ - 1).contains(&cz) {
            return None;
        }
        let here = f[(cz * WX + cx) as usize];
        if here == UNREACH {
            return None;
        }
        if here == 0 {
            return Some((x, z));
        }
        let mut best = (here, cx, cz);
        for dz in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let v = f[((cz + dz) * WX + cx + dx) as usize];
                if dx != 0 && dz != 0 {
                    // no corner cutting
                    if f[(cz * WX + cx + dx) as usize] == UNREACH || f[((cz + dz) * WX + cx) as usize] == UNREACH {
                        continue;
                    }
                }
                if v < best.0 {
                    best = (v, cx + dx, cz + dz);
                }
            }
        }
        Some((best.1 as f32 + 0.5, best.2 as f32 + 0.5))
    }

    // ------------------------------------------------------------ update

    fn held(&self, usages: &[u8], action: usize, now: u64) -> bool {
        usages.iter().any(|u| keyboard::held(*u)) || now < self.pulse[action] + 160
    }

    fn update(&mut self, dt: f32, now: u64) {
        self.clock += dt;
        self.msg_t -= dt;
        self.zone_t -= dt;
        self.hurt_t = (self.hurt_t - dt).max(0.0);
        self.swing_t = (self.swing_t - dt).max(0.0);
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.hit_t = (self.hit_t - dt).max(0.0);
        self.step_s = (self.step_s - dt * 4.0).max(0.0);
        if self.st == St::Title {
            self.yaw += dt * 0.12;
            return;
        }
        if self.st != St::Play && self.st != St::Shop {
            return;
        }
        self.update_time(dt);
        if self.st == St::Play {
            self.update_player(dt, now);
        }
        self.flow_t -= dt;
        if self.flow_t <= 0.0 {
            self.flow_t = 0.8;
            self.update_flows();
        }
        self.update_ents(dt);
        self.update_feeders(dt);
        self.update_crops(dt);
        self.task_check();
        // particles
        for p in self.parts.iter_mut() {
            p.vy -= 12.0 * dt;
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.z += p.vz * dt;
            p.life -= dt;
        }
        self.parts.retain(|p| p.life > 0.0);
        if self.parts.len() > 400 {
            let n = self.parts.len() - 400;
            self.parts.drain(..n);
        }
        // dynamite
        if self.dyn_t > 0.0 {
            self.dyn_t -= dt;
            let (x, y, z) = DARK_AT;
            if (self.clock * 20.0) as i32 % 2 == 0 {
                self.part(x as f32 + 0.5, y as f32 + 2.2, z as f32 + 0.5, 0xffc040, 1.0, 0.05);
            }
            if self.dyn_t <= 0.0 {
                self.explode();
            }
        }
        self.update_look();
        // zones
        let (px, pz) = (floorf(self.p.x) as i32, floorf(self.p.z) as i32);
        let zn = ZONES.iter().position(|z| px >= z.x0 && px <= z.x1 && pz >= z.z0 && pz <= z.z1).unwrap_or(usize::MAX);
        if zn != self.zone {
            self.zone = zn;
            if zn != usize::MAX {
                self.zone_t = 2.5;
            }
        }
    }

    fn explode(&mut self) {
        let (x, y, z) = DARK_AT;
        let (cx, cy, cz) = (x as f32 + 0.5, y as f32 + 1.0, z as f32 + 0.5);
        for dy in -1..=2 {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let b = self.w.get(x + dx, y + dy, z + dz);
                    if matches!(b, DARK | COBBLE | STONE | TABLE) && y + dy >= 3 {
                        self.w.set(x + dx, y + dy, z + dz, AIR);
                    }
                }
            }
        }
        for _ in 0..60 {
            let c = if self.rnd() < 0.5 { 0xff9020 } else { 0x8040c0 };
            self.part(cx, cy, cz, c, 9.0, 0.22);
        }
        self.sfx(sound::BOOM);
        let d = sqrtf((self.p.x - cx) * (self.p.x - cx) + (self.p.z - cz) * (self.p.z - cz) + (self.p.y - cy) * (self.p.y - cy));
        if d < 4.0 {
            self.damage((4.0 - d) * 20.0);
        }
        for e in self.ents.iter_mut() {
            if e.k.monster() {
                e.dead = true;
            }
        }
        self.dark_alive = false;
        self.spawn_z = 0;
        self.spawn_s = 0;
        self.blocks_changed();
        if !self.won_shown {
            self.won_shown = true;
            self.st = St::Won;
        }
    }

    fn update_time(&mut self, dt: f32) {
        let prev = self.tod;
        self.tod += dt / DAY_LEN;
        if prev < DUSK && self.tod >= DUSK {
            let out = self.ents.iter().filter(|e| e.k.animal() && !e.dead).count();
            if self.dark_alive {
                self.say(if out > 0 { "Päike loojub! Vii loomad lauta ja pane uks kinni." } else { "Päike loojub!" });
                self.hide_skinwalker();
            } else {
                self.say("Päike loojub. Pimeduse kivi on hävitatud: öö on rahulik.");
            }
        }
        if prev < NIGHT && self.tod >= NIGHT {
            self.start_night();
        }
        if prev < DAWN && self.tod >= DAWN {
            // the sun comes up: monsters still out burn away
            let mut any = false;
            for e in self.ents.iter_mut() {
                if e.k.monster() && !e.dead {
                    e.hurt = 99.0;
                    any = true;
                }
            }
            self.spawn_z = 0;
            self.spawn_s = 0;
            self.blood = false;
            if any {
                self.say("Päike tõuseb: koletised põlevad!");
            }
        }
        if self.tod >= 1.0 {
            self.tod -= 1.0;
            self.new_day();
        }
        // spawning: the old house, and from night 3 the graveyard too
        if self.spawn_z + self.spawn_s > 0 {
            self.spawn_t -= dt;
            if self.spawn_t <= 0.0 {
                let alive = self.ents.iter().filter(|e| e.k.monster() && !e.dead).count();
                if alive < 24 {
                    let skin = self.spawn_s > 0 && (self.spawn_z == 0 || self.rnd() < 0.35);
                    if skin {
                        self.spawn_s -= 1;
                    } else {
                        self.spawn_z -= 1;
                    }
                    let grave = !skin && self.day >= 3 && self.rnd() < 0.4;
                    let (sx, sz) = if grave { GRAVE_SPOT } else { MONSTER_SPOT };
                    let (x, z) = (sx + self.rnd() * 2.0 - 1.0, sz + self.rnd() * 2.0 - 1.0);
                    let mut e = Ent::new(if skin { EK::Skin } else { EK::Zombie }, x, G as f32, z);
                    e.a = core::f32::consts::PI;
                    self.ents.push(e);
                }
                self.spawn_t = if self.blood { 3.5 } else { 5.0 };
            }
        }
    }

    fn start_night(&mut self) {
        // the hidden skinwalker drops its sheep skin
        for i in 0..self.ents.len() {
            if self.ents[i].disg && !self.ents[i].dead {
                self.reveal(i);
            }
        }
        if !self.dark_alive {
            return;
        }
        let n = self.day;
        self.blood = n % 5 == 0;
        self.spawn_z = (3 + n * 2).min(18);
        self.spawn_s = if n >= 2 { (n - 1).min(6) } else { 0 };
        if self.blood {
            self.spawn_z = (self.spawn_z * 3 / 2).min(24);
            let (x, z) = MONSTER_SPOT;
            let mut e = Ent::new(EK::Boss, x, G as f32, z);
            e.a = core::f32::consts::PI;
            self.ents.push(e);
        }
        self.spawn_t = 4.0;
        self.sfx(if self.blood { sound::ROAR } else { sound::BELL });
        let txt = if self.blood {
            format!("VEREKUU! Öö {}: Hiidzombi tuleb koos koletiste hordiga!", n)
        } else if n == 3 {
            format!("Öö {}: zombid tõusevad nüüd ka kalmistult! Kaitse loomi!", n)
        } else if self.spawn_s > 0 {
            format!("Öö {}: zombid ja skinwalkerid tulevad! Kaitse loomi!", n)
        } else {
            format!("Öö {}: zombid tulevad vanast majast! Kaitse loomi!", n)
        };
        self.say(&txt);
    }

    /// From the second evening: a skinwalker in a sheep skin walks with the
    /// flock (it shows at nightfall, or when someone comes too close).
    fn hide_skinwalker(&mut self) {
        if self.day < 2 || self.disg_day == self.day {
            return;
        }
        self.disg_day = self.day;
        let near: Vec<(f32, f32)> = self.ents.iter().filter(|e| e.k == EK::Sheep && !e.dead).map(|e| (e.b.x, e.b.z)).collect();
        let (x, z) = if near.is_empty() { PEN_SPOT } else { near[(self.rnd() * near.len() as f32) as usize % near.len()] };
        let mut e = Ent::new(EK::Skin, x + self.rnd() * 2.0 - 1.0, G as f32 + 0.5, z + self.rnd() * 2.0 - 1.0);
        e.disg = true;
        self.ents.push(e);
    }

    fn new_day(&mut self) {
        self.day += 1;
        let mut made = 0;
        for e in self.ents.iter_mut() {
            if e.k.animal() && !e.dead && e.hunger > 30.0 && e.thirst > 30.0 {
                e.product = true;
                made += 1;
            }
            if e.k == EK::Dog {
                e.hp = e.k.max_hp();
            }
        }
        self.sfx(sound::ROOSTER);
        let animals = self.ents.iter().filter(|e| e.k.animal() && !e.dead).count();
        if animals == 0 && self.money < 15 {
            self.st = St::Lost;
            return;
        }
        let tail = if made > 0 { format!(" {} looma andsid toodangut: korja need (E).", made) } else { String::from(" Toida ja joota loomi, siis annavad nad piima, mune ja villa.") };
        self.say(&format!("Päev {}. Hommik!{}", self.day, tail));
        self.do_save();
    }

    fn damage(&mut self, d: f32) {
        let mut d = if self.ups[UP_HELMET] { d * 0.75 } else { d };
        if self.armor > 0.0 {
            let a = (d * 0.6).min(self.armor);
            self.armor -= a;
            d -= a;
        }
        self.hp -= d;
        self.hurt_t = 0.4;
        self.sfx(sound::HURT);
        if self.hp <= 0.0 {
            self.hp = 0.0;
            self.st = St::Dead;
        }
    }

    fn respawn(&mut self) {
        let lost = self.money / 4;
        self.money -= lost;
        self.hp = 100.0;
        self.p = Body { x: BED_SPOT.0, y: G as f32, z: BED_SPOT.1, vy: 0.0, ground: true };
        self.st = St::Play;
        self.last = 0;
        self.say(&format!("Alex ärkas kodus voodis. Kaotasid {} kr.", lost));
    }

    fn update_player(&mut self, dt: f32, now: u64) {
        let (ctrl, shift) = keyboard::mods();
        let fwd = self.held(&[U_W, U_UP], A_FWD, now) as i32 - self.held(&[U_S, U_DOWN], A_BACK, now) as i32;
        let strafe = self.held(&[U_D], A_SR, now) as i32 - self.held(&[U_A], A_SL, now) as i32;
        let turn = self.held(&[U_RIGHT], A_TR, now) as i32 - self.held(&[U_LEFT], A_TL, now) as i32;
        self.yaw += turn as f32 * dt * 2.4;
        let (c, s) = (cosf(self.yaw), sinf(self.yaw));
        let (mut mx, mut mz) = (c * fwd as f32 - s * strafe as f32, s * fwd as f32 + c * strafe as f32);
        let len = sqrtf(mx * mx + mz * mz);
        let water = self.in_water(&self.p);
        if len > 0.0 {
            let sp = if shift { 6.2 } else { 4.3 } * if water { 0.5 } else { 1.0 } * dt / len;
            mx *= sp;
            mz *= sp;
            self.bob += dt * if shift { 12.0 } else { 9.0 };
        }
        if self.held(&[U_SPACE], A_JUMP, now) {
            if water {
                self.p.vy = 3.6;
            } else if self.p.ground {
                self.p.vy = 8.0;
                self.p.ground = false;
            }
        }
        if self.on_ladder(&self.p) {
            // climb: forward or jump up, back down, otherwise hold on
            let up = fwd > 0 || self.held(&[U_SPACE], A_JUMP, now);
            self.p.vy = if up { 3.2 } else if fwd < 0 { -3.2 } else { 0.0 };
        }
        let mut b = self.p;
        let y0 = b.y;
        self.phys(&mut b, 0.3, 1.8, mx, mz, 1.0, dt);
        if b.ground && b.y > y0 + 0.3 && self.p.ground {
            self.step_s += b.y - y0;
        }
        self.p = b;
        self.cool -= dt;
        let use_held = ctrl || self.mouse_l || self.held(&[U_F], A_USE, now);
        if use_held && matches!(self.slot, S_GUN | S_AXE) {
            self.use_item(false);
        }
        // coins
        let (px, py, pz) = (self.p.x, self.p.y, self.p.z);
        let mut got = 0;
        for e in self.ents.iter_mut() {
            if e.k != EK::Coin || e.dead {
                continue;
            }
            let (dx, dy, dz) = (px - e.b.x, py + 0.8 - e.b.y, pz - e.b.z);
            let d = sqrtf(dx * dx + dy * dy + dz * dz);
            if d < 1.3 {
                e.dead = true;
                got += e.val;
            } else if d < 3.5 {
                e.b.x += dx / d * dt * 6.0;
                e.b.z += dz / d * dt * 6.0;
            }
        }
        if got > 0 {
            self.money += got;
            self.sfx(sound::COIN);
            self.say(&format!("+{} kr", got));
        }
    }

    fn update_feeders(&mut self, dt: f32) {
        for i in 0..self.feeders.len() {
            let f = self.feeders[i];
            if f.kind == 0 && self.pump && f.lvl < 100.0 {
                self.feeders[i].lvl = (f.lvl + dt * 8.0).min(100.0);
            }
            if f.kind == 1 && self.feeder && f.lvl < 40.0 && self.inv[I_FEED] > 0 {
                self.inv[I_FEED] -= 1;
                self.feeders[i].lvl += 50.0;
            }
            self.set_feeder_block(i);
        }
    }

    fn in_barn(x: f32, z: f32) -> bool {
        let b = &ZONES[BARN];
        x > b.x0 as f32 + 1.0 && x < b.x1 as f32 && z > b.z0 as f32 + 1.0 && z < b.z1 as f32
    }

    fn update_ents(&mut self, dt: f32) {
        let night = self.night() || self.tod >= DUSK;
        let n = self.ents.len();
        let mut events: Vec<(u8, usize, f32)> = Vec::new();
        for i in 0..n {
            let mut e = self.ents[i].clone();
            if e.dead {
                continue;
            }
            e.t += dt;
            e.cool -= dt;
            e.hurt = if e.hurt > 50.0 { e.hurt } else { (e.hurt - dt).max(0.0) };
            let (hw, h) = e.k.size();
            // knock-back decays
            let (kx, kz) = (e.kx * dt, e.kz * dt);
            e.kx *= 1.0 - (dt * 6.0).min(1.0);
            e.kz *= 1.0 - (dt * 6.0).min(1.0);
            let mut goal: Option<(f32, f32, f32)> = None; // x, z, speed factor
            match e.k {
                EK::Coin => {
                    e.a += dt * 3.0;
                    let mut b = e.b;
                    self.phys(&mut b, 0.12, 0.25, kx, kz, 0.0, dt);
                    if b.ground {
                        e.kx = 0.0;
                        e.kz = 0.0;
                    }
                    e.b = b;
                    if e.t > 240.0 {
                        e.dead = true;
                    }
                    self.ents[i] = e;
                    continue;
                }
                EK::Keeper | EK::Malle | EK::Smith => {
                    let (dx, dz) = (self.p.x - e.b.x, self.p.z - e.b.z);
                    if dx * dx + dz * dz < 100.0 {
                        e.a = atan2f(dz, dx);
                    }
                    self.ents[i] = e;
                    continue;
                }
                EK::Cow | EK::Sheep | EK::Chicken => {
                    e.hunger = (e.hunger - dt * 0.11).max(0.0);
                    e.thirst = (e.thirst - dt * 0.15).max(0.0);
                    if e.hunger <= 0.0 || e.thirst <= 0.0 {
                        e.hp -= dt * 0.35;
                        if e.hp <= 0.0 {
                            e.dead = true;
                            events.push((1, i, 0.0));
                            self.ents[i] = e;
                            continue;
                        }
                    }
                    // flee from monsters
                    let threat = self.ents.iter().filter(|m| m.k.monster() && !m.dead && !m.disg).map(|m| (m.b.x, m.b.z, (m.b.x - e.b.x) * (m.b.x - e.b.x) + (m.b.z - e.b.z) * (m.b.z - e.b.z))).fold(None, |a: Option<(f32, f32, f32)>, m| if a.map_or(true, |a| m.2 < a.2) { Some(m) } else { a });
                    if let Some((mx, mz, d2)) = threat.filter(|t| t.2 < 30.0) {
                        let d = sqrtf(d2).max(0.1);
                        goal = Some((e.b.x - (mx - e.b.x) / d * 3.0, e.b.z - (mz - e.b.z) / d * 3.0, 1.8));
                        let _ = (mx, mz);
                    } else if night && !Self::in_barn(e.b.x, e.b.z) {
                        if let Some((gx, gz)) = self.follow(&self.flow_home, e.b.x, e.b.z) {
                            goal = Some((gx, gz, 1.3));
                        }
                    }
                    if goal.is_none() {
                        // thirsty or hungry: go to a trough or manger
                        let want = if e.thirst < 55.0 { Some(0u8) } else if e.hunger < 55.0 { Some(1u8) } else { None };
                        if let Some(kind) = want {
                            let best = self
                                .feeders
                                .iter()
                                .enumerate()
                                .filter(|(_, f)| f.kind == kind && f.lvl > 1.0)
                                .map(|(k, f)| (k, (f.x as f32 + 0.5 - e.b.x) * (f.x as f32 + 0.5 - e.b.x) + (f.z as f32 + 0.5 - e.b.z) * (f.z as f32 + 0.5 - e.b.z)))
                                .filter(|(_, d)| *d < 18.0 * 18.0)
                                .fold(None, |a: Option<(usize, f32)>, c| if a.map_or(true, |a| c.1 < a.1) { Some(c) } else { a });
                            if let Some((k, d2)) = best {
                                let f = self.feeders[k];
                                if d2 < 1.6 * 1.6 {
                                    let take = 20.0f32.min(f.lvl);
                                    self.feeders[k].lvl -= take;
                                    if kind == 0 {
                                        e.thirst = (e.thirst + take * 3.0).min(100.0);
                                    } else {
                                        e.hunger = (e.hunger + take * 3.0).min(100.0);
                                    }
                                } else {
                                    goal = Some((f.x as f32 + 0.5, f.z as f32 + 0.5, 1.0));
                                }
                            }
                        }
                    }
                    if goal.is_none() {
                        e.gt -= dt;
                        if e.gt <= 0.0 {
                            e.gt = 3.0 + self.rnd() * 5.0;
                            if self.rnd() < 0.4 {
                                e.gx = e.b.x;
                                e.gz = e.b.z;
                            } else {
                                e.gx = e.b.x + (self.rnd() - 0.5) * 8.0;
                                e.gz = e.b.z + (self.rnd() - 0.5) * 8.0;
                                if night && Self::in_barn(e.b.x, e.b.z) {
                                    let bz = &ZONES[BARN];
                                    e.gx = e.gx.clamp(bz.x0 as f32 + 1.5, bz.x1 as f32 - 0.5);
                                    e.gz = e.gz.clamp(bz.z0 as f32 + 1.5, bz.z1 as f32 - 0.5);
                                }
                            }
                        }
                        goal = Some((e.gx, e.gz, 0.6));
                    }
                }
                EK::Dog => {
                    let mut target: Option<(usize, f32)> = None;
                    if e.hp > 0.0 {
                        for (j, m) in self.ents.iter().enumerate() {
                            if m.k.monster() && !m.dead {
                                let d2 = (m.b.x - e.b.x) * (m.b.x - e.b.x) + (m.b.z - e.b.z) * (m.b.z - e.b.z);
                                if d2 < 400.0 && target.map_or(true, |t| d2 < t.1) {
                                    target = Some((j, d2));
                                }
                            }
                        }
                    }
                    if let Some((j, d2)) = target {
                        let m = &self.ents[j];
                        if d2 < 1.6 * 1.6 {
                            if e.cool <= 0.0 {
                                e.cool = 0.8;
                                events.push((2, j, 9.0));
                            }
                        } else {
                            goal = Some((m.b.x, m.b.z, 1.0));
                        }
                    } else if e.hp > 0.0 {
                        let (dx, dz) = (self.p.x - e.b.x, self.p.z - e.b.z);
                        let d2 = dx * dx + dz * dz;
                        if d2 > 900.0 {
                            e.b.x = self.p.x - cosf(self.yaw) * 1.5;
                            e.b.z = self.p.z - sinf(self.yaw) * 1.5;
                            e.b.y = self.p.y;
                        } else if d2 > 9.0 {
                            goal = Some((self.p.x, self.p.z, if d2 > 36.0 { 1.0 } else { 0.5 }));
                        }
                    }
                }
                EK::Skin if e.disg => {
                    // a sheep, nearly: walks with the flock, into the barn
                    // at dusk; shows itself when Alex comes close
                    let (dpx, dpz) = (self.p.x - e.b.x, self.p.z - e.b.z);
                    if dpx * dpx + dpz * dpz < 2.0 * 2.0 && self.st == St::Play {
                        events.push((7, i, 0.0));
                    }
                    if night && !Self::in_barn(e.b.x, e.b.z) {
                        if let Some((gx, gz)) = self.follow(&self.flow_home, e.b.x, e.b.z) {
                            goal = Some((gx, gz, 0.28));
                        }
                    }
                    if goal.is_none() {
                        e.gt -= dt;
                        if e.gt <= 0.0 {
                            e.gt = 3.0 + self.rnd() * 5.0;
                            e.gx = e.b.x + (self.rnd() - 0.5) * 6.0;
                            e.gz = e.b.z + (self.rnd() - 0.5) * 6.0;
                            if Self::in_barn(e.b.x, e.b.z) {
                                let bz = &ZONES[BARN];
                                e.gx = e.gx.clamp(bz.x0 as f32 + 1.5, bz.x1 as f32 - 0.5);
                                e.gz = e.gz.clamp(bz.z0 as f32 + 1.5, bz.z1 as f32 - 0.5);
                            }
                        }
                        goal = Some((e.gx, e.gz, 0.15));
                    }
                }
                EK::Zombie | EK::Skin | EK::Boss => {
                    // caught in a trap
                    if e.trap > 0.0 {
                        e.trap -= dt;
                        let mut b = e.b;
                        self.phys(&mut b, hw, h, 0.0, 0.0, 0.0, dt);
                        e.b = b;
                        self.ents[i] = e;
                        continue;
                    }
                    let (tx, ty, tz) = (floorf(e.b.x) as i32, floorf(e.b.y + 0.05) as i32, floorf(e.b.z) as i32);
                    if self.w.get(tx, ty, tz) == TRAP && e.hurt < 50.0 {
                        e.trap = if e.k == EK::Boss { 1.5 } else { 4.0 };
                        events.push((8, idx(tx, ty, tz), 0.0));
                        events.push((9, i, if e.k == EK::Boss { 60.0 } else { 35.0 }));
                        self.ents[i] = e;
                        continue;
                    }
                    if e.hurt > 50.0 {
                        // burning in the sunrise
                        e.hp -= dt * 25.0;
                        if self.rnd() < dt * 20.0 {
                            let (x, y, z) = (e.b.x, e.b.y + 1.0, e.b.z);
                            self.part(x, y, z, 0xffa030, 1.5, 0.1);
                        }
                        if e.hp <= 0.0 {
                            e.dead = true;
                        }
                        self.ents[i] = e;
                        continue;
                    }
                    let (dpx, dpz) = (self.p.x - e.b.x, self.p.z - e.b.z);
                    let dp2 = dpx * dpx + dpz * dpz;
                    let chase = if e.k == EK::Skin { 16.0 } else { 11.0 };
                    let player_ok = self.st == St::Play && fabsf(self.p.y - e.b.y) < 3.0;
                    // the nearest prey: an animal, the dog or Alex
                    let mut prey: Option<(f32, f32, f32, usize)> = None;
                    for (j, a) in self.ents.iter().enumerate() {
                        if (a.k.animal() || (a.k == EK::Dog && a.hp > 0.0)) && !a.dead {
                            let d2 = (a.b.x - e.b.x) * (a.b.x - e.b.x) + (a.b.z - e.b.z) * (a.b.z - e.b.z);
                            if prey.map_or(true, |p| d2 < p.2) {
                                prey = Some((a.b.x, a.b.z, d2, j));
                            }
                        }
                    }
                    let reach = if e.k == EK::Boss { 2.1 } else { 1.5 };
                    // damage to Alex, to an animal; time between blows
                    let (hit_p, hit_a, cd_p, cd_a) = match e.k {
                        EK::Skin => (14.0, 16.0, 0.9, 1.0),
                        EK::Boss => (22.0, 30.0, 1.3, 1.3),
                        _ => (9.0, 9.0, 1.2, 1.4),
                    };
                    if player_ok && dp2 < reach * reach && fabsf(self.p.y - e.b.y) < 1.6 {
                        if e.cool <= 0.0 {
                            e.cool = cd_p;
                            events.push((3, i, hit_p));
                        }
                    } else if let Some((_, _, d2, j)) = prey.filter(|p| p.2 < reach * reach) {
                        if e.cool <= 0.0 {
                            e.cool = cd_a;
                            events.push((4, j, hit_a));
                        }
                        let _ = d2;
                    } else if player_ok && dp2 < chase * chase {
                        goal = Some((self.p.x, self.p.z, 1.0));
                    } else {
                        let f = if e.k == EK::Skin { &self.flow_s } else { &self.flow_z };
                        if let Some((gx, gz)) = self.follow(f, e.b.x, e.b.z) {
                            goal = Some((gx, gz, 1.0));
                        } else if let Some((px, pz, _, _)) = prey {
                            goal = Some((px, pz, 1.0));
                        } else {
                            goal = Some((self.p.x, self.p.z, 1.0));
                        }
                    }
                    if e.stuck > 2.5 {
                        // wander a bit to get loose
                        if e.stuck > 4.0 {
                            e.stuck = 0.0;
                        }
                        goal = Some((e.b.x + cosf(e.t * 0.7) * 3.0, e.b.z + sinf(e.t * 0.7) * 3.0, 0.8));
                    }
                    self.sound_t -= dt * 0.05;
                }
            }
            // move toward the goal
            let mut moved = false;
            let mut blocked = false;
            let mut dir = (0.0f32, 0.0f32);
            let downed = e.k == EK::Dog && e.hp <= 0.0;
            if let (Some((gx, gz, f)), false) = (goal, downed) {
                let (dx, dz) = (gx - e.b.x, gz - e.b.z);
                let d = sqrtf(dx * dx + dz * dz);
                if d > 0.3 {
                    let sp = e.k.speed() * f * dt;
                    dir = (dx / d, dz / d);
                    let ta = atan2f(dz, dx);
                    let mut da = ta - e.a;
                    while da > core::f32::consts::PI {
                        da -= core::f32::consts::TAU;
                    }
                    while da < -core::f32::consts::PI {
                        da += core::f32::consts::TAU;
                    }
                    e.a += da * (dt * 8.0).min(1.0);
                    let mut b = e.b;
                    let x0 = (b.x, b.z);
                    let step = if e.k == EK::Skin { 1.0 } else { 1.0 };
                    blocked = self.phys(&mut b, hw, h, dir.0 * sp.min(d) + kx, dir.1 * sp.min(d) + kz, step, dt);
                    moved = (b.x - x0.0).abs() + (b.z - x0.1).abs() > sp * 0.3;
                    e.b = b;
                    e.walk += dt * e.k.speed() * f * 4.0;
                }
            }
            if !moved {
                let mut b = e.b;
                self.phys(&mut b, hw, h, kx, kz, 0.0, dt);
                e.b = b;
            }
            if e.k.monster() && !e.disg {
                if blocked {
                    e.stuck += dt;
                    if e.k == EK::Skin && e.b.ground {
                        e.b.vy = 9.4;
                        e.b.ground = false;
                    }
                    // hit what is in the way
                    if e.cool <= 0.0 && (e.k != EK::Skin || !e.b.ground) {
                        let ahead = if e.k == EK::Boss { 1.1 } else { 0.8 };
                        let (fx, fz) = (floorf(e.b.x + dir.0 * ahead) as i32, floorf(e.b.z + dir.1 * ahead) as i32);
                        let fy = floorf(e.b.y + 0.1) as i32;
                        e.cool = 1.0;
                        let d = match e.k {
                            EK::Skin => 8.0,
                            EK::Boss => 30.0,
                            _ => 6.0,
                        };
                        events.push((5, idx(fx.clamp(0, WX - 1), fy.clamp(0, WY - 1), fz.clamp(0, WZ - 1)), d));
                    }
                } else if moved {
                    e.stuck = (e.stuck - dt * 2.0).max(0.0);
                }
                if self.rnd() < dt * 0.08 {
                    let d2 = (self.p.x - e.b.x) * (self.p.x - e.b.x) + (self.p.z - e.b.z) * (self.p.z - e.b.z);
                    if d2 < 400.0 {
                        events.push((6, i, 0.0));
                    }
                }
            }
            self.ents[i] = e;
        }
        for (k, i, v) in events {
            match k {
                1 => {
                    let name = self.ents[i].k.name();
                    self.say(&format!("{} suri nälga või janusse!", name));
                }
                2 => {
                    self.hurt_monster(i, v, [0.0, 0.0, 0.0]);
                    self.sfx(sound::BARK);
                }
                3 => self.damage(v),
                4 => {
                    let a = &mut self.ents[i];
                    a.hp -= v;
                    a.hurt = 0.3;
                    let (x, y, z, k) = (a.b.x, a.b.y + 0.6, a.b.z, a.k);
                    let dead = a.hp <= 0.0;
                    for _ in 0..4 {
                        self.part(x, y, z, 0xa02020, 2.0, 0.08);
                    }
                    if k == EK::Dog {
                        if dead {
                            self.ents[i].hp = 0.0;
                            self.say("Muri sai haavata! Ta toibub hommikuks.");
                        }
                    } else if dead {
                        self.ents[i].dead = true;
                        self.say(&format!("Koletis murdis looma: {}!", k.name()));
                        self.sfx(sound::DIE);
                    } else {
                        self.sfx(Self::voice(k));
                    }
                }
                5 => {
                    let (x, y, z) = (i as i32 % WX, i as i32 / (WX * WZ), (i as i32 / WX) % WZ);
                    if !self.monster_hits_block(x, y, z, v) {
                        let _ = self.monster_hits_block(x, y + 1, z, v);
                    }
                }
                6 => {
                    let k = self.ents[i].k;
                    if !self.ents[i].disg {
                        self.sfx(match k {
                            EK::Skin => sound::SCREECH,
                            EK::Boss => sound::ROAR,
                            _ => sound::GROAN,
                        });
                    }
                }
                7 => self.reveal(i),
                8 => {
                    let (x, y, z) = (i as i32 % WX, i as i32 / (WX * WZ), (i as i32 / WX) % WZ);
                    self.w.set(x, y, z, AIR);
                    self.topc_dirty = true;
                    self.sfx(sound::SNAP);
                }
                9 => {
                    if !self.ents[i].dead {
                        self.hurt_monster(i, v, [0.0, 0.0, 0.0]);
                    }
                }
                _ => {}
            }
        }
        let had_animals = self.ents.iter().any(|e| e.k.animal());
        self.ents.retain(|e| !e.dead);
        if had_animals && !self.ents.iter().any(|e| e.k.animal()) && self.money < 15 {
            self.st = St::Lost;
        }
    }

    fn do_save(&mut self) {
        match save::write(&save::save(self)) {
            Ok(()) => {
                self.save_info = Some(self.day);
                self.say(&format!("Mäng salvestatud (päev {}).", self.day));
            }
            Err(e) => self.say(&format!("Salvestamine ei õnnestunud: {}", e)),
        }
    }

    fn start(&mut self, load: bool) {
        if load {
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
}

impl Surface for Farm {
    fn title(&self) -> String {
        "Alexi talu".into()
    }

    fn animating(&self) -> bool {
        self.focus && matches!(self.st, St::Title | St::Play | St::Shop | St::Intro)
    }

    fn grabs_pointer(&self) -> bool {
        self.focus && self.st == St::Play && crate::hw::mouse::present() && Self::mouse_turn().is_some()
    }

    fn pointer_motion(&mut self, dx: i32, dy: i32, wheel: i32, buttons: u8) {
        if let Some(k) = Self::mouse_turn() {
            self.yaw += dx as f32 * k;
            self.pitch = (self.pitch - dy as f32 * k).clamp(-1.45, 1.45);
        }
        self.mouse_l = buttons & 1 != 0;
        if buttons & 1 != 0 && self.mouse_prev & 1 == 0 && self.st == St::Play {
            self.use_item(true);
        }
        if buttons & 2 != 0 && self.mouse_prev & 2 == 0 && self.st == St::Play {
            self.interact(false);
        }
        self.mouse_prev = buttons;
        if wheel != 0 {
            self.slot = (self.slot as i32 + if wheel > 0 { -1 } else { 1 }).rem_euclid(NSLOT as i32) as usize;
        }
    }

    fn set_focus(&mut self, front: bool) {
        if !front && self.st == St::Play {
            self.st = St::Paused;
        }
        if front && !self.focus {
            self.last = 0;
        }
        self.focus = front;
        if !front {
            self.mouse_l = false;
        }
    }

    fn render(&mut self, cv: &mut Canvas) {
        cv.reset_clip();
        let now = crate::time::uptime_ms();
        if self.st != St::Play {
            self.mouse_l = false;
            self.mouse_prev = 0;
        }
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
                (Key::Enter, _) | (_, ' ') | (_, 'n') => self.start(false),
                (_, 'j') if self.save_info.is_some() => self.start(true),
                _ => {}
            },
            St::Intro => {
                if matches!(ev.key, Key::Enter) || ch == ' ' {
                    self.st = St::Play;
                    self.last = 0;
                    self.say("Tere, Alex! Loomad on janused: too kaevust vett (E kaevu juures).");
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
                    (Key::Esc, _) | (_, 'p') => self.st = St::Paused,
                    (Key::Tab, _) | (_, 'm') => self.automap = !self.automap,
                    // test keys ('set farm_test=on'): F8 on to the evening,
                    // the night or the morning; F9 a zombie (Shift: a
                    // skinwalker) in front of Alex, F10 the shop (Shift:
                    // the smith), F11 the giant (Shift: a skinwalker in a
                    // sheep skin), F12 the next task
                    (Key::F(8), _) if Self::test_keys() => {
                        self.tod = if self.tod < DUSK - 0.01 { DUSK - 0.005 } else if self.tod < NIGHT { NIGHT - 0.002 } else { DAWN - 0.002 };
                    }
                    (Key::F(10), _) if Self::test_keys() => self.open_shop(ev.shift as usize),
                    // F7: to the middle of the next place;
                    // Shift+F7: the next day
                    (Key::F(7), _) if Self::test_keys() && ev.shift => self.day += 1,
                    (Key::F(7), _) if Self::test_keys() => {
                        self.tp = self.tp.wrapping_add(1) % ZONES.len();
                        let k = self.tp;
                        let z = &ZONES[k];
                        self.p = Body { x: (z.x0 + z.x1) as f32 * 0.5 + 0.5, y: G as f32, z: (z.z0 + z.z1) as f32 * 0.5 + 0.5, vy: 0.0, ground: true };
                        self.yaw = -core::f32::consts::FRAC_PI_2;
                        self.pitch = 0.1;
                    }
                    (Key::F(9) | Key::F(11), _) if Self::test_keys() => {
                        let k = match (ev.key, ev.shift) {
                            (Key::F(9), false) => EK::Zombie,
                            (Key::F(11), false) => EK::Boss,
                            _ => EK::Skin,
                        };
                        let (x, z) = (self.p.x + cosf(self.yaw) * 6.0, self.p.z + sinf(self.yaw) * 6.0);
                        let mut e = Ent::new(k, x, self.p.y + 0.5, z);
                        e.a = self.yaw + core::f32::consts::PI;
                        e.disg = ev.key == Key::F(11) && ev.shift;
                        self.ents.push(e);
                    }
                    (Key::F(12), _) if Self::test_keys() && self.task < tasks::TASKS.len() => {
                        self.task_n = 1000;
                        let k = tasks::TASKS[self.task].kind;
                        self.task_event(k, 0);
                    }
                    (Key::Enter, _) | (_, 'e') => self.interact(false),
                    (_, 'f') => {
                        if !keyboard::held(U_F) {
                            self.pulse[A_USE] = now;
                        }
                        self.use_item(true);
                    }
                    (_, 'q') => {
                        if self.slot == S_GUN {
                            for k in 1..=3 {
                                let g = (self.gun + k) % 3;
                                if self.guns[g] {
                                    self.gun = g;
                                    break;
                                }
                            }
                        } else {
                            self.slot = S_BUILD;
                            self.next_block();
                        }
                    }
                    (_, c @ '1'..='8') => {
                        let s = c as usize - '1' as usize;
                        if s == self.slot && s == S_BUILD {
                            self.next_block();
                        } else if s == self.slot && s == S_GUN {
                            for k in 1..=3 {
                                let g = (self.gun + k) % 3;
                                if self.guns[g] {
                                    self.gun = g;
                                    break;
                                }
                            }
                        }
                        self.slot = s;
                    }
                    _ => {}
                }
            }
            St::Paused => match (ev.key, ch) {
                (Key::Esc, _) | (_, 'p') | (Key::Enter, _) => {
                    self.st = St::Play;
                    self.last = 0;
                }
                (_, 'q') => {
                    if !self.night() {
                        self.do_save();
                    }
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
                    (Key::Up, _) => self.shop_sel = (self.shop_sel + n) % (n + 1),
                    (Key::Down, _) => self.shop_sel = (self.shop_sel + 1) % (n + 1),
                    (Key::Left, _) | (Key::Right, _) => {
                        let half = n.div_ceil(2);
                        if self.shop_sel < n {
                            self.shop_sel = if self.shop_sel < half { (self.shop_sel + half).min(n - 1) } else { self.shop_sel - half };
                        }
                    }
                    (Key::Enter, _) | (_, ' ') => {
                        if self.shop_sel >= n {
                            if self.shop == 0 {
                                self.sell_all();
                            }
                        } else {
                            self.buy(self.shop_sel);
                        }
                    }
                    (_, 'm') if self.shop == 0 => self.sell_all(),
                    _ => {}
                }
            }
            St::Dead => {
                if matches!(ev.key, Key::Enter) || ch == ' ' {
                    self.respawn();
                }
            }
            St::Won => {
                if matches!(ev.key, Key::Enter) || ch == ' ' || ev.key == Key::Esc {
                    self.st = St::Play;
                    self.last = 0;
                }
            }
            St::Lost => {
                if matches!(ev.key, Key::Enter) || ch == ' ' {
                    self.new_game();
                    self.st = St::Intro;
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
                    self.use_item(true);
                } else {
                    self.interact(false);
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
                        if self.shop == 0 {
                            self.sell_all();
                        }
                    } else if k == n + 1 {
                        self.st = St::Play;
                        self.last = 0;
                    } else {
                        self.buy(k);
                    }
                }
            }
            St::Title => self.start(false),
            St::Intro | St::Won => {
                self.st = St::Play;
                self.last = 0;
            }
            _ => {}
        }
        None
    }

    fn release(&mut self, _x: i32, _y: i32) -> Option<Outcome> {
        self.mouse_l = false;
        None
    }
}

/// Mix a colour toward black (f of 256).
fn shade(c: u32, f: u32) -> u32 {
    let r = (((c >> 16) & 255) * f >> 8).min(255);
    let g = (((c >> 8) & 255) * f >> 8).min(255);
    let b = ((c & 255) * f >> 8).min(255);
    (r << 16) | (g << 8) | b
}
