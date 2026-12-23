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

// FPS overlay: top-right corner of the full presentation target, keeping the
// centered 4:3 content pixel scale and vertical origin in virtual 320x200
// coordinates. Palette indices are verified against the default Doom `PLAYPAL`.
const FPS_OVERLAY_Y: i32 = 0;
const FPS_OVERLAY_RIGHT_MARGIN: i32 = 4;
const FPS_OVERLAY_COLOR_NORMAL: u8 = 84; // PLAYPAL light gray (211,211,211)
const FPS_OVERLAY_COLOR_WARNING: u8 = 176; // PLAYPAL red (255,0,0)
const FPS_OVERLAY_MIN_GOOD_FPS: u32 = 35;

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

fn map_title_key(mission: Mission, episode: u8, map: u8) -> Option<String> {
    match mission {
        Mission::Doom => {
            if (1..=4).contains(&episode) && (1..=9).contains(&map) {
                Some(format!("HUSTR_E{}M{}", episode, map))
            } else {
                None
            }
        }
        Mission::Doom2 => {
            if (1..=32).contains(&map) {
                Some(format!("HUSTR_{}", map))
            } else {
                None
            }
        }
        Mission::Plutonia => {
            if (1..=32).contains(&map) {
                Some(format!("PHUSTR_{}", map))
            } else {
                None
            }
        }
        Mission::Tnt => {
            if (1..=32).contains(&map) {
                Some(format!("THUSTR_{}", map))
            } else {
                None
            }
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
    pub fn start(&mut self, mission: Mission, episode: u8, map: u8, deh: &doom_sim::deh::DehState) {
        self.message_on = false;
        self.message_dontfuckwithme = false;
        self.message_nottobefuckedwith = false;
        self.message_counter = 0;
        self.pending_system = None;
        self.title.clear();
        let title = match map_title_key(mission, episode, map) {
            Some(key) => deh.string_text(&key),
            None => map_title(mission, episode, map).to_owned(),
        };
        self.title.extend(title.chars().take(HU_MAXLINELENGTH));
    }

    /// Queue a menu/system message (e.g. `MSGOFF`, `MSGON`, `DETAILHI`, `DETAILLO`).
    /// Setting `force = true` matches Vanilla `message_dontfuckwithme = true`.
    pub fn push_message(&mut self, msg: &str, force: bool) {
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
    pub fn tick(
        &mut self,
        player_msg: &mut Option<doom_sim::player::MessageKey>,
        show_messages: bool,
        deh: &doom_sim::deh::DehState,
    ) {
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
            .or_else(|| player_msg.take().map(|key| deh.message_text(key)));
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
    /// for spaces/other characters, and clip at `VIRTUAL_WIDTH`. When
    /// `color_index` is set, every opaque glyph pixel is drawn in that
    /// gamma-resolved palette color instead of the patch's stored indices.
    fn draw_text_line(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        mut x: i32,
        y: i32,
        text: &str,
        canvas: ContentRect,
        color_index: Option<u8>,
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
                        match color_index {
                            Some(color_index) => fb.draw_patch_in_canvas_colorized(
                                pal_u32,
                                color_index,
                                x,
                                y,
                                patch,
                                canvas,
                            ),
                            None => fb.draw_patch_in_canvas(pal_u32, x, y, patch, canvas),
                        }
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

    /// Horizontal advance of `text` in virtual pixels, matching the per-glyph
    /// width and 4-pixel space/missing-glyph fallback of `draw_text_line`.
    fn text_width(&self, text: &str) -> i32 {
        let mut width = 0;
        for ch in text.bytes() {
            let c = ch.to_ascii_uppercase();
            if c != b' ' && (HU_FONTSTART..=HU_FONTEND).contains(&c) {
                let idx = (c - HU_FONTSTART) as usize;
                if let Some(patch) = &self.font[idx] {
                    if patch.len() >= 2 {
                        width += i16::from_le_bytes([patch[0], patch[1]]) as i32;
                        continue;
                    }
                }
            }
            width += 4;
        }
        width
    }

    /// Format the FPS overlay label (`FPS --` until the first complete window;
    /// absurd measured values clamp to the layout bound).
    fn format_fps_overlay(fps: Option<u32>) -> String {
        match fps {
            Some(value) => format!("FPS {}", value.min(crate::timing::FPS_DISPLAY_MAX)),
            None => "FPS --".to_string(),
        }
    }

    /// Draw the measured presented-frame rate at the top-right corner of the
    /// presentation target (`FPS --` before the first complete window). The
    /// glyphs keep the centered 4:3 content scale/vertical origin but the
    /// canvas is right-anchored to the full target width so 16:9/21:9
    /// gameplay places the counter at the screen's top-right edge. Opaque
    /// glyph pixels are recolored through the gamma-baked `pal_u32` while
    /// preserving the STCFN shading/outline: light gray at >= 35 fps, red below
    /// 35 fps.
    pub fn draw_fps_overlay(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        fps: Option<u32>,
    ) {
        let label = Self::format_fps_overlay(fps);
        let width = self.text_width(&label);
        let x = (VIRTUAL_WIDTH as i32 - FPS_OVERLAY_RIGHT_MARGIN - width).max(0);
        let color_index = match fps {
            Some(rate) if rate < FPS_OVERLAY_MIN_GOOD_FPS => FPS_OVERLAY_COLOR_WARNING,
            _ => FPS_OVERLAY_COLOR_NORMAL,
        };
        let layout = fb.layout();
        let content = layout.content;
        let canvas = ContentRect {
            x: layout.target_width.saturating_sub(content.width),
            y: content.y,
            width: content.width,
            height: content.height,
        };
        self.draw_text_line(
            fb,
            pal_u32,
            x,
            FPS_OVERLAY_Y,
            &label,
            canvas,
            Some(color_index),
        );
    }

    /// Draw the active message at `(HU_MSGX, HU_MSGY)` anchored at the target's
    /// top-left gameplay edge (outside the centered 4:3 content box) and, while
    /// the automap is active, the map title at `(HU_TITLEX, HU_TITLEY)` at the
    /// left edge of the full-width map band (`HU_Drawer` / `HUlib_drawTextLine`).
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
                None,
            );
        }
        if automap_active && !self.title.is_empty() {
            let y = HU_TITLEY_BASE - self.font_height();
            // Keep the centered 4:3 glyph scale/height, but anchor the title
            // at the left edge of the full-width automap map band instead of
            // the centered 4:3 content box.
            let title_canvas = ContentRect {
                x: 0,
                y: layout.content.y,
                width: layout.content.width,
                height: layout.content.height,
            };
            self.draw_text_line(
                fb,
                pal_u32,
                HU_TITLEX,
                y,
                &self.title,
                title_canvas,
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{shade_recolor_pixel, test_solid_patch, FrameLayout};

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
    fn hud_message_and_automap_title_anchor_to_full_width_left_edge() {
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

        // Automap title stays at the 4:3 glyph scale/vertical position but
        // anchors to the left edge of the full-width map band (x = 0), outside
        // the centered 4:3 content box on widescreen targets.
        hud.message_on = false;
        hud.title = "A".to_string();
        let mut title_fb = Framebuffer::new(fb_w, fb_h);
        title_fb.clear_u32(sentinel);
        hud.draw(&mut title_fb, &pal, true);
        let title_y = HU_TITLEY_BASE - hud.font_height();
        let region = (
            0usize,
            crate::render::virtual_to_native_boundary(4, layout.content.width, VIRTUAL_WIDTH),
            layout.virtual_y_to_target(title_y),
            layout.virtual_y_to_target(title_y + 8),
        );
        assert_region(&title_fb, region, pal[7], sentinel);
        assert_eq!(region.0, 0);
        assert!(region.0 < layout.content.x, "title leaves the 4:3 box");
        assert!(region.1 <= layout.content.width);
        assert!(region.2 >= layout.content.y && region.3 <= layout.content.bottom());
    }

    fn test_overlay_hud() -> HudMessenger {
        let mut stack = WadStack::new();
        for code in HU_FONTSTART..=HU_FONTEND {
            let name = format!("STCFN{:03}", code);
            stack.add_single_lump(&name, test_solid_patch(4, 7, 0, 0, 7));
        }
        HudMessenger::load(&stack)
    }

    fn transparent_test_patch() -> Vec<u8> {
        // 2x2 patch: row 0 has one opaque pixel in each column using distinct
        // source palette indices (7 and 8); row 1 is transparent.
        let mut patch = vec![0u8; 8 + 2 * 4];
        patch[0..2].copy_from_slice(&2i16.to_le_bytes());
        patch[2..4].copy_from_slice(&2i16.to_le_bytes());
        let col0 = patch.len() as u32;
        patch[8..12].copy_from_slice(&col0.to_le_bytes());
        patch.extend_from_slice(&[0, 1, 0, 7, 0, 0xff]);
        let col1 = patch.len() as u32;
        patch[12..16].copy_from_slice(&col1.to_le_bytes());
        patch.extend_from_slice(&[0, 1, 0, 8, 0, 0xff]);
        patch
    }

    #[test]
    fn fps_overlay_anchors_top_right_of_target_across_aspects() {
        let hud = test_overlay_hud();
        let pal = test_pal_u32();
        let sentinel = 0x00CAFEB0;
        let expected_color = shade_recolor_pixel(
            pal[FPS_OVERLAY_COLOR_NORMAL as usize],
            pal[7],
        );
        for (w, h) in [
            (640usize, 480usize),
            (1920, 1080),
            (2560, 1080),
            (1280, 1024),
        ] {
            let layout = FrameLayout::new(w, h);
            let content = layout.content;
            let mut fb = Framebuffer::new(w, h);
            fb.clear_u32(sentinel);
            hud.draw_fps_overlay(&mut fb, &pal, Some(120));
            // "FPS 120" is seven 4px cells: right-aligned to 320-4 on a
            // content-sized canvas shifted to the full target's right edge.
            let vx0 = VIRTUAL_WIDTH as i32 - FPS_OVERLAY_RIGHT_MARGIN - 28;
            let vx1 = VIRTUAL_WIDTH as i32 - FPS_OVERLAY_RIGHT_MARGIN;
            let canvas_x = w - content.width;
            let x0 = canvas_x
                + crate::render::virtual_to_native_boundary(vx0, content.width, VIRTUAL_WIDTH);
            let x1 = canvas_x
                + crate::render::virtual_to_native_boundary(vx1, content.width, VIRTUAL_WIDTH);
            let y0 = content.y
                + crate::render::virtual_to_native_boundary(
                    FPS_OVERLAY_Y,
                    content.height,
                    crate::render::VIRTUAL_HEIGHT,
                );
            let y1 = content.y
                + crate::render::virtual_to_native_boundary(
                    FPS_OVERLAY_Y + 7,
                    content.height,
                    crate::render::VIRTUAL_HEIGHT,
                );
            let mut changed = 0usize;
            for y in 0..h {
                for x in 0..w {
                    let px = fb.pixels[y * w + x];
                    if px != sentinel {
                        changed += 1;
                        assert_eq!(
                            px, expected_color,
                            "overlay color at {w}x{h} ({x},{y})"
                        );
                        assert!(
                            x >= x0 && x < x1 && y >= y0 && y < y1,
                            "overlay outside top-right target span at {w}x{h} \
                             ({x},{y}) bbox=({x0},{y0})-({x1},{y1})"
                        );
                    }
                }
            }
            assert!(changed > 0, "overlay drew nothing at {w}x{h}");
            assert!(x1 <= w && y0 >= content.y && y1 <= content.bottom());
            assert!(x0 > w / 2);
            if w > content.width {
                assert!(x0 > content.right(), "16:9/21:9 overlay uses full-target right edge");
            }
            assert_eq!(fb.pixels[0], sentinel, "top-left message area clear at {w}x{h}");
            for y in 0..content.y {
                for x in 0..w {
                    assert_eq!(
                        fb.pixels[y * w + x],
                        sentinel,
                        "letterbox bar untouched at {w}x{h} ({x},{y})"
                    );
                }
            }
        }
    }

    #[test]
    fn fps_overlay_formats_labels_and_uses_normal_or_red_color() {
        assert_eq!(HudMessenger::format_fps_overlay(None), "FPS --");
        assert_eq!(HudMessenger::format_fps_overlay(Some(35)), "FPS 35");
        assert_eq!(HudMessenger::format_fps_overlay(Some(120)), "FPS 120");
        assert_eq!(HudMessenger::format_fps_overlay(Some(12_345)), "FPS 9999");

        let hud = test_overlay_hud();
        let pal = test_pal_u32();
        let sentinel = 0x00CAFEB0;
        let normal = shade_recolor_pixel(pal[FPS_OVERLAY_COLOR_NORMAL as usize], pal[7]);
        let warning = shade_recolor_pixel(pal[FPS_OVERLAY_COLOR_WARNING as usize], pal[7]);
        assert_ne!(normal, warning);
        let draw = |fps: Option<u32>| {
            let mut fb = Framebuffer::new(640, 480);
            fb.clear_u32(sentinel);
            hud.draw_fps_overlay(&mut fb, &pal, fps);
            fb
        };
        for fps in [None, Some(35), Some(120), Some(720)] {
            let fb = draw(fps);
            let mut count = 0;
            for &px in &fb.pixels {
                if px != sentinel {
                    assert_eq!(px, normal, "normal color for {fps:?}");
                    count += 1;
                }
            }
            assert!(count > 0, "overlay drew nothing for {fps:?}");
        }
        for fps in [Some(0), Some(1), Some(34)] {
            let fb = draw(fps);
            let mut count = 0;
            for &px in &fb.pixels {
                if px != sentinel {
                    assert_eq!(px, warning, "warning color for {fps:?}");
                    count += 1;
                }
            }
            assert!(count > 0, "overlay drew nothing for {fps:?}");
        }
    }

    #[test]
    fn fps_overlay_missing_font_and_missing_glyphs_do_not_panic() {
        let pal = test_pal_u32();
        let sentinel = 0x00CAFEB0;
        // No font lumps: every glyph falls back to a 4px advance, nothing draws.
        let empty = HudMessenger::load(&WadStack::new());
        let mut fb = Framebuffer::new(640, 480);
        fb.clear_u32(sentinel);
        empty.draw_fps_overlay(&mut fb, &pal, None);
        empty.draw_fps_overlay(&mut fb, &pal, Some(120));
        assert!(fb.pixels.iter().all(|&p| p == sentinel));

        // Partial font (only 'F'): missing glyphs advance without panicking,
        // and the present glyph still renders in the selected shade.
        let mut stack = WadStack::new();
        stack.add_single_lump("STCFN070", test_solid_patch(4, 7, 0, 0, 7));
        let partial = HudMessenger::load(&stack);
        let mut fb = Framebuffer::new(640, 480);
        fb.clear_u32(sentinel);
        partial.draw_fps_overlay(&mut fb, &pal, Some(10));
        let warning = shade_recolor_pixel(pal[FPS_OVERLAY_COLOR_WARNING as usize], pal[7]);
        assert!(fb.pixels.iter().any(|&p| p == warning));
        assert!(fb.pixels.iter().all(|&p| p == sentinel || p == warning));
    }

    #[test]
    fn colorized_canvas_patch_shades_opaque_pixels_and_preserves_transparency() {
        let mut pal = test_pal_u32();
        pal[8] = 0x0080_0000; // dimmer source than pal[7]
        let sentinel = 0x00CAFEB0;
        let (w, h) = (640usize, 480usize);
        let mut fb = Framebuffer::new(w, h);
        fb.clear_u32(sentinel);
        let canvas = fb.layout().content;
        let patch = transparent_test_patch();
        fb.draw_patch_in_canvas_colorized(&pal, 176, 10, 20, &patch, canvas);
        let x0 = crate::render::virtual_to_native_boundary(10, canvas.width, VIRTUAL_WIDTH);
        let x1 = crate::render::virtual_to_native_boundary(11, canvas.width, VIRTUAL_WIDTH);
        let x2 = crate::render::virtual_to_native_boundary(12, canvas.width, VIRTUAL_WIDTH);
        let y0 = crate::render::virtual_to_native_boundary(
            20,
            canvas.height,
            crate::render::VIRTUAL_HEIGHT,
        );
        let y1 = crate::render::virtual_to_native_boundary(
            21,
            canvas.height,
            crate::render::VIRTUAL_HEIGHT,
        );
        let target = pal[176];
        let expected0 = shade_recolor_pixel(target, pal[7]);
        let expected1 = shade_recolor_pixel(target, pal[8]);
        assert_ne!(expected0, expected1, "source brightness must affect recolor");
        let mut painted = 0usize;
        for y in 0..h {
            for x in 0..w {
                let inside_y = y >= y0 && y < y1;
                let expected = if inside_y && x >= x0 && x < x1 {
                    expected0
                } else if inside_y && x >= x1 && x < x2 {
                    expected1
                } else {
                    // Transparent row 1 and outside pixels stay untouched.
                    sentinel
                };
                assert_eq!(fb.pixels[y * w + x], expected, "colorized patch ({x},{y})");
                if expected != sentinel {
                    painted += 1;
                }
            }
        }
        assert!(painted > 0);
    }

    #[test]
    fn fps_overlay_is_drawn_before_flash_tinting() {
        use crate::render::{ColorTables, Palette, NUM_PALETTES};

        let mut pal = Palette::from_playpal(&vec![0u8; NUM_PALETTES * 768]);
        let mut base = [0u32; 256];
        for i in 0..256usize {
            let r = i as u32;
            let g = 255 - i as u32;
            let b = (i * 7 % 256) as u32;
            base[i] = (r << 16) | (g << 8) | b;
        }
        pal.palettes[0][0] = base;
        let mut pain = [0u32; 256];
        for i in 0..256usize {
            let r = (base[i] >> 16) & 0xFF;
            let g = (base[i] >> 8) & 0xFF;
            let b = base[i] & 0xFF;
            pain[i] = (r << 16) | ((g / 2) << 8) | (b / 4);
        }
        pal.palettes[0][1] = pain;
        let tables = ColorTables::build(&pal, &[], 0);

        let hud = test_overlay_hud();
        let (w, h) = (1920usize, 1080usize);
        let layout = FrameLayout::new(w, h);
        let sentinel = 0x00CAFEB0;
        let mut fb = Framebuffer::new(w, h);
        fb.clear_u32(sentinel);
        hud.draw_fps_overlay(&mut fb, &tables.pal_u32, Some(120));
        let overlay: Vec<(usize, u32)> = fb
            .pixels
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, px)| px != sentinel)
            .collect();
        assert!(!overlay.is_empty());

        let tint = &tables.flash_tints[1];
        assert!(!tint.is_identity());
        let mut full = vec![0u32; w * h];
        assert!(tables.apply_flash(1, &fb.pixels, &mut full));
        for &(idx, base_px) in &overlay {
            assert_eq!(
                full[idx],
                tint.apply(base_px),
                "gameplay full-frame flash must tint the overlay"
            );
        }
        let mut content = vec![0u32; w * h];
        assert!(tables.apply_flash_content_only(1, &fb.pixels, &mut content, layout));
        let mut outside_content = 0usize;
        for &(idx, base_px) in &overlay {
            let x = idx % w;
            let y = idx / w;
            let in_content = x >= layout.content.x
                && x < layout.content.right()
                && y >= layout.content.y
                && y < layout.content.bottom();
            if in_content {
                assert_eq!(
                    content[idx],
                    tint.apply(base_px),
                    "automap content-only flash tints overlay pixels inside content"
                );
            } else {
                outside_content += 1;
                assert_eq!(
                    content[idx], base_px,
                    "overlay pixels in widescreen side area stay untinted like bars"
                );
            }
        }
        assert!(
            outside_content > 0,
            "16:9 top-right overlay extends beyond the centered 4:3 content"
        );
        assert_eq!(content[0], sentinel, "bars stay untinted in content-only flash");

        // On a 4:3 target the whole overlay is inside content and is tinted by
        // the content-only flash.
        let mut fb4 = Framebuffer::new(640, 480);
        fb4.clear_u32(sentinel);
        hud.draw_fps_overlay(&mut fb4, &tables.pal_u32, Some(120));
        let mut content4 = vec![0u32; 640 * 480];
        assert!(tables.apply_flash_content_only(1, &fb4.pixels, &mut content4, FrameLayout::new(640, 480)));
        for (idx, &base_px) in fb4.pixels.iter().enumerate() {
            if base_px != sentinel {
                assert_eq!(content4[idx], tint.apply(base_px));
            }
        }

        // Wipe/base-palette path: palette 0 reports no work; overlay remains in
        // its base-palette color.
        let mut untouched = vec![0u32; w * h];
        assert!(!tables.apply_flash(0, &fb.pixels, &mut untouched));
        for &(idx, base_px) in &overlay {
            assert_eq!(fb.pixels[idx], base_px);
        }
    }

    #[test]
    fn deh_strings_drive_hud_map_title_and_pickup_message() {
        let mut deh = doom_sim::deh::DehState::new();
        for (key, value) in [
            ("HUSTR_E1M1", "E1M1: Modded Hangar"),
            ("GOTARMOR", "Picked up modded armor."),
        ] {
            let entry = deh
                .strings
                .iter_mut()
                .find(|entry| entry.key == key)
                .unwrap_or_else(|| panic!("missing DeH key {key}"));
            entry.current = value.as_bytes().to_vec();
        }
        let mut hud = HudMessenger::load(&WadStack::new());
        hud.start(Mission::Doom, 1, 1, &deh);
        assert_eq!(hud.title, "E1M1: Modded Hangar");

        let mut msg = Some(doom_sim::player::MessageKey::Armor);
        hud.tick(&mut msg, true, &deh);
        assert!(hud.message_on);
        assert_eq!(hud.message, "Picked up modded armor.");
        assert_eq!(msg, None);

        // Without a DeH patch the HUD uses the existing Vanilla defaults.
        let vanilla = doom_sim::deh::DehState::new();
        hud.start(Mission::Doom, 1, 1, &vanilla);
        assert_eq!(hud.title, "E1M1: Hangar");
        let mut msg = Some(doom_sim::player::MessageKey::Armor);
        hud.tick(&mut msg, true, &vanilla);
        assert_eq!(hud.message, "Picked up the armor.");
    }
}
