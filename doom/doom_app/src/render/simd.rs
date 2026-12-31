//! Single-threaded x86-64 SIMD feature detection and bit-exact kernel dispatch.
//!
//! CPU features are detected once into a `OnceLock`-cached [`SimdDispatch`].
//! Every kernel in the dispatch table must be mathematically bit-identical to
//! its `Scalar` reference. `VUDU_SIMD` is parsed in `doom_app` startup/profile
//! setup and pushed here through [`set_simd_override`]; this module performs no
//! environment or OS I/O of its own.

use std::sync::OnceLock;

use crate::render::interp::{
    CaptureFogsFn, CaptureSectorsFn, CaptureSidesFn, CaptureThingsFn,
    capture_fogs_avx, capture_fogs_scalar, capture_fogs_sse2,
    capture_sectors_avx, capture_sectors_scalar, capture_sectors_sse2,
    capture_sides_avx, capture_sides_scalar, capture_sides_sse2,
    capture_things_avx, capture_things_scalar, capture_things_sse2,
};
use crate::render::{
    BuildNearestPal5BitFn, CopyPixelsFn, FillFlat64RowFn, FillPixelsFn,
    LerpRgbRowFn, NearestPalIndexFn,
    build_nearest_pal_5bit_avx2, build_nearest_pal_5bit_scalar, build_nearest_pal_5bit_sse2,
    build_nearest_pal_5bit_sse41, copy_pixels_avx, copy_pixels_scalar, copy_pixels_sse2,
    fill_flat_64_row_avx2_loads, fill_flat_64_row_scalar, fill_flat_64_row_sse41,
    fill_pixels_avx, fill_pixels_scalar, fill_pixels_sse2, lerp_rgb_row_avx2,
    lerp_rgb_row_scalar, lerp_rgb_row_sse2,
    lerp_rgb_row_sse41, nearest_pal_index_avx2, nearest_pal_index_scalar,
    nearest_pal_index_sse2, nearest_pal_index_sse41,
};
use crate::render::textures::{
    SynthesizeTranmapFn, synthesize_boom_tranmap_avx2, synthesize_boom_tranmap_scalar,
    synthesize_boom_tranmap_sse41,
};
use crate::render::viewport::{
    BrightLookup, ClipFinalizeFn, ClipHeightsecFn, ClipMergeFn,
    DrawSegFilterOutFn, DrawSegFilterSeenFn, FlatSample4Fn, MaxDirFn,
    PlaneSpanMarkedFn, PrepareDirectionsFn, PrepareInvDyFn, PrepareSkyColOffsetsFn,
    PrepareSkyColsLinearFn, PrepareSkyColsThetaFn, SkyRunFn,
    SolidOccludedFn, SegPrecull4Fn, SegProject4Fn, SegTransformFn,
    ThingCull4Fn, VisplaneSkipFn, clip_finalize_avx2, clip_finalize_scalar,
    clip_finalize_sse2, clip_heightsec_avx2, clip_heightsec_scalar,
    clip_heightsec_sse2, clip_merge_avx2, clip_merge_scalar, clip_merge_sse2,
    clip_merge_sse41, drawseg_filter_out_avx, drawseg_filter_out_scalar,
    drawseg_filter_out_sse2, drawseg_filter_seen_avx,
    drawseg_filter_seen_scalar, drawseg_filter_seen_sse2, flat_sample4_avx,
    flat_sample4_avx2, flat_sample4_scalar, flat_sample4_sse2, flat_sample4_sse41,
    max_dir_avx, max_dir_scalar, max_dir_sse2, prepare_directions_avx,
    prepare_directions_scalar, prepare_directions_sse2,
    prepare_sky_col_offsets_avx2, prepare_sky_col_offsets_scalar,
    prepare_sky_col_offsets_sse41, prepare_sky_cols_linear_avx,
    prepare_sky_cols_linear_scalar, prepare_sky_cols_linear_sse41,
    prepare_sky_cols_theta_avx, prepare_sky_cols_theta_scalar,
    prepare_inv_dy_avx, prepare_inv_dy_scalar, prepare_inv_dy_sse2,
    prepare_sky_cols_theta_sse41, render_flat_row_avx2,
    render_flat_row_scalar,
    render_flat_row_sse2, render_flat_row_sse41, render_sky_run_avx,
    render_sky_run_avx2, render_sky_run_scalar, render_sky_run_sse2,
    render_sky_run_sse41, f64_to_u6_58_fma, f64_to_u6_58_scalar,
    plane_span_marked_avx, plane_span_marked_avx2, plane_span_marked_scalar,
    plane_span_marked_sse2, plane_span_marked_sse41, seg_project4_avx,
    seg_precull4_avx, seg_precull4_scalar, seg_project4_scalar, seg_project4_sse41,
    seg_transform_avx, seg_transform_scalar, seg_transform_sse3, solid_occluded_avx2,
    solid_occluded_scalar, solid_occluded_sse2, thing_cull4_avx, thing_cull4_scalar,
    thing_cull4_sse2, visplane_skip_avx2, visplane_skip_scalar, visplane_skip_sse2,
};

