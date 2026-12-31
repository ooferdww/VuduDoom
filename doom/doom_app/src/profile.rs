//! Opt-in renderer/presentation profiling harness (Phase 0).
//!
//! Enabled strictly by `VUDU_PROFILE=1` parsed once at startup. When disabled,
//! the app passes `None` everywhere and this module never allocates, logs, or
//! samples clocks. The normal FPS counter/pacer timing contract is untouched:
//! phase profiling is descriptive telemetry only.

use std::alloc::{GlobalAlloc, Layout, System};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use vudu_platform::{PresentPath, PresentProfile};

use crate::render::simd::SimdLevel;
use crate::render::viewport::ViewportStats;
use crate::render::Framebuffer2dStats;

// ---------------------------------------------------------------------------
// Opt-in process allocator counter
// ---------------------------------------------------------------------------

static ALLOC_PROFILE_ACTIVE: AtomicBool = AtomicBool::new(false);
static ALLOC_PROFILE_EVENTS: AtomicUsize = AtomicUsize::new(0);
static ALLOC_PROFILE_BYTES: AtomicUsize = AtomicUsize::new(0);

/// Counting wrapper around the system allocator. The common path performs a
/// single relaxed atomic load; counters only move while a profiled frame is
/// active.
pub struct CountingAllocator;

