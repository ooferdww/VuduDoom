//! 1:1 Vanilla Doom configuration persistence (`doom_og/m_misc.c::defaults[]`).
//!
//! Saves and loads every single setting from Vanilla Doom 1.10's `M_LoadDefaults`
//! and `M_SaveDefaults` in the exact `<name>\t\t<value>` / `<name>\t\t"<str>"`
//! format without interfering with Vudu's native audio subsystem.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use vudu_platform::{Key, WindowMode};

// Vanilla Doom key codes (`doom_og/doomdef.h`)
pub const KEY_RIGHTARROW: i32 = 0xae;
pub const KEY_LEFTARROW: i32 = 0xac;
pub const KEY_UPARROW: i32 = 0xad;
pub const KEY_DOWNARROW: i32 = 0xaf;
pub const KEY_ESCAPE: i32 = 27;
pub const KEY_ENTER: i32 = 13;
pub const KEY_TAB: i32 = 9;
pub const KEY_BACKSPACE: i32 = 127;
pub const KEY_PAUSE: i32 = 0xff;
pub const KEY_EQUALS: i32 = 0x3d;
pub const KEY_MINUS: i32 = 0x2d;
pub const KEY_RSHIFT: i32 = 0x80 + 0x36; // 0xb6
pub const KEY_RCTRL: i32 = 0x80 + 0x1d;  // 0x9d
pub const KEY_RALT: i32 = 0x80 + 0x38;   // 0xb8
pub const KEY_F1: i32 = 0x80 + 0x3b;
pub const KEY_F2: i32 = 0x80 + 0x3c;
pub const KEY_F3: i32 = 0x80 + 0x3d;
pub const KEY_F4: i32 = 0x80 + 0x3e;
pub const KEY_F5: i32 = 0x80 + 0x3f;
pub const KEY_F6: i32 = 0x80 + 0x40;
pub const KEY_F7: i32 = 0x80 + 0x41;
pub const KEY_F8: i32 = 0x80 + 0x42;
pub const KEY_F9: i32 = 0x80 + 0x43;
pub const KEY_F10: i32 = 0x80 + 0x44;
pub const KEY_F11: i32 = 0x80 + 0x57;
pub const KEY_F12: i32 = 0x80 + 0x58;

/// Internal render-resolution scale preset (percent of the presentation target).
/// The UI cycles these fixed presets; values loaded from config normalize to the
/// nearest preset. Dynamic resolution adjusts runtime scale independently and
/// never persists its temporary scale.
pub const RESOLUTION_SCALE_PRESETS: [i32; 6] = [100, 75, 50, 40, 33, 25];

pub fn normalize_resolution_scale(value: i32) -> i32 {
    if RESOLUTION_SCALE_PRESETS.contains(&value) {
        return value;
    }
    let mut best = RESOLUTION_SCALE_PRESETS[0];
    let mut best_dist = (value - best).abs();
    for &preset in RESOLUTION_SCALE_PRESETS.iter().skip(1) {
        let dist = (value - preset).abs();
        // Ties prefer the larger scale so odd values do not needlessly drop
        // resolution detail.
        if dist < best_dist || (dist == best_dist && preset > best) {
            best = preset;
            best_dist = dist;
        }
    }
    best
}

/// Presentation filter used when the internal render size differs from the
/// window/presentation target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PixelScaling {
    #[default]
    Nearest,
    /// Smooth pixel-art upscaling (`SDL_SCALEMODE_PIXELART`).
    Smooth,
}

impl PixelScaling {
    pub const fn as_i32(self) -> i32 {
        match self {
            Self::Nearest => 0,
            Self::Smooth => 1,
        }
    }

    pub const fn from_i32(value: i32) -> Self {
        match value {
            1 => Self::Smooth,
            _ => Self::Nearest,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Nearest => "NEAREST",
            Self::Smooth => "SMOOTH",
        }
    }
}

/// Selectable sector/distance lighting ramp.
///
/// Vanilla and Smooth use exact COLORMAP rows with different light-table
/// quantization; Interpolated preserves Vudu's existing 256-row ramp between
/// all adjacent exact rows; True-Color fades directly from row 0 to row 31.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LightingMode {
    Vanilla,
    Smooth,
    Interpolated,
    #[default]
    TrueColor,
}

impl LightingMode {
    pub const fn as_i32(self) -> i32 {
        match self {
            Self::Vanilla => 0,
            Self::Smooth => 1,
            Self::Interpolated => 2,
            Self::TrueColor => 3,
        }
    }

    pub const fn from_i32(value: i32) -> Self {
        match value {
            0 => Self::Vanilla,
            1 => Self::Smooth,
            2 => Self::Interpolated,
            _ => Self::TrueColor,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Vanilla => "VANILLA",
            Self::Smooth => "SMOOTH",
            Self::Interpolated => "INTERPOLATED",
            Self::TrueColor => "TRUE-COLOR",
        }
    }

    /// True when shading uses an interpolated 256-row RGB ramp.
    pub const fn uses_interpolated_rows(self) -> bool {
        matches!(self, Self::Interpolated | Self::TrueColor)
    }
}

/// Auto VSync default: ON only for common fixed 60/75 Hz panels, OFF for other
/// refresh rates (including high-refresh and variable-refresh displays). An
/// explicit user choice always overrides this.
pub fn default_vsync_for_refresh(refresh_hz: Option<u32>) -> bool {
    matches!(refresh_hz, Some(60) | Some(75))
}

/// Sky horizontal/vertical projection mode in the Display menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkyProjection {
    /// Vanilla tangent horizontal projection plus per-column vertical
    /// stretch toward the screen edges, completing the cylindrical look.
    #[default]
    Cylindrical,
    /// Uniform linear sky columns with square texels.
    Linear,
    /// Original Doom/DSDA tangent projection.
    Vanilla,
}

impl SkyProjection {
    pub const fn as_i32(self) -> i32 {
        match self {
            Self::Cylindrical => 1,
            Self::Linear => 2,
            Self::Vanilla => 3,
        }
    }

    pub const fn from_i32(value: i32) -> Self {
        match value {
            2 => Self::Linear,
            3 => Self::Vanilla,
            _ => Self::Cylindrical,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Cylindrical => "CYLINDRICAL",
            Self::Linear => "LINEAR",
            Self::Vanilla => "VANILLA",
        }
    }
}