/// Ordered ISA tiers supported by the dispatch system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub(crate) enum SimdLevel {
    Scalar = 0,
    Sse2,
    Sse3,
    Ssse3,
    Sse41,
    Sse42,
    Avx,
    AvxFma,
    Avx2,
    Avx2Fma,
}

impl SimdLevel {
    pub(crate) const ALL: [SimdLevel; 10] = [
        SimdLevel::Scalar,
        SimdLevel::Sse2,
        SimdLevel::Sse3,
        SimdLevel::Ssse3,
        SimdLevel::Sse41,
        SimdLevel::Sse42,
        SimdLevel::Avx,
        SimdLevel::AvxFma,
        SimdLevel::Avx2,
        SimdLevel::Avx2Fma,
    ];

    #[cfg(test)]
    pub(crate) fn name(self) -> &'static str {
        match self {
            SimdLevel::Scalar => "scalar",
            SimdLevel::Sse2 => "sse2",
            SimdLevel::Sse3 => "sse3",
            SimdLevel::Ssse3 => "ssse3",
            SimdLevel::Sse41 => "sse41",
            SimdLevel::Sse42 => "sse42",
            SimdLevel::Avx => "avx",
            SimdLevel::AvxFma => "avxfma",
            SimdLevel::Avx2 => "avx2",
            SimdLevel::Avx2Fma => "avx2fma",
        }
    }

    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let t = raw.trim().to_ascii_lowercase().replace(['.', '_', '-'], "");
        match t.as_str() {
            "scalar" | "none" | "off" | "0" => Some(SimdLevel::Scalar),
            "sse2" => Some(SimdLevel::Sse2),
            "sse3" => Some(SimdLevel::Sse3),
            "ssse3" => Some(SimdLevel::Ssse3),
            "sse41" => Some(SimdLevel::Sse41),
            "sse42" => Some(SimdLevel::Sse42),
            "avx" => Some(SimdLevel::Avx),
            "avxfma" => Some(SimdLevel::AvxFma),
            "avx2" => Some(SimdLevel::Avx2),
            "avx2fma" => Some(SimdLevel::Avx2Fma),
            _ => None,
        }
    }

    fn from_u8(value: u8) -> Option<Self> {
        Self::ALL.get(value as usize).copied()
    }

    fn prev(self) -> Self {
        match self {
            SimdLevel::Scalar => SimdLevel::Scalar,
            SimdLevel::Sse2 => SimdLevel::Scalar,
            SimdLevel::Sse3 | SimdLevel::Ssse3 | SimdLevel::Sse41 => SimdLevel::Sse2,
            SimdLevel::Sse42 => SimdLevel::Sse41,
            SimdLevel::Avx | SimdLevel::AvxFma => SimdLevel::Sse42,
            SimdLevel::Avx2 | SimdLevel::Avx2Fma => SimdLevel::Avx,
        }
    }
}

/// Detected host CPU feature flags (x86-64). Non-x86 builds expose all false
/// and resolve every kernel to the exact scalar reference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SimdCaps {
    pub sse2: bool,
    pub sse3: bool,
    pub ssse3: bool,
    pub sse41: bool,
    pub sse42: bool,
    pub popcnt: bool,
    pub avx: bool,
    pub fma: bool,
    pub avx2: bool,
    pub bmi1: bool,
    pub bmi2: bool,
}

