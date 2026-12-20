use doom_sim::info::STATES;
use doom_sim::intermission::{CAST_ORDER, Finale, GameMode};
use doom_wad::stack::WadStack;

use crate::render::textures::TextureAtlas;
use crate::render::{Framebuffer, VIRTUAL_HEIGHT, VIRTUAL_WIDTH};

const TEXTSPEED: i32 = 3;
const HU_FONTSTART: u8 = b'!'; // 33
const HU_FONTEND: u8 = b'_';   // 95
const HU_FONTSIZE: usize = (HU_FONTEND - HU_FONTSTART + 1) as usize; // 63

// Exact Doom 1 / Ultimate Doom finale strings from `doom_og/d_englsh.h` (`E1TEXT`..`E4TEXT`).
const E1TEXT: &str = "\
Once you beat the big badasses and\n\
clean out the moon base you're supposed\n\
to win, aren't you? Aren't you? Where's\n\
your fat reward and ticket home? What\n\
the hell is this? It's not supposed to\n\
end this way!\n\
\n\
It stinks like rotten meat, but looks\n\
like the lost Deimos base.  Looks like\n\
you're stuck on The Shores of Hell.\n\
The only way out is through.\n\
\n\
To continue the DOOM experience, play\n\
The Shores of Hell and its amazing\n\
sequel, Inferno!\n";

const E2TEXT: &str = "\
You've done it! The hideous cyber-\n\
demon lord that ruled the lost Deimos\n\
moon base has been slain and you\n\
are triumphant! But ... where are\n\
you? You clamber to the edge of the\n\
moon and look down to see the awful\n\
truth.\n\
\n\
Deimos floats above Hell itself!\n\
You've never heard of anyone escaping\n\
from Hell, but you'll make the bastards\n\
sorry they ever heard of you! Quickly,\n\
you rappel down to  the surface of\n\
Hell.\n\
\n\
Now, it's on to the final chapter of\n\
DOOM! -- Inferno.";

const E3TEXT: &str = "\
The loathsome spiderdemon that\n\
masterminded the invasion of the moon\n\
bases and caused so much death has had\n\
its ass kicked for all time.\n\
\n\
A hidden doorway opens and you enter.\n\
You've proven too tough for Hell to\n\
contain, and now Hell at last plays\n\
fair -- for you emerge from the door\n\
to see the green fields of Earth!\n\
Home at last.\n\
\n\
You wonder what's been happening on\n\
Earth while you were battling evil\n\
unleashed. It's good that no Hell-\n\
spawn could have come through that\n\
door with you ...";

const E4TEXT: &str = "\
the spider mastermind must have sent forth\n\
its legions of hellspawn before your\n\
final confrontation with that terrible\n\
beast from hell.  but you stepped forward\n\
and brought forth eternal damnation and\n\
suffering upon the horde as a true hero\n\
would in the face of something so evil.\n\
\n\
besides, someone was gonna pay for what\n\
happened to daisy, your pet rabbit.\n\
\n\
but now, you see spread before you more\n\
potential pain and gibbitude as a nation\n\
of demons run amok among our cities.\n\
\n\
next stop, hell on earth!";

/// Returns the byte length of the Vanilla Doom 1 finale text for `episode` (1..=4).
pub fn doom1_finale_text_len(episode: u8) -> usize {
    match episode {
        1 => E1TEXT.len(),
        2 => E2TEXT.len(),
        3 => E3TEXT.len(),
        4 => E4TEXT.len(),
        _ => E1TEXT.len(),
    }
}

// Exact Doom II finale strings from `doom_og/d_englsh.h` (`C1TEXT`..`C6TEXT`).
const C1TEXT: &str = "\
YOU HAVE ENTERED DEEPLY INTO THE INFESTED\n\
STARPORT. BUT SOMETHING IS WRONG. THE\n\
MONSTERS HAVE BROUGHT THEIR OWN REALITY\n\
WITH THEM, AND THE STARPORT'S TECHNOLOGY\n\
IS BEING SUBVERTED BY THEIR PRESENCE.\n\
\n\
AHEAD, YOU SEE AN OUTPOST OF HELL, A\n\
FORTIFIED ZONE. IF YOU CAN GET PAST IT,\n\
YOU CAN PENETRATE INTO THE HAUNTED HEART\n\
OF THE STARBASE AND FIND THE CONTROLLING\n\
SWITCH WHICH HOLDS EARTH'S POPULATION\n\
HOSTAGE.";

