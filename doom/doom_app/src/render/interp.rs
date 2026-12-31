//! Read-only render interpolation snapshots (`UNCAPPED_AUDIT.md` §3).
//!
//! Owned entirely by the presentation layer. Snapshots only read public
//! `PlayerBody`/`Level` fields after a simulation tic; nothing here mutates
//! simulation state or consumes any RNG stream. `doom_sim` remains at its
//! fixed 35 Hz authority.

use doom_sim::fixed::Fixed;
use doom_sim::level::{Level, Sector, SideDef};
use doom_sim::things::Mobj;
use doom_sim::player::PlayerBody;
use doom_sim::info::StateNum;
use doom_sim::weapons::TeleportFog;

use crate::render::simd;

/// Conservative per-tic displacement threshold (map units) above which a
/// thing/body is treated as teleported and snapped instead of streaked.
pub const TELEPORT_SNAP_DISTANCE: f64 = 256.0;
/// Per-tic sector floor/ceiling jump threshold above which the height snaps.
pub const SECTOR_HEIGHT_SNAP: f64 = 128.0;
/// Near-opposite wrapped angle deltas are ambiguous and snap to current.
const ANGLE_SNAP_RADIANS: f64 = std::f64::consts::PI - 0.02;

const TAU: f64 = std::f64::consts::TAU;
const BAM_TO_RAD: f64 = TAU / 4_294_967_296.0;

#[inline]
pub fn fixed_to_f64(v: Fixed) -> f64 {
    v.0 as f64 / 65536.0
}

#[inline]
pub fn f64_to_fixed(v: f64) -> Fixed {
    Fixed((v * 65536.0).round().clamp(i32::MIN as f64, i32::MAX as f64) as i32)
}

#[inline]
pub fn bam_to_rad(angle: u32) -> f64 {
    (angle as f64) * BAM_TO_RAD
}

/// Continuous direction -> BAM (Doom `point_to_angle` convention: angle 0
/// points +X and increases toward +Y). Used only for renderer sprite rotation.
#[inline]
pub fn rad_to_bam(angle: f64) -> u32 {
    let normalized = angle.rem_euclid(TAU);
    ((normalized / TAU) * 4_294_967_296.0) as u32
}

#[inline]
fn bam_delta_rad(prev: u32, curr: u32) -> f64 {
    (curr.wrapping_sub(prev) as i32 as f64) * BAM_TO_RAD
}