impl SimdCaps {
    pub(crate) fn detect() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            Self {
                sse2: std::arch::is_x86_feature_detected!("sse2"),
                sse3: std::arch::is_x86_feature_detected!("sse3"),
                ssse3: std::arch::is_x86_feature_detected!("ssse3"),
                sse41: std::arch::is_x86_feature_detected!("sse4.1"),
                sse42: std::arch::is_x86_feature_detected!("sse4.2"),
                popcnt: std::arch::is_x86_feature_detected!("popcnt"),
                avx: std::arch::is_x86_feature_detected!("avx"),
                fma: std::arch::is_x86_feature_detected!("fma"),
                avx2: std::arch::is_x86_feature_detected!("avx2"),
                bmi1: std::arch::is_x86_feature_detected!("bmi1"),
                bmi2: std::arch::is_x86_feature_detected!("bmi2"),
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            Self::default()
        }
    }

    pub(crate) fn supports(self, level: SimdLevel) -> bool {
        match level {
            SimdLevel::Scalar => true,
            SimdLevel::Sse2 => self.sse2,
            SimdLevel::Sse3 => self.sse3,
            SimdLevel::Ssse3 => self.ssse3,
            SimdLevel::Sse41 => self.sse41,
            SimdLevel::Sse42 => self.sse42,
            SimdLevel::Avx => self.avx,
            SimdLevel::AvxFma => self.avx && self.fma,
            // AVX2 kernels use SSE4.1 extract instructions on their vectorized tails.
            SimdLevel::Avx2 => self.avx2 && self.sse41,
            SimdLevel::Avx2Fma => self.avx2 && self.sse41 && self.fma,
        }
    }

    pub(crate) fn max_level(self) -> SimdLevel {
        for level in SimdLevel::ALL.into_iter().rev() {
            if self.supports(level) {
                return level;
            }
        }
        SimdLevel::Scalar
    }

    fn clamp_level(self, mut level: SimdLevel) -> SimdLevel {
        while level != SimdLevel::Scalar && !self.supports(level) {
            level = level.prev();
        }
        level
    }
}

pub(crate) fn caps() -> SimdCaps {
    static CAPS: OnceLock<SimdCaps> = OnceLock::new();
    *CAPS.get_or_init(SimdCaps::detect)
}

/// All host-supported levels in ascending order, for exhaustive tier-parity tests.
#[cfg(test)]
pub(crate) fn supported_levels() -> Vec<SimdLevel> {
    let caps = caps();
    SimdLevel::ALL
        .into_iter()
        .filter(|&level| caps.supports(level))
        .collect()
}

/// Highest host-supported tier, for full-frame parity checks.
#[cfg(test)]
pub(crate) fn max_detected() -> SimdLevel {
    caps().max_level()
}

/// Resolved function-pointer table for one ISA tier. Plain function pointers
/// keep every hot call dispatch-free after the outer call-site lookup.
pub(crate) struct SimdDispatch {
    #[allow(dead_code)]
    pub level: SimdLevel,
    pub to_u6_58: unsafe fn(f64) -> u64,
    /// Indexed by `(BRIGHT as usize) * 2 + TRACK as usize`.
    pub flat_row: [FlatRowFn; 4],
    /// Indexed by `(TRACK << 2) | (CYL << 1) | POW2`.
    pub sky_run: [SkyRunFn; 8],
    pub visplane_skip: VisplaneSkipFn,
    pub plane_span_marked: PlaneSpanMarkedFn,
    pub solid_occluded: SolidOccludedFn,
    pub seg_transform: SegTransformFn,
    /// Batch 4-column vertical projection for `render_seg`; scalar when the
    /// tier lacks SSE4.1 (callers gate on `level >= Sse41`).
    pub seg_project4: SegProject4Fn,
    /// Batch 4-seg early-reject pre-cull for `render_subsector`; scalar when
    /// the tier lacks AVX (callers gate on `level >= Avx`).
    pub seg_precull4: SegPrecull4Fn,
    pub drawseg_filter_out: DrawSegFilterOutFn,
    pub drawseg_filter_seen: DrawSegFilterSeenFn,
    pub clip_merge: ClipMergeFn,
    pub clip_heightsec: ClipHeightsecFn,
    pub clip_finalize: ClipFinalizeFn,
    pub thing_cull4: ThingCull4Fn,
    pub lerp_rgb_row: LerpRgbRowFn,
    pub nearest_pal_index: NearestPalIndexFn,
    pub build_nearest_pal_5bit: BuildNearestPal5BitFn,
    pub synthesize_tranmap: SynthesizeTranmapFn,
    pub flat_sample4: FlatSample4Fn,
    pub prepare_directions: PrepareDirectionsFn,
    pub prepare_sky_cols_linear: PrepareSkyColsLinearFn,
    pub prepare_sky_cols_theta: PrepareSkyColsThetaFn,
    pub prepare_sky_col_offsets: PrepareSkyColOffsetsFn,
    pub prepare_inv_dy: PrepareInvDyFn,
    pub max_dir: MaxDirFn,
    pub fill_pixels: FillPixelsFn,
    pub copy_pixels: CopyPixelsFn,
    pub fill_flat_64_row: FillFlat64RowFn,
    pub capture_sectors: CaptureSectorsFn,
    pub capture_sides: CaptureSidesFn,
    pub capture_things: CaptureThingsFn,
    pub capture_fogs: CaptureFogsFn,
}

