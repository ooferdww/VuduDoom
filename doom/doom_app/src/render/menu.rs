//! Vanilla Doom menu system (`doom_og/m_menu.c`).
//!
//! Pure UI/presentation layer: never mutates simulation state or `P_Random()`.

use std::collections::HashMap;

use doom_sim::intermission::GameMode;
use doom_wad::stack::WadStack;
use vudu_platform::Key;

use crate::render::{Framebuffer, SCREEN_WIDTH};

const SKULL_X_OFF: i32 = -32;
const LINE_HEIGHT: i32 = 16;

const HU_FONTSTART: u8 = b'!'; // 33
const HU_FONTEND: u8 = b'_';   // 95
const HU_FONTSIZE: usize = (HU_FONTEND - HU_FONTSTART + 1) as usize; // 63

const NIGHTMARE_MSG: &str =
    "are you sure? this skill level\nisn't even remotely fair.\n\npress y or n.";
const ENDGAME_MSG: &str = "are you sure you want to end the game?\n\npress y or n.";
const SAVEDEAD_MSG: &str = "you can't save if you aren't playing!\n\npress a key.";
const EMPTY_SLOT: &str = "empty slot";
const DOSY: &str = "(press y to quit)";

/// Vanilla Doom & Doom II quit messages (`doom_og/dstrings.c`).
const QUIT_MESSAGES: &[&str] = &[
    "are you sure you want to\nquit this great game?",
    "please don't leave, there's more\ndemons to toast!",
    "let's beat it -- this is turning\ninto a bloodbath!",
    "i wouldn't leave if i were you.\ndos is much worse.",
    "you're trying to say you like dos\nbetter than me, right?",
    "don't leave yet -- there's a\ndemon around that corner!",
    "ya know, next time you come in here\ni'm gonna toast ya.",
    "go ahead and leave. see if i care.",
    "you want to quit?\nthen, thou hast lost an eighth!",
    "don't go now, there's a \ndimensional shambler waiting\nat the dos prompt!",
    "get outta here and go back\nto your boring programs.",
    "if i were your boss, i'd \n deathmatch ya in a minute!",
    "look, bud. you leave now\nand you forfeit your body count!",
    "just leave. when you come\nback, i'll be waiting with a bat.",
    "you're lucky i don't smack\nyou for thinking about leaving.",
];

