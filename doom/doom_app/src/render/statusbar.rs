use crate::render::{Framebuffer, VIRTUAL_VIEW_HEIGHT};
use doom_sim::player::PlayerBody;
use doom_sim::rng::RNDTABLE;
use doom_sim::tables::{point_to_angle2, ANG180, ANG45};
use doom_sim::weapons::{WeaponState, AM_NOAMMO};

// Vanilla status bar face constants (`doom_og/st_stuff.c:96-126`).
const TICRATE: i32 = 35;
const ST_NUMPAINFACES: usize = 5;
const ST_NUMSTRAIGHTFACES: usize = 3;
const ST_NUMTURNFACES: usize = 2;
const ST_NUMSPECIALFACES: usize = 3;
const ST_FACESTRIDE: usize = ST_NUMSTRAIGHTFACES + ST_NUMTURNFACES + ST_NUMSPECIALFACES; // 8
const ST_NUMEXTRAFACES: usize = 2;
const ST_NUMFACES: usize = ST_FACESTRIDE * ST_NUMPAINFACES + ST_NUMEXTRAFACES; // 42

const ST_TURNOFFSET: usize = ST_NUMSTRAIGHTFACES; // 3
const ST_OUCHOFFSET: usize = ST_TURNOFFSET + ST_NUMTURNFACES; // 5
const ST_EVILGRINOFFSET: usize = ST_OUCHOFFSET + 1; // 6
const ST_RAMPAGEOFFSET: usize = ST_EVILGRINOFFSET + 1; // 7
const ST_GODFACE: usize = ST_NUMPAINFACES * ST_FACESTRIDE; // 40
const ST_DEADFACE: usize = ST_GODFACE + 1; // 41

const ST_EVILGRINCOUNT: i32 = 2 * TICRATE; // 70
const ST_STRAIGHTFACECOUNT: i32 = TICRATE / 2; // 17
const ST_TURNCOUNT: i32 = 1 * TICRATE; // 35
const ST_RAMPAGEDELAY: i32 = 2 * TICRATE; // 70
const ST_MUCHPAIN: i32 = 20;

/// Cached WAD patches & face state machine for the 320x32 Vanilla status bar (`st_stuff.c`).
pub struct StatusBar {
    sbar: Vec<u8>,
    armsbg: Vec<u8>,
    tallnum: [Vec<u8>; 10],
    shortnum: [Vec<u8>; 10],
    tallminus: Vec<u8>,
    tallpercent: Vec<u8>,
    arms_gray: [Vec<u8>; 6],
    keys: [Vec<u8>; 6],
    faces: Vec<Vec<u8>>,
    // Face animation state (`ST_updateFaceWidget`)
    face_index: usize,
    face_count: i32,
    old_health: i32,
    old_weapons_owned: [bool; 9],
    last_attack_down: i32,
    priority: i32,
    /// Isolated `M_Random()` index (`st_stuff.c:992`) — never touches `P_Random()`.
    m_rnd_index: u8,
}

impl StatusBar {
    pub fn load<'a, F>(mut get_lump: F) -> Self
    where
        F: FnMut(&str) -> Option<&'a [u8]>,
    {
        let load = |get: &mut F, name: &str| -> Vec<u8> {
            get(name).map(|s| s.to_vec()).unwrap_or_default()
        };

        let tallnum = std::array::from_fn(|i| load(&mut get_lump, &format!("STTNUM{i}")));
        let shortnum = std::array::from_fn(|i| load(&mut get_lump, &format!("STYSNUM{i}")));
        let tallminus = load(&mut get_lump, "STTMINUS");
        let arms_gray = std::array::from_fn(|i| load(&mut get_lump, &format!("STGNUM{}", i + 2)));
        let keys = std::array::from_fn(|i| load(&mut get_lump, &format!("STKEYS{i}")));

        // Load all 42 face patches in exact Vanilla order (`ST_loadGraphics`, `st_stuff.c:1176-1198`).
        let mut faces = Vec::with_capacity(ST_NUMFACES);
        for i in 0..ST_NUMPAINFACES {
            for j in 0..ST_NUMSTRAIGHTFACES {
                faces.push(load(&mut get_lump, &format!("STFST{i}{j}")));
            }
            faces.push(load(&mut get_lump, &format!("STFTR{i}0"))); // turn right
            faces.push(load(&mut get_lump, &format!("STFTL{i}0"))); // turn left
            faces.push(load(&mut get_lump, &format!("STFOUCH{i}"))); // ouch!
            faces.push(load(&mut get_lump, &format!("STFEVL{i}"))); // evil grin ;)
            faces.push(load(&mut get_lump, &format!("STFKILL{i}"))); // pissed off
        }
        faces.push(load(&mut get_lump, "STFGOD0"));
        faces.push(load(&mut get_lump, "STFDEAD0"));

        Self {
            sbar: load(&mut get_lump, "STBAR"),
            armsbg: load(&mut get_lump, "STARMS"),
            tallnum,
            shortnum,
            tallminus,
            tallpercent: load(&mut get_lump, "STTPRCNT"),
            arms_gray,
            keys,
            faces,
            face_index: 0,
            face_count: 0,
            old_health: -1,
            old_weapons_owned: [false; 9],
            last_attack_down: -1,
            priority: 0,
            m_rnd_index: 0,
        }
    }

