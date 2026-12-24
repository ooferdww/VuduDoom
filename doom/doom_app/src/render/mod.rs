pub mod am_map;
pub mod finale;
pub mod hud;
pub mod interp;
pub mod intermission;
pub mod menu;
pub mod statusbar;
pub mod textures;
pub mod viewport;
pub mod wipe;

use std::sync::OnceLock;

use doom_sim::intermission::GameMode;
use doom_wad::stack::WadStack;

use crate::config::AspectRatio;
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLayout {
    pub target_width: usize,
    pub target_height: usize,
    pub content: ContentRect,
}

impl FrameLayout {
    /// Derive the layout for a presentation target (`W x H`). The target
    /// framebuffer is kept 1:1 with the window/monitor target; the 4:3 content
    /// rectangle is centered inside it (pillarbox or letterbox depending on the
    /// target shape).
    pub fn new(target_width: usize, target_height: usize) -> Self {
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
        }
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
    /// - full target width (full-width gameplay on widescreen targets);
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
        ContentRect {
            x: 0,
            y: self.content.y,
            width: self.target_width,
            height,
        }
    }

    /// Full-width automap viewport above the status-bar band. The vertical
    /// extent matches the gameplay stage (centered 4:3 content height above the
    /// status bar), but the map spans the full presentation target width so it
    /// is never pillarboxed to 4:3. Targets taller than 4:3 keep their top and
    /// bottom letterbox bars outside `content`.
    #[inline]
    pub fn automap_rect(&self) -> ContentRect {
        let y = self.content.y.min(self.target_height);
        let available_h = self.target_height.saturating_sub(y);
        let height = self
            .statusbar_top()
            .saturating_sub(y)
            .min(available_h);
        ContentRect {
            x: 0,
            y,
            width: self.target_width,
            height,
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

/// Largest presentation target for the selected aspect-ratio option.
pub fn fit_aspect_framebuffer(
    avail_width: usize,
    avail_height: usize,
    aspect: AspectRatio,
) -> (usize, usize) {
    match aspect {
        AspectRatio::Ratio4x3 => fit_4x3_framebuffer(avail_width, avail_height),
        AspectRatio::Ratio16x9 => fit_16x9_framebuffer(avail_width, avail_height),
        AspectRatio::SystemNative => {
            if avail_width == 0 || avail_height == 0 {
                (MIN_4X3_WIDTH, MIN_4X3_HEIGHT)
            } else {
                (avail_width, avail_height)
            }
        }
    }
}

/// True when `(width, height)` has the exact aspect ratio (for 4:3 / 16:9).
pub fn resolution_matches_aspect(width: usize, height: usize, aspect: AspectRatio) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    match aspect {
        AspectRatio::Ratio4x3 => width * 3 == height * 4,
        AspectRatio::Ratio16x9 => width * 9 == height * 16,
        AspectRatio::SystemNative => true,
    }
}

/// Resolve the windowed presentation target/client size from the persisted
/// aspect and resolution settings. The selected size is the full presentation
/// target (and therefore the framebuffer size); 4:3 screens/content are
/// centered inside it by `FrameLayout`. `resolution_width == 0` (or an invalid
/// sized entry) selects the largest fit for the aspect inside the available
/// client area.
pub fn resolve_window_size(
    aspect: AspectRatio,
    resolution_width: i32,
    resolution_height: i32,
    avail_width: usize,
    avail_height: usize,
) -> (usize, usize) {
    match aspect {
        AspectRatio::SystemNative => {
            fit_aspect_framebuffer(avail_width, avail_height, AspectRatio::SystemNative)
        }
        _ => {
            if resolution_width > 0 && resolution_height > 0 {
                let w = resolution_width as usize;
                let h = resolution_height as usize;
                if resolution_matches_aspect(w, h, aspect)
                    && w <= avail_width
                    && h <= avail_height
                {
                    return (w, h);
                }
            }
            fit_aspect_framebuffer(avail_width, avail_height, aspect)
        }
    }
}

/// Standard resolution list for an aspect ratio, filtered to the largest
/// presentation target that fits the available client area. Returns actual
/// `(w, h)` entries (the menu prepends its Auto choice); empty for System Native.
pub fn resolution_choices(
    aspect: AspectRatio,
    avail_width: usize,
    avail_height: usize,
) -> Vec<(usize, usize)> {
    if aspect == AspectRatio::SystemNative {
        return Vec::new();
    }
    let max = fit_aspect_framebuffer(avail_width, avail_height, aspect);
    let presets: &[(usize, usize)] = match aspect {
        AspectRatio::Ratio4x3 => &[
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
        ],
        AspectRatio::Ratio16x9 => &[
            (640, 360),
            (960, 540),
            (1280, 720),
            (1600, 900),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
        ],
        AspectRatio::SystemNative => return Vec::new(),
    };
    let mut out = Vec::new();
    if max.0 > 0 && max.1 > 0 && !presets.contains(&max) {
        out.push(max);
    }
    for &(w, h) in presets {
        if w <= max.0
            && h <= max.1
            && resolution_matches_aspect(w, h, aspect)
            && !out.contains(&(w, h))
        {
            out.push((w, h));
        }
    }
    out.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    out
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

/// Per-channel affine tint derived from one gamma-baked `PLAYPAL` flash
/// palette relative to `PLAYPAL[0]`. Coefficients use Q8.8 fixed point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlashTint {
    gain: [i32; 3],
    bias: [i32; 3],
    identity: bool,
}

impl FlashTint {
    pub const IDENTITY: Self = Self {
        gain: [256; 3],
        bias: [0; 3],
        identity: true,
    };

    /// Fit `flash_channel ≈ gain * base_channel + bias` per channel using
    /// least squares over all 256 palette entries.
    fn fit(base: &[u32; 256], flash: &[u32; 256]) -> Self {
        if base == flash {
            return Self::IDENTITY;
        }
        let mut gain = [0i32; 3];
        let mut bias = [0i32; 3];
        for (c, (gain_slot, bias_slot)) in gain.iter_mut().zip(bias.iter_mut()).enumerate() {
            let shift = (2 - c) as u32 * 8;
            let (a, b) = fit_affine_channel(base, flash, shift);
            *gain_slot = (a * 256.0).round().clamp(-4096.0, 4096.0) as i32;
            *bias_slot = (b * 256.0).round().clamp(-1_000_000.0, 1_000_000.0) as i32;
        }
        let identity = gain == [256; 3] && bias == [0; 3];
        Self {
            gain,
            bias,
            identity,
        }
    }

    #[inline]
    pub fn is_identity(&self) -> bool {
        self.identity
    }

    #[inline]
    fn channel(x: u32, gain: i32, bias: i32) -> u32 {
        let v = ((x as i32) * gain + bias + 128) >> 8;
        v.clamp(0, 255) as u32
    }

    /// Apply the tint to a packed `0x00RRGGBB` pixel with isolated channels
    /// and independent saturation to `0..=255`.
    #[inline]
    #[allow(dead_code)] // Reference formula used by flash LUT equivalence tests.
    pub fn apply(&self, pixel: u32) -> u32 {
        if self.identity {
            return pixel;
        }
        let [gr, gg, gb] = self.gain;
        let [br, bg, bb] = self.bias;
        let r = Self::channel((pixel >> 16) & 0xFF, gr, br);
        let g = Self::channel((pixel >> 8) & 0xFF, gg, bg);
        let b = Self::channel(pixel & 0xFF, gb, bb);
        (r << 16) | (g << 8) | b
    }

    /// Precompute the exact per-channel output LUTs (`R<<16`, `G<<8`, `B`) for
    /// this tint. Each entry uses the same integer channel formula as `apply`.
    fn channel_luts(&self) -> [[u32; 256]; 3] {
        let mut luts = [[0u32; 256]; 3];
        if self.identity {
            return luts;
        }
        for x in 0..256u32 {
            luts[0][x as usize] = Self::channel(x, self.gain[0], self.bias[0]) << 16;
            luts[1][x as usize] = Self::channel(x, self.gain[1], self.bias[1]) << 8;
            luts[2][x as usize] = Self::channel(x, self.gain[2], self.bias[2]);
        }
        luts
    }
}

/// Least-squares fit of a single channel: `y ≈ a * x + b`.
fn fit_affine_channel(base: &[u32; 256], flash: &[u32; 256], shift: u32) -> (f64, f64) {
    let n = base.len() as f64;
    let mut sx = 0.0;
    let mut sy = 0.0;
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    for i in 0..base.len() {
        let x = ((base[i] >> shift) & 0xFF) as f64;
        let y = ((flash[i] >> shift) & 0xFF) as f64;
        sx += x;
        sy += y;
        sxx += x * x;
        sxy += x * y;
    }
    let denom = n * sxx - sx * sx;
    if denom.abs() < 1e-9 {
        (0.0, sy / n)
    } else {
        let a = (n * sxy - sx * sy) / denom;
        let b = (sy - a * sx) / n;
        (a, b)
    }
}

/// Gamma-baked lighting tables for one Boom custom colormap.
struct BoomColorTables {
    source_rows: [[u32; 256]; 32],
    smooth_rows: Box<[[u32; 256]; 256]>,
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
    fn build(pal_u32: &[u32; 256], colormap: &[u8]) -> Self {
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
        let mut smooth_vec = vec![[0u32; 256]; 256];
        for (lvl, out_row) in smooth_vec.iter_mut().enumerate() {
            let t = lvl as f64 * 31.0 / 255.0;
            let r0 = t.floor() as usize;
            let r1 = (r0 + 1).min(31);
            let f = t - r0 as f64;
            let w = ((f * 256.0).round() as u32).min(256);
            let a_row = &source_rows[r0];
            let b_row = &source_rows[r1];
            for c in 0..256 {
                out_row[c] = lerp_rgb_u32(a_row[c], b_row[c], w);
            }
        }
        let smooth_rows: Box<[[u32; 256]; 256]> = smooth_vec
            .into_boxed_slice()
            .try_into()
            .expect("smooth lighting table must have 256 rows");
        Self {
            source_rows,
            smooth_rows,
            invuln_row,
            fuzz_row,
            index_source_rows,
            index_invuln_row,
            index_smooth_rows: OnceLock::new(),
        }
    }

    #[inline]
    fn row(&self, shade: ShadeRow) -> &[u32; 256] {
        match shade {
            ShadeRow::Smooth(level) => &self.smooth_rows[level as usize],
            ShadeRow::Fixed(row) => &self.source_rows[(row as usize).min(31)],
            ShadeRow::Invulnerable => &self.invuln_row,
        }
    }
}

const PAL_HASH_SIZE: usize = 1024;
const PAL_HASH_EMPTY: u32 = u32::MAX;
const NEAREST_PAL_5BIT_SIZE: usize = 32 * 32 * 32;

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
    let mut pal_rgb = [(0i32, 0i32, 0i32); 256];
    for (slot, &color) in pal_rgb.iter_mut().zip(pal_u32.iter()) {
        *slot = (
            ((color >> 16) & 0xFF) as i32,
            ((color >> 8) & 0xFF) as i32,
            (color & 0xFF) as i32,
        );
    }
    let mut lut = Box::new([0u8; NEAREST_PAL_5BIT_SIZE]);
    let mut out_idx = 0usize;
    for rb in 0..32i32 {
        let r = (rb << 3) + 4;
        for gb in 0..32i32 {
            let g = (gb << 3) + 4;
            for bb in 0..32i32 {
                let b = (bb << 3) + 4;
                let mut best = 0usize;
                let mut best_dist = u32::MAX;
                for (idx, &(pr, pg, pb)) in pal_rgb.iter().enumerate() {
                    let dr = r - pr;
                    let dg = g - pg;
                    let db = b - pb;
                    let dist = (dr * dr + dg * dg + db * db) as u32;
                    if dist < best_dist {
                        best_dist = dist;
                        best = idx;
                        if dist == 0 {
                            break;
                        }
                    }
                }
                lut[out_idx] = best as u8;
                out_idx += 1;
            }
        }
    }
    lut
}