/// High-level commands returned by the menu to the main application loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCommand {
    NewGame { skill: u8, episode: u8, map: u8 },
    EndGame,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuPage {
    Main,
    Episode,
    NewGame,
    Options,
    Sound,
    Load,
    Save,
    ReadThis1,
    ReadThis2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptAction {
    None,
    Nightmare,
    EndGame,
    Quit,
}

#[derive(Debug, Clone, Copy)]
struct MenuItemDef {
    /// -1 = non-selectable spacer, 0 = disabled, 1 = selectable, 2 = left/right slider
    status: i8,
    patch: &'static str,
    alpha_key: char,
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
    last_on_sound: usize,
    last_on_load: usize,
    last_on_save: usize,
    selected_episode: u8,

    // Skull cursor animation (`M_Ticker`)
    skull_anim_counter: i32,
    which_skull: usize,

    // Vanilla settings
    pub show_messages: bool,
    pub detail_level: u8,      // 0 = high, 1 = low
    pub screen_size: u8,       // 0..=8 (screenblocks = screen_size + 3)
    pub mouse_sensitivity: u8, // 0..=9
    pub sfx_volume: u8,        // 0..=15
    pub music_volume: u8,      // 0..=15
    pub usegamma: usize,       // 0..=4 (`usegamma`)

    // Modal message state (`M_StartMessage`)
    message_text: Option<String>,
    message_needs_input: bool,
    message_last_active: bool,
    message_action: PromptAction,
    pending_hud_message: Option<(&'static str, bool)>,
    pending_sound: Option<doom_sim::sound::SfxId>,

    // Cached WAD lumps
    patches: HashMap<&'static str, Vec<u8>>,
    hu_font: [Option<Vec<u8>>; HU_FONTSIZE],
}

impl Menu {
    pub fn load(stack: &WadStack, mode: GameMode) -> Self {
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
            last_on_sound: 0,
            last_on_load: 0,
            last_on_save: 0,
            selected_episode: 1,
            skull_anim_counter: 10,
            which_skull: 0,
            show_messages: true,
            detail_level: 0,
            screen_size: 7, // screenblocks = 10 (standard status bar view)
            mouse_sensitivity: 5,
            sfx_volume: 8,
            music_volume: 8,
            usegamma: 0,
            message_text: None,
            message_needs_input: false,
            message_last_active: false,
            message_action: PromptAction::None,
            pending_hud_message: None,
            pending_sound: None,
            patches,
            hu_font,
        }
    }

    pub fn take_hud_message(&mut self) -> Option<(&'static str, bool)> {
        self.pending_hud_message.take()
    }

    pub fn take_sound(&mut self) -> Option<doom_sim::sound::SfxId> {
        self.pending_sound.take()
    }

    fn toggle_messages(&mut self) {
        self.show_messages = !self.show_messages;
        let msg = if self.show_messages {
            "Messages ON"
        } else {
            "Messages OFF"
        };
        self.pending_hud_message = Some((msg, true));
    }

    fn toggle_detail(&mut self) {
        self.detail_level ^= 1;
        let msg = if self.detail_level == 0 {
            "High detail"
        } else {
            "Low detail"
        };
        self.pending_hud_message = Some((msg, false));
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
        self.active = true;
        self.page = MenuPage::Main;
        self.item_on = self.last_on_main;
        self.pending_sound = Some(doom_sim::sound::SfxId::Swtchn);
    }

    /// Vanilla `M_ClearMenus` (`m_menu.c:1811`).
    pub fn clear_menus(&mut self) {
        self.active = false;
    }

    /// Vanilla `M_Ticker` (`m_menu.c:1834`).
    pub fn tick(&mut self) {
        self.skull_anim_counter -= 1;
        if self.skull_anim_counter <= 0 {
            self.which_skull ^= 1;
            self.skull_anim_counter = 8;
        }
    }

    fn start_message(&mut self, text: String, action: PromptAction, needs_input: bool) {
        self.message_last_active = self.active;
        self.message_text = Some(text);
        self.message_action = action;
        self.message_needs_input = needs_input;
        self.active = true;
    }

    fn save_last_on(&mut self) {
        match self.page {
            MenuPage::Main => self.last_on_main = self.item_on,
            MenuPage::Episode => self.last_on_episode = self.item_on,
            MenuPage::NewGame => self.last_on_newgame = self.item_on,
            MenuPage::Options => self.last_on_options = self.item_on,
            MenuPage::Sound => self.last_on_sound = self.item_on,
            MenuPage::Load => self.last_on_load = self.item_on,
            MenuPage::Save => self.last_on_save = self.item_on,
            MenuPage::ReadThis1 | MenuPage::ReadThis2 => {}
        }
    }

    fn setup_next_menu(&mut self, next: MenuPage) {
        self.save_last_on();
        self.page = next;
        self.item_on = match next {
            MenuPage::Main => self.last_on_main,
            MenuPage::Episode => self.last_on_episode,
            MenuPage::NewGame => self.last_on_newgame,
            MenuPage::Options => self.last_on_options,
            MenuPage::Sound => self.last_on_sound,
            MenuPage::Load => self.last_on_load,
            MenuPage::Save => self.last_on_save,
            MenuPage::ReadThis1 | MenuPage::ReadThis2 => 0,
        };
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
            MenuPage::Sound => Some(MenuPage::Options),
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
            MenuPage::Options => (60, 37),
            MenuPage::Sound => (80, 64),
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
            MenuPage::Options => vec![
                MenuItemDef { status: 1, patch: "M_ENDGAM", alpha_key: 'e' },
                MenuItemDef { status: 1, patch: "M_MESSG", alpha_key: 'm' },
                MenuItemDef { status: 1, patch: "M_DETAIL", alpha_key: 'g' },
                MenuItemDef { status: 2, patch: "M_SCRNSZ", alpha_key: 's' },
                MenuItemDef { status: -1, patch: "", alpha_key: '\0' },
                MenuItemDef { status: 2, patch: "M_MSENS", alpha_key: 'm' },
                MenuItemDef { status: -1, patch: "", alpha_key: '\0' },
                MenuItemDef { status: 1, patch: "M_SVOL", alpha_key: 's' },
            ],
            MenuPage::Sound => vec![
                MenuItemDef { status: 2, patch: "M_SFXVOL", alpha_key: 's' },
                MenuItemDef { status: -1, patch: "", alpha_key: '\0' },
                MenuItemDef { status: 2, patch: "M_MUSVOL", alpha_key: 'm' },
                MenuItemDef { status: -1, patch: "", alpha_key: '\0' },
            ],
            MenuPage::Load | MenuPage::Save => vec![
                MenuItemDef { status: 1, patch: "", alpha_key: '1' },
                MenuItemDef { status: 1, patch: "", alpha_key: '2' },
                MenuItemDef { status: 1, patch: "", alpha_key: '3' },
                MenuItemDef { status: 1, patch: "", alpha_key: '4' },
                MenuItemDef { status: 1, patch: "", alpha_key: '5' },
                MenuItemDef { status: 1, patch: "", alpha_key: '6' },
            ],
            MenuPage::ReadThis1 | MenuPage::ReadThis2 => {
                vec![MenuItemDef { status: 1, patch: "", alpha_key: '\0' }]
            }
        }
    }

    /// Vanilla `M_Responder` (`m_menu.c:1349`).
    pub fn handle_key(
        &mut self,
        key: Key,
        in_game: bool,
        gametic: i32,
    ) -> Option<MenuCommand> {
        // 1. Active modal message takes priority
        if self.message_text.is_some() {
            if self.message_needs_input
                && !matches!(
                    key,
                    Key::Space | Key::Escape | Key::Char('y') | Key::Char('n')
                )
            {
                return None;
            }
            let action = self.message_action;
            self.active = self.message_last_active;
            self.message_text = None;
            self.message_action = PromptAction::None;

            let accepted = key == Key::Char('y');
            self.active = false;

            if accepted {
                return match action {
                    PromptAction::Nightmare => Some(MenuCommand::NewGame {
                        skill: 4,
                        episode: self.selected_episode,
                        map: 1,
                    }),
                    PromptAction::EndGame => {
                        self.save_last_on();
                        Some(MenuCommand::EndGame)
                    }
                    PromptAction::Quit => Some(MenuCommand::Quit),
                    PromptAction::None => None,
                };
            }
            return None;
        }

        // 2. When menu is closed: F-key shortcuts & Escape to open
        if !self.active {
            match key {
                Key::Escape => {
                    self.start_control_panel();
                }
                Key::Minus => {
                    self.screen_size = self.screen_size.saturating_sub(1);
                    self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                }
                Key::Equals => {
                    if self.screen_size < 8 {
                        self.screen_size += 1;
                    }
                    self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                }
                Key::F1 => {
                    self.start_control_panel();
                    self.setup_next_menu(MenuPage::ReadThis1);
                }
                Key::F2 => {
                    self.start_control_panel();
                    if in_game {
                        self.setup_next_menu(MenuPage::Save);
                    } else {
                        self.start_message(SAVEDEAD_MSG.to_string(), PromptAction::None, false);
                    }
                }
                Key::F3 => {
                    self.start_control_panel();
                    self.setup_next_menu(MenuPage::Load);
                }
                Key::F4 => {
                    self.start_control_panel();
                    self.setup_next_menu(MenuPage::Sound);
                }
                Key::F5 => {
                    self.toggle_detail();
                }
                Key::F7 => {
                    if in_game {
                        self.start_message(ENDGAME_MSG.to_string(), PromptAction::EndGame, true);
                    }
                }
                Key::F8 => {
                    self.toggle_messages();
                }
                Key::F10 => {
                    self.prompt_quit(gametic);
                }
                Key::F11 => {
                    self.usegamma = (self.usegamma + 1) % super::NUM_GAMMA_LEVELS;
                    let msg = match self.usegamma {
                        0 => "Gamma correction OFF",
                        1 => "Gamma correction level 1",
                        2 => "Gamma correction level 2",
                        3 => "Gamma correction level 3",
                        _ => "Gamma correction level 4",
                    };
                    self.pending_hud_message = Some((msg, true));
                }
                _ => {}
            }
            return None;
        }

        // 3. Menu is active: navigation & activation
        let items = self.page_items();
        let num_items = items.len();
        if num_items == 0 {
            return None;
        }

        match key {
            Key::Down => {
                loop {
                    self.item_on = (self.item_on + 1) % num_items;
                    if items[self.item_on].status != -1 {
                        break;
                    }
                }
                self.pending_sound = Some(doom_sim::sound::SfxId::Pstop);
            }
            Key::Up => {
                loop {
                    self.item_on = if self.item_on == 0 {
                        num_items - 1
                    } else {
                        self.item_on - 1
                    };
                    if items[self.item_on].status != -1 {
                        break;
                    }
                }
                self.pending_sound = Some(doom_sim::sound::SfxId::Pstop);
            }
            Key::Left => {
                if items[self.item_on].status == 2 {
                    self.adjust_slider(0);
                    self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                }
            }
            Key::Right => {
                if items[self.item_on].status == 2 {
                    self.adjust_slider(1);
                    self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                }
            }
            Key::Enter => {
                if items[self.item_on].status == 2 {
                    self.adjust_slider(1);
                    self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
                } else if items[self.item_on].status == 1 {
                    self.pending_sound = Some(doom_sim::sound::SfxId::Pistol);
                    return self.activate_item(in_game, gametic);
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
                    if items[i].alpha_key == ch && items[i].status != -1 {
                        self.item_on = i;
                        return None;
                    }
                }
                for i in 0..=self.item_on {
                    if items[i].alpha_key == ch && items[i].status != -1 {
                        self.item_on = i;
                        return None;
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn adjust_slider(&mut self, dir: u8) {
        match (self.page, self.item_on) {
            (MenuPage::Options, 3) => {
                if dir == 0 {
                    self.screen_size = self.screen_size.saturating_sub(1);
                } else if self.screen_size < 8 {
                    self.screen_size += 1;
                }
            }
            (MenuPage::Options, 5) => {
                if dir == 0 {
                    self.mouse_sensitivity = self.mouse_sensitivity.saturating_sub(1);
                } else if self.mouse_sensitivity < 9 {
                    self.mouse_sensitivity += 1;
                }
            }
            (MenuPage::Sound, 0) => {
                if dir == 0 {
                    self.sfx_volume = self.sfx_volume.saturating_sub(1);
                } else if self.sfx_volume < 15 {
                    self.sfx_volume += 1;
                }
                self.pending_sound = Some(doom_sim::sound::SfxId::Stnmov);
            }
            (MenuPage::Sound, 2) => {
                if dir == 0 {
                    self.music_volume = self.music_volume.saturating_sub(1);
                } else if self.music_volume < 15 {
                    self.music_volume += 1;
                }
            }
            _ => {}
        }
    }

    fn prompt_quit(&mut self, gametic: i32) {
        let count = QUIT_MESSAGES.len().saturating_sub(1).max(1);
        let idx = ((gametic.unsigned_abs() as usize) % count) + 1;
        let msg = format!("{}\n\n{}", QUIT_MESSAGES[idx.min(QUIT_MESSAGES.len() - 1)], DOSY);
        self.start_message(msg, PromptAction::Quit, true);
    }

    fn activate_item(&mut self, in_game: bool, gametic: i32) -> Option<MenuCommand> {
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
                2 => self.setup_next_menu(MenuPage::Load),
                3 => {
                    if !in_game {
                        self.start_message(SAVEDEAD_MSG.to_string(), PromptAction::None, false);
                    } else {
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
                if skill == 4 {
                    self.start_message(NIGHTMARE_MSG.to_string(), PromptAction::Nightmare, true);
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
            MenuPage::Options => match self.item_on {
                0 => {
                    if in_game {
                        self.start_message(ENDGAME_MSG.to_string(), PromptAction::EndGame, true);
                    }
                }
                1 => self.toggle_messages(),
                2 => self.toggle_detail(),
                7 => self.setup_next_menu(MenuPage::Sound),
                _ => {}
            },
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
            MenuPage::Sound | MenuPage::Load | MenuPage::Save => {}
        }
        None
    }

    /// Draw `TITLEPIC` for `GameState::DemoScreen`.
    pub fn draw_title(&self, fb: &mut Framebuffer) {
        if let Some(p) = self.patches.get("TITLEPIC") {
            fb.draw_patch(0, 0, p);
        } else {
            fb.clear(0);
        }
    }

    fn draw_patch(&self, fb: &mut Framebuffer, x: i32, y: i32, name: &str) {
        if let Some(p) = self.patches.get(name) {
            fb.draw_patch(x, y, p);
        }
    }

    fn draw_thermo(&self, fb: &mut Framebuffer, x: i32, y: i32, width: i32, dot: i32) {
        let mut xx = x;
        self.draw_patch(fb, xx, y, "M_THERML");
        xx += 8;
        for _ in 0..width {
            self.draw_patch(fb, xx, y, "M_THERMM");
            xx += 8;
        }
        self.draw_patch(fb, xx, y, "M_THERMR");
        self.draw_patch(fb, (x + 8) + dot * 8, y, "M_THERMO");
    }

    fn draw_save_load_border(&self, fb: &mut Framebuffer, mut x: i32, y: i32) {
        self.draw_patch(fb, x - 8, y + 7, "M_LSLEFT");
        for _ in 0..24 {
            self.draw_patch(fb, x, y + 7, "M_LSCNTR");
            x += 8;
        }
        self.draw_patch(fb, x, y + 7, "M_LSRGHT");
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

    fn write_text(&self, fb: &mut Framebuffer, x: i32, y: i32, s: &str) {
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
                if cx + w > SCREEN_WIDTH as i32 {
                    break;
                }
                fb.draw_patch(cx, cy, p);
                cx += w;
            } else {
                cx += 4;
            }
        }
    }

    /// Vanilla `M_Drawer` (`m_menu.c:1740`).
    pub fn draw(&self, fb: &mut Framebuffer) {
        // 1. Centered modal message
        if let Some(msg) = &self.message_text {
            let line_h = self.font_line_height();
            let mut y = 100 - self.string_height(msg) / 2;
            for line in msg.split('\n') {
                let x = 160 - self.string_width(line) / 2;
                self.write_text(fb, x, y, line);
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
                self.draw_patch(fb, 94, 2, "M_DOOM");
            }
            MenuPage::Episode => {
                self.draw_patch(fb, 54, 38, "M_EPISOD");
            }
            MenuPage::NewGame => {
                self.draw_patch(fb, 96, 14, "M_NEWG");
                self.draw_patch(fb, 54, 38, "M_SKILL");
            }
            MenuPage::Options => {
                self.draw_patch(fb, 108, 15, "M_OPTTTL");
                let detail_patch = if self.detail_level == 0 {
                    "M_GDHIGH"
                } else {
                    "M_GDLOW"
                };
                self.draw_patch(fb, ox + 175, oy + LINE_HEIGHT * 2, detail_patch);
                let msg_patch = if self.show_messages {
                    "M_MSGON"
                } else {
                    "M_MSGOFF"
                };
                self.draw_patch(fb, ox + 120, oy + LINE_HEIGHT * 1, msg_patch);
                self.draw_thermo(fb, ox, oy + LINE_HEIGHT * 4, 9, self.screen_size as i32);
                self.draw_thermo(
                    fb,
                    ox,
                    oy + LINE_HEIGHT * 6,
                    10,
                    self.mouse_sensitivity as i32,
                );
            }
            MenuPage::Sound => {
                self.draw_patch(fb, 60, 38, "M_SVOL");
                self.draw_thermo(fb, ox, oy + LINE_HEIGHT * 1, 16, self.sfx_volume as i32);
                self.draw_thermo(fb, ox, oy + LINE_HEIGHT * 3, 16, self.music_volume as i32);
            }
            MenuPage::Load => {
                self.draw_patch(fb, 72, 28, "M_LOADG");
                for i in 0..6 {
                    let y = oy + LINE_HEIGHT * i;
                    self.draw_save_load_border(fb, ox, y);
                    self.write_text(fb, ox, y, EMPTY_SLOT);
                }
            }
            MenuPage::Save => {
                self.draw_patch(fb, 72, 28, "M_SAVEG");
                for i in 0..6 {
                    let y = oy + LINE_HEIGHT * i;
                    self.draw_save_load_border(fb, ox, y);
                    self.write_text(fb, ox, y, EMPTY_SLOT);
                }
            }
            MenuPage::ReadThis1 => {
                if self.mode == GameMode::Commercial || !self.patches.contains_key("HELP1") {
                    self.draw_patch(fb, 0, 0, "HELP");
                } else {
                    self.draw_patch(fb, 0, 0, "HELP1");
                }
            }
            MenuPage::ReadThis2 => {
                if self.has_episode4 || !self.patches.contains_key("HELP2") {
                    self.draw_patch(fb, 0, 0, "CREDIT");
                } else {
                    self.draw_patch(fb, 0, 0, "HELP2");
                }
            }
        }

        // 3. Menu item patches
        let items = self.page_items();
        let mut y = oy;
        for item in &items {
            if !item.patch.is_empty() {
                self.draw_patch(fb, ox, y, item.patch);
            }
            y += LINE_HEIGHT;
        }

        // 4. Animated skull cursor
        let skull = if self.which_skull == 0 {
            "M_SKULL1"
        } else {
            "M_SKULL2"
        };
        self.draw_patch(
            fb,
            ox + SKULL_X_OFF,
            oy - 5 + (self.item_on as i32) * LINE_HEIGHT,
            skull,
        );
    }
}
