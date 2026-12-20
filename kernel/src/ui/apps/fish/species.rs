//! Alexi kalapüük: the kinds of fish, where and when they bite, and what
//! they are worth.

use super::mesh::Look;

// hours
pub const H_DAWN: u8 = 1;
pub const H_DAY: u8 = 2;
pub const H_DUSK: u8 = 4;
pub const H_NIGHT: u8 = 8;
pub const H_ALL: u8 = 15;

// baits
pub const B_WORM: usize = 0;
pub const B_CORN: usize = 1;
pub const B_PIECE: usize = 2;
pub const B_LURE: usize = 3;
pub const B_WOBBLER: usize = 4;
pub const NB: usize = 5;
pub const BAIT_NAMES: [&str; NB] = ["Vihmauss", "Maisitera", "Kalatükk", "Lant", "Vobler"];
/// Lures stay on the line (lost only when the line breaks).
pub const LURE: [bool; NB] = [false, false, false, true, true];

// favourite places
pub const AT_ANY: u8 = 0;
pub const AT_REEDS: u8 = 1;
pub const AT_ROCKS: u8 = 2;
pub const AT_HOLE: u8 = 3;
pub const AT_RIVER: u8 = 4;

pub struct Sp {
    pub name: &'static str,
    /// smallest, usual, biggest (kg)
    pub w: (f32, f32, f32),
    /// kroons a kilogram (or a fixed price when `fixed`)
    pub price: f32,
    pub fixed: bool,
    /// depth range (m)
    pub depth: (f32, f32),
    pub hours: u8,
    /// bit per bait
    pub baits: u8,
    pub rare: f32,
    /// how hard it pulls for its weight
    pub fight: f32,
    /// length (m) of a 1 kg fish; length grows with the cube root
    pub kl: f32,
    pub at: u8,
    pub at_k: f32,
    pub look: Look,
    pub tip: &'static str,
}

const fn bait(b: &[usize]) -> u8 {
    let mut m = 0u8;
    let mut i = 0;
    while i < b.len() {
        m |= 1 << b[i];
        i += 1;
    }
    m
}

pub const BOSS: usize = 10;
pub const JUNK: usize = 11;
/// Kinds in the fish book (not the boot).
pub const NBOOK: usize = 11;

