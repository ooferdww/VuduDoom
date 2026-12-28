//! Vanilla Doom menu system (`doom_og/m_menu.c`).
//!
//! Pure UI/presentation layer: never mutates simulation state or `P_Random()`.

use std::collections::HashMap;

use doom_sim::intermission::GameMode;
use doom_sim::savegame::SAVESTRINGSIZE;
use doom_wad::stack::WadStack;
use vudu_platform::{Key, WindowMode};

use crate::config::{
    doom_key_name, is_reserved_key, joystick_button_name, mouse_button_name,
    normalize_resolution_scale, platform_key_to_doom_code, DoomConfig, LightingMode,
    PixelScaling, SkyProjection, RESOLUTION_SCALE_PRESETS,
};
use crate::render::{
    resolution_choices, resolution_matches_aspect, resolve_window_size, Framebuffer, VIRTUAL_WIDTH,
};
use crate::save_io::{SlotSummary, SAVE_SLOT_COUNT};

const SKULL_X_OFF: i32 = -32;
const LINE_HEIGHT: i32 = 16;
/// Row spacing, header/row origin, label/control gap, and right margin for
/// the text-based Options submenus. Long lists scroll inside a fixed window of
/// `OPTION_VISIBLE_ROWS` rows so every page keeps comfortable vertical
/// breathing room and never crowds the bottom of the 320x200 canvas.
const OPTION_ROW_HEIGHT: i32 = 13;
const OPTION_HEADER_Y: i32 = 12;
const OPTION_ROWS_START_Y: i32 = 32;
const OPTION_VISIBLE_ROWS: usize = 11;
const OPTION_CONTROL_GAP: i32 = 8;
const OPTION_RIGHT_MARGIN: i32 = 10;
const MAX_SLIDER_CELLS: i32 = 16;

const HU_FONTSTART: u8 = b'!'; // 33
const HU_FONTEND: u8 = b'_';   // 95
const HU_FONTSIZE: usize = (HU_FONTEND - HU_FONTSTART + 1) as usize; // 63

const SAVENET_MSG: &str = "you can't save in a network game!\n\npress a key.";
const LOADNET_MSG: &str = "you can't do load while in a net game!\n\npress a key.";
const QLOADNET_MSG: &str = "you can't quickload during a netgame!\n\npress a key.";
#[cfg(test)]
const EMPTY_SLOT: &str = "empty slot";
const CORRUPT_SLOT: &str = "corrupt slot";
const SAVE_DESCRIPTION_MAX_WIDTH: i32 = 24 * 8; // `M_DrawSaveLoadBorder` width

/// Vanilla Doom & Doom II quit message count (`QUITMSG`, `QUITMSG1`..`QUITMSG14`).
const QUIT_MESSAGE_COUNT: usize = 15;

/// High-level commands returned by the menu to the main application loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuCommand {
    NewGame { skill: u8, episode: u8, map: u8 },
    LoadGame { slot: u8 },
    SaveGame { slot: u8, description: String },
    QuickSave { slot: u8, description: String },
    QuickLoad { slot: u8 },
    EndGame,
    Quit,
    /// A settings value was changed by the menu; the app syncs DoomConfig
    /// and applies runtime effects (audio, gamma, input, resolution/window).
    SettingsChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuPage {
    Main,
    Episode,
    NewGame,
    Options,
    Display,
    Rendering,
    Gameplay,
    Sound,
    Keyboard,
    Mouse,
    Joystick,
    Load,
    Save,
    ReadThis1,
    ReadThis2,
}

/// Logical settings controlled by the new Options submenus. `EndGame` and the
/// `Open*` entries are actions shared through the same dispatch table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptionField {
    OpenDisplay,
    OpenRendering,
    OpenGameplay,
    OpenSound,
    OpenKeyboard,
    OpenMouse,
    OpenJoystick,
    EndGame,
    WindowMode,
    Widescreen,
    Resolution,
    ResolutionScale,
    PixelScaling,
    Vsync,
    DynamicResolution,
    ScreenSize,
    Gamma,
    Messages,
    UncappedFps,
    FpsLimit,
    ShowFps,
    AnisoFlats,
    SkyProjection,
    LightingMode,
    Brightmaps,
    StretchSky,
    AlwaysRun,
    SfxVolume,
    MusicVolume,
    SoundChannels,
    KeyUp,
    KeyDown,
    KeyLeft,
    KeyRight,
    KeyStrafeLeft,
    KeyStrafeRight,
    KeyFire,
    KeyUse,
    KeyStrafe,
    KeySpeed,
    UseMouse,
    MouseSensitivity,
    MouseFire,
    MouseStrafe,
    MouseForward,
    VerticalMouse,
    UseJoystick,
    JoyFire,
    JoyStrafe,
    JoySpeed,
    JoyUse,
}

#[derive(Debug, Clone, Copy)]
struct OptionEntry {
    field: OptionField,
    label: &'static str,
    alpha_key: char,
}

const OPTIONS_ENTRIES: &[OptionEntry] = &[
    OptionEntry { field: OptionField::OpenDisplay, label: "Display", alpha_key: 'd' },
    OptionEntry { field: OptionField::OpenGameplay, label: "Gameplay", alpha_key: 'g' },
    OptionEntry { field: OptionField::OpenSound, label: "Sound", alpha_key: 's' },
    OptionEntry { field: OptionField::OpenKeyboard, label: "Keyboard", alpha_key: 'k' },
    OptionEntry { field: OptionField::OpenMouse, label: "Mouse", alpha_key: 'm' },
    OptionEntry { field: OptionField::OpenJoystick, label: "Joystick", alpha_key: 'j' },
    OptionEntry { field: OptionField::EndGame, label: "End Game", alpha_key: 'e' },
];

const DISPLAY_ENTRIES: &[OptionEntry] = &[
    OptionEntry { field: OptionField::WindowMode, label: "Window Mode", alpha_key: 'w' },
    OptionEntry { field: OptionField::Widescreen, label: "Widescreen", alpha_key: 'i' },
    OptionEntry { field: OptionField::Resolution, label: "Resolution", alpha_key: 'r' },
    OptionEntry { field: OptionField::ResolutionScale, label: "Resolution Scale", alpha_key: 'e' },
    OptionEntry { field: OptionField::PixelScaling, label: "Pixel Scaling", alpha_key: 'x' },
    OptionEntry { field: OptionField::Vsync, label: "VSync", alpha_key: 'v' },
    OptionEntry { field: OptionField::DynamicResolution, label: "Dynamic Resolution", alpha_key: 'y' },
    OptionEntry { field: OptionField::UncappedFps, label: "Uncapped FPS", alpha_key: 'u' },
    OptionEntry { field: OptionField::FpsLimit, label: "FPS Limit", alpha_key: 'f' },
    OptionEntry { field: OptionField::ShowFps, label: "Show FPS", alpha_key: 'p' },
    OptionEntry { field: OptionField::ScreenSize, label: "Screen Size", alpha_key: 's' },
    OptionEntry { field: OptionField::Gamma, label: "Gamma Correction", alpha_key: 'g' },
    OptionEntry { field: OptionField::Messages, label: "Messages", alpha_key: 'm' },
    OptionEntry { field: OptionField::OpenRendering, label: "Rendering...", alpha_key: 'n' },
];

const RENDERING_ENTRIES: &[OptionEntry] = &[
    OptionEntry { field: OptionField::LightingMode, label: "Lighting Mode", alpha_key: 'l' },
    OptionEntry { field: OptionField::Brightmaps, label: "Brightmaps", alpha_key: 'b' },
    OptionEntry { field: OptionField::StretchSky, label: "Stretch Short Skies", alpha_key: 't' },
    OptionEntry { field: OptionField::AnisoFlats, label: "Anisotropic Flats", alpha_key: 'a' },
    OptionEntry { field: OptionField::SkyProjection, label: "Sky Projection", alpha_key: 'k' },
];

const GAMEPLAY_ENTRIES: &[OptionEntry] = &[
    OptionEntry { field: OptionField::AlwaysRun, label: "Always Run", alpha_key: 'a' },
];

const SOUND_ENTRIES: &[OptionEntry] = &[
    OptionEntry { field: OptionField::SfxVolume, label: "Sound Volume", alpha_key: 's' },
    OptionEntry { field: OptionField::MusicVolume, label: "Music Volume", alpha_key: 'm' },
    OptionEntry { field: OptionField::SoundChannels, label: "Sound Channels", alpha_key: 'c' },
];

const KEYBOARD_ENTRIES: &[OptionEntry] = &[
    OptionEntry { field: OptionField::KeyUp, label: "Move Forward", alpha_key: 'f' },
    OptionEntry { field: OptionField::KeyDown, label: "Move Backward", alpha_key: 'b' },
    OptionEntry { field: OptionField::KeyLeft, label: "Turn Left", alpha_key: 'l' },
    OptionEntry { field: OptionField::KeyRight, label: "Turn Right", alpha_key: 'r' },
    OptionEntry { field: OptionField::KeyStrafeLeft, label: "Strafe Left", alpha_key: 's' },
    OptionEntry { field: OptionField::KeyStrafeRight, label: "Strafe Right", alpha_key: 't' },
    OptionEntry { field: OptionField::KeyFire, label: "Fire", alpha_key: 'i' },
    OptionEntry { field: OptionField::KeyUse, label: "Use", alpha_key: 'u' },
    OptionEntry { field: OptionField::KeyStrafe, label: "Strafe On", alpha_key: 'o' },
    OptionEntry { field: OptionField::KeySpeed, label: "Speed (Run)", alpha_key: 'e' },
];

const MOUSE_ENTRIES: &[OptionEntry] = &[
    OptionEntry { field: OptionField::UseMouse, label: "Enable Mouse", alpha_key: 'e' },
    OptionEntry { field: OptionField::MouseSensitivity, label: "Mouse Sensitivity", alpha_key: 's' },
    OptionEntry { field: OptionField::MouseFire, label: "Fire", alpha_key: 'f' },
    OptionEntry { field: OptionField::MouseStrafe, label: "Strafe", alpha_key: 't' },
    OptionEntry { field: OptionField::MouseForward, label: "Forward", alpha_key: 'w' },
    OptionEntry { field: OptionField::VerticalMouse, label: "Vertical Mouse Movement", alpha_key: 'v' },
];

const JOYSTICK_ENTRIES: &[OptionEntry] = &[
    OptionEntry { field: OptionField::UseJoystick, label: "Enable Joystick", alpha_key: 'e' },
    OptionEntry { field: OptionField::JoyFire, label: "Fire Button", alpha_key: 'f' },
    OptionEntry { field: OptionField::JoyStrafe, label: "Strafe Button", alpha_key: 's' },
    OptionEntry { field: OptionField::JoySpeed, label: "Speed Button", alpha_key: 'p' },
    OptionEntry { field: OptionField::JoyUse, label: "Use Button", alpha_key: 'u' },
];

fn option_entries(page: MenuPage) -> Option<&'static [OptionEntry]> {
    match page {
        MenuPage::Options => Some(OPTIONS_ENTRIES),
        MenuPage::Display => Some(DISPLAY_ENTRIES),
        MenuPage::Rendering => Some(RENDERING_ENTRIES),
        MenuPage::Gameplay => Some(GAMEPLAY_ENTRIES),
        MenuPage::Sound => Some(SOUND_ENTRIES),
        MenuPage::Keyboard => Some(KEYBOARD_ENTRIES),
        MenuPage::Mouse => Some(MOUSE_ENTRIES),
        MenuPage::Joystick => Some(JOYSTICK_ENTRIES),
        _ => None,
    }
}

