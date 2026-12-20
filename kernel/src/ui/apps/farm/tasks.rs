//! Alexi talu: the neighbour Malle's tasks. One at a time, in order: each
//! teaches a part of the game (water, feed, sell, sow, build, the tower,
//! the night, the smith, the blood moon) and pays a reward when done; the
//! last one is the dark stone. Talking to Malle tells how to do the
//! current one.

use super::world::*;
use super::*;
use alloc::format;
use alloc::string::String;

pub const TALK: u8 = 0;
pub const WATER: u8 = 1;
pub const FEED: u8 = 2;
pub const COLLECT: u8 = 3;
pub const SELL: u8 = 4;
pub const PLANT: u8 = 5;
pub const BUILD: u8 = 6;
pub const TOWER_UP: u8 = 7;
pub const KILL: u8 = 8;
pub const HARVEST: u8 = 9;
pub const SHOTGUN: u8 = 10;
pub const SMITH: u8 = 11;
pub const SKIN: u8 = 12;
pub const BOSS: u8 = 13;
pub const DYNAMITE: u8 = 14;
pub const WIN: u8 = 15;

pub struct Task {
    pub text: &'static str,
    pub kind: u8,
    pub goal: i32,
    pub money: i32,
    /// an item as a reward (inventory slot, how many; NI: none)
    pub item: (usize, i32),
    /// what Malle says about it
    pub hint: &'static str,
    /// where it happens (a zone, marked on the map)
    pub place: usize,
}

const NONE: (usize, i32) = (NI, 0);
const NOWHERE: usize = usize::MAX;

pub const TASKS: [Task; 16] = [
    Task { text: "Räägi naabrinaise Mallega", kind: TALK, goal: 1, money: 10, item: NONE, hint: "Tere, Alex! Mina olen Malle, su naaber. Mul on sulle tööd: iga tehtud töö eest saad tasu.", place: NEIGHBOUR },
    Task { text: "Vala kaevuvett künasse 3 korda", kind: WATER, goal: 3, money: 15, item: NONE, hint: "Täida ämber kaevu juures (E) ja vala vesi karjamaa künasse.", place: 1 },
    Task { text: "Sööda loomi või täida sõime 3 korda", kind: FEED, goal: 3, money: 15, item: NONE, hint: "Vali söödakott (4) ja anna sööta loomale või pane sõime.", place: 3 },
    Task { text: "Korja loomadelt 5 toodet", kind: COLLECT, goal: 5, money: 20, item: NONE, hint: "Hommikul annavad hästi toidetud loomad piima, mune ja villa. Mine looma juurde ja vajuta E.", place: 3 },
    Task { text: "Müü poes tooteid 30 kr eest", kind: SELL, goal: 30, money: 20, item: NONE, hint: "Poodnik Mart ostab piima, mune ja villa. Poes vajuta M.", place: SHOP },
    Task { text: "Külva põllule 6 nisuseemet", kind: PLANT, goal: 6, money: 15, item: (I_SEEDS, 6), hint: "Põld on kodust lõunas. Vali seemned (8) ja klõpsa põllul. Kasta ämbriga, siis kasvab nisu kiiremini.", place: FIELD },
    Task { text: "Ehita 10 plokki (aiad, seinad, uksed)", kind: BUILD, goal: 10, money: 10, item: (I_FENCE, 8), hint: "Vali ehitus (5), Q vahetab plokki, parem klõps paneb maha. Tee loomadele kindel aed!", place: NOWHERE },
    Task { text: "Roni vahitorni", kind: TOWER_UP, goal: 1, money: 0, item: (I_BULLETS, 20), hint: "Vahitorn on karjamaast idas. Mine redeli juurde ja hoia W. Ülevalt on hea koletisi lasta.", place: TOWER },
    Task { text: "Alista 10 koletist", kind: KILL, goal: 10, money: 40, item: NONE, hint: "Öösel tulevad koletised vanast majast, hiljem ka kalmistult. Tulista neid enne, kui nad loomadeni jõuavad.", place: OLD_HOUSE },
    Task { text: "Lõika põllult 6 küpset nisu", kind: HARVEST, goal: 6, money: 20, item: (I_FEED, 4), hint: "Küps nisu on kuldkollane. Vajuta selle peal E: saad sööta ja seemneid.", place: FIELD },
    Task { text: "Leia jahimehe haavlipüss", kind: SHOTGUN, goal: 1, money: 0, item: (I_SHELLS, 10), hint: "Jahimees elas idas metsa ääres. Tema kirst on vist veel alles.", place: HUNTER },
    Task { text: "Osta sepp Priidult täiendus", kind: SMITH, goal: 1, money: 30, item: NONE, hint: "Sepikoda on teeristi juures. Priidu teeb relvad tugevamaks ja müüb raudaedu ja karupüüniseid.", place: SMITHY },
    Task { text: "Alista 3 skinwalkerit", kind: SKIN, goal: 3, money: 60, item: NONE, hint: "Skinwalkerid hüppavad üle aia. Vahel peidab üks end hämaras lambana: loe lambad enne ukse sulgemist üle!", place: NOWHERE },
    Task { text: "Alista verekuu ööl Hiidzombi", kind: BOSS, goal: 1, money: 100, item: NONE, hint: "Igal viiendal ööl tõuseb verekuu ja tuleb Hiidzombi. Pane teele karupüüniseid ja ehita raudaed!", place: NOWHERE },
    Task { text: "Osta poest dünamiit", kind: DYNAMITE, goal: 1, money: 0, item: NONE, hint: "Dünamiit maksab 400 kr. Kogu raha: müü tooteid ja korja koletiste münte.", place: SHOP },
    Task { text: "Lõhu pimeduse kivi vana maja keldris!", kind: WIN, goal: 1, money: 200, item: NONE, hint: "Trepp viib vana maja keldrisse. Pane dünamiit kivi juurde ja jookse eemale!", place: OLD_HOUSE },
];