pub const SPECIES: [Sp; 12] = [
    Sp {
        name: "Särg",
        w: (0.05, 0.18, 0.6),
        price: 14.0,
        fixed: false,
        depth: (0.4, 5.0),
        hours: H_DAWN | H_DAY | H_DUSK,
        baits: bait(&[B_WORM, B_CORN]),
        rare: 10.0,
        fight: 0.6,
        kl: 0.38,
        at: AT_REEDS,
        at_k: 1.5,
        look: Look { back: 0x3a4a52, side: 0xc8ccd0, belly: 0xf0f0f0, fin: 0xd04a30, pat: 8, hgt: 0.3, wid: 0.12 },
        tip: "Särg võtab ussi ja maisi madalas vees, eriti pilliroo juures.",
    },
    Sp {
        name: "Ahven",
        w: (0.06, 0.25, 1.6),
        price: 18.0,
        fixed: false,
        depth: (0.5, 8.0),
        hours: H_DAWN | H_DAY | H_DUSK,
        baits: bait(&[B_WORM, B_LURE]),
        rare: 9.0,
        fight: 0.9,
        kl: 0.36,
        at: AT_ROCKS,
        at_k: 2.2,
        look: Look { back: 0x3a5a2a, side: 0xa8b860, belly: 0xe8e8d0, fin: 0xe05a28, pat: 1, hgt: 0.32, wid: 0.14 },
        tip: "Ahven armastab kive ja lanti. Kivine kallas on hea koht.",
    },
    Sp {
        name: "Latikas",
        w: (0.4, 1.4, 5.0),
        price: 10.0,
        fixed: false,
        depth: (2.5, 10.0),
        hours: H_DAWN | H_DUSK | H_NIGHT,
        baits: bait(&[B_WORM, B_CORN]),
        rare: 5.0,
        fight: 1.0,
        kl: 0.36,
        at: AT_ANY,
        at_k: 1.0,
        look: Look { back: 0x4a4a3a, side: 0xb0a070, belly: 0xd8d0b0, fin: 0x5a5040, pat: 0, hgt: 0.42, wid: 0.1 },
        tip: "Latikas elab sügavamas vees ja tuleb hommikul ja õhtul maisi peale.",
    },
    Sp {
        name: "Linask",
        w: (0.3, 1.0, 3.5),
        price: 16.0,
        fixed: false,
        depth: (0.4, 3.0),
        hours: H_DAWN | H_DUSK,
        baits: bait(&[B_WORM, B_CORN]),
        rare: 3.0,
        fight: 1.3,
        kl: 0.34,
        at: AT_REEDS,
        at_k: 3.5,
        look: Look { back: 0x2a3a1a, side: 0x6a7a3a, belly: 0xa0a060, fin: 0x3a4020, pat: 7, hgt: 0.3, wid: 0.16 },
        tip: "Linask peidab end pilliroolahes. Proovi hommikul või õhtul.",
    },
    Sp {
        name: "Haug",
        w: (0.6, 2.5, 14.0),
        price: 12.0,
        fixed: false,
        depth: (0.5, 6.0),
        hours: H_DAWN | H_DAY | H_DUSK,
        baits: bait(&[B_LURE, B_WOBBLER]),
        rare: 5.0,
        fight: 1.6,
        kl: 0.48,
        at: AT_REEDS,
        at_k: 2.0,
        look: Look { back: 0x2a4a2a, side: 0x5a7a3a, belly: 0xe8e8d0, fin: 0x8a6a30, pat: 2, hgt: 0.17, wid: 0.12 },
        tip: "Haug on kiskja: ta võtab ainult lanti või voblerit.",
    },
    Sp {
        name: "Koha",
        w: (0.6, 2.0, 9.0),
        price: 22.0,
        fixed: false,
        depth: (4.0, 14.0),
        hours: H_DAWN | H_DUSK | H_NIGHT,
        baits: bait(&[B_LURE, B_WOBBLER, B_PIECE]),
        rare: 3.0,
        fight: 1.4,
        kl: 0.44,
        at: AT_HOLE,
        at_k: 2.0,
        look: Look { back: 0x4a5048, side: 0x9aa098, belly: 0xe8e8e0, fin: 0x606860, pat: 1, hgt: 0.22, wid: 0.13 },
        tip: "Koha ujub sügavas vees ja sööb õhtuhämaruses.",
    },
    Sp {
        name: "Angerjas",
        w: (0.3, 0.9, 3.0),
        price: 34.0,
        fixed: false,
        depth: (1.0, 12.0),
        hours: H_NIGHT,
        baits: bait(&[B_WORM, B_PIECE]),
        rare: 3.0,
        fight: 1.5,
        kl: 0.8,
        at: AT_ANY,
        at_k: 1.0,
        look: Look { back: 0x2a2a1a, side: 0x5a5a3a, belly: 0xb0a878, fin: 0x3a3a28, pat: 3, hgt: 0.07, wid: 0.06 },
        tip: "Angerjas tuleb välja ainult öösel.",
    },
    Sp {
        name: "Forell",
        w: (0.4, 1.2, 5.0),
        price: 28.0,
        fixed: false,
        depth: (0.3, 4.0),
        hours: H_DAWN | H_DAY,
        baits: bait(&[B_WORM, B_LURE, B_WOBBLER]),
        rare: 0.4,
        fight: 1.7,
        kl: 0.42,
        at: AT_RIVER,
        at_k: 18.0,
        look: Look { back: 0x3a5a4a, side: 0xb8c0a8, belly: 0xf0e8e0, fin: 0x8a8a70, pat: 6, hgt: 0.24, wid: 0.13 },
        tip: "Forell elab jões: püüa Jõesuudmes.",
    },
    Sp {
        name: "Säga",
        w: (3.0, 9.0, 35.0),
        price: 8.0,
        fixed: false,
        depth: (6.0, 30.0),
        hours: H_DUSK | H_NIGHT,
        baits: bait(&[B_PIECE, B_WOBBLER]),
        rare: 1.0,
        fight: 2.1,
        kl: 0.5,
        at: AT_HOLE,
        at_k: 3.0,
        look: Look { back: 0x2a2a26, side: 0x5a5a4a, belly: 0xb8b098, fin: 0x30302a, pat: 4, hgt: 0.18, wid: 0.2 },
        tip: "Säga on suur ja elab Sügavas augus. Öösel võtab kalatüki.",
    },
    Sp {
        name: "Kuldkala",
        w: (0.3, 0.5, 0.9),
        price: 300.0,
        fixed: true,
        depth: (0.3, 4.0),
        hours: H_DUSK,
        baits: bait(&[B_CORN]),
        rare: 0.35,
        fight: 0.8,
        kl: 0.3,
        at: AT_ANY,
        at_k: 1.0,
        look: Look { back: 0xd08010, side: 0xffc020, belly: 0xfff0a0, fin: 0xff9020, pat: 5, hgt: 0.36, wid: 0.15 },
        tip: "Kuldkala on haruldane: ta näkkab ainult loojangul maisiterale.",
    },
    Sp {
        name: "Vana Säga",
        w: (55.0, 68.0, 85.0),
        price: 1000.0,
        fixed: true,
        depth: (11.0, 40.0),
        hours: H_NIGHT,
        baits: bait(&[B_PIECE]),
        rare: 0.0,
        fight: 2.6,
        kl: 0.5,
        at: AT_HOLE,
        at_k: 1.0,
        look: Look { back: 0x1a1a18, side: 0x3a3a30, belly: 0x9a9080, fin: 0x202018, pat: 4, hgt: 0.17, wid: 0.21 },
        tip: "Järve kuningas elab Sügava augu põhjas. Öösel, kalatükiga, tugeva ritva ja nööriga...",
    },
    Sp {
        name: "Vana saabas",
        w: (0.8, 0.9, 1.0),
        price: 0.0,
        fixed: true,
        depth: (0.5, 40.0),
        hours: H_ALL,
        baits: bait(&[B_WORM, B_CORN, B_PIECE]),
        rare: 0.5,
        fight: 0.3,
        kl: 0.3,
        at: AT_ANY,
        at_k: 1.0,
        look: Look { back: 0, side: 0, belly: 0, fin: 0, pat: 9, hgt: 0.3, wid: 0.2 },
        tip: "",
    },
];

