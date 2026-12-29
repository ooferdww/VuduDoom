use std::cell::RefCell;

use crate::render::textures::{clip_patch_post_length, next_patch_post_top};
use crate::render::{
    ContentRect, Framebuffer, BLACK_PIXEL, VIRTUAL_VIEW_HEIGHT, VIRTUAL_WIDTH,
};
use doom_sim::player::PlayerBody;
use doom_sim::rng::RNDTABLE;
use doom_sim::tables::{point_to_angle2, ANG180, ANG45};
use doom_sim::weapons::AM_NOAMMO;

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
    /// Per-game 64x64 backdrop flat (`GRNROCK` Commercial / `FLOOR7_2`
    /// Doom 1). `None` falls back to opaque black in the wings.
    backdrop: Option<[u8; 4096]>,
    sbar: Vec<u8>,
    /// True when `sbar` is a standard opaque `320x32` patch covering every
    /// pixel of the centered statusbar band, allowing the backdrop fill under
    /// it to be skipped without changing output pixels.
    sbar_opaque_full: bool,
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
    /// Cached static statusbar band (backdrop wings + STBAR + arms panel).
    /// Dynamic widgets (digits, face, keys, owned weapons) are redrawn each
    /// frame after restoring this base. Keyed by layout and active palette.
    base_cache: RefCell<Option<StatusBarBaseCache>>,
    /// Fully composited statusbar band keyed by all draw-visible player
    /// state. When only interpolation frames advance between sim tics the
    /// pixels are identical, so a single band copy replaces all widget blits.
    frame_cache: RefCell<Option<StatusBarFrameCache>>,
}

struct StatusBarBaseCache {
    width: usize,
    height: usize,
    top: usize,
    band_height: usize,
    content: ContentRect,
    palette: [u32; 256],
    pixels: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct StatusBarKey {
    ready_weapon: usize,
    face_index: usize,
    health: i32,
    armorpoints: i32,
    owned: [bool; 9],
    ammo: [i32; 4],
    max_ammo: [i32; 4],
    cards: [bool; 6],
}

struct StatusBarFrameCache {
    width: usize,
    height: usize,
    top: usize,
    band_height: usize,
    content: ContentRect,
    palette: [u32; 256],
    key: StatusBarKey,
    pixels: Vec<u32>,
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

        let sbar = load(&mut get_lump, "STBAR");
        let sbar_opaque_full = patch_covers_rect_opaque(&sbar, VIRTUAL_WIDTH, 32);
        Self {
            backdrop: None,
            sbar,
            sbar_opaque_full,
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
            base_cache: RefCell::new(None),
            frame_cache: RefCell::new(None),
        }
    }

