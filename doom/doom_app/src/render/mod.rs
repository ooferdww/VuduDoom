pub mod am_map;
pub mod brightmaps;
pub mod dynamic_res;
pub mod finale;
pub mod hud;
pub mod interp;
pub mod intermission;
pub mod menu;
pub mod simd;
pub mod statusbar;
pub mod textures;
pub mod viewport;
pub mod wipe;

use std::sync::OnceLock;

use doom_sim::intermission::GameMode;
use doom_wad::stack::WadStack;

use crate::config::LightingMode;
use textures::{clip_patch_post_length, next_patch_post_top};

/// Virtual 2D layout canvas (`320x200`) used by menus, HUD, intermission and finale.
/// The runtime framebuffer is the full presentation target (`W x H`, including
/// widescreen); these helpers map the virtual canvas onto the centered exact
/// 4:3 `FrameLayout::content` rectangle with nearest-neighbor scaling.
pub const VIRTUAL_WIDTH: usize = 320;
pub const VIRTUAL_HEIGHT: usize = 200;
pub const SBAR_HEIGHT: usize = 32;
pub const VIRTUAL_VIEW_HEIGHT: usize = VIRTUAL_HEIGHT - SBAR_HEIGHT; // 168

/// Smallest exact 4:3 content rectangle derived from the virtual canvas width.
pub const MIN_4X3_WIDTH: usize = VIRTUAL_WIDTH;
pub const MIN_4X3_HEIGHT: usize = VIRTUAL_WIDTH * 3 / 4;

/// Opaque black used for widescreen side bars / letterbox bars.
pub const BLACK_PIXEL: u32 = 0;

/// Per-game backdrop flat shared by `ViewBorder` and the statusbar wings:
/// `GRNROCK` for Commercial (`doom2.wad`/TNT/Plutonia) and `FLOOR7_2` for
/// Doom 1 / Ultimate Doom.
pub fn backdrop_flat_name(mode: GameMode) -> &'static str {
    match mode {
        GameMode::Commercial => "GRNROCK",
        GameMode::Doom1 => "FLOOR7_2",
    }
}

/// Load the shared 4:3 backdrop flat from the active WAD stack. Returns `None`
/// when missing/short so callers can fall back to opaque black.
pub fn load_backdrop_flat(stack: &WadStack, mode: GameMode) -> Option<[u8; 4096]> {
    stack.lump_data_by_name(backdrop_flat_name(mode)).and_then(|d| {
        if d.len() >= 4096 {
            let mut arr = [0u8; 4096];
            arr.copy_from_slice(&d[..4096]);
            Some(arr)
        } else {
            None
        }
    })
}

/// Rectangle in native framebuffer pixels. Used both for the centered 4:3
/// content canvas and for the full-width 3D gameplay stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentRect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl ContentRect {
    pub fn right(&self) -> usize {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(&self) -> usize {
        self.y.saturating_add(self.height)
    }
}

/// Full-target framebuffer layout: the target `W x H` plus the centered exact
/// 4:3 rectangle used by the virtual 320x200 UI and non-gameplay screens.
/// `widescreen` selects the gameplay stage policy: when ON and the target is
/// wider than 4:3, 3D/automap extend across the full target width (Hor+);
/// otherwise they stay inside the 4:3-safe content rectangle with black bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLayout {
    pub target_width: usize,
    pub target_height: usize,
    pub content: ContentRect,
    pub widescreen: bool,
}

impl FrameLayout {
    /// Derive the layout for a presentation target (`W x H`) with the default
    /// Widescreen ON policy. The target framebuffer is kept 1:1 with the
    /// window/monitor target; the 4:3 content rectangle is centered inside it
    /// (pillarbox or letterbox depending on the target shape).
    pub fn new(target_width: usize, target_height: usize) -> Self {
        Self::with_widescreen(target_width, target_height, true)
    }

    /// Derive the layout for a presentation target and explicit widescreen
    /// policy.
    pub fn with_widescreen(target_width: usize, target_height: usize, widescreen: bool) -> Self {
        let (cw, ch) = fit_4x3_framebuffer(target_width, target_height);
        let cx = target_width.saturating_sub(cw) / 2;
        let cy = target_height.saturating_sub(ch) / 2;
        Self {
            target_width,
            target_height,
            content: ContentRect {
                x: cx,
                y: cy,
                width: cw,
                height: ch,
            },
            widescreen,
        }
    }

    /// `true` when Widescreen is enabled and the target is wider than 4:3:
    /// the gameplay stage/automap use the full target width (Hor+) and the
    /// statusbar wings fill the centered content's extra side columns.
    #[inline]
    pub fn hor_plus(&self) -> bool {
        self.widescreen
            && (self.target_width as u64) * 3 > (self.target_height as u64) * 4
    }

    /// `true` when the centered 4:3 content covers the entire target (4:3
    /// targets, where no pillarbox/letterbox clearing is needed).
    #[inline]
    pub fn content_is_full_target(&self) -> bool {
        self.content.x == 0
            && self.content.y == 0
            && self.content.width == self.target_width
            && self.content.height == self.target_height
    }

    /// First native row of the 4:3 status-bar band (`virtual y = 168`).
    #[inline]
    pub fn statusbar_top(&self) -> usize {
        self.content.y
            + virtual_to_native_boundary(
                VIRTUAL_VIEW_HEIGHT as i32,
                self.content.height,
                VIRTUAL_HEIGHT,
            )
    }

    /// Native row just past the status-bar band (bottom of the 4:3 content).
    #[inline]
    #[allow(dead_code)] // Used by focused layout tests and upcoming statusbar compositor.
    pub fn statusbar_bottom(&self) -> usize {
        self.content.bottom()
    }

    /// Native 3D gameplay stage for `screenblocks`:
    /// - full target width when `hor_plus()` (Widescreen ON on a wider-than-4:3
    ///   target);
    /// - otherwise the centered 4:3-safe `content` width (pillarbox/letterbox);
    /// - vertically above the status bar band for screenblocks 3..=10;
    /// - the full 4:3 content height for screenblocks 11 (no status bar).
    /// On taller-than-4:3 targets the stage stays centered inside `content`
    /// vertically, leaving black letterbox bars above/below.
    pub fn gameplay_stage(&self, screenblocks: u8) -> ContentRect {
        let blocks = screenblocks.clamp(3, 11);
        let height = if blocks == 11 {
            self.content.height
        } else {
            self.statusbar_top().saturating_sub(self.content.y)
        };
        if self.hor_plus() {
            ContentRect {
                x: 0,
                y: self.content.y,
                width: self.target_width,
                height,
            }
        } else {
            ContentRect {
                x: self.content.x,
                y: self.content.y,
                width: self.content.width,
                height,
            }
        }
    }

    /// Automap viewport above the status-bar band. Follows the same policy as
    /// `gameplay_stage`: full target width on Hor+ widescreen, otherwise the
    /// 4:3-safe content rectangle (with bars outside `content` left black).
    #[inline]
    pub fn automap_rect(&self) -> ContentRect {
        let y = self.content.y.min(self.target_height);
        let available_h = self.target_height.saturating_sub(y);
        let height = self
            .statusbar_top()
            .saturating_sub(y)
            .min(available_h);
        if self.hor_plus() {
            ContentRect {
                x: 0,
                y,
                width: self.target_width,
                height,
            }
        } else {
            ContentRect {
                x: self.content.x,
                y,
                width: self.content.width,
                height,
            }
        }
    }

    /// Map a virtual `320x200` x coordinate to a native target pixel boundary
    /// anchored at the centered 4:3 content rectangle.
    #[inline]
    #[allow(dead_code)] // Shared by layout tests and 2D/automap callers.
    pub fn virtual_x_to_target(&self, virtual_x: i32) -> usize {
        self.content.x
            + virtual_to_native_boundary(virtual_x, self.content.width, VIRTUAL_WIDTH)
    }

    /// Map a virtual `320x200` y coordinate to a native target pixel boundary
    /// anchored at the centered 4:3 content rectangle.
    #[inline]
    #[allow(dead_code)] // Shared by layout tests and 2D/automap callers.
    pub fn virtual_y_to_target(&self, virtual_y: i32) -> usize {
        self.content.y
            + virtual_to_native_boundary(virtual_y, self.content.height, VIRTUAL_HEIGHT)
    }
}

/// Largest exact 4:3 content rectangle (`width = height * 4 / 3`) that fits
/// within the available target area, with a 320x240 minimum fallback. Used as
/// the centered `FrameLayout::content` helper for 2D/non-gameplay UI layout,
/// not as the allocation size of the full-target framebuffer.
pub fn fit_4x3_framebuffer(avail_width: usize, avail_height: usize) -> (usize, usize) {
    let max_h = avail_height.min(avail_width.saturating_mul(3) / 4);
    // Keep exact 4:3 integer dimensions (height a multiple of 3, width of 4).
    let h = (max_h / 3) * 3;
    let w = (h / 3) * 4;
    if w < MIN_4X3_WIDTH || h < MIN_4X3_HEIGHT {
        (MIN_4X3_WIDTH, MIN_4X3_HEIGHT)
    } else {
        (w, h)
    }
}

/// Largest exact 16:9 presentation target fitting within the available client
/// area (the windowed target size, not a separate 4:3 render allocation).
pub fn fit_16x9_framebuffer(avail_width: usize, avail_height: usize) -> (usize, usize) {
    let max_h = avail_height.min(avail_width.saturating_mul(9) / 16);
    // Exact 16:9 integer dimensions (height a multiple of 9, width of 16).
    let h = (max_h / 9) * 9;
    let w = (h / 9) * 16;
    // Minimum 16:9 presentation target: 640x360 keeps a sane centered 4:3
    // content rect (480x360); 320x180 was too short.
    if w < 640 || h < 360 {
        (640, 360)
    } else {
        (w, h)
    }
}

/// `true` when the available display/target area is wider than 4:3.
pub fn target_is_wider_than_4x3(width: usize, height: usize) -> bool {
    width > 0 && height > 0 && (width as u64) * 3 > (height as u64) * 4
}

/// Fit an arbitrary display aspect `(aspect_w, aspect_h)` inside `avail`.
fn fit_aspect_ratio(
    avail_width: usize,
    avail_height: usize,
    aspect_w: usize,
    aspect_h: usize,
) -> (usize, usize) {
    if avail_width == 0 || avail_height == 0 || aspect_w == 0 || aspect_h == 0 {
        return (0, 0);
    }
    // If the available area already matches the aspect within the same 1%
    // tolerance used for resolution validation, keep every available pixel
    // instead of shrinking by a rounding pixel (e.g. 1366x768 on 16:9).
    if ratio_close((avail_width, avail_height), (aspect_w, aspect_h)) {
        return (avail_width, avail_height);
    }
    let max_h = avail_height.min(avail_width.saturating_mul(aspect_h) / aspect_w);
    if max_h == 0 {
        return (0, 0);
    }
    let mut w = (max_h.saturating_mul(aspect_w) + aspect_h / 2) / aspect_h;
    let mut h = max_h;
    if w > avail_width {
        w = avail_width;
        h = (w.saturating_mul(aspect_h) + aspect_w / 2) / aspect_w;
    }
    (w.max(1), h.max(1))
}

/// Largest auto presentation target for the active Widescreen toggle inside
/// the available client area for the detected display aspect. Widescreen OFF
/// always picks a 4:3 target; Widescreen ON uses the detected display aspect
/// when wider than 4:3 (falling back to 4:3 on 4:3/5:4/taller displays so 5:4
/// letterboxes).
pub fn fit_aspect_framebuffer(
    avail_width: usize,
    avail_height: usize,
    widescreen: bool,
    display_width: usize,
    display_height: usize,
) -> (usize, usize) {
    if avail_width == 0 || avail_height == 0 {
        (MIN_4X3_WIDTH, MIN_4X3_HEIGHT)
    } else if widescreen && target_is_wider_than_4x3(display_width, display_height) {
        let (w, h) = fit_aspect_ratio(avail_width, avail_height, display_width, display_height);
        (w.max(MIN_4X3_WIDTH), h.max(MIN_4X3_HEIGHT))
    } else {
        fit_4x3_framebuffer(avail_width, avail_height)
    }
}

/// True when `(width, height)` matches the presentation aspect selected by
/// `widescreen` and the detected `display` size. Widescreen OFF requires exact
/// 4:3; Widescreen ON on a lighter-than-4:3 display requires 4:3-safe framing
/// and otherwise matches the detected display aspect within 1%.
pub fn resolution_matches_aspect(
    width: usize,
    height: usize,
    widescreen: bool,
    display_width: usize,
    display_height: usize,
) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    if widescreen && target_is_wider_than_4x3(display_width, display_height) {
        let w_ratio = width as f64 / height as f64;
        let d_ratio = display_width as f64 / display_height as f64;
        (w_ratio - d_ratio).abs() <= d_ratio * 0.01
    } else {
        width * 3 == height * 4
    }
}

/// Resolve the windowed presentation target/client size from the persisted
/// Widescreen and resolution settings. The selected size is the full
/// presentation target; 4:3 screens/content are centered inside it by
/// `FrameLayout`. `resolution_width == 0` (or an invalid entry) selects the
/// largest fit for the active detected aspect inside the available area.
pub fn resolve_window_size(
    widescreen: bool,
    resolution_width: i32,
    resolution_height: i32,
    avail_width: usize,
    avail_height: usize,
    display_width: usize,
    display_height: usize,
) -> (usize, usize) {
    if resolution_width > 0 && resolution_height > 0 {
        let w = resolution_width as usize;
        let h = resolution_height as usize;
        if resolution_matches_aspect(w, h, widescreen, display_width, display_height)
            && w <= avail_width
            && h <= avail_height
        {
            return (w, h);
        }
    }
    fit_aspect_framebuffer(
        avail_width,
        avail_height,
        widescreen,
        display_width,
        display_height,
    )
}

fn ratio_close(a: (usize, usize), b: (usize, usize)) -> bool {
    if b.0 == 0 || b.1 == 0 {
        return false;
    }
    let lhs = a.0 as f64 * b.1 as f64;
    let rhs = a.1 as f64 * b.0 as f64;
    (lhs - rhs).abs() <= rhs.abs() * 0.01
}

/// Standard resolution list for the active Widescreen toggle/display aspect,
/// filtered to the largest presentation target that fits the available client
/// area. Returns actual `(w, h)` entries (the menu prepends its Auto choice).
pub fn resolution_choices(
    widescreen: bool,
    avail_width: usize,
    avail_height: usize,
    display_width: usize,
    display_height: usize,
) -> Vec<(usize, usize)> {
    let max = fit_aspect_framebuffer(
        avail_width,
        avail_height,
        widescreen,
        display_width,
        display_height,
    );
    if max.0 == 0 || max.1 == 0 {
        return Vec::new();
    }
    let mut presets: Vec<(usize, usize)> = Vec::new();
    let wide = widescreen && target_is_wider_than_4x3(display_width, display_height);
    if !wide {
        presets.extend_from_slice(&[
            (320, 240),
            (640, 480),
            (800, 600),
            (1024, 768),
            (1152, 864),
            (1280, 960),
            (1400, 1050),
            (1600, 1200),
            (1920, 1440),
            (2560, 1920),
            (3840, 2880),
        ]);
    } else {
        // Common widescreen families use their exact integer ratios; any other
        // detected display aspect is sampled at common heights and validated
        // against the detected ratio below.
        let aspect = (display_width, display_height);
        let families: &[(&(usize, usize), &[(usize, usize)])] = &[
            (&(16, 9), &[(640, 360), (960, 540), (1280, 720), (1600, 900), (1920, 1080), (2560, 1440), (3840, 2160)]),
            (&(16, 10), &[(1280, 800), (1440, 900), (1680, 1050), (1920, 1200), (2560, 1600), (3840, 2400)]),
            (&(21, 9), &[(1280, 540), (1920, 800), (2560, 1080), (3440, 1440), (5120, 2160)]),
        ];
        let mut matched = false;
        for &(family_ratio, list) in families {
            if ratio_close(aspect, *family_ratio) {
                presets.extend_from_slice(list);
                matched = true;
                break;
            }
        }
        if !matched {
            let ratio = display_width as f64 / display_height as f64;
            for &h in &[240usize, 360, 480, 540, 600, 720, 768, 900, 1080, 1200, 1440] {
                let w = (h as f64 * ratio).round() as usize;
                if w > 0 && ratio_close((w, h), aspect) {
                    presets.push((w, h));
                }
            }
        }
    }
    let mut out = Vec::new();
    if !presets.contains(&max) {
        out.push(max);
    }
    for (w, h) in presets {
        if w <= max.0
            && h <= max.1
            && resolution_matches_aspect(w, h, widescreen, display_width, display_height)
            && !out.contains(&(w, h))
        {
            out.push((w, h));
        }
    }
    out.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    out
}

/// Minimum internal render framebuffer dimensions. Keeps the centered 4:3
/// content rectangle and 2D coordinate maps valid at every scale.
pub const MIN_RENDER_WIDTH: usize = 320;
pub const MIN_RENDER_HEIGHT: usize = 240;

/// Derived internal render framebuffer size for a presentation target and
/// scale percentage. Preserves the presentation target aspect within 1px
/// rounding while enforcing the minimum dimensions and valid scale bounds.
pub fn render_size_for_target(
    target_width: usize,
    target_height: usize,
    scale_percent: i32,
) -> (usize, usize) {
    let tw = target_width.max(1);
    let th = target_height.max(1);
    let requested = scale_percent.clamp(1, 100) as usize;
    let min_pct_w = (MIN_RENDER_WIDTH * 100 + tw - 1) / tw;
    let min_pct_h = (MIN_RENDER_HEIGHT * 100 + th - 1) / th;
    let pct = requested.max(min_pct_w).max(min_pct_h);
    let w = ((tw * pct + 50) / 100).max(MIN_RENDER_WIDTH);
    let h = ((th * pct + 50) / 100).max(MIN_RENDER_HEIGHT);
    (w, h)
}

/// Derive an internal render framebuffer size for an exact target pixel
/// height (used by dynamic resolution, whose controller operates in pixels),
/// preserving the presentation target aspect and minimum dimensions.
pub fn render_size_for_target_height(
    target_width: usize,
    target_height: usize,
    render_height: usize,
) -> (usize, usize) {
    let tw = target_width.max(1);
    let th = target_height.max(1);
    let h = render_height.max(MIN_RENDER_HEIGHT);
    let w = ((tw * h + th / 2) / th).max(MIN_RENDER_WIDTH);
    (w, h)
}

pub const NUM_PALETTES: usize = 14;
pub const NUM_GAMMA_LEVELS: usize = 5;

/// Exact Vanilla `gammatable[5][256]` (`doom_og/v_video.c:51-133`).
pub const GAMMATABLE: [[u8; 256]; NUM_GAMMA_LEVELS] = [
    [
        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
        17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
        33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48,
        49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64,
        65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80,
        81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96,
        97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112,
        113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128,
        128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143,
        144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159,
        160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175,
        176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191,
        192, 193, 194, 195, 196, 197, 198, 199, 200, 201, 202, 203, 204, 205, 206, 207,
        208, 209, 210, 211, 212, 213, 214, 215, 216, 217, 218, 219, 220, 221, 222, 223,
        224, 225, 226, 227, 228, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238, 239,
        240, 241, 242, 243, 244, 245, 246, 247, 248, 249, 250, 251, 252, 253, 254, 255,
    ],
    [
        2, 4, 5, 7, 8, 10, 11, 12, 14, 15, 16, 18, 19, 20, 21, 23, 24, 25, 26, 27, 29, 30, 31,
        32, 33, 34, 36, 37, 38, 39, 40, 41, 42, 44, 45, 46, 47, 48, 49, 50, 51, 52, 54, 55,
        56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 69, 70, 71, 72, 73, 74, 75, 76, 77,
        78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98,
        99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114,
        115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 129,
        130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145,
        146, 147, 148, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159, 160,
        161, 162, 163, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175,
        175, 176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 186, 187, 188, 189,
        190, 191, 192, 193, 194, 195, 196, 196, 197, 198, 199, 200, 201, 202, 203, 204,
        205, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 214, 215, 216, 217, 218,
        219, 220, 221, 222, 222, 223, 224, 225, 226, 227, 228, 229, 230, 230, 231, 232,
        233, 234, 235, 236, 237, 237, 238, 239, 240, 241, 242, 243, 244, 245, 245, 246,
        247, 248, 249, 250, 251, 252, 252, 253, 254, 255,
    ],
    [
        4, 7, 9, 11, 13, 15, 17, 19, 21, 22, 24, 26, 27, 29, 30, 32, 33, 35, 36, 38, 39, 40, 42,
        43, 45, 46, 47, 48, 50, 51, 52, 54, 55, 56, 57, 59, 60, 61, 62, 63, 65, 66, 67, 68, 69,
        70, 72, 73, 74, 75, 76, 77, 78, 79, 80, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93,
        94, 95, 96, 97, 98, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112,
        113, 114, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128,
        129, 130, 131, 132, 133, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144,
        144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 153, 154, 155, 156, 157, 158, 159,
        160, 160, 161, 162, 163, 164, 165, 166, 166, 167, 168, 169, 170, 171, 172, 172, 173,
        174, 175, 176, 177, 178, 178, 179, 180, 181, 182, 183, 183, 184, 185, 186, 187, 188,
        188, 189, 190, 191, 192, 193, 193, 194, 195, 196, 197, 197, 198, 199, 200, 201, 201,
        202, 203, 204, 205, 206, 206, 207, 208, 209, 210, 210, 211, 212, 213, 213, 214, 215,
        216, 217, 217, 218, 219, 220, 221, 221, 222, 223, 224, 224, 225, 226, 227, 228, 228,
        229, 230, 231, 231, 232, 233, 234, 235, 235, 236, 237, 238, 238, 239, 240, 241, 241,
        242, 243, 244, 244, 245, 246, 247, 247, 248, 249, 250, 251, 251, 252, 253, 254, 254,
        255,
    ],
    [
        8, 12, 16, 19, 22, 24, 27, 29, 31, 34, 36, 38, 40, 41, 43, 45, 47, 49, 50, 52, 53, 55,
        57, 58, 60, 61, 63, 64, 65, 67, 68, 70, 71, 72, 74, 75, 76, 77, 79, 80, 81, 82, 84, 85,
        86, 87, 88, 90, 91, 92, 93, 94, 95, 96, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107,
        108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124,
        125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 135, 136, 137, 138, 139, 140,
        141, 142, 143, 143, 144, 145, 146, 147, 148, 149, 150, 150, 151, 152, 153, 154, 155,
        155, 156, 157, 158, 159, 160, 160, 161, 162, 163, 164, 165, 165, 166, 167, 168, 169,
        169, 170, 171, 172, 173, 173, 174, 175, 176, 176, 177, 178, 179, 180, 180, 181, 182,
        183, 183, 184, 185, 186, 186, 187, 188, 189, 189, 190, 191, 192, 192, 193, 194, 195,
        195, 196, 197, 197, 198, 199, 200, 200, 201, 202, 202, 203, 204, 205, 205, 206, 207,
        207, 208, 209, 210, 210, 211, 212, 212, 213, 214, 214, 215, 216, 216, 217, 218, 219,
        219, 220, 221, 221, 222, 223, 223, 224, 225, 225, 226, 227, 227, 228, 229, 229, 230,
        231, 231, 232, 233, 233, 234, 235, 235, 236, 237, 237, 238, 238, 239, 240, 240, 241,
        242, 242, 243, 244, 244, 245, 246, 246, 247, 247, 248, 249, 249, 250, 251, 251, 252,
        253, 253, 254, 254, 255,
    ],
    [
        16, 23, 28, 32, 36, 39, 42, 45, 48, 50, 53, 55, 57, 60, 62, 64, 66, 68, 69, 71, 73, 75, 76,
        78, 80, 81, 83, 84, 86, 87, 89, 90, 92, 93, 94, 96, 97, 98, 100, 101, 102, 103, 105, 106,
        107, 108, 109, 110, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124,
        125, 126, 128, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141,
        142, 143, 143, 144, 145, 146, 147, 148, 149, 150, 150, 151, 152, 153, 154, 155, 155,
        156, 157, 158, 159, 159, 160, 161, 162, 163, 163, 164, 165, 166, 166, 167, 168, 169,
        169, 170, 171, 172, 172, 173, 174, 175, 175, 176, 177, 177, 178, 179, 180, 180, 181,
        182, 182, 183, 184, 184, 185, 186, 187, 187, 188, 189, 189, 190, 191, 191, 192, 193,
        193, 194, 195, 195, 196, 196, 197, 198, 198, 199, 200, 200, 201, 202, 202, 203, 203,
        204, 205, 205, 206, 207, 207, 208, 208, 209, 210, 210, 211, 211, 212, 213, 213, 214,
        214, 215, 216, 216, 217, 217, 218, 219, 219, 220, 220, 221, 221, 222, 223, 223, 224,
        224, 225, 225, 226, 227, 227, 228, 228, 229, 229, 230, 230, 231, 232, 232, 233, 233,
        234, 234, 235, 235, 236, 236, 237, 237, 238, 239, 239, 240, 240, 241, 241, 242, 242,
        243, 243, 244, 244, 245, 245, 246, 246, 247, 247, 248, 248, 249, 249, 250, 250, 251,
        251, 252, 252, 253, 254, 254, 255, 255,
    ],
];