/// Complete Vanilla Doom 1.10 `defaults[]` configuration table (all 41 entries)
/// plus Vudu-only display/gameplay extensions (`window_mode`, `widescreen`,
/// `resolution_width`, `resolution_height`, `resolution_scale`,
/// `pixel_scaling`, `vsync`, `uncapped_fps`, `fps_limit`, `show_fps`,
/// `always_run`, `aniso_flats`, `sky_projection`, `lighting_mode`,
/// `brightmaps`, `stretch_sky`, `dynamic_resolution`) persisted to the same
/// `default.cfg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoomConfig {
    pub mouse_sensitivity: i32,
    pub sfx_volume: i32,
    pub music_volume: i32,
    pub show_messages: i32,

    pub key_right: i32,
    pub key_left: i32,
    pub key_up: i32,
    pub key_down: i32,
    pub key_strafeleft: i32,
    pub key_straferight: i32,
    pub key_fire: i32,
    pub key_use: i32,
    pub key_strafe: i32,
    pub key_speed: i32,

    // Preserved for 1:1 Vanilla Linux Doom `.doomrc` parity (ignored by Vudu audio/input).
    pub sndserver: String,
    pub mb_used: i32,
    pub mousedev: String,
    pub mousetype: String,

    pub use_mouse: i32,
    pub novert: i32,
    pub mouseb_fire: i32,
    pub mouseb_strafe: i32,
    pub mouseb_forward: i32,

    pub use_joystick: i32,
    pub joyb_fire: i32,
    pub joyb_strafe: i32,
    pub joyb_use: i32,
    pub joyb_speed: i32,

    pub screenblocks: i32,
    pub detaillevel: i32,

    pub snd_channels: i32,
    pub soundfont: String,

    pub usegamma: i32,

    pub chatmacro: [String; 10],

    // Vudu display extensions (emitted to default.cfg only when non-default).
    /// Window presentation mode; borderless fullscreen is the only fullscreen mode.
    /// Fullscreen always covers the current monitor's native bounds; Aspect
    /// Ratio/Resolution configure the remembered windowed target. Default Windowed.
    pub window_mode: WindowMode,
    /// Single Widescreen ON/OFF toggle (default ON). ON auto-detects the active
    /// display aspect and renders Hor+ when wider than 4:3; 5:4 and narrower
    /// targets preserve 4:3 framing with black bars. OFF always renders 4:3.
    /// Legacy `aspect_ratio` values migrate: 0 -> OFF, 1/2 -> ON.
    pub widescreen: bool,
    /// Selected windowed presentation-target width;
    /// `0` means Auto (largest fit for the detected display aspect).
    pub resolution_width: i32,
    /// Selected windowed presentation-target height; `0` means Auto.
    pub resolution_height: i32,
    /// Internal render-resolution scale preset (percent, default 100).
    pub resolution_scale: i32,
    /// Presentation filter for scaled internal frames (default NEAREST).
    pub pixel_scaling: PixelScaling,
    /// Requested presentation VSync. Effective default is auto-derived from the
    /// detected refresh rate unless `vsync_manual` records an explicit choice.
    pub vsync: bool,
    /// True when the user/config explicitly chose VSync; untouched configs keep
    /// the automatic 60/75 Hz default and omit the key from disk.
    pub vsync_manual: bool,
    /// Uncapped render interpolation / presentation cadence (default on).
    pub uncapped_fps: bool,
    /// Writable uncapped presentation FPS limit (clamped to 35..=720; default 120).
    pub fps_limit: i32,
    /// Measured presented-FPS HUD overlay (default off).
    pub show_fps: bool,
    /// Always run (default on). When on, holding `key_speed` walks instead of
    /// running; when off, holding `key_speed` runs like Vanilla Doom.
    pub always_run: bool,
    /// Experimental horizontal-preserving anisotropic flat filtering (default off).
    pub aniso_flats: bool,
    /// Sky projection mode; omitted from the config when default (`Cylindrical`).
    pub sky_projection: SkyProjection,
    /// Lighting ramp mode (default True-Color).
    pub lighting_mode: LightingMode,
    /// Apply `BRGHTMPS` brightmaps (default off; user toggle is always honored).
    pub brightmaps: bool,
    /// Stretch short skies to fill the 200-row sky window (default off).
    pub stretch_sky: bool,
    /// Runtime dynamic resolution controller (default off; never persisted while
    /// dynamic; the user toggle itself is persisted when enabled).
    pub dynamic_resolution: bool,

    // Boom v2.02 config defaults (`boom202/M_MISC.C:193-244`). Stored in the
    // same config file, parsed always, applied to gameplay only for cl9, and
    // omitted when default so vanilla configs stay byte-for-byte compatible.
    pub orig_doom_compatibility: bool,
    /// 1-based default skill (`1=TYTD .. 5=NM`), clamped/validated 1..=5.
    pub default_skill: i32,
    pub pitched_sounds: bool,
    /// Boom `translucency` config key (`default_translucency`).
    pub translucency: bool,
    /// Boom `tran_filter_pct` config key (0..=100), renderer-only.
    pub tran_filter_pct: i32,
    /// Boom `max_player_corpse` (default 32; negative = unlimited).
    pub max_player_corpse: i32,
    /// Boom `demo_insurance` config key (0..=2; runtime is ==1, recording is !=0).
    pub demo_insurance: i32,
    pub weapon_recoil: bool,
    pub player_bobbing: bool,
    pub monsters_remember: bool,
}

impl Default for DoomConfig {
    fn default() -> Self {
        Self {
            mouse_sensitivity: 5,
            sfx_volume: 8,
            music_volume: 8,
            show_messages: 1,

            key_right: KEY_RIGHTARROW,
            key_left: KEY_LEFTARROW,
            key_up: b'w' as i32,
            key_down: b's' as i32,
            key_strafeleft: b'a' as i32,
            key_straferight: b'd' as i32,
            key_fire: KEY_RCTRL,
            key_use: b' ' as i32,
            key_strafe: KEY_RALT,
            key_speed: KEY_RSHIFT,

            sndserver: "sndserver".to_string(),
            mb_used: 2,
            mousedev: "/dev/ttyS0".to_string(),
            mousetype: "microsoft".to_string(),

            use_mouse: 1,
            novert: 1,
            mouseb_fire: 0,
            mouseb_strafe: 1,
            mouseb_forward: 2,

            use_joystick: 0,
            joyb_fire: 0,
            joyb_strafe: 1,
            joyb_use: 3,
            joyb_speed: 2,

            screenblocks: 9,
            detaillevel: 0,

            snd_channels: 8,
            soundfont: String::new(),

            usegamma: 0,

            chatmacro: [
                "No".to_string(),
                "I'm ready to kick butt!".to_string(),
                "I'm OK.".to_string(),
                "I'm not looking too good!".to_string(),
                "Help!".to_string(),
                "You suck!".to_string(),
                "Next time, scumbag...".to_string(),
                "Come here!".to_string(),
                "I'll take care of it.".to_string(),
                "Yes".to_string(),
            ],

            window_mode: WindowMode::Windowed,
            widescreen: true,
            resolution_width: 0,
            resolution_height: 0,
            resolution_scale: 100,
            pixel_scaling: PixelScaling::Nearest,
            vsync: false,
            vsync_manual: false,
            uncapped_fps: true,
            fps_limit: crate::timing::FPS_LIMIT_DEFAULT,
            show_fps: false,
            always_run: true,
            aniso_flats: false,
            sky_projection: SkyProjection::Cylindrical,
            lighting_mode: LightingMode::TrueColor,
            brightmaps: false,
            stretch_sky: false,
            dynamic_resolution: false,

            orig_doom_compatibility: false,
            default_skill: 3,
            pitched_sounds: false,
            translucency: true,
            tran_filter_pct: 66,
            max_player_corpse: 32,
            demo_insurance: 2,
            weapon_recoil: true,
            player_bobbing: true,
            monsters_remember: true,
        }
    }
}