impl Farm {
    fn task_now(&self) -> Option<&'static Task> {
        TASKS.get(self.task)
    }

    /// Something happened that a task may count.
    pub(super) fn task_event(&mut self, kind: u8, n: i32) {
        if let Some(t) = self.task_now() {
            if t.kind == kind {
                self.task_n += n;
                if self.task_n >= t.goal {
                    self.task_done();
                }
            }
        }
    }

    /// Tasks about how things are (checked every frame).
    pub(super) fn task_check(&mut self) {
        let Some(t) = self.task_now() else { return };
        let done = match t.kind {
            TOWER_UP => self.zone == TOWER && self.p.y > G as f32 + 5.5,
            SHOTGUN => self.guns[1],
            DYNAMITE => self.inv[I_DYN] > 0 || !self.dark_alive,
            WIN => !self.dark_alive,
            _ => false,
        };
        if done {
            self.task_done();
        }
    }

    fn task_done(&mut self) {
        let t = &TASKS[self.task];
        self.money += t.money;
        if t.item.0 < NI {
            self.inv[t.item.0] += t.item.1;
        }
        let mut gift = String::new();
        if t.money > 0 {
            gift.push_str(&format!(" +{} kr", t.money));
        }
        if t.item.0 < NI {
            gift.push_str(&format!(" +{} {}", t.item.1, Self::item_name(t.item.0)));
        }
        self.task += 1;
        self.task_n = 0;
        self.sfx(sound::TASK);
        let next = match self.task_now() {
            Some(n) => format!(" Uus ülesanne: {}.", n.text),
            None => String::from(" Kõik Malle ülesanded on tehtud!"),
        };
        if t.kind == TALK {
            self.say(&format!("Malle: {}{}{}", t.hint, gift, next));
        } else {
            self.say(&format!("Ülesanne tehtud!{}{}", gift, next));
        }
    }

    pub(super) fn item_name(it: usize) -> &'static str {
        match it {
            I_FEED => "kotti sööta",
            I_FENCE => "aeda",
            I_SEEDS => "seemet",
            I_BULLETS => "padrunit",
            I_SHELLS => "haavlit",
            I_MED => "ravimit",
            I_TRAP => "püünist",
            _ => "asja",
        }
    }

    /// Talking to Malle: the first task, or how to do the current one.
    pub(super) fn talk_malle(&mut self) {
        self.sfx(sound::PICK);
        match self.task_now() {
            Some(t) if t.kind == TALK => self.task_event(TALK, 1),
            Some(t) => {
                let s = format!("Malle: {}", t.hint);
                self.say(&s);
            }
            None => self.say("Malle: Aitäh, Alex! Sinu talu on nüüd küla parim."),
        }
    }

    /// The task line for the screen: its text and progress.
    pub(super) fn task_line(&self) -> Option<String> {
        let t = self.task_now()?;
        Some(if t.goal > 1 {
            if t.kind == SELL {
                format!("{}  ({}/{} kr)", t.text, self.task_n, t.goal)
            } else {
                format!("{}  ({}/{})", t.text, self.task_n, t.goal)
            }
        } else {
            String::from(t.text)
        })
    }

    pub(super) fn task_place(&self) -> usize {
        self.task_now().map_or(usize::MAX, |t| t.place)
    }
}
