//! Core Breach: a first-person shooter in the style of the early 1990s
//! classics: raycast walls, billboard sprites, sliding doors, keycards.
//! The research base's security robots have turned on their makers; fight
//! through three levels to the core. Everything is drawn by code (walls,
//! robots, weapons) and every sound is synthesized: no files.
//!
//! Controls: the mouse turns (the game holds it while you play; Esc
//! pauses and lets it go), W/S or Up/Down move, A/D strafe, Left/Right
//! turn too, Shift runs, the left button, Ctrl or F fires, the right
//! button, Space or E opens doors and presses the exit switch, 1-4 or the
//! wheel pick a weapon, Tab shows the map. `set game_mouse=1..10` sets how
//! fast the mouse turns (5), `off` turns mouse look off.

use crate::gfx::{mix, Canvas, Size};
use crate::hw::keyboard::{self, Key, KeyEvent};
use crate::ui::shell::Outcome;
use crate::ui::Surface;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use libm::{cosf, expf, fabsf, floorf, powf, sinf, sqrtf};

const T: usize = 64; // texture size
const HUD_H: i32 = 64;
const PLANE: f32 = 0.66; // camera plane: about 66 degrees of view

// map cells
const DOOR: u8 = 5;
const RED_DOOR: u8 = 6;
const BLUE_DOOR: u8 = 7;
const EXIT: u8 = 8;

// textures
const TX_DOOR: usize = 4;
const TX_FLOOR: usize = 8;
const TX_CEIL: usize = 9;
const TX_JAMB: usize = 10;

// sprites
const S_GRUNT: usize = 0; // walk, walk, shoot, pain, dead
const S_DRONE: usize = 5;
const S_BRUTE: usize = 10;
const S_HEALTH: usize = 15;
const S_MEDKIT: usize = 16;
const S_BULLETS: usize = 17;
const S_SHELLS: usize = 18;
const S_CELLS: usize = 19;
const S_ARMOR: usize = 20;
const S_KEYR: usize = 21;
const S_KEYB: usize = 22;
const S_GUN2: usize = 23;
const S_GUN3: usize = 24;
const S_LAMP: usize = 25;
const S_BARREL: usize = 26;
const S_PLASMA: usize = 27;
const S_FIREBALL: usize = 28;
const S_BOOM: usize = 29; // 2 frames
const S_PUFF: usize = 31;
const S_SPARK: usize = 32;

// sounds
const SND_BLASTER: usize = 0;
const SND_SCATTER: usize = 1;
const SND_PLASMA: usize = 2;
const SND_SWING: usize = 3;
const SND_ENEMY_SHOT: usize = 4;
const SND_FIREBALL: usize = 5;
const SND_HURT: usize = 6;
const SND_ENEMY_DIE: usize = 7;
const SND_PICKUP: usize = 8;
const SND_DOOR: usize = 9;
const SND_BOOM: usize = 10;
const SND_EXIT: usize = 11;
const SND_NO: usize = 12;
const SND_DIE: usize = 13;

// HID usages of the keys the game reads while held
const U_W: u8 = 0x1a;
const U_A: u8 = 0x04;
const U_S: u8 = 0x16;
const U_D: u8 = 0x07;
const U_F: u8 = 0x09;
const U_RIGHT: u8 = 0x4f;
const U_LEFT: u8 = 0x50;
const U_DOWN: u8 = 0x51;
const U_UP: u8 = 0x52;
const U_COMMA: u8 = 0x36;
const U_DOT: u8 = 0x37;

// actions (key events from remote tools have no "held": a short pulse)
const A_FWD: usize = 0;
const A_BACK: usize = 1;
const A_SL: usize = 2;
const A_SR: usize = 3;
const A_TL: usize = 4;
const A_TR: usize = 5;
const A_FIRE: usize = 6;

struct Level {
    name: &'static str,
    rows: &'static [&'static str],
}

// # tech wall  % concrete  $ metal  & server racks  D door  R red door
// B blue door  X exit switch  P start  g grunt  d drone  b brute
// h stim  H medkit  a clip  s shells  c cells  A armor  r/u red/blue key
// 2 scattergun  3 plasma rifle  l lamp  o barrel
const LEVELS: [Level; 3] = [
    Level {
        name: "Intake",
        rows: &[
            "################################",
            "#......#..........#............#",
            "#..P...#..g.......#....a...g...#",
            "#......D..........D............#",
            "#..l...#..........#............#",
            "#......##D#########......l.....#",
            "###D####....#.....#............#",
            "#......#....#..o..#####D########",
            "#..a...#.g..#.....#............#",
            "#......#....D..h..#..g.........#",
            "#..h...#....#.....D.......s....#",
            "#......#....#######............#",
            "####D###....#.....#####R########",
            "#......#....D..r..#$$$$.$$$$$$$#",
            "#..g...#....#..g..#$.........o$#",
            "#......#....#.....#$..g.......$#",
            "#..s...D....#.....#$....A.....$#",
            "#......#....#.....#$..........$#",
            "#......#....#.....#$$$$$X$$$$$$#",
            "################################",
        ],
    },
    Level {
        name: "Server Halls",
        rows: &[
            "################################",
            "#P...#&&&&&&&&&&&&&&&&&&&&&&&&&#",
            "#....#&..d.....&.....d........&#",
            "#.2..D.........&&&............&#",
            "#....#&..&&&...&.&&&...&&&....&#",
            "#....#&..&&&.....&&&...&&&..c.&#",
            "##D###&...........d...........&#",
            "#....#&&&&&&&&&&&D&&&&&&&&&&&&&#",
            "#.s..#.........#.....#.........#",
            "#....#..g...o..#..h..#...d.....#",
            "#....D.........D.....D.........#",
            "#.a..#.........#.....#.....g...#",
            "#....#....A....#.....#.........#",
            "###D########B###################",
            "#.........#.....#..............#",
            "#..g..u...#..b..#....&&..&&....#",
            "#.........#.....D....&&..&&..s.#",
            "#...h.....#.....#..d...........#",
            "#.........#.....#....&&..&&....X",
            "#...o.....#..H..#..g.&&..&&....#",
            "################################",
        ],
    },
    Level {
        name: "The Core",
        rows: &[
            "################################",
            "#.....#...l......l......l......#",
            "#.P...#..g.......d......g......#",
            "#.....D........................#",
            "#.....#....o.......a.......o...#",
            "#..h..#...d.........H..........#",
            "###D###########B##########R#####",
            "#.........#..........#.........#",
            "#..d....3.#.o......o.#..g....g.#",
            "#.........#..##..##..#.........#",
            "#.%%%.%%%.#..##..##..#.&&&.&&&.#",
            "#.%.....%.#....b.....#.&.....&.#",
            "#.%..d..%.#..........#.&..b..&.#",
            "#.%.....%.#..##..##..#.&.....&.#",
            "#.%%%.%%%.#..##..##..#.&&&.&&&.#",
            "#.........#o........o#.........#",
            "#...h.....#....b.....#...s.....#",
            "#.d.....d.#..........#.g.....g.#",
            "#.........#..##..##..#.........#",
            "#..c...c..#..##..##..#..A......#",
            "#.........#..........#.........#",
            "#...r.....#....H.....#....u....#",
            "#.........#..........#.......c.#",
            "###############X################",
        ],
    },
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Grunt,
    Drone,
    Brute,
    Health,
    Medkit,
    Bullets,
    Shells,
    Cells,
    Armor,
    KeyRed,
    KeyBlue,
    Gun2,
    Gun3,
    Lamp,
    Barrel,
}