    /// Vanilla `ST_Start` / `ST_initData` (`st_stuff.c:1249-1278`): reset face state on level start.
    pub fn start(&mut self, body: &PlayerBody) {
        self.face_index = 0;
        self.face_count = 0;
        self.old_health = -1;
        self.old_weapons_owned = body.weapons.owned;
        self.last_attack_down = -1;
        self.priority = 0;
    }

    /// Vanilla `ST_calcPainOffset` (`st_stuff.c:729-743`).
    #[inline]
    fn calc_pain_offset(health: i32) -> usize {
        let h = health.clamp(0, 100);
        ST_FACESTRIDE * (((100 - h) * ST_NUMPAINFACES as i32) / 101) as usize
    }

    /// Vanilla `ST_Ticker` + `ST_updateFaceWidget` (`st_stuff.c:752-922, 988-996`).
    pub fn tick(&mut self, body: &PlayerBody) {
        self.m_rnd_index = self.m_rnd_index.wrapping_add(1);
        let st_randomnumber = RNDTABLE[self.m_rnd_index as usize];

        if self.priority < 10 {
            // dead
            if body.health <= 0 {
                self.priority = 9;
                self.face_index = ST_DEADFACE;
                self.face_count = 1;
            }
        }

        if self.priority < 9 {
            if body.bonuscount > 0 {
                // picking up bonus: check if a new weapon was acquired
                let mut do_evil_grin = false;
                for i in 0..9 {
                    if self.old_weapons_owned[i] != body.weapons.owned[i] {
                        do_evil_grin = true;
                        self.old_weapons_owned[i] = body.weapons.owned[i];
                    }
                }
                if do_evil_grin {
                    // evil grin if just picked up weapon
                    self.priority = 8;
                    self.face_count = ST_EVILGRINCOUNT;
                    self.face_index = Self::calc_pain_offset(body.health) + ST_EVILGRINOFFSET;
                }
            }
        }

        if self.priority < 8 {
            if body.damagecount > 0 {
                if let Some((att_x, att_y)) = body.attacker_pos {
                    // being attacked by external source
                    self.priority = 7;

                    // Fixed Vanilla reversed subtraction (`st_stuff.c:807`):
                    // `oldhealth - health > ST_MUCHPAIN` reveals the ouch face
                    // on a large health loss.
                    if self.old_health - body.health > ST_MUCHPAIN {
                        self.face_count = ST_TURNCOUNT;
                        self.face_index = Self::calc_pain_offset(body.health) + ST_OUCHOFFSET;
                    } else {
                        let badguyangle = point_to_angle2(body.x, body.y, att_x, att_y);
                        let (diffang, turn_right) = if badguyangle > body.angle {
                            let d = badguyangle.wrapping_sub(body.angle);
                            (d, d > ANG180)
                        } else {
                            let d = body.angle.wrapping_sub(badguyangle);
                            (d, d <= ANG180)
                        };

                        self.face_count = ST_TURNCOUNT;
                        self.face_index = Self::calc_pain_offset(body.health);

                        if diffang < ANG45 {
                            // head-on
                            self.face_index += ST_RAMPAGEOFFSET;
                        } else if turn_right {
                            // turn face right
                            self.face_index += ST_TURNOFFSET;
                        } else {
                            // turn face left
                            self.face_index += ST_TURNOFFSET + 1;
                        }
                    }
                }
            }
        }

        if self.priority < 7 {
            // getting hurt because of your own damn stupidity (slime, barrel, self-rocket)
            if body.damagecount > 0 {
                // Fixed Vanilla reversed subtraction (`st_stuff.c:860`):
                // `oldhealth - health > ST_MUCHPAIN` reveals the ouch face
                // on a large health loss.
                if self.old_health - body.health > ST_MUCHPAIN {
                    self.priority = 7;
                    self.face_count = ST_TURNCOUNT;
                    self.face_index = Self::calc_pain_offset(body.health) + ST_OUCHOFFSET;
                } else {
                    self.priority = 6;
                    self.face_count = ST_TURNCOUNT;
                    self.face_index = Self::calc_pain_offset(body.health) + ST_RAMPAGEOFFSET;
                }
            }
        }

        if self.priority < 6 {
            // rapid firing
            if body.attackdown {
                if self.last_attack_down == -1 {
                    self.last_attack_down = ST_RAMPAGEDELAY;
                } else {
                    self.last_attack_down -= 1;
                    if self.last_attack_down == 0 {
                        self.priority = 5;
                        self.face_index = Self::calc_pain_offset(body.health) + ST_RAMPAGEOFFSET;
                        self.face_count = 1;
                        self.last_attack_down = 1;
                    }
                }
            } else {
                self.last_attack_down = -1;
            }
        }

        if self.priority < 5 {
            // invulnerability / god mode (`doom_og/st_stuff.c:897-909`)
            if (body.cheats & doom_sim::cheats::CF_GODMODE) != 0 || body.invulnerability_tics > 0 {
                self.priority = 4;
                self.face_index = ST_GODFACE;
                self.face_count = 1;
            }
        }

        // look left or look right if the facecount has timed out
        if self.face_count == 0 {
            self.face_index = Self::calc_pain_offset(body.health) + (st_randomnumber % 3) as usize;
            self.face_count = ST_STRAIGHTFACECOUNT;
            self.priority = 0;
        }

        self.face_count -= 1;
        self.old_health = body.health;
    }

