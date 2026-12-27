use crate::compat::CompatFlags;
use crate::demo::TicCmd;
use crate::game_tables::GameTables;
use crate::info::{MobjType, StateNum};
use crate::player::{BT_ATTACK, BT_USE};
use crate::umapinfo::{FinaleMode, InterText, MapInfo};

pub const TICRATE: i32 = 35;
pub const SHOWNEXTLOCDELAY: i32 = 4;

/// Boom finale text timing (`f_finale.c:57-60`).
const TEXTSPEED: f32 = 3.0;
const TEXTWAIT: f32 = 250.0;
const NEWTEXTSPEED: f32 = 0.01;
const NEWTEXTWAIT: f32 = 1000.0;

/// Shared `WI_checkForAccelerate` edge detector (`wi_stuff.c:1977-2006`).
fn check_for_accelerate(cmd: &TicCmd, attackdown: &mut bool, usedown: &mut bool) -> bool {
    let mut accelerate = false;
    if (cmd.buttons & BT_ATTACK) != 0 {
        if !*attackdown {
            accelerate = true;
        }
        *attackdown = true;
    } else {
        *attackdown = false;
    }
    if (cmd.buttons & BT_USE) != 0 {
        if !*usedown {
            accelerate = true;
        }
        *usedown = true;
    } else {
        *usedown = false;
    }
    accelerate
}

/// Doom 1 par times in seconds (`g_game.c`: `pars[4][10]`, indexed `[episode][map]`).
pub const PARS: [[i32; 10]; 4] = [
    [0; 10],
    [0, 30, 75, 120, 90, 165, 180, 180, 30, 165],
    [0, 90, 90, 90, 120, 90, 360, 240, 30, 170],
    [0, 90, 45, 90, 150, 90, 90, 165, 30, 135],
];

/// Doom II par times in seconds (`g_game.c`: `cpars[32]`).
pub const CPARS: [i32; 32] = [
    30, 90, 120, 120, 90, 150, 120, 120, 270, 90,
    210, 150, 150, 150, 210, 150, 420, 150, 210, 150,
    240, 150, 180, 150, 150, 300, 330, 420, 300, 180,
    120, 30,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Doom1,
    Commercial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    Level,
    Intermission,
    Finale,
    DemoScreen,
}

/// Vanilla Doom II `G_WorldDone` (`g_game.c`): checks if a text finale screen plays
/// after the intermission for `current_map`.
pub fn needs_commercial_finale(mode: GameMode, current_map: u8, exit: ExitKind) -> bool {
    if mode != GameMode::Commercial {
        return false;
    }
    matches!(
        (current_map, exit),
        (6, _) | (11, _) | (20, _) | (30, _) | (15, ExitKind::Secret) | (31, ExitKind::Secret)
    )
}

/// Source of the text-length used by a commercial finale screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinaleText {
    Custom(usize),
    LegacyCommercial,
    TheEnd,
}

/// Result of `G_WorldDone` finale selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinaleDecision {
    NextMap,
    StartFinale(FinaleText),
}

/// Select whether exiting `current_map` starts a finale screen after the
/// intermission. UMAPINFO intertext/finale overrides take priority over the
/// built-in commercial text screens.
pub fn prepare_finale(
    mode: GameMode,
    current_map: u8,
    exit: ExitKind,
    map_info: Option<&MapInfo>,
) -> FinaleDecision {
    if let Some(info) = map_info.filter(|info| info.present) {
        let secret = exit == ExitKind::Secret;
        let override_text = if secret {
            info.intertext_secret.as_ref()
        } else {
            info.intertext.as_ref()
        };
        if let Some(text) = override_text {
            return match text {
                InterText::Clear => FinaleDecision::NextMap,
                InterText::Text(t) => {
                    FinaleDecision::StartFinale(FinaleText::Custom(t.len()))
                }
            };
        }
        if info.finale >= FinaleMode::Standard && !secret {
            let source = match mode {
                GameMode::Commercial
                    if matches!(current_map, 6 | 11 | 20 | 30 | 15 | 31) =>
                {
                    FinaleText::LegacyCommercial
                }
                _ => FinaleText::TheEnd,
            };
            return FinaleDecision::StartFinale(source);
        }
    }
    if needs_commercial_finale(mode, current_map, exit) {
        FinaleDecision::StartFinale(FinaleText::LegacyCommercial)
    } else {
        FinaleDecision::NextMap
    }
}

/// BEX string keys for the Doom II cast call names, parallel to [`CAST_ORDER`].
pub const CAST_NAME_KEYS: [&str; 17] = [
    "CC_ZOMBIE",
    "CC_SHOTGUN",
    "CC_HEAVY",
    "CC_IMP",
    "CC_DEMON",
    "CC_LOST",
    "CC_CACO",
    "CC_HELL",
    "CC_BARON",
    "CC_ARACH",
    "CC_PAIN",
    "CC_REVEN",
    "CC_MANCU",
    "CC_ARCH",
    "CC_SPIDER",
    "CC_CYBER",
    "CC_HERO",
];

/// BEX string keys for the Doom 1 cast call names (DSDA `castorder_d1`).
pub const CAST_NAME_KEYS_DOOM1: [&str; 10] = [
    "CC_ZOMBIE",
    "CC_SHOTGUN",
    "CC_IMP",
    "CC_DEMON",
    "CC_LOST",
    "CC_CACO",
    "CC_BARON",
    "CC_SPIDER",
    "CC_CYBER",
    "CC_HERO",
];

/// Vanilla Doom II `castorder[]` (`doom_og/f_finale.c:356-376`).
pub const CAST_ORDER: [(&str, MobjType); 17] = [
    ("ZOMBIEMAN", MobjType::MT_POSSESSED),
    ("SHOTGUN GUY", MobjType::MT_SHOTGUY),
    ("HEAVY WEAPON DUDE", MobjType::MT_CHAINGUY),
    ("IMP", MobjType::MT_TROOP),
    ("DEMON", MobjType::MT_SERGEANT),
    ("LOST SOUL", MobjType::MT_SKULL),
    ("CACODEMON", MobjType::MT_HEAD),
    ("HELL KNIGHT", MobjType::MT_KNIGHT),
    ("BARON OF HELL", MobjType::MT_BRUISER),
    ("ARACHNOTRON", MobjType::MT_BABY),
    ("PAIN ELEMENTAL", MobjType::MT_PAIN),
    ("REVENANT", MobjType::MT_UNDEAD),
    ("MANCUBUS", MobjType::MT_FATSO),
    ("ARCH-VILE", MobjType::MT_VILE),
    ("THE SPIDER MASTERMIND", MobjType::MT_SPIDER),
    ("THE CYBERDEMON", MobjType::MT_CYBORG),
    ("OUR HERO", MobjType::MT_PLAYER),
];

