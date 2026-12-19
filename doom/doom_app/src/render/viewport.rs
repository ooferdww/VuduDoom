//! Front-to-back BSP software renderer (`320x168`) with textured walls, flats, sky,
//! `COLORMAP` lighting, per-column occlusion (`ceilingclip`/`floorclip`), and weapon psprites.

use doom_sim::intermission::GameMode;
use doom_sim::level::Level;
use doom_sim::player::PlayerBody;
use doom_wad::map::{
    MapLumps, MapNode, ML_DONTPEGBOTTOM, ML_DONTPEGTOP, ML_MAPPED, NF_SUBSECTOR,
};
use doom_wad::stack::WadStack;

use crate::render::textures::{TextureAtlas, WallTexture};
use crate::render::{Framebuffer, SCREEN_HEIGHT, SCREEN_WIDTH, VIEW_HEIGHT};

/// Active 3D viewport rectangle inside the `320x200` framebuffer (`R_ExecuteSetViewSize`).
#[derive(Debug, Clone, Copy)]
pub struct ViewRect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl ViewRect {
    /// Vanilla `R_ExecuteSetViewSize` + `R_InitBuffer` (`r_main.c:682-691`, `r_draw.c:705-715`).
    pub fn from_screenblocks(screenblocks: u8) -> Self {
        let blocks = screenblocks.clamp(3, 11) as usize;
        if blocks == 11 {
            Self {
                x: 0,
                y: 0,
                width: SCREEN_WIDTH,
                height: SCREEN_HEIGHT,
            }
        } else {
            let width = blocks * 32;
            let height = (blocks * VIEW_HEIGHT / 10) & !7;
            let x = (SCREEN_WIDTH - width) / 2;
            let y = if width == SCREEN_WIDTH {
                0
            } else {
                (VIEW_HEIGHT - height) / 2
            };
            Self { x, y, width, height }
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
}

impl ViewBorder {
    pub fn load(stack: &WadStack, mode: GameMode) -> Self {
        let flat_name = match mode {
            GameMode::Commercial => "GRNROCK",
            GameMode::Doom1 => "FLOOR7_2",
        };
        let flat = stack.lump_data_by_name(flat_name).and_then(|d| {
            if d.len() >= 4096 {
                let mut arr = [0u8; 4096];
                arr.copy_from_slice(&d[..4096]);
                Some(arr)
            } else {
                None
            }
        });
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

    pub fn draw(&self, fb: &mut Framebuffer, view: ViewRect) {
        if view.width >= SCREEN_WIDTH {
            return;
        }
        if let Some(flat) = &self.flat {
            for y in 0..VIEW_HEIGHT {
                let src_row = &flat[((y & 63) << 6)..((y & 63) << 6) + 64];
                let dst_row = &mut fb.pixels[y * SCREEN_WIDTH..(y + 1) * SCREEN_WIDTH];
                for x in 0..SCREEN_WIDTH {
                    dst_row[x] = src_row[x & 63];
                }
            }
        } else {
            fb.pixels[..SCREEN_WIDTH * VIEW_HEIGHT].fill(0);
        }

        let vx = view.x as i32;
        let vy = view.y as i32;
        let vw = view.width as i32;
        let vh = view.height as i32;

        if let Some(p) = &self.brdr_t {
            for x in (0..vw).step_by(8) {
                fb.draw_patch(vx + x, vy - 8, p);
            }
        }
        if let Some(p) = &self.brdr_b {
            for x in (0..vw).step_by(8) {
                fb.draw_patch(vx + x, vy + vh, p);
            }
        }
        if let Some(p) = &self.brdr_l {
            for y in (0..vh).step_by(8) {
                fb.draw_patch(vx - 8, vy + y, p);
            }
        }
        if let Some(p) = &self.brdr_r {
            for y in (0..vh).step_by(8) {
                fb.draw_patch(vx + vw, vy + y, p);
            }
        }
        if let Some(p) = &self.brdr_tl {
            fb.draw_patch(vx - 8, vy - 8, p);
        }
        if let Some(p) = &self.brdr_tr {
            fb.draw_patch(vx + vw, vy - 8, p);
        }
        if let Some(p) = &self.brdr_bl {
            fb.draw_patch(vx - 8, vy + vh, p);
        }
        if let Some(p) = &self.brdr_br {
            fb.draw_patch(vx + vw, vy + vh, p);
        }
    }
}

struct RenderSeg {
    linedef: usize,
    side: u8,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    u_start: f32,
    u_end: f32,
    row_offset: f32,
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
    height: i32,
    pic: [u8; 8],
    is_sky: bool,
    is_ceil: bool,
    light_level: i16,
    minx: i32,
    maxx: i32,
    /// Padded by 1 on each side (`x + 1`) to match Vanilla's sentinel boundaries (`u16::MAX` = empty).
    top: [u16; SCREEN_WIDTH + 2],
    bottom: [u16; SCREEN_WIDTH + 2],
    sector_idx: usize,
}

/// Persistent renderer state reused across frames (eliminates per-frame `Vec` allocations and
/// preserves Vanilla's global `fuzzpos` across frames and passes).
pub struct ViewportRenderer {
    visplanes: Vec<Visplane>,
    drawsegs: Vec<DrawSeg>,
    visited_sectors: Vec<bool>,
    fuzzpos: usize,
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

impl RenderMap {
    pub fn build(
        lumps: &MapLumps,
        stack: &WadStack,
        atlas: &mut TextureAtlas,
        mode: GameMode,
        episode: u8,
        map_num: u8,
    ) -> Self {
        let mut segs = Vec::with_capacity(lumps.segs.len());
        for seg in &lumps.segs {
            let v1 = lumps.vertexes.get(seg.v1 as usize).copied();
            let v2 = lumps.vertexes.get(seg.v2 as usize).copied();
            let ld = lumps.linedefs.get(seg.linedef as usize).copied();
            let (Some(v1), Some(v2), Some(ld)) = (v1, v2, ld) else {
                continue;
            };
            let side = (seg.side as usize).min(1);
            let front_side_idx = ld.sidenum[side];
            if front_side_idx < 0 {
                continue;
            }
            let Some(front_sd) = lumps.sidedefs.get(front_side_idx as usize) else {
                continue;
            };
            let back_side_idx = ld.sidenum[side ^ 1];
            let back_sector = if back_side_idx >= 0 {
                lumps
                    .sidedefs
                    .get(back_side_idx as usize)
                    .map(|sd| sd.sector.max(0) as usize)
            } else {
                None
            };

            let x1 = v1.x as f32;
            let y1 = v1.y as f32;
            let x2 = v2.x as f32;
            let y2 = v2.y as f32;
            let seg_len = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
            let u_start = (seg.offset as f32) + (front_sd.texture_offset as f32);
            let u_end = u_start + seg_len;

            segs.push(RenderSeg {
                linedef: seg.linedef as usize,
                side: side as u8,
                x1,
                y1,
                x2,
                y2,
                u_start,
                u_end,
                row_offset: front_sd.row_offset as f32,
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

        // Vanilla `G_DoLoadLevel` (`doom_og/g_game.c:1500-1542`):
        // Doom II selects sky by map number; Doom 1 / Ultimate Doom selects sky by episode.
        let sky_str = match mode {
            GameMode::Commercial => {
                if map_num <= 11 {
                    b"SKY1\0\0\0\0"
                } else if map_num <= 20 {
                    b"SKY2\0\0\0\0"
                } else {
                    b"SKY3\0\0\0\0"
                }
            }
            GameMode::Doom1 => match episode {
                1 => b"SKY1\0\0\0\0",
                2 => b"SKY2\0\0\0\0",
                3 => b"SKY3\0\0\0\0",
                _ => b"SKY4\0\0\0\0",
            },
        };

        Self {
            segs,
            subsectors,
            nodes: lumps.nodes.clone(),
            sectors,
            sky_name: *sky_str,
        }
    }
}

/// Vanilla `drawseg_t` (`r_defs.h`) for per-column sprite clipping and masked mid-textures.
struct DrawSeg {
    x1: i32,
    x2: i32,
    dist: Vec<f32>,
    is_solid: bool,
    top_clip: Vec<i32>,
    bot_clip: Vec<i32>,
    sil_top: bool,
    sil_bottom: bool,
    tsil_height: f32,
    bsil_height: f32,
    /// `Some(seg_idx)` when this two-sided seg has a masked mid-texture (`R_RenderMaskedSegRange`).
    masked_seg: Option<usize>,
    /// Saved `u` texture column per screen `x` (`i32::MIN` = clipped or already drawn).
    masked_u: Vec<i32>,
}

struct RenderCtx<'a> {
    fb: &'a mut Framebuffer,
    level: &'a Level,
    rmap: &'a RenderMap,
    atlas: &'a TextureAtlas,
    view: ViewRect,
    detail_shift: usize,
    render_width: usize,
    vx: f32,
    vy: f32,
    vz: f32,
    view_fx: doom_sim::fixed::Fixed,
    view_fy: doom_sim::fixed::Fixed,
    angle_rad: f32,
    cos_a: f32,
    sin_a: f32,
    extralight: i32,
    fixed_colormap: Option<usize>,
    ceiling_clip: [i32; SCREEN_WIDTH],
    floor_clip: [i32; SCREEN_WIDTH],
    solid_cols: usize,
    visplanes: &'a mut Vec<Visplane>,
    drawsegs: &'a mut Vec<DrawSeg>,
    visited_sectors: &'a mut Vec<bool>,
    fuzzpos: &'a mut usize,
    mapped_lines: &'a mut Vec<bool>,
}

impl<'a> RenderCtx<'a> {
    #[inline]
    fn put_pixel(&mut self, col: usize, row: usize, px: u8) {
        let dst_y = self.view.y + row;
        let dst_x = self.view.x + (col << self.detail_shift);
        let idx = dst_y * SCREEN_WIDTH + dst_x;
        self.fb.pixels[idx] = px;
        if self.detail_shift != 0 {
            self.fb.pixels[idx + 1] = px;
        }
    }

    /// Exact Vanilla `scalelight[lightnum][j]` (`r_main.c:745-759`) for walls and sprites.
    #[inline]
    fn scalelight(&self, sector_light: i16, dist: f32, contrast: i32) -> usize {
        if let Some(cm) = self.fixed_colormap {
            return cm;
        }
        let lightnum = ((sector_light.clamp(0, 255) as i32) >> 4) + self.extralight + contrast;
        let startmap = (15 - lightnum.clamp(0, 15)) * 4;
        let j = (((8.0 * (self.view.width as f32)) / dist.max(1.0)) as i32).clamp(0, 47);
        let scaled_j = (j * (SCREEN_WIDTH as i32)) / (self.view.width.max(1) as i32);
        (startmap - scaled_j / 2).clamp(0, 31) as usize
    }

    /// Exact Vanilla `zlight[lightnum][j]` (`r_main.c:614-642`) for floor/ceiling planes.
    #[inline]
    fn zlight(&self, sector_light: i16, dist: f32) -> usize {
        if let Some(cm) = self.fixed_colormap {
            return cm;
        }
        let lightnum = ((sector_light.clamp(0, 255) as i32) >> 4) + self.extralight;
        let startmap = (15 - lightnum.clamp(0, 15)) * 4;
        let j = ((dist / 16.0) as i32).clamp(0, 127);
        let scale = 160 / (j + 1);
        (startmap - scale / 2).clamp(0, 31) as usize
    }

    /// Conservative `R_CheckBBox` (`doom_og/r_bsp.c:381-487`): returns `false` only when
    /// the child bounding box `[top, bottom, left, right]` is entirely behind the camera,
    /// outside the horizontal frustum, or occluded by `ceiling_clip >= floor_clip`.
    fn check_bbox(&self, bbox: &[i16; 4]) -> bool {
        let top = bbox[0] as f32;
        let bottom = bbox[1] as f32;
        let left = bbox[2] as f32;
        let right = bbox[3] as f32;
        if self.vx >= left && self.vx <= right && self.vy >= bottom && self.vy <= top {
            return true;
        }
        let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
        let half_w = (self.render_width as f32) * 0.5;
        let mut any_in_front = false;
        let mut any_behind = false;
        let mut min_sx = f32::INFINITY;
        let mut max_sx = f32::NEG_INFINITY;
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
            let sx = half_w + (tx * half_w) / tz;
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
        if max_sx < 0.0 || min_sx >= self.render_width as f32 {
            return false;
        }
        let x1 = (min_sx.floor() as i32).max(0) as usize;
        let x2 = (max_sx.ceil() as i32).min((self.render_width as i32) - 1) as usize;
        for x in x1..=x2 {
            if self.ceiling_clip[x] < self.floor_clip[x] {
                return true;
            }
        }
        false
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
        let dx = self.vx - (node.x as f32);
        let dy = self.vy - (node.y as f32);
        let cross = dx * (node.dy as f32) - dy * (node.dx as f32);
        // Vanilla `R_PointOnSide`: `right < left` (`dy * node.dx < dx * node.dy`, i.e. `cross > 0`) is front (0)
        let front = if cross > 0.0 { 0 } else { 1 };
        self.render_bsp_node(node.children[front]);
        let back = front ^ 1;
        if self.solid_cols < self.render_width && self.check_bbox(&node.bbox[back]) {
            self.render_bsp_node(node.children[back]);
        }
    }

    /// Vanilla `R_FindPlane` (`r_plane.c:217-259`).
    fn find_plane(
        &mut self,
        mut height: i32,
        pic: [u8; 8],
        is_sky: bool,
        is_ceil: bool,
        mut light_level: i16,
        sector_idx: usize,
    ) -> usize {
        if is_sky {
            height = 0;
            light_level = 0;
        }
        for (i, pl) in self.visplanes.iter().enumerate() {
            if pl.height == height
                && pl.pic == pic
                && pl.is_sky == is_sky
                && pl.is_ceil == is_ceil
                && pl.light_level == light_level
            {
                return i;
            }
        }
        let idx = self.visplanes.len();
        self.visplanes.push(Visplane {
            height,
            pic,
            is_sky,
            is_ceil,
            light_level,
            minx: SCREEN_WIDTH as i32,
            maxx: -1,
            top: [u16::MAX; SCREEN_WIDTH + 2],
            bottom: [0; SCREEN_WIDTH + 2],
            sector_idx,
        });
        idx
    }

    /// Vanilla `R_CheckPlane` (`r_plane.c:265-324`).
    fn check_plane(&mut self, pl_idx: usize, start: i32, stop: i32) -> usize {
        let pl = &self.visplanes[pl_idx];
        let (intrl, unionl) = if start < pl.minx {
            (pl.minx, start)
        } else {
            (start, pl.minx)
        };
        let (intrh, unionh) = if stop > pl.maxx {
            (pl.maxx, stop)
        } else {
            (stop, pl.maxx)
        };

        let mut overlap = false;
        for x in intrl..=intrh {
            if pl.top[(x + 1) as usize] != u16::MAX {
                overlap = true;
                break;
            }
        }

        if !overlap {
            let pl_mut = &mut self.visplanes[pl_idx];
            pl_mut.minx = unionl;
            pl_mut.maxx = unionh;
            return pl_idx;
        }

        let new_pl = Visplane {
            height: pl.height,
            pic: pl.pic,
            is_sky: pl.is_sky,
            is_ceil: pl.is_ceil,
            light_level: pl.light_level,
            minx: start,
            maxx: stop,
            top: [u16::MAX; SCREEN_WIDTH + 2],
            bottom: [0; SCREEN_WIDTH + 2],
            sector_idx: pl.sector_idx,
        };
        let idx = self.visplanes.len();
        self.visplanes.push(new_pl);
        idx
    }

    /// Vanilla `R_DrawPlanes` (`r_plane.c:367-450`): draw all collected floor/ceiling visplanes.
    fn draw_planes(&mut self) {
        let sky_tex = self.atlas.get_texture(&self.rmap.sky_name);
        let plane_count = self.visplanes.len();
        for i in 0..plane_count {
            let minx = self.visplanes[i].minx;
            let maxx = self.visplanes[i].maxx;
            if minx > maxx {
                continue;
            }
            let is_sky = self.visplanes[i].is_sky;
            let is_ceil = self.visplanes[i].is_ceil;
            let height_f = (self.visplanes[i].height as f32) / 65536.0;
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
        let front_floor_f = (front_sec.floor_height.0 as f32) / 65536.0;
        let front_ceil_f = (front_sec.ceiling_height.0 as f32) / 65536.0;

        let floorplane = if front_floor_f < self.vz {
            let floor_is_sky = front_sec.floor_pic.starts_with(b"F_SKY1");
            Some(self.find_plane(
                front_sec.floor_height.0,
                front_sec.floor_pic,
                floor_is_sky,
                false,
                front_sec.light_level,
                front_sec_idx,
            ))
        } else {
            None
        };
        let ceilingplane = if front_ceil_f > self.vz || front_vis.ceil_is_sky {
            Some(self.find_plane(
                front_sec.ceiling_height.0,
                front_vis.ceil_pic,
                front_vis.ceil_is_sky,
                true,
                front_sec.light_level,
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
        let front_floor = (front_sec.floor_height.0 as f32) / 65536.0;
        let front_ceil = (front_sec.ceiling_height.0 as f32) / 65536.0;

        // Transform endpoints into camera space (tz = forward, tx = right)
        let dx1 = seg.x1 - self.vx;
        let dy1 = seg.y1 - self.vy;
        let dx2 = seg.x2 - self.vx;
        let dy2 = seg.y2 - self.vy;

        let tz1 = dx1 * self.cos_a + dy1 * self.sin_a;
        let tx1 = dx1 * self.sin_a - dy1 * self.cos_a;
        let tz2 = dx2 * self.cos_a + dy2 * self.sin_a;
        let tx2 = dx2 * self.sin_a - dy2 * self.cos_a;
        let scroll = if seg.scrolls {
            self.level.level_time as f32
        } else {
            0.0
        };
        let mut tx1 = tx1 as f64;
        let mut tz1 = tz1 as f64;
        let mut tx2 = tx2 as f64;
        let mut tz2 = tz2 as f64;
        let mut u1 = (seg.u_start + scroll) as f64;
        let mut u2 = (seg.u_end + scroll) as f64;

        // Clip against left frustum plane (tx + tz >= 0), right frustum plane (tz - tx >= 0),
        // and a tiny near epsilon (tz >= 0.05) to prevent dropping 2-sided segs when crossing
        // linedefs and to avoid off-screen precision loss in perspective interpolation.
        const NEAR: f64 = 0.05;
        if tz1 < NEAR && tz2 < NEAR {
            return;
        }
        // Left plane: tx + tz >= 0
        {
            let d1 = tx1 + tz1;
            let d2 = tx2 + tz2;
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
        // Right plane: tz - tx >= 0
        {
            let d1 = tz1 - tx1;
            let d2 = tz2 - tx2;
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
        let half_h = (self.view.height as f32) * 0.5;
        let focal_x = half_w;
        let focal = (self.view.width as f32) * 0.5;

        let sx1 = half_w + (tx1 * focal_x) / tz1;
        let sx2 = half_w + (tx2 * focal_x) / tz2;
        // Backface cull: in Doom, front-facing segs run left-to-right (sx1 < sx2)
        if sx1 >= sx2 {
            return;
        }

        // Snap FOV-clipped endpoints onto the viewport edges before rounding to
        // integer columns. Without this, a seg clipped exactly at x = 0 can
        // project to a tiny positive value (e.g. 1e-14) due to f64 rounding,
        // and `ceil()` drops the leftmost viewport column (leaving an unfilled
        // strip); do the same on the right edge for symmetry.
        const EDGE_EPS: f64 = 1e-4;
        let ix1 = ((sx1 - EDGE_EPS).ceil() as i32).max(0);
        let ix2 = (((sx2 + EDGE_EPS).ceil() as i32) - 1)
            .min((self.render_width as i32) - 1);
        if ix1 > ix2 {
            return;
        }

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
                (bsec.floor_height.0 as f32) / 65536.0,
                (bsec.ceiling_height.0 as f32) / 65536.0,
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
            None => (true, true, true, f32::NEG_INFINITY, f32::INFINITY),
            Some((back_floor, back_ceil, _, _, _, _)) => {
                let mut sb = false;
                let mut bh = f32::NEG_INFINITY;
                if front_floor > back_floor {
                    sb = true;
                    bh = front_floor;
                } else if back_floor > self.vz {
                    sb = true;
                    bh = f32::INFINITY;
                }
                let mut st = false;
                let mut th = f32::INFINITY;
                if front_ceil < back_ceil {
                    st = true;
                    th = front_ceil;
                } else if back_ceil < self.vz {
                    st = true;
                    th = f32::NEG_INFINITY;
                }
                let closed = back_ceil <= front_floor || back_floor >= front_ceil;
                if back_ceil <= front_floor {
                    sb = true;
                    bh = f32::INFINITY;
                }
                if back_floor >= front_ceil {
                    st = true;
                    th = f32::NEG_INFINITY;
                }
                (closed, st, sb, th, bh)
            }
        };
        let mut ds_dist = vec![f32::INFINITY; ds_len];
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

            let t = ((x as f64) - sx1) / span;
            let inv_z_f64 = inv_z1 + t * (inv_z2 - inv_z1);
            if inv_z_f64 <= 0.0 {
                continue;
            }
            let dist_f64 = 1.0 / inv_z_f64;
            let dist = dist_f64 as f32;
            let inv_z = inv_z_f64 as f32;
            ds_dist[ds_col] = dist;
            ds_any_drawn = true;
            let u = ((uz1 + t * (uz2 - uz1)) * dist_f64).floor() as i32;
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

            // Exact Vanilla vertical rounding (`doom_og/r_segs.c:222, 243`):
            // top edges round up (`ceil`), bottom edges round down (`floor` inclusive -> `floor + 1` exclusive).
            let top_y = (half_h - ((effective_front_ceil - self.vz) * focal) * inv_z).ceil() as i32;
            let bot_y = (half_h - ((front_floor - self.vz) * focal) * inv_z).floor() as i32 + 1;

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
                            front_floor + mid_tex.map(|t| t.height as f32).unwrap_or(128.0)
                        } else {
                            front_ceil
                        } + seg.row_offset;
                        self.draw_tex_col(xu, y0, y1, u, v_anchor, dist, focal, mid_tex, shade);
                    }
                    self.ceiling_clip[xu] = fclip;
                    self.solid_cols += 1;
                }
                Some((back_floor, back_ceil, back_sky, _, _, _)) => {
                    // Exact Vanilla tier rounding (`doom_og/r_segs.c:297, 325`):
                    // upper-wall bottom rounds down (`floor` inclusive -> `floor + 1` exclusive),
                    // lower-wall top rounds up (`ceil`).
                    let btop_y = (half_h - ((back_ceil - self.vz) * focal) * inv_z).floor() as i32 + 1;
                    let bbot_y = (half_h - ((back_floor - self.vz) * focal) * inv_z).ceil() as i32;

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
                                back_ceil + top_tex.map(|t| t.height as f32).unwrap_or(128.0)
                            } + seg.row_offset;
                            self.draw_tex_col(
                                xu, u_start, u_end, u, v_anchor, dist, focal, top_tex, shade,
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
                                xu, l_start, l_end, u, v_anchor, dist, focal, bot_tex, shade,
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
        v_anchor: f32,
        dist: f32,
        focal: f32,
        tex: Option<&WallTexture>,
        shade: usize,
    ) {
        let half_h = (self.view.height as f32) * 0.5;
        let inv_focal = dist / focal;
        let y0 = y0.max(0);
        let y1 = y1.min(self.view.height as i32);
        if let Some(t) = tex {
            for y in y0..y1 {
                let world_z = self.vz - ((y as f32) - half_h) * inv_focal;
                let v = (v_anchor - world_z).floor() as i32;
                let px = self.atlas.shade(t.sample(u, v), shade);
                self.put_pixel(x, y as usize, px);
            }
        } else {
            let px = self.atlas.shade(84, shade);
            for y in y0..y1 {
                self.put_pixel(x, y as usize, px);
            }
        }
    }

    fn draw_sky_col(&mut self, x: usize, y0: i32, y1: i32, sky_tex: Option<&WallTexture>) {
        let y0 = y0.max(0);
        let y1 = y1.min(self.view.height as i32);
        if let Some(sky) = sky_tex {
            let half_w = (self.render_width as f32) * 0.5;
            let col_angle = self.angle_rad - ((x as f32) - half_w).atan2(half_w);
            let u = ((col_angle / std::f32::consts::TAU) * 1024.0).floor() as i32;
            let centery = (self.view.height as f32) * 0.5;
            let inv_scale = (SCREEN_WIDTH as f32) / (self.view.width as f32);
            for y in y0..y1 {
                let v = (100.0 + ((y as f32) - centery) * inv_scale).floor() as i32 & 127;
                self.put_pixel(x, y as usize, sky.sample(u, v));
            }
        } else {
            for y in y0..y1 {
                self.put_pixel(x, y as usize, 196);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_flat_col(
        &mut self,
        x: usize,
        y0: i32,
        y1: i32,
        plane_dz: f32,
        is_ceil: bool,
        flat: Option<&[u8; 4096]>,
        sector_light: i16,
    ) {
        let y0 = y0.max(0);
        let y1 = y1.min(self.view.height as i32);
        if y0 >= y1 || plane_dz <= 0.01 {
            return;
        }
        let half_w = (self.render_width as f32) * 0.5;
        let half_h = (self.view.height as f32) * 0.5;
        let focal_y = (self.view.width as f32) * 0.5;
        let rx = ((x as f32) - half_w) / half_w;
        let dir_x = self.cos_a + rx * self.sin_a;
        let dir_y = self.sin_a - rx * self.cos_a;

        for y in y0..y1 {
            let dy = if is_ceil {
                half_h - ((y as f32) + 0.5)
            } else {
                ((y as f32) + 0.5) - half_h
            };
            if dy <= 0.0 {
                continue;
            }
            let dist = (plane_dz * focal_y) / dy;
            let shade = self.zlight(sector_light, dist);
            let color = if let Some(f) = flat {
                let wx = (self.vx + dir_x * dist).floor() as i32;
                let wy = (-self.vy - dir_y * dist).floor() as i32;
                let tx = (wx & 63) as usize;
                let ty = (wy & 63) as usize;
                f[ty * 64 + tx]
            } else if is_ceil {
                96
            } else {
                104
            };
            let shaded = self.atlas.shade(color, shade);
            self.put_pixel(x, y as usize, shaded);
        }
    }

    /// Exact port of Vanilla `R_RenderMaskedSegRange` (`r_segs.c:103-190`):
    /// draws transparent two-sided mid-textures (fences, bars, grates) in `x1..=x2`.
    fn render_masked_seg_range(&mut self, ds_idx: usize, x1: i32, x2: i32, min_dist: f32) {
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
        let back_sec = &self.level.sectors[back_idx];
        let front_floor = (front_sec.floor_height.0 as f32) / 65536.0;
        let front_ceil = (front_sec.ceiling_height.0 as f32) / 65536.0;
        let back_floor = (back_sec.floor_height.0 as f32) / 65536.0;
        let back_ceil = (back_sec.ceiling_height.0 as f32) / 65536.0;

        // Vanilla `r_segs.c:144-156` vertical anchoring for masked mid-textures
        let v_anchor = if (seg.flags & ML_DONTPEGBOTTOM) != 0 {
            front_floor.max(back_floor) + (tex.height as f32)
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

        let half_h = (self.view.height as f32) * 0.5;
        let focal = (self.view.width as f32) * 0.5;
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
                let inv_focal = dist / focal;
                let xu = x as usize;
                for y in ct..cb {
                    let world_z = self.vz - ((y as f32) - half_h) * inv_focal;
                    let v = (v_anchor - world_z).floor() as i32;
                    if let Some(color) = tex.sample_masked(u, v) {
                        let shaded = self.atlas.shade(color, shade);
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
        enum SpriteSrc {
            Thing(usize),
            Missile(usize),
            Puff(usize),
            TeleportFog(usize),
        }

        let half_w = (self.render_width as f32) * 0.5;
        let half_h = (self.view.height as f32) * 0.5;
        let focal_x = half_w;
        let focal_y = (self.view.width as f32) * 0.5;

        let mut vis: Vec<(SpriteSrc, f32, f32)> = Vec::new();
        for (ti, th) in self.level.things.iter().enumerate() {
            if !th.active || (th.flags & doom_sim::things::MF_NOSECTOR) != 0 {
                continue;
            }
            let dx = (th.x.0 as f32) / 65536.0 - self.vx;
            let dy = (th.y.0 as f32) / 65536.0 - self.vy;
            let tz = dx * self.cos_a + dy * self.sin_a;
            if tz < 4.0 {
                continue;
            }
            let tx = dx * self.sin_a - dy * self.cos_a;
            if tx.abs() > tz * 4.0 {
                continue;
            }
            vis.push((SpriteSrc::Thing(ti), tz, tx));
        }
        for (mi, m) in self.level.missiles.iter().enumerate() {
            if !m.active {
                continue;
            }
            let dx = (m.x.0 as f32) / 65536.0 - self.vx;
            let dy = (m.y.0 as f32) / 65536.0 - self.vy;
            let tz = dx * self.cos_a + dy * self.sin_a;
            if tz < 4.0 {
                continue;
            }
            let tx = dx * self.sin_a - dy * self.cos_a;
            if tx.abs() > tz * 4.0 {
                continue;
            }
            vis.push((SpriteSrc::Missile(mi), tz, tx));
        }
        for (pi, p) in self.level.puffs.iter().enumerate() {
            if !p.active {
                continue;
            }
            let dx = (p.x.0 as f32) / 65536.0 - self.vx;
            let dy = (p.y.0 as f32) / 65536.0 - self.vy;
            let tz = dx * self.cos_a + dy * self.sin_a;
            if tz < 4.0 {
                continue;
            }
            let tx = dx * self.sin_a - dy * self.cos_a;
            if tx.abs() > tz * 4.0 {
                continue;
            }
            vis.push((SpriteSrc::Puff(pi), tz, tx));
        }
        for (fi, f) in self.level.teleport_fogs.iter().enumerate() {
            if !f.active {
                continue;
            }
            let dx = (f.x.0 as f32) / 65536.0 - self.vx;
            let dy = (f.y.0 as f32) / 65536.0 - self.vy;
            let tz = dx * self.cos_a + dy * self.sin_a;
            if tz < 4.0 {
                continue;
            }
            let tx = dx * self.sin_a - dy * self.cos_a;
            if tx.abs() > tz * 4.0 {
                continue;
            }
            vis.push((SpriteSrc::TeleportFog(fi), tz, tx));
        }
        // Sort back-to-front (far to near)
        vis.sort_by(|a, b| b.1.total_cmp(&a.1));

        const ANG45: u32 = 0x2000_0000;
        const FUZZ_TABLE: [i32; 50] = [
            1, -1, 1, -1, 1, 1, -1, 1, 1, -1, 1, 1, 1, -1, 1, 1, 1, -1, -1, -1, -1, 1, -1, -1, 1,
            1, 1, 1, -1, 1, -1, 1, 1, -1, -1, 1, 1, -1, -1, -1, -1, 1, 1, 1, 1, -1, 1, 1, -1, 1,
        ];
        let mut fuzzpos = *self.fuzzpos;
        let view_fx = self.view_fx;
        let view_fy = self.view_fy;

        for (src, tz, tx) in vis {
            let (wx, wy, wz, fullbright, fuzzy, trans_id, patch_opt) = match src {
                SpriteSrc::Thing(ti) => {
                    let th = self.level.things[ti];
                    let ang = doom_sim::level::point_to_angle(view_fx, view_fy, th.x, th.y);
                    let rot = (ang
                        .wrapping_sub(th.angle)
                        .wrapping_add((ANG45 / 2).wrapping_mul(9))
                        >> 29) as usize;
                    let frame = (th.frame & doom_sim::things::FF_FRAMEMASK) as u8;
                    let fb = (th.frame & doom_sim::things::FF_FULLBRIGHT) != 0;
                    let is_fuzzy = (th.flags & doom_sim::things::MF_SHADOW) != 0;
                    let trans = (th.flags & doom_sim::info::MF_TRANSLATION) >> 26;
                    let patch_opt = self.atlas.get_sprite(th.sprite, frame, rot);
                    (th.x, th.y, th.z, fb, is_fuzzy, trans, patch_opt)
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
                        let ang = doom_sim::level::point_to_angle(view_fx, view_fy, m.x, m.y);
                        let rot = (ang
                            .wrapping_sub(m.angle)
                            .wrapping_add((ANG45 / 2).wrapping_mul(9))
                            >> 29) as usize;
                        self.atlas.get_sprite(spr_num, frame, rot)
                    } else {
                        self.atlas.get_fx_sprite(spr, frame).map(|p| (p, false))
                    };
                    (m.x, m.y, m.z, fb, false, 0, patch_opt)
                }
                SpriteSrc::Puff(pi) => {
                    let p = self.level.puffs[pi];
                    let fb = p.frame == 0;
                    (
                        p.x,
                        p.y,
                        p.z,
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
                        f.x,
                        f.y,
                        f.z,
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
            let _height = i16::from_le_bytes([patch[2], patch[3]]) as i32;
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
            let x1 = (screen_x - (left_offset as f32) * scale_x).floor() as i32;
            let x2 = (screen_x + ((width - left_offset) as f32) * scale_x).floor() as i32 - 1;
            if x2 < 0 || x1 >= self.render_width as i32 {
                continue;
            }

            let th_z = (wz.0 as f32) / 65536.0;
            let top_world_z = th_z + (top_offset as f32);
            let ss_idx = self.level.point_in_subsector(wx, wy);
            let sec_idx = self.level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
            if !self.visited_sectors.get(sec_idx).copied().unwrap_or(false) {
                continue;
            }
            let shade = if fullbright && self.fixed_colormap.is_none() {
                0
            } else {
                self.scalelight(self.level.sectors[sec_idx].light_level, tz, 0)
            };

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

            for sx in ix1..=ix2 {
                let xu = sx as usize;
                let sp_col = (sx - ix1) as usize;
                let ct = cliptop[sp_col];
                let cb = clipbot[sp_col];
                if ct >= cb {
                    continue;
                }
                let raw_col = (((sx as f32) - screen_x) * inv_scale_x + (left_offset as f32)).floor() as i32;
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

                while pos < patch.len() {
                    let topdelta = patch[pos];
                    if topdelta == 0xff {
                        break;
                    }
                    if pos + 3 >= patch.len() {
                        break;
                    }
                    let length = patch[pos + 1] as usize;
                    let data_start = pos + 3;
                    let data_end = data_start + length;
                    if data_end > patch.len() {
                        break;
                    }
                    let post_top_z = top_world_z - (topdelta as f32);
                    let post_bot_z = post_top_z - (length as f32);
                    let sy0 = (half_h - (post_top_z - self.vz) * scale_y).ceil() as i32;
                    let sy1 = (half_h - (post_bot_z - self.vz) * scale_y).ceil() as i32;
                    let (min_y, max_y) = if fuzzy {
                        (ct.max(1), cb.min((self.view.height as i32) - 1))
                    } else {
                        (ct, cb)
                    };
                    let cy0 = sy0.max(min_y);
                    let cy1 = sy1.min(max_y);
                    for sy in cy0..cy1 {
                        let wz = self.vz - ((sy as f32) - half_h) * inv_scale_y;
                        let row = (post_top_z - wz).floor() as i32;
                        if row >= 0 && (row as usize) < length {
                            let px = if fuzzy {
                                let fy = (sy + FUZZ_TABLE[fuzzpos])
                                    .clamp(0, (self.view.height as i32) - 1);
                                fuzzpos = (fuzzpos + 1) % FUZZ_TABLE.len();
                                let screen_x = self.view.x + (xu << self.detail_shift);
                                let bg = self.fb.pixels
                                    [(self.view.y + fy as usize) * SCREEN_WIDTH + screen_x];
                                self.atlas.shade(bg, 6)
                            } else {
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
                                self.atlas.shade(pal_px, shade)
                            };
                            self.put_pixel(xu, sy as usize, px);
                        }
                    }
                    pos = data_end + 1;
                }
            }
        }
        *self.fuzzpos = fuzzpos;
    }
}

/// Draw a single psprite (`R_DrawPSprite`), scaled and clipped to `view`.
#[allow(clippy::too_many_arguments)]
fn draw_psprite(
    fb: &mut Framebuffer,
    atlas: &TextureAtlas,
    view: ViewRect,
    detail_shift: usize,
    frame: doom_sim::weapons::PspriteFrame,
    ps_sx: f32,
    ps_sy: f32,
    weapon_shade: usize,
    fixed_colormap: Option<usize>,
    fuzzy: bool,
    fuzzpos: &mut usize,
) {
    let Some(patch) = atlas.get_psprite(frame.sprite, frame.frame) else {
        return;
    };
    if patch.len() < 8 {
        return;
    }
    let width = i16::from_le_bytes([patch[0], patch[1]]) as i32;
    let left_offset = i16::from_le_bytes([patch[4], patch[5]]) as i32;
    let top_offset = i16::from_le_bytes([patch[6], patch[7]]) as i32;
    if width <= 0 {
        return;
    }

    let scale = (view.width as f32) / (SCREEN_WIDTH as f32);
    let inv_scale = 1.0 / scale;
    let center_y = (view.height as f32) * 0.5;
    let origin_x = ps_sx - (left_offset as f32);

    let shade = if let Some(cm) = fixed_colormap {
        cm
    } else if frame.fullbright {
        0
    } else {
        weapon_shade
    };

    const FUZZ_TABLE: [i32; 50] = [
        1, -1, 1, -1, 1, 1, -1, 1, 1, -1, 1, 1, 1, -1, 1, 1, 1, -1, -1, -1, -1, 1, -1, -1, 1, 1,
        1, 1, -1, 1, -1, 1, 1, -1, -1, 1, 1, -1, -1, -1, -1, 1, 1, 1, 1, -1, 1, 1, -1, 1,
    ];

    let render_w = view.width >> detail_shift;
    for col_idx in 0..render_w {
        let vx = col_idx << detail_shift;
        let col = (((vx as f32) * inv_scale) - origin_x).floor() as i32;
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
        while pos < patch.len() {
            let topdelta = patch[pos];
            if topdelta == 0xff {
                break;
            }
            if pos + 3 >= patch.len() {
                break;
            }
            let length = patch[pos + 1] as usize;
            let data_start = pos + 3;
            let data_end = data_start + length;
            if data_end > patch.len() {
                break;
            }
            let base_y = ps_sy - 100.5 - (top_offset as f32) + (topdelta as f32);
            let sy0 = (center_y + base_y * scale).ceil() as i32;
            let sy1 = (center_y + (base_y + (length as f32)) * scale).ceil() as i32;
            let (min_y, max_y) = if fuzzy {
                (1, (view.height as i32) - 1)
            } else {
                (0, view.height as i32)
            };
            let cy0 = sy0.max(min_y);
            let cy1 = sy1.min(max_y);
            for sy in cy0..cy1 {
                let row = (((sy as f32) - center_y) * inv_scale - base_y).floor() as i32;
                if row >= 0 && (row as usize) < length {
                    let dst_y = view.y + (sy as usize);
                    let dst_idx = dst_y * SCREEN_WIDTH + screen_x;
                    let px = if fuzzy {
                        let fy = (sy + FUZZ_TABLE[*fuzzpos]).clamp(0, (view.height as i32) - 1);
                        *fuzzpos = (*fuzzpos + 1) % FUZZ_TABLE.len();
                        let bg = fb.pixels[(view.y + fy as usize) * SCREEN_WIDTH + screen_x];
                        atlas.shade(bg, 6)
                    } else {
                        let raw = patch[data_start + (row as usize)];
                        atlas.shade(raw, shade)
                    };
                    fb.pixels[dst_idx] = px;
                    if detail_shift != 0 {
                        fb.pixels[dst_idx + 1] = px;
                    }
                }
            }
            pos = data_end + 1;
        }
    }
}

/// Draw all active player psprites (`R_DrawPlayerSprites`: `ps_weapon` then `ps_flash`).
fn draw_player_sprites(
    fb: &mut Framebuffer,
    body: &PlayerBody,
    level: &Level,
    atlas: &TextureAtlas,
    view: ViewRect,
    detail_shift: usize,
    fixed_colormap: Option<usize>,
    fuzzpos: &mut usize,
) {
    let ss_idx = level.point_in_subsector(body.x, body.y);
    let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
    let sector_light = level.sectors.get(sec_idx).map(|s| s.light_level).unwrap_or(255);
    let lightnum = ((sector_light.clamp(0, 255) as i32) >> 4) + body.extralight;
    let startmap = (15 - lightnum.clamp(0, 15)) * 4;
    let scaled_max = (47 * (SCREEN_WIDTH as i32)) / (view.width.max(1) as i32);
    let weapon_shade = (startmap - scaled_max / 2).clamp(0, 31) as usize;

    let fuzzy = body.invisibility_tics > 4 * 32
        || (body.invisibility_tics > 0 && (body.invisibility_tics & 8) != 0);

    let ps_sx = (body.weapons.ps_sx.0 as f32) / 65536.0;
    let ps_sy = (body.weapons.ps_sy.0 as f32) / 65536.0;

    if let Some(frame) = body.weapons.weapon_frame(level.level_time) {
        draw_psprite(
            fb,
            atlas,
            view,
            detail_shift,
            frame,
            ps_sx,
            ps_sy,
            weapon_shade,
            fixed_colormap,
            fuzzy,
            fuzzpos,
        );
    }
    if let Some(frame) = body.weapons.flash_frame() {
        draw_psprite(
            fb,
            atlas,
            view,
            detail_shift,
            frame,
            ps_sx,
            ps_sy,
            weapon_shade,
            fixed_colormap,
            fuzzy,
            fuzzpos,
        );
    }
}

/// Render the 3D BSP viewport for `screenblocks` (`3..=11`) and `detail_level` (`0` = High, `1` = Low).
#[allow(clippy::too_many_arguments)]
pub fn render_viewport(
    fb: &mut Framebuffer,
    renderer: &mut ViewportRenderer,
    body: &PlayerBody,
    level: &Level,
    rmap: &RenderMap,
    atlas: &TextureAtlas,
    screenblocks: u8,
    detail_level: u8,
) {
    let view = ViewRect::from_screenblocks(screenblocks);
    if view.width == 0 || view.height == 0 {
        return;
    }
    let detail_shift = usize::from(detail_level != 0);
    let render_width = view.width >> detail_shift;
    if render_width == 0 {
        return;
    }
    for vy in 0..view.height {
        let row_start = (view.y + vy) * SCREEN_WIDTH + view.x;
        fb.pixels[row_start..row_start + view.width].fill(0);
    }
    let angle_rad = ((body.angle as f64) * (std::f64::consts::TAU / 4_294_967_296.0)) as f32;
    let bob_f = (body.bob.0 as f32) / 65536.0;
    let view_bob = if body.z <= body.floorz {
        (bob_f * 0.5) * (((level.level_time as f32) * std::f32::consts::TAU) / 20.0).sin()
    } else {
        0.0
    };
    let vz = ((body.z.0 as f32) / 65536.0 + (body.viewheight.0 as f32) / 65536.0 + view_bob)
        .min((body.ceilingz.0 as f32) / 65536.0 - 4.0);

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

    renderer.visplanes.clear();
    renderer.drawsegs.clear();
    renderer.visited_sectors.clear();
    renderer.visited_sectors.resize(level.sectors.len(), false);

    let mut ctx = RenderCtx {
        fb,
        level,
        rmap,
        atlas,
        view,
        detail_shift,
        render_width,
        vx: (body.x.0 as f32) / 65536.0,
        vy: (body.y.0 as f32) / 65536.0,
        vz,
        view_fx: body.x,
        view_fy: body.y,
        angle_rad,
        cos_a: angle_rad.cos(),
        sin_a: angle_rad.sin(),
        extralight: body.extralight,
        fixed_colormap,
        ceiling_clip: [0; SCREEN_WIDTH],
        floor_clip: [view.height as i32; SCREEN_WIDTH],
        solid_cols: 0,
        visplanes: &mut renderer.visplanes,
        drawsegs: &mut renderer.drawsegs,
        visited_sectors: &mut renderer.visited_sectors,
        fuzzpos: &mut renderer.fuzzpos,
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
        body,
        level,
        atlas,
        view,
        detail_shift,
        fixed_colormap,
        ctx.fuzzpos,
    );
}