impl DoomConfig {
    /// Vudu config path policy:
    /// - Windows: `default.cfg` next to the executable.
    /// - Unix: `$HOME/.config/VuduDoom/default.cfg`.
    /// - Fallback: `default.cfg` in the current directory.
    pub fn default_path() -> PathBuf {
        #[cfg(windows)]
        {
            if let Some(dir) = vudu_platform::executable_dir() {
                return dir.join("default.cfg");
            }
            PathBuf::from("default.cfg")
        }
        #[cfg(all(unix, not(windows)))]
        {
            if let Ok(home) = std::env::var("HOME") {
                if !home.is_empty() {
                    return PathBuf::from(home)
                        .join(".config")
                        .join("VuduDoom")
                        .join("default.cfg");
                }
            }
            PathBuf::from("default.cfg")
        }
        #[cfg(not(any(windows, unix)))]
        {
            PathBuf::from("default.cfg")
        }
    }

    /// Vudu saves directory policy:
    /// - Windows: `saves/` next to the executable.
    /// - Unix: `$HOME/.config/VuduDoom/saves/`.
    /// - Fallback: `saves/` in the current directory.
    pub fn saves_dir() -> PathBuf {
        #[cfg(windows)]
        {
            if let Some(dir) = vudu_platform::executable_dir() {
                return dir.join("saves");
            }
            PathBuf::from("saves")
        }
        #[cfg(all(unix, not(windows)))]
        {
            if let Ok(home) = std::env::var("HOME") {
                if !home.is_empty() {
                    return PathBuf::from(home)
                        .join(".config")
                        .join("VuduDoom")
                        .join("saves");
                }
            }
            PathBuf::from("saves")
        }
        #[cfg(not(any(windows, unix)))]
        {
            PathBuf::from("saves")
        }
    }

    /// Fixed slot path `saves/doomsav{slot}.dsg`; returns `None` for slots outside `0..=5`.
    pub fn save_slot_path(slot: u8) -> Option<PathBuf> {
        if slot >= 6 {
            return None;
        }
        Some(Self::saves_dir().join(format!("doomsav{}.dsg", slot)))
    }

    /// Vanilla `M_LoadDefaults`: start from defaults, then override any keys present in `path`.
    pub fn load(path: &Path) -> Self {
        let mut cfg = Self::default();
        let Ok(contents) = fs::read_to_string(path) else {
            return cfg;
        };
        cfg.parse_str(&contents);
        cfg
    }

