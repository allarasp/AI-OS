//! Alexi talu: everything drawn over the 3D view: the item in Alex's
//! hand, the hotbar, health, money and the animals' state, hints, the
//! shop, the map and the title, intro, pause and end screens.

use super::world::*;
use super::*;
use crate::gfx::{mix, Canvas, Size};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use libm::{cosf, sinf};

const SLOT_W: i32 = 52;

impl Farm {
    pub(super) fn draw(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        self.cw = w;
        self.ch = h;
        let base = ((w + 399) / 400).max(1);
        if self.scale < base {
            self.scale = base;
        }
        if self.frame_ms > 45.0 && self.scale < base + 2 {
            self.scale += 1;
            self.frame_ms = 25.0;
        } else if self.frame_ms < 14.0 && self.scale > base {
            self.scale -= 1;
            self.frame_ms = 25.0;
        }
        let s = self.scale;
        let (vw, vh) = ((w + s - 1) / s, (h + s - 1) / s);
        if vw != self.vw || vh != self.vh {
            self.vw = vw;
            self.vh = vh;
            self.buf = vec![0; (vw * vh) as usize];
            self.zb = vec![0.0; (vw * vh) as usize];
        }
        self.render_view();
        self.blit(cv, s);
        if Self::test_keys() {
            let t = format!("pilt {}x{}, {} ms", self.vw, self.vh, self.frame_ms as i32);
            cv.text(10, h - 22, &t, 0xc0c4ce, Size::S16, false);
        }
        match self.st {
            St::Title => {
                self.draw_title(cv);
                return;
            }
            St::Intro => {
                self.draw_intro(cv);
                return;
            }
            _ => {}
        }
        // under water, hurt
        let e = self.eye();
        if self.w.get(floorf(e[0]) as i32, floorf(e[1]) as i32, floorf(e[2]) as i32) == WATER {
            for v in cv.px.iter_mut() {
                *v = mix(*v, 0x1840a0, 120);
            }
        }
        if self.hurt_t > 0.0 {
            let a = (self.hurt_t * 300.0).min(140.0) as u32;
            for v in cv.px.iter_mut() {
                *v = mix(*v, 0xc01010, a);
            }
        }
        if self.automap {
            self.draw_map(cv);
        } else {
            self.draw_hand(cv);
            // crosshair
            let (cx, cy) = (w / 2, h / 2);
            let c = if self.hit_t > 0.0 { 0xff4040 } else { 0xf0f0f0 };
            cv.fill(cx - 8, cy, 6, 2, c);
            cv.fill(cx + 3, cy, 6, 2, c);
            cv.fill(cx, cy - 8, 2, 6, c);
            cv.fill(cx, cy + 3, 2, 6, c);
            if self.st == St::Play {
                if let Some(t) = self.hint() {
                    Self::center(cv, cy + 22, &t, 0xffffff, Size::S16, false);
                }
            }
        }
        self.draw_status(cv);
        self.draw_hotbar(cv);
        if self.zone_t > 0.0 && self.zone != usize::MAX && !self.automap {
            Self::center(cv, 64, ZONES[self.zone].name, 0xffe8a0, Size::S32, true);
        }
        if self.msg_t > 0.0 {
            let y = h - SLOT_W - 86;
            Self::center(cv, y, &self.msg.clone(), 0xffe080, Size::S20, true);
        }
        match self.st {
            St::Paused => self.draw_pause(cv),
            St::Shop => self.draw_shop(cv),
            St::Dead => {
                for v in cv.px.iter_mut() {
                    *v = mix(*v, 0x600000, 150);
                }
                Self::center(cv, h / 2 - 50, "ALEX KUKKUS!", 0xffffff, Size::S32, true);
                Self::center(cv, h / 2, "Enter: ärka kodus voodis (kaotad veerandi rahast)", 0xffd0d0, Size::S16, false);
            }
            St::Won => {
                Self::dim(cv, 170);
                Self::big_text(cv, h / 5, "TALU ON PÄÄSTETUD!", 0x70f090, if w > 1000 { 2 } else { 1 });
                let y = h / 5 + 110;
                Self::center(cv, y, "Pimeduse kivi on hävitatud. Koletised ei tule enam vanast majast välja.", 0xe0e4f0, Size::S16, false);
                Self::center(cv, y + 30, &format!("Päevi: {}     Koletisi alistatud: {}     Raha: {} kr", self.day, self.kills, self.money), 0xe0e4f0, Size::S16, true);
                Self::center(cv, y + 80, "Enter: mängi edasi", 0xffd060, Size::S20, true);
            }
            St::Lost => {
                Self::dim(cv, 190);
                Self::center(cv, h / 3, "TALU ON KADUNUD", 0xff8070, Size::S32, true);
                Self::center(cv, h / 3 + 50, "Kõik loomad on kadunud ja uute ostmiseks pole raha.", 0xe0e4f0, Size::S16, false);
                Self::center(cv, h / 3 + 100, "Enter: uus mäng", 0xffd060, Size::S20, true);
            }
            _ => {}
        }
    }

    fn blit(&self, cv: &mut Canvas, s: i32) {
        let cw = cv.w;
        let mut row = vec![0u32; cw as usize];
        for y in 0..self.vh {
            let src = &self.buf[(y * self.vw) as usize..((y + 1) * self.vw) as usize];
            for (x, v) in row.iter_mut().enumerate() {
                *v = src[(x as i32 / s).min(self.vw - 1) as usize];
            }
            for k in 0..s {
                let dy = y * s + k;
                if dy >= cv.h {
                    break;
                }
                cv.px[(dy * cw) as usize..((dy + 1) * cw) as usize].copy_from_slice(&row);
            }
        }
    }

