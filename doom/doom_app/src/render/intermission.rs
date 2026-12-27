use doom_sim::intermission::{GameMode, Intermission, WiPhase};
use doom_wad::stack::WadStack;

use crate::render::{Framebuffer, VIRTUAL_HEIGHT, VIRTUAL_WIDTH};

// Vanilla `wi_stuff.c` layout constants
const WI_TITLEY: i32 = 2;
const SP_STATSX: i32 = 50;
const SP_STATSY: i32 = 50;
const SP_TIMEX: i32 = 16;
const SP_TIMEY: i32 = (VIRTUAL_HEIGHT as i32) - 32;

/// Vanilla `lnodes[3][9]` (`wi_stuff.c:177-218`): level node positions on `WIMAP0`..`WIMAP2`.
const LNODES: [[(i32, i32); 9]; 3] = [
    // Episode 1 (`WIMAP0`)
    [
        (185, 164),
        (148, 143),
        (69, 122),
        (209, 102),
        (116, 89),
        (166, 55),
        (71, 56),
        (135, 29),
        (71, 24),
    ],
    // Episode 2 (`WIMAP1`)
    [
        (254, 25),
        (97, 50),
        (188, 64),
        (128, 78),
        (214, 92),
        (133, 130),
        (208, 136),
        (148, 140),
        (235, 158),
    ],
    // Episode 3 (`WIMAP2`)
    [
        (156, 168),
        (48, 154),
        (174, 95),
        (265, 75),
        (130, 48),
        (279, 23),
        (198, 48),
        (140, 25),
        (281, 136),
    ],
];

struct WiAnimDef {
    is_level: bool,
    period: i32,
    nanims: usize,
    x: i32,
    y: i32,
    data1: u8, // 1-based level threshold for `ANIM_LEVEL`
}

const EPSD0_ANIMS: &[WiAnimDef] = &[
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 224, y: 104, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 184, y: 160, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 112, y: 136, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 72, y: 112, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 88, y: 96, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 64, y: 48, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 192, y: 40, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 136, y: 16, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 80, y: 16, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 64, y: 24, data1: 0 },
];

const EPSD1_ANIMS: &[WiAnimDef] = &[
    WiAnimDef { is_level: true, period: 11, nanims: 1, x: 128, y: 136, data1: 1 },
    WiAnimDef { is_level: true, period: 11, nanims: 1, x: 128, y: 136, data1: 2 },
    WiAnimDef { is_level: true, period: 11, nanims: 1, x: 128, y: 136, data1: 3 },
    WiAnimDef { is_level: true, period: 11, nanims: 1, x: 128, y: 136, data1: 4 },
    WiAnimDef { is_level: true, period: 11, nanims: 1, x: 128, y: 136, data1: 5 },
    WiAnimDef { is_level: true, period: 11, nanims: 1, x: 128, y: 136, data1: 6 },
    WiAnimDef { is_level: true, period: 11, nanims: 1, x: 128, y: 136, data1: 7 },
    WiAnimDef { is_level: true, period: 11, nanims: 3, x: 192, y: 144, data1: 8 },
    WiAnimDef { is_level: true, period: 11, nanims: 1, x: 128, y: 136, data1: 8 },
];

const EPSD2_ANIMS: &[WiAnimDef] = &[
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 104, y: 168, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 40, y: 136, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 160, y: 96, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 104, y: 80, data1: 0 },
    WiAnimDef { is_level: false, period: 11, nanims: 3, x: 120, y: 32, data1: 0 },
    WiAnimDef { is_level: false, period: 8, nanims: 3, x: 40, y: 0, data1: 0 },
];

const EPSD_ANIMS: [&[WiAnimDef]; 3] = [EPSD0_ANIMS, EPSD1_ANIMS, EPSD2_ANIMS];

