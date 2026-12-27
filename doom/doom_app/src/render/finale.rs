use doom_sim::deh::DehState;
use doom_sim::game_tables::GameTables;
use doom_sim::intermission::{
    Finale, GameMode, CAST_NAME_KEYS, CAST_NAME_KEYS_DOOM1,
};
use doom_wad::stack::WadStack;

use crate::render::hud::Mission;
use crate::render::textures::TextureAtlas;
use crate::render::{Framebuffer, VIRTUAL_HEIGHT, VIRTUAL_WIDTH};

const TEXTSPEED: i32 = 3;
const HU_FONTSTART: u8 = b'!'; // 33
const HU_FONTEND: u8 = b'_';   // 95
const HU_FONTSIZE: usize = (HU_FONTEND - HU_FONTSTART + 1) as usize; // 63

/// BEX key for the Doom 1 finale text of `episode`.
fn doom1_finale_text_key(episode: u8) -> &'static str {
    match episode {
        1 => "E1TEXT",
        2 => "E2TEXT",
        3 => "E3TEXT",
        4 => "E4TEXT",
        _ => "E1TEXT",
    }
}

/// Returns the byte length of the current Doom 1 finale text for `episode` (1..=4).
pub fn doom1_finale_text_len(episode: u8, deh: &DehState) -> usize {
    deh.string_c_bytes(doom1_finale_text_key(episode)).len()
}

/// Returns the byte length of the commercial finale text for `current_map`.
pub fn commercial_finale_text_len(mission: Mission, current_map: u8, deh: &DehState) -> usize {
    deh.string_c_bytes(commercial_finale_text_key(mission, current_map))
        .len()
}

#[inline]
fn commercial_finale_text_key(mission: Mission, current_map: u8) -> &'static str {
    let index = match current_map {
        6 => 1,
        11 => 2,
        20 => 3,
        30 => 4,
        15 => 5,
        31 => 6,
        _ => 1,
    };
    match mission {
        Mission::Tnt => match index {
            1 => "T1TEXT",
            2 => "T2TEXT",
            3 => "T3TEXT",
            4 => "T4TEXT",
            5 => "T5TEXT",
            _ => "T6TEXT",
        },
        Mission::Plutonia => match index {
            1 => "P1TEXT",
            2 => "P2TEXT",
            3 => "P3TEXT",
            4 => "P4TEXT",
            5 => "P5TEXT",
            _ => "P6TEXT",
        },
        Mission::Doom | Mission::Doom2 => match index {
            1 => "C1TEXT",
            2 => "C2TEXT",
            3 => "C3TEXT",
            4 => "C4TEXT",
            5 => "C5TEXT",
            _ => "C6TEXT",
        },
    }
}

#[inline]
fn patch_width(patch: &[u8]) -> i32 {
    if patch.len() < 4 {
        return 0;
    }
    i16::from_le_bytes([patch[0], patch[1]]) as i32
}

/// Vanilla Doom 1 & Doom II finale renderer (`doom_og/f_finale.c`).
pub struct FinaleRenderer {
    hu_font: [Option<Vec<u8>>; HU_FONTSIZE],
    // Doom 1 flats
    flat_e1: Option<Vec<u8>>, // FLOOR4_8
    flat_e2: Option<Vec<u8>>, // SFLR6_1
    flat_e3: Option<Vec<u8>>, // MFLR8_4
    flat_e4: Option<Vec<u8>>, // MFLR8_3
    // Doom 1 stage-1 end screens
    credit: Option<Vec<u8>>,
    help2: Option<Vec<u8>>,
    victory2: Option<Vec<u8>>,
    pfub1: Option<Vec<u8>>,
    pfub2: Option<Vec<u8>>,
    end_frames: [Option<Vec<u8>>; 7], // END0..END6
    endpic: Option<Vec<u8>>,
    // Doom II flats
    flat_c1: Option<Vec<u8>>, // SLIME16 (MAP06)
    flat_c2: Option<Vec<u8>>, // RROCK14 (MAP11)
    flat_c3: Option<Vec<u8>>, // RROCK07 (MAP20)
    flat_c4: Option<Vec<u8>>, // RROCK17 (MAP30)
    flat_c5: Option<Vec<u8>>, // RROCK13 (MAP15 secret)
    flat_c6: Option<Vec<u8>>, // RROCK19 (MAP31 secret)
    bossback: Option<Vec<u8>>, // BOSSBACK (Doom II Cast Call)
    deh: DehState,
}

impl FinaleRenderer {
    #[allow(dead_code)]
    pub fn load(stack: &WadStack) -> Self {
        Self::load_with_deh(stack, &DehState::new())
    }