type FlatRowFn = for<'t, 'm> unsafe fn(
    &[u8; 4096],
    &[u32; 256],
    &[u8; 256],
    &BrightLookup<'t, 'm>,
    u64,
    u64,
    u64,
    u64,
    &mut [u32],
    &mut [u8],
);

macro_rules! flat_rows_for {
    ($func:ident) => {
        [
            $func::<false, false> as FlatRowFn,
            $func::<false, true> as FlatRowFn,
            $func::<true, false> as FlatRowFn,
            $func::<true, true> as FlatRowFn,
        ]
    };
}

macro_rules! sky_runs_for {
    ($func:ident) => {
        [
            $func::<false, false, false> as SkyRunFn,
            $func::<false, false, true> as SkyRunFn,
            $func::<false, true, false> as SkyRunFn,
            $func::<false, true, true> as SkyRunFn,
            $func::<true, false, false> as SkyRunFn,
            $func::<true, false, true> as SkyRunFn,
            $func::<true, true, false> as SkyRunFn,
            $func::<true, true, true> as SkyRunFn,
        ]
    };
}

impl SimdDispatch {
    /// Build the table for a concrete tier. Unsupported tiers are clamped down
    /// to the best host-supported level before kernels are selected.
    #[cfg(test)]
    pub(crate) fn for_level(level: SimdLevel) -> Self {
        let caps = caps();
        Self::build(caps.clamp_level(level))
    }

