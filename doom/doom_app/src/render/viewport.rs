//! Front-to-back BSP software renderer with textured walls, flats, sky,
//! `COLORMAP` lighting, per-column occlusion (`ceilingclip`/`floorclip`), and weapon psprites.
//! Renders directly at the runtime native 4:3 framebuffer resolution.

use doom_sim::fixed::Fixed;
use doom_sim::intermission::GameMode;
use doom_sim::level::Level;
use doom_sim::player::PlayerBody;
use doom_wad::map::{
    MapLumps, MapNode, ML_DONTPEGBOTTOM, ML_DONTPEGTOP, ML_MAPPED, NF_SUBSECTOR,
};
use doom_wad::stack::WadStack;

use crate::render::interp::{f64_to_fixed, rad_to_bam, RenderFrameState};
use crate::render::textures::{
    clip_patch_post_length, next_patch_post_top, TextureAtlas, WallTexture,
};
use crate::render::{
    ColorTables, ContentRect, FrameLayout, Framebuffer, ShadeRow, BLACK_PIXEL, VIRTUAL_HEIGHT,
    VIRTUAL_VIEW_HEIGHT, VIRTUAL_WIDTH,
};

/// Native vertical projection relative to horizontal projection for a 4:3
/// square-pixel framebuffer. Vanilla Doom's 320x200 buffer was stretched 1.2x
/// vertically on 4:3 CRTs, so `projectiony = projectionx * 1.2`.
const PROJECTION_Y_ASPECT_4X3: f64 = 1.2;

/// Perspective parameters for one 3D viewport. `focal_x_native`/`focal_y` are
/// in native target pixels; `focal_x_render` is in render columns (after
/// detail reduction). Horizontal framing is Hor+: the focal length is derived
/// from the 4:3 content width so the central 4:3 region keeps the old angular
/// framing while extra view width extends the horizontal field of view.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)] // Some fields are asserted directly by focused projection tests.
struct ViewProjection {
    focal_x_native: f64,
    focal_x_render: f64,
    focal_y: f64,
    half_w: f64,
    half_h: f64,
    frustum_slope: f64,
}

fn view_projection(layout: &FrameLayout, view: ViewRect, detail_shift: usize) -> ViewProjection {
    let target_w = layout.target_width.max(1) as f64;
    let content_w = layout.content.width as f64;
    let focal_x_native = (content_w * 0.5) * (view.width as f64 / target_w);
    let render_width = view.width >> detail_shift;
    let half_w = render_width as f64 * 0.5;
    let focal_x_render = focal_x_native / (1usize << detail_shift) as f64;
    let frustum_slope = if focal_x_render > 0.0 {
        half_w / focal_x_render
    } else {
        1.0
    };
    ViewProjection {
        focal_x_native,
        focal_x_render,
        focal_y: focal_x_native * PROJECTION_Y_ASPECT_4X3,
        half_w,
        half_h: view.height as f64 * 0.5,
        frustum_slope,
    }
}

/// Vanilla `MAXLIGHTSCALE` (`doom_og/r_main.h:72`).
const MAXLIGHTSCALE: i32 = 48;

/// Vanilla `fuzzoffset` table (`doom_og/r_draw.c:263-272`): each entry shifts
/// the fuzz source sample one framebuffer row up/down.
const FUZZ_TABLE: [i32; 50] = [
    1, -1, 1, -1, 1, 1, -1, 1, 1, -1, 1, 1, 1, -1, 1, 1, 1, -1, -1, -1, -1, 1, -1, -1, 1, 1, 1,
    1, -1, 1, -1, 1, 1, -1, -1, 1, 1, -1, -1, -1, -1, 1, 1, 1, 1, -1, 1, 1, -1, 1,
];

/// Vanilla fuzz shadow colormap index (`colormaps[6*256]`, `doom_og/r_draw.c:358`).
#[cfg(test)]
const FUZZ_SHADE: usize = 6;

/// Dynamic visplane row budget: one sentinel slot on each side of the active
/// render width (`top`/`bottom` indexed by `x + 1`).
#[inline]
fn visplane_buffer_len(render_width: usize) -> usize {
    render_width + 2
}

/// Fresh per-frame occlusion columns for the active render width and view height.
#[inline]
fn initial_clip_arrays(render_width: usize, view_height: usize) -> (Vec<i32>, Vec<i32>) {
    (vec![0; render_width], vec![view_height as i32; render_width])
}

/// Unified half-open pixel-center fill rule (`UNCAPPED_AUDIT.md` §6.2):
/// a continuous coordinate `c` lies in the first pixel/column whose center
/// `i + 0.5` is at or past it: `ceil(c - 0.5)`.
#[inline]
fn pixel_index(coord: f64) -> i32 {
    (coord - 0.5).ceil() as i32
}

/// Convert a continuous horizontal/vertical interval `[start, end)` into
/// half-open render-grid indices `[i0, i1)`, clamped to `[0, limit]`.
#[inline]
fn pixel_span(start: f64, end: f64, limit: i32) -> Option<(i32, i32)> {
    if !start.is_finite() || !end.is_finite() || limit <= 0 {
        return None;
    }
    let lim = limit as f64;
    let i0 = pixel_index(start.clamp(0.0, lim)).clamp(0, limit);
    let i1 = pixel_index(end.clamp(0.0, lim)).clamp(0, limit);
    (i0 < i1).then_some((i0, i1))
}

/// Convert a continuous source-row coordinate (`0.0..=31.0`, 0 brightest)
/// into the 256-level smooth lighting LUT.
#[inline]
fn smooth_shade_row(row_f: f64) -> ShadeRow {
    let level = (row_f * 255.0 / 31.0).round().clamp(0.0, 255.0) as u8;
    ShadeRow::Smooth(level)
}

/// Continuous 256-step wall/sprite lighting derivation. Mirrors Vanilla
/// `scalelight` but keeps the sector light/start map/distance coordinate
/// fractional instead of truncating to a 32-row index.
#[inline]
fn scalelight_shade(
    fixed_colormap: Option<usize>,
    extralight: i32,
    sector_light: i16,
    dist: f64,
    contrast: i32,
) -> ShadeRow {
    if let Some(cm) = fixed_colormap {
        return ShadeRow::exact_row(cm);
    }
    let lightnum_f = (sector_light.clamp(0, 255) as f64 / 16.0
        + extralight as f64
        + contrast as f64)
        .clamp(0.0, 15.0);
    let startmap_f = (15.0 - lightnum_f) * 4.0;
    // Vanilla/PrBoom scalelight is tuned for a 320-wide reference:
    // `index = (rw_scale * 160 / wide_centerx) >> LIGHTSCALESHIFT`. With
    // `rw_scale = view_width / 2 / dist`, that normalizes to
    // `(160 / dist) * 16 = 2560 / dist`, independent of native width and
    // detail level. Normalize before clamping to MAXLIGHTSCALE-1 so wide
    // framebuffers get the same distance falloff as Vanilla 320x200.
    let j_f = (8.0 * VIRTUAL_WIDTH as f64 / dist.max(1e-6))
        .clamp(0.0, (MAXLIGHTSCALE - 1) as f64);
    let row_f = (startmap_f - j_f * 0.5).clamp(0.0, 31.0);
    smooth_shade_row(row_f)
}

/// Continuous 256-step floor/ceiling lighting derivation from world distance.
#[inline]
fn zlight_shade(
    fixed_colormap: Option<usize>,
    extralight: i32,
    sector_light: i16,
    dist: f64,
) -> ShadeRow {
    if let Some(cm) = fixed_colormap {
        return ShadeRow::exact_row(cm);
    }
    let lightnum_f =
        (sector_light.clamp(0, 255) as f64 / 16.0 + extralight as f64).clamp(0.0, 15.0);
    let startmap_f = (15.0 - lightnum_f) * 4.0;
    let j_f = (dist / 16.0).clamp(0.0, 127.0);
    let scale_f = 160.0 / (j_f + 1.0);
    let row_f = (startmap_f - scale_f * 0.5).clamp(0.0, 31.0);
    smooth_shade_row(row_f)
}

/// Continuous 256-step psprites/weapon lighting. Matches the wall formula at
/// `j_f = MAXLIGHTSCALE - 1` (47.0), independent of native resolution.
#[inline]
fn weapon_shade(fixed_colormap: Option<usize>, extralight: i32, sector_light: i16) -> ShadeRow {
    if let Some(cm) = fixed_colormap {
        return ShadeRow::exact_row(cm);
    }
    let lightnum_f =
        (sector_light.clamp(0, 255) as f64 / 16.0 + extralight as f64).clamp(0.0, 15.0);
    let startmap_f = (15.0 - lightnum_f) * 4.0;
    let j_f = (MAXLIGHTSCALE - 1) as f64;
    let row_f = (startmap_f - j_f * 0.5).clamp(0.0, 31.0);
    smooth_shade_row(row_f)
}

#[inline]
fn fixed_to_f64(v: Fixed) -> f64 {
    v.0 as f64 / 65536.0
}

/// DSDA/PrBoom scaled software fuzz cell size (`prboom2/src/r_draw.c:495`):
/// one cell per virtual 200-row pixel, rounded and at least 1. At 320x200
/// this is 1; at native 4:3 heights it scales the fuzz blocks proportionally.
#[inline]
fn fuzz_cell_size(screen_height: usize) -> usize {
    ((screen_height + 100) / 200).max(1)
}

/// PrBoom `R_ResetFuzzCol` (`prboom2/src/r_draw.c:644-649`): advance the
/// persistent fuzz phase by the number of cells in the previous column so a
/// sprite whose drawn cell count is a multiple of `FUZZTABLE` still animates.
#[inline]
fn reset_fuzz_col(fuzzpos: &mut usize, col_height: i32, cell_size: usize) {
    if col_height > 0 {
        *fuzzpos = (*fuzzpos + (col_height as usize) / cell_size.max(1)) % FUZZ_TABLE.len();
    }
}

/// Draw one scaled fuzz cell (`fuzzcellsize` native pixels in both axes),
/// sampling the already-rendered scene one row up/down and shading through
/// Vanilla colormap 6. All coordinates are view-local except the internal
/// framebuffer offset, and writes are clipped to the view and framebuffer.
#[allow(clippy::too_many_arguments)]
fn fill_fuzz_cell(
    fb: &mut Framebuffer,
    tables: &ColorTables,
    view: ViewRect,
    x0_local: i32,
    x1_local: i32,
    y0_local: i32,
    y1_local: i32,
    fuzzpos: &mut usize,
) {
    let lx0 = x0_local.max(0);
    let lx1 = x1_local.min(view.width as i32);
    let ly0 = y0_local.max(0);
    let ly1 = y1_local.min(view.height as i32);
    if lx0 >= lx1 || ly0 >= ly1 || fb.width == 0 || fb.height == 0 {
        return;
    }
    let abs_x0 = view.x as i32 + lx0;
    let abs_x1 = (view.x as i32 + lx1).min(fb.width as i32);
    let abs_y0 = view.y as i32 + ly0;
    let abs_y1 = (view.y as i32 + ly1).min(fb.height as i32);
    if abs_x0 >= abs_x1 || abs_y0 >= abs_y1 {
        return;
    }

    // Sample from the existing framebuffer inside the view. Clamping the ±1
    // row offset keeps edge cells in-bounds without leaking border/status bar
    // pixels into the fuzz.
    let view_y0 = view.y as i32;
    let view_y1 = (view.y + view.height) as i32;
    let offset = FUZZ_TABLE[*fuzzpos % FUZZ_TABLE.len()];
    let src_x = abs_x0.clamp(0, fb.width as i32 - 1) as usize;
    let src_y = (abs_y0 + offset).clamp(view_y0, (view_y1 - 1).max(view_y0)) as usize;
    let bg = fb.pixels[src_y * fb.width + src_x];
    let px = tables.fuzz_shade(bg);

    for y in abs_y0..abs_y1 {
        let row = y as usize * fb.width;
        for x in abs_x0..abs_x1 {
            fb.pixels[row + x as usize] = px;
        }
    }
    *fuzzpos = (*fuzzpos + 1) % FUZZ_TABLE.len();
}

/// Fill the visible vertical run `[y0, y1)` of a fuzz cell column, snapping
/// vertical cell boundaries to multiples of `cell_height` (PrBoom scaled
/// software fuzz writes `fuzzcellsize` rows per fuzz sample).
#[allow(clippy::too_many_arguments)]
fn fill_fuzz_run(
    fb: &mut Framebuffer,
    tables: &ColorTables,
    view: ViewRect,
    x0_local: i32,
    x1_local: i32,
    y0_local: i32,
    y1_local: i32,
    cell_height: usize,
    fuzzpos: &mut usize,
) {
    let cell = cell_height.max(1) as i32;
    let mut y = y0_local.max(0);
    let y_end = y1_local.min(view.height as i32);
    while y < y_end {
        let next_boundary = ((y / cell) + 1) * cell;
        let cell_y1 = y_end.min(next_boundary);
        fill_fuzz_cell(fb, tables, view, x0_local, x1_local, y, cell_y1, fuzzpos);
        y = cell_y1;
    }
}

