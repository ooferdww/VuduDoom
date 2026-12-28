//! Vanilla Doom automap (`doom_og/am_map.c`).
//!
//! Presentation-side state only: this module never mutates `doom_sim` state or RNG.
//! `ML_MAPPED` line visibility is tracked render-side in `ViewportRenderer` and passed in
//! as a read-only seen bitset when drawing.

use doom_sim::fixed::{Fixed, FRACBITS, FRACUNIT};
use doom_sim::level::Level;
use doom_sim::player::{pbody, PlayerBody, MAXPLAYERS};
use doom_sim::tables::{fine_cosine, fine_sine};
use doom_wad::map::{ML_DONTDRAW, ML_MAPPED, ML_SECRET};
use doom_wad::stack::WadStack;
use vudu_platform::Key;

use crate::cheats::{key_to_doom_byte, CheatSeq, CHEAT_AMAP_SEQ};

use super::interp::{f64_to_fixed, fixed_to_f64 as fixed_to_f64_fs, RenderFrameState};
use super::textures::{clip_patch_post_length, next_patch_post_top};
use super::{FrameLayout, Framebuffer, VIRTUAL_HEIGHT, VIRTUAL_VIEW_HEIGHT, VIRTUAL_WIDTH};

// Vanilla automap color table (`am_map.c:52-85`). Colors are palette indices.
const REDS: i32 = 256 - 5 * 16;
const GREENS: i32 = 7 * 16;
const GRAYS: i32 = 6 * 16;
const BROWNS: i32 = 4 * 16;
const YELLOWS: i32 = 256 - 32 + 7;
const BLACK: i32 = 0;
const WHITE: i32 = 256 - 47;

const WALLRANGE: i32 = 16;
const TSWALLCOLORS: i32 = GRAYS;
const FDWALLCOLORS: i32 = BROWNS;
const CDWALLCOLORS: i32 = YELLOWS;
const THINGCOLORS: i32 = GREENS;
const WALLCOLORS: i32 = REDS;
const YOURCOLORS: i32 = WHITE;
const SECRETWALLCOLORS: i32 = WALLCOLORS;
const GRIDCOLORS: i32 = GRAYS + 8;
const XHAIRCOLORS: i32 = GRAYS;
const BACKGROUND: i32 = BLACK;

const AM_NUMMARKPOINTS: usize = 10;

// Scale/zoom/pan constants (`am_map.c:104-123`).
const INITSCALEMTOF: Fixed = Fixed(13107); // (int)(.2 * FRACUNIT)
const F_PANINC: i32 = 4;
const M_ZOOMIN: Fixed = Fixed(66846); // (int)(1.02 * FRACUNIT)
const M_ZOOMOUT: Fixed = Fixed(64250); // (int)(FRACUNIT / 1.02)
const LEVEL_INIT_SCALE_DIV: Fixed = Fixed(45875); // (int)(0.7 * FRACUNIT)

// Default virtual-window fallback until `start`/`draw` configure the native
// framebuffer window (native width, height above the scaled status bar).
const FINIT_WIDTH: i32 = VIRTUAL_WIDTH as i32;
const FINIT_HEIGHT: i32 = VIRTUAL_VIEW_HEIGHT as i32;

/// Map-space coordinates keep `MAPBITS` integer map units and `FRACBITS`
/// fractional bits, i.e. world 16.16 coordinates shifted right by
/// `FRACTOMAPBITS`. This keeps pan/zoom window coordinates and map extents in
/// range on large maps and wide map frames.
const MAPBITS: i32 = 12;
const FRACTOMAPBITS: i32 = FRACBITS - MAPBITS;
const PLAYERRADIUS: i32 = 16 << MAPBITS;
const MAPBLOCKUNITS: i32 = 128;
const MAPBLOCKSIZE: Fixed = Fixed(MAPBLOCKUNITS << MAPBITS);
const MAXINT: i32 = i32::MAX;

/// Convert a world 16.16 fixed coordinate to automap map-space fixed.
#[inline]
fn world_to_map(v: Fixed) -> Fixed {
    Fixed(v.0 >> FRACTOMAPBITS)
}