    fn build(level: SimdLevel) -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            let to_u6_58 = match level {
                SimdLevel::AvxFma | SimdLevel::Avx2Fma => f64_to_u6_58_fma as unsafe fn(f64) -> u64,
                _ => f64_to_u6_58_scalar as unsafe fn(f64) -> u64,
            };
            let flat_row = if level >= SimdLevel::Avx2 {
                flat_rows_for!(render_flat_row_avx2)
            } else if level >= SimdLevel::Sse41 {
                flat_rows_for!(render_flat_row_sse41)
            } else if level >= SimdLevel::Sse2 {
                flat_rows_for!(render_flat_row_sse2)
            } else {
                flat_rows_for!(render_flat_row_scalar)
            };
            let sky_run = if level >= SimdLevel::Avx2 {
                sky_runs_for!(render_sky_run_avx2)
            } else if level >= SimdLevel::Avx {
                sky_runs_for!(render_sky_run_avx)
            } else if level >= SimdLevel::Sse41 {
                sky_runs_for!(render_sky_run_sse41)
            } else if level >= SimdLevel::Sse2 {
                sky_runs_for!(render_sky_run_sse2)
            } else {
                sky_runs_for!(render_sky_run_scalar)
            };
            let visplane_skip = if level >= SimdLevel::Avx2 {
                visplane_skip_avx2 as VisplaneSkipFn
            } else if level >= SimdLevel::Sse2 {
                visplane_skip_sse2 as VisplaneSkipFn
            } else {
                visplane_skip_scalar as VisplaneSkipFn
            };
            let plane_span_marked = if level >= SimdLevel::Avx2 {
                plane_span_marked_avx2 as PlaneSpanMarkedFn
            } else if level >= SimdLevel::Avx {
                plane_span_marked_avx as PlaneSpanMarkedFn
            } else if level >= SimdLevel::Sse41 {
                plane_span_marked_sse41 as PlaneSpanMarkedFn
            } else if level >= SimdLevel::Sse2 {
                plane_span_marked_sse2 as PlaneSpanMarkedFn
            } else {
                plane_span_marked_scalar as PlaneSpanMarkedFn
            };
            let solid_occluded = if level >= SimdLevel::Avx2 {
                solid_occluded_avx2 as SolidOccludedFn
            } else if level >= SimdLevel::Sse2 {
                solid_occluded_sse2 as SolidOccludedFn
            } else {
                solid_occluded_scalar as SolidOccludedFn
            };
            let seg_transform = if level >= SimdLevel::Avx {
                seg_transform_avx as SegTransformFn
            } else if level >= SimdLevel::Sse3 {
                seg_transform_sse3 as SegTransformFn
            } else {
                seg_transform_scalar as SegTransformFn
            };
            let seg_project4 = if level >= SimdLevel::Avx {
                seg_project4_avx as SegProject4Fn
            } else if level >= SimdLevel::Sse41 {
                seg_project4_sse41 as SegProject4Fn
            } else {
                seg_project4_scalar as SegProject4Fn
            };
            let seg_precull4 = if level >= SimdLevel::Avx {
                seg_precull4_avx as SegPrecull4Fn
            } else {
                seg_precull4_scalar as SegPrecull4Fn
            };
            let drawseg_filter_out = if level >= SimdLevel::Avx {
                drawseg_filter_out_avx as DrawSegFilterOutFn
            } else if level >= SimdLevel::Sse2 {
                drawseg_filter_out_sse2 as DrawSegFilterOutFn
            } else {
                drawseg_filter_out_scalar as DrawSegFilterOutFn
            };
            let drawseg_filter_seen = if level >= SimdLevel::Avx {
                drawseg_filter_seen_avx as DrawSegFilterSeenFn
            } else if level >= SimdLevel::Sse2 {
                drawseg_filter_seen_sse2 as DrawSegFilterSeenFn
            } else {
                drawseg_filter_seen_scalar as DrawSegFilterSeenFn
            };
            let clip_merge = if level >= SimdLevel::Avx2 {
                clip_merge_avx2 as ClipMergeFn
            } else if level >= SimdLevel::Sse41 {
                clip_merge_sse41 as ClipMergeFn
            } else if level >= SimdLevel::Sse2 {
                clip_merge_sse2 as ClipMergeFn
            } else {
                clip_merge_scalar as ClipMergeFn
            };
            let clip_heightsec = if level >= SimdLevel::Avx2 {
                clip_heightsec_avx2 as ClipHeightsecFn
            } else if level >= SimdLevel::Sse2 {
                clip_heightsec_sse2 as ClipHeightsecFn
            } else {
                clip_heightsec_scalar as ClipHeightsecFn
            };
            let clip_finalize = if level >= SimdLevel::Avx2 {
                clip_finalize_avx2 as ClipFinalizeFn
            } else if level >= SimdLevel::Sse2 {
                clip_finalize_sse2 as ClipFinalizeFn
            } else {
                clip_finalize_scalar as ClipFinalizeFn
            };
            let thing_cull4 = if level >= SimdLevel::Avx {
                thing_cull4_avx as ThingCull4Fn
            } else if level >= SimdLevel::Sse2 {
                thing_cull4_sse2 as ThingCull4Fn
            } else {
                thing_cull4_scalar as ThingCull4Fn
            };
            let lerp_rgb_row = if level >= SimdLevel::Avx2 {
                lerp_rgb_row_avx2 as LerpRgbRowFn
            } else if level >= SimdLevel::Sse41 {
                lerp_rgb_row_sse41 as LerpRgbRowFn
            } else if level >= SimdLevel::Sse2 {
                lerp_rgb_row_sse2 as LerpRgbRowFn
            } else {
                lerp_rgb_row_scalar as LerpRgbRowFn
            };
            let nearest_pal_index = if level >= SimdLevel::Avx2 {
                nearest_pal_index_avx2 as NearestPalIndexFn
            } else if level >= SimdLevel::Sse41 {
                nearest_pal_index_sse41 as NearestPalIndexFn
            } else if level >= SimdLevel::Sse2 {
                nearest_pal_index_sse2 as NearestPalIndexFn
            } else {
                nearest_pal_index_scalar as NearestPalIndexFn
            };
            let build_nearest_pal_5bit = if level >= SimdLevel::Avx2 {
                build_nearest_pal_5bit_avx2 as BuildNearestPal5BitFn
            } else if level >= SimdLevel::Sse41 {
                build_nearest_pal_5bit_sse41 as BuildNearestPal5BitFn
            } else if level >= SimdLevel::Sse2 {
                build_nearest_pal_5bit_sse2 as BuildNearestPal5BitFn
            } else {
                build_nearest_pal_5bit_scalar as BuildNearestPal5BitFn
            };
            let synthesize_tranmap = if level >= SimdLevel::Avx2 {
                synthesize_boom_tranmap_avx2 as SynthesizeTranmapFn
            } else if level >= SimdLevel::Sse41 {
                synthesize_boom_tranmap_sse41 as SynthesizeTranmapFn
            } else {
                synthesize_boom_tranmap_scalar as SynthesizeTranmapFn
            };
            let flat_sample4 = if level >= SimdLevel::Avx2 {
                flat_sample4_avx2 as FlatSample4Fn
            } else if level >= SimdLevel::Avx {
                flat_sample4_avx as FlatSample4Fn
            } else if level >= SimdLevel::Sse41 {
                flat_sample4_sse41 as FlatSample4Fn
            } else if level >= SimdLevel::Sse2 {
                flat_sample4_sse2 as FlatSample4Fn
            } else {
                flat_sample4_scalar as FlatSample4Fn
            };
            let prepare_directions = if level >= SimdLevel::Avx {
                prepare_directions_avx as PrepareDirectionsFn
            } else if level >= SimdLevel::Sse2 {
                prepare_directions_sse2 as PrepareDirectionsFn
            } else {
                prepare_directions_scalar as PrepareDirectionsFn
            };
            let prepare_sky_cols_linear = if level >= SimdLevel::Avx {
                prepare_sky_cols_linear_avx as PrepareSkyColsLinearFn
            } else if level >= SimdLevel::Sse41 {
                prepare_sky_cols_linear_sse41 as PrepareSkyColsLinearFn
            } else {
                prepare_sky_cols_linear_scalar as PrepareSkyColsLinearFn
            };
            let prepare_sky_cols_theta = if level >= SimdLevel::Avx {
                prepare_sky_cols_theta_avx as PrepareSkyColsThetaFn
            } else if level >= SimdLevel::Sse41 {
                prepare_sky_cols_theta_sse41 as PrepareSkyColsThetaFn
            } else {
                prepare_sky_cols_theta_scalar as PrepareSkyColsThetaFn
            };
            let prepare_sky_col_offsets = if level >= SimdLevel::Avx2 {
                prepare_sky_col_offsets_avx2 as PrepareSkyColOffsetsFn
            } else if level >= SimdLevel::Sse41 {
                prepare_sky_col_offsets_sse41 as PrepareSkyColOffsetsFn
            } else {
                prepare_sky_col_offsets_scalar as PrepareSkyColOffsetsFn
            };
            let prepare_inv_dy = if level >= SimdLevel::Avx {
                prepare_inv_dy_avx as PrepareInvDyFn
            } else if level >= SimdLevel::Sse2 {
                prepare_inv_dy_sse2 as PrepareInvDyFn
            } else {
                prepare_inv_dy_scalar as PrepareInvDyFn
            };
            let max_dir = if level >= SimdLevel::Avx {
                max_dir_avx as MaxDirFn
            } else if level >= SimdLevel::Sse2 {
                max_dir_sse2 as MaxDirFn
            } else {
                max_dir_scalar as MaxDirFn
            };
            let fill_pixels = if level >= SimdLevel::Avx {
                fill_pixels_avx as FillPixelsFn
            } else if level >= SimdLevel::Sse2 {
                fill_pixels_sse2 as FillPixelsFn
            } else {
                fill_pixels_scalar as FillPixelsFn
            };
            let copy_pixels = if level >= SimdLevel::Avx {
                copy_pixels_avx as CopyPixelsFn
            } else if level >= SimdLevel::Sse2 {
                copy_pixels_sse2 as CopyPixelsFn
            } else {
                copy_pixels_scalar as CopyPixelsFn
            };
            let fill_flat_64_row = if level >= SimdLevel::Avx2 {
                fill_flat_64_row_avx2_loads as FillFlat64RowFn
            } else if level >= SimdLevel::Sse41 {
                fill_flat_64_row_sse41 as FillFlat64RowFn
            } else {
                fill_flat_64_row_scalar as FillFlat64RowFn
            };
            let capture_sectors = if level >= SimdLevel::Avx {
                capture_sectors_avx as CaptureSectorsFn
            } else if level >= SimdLevel::Sse2 {
                capture_sectors_sse2 as CaptureSectorsFn
            } else {
                capture_sectors_scalar as CaptureSectorsFn
            };
            let capture_sides = if level >= SimdLevel::Avx {
                capture_sides_avx as CaptureSidesFn
            } else if level >= SimdLevel::Sse2 {
                capture_sides_sse2 as CaptureSidesFn
            } else {
                capture_sides_scalar as CaptureSidesFn
            };
            let capture_things = if level >= SimdLevel::Avx {
                capture_things_avx as CaptureThingsFn
            } else if level >= SimdLevel::Sse2 {
                capture_things_sse2 as CaptureThingsFn
            } else {
                capture_things_scalar as CaptureThingsFn
            };
            let capture_fogs = if level >= SimdLevel::Avx {
                capture_fogs_avx as CaptureFogsFn
            } else if level >= SimdLevel::Sse2 {
                capture_fogs_sse2 as CaptureFogsFn
            } else {
                capture_fogs_scalar as CaptureFogsFn
            };
            Self {
                level,
                to_u6_58,
                flat_row,
                sky_run,
                visplane_skip,
                plane_span_marked,
                solid_occluded,
                seg_transform,
                seg_project4,
                seg_precull4,
                drawseg_filter_out,
                drawseg_filter_seen,
                clip_merge,
                clip_heightsec,
                clip_finalize,
                thing_cull4,
                lerp_rgb_row,
                nearest_pal_index,
                build_nearest_pal_5bit,
                synthesize_tranmap,
                flat_sample4,
                prepare_directions,
                prepare_sky_cols_linear,
                prepare_sky_cols_theta,
                prepare_sky_col_offsets,
                prepare_inv_dy,
                max_dir,
                fill_pixels,
                copy_pixels,
                fill_flat_64_row,
                capture_sectors,
                capture_sides,
                capture_things,
                capture_fogs,
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            let _ = level;
            Self {
                level: SimdLevel::Scalar,
                to_u6_58: f64_to_u6_58_scalar as unsafe fn(f64) -> u64,
                flat_row: flat_rows_for!(render_flat_row_scalar),
                sky_run: sky_runs_for!(render_sky_run_scalar),
                visplane_skip: visplane_skip_scalar as VisplaneSkipFn,
                plane_span_marked: plane_span_marked_scalar as PlaneSpanMarkedFn,
                solid_occluded: solid_occluded_scalar as SolidOccludedFn,
                seg_transform: seg_transform_scalar as SegTransformFn,
                seg_project4: seg_project4_scalar as SegProject4Fn,
                seg_precull4: seg_precull4_scalar as SegPrecull4Fn,
                drawseg_filter_out: drawseg_filter_out_scalar as DrawSegFilterOutFn,
                drawseg_filter_seen: drawseg_filter_seen_scalar as DrawSegFilterSeenFn,
                clip_merge: clip_merge_scalar as ClipMergeFn,
                clip_heightsec: clip_heightsec_scalar as ClipHeightsecFn,
                clip_finalize: clip_finalize_scalar as ClipFinalizeFn,
                thing_cull4: thing_cull4_scalar as ThingCull4Fn,
                lerp_rgb_row: lerp_rgb_row_scalar as LerpRgbRowFn,
                nearest_pal_index: nearest_pal_index_scalar as NearestPalIndexFn,
                build_nearest_pal_5bit: build_nearest_pal_5bit_scalar as BuildNearestPal5BitFn,
                synthesize_tranmap: synthesize_boom_tranmap_scalar as SynthesizeTranmapFn,
                flat_sample4: flat_sample4_scalar as FlatSample4Fn,
                prepare_directions: prepare_directions_scalar as PrepareDirectionsFn,
                prepare_sky_cols_linear: prepare_sky_cols_linear_scalar as PrepareSkyColsLinearFn,
                prepare_sky_cols_theta: prepare_sky_cols_theta_scalar as PrepareSkyColsThetaFn,
                prepare_sky_col_offsets: prepare_sky_col_offsets_scalar as PrepareSkyColOffsetsFn,
                prepare_inv_dy: prepare_inv_dy_scalar as PrepareInvDyFn,
                max_dir: max_dir_scalar as MaxDirFn,
                fill_pixels: fill_pixels_scalar as FillPixelsFn,
                copy_pixels: copy_pixels_scalar as CopyPixelsFn,
                fill_flat_64_row: fill_flat_64_row_scalar as FillFlat64RowFn,
                capture_sectors: capture_sectors_scalar as CaptureSectorsFn,
                capture_sides: capture_sides_scalar as CaptureSidesFn,
                capture_things: capture_things_scalar as CaptureThingsFn,
                capture_fogs: capture_fogs_scalar as CaptureFogsFn,
            }
        }
    }
}