    pub fn load_with_deh(stack: &WadStack, deh: &DehState) -> Self {
        let get = |name: &str| stack.lump_data_by_name(name).map(|b| b.to_vec());
        let get_key = |key: &str| get(&deh.string_text(key));
        let hu_font = std::array::from_fn(|i| {
            let code = (HU_FONTSTART as usize) + i;
            let name = format!("STCFN{:03}", code);
            get(&name)
        });
        let end_frames = std::array::from_fn(|i| get(&format!("END{}", i)));
        Self {
            hu_font,
            flat_e1: get_key("BGFLATE1"),
            flat_e2: get_key("BGFLATE2"),
            flat_e3: get_key("BGFLATE3"),
            flat_e4: get_key("BGFLATE4"),
            credit: get("CREDIT"),
            help2: get("HELP2"),
            victory2: get("VICTORY2"),
            pfub1: get("PFUB1"),
            pfub2: get("PFUB2"),
            end_frames,
            endpic: get("ENDPIC"),
            flat_c1: get_key("BGFLAT06"),
            flat_c2: get_key("BGFLAT11"),
            flat_c3: get_key("BGFLAT20"),
            flat_c4: get_key("BGFLAT30"),
            flat_c5: get_key("BGFLAT15"),
            flat_c6: get_key("BGFLAT31"),
            bossback: get_key("BGCASTCALL"),
            deh: deh.clone(),
        }
    }

    /// Vanilla `F_Drawer` (`f_finale.c:715-738`).
    pub fn draw(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        fin: &Finale,
        atlas: &TextureAtlas,
        tables: &GameTables,
        mission: Mission,
    ) {
        if fin.stage == 2 {
            self.draw_cast(fb, pal_u32, fin, atlas, tables);
            return;
        }
        if fin.mode == GameMode::Doom1 && fin.stage == 1 {
            fb.clear(pal_u32, 0);
            match fin.episode {
                1 => {
                    if let Some(p) = self.credit.as_deref().or(self.help2.as_deref()) {
                        fb.draw_patch(pal_u32, 0, 0, p);
                    }
                }
                2 => {
                    if let Some(p) = self.victory2.as_deref() {
                        fb.draw_patch(pal_u32, 0, 0, p);
                    }
                }
                3 => self.draw_bunny_scroll(fb, pal_u32, fin.count),
                4 => {
                    if let Some(p) = self.endpic.as_deref() {
                        fb.draw_patch(pal_u32, 0, 0, p);
                    }
                }
                _ => {}
            }
            return;
        }

        let (flat, text_key) = if fin.mode == GameMode::Doom1 {
            match fin.episode {
                1 => (self.flat_e1.as_deref(), "E1TEXT"),
                2 => (self.flat_e2.as_deref(), "E2TEXT"),
                3 => (self.flat_e3.as_deref(), "E3TEXT"),
                4 => (self.flat_e4.as_deref(), "E4TEXT"),
                _ => (self.flat_e1.as_deref(), "E1TEXT"),
            }
        } else {
            let text_key = commercial_finale_text_key(mission, fin.current_map);
            let flat = match fin.current_map {
                6 => self.flat_c1.as_deref(),
                11 => self.flat_c2.as_deref(),
                20 => self.flat_c3.as_deref(),
                30 => self.flat_c4.as_deref(),
                15 => self.flat_c5.as_deref(),
                31 => self.flat_c6.as_deref(),
                _ => self.flat_c1.as_deref(),
            };
            (flat, text_key)
        };
        let text = self.deh.string_c_bytes(text_key);

        // 4:3 screen: clear the full target so bars stay black, then tile the
        // 64x64 flat across the centered content (`f_finale.c:273-289`).
        fb.clear(pal_u32, 0);
        if let Some(src) = flat.filter(|b| b.len() >= 64 * 64) {
            let mut arr = [0u8; 4096];
            arr.copy_from_slice(&src[..4096]);
            fb.fill_flat_64(pal_u32, &arr);
        }

        // Typewriter text reveal (`f_finale.c:293-326`). Boom's mid-stage
        // wait displays the full text immediately.
        let mut cx: i32 = 10;
        let mut cy: i32 = 10;
        let count = if fin.midstage() {
            usize::MAX
        } else {
            ((fin.count - 10) / TEXTSPEED).max(0) as usize
        };

        for &ch in text.iter().take(count) {
            if ch == b'\n' {
                cx = 10;
                cy += 11;
                continue;
            }
            let upper = ch.to_ascii_uppercase();
            if upper < HU_FONTSTART || upper > HU_FONTEND {
                cx += 4;
                continue;
            }
            let idx = (upper - HU_FONTSTART) as usize;
            if let Some(glyph) = self.hu_font.get(idx).and_then(|g| g.as_deref()) {
                let w = patch_width(glyph);
                if cx + w > VIRTUAL_WIDTH as i32 {
                    break;
                }
                fb.draw_patch(pal_u32, cx, cy, glyph);
                cx += w;
            } else {
                cx += 4;
            }
        }
    }

    /// Vanilla `F_BunnyScroll` (`f_finale.c:644-712`).
    fn draw_bunny_scroll(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        finalecount: i32,
    ) {
        let scrolled = (320 - (finalecount - 230) / 2).clamp(0, 320);

        if let Some(p2) = self.pfub2.as_deref() {
            fb.draw_patch(pal_u32, -scrolled, 0, p2);
        }
        if let Some(p1) = self.pfub1.as_deref() {
            fb.draw_patch(pal_u32, 320 - scrolled, 0, p1);
        }

        if finalecount >= 1130 {
            let stage = if finalecount < 1180 {
                0
            } else {
                ((finalecount - 1180) / 5).min(6) as usize
            };
            if let Some(Some(p)) = self.end_frames.get(stage) {
                fb.draw_patch(pal_u32, (VIRTUAL_WIDTH as i32 - 13 * 8) / 2, (VIRTUAL_HEIGHT as i32 - 8 * 8) / 2, p);
            }
        }
    }

