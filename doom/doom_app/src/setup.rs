//! Doom Setup utility (`--setup`), modeled after Chocolate Doom's `chocsetup/`
//! and built on top of `vudu_core::gui` + `vudu_platform::DisplayWindow`.

use std::path::Path;
use std::thread;
use std::time::Duration;

use vudu_core::gui::{TextGrid, UiAction, UiEvent, UiItem, UiWindow, FB_HEIGHT, FB_WIDTH};
use vudu_platform::{DisplayWindow, Key, WindowConfig};

use crate::config::{doom_key_name, is_reserved_key, platform_key_to_doom_code, DoomConfig};

/// Outcome of running the interactive setup utility.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupOutcome {
    /// User chose "Save parameters and launch DOOM".
    LaunchGame,
    /// User exited setup cleanly (with or without saving).
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Display,
    Sound,
    Keyboard,
    Mouse,
    Joystick,
    ChatMacros,
    QuitConfirm,
}

const ACT_DISPLAY: usize = 1;
const ACT_SOUND: usize = 2;
const ACT_KEYBOARD: usize = 3;
const ACT_MOUSE: usize = 4;
const ACT_JOYSTICK: usize = 5;
const ACT_CHATMACROS: usize = 6;
const ACT_SAVE_LAUNCH: usize = 7;
const ACT_QUIT: usize = 8;
const ACT_QUIT_SAVE_YES: usize = 9;
const ACT_QUIT_SAVE_NO: usize = 10;

fn map_platform_key(key: Key) -> Option<UiEvent> {
    match key {
        Key::Up => Some(UiEvent::Up),
        Key::Down => Some(UiEvent::Down),
        Key::Left => Some(UiEvent::Left),
        Key::Right => Some(UiEvent::Right),
        Key::Enter => Some(UiEvent::Activate),
        Key::Escape => Some(UiEvent::Back),
        Key::Backspace => Some(UiEvent::Backspace),
        Key::Space => Some(UiEvent::Char(' ')),
        Key::Minus => Some(UiEvent::Char('-')),
        Key::Equals => Some(UiEvent::Char('=')),
        Key::Char(c) => Some(UiEvent::Char(c)),
        _ => None,
    }
}