const NO_OVERRIDE: u8 = u8::MAX;
static OVERRIDE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(NO_OVERRIDE);
static DISPATCH: OnceLock<SimdDispatch> = OnceLock::new();

/// Set the startup `VUDU_SIMD` override. Must be called before the first
/// dispatch lookup; invalid/unsupported levels clamp down to the host tier.
pub(crate) fn set_simd_override(level: Option<SimdLevel>) {
    let encoded = level.map_or(NO_OVERRIDE, |l| l as u8);
    OVERRIDE.store(encoded, std::sync::atomic::Ordering::SeqCst);
}

fn production_dispatch() -> &'static SimdDispatch {
    DISPATCH.get_or_init(|| {
        let caps = caps();
        let encoded = OVERRIDE.load(std::sync::atomic::Ordering::SeqCst);
        let requested = SimdLevel::from_u8(encoded).unwrap_or_else(|| caps.max_level());
        SimdDispatch::build(caps.clamp_level(requested))
    })
}

#[cfg(test)]
thread_local! {
    static TEST_LEVEL: std::cell::Cell<Option<SimdLevel>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn test_tables() -> &'static [SimdDispatch; 10] {
    static TABLES: OnceLock<[SimdDispatch; 10]> = OnceLock::new();
    TABLES.get_or_init(|| std::array::from_fn(|i| SimdDispatch::for_level(SimdLevel::ALL[i])))
}