/// Slab test for a 2D segment against an axis-aligned rectangle (inclusive).
fn segment_intersects_aabb(
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    minx: f64,
    miny: f64,
    maxx: f64,
    maxy: f64,
) -> bool {
    if x1.max(x2) < minx || x1.min(x2) > maxx || y1.max(y2) < miny || y1.min(y2) > maxy {
        return false;
    }
    let dx = x2 - x1;
    let dy = y2 - y1;
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    let checks = [
        (-dx, x1 - minx),
        (dx, maxx - x1),
        (-dy, y1 - miny),
        (dy, maxy - y1),
    ];
    for (p, q) in checks {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return false;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    t0 <= t1
}

/// Virtual `320x200` 2D layout rectangle for the 3D viewport (`R_ExecuteSetViewSize`).
#[derive(Debug, Clone, Copy)]
pub struct VirtualRect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// Vanilla `R_ExecuteSetViewSize` layout in virtual `320x200` coordinates.
pub fn virtual_view_rect(screenblocks: u8) -> VirtualRect {
    let blocks = screenblocks.clamp(3, 11) as usize;
    if blocks == 11 {
        VirtualRect {
            x: 0,
            y: 0,
            width: VIRTUAL_WIDTH,
            height: VIRTUAL_HEIGHT,
        }
    } else {
        let width = blocks * 32;
        let height = (blocks * VIRTUAL_VIEW_HEIGHT / 10) & !7;
        let x = (VIRTUAL_WIDTH - width) / 2;
        let y = if width == VIRTUAL_WIDTH {
            0
        } else {
            (VIRTUAL_VIEW_HEIGHT - height) / 2
        };
        VirtualRect {
            x,
            y,
            width,
            height,
        }
    }
}

/// Active 3D viewport rectangle in native framebuffer pixels.
#[derive(Debug, Clone, Copy)]
pub struct ViewRect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl ViewRect {
    /// Map the virtual `R_ExecuteSetViewSize` rect onto the full-width 3D
    /// gameplay stage for `layout`.
    pub fn from_layout(layout: FrameLayout, screenblocks: u8) -> Self {
        let stage = layout.gameplay_stage(screenblocks);
        let blocks = screenblocks.clamp(3, 11);
        if blocks == 11 {
            return Self {
                x: stage.x,
                y: stage.y,
                width: stage.width,
                height: stage.height,
            };
        }
        let v = virtual_view_rect(screenblocks);
        let x0 = stage.x
            + crate::render::virtual_to_native_boundary(
                v.x as i32,
                stage.width,
                VIRTUAL_WIDTH,
            );
        let x1 = stage.x
            + crate::render::virtual_to_native_boundary(
                (v.x + v.width) as i32,
                stage.width,
                VIRTUAL_WIDTH,
            );
        let y0 = stage.y
            + crate::render::virtual_to_native_boundary(
                v.y as i32,
                stage.height,
                VIRTUAL_VIEW_HEIGHT,
            );
        let y1 = stage.y
            + crate::render::virtual_to_native_boundary(
                (v.y + v.height) as i32,
                stage.height,
                VIRTUAL_VIEW_HEIGHT,
            );
        Self {
            x: x0,
            y: y0,
            width: x1.saturating_sub(x0),
            height: y1.saturating_sub(y0),
        }
    }

    /// Convenience wrapper for tests / callers with explicit target dimensions.
    #[allow(dead_code)] // Used by focused view-rect tests.
    pub fn from_screenblocks(screenblocks: u8, fb_width: usize, fb_height: usize) -> Self {
        Self::from_layout(FrameLayout::new(fb_width, fb_height), screenblocks)
    }
}

/// Vanilla `R_FillBackScreen` (`doom_og/r_draw.c:731-811`): tiled background flat + beveled border.
pub struct ViewBorder {
    flat: Option<[u8; 4096]>,
    brdr_t: Option<Vec<u8>>,
    brdr_b: Option<Vec<u8>>,
    brdr_l: Option<Vec<u8>>,
    brdr_r: Option<Vec<u8>>,
    brdr_tl: Option<Vec<u8>>,
    brdr_tr: Option<Vec<u8>>,
    brdr_bl: Option<Vec<u8>>,
    brdr_br: Option<Vec<u8>>,
}

impl ViewBorder {
    /// Build the Vanilla border/backdrop using the same per-game flat loaded
    /// once by `main.rs` via `render::load_backdrop_flat`.
    pub fn load(stack: &WadStack, flat: Option<[u8; 4096]>) -> Self {
        let get = |name: &str| stack.lump_data_by_name(name).map(|b| b.to_vec());
        Self {
            flat,
            brdr_t: get("BRDR_T"),
            brdr_b: get("BRDR_B"),
            brdr_l: get("BRDR_L"),
            brdr_r: get("BRDR_R"),
            brdr_tl: get("BRDR_TL"),
            brdr_tr: get("BRDR_TR"),
            brdr_bl: get("BRDR_BL"),
            brdr_br: get("BRDR_BR"),
        }
    }

    pub fn draw(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], screenblocks: u8) {
        let layout = fb.layout();
        let stage = layout.gameplay_stage(screenblocks);
        if screenblocks >= 10 {
            return;
        }
        if let Some(flat) = &self.flat {
            // Share the full-target-width gameplay flat grid with the
            // statusbar wings so the backdrop scale stays continuous.
            fb.fill_flat_64_virtual_grid(pal_u32, flat, &layout, stage);
        } else {
            fb.fill_rect_u32(stage, BLACK_PIXEL);
        }

        let v = virtual_view_rect(screenblocks);
        if v.width == 0 || v.height == 0 {
            return;
        }
        // Vanilla `R_FillBackScreen`: draw the bevel patches at their Vanilla
        // `320x168` view-area coordinates, mapped onto the full-width stage
        // with the same grid as `ViewRect`. The patch's own width/height and
        // negative top/left offsets keep the bevels 3 virtual pixels thick
        // and hugging the view edges (never stretching into 8x8 blocks).
        let mut draw = |patch: &Option<Vec<u8>>, vx: i32, vy: i32| {
            if let Some(p) = patch {
                fb.draw_patch_on_grid(
                    pal_u32,
                    vx,
                    vy,
                    p,
                    false,
                    stage,
                    VIRTUAL_WIDTH,
                    VIRTUAL_VIEW_HEIGHT,
                    None,
                );
            }
        };
        let vx0 = v.x as i32;
        let vy0 = v.y as i32;
        let vw = v.width as i32;
        let vh = v.height as i32;

        let mut x = 0;
        while x < vw {
            draw(&self.brdr_t, vx0 + x, vy0 - 8);
            draw(&self.brdr_b, vx0 + x, vy0 + vh);
            x += 8;
        }
        let mut y = 0;
        while y < vh {
            draw(&self.brdr_l, vx0 - 8, vy0 + y);
            draw(&self.brdr_r, vx0 + vw, vy0 + y);
            y += 8;
        }
        draw(&self.brdr_tl, vx0 - 8, vy0 - 8);
        draw(&self.brdr_tr, vx0 + vw, vy0 - 8);
        draw(&self.brdr_bl, vx0 - 8, vy0 + vh);
        draw(&self.brdr_br, vx0 + vw, vy0 + vh);
    }

    /// At the maximum screen size with a visible status bar (`screenblocks ==
    /// 10`), the 3D view fills the stage and its bottom edge meets the
    /// statusbar row. Keep Vanilla `R_FillBackScreen`'s `BRDR_B` strip as the
    /// upper part of the statusbar side wings, clipped to those wings so the
    /// centered 4:3 STBAR panel remains on top and untouched.
    pub fn draw_statusbar_wing_border(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        screenblocks: u8,
    ) {
        if screenblocks != 10 {
            return;
        }
        let Some(patch) = &self.brdr_b else {
            return;
        };
        let layout = fb.layout();
        let content = layout.content;
        let sb_top = layout.statusbar_top().min(fb.height);
        let sb_bottom = layout.statusbar_bottom().min(fb.height);
        if sb_top >= sb_bottom {
            return;
        }
        let left_w = content.x.min(fb.width);
        let right_x = content.right().min(fb.width);
        let right_w = fb.width.saturating_sub(right_x);
        if left_w == 0 && right_w == 0 {
            return;
        }

        // Use the full-width statusbar/backdrop virtual grid (320 columns
        // across the target width, 200 rows over the centered content height)
        // so the strip aligns with the side-wing backdrop flat.
        let grid = ContentRect {
            x: 0,
            y: content.y,
            width: layout.target_width,
            height: content.height,
        };
        let band_h = sb_bottom.saturating_sub(sb_top);
        let left_clip = ContentRect {
            x: 0,
            y: sb_top,
            width: left_w,
            height: band_h,
        };
        let right_clip = ContentRect {
            x: right_x,
            y: sb_top,
            width: right_w,
            height: band_h,
        };
        let v = virtual_view_rect(screenblocks);
        let y = (v.y + v.height) as i32;
        let mut x = v.x as i32;
        let x_end = (v.x + v.width) as i32;
        while x < x_end {
            if left_w > 0 {
                fb.draw_patch_on_grid(
                    pal_u32,
                    x,
                    y,
                    patch,
                    false,
                    grid,
                    VIRTUAL_WIDTH,
                    VIRTUAL_HEIGHT,
                    Some(left_clip),
                );
            }
            if right_w > 0 {
                fb.draw_patch_on_grid(
                    pal_u32,
                    x,
                    y,
                    patch,
                    false,
                    grid,
                    VIRTUAL_WIDTH,
                    VIRTUAL_HEIGHT,
                    Some(right_clip),
                );
            }
            x += 8;
        }
    }
}

struct RenderSeg {
    linedef: usize,
    side: u8,
    /// Render-only seg endpoints (f64 map units). Split seg vertices are
    /// projected back onto their parent linedef like `P_RemoveSlimeTrails`
    /// (`prboom2/src/p_setup.c`) without touching sim `vertex_t` data.
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    u_start: f64,
    u_end: f64,
    row_offset: f64,
    flags: u16,
    front_sector: usize,
    back_sector: Option<usize>,
    top_tex: [u8; 8],
    mid_tex: [u8; 8],
    bot_tex: [u8; 8],
    /// Vanilla `line->special == 48` (`P_UpdateSpecials`): scroll front-side texture +1 texel/tic.
    scrolls: bool,
}

struct SectorVisual {
    ceil_pic: [u8; 8],
    floor_flat: Option<[u8; 4096]>,
    ceil_flat: Option<[u8; 4096]>,
    ceil_is_sky: bool,
}

/// Vanilla `visplane_t` (`r_plane.c`) for deferred floor/ceiling flat rendering.
struct Visplane {
    height: f64,
    pic: [u8; 8],
    is_sky: bool,
    is_ceil: bool,
    light_level: i16,
    minx: i32,
    maxx: i32,
    /// Padded by 1 on each side (`x + 1`) to match Vanilla's sentinel boundaries
    /// (`u16::MAX` = empty), dynamically sized to the active render width + 2.
    top: Vec<u16>,
    bottom: Vec<u16>,
    sector_idx: usize,
}

/// Persistent renderer state reused across frames (eliminates per-frame `Vec` allocations and
/// preserves Vanilla's global `fuzzpos` across frames and passes).
pub struct ViewportRenderer {
    visplanes: Vec<Visplane>,
    drawsegs: Vec<DrawSeg>,
    visited_sectors: Vec<bool>,
    fuzzpos: usize,
    /// Last drawn sprite column height in pixels (PrBoom global `colheight`),
    /// used by `R_ResetFuzzCol` to keep scaled fuzz animating across frames.
    fuzz_colheight: i32,
    /// Render-side `ML_MAPPED` equivalent: lines that have been visibly rendered.
    mapped_lines: Vec<bool>,
}

impl ViewportRenderer {
    pub fn new() -> Self {
        Self {
            visplanes: Vec::with_capacity(64),
            drawsegs: Vec::with_capacity(256),
            visited_sectors: Vec::new(),
            fuzzpos: 0,
            fuzz_colheight: 0,
            mapped_lines: Vec::new(),
        }
    }

    /// Reset the render-side seen-line bitset for a newly loaded level and
    /// consume any Vanilla `ML_MAPPED` flags present in the level data (e.g.
    /// restored from a save), leaving `doom_sim` line flags free of
    /// presentation-only state.
    pub fn reset_mapped(&mut self, level: &mut Level) {
        self.mapped_lines.clear();
        self.mapped_lines.resize(level.lines.len(), false);
        for (i, line) in level.lines.iter_mut().enumerate() {
            if (line.flags & ML_MAPPED) != 0 {
                self.mapped_lines[i] = true;
                line.flags &= !ML_MAPPED;
            }
        }
    }

    pub fn mapped_lines(&self) -> &[bool] {
        &self.mapped_lines
    }
}

/// Precomputed per-map render geometry (built once on map load, read-only during simulation).
pub struct RenderMap {
    segs: Vec<RenderSeg>,
    subsectors: Vec<(usize, usize)>,
    nodes: Vec<MapNode>,
    sectors: Vec<SectorVisual>,
    sky_name: [u8; 8],
}

/// Build render-only vertex coordinates with `P_RemoveSlimeTrails`
/// (`prboom2/src/p_setup.c:3251-3311`, killough 10/98): split seg vertices
/// (not endpoints of their parent linedef) are projected back onto that
/// linedef, reverting if the move exceeds 8 map units (linguortal guard).
/// Purely local to render geometry; sim `vertex_t` data is never changed.
fn render_only_vertices(lumps: &MapLumps) -> Vec<(f64, f64)> {
    let mut verts: Vec<(f64, f64)> = lumps
        .vertexes
        .iter()
        .map(|v| (v.x as f64, v.y as f64))
        .collect();
    let mut hit = vec![false; verts.len()];
    for seg in &lumps.segs {
        let Some(ld) = lumps
            .linedefs
            .get(seg.linedef as u16 as usize)
        else {
            continue;
        };
        let Some(lv1) = lumps.vertexes.get(ld.v1 as u16 as usize) else {
            continue;
        };
        let Some(lv2) = lumps.vertexes.get(ld.v2 as u16 as usize) else {
            continue;
        };
        let ldx = (lv2.x - lv1.x) as f64;
        let ldy = (lv2.y - lv1.y) as f64;
        if ldx == 0.0 || ldy == 0.0 {
            continue; // Skip orthogonal linedefs (never cause slime).
        }
        let dx2 = ldx * ldx;
        let dy2 = ldy * ldy;
        let dxy = ldx * ldy;
        let s = dx2 + dy2;
        if s == 0.0 {
            continue;
        }
        for raw_v in [seg.v1, seg.v2] {
            let vi = raw_v as u16 as usize;
            if vi >= verts.len() || hit[vi] {
                continue;
            }
            hit[vi] = true;
            if raw_v as u16 == ld.v1 as u16 || raw_v as u16 == ld.v2 as u16 {
                continue;
            }
            let (x0, y0) = verts[vi];
            let x1 = lv1.x as f64;
            let y1 = lv1.y as f64;
            let px = (dx2 * x0 + dy2 * x1 + dxy * (y0 - y1)) / s;
            let py = (dy2 * y0 + dx2 * y1 + dxy * (x0 - x1)) / s;
            if (px - x0).abs() > 8.0 || (py - y0).abs() > 8.0 {
                continue;
            }
            verts[vi] = (px, py);
        }
    }
    verts
}

/// Vanilla `G_DoLoadLevel` (`doom_og/g_game.c:1500-1542`) sky selection:
/// Doom II selects by map number, Doom 1 / Ultimate Doom by episode.
#[inline]
fn sky_name_for(mode: GameMode, episode: u8, map_num: u8) -> [u8; 8] {
    match mode {
        GameMode::Commercial => {
            if map_num <= 11 {
                *b"SKY1\0\0\0\0"
            } else if map_num <= 20 {
                *b"SKY2\0\0\0\0"
            } else {
                *b"SKY3\0\0\0\0"
            }
        }
        GameMode::Doom1 => match episode {
            1 => *b"SKY1\0\0\0\0",
            2 => *b"SKY2\0\0\0\0",
            3 => *b"SKY3\0\0\0\0",
            _ => *b"SKY4\0\0\0\0",
        },
    }
}

impl RenderMap {
    pub fn build(
        lumps: &MapLumps,
        stack: &WadStack,
        atlas: &mut TextureAtlas,
        mode: GameMode,
        episode: u8,
        map_num: u8,
    ) -> Self {
        let render_verts = render_only_vertices(lumps);
        let mut segs = Vec::with_capacity(lumps.segs.len());
        for seg in &lumps.segs {
            let vi1 = seg.v1 as u16 as usize;
            let vi2 = seg.v2 as u16 as usize;
            let v1 = lumps.vertexes.get(vi1).copied();
            let v2 = lumps.vertexes.get(vi2).copied();
            let ld = lumps.linedefs.get(seg.linedef as u16 as usize).copied();
            let (Some(v1), Some(v2), Some(ld)) = (v1, v2, ld) else {
                continue;
            };
            let side = (seg.side as u16 as usize).min(1);
            let front_side_idx = ld.sidenum[side];
            if front_side_idx < 0 {
                continue;
            }
            let Some(front_sd) = lumps.sidedefs.get(front_side_idx as u16 as usize) else {
                continue;
            };
            let back_side_idx = ld.sidenum[side ^ 1];
            let back_sector = if back_side_idx >= 0 {
                lumps
                    .sidedefs
                    .get(back_side_idx as u16 as usize)
                    .map(|sd| sd.sector.max(0) as usize)
            } else {
                None
            };

            // Render-only pseudo vertices fix BSP split-point slime trails;
            // texture u length uses the original seg endpoints.
            let (x1, y1) = render_verts.get(vi1).copied().unwrap_or((v1.x as f64, v1.y as f64));
            let (x2, y2) = render_verts.get(vi2).copied().unwrap_or((v2.x as f64, v2.y as f64));
            let seg_len = (((v2.x - v1.x) as f64).powi(2) + ((v2.y - v1.y) as f64).powi(2))
                .sqrt();
            let u_start = seg.offset as f64 + front_sd.texture_offset as f64;
            let u_end = u_start + seg_len;

            segs.push(RenderSeg {
                linedef: seg.linedef as u16 as usize,
                side: side as u8,
                x1,
                y1,
                x2,
                y2,
                u_start,
                u_end,
                row_offset: front_sd.row_offset as f64,
                flags: ld.flags,
                front_sector: front_sd.sector.max(0) as usize,
                back_sector,
                top_tex: front_sd.top_texture,
                mid_tex: front_sd.mid_texture,
                bot_tex: front_sd.bottom_texture,
                scrolls: side == 0 && ld.special == 48,
            });
        }

        let subsectors = lumps
            .subsectors
            .iter()
            .map(|ss| (ss.first_seg.max(0) as usize, ss.num_segs.max(0) as usize))
            .collect();

        let sectors = lumps
            .sectors
            .iter()
            .map(|s| SectorVisual {
                ceil_pic: s.ceiling_pic,
                floor_flat: atlas.get_or_load_flat(stack, &s.floor_pic).copied(),
                ceil_flat: atlas.get_or_load_flat(stack, &s.ceiling_pic).copied(),
                ceil_is_sky: s.ceiling_pic.starts_with(b"F_SKY1"),
            })
            .collect();

        let sky_name = sky_name_for(mode, episode, map_num);

        Self {
            segs,
            subsectors,
            nodes: lumps.nodes.clone(),
            sectors,
            sky_name,
        }
    }
}

/// Vanilla `drawseg_t` (`r_defs.h`) for per-column sprite clipping and masked mid-textures.
struct DrawSeg {
    x1: i32,
    x2: i32,
    dist: Vec<f64>,
    is_solid: bool,
    top_clip: Vec<i32>,
    bot_clip: Vec<i32>,
    sil_top: bool,
    sil_bottom: bool,
    tsil_height: f64,
    bsil_height: f64,
    /// `Some(seg_idx)` when this two-sided seg has a masked mid-texture (`R_RenderMaskedSegRange`).
    masked_seg: Option<usize>,
    /// Saved `u` texture column per screen `x` (`i32::MIN` = clipped or already drawn).
    masked_u: Vec<i32>,
}

struct RenderCtx<'a> {
    fb: &'a mut Framebuffer,
    tables: &'a ColorTables,
    level: &'a Level,
    frame: &'a RenderFrameState,
    rmap: &'a RenderMap,
    atlas: &'a TextureAtlas,
    view: ViewRect,
    detail_shift: usize,
    render_width: usize,
    vx: f64,
    vy: f64,
    vz: f64,
    angle_rad: f64,
    cos_a: f64,
    sin_a: f64,
    extralight: i32,
    fixed_colormap: Option<usize>,
    sky_vscale: f64,
    focal_x_render: f64,
    focal_y: f64,
    frustum_slope: f64,
    fuzz_ref_height: usize,
    ceiling_clip: Vec<i32>,
    floor_clip: Vec<i32>,
    solid_cols: usize,
    visplanes: &'a mut Vec<Visplane>,
    visplane_count: &'a mut usize,
    drawsegs: &'a mut Vec<DrawSeg>,
    visited_sectors: &'a mut Vec<bool>,
    fuzzpos: &'a mut usize,
    fuzz_colheight: &'a mut i32,
    mapped_lines: &'a mut Vec<bool>,
}