/// What a caught fish is worth.
pub fn value(sp: usize, w: f32) -> i32 {
    let s = &SPECIES[sp];
    if s.fixed {
        s.price as i32
    } else {
        ((w * s.price) as i32).max(1)
    }
}

/// Its length in metres.
pub fn length(sp: usize, w: f32) -> f32 {
    if sp == JUNK {
        return 0.32;
    }
    SPECIES[sp].kl * libm::cbrtf(w)
}

/// The hour (0..24) of a time of day 0..1 (0 is 6 in the morning).
pub fn hour(tod: f32) -> f32 {
    (6.0 + tod * 24.0) % 24.0
}

pub fn hour_bit(tod: f32) -> u8 {
    let h = hour(tod);
    if (4.0..8.0).contains(&h) {
        H_DAWN
    } else if (8.0..18.0).contains(&h) {
        H_DAY
    } else if (18.0..22.0).contains(&h) {
        H_DUSK
    } else {
        H_NIGHT
    }
}

// the gear
pub const ROD_NAMES: [&str; 4] = ["Bambusritv", "Klaaskiudritv", "Süsinikritv", "Meriritv"];
pub const ROD_RANGE: [f32; 4] = [16.0, 24.0, 32.0, 42.0];
pub const ROD_K: [f32; 4] = [1.0, 1.4, 2.0, 3.5];
pub const REEL_NAMES: [&str; 3] = ["Lihtne rull", "Kiire rull", "Piduriga rull"];
pub const REEL_SPEED: [f32; 3] = [1.0, 1.6, 1.6];
pub const LINE_KG: [f32; 4] = [3.0, 6.0, 12.0, 25.0];
pub const LINE_NAMES: [&str; 4] = ["Tamiil 3 kg", "Tamiil 6 kg", "Tamiil 12 kg", "Punutud nöör 25 kg"];
pub const COOLER: [usize; 3] = [8, 16, 30];
/// How far out the line may run before it is all off the reel.
pub const SPOOL: f32 = 90.0;