/// Cached WAD patches for Vanilla Doom 1 / Doom II intermission screen (`wi_stuff.c`).
pub struct IntermissionRenderer {
    bg: Option<Vec<u8>>,
    wimap: [Option<Vec<u8>>; 3],                 // WIMAP0..WIMAP2 (Episodes 1-3)
    lnames: Vec<Option<Vec<u8>>>,                // CWILV00..CWILV31 (0-based)
    doom1_lnames: [[Option<Vec<u8>>; 9]; 4],     // WILV00..WILV38 (0-based [ep][map])
    splat: Option<Vec<u8>>,                      // WISPLAT
    yah: [Option<Vec<u8>>; 2],                   // WIURH0, WIURH1
    anims: [Vec<Vec<Option<Vec<u8>>>>; 3],       // WIA<ep><anim:02><frame:02>
    num: [Option<Vec<u8>>; 10],
    wiminus: Option<Vec<u8>>,
    percent: Option<Vec<u8>>,
    colon: Option<Vec<u8>>,
    finished: Option<Vec<u8>>,
    entering: Option<Vec<u8>>,
    kills: Option<Vec<u8>>,
    items: Option<Vec<u8>>,
    sp_secret: Option<Vec<u8>>,
    time: Option<Vec<u8>>,
    par: Option<Vec<u8>>,
    sucks: Option<Vec<u8>>,
}

#[inline]
fn patch_width(patch: &[u8]) -> i32 {
    if patch.len() < 4 {
        return 0;
    }
    i16::from_le_bytes([patch[0], patch[1]]) as i32
}

#[inline]
fn patch_height(patch: &[u8]) -> i32 {
    if patch.len() < 4 {
        return 0;
    }
    i16::from_le_bytes([patch[2], patch[3]]) as i32
}

#[inline]
fn patch_leftoffset(patch: &[u8]) -> i32 {
    if patch.len() < 8 {
        return 0;
    }
    i16::from_le_bytes([patch[4], patch[5]]) as i32
}

#[inline]
fn patch_topoffset(patch: &[u8]) -> i32 {
    if patch.len() < 8 {
        return 0;
    }
    i16::from_le_bytes([patch[6], patch[7]]) as i32
}

impl IntermissionRenderer {
    pub fn load(stack: &WadStack) -> Self {
        let get = |name: &str| stack.lump_data_by_name(name).map(|b| b.to_vec());

        let mut lnames = Vec::with_capacity(32);
        for i in 0..32 {
            let name = format!("CWILV{:02}", i);
            lnames.push(get(&name));
        }

        let wimap = std::array::from_fn(|ep| get(&format!("WIMAP{}", ep)));
        let doom1_lnames = std::array::from_fn(|ep| {
            std::array::from_fn(|m| get(&format!("WILV{}{}", ep, m)))
        });
        let anims = std::array::from_fn(|ep| {
            EPSD_ANIMS[ep]
                .iter()
                .enumerate()
                .map(|(j, def)| {
                    (0..def.nanims)
                        .map(|k| {
                            // Vanilla `wi_stuff.c:1676-1680`: ep 1 anim 8 reuses anim 4's patch.
                            if ep == 1 && j == 8 {
                                get(&format!("WIA104{:02}", k))
                            } else {
                                get(&format!("WIA{}{:02}{:02}", ep, j, k))
                            }
                        })
                        .collect()
                })
                .collect()
        });

        let num = std::array::from_fn(|i| {
            let name = format!("WINUM{}", i);
            get(&name)
        });

        Self {
            bg: get("INTERPIC"),
            wimap,
            lnames,
            doom1_lnames,
            splat: get("WISPLAT"),
            yah: [get("WIURH0"), get("WIURH1")],
            anims,
            num,
            wiminus: get("WIMINUS"),
            percent: get("WIPCNT"),
            colon: get("WICOLON"),
            finished: get("WIF"),
            entering: get("WIENTER"),
            kills: get("WIOSTK"),
            items: get("WIOSTI"),
            sp_secret: get("WISCRT2"),
            time: get("WITIME"),
            par: get("WIPAR"),
            sucks: get("WISUCKS"),
        }
    }