impl<'a> RenderCtx<'a> {
    #[inline]
    fn put_pixel(&mut self, col: usize, row: usize, px: u32) {
        let dst_y = self.view.y + row;
        let dst_x = self.view.x + (col << self.detail_shift);
        if dst_y >= self.fb.height || dst_x >= self.fb.width {
            return;
        }
        let idx = dst_y * self.fb.width + dst_x;
        self.fb.pixels[idx] = px;
        if self.detail_shift != 0 && dst_x + 1 < self.fb.width {
            self.fb.pixels[idx + 1] = px;
        }
    }

    /// Continuous 256-step variant of Vanilla `scalelight[lightnum][j]`
    /// (`r_main.c:745-759`) for walls and sprites.
    #[inline]
    fn scalelight(&self, sector_light: i16, dist: f64, contrast: i32) -> ShadeRow {
        scalelight_shade(
            self.fixed_colormap,
            self.extralight,
            sector_light,
            dist,
            contrast,
        )
    }

    /// Continuous 256-step variant of Vanilla `zlight[lightnum][j]`
    /// (`r_main.c:614-642`) for floor/ceiling planes.
    #[inline]
    fn zlight(&self, sector_light: i16, dist: f64) -> ShadeRow {
        zlight_shade(
            self.fixed_colormap,
            self.extralight,
            sector_light,
            dist,
        )
    }

    /// Conservative `R_CheckBBox` (`doom_og/r_bsp.c:381-487`): returns `false` only when
    /// the child bounding box `[top, bottom, left, right]` is entirely behind the camera,
    /// outside the horizontal frustum, or occluded by `ceiling_clip >= floor_clip`.
    fn check_bbox(&self, bbox: &[i16; 4]) -> bool {
        let top = bbox[0] as f64;
        let bottom = bbox[1] as f64;
        let left = bbox[2] as f64;
        let right = bbox[3] as f64;
        if self.vx >= left && self.vx <= right && self.vy >= bottom && self.vy <= top {
            return true;
        }
        let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
        let half_w = (self.render_width as f64) * 0.5;
        let focal_x = self.focal_x_render;
        let mut any_in_front = false;
        let mut any_behind = false;
        let mut min_sx = f64::INFINITY;
        let mut max_sx = f64::NEG_INFINITY;
        for (cx, cy) in corners {
            let dx = cx - self.vx;
            let dy = cy - self.vy;
            let tz = dx * self.cos_a + dy * self.sin_a;
            if tz <= 0.05 {
                any_behind = true;
                if any_in_front {
                    // Straddles near plane: conservatively visible.
                    return true;
                }
                continue;
            }
            any_in_front = true;
            if any_behind {
                // Straddles near plane: conservatively visible.
                return true;
            }
            let tx = dx * self.sin_a - dy * self.cos_a;
            let sx = half_w + (tx * focal_x) / tz;
            if sx < min_sx {
                min_sx = sx;
            }
            if sx > max_sx {
                max_sx = sx;
            }
        }
        if !any_in_front {
            return false;
        }
        let Some((x1, x2_excl)) = pixel_span(min_sx, max_sx, self.render_width as i32) else {
            return false;
        };
        for x in (x1 as usize)..(x2_excl as usize) {
            if self.ceiling_clip[x] < self.floor_clip[x] {
                return true;
            }
        }
        false
    }

    /// Render-only sector association for a thing: collect every sector whose
    /// linedef touches the thing's world-space AABB (plus the center point's
    /// sector), without modifying `mobj->subsector` or any sim state. This
    /// matches the "link sprites to all sectors their bounding box touches"
    /// ledge/lift flicker fix in a read-only renderer.
    fn touched_sectors_for_box(&self, wx: Fixed, wy: Fixed, radius: Fixed) -> Vec<usize> {
        let cx = fixed_to_f64(wx);
        let cy = fixed_to_f64(wy);
        let r = fixed_to_f64(radius).max(0.0);
        let minx = cx - r;
        let maxx = cx + r;
        let miny = cy - r;
        let maxy = cy + r;
        let mut sectors = Vec::with_capacity(4);
        let ss = self.level.point_in_subsector(wx, wy);
        if let Some(s) = self.level.subsectors.get(ss) {
            sectors.push(s.sector);
        }
        for ld in &self.level.lines {
            let (Some(front), back) = (ld.front_sector, ld.back_sector) else {
                continue;
            };
            let x1 = fixed_to_f64(ld.v1.x);
            let y1 = fixed_to_f64(ld.v1.y);
            let x2 = fixed_to_f64(ld.v2.x);
            let y2 = fixed_to_f64(ld.v2.y);
            if !segment_intersects_aabb(x1, y1, x2, y2, minx, miny, maxx, maxy) {
                continue;
            }
            if !sectors.contains(&front) {
                sectors.push(front);
            }
            if let Some(b) = back {
                if !sectors.contains(&b) {
                    sectors.push(b);
                }
            }
        }
        sectors
    }

    fn render_bsp_node(&mut self, node_id: u16) {
        if self.solid_cols >= self.render_width {
            return;
        }
        if (node_id & NF_SUBSECTOR) != 0 {
            let ss_idx = (node_id & !NF_SUBSECTOR) as usize;
            self.render_subsector(ss_idx);
            return;
        }
        let Some(&node) = self.rmap.nodes.get(node_id as usize) else {
            return;
        };
        let dx = self.vx - node.x as f64;
        let dy = self.vy - node.y as f64;
        let cross = dx * (node.dy as f64) - dy * (node.dx as f64);
        // Vanilla `R_PointOnSide`: `right < left` (`dy * node.dx < dx * node.dy`, i.e. `cross > 0`) is front (0)
        let front = if cross > 0.0 { 0 } else { 1 };
        self.render_bsp_node(node.children[front]);
        let back = front ^ 1;
        if self.solid_cols < self.render_width && self.check_bbox(&node.bbox[back]) {
            self.render_bsp_node(node.children[back]);
        }
    }

    /// Write/reuse a visplane entry with screen-sized `top`/`bottom` buffers.
    #[allow(clippy::too_many_arguments)]
    fn reset_visplane(
        &mut self,
        idx: usize,
        height: f64,
        pic: [u8; 8],
        is_sky: bool,
        is_ceil: bool,
        light_level: i16,
        sector_idx: usize,
        minx: i32,
        maxx: i32,
    ) {
        let len = visplane_buffer_len(self.render_width);
        if idx == self.visplanes.len() {
            self.visplanes.push(Visplane {
                height,
                pic,
                is_sky,
                is_ceil,
                light_level,
                minx,
                maxx,
                top: vec![u16::MAX; len],
                bottom: vec![0; len],
                sector_idx,
            });
        } else {
            let pl = &mut self.visplanes[idx];
            pl.height = height;
            pl.pic = pic;
            pl.is_sky = is_sky;
            pl.is_ceil = is_ceil;
            pl.light_level = light_level;
            pl.minx = minx;
            pl.maxx = maxx;
            pl.sector_idx = sector_idx;
            pl.top.clear();
            pl.top.resize(len, u16::MAX);
            pl.bottom.clear();
            pl.bottom.resize(len, 0);
        }
    }

    /// Vanilla `R_FindPlane` (`r_plane.c:217-259`).
    fn find_plane(
        &mut self,
        mut height: f64,
        pic: [u8; 8],
        is_sky: bool,
        is_ceil: bool,
        mut light_level: i16,
        sector_idx: usize,
    ) -> usize {
        if is_sky {
            height = 0.0;
            light_level = 0;
        }
        let count = *self.visplane_count;
        for i in 0..count {
            let pl = &self.visplanes[i];
            if pl.height == height
                && pl.pic == pic
                && pl.is_sky == is_sky
                && pl.is_ceil == is_ceil
                && pl.light_level == light_level
            {
                return i;
            }
        }
        let idx = count;
        let minx = self.render_width as i32;
        self.reset_visplane(
            idx, height, pic, is_sky, is_ceil, light_level, sector_idx, minx, -1,
        );
        *self.visplane_count = idx + 1;
        idx
    }

    /// Vanilla `R_CheckPlane` (`r_plane.c:265-324`).
    fn check_plane(&mut self, pl_idx: usize, start: i32, stop: i32) -> usize {
        let (height, pic, is_sky, is_ceil, light_level, sector_idx, minx, maxx) = {
            let pl = &self.visplanes[pl_idx];
            (
                pl.height,
                pl.pic,
                pl.is_sky,
                pl.is_ceil,
                pl.light_level,
                pl.sector_idx,
                pl.minx,
                pl.maxx,
            )
        };
        let (intrl, unionl) = if start < minx {
            (minx, start)
        } else {
            (start, minx)
        };
        let (intrh, unionh) = if stop > maxx {
            (maxx, stop)
        } else {
            (stop, maxx)
        };

        let mut overlap = false;
        if intrl <= intrh {
            let pl = &self.visplanes[pl_idx];
            for x in intrl..=intrh {
                let idx = x + 1;
                if idx < 0 || (idx as usize) >= pl.top.len() {
                    continue;
                }
                if pl.top[idx as usize] != u16::MAX {
                    overlap = true;
                    break;
                }
            }
        }

        if !overlap {
            let pl_mut = &mut self.visplanes[pl_idx];
            pl_mut.minx = unionl;
            pl_mut.maxx = unionh;
            return pl_idx;
        }

        let idx = *self.visplane_count;
        self.reset_visplane(
            idx, height, pic, is_sky, is_ceil, light_level, sector_idx, start, stop,
        );
        *self.visplane_count = idx + 1;
        idx
    }

    /// Vanilla `R_DrawPlanes` (`r_plane.c:367-450`): draw all collected floor/ceiling visplanes.
    fn draw_planes(&mut self) {
        let sky_tex = self.atlas.get_texture(&self.rmap.sky_name);
        let plane_count = *self.visplane_count;
        for i in 0..plane_count {
            let minx = self.visplanes[i].minx;
            let maxx = self.visplanes[i].maxx;
            if minx > maxx {
                continue;
            }
            let is_sky = self.visplanes[i].is_sky;
            let is_ceil = self.visplanes[i].is_ceil;
            let height_f = self.visplanes[i].height;
            let light_level = self.visplanes[i].light_level;
            let pic = self.visplanes[i].pic;
            let sec_idx = self.visplanes[i].sector_idx;
            let flat = if is_sky {
                None
            } else {
                self.atlas
                    .get_flat_animated(&pic, self.level.level_time)
                    .or_else(|| {
                        let svis = self.rmap.sectors.get(sec_idx)?;
                        if is_ceil {
                            svis.ceil_flat.as_ref()
                        } else {
                            svis.floor_flat.as_ref()
                        }
                    })
            };
            let plane_dz = if is_ceil {
                height_f - self.vz
            } else {
                self.vz - height_f
            };

            for x in minx..=maxx {
                let xu = x as usize;
                let top = self.visplanes[i].top[xu + 1];
                let bot = self.visplanes[i].bottom[xu + 1];
                if top == u16::MAX || top > bot {
                    continue;
                }
                let y0 = top as i32;
                let y1 = (bot as i32) + 1;
                if is_sky {
                    self.draw_sky_col(xu, y0, y1, sky_tex);
                } else {
                    self.draw_flat_col(xu, y0, y1, plane_dz, is_ceil, flat, light_level);
                }
            }
        }
    }

    fn render_subsector(&mut self, ss_idx: usize) {
        let Some(&(first, count)) = self.rmap.subsectors.get(ss_idx) else {
            return;
        };
        if count == 0 || first >= self.rmap.segs.len() {
            return;
        }
        // Vanilla `R_Subsector` (`r_bsp.c`): find floor and ceiling visplanes for this subsector
        let front_sec_idx = self.rmap.segs[first].front_sector;
        if let Some(v) = self.visited_sectors.get_mut(front_sec_idx) {
            *v = true;
        }
        let front_sec = &self.level.sectors[front_sec_idx];
        let front_vis = &self.rmap.sectors[front_sec_idx];
        let front_floor_f = self.frame.sector_floor(front_sec_idx);
        let front_ceil_f = self.frame.sector_ceiling(front_sec_idx);
        let floor_pic = front_sec.floor_pic;
        let ceil_pic = front_vis.ceil_pic;
        let ceil_is_sky = front_vis.ceil_is_sky;
        let light_level = front_sec.light_level;

        let floorplane = if front_floor_f < self.vz {
            let floor_is_sky = floor_pic.starts_with(b"F_SKY1");
            Some(self.find_plane(
                front_floor_f,
                floor_pic,
                floor_is_sky,
                false,
                light_level,
                front_sec_idx,
            ))
        } else {
            None
        };
        let ceilingplane = if front_ceil_f > self.vz || ceil_is_sky {
            Some(self.find_plane(
                front_ceil_f,
                ceil_pic,
                ceil_is_sky,
                true,
                light_level,
                front_sec_idx,
            ))
        } else {
            None
        };

        for i in first..first.saturating_add(count).min(self.rmap.segs.len()) {
            self.render_seg(i, floorplane, ceilingplane);
            if self.solid_cols >= self.render_width {
                return;
            }
        }
    }