/// 14 Vanilla `PLAYPAL` 256-color RGB palettes precomputed across all 5 gamma levels:
/// - `0`: Normal
/// - `1..=8`: Red pain / berserk (`STARTREDPALS`, `NUMREDPALS = 8`)
/// - `9..=12`: Gold pickup flash (`STARTBONUSPALS`, `NUMBONUSPALS = 4`)
/// - `13`: Green radiation suit (`RADIATIONPAL`)
pub struct Palette {
    pub palettes: [[[u32; 256]; NUM_PALETTES]; NUM_GAMMA_LEVELS],
    pub gamma: usize,
}

impl Palette {
    pub fn from_playpal(data: &[u8]) -> Self {
        let mut palettes = [[[0u32; 256]; NUM_PALETTES]; NUM_GAMMA_LEVELS];
        for g in 0..NUM_GAMMA_LEVELS {
            let gt = &GAMMATABLE[g];
            for p in 0..NUM_PALETTES {
                let pal_ofs = p * 768;
                if pal_ofs + 768 <= data.len() {
                    for i in 0..256 {
                        let base = pal_ofs + i * 3;
                        let r = gt[data[base] as usize] as u32;
                        let g_ch = gt[data[base + 1] as usize] as u32;
                        let b = gt[data[base + 2] as usize] as u32;
                        palettes[g][p][i] = (r << 16) | (g_ch << 8) | b;
                    }
                } else if p > 0 {
                    palettes[g][p] = palettes[g][0];
                }
            }
        }
        Self { palettes, gamma: 0 }
    }

    pub fn set_gamma(&mut self, gamma: usize) {
        self.gamma = gamma.min(NUM_GAMMA_LEVELS - 1);
    }
}

/// Selector for a resolved 256-entry lighting row. Keeping special rows in
/// separate variants prevents invulnerability/fuzz/infrared/fullbright from
/// accidentally passing through the interpolated smooth ramp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadeRow {
    /// Interpolated lighting level (`0` brightest ..= `255` darkest).
    Smooth(u8),
    /// Exact `COLORMAP` source row (`0..=31`).
    Fixed(u8),
    /// Exact `COLORMAP` row 32 (`INVERSECOLORMAP`).
    Invulnerable,
}

impl ShadeRow {
    /// Convert the pre-Phase-4 integer light index (`0..=31` exact rows, `32`
    /// invulnerability, larger values clamped like the old `shade()`).
    #[inline]
    pub fn exact_row(index: usize) -> Self {
        if index >= 32 {
            Self::Invulnerable
        } else {
            Self::Fixed(index as u8)
        }
    }
}

/// Gamma-baked lighting tables for one Boom custom colormap.
struct BoomColorTables {
    source_rows: [[u32; 256]; 32],
    /// Existing Vudu/interpolated 256-row ramp (interpolates through every
    /// adjacent exact COLORMAP row).
    smooth_rows: Box<[[u32; 256]; 256]>,
    /// True-Color 256-row ramp (interpolates directly from exact row 0 to
    /// exact row 31; rows 248..=255 duplicate row 31). Built only for the
    /// True-Color lighting mode.
    truecolor_rows: Option<Box<[[u32; 256]; 256]>>,
    invuln_row: [u32; 256],
    fuzz_row: [u32; 256],
    /// Base palette index for each exact colormap row entry (rows 0..=31).
    index_source_rows: [[u8; 256]; 32],
    /// Base palette index for `INVERSECOLORMAP` row 32.
    index_invuln_row: [u8; 256],
    /// Lazily resolved nearest base palette indices for the smooth lighting
    /// rows, matching `palette_index_fast` on each interpolated RGB value.
    index_smooth_rows: OnceLock<Box<[[u8; 256]; 256]>>,
}

impl BoomColorTables {
    fn build(pal_u32: &[u32; 256], colormap: &[u8], mode: LightingMode) -> Self {
        let exact_row = |row: usize| -> [u32; 256] {
            let mut out = [0u32; 256];
            let base = row.saturating_mul(256);
            for (c, slot) in out.iter_mut().enumerate() {
                let mapped = colormap.get(base + c).copied().unwrap_or(c as u8);
                *slot = pal_u32[mapped as usize];
            }
            out
        };
        let index_row = |row: usize| -> [u8; 256] {
            let mut out = [0u8; 256];
            let base = row.saturating_mul(256);
            for (c, slot) in out.iter_mut().enumerate() {
                *slot = colormap.get(base + c).copied().unwrap_or(c as u8);
            }
            out
        };
        let mut source_rows = [[0u32; 256]; 32];
        for (row, slot) in source_rows.iter_mut().enumerate() {
            *slot = exact_row(row);
        }
        let invuln_row = exact_row(32);
        let fuzz_row = source_rows[6];
        let mut index_source_rows = [[0u8; 256]; 32];
        for (row, slot) in index_source_rows.iter_mut().enumerate() {
            *slot = index_row(row);
        }
        let index_invuln_row = index_row(32);
        let lerp_row = simd::dispatch().lerp_rgb_row;
        let mut smooth_vec = vec![[0u32; 256]; 256];
        for (lvl, out_row) in smooth_vec.iter_mut().enumerate() {
            let t = lvl as f64 * 31.0 / 255.0;
            let r0 = t.floor() as usize;
            let r1 = (r0 + 1).min(31);
            let f = t - r0 as f64;
            let w = ((f * 256.0).round() as u32).min(256);
            let a_row = &source_rows[r0];
            let b_row = &source_rows[r1];
            // SAFETY: 256-entry rows and a `w` in 0..=256.
            unsafe { lerp_row(a_row, b_row, out_row, w) };
        }
        let smooth_rows: Box<[[u32; 256]; 256]> = smooth_vec
            .into_boxed_slice()
            .try_into()
            .expect("smooth lighting table must have 256 rows");
        let truecolor_rows = if mode == LightingMode::TrueColor {
            // Nugget True-Color table: rows 0..247 fade directly from exact
            // colormap row 0 to exact row 31 (`factor = k / (31 * 8)`), and
            // rows 248..255 duplicate row 31.
            let mut tc = vec![[0u32; 256]; 256];
            for (k, out_row) in tc.iter_mut().enumerate() {
                if k >= 248 {
                    *out_row = source_rows[31];
                } else {
                    let factor = k as f64 / 248.0;
                    let w = ((factor * 256.0).round() as u32).min(256);
                    // SAFETY: 256-entry rows and a `w` in 0..=256.
                    unsafe {
                        lerp_row(&source_rows[0], &source_rows[31], out_row, w);
                    }
                }
            }
            Some(
                tc.into_boxed_slice()
                    .try_into()
                    .expect("true-color lighting table must have 256 rows"),
            )
        } else {
            None
        };
        Self {
            source_rows,
            smooth_rows,
            truecolor_rows,
            invuln_row,
            fuzz_row,
            index_source_rows,
            index_invuln_row,
            index_smooth_rows: OnceLock::new(),
        }
    }

    #[inline]
    fn row(&self, shade: ShadeRow, mode: LightingMode) -> &[u32; 256] {
        match shade {
            ShadeRow::Smooth(level) => {
                if mode == LightingMode::TrueColor {
                    match &self.truecolor_rows {
                        Some(rows) => &rows[level as usize],
                        None => &self.smooth_rows[level as usize],
                    }
                } else {
                    &self.smooth_rows[level as usize]
                }
            }
            ShadeRow::Fixed(row) => &self.source_rows[(row as usize).min(31)],
            ShadeRow::Invulnerable => &self.invuln_row,
        }
    }
}

const PAL_HASH_SIZE: usize = 1024;
const PAL_HASH_EMPTY: u32 = u32::MAX;
pub(crate) const NEAREST_PAL_5BIT_SIZE: usize = 32 * 32 * 32;

/// Palette channels packed for SIMD distance evaluation: `rg` holds four
/// entries per 128-bit load as `[r, g]` signed 16-bit pairs, `b0` holds
/// `[b, 0]` pairs. All channels are 0..=255 so differences fit `i16` and
/// squared-distance sums fit positive `i32`.
pub(crate) struct PackedPalette {
    pub(crate) rg: [[i16; 2]; 256],
    pub(crate) b0: [[i16; 2]; 256],
}

impl PackedPalette {
    pub(crate) fn from_pal_u32(pal_u32: &[u32; 256]) -> Self {
        let mut rg = [[0i16; 2]; 256];
        let mut b0 = [[0i16; 2]; 256];
        for (i, &color) in pal_u32.iter().enumerate() {
            rg[i] = [((color >> 16) & 0xFF) as i16, ((color >> 8) & 0xFF) as i16];
            b0[i] = [(color & 0xFF) as i16, 0];
        }
        Self { rg, b0 }
    }
}

pub(crate) type LerpRgbRowFn = unsafe fn(&[u32], &[u32], &mut [u32], u32);
pub(crate) type NearestPalIndexFn = unsafe fn(&PackedPalette, i32, i32, i32) -> u8;
pub(crate) type BuildNearestPal5BitFn =
    unsafe fn(&PackedPalette, &mut [u8; NEAREST_PAL_5BIT_SIZE]);

/// Fast deterministic open-addressing hash slot for a packed `0x00RRGGBB`
/// palette color. Used instead of `HashMap` on the per-pixel translucent
/// blend path.
#[inline(always)]
fn pal_hash_slot(color: u32) -> usize {
    let x = color.wrapping_mul(0x9E37_79B1);
    ((x ^ (x >> 16)) as usize) & (PAL_HASH_SIZE - 1)
}

/// Precompute a 5-bit-per-channel RGB nearest-palette LUT for fast Boom
/// translucency destination-index recovery. Exact palette colors are still
/// resolved exactly through the open-addressing table; this only covers
/// smooth-shaded/interpolated framebuffer colors that cannot be mapped back
/// byte-for-byte.
fn build_nearest_pal_5bit(pal_u32: &[u32; 256]) -> Box<[u8; NEAREST_PAL_5BIT_SIZE]> {
    let packed = PackedPalette::from_pal_u32(pal_u32);
    let mut lut = Box::new([0u8; NEAREST_PAL_5BIT_SIZE]);
    // SAFETY: pure computation over the packed 256-entry palette and the
    // 32x32x32 output buffer; no aliasing or invalid indices.
    unsafe {
        (simd::dispatch().build_nearest_pal_5bit)(&packed, &mut lut);
    }
    lut
}

/// Scalar reference for one nearest-palette lookup. Ties keep the lowest
/// palette index; an exact match (`dist == 0`) ends the scan early.
pub(crate) unsafe fn nearest_pal_index_scalar(
    pal: &PackedPalette,
    r: i32,
    g: i32,
    b: i32,
) -> u8 {
    let mut best = 0usize;
    let mut best_dist = u32::MAX;
    for (idx, entry) in pal.rg.iter().enumerate() {
        let dr = r - entry[0] as i32;
        let dg = g - entry[1] as i32;
        let db = b - pal.b0[idx][0] as i32;
        let dist = (dr * dr + dg * dg + db * db) as u32;
        if dist < best_dist {
            best_dist = dist;
            best = idx;
            if dist == 0 {
                break;
            }
        }
    }
    best as u8
}