    /// What pressing E (or the left button) would do here.
    fn hint(&self) -> Option<String> {
        if let Some(i) = self.look.ent {
            let e = &self.ents[i];
            return Some(match e.k {
                EK::Keeper => String::from("Poodnik Mart  -  E: pood"),
                EK::Smith => String::from("Sepp Priidu  -  E: sepikoda"),
                EK::Malle => String::from("Naabrinaine Malle  -  E: räägi"),
                EK::Dog => String::from("Koer Muri"),
                EK::Skin if e.disg => String::from("Lammas  -  ...vaatab sind kummaliselt"),
                k if k.animal() => {
                    let mut s = String::from(k.name());
                    if e.product {
                        s.push_str(match k {
                            EK::Cow => "  -  E: lüpsa piima",
                            EK::Sheep => "  -  E: püga villa",
                            _ => "  -  E: korja munad",
                        });
                    } else {
                        let hungry = e.hunger < 50.0;
                        let thirsty = e.thirst < 50.0;
                        if thirsty {
                            s.push_str(if self.bucket { "  -  janu! E: joota" } else { "  -  janu! (too ämbriga vett)" });
                        } else if hungry {
                            s.push_str(if self.inv[I_FEED] > 0 { "  -  nälg! E: sööda" } else { "  -  nälg! (osta sööta)" });
                        } else {
                            s.push_str("  -  rahul");
                        }
                    }
                    if e.hp < e.k.max_hp() * 0.6 {
                        s.push_str("  (haavatud)");
                    }
                    s
                }
                k if k.monster() => String::from(k.name()),
                _ => return None,
            });
        }
        let l = self.look;
        if !l.hit {
            return None;
        }
        let b = self.w.get(l.x, l.y, l.z);
        Some(String::from(match b {
            DOOR => "E: ava uks",
            DOOR_O => "E: sulge uks",
            GATE => "E: ava värav",
            GATE_O => "E: sulge värav",
            WATER => {
                if self.bucket {
                    "Vesi (ämber on täis)"
                } else {
                    "E: täida ämber"
                }
            }
            TROUGH | TROUGH_W => {
                let lvl = self.feeder_at(l.x, l.y, l.z).map(|i| self.feeders[i].lvl as i32).unwrap_or(0);
                return Some(format!("Küna: vett {}%{}", lvl, if self.bucket { "  -  E: vala vesi" } else { "" }));
            }
            MANGER | MANGER_F => {
                let lvl = self.feeder_at(l.x, l.y, l.z).map(|i| self.feeders[i].lvl as i32).unwrap_or(0);
                return Some(format!("Sõim: sööta {}%{}", lvl, if self.inv[I_FEED] > 0 { "  -  E: pane sööta" } else { "" }));
            }
            CHEST => "E: ava kirst",
            WHEAT0 | WHEAT1 | WHEAT2 => {
                if self.bucket {
                    "Nisu kasvab  -  E: kasta"
                } else {
                    "Nisu kasvab"
                }
            }
            WHEAT3 => "Küps nisu  -  E: lõika",
            FARMLAND if self.bucket => "Põld  -  E: kasta",
            FARMLAND | FARMW | GRASS | DIRT if self.slot == S_SEEDS && l.ny == 1 => "Klõps: külva seeme",
            LADDER => "Redel  -  mine vastu ja hoia W",
            TRAP => "Karupüünis (koletistele)",
            GRAVE => "Hauakivi",
            FORGE => "Sepaääs",
            BED => {
                if self.night() {
                    "Voodi (öösel ei saa magada)"
                } else {
                    "E: salvesta mäng"
                }
            }
            DARK => {
                if self.inv[I_DYN] > 0 {
                    "Pimeduse kivi  -  E: pane dünamiit!"
                } else {
                    "Pimeduse kivi (vaja dünamiiti)"
                }
            }
            _ => {
                if self.zone == SHOP {
                    "E: pood"
                } else if self.zone == SMITHY {
                    "E: sepikoda"
                } else {
                    return None;
                }
            }
        }))
    }

    fn slot_name(&self, s: usize) -> String {
        match s {
            S_AXE => String::from(if self.ups[UP_AXE] { "Teritatud kirves (lõhub aiad, lauad, puud)" } else { "Kirves (lõhub aiad, lauad, puud)" }),
            S_SEEDS => format!("Seemned: {}  -  klõpsa maa peal, et külvata", self.inv[I_SEEDS]),
            S_GUN => {
                let (name, .., ammo) = self.gun_stats(self.gun);
                let what = if ammo == I_SHELLS { "haavlit" } else { "padrunit" };
                let others = if self.guns.iter().filter(|g| **g).count() > 1 { "  (Q: vaheta)" } else { "" };
                format!("{}: {} {}{}", name, self.inv[ammo], what, others)
            }
            S_BUCKET => String::from(if self.bucket { "Ämber (täis vett)" } else { "Ämber (tühi)" }),
            S_FEED => format!("Sööt: {} kotti", self.inv[I_FEED]),
            S_BUILD => {
                let (it, _, name) = BUILD[self.blk];
                format!("Ehitus: {} ({})  -  Q: muu plokk, parem klõps: pane maha", name, self.inv[it])
            }
            S_MED => format!("Ravim: {}", self.inv[I_MED]),
            _ => format!("Dünamiit: {}", self.inv[I_DYN]),
        }
    }

