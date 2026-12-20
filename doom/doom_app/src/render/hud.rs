//! Vanilla Doom HUD Messenger (`doom_og/hu_stuff.c`, `doom_og/hu_lib.c`).
//!
//! Renders the top-left status message line (`HU_MSGX = 0`, `HU_MSGY = 0`) using
//! the WAD's `STCFN033`..`STCFN095` font patches with a 4-second (`140`-tic) timeout,
//! `Enter` message repeat (`HU_MSGREFRESH`), and `showMessages` / `message_dontfuckwithme`
//! priority semantics. It also renders the level name (`w_title`) at the Vanilla
//! bottom-left automap position while the automap is active.

use doom_wad::stack::WadStack;

use super::{ContentRect, Framebuffer, VIRTUAL_WIDTH};

const HU_FONTSTART: u8 = b'!'; // 33
const HU_FONTEND: u8 = b'_'; // 95
const HU_FONTSIZE: usize = (HU_FONTEND - HU_FONTSTART + 1) as usize; // 63
const HU_MAXLINELENGTH: usize = 80;
const HU_MSGX: i32 = 0;
const HU_MSGY: i32 = 0;
const HU_MSGWIDTH: usize = 64;
const HU_MSGTIMEOUT: i32 = 4 * 35; // 4 * TICRATE = 140 tics
const HU_TITLEX: i32 = 0;
// Vanilla `HU_TITLEY` is `167 - SHORT(hu_font[0]->height)`.
const HU_TITLEY_BASE: i32 = 167;

/// Logical IWAD mission for the built-in `HU_TITLE*` map-name tables
/// (`doom_og/hu_stuff.c`, `chocolate-doom/hu_stuff.c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mission {
    Doom,
    Doom2,
    Plutonia,
    Tnt,
}

// `mapnames[]` (`doom_og/d_englsh.h:142-190`, `hu_stuff.c:116-169`).
const DOOM1_NAMES: [&str; 45] = [
    "E1M1: Hangar",
    "E1M2: Nuclear Plant",
    "E1M3: Toxin Refinery",
    "E1M4: Command Control",
    "E1M5: Phobos Lab",
    "E1M6: Central Processing",
    "E1M7: Computer Station",
    "E1M8: Phobos Anomaly",
    "E1M9: Military Base",
    "E2M1: Deimos Anomaly",
    "E2M2: Containment Area",
    "E2M3: Refinery",
    "E2M4: Deimos Lab",
    "E2M5: Command Center",
    "E2M6: Halls of the Damned",
    "E2M7: Spawning Vats",
    "E2M8: Tower of Babel",
    "E2M9: Fortress of Mystery",
    "E3M1: Hell Keep",
    "E3M2: Slough of Despair",
    "E3M3: Pandemonium",
    "E3M4: House of Pain",
    "E3M5: Unholy Cathedral",
    "E3M6: Mt. Erebus",
    "E3M7: Limbo",
    "E3M8: Dis",
    "E3M9: Warrens",
    "E4M1: Hell Beneath",
    "E4M2: Perfect Hatred",
    "E4M3: Sever The Wicked",
    "E4M4: Unruly Evil",
    "E4M5: They Will Repent",
    "E4M6: Against Thee Wickedly",
    "E4M7: And Hell Followed",
    "E4M8: Unto The Cruel",
    "E4M9: Fear",
    "NEWLEVEL",
    "NEWLEVEL",
    "NEWLEVEL",
    "NEWLEVEL",
    "NEWLEVEL",
    "NEWLEVEL",
    "NEWLEVEL",
    "NEWLEVEL",
    "NEWLEVEL",
];

// `mapnames2[]` / `mapnames_commercial[0..32]`.
const DOOM2_NAMES: [&str; 32] = [
    "level 1: entryway",
    "level 2: underhalls",
    "level 3: the gantlet",
    "level 4: the focus",
    "level 5: the waste tunnels",
    "level 6: the crusher",
    "level 7: dead simple",
    "level 8: tricks and traps",
    "level 9: the pit",
    "level 10: refueling base",
    "level 11: 'o' of destruction!",
    "level 12: the factory",
    "level 13: downtown",
    "level 14: the inmost dens",
    "level 15: industrial zone",
    "level 16: suburbs",
    "level 17: tenements",
    "level 18: the courtyard",
    "level 19: the citadel",
    "level 20: gotcha!",
    "level 21: nirvana",
    "level 22: the catacombs",
    "level 23: barrels o' fun",
    "level 24: the chasm",
    "level 25: bloodfalls",
    "level 26: the abandoned mines",
    "level 27: monster condo",
    "level 28: the spirit world",
    "level 29: the living end",
    "level 30: icon of sin",
    "level 31: wolfenstein",
    "level 32: grosse",
];

