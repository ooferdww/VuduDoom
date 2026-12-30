//! Front-to-back BSP software renderer with textured walls, flats, sky,
//! `COLORMAP` lighting, per-column occlusion (`ceilingclip`/`floorclip`), and weapon psprites.
//! Renders directly at the runtime native 4:3 framebuffer resolution.

use std::collections::HashMap;
use std::time::Instant;

use doom_sim::compat::CompatFlags;
use doom_sim::fixed::Fixed;
use doom_sim::intermission::GameMode;
use doom_sim::level::Level;
use doom_sim::player::PlayerBody;
use doom_wad::map::{
    MapLumps, MapNode, MAP_FRACBITS, MAP_FRACUNIT, ML_DONTPEGBOTTOM, ML_DONTPEGTOP, ML_MAPPED,
    NF_SUBSECTOR, NO_INDEX,
};
use doom_wad::stack::WadStack;

use crate::config::{LightingMode, SkyProjection};
use crate::render::interp::{f64_to_fixed, rad_to_bam, RenderFrameState};
use crate::render::textures::{
    normalize_name, wrap_texture_v, DecodedPatch, TextureAtlas, WallTexture,
};
use crate::render::{
    ColorTables, ContentRect, FrameLayout, Framebuffer, ShadeRow, BLACK_PIXEL, VIRTUAL_HEIGHT,
    VIRTUAL_VIEW_HEIGHT, VIRTUAL_WIDTH,
};

/// Native vertical projection relative to horizontal projection for a 4:3
/// square-pixel framebuffer. Vanilla Doom's 320x200 buffer was stretched 1.2x
/// vertically on 4:3 CRTs, so `projectiony = projectionx * 1.2`.
const PROJECTION_Y_ASPECT_4X3: f64 = 1.2;

/// Exact `value.floor() as i64` without a libm call for finite in-range
/// renderer coordinates. Truncation toward zero plus one comparison for
/// negative fractional values matches `floor()` bit-for-bit.
#[inline(always)]
fn floor_to_i64(value: f64) -> i64 {
    // SAFETY: renderer coordinates come from 16-bit map space and bounded
    // focal/dist terms, so `value` is finite and far inside the i64 range.
    // `to_int_unchecked` lets LLVM emit a plain truncating conversion without
    // Rust's saturating-cast range branches.
    debug_assert!(value.is_finite() && value.abs() < 1.0e15);
    let truncated = unsafe { value.to_int_unchecked::<i64>() };
    truncated - (value < truncated as f64) as i64
}

/// Exact `value.floor() as i32`, equivalent to `floor_to_i64(value) as i32`.
#[inline(always)]
fn floor_to_i32(value: f64) -> i32 {
    // SAFETY: same bounded renderer-coordinate domain as `floor_to_i64`.
    debug_assert!(value.is_finite() && value.abs() < 1.0e9);
    let truncated = unsafe { value.to_int_unchecked::<i32>() };
    truncated - (value < truncated as f64) as i32
}

/// Convert a sidedef texture offset in map fixed units to a sky angle offset.
#[inline]
fn sky_texture_offset_rad(texture_offset: f64) -> f64 {
    texture_offset * (std::f64::consts::TAU / 65536.0)
}

/// Vertical sky texel coordinate from a scaled row delta and column factor.
#[inline]
fn sky_row_at_delta(delta: f64, texture_mid: f64, vfactor: f64) -> i32 {
    floor_to_i32(texture_mid + delta * vfactor)
}

/// Vertical sky texel coordinate at screen row `y`.
#[inline]
fn sky_texture_row(y: usize, centery: f64, vscale: f64, texture_mid: f64) -> i32 {
    let delta = (((y as f64) + 0.5) - centery) * vscale;
    sky_row_at_delta(delta, texture_mid, 1.0)
}

/// Nugget `R_StretchSky` (`nuggetdoom/src/r_sky.c:210`) in f64 virtual-row
/// units. Returns `(mid, scaley)`; `skymid > 0` uses C signed `%` semantics.
/// When disabled, returns the original values unchanged.
pub(crate) fn stretch_short_sky(
    texture_height: f64,
    orig_mid: f64,
    orig_scaley: f64,
    enabled: bool,
) -> (f64, f64) {
    if !enabled || orig_scaley <= 0.0 {
        return (orig_mid, orig_scaley);
    }
    let skyheight = texture_height / orig_scaley;
    if skyheight < 100.0 {
        // Assume the sky is supposed to loop visibly.
        return (orig_mid, orig_scaley);
    }
    let mut skymid = orig_mid;
    if skymid > 0.0 {
        // Rust `%` on f64 matches C signed remainder (sign of dividend).
        skymid = (skymid - skyheight) % skyheight;
    }
    let skytop = skyheight + skymid;
    if skytop < 100.0 {
        return (orig_mid, orig_scaley);
    }
    let skytop_target = 200.0_f64;
    if skytop < skytop_target {
        let skyheight_target = skytop_target - skymid;
        if skyheight_target > 0.0 {
            let mid = skymid * skyheight / skyheight_target;
            let scaley = orig_scaley * skyheight / skyheight_target;
            return (mid, scaley);
        }
    }
    (orig_mid, orig_scaley)
}

/// Angular step per rendered sky column in radians. Matching the horizontal
/// step to one vertical sky texel per virtual row keeps sky texels square on
/// screen instead of slightly wide.
#[inline]
fn sky_column_angle_step(sky_vscale: f64, detail_shift: usize) -> f64 {
    (std::f64::consts::TAU / 1024.0) * sky_vscale * (1usize << detail_shift) as f64
}

/// Exact `value.ceil() as i32` without a libm call, including saturation and
/// NaN handling identical to Rust's float-to-int cast.
#[inline(always)]
fn ceil_to_i32(value: f64) -> i32 {
    if value.is_nan() {
        return 0;
    }
    if value >= i32::MAX as f64 {
        return i32::MAX;
    }
    if value <= i32::MIN as f64 {
        return i32::MIN;
    }
    // SAFETY: value is finite and strictly inside the i32 range here, so
    // truncation cannot overflow.
    let truncated = unsafe { value.to_int_unchecked::<i32>() };
    truncated + (value > truncated as f64) as i32
}

/// Selected brightmap draw state for one texture/flat/sprite draw call.
/// `mask` indexes the source texture palette index; `row`/`index_row` are the
/// active colormap's unshaded row 0 (`ShadeRow::Fixed(0)`).
#[derive(Clone, Copy)]
struct BrightLookup<'t, 'm> {
    mask: &'m [u8; 256],
    row: &'t [u32; 256],
    index_row: &'t [u8; 256],
    raw_row: Option<&'t [u8]>,
}

#[inline]
fn make_bright_lookup<'t, 'm>(
    tables: &'t ColorTables,
    view_colormap: usize,
    fixed_colormap: Option<usize>,
    track_indices: bool,
    mask: Option<&'m [u8; 256]>,
) -> Option<BrightLookup<'t, 'm>> {
    let mask = mask?;
    // Fixed colormaps (invulnerability/infrared) use the same row for both
    // normal and bright samples, so brightmaps have no visible effect.
    if fixed_colormap.is_some() {
        return None;
    }
    let shade = ShadeRow::Fixed(0);
    Some(BrightLookup {
        mask,
        row: tables.row_for_colormap(view_colormap, shade),
        index_row: if track_indices {
            tables.index_row_for_colormap(view_colormap, shade)
        } else {
            &ZERO_INDEX_ROW
        },
        raw_row: tables.raw_colormap_row(view_colormap, shade),
    })
}

#[inline(always)]
fn shade_pixel(
    mask_src: usize,
    row: &[u32; 256],
    bright: Option<BrightLookup<'_, '_>>,
) -> u32 {
    match bright {
        Some(b) if b.mask[mask_src] != 0 => b.row[mask_src],
        _ => row[mask_src],
    }
}

#[inline(always)]
fn shade_pixel_index(
    mask_src: usize,
    out_src: usize,
    row: &[u32; 256],
    index_row: &[u8; 256],
    bright: Option<BrightLookup<'_, '_>>,
) -> (u32, u8) {
    match bright {
        Some(b) if b.mask[mask_src] != 0 => (b.row[out_src], b.index_row[out_src]),
        _ => (row[out_src], index_row[out_src]),
    }
}

/// Shade a wall source index with brightmap presence and palette-index
/// tracking resolved at compile time.
#[inline(always)]
fn shade_wall_pixel<const BRIGHT: bool, const TRACK: bool>(
    src: usize,
    row: &[u32; 256],
    index_row: &[u8; 256],
    bright: &BrightLookup<'_, '_>,
) -> (u32, u8) {
    if BRIGHT {
        if bright.mask[src] != 0 {
            return (
                bright.row[src],
                if TRACK { bright.index_row[src] } else { 0 },
            );
        }
    }
    (row[src], if TRACK { index_row[src] } else { 0 })
}

/// Sample one column pixel for a power-of-two-height wall texture.
/// Returns the shaded RGB and the corresponding base-palette index.
#[inline(always)]
fn sample_wall_pow2<const BRIGHT: bool, const TRACK: bool>(
    v_anchor: f64,
    world_z: f64,
    col: &[u8],
    height_mask: usize,
    row: &[u32; 256],
    index_row: &[u8; 256],
    bright: &BrightLookup<'_, '_>,
) -> (u32, u8) {
    let v = floor_to_i32(v_anchor - world_z);
    let ty = ((v as u32) as usize) & height_mask;
    // SAFETY: `ty` is masked into `0..height` and `col.len() == height`;
    // `src` is a u8 so it is always within the fixed 256-entry rows.
    unsafe {
        let src = *col.get_unchecked(ty) as usize;
        shade_wall_pixel::<BRIGHT, TRACK>(src, row, index_row, bright)
    }
}

/// Sample one column pixel for a non-power-of-two-height wall texture.
/// Returns the shaded RGB and the corresponding base-palette index.
#[inline(always)]
fn sample_wall_wrapped<const BRIGHT: bool, const TRACK: bool>(
    v_anchor: f64,
    world_z: f64,
    col: &[u8],
    height: usize,
    row: &[u32; 256],
    index_row: &[u8; 256],
    bright: &BrightLookup<'_, '_>,
) -> (u32, u8) {
    let v = floor_to_i32(v_anchor - world_z);
    let ty = wrap_texture_v(v, height);
    // SAFETY: `wrap_texture_v` returns a row in `0..height` matching `col`,
    // and `src` is a u8 within the fixed 256-entry colormap rows.
    unsafe {
        let src = *col.get_unchecked(ty) as usize;
        shade_wall_pixel::<BRIGHT, TRACK>(src, row, index_row, bright)
    }
}

/// Dummy index row used when palette-index tracking is disabled (cl2-4 and
/// Boom frames without translucent sources). Its values are never written to
/// the framebuffer, so the compiler eliminates the index lookups.
static ZERO_INDEX_ROW: [u8; 256] = [0u8; 256];

/// Identity palette-index row used when a sky plane has no fixed colormap
/// remap (`fixed_sky_index_row == None`), preserving `out_idx = src`.
static IDENTITY_INDEX_ROW: [u8; 256] = {
    let mut row = [0u8; 256];
    let mut i = 0usize;
    while i < 256 {
        row[i] = i as u8;
        i += 1;
    }
    row
};

/// Dummy lookup used only on the monomorphized `BRIGHT = false` paths, where
/// the reference is never dereferenced.
static ZERO_U32_ROW: [u32; 256] = [0u32; 256];
static DUMMY_BRIGHT: BrightLookup<'static, 'static> = BrightLookup {
    mask: &ZERO_INDEX_ROW,
    row: &ZERO_U32_ROW,
    index_row: &ZERO_INDEX_ROW,
    raw_row: None,
};

/// Sample one contiguous row window of a sky plane with all per-plane loop
/// invariants (cylindrical projection, power-of-two texture wrap, and
/// palette-index tracking) monomorphized. Every f64 formula is unchanged from
/// the original inline loop.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn render_sky_run<const TRACK: bool, const CYL: bool, const POW2: bool>(
    xs: usize,
    len: usize,
    sky_delta: f64,
    sky_mid: f64,
    sky_y: usize,
    sky_vfactor: &[f64],
    sky_col: &[usize],
    columns: &[u8],
    sky_height: usize,
    sky_height_mask: usize,
    dst: &mut [u32],
    dst_idx: &mut [u8],
    color_row: &[u32; 256],
    index_row: &[u8; 256],
) {
    for off in 0..len {
        let x = xs + off;
        // SAFETY: the caller bounds `xs..xs+len` to the prepared sky column
        // tables and `dst`/`dst_idx` length; `sy` is wrapped into the sky
        // texture height and `sky_col[x]` is within the texture width, so the
        // column lookup stays inside `columns`. `src` is a u8 indexing a
        // 256-entry colormap row.
        unsafe {
            let sy = if CYL {
                let v = sky_row_at_delta(
                    sky_delta,
                    sky_mid,
                    *sky_vfactor.get_unchecked(x),
                );
                if POW2 {
                    ((v as u32) as usize) & sky_height_mask
                } else {
                    wrap_texture_v(v, sky_height)
                }
            } else {
                sky_y
            };
            let col_idx = *sky_col.get_unchecked(x);
            let src = *columns.get_unchecked(col_idx * sky_height + sy);
            *dst.get_unchecked_mut(off) = *color_row.get_unchecked(src as usize);
            if TRACK {
                *dst_idx.get_unchecked_mut(off) =
                    *index_row.get_unchecked(src as usize);
            }
        }
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn draw_sky_window<const TRACK: bool>(
    xs: usize,
    len: usize,
    cylindrical: bool,
    sky_height_pow2: bool,
    sky_delta: f64,
    sky_mid: f64,
    sky_y: usize,
    sky_vfactor: &[f64],
    sky_col: &[usize],
    columns: &[u8],
    sky_height: usize,
    sky_height_mask: usize,
    dst: &mut [u32],
    dst_idx: &mut [u8],
    color_row: &[u32; 256],
    index_row: &[u8; 256],
) {
    match (cylindrical, sky_height_pow2) {
        (true, true) => render_sky_run::<TRACK, true, true>(
            xs,
            len,
            sky_delta,
            sky_mid,
            sky_y,
            sky_vfactor,
            sky_col,
            columns,
            sky_height,
            sky_height_mask,
            dst,
            dst_idx,
            color_row,
            index_row,
        ),
        (true, false) => render_sky_run::<TRACK, true, false>(
            xs,
            len,
            sky_delta,
            sky_mid,
            sky_y,
            sky_vfactor,
            sky_col,
            columns,
            sky_height,
            sky_height_mask,
            dst,
            dst_idx,
            color_row,
            index_row,
        ),
        (false, true) => render_sky_run::<TRACK, false, true>(
            xs,
            len,
            sky_delta,
            sky_mid,
            sky_y,
            sky_vfactor,
            sky_col,
            columns,
            sky_height,
            sky_height_mask,
            dst,
            dst_idx,
            color_row,
            index_row,
        ),
        (false, false) => render_sky_run::<TRACK, false, false>(
            xs,
            len,
            sky_delta,
            sky_mid,
            sky_y,
            sky_vfactor,
            sky_col,
            columns,
            sky_height,
            sky_height_mask,
            dst,
            dst_idx,
            color_row,
            index_row,
        ),
    }
}

/// One deferred wall tier draw for the 4-column row-major batch. The exact
/// per-pixel f64 sampling from `draw_tex_col` is retained at flush time; only
/// the framebuffer write order changes (4 adjacent columns written per row).
#[derive(Clone, Copy)]
struct WallBatchCmd {
    col: u8,
    tier: u8,
    y0: i32,
    y1: i32,
    u: i32,
    v_anchor: f64,
    inv_focal: f64,
    shade: ShadeRow,
}

struct WallBatch {
    start_x: usize,
    cols: u8,
    cmd_len: usize,
    cmds: [WallBatchCmd; 12],
}

impl WallBatch {
    fn new() -> Self {
        Self {
            start_x: 0,
            cols: 0,
            cmd_len: 0,
            cmds: [WallBatchCmd {
                col: 0,
                tier: 0,
                y0: 0,
                y1: 0,
                u: 0,
                v_anchor: 0.0,
                inv_focal: 0.0,
                shade: ShadeRow::Invulnerable,
            }; 12],
        }
    }
}

/// Number of adjacent wall columns buffered into one row-major write group.
/// Sixteen truecolor pixels fill one 64-byte cache line, mirroring DSDA's
/// 4-column 8-bit quad flush while matching our 32-bit framebuffer.
const WALL_GROUP_COLS: usize = 16;
/// A two-sided wall column can queue an upper and a lower tier, so reserve
/// two entries per buffered column.
const WALL_GROUP_MAX_ENTRIES: usize = WALL_GROUP_COLS * 2;

/// One-pixel column sources used for missing (`tex=None`) and zero-sized
/// textures. Sampling them through the normal pow2 path yields the same
/// constant source index as the direct wall writer without a per-pixel branch.
static MISSING_WALL_COL: [u8; 1] = [84];
static ZERO_WALL_COL: [u8; 1] = [0];

/// One deferred wall tier with all context needed to sample it exactly like
/// `draw_tex_col_impl`. Columns are only grouped while their screen x values
/// are contiguous, so `start_x + dst_col` is the destination column; upper and
/// lower tiers of a two-sided wall share the same `dst_col` and stay in draw
/// order.
#[derive(Clone, Copy)]
struct WallColDraw<'a> {
    dst_col: usize,
    y0: i32,
    y1: i32,
    inv_focal: f64,
    v_anchor: f64,
    col: &'a [u8],
    height: usize,
    pow2: bool,
    row: &'a [u32; 256],
    index_row: &'a [u8; 256],
    bright: Option<BrightLookup<'a, 'a>>,
}

impl<'a> WallColDraw<'a> {
    fn empty() -> Self {
        Self {
            dst_col: 0,
            y0: 0,
            y1: 0,
            inv_focal: 0.0,
            v_anchor: 0.0,
            col: &[],
            height: 0,
            pow2: false,
            row: &ZERO_U32_ROW,
            index_row: &ZERO_INDEX_ROW,
            bright: None,
        }
    }
}

struct WallGroup<'a> {
    cols: [WallColDraw<'a>; WALL_GROUP_MAX_ENTRIES],
    len: usize,
    col_count: usize,
    start_x: usize,
    next_x: usize,
}

impl<'a> WallGroup<'a> {
    fn new() -> Self {
        Self {
            cols: [WallColDraw::empty(); WALL_GROUP_MAX_ENTRIES],
            len: 0,
            col_count: 0,
            start_x: 0,
            next_x: 0,
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    fn reset(&mut self) {
        self.len = 0;
        self.col_count = 0;
    }
}

/// Sample one wall texel using the exact same f64 expression sequence as
/// `draw_tex_col_impl` (`world_z = vz - z * inv_focal`, `floor(v_anchor -
/// world_z)`) and the same texture/shading lookup order.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn sample_group_pixel<const BRIGHT: bool, const TRACK: bool, const POW2: bool>(
    inv_focal: f64,
    v_anchor: f64,
    vz: f64,
    z: f64,
    col: &[u8],
    height_or_mask: usize,
    row: &[u32; 256],
    index_row: &[u8; 256],
    bright: Option<BrightLookup<'_, '_>>,
) -> (u32, u8) {
    let world_z = vz - z * inv_focal;
    let v = floor_to_i32(v_anchor - world_z);
    let ty = if POW2 {
        ((v as u32) as usize) & height_or_mask
    } else {
        wrap_texture_v(v, height_or_mask)
    };
    // SAFETY: `col.len() == height`, `ty` is masked/wrapped into `0..height`,
    // and `src` is a u8 indexing the fixed 256-entry shading rows.
    let src = unsafe { *col.get_unchecked(ty) as usize };
    if BRIGHT {
        if let Some(b) = bright {
            if b.mask[src] != 0 {
                return (
                    b.row[src],
                    if TRACK { b.index_row[src] } else { 0 },
                );
            }
        }
    }
    (row[src], if TRACK { index_row[src] } else { 0 })
}

/// Write all buffered wall columns in row-major blocks of four rows. Within a
/// block, the four destination cache lines stay resident in L1 while each
/// column's metadata is loaded once and its four pixels are sampled together;
/// this keeps the per-column arithmetic and ILP of the direct writer while
/// filling adjacent framebuffer pixels in one cache line.
#[allow(clippy::too_many_arguments)]
fn draw_wall_group_entries<const BRIGHT: bool, const TRACK: bool, const ALL_POW2: bool>(
    cols: &[WallColDraw<'_>],
    n: usize,
    start_dst_x: usize,
    view_y: usize,
    fb_width: usize,
    pixels: *mut u32,
    indices: *mut u8,
    vz: f64,
    half_h: f64,
) {
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for c in &cols[..n] {
        if c.y0 < min_y {
            min_y = c.y0;
        }
        if c.y1 > max_y {
            max_y = c.y1;
        }
    }
    if min_y >= max_y {
        return;
    }
    let stride = fb_width;
    let stride2 = stride * 2;
    let stride3 = stride * 3;
    let stride4 = stride * 4;
    let mut block_y = min_y;
    let mut base0 = (view_y + min_y as usize) * stride + start_dst_x;
    while block_y + 4 <= max_y {
        // Same per-row values the direct writer produces from its y0 seed
        // (all operands are integer/half-integer, so adding 1.0 is exact).
        let z0 = (block_y as f64) + 0.5 - half_h;
        let z1 = z0 + 1.0;
        let z2 = z0 + 2.0;
        let z3 = z0 + 3.0;
        // SAFETY: this full block lies inside the clipped fb row range and
        // `start_dst_x..start_dst_x + n` lies inside the fb width.
        let p0 = unsafe { pixels.add(base0) };
        let p1 = unsafe { pixels.add(base0 + stride) };
        let p2 = unsafe { pixels.add(base0 + stride2) };
        let p3 = unsafe { pixels.add(base0 + stride3) };
        let (q0, q1, q2, q3) = if TRACK {
            // SAFETY: same bounds as the pixel pointers above.
            unsafe {
                let q0 = indices.add(base0);
                (
                    q0,
                    q0.add(stride),
                    q0.add(stride2),
                    q0.add(stride3),
                )
            }
        } else {
            (indices, indices, indices, indices)
        };
        let block_end = block_y + 4;
        for i in 0..n {
            let c = &cols[i];
            if c.y1 <= block_y || c.y0 >= block_end {
                continue;
            }
            let dst_col = c.dst_col;
            let inv_focal = c.inv_focal;
            let v_anchor = c.v_anchor;
            let col = c.col;
            let height = c.height;
            let row = c.row;
            let index_row = if TRACK { c.index_row } else { &ZERO_INDEX_ROW };
            let bright = if BRIGHT { c.bright } else { None };
            let k0 = if c.y0 > block_y {
                (c.y0 - block_y) as usize
            } else {
                0
            };
            let k1 = if c.y1 < block_end {
                (c.y1 - block_y) as usize
            } else {
                4
            };
            if ALL_POW2 || c.pow2 {
                let mask = height - 1;
                if k0 == 0 && k1 == 4 {
                    let (px0, ix0) = sample_group_pixel::<BRIGHT, TRACK, true>(
                        inv_focal, v_anchor, vz, z0, col, mask, row, index_row, bright,
                    );
                    let (px1, ix1) = sample_group_pixel::<BRIGHT, TRACK, true>(
                        inv_focal, v_anchor, vz, z1, col, mask, row, index_row, bright,
                    );
                    let (px2, ix2) = sample_group_pixel::<BRIGHT, TRACK, true>(
                        inv_focal, v_anchor, vz, z2, col, mask, row, index_row, bright,
                    );
                    let (px3, ix3) = sample_group_pixel::<BRIGHT, TRACK, true>(
                        inv_focal, v_anchor, vz, z3, col, mask, row, index_row, bright,
                    );
                    // SAFETY: active column and full block are inside fb bounds.
                    unsafe {
                        *p0.add(dst_col) = px0;
                        *p1.add(dst_col) = px1;
                        *p2.add(dst_col) = px2;
                        *p3.add(dst_col) = px3;
                        if TRACK {
                            *q0.add(dst_col) = ix0;
                            *q1.add(dst_col) = ix1;
                            *q2.add(dst_col) = ix2;
                            *q3.add(dst_col) = ix3;
                        }
                    }
                } else {
                    for k in k0..k1 {
                        let (zk, pk, qk) = match k {
                            0 => (z0, p0, q0),
                            1 => (z1, p1, q1),
                            2 => (z2, p2, q2),
                            _ => (z3, p3, q3),
                        };
                        let (px, ix) = sample_group_pixel::<BRIGHT, TRACK, true>(
                            inv_focal, v_anchor, vz, zk, col, mask, row, index_row, bright,
                        );
                        // SAFETY: active row and column are inside fb bounds.
                        unsafe {
                            *pk.add(dst_col) = px;
                            if TRACK {
                                *qk.add(dst_col) = ix;
                            }
                        }
                    }
                }
            } else {
                if k0 == 0 && k1 == 4 {
                    let (px0, ix0) = sample_group_pixel::<BRIGHT, TRACK, false>(
                        inv_focal, v_anchor, vz, z0, col, height, row, index_row, bright,
                    );
                    let (px1, ix1) = sample_group_pixel::<BRIGHT, TRACK, false>(
                        inv_focal, v_anchor, vz, z1, col, height, row, index_row, bright,
                    );
                    let (px2, ix2) = sample_group_pixel::<BRIGHT, TRACK, false>(
                        inv_focal, v_anchor, vz, z2, col, height, row, index_row, bright,
                    );
                    let (px3, ix3) = sample_group_pixel::<BRIGHT, TRACK, false>(
                        inv_focal, v_anchor, vz, z3, col, height, row, index_row, bright,
                    );
                    // SAFETY: active column and full block are inside fb bounds.
                    unsafe {
                        *p0.add(dst_col) = px0;
                        *p1.add(dst_col) = px1;
                        *p2.add(dst_col) = px2;
                        *p3.add(dst_col) = px3;
                        if TRACK {
                            *q0.add(dst_col) = ix0;
                            *q1.add(dst_col) = ix1;
                            *q2.add(dst_col) = ix2;
                            *q3.add(dst_col) = ix3;
                        }
                    }
                } else {
                    for k in k0..k1 {
                        let (zk, pk, qk) = match k {
                            0 => (z0, p0, q0),
                            1 => (z1, p1, q1),
                            2 => (z2, p2, q2),
                            _ => (z3, p3, q3),
                        };
                        let (px, ix) = sample_group_pixel::<BRIGHT, TRACK, false>(
                            inv_focal, v_anchor, vz, zk, col, height, row, index_row, bright,
                        );
                        // SAFETY: active row and column are inside fb bounds.
                        unsafe {
                            *pk.add(dst_col) = px;
                            if TRACK {
                                *qk.add(dst_col) = ix;
                            }
                        }
                    }
                }
            }
        }
        block_y += 4;
        base0 += stride4;
    }
    // Final partial block (at most three rows).
    if block_y < max_y {
        let remaining = (max_y - block_y) as usize;
        for i in 0..n {
            let c = &cols[i];
            // A column clipped above `block_y` must not write into this block,
            // and `c.y1 - block_y` would otherwise cast negative to usize.
            if c.y1 <= block_y || c.y0 >= max_y {
                continue;
            }
            let k0 = if c.y0 > block_y {
                (c.y0 - block_y) as usize
            } else {
                0
            };
            let k1 = if c.y1 < max_y {
                (c.y1 - block_y) as usize
            } else {
                remaining
            };
            if k0 >= k1 {
                continue;
            }
            let inv_focal = c.inv_focal;
            let v_anchor = c.v_anchor;
            let col = c.col;
            let height = c.height;
            let row = c.row;
            let index_row = if TRACK { c.index_row } else { &ZERO_INDEX_ROW };
            let bright = if BRIGHT { c.bright } else { None };
            for k in k0..k1 {
                let zk = ((block_y + k as i32) as f64) + 0.5 - half_h;
                let (px, ix) = if ALL_POW2 || c.pow2 {
                    let mask = height - 1;
                    sample_group_pixel::<BRIGHT, TRACK, true>(
                        inv_focal, v_anchor, vz, zk, col, mask, row, index_row, bright,
                    )
                } else {
                    sample_group_pixel::<BRIGHT, TRACK, false>(
                        inv_focal, v_anchor, vz, zk, col, height, row, index_row, bright,
                    )
                };
                let off = base0 + k * stride + c.dst_col;
                // SAFETY: block_y + k < max_y is inside the clipped fb rows and
                // `start_dst_x + c.dst_col` is inside fb_width.
                unsafe {
                    *pixels.add(off) = px;
                    if TRACK {
                        *indices.add(off) = ix;
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct WallBatchScratch {
    /// `[row * 4 + column]` sampled RGB values (L1-resident tile).
    px: Vec<u32>,
    /// `[row * 4 + column]` palette indices when tracking is active.
    idx: Vec<u8>,
    /// Per-row 4-bit mask of columns written in the current batch.
    mask: Vec<u8>,
}

/// The 4-column deferred wall batch was benchmarked slower than the direct
/// per-column wall writer on the native-resolution audit path. Keep the code
/// available for benchmarking, but skip its per-frame scratch maintenance.
const WALL_BATCH_PATH: bool = false;

/// Enable the cross-segment 16-column row-major wall write group.
const WALL_GROUP_PATH: bool = true;
/// Temporary measurement switch: skip wall pixel writes.
const WALL_DRAW_SKIP: bool = false;

/// Sample one deferred wall-tier command into the 4-column scratch tile using
/// the exact same f64 texel sampling as `draw_tex_col`.
#[allow(clippy::too_many_arguments)]
fn sample_wall_cmd_into_scratch<const TRACK_INDICES: bool>(
    cmd: &WallBatchCmd,
    slot: usize,
    tex: Option<&WallTexture>,
    row: &[u32; 256],
    index_row: &[u8; 256],
    vz: f64,
    half_h: f64,
    y0: i32,
    y1_write: i32,
    scratch: &mut WallBatchScratch,
) {
    if y0 >= y1_write {
        return;
    }
    let mut z = (y0 as f64) + 0.5 - half_h;
    let row_base = tex.and_then(|t| {
        if t.width > 0 && t.height > 0 {
            let x_tex = t.wrap_u(cmd.u);
            Some((x_tex * t.height, t))
        } else {
            None
        }
    });
    if let Some((col_base, t)) = row_base {
        let height = t.height;
        let col = &t.columns[col_base..col_base + height];
        let bit = 1u8 << slot;
        if height.is_power_of_two() {
            let height_mask = height - 1;
            for y in y0..y1_write {
                let world_z = vz - z * cmd.inv_focal;
                let (px, out_idx) = sample_wall_pow2::<false, TRACK_INDICES>(
                    cmd.v_anchor,
                    world_z,
                    col,
                    height_mask,
                    row,
                    index_row,
                    &DUMMY_BRIGHT,
                );
                let off = (y as usize) * 4 + slot;
                scratch.px[off] = px;
                if TRACK_INDICES {
                    scratch.idx[off] = out_idx;
                }
                scratch.mask[y as usize] |= bit;
                z += 1.0;
            }
        } else {
            for y in y0..y1_write {
                let world_z = vz - z * cmd.inv_focal;
                let (px, out_idx) = sample_wall_wrapped::<false, TRACK_INDICES>(
                    cmd.v_anchor,
                    world_z,
                    col,
                    height,
                    row,
                    index_row,
                    &DUMMY_BRIGHT,
                );
                let off = (y as usize) * 4 + slot;
                scratch.px[off] = px;
                if TRACK_INDICES {
                    scratch.idx[off] = out_idx;
                }
                scratch.mask[y as usize] |= bit;
                z += 1.0;
            }
        }
    } else {
        // Missing texture uses palette idx 84; zero-sized textures behave
        // like `sample()` returning 0 (matches `draw_tex_col`).
        let src = if tex.is_some() { 0 } else { 84 };
        let constant = row[src];
        let constant_idx = index_row[src];
        let bit = 1u8 << slot;
        for y in y0..y1_write {
            let off = (y as usize) * 4 + slot;
            scratch.px[off] = constant;
            if TRACK_INDICES {
                scratch.idx[off] = constant_idx;
            }
            scratch.mask[y as usize] |= bit;
        }
    }
}

/// Flush up to 4 adjacent wall columns row-major from the scratch tile into
/// the framebuffer. Output values and per-column overwrite order are identical
/// to writing each column directly.
#[allow(clippy::too_many_arguments)]
fn flush_wall_batch(
    fb: &mut Framebuffer,
    tables: &ColorTables,
    view: ViewRect,
    view_colormap: usize,
    vz: f64,
    track_indices: bool,
    batch: &mut WallBatch,
    tier_texs: &[Option<&WallTexture>; 3],
    scratch: &mut WallBatchScratch,
) {
    let view_h = view.height as i32;
    if batch.cmd_len != 0 {
        let view_h_usize = view.height;
        let needed = view_h_usize * 4;
        if scratch.px.len() < needed {
            scratch.px.resize(needed, 0);
        }
        if track_indices && scratch.idx.len() < needed {
            scratch.idx.resize(needed, 0);
        }
        if scratch.mask.len() < view_h_usize {
            scratch.mask.resize(view_h_usize, 0);
        }
        let fb_width = fb.width;
        let fb_height = fb.height;
        let half_h = (view.height as f64) * 0.5;
        let fb_rows = fb_height.saturating_sub(view.y);
        let max_y_write = view_h.min(fb_rows.min(i32::MAX as usize) as i32);
        let mut min_y = view_h;
        let mut max_y = -1i32;
        for ci in 0..batch.cmd_len {
            let cmd = batch.cmds[ci];
            let x = batch.start_x + cmd.col as usize;
            let dst_x = view.x + x;
            if dst_x >= fb_width {
                continue;
            }
            let y0 = cmd.y0.max(0);
            let y1 = cmd.y1.min(view_h);
            let y1_write = y1.min(max_y_write);
            if y0 >= y1_write {
                continue;
            }
            min_y = min_y.min(y0);
            max_y = max_y.max(y1_write - 1);
            let row = tables.row_for_colormap(view_colormap, cmd.shade);
            let tex = tier_texs[cmd.tier as usize];
            if track_indices {
                let index_row = tables.index_row_for_colormap(view_colormap, cmd.shade);
                sample_wall_cmd_into_scratch::<true>(
                    &cmd,
                    cmd.col as usize,
                    tex,
                    row,
                    index_row,
                    vz,
                    half_h,
                    y0,
                    y1_write,
                    scratch,
                );
            } else {
                sample_wall_cmd_into_scratch::<false>(
                    &cmd,
                    cmd.col as usize,
                    tex,
                    row,
                    &ZERO_INDEX_ROW,
                    vz,
                    half_h,
                    y0,
                    y1_write,
                    scratch,
                );
            }
        }
        if min_y <= max_y {
            for y in min_y..=max_y {
                let mask = scratch.mask[y as usize];
                if mask == 0 {
                    continue;
                }
                let base = (view.y + y as usize) * fb_width + view.x + batch.start_x;
                let off = (y as usize) * 4;
                let mut bits = mask;
                while bits != 0 {
                    let slot = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let dst = base + slot;
                    fb.pixels[dst] = scratch.px[off + slot];
                    if track_indices {
                        fb.palette_indices[dst] = scratch.idx[off + slot];
                    }
                }
            }
            for y in min_y..=max_y {
                scratch.mask[y as usize] = 0;
            }
        }
    }
    batch.cmd_len = 0;
    batch.cols = 0;
}

/// Sample one flat pixel from already-derived camera-space ray direction with
/// brightmap presence and palette-index tracking resolved at compile time.
/// Returns the shaded RGB and the corresponding base-palette index.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn sample_flat_pixel_impl<const BRIGHT: bool, const TRACK: bool>(
    flat: &[u8; 4096],
    row: &[u32; 256],
    index_row: &[u8; 256],
    bright: &BrightLookup<'_, '_>,
    vx: f64,
    neg_vy: f64,
    dx: f64,
    dy: f64,
    dist: f64,
) -> (u32, u8) {
    let wx = floor_to_i32(vx + dx * dist);
    let wy = floor_to_i32(neg_vy - dy * dist);
    let tx = ((wx as u32) as usize) & 63;
    let ty = ((wy as u32) as usize) & 63;
    let src = flat[(ty << 6) | tx] as usize;
    shade_wall_pixel::<BRIGHT, TRACK>(src, row, index_row, bright)
}

/// Write one native-resolution flat span (detail shift 0) in row-major order,
/// monomorphized on brightmap presence and palette-index tracking.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn render_flat_row<const BRIGHT: bool, const TRACK: bool>(
    flat: &[u8; 4096],
    row_run: &[u32; 256],
    index_run: &[u8; 256],
    bright: &BrightLookup<'_, '_>,
    vx_run: f64,
    neg_vy: f64,
    dist_run: f64,
    dst: &mut [u32],
    dst_idx: &mut [u8],
    dx_run: &[f64],
    dy_run: &[f64],
) {
    let mut dst_chunks = dst.chunks_exact_mut(4);
    let mut dst_idx_chunks = dst_idx.chunks_exact_mut(4);
    let mut dx_chunks = dx_run.chunks_exact(4);
    let mut dy_chunks = dy_run.chunks_exact(4);
    for (((dst4, idx4), dx4), dy4) in (&mut dst_chunks)
        .zip(&mut dst_idx_chunks)
        .zip(&mut dx_chunks)
        .zip(&mut dy_chunks)
    {
        let (p0, i0) = sample_flat_pixel_impl::<BRIGHT, TRACK>(
            flat, row_run, index_run, bright, vx_run, neg_vy, dx4[0], dy4[0], dist_run,
        );
        let (p1, i1) = sample_flat_pixel_impl::<BRIGHT, TRACK>(
            flat, row_run, index_run, bright, vx_run, neg_vy, dx4[1], dy4[1], dist_run,
        );
        let (p2, i2) = sample_flat_pixel_impl::<BRIGHT, TRACK>(
            flat, row_run, index_run, bright, vx_run, neg_vy, dx4[2], dy4[2], dist_run,
        );
        let (p3, i3) = sample_flat_pixel_impl::<BRIGHT, TRACK>(
            flat, row_run, index_run, bright, vx_run, neg_vy, dx4[3], dy4[3], dist_run,
        );
        dst4[0] = p0;
        dst4[1] = p1;
        dst4[2] = p2;
        dst4[3] = p3;
        if TRACK {
            idx4[0] = i0;
            idx4[1] = i1;
            idx4[2] = i2;
            idx4[3] = i3;
        }
    }
    let dst_tail = dst_chunks.into_remainder();
    let idx_tail = dst_idx_chunks.into_remainder();
    let dx_tail = dx_chunks.remainder();
    let dy_tail = dy_chunks.remainder();
    for (((dst_px, dst_idx_px), &dx), &dy) in dst_tail
        .iter_mut()
        .zip(idx_tail)
        .zip(dx_tail)
        .zip(dy_tail)
    {
        let (px, out_idx) = sample_flat_pixel_impl::<BRIGHT, TRACK>(
            flat, row_run, index_run, bright, vx_run, neg_vy, dx, dy, dist_run,
        );
        *dst_px = px;
        if TRACK {
            *dst_idx_px = out_idx;
        }
    }
}

/// One 64x64 flat plus a box-filtered mip pyramid (64, 32, 16, 8, 4, 2, 1
/// texels per side), quantized back to palette indices in unshaded PLAYPAL
/// RGB space. Level 0 is the exact source flat, so magnified / close-up flats
/// remain pixel-sharp like Vanilla. Each level is padded to 4096 bytes so
/// hot-path indexing can mask instead of bounds-checking a sized slice.
struct FlatMips {
    levels: [Box<[u8; 4096]>; 7],
}

impl FlatMips {
    fn build(base: &[u8; 4096], pal: &[u32; 256]) -> Self {
        let mut levels: [Box<[u8; 4096]>; 7] =
            std::array::from_fn(|_| Box::new([0u8; 4096]));
        levels[0].copy_from_slice(base);
        for level in 1..=6usize {
            let size = 64 >> level;
            let block = 1usize << level;
            let area = (block * block) as u32;
            let half = area / 2;
            for ty in 0..size {
                for tx in 0..size {
                    let mut sr = 0u32;
                    let mut sg = 0u32;
                    let mut sb = 0u32;
                    for by in 0..block {
                        let row_start = (ty * block + by) * 64 + tx * block;
                        for bx in 0..block {
                            let rgb = pal[base[row_start + bx] as usize];
                            sr += (rgb >> 16) & 0xFF;
                            sg += (rgb >> 8) & 0xFF;
                            sb += rgb & 0xFF;
                        }
                    }
                    let r = ((sr + half) / area) as i32;
                    let g = ((sg + half) / area) as i32;
                    let b = ((sb + half) / area) as i32;
                    let mut best = 0usize;
                    let mut best_d = i32::MAX;
                    for (idx, &color) in pal.iter().enumerate() {
                        let dr = (((color >> 16) & 0xFF) as i32) - r;
                        let dg = (((color >> 8) & 0xFF) as i32) - g;
                        let db = ((color & 0xFF) as i32) - b;
                        let d = dr * dr + dg * dg + db * db;
                        if d < best_d {
                            best_d = d;
                            best = idx;
                            if d == 0 {
                                break;
                            }
                        }
                    }
                    levels[level][ty * size + tx] = best as u8;
                }
            }
        }
        Self { levels }
    }
}

/// Maximum vertical footprint samples per flat pixel (anisotropic cap).
const MAX_FLAT_TAPS: usize = 8;

/// Per-row anisotropic flat filter setup. Floors/ceilings have a highly
/// anisotropic screen-space footprint: the horizontal texel step is
/// `dist / focal_x`, while the vertical (depth) step is `(dist / dy) *
/// |ray_dir|`. An isotropic mip alone destroys horizontal detail, so the mip
/// level prefilters the minor (horizontal) axis (with the vertical axis capped
/// to `MAX_FLAT_TAPS` prefiltered texels), and the remaining vertical extent
/// is integrated with evenly spaced taps along the row's depth direction.
#[derive(Clone, Copy)]
struct FlatFilter {
    level: usize,
    taps: usize,
    first_dist: f64,
    step: f64,
}

#[inline]
fn flat_filter_for_row(
    dist: f64,
    focal_x: f64,
    dy: f64,
    is_ceil: bool,
    max_dir: f64,
) -> FlatFilter {
    let dstep = (dist / dy) * if is_ceil { 1.0 } else { -1.0 };
    let horiz = dist / focal_x;
    let vert = (dist / dy) * max_dir;
    let base = horiz.max(vert / MAX_FLAT_TAPS as f64);
    let level = if base <= 1.0 {
        0
    } else {
        (base.log2().ceil() as usize).min(6)
    };
    let mip = (1u32 << level) as f64;
    let taps = ((vert / mip).ceil() as usize).clamp(1, MAX_FLAT_TAPS);
    let first_dist = if taps > 1 {
        let inv_n = 1.0 / taps as f64;
        dist + (0.5 * inv_n - 0.5) * dstep
    } else {
        dist
    };
    FlatFilter {
        level,
        taps,
        first_dist,
        step: if taps > 1 { dstep } else { 0.0 },
    }
}

/// Average a fixed number `N` of evenly spaced taps along one flat pixel's
/// vertical footprint. `N` is a const generic so the loop fully unrolls.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn sample_flat_taps<const N: usize>(
    tex: &[u8; 4096],
    coord_shift: u32,
    row_shift: u32,
    mask: u32,
    row: &[u32; 256],
    bright: Option<BrightLookup<'_, '_>>,
    vx: f64,
    neg_vy: f64,
    dx: f64,
    dy: f64,
    first_dist: f64,
    step: f64,
) -> u32 {
    let mut sr = 0u32;
    let mut sg = 0u32;
    let mut sb = 0u32;
    let mut wx = vx + dx * first_dist;
    let mut wy = neg_vy - dy * first_dist;
    let step_x = dx * step;
    let step_y = -dy * step;
    for _ in 0..N {
        let tx = ((floor_to_i32(wx) as u32) >> coord_shift) & mask;
        let ty = ((floor_to_i32(wy) as u32) >> coord_shift) & mask;
        let idx = (((ty << row_shift) | tx) as usize) & 4095;
        let color = shade_pixel(tex[idx] as usize, row, bright);
        sr += (color >> 16) & 0xFF;
        sg += (color >> 8) & 0xFF;
        sb += color & 0xFF;
        wx += step_x;
        wy += step_y;
    }
    let inv = ((65536 + (N as u32) / 2) / N as u32).max(1);
    let r = ((sr * inv + 32768) >> 16) & 0xFF;
    let g = ((sg * inv + 32768) >> 16) & 0xFF;
    let b = ((sb * inv + 32768) >> 16) & 0xFF;
    (r << 16) | (g << 8) | b
}

/// Bilinear sample of one flat mip level in shaded RGB. `coord_shift` is the
/// mip block size as a power of two, so a world texel coordinate `f` maps to
/// `f / 2^coord_shift - 0.5` in mip-texel-center space (level 0 keeps the
/// half-texel alignment of the nearest path).
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn sample_flat_bilinear(
    tex: &[u8; 4096],
    coord_shift: u32,
    row_shift: u32,
    mask: u32,
    row: &[u32; 256],
    bright: Option<BrightLookup<'_, '_>>,
    fx: f64,
    fy: f64,
) -> u32 {
    let inv_block = 1.0 / ((1u32 << coord_shift) as f64);
    let u = fx * inv_block - 0.5;
    let v = fy * inv_block - 0.5;
    let ix = floor_to_i32(u);
    let iy = floor_to_i32(v);
    let frac_x = (u - ix as f64).clamp(0.0, 1.0);
    let frac_y = (v - iy as f64).clamp(0.0, 1.0);
    let wx = (frac_x * 256.0) as u32;
    let wy = (frac_y * 256.0) as u32;
    let wx0 = 256 - wx;
    let wy0 = 256 - wy;

    let tx0 = (ix as u32) & mask;
    let ty0 = (iy as u32) & mask;
    let tx1 = (tx0 + 1) & mask;
    let ty1 = (ty0 + 1) & mask;
    let row0 = (ty0 << row_shift) as usize;
    let row1 = (ty1 << row_shift) as usize;
    let c00 = shade_pixel(tex[row0 | tx0 as usize] as usize, row, bright);
    let c01 = shade_pixel(tex[row0 | tx1 as usize] as usize, row, bright);
    let c10 = shade_pixel(tex[row1 | tx0 as usize] as usize, row, bright);
    let c11 = shade_pixel(tex[row1 | tx1 as usize] as usize, row, bright);

    // Blend packed R/B pairs and G separately. Each weighted sum stays below
    // 65536 per channel (weights sum to 256), so packed channels never carry.
    let rb00 = c00 & 0x00FF00FF;
    let rb01 = c01 & 0x00FF00FF;
    let rb10 = c10 & 0x00FF00FF;
    let rb11 = c11 & 0x00FF00FF;
    let top_rb = ((rb00 * wx0 + rb01 * wx) >> 8) & 0x00FF00FF;
    let bot_rb = ((rb10 * wx0 + rb11 * wx) >> 8) & 0x00FF00FF;
    let rb = ((top_rb * wy0 + bot_rb * wy) >> 8) & 0x00FF00FF;

    let g00 = (c00 >> 8) & 0xFF;
    let g01 = (c01 >> 8) & 0xFF;
    let g10 = (c10 >> 8) & 0xFF;
    let g11 = (c11 >> 8) & 0xFF;
    let top_g = (g00 * wx0 + g01 * wx) >> 8;
    let bot_g = (g10 * wx0 + g11 * wx) >> 8;
    let g = ((top_g * wy0 + bot_g * wy) >> 8) & 0xFF;

    (rb & 0x00FF0000) | (g << 8) | (rb & 0xFF)
}

/// Anisotropic flat sample: bilinear magnification when the footprint fits in
/// one mip texel, otherwise average the row's vertical footprint taps.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn sample_flat_pixel_filtered(
    tex: &[u8; 4096],
    coord_shift: u32,
    row_shift: u32,
    mask: u32,
    row: &[u32; 256],
    bright: Option<BrightLookup<'_, '_>>,
    vx: f64,
    neg_vy: f64,
    dx: f64,
    dy: f64,
    filter: &FlatFilter,
) -> u32 {
    if filter.taps == 1 {
        let fx = vx + dx * filter.first_dist;
        let fy = neg_vy - dy * filter.first_dist;
        return sample_flat_bilinear(tex, coord_shift, row_shift, mask, row, bright, fx, fy);
    }
    macro_rules! sample {
        ($n:literal) => {
            sample_flat_taps::<$n>(
                tex,
                coord_shift,
                row_shift,
                mask,
                row,
                bright,
                vx,
                neg_vy,
                dx,
                dy,
                filter.first_dist,
                filter.step,
            )
        };
    }
    match filter.taps {
        2 => sample!(2),
        3 => sample!(3),
        4 => sample!(4),
        5 => sample!(5),
        6 => sample!(6),
        7 => sample!(7),
        _ => sample!(8),
    }
}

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
    // The gameplay stage spans the full target width only for Hor+ widescreen;
    // otherwise it is confined to the centered 4:3-safe content width. Scaling
    // the focal length by `view.width / stage.width` preserves Vanilla framing
    // when the stage is 4:3 (Widescreen OFF / 5:4 letterboxed) and extends the
    // horizontal FOV only for true Hor+ widescreen.
    let stage_w = if layout.hor_plus() {
        layout.target_width.max(1)
    } else {
        layout.content.width.max(1)
    } as f64;
    let content_w = layout.content.width as f64;
    let focal_x_native = (content_w * 0.5) * (view.width as f64 / stage_w);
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
#[allow(dead_code)] // Retained for clip-buffer and layout tests.
fn initial_clip_arrays(render_width: usize, view_height: usize) -> (Vec<i32>, Vec<i32>) {
    (vec![0; render_width], vec![view_height as i32; render_width])
}

/// Unified half-open pixel-center fill rule (`UNCAPPED_AUDIT.md` Ã‚Â§6.2):
/// a continuous coordinate `c` lies in the first pixel/column whose center
/// `i + 0.5` is at or past it: `ceil(c - 0.5)`.
#[inline]
fn pixel_index(coord: f64) -> i32 {
    ceil_to_i32(coord - 0.5)
}

/// `pixel_index` for finite wall-column projections. Clamping to a range far
/// beyond the viewport preserves every downstream max/min/clip decision while
/// letting the conversion stay unchecked and branchless.
#[inline(always)]
fn pixel_index_bounded(coord: f64) -> i32 {
    let v = (coord - 0.5).max(-1_000_000.0).min(1_000_000.0);
    // SAFETY: clamping bounds `v` well inside the i32 range.
    let truncated = unsafe { v.to_int_unchecked::<i32>() };
    truncated + (v > truncated as f64) as i32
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

/// Exact `(x.round().clamp(0.0, 255.0)) as u8` for finite `x` without a libm
/// `round` call. Ties round away from zero (up for positive values), matching
/// `f64::round`; NaN/negative map to 0 and values rounding to >=256 clamp to
/// 255 exactly like the original cast sequence.
#[inline(always)]
fn round_clamped_0_255_to_u8(x: f64) -> u8 {
    if !(x > 0.0) {
        return 0;
    }
    if x >= 255.5 {
        return 255;
    }
    // SAFETY: x is finite and in (0.0, 255.5) here, so truncation cannot
    // overflow; positive value means truncation equals floor.
    let truncated = unsafe { x.to_int_unchecked::<i32>() };
    let frac = x - truncated as f64;
    (truncated + (frac >= 0.5) as i32) as u8
}

/// Convert a continuous source-row coordinate (`0.0..=31.0`, 0 brightest)
/// into the 256-level smooth lighting LUT.
#[inline(always)]
fn smooth_shade_row(row_f: f64) -> ShadeRow {
    let level = round_clamped_0_255_to_u8(row_f * 255.0 / 31.0);
    ShadeRow::Smooth(level)
}

/// Nugget quantized light-table parameters for a lighting mode. `Interpolated`
/// keeps Vudu's existing continuous 256-step derivation and returns `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct QuantizedLightParams {
    seg_shift: u32,
    scale_shift: u32,
    z_shift: u32,
    levels: i32,
    bright: i32,
    max_scale: i32,
    max_z: i32,
    rows: i32,
}

impl QuantizedLightParams {
    #[inline]
    fn for_mode(mode: LightingMode) -> Option<Self> {
        match mode {
            LightingMode::Vanilla => Some(Self {
                seg_shift: 4,
                scale_shift: 12,
                z_shift: 20,
                levels: 16,
                bright: 1,
                max_scale: 48,
                max_z: 128,
                rows: 32,
            }),
            LightingMode::Smooth => Some(Self {
                seg_shift: 3,
                scale_shift: 12,
                z_shift: 17,
                levels: 32,
                bright: 2,
                max_scale: 48,
                max_z: 1024,
                rows: 32,
            }),
            LightingMode::TrueColor => Some(Self {
                seg_shift: 0,
                scale_shift: 9,
                z_shift: 14,
                levels: 256,
                bright: 16,
                max_scale: 384,
                max_z: 8192,
                rows: 256,
            }),
            LightingMode::Interpolated => None,
        }
    }

    /// Nugget `R_InitLightTables`: `startmap = ((levels - bright - lightnum) *
    /// 2) * rows / levels`. For every supported quantized mode `rows` is
    /// either `levels` (factor 2) or `2 * levels` (factor 4), so the exact
    /// result avoids a runtime integer division.
    #[inline]
    fn startmap(self, lightnum: i32) -> i32 {
        let span = self.levels - self.bright - lightnum;
        if self.rows == self.levels {
            span * 2
        } else {
            span * 4
        }
    }

    /// Decode a quantized colormap row into a `ShadeRow`. Vanilla/Smooth use
    /// exact COLORMAP rows; True-Color uses the 256-row True-Color ramp.
    #[inline]
    fn row_shade(self, level: i32) -> ShadeRow {
        let level = level.max(0).min(self.rows - 1);
        if self.rows == 32 {
            ShadeRow::Fixed(level as u8)
        } else {
            ShadeRow::Smooth(level as u8)
        }
    }

    #[inline]
    fn wall_index(self, dist: f64) -> i32 {
        // `R_GetLightIndex`: raw = scale * (160 << FRACBITS) /
        // lightfocallength, then `>> LIGHTSCALESHIFT`. With a 320-wide
        // reference this normalizes to `(160 / dist) << 16`.
        // Folding the exact power-of-two `1 << scale_shift` into the integer
        // numerator gives the identical IEEE quotient without a multiply.
        let numerator = ((160u32 * 65536) >> self.scale_shift) as f64;
        let raw = numerator / dist.max(1e-6);
        let clamped = raw.max(0.0).min((self.max_scale - 1) as f64);
        // SAFETY: min/max yields a finite value in `0..max_scale`, well inside
        // i32; `to_int_unchecked` avoids Rust's saturating `as` checks.
        unsafe { clamped.to_int_unchecked::<i32>() }
    }

    #[inline]
    fn z_light_level(self, startmap: i32, dist: f64) -> i32 {
        // zlight index = `(distance_fixed >> LIGHTZSHIFT)`, clamped to
        // `MAXLIGHTZ - 1`. `scale = FixedDiv(160 << FRACBITS, (j+1) <<
        // LIGHTZSHIFT)`, then `level = startmap - (scale >> LIGHTSCALESHIFT) / 2`.
        let z_divisor = (1u64 << self.z_shift) as f64;
        let z_f = (dist.max(0.0) * 65536.0) / z_divisor;
        let clamped = z_f.max(0.0).min((self.max_z - 1) as f64);
        // SAFETY: clamped is finite in `0..max_z`, well inside i32.
        let j = unsafe { clamped.to_int_unchecked::<i32>() };
        let scale = (160u64 << (32 - self.z_shift - self.scale_shift)) / (j + 1) as u64;
        startmap - (scale / 2) as i32
    }
}

#[inline]
fn scale_light_lightnum(
    params: QuantizedLightParams,
    extralight: i32,
    sector_light: i16,
    contrast: i32,
) -> i32 {
    let base = (sector_light.max(0).min(255) as i32) >> params.seg_shift;
    (base + extralight * params.bright + contrast * params.bright)
        .max(0)
        .min(params.levels - 1)
}

/// Segment/sprite-invariant part of `scalelight_shade`: fixed-colormap
/// bypass, continuous Interpolated start map, or quantized Nugget start map.
/// Only the distance-dependent index/row work remains per column.
#[derive(Clone, Copy, Debug, PartialEq)]
enum PreparedScaleLight {
    Fixed(ShadeRow),
    Smooth { startmap_f: f64 },
    Quantized {
        params: QuantizedLightParams,
        startmap: i32,
    },
}

impl PreparedScaleLight {
    #[inline]
    fn new(
        mode: LightingMode,
        fixed_colormap: Option<usize>,
        extralight: i32,
        sector_light: i16,
        contrast: i32,
    ) -> Self {
        if let Some(cm) = fixed_colormap {
            return Self::Fixed(ShadeRow::exact_row(cm));
        }
        if let Some(params) = QuantizedLightParams::for_mode(mode) {
            let lightnum = scale_light_lightnum(params, extralight, sector_light, contrast);
            return Self::Quantized {
                params,
                startmap: params.startmap(lightnum),
            };
        }
        let lightnum_f = (sector_light.max(0).min(255) as f64 / 16.0
            + extralight as f64
            + contrast as f64)
            .max(0.0)
            .min(15.0);
        Self::Smooth {
            startmap_f: (15.0 - lightnum_f) * 4.0,
        }
    }

    #[inline]
    fn shade(&self, dist: f64) -> ShadeRow {
        match *self {
            Self::Fixed(row) => row,
            Self::Smooth { startmap_f } => {
                // Vanilla/PrBoom scalelight is tuned for a 320-wide reference:
                // `index = (rw_scale * 160 / wide_centerx) >> LIGHTSCALESHIFT`.
                // With `rw_scale = view_width / 2 / dist`, that normalizes to
                // `(160 / dist) * 16 = 2560 / dist`, independent of native
                // width and detail level.
                let j_f = (8.0 * VIRTUAL_WIDTH as f64 / dist.max(1e-6))
                    .max(0.0)
                    .min((MAXLIGHTSCALE - 1) as f64);
                let row_f = (startmap_f - j_f * 0.5).max(0.0).min(31.0);
                smooth_shade_row(row_f)
            }
            Self::Quantized { params, startmap } => {
                let scale_index = params.wall_index(dist);
                params.row_shade(startmap - scale_index / 2)
            }
        }
    }
}

/// Continuous 256-step wall/sprite lighting derivation. Mirrors Vanilla
/// `scalelight` but keeps the sector light/start map/distance coordinate
/// fractional instead of truncating to a 32-row index.
#[inline]
#[allow(dead_code)] // Reference formula retained for lighting tests.
fn scalelight_shade(
    fixed_colormap: Option<usize>,
    extralight: i32,
    sector_light: i16,
    dist: f64,
    contrast: i32,
) -> ShadeRow {
    scalelight_shade_mode(
        LightingMode::Interpolated,
        fixed_colormap,
        extralight,
        sector_light,
        dist,
        contrast,
    )
}

#[inline]
fn scalelight_shade_mode(
    mode: LightingMode,
    fixed_colormap: Option<usize>,
    extralight: i32,
    sector_light: i16,
    dist: f64,
    contrast: i32,
) -> ShadeRow {
    PreparedScaleLight::new(mode, fixed_colormap, extralight, sector_light, contrast).shade(dist)
}

/// Visplane-invariant part of `zlight_shade`: fixed-colormap bypass,
/// continuous Interpolated start map, or quantized Nugget start map.
#[derive(Clone, Copy, Debug, PartialEq)]
enum PreparedZLight {
    Fixed(ShadeRow),
    Smooth { startmap_f: f64 },
    Quantized {
        params: QuantizedLightParams,
        startmap: i32,
    },
}

impl PreparedZLight {
    #[inline]
    fn new(
        mode: LightingMode,
        fixed_colormap: Option<usize>,
        extralight: i32,
        sector_light: i16,
    ) -> Self {
        if let Some(cm) = fixed_colormap {
            return Self::Fixed(ShadeRow::exact_row(cm));
        }
        if let Some(params) = QuantizedLightParams::for_mode(mode) {
            let base = (sector_light.max(0).min(255) as i32) >> params.seg_shift;
            let lightnum = (base + extralight * params.bright)
                .max(0)
                .min(params.levels - 1);
            return Self::Quantized {
                params,
                startmap: params.startmap(lightnum),
            };
        }
        let lightnum_f = (sector_light.max(0).min(255) as f64 / 16.0 + extralight as f64)
            .max(0.0)
            .min(15.0);
        Self::Smooth {
            startmap_f: (15.0 - lightnum_f) * 4.0,
        }
    }

    #[inline]
    fn shade(&self, dist: f64) -> ShadeRow {
        match *self {
            Self::Fixed(row) => row,
            Self::Smooth { startmap_f } => {
                let j_f = (dist / 16.0).max(0.0).min(127.0);
                let scale_f = 160.0 / (j_f + 1.0);
                let row_f = (startmap_f - scale_f * 0.5).max(0.0).min(31.0);
                smooth_shade_row(row_f)
            }
            Self::Quantized { params, startmap } => {
                params.row_shade(params.z_light_level(startmap, dist))
            }
        }
    }
}

/// Continuous 256-step floor/ceiling lighting derivation from world distance.
#[inline]
#[allow(dead_code)] // Reference formula retained for lighting parity tests.
fn zlight_shade(
    fixed_colormap: Option<usize>,
    extralight: i32,
    sector_light: i16,
    dist: f64,
) -> ShadeRow {
    zlight_shade_mode(
        LightingMode::Interpolated,
        fixed_colormap,
        extralight,
        sector_light,
        dist,
    )
}

#[inline]
fn zlight_shade_mode(
    mode: LightingMode,
    fixed_colormap: Option<usize>,
    extralight: i32,
    sector_light: i16,
    dist: f64,
) -> ShadeRow {
    PreparedZLight::new(mode, fixed_colormap, extralight, sector_light).shade(dist)
}

/// Continuous 256-step psprites/weapon lighting. Matches the wall formula at
/// `j_f = MAXLIGHTSCALE - 1` (47.0), independent of native resolution.
#[inline]
#[allow(dead_code)] // Reference formula retained for lighting parity tests.
fn weapon_shade(fixed_colormap: Option<usize>, extralight: i32, sector_light: i16) -> ShadeRow {
    weapon_shade_mode(
        LightingMode::Interpolated,
        fixed_colormap,
        extralight,
        sector_light,
    )
}

#[inline]
fn weapon_shade_mode(
    mode: LightingMode,
    fixed_colormap: Option<usize>,
    extralight: i32,
    sector_light: i16,
) -> ShadeRow {
    if let Some(cm) = fixed_colormap {
        return ShadeRow::exact_row(cm);
    }
    if let Some(params) = QuantizedLightParams::for_mode(mode) {
        let base = (sector_light.clamp(0, 255) as i32) >> params.seg_shift;
        let lightnum = (base + extralight * params.bright).clamp(0, params.levels - 1);
        let startmap = params.startmap(lightnum);
        return params.row_shade(startmap - (params.max_scale - 1) / 2);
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

#[inline]
fn map_fixed_to_f64(raw: i32) -> f64 {
    raw as f64 / 65536.0
}

/// Inverse of `map_fixed_to_f64` for values produced by it: the f64 is an
/// exact multiple of 1/65536, so scaling recovers the original fixed integer
/// without a libm `round` call.
#[inline]
fn map_f64_to_fixed(v: f64) -> Fixed {
    Fixed((v * 65536.0) as i32)
}

/// Returns true if any entry in `slice` is not `u16::MAX` (an unmarked plane
/// column). Scans 4 columns per 64-bit word in the aligned middle.
#[inline]
fn plane_span_marked(slice: &[u16]) -> bool {
    const ALL_MARKED: u64 = u64::from_ne_bytes([0xFF; 8]);
    // SAFETY: `u16` and `u64` are plain data with no invalid bit patterns;
    // `align_to` only exposes fully initialized elements after checking
    // alignment, so the reinterpretation is sound.
    let (head, words, tail) = unsafe { slice.align_to::<u64>() };
    head.iter().any(|&t| t != u16::MAX)
        || words.iter().any(|&w| w != ALL_MARKED)
        || tail.iter().any(|&t| t != u16::MAX)
}

/// Returns `true` when `(x, y)` lies on the back side of the directed segment
/// `(x1, y1) -> (x2, y2)`, using 16.16 fixed-point map coordinates and the
/// original axis/overflow ordering.
#[inline]
fn point_on_seg_side(
    x: Fixed,
    y: Fixed,
    x1: Fixed,
    y1: Fixed,
    x2: Fixed,
    y2: Fixed,
) -> bool {
    let ldx = x2.0.wrapping_sub(x1.0);
    let ldy = y2.0.wrapping_sub(y1.0);
    if ldx == 0 {
        return if x.0 <= x1.0 { ldy > 0 } else { ldy < 0 };
    }
    if ldy == 0 {
        return if y.0 <= y1.0 { ldx < 0 } else { ldx > 0 };
    }
    let dx = x.0.wrapping_sub(x1.0);
    let dy = y.0.wrapping_sub(y1.0);
    let sign = i32::MIN;
    if ((ldy ^ ldx ^ dx ^ dy) & sign) != 0 {
        return ((ldy ^ dx) & sign) != 0;
    }
    let left = Fixed(ldy >> 16).mul(Fixed(dx));
    let right = Fixed(dy).mul(Fixed(ldx >> 16));
    !(right < left)
}

/// DSDA/PrBoom scaled software fuzz cell size (`prboom2/src/r_draw.c:495`):
/// one cell per virtual 200-row pixel, rounded and at least 1. At 320x200
/// this is 1; at native 4:3 heights it scales the fuzz blocks proportionally.
#[inline]
fn fuzz_cell_size(screen_height: usize) -> usize {
    ((screen_height + 100) / 200).max(1)
}

/// Serial PrBoom-style scaled-fuzz state shared by all fuzzy world sprites,
/// psprites, and frames. Fuzz cells are screen-aligned and both `pos` and
/// `colheight` evolve in global sprite draw order, so this state is never
/// cloned per strip/worker: any future parallel renderer must keep fuzz in one
/// serial pass in the same global order (`RUM_AUDIT1.md` §5).
#[derive(Clone, Copy, Debug, Default)]
struct FuzzState {
    /// Current index into `FUZZ_TABLE`.
    pos: usize,
    /// Last drawn sprite column height in pixels (PrBoom global `colheight`).
    colheight: i32,
}

impl FuzzState {
    /// PrBoom `R_ResetFuzzCol` (`prboom2/src/r_draw.c:644-649`): advance the
    /// persistent fuzz phase by the number of cells in the previous column so
    /// a sprite whose drawn cell count is a multiple of `FUZZTABLE` still
    /// animates.
    #[inline]
    fn reset_col(&mut self, cell_size: usize) {
        if self.colheight > 0 {
            self.pos =
                (self.pos + (self.colheight as usize) / cell_size.max(1)) % FUZZ_TABLE.len();
        }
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
    view_colormap: usize,
    track_palette_indices: bool,
    view: ViewRect,
    x0_local: i32,
    x1_local: i32,
    y0_local: i32,
    y1_local: i32,
    fuzz: &mut FuzzState,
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

    // Sample from the existing framebuffer inside the view. Clamping the Ã‚Â±1
    // row offset keeps edge cells in-bounds without leaking border/status bar
    // pixels into the fuzz.
    let view_y0 = view.y as i32;
    let view_y1 = (view.y + view.height) as i32;
    let offset = FUZZ_TABLE[fuzz.pos % FUZZ_TABLE.len()];
    let src_x = abs_x0.clamp(0, fb.width as i32 - 1) as usize;
    let src_y = (abs_y0 + offset).clamp(view_y0, (view_y1 - 1).max(view_y0)) as usize;
    let bg = fb.pixels[src_y * fb.width + src_x];
    let px = tables.fuzz_shade_for_colormap(view_colormap, bg);
    let px_idx = if track_palette_indices {
        Some(tables.palette_index_fast(px))
    } else {
        None
    };

    for y in abs_y0..abs_y1 {
        let row = y as usize * fb.width;
        if let Some(idx) = px_idx {
            for x in abs_x0..abs_x1 {
                let dst = row + x as usize;
                fb.pixels[dst] = px;
                fb.palette_indices[dst] = idx;
            }
        } else {
            for x in abs_x0..abs_x1 {
                fb.pixels[row + x as usize] = px;
            }
        }
    }
    fuzz.pos = (fuzz.pos + 1) % FUZZ_TABLE.len();
}

/// Fill the visible vertical run `[y0, y1)` of a fuzz cell column, snapping
/// vertical cell boundaries to multiples of `cell_height` (PrBoom scaled
/// software fuzz writes `fuzzcellsize` rows per fuzz sample).
#[allow(clippy::too_many_arguments)]
fn fill_fuzz_run(
    fb: &mut Framebuffer,
    tables: &ColorTables,
    view_colormap: usize,
    track_palette_indices: bool,
    view: ViewRect,
    x0_local: i32,
    x1_local: i32,
    y0_local: i32,
    y1_local: i32,
    cell_height: usize,
    fuzz: &mut FuzzState,
) {
    let cell = cell_height.max(1) as i32;
    let mut y = y0_local.max(0);
    let y_end = y1_local.min(view.height as i32);
    while y < y_end {
        let next_boundary = ((y / cell) + 1) * cell;
        let cell_y1 = y_end.min(next_boundary);
        fill_fuzz_cell(
            fb,
            tables,
            view_colormap,
            track_palette_indices,
            view,
            x0_local,
            x1_local,
            y,
            cell_y1,
            fuzz,
        );
        y = cell_y1;
    }
}

/// Boom `R_DrawTLColumn` (`boom202/R_DRAW.C:195-280`): index-space translucency
/// lookup `tranmap[(dest_palette_index << 8) + shaded_source_index]`. The
/// renderer keeps a parallel base-palette index buffer for the viewport, so
/// the destination index is available directly; returns the resolved
/// gamma-baked RGB and the resulting base-palette index.
#[inline(always)]
fn boom_blend_translucent(
    tables: &ColorTables,
    tranmap: &[u8],
    raw_row: &[u8],
    dest_idx: u8,
    source_palette_index: u8,
) -> (u32, u8) {
    let src_idx = raw_row
        .get(source_palette_index as usize)
        .copied()
        .unwrap_or(source_palette_index) as usize;
    let out_idx = tranmap[((dest_idx as usize) << 8) | src_idx] as usize;
    (tables.pal_u32[out_idx], out_idx as u8)
}

/// Draw one in-bounds sprite post (`cy0..cy1`, one native column) with all
/// per-sprite slow-path variants (palette-index tracking, brightmaps,
/// translucency, translation) resolved at compile time. Uses the same row
/// sampling formula, lookup order, and destination writes as the generic
/// slow path. Returns the number of pixels written.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn draw_sprite_post_fast<
    const TRACK: bool,
    const BRIGHT: bool,
    const TRANSLUCENT: bool,
    const HAS_TRANS: bool,
>(
    fb: &mut Framebuffer,
    tables: &ColorTables,
    patch: &[u8],
    post_data_start: usize,
    post_len: usize,
    post_top_z: f64,
    cy0: i32,
    cy1: i32,
    dst_base: usize,
    fb_width: usize,
    vz: f64,
    half_h: f64,
    inv_scale_y: f64,
    trans_id: u8,
    shade_row: &[u32; 256],
    shade_index_row: &[u8; 256],
    bright: BrightLookup<'_, '_>,
    tranmap: &[u8],
    raw_row: &[u8],
) -> u64 {
    let pixels = fb.pixels.as_mut_ptr();
    let indices = fb.palette_indices.as_mut_ptr();
    let mut dst = dst_base;
    let mut writes = 0u64;
    for sy in cy0..cy1 {
        let wz = vz - (((sy as f64) + 0.5) - half_h) * inv_scale_y;
        let row = floor_to_i32(post_top_z - wz);
        if row >= 0 && (row as usize) < post_len {
            let raw_px = patch[post_data_start + (row as usize)];
            let pal_px = if HAS_TRANS && (0x70..=0x7f).contains(&raw_px) {
                match trans_id {
                    1 => raw_px - 0x10, // Indigo/Gray (P2)
                    2 => raw_px - 0x30, // Brown (P3)
                    3 => raw_px - 0x50, // Red (P4)
                    _ => raw_px,
                }
            } else {
                raw_px
            };
            let (px, out_idx) = if TRANSLUCENT {
                // SAFETY: the destination index read has the same bounds as
                // the pixel store below (`dst` is inside the viewport).
                let dest_idx = unsafe { *indices.add(dst) };
                let rr = if BRIGHT && bright.mask[raw_px as usize] != 0 {
                    bright.raw_row.unwrap_or(raw_row)
                } else {
                    raw_row
                };
                boom_blend_translucent(tables, tranmap, rr, dest_idx, pal_px)
            } else if BRIGHT && bright.mask[raw_px as usize] != 0 {
                (
                    bright.row[pal_px as usize],
                    if TRACK {
                        bright.index_row[pal_px as usize]
                    } else {
                        0
                    },
                )
            } else {
                (
                    shade_row[pal_px as usize],
                    if TRACK {
                        shade_index_row[pal_px as usize]
                    } else {
                        0
                    },
                )
            };
            // SAFETY: all callers pass columns selected by `fast_write` with
            // `write_second == false`; `cy0..cy1` is clipped to the view and
            // `dst_base` starts at `(view.y + cy0) * fb_width + dst_x`, so
            // every strided store (and the pre-write index read for
            // translucency) stays inside both equal-length pixel buffers.
            unsafe {
                *pixels.add(dst) = px;
            }
            if TRACK {
                // SAFETY: same bounds as the pixel store above.
                unsafe {
                    *indices.add(dst) = out_idx;
                }
            }
            writes += 1;
        }
        dst += fb_width;
    }
    writes
}

/// Runtime dispatch for [`draw_sprite_post_fast`]. Translucency can only be
/// enabled with palette-index tracking and without sprite translation, so
/// only the reachable monomorphizations are instantiated.
#[inline]
#[allow(clippy::too_many_arguments)]
fn draw_sprite_post_fast_dispatch(
    fb: &mut Framebuffer,
    tables: &ColorTables,
    patch: &[u8],
    post_data_start: usize,
    post_len: usize,
    post_top_z: f64,
    cy0: i32,
    cy1: i32,
    dst_base: usize,
    fb_width: usize,
    vz: f64,
    half_h: f64,
    inv_scale_y: f64,
    trans_id: u8,
    shade_row: &[u32; 256],
    shade_index_row: &[u8; 256],
    bright: Option<BrightLookup<'_, '_>>,
    tranmap: Option<&[u8]>,
    raw_row: Option<&[u8]>,
    track_indices: bool,
) -> u64 {
    let has_trans = trans_id != 0;
    if !track_indices && tranmap.is_some() {
        // `use_translucent` requires palette-index tracking; keep a defensive
        // fallback to the opaque path if a caller violates that invariant.
    } else if let (Some(tm), Some(rr)) = (tranmap, raw_row) {
        if let Some(b) = bright {
            return draw_sprite_post_fast::<true, true, true, false>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                b,
                tm,
                rr,
            )
        } else {
            return draw_sprite_post_fast::<true, false, true, false>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                DUMMY_BRIGHT,
                tm,
                rr,
            );
        }
    }
    {
        let b = bright.unwrap_or(DUMMY_BRIGHT);
        let has_bright = bright.is_some();
        match (track_indices, has_bright, has_trans) {
            (false, false, false) => draw_sprite_post_fast::<false, false, false, false>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                b,
                &[],
                &[],
            ),
            (false, false, true) => draw_sprite_post_fast::<false, false, false, true>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                b,
                &[],
                &[],
            ),
            (false, true, false) => draw_sprite_post_fast::<false, true, false, false>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                b,
                &[],
                &[],
            ),
            (false, true, true) => draw_sprite_post_fast::<false, true, false, true>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                b,
                &[],
                &[],
            ),
            (true, false, false) => draw_sprite_post_fast::<true, false, false, false>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                b,
                &[],
                &[],
            ),
            (true, false, true) => draw_sprite_post_fast::<true, false, false, true>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                b,
                &[],
                &[],
            ),
            (true, true, false) => draw_sprite_post_fast::<true, true, false, false>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                b,
                &[],
                &[],
            ),
            (true, true, true) => draw_sprite_post_fast::<true, true, false, true>(
                fb,
                tables,
                patch,
                post_data_start,
                post_len,
                post_top_z,
                cy0,
                cy1,
                dst_base,
                fb_width,
                vz,
                half_h,
                inv_scale_y,
                trans_id,
                shade_row,
                shade_index_row,
                b,
                &[],
                &[],
            ),
        }
    }
}

/// Exact masked-mid texel row at screen row `y` using the renderer's original
/// f64 sampling operation order.
#[inline(always)]
fn masked_span_row_v(y: i32, v_anchor: f64, vz: f64, inv_focal: f64, half_h: f64) -> i32 {
    let zc = ((y as f64) + 0.5) - half_h;
    let world_z = vz - zc * inv_focal;
    floor_to_i32(v_anchor - world_z)
}

/// Reference monotone lower-bound search used unchanged as the exact fallback.
#[cold]
fn masked_span_bound_y_binary(
    target: i32,
    mut lo: i32,
    mut hi: i32,
    v_anchor: f64,
    vz: f64,
    inv_focal: f64,
    half_h: f64,
) -> i32 {
    while lo < hi {
        let mid = lo + ((hi - lo) >> 1);
        let v = masked_span_row_v(mid, v_anchor, vz, inv_focal, half_h);
        if v >= target {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

/// First screen row in `y_min..y_max` whose sampled texel row is `>= target`.
/// An O(1) inverse estimate replaces both binary searches in the common case;
/// every candidate is validated against the original f64 sampling formula and
/// falls back to the exact binary search if it is off by more than one row.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn masked_span_bound_y(
    target: i32,
    y_min: i32,
    y_max: i32,
    v_anchor: f64,
    vz: f64,
    inv_focal: f64,
    half_h: f64,
    base_v: f64,
    scale_y: f64,
) -> i32 {
    debug_assert!(y_min < y_max);
    let raw = ((target as f64) - base_v) * scale_y + half_h - 0.5;
    if !(inv_focal > 0.0) || !(scale_y > 0.0) || !raw.is_finite() {
        return masked_span_bound_y_binary(target, y_min, y_max, v_anchor, vz, inv_focal, half_h);
    }
    let est = ceil_to_i32(raw).clamp(y_min, y_max - 1);
    if masked_span_row_v(est, v_anchor, vz, inv_focal, half_h) >= target {
        if est == y_min
            || masked_span_row_v(est - 1, v_anchor, vz, inv_focal, half_h) < target
        {
            return est;
        }
        return masked_span_bound_y_binary(target, y_min, est, v_anchor, vz, inv_focal, half_h);
    }
    let up = est + 1;
    if up >= y_max {
        return y_max;
    }
    if masked_span_row_v(up, v_anchor, vz, inv_focal, half_h) >= target {
        return up;
    }
    if up + 1 >= y_max {
        return y_max;
    }
    masked_span_bound_y_binary(target, up + 1, y_max, v_anchor, vz, inv_focal, half_h)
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

/// Cached resolved border pixels outside the 3D viewport rectangle (the only
/// region `render_viewport` does not immediately overwrite).
struct ViewBorderCache {
    width: usize,
    height: usize,
    widescreen: bool,
    screenblocks: u8,
    palette: [u32; 256],
    stage_x: usize,
    stage_y: usize,
    stage_w: usize,
    mid_y0: usize,
    mid_y1: usize,
    left_w: usize,
    right_offset: usize,
    right_w: usize,
    top: Vec<u32>,
    sides: Vec<u32>,
    bottom: Vec<u32>,
}

impl ViewBorderCache {
    fn capture(
        fb: &Framebuffer,
        layout: FrameLayout,
        stage: ContentRect,
        screenblocks: u8,
        pal_u32: &[u32; 256],
    ) -> Self {
        let view = ViewRect::from_layout(layout, screenblocks);
        let fb_w = fb.width;
        let stage_x = stage.x.min(fb_w);
        let stage_y = stage.y.min(fb.height);
        let stage_right = stage.right().min(fb_w);
        let stage_bottom = stage.bottom().min(fb.height);
        let stage_w = stage_right.saturating_sub(stage_x);
        let mid_y0 = view.y.clamp(stage_y, stage_bottom);
        let mid_y1 = (view.y + view.height).clamp(stage_y, stage_bottom);
        let left_w = view.x.clamp(stage_x, stage_right).saturating_sub(stage_x);
        let right_x = (view.x + view.width).clamp(stage_x, stage_right);
        let right_offset = right_x.saturating_sub(stage_x);
        let right_w = stage_right.saturating_sub(right_x);
        let pixels = &fb.pixels;
        let mut top = Vec::new();
        if stage_w > 0 {
            top.reserve(mid_y0.saturating_sub(stage_y) * stage_w);
            for y in stage_y..mid_y0 {
                let row = y * fb_w + stage_x;
                top.extend_from_slice(&pixels[row..row + stage_w]);
            }
        }
        let side_row = left_w + right_w;
        let mut sides = Vec::new();
        if side_row > 0 {
            sides.reserve((mid_y1.saturating_sub(mid_y0)) * side_row);
            for y in mid_y0..mid_y1 {
                let base = y * fb_w;
                if left_w > 0 {
                    let s = base + stage_x;
                    sides.extend_from_slice(&pixels[s..s + left_w]);
                }
                if right_w > 0 {
                    let s = base + right_x;
                    sides.extend_from_slice(&pixels[s..s + right_w]);
                }
            }
        }
        let mut bottom = Vec::new();
        if stage_w > 0 {
            bottom.reserve(stage_bottom.saturating_sub(mid_y1) * stage_w);
            for y in mid_y1..stage_bottom {
                let row = y * fb_w + stage_x;
                bottom.extend_from_slice(&pixels[row..row + stage_w]);
            }
        }
        Self {
            width: fb.width,
            height: fb.height,
            widescreen: fb.widescreen,
            screenblocks,
            palette: *pal_u32,
            stage_x,
            stage_y,
            stage_w,
            mid_y0,
            mid_y1,
            left_w,
            right_offset,
            right_w,
            top,
            sides,
            bottom,
        }
    }

    #[inline]
    fn matches(
        &self,
        width: usize,
        height: usize,
        widescreen: bool,
        screenblocks: u8,
        pal_u32: &[u32; 256],
    ) -> bool {
        self.width == width
            && self.height == height
            && self.widescreen == widescreen
            && self.screenblocks == screenblocks
            && self.palette == *pal_u32
    }

    fn copy_into(&self, fb: &mut Framebuffer) {
        let fb_w = fb.width;
        let pixels = &mut fb.pixels;
        if self.stage_w > 0 {
            for (i, src) in self.top.chunks_exact(self.stage_w).enumerate() {
                let y = self.stage_y + i;
                let dst = y * fb_w + self.stage_x;
                pixels[dst..dst + self.stage_w].copy_from_slice(src);
            }
        }
        let side_row = self.left_w + self.right_w;
        if side_row > 0 {
            if self.left_w > 0 {
                for (i, src) in self
                    .sides
                    .chunks_exact(side_row)
                    .enumerate()
                    .map(|(i, row)| (i, &row[..self.left_w]))
                {
                    let y = self.mid_y0 + i;
                    let dst = y * fb_w + self.stage_x;
                    pixels[dst..dst + self.left_w].copy_from_slice(src);
                }
            }
            if self.right_w > 0 {
                for (i, row) in self.sides.chunks_exact(side_row).enumerate() {
                    let y = self.mid_y0 + i;
                    let dst = y * fb_w + self.stage_x + self.right_offset;
                    pixels[dst..dst + self.right_w]
                        .copy_from_slice(&row[self.left_w..]);
                }
            }
        }
        if self.stage_w > 0 {
            for (i, src) in self.bottom.chunks_exact(self.stage_w).enumerate() {
                let y = self.mid_y1 + i;
                let dst = y * fb_w + self.stage_x;
                pixels[dst..dst + self.stage_w].copy_from_slice(src);
            }
        }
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
    cache: Option<ViewBorderCache>,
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
            cache: None,
        }
    }

    #[allow(dead_code)] // Full-stage reference path retained for border tests.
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
        self.draw_bevels(fb, pal_u32, stage, v);
    }

    /// Production gameplay border path: identical to `draw`, except the
    /// viewport rectangle (which `render_viewport` unconditionally clears and
    /// redraws immediately afterward) is skipped by the backdrop fill.
    ///
    /// The resolved outside-view border is cached for the current layout,
    /// screenblocks, and active palette; steady-state frames only copy the
    /// cached strips instead of re-evaluating the backdrop and bevel patches.
    pub fn draw_for_viewport(
        &mut self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        screenblocks: u8,
    ) {
        self.draw_for_viewport_region(fb, pal_u32, screenblocks, false);
    }

    /// Production gameplay border path with a caller-tracked resident flag.
    /// When `region_intact` is true, the framebuffer still contains the cached
    /// outside-view border strips and nothing else has written those pixels
    /// since; a matching cache can then skip the strip copy entirely. On any
    /// cache mismatch the border is rebuilt and recaptured regardless.
    pub fn draw_for_viewport_region(
        &mut self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        screenblocks: u8,
        region_intact: bool,
    ) {
        if screenblocks >= 10 {
            return;
        }
        let layout = fb.layout();
        let stage = layout.gameplay_stage(screenblocks);
        if let Some(cache) = &self.cache {
            if cache.matches(
                fb.width,
                fb.height,
                fb.widescreen,
                screenblocks,
                pal_u32,
            ) {
                if region_intact {
                    return;
                }
                cache.copy_into(fb);
                return;
            }
        }
        self.draw_for_viewport_uncached(fb, pal_u32, screenblocks);
        self.cache = Some(ViewBorderCache::capture(
            fb,
            layout,
            stage,
            screenblocks,
            pal_u32,
        ));
    }

    fn draw_for_viewport_uncached(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        screenblocks: u8,
    ) {
        let layout = fb.layout();
        let stage = layout.gameplay_stage(screenblocks);
        if screenblocks >= 10 {
            return;
        }
        let v = virtual_view_rect(screenblocks);
        let view = ViewRect::from_layout(layout, screenblocks);
        let skip = ContentRect {
            x: view.x,
            y: view.y,
            width: view.width,
            height: view.height,
        };
        let has_skip = v.width > 0 && v.height > 0 && view.width > 0 && view.height > 0;
        if let Some(flat) = &self.flat {
            // Share the full-target-width gameplay flat grid with the
            // statusbar wings so the backdrop scale stays continuous.
            if has_skip {
                fb.fill_flat_64_virtual_grid_skip(pal_u32, flat, &layout, stage, skip);
            } else {
                fb.fill_flat_64_virtual_grid(pal_u32, flat, &layout, stage);
            }
        } else if has_skip {
            fb.fill_rect_u32_skip(stage, skip, BLACK_PIXEL);
        } else {
            fb.fill_rect_u32(stage, BLACK_PIXEL);
        }
        if v.width == 0 || v.height == 0 {
            return;
        }
        self.draw_bevels(fb, pal_u32, stage, v);
    }

    /// Vanilla `R_FillBackScreen`: draw the bevel patches at their Vanilla
    /// `320x168` view-area coordinates, mapped onto the full-width stage
    /// with the same grid as `ViewRect`. The patch's own width/height and
    /// negative top/left offsets keep the bevels 3 virtual pixels thick
    /// and hugging the view edges (never stretching into 8x8 blocks).
    fn draw_bevels(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        stage: ContentRect,
        v: VirtualRect,
    ) {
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
        if !layout.hor_plus() {
            return;
        }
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
    side_idx: usize,
    /// Map-load sidedef texture offset included in `u_start`/`u_end`.
    initial_texture_offset: f64,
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
    floor_flat: Option<[u8; 4096]>,
    ceil_flat: Option<[u8; 4096]>,
}

/// Boom `R_FakeFlat` result (`R_BSP.C:273-355`): a sector copy with fake
/// floor/ceiling heights, pics and offsets for deep-water/fake-ceiling hacks.
/// `heightsec`/`floorlightsec`/`ceilinglightsec` keep the original sector's
/// values, matching the C struct copy before the branches overwrite fields.
#[derive(Clone, Copy)]
struct FakeSector {
    floor_height: f64,
    ceiling_height: f64,
    floor_pic: [u8; 8],
    ceiling_pic: [u8; 8],
    sky_line: Option<usize>,
    light_level: i16,
    floor_xoffs: f64,
    floor_yoffs: f64,
    ceiling_xoffs: f64,
    ceiling_yoffs: f64,
    heightsec: Option<usize>,
    floorlightsec: Option<usize>,
    ceilinglightsec: Option<usize>,
}

/// Per-frame cache of `R_FakeFlat` results keyed by `(sector, back)`.
/// All inputs (interpolated sector state, view z, player heightsec) are fixed
/// for the duration of one viewport render, so repeated segments/sprites and
/// visplane setup in the same sector reuse the exact same result.
#[derive(Clone, Copy)]
struct SectorCacheEntry {
    epoch: u32,
    sector: FakeSector,
    floorlight: i16,
    ceillight: i16,
}

struct SectorCache {
    entries: Vec<SectorCacheEntry>,
    epoch: u32,
}

impl SectorCache {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            epoch: 0,
        }
    }

    fn begin_frame(&mut self, slots: usize) {
        if self.entries.len() < slots {
            self.entries.resize(
                slots,
                SectorCacheEntry {
                    epoch: 0,
                    sector: FakeSector {
                        floor_height: 0.0,
                        ceiling_height: 0.0,
                        floor_pic: [0; 8],
                        ceiling_pic: [0; 8],
                        sky_line: None,
                        light_level: 0,
                        floor_xoffs: 0.0,
                        floor_yoffs: 0.0,
                        ceiling_xoffs: 0.0,
                        ceiling_yoffs: 0.0,
                        heightsec: None,
                        floorlightsec: None,
                        ceilinglightsec: None,
                    },
                    floorlight: 0,
                    ceillight: 0,
                },
            );
        }
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            for entry in &mut self.entries {
                entry.epoch = 0;
            }
            self.epoch = 1;
        }
    }

    #[inline]
    fn get(&self, slot: usize) -> Option<(FakeSector, i16, i16)> {
        let entry = self.entries.get(slot)?;
        if entry.epoch == self.epoch {
            Some((entry.sector, entry.floorlight, entry.ceillight))
        } else {
            None
        }
    }

    #[inline]
    fn put(&mut self, slot: usize, sector: FakeSector, floorlight: i16, ceillight: i16) {
        if let Some(entry) = self.entries.get_mut(slot) {
            *entry = SectorCacheEntry {
                epoch: self.epoch,
                sector,
                floorlight,
                ceillight,
            };
        }
    }
}

/// Per-frame cache of the canonical floor/ceiling visplane indices for each
/// sector. `R_FindPlane` results depend only on frame-invariant sector state,
/// so repeated subsectors in the same sector reuse the exact same indices.
#[derive(Clone, Copy)]
struct SectorPlaneCacheEntry {
    epoch: u32,
    floor: Option<usize>,
    ceil: Option<usize>,
}

struct SectorPlaneCache {
    entries: Vec<SectorPlaneCacheEntry>,
    epoch: u32,
}

impl SectorPlaneCache {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            epoch: 0,
        }
    }

    fn begin_frame(&mut self, slots: usize) {
        if self.entries.len() < slots {
            self.entries.resize(
                slots,
                SectorPlaneCacheEntry {
                    epoch: 0,
                    floor: None,
                    ceil: None,
                },
            );
        }
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            for entry in &mut self.entries {
                entry.epoch = 0;
            }
            self.epoch = 1;
        }
    }

    #[inline]
    fn get(&self, slot: usize) -> Option<(Option<usize>, Option<usize>)> {
        let entry = self.entries.get(slot)?;
        if entry.epoch == self.epoch {
            Some((entry.floor, entry.ceil))
        } else {
            None
        }
    }

    #[inline]
    fn put(&mut self, slot: usize, floor: Option<usize>, ceil: Option<usize>) {
        if let Some(entry) = self.entries.get_mut(slot) {
            *entry = SectorPlaneCacheEntry {
                epoch: self.epoch,
                floor,
                ceil,
            };
        }
    }
}

const TEX_RESOLVE_CACHE_SIZE: usize = 128;

#[derive(Clone, Copy)]
struct TexResolveCacheEntry<'a> {
    valid: bool,
    raw: u64,
    level_time: i32,
    result: Option<(&'a WallTexture, [u8; 8])>,
}

struct TexResolveCache<'a> {
    entries: [TexResolveCacheEntry<'a>; TEX_RESOLVE_CACHE_SIZE],
}

impl<'a> TexResolveCache<'a> {
    fn new() -> Self {
        const EMPTY: TexResolveCacheEntry<'static> = TexResolveCacheEntry {
            valid: false,
            raw: 0,
            level_time: 0,
            result: None,
        };
        Self {
            entries: [EMPTY; TEX_RESOLVE_CACHE_SIZE],
        }
    }

    #[inline(always)]
    fn resolve(
        &mut self,
        atlas: &'a TextureAtlas,
        raw_name: &[u8; 8],
        level_time: i32,
    ) -> Option<(&'a WallTexture, [u8; 8])> {
        if raw_name[0] == 0 || raw_name[0] == b'-' {
            return None;
        }
        let raw = u64::from_le_bytes(*raw_name);
        let slot = (((raw.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 57) as usize)
            & (TEX_RESOLVE_CACHE_SIZE - 1);
        let entry = &self.entries[slot];
        if entry.valid && entry.raw == raw && entry.level_time == level_time {
            return entry.result;
        }
        self.resolve_slow(atlas, raw_name, raw, slot, level_time)
    }

    #[inline(never)]
    fn resolve_slow(
        &mut self,
        atlas: &'a TextureAtlas,
        raw_name: &[u8; 8],
        raw: u64,
        slot: usize,
        level_time: i32,
    ) -> Option<(&'a WallTexture, [u8; 8])> {
        let result = atlas
            .get_texture_animated_resolved(raw_name, level_time)
            .map(|(resolved, tex)| (tex, resolved));
        self.entries[slot] = TexResolveCacheEntry {
            valid: true,
            raw,
            level_time,
            result,
        };
        result
    }
}

#[inline(never)]
fn bright_texture_mask<'a>(
    bm: &'a crate::render::brightmaps::BrightmapSet,
    resolved: &[u8; 8],
) -> Option<&'a [u8; 256]> {
    bm.texture_mask(resolved)
}

/// Resolve one sidedef texture name through the per-frame cache and attach its
/// brightmap mask. Kept inline so the hot cache-hit path pays no closure call.
#[inline(always)]
fn resolve_wall_tex<'a>(
    tex_cache: &mut TexResolveCache<'a>,
    atlas: &'a TextureAtlas,
    brightmaps: Option<&'a crate::render::brightmaps::BrightmapSet>,
    raw_name: &[u8; 8],
    level_time: i32,
) -> (Option<&'a WallTexture>, Option<&'a [u8; 256]>) {
    match tex_cache.resolve(atlas, raw_name, level_time) {
        Some((tex, resolved)) => (
            Some(tex),
            match brightmaps {
                Some(bm) => bright_texture_mask(bm, &resolved),
                None => None,
            },
        ),
        None => (None, None),
    }
}

/// Vanilla `visplane_t` (`r_plane.c`) for deferred floor/ceiling flat rendering.
struct Visplane {
    height: f64,
    pic: [u8; 8],
    is_sky: bool,
    sky_line: Option<usize>,
    is_ceil: bool,
    light_level: i16,
    xoffs: f64,
    yoffs: f64,
    minx: i32,
    maxx: i32,
    /// Padded by 1 on each side (`x + 1`) to match Vanilla's sentinel boundaries
    /// (`u16::MAX` = empty), dynamically sized to the active render width + 2.
    top: Vec<u16>,
    bottom: Vec<u16>,
    sector_idx: usize,
}

/// Reusable plane-rendering scratch: per-frame flat ray directions, wrapped
/// sky columns, row-sweep event lists, and active-column bitsets.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SkyColsKey {
    render_width: usize,
    half_w_bits: u64,
    focal_x_bits: u64,
    angle_per_col_bits: u64,
    angle_rad_bits: u64,
    sky_width: usize,
    transfer_flip: u8,
    projection: u8,
}

#[derive(Default)]
struct PlaneScratch {
    dir_x: Vec<f64>,
    dir_y: Vec<f64>,
    sky_col: Vec<usize>,
    sky_vfactor: Vec<f64>,
    sky_key: Option<SkyColsKey>,
    head_start: Vec<i32>,
    head_end: Vec<i32>,
    head_epoch: Vec<u32>,
    epoch: u32,
    next_start: Vec<i32>,
    next_end: Vec<i32>,
    active_bits: Vec<u64>,
}

impl PlaneScratch {
    fn prepare_directions(
        &mut self,
        render_width: usize,
        half_w: f64,
        focal_x: f64,
        cos_a: f64,
        sin_a: f64,
    ) {
        self.dir_x.clear();
        self.dir_y.clear();
        self.dir_x.reserve(render_width);
        self.dir_y.reserve(render_width);
        for x in 0..render_width {
            let rx = (((x as f64) + 0.5) - half_w) / focal_x;
            self.dir_x.push(cos_a + rx * sin_a);
            self.dir_y.push(sin_a - rx * cos_a);
        }
    }

    /// Build per-column sky texture indices and vertical scale factors.
    ///
    /// `Linear` advances through sky angles at a constant `angle_per_col`
    /// step around screen center with square texels. `Cylindrical` and
    /// `Vanilla` use the tangent horizontal projection; `Cylindrical` also
    /// stores a per-column cosine factor so vertical sky rows stretch toward
    /// the screen edges, completing the cylindrical/cone look. `transfer_flip`
    /// is `Some(flip)` for a transferred sky (271/272), using 10-bit angle
    /// columns and XOR flip; `None` wraps directly for the default sky.
    fn prepare_sky_cols(
        &mut self,
        render_width: usize,
        half_w: f64,
        focal_x: f64,
        angle_per_col: f64,
        angle_rad: f64,
        sky_width: usize,
        transfer_flip: Option<bool>,
        projection: SkyProjection,
    ) {
        let key = SkyColsKey {
            render_width,
            half_w_bits: half_w.to_bits(),
            focal_x_bits: focal_x.to_bits(),
            angle_per_col_bits: angle_per_col.to_bits(),
            angle_rad_bits: angle_rad.to_bits(),
            sky_width,
            transfer_flip: match transfer_flip {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            },
            projection: match projection {
                SkyProjection::Cylindrical => 0,
                SkyProjection::Linear => 1,
                SkyProjection::Vanilla => 2,
            },
        };
        if self.sky_key == Some(key) {
            return;
        }
        self.sky_key = Some(key);
        self.sky_col.clear();
        self.sky_col.reserve(render_width);
        self.sky_vfactor.clear();
        self.sky_vfactor.reserve(render_width);
        if sky_width == 0 {
            return;
        }
        let focal_x = focal_x.max(1e-9);
        let cylindrical = projection == SkyProjection::Cylindrical;
        for x in 0..render_width {
            let (col_angle, vfactor) = match projection {
                SkyProjection::Linear => (
                    angle_rad + (half_w - ((x as f64) + 0.5)) * angle_per_col,
                    1.0,
                ),
                SkyProjection::Cylindrical | SkyProjection::Vanilla => {
                    let rx = (((x as f64) + 0.5) - half_w) / focal_x;
                    let theta = rx.atan();
                    let vfactor = if cylindrical {
                        1.0 / (1.0 + rx * rx).sqrt()
                    } else {
                        1.0
                    };
                    (angle_rad - theta, vfactor)
                }
            };
            let u = floor_to_i32((col_angle / std::f64::consts::TAU) * 1024.0);
            let col = if let Some(flip) = transfer_flip {
                let mut u10 = (u as u32) & 1023;
                if flip {
                    u10 ^= 1023;
                }
                if sky_width.is_power_of_two() {
                    (u10 as usize) & (sky_width - 1)
                } else {
                    (u10 as usize) % sky_width
                }
            } else if sky_width.is_power_of_two() {
                ((u as u32) as usize) & (sky_width - 1)
            } else {
                u.rem_euclid(sky_width as i32) as usize
            };
            self.sky_col.push(col);
            self.sky_vfactor.push(vfactor);
        }
    }

    fn prepare_rows(&mut self, render_width: usize, view_height: usize) {
        let words = (render_width + 63) / 64;
        self.active_bits.clear();
        self.active_bits.resize(words, 0);
        let head_len = view_height + 1;
        if self.head_start.len() != head_len {
            self.head_start.clear();
            self.head_end.clear();
            self.head_epoch.clear();
            self.head_start.resize(head_len, -1);
            self.head_end.resize(head_len, -1);
            self.head_epoch.resize(head_len, 0);
            self.epoch = 0;
        }
        // Rows are stamped per plane instead of clearing both full head lists.
        // Only touched rows need a reset, and the next row event initializes
        // them lazily in `link_plane_start` / `link_plane_end`.
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.head_epoch.fill(0);
            self.epoch = 1;
        }
        // Only columns with a live event are ever reached through a head list;
        // each such column overwrites its next_* slot before linking it, so the
        // link arrays never need a per-plane clear.
        if self.next_start.len() < render_width {
            self.next_start.resize(render_width, -1);
            self.next_end.resize(render_width, -1);
        }
    }

    #[inline(always)]
    fn touch_row(&mut self, y: usize) {
        if self.head_epoch[y] != self.epoch {
            self.head_epoch[y] = self.epoch;
            self.head_start[y] = -1;
            self.head_end[y] = -1;
        }
    }

    #[inline(always)]
    fn link_plane_start(&mut self, x: i32, y: usize) {
        self.touch_row(y);
        let xu = x as usize;
        self.next_start[xu] = self.head_start[y];
        self.head_start[y] = x;
    }

    #[inline(always)]
    fn link_plane_end(&mut self, x: i32, y: usize) {
        self.touch_row(y);
        let xu = x as usize;
        self.next_end[xu] = self.head_end[y];
        self.head_end[y] = x;
    }
}

/// Apply one screen row's start/end column events to the active bitset.
#[inline]
fn apply_plane_row_events(ps: &mut PlaneScratch, y: usize) {
    if ps.head_epoch[y] != ps.epoch {
        return;
    }
    let mut x = ps.head_end[y];
    while x >= 0 {
        let xi = x as usize;
        ps.active_bits[xi >> 6] &= !(1u64 << (xi & 63));
        x = ps.next_end[xi];
    }
    let mut x = ps.head_start[y];
    while x >= 0 {
        let xi = x as usize;
        ps.active_bits[xi >> 6] |= 1u64 << (xi & 63);
        x = ps.next_start[xi];
    }
}

/// Visit the active columns of one plane row as inclusive contiguous runs in
/// ascending x order. `word_start..=word_end` bounds the plane's column extent
/// so narrow visplanes do not rescan empty words. Writes stay row-major and
/// never reorder planes.
#[inline]
fn for_each_active_run(
    active_bits: &[u64],
    word_start: usize,
    word_end: usize,
    render_width: usize,
    mut visit: impl FnMut(usize, usize),
) {
    if word_start > word_end {
        return;
    }
    let mut run_start: Option<usize> = None;
    let mut prev_x = 0usize;
    let full_words = render_width / 64;
    let tail_bits = render_width % 64;
    for wi in word_start..=word_end {
        let mut word = active_bits[wi];
        if wi >= full_words {
            if tail_bits == 0 {
                break;
            }
            word &= (1u64 << tail_bits) - 1;
        }
        let mut bit_base = wi << 6;
        while word != 0 {
            let zeros = word.trailing_zeros() as usize;
            word >>= zeros;
            bit_base += zeros;
            // Number of consecutive set bits starting at bit 0.
            let ones = (!word).trailing_zeros() as usize;
            let start = bit_base;
            let end = start + ones - 1;
            if let Some(rs) = run_start {
                if start == prev_x + 1 {
                    prev_x = end;
                } else {
                    visit(rs, prev_x);
                    run_start = Some(start);
                    prev_x = end;
                }
            } else {
                run_start = Some(start);
                prev_x = end;
            }
            if ones == 64 {
                word = 0;
            } else {
                word >>= ones;
                bit_base += ones;
            }
        }
    }
    if let Some(start) = run_start {
        visit(start, prev_x);
    }
}

/// Original plane pixel counters weight columns by detail expansion (2 native
/// pixels for low detail except at the clipped right framebuffer edge).
#[inline]
fn plane_stats_pixels(
    xs: usize,
    xe: usize,
    detail_shift: usize,
    full2_cols: usize,
) -> u64 {
    let base = (xe - xs + 1) as u64;
    if detail_shift == 0 || xs >= full2_cols {
        return base;
    }
    let two = ((xe + 1).min(full2_cols) - xs) as u64;
    base + two
}

/// Per-frame screen-x bucket index over drawsegs (or masked drawsegs). Queries
/// return a sorted, deduplicated candidate superset; the caller keeps the exact
/// original overlap/distance/clip checks and drawseg order.
#[derive(Default)]
struct DrawSegGrid {
    buckets: Vec<Vec<u32>>,
    /// Reusable drawseg-id bitset used by `query` to deduplicate without
    /// sorting the concatenated bucket lists.
    seen: Vec<u64>,
    index_count: usize,
}

impl DrawSegGrid {
    const BUCKET_WIDTH: usize = 8;

    fn build(&mut self, render_width: usize, drawsegs: &[DrawSeg], masked_only: bool) {
        self.index_count = drawsegs.len();
        if render_width == 0 {
            for cell in &mut self.buckets {
                cell.clear();
            }
            return;
        }
        let desired = (render_width + Self::BUCKET_WIDTH - 1) / Self::BUCKET_WIDTH;
        if self.buckets.len() < desired {
            self.buckets.resize_with(desired, Vec::new);
        }
        for cell in self.buckets.iter_mut().take(desired) {
            cell.clear();
        }
        let max_x = render_width as i32 - 1;
        for (idx, ds) in drawsegs.iter().enumerate() {
            if masked_only && ds.masked_seg.is_none() {
                continue;
            }
            // Sprite clipping immediately ignores drawsegs that have no
            // silhouette clip and no masked mid-texture to render behind the
            // sprite, so omit them from the broadphase entirely.
            if !ds.sil_top && !ds.sil_bottom && ds.masked_seg.is_none() {
                continue;
            }
            let x1 = ds.x1.max(0);
            let x2 = ds.x2.min(max_x);
            if x1 > x2 {
                continue;
            }
            let b0 = (x1 as usize) / Self::BUCKET_WIDTH;
            let b1 = (x2 as usize) / Self::BUCKET_WIDTH;
            for b in b0..=b1.min(desired - 1) {
                self.buckets[b].push(idx as u32);
            }
        }
    }

    fn query(&mut self, x1: i32, x2: i32, render_width: usize, out: &mut Vec<u32>) {
        out.clear();
        if render_width == 0 || self.buckets.is_empty() {
            return;
        }
        let max_x = render_width as i32 - 1;
        let x1 = x1.max(0);
        let x2 = x2.min(max_x);
        if x1 > x2 {
            return;
        }
        let b0 = (x1 as usize) / Self::BUCKET_WIDTH;
        let b1 = (x2 as usize) / Self::BUCKET_WIDTH;
        let words = (self.index_count + 63) / 64;
        if self.seen.len() < words {
            self.seen.resize(words, 0);
        }
        let seen = &mut self.seen[..words];
        seen.fill(0);
        let buckets = &self.buckets;
        for b in b0..=b1.min(buckets.len() - 1) {
            for &idx in &buckets[b] {
                let i = idx as usize;
                if i < self.index_count {
                    seen[i >> 6] |= 1u64 << (i & 63);
                }
            }
        }
        for (wi, &word) in seen.iter().enumerate() {
            let mut bits = word;
            while bits != 0 {
                let bit = bits.trailing_zeros() as usize;
                out.push((wi * 64 + bit) as u32);
                bits &= bits - 1;
            }
        }
    }
}

/// Small chained hash index over the current frame's visplanes. Bucket chains
/// are appended in creation order so lookup finds the oldest equal plane,
/// matching the original linear `0..visplane_count` scan exactly.
struct VisplaneHash {
    head: Vec<i32>,
    tail: Vec<i32>,
    next: Vec<i32>,
}

impl VisplaneHash {
    const BUCKETS: usize = 256;

    fn new() -> Self {
        Self {
            head: vec![-1; Self::BUCKETS],
            tail: vec![-1; Self::BUCKETS],
            next: Vec::new(),
        }
    }

    fn begin_frame(&mut self) {
        self.head.fill(-1);
        self.tail.fill(-1);
    }

    #[inline]
    fn bucket(
        height: f64,
        pic: &[u8; 8],
        is_sky: bool,
        sky_line: Option<usize>,
        is_ceil: bool,
        light_level: i16,
        xoffs: f64,
        yoffs: f64,
    ) -> usize {
        #[inline]
        fn f64_key(v: f64) -> u64 {
            if v == 0.0 { 0 } else { v.to_bits() }
        }
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mix = |h: &mut u64, x: u64| {
            *h ^= x;
            *h = h.wrapping_mul(0x1000_0000_01b3);
        };
        mix(&mut h, f64_key(height));
        let mut pic_lo = 0u64;
        let mut pic_hi = 0u64;
        for (i, &b) in pic.iter().enumerate() {
            if i < 4 {
                pic_lo |= (b as u64) << (i * 8);
            } else {
                pic_hi |= (b as u64) << ((i - 4) * 8);
            }
        }
        mix(&mut h, pic_lo);
        mix(&mut h, pic_hi);
        mix(&mut h, u64::from(is_sky));
        match sky_line {
            Some(line) => {
                mix(&mut h, 1);
                mix(&mut h, line as u64);
            }
            None => mix(&mut h, 0),
        }
        mix(&mut h, u64::from(is_ceil));
        mix(&mut h, light_level as u16 as u64);
        mix(&mut h, f64_key(xoffs));
        mix(&mut h, f64_key(yoffs));
        (h as usize) & (Self::BUCKETS - 1)
    }

    fn insert(&mut self, idx: usize, bucket: usize) {
        if self.next.len() <= idx {
            self.next.resize(idx + 1, -1);
        }
        self.next[idx] = -1;
        let idx_i = idx as i32;
        if self.head[bucket] < 0 {
            self.head[bucket] = idx_i;
            self.tail[bucket] = idx_i;
        } else {
            let tail = self.tail[bucket];
            self.next[tail as usize] = idx_i;
            self.tail[bucket] = idx_i;
        }
    }
}

/// Persistent renderer state reused across frames (eliminates per-frame `Vec` allocations and
/// preserves Vanilla's global serial fuzz phase across frames and passes).
pub struct ViewportRenderer {
    visplanes: Vec<Visplane>,
    visplane_hash: VisplaneHash,
    drawsegs: Vec<DrawSeg>,
    plane_scratch: PlaneScratch,
    drawseg_grid: DrawSegGrid,
    sprite_ds_candidates: Vec<u32>,
    /// Per-frame column arenas backing `DrawSeg` ranges. Cleared (capacity
    /// retained) at the start of each viewport render.
    drawseg_cols: Vec<DrawSegCol>,
    drawseg_masked_u: Vec<i32>,
    ceiling_clip: Vec<i32>,
    floor_clip: Vec<i32>,
    /// Bitset of columns with `ceiling_clip[x] < floor_clip[x]`. Columns close
    /// monotonically front-to-back, so closed runs can be skipped without
    /// touching `ceiling_clip`/`floor_clip` state.
    open_cols: Vec<u64>,
    sprite_vis: Vec<SpriteCandidate>,
    sprite_cliptop: Vec<i32>,
    sprite_clipbot: Vec<i32>,
    touched_sectors_scratch: Vec<usize>,
    line_candidates_scratch: Vec<usize>,
    visited_sectors: Vec<bool>,
    /// Serial fuzz phase; persists across frames and is advanced only in
    /// global sprite/psprite draw order.
    fuzz: FuzzState,
    /// Render-side `ML_MAPPED` equivalent: lines that have been visibly rendered.
    mapped_lines: Vec<bool>,
    /// Lazily built per-flat mip pyramids for the optional anisotropic filter.
    flat_mips: HashMap<[u8; 8], FlatMips>,
    /// Gamma and active `PLAYPAL` index the cached flat mips were built for.
    flat_mips_palette: Option<(usize, usize)>,
    /// Reusable 4-column wall tile scratch for row-major framebuffer flushes.
    wall_batch: WallBatchScratch,
    /// Per-frame `R_FakeFlat` cache keyed by `(sector, back)`.
    sector_cache: SectorCache,
    /// Per-frame canonical floor/ceiling visplane indices per sector.
    sector_plane_cache: SectorPlaneCache,
}

impl ViewportRenderer {
    pub fn new() -> Self {
        Self {
            visplanes: Vec::with_capacity(64),
            visplane_hash: VisplaneHash::new(),
            drawsegs: Vec::with_capacity(256),
            plane_scratch: PlaneScratch::default(),
            drawseg_grid: DrawSegGrid::default(),
            sprite_ds_candidates: Vec::new(),
            drawseg_cols: Vec::new(),
            drawseg_masked_u: Vec::new(),
            ceiling_clip: Vec::new(),
            floor_clip: Vec::new(),
            open_cols: Vec::new(),
            sprite_vis: Vec::new(),
            sprite_cliptop: Vec::new(),
            sprite_clipbot: Vec::new(),
            touched_sectors_scratch: Vec::new(),
            line_candidates_scratch: Vec::new(),
            visited_sectors: Vec::new(),
            fuzz: FuzzState::default(),
            mapped_lines: Vec::new(),
            flat_mips: HashMap::new(),
            flat_mips_palette: None,
            wall_batch: WallBatchScratch::default(),
            sector_cache: SectorCache::new(),
            sector_plane_cache: SectorPlaneCache::new(),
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

/// Static uniform-grid broadphase over linedef AABBs for the read-only
/// sprite touched-sector query. Candidate lists are a conservative superset;
/// callers still apply the exact `segment_intersects_aabb` test and original
/// line order (`sort_unstable` + `dedup` on indices).
struct LineBroadphase {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    cell_size: f64,
    width: usize,
    height: usize,
    cells: Vec<Vec<usize>>,
}

impl LineBroadphase {
    fn build(lumps: &MapLumps) -> Option<Self> {
        const CELL: f64 = 256.0;
        let mut line_bounds: Vec<Option<(f64, f64, f64, f64)>> =
            Vec::with_capacity(lumps.linedefs.len());
        let mut any = false;
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for mld in &lumps.linedefs {
            // Match Level::from_map_lumps exactly: only lines with a present
            // front side/sector can contribute sectors to the touched list.
            let has_front = mld.sidenum[0] != NO_INDEX
                && (mld.sidenum[0] as usize) < lumps.sidedefs.len();
            if !has_front {
                line_bounds.push(None);
                continue;
            }
            let (Some(v1), Some(v2)) = (
                lumps.vertexes.get(mld.v1 as usize),
                lumps.vertexes.get(mld.v2 as usize),
            ) else {
                line_bounds.push(None);
                continue;
            };
            let x1 = map_fixed_to_f64(v1.x);
            let y1 = map_fixed_to_f64(v1.y);
            let x2 = map_fixed_to_f64(v2.x);
            let y2 = map_fixed_to_f64(v2.y);
            let (lx0, lx1) = (x1.min(x2), x1.max(x2));
            let (ly0, ly1) = (y1.min(y2), y1.max(y2));
            line_bounds.push(Some((lx0, ly0, lx1, ly1)));
            any = true;
            min_x = min_x.min(lx0);
            min_y = min_y.min(ly0);
            max_x = max_x.max(lx1);
            max_y = max_y.max(ly1);
        }
        if !any {
            return None;
        }
        let width = (((max_x - min_x) / CELL).floor() as isize + 1).max(1) as usize;
        let height = (((max_y - min_y) / CELL).floor() as isize + 1).max(1) as usize;
        let mut cells = vec![Vec::new(); width.checked_mul(height)?];
        for (line_idx, bounds) in line_bounds.into_iter().enumerate() {
            let Some((lx0, ly0, lx1, ly1)) = bounds else {
                continue;
            };
            let cx0 = (((lx0 - min_x) / CELL).floor() as isize).clamp(0, width as isize - 1)
                as usize;
            let cx1 = (((lx1 - min_x) / CELL).floor() as isize).clamp(0, width as isize - 1)
                as usize;
            let cy0 = (((ly0 - min_y) / CELL).floor() as isize).clamp(0, height as isize - 1)
                as usize;
            let cy1 = (((ly1 - min_y) / CELL).floor() as isize).clamp(0, height as isize - 1)
                as usize;
            for cy in cy0..=cy1 {
                let row = cy * width;
                for cx in cx0..=cx1 {
                    cells[row + cx].push(line_idx);
                }
            }
        }
        Some(Self {
            min_x,
            min_y,
            max_x,
            max_y,
            cell_size: CELL,
            width,
            height,
            cells,
        })
    }

    fn candidates(
        &self,
        minx: f64,
        miny: f64,
        maxx: f64,
        maxy: f64,
        out: &mut Vec<usize>,
    ) {
        out.clear();
        if maxx < self.min_x || minx > self.max_x || maxy < self.min_y || miny > self.max_y {
            return;
        }
        let cx0 = (((minx - self.min_x) / self.cell_size).floor() as isize)
            .clamp(0, self.width as isize - 1) as usize;
        let cx1 = (((maxx - self.min_x) / self.cell_size).floor() as isize)
            .clamp(0, self.width as isize - 1) as usize;
        let cy0 = (((miny - self.min_y) / self.cell_size).floor() as isize)
            .clamp(0, self.height as isize - 1) as usize;
        let cy1 = (((maxy - self.min_y) / self.cell_size).floor() as isize)
            .clamp(0, self.height as isize - 1) as usize;
        for cy in cy0..=cy1 {
            let row = cy * self.width;
            for cx in cx0..=cx1 {
                out.extend_from_slice(&self.cells[row + cx]);
            }
        }
        // Cells are built in ascending line order, but a line spanning several
        // cells can appear more than once and multi-cell queries merge several
        // sorted runs. Restore exact original line iteration order.
        out.sort_unstable();
        out.dedup();
    }
}

/// Precomputed per-map render geometry (built once on map load, read-only during simulation).
pub struct RenderMap {
    segs: Vec<RenderSeg>,
    /// Indices into `segs` for two-sided segs whose line has Boom
    /// `tranlump >= 0`, used by the translucent-source tracking gate.
    translucent_segs: Vec<usize>,
    subsectors: Vec<(usize, usize)>,
    nodes: Vec<MapNode>,
    sectors: Vec<SectorVisual>,
    sky_name: [u8; 8],
    line_broadphase: Option<LineBroadphase>,
}

/// Projected sprite entry used by the reusable `draw_things` visibility list.
#[derive(Clone, Copy)]
enum SpriteSrc {
    Thing(usize),
    Missile(usize),
    Puff(usize),
    TeleportFog(usize),
}

/// (source, tz, tx, world_x, world_y, world_z)
type SpriteCandidate = (SpriteSrc, f64, f64, f64, f64, f64);

/// Stable insertion rank of a sprite source (`draw_things` appends things,
/// missiles, puffs and teleport fogs in ascending index order). Used as the
/// tie-breaker for equal `tz` so the unstable sort keeps the exact stable
/// sort draw order without allocating merge scratch.
#[inline]
fn sprite_src_order(src: SpriteSrc) -> (u8, usize) {
    match src {
        SpriteSrc::Thing(i) => (0, i),
        SpriteSrc::Missile(i) => (1, i),
        SpriteSrc::Puff(i) => (2, i),
        SpriteSrc::TeleportFog(i) => (3, i),
    }
}

/// One sprite after the global visibility sort and all strip-independent
/// projection/sector/lighting/clip-setup work (`§4` of `RUM_AUDIT1.md`).
///
/// Nothing here depends on a column strip's drawseg state, so one list can be
/// shared by strip workers: each worker clips `x1..=x2` to its own columns and
/// runs the drawseg silhouette pass against its local drawsegs. Borrowed
/// fields point into render-long-lived tables/atlas maps, not into the
/// per-frame mutable renderer arenas.
#[derive(Clone, Copy)]
struct PreparedSprite<'a> {
    wx_fx: Fixed,
    wy_fy: Fixed,
    wz: f64,
    scale_x: f64,
    scale_y: f64,
    inv_scale_x: f64,
    inv_scale_y: f64,
    screen_x: f64,
    left_offset: i32,
    top_world_z: f64,
    width: i32,
    /// Global render-column span, already clamped to `0..render_width`.
    x1: i32,
    x2: i32,
    /// Precomputed Boom `R_DrawSprite` heightsec clip updates merged into
    /// `cliptop`/`clipbot` after drawseg silhouette clipping. `None` means no
    /// heightsec clip for that edge.
    heightsec_top: Option<i32>,
    heightsec_bottom: Option<i32>,
    trans_id: u32,
    fuzzy: bool,
    flip: bool,
    patch: &'a [u8],
    decoded: &'a DecodedPatch,
    shade_row: &'a [u32; 256],
    shade_index_row: &'a [u8; 256],
    bright: Option<BrightLookup<'a, 'a>>,
    sprite_tranmap: Option<&'a [u8]>,
    sprite_raw_row: Option<&'a [u8]>,
}

/// Resolve Boom `R_DrawSprite` heightsec clipping (`boom202/R_THINGS.C:843-876`)
/// once during sprite projection. The returned top/bottom values are merged
/// into per-column clip arrays because the source sector/heightsec state is
/// strip-independent.
#[allow(clippy::too_many_arguments)]
fn boom_heightsec_clip_bounds(
    level: &Level,
    view_heightsec: Option<usize>,
    center_sec: usize,
    wz: f64,
    top_world_z: f64,
    scale_y: f64,
    vz: f64,
    half_h: f64,
    view_h: i32,
) -> (Option<i32>, Option<i32>) {
    let Some(hs) = level.sectors[center_sec].heightsec else {
        return (None, None);
    };
    let Some(hs_sec) = level.sectors.get(hs) else {
        return (None, None);
    };
    let view_floor = view_heightsec
        .and_then(|p| level.sectors.get(p))
        .map(|s| fixed_to_f64(s.floor_height));
    let view_ceil = view_heightsec
        .and_then(|p| level.sectors.get(p))
        .map(|s| fixed_to_f64(s.ceiling_height));
    boom_heightsec_clip_math(
        fixed_to_f64(hs_sec.floor_height),
        fixed_to_f64(hs_sec.ceiling_height),
        view_floor,
        view_ceil,
        wz,
        top_world_z,
        scale_y,
        vz,
        half_h,
        view_h,
    )
}

/// Pure Boom `R_DrawSprite` heightsec clip math (`boom202/R_THINGS.C:843-876`),
/// split out of `boom_heightsec_clip_bounds` so the fake-floor/fake-ceiling
/// branches and their max/min merge are unit-testable without a full `Level`.
#[allow(clippy::too_many_arguments)]
fn boom_heightsec_clip_math(
    hs_floor: f64,
    hs_ceil: f64,
    view_floor: Option<f64>,
    view_ceil: Option<f64>,
    wz: f64,
    top_world_z: f64,
    scale_y: f64,
    vz: f64,
    half_h: f64,
    view_h: i32,
) -> (Option<i32>, Option<i32>) {
    let mut clip_top: Option<i32> = None;
    let mut clip_bottom: Option<i32> = None;
    if hs_floor > wz {
        let limit = hs_floor - vz;
        let h_raw = half_h - limit * scale_y;
        if h_raw >= 0.0 {
            let h = floor_to_i32(h_raw);
            if h < view_h {
                let bottom_clip =
                    limit <= 0.0 || view_floor.is_some_and(|f| vz > f);
                if bottom_clip {
                    clip_bottom = Some(match clip_bottom {
                        Some(old) => old.min(h),
                        None => h,
                    });
                } else {
                    let ct = h + 1;
                    clip_top = Some(match clip_top {
                        Some(old) => old.max(ct),
                        None => ct,
                    });
                }
            }
        }
    }
    if hs_ceil < top_world_z {
        let limit = hs_ceil - vz;
        let h_raw = half_h - limit * scale_y;
        if h_raw >= 0.0 {
            let h = floor_to_i32(h_raw);
            if h < view_h {
                let bottom_clip = view_ceil.is_some_and(|c| vz >= c);
                if bottom_clip {
                    clip_bottom = Some(match clip_bottom {
                        Some(old) => old.min(h),
                        None => h,
                    });
                } else {
                    let ct = h + 1;
                    clip_top = Some(match clip_top {
                        Some(old) => old.max(ct),
                        None => ct,
                    });
                }
            }
        }
    }
    (clip_top, clip_bottom)
}

/// Build render-only vertex coordinates with `P_RemoveSlimeTrails`
/// (`prboom2/src/p_setup.c:3251-3311`, killough 10/98): split seg vertices
/// (not endpoints of their parent linedef) are projected back onto that
/// linedef, reverting if the move exceeds 8 map units (linguortal guard).
/// Purely local to render geometry; sim `vertex_t` data is never changed.
fn render_only_vertices(lumps: &MapLumps) -> Vec<(f64, f64)> {
    let mut verts: Vec<(i32, i32)> = lumps
        .vertexes
        .iter()
        .map(|v| (v.x, v.y))
        .collect();
    let mut hit = vec![false; verts.len()];
    for seg in &lumps.segs {
        let Some(ld) = lumps.linedefs.get(seg.linedef as usize) else {
            continue;
        };
        let Some(lv1) = lumps.vertexes.get(ld.v1 as usize) else {
            continue;
        };
        let Some(lv2) = lumps.vertexes.get(ld.v2 as usize) else {
            continue;
        };
        let ldx = lv2.x.wrapping_sub(lv1.x);
        let ldy = lv2.y.wrapping_sub(lv1.y);
        if ldx == 0 || ldy == 0 {
            continue; // Skip orthogonal linedefs (never cause slime).
        }
        // Map-unit squared coefficients, matching the classic projection.
        let dx = (ldx >> MAP_FRACBITS) as i64;
        let dy = (ldy >> MAP_FRACBITS) as i64;
        let dx2 = dx.wrapping_mul(dx);
        let dy2 = dy.wrapping_mul(dy);
        let dxy = dx.wrapping_mul(dy);
        let s = dx2.wrapping_add(dy2);
        if s == 0 {
            continue;
        }
        for raw_v in [seg.v1, seg.v2] {
            let vi = raw_v as usize;
            if vi >= verts.len() || hit[vi] {
                continue;
            }
            hit[vi] = true;
            if raw_v == ld.v1 as u32 || raw_v == ld.v2 as u32 {
                continue;
            }
            let (x0, y0) = verts[vi];
            let x1 = lv1.x;
            let y1 = lv1.y;
            let num_x = dx2
                .wrapping_mul(x0 as i64)
                .wrapping_add(dy2.wrapping_mul(x1 as i64))
                .wrapping_add(dxy.wrapping_mul(y0.wrapping_sub(y1) as i64));
            let num_y = dy2
                .wrapping_mul(y0 as i64)
                .wrapping_add(dx2.wrapping_mul(y1 as i64))
                .wrapping_add(dxy.wrapping_mul(x0.wrapping_sub(x1) as i64));
            let px = (num_x / s) as i32;
            let py = (num_y / s) as i32;
            let max_move = 8 * MAP_FRACUNIT as i64;
            if (px as i64 - x0 as i64).abs() > max_move
                || (py as i64 - y0 as i64).abs() > max_move
            {
                continue;
            }
            verts[vi] = (px, py);
        }
    }
    verts
        .into_iter()
        .map(|(x, y)| (map_fixed_to_f64(x), map_fixed_to_f64(y)))
        .collect()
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
        level: &Level,
        stack: &WadStack,
        atlas: &mut TextureAtlas,
        mode: GameMode,
        episode: u8,
        map_num: u8,
    ) -> Self {
        let render_verts = render_only_vertices(lumps);
        let mut segs = Vec::with_capacity(lumps.segs.len());
        for seg in &lumps.segs {
            let vi1 = seg.v1 as usize;
            let vi2 = seg.v2 as usize;
            let v1 = lumps.vertexes.get(vi1).copied();
            let v2 = lumps.vertexes.get(vi2).copied();
            let ld = lumps.linedefs.get(seg.linedef as usize).copied();
            let (Some(v1), Some(v2), Some(ld)) = (v1, v2, ld) else {
                continue;
            };
            let side = (seg.side as usize).min(1);
            let front_side_idx = ld.sidenum[side];
            if front_side_idx == NO_INDEX {
                continue;
            }
            let Some(front_sd) = lumps.sidedefs.get(front_side_idx as usize) else {
                continue;
            };
            let back_side_idx = ld.sidenum[side ^ 1];
            let back_sector = if back_side_idx != NO_INDEX {
                lumps
                    .sidedefs
                    .get(back_side_idx as usize)
                    .map(|sd| sd.sector as usize)
            } else {
                None
            };

            // Render-only pseudo vertices fix BSP split-point slime trails;
            // texture u length uses the original seg endpoints.
            let (x1, y1) = render_verts
                .get(vi1)
                .copied()
                .unwrap_or((map_fixed_to_f64(v1.x), map_fixed_to_f64(v1.y)));
            let (x2, y2) = render_verts
                .get(vi2)
                .copied()
                .unwrap_or((map_fixed_to_f64(v2.x), map_fixed_to_f64(v2.y)));
            let seg_dx = map_fixed_to_f64(v2.x) - map_fixed_to_f64(v1.x);
            let seg_dy = map_fixed_to_f64(v2.y) - map_fixed_to_f64(v1.y);
            let seg_len = (seg_dx * seg_dx + seg_dy * seg_dy).sqrt();
            let initial_texture_offset = front_sd.texture_offset as f64;
            let u_start = map_fixed_to_f64(seg.offset) + initial_texture_offset;
            let u_end = u_start + seg_len;

            segs.push(RenderSeg {
                linedef: seg.linedef as usize,
                side: side as u8,
                x1,
                y1,
                x2,
                y2,
                side_idx: front_side_idx as usize,
                initial_texture_offset,
                u_start,
                u_end,
                row_offset: front_sd.row_offset as f64,
                flags: ld.flags,
                front_sector: front_sd.sector as usize,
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
            .map(|ss| (ss.first_seg as usize, ss.num_segs as usize))
            .collect();

        let sectors = lumps
            .sectors
            .iter()
            .map(|s| SectorVisual {
                floor_flat: atlas.get_or_load_flat(stack, &s.floor_pic).copied(),
                ceil_flat: atlas.get_or_load_flat(stack, &s.ceiling_pic).copied(),
            })
            .collect();

        let sky_name = sky_name_for(mode, episode, map_num);
        let translucent_segs = segs
            .iter()
            .enumerate()
            .filter_map(|(idx, seg)| {
                (seg.back_sector.is_some()
                    && level
                        .lines
                        .get(seg.linedef)
                        .is_some_and(|line| line.tranlump >= 0))
                .then_some(idx)
            })
            .collect();

        Self {
            segs,
            translucent_segs,
            subsectors,
            nodes: lumps.nodes.clone(),
            sectors,
            sky_name,
            line_broadphase: LineBroadphase::build(lumps),
        }
    }
}

/// Marker in `drawseg_masked_u` for a clipped column or one whose masked mid
/// has already been drawn. Masked columns are consumed exactly once in global
/// back-to-front order across sprite-behind passes and `R_DrawMasked`, so this
/// per-column state must stay private to the serial pass (never shared across
/// strip workers).
const MASKED_COL_DRAWN: i32 = i32::MIN;

/// Consume a masked-mid column's texture U coordinate exactly once. Returns
/// `None` if the column was clipped or already drawn by an earlier sprite-
/// behind pass. Masked columns are drawn serially in global back-to-front
/// order; a strip worker must keep its own copy of the marker array.
#[inline]
fn take_masked_u(mask: &mut [i32], idx: usize) -> Option<i32> {
    let slot = &mut mask[idx];
    if *slot == MASKED_COL_DRAWN {
        None
    } else {
        let u = *slot;
        *slot = MASKED_COL_DRAWN;
        Some(u)
    }
}

/// Vanilla `drawseg_t` (`r_defs.h`) for per-column sprite clipping and masked mid-textures.
/// Per-column values live in `ViewportRenderer`'s reusable arenas at
/// `col_start + (x - x1)` (clipping/mask columns indexed at `masked_start`).
#[derive(Clone, Copy)]
struct DrawSeg {
    x1: i32,
    x2: i32,
    col_start: usize,
    sil_top: bool,
    sil_bottom: bool,
    tsil_height: f64,
    bsil_height: f64,
    /// Endpoint scales evaluated at the clipped seg endpoints.
    scale1: f64,
    scale2: f64,
    /// Unclipped segment endpoints for point-side classification.
    seg_x1: Fixed,
    seg_y1: Fixed,
    seg_x2: Fixed,
    seg_y2: Fixed,
    /// `Some(seg_idx)` when this two-sided seg has a masked mid-texture (`R_RenderMaskedSegRange`).
    masked_seg: Option<usize>,
    /// Start in `drawseg_masked_u` (`MASKED_COL_DRAWN` = clipped or already drawn).
    masked_start: usize,
    /// Precomputed masked-mid vertical anchor and light state shared by every
    /// sprite-behind pass and the final `R_DrawMasked` pass.
    masked_v_anchor: f64,
    masked_light: PreparedScaleLight,
}

/// Per-column state written by a wall segment and consumed by sprite/masked
/// clipping. Packing the three fields keeps resize/read/write locality on one
/// 16-byte entry.
#[derive(Clone, Copy)]
struct DrawSegCol {
    dist: f64,
    top: i32,
    bot: i32,
}

/// Profiling-only viewport counters and sub-pass timings for one rendered frame.
/// Populated only when `render_viewport` receives `Some(&mut ViewportStats)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ViewportStats {
    pub render_seg_calls: u64,
    pub render_segs_visible: u64,
    pub drawsegs: u64,
    pub solid_columns: u64,
    pub wall_mid_tiers: u64,
    pub wall_top_tiers: u64,
    pub wall_bot_tiers: u64,
    pub visplanes: u64,
    pub visplanes_rendered: u64,
    pub visplanes_sky: u64,
    pub things_active: u64,
    pub things_projected: u64,
    pub sprites_drawn: u64,
    pub sprite_drawseg_tests: u64,
    pub masked_seg_calls: u64,
    pub touched_calls: u64,
    pub touched_line_tests: u64,
    pub touched_intersections: u64,
    pub touched_sectors_returned: u64,
    pub wall_pixels: u64,
    pub flat_pixels: u64,
    pub sky_pixels: u64,
    pub masked_pixels: u64,
    pub sprite_pixels: u64,
    pub clear_ns: u64,
    pub bsp_ns: u64,
    pub planes_ns: u64,
    pub things_ns: u64,
    pub masked_ns: u64,
    pub psprites_ns: u64,
}

#[inline]
fn elapsed_ns(start: Option<Instant>) -> u64 {
    start
        .map(|t| t.elapsed().as_nanos().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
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
    /// Boom selected view colormap (`R_SetupFrame`: sector control
    /// bottom/mid/top map, 0 = primary COLORMAP). Always 0 for cl2-4.
    view_colormap: usize,
    /// Boom player-selected sector `heightsec` used by `R_FakeFlat`/sprites.
    view_heightsec: Option<usize>,
    is_boom: bool,
    /// Maintain the parallel 3D palette-index buffer for Boom translucency.
    track_palette_indices: bool,
    sky_vscale: f64,
    sky_projection: SkyProjection,
    focal_x_render: f64,
    focal_y: f64,
    frustum_slope: f64,
    fuzz_ref_height: usize,
    ceiling_clip: &'a mut Vec<i32>,
    floor_clip: &'a mut Vec<i32>,
    open_cols: &'a mut Vec<u64>,
    solid_cols: usize,
    visplanes: &'a mut Vec<Visplane>,
    visplane_count: &'a mut usize,
    visplane_hash: &'a mut VisplaneHash,
    plane_scratch: &'a mut PlaneScratch,
    drawsegs: &'a mut Vec<DrawSeg>,
    drawseg_grid: &'a mut DrawSegGrid,
    sprite_ds_candidates: &'a mut Vec<u32>,
    drawseg_cols: &'a mut Vec<DrawSegCol>,
    drawseg_masked_u: &'a mut Vec<i32>,
    sprite_vis: &'a mut Vec<SpriteCandidate>,
    sprite_cliptop: &'a mut Vec<i32>,
    sprite_clipbot: &'a mut Vec<i32>,
    touched_sectors_scratch: &'a mut Vec<usize>,
    line_candidates_scratch: &'a mut Vec<usize>,
    visited_sectors: &'a mut Vec<bool>,
    /// Serial fuzz phase shared with psprites; see `FuzzState`.
    fuzz: &'a mut FuzzState,
    mapped_lines: &'a mut Vec<bool>,
    flat_mips: &'a mut HashMap<[u8; 8], FlatMips>,
    wall_batch: &'a mut WallBatchScratch,
    wall_group: WallGroup<'a>,
    aniso_flats: bool,
    /// Active brightmap set (only populated when the user toggle is on).
    brightmaps: Option<&'a crate::render::brightmaps::BrightmapSet>,
    stretch_sky: bool,
    stats: Option<&'a mut ViewportStats>,
    sector_cache: &'a mut SectorCache,
    sector_plane_cache: &'a mut SectorPlaneCache,
    tex_cache: TexResolveCache<'a>,
}

impl<'a> RenderCtx<'a> {
    #[inline]
    fn put_pixel(&mut self, col: usize, row: usize, px: u32, px_idx: u8) {
        let dst_y = self.view.y + row;
        let dst_x = self.view.x + (col << self.detail_shift);
        if dst_y >= self.fb.height || dst_x >= self.fb.width {
            return;
        }
        let idx = dst_y * self.fb.width + dst_x;
        self.fb.pixels[idx] = px;
        if self.track_palette_indices {
            self.fb.palette_indices[idx] = px_idx;
        }
        if self.detail_shift != 0 && dst_x + 1 < self.fb.width {
            self.fb.pixels[idx + 1] = px;
            if self.track_palette_indices {
                self.fb.palette_indices[idx + 1] = px_idx;
            }
        }
    }

    /// Record a contiguous vertical span of wall pixels once per column
    /// (keeps the pixel counter off the per-pixel hot path).
    #[inline]
    fn note_wall_pixels(&mut self, col: usize, rows: i32) {
        if self.stats.is_none() || rows <= 0 {
            return;
        }
        let x_pixels = if self.detail_shift == 0 {
            1u64
        } else {
            let dst_x = self.view.x + (col << self.detail_shift);
            if dst_x + 1 < self.fb.width {
                2
            } else {
                1
            }
        };
        let count = rows as u64 * x_pixels;
        if let Some(s) = self.stats.as_deref_mut() {
            s.wall_pixels += count;
        }
    }

    /// Plain (non-Boom) sector view: frame-interpolated heights and the raw
    /// static flat offsets used by the Vanilla renderer.
    fn plain_sector(&mut self, idx: usize) -> FakeSector {
        let slot = idx.saturating_mul(2);
        if let Some((sector, _, _)) = self.sector_cache.get(slot) {
            return sector;
        }
        let result = if let Some(sec) = self.level.sectors.get(idx) {
            let fsec = self.frame.sectors.get(idx);
            FakeSector {
                floor_height: fsec.map(|s| s.floor).unwrap_or(0.0),
                ceiling_height: fsec.map(|s| s.ceiling).unwrap_or(0.0),
                floor_pic: sec.floor_pic,
                ceiling_pic: sec.ceiling_pic,
                sky_line: None,
                light_level: sec.light_level,
                floor_xoffs: fixed_to_f64(sec.floor_xoffs),
                floor_yoffs: fixed_to_f64(sec.floor_yoffs),
                ceiling_xoffs: fixed_to_f64(sec.ceiling_xoffs),
                ceiling_yoffs: fixed_to_f64(sec.ceiling_yoffs),
                heightsec: sec.heightsec,
                floorlightsec: sec.floorlightsec,
                ceilinglightsec: sec.ceilinglightsec,
            }
        } else {
            FakeSector {
                floor_height: 0.0,
                ceiling_height: 0.0,
                floor_pic: [0; 8],
                ceiling_pic: [0; 8],
                sky_line: None,
                light_level: 0,
                floor_xoffs: 0.0,
                floor_yoffs: 0.0,
                ceiling_xoffs: 0.0,
                ceiling_yoffs: 0.0,
                heightsec: None,
                floorlightsec: None,
                ceilinglightsec: None,
            }
        };
        self.sector_cache.put(slot, result, 0, 0);
        result
    }

    /// Exact Boom `R_FakeFlat(sec, &tempsec, &floorlight, &ceillight, back)`
    /// (`R_BSP.C:273-355`), using interpolated frame sector heights/offsets.
    #[inline(always)]
    fn fake_flat(&mut self, sec_idx: usize, back: bool) -> (FakeSector, i16, i16) {
        // The cache is sized to `2 * sectors.len()` for the current frame, so
        // a hit already implies `sec_idx` is a valid sector for this map.
        let slot = sec_idx.saturating_mul(2) + usize::from(back);
        if let Some(cached) = self.sector_cache.get(slot) {
            return cached;
        }
        self.fake_flat_slow(sec_idx, back, slot)
    }

    #[inline(never)]
    fn fake_flat_slow(
        &mut self,
        sec_idx: usize,
        back: bool,
        slot: usize,
    ) -> (FakeSector, i16, i16) {
        let Some(sec) = self.level.sectors.get(sec_idx) else {
            let plain = self.plain_sector(sec_idx);
            return (plain, 0, 0);
        };
        let light_of = |idx: Option<usize>, fallback: i16| -> i16 {
            idx.and_then(|i| self.level.sectors.get(i))
                .map(|s| s.light_level)
                .unwrap_or(fallback)
        };
        let mut floorlight = light_of(sec.floorlightsec, sec.light_level);
        let mut ceillight = light_of(sec.ceilinglightsec, sec.light_level);
        let fsec = self.frame.sectors.get(sec_idx);
        let mut out = FakeSector {
            floor_height: fsec.map(|s| s.floor).unwrap_or(0.0),
            ceiling_height: fsec.map(|s| s.ceiling).unwrap_or(0.0),
            floor_pic: sec.floor_pic,
            ceiling_pic: sec.ceiling_pic,
            sky_line: sec.sky_line,
            light_level: sec.light_level,
            floor_xoffs: fsec.map(|s| s.floor_xoffs).unwrap_or(0.0),
            floor_yoffs: fsec.map(|s| s.floor_yoffs).unwrap_or(0.0),
            ceiling_xoffs: fsec.map(|s| s.ceiling_xoffs).unwrap_or(0.0),
            ceiling_yoffs: fsec.map(|s| s.ceiling_yoffs).unwrap_or(0.0),
            heightsec: sec.heightsec,
            floorlightsec: sec.floorlightsec,
            ceilinglightsec: sec.ceilinglightsec,
        };
        if let Some(hs_idx) = sec.heightsec {
            let Some(s) = self.level.sectors.get(hs_idx) else {
                self.sector_cache.put(slot, out, floorlight, ceillight);
                return (out, floorlight, ceillight);
            };
            let player_sec_heightsec = self.view_heightsec;
            let underwater = player_sec_heightsec
                .map(|phs| {
                    self.vz
                        <= self
                            .frame
                            .sectors
                            .get(phs)
                            .map(|f| f.floor)
                            .unwrap_or(0.0)
                })
                .unwrap_or(false);
            let hs_f = self.frame.sectors.get(hs_idx);
            let s_floor = hs_f.map(|f| f.floor).unwrap_or(0.0);
            let s_ceil = hs_f.map(|f| f.ceiling).unwrap_or(0.0);
            let s_floor_x = hs_f.map(|f| f.floor_xoffs).unwrap_or(0.0);
            let s_floor_y = hs_f.map(|f| f.floor_yoffs).unwrap_or(0.0);
            let s_ceil_x = hs_f.map(|f| f.ceiling_xoffs).unwrap_or(0.0);
            let s_ceil_y = hs_f.map(|f| f.ceiling_yoffs).unwrap_or(0.0);

            out.floor_height = s_floor;
            out.ceiling_height = s_ceil;

            // C: `(underwater && (floorheight=sec.floor, ceilingheight=s.floor-1,
            // !back)) || viewz <= s->floorheight`. The assignments execute
            // whenever `underwater` is true, regardless of `back`.
            let underwater_branch = if underwater {
                out.floor_height = fsec.map(|f| f.floor).unwrap_or(0.0);
                out.ceiling_height = s_floor - 1.0;
                !back
            } else {
                false
            };
            if underwater_branch || self.vz <= s_floor {
                out.floor_pic = s.floor_pic;
                out.floor_xoffs = s_floor_x;
                out.floor_yoffs = s_floor_y;
                if underwater {
                    if doom_sim::level::is_sky_flat(&s.ceiling_pic) {
                        out.floor_height = out.ceiling_height + 1.0;
                        out.ceiling_pic = out.floor_pic;
                        out.ceiling_xoffs = out.floor_xoffs;
                        out.ceiling_yoffs = out.floor_yoffs;
                    } else {
                        out.ceiling_pic = s.ceiling_pic;
                        out.ceiling_xoffs = s_ceil_x;
                        out.ceiling_yoffs = s_ceil_y;
                    }
                }
                out.light_level = s.light_level;
                floorlight = light_of(s.floorlightsec, s.light_level);
                ceillight = light_of(s.ceilinglightsec, s.light_level);
            } else if let Some(phs) = player_sec_heightsec {
                let phs_ceil = self
                    .frame
                    .sectors
                    .get(phs)
                    .map(|f| f.ceiling)
                    .unwrap_or(0.0);
                if self.vz >= phs_ceil && fsec.map(|f| f.ceiling).unwrap_or(0.0) > s_ceil {
                    // Above-ceiling hack (`R_FakeFlat`): copy the *original*
                    // sector's ceiling pic/offsets to both planes, then use
                    // the control sector's floor only when it is not sky.
                    let orig_ceil_pic = out.ceiling_pic;
                    let orig_ceil_x = out.ceiling_xoffs;
                    let orig_ceil_y = out.ceiling_yoffs;
                    out.ceiling_height = s_ceil;
                    out.floor_height = s_ceil + 1.0;
                    out.floor_pic = orig_ceil_pic;
                    out.ceiling_pic = orig_ceil_pic;
                    out.floor_xoffs = orig_ceil_x;
                    out.floor_yoffs = orig_ceil_y;
                    out.ceiling_xoffs = orig_ceil_x;
                    out.ceiling_yoffs = orig_ceil_y;
                    if !doom_sim::level::is_sky_flat(&s.floor_pic) {
                        out.ceiling_height = fsec.map(|f| f.ceiling).unwrap_or(0.0);
                        out.floor_pic = s.floor_pic;
                        out.floor_xoffs = s_floor_x;
                        out.floor_yoffs = s_floor_y;
                    }
                    out.light_level = s.light_level;
                    floorlight = light_of(s.floorlightsec, s.light_level);
                    ceillight = light_of(s.ceilinglightsec, s.light_level);
                }
            }
        }
        self.sector_cache.put(slot, out, floorlight, ceillight);
        (out, floorlight, ceillight)
    }

    /// Prepare the segment/sprite-invariant scale-light state once per draw
    /// call, then evaluate only the distance-dependent part per column.
    #[inline]
    fn prepare_scalelight(&self, sector_light: i16, contrast: i32) -> PreparedScaleLight {
        PreparedScaleLight::new(
            self.tables.mode,
            self.fixed_colormap,
            self.extralight,
            sector_light,
            contrast,
        )
    }

    /// Continuous 256-step variant of Vanilla `scalelight[lightnum][j]`
    /// (`r_main.c:745-759`) for walls and sprites.
    #[inline]
    fn scalelight(&self, sector_light: i16, dist: f64, contrast: i32) -> ShadeRow {
        self.prepare_scalelight(sector_light, contrast).shade(dist)
    }

    /// Conservative `R_CheckBBox` (`doom_og/r_bsp.c:381-487`): returns `false` only when
    /// the child bounding box `[top, bottom, left, right]` is entirely behind the camera,
    /// outside the horizontal frustum, or occluded by `ceiling_clip >= floor_clip`.
    fn check_bbox(&self, bbox: &[i32; 4]) -> bool {
        let top = map_fixed_to_f64(bbox[0]);
        let bottom = map_fixed_to_f64(bbox[1]);
        let left = map_fixed_to_f64(bbox[2]);
        let right = map_fixed_to_f64(bbox[3]);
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
        let lo = x1 as usize;
        let hi = x2_excl as usize;
        if lo < hi {
            let first_word = lo >> 6;
            let last_word = (hi - 1) >> 6;
            for wi in first_word..=last_word {
                let mut bits = self.open_cols[wi];
                if wi == first_word {
                    bits &= !0u64 << (lo & 63);
                }
                if wi == last_word {
                    let end = hi & 63;
                    if end != 0 {
                        bits &= (1u64 << end) - 1;
                    }
                }
                if bits != 0 {
                    return true;
                }
            }
        }
        false
    }

    /// Render-only sector association for a thing: collect every sector whose
    /// linedef touches the thing's world-space AABB (plus the center point's
    /// sector), without modifying `mobj->subsector` or any sim state. This
    /// matches the "link sprites to all sectors their bounding box touches"
    /// ledge/lift flicker fix in a read-only renderer. `center_ss` is the
    /// already-computed center subsector; `sectors` and `candidates` are
    /// reusable scratch buffers (no per-sprite allocation).
    fn touched_sectors_for_box(
        &mut self,
        wx: Fixed,
        wy: Fixed,
        radius: Fixed,
        center_ss: usize,
        sectors: &mut Vec<usize>,
        candidates: &mut Vec<usize>,
    ) {
        let cx = fixed_to_f64(wx);
        let cy = fixed_to_f64(wy);
        let r = fixed_to_f64(radius).max(0.0);
        let minx = cx - r;
        let maxx = cx + r;
        let miny = cy - r;
        let maxy = cy + r;
        sectors.clear();
        let mut intersections = 0u64;
        let mut line_tests = 0u64;
        if let Some(s) = self.level.subsectors.get(center_ss) {
            sectors.push(s.sector);
        }
        let mut test_line = |ld: &doom_sim::level::LineDef| {
            line_tests += 1;
            let (Some(front), back) = (ld.front_sector, ld.back_sector) else {
                return;
            };
            let x1 = fixed_to_f64(ld.v1.x);
            let y1 = fixed_to_f64(ld.v1.y);
            let x2 = fixed_to_f64(ld.v2.x);
            let y2 = fixed_to_f64(ld.v2.y);
            if !segment_intersects_aabb(x1, y1, x2, y2, minx, miny, maxx, maxy) {
                return;
            }
            intersections += 1;
            if !sectors.contains(&front) {
                sectors.push(front);
            }
            if let Some(b) = back {
                if !sectors.contains(&b) {
                    sectors.push(b);
                }
            }
        };
        if let Some(broadphase) = &self.rmap.line_broadphase {
            broadphase.candidates(minx, miny, maxx, maxy, candidates);
            for &line_idx in candidates.iter() {
                if let Some(ld) = self.level.lines.get(line_idx) {
                    test_line(ld);
                }
            }
        } else {
            for ld in &self.level.lines {
                test_line(ld);
            }
        }
        let returned = sectors.len() as u64;
        if let Some(s) = self.stats.as_deref_mut() {
            s.touched_calls += 1;
            s.touched_line_tests += line_tests;
            s.touched_intersections += intersections;
            s.touched_sectors_returned += returned;
        }
    }

    fn render_bsp_node(&mut self, node_id: i32) {
        if self.solid_cols >= self.render_width {
            return;
        }
        if (node_id & NF_SUBSECTOR) != 0 {
            let ss_idx = if node_id == -1 {
                0
            } else {
                (node_id & !NF_SUBSECTOR) as usize
            };
            self.render_subsector(ss_idx);
            return;
        }
        let Some(&node) = self.rmap.nodes.get(node_id as usize) else {
            return;
        };
        let dx = self.vx - map_fixed_to_f64(node.x);
        let dy = self.vy - map_fixed_to_f64(node.y);
        let cross =
            dx * map_fixed_to_f64(node.dy) - dy * map_fixed_to_f64(node.dx);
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
        sky_line: Option<usize>,
        is_ceil: bool,
        light_level: i16,
        xoffs: f64,
        yoffs: f64,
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
                sky_line,
                is_ceil,
                light_level,
                xoffs,
                yoffs,
                minx,
                maxx,
                top: vec![u16::MAX; len],
                bottom: vec![0; len],
                sector_idx,
            });
        } else {
            let pl = &mut self.visplanes[idx];
            let old_minx = pl.minx;
            let old_maxx = pl.maxx;
            pl.height = height;
            pl.pic = pic;
            pl.is_sky = is_sky;
            pl.sky_line = sky_line;
            pl.is_ceil = is_ceil;
            pl.light_level = light_level;
            pl.xoffs = xoffs;
            pl.yoffs = yoffs;
            pl.minx = minx;
            pl.maxx = maxx;
            pl.sector_idx = sector_idx;
            if pl.top.len() != len {
                pl.top.clear();
                pl.top.resize(len, u16::MAX);
            } else if old_minx <= old_maxx {
                // Every prior mark for this visplane lies inside its recorded
                // `minx..=maxx` span; clearing only that span restores the
                // u16::MAX sentinel without rewriting the whole screen buffer.
                let last = len as i32 - 1;
                let lo = (old_minx + 1).clamp(0, last) as usize;
                let hi = (old_maxx + 1).clamp(0, last) as usize;
                if lo <= hi {
                    pl.top[lo..=hi].fill(u16::MAX);
                }
            }
            // `bottom[x]` is only read when `top[x] != u16::MAX`, and every
            // write of `top` is paired with `bottom`, so old values never
            // need clearing (only the buffer length must match the view).
            if pl.bottom.len() != len {
                pl.bottom.resize(len, 0);
            }
        }
    }

    /// Vanilla `R_FindPlane` (`r_plane.c:217-259`).
    fn find_plane(
        &mut self,
        mut height: f64,
        pic: [u8; 8],
        is_sky: bool,
        sky_line: Option<usize>,
        is_ceil: bool,
        mut light_level: i16,
        xoffs: f64,
        yoffs: f64,
        sector_idx: usize,
    ) -> usize {
        let sky_line = if is_sky { sky_line } else { None };
        if is_sky {
            height = 0.0;
            light_level = 0;
        }
        let count = *self.visplane_count;
        let bucket =
            VisplaneHash::bucket(height, &pic, is_sky, sky_line, is_ceil, light_level, xoffs, yoffs);
        let mut i = self.visplane_hash.head[bucket];
        while i >= 0 {
            let idx = i as usize;
            if idx < count {
                let pl = &self.visplanes[idx];
                if pl.height == height
                    && pl.pic == pic
                    && pl.is_sky == is_sky
                    && pl.sky_line == sky_line
                    && pl.is_ceil == is_ceil
                    && pl.light_level == light_level
                    && pl.xoffs == xoffs
                    && pl.yoffs == yoffs
                {
                    return idx;
                }
            }
            i = self.visplane_hash.next[idx];
        }
        let idx = count;
        let minx = self.render_width as i32;
        self.reset_visplane(
            idx, height, pic, is_sky, sky_line, is_ceil, light_level, xoffs, yoffs,
            sector_idx, minx, -1,
        );
        self.visplane_hash.insert(idx, bucket);
        *self.visplane_count = idx + 1;
        idx
    }

    /// Vanilla `R_CheckPlane` (`r_plane.c:265-324`).
    fn check_plane(&mut self, pl_idx: usize, start: i32, stop: i32) -> usize {
        let (minx, maxx) = {
            let pl = &self.visplanes[pl_idx];
            (pl.minx, pl.maxx)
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
            let last = pl.top.len() as i32 - 1;
            let lo = (intrl + 1).clamp(0, last) as usize;
            let hi = (intrh + 1).clamp(0, last) as usize;
            if lo <= hi && plane_span_marked(&pl.top[lo..=hi]) {
                overlap = true;
            }
        }

        if !overlap {
            let pl_mut = &mut self.visplanes[pl_idx];
            pl_mut.minx = unionl;
            pl_mut.maxx = unionh;
            return pl_idx;
        }

        let (
            height,
            pic,
            is_sky,
            sky_line,
            is_ceil,
            light_level,
            xoffs,
            yoffs,
            sector_idx,
        ) = {
            let pl = &self.visplanes[pl_idx];
            (
                pl.height,
                pl.pic,
                pl.is_sky,
                pl.sky_line,
                pl.is_ceil,
                pl.light_level,
                pl.xoffs,
                pl.yoffs,
                pl.sector_idx,
            )
        };
        let idx = *self.visplane_count;
        self.reset_visplane(
            idx, height, pic, is_sky, sky_line, is_ceil, light_level, xoffs, yoffs,
            sector_idx, start, stop,
        );
        let bucket =
            VisplaneHash::bucket(height, &pic, is_sky, sky_line, is_ceil, light_level, xoffs, yoffs);
        self.visplane_hash.insert(idx, bucket);
        *self.visplane_count = idx + 1;
        idx
    }

    /// Vanilla `R_DrawPlanes` (`r_plane.c:367-450`): draw all collected
    /// floor/ceiling visplanes. Each visplane is converted to per-row active
    /// column runs so distance, z-lighting, and shade-row selection happen once
    /// per screen row and pixels are written row-major. Formula order and
    /// pixel membership are identical to the former column-first path.
    fn draw_planes(&mut self) {
        if self.track_palette_indices {
            self.draw_planes_impl::<true>();
        } else {
            self.draw_planes_impl::<false>();
        }
    }

    fn draw_planes_impl<const TRACK_INDICES: bool>(&mut self) {
        let default_sky_tex = self.atlas.get_texture(&self.rmap.sky_name);
        let plane_count = *self.visplane_count;
        let render_width = self.render_width;
        let view = self.view;
        let view_h = view.height;
        let view_x = view.x;
        let view_y = view.y;
        let detail_shift = self.detail_shift;
        let half_w = (render_width as f64) * 0.5;
        let half_h = (view_h as f64) * 0.5;
        let focal_x = self.focal_x_render.max(1e-9);
        let focal_y = self.focal_y;
        let vz = self.vz;
        let vx = self.vx;
        let vy = self.vy;
        let sky_vscale = self.sky_vscale;
        let sky_projection = self.sky_projection;
        let sky_column_step = sky_column_angle_step(sky_vscale, detail_shift);
        let angle_rad = self.angle_rad;
        let cos_a = self.cos_a;
        let sin_a = self.sin_a;
        let extralight = self.extralight;
        let fixed_colormap = self.fixed_colormap;
        let view_colormap = self.view_colormap;
        let is_boom = self.is_boom;
        let aniso_flats = self.aniso_flats;
        let brightmaps = self.brightmaps;
        let stretch_sky = self.stretch_sky;
        let tables = self.tables;
        let atlas = self.atlas;
        let rmap = self.rmap;
        let level = self.level;
        let frame = self.frame;
        let fb_width = self.fb.width;
        let fb_height = self.fb.height;
        // Boom `do_draw_plane`: sky is always `fullcolormap` (selected
        // colormap row 0), ignoring invulnerability/infrared. Vanilla keeps
        // its fixed-colormap behavior unchanged.
        let fixed_sky_row = if is_boom {
            Some(tables.row_for_colormap(view_colormap, ShadeRow::Fixed(0)))
        } else {
            fixed_colormap.map(|cm| tables.row(ShadeRow::exact_row(cm)))
        };
        let fixed_sky_index_row = if !TRACK_INDICES {
            None
        } else if is_boom {
            Some(tables.index_row_for_colormap(
                view_colormap,
                ShadeRow::Fixed(0),
            ))
        } else {
            fixed_colormap.map(|cm| {
                tables.index_row_for_colormap(0, ShadeRow::exact_row(cm))
            })
        };
        let full2_cols = if detail_shift == 0 {
            0
        } else {
            fb_width.saturating_sub(view_x) / 2
        };
        let centery = (view_h as f64) * 0.5;

        let mut ps = std::mem::take(&mut *self.plane_scratch);
        let mut dirs_ready = false;

        let mut rendered = 0u64;
        let mut sky_planes = 0u64;
        let mut flat_px = 0u64;
        let mut sky_px = 0u64;
        let pixels = &mut self.fb.pixels;
        let pixel_indices = &mut self.fb.palette_indices;
        let visplanes = &self.visplanes;
        let level_time = level.level_time;
        const FLAT_RESOLVE_CACHE_SIZE: usize = 64;
        let mut flat_resolve_cache: [(
            bool,
            u64,
            i32,
            Option<([u8; 8], &[u8; 4096])>,
        ); FLAT_RESOLVE_CACHE_SIZE] = [(false, 0, 0, None); FLAT_RESOLVE_CACHE_SIZE];
        for i in 0..plane_count {
            let minx = visplanes[i].minx;
            let maxx = visplanes[i].maxx;
            if minx > maxx {
                continue;
            }
            let is_sky = visplanes[i].is_sky;
            let sky_line = visplanes[i].sky_line;
            if is_sky {
                sky_planes += 1;
            }
            rendered += 1;
            let is_ceil = visplanes[i].is_ceil;
            let height_f = visplanes[i].height;
            let light_level = visplanes[i].light_level;
            let pic = visplanes[i].pic;
            let plane_vx = vx + visplanes[i].xoffs;
            let plane_neg_vy = -vy + visplanes[i].yoffs;
            let sec_idx = visplanes[i].sector_idx;
            let flat_entry: Option<([u8; 8], &[u8; 4096])> = if is_sky {
                None
            } else {
                let raw_key = u64::from_le_bytes(pic);
                let slot = (((raw_key.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 58) as usize)
                    & (FLAT_RESOLVE_CACHE_SIZE - 1);
                let cached = flat_resolve_cache[slot];
                if cached.0 && cached.1 == raw_key && cached.2 == level_time {
                    cached.3
                } else {
                    let resolved = atlas
                        .get_flat_animated(&pic, level_time)
                        .or_else(|| {
                            let svis = rmap.sectors.get(sec_idx)?;
                            let base = if is_ceil {
                                svis.ceil_flat.as_ref()
                            } else {
                                svis.floor_flat.as_ref()
                            }?;
                            Some((normalize_name(&pic), base))
                        });
                    flat_resolve_cache[slot] = (true, raw_key, level_time, resolved);
                    resolved
                }
            };
            let flat_mask = flat_entry
                .and_then(|(key, _)| brightmaps.and_then(|bm| bm.flat_mask(&key)));
            let bright = make_bright_lookup(
                tables,
                view_colormap,
                fixed_colormap,
                TRACK_INDICES,
                flat_mask,
            );
            let flat = flat_entry.map(|(_, f)| f);
            let plane_dz = if is_ceil {
                height_f - vz
            } else {
                vz - height_f
            };
            if !is_sky && plane_dz <= 0.01 {
                continue;
            }
            let flat_mips_ref = if aniso_flats {
                if let Some((key, base)) = flat_entry {
                    let cache = &mut *self.flat_mips;
                    if !cache.contains_key(&key) {
                        cache.insert(key, FlatMips::build(base, &tables.pal_u32));
                    }
                    cache.get(&key)
                } else {
                    None
                }
            } else {
                None
            };

            ps.prepare_rows(render_width, view_h);
            let mut y_lo = view_h as i32;
            let mut y_hi = 0i32;
            {
                let pl = &visplanes[i];
                let start_x = minx.max(0);
                let end_x = maxx.min(render_width as i32 - 1);
                if start_x <= end_x {
                    for x in start_x..=end_x {
                        let xu = x as usize;
                        let top = pl.top[xu + 1];
                        let bot = pl.bottom[xu + 1];
                        if top == u16::MAX || top > bot {
                            continue;
                        }
                        let mut y0 = top as i32;
                        let mut y1 = (bot as i32) + 1;
                        if y1 <= 0 || y0 >= view_h as i32 {
                            continue;
                        }
                        y0 = y0.max(0);
                        y1 = y1.min(view_h as i32);
                        if y0 >= y1 {
                            continue;
                        }
                        ps.link_plane_start(x, y0 as usize);
                        ps.link_plane_end(x, y1 as usize);
                        y_lo = y_lo.min(y0);
                        y_hi = y_hi.max(y1);
                    }
                }
            }
            if y_lo >= y_hi {
                continue;
            }
            let max_col = render_width.saturating_sub(1) as i32;
            let scan_min = minx.clamp(0, max_col) as usize;
            let scan_max = maxx.clamp(0, max_col) as usize;
            let word_start = scan_min >> 6;
            let word_end = scan_max >> 6;

            if is_sky {
                let transfer = sky_line.and_then(|line_idx| {
                    let line = level.lines.get(line_idx)?;
                    let side_idx = line.sidenum[0];
                    if side_idx == NO_INDEX {
                        return None;
                    }
                    let side = level.sides.get(side_idx as usize)?;
                    let tex = atlas.get_texture_animated(&side.top_tex, level.level_time);
                    let raw_offset = fixed_to_f64(side.texture_offset);
                    let raw_row = fixed_to_f64(side.row_offset);
                    let offset = frame.side_texture_offset(side_idx as usize, raw_offset);
                    let row = frame.side_row_offset(side_idx as usize, raw_row);
                    Some((tex, offset, row, line.special != 272))
                });
                let (sky_tex, sky_angle, sky_mid, transfer_flip) = match transfer {
                    Some((tex, offset, row, flip)) => (
                        tex,
                        angle_rad + sky_texture_offset_rad(offset),
                        row - 28.0,
                        Some(flip),
                    ),
                    None => (default_sky_tex, angle_rad, 100.0, None),
                };
                let sky = sky_tex.filter(|t| t.width > 0 && t.height > 0);
                let (sky_mid, sky_scaley) = match sky {
                    Some(t) => stretch_short_sky(t.height as f64, sky_mid, 1.0, stretch_sky),
                    None => (sky_mid, 1.0),
                };
                let sky_vscale = sky_vscale * sky_scaley;
                if let Some(t) = sky {
                    ps.prepare_sky_cols(
                        render_width,
                        half_w,
                        focal_x,
                        sky_column_step,
                        sky_angle,
                        t.width,
                        transfer_flip,
                        sky_projection,
                    );
                }
                let sky_fallback_idx: usize = if sky_tex.is_some() { 0 } else { 196 };
                let sky_height = sky.map(|t| t.height).unwrap_or(0);
                let sky_height_mask = sky_height.wrapping_sub(1);
                let sky_height_pow2 = sky_height.is_power_of_two();
                let sky_columns = sky.map(|t| t.columns.as_slice()).unwrap_or(&[]);
                let cylindrical = sky_projection == SkyProjection::Cylindrical;
                let sky_color_row: &[u32; 256] =
                    fixed_sky_row.unwrap_or(&tables.pal_u32);
                let sky_index_row: &[u8; 256] =
                    fixed_sky_index_row.unwrap_or(&IDENTITY_INDEX_ROW);
                for y in y_lo..y_hi {
                    apply_plane_row_events(&mut ps, y as usize);
                    let v = sky_texture_row(y as usize, centery, sky_vscale, sky_mid);
                    let sky_delta = (((y as f64) + 0.5) - centery) * sky_vscale;
                    let sky_y = if sky.is_some() {
                        wrap_texture_v(v, sky_height)
                    } else {
                        0
                    };
                    let y_dst = view_y + y as usize;
                    let row_valid = y_dst < fb_height;
                    let row_base = if row_valid { y_dst * fb_width } else { 0 };
                    let active_bits = &ps.active_bits;
                    let sky_col = &ps.sky_col;
                    let sky_vfactor = &ps.sky_vfactor;
                    for_each_active_run(active_bits, word_start, word_end, render_width, |xs, xe| {
                        sky_px += plane_stats_pixels(xs, xe, detail_shift, full2_cols);
                        if !row_valid {
                            return;
                        }
                        let row = &mut pixels[row_base..row_base + fb_width];
                        let row_idx = &mut pixel_indices[row_base..row_base + fb_width];
                        if let Some(columns) = sky.map(|_| sky_columns) {
                            if detail_shift == 0 {
                                let end_clip = (xe + 1).min(fb_width.saturating_sub(view_x));
                                if xs >= end_clip {
                                    return;
                                }
                                let start_native = view_x + xs;
                                let end_native = view_x + end_clip;
                                let len = end_native - start_native;
                                let dst = &mut row[start_native..end_native];
                                if TRACK_INDICES {
                                    let dst_idx = &mut row_idx[start_native..end_native];
                                    draw_sky_window::<true>(
                                        xs,
                                        len,
                                        cylindrical,
                                        sky_height_pow2,
                                        sky_delta,
                                        sky_mid,
                                        sky_y,
                                        sky_vfactor,
                                        sky_col,
                                        columns,
                                        sky_height,
                                        sky_height_mask,
                                        dst,
                                        dst_idx,
                                        sky_color_row,
                                        sky_index_row,
                                    );
                                } else {
                                    draw_sky_window::<false>(
                                        xs,
                                        len,
                                        cylindrical,
                                        sky_height_pow2,
                                        sky_delta,
                                        sky_mid,
                                        sky_y,
                                        sky_vfactor,
                                        sky_col,
                                        columns,
                                        sky_height,
                                        sky_height_mask,
                                        dst,
                                        &mut [],
                                        sky_color_row,
                                        sky_index_row,
                                    );
                                }
                            } else {
                                for x in xs..=xe {
                                    let dst_x = view_x + (x << detail_shift);
                                    if dst_x >= fb_width {
                                        break;
                                    }
                                    let sky_y = if cylindrical {
                                        wrap_texture_v(
                                            sky_row_at_delta(
                                                sky_delta,
                                                sky_mid,
                                                sky_vfactor[x],
                                            ),
                                            sky_height,
                                        )
                                    } else {
                                        sky_y
                                    };
                                    let src = columns[sky_col[x] * sky_height + sky_y];
                                    let px = sky_color_row[src as usize];
                                    row[dst_x] = px;
                                    if TRACK_INDICES {
                                        row_idx[dst_x] = sky_index_row[src as usize];
                                    }
                                    if dst_x + 1 < fb_width {
                                        row[dst_x + 1] = px;
                                        if TRACK_INDICES {
                                            row_idx[dst_x + 1] = sky_index_row[src as usize];
                                        }
                                    }
                                }
                            }
                        } else {
                            let src = sky_fallback_idx;
                            let px = sky_color_row[src];
                            let start_native = view_x + (xs << detail_shift);
                            let end_native = view_x + ((xe + 1) << detail_shift);
                            let s = start_native.min(fb_width);
                            let e = end_native.min(fb_width);
                            if s < e {
                                row[s..e].fill(px);
                                if TRACK_INDICES {
                                    row_idx[s..e].fill(sky_index_row[src]);
                                }
                            }
                        }
                    });
                }
            } else {
                if !dirs_ready {
                    ps.prepare_directions(render_width, half_w, focal_x, cos_a, sin_a);
                    dirs_ready = true;
                }
                let max_dir = if aniso_flats {
                    ps.dir_x[scan_min..=scan_max]
                        .iter()
                        .zip(&ps.dir_y[scan_min..=scan_max])
                        .map(|(&dx, &dy)| (dx * dx + dy * dy).sqrt())
                        .fold(1.0_f64, f64::max)
                } else {
                    1.0
                };
                let zlight = PreparedZLight::new(tables.mode, fixed_colormap, extralight, light_level);
                let plane_scale = plane_dz * focal_y;
                for y in y_lo..y_hi {
                    apply_plane_row_events(&mut ps, y as usize);
                    let dy = if is_ceil {
                        half_h - ((y as f64) + 0.5)
                    } else {
                        ((y as f64) + 0.5) - half_h
                    };
                    if dy <= 0.0 {
                        continue;
                    }
                    let dist = plane_scale / dy;
                    let filter =
                        aniso_flats.then(|| flat_filter_for_row(dist, focal_x, dy, is_ceil, max_dir));
                    let shade = zlight.shade(dist);
                    let row_ref = tables.row_for_colormap(view_colormap, shade);
                    let index_row: &[u8; 256] = if TRACK_INDICES {
                        tables.index_row_for_colormap(view_colormap, shade)
                    } else {
                        &ZERO_INDEX_ROW
                    };
                    let y_dst = view_y + y as usize;
                    let row_valid = y_dst < fb_height;
                    let row_base = if row_valid { y_dst * fb_width } else { 0 };
                    let active_bits = &ps.active_bits;
                    let dir_x = &ps.dir_x;
                    let dir_y = &ps.dir_y;
                    for_each_active_run(active_bits, word_start, word_end, render_width, |xs, xe| {
                        flat_px += plane_stats_pixels(xs, xe, detail_shift, full2_cols);
                        if !row_valid {
                            return;
                        }
                        let row = &mut pixels[row_base..row_base + fb_width];
                        let row_idx = &mut pixel_indices[row_base..row_base + fb_width];
                        if let (Some(mips), Some(filter)) = (flat_mips_ref, filter.as_ref()) {
                            let level = filter.level;
                            let coord_shift = level as u32;
                            let row_shift = 6 - level as u32;
                            let mask = (64u32 >> level) - 1;
                            let tex: &[u8; 4096] = &mips.levels[level];
                            if detail_shift == 0 {
                                let end_clip = (xe + 1).min(fb_width.saturating_sub(view_x));
                                if xs >= end_clip {
                                    return;
                                }
                                let start_native = view_x + xs;
                                let end_native = view_x + end_clip;
                                let dst = &mut row[start_native..end_native];
                                let dst_idx = &mut row_idx[start_native..end_native];
                                let dx_run = &dir_x[xs..end_clip];
                                let dy_run = &dir_y[xs..end_clip];
                                let vx_run = plane_vx;
                                let neg_vy = plane_neg_vy;
                                let row_run = row_ref;
                                let mut dst_chunks = dst.chunks_exact_mut(4);
                                let mut dst_idx_chunks = dst_idx.chunks_exact_mut(4);
                                let mut dx_chunks = dx_run.chunks_exact(4);
                                let mut dy_chunks = dy_run.chunks_exact(4);
                                for (((dst4, idx4), dx4), dy4) in (&mut dst_chunks)
                                    .zip(&mut dst_idx_chunks)
                                    .zip(&mut dx_chunks)
                                    .zip(&mut dy_chunks)
                                {
                                    let p0 = sample_flat_pixel_filtered(
                                        tex, coord_shift, row_shift, mask, row_run, bright,
                                        vx_run, neg_vy, dx4[0], dy4[0], filter,
                                    );
                                    let p1 = sample_flat_pixel_filtered(
                                        tex, coord_shift, row_shift, mask, row_run, bright,
                                        vx_run, neg_vy, dx4[1], dy4[1], filter,
                                    );
                                    let p2 = sample_flat_pixel_filtered(
                                        tex, coord_shift, row_shift, mask, row_run, bright,
                                        vx_run, neg_vy, dx4[2], dy4[2], filter,
                                    );
                                    let p3 = sample_flat_pixel_filtered(
                                        tex, coord_shift, row_shift, mask, row_run, bright,
                                        vx_run, neg_vy, dx4[3], dy4[3], filter,
                                    );
                                    dst4[0] = p0;
                                    dst4[1] = p1;
                                    dst4[2] = p2;
                                    dst4[3] = p3;
                                    if TRACK_INDICES {
                                        idx4[0] = tables.palette_index_fast(p0);
                                        idx4[1] = tables.palette_index_fast(p1);
                                        idx4[2] = tables.palette_index_fast(p2);
                                        idx4[3] = tables.palette_index_fast(p3);
                                    }
                                }
                                let dst_tail = dst_chunks.into_remainder();
                                let idx_tail = dst_idx_chunks.into_remainder();
                                let dx_tail = dx_chunks.remainder();
                                let dy_tail = dy_chunks.remainder();
                                for (((dst_px, dst_idx_px), &dx), &dy) in dst_tail
                                    .iter_mut()
                                    .zip(idx_tail)
                                    .zip(dx_tail)
                                    .zip(dy_tail)
                                {
                                    let px = sample_flat_pixel_filtered(
                                        tex, coord_shift, row_shift, mask, row_run, bright,
                                        vx_run, neg_vy, dx, dy, filter,
                                    );
                                    *dst_px = px;
                                    if TRACK_INDICES {
                                        *dst_idx_px = tables.palette_index_fast(px);
                                    }
                                }
                            } else {
                                for x in xs..=xe {
                                    let dst_x = view_x + (x << detail_shift);
                                    if dst_x >= fb_width {
                                        break;
                                    }
                                    let px = sample_flat_pixel_filtered(
                                        tex, coord_shift, row_shift, mask, row_ref, bright,
                                        plane_vx, plane_neg_vy, dir_x[x], dir_y[x], filter,
                                    );
                                    let out_idx = if TRACK_INDICES {
                                        tables.palette_index_fast(px)
                                    } else {
                                        0
                                    };
                                    row[dst_x] = px;
                                    if TRACK_INDICES {
                                        row_idx[dst_x] = out_idx;
                                    }
                                    if dst_x + 1 < fb_width {
                                        row[dst_x + 1] = px;
                                        if TRACK_INDICES {
                                            row_idx[dst_x + 1] = out_idx;
                                        }
                                    }
                                }
                            }
                        } else if let Some(f) = flat {
                            if detail_shift == 0 {
                                let end_clip = (xe + 1).min(fb_width.saturating_sub(view_x));
                                if xs >= end_clip {
                                    return;
                                }
                                let start_native = view_x + xs;
                                let end_native = view_x + end_clip;
                                let dst = &mut row[start_native..end_native];
                                let dst_idx = &mut row_idx[start_native..end_native];
                                let dx_run = &dir_x[xs..end_clip];
                                let dy_run = &dir_y[xs..end_clip];
                                let no_bright = DUMMY_BRIGHT;
                                match (bright, TRACK_INDICES) {
                                    (None, false) => render_flat_row::<false, false>(
                                        f,
                                        row_ref,
                                        index_row,
                                        &no_bright,
                                        plane_vx,
                                        plane_neg_vy,
                                        dist,
                                        dst,
                                        dst_idx,
                                        dx_run,
                                        dy_run,
                                    ),
                                    (Some(b), false) => render_flat_row::<true, false>(
                                        f,
                                        row_ref,
                                        index_row,
                                        &b,
                                        plane_vx,
                                        plane_neg_vy,
                                        dist,
                                        dst,
                                        dst_idx,
                                        dx_run,
                                        dy_run,
                                    ),
                                    (None, true) => render_flat_row::<false, true>(
                                        f,
                                        row_ref,
                                        index_row,
                                        &no_bright,
                                        plane_vx,
                                        plane_neg_vy,
                                        dist,
                                        dst,
                                        dst_idx,
                                        dx_run,
                                        dy_run,
                                    ),
                                    (Some(b), true) => render_flat_row::<true, true>(
                                        f,
                                        row_ref,
                                        index_row,
                                        &b,
                                        plane_vx,
                                        plane_neg_vy,
                                        dist,
                                        dst,
                                        dst_idx,
                                        dx_run,
                                        dy_run,
                                    ),
                                }
                            } else {
                                for x in xs..=xe {
                                    let dst_x = view_x + (x << detail_shift);
                                    if dst_x >= fb_width {
                                        break;
                                    }
                                    let wx = floor_to_i64(plane_vx + dir_x[x] * dist);
                                    let wy = floor_to_i64(plane_neg_vy - dir_y[x] * dist);
                                    let tx = (wx & 63) as usize;
                                    let ty = (wy & 63) as usize;
                                    let color = f[(ty << 6) | tx];
                                    let (px, out_idx) = shade_pixel_index(
                                        color as usize,
                                        color as usize,
                                        row_ref,
                                        index_row,
                                        bright,
                                    );
                                    row[dst_x] = px;
                                    if TRACK_INDICES {
                                        row_idx[dst_x] = out_idx;
                                    }
                                    if dst_x + 1 < fb_width {
                                        row[dst_x + 1] = px;
                                        if TRACK_INDICES {
                                            row_idx[dst_x + 1] = out_idx;
                                        }
                                    }
                                }
                            }
                        } else {
                            let color = if is_ceil { 96 } else { 104 };
                            let px = row_ref[color];
                            let out_idx = index_row[color];
                            if detail_shift == 0 {
                                let end_clip = (xe + 1).min(fb_width.saturating_sub(view_x));
                                if xs < end_clip {
                                    let s = view_x + xs;
                                    let e = view_x + end_clip;
                                    row[s..e].fill(px);
                                    if TRACK_INDICES {
                                        row_idx[s..e].fill(out_idx);
                                    }
                                }
                            } else {
                                let start_native = view_x + (xs << detail_shift);
                                let end_native = view_x + ((xe + 1) << detail_shift);
                                let s = start_native.min(fb_width);
                                let e = end_native.min(fb_width);
                                if s < e {
                                    row[s..e].fill(px);
                                    if TRACK_INDICES {
                                        row_idx[s..e].fill(out_idx);
                                    }
                                }
                            }
                        }
                    });
                }
            }
        }
        *self.plane_scratch = ps;
        if let Some(s) = self.stats.as_deref_mut() {
            s.visplanes_rendered += rendered;
            s.visplanes_sky += sky_planes;
            s.flat_pixels += flat_px;
            s.sky_pixels += sky_px;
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
        let (floorplane, ceilingplane) = if let Some(cached) =
            self.sector_plane_cache.get(front_sec_idx)
        {
            cached
        } else {
            let planes = if self.is_boom {
                let (fake, floorlight, ceillight) = self.fake_flat(front_sec_idx, false);
                let floor_sky_control = fake.heightsec.is_some_and(|hs| {
                    self.level
                        .sectors
                        .get(hs)
                        .is_some_and(|s| doom_sim::level::is_sky_flat(&s.ceiling_pic))
                });
                let ceil_sky_control = fake.heightsec.is_some_and(|hs| {
                    self.level
                        .sectors
                        .get(hs)
                        .is_some_and(|s| doom_sim::level::is_sky_flat(&s.floor_pic))
                });
                let floor_is_sky = doom_sim::level::is_sky_flat(&fake.floor_pic);
                let ceil_is_sky = doom_sim::level::is_sky_flat(&fake.ceiling_pic);
                let floorplane = if fake.floor_height < self.vz || floor_sky_control {
                    Some(self.find_plane(
                        fake.floor_height,
                        fake.floor_pic,
                        floor_is_sky,
                        fake.sky_line,
                        false,
                        floorlight,
                        fake.floor_xoffs,
                        fake.floor_yoffs,
                        front_sec_idx,
                    ))
                } else {
                    None
                };
                let ceilingplane =
                    if fake.ceiling_height > self.vz || ceil_is_sky || ceil_sky_control {
                        Some(self.find_plane(
                            fake.ceiling_height,
                            fake.ceiling_pic,
                            ceil_is_sky,
                            fake.sky_line,
                            true,
                            ceillight,
                            fake.ceiling_xoffs,
                            fake.ceiling_yoffs,
                            front_sec_idx,
                        ))
                    } else {
                        None
                    };
                (floorplane, ceilingplane)
            } else {
                let front_sec = &self.level.sectors[front_sec_idx];
                let front_floor_f = self.frame.sector_floor(front_sec_idx);
                let front_ceil_f = self.frame.sector_ceiling(front_sec_idx);
                let floor_pic = front_sec.floor_pic;
                let ceil_pic = front_sec.ceiling_pic;
                let ceil_is_sky = doom_sim::level::is_sky_flat(&ceil_pic);
                let floor_xoffs = fixed_to_f64(front_sec.floor_xoffs);
                let floor_yoffs = fixed_to_f64(front_sec.floor_yoffs);
                let ceil_xoffs = fixed_to_f64(front_sec.ceiling_xoffs);
                let ceil_yoffs = fixed_to_f64(front_sec.ceiling_yoffs);
                let light_level = front_sec.light_level;

                let floorplane = if front_floor_f < self.vz {
                    let floor_is_sky = doom_sim::level::is_sky_flat(&floor_pic);
                    Some(self.find_plane(
                        front_floor_f,
                        floor_pic,
                        floor_is_sky,
                        None,
                        false,
                        light_level,
                        floor_xoffs,
                        floor_yoffs,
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
                        None,
                        true,
                        light_level,
                        ceil_xoffs,
                        ceil_yoffs,
                        front_sec_idx,
                    ))
                } else {
                    None
                };
                (floorplane, ceilingplane)
            };
            self.sector_plane_cache
                .put(front_sec_idx, planes.0, planes.1);
            planes
        };
        for i in first..first.saturating_add(count).min(self.rmap.segs.len()) {
            self.render_seg(i, floorplane, ceilingplane);
            if self.solid_cols >= self.render_width {
                return;
            }
        }
    }

    #[inline]
    fn render_seg(
        &mut self,
        seg_idx: usize,
        floorplane: Option<usize>,
        ceilingplane: Option<usize>,
    ) {
        if let Some(s) = self.stats.as_deref_mut() {
            s.render_seg_calls += 1;
        }
        let seg = &self.rmap.segs[seg_idx];
        let is_boom = self.is_boom;

        // Transform endpoints into camera space (tz = forward, tx = right)
        let dx1 = seg.x1 - self.vx;
        let dy1 = seg.y1 - self.vy;
        let dx2 = seg.x2 - self.vx;
        let dy2 = seg.y2 - self.vy;

        let mut tz1 = dx1 * self.cos_a + dy1 * self.sin_a;
        let mut tz2 = dx2 * self.cos_a + dy2 * self.sin_a;
        // Reject fully-behind segments before paying for the lateral transform.
        if tz1 < 0.05 && tz2 < 0.05 {
            return;
        }
        let mut tx1 = dx1 * self.sin_a - dy1 * self.cos_a;
        let mut tx2 = dx2 * self.sin_a - dy2 * self.cos_a;
        // Defer texture-coordinate clipping until the segment is actually
        // visible. Store the exact clip factors so replaying the same f64
        // updates in order yields bit-identical `u1`/`u2`.
        let mut u_clips: [(bool, f64); 3] = [(false, 0.0); 3];
        let mut u_clip_len = 0usize;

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
                u_clips[u_clip_len] = (true, t);
                u_clip_len += 1;
            } else if d2 < 0.0 {
                let t = d2 / (d2 - d1);
                tx2 += t * (tx1 - tx2);
                tz2 += t * (tz1 - tz2);
                u_clips[u_clip_len] = (false, t);
                u_clip_len += 1;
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
                u_clips[u_clip_len] = (true, t);
                u_clip_len += 1;
            } else if d2 < 0.0 {
                let t = d2 / (d2 - d1);
                tx2 += t * (tx1 - tx2);
                tz2 += t * (tz1 - tz2);
                u_clips[u_clip_len] = (false, t);
                u_clip_len += 1;
            }
        }
        // Near plane: tz >= NEAR
        if tz1 < NEAR && tz2 < NEAR {
            return;
        }
        if tz1 < NEAR {
            let t = (NEAR - tz1) / (tz2 - tz1);
            tx1 += t * (tx2 - tx1);
            u_clips[u_clip_len] = (true, t);
            u_clip_len += 1;
            tz1 = NEAR;
        } else if tz2 < NEAR {
            let t = (NEAR - tz2) / (tz1 - tz2);
            tx2 += t * (tx1 - tx2);
            u_clips[u_clip_len] = (false, t);
            u_clip_len += 1;
            tz2 = NEAR;
        }

        let half_w = (self.render_width as f64) * 0.5;
        let half_h = (self.view.height as f64) * 0.5;
        let focal_x = self.focal_x_render;
        let focal_y = self.focal_y;

        // Backface cull: in Doom, front-facing segs run left-to-right (sx1 < sx2).
        // Both tz are above NEAR here, so `sx1 >= sx2` is equivalent to
        // `tx1 * tz2 >= tx2 * tz1`. Reject clear backfaces before the two
        // perspective divisions; near-ties still use the exact path below.
        let lhs = tx1 * tz2;
        let rhs = tx2 * tz1;
        let margin = lhs.abs().max(rhs.abs()).max(1.0) * 1e-9;
        if lhs - rhs > margin {
            return;
        }
        let sx1 = half_w + (tx1 * focal_x) / tz1;
        let sx2 = half_w + (tx2 * focal_x) / tz2;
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

        // If every column in this segment's screen span is already fully
        // occluded by previously drawn geometry, the column loop below would
        // skip them all. Reject before resolving sector/texture state and
        // resizing the drawseg column arrays.
        {
            let lo = ix1 as usize;
            let hi = ix2 as usize;
            let first_word = lo >> 6;
            let last_word = hi >> 6;
            let mut any_open = false;
            for wi in first_word..=last_word {
                let base = wi << 6;
                let word_lo = lo.max(base);
                let word_hi = (hi + 1).min(base + 64);
                let mut word = self.open_cols[wi];
                let shift_lo = word_lo - base;
                if shift_lo != 0 {
                    word &= !0u64 << shift_lo;
                }
                let shift_hi = word_hi - base;
                if shift_hi < 64 {
                    word &= (1u64 << shift_hi) - 1;
                }
                if word != 0 {
                    any_open = true;
                    break;
                }
            }
            if !any_open {
                return;
            }
        }

        // Boom `tick_scroll` mutates sidedef offsets directly; vanilla keeps
        // its render-time special-48 scroll approximation unchanged. Resolve
        // scroll and row offset only for visible segments.
        let (scroll, row_offset) = if is_boom {
            let (cur_tex, cur_row) = if let Some(s) = self.frame.sides.get(seg.side_idx) {
                (s.texture_offset, s.row_offset)
            } else {
                match self.level.sides.get(seg.side_idx) {
                    Some(s) => (fixed_to_f64(s.texture_offset), fixed_to_f64(s.row_offset)),
                    None => (seg.initial_texture_offset, seg.row_offset),
                }
            };
            (cur_tex - seg.initial_texture_offset, cur_row)
        } else {
            let scroll = if seg.scrolls {
                self.frame.render_level_time
            } else {
                0.0
            };
            (scroll, seg.row_offset)
        };
        let mut u1 = seg.u_start + scroll;
        let mut u2 = seg.u_end + scroll;
        for &(is_u1, t) in &u_clips[..u_clip_len] {
            if is_u1 {
                u1 += t * (u2 - u1);
            } else {
                u2 += t * (u1 - u2);
            }
        }

        let span = (sx2 - sx1).max(1e-6);
        let inv_z1 = 1.0 / tz1;
        let inv_z2 = 1.0 / tz2;
        let uz1 = u1 * inv_z1;
        let uz2 = u2 * inv_z2;
        let inv_z_span = inv_z2 - inv_z1;
        let u_span = uz2 - uz1;

        // Only visible segs need sector/fake-flat state; deferring these pure
        // reads until after frustum/backface/span rejection avoids paying for
        // the ~2/3 of segments that are clipped away.
        let front = if is_boom {
            self.fake_flat(seg.front_sector, false).0
        } else {
            self.plain_sector(seg.front_sector)
        };
        let front_floor = front.floor_height;
        let front_ceil = front.ceiling_height;
        let front_ceil_is_sky = doom_sim::level::is_sky_flat(&front.ceiling_pic);
        let front_light_level = front.light_level;
        let front_heightsec = if is_boom { front.heightsec } else { None };

        let (top_name, mid_name, bot_name) = if seg.side == 0 {
            let ld = &self.level.lines[seg.linedef];
            (ld.front_top_tex, ld.front_mid_tex, ld.front_bot_tex)
        } else if is_boom {
            let ld = &self.level.lines[seg.linedef];
            (ld.back_top_tex, ld.back_mid_tex, ld.back_bot_tex)
        } else {
            (seg.top_tex, seg.mid_tex, seg.bot_tex)
        };
        let back_info = match seg.back_sector {
            Some(bidx) => {
                let b = if is_boom {
                    self.fake_flat(bidx, true).0
                } else {
                    self.plain_sector(bidx)
                };
                Some((
                    b.floor_height,
                    b.ceiling_height,
                    doom_sim::level::is_sky_flat(&b.ceiling_pic),
                    b.floor_pic,
                    b.ceiling_pic,
                    b.light_level,
                    b.floor_xoffs,
                    b.floor_yoffs,
                    b.ceiling_xoffs,
                    b.ceiling_yoffs,
                    b.floorlightsec,
                    b.ceilinglightsec,
                ))
            }
            None => None,
        };

        let lt = self.level.level_time;
        let atlas = self.atlas;
        let brightmaps = self.brightmaps;
        let tex_cache = &mut self.tex_cache;
        let (mid_tex, mid_bmask) =
            resolve_wall_tex(tex_cache, atlas, brightmaps, &mid_name, lt);
        // Upper/lower textures only influence geometry when their tier can
        // exist; skip their cache lookups otherwise (and for one-sided segs).
        let (top_tex, top_bmask) = match back_info {
            Some((_, back_ceil, ..)) if back_ceil < front_ceil => {
                resolve_wall_tex(tex_cache, atlas, brightmaps, &top_name, lt)
            }
            _ => (None, None),
        };
        let (bot_tex, bot_bmask) = match back_info {
            Some((back_floor, ..)) if back_floor > front_floor => {
                resolve_wall_tex(tex_cache, atlas, brightmaps, &bot_name, lt)
            }
            _ => (None, None),
        };
        let tier_texs = [mid_tex, top_tex, bot_tex];
        // Direct per-column writes benchmark faster than the 4-column batch
        // scratch path on large scenes (no scratch/mask round trip).
        let use_wall_batch = WALL_BATCH_PATH;
        let mut wall_batch = WallBatch::new();

        // Boom `R_AddLine` (`boom202/R_BSP.C:458-483`): reject otherwise
        // invisible two-sided trigger/event lines before R_StoreWallRange so
        // they neither clip nor set `ML_MAPPED` on the automap.
        if is_boom {
            if let Some((
                back_floor,
                back_ceil,
                _,
                back_fpic,
                back_cpic,
                back_light,
                back_fx,
                back_fy,
                back_cx,
                back_cy,
                back_fls,
                back_cls,
            )) = back_info
            {
                if back_ceil == front_ceil
                    && back_floor == front_floor
                    && back_cpic == front.ceiling_pic
                    && back_fpic == front.floor_pic
                    && back_light == front_light_level
                    && mid_tex.is_none()
                    && back_fx == front.floor_xoffs
                    && back_fy == front.floor_yoffs
                    && back_cx == front.ceiling_xoffs
                    && back_cy == front.ceiling_yoffs
                    && back_fls == front.floorlightsec
                    && back_cls == front.ceilinglightsec
                {
                    return;
                }
            }
        }

        // Vanilla `R_StoreWallRange` (`r_segs.c:529-534`):
        // hack to allow height changes in outdoor areas
        let effective_front_ceil = match back_info {
            Some((_, back_ceil, back_sky, _, _, _, _, _, _, _, _, _))
                if front_ceil_is_sky && back_sky =>
            {
                back_ceil
            }
            _ => front_ceil,
        };

        // Boom `R_DoorClosed` (`boom202/R_BSP.C:241-258`) plus the closed-door
        // span clipping from `R_AddLine` (`boom202/R_BSP.C:447-463`).
        let boom_door_closed = is_boom && back_info.is_some_and(
            |(
                back_floor,
                back_ceil,
                back_sky,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
            )| {
                back_ceil <= back_floor
                    && (back_ceil >= front_ceil || top_tex.is_some())
                    && (back_floor <= front_floor || bot_tex.is_some())
                    && (!back_sky || !front_ceil_is_sky)
            },
        );
        let back_closed_two_sided = match back_info {
            Some((back_floor, back_ceil, _, _, _, _, _, _, _, _, _, _)) => {
                back_ceil <= front_floor || back_floor >= front_ceil
            }
            None => true,
        };
        let closed_or_door = back_closed_two_sided || boom_door_closed;

        // Exact Boom `R_StoreWallRange` mark rules (`boom202/R_SEGS.C:597-632`)
        // with Vanilla's existing predicate preserved for cl2-4.
        let (markfloor, markceiling) = match back_info {
            None => (floorplane.is_some(), ceilingplane.is_some()),
            Some((
                back_floor,
                back_ceil,
                _back_sky,
                back_fpic,
                back_cpic,
                back_light,
                back_fx,
                back_fy,
                back_cx,
                back_cy,
                back_fls,
                back_cls,
            )) => {
                if !is_boom {
                    if back_closed_two_sided {
                        (floorplane.is_some(), ceilingplane.is_some())
                    } else {
                        let mf = floorplane.is_some()
                            && (back_floor != front_floor
                                || back_fpic != front.floor_pic
                                || back_light != front_light_level
                                || back_fx != front.floor_xoffs
                                || back_fy != front.floor_yoffs);
                        let mc = ceilingplane.is_some()
                            && (back_ceil != effective_front_ceil
                                || back_cpic != front.ceiling_pic
                                || back_light != front_light_level
                                || back_cx != front.ceiling_xoffs
                                || back_cy != front.ceiling_yoffs);
                        (mf, mc)
                    }
                } else {
                    let mut mf = floorplane.is_some()
                        && (back_floor != front_floor
                            || back_fpic != front.floor_pic
                            || back_light != front_light_level
                            || back_fx != front.floor_xoffs
                            || back_fy != front.floor_yoffs
                            || front_heightsec.is_some()
                            || back_fls != front.floorlightsec);
                    let mut mc = ceilingplane.is_some()
                        && (back_ceil != effective_front_ceil
                            || back_cpic != front.ceiling_pic
                            || back_light != front_light_level
                            || back_cx != front.ceiling_xoffs
                            || back_cy != front.ceiling_yoffs
                            || (front_heightsec.is_some() && !front_ceil_is_sky)
                            || back_cls != front.ceilinglightsec);
                    // Boom `R_StoreWallRange` (`boom202/R_SEGS.C:604-606`)
                    // forces both plane marks only for directly closed
                    // two-sided sectors, not for the `R_DoorClosed` silhouette
                    // optimization below.
                    if back_closed_two_sided {
                        mf = floorplane.is_some();
                        mc = ceilingplane.is_some();
                    }
                    if front_heightsec.is_none() {
                        if front_floor >= self.vz {
                            mf = false;
                        }
                        if front_ceil <= self.vz && !front_ceil_is_sky {
                            mc = false;
                        }
                    }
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

        // Vanilla `drawseg_t` silhouette setup (`r_segs.c:476-524`) with Boom's
        // closed-door/doorclosed clipping (`boom202/R_SEGS.C:573-587`).
        let ds_len = (ix2 - ix1 + 1) as usize;
        let (is_solid, mut sil_top, mut sil_bottom, mut tsil_height, mut bsil_height) =
            match back_info {
            None => (true, true, true, f64::NEG_INFINITY, f64::INFINITY),
            Some((back_floor, back_ceil, _, _, _, _, _, _, _, _, _, _)) => {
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
                if boom_door_closed || back_ceil <= front_floor {
                    sb = true;
                    bh = f64::INFINITY;
                }
                if boom_door_closed || back_floor >= front_ceil {
                    st = true;
                    th = f64::NEG_INFINITY;
                }
                let solid = if is_boom {
                    closed || boom_door_closed
                } else {
                    closed
                };
                (solid, st, sb, th, bh)
            }
        };
        let has_masked = back_info.is_some() && mid_tex.is_some();
        let col_start = self.drawseg_cols.len();
        let view_h = self.view.height as i32;
        // Single-sided walls clip sprites away over their full span; default
        // directly to the fully clipped column.
        let default_col = if back_info.is_none() {
            DrawSegCol {
                dist: f64::INFINITY,
                top: view_h,
                bot: 0,
            }
        } else {
            DrawSegCol {
                dist: f64::INFINITY,
                top: 0,
                bot: view_h,
            }
        };
        self.drawseg_cols.resize(col_start + ds_len, default_col);
        let masked_start = if has_masked {
            let start = self.drawseg_masked_u.len();
            self.drawseg_masked_u.resize(start + ds_len, MASKED_COL_DRAWN);
            start
        } else {
            0
        };
        // Segment invariants hoisted out of the per-column loop.
        // Exact Vanilla fake contrast (`r_segs.c:304-307`):
        // horizontal (E-W) walls darker (-1), vertical (N-S) walls brighter (+1)
        let contrast = if (seg.y1 - seg.y2).abs() < 0.01 {
            -1
        } else if (seg.x1 - seg.x2).abs() < 0.01 {
            1
        } else {
            0
        };
        let front_light = self.prepare_scalelight(front_light_level, contrast);
        let mid_v_anchor = if (seg.flags & ML_DONTPEGBOTTOM) != 0 {
            front_floor + mid_tex.map(|t| t.height as f64).unwrap_or(128.0)
        } else {
            front_ceil
        } + row_offset;
        let (masked_v_anchor, masked_light) = if has_masked {
            let (back_floor, back_ceil, _, _, _, _, _, _, _, _, _, _) =
                back_info.expect("masked mid-texture requires a back sector");
            // Boom `R_RenderMaskedSegRange` assigns the raw `curline`
            // frontsector/backsector before computing `dc_texturemid`, so the
            // masked mid vertical anchor uses raw (non-fake) sector heights.
            let (anchor_front_floor, anchor_front_ceil, anchor_back_floor, anchor_back_ceil) =
                if is_boom {
                    let b_idx = seg
                        .back_sector
                        .expect("masked mid-texture requires a back sector");
                    let fs = &self.level.sectors[seg.front_sector];
                    let bs = &self.level.sectors[b_idx];
                    (
                        fixed_to_f64(fs.floor_height),
                        fixed_to_f64(fs.ceiling_height),
                        fixed_to_f64(bs.floor_height),
                        fixed_to_f64(bs.ceiling_height),
                    )
                } else {
                    (front_floor, front_ceil, back_floor, back_ceil)
                };
            let base_anchor = if (seg.flags & ML_DONTPEGBOTTOM) != 0 {
                anchor_front_floor.max(anchor_back_floor)
                    + (mid_tex.map(|t| t.height as f64).unwrap_or(128.0))
            } else {
                anchor_front_ceil.min(anchor_back_ceil)
            };
            (base_anchor + row_offset, front_light)
        } else {
            (0.0, front_light)
        };
        let (top_v_anchor, bot_v_anchor, has_upper, has_lower) = match back_info {
            None => (0.0, 0.0, false, false),
            Some((back_floor, back_ceil, back_sky, _, _, _, _, _, _, _, _, _)) => {
                let top_v_anchor = if (seg.flags & ML_DONTPEGTOP) != 0 {
                    effective_front_ceil
                } else {
                    back_ceil + top_tex.map(|t| t.height as f64).unwrap_or(128.0)
                } + row_offset;
                let bot_v_anchor = if (seg.flags & ML_DONTPEGBOTTOM) != 0 {
                    effective_front_ceil
                } else {
                    back_floor
                } + row_offset;
                let has_upper = top_tex.is_some()
                    && back_ceil < front_ceil
                    && !(front_ceil_is_sky && back_sky);
                let has_lower = bot_tex.is_some() && back_floor > front_floor;
                (top_v_anchor, bot_v_anchor, has_upper, has_lower)
            }
        };
        let mut ds_any_drawn = false;
        let mut ds_any_closed = false;
        let mut wall_mid_tiers = 0u64;
        let mut wall_top_tiers = 0u64;
        let mut wall_bot_tiers = 0u64;

        // Segment-invariant vertical projection factors and inner tier
        // projections; `half_h - proj * inv_z` keeps the exact original
        // multiplication order per column.
        let top_proj = (effective_front_ceil - self.vz) * focal_y;
        let bot_proj = (front_floor - self.vz) * focal_y;
        let (btop_proj, bbot_proj) = match back_info {
            Some((back_floor, back_ceil, _, _, _, _, _, _, _, _, _, _)) => (
                (back_ceil - self.vz) * focal_y,
                (back_floor - self.vz) * focal_y,
            ),
            None => (0.0, 0.0),
        };
        debug_assert!(!use_wall_batch, "open-column bitset path assumes direct wall writer");
        let batch_slot = 0u8;
        let loop_lo = ix1 as usize;
        let loop_hi = ix2 as usize + 1;
        let first_word = loop_lo >> 6;
        let last_word = (loop_hi - 1) >> 6;
        for wi in first_word..=last_word {
            let base = wi << 6;
            let word_lo = loop_lo.max(base);
            let word_hi = loop_hi.min(base + 64);
            let word_start = self.open_cols[wi];
            let mut word = word_start;
            let mut closed_mask = 0u64;
            let shift_lo = word_lo - base;
            if shift_lo != 0 {
                word &= !0u64 << shift_lo;
            }
            let shift_hi = word_hi - base;
            if shift_hi < 64 {
                word &= (1u64 << shift_hi) - 1;
            }
            while word != 0 {
            let bit = word.trailing_zeros() as usize;
            word &= word - 1;
            let xu = base + bit;
            let x = xu as i32;
            let xf = (x as f64) + 0.5;
            let ds_col = (x - ix1) as usize;
            let cclip = self.ceiling_clip[xu];
            let fclip = self.floor_clip[xu];
            if cclip >= fclip {
                closed_mask |= 1u64 << bit;
                continue;
            }

            let t = (xf - sx1) / span;
            let inv_z = inv_z1 + t * inv_z_span;
            if inv_z <= 0.0 {
                continue;
            }
            let dist = 1.0 / inv_z;
            self.drawseg_cols[col_start + ds_col].dist = dist;
            ds_any_drawn = true;
            // Texture U, inv_focal and lighting shade are only consumed when
            // this column actually draws a wall tier (or records masked U).
            // Most two-sided columns in open/sky areas draw no tier at all, so
            // defer those divisions/table work until a tier span is non-empty.
            let mut col_u = if has_masked {
                let u = floor_to_i32((uz1 + t * u_span) * dist);
                self.drawseg_masked_u[masked_start + ds_col] = u;
                u
            } else {
                0
            };
            let mut col_inv_focal = 0.0;
            let mut have_inv_focal = false;
            let mut col_shade = ShadeRow::Fixed(0);
            let mut have_shade = false;

            // Unified half-open vertical span for this column's pixel centers.
            let top_y = pixel_index_bounded(half_h - top_proj * inv_z);
            let bot_y = pixel_index_bounded(half_h - bot_proj * inv_z);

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
                        if !have_inv_focal {
                            col_inv_focal = dist / focal_y;
                            if !has_masked {
                                col_u = floor_to_i32((uz1 + t * u_span) * dist);
                            }
                            have_inv_focal = true;
                        }
                        if !have_shade {
                            col_shade = front_light.shade(dist);
                            have_shade = true;
                        }
                        self.draw_wall_tier(
                            use_wall_batch,
                            &mut wall_batch,
                            batch_slot,
                            xu,
                            0,
                            y0,
                            y1,
                            col_u,
                            mid_v_anchor,
                            col_inv_focal,
                            col_shade,
                            mid_tex,
                            mid_bmask,
                        );
                        wall_mid_tiers += 1;
                    }
                    self.ceiling_clip[xu] = fclip;
                    self.solid_cols += 1;
                    closed_mask |= 1u64 << bit;
                }
                Some((_back_floor, _back_ceil, _back_sky, _, _, _, _, _, _, _, _, _)) => {
                    // Same pixel-center rule for the inner tier boundaries,
                    // computed only when the corresponding tier exists.
                    let btop_y = if has_upper {
                        pixel_index_bounded(half_h - btop_proj * inv_z)
                    } else {
                        0
                    };
                    let bbot_y = if has_lower {
                        pixel_index_bounded(half_h - bbot_proj * inv_z)
                    } else {
                        0
                    };

                    // Upper wall (Vanilla `r_segs.c:294`: only if `toptexture` is present)
                    if has_upper {
                        let u_start = top_y.max(cclip);
                        let u_end = btop_y.min(fclip);
                        if u_start < u_end {
                            if !have_inv_focal {
                                col_inv_focal = dist / focal_y;
                                if !has_masked {
                                    col_u = floor_to_i32((uz1 + t * u_span) * dist);
                                }
                                have_inv_focal = true;
                            }
                            if !have_shade {
                                col_shade = front_light.shade(dist);
                                have_shade = true;
                            }
                            self.draw_wall_tier(
                                use_wall_batch,
                                &mut wall_batch,
                                batch_slot,
                                xu,
                                1,
                                u_start,
                                u_end,
                                col_u,
                                top_v_anchor,
                                col_inv_focal,
                                col_shade,
                                top_tex,
                                top_bmask,
                            );
                            wall_top_tiers += 1;
                        }
                    }

                    // Lower wall (Vanilla `r_segs.c:322`: only if `bottomtexture` is present)
                    if has_lower {
                        let l_start = bbot_y.max(cclip);
                        let l_end = bot_y.min(fclip);
                        if l_start < l_end {
                            if !have_inv_focal {
                                col_inv_focal = dist / focal_y;
                                if !has_masked {
                                    col_u = floor_to_i32((uz1 + t * u_span) * dist);
                                }
                                have_inv_focal = true;
                            }
                            if !have_shade {
                                col_shade = front_light.shade(dist);
                                have_shade = true;
                            }
                            self.draw_wall_tier(
                                use_wall_batch,
                                &mut wall_batch,
                                batch_slot,
                                xu,
                                2,
                                l_start,
                                l_end,
                                col_u,
                                bot_v_anchor,
                                col_inv_focal,
                                col_shade,
                                bot_tex,
                                bot_bmask,
                            );
                            wall_bot_tiers += 1;
                        }
                    }

                    // Exact Vanilla column clip window update (`r_segs.c:294-350`):
                    // only advance ceiling_clip / floor_clip when there is a tier or plane boundary.
                    if closed_or_door {
                        self.ceiling_clip[xu] = fclip;
                        self.solid_cols += 1;
                        closed_mask |= 1u64 << bit;
                        let col = &mut self.drawseg_cols[col_start + ds_col];
                        col.top = view_h;
                        col.bot = 0;
                        if has_masked {
                            self.drawseg_masked_u[masked_start + ds_col] = MASKED_COL_DRAWN;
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
                            closed_mask |= 1u64 << bit;
                            let col = &mut self.drawseg_cols[col_start + ds_col];
                            col.top = view_h;
                            col.bot = 0;
                            ds_any_closed = true;
                        } else {
                            self.ceiling_clip[xu] = new_cclip;
                            self.floor_clip[xu] = new_fclip;
                            let col = &mut self.drawseg_cols[col_start + ds_col];
                            col.top = new_cclip;
                            col.bot = new_fclip;
                        }
                    }
                }
            }
            }
            if closed_mask != 0 {
                self.open_cols[wi] = word_start & !closed_mask;
            }
        }
        if use_wall_batch {
            flush_wall_batch(
                &mut *self.fb,
                self.tables,
                self.view,
                self.view_colormap,
                self.vz,
                self.track_palette_indices,
                &mut wall_batch,
                &tier_texs,
                &mut *self.wall_batch,
            );
        }

        // Vanilla `R_StoreWallRange` marks `linedef->flags |= ML_MAPPED` once the
        // segment has a visible (non-occluded) screen range. Track the same fact in
        // render-side presentation state without mutating `doom_sim`.
        if let Some(s) = self.stats.as_deref_mut() {
            if ds_any_drawn {
                s.render_segs_visible += 1;
            }
            s.wall_mid_tiers += wall_mid_tiers;
            s.wall_top_tiers += wall_top_tiers;
            s.wall_bot_tiers += wall_bot_tiers;
        }
        if ds_any_drawn {
            if let Some(seen) = self.mapped_lines.get_mut(seg.linedef) {
                *seen = true;
            }
        }

        if ds_any_closed {
            if let Some((back_floor, back_ceil, ..)) = back_info {
                if !sil_bottom {
                    sil_bottom = true;
                    bsil_height = back_floor;
                }
                if !sil_top {
                    sil_top = true;
                    tsil_height = back_ceil;
                }
            }
        }
        if has_masked {
            if !sil_top {
                sil_top = true;
                tsil_height = f64::NEG_INFINITY;
            }
            if !sil_bottom {
                sil_bottom = true;
                bsil_height = f64::INFINITY;
            }
        }
        if ds_any_drawn && (is_solid || sil_top || sil_bottom || has_masked || ds_any_closed) {
            self.drawsegs.push(DrawSeg {
                x1: ix1,
                x2: ix2,
                col_start,
                sil_top,
                sil_bottom,
                tsil_height,
                bsil_height,
                scale1: focal_x * inv_z1,
                scale2: focal_x * inv_z2,
                seg_x1: map_f64_to_fixed(seg.x1),
                seg_y1: map_f64_to_fixed(seg.y1),
                seg_x2: map_f64_to_fixed(seg.x2),
                seg_y2: map_f64_to_fixed(seg.y2),
                masked_seg: if has_masked { Some(seg_idx) } else { None },
                masked_start,
                masked_v_anchor,
                masked_light,
            });
        } else {
            self.drawseg_cols.truncate(col_start);
            if has_masked {
                self.drawseg_masked_u.truncate(masked_start);
            }
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn draw_wall_tier(
        &mut self,
        use_batch: bool,
        batch: &mut WallBatch,
        batch_slot: u8,
        x: usize,
        tier: u8,
        y0: i32,
        y1: i32,
        u: i32,
        v_anchor: f64,
        inv_focal: f64,
        shade: ShadeRow,
        tex: Option<&'a WallTexture>,
        bright_mask: Option<&'a [u8; 256]>,
    ) {
        if use_batch {
            let reported = y1.min(self.view.height as i32) - y0.max(0);
            self.note_wall_pixels(x, reported);
            let n = batch.cmd_len;
            debug_assert!(n < batch.cmds.len());
            batch.cmds[n] = WallBatchCmd {
                col: batch_slot,
                tier,
                y0,
                y1,
                u,
                v_anchor,
                inv_focal,
                shade,
            };
            batch.cmd_len = n + 1;
        } else if self.detail_shift == 0 && WALL_GROUP_PATH {
            self.record_wall_tier(
                x,
                y0,
                y1,
                u,
                v_anchor,
                inv_focal,
                shade,
                tex,
                bright_mask,
            );
        } else if WALL_DRAW_SKIP {
            let reported = y1.min(self.view.height as i32) - y0.max(0);
            self.note_wall_pixels(x, reported);
        } else {
            let tables = self.tables;
            let row = tables.row_for_colormap(self.view_colormap, shade);
            let index_row: &[u8; 256] = if self.track_palette_indices {
                tables.index_row_for_colormap(self.view_colormap, shade)
            } else {
                &ZERO_INDEX_ROW
            };
            let bright = make_bright_lookup(
                tables,
                self.view_colormap,
                self.fixed_colormap,
                self.track_palette_indices,
                bright_mask,
            );
            self.draw_tex_col(
                x,
                y0,
                y1,
                u,
                v_anchor,
                inv_focal,
                tex,
                row,
                index_row,
                bright,
            );
        }
    }

    /// Queue one wall tier into the row-major group, flushing whenever the
    /// group reaches 16 adjacent columns or a gap/non-adjacent revisit breaks
    /// contiguity. Consecutive upper/lower tiers for the same column share one
    /// group slot column, so common two-sided walls still batch row-major.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn record_wall_tier(
        &mut self,
        x: usize,
        y0: i32,
        y1: i32,
        u: i32,
        v_anchor: f64,
        inv_focal: f64,
        shade: ShadeRow,
        tex: Option<&'a WallTexture>,
        bright_mask: Option<&'a [u8; 256]>,
    ) {
        let mut was_empty = self.wall_group.is_empty();
        if !was_empty {
            // Same column: the previous tier in this group was recorded at
            // `x`, so `next_x == x + 1` and `x` is again the current column.
            let same_col = x + 1 == self.wall_group.next_x;
            if same_col {
                if self.wall_group.len == WALL_GROUP_MAX_ENTRIES {
                    self.flush_wall_group();
                    was_empty = true;
                }
            } else if x != self.wall_group.next_x
                || self.wall_group.col_count == WALL_GROUP_COLS
                || self.wall_group.len == WALL_GROUP_MAX_ENTRIES
            {
                self.flush_wall_group();
                was_empty = true;
            }
        }
        let view = self.view;
        let fb_width = self.fb.width;
        let fb_height = self.fb.height;
        let y0c = y0.max(0);
        let y1c = y1.min(view.height as i32);
        let reported = y1c - y0c;
        self.note_wall_pixels(x, reported);
        let fb_rows = fb_height.saturating_sub(view.y);
        let y1_write = y1c.min(fb_rows.min(i32::MAX as usize) as i32);
        let dst_x = view.x + x;
        if dst_x < fb_width && y0c < y1_write {
            let tables = self.tables;
            let view_colormap = self.view_colormap;
            let track = self.track_palette_indices;
            let row = tables.row_for_colormap(view_colormap, shade);
            let index_row: &'a [u8; 256] = if track {
                tables.index_row_for_colormap(view_colormap, shade)
            } else {
                &ZERO_INDEX_ROW
            };
            let bright = make_bright_lookup(
                tables,
                view_colormap,
                self.fixed_colormap,
                track,
                bright_mask,
            );
            let (col, height, pow2): (&'a [u8], usize, bool) = match tex {
                Some(t) if t.width > 0 && t.height > 0 => {
                    let base = t.wrap_u(u) * t.height;
                    (
                        &t.columns[base..base + t.height],
                        t.height,
                        t.height.is_power_of_two(),
                    )
                }
                Some(_) => (&ZERO_WALL_COL, 1, true),
                None => (&MISSING_WALL_COL, 1, true),
            };
            let same_col = !was_empty && x + 1 == self.wall_group.next_x;
            debug_assert!(was_empty || same_col || x == self.wall_group.next_x);
            debug_assert!(
                same_col
                    || self.wall_group.col_count < WALL_GROUP_COLS
                    || self.wall_group.len == 0
            );
            if was_empty {
                self.wall_group.start_x = x;
            }
            let dst_col = if same_col {
                self.wall_group.col_count - 1
            } else {
                self.wall_group.col_count
            };
            let idx = self.wall_group.len;
            self.wall_group.cols[idx] = WallColDraw {
                dst_col,
                y0: y0c,
                y1: y1_write,
                inv_focal,
                v_anchor,
                col,
                height,
                pow2,
                row,
                index_row,
                bright,
            };
            self.wall_group.len = idx + 1;
            if !same_col {
                self.wall_group.col_count += 1;
            }
            self.wall_group.next_x = x + 1;
        }
    }

    /// Flush buffered wall columns row-major. Pick the monomorphized writer
    /// for the group's runtime invariants (brightmaps present, palette-index
    /// tracking, and whether every column is a power-of-two texture height).
    fn flush_wall_group(&mut self) {
        let n = self.wall_group.len;
        if n == 0 {
            return;
        }
        let view = self.view;
        let start_dst_x = view.x + self.wall_group.start_x;
        let fb_width = self.fb.width;
        let pixels = self.fb.pixels.as_mut_ptr();
        let indices = self.fb.palette_indices.as_mut_ptr();
        let vz = self.vz;
        let half_h = (view.height as f64) * 0.5;
        let track = self.track_palette_indices;
        let cols = &self.wall_group.cols[..n];
        let mut any_bright = false;
        let mut all_pow2 = true;
        for c in cols {
            if c.bright.is_some() {
                any_bright = true;
            }
            if !c.pow2 {
                all_pow2 = false;
            }
        }
        macro_rules! dispatch_group {
            ($bright:tt, $track:tt, $pow2:tt) => {{
                draw_wall_group_entries::<$bright, $track, $pow2>(
                    cols, n, start_dst_x, view.y, fb_width, pixels, indices, vz, half_h,
                );
            }};
        }
        match (any_bright, track, all_pow2) {
            (false, false, true) => dispatch_group!(false, false, true),
            (false, false, false) => dispatch_group!(false, false, false),
            (false, true, true) => dispatch_group!(false, true, true),
            (false, true, false) => dispatch_group!(false, true, false),
            (true, false, true) => dispatch_group!(true, false, true),
            (true, false, false) => dispatch_group!(true, false, false),
            (true, true, true) => dispatch_group!(true, true, true),
            (true, true, false) => dispatch_group!(true, true, false),
        }
        self.wall_group.reset();
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn draw_tex_col(
        &mut self,
        x: usize,
        y0: i32,
        y1: i32,
        u: i32,
        v_anchor: f64,
        inv_focal: f64,
        tex: Option<&WallTexture>,
        row: &[u32; 256],
        index_row: &[u8; 256],
        bright: Option<BrightLookup<'_, '_>>,
    ) {
        if let Some(bright) = bright {
            if self.track_palette_indices {
                self.draw_tex_col_impl::<true, true>(
                    x,
                    y0,
                    y1,
                    u,
                    v_anchor,
                    inv_focal,
                    tex,
                    row,
                    index_row,
                    &bright,
                );
            } else {
                self.draw_tex_col_impl::<true, false>(
                    x,
                    y0,
                    y1,
                    u,
                    v_anchor,
                    inv_focal,
                    tex,
                    row,
                    index_row,
                    &bright,
                );
            }
        } else if self.track_palette_indices {
            self.draw_tex_col_impl::<false, true>(
                x,
                y0,
                y1,
                u,
                v_anchor,
                inv_focal,
                tex,
                row,
                index_row,
                &DUMMY_BRIGHT,
            );
        } else {
            self.draw_tex_col_impl::<false, false>(
                x,
                y0,
                y1,
                u,
                v_anchor,
                inv_focal,
                tex,
                row,
                index_row,
                &DUMMY_BRIGHT,
            );
        }
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn draw_tex_col_impl<const BRIGHT: bool, const TRACK: bool>(
        &mut self,
        x: usize,
        y0: i32,
        y1: i32,
        u: i32,
        v_anchor: f64,
        inv_focal: f64,
        tex: Option<&WallTexture>,
        row: &[u32; 256],
        index_row: &[u8; 256],
        bright: &BrightLookup<'_, '_>,
    ) {
        let view = self.view;
        let half_h = (view.height as f64) * 0.5;
        let y0 = y0.max(0);
        let y1 = y1.min(view.height as i32);
        let reported_rows = y1 - y0;
        let fb_width = self.fb.width;
        let fb_height = self.fb.height;
        let detail_shift = self.detail_shift;
        let dst_x = view.x + (x << detail_shift);
        let fb_rows = fb_height.saturating_sub(view.y);
        let y1_write = y1.min(fb_rows.min(i32::MAX as usize) as i32);
        let can_write = dst_x < fb_width && y0 < y1_write;
        let track_indices = TRACK;
        if can_write {
            let first_idx = (view.y + y0 as usize) * fb_width + dst_x;
            let stride = fb_width;
            let vz = self.vz;
            // Raw writes avoid the bounds check on every strided column pixel;
            // `can_write` above proves every index below stays inside `fb.pixels`.
            let pixels = self.fb.pixels.as_mut_ptr();
            let indices_ptr = self.fb.palette_indices.as_mut_ptr();
            let row_base = tex.and_then(|t| {
                if t.width > 0 && t.height > 0 {
                    let x_tex = t.wrap_u(u);
                    let base = x_tex * t.height;
                    Some((base, t))
                } else {
                    None
                }
            });
            if let Some((col_base, t)) = row_base {
                let height = t.height;
                let col = &t.columns[col_base..col_base + height];
                let power_of_two = height.is_power_of_two();
                let height_mask = height - 1;
                // `(center_y - half_h)` is exact (half-integer operands) and
                // advances by exactly 1 per row, so hoist the subtraction out
                // of the pixel loop while preserving the same f64 values.
                let mut z = (y0 as f64) + 0.5 - half_h;
                if detail_shift == 0 {
                    // SAFETY: can_write proves `first_idx` is in bounds and the
                    // y1_write limit keeps every subsequent strided store inside
                    // `fb.pixels`.
                    let mut ptr = unsafe { pixels.add(first_idx) };
                    let mut idx_ptr = unsafe { indices_ptr.add(first_idx) };
                    let count = (y1_write - y0) as usize;
                    let stride4 = stride * 4;
                    if power_of_two {
                        let mut chunks = count / 4;
                        while chunks > 0 {
                            let z0 = z;
                            let z1 = z0 + 1.0;
                            let z2 = z0 + 2.0;
                            let z3 = z0 + 3.0;
                            let (p0, i0) = sample_wall_pow2::<BRIGHT, TRACK>(
                                v_anchor,
                                vz - z0 * inv_focal,
                                col,
                                height_mask,
                                row,
                                index_row,
                                bright,
                            );
                            let (p1, i1) = sample_wall_pow2::<BRIGHT, TRACK>(
                                v_anchor,
                                vz - z1 * inv_focal,
                                col,
                                height_mask,
                                row,
                                index_row,
                                bright,
                            );
                            let (p2, i2) = sample_wall_pow2::<BRIGHT, TRACK>(
                                v_anchor,
                                vz - z2 * inv_focal,
                                col,
                                height_mask,
                                row,
                                index_row,
                                bright,
                            );
                            let (p3, i3) = sample_wall_pow2::<BRIGHT, TRACK>(
                                v_anchor,
                                vz - z3 * inv_focal,
                                col,
                                height_mask,
                                row,
                                index_row,
                                bright,
                            );
                            // SAFETY: can_write plus y1_write <= fb_rows proves these
                            // four strided column indices are in bounds.
                            unsafe {
                                *ptr = p0;
                                *ptr.add(stride) = p1;
                                *ptr.add(stride * 2) = p2;
                                *ptr.add(stride * 3) = p3;
                                ptr = ptr.add(stride4);
                                if track_indices {
                                    *idx_ptr = i0;
                                    *idx_ptr.add(stride) = i1;
                                    *idx_ptr.add(stride * 2) = i2;
                                    *idx_ptr.add(stride * 3) = i3;
                                    idx_ptr = idx_ptr.add(stride4);
                                }
                            }
                            z = z3 + 1.0;
                            chunks -= 1;
                        }
                        for _ in 0..(count % 4) {
                            let world_z = vz - z * inv_focal;
                            let (px, out_idx) = sample_wall_pow2::<BRIGHT, TRACK>(
                                v_anchor,
                                world_z,
                                col,
                                height_mask,
                                row,
                                index_row,
                                bright,
                            );
                            // SAFETY: can_write plus y1_write <= fb_rows proves ptr in bounds.
                            unsafe {
                                *ptr = px;
                                if track_indices {
                                    *idx_ptr = out_idx;
                                    idx_ptr = idx_ptr.add(stride);
                                }
                                ptr = ptr.add(stride);
                            }
                            z += 1.0;
                        }
                    } else {
                        let mut chunks = count / 4;
                        while chunks > 0 {
                            let z0 = z;
                            let z1 = z0 + 1.0;
                            let z2 = z0 + 2.0;
                            let z3 = z0 + 3.0;
                            let (p0, i0) = sample_wall_wrapped::<BRIGHT, TRACK>(
                                v_anchor,
                                vz - z0 * inv_focal,
                                col,
                                height,
                                row,
                                index_row,
                                bright,
                            );
                            let (p1, i1) = sample_wall_wrapped::<BRIGHT, TRACK>(
                                v_anchor,
                                vz - z1 * inv_focal,
                                col,
                                height,
                                row,
                                index_row,
                                bright,
                            );
                            let (p2, i2) = sample_wall_wrapped::<BRIGHT, TRACK>(
                                v_anchor,
                                vz - z2 * inv_focal,
                                col,
                                height,
                                row,
                                index_row,
                                bright,
                            );
                            let (p3, i3) = sample_wall_wrapped::<BRIGHT, TRACK>(
                                v_anchor,
                                vz - z3 * inv_focal,
                                col,
                                height,
                                row,
                                index_row,
                                bright,
                            );
                            // SAFETY: can_write plus y1_write <= fb_rows proves these
                            // four strided column indices are in bounds.
                            unsafe {
                                *ptr = p0;
                                *ptr.add(stride) = p1;
                                *ptr.add(stride * 2) = p2;
                                *ptr.add(stride * 3) = p3;
                                ptr = ptr.add(stride4);
                                if track_indices {
                                    *idx_ptr = i0;
                                    *idx_ptr.add(stride) = i1;
                                    *idx_ptr.add(stride * 2) = i2;
                                    *idx_ptr.add(stride * 3) = i3;
                                    idx_ptr = idx_ptr.add(stride4);
                                }
                            }
                            z = z3 + 1.0;
                            chunks -= 1;
                        }
                        for _ in 0..(count % 4) {
                            let world_z = vz - z * inv_focal;
                            let (px, out_idx) = sample_wall_wrapped::<BRIGHT, TRACK>(
                                v_anchor,
                                world_z,
                                col,
                                height,
                                row,
                                index_row,
                                bright,
                            );
                            // SAFETY: can_write plus y1_write <= fb_rows proves ptr in bounds.
                            unsafe {
                                *ptr = px;
                                if track_indices {
                                    *idx_ptr = out_idx;
                                    idx_ptr = idx_ptr.add(stride);
                                }
                                ptr = ptr.add(stride);
                            }
                            z += 1.0;
                        }
                    }
                } else {
                    let write_second = dst_x + 1 < fb_width;
                    // SAFETY: can_write proves `first_idx` is in bounds and the
                    // y1_write limit keeps every strided store inside `fb.pixels`.
                    let mut ptr = unsafe { pixels.add(first_idx) };
                    let mut idx_ptr = unsafe { indices_ptr.add(first_idx) };
                    if power_of_two {
                        for _ in y0..y1_write {
                            let world_z = vz - z * inv_focal;
                            let v = floor_to_i32(v_anchor - world_z);
                            let ty = ((v as u32) as usize) & height_mask;
                            let src = col[ty] as usize;
                            let (px, out_idx) =
                                shade_wall_pixel::<BRIGHT, TRACK>(src, row, index_row, bright);
                            // SAFETY: can_write proves ptr in bounds; write_second guards ptr + 1.
                            unsafe {
                                *ptr = px;
                                if track_indices {
                                    *idx_ptr = out_idx;
                                    if write_second {
                                        *idx_ptr.add(1) = out_idx;
                                    }
                                    idx_ptr = idx_ptr.add(stride);
                                }
                                if write_second {
                                    *ptr.add(1) = px;
                                }
                                ptr = ptr.add(stride);
                            }
                            z += 1.0;
                        }
                    } else {
                        for _ in y0..y1_write {
                            let world_z = vz - z * inv_focal;
                            let v = floor_to_i32(v_anchor - world_z);
                            let ty = wrap_texture_v(v, height);
                            let src = col[ty] as usize;
                            let (px, out_idx) =
                                shade_wall_pixel::<BRIGHT, TRACK>(src, row, index_row, bright);
                            // SAFETY: can_write proves ptr in bounds; write_second guards ptr + 1.
                            unsafe {
                                *ptr = px;
                                if track_indices {
                                    *idx_ptr = out_idx;
                                    if write_second {
                                        *idx_ptr.add(1) = out_idx;
                                    }
                                    idx_ptr = idx_ptr.add(stride);
                                }
                                if write_second {
                                    *ptr.add(1) = px;
                                }
                                ptr = ptr.add(stride);
                            }
                            z += 1.0;
                        }
                    }
                }
            } else {
                // Missing texture uses palette idx 84; zero-sized textures
                // behave like `sample()` returning 0.
                let src = if tex.is_some() { 0 } else { 84 };
                let (constant, constant_idx) =
                    shade_wall_pixel::<BRIGHT, TRACK>(src, row, index_row, bright);
                if detail_shift == 0 {
                    let mut idx = first_idx;
                    for _ in y0..y1_write {
                        // SAFETY: can_write plus y1_write <= fb_rows proves idx in bounds.
                        unsafe {
                            *pixels.add(idx) = constant;
                            if track_indices {
                                *indices_ptr.add(idx) = constant_idx;
                            }
                        }
                        idx += stride;
                    }
                } else {
                    let write_second = dst_x + 1 < fb_width;
                    let mut idx = first_idx;
                    for _ in y0..y1_write {
                        // SAFETY: can_write proves idx in bounds; write_second guards idx + 1.
                        unsafe {
                            *pixels.add(idx) = constant;
                            if track_indices {
                                *indices_ptr.add(idx) = constant_idx;
                            }
                            if write_second {
                                *pixels.add(idx + 1) = constant;
                                if track_indices {
                                    *indices_ptr.add(idx + 1) = constant_idx;
                                }
                            }
                        }
                        idx += stride;
                    }
                }
            }
        }
        self.note_wall_pixels(x, reported_rows);
    }

    /// Exact port of Vanilla `R_RenderMaskedSegRange` (`r_segs.c:103-190`):
    /// draws transparent two-sided mid-textures (fences, bars, grates) in `x1..=x2`.
    fn render_masked_seg_range(&mut self, ds_idx: usize, x1: i32, x2: i32) {
        let Some((
            seg_idx,
            ds_x1,
            ds_x2,
            col_start,
            masked_start,
            v_anchor,
            front_light,
        )) = self.drawsegs.get(ds_idx).and_then(|ds| {
            ds.masked_seg.map(|seg_idx| {
                (
                    seg_idx,
                    ds.x1,
                    ds.x2,
                    ds.col_start,
                    ds.masked_start,
                    ds.masked_v_anchor,
                    ds.masked_light,
                )
            })
        })
        else {
            return;
        };
        if let Some(s) = self.stats.as_deref_mut() {
            s.masked_seg_calls += 1;
        }
        let seg = &self.rmap.segs[seg_idx];
        let mid_name = if seg.side == 0 {
            self.level.lines[seg.linedef].front_mid_tex
        } else if self.level.compat.contains(CompatFlags::BOOM_BASE) {
            self.level.lines[seg.linedef].back_mid_tex
        } else {
            seg.mid_tex
        };
        let atlas = self.atlas;
        let brightmaps = self.brightmaps;
        let level_time = self.level.level_time;
        let Some((tex, tex_name)) = self
            .tex_cache
            .resolve(atlas, &mid_name, level_time)
        else {
            return;
        };
        let mid_mask = brightmaps.and_then(|bm| bm.texture_mask(&tex_name));
        let view = self.view;
        let half_h = (view.height as f64) * 0.5;
        let focal_y = self.focal_y;
        let vz = self.vz;
        let tables = self.tables;
        let view_colormap = self.view_colormap;
        let fb_width = self.fb.width;
        let fb_height = self.fb.height;
        let detail_shift = self.detail_shift;
        let rx1 = x1.max(ds_x1);
        let rx2 = x2.min(ds_x2);
        let track_indices = self.track_palette_indices;
        let bright = make_bright_lookup(
            tables,
            view_colormap,
            self.fixed_colormap,
            track_indices,
            mid_mask,
        );
        // Boom `R_RenderMaskedSegRange`: translucent 2s mid-textures when
        // `line.tranlump >= 0 && general_translucency`.
        let tranmap = if track_indices
            && self.is_boom
            && self.level.boom.general_translucency
            && self.level.lines[seg.linedef].tranlump >= 0
        {
            atlas.boom_tranmap(self.level.lines[seg.linedef].tranlump)
        } else {
            None
        };
        let mut masked_writes = 0u64;

        let tex_valid = tex.width > 0 && tex.height > 0;
        let height = tex.height;
        let height_i32 = height as i32;

        // Exact opaque-span clipped mask path for high-detail masked mids.
        // Each opaque texel run maps monotonically to one screen-row interval.
        let bounds_ok = detail_shift == 0
            && tex_valid
            && tex.column_span_offsets.len() == tex.width + 1
            && view.y + view.height <= fb_height
            && view.x + self.render_width <= fb_width;
        if bounds_ok {
            let base_v = v_anchor - vz;
            if tranmap.is_none() && !track_indices {
                // Plain opaque masked mids: no palette-index tracking and no
                // Boom translucency, so only the shaded pixel row is needed.
                for x in rx1..=rx2 {
                    let ds_col = (x - ds_x1) as usize;
                    let Some(u) = take_masked_u(self.drawseg_masked_u, masked_start + ds_col) else {
                        continue;
                    };
                    let ds_col_state = self.drawseg_cols[col_start + ds_col];
                    let dist = ds_col_state.dist;
                    let ct = ds_col_state.top.max(0);
                    let cb = ds_col_state.bot.min(view.height as i32);
                    if ct >= cb {
                        continue;
                    }
                    let inv_focal = dist / focal_y;
                    let scale_y = focal_y / dist;
                    let v_top = masked_span_row_v(ct, v_anchor, vz, inv_focal, half_h);
                    let v_bot = masked_span_row_v(cb - 1, v_anchor, vz, inv_focal, half_h);
                    if v_bot < 0 || v_top >= height_i32 {
                        continue;
                    }
                    let shade = front_light.shade(dist);
                    let row = tables.row_for_colormap(view_colormap, shade);
                    let x_tex = tex.wrap_u(u);
                    let col_base = x_tex * height;
                    let col = &tex.columns[col_base..col_base + height];
                    let dst_x = view.x + x as usize;
                    let off0 = tex.column_span_offsets[x_tex] as usize;
                    let off1 = tex.column_span_offsets[x_tex + 1] as usize;
                    let spans = &tex.opaque_spans[off0..off1];
                    let pixels = &mut self.fb.pixels;
                    let fb_len = pixels.len();
                    let mut y_search = ct;
                    for span in spans {
                        if y_search >= cb {
                            break;
                        }
                        let v0 = span.start as i32;
                        let v1 = span.end as i32;
                        if v1 <= v_top {
                            continue;
                        }
                        if v0 > v_bot {
                            break;
                        }
                        let y_lo = masked_span_bound_y(
                            v0, y_search, cb, v_anchor, vz, inv_focal, half_h, base_v,
                            scale_y,
                        );
                        if y_lo >= cb {
                            break;
                        }
                        let y_hi = masked_span_bound_y(
                            v1, y_lo, cb, v_anchor, vz, inv_focal, half_h, base_v, scale_y,
                        );
                        y_search = y_hi;
                        if y_lo >= y_hi {
                            continue;
                        }
                        let rows = (y_hi - y_lo) as usize;
                        let mut dst = (view.y + y_lo as usize) * fb_width + dst_x;
                        let mut zc = ((y_lo as f64) + 0.5) - half_h;
                        for _ in 0..rows {
                            let world_z = vz - zc * inv_focal;
                            let v = floor_to_i32(v_anchor - world_z);
                            debug_assert!(v >= v0 && v < v1);
                            // SAFETY: `v` is within the opaque span.
                            let src = unsafe { *col.get_unchecked(v as usize) } as usize;
                            // SAFETY: `bounds_ok` verified the view fits the fb.
                            unsafe {
                                debug_assert!(dst < fb_len);
                                *pixels.get_unchecked_mut(dst) = shade_pixel(src, row, bright);
                            }
                            dst += fb_width;
                            zc += 1.0;
                        }
                        masked_writes += rows as u64;
                    }
                }
            } else if let Some(tm) = tranmap {
                // Boom translucent masked mids; `tranmap` is only chosen when
                // palette-index tracking is active.
                for x in rx1..=rx2 {
                    let ds_col = (x - ds_x1) as usize;
                    let Some(u) = take_masked_u(self.drawseg_masked_u, masked_start + ds_col) else {
                        continue;
                    };
                    let ds_col_state = self.drawseg_cols[col_start + ds_col];
                    let dist = ds_col_state.dist;
                    let ct = ds_col_state.top.max(0);
                    let cb = ds_col_state.bot.min(view.height as i32);
                    if ct >= cb {
                        continue;
                    }
                    let inv_focal = dist / focal_y;
                    let scale_y = focal_y / dist;
                    let v_top = masked_span_row_v(ct, v_anchor, vz, inv_focal, half_h);
                    let v_bot = masked_span_row_v(cb - 1, v_anchor, vz, inv_focal, half_h);
                    if v_bot < 0 || v_top >= height_i32 {
                        continue;
                    }
                    let shade = front_light.shade(dist);
                    let raw_row = tables.raw_colormap_row(view_colormap, shade);
                    let x_tex = tex.wrap_u(u);
                    let col_base = x_tex * height;
                    let col = &tex.columns[col_base..col_base + height];
                    let dst_x = view.x + x as usize;
                    let off0 = tex.column_span_offsets[x_tex] as usize;
                    let off1 = tex.column_span_offsets[x_tex + 1] as usize;
                    let spans = &tex.opaque_spans[off0..off1];
                    let pixels = &mut self.fb.pixels;
                    let pixel_indices = &mut self.fb.palette_indices;
                    let fb_len = pixels.len();
                    let idx_len = pixel_indices.len();
                    if let Some(rr) = raw_row {
                        let mut y_search = ct;
                        for span in spans {
                            if y_search >= cb {
                                break;
                            }
                            let v0 = span.start as i32;
                            let v1 = span.end as i32;
                            if v1 <= v_top {
                                continue;
                            }
                            if v0 > v_bot {
                                break;
                            }
                            let y_lo = masked_span_bound_y(
                                v0, y_search, cb, v_anchor, vz, inv_focal, half_h, base_v,
                                scale_y,
                            );
                            if y_lo >= cb {
                                break;
                            }
                            let y_hi = masked_span_bound_y(
                                v1, y_lo, cb, v_anchor, vz, inv_focal, half_h, base_v,
                                scale_y,
                            );
                            y_search = y_hi;
                            if y_lo >= y_hi {
                                continue;
                            }
                            let rows = (y_hi - y_lo) as usize;
                            let mut dst = (view.y + y_lo as usize) * fb_width + dst_x;
                            let mut zc = ((y_lo as f64) + 0.5) - half_h;
                            for _ in 0..rows {
                                let world_z = vz - zc * inv_focal;
                                let v = floor_to_i32(v_anchor - world_z);
                                debug_assert!(v >= v0 && v < v1);
                                let src_idx = col[v as usize];
                                // SAFETY: span bounds came from the exact bound
                                // search and `bounds_ok` verified the view fits.
                                let rr = match bright {
                                    Some(b) if b.mask[src_idx as usize] != 0 => {
                                        b.raw_row.unwrap_or(rr)
                                    }
                                    _ => rr,
                                };
                                let (px, out_idx) = unsafe {
                                    boom_blend_translucent(
                                        tables,
                                        tm,
                                        rr,
                                        *pixel_indices.get_unchecked(dst),
                                        src_idx,
                                    )
                                };
                                unsafe {
                                    debug_assert!(dst < fb_len && dst < idx_len);
                                    *pixels.get_unchecked_mut(dst) = px;
                                    *pixel_indices.get_unchecked_mut(dst) = out_idx;
                                }
                                dst += fb_width;
                                zc += 1.0;
                            }
                            masked_writes += rows as u64;
                        }
                    } else {
                        // Missing/short custom translucent lump falls back to
                        // opaque output with exact palette-index tracking.
                        let row = tables.row_for_colormap(view_colormap, shade);
                        let index_row = tables.index_row_for_colormap(view_colormap, shade);
                        let mut y_search = ct;
                        for span in spans {
                            if y_search >= cb {
                                break;
                            }
                            let v0 = span.start as i32;
                            let v1 = span.end as i32;
                            if v1 <= v_top {
                                continue;
                            }
                            if v0 > v_bot {
                                break;
                            }
                            let y_lo = masked_span_bound_y(
                                v0, y_search, cb, v_anchor, vz, inv_focal, half_h, base_v,
                                scale_y,
                            );
                            if y_lo >= cb {
                                break;
                            }
                            let y_hi = masked_span_bound_y(
                                v1, y_lo, cb, v_anchor, vz, inv_focal, half_h, base_v,
                                scale_y,
                            );
                            y_search = y_hi;
                            if y_lo >= y_hi {
                                continue;
                            }
                            let rows = (y_hi - y_lo) as usize;
                            let mut dst = (view.y + y_lo as usize) * fb_width + dst_x;
                            let mut zc = ((y_lo as f64) + 0.5) - half_h;
                            for _ in 0..rows {
                                let world_z = vz - zc * inv_focal;
                                let v = floor_to_i32(v_anchor - world_z);
                                debug_assert!(v >= v0 && v < v1);
                                // SAFETY: `v` is within the opaque span.
                                let src = unsafe { *col.get_unchecked(v as usize) } as usize;
                                let (px, out_idx) =
                                    shade_pixel_index(src, src, row, index_row, bright);
                                unsafe {
                                    debug_assert!(dst < fb_len && dst < idx_len);
                                    *pixels.get_unchecked_mut(dst) = px;
                                    *pixel_indices.get_unchecked_mut(dst) = out_idx;
                                }
                                dst += fb_width;
                                zc += 1.0;
                            }
                            masked_writes += rows as u64;
                        }
                    }
                }
            } else {
                // Palette-index tracking without a translucent map: write both
                // the shaded pixel and the exact source palette index.
                for x in rx1..=rx2 {
                    let ds_col = (x - ds_x1) as usize;
                    let Some(u) = take_masked_u(self.drawseg_masked_u, masked_start + ds_col) else {
                        continue;
                    };
                    let ds_col_state = self.drawseg_cols[col_start + ds_col];
                    let dist = ds_col_state.dist;
                    let ct = ds_col_state.top.max(0);
                    let cb = ds_col_state.bot.min(view.height as i32);
                    if ct >= cb {
                        continue;
                    }
                    let inv_focal = dist / focal_y;
                    let scale_y = focal_y / dist;
                    let v_top = masked_span_row_v(ct, v_anchor, vz, inv_focal, half_h);
                    let v_bot = masked_span_row_v(cb - 1, v_anchor, vz, inv_focal, half_h);
                    if v_bot < 0 || v_top >= height_i32 {
                        continue;
                    }
                    let shade = front_light.shade(dist);
                    let row = tables.row_for_colormap(view_colormap, shade);
                    let index_row = tables.index_row_for_colormap(view_colormap, shade);
                    let x_tex = tex.wrap_u(u);
                    let col_base = x_tex * height;
                    let col = &tex.columns[col_base..col_base + height];
                    let dst_x = view.x + x as usize;
                    let off0 = tex.column_span_offsets[x_tex] as usize;
                    let off1 = tex.column_span_offsets[x_tex + 1] as usize;
                    let spans = &tex.opaque_spans[off0..off1];
                    let pixels = &mut self.fb.pixels;
                    let pixel_indices = &mut self.fb.palette_indices;
                    let fb_len = pixels.len();
                    let idx_len = pixel_indices.len();
                    let mut y_search = ct;
                    for span in spans {
                        if y_search >= cb {
                            break;
                        }
                        let v0 = span.start as i32;
                        let v1 = span.end as i32;
                        if v1 <= v_top {
                            continue;
                        }
                        if v0 > v_bot {
                            break;
                        }
                        let y_lo = masked_span_bound_y(
                            v0, y_search, cb, v_anchor, vz, inv_focal, half_h, base_v,
                            scale_y,
                        );
                        if y_lo >= cb {
                            break;
                        }
                        let y_hi = masked_span_bound_y(
                            v1, y_lo, cb, v_anchor, vz, inv_focal, half_h, base_v, scale_y,
                        );
                        y_search = y_hi;
                        if y_lo >= y_hi {
                            continue;
                        }
                        let rows = (y_hi - y_lo) as usize;
                        let mut dst = (view.y + y_lo as usize) * fb_width + dst_x;
                        let mut zc = ((y_lo as f64) + 0.5) - half_h;
                        for _ in 0..rows {
                            let world_z = vz - zc * inv_focal;
                            let v = floor_to_i32(v_anchor - world_z);
                            debug_assert!(v >= v0 && v < v1);
                            // SAFETY: `v` is within the opaque span.
                            let src = unsafe { *col.get_unchecked(v as usize) } as usize;
                            let (px, out_idx) =
                                shade_pixel_index(src, src, row, index_row, bright);
                            unsafe {
                                debug_assert!(dst < fb_len && dst < idx_len);
                                *pixels.get_unchecked_mut(dst) = px;
                                *pixel_indices.get_unchecked_mut(dst) = out_idx;
                            }
                            dst += fb_width;
                            zc += 1.0;
                        }
                        masked_writes += rows as u64;
                    }
                }
            }
        } else {
            for x in rx1..=rx2 {
                let ds_col = (x - ds_x1) as usize;
                let Some(u) = take_masked_u(self.drawseg_masked_u, masked_start + ds_col) else {
                    continue;
                };
                let ds_col_state = self.drawseg_cols[col_start + ds_col];
                let dist = ds_col_state.dist;
                let ct = ds_col_state.top.max(0);
                let cb = ds_col_state.bot.min(view.height as i32);
                if ct < cb && tex_valid {
                    let shade = front_light.shade(dist);
                    let inv_focal = dist / focal_y;
                    let xu = x as usize;
                    let row = tables.row_for_colormap(view_colormap, shade);
                    let index_row: &[u8; 256] = if track_indices {
                        tables.index_row_for_colormap(view_colormap, shade)
                    } else {
                        &ZERO_INDEX_ROW
                    };
                    let raw_row = if tranmap.is_some() {
                        tables.raw_colormap_row(view_colormap, shade)
                    } else {
                        None
                    };
                    let x_tex = tex.wrap_u(u);
                    let col_base = x_tex * height;
                    let col = &tex.columns[col_base..col_base + height];
                    let opaque = &tex.opaque[col_base..col_base + height];
                    let dst_x = view.x + (xu << detail_shift);
                    let all_rows_fit = view.y + cb as usize <= fb_height;
                    if dst_x < fb_width && all_rows_fit {
                        let first_idx = (view.y + ct as usize) * fb_width + dst_x;
                        let stride = fb_width;
                        let pixels = &mut self.fb.pixels;
                        let pixel_indices = &mut self.fb.palette_indices;
                        if detail_shift == 0 {
                            let mut idx = first_idx;
                            for y in ct..cb {
                                let world_z =
                                    vz - (((y as f64) + 0.5) - half_h) * inv_focal;
                                let v = floor_to_i32(v_anchor - world_z);
                                if v >= 0 && v < height_i32 {
                                    let vi = v as usize;
                                    if opaque[vi] {
                                        let src_idx = col[vi];
                                        let (px, out_idx) = match (tranmap, raw_row) {
                                            (Some(tm), Some(rr)) => {
                                                let rr = match bright {
                                                    Some(b)
                                                        if b.mask[src_idx as usize] != 0 =>
                                                    {
                                                        b.raw_row.unwrap_or(rr)
                                                    }
                                                    _ => rr,
                                                };
                                                boom_blend_translucent(
                                                    tables,
                                                    tm,
                                                    rr,
                                                    pixel_indices[idx],
                                                    src_idx,
                                                )
                                            }
                                            _ => {
                                                let src = src_idx as usize;
                                                shade_pixel_index(
                                                    src, src, row, index_row, bright,
                                                )
                                            }
                                        };
                                        pixels[idx] = px;
                                        if track_indices {
                                            pixel_indices[idx] = out_idx;
                                        }
                                        masked_writes += 1;
                                    }
                                }
                                idx += stride;
                            }
                        } else {
                            let write_second = dst_x + 1 < fb_width;
                            let mut idx = first_idx;
                            for y in ct..cb {
                                let world_z =
                                    vz - (((y as f64) + 0.5) - half_h) * inv_focal;
                                let v = floor_to_i32(v_anchor - world_z);
                                if v >= 0 && v < height_i32 {
                                    let vi = v as usize;
                                    if opaque[vi] {
                                        let src_idx = col[vi];
                                        let (px, out_idx) =
                                            match (tranmap, raw_row) {
                                                (Some(tm), Some(rr)) => {
                                                    let rr = match bright {
                                                        Some(b)
                                                            if b.mask[src_idx as usize] != 0 =>
                                                        {
                                                            b.raw_row.unwrap_or(rr)
                                                        }
                                                        _ => rr,
                                                    };
                                                    boom_blend_translucent(
                                                        tables,
                                                        tm,
                                                        rr,
                                                        pixel_indices[idx],
                                                        src_idx,
                                                    )
                                                }
                                                _ => {
                                                    let src = src_idx as usize;
                                                    shade_pixel_index(
                                                        src, src, row, index_row, bright,
                                                    )
                                                }
                                            };
                                        pixels[idx] = px;
                                        if track_indices {
                                            pixel_indices[idx] = out_idx;
                                        }
                                        if write_second {
                                            pixels[idx + 1] = px;
                                            if track_indices {
                                                pixel_indices[idx + 1] = out_idx;
                                            }
                                        }
                                        masked_writes += 1;
                                    }
                                }
                                idx += stride;
                            }
                        }
                    } else {
                        let fallback_dest_idx = if tranmap.is_some() {
                            tables.palette_index_fast(0)
                        } else {
                            0
                        };
                        for y in ct..cb {
                            let world_z = vz - (((y as f64) + 0.5) - half_h) * inv_focal;
                            let v = floor_to_i32(v_anchor - world_z);
                            if v >= 0 && v < height_i32 {
                                let vi = v as usize;
                                if opaque[vi] {
                                    let src_idx = col[vi];
                                    let (px, out_idx) =
                                        match (tranmap, raw_row) {
                                            (Some(tm), Some(rr)) => {
                                                let dst_y = view.y + y as usize;
                                                let dest_x =
                                                    view.x + (xu << detail_shift);
                                                let (dest_rgb, dest_idx) =
                                                    if dst_y < self.fb.height
                                                        && dest_x < self.fb.width
                                                    {
                                                        let i =
                                                            dst_y * self.fb.width + dest_x;
                                                        (
                                                            self.fb.pixels[i],
                                                            self.fb.palette_indices[i],
                                                        )
                                                    } else {
                                                        (0, fallback_dest_idx)
                                                    };
                                                let _ = dest_rgb;
                                                let rr = match bright {
                                                    Some(b)
                                                        if b.mask[src_idx as usize] != 0 =>
                                                    {
                                                        b.raw_row.unwrap_or(rr)
                                                    }
                                                    _ => rr,
                                                };
                                                boom_blend_translucent(
                                                    tables, tm, rr, dest_idx, src_idx,
                                                )
                                            }
                                            _ => {
                                                let src = src_idx as usize;
                                                shade_pixel_index(
                                                    src, src, row, index_row, bright,
                                                )
                                            }
                                        };
                                    self.put_pixel(xu, y as usize, px, out_idx);
                                    masked_writes += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(s) = self.stats.as_deref_mut() {
            s.masked_pixels += masked_writes;
        }
    }

    /// Vanilla `R_DrawMasked` final pass: render remaining masked mid-textures back-to-front.
    fn draw_masked_segs(&mut self) {
        for ds_idx in (0..self.drawsegs.len()).rev() {
            if self.drawsegs[ds_idx].masked_seg.is_some() {
                let x1 = self.drawsegs[ds_idx].x1;
                let x2 = self.drawsegs[ds_idx].x2;
                self.render_masked_seg_range(ds_idx, x1, x2);
            }
        }
    }

    /// Project the already-sorted sprite candidates once into a shared,
    /// strip-independent list (`RUM_AUDIT1.md` §4). All visibility, sector
    /// association, lighting, patch-resolution and Boom heightsec clip work
    /// happens here after the global BSP/visited-sector pass; per-strip draw
    /// code only clips columns and resolves drawseg silhouettes.
    fn project_sprites(
        &mut self,
        vis: &[SpriteCandidate],
        touched: &mut Vec<usize>,
        line_candidates: &mut Vec<usize>,
    ) -> Vec<PreparedSprite<'a>> {
        const ANG45: u32 = 0x2000_0000;
        let half_w = (self.render_width as f64) * 0.5;
        let focal_x = self.focal_x_render;
        let focal_y = self.focal_y;
        let view_colormap = self.view_colormap;
        let is_boom = self.is_boom;
        let general_translucency = self.level.boom.general_translucency;
        let track_indices = self.track_palette_indices;
        let fixed_colormap = self.fixed_colormap;
        let render_width = self.render_width;
        let tables = self.tables;
        let atlas = self.atlas;
        let level = self.level;
        let frame = self.frame;
        let brightmaps = self.brightmaps;
        let vx = self.vx;
        let vy = self.vy;
        let vz = self.vz;
        let half_h = (self.view.height as f64) * 0.5;
        let view_h = self.view.height as i32;
        let view_heightsec = self.view_heightsec;

        let mut prepared = Vec::with_capacity(vis.len());
        for &(src, tz, tx, wx, wy, wz) in vis.iter() {
            let (radius, fullbright, fuzzy, trans_id, translucent, patch_opt, bright_mask) =
                match src {
                    SpriteSrc::Thing(ti) => {
                        let th = level.things[ti];
                        let thing_angle = frame
                            .thing(ti)
                            .map(|t| t.angle)
                            .unwrap_or(th.angle);
                        let dir_bam = rad_to_bam((wy - vy).atan2(wx - vx));
                        let rot = (dir_bam
                            .wrapping_sub(thing_angle)
                            .wrapping_add((ANG45 / 2).wrapping_mul(9))
                            >> 29) as usize;
                        let frame_idx = (th.frame & doom_sim::things::FF_FRAMEMASK) as u8;
                        let fb = (th.frame & doom_sim::things::FF_FULLBRIGHT) != 0;
                        let is_fuzzy = (th.flags & doom_sim::things::MF_SHADOW) != 0;
                        let trans = (th.flags & doom_sim::info::MF_TRANSLATION) >> 26;
                        let is_translucent = is_boom
                            && general_translucency
                            && (th.flags & doom_sim::info::MF_TRANSLUCENT) != 0;
                        let patch_opt =
                            atlas.get_sprite_decoded(th.sprite, frame_idx, rot);
                        let bright_mask = brightmaps
                            .and_then(|bm| bm.state_or_sprite_mask(th.state as usize, th.sprite));
                        (
                            th.radius,
                            fb,
                            is_fuzzy,
                            trans,
                            is_translucent,
                            patch_opt,
                            bright_mask,
                        )
                    }
                    SpriteSrc::Missile(mi) => {
                        let m = level.missiles[mi];
                        let (spr, frame_idx, fb) = m.sprite_frame();
                        let is_translucent = is_boom
                            && general_translucency
                            && matches!(
                                m.kind,
                                doom_sim::weapons::MissileKind::Plasma
                                    | doom_sim::weapons::MissileKind::Bfg
                            );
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
                            let dir_bam = rad_to_bam((wy - vy).atan2(wx - vx));
                            let rot = (dir_bam
                                .wrapping_sub(m.angle)
                                .wrapping_add((ANG45 / 2).wrapping_mul(9))
                                >> 29) as usize;
                            atlas.get_sprite_decoded(spr_num, frame_idx, rot)
                        } else {
                            atlas
                                .get_fx_sprite_decoded(spr, frame_idx)
                                .map(|(raw, decoded)| (raw, decoded, false))
                        };
                        let bright_mask = brightmaps.and_then(|bm| match rot_spr {
                            Some(spr_num) => bm.sprite_mask(spr_num),
                            None => bm.fx_sprite_mask(&spr),
                        });
                        (
                            m.radius,
                            fb,
                            false,
                            0,
                            is_translucent,
                            patch_opt,
                            bright_mask,
                        )
                    }
                    SpriteSrc::Puff(pi) => {
                        let p = level.puffs[pi];
                        let fb = p.frame == 0;
                        let is_translucent = is_boom && general_translucency;
                        (
                            Fixed::from_int(16),
                            fb,
                            false,
                            0,
                            is_translucent,
                            atlas
                                .get_fx_sprite_decoded(*b"PUFF", p.frame)
                                .map(|(raw, decoded)| (raw, decoded, false)),
                            brightmaps.and_then(|bm| bm.fx_sprite_mask(b"PUFF")),
                        )
                    }
                    SpriteSrc::TeleportFog(fi) => {
                        let f = level.teleport_fogs[fi];
                        let frame_idx = doom_sim::weapons::TFOG_FRAMES
                            .get(f.step as usize)
                            .copied()
                            .unwrap_or(0);
                        let is_translucent = is_boom && general_translucency;
                        (
                            Fixed::from_int(16),
                            true,
                            false,
                            0,
                            is_translucent,
                            atlas
                                .get_fx_sprite_decoded(*b"TFOG", frame_idx)
                                .map(|(raw, decoded)| (raw, decoded, false)),
                            brightmaps.and_then(|bm| bm.fx_sprite_mask(b"TFOG")),
                        )
                    }
                };
            let Some((patch, decoded, flip)) = patch_opt else {
                continue;
            };
            if patch.len() < 8 {
                continue;
            }
            let width = decoded.width;
            let left_offset = decoded.left_offset;
            let top_offset = decoded.top_offset;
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
            let Some((x1, x2_excl)) = pixel_span(sprite_left, sprite_right, render_width as i32)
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
            let center_ss = level.point_in_subsector(wx_fx, wy_fy);
            let center_sec = level
                .subsectors
                .get(center_ss)
                .map(|s| s.sector)
                .unwrap_or(0);
            if is_boom {
                // Boom `R_ProjectSprite`: exclude things totally separated from
                // the viewer by water/fake ceilings.
                if let Some(hs) = level.sectors[center_sec].heightsec {
                    let Some(hs_sec) = level.sectors.get(hs) else {
                        continue;
                    };
                    let hs_floor = fixed_to_f64(hs_sec.floor_height);
                    let hs_ceil = fixed_to_f64(hs_sec.ceiling_height);
                    let phs_below_floor = self.view_heightsec.is_some_and(|p| {
                        level
                            .sectors
                            .get(p)
                            .is_some_and(|s| vz < fixed_to_f64(s.floor_height))
                    });
                    let below = if phs_below_floor {
                        wz >= hs_floor
                    } else {
                        top_world_z < hs_floor
                    };
                    if below {
                        continue;
                    }
                    let phs_above_ceil = self.view_heightsec.is_some_and(|p| {
                        level
                            .sectors
                            .get(p)
                            .is_some_and(|s| vz > fixed_to_f64(s.ceiling_height))
                    });
                    let above = if phs_above_ceil {
                        top_world_z < hs_ceil && vz >= hs_ceil
                    } else {
                        wz >= hs_ceil
                    };
                    if above {
                        continue;
                    }
                }
                // Boom `R_AddSprites` adds a sector's things only when that
                // sector's subsector was actually visited.
                if !self.visited_sectors.get(center_sec).copied().unwrap_or(false) {
                    continue;
                }
            }
            let sec_idx = if is_boom {
                center_sec
            } else {
                self.touched_sectors_for_box(
                    wx_fx,
                    wy_fy,
                    radius,
                    center_ss,
                    touched,
                    line_candidates,
                );
                let mut light_sec = None;
                for &s in touched.iter() {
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
                sec_idx
            };
            let shade = if fullbright && fixed_colormap.is_none() {
                ShadeRow::Fixed(0)
            } else {
                self.scalelight(level.sectors[sec_idx].light_level, tz, 0)
            };
            let shade_row = tables.row_for_colormap(view_colormap, shade);
            let shade_index_row: &[u8; 256] = if track_indices {
                tables.index_row_for_colormap(view_colormap, shade)
            } else {
                &ZERO_INDEX_ROW
            };
            let bright = if fullbright && fixed_colormap.is_none() {
                None
            } else {
                make_bright_lookup(
                    tables,
                    view_colormap,
                    fixed_colormap,
                    track_indices,
                    bright_mask,
                )
            };
            let use_translucent = translucent && trans_id == 0 && track_indices;
            let sprite_tranmap = if use_translucent {
                atlas.boom_tranmap(0)
            } else {
                None
            };
            let sprite_raw_row = if sprite_tranmap.is_some() {
                tables.raw_colormap_row(view_colormap, shade)
            } else {
                None
            };

            let ix1 = x1.max(0);
            let ix2 = x2.min((render_width as i32) - 1);
            if ix1 > ix2 {
                continue;
            }
            let (heightsec_top, heightsec_bottom) = if is_boom {
                boom_heightsec_clip_bounds(
                    level,
                    view_heightsec,
                    center_sec,
                    wz,
                    top_world_z,
                    scale_y,
                    vz,
                    half_h,
                    view_h,
                )
            } else {
                (None, None)
            };
            prepared.push(PreparedSprite {
                wx_fx,
                wy_fy,
                wz,
                scale_x,
                scale_y,
                inv_scale_x: 1.0 / scale_x,
                inv_scale_y: 1.0 / scale_y,
                screen_x,
                left_offset,
                top_world_z,
                width,
                x1: ix1,
                x2: ix2,
                heightsec_top,
                heightsec_bottom,
                trans_id,
                fuzzy,
                flip,
                patch,
                decoded,
                shade_row,
                shade_index_row,
                bright,
                sprite_tranmap,
                sprite_raw_row,
            });
        }
        prepared
    }

    /// Back-to-front sprite pass (`R_ProjectSprite` / `R_DrawMasked`) for map things, missiles, and puffs.
    fn draw_things(&mut self) {
        const CLIP_UNSET: i32 = -2;
        let half_h = (self.view.height as f64) * 0.5;
        let mut active_things = 0u64;

        // Reusable per-frame scratch lists/columns (capacity retained across frames).
        let mut vis = std::mem::take(&mut *self.sprite_vis);
        vis.clear();
        let mut touched = std::mem::take(&mut *self.touched_sectors_scratch);
        let mut line_candidates = std::mem::take(&mut *self.line_candidates_scratch);
        let mut cliptop = std::mem::take(&mut *self.sprite_cliptop);
        let mut clipbot = std::mem::take(&mut *self.sprite_clipbot);
        let mut clip_grid = std::mem::take(&mut *self.drawseg_grid);
        let mut ds_candidates = std::mem::take(&mut *self.sprite_ds_candidates);
        for (ti, th) in self.level.things.iter().enumerate() {
            let frame_thing = self.frame.thing(ti);
            let active = frame_thing.map(|t| t.active).unwrap_or(th.active);
            if active {
                active_things += 1;
            }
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
            active_things += 1;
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
            active_things += 1;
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
            active_things += 1;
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
        // Sort back-to-front (far to near). Equal distances retain insertion
        // order via the source rank/index key, matching the former stable sort
        // without allocating merge scratch.
        vis.sort_unstable_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| sprite_src_order(a.0).cmp(&sprite_src_order(b.0)))
        });
        let projected_things = vis.len() as u64;

        // Project all visible sprites once after the global BSP/visited-sector
        // pass. The strip-independent prepared list is the shared input any
        // future strip workers clip/draw from (`RUM_AUDIT1.md` §4).
        let prepared = self.project_sprites(&vis, &mut touched, &mut line_candidates);
        let fuzz_cell_h = fuzz_cell_size(self.fuzz_ref_height);
        let fuzz_cell_w = fuzz_cell_h.max(1usize << self.detail_shift);
        // Work on a local copy so `self.fb` can be mutated freely; this is
        // still the one serial fuzz phase, committed back after the pass.
        let mut fuzz = *self.fuzz;
        let mut drawn_sprites = 0u64;
        let mut drawseg_tests = 0u64;
        let mut sprite_writes_total = 0u64;
        if !prepared.is_empty() {
            clip_grid.build(self.render_width, self.drawsegs, false);
        }
        let tables = self.tables;
        let view_colormap = self.view_colormap;
        let track_indices = self.track_palette_indices;

        for spr in prepared.iter() {
            let PreparedSprite {
                wx_fx,
                wy_fy,
                wz,
                scale_x,
                scale_y,
                inv_scale_x,
                inv_scale_y,
                screen_x,
                left_offset,
                top_world_z,
                width,
                x1: ix1,
                x2: ix2,
                heightsec_top,
                heightsec_bottom,
                trans_id,
                fuzzy,
                flip,
                patch,
                decoded,
                shade_row,
                shade_index_row,
                bright,
                sprite_tranmap,
                sprite_raw_row,
            } = *spr;
            let mut sprite_writes = 0u64;
            let view_h = self.view.height as i32;
            // Clip the sprite against closer drawsegs far-to-near, keeping the
            // first silhouette clip per column and rendering behind-sprite
            // masked mid-textures before the sprite.
            let span_len = (ix2 - ix1 + 1) as usize;
            cliptop.clear();
            cliptop.resize(span_len, CLIP_UNSET);
            clipbot.clear();
            clipbot.resize(span_len, CLIP_UNSET);
            clip_grid.query(ix1, ix2, self.render_width, &mut ds_candidates);
            drawseg_tests += ds_candidates.len() as u64;
            let spr_scale = scale_x;
            for &ds_idx_u in ds_candidates.iter().rev() {
                let ds_idx = ds_idx_u as usize;
                let ds = self.drawsegs[ds_idx];
                if ds.x2 < ix1 || ds.x1 > ix2 {
                    continue;
                }
                let ds_scale_hi = ds.scale1.max(ds.scale2);
                let ds_scale_lo = ds.scale1.min(ds.scale2);
                if ds_scale_hi < spr_scale
                    || (ds_scale_lo < spr_scale
                        && !point_on_seg_side(
                            wx_fx,
                            wy_fy,
                            ds.seg_x1,
                            ds.seg_y1,
                            ds.seg_x2,
                            ds.seg_y2,
                        ))
                {
                    if ds.masked_seg.is_some() {
                        self.render_masked_seg_range(ds_idx, ix1, ix2);
                    }
                    continue;
                }
                let ox1 = ix1.max(ds.x1);
                let ox2 = ix2.min(ds.x2);
                if ox1 > ox2 {
                    continue;
                }
                let clip_top = ds.sil_top && top_world_z > ds.tsil_height;
                let clip_bot = ds.sil_bottom && wz < ds.bsil_height;
                if !clip_top && !clip_bot {
                    continue;
                }
                let n = (ox2 - ox1 + 1) as usize;
                let arena_off = ds.col_start + (ox1 - ds.x1) as usize;
                let sp_off = (ox1 - ix1) as usize;
                // Drawseg spans are not horizontally clipped in this renderer,
                // so ignore columns this seg did not actually draw.
                let cols_seg = &self.drawseg_cols[arena_off..arena_off + n];
                let clip_top_out = &mut cliptop[sp_off..sp_off + n];
                let clip_bot_out = &mut clipbot[sp_off..sp_off + n];
                for i in 0..n {
                    let col = cols_seg[i];
                    if !col.dist.is_finite() {
                        continue;
                    }
                    let ds_top = col.top;
                    let ds_bot = col.bot;
                    if ds_top >= ds_bot {
                        clip_top_out[i] = view_h;
                        clip_bot_out[i] = 0;
                        continue;
                    }
                    if clip_top && clip_top_out[i] == CLIP_UNSET {
                        clip_top_out[i] = ds_top;
                    }
                    if clip_bot && clip_bot_out[i] == CLIP_UNSET {
                        clip_bot_out[i] = ds_bot;
                    }
                }
            }

            // Boom `R_DrawSprite` heightsec clipping was resolved once during
            // projection; merge those bounds into this sprite's clip arrays.
            if let Some(ct) = heightsec_top {
                for slot in cliptop.iter_mut().take(span_len) {
                    if *slot == CLIP_UNSET || ct > *slot {
                        *slot = ct;
                    }
                }
            }
            if let Some(h) = heightsec_bottom {
                for slot in clipbot.iter_mut().take(span_len) {
                    if *slot == CLIP_UNSET || h < *slot {
                        *slot = h;
                    }
                }
            }

            for slot in cliptop.iter_mut() {
                if *slot == CLIP_UNSET {
                    *slot = 0;
                }
            }
            for slot in clipbot.iter_mut() {
                if *slot == CLIP_UNSET {
                    *slot = view_h;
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
                fuzz.reset_col(fuzz_cell_h);
                let view_x = self.view.x as i32;
                let abs_start = view_x + (ix1 << self.detail_shift);
                let abs_end = view_x + ((ix2 + 1) << self.detail_shift);
                let cell = fuzz_cell_w as i32;
                let mut cell_start = abs_start.div_euclid(cell) * cell;
                while cell_start < abs_end {
                    let cell_end = cell_start + cell;
                    let right_x = cell_end - 1;
                    if cell_start >= abs_start && cell_start < abs_end {
                        fuzz.reset_col(fuzz_cell_h);
                    }
                    if right_x >= abs_start && right_x < abs_end {
                        let local_x = right_x - view_x;
                        let sx = local_x >> self.detail_shift;
                        if sx >= ix1 && sx <= ix2 {
                            let sp_col = (sx - ix1) as usize;
                            let ct = cliptop[sp_col];
                            let cb = clipbot[sp_col];
                            if ct < cb {
                                let raw_col = floor_to_i32(
                                    (((sx as f64) + 0.5) - screen_x) * inv_scale_x
                                        + (left_offset as f64),
                                );
                                let col = if flip { width - 1 - raw_col } else { raw_col };
                                if col >= 0 && col < width {
                                    let valid_col = decoded
                                        .columns
                                        .get(col as usize)
                                        .map(|c| c.valid)
                                        .unwrap_or(false);
                                    if valid_col {
                                        let cell_x_start = (cell_start - view_x).max(0);
                                        let cell_x_end =
                                            (cell_end - view_x).min(self.view.width as i32);
                                        if cell_x_start < cell_x_end {
                                            let min_y = ct.max(1);
                                            let max_y =
                                                cb.min((self.view.height as i32) - 1);
                                            let mut col_height = 0i32;
                                            let mut drew_cell = false;
                                            let posts = decoded
                                                .column_posts(col as usize)
                                                .unwrap_or(&[]);
                                            for post in posts {
                                                let post_top_z =
                                                    top_world_z - (post.top as f64);
                                                let post_bot_z =
                                                    post_top_z - (post.len as f64);
                                                let sy0 = pixel_index(half_h - (post_top_z - self.vz) * scale_y);
                                                let sy1 = pixel_index(half_h - (post_bot_z - self.vz) * scale_y);
                                                let cy0 = sy0.max(min_y);
                                                let cy1 = sy1.min(max_y);
                                                if cy0 < cy1 {
                                                    col_height += cy1 - cy0;
                                                    fill_fuzz_run(
                                                        self.fb,
                                                        tables,
                                                        view_colormap,
                                                        self.track_palette_indices,
                                                        self.view,
                                                        cell_x_start,
                                                        cell_x_end,
                                                        cy0,
                                                        cy1,
                                                        fuzz_cell_h,
                                                        &mut fuzz,
                                                    );
                                                    let fuzz_w = (cell_x_end - cell_x_start).max(0) as u64;
                                                    let fuzz_h = (cy1 - cy0).max(0) as u64;
                                                    sprite_writes += fuzz_w * fuzz_h;
                                                    drew_cell = true;
                                                }
                                            }
                                            if drew_cell {
                                                fuzz.colheight = col_height;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    cell_start = cell_end;
                }
                if sprite_writes > 0 {
                    drawn_sprites += 1;
                    sprite_writes_total += sprite_writes;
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
                let raw_col = floor_to_i32(
                    (((sx as f64) + 0.5) - screen_x) * inv_scale_x + (left_offset as f64),
                );
                let col = if flip { width - 1 - raw_col } else { raw_col };
                if col < 0 || col >= width {
                    continue;
                }
                let Some(col_info) = decoded.columns.get(col as usize).copied() else {
                    continue;
                };
                if !col_info.valid {
                    continue;
                }
                let posts = decoded.column_posts(col as usize).unwrap_or(&[]);
                let mut col_height = 0i32;
                let view = self.view;
                let fb_width = self.fb.width;
                let fb_height = self.fb.height;
                let detail_shift = self.detail_shift;
                let dst_x = view.x + (xu << detail_shift);
                let write_second = detail_shift != 0 && dst_x + 1 < fb_width;
                let fast_write =
                    ct >= 0 && dst_x < fb_width && view.y + cb as usize <= fb_height;
                let fast_opaque = fast_write
                    && !write_second
                    && !track_indices
                    && trans_id == 0
                    && sprite_tranmap.is_none();
                let vz = self.vz;
                for post in posts {
                    let post_top_z = top_world_z - (post.top as f64);
                    let post_bot_z = post_top_z - (post.len as f64);
                    let sy0 = pixel_index(half_h - (post_top_z - vz) * scale_y);
                    let sy1 = pixel_index(half_h - (post_bot_z - vz) * scale_y);
                    let cy0 = sy0.max(ct);
                    let cy1 = sy1.min(cb);
                    if cy0 < cy1 {
                        col_height += cy1 - cy0;
                    }
                    if fast_write && !write_second && !fast_opaque {
                        if cy0 < cy1 {
                            let dst_base =
                                (view.y + cy0 as usize) * fb_width + dst_x;
                            sprite_writes += draw_sprite_post_fast_dispatch(
                                &mut self.fb,
                                tables,
                                patch,
                                post.data_start,
                                post.len,
                                post_top_z,
                                cy0,
                                cy1,
                                dst_base,
                                fb_width,
                                vz,
                                half_h,
                                inv_scale_y,
                                trans_id as u8,
                                shade_row,
                                shade_index_row,
                                bright,
                                sprite_tranmap,
                                sprite_raw_row,
                                track_indices,
                            );
                        }
                        continue;
                    }
                    if fast_opaque {
                        if cy0 < cy1 {
                            let mut dst = (view.y + cy0 as usize) * fb_width + dst_x;
                            let pixels = self.fb.pixels.as_mut_ptr();
                            if let Some(b) = bright {
                                for sy in cy0..cy1 {
                                    let wz =
                                        vz - (((sy as f64) + 0.5) - half_h) * inv_scale_y;
                                    let row = floor_to_i32(post_top_z - wz);
                                    if row >= 0 && (row as usize) < post.len {
                                        let raw_px = patch[post.data_start + (row as usize)];
                                        let src = raw_px as usize;
                                        let px = if b.mask[src] != 0 {
                                            b.row[src]
                                        } else {
                                            shade_row[src]
                                        };
                                        // SAFETY: fast_opaque requires fast_write,
                                        // which verified ct >= 0, dst_x < fb_width,
                                        // and view.y + cb <= fb_height; cy1 <= cb, so
                                        // every strided store stays inside fb.pixels.
                                        unsafe {
                                            *pixels.add(dst) = px;
                                        }
                                        sprite_writes += 1;
                                    }
                                    dst += fb_width;
                                }
                            } else {
                                for sy in cy0..cy1 {
                                    let wz =
                                        vz - (((sy as f64) + 0.5) - half_h) * inv_scale_y;
                                    let row = floor_to_i32(post_top_z - wz);
                                    if row >= 0 && (row as usize) < post.len {
                                        let raw_px = patch[post.data_start + (row as usize)];
                                        // SAFETY: fast_opaque requires fast_write,
                                        // which verified ct >= 0, dst_x < fb_width,
                                        // and view.y + cb <= fb_height; cy1 <= cb, so
                                        // every strided store stays inside fb.pixels.
                                        unsafe {
                                            *pixels.add(dst) =
                                                shade_row[raw_px as usize];
                                        }
                                        sprite_writes += 1;
                                    }
                                    dst += fb_width;
                                }
                            }
                        }
                        continue;
                    }
                    for sy in cy0..cy1 {
                        let wz = vz - (((sy as f64) + 0.5) - half_h) * inv_scale_y;
                        let row = floor_to_i32(post_top_z - wz);
                        if row >= 0 && (row as usize) < post.len {
                            let raw_px = patch[post.data_start + (row as usize)];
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
                            let (shaded, shaded_idx) = shade_pixel_index(
                                raw_px as usize,
                                pal_px as usize,
                                shade_row,
                                shade_index_row,
                                bright,
                            );
                            if fast_write {
                                let dst_idx =
                                    (view.y + sy as usize) * fb_width + dst_x;
                                let (px, out_idx) = match (sprite_tranmap, sprite_raw_row) {
                                    (Some(tm), Some(rr)) => {
                                        let rr = match bright {
                                            Some(b) if b.mask[raw_px as usize] != 0 => {
                                                b.raw_row.unwrap_or(rr)
                                            }
                                            _ => rr,
                                        };
                                        boom_blend_translucent(
                                            tables,
                                            tm,
                                            rr,
                                            self.fb.palette_indices[dst_idx],
                                            pal_px,
                                        )
                                    }
                                    _ => (shaded, shaded_idx),
                                };
                                self.fb.pixels[dst_idx] = px;
                                if track_indices {
                                    self.fb.palette_indices[dst_idx] = out_idx;
                                }
                                if write_second {
                                    self.fb.pixels[dst_idx + 1] = px;
                                    if track_indices {
                                        self.fb.palette_indices[dst_idx + 1] = out_idx;
                                    }
                                }
                            } else {
                                let fallback_dest_idx = if sprite_tranmap.is_some() {
                                    tables.palette_index_fast(0)
                                } else {
                                    0
                                };
                                let (px, out_idx) = match (sprite_tranmap, sprite_raw_row) {
                                    (Some(tm), Some(rr)) => {
                                        let dst_y = view.y + sy as usize;
                                        let dst_x_px = view.x + (xu << detail_shift);
                                        let dest_idx = if dst_y < self.fb.height
                                            && dst_x_px < self.fb.width
                                        {
                                            self.fb.palette_indices
                                                [dst_y * self.fb.width + dst_x_px]
                                        } else {
                                            fallback_dest_idx
                                        };
                                        let rr = match bright {
                                            Some(b) if b.mask[raw_px as usize] != 0 => {
                                                b.raw_row.unwrap_or(rr)
                                            }
                                            _ => rr,
                                        };
                                        boom_blend_translucent(
                                            tables, tm, rr, dest_idx, pal_px,
                                        )
                                    }
                                    _ => (shaded, shaded_idx),
                                };
                                self.put_pixel(xu, sy as usize, px, out_idx);
                            }
                            sprite_writes += 1;
                        }
                    }
                }
                fuzz.colheight = col_height;
            }
            if sprite_writes > 0 {
                drawn_sprites += 1;
                sprite_writes_total += sprite_writes;
            }
        }
        *self.fuzz = fuzz;
        *self.sprite_vis = vis;
        *self.touched_sectors_scratch = touched;
        *self.line_candidates_scratch = line_candidates;
        *self.sprite_cliptop = cliptop;
        *self.sprite_clipbot = clipbot;
        *self.drawseg_grid = clip_grid;
        *self.sprite_ds_candidates = ds_candidates;
        if let Some(s) = self.stats.as_deref_mut() {
            s.things_active += active_things;
            s.things_projected += projected_things;
            s.sprites_drawn += drawn_sprites;
            s.sprite_drawseg_tests += drawseg_tests;
            s.sprite_pixels += sprite_writes_total;
        }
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
    view_colormap: usize,
    bright_mask: Option<&[u8; 256]>,
    fuzzy: bool,
    fuzz: &mut FuzzState,
) {
    let Some((patch, decoded)) = atlas.get_psprite_decoded(frame.sprite, frame.frame) else {
        return;
    };
    if patch.len() < 8 {
        return;
    }
    let width = decoded.width;
    let left_offset = decoded.left_offset;
    let top_offset = decoded.top_offset;
    if width <= 0 {
        return;
    }

    // Psprites keep the 4:3 content-derived scale on every target aspect,
    // anchored at the center of the 3D view (matching DSDA's full-screen-
    // centered weapon) so the weapon does not stretch on widescreen displays.
    // Vanilla `pspritescale = viewwidth / SCREENWIDTH` also shrinks the weapon
    // with reduced `screenblocks` 3..=9 views; the virtual view-width fraction
    // is relative to the active stage width (full target only for Hor+
    // widescreen, otherwise the 4:3-safe content width), matching
    // `view_projection` so Widescreen OFF does not shrink the weapon.
    // In the virtual 320x200 space the base is `BASEYCENTER` (100) with
    // PrBoom's high-res fix (no vanilla `+FRACUNIT/2` bias).
    let stage_w = if layout.hor_plus() {
        layout.target_width.max(1)
    } else {
        layout.content.width.max(1)
    } as f64;
    let view_scale = view.width as f64 / stage_w;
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
    let shade_row = tables.row_for_colormap(view_colormap, shade);
    let bright = if frame.fullbright {
        None
    } else {
        make_bright_lookup(tables, view_colormap, fixed_colormap, false, bright_mask)
    };

    let fuzz_cell_h = fuzz_cell_size(layout.content.height);
    let fuzz_cell_w = fuzz_cell_h.max(1usize << detail_shift);
    if fuzzy {
        // Psprites use the same PrBoom scaled-fuzz cell grid as world
        // sprites: screen-aligned cells flushed on their rightmost native
        // column and filled from that column's posts across the full cell.
        fuzz.reset_col(fuzz_cell_h);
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
                fuzz.reset_col(fuzz_cell_h);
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
                let col = floor_to_i32(virtual_x - origin_x);
                if col >= 0 && col < width {
                    let valid_col = decoded
                        .columns
                        .get(col as usize)
                        .map(|c| c.valid)
                        .unwrap_or(false);
                    if valid_col {
                        let cell_x_start = (cell_start - abs_view_x0).max(0);
                        let cell_x_end = (cell_end - abs_view_x0).min(view.width as i32);
                        if cell_x_start < cell_x_end {
                            let mut col_height = 0i32;
                            let mut drew_cell = false;
                            let posts = decoded.column_posts(col as usize).unwrap_or(&[]);
                            for post in posts {
                                let base_y =
                                    ps_sy - 100.0 - (top_offset as f64) + (post.top as f64);
                                let sy0 = pixel_index(center_y + base_y * scale_y);
                                let sy1 =
                                    pixel_index(center_y + (base_y + (post.len as f64)) * scale_y);
                                let cy0 = sy0.max(1);
                                let cy1 = sy1.min(max_y);
                                if cy0 < cy1 {
                                    col_height += cy1 - cy0;
                                    fill_fuzz_run(
                                        fb,
                                        tables,
                                        view_colormap,
                                        false,
                                        view,
                                        cell_x_start,
                                        cell_x_end,
                                        cy0,
                                        cy1,
                                        fuzz_cell_h,
                                        fuzz,
                                    );
                                    drew_cell = true;
                                }
                            }
                            if drew_cell {
                                fuzz.colheight = col_height;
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
        let col = floor_to_i32(virtual_x - origin_x);
        if col < 0 || col >= width {
            continue;
        }
        let Some(col_info) = decoded.columns.get(col as usize).copied() else {
            break;
        };
        if !col_info.valid {
            break;
        }
        let screen_x = view.x + vx;
        let mut col_height = 0i32;
        let posts = decoded.column_posts(col as usize).unwrap_or(&[]);
        for post in posts {
            let base_y = ps_sy - 100.0 - (top_offset as f64) + (post.top as f64);
            let sy0 = pixel_index(center_y + base_y * scale_y);
            let sy1 = pixel_index(center_y + (base_y + (post.len as f64)) * scale_y);
            let cy0 = sy0.max(0);
            let cy1 = sy1.min(view.height as i32);
            if cy0 < cy1 {
                col_height += cy1 - cy0;
            }
            for sy in cy0..cy1 {
                let row =
                    floor_to_i32((((sy as f64) + 0.5) - center_y) * inv_scale_y - base_y);
                if row >= 0 && (row as usize) < post.len {
                    let dst_y = view.y + (sy as usize);
                    if dst_y >= fb.height || screen_x >= fb.width {
                        continue;
                    }
                    let dst_idx = dst_y * fb.width + screen_x;
                    let raw = patch[post.data_start + (row as usize)];
                    let px = shade_pixel(raw as usize, shade_row, bright);
                    fb.pixels[dst_idx] = px;
                    if detail_shift != 0 && screen_x + 1 < fb.width {
                        fb.pixels[dst_idx + 1] = px;
                    }
                }
            }
        }
        fuzz.colheight = col_height;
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
    view_colormap: usize,
    brightmaps: Option<&crate::render::brightmaps::BrightmapSet>,
    fuzz: &mut FuzzState,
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
    let weapon_shade =
        weapon_shade_mode(tables.mode, fixed_colormap, body.extralight, sector_light);

    let fuzzy = body.invisibility_tics > 4 * 32
        || (body.invisibility_tics & 8) != 0;

    let ps_sx = frame.ps_sx;
    let ps_sy = frame.ps_sy;
    let weapon_bright_mask =
        brightmaps.and_then(|bm| bm.state_mask(body.weapons.ps_state as usize));
    let flash_bright_mask =
        brightmaps.and_then(|bm| bm.state_mask(body.weapons.flash_state as usize));

    if let Some(frame) = body.weapons.weapon_frame(&level.tables, level.level_time) {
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
            view_colormap,
            weapon_bright_mask,
            fuzzy,
            fuzz,
        );
    }
    if let Some(frame) = body.weapons.flash_frame(&level.tables) {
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
            view_colormap,
            flash_bright_mask,
            fuzzy,
            fuzz,
        );
    }
}

/// Conservative check for any Boom translucent source that can reach the
/// viewport this frame. The sprite tests mirror `draw_things`' exact active /
/// NOSECTOR / frustum pre-cull so a source that passes there always enables
/// palette-index tracking. The masked-line test mirrors `render_seg`'s
/// frustum rejection and requires a two-sided seg, since single-sided lines
/// never produce masked mids.
fn frame_has_visible_translucent_source(
    level: &Level,
    frame: &RenderFrameState,
    rmap: &RenderMap,
    vx: f64,
    vy: f64,
    cos_a: f64,
    sin_a: f64,
    frustum_slope: f64,
) -> bool {
    let in_view = |wx: f64, wy: f64| {
        let dx = wx - vx;
        let dy = wy - vy;
        let tz = dx * cos_a + dy * sin_a;
        if tz < 4.0 {
            return false;
        }
        let tx = dx * sin_a - dy * cos_a;
        tx.abs() <= tz * 4.0
    };

    for (ti, th) in level.things.iter().enumerate() {
        if (th.flags & doom_sim::info::MF_TRANSLUCENT) == 0
            || (th.flags & doom_sim::things::MF_NOSECTOR) != 0
        {
            continue;
        }
        let frame_thing = frame.thing(ti);
        let active = frame_thing.map(|t| t.active).unwrap_or(th.active);
        if !active {
            continue;
        }
        let (wx, wy) = frame_thing
            .map(|t| (t.x, t.y))
            .unwrap_or((fixed_to_f64(th.x), fixed_to_f64(th.y)));
        if in_view(wx, wy) {
            return true;
        }
    }
    for m in level.missiles.iter() {
        if m.active
            && matches!(
                m.kind,
                doom_sim::weapons::MissileKind::Plasma | doom_sim::weapons::MissileKind::Bfg
            )
            && in_view(fixed_to_f64(m.x), fixed_to_f64(m.y))
        {
            return true;
        }
    }
    for p in level.puffs.iter() {
        if p.active && in_view(fixed_to_f64(p.x), fixed_to_f64(p.y)) {
            return true;
        }
    }
    for f in level.teleport_fogs.iter() {
        let ff = frame.fog(f.origin_id);
        let active = ff.map(|x| x.active).unwrap_or(f.active);
        if !active {
            continue;
        }
        let (wx, wy) = ff
            .map(|x| (x.x, x.y))
            .unwrap_or((fixed_to_f64(f.x), fixed_to_f64(f.y)));
        if in_view(wx, wy) {
            return true;
        }
    }
    const NEAR: f64 = 0.05;
    for &seg_idx in rmap.translucent_segs.iter() {
        let seg = &rmap.segs[seg_idx];
        let dx1 = seg.x1 - vx;
        let dy1 = seg.y1 - vy;
        let dx2 = seg.x2 - vx;
        let dy2 = seg.y2 - vy;
        let tz1 = dx1 * cos_a + dy1 * sin_a;
        let tx1 = dx1 * sin_a - dy1 * cos_a;
        let tz2 = dx2 * cos_a + dy2 * sin_a;
        let tx2 = dx2 * sin_a - dy2 * cos_a;
        if tz1 < NEAR && tz2 < NEAR {
            continue;
        }
        let dl1 = tx1 + frustum_slope * tz1;
        let dl2 = tx2 + frustum_slope * tz2;
        if dl1 < 0.0 && dl2 < 0.0 {
            continue;
        }
        let dr1 = frustum_slope * tz1 - tx1;
        let dr2 = frustum_slope * tz2 - tx2;
        if dr1 < 0.0 && dr2 < 0.0 {
            continue;
        }
        return true;
    }
    false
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
    aniso_flats: bool,
    sky_projection: SkyProjection,
    brightmaps: Option<&crate::render::brightmaps::BrightmapSet>,
    stretch_sky: bool,
    mut stats: Option<&mut ViewportStats>,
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
    let profiling = stats.is_some();
    // Flat mip texels are quantized against the active gamma-baked palette,
    // so drop cached pyramids whenever gamma or the `PLAYPAL` entry changes.
    let flat_mips_palette = (tables.gamma, tables.active_palette_index());
    if renderer.flat_mips_palette != Some(flat_mips_palette) {
        renderer.flat_mips.clear();
        renderer.flat_mips_palette = Some(flat_mips_palette);
    }
    let projection = view_projection(&layout, view, detail_shift);
    // Vanilla `skyiscale = (200 << FRACBITS) / SCREENHEIGHT`:
    // one virtual sky texel per virtual y row, referenced to the 4:3
    // content height (not target H on tall/letterboxed targets).
    let sky_vscale = VIRTUAL_HEIGHT as f64 / layout.content.height.max(1) as f64;
    let fb_width = fb.width;
    let angle_rad = frame.body_angle_rad;
    let vx = frame.view_x;
    let vy = frame.view_y;
    let vz = frame.view_z;
    let cos_a = angle_rad.cos();
    let sin_a = angle_rad.sin();
    let is_boom = level.compat.contains(CompatFlags::BOOM_BASE);
    // Palette indices are only consumed by Boom translucency, which preserves
    // original palette indices across duplicate PLAYPAL RGB colors. Skip the
    // parallel index buffer for cl2-4 and for Boom frames with no translucent
    // source that can reach the viewport.
    let track_palette_indices = is_boom
        && level.boom.general_translucency
        && frame_has_visible_translucent_source(
            level,
            frame,
            rmap,
            vx,
            vy,
            cos_a,
            sin_a,
            projection.frustum_slope,
        );
    let clear_color = tables.pal_u32[0];
    let clear_idx = track_palette_indices.then(|| tables.palette_index_fast(clear_color));
    let clear_start = profiling.then(Instant::now);
    if view.x == 0 && view.width == fb_width {
        let start = view.y * fb_width;
        let end = start + view.width * view.height;
        fb.pixels[start..end].fill(clear_color);
        if let Some(clear_idx) = clear_idx {
            fb.palette_indices[start..end].fill(clear_idx);
        }
    } else {
        for vy in 0..view.height {
            let row_start = (view.y + vy) * fb_width + view.x;
            fb.pixels[row_start..row_start + view.width].fill(clear_color);
            if let Some(clear_idx) = clear_idx {
                fb.palette_indices[row_start..row_start + view.width].fill(clear_idx);
            }
        }
    }
    let clear_ns = elapsed_ns(clear_start);
    if let Some(s) = stats.as_deref_mut() {
        s.clear_ns = clear_ns;
    }
    let fixed_colormap = if body.invulnerability_tics > 4 * 32
        || (body.invulnerability_tics & 8) != 0
    {
        Some(32)
    } else if body.infrared_tics > 4 * 32
        || (body.infrared_tics & 8) != 0
    {
        Some(1)
    } else {
        None
    };
    let player_sec_idx = level
        .subsectors
        .get(level.point_in_subsector(body.x, body.y))
        .map(|s| s.sector)
        .unwrap_or(0);
    let view_heightsec = if is_boom {
        level.sectors.get(player_sec_idx).and_then(|s| s.heightsec)
    } else {
        None
    };
    let view_colormap = if is_boom {
        if let Some(hs) = view_heightsec {
            if let Some(ctrl) = level.sectors.get(hs) {
                let cm = if vz < fixed_to_f64(ctrl.floor_height) {
                    ctrl.bottommap
                } else if vz > fixed_to_f64(ctrl.ceiling_height) {
                    ctrl.topmap
                } else {
                    ctrl.midmap
                };
                let count = 1 + atlas.boom_extra_colormaps().len();
                if cm < 0 || (cm as usize) >= count {
                    0
                } else {
                    cm as usize
                }
            } else {
                0
            }
        } else {
            0
        }
    } else {
        0
    };

    let mut active_visplanes: usize = 0;
    renderer.drawsegs.clear();
    renderer.drawseg_cols.clear();
    renderer.drawseg_masked_u.clear();
    renderer.ceiling_clip.clear();
    renderer.ceiling_clip.resize(render_width, 0);
    renderer.floor_clip.clear();
    renderer.floor_clip.resize(render_width, view.height as i32);
    renderer.open_cols.clear();
    renderer.open_cols.resize((render_width + 63) / 64, u64::MAX);
    renderer.visited_sectors.clear();
    renderer.visited_sectors.resize(level.sectors.len(), false);
    renderer.visplane_hash.begin_frame();
    renderer.sector_cache.begin_frame(level.sectors.len() * 2);
    renderer.sector_plane_cache.begin_frame(level.sectors.len());
    if WALL_BATCH_PATH {
        let wall_scratch_need = view.height * 4;
        renderer.wall_batch.px.resize(wall_scratch_need, 0);
        renderer.wall_batch.idx.resize(wall_scratch_need, 0);
        renderer.wall_batch.mask.resize(view.height, 0);
        renderer.wall_batch.mask.fill(0);
    }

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
        vx,
        vy,
        vz,
        angle_rad,
        cos_a,
        sin_a,
        extralight: body.extralight,
        fixed_colormap,
        view_colormap,
        view_heightsec,
        is_boom,
        track_palette_indices,
        sky_vscale,
        sky_projection,
        focal_x_render: projection.focal_x_render,
        focal_y: projection.focal_y,
        frustum_slope: projection.frustum_slope,
        fuzz_ref_height: layout.content.height,
        ceiling_clip: &mut renderer.ceiling_clip,
        floor_clip: &mut renderer.floor_clip,
        open_cols: &mut renderer.open_cols,
        solid_cols: 0,
        visplanes: &mut renderer.visplanes,
        visplane_count: &mut active_visplanes,
        visplane_hash: &mut renderer.visplane_hash,
        plane_scratch: &mut renderer.plane_scratch,
        drawsegs: &mut renderer.drawsegs,
        drawseg_grid: &mut renderer.drawseg_grid,
        sprite_ds_candidates: &mut renderer.sprite_ds_candidates,
        drawseg_cols: &mut renderer.drawseg_cols,
        drawseg_masked_u: &mut renderer.drawseg_masked_u,
        sprite_vis: &mut renderer.sprite_vis,
        sprite_cliptop: &mut renderer.sprite_cliptop,
        sprite_clipbot: &mut renderer.sprite_clipbot,
        touched_sectors_scratch: &mut renderer.touched_sectors_scratch,
        line_candidates_scratch: &mut renderer.line_candidates_scratch,
        visited_sectors: &mut renderer.visited_sectors,
        fuzz: &mut renderer.fuzz,
        mapped_lines: &mut renderer.mapped_lines,
        flat_mips: &mut renderer.flat_mips,
        wall_batch: &mut renderer.wall_batch,
        wall_group: WallGroup::new(),
        sector_cache: &mut renderer.sector_cache,
        sector_plane_cache: &mut renderer.sector_plane_cache,
        tex_cache: TexResolveCache::new(),
        aniso_flats,
        brightmaps,
        stretch_sky,
        stats,
    };

    let bsp_start = profiling.then(Instant::now);
    if let Some(root) = rmap.nodes.len().checked_sub(1) {
        ctx.render_bsp_node(root as i32);
    } else if !rmap.subsectors.is_empty() {
        ctx.render_subsector(0);
    }
    ctx.flush_wall_group();
    let bsp_ns = elapsed_ns(bsp_start);

    let planes_start = profiling.then(Instant::now);
    ctx.draw_planes();
    let planes_ns = elapsed_ns(planes_start);

    let things_start = profiling.then(Instant::now);
    ctx.draw_things();
    let things_ns = elapsed_ns(things_start);

    let masked_start = profiling.then(Instant::now);
    ctx.draw_masked_segs();
    let masked_ns = elapsed_ns(masked_start);

    let psprites_start = profiling.then(Instant::now);
    let ctx_brightmaps = ctx.brightmaps;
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
        view_colormap,
        ctx_brightmaps,
        ctx.fuzz,
    );
    let psprites_ns = elapsed_ns(psprites_start);

    let visplane_count = *ctx.visplane_count;
    let drawsegs_len = ctx.drawsegs.len() as u64;
    let solid_columns = ctx.solid_cols as u64;
    if let Some(s) = ctx.stats.as_deref_mut() {
        s.bsp_ns = bsp_ns;
        s.planes_ns = planes_ns;
        s.things_ns = things_ns;
        s.masked_ns = masked_ns;
        s.psprites_ns = psprites_ns;
        s.visplanes = visplane_count as u64;
        s.drawsegs = drawsegs_len;
        s.solid_columns = solid_columns;
    }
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
    fn boom_heightsec_clip_math_matches_reference_rules() {
        // Fake floor below the view and above the sprite, with the player in
        // or above the fake sector: ordinary top clip is `h + 1`.
        assert_eq!(
            boom_heightsec_clip_math(
                64.0, 128.0, None, None, 0.0, 128.0, 1.0, 32.0, 100.0, 200
            ),
            (Some(69), None)
        );
        // Player below the fake floor targets the bottom clip instead.
        assert_eq!(
            boom_heightsec_clip_math(
                64.0, 128.0, Some(31.0), None, 0.0, 128.0, 1.0, 32.0, 100.0, 200
            ),
            (None, Some(68))
        );
        // `limit <= 0` forces the bottom-clip branch even without a player
        // sector, matching Boom's `limit <= 0` condition.
        assert_eq!(
            boom_heightsec_clip_math(
                32.0, 128.0, None, None, 0.0, 128.0, 1.0, 32.0, 100.0, 200
            ),
            (None, Some(100))
        );

        // Fake ceiling above the sprite: ordinary top clip, or bottom clip
        // when the player is at/above the fake ceiling.
        assert_eq!(
            boom_heightsec_clip_math(
                0.0, 96.0, None, None, 0.0, 128.0, 1.0, 32.0, 100.0, 200
            ),
            (Some(37), None)
        );
        assert_eq!(
            boom_heightsec_clip_math(
                0.0, 96.0, None, Some(32.0), 0.0, 128.0, 1.0, 32.0, 100.0, 200
            ),
            (None, Some(36))
        );

        // Both fake floor and fake ceiling can contribute: the floor gives a
        // bottom bound and the ceiling a top bound.
        assert_eq!(
            boom_heightsec_clip_math(
                64.0, 128.0, Some(31.0), Some(40.0), 0.0, 200.0, 1.0, 32.0, 100.0, 200
            ),
            (Some(5), Some(68))
        );
        // Same-edge merges use max for top (floor 85, ceiling 53 -> 85) and
        // min for bottom (floor 68, ceiling 4 -> 4).
        assert_eq!(
            boom_heightsec_clip_math(
                64.0, 128.0, None, None, 0.0, 200.0, 0.5, 32.0, 100.0, 200
            ),
            (Some(85), None)
        );
        assert_eq!(
            boom_heightsec_clip_math(
                64.0, 128.0, Some(31.0), Some(32.0), 0.0, 200.0, 1.0, 32.0, 100.0, 200
            ),
            (None, Some(4))
        );

        // Out-of-view projected bounds are ignored exactly like the
        // `h_raw >= 0` and `h < view_h` guards.
        assert_eq!(
            boom_heightsec_clip_math(
                516.0, 0.0, None, None, 0.0, 0.0, 1.0, 32.0, 100.0, 200
            ),
            (None, None)
        );
        assert_eq!(
            boom_heightsec_clip_math(
                1.0, 0.0, None, None, 0.0, 0.0, 1.0, 32.0, 100.0, 50
            ),
            (None, None)
        );
    }

    #[test]
    fn masked_columns_are_consumed_once() {
        let mut mask = [12i32, MASKED_COL_DRAWN, -5];
        assert_eq!(take_masked_u(&mut mask, 0), Some(12));
        assert_eq!(mask[0], MASKED_COL_DRAWN);
        assert_eq!(take_masked_u(&mut mask, 0), None);
        assert_eq!(take_masked_u(&mut mask, 1), None);
        assert_eq!(take_masked_u(&mut mask, 2), Some(-5));
        assert_eq!(take_masked_u(&mut mask, 2), None);
        assert_eq!(mask, [MASKED_COL_DRAWN; 3]);
    }

    #[test]
    fn wall_group_writer_matches_direct_column_order() {
        let identity: Vec<u8> = (0..33 * 256).map(|i| (i % 256) as u8).collect();
        let tables = test_color_tables(&identity);
        let row = &tables.pal_u32;
        let index_row = &IDENTITY_INDEX_ROW;
        let mut fb = Framebuffer::new(16, 14);
        fb.pixels.fill(0xDEAD_BEEF);
        fb.palette_indices.fill(0xEE);
        let mut expected_pixels = fb.pixels.clone();
        let mut expected_indices = fb.palette_indices.clone();
        let view_y = 1usize;
        let half_h = 6.0f64;
        let vz = 42.0f64;

        let pow2_tex = WallTexture {
            width: 2,
            height: 4,
            columns: vec![10, 20, 30, 40, 110, 120, 130, 140],
            opaque: vec![true; 8],
            opaque_spans: Vec::new(),
            column_span_offsets: Vec::new(),
        };
        let wrap_tex = WallTexture {
            width: 1,
            height: 3,
            columns: vec![50, 150, 250],
            opaque: vec![true; 3],
            opaque_spans: Vec::new(),
            column_span_offsets: Vec::new(),
        };
        let pow2_col = &pow2_tex.columns[pow2_tex.height..2 * pow2_tex.height];
        let wrap_col = &wrap_tex.columns[..wrap_tex.height];
        let entries = [
            WallColDraw {
                dst_col: 0,
                y0: 0,
                y1: 7,
                inv_focal: 0.75,
                v_anchor: 12.25,
                col: pow2_col,
                height: pow2_tex.height,
                pow2: true,
                row,
                index_row,
                bright: None,
            },
            // Overlapping lower tier in the same column: must retain entry
            // order for rows where both tiers write.
            WallColDraw {
                dst_col: 0,
                y0: 5,
                y1: 11,
                inv_focal: 1.3,
                v_anchor: 2.5,
                col: wrap_col,
                height: wrap_tex.height,
                pow2: false,
                row,
                index_row,
                bright: None,
            },
            // Max y is 11 so the final partial block starts at row 8; entries
            // ending before row 8 (like `dst_col: 2` below) must be skipped
            // instead of overwriting rows 8..11 with a negative slice length.
            WallColDraw {
                dst_col: 1,
                y0: 1,
                y1: 11,
                inv_focal: 0.5,
                v_anchor: 8.0,
                col: wrap_col,
                height: wrap_tex.height,
                pow2: false,
                row,
                index_row,
                bright: None,
            },
            WallColDraw {
                dst_col: 2,
                y0: 2,
                y1: 6,
                inv_focal: 2.0,
                v_anchor: 3.0,
                col: &MISSING_WALL_COL,
                height: 1,
                pow2: true,
                row,
                index_row,
                bright: None,
            },
        ];
        let start_dst_x = 3usize;
        let fb_width = fb.width;
        draw_wall_group_entries::<false, true, false>(
            &entries,
            entries.len(),
            start_dst_x,
            view_y,
            fb_width,
            fb.pixels.as_mut_ptr(),
            fb.palette_indices.as_mut_ptr(),
            vz,
            half_h,
        );

        for e in &entries {
            let x = start_dst_x + e.dst_col;
            for y in e.y0..e.y1 {
                let z = (y as f64) + 0.5 - half_h;
                let world_z = vz - z * e.inv_focal;
                let v = floor_to_i32(e.v_anchor - world_z);
                let ty = if e.pow2 {
                    ((v as u32) as usize) & (e.height - 1)
                } else {
                    wrap_texture_v(v, e.height)
                };
                let src = e.col[ty] as usize;
                let dst = (view_y + y as usize) * fb_width + x;
                expected_pixels[dst] = e.row[src];
                expected_indices[dst] = e.index_row[src];
            }
        }
        assert_eq!(fb.pixels, expected_pixels);
        assert_eq!(fb.palette_indices, expected_indices);
    }

    #[test]
    fn masked_span_bound_estimates_match_exact_binary_search() {
        let check = |target: i32,
                     y_min: i32,
                     y_max: i32,
                     v_anchor: f64,
                     vz: f64,
                     inv_focal: f64,
                     half_h: f64,
                     scale_y: f64| {
            if y_min >= y_max {
                return;
            }
            let base_v = v_anchor - vz;
            let est = masked_span_bound_y(
                target, y_min, y_max, v_anchor, vz, inv_focal, half_h, base_v, scale_y,
            );
            let exact =
                masked_span_bound_y_binary(target, y_min, y_max, v_anchor, vz, inv_focal, half_h);
            assert_eq!(
                est, exact,
                "target={target} y={y_min}..{y_max} v_anchor={v_anchor} vz={vz} \
                 inv_focal={inv_focal} half_h={half_h} scale_y={scale_y}"
            );
        };

        // Boundary-heavy grid: targets straddle sampled texel rows.
        for &half_h in &[84.0_f64, 453.5, 540.0] {
            let y_max = (half_h * 2.0) as i32;
            for &inv_focal in &[
                -0.1_f64, 0.0, 1.0e-6, 1.0e-3, 0.01, 0.1, 0.5, 1.0, 3.7, 50.0,
            ] {
                // Mirror the per-column `scale_y = focal_y / dist` relation.
                let scale_y = if inv_focal == 0.0 {
                    f64::INFINITY
                } else {
                    1.0 / inv_focal
                };
                for &v_anchor in &[-1000.0_f64, -0.5, 0.0, 0.5, 123.25, 10000.0] {
                    for &vz in &[-500.0_f64, 0.0, 137.5, 3000.0] {
                        for &y_probe in &[0, 1, y_max / 4, y_max / 2, y_max - 2, y_max - 1] {
                            if y_probe >= y_max {
                                continue;
                            }
                            let v =
                                masked_span_row_v(y_probe, v_anchor, vz, inv_focal, half_h);
                            for target in [v - 2, v - 1, v, v + 1, v + 2] {
                                let y_min = (y_probe / 2).min(y_max - 1);
                                check(
                                    target, y_min, y_max, v_anchor, vz, inv_focal, half_h,
                                    scale_y,
                                );
                                check(
                                    target, 0, y_max, v_anchor, vz, inv_focal, half_h, scale_y,
                                );
                                if y_probe > 0 {
                                    check(
                                        target,
                                        y_probe - 1,
                                        y_max,
                                        v_anchor,
                                        vz,
                                        inv_focal,
                                        half_h,
                                        scale_y,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        // Deterministic randomized coverage over typical renderer scales.
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 11) as f64) / ((1u64 << 53) as f64)
        };
        let targets = [
            0, 1, 2, 7, 31, 63, 64, 127, 128, 255, 256, 511, 1023, 4095, 65535,
        ];
        for case in 0..20_000usize {
            let half_h = [84.0, 453.5, 540.0, 540.5][case & 3];
            let y_max = (half_h * 2.0) as i32;
            let y_min = ((next() * y_max as f64) as i32).min(y_max - 1);
            let target = targets[(next() * targets.len() as f64) as usize % targets.len()];
            let inv_focal = match case % 6 {
                0 => 0.0,
                1 => -0.25,
                2 => 1.0e-5 + next() * 1.0e-4,
                3 => 0.001 + next() * 0.05,
                4 => 0.05 + next() * 1.0,
                _ => 1.0 + next() * 40.0,
            };
            let v_anchor = (next() * 2.0 - 1.0) * 10_000.0;
            let vz = (next() * 2.0 - 1.0) * 5_000.0;
            let scale_y = if inv_focal == 0.0 {
                f64::INFINITY
            } else {
                1.0 / inv_focal
            };
            check(
                target, y_min, y_max, v_anchor, vz, inv_focal, half_h, scale_y,
            );
            if case % 16 == 0 {
                // Deliberately inaccurate estimates must still validate or
                // fall back to the exact binary search.
                check(
                    target,
                    y_min,
                    y_max,
                    v_anchor,
                    vz,
                    inv_focal,
                    half_h,
                    scale_y * 1.01 + 1.0e-7,
                );
                check(
                    target,
                    y_min,
                    y_max,
                    v_anchor,
                    vz,
                    inv_focal,
                    half_h,
                    scale_y * 0.99 - 1.0e-7,
                );
            }
        }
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
    fn quantized_lighting_modes_match_nugget_tables() {
        // Wall/sprite lighting: sector 128 -> Vanilla/Smooth startmap 28,
        // True-Color startmap 224. At 100 map units the quantized scale index
        // is 25 (shift 12) or 204 (shift 9), then `level = startmap - index/2`.
        assert_eq!(
            scalelight_shade_mode(LightingMode::Vanilla, None, 0, 128, 100.0, 0),
            ShadeRow::Fixed(16)
        );
        assert_eq!(
            scalelight_shade_mode(LightingMode::Smooth, None, 0, 128, 100.0, 0),
            ShadeRow::Fixed(16)
        );
        assert_eq!(
            scalelight_shade_mode(LightingMode::TrueColor, None, 0, 128, 100.0, 0),
            ShadeRow::Smooth(122)
        );
        // Vanilla (shift 4) vs Smooth (shift 3) lightnum quantization.
        assert_eq!(
            scalelight_shade_mode(LightingMode::Vanilla, None, 0, 135, 100.0, 0),
            ShadeRow::Fixed(16)
        );
        // 135 >> 3 = 16 -> same as 128 in Smooth; use 133 (>>3=16, >>4=8)
        // vs a boundary where they differ: 127 >> 4 = 7 (startmap 32,
        // level 20), 127 >> 3 = 15 (startmap 30, level 18).
        assert_eq!(
            scalelight_shade_mode(LightingMode::Vanilla, None, 0, 127, 100.0, 0),
            ShadeRow::Fixed(20)
        );
        assert_eq!(
            scalelight_shade_mode(LightingMode::Smooth, None, 0, 127, 100.0, 0),
            ShadeRow::Fixed(18)
        );
        // Extralight and fake contrast are scaled by LIGHTBRIGHT in the raw
        // light index: Vanilla 112>>4=7, +2 extra, +1 contrast -> 10,
        // startmap 20, index 12 at dist 200 -> level 14.
        assert_eq!(
            scalelight_shade_mode(LightingMode::Vanilla, None, 2, 112, 200.0, 1),
            ShadeRow::Fixed(14)
        );
        // True-Color: 112 + 2*16 + 1*16 = 160, startmap 160, index 102 at
        // dist 200 -> level 109.
        assert_eq!(
            scalelight_shade_mode(LightingMode::TrueColor, None, 2, 112, 200.0, 1),
            ShadeRow::Smooth(109)
        );

        // Plane z-light: Vanilla j = 240/16 = 15, scale 160/16 = 10 -> 5;
        // startmap 28 -> exact row 23.
        assert_eq!(
            zlight_shade_mode(LightingMode::Vanilla, None, 0, 128, 240.0),
            ShadeRow::Fixed(23)
        );
        assert_eq!(
            zlight_shade_mode(LightingMode::Smooth, None, 0, 128, 240.0),
            ShadeRow::Fixed(23)
        );
        assert_eq!(
            zlight_shade_mode(LightingMode::TrueColor, None, 0, 128, 240.0),
            ShadeRow::Smooth(182)
        );
        // Distant planes clamp: Vanilla j=127, scale>>12=1, /2=0 -> row 28.
        assert_eq!(
            zlight_shade_mode(LightingMode::Vanilla, None, 0, 128, 4096.0),
            ShadeRow::Fixed(28)
        );
        assert_eq!(
            zlight_shade_mode(LightingMode::Vanilla, None, 0, 128, 0.0),
            ShadeRow::Fixed(0)
        );

        // Psprites use scale index MAXLIGHTSCALE-1.
        assert_eq!(
            weapon_shade_mode(LightingMode::Vanilla, None, 0, 128),
            ShadeRow::Fixed(5)
        );
        assert_eq!(
            weapon_shade_mode(LightingMode::Smooth, None, 0, 128),
            ShadeRow::Fixed(5)
        );
        assert_eq!(
            weapon_shade_mode(LightingMode::TrueColor, None, 0, 128),
            ShadeRow::Smooth(33)
        );

        // Fixed colormaps bypass every mode.
        for mode in [
            LightingMode::Vanilla,
            LightingMode::Smooth,
            LightingMode::Interpolated,
            LightingMode::TrueColor,
        ] {
            assert_eq!(
                scalelight_shade_mode(mode, Some(32), 4, 0, 1.0, 3),
                ShadeRow::Invulnerable
            );
            assert_eq!(
                scalelight_shade_mode(mode, Some(1), 4, 0, 1.0, 3),
                ShadeRow::Fixed(1)
            );
            assert_eq!(
                zlight_shade_mode(mode, Some(1), 0, 0, 0.0),
                ShadeRow::Fixed(1)
            );
            assert_eq!(
                weapon_shade_mode(mode, Some(32), 0, 128),
                ShadeRow::Invulnerable
            );
        }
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

        let mut fuzz = FuzzState {
            pos: 3,
            colheight: 25,
        };
        fuzz.reset_col(1);
        assert_eq!(fuzz.pos, 28);
        fuzz.colheight = 10;
        fuzz.reset_col(4);
        assert_eq!(fuzz.pos, 30);
        fuzz.colheight = 0;
        fuzz.reset_col(4);
        assert_eq!(fuzz.pos, 30);
        fuzz.colheight = 300;
        fuzz.reset_col(0); // max(1) guard
        assert_eq!(fuzz.pos, 30);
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
        let mut fuzz = FuzzState::default();
        fill_fuzz_run(&mut fb, &tables, 0, false, view, -4, 40, -2, 30, 4, &mut fuzz);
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
        assert_eq!(fuzz.pos, 5);

        // Deterministic cell contents: sample at cell start, Ã‚Â±1 row offset.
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
        let mut fuzz = FuzzState::default();
        // Cell 1 samples row 4 at x 10 before any writes; cell 2 samples row 3
        // at x 10 after cell 1 has written its shaded sample across that row.
        let original_row4_x10 = fb2.pixels[4 * 40 + 10];
        let expected1 = tables.fuzz_shade(original_row4_x10);
        let expected2 = tables.fuzz_shade(expected1);
        fill_fuzz_run(&mut fb2, &tables, 0, false, view2, 10, 12, 3, 5, 2, &mut fuzz);
        assert_eq!(fuzz.pos, 2);
        assert_eq!(fb2.pixels[3 * 40 + 10], expected1);
        assert_eq!(fb2.pixels[3 * 40 + 11], expected1);
        assert_eq!(fb2.pixels[4 * 40 + 10], expected2);
        assert_eq!(fb2.pixels[4 * 40 + 11], expected2);
        assert_eq!(fb2.pixels[3 * 40 + 9], pal_u32[12]);
        assert_eq!(fb2.pixels[3 * 40 + 12], pal_u32[15]);
    }

    #[test]
    fn sky_transfer_offsets_flip_and_vertical_anchor_match_math() {
        let tau = std::f64::consts::TAU;
        assert!(sky_texture_offset_rad(0.0).abs() < 1e-12);
        assert!((sky_texture_offset_rad(16384.0) - tau / 4.0).abs() < 1e-12);
        assert!((sky_texture_offset_rad(-65536.0) + tau).abs() < 1e-12);

        let centery = 50.0;
        let vscale = 2.0;
        assert_eq!(sky_texture_row(49, centery, vscale, 100.0), 99);
        assert_eq!(sky_texture_row(50, centery, vscale, 100.0), 101);
        assert_eq!(sky_texture_row(50, centery, vscale, -28.0), -27);

        let mut ps = PlaneScratch::default();
        ps.prepare_sky_cols(
            1,
            0.5,
            1.0,
            tau / 1024.0,
            tau * 0.25,
            1024,
            Some(false),
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![256]);
        ps.prepare_sky_cols(
            1,
            0.5,
            1.0,
            tau / 1024.0,
            tau * 0.25,
            1024,
            Some(true),
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![767]);
        ps.prepare_sky_cols(
            1,
            0.5,
            1.0,
            tau / 1024.0,
            tau * 0.25,
            256,
            Some(true),
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![255]);
        ps.prepare_sky_cols(
            1,
            0.5,
            1.0,
            tau / 1024.0,
            tau * 0.25,
            300,
            Some(true),
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![167]);
        ps.prepare_sky_cols(
            1,
            0.5,
            1.0,
            tau / 1024.0,
            sky_texture_offset_rad(16384.0),
            1024,
            Some(false),
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![256]);
        ps.prepare_sky_cols(
            1,
            0.5,
            1.0,
            tau / 1024.0,
            -tau / 1024.0,
            300,
            None,
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![299]);
        ps.prepare_sky_cols(
            1,
            0.5,
            1.0,
            tau / 1024.0,
            -tau / 1024.0,
            300,
            Some(false),
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![123]);
    }

    #[test]
    fn stretch_short_sky_matches_nugget_formula() {
        // Disabled is an exact identity.
        assert_eq!(stretch_short_sky(128.0, 100.0, 1.0, false), (100.0, 1.0));

        // 128-row default sky: mid 100 -> (100-128)%128 = -28; top = 100;
        // target 200 gives height_target = 228.
        let (mid, scaley) = stretch_short_sky(128.0, 100.0, 1.0, true);
        assert!((mid - (-28.0 * 128.0 / 228.0)).abs() < 1e-12);
        assert!((scaley - 128.0 / 228.0).abs() < 1e-12);
        let height_target = 200.0 + 28.0;
        assert!((mid - (-28.0 * 128.0 / height_target)).abs() < 1e-12);

        // Transfer sky orig_mid = -28 (plus row offset encoded by caller):
        // no normalization for non-positive mid; top = 128 - 28 = 100.
        let (tmid, tscaley) = stretch_short_sky(128.0, -28.0, 1.0, true);
        assert!((tmid - (-28.0 * 128.0 / 228.0)).abs() < 1e-12);
        assert!((tscaley - 128.0 / 228.0).abs() < 1e-12);

        // A 200-row sky maps mid 100 -> (100-200)%200 = -100; top = 100;
        // height_target = 300.
        let (mid200, scaley200) = stretch_short_sky(200.0, 100.0, 1.0, true);
        assert!((mid200 - (-100.0 * 200.0 / 300.0)).abs() < 1e-12);
        assert!((scaley200 - 200.0 / 300.0).abs() < 1e-12);

        // Skies shorter than 100 rows or whose top is below 100 are left
        // alone (assumed to loop visibly).
        assert_eq!(stretch_short_sky(64.0, 100.0, 1.0, true), (100.0, 1.0));
        assert_eq!(stretch_short_sky(128.0, -40.0, 1.0, true), (-40.0, 1.0));

        // Existing original vscale is multiplied, not replaced. A 256-row
        // texture at orig_scaley 2 has an unscaled height of 128 rows.
        let (_, scaled) = stretch_short_sky(256.0, 100.0, 2.0, true);
        assert!((scaled - 2.0 * 128.0 / 228.0).abs() < 1e-12);

        // Stretched rows move through the same sky row math (the +0.5 sample
        // offset is multiplied by the effective vscale).
        let row = sky_texture_row(50, 50.0, scaley, mid);
        assert_eq!(row, floor_to_i32(mid + 0.5 * scaley));
    }

    #[test]
    fn sky_cylindrical_projection_matches_tangent_and_edge_stretch() {
        let tau = std::f64::consts::TAU;
        let mut ps = PlaneScratch::default();
        ps.prepare_sky_cols(
            4,
            2.0,
            2.0,
            tau / 16.0,
            0.0,
            1024,
            Some(false),
            SkyProjection::Cylindrical,
        );
        assert_eq!(ps.sky_col, vec![104, 39, 984, 919]);
        assert!((ps.sky_vfactor[0] - 0.8).abs() < 1e-12);
        assert!((ps.sky_vfactor[1] - 1.0 / 1.0625f64.sqrt()).abs() < 1e-12);
        assert!((ps.sky_vfactor[2] - ps.sky_vfactor[1]).abs() < 1e-12);
        assert!((ps.sky_vfactor[3] - 0.8).abs() < 1e-12);

        // Vanilla keeps the same tangent columns but no vertical edge factor.
        ps.prepare_sky_cols(
            4,
            2.0,
            2.0,
            tau / 16.0,
            0.0,
            1024,
            Some(false),
            SkyProjection::Vanilla,
        );
        assert_eq!(ps.sky_col, vec![104, 39, 984, 919]);
        assert_eq!(ps.sky_vfactor, vec![1.0; 4]);

        // Vertical rows stretch toward the edges: at the same screen row the
        // edge column maps to a smaller vertical texel delta than the center.
        let delta = (((100usize as f64) + 0.5) - 50.0) * 0.2;
        assert_eq!(sky_row_at_delta(delta, 100.0, 1.0), 110);
        assert_eq!(sky_row_at_delta(delta, 100.0, 0.8), 108);
    }

    #[test]
    fn sky_columns_use_linear_projection_without_edge_stretch() {
        let tau = std::f64::consts::TAU;
        let mut ps = PlaneScratch::default();
        // 4:3 view: 4 columns across a 90-degree span, so each column steps
        // by the same 64/1024 of a turn at angle zero.
        ps.prepare_sky_cols(
            4,
            2.0,
            1.0,
            tau / 16.0,
            0.0,
            1024,
            Some(false),
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![96, 32, 992, 928]);
        ps.prepare_sky_cols(
            4,
            2.0,
            1.0,
            tau / 16.0,
            0.0,
            1024,
            None,
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![96, 32, 992, 928]);
        assert_eq!(ps.sky_vfactor, vec![1.0; 4]);

        // 16:9 (Hor+) widens the column count at the same focal length; the
        // per-column angular step must stay constant rather than compressing
        // texture detail toward the screen edges.
        ps.prepare_sky_cols(
            6,
            3.0,
            1.0,
            tau / 16.0,
            0.0,
            1024,
            Some(false),
            SkyProjection::Linear,
        );
        assert_eq!(ps.sky_col, vec![160, 96, 32, 992, 928, 864]);
    }

    #[test]
    fn sky_column_step_matches_vertical_texel_pitch() {
        let tau = std::f64::consts::TAU;
        // 1080-row 4:3 stage: one vertical sky row spans 1080 / 200 = 5.4 px,
        // so one 1024-column sky step must also span 5.4 native pixels.
        let vscale = 200.0 / 1080.0;
        let step = sky_column_angle_step(vscale, 0);
        let px_per_texel = (tau / 1024.0) / step;
        assert!((px_per_texel - 5.4).abs() < 1e-12);
        let low_detail_step = sky_column_angle_step(vscale, 1);
        assert!((low_detail_step - step * 2.0).abs() < 1e-12);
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
        let mut fuzz = FuzzState::default();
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
            0,
            None,
            false,
            &mut fuzz,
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
        let mut fuzz = FuzzState::default();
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
            0,
            None,
            false,
            &mut fuzz,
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
        let mut fuzz = FuzzState::default();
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
            0,
            None,
            false,
            &mut fuzz,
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
    fn psprite_widescreen_off_keeps_4x3_content_scale() {
        let sprite = *b"WEAP";
        let frame = 0u8;
        let identity: Vec<u8> = (0..33 * 256).map(|i| (i % 256) as u8).collect();
        let tables = test_color_tables(&identity);
        let mut atlas = TextureAtlas::test_atlas(identity);
        let patch = test_solid_patch(2, 2, 0, 0, 7);
        atlas.insert_psprite_for_test(sprite, frame, patch);

        // 16:9 target with Widescreen OFF: the 3D stage is the centered 4:3
        // content (1440 wide), so a full-view psprite must keep the 4:3
        // content scale (4.5x5.4) instead of shrinking by 1440/1920.
        let mut fb = Framebuffer::with_size_and_widescreen(1920, 1080, false);
        let layout = fb.layout();
        assert_eq!(layout.content.x, 240);
        assert_eq!(layout.content.width, 1440);
        let view = ViewRect::from_layout(layout, 11);
        assert_eq!((view.x, view.width), (240, 1440));
        let mut fuzz = FuzzState::default();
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
            100.0,
            100.0,
            ShadeRow::Fixed(0),
            None,
            0,
            None,
            false,
            &mut fuzz,
        );
        let mut lit = Vec::new();
        for y in 0..1080 {
            for x in 0..1920 {
                if fb.pixels[y * 1920 + x] == tables.pal_u32[7] {
                    lit.push((x, y));
                }
            }
        }
        assert!(!lit.is_empty());
        let min_x = lit.iter().map(|p| p.0).min().unwrap();
        let max_x = lit.iter().map(|p| p.0).max().unwrap();
        let min_y = lit.iter().map(|p| p.1).min().unwrap();
        let max_y = lit.iter().map(|p| p.1).max().unwrap();
        // Same 4:3 content scale and absolute center as Widescreen ON:
        // left edge = 720 + (100 - 160) * 4.5 = 450 local (+240 = 690),
        // width 2 * 4.5 = 9 px; top at center 540, height 10.8 -> [540, 551).
        assert_eq!((min_x, max_x), (690, 698));
        assert_eq!((min_y, max_y), (540, 550));

        // Reduced screenblocks (7): the view-width fraction must be relative
        // to the 4:3 content stage (224/320 = 0.7), not to the 1920 target.
        let mut small_fb = Framebuffer::with_size_and_widescreen(1920, 1080, false);
        let small_view = ViewRect::from_layout(layout, 7);
        assert_eq!((small_view.x, small_view.y), (456, 151));
        assert_eq!((small_view.width, small_view.height), (1008, 605));
        let mut fuzz = FuzzState::default();
        draw_psprite(
            &mut small_fb,
            &tables,
            &atlas,
            layout,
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
            0,
            None,
            false,
            &mut fuzz,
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
        assert_eq!((min_x, max_x), (771, 776));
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

    #[test]
    fn line_broadphase_candidates_match_full_scan_exactly() {
        use doom_wad::map::{MapLinedef, MapSidedef, MapVertex, NO_INDEX};
        let verts = vec![
            MapVertex::from_map_units(-300, -200),
            MapVertex::from_map_units(700, -200),
            MapVertex::from_map_units(-300, 100),
            MapVertex::from_map_units(700, 100),
            MapVertex::from_map_units(50, 50),
            MapVertex::from_map_units(60, 50),
            MapVertex::from_map_units(300, -200),
            MapVertex::from_map_units(300, 300),
            MapVertex::from_map_units(200, 200),
            MapVertex::from_map_units(250, 250),
        ];
        let side = MapSidedef {
            texture_offset: 0,
            row_offset: 0,
            top_texture: [0; 8],
            bottom_texture: [0; 8],
            mid_texture: [0; 8],
            sector: 0,
        };
        let line = |v1: u16, v2: u16, sidenum: [u16; 2]| MapLinedef {
            v1,
            v2,
            flags: 0,
            special: 0,
            tag: 0,
            sidenum,
        };
        let lumps = MapLumps {
            things: Vec::new(),
            linedefs: vec![
                line(0, 1, [0, NO_INDEX]),
                line(2, 3, [0, NO_INDEX]),
                line(4, 5, [0, NO_INDEX]),
                line(3, 0, [0, 0]),
                line(6, 7, [0, 0]),
                line(8, 9, [0, NO_INDEX]),
                line(4, 5, [NO_INDEX, NO_INDEX]),
            ],
            sidedefs: vec![side],
            blockmap_vertexes: verts.clone(),
            vertexes: verts,
            segs: Vec::new(),
            subsectors: Vec::new(),
            nodes: Vec::new(),
            sectors: Vec::new(),
            reject: Vec::new(),
            blockmap: Vec::new(),
        };
        let broadphase = LineBroadphase::build(&lumps).expect("non-empty lines");
        let queries = [
            (-300.0, -200.0, 0.0),
            (-100.0, -100.0, 50.0),
            (0.0, 0.0, 10.0),
            (50.0, 50.0, 1.0),
            (55.0, 50.0, 20.0),
            (300.0, 300.0, 25.0),
            (700.0, 100.0, 5.0),
            (250.0, 250.0, 120.0),
            (1000.0, 1000.0, 10.0),
            (0.0, 0.0, 1000.0),
            (255.5, 100.0, 1.0),
            (256.0, 0.0, 0.5),
            (-3000.0, -3000.0, 5.0),
        ];
        for (cx, cy, r) in queries {
            let (minx, maxx, miny, maxy) = (cx - r, cx + r, cy - r, cy + r);
            let mut candidates = Vec::new();
            broadphase.candidates(minx, miny, maxx, maxy, &mut candidates);
            assert!(
                candidates.windows(2).all(|w| w[0] < w[1]),
                "candidates must be sorted and deduplicated: {candidates:?}"
            );
            let mut expected = Vec::new();
            for (idx, ld) in lumps.linedefs.iter().enumerate() {
                if ld.sidenum[0] == NO_INDEX
                    || (ld.sidenum[0] as usize) >= lumps.sidedefs.len()
                {
                    continue;
                }
                let Some(v1) = lumps.vertexes.get(ld.v1 as usize) else {
                    continue;
                };
                let Some(v2) = lumps.vertexes.get(ld.v2 as usize) else {
                    continue;
                };
                if segment_intersects_aabb(
                    map_fixed_to_f64(v1.x),
                    map_fixed_to_f64(v1.y),
                    map_fixed_to_f64(v2.x),
                    map_fixed_to_f64(v2.y),
                    minx,
                    miny,
                    maxx,
                    maxy,
                ) {
                    expected.push(idx);
                }
            }
            let mut filtered = Vec::new();
            for &idx in &candidates {
                let ld = &lumps.linedefs[idx];
                if ld.sidenum[0] == NO_INDEX
                    || (ld.sidenum[0] as usize) >= lumps.sidedefs.len()
                {
                    continue;
                }
                let v1 = &lumps.vertexes[ld.v1 as usize];
                let v2 = &lumps.vertexes[ld.v2 as usize];
                if segment_intersects_aabb(
                    map_fixed_to_f64(v1.x),
                    map_fixed_to_f64(v1.y),
                    map_fixed_to_f64(v2.x),
                    map_fixed_to_f64(v2.y),
                    minx,
                    miny,
                    maxx,
                    maxy,
                ) {
                    filtered.push(idx);
                }
            }
            assert_eq!(
                filtered, expected,
                "broadphase mismatch for query ({cx},{cy}) r={r}"
            );
        }
    }

    #[test]
    fn view_border_for_viewport_matches_full_draw_outside_view_rect() {
        let mut stack = WadStack::new();
        stack.add_single_lump("BRDR_T", test_solid_patch(8, 3, 0, -5, 10));
        stack.add_single_lump("BRDR_B", test_solid_patch(8, 3, 0, 0, 11));
        stack.add_single_lump("BRDR_L", test_solid_patch(3, 8, -5, 0, 12));
        stack.add_single_lump("BRDR_R", test_solid_patch(3, 8, 0, 0, 13));
        stack.add_single_lump("BRDR_TL", test_solid_patch(3, 3, -5, -5, 14));
        stack.add_single_lump("BRDR_TR", test_solid_patch(3, 3, 0, -5, 15));
        stack.add_single_lump("BRDR_BL", test_solid_patch(3, 3, -5, 0, 16));
        stack.add_single_lump("BRDR_BR", test_solid_patch(3, 3, 0, 0, 18));
        let flat = [17u8; 4096];
        let mut border = ViewBorder::load(&stack, Some(flat));
        let identity: Vec<u8> = (0..33 * 256).map(|i| (i % 256) as u8).collect();
        let tables = test_color_tables(&identity);
        let pal_u32 = &tables.pal_u32;
        let sentinel = 0x00CAFEB0u32;
        let clear = 0x0012_3456u32;
        for (w, h, screenblocks) in [
            (640usize, 480usize, 8u8),
            (1920, 1080, 8),
            (1920, 1080, 3),
            (2560, 1080, 7),
        ] {
            let layout = FrameLayout::new(w, h);
            let mut full = Framebuffer::new(w, h);
            let mut view_only = Framebuffer::new(w, h);
            full.pixels.fill(sentinel);
            view_only.pixels.fill(sentinel);
            border.draw(&mut full, pal_u32, screenblocks);
            border.draw_for_viewport(&mut view_only, pal_u32, screenblocks);
            let view = ViewRect::from_layout(layout, screenblocks);
            for y in 0..h {
                for x in 0..w {
                    let inside = x >= view.x
                        && x < view.x + view.width
                        && y >= view.y
                        && y < view.y + view.height;
                    if !inside {
                        assert_eq!(
                            full.pixels[y * w + x],
                            view_only.pixels[y * w + x],
                            "outside view rect mismatch at {w}x{h} sb={screenblocks} ({x},{y})"
                        );
                    }
                }
            }
            // Second call exercises the cache-hit strip copy. It must restore
            // the exact outside-view pixels while leaving the view rect alone.
            let mut cached = Framebuffer::new(w, h);
            cached.pixels.fill(sentinel);
            border.draw_for_viewport(&mut cached, pal_u32, screenblocks);
            for y in 0..h {
                for x in 0..w {
                    let inside = x >= view.x
                        && x < view.x + view.width
                        && y >= view.y
                        && y < view.y + view.height;
                    let expected = if inside {
                        sentinel
                    } else {
                        full.pixels[y * w + x]
                    };
                    assert_eq!(
                        cached.pixels[y * w + x],
                        expected,
                        "cached view border mismatch at {w}x{h} sb={screenblocks} ({x},{y})"
                    );
                }
            }
            // `render_viewport` clears the view rect before BSP traversal;
            // after that unconditional clear both paths must be identical.
            for y in view.y..view.y + view.height {
                let row = y * w + view.x;
                full.pixels[row..row + view.width].fill(clear);
                view_only.pixels[row..row + view.width].fill(clear);
                cached.pixels[row..row + view.width].fill(clear);
            }
            assert_eq!(full.pixels, view_only.pixels);
            assert_eq!(full.pixels, cached.pixels);
        }
    }

    #[test]
    fn view_border_region_skip_keeps_resident_strips_until_invalidated() {
        let mut stack = WadStack::new();
        stack.add_single_lump("BRDR_T", test_solid_patch(8, 3, 0, -5, 10));
        stack.add_single_lump("BRDR_B", test_solid_patch(8, 3, 0, 0, 11));
        stack.add_single_lump("BRDR_L", test_solid_patch(3, 8, -5, 0, 12));
        stack.add_single_lump("BRDR_R", test_solid_patch(3, 8, 0, 0, 13));
        stack.add_single_lump("BRDR_TL", test_solid_patch(3, 3, -5, -5, 14));
        stack.add_single_lump("BRDR_TR", test_solid_patch(3, 3, 0, -5, 15));
        stack.add_single_lump("BRDR_BL", test_solid_patch(3, 3, -5, 0, 16));
        stack.add_single_lump("BRDR_BR", test_solid_patch(3, 3, 0, 0, 18));
        let flat = [17u8; 4096];
        let mut border = ViewBorder::load(&stack, Some(flat));
        let identity: Vec<u8> = (0..33 * 256).map(|i| (i % 256) as u8).collect();
        let tables = test_color_tables(&identity);
        let pal = tables.pal_u32;
        let sentinel = 0x00CAFEB0u32;
        let (w, h, screenblocks) = (1920usize, 1080usize, 8u8);
        let mut fb = Framebuffer::new(w, h);
        fb.pixels.fill(sentinel);
        border.draw_for_viewport_region(&mut fb, &pal, screenblocks, false);
        let expected = fb.pixels.clone();
        // Pixel (0,0) is outside the reduced-size view, hence border/backdrop.
        let scribble = expected[0] ^ 0x0000_0001;
        fb.pixels[0] = scribble;

        // Intact region: matching cache skips the strip copy.
        border.draw_for_viewport_region(&mut fb, &pal, screenblocks, true);
        assert_eq!(fb.pixels[0], scribble);

        // Dirty region: matching cache restores the cached strips.
        border.draw_for_viewport_region(&mut fb, &pal, screenblocks, false);
        assert_eq!(fb.pixels, expected);

        // Palette change invalidates the cache even with the intact hint.
        let mut pal2 = pal;
        pal2[17] ^= 0x00FF_00FF;
        border.draw_for_viewport_region(&mut fb, &pal2, screenblocks, true);
        assert_ne!(fb.pixels, expected);
    }

    #[test]
    fn plane_active_bitset_runs_and_stats_match_reference() {
        // Set bits at {1,2,3, 10, 31,32, 63,64,65, 127} in a 130-wide row.
        let bits: [u8; 10] = [1, 2, 3, 10, 31, 32, 63, 64, 65, 127];
        let mut words = vec![0u64; 3];
        for x in bits {
            words[x as usize >> 6] |= 1u64 << (x & 63);
        }
        let mut runs = Vec::new();
        for_each_active_run(&words, 0, words.len() - 1, 130, |a, b| runs.push((a, b)));
        assert_eq!(runs, vec![(1, 3), (10, 10), (31, 32), (63, 65), (127, 127)]);

        // Stats weighting: high detail counts 1/column; low detail counts 2
        // for columns whose expanded pair fits, and 1 at the clipped edge.
        assert_eq!(plane_stats_pixels(0, 9, 0, 0), 10);
        assert_eq!(plane_stats_pixels(0, 9, 1, 6), 10 + 6);
        assert_eq!(plane_stats_pixels(4, 9, 1, 6), 6 + 2);
        assert_eq!(plane_stats_pixels(6, 9, 1, 6), 4);
    }

    #[test]
    fn plane_event_sweep_enumerates_exact_visplane_rows() {
        // Two columns intervals [2,5) and [0,3), plus an empty sentinel column.
        let mut ps = PlaneScratch::default();
        ps.prepare_rows(8, 6);
        let intervals = [(0i32, 2i32, 5i32), (3, 0, 3)];
        let mut y_lo = 6i32;
        let mut y_hi = 0i32;
        for (x, y0, y1) in intervals {
            ps.link_plane_start(x, y0 as usize);
            ps.link_plane_end(x, y1 as usize);
            y_lo = y_lo.min(y0);
            y_hi = y_hi.max(y1);
        }
        let mut rows = Vec::new();
        for y in y_lo..y_hi {
            apply_plane_row_events(&mut ps, y as usize);
            let mut runs = Vec::new();
            for_each_active_run(&ps.active_bits, 0, 0, 8, |a, b| runs.push((a, b)));
            rows.push((y, runs));
        }
        assert_eq!(
            rows,
            vec![
                (0, vec![(3, 3)]),
                (1, vec![(3, 3)]),
                (2, vec![(0, 0), (3, 3)]),
                (3, vec![(0, 0)]),
                (4, vec![(0, 0)]),
            ]
        );
    }

    #[test]
    fn prepared_lighting_matches_reference_f64_formulas() {
        let fixed = ShadeRow::exact_row(32);
        assert_eq!(
            PreparedZLight::new(LightingMode::Interpolated, Some(32), 3, 100).shade(999.0),
            fixed
        );
        let light = 112i16;
        let extra = 2i32;
        let contrast = 1i32;
        let sector = 128i16;
        for dist in [0.0_f64, 0.5, 16.0, 100.0, 240.0, 4096.0, 1_000_000.0] {
            let lightnum =
                (sector.clamp(0, 255) as f64 / 16.0 + extra as f64).clamp(0.0, 15.0);
            let startmap = (15.0 - lightnum) * 4.0;
            let j = (dist / 16.0).clamp(0.0, 127.0);
            let scale = 160.0 / (j + 1.0);
            let row_f = (startmap - scale * 0.5).clamp(0.0, 31.0);
            let expected = smooth_shade_row(row_f);
            assert_eq!(
                PreparedZLight::new(LightingMode::Interpolated, None, extra, sector).shade(dist),
                expected
            );

            let lightnum = (light.clamp(0, 255) as f64 / 16.0
                + extra as f64
                + contrast as f64)
                .clamp(0.0, 15.0);
            let startmap = (15.0 - lightnum) * 4.0;
            let j = (8.0 * VIRTUAL_WIDTH as f64 / dist.max(1e-6))
                .clamp(0.0, (MAXLIGHTSCALE - 1) as f64);
            let row_f = (startmap - j * 0.5).clamp(0.0, 31.0);
            let expected = smooth_shade_row(row_f);
            assert_eq!(
                PreparedScaleLight::new(
                    LightingMode::Interpolated,
                    None,
                    extra,
                    light,
                    contrast
                )
                .shade(dist),
                expected
            );
        }
    }

    #[test]
    fn flat_coordinate_mask_matches_euclidean_modulo() {
        for v in [
            i64::MIN,
            -1025,
            -65,
            -64,
            -63,
            -1,
            0,
            1,
            63,
            64,
            1_000_000_000_000,
            i64::MAX,
        ] {
            assert_eq!((v & 63) as usize, v.rem_euclid(64) as usize, "v={v}");
        }
    }

    #[test]
    fn bilinear_flat_samples_mip_texel_coordinates_directly() {
        let mut tex = [0u8; 4096];
        // Level 1 is a 32x32 plane; texels (1,1), (2,1), (1,2), (2,2).
        tex[33] = 1;
        tex[34] = 2;
        tex[65] = 3;
        tex[66] = 4;
        let mut row = [0u32; 256];
        for (i, entry) in row.iter_mut().enumerate() {
            *entry = i as u32;
        }
        assert_eq!(
            sample_flat_bilinear(&tex, 1, 5, 31, &row, None, 4.0, 4.0),
            2
        );
    }

    #[test]
    fn sprite_sort_tiebreak_matches_stable_insertion_order() {
        // Production appends sources in ascending source rank/index order;
        // this list follows that insertion order with equal-tz ties.
        let mut stable = vec![
            (SpriteSrc::Thing(0), 1.0_f64),
            (SpriteSrc::Thing(2), 10.0),
            (SpriteSrc::Thing(4), 10.0),
            (SpriteSrc::Missile(0), 10.0),
            (SpriteSrc::Puff(0), 10.0),
            (SpriteSrc::Puff(1), 5.0),
            (SpriteSrc::TeleportFog(3), 5.0),
        ];
        let mut unstable = stable.clone();
        stable.sort_by(|a, b| b.1.total_cmp(&a.1));
        unstable.sort_unstable_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| sprite_src_order(a.0).cmp(&sprite_src_order(b.0)))
        });
        let stable_order: Vec<_> = stable.iter().map(|x| sprite_src_order(x.0)).collect();
        let unstable_order: Vec<_> = unstable.iter().map(|x| sprite_src_order(x.0)).collect();
        assert_eq!(unstable_order, stable_order);
    }

    #[test]
    fn sky_cols_cache_matches_fresh_computation() {
        let tau = std::f64::consts::TAU;
        let mut cached = PlaneScratch::default();
        cached.prepare_sky_cols(
            16,
            8.0,
            12.0,
            tau / 1024.0,
            0.125,
            1024,
            Some(false),
            SkyProjection::Cylindrical,
        );
        let first_col = cached.sky_col.clone();
        let first_vfactor = cached.sky_vfactor.clone();
        cached.prepare_sky_cols(
            16,
            8.0,
            12.0,
            tau / 1024.0,
            0.125,
            1024,
            Some(false),
            SkyProjection::Cylindrical,
        );
        assert_eq!(cached.sky_col, first_col);
        assert_eq!(cached.sky_vfactor, first_vfactor);

        let mut fresh = PlaneScratch::default();
        fresh.prepare_sky_cols(
            16,
            8.0,
            12.0,
            tau / 1024.0,
            0.125,
            1024,
            Some(false),
            SkyProjection::Cylindrical,
        );
        assert_eq!(cached.sky_col, fresh.sky_col);
        assert_eq!(cached.sky_vfactor, fresh.sky_vfactor);

        cached.prepare_sky_cols(
            16,
            8.0,
            12.0,
            tau / 1024.0,
            0.125 + 0.01,
            1024,
            Some(false),
            SkyProjection::Cylindrical,
        );
        let mut fresh_changed = PlaneScratch::default();
        fresh_changed.prepare_sky_cols(
            16,
            8.0,
            12.0,
            tau / 1024.0,
            0.125 + 0.01,
            1024,
            Some(false),
            SkyProjection::Cylindrical,
        );
        assert_eq!(cached.sky_col, fresh_changed.sky_col);
        assert_eq!(cached.sky_vfactor, fresh_changed.sky_vfactor);
    }

    #[test]
    fn drawseg_grid_skips_non_clipping_non_masked_drawsegs() {
        let make = |idx: usize, masked: Option<usize>, sil_top: bool, sil_bottom: bool| DrawSeg {
            x1: 0,
            x2: 127,
            col_start: idx * 128,
            sil_top,
            sil_bottom,
            tsil_height: 0.0,
            bsil_height: 0.0,
            scale1: 0.0,
            scale2: 0.0,
            seg_x1: Fixed::ZERO,
            seg_y1: Fixed::ZERO,
            seg_x2: Fixed::ONE,
            seg_y2: Fixed::ZERO,
            masked_seg: masked,
            masked_start: idx * 128,
            masked_v_anchor: 0.0,
            masked_light: PreparedScaleLight::Fixed(ShadeRow::Fixed(0)),
        };
        let drawsegs = vec![
            make(0, None, false, false),
            make(1, None, true, false),
            make(2, None, false, true),
            make(3, Some(9), false, false),
            make(4, None, true, true),
        ];
        let mut grid = DrawSegGrid::default();
        grid.build(128, &drawsegs, false);
        let mut out = Vec::new();
        grid.query(0, 127, 128, &mut out);
        assert_eq!(out, vec![1, 2, 3, 4]);
    }

    #[test]
    fn drawseg_grid_candidates_filter_to_exact_original_order() {
        let drawsegs: Vec<DrawSeg> = [
            (0, 10, None),
            (20, 45, Some(1)),
            (31, 31, None),
            (40, 90, Some(2)),
            (64, 70, None),
            (100, 127, Some(3)),
        ]
        .into_iter()
        .enumerate()
        .map(|(idx, (x1, x2, masked))| DrawSeg {
            x1,
            x2,
            col_start: idx * 16,
            sil_top: true,
            sil_bottom: true,
            tsil_height: 0.0,
            bsil_height: 0.0,
            scale1: 0.0,
            scale2: 0.0,
            seg_x1: Fixed::ZERO,
            seg_y1: Fixed::ZERO,
            seg_x2: Fixed::ONE,
            seg_y2: Fixed::ZERO,
            masked_seg: masked,
            masked_start: idx * 16,
            masked_v_anchor: 0.0,
            masked_light: PreparedScaleLight::Fixed(ShadeRow::Fixed(0)),
        })
        .collect();
        let render_width = 128usize;
        let mut grid = DrawSegGrid::default();
        grid.build(render_width, &drawsegs, false);
        let mut masked_grid = DrawSegGrid::default();
        masked_grid.build(render_width, &drawsegs, true);
        let queries = [(0i32, 0i32), (10, 20), (0, 127), (32, 39), (45, 64), (80, 120)];
        let mut out = Vec::new();
        for (q1, q2) in queries {
            grid.query(q1, q2, render_width, &mut out);
            assert!(out.windows(2).all(|w| w[0] < w[1]));
            let filtered: Vec<u32> = out
                .iter()
                .copied()
                .filter(|&i| {
                    let ds = &drawsegs[i as usize];
                    !(ds.x2 < q1 || ds.x1 > q2)
                })
                .collect();
            let expected: Vec<u32> = drawsegs
                .iter()
                .enumerate()
                .filter(|(_, ds)| !(ds.x2 < q1 || ds.x1 > q2))
                .map(|(i, _)| i as u32)
                .collect();
            assert_eq!(filtered, expected, "all query {q1}..={q2}");

            masked_grid.query(q1, q2, render_width, &mut out);
            assert!(out.windows(2).all(|w| w[0] < w[1]));
            let filtered: Vec<u32> = out
                .iter()
                .copied()
                .filter(|&i| {
                    let ds = &drawsegs[i as usize];
                    ds.masked_seg.is_some() && !(ds.x2 < q1 || ds.x1 > q2)
                })
                .collect();
            let expected: Vec<u32> = drawsegs
                .iter()
                .enumerate()
                .filter(|(_, ds)| {
                    ds.masked_seg.is_some() && !(ds.x2 < q1 || ds.x1 > q2)
                })
                .map(|(i, _)| i as u32)
                .collect();
            assert_eq!(filtered, expected, "masked query {q1}..={q2}");
        }
    }

    #[test]
    fn render_only_vertices_projects_split_vertices_with_linguortal_guard() {
        use doom_wad::map::{MapLinedef, MapLumps, MapSeg, MapVertex, NO_INDEX};
        let line = MapLinedef {
            v1: 0,
            v2: 1,
            flags: 0,
            special: 0,
            tag: 0,
            sidenum: [0, NO_INDEX],
        };
        let lumps = MapLumps {
            things: Vec::new(),
            linedefs: vec![line, line],
            sidedefs: Vec::new(),
            blockmap_vertexes: Vec::new(),
            vertexes: vec![
                MapVertex::from_map_units(0, 0),
                MapVertex::from_map_units(64, 64),
                MapVertex::from_map_units(16, 32),
                MapVertex::from_map_units(100, 0),
            ],
            segs: vec![
                MapSeg {
                    v1: 2,
                    v2: 1,
                    angle: 0,
                    linedef: 0,
                    side: 0,
                    offset: 0,
                },
                MapSeg {
                    v1: 3,
                    v2: 1,
                    angle: 0,
                    linedef: 1,
                    side: 0,
                    offset: 0,
                },
            ],
            subsectors: Vec::new(),
            nodes: Vec::new(),
            sectors: Vec::new(),
            reject: Vec::new(),
            blockmap: Vec::new(),
        };
        let before = lumps.vertexes[2];
        let verts = render_only_vertices(&lumps);
        assert_eq!(verts[2], (24.0, 24.0));
        assert_eq!(verts[3], (100.0, 0.0));
        assert_eq!(lumps.vertexes[2], before);
    }

    #[test]
    fn sprite_fast_path_matches_reference_sampling_for_all_variants() {
        let tables = test_color_tables(&[]);
        // Post data covers normal palette entries and all translation ranges.
        let patch: Vec<u8> = vec![
            0xAA, 0xAA, 0xAA, 0xAA, 0x00, 0x01, 0x72, 0x7E, 0x70, 0x7F, 0xAA, 0xAA,
        ];
        let post_data_start = 4usize;
        let post_len = 6usize;
        let mut shade_row = [0u32; 256];
        let mut shade_index_row = [0u8; 256];
        let mut bright_mask = [0u8; 256];
        let mut bright_row = [0u32; 256];
        let mut bright_index_row = [0u8; 256];
        let mut bright_raw_row = [0u8; 256];
        let mut sprite_raw_row = [0u8; 256];
        for i in 0..256 {
            shade_row[i] = 0x0010_0000 ^ ((i as u32) << 16) ^ ((i as u32) << 8) ^ (255 - i as u32);
            shade_index_row[i] = (i as u8).wrapping_mul(3).wrapping_add(7);
            bright_mask[i] = u8::from(i % 3 == 0);
            bright_row[i] = 0x00F0_0000 ^ ((i as u32) << 8) ^ (i as u32);
            bright_index_row[i] = (i as u8).wrapping_mul(5).wrapping_add(11);
            bright_raw_row[i] = (i as u8).wrapping_mul(7).wrapping_add(3);
            sprite_raw_row[i] = (i as u8).wrapping_mul(11).wrapping_add(1);
        }
        let tranmap: Vec<u8> = (0..65536usize)
            .map(|i| ((i * 13 + (i >> 8) * 7) & 0xFF) as u8)
            .collect();

        let init_fb = || {
            let mut fb = Framebuffer::new(4, 8);
            for i in 0..fb.pixels.len() {
                fb.pixels[i] = 0x0020_0000 ^ (i as u32 * 0x101);
                fb.palette_indices[i] = ((i * 37 + 5) & 0xFF) as u8;
            }
            fb
        };
        let run_reference = |track: bool,
                             trans_id: u8,
                             bright: Option<BrightLookup<'_, '_>>,
                             tm: Option<&[u8]>,
                             rr: Option<&[u8]>|
         -> (Vec<u32>, Vec<u8>, u64) {
            let mut fb = init_fb();
            let mut writes = 0u64;
            for sy in 0..8usize {
                let wz = -(((sy as f64) + 0.5) - 4.0);
                let row = floor_to_i32(4.0 - wz);
                if row >= 0 && (row as usize) < post_len {
                    let raw_px = patch[post_data_start + row as usize];
                    let pal_px = if trans_id != 0 && (0x70..=0x7F).contains(&raw_px) {
                        match trans_id {
                            1 => raw_px - 0x10,
                            2 => raw_px - 0x30,
                            3 => raw_px - 0x50,
                            _ => raw_px,
                        }
                    } else {
                        raw_px
                    };
                    let (shaded, shaded_idx) = shade_pixel_index(
                        raw_px as usize,
                        pal_px as usize,
                        &shade_row,
                        &shade_index_row,
                        bright,
                    );
                    let dst = sy * 4;
                    let (px, out_idx) = match (tm, rr) {
                        (Some(tm), Some(rr)) => {
                            let rr = match bright {
                                Some(b) if b.mask[raw_px as usize] != 0 => {
                                    b.raw_row.unwrap_or(rr)
                                }
                                _ => rr,
                            };
                            boom_blend_translucent(
                                &tables,
                                tm,
                                rr,
                                fb.palette_indices[dst],
                                pal_px,
                            )
                        }
                        _ => (shaded, shaded_idx),
                    };
                    fb.pixels[dst] = px;
                    if track {
                        fb.palette_indices[dst] = out_idx;
                    }
                    writes += 1;
                }
            }
            (fb.pixels, fb.palette_indices, writes)
        };

        for track in [false, true] {
            for trans_id in 0u8..=4 {
                for bright_on in [false, true] {
                    for bright_has_raw in [false, true] {
                        for translucent in [false, true] {
                            if translucent && (!track || trans_id != 0) {
                                continue;
                            }
                            let bright_raw: Option<&[u8]> = if bright_has_raw {
                                Some(bright_raw_row.as_slice())
                            } else {
                                None
                            };
                            let bright = if bright_on {
                                Some(BrightLookup {
                                    mask: &bright_mask,
                                    row: &bright_row,
                                    index_row: &bright_index_row,
                                    raw_row: bright_raw,
                                })
                            } else {
                                None
                            };
                            let tm = translucent.then_some(tranmap.as_slice());
                            let rr: Option<&[u8]> =
                                translucent.then_some(sprite_raw_row.as_slice());
                            let mut fb = init_fb();
                            let writes = draw_sprite_post_fast_dispatch(
                                &mut fb,
                                &tables,
                                &patch,
                                post_data_start,
                                post_len,
                                4.0,
                                0,
                                8,
                                0,
                                4,
                                0.0,
                                4.0,
                                1.0,
                                trans_id,
                                &shade_row,
                                &shade_index_row,
                                bright,
                                tm,
                                rr,
                                track,
                            );
                            let (pixels, indices, expected_writes) =
                                run_reference(track, trans_id, bright, tm, rr);
                            assert_eq!(
                                writes, expected_writes,
                                "writes track={track} trans_id={trans_id} bright={bright_on}/{bright_has_raw} translucent={translucent}"
                            );
                            assert_eq!(
                                fb.pixels, pixels,
                                "pixels track={track} trans_id={trans_id} bright={bright_on}/{bright_has_raw} translucent={translucent}"
                            );
                            assert_eq!(
                                fb.palette_indices, indices,
                                "indices track={track} trans_id={trans_id} bright={bright_on}/{bright_has_raw} translucent={translucent}"
                            );
                        }
                    }
                }
            }
        }
    }
}