    fn draw_hotbar(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        let total = NSLOT as i32 * (SLOT_W + 4);
        let x0 = w / 2 - total / 2;
        let y0 = h - SLOT_W - 10;
        for s in 0..NSLOT {
            let x = x0 + s as i32 * (SLOT_W + 4);
            let sel = s == self.slot;
            cv.round_rect(x - 2, y0 - 2, SLOT_W + 4, SLOT_W + 4, 6, if sel { 0xffffff } else { 0x202228 });
            cv.round_rect(x, y0, SLOT_W, SLOT_W, 5, if sel { 0x4a4e5a } else { 0x30333c });
            self.icon(cv, s, x + 6, y0 + 6, SLOT_W - 12);
            let n = match s {
                S_GUN => Some(self.inv[GUNS[self.gun].5]),
                S_FEED => Some(self.inv[I_FEED]),
                S_BUILD => Some(self.inv[BUILD[self.blk].0]),
                S_MED => Some(self.inv[I_MED]),
                S_DYN => Some(self.inv[I_DYN]),
                S_SEEDS => Some(self.inv[I_SEEDS]),
                _ => None,
            };
            if let Some(n) = n {
                let t = format!("{}", n);
                let tw = Canvas::text_width(&t, Size::S16);
                cv.text(x + SLOT_W - tw - 3, y0 + SLOT_W - 19, &t, 0x000000, Size::S16, true);
                cv.text(x + SLOT_W - tw - 4, y0 + SLOT_W - 20, &t, if n > 0 { 0xffffff } else { 0xff7060 }, Size::S16, true);
            }
            cv.text(x + 3, y0 + 1, &format!("{}", s + 1), 0xa0a4b0, Size::S16, false);
        }
        if !self.automap {
            let name = self.slot_name(self.slot);
            Self::center(cv, y0 - 30, &name, 0xffffff, Size::S16, true);
        }
        // health and armour above the left end of the hotbar
        let bw = 180.min(total / 2 - 8);
        let by = y0 - 54;
        cv.round_rect(x0, by, bw, 14, 4, 0x301010);
        cv.round_rect(x0, by, (bw as f32 * self.hp / 100.0) as i32, 14, 4, if self.hp < 30.0 { 0xff3030 } else { 0xe04040 });
        cv.text(x0 + 4, by - 1, &format!("Elu {}", self.hp as i32), 0xffffff, Size::S16, true);
        if self.armor > 0.0 {
            let ax = x0 + total - bw;
            cv.round_rect(ax, by, bw, 14, 4, 0x101830);
            cv.round_rect(ax, by, (bw as f32 * self.armor / 100.0) as i32, 14, 4, 0x4080e0);
            cv.text(ax + 4, by - 1, &format!("Soomus {}", self.armor as i32), 0xffffff, Size::S16, true);
        }
    }

    /// A small picture of what is in a hotbar slot.
    fn icon(&self, cv: &mut Canvas, s: usize, x: i32, y: i32, z: i32) {
        let u = z / 10;
        match s {
            S_AXE => {
                for k in 0..8 {
                    cv.fill(x + 2 * u + k * u, y + z - 2 * u - k * u, u + 1, u + 1, 0x8a6030);
                }
                cv.fill(x + 6 * u, y + u, 3 * u, 3 * u, 0xb0b4bc);
                cv.fill(x + 8 * u, y, u + 1, 5 * u, 0xd0d4dc);
            }
            S_GUN => match self.gun {
                0 => {
                    cv.fill(x + u, y + 3 * u, 8 * u, 2 * u, 0x404248);
                    cv.fill(x + 2 * u, y + 5 * u, 2 * u, 4 * u, 0x5a3a20);
                }
                1 => {
                    cv.fill(x, y + 3 * u, 10 * u, u + 1, 0x404248);
                    cv.fill(x, y + 4 * u + 1, 10 * u, u, 0x505258);
                    cv.fill(x + 6 * u, y + 5 * u, 4 * u, 2 * u, 0x7a4a22);
                }
                _ => {
                    cv.fill(x, y + 4 * u, 10 * u, u, 0x404248);
                    cv.fill(x + 3 * u, y + 2 * u, 3 * u, u + 1, 0x202226);
                    cv.fill(x + 6 * u, y + 5 * u, 4 * u, 2 * u, 0x7a4a22);
                }
            },
            S_BUCKET => {
                for k in 0..6 {
                    cv.fill(x + 2 * u + k * u / 3, y + 3 * u + k * u, 6 * u - 2 * k * u / 3, u, 0x9098a4);
                }
                if self.bucket {
                    cv.fill(x + 2 * u, y + 3 * u, 6 * u, u, 0x3870e0);
                }
                cv.fill(x + 2 * u, y + u, 6 * u, 1, 0x707884);
            }
            S_FEED => {
                cv.round_rect(x + 2 * u, y + 2 * u, 6 * u, 7 * u, u, 0xd8c890);
                cv.fill(x + 3 * u, y + u, 4 * u, u, 0xb0a070);
                cv.fill(x + 3 * u, y + 5 * u, 4 * u, u / 2 + 1, 0xa08050);
            }
            S_BUILD => self.block_icon(cv, BUILD[self.blk].1, x + u, y + u, (8 * u).max(16)),
            S_SEEDS => Self::seed_bag(cv, x, y, u),
            S_MED => {
                cv.round_rect(x + u, y + 2 * u, 8 * u, 6 * u, u, 0xf0f0f0);
                cv.fill(x + 4 * u, y + 3 * u, 2 * u, 4 * u, 0xd02020);
                cv.fill(x + 3 * u, y + 4 * u, 4 * u, 2 * u, 0xd02020);
            }
            _ => {
                for k in 0..3 {
                    cv.fill(x + 2 * u + k * 2 * u, y + 2 * u, 2 * u - 1, 7 * u, 0xc02424);
                }
                cv.fill(x + 2 * u, y + 4 * u, 6 * u, u, 0x302018);
                cv.fill(x + 5 * u, y, 1, 2 * u, 0xe0d0a0);
            }
        }
    }