    /// Vanilla `F_CastPrint` (`f_finale.c:559-592`): centered HU_FONT string at `y = 180`.
    fn draw_cast_print(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], text: &[u8]) {
        let mut width: i32 = 0;
        for &ch in text {
            let upper = ch.to_ascii_uppercase();
            if upper < HU_FONTSTART || upper > HU_FONTEND {
                width += 4;
                continue;
            }
            let idx = (upper - HU_FONTSTART) as usize;
            if let Some(glyph) = self.hu_font.get(idx).and_then(|g| g.as_deref()) {
                width += patch_width(glyph);
            } else {
                width += 4;
            }
        }
        let mut cx = (VIRTUAL_WIDTH as i32) / 2 - width / 2;
        for &ch in text {
            let upper = ch.to_ascii_uppercase();
            if upper < HU_FONTSTART || upper > HU_FONTEND {
                cx += 4;
                continue;
            }
            let idx = (upper - HU_FONTSTART) as usize;
            if let Some(glyph) = self.hu_font.get(idx).and_then(|g| g.as_deref()) {
                fb.draw_patch(pal_u32, cx, 180, glyph);
                cx += patch_width(glyph);
            } else {
                cx += 4;
            }
        }
    }

    /// Vanilla `F_CastDrawer` (`f_finale.c:599-622`).
    fn draw_cast(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        fin: &Finale,
        atlas: &TextureAtlas,
        tables: &GameTables,
    ) {
        // Cast screen is a 4:3 screen: clear the full target so bars stay black.
        fb.clear(pal_u32, 0);
        if let Some(bg) = self.bossback.as_deref() {
            fb.draw_patch(pal_u32, 0, 0, bg);
        }

        let name_key = if fin.mode == GameMode::Commercial {
            CAST_NAME_KEYS.get(fin.cast_num).copied()
        } else {
            CAST_NAME_KEYS_DOOM1.get(fin.cast_num).copied()
        };
        if let Some(key) = name_key {
            let name = self.deh.string_c_bytes(key);
            self.draw_cast_print(fb, pal_u32, &name);
        }

        let st = &tables.states[fin.cast_state as usize];
        let frame = (st.frame & 0x7fff) as u8;
        if let Some((patch, flip)) = atlas.get_sprite(st.sprite, frame, 0) {
            if flip {
                fb.draw_patch_flipped(pal_u32, 160, 170, patch);
            } else {
                fb.draw_patch(pal_u32, 160, 170, patch);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{test_solid_patch, FrameLayout};

    fn test_pal_u32() -> [u32; 256] {
        let mut pal = [0u32; 256];
        for (i, slot) in pal.iter_mut().enumerate().skip(1) {
            *slot = 0x0001_0000 | ((i as u32) << 8) | (255 - i as u32);
        }
        pal
    }

    fn assert_centered_content(
        fb: &Framebuffer,
        layout: FrameLayout,
        color: u32,
        bar: u32,
        label: &str,
    ) {
        for y in 0..fb.height {
            for x in 0..fb.width {
                let inside = x >= layout.content.x
                    && x < layout.content.right()
                    && y >= layout.content.y
                    && y < layout.content.bottom();
                let expected = if inside { color } else { bar };
                assert_eq!(
                    fb.pixels[y * fb.width + x],
                    expected,
                    "{label} pixel ({x},{y})"
                );
            }
        }
    }

    #[test]
    fn text_and_cast_finale_screens_center_4x3_content_and_clear_bars() {
        let pal = test_pal_u32();
        let (fb_w, fb_h) = (1920usize, 1080usize);
        let layout = FrameLayout::new(fb_w, fb_h);
        let atlas = TextureAtlas::test_atlas(vec![]);
        let tables = GameTables::vanilla();

        // Doom 1 episode 1 text screen: tiled flat only inside content.
        let mut renderer = FinaleRenderer::load(&WadStack::new());
        renderer.flat_e1 = Some(vec![9u8; 4096]);
        let fin = Finale::start_doom1(1, 1, 0);
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(0x00DEADBE);
        renderer.draw(&mut fb, &pal, &fin, &atlas, &tables, Mission::Doom);
        assert_centered_content(&fb, layout, pal[9], pal[0], "finale text");

        // Doom II cast screen: full-screen backdrop patch centered in content.
        let mut renderer = FinaleRenderer::load(&WadStack::new());
        renderer.bossback = Some(test_solid_patch(320, 200, 0, 0, 6));
        let mut cast = Finale::start(30, 31);
        cast.stage = 2;
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(0x00DEADBE);
        renderer.draw(&mut fb, &pal, &cast, &atlas, &tables, Mission::Doom2);
        assert_centered_content(&fb, layout, pal[6], pal[0], "finale cast");
    }
}