/// Test-only RAII override of the thread's active tier. Restores the previous
/// tier on drop; parallel tests on other threads are unaffected.
#[cfg(test)]
pub(crate) struct TestLevelGuard {
    prev: Option<SimdLevel>,
}

#[cfg(test)]
impl Drop for TestLevelGuard {
    fn drop(&mut self) {
        TEST_LEVEL.with(|slot| slot.set(self.prev));
    }
}

#[cfg(test)]
pub(crate) fn set_test_level(level: SimdLevel) -> TestLevelGuard {
    let prev = TEST_LEVEL.with(|slot| slot.replace(Some(level)));
    TestLevelGuard { prev }
}

#[cfg(test)]
pub(crate) fn dispatch() -> &'static SimdDispatch {
    match TEST_LEVEL.with(|slot| slot.get()) {
        Some(level) => &test_tables()[level as usize],
        None => production_dispatch(),
    }
}

#[cfg(not(test))]
pub(crate) fn dispatch() -> &'static SimdDispatch {
    production_dispatch()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simd_level_parse_aliases() {
        assert_eq!(SimdLevel::parse("scalar"), Some(SimdLevel::Scalar));
        assert_eq!(SimdLevel::parse(" SSE4.1 "), Some(SimdLevel::Sse41));
        assert_eq!(SimdLevel::parse("sse4-2"), Some(SimdLevel::Sse42));
        assert_eq!(SimdLevel::parse("avx_fma"), Some(SimdLevel::AvxFma));
        assert_eq!(SimdLevel::parse("AVX2FMA"), Some(SimdLevel::Avx2Fma));
        assert_eq!(SimdLevel::parse("bogus"), None);
    }

    #[test]
    fn dispatch_tables_clamp_and_select_supported_tiers() {
        let caps = caps();
        let max = caps.max_level();
        assert!(caps.supports(SimdLevel::Scalar));
        assert!(caps.supports(max));
        for level in SimdLevel::ALL {
            let table = SimdDispatch::for_level(level);
            assert!(caps.supports(table.level));
            assert!(table.level <= level);
        }
        // Exhaustive tier iteration is ordered and includes Scalar.
        let levels = supported_levels();
        assert_eq!(levels.first(), Some(&SimdLevel::Scalar));
        assert!(levels.windows(2).all(|w| w[0] < w[1]));
    }
}