// `mapnames_commercial[32..64]` (Plutonia).
const PLUTONIA_NAMES: [&str; 32] = [
    "level 1: congo",
    "level 2: well of souls",
    "level 3: aztec",
    "level 4: caged",
    "level 5: ghost town",
    "level 6: baron's lair",
    "level 7: caughtyard",
    "level 8: realm",
    "level 9: abattoire",
    "level 10: onslaught",
    "level 11: hunted",
    "level 12: speed",
    "level 13: the crypt",
    "level 14: genesis",
    "level 15: the twilight",
    "level 16: the omen",
    "level 17: compound",
    "level 18: neurosphere",
    "level 19: nme",
    "level 20: the death domain",
    "level 21: slayer",
    "level 22: impossible mission",
    "level 23: tombstone",
    "level 24: the final frontier",
    "level 25: the temple of darkness",
    "level 26: bunker",
    "level 27: anti-christ",
    "level 28: the sewers",
    "level 29: odyssey of noises",
    "level 30: the gateway of hell",
    "level 31: cyberden",
    "level 32: go 2 it",
];

// `mapnames_commercial[64..96]` (TNT).
const TNT_NAMES: [&str; 32] = [
    "level 1: system control",
    "level 2: human bbq",
    "level 3: power control",
    "level 4: wormhole",
    "level 5: hanger",
    "level 6: open season",
    "level 7: prison",
    "level 8: metal",
    "level 9: stronghold",
    "level 10: redemption",
    "level 11: storage facility",
    "level 12: crater",
    "level 13: nukage processing",
    "level 14: steel works",
    "level 15: dead zone",
    "level 16: deepest reaches",
    "level 17: processing area",
    "level 18: mill",
    "level 19: shipping/respawning",
    "level 20: central processing",
    "level 21: administration center",
    "level 22: habitat",
    "level 23: lunar mining project",
    "level 24: quarry",
    "level 25: baron's den",
    "level 26: ballistyx",
    "level 27: mount pain",
    "level 28: heck",
    "level 29: river styx",
    "level 30: last call",
    "level 31: pharaoh",
    "level 32: caribbean",
];

/// Resolve the Vanilla map-title string for `(mission, episode, map)`.
/// Mirrors the `HU_Start` switch (`hu_stuff.c:419-466` / Chocolate `hu_stuff.c:358-405`).
fn map_title(mission: Mission, episode: u8, map: u8) -> &'static str {
    match mission {
        Mission::Doom => {
            let idx = (episode.max(1) as usize - 1) * 9 + (map.max(1) as usize - 1);
            DOOM1_NAMES.get(idx).copied().unwrap_or("")
        }
        Mission::Doom2 => {
            if map < 1 {
                return "";
            }
            DOOM2_NAMES.get((map - 1) as usize).copied().unwrap_or("")
        }
        Mission::Plutonia => {
            if map < 1 {
                return "";
            }
            PLUTONIA_NAMES.get((map - 1) as usize).copied().unwrap_or("")
        }
        Mission::Tnt => {
            if map < 1 {
                return "";
            }
            TNT_NAMES.get((map - 1) as usize).copied().unwrap_or("")
        }
    }
}

pub struct HudMessenger {
    font: [Option<Vec<u8>>; HU_FONTSIZE],
    message: String,
    message_on: bool,
    message_counter: i32,
    message_dontfuckwithme: bool,
    message_nottobefuckedwith: bool,
    pending_system: Option<String>,
    title: String,
}