    pub fn parse_str(&mut self, contents: &str) {
        let mut saw_widescreen = false;
        for raw_line in contents.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let Some((key, rest)) = split_key_value(line) else {
                continue;
            };
            let val = rest.trim();
            if val.starts_with('"') && val.len() >= 2 && val.ends_with('"') {
                let s = val[1..val.len() - 1].to_string();
                self.apply_string(key, s);
            } else if let Some(n) = parse_vanilla_int(val) {
                // Widescreen is the authoritative key; `aspect_ratio` is parsed
                // only as a legacy migration fallback and never overrides it.
                if key == "widescreen" {
                    self.widescreen = n != 0;
                    saw_widescreen = true;
                } else if key == "aspect_ratio" {
                    if !saw_widescreen {
                        self.widescreen = n != 0;
                    }
                } else {
                    self.apply_int(key, n);
                }
            }
        }
    }

    fn apply_int(&mut self, key: &str, v: i32) {
        match key {
            "mouse_sensitivity" => self.mouse_sensitivity = v,
            "sfx_volume" => self.sfx_volume = v,
            "music_volume" => self.music_volume = v,
            "show_messages" => self.show_messages = v,
            "key_right" => self.key_right = v,
            "key_left" => self.key_left = v,
            "key_up" => self.key_up = v,
            "key_down" => self.key_down = v,
            "key_strafeleft" => self.key_strafeleft = v,
            "key_straferight" => self.key_straferight = v,
            "key_fire" => self.key_fire = v,
            "key_use" => self.key_use = v,
            "key_strafe" => self.key_strafe = v,
            "key_speed" => self.key_speed = v,
            "mb_used" => self.mb_used = v,
            "use_mouse" => self.use_mouse = v,
            "novert" => self.novert = v,
            "mouseb_fire" => self.mouseb_fire = v,
            "mouseb_strafe" => self.mouseb_strafe = v,
            "mouseb_forward" => self.mouseb_forward = v,
            "use_joystick" => self.use_joystick = v,
            "joyb_fire" => self.joyb_fire = v,
            "joyb_strafe" => self.joyb_strafe = v,
            "joyb_use" => self.joyb_use = v,
            "joyb_speed" => self.joyb_speed = v,
            "screenblocks" => self.screenblocks = v,
            "detaillevel" => self.detaillevel = v,
            "snd_channels" => self.snd_channels = v,
            "usegamma" => self.usegamma = v,
            "window_mode" => {
                self.window_mode = if v == 1 {
                    WindowMode::BorderlessFullscreen
                } else {
                    WindowMode::Windowed
                }
            }
            "resolution_width" => self.resolution_width = v.max(0),
            "resolution_height" => self.resolution_height = v.max(0),
            "resolution_scale" => self.resolution_scale = normalize_resolution_scale(v),
            "pixel_scaling" => self.pixel_scaling = PixelScaling::from_i32(v),
            "vsync" => {
                self.vsync = v != 0;
                self.vsync_manual = true;
            }
            "uncapped_fps" => self.uncapped_fps = v != 0,
            // Writable custom limit: valid supported range is 35..=720 fps.
            // Values outside it clamp deterministically; missing/non-numeric
            // keys keep the default so old configs stay compatible.
            "fps_limit" => self.fps_limit = crate::timing::clamp_fps_limit(v),
            "show_fps" => self.show_fps = v != 0,
            "always_run" => self.always_run = v != 0,
            "aniso_flats" => self.aniso_flats = v != 0,
            "sky_projection" => self.sky_projection = SkyProjection::from_i32(v),
            "lighting_mode" => self.lighting_mode = LightingMode::from_i32(v),
            "brightmaps" => self.brightmaps = v != 0,
            "stretch_sky" => self.stretch_sky = v != 0,
            "dynamic_resolution" => self.dynamic_resolution = v != 0,
            // Boom values use `M_LoadDefaults` range checks: an out-of-range
            // value is ignored and leaves the current/default value intact.
            "orig_doom_compatibility" => {
                if v == 0 || v == 1 {
                    self.orig_doom_compatibility = v != 0;
                }
            }
            "default_skill" => {
                if (1..=5).contains(&v) {
                    self.default_skill = v;
                }
            }
            "pitched_sounds" => {
                if v == 0 || v == 1 {
                    self.pitched_sounds = v != 0;
                }
            }
            "translucency" => {
                if v == 0 || v == 1 {
                    self.translucency = v != 0;
                }
            }
            "tran_filter_pct" => {
                if (0..=100).contains(&v) {
                    self.tran_filter_pct = v;
                }
            }
            "max_player_corpse" => self.max_player_corpse = v,
            "demo_insurance" => {
                if (0..=2).contains(&v) {
                    self.demo_insurance = v;
                }
            }
            "weapon_recoil" => {
                if v == 0 || v == 1 {
                    self.weapon_recoil = v != 0;
                }
            }
            "player_bobbing" => {
                if v == 0 || v == 1 {
                    self.player_bobbing = v != 0;
                }
            }
            "monsters_remember" => {
                if v == 0 || v == 1 {
                    self.monsters_remember = v != 0;
                }
            }
            _ => {}
        }
    }

    fn apply_string(&mut self, key: &str, s: String) {
        match key {
            "sndserver" => self.sndserver = s,
            "soundfont" => self.soundfont = s,
            "mousedev" => self.mousedev = s,
            "mousetype" => self.mousetype = s,
            "chatmacro0" => self.chatmacro[0] = s,
            "chatmacro1" => self.chatmacro[1] = s,
            "chatmacro2" => self.chatmacro[2] = s,
            "chatmacro3" => self.chatmacro[3] = s,
            "chatmacro4" => self.chatmacro[4] = s,
            "chatmacro5" => self.chatmacro[5] = s,
            "chatmacro6" => self.chatmacro[6] = s,
            "chatmacro7" => self.chatmacro[7] = s,
            "chatmacro8" => self.chatmacro[8] = s,
            "chatmacro9" => self.chatmacro[9] = s,
            _ => {}
        }
    }

    /// Format all 41 Vanilla `defaults[]` entries identically to `M_SaveDefaults`.
    pub fn to_vanilla_string(&self) -> String {
        let mut out = String::with_capacity(1024);
        macro_rules! wi {
            ($name:expr, $val:expr) => {
                out.push_str(&format!("{}\t\t{}\n", $name, $val));
            };
        }
        macro_rules! ws {
            ($name:expr, $val:expr) => {
                out.push_str(&format!("{}\t\t\"{}\"\n", $name, $val));
            };
        }

        wi!("mouse_sensitivity", self.mouse_sensitivity);
        wi!("sfx_volume", self.sfx_volume);
        wi!("music_volume", self.music_volume);
        wi!("show_messages", self.show_messages);

        wi!("key_right", self.key_right);
        wi!("key_left", self.key_left);
        wi!("key_up", self.key_up);
        wi!("key_down", self.key_down);
        wi!("key_strafeleft", self.key_strafeleft);
        wi!("key_straferight", self.key_straferight);
        wi!("key_fire", self.key_fire);
        wi!("key_use", self.key_use);
        wi!("key_strafe", self.key_strafe);
        wi!("key_speed", self.key_speed);

        ws!("sndserver", self.sndserver);
        wi!("mb_used", self.mb_used);
        ws!("mousedev", self.mousedev);
        ws!("mousetype", self.mousetype);

        wi!("use_mouse", self.use_mouse);
        wi!("novert", self.novert);
        wi!("mouseb_fire", self.mouseb_fire);
        wi!("mouseb_strafe", self.mouseb_strafe);
        wi!("mouseb_forward", self.mouseb_forward);

        wi!("use_joystick", self.use_joystick);
        wi!("joyb_fire", self.joyb_fire);
        wi!("joyb_strafe", self.joyb_strafe);
        wi!("joyb_use", self.joyb_use);
        wi!("joyb_speed", self.joyb_speed);

        wi!("screenblocks", self.screenblocks);
        wi!("detaillevel", self.detaillevel);

        wi!("snd_channels", self.snd_channels);
        if !self.soundfont.is_empty() {
            ws!("soundfont", self.soundfont);
        }

        wi!("usegamma", self.usegamma);

        for i in 0..10 {
            out.push_str(&format!("chatmacro{}\t\t\"{}\"\n", i, self.chatmacro[i]));
        }

        // Vudu display extensions: omit when default so an untouched config
        // remains byte-for-byte Vanilla-compatible (41 defaults + `novert`).
        if self.window_mode != WindowMode::Windowed {
            wi!("window_mode", 1);
        }
        // Widescreen defaults ON; emit only when disabled so untouched configs
        // remain Vanilla-compatible. Legacy `aspect_ratio` is never written.
        if !self.widescreen {
            wi!("widescreen", 0);
        }
        if self.resolution_width != 0 || self.resolution_height != 0 {
            wi!("resolution_width", self.resolution_width);
            wi!("resolution_height", self.resolution_height);
        }
        if self.resolution_scale != 100 {
            wi!("resolution_scale", normalize_resolution_scale(self.resolution_scale));
        }
        if self.pixel_scaling != PixelScaling::Nearest {
            wi!("pixel_scaling", self.pixel_scaling.as_i32());
        }
        // VSync is auto-derived on untouched configs; only an explicit manual
        // choice is persisted (even when it disables the auto default).
        if self.vsync_manual {
            wi!("vsync", i32::from(self.vsync));
        }
        // Presentation extensions omit default values (Uncapped On / 120)
        // so untouched configs remain Vanilla-compatible.
        if !self.uncapped_fps {
            wi!("uncapped_fps", 0);
        }
        if self.fps_limit != crate::timing::FPS_LIMIT_DEFAULT {
            wi!("fps_limit", crate::timing::clamp_fps_limit(self.fps_limit));
        }
        if self.show_fps {
            wi!("show_fps", 1);
        }
        // Gameplay extension omits the default (Always Run on) so untouched
        // configs remain Vanilla-compatible.
        if !self.always_run {
            wi!("always_run", 0);
        }
        // Renderer prototype extension: default off, omitted like the other
        // non-default presentation switches.
        if self.aniso_flats {
            wi!("aniso_flats", 1);
        }
        if self.sky_projection != SkyProjection::Cylindrical {
            wi!("sky_projection", self.sky_projection.as_i32());
        }
        // Lighting defaults to True-Color; omit only that default.
        if self.lighting_mode != LightingMode::TrueColor {
            wi!("lighting_mode", self.lighting_mode.as_i32());
        }
        if self.brightmaps {
            wi!("brightmaps", 1);
        }
        if self.stretch_sky {
            wi!("stretch_sky", 1);
        }
        if self.dynamic_resolution {
            wi!("dynamic_resolution", 1);
        }

        // Boom v2.02 gameplay/config defaults: omitted when default so an
        // untouched vanilla config remains 42 lines, emitted once changed.
        if self.orig_doom_compatibility {
            wi!("orig_doom_compatibility", 1);
        }
        if self.default_skill != 3 {
            wi!("default_skill", self.default_skill);
        }
        if self.pitched_sounds {
            wi!("pitched_sounds", 1);
        }
        if !self.translucency {
            wi!("translucency", 0);
        }
        if self.tran_filter_pct != 66 {
            wi!("tran_filter_pct", self.tran_filter_pct);
        }
        if self.max_player_corpse != 32 {
            wi!("max_player_corpse", self.max_player_corpse);
        }
        if self.demo_insurance != 2 {
            wi!("demo_insurance", self.demo_insurance);
        }
        if !self.weapon_recoil {
            wi!("weapon_recoil", 0);
        }
        if !self.player_bobbing {
            wi!("player_bobbing", 0);
        }
        if !self.monsters_remember {
            wi!("monsters_remember", 0);
        }

        out
    }

    /// Vanilla `M_SaveDefaults`: write config file (silently ignored on I/O error if caller chooses).
    pub fn save(&self, path: &Path) -> io::Result<()> {
        fs::write(path, self.to_vanilla_string())
    }
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let idx = line.find(|c: char| c.is_ascii_whitespace())?;
    let key = &line[..idx];
    let rest = line[idx..].trim_start();
    if key.is_empty() || rest.is_empty() {
        return None;
    }
    Some((key, rest))
}