const C2TEXT: &str = "\
YOU HAVE WON! YOUR VICTORY HAS ENABLED\n\
HUMANKIND TO EVACUATE EARTH AND ESCAPE\n\
THE NIGHTMARE.  NOW YOU ARE THE ONLY\n\
HUMAN LEFT ON THE FACE OF THE PLANET.\n\
CANNIBAL MUTATIONS, CARNIVOROUS ALIENS,\n\
AND EVIL SPIRITS ARE YOUR ONLY NEIGHBORS.\n\
YOU SIT BACK AND WAIT FOR DEATH, CONTENT\n\
THAT YOU HAVE SAVED YOUR SPECIES.\n\
\n\
BUT THEN, EARTH CONTROL BEAMS DOWN A\n\
MESSAGE FROM SPACE: \"SENSORS HAVE LOCATED\n\
THE SOURCE OF THE ALIEN INVASION. IF YOU\n\
GO THERE, YOU MAY BE ABLE TO BLOCK THEIR\n\
ENTRY.  THE ALIEN BASE IS IN THE HEART OF\n\
YOUR OWN HOME CITY, NOT FAR FROM THE\n\
STARPORT.\" SLOWLY AND PAINFULLY YOU GET\n\
UP AND RETURN TO THE FRAY.";

const C3TEXT: &str = "\
YOU ARE AT THE CORRUPT HEART OF THE CITY,\n\
SURROUNDED BY THE CORPSES OF YOUR ENEMIES.\n\
YOU SEE NO WAY TO DESTROY THE CREATURES'\n\
ENTRYWAY ON THIS SIDE, SO YOU CLENCH YOUR\n\
TEETH AND PLUNGE THROUGH IT.\n\
\n\
THERE MUST BE A WAY TO CLOSE IT ON THE\n\
OTHER SIDE. WHAT DO YOU CARE IF YOU'VE\n\
GOT TO GO THROUGH HELL TO GET TO IT?";

const C4TEXT: &str = "\
THE HORRENDOUS VISAGE OF THE BIGGEST\n\
DEMON YOU'VE EVER SEEN CRUMBLES BEFORE\n\
YOU, AFTER YOU PUMP YOUR ROCKETS INTO\n\
HIS EXPOSED BRAIN. THE MONSTER SHRIVELS\n\
UP AND DIES, ITS THRASHING LIMBS\n\
DEVASTATING UNTOLD MILES OF HELL'S\n\
SURFACE.\n\
\n\
YOU'VE DONE IT. THE INVASION IS OVER.\n\
EARTH IS SAVED. HELL IS A WRECK. YOU\n\
WONDER WHERE BAD FOLKS WILL GO WHEN THEY\n\
DIE, NOW. WIPING THE SWEAT FROM YOUR\n\
FOREHEAD YOU BEGIN THE LONG TREK BACK\n\
HOME. REBUILDING EARTH OUGHT TO BE A\n\
LOT MORE FUN THAN RUINING IT WAS.\n";

const C5TEXT: &str = "\
CONGRATULATIONS, YOU'VE FOUND THE SECRET\n\
LEVEL! LOOKS LIKE IT'S BEEN BUILT BY\n\
HUMANS, RATHER THAN DEMONS. YOU WONDER\n\
WHO THE INMATES OF THIS CORNER OF HELL\n\
WILL BE.";

const C6TEXT: &str = "\
CONGRATULATIONS, YOU'VE FOUND THE\n\
SUPER SECRET LEVEL!  YOU'D BETTER\n\
BLAZE THROUGH THIS ONE!\n";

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
}