    /// A block as seen from the front: its parts drawn back to front with
    /// their textures (fences joined to both sides, doors in a wall).
    fn block_icon(&self, cv: &mut Canvas, b: u8, x: i32, y: i32, size: i32) {
        let mut ps = Parts::new();
        icon_shape(b, &mut ps);
        let flat = b == TRAP;
        let mut order: Vec<usize> = (0..ps.n).collect();
        order.sort_by(|a, c| (ps.p[*c].lo[2] + ps.p[*c].hi[2]).partial_cmp(&(ps.p[*a].lo[2] + ps.p[*a].hi[2])).unwrap_or(core::cmp::Ordering::Equal));
        let px = |v: f32| (v * size as f32) as i32;
        for &k in order.iter() {
            let p = ps.p[k];
            // the front face (x, y), or the top (x, z) for flat things
            let (u0, u1, v0, v1, t) = if flat { (p.lo[0], p.hi[0], p.lo[2], p.hi[2], p.top) } else { (p.lo[0], p.hi[0], 1.0 - p.hi[1], 1.0 - p.lo[1], p.side) };
            let tex = &self.tex[t as usize];
            for ty in (v0 * 16.0) as i32..(libm::ceilf(v1 * 16.0) as i32).min(16) {
                for tx in (u0 * 16.0) as i32..(libm::ceilf(u1 * 16.0) as i32).min(16) {
                    let c = tex[(ty * 16 + tx) as usize];
                    if c == TR {
                        continue;
                    }
                    let (x0, x1) = (px(tx as f32 / 16.0).max(px(u0)), px((tx + 1) as f32 / 16.0).min(px(u1)));
                    let (y0, y1) = (px(ty as f32 / 16.0).max(px(v0)), px((ty + 1) as f32 / 16.0).min(px(v1)));
                    if x1 > x0 && y1 > y0 {
                        cv.fill(x + x0, y + y0, x1 - x0, y1 - y0, c);
                    }
                }
            }
        }
    }

    fn seed_bag(cv: &mut Canvas, x: i32, y: i32, u: i32) {
        cv.round_rect(x + 2 * u, y + 3 * u, 6 * u, 6 * u, u, 0x9a7a4a);
        cv.fill(x + 3 * u, y + 2 * u, 4 * u, u + 1, 0x7a5a32);
        for k in 0..5 {
            cv.fill(x + 3 * u + (k * 7 * u / 5) % (4 * u), y + 5 * u + (k % 3) * u, u.max(2), (u / 2).max(1), 0xe8cc70);
        }
    }