// Vanilla key codes (`doomdef.h`).
const KEY_TAB: u8 = 9;
const KEY_LEFTARROW: u8 = 0xac;
const KEY_UPARROW: u8 = 0xad;
const KEY_RIGHTARROW: u8 = 0xae;
const KEY_DOWNARROW: u8 = 0xaf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FPoint {
    x: i32,
    y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FLine {
    a: FPoint,
    b: FPoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MPoint {
    x: Fixed,
    y: Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MLine {
    a: MPoint,
    b: MPoint,
}

const fn mp(x: i32, y: i32) -> MPoint {
    MPoint {
        x: Fixed(x),
        y: Fixed(y),
    }
}

const fn ml(ax: i32, ay: i32, bx: i32, by: i32) -> MLine {
    MLine {
        a: mp(ax, ay),
        b: mp(bx, by),
    }
}

const ARROW_R: i32 = (8 * PLAYERRADIUS) / 7;

/// `player_arrow[]` (`am_map.c:160-171`), fixed-point vertices with C integer truncation.
const PLAYER_ARROW: [MLine; 7] = [
    ml(-ARROW_R + ARROW_R / 8, 0, ARROW_R, 0),
    ml(ARROW_R, 0, ARROW_R - ARROW_R / 2, ARROW_R / 4),
    ml(ARROW_R, 0, ARROW_R - ARROW_R / 2, -ARROW_R / 4),
    ml(-ARROW_R + ARROW_R / 8, 0, -ARROW_R - ARROW_R / 8, ARROW_R / 4),
    ml(-ARROW_R + ARROW_R / 8, 0, -ARROW_R - ARROW_R / 8, -ARROW_R / 4),
    ml(-ARROW_R + 3 * ARROW_R / 8, 0, -ARROW_R + ARROW_R / 8, ARROW_R / 4),
    ml(-ARROW_R + 3 * ARROW_R / 8, 0, -ARROW_R + ARROW_R / 8, -ARROW_R / 4),
];

/// `cheat_player_arrow[]` (`am_map.c:174-191`).
const CHEAT_PLAYER_ARROW: [MLine; 16] = [
    ml(-ARROW_R + ARROW_R / 8, 0, ARROW_R, 0),
    ml(ARROW_R, 0, ARROW_R - ARROW_R / 2, ARROW_R / 6),
    ml(ARROW_R, 0, ARROW_R - ARROW_R / 2, -ARROW_R / 6),
    ml(-ARROW_R + ARROW_R / 8, 0, -ARROW_R - ARROW_R / 8, ARROW_R / 6),
    ml(-ARROW_R + ARROW_R / 8, 0, -ARROW_R - ARROW_R / 8, -ARROW_R / 6),
    ml(-ARROW_R + 3 * ARROW_R / 8, 0, -ARROW_R + ARROW_R / 8, ARROW_R / 6),
    ml(-ARROW_R + 3 * ARROW_R / 8, 0, -ARROW_R + ARROW_R / 8, -ARROW_R / 6),
    ml(-ARROW_R / 2, 0, -ARROW_R / 2, -ARROW_R / 6),
    ml(-ARROW_R / 2, -ARROW_R / 6, -ARROW_R / 2 + ARROW_R / 6, -ARROW_R / 6),
    ml(-ARROW_R / 2 + ARROW_R / 6, -ARROW_R / 6, -ARROW_R / 2 + ARROW_R / 6, ARROW_R / 4),
    ml(-ARROW_R / 6, 0, -ARROW_R / 6, -ARROW_R / 6),
    ml(-ARROW_R / 6, -ARROW_R / 6, 0, -ARROW_R / 6),
    ml(0, -ARROW_R / 6, 0, ARROW_R / 4),
    ml(ARROW_R / 6, ARROW_R / 4, ARROW_R / 6, -ARROW_R / 7),
    ml(ARROW_R / 6, -ARROW_R / 7, ARROW_R / 6 + ARROW_R / 32, -ARROW_R / 7 - ARROW_R / 32),
    ml(
        ARROW_R / 6 + ARROW_R / 32,
        -ARROW_R / 7 - ARROW_R / 32,
        ARROW_R / 6 + ARROW_R / 10,
        -ARROW_R / 7,
    ),
];

/// `thintriangle_guy[]` (`am_map.c:205-209`): fixed-point `-.5`, `-.7`, etc.
const THIN_TRIANGLE: [MLine; 3] = [
    ml(-32768, -45875, 65536, 0),
    ml(65536, 0, -32768, 45875),
    ml(-32768, 45875, -32768, -45875),
];

#[inline]
fn half(v: Fixed) -> Fixed {
    Fixed(v.0 / 2)
}

/// Automap colors pre-resolved from the active gamma-baked base palette.
/// Constant colors stay in `u32` form and are refreshed only when the base
/// palette changes (gamma change); dynamic `base + lightlev` colors use the
/// stored palette lookup at draw time.
struct AutomapColors {
    wall: u32,
    teleporter: u32,
    secret_wall: u32,
    fd_wall: u32,
    cd_wall: u32,
    ts_wall: u32,
    thing: u32,
    your: u32,
    grid: u32,
    crosshair: u32,
    background: u32,
    unseen: u32,
    player: [u32; MAXPLAYERS],
    invisible_player: u32,
}

impl AutomapColors {
    fn from_palette(pal_u32: &[u32; 256]) -> Self {
        let color = |index: i32| pal_u32[(index as u8) as usize];
        Self {
            wall: color(WALLCOLORS),
            teleporter: color(WALLCOLORS + WALLRANGE / 2),
            secret_wall: color(SECRETWALLCOLORS),
            fd_wall: color(FDWALLCOLORS),
            cd_wall: color(CDWALLCOLORS),
            ts_wall: color(TSWALLCOLORS),
            thing: color(THINGCOLORS),
            your: color(YOURCOLORS),
            grid: color(GRIDCOLORS),
            crosshair: color(XHAIRCOLORS),
            background: color(BACKGROUND),
            unseen: color(GRAYS + 3),
            player: [
                color(GREENS),
                color(GRAYS),
                color(BROWNS),
                color(REDS),
            ],
            invisible_player: color(246),
        }
    }
}

/// Vanilla automap state and drawing (`am_map.c`).
pub struct Automap {
    active: bool,

    // Base palette snapshot and pre-resolved constant colors (gamma-aware).
    palette: [u32; 256],
    colors: AutomapColors,

    // Window rectangle on screen (`f_x/f_y/f_w/f_h`).
    f_x: i32,
    f_y: i32,
    f_w: i32,
    f_h: i32,

    lightlev: i32,
    amclock: i32,

    m_paninc: MPoint,
    mtof_zoommul: Fixed,
    ftom_zoommul: Fixed,

    m_x: Fixed,
    m_y: Fixed,
    m_x2: Fixed,
    m_y2: Fixed,

    m_w: Fixed,
    m_h: Fixed,

    min_x: Fixed,
    min_y: Fixed,
    max_x: Fixed,
    max_y: Fixed,

    max_w: Fixed,
    max_h: Fixed,
    min_w: Fixed,
    min_h: Fixed,

    min_scale_mtof: Fixed,
    max_scale_mtof: Fixed,

    old_m_w: Fixed,
    old_m_h: Fixed,
    old_m_x: Fixed,
    old_m_y: Fixed,

    f_oldloc_x: Fixed,
    f_oldloc_y: Fixed,

    scale_mtof: Fixed,
    scale_ftom: Fixed,

    marknums: [Option<Vec<u8>>; AM_NUMMARKPOINTS],
    markpoints: [MPoint; AM_NUMMARKPOINTS],
    markpointnum: usize,

    followplayer: bool,
    grid: bool,
    cheating: i32,

    // Vanilla `AM_Responder` statics.
    bigstate: bool,
    last_level: i32,
    last_episode: i32,
    cheat_amap: CheatSeq,

    pending_message: Option<String>,
    deh: doom_sim::deh::DehState,

    // Key-up emulation from polling the platform's live key state.
    held_right: bool,
    held_left: bool,
    held_up: bool,
    held_down: bool,
    held_zoom_in: bool,
    held_zoom_out: bool,
}

impl Automap {
    pub fn new() -> Self {
        let zero_palette = [0u32; 256];
        Self {
            active: false,
            palette: zero_palette,
            colors: AutomapColors::from_palette(&zero_palette),
            f_x: 0,
            f_y: 0,
            f_w: FINIT_WIDTH,
            f_h: FINIT_HEIGHT,
            lightlev: 0,
            amclock: 0,
            m_paninc: mp(0, 0),
            mtof_zoommul: Fixed::ONE,
            ftom_zoommul: Fixed::ONE,
            m_x: Fixed::ZERO,
            m_y: Fixed::ZERO,
            m_x2: Fixed::ZERO,
            m_y2: Fixed::ZERO,
            m_w: Fixed::ZERO,
            m_h: Fixed::ZERO,
            min_x: Fixed::ZERO,
            min_y: Fixed::ZERO,
            max_x: Fixed::ZERO,
            max_y: Fixed::ZERO,
            max_w: Fixed::ZERO,
            max_h: Fixed::ZERO,
            min_w: Fixed::ZERO,
            min_h: Fixed::ZERO,
            min_scale_mtof: Fixed::ZERO,
            max_scale_mtof: Fixed::ZERO,
            old_m_w: Fixed::ZERO,
            old_m_h: Fixed::ZERO,
            old_m_x: Fixed::ZERO,
            old_m_y: Fixed::ZERO,
            f_oldloc_x: Fixed(MAXINT),
            f_oldloc_y: Fixed::ZERO,
            scale_mtof: INITSCALEMTOF,
            scale_ftom: Fixed::ZERO,
            marknums: std::array::from_fn(|_| None),
            markpoints: [mp(-1, 0); AM_NUMMARKPOINTS],
            markpointnum: 0,
            followplayer: true,
            grid: false,
            cheating: 0,
            bigstate: false,
            last_level: -1,
            last_episode: -1,
            cheat_amap: CheatSeq::new(CHEAT_AMAP_SEQ),
            pending_message: None,
            deh: doom_sim::deh::DehState::new(),
            held_right: false,
            held_left: false,
            held_up: false,
            held_down: false,
            held_zoom_in: false,
            held_zoom_out: false,
        }
    }

    #[allow(dead_code)]
    pub fn load(stack: &WadStack) -> Self {
        Self::load_with_deh(stack, &doom_sim::deh::DehState::new())
    }

    pub fn load_with_deh(stack: &WadStack, deh: &doom_sim::deh::DehState) -> Self {
        let mut am = Self::new();
        am.deh = deh.clone();
        am.cheat_amap = CheatSeq::new(&crate::cheats::map_cheat_sequence(deh));
        for i in 0..AM_NUMMARKPOINTS {
            let name = format!("AMMNUM{}", i);
            am.marknums[i] = stack.lump_data_by_name(&name).map(|b| b.to_vec());
        }
        am
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Boom `cheat_ddt` (`boom202/M_CHEAT.C:358-364`): advance the automap
    /// cheat display state `(ddt_cheating + 1) % 3` while the automap is open.
    pub fn cycle_cheating(&mut self) {
        self.cheating = (self.cheating + 1) % 3;
    }

    /// `true` when arrow keys are being consumed to pan the automap (`!followplayer`).
    #[inline]
    pub fn consumes_arrow_keys(&self) -> bool {
        self.active && !self.followplayer
    }

    pub fn take_message(&mut self) -> Option<String> {
        self.pending_message.take()
    }

    /// Vanilla `AM_Stop`.
    pub fn stop(&mut self) {
        self.active = false;
        // Vanilla `AM_Stop` does not touch `AM_Responder`'s `bigstate` static;
        // only the Tab (`AM_ENDKEY`) path clears it before stopping. Keep that
        // static-like persistence faithfully across death/level/save-load stops.
    }

    // -----------------------------------------------------------------------
    // Coordinate transforms (`am_map.c:118-123`)
    // -----------------------------------------------------------------------

    #[inline]
    fn ftom(&self, x: i32) -> Fixed {
        Fixed(x.wrapping_shl(FRACBITS as u32)).mul(self.scale_ftom)
    }

    #[inline]
    fn mtof(&self, x: Fixed) -> i32 {
        // 64-bit intermediate prevents overflow when scaling map-space
        // coordinates by the automap zoom factor.
        let prod = (x.0 as i64) * (self.scale_mtof.0 as i64);
        ((prod >> FRACBITS) >> FRACBITS) as i32
    }

    // These transforms produce coordinates local to the map frame
    // (`0..f_w`, `0..f_h`), matching Vanilla's framebuffer-space clipping and
    // Bresenham drawing. `put_fb` applies the `(f_x, f_y)` content offset once
    // when writing to the full-target framebuffer. (CXMTOF/CYMTOF in
    // `am_map.c` add `f_x`/`f_y`, but Vanilla always keeps those at zero.)
    #[inline]
    fn cxmtof(&self, x: Fixed) -> i32 {
        self.mtof(x - self.m_x)
    }

    #[inline]
    fn cymtof(&self, y: Fixed) -> i32 {
        self.f_h.wrapping_sub(self.mtof(y - self.m_y))
    }

    // -----------------------------------------------------------------------
    // State transitions / geometry setup
    // -----------------------------------------------------------------------

    fn clear_marks(&mut self) {
        for p in &mut self.markpoints {
            p.x = Fixed(-1);
        }
        self.markpointnum = 0;
    }

    fn add_mark(&mut self) {
        let p = &mut self.markpoints[self.markpointnum];
        p.x = self.m_x + half(self.m_w);
        p.y = self.m_y + half(self.m_h);
        self.markpointnum = (self.markpointnum + 1) % AM_NUMMARKPOINTS;
    }

    /// Native-window zoom bounds (`AM_LevelInit`): map extent -> screen scale.
    /// Both bounds derive from the native map window (`f_w`, `f_h`) so the
    /// opening zoom (`min_scale / 0.7`) and maximum zoom stay consistent across
    /// resolutions.
    #[inline]
    fn map_scale_bounds(f_w: i32, f_h: i32, max_w: Fixed, max_h: Fixed) -> (Fixed, Fixed) {
        let a = Fixed(f_w.wrapping_shl(FRACBITS as u32)).div(max_w);
        let b = Fixed(f_h.wrapping_shl(FRACBITS as u32)).div(max_h);
        let min_scale_mtof = if a < b { a } else { b };
        let max_scale_mtof = Fixed(f_h.wrapping_shl(FRACBITS as u32))
            .div(Fixed(2 * PLAYERRADIUS));
        (min_scale_mtof, max_scale_mtof)
    }

    fn find_min_max_boundaries(&mut self, level: &Level) {
        let mut min_x = Fixed(MAXINT);
        let mut min_y = Fixed(MAXINT);
        let mut max_x = Fixed(-MAXINT);
        let mut max_y = Fixed(-MAXINT);

        // Exact Vanilla loop, including the `else if` structure.
        for v in &level.vertexes {
            if v.x < min_x {
                min_x = v.x;
            } else if v.x > max_x {
                max_x = v.x;
            }
            if v.y < min_y {
                min_y = v.y;
            } else if v.y > max_y {
                max_y = v.y;
            }
        }

        // Degenerate-map safety (never occurs on normal IWAD maps).
        if max_x < min_x || max_x.0 == -MAXINT {
            max_x = min_x;
        }
        if max_y < min_y || max_y.0 == -MAXINT {
            max_y = min_y;
        }

        // Store map bounds in automap map-space units.
        min_x = world_to_map(min_x);
        min_y = world_to_map(min_y);
        max_x = world_to_map(max_x);
        max_y = world_to_map(max_y);

        let mut max_w = max_x - min_x;
        let mut max_h = max_y - min_y;
        if max_w.0 <= 0 {
            max_w = Fixed(FRACUNIT);
        }
        if max_h.0 <= 0 {
            max_h = Fixed(FRACUNIT);
        }

        self.min_x = min_x;
        self.min_y = min_y;
        self.max_x = max_x;
        self.max_y = max_y;
        self.max_w = max_w;
        self.max_h = max_h;
        self.min_w = Fixed(2 * PLAYERRADIUS);
        self.min_h = Fixed(2 * PLAYERRADIUS);

        let (min_scale_mtof, max_scale_mtof) =
            Self::map_scale_bounds(self.f_w, self.f_h, max_w, max_h);
        self.min_scale_mtof = min_scale_mtof;
        self.max_scale_mtof = max_scale_mtof;
    }

    /// Configure the native automap window as the full-width map band above
    /// the status bar. The frame dimensions (`f_w`, `f_h`) drive the map
    /// transform/zoom bounds; `(f_x, f_y)` is the target-space offset applied
    /// once when drawing into the full-target framebuffer (zero horizontally,
    /// `content.y` on taller-than-4:3 targets with letterbox bars). Returns
    /// `true` when the window dimensions changed.
    fn set_window_size(&mut self, layout: FrameLayout) -> bool {
        let rect = layout.automap_rect();
        let f_x = rect.x as i32;
        let f_y = rect.y as i32;
        let f_w = rect.width.min(layout.target_width).max(1) as i32;
        let f_h = rect.height.min(layout.target_height).max(1) as i32;
        if self.f_x != f_x || self.f_y != f_y || self.f_w != f_w || self.f_h != f_h {
            self.f_x = f_x;
            self.f_y = f_y;
            self.f_w = f_w;
            self.f_h = f_h;
            true
        } else {
            false
        }
    }

    /// Vanilla `AM_LevelInit`.
    fn level_init(&mut self, level: &Level) {
        self.clear_marks();
        self.find_min_max_boundaries(level);

        self.scale_mtof = self.min_scale_mtof.div(LEVEL_INIT_SCALE_DIV);
        if self.scale_mtof > self.max_scale_mtof {
            self.scale_mtof = self.min_scale_mtof;
        }
        self.scale_ftom = Fixed::ONE.div(self.scale_mtof);
    }

    fn change_window_loc(&mut self) {
        if self.m_paninc.x.0 != 0 || self.m_paninc.y.0 != 0 {
            self.followplayer = false;
            self.f_oldloc_x = Fixed(MAXINT);
        }

        self.m_x = self.m_x + self.m_paninc.x;
        self.m_y = self.m_y + self.m_paninc.y;

        let center_x = self.m_x + half(self.m_w);
        if center_x > self.max_x {
            self.m_x = self.max_x - half(self.m_w);
        } else if center_x < self.min_x {
            self.m_x = self.min_x - half(self.m_w);
        }

        let center_y = self.m_y + half(self.m_h);
        if center_y > self.max_y {
            self.m_y = self.max_y - half(self.m_h);
        } else if center_y < self.min_y {
            self.m_y = self.min_y - half(self.m_h);
        }

        self.m_x2 = self.m_x + self.m_w;
        self.m_y2 = self.m_y + self.m_h;
    }

    /// Vanilla `AM_initVariables`.
    fn init_variables(&mut self, body: &PlayerBody) {
        self.active = true;
        self.f_oldloc_x = Fixed(MAXINT);
        self.amclock = 0;
        self.lightlev = 0;

        self.m_paninc = mp(0, 0);
        self.ftom_zoommul = Fixed::ONE;
        self.mtof_zoommul = Fixed::ONE;
        self.held_right = false;
        self.held_left = false;
        self.held_up = false;
        self.held_down = false;
        self.held_zoom_in = false;
        self.held_zoom_out = false;

        self.m_w = self.ftom(self.f_w);
        self.m_h = self.ftom(self.f_h);

        self.m_x = world_to_map(body.x) - half(self.m_w);
        self.m_y = world_to_map(body.y) - half(self.m_h);
        self.change_window_loc();

        self.old_m_x = self.m_x;
        self.old_m_y = self.m_y;
        self.old_m_w = self.m_w;
        self.old_m_h = self.m_h;
    }

    /// Vanilla `AM_Start`, with the native framebuffer dimensions so the map
    /// window and zoom bounds follow the runtime resolution.
    pub fn start(
        &mut self,
        episode: u8,
        map: u8,
        level: &Level,
        body: &PlayerBody,
        fb_width: usize,
        fb_height: usize,
        widescreen: bool,
    ) {
        if self.active {
            self.stop();
        }
        if self.set_window_size(FrameLayout::with_widescreen(
            fb_width,
            fb_height,
            widescreen,
        )) {
            // Recompute level bounds/zoom for the new native window.
            self.last_level = -1;
            self.last_episode = -1;
        }
        if self.last_level != map as i32 || self.last_episode != episode as i32 {
            self.level_init(level);
            self.last_level = map as i32;
            self.last_episode = episode as i32;
        }
        self.init_variables(body);
    }

    fn save_scale_and_loc(&mut self) {
        self.old_m_x = self.m_x;
        self.old_m_y = self.m_y;
        self.old_m_w = self.m_w;
        self.old_m_h = self.m_h;
    }

    fn restore_scale_and_loc(&mut self, body: &PlayerBody) {
        self.m_w = self.old_m_w;
        self.m_h = self.old_m_h;
        if !self.followplayer {
            self.m_x = self.old_m_x;
            self.m_y = self.old_m_y;
        } else {
            self.m_x = world_to_map(body.x) - half(self.m_w);
            self.m_y = world_to_map(body.y) - half(self.m_h);
        }
        self.m_x2 = self.m_x + self.m_w;
        self.m_y2 = self.m_y + self.m_h;

        self.scale_mtof = Fixed(self.f_w.wrapping_shl(FRACBITS as u32)).div(self.m_w);
        self.scale_ftom = Fixed::ONE.div(self.scale_mtof);
    }

    fn activate_new_scale(&mut self) {
        self.m_x = self.m_x + half(self.m_w);
        self.m_y = self.m_y + half(self.m_h);
        self.m_w = self.ftom(self.f_w);
        self.m_h = self.ftom(self.f_h);
        self.m_x = self.m_x - half(self.m_w);
        self.m_y = self.m_y - half(self.m_h);
        self.m_x2 = self.m_x + self.m_w;
        self.m_y2 = self.m_y + self.m_h;
    }

    fn min_out_window_scale(&mut self) {
        self.scale_mtof = self.min_scale_mtof;
        self.scale_ftom = Fixed::ONE.div(self.scale_mtof);
        self.activate_new_scale();
    }

    fn max_out_window_scale(&mut self) {
        self.scale_mtof = self.max_scale_mtof;
        self.scale_ftom = Fixed::ONE.div(self.scale_mtof);
        self.activate_new_scale();
    }

    fn change_window_scale(&mut self) {
        self.scale_mtof = self.scale_mtof.mul(self.mtof_zoommul);
        self.scale_ftom = Fixed::ONE.div(self.scale_mtof);

        if self.scale_mtof < self.min_scale_mtof {
            self.min_out_window_scale();
        } else if self.scale_mtof > self.max_scale_mtof {
            self.max_out_window_scale();
        } else {
            self.activate_new_scale();
        }
    }

    /// Center the map window on a target player position using the vanilla
    /// framebuffer-pixel quantization (`FTOM(MTOF(x))`).
    fn set_follow_target(&mut self, x: Fixed, y: Fixed) {
        let x = world_to_map(x);
        let y = world_to_map(y);
        if self.f_oldloc_x != x || self.f_oldloc_y != y {
            let fb_x = self.mtof(x);
            let fb_y = self.mtof(y);
            self.m_x = self.ftom(fb_x) - half(self.m_w);
            self.m_y = self.ftom(fb_y) - half(self.m_h);
            self.m_x2 = self.m_x + self.m_w;
            self.m_y2 = self.m_y + self.m_h;
            self.f_oldloc_x = x;
            self.f_oldloc_y = y;
        }
    }

    fn do_follow_player(&mut self, body: &PlayerBody) {
        self.set_follow_target(body.x, body.y);
    }

    /// Convert a fixed-point framebuffer-pixel length to map units using the
    /// current zoom scale. Unlike `ftom`, this preserves fractional pixels so
    /// resolution-scaled pan steps stay continuous.
    #[inline]
    fn ftom_px(&self, px: Fixed) -> Fixed {
        px.mul(self.scale_ftom)
    }

    /// Resolution-scaled pan step in native framebuffer pixels for one tic:
    /// `F_PANINC` at the 320x200 virtual baseline, scaled independently per
    /// axis to the current map frame size (base map band is 320x168). This
    /// keeps screen-relative pan speed constant across resolutions and aspects.
    #[inline]
    fn pan_step_px(&self) -> (Fixed, Fixed) {
        let scale_axis = |native: i32, base: i32| -> Fixed {
            let num = F_PANINC as i64 * native.max(0) as i64;
            let fixed = ((num << FRACBITS) / base.max(1) as i64)
                .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            Fixed(fixed)
        };
        (
            scale_axis(self.f_w, VIRTUAL_WIDTH as i32),
            scale_axis(self.f_h, VIRTUAL_VIEW_HEIGHT as i32),
        )
    }

    /// Map-space pan increment for one automap tic at the current window size
    /// and zoom scale.
    #[inline]
    fn pan_map_delta(&self) -> MPoint {
        let (step_x, step_y) = self.pan_step_px();
        MPoint {
            x: self.ftom_px(step_x),
            y: self.ftom_px(step_y),
        }
    }

    // -----------------------------------------------------------------------
    // Input (`AM_Responder`)
    // -----------------------------------------------------------------------

    /// Active-automap portion of Vanilla `AM_Responder` (keydown).
    fn handle_active_keydown(
        &mut self,
        byte: u8,
        body: &PlayerBody,
        deathmatch: bool,
        cheats_allowed: bool,
    ) -> bool {
        let mut rc = true;
        let pan = self.pan_map_delta();
        match byte {
            KEY_RIGHTARROW => {
                self.held_right = true;
                if !self.followplayer {
                    self.m_paninc.x = pan.x;
                } else {
                    rc = false;
                }
            }
            KEY_LEFTARROW => {
                self.held_left = true;
                if !self.followplayer {
                    self.m_paninc.x = -pan.x;
                } else {
                    rc = false;
                }
            }
            KEY_UPARROW => {
                self.held_up = true;
                if !self.followplayer {
                    self.m_paninc.y = pan.y;
                } else {
                    rc = false;
                }
            }
            KEY_DOWNARROW => {
                self.held_down = true;
                if !self.followplayer {
                    self.m_paninc.y = -pan.y;
                } else {
                    rc = false;
                }
            }
            b'-' => {
                self.held_zoom_out = true;
                self.mtof_zoommul = M_ZOOMOUT;
                self.ftom_zoommul = M_ZOOMIN;
            }
            b'=' => {
                self.held_zoom_in = true;
                self.mtof_zoommul = M_ZOOMIN;
                self.ftom_zoommul = M_ZOOMOUT;
            }
            KEY_TAB => {
                self.bigstate = false;
                self.stop();
            }
            b'0' => {
                self.bigstate = !self.bigstate;
                if self.bigstate {
                    self.save_scale_and_loc();
                    self.min_out_window_scale();
                } else {
                    self.restore_scale_and_loc(body);
                }
            }
            b'f' => {
                self.followplayer = !self.followplayer;
                self.f_oldloc_x = Fixed(MAXINT);
                let key = if self.followplayer {
                    "AMSTR_FOLLOWON"
                } else {
                    "AMSTR_FOLLOWOFF"
                };
                self.pending_message = Some(self.deh.string_text(key));
            }
            b'g' => {
                self.grid = !self.grid;
                let key = if self.grid {
                    "AMSTR_GRIDON"
                } else {
                    "AMSTR_GRIDOFF"
                };
                self.pending_message = Some(self.deh.string_text(key));
            }
            b'm' => {
                let num = self.markpointnum;
                let msg = format!("{} {}", self.deh.string_text("AMSTR_MARKEDSPOT"), num);
                self.pending_message = Some(msg);
                self.add_mark();
            }
            b'c' => {
                self.clear_marks();
                self.pending_message = Some(self.deh.string_text("AMSTR_MARKSCLEARED"));
            }
            _ => {
                rc = false;
            }
        }

        if cheats_allowed && !deathmatch && self.cheat_amap.check_cheat(byte) {
            rc = false;
            self.cheating = (self.cheating + 1) % 3;
        }

        rc
    }

    /// Vanilla `AM_Responder` for a key-down event.
    ///
    /// Returns `true` if the automap consumed the key (preventing game/menu handling).
    #[allow(clippy::too_many_arguments)]
    pub fn handle_keydown(
        &mut self,
        key: Key,
        episode: u8,
        map: u8,
        level: &Level,
        body: &PlayerBody,
        deathmatch: bool,
        cheats_allowed: bool,
        fb_width: usize,
        fb_height: usize,
        widescreen: bool,
    ) -> bool {
        let Some(byte) = key_to_doom_byte(key) else {
            return false;
        };

        if !self.active {
            if byte == KEY_TAB {
                self.start(
                    episode,
                    map,
                    level,
                    body,
                    fb_width,
                    fb_height,
                    widescreen,
                );
                true
            } else {
                false
            }
        } else {
            self.handle_active_keydown(byte, body, deathmatch, cheats_allowed)
        }
    }

    /// Emulate Vanilla key-up handling for pan and zoom using the platform's live key state.
    pub fn update_key_state(
        &mut self,
        right: bool,
        left: bool,
        up: bool,
        down: bool,
        zoom_in: bool,
        zoom_out: bool,
    ) {
        if self.held_right && !right && !self.followplayer {
            self.m_paninc.x = Fixed::ZERO;
        }
        if self.held_left && !left && !self.followplayer {
            self.m_paninc.x = Fixed::ZERO;
        }
        if self.held_up && !up && !self.followplayer {
            self.m_paninc.y = Fixed::ZERO;
        }
        if self.held_down && !down && !self.followplayer {
            self.m_paninc.y = Fixed::ZERO;
        }
        if (self.held_zoom_in && !zoom_in) || (self.held_zoom_out && !zoom_out) {
            self.mtof_zoommul = Fixed::ONE;
            self.ftom_zoommul = Fixed::ONE;
        }
        self.held_right = right;
        self.held_left = left;
        self.held_up = up;
        self.held_down = down;
        self.held_zoom_in = zoom_in;
        self.held_zoom_out = zoom_out;
    }

    /// Vanilla `AM_Ticker`.
    pub fn tick(&mut self, body: &PlayerBody) {
        if !self.active {
            return;
        }

        self.amclock = self.amclock.wrapping_add(1);

        if self.followplayer {
            self.do_follow_player(body);
        }

        if self.ftom_zoommul != Fixed::ONE {
            self.change_window_scale();
        }

        if self.m_paninc.x.0 != 0 || self.m_paninc.y.0 != 0 {
            self.change_window_loc();
        }
    }

    // -----------------------------------------------------------------------
    // Vector clipping and drawing (`am_map.c:846-1064`)
    // -----------------------------------------------------------------------

    fn outcode(&self, x: i32, y: i32) -> i32 {
        const LEFT: i32 = 1;
        const RIGHT: i32 = 2;
        const BOTTOM: i32 = 4;
        const TOP: i32 = 8;
        let mut oc = 0;
        if y < 0 {
            oc |= TOP;
        } else if y >= self.f_h {
            oc |= BOTTOM;
        }
        if x < 0 {
            oc |= LEFT;
        } else if x >= self.f_w {
            oc |= RIGHT;
        }
        oc
    }

    /// Vanilla `AM_clipMline`: Cohen-Sutherland clipping in map then frame-buffer space.
    fn clip_mline(&self, ml: &MLine) -> Option<FLine> {
        const LEFT: i32 = 1;
        const RIGHT: i32 = 2;
        const BOTTOM: i32 = 4;
        const TOP: i32 = 8;

        let mut outcode1 = 0;
        let mut outcode2 = 0;

        if ml.a.y > self.m_y2 {
            outcode1 = TOP;
        } else if ml.a.y < self.m_y {
            outcode1 = BOTTOM;
        }
        if ml.b.y > self.m_y2 {
            outcode2 = TOP;
        } else if ml.b.y < self.m_y {
            outcode2 = BOTTOM;
        }
        if (outcode1 & outcode2) != 0 {
            return None;
        }

        if ml.a.x < self.m_x {
            outcode1 |= LEFT;
        } else if ml.a.x > self.m_x2 {
            outcode1 |= RIGHT;
        }
        if ml.b.x < self.m_x {
            outcode2 |= LEFT;
        } else if ml.b.x > self.m_x2 {
            outcode2 |= RIGHT;
        }
        if (outcode1 & outcode2) != 0 {
            return None;
        }

        let mut fl = FLine {
            a: FPoint {
                x: self.cxmtof(ml.a.x),
                y: self.cymtof(ml.a.y),
            },
            b: FPoint {
                x: self.cxmtof(ml.b.x),
                y: self.cymtof(ml.b.y),
            },
        };

        outcode1 = self.outcode(fl.a.x, fl.a.y);
        outcode2 = self.outcode(fl.b.x, fl.b.y);
        if (outcode1 & outcode2) != 0 {
            return None;
        }

        while (outcode1 | outcode2) != 0 {
            let outside = if outcode1 != 0 { outcode1 } else { outcode2 };
            let tmp;

            if (outside & TOP) != 0 {
                let dy = fl.a.y.wrapping_sub(fl.b.y);
                let dx = fl.b.x.wrapping_sub(fl.a.x);
                if dy == 0 {
                    return None;
                }
                tmp = FPoint {
                    x: fl.a.x.wrapping_add(dx.wrapping_mul(fl.a.y) / dy),
                    y: 0,
                };
            } else if (outside & BOTTOM) != 0 {
                let dy = fl.a.y.wrapping_sub(fl.b.y);
                let dx = fl.b.x.wrapping_sub(fl.a.x);
                if dy == 0 {
                    return None;
                }
                tmp = FPoint {
                    x: fl.a.x
                        .wrapping_add(dx.wrapping_mul(fl.a.y.wrapping_sub(self.f_h)) / dy),
                    y: self.f_h - 1,
                };
            } else if (outside & RIGHT) != 0 {
                let dy = fl.b.y.wrapping_sub(fl.a.y);
                let dx = fl.b.x.wrapping_sub(fl.a.x);
                if dx == 0 {
                    return None;
                }
                tmp = FPoint {
                    y: fl.a.y
                        .wrapping_add(dy.wrapping_mul(self.f_w.wrapping_sub(1).wrapping_sub(fl.a.x)) / dx),
                    x: self.f_w - 1,
                };
            } else if (outside & LEFT) != 0 {
                let dy = fl.b.y.wrapping_sub(fl.a.y);
                let dx = fl.b.x.wrapping_sub(fl.a.x);
                if dx == 0 {
                    return None;
                }
                tmp = FPoint {
                    y: fl.a.y.wrapping_add(dy.wrapping_mul(-fl.a.x) / dx),
                    x: 0,
                };
            } else {
                return None;
            }

            if outside == outcode1 {
                fl.a = tmp;
                outcode1 = self.outcode(fl.a.x, fl.a.y);
            } else {
                fl.b = tmp;
                outcode2 = self.outcode(fl.b.x, fl.b.y);
            }

            if (outcode1 & outcode2) != 0 {
                return None;
            }
        }

        Some(fl)
    }

    /// Refresh pre-resolved automap colors only when the gamma-baked base
    /// palette changed.
    fn sync_palette(&mut self, pal_u32: &[u32; 256]) -> bool {
        if self.palette == *pal_u32 {
            return false;
        }
        self.palette = *pal_u32;
        self.colors = AutomapColors::from_palette(pal_u32);
        true
    }

    /// Resolve a dynamic `base + lightlev` palette index against the active
    /// base palette.
    #[inline]
    fn light_color(&self, index: i32) -> u32 {
        self.palette[(index as u8) as usize]
    }

    /// Use the pre-resolved constant for the normal `lightlev == 0` case and
    /// fall back to the palette lookup only when the light level shifts.
    #[inline]
    fn shaded_color(&self, base: i32, resolved: u32) -> u32 {
        if self.lightlev == 0 {
            resolved
        } else {
            self.light_color(base + self.lightlev)
        }
    }

    #[inline]
    fn put_fb(fb: &mut Framebuffer, f_x: i32, f_y: i32, x: i32, y: i32, color: u32) {
        let sx = f_x + x;
        let sy = f_y + y;
        if sx >= 0
            && sy >= 0
            && (sx as usize) < fb.width
            && (sy as usize) < fb.height
        {
            fb.pixels[(sy as usize) * fb.width + (sx as usize)] = color;
        }
    }

    /// Vanilla `AM_drawFline`: classic Bresenham.
    fn draw_fline(&self, fb: &mut Framebuffer, fl: &FLine, color: u32) {
        if fl.a.x < 0
            || fl.a.x >= self.f_w
            || fl.a.y < 0
            || fl.a.y >= self.f_h
            || fl.b.x < 0
            || fl.b.x >= self.f_w
            || fl.b.y < 0
            || fl.b.y >= self.f_h
        {
            return;
        }

        let dx = fl.b.x - fl.a.x;
        let ax = 2 * dx.abs();
        let sx = if dx < 0 { -1 } else { 1 };

        let dy = fl.b.y - fl.a.y;
        let ay = 2 * dy.abs();
        let sy = if dy < 0 { -1 } else { 1 };

        let mut x = fl.a.x;
        let mut y = fl.a.y;

        if ax > ay {
            let mut d = ay - ax / 2;
            loop {
                Self::put_fb(fb, self.f_x, self.f_y, x, y, color);
                if x == fl.b.x {
                    return;
                }
                if d >= 0 {
                    y += sy;
                    d -= ax;
                }
                x += sx;
                d += ay;
            }
        } else {
            let mut d = ax - ay / 2;
            loop {
                Self::put_fb(fb, self.f_x, self.f_y, x, y, color);
                if y == fl.b.y {
                    return;
                }
                if d >= 0 {
                    x += sx;
                    d -= ay;
                }
                y += sy;
                d += ax;
            }
        }
    }

    fn draw_mline(&self, fb: &mut Framebuffer, ml: &MLine, color: u32) {
        if let Some(fl) = self.clip_mline(ml) {
            self.draw_fline(fb, &fl, color);
        }
    }

    fn clear_fb(&self, fb: &mut Framebuffer, color: u32) {
        let x0 = self.f_x.max(0) as usize;
        let y0 = self.f_y.max(0) as usize;
        let x1 = ((self.f_x + self.f_w).max(0) as usize).min(fb.width);
        let y1 = ((self.f_y + self.f_h).max(0) as usize).min(fb.height);
        if x1 <= x0 {
            return;
        }
        for y in y0..y1 {
            let row = y * fb.width;
            fb.pixels[row + x0..row + x1].fill(color);
        }
    }

    fn draw_grid(&self, fb: &mut Framebuffer, level: &Level, color: u32) {
        let bmaporgx = world_to_map(level.blockmap.orgx);
        let bmaporgy = world_to_map(level.blockmap.orgy);

        // Vertical grid lines. Keep C's truncating signed `%` here: Vanilla
        // `AM_drawGrid` adds `BLOCK - negative_remainder`, which skips the
        // nearest grid line when the window starts before the blockmap origin.
        let mut start = self.m_x;
        let rel = start - bmaporgx;
        let rem = rel.0 % MAPBLOCKSIZE.0;
        if rem != 0 {
            start = start + MAPBLOCKSIZE - Fixed(rem);
        }
        let end = self.m_x + self.m_w;
        let mut ml = MLine {
            a: mp(0, 0),
            b: mp(0, 0),
        };
        ml.a.y = self.m_y;
        ml.b.y = self.m_y + self.m_h;
        let mut x = start;
        let mut guard = 0usize;
        while x < end && guard < 1_000_000 {
            ml.a.x = x;
            ml.b.x = x;
            self.draw_mline(fb, &ml, color);
            x = x + MAPBLOCKSIZE;
            guard += 1;
        }

        // Horizontal grid lines (same signed-remainder quirk as vertical).
        let mut start = self.m_y;
        let rel = start - bmaporgy;
        let rem = rel.0 % MAPBLOCKSIZE.0;
        if rem != 0 {
            start = start + MAPBLOCKSIZE - Fixed(rem);
        }
        let end = self.m_y + self.m_h;
        ml.a.x = self.m_x;
        ml.b.x = self.m_x + self.m_w;
        let mut y = start;
        let mut guard = 0usize;
        while y < end && guard < 1_000_000 {
            ml.a.y = y;
            ml.b.y = y;
            self.draw_mline(fb, &ml, color);
            y = y + MAPBLOCKSIZE;
            guard += 1;
        }
    }

    fn draw_walls(
        &self,
        fb: &mut Framebuffer,
        level: &Level,
        body: &PlayerBody,
        frame: Option<&RenderFrameState>,
        mapped: &[bool],
    ) {
        for (i, line) in level.lines.iter().enumerate() {
            let ml = MLine {
                a: MPoint {
                    x: world_to_map(line.v1.x),
                    y: world_to_map(line.v1.y),
                },
                b: MPoint {
                    x: world_to_map(line.v2.x),
                    y: world_to_map(line.v2.y),
                },
            };
            let seen = mapped.get(i).copied().unwrap_or(false)
                || (line.flags & ML_MAPPED) != 0;

            if self.cheating != 0 || seen {
                if (line.flags & ML_DONTDRAW) != 0 && self.cheating == 0 {
                    continue;
                }
                if line.back_sector.is_none() {
                    self.draw_mline(
                        fb,
                        &ml,
                        self.shaded_color(WALLCOLORS, self.colors.wall),
                    );
                } else if line.special == 39 {
                    // Teleporters.
                    self.draw_mline(fb, &ml, self.colors.teleporter);
                } else if (line.flags & ML_SECRET) != 0 {
                    // Secret door.
                    if self.cheating != 0 {
                        self.draw_mline(
                            fb,
                            &ml,
                            self.shaded_color(SECRETWALLCOLORS, self.colors.secret_wall),
                        );
                    } else {
                        self.draw_mline(
                            fb,
                            &ml,
                            self.shaded_color(WALLCOLORS, self.colors.wall),
                        );
                    }
                } else {
                    let (Some(front), Some(back)) = (line.front_sector, line.back_sector)
                    else {
                        self.draw_mline(
                            fb,
                            &ml,
                            self.shaded_color(WALLCOLORS, self.colors.wall),
                        );
                        continue;
                    };
                    let (Some(fs), Some(bs)) =
                        (level.sectors.get(front), level.sectors.get(back))
                    else {
                        self.draw_mline(
                            fb,
                            &ml,
                            self.shaded_color(WALLCOLORS, self.colors.wall),
                        );
                        continue;
                    };
                    let (front_floor, back_floor, front_ceil, back_ceil) = if let Some(f) = frame
                    {
                        (
                            f.sector_floor(front),
                            f.sector_floor(back),
                            f.sector_ceiling(front),
                            f.sector_ceiling(back),
                        )
                    } else {
                        (
                            fixed_to_f64_fs(fs.floor_height),
                            fixed_to_f64_fs(bs.floor_height),
                            fixed_to_f64_fs(fs.ceiling_height),
                            fixed_to_f64_fs(bs.ceiling_height),
                        )
                    };
                    if back_floor != front_floor {
                        self.draw_mline(
                            fb,
                            &ml,
                            self.shaded_color(FDWALLCOLORS, self.colors.fd_wall),
                        );
                    } else if back_ceil != front_ceil {
                        self.draw_mline(
                            fb,
                            &ml,
                            self.shaded_color(CDWALLCOLORS, self.colors.cd_wall),
                        );
                    } else if self.cheating != 0 {
                        self.draw_mline(
                            fb,
                            &ml,
                            self.shaded_color(TSWALLCOLORS, self.colors.ts_wall),
                        );
                    }
                }
            } else if body.allmap_tics != 0 {
                if (line.flags & ML_DONTDRAW) == 0 {
                    self.draw_mline(fb, &ml, self.colors.unseen);
                }
            }
        }
    }

    fn rotate(x: Fixed, y: Fixed, angle: u32) -> (Fixed, Fixed) {
        let cos = fine_cosine(angle);
        let sin = fine_sine(angle);
        let tmpx = x.mul(cos) - y.mul(sin);
        let newy = x.mul(sin) + y.mul(cos);
        (tmpx, newy)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_line_character(
        &self,
        fb: &mut Framebuffer,
        lineguy: &[MLine],
        scale: Fixed,
        angle: u32,
        color: u32,
        x: Fixed,
        y: Fixed,
    ) {
        for line in lineguy {
            let mut a = line.a;
            let mut b = line.b;

            if scale != Fixed::ZERO {
                a.x = scale.mul(a.x);
                a.y = scale.mul(a.y);
                b.x = scale.mul(b.x);
                b.y = scale.mul(b.y);
            }

            if angle != 0 {
                let (ax, ay) = Self::rotate(a.x, a.y, angle);
                a.x = ax;
                a.y = ay;
                let (bx, by) = Self::rotate(b.x, b.y, angle);
                b.x = bx;
                b.y = by;
            }

            a.x = a.x + x;
            a.y = a.y + y;
            b.x = b.x + x;
            b.y = b.y + y;

            self.draw_mline(fb, &MLine { a, b }, color);
        }
    }

    fn draw_players(
        &self,
        fb: &mut Framebuffer,
        level: &Level,
        body: &PlayerBody,
        frame: Option<&RenderFrameState>,
    ) {
        let (body_x, body_y, body_angle) = frame
            .map(|f| (f64_to_fixed(f.view_x), f64_to_fixed(f.view_y), f.body_angle))
            .unwrap_or((body.x, body.y, body.angle));
        let (body_x, body_y) = (world_to_map(body_x), world_to_map(body_y));
        if !level.netgame {
            let lineguy: &[MLine] = if self.cheating != 0 {
                &CHEAT_PLAYER_ARROW
            } else {
                &PLAYER_ARROW
            };
            self.draw_line_character(
                fb,
                lineguy,
                Fixed::ZERO,
                body_angle,
                self.colors.your,
                body_x,
                body_y,
            );
            return;
        }

        for i in 0..MAXPLAYERS {
            if !level.playeringame.get(i).copied().unwrap_or(false) {
                continue;
            }
            // Vanilla skips other players in deathmatch (unless singledemo).
            if level.deathmatch != 0 && i != body.player_index {
                continue;
            }
            let p = pbody(level, body, i);
            let color = if p.invisibility_tics != 0 {
                self.colors.invisible_player
            } else {
                self.colors.player[i.min(MAXPLAYERS - 1)]
            };
            let (x, y, angle) = if i == body.player_index {
                (body_x, body_y, body_angle)
            } else {
                (world_to_map(p.x), world_to_map(p.y), p.angle)
            };
            self.draw_line_character(
                fb,
                &PLAYER_ARROW,
                Fixed::ZERO,
                angle,
                color,
                x,
                y,
            );
        }
    }

    fn draw_things(&self, fb: &mut Framebuffer, level: &Level, frame: Option<&RenderFrameState>) {
        let color = self.shaded_color(THINGCOLORS, self.colors.thing);
        for sector in &level.sectors {
            let mut t = sector.thinglist;
            let mut guard = 0usize;
            while let Some(idx) = t {
                guard += 1;
                if guard > level.things.len() + 1 {
                    break;
                }
                let Some(mobj) = level.things.get(idx) else {
                    break;
                };
                let (tx, ty, angle) = frame
                    .and_then(|f| f.thing(idx))
                    .filter(|t| t.active)
                    .map(|t| (f64_to_fixed(t.x), f64_to_fixed(t.y), t.angle))
                    .unwrap_or((mobj.x, mobj.y, mobj.angle));
                self.draw_line_character(
                    fb,
                    &THIN_TRIANGLE,
                    Fixed(16 << MAPBITS),
                    angle,
                    color,
                    world_to_map(tx),
                    world_to_map(ty),
                );
                t = mobj.snext;
            }
        }
    }

    /// Draw a mark patch directly at native target coordinates, scaled from
    /// its source pixels to the fixed 4:3 virtual UI scale. Bypassing virtual
    /// 320x200 coordinate rounding keeps marks locked to their native map
    /// anchor while the camera moves; actual patch dimensions (3x5 in the
    /// IWADs) are preserved rather than stretched to Vanilla's 5x6 bounds.
    fn draw_mark_patch(
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        patch: &[u8],
        top_left_x: i32,
        top_left_y: i32,
        content_w: i64,
        content_h: i64,
    ) {
        if content_w <= 0 || content_h <= 0 || patch.len() < 8 {
            return;
        }
        let pw = i16::from_le_bytes([patch[0], patch[1]]) as i32;
        let ph = i16::from_le_bytes([patch[2], patch[3]]) as i32;
        if pw <= 0 || ph <= 0 {
            return;
        }
        let dest_w = ((pw as i64 * content_w) / VIRTUAL_WIDTH as i64).max(1) as i32;
        let dest_h = ((ph as i64 * content_h) / VIRTUAL_HEIGHT as i64).max(1) as i32;
        let mut pixels: Vec<Option<u8>> = vec![None; (pw as usize).saturating_mul(ph as usize)];
        for col in 0..pw {
            let ofs_pos = 8usize.saturating_add(col as usize * 4);
            if ofs_pos + 4 > patch.len() {
                break;
            }
            let mut pos = u32::from_le_bytes([
                patch[ofs_pos],
                patch[ofs_pos + 1],
                patch[ofs_pos + 2],
                patch[ofs_pos + 3],
            ]) as usize;
            let mut prev_top = -1i32;
            while pos < patch.len() {
                let topdelta = patch[pos];
                if topdelta == 0xff {
                    break;
                }
                if pos + 3 >= patch.len() {
                    break;
                }
                let raw_length = patch[pos + 1] as usize;
                let data_start = pos + 3;
                if data_start + raw_length + 1 > patch.len() {
                    break;
                }
                let abs_top = next_patch_post_top(&mut prev_top, topdelta);
                let length = clip_patch_post_length(ph, abs_top, raw_length);
                for row in 0..length {
                    let dst_y = abs_top as usize + row;
                    if dst_y < ph as usize {
                        pixels[dst_y * pw as usize + col as usize] =
                            Some(patch[data_start + row]);
                    }
                }
                pos = data_start + raw_length + 1;
            }
        }

        for dy in 0..dest_h {
            // Pixel-center nearest-neighbor sampling gives a stable bitmap
            // shape whose top-left edge moves one native pixel at a time.
            let src_y = (((2 * dy as i64 + 1) * ph as i64) / (2 * dest_h as i64))
                .clamp(0, ph as i64 - 1) as usize;
            let dst_y = top_left_y + dy;
            if dst_y < 0 || dst_y >= fb.height as i32 {
                continue;
            }
            let src_row = src_y * pw as usize;
            for dx in 0..dest_w {
                let src_x = (((2 * dx as i64 + 1) * pw as i64) / (2 * dest_w as i64))
                    .clamp(0, pw as i64 - 1) as usize;
                let dst_x = top_left_x + dx;
                if dst_x < 0 || dst_x >= fb.width as i32 {
                    continue;
                }
                if let Some(index) = pixels[src_row + src_x] {
                    fb.pixels[dst_y as usize * fb.width + dst_x as usize] =
                        pal_u32[index as usize];
                }
            }
        }
    }

    fn draw_marks(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256]) {
        // Vanilla mark patches are 5x6 virtual pixels (`am_map.c:1315-1316`).
        // Scale their fixed native size from the centered 4:3 UI canvas, but
        // anchor/draw them in native map-frame coordinates so they do not
        // quantize through the virtual 320x200 grid.
        let layout = fb.layout();
        let content_w = layout.content.width.max(1) as i64;
        let content_h = layout.content.height.max(1) as i64;
        let w = 5;
        let h = 6;
        let mark_w = ((w as i64 * content_w / VIRTUAL_WIDTH as i64) as i32).max(1);
        let mark_h = ((h as i64 * content_h / VIRTUAL_HEIGHT as i64) as i32).max(1);
        for i in 0..AM_NUMMARKPOINTS {
            if self.markpoints[i].x != Fixed(-1) {
                let fx = self.cxmtof(self.markpoints[i].x);
                let fy = self.cymtof(self.markpoints[i].y);
                if fx >= 0
                    && fx <= self.f_w - mark_w
                    && fy >= 0
                    && fy <= self.f_h - mark_h
                {
                    if let Some(patch) = &self.marknums[i] {
                        let left_offset = if patch.len() >= 8 {
                            i16::from_le_bytes([patch[4], patch[5]]) as i64
                        } else {
                            0
                        };
                        let top_offset = if patch.len() >= 8 {
                            i16::from_le_bytes([patch[6], patch[7]]) as i64
                        } else {
                            0
                        };
                        let sx = self.f_x + fx
                            - ((left_offset * content_w) / VIRTUAL_WIDTH as i64) as i32;
                        let sy = self.f_y + fy
                            - ((top_offset * content_h) / VIRTUAL_HEIGHT as i64) as i32;
                        Self::draw_mark_patch(fb, pal_u32, patch, sx, sy, content_w, content_h);
                    }
                }
            }
        }
    }

    fn draw_crosshair(&self, fb: &mut Framebuffer) {
        let idx = self.f_w * (self.f_h + 1) / 2;
        let x = idx % self.f_w;
        let y = idx / self.f_w;
        Self::put_fb(fb, self.f_x, self.f_y, x, y, self.colors.crosshair);
    }

    /// Vanilla `AM_Drawer` in native framebuffer coordinates.
    #[cfg(test)]
    pub fn draw(
        &mut self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        level: &Level,
        body: &PlayerBody,
        mapped_lines: &[bool],
    ) {
        self.draw_interpolated(fb, pal_u32, level, body, mapped_lines, None);
    }

    pub fn draw_interpolated(
        &mut self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        level: &Level,
        body: &PlayerBody,
        mapped_lines: &[bool],
        frame: Option<&RenderFrameState>,
    ) {
        if !self.active {
            return;
        }
        if self.set_window_size(fb.layout()) {
            self.level_init(level);
            self.init_variables(body);
        }

        // In follow mode, keep the map camera on the same interpolated view
        // position used for the player arrow/things. The 35 Hz tic update is
        // only a fallback; without this, the map steps at tic rate while
        // markers move at render rate and visibly shake relative to it.
        if self.followplayer {
            if let Some(frame) = frame {
                self.set_follow_target(
                    f64_to_fixed(frame.view_x),
                    f64_to_fixed(frame.view_y),
                );
            }
        }

        self.sync_palette(pal_u32);

        // Automap fills the full-width map band above the status bar. Clear
        // the whole target black so taller-than-4:3 letterbox rows and the
        // statusbar band (painted later) stay black.
        fb.clear(pal_u32, 0);
        self.clear_fb(fb, self.colors.background);
        if self.grid {
            self.draw_grid(fb, level, self.colors.grid);
        }
        self.draw_walls(fb, level, body, frame, mapped_lines);
        self.draw_players(fb, level, body, frame);
        if self.cheating == 2 {
            self.draw_things(fb, level, frame);
        }
        self.draw_crosshair(fb);
        self.draw_marks(fb, pal_u32);
    }
}

impl Default for Automap {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_body() -> PlayerBody {
        PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed::from_int(128),
            0,
        )
    }

    #[test]
    fn automap_colors_follow_gamma_palette() {
        let mut pal_a = [0u32; 256];
        let mut pal_b = [0u32; 256];
        for i in 0..256 {
            pal_a[i] = 0x0001_0000 | i as u32;
            pal_b[i] = 0x0002_0000 | (255 - i as u32);
        }

        let mut am = Automap::new();
        assert!(am.sync_palette(&pal_a));
        assert_eq!(am.colors.background, pal_a[BACKGROUND as u8 as usize]);
        assert_eq!(am.colors.wall, pal_a[WALLCOLORS as u8 as usize]);
        assert_eq!(am.light_color(THINGCOLORS + 3), pal_a[(THINGCOLORS + 3) as u8 as usize]);
        assert!(!am.sync_palette(&pal_a));

        assert!(am.sync_palette(&pal_b));
        assert_eq!(am.colors.background, pal_b[BACKGROUND as u8 as usize]);
        assert_eq!(am.colors.grid, pal_b[GRIDCOLORS as u8 as usize]);
        assert_eq!(am.light_color(WALLCOLORS + 5), pal_b[(WALLCOLORS + 5) as u8 as usize]);
    }

    #[test]
    fn iddt_cycles_cheating_states() {
        let body = test_body();
        let mut am = Automap::new();
        am.active = true;

        for expected in [1, 2, 0] {
            for byte in [b'i', b'd', b'd', b't'] {
                let _ = am.handle_active_keydown(byte, &body, false, true);
            }
            assert_eq!(am.cheating, expected);
        }
        // Cheat input disabled (e.g. menu/demo) does not advance iddt state.
        for byte in [b'i', b'd', b'd', b't'] {
            let _ = am.handle_active_keydown(byte, &body, false, false);
        }
        assert_eq!(am.cheating, 0);
    }

    #[test]
    fn active_keys_toggle_follow_grid_and_marks() {
        let body = test_body();
        let mut am = Automap::new();
        am.active = true;
        am.f_w = 320;
        am.f_h = 168;
        am.m_x = Fixed::from_int(-100);
        am.m_y = Fixed::from_int(-100);
        am.m_w = Fixed::from_int(200);
        am.m_h = Fixed::from_int(200);

        let _ = am.handle_active_keydown(b'f', &body, false, true);
        assert!(!am.followplayer);
        assert_eq!(am.take_message().as_deref(), Some("Follow Mode OFF"));

        let _ = am.handle_active_keydown(b'g', &body, false, true);
        assert!(am.grid);
        assert_eq!(am.take_message().as_deref(), Some("Grid ON"));

        let _ = am.handle_active_keydown(b'm', &body, false, true);
        assert_eq!(am.take_message().as_deref(), Some("Marked Spot 0"));
        assert_eq!(am.markpointnum, 1);
        assert_eq!(am.markpoints[0].x, Fixed::from_int(0));
        assert_eq!(am.markpoints[0].y, Fixed::from_int(0));

        let _ = am.handle_active_keydown(b'c', &body, false, true);
        assert_eq!(am.take_message().as_deref(), Some("All Marks Cleared"));
        assert_eq!(am.markpointnum, 0);
        assert_eq!(am.markpoints[0].x, Fixed(-1));
    }

    #[test]
    fn clip_and_draw_use_local_map_frame_with_content_offset_once() {
        let mut am = Automap::new();
        am.f_x = 240;
        am.f_y = 0;
        am.f_w = 1440;
        am.f_h = 907;
        am.m_x = Fixed::from_int(0);
        am.m_y = Fixed::from_int(0);
        am.m_w = Fixed::from_int(1440);
        am.m_h = Fixed::from_int(907);
        am.m_x2 = am.m_x + am.m_w;
        am.m_y2 = am.m_y + am.m_h;
        am.scale_mtof = Fixed::ONE;
        am.scale_ftom = Fixed::ONE;

        // A line crossing the whole map frame clips to local 0..f_w-1 and
        // draws at the centered content edges, not shifted by f_x again.
        let spanning = MLine {
            a: mp(-100 << FRACBITS, 500 << FRACBITS),
            b: mp(1540 << FRACBITS, 500 << FRACBITS),
        };
        let fl = am.clip_mline(&spanning).expect("spanning line should clip");
        assert_eq!(fl.a, FPoint { x: 0, y: 407 });
        assert_eq!(fl.b, FPoint { x: 1439, y: 407 });

        let mut fb = Framebuffer::new(1920, 1080);
        let miss = 0x0011_2233;
        fb.clear_u32(miss);
        let color = 0x00AA_BBCC;
        am.draw_fline(&mut fb, &fl, color);
        assert_eq!(fb.pixels[407 * 1920 + 240], color, "content left edge");
        assert_eq!(fb.pixels[407 * 1920 + 1679], color, "content right edge");
        assert_eq!(fb.pixels[407 * 1920 + 239], miss, "left bar untouched");
        assert_eq!(fb.pixels[407 * 1920 + 1680], miss, "right bar untouched");

        // The crosshair uses the local frame center and the same single offset.
        fb.clear_u32(miss);
        am.draw_crosshair(&mut fb);
        let idx = am.f_w * (am.f_h + 1) / 2;
        let cx = am.f_x as usize + (idx % am.f_w) as usize;
        let cy = am.f_y as usize + (idx / am.f_w) as usize;
        assert_eq!(fb.pixels[cy * 1920 + cx], am.colors.crosshair);

        // Vertical letterbox offset (5:4 target) is also applied exactly once.
        am.f_x = 0;
        am.f_y = 32;
        am.f_w = 1280;
        am.f_h = 806;
        am.m_x = Fixed::from_int(0);
        am.m_y = Fixed::from_int(0);
        am.m_w = Fixed::from_int(1280);
        am.m_h = Fixed::from_int(806);
        am.m_x2 = am.m_x + am.m_w;
        am.m_y2 = am.m_y + am.m_h;
        let letterboxed = MLine {
            a: mp(-100 << FRACBITS, 406 << FRACBITS),
            b: mp(1380 << FRACBITS, 406 << FRACBITS),
        };
        let fl = am
            .clip_mline(&letterboxed)
            .expect("letterboxed line should clip");
        assert_eq!(fl.a, FPoint { x: 0, y: 400 });
        assert_eq!(fl.b, FPoint { x: 1279, y: 400 });
        let mut fb = Framebuffer::new(1280, 1024);
        fb.clear_u32(miss);
        am.draw_fline(&mut fb, &fl, color);
        assert_eq!(fb.pixels[(32 + 400) * 1280], color, "content top-offset row");
        assert_eq!(fb.pixels[400 * 1280], miss, "letterbox row untouched");
    }

    #[test]
    fn marks_anchor_in_map_frame_with_content_offset() {
        let level = test_level();
        let body = test_body();
        let mut pal = [0u32; 256];
        let marker = 0x00FF_00FF;
        pal[200] = marker;
        let sentinel = 0x0011_2233;
        let mapped = vec![true; level.lines.len()];
        let fb_w = 1920usize;
        let fb_h = 1080usize;
        let layout = FrameLayout::new(fb_w, fb_h);

        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(sentinel);
        let mut am = Automap::new();
        // Real AMMNUM patches are 3x5 in the IWADs while Vanilla bounds-checks
        // against a hardcoded 5x6; preserve the actual patch draw size.
        am.marknums[0] = Some(crate::render::test_solid_patch(3, 5, 0, 0, 200));
        am.start(1, 1, &level, &body, fb_w, fb_h, true);
        am.markpoints[0] = mp(0, 0);
        am.markpointnum = 1;
        am.draw(&mut fb, &pal, &level, &body, &mapped);

        let mut min_x = usize::MAX;
        let mut max_x = 0usize;
        let mut min_y = usize::MAX;
        let mut max_y = 0usize;
        for y in 0..fb_h {
            for x in 0..fb_w {
                if fb.pixels[y * fb_w + x] == marker {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(min_x != usize::MAX, "mark should be drawn");
        // The marker anchors at the full-width map-frame center (once), not
        // shifted by an extra content.x offset.
        let center_x = layout.content.x + layout.content.width / 2;
        assert!(
            min_x >= center_x - 8 && max_x <= center_x + 40,
            "mark x range {min_x}..={max_x} around map center {center_x}"
        );
        assert!(min_y > 0 && max_y < layout.statusbar_top());
        // Native-sized 3x5 virtual patch at the 1440x1080 content scale.
        let expected_w = (3 * layout.content.width / VIRTUAL_WIDTH) as usize;
        let expected_h = (5 * layout.content.height / VIRTUAL_HEIGHT) as usize;
        assert_eq!(max_x - min_x + 1, expected_w);
        assert_eq!(max_y - min_y + 1, expected_h);
    }

    #[test]
    fn clip_rejects_far_line_and_accepts_inside_line() {
        let mut am = Automap::new();
        am.f_w = 320;
        am.f_h = 168;
        am.m_x = Fixed::from_int(0);
        am.m_y = Fixed::from_int(0);
        am.m_w = Fixed::from_int(320);
        am.m_h = Fixed::from_int(168);
        am.m_x2 = am.m_x + am.m_w;
        am.m_y2 = am.m_y + am.m_h;
        am.scale_mtof = Fixed::ONE;
        am.scale_ftom = Fixed::ONE;

        let inside = MLine {
            a: mp(10 << FRACBITS, 10 << FRACBITS),
            b: mp(100 << FRACBITS, 100 << FRACBITS),
        };
        assert!(am.clip_mline(&inside).is_some());

        let far = MLine {
            a: mp(1000 << FRACBITS, 10 << FRACBITS),
            b: mp(2000 << FRACBITS, 10 << FRACBITS),
        };
        assert!(am.clip_mline(&far).is_none());
    }

    #[test]
    fn set_window_size_tracks_full_width_map_and_status_bar() {
        let mut am = Automap::new();
        assert!(am.set_window_size(FrameLayout::new(1440, 1080)));
        assert_eq!((am.f_x, am.f_y), (0, 0));
        assert_eq!(am.f_w, 1440);
        assert_eq!(am.f_h, 907);
        assert_eq!(
            am.f_h,
            FrameLayout::new(1440, 1080).automap_rect().height as i32
        );
        // Same dimensions keep the current pan/zoom window untouched.
        am.m_x = Fixed::from_int(123);
        assert!(!am.set_window_size(FrameLayout::new(1440, 1080)));
        assert_eq!(am.m_x, Fixed::from_int(123));

        // 16:9: map fills the full 1920px target width above the status bar.
        assert!(am.set_window_size(FrameLayout::new(1920, 1080)));
        assert_eq!((am.f_x, am.f_y, am.f_w, am.f_h), (0, 0, 1920, 907));

        // 5:4: full width inside the vertically letterboxed content band.
        assert!(am.set_window_size(FrameLayout::new(1280, 1024)));
        assert_eq!((am.f_x, am.f_y, am.f_w, am.f_h), (0, 32, 1280, 806));

        assert!(am.set_window_size(FrameLayout::new(640, 480)));
        assert_eq!((am.f_w, am.f_h), (640, 403));
        // Degenerate size still yields a valid non-empty window.
        assert!(am.set_window_size(FrameLayout::new(0, 0)));
        assert_eq!((am.f_w, am.f_h), (1, 1));
    }

    fn test_level() -> Level {
        test_level_bounds(-128, -128, 128, 128)
    }

    fn test_level_bounds(min_x: i32, min_y: i32, max_x: i32, max_y: i32) -> Level {
        use doom_wad::map::{MapLinedef, MapLumps, MapSector, MapSidedef, MapVertex, NO_INDEX};

        let side = MapSidedef {
            texture_offset: 0,
            row_offset: 0,
            top_texture: [0; 8],
            bottom_texture: [0; 8],
            mid_texture: [0; 8],
            sector: 0,
        };
        let line = |v1, v2| MapLinedef {
            v1,
            v2,
            flags: 0,
            special: 0,
            tag: 0,
            sidenum: [0, NO_INDEX],
        };
        // Minimal valid 3x3 blockmap header: org (0,0), width 1, height 1.
        let mut blockmap = vec![0u8; 8];
        blockmap[4..6].copy_from_slice(&1i16.to_le_bytes());
        blockmap[6..8].copy_from_slice(&1i16.to_le_bytes());
        let vertexes = vec![
            MapVertex::from_map_units(min_x, min_y),
            MapVertex::from_map_units(max_x, min_y),
            MapVertex::from_map_units(max_x, max_y),
            MapVertex::from_map_units(min_x, max_y),
        ];
        let lumps = MapLumps {
            things: vec![],
            linedefs: vec![line(0, 1), line(1, 2), line(2, 3), line(3, 0)],
            sidedefs: vec![side],
            blockmap_vertexes: vertexes.clone(),
            vertexes,
            segs: vec![],
            subsectors: vec![],
            nodes: vec![],
            sectors: vec![MapSector {
                floor_height: 0,
                ceiling_height: 128,
                floor_pic: [0; 8],
                ceiling_pic: [0; 8],
                light_level: 255,
                special: 0,
                tag: 0,
            }],
            reject: vec![],
            blockmap,
        };
        Level::from_map_lumps(&lumps).expect("minimal test level")
    }

    #[test]
    fn automap_draw_fills_full_width_map_band_and_keeps_letterbox_bars() {
        let level = test_level();
        let body = test_body();
        let mut pal = [0u32; 256];
        for (i, slot) in pal.iter_mut().enumerate().skip(1) {
            *slot = 0x0001_0000 | ((i as u32) << 8) | (255 - i as u32);
        }
        let sentinel = 0x00CAFEB0;
        let mapped = vec![true; level.lines.len()];

        for (fb_w, fb_h) in [(1920usize, 1080usize), (1280, 1024)] {
            let layout = FrameLayout::new(fb_w, fb_h);
            let map_rect = layout.automap_rect();
            let mut fb = Framebuffer::new(fb_w, fb_h);
            fb.clear_u32(sentinel);
            let mut am = Automap::new();
            am.start(1, 1, &level, &body, fb_w, fb_h, true);
            am.grid = true;
            am.draw(&mut fb, &pal, &level, &body, &mapped);
            assert_eq!((am.f_x, am.f_y), (0, layout.content.y as i32));
            assert_eq!(am.f_w, fb_w as i32);
            assert_eq!(am.f_h, map_rect.height as i32);

            let mut map_drawn = false;
            let mut map_drawn_in_side_bars = false;
            for y in 0..fb_h {
                for x in 0..fb_w {
                    let px = fb.pixels[y * fb_w + x];
                    if y < layout.content.y || y >= layout.content.bottom() {
                        assert_eq!(px, pal[0], "{fb_w}x{fb_h} letterbox ({x},{y})");
                    } else if y >= layout.statusbar_top() {
                        // Statusbar band is left for `StatusBar::draw`.
                        assert_eq!(px, pal[0], "{fb_w}x{fb_h} statusbar ({x},{y})");
                    } else {
                        map_drawn |= px != pal[0];
                        let in_content_x =
                            x >= layout.content.x && x < layout.content.right();
                        if !in_content_x && px != pal[0] {
                            map_drawn_in_side_bars = true;
                        }
                    }
                }
            }
            assert!(map_drawn, "{fb_w}x{fb_h} automap map band should draw");
            if fb_w > layout.content.width {
                assert!(
                    map_drawn_in_side_bars,
                    "{fb_w}x{fb_h} automap map must extend into widescreen side areas"
                );
            }
        }
    }

    #[test]
    fn follow_camera_tracks_interpolated_render_position() {
        let level = test_level();
        let body = test_body();
        let mut pal = [0u32; 256];
        for (i, slot) in pal.iter_mut().enumerate().skip(1) {
            *slot = 0x0001_0000 | ((i as u32) << 8) | (255 - i as u32);
        }
        let mapped = vec![true; level.lines.len()];
        let mut fb = Framebuffer::new(1920, 1080);
        let mut am = Automap::new();
        am.start(1, 1, &level, &body, 1920, 1080, true);

        let mut frame = RenderFrameState::default();
        frame.view_x = 64.0;
        frame.view_y = 0.0;
        am.draw_interpolated(&mut fb, &pal, &level, &body, &mapped, Some(&frame));
        let center = am.m_x + half(am.m_w);
        let expected_x = world_to_map(Fixed::from_int(64));
        assert!(
            (center - expected_x).0.abs() <= FRACUNIT,
            "follow camera must center on interpolated view x"
        );
        let first_m_x = am.m_x;

        frame.view_x = 96.0;
        am.draw_interpolated(&mut fb, &pal, &level, &body, &mapped, Some(&frame));
        assert!(am.m_x > first_m_x, "follow camera must move with frame view");

        // With follow mode off, render frames never move the panned camera.
        am.followplayer = false;
        let panned_x = am.m_x;
        frame.view_x = 200.0;
        am.draw_interpolated(&mut fb, &pal, &level, &body, &mapped, Some(&frame));
        assert_eq!(am.m_x, panned_x);
    }

    #[test]
    fn pan_speed_scales_evenly_from_320x200_baseline() {
        let mut am = Automap::new();
        for (w, h) in [(320i32, 168i32), (640, 403), (1440, 907), (1920, 907)] {
            am.f_w = w;
            am.f_h = h;
            let (sx, sy) = am.pan_step_px();
            let expected_x =
                Fixed((((F_PANINC as i64 * w as i64) << FRACBITS) / VIRTUAL_WIDTH as i64) as i32);
            let expected_y = Fixed(
                (((F_PANINC as i64 * h as i64) << FRACBITS) / VIRTUAL_VIEW_HEIGHT as i64) as i32,
            );
            assert_eq!(sx, expected_x, "x step at {w}x{h}");
            assert_eq!(sy, expected_y, "y step at {w}x{h}");

            // Screen-relative speed matches the 320x168 map band (320x200
            // virtual canvas minus the 32-row status bar) at every size.
            let fx = (sx.0 as f64 / FRACUNIT as f64) / w as f64;
            let fy = (sy.0 as f64 / FRACUNIT as f64) / h as f64;
            // Fixed-point division truncates to 1/65536 px; allow that one
            // quantization step when checking screen-relative equivalents.
            let tol = 1.0 / (FRACUNIT as f64 * h.min(w) as f64) + 1e-12;
            assert!((fx - 4.0 / 320.0).abs() < tol, "x fraction at {w}x{h}");
            assert!((fy - 4.0 / 168.0).abs() < tol, "y fraction at {w}x{h}");
        }

        // Base resolution reproduces vanilla F_PANINC = 4 (both axes) and
        // 1080p scales each axis to the same screen-relative speed.
        let body = test_body();
        am.active = true;
        am.followplayer = false;
        am.f_w = 320;
        am.f_h = 168;
        am.scale_mtof = Fixed::ONE;
        am.scale_ftom = Fixed::ONE;
        for (key, expected) in [
            (KEY_RIGHTARROW, mp(Fixed::from_int(4).0, 0)),
            (KEY_LEFTARROW, mp(-Fixed::from_int(4).0, 0)),
            (KEY_UPARROW, mp(0, Fixed::from_int(4).0)),
            (KEY_DOWNARROW, mp(0, -Fixed::from_int(4).0)),
        ] {
            am.m_paninc = mp(0, 0);
            let _ = am.handle_active_keydown(key, &body, false, true);
            assert_eq!(am.m_paninc, expected);
        }
        am.m_paninc = mp(0, 0);
        am.f_w = 1920;
        am.f_h = 907;
        let _ = am.handle_active_keydown(KEY_RIGHTARROW, &body, false, true);
        assert_eq!(am.m_paninc.x, Fixed::from_int(24));
        am.m_paninc = mp(0, 0);
        let _ = am.handle_active_keydown(KEY_UPARROW, &body, false, true);
        // 4 * 907 / 168 = 21.595238... px, kept fractional.
        assert_eq!(
            am.m_paninc.y,
            Fixed((((4i64 * 907) << FRACBITS) / 168) as i32)
        );

        // Follow mode consumes arrows without setting a pan increment.
        am.m_paninc = mp(0, 0);
        am.followplayer = true;
        let _ = am.handle_active_keydown(KEY_LEFTARROW, &body, false, true);
        assert_eq!(am.m_paninc, mp(0, 0));
    }

    #[test]
    fn large_map_wide_frame_automap_window_stays_in_range() {
        // Eviternity-sized bounds that previously overflowed the 16.16
        // map-space window at a 1920x907 map frame.
        let level = test_level_bounds(-14000, -13000, 14000, 15000);
        let body = test_body();
        let mut pal = [0u32; 256];
        for (i, slot) in pal.iter_mut().enumerate().skip(1) {
            *slot = 0x0001_0000 | ((i as u32) << 8) | (255 - i as u32);
        }
        let mapped = vec![true; level.lines.len()];

        for (fb_w, fb_h) in [(1920usize, 1080usize), (320, 200)] {
            let mut fb = Framebuffer::new(fb_w, fb_h);
            let mut am = Automap::new();
            am.start(1, 1, &level, &body, fb_w, fb_h, true);
            assert!(am.m_w.0 > 0, "{fb_w}x{fb_h} m_w overflow: {}", am.m_w.0);
            assert!(am.m_h.0 > 0, "{fb_w}x{fb_h} m_h overflow: {}", am.m_h.0);
            assert!(am.m_x2 > am.m_x);
            assert!(am.m_y2 > am.m_y);
            assert!(am.scale_mtof.0 > 0 && am.scale_ftom.0 > 0);

            am.grid = true;
            am.draw(&mut fb, &pal, &level, &body, &mapped);

            // At the fully zoomed-out scale both map extents must fit inside
            // the map frame without wrapping.
            am.scale_mtof = am.min_scale_mtof;
            am.scale_ftom = Fixed::ONE.div(am.scale_mtof);
            am.m_x = am.min_x;
            am.m_y = am.min_y;
            am.m_w = am.max_w;
            am.m_h = am.max_h;
            am.m_x2 = am.max_x;
            am.m_y2 = am.max_y;
            let left = am.cxmtof(am.min_x);
            let right = am.cxmtof(am.max_x);
            let top = am.cymtof(am.max_y);
            let bottom = am.cymtof(am.min_y);
            assert_eq!(left, 0, "{fb_w}x{fb_h} left");
            assert!(right > 0 && right <= am.f_w, "{fb_w}x{fb_h} right={right}");
            assert!(top >= 0 && top < am.f_h, "{fb_w}x{fb_h} top={top}");
            assert_eq!(bottom, am.f_h, "{fb_w}x{fb_h} bottom");
        }
    }

    #[test]
    fn map_scale_bounds_follow_native_window_dimensions() {
        for (f_w, f_h) in [(320i32, 168i32), (640, 403), (1440, 907)] {
            let max_w = Fixed::from_int(100);
            let max_h = Fixed::from_int(80);
            let (min_scale, max_scale) = Automap::map_scale_bounds(f_w, f_h, max_w, max_h);
            let a = Fixed(f_w.wrapping_shl(FRACBITS as u32)).div(max_w);
            let b = Fixed(f_h.wrapping_shl(FRACBITS as u32)).div(max_h);
            let expected_min = if a < b { a } else { b };
            assert_eq!(min_scale, expected_min);
            assert_eq!(
                max_scale,
                Fixed(f_h.wrapping_shl(FRACBITS as u32)).div(Fixed(2 * PLAYERRADIUS))
            );
            assert!(min_scale.0 > 0 && max_scale >= min_scale);
        }
    }
}