impl FinaleRenderer {
    pub fn load(stack: &WadStack) -> Self {
        let get = |name: &str| stack.lump_data_by_name(name).map(|b| b.to_vec());
        let hu_font = std::array::from_fn(|i| {
            let code = (HU_FONTSTART as usize) + i;
            let name = format!("STCFN{:03}", code);
            get(&name)
        });
        let end_frames = std::array::from_fn(|i| get(&format!("END{}", i)));
        Self {
            hu_font,
            flat_e1: get("FLOOR4_8"),
            flat_e2: get("SFLR6_1"),
            flat_e3: get("MFLR8_4"),
            flat_e4: get("MFLR8_3"),
            credit: get("CREDIT"),
            help2: get("HELP2"),
            victory2: get("VICTORY2"),
            pfub1: get("PFUB1"),
            pfub2: get("PFUB2"),
            end_frames,
            endpic: get("ENDPIC"),
            flat_c1: get("SLIME16"),
            flat_c2: get("RROCK14"),
            flat_c3: get("RROCK07"),
            flat_c4: get("RROCK17"),
            flat_c5: get("RROCK13"),
            flat_c6: get("RROCK19"),
            bossback: get("BOSSBACK"),
        }
    }

    /// Vanilla `F_Drawer` (`f_finale.c:715-738`).
    pub fn draw(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        fin: &Finale,
        atlas: &TextureAtlas,
    ) {
        if fin.stage == 2 {
            self.draw_cast(fb, pal_u32, fin, atlas);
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

        let (flat, text) = if fin.mode == GameMode::Doom1 {
            match fin.episode {
                1 => (self.flat_e1.as_deref(), E1TEXT),
                2 => (self.flat_e2.as_deref(), E2TEXT),
                3 => (self.flat_e3.as_deref(), E3TEXT),
                4 => (self.flat_e4.as_deref(), E4TEXT),
                _ => (self.flat_e1.as_deref(), E1TEXT),
            }
        } else {
            match fin.current_map {
                6 => (self.flat_c1.as_deref(), C1TEXT),
                11 => (self.flat_c2.as_deref(), C2TEXT),
                20 => (self.flat_c3.as_deref(), C3TEXT),
                30 => (self.flat_c4.as_deref(), C4TEXT),
                15 => (self.flat_c5.as_deref(), C5TEXT),
                31 => (self.flat_c6.as_deref(), C6TEXT),
                _ => (self.flat_c1.as_deref(), C1TEXT),
            }
        };

        // 4:3 screen: clear the full target so bars stay black, then tile the
        // 64x64 flat across the centered content (`f_finale.c:273-289`).
        fb.clear(pal_u32, 0);
        if let Some(src) = flat.filter(|b| b.len() >= 64 * 64) {
            let mut arr = [0u8; 4096];
            arr.copy_from_slice(&src[..4096]);
            fb.fill_flat_64(pal_u32, &arr);
        }

        // Typewriter text reveal (`f_finale.c:293-326`).
        let mut cx: i32 = 10;
        let mut cy: i32 = 10;
        let count = ((fin.count - 10) / TEXTSPEED).max(0) as usize;

        for ch in text.bytes().take(count) {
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
    fn draw_cast_print(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], text: &str) {
        let mut width: i32 = 0;
        for ch in text.bytes() {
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
        for ch in text.bytes() {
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
    ) {
        // Cast screen is a 4:3 screen: clear the full target so bars stay black.
        fb.clear(pal_u32, 0);
        if let Some(bg) = self.bossback.as_deref() {
            fb.draw_patch(pal_u32, 0, 0, bg);
        }

        if let Some(&(name, _)) = CAST_ORDER.get(fin.cast_num) {
            self.draw_cast_print(fb, pal_u32, name);
        }

        let st = &STATES[fin.cast_state as usize];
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

        // Doom 1 episode 1 text screen: tiled flat only inside content.
        let mut renderer = FinaleRenderer::load(&WadStack::new());
        renderer.flat_e1 = Some(vec![9u8; 4096]);
        let fin = Finale::start_doom1(1, 1, 0);
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(0x00DEADBE);
        renderer.draw(&mut fb, &pal, &fin, &atlas);
        assert_centered_content(&fb, layout, pal[9], pal[0], "finale text");

        // Doom II cast screen: full-screen backdrop patch centered in content.
        let mut renderer = FinaleRenderer::load(&WadStack::new());
        renderer.bossback = Some(test_solid_patch(320, 200, 0, 0, 6));
        let mut cast = Finale::start(30, 31);
        cast.stage = 2;
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(0x00DEADBE);
        renderer.draw(&mut fb, &pal, &cast, &atlas);
        assert_centered_content(&fb, layout, pal[6], pal[0], "finale cast");
    }
}