/// DSDA `castorder_d1` (`prboom2/src/f_finale.c:471-482`).
pub const CAST_ORDER_DOOM1: [(&str, MobjType); 10] = [
    ("ZOMBIEMAN", MobjType::MT_POSSESSED),
    ("SHOTGUN GUY", MobjType::MT_SHOTGUY),
    ("IMP", MobjType::MT_TROOP),
    ("DEMON", MobjType::MT_SERGEANT),
    ("LOST SOUL", MobjType::MT_SKULL),
    ("CACODEMON", MobjType::MT_HEAD),
    ("BARON OF HELL", MobjType::MT_BRUISER),
    ("THE SPIDER MASTERMIND", MobjType::MT_SPIDER),
    ("THE CYBERDEMON", MobjType::MT_CYBORG),
    ("OUR HERO", MobjType::MT_PLAYER),
];

fn cast_order(mode: GameMode) -> &'static [(&'static str, MobjType)] {
    if mode == GameMode::Commercial {
        &CAST_ORDER
    } else {
        &CAST_ORDER_DOOM1
    }
}

/// Deterministic finale state (`f_finale.c`: `F_StartFinale` / `F_Ticker`).
#[derive(Debug, Clone, Copy)]
pub struct Finale {
    pub mode: GameMode,
    pub episode: u8,
    /// `0` = text screen (`F_TextWrite`), `1` = Doom 1 end picture / bunny scroll, `2` = Doom II cast call.
    pub stage: u8,
    pub count: i32,
    pub current_map: u8,
    pub next_map: u8,
    text_len: usize,
    /// Boom `F_Ticker` finaletext wait stage (`f_finale.c:293-300`).
    midstage: bool,
    /// Shared `WI_checkForAccelerate` latch (`f_finale.c:335`).
    acceleratestage: bool,
    // Doom II Cast Call (`f_finale.c:383-485`)
    pub cast_num: usize,
    pub cast_state: StateNum,
    pub cast_tics: i32,
    pub cast_death: bool,
    pub cast_frames: i32,
    pub cast_onmelee: bool,
    pub cast_attacking: bool,
    /// Pending global `S_StartSound(NULL, ...)` from the cast call.
    pending_sound: Option<crate::sound::SfxId>,
}

/// Vanilla `F_CastTicker` sound hacks (`doom_og/f_finale.c:427-449`).
fn cast_state_sound(state: StateNum) -> Option<crate::sound::SfxId> {
    use crate::sound::SfxId;
    match state {
        StateNum::S_PLAY_ATK1 => Some(SfxId::Dshtgn),
        StateNum::S_POSS_ATK2 => Some(SfxId::Pistol),
        StateNum::S_SPOS_ATK2 => Some(SfxId::Shotgn),
        StateNum::S_VILE_ATK2 => Some(SfxId::Vilatk),
        StateNum::S_SKEL_FIST2 => Some(SfxId::Skeswg),
        StateNum::S_SKEL_FIST4 => Some(SfxId::Skepch),
        StateNum::S_SKEL_MISS2 => Some(SfxId::Skeatk),
        StateNum::S_FATT_ATK8 | StateNum::S_FATT_ATK5 | StateNum::S_FATT_ATK2 => {
            Some(SfxId::Firsht)
        }
        StateNum::S_CPOS_ATK2 | StateNum::S_CPOS_ATK3 | StateNum::S_CPOS_ATK4 => {
            Some(SfxId::Shotgn)
        }
        StateNum::S_TROO_ATK3 => Some(SfxId::Claw),
        StateNum::S_SARG_ATK2 => Some(SfxId::Sgtatk),
        StateNum::S_BOSS_ATK2 | StateNum::S_BOS2_ATK2 | StateNum::S_HEAD_ATK2 => {
            Some(SfxId::Firsht)
        }
        StateNum::S_SKULL_ATK2 => Some(SfxId::Sklatk),
        StateNum::S_SPID_ATK2 | StateNum::S_SPID_ATK3 => Some(SfxId::Shotgn),
        StateNum::S_BSPI_ATK2 => Some(SfxId::Plasma),
        StateNum::S_CYBER_ATK2 | StateNum::S_CYBER_ATK4 | StateNum::S_CYBER_ATK6 => {
            Some(SfxId::Rlaunc)
        }
        StateNum::S_PAIN_ATK3 => Some(SfxId::Sklatk),
        _ => None,
    }
}

impl Finale {
    pub const fn start(current_map: u8, next_map: u8) -> Self {
        Self {
            mode: GameMode::Commercial,
            episode: 1,
            stage: 0,
            count: 0,
            current_map,
            next_map,
            text_len: 0,
            midstage: false,
            acceleratestage: false,
            cast_num: 0,
            cast_state: StateNum::S_NULL,
            cast_tics: 0,
            cast_death: false,
            cast_frames: 0,
            cast_onmelee: false,
            cast_attacking: false,
            pending_sound: None,
        }
    }

    pub const fn start_doom1(episode: u8, current_map: u8, text_len: usize) -> Self {
        Self {
            mode: GameMode::Doom1,
            episode,
            stage: 0,
            count: 0,
            current_map,
            next_map: current_map,
            text_len,
            midstage: false,
            acceleratestage: false,
            cast_num: 0,
            cast_state: StateNum::S_NULL,
            cast_tics: 0,
            cast_death: false,
            cast_frames: 0,
            cast_onmelee: false,
            cast_attacking: false,
            pending_sound: None,
        }
    }

    /// Install the commercial finale text length used by Boom's wait timer.
    pub fn with_text_len(mut self, text_len: usize) -> Self {
        self.text_len = text_len;
        self
    }

    /// Whether Boom's finale text has advanced to the mid-stage wait.
    pub fn midstage(&self) -> bool {
        self.midstage
    }