fn parse_vanilla_int(s: &str) -> Option<i32> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<i32>().ok()
    }
}

/// Human-readable name for a Vanilla Doom key code (for Setup UI display).
pub fn doom_key_name(code: i32) -> String {
    match code {
        KEY_RIGHTARROW => "RIGHT".to_string(),
        KEY_LEFTARROW => "LEFT".to_string(),
        KEY_UPARROW => "UP".to_string(),
        KEY_DOWNARROW => "DOWN".to_string(),
        KEY_RCTRL => "CTRL".to_string(),
        KEY_RALT => "ALT".to_string(),
        KEY_RSHIFT => "SHIFT".to_string(),
        KEY_ESCAPE => "ESC".to_string(),
        KEY_ENTER => "ENTER".to_string(),
        KEY_TAB => "TAB".to_string(),
        KEY_BACKSPACE => "BKSP".to_string(),
        KEY_PAUSE => "PAUSE".to_string(),
        32 => "SPACE".to_string(),
        KEY_F1 => "F1".to_string(),
        KEY_F2 => "F2".to_string(),
        KEY_F3 => "F3".to_string(),
        KEY_F4 => "F4".to_string(),
        KEY_F5 => "F5".to_string(),
        KEY_F6 => "F6".to_string(),
        KEY_F7 => "F7".to_string(),
        KEY_F8 => "F8".to_string(),
        KEY_F9 => "F9".to_string(),
        KEY_F10 => "F10".to_string(),
        KEY_F11 => "F11".to_string(),
        KEY_F12 => "F12".to_string(),
        33..=126 => format!("{}", (code as u8 as char).to_ascii_uppercase()),
        _ => format!("0x{:02X}", code),
    }
}

/// Display name for a stored mouse-button code as used by Vudu's runtime
/// mapping (`0` = Left, `1` = Right, `2` = Middle). `-1` means unbound.
/// The +1-style physical labels match SETTINGS_PLAN1: Fire 0 -> MOUSE1,
/// Strafe 1 -> MOUSE3 (right click), Forward 2 -> MOUSE2 (middle click).
pub fn mouse_button_name(code: i32) -> String {
    match code {
        -1 => "OFF".to_string(),
        0 => "MOUSE1".to_string(),
        1 => "MOUSE3".to_string(),
        2 => "MOUSE2".to_string(),
        other => format!("MOUSE{}", other + 1),
    }
}

/// Display name for a stored joystick-button code. Vanilla's joystick button
/// array is indexed from 0 like the mouse array, so the menu shows the +1
/// physical button number (`JOY1` for stored 0; `-1` = OFF). Flagged for
/// confirmation because no joystick hardware is available to test.
pub fn joystick_button_name(code: i32) -> String {
    if code < 0 {
        "OFF".to_string()
    } else {
        format!("JOY{}", code + 1)
    }
}

/// Returns `true` for hardcoded Vanilla Doom keys that cannot be bound in Setup:
/// `Escape` (menu), `'1'..'8'` (weapon switching), `F1..F12` (system/menu),
/// `Pause`, `Tab` (automap), and `Minus`/`Equals` (screen size).
pub fn is_reserved_key(key: Key) -> bool {
    matches!(
        key,
        Key::Escape
            | Key::Tab
            | Key::Pause
            | Key::Minus
            | Key::Equals
            | Key::F1
            | Key::F2
            | Key::F3
            | Key::F4
            | Key::F5
            | Key::F6
            | Key::F7
            | Key::F8
            | Key::F9
            | Key::F10
            | Key::F11
            | Key::F12
            | Key::Char('1'..='8')
    )
}

/// Convert a `vudu_platform::Key` into a Vanilla Doom key code for key-binding capture.
pub fn platform_key_to_doom_code(key: Key) -> Option<i32> {
    match key {
        Key::Right => Some(KEY_RIGHTARROW),
        Key::Left => Some(KEY_LEFTARROW),
        Key::Up => Some(KEY_UPARROW),
        Key::Down => Some(KEY_DOWNARROW),
        Key::Space => Some(b' ' as i32),
        Key::Enter => Some(KEY_ENTER),
        Key::Tab => Some(KEY_TAB),
        Key::Backspace | Key::Delete => Some(KEY_BACKSPACE),
        Key::Pause => Some(KEY_PAUSE),
        Key::Minus => Some(KEY_MINUS),
        Key::Equals => Some(KEY_EQUALS),
        Key::Shift => Some(KEY_RSHIFT),
        Key::Ctrl => Some(KEY_RCTRL),
        Key::Alt => Some(KEY_RALT),
        Key::F1 => Some(KEY_F1),
        Key::F2 => Some(KEY_F2),
        Key::F3 => Some(KEY_F3),
        Key::F4 => Some(KEY_F4),
        Key::F5 => Some(KEY_F5),
        Key::F6 => Some(KEY_F6),
        Key::F7 => Some(KEY_F7),
        Key::F8 => Some(KEY_F8),
        Key::F9 => Some(KEY_F9),
        Key::F10 => Some(KEY_F10),
        Key::F11 => Some(KEY_F11),
        Key::F12 => Some(KEY_F12),
        Key::Char(c) if c.is_ascii_graphic() => Some(c.to_ascii_lowercase() as i32),
        Key::Char(_) | Key::Escape => None,
    }
}