#[inline]
fn record_alloc(size: usize) {
    if ALLOC_PROFILE_ACTIVE.load(Ordering::Relaxed) {
        ALLOC_PROFILE_EVENTS.fetch_add(1, Ordering::Relaxed);
        ALLOC_PROFILE_BYTES.fetch_add(size, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        System.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_alloc(new_size);
        System.realloc(ptr, layout, new_size)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

fn alloc_profile_begin() {
    ALLOC_PROFILE_EVENTS.store(0, Ordering::Relaxed);
    ALLOC_PROFILE_BYTES.store(0, Ordering::Relaxed);
    ALLOC_PROFILE_ACTIVE.store(true, Ordering::Relaxed);
}

fn alloc_profile_end() -> (u64, u64) {
    ALLOC_PROFILE_ACTIVE.store(false, Ordering::Relaxed);
    let events = ALLOC_PROFILE_EVENTS.load(Ordering::Relaxed) as u64;
    let bytes = ALLOC_PROFILE_BYTES.load(Ordering::Relaxed) as u64;
    (events, bytes)
}

// ---------------------------------------------------------------------------
// Frame tags / state filter
// ---------------------------------------------------------------------------

pub const TAG_GAMEPLAY: u32 = 1 << 0;
pub const TAG_AUTOMAP: u32 = 1 << 1;
pub const TAG_INTERMISSION: u32 = 1 << 2;
pub const TAG_FINALE: u32 = 1 << 3;
pub const TAG_TITLE: u32 = 1 << 4;
pub const TAG_WIPE: u32 = 1 << 5;
pub const TAG_MENU: u32 = 1 << 6;
pub const TAG_FLASH: u32 = 1 << 7;
const TAG_ALL: u32 = TAG_GAMEPLAY
    | TAG_AUTOMAP
    | TAG_INTERMISSION
    | TAG_FINALE
    | TAG_TITLE
    | TAG_WIPE
    | TAG_MENU
    | TAG_FLASH;

fn parse_state_filter(raw: &str) -> (u32, String) {
    let mut mask = 0u32;
    let mut names = Vec::new();
    for token in raw.split(',') {
        let t = token.trim().to_ascii_lowercase();
        if t.is_empty() {
            continue;
        }
        let tag = match t.as_str() {
            "all" => Some(TAG_ALL),
            "gameplay" => Some(TAG_GAMEPLAY),
            "automap" => Some(TAG_AUTOMAP),
            "intermission" => Some(TAG_INTERMISSION),
            "finale" => Some(TAG_FINALE),
            "title" | "demoscreen" => Some(TAG_TITLE),
            "wipe" => Some(TAG_WIPE),
            "menu" => Some(TAG_MENU),
            "flash" => Some(TAG_FLASH),
            _ => {
                eprintln!("VUDU_PROFILE_STATE: ignoring unknown state '{}'", token);
                None
            }
        };
        if let Some(tag) = tag {
            mask |= tag;
            names.push(t);
        }
    }
    if mask == 0 {
        (TAG_ALL, "all".to_string())
    } else {
        (mask, names.join("+"))
    }
}

fn parse_res(raw: &str) -> Option<(usize, usize)> {
    let (w, h) = raw.trim().split_once(['x', 'X'])?;
    let w = w.parse::<usize>().ok()?;
    let h = h.parse::<usize>().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

fn env_u64(name: &str) -> u64 {
    env::var(name)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

/// Startup-parsed profiling configuration. `enabled == false` is the complete
/// normal path: no timers, counters, allocator activity, or report files.
#[derive(Debug, Clone)]
pub struct ProfileConfig {
    pub enabled: bool,
    pub output: PathBuf,
    pub state_mask: u32,
    pub state_label: String,
    pub warmup: u64,
    pub max_frames: u64,
    pub force_res: Option<(usize, usize)>,
    pub force_flash: Option<usize>,
    pub label: String,
    pub simd_override: Option<SimdLevel>,
}

impl ProfileConfig {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            output: PathBuf::new(),
            state_mask: TAG_ALL,
            state_label: String::new(),
            warmup: 0,
            max_frames: 0,
            force_res: None,
            force_flash: None,
            label: String::new(),
            simd_override: None,
        }
    }

    pub fn from_env() -> Self {
        // `VUDU_SIMD` is a renderer ISA-tier override parsed once at startup
        // alongside profiling. "auto"/"max"/empty selects the detected tier;
        // unknown values warn and fall back to auto.
        let simd_override = env::var("VUDU_SIMD")
            .ok()
            .and_then(|raw| {
                let t = raw.trim();
                if t.is_empty() || t.eq_ignore_ascii_case("auto") || t.eq_ignore_ascii_case("max")
                {
                    None
                } else {
                    let parsed = SimdLevel::parse(t);
                    if parsed.is_none() {
                        eprintln!("VUDU_SIMD: ignoring unknown level '{}'", raw);
                    }
                    parsed
                }
            });
        let enabled = env::var("VUDU_PROFILE")
            .map(|v| {
                let t = v.trim();
                !t.is_empty() && t != "0" && !t.eq_ignore_ascii_case("false")
            })
            .unwrap_or(false);
        if !enabled {
            return Self {
                simd_override,
                ..Self::disabled()
            };
        }
        let state_raw = env::var("VUDU_PROFILE_STATE").unwrap_or_else(|_| "all".to_string());
        let (state_mask, state_label) = parse_state_filter(&state_raw);
        let output = env::var("VUDU_PROFILE_OUT")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("scratch/profile_report.txt"));
        let warmup = env_u64("VUDU_PROFILE_WARMUP");
        let max_frames = env_u64("VUDU_PROFILE_FRAMES");
        let force_res = env::var("VUDU_PROFILE_RES")
            .ok()
            .and_then(|s| parse_res(&s));
        let force_flash = env::var("VUDU_PROFILE_FORCE_FLASH")
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok());
        let label = env::var("VUDU_PROFILE_LABEL").unwrap_or_default();
        Self {
            enabled: true,
            output,
            state_mask,
            state_label,
            warmup,
            max_frames,
            force_res,
            force_flash,
            label,
            simd_override,
        }
    }
}

// ---------------------------------------------------------------------------
// Metric tables (fixed size: no per-frame allocations)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
#[repr(usize)]
pub enum Phase {
    PollEvents,
    PacerWait,
    UiTick,
    InputBuild,
    SimTicks,
    InterpSnapshot,
    ScreenClear,
    ViewBorder,
    ViewportClear,
    ViewportBsp,
    ViewportPlanes,
    ViewportThings,
    ViewportMasked,
    ViewportPsprites,
    Automap,
    Statusbar,
    StatusbarWings,
    Hud,
    PauseOverlay,
    Intermission,
    Finale,
    Title,
    MenuOverlay,
    FpsOverlay,
    WipeComposite,
    Flash,
    Present,
    PresentCompose,
    PresentBlit,
    FrameWall,
    Count,
}

const PHASE_COUNT: usize = Phase::Count as usize;
const PHASE_NAMES: [&str; PHASE_COUNT] = [
    "poll_events",
    "pacer_wait",
    "ui_tick",
    "input_build",
    "sim_ticks",
    "interp_snapshot",
    "screen_clear",
    "view_border",
    "vp_clear",
    "vp_bsp_walls",
    "vp_planes",
    "vp_sprites",
    "vp_masked_segs",
    "vp_psprites",
    "automap",
    "statusbar",
    "statusbar_wings",
    "hud",
    "pause_overlay",
    "intermission",
    "finale",
    "title",
    "menu_overlay",
    "fps_overlay",
    "wipe_composite",
    "flash",
    "present",
    "present_compose",
    "present_blit",
    "frame_wall",
];

#[derive(Debug, Clone, Copy)]
#[repr(usize)]
pub enum Counter {
    FrameAllocEvents,
    FrameAllocBytes,
    UnfocusedFrame,
    FbClears,
    FbPatchBlits,
    FbFlatFills,
    FbRectFills,
    RenderSegCalls,
    RenderSegsVisible,
    Drawsegs,
    SolidColumns,
    WallMidTiers,
    WallTopTiers,
    WallBotTiers,
    Visplanes,
    VisplanesRendered,
    VisplanesSky,
    ThingsActive,
    ThingsProjected,
    SpritesDrawn,
    SpriteDrawsegTests,
    MaskedSegCalls,
    TouchedCalls,
    TouchedLineTests,
    TouchedIntersections,
    TouchedSectorsReturned,
    WallPixels,
    FlatPixels,
    SkyPixels,
    MaskedPixels,
    SpritePixels,
    PresentPathIdentity,
    PresentPathCompose,
    PresentPathSkipped,
    PresentPathGpuScale,
    Count,
}

const COUNTER_COUNT: usize = Counter::Count as usize;
const COUNTER_NAMES: [&str; COUNTER_COUNT] = [
    "heap_alloc_events",
    "heap_alloc_bytes",
    "unfocused_frame",
    "fb_clears",
    "fb_patch_blits",
    "fb_flat_fills",
    "fb_rect_fills",
    "render_seg_calls",
    "render_segs_visible",
    "drawsegs",
    "solid_columns",
    "wall_mid_tiers",
    "wall_top_tiers",
    "wall_bot_tiers",
    "visplanes",
    "visplanes_rendered",
    "visplanes_sky",
    "things_active",
    "things_projected",
    "sprites_drawn",
    "sprite_drawseg_tests",
    "masked_seg_calls",
    "touched_calls",
    "touched_line_tests",
    "touched_intersections",
    "touched_sectors_returned",
    "wall_pixels",
    "flat_pixels",
    "sky_pixels",
    "masked_pixels",
    "sprite_pixels",
    "present_path_identity",
    "present_path_compose",
    "present_path_skipped",
    "present_path_gpu_scale",
];

#[derive(Clone)]
struct FrameMetrics {
    phases: [u64; PHASE_COUNT],
    counters: [u64; COUNTER_COUNT],
    tags: u32,
}

impl Default for FrameMetrics {
    fn default() -> Self {
        Self {
            phases: [0; PHASE_COUNT],
            counters: [0; COUNTER_COUNT],
            tags: 0,
        }
    }
}

#[derive(Default)]
struct Series {
    values: Vec<u64>,
    sum: u128,
}

impl Series {
    fn push(&mut self, value: u64) {
        self.values.push(value);
        self.sum += value as u128;
    }

    fn count(&self) -> usize {
        self.values.len()
    }

    fn avg(&self) -> f64 {
        if self.values.is_empty() {
            0.0
        } else {
            self.sum as f64 / self.values.len() as f64
        }
    }

    fn percentile(&self, pct: usize) -> u64 {
        if self.values.is_empty() {
            return 0;
        }
        let mut sorted = self.values.clone();
        sorted.sort_unstable();
        let idx = ((sorted.len() - 1) * pct) / 100;
        sorted[idx]
    }

    fn max(&self) -> u64 {
        self.values.iter().copied().max().unwrap_or(0)
    }
}

#[inline]
fn elapsed_ns(start: Instant) -> u64 {
    start.elapsed().as_nanos().min(u64::MAX as u128) as u64
}

/// Active profiling session for one interactive app run.
pub struct Profiler {
    cfg: ProfileConfig,
    phases: Vec<Series>,
    counters: Vec<Series>,
    frame: FrameMetrics,
    frame_start: Instant,
    frame_active: bool,
    warmup_seen: u64,
    discarded_frames: u64,
    recorded_frames: u64,
    session_info: String,
    finished: bool,
}

impl Profiler {
    pub fn new(cfg: ProfileConfig) -> Self {
        let mut phases = Vec::with_capacity(PHASE_COUNT);
        for _ in 0..PHASE_COUNT {
            phases.push(Series::default());
        }
        let mut counters = Vec::with_capacity(COUNTER_COUNT);
        for _ in 0..COUNTER_COUNT {
            counters.push(Series::default());
        }
        Self {
            cfg,
            phases,
            counters,
            frame: FrameMetrics::default(),
            frame_start: Instant::now(),
            frame_active: false,
            warmup_seen: 0,
            discarded_frames: 0,
            recorded_frames: 0,
            session_info: String::new(),
            finished: false,
        }
    }

    pub fn forced_resolution(&self) -> Option<(usize, usize)> {
        self.cfg.force_res
    }

    pub fn forced_flash_palette(&self) -> Option<usize> {
        self.cfg.force_flash
    }

    pub fn set_session_info(&mut self, info: String) {
        self.session_info = info;
    }

    #[inline]
    pub fn phase_start(&self) -> Instant {
        Instant::now()
    }

    #[inline]
    pub fn begin_frame(&mut self) {
        self.frame = FrameMetrics::default();
        self.frame_start = Instant::now();
        self.frame_active = true;
        alloc_profile_begin();
    }

    /// Discard an in-progress frame without recording it and make sure the
    /// counting allocator stops accumulating for it (window close, resize
    /// abort, quit during an uncommitted frame).
    pub fn abort_frame(&mut self) {
        ALLOC_PROFILE_ACTIVE.store(false, Ordering::Relaxed);
        self.frame_active = false;
    }

    #[inline]
    pub fn add_tag(&mut self, tag: u32) {
        self.frame.tags |= tag;
    }

    #[inline]
    pub fn record_phase(&mut self, phase: Phase, start: Option<Instant>) {
        if let Some(t) = start {
            self.frame.phases[phase as usize] =
                self.frame.phases[phase as usize].saturating_add(elapsed_ns(t));
        }
    }

    #[inline]
    pub fn add_phase_ns(&mut self, phase: Phase, ns: u64) {
        self.frame.phases[phase as usize] = self.frame.phases[phase as usize].saturating_add(ns);
    }

    pub fn record_viewport_stats(&mut self, stats: &ViewportStats) {
        self.add_phase_ns(Phase::ViewportClear, stats.clear_ns);
        self.add_phase_ns(Phase::ViewportBsp, stats.bsp_ns);
        self.add_phase_ns(Phase::ViewportPlanes, stats.planes_ns);
        self.add_phase_ns(Phase::ViewportThings, stats.things_ns);
        self.add_phase_ns(Phase::ViewportMasked, stats.masked_ns);
        self.add_phase_ns(Phase::ViewportPsprites, stats.psprites_ns);
        self.frame.counters[Counter::RenderSegCalls as usize] += stats.render_seg_calls;
        self.frame.counters[Counter::RenderSegsVisible as usize] += stats.render_segs_visible;
        self.frame.counters[Counter::Drawsegs as usize] += stats.drawsegs;
        self.frame.counters[Counter::SolidColumns as usize] += stats.solid_columns;
        self.frame.counters[Counter::WallMidTiers as usize] += stats.wall_mid_tiers;
        self.frame.counters[Counter::WallTopTiers as usize] += stats.wall_top_tiers;
        self.frame.counters[Counter::WallBotTiers as usize] += stats.wall_bot_tiers;
        self.frame.counters[Counter::Visplanes as usize] += stats.visplanes;
        self.frame.counters[Counter::VisplanesRendered as usize] += stats.visplanes_rendered;
        self.frame.counters[Counter::VisplanesSky as usize] += stats.visplanes_sky;
        self.frame.counters[Counter::ThingsActive as usize] += stats.things_active;
        self.frame.counters[Counter::ThingsProjected as usize] += stats.things_projected;
        self.frame.counters[Counter::SpritesDrawn as usize] += stats.sprites_drawn;
        self.frame.counters[Counter::SpriteDrawsegTests as usize] += stats.sprite_drawseg_tests;
        self.frame.counters[Counter::MaskedSegCalls as usize] += stats.masked_seg_calls;
        self.frame.counters[Counter::TouchedCalls as usize] += stats.touched_calls;
        self.frame.counters[Counter::TouchedLineTests as usize] += stats.touched_line_tests;
        self.frame.counters[Counter::TouchedIntersections as usize] += stats.touched_intersections;
        self.frame.counters[Counter::TouchedSectorsReturned as usize] +=
            stats.touched_sectors_returned;
        self.frame.counters[Counter::WallPixels as usize] += stats.wall_pixels;
        self.frame.counters[Counter::FlatPixels as usize] += stats.flat_pixels;
        self.frame.counters[Counter::SkyPixels as usize] += stats.sky_pixels;
        self.frame.counters[Counter::MaskedPixels as usize] += stats.masked_pixels;
        self.frame.counters[Counter::SpritePixels as usize] += stats.sprite_pixels;
    }

    pub fn record_fb2d(&mut self, stats: Framebuffer2dStats) {
        self.frame.counters[Counter::FbClears as usize] += stats.clears;
        self.frame.counters[Counter::FbPatchBlits as usize] += stats.patch_blits;
        self.frame.counters[Counter::FbFlatFills as usize] += stats.flat_fills;
        self.frame.counters[Counter::FbRectFills as usize] += stats.rect_fills;
    }

    pub fn record_focus(&mut self, focused: bool) {
        if !focused {
            self.frame.counters[Counter::UnfocusedFrame as usize] = 1;
        }
    }

    pub fn record_present(&mut self, profile: PresentProfile) {
        self.add_phase_ns(Phase::Present, profile.total_ns);
        self.add_phase_ns(Phase::PresentCompose, profile.compose_ns);
        self.add_phase_ns(Phase::PresentBlit, profile.blit_ns);
        let c = match profile.path {
            PresentPath::Identity => Counter::PresentPathIdentity,
            PresentPath::Compose => Counter::PresentPathCompose,
            PresentPath::Skipped => Counter::PresentPathSkipped,
            PresentPath::GpuScale => Counter::PresentPathGpuScale,
        };
        self.frame.counters[c as usize] += 1;
    }

    /// Commit the currently collected frame. Returns `true` when the configured
    /// matching-frame limit has been reached and the app should stop cleanly.
    pub fn commit_frame(&mut self) -> bool {
        let (alloc_events, alloc_bytes) = alloc_profile_end();
        self.frame.counters[Counter::FrameAllocEvents as usize] = alloc_events;
        self.frame.counters[Counter::FrameAllocBytes as usize] = alloc_bytes;
        if self.frame_active {
            let wall = elapsed_ns(self.frame_start);
            self.frame.phases[Phase::FrameWall as usize] =
                self.frame.phases[Phase::FrameWall as usize].saturating_add(wall);
            self.frame_active = false;
        }

        if (self.frame.tags & self.cfg.state_mask) == 0 {
            self.discarded_frames += 1;
            return false;
        }
        if self.warmup_seen < self.cfg.warmup {
            self.warmup_seen += 1;
            return false;
        }
        for i in 0..PHASE_COUNT {
            self.phases[i].push(self.frame.phases[i]);
        }
        for i in 0..COUNTER_COUNT {
            self.counters[i].push(self.frame.counters[i]);
        }
        self.recorded_frames += 1;
        self.cfg.max_frames > 0 && self.recorded_frames >= self.cfg.max_frames
    }

    pub fn finish(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        // Ensure allocator profiling cannot leak into cleanup/report creation.
        ALLOC_PROFILE_ACTIVE.store(false, Ordering::Relaxed);

        let mut out = String::new();
        out.push_str("VUDU renderer/presentation profile report\n");
        out.push_str("=========================================\n");
        out.push_str(&format!("label: {}\n", self.cfg.label));
        out.push_str(&format!("output: {}\n", self.cfg.output.display()));
        out.push_str(&format!("state_filter: {}\n", self.cfg.state_label));
        out.push_str(&format!("warmup_matching_frames: {}\n", self.cfg.warmup));
        out.push_str(&format!(
            "max_matching_frames: {}\n",
            if self.cfg.max_frames == 0 {
                "unlimited".to_string()
            } else {
                self.cfg.max_frames.to_string()
            }
        ));
        out.push_str(&format!("recorded_frames: {}\n", self.recorded_frames));
        out.push_str(&format!("warmup_skipped_frames: {}\n", self.warmup_seen));
        out.push_str(&format!("non_matching_frames: {}\n", self.discarded_frames));
        out.push_str(&format!("session: {}\n", self.session_info));
        out.push('\n');

        let frame_avg_ns = self.phases[Phase::FrameWall as usize].avg();
        out.push_str("Phases (microseconds per recorded frame):\n");
        out.push_str(&format!(
            "{:<20} {:>8} {:>10} {:>10} {:>10} {:>10} {:>9}\n",
            "phase", "count", "avg_us", "p50_us", "p95_us", "max_us", "%frame"
        ));
        for i in 0..PHASE_COUNT {
            let s = &self.phases[i];
            let avg_us = s.avg() / 1000.0;
            let p50_us = s.percentile(50) as f64 / 1000.0;
            let p95_us = s.percentile(95) as f64 / 1000.0;
            let max_us = s.max() as f64 / 1000.0;
            let share = if frame_avg_ns > 0.0 {
                s.avg() / frame_avg_ns * 100.0
            } else {
                0.0
            };
            out.push_str(&format!(
                "{:<20} {:>8} {:>10.2} {:>10.2} {:>10.2} {:>10.2} {:>8.2}%\n",
                PHASE_NAMES[i],
                s.count(),
                avg_us,
                p50_us,
                p95_us,
                max_us,
                share
            ));
        }
        out.push('\n');
        out.push_str("Counters (per recorded frame):\n");
        out.push_str(&format!(
            "{:<28} {:>8} {:>14} {:>14} {:>14} {:>14}\n",
            "counter", "count", "avg", "p50", "p95", "max"
        ));
        for i in 0..COUNTER_COUNT {
            let s = &self.counters[i];
            out.push_str(&format!(
                "{:<28} {:>8} {:>14.2} {:>14} {:>14} {:>14}\n",
                COUNTER_NAMES[i],
                s.count(),
                s.avg(),
                s.percentile(50),
                s.percentile(95),
                s.max()
            ));
        }

        if let Some(parent) = self.cfg.output.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        match fs::write(&self.cfg.output, out) {
            Ok(()) => eprintln!(
                "Profile report ({} frames) written to {}",
                self.recorded_frames,
                self.cfg.output.display()
            ),
            Err(e) => eprintln!(
                "Failed to write profile report '{}': {}",
                self.cfg.output.display(),
                e
            ),
        }
    }
}

impl Drop for Profiler {
    fn drop(&mut self) {
        // Safety net for early app exit paths.
        self.finish();
    }
}