/// True-color palette/lighting tables built from the loaded `PLAYPAL` and
/// `COLORMAP` lumps. Assets stay 8-bit indexed; these tables resolve an index
/// to a gamma-baked `0x00RRGGBB` pixel.
pub struct ColorTables {
    /// Active gamma level these tables were built for.
    pub gamma: usize,
    /// Gamma-baked `PLAYPAL[0]` (base palette, flash index 0).
    pub pal_u32: [u32; 256],
    /// Exact gamma-baked `COLORMAP` rows 0..=31.
    pub source_rows: [[u32; 256]; 32],
    /// RGB-interpolated 256-row lighting LUT (0 = brightest, 255 = darkest).
    pub smooth_rows: Box<[[u32; 256]; 256]>,
    /// Exact gamma-baked `COLORMAP` row 32 (`INVERSECOLORMAP`).
    pub invuln_row: [u32; 256],
    /// Exact gamma-baked `COLORMAP` row 6 (Vanilla fuzz row).
    pub fuzz_row: [u32; 256],
    /// Base palette index for each primary-colormap exact row entry.
    index_source_rows: [[u8; 256]; 32],
    /// Base palette index for primary `INVERSECOLORMAP` row 32.
    index_invuln_row: [u8; 256],
    /// Lazily resolved nearest base palette indices for the primary smooth
    /// lighting rows, matching `palette_index_fast` on each interpolated RGB.
    primary_index_smooth: OnceLock<Box<[[u8; 256]; 256]>>,
    /// Gamma-aware affine tints for `PLAYPAL` flash palettes 1..14.
    pub flash_tints: [FlashTint; NUM_PALETTES],
    /// Per-channel shifted output LUTs for each flash tint. Entry `c` maps an
    /// 8-bit source channel directly to its already-shifted `0x00RRGGBB` lane,
    /// bit-identical to `FlashTint::apply` but without per-pixel multiply/clamp.
    flash_luts: Vec<[[u32; 256]; 3]>,
    /// Deterministic `pal_u32` -> lowest source index map, used by parity fuzz
    /// and exact translucent destination-index recovery.
    pal_hash_keys: [u32; PAL_HASH_SIZE],
    pal_hash_vals: [u8; PAL_HASH_SIZE],
    /// Lazily built 5-bit-per-channel RGB nearest-palette LUT for smooth
    /// framebuffer colors during Boom translucency.
    nearest_pal_5bit: OnceLock<Box<[u8; NEAREST_PAL_5BIT_SIZE]>>,
    /// Boom custom colormap lighting tables (`colormap` indices `1..`).
    extra_colormaps: Vec<BoomColorTables>,
    /// Raw colormaps in Boom index order: primary `COLORMAP` at 0, then
    /// `C_START`..`C_END` customs. Used for index-space translucency.
    raw_colormaps: Vec<Vec<u8>>,
}