#[inline]
fn interp_bam(prev: u32, curr: u32, frac: f64) -> u32 {
    let delta = bam_delta_rad(prev, curr);
    if delta.abs() >= ANGLE_SNAP_RADIANS {
        return curr;
    }
    let step = (curr.wrapping_sub(prev) as i32 as f64 * frac).round() as i32;
    prev.wrapping_add(step as u32)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ThingSnap {
    pub(crate) active: bool,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) z: f64,
    pub(crate) angle: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FogSnap {
    pub(crate) origin_id: u32,
    pub(crate) active: bool,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PspriteKey {
    ready_weapon: usize,
    state: StateNum,
}

// Snapshot sectors/sides share the presentation frame layout so unchanged
// entries can be copied as contiguous slices.
pub(crate) type SectorSnap = SectorFrame;
pub(crate) type SideSnap = SideFrame;

#[derive(Debug, Clone, PartialEq)]
struct RenderSnapshot {
    level_epoch: u64,
    level_time: i32,
    view_x: f64,
    view_y: f64,
    view_z: f64,
    body_angle: u32,
    /// Vanilla player post-teleport freeze (`PlayerBody::reactiontime`).
    /// Read-only, used to snap nearby teleports and suppress immediate-turn
    /// presentation while the simulation is ignoring turn input.
    reactiontime: i32,
    ps_sx: f64,
    ps_sy: f64,
    ps_key: PspriteKey,
    sectors: Vec<SectorSnap>,
    sides: Vec<SideSnap>,
    things: Vec<ThingSnap>,
    fogs: Vec<FogSnap>,
}

impl Default for RenderSnapshot {
    fn default() -> Self {
        Self {
            level_epoch: 0,
            level_time: 0,
            view_x: 0.0,
            view_y: 0.0,
            view_z: 0.0,
            body_angle: 0,
            reactiontime: 0,
            ps_sx: 0.0,
            ps_sy: 0.0,
            ps_key: PspriteKey {
                ready_weapon: 0,
                state: StateNum::S_NULL,
            },
            sectors: Vec::new(),
            sides: Vec::new(),
            things: Vec::new(),
            fogs: Vec::new(),
        }
    }
}

/// Interpolated per-presentation-frame state consumed by the 3D renderer and
/// automap. Discrete state (light levels, sprite frames, palette/colormap,
/// weapon frame selection) stays authoritative on the current sim objects.
#[derive(Debug, Clone, Default)]
pub struct RenderFrameState {
    pub level_epoch: u64,
    /// Fractional render time for continuous special-48 wall scrolling only.
    pub render_level_time: f64,
    pub view_x: f64,
    pub view_y: f64,
    pub view_z: f64,
    pub body_angle: u32,
    pub body_angle_rad: f64,
    pub ps_sx: f64,
    pub ps_sy: f64,
    pub sectors: Vec<SectorFrame>,
    pub sides: Vec<SideFrame>,
    pub things: Vec<ThingFrame>,
    /// Teleport fogs matched by stable `origin_id` (compaction-safe).
    pub fogs: Vec<FogFrame>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SectorFrame {
    pub floor: f64,
    pub ceiling: f64,
    pub floor_xoffs: f64,
    pub floor_yoffs: f64,
    pub ceiling_xoffs: f64,
    pub ceiling_yoffs: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SideFrame {
    pub texture_offset: f64,
    pub row_offset: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ThingFrame {
    pub active: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub angle: u32,
    pub angle_rad: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FogFrame {
    pub origin_id: u32,
    pub active: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl RenderFrameState {
    #[inline]
    pub fn sector_floor(&self, idx: usize) -> f64 {
        self.sectors.get(idx).map(|s| s.floor).unwrap_or(0.0)
    }

    #[inline]
    pub fn sector_ceiling(&self, idx: usize) -> f64 {
        self.sectors.get(idx).map(|s| s.ceiling).unwrap_or(0.0)
    }

    #[inline]
    pub fn sector_floor_xoffs(&self, idx: usize) -> f64 {
        self.sectors.get(idx).map(|s| s.floor_xoffs).unwrap_or(0.0)
    }

    #[inline]
    pub fn sector_floor_yoffs(&self, idx: usize) -> f64 {
        self.sectors.get(idx).map(|s| s.floor_yoffs).unwrap_or(0.0)
    }

    #[inline]
    pub fn sector_ceiling_xoffs(&self, idx: usize) -> f64 {
        self.sectors.get(idx).map(|s| s.ceiling_xoffs).unwrap_or(0.0)
    }

    #[inline]
    pub fn sector_ceiling_yoffs(&self, idx: usize) -> f64 {
        self.sectors.get(idx).map(|s| s.ceiling_yoffs).unwrap_or(0.0)
    }

    #[inline]
    pub fn side_texture_offset(&self, idx: usize, fallback: f64) -> f64 {
        self.sides
            .get(idx)
            .map(|s| s.texture_offset)
            .unwrap_or(fallback)
    }

    #[inline]
    pub fn side_row_offset(&self, idx: usize, fallback: f64) -> f64 {
        self.sides.get(idx).map(|s| s.row_offset).unwrap_or(fallback)
    }

    #[inline]
    pub fn thing(&self, idx: usize) -> Option<&ThingFrame> {
        self.things.get(idx)
    }

    pub fn fog(&self, origin_id: u32) -> Option<&FogFrame> {
        self.fogs
            .iter()
            .find(|f| f.active && f.origin_id == origin_id)
    }

}

/// Derived camera view-z formula matching `render_viewport`'s historical
/// per-frame calculation, captured at each tic so bob/height discontinuities
/// are never re-evaluated at arbitrary render time.
fn derived_view_z(body: &PlayerBody, level: &Level) -> f64 {
    let bob_f = fixed_to_f64(body.bob);
    let view_bob = if body.z <= body.floorz {
        (bob_f * 0.5) * (((level.level_time as f64) * TAU) / 20.0).sin()
    } else {
        0.0
    };
    (fixed_to_f64(body.z) + fixed_to_f64(body.viewheight) + view_bob)
        .min(fixed_to_f64(body.ceilingz) - 4.0)
}

pub(crate) type CaptureSectorsFn = unsafe fn(&[Sector], &mut [SectorSnap]);
pub(crate) type CaptureSidesFn = unsafe fn(&[SideDef], &mut [SideSnap]);
pub(crate) type CaptureThingsFn = unsafe fn(&[Mobj], &mut [ThingSnap]);
pub(crate) type CaptureFogsFn = unsafe fn(&[TeleportFog], &mut [FogSnap]);

pub(crate) unsafe fn capture_sectors_scalar(src: &[Sector], dst: &mut [SectorSnap]) {
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    for i in 0..n {
        let sec = src.get_unchecked(i);
        *dst.get_unchecked_mut(i) = SectorSnap {
            floor: fixed_to_f64(sec.floor_height),
            ceiling: fixed_to_f64(sec.ceiling_height),
            floor_xoffs: fixed_to_f64(sec.floor_xoffs),
            floor_yoffs: fixed_to_f64(sec.floor_yoffs),
            ceiling_xoffs: fixed_to_f64(sec.ceiling_xoffs),
            ceiling_yoffs: fixed_to_f64(sec.ceiling_yoffs),
        };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(crate) unsafe fn capture_sectors_sse2(src: &[Sector], dst: &mut [SectorSnap]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    let scale = _mm_set1_pd(1.0 / 65536.0);
    let mut pair = [0.0f64; 2];
    for i in 0..n {
        let sec = src.get_unchecked(i);
        let v = _mm_mul_pd(
            _mm_cvtepi32_pd(_mm_set_epi32(
                0,
                0,
                sec.ceiling_height.0,
                sec.floor_height.0,
            )),
            scale,
        );
        _mm_storeu_pd(pair.as_mut_ptr(), v);
        let floor = pair[0];
        let ceiling = pair[1];
        let v = _mm_mul_pd(
            _mm_cvtepi32_pd(_mm_set_epi32(
                0,
                0,
                sec.floor_yoffs.0,
                sec.floor_xoffs.0,
            )),
            scale,
        );
        _mm_storeu_pd(pair.as_mut_ptr(), v);
        let floor_xoffs = pair[0];
        let floor_yoffs = pair[1];
        let v = _mm_mul_pd(
            _mm_cvtepi32_pd(_mm_set_epi32(
                0,
                0,
                sec.ceiling_yoffs.0,
                sec.ceiling_xoffs.0,
            )),
            scale,
        );
        _mm_storeu_pd(pair.as_mut_ptr(), v);
        *dst.get_unchecked_mut(i) = SectorSnap {
            floor,
            ceiling,
            floor_xoffs,
            floor_yoffs,
            ceiling_xoffs: pair[0],
            ceiling_yoffs: pair[1],
        };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
pub(crate) unsafe fn capture_sectors_avx(src: &[Sector], dst: &mut [SectorSnap]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    let scale4 = _mm256_set1_pd(1.0 / 65536.0);
    let scale2 = _mm_set1_pd(1.0 / 65536.0);
    let mut quad = [0.0f64; 4];
    let mut pair = [0.0f64; 2];
    for i in 0..n {
        let sec = src.get_unchecked(i);
        let v4 = _mm256_mul_pd(
            _mm256_cvtepi32_pd(_mm_setr_epi32(
                sec.floor_height.0,
                sec.ceiling_height.0,
                sec.floor_xoffs.0,
                sec.floor_yoffs.0,
            )),
            scale4,
        );
        _mm256_storeu_pd(quad.as_mut_ptr(), v4);
        let v2 = _mm_mul_pd(
            _mm_cvtepi32_pd(_mm_set_epi32(
                0,
                0,
                sec.ceiling_yoffs.0,
                sec.ceiling_xoffs.0,
            )),
            scale2,
        );
        _mm_storeu_pd(pair.as_mut_ptr(), v2);
        *dst.get_unchecked_mut(i) = SectorSnap {
            floor: quad[0],
            ceiling: quad[1],
            floor_xoffs: quad[2],
            floor_yoffs: quad[3],
            ceiling_xoffs: pair[0],
            ceiling_yoffs: pair[1],
        };
    }
}

pub(crate) unsafe fn capture_sides_scalar(src: &[SideDef], dst: &mut [SideSnap]) {
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    for i in 0..n {
        let side = src.get_unchecked(i);
        *dst.get_unchecked_mut(i) = SideSnap {
            texture_offset: fixed_to_f64(side.texture_offset),
            row_offset: fixed_to_f64(side.row_offset),
        };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(crate) unsafe fn capture_sides_sse2(src: &[SideDef], dst: &mut [SideSnap]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    let scale = _mm_set1_pd(1.0 / 65536.0);
    let mut pair = [0.0f64; 2];
    for i in 0..n {
        let side = src.get_unchecked(i);
        let v = _mm_mul_pd(
            _mm_cvtepi32_pd(_mm_set_epi32(
                0,
                0,
                side.row_offset.0,
                side.texture_offset.0,
            )),
            scale,
        );
        _mm_storeu_pd(pair.as_mut_ptr(), v);
        *dst.get_unchecked_mut(i) = SideSnap {
            texture_offset: pair[0],
            row_offset: pair[1],
        };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
pub(crate) unsafe fn capture_sides_avx(src: &[SideDef], dst: &mut [SideSnap]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    let scale = _mm256_set1_pd(1.0 / 65536.0);
    let mut quad = [0.0f64; 4];
    let mut i = 0usize;
    while i + 2 <= n {
        let a = src.get_unchecked(i);
        let b = src.get_unchecked(i + 1);
        let v = _mm256_mul_pd(
            _mm256_cvtepi32_pd(_mm_setr_epi32(
                a.texture_offset.0,
                a.row_offset.0,
                b.texture_offset.0,
                b.row_offset.0,
            )),
            scale,
        );
        _mm256_storeu_pd(quad.as_mut_ptr(), v);
        *dst.get_unchecked_mut(i) = SideSnap {
            texture_offset: quad[0],
            row_offset: quad[1],
        };
        *dst.get_unchecked_mut(i + 1) = SideSnap {
            texture_offset: quad[2],
            row_offset: quad[3],
        };
        i += 2;
    }
    while i < n {
        let side = src.get_unchecked(i);
        *dst.get_unchecked_mut(i) = SideSnap {
            texture_offset: fixed_to_f64(side.texture_offset),
            row_offset: fixed_to_f64(side.row_offset),
        };
        i += 1;
    }
}

pub(crate) unsafe fn capture_things_scalar(src: &[Mobj], dst: &mut [ThingSnap]) {
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    for i in 0..n {
        let th = src.get_unchecked(i);
        *dst.get_unchecked_mut(i) = ThingSnap {
            active: th.active,
            x: fixed_to_f64(th.x),
            y: fixed_to_f64(th.y),
            z: fixed_to_f64(th.z),
            angle: th.angle,
        };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(crate) unsafe fn capture_things_sse2(src: &[Mobj], dst: &mut [ThingSnap]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    let scale = _mm_set1_pd(1.0 / 65536.0);
    let mut tx = [0.0f64; 2];
    let mut ty = [0.0f64; 2];
    let mut tz = [0.0f64; 2];
    let mut i = 0usize;
    while i + 2 <= n {
        let a = src.get_unchecked(i);
        let b = src.get_unchecked(i + 1);
        _mm_storeu_pd(
            tx.as_mut_ptr(),
            _mm_mul_pd(_mm_cvtepi32_pd(_mm_set_epi32(0, 0, b.x.0, a.x.0)), scale),
        );
        _mm_storeu_pd(
            ty.as_mut_ptr(),
            _mm_mul_pd(_mm_cvtepi32_pd(_mm_set_epi32(0, 0, b.y.0, a.y.0)), scale),
        );
        _mm_storeu_pd(
            tz.as_mut_ptr(),
            _mm_mul_pd(_mm_cvtepi32_pd(_mm_set_epi32(0, 0, b.z.0, a.z.0)), scale),
        );
        *dst.get_unchecked_mut(i) = ThingSnap {
            active: a.active,
            x: tx[0],
            y: ty[0],
            z: tz[0],
            angle: a.angle,
        };
        *dst.get_unchecked_mut(i + 1) = ThingSnap {
            active: b.active,
            x: tx[1],
            y: ty[1],
            z: tz[1],
            angle: b.angle,
        };
        i += 2;
    }
    while i < n {
        let th = src.get_unchecked(i);
        *dst.get_unchecked_mut(i) = ThingSnap {
            active: th.active,
            x: fixed_to_f64(th.x),
            y: fixed_to_f64(th.y),
            z: fixed_to_f64(th.z),
            angle: th.angle,
        };
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
pub(crate) unsafe fn capture_things_avx(src: &[Mobj], dst: &mut [ThingSnap]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    let scale = _mm256_set1_pd(1.0 / 65536.0);
    let mut tx = [0.0f64; 4];
    let mut ty = [0.0f64; 4];
    let mut tz = [0.0f64; 4];
    let mut i = 0usize;
    while i + 4 <= n {
        let a = src.get_unchecked(i);
        let b = src.get_unchecked(i + 1);
        let c = src.get_unchecked(i + 2);
        let d = src.get_unchecked(i + 3);
        _mm256_storeu_pd(
            tx.as_mut_ptr(),
            _mm256_mul_pd(
                _mm256_cvtepi32_pd(_mm_setr_epi32(a.x.0, b.x.0, c.x.0, d.x.0)),
                scale,
            ),
        );
        _mm256_storeu_pd(
            ty.as_mut_ptr(),
            _mm256_mul_pd(
                _mm256_cvtepi32_pd(_mm_setr_epi32(a.y.0, b.y.0, c.y.0, d.y.0)),
                scale,
            ),
        );
        _mm256_storeu_pd(
            tz.as_mut_ptr(),
            _mm256_mul_pd(
                _mm256_cvtepi32_pd(_mm_setr_epi32(a.z.0, b.z.0, c.z.0, d.z.0)),
                scale,
            ),
        );
        *dst.get_unchecked_mut(i) = ThingSnap {
            active: a.active,
            x: tx[0],
            y: ty[0],
            z: tz[0],
            angle: a.angle,
        };
        *dst.get_unchecked_mut(i + 1) = ThingSnap {
            active: b.active,
            x: tx[1],
            y: ty[1],
            z: tz[1],
            angle: b.angle,
        };
        *dst.get_unchecked_mut(i + 2) = ThingSnap {
            active: c.active,
            x: tx[2],
            y: ty[2],
            z: tz[2],
            angle: c.angle,
        };
        *dst.get_unchecked_mut(i + 3) = ThingSnap {
            active: d.active,
            x: tx[3],
            y: ty[3],
            z: tz[3],
            angle: d.angle,
        };
        i += 4;
    }
    while i < n {
        let th = src.get_unchecked(i);
        *dst.get_unchecked_mut(i) = ThingSnap {
            active: th.active,
            x: fixed_to_f64(th.x),
            y: fixed_to_f64(th.y),
            z: fixed_to_f64(th.z),
            angle: th.angle,
        };
        i += 1;
    }
}

pub(crate) unsafe fn capture_fogs_scalar(src: &[TeleportFog], dst: &mut [FogSnap]) {
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    for i in 0..n {
        let f = src.get_unchecked(i);
        *dst.get_unchecked_mut(i) = FogSnap {
            origin_id: f.origin_id,
            active: f.active,
            x: fixed_to_f64(f.x),
            y: fixed_to_f64(f.y),
            z: fixed_to_f64(f.z),
        };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(crate) unsafe fn capture_fogs_sse2(src: &[TeleportFog], dst: &mut [FogSnap]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    let scale = _mm_set1_pd(1.0 / 65536.0);
    let mut tx = [0.0f64; 2];
    let mut ty = [0.0f64; 2];
    let mut tz = [0.0f64; 2];
    let mut i = 0usize;
    while i + 2 <= n {
        let a = src.get_unchecked(i);
        let b = src.get_unchecked(i + 1);
        _mm_storeu_pd(
            tx.as_mut_ptr(),
            _mm_mul_pd(_mm_cvtepi32_pd(_mm_set_epi32(0, 0, b.x.0, a.x.0)), scale),
        );
        _mm_storeu_pd(
            ty.as_mut_ptr(),
            _mm_mul_pd(_mm_cvtepi32_pd(_mm_set_epi32(0, 0, b.y.0, a.y.0)), scale),
        );
        _mm_storeu_pd(
            tz.as_mut_ptr(),
            _mm_mul_pd(_mm_cvtepi32_pd(_mm_set_epi32(0, 0, b.z.0, a.z.0)), scale),
        );
        *dst.get_unchecked_mut(i) = FogSnap {
            origin_id: a.origin_id,
            active: a.active,
            x: tx[0],
            y: ty[0],
            z: tz[0],
        };
        *dst.get_unchecked_mut(i + 1) = FogSnap {
            origin_id: b.origin_id,
            active: b.active,
            x: tx[1],
            y: ty[1],
            z: tz[1],
        };
        i += 2;
    }
    while i < n {
        let f = src.get_unchecked(i);
        *dst.get_unchecked_mut(i) = FogSnap {
            origin_id: f.origin_id,
            active: f.active,
            x: fixed_to_f64(f.x),
            y: fixed_to_f64(f.y),
            z: fixed_to_f64(f.z),
        };
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
pub(crate) unsafe fn capture_fogs_avx(src: &[TeleportFog], dst: &mut [FogSnap]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    debug_assert_eq!(src.len(), dst.len());
    let scale = _mm256_set1_pd(1.0 / 65536.0);
    let mut tx = [0.0f64; 4];
    let mut ty = [0.0f64; 4];
    let mut tz = [0.0f64; 4];
    let mut i = 0usize;
    while i + 4 <= n {
        let a = src.get_unchecked(i);
        let b = src.get_unchecked(i + 1);
        let c = src.get_unchecked(i + 2);
        let d = src.get_unchecked(i + 3);
        _mm256_storeu_pd(
            tx.as_mut_ptr(),
            _mm256_mul_pd(
                _mm256_cvtepi32_pd(_mm_setr_epi32(a.x.0, b.x.0, c.x.0, d.x.0)),
                scale,
            ),
        );
        _mm256_storeu_pd(
            ty.as_mut_ptr(),
            _mm256_mul_pd(
                _mm256_cvtepi32_pd(_mm_setr_epi32(a.y.0, b.y.0, c.y.0, d.y.0)),
                scale,
            ),
        );
        _mm256_storeu_pd(
            tz.as_mut_ptr(),
            _mm256_mul_pd(
                _mm256_cvtepi32_pd(_mm_setr_epi32(a.z.0, b.z.0, c.z.0, d.z.0)),
                scale,
            ),
        );
        *dst.get_unchecked_mut(i) = FogSnap {
            origin_id: a.origin_id,
            active: a.active,
            x: tx[0],
            y: ty[0],
            z: tz[0],
        };
        *dst.get_unchecked_mut(i + 1) = FogSnap {
            origin_id: b.origin_id,
            active: b.active,
            x: tx[1],
            y: ty[1],
            z: tz[1],
        };
        *dst.get_unchecked_mut(i + 2) = FogSnap {
            origin_id: c.origin_id,
            active: c.active,
            x: tx[2],
            y: ty[2],
            z: tz[2],
        };
        *dst.get_unchecked_mut(i + 3) = FogSnap {
            origin_id: d.origin_id,
            active: d.active,
            x: tx[3],
            y: ty[3],
            z: tz[3],
        };
        i += 4;
    }
    while i < n {
        let f = src.get_unchecked(i);
        *dst.get_unchecked_mut(i) = FogSnap {
            origin_id: f.origin_id,
            active: f.active,
            x: fixed_to_f64(f.x),
            y: fixed_to_f64(f.y),
            z: fixed_to_f64(f.z),
        };
        i += 1;
    }
}

fn capture_into(snap: &mut RenderSnapshot, body: &PlayerBody, level: &Level, epoch: u64) {
    snap.level_epoch = epoch;
    snap.level_time = level.level_time;
    snap.view_x = fixed_to_f64(body.x);
    snap.view_y = fixed_to_f64(body.y);
    snap.view_z = derived_view_z(body, level);
    snap.body_angle = body.angle;
    snap.reactiontime = body.reactiontime;
    snap.ps_sx = fixed_to_f64(body.weapons.ps_sx);
    snap.ps_sy = fixed_to_f64(body.weapons.ps_sy);
    snap.ps_key = PspriteKey {
        ready_weapon: body.weapons.ready_weapon,
        state: body.weapons.ps_state,
    };

    let dispatch = simd::dispatch();
    snap.sectors
        .resize(level.sectors.len(), SectorSnap::default());
    // SAFETY: pure Fixed -> f64 snapshot conversion over equal-length slices.
    unsafe {
        (dispatch.capture_sectors)(&level.sectors, &mut snap.sectors);
    }

    snap.sides.resize(level.sides.len(), SideSnap::default());
    // SAFETY: pure Fixed -> f64 snapshot conversion over equal-length slices.
    unsafe {
        (dispatch.capture_sides)(&level.sides, &mut snap.sides);
    }

    snap.things.resize(
        level.things.len(),
        ThingSnap {
            active: false,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            angle: 0,
        },
    );
    // SAFETY: pure Fixed -> f64 snapshot conversion over equal-length slices.
    unsafe {
        (dispatch.capture_things)(&level.things, &mut snap.things);
    }

    snap.fogs.resize(
        level.teleport_fogs.len(),
        FogSnap {
            origin_id: 0,
            active: false,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    );
    // SAFETY: pure Fixed -> f64 snapshot conversion over equal-length slices.
    unsafe {
        (dispatch.capture_fogs)(&level.teleport_fogs, &mut snap.fogs);
    }
}

/// Per-collection dirty tracking for interpolation output.
///
/// Invariants:
/// - `at_curr[i]` is true iff `RenderFrameState` holds the current snapshot's
///   converted value for index `i`.
/// - `unsettled` uniquely lists indices with `at_curr == false` (including
///   every `dirty` index).
/// - `dirty` lists indices where the adjacent tic pair actually needs
///   interpolation/snap math (changed active values); all other indices are
///   settled directly from `curr` at most once per tic pair.
#[derive(Default)]
struct FrameSync {
    at_curr: Vec<bool>,
    dirty_flag: Vec<bool>,
    unsettled: Vec<usize>,
    dirty: Vec<usize>,
}

impl FrameSync {
    fn reset_all(&mut self, len: usize) {
        self.at_curr.clear();
        self.at_curr.resize(len, false);
        self.dirty_flag.clear();
        self.dirty_flag.resize(len, false);
        self.dirty.clear();
        self.unsettled.clear();
        self.unsettled.extend(0..len);
    }

    fn clear_dirty(&mut self) {
        for &i in &self.dirty {
            self.dirty_flag[i] = false;
        }
        self.dirty.clear();
    }

    fn begin_capture(&mut self, new_len: usize) {
        self.clear_dirty();
        let old_len = self.at_curr.len();
        if old_len < new_len {
            self.at_curr.resize(new_len, false);
            self.dirty_flag.resize(new_len, false);
            self.unsettled.extend(old_len..new_len);
        } else if new_len < old_len {
            self.at_curr.truncate(new_len);
            self.dirty_flag.truncate(new_len);
            self.unsettled.retain(|&i| i < new_len);
        }
    }

    #[inline]
    fn mark_dirty(&mut self, i: usize) {
        self.dirty.push(i);
        self.dirty_flag[i] = true;
        if self.at_curr[i] {
            self.at_curr[i] = false;
            self.unsettled.push(i);
        }
    }

    #[inline]
    fn mark_frame_unsettled(&mut self, i: usize) {
        if self.at_curr[i] {
            self.at_curr[i] = false;
            self.unsettled.push(i);
        }
    }

    /// Settle every non-dirty unsettled index directly from the current
    /// snapshot, leaving dirty indices for the interpolation loop.
    #[inline]
    fn settle_non_dirty<F: FnMut(usize)>(&mut self, mut copy: F) {
        let mut k = 0usize;
        while k < self.unsettled.len() {
            let i = self.unsettled[k];
            if self.dirty_flag[i] {
                k += 1;
                continue;
            }
            copy(i);
            self.at_curr[i] = true;
            self.unsettled.swap_remove(k);
        }
    }

    /// Settle every unsettled index from the current snapshot (snap-to-curr).
    #[inline]
    fn settle_all<F: FnMut(usize)>(&mut self, mut copy: F) {
        for k in 0..self.unsettled.len() {
            let i = self.unsettled[k];
            copy(i);
            self.at_curr[i] = true;
        }
        self.unsettled.clear();
    }
}

#[inline]
fn current_thing_frame(c: ThingSnap) -> ThingFrame {
    if !c.active {
        ThingFrame::default()
    } else {
        ThingFrame {
            active: true,
            x: c.x,
            y: c.y,
            z: c.z,
            angle: c.angle,
            angle_rad: bam_to_rad(c.angle),
        }
    }
}

#[inline]
fn interpolate_sector(p: SectorFrame, c: SectorFrame, frac: f64) -> SectorFrame {
    let floor = if (c.floor - p.floor).abs() > SECTOR_HEIGHT_SNAP {
        c.floor
    } else {
        lerp(p.floor, c.floor, frac)
    };
    let ceiling = if (c.ceiling - p.ceiling).abs() > SECTOR_HEIGHT_SNAP {
        c.ceiling
    } else {
        lerp(p.ceiling, c.ceiling, frac)
    };
    SectorFrame {
        floor,
        ceiling,
        floor_xoffs: lerp(p.floor_xoffs, c.floor_xoffs, frac),
        floor_yoffs: lerp(p.floor_yoffs, c.floor_yoffs, frac),
        ceiling_xoffs: lerp(p.ceiling_xoffs, c.ceiling_xoffs, frac),
        ceiling_yoffs: lerp(p.ceiling_yoffs, c.ceiling_yoffs, frac),
    }
}

/// Renderer-owned snapshot pair and output frame buffer.
pub struct RenderInterp {
    prev: RenderSnapshot,
    curr: RenderSnapshot,
    frame: RenderFrameState,
    sector_sync: FrameSync,
    side_sync: FrameSync,
    thing_sync: FrameSync,
    have_prev: bool,
    level_epoch: u64,
}

impl Default for RenderInterp {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderInterp {
    pub fn new() -> Self {
        Self {
            prev: RenderSnapshot::default(),
            curr: RenderSnapshot::default(),
            frame: RenderFrameState::default(),
            sector_sync: FrameSync::default(),
            side_sync: FrameSync::default(),
            thing_sync: FrameSync::default(),
            have_prev: false,
            level_epoch: 0,
        }
    }

    #[cfg(test)]
    pub fn level_epoch(&self) -> u64 {
        self.level_epoch
    }

    #[cfg(test)]
    pub fn has_previous(&self) -> bool {
        self.have_prev
    }

    /// Capture both snapshots from current simulation state and invalidate
    /// interpolation across this discontinuity. Bumps the renderer epoch so
    /// no old entity index can match a replacement level.
    pub fn snap_all(&mut self, body: &PlayerBody, level: &Level) {
        self.level_epoch = self.level_epoch.wrapping_add(1);
        capture_into(&mut self.curr, body, level, self.level_epoch);
        self.prev.clone_from(&self.curr);
        self.have_prev = false;
        self.sector_sync.reset_all(self.curr.sectors.len());
        self.side_sync.reset_all(self.curr.sides.len());
        self.thing_sync.reset_all(self.curr.things.len());
    }

    /// Move the last post-tic snapshot into `prev` before executing a tic.
    pub fn before_tic(&mut self) {
        self.prev.clone_from(&self.curr);
        self.have_prev = false;
        self.sector_sync.clear_dirty();
        self.side_sync.clear_dirty();
        self.thing_sync.clear_dirty();
    }

    /// Capture the post-tic state into `curr`; the adjacent pair is now valid
    /// for interpolation on subsequent render frames.
    pub fn after_tic(&mut self, body: &PlayerBody, level: &Level) {
        capture_into(&mut self.curr, body, level, self.level_epoch);
        self.have_prev = true;
        self.sector_sync.begin_capture(self.curr.sectors.len());
        for i in 0..self.curr.sectors.len() {
            let c = self.curr.sectors[i];
            if let Some(p) = self.prev.sectors.get(i).copied() {
                if p != c {
                    self.sector_sync.mark_dirty(i);
                }
            }
        }
        self.side_sync.begin_capture(self.curr.sides.len());
        for i in 0..self.curr.sides.len() {
            let c = self.curr.sides[i];
            if let Some(p) = self.prev.sides.get(i).copied() {
                if p != c {
                    self.side_sync.mark_dirty(i);
                }
            }
        }
        self.thing_sync.begin_capture(self.curr.things.len());
        for i in 0..self.curr.things.len() {
            let c = self.curr.things[i];
            // Any changed entry (including deactivation) must refresh the
            // frame; the dirty sample loop then applies active/teleport snaps.
            if let Some(p) = self.prev.things.get(i).copied() {
                if p != c {
                    self.thing_sync.mark_dirty(i);
                }
            }
        }
    }

    /// Produce the presentation frame at `frac` in `[0,1]` (clamped). Returns
    /// `curr` when no previous snapshot exists, on mismatched epochs, or at
    /// `frac = 1.0` (Uncapped Off / frozen states).
    #[cfg(test)]
    pub fn sample(&mut self, frac: f64) -> &RenderFrameState {
        self.sample_with_yaw(frac, None)
    }

    /// Like [`sample`](Self::sample), with an optional renderer-only yaw
    /// offset in legal `i16` turn-command units for live interactive mouse
    /// input. The camera faces the latest executed sim angle plus the pending
    /// requested turn, so mouse look responds immediately between tics while
    /// the simulation still consumes only legal tic commands. Passing `None`
    /// keeps the normal shortest-arc interpolation (demo playback, recording,
    /// death and other non-interactive states).
    pub fn sample_with_yaw(
        &mut self,
        frac: f64,
        immediate_yaw_units: Option<f64>,
    ) -> &RenderFrameState {
        let frac = if frac.is_finite() {
            frac.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let RenderInterp {
            prev,
            curr,
            frame,
            sector_sync,
            side_sync,
            thing_sync,
            have_prev,
            ..
        } = self;
        let prev: &RenderSnapshot = prev;
        let curr: &RenderSnapshot = curr;
        let use_curr = !*have_prev
            || frac >= 1.0
            || prev.level_epoch != curr.level_epoch;
        if use_curr {
            copy_snapshot_scalars(curr, frame);
            frame.sectors.resize(curr.sectors.len(), SectorFrame::default());
            sector_sync.settle_all(|i| {
                frame.sectors[i] = curr.sectors[i];
            });
            frame.sides.resize(curr.sides.len(), SideFrame::default());
            side_sync.settle_all(|i| {
                frame.sides[i] = curr.sides[i];
            });
            frame.things.resize(curr.things.len(), ThingFrame::default());
            thing_sync.settle_all(|i| {
                frame.things[i] = current_thing_frame(curr.things[i]);
            });
            copy_snapshot_fogs(curr, frame);
        } else {
            frame.level_epoch = curr.level_epoch;
            // Level time scroll snaps backward (level reset) and otherwise
            // advances fractionally between the adjacent tics.
            frame.render_level_time = if curr.level_time < prev.level_time {
                curr.level_time as f64
            } else {
                prev.level_time as f64
                    + frac * (curr.level_time - prev.level_time) as f64
            };

            // Player/body camera: snap player teleports; otherwise linear x/y,
            // derived view-z, and shortest-arc BAM facing. `EV_Teleport` also
            // raises `reactiontime` to 18 for the Vanilla freeze; use that as
            // an explicit teleport marker so short-distance teleports snap too.
            let pdx = curr.view_x - prev.view_x;
            let pdy = curr.view_y - prev.view_y;
            let p_teleport = pdx * pdx + pdy * pdy
                > TELEPORT_SNAP_DISTANCE * TELEPORT_SNAP_DISTANCE
                || curr.reactiontime > prev.reactiontime;
            if p_teleport {
                frame.view_x = curr.view_x;
                frame.view_y = curr.view_y;
                frame.view_z = curr.view_z;
                frame.body_angle = curr.body_angle;
            } else {
                frame.view_x = lerp(prev.view_x, curr.view_x, frac);
                frame.view_y = lerp(prev.view_y, curr.view_y, frac);
                frame.view_z = lerp(prev.view_z, curr.view_z, frac);
                frame.body_angle = interp_bam(prev.body_angle, curr.body_angle, frac);
            }
            frame.body_angle_rad = bam_to_rad(frame.body_angle);

            // Psprites: snap pose on weapon-identity or hidden/visible
            // reset transitions; otherwise interpolate bob/raise/lower.
            let prev_hidden = prev.ps_key.state == StateNum::S_NULL;
            let curr_hidden = curr.ps_key.state == StateNum::S_NULL;
            let ps_snap = prev.ps_key.ready_weapon != curr.ps_key.ready_weapon
                || prev_hidden != curr_hidden;
            if ps_snap {
                frame.ps_sx = curr.ps_sx;
                frame.ps_sy = curr.ps_sy;
            } else {
                frame.ps_sx = lerp(prev.ps_sx, curr.ps_sx, frac);
                frame.ps_sy = lerp(prev.ps_sy, curr.ps_sy, frac);
            }

            frame.sectors.resize(curr.sectors.len(), SectorFrame::default());
            sector_sync.settle_non_dirty(|i| {
                frame.sectors[i] = curr.sectors[i];
            });
            let dirty_len = sector_sync.dirty.len();
            for k in 0..dirty_len {
                let i = sector_sync.dirty[k];
                let c = curr.sectors[i];
                let p = prev.sectors.get(i).copied().unwrap_or(c);
                sector_sync.mark_frame_unsettled(i);
                frame.sectors[i] = if p == c {
                    c
                } else {
                    interpolate_sector(p, c, frac)
                };
            }

            frame.sides.resize(curr.sides.len(), SideFrame::default());
            side_sync.settle_non_dirty(|i| {
                frame.sides[i] = curr.sides[i];
            });
            let dirty_len = side_sync.dirty.len();
            for k in 0..dirty_len {
                let i = side_sync.dirty[k];
                let c = curr.sides[i];
                let p = prev.sides.get(i).copied().unwrap_or(c);
                side_sync.mark_frame_unsettled(i);
                frame.sides[i] = if p == c {
                    c
                } else {
                    SideFrame {
                        texture_offset: lerp(p.texture_offset, c.texture_offset, frac),
                        row_offset: lerp(p.row_offset, c.row_offset, frac),
                    }
                };
            }

            frame.things.resize(curr.things.len(), ThingFrame::default());
            thing_sync.settle_non_dirty(|i| {
                frame.things[i] = current_thing_frame(curr.things[i]);
            });
            let dirty_len = thing_sync.dirty.len();
            for k in 0..dirty_len {
                let i = thing_sync.dirty[k];
                let c = curr.things[i];
                let p = prev.things.get(i).copied();
                thing_sync.mark_frame_unsettled(i);
                let out = &mut frame.things[i];
                out.active = c.active;
                if !c.active {
                    *out = ThingFrame::default();
                    continue;
                }
                let Some(p) = p.filter(|p| p.active) else {
                    // Newly spawned/reactivated entry snaps to current.
                    *out = current_thing_frame(c);
                    continue;
                };
                if p == c {
                    *out = current_thing_frame(c);
                    continue;
                }
                let dx = c.x - p.x;
                let dy = c.y - p.y;
                let dz = c.z - p.z;
                let teleport = dx * dx + dy * dy + dz * dz
                    > TELEPORT_SNAP_DISTANCE * TELEPORT_SNAP_DISTANCE;
                let angle = if teleport {
                    c.angle
                } else {
                    interp_bam(p.angle, c.angle, frac)
                };
                *out = ThingFrame {
                    active: true,
                    x: if teleport { c.x } else { lerp(p.x, c.x, frac) },
                    y: if teleport { c.y } else { lerp(p.y, c.y, frac) },
                    z: if teleport { c.z } else { lerp(p.z, c.z, frac) },
                    angle,
                    angle_rad: bam_to_rad(angle),
                };
            }

            // Teleport fogs: match by stable origin_id across compaction.
            // Fog counts are small and their list can compact, so this stays a
            // direct matched pass rather than index-dirty tracking.
            frame.fogs.resize(curr.fogs.len(), FogFrame::default());
            for i in 0..curr.fogs.len() {
                let c = curr.fogs[i];
                let out = &mut frame.fogs[i];
                if !c.active {
                    *out = FogFrame::default();
                    continue;
                }
                let Some(p) = prev
                    .fogs
                    .iter()
                    .find(|p| p.active && p.origin_id == c.origin_id)
                    .copied()
                else {
                    *out = FogFrame {
                        origin_id: c.origin_id,
                        active: true,
                        x: c.x,
                        y: c.y,
                        z: c.z,
                    };
                    continue;
                };
                if p == c {
                    *out = FogFrame {
                        origin_id: c.origin_id,
                        active: true,
                        x: c.x,
                        y: c.y,
                        z: c.z,
                    };
                    continue;
                }
                let dx = c.x - p.x;
                let dy = c.y - p.y;
                let dz = c.z - p.z;
                let teleport = dx * dx + dy * dy + dz * dz
                    > TELEPORT_SNAP_DISTANCE * TELEPORT_SNAP_DISTANCE;
                *out = FogFrame {
                    origin_id: c.origin_id,
                    active: true,
                    x: if teleport { c.x } else { lerp(p.x, c.x, frac) },
                    y: if teleport { c.y } else { lerp(p.y, c.y, frac) },
                    z: if teleport { c.z } else { lerp(p.z, c.z, frac) },
                };
            }
        }
        // While the simulation is in a post-teleport freeze (`reactiontime >
        // 0`), `P_MovePlayer` ignores turn commands. Do not project unexecuted
        // mouse input onto the view; otherwise the screen turns and then snaps
        // back when the ignored tic is corrected.
        let yaw_accepted = curr.reactiontime <= 0;
        if let Some(units) = immediate_yaw_units.filter(|u| u.is_finite() && yaw_accepted) {
            // One `i16` `angle_turn` unit is the BAM high word (`<< 16`).
            // Base the immediate view on the latest executed sim angle (not
            // the one-tic-behind interpolated angle): pending requested turn
            // is the difference between that executed angle and the player's
            // requested total. When a tic consumes part of the pending turn,
            // `curr.body_angle` advances by the emitted command while the
            // pending carry shrinks by the same amount, so the visible angle
            // stays continuous instead of stepping backward at tic boundaries.
            let offset_bam = (units * 65536.0).rem_euclid(4_294_967_296.0) as u32;
            frame.body_angle = curr.body_angle.wrapping_add(offset_bam);
            frame.body_angle_rad = bam_to_rad(frame.body_angle);
        }
        frame
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn copy_snapshot_scalars(snap: &RenderSnapshot, frame: &mut RenderFrameState) {
    frame.level_epoch = snap.level_epoch;
    frame.render_level_time = snap.level_time as f64;
    frame.view_x = snap.view_x;
    frame.view_y = snap.view_y;
    frame.view_z = snap.view_z;
    frame.body_angle = snap.body_angle;
    frame.body_angle_rad = bam_to_rad(snap.body_angle);
    frame.ps_sx = snap.ps_sx;
    frame.ps_sy = snap.ps_sy;
}

fn copy_snapshot_fogs(snap: &RenderSnapshot, frame: &mut RenderFrameState) {
    frame.fogs.resize(snap.fogs.len(), FogFrame::default());
    for (out, f) in frame.fogs.iter_mut().zip(snap.fogs.iter()) {
        *out = if f.active {
            FogFrame {
                origin_id: f.origin_id,
                active: true,
                x: f.x,
                y: f.y,
                z: f.z,
            }
        } else {
            FogFrame::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doom_sim::fixed::FRACUNIT;

    fn level_with_sector() -> Level {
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
        let mut blockmap = vec![0u8; 8];
        blockmap[4..6].copy_from_slice(&1i16.to_le_bytes());
        blockmap[6..8].copy_from_slice(&1i16.to_le_bytes());
        let vertexes = vec![
            MapVertex::from_map_units(-128, -128),
            MapVertex::from_map_units(128, -128),
            MapVertex::from_map_units(128, 128),
            MapVertex::from_map_units(-128, 128),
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
        let mut level = Level::from_map_lumps(&lumps).expect("minimal test level");
        level.level_time = 7;
        level
    }

    #[test]
    fn interpolation_shortest_arc_and_linear_camera() {
        let mut level = level_with_sector();
        let mut body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        body.weapons.ps_sx = Fixed(FRACUNIT);
        body.weapons.ps_sy = Fixed(FRACUNIT);
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);
        interp.before_tic();
        body.x = Fixed::from_int(10);
        body.y = Fixed::from_int(10);
        body.angle = 0x4000_0000; // +90 degrees BAM
        body.weapons.ps_sx = Fixed(FRACUNIT);
        body.weapons.ps_sy = Fixed(2 * FRACUNIT);
        level.level_time = 10;
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.5).clone();
        assert!((frame.view_x - 5.0).abs() < 1e-9);
        assert!((frame.view_y - 5.0).abs() < 1e-9);
        assert!((frame.body_angle_rad - std::f64::consts::FRAC_PI_2 * 0.5).abs() < 1e-4);
        assert!((frame.ps_sy - 1.5).abs() < 1e-9);
        assert!((frame.render_level_time - 8.5).abs() < 1e-9);
    }

    #[test]
    fn teleport_and_sector_jump_snap_instead_of_streaking() {
        let mut level = level_with_sector();
        let mut body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);
        interp.before_tic();
        body.x = Fixed::from_int(1024);
        level.sectors[0].floor_height = Fixed::from_int(200);
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.25);
        assert_eq!(frame.view_x, 1024.0);
        assert_eq!(frame.sector_floor(0), 200.0);
    }

    #[test]
    fn new_things_snap_and_inactive_disappear() {
        use doom_sim::info::MobjType;
        use doom_sim::mobj::spawn_mobj;
        use doom_sim::rng::DoomRng;
        let mut level = level_with_sector();
        let body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);
        interp.before_tic();
        let mut rng = DoomRng::new();
        let idx = spawn_mobj(
            &mut level,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::ZERO,
            MobjType::MT_BARREL,
            &mut rng,
        );
        level.things[idx].x = Fixed::from_int(20);
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.5);
        assert_eq!(frame.thing(idx).unwrap().x, 20.0);
        interp.before_tic();
        level.things[idx].x = Fixed::from_int(24);
        level.things[idx].active = false;
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.5);
        assert!(!frame.thing(idx).unwrap().active);
    }

    #[test]
    fn psprite_snaps_on_weapon_identity_change() {
        let level = level_with_sector();
        let mut body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);
        interp.before_tic();
        body.weapons.ps_sx = Fixed(FRACUNIT);
        body.weapons.ps_sy = Fixed::from_int(4);
        body.weapons.ready_weapon = 2;
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.25).clone();
        assert_eq!(frame.ps_sy, 4.0);
        assert_eq!(frame.ps_sx, 1.0);
    }

    #[test]
    fn snap_all_bumps_epoch_and_invalidates_previous() {
        let level = level_with_sector();
        let body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        let mut interp = RenderInterp::new();
        let e0 = interp.level_epoch();
        interp.snap_all(&body, &level);
        assert_ne!(interp.level_epoch(), e0);
        assert!(!interp.has_previous());
    }

    #[test]
    fn dirty_tracking_settles_moving_entries_and_use_curr_snaps_them() {
        use doom_sim::info::MobjType;
        use doom_sim::mobj::spawn_mobj;
        use doom_sim::rng::DoomRng;

        let mut level = level_with_sector();
        let body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        let mut rng = DoomRng::new();
        let idx = spawn_mobj(
            &mut level,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::ZERO,
            MobjType::MT_BARREL,
            &mut rng,
        );
        level.things[idx].x = Fixed::ZERO;
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);

        // Tic 1: both sector height and thing x move.
        interp.before_tic();
        level.sectors[0].floor_height = Fixed::from_int(64);
        level.things[idx].x = Fixed::from_int(20);
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.5);
        assert_eq!(frame.sector_floor(0), 32.0);
        assert_eq!(frame.thing(idx).unwrap().x, 10.0);

        // Tic 2: values stay unchanged. The fractionally interpolated entries
        // from the previous pair must settle to the exact current values.
        interp.before_tic();
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.25);
        assert_eq!(frame.sector_floor(0), 64.0);
        assert_eq!(frame.thing(idx).unwrap().x, 20.0);

        // Tic 3: move again, then alternate use_curr and fractional sampling.
        interp.before_tic();
        level.sectors[0].floor_height = Fixed::from_int(80);
        level.things[idx].x = Fixed::from_int(30);
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.25);
        assert_eq!(frame.sector_floor(0), 68.0);
        assert_eq!(frame.thing(idx).unwrap().x, 22.5);
        let frame = interp.sample(1.0);
        assert_eq!(frame.sector_floor(0), 80.0);
        assert_eq!(frame.thing(idx).unwrap().x, 30.0);
        let frame = interp.sample(0.75);
        assert_eq!(frame.sector_floor(0), 76.0);
        assert_eq!(frame.thing(idx).unwrap().x, 27.5);
    }

    #[test]
    fn immediate_yaw_uses_latest_executed_angle_and_stays_continuous() {
        let level = level_with_sector();
        let mut body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        body.angle = 0x1000_0000; // 22.5 degrees
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);
        interp.before_tic();
        // Tic emits 16384 i16 turn units (+90 degrees).
        let emitted_units = 16_384.0_f64;
        let emitted = 0x4000_0000u32;
        body.angle = body.angle.wrapping_add(emitted);
        interp.after_tic(&body, &level);

        // Normal interpolation is still one tic behind at frac = 0.25.
        let interp_angle = interp.sample(0.25).body_angle;
        assert_eq!(interp_angle, 0x1000_0000u32.wrapping_add(emitted / 4));

        // Immediate mode faces the latest executed angle plus pending turn;
        // it does not trail behind along the interpolated arc.
        let pending = 30_000.0_f64;
        let first = interp.sample_with_yaw(0.25, Some(pending)).clone();
        let expected_offset = (pending * 65536.0).rem_euclid(4_294_967_296.0) as u32;
        let expected = 0x1000_0000u32.wrapping_add(emitted).wrapping_add(expected_offset);
        assert_eq!(first.body_angle, expected);
        assert_ne!(first.body_angle, interp_angle);

        // The next tic emits another 16384 units and the carry shrinks by the
        // same amount: the visible total angle is unchanged across the tic.
        let prev_total = first.body_angle;
        interp.before_tic();
        body.angle = body.angle.wrapping_add(emitted);
        interp.after_tic(&body, &level);
        let second = interp
            .sample_with_yaw(0.75, Some(pending - emitted_units))
            .clone();
        assert_eq!(second.body_angle, prev_total);
    }

    #[test]
    fn angle_interpolation_takes_shortest_arc_across_bam_wrap() {
        let level = level_with_sector();
        let mut body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        body.angle = 0xF000_0000; // 337.5 degrees
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);
        interp.before_tic();
        body.angle = 0x1000_0000; // 22.5 degrees (+45 degrees across wrap)
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.5);
        assert_eq!(frame.body_angle, 0, "shortest arc should cross 0 degrees");
        assert!(frame.body_angle_rad.abs() < 1e-9);
    }

    #[test]
    fn teleport_fogs_match_by_origin_id_across_compaction() {
        use doom_sim::weapons::TeleportFog;
        let mut level = level_with_sector();
        let body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        let fog = |origin_id: u32, x: i32| TeleportFog {
            x: Fixed::from_int(x),
            y: Fixed::ZERO,
            z: Fixed::ZERO,
            step: 0,
            tics: 10,
            active: true,
            origin_id,
        };
        level.teleport_fogs.push(fog(42, 0));
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);
        interp.before_tic();
        level.teleport_fogs[0].x = Fixed::from_int(10);
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.5);
        assert_eq!(frame.fog(42).unwrap().x, 5.0);

        // Removing the old fog compacts index 0 to a different origin_id;
        // identity comes from origin_id, so the new fog snaps and the old one
        // disappears instead of interpolating across unrelated emitters.
        interp.before_tic();
        level.teleport_fogs.clear();
        level.teleport_fogs.push(fog(7, 30));
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.25);
        assert!(frame.fog(42).is_none());
        assert_eq!(frame.fog(7).unwrap().x, 30.0);
    }

    #[test]
    fn short_distance_teleport_snaps_from_reactiontime_freeze() {
        let level = level_with_sector();
        let mut body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);
        interp.before_tic();
        // Teleport destination close enough to pass the distance heuristic,
        // but `EV_Teleport` sets `reactiontime = 18` and a new facing angle.
        body.x = Fixed::from_int(64);
        body.y = Fixed::from_int(32);
        body.angle = 0x4000_0000;
        body.reactiontime = 18;
        interp.after_tic(&body, &level);
        let frame = interp.sample(0.25);
        assert_eq!(frame.view_x, 64.0);
        assert_eq!(frame.view_y, 32.0);
        assert_eq!(frame.body_angle, 0x4000_0000);
    }

    #[test]
    fn immediate_yaw_is_ignored_during_teleport_freeze() {
        let level = level_with_sector();
        let mut body = PlayerBody::spawn(
            Fixed::from_int(0),
            Fixed::from_int(0),
            Fixed(0),
            Fixed(128 * FRACUNIT),
            0,
        );
        let mut interp = RenderInterp::new();
        interp.snap_all(&body, &level);
        interp.before_tic();
        body.angle = 0x2000_0000;
        body.reactiontime = 17;
        interp.after_tic(&body, &level);
        // Unaccepted pending turn must not be projected while frozen.
        let frozen = interp.sample_with_yaw(0.25, Some(16_384.0)).clone();
        assert_eq!(frozen.body_angle, 0x2000_0000);
        // Once the freeze ends, immediate yaw applies normally again.
        interp.before_tic();
        body.reactiontime = 0;
        interp.after_tic(&body, &level);
        let live = interp.sample_with_yaw(0.25, Some(16_384.0)).clone();
        assert_eq!(live.body_angle, 0x6000_0000);
    }

    #[test]
    fn capture_conversion_kernels_match_scalar_across_tiers() {
        use crate::render::simd::{self, SimdDispatch};
        use doom_sim::rng::DoomRng;

        let mut level = level_with_sector();
        let sec0 = level.sectors[0].clone();
        let raw_vals = [
            0i32,
            1,
            -1,
            65536,
            -65536,
            123_456_789,
            -987_654_321,
            i32::MAX,
            i32::MIN,
            0x3FFF_FFFF,
            -0x2000_0001,
        ];
        let mut sectors = Vec::new();
        for i in 0..11usize {
            let mut s = sec0.clone();
            s.floor_height = Fixed(raw_vals[i]);
            s.ceiling_height = Fixed(raw_vals[(i + 1) % 11]);
            s.floor_xoffs = Fixed(raw_vals[(i + 2) % 11]);
            s.floor_yoffs = Fixed(raw_vals[(i + 3) % 11]);
            s.ceiling_xoffs = Fixed(raw_vals[(i + 4) % 11]);
            s.ceiling_yoffs = Fixed(raw_vals[(i + 5) % 11]);
            sectors.push(s);
        }

        let mut sides = Vec::new();
        for i in 0..11usize {
            sides.push(SideDef {
                texture_offset: Fixed(raw_vals[(i + 3) % 11]),
                row_offset: Fixed(raw_vals[(i + 7) % 11]),
                top_tex: [0; 8],
                bottom_tex: [0; 8],
                mid_tex: [0; 8],
                sector: i,
                special: i as i32,
            });
        }

        let mut rng = DoomRng::new();
        let idx = doom_sim::mobj::spawn_mobj(
            &mut level,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::ZERO,
            doom_sim::info::MobjType::MT_BARREL,
            &mut rng,
        );
        let base_thing = level.things[idx];
        let mut things = Vec::new();
        for i in 0..11usize {
            let mut th = base_thing;
            th.active = i % 3 != 0;
            th.x = Fixed(raw_vals[(i + 1) % 11]);
            th.y = Fixed(raw_vals[(i + 4) % 11]);
            th.z = Fixed(raw_vals[(i + 6) % 11]);
            th.angle = (i as u32).wrapping_mul(0x1F1F_1F1F);
            things.push(th);
        }

        let mut fogs = Vec::new();
        for i in 0..11usize {
            fogs.push(TeleportFog {
                x: Fixed(raw_vals[(i + 2) % 11]),
                y: Fixed(raw_vals[(i + 5) % 11]),
                z: Fixed(raw_vals[(i + 8) % 11]),
                step: i as u8,
                tics: i as i16,
                active: i % 4 != 0,
                origin_id: 0x1000 + i as u32,
            });
        }

        let lengths = [0usize, 1, 2, 3, 4, 5, 7, 9, 11];
        for level in simd::supported_levels() {
            let d = SimdDispatch::for_level(level);
            for &len in &lengths {
                let mut want = vec![SectorSnap::default(); len];
                let mut got = vec![SectorSnap::default(); len];
                // SAFETY: pure Fixed -> f64 conversion over equal slices.
                unsafe {
                    capture_sectors_scalar(&sectors[..len], &mut want);
                    (d.capture_sectors)(&sectors[..len], &mut got);
                }
                assert_eq!(got, want, "sectors level={} len={len}", level.name());

                let mut want = vec![SideSnap::default(); len];
                let mut got = vec![SideSnap::default(); len];
                // SAFETY: pure Fixed -> f64 conversion over equal slices.
                unsafe {
                    capture_sides_scalar(&sides[..len], &mut want);
                    (d.capture_sides)(&sides[..len], &mut got);
                }
                assert_eq!(got, want, "sides level={} len={len}", level.name());

                let mut want = vec![
                    ThingSnap {
                        active: false,
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                        angle: 0,
                    };
                    len
                ];
                let mut got = want.clone();
                // SAFETY: pure Fixed -> f64 conversion over equal slices.
                unsafe {
                    capture_things_scalar(&things[..len], &mut want);
                    (d.capture_things)(&things[..len], &mut got);
                }
                assert_eq!(got, want, "things level={} len={len}", level.name());

                let mut want = vec![
                    FogSnap {
                        origin_id: 0,
                        active: false,
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                    };
                    len
                ];
                let mut got = want.clone();
                // SAFETY: pure Fixed -> f64 conversion over equal slices.
                unsafe {
                    capture_fogs_scalar(&fogs[..len], &mut want);
                    (d.capture_fogs)(&fogs[..len], &mut got);
                }
                assert_eq!(got, want, "fogs level={} len={len}", level.name());
            }
        }
    }
}