    /// Share the game backdrop flat loaded for the active WAD stack/mode
    /// (`ViewBorder` receives the same flat from `main.rs`).
    pub fn set_backdrop(&mut self, backdrop: Option<[u8; 4096]>) {
        self.backdrop = backdrop;
        self.base_cache.get_mut().take();
        self.frame_cache.get_mut().take();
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
            if (body.cheats & doom_sim::cheats::CF_GODMODE) != 0 || body.invulnerability_tics != 0 {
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
    ///
    /// The full-width statusbar band is filled first with the game backdrop
    /// flat tiled on the gameplay virtual grid (320 columns across the full
    /// target width, 200 rows over the centered 4:3 content height); the 4:3
    /// STBAR/widgets are then drawn centered over it via the normal content
    /// mapping. At 4:3 targets there are no wings, so this matches Vanilla.
    pub fn draw(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], body: &PlayerBody) {
        let _ = self.draw_region(fb, pal_u32, body, false);
    }

    /// Draw the statusbar band with a caller-tracked resident flag. When the
    /// cached composited band matches the current key and `band_intact` is
    /// true, the framebuffer still holds the exact band (including any caller
    /// wing overlay), so the whole copy is skipped. Returns `true` when the
    /// band was rewritten/copied (caller overlays on the wings must then be
    /// redrawn), or `false` when the intact band was left untouched.
    pub fn draw_region(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        body: &PlayerBody,
        band_intact: bool,
    ) -> bool {
        let layout = fb.layout();
        let sb_top = layout.statusbar_top().min(fb.height);
        let sb_bottom = layout.statusbar_bottom().min(fb.height);
        let band = ContentRect {
            x: 0,
            y: sb_top,
            width: fb.width,
            height: sb_bottom.saturating_sub(sb_top),
        };
        // When STBAR opaquely covers the full centered content band, only the
        // widescreen wings actually need the backdrop fill; the centered
        // pixels are overwritten by the patch below.
        let skip_content = if self.sbar_opaque_full && band.height > 0 {
            let x0 = layout.content.x.clamp(0, fb.width);
            let x1 = layout.content.right().clamp(0, fb.width);
            let y0 = sb_top.max(layout.statusbar_top());
            let y1 = sb_bottom.min(layout.statusbar_bottom());
            (x0 < x1 && y0 < y1).then_some(ContentRect {
                x: x0,
                y: y0,
                width: x1 - x0,
                height: y1 - y0,
            })
        } else {
            None
        };
        let band_height = sb_bottom.saturating_sub(sb_top);
        let key = StatusBarKey {
            ready_weapon: body.weapons.ready_weapon,
            face_index: self.face_index,
            health: body.health,
            armorpoints: body.armorpoints,
            owned: body.weapons.owned,
            ammo: body.weapons.ammo,
            max_ammo: body.weapons.max_ammo,
            cards: body.cards,
        };
        if band_height > 0 {
            let cache = self.frame_cache.borrow();
            if let Some(cached) = cache.as_ref() {
                if cached.width == fb.width
                    && cached.height == fb.height
                    && cached.top == sb_top
                    && cached.band_height == band_height
                    && cached.content == layout.content
                    && cached.palette == *pal_u32
                    && cached.key == key
                {
                    if band_intact {
                        return false;
                    }
                    for y in 0..band_height {
                        let dst = (sb_top + y) * fb.width;
                        let src = y * fb.width;
                        fb.pixels[dst..dst + fb.width]
                            .copy_from_slice(&cached.pixels[src..src + fb.width]);
                    }
                    return true;
                }
            }
        }
        let mut base_cached = false;
        if band_height > 0 {
            let cache = self.base_cache.borrow();
            if let Some(cached) = cache.as_ref() {
                if cached.width == fb.width
                    && cached.height == fb.height
                    && cached.top == sb_top
                    && cached.band_height == band_height
                    && cached.content == layout.content
                    && cached.palette == *pal_u32
                {
                    for y in 0..band_height {
                        let dst = (sb_top + y) * fb.width;
                        let src = y * fb.width;
                        fb.pixels[dst..dst + fb.width]
                            .copy_from_slice(&cached.pixels[src..src + fb.width]);
                    }
                    base_cached = true;
                }
            }
        }
        if !base_cached {
            if let Some(flat) = &self.backdrop {
                if let Some(skip) = skip_content {
                    fb.fill_flat_64_virtual_grid_skip(pal_u32, flat, &layout, band, skip);
                } else {
                    fb.fill_flat_64_virtual_grid(pal_u32, flat, &layout, band);
                }
            } else if let Some(skip) = skip_content {
                fb.fill_rect_u32_skip(band, skip, BLACK_PIXEL);
            } else {
                fb.fill_rect_u32(band, BLACK_PIXEL);
            }

            // Background bar & arms panel
            fb.draw_patch(pal_u32, 0, VIRTUAL_VIEW_HEIGHT as i32, &self.sbar);
            fb.draw_patch(pal_u32, 104, 168, &self.armsbg);

            if band_height > 0 {
                let mut base = Vec::with_capacity(fb.width * band_height);
                for y in 0..band_height {
                    let src = (sb_top + y) * fb.width;
                    base.extend_from_slice(&fb.pixels[src..src + fb.width]);
                }
                *self.base_cache.borrow_mut() = Some(StatusBarBaseCache {
                    width: fb.width,
                    height: fb.height,
                    top: sb_top,
                    band_height,
                    content: layout.content,
                    palette: *pal_u32,
                    pixels: base,
                });
            }
        }

        // Ready weapon ammo (right-aligned at x=44, y=171)
        let ammo_type = body.weapons.ammo_type_for(body.weapons.ready_weapon);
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

        if band_height > 0 {
            let frame_len = fb.width * band_height;
            let mut cache = self.frame_cache.borrow_mut();
            let reuse = cache
                .as_ref()
                .is_some_and(|cached| cached.pixels.len() == frame_len);
            if reuse {
                let cached = cache.as_mut().expect("checked above");
                for y in 0..band_height {
                    let src = (sb_top + y) * fb.width;
                    let dst = y * fb.width;
                    cached.pixels[dst..dst + fb.width]
                        .copy_from_slice(&fb.pixels[src..src + fb.width]);
                }
                cached.width = fb.width;
                cached.height = fb.height;
                cached.top = sb_top;
                cached.band_height = band_height;
                cached.content = layout.content;
                cached.palette = *pal_u32;
                cached.key = key;
            } else {
                let mut frame = Vec::with_capacity(frame_len);
                for y in 0..band_height {
                    let src = (sb_top + y) * fb.width;
                    frame.extend_from_slice(&fb.pixels[src..src + fb.width]);
                }
                *cache = Some(StatusBarFrameCache {
                    width: fb.width,
                    height: fb.height,
                    top: sb_top,
                    band_height,
                    content: layout.content,
                    palette: *pal_u32,
                    key,
                    pixels: frame,
                });
            }
        }
        true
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

/// Returns true when `patch` has the expected `width x height` dimensions and
/// every virtual pixel is covered by an opaque post (no transparent gaps).
fn patch_covers_rect_opaque(patch: &[u8], width: usize, height: usize) -> bool {
    if height > 64 || patch.len() < 8 {
        return false;
    }
    let pw = i16::from_le_bytes([patch[0], patch[1]]) as i32;
    let ph = i16::from_le_bytes([patch[2], patch[3]]) as i32;
    let left_offset = i16::from_le_bytes([patch[4], patch[5]]) as i32;
    let top_offset = i16::from_le_bytes([patch[6], patch[7]]) as i32;
    if pw != width as i32 || ph != height as i32 || left_offset != 0 || top_offset != 0 {
        return false;
    }
    let table_end = 8usize.saturating_add(width.saturating_mul(4));
    if patch.len() < table_end {
        return false;
    }
    for col in 0..width {
        let ofs_pos = 8 + col * 4;
        let mut pos = u32::from_le_bytes([
            patch[ofs_pos],
            patch[ofs_pos + 1],
            patch[ofs_pos + 2],
            patch[ofs_pos + 3],
        ]) as usize;
        let mut covered = 0u64;
        let mut prev_top = -1i32;
        while pos < patch.len() {
            let topdelta = patch[pos];
            if topdelta == 0xff {
                break;
            }
            if pos + 3 >= patch.len() {
                return false;
            }
            let raw_length = patch[pos + 1] as usize;
            let data_start = pos + 3;
            if data_start + raw_length + 1 > patch.len() {
                return false;
            }
            let abs_top = next_patch_post_top(&mut prev_top, topdelta);
            let length = clip_patch_post_length(height as i32, abs_top, raw_length);
            if length > 0 && abs_top >= 0 && (abs_top as usize) < height {
                let end = (abs_top as usize + length).min(height);
                let count = end - abs_top as usize;
                let mask = if count >= 64 {
                    u64::MAX
                } else {
                    ((1u64 << count) - 1) << (abs_top as usize)
                };
                covered |= mask;
            }
            pos = data_start + raw_length + 1;
        }
        let full = if height >= 64 {
            u64::MAX
        } else {
            (1u64 << height) - 1
        };
        if covered != full {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use doom_sim::cheats::{CF_GODMODE, INVULNTICS};
    use doom_sim::fixed::Fixed;

    fn test_body() -> PlayerBody {
        PlayerBody::spawn(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::from_int(128), 0)
    }

    fn test_pal_u32() -> [u32; 256] {
        let mut pal = [0u32; 256];
        for (i, slot) in pal.iter_mut().enumerate().skip(1) {
            *slot = 0x0001_0000 | ((i as u32) << 8) | (255 - i as u32);
        }
        pal
    }

    fn test_flat() -> [u8; 4096] {
        let mut flat = [0u8; 4096];
        for y in 0..64 {
            for x in 0..64 {
                // Unique-ish non-black palette indices so tile phase and
                // wraparound mistakes show up immediately.
                flat[y * 64 + x] = (((x * 7 + y * 13) % 251) + 1) as u8;
            }
        }
        flat
    }

    fn test_statusbar(backdrop: Option<[u8; 4096]>) -> StatusBar {
        use crate::render::test_solid_patch;
        use std::collections::HashMap;

        let mut patches: HashMap<&str, Vec<u8>> = HashMap::new();
        patches.insert("STBAR", test_solid_patch(320, 32, 0, 0, 5));
        let mut sbar = StatusBar::load(|name| patches.get(name).map(|v| v.as_slice()));
        sbar.set_backdrop(backdrop);
        sbar
    }

    fn expected_wing_tile_index(layout: &crate::render::FrameLayout, x: usize, y: usize) -> usize {
        use crate::render::{VIRTUAL_HEIGHT, VIRTUAL_WIDTH};
        // Horizontal virtual grid spans the full target width (320 columns),
        // while vertical 200 rows span the centered 4:3 content height.
        let vx = ((x as i64 * VIRTUAL_WIDTH as i64).div_euclid(layout.target_width as i64))
            .rem_euclid(64);
        let vy = (((y as i64 - layout.content.y as i64) * VIRTUAL_HEIGHT as i64)
            .div_euclid(layout.content.height as i64))
        .rem_euclid(64);
        (vy * 64 + vx) as usize
    }

    #[test]
    fn statusbar_without_backdrop_uses_black_wings_and_keeps_content_band() {
        use crate::render::FrameLayout;

        let pal = test_pal_u32();
        let sbar = test_statusbar(None);
        let body = test_body();
        let sentinel = 0x00CAFEB0;

        for (fb_w, fb_h) in [(1920usize, 1080usize), (1280, 1024)] {
            let layout = FrameLayout::new(fb_w, fb_h);
            let mut fb = Framebuffer::new(fb_w, fb_h);
            fb.clear_u32(sentinel);
            sbar.draw(&mut fb, &pal, &body);
            for y in 0..fb_h {
                for x in 0..fb_w {
                    let in_content_x =
                        x >= layout.content.x && x < layout.content.right();
                    let in_band = y >= layout.statusbar_top()
                        && y < layout.statusbar_bottom();
                    let expected = if in_band && in_content_x {
                        pal[5]
                    } else if in_band {
                        BLACK_PIXEL
                    } else {
                        sentinel
                    };
                    assert_eq!(
                        fb.pixels[y * fb_w + x],
                        expected,
                        "{fb_w}x{fb_h} pixel ({x},{y})"
                    );
                }
            }
            // 5:4 has a 32px bottom letterbox below content; ensure it stays
            // untouched along with any side bars.
            if fb_h > layout.content.height {
                assert_eq!(fb.pixels[(fb_h - 1) * fb_w], sentinel);
            }
        }
    }

    #[test]
    fn statusbar_region_skip_preserves_intact_band_and_redraws_when_dirty() {
        use crate::render::FrameLayout;

        let pal = test_pal_u32();
        let sbar = test_statusbar(Some(test_flat()));
        let body = test_body();
        let (fb_w, fb_h) = (1280usize, 720usize);
        let layout = FrameLayout::new(fb_w, fb_h);
        let top = layout.statusbar_top();
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(0x00CAFEB0);
        // First draw populates the band/cache.
        assert!(sbar.draw_region(&mut fb, &pal, &body, false));
        let expected = fb.pixels.clone();
        let sample_x = fb_w / 2;
        let sample_y = top + 2;
        let sample_idx = sample_y * fb_w + sample_x;
        let scribble = expected[sample_idx] ^ 0x0000_0001;
        fb.pixels[sample_idx] = scribble;

        // Intact band + matching key: skip the copy entirely.
        assert!(!sbar.draw_region(&mut fb, &pal, &body, true));
        assert_eq!(fb.pixels[sample_idx], scribble);

        // Dirty band: copy the cached band back and report a rewrite so any
        // caller wing overlay is redrawn.
        assert!(sbar.draw_region(&mut fb, &pal, &body, false));
        assert_eq!(fb.pixels, expected);

        // Changed player key also forces a rewrite even when the band was
        // flagged intact.
        let mut changed = test_body();
        changed.health = 50;
        assert!(sbar.draw_region(&mut fb, &pal, &changed, true));
    }

    #[test]
    fn statusbar_wings_tile_backdrop_across_full_width_on_virtual_grid() {
        use crate::render::FrameLayout;

        let pal = test_pal_u32();
        let flat = test_flat();
        let sbar = test_statusbar(Some(flat));
        let body = test_body();
        let sentinel = 0x00CAFEB0;

        for (fb_w, fb_h) in [
            (640usize, 480usize),   // 4:3: no wings
            (1920, 1080),           // 16:9
            (2560, 1080),           // 21:9
            (3440, 1440),           // ultrawide
            (1280, 1024),           // 5:4 letterboxed, no side wings
        ] {
            // Sanity-pin the reference scale at 1080p: the backdrop uses 6px
            // horizontal texels (full 1920/320 grid), not the 4.5px content
            // grid that made wing rocks too small.
            if (fb_w, fb_h) == (1920, 1080) {
                let layout = FrameLayout::new(fb_w, fb_h);
                let top = layout.statusbar_top();
                let base = expected_wing_tile_index(&layout, 0, top);
                assert_eq!(base % 64, 0);
                assert_eq!(expected_wing_tile_index(&layout, 5, top), base);
                assert_eq!(expected_wing_tile_index(&layout, 6, top), base + 1);
            }
            let layout = FrameLayout::new(fb_w, fb_h);
            let mut fb = Framebuffer::new(fb_w, fb_h);
            fb.clear_u32(sentinel);
            sbar.draw(&mut fb, &pal, &body);

            let mut wing_pixels = 0usize;
            let mut first_wing_color = None;
            for y in 0..fb_h {
                for x in 0..fb_w {
                    let in_content_x =
                        x >= layout.content.x && x < layout.content.right();
                    let in_band = y >= layout.statusbar_top()
                        && y < layout.statusbar_bottom();
                    let expected = if in_band && in_content_x {
                        // STBAR content stays in the centered 4:3 band and is
                        // not stretched across the wings.
                        pal[5]
                    } else if in_band {
                        wing_pixels += 1;
                        let idx = expected_wing_tile_index(&layout, x, y);
                        first_wing_color.get_or_insert(pal[flat[idx] as usize]);
                        pal[flat[idx] as usize]
                    } else {
                        sentinel
                    };
                    assert_eq!(
                        fb.pixels[y * fb_w + x],
                        expected,
                        "{fb_w}x{fb_h} pixel ({x},{y})"
                    );
                }
            }
            if layout.content.width < fb_w {
                assert!(wing_pixels > 0, "expected wings at {fb_w}x{fb_h}");
                assert_ne!(
                    first_wing_color,
                    Some(pal[0]),
                    "wings must not fall back to black at {fb_w}x{fb_h}"
                );
            } else {
                assert_eq!(wing_pixels, 0, "unexpected wings at {fb_w}x{fb_h}");
            }
        }
    }

    #[test]
    fn statusbar_wings_follow_palette_gamma() {
        use crate::render::{
            ColorTables, FrameLayout, Palette, NUM_GAMMA_LEVELS, NUM_PALETTES,
        };

        let mut playpal = vec![0u8; NUM_PALETTES * 768];
        for i in 0..256usize {
            playpal[i * 3] = i as u8;
            playpal[i * 3 + 1] = (255 - i) as u8;
            playpal[i * 3 + 2] = ((i * 3) % 256) as u8;
        }
        let palette = Palette::from_playpal(&playpal);
        let gamma0 = ColorTables::build(&palette, &[], 0);
        let gamma_last = ColorTables::build(&palette, &[], NUM_GAMMA_LEVELS - 1);
        let flat = test_flat();
        let sbar = test_statusbar(Some(flat));
        let body = test_body();
        let (fb_w, fb_h) = (1280usize, 720usize);
        let layout = FrameLayout::new(fb_w, fb_h);
        let sample_x = 8usize;
        let sample_y = layout.statusbar_top() + 4;
        let idx = expected_wing_tile_index(&layout, sample_x, sample_y);
        assert!(sample_x < layout.content.x, "sample must be in left wing");

        let mut wing_colors = [0u32; 2];
        for (g, tables) in [&gamma0, &gamma_last].into_iter().enumerate() {
            let mut fb = Framebuffer::new(fb_w, fb_h);
            fb.clear_u32(0);
            sbar.draw(&mut fb, &tables.pal_u32, &body);
            assert_eq!(
                fb.pixels[sample_y * fb_w + sample_x],
                tables.pal_u32[flat[idx] as usize],
                "gamma table {g} wing resolution"
            );
            wing_colors[g] = fb.pixels[sample_y * fb_w + sample_x];
        }
        assert_ne!(
            wing_colors[0], wing_colors[1],
            "wings must resolve through the active gamma-baked palette"
        );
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

    #[test]
    fn opaque_sbar_detection_requires_full_320x32_coverage() {
        use crate::render::test_solid_patch;
        let solid = test_solid_patch(320, 32, 0, 0, 5);
        assert!(patch_covers_rect_opaque(&solid, VIRTUAL_WIDTH, 32));
        assert!(!patch_covers_rect_opaque(&solid, VIRTUAL_WIDTH, 31));
        let narrow = test_solid_patch(319, 32, 0, 0, 5);
        assert!(!patch_covers_rect_opaque(&narrow, VIRTUAL_WIDTH, 32));
        // One column missing its lower half must fail opaque coverage.
        let mut gap = vec![0u8; 8 + 320 * 4];
        gap[0..2].copy_from_slice(&320i16.to_le_bytes());
        gap[2..4].copy_from_slice(&32i16.to_le_bytes());
        for col in 0..320usize {
            let ofs = gap.len() as u32;
            gap[8 + col * 4..8 + col * 4 + 4].copy_from_slice(&ofs.to_le_bytes());
            let len = if col == 123 { 16usize } else { 32usize };
            gap.push(0);
            gap.push(len as u8);
            gap.push(0);
            gap.extend(std::iter::repeat(5u8).take(len));
            gap.push(0);
            gap.push(0xff);
        }
        assert!(!patch_covers_rect_opaque(&gap, VIRTUAL_WIDTH, 32));
    }
}