    fn render_seg(
        &mut self,
        seg_idx: usize,
        floorplane: Option<usize>,
        ceilingplane: Option<usize>,
    ) {
        let seg = &self.rmap.segs[seg_idx];
        let front_sec = &self.level.sectors[seg.front_sector];
        let front_vis = &self.rmap.sectors[seg.front_sector];
        let front_floor = self.frame.sector_floor(seg.front_sector);
        let front_ceil = self.frame.sector_ceiling(seg.front_sector);

        // Transform endpoints into camera space (tz = forward, tx = right)
        let dx1 = seg.x1 - self.vx;
        let dy1 = seg.y1 - self.vy;
        let dx2 = seg.x2 - self.vx;
        let dy2 = seg.y2 - self.vy;

        let mut tz1 = dx1 * self.cos_a + dy1 * self.sin_a;
        let mut tx1 = dx1 * self.sin_a - dy1 * self.cos_a;
        let mut tz2 = dx2 * self.cos_a + dy2 * self.sin_a;
        let mut tx2 = dx2 * self.sin_a - dy2 * self.cos_a;
        let scroll = if seg.scrolls {
            self.frame.render_level_time
        } else {
            0.0
        };
        let mut u1 = seg.u_start + scroll;
        let mut u2 = seg.u_end + scroll;

        // Clip against the horizontal frustum planes and a tiny near epsilon
        // (tz >= 0.05). The frustum slope is `half_w / focal_x` (90 degrees at
        // 4:3, wider on widescreen targets) so geometry reaching the side bars
        // is not clipped at the old 4:3 90-degree frustum.
        let slope = self.frustum_slope;
        const NEAR: f64 = 0.05;
        if tz1 < NEAR && tz2 < NEAR {
            return;
        }
        // Left plane: tx + slope * tz >= 0
        {
            let d1 = tx1 + slope * tz1;
            let d2 = tx2 + slope * tz2;
            if d1 < 0.0 && d2 < 0.0 {
                return;
            }
            if d1 < 0.0 {
                let t = d1 / (d1 - d2);
                tx1 += t * (tx2 - tx1);
                tz1 += t * (tz2 - tz1);
                u1 += t * (u2 - u1);
            } else if d2 < 0.0 {
                let t = d2 / (d2 - d1);
                tx2 += t * (tx1 - tx2);
                tz2 += t * (tz1 - tz2);
                u2 += t * (u1 - u2);
            }
        }
        // Right plane: slope * tz - tx >= 0
        {
            let d1 = slope * tz1 - tx1;
            let d2 = slope * tz2 - tx2;
            if d1 < 0.0 && d2 < 0.0 {
                return;
            }
            if d1 < 0.0 {
                let t = d1 / (d1 - d2);
                tx1 += t * (tx2 - tx1);
                tz1 += t * (tz2 - tz1);
                u1 += t * (u2 - u1);
            } else if d2 < 0.0 {
                let t = d2 / (d2 - d1);
                tx2 += t * (tx1 - tx2);
                tz2 += t * (tz1 - tz2);
                u2 += t * (u1 - u2);
            }
        }
        // Near plane: tz >= NEAR
        if tz1 < NEAR && tz2 < NEAR {
            return;
        }
        if tz1 < NEAR {
            let t = (NEAR - tz1) / (tz2 - tz1);
            tx1 += t * (tx2 - tx1);
            u1 += t * (u2 - u1);
            tz1 = NEAR;
        } else if tz2 < NEAR {
            let t = (NEAR - tz2) / (tz1 - tz2);
            tx2 += t * (tx1 - tx2);
            u2 += t * (u1 - u2);
            tz2 = NEAR;
        }

        let half_w = (self.render_width as f64) * 0.5;
        let half_h = (self.view.height as f64) * 0.5;
        let focal_x = self.focal_x_render;
        let focal_y = self.focal_y;

        let sx1 = half_w + (tx1 * focal_x) / tz1;
        let sx2 = half_w + (tx2 * focal_x) / tz2;
        // Backface cull: in Doom, front-facing segs run left-to-right (sx1 < sx2)
        if sx1 >= sx2 {
            return;
        }

        // Unified half-open pixel-center span: fill columns whose centers
        // satisfy sx1 <= j + 0.5 < sx2. Clamped to the viewport; no
        // asymmetric EDGE_EPS bias.
        let Some((ix1, ix2_excl)) = pixel_span(sx1, sx2, self.render_width as i32) else {
            return;
        };
        let ix2 = ix2_excl - 1;

        let span = (sx2 - sx1).max(1e-6);
        let inv_z1 = 1.0 / tz1;
        let inv_z2 = 1.0 / tz2;
        let uz1 = u1 * inv_z1;
        let uz2 = u2 * inv_z2;

        let (top_name, mid_name, bot_name) = if seg.side == 0 {
            let ld = &self.level.lines[seg.linedef];
            (ld.front_top_tex, ld.front_mid_tex, ld.front_bot_tex)
        } else {
            (seg.top_tex, seg.mid_tex, seg.bot_tex)
        };
        let lt = self.level.level_time;
        let top_tex = self.atlas.get_texture_animated(&top_name, lt);
        let mid_tex = self.atlas.get_texture_animated(&mid_name, lt);
        let bot_tex = self.atlas.get_texture_animated(&bot_name, lt);

        let back_info = seg.back_sector.map(|bidx| {
            let bsec = &self.level.sectors[bidx];
            let bvis = &self.rmap.sectors[bidx];
            (
                self.frame.sector_floor(bidx),
                self.frame.sector_ceiling(bidx),
                bvis.ceil_is_sky,
                bsec.floor_pic,
                bvis.ceil_pic,
                bsec.light_level,
            )
        });

        // Vanilla `R_StoreWallRange` (`r_segs.c:529-534`):
        // hack to allow height changes in outdoor areas
        let effective_front_ceil = match back_info {
            Some((_, back_ceil, back_sky, _, _, _)) if front_vis.ceil_is_sky && back_sky => {
                back_ceil
            }
            _ => front_ceil,
        };

        // Vanilla `R_StoreWallRange` (`r_segs.c:455-567`): determine markfloor / markceiling
        let (markfloor, markceiling) = match back_info {
            None => (floorplane.is_some(), ceilingplane.is_some()),
            Some((back_floor, back_ceil, _back_sky, back_fpic, back_cpic, back_light)) => {
                if back_ceil <= front_floor || back_floor >= front_ceil {
                    (floorplane.is_some(), ceilingplane.is_some())
                } else {
                    let mf = floorplane.is_some()
                        && (back_floor != front_floor
                            || back_fpic != front_sec.floor_pic
                            || back_light != front_sec.light_level);
                    let mc = ceilingplane.is_some()
                        && (back_ceil != effective_front_ceil
                            || back_cpic != front_vis.ceil_pic
                            || back_light != front_sec.light_level);
                    (mf, mc)
                }
            }
        };

        let cplane = if markceiling {
            ceilingplane.map(|p| self.check_plane(p, ix1, ix2))
        } else {
            None
        };
        let fplane = if markfloor {
            floorplane.map(|p| self.check_plane(p, ix1, ix2))
        } else {
            None
        };

        // Vanilla `drawseg_t` silhouette setup (`r_segs.c:476-524`)
        let ds_len = (ix2 - ix1 + 1) as usize;
        let (is_solid, sil_top, sil_bottom, tsil_height, bsil_height) = match back_info {
            None => (true, true, true, f64::NEG_INFINITY, f64::INFINITY),
            Some((back_floor, back_ceil, _, _, _, _)) => {
                let mut sb = false;
                let mut bh = f64::NEG_INFINITY;
                if front_floor > back_floor {
                    sb = true;
                    bh = front_floor;
                } else if back_floor > self.vz {
                    sb = true;
                    bh = f64::INFINITY;
                }
                let mut st = false;
                let mut th = f64::INFINITY;
                if front_ceil < back_ceil {
                    st = true;
                    th = front_ceil;
                } else if back_ceil < self.vz {
                    st = true;
                    th = f64::NEG_INFINITY;
                }
                let closed = back_ceil <= front_floor || back_floor >= front_ceil;
                if back_ceil <= front_floor {
                    sb = true;
                    bh = f64::INFINITY;
                }
                if back_floor >= front_ceil {
                    st = true;
                    th = f64::NEG_INFINITY;
                }
                (closed, st, sb, th, bh)
            }
        };
        let mut ds_dist = vec![f64::INFINITY; ds_len];
        let mut ds_top_clip = vec![0i32; ds_len];
        let mut ds_bot_clip = vec![self.view.height as i32; ds_len];
        let has_masked = back_info.is_some() && mid_tex.is_some();
        let mut ds_masked_u = if has_masked {
            vec![i32::MIN; ds_len]
        } else {
            Vec::new()
        };
        let mut ds_any_drawn = false;
        let mut ds_any_closed = false;

        for x in ix1..=ix2 {
            let xu = x as usize;
            let ds_col = (x - ix1) as usize;
            let cclip = self.ceiling_clip[xu];
            let fclip = self.floor_clip[xu];
            if cclip >= fclip {
                continue;
            }

            let t = (((x as f64) + 0.5) - sx1) / span;
            let inv_z = inv_z1 + t * (inv_z2 - inv_z1);
            if inv_z <= 0.0 {
                continue;
            }
            let dist = 1.0 / inv_z;
            ds_dist[ds_col] = dist;
            ds_any_drawn = true;
            let u = ((uz1 + t * (uz2 - uz1)) * dist).floor() as i32;
            if has_masked {
                ds_masked_u[ds_col] = u;
            }
            // Exact Vanilla fake contrast (`r_segs.c:304-307`):
            // horizontal (E-W) walls darker (-1), vertical (N-S) walls brighter (+1)
            let contrast = if (seg.y1 - seg.y2).abs() < 0.01 {
                -1
            } else if (seg.x1 - seg.x2).abs() < 0.01 {
                1
            } else {
                0
            };
            let shade = self.scalelight(front_sec.light_level, dist, contrast);

            // Unified half-open vertical span for this column's pixel centers.
            let top_y =
                pixel_index(half_h - ((effective_front_ceil - self.vz) * focal_y) * inv_z);
            let bot_y =
                pixel_index(half_h - ((front_floor - self.vz) * focal_y) * inv_z);

            // 1. Mark ceiling visplane above wall
            if let Some(cp) = cplane {
                let top = cclip.max(0);
                let bottom = top_y.min(fclip).min(self.view.height as i32) - 1;
                if top <= bottom {
                    self.visplanes[cp].top[xu + 1] = top as u16;
                    self.visplanes[cp].bottom[xu + 1] = bottom as u16;
                }
            }

            // 2. Mark floor visplane below wall
            if let Some(fp) = fplane {
                let top = bot_y.max(cclip).max(0);
                let bottom = fclip.min(self.view.height as i32) - 1;
                if top <= bottom {
                    self.visplanes[fp].top[xu + 1] = top as u16;
                    self.visplanes[fp].bottom[xu + 1] = bottom as u16;
                }
            }

            // 3. Wall columns (one-sided or two-sided)
            match back_info {
                None => {
                    let y0 = top_y.max(cclip);
                    let y1 = bot_y.min(fclip);
                    if y0 < y1 {
                        let v_anchor = if (seg.flags & ML_DONTPEGBOTTOM) != 0 {
                            front_floor + mid_tex.map(|t| t.height as f64).unwrap_or(128.0)
                        } else {
                            front_ceil
                        } + seg.row_offset;
                        self.draw_tex_col(
                            xu, y0, y1, u, v_anchor, dist, focal_y, mid_tex, shade,
                        );
                    }
                    self.ceiling_clip[xu] = fclip;
                    self.solid_cols += 1;
                }
                Some((back_floor, back_ceil, back_sky, _, _, _)) => {
                    // Same pixel-center rule for the inner tier boundaries.
                    let btop_y =
                        pixel_index(half_h - ((back_ceil - self.vz) * focal_y) * inv_z);
                    let bbot_y =
                        pixel_index(half_h - ((back_floor - self.vz) * focal_y) * inv_z);

                    // Upper wall (Vanilla `r_segs.c:294`: only if `toptexture` is present)
                    let has_upper = top_tex.is_some()
                        && back_ceil < front_ceil
                        && !(front_vis.ceil_is_sky && back_sky);
                    if has_upper {
                        let u_start = top_y.max(cclip);
                        let u_end = btop_y.min(fclip);
                        if u_start < u_end {
                            let v_anchor = if (seg.flags & ML_DONTPEGTOP) != 0 {
                                front_ceil
                            } else {
                                back_ceil + top_tex.map(|t| t.height as f64).unwrap_or(128.0)
                            } + seg.row_offset;
                            self.draw_tex_col(
                                xu, u_start, u_end, u, v_anchor, dist, focal_y, top_tex, shade,
                            );
                        }
                    }

                    // Lower wall (Vanilla `r_segs.c:322`: only if `bottomtexture` is present)
                    let has_lower = bot_tex.is_some() && back_floor > front_floor;
                    if has_lower {
                        let l_start = bbot_y.max(cclip);
                        let l_end = bot_y.min(fclip);
                        if l_start < l_end {
                            let v_anchor = if (seg.flags & ML_DONTPEGBOTTOM) != 0 {
                                effective_front_ceil
                            } else {
                                back_floor
                            } + seg.row_offset;
                            self.draw_tex_col(
                                xu, l_start, l_end, u, v_anchor, dist, focal_y, bot_tex, shade,
                            );
                        }
                    }

                    // Exact Vanilla column clip window update (`r_segs.c:294-350`):
                    // only advance ceiling_clip / floor_clip when there is a tier or plane boundary.
                    if back_ceil <= front_floor || back_floor >= front_ceil {
                        self.ceiling_clip[xu] = fclip;
                        self.solid_cols += 1;
                        ds_top_clip[ds_col] = self.view.height as i32;
                        ds_bot_clip[ds_col] = 0;
                        if has_masked {
                            ds_masked_u[ds_col] = i32::MIN;
                        }
                    } else {
                        let new_cclip = if has_upper {
                            cclip.max(top_y).max(btop_y)
                        } else if markceiling {
                            cclip.max(top_y)
                        } else {
                            cclip
                        };
                        let new_fclip = if has_lower {
                            fclip.min(bot_y).min(bbot_y)
                        } else if markfloor {
                            fclip.min(bot_y)
                        } else {
                            fclip
                        };
                        if new_cclip >= new_fclip {
                            self.ceiling_clip[xu] = fclip;
                            self.solid_cols += 1;
                            ds_top_clip[ds_col] = self.view.height as i32;
                            ds_bot_clip[ds_col] = 0;
                            ds_any_closed = true;
                        } else {
                            self.ceiling_clip[xu] = new_cclip;
                            self.floor_clip[xu] = new_fclip;
                            ds_top_clip[ds_col] = new_cclip;
                            ds_bot_clip[ds_col] = new_fclip;
                        }
                    }
                }
            }
        }

        // Vanilla `R_StoreWallRange` marks `linedef->flags |= ML_MAPPED` once the
        // segment has a visible (non-occluded) screen range. Track the same fact in
        // render-side presentation state without mutating `doom_sim`.
        if ds_any_drawn {
            if let Some(seen) = self.mapped_lines.get_mut(seg.linedef) {
                *seen = true;
            }
        }

        if ds_any_drawn && (is_solid || sil_top || sil_bottom || has_masked || ds_any_closed) {
            self.drawsegs.push(DrawSeg {
                x1: ix1,
                x2: ix2,
                dist: ds_dist,
                is_solid,
                top_clip: ds_top_clip,
                bot_clip: ds_bot_clip,
                sil_top,
                sil_bottom,
                tsil_height,
                bsil_height,
                masked_seg: if has_masked { Some(seg_idx) } else { None },
                masked_u: ds_masked_u,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tex_col(
        &mut self,
        x: usize,
        y0: i32,
        y1: i32,
        u: i32,
        v_anchor: f64,
        dist: f64,
        focal_y: f64,
        tex: Option<&WallTexture>,
        shade: ShadeRow,
    ) {
        let half_h = (self.view.height as f64) * 0.5;
        let inv_focal = dist / focal_y;
        let y0 = y0.max(0);
        let y1 = y1.min(self.view.height as i32);
        let tables = self.tables;
        let row = tables.row(shade);
        if let Some(t) = tex {
            for y in y0..y1 {
                let world_z = self.vz - (((y as f64) + 0.5) - half_h) * inv_focal;
                let v = (v_anchor - world_z).floor() as i32;
                let px = row[t.sample(u, v) as usize];
                self.put_pixel(x, y as usize, px);
            }
        } else {
            let px = row[84];
            for y in y0..y1 {
                self.put_pixel(x, y as usize, px);
            }
        }
    }

    fn draw_sky_col(&mut self, x: usize, y0: i32, y1: i32, sky_tex: Option<&WallTexture>) {
        let y0 = y0.max(0);
        let y1 = y1.min(self.view.height as i32);
        let fixed_colormap = self.fixed_colormap;
        let tables = self.tables;
        if let Some(sky) = sky_tex {
            let half_w = (self.render_width as f64) * 0.5;
            let focal_x = self.focal_x_render.max(1e-9);
            let col_angle = self.angle_rad - ((((x as f64) + 0.5) - half_w) / focal_x).atan();
            let u = ((col_angle / std::f64::consts::TAU) * 1024.0).floor() as i32;
            let centery = (self.view.height as f64) * 0.5;
            let inv_scale = self.sky_vscale;
            for y in y0..y1 {
                let v = (100.0 + (((y as f64) + 0.5) - centery) * inv_scale).floor() as i32;
                let idx = sky.sample(u, v);
                // Doom's Vanilla sky path ignores fixedcolormap; apply the
                // active fixed colormap (invulnerability/infrared) here while
                // leaving normal sky on the base palette (PrBoom r_plane.c:595-596).
                let color = match fixed_colormap {
                    Some(cm) => tables.row(ShadeRow::exact_row(cm))[idx as usize],
                    None => tables.pal_u32[idx as usize],
                };
                self.put_pixel(x, y as usize, color);
            }
        } else {
            let fallback = match fixed_colormap {
                Some(cm) => tables.row(ShadeRow::exact_row(cm))[196],
                None => tables.pal_u32[196],
            };
            for y in y0..y1 {
                self.put_pixel(x, y as usize, fallback);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_flat_col(
        &mut self,
        x: usize,
        y0: i32,
        y1: i32,
        plane_dz: f64,
        is_ceil: bool,
        flat: Option<&[u8; 4096]>,
        sector_light: i16,
    ) {
        let y0 = y0.max(0);
        let y1 = y1.min(self.view.height as i32);
        if y0 >= y1 || plane_dz <= 0.01 {
            return;
        }
        let half_w = (self.render_width as f64) * 0.5;
        let half_h = (self.view.height as f64) * 0.5;
        let focal_x = self.focal_x_render.max(1e-9);
        let focal_y = self.focal_y;
        let rx = (((x as f64) + 0.5) - half_w) / focal_x;
        let dir_x = self.cos_a + rx * self.sin_a;
        let dir_y = self.sin_a - rx * self.cos_a;

        for y in y0..y1 {
            let dy = if is_ceil {
                half_h - ((y as f64) + 0.5)
            } else {
                ((y as f64) + 0.5) - half_h
            };
            if dy <= 0.0 {
                continue;
            }
            let dist = (plane_dz * focal_y) / dy;
            let shade = self.zlight(sector_light, dist);
            let color = if let Some(f) = flat {
                let wx = (self.vx + dir_x * dist).floor() as i64;
                let wy = (-self.vy - dir_y * dist).floor() as i64;
                let tx = wx.rem_euclid(64) as usize;
                let ty = wy.rem_euclid(64) as usize;
                f[ty * 64 + tx]
            } else if is_ceil {
                96
            } else {
                104
            };
            let tables = self.tables;
            let shaded = tables.row(shade)[color as usize];
            self.put_pixel(x, y as usize, shaded);
        }
    }

    /// Exact port of Vanilla `R_RenderMaskedSegRange` (`r_segs.c:103-190`):
    /// draws transparent two-sided mid-textures (fences, bars, grates) in `x1..=x2`.
    fn render_masked_seg_range(&mut self, ds_idx: usize, x1: i32, x2: i32, min_dist: f64) {
        let Some(seg_idx) = self.drawsegs[ds_idx].masked_seg else {
            return;
        };
        let seg = &self.rmap.segs[seg_idx];
        let mid_name = if seg.side == 0 {
            self.level.lines[seg.linedef].front_mid_tex
        } else {
            seg.mid_tex
        };
        let Some(tex) = self
            .atlas
            .get_texture_animated(&mid_name, self.level.level_time)
        else {
            return;
        };
        let Some(back_idx) = seg.back_sector else {
            return;
        };
        let front_sec = &self.level.sectors[seg.front_sector];
        let front_floor = self.frame.sector_floor(seg.front_sector);
        let front_ceil = self.frame.sector_ceiling(seg.front_sector);
        let back_floor = self.frame.sector_floor(back_idx);
        let back_ceil = self.frame.sector_ceiling(back_idx);

        // Vanilla `r_segs.c:144-156` vertical anchoring for masked mid-textures
        let v_anchor = if (seg.flags & ML_DONTPEGBOTTOM) != 0 {
            front_floor.max(back_floor) + (tex.height as f64)
        } else {
            front_ceil.min(back_ceil)
        } + seg.row_offset;

        // Vanilla `r_segs.c:124-127` fake contrast
        let contrast = if (seg.y1 - seg.y2).abs() < 0.01 {
            -1
        } else if (seg.x1 - seg.x2).abs() < 0.01 {
            1
        } else {
            0
        };

        let half_h = (self.view.height as f64) * 0.5;
        let focal_y = self.focal_y;
        let ds_x1 = self.drawsegs[ds_idx].x1;
        let ds_x2 = self.drawsegs[ds_idx].x2;
        let rx1 = x1.max(ds_x1);
        let rx2 = x2.min(ds_x2);

        for x in rx1..=rx2 {
            let ds_col = (x - ds_x1) as usize;
            let u = self.drawsegs[ds_idx].masked_u[ds_col];
            if u == i32::MIN {
                continue;
            }
            let dist = self.drawsegs[ds_idx].dist[ds_col];
            if dist <= min_dist {
                continue;
            }
            let ct = self.drawsegs[ds_idx].top_clip[ds_col].max(0);
            let cb = self.drawsegs[ds_idx].bot_clip[ds_col].min(self.view.height as i32);
            if ct < cb {
                let shade = self.scalelight(front_sec.light_level, dist, contrast);
                let inv_focal = dist / focal_y;
                let xu = x as usize;
                let tables = self.tables;
                let row = tables.row(shade);
                for y in ct..cb {
                    let world_z = self.vz - (((y as f64) + 0.5) - half_h) * inv_focal;
                    let v = (v_anchor - world_z).floor() as i32;
                    if let Some(color) = tex.sample_masked(u, v) {
                        let shaded = row[color as usize];
                        self.put_pixel(xu, y as usize, shaded);
                    }
                }
            }
            // Mark column as drawn (Vanilla `maskedtexturecol[dc_x] = MAXSHORT`)
            self.drawsegs[ds_idx].masked_u[ds_col] = i32::MIN;
        }
    }

    /// Vanilla `R_DrawMasked` final pass: render remaining masked mid-textures back-to-front.
    fn draw_masked_segs(&mut self) {
        for ds_idx in (0..self.drawsegs.len()).rev() {
            if self.drawsegs[ds_idx].masked_seg.is_some() {
                let x1 = self.drawsegs[ds_idx].x1;
                let x2 = self.drawsegs[ds_idx].x2;
                self.render_masked_seg_range(ds_idx, x1, x2, 0.0);
            }
        }
    }

    /// Back-to-front sprite pass (`R_ProjectSprite` / `R_DrawMasked`) for map things, missiles, and puffs.
    fn draw_things(&mut self) {
        #[derive(Clone, Copy)]
        enum SpriteSrc {
            Thing(usize),
            Missile(usize),
            Puff(usize),
            TeleportFog(usize),
        }

        let half_w = (self.render_width as f64) * 0.5;
        let half_h = (self.view.height as f64) * 0.5;
        let focal_x = self.focal_x_render;
        let focal_y = self.focal_y;

        // (source, tz, tx, world_x, world_y, world_z)
        let mut vis: Vec<(SpriteSrc, f64, f64, f64, f64, f64)> = Vec::new();
        for (ti, th) in self.level.things.iter().enumerate() {
            let frame_thing = self.frame.thing(ti);
            let active = frame_thing.map(|t| t.active).unwrap_or(th.active);
            if !active || (th.flags & doom_sim::things::MF_NOSECTOR) != 0 {
                continue;
            }
            let (wx, wy, wz) = frame_thing
                .map(|t| (t.x, t.y, t.z))
                .unwrap_or((
                    fixed_to_f64(th.x),
                    fixed_to_f64(th.y),
                    fixed_to_f64(th.z),
                ));
            let dx = wx - self.vx;
            let dy = wy - self.vy;
            let tz = dx * self.cos_a + dy * self.sin_a;
            if tz < 4.0 {
                continue;
            }
            let tx = dx * self.sin_a - dy * self.cos_a;
            if tx.abs() > tz * 4.0 {
                continue;
            }
            vis.push((SpriteSrc::Thing(ti), tz, tx, wx, wy, wz));
        }
        for (mi, m) in self.level.missiles.iter().enumerate() {
            if !m.active {
                continue;
            }
            // Legacy compacted list has no stable render identity: snap to curr.
            let wx = fixed_to_f64(m.x);
            let wy = fixed_to_f64(m.y);
            let wz = fixed_to_f64(m.z);
            let dx = wx - self.vx;
            let dy = wy - self.vy;
            let tz = dx * self.cos_a + dy * self.sin_a;
            if tz < 4.0 {
                continue;
            }
            let tx = dx * self.sin_a - dy * self.cos_a;
            if tx.abs() > tz * 4.0 {
                continue;
            }
            vis.push((SpriteSrc::Missile(mi), tz, tx, wx, wy, wz));
        }
        for (pi, p) in self.level.puffs.iter().enumerate() {
            if !p.active {
                continue;
            }
            // Compaction-safe policy: draw puffs at current state.
            let wx = fixed_to_f64(p.x);
            let wy = fixed_to_f64(p.y);
            let wz = fixed_to_f64(p.z);
            let dx = wx - self.vx;
            let dy = wy - self.vy;
            let tz = dx * self.cos_a + dy * self.sin_a;
            if tz < 4.0 {
                continue;
            }
            let tx = dx * self.sin_a - dy * self.cos_a;
            if tx.abs() > tz * 4.0 {
                continue;
            }
            vis.push((SpriteSrc::Puff(pi), tz, tx, wx, wy, wz));
        }
        for (fi, f) in self.level.teleport_fogs.iter().enumerate() {
            let ff = self.frame.fog(f.origin_id);
            let active = ff.map(|x| x.active).unwrap_or(f.active);
            if !active {
                continue;
            }
            let (wx, wy, wz) = ff
                .map(|x| (x.x, x.y, x.z))
                .unwrap_or((fixed_to_f64(f.x), fixed_to_f64(f.y), fixed_to_f64(f.z)));
            let dx = wx - self.vx;
            let dy = wy - self.vy;
            let tz = dx * self.cos_a + dy * self.sin_a;
            if tz < 4.0 {
                continue;
            }
            let tx = dx * self.sin_a - dy * self.cos_a;
            if tx.abs() > tz * 4.0 {
                continue;
            }
            vis.push((SpriteSrc::TeleportFog(fi), tz, tx, wx, wy, wz));
        }
        // Sort back-to-front (far to near)
        vis.sort_by(|a, b| b.1.total_cmp(&a.1));

        const ANG45: u32 = 0x2000_0000;
        let fuzz_cell_h = fuzz_cell_size(self.fuzz_ref_height);
        let fuzz_cell_w = fuzz_cell_h.max(1usize << self.detail_shift);
        let mut fuzzpos = *self.fuzzpos;
        let mut fuzz_colheight = *self.fuzz_colheight;

        for (src, tz, tx, wx, wy, wz) in vis {
            let (radius, fullbright, fuzzy, trans_id, patch_opt) = match src {
                SpriteSrc::Thing(ti) => {
                    let th = self.level.things[ti];
                    let thing_angle = self
                        .frame
                        .thing(ti)
                        .map(|t| t.angle)
                        .unwrap_or(th.angle);
                    let dir_bam = rad_to_bam((wy - self.vy).atan2(wx - self.vx));
                    let rot = (dir_bam
                        .wrapping_sub(thing_angle)
                        .wrapping_add((ANG45 / 2).wrapping_mul(9))
                        >> 29) as usize;
                    let frame = (th.frame & doom_sim::things::FF_FRAMEMASK) as u8;
                    let fb = (th.frame & doom_sim::things::FF_FULLBRIGHT) != 0;
                    let is_fuzzy = (th.flags & doom_sim::things::MF_SHADOW) != 0;
                    let trans = (th.flags & doom_sim::info::MF_TRANSLATION) >> 26;
                    let patch_opt = self.atlas.get_sprite(th.sprite, frame, rot);
                    (th.radius, fb, is_fuzzy, trans, patch_opt)
                }
                SpriteSrc::Missile(mi) => {
                    let m = self.level.missiles[mi];
                    let (spr, frame, fb) = m.sprite_frame();
                    let rot_spr = if !m.exploding {
                        match &spr {
                            b"MISL" => Some(doom_sim::info::SpriteNum::SPR_MISL),
                            b"FATB" => Some(doom_sim::info::SpriteNum::SPR_FATB),
                            b"MANF" => Some(doom_sim::info::SpriteNum::SPR_MANF),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let patch_opt = if let Some(spr_num) = rot_spr {
                        let dir_bam = rad_to_bam((wy - self.vy).atan2(wx - self.vx));
                        let rot = (dir_bam
                            .wrapping_sub(m.angle)
                            .wrapping_add((ANG45 / 2).wrapping_mul(9))
                            >> 29) as usize;
                        self.atlas.get_sprite(spr_num, frame, rot)
                    } else {
                        self.atlas.get_fx_sprite(spr, frame).map(|p| (p, false))
                    };
                    (m.radius, fb, false, 0, patch_opt)
                }
                SpriteSrc::Puff(pi) => {
                    let p = self.level.puffs[pi];
                    let fb = p.frame == 0;
                    (
                        Fixed::from_int(16),
                        fb,
                        false,
                        0,
                        self.atlas.get_fx_sprite(*b"PUFF", p.frame).map(|p| (p, false)),
                    )
                }
                SpriteSrc::TeleportFog(fi) => {
                    let f = self.level.teleport_fogs[fi];
                    let frame = doom_sim::weapons::TFOG_FRAMES
                        .get(f.step as usize)
                        .copied()
                        .unwrap_or(0);
                    (
                        Fixed::from_int(16),
                        true,
                        false,
                        0,
                        self.atlas.get_fx_sprite(*b"TFOG", frame).map(|p| (p, false)),
                    )
                }
            };
            let Some((patch, flip)) = patch_opt else {
                continue;
            };
            if patch.len() < 8 {
                continue;
            }
            let width = i16::from_le_bytes([patch[0], patch[1]]) as i32;
            let patch_height = i16::from_le_bytes([patch[2], patch[3]]) as i32;
            let left_offset = i16::from_le_bytes([patch[4], patch[5]]) as i32;
            let top_offset = i16::from_le_bytes([patch[6], patch[7]]) as i32;
            if width <= 0 {
                continue;
            }

            // Vanilla `R_ProjectSprite` (`doom_og/r_things.c:535-543`):
            // `spriteoffset[lump]` is not altered on flip; only column iteration is reversed.
            let scale_x = focal_x / tz;
            let scale_y = focal_y / tz;
            let screen_x = half_w + tx * scale_x;
            let sprite_left = screen_x - (left_offset as f64) * scale_x;
            let sprite_right = screen_x + ((width - left_offset) as f64) * scale_x;
            let Some((x1, x2_excl)) = pixel_span(sprite_left, sprite_right, self.render_width as i32)
            else {
                continue;
            };
            let x2 = x2_excl - 1;

            let th_z = wz;
            let top_world_z = th_z + (top_offset as f64);
            // Render-only sector association from the sprite's AABB: the sprite
            // is visible when any touched sector was visited (avoids ledge/lift
            // flicker as the center crosses a subsector boundary). Prefer the
            // center sector for lighting when it is visible, otherwise use the
            // first visited touched sector. No sim fields are modified.
            let wx_fx = f64_to_fixed(wx);
            let wy_fy = f64_to_fixed(wy);
            let center_ss = self.level.point_in_subsector(wx_fx, wy_fy);
            let center_sec = self
                .level
                .subsectors
                .get(center_ss)
                .map(|s| s.sector)
                .unwrap_or(0);
            let touched = self.touched_sectors_for_box(wx_fx, wy_fy, radius);
            let mut light_sec = None;
            for &s in &touched {
                if self.visited_sectors.get(s).copied().unwrap_or(false) {
                    if s == center_sec {
                        light_sec = Some(s);
                        break;
                    }
                    if light_sec.is_none() {
                        light_sec = Some(s);
                    }
                }
            }
            let Some(sec_idx) = light_sec else {
                continue;
            };
            let shade = if fullbright && self.fixed_colormap.is_none() {
                ShadeRow::Fixed(0)
            } else {
                self.scalelight(self.level.sectors[sec_idx].light_level, tz, 0)
            };
            let tables = self.tables;
            let shade_row = tables.row(shade);

            let ix1 = x1.max(0);
            let ix2 = x2.min((self.render_width as i32) - 1);
            if ix1 > ix2 {
                continue;
            }
            let inv_scale_x = 1.0 / scale_x;
            let inv_scale_y = 1.0 / scale_y;

            // Vanilla `R_DrawSprite` (`r_things.c`): clip sprite columns against closer drawsegs
            let span_len = (ix2 - ix1 + 1) as usize;
            let mut cliptop = vec![0i32; span_len];
            let mut clipbot = vec![self.view.height as i32; span_len];
            for ds in self.drawsegs.iter() {
                if ds.x2 < ix1 || ds.x1 > ix2 {
                    continue;
                }
                let ox1 = ix1.max(ds.x1);
                let ox2 = ix2.min(ds.x2);
                for sx in ox1..=ox2 {
                    let ds_col = (sx - ds.x1) as usize;
                    if ds.dist[ds_col] >= tz {
                        continue;
                    }
                    let sp_col = (sx - ix1) as usize;
                    if ds.is_solid || ds.top_clip[ds_col] >= ds.bot_clip[ds_col] {
                        cliptop[sp_col] = self.view.height as i32;
                        clipbot[sp_col] = 0;
                    } else {
                        if ds.sil_top && top_world_z > ds.tsil_height {
                            cliptop[sp_col] = cliptop[sp_col].max(ds.top_clip[ds_col]);
                        }
                        if ds.sil_bottom && th_z < ds.bsil_height {
                            clipbot[sp_col] = clipbot[sp_col].min(ds.bot_clip[ds_col]);
                        }
                    }
                }
            }

            // Draw any masked mid-textures behind this sprite (`dist > tz`) before drawing the sprite
            for ds_idx in (0..self.drawsegs.len()).rev() {
                if self.drawsegs[ds_idx].masked_seg.is_some() {
                    let ds_x1 = self.drawsegs[ds_idx].x1;
                    let ds_x2 = self.drawsegs[ds_idx].x2;
                    if ds_x2 >= ix1 && ds_x1 <= ix2 {
                        self.render_masked_seg_range(ds_idx, ix1, ix2, tz);
                    }
                }
            }

            if fuzzy {
                // PrBoom scaled software fuzz (`r_drawflush.inl:44-119`,
                // `r_things.c:574,624`): draw on a screen-aligned cell grid
                // (`fuzzcellsize` square blocks). A cell is flushed when its
                // rightmost native column belongs to the sprite; the entire
                // aligned cell is filled using that column's post geometry and
                // sampled at the cell's left edge (which can extend one cell
                // left of a clipped sprite bound, like PrBoom).
                reset_fuzz_col(&mut fuzzpos, fuzz_colheight, fuzz_cell_h);
                let view_x = self.view.x as i32;
                let abs_start = view_x + (ix1 << self.detail_shift);
                let abs_end = view_x + ((ix2 + 1) << self.detail_shift);
                let cell = fuzz_cell_w as i32;
                let mut cell_start = abs_start.div_euclid(cell) * cell;
                while cell_start < abs_end {
                    let cell_end = cell_start + cell;
                    let right_x = cell_end - 1;
                    if cell_start >= abs_start && cell_start < abs_end {
                        reset_fuzz_col(&mut fuzzpos, fuzz_colheight, fuzz_cell_h);
                    }
                    if right_x >= abs_start && right_x < abs_end {
                        let local_x = right_x - view_x;
                        let sx = local_x >> self.detail_shift;
                        if sx >= ix1 && sx <= ix2 {
                            let sp_col = (sx - ix1) as usize;
                            let ct = cliptop[sp_col];
                            let cb = clipbot[sp_col];
                            if ct < cb {
                                let raw_col = ((((sx as f64) + 0.5) - screen_x) * inv_scale_x
                                    + (left_offset as f64))
                                    .floor() as i32;
                                let col = if flip { width - 1 - raw_col } else { raw_col };
                                if col >= 0 && col < width {
                                    let ofs_pos = 8 + (col as usize) * 4;
                                    if ofs_pos + 4 <= patch.len() {
                                        let mut pos = u32::from_le_bytes([
                                            patch[ofs_pos],
                                            patch[ofs_pos + 1],
                                            patch[ofs_pos + 2],
                                            patch[ofs_pos + 3],
                                        ]) as usize;
                                        let cell_x_start = (cell_start - view_x).max(0);
                                        let cell_x_end =
                                            (cell_end - view_x).min(self.view.width as i32);
                                        if cell_x_start < cell_x_end {
                                            let min_y = ct.max(1);
                                            let max_y =
                                                cb.min((self.view.height as i32) - 1);
                                            let mut col_height = 0i32;
                                            let mut drew_cell = false;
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
                                                let data_end = data_start + raw_length;
                                                if data_end > patch.len() {
                                                    break;
                                                }
                                                let abs_top =
                                                    next_patch_post_top(&mut prev_top, topdelta);
                                                let length = clip_patch_post_length(
                                                    patch_height,
                                                    abs_top,
                                                    raw_length,
                                                );
                                                if length > 0 {
                                                    let post_top_z =
                                                        top_world_z - (abs_top as f64);
                                                    let post_bot_z =
                                                        post_top_z - (length as f64);
                                                    let sy0 = pixel_index(half_h - (post_top_z - self.vz) * scale_y);
                                                    let sy1 = pixel_index(half_h - (post_bot_z - self.vz) * scale_y);
                                                    let cy0 = sy0.max(min_y);
                                                    let cy1 = sy1.min(max_y);
                                                    if cy0 < cy1 {
                                                        col_height += cy1 - cy0;
                                                        fill_fuzz_run(
                                                            self.fb,
                                                            tables,
                                                            self.view,
                                                            cell_x_start,
                                                            cell_x_end,
                                                            cy0,
                                                            cy1,
                                                            fuzz_cell_h,
                                                            &mut fuzzpos,
                                                        );
                                                        drew_cell = true;
                                                    }
                                                }
                                                pos = data_end + 1;
                                            }
                                            if drew_cell {
                                                fuzz_colheight = col_height;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    cell_start = cell_end;
                }
                continue;
            }

            for sx in ix1..=ix2 {
                let xu = sx as usize;
                let sp_col = (sx - ix1) as usize;
                let ct = cliptop[sp_col];
                let cb = clipbot[sp_col];
                if ct >= cb {
                    continue;
                }
                let raw_col =
                    ((((sx as f64) + 0.5) - screen_x) * inv_scale_x + (left_offset as f64))
                        .floor() as i32;
                let col = if flip { width - 1 - raw_col } else { raw_col };
                if col < 0 || col >= width {
                    continue;
                }
                let ofs_pos = 8 + (col as usize) * 4;
                if ofs_pos + 4 > patch.len() {
                    continue;
                }
                let mut pos = u32::from_le_bytes([
                    patch[ofs_pos],
                    patch[ofs_pos + 1],
                    patch[ofs_pos + 2],
                    patch[ofs_pos + 3],
                ]) as usize;
                let mut col_height = 0i32;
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
                    let data_end = data_start + raw_length;
                    if data_end > patch.len() {
                        break;
                    }
                    let abs_top = next_patch_post_top(&mut prev_top, topdelta);
                    let length = clip_patch_post_length(patch_height, abs_top, raw_length);
                    if length > 0 {
                        let post_top_z = top_world_z - (abs_top as f64);
                        let post_bot_z = post_top_z - (length as f64);
                        let sy0 = pixel_index(half_h - (post_top_z - self.vz) * scale_y);
                        let sy1 = pixel_index(half_h - (post_bot_z - self.vz) * scale_y);
                        let cy0 = sy0.max(ct);
                        let cy1 = sy1.min(cb);
                        if cy0 < cy1 {
                            col_height += cy1 - cy0;
                        }
                        for sy in cy0..cy1 {
                            let wz = self.vz - (((sy as f64) + 0.5) - half_h) * inv_scale_y;
                            let row = (post_top_z - wz).floor() as i32;
                            if row >= 0 && (row as usize) < length {
                                let raw_px = patch[data_start + (row as usize)];
                                let pal_px = if trans_id != 0 && (0x70..=0x7f).contains(&raw_px) {
                                    match trans_id {
                                        1 => raw_px - 0x10, // Indigo/Gray (P2)
                                        2 => raw_px - 0x30, // Brown (P3)
                                        3 => raw_px - 0x50, // Red (P4)
                                        _ => raw_px,
                                    }
                                } else {
                                    raw_px
                                };
                                let px = shade_row[pal_px as usize];
                                self.put_pixel(xu, sy as usize, px);
                            }
                        }
                    }
                    pos = data_end + 1;
                }
                fuzz_colheight = col_height;
            }
        }
        *self.fuzzpos = fuzzpos;
        *self.fuzz_colheight = fuzz_colheight;
    }
}

/// Draw a single psprite (`R_DrawPSprite`), scaled and clipped to `view`.
#[allow(clippy::too_many_arguments)]
fn draw_psprite(
    fb: &mut Framebuffer,
    tables: &ColorTables,
    atlas: &TextureAtlas,
    layout: FrameLayout,
    view: ViewRect,
    detail_shift: usize,
    frame: doom_sim::weapons::PspriteFrame,
    ps_sx: f64,
    ps_sy: f64,
    weapon_shade: ShadeRow,
    fixed_colormap: Option<usize>,
    fuzzy: bool,
    fuzzpos: &mut usize,
    fuzz_colheight: &mut i32,
) {
    let Some(patch) = atlas.get_psprite(frame.sprite, frame.frame) else {
        return;
    };
    if patch.len() < 8 {
        return;
    }
    let width = i16::from_le_bytes([patch[0], patch[1]]) as i32;
    let patch_height = i16::from_le_bytes([patch[2], patch[3]]) as i32;
    let left_offset = i16::from_le_bytes([patch[4], patch[5]]) as i32;
    let top_offset = i16::from_le_bytes([patch[6], patch[7]]) as i32;
    if width <= 0 {
        return;
    }

    // Psprites keep the 4:3 content-derived scale on every target aspect,
    // anchored at the center of the 3D view (matching DSDA's full-screen-
    // centered weapon) so the weapon does not stretch on widescreen displays.
    // Vanilla `pspritescale = viewwidth / SCREENWIDTH` also shrinks the weapon
    // with reduced `screenblocks` 3..=9 views; the virtual view-width fraction
    // equals `view.width / target_width` on the full-width stage grid.
    // In the virtual 320x200 space the base is `BASEYCENTER` (100) with
    // PrBoom's high-res fix (no vanilla `+FRACUNIT/2` bias).
    let view_scale = view.width as f64 / layout.target_width.max(1) as f64;
    let scale_x =
        (layout.content.width as f64) / (VIRTUAL_WIDTH as f64) * view_scale;
    let inv_scale_x = 1.0 / scale_x;
    let scale_y =
        (layout.content.height as f64) / (VIRTUAL_HEIGHT as f64) * view_scale;
    let inv_scale_y = 1.0 / scale_y;
    let center_x = (view.width as f64) * 0.5;
    let center_y = (view.height as f64) * 0.5;
    let origin_x = ps_sx - (left_offset as f64);
    let render_w = view.width >> detail_shift;
    let block = (1usize << detail_shift) as f64;
    let sx_left_native = center_x + (origin_x - 160.0) * scale_x;
    let sx_right_native = center_x + (origin_x + width as f64 - 160.0) * scale_x;
    let Some((sprite_col0, sprite_col1)) = pixel_span(
        sx_left_native / block,
        sx_right_native / block,
        render_w as i32,
    ) else {
        return;
    };

    let shade = if let Some(cm) = fixed_colormap {
        ShadeRow::exact_row(cm)
    } else if frame.fullbright {
        ShadeRow::Fixed(0)
    } else {
        weapon_shade
    };
    let shade_row = tables.row(shade);

    let fuzz_cell_h = fuzz_cell_size(layout.content.height);
    let fuzz_cell_w = fuzz_cell_h.max(1usize << detail_shift);
    if fuzzy {
        // Psprites use the same PrBoom scaled-fuzz cell grid as world
        // sprites: screen-aligned cells flushed on their rightmost native
        // column and filled from that column's posts across the full cell.
        reset_fuzz_col(fuzzpos, *fuzz_colheight, fuzz_cell_h);
        let abs_view_x0 = view.x as i32;
        let abs_view_x1 = (view.x + view.width) as i32;
        let sprite_abs_start = abs_view_x0 + (sprite_col0 << detail_shift);
        let sprite_abs_end = abs_view_x0 + (sprite_col1 << detail_shift);
        let cell = fuzz_cell_w as i32;
        let max_y = (view.height as i32) - 1;
        let mut cell_start = abs_view_x0.div_euclid(cell) * cell;
        while cell_start < abs_view_x1 {
            let cell_end = cell_start + cell;
            let right_x = cell_end - 1;
            if cell_start >= sprite_abs_start && cell_start < sprite_abs_end {
                reset_fuzz_col(fuzzpos, *fuzz_colheight, fuzz_cell_h);
            }
            if right_x >= abs_view_x0
                && right_x < abs_view_x1
                && right_x >= sprite_abs_start
                && right_x < sprite_abs_end
            {
                let local_native = right_x - abs_view_x0;
                let vx = (local_native >> detail_shift) << detail_shift;
                let center_native = (vx as f64) + 0.5 * block;
                let virtual_x = 160.0 + (center_native - center_x) * inv_scale_x;
                let col = (virtual_x - origin_x).floor() as i32;
                if col >= 0 && col < width {
                    let ofs_pos = 8 + (col as usize) * 4;
                    if ofs_pos + 4 <= patch.len() {
                        let mut pos = u32::from_le_bytes([
                            patch[ofs_pos],
                            patch[ofs_pos + 1],
                            patch[ofs_pos + 2],
                            patch[ofs_pos + 3],
                        ]) as usize;
                        let cell_x_start = (cell_start - abs_view_x0).max(0);
                        let cell_x_end = (cell_end - abs_view_x0).min(view.width as i32);
                        if cell_x_start < cell_x_end {
                            let mut col_height = 0i32;
                            let mut drew_cell = false;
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
                                let data_end = data_start + raw_length;
                                if data_end > patch.len() {
                                    break;
                                }
                                let abs_top = next_patch_post_top(&mut prev_top, topdelta);
                                let length =
                                    clip_patch_post_length(patch_height, abs_top, raw_length);
                                if length > 0 {
                                    let base_y =
                                        ps_sy - 100.0 - (top_offset as f64) + (abs_top as f64);
                                    let sy0 = pixel_index(center_y + base_y * scale_y);
                                    let sy1 =
                                        pixel_index(center_y + (base_y + (length as f64)) * scale_y);
                                    let cy0 = sy0.max(1);
                                    let cy1 = sy1.min(max_y);
                                    if cy0 < cy1 {
                                        col_height += cy1 - cy0;
                                        fill_fuzz_run(
                                            fb,
                                            tables,
                                            view,
                                            cell_x_start,
                                            cell_x_end,
                                            cy0,
                                            cy1,
                                            fuzz_cell_h,
                                            fuzzpos,
                                        );
                                        drew_cell = true;
                                    }
                                }
                                pos = data_end + 1;
                            }
                            if drew_cell {
                                *fuzz_colheight = col_height;
                            }
                        }
                    }
                }
            }
            cell_start = cell_end;
        }
        return;
    }

    for col_idx in sprite_col0..sprite_col1 {
        let vx = (col_idx as usize) << detail_shift;
        let center_native = (vx as f64) + 0.5 * block;
        let virtual_x = 160.0 + (center_native - center_x) * inv_scale_x;
        let col = (virtual_x - origin_x).floor() as i32;
        if col < 0 || col >= width {
            continue;
        }
        let ofs_pos = 8 + (col as usize) * 4;
        if ofs_pos + 4 > patch.len() {
            break;
        }
        let mut pos = u32::from_le_bytes([
            patch[ofs_pos],
            patch[ofs_pos + 1],
            patch[ofs_pos + 2],
            patch[ofs_pos + 3],
        ]) as usize;

        let screen_x = view.x + vx;
        let mut col_height = 0i32;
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
            let data_end = data_start + raw_length;
            if data_end > patch.len() {
                break;
            }
            let abs_top = next_patch_post_top(&mut prev_top, topdelta);
            let length = clip_patch_post_length(patch_height, abs_top, raw_length);
            if length > 0 {
                let base_y = ps_sy - 100.0 - (top_offset as f64) + (abs_top as f64);
                let sy0 = pixel_index(center_y + base_y * scale_y);
                let sy1 = pixel_index(center_y + (base_y + (length as f64)) * scale_y);
                let cy0 = sy0.max(0);
                let cy1 = sy1.min(view.height as i32);
                if cy0 < cy1 {
                    col_height += cy1 - cy0;
                }
                for sy in cy0..cy1 {
                    let row = ((((sy as f64) + 0.5) - center_y) * inv_scale_y - base_y).floor()
                        as i32;
                    if row >= 0 && (row as usize) < length {
                        let dst_y = view.y + (sy as usize);
                        if dst_y >= fb.height || screen_x >= fb.width {
                            continue;
                        }
                        let dst_idx = dst_y * fb.width + screen_x;
                        let raw = patch[data_start + (row as usize)];
                        let px = shade_row[raw as usize];
                        fb.pixels[dst_idx] = px;
                        if detail_shift != 0 && screen_x + 1 < fb.width {
                            fb.pixels[dst_idx + 1] = px;
                        }
                    }
                }
            }
            pos = data_end + 1;
        }
        *fuzz_colheight = col_height;
    }
}

/// Draw all active player psprites (`R_DrawPlayerSprites`: `ps_weapon` then `ps_flash`).
fn draw_player_sprites(
    fb: &mut Framebuffer,
    tables: &ColorTables,
    body: &PlayerBody,
    level: &Level,
    frame: &RenderFrameState,
    atlas: &TextureAtlas,
    layout: FrameLayout,
    view: ViewRect,
    detail_shift: usize,
    fixed_colormap: Option<usize>,
    fuzzpos: &mut usize,
    fuzz_colheight: &mut i32,
) {
    let body_fx = f64_to_fixed(frame.view_x);
    let body_fy = f64_to_fixed(frame.view_y);
    let ss_idx = level.point_in_subsector(body_fx, body_fy);
    let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
    let sector_light = level.sectors.get(sec_idx).map(|s| s.light_level).unwrap_or(255);
    // Vanilla `R_DrawPSprite` uses `spritelights[MAXLIGHTSCALE-1]`
    // (`doom_og/r_things.c:734-735`), i.e. `startmap - 47/2`, independent of
    // the native view width. PrBoom normalizes the scalelight index to the
    // 320-wide reference table, so the weapon shade does not change with
    // resolution. The continuous 256-step derivation keeps fractional rows.
    let weapon_shade = weapon_shade(fixed_colormap, body.extralight, sector_light);

    let fuzzy = body.invisibility_tics > 4 * 32
        || (body.invisibility_tics > 0 && (body.invisibility_tics & 8) != 0);

    let ps_sx = frame.ps_sx;
    let ps_sy = frame.ps_sy;

    if let Some(frame) = body.weapons.weapon_frame(level.level_time) {
        draw_psprite(
            fb,
            tables,
            atlas,
            layout,
            view,
            detail_shift,
            frame,
            ps_sx,
            ps_sy,
            weapon_shade,
            fixed_colormap,
            fuzzy,
            fuzzpos,
            fuzz_colheight,
        );
    }
    if let Some(frame) = body.weapons.flash_frame() {
        draw_psprite(
            fb,
            tables,
            atlas,
            layout,
            view,
            detail_shift,
            frame,
            ps_sx,
            ps_sy,
            weapon_shade,
            fixed_colormap,
            fuzzy,
            fuzzpos,
            fuzz_colheight,
        );
    }
}

/// Render the 3D BSP viewport for `screenblocks` (`3..=11`) and `detail_level` (`0` = High, `1` = Low).
#[allow(clippy::too_many_arguments)]
pub fn render_viewport(
    fb: &mut Framebuffer,
    renderer: &mut ViewportRenderer,
    tables: &ColorTables,
    body: &PlayerBody,
    level: &Level,
    frame: &RenderFrameState,
    rmap: &RenderMap,
    atlas: &TextureAtlas,
    screenblocks: u8,
    detail_level: u8,
) {
    let layout = fb.layout();
    let view = ViewRect::from_layout(layout, screenblocks);
    if view.width == 0 || view.height == 0 {
        return;
    }
    let detail_shift = usize::from(detail_level != 0);
    let render_width = view.width >> detail_shift;
    if render_width == 0 {
        return;
    }
    let projection = view_projection(&layout, view, detail_shift);
    // Vanilla `skyiscale = (200 << FRACBITS) / SCREENHEIGHT`:
    // one virtual sky texel per virtual y row, referenced to the 4:3
    // content height (not target H on tall/letterboxed targets).
    let sky_vscale = VIRTUAL_HEIGHT as f64 / layout.content.height.max(1) as f64;
    let fb_width = fb.width;
    let clear_color = tables.pal_u32[0];
    for vy in 0..view.height {
        let row_start = (view.y + vy) * fb_width + view.x;
        fb.pixels[row_start..row_start + view.width].fill(clear_color);
    }
    let angle_rad = frame.body_angle_rad;
    let vz = frame.view_z;

    let fixed_colormap = if body.invulnerability_tics > 4 * 32
        || (body.invulnerability_tics > 0 && (body.invulnerability_tics & 8) != 0)
    {
        Some(32)
    } else if body.infrared_tics > 4 * 32
        || (body.infrared_tics > 0 && (body.infrared_tics & 8) != 0)
    {
        Some(1)
    } else {
        None
    };

    let mut active_visplanes: usize = 0;
    renderer.drawsegs.clear();
    renderer.visited_sectors.clear();
    renderer.visited_sectors.resize(level.sectors.len(), false);
    let (ceiling_clip, floor_clip) = initial_clip_arrays(render_width, view.height);

    let mut ctx = RenderCtx {
        fb,
        tables,
        level,
        frame,
        rmap,
        atlas,
        view,
        detail_shift,
        render_width,
        vx: frame.view_x,
        vy: frame.view_y,
        vz,
        angle_rad,
        cos_a: angle_rad.cos(),
        sin_a: angle_rad.sin(),
        extralight: body.extralight,
        fixed_colormap,
        sky_vscale,
        focal_x_render: projection.focal_x_render,
        focal_y: projection.focal_y,
        frustum_slope: projection.frustum_slope,
        fuzz_ref_height: layout.content.height,
        ceiling_clip,
        floor_clip,
        solid_cols: 0,
        visplanes: &mut renderer.visplanes,
        visplane_count: &mut active_visplanes,
        drawsegs: &mut renderer.drawsegs,
        visited_sectors: &mut renderer.visited_sectors,
        fuzzpos: &mut renderer.fuzzpos,
        fuzz_colheight: &mut renderer.fuzz_colheight,
        mapped_lines: &mut renderer.mapped_lines,
    };

    if let Some(root) = rmap.nodes.len().checked_sub(1) {
        ctx.render_bsp_node(root as u16);
    } else if !rmap.subsectors.is_empty() {
        ctx.render_subsector(0);
    }

    ctx.draw_planes();
    ctx.draw_things();
    ctx.draw_masked_segs();
    draw_player_sprites(
        ctx.fb,
        tables,
        body,
        level,
        frame,
        atlas,
        layout,
        view,
        detail_shift,
        fixed_colormap,
        ctx.fuzzpos,
        ctx.fuzz_colheight,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{test_solid_patch, Palette};
    use doom_sim::weapons::PspriteFrame;

    /// Deterministic test palette/colormap tables. Gamma 0 maps source palette
    /// index `i` to RGB `(g(i), g(i), g(i))`; indices used by these tests avoid
    /// the single gamma-0 collision (127/128).
    fn test_color_tables(colormap: &[u8]) -> ColorTables {
        // A single 768-byte palette makes missing later PLAYPAL entries clone
        // palette 0 inside `Palette::from_playpal`.
        let mut playpal = vec![0u8; 768];
        for i in 0..256 {
            let v = i as u8;
            playpal[i * 3] = v;
            playpal[i * 3 + 1] = v;
            playpal[i * 3 + 2] = v;
        }
        let pal = Palette::from_playpal(&playpal);
        ColorTables::build(&pal, colormap, 0)
    }

    #[test]
    fn hor_plus_projection_preserves_vertical_fov_and_widens_horizontally() {
        // (target W, target H, expected full-width focal_x, expected horizontal
        // half-angle tan). `focal_x = (cw / 2) * (vw / W)` = cw / 2 when the
        // view spans the full target width. Vertical focal stays 1.2x and the
        // fullscreen vertical half-angle tan stays 0.625 on every aspect.
        let cases = [
            (1440usize, 1080usize, 720.0_f64, 1.0_f64),
            (1920, 1200, 800.0, 1.2),
            (1920, 1080, 720.0, 960.0 / 720.0),
            (2560, 1080, 720.0, 1280.0 / 720.0),
            (1280, 1024, 640.0, 1.0),
        ];
        for (w, h, expected_focal, expected_h_tan) in cases {
            let layout = FrameLayout::new(w, h);
            let view = ViewRect::from_layout(layout, 11);
            let p = view_projection(&layout, view, 0);
            assert!((p.focal_x_native - expected_focal).abs() < 1e-9, "{w}x{h}");
            assert!((p.focal_x_render - expected_focal).abs() < 1e-9, "{w}x{h}");
            assert!((p.focal_y - expected_focal * 1.2).abs() < 1e-9, "{w}x{h}");
            let h_tan = p.half_w / p.focal_x_render;
            assert!((h_tan - expected_h_tan).abs() < 1e-9, "{w}x{h}");
            let v_tan = p.half_h / p.focal_y;
            assert!((v_tan - 0.625).abs() < 1e-9, "vertical FOV drifted at {w}x{h}: {v_tan}");
            assert_eq!(p.half_w, view.width as f64 * 0.5);
            assert_eq!(p.half_h, view.height as f64 * 0.5);
        }
    }

    #[test]
    fn hor_plus_projection_scales_focal_with_screenblock_view_width() {
        // Screenblocks 3..=9 preserve the wider target FOV while mapping the
        // Vanilla border layout onto the full-width stage; the focal length
        // scales with the active view width.
        let layout = FrameLayout::new(1920, 1080);
        let full = ViewRect::from_layout(layout, 10);
        let full_proj = view_projection(&layout, full, 0);
        assert!((full_proj.focal_x_native - 720.0).abs() < 1e-9);
        for blocks in 3..=9 {
            let view = ViewRect::from_layout(layout, blocks);
            let p = view_projection(&layout, view, 0);
            let expected_focal = 720.0 * view.width as f64 / 1920.0;
            assert!((p.focal_x_native - expected_focal).abs() < 1e-9, "blocks {blocks}");
            assert!((p.focal_y - expected_focal * 1.2).abs() < 1e-9, "blocks {blocks}");
            let h_tan = p.half_w / p.focal_x_render;
            assert!((h_tan - 1920.0 / 1440.0).abs() < 1e-9, "blocks {blocks}: {h_tan}");
            assert!(p.half_w < full_proj.half_w);
            assert!(p.half_h < full_proj.half_h);
            assert!(p.frustum_slope > 1.0);
        }
        // Low detail halves horizontal render columns and the horizontal focal
        // in render columns, while the native vertical focal is unchanged.
        let low = view_projection(&layout, full, 1);
        assert!((low.focal_x_render - 360.0).abs() < 1e-9);
        assert!((low.focal_y - full_proj.focal_y).abs() < 1e-9);
        assert!((low.frustum_slope - full_proj.frustum_slope).abs() < 1e-9);
    }

    #[test]
    fn lighting_normalization_is_invariant_across_target_aspects() {
        // Wall/plane/weapon lighting is anchored to the 320-wide reference and
        // never uses full target width, so equal world distances shade
        // identically on 4:3, 16:9 and 21:9 targets.
        let baseline = scalelight_shade(None, 0, 128, 100.0, 0);
        let z_baseline = zlight_shade(None, 0, 128, 240.0);
        let w_baseline = weapon_shade(None, 0, 128);
        for (w, h) in [(1440usize, 1080usize), (1920, 1080), (2560, 1080), (1280, 1024)] {
            let layout = FrameLayout::new(w, h);
            let view = ViewRect::from_layout(layout, 11);
            let _projection = view_projection(&layout, view, 0);
            assert_eq!(scalelight_shade(None, 0, 128, 100.0, 0), baseline, "{w}x{h}");
            assert_eq!(zlight_shade(None, 0, 128, 240.0), z_baseline, "{w}x{h}");
            assert_eq!(weapon_shade(None, 0, 128), w_baseline, "{w}x{h}");
        }
    }

    #[test]
    fn view_rect_maps_virtual_canvas_into_native_framebuffer() {
        let full = ViewRect::from_screenblocks(11, 1440, 1080);
        assert_eq!((full.x, full.y, full.width, full.height), (0, 0, 1440, 1080));

        let reduced = ViewRect::from_screenblocks(8, 640, 480);
        assert_eq!((reduced.x, reduced.y, reduced.width, reduced.height), (64, 48, 512, 307));

        // Every screenblock layout stays inside the full-width 3D stage and
        // matches the shared virtual boundary mapping used by 2D patches.
        let layout = FrameLayout::new(1440, 1080);
        for blocks in 3..=11 {
            let v = virtual_view_rect(blocks);
            let r = ViewRect::from_layout(layout, blocks);
            let stage = layout.gameplay_stage(blocks);
            if blocks == 11 {
                assert_eq!(
                    (r.x, r.y, r.width, r.height),
                    (stage.x, stage.y, stage.width, stage.height)
                );
                continue;
            }
            let x0 = stage.x
                + crate::render::virtual_to_native_boundary(v.x as i32, stage.width, VIRTUAL_WIDTH);
            let x1 = stage.x
                + crate::render::virtual_to_native_boundary(
                    (v.x + v.width) as i32,
                    stage.width,
                    VIRTUAL_WIDTH,
                );
            let y0 = stage.y
                + crate::render::virtual_to_native_boundary(
                    v.y as i32,
                    stage.height,
                    VIRTUAL_VIEW_HEIGHT,
                );
            let y1 = stage.y
                + crate::render::virtual_to_native_boundary(
                    (v.y + v.height) as i32,
                    stage.height,
                    VIRTUAL_VIEW_HEIGHT,
                );
            assert_eq!((r.x, r.width), (x0, x1.saturating_sub(x0)));
            assert_eq!((r.y, r.height), (y0, y1.saturating_sub(y0)));
            assert!(r.x + r.width <= 1440 && r.y + r.height <= 1080);
        }

        // 16:9 widescreen stage: reduced views stay full-stage-width-relative
        // with the Vanilla border preserved proportionally, not pillarboxed.
        let wide = FrameLayout::new(1920, 1080);
        let wide10 = ViewRect::from_layout(wide, 10);
        assert_eq!((wide10.x, wide10.y, wide10.width, wide10.height), (0, 0, 1920, 907));
        let wide8 = ViewRect::from_layout(wide, 8);
        assert!(wide8.x > 0 && wide8.x + wide8.width < 1920);
        assert!(wide8.width > 1440);
    }

    #[test]
    fn visplane_and_clip_buffers_scale_with_render_width() {
        for (render_width, view_height) in [
            (320usize, 168usize),
            (640, 400),
            (1440, 1080),
            (1920, 907),
            (2560, 907),
            (3440, 1440),
            (3840, 2160),
        ] {
            assert_eq!(visplane_buffer_len(render_width), render_width + 2);
            let (ceiling, floor) = initial_clip_arrays(render_width, view_height);
            assert_eq!(ceiling.len(), render_width);
            assert_eq!(floor.len(), render_width);
            assert!(ceiling.iter().all(|&v| v == 0));
            assert!(floor.iter().all(|&v| v == view_height as i32));
            // Sentinels at index 0 and `render_width + 1` fit (columns use x + 1).
            assert!(render_width + 1 < visplane_buffer_len(render_width));
        }
    }

    #[test]
    fn lighting_uses_continuous_256_step_rows_and_fixed_bypass() {
        // Mid-sector light 128 -> startmap 28. At 100 map units normalized
        // j = 2560/100 = 25.6, row = 28 - 12.8 = 15.2 -> level 125.
        assert_eq!(scalelight_shade(None, 0, 128, 100.0, 0), ShadeRow::Smooth(125));
        // Farther surfaces brighten (row 26.72 -> level 220); very near
        // surfaces clamp j to MAXLIGHTSCALE-1=47 (row 4.5 -> level 37).
        assert_eq!(scalelight_shade(None, 0, 128, 1000.0, 0), ShadeRow::Smooth(220));
        assert_eq!(scalelight_shade(None, 0, 128, 1.0, 0), ShadeRow::Smooth(37));
        // Fixed colormaps bypass lighting (invulnerability/infrared).
        assert_eq!(scalelight_shade(Some(32), 4, 0, 1.0, 3), ShadeRow::Invulnerable);
        assert_eq!(scalelight_shade(Some(1), 4, 0, 1.0, 3), ShadeRow::Fixed(1));
        // Extralight (+2) and fake contrast (+1) shift startmap: lightnum 10,
        // startmap 20, j=12.8, row=13.6 -> level round(13.6*255/31)=112.
        assert_eq!(
            scalelight_shade(None, 2, 112, 200.0, 1),
            ShadeRow::Smooth(112)
        );
        assert_eq!(scalelight_shade(None, 0, 255, 10.0, 0), ShadeRow::Smooth(0));
        assert_eq!(scalelight_shade(None, 0, 0, 10.0, 0), ShadeRow::Smooth(255));

        // zlight: startmap 28.
        // dist 0/16 clamp the scale subtraction to the brightest row 0.
        assert_eq!(zlight_shade(None, 0, 128, 0.0), ShadeRow::Smooth(0));
        assert_eq!(zlight_shade(None, 0, 128, 16.0), ShadeRow::Smooth(0));
        // dist 240 -> j=15, scale=10, row=23 -> level round(23*255/31)=189.
        assert_eq!(zlight_shade(None, 0, 128, 240.0), ShadeRow::Smooth(189));
        // dist 4096 clamps j=127 -> scale=1.25, row=27.375 -> level 225.
        assert_eq!(zlight_shade(None, 0, 128, 4096.0), ShadeRow::Smooth(225));
        assert_eq!(zlight_shade(Some(1), 0, 0, 0.0), ShadeRow::Fixed(1));

        // Psprites use j = 47: light 128 -> row 4.5 -> level 37.
        assert_eq!(weapon_shade(None, 0, 128), ShadeRow::Smooth(37));
        assert_eq!(weapon_shade(Some(32), 0, 128), ShadeRow::Invulnerable);
        assert_eq!(weapon_shade(None, 0, 255), ShadeRow::Smooth(0));
        assert_eq!(weapon_shade(None, 0, 0), ShadeRow::Smooth(255));
    }

    #[test]
    fn fuzz_cells_scale_and_reset_phase_by_drawn_height() {
        assert_eq!(fuzz_cell_size(200), 1);
        assert_eq!(fuzz_cell_size(201), 1);
        assert_eq!(fuzz_cell_size(300), 2);
        assert_eq!(fuzz_cell_size(400), 2);
        assert_eq!(fuzz_cell_size(480), 2);
        assert_eq!(fuzz_cell_size(600), 3);
        assert_eq!(fuzz_cell_size(1080), 5);

        let mut pos = 3usize;
        reset_fuzz_col(&mut pos, 25, 1);
        assert_eq!(pos, 28);
        reset_fuzz_col(&mut pos, 10, 4);
        assert_eq!(pos, 30);
        reset_fuzz_col(&mut pos, 0, 4);
        assert_eq!(pos, 30);
        reset_fuzz_col(&mut pos, 300, 0); // max(1) guard
        assert_eq!(pos, 30);
    }

    #[test]
    fn fill_fuzz_run_snaps_cells_and_clips_to_view() {
        let mut colormap = vec![0u8; 33 * 256];
        for c in 0..256usize {
            colormap[FUZZ_SHADE * 256 + c] = 255 - c as u8;
        }
        let tables = test_color_tables(&colormap);
        let pal_u32 = &tables.pal_u32;
        let view = ViewRect {
            x: 64,
            y: 48,
            width: 32,
            height: 20,
        };
        let mut fb = Framebuffer::new(160, 100);
        fb.clear(pal_u32, 99);
        for y in view.y..view.y + view.height {
            for x in view.x..view.x + view.width {
                fb.pixels[y * fb.width + x] = pal_u32[((x + y) % 40) as usize];
            }
        }
        // Out-of-view coordinates must be clipped, never leak into the border.
        let mut fuzzpos = 0usize;
        fill_fuzz_run(&mut fb, &tables, view, -4, 40, -2, 30, 4, &mut fuzzpos);
        for y in 0..fb.height {
            for x in 0..fb.width {
                let inside = x >= 64 && x < 96 && y >= 48 && y < 68;
                if !inside {
                    assert_eq!(
                        fb.pixels[y * fb.width + x],
                        pal_u32[99],
                        "border pixel ({x},{y})"
                    );
                }
            }
        }
        // Cells outside the view are skipped without consuming fuzz phase; the
        // 20-row view with cell 4 produces 5 cells within [48, 68).
        assert_eq!(fuzzpos, 5);

        // Deterministic cell contents: sample at cell start, ±1 row offset.
        let view2 = ViewRect {
            x: 0,
            y: 0,
            width: 40,
            height: 20,
        };
        let mut fb2 = Framebuffer::new(40, 20);
        for y in 0..20 {
            for x in 0..40 {
                fb2.pixels[y * 40 + x] = pal_u32[((x + y) % 40) as usize];
            }
        }
        let mut pos = 0usize;
        // Cell 1 samples row 4 at x 10 before any writes; cell 2 samples row 3
        // at x 10 after cell 1 has written its shaded sample across that row.
        let original_row4_x10 = fb2.pixels[4 * 40 + 10];
        let expected1 = tables.fuzz_shade(original_row4_x10);
        let expected2 = tables.fuzz_shade(expected1);
        fill_fuzz_run(&mut fb2, &tables, view2, 10, 12, 3, 5, 2, &mut pos);
        assert_eq!(pos, 2);
        assert_eq!(fb2.pixels[3 * 40 + 10], expected1);
        assert_eq!(fb2.pixels[3 * 40 + 11], expected1);
        assert_eq!(fb2.pixels[4 * 40 + 10], expected2);
        assert_eq!(fb2.pixels[4 * 40 + 11], expected2);
        assert_eq!(fb2.pixels[3 * 40 + 9], pal_u32[12]);
        assert_eq!(fb2.pixels[3 * 40 + 12], pal_u32[15]);
    }

    #[test]
    fn sky_name_follows_game_mode_and_map_or_episode() {
        let sky1 = *b"SKY1\0\0\0\0";
        let sky2 = *b"SKY2\0\0\0\0";
        let sky3 = *b"SKY3\0\0\0\0";
        let sky4 = *b"SKY4\0\0\0\0";
        // Doom II / Final Doom map progression, including savegame loads.
        for m in [1, 11] {
            assert_eq!(sky_name_for(GameMode::Commercial, 1, m), sky1);
        }
        for m in [12, 20] {
            assert_eq!(sky_name_for(GameMode::Commercial, 1, m), sky2);
        }
        for m in [21, 32] {
            assert_eq!(sky_name_for(GameMode::Commercial, 1, m), sky3);
        }
        // Doom 1 / Ultimate Doom episode progression.
        assert_eq!(sky_name_for(GameMode::Doom1, 1, 1), sky1);
        assert_eq!(sky_name_for(GameMode::Doom1, 2, 1), sky2);
        assert_eq!(sky_name_for(GameMode::Doom1, 3, 1), sky3);
        assert_eq!(sky_name_for(GameMode::Doom1, 4, 1), sky4);
    }

    #[test]
    fn psprite_scales_from_virtual_canvas_to_native_pixels() {
        let sprite = *b"WEAP";
        let frame = 0u8;
        let identity: Vec<u8> = (0..33 * 256).map(|i| (i % 256) as u8).collect();
        let tables = test_color_tables(&identity);
        let mut atlas = TextureAtlas::test_atlas(identity);
        let patch = test_solid_patch(2, 2, 0, 0, 7);
        atlas.insert_psprite_for_test(sprite, frame, patch);

        let mut fb = Framebuffer::new(640, 480);
        let layout = fb.layout();
        assert_eq!((layout.content.x, layout.content.y), (0, 0));
        assert_eq!((layout.content.width, layout.content.height), (640, 480));
        let view = ViewRect::from_layout(layout, 11);
        let mut fuzzpos = 0usize;
        let mut fuzz_colheight = 0i32;
        draw_psprite(
            &mut fb,
            &tables,
            &atlas,
            layout,
            view,
            0,
            PspriteFrame {
                sprite,
                frame,
                fullbright: true,
            },
            100.0, // origin_x in virtual 320-wide coordinates
            100.0, // ps_sy: virtual center is 100, so top lands at view center
            ShadeRow::Fixed(0),
            None,
            false,
            &mut fuzzpos,
            &mut fuzz_colheight,
        );
        // 4:3 content 640x480: scale_x = 2, scale_y = 2.4. The 2x2 patch at
        // virtual x=100 anchors at native x=320+(100-160)*2=200 (4 columns),
        // and its top at view center y=240 spans ceil(2*2.4)=5 rows.
        for y in 0..480 {
            for x in 0..640 {
                let inside = (200..204).contains(&x) && (240..245).contains(&y);
                let expected = if inside { tables.pal_u32[7] } else { 0 };
                assert_eq!(fb.pixels[y * 640 + x], expected, "pixel ({x},{y})");
            }
        }

        // Widescreen target: psprites keep their 4:3 content scale and anchor
        // at the center of the full 1920-wide view (not stretched to 1920/320).
        let mut wide_fb = Framebuffer::new(1920, 1080);
        let wide_layout = wide_fb.layout();
        assert_eq!(wide_layout.content.x, 240);
        assert_eq!(wide_layout.content.width, 1440);
        let wide_view = ViewRect::from_layout(wide_layout, 11);
        let mut fuzzpos = 0usize;
        let mut fuzz_colheight = 0i32;
        draw_psprite(
            &mut wide_fb,
            &tables,
            &atlas,
            wide_layout,
            wide_view,
            0,
            PspriteFrame {
                sprite,
                frame,
                fullbright: true,
            },
            100.0,
            100.0,
            ShadeRow::Fixed(0),
            None,
            false,
            &mut fuzzpos,
            &mut fuzz_colheight,
        );
        // scale_x = 1440/320 = 4.5, center_x = 960:
        // left edge = 960 + (100 - 160) * 4.5 = 690, width 2*4.5 = 9 px.
        // scale_y = 1080/200 = 5.4, top at center_y 540, height 2*5.4 = 10.8
        // -> ceil boundaries [540, 551).
        let mut lit = Vec::new();
        for y in 0..1080 {
            for x in 0..1920 {
                if wide_fb.pixels[y * 1920 + x] == tables.pal_u32[7] {
                    lit.push((x, y));
                }
            }
        }
        assert!(!lit.is_empty());
        let min_x = lit.iter().map(|p| p.0).min().unwrap();
        let max_x = lit.iter().map(|p| p.0).max().unwrap();
        let min_y = lit.iter().map(|p| p.1).min().unwrap();
        let max_y = lit.iter().map(|p| p.1).max().unwrap();
        assert_eq!((min_x, max_x), (690, 698));
        assert_eq!((min_y, max_y), (540, 550));

        // Reduced screenblocks (7): Vanilla `pspritescale = viewwidth / 320`
        // shrinks the weapon with the smaller virtual view (224/320 = 0.7),
        // still anchored at the view center. scale_x = 4.5*0.7 = 3.15,
        // scale_y = 5.4*0.7 = 3.78.
        let mut small_fb = Framebuffer::new(1920, 1080);
        let small_view = ViewRect::from_layout(wide_layout, 7);
        assert_eq!((small_view.x, small_view.y), (288, 151));
        assert_eq!((small_view.width, small_view.height), (1344, 605));
        let mut fuzzpos = 0usize;
        let mut fuzz_colheight = 0i32;
        draw_psprite(
            &mut small_fb,
            &tables,
            &atlas,
            wide_layout,
            small_view,
            0,
            PspriteFrame {
                sprite,
                frame,
                fullbright: true,
            },
            100.0,
            100.0,
            ShadeRow::Fixed(0),
            None,
            false,
            &mut fuzzpos,
            &mut fuzz_colheight,
        );
        let mut lit = Vec::new();
        for y in 0..1080 {
            for x in 0..1920 {
                if small_fb.pixels[y * 1920 + x] == tables.pal_u32[7] {
                    lit.push((x, y));
                }
            }
        }
        assert!(!lit.is_empty());
        let min_x = lit.iter().map(|p| p.0).min().unwrap();
        let max_x = lit.iter().map(|p| p.0).max().unwrap();
        let min_y = lit.iter().map(|p| p.1).min().unwrap();
        let max_y = lit.iter().map(|p| p.1).max().unwrap();
        // Pixel-center half-open span: local columns 483..489 (centers
        // 483.5..488.5) fill, absolute 771..=776.
        assert_eq!((min_x, max_x), (771, 776));
        // Pixel-center vertical rule: top edge at local 302.5 includes row
        // 302 (center 302.5), shifting the old ceil baseline by one row.
        assert_eq!((min_y, max_y), (453, 460));
    }

    #[test]
    fn view_border_bevels_follow_full_width_stage_grid_at_reduced_screenblocks() {
        let mut stack = WadStack::new();
        // Vanilla bevel lump headers/offsets from the IWADs.
        stack.add_single_lump("BRDR_T", test_solid_patch(8, 3, 0, -5, 10));
        stack.add_single_lump("BRDR_B", test_solid_patch(8, 3, 0, 0, 11));
        stack.add_single_lump("BRDR_L", test_solid_patch(3, 8, -5, 0, 12));
        stack.add_single_lump("BRDR_R", test_solid_patch(3, 8, 0, 0, 13));
        stack.add_single_lump("BRDR_TL", test_solid_patch(3, 3, -5, -5, 14));
        stack.add_single_lump("BRDR_TR", test_solid_patch(3, 3, 0, -5, 15));
        stack.add_single_lump("BRDR_BL", test_solid_patch(3, 3, -5, 0, 16));
        stack.add_single_lump("BRDR_BR", test_solid_patch(3, 3, 0, 0, 18));
        let flat = [17u8; 4096];
        let border = ViewBorder::load(&stack, Some(flat));

        let identity: Vec<u8> = (0..33 * 256).map(|i| (i % 256) as u8).collect();
        let tables = test_color_tables(&identity);
        let pal_u32 = &tables.pal_u32;
        let (fb_w, fb_h) = (1920usize, 1080usize);
        let layout = FrameLayout::new(fb_w, fb_h);
        let stage = layout.gameplay_stage(7);
        let v = virtual_view_rect(7);
        let view = ViewRect::from_layout(layout, 7);
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(0x00CAFEB0);
        border.draw(&mut fb, pal_u32, 7);

        let bx = |vx: i32| -> usize {
            stage.x + crate::render::virtual_to_native_boundary(vx, stage.width, VIRTUAL_WIDTH)
        };
        let by = |vy: i32| -> usize {
            stage.y
                + crate::render::virtual_to_native_boundary(vy, stage.height, VIRTUAL_VIEW_HEIGHT)
        };
        assert_eq!(
            (view.x, view.y, view.width, view.height),
            (
                bx(v.x as i32),
                by(v.y as i32),
                bx((v.x + v.width) as i32) - bx(v.x as i32),
                by((v.y + v.height) as i32) - by(v.y as i32),
            )
        );

        let check = |x0: usize, x1: usize, y0: usize, y1: usize, color: u8, label: &str| {
            for y in y0..y1 {
                for x in x0..x1 {
                    assert_eq!(
                        fb.pixels[y * fb_w + x],
                        pal_u32[color as usize],
                        "{label} pixel ({x},{y})"
                    );
                }
            }
        };

        let vx0 = v.x as i32;
        let vy0 = v.y as i32;
        let vx1 = vx0 + v.width as i32;
        let vy1 = vy0 + v.height as i32;
        // Bevels are 3 virtual units thick and hug the view edges exactly
        // (no 8x8 stretched blocks and nothing painted inside the view).
        check(bx(vx0), bx(vx1), by(vy0 - 3), by(vy0), 10, "top");
        check(bx(vx0), bx(vx1), by(vy1), by(vy1 + 3), 11, "bottom");
        check(bx(vx0 - 3), bx(vx0), by(vy0), by(vy1), 12, "left");
        check(bx(vx1), bx(vx1 + 3), by(vy0), by(vy1), 13, "right");
        check(bx(vx0 - 3), bx(vx0), by(vy0 - 3), by(vy0), 14, "top-left");
        check(bx(vx1), bx(vx1 + 3), by(vy0 - 3), by(vy0), 15, "top-right");
        check(bx(vx0 - 3), bx(vx0), by(vy1), by(vy1 + 3), 16, "bottom-left");
        check(bx(vx1), bx(vx1 + 3), by(vy1), by(vy1 + 3), 18, "bottom-right");

        // View interior stays backdrop flat, and rows/columns beyond the thin
        // bevels return to the backdrop instead of the old huge bands.
        check(view.x, view.x + view.width, view.y, view.y + view.height, 17, "view");
        check(
            bx(vx0),
            bx(vx1),
            by(vy1 + 3),
            by(vy1 + 3) + 1,
            17,
            "below bottom bevel",
        );
        check(
            bx(vx1 + 3),
            bx(vx1 + 3) + 1,
            by(vy0),
            by(vy1),
            17,
            "right of right bevel",
        );
        // The statusbar band is not part of ViewBorder.
        assert_eq!(fb.pixels[layout.statusbar_top() * fb_w + 10], 0x00CAFEB0);
    }

    #[test]
    fn statusbar_wing_border_stays_under_stbar_at_max_statusbar_screenblocks() {
        let mut stack = WadStack::new();
        stack.add_single_lump("BRDR_B", test_solid_patch(8, 3, 0, 0, 11));
        let border = ViewBorder::load(&stack, None);
        let identity: Vec<u8> = (0..33 * 256).map(|i| (i % 256) as u8).collect();
        let tables = test_color_tables(&identity);
        let pal_u32 = &tables.pal_u32;
        let sentinel = 0x00CAFEB0;

        for (fb_w, fb_h) in [(1920usize, 1080usize), (2560, 1080)] {
            let layout = FrameLayout::new(fb_w, fb_h);
            let y0 = layout.statusbar_top();
            let y1 = layout.content.y
                + crate::render::virtual_to_native_boundary(
                    171,
                    layout.content.height,
                    VIRTUAL_HEIGHT,
                );
            let mut fb = Framebuffer::new(fb_w, fb_h);
            fb.clear_u32(sentinel);
            border.draw_statusbar_wing_border(&mut fb, pal_u32, 10);
            for y in 0..fb_h {
                for x in 0..fb_w {
                    let in_wings = x < layout.content.x || x >= layout.content.right();
                    let expected = if (y0..y1).contains(&y) && in_wings {
                        pal_u32[11]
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
            // The centered 4:3 STBAR span is never touched.
            for y in y0..layout.statusbar_bottom().min(fb_h) {
                for x in layout.content.x..layout.content.right() {
                    assert_eq!(fb.pixels[y * fb_w + x], sentinel);
                }
            }
        }

        // Fullscreen without a statusbar, 4:3, and 5:4 targets without side
        // wings draw nothing.
        for (screenblocks, fb_w, fb_h) in [
            (11u8, 1920usize, 1080usize),
            (10, 640, 480),
            (10, 1280, 1024),
        ] {
            let mut fb = Framebuffer::new(fb_w, fb_h);
            fb.clear_u32(sentinel);
            border.draw_statusbar_wing_border(&mut fb, pal_u32, screenblocks);
            assert!(
                fb.pixels.iter().all(|&p| p == sentinel),
                "unexpected border at {screenblocks} / {fb_w}x{fb_h}"
            );
        }
    }

    #[test]
    fn pixel_center_spans_are_half_open_and_tile_without_gaps() {
        assert_eq!(pixel_index(0.0), 0);
        assert_eq!(pixel_index(0.5), 0); // exact center belongs to column 0
        assert_eq!(pixel_index(0.500_001), 1);
        assert_eq!(pixel_index(100.8), 101);
        assert_eq!(pixel_span(0.0, 0.4, 100), None);
        // [0, 0.5) excludes the center at 0.5 (half-open); [0, 0.6) includes it.
        assert_eq!(pixel_span(0.0, 0.5, 100), None);
        assert_eq!(pixel_span(0.0, 0.6, 100), Some((0, 1)));
        assert_eq!(pixel_span(0.0, 100.0, 100), Some((0, 100)));
        assert_eq!(pixel_span(-10.0, 100.0, 100), Some((0, 100)));
        assert_eq!(pixel_span(100.0, 120.0, 100), None);

        // Adjacent fractional intervals share their boundary with right/bottom
        // ownership: every column/row center is covered exactly once.
        let widths = [320i32, 1440, 1920];
        let boundaries = [
            -13.3, 0.0, 0.5, 0.5001, 1.49, 1.5, 1.51, 7.5, 63.25, 119.7, 319.5, 400.5,
            2500.5,
        ];
        for limit in widths {
            let mut coverage = vec![0u8; limit as usize];
            for pair in boundaries.windows(2) {
                let Some((i0, i1)) = pixel_span(pair[0], pair[1], limit) else {
                    continue;
                };
                for c in &mut coverage[i0 as usize..i1 as usize] {
                    *c += 1;
                }
            }
            // Intervals span [-13.3, 400.5), covering the full clamped width.
            assert!(
                coverage.iter().all(|&c| c == 1),
                "pixel-center spans overlapped or cracked at width {limit}: {coverage:?}"
            );
        }
    }
}