impl HudMessenger {
    /// Load `STCFN033`..`STCFN095` font patches (`HU_Init` in `hu_stuff.c:392-412`).
    pub fn load(stack: &WadStack) -> Self {
        let mut font: [Option<Vec<u8>>; HU_FONTSIZE] = std::array::from_fn(|_| None);
        for i in 0..HU_FONTSIZE {
            let code = (HU_FONTSTART as usize) + i;
            let name = format!("STCFN{:03}", code);
            if let Some(bytes) = stack.lump_data_by_name(&name) {
                font[i] = Some(bytes.to_vec());
            }
        }
        Self {
            font,
            message: String::new(),
            message_on: false,
            message_counter: 0,
            message_dontfuckwithme: false,
            message_nottobefuckedwith: false,
            pending_system: None,
            title: String::new(),
        }
    }

    /// Reset active message state and rebuild the map title on level start
    /// (`HU_Start` in `hu_stuff.c:419-466`).
    pub fn start(&mut self, mission: Mission, episode: u8, map: u8) {
        self.message_on = false;
        self.message_dontfuckwithme = false;
        self.message_nottobefuckedwith = false;
        self.message_counter = 0;
        self.pending_system = None;
        self.title.clear();
        self.title.extend(
            map_title(mission, episode, map)
                .chars()
                .take(HU_MAXLINELENGTH),
        );
    }

    /// Queue a menu/system message (e.g. `MSGOFF`, `MSGON`, `DETAILHI`, `DETAILLO`).
    /// Setting `force = true` matches Vanilla `message_dontfuckwithme = true`.
    pub fn push_message(&mut self, msg: &'static str, force: bool) {
        self.pending_system = Some(msg.to_owned());
        if force {
            self.message_dontfuckwithme = true;
        }
    }

    /// Queue a dynamically formatted message (e.g. `idmypos`) without placing
    /// it in `PlayerBody::message` (which is reserved for static save-safe strings).
    pub fn push_owned_message(&mut self, msg: String, force: bool) {
        self.pending_system = Some(msg);
        if force {
            self.message_dontfuckwithme = true;
        }
    }

    /// Re-display the last message for 4 seconds (`HU_MSGREFRESH = KEY_ENTER`, `hu_stuff.c:659-664`).
    pub fn on_key_enter(&mut self) {
        if !self.message.is_empty() {
            self.message_on = true;
            self.message_counter = HU_MSGTIMEOUT;
        }
    }

    /// Advance message timer and consume pending player/system messages (`HU_Ticker`, `hu_stuff.c:505-533`).
    pub fn tick(&mut self, player_msg: &mut Option<&'static str>, show_messages: bool) {
        if self.message_counter > 0 {
            self.message_counter -= 1;
            if self.message_counter == 0 {
                self.message_on = false;
                self.message_nottobefuckedwith = false;
            }
        }

        let incoming = self
            .pending_system
            .take()
            .or_else(|| player_msg.take().map(str::to_owned));
        if show_messages || self.message_dontfuckwithme {
            if let Some(msg) = incoming {
                if !self.message_nottobefuckedwith || self.message_dontfuckwithme {
                    self.message.clear();
                    self.message.extend(msg.chars().take(HU_MSGWIDTH));
                    self.message_on = true;
                    self.message_counter = HU_MSGTIMEOUT;
                    self.message_nottobefuckedwith = self.message_dontfuckwithme;
                    self.message_dontfuckwithme = false;
                }
            }
        }
    }

    /// Font glyph height (`SHORT(hu_font[0]->height)`), defaulting to 8 if `STCFN033` is absent.
    fn font_height(&self) -> i32 {
        if let Some(patch) = &self.font[0] {
            if patch.len() >= 4 {
                return i16::from_le_bytes([patch[2], patch[3]]) as i32;
            }
        }
        8
    }

    /// `HUlib_drawTextLine`: uppercase each character, draw `!`..`_` patches, advance 4px
    /// for spaces/other characters, and clip at `VIRTUAL_WIDTH`.
    fn draw_text_line(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        mut x: i32,
        y: i32,
        text: &str,
        canvas: ContentRect,
    ) {
        for ch in text.bytes() {
            let c = ch.to_ascii_uppercase();
            if c != b' ' && (HU_FONTSTART..=HU_FONTEND).contains(&c) {
                let idx = (c - HU_FONTSTART) as usize;
                if let Some(patch) = &self.font[idx] {
                    if patch.len() >= 2 {
                        let w = i16::from_le_bytes([patch[0], patch[1]]) as i32;
                        if x + w > VIRTUAL_WIDTH as i32 {
                            break;
                        }
                        fb.draw_patch_in_canvas(pal_u32, x, y, patch, canvas);
                        x += w;
                        continue;
                    }
                }
            }
            x += 4;
            if x >= VIRTUAL_WIDTH as i32 {
                break;
            }
        }
    }