impl Kind {
    fn enemy(self) -> bool {
        matches!(self, Kind::Grunt | Kind::Drone | Kind::Brute)
    }
    fn item(self) -> bool {
        !self.enemy() && !matches!(self, Kind::Lamp | Kind::Barrel)
    }
    /// base sprite, height in world units, radius
    fn spec(self) -> (usize, f32, f32) {
        match self {
            Kind::Grunt => (S_GRUNT, 1.0, 0.3),
            Kind::Drone => (S_DRONE, 0.7, 0.3),
            Kind::Brute => (S_BRUTE, 1.3, 0.45),
            Kind::Health => (S_HEALTH, 0.4, 0.0),
            Kind::Medkit => (S_MEDKIT, 0.45, 0.0),
            Kind::Bullets => (S_BULLETS, 0.4, 0.0),
            Kind::Shells => (S_SHELLS, 0.4, 0.0),
            Kind::Cells => (S_CELLS, 0.4, 0.0),
            Kind::Armor => (S_ARMOR, 0.5, 0.0),
            Kind::KeyRed => (S_KEYR, 0.4, 0.0),
            Kind::KeyBlue => (S_KEYB, 0.4, 0.0),
            Kind::Gun2 => (S_GUN2, 0.45, 0.0),
            Kind::Gun3 => (S_GUN3, 0.45, 0.0),
            Kind::Lamp => (S_LAMP, 1.15, 0.25),
            Kind::Barrel => (S_BARREL, 0.75, 0.3),
        }
    }
    fn hp(self) -> i32 {
        match self {
            Kind::Grunt => 30,
            Kind::Drone => 50,
            Kind::Brute => 160,
            Kind::Barrel => 15,
            _ => 1,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Idle,
    Chase,
    Attack,
    Pain,
    Dying,
    Dead,
}

struct Ent {
    kind: Kind,
    x: f32,
    y: f32,
    hp: i32,
    mode: Mode,
    t: f32,
    cd: f32,
    anim: f32,
    fired: bool,
    gone: bool,
    // sidestep when the way is blocked
    dodge: f32,
    dodge_a: f32,
}

struct Proj {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    dmg: i32,
    mine: bool,
    life: f32,
}

struct Fx {
    x: f32,
    y: f32,
    z: f32,
    t: f32,
    kind: usize,
}

struct Door {
    x: i32,
    y: i32,
    horiz: bool,
    open: f32,
    state: u8, // 0 shut, 1 opening, 2 open, 3 closing
    t: f32,
}

#[derive(Clone)]
struct Player {
    x: f32,
    y: f32,
    a: f32,
    hp: i32,
    armor: i32,
    ammo: [i32; 4],
    has: [bool; 4],
    weapon: usize,
    keys: [bool; 2],
    cool: f32,
    fire_t: f32,
    bob: f32,
}

impl Player {
    fn new() -> Player {
        Player { x: 1.5, y: 1.5, a: 0.0, hp: 100, armor: 0, ammo: [0, 50, 0, 0], has: [true, true, false, false], weapon: 1, keys: [false; 2], cool: 0.0, fire_t: 9.0, bob: 0.0 }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum St {
    Title,
    Play,
    Paused,
    Dead,
    Done,
    Won,
}

const WEAPONS: [&str; 4] = ["Wrench", "Blaster", "Scattergun", "Plasma rifle"];
const MAX_AMMO: [i32; 4] = [0, 200, 50, 300];

pub struct Breach {
    st: St,
    lvl: usize,
    mw: i32,
    mh: i32,
    map: Vec<u8>,
    seen: Vec<bool>,
    doors: Vec<Door>,
    door_at: Vec<i16>,
    p: Player,
    start: Player,
    ents: Vec<Ent>,
    projs: Vec<Proj>,
    fx: Vec<Fx>,
    tex: Vec<Vec<u32>>,
    spr: Vec<Img>,
    wpn: Vec<Img>,
    snd: Vec<Vec<(i16, i16)>>,
    buf: Vec<u32>,
    zbuf: Vec<f32>,
    vw: i32,
    vh: i32,
    last: u64,
    focus: bool,
    mouse_fire: bool,
    mouse_prev: u8,
    pulse: [u64; 7],
    rng: u32,
    msg: String,
    msg_t: f32,
    hurt: f32,
    glow: f32,
    flash: f32,
    kills: u32,
    kills_total: u32,
    items: u32,
    items_total: u32,
    time: f32,
    automap: bool,
    clock: f32,
}

impl Breach {
    pub fn new() -> Breach {
        let mut g = Breach {
            st: St::Title,
            lvl: 0,
            mw: 1,
            mh: 1,
            map: Vec::new(),
            seen: Vec::new(),
            doors: Vec::new(),
            door_at: Vec::new(),
            p: Player::new(),
            start: Player::new(),
            ents: Vec::new(),
            projs: Vec::new(),
            fx: Vec::new(),
            tex: make_textures(),
            spr: make_sprites(),
            wpn: make_weapons(),
            snd: make_sounds(),
            buf: Vec::new(),
            zbuf: Vec::new(),
            vw: 0,
            vh: 0,
            last: 0,
            focus: false,
            mouse_fire: false,
            mouse_prev: 0,
            pulse: [0; 7],
            rng: (crate::arch::rdtsc() as u32) | 1,
            msg: String::new(),
            msg_t: 0.0,
            hurt: 0.0,
            glow: 0.0,
            flash: 0.0,
            kills: 0,
            kills_total: 0,
            items: 0,
            items_total: 0,
            time: 0.0,
            automap: false,
            clock: 0.0,
        };
        g.load(0);
        g
    }

    fn rnd(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    fn range(&mut self, a: i32, b: i32) -> i32 {
        a + (self.rnd() * (b - a + 1) as f32) as i32
    }

    /// Mouse look: radians per mouse count (None: off).
    fn mouse_turn() -> Option<f32> {
        match crate::sys::config::get("game_mouse").as_deref() {
            Some("off") => None,
            Some(v) => Some(0.0006 * v.parse::<f32>().unwrap_or(5.0).clamp(1.0, 10.0)),
            None => Some(0.003),
        }
    }

    fn cycle_weapon(&mut self, dir: i32) {
        let mut w = self.p.weapon as i32;
        for _ in 0..4 {
            w = (w + dir).rem_euclid(4);
            if self.p.has[w as usize] && (w == 0 || self.p.ammo[w as usize] > 0) {
                self.p.weapon = w as usize;
                return;
            }
        }
    }

    fn sfx(&self, i: usize) {
        if crate::drivers::hda::present() {
            crate::drivers::hda::stop();
            let _ = crate::drivers::hda::play(self.snd[i].iter().copied());
        }
    }

    fn say(&mut self, m: &str) {
        self.msg = String::from(m);
        self.msg_t = 2.5;
    }

    // ------------------------------------------------------------ level

    fn load(&mut self, n: usize) {
        let lv = &LEVELS[n];
        self.lvl = n;
        self.mh = lv.rows.len() as i32;
        self.mw = lv.rows.iter().map(|r| r.len()).max().unwrap_or(1) as i32;
        let (mw, mh) = (self.mw, self.mh);
        self.map = vec![1; (mw * mh) as usize];
        self.seen = vec![false; (mw * mh) as usize];
        self.door_at = vec![-1; (mw * mh) as usize];
        self.doors.clear();
        self.ents.clear();
        self.projs.clear();
        self.fx.clear();
        let mut start = (1.5f32, 1.5f32);
        for (y, row) in lv.rows.iter().enumerate() {
            for (x, ch) in row.bytes().enumerate() {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let cell = match ch {
                    b'#' => 1,
                    b'%' => 2,
                    b'$' => 3,
                    b'&' => 4,
                    b'D' => DOOR,
                    b'R' => RED_DOOR,
                    b'B' => BLUE_DOOR,
                    b'X' => EXIT,
                    _ => 0,
                };
                self.map[y * mw as usize + x] = cell;
                let kind = match ch {
                    b'P' => {
                        start = (fx, fy);
                        None
                    }
                    b'g' => Some(Kind::Grunt),
                    b'd' => Some(Kind::Drone),
                    b'b' => Some(Kind::Brute),
                    b'h' => Some(Kind::Health),
                    b'H' => Some(Kind::Medkit),
                    b'a' => Some(Kind::Bullets),
                    b's' => Some(Kind::Shells),
                    b'c' => Some(Kind::Cells),
                    b'A' => Some(Kind::Armor),
                    b'r' => Some(Kind::KeyRed),
                    b'u' => Some(Kind::KeyBlue),
                    b'2' => Some(Kind::Gun2),
                    b'3' => Some(Kind::Gun3),
                    b'l' => Some(Kind::Lamp),
                    b'o' => Some(Kind::Barrel),
                    _ => None,
                };
                if let Some(k) = kind {
                    self.spawn(k, fx, fy);
                }
            }
        }
        // the border is always solid
        for x in 0..mw {
            for y in [0, mh - 1] {
                if self.map[(y * mw + x) as usize] == 0 {
                    self.map[(y * mw + x) as usize] = 1;
                }
            }
        }
        for y in 0..mh {
            for x in [0, mw - 1] {
                if self.map[(y * mw + x) as usize] == 0 {
                    self.map[(y * mw + x) as usize] = 1;
                }
            }
        }
        for y in 0..mh {
            for x in 0..mw {
                if matches!(self.cell(x, y), DOOR | RED_DOOR | BLUE_DOOR) {
                    let horiz = self.wall(x - 1, y) && self.wall(x + 1, y);
                    self.door_at[(y * mw + x) as usize] = self.doors.len() as i16;
                    self.doors.push(Door { x, y, horiz, open: 0.0, state: 0, t: 0.0 });
                }
            }
        }
        // face the longest free run from the start
        let mut best = (0, 0.0f32);
        for (k, a) in [0.0f32, 1.5708, 3.14159, 4.71239].iter().enumerate() {
            let mut n = 0;
            while n < 40 && !self.blocks(start.0 + cosf(*a) * n as f32 * 0.5, start.1 + sinf(*a) * n as f32 * 0.5, false) {
                n += 1;
            }
            if n > best.0 || k == 0 {
                best = (n, *a);
            }
        }
        self.p.x = start.0;
        self.p.y = start.1;
        self.p.a = best.1;
        self.p.keys = [false; 2];
        self.p.cool = 0.0;
        self.p.fire_t = 9.0;
        self.kills = 0;
        self.items = 0;
        self.kills_total = self.ents.iter().filter(|e| e.kind.enemy()).count() as u32;
        self.items_total = self.ents.iter().filter(|e| e.kind.item()).count() as u32;
        self.time = 0.0;
        self.hurt = 0.0;
        self.glow = 0.0;
        self.automap = false;
    }

    fn spawn(&mut self, kind: Kind, x: f32, y: f32) {
        let anim = self.rnd() * 4.0;
        self.ents.push(Ent { kind, x, y, hp: kind.hp(), mode: Mode::Idle, t: 0.0, cd: 1.0, anim, fired: false, gone: false, dodge: 0.0, dodge_a: 0.0 });
    }

    fn start_game(&mut self) {
        self.p = Player::new();
        self.load(0);
        self.start = self.p.clone();
        self.st = St::Play;
        let m = format!("Level 1: {}", LEVELS[0].name);
        self.say(&m);
    }

    fn next_level(&mut self) {
        if self.lvl + 1 >= LEVELS.len() {
            self.st = St::Won;
            return;
        }
        let n = self.lvl + 1;
        self.load(n);
        self.start = self.p.clone();
        self.st = St::Play;
        let m = format!("Level {}: {}", n + 1, LEVELS[n].name);
        self.say(&m);
    }

    fn restart_level(&mut self) {
        let keep = self.start.clone();
        self.p = keep.clone();
        self.load(self.lvl);
        // load() put the player at the start; keep the loadout of the start
        let (x, y, a) = (self.p.x, self.p.y, self.p.a);
        self.p = keep;
        self.p.x = x;
        self.p.y = y;
        self.p.a = a;
        self.st = St::Play;
        let m = format!("Level {}: {}", self.lvl + 1, LEVELS[self.lvl].name);
        self.say(&m);
    }

    // ------------------------------------------------------------ world

    fn cell(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.mw || y >= self.mh {
            1
        } else {
            self.map[(y * self.mw + x) as usize]
        }
    }

    fn wall(&self, x: i32, y: i32) -> bool {
        let c = self.cell(x, y);
        c != 0 && !matches!(c, DOOR | RED_DOOR | BLUE_DOOR)
    }

    fn door(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.mw || y >= self.mh {
            return None;
        }
        let i = self.door_at[(y * self.mw + x) as usize];
        if i < 0 {
            None
        } else {
            Some(i as usize)
        }
    }

    /// Solid at a point: walls, and doors not yet open (`sight`: a door
    /// half open lets shots and eyes through).
    fn blocks(&self, x: f32, y: f32, sight: bool) -> bool {
        let (cx, cy) = (floorf(x) as i32, floorf(y) as i32);
        match self.cell(cx, cy) {
            0 => false,
            DOOR | RED_DOOR | BLUE_DOOR => match self.door(cx, cy) {
                Some(i) => self.doors[i].open < if sight { 0.5 } else { 0.9 },
                None => true,
            },
            _ => true,
        }
    }

    fn free(&self, x: f32, y: f32, r: f32) -> bool {
        !(self.blocks(x - r, y - r, false) || self.blocks(x + r, y - r, false) || self.blocks(x - r, y + r, false) || self.blocks(x + r, y + r, false))
    }

    fn sight(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let d = sqrtf(dx * dx + dy * dy);
        let n = (d / 0.12) as i32 + 1;
        for i in 1..n {
            let t = i as f32 / n as f32;
            if self.blocks(x0 + dx * t, y0 + dy * t, true) {
                return false;
            }
        }
        true
    }

    /// Distance along a unit direction to the first solid point.
    fn wall_dist(&self, x: f32, y: f32, dx: f32, dy: f32, max: f32) -> f32 {
        let mut t = 0.0;
        while t < max {
            if self.blocks(x + dx * t, y + dy * t, true) {
                return t;
            }
            t += 0.04;
        }
        max
    }

    fn open_door(&mut self, i: usize) {
        let d = &mut self.doors[i];
        if d.state == 0 || d.state == 3 {
            d.state = 1;
            self.sfx(SND_DOOR);
        }
    }

    fn occupied(&self, x: i32, y: i32) -> bool {
        let inside = |px: f32, py: f32, r: f32| px + r > x as f32 && px - r < (x + 1) as f32 && py + r > y as f32 && py - r < (y + 1) as f32;
        inside(self.p.x, self.p.y, 0.25) || self.ents.iter().any(|e| !e.gone && e.kind.enemy() && !matches!(e.mode, Mode::Dying | Mode::Dead) && inside(e.x, e.y, 0.3))
    }

    // ------------------------------------------------------------ update

    fn held(&self, usages: &[u8], action: usize, now: u64) -> bool {
        usages.iter().any(|u| keyboard::held(*u)) || now < self.pulse[action] + 160
    }

    fn update(&mut self, dt: f32, now: u64) {
        self.clock += dt;
        self.msg_t -= dt;
        self.hurt = (self.hurt - dt * 1.5).max(0.0);
        self.glow = (self.glow - dt * 2.0).max(0.0);
        self.flash = (self.flash - dt).max(0.0);
        if self.st == St::Title {
            self.p.a += dt * 0.25;
            return;
        }
        if self.st != St::Play {
            return;
        }
        self.time += dt;
        let (ctrl, shift) = keyboard::mods();
        let fwd = self.held(&[U_W, U_UP], A_FWD, now) as i32 - self.held(&[U_S, U_DOWN], A_BACK, now) as i32;
        let strafe = self.held(&[U_D, U_DOT], A_SR, now) as i32 - self.held(&[U_A, U_COMMA], A_SL, now) as i32;
        let turn = self.held(&[U_RIGHT], A_TR, now) as i32 - self.held(&[U_LEFT], A_TL, now) as i32;
        let run = if shift { 1.6 } else { 1.0 };
        self.p.a += turn as f32 * dt * 2.4 * if shift { 1.3 } else { 1.0 };
        let (c, s) = (cosf(self.p.a), sinf(self.p.a));
        let mut mx = c * fwd as f32 - s * strafe as f32;
        let mut my = s * fwd as f32 + c * strafe as f32;
        let len = sqrtf(mx * mx + my * my);
        if len > 0.0 {
            let sp = 3.0 * run * dt / len;
            mx *= sp;
            my *= sp;
            self.move_player(mx, my);
            self.p.bob += dt * 9.0 * run;
        }
        // fire
        self.p.cool -= dt;
        self.p.fire_t += dt;
        if (ctrl || self.mouse_fire || self.held(&[U_F], A_FIRE, now)) && self.p.cool <= 0.0 {
            self.fire();
        }
        self.update_doors(dt);
        self.update_enemies(dt);
        self.update_projs(dt);
        for f in self.fx.iter_mut() {
            f.t += dt;
        }
        self.fx.retain(|f| f.t < if f.kind == S_BOOM { 0.5 } else { 0.25 });
        self.pickups();
    }

    fn move_player(&mut self, dx: f32, dy: f32) {
        let r = 0.26;
        let nx = self.p.x + dx;
        if self.free(nx, self.p.y, r) && !self.ent_blocks(nx, self.p.y, r, usize::MAX) {
            self.p.x = nx;
        }
        let ny = self.p.y + dy;
        if self.free(self.p.x, ny, r) && !self.ent_blocks(self.p.x, ny, r, usize::MAX) {
            self.p.y = ny;
        }
    }

    /// A solid thing (robot, lamp, barrel) other than `skip` is in the way.
    fn ent_blocks(&self, x: f32, y: f32, r: f32, skip: usize) -> bool {
        self.ents.iter().enumerate().any(|(i, e)| {
            if i == skip || e.gone {
                return false;
            }
            let solid = (e.kind.enemy() && !matches!(e.mode, Mode::Dying | Mode::Dead)) || matches!(e.kind, Kind::Lamp | Kind::Barrel);
            if !solid {
                return false;
            }
            let er = e.kind.spec().2;
            let (dx, dy) = (e.x - x, e.y - y);
            dx * dx + dy * dy < (r + er) * (r + er)
        })
    }

    fn update_doors(&mut self, dt: f32) {
        for i in 0..self.doors.len() {
            let (x, y) = (self.doors[i].x, self.doors[i].y);
            let occ = self.occupied(x, y);
            let d = &mut self.doors[i];
            match d.state {
                1 => {
                    d.open += dt * 1.6;
                    if d.open >= 1.0 {
                        d.open = 1.0;
                        d.state = 2;
                        d.t = 3.5;
                    }
                }
                2 => {
                    d.t -= dt;
                    if d.t <= 0.0 {
                        if occ {
                            d.t = 1.0;
                        } else {
                            d.state = 3;
                        }
                    }
                }
                3 => {
                    if occ {
                        d.state = 1;
                    } else {
                        d.open -= dt * 1.6;
                        if d.open <= 0.0 {
                            d.open = 0.0;
                            d.state = 0;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Space/E: open the door or press the switch in front.
    fn use_front(&mut self) {
        let (c, s) = (cosf(self.p.a), sinf(self.p.a));
        let mut t = 0.2;
        while t < 1.5 {
            let (x, y) = (floorf(self.p.x + c * t) as i32, floorf(self.p.y + s * t) as i32);
            match self.cell(x, y) {
                0 => {}
                EXIT => {
                    self.sfx(SND_EXIT);
                    self.st = St::Done;
                    return;
                }
                k @ (DOOR | RED_DOOR | BLUE_DOOR) => {
                    let Some(i) = self.door(x, y) else { return };
                    if self.doors[i].open >= 0.9 {
                        t += 0.1;
                        continue;
                    }
                    if k == RED_DOOR && !self.p.keys[0] {
                        self.say("You need the red keycard");
                        self.sfx(SND_NO);
                    } else if k == BLUE_DOOR && !self.p.keys[1] {
                        self.say("You need the blue keycard");
                        self.sfx(SND_NO);
                    } else {
                        self.open_door(i);
                    }
                    return;
                }
                _ => return,
            }
            t += 0.1;
        }
    }

    fn fire(&mut self) {
        let w = self.p.weapon;
        if w > 0 && self.p.ammo[w] <= 0 {
            self.best_weapon();
            return;
        }
        if w > 0 {
            self.p.ammo[w] -= 1;
        }
        self.p.fire_t = 0.0;
        match w {
            0 => {
                self.p.cool = 0.45;
                self.sfx(SND_SWING);
                let a = self.p.a;
                let d = self.range(10, 25);
                self.hitscan(a, 1.3, d);
            }
            1 => {
                self.p.cool = 0.33;
                self.flash = 0.06;
                self.sfx(SND_BLASTER);
                let a = self.p.a + (self.rnd() - 0.5) * 0.03;
                let d = self.range(8, 15);
                self.hitscan(a, 30.0, d);
                self.alert();
            }
            2 => {
                self.p.cool = 0.85;
                self.flash = 0.09;
                self.sfx(SND_SCATTER);
                for _ in 0..7 {
                    let a = self.p.a + (self.rnd() - 0.5) * 0.18;
                    let d = self.range(6, 13);
                    self.hitscan(a, 20.0, d);
                }
                self.alert();
            }
            _ => {
                self.p.cool = 0.11;
                self.flash = 0.04;
                self.sfx(SND_PLASMA);
                let (c, s) = (cosf(self.p.a), sinf(self.p.a));
                let d = self.range(14, 26);
                self.projs.push(Proj { x: self.p.x + c * 0.35, y: self.p.y + s * 0.35, dx: c * 13.0, dy: s * 13.0, dmg: d, mine: true, life: 3.0 });
                self.alert();
            }
        }
    }

    fn best_weapon(&mut self) {
        for w in [3, 2, 1, 0] {
            if self.p.has[w] && (w == 0 || self.p.ammo[w] > 0) {
                self.p.weapon = w;
                return;
            }
        }
    }

    /// A shot is heard: robots near enough wake up.
    fn alert(&mut self) {
        let (px, py) = (self.p.x, self.p.y);
        for e in self.ents.iter_mut() {
            if e.kind.enemy() && e.mode == Mode::Idle {
                let (dx, dy) = (e.x - px, e.y - py);
                if dx * dx + dy * dy < 100.0 {
                    e.mode = Mode::Chase;
                }
            }
        }
    }

    fn hitscan(&mut self, a: f32, range: f32, dmg: i32) {
        let (c, s) = (cosf(a), sinf(a));
        let (px, py) = (self.p.x, self.p.y);
        let wall = self.wall_dist(px, py, c, s, range);
        let mut best: Option<(usize, f32)> = None;
        for (i, e) in self.ents.iter().enumerate() {
            if e.gone || !(e.kind.enemy() || e.kind == Kind::Barrel) || matches!(e.mode, Mode::Dying | Mode::Dead) {
                continue;
            }
            let (dx, dy) = (e.x - px, e.y - py);
            let t = dx * c + dy * s;
            let perp = fabsf(dx * s - dy * c);
            let r = e.kind.spec().2.max(0.3);
            if t > 0.0 && t < wall && perp < r && best.map(|b| t < b.1).unwrap_or(true) {
                best = Some((i, t));
            }
        }
        match best {
            Some((i, t)) => {
                self.fx.push(Fx { x: px + c * (t - 0.3), y: py + s * (t - 0.3), z: 0.5, t: 0.0, kind: S_SPARK });
                self.damage(i, dmg);
            }
            None if wall < range => {
                self.fx.push(Fx { x: px + c * (wall - 0.05), y: py + s * (wall - 0.05), z: 0.5, t: 0.0, kind: S_PUFF });
            }
            None => {}
        }
    }

    fn damage(&mut self, i: usize, dmg: i32) {
        let mut booms = Vec::new();
        self.hurt_ent(i, dmg, &mut booms);
        while let Some(b) = booms.pop() {
            let (bx, by) = (self.ents[b].x, self.ents[b].y);
            self.ents[b].gone = true;
            self.fx.push(Fx { x: bx, y: by, z: 0.3, t: 0.0, kind: S_BOOM });
            self.sfx(SND_BOOM);
            for j in 0..self.ents.len() {
                let e = &self.ents[j];
                if e.gone || j == b {
                    continue;
                }
                let (dx, dy) = (e.x - bx, e.y - by);
                let d = sqrtf(dx * dx + dy * dy);
                if d < 2.5 && self.sight(bx, by, e.x, e.y) {
                    self.hurt_ent(j, ((2.5 - d) / 2.5 * 90.0) as i32, &mut booms);
                }
            }
            let (dx, dy) = (self.p.x - bx, self.p.y - by);
            let d = sqrtf(dx * dx + dy * dy);
            if d < 2.5 && self.sight(bx, by, self.p.x, self.p.y) {
                self.hurt_player(((2.5 - d) / 2.5 * 60.0) as i32);
            }
        }
    }

    fn hurt_ent(&mut self, i: usize, dmg: i32, booms: &mut Vec<usize>) {
        let pain = self.rnd();
        let drop = self.rnd();
        let e = &mut self.ents[i];
        if e.gone || matches!(e.mode, Mode::Dying | Mode::Dead) {
            return;
        }
        if e.kind == Kind::Barrel {
            e.hp -= dmg;
            if e.hp <= 0 {
                e.mode = Mode::Dead;
                booms.push(i);
            }
            return;
        }
        if !e.kind.enemy() {
            return;
        }
        e.hp -= dmg;
        if e.hp <= 0 {
            e.mode = Mode::Dying;
            e.t = 0.0;
            let (k, x, y) = (e.kind, e.x, e.y);
            self.kills += 1;
            self.sfx(SND_ENEMY_DIE);
            // grunts drop their clip sometimes
            if k == Kind::Grunt && drop < 0.5 {
                self.spawn(Kind::Bullets, x + 0.1, y + 0.1);
                self.items_total += 1;
            }
        } else {
            let chance = match e.kind {
                Kind::Brute => 0.25,
                Kind::Drone => 0.5,
                _ => 0.7,
            };
            if pain < chance {
                e.mode = Mode::Pain;
                e.t = 0.0;
            } else if e.mode == Mode::Idle {
                e.mode = Mode::Chase;
            }
        }
    }

    fn hurt_player(&mut self, dmg: i32) {
        if self.st != St::Play || dmg <= 0 {
            return;
        }
        let saved = (dmg / 3).min(self.p.armor);
        self.p.armor -= saved;
        self.p.hp -= dmg - saved;
        self.hurt = (self.hurt + dmg as f32 / 30.0).min(0.9);
        if self.p.hp <= 0 {
            self.p.hp = 0;
            self.st = St::Dead;
            self.sfx(SND_DIE);
        } else {
            self.sfx(SND_HURT);
        }
    }

    fn update_enemies(&mut self, dt: f32) {
        let (px, py) = (self.p.x, self.p.y);
        for i in 0..self.ents.len() {
            if self.ents[i].gone || !self.ents[i].kind.enemy() {
                continue;
            }
            let (kind, ex, ey) = (self.ents[i].kind, self.ents[i].x, self.ents[i].y);
            let (dx, dy) = (px - ex, py - ey);
            let dist = sqrtf(dx * dx + dy * dy);
            self.ents[i].anim += dt;
            self.ents[i].t += dt;
            self.ents[i].cd -= dt;
            match self.ents[i].mode {
                Mode::Idle => {
                    if dist < 14.0 && self.sight(ex, ey, px, py) {
                        self.ents[i].mode = Mode::Chase;
                        self.ents[i].cd = 0.6 + self.rnd();
                    }
                }
                Mode::Chase => {
                    let see = dist < 16.0 && self.sight(ex, ey, px, py);
                    let r = self.rnd();
                    let e = &mut self.ents[i];
                    let attack = match kind {
                        Kind::Brute => dist < 1.2 && e.cd <= 0.0,
                        _ => see && e.cd <= 0.0 && r < dt * 3.0,
                    };
                    if attack {
                        e.mode = Mode::Attack;
                        e.t = 0.0;
                        e.fired = false;
                    } else {
                        let speed = match kind {
                            Kind::Brute => 2.1,
                            Kind::Drone => 1.5,
                            _ => 1.3,
                        };
                        let keep = if kind == Kind::Brute { 0.8 } else { 1.6 };
                        if dist > keep {
                            self.walk(i, dx / dist, dy / dist, speed * dt, dt);
                        }
                    }
                }
                Mode::Attack => {
                    let (t, fired) = (self.ents[i].t, self.ents[i].fired);
                    if t >= 0.3 && !fired {
                        self.ents[i].fired = true;
                        self.enemy_attack(i, dist);
                    }
                    if t >= 0.6 {
                        let cd = match kind {
                            Kind::Brute => 0.5,
                            _ => 1.0 + self.rnd() * 1.5,
                        };
                        let e = &mut self.ents[i];
                        e.mode = Mode::Chase;
                        e.cd = cd;
                    }
                }
                Mode::Pain => {
                    if self.ents[i].t >= 0.25 {
                        self.ents[i].mode = Mode::Chase;
                    }
                }
                Mode::Dying => {
                    if self.ents[i].t >= 0.4 {
                        self.ents[i].mode = Mode::Dead;
                    }
                }
                Mode::Dead => {}
            }
        }
    }

    fn walk(&mut self, i: usize, ux: f32, uy: f32, step: f32, dt: f32) {
        let r = self.ents[i].kind.spec().2;
        let (mut ux, mut uy) = (ux, uy);
        if self.ents[i].dodge > 0.0 {
            self.ents[i].dodge -= dt;
            let a = self.ents[i].dodge_a;
            ux = cosf(a);
            uy = sinf(a);
        }
        let (ex, ey) = (self.ents[i].x, self.ents[i].y);
        let (nx, ny) = (ex + ux * step, ey + uy * step);
        let (px, py) = (self.p.x, self.p.y);
        let near_player = |x: f32, y: f32| (x - px) * (x - px) + (y - py) * (y - py) < (r + 0.25) * (r + 0.25);
        let mut moved = false;
        if self.free(nx, ey, r) && !self.ent_blocks(nx, ey, r, i) && !near_player(nx, ey) {
            self.ents[i].x = nx;
            moved = true;
        }
        let x = self.ents[i].x;
        if self.free(x, ny, r) && !self.ent_blocks(x, ny, r, i) && !near_player(x, ny) {
            self.ents[i].y = ny;
            moved = true;
        }
        if !moved {
            // a plain door in the way: robots open those
            let (cx, cy) = (floorf(ex + ux * (r + 0.2)) as i32, floorf(ey + uy * (r + 0.2)) as i32);
            if self.cell(cx, cy) == DOOR {
                if let Some(d) = self.door(cx, cy) {
                    self.open_door(d);
                    return;
                }
            }
            let base = libm::atan2f(uy, ux);
            let side = if self.rnd() < 0.5 { 1.5708 } else { -1.5708 };
            self.ents[i].dodge = 0.4 + self.rnd() * 0.4;
            self.ents[i].dodge_a = base + side;
        }
    }

    fn enemy_attack(&mut self, i: usize, dist: f32) {
        let (kind, ex, ey) = (self.ents[i].kind, self.ents[i].x, self.ents[i].y);
        match kind {
            Kind::Grunt => {
                self.sfx(SND_ENEMY_SHOT);
                if self.sight(ex, ey, self.p.x, self.p.y) && self.rnd() < 0.8 - dist * 0.035 {
                    let d = self.range(3, 9);
                    self.hurt_player(d);
                }
            }
            Kind::Drone => {
                self.sfx(SND_FIREBALL);
                let (dx, dy) = (self.p.x - ex, self.p.y - ey);
                let d = sqrtf(dx * dx + dy * dy).max(0.01);
                let dmg = self.range(8, 16);
                self.projs.push(Proj { x: ex + dx / d * 0.4, y: ey + dy / d * 0.4, dx: dx / d * 5.5, dy: dy / d * 5.5, dmg, mine: false, life: 5.0 });
            }
            _ => {
                if dist < 1.5 {
                    self.sfx(SND_SWING);
                    let d = self.range(12, 24);
                    self.hurt_player(d);
                }
            }
        }
    }

    fn update_projs(&mut self, dt: f32) {
        let mut i = 0;
        while i < self.projs.len() {
            let mut hit = false;
            let steps = 4;
            for _ in 0..steps {
                let p = &mut self.projs[i];
                p.x += p.dx * dt / steps as f32;
                p.y += p.dy * dt / steps as f32;
                p.life -= dt / steps as f32;
                let (x, y, mine, dmg, pdx, pdy, life) = (p.x, p.y, p.mine, p.dmg, p.dx, p.dy, p.life);
                if life <= 0.0 {
                    hit = true;
                    break;
                }
                if self.blocks(x, y, true) {
                    self.fx.push(Fx { x: x - pdx * 0.01, y: y - pdy * 0.01, z: 0.5, t: 0.0, kind: S_PUFF });
                    hit = true;
                    break;
                }
                if mine {
                    let target = self.ents.iter().position(|e| {
                        !e.gone && (e.kind.enemy() || e.kind == Kind::Barrel) && !matches!(e.mode, Mode::Dying | Mode::Dead) && {
                            let r = e.kind.spec().2 + 0.1;
                            (e.x - x) * (e.x - x) + (e.y - y) * (e.y - y) < r * r
                        }
                    });
                    if let Some(t) = target {
                        self.fx.push(Fx { x, y, z: 0.5, t: 0.0, kind: S_SPARK });
                        self.damage(t, dmg);
                        hit = true;
                        break;
                    }
                } else {
                    let (dx, dy) = (self.p.x - x, self.p.y - y);
                    if dx * dx + dy * dy < 0.35 * 0.35 {
                        self.hurt_player(dmg);
                        hit = true;
                        break;
                    }
                }
            }
            if hit {
                self.projs.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn pickups(&mut self) {
        let (px, py) = (self.p.x, self.p.y);
        for i in 0..self.ents.len() {
            let e = &self.ents[i];
            if e.gone || !e.kind.item() {
                continue;
            }
            if (e.x - px) * (e.x - px) + (e.y - py) * (e.y - py) > 0.45 * 0.45 {
                continue;
            }
            let p = &mut self.p;
            let add = |v: &mut i32, n: i32, max: i32| -> bool {
                if *v >= max {
                    false
                } else {
                    *v = (*v + n).min(max);
                    true
                }
            };
            let (took, m) = match e.kind {
                Kind::Health => (add(&mut p.hp, 10, 100), "Repair stim (+10)"),
                Kind::Medkit => (add(&mut p.hp, 25, 100), "Medkit (+25)"),
                Kind::Bullets => (add(&mut p.ammo[1], 20, MAX_AMMO[1]), "Energy clip"),
                Kind::Shells => (add(&mut p.ammo[2], 8, MAX_AMMO[2]), "Box of shells"),
                Kind::Cells => (add(&mut p.ammo[3], 40, MAX_AMMO[3]), "Power cells"),
                Kind::Armor => {
                    let t = p.armor < 100;
                    if t {
                        p.armor = 100;
                    }
                    (t, "Armor vest")
                }
                Kind::KeyRed => {
                    p.keys[0] = true;
                    (true, "Red keycard")
                }
                Kind::KeyBlue => {
                    p.keys[1] = true;
                    (true, "Blue keycard")
                }
                Kind::Gun2 => {
                    let new = !p.has[2];
                    p.has[2] = true;
                    p.ammo[2] = (p.ammo[2] + 8).min(MAX_AMMO[2]);
                    if new {
                        p.weapon = 2;
                    }
                    (true, "The scattergun!")
                }
                Kind::Gun3 => {
                    let new = !p.has[3];
                    p.has[3] = true;
                    p.ammo[3] = (p.ammo[3] + 40).min(MAX_AMMO[3]);
                    if new {
                        p.weapon = 3;
                    }
                    (true, "The plasma rifle!")
                }
                _ => (false, ""),
            };
            if took {
                self.ents[i].gone = true;
                self.items += 1;
                self.glow = 0.4;
                self.sfx(SND_PICKUP);
                self.say(m);
            }
        }
    }

    // ------------------------------------------------------------ drawing

    fn light(d: f32) -> u32 {
        ((1.25 - d * 0.085).clamp(0.2, 1.0) * 256.0) as u32
    }

    /// Cast one ray: perpendicular distance, texture, column (0..1), dark side.
    fn cast(&mut self, ox: f32, oy: f32, rx: f32, ry: f32) -> (f32, usize, f32, bool) {
        let (mut mx, mut my) = (floorf(ox) as i32, floorf(oy) as i32);
        let ddx = if rx == 0.0 { 1e30 } else { fabsf(1.0 / rx) };
        let ddy = if ry == 0.0 { 1e30 } else { fabsf(1.0 / ry) };
        let (sx, mut sdx) = if rx < 0.0 { (-1, (ox - mx as f32) * ddx) } else { (1, (mx as f32 + 1.0 - ox) * ddx) };
        let (sy, mut sdy) = if ry < 0.0 { (-1, (oy - my as f32) * ddy) } else { (1, (my as f32 + 1.0 - oy) * ddy) };
        for _ in 0..256 {
            let (t_in, side) = if sdx < sdy {
                let t = sdx;
                sdx += ddx;
                mx += sx;
                (t, false)
            } else {
                let t = sdy;
                sdy += ddy;
                my += sy;
                (t, true)
            };
            if mx < 0 || my < 0 || mx >= self.mw || my >= self.mh {
                return (t_in.max(0.01), 0, 0.0, side);
            }
            self.seen[(my * self.mw + mx) as usize] = true;
            let c = self.map[(my * self.mw + mx) as usize];
            if c == 0 {
                continue;
            }
            if matches!(c, DOOR | RED_DOOR | BLUE_DOOR) {
                let Some(di) = self.door(mx, my) else { continue };
                let d = &self.doors[di];
                let t_out = sdx.min(sdy);
                let t = if d.horiz {
                    if ry == 0.0 {
                        continue;
                    }
                    (my as f32 + 0.5 - oy) / ry
                } else {
                    if rx == 0.0 {
                        continue;
                    }
                    (mx as f32 + 0.5 - ox) / rx
                };
                if t >= t_in && t <= t_out {
                    let u = if d.horiz { ox + t * rx - mx as f32 } else { oy + t * ry - my as f32 };
                    if u >= d.open {
                        let tex = TX_DOOR + (c - DOOR) as usize;
                        return (t.max(0.01), tex, u - d.open, d.horiz);
                    }
                }
                continue;
            }
            let mut u = if side { ox + t_in * rx } else { oy + t_in * ry };
            u -= floorf(u);
            if (!side && rx > 0.0) || (side && ry < 0.0) {
                u = 1.0 - u;
            }
            let (prx, pry) = if side { (mx, my - sy) } else { (mx - sx, my) };
            let tex = if self.door(prx, pry).is_some() { TX_JAMB } else { c as usize - 1 };
            return (t_in.max(0.01), tex, u, side);
        }
        (64.0, 0, 0.0, false)
    }

    fn draw_view(&mut self) {
        let (vw, vh) = (self.vw, self.vh);
        let mut buf = core::mem::take(&mut self.buf);
        let mut zbuf = core::mem::take(&mut self.zbuf);
        let (px, py) = (self.p.x, self.p.y);
        let (dx, dy) = (cosf(self.p.a), sinf(self.p.a));
        let (plx, ply) = (-dy * PLANE, dx * PLANE);
        let focal = vw as f32 * 0.5 / PLANE;
        let hor = vh / 2;
        let boost = if self.flash > 0.0 { 70 } else { 0 };
        // floor and ceiling
        let (r0x, r0y, r1x, r1y) = (dx - plx, dy - ply, dx + plx, dy + ply);
        for y in 0..vh {
            let p = if y >= hor { y - hor } else { hor - y - 1 } as f32 + 0.5;
            let dist = focal * 0.5 / p;
            let tex = &self.tex[if y >= hor { TX_FLOOR } else { TX_CEIL }];
            let l = Self::light(dist) + boost;
            let (stx, sty) = (dist * (r1x - r0x) / vw as f32, dist * (r1y - r0y) / vw as f32);
            let (mut fx, mut fy) = (px + dist * r0x, py + dist * r0y);
            let row = &mut buf[(y * vw) as usize..((y + 1) * vw) as usize];
            for v in row.iter_mut() {
                let (tx, ty) = (((fx * 64.0) as i32 & 63) as usize, ((fy * 64.0) as i32 & 63) as usize);
                *v = shade(tex[ty * T + tx], l);
                fx += stx;
                fy += sty;
            }
        }
        // walls
        for x in 0..vw {
            let cam = 2.0 * x as f32 / vw as f32 - 1.0;
            let (rx, ry) = (dx + plx * cam, dy + ply * cam);
            let (dist, tex, u, side) = self.cast(px, py, rx, ry);
            zbuf[x as usize] = dist;
            let lh = focal / dist;
            let top = hor as f32 - lh * 0.5;
            let y0 = (top as i32).max(0);
            let y1 = ((top + lh) as i32 + 1).min(vh);
            let tx = ((u * 64.0) as usize).min(63);
            let mut l = Self::light(dist) + boost;
            if side {
                l = l * 205 / 256;
            }
            let t = &self.tex[tex];
            let step = 64.0 / lh;
            let mut ty = (y0 as f32 - top) * step;
            for y in y0..y1 {
                let c = t[((ty as usize).min(63)) * T + tx];
                buf[(y * vw + x) as usize] = shade(c, l);
                ty += step;
            }
        }
        // sprites, far to near
        let inv = 1.0 / (plx * dy - dx * ply);
        let mut list: Vec<(f32, usize, f32, f32, f32, f32, bool)> = Vec::new(); // depth, sprite, x, y, height, z, lit
        for e in self.ents.iter() {
            if e.gone {
                continue;
            }
            let (base, h, _) = e.kind.spec();
            let walk = ((e.anim * 4.0) as usize) & 1;
            let (spr, z) = match e.kind {
                Kind::Grunt | Kind::Drone | Kind::Brute => {
                    let f = match e.mode {
                        Mode::Idle => 0,
                        Mode::Chase => walk,
                        Mode::Attack => {
                            if e.t > 0.2 && e.t < 0.45 {
                                2
                            } else {
                                0
                            }
                        }
                        Mode::Pain => 3,
                        Mode::Dying => {
                            if e.t < 0.2 {
                                3
                            } else {
                                4
                            }
                        }
                        Mode::Dead => 4,
                    };
                    let z = if e.kind == Kind::Drone && !matches!(e.mode, Mode::Dying | Mode::Dead) { 0.32 + 0.05 * sinf(e.anim * 3.0) } else { 0.0 };
                    (base + f, z)
                }
                _ => (base, 0.0),
            };
            list.push((0.0, spr, e.x, e.y, h, z, false));
        }
        for p in self.projs.iter() {
            list.push((0.0, if p.mine { S_PLASMA } else { S_FIREBALL }, p.x, p.y, 0.3, 0.35, true));
        }
        for f in self.fx.iter() {
            let (s, h) = if f.kind == S_BOOM { (S_BOOM + (f.t > 0.25) as usize, 1.2) } else { (f.kind, 0.25) };
            list.push((0.0, s, f.x, f.y, h, f.z - h * 0.5, true));
        }
        for it in list.iter_mut() {
            let (sx, sy) = (it.2 - px, it.3 - py);
            it.0 = inv * (-ply * sx + plx * sy);
        }
        list.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(core::cmp::Ordering::Equal));
        for &(depth, si, x, y, h, z, lit) in list.iter() {
            if depth < 0.15 {
                continue;
            }
            let (sx, sy) = (x - px, y - py);
            let tx = inv * (dy * sx - dx * sy);
            let scr = vw as f32 * 0.5 * (1.0 + tx / depth);
            let img = &self.spr[si];
            let hp = focal * h / depth;
            let wp = hp * img.w as f32 / img.h as f32;
            let bottom = hor as f32 + focal * (0.5 - z) / depth;
            let top = bottom - hp;
            let left = scr - wp * 0.5;
            let x0 = (left as i32).max(0);
            let x1 = ((left + wp) as i32 + 1).min(vw);
            let y0 = (top as i32).max(0);
            let y1 = (bottom as i32 + 1).min(vh);
            let l = if lit { 256 } else { Self::light(depth) + boost };
            for cx in x0..x1 {
                if depth >= zbuf[cx as usize] {
                    continue;
                }
                let u = (((cx as f32 - left) / wp * img.w as f32) as i32).clamp(0, img.w - 1);
                for cy in y0..y1 {
                    let v = (((cy as f32 - top) / hp * img.h as f32) as i32).clamp(0, img.h - 1);
                    let c = img.px[(v * img.w + u) as usize];
                    if c != 0 {
                        buf[(cy * vw + cx) as usize] = shade(c, l);
                    }
                }
            }
        }
        // the weapon in hand
        let w = self.p.weapon;
        let firing = self.p.fire_t < 0.12;
        let img = &self.wpn[w * 2 + firing as usize];
        let sc = vh as f32 * 0.5 / img.h as f32;
        let (ww, wh) = ((img.w as f32 * sc) as i32, (img.h as f32 * sc) as i32);
        let bobx = (cosf(self.p.bob * 0.5) * vw as f32 * 0.025) as i32;
        let boby = (fabsf(sinf(self.p.bob * 0.5)) * vh as f32 * 0.03) as i32 + if firing { (vh / 40).max(1) } else { 0 };
        let (ox, oy) = (vw / 2 - ww / 2 + bobx + vw / 10, vh - wh + boby + 2);
        let lw = Self::light(1.0) + boost;
        for cy in oy.max(0)..(oy + wh).min(vh) {
            let v = (((cy - oy) as f32 / sc) as i32).clamp(0, img.h - 1);
            for cx in ox.max(0)..(ox + ww).min(vw) {
                let u = (((cx - ox) as f32 / sc) as i32).clamp(0, img.w - 1);
                let c = img.px[(v * img.w + u) as usize];
                if c != 0 {
                    buf[(cy * vw + cx) as usize] = shade(c, lw);
                }
            }
        }
        // damage and pickup tints
        let tint = if self.hurt > 0.0 {
            Some((0xff2010u32, (self.hurt * 160.0) as u32))
        } else if self.glow > 0.0 {
            Some((0xffd040u32, (self.glow * 90.0) as u32))
        } else {
            None
        };
        if let Some((c, a)) = tint {
            for v in buf.iter_mut() {
                *v = mix(*v, c, a.min(200));
            }
        }
        self.buf = buf;
        self.zbuf = zbuf;
    }

    fn blit_view(&self, cv: &mut Canvas, s: i32, view_h: i32) {
        let cw = cv.w;
        let mut row = vec![0u32; cw as usize];
        for y in 0..self.vh {
            let src = &self.buf[(y * self.vw) as usize..((y + 1) * self.vw) as usize];
            for (x, v) in row.iter_mut().enumerate() {
                *v = src[(x as i32 / s).min(self.vw - 1) as usize];
            }
            for k in 0..s {
                let dy = y * s + k;
                if dy >= view_h {
                    break;
                }
                cv.px[(dy * cw) as usize..((dy + 1) * cw) as usize].copy_from_slice(&row);
            }
        }
    }

    fn draw_hud(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        let y0 = h - HUD_H;
        cv.vgradient(0, y0, w, HUD_H, 0x2a2c33, 0x15161b);
        cv.fill(0, y0, w, 2, 0x5a6070);
        let cols = 6;
        let cwid = w / cols;
        let label = |cv: &mut Canvas, k: i32, t: &str| {
            let x = k * cwid + cwid / 2 - Canvas::text_width(t, Size::S16) / 2;
            cv.text(x, y0 + 40, t, 0x8088a0, Size::S16, false);
            if k > 0 {
                cv.fill(k * cwid, y0 + 8, 1, HUD_H - 16, 0x3a3e4a);
            }
        };
        let big = |cv: &mut Canvas, k: i32, t: &str, c: u32| {
            let x = k * cwid + cwid / 2 - Canvas::text_width(t, Size::S32) / 2;
            cv.text(x, y0 + 6, t, c, Size::S32, true);
        };
        let w_ = self.p.weapon;
        let ammo = if w_ == 0 { String::from("--") } else { format!("{}", self.p.ammo[w_]) };
        big(cv, 0, &ammo, 0xf0d060);
        label(cv, 0, WEAPONS[w_]);
        let hc = if self.p.hp < 25 { 0xff5040 } else if self.p.hp < 60 { 0xffb040 } else { 0x80f090 };
        big(cv, 1, &format!("{}%", self.p.hp), hc);
        label(cv, 1, "HEALTH");
        // weapon slots
        let sx = 2 * cwid + cwid / 2 - 4 * 22 / 2;
        for k in 0..4 {
            let c = if k == w_ { 0xffffff } else if self.p.has[k] { 0xf0d060 } else { 0x40444f };
            cv.text(sx + k as i32 * 22 + 4, y0 + 10, &format!("{}", k + 1), c, Size::S24, k == w_);
        }
        label(cv, 2, "ARMS");
        big(cv, 3, &format!("{}%", self.p.armor), 0x80c0ff);
        label(cv, 3, "ARMOR");
        // keycards
        let kx = 4 * cwid + cwid / 2 - 30;
        for (k, c) in [(0usize, 0xe03030u32), (1, 0x3070f0)] {
            let x = kx + k as i32 * 34;
            if self.p.keys[k] {
                cv.round_rect(x, y0 + 10, 26, 20, 3, c);
                cv.fill(x, y0 + 15, 26, 3, 0xffffff);
            } else {
                cv.round_rect(x, y0 + 10, 26, 20, 3, 0x30333c);
                cv.round_rect(x + 2, y0 + 12, 22, 16, 2, 0x1c1d22);
            }
        }
        label(cv, 4, "KEYS");
        let ln = format!("{}/{}", self.kills, self.kills_total);
        big(cv, 5, &ln, 0xd0d4e0);
        label(cv, 5, "KILLS");
    }

    fn draw_automap(&self, cv: &mut Canvas, view_h: i32) {
        let w = cv.w;
        for v in cv.px[..(view_h * w) as usize].iter_mut() {
            *v = mix(*v, 0x05060a, 215);
        }
        let cs = ((w - 40) / self.mw).min((view_h - 40) / self.mh).max(2);
        let (ox, oy) = ((w - cs * self.mw) / 2, (view_h - cs * self.mh) / 2);
        for y in 0..self.mh {
            for x in 0..self.mw {
                if !self.seen[(y * self.mw + x) as usize] {
                    continue;
                }
                let c = match self.cell(x, y) {
                    0 => 0x22252e,
                    DOOR => 0xc0a040,
                    RED_DOOR => 0xe03030,
                    BLUE_DOOR => 0x3070f0,
                    EXIT => 0x40e070,
                    _ => 0x7880a0,
                };
                cv.fill(ox + x * cs, oy + y * cs, cs - 1, cs - 1, c);
            }
        }
        let (px, py) = (ox as f32 + self.p.x * cs as f32, oy as f32 + self.p.y * cs as f32);
        let (c, s) = (cosf(self.p.a), sinf(self.p.a));
        let l = cs as f32 * 1.2;
        cv.line(px as i32, py as i32, (px + c * l) as i32, (py + s * l) as i32, 0xffe060);
        cv.circle(px as i32, py as i32, (cs / 3).max(2), 0xffe060);
        cv.text(ox, oy - 22, &format!("Level {}: {}", self.lvl + 1, LEVELS[self.lvl].name), 0xd0d4e0, Size::S16, true);
    }

    fn center(cv: &mut Canvas, y: i32, t: &str, c: u32, size: Size, bold: bool) {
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
                    // a darker edge below for depth
                    let shade_c = if (sy % k) == k - 1 { mix(v, 0, 60) } else { v };
                    cv.px[(dy * cv.w + dx) as usize] = shade_c;
                }
            }
        }
    }

    fn dim(cv: &mut Canvas, h: i32, a: u32) {
        let n = (h * cv.w) as usize;
        for v in cv.px[..n].iter_mut() {
            *v = mix(*v, 0x000000, a);
        }
    }
}

impl Surface for Breach {
    fn title(&self) -> String {
        "Core Breach".into()
    }

    fn animating(&self) -> bool {
        self.focus && matches!(self.st, St::Title | St::Play)
    }

    fn grabs_pointer(&self) -> bool {
        self.focus && self.st == St::Play && crate::hw::mouse::present() && Self::mouse_turn().is_some()
    }

    fn pointer_motion(&mut self, dx: i32, _dy: i32, wheel: i32, buttons: u8) {
        if let Some(k) = Self::mouse_turn() {
            self.p.a += dx as f32 * k;
        }
        self.mouse_fire = buttons & 1 != 0;
        if buttons & 2 != 0 && self.mouse_prev & 2 == 0 {
            self.use_front();
        }
        self.mouse_prev = buttons;
        if wheel != 0 {
            self.cycle_weapon(if wheel > 0 { -1 } else { 1 });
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
            self.mouse_fire = false;
        }
    }

    fn render(&mut self, cv: &mut Canvas) {
        cv.reset_clip();
        let now = crate::time::uptime_ms();
        if self.st != St::Play {
            self.mouse_fire = false;
            self.mouse_prev = 0;
        }
        if self.focus {
            let dt = if self.last == 0 { 0.0 } else { ((now - self.last) as f32 / 1000.0).min(0.05) };
            self.last = now;
            self.update(dt, now);
        }
        let (w, h) = (cv.w, cv.h);
        let view_h = (h - HUD_H).max(16);
        let s = ((w + 479) / 480).max(1);
        let (vw, vh) = ((w + s - 1) / s, (view_h + s - 1) / s);
        if vw != self.vw || vh != self.vh {
            self.vw = vw;
            self.vh = vh;
            self.buf = vec![0; (vw * vh) as usize];
            self.zbuf = vec![0.0; vw as usize];
        }
        self.draw_view();
        self.blit_view(cv, s, view_h);
        self.draw_hud(cv);
        match self.st {
            St::Title => {
                Self::dim(cv, view_h, 150);
                let k = if w >= 900 { 3 } else { 2 };
                Self::big_text(cv, view_h / 6, "CORE BREACH", 0xff6a30, k);
                let y = view_h / 6 + (Size::S32.height() + 4) * k + 10;
                Self::center(cv, y, "The base's security robots have turned on us. Reach the core.", 0xe0e4f0, Size::S16, false);
                let lines = [
                    "Mouse: turn     Left button, Ctrl or F: fire     Right button, Space or E: open",
                    "W S / arrows: move     A D: strafe     Left Right: turn     Shift: run",
                    "1-4 or wheel: weapons     Tab: map     Esc: pause (and free the mouse)",
                ];
                for (i, l) in lines.iter().enumerate() {
                    Self::center(cv, y + 40 + i as i32 * 22, l, 0xa0a8bc, Size::S16, false);
                }
                if (self.clock * 2.0) as i32 % 2 == 0 {
                    Self::center(cv, y + 120, "Press Enter to start", 0xffd060, Size::S24, true);
                }
            }
            St::Play | St::Paused => {
                if self.automap {
                    self.draw_automap(cv, view_h);
                } else {
                    // crosshair
                    let (cx, cy) = (w / 2, view_h / 2);
                    cv.fill(cx - 6, cy, 4, 1, 0xd0ffd0);
                    cv.fill(cx + 3, cy, 4, 1, 0xd0ffd0);
                    cv.fill(cx, cy - 6, 1, 4, 0xd0ffd0);
                    cv.fill(cx, cy + 3, 1, 4, 0xd0ffd0);
                }
                if self.msg_t > 0.0 {
                    cv.text(13, 11, &self.msg, 0x000000, Size::S16, true);
                    cv.text(12, 10, &self.msg, 0xffe080, Size::S16, true);
                }
                if self.st == St::Paused {
                    Self::dim(cv, view_h, 120);
                    Self::center(cv, view_h / 2 - 40, "PAUSED", 0xffffff, Size::S32, true);
                    Self::center(cv, view_h / 2 + 4, "Esc: continue      Q: quit to the title", 0xc0c8d8, Size::S16, false);
                }
            }
            St::Dead => {
                for v in cv.px[..(view_h * w) as usize].iter_mut() {
                    *v = mix(*v, 0x600000, 150);
                }
                Self::center(cv, view_h / 2 - 40, "YOU WERE DECOMMISSIONED", 0xffffff, Size::S32, true);
                Self::center(cv, view_h / 2 + 4, "Enter: try the level again      Q: quit to the title", 0xffd0d0, Size::S16, false);
            }
            St::Done => {
                Self::dim(cv, view_h, 170);
                Self::center(cv, view_h / 4, &format!("{} CLEARED", LEVELS[self.lvl].name.to_uppercase()), 0x60f090, Size::S32, true);
                let pct = |a: u32, b: u32| if b == 0 { 100 } else { a * 100 / b };
                let t = self.time as u32;
                let rows = [
                    format!("Kills     {}%", pct(self.kills, self.kills_total)),
                    format!("Items     {}%", pct(self.items, self.items_total)),
                    format!("Time      {}:{:02}", t / 60, t % 60),
                ];
                for (i, r) in rows.iter().enumerate() {
                    Self::center(cv, view_h / 4 + 60 + i as i32 * 32, r, 0xe0e4f0, Size::S24, true);
                }
                Self::center(cv, view_h / 4 + 180, "Press Enter to go on", 0xffd060, Size::S16, true);
            }
            St::Won => {
                Self::dim(cv, view_h, 190);
                Self::big_text(cv, view_h / 5, "CORE SECURED", 0x60f090, 2);
                Self::center(cv, view_h / 5 + 100, "The robots are down and the core is safe. Well done!", 0xe0e4f0, Size::S16, false);
                Self::center(cv, view_h / 5 + 140, "Press Enter for the title screen", 0xffd060, Size::S16, true);
            }
        }
    }

    fn key(&mut self, ev: KeyEvent) -> Option<Outcome> {
        let now = crate::time::uptime_ms();
        let ch = match ev.key {
            Key::Char(c) => c.to_ascii_lowercase(),
            _ => '\0',
        };
        match self.st {
            St::Title => {
                if matches!(ev.key, Key::Enter) || ch == ' ' {
                    self.start_game();
                }
            }
            St::Play => {
                let act = match (ev.key, ch) {
                    (Key::Up, _) | (_, 'w') => Some(A_FWD),
                    (Key::Down, _) | (_, 's') => Some(A_BACK),
                    (_, 'a') | (_, ',') => Some(A_SL),
                    (_, 'd') | (_, '.') => Some(A_SR),
                    (Key::Left, _) => Some(A_TL),
                    (Key::Right, _) => Some(A_TR),
                    (_, 'f') => Some(A_FIRE),
                    _ => None,
                };
                if let Some(a) = act {
                    self.pulse[a] = now;
                }
                match (ev.key, ch) {
                    (Key::Esc, _) | (_, 'p') => self.st = St::Paused,
                    (Key::Tab, _) | (_, 'm') => self.automap = !self.automap,
                    (Key::Enter, _) | (_, ' ') | (_, 'e') => self.use_front(),
                    (_, c @ '1'..='4') => {
                        let w = c as usize - '1' as usize;
                        if self.p.has[w] {
                            self.p.weapon = w;
                        }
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
                    self.load(0);
                    self.st = St::Title;
                }
                _ => {}
            },
            St::Dead => match (ev.key, ch) {
                (Key::Enter, _) | (_, ' ') => self.restart_level(),
                (_, 'q') | (Key::Esc, _) => {
                    self.load(0);
                    self.st = St::Title;
                }
                _ => {}
            },
            St::Done => {
                if matches!(ev.key, Key::Enter) || ch == ' ' {
                    self.next_level();
                }
            }
            St::Won => {
                if matches!(ev.key, Key::Enter) || ch == ' ' || ev.key == Key::Esc {
                    self.load(0);
                    self.st = St::Title;
                }
            }
        }
        None
    }

    fn click(&mut self, _x: i32, _y: i32, button: u8) -> Option<Outcome> {
        if button == 1 {
            match self.st {
                St::Play => self.mouse_fire = true,
                St::Paused => {
                    self.st = St::Play;
                    self.last = 0;
                }
                _ => {}
            }
        }
        None
    }

    fn release(&mut self, _x: i32, _y: i32) -> Option<Outcome> {
        self.mouse_fire = false;
        None
    }
}

// ---------------------------------------------------------------- pixels

fn shade(c: u32, f: u32) -> u32 {
    let r = (((c >> 16) & 255) * f >> 8).min(255);
    let g = (((c >> 8) & 255) * f >> 8).min(255);
    let b = ((c & 255) * f >> 8).min(255);
    (r << 16) | (g << 8) | b
}

fn c3(r: i32, g: i32, b: i32) -> u32 {
    ((r.clamp(0, 255) as u32) << 16) | ((g.clamp(0, 255) as u32) << 8) | b.clamp(0, 255) as u32
}

fn add(c: u32, d: i32) -> u32 {
    c3(((c >> 16) & 255) as i32 + d, ((c >> 8) & 255) as i32 + d, (c & 255) as i32 + d)
}

fn hash(x: u32, y: u32, s: u32) -> u32 {
    let mut h = x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263) ^ s.wrapping_mul(2246822519);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^ (h >> 16)
}

// "EXIT" in a 3x5 font
const GLYPHS: [[u8; 5]; 4] = [[7, 4, 6, 4, 7], [5, 5, 2, 5, 5], [7, 2, 2, 2, 7], [7, 2, 2, 2, 2]];

fn make_textures() -> Vec<Vec<u32>> {
    (0..11)
        .map(|k| {
            let mut t = vec![0u32; T * T];
            for y in 0..T as i32 {
                for x in 0..T as i32 {
                    t[y as usize * T + x as usize] = texel(k, x, y);
                }
            }
            t
        })
        .collect()
}

fn door_texel(x: i32, y: i32, n: i32, band: u32) -> u32 {
    if x < 2 || x > 61 {
        return c3(60, 62, 70);
    }
    if (26..38).contains(&y) {
        if band == 0 {
            return if ((x + y) / 4) % 2 == 0 { c3(220, 180, 40) } else { c3(30, 30, 32) };
        }
        return add(band, n / 2 + if y == 26 || y == 37 { -40 } else { 0 });
    }
    if band != 0 && (8..14).contains(&y) && (27..37).contains(&x) {
        return add(band, 60);
    }
    match y % 12 {
        0 => c3(80, 84, 92),
        1 => c3(150, 154, 164),
        _ => add(c3(118, 122, 132), n),
    }
}

fn texel(k: usize, x: i32, y: i32) -> u32 {
    let n = (hash(x as u32, y as u32, k as u32) & 15) as i32 - 8;
    match k {
        0 => {
            let (px, py) = (x % 32, y % 32);
            if (44..48).contains(&y) {
                return if (x / 4) % 3 == 0 { c3(90, 220, 255) } else { c3(30, 56, 66) };
            }
            let c = if px == 0 || py == 0 {
                c3(40, 44, 52)
            } else if px == 1 || py == 1 {
                c3(104, 112, 128)
            } else if (px == 4 || px == 27) && (py == 4 || py == 27) {
                c3(160, 166, 178)
            } else {
                c3(72, 80, 94)
            };
            add(c, n)
        }
        1 => {
            let row = y / 8;
            let off = if row % 2 == 0 { 0 } else { 8 };
            let bx = (x + off) / 16;
            if y % 8 == 7 || (x + off) % 16 == 15 {
                add(c3(58, 54, 50), n / 2)
            } else {
                let v = (hash(bx as u32, row as u32, 77) % 24) as i32;
                add(c3(100 + v, 92 + v, 82 + v), n)
            }
        }
        2 => {
            if y >= 54 {
                return if ((x + y) / 6) % 2 == 0 { c3(220, 180, 30) } else { c3(34, 34, 36) };
            }
            if y % 32 == 0 || y == 53 {
                return c3(50, 52, 58);
            }
            if x % 16 == 8 && y % 32 == 4 {
                return c3(170, 172, 180);
            }
            add(c3(86, 90, 98), n + ((x * 7 + y * 3) % 11 == 0) as i32 * 10)
        }
        3 => {
            if x < 3 || x > 60 {
                return c3(52, 54, 60);
            }
            if y % 8 == 0 {
                return c3(16, 16, 20);
            }
            if y % 8 == 3 && x >= 6 && x < 32 && x % 4 == 2 {
                return match hash(x as u32 / 4, y as u32 / 8, 9) % 5 {
                    0 => c3(60, 255, 110),
                    1 => c3(80, 160, 255),
                    2 => c3(255, 70, 60),
                    _ => c3(24, 40, 30),
                };
            }
            if x > 36 && x < 58 && x % 3 == 0 && (2..6).contains(&(y % 8)) {
                return c3(10, 10, 12);
            }
            add(c3(32, 34, 40), n / 2)
        }
        4 => door_texel(x, y, n, 0),
        5 => door_texel(x, y, n, c3(200, 40, 40)),
        6 => door_texel(x, y, n, c3(40, 90, 220)),
        7 => {
            if (10..34).contains(&y) && (6..58).contains(&x) {
                // the screen, with EXIT on it
                let (gx, gy) = (x - 9, y - 16);
                if gy >= 0 && gy < 10 && gx >= 0 && gx < 48 {
                    let (letter, lx) = (gx / 12, (gx % 12) / 3);
                    if letter < 4 && lx < 3 && GLYPHS[letter as usize][(gy / 2) as usize] & (4 >> lx) != 0 {
                        return c3(90, 255, 130);
                    }
                }
                return add(c3(12, 44, 24), n / 3);
            }
            if (40..58).contains(&y) && (27..37).contains(&x) {
                return if y < 45 { c3(230, 60, 50) } else { c3(70, 70, 76) };
            }
            texel(0, x, y)
        }
        8 => {
            if x % 16 == 0 || y % 16 == 0 {
                return c3(28, 29, 32);
            }
            let stain = hash(x as u32 / 16, y as u32 / 16, 5) % 7 == 0;
            add(c3(56, 58, 62), n - if stain { 12 } else { 0 })
        }
        9 => {
            if (24..40).contains(&x) && (24..40).contains(&y) {
                return if x == 24 || x == 39 || y == 24 || y == 39 { c3(150, 150, 140) } else { c3(235, 235, 215) };
            }
            if x % 32 == 0 || y % 32 == 0 {
                return c3(30, 32, 36);
            }
            add(c3(46, 48, 54), n / 2)
        }
        _ => {
            if (y / 8) % 2 == 0 && (x + y) % 16 < 8 {
                c3(210, 170, 40)
            } else {
                add(c3(70, 72, 80), n)
            }
        }
    }
}

struct Img {
    w: i32,
    h: i32,
    px: Vec<u32>,
}

impl Img {
    fn new(w: i32, h: i32) -> Img {
        Img { w, h, px: vec![0; (w * h) as usize] }
    }
    fn put(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = c.max(1);
        }
    }
    fn erase(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for yy in y.max(0)..(y + h).min(self.h) {
            for xx in x.max(0)..(x + w).min(self.w) {
                self.px[(yy * self.w + xx) as usize] = 0;
            }
        }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.put(xx, yy, c);
            }
        }
    }
    /// A box lit from the left.
    fn boxs(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for xx in x..x + w {
            let f = 310 - (xx - x) * 150 / w.max(1);
            for yy in y..y + h {
                let edge = if yy == y { 30 } else { 0 };
                self.put(xx, yy, shade(c, (f + edge) as u32));
            }
        }
    }
    fn disc(&mut self, cx: i32, cy: i32, r: i32, c: u32) {
        for yy in -r..=r {
            for xx in -r..=r {
                if xx * xx + yy * yy <= r * r {
                    self.put(cx + xx, cy + yy, c);
                }
            }
        }
    }
    /// A sphere lit from the upper left.
    fn ball(&mut self, cx: i32, cy: i32, r: i32, c: u32) {
        for yy in -r..=r {
            for xx in -r..=r {
                if xx * xx + yy * yy <= r * r {
                    let (lx, ly) = (xx + r / 2, yy + r / 2);
                    let l = 330 - (lx * lx + ly * ly) * 220 / (2 * r * r).max(1);
                    self.put(cx + xx, cy + yy, shade(c, l.clamp(70, 340) as u32));
                }
            }
        }
    }
    fn ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, c: u32) {
        for yy in -ry..=ry {
            for xx in -rx..=rx {
                if xx * xx * ry * ry + yy * yy * rx * rx <= rx * rx * ry * ry {
                    self.put(cx + xx, cy + yy, c);
                }
            }
        }
    }
    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, t: i32, c: u32) {
        let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for i in 0..=n {
            let (x, y) = (x0 + (x1 - x0) * i / n, y0 + (y1 - y0) * i / n);
            self.rect(x - t / 2, y - t / 2, t, t, c);
        }
    }
    /// A soft glow: brighter towards the middle.
    fn glow(&mut self, cx: i32, cy: i32, r: i32, c: u32) {
        for yy in -r..=r {
            for xx in -r..=r {
                let d = sqrtf((xx * xx + yy * yy) as f32);
                if d <= r as f32 {
                    let f = 1.0 - d / r as f32;
                    let (x, y) = (cx + xx, cy + yy);
                    if x < 0 || y < 0 || x >= self.w || y >= self.h {
                        continue;
                    }
                    let old = self.px[(y * self.w + x) as usize];
                    let core = mix(c, 0xffffff, (f * f * 200.0) as u32);
                    let v = if old == 0 { shade(core, (f * 300.0) as u32 + 40) } else { mix(old, core, (f * 255.0) as u32) };
                    if old != 0 || f > 0.15 {
                        self.put(x, y, v);
                    }
                }
            }
        }
    }
    fn tinted(&self, c: u32, t: u32) -> Img {
        let px = self.px.iter().map(|&v| if v == 0 { 0 } else { mix(v, c, t).max(1) }).collect();
        Img { w: self.w, h: self.h, px }
    }
}

fn grunt(f: usize) -> Img {
    let mut m = Img::new(64, 64);
    let body = c3(70, 82, 104);
    let dark = c3(40, 46, 60);
    let visor = c3(255, 50, 40);
    if f == 4 {
        m.rect(4, 60, 56, 3, c3(26, 26, 30));
        m.boxs(10, 51, 36, 10, body);
        m.ball(50, 55, 7, c3(92, 102, 124));
        m.rect(46, 53, 8, 2, c3(120, 30, 30));
        m.rect(14, 58, 26, 4, dark);
        m.disc(28, 50, 2, c3(255, 200, 80));
        m.disc(40, 48, 1, c3(255, 240, 160));
        return m;
    }
    let (l1, l2) = if f == 1 { (4, -4) } else { (0, 0) };
    m.boxs(24, 44 + l1.max(0), 7, 20 - l1.abs(), dark);
    m.boxs(34, 44 + l2.max(0), 7, 20 - l2.abs(), dark);
    m.rect(22, 61, 10, 3, c3(28, 28, 34));
    m.rect(33, 61, 10, 3, c3(28, 28, 34));
    m.boxs(20, 22, 25, 24, body);
    m.boxs(25, 26, 15, 10, c3(104, 116, 140));
    m.rect(20, 42, 25, 3, dark);
    m.rect(31, 42, 4, 3, c3(200, 170, 60));
    m.boxs(14, 23, 6, 20, body);
    m.ball(16, 44, 3, dark);
    if f == 2 {
        m.boxs(43, 24, 7, 10, body);
        m.boxs(36, 29, 24, 6, c3(52, 52, 58));
        m.glow(61, 32, 7, c3(255, 230, 140));
    } else {
        m.boxs(44, 23, 6, 18, body);
        m.boxs(40, 36, 18, 5, c3(52, 52, 58));
    }
    m.ball(32, 14, 9, c3(92, 102, 124));
    m.rect(25, 12, 15, 4, visor);
    m.rect(25, 12, 15, 1, c3(255, 170, 160));
    m.rect(38, 1, 1, 6, dark);
    m.put(38, 0, visor);
    if f == 3 {
        m = m.tinted(0xffffff, 120);
    }
    m
}

fn drone(f: usize) -> Img {
    let mut m = Img::new(64, 64);
    let shell = c3(118, 96, 142);
    let dark = c3(44, 36, 52);
    if f == 4 {
        m.rect(6, 61, 52, 3, c3(24, 22, 26));
        m.ball(24, 56, 8, shell);
        m.erase(16, 44, 18, 8);
        m.ball(42, 58, 6, shell);
        m.disc(30, 58, 3, c3(255, 140, 40));
        m.disc(36, 52, 1, c3(255, 220, 120));
        return m;
    }
    m.rect(8, 27, 12, 4, dark);
    m.rect(44, 27, 12, 4, dark);
    m.rect(30, 4, 4, 10, dark);
    if f == 1 {
        m.rect(24, 3, 16, 2, c3(160, 160, 170));
    } else {
        m.rect(16, 3, 32, 2, c3(160, 160, 170));
    }
    m.ball(32, 30, 18, shell);
    for x in 14..51 {
        m.put(x, 34, dark);
    }
    m.disc(32, 30, 9, c3(30, 18, 26));
    m.ball(32, 30, if f == 1 { 5 } else { 6 }, c3(255, 140, 40));
    if f == 2 {
        m.glow(32, 30, 14, c3(255, 210, 110));
    }
    if f == 3 {
        m = m.tinted(0xffffff, 120);
    }
    m
}

fn brute(f: usize) -> Img {
    let mut m = Img::new(64, 64);
    let hide = c3(84, 96, 62);
    let dark = c3(46, 52, 34);
    let claw = c3(210, 210, 196);
    if f == 4 {
        m.rect(2, 60, 60, 4, c3(24, 26, 20));
        m.boxs(6, 48, 44, 13, hide);
        m.ball(52, 52, 8, c3(70, 80, 52));
        m.line(10, 46, 4, 40, 2, claw);
        m.disc(30, 46, 2, c3(255, 200, 80));
        return m;
    }
    let (l1, l2) = if f == 1 { (3, -3) } else { (0, 0) };
    m.boxs(18, 48 + l1.max(0), 11, 16 - l1.abs(), dark);
    m.boxs(36, 48 + l2.max(0), 11, 16 - l2.abs(), dark);
    m.boxs(12, 16, 40, 34, hide);
    m.boxs(22, 26, 20, 16, c3(112, 126, 82));
    m.ball(13, 19, 8, hide);
    m.ball(51, 19, 8, hide);
    if f == 2 {
        m.boxs(1, 0, 9, 20, hide);
        m.boxs(54, 0, 9, 20, hide);
        for k in 0..3 {
            m.line(2 + k * 3, 2, k * 4 - 2, -4, 2, claw);
            m.line(55 + k * 3, 2, 54 + k * 4, -4, 2, claw);
        }
    } else {
        m.boxs(1, 20, 10, 30, hide);
        m.boxs(53, 20, 10, 30, hide);
        for k in 0..3 {
            m.line(2 + k * 3, 50, k * 4, 58, 2, claw);
            m.line(54 + k * 3, 50, 54 + k * 4, 58, 2, claw);
        }
    }
    m.ball(32, 12, 8, c3(70, 80, 52));
    m.rect(27, 10, 4, 3, c3(140, 255, 90));
    m.rect(34, 10, 4, 3, c3(140, 255, 90));
    m.rect(26, 16, 12, 2, c3(30, 30, 24));
    if f == 3 {
        m = m.tinted(0xffffff, 120);
    }
    m
}

fn make_sprites() -> Vec<Img> {
    let mut v = Vec::new();
    for f in 0..5 {
        v.push(grunt(f));
    }
    for f in 0..5 {
        v.push(drone(f));
    }
    for f in 0..5 {
        v.push(brute(f));
    }
    let grey = c3(150, 150, 160);
    let dark = c3(36, 36, 40);
    let white = c3(236, 236, 232);
    let red = c3(210, 40, 40);
    // stim
    let mut m = Img::new(32, 32);
    m.boxs(11, 12, 10, 20, c3(60, 170, 90));
    m.rect(12, 8, 8, 4, grey);
    m.rect(15, 17, 2, 8, white);
    m.rect(12, 20, 8, 2, white);
    v.push(m);
    // medkit
    let mut m = Img::new(32, 32);
    m.boxs(3, 13, 26, 19, white);
    m.rect(14, 16, 4, 13, red);
    m.rect(9, 20, 14, 4, red);
    m.rect(12, 9, 8, 4, grey);
    v.push(m);
    // energy clip
    let mut m = Img::new(32, 32);
    m.boxs(9, 14, 14, 18, c3(200, 170, 40));
    m.rect(9, 20, 14, 2, c3(120, 100, 30));
    m.rect(11, 10, 10, 4, c3(90, 220, 255));
    v.push(m);
    // shells
    let mut m = Img::new(32, 32);
    for i in 0..4 {
        m.boxs(5 + i * 6, 12, 5, 14, c3(200, 40, 40));
        m.rect(5 + i * 6, 26, 5, 6, c3(210, 170, 60));
    }
    v.push(m);
    // cells
    let mut m = Img::new(32, 32);
    m.boxs(5, 14, 20, 18, c3(40, 60, 70));
    m.rect(9, 18, 12, 10, c3(80, 240, 255));
    m.rect(25, 20, 3, 6, grey);
    v.push(m);
    // armor
    let mut m = Img::new(32, 32);
    m.boxs(5, 8, 22, 24, c3(60, 150, 70));
    m.erase(12, 8, 8, 6);
    m.rect(5, 18, 22, 2, c3(40, 100, 50));
    m.rect(14, 22, 4, 4, c3(200, 200, 90));
    v.push(m);
    // keycards
    for c in [c3(210, 40, 40), c3(40, 100, 230)] {
        let mut m = Img::new(32, 32);
        m.boxs(5, 14, 22, 16, c);
        m.rect(5, 18, 22, 3, white);
        m.rect(8, 23, 6, 4, c3(220, 190, 80));
        v.push(m);
    }
    // scattergun
    let mut m = Img::new(32, 32);
    m.boxs(1, 18, 28, 3, c3(70, 70, 76));
    m.boxs(1, 21, 28, 3, c3(60, 60, 66));
    m.boxs(20, 21, 11, 9, c3(110, 70, 40));
    m.rect(7, 24, 9, 4, c3(90, 60, 36));
    v.push(m);
    // plasma rifle
    let mut m = Img::new(32, 32);
    m.boxs(2, 15, 24, 9, c3(60, 70, 92));
    for k in 0..4 {
        m.rect(5 + k * 5, 16, 2, 7, c3(90, 230, 255));
    }
    m.boxs(17, 23, 6, 8, c3(50, 54, 66));
    m.rect(0, 18, 3, 3, c3(160, 240, 255));
    v.push(m);
    // lamp
    let mut m = Img::new(32, 64);
    m.boxs(14, 16, 4, 44, c3(80, 80, 92));
    m.boxs(8, 58, 16, 6, c3(60, 60, 70));
    m.glow(16, 10, 10, c3(255, 240, 190));
    m.ball(16, 10, 5, c3(255, 252, 230));
    v.push(m);
    // barrel
    let mut m = Img::new(32, 48);
    m.boxs(5, 8, 22, 40, c3(72, 112, 62));
    m.rect(5, 14, 22, 2, dark);
    m.rect(5, 40, 22, 2, dark);
    m.ellipse(16, 8, 11, 3, c3(50, 82, 42));
    m.disc(16, 27, 6, c3(230, 200, 40));
    m.disc(16, 27, 2, dark);
    v.push(m);
    // plasma ball, fireball
    let mut m = Img::new(16, 16);
    m.glow(8, 8, 8, c3(90, 220, 255));
    v.push(m);
    let mut m = Img::new(16, 16);
    m.glow(8, 8, 8, c3(255, 120, 30));
    m.disc(8, 8, 2, c3(255, 240, 160));
    v.push(m);
    // explosion, two frames
    let mut m = Img::new(32, 32);
    m.glow(16, 16, 16, c3(255, 150, 40));
    m.glow(12, 13, 8, c3(255, 230, 120));
    v.push(m);
    let mut m = Img::new(32, 32);
    m.glow(16, 16, 16, c3(170, 50, 20));
    m.glow(20, 18, 9, c3(90, 80, 76));
    v.push(m);
    // puff, spark
    let mut m = Img::new(16, 16);
    m.glow(8, 8, 6, c3(170, 170, 160));
    v.push(m);
    let mut m = Img::new(16, 16);
    m.glow(8, 8, 7, c3(255, 210, 90));
    v.push(m);
    v
}

fn make_weapons() -> Vec<Img> {
    let glove = c3(58, 58, 64);
    let steel = c3(150, 152, 162);
    let mut v = Vec::new();
    // wrench
    for f in 0..2 {
        let mut m = Img::new(96, 72);
        let (hx, hy, tx, ty) = if f == 0 { (66, 72, 46, 24) } else { (52, 72, 18, 36) };
        m.line(hx, hy, tx, ty, 9, steel);
        m.line(hx - 2, hy, tx - 2, ty, 2, c3(200, 202, 212));
        m.boxs(tx - 12, ty - 14, 24, 14, c3(170, 172, 182));
        m.erase(tx - 4, ty - 16, 8, 10);
        m.ball(hx, hy - 4, 13, glove);
        v.push(m);
    }
    // blaster
    for f in 0..2 {
        let mut m = Img::new(96, 72);
        m.boxs(38, 26, 20, 40, c3(70, 74, 86));
        m.boxs(42, 12, 12, 16, c3(52, 56, 66));
        m.rect(44, 8, 8, 4, c3(36, 36, 42));
        m.rect(46, 32, 4, 22, c3(80, 220, 255));
        m.ball(48, 66, 13, glove);
        if f == 1 {
            m.glow(48, 8, 14, c3(150, 235, 255));
        }
        v.push(m);
    }
    // scattergun
    for f in 0..2 {
        let mut m = Img::new(96, 72);
        m.boxs(30, 10, 15, 44, c3(62, 62, 68));
        m.boxs(47, 10, 15, 44, c3(62, 62, 68));
        m.disc(37, 12, 4, c3(20, 20, 22));
        m.disc(54, 12, 4, c3(20, 20, 22));
        m.boxs(26, 38, 40, 16, c3(112, 74, 42));
        m.ball(46, 64, 14, glove);
        if f == 1 {
            m.glow(46, 8, 22, c3(255, 220, 140));
        }
        v.push(m);
    }
    // plasma rifle
    for f in 0..2 {
        let mut m = Img::new(96, 72);
        m.boxs(24, 20, 48, 44, c3(60, 66, 88));
        for i in 0..4 {
            m.rect(28, 25 + i * 9, 40, 3, c3(80, 230, 255));
        }
        m.ball(48, 16, 8, c3(140, 240, 255));
        m.ball(48, 66, 13, glove);
        if f == 1 {
            m.glow(48, 12, 20, c3(120, 240, 255));
        }
        v.push(m);
    }
    v
}

// ---------------------------------------------------------------- sound

fn make_sounds() -> Vec<Vec<(i16, i16)>> {
    const R: f32 = 48000.0;
    let mut seed = 0x1234_5678u32;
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
            let att = (t / 0.003).min(1.0);
            let rel = ((len - t) / 0.01).min(1.0);
            out.push(y * amp * expf(-decay * t) * att * rel);
        }
        out
    };
    let to = |v: Vec<f32>| -> Vec<(i16, i16)> {
        v.into_iter()
            .map(|s| {
                let s = (s.clamp(-1.0, 1.0) * 32000.0) as i16;
                (s, s)
            })
            .collect()
    };
    let cat = |a: Vec<f32>, b: Vec<f32>| -> Vec<f32> { a.into_iter().chain(b).collect() };
    let mixv = |a: Vec<f32>, b: Vec<f32>| -> Vec<f32> {
        let n = a.len().max(b.len());
        (0..n).map(|i| a.get(i).copied().unwrap_or(0.0) + b.get(i).copied().unwrap_or(0.0)).collect()
    };
    let mut v = Vec::new();
    v.push(to(synth(0.13, 1400.0, 260.0, 1, 0.5, 0.22, 12.0)));
    v.push(to(synth(0.34, 1.0, 1.0, 3, 0.25, 0.6, 9.0)));
    let a = synth(0.09, 900.0, 1600.0, 0, 1.0, 0.3, 10.0);
    let b = synth(0.09, 1.0, 1.0, 3, 0.6, 0.08, 20.0);
    v.push(to(mixv(a, b)));
    v.push(to(synth(0.08, 1.0, 1.0, 3, 0.12, 0.35, 30.0)));
    v.push(to(synth(0.12, 1.0, 1.0, 3, 0.45, 0.35, 18.0)));
    let a = synth(0.28, 1.0, 1.0, 3, 0.08, 0.5, 6.0);
    let b = synth(0.28, 220.0, 90.0, 0, 1.0, 0.2, 6.0);
    v.push(to(mixv(a, b)));
    v.push(to(synth(0.18, 150.0, 90.0, 2, 0.3, 0.45, 8.0)));
    v.push(to(synth(0.45, 520.0, 60.0, 1, 0.35, 0.25, 4.0)));
    let a = synth(0.05, 880.0, 880.0, 1, 0.5, 0.18, 0.0);
    let b = synth(0.08, 1320.0, 1320.0, 1, 0.5, 0.18, 0.0);
    v.push(to(cat(a, b)));
    let a = synth(0.45, 1.0, 1.0, 3, 0.03, 0.9, 2.0);
    let b = synth(0.45, 70.0, 55.0, 2, 0.2, 0.15, 2.0);
    v.push(to(mixv(a, b)));
    v.push(to(synth(0.75, 1.0, 1.0, 3, 0.06, 1.0, 4.5)));
    let mut ex = Vec::new();
    for f in [523.25f32, 659.25, 783.99, 1046.5] {
        ex = cat(ex, synth(0.12, f, f, 1, 0.4, 0.2, 2.0));
    }
    v.push(to(ex));
    let a = synth(0.12, 220.0, 220.0, 1, 0.4, 0.2, 0.0);
    let b = synth(0.04, 1.0, 1.0, 0, 1.0, 0.0, 0.0);
    let c = synth(0.12, 196.0, 196.0, 1, 0.4, 0.2, 0.0);
    v.push(to(cat(cat(a, b), c)));
    v.push(to(synth(0.9, 300.0, 40.0, 2, 0.3, 0.45, 2.5)));
    v
}