    /// The item in Alex's hand, bottom right.
    fn draw_hand(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        let k = (h as f32 / 520.0).max(0.8);
        let sw = self.swing_t;
        let walk = if self.st == St::Play { sinf(self.bob) * 6.0 * k } else { 0.0 };
        let ox = (w as f32 * 0.70 + walk - sw * 60.0 * k) as i32;
        let oy = (h as f32 - 150.0 * k + (cosf(self.bob * 2.0) * 3.0 + sw * 40.0) * k) as i32;
        let r = |cv: &mut Canvas, x: f32, y: f32, ww: f32, hh: f32, c: u32| {
            cv.fill(ox + (x * k) as i32, oy + (y * k) as i32, (ww * k) as i32 + 1, (hh * k) as i32 + 1, c);
        };
        // the arm
        r(cv, 70.0, 100.0, 60.0, 80.0, 0x3a6a3a);
        r(cv, 66.0, 70.0, 52.0, 40.0, 0xe0b090);
        match self.slot {
            S_AXE => {
                for i in 0..14 {
                    let f = i as f32;
                    r(cv, 80.0 - f * 4.0, 80.0 - f * 9.0, 14.0, 12.0, 0x8a6030);
                }
                r(cv, 10.0, -70.0, 46.0, 34.0, 0xa8acb4);
                r(cv, 4.0, -74.0, 10.0, 42.0, 0xd8dce4);
            }
            S_GUN => {
                let len = [90.0, 150.0, 190.0][self.gun];
                r(cv, 40.0, 10.0, 48.0, 70.0, if self.gun == 0 { 0x3a3c42 } else { 0x7a4a22 });
                r(cv, 50.0 - len * 0.35, -20.0, len * 0.5, 30.0, 0x34363c);
                r(cv, 40.0 - len * 0.45, -14.0, len * 0.3, 14.0, 0x4a4c54);
                if self.gun == 1 {
                    r(cv, 40.0 - len * 0.45, -26.0, len * 0.3, 10.0, 0x4a4c54);
                }
                if self.gun == 2 {
                    r(cv, 10.0, -44.0, 60.0, 16.0, 0x1c1e22);
                }
                if self.flash_t > 0.0 {
                    let (fx, fy) = (ox + ((34.0 - len * 0.45) * k) as i32, oy + (-10.0 * k) as i32);
                    cv.circle(fx, fy, (22.0 * k) as i32, 0xffd060);
                    cv.circle(fx, fy, (12.0 * k) as i32, 0xffffff);
                }
            }
            S_BUCKET => {
                for i in 0..8 {
                    let f = i as f32;
                    r(cv, 10.0 + f * 2.0, -30.0 + f * 10.0, 90.0 - f * 4.0, 10.0, 0x9098a4);
                }
                if self.bucket {
                    r(cv, 12.0, -32.0, 86.0, 10.0, 0x3870e0);
                }
                r(cv, 8.0, -36.0, 94.0, 5.0, 0x6a707c);
            }
            S_FEED => {
                r(cv, 10.0, -40.0, 90.0, 110.0, 0xd8c890);
                r(cv, 20.0, -52.0, 70.0, 16.0, 0xb0a070);
                r(cv, 24.0, 0.0, 60.0, 8.0, 0xa08050);
            }
            S_BUILD => self.block_icon(cv, BUILD[self.blk].1, ox + (10.0 * k) as i32, oy + (-40.0 * k) as i32, (96.0 * k) as i32),
            S_SEEDS => {
                r(cv, 10.0, -30.0, 90.0, 100.0, 0x9a7a4a);
                r(cv, 24.0, -44.0, 62.0, 18.0, 0x7a5a32);
                for i in 0..9 {
                    let f = i as f32;
                    r(cv, 22.0 + (f * 23.0) % 66.0, -20.0 + (f * 17.0) % 40.0, 8.0, 5.0, 0xe8cc70);
                }
            }
            S_MED => {
                r(cv, 10.0, -20.0, 90.0, 70.0, 0xf0f0f0);
                r(cv, 45.0, -10.0, 20.0, 50.0, 0xd02020);
                r(cv, 30.0, 5.0, 50.0, 20.0, 0xd02020);
            }
            _ => {
                for i in 0..3 {
                    r(cv, 14.0 + i as f32 * 28.0, -50.0, 24.0, 110.0, 0xc02424);
                }
                r(cv, 10.0, -10.0, 90.0, 12.0, 0x302018);
                r(cv, 50.0, -80.0, 3.0, 30.0, 0xe0d0a0);
            }
        }
    }

    fn panel_text(cv: &mut Canvas, x: i32, y: i32, t: &str, c: u32) {
        cv.text(x + 1, y + 1, t, 0x000000, Size::S16, true);
        cv.text(x, y, t, c, Size::S16, true);
    }

    fn draw_status(&self, cv: &mut Canvas) {
        let w = cv.w;
        // left: day, clock, money
        let night = self.night();
        let task = self.task_line().map(|t| format!("Ülesanne: {}", t));
        let tw = task.as_ref().map_or(0, |t| Canvas::text_width(t, Size::S16) + 24).min(w / 2 - 20);
        cv.round_rect(8, 8, tw.max(230), if task.is_some() { 86 } else { 62 }, 8, mix(0x101218, 0, 60));
        let phase = if night && self.blood {
            "VEREKUU"
        } else if night {
            "öö"
        } else if self.tod >= DUSK {
            "õhtu"
        } else {
            "päev"
        };
        let t = format!("Päev {}   {}   {}", self.day, self.clock_str(), phase);
        Self::panel_text(cv, 18, 14, &t, if night && self.blood { 0xff6050 } else if night { 0xa0b0ff } else { 0xffffff });
        cv.circle(26, 50, 8, 0xe0b020);
        cv.circle(26, 50, 5, 0xf8d860);
        Self::panel_text(cv, 40, 40, &format!("{} kr", self.money), 0xffe070);
        if let Some(t) = task {
            cv.set_clip(8, 8, tw.max(230) - 6, 90);
            Self::panel_text(cv, 18, 64, &t, 0x9ce0ff);
            cv.reset_clip();
        }
        // the giant's health
        if let Some(b) = self.ents.iter().find(|e| e.k == EK::Boss && !e.dead) {
            let bw = (w / 3).max(240);
            let (bx, by) = (w / 2 - bw / 2, 12);
            cv.round_rect(bx - 2, by - 2, bw + 4, 22, 5, 0x200808);
            cv.round_rect(bx, by, (bw as f32 * (b.hp / EK::Boss.max_hp()).max(0.0)) as i32, 18, 4, 0xc02828);
            Self::center(cv, by, "Hiidzombi", 0xffffff, Size::S16, true);
        }
        // right: the animals
        let mut rows: Vec<(String, u32)> = Vec::new();
        for (k, name) in [(EK::Cow, "Lehmad"), (EK::Sheep, "Lambad"), (EK::Chicken, "Kanad")] {
            let list: Vec<&Ent> = self.ents.iter().filter(|e| e.k == k && !e.dead).collect();
            if list.is_empty() {
                continue;
            }
            let thirsty = list.iter().filter(|e| e.thirst < 40.0).count();
            let hungry = list.iter().filter(|e| e.hunger < 40.0).count();
            let ready = list.iter().filter(|e| e.product).count();
            let mut s = format!("{} {}", name, list.len());
            let mut c = 0xd8f0d0;
            if thirsty > 0 {
                s.push_str(&format!("  janu {}", thirsty));
                c = 0xffb060;
            }
            if hungry > 0 {
                s.push_str(&format!("  nälg {}", hungry));
                c = 0xffb060;
            }
            if ready > 0 {
                s.push_str(&format!("  valmis {}", ready));
            }
            rows.push((s, c));
        }
        if rows.is_empty() {
            rows.push((String::from("Loomi pole! Osta poest."), 0xff8070));
        }
        let goods = self.inv[I_MILK] + self.inv[I_EGGS] + self.inv[I_WOOL];
        if goods > 0 {
            rows.push((format!("Piim {}  Munad {}  Vill {}", self.inv[I_MILK], self.inv[I_EGGS], self.inv[I_WOOL]), 0xf0f0f0));
        }
        let monsters = self.ents.iter().filter(|e| e.k.monster() && !e.dead && !e.disg).count();
        if monsters > 0 {
            rows.push((format!("Koletisi: {}", monsters), 0xff6060));
        }
        let pw = rows.iter().map(|r| Canvas::text_width(&r.0, Size::S16)).max().unwrap_or(0) + 20;
        cv.round_rect(w - pw - 8, 8, pw, rows.len() as i32 * 22 + 10, 8, mix(0x101218, 0, 60));
        for (i, (s, c)) in rows.iter().enumerate() {
            Self::panel_text(cv, w - pw + 2, 14 + i as i32 * 22, s, *c);
        }
    }