fn build_page(page: Page, cfg: &DoomConfig, config_path: &Path) -> UiWindow {
    match page {
        Page::Main => UiWindow::new(
            "Main Menu",
            vec![
                UiItem::Button {
                    label: "Configure Display".to_string(),
                    action_id: ACT_DISPLAY,
                },
                UiItem::Button {
                    label: "Configure Sound".to_string(),
                    action_id: ACT_SOUND,
                },
                UiItem::Button {
                    label: "Configure Keyboard".to_string(),
                    action_id: ACT_KEYBOARD,
                },
                UiItem::Button {
                    label: "Configure Mouse".to_string(),
                    action_id: ACT_MOUSE,
                },
                UiItem::Button {
                    label: "Configure Gamepad/Joystick".to_string(),
                    action_id: ACT_JOYSTICK,
                },
                UiItem::Button {
                    label: "Chat Macros".to_string(),
                    action_id: ACT_CHATMACROS,
                },
                UiItem::Separator,
                UiItem::Button {
                    label: "Save parameters and launch DOOM".to_string(),
                    action_id: ACT_SAVE_LAUNCH,
                },
                UiItem::Button {
                    label: "Quit".to_string(),
                    action_id: ACT_QUIT,
                },
            ],
        )
        .with_subtitle(format!("Config: {}", config_path.display())),

        Page::Display => UiWindow::new(
            "Configure Display",
            vec![
                UiItem::Stepper {
                    label: "Screen Size (3..11)".to_string(),
                    value: cfg.screenblocks,
                    min: 3,
                    max: 11,
                    step: 1,
                },
                UiItem::Toggle {
                    label: "Low Detail Mode".to_string(),
                    value: cfg.detaillevel != 0,
                },
                UiItem::Stepper {
                    label: "Gamma Correction (0..4)".to_string(),
                    value: cfg.usegamma,
                    min: 0,
                    max: 4,
                    step: 1,
                },
                UiItem::Toggle {
                    label: "Show HUD Messages".to_string(),
                    value: cfg.show_messages != 0,
                },
            ],
        ),

        Page::Sound => UiWindow::new(
            "Configure Sound",
            vec![
                UiItem::Stepper {
                    label: "SFX Volume (0..15)".to_string(),
                    value: cfg.sfx_volume,
                    min: 0,
                    max: 15,
                    step: 1,
                },
                UiItem::Stepper {
                    label: "Music Volume (0..15)".to_string(),
                    value: cfg.music_volume,
                    min: 0,
                    max: 15,
                    step: 1,
                },
                UiItem::Stepper {
                    label: "SFX Channels (1..8)".to_string(),
                    value: cfg.snd_channels,
                    min: 1,
                    max: 8,
                    step: 1,
                },
            ],
        )
        .with_subtitle("Audio backend: Vudu native (PipeWire / PulseAudio)"),

        Page::Keyboard => UiWindow::new(
            "Configure Keyboard",
            vec![
                UiItem::KeyBind {
                    label: "Move Forward".to_string(),
                    display_name: doom_key_name(cfg.key_up),
                    capturing: false,
                },
                UiItem::KeyBind {
                    label: "Move Backward".to_string(),
                    display_name: doom_key_name(cfg.key_down),
                    capturing: false,
                },
                UiItem::KeyBind {
                    label: "Turn Left".to_string(),
                    display_name: doom_key_name(cfg.key_left),
                    capturing: false,
                },
                UiItem::KeyBind {
                    label: "Turn Right".to_string(),
                    display_name: doom_key_name(cfg.key_right),
                    capturing: false,
                },
                UiItem::KeyBind {
                    label: "Strafe Left".to_string(),
                    display_name: doom_key_name(cfg.key_strafeleft),
                    capturing: false,
                },
                UiItem::KeyBind {
                    label: "Strafe Right".to_string(),
                    display_name: doom_key_name(cfg.key_straferight),
                    capturing: false,
                },
                UiItem::KeyBind {
                    label: "Fire".to_string(),
                    display_name: doom_key_name(cfg.key_fire),
                    capturing: false,
                },
                UiItem::KeyBind {
                    label: "Use".to_string(),
                    display_name: doom_key_name(cfg.key_use),
                    capturing: false,
                },
                UiItem::KeyBind {
                    label: "Strafe On".to_string(),
                    display_name: doom_key_name(cfg.key_strafe),
                    capturing: false,
                },
                UiItem::KeyBind {
                    label: "Speed (Run)".to_string(),
                    display_name: doom_key_name(cfg.key_speed),
                    capturing: false,
                },
            ],
        ),

        Page::Mouse => UiWindow::new(
            "Configure Mouse",
            vec![
                UiItem::Toggle {
                    label: "Enable Mouse".to_string(),
                    value: cfg.use_mouse != 0,
                },
                UiItem::Stepper {
                    label: "Mouse Sensitivity (0..9)".to_string(),
                    value: cfg.mouse_sensitivity,
                    min: 0,
                    max: 9,
                    step: 1,
                },
                UiItem::Stepper {
                    label: "Fire Button (-1..2)".to_string(),
                    value: cfg.mouseb_fire,
                    min: -1,
                    max: 2,
                    step: 1,
                },
                UiItem::Stepper {
                    label: "Strafe Button (-1..2)".to_string(),
                    value: cfg.mouseb_strafe,
                    min: -1,
                    max: 2,
                    step: 1,
                },
                UiItem::Stepper {
                    label: "Forward Button (-1..2)".to_string(),
                    value: cfg.mouseb_forward,
                    min: -1,
                    max: 2,
                    step: 1,
                },
                UiItem::Toggle {
                    label: "Disable Vertical Mouse (novert)".to_string(),
                    value: cfg.novert != 0,
                },
            ],
        ),

        Page::Joystick => UiWindow::new(
            "Configure Gamepad/Joystick",
            vec![
                UiItem::Toggle {
                    label: "Enable Joystick".to_string(),
                    value: cfg.use_joystick != 0,
                },
                UiItem::Stepper {
                    label: "Fire Button (-1..15)".to_string(),
                    value: cfg.joyb_fire,
                    min: -1,
                    max: 15,
                    step: 1,
                },
                UiItem::Stepper {
                    label: "Strafe Button (-1..15)".to_string(),
                    value: cfg.joyb_strafe,
                    min: -1,
                    max: 15,
                    step: 1,
                },
                UiItem::Stepper {
                    label: "Use Button (-1..15)".to_string(),
                    value: cfg.joyb_use,
                    min: -1,
                    max: 15,
                    step: 1,
                },
                UiItem::Stepper {
                    label: "Speed Button (-1..29)".to_string(),
                    value: cfg.joyb_speed,
                    min: -1,
                    max: 29,
                    step: 1,
                },
            ],
        ),

        Page::ChatMacros => {
            let items = (0..10)
                .map(|i| UiItem::TextInput {
                    label: format!("Macro {}:", i),
                    value: cfg.chatmacro[i].clone(),
                    max_len: 40,
                    editing: false,
                })
                .collect();
            UiWindow::new("Chat Macros", items)
        }

        Page::QuitConfirm => UiWindow::new(
            "Exit Setup",
            vec![
                UiItem::Label("Exiting setup. Save settings?".to_string()),
                UiItem::Separator,
                UiItem::Button {
                    label: "Yes (Save and Quit)".to_string(),
                    action_id: ACT_QUIT_SAVE_YES,
                },
                UiItem::Button {
                    label: "No (Discard and Quit)".to_string(),
                    action_id: ACT_QUIT_SAVE_NO,
                },
            ],
        ),
    }
}