fn option_page_title(page: MenuPage) -> &'static str {
    match page {
        MenuPage::Display => "Display",
        MenuPage::Rendering => "Rendering",
        MenuPage::Gameplay => "Gameplay",
        MenuPage::Sound => "Sound",
        MenuPage::Keyboard => "Keyboard",
        MenuPage::Mouse => "Mouse",
        MenuPage::Joystick => "Joystick",
        _ => "",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptAction {
    None,
    Nightmare,
    EndGame,
    Quit,
    OverwriteSave,
    QuickSave,
    QuickLoad,
}

#[derive(Debug, Clone)]
struct SaveEditor {
    slot: usize,
    old_string: String,
    char_index: usize,
}

#[derive(Debug, Clone)]
struct FpsEditor {
    old_value: i32,
    text: String,
}

#[derive(Debug, Clone)]
struct PendingPromptSave {
    slot: u8,
    description: String,
    quick: bool,
    /// Restored if the user declines an overwrite confirmation.
    editor: Option<SaveEditor>,
}

#[derive(Debug, Clone, Copy)]
struct MenuItemDef {
    /// -1 = non-selectable spacer, 0 = disabled, 1 = selectable/choice, 2 = left/right slider
    status: i8,
    patch: &'static str,
    alpha_key: char,
}

fn key_to_description_char(key: Key) -> Option<u8> {
    match key {
        Key::Space => Some(b' '),
        Key::Minus => Some(b'-'),
        Key::Equals => Some(b'='),
        Key::Char(ch) if ch.is_ascii() => Some(ch as u8),
        _ => None,
    }
}

pub struct Menu {
    mode: GameMode,
    has_episode4: bool,
    active: bool,
    page: MenuPage,
    item_on: usize,
    last_on_main: usize,
    last_on_episode: usize,
    last_on_newgame: usize,
    last_on_options: usize,
    last_on_display: usize,
    last_on_rendering: usize,
    last_on_gameplay: usize,
    last_on_sound: usize,
    last_on_keyboard: usize,
    last_on_mouse: usize,
    last_on_joystick: usize,
    last_on_load: usize,
    last_on_save: usize,
    selected_episode: u8,
    /// cl9 (Boom v2.02) menu behavior: `M_StartControlPanel` resets the New
    /// Game highlight from `startskill`, and selecting a skill persists
    /// `default_skill` to the config (Boom `M_Responder` NewDef handling).
    boom_menu: bool,
    boom_start_skill: u8,
    default_skill: i32,

    // Skull cursor animation (`M_Ticker`)
    skull_anim_counter: i32,
    which_skull: usize,
    /// Monotonic revision of visible menu draw state. The app's paused-menu
    /// frame cache only reuses pixels while this stays unchanged.
    draw_revision: u64,

    // Settings mirror (pure UI state; app syncs DoomConfig on SettingsChanged)
    pub show_messages: bool,
    pub screen_size: u8,       // 0..=8 (screenblocks = screen_size + 3)
    pub mouse_sensitivity: u8, // 0..=9
    pub sfx_volume: u8,        // 0..=15
    pub music_volume: u8,      // 0..=15
    pub usegamma: usize,       // 0..=4 (`usegamma`)
    pub snd_channels: u8,      // 1..=8
    pub window_mode: WindowMode,
    pub widescreen: bool,
    pub resolution_width: usize,
    pub resolution_height: usize,
    pub resolution_scale: i32,
    pub pixel_scaling: PixelScaling,
    pub vsync: bool,
    /// True once the user explicitly toggled VSync; keeps the auto 60/75 Hz
    /// default separate from a manual preference in `default.cfg`.
    pub vsync_manual: bool,
    pub uncapped_fps: bool,
    pub fps_limit: i32,
    pub show_fps: bool,
    pub aniso_flats: bool,
    pub sky_projection: SkyProjection,
    pub lighting_mode: LightingMode,
    pub brightmaps: bool,
    pub stretch_sky: bool,
    pub dynamic_resolution: bool,
    pub always_run: bool,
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
    pub use_mouse: bool,
    pub mouseb_fire: i32,
    pub mouseb_strafe: i32,
    pub mouseb_forward: i32,
    pub vertical_mouse: bool, // true = vertical mouse movement enabled (`novert == 0`)
    pub use_joystick: bool,
    pub joyb_fire: i32,
    pub joyb_strafe: i32,
    pub joyb_speed: i32,
    pub joyb_use: i32,
    /// Platform-reported available client area (the largest window/presentation
    /// target that fits) used to bound resolution choices.
    display_area: (usize, usize),
    /// Detected active display bounds, used for aspect-ratio matching and
    /// resolution family selection.
    display_aspect: (usize, usize),
    /// Configured/base internal render height at the active presentation
    /// target and Resolution Scale (Dynamic Resolution needs > 400).
    base_render_height: usize,
    /// Active keyboard-binding capture for the Keyboard submenu.
    key_capture: Option<OptionField>,

    // Modal message state (`M_StartMessage`)
    message_text: Option<String>,
    message_needs_input: bool,
    message_last_active: bool,
    message_action: PromptAction,
    pending_hud_message: Option<(String, bool)>,
    pending_sound: Option<doom_sim::sound::SfxId>,

    /// Active numeric editor for the writable FPS Limit option.
    fps_editor: Option<FpsEditor>,

    // Save/load slots and description editing (`M_ReadSaveStrings` / saveStringEnter)
    slot_summaries: [SlotSummary; SAVE_SLOT_COUNT],
    save_strings: [String; SAVE_SLOT_COUNT],
    save_editor: Option<SaveEditor>,
    quick_save_slot: i32,
    slot_refresh_requested: bool,
    pending_prompt_save: Option<PendingPromptSave>,
    pending_prompt_load_slot: Option<u8>,

    // Cached WAD lumps
    patches: HashMap<&'static str, Vec<u8>>,
    hu_font: [Option<Vec<u8>>; HU_FONTSIZE],
    /// Active DeH/BEX string registry (vanilla defaults when no patch loaded).
    deh: doom_sim::deh::DehState,
}

impl Menu {
    #[allow(dead_code)]
    pub fn load(stack: &WadStack, mode: GameMode) -> Self {
        Self::load_with_deh(stack, mode, &doom_sim::deh::DehState::new())
    }

    pub fn load_with_deh(
        stack: &WadStack,
        mode: GameMode,
        deh: &doom_sim::deh::DehState,
    ) -> Self {
        const PATCH_NAMES: &[&str] = &[
            "TITLEPIC", "M_DOOM", "M_NGAME", "M_OPTION", "M_LOADG", "M_SAVEG", "M_RDTHIS",
            "M_QUITG", "M_SKULL1", "M_SKULL2", "M_NEWG", "M_SKILL", "M_JKILL", "M_ROUGH",
            "M_HURT", "M_ULTRA", "M_NMARE", "M_EPISOD", "M_EPI1", "M_EPI2", "M_EPI3", "M_EPI4",
            "M_OPTTTL", "M_ENDGAM", "M_MESSG", "M_DETAIL", "M_SCRNSZ", "M_MSENS", "M_SVOL",
            "M_SFXVOL", "M_MUSVOL", "M_GDHIGH", "M_GDLOW", "M_MSGON", "M_MSGOFF", "M_THERML",
            "M_THERMM", "M_THERMR", "M_THERMO", "M_LSLEFT", "M_LSCNTR", "M_LSRGHT", "HELP",
            "HELP1", "HELP2", "CREDIT",
        ];

        let mut patches = HashMap::new();
        for &name in PATCH_NAMES {
            if let Some(data) = stack.lump_data_by_name(name) {
                patches.insert(name, data.to_vec());
            }
        }
        let has_episode4 = patches.contains_key("M_EPI4");

        let hu_font = std::array::from_fn(|i| {
            let code = (HU_FONTSTART as usize) + i;
            let name = format!("STCFN{:03}", code);
            stack.lump_data_by_name(&name).map(|b| b.to_vec())
        });

        Self {
            mode,
            has_episode4,
            active: false,
            page: MenuPage::Main,
            item_on: 0,
            last_on_main: 0,
            last_on_episode: 0,
            last_on_newgame: 2, // Vanilla default: Hurt me plenty (`hurtme`)
            last_on_options: 0,
            last_on_display: 0,
            last_on_rendering: 0,
            last_on_gameplay: 0,
            last_on_sound: 0,
            last_on_keyboard: 0,
            last_on_mouse: 0,
            last_on_joystick: 0,
            last_on_load: 0,
            last_on_save: 0,
            selected_episode: 1,
            boom_menu: false,
            boom_start_skill: 2,
            default_skill: 3,
            skull_anim_counter: 10,
            which_skull: 0,
            draw_revision: 0,
            show_messages: true,
            screen_size: 7, // screenblocks = 10 (standard status bar view)
            mouse_sensitivity: 5,
            sfx_volume: 8,
            music_volume: 8,
            usegamma: 0,
            snd_channels: 8,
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
            aniso_flats: false,
            sky_projection: SkyProjection::Cylindrical,
            lighting_mode: LightingMode::TrueColor,
            brightmaps: false,
            stretch_sky: false,
            dynamic_resolution: false,
            always_run: true,
            key_right: crate::config::KEY_RIGHTARROW,
            key_left: crate::config::KEY_LEFTARROW,
            key_up: b'w' as i32,
            key_down: b's' as i32,
            key_strafeleft: b'a' as i32,
            key_straferight: b'd' as i32,
            key_fire: crate::config::KEY_RCTRL,
            key_use: b' ' as i32,
            key_strafe: crate::config::KEY_RALT,
            key_speed: crate::config::KEY_RSHIFT,
            use_mouse: true,
            mouseb_fire: 0,
            mouseb_strafe: 1,
            mouseb_forward: 2,
            vertical_mouse: false,
            use_joystick: false,
            joyb_fire: 0,
            joyb_strafe: 1,
            joyb_speed: 2,
            joyb_use: 3,
            display_area: (640, 480),
            display_aspect: (640, 480),
            base_render_height: 480,
            key_capture: None,
            message_text: None,
            message_needs_input: false,
            message_last_active: false,
            message_action: PromptAction::None,
            pending_hud_message: None,
            pending_sound: None,
            fps_editor: None,
            slot_summaries: std::array::from_fn(|_| SlotSummary::default()),
            save_strings: std::array::from_fn(|_| deh.string_text("EMPTYSTRING")),
            save_editor: None,
            quick_save_slot: -1,
            slot_refresh_requested: false,
            pending_prompt_save: None,
            pending_prompt_load_slot: None,
            patches,
            hu_font,
            deh: deh.clone(),
        }
    }

    /// Copy persisted `DoomConfig` settings into the pure menu mirror at startup.
    /// `display_area` is the platform client area used to derive resolution choices.
    pub fn sync_from_config(&mut self, cfg: &DoomConfig, display_area: (usize, usize)) {
        self.mark_draw_dirty();
        self.show_messages = cfg.show_messages != 0;
        self.screen_size = (cfg.screenblocks.clamp(3, 11) - 3) as u8;
        self.sfx_volume = cfg.sfx_volume.clamp(0, 15) as u8;
        self.music_volume = cfg.music_volume.clamp(0, 15) as u8;
        self.mouse_sensitivity = cfg.mouse_sensitivity.clamp(0, 9) as u8;
        self.usegamma = cfg.usegamma.clamp(0, 4) as usize;
        self.snd_channels = cfg.snd_channels.clamp(1, 8) as u8;
        self.window_mode = cfg.window_mode;
        self.widescreen = cfg.widescreen;
        self.resolution_scale = normalize_resolution_scale(cfg.resolution_scale);
        self.pixel_scaling = cfg.pixel_scaling;
        self.vsync = cfg.vsync;
        self.vsync_manual = cfg.vsync_manual;
        self.uncapped_fps = cfg.uncapped_fps;
        self.fps_limit = crate::timing::clamp_fps_limit(cfg.fps_limit);
        self.show_fps = cfg.show_fps;
        self.aniso_flats = cfg.aniso_flats;
        self.sky_projection = cfg.sky_projection;
        self.lighting_mode = cfg.lighting_mode;
        self.brightmaps = cfg.brightmaps;
        self.stretch_sky = cfg.stretch_sky;
        self.dynamic_resolution = cfg.dynamic_resolution;
        self.always_run = cfg.always_run;
        self.default_skill = cfg.default_skill.clamp(1, 5);
        self.fps_editor = None;
        self.display_area = display_area;
        self.display_aspect = display_area;
        self.resolution_width = cfg.resolution_width.max(0) as usize;
        self.resolution_height = cfg.resolution_height.max(0) as usize;
        if !self.resolution_matches_selected_aspect(
            self.resolution_width,
            self.resolution_height,
        ) {
            self.resolution_width = 0;
            self.resolution_height = 0;
        }
        self.key_right = cfg.key_right;
        self.key_left = cfg.key_left;
        self.key_up = cfg.key_up;
        self.key_down = cfg.key_down;
        self.key_strafeleft = cfg.key_strafeleft;
        self.key_straferight = cfg.key_straferight;
        self.key_fire = cfg.key_fire;
        self.key_use = cfg.key_use;
        self.key_strafe = cfg.key_strafe;
        self.key_speed = cfg.key_speed;
        self.use_mouse = cfg.use_mouse != 0;
        self.mouseb_fire = cfg.mouseb_fire;
        self.mouseb_strafe = cfg.mouseb_strafe;
        self.mouseb_forward = cfg.mouseb_forward;
        self.vertical_mouse = cfg.novert == 0;
        self.use_joystick = cfg.use_joystick != 0;
        self.joyb_fire = cfg.joyb_fire;
        self.joyb_strafe = cfg.joyb_strafe;
        self.joyb_speed = cfg.joyb_speed;
        self.joyb_use = cfg.joyb_use;
        self.key_capture = None;
    }

    /// Enable cl9 Boom menu semantics (`default_skill` / `-skill` New Game
    /// highlight) with the startup `startskill` value (0-based).
    pub fn configure_boom_menu(&mut self, boom: bool, start_skill: u8) {
        self.boom_menu = boom;
        self.boom_start_skill = start_skill.min(4);
    }

    /// Copy the menu settings mirror back into `DoomConfig` (called when the
    /// app receives `MenuCommand::SettingsChanged` and at clean shutdown).
    pub fn write_to_config(&self, cfg: &mut DoomConfig) {
        cfg.show_messages = i32::from(self.show_messages);
        cfg.screenblocks = self.screen_size as i32 + 3;
        cfg.sfx_volume = self.sfx_volume as i32;
        cfg.music_volume = self.music_volume as i32;
        cfg.mouse_sensitivity = self.mouse_sensitivity as i32;
        cfg.usegamma = self.usegamma as i32;
        cfg.snd_channels = self.snd_channels as i32;
        cfg.window_mode = self.window_mode;
        cfg.widescreen = self.widescreen;
        cfg.resolution_scale = normalize_resolution_scale(self.resolution_scale);
        cfg.pixel_scaling = self.pixel_scaling;
        cfg.vsync = self.vsync;
        cfg.vsync_manual = self.vsync_manual;
        cfg.uncapped_fps = self.uncapped_fps;
        cfg.fps_limit = crate::timing::clamp_fps_limit(self.fps_limit);
        cfg.show_fps = self.show_fps;
        cfg.aniso_flats = self.aniso_flats;
        cfg.sky_projection = self.sky_projection;
        cfg.lighting_mode = self.lighting_mode;
        cfg.brightmaps = self.brightmaps;
        cfg.stretch_sky = self.stretch_sky;
        cfg.dynamic_resolution = self.dynamic_resolution;
        cfg.always_run = self.always_run;
        if self.boom_menu {
            cfg.default_skill = self.default_skill.clamp(1, 5);
        }
        if self.resolution_width == 0
            || self.resolution_height == 0
            || !self.resolution_matches_selected_aspect(
                self.resolution_width,
                self.resolution_height,
            )
        {
            cfg.resolution_width = 0;
            cfg.resolution_height = 0;
        } else {
            cfg.resolution_width = self.resolution_width as i32;
            cfg.resolution_height = self.resolution_height as i32;
        }
        cfg.key_right = self.key_right;
        cfg.key_left = self.key_left;
        cfg.key_up = self.key_up;
        cfg.key_down = self.key_down;
        cfg.key_strafeleft = self.key_strafeleft;
        cfg.key_straferight = self.key_straferight;
        cfg.key_fire = self.key_fire;
        cfg.key_use = self.key_use;
        cfg.key_strafe = self.key_strafe;
        cfg.key_speed = self.key_speed;
        cfg.use_mouse = i32::from(self.use_mouse);
        cfg.mouseb_fire = self.mouseb_fire;
        cfg.mouseb_strafe = self.mouseb_strafe;
        cfg.mouseb_forward = self.mouseb_forward;
        cfg.novert = i32::from(!self.vertical_mouse);
        cfg.use_joystick = i32::from(self.use_joystick);
        cfg.joyb_fire = self.joyb_fire;
        cfg.joyb_strafe = self.joyb_strafe;
        cfg.joyb_speed = self.joyb_speed;
        cfg.joyb_use = self.joyb_use;
    }

    /// Update the platform-reported available client area used by the
    /// Resolution Auto label and choice list (for example after moving to
    /// another monitor or toggling fullscreen).
    pub fn set_display_area(&mut self, display_area: (usize, usize)) {
        self.set_display_info(display_area, display_area);
    }

    /// Update the available fit area and the detected display aspect bounds.
    /// `display_aspect` should come from the active monitor's full pixel
    /// bounds; `display_area` is the maximum usable window client box.
    pub fn set_display_info(&mut self, display_area: (usize, usize), display_aspect: (usize, usize)) {
        if self.display_area != display_area || self.display_aspect != display_aspect {
            self.display_area = display_area;
            self.display_aspect = display_aspect;
            self.mark_draw_dirty();
        }
    }

    /// Update the configured/base internal render height (at the current
    /// presentation target and Resolution Scale) used to grey out Dynamic
    /// Resolution when the minimum adaptive height cannot be reached.
    pub fn set_base_render_height(&mut self, height: usize) {
        if self.base_render_height != height {
            self.base_render_height = height;
            self.mark_draw_dirty();
        }
    }

    fn aspect_reference(&self) -> (usize, usize) {
        if self.display_aspect.0 > 0 && self.display_aspect.1 > 0 {
            self.display_aspect
        } else {
            self.display_area
        }
    }

    fn resolution_matches_selected_aspect(&self, width: usize, height: usize) -> bool {
        let aspect = self.aspect_reference();
        resolution_matches_aspect(
            width,
            height,
            self.widescreen,
            aspect.0,
            aspect.1,
        )
    }

    fn resolution_fits_area(&self, width: usize, height: usize) -> bool {
        width == 0 && height == 0
            || (width > 0
                && height > 0
                && width <= self.display_area.0
                && height <= self.display_area.1)
    }

    fn clear_resolution_if_invalid(&mut self) {
        let w = self.resolution_width;
        let h = self.resolution_height;
        let aspect = self.aspect_reference();
        if !resolution_matches_aspect(w, h, self.widescreen, aspect.0, aspect.1)
            || !self.resolution_fits_area(w, h)
        {
            self.resolution_width = 0;
            self.resolution_height = 0;
        }
    }

    /// Update the window-mode mirror when the platform changes mode outside
    /// the menu (async fullscreen/WM events) so the Display page stays in sync.
    pub fn set_window_mode(&mut self, mode: WindowMode) {
        if self.window_mode != mode {
            self.window_mode = mode;
            self.mark_draw_dirty();
        }
    }

    #[inline]
    pub fn draw_revision(&self) -> u64 {
        self.draw_revision
    }

    #[inline]
    fn mark_draw_dirty(&mut self) {
        self.draw_revision = self.draw_revision.wrapping_add(1);
    }

    /// Resolutions available for the currently selected widescreen mode and
    /// detected display aspect (excluding the implicit Auto entry).
    pub fn current_resolution_choices(&self) -> Vec<(usize, usize)> {
        let aspect = self.aspect_reference();
        resolution_choices(
            self.widescreen,
            self.display_area.0,
            self.display_area.1,
            aspect.0,
            aspect.1,
        )
    }

    fn resolution_choice_entries(&self) -> Vec<(usize, usize)> {
        let mut out = vec![(0usize, 0usize)];
        out.extend(self.current_resolution_choices());
        out
    }

    fn resolution_choice_index(&self) -> usize {
        let entries = self.resolution_choice_entries();
        entries
            .iter()
            .position(|&(w, h)| {
                if w == 0 && h == 0 {
                    self.resolution_width == 0 || self.resolution_height == 0
                } else {
                    self.resolution_width == w && self.resolution_height == h
                }
            })
            .unwrap_or(0)
    }

    /// App service delivers fresh slot summaries read from disk.
    pub fn set_slot_summaries(&mut self, summaries: [SlotSummary; SAVE_SLOT_COUNT]) {
        self.mark_draw_dirty();
        self.slot_summaries = summaries;
        let empty_slot = self.deh.string_text("EMPTYSTRING");
        let labels: [String; SAVE_SLOT_COUNT] = std::array::from_fn(|i| {
            let s = &self.slot_summaries[i];
            let text = if s.is_loadable() {
                if s.description.is_empty() {
                    empty_slot.clone()
                } else {
                    s.description.clone()
                }
            } else if s.exists && s.corrupt {
                CORRUPT_SLOT.to_string()
            } else {
                empty_slot.clone()
            };
            self.fit_description_display(&text)
        });
        self.save_strings = labels;
        if self.page == MenuPage::Load && !self.slot_is_loadable(self.item_on) {
            if let Some(first) = (0..SAVE_SLOT_COUNT).find(|&i| self.slot_is_loadable(i)) {
                self.item_on = first;
            }
        }
    }

    /// True if opening a Load/Save page requested a fresh summary read.
    pub fn take_slot_refresh_request(&mut self) -> bool {
        let requested = self.slot_refresh_requested;
        self.slot_refresh_requested = false;
        requested
    }

    fn slot_is_loadable(&self, slot: usize) -> bool {
        slot < SAVE_SLOT_COUNT && self.slot_summaries[slot].is_loadable()
    }

    /// Keep a displayed/read save description inside the 24-cell slot border.
    /// New descriptions are already width-limited by the editor; this also
    /// safely clamps raw descriptions from external Vanilla save files.
    fn fit_description_display(&self, text: &str) -> String {
        let mut out = String::new();
        let mut width = 0;
        for b in text.bytes().take(SAVESTRINGSIZE - 1) {
            let w = self.font_char_width(b);
            if width + w > SAVE_DESCRIPTION_MAX_WIDTH {
                break;
            }
            if (0x20..=0x7e).contains(&b) {
                out.push(b as char);
            } else {
                out.push('?');
            }
            width += w;
        }
        out
    }

    pub fn take_hud_message(&mut self) -> Option<(String, bool)> {
        self.pending_hud_message.take()
    }

    pub fn take_sound(&mut self) -> Option<doom_sim::sound::SfxId> {
        self.pending_sound.take()
    }

    fn toggle_messages(&mut self) {
        self.show_messages = !self.show_messages;
        let key = if self.show_messages { "MSGON" } else { "MSGOFF" };
        self.pending_hud_message = Some((self.deh.string_text(key), true));
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active || self.message_text.is_some()
    }

    /// Vanilla `M_StartControlPanel` (`m_menu.c:1723`).
    pub fn start_control_panel(&mut self) {
        if self.active {
            return;
        }
        if self.boom_menu {
            // Boom `M_StartControlPanel` (`M_MENU.C:4722-4726`): make the New
            // Game menu choice follow `-skill` / `default_skill`.
            self.last_on_newgame = self.boom_start_skill as usize;
        }
        self.active = true;
        self.page = MenuPage::Main;
        self.item_on = self.last_on_main;
        self.pending_sound = Some(doom_sim::sound::SfxId::Swtchn);
        self.mark_draw_dirty();
    }

    /// Vanilla `M_ClearMenus` (`m_menu.c:1811`).
    pub fn clear_menus(&mut self) {
        self.active = false;
        self.save_editor = None;
        self.fps_editor = None;
        self.key_capture = None;
        self.mark_draw_dirty();
    }

    /// App request to show a centered modal message (e.g. a load/save error).
    /// The menu stays pure here; the message is dismissed by the next key.
    pub fn show_message(&mut self, text: String, needs_input: bool) {
        self.start_message(text, PromptAction::None, needs_input);
    }

    /// Vanilla `M_Ticker` (`m_menu.c:1834`).
    pub fn tick(&mut self) {
        self.skull_anim_counter -= 1;
        if self.skull_anim_counter <= 0 {
            self.which_skull ^= 1;
            self.skull_anim_counter = 8;
            // The skull is only visible on an active menu page; modal
            // messages return before drawing it. Inactive/message ticks do
            // not invalidate the repeated-frame cache.
            if self.active && self.message_text.is_none() {
                self.mark_draw_dirty();
            }
        }
    }

    fn start_message(&mut self, text: String, action: PromptAction, needs_input: bool) {
        self.message_last_active = self.active;
        self.message_text = Some(text);
        self.message_action = action;
        self.message_needs_input = needs_input;
        self.active = true;
        self.mark_draw_dirty();
    }

    fn save_last_on(&mut self) {
        match self.page {
            MenuPage::Main => self.last_on_main = self.item_on,
            MenuPage::Episode => self.last_on_episode = self.item_on,
            MenuPage::NewGame => self.last_on_newgame = self.item_on,
            MenuPage::Options => self.last_on_options = self.item_on,
            MenuPage::Display => self.last_on_display = self.item_on,
            MenuPage::Rendering => self.last_on_rendering = self.item_on,
            MenuPage::Gameplay => self.last_on_gameplay = self.item_on,
            MenuPage::Sound => self.last_on_sound = self.item_on,
            MenuPage::Keyboard => self.last_on_keyboard = self.item_on,
            MenuPage::Mouse => self.last_on_mouse = self.item_on,
            MenuPage::Joystick => self.last_on_joystick = self.item_on,
            MenuPage::Load => self.last_on_load = self.item_on,
            MenuPage::Save => self.last_on_save = self.item_on,
            MenuPage::ReadThis1 | MenuPage::ReadThis2 => {}
        }
    }

    fn setup_next_menu(&mut self, next: MenuPage) {
        self.save_last_on();
        self.key_capture = None;
        self.fps_editor = None;
        self.page = next;
        self.item_on = match next {
            MenuPage::Main => self.last_on_main,
            MenuPage::Episode => self.last_on_episode,
            MenuPage::NewGame => self.last_on_newgame,
            MenuPage::Options => self.last_on_options,
            MenuPage::Display => self.last_on_display,
            MenuPage::Rendering => self.last_on_rendering,
            MenuPage::Gameplay => self.last_on_gameplay,
            MenuPage::Sound => self.last_on_sound,
            MenuPage::Keyboard => self.last_on_keyboard,
            MenuPage::Mouse => self.last_on_mouse,
            MenuPage::Joystick => self.last_on_joystick,
            MenuPage::Load => self.last_on_load,
            MenuPage::Save => self.last_on_save,
            MenuPage::ReadThis1 | MenuPage::ReadThis2 => 0,
        };
        if matches!(next, MenuPage::Load | MenuPage::Save) {
            self.slot_refresh_requested = true;
        }
    }

    fn setup_next_menu_at(&mut self, next: MenuPage, item_on: usize) {
        self.setup_next_menu(next);
        self.item_on = item_on;
        match next {
            MenuPage::Load => self.last_on_load = item_on,
            MenuPage::Save => self.last_on_save = item_on,
            _ => {}
        }
    }

    fn prev_menu(&self) -> Option<MenuPage> {
        match self.page {
            MenuPage::Main => None,
            MenuPage::Episode => Some(MenuPage::Main),
            MenuPage::NewGame => {
                if self.mode == GameMode::Commercial {
                    Some(MenuPage::Main)
                } else {
                    Some(MenuPage::Episode)
                }
            }
            MenuPage::Options => Some(MenuPage::Main),
            MenuPage::Display
            | MenuPage::Rendering
            | MenuPage::Gameplay
            | MenuPage::Sound
            | MenuPage::Keyboard
            | MenuPage::Mouse
            | MenuPage::Joystick => Some(MenuPage::Options),
            MenuPage::Load | MenuPage::Save | MenuPage::ReadThis1 => Some(MenuPage::Main),
            MenuPage::ReadThis2 => Some(MenuPage::ReadThis1),
        }
    }

    fn page_origin(&self) -> (i32, i32) {
        match self.page {
            MenuPage::Main => {
                if self.mode == GameMode::Commercial {
                    (97, 72)
                } else {
                    (97, 64)
                }
            }
            MenuPage::Episode | MenuPage::NewGame => (48, 63),
            MenuPage::Options => (72, 48),
            MenuPage::Display
            | MenuPage::Rendering
            | MenuPage::Gameplay
            | MenuPage::Sound
            | MenuPage::Keyboard
            | MenuPage::Mouse
            | MenuPage::Joystick => (36, OPTION_ROWS_START_Y),
            MenuPage::Load | MenuPage::Save => (80, 54),
            MenuPage::ReadThis1 => {
                if self.mode == GameMode::Commercial {
                    (330, 165)
                } else {
                    (280, 185)
                }
            }
            MenuPage::ReadThis2 => (330, 175),
        }
    }

    fn page_items(&self) -> Vec<MenuItemDef> {
        match self.page {
            MenuPage::Main => {
                if self.mode == GameMode::Commercial {
                    vec![
                        MenuItemDef { status: 1, patch: "M_NGAME", alpha_key: 'n' },
                        MenuItemDef { status: 1, patch: "M_OPTION", alpha_key: 'o' },
                        MenuItemDef { status: 1, patch: "M_LOADG", alpha_key: 'l' },
                        MenuItemDef { status: 1, patch: "M_SAVEG", alpha_key: 's' },
                        MenuItemDef { status: 1, patch: "M_QUITG", alpha_key: 'q' },
                    ]
                } else {
                    vec![
                        MenuItemDef { status: 1, patch: "M_NGAME", alpha_key: 'n' },
                        MenuItemDef { status: 1, patch: "M_OPTION", alpha_key: 'o' },
                        MenuItemDef { status: 1, patch: "M_LOADG", alpha_key: 'l' },
                        MenuItemDef { status: 1, patch: "M_SAVEG", alpha_key: 's' },
                        MenuItemDef { status: 1, patch: "M_RDTHIS", alpha_key: 'r' },
                        MenuItemDef { status: 1, patch: "M_QUITG", alpha_key: 'q' },
                    ]
                }
            }
            MenuPage::Episode => {
                let mut items = vec![
                    MenuItemDef { status: 1, patch: "M_EPI1", alpha_key: 'k' },
                    MenuItemDef { status: 1, patch: "M_EPI2", alpha_key: 't' },
                    MenuItemDef { status: 1, patch: "M_EPI3", alpha_key: 'i' },
                ];
                if self.has_episode4 {
                    items.push(MenuItemDef { status: 1, patch: "M_EPI4", alpha_key: 't' });
                }
                items
            }
            MenuPage::NewGame => vec![
                MenuItemDef { status: 1, patch: "M_JKILL", alpha_key: 'i' },
                MenuItemDef { status: 1, patch: "M_ROUGH", alpha_key: 'h' },
                MenuItemDef { status: 1, patch: "M_HURT", alpha_key: 'h' },
                MenuItemDef { status: 1, patch: "M_ULTRA", alpha_key: 'u' },
                MenuItemDef { status: 1, patch: "M_NMARE", alpha_key: 'n' },
            ],
            MenuPage::Options => OPTIONS_ENTRIES
                .iter()
                .map(|e| MenuItemDef {
                    status: 1,
                    patch: "",
                    alpha_key: e.alpha_key,
                })
                .collect(),
            MenuPage::Display => DISPLAY_ENTRIES
                .iter()
                .map(|e| {
                    let status = match e.field {
                        OptionField::Resolution
                            if self.window_mode == WindowMode::BorderlessFullscreen =>
                        {
                            0
                        }
                        OptionField::FpsLimit if !self.uncapped_fps => 0,
                        OptionField::DynamicResolution
                            if self.base_render_height
                                <= super::dynamic_res::DRS_MIN_HEIGHT =>
                        {
                            0
                        }
                        OptionField::ScreenSize | OptionField::Gamma => 2,
                        _ => 1,
                    };
                    MenuItemDef {
                        status,
                        patch: "",
                        alpha_key: e.alpha_key,
                    }
                })
                .collect(),
            MenuPage::Rendering => RENDERING_ENTRIES
                .iter()
                .map(|e| MenuItemDef {
                    status: 1,
                    patch: "",
                    alpha_key: e.alpha_key,
                })
                .collect(),
            MenuPage::Gameplay => GAMEPLAY_ENTRIES
                .iter()
                .map(|e| MenuItemDef {
                    status: 1,
                    patch: "",
                    alpha_key: e.alpha_key,
                })
                .collect(),
            MenuPage::Sound => SOUND_ENTRIES
                .iter()
                .map(|e| MenuItemDef {
                    status: 2,
                    patch: "",
                    alpha_key: e.alpha_key,
                })
                .collect(),
            MenuPage::Keyboard => KEYBOARD_ENTRIES
                .iter()
                .map(|e| MenuItemDef {
                    status: 1,
                    patch: "",
                    alpha_key: e.alpha_key,
                })
                .collect(),
            MenuPage::Mouse => MOUSE_ENTRIES
                .iter()
                .map(|e| MenuItemDef {
                    status: if e.field == OptionField::MouseSensitivity { 2 } else { 1 },
                    patch: "",
                    alpha_key: e.alpha_key,
                })
                .collect(),
            MenuPage::Joystick => JOYSTICK_ENTRIES
                .iter()
                .map(|e| MenuItemDef {
                    status: 1,
                    patch: "",
                    alpha_key: e.alpha_key,
                })
                .collect(),
            MenuPage::Load => (0..SAVE_SLOT_COUNT)
                .map(|i| MenuItemDef {
                    status: if self.slot_is_loadable(i) { 1 } else { 0 },
                    patch: "",
                    alpha_key: (b'1' + i as u8) as char,
                })
                .collect(),
            MenuPage::Save => (0..SAVE_SLOT_COUNT)
                .map(|i| MenuItemDef {
                    status: 1,
                    patch: "",
                    alpha_key: (b'1' + i as u8) as char,
                })
                .collect(),
            MenuPage::ReadThis1 | MenuPage::ReadThis2 => {
                vec![MenuItemDef { status: 1, patch: "", alpha_key: '\0' }]
            }
        }
    }

    /// Vanilla `M_SaveSelect`: enter description-edit mode with backup/cursor at end.
    fn begin_save_edit(&mut self, slot: usize) {
        let old_string = self.save_strings[slot].clone();
        let empty_slot = self.deh.string_text("EMPTYSTRING");
        if !self.slot_is_loadable(slot) || self.save_strings[slot] == empty_slot {
            self.save_strings[slot].clear();
        }
        let char_index = self.save_strings[slot].len();
        self.save_editor = Some(SaveEditor {
            slot,
            old_string,
            char_index,
        });
    }

    fn handle_save_editor_key(&mut self, key: Key) -> Option<MenuCommand> {
        let Some(mut editor) = self.save_editor.take() else {
            return None;
        };
        match key {
            Key::Backspace => {
                if editor.char_index > 0 {
                    editor.char_index -= 1;
                    self.save_strings[editor.slot].truncate(editor.char_index);
                }
                self.save_editor = Some(editor);
                None
            }
            Key::Escape => {
                self.save_strings[editor.slot] = editor.old_string;
                None
            }
            Key::Enter => {
                if self.save_strings[editor.slot].is_empty() {
                    return None;
                }
                let slot = editor.slot as u8;
                let description = self.save_strings[editor.slot].clone();
                if self.slot_summaries[editor.slot].exists {
                    let old_description = editor.old_string.clone();
                    self.pending_prompt_save = Some(PendingPromptSave {
                        slot,
                        description,
                        quick: false,
                        editor: Some(editor),
                    });
                    self.start_message(
                        format!(
                            "overwrite the game named\n\n'{}'?\n\npress y or n.",
                            old_description
                        ),
                        PromptAction::OverwriteSave,
                        true,
                    );
                    None
                } else {
                    self.emit_save(slot, description, false)
                }
            }
            _ => {
                if let Some(ch) = key_to_description_char(key) {
                    let up = ch.to_ascii_uppercase();
                    let allowed = up == b' '
                        || (HU_FONTSTART..=HU_FONTEND).contains(&up);
                    if allowed
                        && (32..=127).contains(&up)
                        && editor.char_index < SAVESTRINGSIZE - 1
                        && self.string_width(&self.save_strings[editor.slot])
                            < ((SAVESTRINGSIZE - 2) * 8) as i32
                    {
                        let s = &mut self.save_strings[editor.slot];
                        if editor.char_index == s.len() {
                            s.push(up as char);
                            editor.char_index += 1;
                        }
                    }
                }
                self.save_editor = Some(editor);
                None
            }
        }
    }

    fn handle_fps_editor_key(&mut self, key: Key) -> Option<MenuCommand> {
        let Some(mut editor) = self.fps_editor.take() else {
            return None;
        };
        match key {
            Key::Escape => {
                self.fps_limit = editor.old_value;
                self.pending_sound = Some(doom_sim::sound::SfxId::Swtchx);
                None
            }
            Key::Backspace => {
                editor.text.pop();
                self.fps_editor = Some(editor);
                None
            }
            Key::Enter => {
                let Ok(value) = editor.text.parse::<i32>() else {
                    // Empty/invalid entry cancels and restores the old value.
                    self.fps_limit = editor.old_value;
                    self.pending_sound = Some(doom_sim::sound::SfxId::Swtchx);
                    return None;
                };
                let next = crate::timing::clamp_fps_limit(value);
                let changed = next != editor.old_value;
                self.fps_limit = next;
                if changed {
                    self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                    Some(MenuCommand::SettingsChanged)
                } else {
                    None
                }
            }
            Key::Char(ch) if ch.is_ascii_digit() && editor.text.len() < 4 => {
                editor.text.push(ch);
                self.fps_editor = Some(editor);
                None
            }
            _ => {
                self.fps_editor = Some(editor);
                None
            }
        }
    }

    fn emit_save(&mut self, slot: u8, description: String, quick: bool) -> Option<MenuCommand> {
        if self.quick_save_slot == -2 {
            self.quick_save_slot = slot as i32;
        }
        self.save_last_on();
        self.clear_menus();
        if quick {
            Some(MenuCommand::QuickSave { slot, description })
        } else {
            Some(MenuCommand::SaveGame { slot, description })
        }
    }

    fn quick_save(&mut self, in_game: bool, in_level: bool, netgame: bool) -> Option<MenuCommand> {
        if !in_game {
            self.pending_sound = Some(doom_sim::sound::SfxId::Oof);
            return None;
        }
        if !in_level {
            return None;
        }
        if netgame {
            self.start_message(SAVENET_MSG.to_string(), PromptAction::None, false);
            return None;
        }
        if self.quick_save_slot < 0 {
            self.start_control_panel();
            self.setup_next_menu(MenuPage::Save);
            self.quick_save_slot = -2;
            return None;
        }
        let slot = self.quick_save_slot as usize;
        if slot >= SAVE_SLOT_COUNT {
            self.quick_save_slot = -1;
            return None;
        }
        let description = self.save_strings[slot].clone();
        self.pending_prompt_save = Some(PendingPromptSave {
            slot: slot as u8,
            description: description.clone(),
            quick: true,
            editor: None,
        });
        self.start_message(
            format!(
                "quicksave over your game named\n\n'{}'?\n\npress y or n.",
                description
            ),
            PromptAction::QuickSave,
            true,
        );
        None
    }

    fn quick_load(&mut self, netgame: bool) -> Option<MenuCommand> {
        if netgame {
            self.start_message(QLOADNET_MSG.to_string(), PromptAction::None, false);
            return None;
        }
        if self.quick_save_slot < 0 {
            let msg = self.deh.string_text("QSAVESPOT");
            self.start_message(msg, PromptAction::None, false);
            return None;
        }
        let slot = self.quick_save_slot as usize;
        if slot >= SAVE_SLOT_COUNT {
            self.quick_save_slot = -1;
            let msg = self.deh.string_text("QSAVESPOT");
            self.start_message(msg, PromptAction::None, false);
            return None;
        }
        let description = self.save_strings[slot].clone();
        self.pending_prompt_load_slot = Some(slot as u8);
        self.start_message(
            format!(
                "do you want to quickload the game named\n\n'{}'?\n\npress y or n.",
                description
            ),
            PromptAction::QuickLoad,
            true,
        );
        None
    }

    /// Vanilla `M_Responder` (`m_menu.c:1349`). The boolean is whether the
    /// menu consumed the key (`M_Responder` returned true), matching Boom's
    /// `D_ProcessEvents` fall-through to `G_Responder` when false.
    pub fn handle_key_with_consumed(
        &mut self,
        key: Key,
        in_game: bool,
        in_level: bool,
        netgame: bool,
        gametic: i32,
        automap_active: bool,
    ) -> (Option<MenuCommand>, bool) {
        // Conservatively treat every delivered menu key event as a visible
        // change; the paused-frame cache may redraw on the next frame.
        self.mark_draw_dirty();
        // 0. Active numeric editor (FPS Limit) intercepts every key so digits
        // do not trigger option alpha shortcuts or menu navigation.
        if self.fps_editor.is_some() {
            return (self.handle_fps_editor_key(key), true);
        }

        // 0b. Active save-description editor intercepts every key.
        if self.save_editor.is_some() {
            return (self.handle_save_editor_key(key), true);
        }

        // 1. Active modal message takes priority
        if self.message_text.is_some() {
            if self.message_needs_input
                && !matches!(
                    key,
                    Key::Space
                        | Key::Escape
                        | Key::Char('y')
                        | Key::Char('Y')
                        | Key::Char('n')
                        | Key::Char('N')
                )
            {
                // Boom `M_Responder` returns false for other keys while a
                // `messageNeedsInput` prompt is waiting.
                return (None, false);
            }
            let action = self.message_action;
            self.active = self.message_last_active;
            self.message_text = None;
            self.message_action = PromptAction::None;

            let accepted = matches!(key, Key::Char('y') | Key::Char('Y'));
            self.active = false;

            if accepted {
                match action {
                    PromptAction::Nightmare => {
                        return (
                            Some(MenuCommand::NewGame {
                                skill: 4,
                                episode: self.selected_episode,
                                map: 1,
                            }),
                            true,
                        );
                    }
                    PromptAction::EndGame => {
                        self.save_last_on();
                        return (Some(MenuCommand::EndGame), true);
                    }
                    PromptAction::Quit => return (Some(MenuCommand::Quit), true),
                    PromptAction::OverwriteSave => {
                        if let Some(pending) = self.pending_prompt_save.take() {
                            self.pending_prompt_load_slot = None;
                            return (
                                self.emit_save(pending.slot, pending.description, pending.quick),
                                true,
                            );
                        }
                    }
                    PromptAction::QuickSave => {
                        if let Some(pending) = self.pending_prompt_save.take() {
                            self.pending_prompt_load_slot = None;
                            self.pending_sound = Some(doom_sim::sound::SfxId::Swtchx);
                            return (
                                self.emit_save(pending.slot, pending.description, true),
                                true,
                            );
                        }
                    }
                    PromptAction::QuickLoad => {
                        self.pending_prompt_save = None;
                        if let Some(slot) = self.pending_prompt_load_slot.take() {
                            self.pending_sound = Some(doom_sim::sound::SfxId::Swtchx);
                            return (Some(MenuCommand::QuickLoad { slot }), true);
                        }
                    }
                    PromptAction::None => {}
                }
            } else {
                // Declining an overwrite confirmation returns to the Save
                // page with the description editor still open on that slot.
                if action == PromptAction::OverwriteSave {
                    if let Some(pending) = self.pending_prompt_save.take() {
                        if let Some(editor) = pending.editor {
                            self.active = true;
                            self.page = MenuPage::Save;
                            self.item_on = editor.slot;
                            self.save_editor = Some(editor);
                        }
                    }
                } else {
                    self.pending_prompt_save = None;
                }
                self.pending_prompt_load_slot = None;
            }
            return (None, true);
        }

        // 1b. Active key-binding capture (Keyboard submenu) swallows all keys.
        if self.key_capture.is_some() {
            if key == Key::Escape {
                self.key_capture = None;
                self.pending_sound = Some(doom_sim::sound::SfxId::Swtchx);
                return (None, true);
            }
            if is_reserved_key(key) {
                return (None, true);
            }
            let Some(code) = platform_key_to_doom_code(key) else {
                return (None, true);
            };
            let field = self.key_capture.take().unwrap();
            self.set_key_binding(field, code);
            self.pending_sound = Some(doom_sim::sound::SfxId::Swtchn);
            return (Some(MenuCommand::SettingsChanged), true);
        }

        // 2. When menu is closed: F-key shortcuts & Escape to open
        if !self.active {
            // Boom `M_Responder`: zoom keys fall through to `AM_Responder`
            // while the automap is active.
            if automap_active && matches!(key, Key::Minus | Key::Equals) {
                return (None, false);
            }
            let menu_key = matches!(
                key,
                Key::Escape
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
            );
            match key {
                Key::Escape => {
                    self.start_control_panel();
                }
                Key::Minus => {
                    if self.screen_size > 0 {
                        self.screen_size -= 1;
                        self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                        return (Some(MenuCommand::SettingsChanged), true);
                    }
                }
                Key::Equals => {
                    if self.screen_size < 8 {
                        self.screen_size += 1;
                        self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                        return (Some(MenuCommand::SettingsChanged), true);
                    }
                }
                Key::F1 => {
                    self.start_control_panel();
                    self.setup_next_menu(MenuPage::ReadThis1);
                }
                Key::F2 => {
                    self.start_control_panel();
                    if !in_game {
                        let msg = self.deh.string_text("SAVEDEAD");
                        self.start_message(msg, PromptAction::None, false);
                    } else if netgame {
                        self.start_message(SAVENET_MSG.to_string(), PromptAction::None, false);
                    } else if in_level {
                        self.setup_next_menu_at(MenuPage::Save, 0);
                    }
                }
                Key::F3 => {
                    self.start_control_panel();
                    if netgame {
                        self.start_message(LOADNET_MSG.to_string(), PromptAction::None, false);
                    } else {
                        self.setup_next_menu_at(MenuPage::Load, 0);
                    }
                }
                Key::F4 => {
                    self.start_control_panel();
                    self.setup_next_menu(MenuPage::Sound);
                }
                // F5 detail toggle removed: high graphic detail is always used.
                Key::F5 => {}
                Key::F6 => {
                    self.pending_sound = Some(doom_sim::sound::SfxId::Swtchn);
                    return (self.quick_save(in_game, in_level, netgame), true);
                }
                Key::F7 => {
                    if in_game {
                        let msg = self.deh.string_text("ENDGAME");
                        self.start_message(msg, PromptAction::EndGame, true);
                    }
                }
                Key::F8 => {
                    self.toggle_messages();
                    return (Some(MenuCommand::SettingsChanged), true);
                }
                Key::F9 => {
                    self.pending_sound = Some(doom_sim::sound::SfxId::Swtchn);
                    return (self.quick_load(netgame), true);
                }
                Key::F10 => {
                    self.prompt_quit(gametic);
                }
                Key::F11 => {
                    self.usegamma = (self.usegamma + 1) % super::NUM_GAMMA_LEVELS;
                    let key = format!("GAMMALVL{}", self.usegamma.min(4));
                    let msg = self.deh.string_text(&key);
                    self.pending_hud_message = Some((msg, true));
                    return (Some(MenuCommand::SettingsChanged), true);
                }
                _ => {}
            }
            // Unrecognized keys pass through to `G_Responder` in Boom.
            return (None, menu_key);
        }

        // 3. Menu is active: navigation & activation
        let items = self.page_items();
        let num_items = items.len();
        if num_items == 0 {
            return (None, false);
        }

        let navigation_key = matches!(
            key,
            Key::Down | Key::Up | Key::Left | Key::Right | Key::Enter | Key::Escape | Key::Backspace
        );
        match key {
            Key::Down => {
                let mut tries = 0;
                loop {
                    self.item_on = (self.item_on + 1) % num_items;
                    tries += 1;
                    if items[self.item_on].status >= 1 || tries >= num_items {
                        break;
                    }
                }
                self.pending_sound = Some(doom_sim::sound::SfxId::Pstop);
            }
            Key::Up => {
                let mut tries = 0;
                loop {
                    self.item_on = if self.item_on == 0 {
                        num_items - 1
                    } else {
                        self.item_on - 1
                    };
                    tries += 1;
                    if items[self.item_on].status >= 1 || tries >= num_items {
                        break;
                    }
                }
                self.pending_sound = Some(doom_sim::sound::SfxId::Pstop);
            }
            Key::Left => {
                if items[self.item_on].status >= 1 {
                    if let Some(field) = self.current_option_field() {
                        if self.adjust_option(field, 0) {
                            self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                            return (Some(MenuCommand::SettingsChanged), true);
                        }
                    }
                }
            }
            Key::Right => {
                if items[self.item_on].status >= 1 {
                    if let Some(field) = self.current_option_field() {
                        if self.adjust_option(field, 1) {
                            self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                            return (Some(MenuCommand::SettingsChanged), true);
                        }
                    }
                }
            }
            Key::Enter => {
                if items[self.item_on].status >= 1 {
                    if self.current_option_field().is_some() {
                        return (self.activate_option(in_game), true);
                    }
                    if items[self.item_on].status == 2 {
                        // Legacy slider page (none currently) keeps its old behavior.
                        self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                    } else {
                        self.pending_sound = Some(doom_sim::sound::SfxId::Pistol);
                        return (
                            self.activate_item(in_game, in_level, netgame, gametic),
                            true,
                        );
                    }
                }
            }
            Key::Escape => {
                self.save_last_on();
                self.clear_menus();
                self.pending_sound = Some(doom_sim::sound::SfxId::Swtchx);
            }
            Key::Backspace => {
                if let Some(prev) = self.prev_menu() {
                    self.setup_next_menu(prev);
                    self.pending_sound = Some(doom_sim::sound::SfxId::Swtchn);
                }
            }
            Key::Char(ch) => {
                for i in (self.item_on + 1)..num_items {
                    if items[i].alpha_key == ch && items[i].status >= 1 {
                        self.item_on = i;
                        return (None, true);
                    }
                }
                for i in 0..=self.item_on {
                    if items[i].alpha_key == ch && items[i].status >= 1 {
                        self.item_on = i;
                        return (None, true);
                    }
                }
            }
            _ => {}
        }
        (None, navigation_key)
    }

    /// Vanilla `M_Responder` (`m_menu.c:1349`).
    pub fn handle_key(
        &mut self,
        key: Key,
        in_game: bool,
        in_level: bool,
        netgame: bool,
        gametic: i32,
    ) -> Option<MenuCommand> {
        self.handle_key_with_consumed(key, in_game, in_level, netgame, gametic, false)
            .0
    }

    fn current_option_field(&self) -> Option<OptionField> {
        option_entries(self.page)?
            .get(self.item_on)
            .map(|e| e.field)
    }

    fn set_key_binding(&mut self, field: OptionField, code: i32) {
        match field {
            OptionField::KeyUp => self.key_up = code,
            OptionField::KeyDown => self.key_down = code,
            OptionField::KeyLeft => self.key_left = code,
            OptionField::KeyRight => self.key_right = code,
            OptionField::KeyStrafeLeft => self.key_strafeleft = code,
            OptionField::KeyStrafeRight => self.key_straferight = code,
            OptionField::KeyFire => self.key_fire = code,
            OptionField::KeyUse => self.key_use = code,
            OptionField::KeyStrafe => self.key_strafe = code,
            OptionField::KeySpeed => self.key_speed = code,
            _ => {}
        }
    }

    fn option_value(&self, field: OptionField) -> String {
        match field {
            OptionField::WindowMode => match self.window_mode {
                WindowMode::Windowed => "Windowed".to_string(),
                WindowMode::BorderlessFullscreen => "Fullscreen".to_string(),
            },
            OptionField::Widescreen => {
                if self.widescreen { "ON" } else { "OFF" }.to_string()
            }
            OptionField::Resolution => {
                if self.window_mode == WindowMode::BorderlessFullscreen {
                    "WINDOWED ONLY".to_string()
                } else if self.resolution_width == 0 || self.resolution_height == 0 {
                    let aspect = self.aspect_reference();
                    let (w, h) = resolve_window_size(
                        self.widescreen,
                        0,
                        0,
                        self.display_area.0,
                        self.display_area.1,
                        aspect.0,
                        aspect.1,
                    );
                    format!("AUTO ({}X{})", w, h)
                } else {
                    format!("{}X{}", self.resolution_width, self.resolution_height)
                }
            }
            OptionField::ResolutionScale => {
                format!("{}%", normalize_resolution_scale(self.resolution_scale))
            }
            OptionField::PixelScaling => self.pixel_scaling.label().to_string(),
            OptionField::Vsync => if self.vsync { "ON" } else { "OFF" }.to_string(),
            OptionField::DynamicResolution => {
                if self.dynamic_resolution { "ON" } else { "OFF" }.to_string()
            }
            OptionField::ScreenSize => format!("{}", self.screen_size),
            OptionField::Gamma => format!("{}", self.usegamma),
            OptionField::Messages => if self.show_messages { "ON" } else { "OFF" }.to_string(),
            OptionField::UncappedFps => {
                if self.uncapped_fps { "ON" } else { "OFF" }.to_string()
            }
            OptionField::FpsLimit => {
                if let Some(editor) = &self.fps_editor {
                    format!("{}_", editor.text)
                } else if !self.uncapped_fps {
                    "N/A".to_string()
                } else {
                    format!("{}", crate::timing::clamp_fps_limit(self.fps_limit))
                }
            }
            OptionField::ShowFps => if self.show_fps { "ON" } else { "OFF" }.to_string(),
            OptionField::AnisoFlats => {
                if self.aniso_flats { "ON" } else { "OFF" }.to_string()
            }
            OptionField::SkyProjection => self.sky_projection.label().to_string(),
            OptionField::LightingMode => self.lighting_mode.label().to_string(),
            OptionField::Brightmaps => if self.brightmaps { "ON" } else { "OFF" }.to_string(),
            OptionField::StretchSky => if self.stretch_sky { "ON" } else { "OFF" }.to_string(),
            OptionField::AlwaysRun => if self.always_run { "ON" } else { "OFF" }.to_string(),
            OptionField::SfxVolume => format!("{}", self.sfx_volume),
            OptionField::MusicVolume => format!("{}", self.music_volume),
            OptionField::SoundChannels => format!("{}", self.snd_channels),
            OptionField::KeyUp => doom_key_name(self.key_up),
            OptionField::KeyDown => doom_key_name(self.key_down),
            OptionField::KeyLeft => doom_key_name(self.key_left),
            OptionField::KeyRight => doom_key_name(self.key_right),
            OptionField::KeyStrafeLeft => doom_key_name(self.key_strafeleft),
            OptionField::KeyStrafeRight => doom_key_name(self.key_straferight),
            OptionField::KeyFire => doom_key_name(self.key_fire),
            OptionField::KeyUse => doom_key_name(self.key_use),
            OptionField::KeyStrafe => doom_key_name(self.key_strafe),
            OptionField::KeySpeed => doom_key_name(self.key_speed),
            OptionField::UseMouse => if self.use_mouse { "ON" } else { "OFF" }.to_string(),
            OptionField::MouseSensitivity => format!("{}", self.mouse_sensitivity),
            OptionField::MouseFire => mouse_button_name(self.mouseb_fire),
            OptionField::MouseStrafe => mouse_button_name(self.mouseb_strafe),
            OptionField::MouseForward => mouse_button_name(self.mouseb_forward),
            OptionField::VerticalMouse => {
                if self.vertical_mouse { "ON" } else { "OFF" }.to_string()
            }
            OptionField::UseJoystick => if self.use_joystick { "ON" } else { "OFF" }.to_string(),
            OptionField::JoyFire => joystick_button_name(self.joyb_fire),
            OptionField::JoyStrafe => joystick_button_name(self.joyb_strafe),
            OptionField::JoySpeed => joystick_button_name(self.joyb_speed),
            OptionField::JoyUse => joystick_button_name(self.joyb_use),
            OptionField::OpenDisplay
            | OptionField::OpenRendering
            | OptionField::OpenGameplay
            | OptionField::OpenSound
            | OptionField::OpenKeyboard
            | OptionField::OpenMouse
            | OptionField::OpenJoystick
            | OptionField::EndGame => String::new(),
        }
    }

    fn step_u8(value: &mut u8, min: u8, max: u8, dir: u8) -> bool {
        let next = if dir == 0 {
            value.saturating_sub(1).max(min)
        } else {
            value.saturating_add(1).min(max)
        };
        let changed = next != *value;
        *value = next;
        changed
    }

    fn step_i32(value: &mut i32, min: i32, max: i32, dir: u8) -> bool {
        let next = if dir == 0 {
            (*value - 1).max(min)
        } else {
            (*value + 1).min(max)
        };
        let changed = next != *value;
        *value = next;
        changed
    }

    fn adjust_option(&mut self, field: OptionField, dir: u8) -> bool {
        match field {
            OptionField::WindowMode => {
                let next = match self.window_mode {
                    WindowMode::Windowed => WindowMode::BorderlessFullscreen,
                    WindowMode::BorderlessFullscreen => WindowMode::Windowed,
                };
                let changed = next != self.window_mode;
                self.window_mode = next;
                changed
            }
            OptionField::Widescreen => {
                self.widescreen = !self.widescreen;
                self.clear_resolution_if_invalid();
                true
            }
            OptionField::Resolution => {
                if self.window_mode == WindowMode::BorderlessFullscreen {
                    return false;
                }
                let entries = self.resolution_choice_entries();
                if entries.is_empty() {
                    return false;
                }
                let current = self.resolution_choice_index();
                let next = if dir == 0 {
                    (current + entries.len() - 1) % entries.len()
                } else {
                    (current + 1) % entries.len()
                };
                if next == current {
                    return false;
                }
                let (w, h) = entries[next];
                self.resolution_width = w;
                self.resolution_height = h;
                true
            }
            OptionField::ResolutionScale => {
                let current = normalize_resolution_scale(self.resolution_scale);
                let idx = RESOLUTION_SCALE_PRESETS
                    .iter()
                    .position(|&p| p == current)
                    .unwrap_or(0);
                let len = RESOLUTION_SCALE_PRESETS.len();
                let next_idx = if dir == 0 {
                    (idx + len - 1) % len
                } else {
                    (idx + 1) % len
                };
                let next = RESOLUTION_SCALE_PRESETS[next_idx];
                let changed = next != self.resolution_scale;
                self.resolution_scale = next;
                changed
            }
            OptionField::PixelScaling => {
                let next = match self.pixel_scaling {
                    PixelScaling::Nearest => PixelScaling::Smooth,
                    PixelScaling::Smooth => PixelScaling::Nearest,
                };
                let changed = next != self.pixel_scaling;
                self.pixel_scaling = next;
                changed
            }
            OptionField::Vsync => {
                self.vsync = !self.vsync;
                self.vsync_manual = true;
                true
            }
            OptionField::DynamicResolution => {
                self.dynamic_resolution = !self.dynamic_resolution;
                true
            }
            OptionField::ScreenSize => {
                Self::step_u8(&mut self.screen_size, 0, 8, dir)
            }
            OptionField::Gamma => {
                let min = 0;
                let max = (super::NUM_GAMMA_LEVELS - 1) as usize;
                let next = if dir == 0 {
                    self.usegamma.saturating_sub(1).max(min)
                } else {
                    (self.usegamma + 1).min(max)
                };
                let changed = next != self.usegamma;
                self.usegamma = next;
                changed
            }
            OptionField::Messages => {
                self.toggle_messages();
                true
            }
            OptionField::UncappedFps => {
                self.uncapped_fps = !self.uncapped_fps;
                if !self.uncapped_fps {
                    // Cancel any in-progress numeric edit when the control is
                    // disabled; the configured number is retained.
                    self.fps_editor = None;
                }
                true
            }
            OptionField::FpsLimit => {
                if !self.uncapped_fps {
                    return false;
                }
                Self::step_i32(
                    &mut self.fps_limit,
                    crate::timing::FPS_LIMIT_MIN,
                    crate::timing::FPS_LIMIT_MAX,
                    dir,
                )
            }
            OptionField::ShowFps => {
                self.show_fps = !self.show_fps;
                true
            }
            OptionField::AnisoFlats => {
                self.aniso_flats = !self.aniso_flats;
                true
            }
            OptionField::SkyProjection => {
                let current = self.sky_projection.as_i32() - 1;
                let next = if dir == 0 {
                    (current + 2) % 3
                } else {
                    (current + 1) % 3
                };
                let next = SkyProjection::from_i32(next + 1);
                let changed = next != self.sky_projection;
                self.sky_projection = next;
                changed
            }
            OptionField::LightingMode => {
                let current = self.lighting_mode.as_i32();
                let next = if dir == 0 {
                    (current + 3) % 4
                } else {
                    (current + 1) % 4
                };
                let next = LightingMode::from_i32(next);
                let changed = next != self.lighting_mode;
                self.lighting_mode = next;
                changed
            }
            OptionField::Brightmaps => {
                self.brightmaps = !self.brightmaps;
                true
            }
            OptionField::StretchSky => {
                self.stretch_sky = !self.stretch_sky;
                true
            }
            OptionField::AlwaysRun => {
                self.always_run = !self.always_run;
                true
            }
            OptionField::SfxVolume => {
                let changed = Self::step_u8(&mut self.sfx_volume, 0, 15, dir);
                if changed {
                    self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                }
                changed
            }
            OptionField::MusicVolume => Self::step_u8(&mut self.music_volume, 0, 15, dir),
            OptionField::SoundChannels => Self::step_u8(&mut self.snd_channels, 1, 8, dir),
            OptionField::UseMouse => {
                self.use_mouse = !self.use_mouse;
                true
            }
            OptionField::MouseSensitivity => {
                Self::step_u8(&mut self.mouse_sensitivity, 0, 9, dir)
            }
            OptionField::MouseFire => Self::step_i32(&mut self.mouseb_fire, -1, 2, dir),
            OptionField::MouseStrafe => Self::step_i32(&mut self.mouseb_strafe, -1, 2, dir),
            OptionField::MouseForward => Self::step_i32(&mut self.mouseb_forward, -1, 2, dir),
            OptionField::VerticalMouse => {
                self.vertical_mouse = !self.vertical_mouse;
                true
            }
            OptionField::UseJoystick => {
                self.use_joystick = !self.use_joystick;
                true
            }
            OptionField::JoyFire | OptionField::JoyStrafe | OptionField::JoyUse => {
                let field_val = match field {
                    OptionField::JoyFire => &mut self.joyb_fire,
                    OptionField::JoyStrafe => &mut self.joyb_strafe,
                    OptionField::JoyUse => &mut self.joyb_use,
                    _ => unreachable!(),
                };
                Self::step_i32(field_val, -1, 15, dir)
            }
            OptionField::JoySpeed => Self::step_i32(&mut self.joyb_speed, -1, 29, dir),
            OptionField::OpenDisplay
            | OptionField::OpenRendering
            | OptionField::OpenGameplay
            | OptionField::OpenSound
            | OptionField::OpenKeyboard
            | OptionField::OpenMouse
            | OptionField::OpenJoystick
            | OptionField::EndGame
            | OptionField::KeyUp
            | OptionField::KeyDown
            | OptionField::KeyLeft
            | OptionField::KeyRight
            | OptionField::KeyStrafeLeft
            | OptionField::KeyStrafeRight
            | OptionField::KeyFire
            | OptionField::KeyUse
            | OptionField::KeyStrafe
            | OptionField::KeySpeed => false,
        }
    }

    fn activate_option(&mut self, in_game: bool) -> Option<MenuCommand> {
        let field = self.current_option_field()?;
        match field {
            OptionField::OpenDisplay => {
                self.setup_next_menu(MenuPage::Display);
                self.pending_sound = Some(doom_sim::sound::SfxId::Pistol);
                None
            }
            OptionField::OpenRendering => {
                self.setup_next_menu(MenuPage::Rendering);
                self.pending_sound = Some(doom_sim::sound::SfxId::Pistol);
                None
            }
            OptionField::OpenGameplay => {
                self.setup_next_menu(MenuPage::Gameplay);
                self.pending_sound = Some(doom_sim::sound::SfxId::Pistol);
                None
            }
            OptionField::OpenSound => {
                self.setup_next_menu(MenuPage::Sound);
                self.pending_sound = Some(doom_sim::sound::SfxId::Pistol);
                None
            }
            OptionField::OpenKeyboard => {
                self.setup_next_menu(MenuPage::Keyboard);
                self.pending_sound = Some(doom_sim::sound::SfxId::Pistol);
                None
            }
            OptionField::OpenMouse => {
                self.setup_next_menu(MenuPage::Mouse);
                self.pending_sound = Some(doom_sim::sound::SfxId::Pistol);
                None
            }
            OptionField::OpenJoystick => {
                self.setup_next_menu(MenuPage::Joystick);
                self.pending_sound = Some(doom_sim::sound::SfxId::Pistol);
                None
            }
            OptionField::EndGame => {
                if in_game {
                    let msg = self.deh.string_text("ENDGAME");
                    self.start_message(msg, PromptAction::EndGame, true);
                } else {
                    self.pending_sound = Some(doom_sim::sound::SfxId::Oof);
                }
                None
            }
            OptionField::FpsLimit => {
                if self.uncapped_fps {
                    self.fps_editor = Some(FpsEditor {
                        old_value: self.fps_limit,
                        text: format!("{}", crate::timing::clamp_fps_limit(self.fps_limit)),
                    });
                    self.pending_sound = Some(doom_sim::sound::SfxId::Swtchn);
                }
                None
            }
            OptionField::KeyUp
            | OptionField::KeyDown
            | OptionField::KeyLeft
            | OptionField::KeyRight
            | OptionField::KeyStrafeLeft
            | OptionField::KeyStrafeRight
            | OptionField::KeyFire
            | OptionField::KeyUse
            | OptionField::KeyStrafe
            | OptionField::KeySpeed => {
                self.key_capture = Some(field);
                self.pending_sound = Some(doom_sim::sound::SfxId::Swtchn);
                None
            }
            _ => {
                if self.adjust_option(field, 1) {
                    self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                    Some(MenuCommand::SettingsChanged)
                } else {
                    None
                }
            }
        }
    }

    fn prompt_quit(&mut self, gametic: i32) {
        let count = QUIT_MESSAGE_COUNT.saturating_sub(1).max(1);
        let idx = ((gametic.unsigned_abs() as usize) % count) + 1;
        let key = if idx == 0 {
            "QUITMSG".to_string()
        } else {
            format!("QUITMSG{}", idx.min(QUIT_MESSAGE_COUNT - 1))
        };
        let msg = format!("{}\n\n{}", self.deh.string_text(&key), self.deh.string_text("DOSY"));
        self.start_message(msg, PromptAction::Quit, true);
    }

    fn activate_item(
        &mut self,
        in_game: bool,
        in_level: bool,
        netgame: bool,
        gametic: i32,
    ) -> Option<MenuCommand> {
        match self.page {
            MenuPage::Main => match self.item_on {
                0 => {
                    // New Game
                    if self.mode == GameMode::Commercial {
                        self.setup_next_menu(MenuPage::NewGame);
                    } else {
                        self.setup_next_menu(MenuPage::Episode);
                    }
                }
                1 => self.setup_next_menu(MenuPage::Options),
                2 => {
                    if netgame {
                        self.start_message(LOADNET_MSG.to_string(), PromptAction::None, false);
                    } else {
                        self.setup_next_menu(MenuPage::Load);
                    }
                }
                3 => {
                    if !in_game {
                        let msg = self.deh.string_text("SAVEDEAD");
                        self.start_message(msg, PromptAction::None, false);
                    } else if netgame {
                        self.start_message(SAVENET_MSG.to_string(), PromptAction::None, false);
                    } else if in_level {
                        self.setup_next_menu(MenuPage::Save);
                    }
                }
                4 => {
                    if self.mode == GameMode::Commercial {
                        self.prompt_quit(gametic);
                    } else {
                        self.setup_next_menu(MenuPage::ReadThis1);
                    }
                }
                5 => self.prompt_quit(gametic),
                _ => {}
            },
            MenuPage::Episode => {
                self.selected_episode = (self.item_on as u8) + 1;
                self.setup_next_menu(MenuPage::NewGame);
            }
            MenuPage::NewGame => {
                let skill = self.item_on as u8;
                if self.boom_menu {
                    // Boom `M_Responder` (`M_MENU.C:4641-4642`) updates
                    // `defaultskill` as soon as NewDef is entered, including
                    // the Nightmare prompt before its confirmation.
                    self.default_skill = i32::from(skill) + 1;
                }
                if skill == 4 {
                    let msg = self.deh.string_text("NIGHTMARE");
                    self.start_message(msg, PromptAction::Nightmare, true);
                } else {
                    self.save_last_on();
                    self.clear_menus();
                    return Some(MenuCommand::NewGame {
                        skill,
                        episode: self.selected_episode,
                        map: 1,
                    });
                }
            }
            // Options submenus dispatch through `activate_option`.
            MenuPage::Options
            | MenuPage::Display
            | MenuPage::Rendering
            | MenuPage::Gameplay
            | MenuPage::Sound
            | MenuPage::Keyboard
            | MenuPage::Mouse
            | MenuPage::Joystick => {}
            MenuPage::ReadThis1 => {
                if self.mode == GameMode::Commercial {
                    self.setup_next_menu(MenuPage::Main);
                } else {
                    self.setup_next_menu(MenuPage::ReadThis2);
                }
            }
            MenuPage::ReadThis2 => {
                self.setup_next_menu(MenuPage::Main);
            }
            MenuPage::Load => {
                let slot = self.item_on as u8;
                if (slot as usize) < SAVE_SLOT_COUNT && self.slot_is_loadable(slot as usize) {
                    self.save_last_on();
                    self.clear_menus();
                    return Some(MenuCommand::LoadGame { slot });
                }
            }
            MenuPage::Save => {
                let slot = self.item_on as usize;
                if slot < SAVE_SLOT_COUNT {
                    self.begin_save_edit(slot);
                }
            }
        }
        None
    }

    /// Draw `TITLEPIC` for `GameState::DemoScreen`.
    pub fn draw_title(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256]) {
        // Title is a 4:3 screen: clear the full target so bars stay black.
        fb.clear(pal_u32, 0);
        if let Some(p) = self.patches.get("TITLEPIC") {
            fb.draw_patch(pal_u32, 0, 0, p);
        }
    }

    fn draw_patch(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], x: i32, y: i32, name: &str) {
        if let Some(p) = self.patches.get(name) {
            fb.draw_patch(pal_u32, x, y, p);
        }
    }

    /// Visible item range for a scrolling option page. Lists shorter than
    /// `OPTION_VISIBLE_ROWS` show every row; longer lists keep the selected row
    /// inside a fixed-height window centered as far as the list bounds allow.
    fn option_scroll_window(item_on: usize, total: usize) -> (usize, usize) {
        if total <= OPTION_VISIBLE_ROWS {
            return (0, total);
        }
        let max_start = total - OPTION_VISIBLE_ROWS;
        let start = item_on
            .saturating_sub(OPTION_VISIBLE_ROWS / 2)
            .min(max_start);
        (start, start + OPTION_VISIBLE_ROWS)
    }

    /// Common left-aligned control column for all rows of the current menu,
    /// determined by that menu's longest label.
    fn option_control_x(&self, ox: i32, entries: &[OptionEntry]) -> i32 {
        let longest = entries
            .iter()
            .map(|e| self.string_width(e.label))
            .max()
            .unwrap_or(0);
        ox + longest + OPTION_CONTROL_GAP
    }

    /// Shared slider length (in `M_THERMM` cells) for every slider in a menu,
    /// sized to fit the left-aligned control column inside the right margin.
    fn page_slider_cells(&self, control_x: i32) -> i32 {
        let avail = VIRTUAL_WIDTH as i32 - OPTION_RIGHT_MARGIN - control_x;
        ((avail - 16) / 8).clamp(1, MAX_SLIDER_CELLS)
    }

    /// Slider fields render as Vanilla thermometer bars instead of plain text.
    /// All sliders in the same menu use the same `cells` length; the value is
    /// normalized onto the 0..=(cells - 1) thermometer dot range.
    fn slider_thermo(&self, field: OptionField, cells: i32) -> Option<(i32, i32)> {
        let (value, max) = match field {
            OptionField::ScreenSize => (self.screen_size as i32, 8),
            OptionField::Gamma => (self.usegamma as i32, 4),
            OptionField::SfxVolume => (self.sfx_volume as i32, 15),
            OptionField::MusicVolume => (self.music_volume as i32, 15),
            OptionField::SoundChannels => (self.snd_channels.saturating_sub(1) as i32, 7),
            OptionField::MouseSensitivity => (self.mouse_sensitivity as i32, 9),
            _ => return None,
        };
        let cells = cells.max(1);
        let dot = if max <= 0 {
            0
        } else {
            ((value.clamp(0, max) * (cells - 1) + max / 2) / max).clamp(0, cells - 1)
        };
        Some((cells, dot))
    }

    fn draw_thermo(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        x: i32,
        y: i32,
        width: i32,
        dot: i32,
    ) {
        let mut xx = x;
        self.draw_patch(fb, pal_u32, xx, y, "M_THERML");
        xx += 8;
        for _ in 0..width {
            self.draw_patch(fb, pal_u32, xx, y, "M_THERMM");
            xx += 8;
        }
        self.draw_patch(fb, pal_u32, xx, y, "M_THERMR");
        self.draw_patch(fb, pal_u32, (x + 8) + dot * 8, y, "M_THERMO");
    }

    fn is_slider_field(field: OptionField) -> bool {
        matches!(
            field,
            OptionField::ScreenSize
                | OptionField::Gamma
                | OptionField::SfxVolume
                | OptionField::MusicVolume
                | OptionField::SoundChannels
                | OptionField::MouseSensitivity
        )
    }

    fn draw_save_load_border(
        &self,
        fb: &mut Framebuffer,
        pal_u32: &[u32; 256],
        mut x: i32,
        y: i32,
    ) {
        self.draw_patch(fb, pal_u32, x - 8, y + 7, "M_LSLEFT");
        for _ in 0..24 {
            self.draw_patch(fb, pal_u32, x, y + 7, "M_LSCNTR");
            x += 8;
        }
        self.draw_patch(fb, pal_u32, x, y + 7, "M_LSRGHT");
    }

    fn font_char_width(&self, ch: u8) -> i32 {
        let up = ch.to_ascii_uppercase();
        if up < HU_FONTSTART || up > HU_FONTEND {
            return 4;
        }
        let idx = (up - HU_FONTSTART) as usize;
        if let Some(p) = &self.hu_font[idx] {
            if p.len() >= 2 {
                return i16::from_le_bytes([p[0], p[1]]) as i32;
            }
        }
        4
    }

    fn font_line_height(&self) -> i32 {
        if let Some(p) = &self.hu_font[0] {
            if p.len() >= 4 {
                return i16::from_le_bytes([p[2], p[3]]) as i32;
            }
        }
        8
    }

    fn string_width(&self, s: &str) -> i32 {
        s.bytes().map(|b| self.font_char_width(b)).sum()
    }

    fn string_height(&self, s: &str) -> i32 {
        let h = self.font_line_height();
        let lines = s.bytes().filter(|&b| b == b'\n').count() as i32 + 1;
        lines * h
    }

    fn write_text(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256], x: i32, y: i32, s: &str) {
        let mut cx = x;
        let mut cy = y;
        for b in s.bytes() {
            if b == b'\n' {
                cx = x;
                cy += 12;
                continue;
            }
            let up = b.to_ascii_uppercase();
            if up < HU_FONTSTART || up > HU_FONTEND {
                cx += 4;
                continue;
            }
            let idx = (up - HU_FONTSTART) as usize;
            if let Some(p) = &self.hu_font[idx] {
                let w = if p.len() >= 2 {
                    i16::from_le_bytes([p[0], p[1]]) as i32
                } else {
                    4
                };
                if cx + w > VIRTUAL_WIDTH as i32 {
                    break;
                }
                fb.draw_patch(pal_u32, cx, cy, p);
                cx += w;
            } else {
                cx += 4;
            }
        }
    }

    /// Vanilla `M_Drawer` (`m_menu.c:1740`).
    pub fn draw(&self, fb: &mut Framebuffer, pal_u32: &[u32; 256]) {
        // 1. Centered modal message
        if let Some(msg) = &self.message_text {
            let line_h = self.font_line_height();
            let mut y = 100 - self.string_height(msg) / 2;
            for line in msg.split('\n') {
                let x = 160 - self.string_width(line) / 2;
                self.write_text(fb, pal_u32, x, y, line);
                y += line_h;
            }
            return;
        }

        if !self.active {
            return;
        }

        let (ox, oy) = self.page_origin();

        // 2. Page-specific header / widgets
        match self.page {
            MenuPage::Main => {
                self.draw_patch(fb, pal_u32, 94, 2, "M_DOOM");
            }
            MenuPage::Episode => {
                self.draw_patch(fb, pal_u32, 54, 38, "M_EPISOD");
            }
            MenuPage::NewGame => {
                self.draw_patch(fb, pal_u32, 96, 14, "M_NEWG");
                self.draw_patch(fb, pal_u32, 54, 38, "M_SKILL");
            }
            MenuPage::Options => {
                self.draw_patch(fb, pal_u32, 108, 15, "M_OPTTTL");
            }
            MenuPage::Display
            | MenuPage::Rendering
            | MenuPage::Gameplay
            | MenuPage::Sound
            | MenuPage::Keyboard
            | MenuPage::Mouse
            | MenuPage::Joystick => {
                let title = option_page_title(self.page);
                let x = 160 - self.string_width(title) / 2;
                self.write_text(fb, pal_u32, x, OPTION_HEADER_Y, title);
            }
            MenuPage::Load => {
                self.draw_patch(fb, pal_u32, 72, 28, "M_LOADG");
                for i in 0..SAVE_SLOT_COUNT {
                    let y = oy + LINE_HEIGHT * (i as i32);
                    self.draw_save_load_border(fb, pal_u32, ox, y);
                    self.write_text(fb, pal_u32, ox, y, &self.save_strings[i]);
                }
            }
            MenuPage::Save => {
                self.draw_patch(fb, pal_u32, 72, 28, "M_SAVEG");
                for i in 0..SAVE_SLOT_COUNT {
                    let y = oy + LINE_HEIGHT * (i as i32);
                    self.draw_save_load_border(fb, pal_u32, ox, y);
                    self.write_text(fb, pal_u32, ox, y, &self.save_strings[i]);
                }
                if let Some(editor) = &self.save_editor {
                    let x = ox + self.string_width(&self.save_strings[editor.slot]);
                    let y = oy + LINE_HEIGHT * (editor.slot as i32);
                    self.write_text(fb, pal_u32, x, y, "_");
                }
            }
            MenuPage::ReadThis1 => {
                if self.mode == GameMode::Commercial || !self.patches.contains_key("HELP1") {
                    self.draw_patch(fb, pal_u32, 0, 0, "HELP");
                } else {
                    self.draw_patch(fb, pal_u32, 0, 0, "HELP1");
                }
            }
            MenuPage::ReadThis2 => {
                if self.has_episode4 || !self.patches.contains_key("HELP2") {
                    self.draw_patch(fb, pal_u32, 0, 0, "CREDIT");
                } else {
                    self.draw_patch(fb, pal_u32, 0, 0, "HELP2");
                }
            }
        }

        // 3. Menu items (Vanilla image patches or text Options rows)
        let items = self.page_items();
        let entries = option_entries(self.page);
        let text_options = entries.is_some();
        let row_height = if text_options { OPTION_ROW_HEIGHT } else { LINE_HEIGHT };
        let control_x = entries
            .map(|e| self.option_control_x(ox, e))
            .unwrap_or(ox);
        let slider_cells = self.page_slider_cells(control_x);
        let (scroll_start, scroll_end) = if text_options {
            Self::option_scroll_window(self.item_on, items.len())
        } else {
            (0, items.len())
        };
        // Disabled entries use a dimmed/desaturated palette like Nugget's
        // `cr_dark` menu translation, while remaining visible in place.
        let disabled_pal = disabled_menu_palette(pal_u32);
        let mut y = oy;
        for (i, item) in items
            .iter()
            .enumerate()
            .skip(scroll_start)
            .take(scroll_end.saturating_sub(scroll_start))
        {
            let item_pal = if item.status == 0 {
                &disabled_pal
            } else {
                pal_u32
            };
            if let Some(entry) = entries.and_then(|e| e.get(i)) {
                let row_y = if text_options {
                    oy + (i - scroll_start) as i32 * row_height
                } else {
                    y
                };
                self.write_text(fb, item_pal, ox, row_y, entry.label);
                if Self::is_slider_field(entry.field) {
                    if let Some((width, dot)) = self.slider_thermo(entry.field, slider_cells) {
                        self.draw_thermo(fb, item_pal, control_x, row_y, width, dot);
                    }
                } else {
                    let value = if item.status == 0 && entry.field == OptionField::Resolution {
                        self.option_value(OptionField::Resolution)
                    } else {
                        self.option_value(entry.field)
                    };
                    if !value.is_empty() {
                        // Left-align every control in the menu-wide column
                        // computed from the longest label.
                        self.write_text(fb, item_pal, control_x, row_y, &value);
                    }
                }
            } else if !item.patch.is_empty() {
                self.draw_patch(fb, item_pal, ox, y, item.patch);
            }
            y += row_height;
        }
        if text_options && items.len() > OPTION_VISIBLE_ROWS {
            if scroll_start > 0 {
                self.write_text(fb, pal_u32, VIRTUAL_WIDTH as i32 - 12, oy - 10, "^");
            }
            if scroll_end < items.len() {
                self.write_text(
                    fb,
                    pal_u32,
                    VIRTUAL_WIDTH as i32 - 12,
                    oy + OPTION_VISIBLE_ROWS as i32 * row_height,
                    "V",
                );
            }
        }

        // 4. Animated skull cursor
        let skull = if self.which_skull == 0 {
            "M_SKULL1"
        } else {
            "M_SKULL2"
        };
        let cursor_row = if text_options {
            self.item_on.saturating_sub(scroll_start) as i32
        } else {
            self.item_on as i32
        };
        self.draw_patch(
            fb,
            pal_u32,
            ox + SKULL_X_OFF,
            oy - 5 + cursor_row * row_height,
            skull,
        );
    }
}