    fn draw_map(&mut self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        if self.topc_dirty {
            let mut avg = Vec::with_capacity(self.tex.len());
            for t in self.tex.iter() {
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                for &c in t.iter() {
                    if c != TR {
                        r += (c >> 16) & 255;
                        g += (c >> 8) & 255;
                        b += c & 255;
                        n += 1;
                    }
                }
                let n = n.max(1);
                avg.push(((r / n) << 16) | ((g / n) << 8) | (b / n));
            }
            for z in 0..WZ {
                for x in 0..WX {
                    let mut c = 0;
                    for y in (0..WY).rev() {
                        let b = self.w.get(x, y, z);
                        if b != AIR {
                            c = shade(avg[tex_of(b, 1)], (200 + (y - G) * 10).clamp(120, 255) as u32);
                            if matches!(b, FENCE | GATE | GATE_O | IRONFENCE) {
                                c = 0xe8c890;
                            }
                            break;
                        }
                    }
                    self.topc[(z * WX + x) as usize] = c;
                }
            }
            self.topc_dirty = false;
        }
        for v in cv.px.iter_mut() {
            *v = mix(*v, 0x05060a, 200);
        }
        let cs = ((w - 60) / WX).min((h - 140) / WZ).max(2);
        let (ox, oy) = ((w - cs * WX) / 2, (h - cs * WZ) / 2 - 20);
        for z in 0..WZ {
            for x in 0..WX {
                cv.fill(ox + x * cs, oy + z * cs, cs, cs, self.topc[(z * WX + x) as usize]);
            }
        }
        let goal = self.task_place();
        for (i, zn) in ZONES.iter().enumerate() {
            let (cx, cz) = ((zn.x0 + zn.x1) / 2, zn.z0 - 2);
            let name = if i == goal { format!("! {} !", zn.name) } else { String::from(zn.name) };
            let tw = Canvas::text_width(&name, Size::S16);
            let (tx, ty) = (ox + cx * cs - tw / 2, oy + cz * cs - 16);
            if i == goal && (self.clock * 2.0) as i32 % 2 == 0 {
                let (x0, y0) = (ox + zn.x0 * cs - 2, oy + zn.z0 * cs - 2);
                let (zw, zh) = ((zn.x1 - zn.x0 + 1) * cs + 4, (zn.z1 - zn.z0 + 1) * cs + 4);
                cv.fill(x0, y0, zw, 2, 0xffe060);
                cv.fill(x0, y0 + zh - 2, zw, 2, 0xffe060);
                cv.fill(x0, y0, 2, zh, 0xffe060);
                cv.fill(x0 + zw - 2, y0, 2, zh, 0xffe060);
            }
            cv.text(tx + 1, ty + 1, &name, 0x000000, Size::S16, true);
            cv.text(tx, ty, &name, if i == goal { 0xffe060 } else { 0xffffff }, Size::S16, true);
        }
        for e in self.ents.iter() {
            let c = match e.k {
                _ if e.disg => 0xffffff,
                k if k.animal() => 0xffffff,
                k if k.monster() => 0xff3030,
                EK::Dog => 0xc08040,
                EK::Coin => 0xffd040,
                _ => continue,
            };
            let r = if e.k == EK::Coin { 1 } else { (cs / 2).max(2) };
            cv.circle(ox + (e.b.x * cs as f32) as i32, oy + (e.b.z * cs as f32) as i32, r, c);
        }
        let (px, py) = (ox + (self.p.x * cs as f32) as i32, oy + (self.p.z * cs as f32) as i32);
        let l = cs as f32 * 3.0;
        cv.line(px, py, px + (cosf(self.yaw) * l) as i32, py + (sinf(self.yaw) * l) as i32, 0xffe060);
        cv.circle(px, py, (cs / 2 + 2).max(3), 0xffe060);
        Self::center(cv, oy + cs * WZ + 8, "Kaart  -  valge: loomad, punane: koletised, kollane: Alex   (Tab: sulge)", 0xd0d4e0, Size::S16, false);
    }