fn sync_item_to_config(page: Page, idx: usize, item: &UiItem, cfg: &mut DoomConfig) {
    match (page, idx, item) {
        (Page::Display, 0, UiItem::Stepper { value, .. }) => cfg.screenblocks = *value,
        (Page::Display, 1, UiItem::Toggle { value, .. }) => cfg.detaillevel = i32::from(*value),
        (Page::Display, 2, UiItem::Stepper { value, .. }) => cfg.usegamma = *value,
        (Page::Display, 3, UiItem::Toggle { value, .. }) => cfg.show_messages = i32::from(*value),

        (Page::Sound, 0, UiItem::Stepper { value, .. }) => cfg.sfx_volume = *value,
        (Page::Sound, 1, UiItem::Stepper { value, .. }) => cfg.music_volume = *value,
        (Page::Sound, 2, UiItem::Stepper { value, .. }) => cfg.snd_channels = *value,

        (Page::Mouse, 0, UiItem::Toggle { value, .. }) => cfg.use_mouse = i32::from(*value),
        (Page::Mouse, 1, UiItem::Stepper { value, .. }) => cfg.mouse_sensitivity = *value,
        (Page::Mouse, 2, UiItem::Stepper { value, .. }) => cfg.mouseb_fire = *value,
        (Page::Mouse, 3, UiItem::Stepper { value, .. }) => cfg.mouseb_strafe = *value,
        (Page::Mouse, 4, UiItem::Stepper { value, .. }) => cfg.mouseb_forward = *value,
        (Page::Mouse, 5, UiItem::Toggle { value, .. }) => cfg.novert = i32::from(*value),

        (Page::Joystick, 0, UiItem::Toggle { value, .. }) => cfg.use_joystick = i32::from(*value),
        (Page::Joystick, 1, UiItem::Stepper { value, .. }) => cfg.joyb_fire = *value,
        (Page::Joystick, 2, UiItem::Stepper { value, .. }) => cfg.joyb_strafe = *value,
        (Page::Joystick, 3, UiItem::Stepper { value, .. }) => cfg.joyb_use = *value,
        (Page::Joystick, 4, UiItem::Stepper { value, .. }) => cfg.joyb_speed = *value,

        (Page::ChatMacros, i, UiItem::TextInput { value, .. }) if i < 10 => {
            cfg.chatmacro[i] = value.clone();
        }
        _ => {}
    }
}

fn apply_keybind(idx: usize, code: i32, cfg: &mut DoomConfig) {
    match idx {
        0 => cfg.key_up = code,
        1 => cfg.key_down = code,
        2 => cfg.key_left = code,
        3 => cfg.key_right = code,
        4 => cfg.key_strafeleft = code,
        5 => cfg.key_straferight = code,
        6 => cfg.key_fire = code,
        7 => cfg.key_use = code,
        8 => cfg.key_strafe = code,
        9 => cfg.key_speed = code,
        _ => {}
    }
}