/// Dim and mostly desaturate a gamma-baked palette for disabled menu entries.
/// Nugget draws disabled rows with `cr_dark` (`COLORMAP` row 15); the menu
/// only receives packed RGB, so mix toward luma and darken to approximate it.
fn disabled_menu_palette(pal_u32: &[u32; 256]) -> [u32; 256] {
    std::array::from_fn(|i| {
        let color = pal_u32[i];
        let r = (color >> 16) & 0xFF;
        let g = (color >> 8) & 0xFF;
        let b = color & 0xFF;
        let luma = (r * 77 + g * 150 + b * 29) >> 8;
        let dim = |channel: u32| ((channel + 2 * luma) / 3) / 2;
        (dim(r) << 16) | (dim(g) << 8) | dim(b)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_menu() -> Menu {
        Menu::load(&WadStack::new(), GameMode::Doom1)
    }

    fn open_save_page(menu: &mut Menu) {
        assert!(menu.handle_key(Key::F2, true, true, false, 0).is_none());
        assert!(menu.take_slot_refresh_request());
    }

    fn type_text(menu: &mut Menu, text: &str) {
        for ch in text.chars() {
            let key = match ch {
                ' ' => Key::Space,
                '-' => Key::Minus,
                '=' => Key::Equals,
                _ => Key::Char(ch),
            };
            assert!(menu.handle_key(key, true, true, false, 0).is_none());
        }
    }

    #[test]
    fn editor_enforces_case_length_backspace_escape_and_nonempty() {
        let mut menu = test_menu();
        open_save_page(&mut menu);
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert!(menu.save_editor.is_some());

        // 24th character is rejected by the 23-byte limit; input is uppercased.
        type_text(&mut menu, &"a".repeat(25));
        assert_eq!(menu.save_strings[0], "A".repeat(23));

        assert!(menu.handle_key(Key::Backspace, true, true, false, 0).is_none());
        assert_eq!(menu.save_strings[0], "A".repeat(22));

        // Escape restores the previous slot label and exits edit mode.
        assert!(menu.handle_key(Key::Escape, true, true, false, 0).is_none());
        assert_eq!(menu.save_strings[0], EMPTY_SLOT);
        assert!(menu.save_editor.is_none());

        // Empty Enter exits edit mode without producing a save command.
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert!(menu.save_editor.is_some());
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert!(menu.save_editor.is_none());
        assert!(menu.active);
        assert_eq!(menu.page, MenuPage::Save);

        // Disallowed font characters are ignored; space and punctuation are accepted.
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        type_text(&mut menu, "a -=`{");
        assert_eq!(menu.save_strings[0], "A -=");

        let cmd = menu.handle_key(Key::Enter, true, true, false, 0);
        assert_eq!(
            cmd,
            Some(MenuCommand::SaveGame {
                slot: 0,
                description: "A -=".to_string(),
            })
        );
        assert!(!menu.is_active());
    }

    #[test]
    fn editor_enforces_176_pixel_width_before_insert() {
        let mut stack = WadStack::new();
        let mut patch = vec![0u8; 8];
        patch[..2].copy_from_slice(&10i16.to_le_bytes());
        patch[2..4].copy_from_slice(&8i16.to_le_bytes());
        // STCFN065 is 'A'.
        stack.add_single_lump("STCFN065", patch);
        let mut menu = Menu::load(&stack, GameMode::Doom1);
        open_save_page(&mut menu);
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());

        // 17 A's = 170 px (< 176), so an 18th A is accepted (180 px); the
        // 19th is rejected because the pre-insert width is no longer < 176.
        type_text(&mut menu, &"a".repeat(20));
        assert_eq!(menu.save_strings[0].len(), 18);
        assert_eq!(menu.string_width(&menu.save_strings[0]), 180);
    }

    #[test]
    fn occupied_slot_requires_overwrite_confirmation() {
        let mut menu = test_menu();
        open_save_page(&mut menu);
        let mut summaries: [SlotSummary; SAVE_SLOT_COUNT] =
            std::array::from_fn(|_| SlotSummary::default());
        summaries[0] = SlotSummary {
            exists: true,
            corrupt: false,
            description: "OLD SAVE".to_string(),
        };
        menu.set_slot_summaries(summaries);
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert_eq!(menu.save_strings[0], "OLD SAVE");
        type_text(&mut menu, "x");
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());

        let msg = menu.message_text.as_ref().expect("overwrite confirmation");
        assert!(msg.contains("OLD SAVE"));
        assert!(!msg.contains("OLD SAVEX"));

        // Declining returns to the editor with the typed text preserved.
        assert!(menu.handle_key(Key::Char('n'), true, true, false, 0).is_none());
        assert!(menu.message_text.is_none());
        assert!(menu.active);
        assert_eq!(menu.page, MenuPage::Save);
        assert_eq!(menu.save_strings[0], "OLD SAVEX");
        assert!(menu.save_editor.is_some());

        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        let cmd = menu.handle_key(Key::Char('y'), true, true, false, 0);
        assert_eq!(
            cmd,
            Some(MenuCommand::SaveGame {
                slot: 0,
                description: "OLD SAVEX".to_string(),
            })
        );
        assert!(!menu.is_active());
    }

    #[test]
    fn load_page_disables_missing_and_corrupt_slots() {
        let mut menu = test_menu();
        assert!(menu.handle_key(Key::F3, false, false, false, 0).is_none());
        assert!(menu.take_slot_refresh_request());
        let mut summaries: [SlotSummary; SAVE_SLOT_COUNT] =
            std::array::from_fn(|_| SlotSummary::default());
        summaries[0] = SlotSummary {
            exists: true,
            corrupt: true,
            description: String::new(),
        };
        summaries[2] = SlotSummary {
            exists: true,
            corrupt: false,
            description: "REAL SAVE".to_string(),
        };
        menu.set_slot_summaries(summaries);
        assert_eq!(menu.page, MenuPage::Load);
        assert_eq!(menu.item_on, 2);
        assert_eq!(menu.save_strings[0], CORRUPT_SLOT);
        assert_eq!(menu.save_strings[2], "REAL SAVE");
        let items = menu.page_items();
        assert_eq!(items[0].status, 0);
        assert_eq!(items[2].status, 1);

        // Disabled slots cannot be selected or activated.
        assert!(menu.handle_key(Key::Char('1'), false, false, false, 0).is_none());
        assert_eq!(menu.item_on, 2);
        let cmd = menu.handle_key(Key::Enter, false, false, false, 0);
        assert_eq!(cmd, Some(MenuCommand::LoadGame { slot: 2 }));
    }

    #[test]
    fn quicksave_slot_selection_and_quick_prompts() {
        let mut menu = test_menu();
        assert!(menu.handle_key(Key::F6, false, false, false, 0).is_none());
        assert_eq!(menu.take_sound(), Some(doom_sim::sound::SfxId::Oof));
        assert_eq!(menu.quick_save_slot, -1);

        // First F6 in-level opens the Save page and arms `quickSaveSlot = -2`.
        assert!(menu.handle_key(Key::F6, true, true, false, 0).is_none());
        assert!(menu.take_slot_refresh_request());
        assert!(menu.active);
        assert_eq!(menu.page, MenuPage::Save);
        assert_eq!(menu.quick_save_slot, -2);

        // Choose slot 2 and save via the normal description editor.
        assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
        assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
        assert_eq!(menu.item_on, 2);
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        type_text(&mut menu, "qs");
        let cmd = menu.handle_key(Key::Enter, true, true, false, 0);
        assert_eq!(
            cmd,
            Some(MenuCommand::SaveGame {
                slot: 2,
                description: "QS".to_string(),
            })
        );
        assert_eq!(menu.quick_save_slot, 2);

        // Simulate app refresh after the save.
        let mut summaries: [SlotSummary; SAVE_SLOT_COUNT] =
            std::array::from_fn(|_| SlotSummary::default());
        summaries[2] = SlotSummary {
            exists: true,
            corrupt: false,
            description: "QS".to_string(),
        };
        menu.set_slot_summaries(summaries);

        // Second F6 prompts; only 'y' emits QuickSave and plays swtchx.
        assert!(menu.handle_key(Key::F6, true, true, false, 0).is_none());
        let msg = menu.message_text.as_ref().expect("quicksave prompt");
        assert!(msg.contains("'QS'"));
        assert!(menu.handle_key(Key::Char('n'), true, true, false, 0).is_none());
        assert!(menu.message_text.is_none());

        assert!(menu.handle_key(Key::F6, true, true, false, 0).is_none());
        let cmd = menu.handle_key(Key::Char('y'), true, true, false, 0);
        assert_eq!(
            cmd,
            Some(MenuCommand::QuickSave {
                slot: 2,
                description: "QS".to_string(),
            })
        );
        assert_eq!(menu.take_sound(), Some(doom_sim::sound::SfxId::Swtchx));

        // F9 prompts for quickload and emits QuickLoad only on 'y'.
        assert!(menu.handle_key(Key::F9, true, true, false, 0).is_none());
        let msg = menu.message_text.as_ref().expect("quickload prompt");
        assert!(msg.contains("'QS'"));
        let cmd = menu.handle_key(Key::Char('y'), true, true, false, 0);
        assert_eq!(cmd, Some(MenuCommand::QuickLoad { slot: 2 }));
        assert_eq!(menu.take_sound(), Some(doom_sim::sound::SfxId::Swtchx));

        // No chosen slot yet -> QSAVESPOT message.
        let mut fresh = test_menu();
        assert!(fresh.handle_key(Key::F9, true, true, false, 0).is_none());
        assert!(fresh
            .message_text
            .as_ref()
            .is_some_and(|m| m.contains("haven't picked a quicksave slot")));
    }

    #[test]
    fn demo_playback_refuses_save_keys_and_main_menu_save() {
        // Demo playback is in-level (`in_level=true`) but not `usergame`
        // (`in_game=false`), matching the app's `usergame && !demo_playback`.
        let mut menu = test_menu();
        assert!(menu.handle_key(Key::F2, false, true, false, 0).is_none());
        assert!(menu
            .message_text
            .as_ref()
            .is_some_and(|m| m.contains("can't save if you aren't playing")));
        assert_ne!(menu.page, MenuPage::Save);
        assert!(menu.handle_key(Key::Space, false, true, false, 0).is_none());

        let mut menu = test_menu();
        assert!(menu.handle_key(Key::F6, false, true, false, 0).is_none());
        assert_eq!(menu.take_sound(), Some(doom_sim::sound::SfxId::Oof));
        assert_ne!(menu.page, MenuPage::Save);
        assert_eq!(menu.quick_save_slot, -1);

        // Main menu Save entry also refuses while demo playback owns the level.
        let mut menu = test_menu();
        assert!(menu.handle_key(Key::Escape, false, true, false, 0).is_none());
        assert!(menu.active);
        assert_eq!(menu.page, MenuPage::Main);
        for _ in 0..3 {
            assert!(menu.handle_key(Key::Down, false, true, false, 0).is_none());
        }
        assert_eq!(menu.item_on, 3);
        assert!(menu.handle_key(Key::Enter, false, true, false, 0).is_none());
        assert!(menu
            .message_text
            .as_ref()
            .is_some_and(|m| m.contains("can't save if you aren't playing")));
        assert_eq!(menu.page, MenuPage::Main);
    }

    #[test]
    fn netgame_refuses_save_load_and_quick_keys() {
        let mut menu = test_menu();
        assert!(menu.handle_key(Key::F3, true, true, true, 0).is_none());
        assert!(menu
            .message_text
            .as_ref()
            .is_some_and(|m| m.contains("can't do load while in a net game")));
        assert!(menu.handle_key(Key::Space, true, true, true, 0).is_none());

        let mut menu = test_menu();
        assert!(menu.handle_key(Key::F6, true, true, true, 0).is_none());
        assert!(menu
            .message_text
            .as_ref()
            .is_some_and(|m| m.contains("can't save in a network game")));
        assert!(menu.handle_key(Key::Space, true, true, true, 0).is_none());

        let mut menu = test_menu();
        assert!(menu.handle_key(Key::F9, true, true, true, 0).is_none());
        assert!(menu
            .message_text
            .as_ref()
            .is_some_and(|m| m.contains("can't quickload during a netgame")));
    }

    fn open_options(menu: &mut Menu) {
        assert!(menu.handle_key(Key::Escape, true, true, false, 0).is_none());
        assert_eq!(menu.page, MenuPage::Main);
        assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
        assert_eq!(menu.item_on, 1);
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert_eq!(menu.page, MenuPage::Options);
    }

    fn open_submenu(menu: &mut Menu, option_index: usize) {
        open_options(menu);
        for _ in 0..option_index {
            assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
        }
        assert_eq!(menu.item_on, option_index);
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
    }

    fn display_index(field: OptionField) -> usize {
        DISPLAY_ENTRIES
            .iter()
            .position(|e| e.field == field)
            .unwrap()
    }

    fn rendering_index(field: OptionField) -> usize {
        RENDERING_ENTRIES
            .iter()
            .position(|e| e.field == field)
            .unwrap()
    }

    fn open_rendering(menu: &mut Menu) {
        open_submenu(menu, 0);
        assert_eq!(menu.page, MenuPage::Display);
        menu.item_on = display_index(OptionField::OpenRendering);
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert_eq!(menu.page, MenuPage::Rendering);
    }

    fn labels_for(page: MenuPage) -> Vec<&'static str> {
        option_entries(page)
            .unwrap()
            .iter()
            .map(|e| e.label)
            .collect()
    }

    #[test]
    fn options_menu_navigation_across_all_submenus() {
        let expected = [
            (
                MenuPage::Display,
                vec![
                    "Window Mode",
                    "Widescreen",
                    "Resolution",
                    "Resolution Scale",
                    "Pixel Scaling",
                    "VSync",
                    "Dynamic Resolution",
                    "Uncapped FPS",
                    "FPS Limit",
                    "Show FPS",
                    "Screen Size",
                    "Gamma Correction",
                    "Messages",
                    "Rendering...",
                ],
            ),
            (MenuPage::Gameplay, vec!["Always Run"]),
            (
                MenuPage::Sound,
                vec!["Sound Volume", "Music Volume", "Sound Channels"],
            ),
            (
                MenuPage::Keyboard,
                vec![
                    "Move Forward",
                    "Move Backward",
                    "Turn Left",
                    "Turn Right",
                    "Strafe Left",
                    "Strafe Right",
                    "Fire",
                    "Use",
                    "Strafe On",
                    "Speed (Run)",
                ],
            ),
            (
                MenuPage::Mouse,
                vec![
                    "Enable Mouse",
                    "Mouse Sensitivity",
                    "Fire",
                    "Strafe",
                    "Forward",
                    "Vertical Mouse Movement",
                ],
            ),
            (
                MenuPage::Joystick,
                vec![
                    "Enable Joystick",
                    "Fire Button",
                    "Strafe Button",
                    "Speed Button",
                    "Use Button",
                ],
            ),
        ];
        for (index, (page, labels)) in expected.iter().enumerate() {
            let mut menu = test_menu();
            open_options(&mut menu);
            assert_eq!(
                labels_for(MenuPage::Options),
                vec![
                    "Display",
                    "Gameplay",
                    "Sound",
                    "Keyboard",
                    "Mouse",
                    "Joystick",
                    "End Game",
                ]
            );
            for _ in 0..index {
                assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
            }
            let cmd = menu.handle_key(Key::Enter, true, true, false, 0);
            assert!(cmd.is_none(), "submenu open should not emit settings command");
            assert_eq!(menu.page, *page);
            assert_eq!(labels_for(menu.page), *labels);

            // Down through every selectable row then Backspace returns to Options.
            let count = menu.page_items().len();
            for _ in 0..count {
                assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
            }
            assert_eq!(menu.item_on, 0);
            assert!(menu.handle_key(Key::Backspace, true, true, false, 0).is_none());
            assert_eq!(menu.page, MenuPage::Options);
        }

        // Rendering is reached from the Display page's final entry.
        let mut menu = test_menu();
        open_submenu(&mut menu, 0);
        assert_eq!(menu.page, MenuPage::Display);
        let rendering_index = display_index(OptionField::OpenRendering);
        menu.item_on = rendering_index;
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert_eq!(menu.page, MenuPage::Rendering);
        assert_eq!(
            labels_for(MenuPage::Rendering),
            vec![
                "Lighting Mode",
                "Brightmaps",
                "Stretch Short Skies",
                "Anisotropic Flats",
                "Sky Projection",
            ]
        );
        let count = menu.page_items().len();
        for _ in 0..count {
            assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
        }
        assert_eq!(menu.item_on, 0);
        assert!(menu.handle_key(Key::Backspace, true, true, false, 0).is_none());
        assert_eq!(menu.page, MenuPage::Options);

        // End Game is the seventh option and prompts for confirmation in game.
        let mut menu = test_menu();
        open_options(&mut menu);
        for _ in 0..6 {
            assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
        }
        assert_eq!(menu.item_on, 6);
        assert!(menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert!(menu
            .message_text
            .as_ref()
            .is_some_and(|m| m.contains("end the game")));
    }

    #[test]
    fn settings_sync_and_write_config_defaults_and_overrides() {
        let mut menu = test_menu();
        let defaults = DoomConfig::default();
        menu.sync_from_config(&defaults, (1920, 1080));
        assert!(menu.show_messages);
        assert_eq!(menu.screen_size, 6); // screenblocks 9 -> 6
        assert_eq!(menu.snd_channels, 8);
        assert_eq!(menu.mouse_sensitivity, 5);
        assert_eq!(menu.usegamma, 0);
        assert_eq!(menu.window_mode, WindowMode::Windowed);
        assert!(menu.widescreen);
        assert_eq!(menu.resolution_scale, 100);
        assert_eq!(menu.pixel_scaling, PixelScaling::Nearest);
        assert!(!menu.vsync);
        assert!(!menu.vsync_manual);
        assert_eq!((menu.resolution_width, menu.resolution_height), (0, 0));
        assert_eq!(menu.lighting_mode, LightingMode::TrueColor);
        assert!(!menu.brightmaps);
        assert!(!menu.stretch_sky);
        assert!(!menu.dynamic_resolution);
        assert!(!menu.show_fps);
        assert!(!menu.aniso_flats);
        assert_eq!(menu.sky_projection, SkyProjection::Cylindrical);
        assert!(menu.always_run);
        assert_eq!(menu.key_up, b'w' as i32);
        assert_eq!(menu.key_down, b's' as i32);
        assert_eq!(menu.key_strafeleft, b'a' as i32);
        assert_eq!(menu.key_straferight, b'd' as i32);
        assert!(menu.use_mouse);
        assert!(!menu.vertical_mouse); // vertical mouse movement off by default
        assert!(!menu.use_joystick);
        assert_eq!(menu.joyb_fire, 0);
        assert_eq!(menu.joyb_strafe, 1);
        assert_eq!(menu.joyb_speed, 2);
        assert_eq!(menu.joyb_use, 3);

        let mut cfg = DoomConfig::default();
        cfg.show_messages = 0;
        cfg.screenblocks = 11;
        cfg.sfx_volume = 3;
        cfg.music_volume = 4;
        cfg.mouse_sensitivity = 7;
        cfg.usegamma = 4;
        cfg.snd_channels = 5;
        cfg.window_mode = WindowMode::BorderlessFullscreen;
        cfg.widescreen = true;
        cfg.resolution_scale = 50;
        cfg.pixel_scaling = PixelScaling::Smooth;
        cfg.vsync = true;
        cfg.vsync_manual = true;
        cfg.lighting_mode = LightingMode::Vanilla;
        cfg.brightmaps = true;
        cfg.stretch_sky = true;
        cfg.dynamic_resolution = true;
        cfg.resolution_width = 1280;
        cfg.resolution_height = 720;
        cfg.show_fps = true;
        cfg.aniso_flats = true;
        cfg.sky_projection = SkyProjection::Vanilla;
        cfg.always_run = false;
        cfg.key_up = b'z' as i32;
        cfg.key_down = b'x' as i32;
        cfg.key_left = b'q' as i32;
        cfg.key_right = b'e' as i32;
        cfg.key_strafeleft = b'1' as i32;
        cfg.key_straferight = b'2' as i32;
        cfg.key_fire = b'f' as i32;
        cfg.key_use = b'u' as i32;
        cfg.key_strafe = b'r' as i32;
        cfg.key_speed = b's' as i32;
        cfg.use_mouse = 0;
        cfg.mouseb_fire = 2;
        cfg.mouseb_strafe = 0;
        cfg.mouseb_forward = -1;
        cfg.novert = 0;
        cfg.use_joystick = 1;
        cfg.joyb_fire = 15;
        cfg.joyb_strafe = 14;
        cfg.joyb_speed = 29;
        cfg.joyb_use = 13;
        menu.sync_from_config(&cfg, (1920, 1080));
        assert!(!menu.show_messages);
        assert_eq!(menu.screen_size, 8);
        assert_eq!(menu.sfx_volume, 3);
        assert_eq!(menu.music_volume, 4);
        assert_eq!(menu.mouse_sensitivity, 7);
        assert_eq!(menu.usegamma, 4);
        assert_eq!(menu.snd_channels, 5);
        assert_eq!(menu.window_mode, WindowMode::BorderlessFullscreen);
        assert!(menu.widescreen);
        assert_eq!(menu.resolution_scale, 50);
        assert_eq!(menu.pixel_scaling, PixelScaling::Smooth);
        assert!(menu.vsync);
        assert!(menu.vsync_manual);
        assert_eq!(menu.lighting_mode, LightingMode::Vanilla);
        assert!(menu.brightmaps);
        assert!(menu.stretch_sky);
        assert!(menu.dynamic_resolution);
        assert_eq!((menu.resolution_width, menu.resolution_height), (1280, 720));
        assert!(menu.show_fps);
        assert!(menu.aniso_flats);
        assert_eq!(menu.sky_projection, SkyProjection::Vanilla);
        assert!(!menu.always_run);
        assert!(!menu.use_mouse);
        assert_eq!(menu.mouseb_fire, 2);
        assert_eq!(menu.mouseb_strafe, 0);
        assert_eq!(menu.mouseb_forward, -1);
        assert!(menu.vertical_mouse);
        assert!(menu.use_joystick);
        assert_eq!(menu.joyb_fire, 15);
        assert_eq!(menu.joyb_strafe, 14);
        assert_eq!(menu.joyb_speed, 29);
        assert_eq!(menu.joyb_use, 13);

        let mut written = DoomConfig::default();
        menu.write_to_config(&mut written);
        assert_eq!(written, cfg);
    }

    #[test]
    fn display_anisotropic_flats_toggles_and_roundtrips() {
        let mut menu = test_menu();
        menu.sync_from_config(&DoomConfig::default(), (1920, 1080));
        open_rendering(&mut menu);
        let aniso_index = rendering_index(OptionField::AnisoFlats);
        assert_eq!(menu.option_value(OptionField::AnisoFlats), "OFF");

        menu.item_on = aniso_index;
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(menu.aniso_flats);
        assert_eq!(menu.option_value(OptionField::AnisoFlats), "ON");
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.aniso_flats);

        // Alpha shortcut 'a' selects Anisotropic Flats within Rendering.
        menu.item_on = 0;
        assert_eq!(menu.handle_key(Key::Char('a'), true, true, false, 0), None);
        assert_eq!(menu.item_on, aniso_index);

        let mut cfg = DoomConfig::default();
        menu.write_to_config(&mut cfg);
        assert!(!cfg.aniso_flats);
        menu.aniso_flats = true;
        menu.write_to_config(&mut cfg);
        assert!(cfg.aniso_flats);
        let text = cfg.to_vanilla_string();
        assert!(text.contains("aniso_flats\t\t1\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert!(loaded.aniso_flats);
        menu.sync_from_config(&loaded, (1920, 1080));
        assert!(menu.aniso_flats);
    }

    #[test]
    fn display_sky_projection_cycles_labels_and_roundtrips() {
        let mut menu = test_menu();
        menu.sync_from_config(&DoomConfig::default(), (1920, 1080));
        open_rendering(&mut menu);
        let index = rendering_index(OptionField::SkyProjection);
        assert_eq!(menu.option_value(OptionField::SkyProjection), "CYLINDRICAL");

        menu.item_on = index;
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.sky_projection, SkyProjection::Linear);
        assert_eq!(menu.option_value(OptionField::SkyProjection), "LINEAR");
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.sky_projection, SkyProjection::Vanilla);
        assert_eq!(menu.option_value(OptionField::SkyProjection), "VANILLA");
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.sky_projection, SkyProjection::Cylindrical);
        assert_eq!(
            menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.sky_projection, SkyProjection::Vanilla);

        // Alpha shortcut 'k' selects Sky Projection within Rendering.
        menu.item_on = 0;
        assert_eq!(menu.handle_key(Key::Char('k'), true, true, false, 0), None);
        assert_eq!(menu.item_on, index);

        let mut cfg = DoomConfig::default();
        menu.write_to_config(&mut cfg);
        assert_eq!(cfg.sky_projection, SkyProjection::Vanilla);
        let text = cfg.to_vanilla_string();
        assert!(text.contains("sky_projection\t\t3\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded.sky_projection, SkyProjection::Vanilla);
        menu.sync_from_config(&loaded, (1920, 1080));
        assert_eq!(menu.sky_projection, SkyProjection::Vanilla);
    }

    #[test]
    fn gameplay_always_run_page_defaults_on_and_roundtrips() {
        let mut menu = test_menu();
        menu.sync_from_config(&DoomConfig::default(), (1920, 1080));
        assert!(menu.always_run);
        assert_eq!(menu.option_value(OptionField::AlwaysRun), "ON");

        open_submenu(&mut menu, 1);
        assert_eq!(menu.page, MenuPage::Gameplay);
        assert_eq!(labels_for(MenuPage::Gameplay), vec!["Always Run"]);

        // Enter toggles OFF and reports SettingsChanged; Left/Right toggle too.
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.always_run);
        assert_eq!(menu.option_value(OptionField::AlwaysRun), "OFF");
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(menu.always_run);
        assert_eq!(
            menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.always_run);

        let mut cfg = DoomConfig::default();
        menu.write_to_config(&mut cfg);
        assert!(!cfg.always_run);
        let text = cfg.to_vanilla_string();
        assert!(text.contains("always_run\t\t0\n"));
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert!(!loaded.always_run);
        menu.sync_from_config(&loaded, (1920, 1080));
        assert!(!menu.always_run);

        assert!(menu.handle_key(Key::Backspace, true, true, false, 0).is_none());
        assert_eq!(menu.page, MenuPage::Options);
    }

    #[test]
    fn display_aspect_resolution_and_removed_options() {
        let mut menu = test_menu();
        menu.sync_from_config(&DoomConfig::default(), (1920, 1080));
        open_submenu(&mut menu, 0);
        assert_eq!(menu.page, MenuPage::Display);
        let window_index = display_index(OptionField::WindowMode);
        let widescreen_index = display_index(OptionField::Widescreen);
        let res_index = display_index(OptionField::Resolution);
        let scale_index = display_index(OptionField::ResolutionScale);
        let scaling_index = display_index(OptionField::PixelScaling);
        let vsync_index = display_index(OptionField::Vsync);
        let dyn_index = display_index(OptionField::DynamicResolution);
        assert_eq!(menu.item_on, window_index);

        // Window Mode cycles Windowed -> Fullscreen -> Windowed; Resolution is
        // disabled and labelled windowed-only while fullscreen.
        assert_eq!(menu.option_value(OptionField::WindowMode), "Windowed");
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.window_mode, WindowMode::BorderlessFullscreen);
        assert_eq!(menu.option_value(OptionField::WindowMode), "Fullscreen");
        assert_eq!(menu.page_items()[res_index].status, 0);
        assert_eq!(menu.option_value(OptionField::Resolution), "WINDOWED ONLY");
        menu.item_on = res_index;
        assert_eq!(menu.handle_key(Key::Right, true, true, false, 0), None);
        // Disabled Resolution is skipped by navigation.
        menu.item_on = widescreen_index;
        assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
        assert_eq!(menu.item_on, scale_index);
        menu.item_on = window_index;
        assert_eq!(
            menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.window_mode, WindowMode::Windowed);
        assert_eq!(menu.page_items()[res_index].status, 1);

        // Widescreen is a simple ON/OFF toggle; Auto resolution lists follow
        // the active policy (4:3 when OFF, 16:9 when ON on a 16:9 display).
        assert!(menu.widescreen);
        assert_eq!(menu.option_value(OptionField::Widescreen), "ON");
        menu.item_on = widescreen_index;
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.widescreen);
        assert_eq!(menu.option_value(OptionField::Widescreen), "OFF");

        menu.item_on = res_index;
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!((menu.resolution_width, menu.resolution_height), (1440, 1080));

        menu.item_on = widescreen_index;
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(menu.widescreen);
        // A 4:3 resolution becomes invalid when Widescreen turns ON.
        assert_eq!((menu.resolution_width, menu.resolution_height), (0, 0));

        menu.item_on = res_index;
        assert_eq!(menu.page_items()[res_index].status, 1);
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!((menu.resolution_width, menu.resolution_height), (1920, 1080));

        // Resolution Scale cycles the fixed percent presets and wraps.
        assert_eq!(menu.option_value(OptionField::ResolutionScale), "100%");
        menu.item_on = scale_index;
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.resolution_scale, 75);
        assert_eq!(menu.option_value(OptionField::ResolutionScale), "75%");
        assert_eq!(
            menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.resolution_scale, 100);

        // Pixel Scaling toggles NEAREST/SMOOTH.
        assert_eq!(menu.option_value(OptionField::PixelScaling), "NEAREST");
        menu.item_on = scaling_index;
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.pixel_scaling, PixelScaling::Smooth);
        assert_eq!(menu.option_value(OptionField::PixelScaling), "SMOOTH");
        assert_eq!(
            menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.pixel_scaling, PixelScaling::Nearest);

        // VSync toggles and marks the choice as a manual override.
        assert!(!menu.vsync);
        assert!(!menu.vsync_manual);
        menu.item_on = vsync_index;
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(menu.vsync);
        assert!(menu.vsync_manual);
        assert_eq!(menu.option_value(OptionField::Vsync), "ON");
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.vsync);
        assert!(menu.vsync_manual);
        assert_eq!(menu.option_value(OptionField::Vsync), "OFF");

        // Dynamic Resolution toggles.
        menu.item_on = dyn_index;
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(menu.dynamic_resolution);
        assert_eq!(menu.option_value(OptionField::DynamicResolution), "ON");

        // Gamma slider clamped to 0..4.
        let gamma_index = display_index(OptionField::Gamma);
        menu.item_on = gamma_index;
        menu.usegamma = 4;
        assert_eq!(menu.handle_key(Key::Right, true, true, false, 0), None);
        assert_eq!(
            menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.usegamma, 3);

        // Messages toggle.
        let msg_index = display_index(OptionField::Messages);
        menu.item_on = msg_index;
        assert!(menu.show_messages);
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.show_messages);

        // Removed options are not present anywhere in the Options hierarchy.
        for page in [
            MenuPage::Options,
            MenuPage::Display,
            MenuPage::Rendering,
            MenuPage::Gameplay,
            MenuPage::Sound,
            MenuPage::Keyboard,
            MenuPage::Mouse,
            MenuPage::Joystick,
        ] {
            for label in labels_for(page) {
                assert!(!label.contains("Detail"), "removed Detail option on {:?}", page);
                assert!(!label.contains("Graphic"), "removed Graphic option on {:?}", page);
                assert!(!label.contains("Chat"), "removed Chat Macros on {:?}", page);
            }
        }
        // F5 detail toggle removed.
        let mut closed = test_menu();
        assert_eq!(closed.handle_key(Key::F5, true, true, false, 0), None);
        assert!(closed.take_hud_message().is_none());
    }

    #[test]
    fn dynamic_resolution_disables_at_min_height_and_greys_row() {
        use crate::render::{test_solid_patch, FrameLayout};

        let mut stack = WadStack::new();
        // Distinct solid glyphs for the label's 'A' and value's 'O'.
        stack.add_single_lump("STCFN065", test_solid_patch(4, 8, 0, 0, 7));
        stack.add_single_lump("STCFN079", test_solid_patch(4, 8, 0, 0, 7));
        let mut menu = Menu::load(&stack, GameMode::Doom1);
        menu.sync_from_config(&DoomConfig::default(), (1920, 1080));
        open_submenu(&mut menu, 0);
        assert_eq!(menu.page, MenuPage::Display);
        let dyn_index = display_index(OptionField::DynamicResolution);
        let uncapped_index = display_index(OptionField::UncappedFps);
        let vsync_index = display_index(OptionField::Vsync);

        menu.set_base_render_height(480);
        assert_eq!(menu.page_items()[dyn_index].status, 1);
        let revision = menu.draw_revision();
        menu.set_base_render_height(480);
        assert_eq!(menu.draw_revision(), revision);
        menu.set_base_render_height(400);
        assert_ne!(menu.draw_revision(), revision);
        assert_eq!(menu.page_items()[dyn_index].status, 0);

        // Disabled row is skipped by navigation and cannot be activated.
        menu.item_on = vsync_index;
        assert!(menu.handle_key(Key::Down, true, true, false, 0).is_none());
        assert_eq!(menu.item_on, uncapped_index);
        menu.item_on = dyn_index;
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            None
        );
        assert_eq!(menu.handle_key(Key::Right, true, true, false, 0), None);
        assert_eq!(menu.handle_key(Key::Left, true, true, false, 0), None);
        assert!(!menu.dynamic_resolution);

        // Raising the base height re-enables the row and the setting.
        menu.set_base_render_height(480);
        assert_eq!(menu.page_items()[dyn_index].status, 1);
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(menu.dynamic_resolution);
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.dynamic_resolution);

        // Disabled label and value both use the dimmed palette.
        let pal = test_pal_u32();
        let dim = disabled_menu_palette(&pal);
        assert_ne!(dim[7], pal[7]);
        let (ox, oy) = menu.page_origin();
        let row_y = oy + dyn_index as i32 * OPTION_ROW_HEIGHT;
        let label_x = ox + menu.string_width("DYN");
        let value_x = menu.option_control_x(ox, DISPLAY_ENTRIES);
        let layout = FrameLayout::with_widescreen(320, 240, false);
        let lx = layout.virtual_x_to_target(label_x);
        let ly = layout.virtual_y_to_target(row_y);
        let vx = layout.virtual_x_to_target(value_x);
        let sentinel = 0x00DEADBE;

        let mut fb = Framebuffer::with_size_and_widescreen(320, 240, false);
        menu.item_on = 0;
        menu.set_base_render_height(480);
        fb.clear_u32(sentinel);
        menu.draw(&mut fb, &pal);
        assert_eq!(fb.pixels[ly * 320 + lx], pal[7]);
        assert_eq!(fb.pixels[ly * 320 + vx], pal[7]);

        fb.clear_u32(sentinel);
        menu.set_base_render_height(400);
        menu.draw(&mut fb, &pal);
        assert_eq!(fb.pixels[ly * 320 + lx], dim[7]);
        assert_eq!(fb.pixels[ly * 320 + vx], dim[7]);
    }

    #[test]
    fn option_lists_scroll_inside_fixed_eleven_row_window() {
        assert_eq!(OPTION_VISIBLE_ROWS, 11);
        assert!(OPTION_ROWS_START_Y
            + OPTION_VISIBLE_ROWS as i32 * OPTION_ROW_HEIGHT
            <= crate::render::VIRTUAL_HEIGHT as i32);
        assert_eq!(DISPLAY_ENTRIES.len(), 14);
        assert_eq!(Menu::option_scroll_window(0, 14), (0, 11));
        assert_eq!(Menu::option_scroll_window(5, 14), (0, 11));
        assert_eq!(Menu::option_scroll_window(6, 14), (1, 12));
        assert_eq!(Menu::option_scroll_window(10, 14), (3, 14));
        assert_eq!(Menu::option_scroll_window(13, 14), (3, 14));
        assert_eq!(Menu::option_scroll_window(2, 5), (0, 5));
    }

    #[test]
    fn display_uncapped_fps_and_writable_limit_editor() {
        let mut menu = test_menu();
        menu.sync_from_config(&DoomConfig::default(), (1920, 1080));
        open_submenu(&mut menu, 0);
        let uncapped_index = display_index(OptionField::UncappedFps);
        let fps_index = display_index(OptionField::FpsLimit);
        let show_index = display_index(OptionField::ShowFps);
        assert_eq!(menu.page_items().len(), DISPLAY_ENTRIES.len());
        assert_eq!(menu.page_items().len(), 14);
        assert_eq!(menu.option_value(OptionField::UncappedFps), "ON");
        assert_eq!(menu.option_value(OptionField::FpsLimit), "120");
        assert_eq!(menu.page_items()[fps_index].status, 1);

        // Uncapped Off disables FPS Limit (N/A), retains the number, and
        // navigation skips the disabled row.
        menu.item_on = uncapped_index;
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.uncapped_fps);
        assert_eq!(menu.option_value(OptionField::UncappedFps), "OFF");
        assert_eq!(menu.option_value(OptionField::FpsLimit), "N/A");
        assert_eq!(menu.page_items()[fps_index].status, 0);
        assert_eq!(menu.fps_limit, 120);
        let cmd = menu.handle_key(Key::Down, true, true, false, 0);
        assert!(cmd.is_none());
        assert_eq!(menu.item_on, show_index, "disabled FPS Limit row is skipped");
        menu.item_on = fps_index;
        assert_eq!(menu.handle_key(Key::Enter, true, true, false, 0), None);
        assert_eq!(menu.handle_key(Key::Right, true, true, false, 0), None);
        assert_eq!(menu.fps_limit, 120);

        // Re-enable Uncapped and step with Left/Right by one.
        menu.item_on = uncapped_index;
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(menu.uncapped_fps);
        assert_eq!(menu.option_value(OptionField::FpsLimit), "120");
        menu.item_on = fps_index;
        assert_eq!(
            menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.fps_limit, 119);

        // Enter opens the prefilled numeric editor; digits do not trigger
        // alpha shortcuts or navigation while editing.
        assert_eq!(menu.handle_key(Key::Enter, true, true, false, 0), None);
        assert_eq!(menu.option_value(OptionField::FpsLimit), "119_");
        for _ in 0..3 {
            assert_eq!(menu.handle_key(Key::Backspace, true, true, false, 0), None);
        }
        type_text(&mut menu, "144");
        assert_eq!(menu.option_value(OptionField::FpsLimit), "144_");
        assert_eq!(menu.page, MenuPage::Display);
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.fps_limit, 144);
        assert!(menu.fps_editor.is_none());
        assert_eq!(menu.option_value(OptionField::FpsLimit), "144");

        // Escape cancels an edit and restores the previous value.
        assert_eq!(menu.handle_key(Key::Enter, true, true, false, 0), None);
        assert_eq!(menu.handle_key(Key::Backspace, true, true, false, 0), None);
        type_text(&mut menu, "0");
        assert_eq!(menu.handle_key(Key::Escape, true, true, false, 0), None);
        assert_eq!(menu.fps_limit, 144);
        assert!(menu.fps_editor.is_none());

        // Invalid/empty input cancels; out-of-range values clamp into 35..=720.
        assert_eq!(menu.handle_key(Key::Enter, true, true, false, 0), None);
        for _ in 0..3 {
            assert_eq!(menu.handle_key(Key::Backspace, true, true, false, 0), None);
        }
        assert_eq!(menu.handle_key(Key::Enter, true, true, false, 0), None);
        assert_eq!(menu.fps_limit, 144);
        assert!(menu.fps_editor.is_none());

        assert_eq!(menu.handle_key(Key::Enter, true, true, false, 0), None);
        for _ in 0..3 {
            assert_eq!(menu.handle_key(Key::Backspace, true, true, false, 0), None);
        }
        type_text(&mut menu, "9999");
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.fps_limit, crate::timing::FPS_LIMIT_MAX);

        // Config sync/write mirrors the new fields and clamps the limit.
        let mut cfg = DoomConfig::default();
        cfg.uncapped_fps = false;
        cfg.fps_limit = 240;
        menu.sync_from_config(&cfg, (1920, 1080));
        assert!(!menu.uncapped_fps);
        assert_eq!(menu.fps_limit, 240);
        assert_eq!(menu.option_value(OptionField::FpsLimit), "N/A");
        let mut written = DoomConfig::default();
        menu.write_to_config(&mut written);
        assert_eq!(written.uncapped_fps, false);
        assert_eq!(written.fps_limit, 240);

        // Closing the menu clears any in-progress editor.
        menu.uncapped_fps = true;
        menu.item_on = fps_index;
        assert_eq!(menu.handle_key(Key::Enter, true, true, false, 0), None);
        assert!(menu.fps_editor.is_some());
        assert_eq!(menu.handle_key(Key::Escape, true, true, false, 0), None);
        assert!(menu.fps_editor.is_none());
    }

    #[test]
    fn display_show_fps_toggle_navigation_and_sync() {
        let mut menu = test_menu();
        menu.sync_from_config(&DoomConfig::default(), (1920, 1080));
        open_submenu(&mut menu, 0);
        let show_index = display_index(OptionField::ShowFps);
        assert_eq!(show_index, 9);
        assert_eq!(menu.page_items()[show_index].status, 1);
        assert_eq!(menu.option_value(OptionField::ShowFps), "OFF");
        assert!(!menu.show_fps);

        // Enter toggles ON and emits SettingsChanged.
        menu.item_on = show_index;
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(menu.show_fps);
        assert_eq!(menu.option_value(OptionField::ShowFps), "ON");

        // Left/Right both toggle too.
        assert_eq!(
            menu.handle_key(Key::Right, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.show_fps);
        assert_eq!(
            menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(menu.show_fps);

        // Alpha shortcut 'p' selects Show FPS within Display.
        menu.item_on = 0;
        assert_eq!(menu.handle_key(Key::Char('p'), true, true, false, 0), None);
        assert_eq!(menu.item_on, show_index);

        // Show FPS stays selectable/togglable with Uncapped Off (FPS Limit N/A).
        menu.item_on = display_index(OptionField::UncappedFps);
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!menu.uncapped_fps);
        assert_eq!(menu.page_items()[show_index].status, 1);
        // Up from Show FPS skips disabled FPS Limit back to Uncapped FPS.
        menu.item_on = show_index;
        assert!(menu.handle_key(Key::Up, true, true, false, 0).is_none());
        assert_eq!(menu.item_on, display_index(OptionField::UncappedFps));

        // Config sync/write mirrors the new field.
        let mut cfg = DoomConfig::default();
        cfg.show_fps = true;
        menu.sync_from_config(&cfg, (1920, 1080));
        assert!(menu.show_fps);
        let mut written = DoomConfig::default();
        menu.write_to_config(&mut written);
        assert!(written.show_fps);

        // Layout check: tenth row stays inside the 320x200 virtual canvas.
        let (_, oy) = menu.page_origin();
        let row_bottom = oy + show_index as i32 * OPTION_ROW_HEIGHT + 8;
        assert!(row_bottom <= 200);
    }

    #[test]
    fn display_resolution_labels_report_presentation_target_by_aspect() {
        let mut menu = test_menu();
        let mut cfg = DoomConfig::default();
        cfg.widescreen = true;
        menu.sync_from_config(&cfg, (1920, 1080));
        // Widescreen ON on a 16:9 display picks the full 16:9 target.
        assert_eq!(
            menu.option_value(OptionField::Resolution),
            "AUTO (1920X1080)"
        );
        assert!(menu.current_resolution_choices().contains(&(1920, 1080)));
        assert!(!menu.current_resolution_choices().contains(&(1440, 1080)));

        // Widescreen OFF picks the largest exact 4:3 presentation target.
        cfg.widescreen = false;
        cfg.resolution_width = 0;
        cfg.resolution_height = 0;
        menu.sync_from_config(&cfg, (1920, 1080));
        assert_eq!(
            menu.option_value(OptionField::Resolution),
            "AUTO (1440X1080)"
        );
        assert!(menu.current_resolution_choices().contains(&(1440, 1080)));
        assert!(!menu.current_resolution_choices().contains(&(1920, 1080)));

        // 5:4 display with Widescreen ON letterboxes to 4:3 choices.
        cfg.widescreen = true;
        menu.sync_from_config(&cfg, (1280, 1024));
        menu.set_display_info((1280, 1024), (1280, 1024));
        assert_eq!(
            menu.option_value(OptionField::Resolution),
            "AUTO (1280X960)"
        );
        assert!(menu.current_resolution_choices().contains(&(1280, 960)));
        assert!(!menu.current_resolution_choices().contains(&(1280, 1024)));

        // Fullscreen covers the monitor target; Resolution is windowed-only but
        // its remembered windowed specification remains intact.
        cfg.window_mode = WindowMode::BorderlessFullscreen;
        cfg.widescreen = true;
        cfg.resolution_width = 1280;
        cfg.resolution_height = 720;
        menu.sync_from_config(&cfg, (1920, 1080));
        assert_eq!(menu.option_value(OptionField::Resolution), "WINDOWED ONLY");
        assert_eq!((menu.resolution_width, menu.resolution_height), (1280, 720));
    }

    #[test]
    fn window_mode_remembers_windowed_resolution_and_roundtrips_config() {
        let mut cfg = DoomConfig::default();
        cfg.window_mode = WindowMode::BorderlessFullscreen;
        cfg.widescreen = true;
        cfg.resolution_width = 1280;
        cfg.resolution_height = 720;
        let mut menu = test_menu();
        menu.sync_from_config(&cfg, (1920, 1080));
        open_submenu(&mut menu, 0);
        assert_eq!(menu.window_mode, WindowMode::BorderlessFullscreen);
        assert_eq!(menu.option_value(OptionField::WindowMode), "Fullscreen");
        assert_eq!((menu.resolution_width, menu.resolution_height), (1280, 720));
        let res_index = display_index(OptionField::Resolution);
        assert_eq!(menu.page_items()[res_index].status, 0);
        assert_eq!(menu.option_value(OptionField::Resolution), "WINDOWED ONLY");

        let mut written = DoomConfig::default();
        menu.write_to_config(&mut written);
        assert_eq!(written.window_mode, WindowMode::BorderlessFullscreen);
        assert!(written.widescreen);
        assert_eq!((written.resolution_width, written.resolution_height), (1280, 720));
        let text = written.to_vanilla_string();
        let mut loaded = DoomConfig::default();
        loaded.parse_str(&text);
        assert_eq!(loaded, written);

        // Toggling back to Windowed re-enables the remembered resolution.
        menu.item_on = display_index(OptionField::WindowMode);
        assert_eq!(
            menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.window_mode, WindowMode::Windowed);
        assert_eq!(menu.page_items()[res_index].status, 1);
        assert_eq!(menu.option_value(OptionField::Resolution), "1280X720");
    }

    #[test]
    fn sound_channels_mouse_joystick_and_key_capture_mappings() {
        let mut menu = test_menu();
        let cfg = DoomConfig::default();
        menu.sync_from_config(&cfg, (1920, 1080));

        // Mouse display names use the +1 physical labels and preserved defaults.
        assert_eq!(menu.option_value(OptionField::MouseFire), "MOUSE1");
        assert_eq!(menu.option_value(OptionField::MouseStrafe), "MOUSE3");
        assert_eq!(menu.option_value(OptionField::MouseForward), "MOUSE2");
        assert_eq!(menu.option_value(OptionField::VerticalMouse), "OFF");
        assert_eq!(menu.option_value(OptionField::UseMouse), "ON");
        assert_eq!(menu.option_value(OptionField::UseJoystick), "OFF");
        // Joystick display +1 (flagged for confirmation without hardware).
        assert_eq!(menu.option_value(OptionField::JoyFire), "JOY1");
        assert_eq!(menu.option_value(OptionField::JoyStrafe), "JOY2");
        assert_eq!(menu.option_value(OptionField::JoySpeed), "JOY3");
        assert_eq!(menu.option_value(OptionField::JoyUse), "JOY4");

        // Sound page: volumes 0..15; channels 1..8 with default 8.
        open_submenu(&mut menu, 2);
        assert_eq!(menu.page, MenuPage::Sound);
        assert_eq!(menu.snd_channels, 8);
        menu.item_on = 2;
        assert_eq!(menu.handle_key(Key::Right, true, true, false, 0), None); // clamped at 8
        assert_eq!(
            menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(menu.snd_channels, 7);
        menu.snd_channels = 1;
        assert_eq!(menu.handle_key(Key::Left, true, true, false, 0), None);
        assert_eq!(menu.snd_channels, 1);

        // Mouse page toggles and sensitivity bounds.
        let mut mouse_menu = test_menu();
        mouse_menu.sync_from_config(&cfg, (1920, 1080));
        open_submenu(&mut mouse_menu, 4);
        assert_eq!(mouse_menu.page, MenuPage::Mouse);
        assert_eq!(
            mouse_menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(!mouse_menu.use_mouse);
        mouse_menu.item_on = 1;
        mouse_menu.mouse_sensitivity = 9;
        assert_eq!(mouse_menu.handle_key(Key::Right, true, true, false, 0), None);
        assert_eq!(
            mouse_menu.handle_key(Key::Left, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(mouse_menu.mouse_sensitivity, 8);
        // Vertical Mouse Movement toggles ON (novert 0).
        mouse_menu.item_on = 5;
        assert_eq!(
            mouse_menu.handle_key(Key::Enter, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert!(mouse_menu.vertical_mouse);
        let mut cfg_out = DoomConfig::default();
        mouse_menu.write_to_config(&mut cfg_out);
        assert_eq!(cfg_out.novert, 0);

        // Keyboard capture: reserved keys ignored, Escape cancels, valid key binds.
        let mut key_menu = test_menu();
        key_menu.sync_from_config(&cfg, (1920, 1080));
        open_submenu(&mut key_menu, 3);
        assert_eq!(key_menu.page, MenuPage::Keyboard);
        assert!(key_menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert_eq!(key_menu.key_capture, Some(OptionField::KeyUp));
        // Reserved F1 is ignored, capture stays active and binding unchanged.
        assert!(key_menu.handle_key(Key::F1, true, true, false, 0).is_none());
        assert_eq!(key_menu.key_capture, Some(OptionField::KeyUp));
        assert_eq!(key_menu.key_up, b'w' as i32);
        // Escape cancels capture.
        assert!(key_menu.handle_key(Key::Escape, true, true, false, 0).is_none());
        assert_eq!(key_menu.key_capture, None);
        assert_eq!(key_menu.key_up, b'w' as i32);
        // Re-enter capture and bind 'z'.
        assert!(key_menu.handle_key(Key::Enter, true, true, false, 0).is_none());
        assert_eq!(
            key_menu.handle_key(Key::Char('z'), true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(key_menu.key_capture, None);
        assert_eq!(key_menu.key_up, b'z' as i32);
    }

    #[test]
    fn joystick_button_ranges_and_mouse_button_cycles() {
        let mut menu = test_menu();
        menu.sync_from_config(&DoomConfig::default(), (1920, 1080));
        let mut cfg = DoomConfig::default();
        cfg.joyb_fire = 15;
        cfg.joyb_strafe = 15;
        cfg.joyb_speed = 29;
        cfg.joyb_use = 15;
        menu.sync_from_config(&cfg, (1920, 1080));
        assert!(!menu.adjust_option(OptionField::JoyFire, 1));
        assert!(!menu.adjust_option(OptionField::JoyStrafe, 1));
        assert!(!menu.adjust_option(OptionField::JoySpeed, 1));
        assert!(!menu.adjust_option(OptionField::JoyUse, 1));
        assert!(menu.adjust_option(OptionField::JoyFire, 0));
        assert_eq!(menu.joyb_fire, 14);
        // Mouse button codes clamp to -1..2.
        menu.mouseb_fire = 2;
        assert!(!menu.adjust_option(OptionField::MouseFire, 1));
        assert_eq!(menu.mouseb_fire, 2);
        assert!(menu.adjust_option(OptionField::MouseFire, 0));
        assert_eq!(menu.mouseb_fire, 1);
        assert_eq!(menu.option_value(OptionField::MouseFire), "MOUSE3");
    }

    fn test_pal_u32() -> [u32; 256] {
        let mut pal = [0u32; 256];
        for (i, slot) in pal.iter_mut().enumerate().skip(1) {
            *slot = 0x0001_0000 | ((i as u32) << 8) | (255 - i as u32);
        }
        pal
    }

    #[test]
    fn title_and_menu_overlay_stay_in_centered_content() {
        use crate::render::{test_solid_patch, FrameLayout};

        let pal = test_pal_u32();
        let (fb_w, fb_h) = (1920usize, 1080usize);
        let layout = FrameLayout::new(fb_w, fb_h);

        // TITLEPIC is a 4:3 screen: clear full target black, draw only content.
        let mut menu = test_menu();
        menu.patches
            .insert("TITLEPIC", test_solid_patch(320, 200, 0, 0, 7));
        let mut fb = Framebuffer::new(fb_w, fb_h);
        fb.clear_u32(0x00DEADBE);
        menu.draw_title(&mut fb, &pal);
        for y in 0..fb_h {
            for x in 0..fb_w {
                let inside = x >= layout.content.x
                    && x < layout.content.right()
                    && y >= layout.content.y
                    && y < layout.content.bottom();
                let expected = if inside { pal[7] } else { 0 };
                assert_eq!(fb.pixels[y * fb_w + x], expected, "title ({x},{y})");
            }
        }

        // A menu overlay is anchored to virtual `content` and never clears the
        // underlying background (crucial for in-level menus over widescreen 3D).
        let sentinel = 0x00CAFEB0;
        let mut overlay = Framebuffer::new(fb_w, fb_h);
        overlay.clear_u32(sentinel);
        let mut menu = test_menu();
        menu.active = true;
        menu.page = MenuPage::Main;
        menu.patches
            .insert("M_DOOM", test_solid_patch(10, 10, 0, 0, 9));
        menu.draw(&mut overlay, &pal);
        let x0 = layout.virtual_x_to_target(94);
        let x1 = layout.virtual_x_to_target(104);
        let y0 = layout.virtual_y_to_target(2);
        let y1 = layout.virtual_y_to_target(12);
        for y in 0..fb_h {
            for x in 0..fb_w {
                let expected = if x >= x0 && x < x1 && y >= y0 && y < y1 {
                    pal[9]
                } else {
                    sentinel
                };
                assert_eq!(overlay.pixels[y * fb_w + x], expected, "menu ({x},{y})");
            }
        }
        // All overlay pixels stay inside content; bars keep the 3D background.
        assert!(x0 >= layout.content.x && x1 <= layout.content.right());
        assert!(y0 >= layout.content.y && y1 <= layout.content.bottom());
    }

    #[test]
    fn slider_fields_render_as_thermometers() {
        let mut menu = test_menu();
        menu.sync_from_config(&DoomConfig::default(), (1920, 1080));
        for field in [
            OptionField::Gamma,
            OptionField::ScreenSize,
            OptionField::SfxVolume,
            OptionField::MusicVolume,
            OptionField::MouseSensitivity,
            OptionField::SoundChannels,
        ] {
            assert!(Menu::is_slider_field(field));
            let (width, dot) = menu.slider_thermo(field, 16).expect("slider spec");
            assert_eq!(width, 16);
            assert!(dot >= 0 && dot < 16);
        }
        assert!(!Menu::is_slider_field(OptionField::Messages));
        assert!(!Menu::is_slider_field(OptionField::Widescreen));
        // Sound channels 1..=8 spans the full thermometer length.
        menu.snd_channels = 1;
        assert_eq!(
            menu.slider_thermo(OptionField::SoundChannels, 16),
            Some((16, 0))
        );
        menu.snd_channels = 8;
        assert_eq!(
            menu.slider_thermo(OptionField::SoundChannels, 16),
            Some((16, 15))
        );
        // Per-menu sliders share one length that fits the menu's control column.
        assert_eq!(menu.page_slider_cells(216), 9);
        assert_eq!(menu.page_slider_cells(150), 16);
        assert!(216 + 16 + 9 * 8 <= VIRTUAL_WIDTH as i32 - OPTION_RIGHT_MARGIN);
        // Control column follows the longest label in that menu.
        let entries = option_entries(MenuPage::Mouse).unwrap();
        let ox = menu.page_origin().0;
        let longest = entries
            .iter()
            .map(|e| menu.string_width(e.label))
            .max()
            .unwrap();
        assert_eq!(menu.option_control_x(ox, entries), ox + longest + OPTION_CONTROL_GAP);
    }

    #[test]
    fn draw_revision_advances_only_on_visible_changes_and_menu_events() {
        let mut menu = test_menu();
        let r0 = menu.draw_revision();
        // Skull ticks while the menu is closed do not affect drawn pixels.
        for _ in 0..10 {
            menu.tick();
        }
        assert_eq!(menu.draw_revision(), r0);

        // Opening the menu and advancing to a skull flip bumps the revision.
        menu.start_control_panel();
        let r1 = menu.draw_revision();
        assert_ne!(r1, r0);
        menu.which_skull = 0;
        menu.skull_anim_counter = 10;
        let r_before_flip = menu.draw_revision();
        for _ in 0..9 {
            menu.tick();
        }
        assert_eq!(menu.draw_revision(), r_before_flip);
        // 10th tick flips the visible skull frame.
        menu.tick();
        let r2 = menu.draw_revision();
        assert_ne!(r2, r_before_flip);
        for _ in 0..7 {
            menu.tick();
        }
        assert_eq!(menu.draw_revision(), r2);
        // The counter resets to 8, so the 8th following tick flips again.
        menu.tick();
        let r2_flip = menu.draw_revision();
        assert_ne!(r2_flip, r2);

        // Any menu key event conservatively advances the revision.
        menu.handle_key(Key::Escape, false, false, false, 0);
        let r3 = menu.draw_revision();
        assert_ne!(r3, r2_flip);
        assert!(!menu.is_active());

        // Display-area/mode changes only bump when the value changes.
        let default_area = menu.display_area;
        menu.set_display_area(default_area);
        assert_eq!(menu.draw_revision(), r3);
        menu.set_display_area((1024, 768));
        let r4 = menu.draw_revision();
        assert_ne!(r4, r3);
        let default_mode = menu.window_mode;
        menu.set_window_mode(default_mode);
        assert_eq!(menu.draw_revision(), r4);
        let other_mode = if default_mode == WindowMode::Windowed {
            WindowMode::BorderlessFullscreen
        } else {
            WindowMode::Windowed
        };
        menu.set_window_mode(other_mode);
        let r5 = menu.draw_revision();
        assert_ne!(r5, r4);

        menu.set_slot_summaries(std::array::from_fn(|_| SlotSummary::default()));
        let r6 = menu.draw_revision();
        assert_ne!(r6, r5);
        menu.show_message("test message".to_string(), false);
        assert_ne!(menu.draw_revision(), r6);
    }

    #[test]
    fn deh_string_table_drives_menu_prompts_and_slot_labels() {
        fn set_string(deh: &mut doom_sim::deh::DehState, key: &str, value: &str) {
            let entry = deh
                .strings
                .iter_mut()
                .find(|entry| entry.key == key)
                .unwrap_or_else(|| panic!("missing DeH key {key}"));
            entry.current = value.as_bytes().to_vec();
        }

        let mut deh = doom_sim::deh::DehState::new();
        set_string(&mut deh, "EMPTYSTRING", "vacant");
        set_string(&mut deh, "SAVEDEAD", "no saving now");
        set_string(&mut deh, "ENDGAME", "leave level?");
        set_string(&mut deh, "QSAVESPOT", "pick a quickslot");
        set_string(&mut deh, "MSGON", "messages enabled");
        set_string(&mut deh, "MSGOFF", "messages disabled");

        let mut menu = Menu::load_with_deh(&WadStack::new(), GameMode::Doom1, &deh);
        assert_eq!(menu.save_strings[0], "vacant");
        assert!(menu.handle_key(Key::F2, false, true, false, 0).is_none());
        assert_eq!(menu.message_text.as_deref(), Some("no saving now"));
        assert!(menu.handle_key(Key::Space, false, true, false, 0).is_none());
        assert!(menu.handle_key(Key::F7, true, true, false, 0).is_none());
        assert_eq!(menu.message_text.as_deref(), Some("leave level?"));
        assert!(menu.handle_key(Key::Char('n'), true, true, false, 0).is_none());

        let mut menu = Menu::load_with_deh(&WadStack::new(), GameMode::Doom1, &deh);
        assert!(menu.handle_key(Key::F9, true, true, false, 0).is_none());
        assert_eq!(menu.message_text.as_deref(), Some("pick a quickslot"));
        assert!(menu.handle_key(Key::Space, true, true, false, 0).is_none());
        assert_eq!(
            menu.handle_key(Key::F8, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(
            menu.take_hud_message(),
            Some(("messages disabled".to_string(), true))
        );
        assert_eq!(
            menu.handle_key(Key::F8, true, true, false, 0),
            Some(MenuCommand::SettingsChanged)
        );
        assert_eq!(
            menu.take_hud_message(),
            Some(("messages enabled".to_string(), true))
        );

        // Network guard strings are not part of DSDA's DeH string registry and
        // stay fixed even when other menu labels are patched.
        let mut net = Menu::load_with_deh(&WadStack::new(), GameMode::Doom1, &deh);
        assert!(net.handle_key(Key::F2, true, true, true, 0).is_none());
        assert_eq!(net.message_text.as_deref(), Some(SAVENET_MSG));
        assert!(net.handle_key(Key::Space, true, true, true, 0).is_none());
        assert!(net.handle_key(Key::F3, true, true, true, 0).is_none());
        assert_eq!(net.message_text.as_deref(), Some(LOADNET_MSG));
        assert!(net.handle_key(Key::Space, true, true, true, 0).is_none());
        assert!(net.handle_key(Key::F9, true, true, true, 0).is_none());
        assert_eq!(net.message_text.as_deref(), Some(QLOADNET_MSG));
    }
}