#[inline(always)]
unsafe fn reduce_nearest_lanes<const N: usize>(
    dists: [i32; N],
    indices: [i32; N],
) -> u8 {
    let mut best = usize::MAX;
    let mut best_dist = u32::MAX;
    for lane in 0..N {
        let d = dists[lane] as u32;
        let idx = indices[lane] as u32 as usize;
        if d < best_dist || (d == best_dist && idx < best) {
            best_dist = d;
            best = idx;
        }
    }
    best as u8
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(crate) unsafe fn nearest_pal_index_sse2(
    pal: &PackedPalette,
    r: i32,
    g: i32,
    b: i32,
) -> u8 {
    use std::arch::x86_64::*;
    debug_assert!((0..=255).contains(&r) && (0..=255).contains(&g) && (0..=255).contains(&b));
    let q_rg = _mm_set1_epi32(((r as u32) | ((g as u32) << 16)) as i32);
    let q_b0 = _mm_set1_epi32((b as u16) as i32);
    let mut best_d = _mm_set1_epi32(i32::MAX);
    let mut best_i = _mm_setzero_si128();
    let mut cur = _mm_setr_epi32(0, 1, 2, 3);
    let step = _mm_set1_epi32(4);
    let zero = _mm_setzero_si128();
    let rg_ptr = pal.rg.as_ptr() as *const __m128i;
    let b0_ptr = pal.b0.as_ptr() as *const __m128i;
    for chunk in 0..64usize {
        let p_rg = _mm_loadu_si128(rg_ptr.add(chunk));
        let p_b0 = _mm_loadu_si128(b0_ptr.add(chunk));
        let diff_rg = _mm_sub_epi16(p_rg, q_rg);
        let diff_b0 = _mm_sub_epi16(p_b0, q_b0);
        let dist = _mm_add_epi32(
            _mm_madd_epi16(diff_rg, diff_rg),
            _mm_madd_epi16(diff_b0, diff_b0),
        );
        let mask = _mm_cmpgt_epi32(best_d, dist);
        best_d = _mm_or_si128(_mm_and_si128(mask, dist), _mm_andnot_si128(mask, best_d));
        best_i = _mm_or_si128(_mm_and_si128(mask, cur), _mm_andnot_si128(mask, best_i));
        if _mm_movemask_epi8(_mm_cmpeq_epi32(dist, zero)) != 0 {
            break;
        }
        cur = _mm_add_epi32(cur, step);
    }
    let mut dists = [0i32; 4];
    let mut indices = [0i32; 4];
    _mm_storeu_si128(dists.as_mut_ptr() as *mut __m128i, best_d);
    _mm_storeu_si128(indices.as_mut_ptr() as *mut __m128i, best_i);
    reduce_nearest_lanes(dists, indices)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
pub(crate) unsafe fn nearest_pal_index_sse41(
    pal: &PackedPalette,
    r: i32,
    g: i32,
    b: i32,
) -> u8 {
    use std::arch::x86_64::*;
    debug_assert!((0..=255).contains(&r) && (0..=255).contains(&g) && (0..=255).contains(&b));
    let q_rg = _mm_set1_epi32(((r as u32) | ((g as u32) << 16)) as i32);
    let q_b0 = _mm_set1_epi32((b as u16) as i32);
    let mut best_d = _mm_set1_epi32(i32::MAX);
    let mut best_i = _mm_setzero_si128();
    let mut cur = _mm_setr_epi32(0, 1, 2, 3);
    let step = _mm_set1_epi32(4);
    let zero = _mm_setzero_si128();
    let rg_ptr = pal.rg.as_ptr() as *const __m128i;
    let b0_ptr = pal.b0.as_ptr() as *const __m128i;
    for chunk in 0..64usize {
        let p_rg = _mm_loadu_si128(rg_ptr.add(chunk));
        let p_b0 = _mm_loadu_si128(b0_ptr.add(chunk));
        let diff_rg = _mm_sub_epi16(p_rg, q_rg);
        let diff_b0 = _mm_sub_epi16(p_b0, q_b0);
        let dist = _mm_add_epi32(
            _mm_madd_epi16(diff_rg, diff_rg),
            _mm_madd_epi16(diff_b0, diff_b0),
        );
        let mask = _mm_cmpgt_epi32(best_d, dist);
        best_d = _mm_blendv_epi8(best_d, dist, mask);
        best_i = _mm_blendv_epi8(best_i, cur, mask);
        if _mm_movemask_epi8(_mm_cmpeq_epi32(dist, zero)) != 0 {
            break;
        }
        cur = _mm_add_epi32(cur, step);
    }
    let mut dists = [0i32; 4];
    let mut indices = [0i32; 4];
    _mm_storeu_si128(dists.as_mut_ptr() as *mut __m128i, best_d);
    _mm_storeu_si128(indices.as_mut_ptr() as *mut __m128i, best_i);
    reduce_nearest_lanes(dists, indices)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn nearest_pal_index_avx2(
    pal: &PackedPalette,
    r: i32,
    g: i32,
    b: i32,
) -> u8 {
    use std::arch::x86_64::*;
    debug_assert!((0..=255).contains(&r) && (0..=255).contains(&g) && (0..=255).contains(&b));
    let q_rg = _mm256_set1_epi32(((r as u32) | ((g as u32) << 16)) as i32);
    let q_b0 = _mm256_set1_epi32((b as u16) as i32);
    let mut best_d = _mm256_set1_epi32(i32::MAX);
    let mut best_i = _mm256_setzero_si256();
    let mut cur = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
    let step = _mm256_set1_epi32(8);
    let zero = _mm256_setzero_si256();
    let rg_ptr = pal.rg.as_ptr() as *const __m256i;
    let b0_ptr = pal.b0.as_ptr() as *const __m256i;
    for chunk in 0..32usize {
        let p_rg = _mm256_loadu_si256(rg_ptr.add(chunk));
        let p_b0 = _mm256_loadu_si256(b0_ptr.add(chunk));
        let diff_rg = _mm256_sub_epi16(p_rg, q_rg);
        let diff_b0 = _mm256_sub_epi16(p_b0, q_b0);
        let dist = _mm256_add_epi32(
            _mm256_madd_epi16(diff_rg, diff_rg),
            _mm256_madd_epi16(diff_b0, diff_b0),
        );
        let mask = _mm256_cmpgt_epi32(best_d, dist);
        best_d = _mm256_blendv_epi8(best_d, dist, mask);
        best_i = _mm256_blendv_epi8(best_i, cur, mask);
        let eq_zero = _mm256_cmpeq_epi32(dist, zero);
        if _mm256_testz_si256(eq_zero, eq_zero) == 0 {
            break;
        }
        cur = _mm256_add_epi32(cur, step);
    }
    let mut dists = [0i32; 8];
    let mut indices = [0i32; 8];
    _mm256_storeu_si256(dists.as_mut_ptr() as *mut __m256i, best_d);
    _mm256_storeu_si256(indices.as_mut_ptr() as *mut __m256i, best_i);
    reduce_nearest_lanes(dists, indices)
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn lerp_rgb_row_scalar(
    a: &[u32],
    b: &[u32],
    out: &mut [u32],
    w: u32,
) {
    let n = out.len();
    debug_assert!(a.len() >= n && b.len() >= n && w <= 256);
    for i in 0..n {
        out[i] = lerp_rgb_u32(*a.get_unchecked(i), *b.get_unchecked(i), w);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(crate) unsafe fn lerp_rgb_row_sse2(a: &[u32], b: &[u32], out: &mut [u32], w: u32) {
    use std::arch::x86_64::*;
    let n = out.len();
    debug_assert!(a.len() >= n && b.len() >= n && w <= 256);
    let inv = 256u32 - w;
    let v_inv = _mm_set1_epi16(inv as i16);
    let v_w = _mm_set1_epi16(w as i16);
    let v_round = _mm_set1_epi16(128);
    let zero = _mm_setzero_si128();
    let a_ptr = a.as_ptr();
    let b_ptr = b.as_ptr();
    let out_ptr = out.as_mut_ptr();
    let mut i = 0usize;
    while i + 4 <= n {
        let a4 = _mm_loadu_si128(a_ptr.add(i) as *const __m128i);
        let b4 = _mm_loadu_si128(b_ptr.add(i) as *const __m128i);
        let alo = _mm_unpacklo_epi8(a4, zero);
        let ahi = _mm_unpackhi_epi8(a4, zero);
        let blo = _mm_unpacklo_epi8(b4, zero);
        let bhi = _mm_unpackhi_epi8(b4, zero);
        let lo = _mm_srli_epi16::<8>(_mm_add_epi16(
            _mm_add_epi16(_mm_mullo_epi16(alo, v_inv), _mm_mullo_epi16(blo, v_w)),
            v_round,
        ));
        let hi = _mm_srli_epi16::<8>(_mm_add_epi16(
            _mm_add_epi16(_mm_mullo_epi16(ahi, v_inv), _mm_mullo_epi16(bhi, v_w)),
            v_round,
        ));
        _mm_storeu_si128(out_ptr.add(i) as *mut __m128i, _mm_packus_epi16(lo, hi));
        i += 4;
    }
    while i < n {
        *out_ptr.add(i) = lerp_rgb_u32(*a_ptr.add(i), *b_ptr.add(i), w);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
pub(crate) unsafe fn lerp_rgb_row_sse41(a: &[u32], b: &[u32], out: &mut [u32], w: u32) {
    use std::arch::x86_64::*;
    let n = out.len();
    debug_assert!(a.len() >= n && b.len() >= n && w <= 256);
    let inv = 256u32 - w;
    let v_inv = _mm_set1_epi16(inv as i16);
    let v_w = _mm_set1_epi16(w as i16);
    let v_round = _mm_set1_epi16(128);
    let a_ptr = a.as_ptr();
    let b_ptr = b.as_ptr();
    let out_ptr = out.as_mut_ptr();
    let mut i = 0usize;
    while i + 4 <= n {
        let a4 = _mm_loadu_si128(a_ptr.add(i) as *const __m128i);
        let b4 = _mm_loadu_si128(b_ptr.add(i) as *const __m128i);
        let a_hi = _mm_srli_si128::<8>(a4);
        let b_hi = _mm_srli_si128::<8>(b4);
        let alo = _mm_cvtepu8_epi16(a4);
        let ahi = _mm_cvtepu8_epi16(a_hi);
        let blo = _mm_cvtepu8_epi16(b4);
        let bhi = _mm_cvtepu8_epi16(b_hi);
        let lo = _mm_srli_epi16::<8>(_mm_add_epi16(
            _mm_add_epi16(_mm_mullo_epi16(alo, v_inv), _mm_mullo_epi16(blo, v_w)),
            v_round,
        ));
        let hi = _mm_srli_epi16::<8>(_mm_add_epi16(
            _mm_add_epi16(_mm_mullo_epi16(ahi, v_inv), _mm_mullo_epi16(bhi, v_w)),
            v_round,
        ));
        _mm_storeu_si128(out_ptr.add(i) as *mut __m128i, _mm_packus_epi16(lo, hi));
        i += 4;
    }
    while i < n {
        *out_ptr.add(i) = lerp_rgb_u32(*a_ptr.add(i), *b_ptr.add(i), w);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn lerp_rgb_row_avx2(a: &[u32], b: &[u32], out: &mut [u32], w: u32) {
    use std::arch::x86_64::*;
    let n = out.len();
    debug_assert!(a.len() >= n && b.len() >= n && w <= 256);
    let inv = 256u32 - w;
    let v_inv = _mm256_set1_epi16(inv as i16);
    let v_w = _mm256_set1_epi16(w as i16);
    let v_round = _mm256_set1_epi16(128);
    let a_ptr = a.as_ptr();
    let b_ptr = b.as_ptr();
    let out_ptr = out.as_mut_ptr();
    let lerp4 = |a4: __m128i, b4: __m128i| -> __m128i {
        let av = _mm256_cvtepu8_epi16(a4);
        let bv = _mm256_cvtepu8_epi16(b4);
        let sum = _mm256_add_epi16(
            _mm256_add_epi16(_mm256_mullo_epi16(av, v_inv), _mm256_mullo_epi16(bv, v_w)),
            v_round,
        );
        let shifted = _mm256_srli_epi16::<8>(sum);
        let packed = _mm256_permute4x64_epi64::<0xD8>(_mm256_packus_epi16(shifted, shifted));
        _mm256_castsi256_si128(packed)
    };
    let mut i = 0usize;
    while i + 8 <= n {
        let a8 = _mm256_loadu_si256(a_ptr.add(i) as *const __m256i);
        let b8 = _mm256_loadu_si256(b_ptr.add(i) as *const __m256i);
        let lo = lerp4(_mm256_castsi256_si128(a8), _mm256_castsi256_si128(b8));
        let hi = lerp4(
            _mm256_extracti128_si256::<1>(a8),
            _mm256_extracti128_si256::<1>(b8),
        );
        let out8 = _mm256_inserti128_si256::<1>(_mm256_castsi128_si256(lo), hi);
        _mm256_storeu_si256(out_ptr.add(i) as *mut __m256i, out8);
        i += 8;
    }
    if i + 4 <= n {
        let a4 = _mm_loadu_si128(a_ptr.add(i) as *const __m128i);
        let b4 = _mm_loadu_si128(b_ptr.add(i) as *const __m128i);
        _mm_storeu_si128(out_ptr.add(i) as *mut __m128i, lerp4(a4, b4));
        i += 4;
    }
    while i < n {
        *out_ptr.add(i) = lerp_rgb_u32(*a_ptr.add(i), *b_ptr.add(i), w);
        i += 1;
    }
}

pub(crate) unsafe fn build_nearest_pal_5bit_scalar(
    pal: &PackedPalette,
    out: &mut [u8; NEAREST_PAL_5BIT_SIZE],
) {
    let mut out_idx = 0usize;
    for rb in 0..32i32 {
        let r = (rb << 3) + 4;
        for gb in 0..32i32 {
            let g = (gb << 3) + 4;
            for bb in 0..32i32 {
                let b = (bb << 3) + 4;
                out[out_idx] = nearest_pal_index_scalar(pal, r, g, b);
                out_idx += 1;
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(crate) unsafe fn build_nearest_pal_5bit_sse2(
    pal: &PackedPalette,
    out: &mut [u8; NEAREST_PAL_5BIT_SIZE],
) {
    let mut out_idx = 0usize;
    for rb in 0..32i32 {
        let r = (rb << 3) + 4;
        for gb in 0..32i32 {
            let g = (gb << 3) + 4;
            for bb in 0..32i32 {
                let b = (bb << 3) + 4;
                out[out_idx] = nearest_pal_index_sse2(pal, r, g, b);
                out_idx += 1;
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
pub(crate) unsafe fn build_nearest_pal_5bit_sse41(
    pal: &PackedPalette,
    out: &mut [u8; NEAREST_PAL_5BIT_SIZE],
) {
    let mut out_idx = 0usize;
    for rb in 0..32i32 {
        let r = (rb << 3) + 4;
        for gb in 0..32i32 {
            let g = (gb << 3) + 4;
            for bb in 0..32i32 {
                let b = (bb << 3) + 4;
                out[out_idx] = nearest_pal_index_sse41(pal, r, g, b);
                out_idx += 1;
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn build_nearest_pal_5bit_avx2(
    pal: &PackedPalette,
    out: &mut [u8; NEAREST_PAL_5BIT_SIZE],
) {
    let mut out_idx = 0usize;
    for rb in 0..32i32 {
        let r = (rb << 3) + 4;
        for gb in 0..32i32 {
            let g = (gb << 3) + 4;
            for bb in 0..32i32 {
                let b = (bb << 3) + 4;
                out[out_idx] = nearest_pal_index_avx2(pal, r, g, b);
                out_idx += 1;
            }
        }
    }
}

/// True-color lighting and palette-recovery tables for one gamma-baked
/// `PLAYPAL` entry. Assets stay 8-bit indexed; these tables resolve a palette
/// index to a `0x00RRGGBB` pixel through the selected palette.
pub struct PaletteTables {
    /// Gamma-baked RGB for the active `PLAYPAL` entry.
    pub pal_u32: [u32; 256],
    /// Exact gamma-baked `COLORMAP` rows 0..=31.
    pub source_rows: [[u32; 256]; 32],
    /// RGB-interpolated 256-row lighting LUT (0 = brightest, 255 = darkest).
    pub smooth_rows: Box<[[u32; 256]; 256]>,
    /// True-Color 256-row ramp (row 0 -> row 31 directly), built only in the
    /// True-Color lighting mode.
    truecolor_rows: Option<Box<[[u32; 256]; 256]>>,
    /// Exact gamma-baked `COLORMAP` row 32 (`INVERSECOLORMAP`).
    pub invuln_row: [u32; 256],
    /// Exact gamma-baked `COLORMAP` row 6 (Vanilla fuzz row).
    pub fuzz_row: [u32; 256],
    /// Palette index for each primary-colormap exact row entry.
    index_source_rows: [[u8; 256]; 32],
    /// Palette index for primary `INVERSECOLORMAP` row 32.
    index_invuln_row: [u8; 256],
    /// Lazily resolved nearest palette indices for the primary smooth lighting
    /// rows, matching `palette_index_fast` on each interpolated RGB.
    primary_index_smooth: OnceLock<Box<[[u8; 256]; 256]>>,
    /// Deterministic `pal_u32` -> lowest index map, used by parity fuzz and
    /// exact translucent destination-index recovery.
    pal_hash_keys: [u32; PAL_HASH_SIZE],
    pal_hash_vals: [u8; PAL_HASH_SIZE],
    /// Lazily built 5-bit-per-channel RGB nearest-palette LUT for smooth
    /// framebuffer colors during Boom translucency.
    nearest_pal_5bit: OnceLock<Box<[u8; NEAREST_PAL_5BIT_SIZE]>>,
    /// Boom custom colormap lighting tables (`colormap` indices `1..`).
    extra_colormaps: Vec<BoomColorTables>,
}

impl PaletteTables {
    fn build(pal_u32: &[u32; 256], raw_colormaps: &[Vec<u8>], mode: LightingMode) -> Self {
        let colormap = raw_colormaps.first().map(Vec::as_slice).unwrap_or(&[]);
        let primary = BoomColorTables::build(pal_u32, colormap, mode);
        let extra: Vec<BoomColorTables> = raw_colormaps
            .iter()
            .skip(1)
            .map(|raw| BoomColorTables::build(pal_u32, raw, mode))
            .collect();

        // Lowest index wins when gamma/PLAYPAL produce duplicate RGB values
        // (deterministic parity fallback; see COLOR32_AUDIT.md §6).
        let mut pal_hash_keys = [PAL_HASH_EMPTY; PAL_HASH_SIZE];
        let mut pal_hash_vals = [0u8; PAL_HASH_SIZE];
        for (index, &color) in pal_u32.iter().enumerate() {
            let mut slot = pal_hash_slot(color);
            loop {
                if pal_hash_keys[slot] == PAL_HASH_EMPTY {
                    pal_hash_keys[slot] = color;
                    pal_hash_vals[slot] = index as u8;
                    break;
                }
                if pal_hash_keys[slot] == color {
                    break;
                }
                slot = (slot + 1) & (PAL_HASH_SIZE - 1);
            }
        }

        Self {
            pal_u32: *pal_u32,
            source_rows: primary.source_rows,
            smooth_rows: primary.smooth_rows,
            truecolor_rows: primary.truecolor_rows,
            invuln_row: primary.invuln_row,
            fuzz_row: primary.fuzz_row,
            index_source_rows: primary.index_source_rows,
            index_invuln_row: primary.index_invuln_row,
            primary_index_smooth: OnceLock::new(),
            pal_hash_keys,
            pal_hash_vals,
            nearest_pal_5bit: OnceLock::new(),
            extra_colormaps: extra,
        }
    }

    #[inline]
    fn smooth_row_for_mode(&self, level: u8, mode: LightingMode) -> &[u32; 256] {
        if mode == LightingMode::TrueColor {
            if let Some(rows) = &self.truecolor_rows {
                return &rows[level as usize];
            }
        }
        &self.smooth_rows[level as usize]
    }
}

impl std::ops::Deref for ColorTables {
    type Target = PaletteTables;

    #[inline]
    fn deref(&self) -> &PaletteTables {
        &self.active
    }
}

/// True-color palette/lighting tables built from the loaded `PLAYPAL` and
/// `COLORMAP` lumps. Tables are built per `PLAYPAL` entry on first use and
/// cached so palette flashes remain exact at every gamma level without
/// affine post-processing.
pub struct ColorTables {
    /// Active gamma level these tables were built for.
    pub gamma: usize,
    /// Active lighting ramp mode (selects the 256-row table for `Smooth`).
    pub mode: LightingMode,
    /// Gamma-baked `PLAYPAL[0]` used for untinted bars/backdrop corners.
    base_pal_u32: [u32; 256],
    /// Currently selected `PLAYPAL` index (`0` = base palette).
    active_palette: usize,
    active: Box<PaletteTables>,
    palette_cache: Vec<Option<Box<PaletteTables>>>,
    /// Raw colormaps in Boom index order: primary `COLORMAP` at 0, then
    /// `C_START`..`C_END` customs. Used for index-space translucency.
    raw_colormaps: Vec<Vec<u8>>,
}

impl ColorTables {
    /// Build all tables for `gamma` from `PLAYPAL` (through `pal`) and the raw
    /// loaded `COLORMAP` lump. Missing/short colormap entries fall back to the
    /// identity mapping (`c -> pal_u32[c]`), matching the old `shade()` safety.
    #[allow(dead_code)] // Used by focused tests; runtime includes Boom custom colormaps.
    pub fn build(pal: &Palette, colormap: &[u8], gamma: usize) -> Self {
        Self::build_with_extra_colormaps(pal, colormap, &[], gamma)
    }

    /// Build tables including Boom custom colormaps (`C_START`..`C_END`) with
    /// the legacy Interpolated lighting mode (test/default baseline).
    pub fn build_with_extra_colormaps(
        pal: &Palette,
        colormap: &[u8],
        extra_colormaps: &[Vec<u8>],
        gamma: usize,
    ) -> Self {
        Self::build_with_extra_colormaps_mode(
            pal,
            colormap,
            extra_colormaps,
            gamma,
            LightingMode::Interpolated,
        )
    }

    /// Build tables including Boom custom colormaps for the selected lighting
    /// mode.
    pub fn build_with_extra_colormaps_mode(
        pal: &Palette,
        colormap: &[u8],
        extra_colormaps: &[Vec<u8>],
        gamma: usize,
        mode: LightingMode,
    ) -> Self {
        let gamma = gamma.min(NUM_GAMMA_LEVELS - 1);
        let base_pal_u32 = pal.palettes[gamma][0];
        let mut raw_colormaps = Vec::with_capacity(1 + extra_colormaps.len());
        raw_colormaps.push(colormap.to_vec());
        raw_colormaps.extend(extra_colormaps.iter().cloned());
        let active = Box::new(PaletteTables::build(&base_pal_u32, &raw_colormaps, mode));
        let palette_cache: Vec<Option<Box<PaletteTables>>> =
            (0..NUM_PALETTES).map(|_| None).collect();
        Self {
            gamma,
            mode,
            base_pal_u32,
            active_palette: 0,
            active,
            palette_cache,
            raw_colormaps,
        }
    }

    /// Rebuild the tables only when the gamma level actually changed.
    /// Returns `true` when a rebuild happened.
    #[allow(dead_code)] // Used by focused tests; runtime preserves Boom custom colormaps.
    pub fn sync_gamma(&mut self, pal: &Palette, colormap: &[u8], gamma: usize) -> bool {
        let gamma = gamma.min(NUM_GAMMA_LEVELS - 1);
        if self.gamma == gamma {
            return false;
        }
        let extras: Vec<Vec<u8>> = self.raw_colormaps.iter().skip(1).cloned().collect();
        *self = Self::build_with_extra_colormaps_mode(
            pal,
            colormap,
            &extras,
            gamma,
            self.mode,
        );
        true
    }

    /// Boom gamma sync preserving custom colormap tables and lighting mode.
    pub fn sync_gamma_with_extra_colormaps(
        &mut self,
        pal: &Palette,
        colormap: &[u8],
        extra_colormaps: &[Vec<u8>],
        gamma: usize,
    ) -> bool {
        let gamma = gamma.min(NUM_GAMMA_LEVELS - 1);
        if self.gamma == gamma {
            return false;
        }
        *self = Self::build_with_extra_colormaps_mode(
            pal,
            colormap,
            extra_colormaps,
            gamma,
            self.mode,
        );
        true
    }

    /// Rebuild when the lighting mode changed, preserving gamma and Boom
    /// custom colormaps. Returns `true` when a rebuild happened.
    pub fn sync_lighting_mode(
        &mut self,
        pal: &Palette,
        colormap: &[u8],
        extra_colormaps: &[Vec<u8>],
        mode: LightingMode,
    ) -> bool {
        if self.mode == mode {
            return false;
        }
        *self = Self::build_with_extra_colormaps_mode(
            pal,
            colormap,
            extra_colormaps,
            self.gamma,
            mode,
        );
        true
    }

    /// Currently selected `PLAYPAL` index (`0` = base palette).
    #[inline]
    pub fn active_palette_index(&self) -> usize {
        self.active_palette
    }

    /// Gamma-baked RGB of a `PLAYPAL[0]` entry, independent of the active
    /// flash palette (used for untinted display letterbox rows).
    #[inline]
    pub fn base_pal_color(&self, index: u8) -> u32 {
        self.base_pal_u32[index as usize]
    }

    /// Select the gamma-baked `PLAYPAL` entry used by all subsequent draws.
    /// Tables for each palette index are built once and cached; selecting
    /// palette `0` restores the base palette. Out-of-range indices fall back
    /// to palette `0`. Returns `true` when the active palette changed.
    pub fn select_palette(&mut self, pal: &Palette, palette_idx: usize) -> bool {
        let palette_idx = if palette_idx < NUM_PALETTES {
            palette_idx
        } else {
            0
        };
        if palette_idx == self.active_palette {
            return false;
        }
        let pal_u32 = pal.palettes[self.gamma][palette_idx];
        let next = match self.palette_cache[palette_idx].take() {
            Some(tables) => tables,
            None => Box::new(PaletteTables::build(&pal_u32, &self.raw_colormaps, self.mode)),
        };
        let previous_idx = self.active_palette;
        let previous = std::mem::replace(&mut self.active, next);
        self.palette_cache[previous_idx] = Some(previous);
        self.active_palette = palette_idx;
        true
    }

    /// Raw 256-byte selected-colormap row for index-space translucency.
    #[inline]
    pub fn raw_colormap_row(&self, cm: usize, shade: ShadeRow) -> Option<&[u8]> {
        let row = match shade {
            ShadeRow::Smooth(level) => {
                if self.mode == LightingMode::TrueColor {
                    ((level as usize) >> 3).min(31)
                } else {
                    ((level as usize) * 31 + 127) / 255
                }
            }
            ShadeRow::Fixed(row) => (row as usize).min(31),
            ShadeRow::Invulnerable => 32,
        };
        let raw = self.raw_colormaps.get(cm).or_else(|| self.raw_colormaps.first())?;
        let base = row.saturating_mul(256);
        raw.get(base..base + 256)
    }

    #[inline]
    #[allow(dead_code)] // Used by focused tests; callers index `pal_u32` directly.
    pub fn pal_color(&self, index: u8) -> u32 {
        self.pal_u32[index as usize]
    }

    #[inline]
    #[allow(dead_code)] // Used by focused tests; callers select via `row()`.
    pub fn smooth_row(&self, level: u8) -> &[u32; 256] {
        &self.smooth_rows[level as usize]
    }

    /// Select the resolved lighting row for a draw call. Only normal lighting
    /// may use `Smooth`; special rows stay exact.
    #[inline]
    pub fn row(&self, shade: ShadeRow) -> &[u32; 256] {
        match shade {
            ShadeRow::Smooth(level) => self.smooth_row_for_mode(level, self.mode),
            ShadeRow::Fixed(row) => &self.source_rows[(row as usize).min(31)],
            ShadeRow::Invulnerable => &self.invuln_row,
        }
    }

    /// True-Color 256-row table if this instance was built for True-Color.
    #[cfg(test)]
    pub fn truecolor_row(&self, level: u8) -> &[u32; 256] {
        self.truecolor_rows
            .as_ref()
            .map(|rows| &rows[level as usize])
            .unwrap_or(&self.smooth_rows[level as usize])
    }

    /// Select a lighting row from Boom colormap index `cm` (`0` = primary).
    #[inline]
    pub fn row_for_colormap(&self, cm: usize, shade: ShadeRow) -> &[u32; 256] {
        if cm == 0 {
            return self.row(shade);
        }
        match self.extra_colormaps.get(cm - 1) {
            Some(extra) => extra.row(shade, self.mode),
            None => self.row(shade),
        }
    }

    /// Build the per-shade-row base-palette indices for smooth lighting rows,
    /// using the same deterministic resolution as `palette_index_fast`.
    fn build_smooth_index_rows(
        &self,
        smooth_rows: &[[u32; 256]; 256],
    ) -> Box<[[u8; 256]; 256]> {
        let mut rows = vec![[0u8; 256]; 256];
        for (lvl, out_row) in rows.iter_mut().enumerate() {
            let src_row = &smooth_rows[lvl];
            for c in 0..256 {
                out_row[c] = self.palette_index_fast(src_row[c]);
            }
        }
        rows.into_boxed_slice()
            .try_into()
            .expect("smooth index table must have 256 rows")
    }

    #[inline]
    fn primary_index_row(&self, shade: ShadeRow) -> &[u8; 256] {
        match shade {
            ShadeRow::Smooth(level) => {
                if self.mode == LightingMode::TrueColor {
                    // Nugget True-Color embedded index: original colormap row
                    // `k / 8` (rows 248..255 use row 31).
                    return &self.index_source_rows[((level as usize) >> 3).min(31)];
                }
                let rows = self
                    .primary_index_smooth
                    .get_or_init(|| self.build_smooth_index_rows(&self.smooth_rows));
                &rows[level as usize]
            }
            ShadeRow::Fixed(row) => &self.index_source_rows[(row as usize).min(31)],
            ShadeRow::Invulnerable => &self.index_invuln_row,
        }
    }

    #[inline]
    fn extra_index_row<'a>(
        &'a self,
        extra: &'a BoomColorTables,
        shade: ShadeRow,
    ) -> &'a [u8; 256] {
        match shade {
            ShadeRow::Smooth(level) => {
                if self.mode == LightingMode::TrueColor {
                    return &extra.index_source_rows[((level as usize) >> 3).min(31)];
                }
                let rows = extra
                    .index_smooth_rows
                    .get_or_init(|| self.build_smooth_index_rows(&extra.smooth_rows));
                &rows[level as usize]
            }
            ShadeRow::Fixed(row) => &extra.index_source_rows[(row as usize).min(31)],
            ShadeRow::Invulnerable => &extra.index_invuln_row,
        }
    }

    /// Base-palette index for each source palette entry under the selected
    /// colormap/shade pair. Parallels `row_for_colormap`: for exact rows the
    /// index is the raw colormap mapping; for smooth rows it is the nearest
    /// base palette index of the interpolated RGB.
    #[inline(always)]
    pub fn index_row_for_colormap(&self, cm: usize, shade: ShadeRow) -> &[u8; 256] {
        if cm == 0 {
            return self.primary_index_row(shade);
        }
        match self.extra_colormaps.get(cm - 1) {
            Some(extra) => self.extra_index_row(extra, shade),
            None => self.primary_index_row(shade),
        }
    }

    /// Exact base-palette lookup in the open-addressing table.
    #[inline(always)]
    fn lookup_exact_pal(&self, color: u32) -> Option<u8> {
        let mut slot = pal_hash_slot(color);
        loop {
            let key = self.pal_hash_keys[slot];
            if key == color {
                return Some(self.pal_hash_vals[slot]);
            }
            if key == PAL_HASH_EMPTY {
                return None;
            }
            slot = (slot + 1) & (PAL_HASH_SIZE - 1);
        }
    }

    /// Deterministic base-palette index for a framebuffer RGB pixel.
    #[inline]
    #[allow(dead_code)] // Exact reference fallback retained for tests.
    pub fn palette_index(&self, color: u32) -> u8 {
        if let Some(index) = self.lookup_exact_pal(color) {
            return index;
        }
        let mut best = 0usize;
        let mut best_dist = u32::MAX;
        let cr = ((color >> 16) & 0xFF) as i32;
        let cg = ((color >> 8) & 0xFF) as i32;
        let cb = (color & 0xFF) as i32;
        for (idx, &candidate) in self.pal_u32.iter().enumerate() {
            let dr = cr - ((candidate >> 16) & 0xFF) as i32;
            let dg = cg - ((candidate >> 8) & 0xFF) as i32;
            let db = cb - (candidate & 0xFF) as i32;
            let dist = (dr * dr + dg * dg + db * db) as u32;
            if dist < best_dist {
                best_dist = dist;
                best = idx;
                if dist == 0 {
                    break;
                }
            }
        }
        best as u8
    }

    #[inline(always)]
    fn nearest_pal_index_5bit(&self, color: u32) -> u8 {
        let lut = self
            .nearest_pal_5bit
            .get_or_init(|| build_nearest_pal_5bit(&self.pal_u32));
        let r = ((color >> 19) & 0x1F) as usize;
        let g = ((color >> 11) & 0x1F) as usize;
        let b = ((color >> 3) & 0x1F) as usize;
        lut[(r << 10) | (g << 5) | b]
    }

    /// Fast base-palette index for per-pixel Boom translucency. Exact palette
    /// colors still map exactly; smooth/interpolated colors use a lazily
    /// built 5-bit RGB nearest-palette table instead of scanning all 256
    /// entries for every pixel.
    #[inline(always)]
    pub fn palette_index_fast(&self, color: u32) -> u8 {
        if let Some(index) = self.lookup_exact_pal(color) {
            return index;
        }
        self.nearest_pal_index_5bit(color)
    }

    #[inline]
    fn fuzz_shade_with_row(&self, fuzz_row: &[u32; 256], color: u32) -> u32 {
        if let Some(index) = self.lookup_exact_pal(color) {
            return fuzz_row[index as usize];
        }
        if color & 0xFF00_0000 != 0 {
            return color;
        }
        fuzz_row[self.nearest_pal_index_5bit(color) as usize]
    }

    /// Vanilla parity fuzz through exact `COLORMAP[6]`. Base-palette RGB
    /// pixels recover their already-lightened palette index via the exact
    /// palette table; interpolated smooth-row and other 24-bit colors deterministically snap
    /// to the nearest base palette color before indexing `fuzz_row` (the
    /// sampled framebuffer already represents the darkened scene pixel, not
    /// the unlit source index). Colors with nonzero high bits are returned
    /// unchanged.
    #[inline]
    pub fn fuzz_shade(&self, color: u32) -> u32 {
        self.fuzz_shade_with_row(&self.fuzz_row, color)
    }

    /// Boom selected-colormap fuzz (`fullcolormap[6*256 + bg]`).
    #[inline]
    pub fn fuzz_shade_for_colormap(&self, cm: usize, color: u32) -> u32 {
        if cm == 0 {
            return self.fuzz_shade(color);
        }
        let row = self
            .extra_colormaps
            .get(cm - 1)
            .map(|e| &e.fuzz_row)
            .unwrap_or(&self.fuzz_row);
        self.fuzz_shade_with_row(row, color)
    }
}

/// Recolor a source pixel toward `target` while preserving the source's
/// relative brightness (max RGB channel). Keeps STCFN glyph shading/outline
/// intact when the FPS overlay is drawn in a HUD color instead of collapsing
/// every opaque pixel to one solid color.
#[inline]
pub(crate) fn shade_recolor_pixel(target: u32, source: u32) -> u32 {
    let intensity = ((source >> 16) & 0xFF)
        .max((source >> 8) & 0xFF)
        .max(source & 0xFF);
    let scale = |channel: u32| ((channel * intensity + 127) / 255).min(255);
    (scale((target >> 16) & 0xFF) << 16)
        | (scale((target >> 8) & 0xFF) << 8)
        | scale(target & 0xFF)
}

/// Interpolate two packed `0x00RRGGBB` colors component-wise with an 8-bit
/// weight (`w = 0` -> `a`, `w = 256` -> `b`), rounding to nearest.
#[inline]
fn lerp_rgb_u32(a: u32, b: u32, w: u32) -> u32 {
    let inv = 256 - w;
    let r = ((((a >> 16) & 0xFF) * inv + ((b >> 16) & 0xFF) * w + 128) >> 8) & 0xFF;
    let g = ((((a >> 8) & 0xFF) * inv + ((b >> 8) & 0xFF) * w + 128) >> 8) & 0xFF;
    let bl = (((a & 0xFF) * inv + (b & 0xFF) * w + 128) >> 8) & 0xFF;
    (r << 16) | (g << 8) | bl
}

/// Ceiling division for a positive divisor (`ceil(n / d)`).
#[inline]
fn div_ceil_i64(n: i64, d: i64) -> i64 {
    -((-n).div_euclid(d))
}

/// First destination pixel whose center samples virtual coordinate `>= v`.
#[inline]
fn scaled_virtual_start(v: i64, dst_len: usize, virtual_len: usize) -> i64 {
    div_ceil_i64(
        2 * v * dst_len as i64 - virtual_len as i64,
        2 * virtual_len as i64,
    )
}

/// Virtual coordinate sampled by destination pixel `dst` (nearest neighbor, pixel center).
#[inline]
fn sample_virtual(dst: usize, dst_len: usize, virtual_len: usize) -> usize {
    (((2 * dst as i64 + 1) * virtual_len as i64) / (2 * dst_len as i64)) as usize
}

/// Signed variant of `sample_virtual` used to continue the virtual 320x200
/// grid past the 4:3 content edge (widescreen status-bar wings / borders).
#[inline]
fn sample_virtual_i64(rel: i64, dst_len: usize, virtual_len: usize) -> i64 {
    if dst_len == 0 {
        return 0;
    }
    ((2 * rel + 1) * virtual_len as i64).div_euclid(2 * dst_len as i64)
}

/// Native pixel boundary corresponding to a virtual coordinate edge (clamped
/// to the destination length). Shared by UI patch scaling and native viewport
/// rectangles so their pixel boundaries line up exactly.
#[inline]
pub(crate) fn virtual_to_native_boundary(
    virtual_pos: i32,
    dst_len: usize,
    virtual_len: usize,
) -> usize {
    scaled_virtual_start(virtual_pos as i64, dst_len, virtual_len)
        .clamp(0, dst_len as i64) as usize
}

pub(crate) type FillPixelsFn = unsafe fn(&mut [u32], u32);
pub(crate) type CopyPixelsFn = unsafe fn(&mut [u32], &[u32]);
pub(crate) type FillFlat64RowFn = unsafe fn(&mut [u32], &[u32; 64], &[u8]);

pub(crate) unsafe fn fill_pixels_scalar(dst: &mut [u32], color: u32) {
    for slot in dst.iter_mut() {
        *slot = color;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(crate) unsafe fn fill_pixels_sse2(dst: &mut [u32], color: u32) {
    use std::arch::x86_64::*;
    let n = dst.len();
    let ptr = dst.as_mut_ptr();
    let v = _mm_set1_epi32(color as i32);
    let mut i = 0usize;
    while i + 16 <= n {
        _mm_storeu_si128(ptr.add(i) as *mut __m128i, v);
        _mm_storeu_si128(ptr.add(i + 4) as *mut __m128i, v);
        _mm_storeu_si128(ptr.add(i + 8) as *mut __m128i, v);
        _mm_storeu_si128(ptr.add(i + 12) as *mut __m128i, v);
        i += 16;
    }
    while i + 4 <= n {
        _mm_storeu_si128(ptr.add(i) as *mut __m128i, v);
        i += 4;
    }
    while i < n {
        *ptr.add(i) = color;
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
pub(crate) unsafe fn fill_pixels_avx(dst: &mut [u32], color: u32) {
    use std::arch::x86_64::*;
    let n = dst.len();
    let ptr = dst.as_mut_ptr();
    let v = _mm256_set1_epi32(color as i32);
    let mut i = 0usize;
    while i + 32 <= n {
        _mm256_storeu_si256(ptr.add(i) as *mut __m256i, v);
        _mm256_storeu_si256(ptr.add(i + 8) as *mut __m256i, v);
        _mm256_storeu_si256(ptr.add(i + 16) as *mut __m256i, v);
        _mm256_storeu_si256(ptr.add(i + 24) as *mut __m256i, v);
        i += 32;
    }
    while i + 8 <= n {
        _mm256_storeu_si256(ptr.add(i) as *mut __m256i, v);
        i += 8;
    }
    while i < n {
        *ptr.add(i) = color;
        i += 1;
    }
}

pub(crate) unsafe fn copy_pixels_scalar(dst: &mut [u32], src: &[u32]) {
    let n = dst.len().min(src.len());
    debug_assert_eq!(dst.len(), src.len());
    for i in 0..n {
        *dst.get_unchecked_mut(i) = *src.get_unchecked(i);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(crate) unsafe fn copy_pixels_sse2(dst: &mut [u32], src: &[u32]) {
    use std::arch::x86_64::*;
    let n = dst.len().min(src.len());
    debug_assert_eq!(dst.len(), src.len());
    let d = dst.as_mut_ptr();
    let s = src.as_ptr();
    let mut i = 0usize;
    while i + 16 <= n {
        _mm_storeu_si128(d.add(i) as *mut __m128i, _mm_loadu_si128(s.add(i) as *const __m128i));
        _mm_storeu_si128(
            d.add(i + 4) as *mut __m128i,
            _mm_loadu_si128(s.add(i + 4) as *const __m128i),
        );
        _mm_storeu_si128(
            d.add(i + 8) as *mut __m128i,
            _mm_loadu_si128(s.add(i + 8) as *const __m128i),
        );
        _mm_storeu_si128(
            d.add(i + 12) as *mut __m128i,
            _mm_loadu_si128(s.add(i + 12) as *const __m128i),
        );
        i += 16;
    }
    while i + 4 <= n {
        _mm_storeu_si128(d.add(i) as *mut __m128i, _mm_loadu_si128(s.add(i) as *const __m128i));
        i += 4;
    }
    while i < n {
        *d.add(i) = *s.add(i);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
pub(crate) unsafe fn copy_pixels_avx(dst: &mut [u32], src: &[u32]) {
    use std::arch::x86_64::*;
    let n = dst.len().min(src.len());
    debug_assert_eq!(dst.len(), src.len());
    let d = dst.as_mut_ptr();
    let s = src.as_ptr();
    let mut i = 0usize;
    while i + 32 <= n {
        _mm256_storeu_si256(
            d.add(i) as *mut __m256i,
            _mm256_loadu_si256(s.add(i) as *const __m256i),
        );
        _mm256_storeu_si256(
            d.add(i + 8) as *mut __m256i,
            _mm256_loadu_si256(s.add(i + 8) as *const __m256i),
        );
        _mm256_storeu_si256(
            d.add(i + 16) as *mut __m256i,
            _mm256_loadu_si256(s.add(i + 16) as *const __m256i),
        );
        _mm256_storeu_si256(
            d.add(i + 24) as *mut __m256i,
            _mm256_loadu_si256(s.add(i + 24) as *const __m256i),
        );
        i += 32;
    }
    while i + 8 <= n {
        _mm256_storeu_si256(
            d.add(i) as *mut __m256i,
            _mm256_loadu_si256(s.add(i) as *const __m256i),
        );
        i += 8;
    }
    while i < n {
        *d.add(i) = *s.add(i);
        i += 1;
    }
}

pub(crate) unsafe fn fill_flat_64_row_scalar(dst: &mut [u32], src_row: &[u32; 64], xs: &[u8]) {
    let n = dst.len().min(xs.len());
    debug_assert_eq!(dst.len(), xs.len());
    for i in 0..n {
        let idx = (*xs.get_unchecked(i) & 63) as usize;
        *dst.get_unchecked_mut(i) = *src_row.get_unchecked(idx);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
pub(crate) unsafe fn fill_flat_64_row_sse41(dst: &mut [u32], src_row: &[u32; 64], xs: &[u8]) {
    use std::arch::x86_64::*;
    let n = dst.len().min(xs.len());
    debug_assert_eq!(dst.len(), xs.len());
    let ptr = dst.as_mut_ptr();
    let mask = _mm_set1_epi32(63);
    let mut i = 0usize;
    while i + 4 <= n {
        let raw = std::ptr::read_unaligned(xs.as_ptr().add(i) as *const i32);
        let idx = _mm_and_si128(_mm_cvtepu8_epi32(_mm_cvtsi32_si128(raw)), mask);
        let mut lanes = [0i32; 4];
        _mm_storeu_si128(lanes.as_mut_ptr() as *mut __m128i, idx);
        let vals = _mm_setr_epi32(
            *src_row.get_unchecked(lanes[0] as usize) as i32,
            *src_row.get_unchecked(lanes[1] as usize) as i32,
            *src_row.get_unchecked(lanes[2] as usize) as i32,
            *src_row.get_unchecked(lanes[3] as usize) as i32,
        );
        _mm_storeu_si128(ptr.add(i) as *mut __m128i, vals);
        i += 4;
    }
    while i < n {
        let idx = (*xs.get_unchecked(i) & 63) as usize;
        *ptr.add(i) = *src_row.get_unchecked(idx);
        i += 1;
    }
}

/// Parity-tested benchmark alternative to `fill_flat_64_row_avx2_loads`; the
/// dispatch table selects scalar loads because `vpgatherdd` measured slower on
/// the Zen 3 target (see `bench_s13_s14_kernels`).
#[allow(dead_code)]
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn fill_flat_64_row_avx2_gather(
    dst: &mut [u32],
    src_row: &[u32; 64],
    xs: &[u8],
) {
    use std::arch::x86_64::*;
    let n = dst.len().min(xs.len());
    debug_assert_eq!(dst.len(), xs.len());
    let ptr = dst.as_mut_ptr();
    let base = src_row.as_ptr() as *const i32;
    let mask = _mm256_set1_epi32(63);
    let mut i = 0usize;
    while i + 8 <= n {
        let raw = std::ptr::read_unaligned(xs.as_ptr().add(i) as *const i64);
        let idx = _mm256_and_si256(_mm256_cvtepu8_epi32(_mm_cvtsi64_si128(raw)), mask);
        let vals = _mm256_i32gather_epi32::<4>(base, idx);
        _mm256_storeu_si256(ptr.add(i) as *mut __m256i, vals);
        i += 8;
    }
    while i < n {
        let idx = (*xs.get_unchecked(i) & 63) as usize;
        *ptr.add(i) = *src_row.get_unchecked(idx);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(crate) unsafe fn fill_flat_64_row_avx2_loads(
    dst: &mut [u32],
    src_row: &[u32; 64],
    xs: &[u8],
) {
    use std::arch::x86_64::*;
    let n = dst.len().min(xs.len());
    debug_assert_eq!(dst.len(), xs.len());
    let ptr = dst.as_mut_ptr();
    let mask = _mm256_set1_epi32(63);
    let mut i = 0usize;
    while i + 8 <= n {
        let raw = std::ptr::read_unaligned(xs.as_ptr().add(i) as *const i64);
        let idx = _mm256_and_si256(_mm256_cvtepu8_epi32(_mm_cvtsi64_si128(raw)), mask);
        let mut lanes = [0i32; 8];
        _mm256_storeu_si256(lanes.as_mut_ptr() as *mut __m256i, idx);
        let vals = _mm256_setr_epi32(
            *src_row.get_unchecked(lanes[0] as usize) as i32,
            *src_row.get_unchecked(lanes[1] as usize) as i32,
            *src_row.get_unchecked(lanes[2] as usize) as i32,
            *src_row.get_unchecked(lanes[3] as usize) as i32,
            *src_row.get_unchecked(lanes[4] as usize) as i32,
            *src_row.get_unchecked(lanes[5] as usize) as i32,
            *src_row.get_unchecked(lanes[6] as usize) as i32,
            *src_row.get_unchecked(lanes[7] as usize) as i32,
        );
        _mm256_storeu_si256(ptr.add(i) as *mut __m256i, vals);
        i += 8;
    }
    while i < n {
        let idx = (*xs.get_unchecked(i) & 63) as usize;
        *ptr.add(i) = *src_row.get_unchecked(idx);
        i += 1;
    }
}

/// Profiling-only counters for 2D framebuffer operations in one frame.
/// Incremented only while a profiling session enables them on the framebuffer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Framebuffer2dStats {
    pub clears: u64,
    pub patch_blits: u64,
    pub flat_fills: u64,
    pub rect_fills: u64,
}

/// Cached per-canvas virtual-to-native coordinate maps for patch blits.
/// Keyed by canvas rectangle and virtual domain dimensions; contains no
/// palette/color data, so gamma or palette changes never require invalidation.
struct PatchCoordMap {
    canvas: ContentRect,
    virtual_width: usize,
    virtual_height: usize,
    /// Native x span (`0..canvas.width`, relative to `canvas.x`) for each
    /// virtual source column; empty spans are `(a, a)`.
    x_spans: Vec<(usize, usize)>,
    /// Native y boundaries (`0..=virtual_height`, relative to `canvas.y`)
    /// corresponding to each virtual row boundary.
    y_bounds: Vec<usize>,
    /// Sampled virtual row for each native canvas row (`0..canvas.height`).
    y_samples: Vec<usize>,
}

/// Reusable coordinate maps for the 2D framebuffer blitters. Layout keys make
/// invalidation explicit (resize/layout changes rebuild the affected maps).
#[derive(Default)]
struct FramebufferMaps {
    flat_content_key: Option<(usize, usize, FrameLayout)>,
    flat_content_x: Vec<u8>,
    flat_content_y: Vec<u8>,
    flat_grid_key: Option<(usize, usize, FrameLayout)>,
    flat_grid_x: Vec<u8>,
    flat_grid_y: Vec<u8>,
    patch_maps: Vec<PatchCoordMap>,
}

/// 32-bit `0x00RRGGBB` software framebuffer at the full presentation-target
/// resolution. Virtual `320x200` 2D drawing maps onto the centered 4:3
/// `FrameLayout::content` rectangle, never across the full widescreen width.
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    /// Widescreen ON/OFF policy used when deriving the gameplay/automap stage.
    pub widescreen: bool,
    pub pixels: Vec<u32>,
    /// Parallel base-palette index for each `pixels` entry, maintained by the
    /// 3D viewport renderer so Boom translucency can index `TRANMAP` directly
    /// without recovering palette indices from gamma-baked RGB. Only the 3D
    /// viewport region is authoritative; 2D overlays written afterwards do
    /// not need it.
    pub(crate) palette_indices: Vec<u8>,
    profile_2d_enabled: bool,
    profile_2d: Framebuffer2dStats,
    maps: FramebufferMaps,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        Self::with_size(width, height)
    }

    pub fn with_size(width: usize, height: usize) -> Self {
        Self::with_size_and_widescreen(width, height, true)
    }

    pub fn with_size_and_widescreen(width: usize, height: usize, widescreen: bool) -> Self {
        Self {
            width,
            height,
            widescreen,
            pixels: vec![0u32; width * height],
            palette_indices: vec![0u8; width * height],
            profile_2d_enabled: false,
            profile_2d: Framebuffer2dStats::default(),
            maps: FramebufferMaps::default(),
        }
    }

    /// Update the Widescreen ON/OFF layout policy without reallocating pixels.
    /// Derived maps are keyed by `FrameLayout` and rebuild on next use.
    pub fn set_widescreen(&mut self, widescreen: bool) {
        self.widescreen = widescreen;
    }

    fn ensure_flat_content_maps(&mut self, layout: &FrameLayout) {
        let key = (self.width, self.height, *layout);
        if self.maps.flat_content_key == Some(key) {
            return;
        }
        let content = layout.content;
        let mut xs = vec![0u8; self.width];
        for (dx, slot) in xs.iter_mut().enumerate() {
            *slot = sample_virtual_i64(
                dx as i64 - content.x as i64,
                content.width,
                VIRTUAL_WIDTH,
            )
            .rem_euclid(64) as u8;
        }
        let mut ys = vec![0u8; self.height];
        for (dy, slot) in ys.iter_mut().enumerate() {
            *slot = sample_virtual_i64(
                dy as i64 - content.y as i64,
                content.height,
                VIRTUAL_HEIGHT,
            )
            .rem_euclid(64) as u8;
        }
        self.maps.flat_content_x = xs;
        self.maps.flat_content_y = ys;
        self.maps.flat_content_key = Some(key);
    }

    fn ensure_flat_grid_maps(&mut self, layout: &FrameLayout) {
        let key = (self.width, self.height, *layout);
        if self.maps.flat_grid_key == Some(key) {
            return;
        }
        let content = layout.content;
        let target_w = layout.target_width as i64;
        let mut xs = vec![0u8; self.width];
        for (dx, slot) in xs.iter_mut().enumerate() {
            *slot = ((dx as i64 * VIRTUAL_WIDTH as i64).div_euclid(target_w))
                .rem_euclid(64) as u8;
        }
        let mut ys = vec![0u8; self.height];
        for (dy, slot) in ys.iter_mut().enumerate() {
            *slot = ((dy as i64 - content.y as i64) * VIRTUAL_HEIGHT as i64)
                .div_euclid(content.height as i64)
                .rem_euclid(64) as u8;
        }
        self.maps.flat_grid_x = xs;
        self.maps.flat_grid_y = ys;
        self.maps.flat_grid_key = Some(key);
    }

    fn ensure_patch_map(
        &mut self,
        canvas: ContentRect,
        virtual_width: usize,
        virtual_height: usize,
    ) -> usize {
        if let Some(idx) = self.maps.patch_maps.iter().position(|m| {
            m.canvas == canvas
                && m.virtual_width == virtual_width
                && m.virtual_height == virtual_height
        }) {
            return idx;
        }
        if self.maps.patch_maps.len() >= 16 {
            self.maps.patch_maps.clear();
        }
        let mut x_spans = Vec::with_capacity(virtual_width);
        for vx in 0..virtual_width as i64 {
            let a = scaled_virtual_start(vx, canvas.width, virtual_width)
                .clamp(0, canvas.width as i64) as usize;
            let b = scaled_virtual_start(vx + 1, canvas.width, virtual_width)
                .clamp(0, canvas.width as i64) as usize;
            x_spans.push((a, b));
        }
        let mut y_bounds = Vec::with_capacity(virtual_height + 1);
        for vy in 0..=virtual_height as i64 {
            y_bounds.push(
                scaled_virtual_start(vy, canvas.height, virtual_height)
                    .clamp(0, canvas.height as i64) as usize,
            );
        }
        let mut y_samples = Vec::with_capacity(canvas.height);
        for rel in 0..canvas.height {
            y_samples.push(sample_virtual(rel, canvas.height, virtual_height));
        }
        let idx = self.maps.patch_maps.len();
        self.maps.patch_maps.push(PatchCoordMap {
            canvas,
            virtual_width,
            virtual_height,
            x_spans,
            y_bounds,
            y_samples,
        });
        idx
    }

    /// Enable/disable profiling-only 2D operation counters. Disabled by default.
    pub fn set_2d_profiling(&mut self, enabled: bool) {
        self.profile_2d_enabled = enabled;
        if !enabled {
            self.profile_2d = Framebuffer2dStats::default();
        }
    }

    /// Read and reset the profiling-only 2D counters accumulated since the last call.
    pub fn take_2d_profile(&mut self) -> Framebuffer2dStats {
        std::mem::take(&mut self.profile_2d)
    }

    /// Layout derived from the framebuffer dimensions and Widescreen policy.
    #[inline]
    pub fn layout(&self) -> FrameLayout {
        FrameLayout::with_widescreen(self.width, self.height, self.widescreen)
    }

    /// Clear the whole target framebuffer to `pal_u32[color]` (2D colors use
    /// the base palette, never a lighting row).
    pub fn clear(&mut self, pal_u32: &[u32; 256], color: u8) {
        if self.profile_2d_enabled {
            self.profile_2d.clears += 1;
        }
        // SAFETY: pure pixel fill over the framebuffer slice.
        unsafe { (simd::dispatch().fill_pixels)(&mut self.pixels, pal_u32[color as usize]) };
    }

    /// Clear the whole target framebuffer to an already-resolved `0x00RRGGBB`
    /// color.
    #[allow(dead_code)] // Used by wipe/fuzz tests; production clears use pal_u32.
    pub fn clear_u32(&mut self, color: u32) {
        if self.profile_2d_enabled {
            self.profile_2d.clears += 1;
        }
        // SAFETY: pure pixel fill over the framebuffer slice.
        unsafe { (simd::dispatch().fill_pixels)(&mut self.pixels, color) };
    }

    /// Fill a native rectangle with an already-resolved color, clipping to
    /// the framebuffer bounds.
    pub fn fill_rect_u32(&mut self, rect: ContentRect, color: u32) {
        if self.profile_2d_enabled {
            self.profile_2d.rect_fills += 1;
        }
        let x0 = rect.x.min(self.width);
        let x1 = rect.right().min(self.width);
        let y0 = rect.y.min(self.height);
        let y1 = rect.bottom().min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let fill_pixels = simd::dispatch().fill_pixels;
        for y in y0..y1 {
            let row = y * self.width;
            // SAFETY: pure pixel fill over the clipped row span.
            unsafe { fill_pixels(&mut self.pixels[row + x0..row + x1], color) };
        }
    }

    /// Fill `rect` with a resolved color while leaving `skip` untouched.
    /// Used by the gameplay border to avoid filling the viewport that the 3D
    /// renderer clears and draws immediately afterward.
    pub fn fill_rect_u32_skip(&mut self, rect: ContentRect, skip: ContentRect, color: u32) {
        if self.profile_2d_enabled {
            self.profile_2d.rect_fills += 1;
        }
        let x0 = rect.x.min(self.width);
        let x1 = rect.right().min(self.width);
        let y0 = rect.y.min(self.height);
        let y1 = rect.bottom().min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let skip_x0 = skip.x.clamp(x0, x1);
        let skip_x1 = skip.right().clamp(x0, x1);
        let skip_y0 = skip.y.clamp(y0, y1);
        let skip_y1 = skip.bottom().clamp(y0, y1);
        let fill_pixels = simd::dispatch().fill_pixels;
        if skip_x0 >= skip_x1 || skip_y0 >= skip_y1 {
            for y in y0..y1 {
                let row = y * self.width;
                // SAFETY: pure pixel fill over the clipped row span.
                unsafe { fill_pixels(&mut self.pixels[row + x0..row + x1], color) };
            }
            return;
        }
        if skip_x0 == x0 && skip_x1 == x1 && skip_y0 == y0 && skip_y1 == y1 {
            return;
        }
        for y in y0..y1 {
            let row = y * self.width;
            if y < skip_y0 || y >= skip_y1 {
                // SAFETY: pure pixel fill over the clipped row span.
                unsafe { fill_pixels(&mut self.pixels[row + x0..row + x1], color) };
            } else {
                if x0 < skip_x0 {
                    // SAFETY: pure pixel fill over the clipped row span.
                    unsafe { fill_pixels(&mut self.pixels[row + x0..row + skip_x0], color) };
                }
                if skip_x1 < x1 {
                    // SAFETY: pure pixel fill over the clipped row span.
                    unsafe { fill_pixels(&mut self.pixels[row + skip_x1..row + x1], color) };
                }
            }
        }
    }

    #[inline]
    #[allow(dead_code)]
    pub fn set_pixel(&mut self, x: usize, y: usize, color: u32) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = color;
        }
    }

    /// Fill the centered 4:3 content rectangle with a 64x64 flat tiled in the
    /// virtual `320x200` coordinate space. Bars outside `content` are untouched.
    pub fn fill_flat_64(&mut self, pal_u32: &[u32; 256], flat: &[u8; 4096]) {
        let layout = self.layout();
        self.fill_flat_64_in_rect(pal_u32, flat, &layout, layout.content);
    }

    /// Fill a native target rectangle with a 64x64 flat tiled on the virtual
    /// `320x200` grid anchored at `layout.content` (continuing continuously
    /// across the content edges into widescreen wings/stage).
    pub fn fill_flat_64_in_rect(
        &mut self,
        pal_u32: &[u32; 256],
        flat: &[u8; 4096],
        layout: &FrameLayout,
        rect: ContentRect,
    ) {
        if self.profile_2d_enabled {
            self.profile_2d.flat_fills += 1;
        }
        let x0 = rect.x.min(self.width);
        let x1 = rect.right().min(self.width);
        let y0 = rect.y.min(self.height);
        let y1 = rect.bottom().min(self.height);
        if x0 >= x1 || y0 >= y1 || layout.content.width == 0 || layout.content.height == 0 {
            return;
        }
        self.ensure_flat_content_maps(layout);
        let mut resolved = [0u32; 4096];
        for (dst, &src) in resolved.iter_mut().zip(flat.iter()) {
            *dst = pal_u32[src as usize];
        }
        let fb_w = self.width;
        let xs = &self.maps.flat_content_x;
        let ys = &self.maps.flat_content_y;
        let pixels = &mut self.pixels;
        let fill_row = simd::dispatch().fill_flat_64_row;
        for dy in y0..y1 {
            let vy = ys[dy] as usize;
            let src_row: &[u32; 64] = resolved[(vy << 6)..(vy << 6) + 64]
                .try_into()
                .expect("flat row is 64 pixels");
            let row = dy * fb_w;
            let dst = &mut pixels[row + x0..row + x1];
            // SAFETY: dest and x-map cover the same clipped visible span.
            unsafe { fill_row(dst, src_row, &xs[x0..x1]) };
        }
    }

    /// Fill a target-space rectangle with a 64x64 flat tiled on the gameplay
    /// virtual grid: `320` virtual columns span the full target width
    /// (`vx = floor(x*320/W)`) while `200` virtual rows span the centered 4:3
    /// content height anchored at `layout.content.y`
    /// (`vy = floor((y-cy)*200/ch)`), with Euclidean modulo into the 64x64
    /// tile. This mirrors DSDA `V_FillFlat`'s full-screen horizontal ratio and
    /// is shared by the full-width statusbar wings and gameplay border
    /// backdrop.
    pub fn fill_flat_64_virtual_grid(
        &mut self,
        pal_u32: &[u32; 256],
        flat: &[u8; 4096],
        layout: &FrameLayout,
        rect: ContentRect,
    ) {
        if self.profile_2d_enabled {
            self.profile_2d.flat_fills += 1;
        }
        let x0 = rect.x.min(self.width);
        let x1 = rect.right().min(self.width);
        let y0 = rect.y.min(self.height);
        let y1 = rect.bottom().min(self.height);
        let content = layout.content;
        if x0 >= x1
            || y0 >= y1
            || content.width == 0
            || content.height == 0
            || layout.target_width == 0
        {
            return;
        }
        self.ensure_flat_grid_maps(layout);
        let mut resolved = [0u32; 4096];
        for (dst, &src) in resolved.iter_mut().zip(flat.iter()) {
            *dst = pal_u32[src as usize];
        }
        let fb_w = self.width;
        let xs = &self.maps.flat_grid_x;
        let ys = &self.maps.flat_grid_y;
        let pixels = &mut self.pixels;
        let fill_row = simd::dispatch().fill_flat_64_row;
        for dy in y0..y1 {
            let vy = ys[dy] as usize;
            let src_row: &[u32; 64] = resolved[(vy << 6)..(vy << 6) + 64]
                .try_into()
                .expect("flat row is 64 pixels");
            let row = dy * fb_w;
            let dst = &mut pixels[row + x0..row + x1];
            // SAFETY: dest and x-map cover the same clipped visible span.
            unsafe { fill_row(dst, src_row, &xs[x0..x1]) };
        }
    }

    /// Fill `rect` on the gameplay virtual grid while leaving `skip` untouched
    /// (same pixels as `fill_flat_64_virtual_grid` everywhere outside `skip`).
    pub(crate) fn fill_flat_64_virtual_grid_skip(
        &mut self,
        pal_u32: &[u32; 256],
        flat: &[u8; 4096],
        layout: &FrameLayout,
        rect: ContentRect,
        skip: ContentRect,
    ) {
        if self.profile_2d_enabled {
            self.profile_2d.flat_fills += 1;
        }
        let x0 = rect.x.min(self.width);
        let x1 = rect.right().min(self.width);
        let y0 = rect.y.min(self.height);
        let y1 = rect.bottom().min(self.height);
        let content = layout.content;
        if x0 >= x1
            || y0 >= y1
            || content.width == 0
            || content.height == 0
            || layout.target_width == 0
        {
            return;
        }
        let skip_x0 = skip.x.clamp(x0, x1);
        let skip_x1 = skip.right().clamp(x0, x1);
        let skip_y0 = skip.y.clamp(y0, y1);
        let skip_y1 = skip.bottom().clamp(y0, y1);
        let has_skip = skip_x0 < skip_x1 && skip_y0 < skip_y1;
        if has_skip && skip_x0 == x0 && skip_x1 == x1 && skip_y0 == y0 && skip_y1 == y1 {
            return;
        }
        self.ensure_flat_grid_maps(layout);
        let mut resolved = [0u32; 4096];
        for (dst, &src) in resolved.iter_mut().zip(flat.iter()) {
            *dst = pal_u32[src as usize];
        }
        let fb_w = self.width;
        let xs = &self.maps.flat_grid_x;
        let ys = &self.maps.flat_grid_y;
        let pixels = &mut self.pixels;
        let fill_row = simd::dispatch().fill_flat_64_row;
        for dy in y0..y1 {
            let vy = ys[dy] as usize;
            let src_row: &[u32; 64] = resolved[(vy << 6)..(vy << 6) + 64]
                .try_into()
                .expect("flat row is 64 pixels");
            let row = dy * fb_w;
            if !has_skip || dy < skip_y0 || dy >= skip_y1 {
                let dst = &mut pixels[row + x0..row + x1];
                // SAFETY: dest and x-map cover the same clipped visible span.
                unsafe { fill_row(dst, src_row, &xs[x0..x1]) };
            } else {
                if x0 < skip_x0 {
                    let dst = &mut pixels[row + x0..row + skip_x0];
                    // SAFETY: dest and x-map cover the same clipped span.
                    unsafe { fill_row(dst, src_row, &xs[x0..skip_x0]) };
                }
                if skip_x1 < x1 {
                    let dst = &mut pixels[row + skip_x1..row + x1];
                    // SAFETY: dest and x-map cover the same clipped span.
                    unsafe { fill_row(dst, src_row, &xs[skip_x1..x1]) };
                }
            }
        }
    }

    #[inline]
    #[allow(dead_code)] // Kept as the direct reference formula for coordinate maps/tests.
    fn canvas_x_span(
        &self,
        canvas: ContentRect,
        virtual_x: i64,
        virtual_width: usize,
    ) -> Option<(usize, usize)> {
        if canvas.width == 0 || virtual_width == 0 {
            return None;
        }
        let start_rel = scaled_virtual_start(virtual_x, canvas.width, virtual_width);
        let end_rel = scaled_virtual_start(virtual_x + 1, canvas.width, virtual_width);
        let x0 = (canvas.x as i64 + start_rel)
            .max(canvas.x as i64)
            .max(0);
        let x1 = (canvas.x as i64 + end_rel)
            .min(canvas.right() as i64)
            .min(self.width as i64);
        if x1 > x0 {
            Some((x0 as usize, x1 as usize))
        } else {
            None
        }
    }

    #[inline]
    #[allow(dead_code)] // Kept as the direct reference formula for coordinate maps/tests.
    fn canvas_y_span(
        &self,
        canvas: ContentRect,
        virtual_y: i64,
        virtual_h: usize,
        virtual_height: usize,
    ) -> Option<(usize, usize)> {
        if canvas.height == 0 || virtual_height == 0 {
            return None;
        }
        let start_rel = scaled_virtual_start(virtual_y, canvas.height, virtual_height);
        let end_rel = scaled_virtual_start(
            virtual_y + virtual_h as i64,
            canvas.height,
            virtual_height,
        );
        let y0 = (canvas.y as i64 + start_rel)
            .max(canvas.y as i64)
            .max(0);
        let y1 = (canvas.y as i64 + end_rel)
            .min(canvas.bottom() as i64)
            .min(self.height as i64);
        if y1 > y0 {
            Some((y0 as usize, y1 as usize))
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_patch_in_canvas(
        &mut self,
        pal_u32: &[u32; 256],
        x: i32,
        y: i32,
        patch: &[u8],
        flipped: bool,
        canvas: ContentRect,
        virtual_width: usize,
        virtual_height: usize,
        clip: Option<ContentRect>,
        recolor_target: Option<u32>,
    ) {
        if patch.len() < 8 || virtual_width == 0 || virtual_height == 0 {
            return;
        }
        let width = i16::from_le_bytes([patch[0], patch[1]]) as i32;
        let patch_height = i16::from_le_bytes([patch[2], patch[3]]) as i32;
        let left_offset = i16::from_le_bytes([patch[4], patch[5]]) as i32;
        let top_offset = i16::from_le_bytes([patch[6], patch[7]]) as i32;

        if width <= 0 || patch_height <= 0 || canvas.width == 0 || canvas.height == 0 {
            return;
        }
        let (clip_x0, clip_x1, clip_y0, clip_y1) = match clip {
            Some(c) => (
                c.x.min(self.width),
                c.right().min(self.width),
                c.y.min(self.height),
                c.bottom().min(self.height),
            ),
            None => (0, self.width, 0, self.height),
        };
        if clip_x0 >= clip_x1 || clip_y0 >= clip_y1 {
            return;
        }
        if self.profile_2d_enabled {
            self.profile_2d.patch_blits += 1;
        }

        let origin_x = x - left_offset;
        let origin_y = y - top_offset;
        let fb_w = self.width;
        let map_idx = self.ensure_patch_map(canvas, virtual_width, virtual_height);
        let map = &self.maps.patch_maps[map_idx];
        let pixels = &mut self.pixels;
        let vw_limit = virtual_width as i64;
        let vh_limit = virtual_height as i64;

        for col in 0..width {
            let src_col = if flipped {
                (width - 1 - col) as usize
            } else {
                col as usize
            };
            let ofs_pos = 8 + src_col * 4;
            if ofs_pos + 4 > patch.len() {
                break;
            }
            let mut pos = u32::from_le_bytes([
                patch[ofs_pos],
                patch[ofs_pos + 1],
                patch[ofs_pos + 2],
                patch[ofs_pos + 3],
            ]) as usize;

            let sx_v = (origin_x + col) as i64;
            if sx_v < 0 || sx_v >= vw_limit {
                continue;
            }
            let (span_a, span_b) = map.x_spans[sx_v as usize];
            let dst_x0 = (canvas.x + span_a).max(clip_x0);
            let dst_x1 = (canvas.x + span_b).min(clip_x1);
            if dst_x0 >= dst_x1 {
                continue;
            }

            // Walk column posts until 0xFF terminator (with DeePsea tall-patch support).
            let mut prev_top: i32 = -1;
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
                let length = clip_patch_post_length(patch_height, abs_top, raw_length);

                if length > 0 {
                    let top_v = (origin_y + abs_top) as i64;
                    let lo = top_v.max(0);
                    let hi = (top_v + length as i64).min(vh_limit);
                    if lo >= hi {
                        pos = data_start + raw_length + 1;
                        continue;
                    }
                    let dst_y0 = (canvas.y + map.y_bounds[lo as usize]).max(clip_y0);
                    let dst_y1 = (canvas.y + map.y_bounds[hi as usize]).min(clip_y1);
                    if dst_y0 >= dst_y1 {
                        pos = data_start + raw_length + 1;
                        continue;
                    }
                    let span_len = dst_x1 - dst_x0;
                    let mut row_start = dst_y0 * fb_w + dst_x0;
                    let y_sample_start = dst_y0 - canvas.y;
                    let y_sample_end = dst_y1 - canvas.y;
                    if let Some(target) = recolor_target {
                        for sample_idx in y_sample_start..y_sample_end {
                            let src_row = map.y_samples[sample_idx] as i64 - top_v;
                            if (src_row as u64) < length as u64 {
                                let source =
                                    pal_u32[patch[data_start + src_row as usize] as usize];
                                let color = shade_recolor_pixel(target, source);
                                pixels[row_start..row_start + span_len].fill(color);
                            }
                            row_start += fb_w;
                        }
                    } else {
                        for sample_idx in y_sample_start..y_sample_end {
                            let src_row = map.y_samples[sample_idx] as i64 - top_v;
                            if (src_row as u64) < length as u64 {
                                let color =
                                    pal_u32[patch[data_start + src_row as usize] as usize];
                                pixels[row_start..row_start + span_len].fill(color);
                            }
                            row_start += fb_w;
                        }
                    }
                }
                pos = data_start + raw_length + 1;
            }
        }
    }

    /// Draw a virtual `320x200` patch onto an explicit native canvas using the
    /// content pixel scale. Used for HUD messages anchored to the target's
    /// top-left gameplay edge instead of the centered 4:3 `content.x` offset.
    pub fn draw_patch_in_canvas(
        &mut self,
        pal_u32: &[u32; 256],
        x: i32,
        y: i32,
        patch: &[u8],
        canvas: ContentRect,
    ) {
        self.blit_patch_in_canvas(
            pal_u32,
            x,
            y,
            patch,
            false,
            canvas,
            VIRTUAL_WIDTH,
            VIRTUAL_HEIGHT,
            None,
            None,
        );
    }

    /// Draw a virtual `320x200` patch onto an explicit native canvas, recoloring
    /// every opaque pixel toward `pal_u32[color_index]` scaled by the source
    /// pixel brightness (preserving glyph shading/outline) while leaving
    /// transparent pixels untouched. Used for the HUD FPS overlay.
    pub fn draw_patch_in_canvas_colorized(
        &mut self,
        pal_u32: &[u32; 256],
        color_index: u8,
        x: i32,
        y: i32,
        patch: &[u8],
        canvas: ContentRect,
    ) {
        let target = pal_u32[color_index as usize];
        self.blit_patch_in_canvas(
            pal_u32,
            x,
            y,
            patch,
            false,
            canvas,
            VIRTUAL_WIDTH,
            VIRTUAL_HEIGHT,
            None,
            Some(target),
        );
    }

    /// Draw a virtual patch onto an explicit native canvas with a custom
    /// virtual coordinate domain and optional target-space clip rectangle.
    /// Used by the widescreen `ViewBorder` bevels, which map Vanilla's
    /// `320x168` view-area coordinates onto the full-width gameplay stage
    /// (the same grid as `ViewRect`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_patch_on_grid(
        &mut self,
        pal_u32: &[u32; 256],
        x: i32,
        y: i32,
        patch: &[u8],
        flipped: bool,
        canvas: ContentRect,
        virtual_width: usize,
        virtual_height: usize,
        clip: Option<ContentRect>,
    ) {
        self.blit_patch_in_canvas(
            pal_u32,
            x,
            y,
            patch,
            flipped,
            canvas,
            virtual_width,
            virtual_height,
            clip,
            None,
        );
    }

    /// Virtual `V_DrawPatch` (`v_video.c`): draws a patch at virtual `320x200`
    /// coordinates, nearest-neighbor scaled to the centered 4:3 content canvas.
    pub fn draw_patch(&mut self, pal_u32: &[u32; 256], x: i32, y: i32, patch: &[u8]) {
        let canvas = self.layout().content;
        self.blit_patch_in_canvas(
            pal_u32,
            x,
            y,
            patch,
            false,
            canvas,
            VIRTUAL_WIDTH,
            VIRTUAL_HEIGHT,
            None,
            None,
        );
    }

    /// Virtual `V_DrawPatchFlipped` (`v_video.c:270-328`), horizontally mirrored
    /// and scaled to the centered 4:3 content canvas.
    pub fn draw_patch_flipped(&mut self, pal_u32: &[u32; 256], x: i32, y: i32, patch: &[u8]) {
        let canvas = self.layout().content;
        self.blit_patch_in_canvas(
            pal_u32,
            x,
            y,
            patch,
            true,
            canvas,
            VIRTUAL_WIDTH,
            VIRTUAL_HEIGHT,
            None,
            None,
        );
    }
}

/// Deterministic FNV-1a checksum over a packed framebuffer, used by render
/// equivalence tests and frame-diff harnesses.
#[cfg(test)]
pub(crate) fn framebuffer_checksum(pixels: &[u32]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &px in pixels {
        hash ^= px as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
pub(crate) fn test_two_post_patch(
    width: i32,
    height: i32,
    left_offset: i32,
    top_offset: i32,
    color_a: u8,
    color_b: u8,
) -> Vec<u8> {
    assert!(width > 0 && height >= 2);
    let half = height / 2;
    let rest = height - half;
    let mut patch = vec![0u8; 8 + width as usize * 4];
    patch[0..2].copy_from_slice(&(width as i16).to_le_bytes());
    patch[2..4].copy_from_slice(&(height as i16).to_le_bytes());
    patch[4..6].copy_from_slice(&(left_offset as i16).to_le_bytes());
    patch[6..8].copy_from_slice(&(top_offset as i16).to_le_bytes());
    for col in 0..width as usize {
        let ofs = patch.len() as u32;
        patch[8 + col * 4..8 + col * 4 + 4].copy_from_slice(&ofs.to_le_bytes());
        patch.push(0);
        patch.push(half as u8);
        patch.push(0);
        patch.extend(std::iter::repeat(color_a).take(half as usize));
        patch.push(0);
        patch.push(half as u8);
        patch.push(rest as u8);
        patch.push(0);
        patch.extend(std::iter::repeat(color_b).take(rest as usize));
        patch.push(0);
        patch.push(0xff);
    }
    patch
}

#[cfg(test)]
pub(crate) fn test_solid_patch(
    width: i32,
    height: i32,
    left_offset: i32,
    top_offset: i32,
    color: u8,
) -> Vec<u8> {
    assert!(width > 0 && (1..=255).contains(&height));
    let mut patch = vec![0u8; 8 + width as usize * 4];
    patch[0..2].copy_from_slice(&(width as i16).to_le_bytes());
    patch[2..4].copy_from_slice(&(height as i16).to_le_bytes());
    patch[4..6].copy_from_slice(&(left_offset as i16).to_le_bytes());
    patch[6..8].copy_from_slice(&(top_offset as i16).to_le_bytes());
    for col in 0..width as usize {
        let ofs = patch.len() as u32;
        patch[8 + col * 4..8 + col * 4 + 4].copy_from_slice(&ofs.to_le_bytes());
        patch.push(0); // topdelta
        patch.push(height as u8);
        patch.push(0); // pad
        patch.extend(std::iter::repeat(color).take(height as usize));
        patch.push(0); // pad
        patch.push(0xff);
    }
    patch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_4x3_picks_largest_compatible_resolution() {
        assert_eq!(fit_4x3_framebuffer(1920, 1080), (1440, 1080));
        assert_eq!(fit_4x3_framebuffer(2560, 1440), (1920, 1440));
        assert_eq!(fit_4x3_framebuffer(1366, 768), (1024, 768));
        assert_eq!(fit_4x3_framebuffer(800, 600), (800, 600));
        assert_eq!(fit_4x3_framebuffer(100, 100), (MIN_4X3_WIDTH, MIN_4X3_HEIGHT));
        assert_eq!(fit_4x3_framebuffer(320, 200), (320, 240));
        assert_eq!(MIN_4X3_WIDTH * 3, MIN_4X3_HEIGHT * 4);
    }

    #[test]
    fn frame_layout_centers_exact_4x3_content_rect_across_aspects() {
        let cases = [
            // (W, H, cx, cy, cw, ch)
            (640usize, 480usize, 0usize, 0usize, 640usize, 480usize),
            (1280, 720, 160, 0, 960, 720),
            (1366, 768, 171, 0, 1024, 768),
            (1920, 1080, 240, 0, 1440, 1080),
            (1920, 1200, 160, 0, 1600, 1200),
            (2560, 1080, 560, 0, 1440, 1080),
            (3440, 1440, 760, 0, 1920, 1440),
            (1280, 1024, 0, 32, 1280, 960),
        ];
        for (w, h, cx, cy, cw, ch) in cases {
            let layout = FrameLayout::new(w, h);
            assert_eq!((layout.target_width, layout.target_height), (w, h), "{w}x{h}");
            assert_eq!(
                (
                    layout.content.x,
                    layout.content.y,
                    layout.content.width,
                    layout.content.height
                ),
                (cx, cy, cw, ch),
                "{w}x{h}"
            );
            assert_eq!(layout.content.width * 3, layout.content.height * 4, "{w}x{h}");
            assert_eq!(layout.content.right() + layout.content.x, w, "{w}x{h}");
            assert_eq!(layout.content.bottom() + layout.content.y, h, "{w}x{h}");
            assert_eq!(
                layout.content_is_full_target(),
                (w, h) == (cw, ch),
                "{w}x{h}"
            );
        }

        let wide = FrameLayout::new(1920, 1080);
        assert_eq!(wide.statusbar_top(), 907);
        let stage10 = wide.gameplay_stage(10);
        assert_eq!(
            (stage10.x, stage10.y, stage10.width, stage10.height),
            (0, 0, 1920, 907)
        );
        let stage11 = wide.gameplay_stage(11);
        assert_eq!(
            (stage11.x, stage11.y, stage11.width, stage11.height),
            (0, 0, 1920, 1080)
        );

        let tall = FrameLayout::new(1280, 1024);
        assert_eq!(tall.statusbar_top(), 838);
        let tall_stage = tall.gameplay_stage(10);
        assert_eq!(
            (tall_stage.x, tall_stage.y, tall_stage.width, tall_stage.height),
            (0, 32, 1280, 806)
        );
        let tall_full = tall.gameplay_stage(11);
        assert_eq!(
            (tall_full.x, tall_full.y, tall_full.width, tall_full.height),
            (0, 32, 1280, 960)
        );

        // Screenblocks 3..=9 preserve the Vanilla border layout scaled across
        // the full-width stage (stage height above the statusbar).
        for blocks in 3..=9 {
            let stage = wide.gameplay_stage(blocks);
            assert_eq!(stage.width, 1920);
            assert_eq!(stage.y, 0);
            assert_eq!(stage.height, 907);
        }
    }

    #[test]
    fn virtual_2d_patches_map_into_centered_content_not_full_width() {
        let pal_u32 = test_pal_u32();
        let (fb_w, fb_h) = (1920usize, 1080usize);
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear(&pal_u32, 0);
        let layout = fb.layout();
        let patch = test_solid_patch(3, 4, 0, 0, 9);
        fb.draw_patch(&pal_u32, 10, 20, &patch);
        let x0 = layout.virtual_x_to_target(10);
        let x1 = layout.virtual_x_to_target(13);
        let y0 = layout.virtual_y_to_target(20);
        let y1 = layout.virtual_y_to_target(24);
        assert_eq!((x0, x1), (240 + 45, 240 + 58)); // 10*4.5, 13*4.5 boundaries
        assert!(x0 >= layout.content.x && x1 <= layout.content.right());
        for y in 0..fb_h {
            for x in 0..fb_w {
                let expected = if x >= x0 && x < x1 && y >= y0 && y < y1 {
                    pal_u32[9]
                } else {
                    pal_u32[0]
                };
                assert_eq!(fb.pixels[y * fb_w + x], expected, "pixel ({x},{y})");
            }
        }
        // Side bars receive no patch pixels even for an oversized virtual patch.
        fb.clear(&pal_u32, 0);
        let wide_patch = test_solid_patch(320, 200, 0, 0, 12);
        fb.draw_patch(&pal_u32, 0, 0, &wide_patch);
        for y in 0..fb_h {
            for &x in &[0usize, 239, 1680, 1919] {
                assert_eq!(fb.pixels[y * fb_w + x], pal_u32[0], "bar ({x},{y})");
            }
        }
        assert_eq!(fb.pixels[10 * fb_w + layout.content.x], pal_u32[12]);

        // Flat fills on 4:3 screens stay inside content; bars remain untouched.
        let mut flat_fb = Framebuffer::new(fb_w, fb_h);
        let mut flat = [0u8; 4096];
        flat.fill(42);
        flat_fb.fill_flat_64(&pal_u32, &flat);
        for y in 0..fb_h {
            for x in 0..fb_w {
                let inside = x >= layout.content.x
                    && x < layout.content.right()
                    && y >= layout.content.y
                    && y < layout.content.bottom();
                let expected = if inside { pal_u32[42] } else { 0 };
                assert_eq!(flat_fb.pixels[y * fb_w + x], expected, "pixel ({x},{y})");
            }
        }
    }

    #[test]
    fn virtual_canvas_never_stretches_and_offcanvas_patches_clip() {
        let pal_u32 = test_pal_u32();
        for (fb_w, fb_h) in [(1920usize, 1080usize), (2560, 1080), (1280, 1024)] {
            let mut fb = Framebuffer::new(fb_w, fb_h);
            let layout = fb.layout();
            fb.clear(&pal_u32, 0);
            let left = test_solid_patch(160, 200, 0, 0, 3);
            let right = test_solid_patch(160, 200, 0, 0, 4);
            fb.draw_patch(&pal_u32, 0, 0, &left);
            fb.draw_patch(&pal_u32, 160, 0, &right);
            let mid = layout.virtual_x_to_target(160);
            for y in 0..fb_h {
                for x in 0..fb_w {
                    let inside = x >= layout.content.x
                        && x < layout.content.right()
                        && y >= layout.content.y
                        && y < layout.content.bottom();
                    let expected = if inside {
                        if x < mid {
                            pal_u32[3]
                        } else {
                            pal_u32[4]
                        }
                    } else {
                        pal_u32[0]
                    };
                    assert_eq!(
                        fb.pixels[y * fb_w + x],
                        expected,
                        "{fb_w}x{fb_h} pixel ({x},{y})"
                    );
                }
            }
            assert_eq!(fb.pixels[layout.content.y * fb_w + layout.content.x], pal_u32[3]);
            assert_eq!(
                fb.pixels[(layout.content.bottom() - 1) * fb_w + (layout.content.right() - 1)],
                pal_u32[4]
            );

            // Patches crossing any virtual canvas edge are clipped to content;
            // no pixel may leak into pillarbox or letterbox bars.
            let mut clipped = Framebuffer::new(fb_w, fb_h);
            clipped.clear(&pal_u32, 0);
            let patch = test_solid_patch(40, 40, 0, 0, 7);
            clipped.draw_patch(&pal_u32, -20, -20, &patch);
            clipped.draw_patch(&pal_u32, 300, 180, &patch);
            let mut inside_drawn = false;
            for y in 0..fb_h {
                for x in 0..fb_w {
                    let px = clipped.pixels[y * fb_w + x];
                    let inside = x >= layout.content.x
                        && x < layout.content.right()
                        && y >= layout.content.y
                        && y < layout.content.bottom();
                    if inside {
                        inside_drawn |= px == pal_u32[7];
                    } else {
                        assert_eq!(px, pal_u32[0], "{fb_w}x{fb_h} bar ({x},{y})");
                    }
                }
            }
            assert!(inside_drawn, "{fb_w}x{fb_h} clipped patch must draw inside content");
        }
    }

    #[test]
    fn aspect_ratio_boilerplate_fit_and_resolution_choices() {
        assert_eq!(fit_16x9_framebuffer(1920, 1080), (1920, 1080));
        assert_eq!(fit_16x9_framebuffer(1920, 1040), (1840, 1035));
        assert_eq!(fit_16x9_framebuffer(2560, 1440), (2560, 1440));
        assert_eq!(fit_16x9_framebuffer(100, 100), (640, 360));
        assert_eq!(
            fit_aspect_framebuffer(1366, 768, true, 1920, 1080),
            (1366, 768)
        );
        assert_eq!(
            fit_aspect_framebuffer(1366, 768, false, 1920, 1080),
            (1024, 768)
        );
        // 5:4 / 4:3 displays never widen with Widescreen ON; 5:4 letterboxes
        // the 4:3 frame inside the available area.
        assert_eq!(
            fit_aspect_framebuffer(1280, 1024, true, 1280, 1024),
            (1280, 960)
        );
        assert_eq!(
            fit_aspect_framebuffer(0, 0, true, 1920, 1080),
            (MIN_4X3_WIDTH, MIN_4X3_HEIGHT)
        );

        assert!(resolution_matches_aspect(1440, 1080, false, 1920, 1080));
        assert!(!resolution_matches_aspect(1920, 1080, false, 1920, 1080));
        assert!(resolution_matches_aspect(1920, 1080, true, 1920, 1080));
        assert!(!resolution_matches_aspect(1440, 1080, true, 1920, 1080));
        assert!(resolution_matches_aspect(1440, 1080, true, 1280, 1024));
        assert!(resolution_matches_aspect(1280, 960, true, 1280, 1024));

        let choices_4x3 = resolution_choices(false, 1920, 1080, 1920, 1080);
        assert!(choices_4x3.contains(&(1280, 960)));
        assert!(choices_4x3.contains(&(1440, 1080)));
        assert!(choices_4x3.iter().all(|&(w, h)| w <= 1440 && h <= 1080));
        assert!(choices_4x3
            .iter()
            .all(|&(w, h)| resolution_matches_aspect(w, h, false, 1920, 1080)));

        let choices_16x9 = resolution_choices(true, 1920, 1080, 1920, 1080);
        assert!(!choices_16x9.contains(&(320, 180)));
        assert!(choices_16x9.contains(&(640, 360)));
        assert!(choices_16x9.contains(&(1280, 720)));
        assert!(choices_16x9.contains(&(1920, 1080)));
        assert!(choices_16x9
            .iter()
            .all(|&(w, h)| resolution_matches_aspect(w, h, true, 1920, 1080)));

        // 5:4 display with Widescreen ON exposes only 4:3-safe choices; 5:4
        // itself is never stretched.
        let choices_5x4 = resolution_choices(true, 1280, 1024, 1280, 1024);
        assert!(choices_5x4.contains(&(1280, 960)));
        assert!(!choices_5x4.contains(&(1280, 1024)));
        assert!(choices_5x4
            .iter()
            .all(|&(w, h)| w * 3 == h * 4 && w <= 1280 && h <= 1024));

        // Minimum 16:9 presentation target contains a sane centered 4:3
        // content rectangle (480x360 at x=80).
        let min_16x9 = FrameLayout::new(640, 360);
        assert_eq!(
            (
                min_16x9.content.x,
                min_16x9.content.y,
                min_16x9.content.width,
                min_16x9.content.height
            ),
            (80, 0, 480, 360)
        );

        assert!(resolution_choices(false, 0, 0, 1920, 1080).len() == 1);
    }

    #[test]
    fn resolve_window_size_honors_aspect_resolution_and_fallback() {
        // Auto picks the largest fit for the Widescreen toggle and detected
        // display aspect.
        assert_eq!(
            resolve_window_size(false, 0, 0, 1920, 1080, 1920, 1080),
            (1440, 1080)
        );
        assert_eq!(
            resolve_window_size(true, 0, 0, 1920, 1080, 1920, 1080),
            (1920, 1080)
        );
        assert_eq!(
            resolve_window_size(true, 0, 0, 1280, 1024, 1280, 1024),
            (1280, 960)
        );
        // Explicit valid resolution is honored.
        assert_eq!(
            resolve_window_size(true, 1280, 720, 1920, 1080, 1920, 1080),
            (1280, 720)
        );
        assert_eq!(
            resolve_window_size(false, 1024, 768, 1920, 1080, 1920, 1080),
            (1024, 768)
        );
        // Wrong aspect or too-large resolution falls back to Auto.
        assert_eq!(
            resolve_window_size(false, 1280, 720, 1920, 1080, 1920, 1080),
            (1440, 1080)
        );
        assert_eq!(
            resolve_window_size(false, 1920, 1440, 1920, 1080, 1920, 1080),
            (1440, 1080)
        );
        // 16:9 resolution is rejected on a 5:4 display even with Widescreen ON.
        assert_eq!(
            resolve_window_size(true, 1280, 720, 1280, 1024, 1280, 1024),
            (1280, 960)
        );
        // 16:9 windowed fit is preserved on a 16:9 display whose usable
        // client area is slightly shorter than full height.
        assert_eq!(
            resolve_window_size(true, 0, 0, 1366, 728, 1920, 1080),
            (1294, 728)
        );
    }

    #[test]
    fn window_size_is_full_presentation_target_with_centered_4x3_content() {
        // 16:9, Widescreen OFF, and explicit windowed resolutions all size the
        // full presentation target/framebuffer; only the 4:3 content rect is
        // centered inside it (never a separate whole-game 4:3 allocation).
        let cases = [
            // widescreen, res_w, res_h, avail_w, avail_h, disp_w, disp_h,
            // target, content rect
            (
                false,
                0,
                0,
                1920,
                1080,
                1920,
                1080,
                (1440, 1080),
                (0, 0, 1440, 1080),
            ),
            (
                true,
                0,
                0,
                1920,
                1080,
                1920,
                1080,
                (1920, 1080),
                (240, 0, 1440, 1080),
            ),
            (
                true,
                0,
                0,
                1366,
                768,
                1920,
                1080,
                (1366, 768),
                (171, 0, 1024, 768),
            ),
            (
                true,
                1280,
                720,
                1920,
                1080,
                1920,
                1080,
                (1280, 720),
                (160, 0, 960, 720),
            ),
            (
                true,
                0,
                0,
                1280,
                1024,
                1280,
                1024,
                (1280, 960),
                (0, 0, 1280, 960),
            ),
            (
                true,
                0,
                0,
                1920,
                1200,
                1920,
                1200,
                (1920, 1200),
                (160, 0, 1600, 1200),
            ),
        ];
        for (widescreen, rw, rh, aw, ah, dw, dh, expected_target, expected_content) in cases {
            let target = resolve_window_size(widescreen, rw, rh, aw, ah, dw, dh);
            assert_eq!(
                target, expected_target,
                "wide={widescreen} in {aw}x{ah} display {dw}x{dh}"
            );
            let layout = FrameLayout::with_widescreen(target.0, target.1, widescreen);
            assert_eq!(
                (layout.target_width, layout.target_height),
                target,
                "wide={widescreen} framebuffer must be 1:1 with target"
            );
            assert_eq!(
                (
                    layout.content.x,
                    layout.content.y,
                    layout.content.width,
                    layout.content.height
                ),
                expected_content,
                "wide={widescreen} content rect in {aw}x{ah}"
            );
        }
    }

    #[test]
    fn full_target_present_is_identity_and_content_matches_contained_4x3() {
        for (target_w, target_h) in [
            (1920usize, 1080usize),
            (1280, 720),
            (1366, 768),
            (1367, 768),
            (1280, 1024),
            (640, 480),
            (2560, 1080),
            (3440, 1440),
        ] {
            let layout = FrameLayout::new(target_w, target_h);
            // Normal frames supply source dimensions equal to the target, so
            // PresentFit::Contain is the full target with no added bars.
            let full = vudu_platform::present::present_rect(
                target_w,
                target_h,
                target_w,
                target_h,
                vudu_platform::PresentFit::Contain,
            )
            .unwrap();
            assert_eq!(
                (full.x, full.y, full.width, full.height),
                (0, 0, target_w, target_h),
                "full-target present at {target_w}x{target_h}"
            );

            // The centered 4:3 content rect is exactly what contained present
            // would compute for a 4:3 source inside the same target.
            assert_eq!(layout.content.width * 3, layout.content.height * 4);
            let contained = vudu_platform::present::present_rect(
                layout.content.width,
                layout.content.height,
                target_w,
                target_h,
                vudu_platform::PresentFit::Contain,
            )
            .unwrap();
            assert_eq!(
                (
                    contained.x,
                    contained.y,
                    contained.width,
                    contained.height
                ),
                (
                    layout.content.x,
                    layout.content.y,
                    layout.content.width,
                    layout.content.height
                ),
                "content rect at {target_w}x{target_h}"
            );
        }
        // Tiny targets still fall back to an exact 4:3 content minimum.
        for (w, h) in [(100usize, 100usize), (320, 200)] {
            let layout = FrameLayout::new(w, h);
            assert_eq!(
                (layout.content.width, layout.content.height),
                (MIN_4X3_WIDTH, MIN_4X3_HEIGHT)
            );
            assert_eq!(layout.content.width * 3, layout.content.height * 4);
        }
    }

    #[test]
    fn virtual_span_partitions_destination_pixels() {
        for (dst, src) in [(320usize, 320usize), (640, 320), (1440, 320), (1024, 320)] {
            let mut covered = 0usize;
            for v in 0..src as i64 {
                let a = scaled_virtual_start(v, dst, src).max(0);
                let b = scaled_virtual_start(v + 1, dst, src).min(dst as i64);
                if b > a {
                    for x in a as usize..b as usize {
                        assert_eq!(sample_virtual(x, dst, src), v as usize);
                    }
                    covered += (b - a) as usize;
                }
            }
            assert_eq!(covered, dst);
        }
    }

    #[test]
    fn virtual_boundaries_are_monotonic_and_cover_native_edges() {
        for (w, h) in [
            (VIRTUAL_WIDTH, VIRTUAL_HEIGHT),
            (640, 400),
            (1024, 768),
            (1320, 990),
            (1440, 1080),
            (1920, 1440),
        ] {
            assert_eq!(virtual_to_native_boundary(0, w, VIRTUAL_WIDTH), 0);
            assert_eq!(virtual_to_native_boundary(VIRTUAL_WIDTH as i32, w, VIRTUAL_WIDTH), w);
            assert_eq!(virtual_to_native_boundary(0, h, VIRTUAL_HEIGHT), 0);
            assert_eq!(virtual_to_native_boundary(VIRTUAL_HEIGHT as i32, h, VIRTUAL_HEIGHT), h);
            let mut prev = 0;
            for v in 0..=VIRTUAL_WIDTH as i32 {
                let b = virtual_to_native_boundary(v, w, VIRTUAL_WIDTH);
                assert!(b >= prev && b <= w);
                prev = b;
            }
            assert_eq!(virtual_to_native_boundary(VIRTUAL_VIEW_HEIGHT as i32, h, VIRTUAL_HEIGHT), scaled_virtual_start(VIRTUAL_VIEW_HEIGHT as i64, h, VIRTUAL_HEIGHT) as usize);
        }
    }

    fn test_pal_u32() -> [u32; 256] {
        std::array::from_fn(|i| 0x0001_0000 | ((i as u32) << 8) | (255 - i as u32))
    }

    #[test]
    fn patch_scaling_matches_virtual_boundaries() {
        let pal_u32 = test_pal_u32();
        let fb_w = 1440;
        let fb_h = 1080;
        let mut fb = Framebuffer::new(fb_w, fb_h);
        let patch = test_solid_patch(3, 4, 0, 0, 9);
        fb.draw_patch(&pal_u32, 10, 20, &patch);
        let x0 = virtual_to_native_boundary(10, fb_w, VIRTUAL_WIDTH);
        let x1 = virtual_to_native_boundary(13, fb_w, VIRTUAL_WIDTH);
        let y0 = virtual_to_native_boundary(20, fb_h, VIRTUAL_HEIGHT);
        let y1 = virtual_to_native_boundary(24, fb_h, VIRTUAL_HEIGHT);
        for y in 0..fb_h {
            for x in 0..fb_w {
                let expected = if x >= x0 && x < x1 && y >= y0 && y < y1 {
                    pal_u32[9]
                } else {
                    0
                };
                assert_eq!(fb.pixels[y * fb_w + x], expected, "pixel ({x},{y})");
            }
        }
    }

    #[test]
    fn patch_posts_use_deepsea_cumulative_tops_and_clip_to_height() {
        // Tall 300px patch drawn with a negative virtual y so rows > 254 land
        // inside the 320x200 canvas. Second post has topdelta 50 <= 200, so
        // DeePsea cumulative semantics place it at absolute top 250.
        let mut patch = vec![0u8; 8 + 4];
        patch[0..2].copy_from_slice(&1i16.to_le_bytes());
        patch[2..4].copy_from_slice(&300i16.to_le_bytes());
        patch[8..12].copy_from_slice(&12u32.to_le_bytes());
        patch.push(200); // first post top
        patch.push(4); // length
        patch.push(0);
        patch.extend([3u8; 4]);
        patch.push(0);
        patch.push(50); // cumulative delta -> absolute top 250
        patch.push(50); // length clipped to declared height 300
        patch.push(0);
        patch.extend([5u8; 50]);
        patch.push(0);
        patch.push(0xff);

        let pal_u32 = test_pal_u32();
        let mut fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        let layout = fb.layout();
        fb.draw_patch(&pal_u32, 0, -100, &patch);
        let first_y = layout.virtual_y_to_target(100)..layout.virtual_y_to_target(104);
        let second_y =
            layout.virtual_y_to_target(150)..layout.virtual_y_to_target(200).min(fb.height);
        let x = layout.virtual_x_to_target(0);
        for y in 0..fb.height {
            let expected = if first_y.contains(&y) {
                pal_u32[3]
            } else if second_y.contains(&y) {
                pal_u32[5]
            } else {
                0
            };
            assert_eq!(fb.pixels[y * fb.width + x], expected, "row {y}");
        }
    }

    #[test]
    fn patch_posts_clip_to_declared_patch_height() {
        // Header declares 150px, but the post asks for 140..180. Only rows
        // inside the declared patch height may draw.
        let mut patch = vec![0u8; 12];
        patch[0..2].copy_from_slice(&1i16.to_le_bytes());
        patch[2..4].copy_from_slice(&150i16.to_le_bytes());
        patch[8..12].copy_from_slice(&12u32.to_le_bytes());
        patch.push(140);
        patch.push(40);
        patch.push(0);
        patch.extend([4u8; 40]);
        patch.push(0);
        patch.push(0xff);

        let pal_u32 = test_pal_u32();
        let mut fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        let layout = fb.layout();
        fb.draw_patch(&pal_u32, 0, 0, &patch);
        let rows = layout.virtual_y_to_target(140)..layout.virtual_y_to_target(150);
        let x = layout.virtual_x_to_target(0);
        for y in 0..fb.height {
            let expected = if rows.contains(&y) {
                pal_u32[4]
            } else {
                0
            };
            assert_eq!(fb.pixels[y * fb.width + x], expected, "row {y}");
        }
    }

    #[test]
    fn framebuffer_2d_helpers_resolve_palette_colors() {
        let pal_u32 = test_pal_u32();
        let mut fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        fb.clear(&pal_u32, 17);
        assert!(fb.pixels.iter().all(|&p| p == pal_u32[17]));

        let mut flat = [0u8; 4096];
        flat.fill(42);
        let mut flat_fb = Framebuffer::new(VIRTUAL_WIDTH, VIRTUAL_HEIGHT);
        flat_fb.fill_flat_64(&pal_u32, &flat);
        assert!(flat_fb.pixels.iter().all(|&p| p == pal_u32[42]));

        let patch = test_solid_patch(2, 2, 0, 0, 7);
        fb.clear_u32(0);
        fb.draw_patch(&pal_u32, 0, 0, &patch);
        assert!(fb.pixels[..VIRTUAL_WIDTH].iter().take(2).all(|&p| p == pal_u32[7]));
    }

    #[test]
    fn framebuffer_preserves_true_color_32bit_output() {
        let playpal = test_playpal(|i| {
            [
                ((i * 37 + 11) & 0xff) as u8,
                ((i * 91 + 23) & 0xff) as u8,
                ((i * 53 + 47) & 0xff) as u8,
            ]
        });
        let pal = Palette::from_playpal(&playpal);
        let mut colormap = vec![0u8; 34 * 256];
        for row in 0..34 {
            for c in 0..256 {
                colormap[row * 256 + c] = if row < 16 {
                    c as u8
                } else {
                    (c + 128) as u8
                };
            }
        }
        let tables = ColorTables::build(&pal, &colormap, 0);

        let mut unique = std::collections::HashSet::new();
        let mut true_color = None;
        for row in tables.smooth_rows.iter() {
            for &color in row.iter() {
                assert_eq!(
                    color & 0xFF00_0000,
                    0,
                    "framebuffer pixel contract must remain 0x00RRGGBB"
                );
                unique.insert(color);
                if !tables.pal_u32.contains(&color) {
                    true_color.get_or_insert(color);
                }
            }
        }
        let true_color =
            true_color.expect("smooth lighting must produce colors outside the 256-entry palette");
        assert!(
            unique.len() > 256,
            "smooth LUT must produce more than 256 distinct colors, got {}",
            unique.len()
        );

        let mut fb = Framebuffer::new(4, 4);
        fb.set_pixel(1, 2, true_color);
        assert_eq!(fb.pixels[2 * 4 + 1], true_color);
        assert_eq!(fb.pixels.iter().filter(|&&p| p == true_color).count(), 1);
        assert_eq!(true_color >> 24, 0);
        assert_ne!(true_color & 0x00FF_FFFF, 0);

        // The palette-0 present path passes `fb.pixels` directly without an
        // indexed 8-bit remap or a post-process draw.
        assert_eq!(tables.active_palette_index(), 0);
        assert_eq!(fb.pixels[2 * 4 + 1], true_color);
    }

    fn test_playpal(base: impl Fn(usize) -> [u8; 3]) -> Vec<u8> {
        let mut data = vec![0u8; NUM_PALETTES * 768];
        for p in 0..NUM_PALETTES {
            for i in 0..256 {
                let [r, g, b] = base(i);
                let ofs = p * 768 + i * 3;
                data[ofs] = r;
                data[ofs + 1] = g;
                data[ofs + 2] = b;
            }
        }
        data
    }

    #[test]
    fn color_tables_exact_rows_fuzz_and_invuln_follow_colormap() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let mut colormap = vec![0u8; 34 * 256];
        for row in 0..34 {
            for c in 0..256 {
                colormap[row * 256 + c] = ((c * 7 + row * 13) % 256) as u8;
            }
        }
        let pal = Palette::from_playpal(&playpal);
        let tables = ColorTables::build(&pal, &colormap, 0);
        assert_eq!(tables.pal_u32, pal.palettes[0][0]);
        for row in 0..32 {
            for c in 0..256 {
                let expected = pal.palettes[0][0][colormap[row * 256 + c] as usize];
                assert_eq!(tables.source_rows[row][c], expected, "row {row} col {c}");
            }
        }
        assert_eq!(tables.fuzz_row, tables.source_rows[6]);
        for c in 0..256 {
            let expected = pal.palettes[0][0][colormap[32 * 256 + c] as usize];
            assert_eq!(tables.invuln_row[c], expected, "invuln col {c}");
        }
        // Smooth endpoints reproduce the exact first/last source rows.
        assert_eq!(tables.smooth_rows[0], tables.source_rows[0]);
        assert_eq!(tables.smooth_rows[255], tables.source_rows[31]);
        assert_eq!(tables.smooth_row(0), &tables.source_rows[0]);
        assert_eq!(tables.pal_color(42), tables.pal_u32[42]);

        // Selector preserves special rows and exact fixed rows.
        assert_eq!(tables.row(ShadeRow::Fixed(6)), &tables.source_rows[6]);
        assert_eq!(tables.row(ShadeRow::Invulnerable), &tables.invuln_row);
        assert_eq!(tables.row(ShadeRow::Smooth(0)), &tables.smooth_rows[0]);
        assert_eq!(ShadeRow::exact_row(32), ShadeRow::Invulnerable);
        assert_eq!(ShadeRow::exact_row(1), ShadeRow::Fixed(1));

        // Reverse palette lookup is deterministic (lowest index on duplicate
        // RGB) and safe for colors outside `pal_u32`.
        let color = tables.pal_u32[17];
        let idx = tables
            .pal_u32
            .iter()
            .position(|&c| c == color)
            .unwrap();
        assert_eq!(tables.fuzz_shade(color), tables.fuzz_row[idx]);
        assert_eq!(tables.fuzz_shade(0xFFDEADFF), 0xFFDEADFF);
    }

    #[test]
    fn color_tables_smooth_rows_interpolate_rgb_with_rounding() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let mut colormap = vec![0u8; 34 * 256];
        for row in 0..32 {
            for c in 0..256 {
                // Linear in row (0..=255) for every source palette column.
                colormap[row * 256 + c] = (row * 8 + (c % 8)) as u8;
            }
        }
        let pal = Palette::from_playpal(&playpal);
        let tables = ColorTables::build(&pal, &colormap, 0);
        for lvl in 0..=255usize {
            let t = lvl as f64 * 31.0 / 255.0;
            let r0 = t.floor() as usize;
            let r1 = (r0 + 1).min(31);
            let f = t - r0 as f64;
            let w = ((f * 256.0).round() as u32).min(256);
            for c in [0usize, 1, 7, 42, 255] {
                let a = tables.source_rows[r0][c];
                let b = tables.source_rows[r1][c];
                let expect_ch = |shift: u32| {
                    let ac = (a >> shift) & 0xFF;
                    let bc = (b >> shift) & 0xFF;
                    (((ac * (256 - w) + bc * w + 128) >> 8) & 0xFF) << shift
                };
                let expected = expect_ch(16) | expect_ch(8) | expect_ch(0);
                assert_eq!(tables.smooth_rows[lvl][c], expected, "lvl {lvl} col {c}");
            }
        }
        // A specific non-trivial rounding case: level 1 is near source row 0,
        // and source rows 0/1 differ, so the interpolated value must have
        // moved partway by a rounded fixed-point weight.
        let t1: f64 = 31.0 / 255.0;
        let w1 = ((t1 - t1.floor()) * 256.0).round() as u32;
        assert!(w1 > 0 && w1 < 128);
    }

    #[test]
    fn lerp_rgb_row_tier_parity_matches_scalar() {
        use crate::render::simd::{self, SimdDispatch};
        let mut seed = 0x0123_4567_89ab_cdefu64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 32) as u32) & 0x00FF_FFFF
        };
        for level in simd::supported_levels() {
            let d = SimdDispatch::for_level(level);
            for &len in &[0usize, 1, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 31, 32, 33, 64, 256] {
                for &off in &[0usize, 1, 2, 3] {
                    let total = len + off;
                    let mut a = vec![0u32; total];
                    let mut b = vec![0u32; total];
                    for i in 0..total {
                        a[i] = next();
                        b[i] = next();
                    }
                    if off < total {
                        a[off] = 0;
                        b[off] = 0x00FF_FFFF;
                    }
                    if off + 1 < total {
                        a[off + 1] = 0x00FF_FFFF;
                        b[off + 1] = 0;
                    }
                    for &w in &[0u32, 1, 17, 127, 128, 129, 255, 256] {
                        let mut want = vec![0xA5A5_A5A5u32; len];
                        let mut got = vec![0x5A5A_5A5Au32; len];
                        // SAFETY: equal-length slices within allocated ranges.
                        unsafe {
                            lerp_rgb_row_scalar(
                                &a[off..off + len],
                                &b[off..off + len],
                                &mut want,
                                w,
                            );
                            (d.lerp_rgb_row)(
                                &a[off..off + len],
                                &b[off..off + len],
                                &mut got,
                                w,
                            );
                        }
                        assert_eq!(got, want, "level={} len={len} off={off} w={w}", level.name());
                    }
                }
            }
        }
    }

    #[test]
    fn nearest_palette_tier_parity_matches_scalar() {
        use crate::render::simd::{self, SimdDispatch};
        let mut pal_u32 = [0u32; 256];
        for (i, slot) in pal_u32.iter_mut().enumerate() {
            let r = (i * 73 + 11) & 0xFF;
            let g = (i * 151 + 17) & 0xFF;
            let b = (i * 199 + 5) & 0xFF;
            *slot = ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
        }
        // Duplicate values force lowest-index tie breaking.
        pal_u32[255] = pal_u32[0];
        pal_u32[128] = pal_u32[64];
        let packed = PackedPalette::from_pal_u32(&pal_u32);

        let mut scalar_lut = Box::new([0u8; NEAREST_PAL_5BIT_SIZE]);
        // SAFETY: packed palette and LUT sizes match.
        unsafe { build_nearest_pal_5bit_scalar(&packed, &mut scalar_lut) };

        let mut queries = Vec::new();
        for &r in &[0i32, 1, 4, 63, 127, 128, 252, 254, 255] {
            for &g in &[0i32, 4, 127, 128, 255] {
                for &b in &[0i32, 4, 127, 128, 255] {
                    queries.push((r, g, b));
                }
            }
        }
        for i in 0..64usize {
            queries.push((
                ((pal_u32[i] >> 16) & 0xFF) as i32,
                ((pal_u32[i] >> 8) & 0xFF) as i32,
                (pal_u32[i] & 0xFF) as i32,
            ));
        }
        let mut scalar_answers = Vec::with_capacity(queries.len());
        for &(r, g, b) in &queries {
            // SAFETY: query channels are in 0..=255.
            scalar_answers.push(unsafe { nearest_pal_index_scalar(&packed, r, g, b) });
        }

        for level in simd::supported_levels() {
            let d = SimdDispatch::for_level(level);
            let mut lut = Box::new([0u8; NEAREST_PAL_5BIT_SIZE]);
            // SAFETY: packed palette and LUT sizes match.
            unsafe { (d.build_nearest_pal_5bit)(&packed, &mut lut) };
            assert_eq!(&lut[..], &scalar_lut[..], "LUT level={}", level.name());
            for (qi, &(r, g, b)) in queries.iter().enumerate() {
                // SAFETY: query channels are in 0..=255.
                let got = unsafe { (d.nearest_pal_index)(&packed, r, g, b) };
                assert_eq!(
                    got,
                    scalar_answers[qi],
                    "query=({r},{g},{b}) level={}",
                    level.name()
                );
            }
        }
    }

    #[test]
    fn fuzz_shade_covers_smooth_colors_and_nearest_fallback() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let pal = Palette::from_playpal(&playpal);
        let mut colormap = vec![0u8; 34 * 256];
        for row in 0..34 {
            for c in 0..256 {
                colormap[row * 256 + c] = ((c + row * 11) % 256) as u8;
            }
        }
        let tables = ColorTables::build(&pal, &colormap, 0);

        let nearest_index = |color: u32| {
            let mut best = 0usize;
            let mut best_dist = u32::MAX;
            for (idx, &candidate) in tables.pal_u32.iter().enumerate() {
                let dr = ((color >> 16) & 0xFF) as i32 - ((candidate >> 16) & 0xFF) as i32;
                let dg = ((color >> 8) & 0xFF) as i32 - ((candidate >> 8) & 0xFF) as i32;
                let db = (color & 0xFF) as i32 - (candidate & 0xFF) as i32;
                let dist = (dr * dr + dg * dg + db * db) as u32;
                if dist < best_dist {
                    best_dist = dist;
                    best = idx;
                }
            }
            best
        };

        let mut checked = false;
        for lvl in [1usize, 64, 128, 200, 254] {
            for c in 0..256 {
                let color = tables.smooth_rows[lvl][c];
                if tables.pal_u32.contains(&color) {
                    continue;
                }
                // Smooth pixels represent already-lightened scene colors;
                // fuzz snaps them to the nearest palette color, not the
                // original unlit texture index c.
                assert_eq!(
                    tables.fuzz_shade(color),
                    tables.fuzz_row[nearest_index(color)],
                    "lvl {lvl} col {c}"
                );
                checked = true;
                break;
            }
            if checked {
                break;
            }
        }
        assert!(checked, "expected at least one non-base smooth color");

        // Unknown 24-bit colors snap to a deterministic nearest-palette fuzz
        // output; colors with nonzero high bits pass through unchanged.
        let fallback = tables.fuzz_shade(0x00AB_CDEF);
        assert!(tables.fuzz_row.contains(&fallback));
        assert_eq!(tables.fuzz_shade(0xFFDEADFF), 0xFFDEADFF);
    }

    #[test]
    fn palette_selection_switches_exact_rows_at_every_gamma() {
        let mut playpal = vec![0u8; NUM_PALETTES * 768];
        for p in 0..NUM_PALETTES {
            for i in 0..256usize {
                let ofs = p * 768 + i * 3;
                playpal[ofs] = ((i * 37 + p * 23 + p * p * 7) % 256) as u8;
                playpal[ofs + 1] = ((i * 13 + 255 + 512 - p * 31) % 256) as u8;
                playpal[ofs + 2] = ((i * 91 + p * 53 + 17) % 256) as u8;
            }
        }
        let pal = Palette::from_playpal(&playpal);
        let colormap: Vec<u8> = (0..34 * 256).map(|i| ((i * 7 + 13) % 256) as u8).collect();
        for gamma in 0..NUM_GAMMA_LEVELS {
            let mut tables = ColorTables::build(&pal, &colormap, gamma);
            assert_eq!(tables.active_palette_index(), 0);
            assert_eq!(tables.pal_u32, pal.palettes[gamma][0]);
            for palette_idx in 1..NUM_PALETTES {
                assert!(tables.select_palette(&pal, palette_idx));
                assert_eq!(tables.active_palette_index(), palette_idx);
                assert_eq!(tables.pal_u32, pal.palettes[gamma][palette_idx]);
                assert_eq!(
                    tables.base_pal_color(0),
                    pal.palettes[gamma][0][0],
                    "base palette color must stay independent of the active flash"
                );
                let active = &pal.palettes[gamma][palette_idx];
                for row in 0..32 {
                    for c in 0..256 {
                        let mapped = colormap[row * 256 + c] as usize;
                        assert_eq!(
                            tables.source_rows[row][c],
                            active[mapped],
                            "gamma {gamma} palette {palette_idx} row {row} col {c}"
                        );
                        assert_eq!(
                            tables.index_row_for_colormap(0, ShadeRow::Fixed(row as u8))[c],
                            mapped as u8,
                            "exact index row must follow the raw colormap"
                        );
                    }
                }
                for c in 0..256 {
                    assert_eq!(
                        tables.invuln_row[c],
                        active[colormap[32 * 256 + c] as usize]
                    );
                }
                assert_eq!(tables.fuzz_row, tables.source_rows[6]);
                // Smooth lighting interpolates the active flash palette's
                // exact endpoint colors, independent of gamma curvature.
                for lvl in [0usize, 1, 63, 127, 128, 200, 255] {
                    let t = lvl as f64 * 31.0 / 255.0;
                    let r0 = t.floor() as usize;
                    let r1 = (r0 + 1).min(31);
                    let w = (((t - r0 as f64) * 256.0).round() as u32).min(256);
                    for c in [0usize, 1, 37, 128, 255] {
                        let expected = lerp_rgb_u32(
                            tables.source_rows[r0][c],
                            tables.source_rows[r1][c],
                            w,
                        );
                        assert_eq!(
                            tables.smooth_rows[lvl][c], expected,
                            "smooth gamma {gamma} palette {palette_idx} lvl {lvl} col {c}"
                        );
                    }
                }
                let color = active[37];
                let first = active.iter().position(|&c| c == color).unwrap();
                assert_eq!(tables.palette_index(color) as usize, first);
                assert_eq!(tables.fuzz_shade(color), tables.fuzz_row[first]);
                assert!(!tables.select_palette(&pal, palette_idx));
            }
            assert!(tables.select_palette(&pal, 0));
            assert_eq!(tables.active_palette_index(), 0);
            assert_eq!(tables.pal_u32, pal.palettes[gamma][0]);
            assert!(!tables.select_palette(&pal, NUM_PALETTES));
            assert_eq!(tables.active_palette_index(), 0);
        }

        // Cached palette tables survive selection changes but are rebuilt for
        // the new gamma after sync_gamma.
        let mut tables = ColorTables::build(&pal, &colormap, 0);
        assert!(tables.select_palette(&pal, 3));
        assert!(tables.sync_gamma(&pal, &colormap, 2));
        assert_eq!(tables.active_palette_index(), 0);
        assert_eq!(tables.pal_u32, pal.palettes[2][0]);
        assert!(tables.select_palette(&pal, 3));
        assert_eq!(tables.pal_u32, pal.palettes[2][3]);
        for row in 0..32 {
            for c in 0..256 {
                assert_eq!(
                    tables.source_rows[row][c],
                    pal.palettes[2][3][colormap[row * 256 + c] as usize]
                );
            }
        }
    }

    #[test]
    fn color_tables_gamma_is_baked_into_palette_and_rows() {
        let mut playpal = vec![0u8; NUM_PALETTES * 768];
        playpal[0] = 10;
        playpal[1] = 80;
        playpal[2] = 200;
        let pal = Palette::from_playpal(&playpal);
        let colormap: Vec<u8> = (0..34 * 256).map(|i| (i % 256) as u8).collect();
        for g in 0..NUM_GAMMA_LEVELS {
            let tables = ColorTables::build(&pal, &colormap, g);
            let expected = (GAMMATABLE[g][10] as u32) << 16
                | (GAMMATABLE[g][80] as u32) << 8
                | GAMMATABLE[g][200] as u32;
            assert_eq!(tables.pal_u32[0], expected, "gamma {g}");
            assert_eq!(tables.source_rows[0][0], expected, "gamma {g} row 0");
            assert_eq!(tables.invuln_row[0], expected, "gamma {g} invuln");
        }
    }

    #[test]
    fn color_tables_malformed_or_short_colormap_falls_back_to_identity() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let pal = Palette::from_playpal(&playpal);

        // Missing/empty COLORMAP: every row behaves like the old shade() fallback.
        let empty = ColorTables::build(&pal, &[], 0);
        for c in 0..256 {
            assert_eq!(empty.source_rows[0][c], empty.pal_u32[c]);
            assert_eq!(empty.source_rows[31][c], empty.pal_u32[c]);
            assert_eq!(empty.fuzz_row[c], empty.pal_u32[c]);
            assert_eq!(empty.invuln_row[c], empty.pal_u32[c]);
            assert_eq!(empty.smooth_rows[0][c], empty.pal_u32[c]);
            assert_eq!(empty.smooth_rows[255][c], empty.pal_u32[c]);
        }

        // Only part of row 1 is present and row 32 is missing entirely.
        let mut short = vec![0u8; 256 + 5];
        for c in 0..256 {
            short[c] = ((c + 1) % 256) as u8;
        }
        for c in 0..5 {
            short[256 + c] = (c * 17) as u8;
        }
        let partial = ColorTables::build(&pal, &short, 0);
        for c in 0..256 {
            assert_eq!(
                partial.source_rows[0][c],
                partial.pal_u32[((c + 1) % 256) as usize]
            );
        }
        for c in 0..5 {
            assert_eq!(partial.source_rows[1][c], partial.pal_u32[(c * 17) as usize]);
        }
        for c in 5..256 {
            assert_eq!(partial.source_rows[1][c], partial.pal_u32[c]);
        }
        assert_eq!(partial.invuln_row, partial.pal_u32);
        assert_eq!(partial.fuzz_row, partial.pal_u32);
    }

    #[test]
    fn color_tables_sync_gamma_rebuilds_only_on_change() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let pal = Palette::from_playpal(&playpal);
        let colormap: Vec<u8> = (0..34 * 256).map(|i| (i % 256) as u8).collect();
        let mut tables = ColorTables::build(&pal, &colormap, 1);
        assert_eq!(tables.gamma, 1);
        assert!(!tables.sync_gamma(&pal, &colormap, 1));
        assert!(tables.sync_gamma(&pal, &colormap, 3));
        assert_eq!(tables.gamma, 3);
        assert_eq!(tables.pal_u32, pal.palettes[3][0]);
    }

    #[test]
    fn backdrop_flat_selection_matches_mode_and_falls_back_when_missing() {
        assert_eq!(backdrop_flat_name(GameMode::Commercial), "GRNROCK");
        assert_eq!(backdrop_flat_name(GameMode::Doom1), "FLOOR7_2");

        let commercial = [17u8; 4096];
        let doom1 = [34u8; 4096];
        let mut stack = WadStack::new();
        stack.add_single_lump("GRNROCK", commercial.to_vec());
        stack.add_single_lump("FLOOR7_2", doom1.to_vec());
        assert_eq!(
            load_backdrop_flat(&stack, GameMode::Commercial),
            Some(commercial)
        );
        assert_eq!(load_backdrop_flat(&stack, GameMode::Doom1), Some(doom1));

        // Missing or short lumps fall back to None (opaque black wings).
        let mut short = WadStack::new();
        short.add_single_lump("GRNROCK", vec![1u8; 4095]);
        assert_eq!(load_backdrop_flat(&short, GameMode::Commercial), None);
        assert_eq!(load_backdrop_flat(&short, GameMode::Doom1), None);
        assert_eq!(
            load_backdrop_flat(&WadStack::new(), GameMode::Commercial),
            None
        );
    }

    #[test]
    fn palette_flash_keeps_smooth_lighting_interpolated_with_exact_fixed_rows() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let pal = Palette::from_playpal(&playpal);
        let primary: Vec<u8> = (0..34 * 256).map(|i| ((i * 5 + 1) % 256) as u8).collect();
        let extra: Vec<u8> = (0..34 * 256).map(|i| ((i * 11 + 7) % 256) as u8).collect();
        let mut tables = ColorTables::build_with_extra_colormaps(
            &pal,
            &primary,
            std::slice::from_ref(&extra),
            2,
        );
        let levels = [0u8, 1, 7, 8, 63, 127, 128, 200, 255];
        for level in levels {
            let exact = ((level as usize) * 31 + 127) / 255;
            assert_eq!(
                tables.row_for_colormap(0, ShadeRow::Smooth(level)),
                &tables.smooth_rows[level as usize]
            );
            assert_eq!(
                tables.raw_colormap_row(0, ShadeRow::Smooth(level)).unwrap(),
                &primary[exact * 256..exact * 256 + 256]
            );
        }

        assert!(tables.select_palette(&pal, 4));
        for level in levels {
            let exact = ((level as usize) * 31 + 127) / 255;
            let t = level as f64 * 31.0 / 255.0;
            let r0 = t.floor() as usize;
            let r1 = (r0 + 1).min(31);
            let w = (((t - r0 as f64) * 256.0).round() as u32).min(256);
            let smooth = tables.row_for_colormap(0, ShadeRow::Smooth(level));
            assert_eq!(smooth, &tables.smooth_rows[level as usize]);
            let extra_r0 = tables.row_for_colormap(1, ShadeRow::Fixed(r0 as u8));
            let extra_r1 = tables.row_for_colormap(1, ShadeRow::Fixed(r1 as u8));
            let extra_smooth = tables.row_for_colormap(1, ShadeRow::Smooth(level));
            for c in 0..256 {
                assert_eq!(
                    smooth[c],
                    lerp_rgb_u32(tables.source_rows[r0][c], tables.source_rows[r1][c], w)
                );
                assert_eq!(
                    tables.index_row_for_colormap(0, ShadeRow::Smooth(level))[c],
                    tables.palette_index_fast(smooth[c])
                );
                assert_eq!(extra_smooth[c], lerp_rgb_u32(extra_r0[c], extra_r1[c], w));
            }
            assert_eq!(
                tables.raw_colormap_row(0, ShadeRow::Smooth(level)).unwrap(),
                &primary[exact * 256..exact * 256 + 256]
            );
        }
        assert_eq!(
            tables.row_for_colormap(0, ShadeRow::Fixed(3)),
            &tables.source_rows[3]
        );
        assert_eq!(
            tables.row_for_colormap(0, ShadeRow::Invulnerable),
            &tables.invuln_row
        );

        assert!(tables.select_palette(&pal, 0));
        assert_eq!(
            tables.row_for_colormap(0, ShadeRow::Smooth(127)),
            &tables.smooth_rows[127]
        );
    }

    #[test]
    fn palette_selection_rebuilds_boom_custom_colormaps() {
        let playpal = test_playpal(|i| [i as u8, 255 - i as u8, (i * 3 % 256) as u8]);
        let pal = Palette::from_playpal(&playpal);
        let primary: Vec<u8> = (0..34 * 256).map(|i| ((i * 5 + 1) % 256) as u8).collect();
        let extra: Vec<u8> = (0..34 * 256).map(|i| ((i * 11 + 7) % 256) as u8).collect();
        let mut tables =
            ColorTables::build_with_extra_colormaps(&pal, &primary, std::slice::from_ref(&extra), 2);
        assert!(tables.select_palette(&pal, 5));
        let active = &pal.palettes[2][5];
        for row in 0..32usize {
            for c in 0..256 {
                let shaded = extra[row * 256 + c] as usize;
                assert_eq!(
                    tables.row_for_colormap(1, ShadeRow::Fixed(row as u8))[c],
                    active[shaded]
                );
                assert_eq!(
                    tables.index_row_for_colormap(1, ShadeRow::Fixed(row as u8))[c],
                    shaded as u8
                );
            }
            assert_eq!(
                tables.raw_colormap_row(1, ShadeRow::Fixed(row as u8)).unwrap(),
                &extra[row * 256..row * 256 + 256]
            );
        }
        // Missing custom colormap index falls back to the primary tables.
        assert_eq!(
            tables.row_for_colormap(9, ShadeRow::Fixed(3)),
            tables.row(ShadeRow::Fixed(3))
        );
    }

    #[test]
    fn flat_coordinate_maps_match_reference_across_layouts_and_invalidation() {
        let mut flat = [0u8; 4096];
        for (i, slot) in flat.iter_mut().enumerate() {
            *slot = ((i * 73 + (i / 64) * 19) % 251) as u8;
        }
        let mut pal = [0u32; 256];
        for (i, slot) in pal.iter_mut().enumerate() {
            *slot = ((i as u32) << 16) | (((i * 5) as u32 & 0xFF) << 8) | (i as u32 * 11 & 0xFF);
        }
        let sentinel = 0x00DE_ADBEu32;
        let layouts = [
            FrameLayout::new(640, 480),
            FrameLayout::new(640, 360),
            FrameLayout::new(640, 700),
            FrameLayout::new(600, 520),
        ];
        for layout in layouts {
            let w = layout.target_width;
            let h = layout.target_height;
            let content = layout.content;
            // Content-anchored fill, including destination pixels outside the
            // content rectangle (negative virtual offsets entering rem_euclid).
            let mut fb = Framebuffer::new(w, h);
            fb.pixels.fill(sentinel);
            fb.fill_flat_64_in_rect(&pal, &flat, &layout, ContentRect {
                x: 0,
                y: 0,
                width: w,
                height: h,
            });
            let mut expected = vec![sentinel; w * h];
            for y in 0..h {
                let vy = sample_virtual_i64(
                    y as i64 - content.y as i64,
                    content.height,
                    VIRTUAL_HEIGHT,
                )
                .rem_euclid(64) as usize;
                for x in 0..w {
                    let vx = sample_virtual_i64(
                        x as i64 - content.x as i64,
                        content.width,
                        VIRTUAL_WIDTH,
                    )
                    .rem_euclid(64) as usize;
                    expected[y * w + x] = pal[flat[(vy << 6) + vx] as usize];
                }
            }
            assert_eq!(framebuffer_checksum(&fb.pixels), framebuffer_checksum(&expected));

            // Grid fill + skip: stage minus a viewport rectangle.
            let stage = layout.gameplay_stage(8);
            let skip = ContentRect {
                x: content.x + content.width / 8,
                y: (content.y + content.height / 8).min(stage.bottom()),
                width: (content.width / 2).min(w),
                height: (content.height / 3).min(h),
            };
            let mut grid_fb = Framebuffer::new(w, h);
            grid_fb.pixels.fill(sentinel);
            grid_fb.fill_flat_64_virtual_grid(&pal, &flat, &layout, stage);
            let mut grid_expected = vec![sentinel; w * h];
            for y in stage.y..stage.bottom().min(h) {
                let vy = (((y as i64 - content.y as i64) * VIRTUAL_HEIGHT as i64)
                    .div_euclid(content.height as i64))
                .rem_euclid(64) as usize;
                for x in 0..w {
                    let vx = ((x as i64 * VIRTUAL_WIDTH as i64)
                        .div_euclid(layout.target_width as i64))
                    .rem_euclid(64) as usize;
                    grid_expected[y * w + x] = pal[flat[(vy << 6) + vx] as usize];
                }
            }
            assert_eq!(framebuffer_checksum(&grid_fb.pixels), framebuffer_checksum(&grid_expected));

            let mut skip_fb = Framebuffer::new(w, h);
            skip_fb.pixels.fill(sentinel);
            skip_fb.fill_flat_64_virtual_grid_skip(&pal, &flat, &layout, stage, skip);
            let mut skip_expected = grid_expected.clone();
            let sx0 = skip.x.clamp(0, w);
            let sx1 = skip.right().clamp(0, w);
            let sy0 = skip.y.clamp(0, h);
            let sy1 = skip.bottom().clamp(0, h);
            for y in sy0..sy1 {
                for x in sx0..sx1 {
                    skip_expected[y * w + x] = sentinel;
                }
            }
            assert_eq!(framebuffer_checksum(&skip_fb.pixels), framebuffer_checksum(&skip_expected));
        }

        // Cache invalidation: same framebuffer/target size, two custom layouts
        // with different content rectangles and virtual grids.
        let w = 320usize;
        let h = 240usize;
        let layout_a = FrameLayout {
            target_width: w,
            target_height: h,
            widescreen: false,
            content: ContentRect { x: 0, y: 0, width: 300, height: 225 },
        };
        let layout_b = FrameLayout {
            target_width: w,
            target_height: h,
            widescreen: false,
            content: ContentRect { x: 21, y: 13, width: 280, height: 210 },
        };
        let mut fb = Framebuffer::new(w, h);
        for (layout, tag) in [(layout_a, 1u32), (layout_b, 2u32), (layout_a, 3u32)] {
            fb.clear_u32(sentinel);
            let rect = layout.gameplay_stage(8);
            fb.fill_flat_64_virtual_grid(&pal, &flat, &layout, rect);
            let mut check = fb.pixels.clone();
            for y in rect.y..rect.bottom().min(h) {
                for x in rect.x.min(w)..rect.right().min(w) {
                    let vy = (((y as i64 - layout.content.y as i64) * VIRTUAL_HEIGHT as i64)
                        .div_euclid(layout.content.height as i64))
                    .rem_euclid(64) as usize;
                    let vx = ((x as i64 * VIRTUAL_WIDTH as i64)
                        .div_euclid(layout.target_width as i64))
                    .rem_euclid(64) as usize;
                    assert_eq!(
                        check[y * w + x],
                        pal[flat[(vy << 6) + vx] as usize],
                        "cache invalidation tag {tag} at ({x},{y})"
                    );
                    check[y * w + x] = sentinel;
                }
            }
            assert!(check.iter().all(|&p| p == sentinel), "untouched pixels tag {tag}");
        }
    }

    fn reference_blit_patch(
        fb_w: usize,
        fb_h: usize,
        pixels: &mut [u32],
        pal_u32: &[u32; 256],
        x: i32,
        y: i32,
        patch: &[u8],
        flipped: bool,
        canvas: ContentRect,
        virtual_width: usize,
        virtual_height: usize,
        clip: Option<ContentRect>,
        recolor_target: Option<u32>,
    ) {
        if patch.len() < 8 || virtual_width == 0 || virtual_height == 0 {
            return;
        }
        let width = i16::from_le_bytes([patch[0], patch[1]]) as i32;
        let patch_height = i16::from_le_bytes([patch[2], patch[3]]) as i32;
        let left_offset = i16::from_le_bytes([patch[4], patch[5]]) as i32;
        let top_offset = i16::from_le_bytes([patch[6], patch[7]]) as i32;
        if width <= 0 || patch_height <= 0 || canvas.width == 0 || canvas.height == 0 {
            return;
        }
        let (clip_x0, clip_x1, clip_y0, clip_y1) = match clip {
            Some(c) => (
                c.x.min(fb_w),
                c.right().min(fb_w),
                c.y.min(fb_h),
                c.bottom().min(fb_h),
            ),
            None => (0, fb_w, 0, fb_h),
        };
        if clip_x0 >= clip_x1 || clip_y0 >= clip_y1 {
            return;
        }
        let origin_x = x - left_offset;
        let origin_y = y - top_offset;
        for col in 0..width {
            let src_col = if flipped {
                (width - 1 - col) as usize
            } else {
                col as usize
            };
            let ofs_pos = 8 + src_col * 4;
            if ofs_pos + 4 > patch.len() {
                break;
            }
            let mut pos = u32::from_le_bytes([
                patch[ofs_pos],
                patch[ofs_pos + 1],
                patch[ofs_pos + 2],
                patch[ofs_pos + 3],
            ]) as usize;
            let sx_v = (origin_x + col) as i64;
            let start_rel = scaled_virtual_start(sx_v, canvas.width, virtual_width);
            let end_rel = scaled_virtual_start(sx_v + 1, canvas.width, virtual_width);
            let x0 = (canvas.x as i64 + start_rel).max(canvas.x as i64).max(0);
            let x1 = (canvas.x as i64 + end_rel)
                .min(canvas.right() as i64)
                .min(fb_w as i64);
            if x1 <= x0 {
                continue;
            }
            let dst_x0 = (x0 as usize).max(clip_x0);
            let dst_x1 = (x1 as usize).min(clip_x1);
            if dst_x0 >= dst_x1 {
                continue;
            }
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
                let length = clip_patch_post_length(patch_height, abs_top, raw_length);
                if length > 0 {
                    let top_v = (origin_y + abs_top) as i64;
                    let start_rel = scaled_virtual_start(top_v, canvas.height, virtual_height);
                    let end_rel = scaled_virtual_start(
                        top_v + length as i64,
                        canvas.height,
                        virtual_height,
                    );
                    let y0 = (canvas.y as i64 + start_rel)
                        .max(canvas.y as i64)
                        .max(0);
                    let y1 = (canvas.y as i64 + end_rel)
                        .min(canvas.bottom() as i64)
                        .min(fb_h as i64);
                    if y1 > y0 {
                        let dst_y0 = (y0 as usize).max(clip_y0);
                        let dst_y1 = (y1 as usize).min(clip_y1);
                        for dy in dst_y0..dst_y1 {
                            let src_row =
                                sample_virtual(dy - canvas.y, canvas.height, virtual_height)
                                    as i64
                                    - top_v;
                            if src_row < 0 || src_row >= length as i64 {
                                continue;
                            }
                            let source =
                                pal_u32[patch[data_start + src_row as usize] as usize];
                            let color = match recolor_target {
                                Some(target) => shade_recolor_pixel(target, source),
                                None => source,
                            };
                            let row_start = dy * fb_w;
                            pixels[row_start + dst_x0..row_start + dst_x1].fill(color);
                        }
                    }
                }
                pos = data_start + raw_length + 1;
            }
        }
    }

    #[test]
    fn patch_coordinate_maps_match_reference_and_invalidate() {
        let mut flat = [0u8; 4096];
        for (i, slot) in flat.iter_mut().enumerate() {
            *slot = ((i * 29 + 3) % 253) as u8;
        }
        let mut pal = [0u32; 256];
        for (i, slot) in pal.iter_mut().enumerate() {
            *slot = ((i as u32) << 16)
                | (((i * 7) as u32 & 0xFF) << 8)
                | (i as u32 * 17 & 0xFF);
        }
        let solid = test_solid_patch(5, 4, 2, 1, 7);
        let two_post = test_two_post_patch(4, 6, 1, 2, 9, 11);
        let fb_w = 640usize;
        let fb_h = 480usize;
        let full = FrameLayout::new(fb_w, fb_h);
        let wide = FrameLayout::new(640, 360);
        let tall = FrameLayout::new(640, 700);
        let canvases = [
            (full.content, VIRTUAL_WIDTH, VIRTUAL_HEIGHT),
            (wide.content, VIRTUAL_WIDTH, VIRTUAL_HEIGHT),
            (tall.content, VIRTUAL_WIDTH, VIRTUAL_HEIGHT),
            (
                ContentRect { x: 17, y: 9, width: 301, height: 211 },
                VIRTUAL_WIDTH,
                168,
            ),
        ];
        let mut fb = Framebuffer::new(fb_w, fb_h);
        let mut ref_pixels = vec![0x00AB_CDEFu32; fb_w * fb_h];
        fb.pixels.fill(0x00AB_CDEFu32);
        let sentinel = 0x00AB_CDEFu32;
        for (canvas, vw, vh) in canvases {
            for (patch, x, y, flipped, clip, recolor) in [
                (&solid, 0i32, 200i32, false, None, None),
                (&two_post, -3, -4, false, Some(ContentRect {
                    x: 11,
                    y: 7,
                    width: 400,
                    height: 300,
                }), None),
                (&solid, 100, 50, true, None, None),
                (&two_post, 200, 120, false, None, Some(pal[5])),
                (&solid, -50, 80, false, Some(ContentRect {
                    x: 40,
                    y: 30,
                    width: 500,
                    height: 400,
                }), Some(pal[3])),
                (&two_post, 25, 25, true, None, None),
            ] {
                fb.pixels.fill(sentinel);
                ref_pixels.fill(sentinel);
                fb.blit_patch_in_canvas(
                    &pal,
                    x,
                    y,
                    patch,
                    flipped,
                    canvas,
                    vw,
                    vh,
                    clip,
                    recolor,
                );
                reference_blit_patch(
                    fb_w,
                    fb_h,
                    &mut ref_pixels,
                    &pal,
                    x,
                    y,
                    patch,
                    flipped,
                    canvas,
                    vw,
                    vh,
                    clip,
                    recolor,
                );
                assert_eq!(
                    framebuffer_checksum(&fb.pixels),
                    framebuffer_checksum(&ref_pixels),
                    "canvas {:?} vw={vw} vh={vh} pos=({x},{y}) flip={flipped}",
                    canvas
                );
            }
        }
    }

    #[test]
    fn skip_rect_fills_leave_skipped_pixels_untouched() {
        let rect = ContentRect { x: 4, y: 3, width: 20, height: 10 };
        let skip = ContentRect { x: 8, y: 5, width: 6, height: 4 };
        let mut fb = Framebuffer::new(32, 20);
        fb.pixels.fill(0x0011_2233);
        fb.fill_rect_u32_skip(rect, skip, 0x0044_5566);
        for y in 0..fb.height {
            for x in 0..fb.width {
                let in_rect = x >= 4 && x < 24 && y >= 3 && y < 13;
                let in_skip = x >= 8 && x < 14 && y >= 5 && y < 9;
                let expected = if in_rect && !in_skip {
                    0x0044_5566
                } else {
                    0x0011_2233
                };
                assert_eq!(fb.pixels[y * fb.width + x], expected, "({x},{y})");
            }
        }
        // A fully skipped fill must be a no-op.
        let before = fb.pixels.clone();
        fb.fill_rect_u32_skip(rect, rect, 0x0077_8899);
        assert_eq!(fb.pixels, before);
    }

    #[test]
    fn fill_copy_and_flat_row_kernels_match_scalar_across_tiers() {
        use crate::render::simd::{self, SimdDispatch};
        let mut seed = 0xCAFE_BABE_1234_5678u64;
        let mut next_u32 = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 32) as u32
        };
        let lengths = [
            0usize, 1, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 31, 32, 33, 63, 64, 65, 129,
        ];
        for level in simd::supported_levels() {
            let d = SimdDispatch::for_level(level);
            for &len in &lengths {
                for &off in &[0usize, 1, 3, 8] {
                    let total = len + off;
                    // fill_pixels with prefix/suffix guards.
                    let mut want = vec![0xA5A5_5A5Au32; total];
                    let mut got = vec![0xA5A5_5A5Au32; total];
                    let color = next_u32() & 0x00FF_FFFF;
                    // SAFETY: slices stay within allocated vectors.
                    unsafe {
                        fill_pixels_scalar(&mut want[off..off + len], color);
                        (d.fill_pixels)(&mut got[off..off + len], color);
                    }
                    assert_eq!(
                        got, want,
                        "fill level={} len={len} off={off}",
                        level.name()
                    );
                    // copy_pixels with prefix/suffix guards.
                    let src: Vec<u32> = (0..len).map(|_| next_u32()).collect();
                    let mut want = vec![0x1111_1111u32; total];
                    let mut got = vec![0x1111_1111u32; total];
                    // SAFETY: equal-length slices within allocated vectors.
                    unsafe {
                        copy_pixels_scalar(&mut want[off..off + len], &src);
                        (d.copy_pixels)(&mut got[off..off + len], &src);
                    }
                    assert_eq!(
                        got, want,
                        "copy level={} len={len} off={off}",
                        level.name()
                    );
                    // fill_flat_64_row with 64-entry source row and
                    // arbitrary 6-bit x map.
                    let mut src_row = [0u32; 64];
                    for (i, slot) in src_row.iter_mut().enumerate() {
                        *slot = next_u32() ^ (i as u32).wrapping_mul(0x0001_0001);
                    }
                    let mut xs = vec![0u8; len + off];
                    for (i, slot) in xs.iter_mut().enumerate() {
                        *slot = match i % 17 {
                            0 => 0,
                            1 => 63,
                            2 => (i * 3) as u8 & 63,
                            _ => (next_u32() & 63) as u8,
                        };
                    }
                    let mut want = vec![0x3333_3333u32; total];
                    let mut got = vec![0x3333_3333u32; total];
                    // SAFETY: dst and x-map cover equal slices; indices are
                    // masked into the 64-entry source row.
                    unsafe {
                        fill_flat_64_row_scalar(
                            &mut want[off..off + len],
                            &src_row,
                            &xs[off..off + len],
                        );
                        (d.fill_flat_64_row)(
                            &mut got[off..off + len],
                            &src_row,
                            &xs[off..off + len],
                        );
                    }
                    assert_eq!(
                        got, want,
                        "flat row level={} len={len} off={off}",
                        level.name()
                    );
                    #[cfg(target_arch = "x86_64")]
                    if simd::caps().supports(simd::SimdLevel::Avx2) {
                        let mut gather = vec![0x3333_3333u32; total];
                        // SAFETY: dst and x-map cover equal slices; gather
                        // indices stay within the 64-entry source row.
                        unsafe {
                            fill_flat_64_row_avx2_gather(
                                &mut gather[off..off + len],
                                &src_row,
                                &xs[off..off + len],
                            );
                        }
                        assert_eq!(
                            gather, want,
                            "flat row gather level={} len={len} off={off}",
                            level.name()
                        );
                    }
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn bench_s13_s14_kernels() {
        use crate::render::simd::{self, SimdDispatch};
        let levels = simd::supported_levels();

        let mut a = [0u32; 256];
        let mut b = [0u32; 256];
        let mut out = [0u32; 256];
        for i in 0..256usize {
            a[i] = ((i * 73 + 3) as u32 & 0xFF) << 16
                | ((i * 151 + 7) as u32 & 0xFF) << 8
                | (i * 199 + 11) as u32 & 0xFF;
            b[i] = ((255 - i) as u32) << 16
                | ((i * 37 + 19) as u32 & 0xFF) << 8
                | (i * 101 + 23) as u32 & 0xFF;
        }
        let mut line = String::from("lerp_rgb_row ns/px:");
        for &level in &levels {
            let d = SimdDispatch::for_level(level);
            let iters = 20_000usize;
            let mut best = f64::INFINITY;
            for _ in 0..5 {
                let start = std::time::Instant::now();
                for _ in 0..iters {
                    // SAFETY: fixed-size row buffers.
                    unsafe { (d.lerp_rgb_row)(&a, &b, &mut out, 137) };
                    std::hint::black_box(out[0]);
                }
                let ns = start.elapsed().as_nanos() as f64 / (iters * 256) as f64;
                if ns < best {
                    best = ns;
                }
            }
            line.push_str(&format!(" {}={best:.4}", level.name()));
        }
        println!("{line}");

        let mut pal_u32 = [0u32; 256];
        for (i, slot) in pal_u32.iter_mut().enumerate() {
            *slot = (((i * 73 + 11) & 0xFF) as u32) << 16
                | (((i * 151 + 17) & 0xFF) as u32) << 8
                | ((i * 199 + 5) & 0xFF) as u32;
        }
        let packed = PackedPalette::from_pal_u32(&pal_u32);
        let mut line = String::from("nearest_pal_5bit ms:");
        for &level in &levels {
            let d = SimdDispatch::for_level(level);
            let mut lut = Box::new([0u8; NEAREST_PAL_5BIT_SIZE]);
            let mut best = f64::INFINITY;
            for _ in 0..3 {
                let start = std::time::Instant::now();
                // SAFETY: packed palette and LUT sizes match.
                unsafe { (d.build_nearest_pal_5bit)(&packed, &mut lut) };
                std::hint::black_box(lut[0]);
                let ms = start.elapsed().as_secs_f64() * 1e3;
                if ms < best {
                    best = ms;
                }
            }
            line.push_str(&format!(" {}={best:.3}", level.name()));
        }
        println!("{line}");

        let mut playpal = vec![0u8; 256 * 3];
        for i in 0..256usize {
            playpal[i * 3] = ((i * 37 + 11) & 0xFF) as u8;
            playpal[i * 3 + 1] = ((i * 73 + 29) & 0xFF) as u8;
            playpal[i * 3 + 2] = ((i * 151 + 7) & 0xFF) as u8;
        }
        let mut tranmap = vec![0u8; 65536];
        let mut line = String::from("synthesize_tranmap ms:");
        {
            let start = std::time::Instant::now();
            // SAFETY: synthetic palette and 65536-byte output buffer.
            unsafe {
                crate::render::textures::synthesize_boom_tranmap_scalar(
                    &playpal,
                    &mut tranmap,
                )
            };
            std::hint::black_box(tranmap[0]);
            line.push_str(&format!(
                " scalar={:.3}",
                start.elapsed().as_secs_f64() * 1e3
            ));
        }
        #[cfg(target_arch = "x86_64")]
        if simd::caps().supports(simd::SimdLevel::Sse41) {
            let start = std::time::Instant::now();
            // SAFETY: synthetic palette and 65536-byte output buffer.
            unsafe {
                crate::render::textures::synthesize_boom_tranmap_sse41(
                    &playpal,
                    &mut tranmap,
                )
            };
            std::hint::black_box(tranmap[0]);
            line.push_str(&format!(
                " sse41={:.3}",
                start.elapsed().as_secs_f64() * 1e3
            ));
        }
        #[cfg(target_arch = "x86_64")]
        if simd::caps().supports(simd::SimdLevel::Avx2) {
            let start = std::time::Instant::now();
            // SAFETY: synthetic palette and 65536-byte output buffer.
            unsafe {
                crate::render::textures::synthesize_boom_tranmap_avx2(
                    &playpal,
                    &mut tranmap,
                )
            };
            std::hint::black_box(tranmap[0]);
            line.push_str(&format!(
                " avx2={:.3}",
                start.elapsed().as_secs_f64() * 1e3
            ));
        }
        println!("{line}");

        let mut line = String::from("fill_flat_64_row ns/px (3840-row):");
        let mut src_row = [0u32; 64];
        for (i, slot) in src_row.iter_mut().enumerate() {
            *slot = 0x0020_3040 + i as u32 * 0x0001_0101;
        }
        let row_len = 3840usize;
        let xs: Vec<u8> = (0..row_len).map(|i| ((i * 37 + 11) & 63) as u8).collect();
        let mut dst = vec![0u32; row_len];
        for &level in &levels {
            let d = SimdDispatch::for_level(level);
            if level < simd::SimdLevel::Sse41 {
                continue;
            }
            let iters = 4000usize;
            let mut best = f64::INFINITY;
            for _ in 0..5 {
                let start = std::time::Instant::now();
                for _ in 0..iters {
                    // SAFETY: dest and x-map have equal length; indices < 64.
                    unsafe { (d.fill_flat_64_row)(&mut dst, &src_row, &xs) };
                    std::hint::black_box(dst[0]);
                }
                let ns = start.elapsed().as_nanos() as f64 / (iters * row_len) as f64;
                if ns < best {
                    best = ns;
                }
            }
            line.push_str(&format!(" {}={best:.4}", level.name()));
        }
        #[cfg(target_arch = "x86_64")]
        if simd::caps().supports(simd::SimdLevel::Avx2) {
            for (name, f) in [
                (
                    "avx2_loads",
                    fill_flat_64_row_avx2_loads as unsafe fn(&mut [u32], &[u32; 64], &[u8]),
                ),
                (
                    "avx2_gather",
                    fill_flat_64_row_avx2_gather as unsafe fn(&mut [u32], &[u32; 64], &[u8]),
                ),
            ] {
                let iters = 4000usize;
                let mut best = f64::INFINITY;
                for _ in 0..5 {
                    let start = std::time::Instant::now();
                    for _ in 0..iters {
                        // SAFETY: dest and x-map have equal length; indices < 64.
                        unsafe { f(&mut dst, &src_row, &xs) };
                        std::hint::black_box(dst[0]);
                    }
                    let ns = start.elapsed().as_nanos() as f64 / (iters * row_len) as f64;
                    if ns < best {
                        best = ns;
                    }
                }
                line.push_str(&format!(" {name}={best:.4}"));
            }
        }
        println!("{line}");

        let frame_px = 1920usize * 1080;
        let mut frame = vec![0u32; frame_px];
        let mut src_frame = vec![0x0012_3456u32; frame_px];
        let mut line = String::from("fill/copy us per 1080p pass:");
        for &level in &levels {
            let d = SimdDispatch::for_level(level);
            if !matches!(
                level,
                simd::SimdLevel::Scalar
                    | simd::SimdLevel::Sse2
                    | simd::SimdLevel::Avx
                    | simd::SimdLevel::Avx2
            ) {
                continue;
            }
            let iters = 20usize;
            let mut best_fill = f64::INFINITY;
            let mut best_copy = f64::INFINITY;
            for _ in 0..3 {
                let start = std::time::Instant::now();
                for _ in 0..iters {
                    // SAFETY: full framebuffer slice.
                    unsafe { (d.fill_pixels)(&mut frame, 0x0011_2233) };
                }
                std::hint::black_box(frame[0]);
                best_fill = best_fill.min(start.elapsed().as_secs_f64() * 1e6 / iters as f64);
                let start = std::time::Instant::now();
                for _ in 0..iters {
                    // SAFETY: equal-length non-overlapping framebuffer slices.
                    unsafe { (d.copy_pixels)(&mut frame, &src_frame) };
                }
                std::hint::black_box(frame[0]);
                best_copy = best_copy.min(start.elapsed().as_secs_f64() * 1e6 / iters as f64);
            }
            line.push_str(&format!(
                " {}={best_fill:.1}/{best_copy:.1}",
                level.name()
            ));
        }
        println!("{line}");
    }
}