    fn start_cast(&mut self, tables: &GameTables) {
        self.stage = 2;
        self.cast_num = 0;
        let mt = cast_order(self.mode)[0].1 as usize;
        self.cast_state = tables.mobjinfo[mt].seestate;
        self.cast_tics = tables.states[self.cast_state as usize].tics;
        self.cast_death = false;
        self.cast_frames = 0;
        self.cast_onmelee = false;
        self.cast_attacking = false;
    }

    fn cast_ticker(&mut self, cmd: &TicCmd, tables: &GameTables) {
        let order = cast_order(self.mode);
        // Allow player button press to kill current cast member (`F_CastResponder`).
        if !self.cast_death && cmd.buttons != 0 {
            self.cast_death = true;
            let mt = order[self.cast_num].1 as usize;
            self.cast_state = tables.mobjinfo[mt].deathstate;
            self.cast_tics = tables.states[self.cast_state as usize].tics;
            self.cast_frames = 0;
            self.cast_attacking = false;
            let deathsound = tables.mobjinfo[mt].deathsound;
            if deathsound != crate::sound::SfxId::None {
                self.pending_sound = Some(deathsound);
            }
            return;
        }

        self.cast_tics -= 1;
        if self.cast_tics > 0 {
            return;
        }

        let cur_tics = tables.states[self.cast_state as usize].tics;
        let cur_next = tables.states[self.cast_state as usize].nextstate;
        if cur_tics == -1 || cur_next == StateNum::S_NULL {
            // Switch to next cast member.
            self.cast_num = (self.cast_num + 1) % order.len();
            self.cast_death = false;
            let mt = order[self.cast_num].1 as usize;
            let seesound = tables.mobjinfo[mt].seesound;
            if seesound != crate::sound::SfxId::None {
                self.pending_sound = Some(seesound);
            }
            self.cast_state = tables.mobjinfo[mt].seestate;
            self.cast_frames = 0;
        } else if self.cast_state == StateNum::S_PLAY_ATK1 {
            self.cast_attacking = false;
            let mt = order[self.cast_num].1 as usize;
            self.cast_state = tables.mobjinfo[mt].seestate;
            self.cast_frames = 0;
        } else {
            let st = cur_next;
            self.cast_state = st;
            self.cast_frames += 1;
            if let Some(sfx) = cast_state_sound(st) {
                self.pending_sound = Some(sfx);
            }
        }

        if self.cast_frames == 12 {
            // Go into attack frame.
            self.cast_attacking = true;
            let mt = order[self.cast_num].1 as usize;
            if self.cast_onmelee {
                self.cast_state = tables.mobjinfo[mt].meleestate;
            } else {
                self.cast_state = tables.mobjinfo[mt].missilestate;
            }
            self.cast_onmelee = !self.cast_onmelee;
            if self.cast_state == StateNum::S_NULL {
                self.cast_state = if self.cast_onmelee {
                    tables.mobjinfo[mt].meleestate
                } else {
                    tables.mobjinfo[mt].missilestate
                };
            }
            if self.cast_state == StateNum::S_NULL {
                self.cast_state = tables.mobjinfo[mt].seestate;
                self.cast_attacking = false;
            }
        }

        if self.cast_attacking {
            let mt = order[self.cast_num].1 as usize;
            if self.cast_frames == 24 || self.cast_state == tables.mobjinfo[mt].seestate {
                self.cast_attacking = false;
                self.cast_frames = 0;
                self.cast_state = tables.mobjinfo[mt].seestate;
            }
        }

        self.cast_tics = tables.states[self.cast_state as usize].tics;
        if self.cast_tics == -1 {
            self.cast_tics = 15;
        }
    }

    /// Pending global `S_StartSound(NULL, ...)` emitted by the cast call.
    pub fn take_sound(&mut self) -> Option<crate::sound::SfxId> {
        self.pending_sound.take()
    }

    /// Vanilla `F_Ticker` (`f_finale.c:207-249`) for multiplayer: checks any active player's buttons.
    pub fn tick_mp(
        &mut self,
        cmds: &[Option<TicCmd>; crate::player::MAXPLAYERS],
        tables: &GameTables,
    ) -> bool {
        let mut merged = TicCmd::default();
        for c in cmds.iter().flatten() {
            merged.buttons |= c.buttons;
        }
        self.tick(&merged, tables)
    }

    /// Boom `Get_TextSpeed` (`f_finale.c:296-300`): the first button press
    /// switches the text screen to its mid-stage wait, and later presses
    /// accelerate out of that wait.
    fn get_text_speed_boom(&mut self) -> f32 {
        if self.midstage {
            NEWTEXTSPEED
        } else if self.acceleratestage {
            self.midstage = true;
            self.acceleratestage = false;
            NEWTEXTSPEED
        } else {
            TEXTSPEED
        }
    }

    fn tick_boom_commercial_inner(&mut self, cmd: &TicCmd, tables: &GameTables) -> bool {
        self.count += 1;
        if self.stage == 2 {
            self.cast_ticker(cmd, tables);
            return false;
        }
        let speed = self.get_text_speed_boom();
        let wait = if self.midstage {
            NEWTEXTWAIT
        } else {
            TEXTWAIT
        };
        let time_done = (self.count as f32) > (self.text_len as f32) * speed + wait;
        if time_done || (self.midstage && self.acceleratestage) {
            if self.midstage {
                if self.current_map == 30 {
                    self.start_cast(tables);
                } else {
                    return true;
                }
            }
        }
        false
    }

    /// Boom `F_Ticker` (`f_finale.c:323-374`) for single-player commercial
    /// finales. `demo_compatibility` is clear at cl9, so the text screen uses
    /// `WI_checkForAccelerate` and `Get_TextSpeed` instead of Vanilla's
    /// `finalecount > 50` button check.
    pub fn tick_boom_commercial(
        &mut self,
        cmd: &TicCmd,
        attackdown: &mut bool,
        usedown: &mut bool,
        tables: &GameTables,
    ) -> bool {
        if check_for_accelerate(cmd, attackdown, usedown) {
            self.acceleratestage = true;
        }
        self.tick_boom_commercial_inner(cmd, tables)
    }