/// Run the interactive Doom Setup GUI using `vudu_core::gui` and `vudu_platform`.
pub fn run_setup(cfg: &mut DoomConfig, config_path: &Path) -> SetupOutcome {
    let mut win = match DisplayWindow::open(WindowConfig::new(
        "Vudu DOOM Setup",
        FB_WIDTH,
        FB_HEIGHT,
        1,
    )) {
        Ok(w) => w,
        Err(err) => {
            eprintln!("Failed to open Setup window: {}", err);
            return SetupOutcome::Quit;
        }
    };

    let mut grid = TextGrid::new();
    let mut argb = vec![0u32; FB_WIDTH * FB_HEIGHT];
    let mut page = Page::Main;
    let mut ui = build_page(page, cfg, config_path);

    loop {
        win.poll_events();
        if !win.is_open() {
            return SetupOutcome::Quit;
        }

        for key in win.take_key_events() {
            // Raw key capture for KeyBind items
            if let Some(cap_idx) = ui.is_capturing_key() {
                if key == Key::Escape {
                    if let Some(UiItem::KeyBind { capturing, .. }) = ui.items.get_mut(cap_idx) {
                        *capturing = false;
                    }
                } else if is_reserved_key(key) {
                    // Ignore hardcoded Vanilla keys (1-8, F1-F12, Tab, Pause, -/+).
                } else if let Some(code) = platform_key_to_doom_code(key) {
                    apply_keybind(cap_idx, code, cfg);
                    if let Some(UiItem::KeyBind {
                        display_name,
                        capturing,
                        ..
                    }) = ui.items.get_mut(cap_idx)
                    {
                        *display_name = doom_key_name(code);
                        *capturing = false;
                    }
                }
                continue;
            }

            let Some(ev) = map_platform_key(key) else {
                continue;
            };
            match ui.handle_event(ev) {
                UiAction::None | UiAction::CaptureKey(_) => {}
                UiAction::Changed(idx) => {
                    if let Some(item) = ui.items.get(idx) {
                        sync_item_to_config(page, idx, item, cfg);
                    }
                }
                UiAction::Close => match page {
                    Page::Main => {
                        page = Page::QuitConfirm;
                        ui = build_page(page, cfg, config_path);
                    }
                    _ => {
                        page = Page::Main;
                        ui = build_page(page, cfg, config_path);
                    }
                },
                UiAction::Triggered(act) => match act {
                    ACT_DISPLAY => {
                        page = Page::Display;
                        ui = build_page(page, cfg, config_path);
                    }
                    ACT_SOUND => {
                        page = Page::Sound;
                        ui = build_page(page, cfg, config_path);
                    }
                    ACT_KEYBOARD => {
                        page = Page::Keyboard;
                        ui = build_page(page, cfg, config_path);
                    }
                    ACT_MOUSE => {
                        page = Page::Mouse;
                        ui = build_page(page, cfg, config_path);
                    }
                    ACT_JOYSTICK => {
                        page = Page::Joystick;
                        ui = build_page(page, cfg, config_path);
                    }
                    ACT_CHATMACROS => {
                        page = Page::ChatMacros;
                        ui = build_page(page, cfg, config_path);
                    }
                    ACT_SAVE_LAUNCH => {
                        if let Err(err) = cfg.save(config_path) {
                            eprintln!("Failed to save config {}: {}", config_path.display(), err);
                        }
                        return SetupOutcome::LaunchGame;
                    }
                    ACT_QUIT => {
                        page = Page::QuitConfirm;
                        ui = build_page(page, cfg, config_path);
                    }
                    ACT_QUIT_SAVE_YES => {
                        if let Err(err) = cfg.save(config_path) {
                            eprintln!("Failed to save config {}: {}", config_path.display(), err);
                        }
                        return SetupOutcome::Quit;
                    }
                    ACT_QUIT_SAVE_NO => {
                        return SetupOutcome::Quit;
                    }
                    _ => {}
                },
            }
        }

        ui.draw(&mut grid, "Vudu DOOM Setup (vudu_core::gui stub)");
        grid.render_to_argb(&mut argb);
        win.present_argb(&argb, FB_WIDTH, FB_HEIGHT);
        thread::sleep(Duration::from_millis(16));
    }
}