    pub(super) fn shop_rect(w: i32, h: i32) -> (i32, i32, i32, i32) {
        let pw = (w - 40).min(860);
        let ph = (h - 40).min(560);
        ((w - pw) / 2, (h - ph) / 2, pw, ph)
    }

    fn shop_row(w: i32, h: i32, k: usize, n: usize) -> (i32, i32, i32, i32) {
        let (px, py, pw, _) = Self::shop_rect(w, h);
        let half = n.div_ceil(2);
        let colw = (pw - 30) / 2;
        let (col, row) = ((k / half) as i32, (k % half) as i32);
        (px + 10 + col * (colw + 10), py + 70 + row * 32, colw, 28)
    }

    fn shop_buttons(w: i32, h: i32) -> [(i32, i32, i32, i32); 2] {
        let (px, py, pw, ph) = Self::shop_rect(w, h);
        let bw = (pw - 30) / 2;
        [(px + 10, py + ph - 50, bw, 38), (px + 20 + bw, py + ph - 50, bw, 38)]
    }

    pub(super) fn shop_hit(&self, x: i32, y: i32) -> Option<usize> {
        let (w, h) = (self.cw, self.ch);
        let n = self.wares().len();
        let inside = |r: (i32, i32, i32, i32)| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3;
        for k in 0..n {
            if inside(Self::shop_row(w, h, k, n)) {
                return Some(k);
            }
        }
        let b = Self::shop_buttons(w, h);
        if inside(b[0]) && self.shop == 0 {
            return Some(n);
        }
        if inside(b[1]) {
            return Some(n + 1);
        }
        None
    }

    fn owned(&self, k: usize) -> bool {
        match self.wares()[k].buy {
            Buy::Gun(g) => self.guns[g],
            Buy::Lantern => self.lantern,
            Buy::Pump => self.pump,
            Buy::Feeder => self.feeder,
            Buy::Up(u) => self.ups[u],
            Buy::Animal(EK::Dog) => self.ents.iter().any(|e| e.k == EK::Dog),
            _ => false,
        }
    }

    fn draw_shop(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        Self::dim(cv, 120);
        let wares = self.wares();
        let n = wares.len();
        let (px, py, pw, ph) = Self::shop_rect(w, h);
        let smith = self.shop == 1;
        cv.panel(px, py, pw, ph, 12, 0x1e2028, if smith { 0xb05a30 } else { 0x8a7040 });
        cv.text(px + 16, py + 12, if smith { "Sepikoda  -  sepp Priidu" } else { "Pood  -  poodnik Mart" }, 0xffe8a0, Size::S24, true);
        let m = format!("{} kr", self.money);
        cv.text(px + pw - 20 - Canvas::text_width(&m, Size::S24), py + 12, &m, 0xffe070, Size::S24, true);
        cv.text(px + 16, py + 44, "Klõpsa, et osta (või nooled ja Enter). Esc: sulge.", 0x9098a8, Size::S16, false);
        for (k, ware) in wares.iter().enumerate() {
            let (x, y, rw, rh) = Self::shop_row(w, h, k, n);
            let owned = self.owned(k);
            let afford = self.money >= ware.price;
            let sel = k == self.shop_sel;
            cv.round_rect(x, y, rw, rh, 5, if sel { 0x3a4258 } else { 0x272a33 });
            let c = if owned { 0x70d080 } else if afford { 0xf0f0f0 } else { 0x80848e };
            cv.text(x + 10, y + 5, ware.name, c, Size::S16, sel);
            let p = if owned { String::from("olemas") } else { format!("{} kr", ware.price) };
            let pc = if owned { 0x70d080 } else if afford { 0xffe070 } else { 0xa06060 };
            cv.text(x + rw - 10 - Canvas::text_width(&p, Size::S16), y + 5, &p, pc, Size::S16, true);
        }
        let b = Self::shop_buttons(w, h);
        if smith {
            cv.round_rect(b[0].0, b[0].1, b[0].2, b[0].3, 6, 0x2a2c33);
            cv.text(b[0].0 + 12, b[0].1 + 10, "Priidu: \"Head relvad hoiavad talu.\"", 0xd0c0a0, Size::S16, false);
        } else {
            let v = self.inv[I_MILK] * PRICE_MILK + self.inv[I_EGGS] * PRICE_EGG + self.inv[I_WOOL] * PRICE_WOOL;
            let sell = format!("Müü tooted: piim {}, munad {}, vill {}  (+{} kr)", self.inv[I_MILK], self.inv[I_EGGS], self.inv[I_WOOL], v);
            let sel = self.shop_sel == n;
            cv.round_rect(b[0].0, b[0].1, b[0].2, b[0].3, 6, if sel { 0x3a6a40 } else if v > 0 { 0x2a5030 } else { 0x2a2c33 });
            cv.text(b[0].0 + 12, b[0].1 + 10, &sell, 0xffffff, Size::S16, true);
        }
        cv.round_rect(b[1].0, b[1].1, b[1].2, b[1].3, 6, 0x44303a);
        let t = "Sulge (Esc)";
        cv.text(b[1].0 + b[1].2 / 2 - Canvas::text_width(t, Size::S16) / 2, b[1].1 + 10, t, 0xffffff, Size::S16, true);
        if self.msg_t > 0.0 {
            let mw = Canvas::text_width(&self.msg, Size::S16);
            cv.text(px + pw / 2 - mw / 2, b[0].1 - 26, &self.msg, 0xffe080, Size::S16, true);
        }
    }