    /// Vanilla `WI_Drawer` (`wi_stuff.c:1772-1793`).
    pub fn draw(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], wi: &Intermission) {
        fb.clear(pal_u32, 0);
        let bg = if wi.mode() == GameMode::Doom1 && (1..=3).contains(&wi.episode()) {
            self.wimap[(wi.episode() - 1) as usize]
                .as_deref()
                .or(self.bg.as_deref())
        } else {
            self.bg.as_deref()
        };
        if let Some(bg) = bg {
            fb.draw_patch(pal_u32, 0, 0, bg);
        }

        if wi.mode() == GameMode::Doom1 && (1..=3).contains(&wi.episode()) {
            self.draw_animated_back(fb, pal_u32, wi);
        }

        match wi.phase() {
            WiPhase::StatCount => self.draw_stats(fb, pal_u32, wi),
            WiPhase::ShowNextLoc | WiPhase::NoState => self.draw_no_state(fb, pal_u32, wi),
        }
    }

    /// Vanilla `WI_drawAnimatedBack` (`wi_stuff.c:583-600`).
    fn draw_animated_back(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        wi: &Intermission,
    ) {
        let ep = (wi.episode() - 1) as usize;
        let defs = EPSD_ANIMS[ep];
        let bcnt = wi.bcnt().max(0);
        let next_0based = wi.next_map.saturating_sub(1);

        for (i, def) in defs.iter().enumerate() {
            let frame = if def.is_level {
                // Vanilla `WI_updateAnimatedBack` (`wi_stuff.c:566-575`):
                // Episode 2 (`WIMAP1`) level-triggered tower animations.
                if (wi.phase() == WiPhase::StatCount && i == 7) || next_0based != def.data1 {
                    continue;
                }
                if def.nanims <= 1 {
                    0
                } else {
                    ((bcnt / def.period) as usize).min(def.nanims - 1)
                }
            } else if def.nanims <= 1 {
                0
            } else {
                ((bcnt / def.period) as usize) % def.nanims
            };
            if let Some(Some(patch)) = self.anims[ep].get(i).and_then(|frames| frames.get(frame)) {
                fb.draw_patch(pal_u32, def.x, def.y, patch);
            }
        }
    }

    fn level_name_patch(&self, wi: &Intermission, map_1based: u8) -> Option<&[u8]> {
        let idx = map_1based.saturating_sub(1) as usize;
        if wi.mode() == GameMode::Doom1 {
            let ep = wi.episode().saturating_sub(1) as usize;
            self.doom1_lnames
                .get(ep)
                .and_then(|ep_names| ep_names.get(idx))
                .and_then(|p| p.as_deref())
        } else {
            self.lnames.get(idx).and_then(|p| p.as_deref())
        }
    }

    /// Vanilla `WI_drawOnLnode` (`wi_stuff.c:456-496`).
    fn draw_on_lnode(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        ep: usize,
        node: usize,
        patches: &[Option<&[u8]>],
    ) {
        let Some(&(nx, ny)) = LNODES.get(ep).and_then(|e| e.get(node)) else {
            return;
        };
        for p in patches.iter().flatten() {
            let left = nx - patch_leftoffset(p);
            let top = ny - patch_topoffset(p);
            let right = left + patch_width(p);
            let bottom = top + patch_height(p);
            if left >= 0 && right < VIRTUAL_WIDTH as i32 && top >= 0 && bottom < VIRTUAL_HEIGHT as i32
            {
                fb.draw_patch(pal_u32, nx, ny, p);
                return;
            }
        }
        // Fallback: draw first available patch even if near edge
        if let Some(Some(p)) = patches.first() {
            fb.draw_patch(pal_u32, nx, ny, p);
        }
    }

    /// Vanilla `WI_drawLF` (`wi_stuff.c:421-434`): "<LevelName> Finished!"
    fn draw_lf(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], wi: &Intermission) {
        let mut y = WI_TITLEY;
        if let Some(lname) = self.level_name_patch(wi, wi.current_map) {
            let x = (VIRTUAL_WIDTH as i32 - patch_width(lname)) / 2;
            fb.draw_patch(pal_u32, x, y, lname);
            y += (5 * patch_height(lname)) / 4;
        }
        if let Some(fin) = &self.finished {
            let x = (VIRTUAL_WIDTH as i32 - patch_width(fin)) / 2;
            fb.draw_patch(pal_u32, x, y, fin);
        }
    }

    /// Vanilla `WI_drawEL` (`wi_stuff.c:439-453`): "Entering <LevelName>"
    fn draw_el(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], wi: &Intermission) {
        let mut y = WI_TITLEY;
        if let Some(ent) = &self.entering {
            let x = (VIRTUAL_WIDTH as i32 - patch_width(ent)) / 2;
            fb.draw_patch(pal_u32, x, y, ent);
        }
        if let Some(lname) = self.level_name_patch(wi, wi.next_map) {
            y += (5 * patch_height(lname)) / 4;
            let x = (VIRTUAL_WIDTH as i32 - patch_width(lname)) / 2;
            fb.draw_patch(pal_u32, x, y, lname);
        }
    }

    /// Vanilla `WI_drawNum` (`wi_stuff.c:612-666`).
    fn draw_num(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        mut x: i32,
        y: i32,
        mut n: i32,
        mut digits: i32,
    ) -> i32 {
        let fontwidth = self.num[0].as_deref().map(patch_width).unwrap_or(14);

        if digits < 0 {
            if n == 0 {
                digits = 1;
            } else {
                digits = 0;
                let mut temp = n;
                while temp != 0 {
                    temp /= 10;
                    digits += 1;
                }
            }
        }

        let neg = n < 0;
        if neg {
            n = -n;
        }

        // Non-number sentinel
        if n == 1994 {
            return 0;
        }

        while digits > 0 {
            digits -= 1;
            x -= fontwidth;
            if let Some(p) = &self.num[(n % 10) as usize] {
                fb.draw_patch(pal_u32, x, y, p);
            }
            n /= 10;
        }

        if neg {
            x -= 8;
            if let Some(m) = &self.wiminus {
                fb.draw_patch(pal_u32, x, y, m);
            }
        }

        x
    }

    /// Vanilla `WI_drawPercent` (`wi_stuff.c:669-679`).
    fn draw_percent(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        x: i32,
        y: i32,
        p: i32,
    ) {
        if p < 0 {
            return;
        }
        if let Some(pct) = &self.percent {
            fb.draw_patch(pal_u32, x, y, pct);
        }
        self.draw_num(fb, pal_u32, x, y, p, -1);
    }

    /// Vanilla `WI_drawTime` (`wi_stuff.c:688-721`).
    fn draw_time(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        mut x: i32,
        y: i32,
        t: i32,
    ) {
        if t < 0 {
            return;
        }
        if t <= 61 * 59 {
            let colon_w = self.colon.as_deref().map(patch_width).unwrap_or(8);
            let mut div = 1;
            loop {
                let n = (t / div) % 60;
                x = self.draw_num(fb, pal_u32, x, y, n, 2) - colon_w;
                div *= 60;
                if div == 60 || (t / div) != 0 {
                    if let Some(c) = &self.colon {
                        fb.draw_patch(pal_u32, x, y, c);
                    }
                }
                if (t / div) == 0 {
                    break;
                }
            }
        } else if let Some(sucks) = &self.sucks {
            fb.draw_patch(pal_u32, x - patch_width(sucks), y, sucks);
        }
    }

    /// Vanilla `WI_drawStats` (`wi_stuff.c:1436-1468`).
    fn draw_stats(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], wi: &Intermission) {
        let num_h = self.num[0].as_deref().map(patch_height).unwrap_or(14);
        let lh = (3 * num_h) / 2;

        self.draw_lf(fb, pal_u32, wi);

        if let Some(p) = &self.kills {
            fb.draw_patch(pal_u32, SP_STATSX, SP_STATSY, p);
        }
        self.draw_percent(
            fb,
            pal_u32,
            VIRTUAL_WIDTH as i32 - SP_STATSX,
            SP_STATSY,
            wi.cnt_kills(),
        );

        if let Some(p) = &self.items {
            fb.draw_patch(pal_u32, SP_STATSX, SP_STATSY + lh, p);
        }
        self.draw_percent(
            fb,
            pal_u32,
            VIRTUAL_WIDTH as i32 - SP_STATSX,
            SP_STATSY + lh,
            wi.cnt_items(),
        );

        if let Some(p) = &self.sp_secret {
            fb.draw_patch(pal_u32, SP_STATSX, SP_STATSY + 2 * lh, p);
        }
        self.draw_percent(
            fb,
            pal_u32,
            VIRTUAL_WIDTH as i32 - SP_STATSX,
            SP_STATSY + 2 * lh,
            wi.cnt_secret(),
        );

        if let Some(p) = &self.time {
            fb.draw_patch(pal_u32, SP_TIMEX, SP_TIMEY, p);
        }
        self.draw_time(
            fb,
            pal_u32,
            (VIRTUAL_WIDTH as i32) / 2 - SP_TIMEX,
            SP_TIMEY,
            wi.cnt_time(),
        );

        if let Some(p) = &self.par {
            fb.draw_patch(pal_u32, (VIRTUAL_WIDTH as i32) / 2 + SP_TIMEX, SP_TIMEY, p);
        }
        self.draw_time(
            fb,
            pal_u32,
            VIRTUAL_WIDTH as i32 - SP_TIMEX,
            SP_TIMEY,
            wi.cnt_par(),
        );
    }

    /// Vanilla `WI_drawNoState` / `WI_drawShowNextLoc` (`wi_stuff.c:771-816`).
    fn draw_no_state(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], wi: &Intermission) {
        if wi.mode() == GameMode::Doom1 && (1..=3).contains(&wi.episode()) {
            let ep = (wi.episode() - 1) as usize;
            let last_0based = wi.current_map.saturating_sub(1) as usize;
            let next_0based = wi.next_map.saturating_sub(1) as usize;
            let last = if last_0based == 8 {
                next_0based.saturating_sub(1)
            } else {
                last_0based
            };

            let splat = [self.splat.as_deref()];
            for i in 0..=last.min(7) {
                self.draw_on_lnode(fb, pal_u32, ep, i, &splat);
            }
            if wi.didsecret() {
                self.draw_on_lnode(fb, pal_u32, ep, 8, &splat);
            }
            if wi.snl_pointeron() {
                let yah = [self.yah[0].as_deref(), self.yah[1].as_deref()];
                self.draw_on_lnode(fb, pal_u32, ep, next_0based, &yah);
            }
        }

        if wi.mode() != GameMode::Commercial || wi.next_map != 31 {
            self.draw_el(fb, pal_u32, wi);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{test_solid_patch, FrameLayout};
    use doom_sim::compat::CompatFlags;
    use doom_sim::game_tables::GameTables;
    use doom_sim::intermission::ExitKind;

    fn test_pal_u32() -> [u32; 256] {
        let mut pal = [0u32; 256];
        for (i, slot) in pal.iter_mut().enumerate().skip(1) {
            *slot = 0x0001_0000 | ((i as u32) << 8) | (255 - i as u32);
        }
        pal
    }

    #[test]
    fn intermission_is_a_centered_4x3_screen_with_black_bars() {
        let pal = test_pal_u32();
        let tables = GameTables::vanilla();
        let wi = Intermission::start(
            &tables,
            GameMode::Doom1,
            1,
            1,
            ExitKind::Normal,
            false,
            35,
            0,
            1,
            0,
            1,
            0,
            1,
            CompatFlags::EMPTY,
            None,
        );
        let (fb_w, fb_h) = (1920usize, 1080usize);
        let layout = FrameLayout::new(fb_w, fb_h);

        let mut renderer = IntermissionRenderer::load(&WadStack::new());
        renderer.bg = Some(test_solid_patch(320, 200, 0, 0, 7));
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(0x00DEADBE);
        renderer.draw(&mut fb, &pal, &wi);
        for y in 0..fb_h {
            for x in 0..fb_w {
                let inside = x >= layout.content.x
                    && x < layout.content.right()
                    && y >= layout.content.y
                    && y < layout.content.bottom();
                let expected = if inside { pal[7] } else { pal[0] };
                assert_eq!(fb.pixels[y * fb_w + x], expected, "pixel ({x},{y})");
            }
        }

        // Missing background still clears the full target instead of leaving
        // stale widescreen pixels in the bars.
        let empty = IntermissionRenderer::load(&WadStack::new());
        let mut blank = Framebuffer::new(fb_w, fb_h);
        blank.clear_u32(0x00DEADBE);
        empty.draw(&mut blank, &pal, &wi);
        assert!(blank.pixels.iter().all(|&p| p == pal[0]));
    }
}