/// Convert a saved Vanilla Doom key code back to a `vudu_platform::Key` for live polling.
pub fn doom_code_to_platform_key(code: i32) -> Option<Key> {
    match code {
        KEY_RIGHTARROW => Some(Key::Right),
        KEY_LEFTARROW => Some(Key::Left),
        KEY_UPARROW => Some(Key::Up),
        KEY_DOWNARROW => Some(Key::Down),
        KEY_ESCAPE => Some(Key::Escape),
        KEY_ENTER => Some(Key::Enter),
        KEY_TAB => Some(Key::Tab),
        KEY_BACKSPACE => Some(Key::Backspace),
        KEY_PAUSE => Some(Key::Pause),
        KEY_MINUS => Some(Key::Minus),
        KEY_EQUALS => Some(Key::Equals),
        KEY_RSHIFT => Some(Key::Shift),
        KEY_RCTRL => Some(Key::Ctrl),
        KEY_RALT => Some(Key::Alt),
        KEY_F1 => Some(Key::F1),
        KEY_F2 => Some(Key::F2),
        KEY_F3 => Some(Key::F3),
        KEY_F4 => Some(Key::F4),
        KEY_F5 => Some(Key::F5),
        KEY_F6 => Some(Key::F6),
        KEY_F7 => Some(Key::F7),
        KEY_F8 => Some(Key::F8),
        KEY_F9 => Some(Key::F9),
        KEY_F10 => Some(Key::F10),
        KEY_F11 => Some(Key::F11),
        KEY_F12 => Some(Key::F12),
        32 => Some(Key::Space),
        33..=126 => Some(Key::Char((code as u8 as char).to_ascii_lowercase())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_all_41_vanilla_keys() {
        let mut cfg = DoomConfig::default();
        cfg.sfx_volume = 12;
        cfg.screenblocks = 11;
        cfg.detaillevel = 1;
        cfg.show_messages = 0;
        cfg.snd_channels = 8;
        cfg.key_up = b'w' as i32;
        cfg.chatmacro[1] = "Custom macro!".to_string();

        let text = cfg.to_vanilla_string();
        // 41 Vanilla defaults entries plus the persisted `novert` extension.
        assert_eq!(text.lines().count(), 42);

        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, cfg);
    }

    #[test]
    fn parses_hex_and_quoted_strings() {
        let mut cfg = DoomConfig::default();
        cfg.parse_str("key_fire\t\t0x9d\nchatmacro0\t\t\"Hello world\"\n");
        assert_eq!(cfg.key_fire, 0x9d);
        assert_eq!(cfg.chatmacro[0], "Hello world");
    }

    #[test]
    fn settings_revamp_defaults() {
        let cfg = DoomConfig::default();
        // Sound channels default is 8 (was 3).
        assert_eq!(cfg.snd_channels, 8);
        // Keyboard movement defaults: W/S/A/D, other bindings preserved.
        assert_eq!(cfg.key_up, b'w' as i32);
        assert_eq!(cfg.key_down, b's' as i32);
        assert_eq!(cfg.key_strafeleft, b'a' as i32);
        assert_eq!(cfg.key_straferight, b'd' as i32);
        assert_eq!(cfg.key_left, KEY_LEFTARROW);
        assert_eq!(cfg.key_right, KEY_RIGHTARROW);
        assert_eq!(cfg.key_fire, KEY_RCTRL);
        assert_eq!(cfg.key_use, b' ' as i32);
        assert_eq!(cfg.key_strafe, KEY_RALT);
        assert_eq!(cfg.key_speed, KEY_RSHIFT);
        // Mouse defaults.
        assert_eq!(cfg.use_mouse, 1);
        assert_eq!(cfg.mouse_sensitivity, 5);
        assert_eq!(cfg.mouseb_fire, 0);
        assert_eq!(cfg.mouseb_strafe, 1);
        assert_eq!(cfg.mouseb_forward, 2);
        assert_eq!(cfg.novert, 1); // vertical mouse movement off by default
        // Joystick defaults.
        assert_eq!(cfg.use_joystick, 0);
        assert_eq!(cfg.joyb_fire, 0);
        assert_eq!(cfg.joyb_strafe, 1);
        assert_eq!(cfg.joyb_speed, 2);
        assert_eq!(cfg.joyb_use, 3);
        // Display defaults.
        assert_eq!(cfg.window_mode, WindowMode::Windowed);
        assert!(cfg.widescreen);
        assert_eq!(cfg.resolution_width, 0);
        assert_eq!(cfg.resolution_height, 0);
        assert_eq!(cfg.resolution_scale, 100);
        assert_eq!(cfg.pixel_scaling, PixelScaling::Nearest);
        assert!(!cfg.vsync);
        assert!(!cfg.vsync_manual);
        assert_eq!(cfg.usegamma, 0);
        assert_eq!(cfg.show_messages, 1);
        assert!(!cfg.show_fps);
        assert!(!cfg.aniso_flats);
        assert_eq!(cfg.sky_projection, SkyProjection::Cylindrical);
        assert_eq!(cfg.lighting_mode, LightingMode::TrueColor);
        assert!(!cfg.brightmaps);
        assert!(!cfg.stretch_sky);
        assert!(!cfg.dynamic_resolution);
        assert!(cfg.always_run);
    }

    #[test]
    fn display_extensions_are_optional_and_roundtrip() {
        let mut cfg = DoomConfig::default();
        assert_eq!(cfg.to_vanilla_string().lines().count(), 42);

        cfg.widescreen = false;
        cfg.resolution_width = 1280;
        cfg.resolution_height = 720;
        let text = cfg.to_vanilla_string();
        assert_eq!(text.lines().count(), 45);
        assert!(text.contains("widescreen\t\t0\n"));
        assert!(!text.contains("aspect_ratio"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, cfg);

        let mut default_widescreen = DoomConfig::default();
        assert_eq!(default_widescreen.to_vanilla_string().lines().count(), 42);
        // Legacy migration: aspect_ratio 0 -> OFF, 1/2 -> ON; an explicit
        // widescreen key always wins regardless of ordering.
        default_widescreen.parse_str("aspect_ratio\t\t0\n");
        assert!(!default_widescreen.widescreen);
        let mut migrated = DoomConfig::default();
        migrated.parse_str("aspect_ratio\t\t1\n");
        assert!(migrated.widescreen);
        let mut migrated_native = DoomConfig::default();
        migrated_native.parse_str("aspect_ratio\t\t2\n");
        assert!(migrated_native.widescreen);
        let mut authoritative = DoomConfig::default();
        authoritative.parse_str("widescreen\t\t0\naspect_ratio\t\t2\n");
        assert!(!authoritative.widescreen);
        let mut authoritative_on = DoomConfig::default();
        authoritative_on.parse_str("widescreen\t\t1\naspect_ratio\t\t0\n");
        assert!(authoritative_on.widescreen);
    }

    #[test]
    fn resolution_scaling_pixel_filter_and_vsync_roundtrip() {
        for preset in RESOLUTION_SCALE_PRESETS {
            assert_eq!(normalize_resolution_scale(preset), preset);
        }
        assert_eq!(normalize_resolution_scale(0), 25);
        assert_eq!(normalize_resolution_scale(33), 33);
        assert_eq!(normalize_resolution_scale(34), 33);
        assert_eq!(normalize_resolution_scale(99), 100);
        assert_eq!(normalize_resolution_scale(999), 100);

        let mut cfg = DoomConfig::default();
        cfg.resolution_scale = 50;
        cfg.pixel_scaling = PixelScaling::Smooth;
        cfg.vsync = true;
        cfg.vsync_manual = true;
        let text = cfg.to_vanilla_string();
        assert!(text.contains("resolution_scale\t\t50\n"));
        assert!(text.contains("pixel_scaling\t\t1\n"));
        assert!(text.contains("vsync\t\t1\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, cfg);

        // Untouched configs auto-select VSync by refresh rate and omit the
        // key; a saved `vsync` key marks an explicit manual override.
        let mut auto = DoomConfig::default();
        auto.parse_str("vsync\t\t0\n");
        assert!(auto.vsync_manual);
        assert!(!auto.vsync);
        assert_eq!(default_vsync_for_refresh(Some(60)), true);
        assert_eq!(default_vsync_for_refresh(Some(75)), true);
        assert_eq!(default_vsync_for_refresh(Some(144)), false);
        assert_eq!(default_vsync_for_refresh(None), false);

        let mut invalid = DoomConfig::default();
        invalid.parse_str("resolution_scale\t\t73\npixel_scaling\t\t99\n");
        assert_eq!(invalid.resolution_scale, 75);
        assert_eq!(invalid.pixel_scaling, PixelScaling::Nearest);
    }

    #[test]
    fn lighting_and_renderer_feature_defaults_roundtrip() {
        let default_text = DoomConfig::default().to_vanilla_string();
        assert_eq!(default_text.lines().count(), 42);
        for key in [
            "lighting_mode",
            "brightmaps",
            "stretch_sky",
            "dynamic_resolution",
        ] {
            assert!(!default_text.contains(key), "default config emitted {key}");
        }

        let mut cfg = DoomConfig::default();
        cfg.lighting_mode = LightingMode::Vanilla;
        cfg.brightmaps = true;
        cfg.stretch_sky = true;
        cfg.dynamic_resolution = true;
        let text = cfg.to_vanilla_string();
        assert_eq!(text.lines().count(), 46);
        assert!(text.contains("lighting_mode\t\t0\n"));
        assert!(text.contains("brightmaps\t\t1\n"));
        assert!(text.contains("stretch_sky\t\t1\n"));
        assert!(text.contains("dynamic_resolution\t\t1\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, cfg);

        for (value, mode) in [
            (0, LightingMode::Vanilla),
            (1, LightingMode::Smooth),
            (2, LightingMode::Interpolated),
            (3, LightingMode::TrueColor),
        ] {
            assert_eq!(LightingMode::from_i32(value), mode);
            assert_eq!(mode.as_i32(), value);
        }
        assert_eq!(LightingMode::from_i32(99), LightingMode::TrueColor);
    }

    #[test]
    fn uncapped_fps_and_limit_defaults_clamp_and_roundtrip() {
        let cfg = DoomConfig::default();
        assert!(cfg.uncapped_fps);
        assert_eq!(cfg.fps_limit, 120);
        let default_text = cfg.to_vanilla_string();
        assert_eq!(default_text.lines().count(), 42);
        assert!(!default_text.contains("uncapped_fps"));
        assert!(!default_text.contains("fps_limit"));

        let mut disabled = DoomConfig::default();
        disabled.uncapped_fps = false;
        let text = disabled.to_vanilla_string();
        assert_eq!(text.lines().count(), 43);
        assert!(text.contains("uncapped_fps\t\t0\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, disabled);

        let mut custom = DoomConfig::default();
        custom.fps_limit = 144;
        let text = custom.to_vanilla_string();
        assert_eq!(text.lines().count(), 43);
        assert!(text.contains("fps_limit\t\t144\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, custom);

        // Missing or non-numeric keys keep the new defaults.
        let mut missing = DoomConfig::default();
        missing.parse_str("fps_limit\t\tabc\nuncapped_fps\t\tabc\n");
        assert!(missing.uncapped_fps);
        assert_eq!(missing.fps_limit, 120);

        // Out-of-range manual values clamp deterministically into 35..=720.
        let mut low = DoomConfig::default();
        low.parse_str("fps_limit\t\t0\nuncapped_fps\t\t0\n");
        assert_eq!(low.fps_limit, crate::timing::FPS_LIMIT_MIN);
        assert!(!low.uncapped_fps);
        let mut high = DoomConfig::default();
        high.parse_str("fps_limit\t\t9999\n");
        assert_eq!(high.fps_limit, crate::timing::FPS_LIMIT_MAX);
        let mut custom = DoomConfig::default();
        custom.fps_limit = 99_999;
        let text = custom.to_vanilla_string();
        assert!(text.contains("fps_limit\t\t720\n"));
    }

    #[test]
    fn show_fps_default_off_omitted_and_roundtrips() {
        let cfg = DoomConfig::default();
        assert!(!cfg.show_fps);
        let default_text = cfg.to_vanilla_string();
        assert_eq!(default_text.lines().count(), 42);
        assert!(!default_text.contains("show_fps"));

        let mut enabled = DoomConfig::default();
        enabled.show_fps = true;
        let text = enabled.to_vanilla_string();
        assert_eq!(text.lines().count(), 43);
        assert!(text.contains("show_fps\t\t1\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, enabled);

        let mut zero = DoomConfig::default();
        zero.show_fps = true;
        zero.parse_str("show_fps\t\t0\n");
        assert!(!zero.show_fps);
        let mut one = DoomConfig::default();
        one.parse_str("show_fps\t\t1\n");
        assert!(one.show_fps);

        // Missing or non-numeric keys keep the default off.
        let mut nonnumeric = DoomConfig::default();
        nonnumeric.parse_str("show_fps\t\tabc\n");
        assert!(!nonnumeric.show_fps);
        let mut missing = DoomConfig::default();
        missing.parse_str("mouse_sensitivity\t\t5\n");
        assert!(!missing.show_fps);
    }

    #[test]
    fn aniso_flats_default_off_omitted_and_roundtrips() {
        let cfg = DoomConfig::default();
        assert!(!cfg.aniso_flats);
        let default_text = cfg.to_vanilla_string();
        assert_eq!(default_text.lines().count(), 42);
        assert!(!default_text.contains("aniso_flats"));

        let mut enabled = DoomConfig::default();
        enabled.aniso_flats = true;
        let text = enabled.to_vanilla_string();
        assert_eq!(text.lines().count(), 43);
        assert!(text.contains("aniso_flats\t\t1\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, enabled);

        let mut zero = DoomConfig::default();
        zero.aniso_flats = true;
        zero.parse_str("aniso_flats\t\t0\n");
        assert!(!zero.aniso_flats);
        let mut missing = DoomConfig::default();
        missing.parse_str("mouse_sensitivity\t\t5\n");
        assert!(!missing.aniso_flats);
    }

    #[test]
    fn sky_projection_defaults_cylindrical_and_roundtrips() {
        let cfg = DoomConfig::default();
        assert_eq!(cfg.sky_projection, SkyProjection::Cylindrical);
        assert_eq!(cfg.sky_projection.as_i32(), 1);
        let default_text = cfg.to_vanilla_string();
        assert_eq!(default_text.lines().count(), 42);
        assert!(!default_text.contains("sky_projection"));

        for (mode, value, text_value) in [
            (SkyProjection::Linear, 2, "sky_projection\t\t2\n"),
            (SkyProjection::Vanilla, 3, "sky_projection\t\t3\n"),
        ] {
            assert_eq!(mode.as_i32(), value);
            let mut changed = DoomConfig::default();
            changed.sky_projection = mode;
            let text = changed.to_vanilla_string();
            assert_eq!(text.lines().count(), 43);
            assert!(text.contains(text_value));
            let mut loaded = DoomConfig::default();
            loaded.parse_str(&text);
            assert_eq!(loaded.sky_projection, mode);
            assert_eq!(SkyProjection::from_i32(value), mode);
        }

        let mut missing = DoomConfig::default();
        missing.parse_str("mouse_sensitivity\t\t5\n");
        assert_eq!(missing.sky_projection, SkyProjection::Cylindrical);
        let mut invalid = DoomConfig::default();
        invalid.sky_projection = SkyProjection::Vanilla;
        invalid.parse_str("sky_projection\t\t99\n");
        assert_eq!(invalid.sky_projection, SkyProjection::Cylindrical);
    }

    #[test]
    fn always_run_defaults_on_and_roundtrips_when_disabled() {
        let cfg = DoomConfig::default();
        assert!(cfg.always_run);
        let default_text = cfg.to_vanilla_string();
        assert_eq!(default_text.lines().count(), 42);
        assert!(!default_text.contains("always_run"));

        let mut disabled = DoomConfig::default();
        disabled.always_run = false;
        let text = disabled.to_vanilla_string();
        assert_eq!(text.lines().count(), 43);
        assert!(text.contains("always_run\t\t0\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert!(!loaded.always_run);

        let mut zero = DoomConfig::default();
        zero.parse_str("always_run\t\t0\n");
        assert!(!zero.always_run);
        let mut one = DoomConfig::default();
        one.always_run = false;
        one.parse_str("always_run\t\t1\n");
        assert!(one.always_run);

        // Missing or non-numeric keys keep the default on.
        let mut nonnumeric = DoomConfig::default();
        nonnumeric.parse_str("always_run\t\tabc\n");
        assert!(nonnumeric.always_run);
        let mut missing = DoomConfig::default();
        missing.parse_str("mouse_sensitivity\t\t5\n");
        assert!(missing.always_run);
    }

    #[test]
    fn window_mode_is_optional_and_roundtrips() {
        let mut cfg = DoomConfig::default();
        assert_eq!(cfg.window_mode, WindowMode::Windowed);
        let default_text = cfg.to_vanilla_string();
        assert_eq!(default_text.lines().count(), 42);
        assert!(!default_text.contains("window_mode"));

        cfg.window_mode = WindowMode::BorderlessFullscreen;
        let text = cfg.to_vanilla_string();
        assert_eq!(text.lines().count(), 43);
        assert!(text.contains("window_mode\t\t1\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, cfg);

        let mut zero = DoomConfig::default();
        zero.window_mode = WindowMode::BorderlessFullscreen;
        zero.parse_str("window_mode\t\t0\n");
        assert_eq!(zero.window_mode, WindowMode::Windowed);
        let mut unknown = DoomConfig::default();
        unknown.window_mode = WindowMode::BorderlessFullscreen;
        unknown.parse_str("window_mode\t\t99\n");
        assert_eq!(unknown.window_mode, WindowMode::Windowed);
    }

    #[test]
    fn mouse_and_joystick_button_names_match_display_mapping() {
        assert_eq!(mouse_button_name(-1), "OFF");
        assert_eq!(mouse_button_name(0), "MOUSE1"); // left
        assert_eq!(mouse_button_name(1), "MOUSE3"); // right
        assert_eq!(mouse_button_name(2), "MOUSE2"); // middle
        assert_eq!(joystick_button_name(-1), "OFF");
        assert_eq!(joystick_button_name(0), "JOY1");
        assert_eq!(joystick_button_name(15), "JOY16");
    }

    #[test]
    fn boom_config_defaults_parse_and_roundtrip() {
        let cfg = DoomConfig::default();
        assert!(!cfg.orig_doom_compatibility);
        assert_eq!(cfg.default_skill, 3);
        assert!(!cfg.pitched_sounds);
        assert!(cfg.translucency);
        assert_eq!(cfg.tran_filter_pct, 66);
        assert_eq!(cfg.max_player_corpse, 32);
        assert_eq!(cfg.demo_insurance, 2);
        assert!(cfg.weapon_recoil);
        assert!(cfg.player_bobbing);
        assert!(cfg.monsters_remember);

        // Defaults keep the untouched vanilla 42-line config intact.
        let default_text = cfg.to_vanilla_string();
        assert_eq!(default_text.lines().count(), 42);
        for key in [
            "orig_doom_compatibility",
            "default_skill",
            "pitched_sounds",
            "translucency",
            "tran_filter_pct",
            "max_player_corpse",
            "demo_insurance",
            "weapon_recoil",
            "player_bobbing",
            "monsters_remember",
        ] {
            assert!(!default_text.contains(key), "default config emitted {key}");
        }

        let mut custom = DoomConfig::default();
        custom.orig_doom_compatibility = true;
        custom.default_skill = 4;
        custom.pitched_sounds = true;
        custom.translucency = false;
        custom.tran_filter_pct = 50;
        custom.max_player_corpse = 0;
        custom.demo_insurance = 1;
        custom.weapon_recoil = false;
        custom.player_bobbing = false;
        custom.monsters_remember = false;
        let text = custom.to_vanilla_string();
        // Ten changed Boom keys over the 42 vanilla entries.
        assert_eq!(text.lines().count(), 52);
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, custom);

        // `M_LoadDefaults` range checks: out-of-range values are ignored.
        let mut ranged = DoomConfig::default();
        ranged.parse_str(
            "orig_doom_compatibility\t\t2\n\
             default_skill\t\t6\n\
             pitched_sounds\t\t-1\n\
             translucency\t\t2\n\
             tran_filter_pct\t\t101\n\
             demo_insurance\t\t3\n\
             weapon_recoil\t\t2\n\
             player_bobbing\t\t2\n\
             monsters_remember\t\t2\n",
        );
        assert_eq!(ranged, DoomConfig::default());
        // `max_player_corpse` uses UL/UL (unbounded); negatives are valid.
        ranged.parse_str("max_player_corpse\t\t-1\n");
        assert_eq!(ranged.max_player_corpse, -1);
    }
}