    const CONTROLS: [&'static str; 6] = [
        "Hiir: vaata ringi     W A S D: kõnni     Tühik: hüppa     Shift: jookse",
        "Vasak klõps või F: kasuta (tulista, raiu, vala, sööda)",
        "Parem klõps või E: ava, võta, räägi, pane plokk maha",
        "1-8 või ratas: vali ese     Q: vaheta relva või plokki",
        "Tab: kaart     Esc: paus (ja hiir vabaks)",
        "Voodi kodus: salvestab mängu (ka iga hommik salvestab ise)",
    ];

    fn draw_title(&self, cv: &mut Canvas) {
        let (w, h) = (cv.w, cv.h);
        Self::dim(cv, 90);
        let k = if w >= 900 { 3 } else { 2 };
        Self::big_text(cv, h / 8, "ALEXI TALU", 0x8ee070, k);
        let y = h / 8 + (Size::S32.height() + 4) * k + 12;
        Self::center(cv, y, "Kaitse oma loomi öösiti zombide ja skinwalkerite eest!", 0xf0f0f0, Size::S20, true);
        for (i, l) in Self::CONTROLS.iter().enumerate() {
            Self::center(cv, y + 46 + i as i32 * 22, l, 0xc8ccd8, Size::S16, false);
        }
        let y2 = y + 46 + Self::CONTROLS.len() as i32 * 22 + 24;
        if (self.clock * 2.0) as i32 % 2 == 0 {
            Self::center(cv, y2, "Enter: uus mäng", 0xffd060, Size::S24, true);
        }
        if let Some(d) = self.save_info {
            Self::center(cv, y2 + 40, &format!("J: jätka salvestatud mängu (päev {})", d), 0x90e0ff, Size::S20, true);
        }
    }

    fn draw_intro(&self, cv: &mut Canvas) {
        let h = cv.h;
        Self::dim(cv, 170);
        let lines = [
            ("Alex päris vanaisalt talu.", 0xffffff),
            ("Laudas on lehmad, lambad ja kanad. Neil on vaja süüa ja juua:", 0xe0e4f0),
            ("too kaevust ämbriga vett künasse ja pane sõime sööta.", 0xe0e4f0),
            ("Hommikul annavad hästi hoitud loomad piima, mune ja villa: müü need poes.", 0xe0e4f0),
            ("", 0),
            ("Aga metsas on vana maja. Kui läheb pimedaks, tulevad sealt välja", 0xffc0a0),
            ("zombid ja skinwalkerid ning ründavad loomi.", 0xffc0a0),
            ("Zombid ei saa üle aia, aga lõhuvad seda. Skinwalkerid hüppavad üle aia,", 0xffc0a0),
            ("seepärast vii loomad öösiks lauta ja pane uks kinni. Siis tulista!", 0xffc0a0),
            ("Koletistest jäävad maha mündid (kroonid). Poest saab osta relvi ja muud.", 0xe0e4f0),
            ("", 0),
            ("Naabrinaine Malle annab ülesandeid, sepp Priidu teeb relvad tugevamaks.", 0x9ce0ff),
            ("Vana maja keldris on pimeduse kivi. Lõhu see dünamiidiga ja talu on päästetud!", 0x90ff90),
        ];
        let mut y = h / 10;
        Self::center(cv, y, "Alexi talu", 0x8ee070, Size::S32, true);
        y += 56;
        for (l, c) in lines.iter() {
            if !l.is_empty() {
                Self::center(cv, y, l, *c, Size::S16, false);
            }
            y += 24;
        }
        y += 10;
        for l in Self::CONTROLS.iter() {
            Self::center(cv, y, l, 0xa8acb8, Size::S16, false);
            y += 21;
        }
        Self::center(cv, y + 18, "Enter: alusta", 0xffd060, Size::S24, true);
    }

    fn draw_pause(&self, cv: &mut Canvas) {
        let h = cv.h;
        Self::dim(cv, 140);
        Self::center(cv, h / 4, "PAUS", 0xffffff, Size::S32, true);
        for (i, l) in Self::CONTROLS.iter().enumerate() {
            Self::center(cv, h / 4 + 56 + i as i32 * 22, l, 0xc8ccd8, Size::S16, false);
        }
        let y = h / 4 + 70 + Self::CONTROLS.len() as i32 * 22;
        Self::center(cv, y, "Esc: jätka     Q: menüüsse (päeval salvestab)", 0xffd060, Size::S16, true);
        let done = self.task.min(tasks::TASKS.len());
        let line = match self.task_line() {
            Some(t) => format!("Malle ülesanded: {} / {} tehtud.  Praegu: {}", done, tasks::TASKS.len(), t),
            None => format!("Malle ülesanded: kõik {} tehtud!", tasks::TASKS.len()),
        };
        Self::center(cv, y + 40, &line, 0x9ce0ff, Size::S16, false);
    }

    pub(super) fn center(cv: &mut Canvas, y: i32, t: &str, c: u32, size: Size, bold: bool) {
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
                    // a dark edge for depth
                    if dy + k < cv.h && dx + k < cv.w {
                        let j = ((dy + k) * cv.w + dx + k) as usize;
                        cv.px[j] = mix(cv.px[j], 0, 160);
                    }
                    cv.px[(dy * cv.w + dx) as usize] = v;
                }
            }
        }
    }

    fn dim(cv: &mut Canvas, a: u32) {
        for v in cv.px.iter_mut() {
            *v = mix(*v, 0x000000, a);
        }
    }
}