    /// Draw the active message at `(HU_MSGX, HU_MSGY)` anchored at the target's
    /// top-left gameplay edge (outside the centered 4:3 content box) and, while
    /// the automap is active, the map title at `(HU_TITLEX, HU_TITLEY)` in the
    /// centered 4:3 content (`HU_Drawer` / `HUlib_drawTextLine`).
    pub fn draw(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], automap_active: bool) {
        let layout = fb.layout();
        if self.message_on && !self.message.is_empty() {
            // Keep the 4:3 content pixel scale but start at target x=0 (the
            // gameplay stage's left edge) instead of `content.x`.
            let message_canvas = ContentRect {
                x: 0,
                y: layout.content.y,
                width: layout.content.width,
                height: layout.content.height,
            };
            self.draw_text_line(
                fb,
                pal_u32,
                HU_MSGX,
                HU_MSGY,
                &self.message,
                message_canvas,
            );
        }
        if automap_active && !self.title.is_empty() {
            let y = HU_TITLEY_BASE - self.font_height();
            self.draw_text_line(
                fb,
                pal_u32,
                HU_TITLEX,
                y,
                &self.title,
                layout.content,
            );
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

    fn assert_region(
        fb: &Framebuffer,
        region: (usize, usize, usize, usize),
        color: u32,
        sentinel: u32,
    ) {
        let (x0, x1, y0, y1) = region;
        for y in 0..fb.height {
            for x in 0..fb.width {
                let expected = if x >= x0 && x < x1 && y >= y0 && y < y1 {
                    color
                } else {
                    sentinel
                };
                assert_eq!(fb.pixels[y * fb.width + x], expected, "pixel ({x},{y})");
            }
        }
    }

    #[test]
    fn hud_message_anchors_to_target_top_left_while_title_stays_in_content() {
        let mut stack = WadStack::new();
        stack.add_single_lump("STCFN065", test_solid_patch(4, 8, 0, 0, 7));
        let mut hud = HudMessenger::load(&stack);
        let pal = test_pal_u32();
        let (fb_w, fb_h) = (1920usize, 1080usize);
        let layout = FrameLayout::new(fb_w, fb_h);
        let sentinel = 0x00CAFEB0;

        // Message at virtual (HU_MSGX=0, HU_MSGY=0) keeps the 4:3 content
        // glyph scale but anchors at the target's top-left gameplay edge
        // (x=0) rather than inside the centered 4:3 content box (x=240).
        hud.message = "A".to_string();
        hud.message_on = true;
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(sentinel);
        hud.draw(&mut fb, &pal, false);
        let region = (
            0usize,
            crate::render::virtual_to_native_boundary(4, layout.content.width, VIRTUAL_WIDTH),
            layout.content.y,
            layout.content.y
                + crate::render::virtual_to_native_boundary(
                    8,
                    layout.content.height,
                    crate::render::VIRTUAL_HEIGHT,
                ),
        );
        assert_region(&fb, region, pal[7], sentinel);
        assert_eq!(region.0, 0);
        assert!(region.1 <= layout.content.width);
        assert!(region.0 < layout.content.x, "message must leave the 4:3 box");
        assert!(region.2 >= layout.content.y && region.3 <= layout.content.bottom());

        // Automap title stays on the centered 4:3 canvas near the bottom of
        // the map area (virtual y = 167 - font height), never the side bars.
        hud.message_on = false;
        hud.title = "A".to_string();
        let mut title_fb = Framebuffer::new(fb_w, fb_h);
        title_fb.clear_u32(sentinel);
        hud.draw(&mut title_fb, &pal, true);
        let title_y = HU_TITLEY_BASE - hud.font_height();
        let region = (
            layout.virtual_x_to_target(HU_TITLEX),
            layout.virtual_x_to_target(HU_TITLEX + 4),
            layout.virtual_y_to_target(title_y),
            layout.virtual_y_to_target(title_y + 8),
        );
        assert_region(&title_fb, region, pal[7], sentinel);
        assert!(region.0 >= layout.content.x && region.1 <= layout.content.right());
        assert!(region.2 >= layout.content.y && region.3 <= layout.content.bottom());
    }
}
