//! Alexi kalapüük: fisherman Ants's tasks, one at a time, in order. Each
//! done task pays kroons (sometimes bait too); the last one is the king
//! of the lake.

use super::*;

pub const EV_CATCH: u8 = 0;
pub const EV_SELL: u8 = 1;
pub const EV_BUY: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Catch,
    Sell,
    Species(usize),
    Visit(usize),
    Night,
    Kinds,
    Big(u32),
}

pub struct Task {
    pub text: &'static str,
    pub kind: Kind,
    pub goal: i32,
    pub money: i32,
    pub bait: (usize, i32),
    pub hint: &'static str,
    pub place: usize,
}

const NONE: usize = usize::MAX;

pub const TASKS: [Task; 12] = [
    Task { text: "Püüa 3 kala", kind: Kind::Catch, goal: 3, money: 10, bait: (B_WORM, 0), hint: "Mine paadisilla otsa, vaata vee poole ja hoia vasakut klahvi all, et visata. Kui kork vee alla läheb, klõpsa!", place: P_SHOP },
    Task { text: "Müü kalad Antsule", kind: Kind::Sell, goal: 1, money: 5, bait: (B_WORM, 10), hint: "Too kalad mulle poodi: vajuta minu juures E ja vali \"Müü kõik kalad\".", place: P_SHOP },
    Task { text: "Püüa ahven", kind: Kind::Species(1), goal: 1, money: 15, bait: (B_WORM, 5), hint: "Ahvenad elavad Kivisel kaldal, kaardil (Tab) idas.", place: P_ROCKS },
    Task { text: "Sõua Majakasaarele", kind: Kind::Visit(P_ISL), goal: 1, money: 20, bait: (B_CORN, 10), hint: "Paat on paadisilla kõrval: mine paadi juurde ja vajuta E. Majakas on saarel järve keskel.", place: P_ISL },
    Task { text: "Osta lant ja püüa haug", kind: Kind::Species(4), goal: 1, money: 30, bait: (B_WORM, 0), hint: "Haug ei võta ussi! Osta minult lant ja vaheta sööta Q-ga. Pilliroolahes on haugid.", place: P_BAY },
    Task { text: "Püüa linask", kind: Kind::Species(3), goal: 1, money: 25, bait: (B_PIECE, 10), hint: "Linask elab Pilliroolahes ja võtab hommikul ja õhtul ussi või maisi.", place: P_BAY },
    Task { text: "Püüa kala öösel", kind: Kind::Night, goal: 1, money: 30, bait: (B_PIECE, 10), hint: "Öösel (kella 22-st) tulevad angerjad. Laterna aitab näha.", place: NONE },
    Task { text: "Püüa 6 eri liiki kala", kind: Kind::Kinds, goal: 6, money: 50, bait: (B_WORM, 0), hint: "Vaata kalaraamatut (K): seal on iga kala kohta näpunäide.", place: NONE },
    Task { text: "Püüa üle 5 kg kala", kind: Kind::Big(5), goal: 1, money: 60, bait: (B_WORM, 0), hint: "Suured haugid ja sägad tõmbavad kõvasti: osta tugevam tamiil ja ritv.", place: NONE },
    Task { text: "Püüa forell Jõesuudmest", kind: Kind::Species(7), goal: 1, money: 50, bait: (B_WORM, 0), hint: "Forell elab jões, mis tuleb idast järve. Püüa päeval.", place: P_RIVER },
    Task { text: "Püüa kuldkala", kind: Kind::Species(9), goal: 1, money: 100, bait: (B_WORM, 0), hint: "Kuldkala on muinasjutukala: ta näkkab ainult päikeseloojangul (18-22) maisiterale.", place: NONE },
    Task { text: "Püüa Vana Säga", kind: Kind::Species(BOSS), goal: 1, money: 500, bait: (B_WORM, 0), hint: "Järve kuningas elab Sügava augu põhjas. Öösel, kalatükiga. Ilma meriritva, punutud nööri ja piduriga rullita ära proovigi!", place: P_HOLE },
];

impl Lake {
    pub(super) fn task_event(&mut self, ev: u8, a: usize, w: f32, night: bool) {
        let Some(t) = TASKS.get(self.task) else { return };
        let hit = match (t.kind, ev) {
            (Kind::Catch, EV_CATCH) => a != JUNK,
            (Kind::Sell, EV_SELL) => true,
            (Kind::Species(s), EV_CATCH) => a == s,
            (Kind::Night, EV_CATCH) => night && a != JUNK,
            (Kind::Big(kg), EV_CATCH) => a != JUNK && w >= kg as f32,
            _ => false,
        };
        if hit {
            self.task_n += 1;
            if self.task_n >= t.goal {
                self.task_done();
            }
        }
    }

    pub(super) fn task_check(&mut self) {
        let Some(t) = TASKS.get(self.task) else { return };
        let done = match t.kind {
            Kind::Visit(p) => {
                let (x, z) = if self.in_boat { (self.bx, self.bz) } else { (self.x, self.z) };
                self.w.near_place(p, x, z, 32.0)
            }
            Kind::Kinds => (0..NBOOK).filter(|i| self.book[*i].0 > 0).count() as i32 >= t.goal,
            _ => false,
        };
        if done {
            self.task_done();
        }
    }

    pub(super) fn task_done(&mut self) {
        let Some(t) = TASKS.get(self.task) else { return };
        self.money += t.money;
        if t.bait.1 > 0 {
            self.bait[t.bait.0] += t.bait.1;
        }
        let mut m = format!("Ülesanne tehtud: {}! Ants maksab {} kr", t.text, t.money);
        if t.bait.1 > 0 {
            m += &format!(" ja annab {} tk sööta ({})", t.bait.1, BAIT_NAMES[t.bait.0].to_lowercase());
        }
        m += ".";
        self.task += 1;
        self.task_n = 0;
        self.say(&m);
        self.sfx(sound::TASK);
    }

    pub(super) fn task_line(&self) -> Option<String> {
        let t = TASKS.get(self.task)?;
        Some(if t.goal > 1 { format!("{}  ({}/{})", t.text, self.task_n.min(t.goal), t.goal) } else { String::from(t.text) })
    }

    pub(super) fn task_hint(&self) -> String {
        match TASKS.get(self.task) {
            Some(t) => format!("Ants: \"{}\"", t.hint),
            None => String::from("Ants: \"Sa oled järve kuningas! Püüa edasi, ma ostan kõik kalad.\""),
        }
    }

    pub(super) fn task_place(&self) -> Option<usize> {
        let t = TASKS.get(self.task)?;
        if t.place == NONE {
            None
        } else {
            Some(t.place)
        }
    }
}