    /// Boom `F_Ticker` for multiplayer commercial finales.
    pub fn tick_mp_boom(
        &mut self,
        cmds: &[Option<TicCmd>; crate::player::MAXPLAYERS],
        players: &mut [crate::player::PlayerBody; crate::player::MAXPLAYERS],
        playeringame: [bool; crate::player::MAXPLAYERS],
        tables: &GameTables,
    ) -> bool {
        let mut merged = TicCmd::default();
        for i in 0..crate::player::MAXPLAYERS {
            if !playeringame[i] {
                continue;
            }
            let Some(cmd) = cmds[i].as_ref() else {
                continue;
            };
            merged.buttons |= cmd.buttons;
            if check_for_accelerate(cmd, &mut players[i].attackdown, &mut players[i].usedown) {
                self.acceleratestage = true;
            }
        }
        self.tick_boom_commercial_inner(&merged, tables)
    }

    /// Vanilla `F_Ticker` (`f_finale.c:207-249`): returns `true` when `ga_worlddone` fires.
    pub fn tick(&mut self, cmd: &TicCmd, tables: &GameTables) -> bool {
        if self.mode == GameMode::Commercial {
            if self.stage == 2 {
                self.cast_ticker(cmd, tables);
                return false;
            }
            let done = self.count > 50 && cmd.buttons != 0;
            self.count += 1;
            if done && self.current_map == 30 {
                self.start_cast(tables);
                return false;
            }
            return done;
        }

        self.count += 1;
        // `TEXTSPEED = 3`, `TEXTWAIT = 250` (`f_finale.c:241`)
        if self.stage == 0 && self.count > (self.text_len as i32) * 3 + 250 {
            self.count = 0;
            self.stage = 1;
        }
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameAction {
    Nothing,
    Completed,
    WorldDone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitKind {
    Normal,
    Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WiPhase {
    StatCount,
    ShowNextLoc,
    NoState,
}

/// Deterministic single-player intermission state machine (`wi_stuff.c`).
#[derive(Debug, Clone, Copy)]
pub struct Intermission {
    mode: GameMode,
    episode: u8,
    didsecret: bool,
    phase: WiPhase,
    sp_state: i32,
    acceleratestage: bool,
    cnt: i32,
    cnt_pause: i32,
    cnt_kills: i32,
    cnt_items: i32,
    cnt_secret: i32,
    cnt_time: i32,
    cnt_par: i32,
    target_kills_pct: i32,
    target_items_pct: i32,
    target_secret_pct: i32,
    target_time_sec: i32,
    target_par_sec: i32,
    pub current_map: u8,
    pub next_map: u8,
    pub next_episode: u8,
    bcnt: i32,
    pending_sound: Option<crate::sound::SfxId>,
    // --- Multiplayer / Netgame intermission state (`wi_stuff.c`) ---
    pub netgame: bool,
    pub deathmatch: u8,
    pub playeringame: [bool; crate::player::MAXPLAYERS],
    ng_state: i32,
    dm_state: i32,
    dofrags: bool,
    pub ng_kills: [i32; crate::player::MAXPLAYERS],
    pub ng_items: [i32; crate::player::MAXPLAYERS],
    pub ng_secret: [i32; crate::player::MAXPLAYERS],
    pub ng_frags: [i32; crate::player::MAXPLAYERS],
    target_ng_kills: [i32; crate::player::MAXPLAYERS],
    target_ng_items: [i32; crate::player::MAXPLAYERS],
    target_ng_secret: [i32; crate::player::MAXPLAYERS],
    target_ng_frags: [i32; crate::player::MAXPLAYERS],
    pub dm_frags: [[i32; crate::player::MAXPLAYERS]; crate::player::MAXPLAYERS],
    pub dm_totals: [i32; crate::player::MAXPLAYERS],
    target_dm_frags: [[i32; crate::player::MAXPLAYERS]; crate::player::MAXPLAYERS],
    target_dm_totals: [i32; crate::player::MAXPLAYERS],
}

impl Intermission {
    /// Vanilla `WI_Start` + `WI_initStats` (`wi_stuff.c`).
    pub fn start(
        tables: &GameTables,
        mode: GameMode,
        episode: u8,
        current_map: u8,
        exit: ExitKind,
        didsecret: bool,
        level_time_tics: i32,
        kills: i32,
        max_kills: i32,
        items: i32,
        max_items: i32,
        secrets: i32,
        max_secrets: i32,
        compat: CompatFlags,
        map_info: Option<&MapInfo>,
    ) -> Self {
        let (next_episode, next_map) =
            compute_next_map_with_info(mode, episode, current_map, exit, compat, map_info);
        let par_sec = if let Some(info) = map_info.filter(|info| info.present) {
            info.partime_sec.unwrap_or(0).max(0)
        } else if mode == GameMode::Commercial {
            tables
                .cpars
                .get(current_map.saturating_sub(1) as usize)
                .copied()
                .unwrap_or(30)
        } else if episode == 4
            && compat.contains(CompatFlags::PARS_OVERFLOW_CL3)
            && (1..=9).contains(&current_map)
        {
            // Vanilla Ultimate Doom bug (`g_game.c:1119`): `pars[4][gamemap]`
            // overflows out of `pars[4][10]` into `cpars[gamemap - 1]`.
            tables
                .cpars
                .get((current_map - 1) as usize)
                .copied()
                .unwrap_or(0)
        } else {
            tables
                .pars
                .get(episode as usize)
                .and_then(|ep| ep.get(current_map as usize))
                .copied()
                .unwrap_or(0)
        };

        let mk = max_kills.max(1);
        let mi = max_items.max(1);
        let ms = max_secrets.max(1);

        Self {
            mode,
            episode,
            didsecret,
            phase: WiPhase::StatCount,
            sp_state: 1,
            acceleratestage: false,
            cnt: 0,
            cnt_pause: TICRATE,
            cnt_kills: -1,
            cnt_items: -1,
            cnt_secret: -1,
            cnt_time: -1,
            cnt_par: -1,
            target_kills_pct: (kills * 100) / mk,
            target_items_pct: (items * 100) / mi,
            target_secret_pct: (secrets * 100) / ms,
            target_time_sec: level_time_tics / TICRATE,
            target_par_sec: par_sec,
            current_map,
            next_map,
            next_episode,
            bcnt: 0,
            pending_sound: None,
            netgame: false,
            deathmatch: 0,
            playeringame: [true, false, false, false],
            ng_state: 1,
            dm_state: 1,
            dofrags: false,
            ng_kills: [0; crate::player::MAXPLAYERS],
            ng_items: [0; crate::player::MAXPLAYERS],
            ng_secret: [0; crate::player::MAXPLAYERS],
            ng_frags: [0; crate::player::MAXPLAYERS],
            target_ng_kills: [0; crate::player::MAXPLAYERS],
            target_ng_items: [0; crate::player::MAXPLAYERS],
            target_ng_secret: [0; crate::player::MAXPLAYERS],
            target_ng_frags: [0; crate::player::MAXPLAYERS],
            dm_frags: [[0; crate::player::MAXPLAYERS]; crate::player::MAXPLAYERS],
            dm_totals: [0; crate::player::MAXPLAYERS],
            target_dm_frags: [[0; crate::player::MAXPLAYERS]; crate::player::MAXPLAYERS],
            target_dm_totals: [0; crate::player::MAXPLAYERS],
        }
    }

    /// Vanilla `WI_Start` for netgame / deathmatch (`wi_stuff.c:1796-1850`).
    #[allow(clippy::too_many_arguments)]
    pub fn start_netgame(
        tables: &GameTables,
        mode: GameMode,
        episode: u8,
        current_map: u8,
        exit: ExitKind,
        didsecret: bool,
        level_time_tics: i32,
        players: &[crate::player::PlayerBody; crate::player::MAXPLAYERS],
        playeringame: [bool; crate::player::MAXPLAYERS],
        netgame: bool,
        deathmatch: u8,
        max_kills: i32,
        max_items: i32,
        max_secrets: i32,
        compat: CompatFlags,
        dofrags_accum: &mut i32,
        map_info: Option<&MapInfo>,
    ) -> Self {
        let mk = max_kills.max(1);
        let mi = max_items.max(1);
        let ms = max_secrets.max(1);
        let mut wi = Self::start(
            tables,
            mode,
            episode,
            current_map,
            exit,
            didsecret,
            level_time_tics,
            players[0].kill_count as i32,
            mk,
            players[0].item_count as i32,
            mi,
            players[0].secret_count as i32,
            ms,
            compat,
            map_info,
        );
        wi.netgame = netgame;
        wi.deathmatch = deathmatch;
        wi.playeringame = playeringame;
        // Vanilla `wi_stuff.c` (`chocolate-doom/wi_stuff.c:1087,1108-1111`;
        // `prboom2/src/wi_stuff.c:1477,1518-1520`): `dofrags` is a file-static
        // int accumulated across intermissions (`dofrags += WI_fragSum(i)`) and
        // only normalized to 0/1, never reset. Once any coop map produces a
        // nonzero player frag sum, later maps keep showing counting frags even
        // after `G_DoLoadLevel` clears each player's `frags` array.
        if netgame && deathmatch == 0 {
            for i in 0..crate::player::MAXPLAYERS {
                if !playeringame[i] {
                    continue;
                }
                let mut sum = 0i32;
                for j in 0..crate::player::MAXPLAYERS {
                    if playeringame[j] {
                        if i != j {
                            sum += players[i].frags[j];
                        } else {
                            sum -= players[i].frags[j];
                        }
                    }
                }
                *dofrags_accum += sum;
            }
            *dofrags_accum = i32::from(*dofrags_accum != 0);
        }
        for i in 0..crate::player::MAXPLAYERS {
            if !playeringame[i] {
                continue;
            }
            wi.target_ng_kills[i] = (players[i].kill_count as i32 * 100) / mk;
            wi.target_ng_items[i] = (players[i].item_count as i32 * 100) / mi;
            wi.target_ng_secret[i] = (players[i].secret_count as i32 * 100) / ms;
            let mut sum = 0i32;
            for j in 0..crate::player::MAXPLAYERS {
                if playeringame[j] {
                    wi.target_dm_frags[i][j] = players[i].frags[j];
                    if i != j {
                        sum += players[i].frags[j];
                    } else {
                        sum -= players[i].frags[j];
                    }
                }
            }
            wi.target_ng_frags[i] = sum;
            wi.target_dm_totals[i] = sum;
        }
        wi.dofrags = *dofrags_accum != 0;
        wi
    }

    pub fn take_sound(&mut self) -> Option<crate::sound::SfxId> {
        self.pending_sound.take()
    }

    pub fn mode(&self) -> GameMode {
        self.mode
    }

    pub fn episode(&self) -> u8 {
        self.episode
    }

    pub fn didsecret(&self) -> bool {
        self.didsecret
    }

    pub fn bcnt(&self) -> i32 {
        self.bcnt
    }

    /// Vanilla `snl_pointeron` (`wi_stuff.c:768, 814`): blinks during `ShowNextLoc`, solid in `NoState`.
    pub fn snl_pointeron(&self) -> bool {
        match self.phase {
            WiPhase::ShowNextLoc => (self.cnt & 31) < 20,
            WiPhase::NoState => true,
            WiPhase::StatCount => false,
        }
    }

    pub fn phase(&self) -> WiPhase {
        self.phase
    }

    pub fn cnt_kills(&self) -> i32 {
        self.cnt_kills
    }

    pub fn cnt_items(&self) -> i32 {
        self.cnt_items
    }

    pub fn cnt_secret(&self) -> i32 {
        self.cnt_secret
    }

    pub fn cnt_time(&self) -> i32 {
        self.cnt_time
    }

    pub fn cnt_par(&self) -> i32 {
        self.cnt_par
    }

    /// Vanilla `WI_Ticker` (`wi_stuff.c`) for multiplayer: checks `BT_ATTACK`/`BT_USE` across
    /// all active players and dispatches to `update_deathmatch_stats` / `update_netgame_stats` / `update_stats`.
    pub fn tick_mp(
        &mut self,
        cmds: &[Option<TicCmd>; crate::player::MAXPLAYERS],
        players: &mut [crate::player::PlayerBody; crate::player::MAXPLAYERS],
    ) -> bool {
        self.bcnt += 1;
        // Vanilla `WI_checkForAccelerate` (`wi_stuff.c:1476-1497`)
        for i in 0..crate::player::MAXPLAYERS {
            if !self.playeringame[i] {
                continue;
            }
            let Some(cmd) = cmds[i] else {
                continue;
            };
            if (cmd.buttons & BT_ATTACK) != 0 {
                if !players[i].attackdown {
                    self.acceleratestage = true;
                }
                players[i].attackdown = true;
            } else {
                players[i].attackdown = false;
            }
            if (cmd.buttons & BT_USE) != 0 {
                if !players[i].usedown {
                    self.acceleratestage = true;
                }
                players[i].usedown = true;
            } else {
                players[i].usedown = false;
            }
        }

        match self.phase {
            WiPhase::StatCount => {
                if self.deathmatch != 0 {
                    self.update_deathmatch_stats();
                } else if self.netgame {
                    self.update_netgame_stats();
                } else {
                    self.update_stats();
                }
                false
            }
            WiPhase::ShowNextLoc => {
                self.cnt -= 1;
                if self.cnt == 0 || self.acceleratestage {
                    self.init_no_state();
                }
                false
            }
            WiPhase::NoState => {
                self.cnt -= 1;
                self.cnt == 0
            }
        }
    }

    /// Vanilla `WI_updateNetgameStats` (`wi_stuff.c:1078-1235`).
    fn update_netgame_stats(&mut self) {
        if self.acceleratestage && self.ng_state != 10 {
            self.acceleratestage = false;
            for i in 0..crate::player::MAXPLAYERS {
                if !self.playeringame[i] {
                    continue;
                }
                self.ng_kills[i] = self.target_ng_kills[i];
                self.ng_items[i] = self.target_ng_items[i];
                self.ng_secret[i] = self.target_ng_secret[i];
                if self.dofrags {
                    self.ng_frags[i] = self.target_ng_frags[i];
                }
            }
            self.pending_sound = Some(crate::sound::SfxId::Barexp);
            self.ng_state = 10;
        }

        if self.ng_state == 2 {
            if (self.bcnt & 3) == 0 {
                self.pending_sound = Some(crate::sound::SfxId::Pistol);
            }
            let mut stillticking = false;
            for i in 0..crate::player::MAXPLAYERS {
                if !self.playeringame[i] {
                    continue;
                }
                self.ng_kills[i] += 2;
                if self.ng_kills[i] >= self.target_ng_kills[i] {
                    self.ng_kills[i] = self.target_ng_kills[i];
                } else {
                    stillticking = true;
                }
            }
            if !stillticking {
                self.pending_sound = Some(crate::sound::SfxId::Barexp);
                self.ng_state += 1;
            }
        } else if self.ng_state == 4 {
            if (self.bcnt & 3) == 0 {
                self.pending_sound = Some(crate::sound::SfxId::Pistol);
            }
            let mut stillticking = false;
            for i in 0..crate::player::MAXPLAYERS {
                if !self.playeringame[i] {
                    continue;
                }
                self.ng_items[i] += 2;
                if self.ng_items[i] >= self.target_ng_items[i] {
                    self.ng_items[i] = self.target_ng_items[i];
                } else {
                    stillticking = true;
                }
            }
            if !stillticking {
                self.pending_sound = Some(crate::sound::SfxId::Barexp);
                self.ng_state += 1;
            }
        } else if self.ng_state == 6 {
            if (self.bcnt & 3) == 0 {
                self.pending_sound = Some(crate::sound::SfxId::Pistol);
            }
            let mut stillticking = false;
            for i in 0..crate::player::MAXPLAYERS {
                if !self.playeringame[i] {
                    continue;
                }
                self.ng_secret[i] += 2;
                if self.ng_secret[i] >= self.target_ng_secret[i] {
                    self.ng_secret[i] = self.target_ng_secret[i];
                } else {
                    stillticking = true;
                }
            }
            if !stillticking {
                self.pending_sound = Some(crate::sound::SfxId::Barexp);
                self.ng_state += 1 + if self.dofrags { 0 } else { 2 };
            }
        } else if self.ng_state == 8 {
            if (self.bcnt & 3) == 0 {
                self.pending_sound = Some(crate::sound::SfxId::Pistol);
            }
            let mut stillticking = false;
            for i in 0..crate::player::MAXPLAYERS {
                if !self.playeringame[i] {
                    continue;
                }
                self.ng_frags[i] += 1;
                if self.ng_frags[i] >= self.target_ng_frags[i] {
                    self.ng_frags[i] = self.target_ng_frags[i];
                } else {
                    stillticking = true;
                }
            }
            if !stillticking {
                self.pending_sound = Some(crate::sound::SfxId::Pldeth);
                self.ng_state += 1;
            }
        } else if self.ng_state == 10 {
            if self.acceleratestage {
                self.pending_sound = Some(crate::sound::SfxId::Sgcock);
                if self.mode == GameMode::Commercial {
                    self.init_no_state();
                } else {
                    self.init_show_next_loc();
                }
            }
        } else if (self.ng_state & 1) != 0 {
            self.cnt_pause -= 1;
            if self.cnt_pause == 0 {
                self.ng_state += 1;
                self.cnt_pause = TICRATE;
            }
        }
    }

    /// Vanilla `WI_updateDeathmatchStats` (`wi_stuff.c:893-982`).
    fn update_deathmatch_stats(&mut self) {
        if self.acceleratestage && self.dm_state != 4 {
            self.acceleratestage = false;
            for i in 0..crate::player::MAXPLAYERS {
                if !self.playeringame[i] {
                    continue;
                }
                for j in 0..crate::player::MAXPLAYERS {
                    if self.playeringame[j] {
                        self.dm_frags[i][j] = self.target_dm_frags[i][j];
                    }
                }
                self.dm_totals[i] = self.target_dm_totals[i];
            }
            self.pending_sound = Some(crate::sound::SfxId::Barexp);
            self.dm_state = 4;
        }

        if self.dm_state == 2 {
            if (self.bcnt & 3) == 0 {
                self.pending_sound = Some(crate::sound::SfxId::Pistol);
            }
            let mut stillticking = false;
            for i in 0..crate::player::MAXPLAYERS {
                if !self.playeringame[i] {
                    continue;
                }
                for j in 0..crate::player::MAXPLAYERS {
                    if self.playeringame[j] && self.dm_frags[i][j] != self.target_dm_frags[i][j] {
                        if self.target_dm_frags[i][j] < 0 {
                            self.dm_frags[i][j] -= 1;
                        } else {
                            self.dm_frags[i][j] += 1;
                        }
                        self.dm_frags[i][j] = self.dm_frags[i][j].clamp(-99, 99);
                        stillticking = true;
                    }
                }
                self.dm_totals[i] = self.target_dm_totals[i].clamp(-99, 99);
            }
            if !stillticking {
                self.pending_sound = Some(crate::sound::SfxId::Barexp);
                self.dm_state += 1;
            }
        } else if self.dm_state == 4 {
            if self.acceleratestage {
                self.pending_sound = Some(crate::sound::SfxId::Slop);
                if self.mode == GameMode::Commercial {
                    self.init_no_state();
                } else {
                    self.init_show_next_loc();
                }
            }
        } else if (self.dm_state & 1) != 0 {
            self.cnt_pause -= 1;
            if self.cnt_pause == 0 {
                self.dm_state += 1;
                self.cnt_pause = TICRATE;
            }
        }
    }

    /// Vanilla `WI_Ticker` (`wi_stuff.c`). Returns `true` when `G_WorldDone` fires.
    pub fn tick(&mut self, cmd: &TicCmd, attackdown: &mut bool, usedown: &mut bool) -> bool {
        self.bcnt += 1;
        // WI_checkForAccelerate
        if (cmd.buttons & BT_ATTACK) != 0 {
            if !*attackdown {
                self.acceleratestage = true;
            }
            *attackdown = true;
        } else {
            *attackdown = false;
        }

        if (cmd.buttons & BT_USE) != 0 {
            if !*usedown {
                self.acceleratestage = true;
            }
            *usedown = true;
        } else {
            *usedown = false;
        }

        match self.phase {
            WiPhase::StatCount => {
                self.update_stats();
                false
            }
            WiPhase::ShowNextLoc => {
                self.cnt -= 1;
                if self.cnt == 0 || self.acceleratestage {
                    self.init_no_state();
                }
                false
            }
            WiPhase::NoState => {
                self.cnt -= 1;
                self.cnt == 0
            }
        }
    }

    fn init_no_state(&mut self) {
        self.phase = WiPhase::NoState;
        self.acceleratestage = false;
        self.cnt = 10;
    }

    fn init_show_next_loc(&mut self) {
        self.phase = WiPhase::ShowNextLoc;
        self.acceleratestage = false;
        self.cnt = SHOWNEXTLOCDELAY * TICRATE;
    }

    /// Vanilla `WI_updateStats` (`wi_stuff.c`).
    fn update_stats(&mut self) {
        if self.acceleratestage && self.sp_state != 10 {
            self.acceleratestage = false;
            self.cnt_kills = self.target_kills_pct;
            self.cnt_items = self.target_items_pct;
            self.cnt_secret = self.target_secret_pct;
            self.cnt_time = self.target_time_sec;
            self.cnt_par = self.target_par_sec;
            self.pending_sound = Some(crate::sound::SfxId::Barexp);
            self.sp_state = 10;
        }

        if self.sp_state == 2 {
            self.cnt_kills += 2;
            if (self.bcnt & 3) == 0 {
                self.pending_sound = Some(crate::sound::SfxId::Pistol);
            }
            if self.cnt_kills >= self.target_kills_pct {
                self.cnt_kills = self.target_kills_pct;
                self.pending_sound = Some(crate::sound::SfxId::Barexp);
                self.sp_state += 1;
            }
        } else if self.sp_state == 4 {
            self.cnt_items += 2;
            if (self.bcnt & 3) == 0 {
                self.pending_sound = Some(crate::sound::SfxId::Pistol);
            }
            if self.cnt_items >= self.target_items_pct {
                self.cnt_items = self.target_items_pct;
                self.pending_sound = Some(crate::sound::SfxId::Barexp);
                self.sp_state += 1;
            }
        } else if self.sp_state == 6 {
            self.cnt_secret += 2;
            if (self.bcnt & 3) == 0 {
                self.pending_sound = Some(crate::sound::SfxId::Pistol);
            }
            if self.cnt_secret >= self.target_secret_pct {
                self.cnt_secret = self.target_secret_pct;
                self.pending_sound = Some(crate::sound::SfxId::Barexp);
                self.sp_state += 1;
            }
        } else if self.sp_state == 8 {
            if (self.bcnt & 3) == 0 {
                self.pending_sound = Some(crate::sound::SfxId::Pistol);
            }
            self.cnt_time += 3;
            if self.cnt_time >= self.target_time_sec {
                self.cnt_time = self.target_time_sec;
            }
            self.cnt_par += 3;
            if self.cnt_par >= self.target_par_sec {
                self.cnt_par = self.target_par_sec;
                if self.cnt_time >= self.target_time_sec {
                    self.pending_sound = Some(crate::sound::SfxId::Barexp);
                    self.sp_state += 1;
                }
            }
        } else if self.sp_state == 10 {
            if self.acceleratestage {
                self.pending_sound = Some(crate::sound::SfxId::Sgcock);
                if self.mode == GameMode::Commercial {
                    self.init_no_state();
                } else {
                    self.init_show_next_loc();
                }
            }
        } else if (self.sp_state & 1) != 0 {
            self.cnt_pause -= 1;
            if self.cnt_pause == 0 {
                self.sp_state += 1;
                self.cnt_pause = TICRATE;
            }
        }
    }
}

/// UMAPINFO-aware variant of [`compute_next_map`], returning `(episode, map)`.
pub fn compute_next_map_with_info(
    mode: GameMode,
    episode: u8,
    current_map: u8,
    exit: ExitKind,
    compat: CompatFlags,
    map_info: Option<&MapInfo>,
) -> (u8, u8) {
    if let Some(info) = map_info.filter(|info| info.present) {
        let target = if exit == ExitKind::Secret {
            info.next_secret.or(info.next)
        } else {
            info.next
        };
        if let Some(target) = target {
            return (target.episode, target.map);
        }
    }
    (episode, compute_next_map(mode, episode, current_map, exit, compat))
}

/// Vanilla `G_DoCompleted` next-map calculation (`g_game.c`), returning 1-based map number.
pub fn compute_next_map(
    mode: GameMode,
    episode: u8,
    current_map: u8,
    exit: ExitKind,
    compat: CompatFlags,
) -> u8 {
    match mode {
        GameMode::Commercial => match exit {
            ExitKind::Secret => match current_map {
                15 => 31,
                31 => 32,
                _ => current_map.saturating_add(1),
            },
            ExitKind::Normal => match current_map {
                31 | 32 => 16,
                _ => current_map.saturating_add(1),
            },
        },
        GameMode::Doom1 => match exit {
            ExitKind::Secret => 9,
            ExitKind::Normal if current_map == 9 => match episode {
                1 => 4,
                2 => 6,
                3 => 7,
                4 if compat.contains(CompatFlags::E4_MAPS) => 3,
                _ => 4,
            },
            ExitKind::Normal => current_map.saturating_add(1),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::SfxId;

    #[test]
    fn cast_state_sound_hacks_match_vanilla() {
        assert_eq!(cast_state_sound(StateNum::S_PLAY_ATK1), Some(SfxId::Dshtgn));
        assert_eq!(cast_state_sound(StateNum::S_POSS_ATK2), Some(SfxId::Pistol));
        assert_eq!(cast_state_sound(StateNum::S_SPOS_ATK2), Some(SfxId::Shotgn));
        assert_eq!(cast_state_sound(StateNum::S_VILE_ATK2), Some(SfxId::Vilatk));
        assert_eq!(cast_state_sound(StateNum::S_SKEL_FIST2), Some(SfxId::Skeswg));
        assert_eq!(cast_state_sound(StateNum::S_SKEL_FIST4), Some(SfxId::Skepch));
        assert_eq!(cast_state_sound(StateNum::S_SKEL_MISS2), Some(SfxId::Skeatk));
        for st in [StateNum::S_FATT_ATK2, StateNum::S_FATT_ATK5, StateNum::S_FATT_ATK8] {
            assert_eq!(cast_state_sound(st), Some(SfxId::Firsht));
        }
        for st in [StateNum::S_CPOS_ATK2, StateNum::S_CPOS_ATK3, StateNum::S_CPOS_ATK4] {
            assert_eq!(cast_state_sound(st), Some(SfxId::Shotgn));
        }
        assert_eq!(cast_state_sound(StateNum::S_TROO_ATK3), Some(SfxId::Claw));
        assert_eq!(cast_state_sound(StateNum::S_SARG_ATK2), Some(SfxId::Sgtatk));
        for st in [StateNum::S_BOSS_ATK2, StateNum::S_BOS2_ATK2, StateNum::S_HEAD_ATK2] {
            assert_eq!(cast_state_sound(st), Some(SfxId::Firsht));
        }
        assert_eq!(cast_state_sound(StateNum::S_SKULL_ATK2), Some(SfxId::Sklatk));
        for st in [StateNum::S_SPID_ATK2, StateNum::S_SPID_ATK3] {
            assert_eq!(cast_state_sound(st), Some(SfxId::Shotgn));
        }
        assert_eq!(cast_state_sound(StateNum::S_BSPI_ATK2), Some(SfxId::Plasma));
        for st in [StateNum::S_CYBER_ATK2, StateNum::S_CYBER_ATK4, StateNum::S_CYBER_ATK6] {
            assert_eq!(cast_state_sound(st), Some(SfxId::Rlaunc));
        }
        assert_eq!(cast_state_sound(StateNum::S_PAIN_ATK3), Some(SfxId::Sklatk));
        assert_eq!(cast_state_sound(StateNum::S_POSS_RUN1), None);
    }

    #[test]
    fn cast_attack_death_and_switch_emit_vanilla_sounds() {
        let mut fin = Finale::start(30, 31);
        let mut press = TicCmd::default();
        press.buttons = BT_ATTACK;

        // Skip the MAP30 text screen into the cast call.
        fin.count = 51;
        assert!(!fin.tick(&press, &GameTables::vanilla()));
        assert_eq!(fin.stage, 2);
        assert_eq!(fin.cast_num, 0);
        // F_StartCast changes music, but starts no SFX itself.
        assert_eq!(fin.take_sound(), None);

        // Idle through the Zombieman attack; S_POSS_ATK2 plays the pistol.
        let idle = TicCmd::default();
        let mut attack_sound = None;
        for _ in 0..200 {
            assert!(!fin.tick(&idle, &GameTables::vanilla()));
            if let Some(sfx) = fin.take_sound() {
                attack_sound = Some(sfx);
                break;
            }
        }
        assert_eq!(attack_sound, Some(SfxId::Pistol));

        // A button press kills the current cast member with its deathsound.
        assert!(!fin.tick(&press, &GameTables::vanilla()));
        assert!(fin.cast_death);
        assert_eq!(fin.take_sound(), Some(SfxId::Podth1));

        // Finishing the death animation switches to the Shotgun Guy and plays
        // his seesound.
        let mut switch_sound = None;
        for _ in 0..64 {
            assert!(!fin.tick(&idle, &GameTables::vanilla()));
            if fin.cast_num == 1 {
                switch_sound = fin.take_sound();
                break;
            }
            assert_eq!(fin.take_sound(), None);
        }
        assert_eq!(fin.cast_num, 1);
        assert_eq!(switch_sound, Some(SfxId::Posit2));
    }

    #[test]
    fn boom_commercial_finale_requires_midstage_press_to_skip() {
        let tables = GameTables::vanilla();
        let mut fin = Finale::start(6, 7).with_text_len(100);
        let mut press = TicCmd::default();
        press.buttons = BT_USE;
        let idle = TicCmd::default();
        let mut attackdown = false;
        let mut usedown = false;

        // First press only advances the typewriter text into its mid-stage wait.
        assert!(!fin.tick_boom_commercial(&press, &mut attackdown, &mut usedown, &tables));
        assert!(fin.midstage());
        // Holding the same button does not count as a second edge.
        assert!(!fin.tick_boom_commercial(&press, &mut attackdown, &mut usedown, &tables));
        assert!(!fin.tick_boom_commercial(&idle, &mut attackdown, &mut usedown, &tables));
        // A fresh press in the mid-stage wait leaves the finale.
        assert!(fin.tick_boom_commercial(&press, &mut attackdown, &mut usedown, &tables));

        // MAP30 leaves the text screen into the cast call on the second press.
        let mut map30 = Finale::start(30, 31).with_text_len(100);
        let mut attackdown = false;
        let mut usedown = false;
        assert!(!map30.tick_boom_commercial(&press, &mut attackdown, &mut usedown, &tables));
        assert!(!map30.tick_boom_commercial(&idle, &mut attackdown, &mut usedown, &tables));
        assert!(!map30.tick_boom_commercial(&press, &mut attackdown, &mut usedown, &tables));
        assert_eq!(map30.stage, 2);
    }
}