impl ColorTables {
    /// Build all tables for `gamma` from `PLAYPAL` (through `pal`) and the raw
    /// loaded `COLORMAP` lump. Missing/short colormap entries fall back to the
    /// identity mapping (`c -> pal_u32[c]`), matching the old `shade()` safety.
    pub fn build(pal: &Palette, colormap: &[u8], gamma: usize) -> Self {
        Self::build_with_extra_colormaps(pal, colormap, &[], gamma)
    }

    /// Build tables including Boom custom colormaps (`C_START`..`C_END`).
    pub fn build_with_extra_colormaps(
        pal: &Palette,
        colormap: &[u8],
        extra_colormaps: &[Vec<u8>],
        gamma: usize,
    ) -> Self {
        let gamma = gamma.min(NUM_GAMMA_LEVELS - 1);
        let pal_u32 = pal.palettes[gamma][0];
        let primary = BoomColorTables::build(&pal_u32, colormap);
        let extra: Vec<BoomColorTables> = extra_colormaps
            .iter()
            .map(|raw| BoomColorTables::build(&pal_u32, raw))
            .collect();

        // Lowest source index wins when gamma/PLAYPAL produce duplicate RGB
        // values (deterministic parity fallback; see COLOR32_AUDIT.md §6).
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

        let mut flash_tints = [FlashTint::IDENTITY; NUM_PALETTES];
        for (p, slot) in flash_tints.iter_mut().enumerate().skip(1) {
            *slot = FlashTint::fit(&pal.palettes[gamma][0], &pal.palettes[gamma][p]);
        }
        let flash_luts = flash_tints
            .iter()
            .map(|tint| tint.channel_luts())
            .collect();

        let mut raw_colormaps = Vec::with_capacity(1 + extra_colormaps.len());
        raw_colormaps.push(colormap.to_vec());
        raw_colormaps.extend(extra_colormaps.iter().cloned());

        Self {
            gamma,
            pal_u32,
            source_rows: primary.source_rows,
            smooth_rows: primary.smooth_rows,
            invuln_row: primary.invuln_row,
            fuzz_row: primary.fuzz_row,
            index_source_rows: primary.index_source_rows,
            index_invuln_row: primary.index_invuln_row,
            primary_index_smooth: OnceLock::new(),
            flash_tints,
            flash_luts,
            pal_hash_keys,
            pal_hash_vals,
            nearest_pal_5bit: OnceLock::new(),
            extra_colormaps: extra,
            raw_colormaps,
        }
    }