    /// Draw the full status bar into `fb` (`st_stuff.c` coordinates).
    pub fn draw(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], body: &PlayerBody) {
        // Background bar & arms panel
        fb.draw_patch(pal_u32, 0, VIRTUAL_VIEW_HEIGHT as i32, &self.sbar);
        fb.draw_patch(pal_u32, 104, 168, &self.armsbg);

        // Ready weapon ammo (right-aligned at x=44, y=171)
        let ammo_type = WeaponState::weapon_ammo_type(body.weapons.ready_weapon);
        if ammo_type != AM_NOAMMO {
            self.draw_num(fb, pal_u32, 44, 171, body.weapons.ammo[ammo_type], 3, true);
        }

        // Health & armor
        self.draw_num(fb, pal_u32, 90, 171, body.health, 3, true);
        fb.draw_patch(pal_u32, 90, 171, &self.tallpercent);
        self.draw_num(fb, pal_u32, 221, 171, body.armorpoints, 3, true);
        fb.draw_patch(pal_u32, 221, 171, &self.tallpercent);

        // Arms ownership (weapons 2..=7 -> indices 1..=6)
        for i in 0..6 {
            let x = 111 + (i as i32 % 3) * 12;
            let y = 172 + (i as i32 / 3) * 10;
            if body.weapons.owned[i + 1] {
                fb.draw_patch(pal_u32, x, y, &self.shortnum[i + 2]);
            } else {
                fb.draw_patch(pal_u32, x, y, &self.arms_gray[i]);
            }
        }

        // Face
        if let Some(face_patch) = self.faces.get(self.face_index) {
            fb.draw_patch(pal_u32, 143, 168, face_patch);
        }

        // Keycards / skulls (slots 0=blue, 1=yellow, 2=red)
        let key_y = [171, 181, 191];
        for i in 0..3 {
            if body.cards[i + 3] {
                fb.draw_patch(pal_u32, 239, key_y[i], &self.keys[i + 3]);
            } else if body.cards[i] {
                fb.draw_patch(pal_u32, 239, key_y[i], &self.keys[i]);
            }
        }

        // 4 ammo counters & max ammo (clip, shell, cell, missile)
        let ammo_y = [173, 179, 191, 185];
        for i in 0..4 {
            self.draw_num(fb, pal_u32, 288, ammo_y[i], body.weapons.ammo[i], 3, false);
            self.draw_num(
                fb,
                pal_u32,
                314,
                ammo_y[i],
                body.weapons.max_ammo[i],
                3,
                false,
            );
        }
    }

    fn draw_num(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        mut x: i32,
        y: i32,
        mut num: i32,
        max_digits: i32,
        tall: bool,
    ) {
        let font = if tall { &self.tallnum } else { &self.shortnum };
        if font[0].len() < 2 {
            return;
        }
        let w = i16::from_le_bytes([font[0][0], font[0][1]]) as i32;
        if w <= 0 {
            return;
        }
        let neg = num < 0;
        if neg {
            num = -num;
        }
        if num == 0 {
            fb.draw_patch(pal_u32, x - w, y, &font[0]);
            return;
        }
        let mut digits = max_digits;
        while num > 0 && digits > 0 {
            x -= w;
            fb.draw_patch(pal_u32, x, y, &font[(num % 10) as usize]);
            num /= 10;
            digits -= 1;
        }
        if neg && tall && !self.tallminus.is_empty() {
            fb.draw_patch(pal_u32, x - 8, y, &self.tallminus);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doom_sim::cheats::{CF_GODMODE, INVULNTICS};
    use doom_sim::fixed::Fixed;

    fn test_body() -> PlayerBody {
        PlayerBody::spawn(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::from_int(128), 0)
    }

    #[test]
    fn god_mode_and_invulnerability_show_god_face() {
        let mut sbar = StatusBar::load(|_| None);

        let mut body = test_body();
        body.cheats |= CF_GODMODE;
        sbar.tick(&body);
        assert_eq!(sbar.face_index, ST_GODFACE);

        // Clearing god mode returns to normal face animation once the
        // one-tic god face countdown expires.
        sbar.priority = 0;
        sbar.face_count = 0;
        body.cheats &= !CF_GODMODE;
        sbar.tick(&body);
        assert_ne!(sbar.face_index, ST_GODFACE);

        // Invulnerability power keeps the same Vanilla god face behavior.
        sbar.priority = 0;
        sbar.face_count = 0;
        body.invulnerability_tics = INVULNTICS;
        sbar.tick(&body);
        assert_eq!(sbar.face_index, ST_GODFACE);
    }

    #[test]
    fn ouch_face_requires_health_loss_above_muchpain() {
        let mut sbar = StatusBar::load(|_| None);
        let mut body = test_body();
        body.health = 100;
        sbar.old_health = 100;

        // Self-damage at exactly ST_MUCHPAIN is not enough for the ouch face.
        body.attacker_pos = None;
        body.damagecount = 1;
        body.health = 80;
        sbar.priority = 0;
        sbar.tick(&body);
        assert_eq!(sbar.priority, 6);
        assert_eq!(sbar.face_index % ST_FACESTRIDE, ST_RAMPAGEOFFSET);

        // One more point of loss reveals the ouch face.
        sbar.old_health = 100;
        sbar.priority = 0;
        body.health = 79;
        sbar.tick(&body);
        assert_eq!(sbar.priority, 7);
        assert_eq!(sbar.face_index % ST_FACESTRIDE, ST_OUCHOFFSET);
        assert_eq!(
            sbar.face_index,
            StatusBar::calc_pain_offset(79) + ST_OUCHOFFSET
        );

        // External attacker path uses the same corrected subtraction.
        body.attacker_pos = Some((Fixed::ZERO, Fixed::ZERO));
        sbar.old_health = 100;
        sbar.priority = 0;
        body.health = 70;
        sbar.tick(&body);
        assert_eq!(sbar.priority, 7);
        assert_eq!(sbar.face_index % ST_FACESTRIDE, ST_OUCHOFFSET);
        assert_eq!(
            sbar.face_index,
            StatusBar::calc_pain_offset(70) + ST_OUCHOFFSET
        );

        // Small external hit still turns/rampages instead of ouching.
        sbar.old_health = 100;
        sbar.priority = 0;
        body.health = 90;
        sbar.tick(&body);
        assert_eq!(sbar.priority, 7);
        assert_ne!(sbar.face_index % ST_FACESTRIDE, ST_OUCHOFFSET);
    }
}