    /// Rebuild the tables only when the gamma level actually changed.
    /// Returns `true` when a rebuild happened.
    pub fn sync_gamma(&mut self, pal: &Palette, colormap: &[u8], gamma: usize) -> bool {
        let gamma = gamma.min(NUM_GAMMA_LEVELS - 1);
        if self.gamma == gamma {
            return false;
        }
        let extras: Vec<Vec<u8>> = self.raw_colormaps.iter().skip(1).cloned().collect();
        *self = Self::build_with_extra_colormaps(pal, colormap, &extras, gamma);
        true
    }

    /// Boom gamma sync preserving custom colormap tables.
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
        *self = Self::build_with_extra_colormaps(pal, colormap, extra_colormaps, gamma);
        true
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
            ShadeRow::Smooth(level) => &self.smooth_rows[level as usize],
            ShadeRow::Fixed(row) => &self.source_rows[(row as usize).min(31)],
            ShadeRow::Invulnerable => &self.invuln_row,
        }
    }

    /// Select a lighting row from Boom colormap index `cm` (`0` = primary).
    #[inline]
    pub fn row_for_colormap(&self, cm: usize, shade: ShadeRow) -> &[u32; 256] {
        if cm == 0 {
            return self.row(shade);
        }
        match self.extra_colormaps.get(cm - 1) {
            Some(extra) => extra.row(shade),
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
    #[inline]
    pub fn index_row_for_colormap(&self, cm: usize, shade: ShadeRow) -> &[u8; 256] {
        if cm == 0 {
            return self.primary_index_row(shade);
        }
        match self.extra_colormaps.get(cm - 1) {
            Some(extra) => self.extra_index_row(extra, shade),
            None => self.primary_index_row(shade),
        }
    }

    /// Raw 256-byte selected-colormap row for index-space translucency.
    #[inline]
    pub fn raw_colormap_row(&self, cm: usize, shade: ShadeRow) -> Option<&[u8]> {
        let row = match shade {
            ShadeRow::Smooth(level) => ((level as usize) * 31 + 127) / 255,
            ShadeRow::Fixed(row) => (row as usize).min(31),
            ShadeRow::Invulnerable => 32,
        };
        let raw = self.raw_colormaps.get(cm).or_else(|| self.raw_colormaps.first())?;
        let base = row.saturating_mul(256);
        raw.get(base..base + 256)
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

    /// Fast base-palette index for per-pixel Boom translucency. Exact palette
    /// colors still map exactly; smooth/interpolated colors use a lazily
    /// built 5-bit RGB nearest-palette table instead of scanning all 256
    /// entries for every pixel.
    #[inline(always)]
    pub fn palette_index_fast(&self, color: u32) -> u8 {
        if let Some(index) = self.lookup_exact_pal(color) {
            return index;
        }
        let lut = self
            .nearest_pal_5bit
            .get_or_init(|| build_nearest_pal_5bit(&self.pal_u32));
        let r = ((color >> 19) & 0x1F) as usize;
        let g = ((color >> 11) & 0x1F) as usize;
        let b = ((color >> 3) & 0x1F) as usize;
        lut[(r << 10) | (g << 5) | b]
    }

    #[inline]
    fn fuzz_shade_with_row(&self, fuzz_row: &[u32; 256], color: u32) -> u32 {
        if let Some(index) = self.lookup_exact_pal(color) {
            return fuzz_row[index as usize];
        }
        if color & 0xFF00_0000 != 0 {
            return color;
        }
        fuzz_row[self.palette_index(color) as usize]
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

    #[inline]
    fn apply_flash_lut(luts: &[[u32; 256]; 3], src: &[u32], out: &mut [u32]) {
        let [rlut, glut, blut] = luts;
        for (dst, &px) in out.iter_mut().zip(src.iter()) {
            *dst = rlut[((px >> 16) & 0xFF) as usize]
                | glut[((px >> 8) & 0xFF) as usize]
                | blut[(px & 0xFF) as usize];
        }
    }

    #[inline]
    fn active_flash_lut(&self, pal_idx: usize) -> Option<&[[u32; 256]; 3]> {
        if pal_idx == 0 {
            return None;
        }
        let tint = self.flash_tints.get(pal_idx)?;
        if tint.is_identity() {
            return None;
        }
        self.flash_luts.get(pal_idx)
    }

    /// Apply the gamma-aware affine flash tint for `pal_idx` into `out`.
    /// Returns `false` (and leaves `out` untouched) for palette 0, out-of-range
    /// palettes, or identity/missing flash palettes.
    pub fn apply_flash(&self, pal_idx: usize, src: &[u32], out: &mut [u32]) -> bool {
        let Some(luts) = self.active_flash_lut(pal_idx) else {
            return false;
        };
        Self::apply_flash_lut(luts, src, out);
        true
    }

    /// Apply the active flash tint only inside an explicit target-space
    /// rectangle `(x0..x1, y0..y1)`. Pixels outside stay at the base palette.
    /// Malformed/short buffers fall back to a full-frame tint like `apply_flash`.
    #[allow(clippy::too_many_arguments)]
    fn apply_flash_region(
        &self,
        pal_idx: usize,
        src: &[u32],
        out: &mut [u32],
        width: usize,
        height: usize,
        x0: usize,
        x1: usize,
        y0: usize,
        y1: usize,
    ) -> bool {
        let Some(luts) = self.active_flash_lut(pal_idx) else {
            return false;
        };
        let Some(total) = width.checked_mul(height) else {
            Self::apply_flash_lut(luts, src, out);
            return true;
        };
        if width == 0
            || height == 0
            || src.len() < total
            || out.len() < total
        {
            // Preserve the original full-tint fallback for malformed/empty/
            // short buffers.
            Self::apply_flash_lut(luts, src, out);
            return true;
        }
        let x0 = x0.min(width);
        let x1 = x1.min(width);
        let y0 = y0.min(height);
        let y1 = y1.min(height);
        let [rlut, glut, blut] = luts;
        for y in 0..height {
            let row = y * width;
            let dst_row = &mut out[row..row + width];
            let src_row = &src[row..row + width];
            if y < y0 || y >= y1 || x0 >= x1 {
                dst_row.copy_from_slice(src_row);
                continue;
            }
            if x0 > 0 {
                dst_row[..x0].copy_from_slice(&src_row[..x0]);
            }
            if x1 < width {
                dst_row[x1..].copy_from_slice(&src_row[x1..]);
            }
            for x in x0..x1 {
                let px = src_row[x];
                dst_row[x] = rlut[((px >> 16) & 0xFF) as usize]
                    | glut[((px >> 8) & 0xFF) as usize]
                    | blut[(px & 0xFF) as usize];
            }
        }
        // Match the old full-frame tint pass for any trailing elements past a
        // valid layout-sized pixel region.
        let min_len = src.len().min(out.len());
        if min_len > total {
            Self::apply_flash_lut(luts, &src[total..min_len], &mut out[total..min_len]);
        }
        true
    }

    /// Like `apply_flash`, but only tints pixels inside the centered 4:3
    /// `layout.content` rectangle. Pixels outside `content` are copied through
    /// untinted.
    #[allow(dead_code)] // Kept for content-only flash regression coverage; automap uses `apply_flash_automap`.
    pub fn apply_flash_content_only(
        &self,
        pal_idx: usize,
        src: &[u32],
        out: &mut [u32],
        layout: FrameLayout,
    ) -> bool {
        let content = layout.content;
        self.apply_flash_region(
            pal_idx,
            src,
            out,
            layout.target_width,
            layout.target_height,
            content.x,
            content.right(),
            content.y,
            content.bottom(),
        )
    }

    /// Automap palette flash: tint the full-width map and statusbar band
    /// (`content.y..content.bottom()` across the entire target width). On
    /// targets taller than 4:3 the top/bottom letterbox bars remain untinted;
    /// 16:9/4:3 automap frames are tinted completely like gameplay.
    pub fn apply_flash_automap(
        &self,
        pal_idx: usize,
        src: &[u32],
        out: &mut [u32],
        layout: FrameLayout,
    ) -> bool {
        let content = layout.content;
        self.apply_flash_region(
            pal_idx,
            src,
            out,
            layout.target_width,
            layout.target_height,
            0,
            layout.target_width,
            content.y,
            content.bottom(),
        )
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
        Self {
            width,
            height,
            pixels: vec![0u32; width * height],
            palette_indices: vec![0u8; width * height],
            profile_2d_enabled: false,
            profile_2d: Framebuffer2dStats::default(),
            maps: FramebufferMaps::default(),
        }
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

    /// Layout derived from the target framebuffer dimensions.
    #[inline]
    pub fn layout(&self) -> FrameLayout {
        FrameLayout::new(self.width, self.height)
    }

    /// Clear the whole target framebuffer to `pal_u32[color]` (2D colors use
    /// the base palette, never a lighting row).
    pub fn clear(&mut self, pal_u32: &[u32; 256], color: u8) {
        if self.profile_2d_enabled {
            self.profile_2d.clears += 1;
        }
        self.pixels.fill(pal_u32[color as usize]);
    }

    /// Clear the whole target framebuffer to an already-resolved `0x00RRGGBB`
    /// color.
    #[allow(dead_code)] // Used by wipe/fuzz tests; production clears use pal_u32.
    pub fn clear_u32(&mut self, color: u32) {
        if self.profile_2d_enabled {
            self.profile_2d.clears += 1;
        }
        self.pixels.fill(color);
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
        for y in y0..y1 {
            let row = y * self.width;
            self.pixels[row + x0..row + x1].fill(color);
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
        if skip_x0 >= skip_x1 || skip_y0 >= skip_y1 {
            for y in y0..y1 {
                let row = y * self.width;
                self.pixels[row + x0..row + x1].fill(color);
            }
            return;
        }
        if skip_x0 == x0 && skip_x1 == x1 && skip_y0 == y0 && skip_y1 == y1 {
            return;
        }
        for y in y0..y1 {
            let row = y * self.width;
            if y < skip_y0 || y >= skip_y1 {
                self.pixels[row + x0..row + x1].fill(color);
            } else {
                if x0 < skip_x0 {
                    self.pixels[row + x0..row + skip_x0].fill(color);
                }
                if skip_x1 < x1 {
                    self.pixels[row + skip_x1..row + x1].fill(color);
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
        for dy in y0..y1 {
            let vy = ys[dy] as usize;
            let src_row = &resolved[(vy << 6)..(vy << 6) + 64];
            let row = dy * fb_w;
            let dst = &mut pixels[row + x0..row + x1];
            for (dst_px, &vx) in dst.iter_mut().zip(&xs[x0..x1]) {
                *dst_px = src_row[vx as usize];
            }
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
        for dy in y0..y1 {
            let vy = ys[dy] as usize;
            let src_row = &resolved[(vy << 6)..(vy << 6) + 64];
            let row = dy * fb_w;
            let dst = &mut pixels[row + x0..row + x1];
            for (dst_px, &vx) in dst.iter_mut().zip(&xs[x0..x1]) {
                *dst_px = src_row[vx as usize];
            }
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
        for dy in y0..y1 {
            let vy = ys[dy] as usize;
            let src_row = &resolved[(vy << 6)..(vy << 6) + 64];
            let row = dy * fb_w;
            if !has_skip || dy < skip_y0 || dy >= skip_y1 {
                let dst = &mut pixels[row + x0..row + x1];
                for (dst_px, &vx) in dst.iter_mut().zip(&xs[x0..x1]) {
                    *dst_px = src_row[vx as usize];
                }
            } else {
                if x0 < skip_x0 {
                    let dst = &mut pixels[row + x0..row + skip_x0];
                    for (dst_px, &vx) in dst.iter_mut().zip(&xs[x0..skip_x0]) {
                        *dst_px = src_row[vx as usize];
                    }
                }
                if skip_x1 < x1 {
                    let dst = &mut pixels[row + skip_x1..row + x1];
                    for (dst_px, &vx) in dst.iter_mut().zip(&xs[skip_x1..x1]) {
                        *dst_px = src_row[vx as usize];
                    }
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
            fit_aspect_framebuffer(1366, 768, AspectRatio::SystemNative),
            (1366, 768)
        );
        assert_eq!(
            fit_aspect_framebuffer(0, 0, AspectRatio::SystemNative),
            (MIN_4X3_WIDTH, MIN_4X3_HEIGHT)
        );

        assert!(resolution_matches_aspect(1440, 1080, AspectRatio::Ratio4x3));
        assert!(!resolution_matches_aspect(1920, 1080, AspectRatio::Ratio4x3));
        assert!(resolution_matches_aspect(1920, 1080, AspectRatio::Ratio16x9));
        assert!(!resolution_matches_aspect(1440, 1080, AspectRatio::Ratio16x9));

        let choices_4x3 = resolution_choices(AspectRatio::Ratio4x3, 1920, 1080);
        assert!(choices_4x3.contains(&(1280, 960)));
        assert!(choices_4x3.contains(&(1440, 1080)));
        assert!(choices_4x3.iter().all(|&(w, h)| w <= 1440 && h <= 1080));
        assert!(choices_4x3.iter().all(|&(w, h)| resolution_matches_aspect(w, h, AspectRatio::Ratio4x3)));

        let choices_16x9 = resolution_choices(AspectRatio::Ratio16x9, 1920, 1080);
        assert!(!choices_16x9.contains(&(320, 180)));
        assert!(choices_16x9.contains(&(640, 360)));
        assert!(choices_16x9.contains(&(1280, 720)));
        assert!(choices_16x9.contains(&(1920, 1080)));
        assert!(choices_16x9.iter().all(|&(w, h)| resolution_matches_aspect(w, h, AspectRatio::Ratio16x9)));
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

        assert!(resolution_choices(AspectRatio::SystemNative, 1920, 1080).is_empty());
    }

    #[test]
    fn resolve_window_size_honors_aspect_resolution_and_fallback() {
        // Auto picks the largest fit for the aspect ratio.
        assert_eq!(
            resolve_window_size(AspectRatio::Ratio4x3, 0, 0, 1920, 1080),
            (1440, 1080)
        );
        assert_eq!(
            resolve_window_size(AspectRatio::Ratio16x9, 0, 0, 1920, 1080),
            (1920, 1080)
        );
        // Explicit valid resolution is honored.
        assert_eq!(
            resolve_window_size(AspectRatio::Ratio16x9, 1280, 720, 1920, 1080),
            (1280, 720)
        );
        assert_eq!(
            resolve_window_size(AspectRatio::Ratio4x3, 1024, 768, 1920, 1080),
            (1024, 768)
        );
        // Wrong aspect or too-large resolution falls back to Auto.
        assert_eq!(
            resolve_window_size(AspectRatio::Ratio4x3, 1280, 720, 1920, 1080),
            (1440, 1080)
        );
        assert_eq!(
            resolve_window_size(AspectRatio::Ratio4x3, 1920, 1440, 1920, 1080),
            (1440, 1080)
        );
        // System Native ignores resolution and uses the available client area.
        assert_eq!(
            resolve_window_size(AspectRatio::SystemNative, 640, 480, 1366, 768),
            (1366, 768)
        );
    }

    #[test]
    fn window_size_is_full_presentation_target_with_centered_4x3_content() {
        // 16:9, System Native, and explicit windowed resolutions all size the
        // full presentation target/framebuffer; only the 4:3 content rect is
        // centered inside it (never a separate whole-game 4:3 allocation).
        let cases = [
            // aspect, res_w, res_h, avail_w, avail_h, target, content rect
            (
                AspectRatio::Ratio4x3,
                0,
                0,
                1920,
                1080,
                (1440, 1080),
                (0, 0, 1440, 1080),
            ),
            (
                AspectRatio::Ratio16x9,
                0,
                0,
                1920,
                1080,
                (1920, 1080),
                (240, 0, 1440, 1080),
            ),
            (
                AspectRatio::SystemNative,
                0,
                0,
                1366,
                768,
                (1366, 768),
                (171, 0, 1024, 768),
            ),
            (
                AspectRatio::Ratio16x9,
                1280,
                720,
                1920,
                1080,
                (1280, 720),
                (160, 0, 960, 720),
            ),
            (
                AspectRatio::SystemNative,
                640,
                480,
                1280,
                1024,
                (1280, 1024),
                (0, 32, 1280, 960),
            ),
        ];
        for (aspect, rw, rh, aw, ah, expected_target, expected_content) in cases {
            let target = resolve_window_size(aspect, rw, rh, aw, ah);
            assert_eq!(target, expected_target, "{aspect:?} in {aw}x{ah}");
            let layout = FrameLayout::new(target.0, target.1);
            assert_eq!(
                (layout.target_width, layout.target_height),
                target,
                "{aspect:?} framebuffer must be 1:1 with target"
            );
            assert_eq!(
                (
                    layout.content.x,
                    layout.content.y,
                    layout.content.width,
                    layout.content.height
                ),
                expected_content,
                "{aspect:?} content rect in {aw}x{ah}"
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
        // indexed 8-bit remap; apply_flash(0, ...) intentionally does nothing.
        let mut out = vec![0u32; fb.pixels.len()];
        assert!(!tables.apply_flash(0, &fb.pixels, &mut out));
        assert_eq!(fb.pixels[2 * 4 + 1], true_color);
        assert_eq!(out[2 * 4 + 1], 0);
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
    fn flash_tints_cover_pain_bonus_radiation_and_identity() {
        let mut pal = Palette::from_playpal(&vec![0u8; NUM_PALETTES * 768]);
        let mut base = [0u32; 256];
        for i in 0..256usize {
            let r = i as u32;
            let g = 255 - i as u32;
            let b = (i * 7 % 256) as u32;
            base[i] = (r << 16) | (g << 8) | b;
        }
        pal.palettes[0][0] = base;
        // Synthetic affine flash palettes: red pain, gold bonus, green rad.
        let mut pain = [0u32; 256];
        let mut bonus = [0u32; 256];
        let mut rad = [0u32; 256];
        for i in 0..256usize {
            let r = (base[i] >> 16) & 0xFF;
            let g = (base[i] >> 8) & 0xFF;
            let b = base[i] & 0xFF;
            pain[i] = (r << 16) | ((g / 2) << 8) | (b / 4);
            bonus[i] = (r << 16) | (((g * 3) / 4) << 8) | (b / 2);
            rad[i] = ((r / 4) << 16) | (g << 8) | (b / 4);
        }
        pal.palettes[0][1] = pain;
        pal.palettes[0][9] = bonus;
        pal.palettes[0][13] = rad;
        pal.palettes[0][5] = base;
        let tables = ColorTables::build(&pal, &[], 0);

        let pixel = 0x00C8_6432; // (200, 100, 50)
        let mut out = [0u32; 1];
        assert!(tables.apply_flash(1, &[pixel], &mut out));
        let (r, g, b) = ((out[0] >> 16) & 0xFF, (out[0] >> 8) & 0xFF, out[0] & 0xFF);
        assert!(r.abs_diff(200) <= 1 && g.abs_diff(50) <= 2 && b.abs_diff(13) <= 2);
        assert!(tables.apply_flash(9, &[pixel], &mut out));
        let (r, g, b) = ((out[0] >> 16) & 0xFF, (out[0] >> 8) & 0xFF, out[0] & 0xFF);
        assert!(r.abs_diff(200) <= 1 && g.abs_diff(75) <= 2 && b.abs_diff(25) <= 2);
        assert!(tables.apply_flash(13, &[pixel], &mut out));
        let (r, g, b) = ((out[0] >> 16) & 0xFF, (out[0] >> 8) & 0xFF, out[0] & 0xFF);
        assert!(r.abs_diff(50) <= 2 && g.abs_diff(100) <= 1 && b.abs_diff(13) <= 2);
        // Identity flash and palette 0 skip the post-process.
        assert!(tables.flash_tints[5].is_identity());
        out[0] = 0x00123456;
        assert!(!tables.apply_flash(5, &[pixel], &mut out));
        assert_eq!(out[0], 0x00123456);
        assert!(!tables.apply_flash(0, &[pixel], &mut out));
        assert_eq!(out[0], 0x00123456);
    }

    #[test]
    fn flash_tint_isolates_channels_and_saturates_independently() {
        let saturate = FlashTint {
            gain: [1024, 512, 256],
            bias: [0, 0, 0],
            identity: false,
        };
        assert_eq!(saturate.apply(0x00FF_8040), 0x00FF_FF40);

        let darken = FlashTint {
            gain: [0, 0, 0],
            bias: [-512, -512, -512],
            identity: false,
        };
        assert_eq!(darken.apply(0x0010_2030), 0);

        // Scaling only red must not bleed into green or blue lanes.
        let red_only = FlashTint {
            gain: [512, 256, 256],
            bias: [0, 0, 0],
            identity: false,
        };
        assert_eq!(red_only.apply(0x0010_2030), 0x0020_2030);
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
    fn flash_content_only_keeps_bars_and_wings_untinted() {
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

        let pixel = 0x00C8_6432;
        let mut expected_tinted = [0u32; 1];
        assert!(tables.apply_flash(1, &[pixel], &mut expected_tinted));
        let tinted_pixel = expected_tinted[0];
        assert_ne!(tinted_pixel, pixel);

        for (w, h) in [(1920usize, 1080usize), (1280, 1024)] {
            let layout = FrameLayout::new(w, h);
            let src = vec![pixel; w * h];
            let mut full = vec![0u32; w * h];
            let mut content_only = vec![0u32; w * h];
            let mut automap = vec![0u32; w * h];
            assert!(tables.apply_flash(1, &src, &mut full));
            assert!(tables.apply_flash_content_only(1, &src, &mut content_only, layout));
            assert!(tables.apply_flash_automap(1, &src, &mut automap, layout));

            for y in 0..h {
                for x in 0..w {
                    let in_content = x >= layout.content.x
                        && x < layout.content.right()
                        && y >= layout.content.y
                        && y < layout.content.bottom();
                    assert_eq!(
                        full[y * w + x],
                        tinted_pixel,
                        "gameplay flash must tint full frame ({x},{y}) at {w}x{h}"
                    );
                    let expected = if in_content { tinted_pixel } else { pixel };
                    assert_eq!(
                        content_only[y * w + x],
                        expected,
                        "content-only flash ({x},{y}) at {w}x{h}"
                    );
                    // Automap tints the full width of the content-height band
                    // (including side wings); only tall-target letterbox rows
                    // stay at the base palette.
                    let in_automap_band =
                        y >= layout.content.y && y < layout.content.bottom();
                    let expected_automap = if in_automap_band {
                        tinted_pixel
                    } else {
                        pixel
                    };
                    assert_eq!(
                        automap[y * w + x],
                        expected_automap,
                        "automap flash ({x},{y}) at {w}x{h}"
                    );
                }
            }

            // Palette 0 leaves the scratch buffer untouched and reports no work.
            let mut untouched = vec![0x0012_3456u32; w * h];
            assert!(!tables.apply_flash_content_only(0, &src, &mut untouched, layout));
            assert!(!tables.apply_flash_automap(0, &src, &mut untouched, layout));
            assert!(untouched.iter().all(|&p| p == 0x0012_3456));
        }
    }

    #[test]
    fn flash_luts_match_affine_tint_for_every_channel_and_gamma() {
        let mut playpal = vec![0u8; NUM_PALETTES * 768];
        for p in 0..NUM_PALETTES {
            for i in 0..256usize {
                let ofs = p * 768 + i * 3;
                // Distinct palette entries per flash palette so several tints
                // are non-identity and all channels exercise clamping/wrap.
                playpal[ofs] = ((i * 37 + p * 23 + p * p * 7) % 256) as u8;
                playpal[ofs + 1] = ((i * 13 + 255 - p * 31) % 256) as u8;
                playpal[ofs + 2] = ((i * 91 + p * 53 + 17) % 256) as u8;
            }
        }
        let pal = Palette::from_playpal(&playpal);
        let mut samples = Vec::with_capacity(256 * 4);
        for v in 0..256u32 {
            samples.push(v << 16);
            samples.push(v << 8);
            samples.push(v);
        }
        for i in 0..256u32 {
            samples.push(
                (i << 16)
                    | (((i * 37 + 11) % 256) << 8)
                    | ((i * 91 + 7) % 256),
            );
        }
        for gamma in 0..NUM_GAMMA_LEVELS {
            let tables = ColorTables::build(&pal, &[], gamma);
            for pal_idx in 1..NUM_PALETTES {
                let tint = tables.flash_tints[pal_idx];
                let mut out = vec![0xA5A5_A5A5u32; samples.len()];
                let applied = tables.apply_flash(pal_idx, &samples, &mut out);
                assert_eq!(applied, !tint.is_identity(), "palette {pal_idx} gamma {gamma}");
                if applied {
                    for (i, &src_px) in samples.iter().enumerate() {
                        assert_eq!(
                            out[i],
                            tint.apply(src_px),
                            "palette {pal_idx} gamma {gamma} sample {i} px {src_px:#08x}"
                        );
                    }
                } else {
                    assert!(out.iter().all(|&p| p == 0xA5A5_A5A5));
                }
            }
        }
        // Gamma rebuild must replace the cached flash LUTs as well as tints.
        let mut tables = ColorTables::build(&pal, &[], 0);
        assert!(tables.sync_gamma(&pal, &[], 2));
        for pal_idx in 1..NUM_PALETTES {
            let tint = tables.flash_tints[pal_idx];
            let mut out = vec![0u32; samples.len()];
            let applied = tables.apply_flash(pal_idx, &samples, &mut out);
            assert_eq!(applied, !tint.is_identity());
            if applied {
                for (i, &src_px) in samples.iter().enumerate() {
                    assert_eq!(out[i], tint.apply(src_px));
                }
            }
        }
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
            content: ContentRect { x: 0, y: 0, width: 300, height: 225 },
        };
        let layout_b = FrameLayout {
            target_width: w,
            target_height: h,
            content: ContentRect { x: 21, y: 13, width: 280, height: 210 },
        };
        let mut fb = Framebuffer::new(w, h);
        for (layout, tag) in [(layout_a, 1u32), (layout_b, 2u32), (layout_a, 3u32)] {
            fb.clear_u32(sentinel);
            let rect = layout.gameplay_stage(8);
            fb.fill_flat_64_virtual_grid(&pal, &flat, &layout, rect);
            let mut check = fb.pixels.clone();
            for y in rect.y..rect.bottom().min(h) {
                for x in 0..w {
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
}