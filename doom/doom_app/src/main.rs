mod cheats;
mod config;
mod deh_io;
mod demo_io;
mod input;
mod profile;
mod render;
mod save_io;
mod sound;
mod timing;

#[global_allocator]
static GLOBAL_ALLOCATOR: profile::CountingAllocator = profile::CountingAllocator;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use doom_sim::boom::{
    shuffled_rngseed, BoomDemo, BoomDemoHeader, BoomDemoRecorder, BoomOptions, BoomState,
    FastParmsState, BOOM_DEFAULT_RNGSEED, BOOM_DEMO_HEADER_SIZE, BOOM_MIN_MAX_DEMO_SIZE,
};
use doom_sim::compat::{CompatFlags, CompatLevel};
use doom_sim::demo::{
    DemoHeader, DemoOverrunConfig, DemoRecorder, TicCmd, VanillaDemo, DEFAULT_MAX_DEMO_SIZE,
    DEMO_HEADER_SIZE, VANILLA_V19_DEMO_VERSION,
};
use doom_sim::fixed::Fixed;
use doom_sim::game_tables::GameTables;
use doom_sim::intermission::{
    prepare_finale, ExitKind, Finale, FinaleDecision, FinaleText, GameAction, GameMode,
    GameState, Intermission,
};
use doom_sim::level::Level;
use doom_sim::player::{NetGameConfig, PlayerBody, BT_ATTACK, BT_CHANGE, BT_USE};
use doom_sim::weapons::BT_WEAPONSHIFT;
use doom_sim::rng::DoomRng;
use doom_wad::map::MapLumps;
use doom_wad::stack::WadStack;
use vudu_platform::{
    AspectMode, DisplayWindow, Key, MouseButton, PresentFit, WindowConfig, WindowMode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RefRow {
    gametic: i32,
    x: i32,
    y: i32,
    z: i32,
    angle: u32,
    momx: i32,
    momy: i32,
    prndindex: Option<u8>,
}

fn parse_ref_csv(csv_text: &str) -> Vec<RefRow> {
    let mut rows = Vec::new();
    for line in csv_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("gametic,")
        {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').collect();
        if cols.len() < 9 {
            continue;
        }
        let (Ok(gametic), Ok(x), Ok(y), Ok(z), Ok(angle), Ok(momx), Ok(momy)) = (
            cols[0].parse::<i32>(),
            cols[3].parse::<i32>(),
            cols[4].parse::<i32>(),
            cols[5].parse::<i32>(),
            cols[6].parse::<u32>(),
            cols[7].parse::<i32>(),
            cols[8].parse::<i32>(),
        ) else {
            continue;
        };
        // DSDA telemetry column 12 is `rng.rndindex` (the simulation RNG index
        // that Vanilla Vudu tracks as `DoomRng.prnd_index`).
        let prndindex = cols.get(12).and_then(|s| s.parse::<u8>().ok());
        rows.push(RefRow { gametic, x, y, z, angle, momx, momy, prndindex });
    }
    rows
}

/// Playback demo wrapper: vanilla cl2/cl3/cl4 demos keep the exact
/// `VanillaDemo` path; cl9 accepts only Boom v2.02 version-202 demos.
#[derive(Debug, Clone)]
enum PlaybackDemo {
    Vanilla(VanillaDemo),
    Boom(BoomDemo),
}

impl PlaybackDemo {
    fn parse(data: &[u8], compat: CompatFlags) -> Result<Self, String> {
        if compat.contains(CompatFlags::BOOM_DEMO_SAVE) {
            BoomDemo::parse(data)
                .map(Self::Boom)
                .map_err(|e| e.to_string())
        } else {
            VanillaDemo::parse(data)
                .map(Self::Vanilla)
                .ok_or_else(|| "failed to parse vanilla demo".to_string())
        }
    }

    fn skill(&self) -> u8 {
        match self {
            Self::Vanilla(d) => d.header.skill,
            Self::Boom(d) => d.header.skill,
        }
    }

    fn episode(&self) -> u8 {
        match self {
            Self::Vanilla(d) => d.header.episode,
            Self::Boom(d) => d.header.episode,
        }
    }

    fn map(&self) -> u8 {
        match self {
            Self::Vanilla(d) => d.header.map,
            Self::Boom(d) => d.header.map,
        }
    }

    fn deathmatch(&self) -> u8 {
        match self {
            Self::Vanilla(d) => d.header.deathmatch,
            Self::Boom(d) => d.header.deathmatch,
        }
    }

    fn console_player(&self) -> u8 {
        match self {
            Self::Vanilla(d) => d.header.console_player,
            Self::Boom(d) => d.header.console_player,
        }
    }

    fn respawn(&self) -> bool {
        match self {
            Self::Vanilla(d) => d.header.respawn,
            Self::Boom(d) => d.header.options.respawnparm,
        }
    }

    fn fast(&self) -> bool {
        match self {
            Self::Vanilla(d) => d.header.fast,
            Self::Boom(d) => d.header.options.fastparm,
        }
    }

    fn nomonsters(&self) -> bool {
        match self {
            Self::Vanilla(d) => d.header.nomonsters,
            Self::Boom(d) => d.header.options.nomonsters,
        }
    }

    fn overrun(&self) -> DemoOverrunConfig {
        match self {
            Self::Vanilla(d) => d.overrun,
            Self::Boom(d) => d.overrun,
        }
    }

    fn net_config(&self) -> NetGameConfig {
        match self {
            Self::Vanilla(d) => d.header.net_config(),
            Self::Boom(d) => d.header.net_config(),
        }
    }

    fn raw_tics_len(&self) -> usize {
        match self {
            Self::Vanilla(d) => d.tics.len(),
            Self::Boom(d) => d.tics.len(),
        }
    }

    fn raw_tic(&self, idx: usize) -> Option<TicCmd> {
        match self {
            Self::Vanilla(d) => d.tics.get(idx).copied(),
            Self::Boom(d) => d.tics.get(idx).copied(),
        }
    }

    fn num_game_tics(&self) -> usize {
        match self {
            Self::Vanilla(d) => d.num_game_tics(),
            Self::Boom(d) => d.num_game_tics(),
        }
    }

    fn cmds_for_tic(
        &self,
        tic_idx: usize,
    ) -> Option<[Option<TicCmd>; doom_sim::player::MAXPLAYERS]> {
        match self {
            Self::Vanilla(d) => d.cmds_for_tic(tic_idx),
            Self::Boom(d) => d.cmds_for_tic(tic_idx),
        }
    }

    fn boom_header(&self) -> Option<&BoomDemoHeader> {
        match self {
            Self::Vanilla(_) => None,
            Self::Boom(d) => Some(&d.header),
        }
    }
}

enum AppDemoRecorder {
    Vanilla(DemoRecorder),
    Boom(BoomDemoRecorder),
}

impl AppDemoRecorder {
    fn write_tic(&mut self, cmd: &mut TicCmd) -> bool {
        match self {
            Self::Vanilla(r) => r.write_tic(cmd),
            Self::Boom(r) => r.write_tic(cmd),
        }
    }
}

/// Boom `G_DoPlayDemo` -> `G_ReadOptions` -> `G_InitNew` -> `G_DoLoadLevel`:
/// install the demo header options/compatibility, clear the 50 RNG streams
/// from the stored seed once, and record the initial `levelstarttic`.
fn boom_state_from_demo(demo: &PlaybackDemo, gametic: i32) -> BoomState {
    let mut state = demo
        .boom_header()
        .map(BoomState::from_header)
        .unwrap_or_default();
    state.begin_level(gametic);
    state
}

/// DSDA telemetry column 12 (`rng.rndindex`) and `[TRACE] prnd_before` report
/// the simulation RNG index. Vanilla tracks it in `DoomRng.prnd_index`; cl9
/// tracks Boom's `rng.rndindex`.
fn telemetry_rnd_index(level: &Level, rng: &DoomRng) -> u8 {
    if level.compat.contains(CompatFlags::BOOM_RNG) {
        level.boom.rng.rnd_index()
    } else {
        rng.prnd_index()
    }
}

/// Boom `G_ReloadDefaults` + `G_InitNew` for a local new game / startup.
/// `rngseed_global` mirrors Boom's persistent global `rngseed`: the wall-clock
/// shuffle accumulates onto the previous value (initially 1993).
fn boom_state_new_game(
    rngseed_global: &mut u32,
    host_millis: u64,
    gametic: i32,
    respawnparm: bool,
    fastparm: bool,
    nomonsters: bool,
    cfg: &config::DoomConfig,
    compat: CompatFlags,
    demo_insurance: bool,
    previous: Option<&BoomState>,
) -> BoomState {
    *rngseed_global = shuffled_rngseed(*rngseed_global, host_millis, gametic);
    let mut options = BoomOptions::default();
    // `G_ReloadDefaults` (`G_GAME.C:1570-1618`): config-backed options reset
    // on every local new game, while variable friction/pushers are forced on.
    // DSDA-Doom's cl9 path (`dsda/options.c:42` + `g_game.c:2790`) forces its
    // Boom option defaults instead of reading config: weapon_recoil=0,
    // monsters_remember=1, player_bobbing=1, variable_friction/allow_pushers=1,
    // demo_insurance=0, and runtime compatibility=0 (cl9 is boom_202).
    let dsda = compat.contains(CompatFlags::DSDA);
    options.monsters_remember = if dsda { true } else { cfg.monsters_remember };
    options.variable_friction = true;
    options.weapon_recoil = if dsda { false } else { cfg.weapon_recoil };
    options.allow_pushers = true;
    options.player_bobbing = if dsda { true } else { cfg.player_bobbing };
    options.respawnparm = respawnparm;
    options.fastparm = fastparm;
    options.nomonsters = nomonsters;
    options.demo_insurance = if dsda { false } else { demo_insurance };
    options.rngseed = *rngseed_global;
    let mut state = BoomState::new(options);
    state.compatibility = if dsda { false } else { cfg.orig_doom_compatibility };
    // Boom `G_ReloadDefaults` resets gameplay options/compatibility/RNG but
    // leaves these runtime globals untouched across a local new game. On the
    // very first startup they come from the config defaults (`D_MAIN.C:1533`).
    if let Some(prev) = previous {
        state.general_translucency = prev.general_translucency;
        state.pitched_sounds = prev.pitched_sounds;
        state.autodetect_hom = prev.autodetect_hom;
        state.idmusnum = prev.idmusnum;
        state.max_player_corpse = prev.max_player_corpse;
    } else {
        state.general_translucency = cfg.translucency;
        state.pitched_sounds = cfg.pitched_sounds;
        state.autodetect_hom = false;
        state.idmusnum = -1;
        state.max_player_corpse = cfg.max_player_corpse;
    }
    state.begin_level(gametic);
    state
}

/// `G_DoLoadLevel` / SP reborn level reload: options and all 50 RNG streams
/// persist across levels; only `levelstarttic = gametic` changes.
fn boom_state_level_transition(old_level: &Level, gametic: i32) -> BoomState {
    let mut state = old_level.boom;
    state.begin_level(gametic);
    state
}

/// Host wall-clock input for Boom's local new-game `rngseed` shuffle
/// (`tv_sec * 1000 + tv_usec / 1000`). Kept above the simulation boundary.
fn host_millis_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Vanilla `P_SpawnPlayer` angle conversion (`p_mobj.c:671`):
/// `ANG45 * (mthing->angle/45)`. `mthing->angle` is a signed short and C
/// division truncates toward zero, so off-grid and negative map angles collapse
/// to their 45-degree bucket instead of being interpolated.
fn mapthing_angle_to_bam(angle: i16) -> u32 {
    const ANG45: u32 = 0x2000_0000;
    ANG45.wrapping_mul((angle / 45) as u32)
}

fn find_player_start(lumps: &MapLumps, thing_type: i16) -> (Fixed, Fixed, u32) {
    // Vanilla `P_SpawnPlayer`: when multiple Player 1 starts exist, the last one is the
    // active player and earlier ones remain as voodoo dolls.
    if let Some(mt) = lumps.things.iter().rfind(|t| t.thing_type == thing_type) {
        return (
            Fixed::from_int(mt.x as i32),
            Fixed::from_int(mt.y as i32),
            mapthing_angle_to_bam(mt.angle),
        );
    }
    (Fixed::ZERO, Fixed::ZERO, 0)
}

fn format_map_name(mode: GameMode, episode: u8, map: u8) -> String {
    match mode {
        GameMode::Commercial => format!("MAP{:02}", map),
        GameMode::Doom1 => format!("E{}M{}", episode, map),
    }
}

fn mission_from_iwad(mode: GameMode, iwad_path: &str) -> render::hud::Mission {
    if mode == GameMode::Commercial {
        let iwad_name = std::path::Path::new(iwad_path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if iwad_name.eq_ignore_ascii_case("plutonia.wad") {
            render::hud::Mission::Plutonia
        } else if iwad_name.eq_ignore_ascii_case("tnt.wad") {
            render::hud::Mission::Tnt
        } else {
            render::hud::Mission::Doom2
        }
    } else {
        render::hud::Mission::Doom
    }
}

/// Boom `P_InitSwitchList` `gamemode` episode threshold: 1 shareware,
/// 2 registered/retail DOOM, 3 commercial. Detected from the loaded IWAD map
/// presence (same signal used by the menu's episode clamp).
pub(crate) fn boom_switch_episode(stack: &WadStack, mode: GameMode) -> i16 {
    match mode {
        GameMode::Commercial => 3,
        GameMode::Doom1 => {
            if stack.find_lump("E2M1").is_some()
                || stack.find_lump("E3M1").is_some()
                || stack.find_lump("E4M1").is_some()
            {
                2
            } else {
                1
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn load_level_and_player(
    stack: &WadStack,
    mode: GameMode,
    episode: u8,
    map: u8,
    map_name: &str,
    skill: u8,
    nomonsters: bool,
    fast: bool,
    respawn: bool,
    prev_usedown: bool,
    prev_attackdown: bool,
    compat: CompatFlags,
    overrun: DemoOverrunConfig,
    force_blockmap_rebuild: bool,
    game_tables: &GameTables,
    rng: &mut DoomRng,
    boom: BoomState,
) -> (MapLumps, Level, PlayerBody) {
    load_level_and_player_net(
        stack, mode, episode, map, map_name, skill, nomonsters, fast, respawn,
        prev_usedown, prev_attackdown, compat, overrun, force_blockmap_rebuild, game_tables, rng,
        NetGameConfig::default(),
        boom,
    )
}

#[allow(clippy::too_many_arguments)]
fn load_level_and_player_net(
    stack: &WadStack,
    mode: GameMode,
    episode: u8,
    map: u8,
    map_name: &str,
    skill: u8,
    nomonsters: bool,
    fast: bool,
    respawn: bool,
    prev_usedown: bool,
    prev_attackdown: bool,
    compat: CompatFlags,
    overrun: DemoOverrunConfig,
    force_blockmap_rebuild: bool,
    game_tables: &GameTables,
    rng: &mut DoomRng,
    net: NetGameConfig,
    boom: BoomState,
) -> (MapLumps, Level, PlayerBody) {
    // Vanilla overrun emulation is gated on `demo_compatibility` (false in
    // cl9; true for cl2-cl4). Boom still zero-pads short REJECT lumps.
    let demo_compatibility = !compat.contains(CompatFlags::BOOM_BASE);
    let reject_emulate = overrun.reject_emulate && demo_compatibility;
    let preserve_missed_backside =
        overrun.missedbackside_emulate && demo_compatibility;
    let lumps = MapLumps::load_with_options_full(
        stack,
        map_name,
        reject_emulate,
        preserve_missed_backside,
        force_blockmap_rebuild,
    )
    .unwrap_or_else(|| {
        eprintln!("Failed to load map lumps for {}", map_name);
        process::exit(1);
    });
    let mut level = Level::from_map_lumps_with_netgame_tables_boom(
        &lumps,
        skill,
        nomonsters,
        net,
        compat,
        game_tables.clone(),
        boom,
        rng,
    )
    .unwrap_or_else(|| {
        eprintln!("Failed to construct runtime Level for {}", map_name);
        process::exit(1);
    });
    level.apply_overrun_config(overrun);
    level.episode = episode;
    level.map = map;
    level.is_commercial = mode == GameMode::Commercial;
    if compat.contains(CompatFlags::BOOM_BASE) {
        let mut umap_info = doom_sim::umapinfo::MapInfo::default();
        for (lump_idx, _) in stack.lumps_named("UMAPINFO") {
            if let Some(data) = stack.lump_data(lump_idx) {
                let parsed = doom_sim::umapinfo::parse_map_info(data, map_name);
                if parsed.present {
                    umap_info = parsed;
                }
            }
        }
        level.umap_info = umap_info;
    }
    if compat.contains(CompatFlags::BOOM_BASE) {
        level.boom.is_shareware =
            cheats::BoomGameMode::detect(stack, mode).is_shareware();
    }
    if compat.contains(CompatFlags::BOOM_AI) {
        doom_sim::boom::spawn_brain_targets(&mut level);
    }
    // `fast`/`respawn` are raw CLI/demo flags. For Vanilla compat levels the
    // Level fields are the effective flags (Nightmare infers both without
    // setting the raw header bytes). Boom keeps `fastparm` raw because its AI
    // checks combine it with `gameskill`, while `G_SetFastParms` owns the
    // table mutations; `respawnmonsters` stays effective as in `G_InitNew`.
    if compat.contains(CompatFlags::BOOM_BASE) {
        level.fastparm = fast;
    } else {
        level.fastparm = fast || skill == 4;
    }
    level.respawnmonsters = respawn || skill == 4;
    level.load_texture_heights(stack);
    if compat.contains(CompatFlags::BOOM_BASE) {
        level.load_boom_switches(stack, boom_switch_episode(stack, mode));
    }
    if compat.contains(CompatFlags::BOOM_LOADING) {
        level.load_boom_side_specials(stack);
    }
    let console_idx = net.consoleplayer.min(3);
    let mut body = if net.deathmatch != 0 {
        level.pbodies[console_idx].take().unwrap_or_else(|| {
            let (sx, sy, sangle) = find_player_start(&lumps, console_idx as i16 + 1);
            let ss_idx = level.point_in_subsector(sx, sy);
            let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
            let sec = &level.sectors[sec_idx];
            PlayerBody::spawn_with_tables(
                &level.tables,
                sx,
                sy,
                sec.floor_height,
                sec.ceiling_height,
                sangle,
            )
        })
    } else {
        let (sx, sy, sangle) = find_player_start(&lumps, console_idx as i16 + 1);
        let ss_idx = level.point_in_subsector(sx, sy);
        let sec_idx = level.subsectors.get(ss_idx).map(|s| s.sector).unwrap_or(0);
        let sec = &level.sectors[sec_idx];
        PlayerBody::spawn_with_tables(
            &level.tables,
            sx,
            sy,
            sec.floor_height,
            sec.ceiling_height,
            sangle,
        )
    };
    body.player_index = console_idx;
    // `player_link` performs `set_player_block_position` for console players
    // and also initializes Boom touching-sector nodes in cl9.
    level.player_link(&body);
    body.usedown = prev_usedown;
    body.attackdown = prev_attackdown;
    (lumps, level, body)
}

/// Vanilla `P_SpawnPlayer` (`doom_og/p_mobj.c:660`) sets `mobj->health = p->health`
/// for every player start it spawns. `Level::from_map_lumps_*` creates voodoo-doll
/// and coop mirror `MT_PLAYER` mobjs with `mobjinfo[MT_PLAYER].spawnhealth`, so after
/// carrying a live player's health across a level transition we must re-apply the
/// carried health to those spawned player mobjs.
fn assign_player_start_health(level: &mut Level, body: &PlayerBody) {
    let mut healths = [0i32; doom_sim::player::MAXPLAYERS];
    for i in 0..doom_sim::player::MAXPLAYERS {
        healths[i] = doom_sim::player::pbody(level, body, i).health;
    }
    for idx in 0..level.things.len() {
        if level.things[idx].mobj_type != doom_sim::info::MobjType::MT_PLAYER {
            continue;
        }
        let owner = if level.things[idx].is_voodoo_doll {
            let kind = level.things[idx].spawnpoint.kind;
            if (1..=4).contains(&kind) {
                Some((kind - 1) as usize)
            } else {
                None
            }
        } else {
            level.player_mobj.iter().position(|m| *m == Some(idx))
        };
        if let Some(pi) = owner {
            if pi < doom_sim::player::MAXPLAYERS && level.playeringame[pi] {
                level.things[idx].health = healths[pi];
            }
        }
    }
}

fn usage() -> ! {
    eprintln!("Usage:");
    eprintln!("  doom_app <wad_path> -cl <complevel> [-dsda] [-blockmap] [-deh <path>]... [-brightmap <path>]... [-nodeh] [-nocheats] [-warp <map> | -ep <ep> | -episode <ep> -warp <map> | -warp <ep> <map>] [-skill <1-5>] [-nomonsters] [-fast] [-respawn] [-loadgame <0-5>] [-record <name> [-maxdemo <KB>]] [-file <pwad...>] [-config <path>]");
    eprintln!("    -record is single-player only; supported demo recording/playback complevels are -cl 2, 3, 4, and 9 (DSDA -complevel N; -cl 9 uses Boom v2.02 demos).");
    eprintln!("    -dsda forces DSDA-Doom cl9 new-game defaults (weapon_recoil=0, player_bobbing=1, monsters_remember=1, demo_insurance=0, compatibility=0).");
    eprintln!("    -blockmap ignores the WAD BLOCKMAP lump and rebuilds it from linedefs.");
    eprintln!("    -record writes <name>.lmp in the current directory; .lmp files store no compat/DeH metadata, so playback requires the same -cl and DeH stack/order.");
    eprintln!("    -deh <path> loads a .deh/.bex file (repeatable); load order: IWAD DEHACKED lumps, PWAD DEHACKED lumps, -deh files.");
    eprintln!("    -brightmap <path> loads a BRGHTMPS-format file (repeatable, any extension); load order: stack BRGHTMPS lumps, then files in argument order; later entries win.");
    eprintln!("    -nodeh skips WAD DEHACKED lumps (explicit -deh files still load); -nocheats ignores DeH Cheat 0 blocks.");
    eprintln!("    .deh/.bex paths are rejected under -file; pass them with -deh instead.");
    eprintln!("    Native v2 saves validate the DeH stack identity; load with the same -deh/WAD DeHACKED order, or a DeH mismatch is refused visibly.");
    eprintln!("  doom_app <wad_path> -cl <complevel> [-dsda] [-blockmap] -playdemo <demo_lmp_or_lump> [-skiptic <tic>] [-deh <path>]... [-brightmap <path>]... [-nodeh] [-nocheats] [-file <pwad...>] [-config <path>]");
    eprintln!("  doom_app <wad_path> -cl <complevel> [-dsda] [-blockmap] -tel_check -tel_demo <dir_or_lmp> [-tel_csv <dir_or_csv>] [-deh <path>]... [-nodeh] [-nocheats] [-file <pwad...>] [-trace-rng <tic|s:e>] [-trace-sim <tic|s:e>]");
    process::exit(2);
}

/// Parses `-maxdemo <KB>` into a byte limit (Vanilla multiplies the KB value by 1024).
fn parse_maxdemo_bytes(s: &str) -> Option<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let kb = s.parse::<usize>().ok()?;
    if kb == 0 {
        return None;
    }
    kb.checked_mul(1024)
}

/// Parses a 1- or 2-digit positive integer (e.g. "6", "06", "15", "32").
/// Rejects negative numbers, zero, 3+ digit numbers, and non-ASCII-digit tokens.
fn parse_two_digit_pos(s: &str) -> Option<u8> {
    if s.is_empty() || s.len() > 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let val = s.parse::<u8>().ok()?;
    if val == 0 { None } else { Some(val) }
}

/// C `atoi` prefix parse for Boom command-line values (`-timer`, `-frags`):
/// optional leading whitespace and sign, then decimal digits; no digits -> 0.
fn parse_atoi_c(s: &str) -> i32 {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
        i += 1;
    }
    let mut neg = false;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        neg = bytes[i] == b'-';
        i += 1;
    }
    let mut value: i32 = 0;
    let mut any = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        any = true;
        value = value.wrapping_mul(10).wrapping_add((bytes[i] - b'0') as i32);
        i += 1;
    }
    if !any {
        0
    } else if neg {
        value.wrapping_neg()
    } else {
        value
    }
}

#[derive(Debug, Clone, Copy)]
struct StartParams {
    autostart: bool,
    episode: u8,
    map: u8,
    skill: u8,
    deathmatch: u8,
    level_timer_mins: Option<i32>,
    boom_avg: bool,
    boom_timer_secs: Option<i32>,
    boom_frags: Option<i32>,
    loadgame: Option<u8>,
    /// `M_CheckParm("-deh")` for Boom's `not_deh` cheat mask.
    deh_parm: bool,
}

impl Default for StartParams {
    fn default() -> Self {
        Self {
            autostart: false,
            episode: 1,
            map: 1,
            skill: 2, // `sk_medium` (Hurt Me Plenty)
            deathmatch: 0,
            level_timer_mins: None,
            boom_avg: false,
            boom_timer_secs: None,
            boom_frags: None,
            loadgame: None,
            deh_parm: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecordParams {
    name: String,
    max_size: usize,
}

/// Capture the 13-byte v1.9 demo header from the resolved start state.
///
/// `raw_*` are the CLI/demo globals, not effective `Level::fastparm` /
/// `Level::respawnmonsters` (which include Nightmare inference).
#[allow(clippy::too_many_arguments)]
fn build_demo_header(
    skill: u8,
    episode: u8,
    map: u8,
    deathmatch: u8,
    raw_respawn: bool,
    raw_fast: bool,
    raw_nomonsters: bool,
    console_player: usize,
    player_in_game: [bool; 4],
) -> DemoHeader {
    DemoHeader {
        version: VANILLA_V19_DEMO_VERSION,
        skill,
        episode,
        map,
        deathmatch,
        respawn: raw_respawn,
        fast: raw_fast,
        nomonsters: raw_nomonsters,
        console_player: console_player
            .min(doom_sim::player::MAXPLAYERS - 1) as u8,
        player_in_game,
        longtics: false,
    }
}

/// App-side menu state changes are not encoded in demo tics, so while recording
/// only quitting (which finalizes the file cleanly) and non-sim settings changes
/// are permitted.
fn recording_blocks_menu_command(cmd: &render::menu::MenuCommand, recording: bool) -> bool {
    recording
        && !matches!(
            cmd,
            render::menu::MenuCommand::Quit | render::menu::MenuCommand::SettingsChanged
        )
}

/// Interactive single-player ticks (Level, Intermission, Finale/ending, cast,
/// and pending screen transitions) are paused while the pause menu is active.
/// Demo playback keeps running behind the menu (`demoplayback` exception).
fn menu_pauses_interactive_tick(menu_active: bool, demo_playback: bool) -> bool {
    menu_active && !demo_playback
}

/// Repeated-frame reuse is legal for a paused interactive menu (simulation
/// held by the menu) and for non-gameplay screens whose draw output only
/// changes on sim tics/menu changes (title, intermission, finale). Wipes always
/// render fresh, and gameplay with a running simulation is never reused.
fn repeat_frame_cache_eligible(
    screen: ScreenClass,
    menu_pauses_tick: bool,
    need_wipe: bool,
) -> bool {
    !need_wipe
        && (menu_pauses_tick
            || matches!(
                screen,
                ScreenClass::Intermission | ScreenClass::Finale | ScreenClass::DemoScreen
            ))
}

/// While the live pause menu is active during recording on any screen, no
/// demo tic is written and the game tic counter does not advance; playback is
/// unaffected.
fn skips_demo_tic_for_playing_menu(
    recording: bool,
    menu_active: bool,
    demo_playback: bool,
) -> bool {
    recording && menu_pauses_interactive_tick(menu_active, demo_playback)
}

/// Screens whose `G_BuildTiccmd` input is consumed by the game state.
/// Intermission and finale/cast read `BT_ATTACK`/`BT_USE` from the ticcmd
/// (`doom_og/f_finale.c:207-227`, `doom_og/wi_stuff.c:1470-1498`), so mouse
/// fire/use must remain integrated there; title/demo screens and menus keep
/// the pointer free.
fn screen_uses_game_input(gamestate: GameState) -> bool {
    matches!(
        gamestate,
        GameState::Level | GameState::Intermission | GameState::Finale
    )
}

/// Pointer capture state for interactive game input, including the finale and
/// intermission screens (but never while a menu owns the pointer or during
/// headless `-playdemo`).
fn wants_mouse_capture(
    use_mouse: bool,
    menu_active: bool,
    demo_playback: bool,
    gamestate: GameState,
) -> bool {
    use_mouse && !menu_active && !demo_playback && screen_uses_game_input(gamestate)
}

/// `ST_Responder` cheat-sequence input requires interactive play and is
/// disabled for the whole `-record` session.
fn cheat_sequence_input_allowed(
    usergame: bool,
    demo_playback: bool,
    recording_session: bool,
) -> bool {
    usergame && !demo_playback && !recording_session
}

/// Vanilla `AM_Responder` handles `iddt` separately from `ST_Responder`
/// (`doom_og/am_map.c:701`) and does not demo-gate it. Mode masks still apply,
/// and recording disables it for the whole session.
fn iddt_input_allowed(recording_session: bool, ctx: &cheats::CheatContext) -> bool {
    !recording_session && ctx.allows(cheats::IDDT_MASK)
}

fn load_playdemo_bytes(stack: &WadStack, name: &str) -> Vec<u8> {
    let p = Path::new(name);
    if p.is_file() {
        return fs::read(p).unwrap_or_else(|e| {
            eprintln!("Failed to read demo '{}': {}", name, e);
            process::exit(1);
        });
    }
    let with_ext = format!("{}.lmp", name);
    let p_ext = Path::new(&with_ext);
    if p_ext.is_file() {
        return fs::read(p_ext).unwrap_or_else(|e| {
            eprintln!("Failed to read demo '{}': {}", with_ext, e);
            process::exit(1);
        });
    }
    if let Some(lump) = stack.lump_data_by_name(&name.to_ascii_uppercase()) {
        return lump.to_vec();
    }
    eprintln!("Failed to find demo '{}' (tried file, {}.lmp, and WAD lump)", name, name);
    process::exit(1);
}

fn load_wad_stack(iwad_path: &str, pwad_paths: &[String]) -> WadStack {
    let mut stack = WadStack::new();
    for path in std::iter::once(iwad_path).chain(pwad_paths.iter().map(String::as_str)) {
        let bytes = fs::read(path).unwrap_or_else(|e| {
            eprintln!("Failed to read WAD/lump '{}': {}", path, e);
            process::exit(1);
        });
        println!(" adding {}", path);
        stack.add_file_bytes(path, bytes).unwrap_or_else(|e| {
            eprintln!("Invalid WAD/lump '{}': {}", path, e);
            process::exit(1);
        });
    }
    stack
}

fn load_deh_or_exit(
    stack: &WadStack,
    deh_files: &[String],
    nodeh: bool,
    nocheats: bool,
    compat_level: CompatLevel,
) -> deh_io::DehLoadResult {
    let result = deh_io::load_deh(
        stack,
        &deh_io::DehLoadOptions {
            deh_files,
            load_wad_lumps: !nodeh,
            apply_cheats: !nocheats,
            compat_level,
        },
    )
    .unwrap_or_else(|message| {
        eprintln!("Failed to load DeH/BEX: {}", message);
        process::exit(1);
    });
    for diagnostic in &result.state.diagnostics {
        let severity = match diagnostic.severity {
            doom_sim::deh::DehDiagnosticSeverity::Warning => "warning",
            doom_sim::deh::DehDiagnosticSeverity::Error => "error",
        };
        eprintln!(
            "DeH {} [{}:{}]: {}",
            severity, diagnostic.source_id, diagnostic.line, diagnostic.message
        );
    }
    if result.state.is_active() {
        println!(
            "DeH active: {} source(s), fingerprint {:016x}",
            result.state.sources_processed, result.state.fingerprint
        );
    }
    result
}

fn open_app_window(
    title: &str,
    window_width: usize,
    window_height: usize,
    window_mode: WindowMode,
) -> Result<DisplayWindow, vudu_platform::PlatformError> {
    let mut config = WindowConfig::new(title, window_width, window_height, 1);
    config.aspect_mode = AspectMode::SquarePixels;
    config.present_fit = PresentFit::Contain;
    config.window_mode = window_mode;
    DisplayWindow::open(config)
}

fn platform_scaling_filter(scaling: config::PixelScaling) -> vudu_platform::ScalingFilter {
    match scaling {
        config::PixelScaling::Nearest => vudu_platform::ScalingFilter::Nearest,
        config::PixelScaling::Smooth => vudu_platform::ScalingFilter::Smooth,
    }
}

/// Resolve the requested windowed client/presentation-target size from
/// Widescreen/resolution, the available client area of the window's current
/// monitor, and that monitor's detected display aspect.
fn windowed_target_size(
    cfg: &config::DoomConfig,
    avail: (usize, usize),
    display_aspect: (usize, usize),
) -> (usize, usize) {
    render::resolve_window_size(
        cfg.widescreen,
        cfg.resolution_width,
        cfg.resolution_height,
        avail.0,
        avail.1,
        display_aspect.0,
        display_aspect.1,
    )
}

/// Derive the internal renderer framebuffer size from the presentation target
/// and internal resolution scale. The framebuffer preserves the presentation
/// target aspect so the full-target layout/present path stays intact.
fn presentation_framebuffer_size(
    target: (usize, usize),
    scale_percent: i32,
) -> (usize, usize) {
    render::render_size_for_target(target.0.max(1), target.1.max(1), scale_percent)
}

/// Presentation classification for the current game state/layer. Gameplay is
/// widescreen full-target 3D; automap is a full-width map above the full-width
/// statusbar row; title/intermission/finale are 4:3 screens. Menus and HUD
/// messages are 4:3 overlays that never clear or resize the background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScreenClass {
    Gameplay3d,
    Automap,
    Intermission,
    Finale,
    DemoScreen,
}

impl ScreenClass {
    fn classify(gamestate: GameState, automap_active: bool) -> Self {
        match gamestate {
            GameState::Level if automap_active => Self::Automap,
            GameState::Level => Self::Gameplay3d,
            GameState::Intermission => Self::Intermission,
            GameState::Finale => Self::Finale,
            GameState::DemoScreen => Self::DemoScreen,
        }
    }

    /// Vanilla `ST_Drawer` statusbar context: fullscreen (`screenblocks == 11`)
    /// hides it in 3D gameplay, while automap always forces it on.
    fn shows_statusbar(self, screenblocks: u8) -> bool {
        match self {
            Self::Automap => true,
            Self::Gameplay3d => screenblocks < 11,
            Self::Intermission | Self::Finale | Self::DemoScreen => false,
        }
    }
}

/// Cache key for a fully composed repeated frame (paused menu or static-capable
/// non-gameplay screen). Every input that can change framebuffer pixels
/// (including gamma and active `PLAYPAL` entry) is part of the key; any
/// mismatch forces a full redraw. Presentation still runs every pacer frame
/// through the normal present/FPS path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RepeatedFrameKey {
    width: usize,
    height: usize,
    resolution_scale: i32,
    widescreen: bool,
    gamma: usize,
    lighting_mode: config::LightingMode,
    brightmaps: bool,
    stretch_sky: bool,
    aniso_flats: bool,
    sky_projection: config::SkyProjection,
    screen: ScreenClass,
    screenblocks: u8,
    paused: bool,
    /// Advances once per executed simulation tic so intermission/finale/automap
    /// state changes cannot reuse an older frame between tics.
    tic_serial: u64,
    flash_palette: usize,
    show_fps: bool,
    fps_display: Option<u32>,
    menu_active: bool,
    menu_revision: u64,
    focused: bool,
    recording: bool,
    had_key_event: bool,
}

struct RepeatedFrameCache {
    key: RepeatedFrameKey,
}

impl RepeatedFrameCache {
    /// Return whether the cached composed framebuffer matches `key`.
    fn lookup(&self, key: &RepeatedFrameKey) -> bool {
        self.key == *key
    }
}

fn choose_display_area(
    window_area: Option<(usize, usize)>,
    primary_area: Option<(usize, usize)>,
    fallback: (usize, usize),
) -> (usize, usize) {
    window_area
        .or(primary_area)
        .filter(|&(w, h)| w > 0 && h > 0)
        .unwrap_or(fallback)
}

/// Keep bars outside the centered 4:3 content rectangle filled with the
/// untinted base color. On Hor+ widescreen the side columns are occupied by
/// the full-width 3D stage/statusbar wings, so only top/bottom bars are kept.
fn clear_outside_content_bars(
    fb: &mut render::Framebuffer,
    layout: render::FrameLayout,
    color: u32,
) {
    if layout.content_is_full_target() {
        return;
    }
    let content = layout.content;
    let top = content.y.min(fb.height);
    let bottom = content.bottom().min(fb.height);
    let left = content.x.min(fb.width);
    let right = content.right().min(fb.width);
    if top > 0 {
        fb.fill_rect_u32(
            render::ContentRect {
                x: 0,
                y: 0,
                width: fb.width,
                height: top,
            },
            color,
        );
    }
    if bottom < fb.height {
        fb.fill_rect_u32(
            render::ContentRect {
                x: 0,
                y: bottom,
                width: fb.width,
                height: fb.height - bottom,
            },
            color,
        );
    }
    if !layout.hor_plus() {
        let band = bottom.saturating_sub(top);
        if left > 0 && band > 0 {
            fb.fill_rect_u32(
                render::ContentRect {
                    x: 0,
                    y: top,
                    width: left,
                    height: band,
                },
                color,
            );
        }
        if right < fb.width && band > 0 {
            fb.fill_rect_u32(
                render::ContentRect {
                    x: right,
                    y: top,
                    width: fb.width - right,
                    height: band,
                },
                color,
            );
        }
    }
}

/// Apply a concrete presentation target and internal render size/policy to the
/// renderer allocations. Returns `true` when renderer/framebuffer state changed.
fn apply_presentation_target_sized(
    client: (usize, usize),
    new_render: (usize, usize),
    widescreen: bool,
    present_target: &mut (usize, usize),
    render_size: &mut (usize, usize),
    fb: &mut render::Framebuffer,
    wipe: &mut render::wipe::ScreenWipe,
) -> bool {
    if client.0 == 0 || client.1 == 0 {
        return false;
    }
    let target_changed = *present_target != client;
    let render_changed = *render_size != new_render
        || (fb.width, fb.height) != new_render;
    let policy_changed = fb.widescreen != widescreen;
    if !target_changed && !render_changed && !policy_changed {
        return false;
    }
    *present_target = client;
    *render_size = new_render;
    if render_changed || (fb.width, fb.height) != new_render {
        *fb = render::Framebuffer::with_size_and_widescreen(
            new_render.0,
            new_render.1,
            widescreen,
        );
        *wipe = render::wipe::ScreenWipe::new();
        return true;
    }
    if policy_changed {
        fb.set_widescreen(widescreen);
        return true;
    }
    false
}

/// Apply a new presentation target and/or internal render scale/widescreen
/// policy to the renderer allocations. The internal framebuffer/wipe are
/// rebuilt when the derived render size changes; a policy-only change just
/// updates the framebuffer layout flag. Returns `true` when renderer state
/// changed.
fn apply_presentation_target(
    client: (usize, usize),
    scale_percent: i32,
    widescreen: bool,
    present_target: &mut (usize, usize),
    render_size: &mut (usize, usize),
    fb: &mut render::Framebuffer,
    wipe: &mut render::wipe::ScreenWipe,
) -> bool {
    if client.0 == 0 || client.1 == 0 {
        return false;
    }
    let new_render = presentation_framebuffer_size(client, scale_percent);
    apply_presentation_target_sized(
        client,
        new_render,
        widescreen,
        present_target,
        render_size,
        fb,
        wipe,
    )
}

/// Apply an explicit internal render height (dynamic resolution), preserving
/// the presentation target aspect.
fn apply_presentation_target_height(
    client: (usize, usize),
    render_height: usize,
    widescreen: bool,
    present_target: &mut (usize, usize),
    render_size: &mut (usize, usize),
    fb: &mut render::Framebuffer,
    wipe: &mut render::wipe::ScreenWipe,
) -> bool {
    if client.0 == 0 || client.1 == 0 {
        return false;
    }
    let new_render = render::render_size_for_target_height(client.0, client.1, render_height);
    apply_presentation_target_sized(
        client,
        new_render,
        widescreen,
        present_target,
        render_size,
        fb,
        wipe,
    )
}

/// Keep the renderer framebuffer sized to the live platform client target and
/// the active scale/widescreen settings. When `render_height` is `Some`, the
/// adaptive internal height is applied instead of the configured scale.
/// Covers synchronous window resize/mode/scale changes and asynchronous X11
/// `ConfigureNotify` updates without touching simulation or menu state.
fn sync_presentation_target(
    window: &DisplayWindow,
    scale_percent: i32,
    render_height: Option<usize>,
    widescreen: bool,
    present_target: &mut (usize, usize),
    render_size: &mut (usize, usize),
    fb: &mut render::Framebuffer,
    wipe: &mut render::wipe::ScreenWipe,
) -> bool {
    match render_height {
        Some(height) => apply_presentation_target_height(
            window.client_size(),
            height,
            widescreen,
            present_target,
            render_size,
            fb,
            wipe,
        ),
        None => apply_presentation_target(
            window.client_size(),
            scale_percent,
            widescreen,
            present_target,
            render_size,
            fb,
            wipe,
        ),
    }
}

fn choose_display_aspect(
    monitor_full: Option<(usize, usize)>,
    fallback: (usize, usize),
) -> (usize, usize) {
    monitor_full
        .filter(|&(w, h)| w > 0 && h > 0)
        .or_else(|| (fallback.0 > 0 && fallback.1 > 0).then_some(fallback))
        .unwrap_or((4, 3))
}

/// Refresh the display area/aspect from the monitor currently hosting the
/// window. Called on focus, mode and target events rather than per frame.
fn refresh_display_info(
    window: &DisplayWindow,
    display_area: &mut (usize, usize),
    display_aspect: &mut (usize, usize),
) {
    *display_area = choose_display_area(
        window.windowed_client_area(),
        vudu_platform::primary_window_client_area(),
        *display_area,
    );
    *display_aspect = choose_display_aspect(
        window
            .current_monitor_bounds()
            .map(|b| (b.full.width, b.full.height))
            .or_else(|| {
                vudu_platform::primary_monitor_bounds().map(|b| (b.full.width, b.full.height))
            }),
        *display_area,
    );
}

/// Recompute the DRS target cadence and auto-VSync policy from the current
/// display refresh rate. Explicit manual VSync choices are left untouched.
/// Called on focus/mode/target events instead of per frame because X11
/// opens XRandR dynamically on every query.
fn refresh_display_timing(
    window: &mut DisplayWindow,
    cfg: &mut config::DoomConfig,
    menu: &mut render::menu::Menu,
    drs_target_refresh: &mut f64,
) {
    let refresh_hz = window.current_display_refresh_hz();
    *drs_target_refresh =
        render::dynamic_res::target_refresh_hz(cfg.uncapped_fps, cfg.fps_limit, refresh_hz);
    if !cfg.vsync_manual {
        let auto = config::default_vsync_for_refresh(refresh_hz);
        if cfg.vsync != auto {
            cfg.vsync = auto;
            menu.vsync = auto;
            window.set_vsync(auto);
        }
    }
}

/// Deterministic per-frame framebuffer hash harness (`VUDU_FB_HASH=1`).
/// Prints one `FBHASH` line per presented frame so rendered output can be
/// compared across optimization builds without writing image files.
fn fb_hash_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        env::var("VUDU_FB_HASH")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    })
}

fn hash_framebuffer(pixels: &[u32], width: usize, height: usize, frame_idx: u64) -> u64 {
    let mut a = 0xcbf2_9ce4_8422_2325u64
        ^ frame_idx
        ^ ((width as u64) << 32)
        ^ (height as u64);
    let mut b = 0x9e37_79b9_7f4a_7c15u64.rotate_left(17) ^ (pixels.len() as u64);
    let mut chunks = pixels.chunks_exact(2);
    for chunk in &mut chunks {
        let v = (chunk[0] as u64) | ((chunk[1] as u64) << 32);
        a = (a ^ v).wrapping_mul(0x0000_0100_0000_01b3);
        b = (b ^ v.rotate_left(23)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    if let Some(&last) = chunks.remainder().first() {
        a = (a ^ (last as u64)).wrapping_mul(0x0000_0100_0000_01b3);
        b = (b ^ (last as u64).rotate_left(41)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    (a ^ b.rotate_left(29)).wrapping_mul(0xbf58_476d_1ce4_e5b9)
}

fn record_fb_hash(pixels: &[u32], width: usize, height: usize, wipe: bool) {
    if !fb_hash_enabled() {
        return;
    }
    static NEXT_FRAME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let idx = NEXT_FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let hash = hash_framebuffer(pixels, width, height, idx);
    println!(
        "{} {} {}x{} {:016x}",
        if wipe { "FBHASHW" } else { "FBHASH" },
        idx,
        width,
        height,
        hash
    );
}

/// Present the framebuffer and record one completed presentation for the FPS
/// counter. The timestamp is sampled after `present_argb` returns so render
/// and platform-present cost is included; skipped passes never call this.
fn present_and_record(
    window: &mut DisplayWindow,
    pixels: &[u32],
    width: usize,
    height: usize,
    time_origin: Instant,
    fps_window: &mut timing::PresentFpsWindow,
    profile: Option<&mut profile::Profiler>,
    wipe: bool,
) {
    record_fb_hash(pixels, width, height, wipe);
    window.present_argb(pixels, width, height);
    // Keep the FPS window timestamp sampled immediately after `present_argb`
    // returns; profiling capture happens after this line so the normal
    // presentation timing contract is unchanged.
    fps_window.record_present(timing::now_ns(time_origin));
    if let Some(p) = profile {
        p.record_present(window.take_present_profile());
    }
}

#[allow(clippy::too_many_arguments)]
fn run_screen_wipe(
    window: &mut DisplayWindow,
    pal_u32: &[u32; 256],
    scale_percent: i32,
    render_height: Option<usize>,
    widescreen: bool,
    present_target: &mut (usize, usize),
    render_size: &mut (usize, usize),
    fb: &mut render::Framebuffer,
    wipe: &mut render::wipe::ScreenWipe,
    start_pixels: &[u32],
    end_pixels: &[u32],
    time_origin: Instant,
    uncapped_fps: bool,
    fps_limit: i32,
    allow_escape_abort: bool,
    menu: Option<&render::menu::Menu>,
    show_fps: bool,
    hud: &render::hud::HudMessenger,
    fps_window: &mut timing::PresentFpsWindow,
    mut profile: Option<&mut profile::Profiler>,
) -> bool {
    wipe.init_melt(fb.width, fb.height, start_pixels, end_pixels);
    // Melt progress is driven by real elapsed time at 35 steps/second while
    // presentation follows the active FPS Limit pacer (re-evaluated each pass
    // so focus changes still throttle to 35 FPS). The melt state machine stays
    // on Vanilla's 35 Hz cadence; each presentation frame interpolates between
    // the previous and next melt column states so the wipe moves smoothly at
    // the active presentation rate instead of stepping at 35 FPS. The
    // surrounding simulation clock is frozen for the duration of the wipe and
    // rebased by the caller on exit, so no catch-up debt accumulates here.
    //
    // First frame keeps the historical timing: one melt step is applied
    // immediately, then the next step is precomputed as the interpolation
    // target for the following 1/35 s interval.
    let initial_state_done = wipe.advance_tick();
    let mut target_done = if initial_state_done {
        true
    } else {
        wipe.advance_tick()
    };
    let mut melt_clock = timing::SimAccumulator::new();
    let mut last_ns = timing::now_ns(time_origin);
    let mut pacer = timing::FramePacer::new(timing::TIC_HZ as i32);
    let mut first_step = true;
    let forced_target = profile
        .as_deref()
        .and_then(|p| p.forced_resolution())
        .is_some();
    loop {
        if let Some(p) = profile.as_mut() {
            p.begin_frame();
        }
        let poll_start = profile.as_ref().map(|p| p.phase_start());
        window.poll_events();
        if !window.is_open() || (allow_escape_abort && window.escape_pressed()) {
            if let Some(p) = profile.as_deref_mut() {
                p.abort_frame();
            }
            return false;
        }
        // A live resize/mode change invalidates both full-target snapshots. Sync
        // the new target (reallocating fb/wipe) and abort this melt cleanly;
        // the outer loop immediately redraws the transitioned frame at the new
        // dimensions without replaying the wipe.
        if !forced_target
            && sync_presentation_target(
                window,
                scale_percent,
                render_height,
                widescreen,
                present_target,
                render_size,
                fb,
                wipe,
            )
        {
            if let Some(p) = profile.as_deref_mut() {
                p.abort_frame();
            }
            return true;
        }
        if profile.is_some() {
            fb.set_2d_profiling(true);
            if let Some(p) = profile.as_mut() {
                p.record_phase(profile::Phase::PollEvents, poll_start);
            }
        }
        let wipe_fps = if uncapped_fps {
            timing::effective_fps_limit(fps_limit, window.has_focus())
        } else {
            timing::TIC_HZ as i32
        };
        pacer.set_limit(wipe_fps);
        let wait_start = profile.as_ref().map(|p| p.phase_start());
        let pre_wait_ns = timing::now_ns(time_origin);
        let deadline = pacer.plan_wait(pre_wait_ns);
        timing::wait_until(time_origin, deadline);
        if let Some(p) = profile.as_mut() {
            p.record_phase(profile::Phase::PacerWait, wait_start);
        }
        let melt_start = profile.as_ref().map(|p| p.phase_start());
        let now_ns = timing::now_ns(time_origin);
        let initial_step = first_step;
        if first_step {
            first_step = false;
        } else {
            melt_clock.add_elapsed_ns(now_ns.saturating_sub(last_ns));
        }
        last_ns = now_ns;
        let mut done = false;
        let frac;
        if initial_step {
            // First iteration presents the initial melt frame immediately.
            done = initial_state_done;
            frac = if initial_state_done { 1.0 } else { 0.0 };
        } else {
            while melt_clock.consume_tic() {
                if target_done {
                    done = true;
                    break;
                }
                target_done = wipe.advance_tick();
            }
            // Uncapped Off presents the latest melt state once per 35 Hz
            // boundary (no sub-tic interpolation); Uncapped On interpolates
            // smoothly between adjacent melt states at the FPS Limit.
            frac = if done {
                1.0
            } else if uncapped_fps {
                melt_clock.frac()
            } else {
                0.0
            };
        }
        wipe.composite_melt(fb, frac);
        if let Some(p) = profile.as_mut() {
            p.record_phase(profile::Phase::WipeComposite, melt_start);
        }
        if let Some(m) = menu {
            // Menu overlay stays anchored to the centered 4:3 content on top
            // of the full-target melt.
            let menu_start = profile.as_ref().map(|p| p.phase_start());
            m.draw(fb, pal_u32);
            if let Some(p) = profile.as_mut() {
                p.record_phase(profile::Phase::MenuOverlay, menu_start);
            }
        }
        if show_fps {
            let fps_start = profile.as_ref().map(|p| p.phase_start());
            hud.draw_fps_overlay(fb, pal_u32, fps_window.fps());
            if let Some(p) = profile.as_mut() {
                p.record_phase(profile::Phase::FpsOverlay, fps_start);
            }
        }
        if let Some(p) = profile.as_mut() {
            p.add_tag(profile::TAG_WIPE);
        }
        // Wipes always present the full target with the base palette (no flash).
        present_and_record(
            window,
            &fb.pixels,
            fb.width,
            fb.height,
            time_origin,
            fps_window,
            profile.as_deref_mut(),
            true,
        );
        if let Some(p) = profile.as_deref_mut() {
            let fb2d = fb.take_2d_profile();
            p.record_fb2d(fb2d);
            p.record_focus(window.has_focus());
            if p.commit_frame() {
                return false;
            }
        }
        if done {
            return true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_interactive_map(
    stack: &WadStack,
    iwad_path: &str,
    deh: &mut deh_io::DehLoadResult,
    start: StartParams,
    cli_nomonsters: bool,
    cli_fast: bool,
    cli_respawn: bool,
    playdemo: Option<PlaybackDemo>,
    record: Option<RecordParams>,
    skiptic: usize,
    mut cfg: &mut config::DoomConfig,
    config_path: &std::path::Path,
    compat: CompatFlags,
    force_blockmap_rebuild: bool,
    profile_config: profile::ProfileConfig,
    brightmap_files: &[Vec<u8>],
) {
    let mut profile = if profile_config.enabled {
        Some(profile::Profiler::new(profile_config))
    } else {
        None
    };
    // Demo recording is single-player interactive only; `-playdemo` conflict is
    // rejected by CLI parsing as well.
    debug_assert!(record.is_none() || playdemo.is_none());
    if let Some(rec) = record.as_ref() {
        debug_assert!(!rec.name.is_empty());
        debug_assert!(
            rec.max_size
                >= if compat.contains(CompatFlags::BOOM_DEMO_SAVE) {
                    BOOM_DEMO_HEADER_SIZE + 1
                } else {
                    DEMO_HEADER_SIZE + 1
                }
        );
    }
    let mode = if stack.find_lump("MAP01").is_some() {
        GameMode::Commercial
    } else {
        GameMode::Doom1
    };
    let map_mission = mission_from_iwad(mode, iwad_path);
    let mut demo_playback = playdemo.is_some();
    let mut singledemo = playdemo.is_some();
    let mut demo_tic_idx: usize = 0;

    let mut episode = playdemo
        .as_ref()
        .map(|d| d.episode().max(1))
        .unwrap_or(start.episode);
    let mut current_map = playdemo
        .as_ref()
        .map(|d| d.map().max(1))
        .unwrap_or(start.map);
    let mut current_skill: u8 = playdemo
        .as_ref()
        .map(|d| d.skill())
        .unwrap_or(start.skill);
    let mut nomonsters = playdemo
        .as_ref()
        .map(|d| d.nomonsters())
        .unwrap_or(cli_nomonsters);
    let mut fast = playdemo
        .as_ref()
        .map(|d| d.fast())
        .unwrap_or(cli_fast);
    let mut respawn = playdemo
        .as_ref()
        .map(|d| d.respawn())
        .unwrap_or(cli_respawn);
    let mut map_name = format_map_name(mode, episode, current_map);
    let demo_overrun = playdemo
        .as_ref()
        .map(|d| d.overrun())
        .unwrap_or_default();
    let mut rng = DoomRng::new();
    // Boom's persistent global `rngseed` (starts at 1993; wall-clock shuffled
    // by `G_ReloadDefaults` on startup and each local new game).
    let mut boom_rngseed: u32 = BOOM_DEFAULT_RNGSEED;
    // Boom `G_SetFastParms` persistent `static fast` + mutated game tables.
    let mut fast_parms = FastParmsState::default();
    if compat.contains(CompatFlags::BOOM_BASE) {
        // Startup `G_InitNew` runs before loading the initial map.
        fast_parms.set(&mut deh.tables, fast || current_skill == 4);
    }
    let initial_boom = if compat.contains(CompatFlags::BOOM_BASE) {
        if let Some(demo) = playdemo.as_ref() {
            let mut state = boom_state_from_demo(demo, 0);
            // Startup config globals (`D_MAIN.C:1533-1535`) are not carried
            // in demo headers; they stay active during playback.
            state.general_translucency = cfg.translucency;
            state.pitched_sounds = cfg.pitched_sounds;
            state.max_player_corpse = cfg.max_player_corpse;
            boom_rngseed = state.options.rngseed;
            state
        } else if start.loadgame.is_some() {
            BoomState::default()
        } else {
            // `D_MAIN.C:1633`: `-record` sets `demo_insurance` to `!= 0`
            // before the initial `G_InitNew` (so the default 2 insures
            // recordings); `G_ReloadDefaults` elsewhere uses `== 1`.
            let initial_insurance =
                if record.is_some() { cfg.demo_insurance != 0 } else { cfg.demo_insurance == 1 };
            boom_state_new_game(
                &mut boom_rngseed,
                host_millis_now(),
                0,
                cli_respawn,
                cli_fast,
                cli_nomonsters,
                cfg,
                compat,
                initial_insurance,
                None,
            )
        }
    } else {
        BoomState::default()
    };
    let (lumps, mut level, mut body) = load_level_and_player(
        stack,
        mode,
        episode,
        current_map,
        &map_name,
        current_skill,
        nomonsters,
        fast,
        respawn,
        demo_playback,
        demo_playback,
        compat,
        demo_overrun,
        force_blockmap_rebuild,
        &deh.tables,
        &mut rng,
        initial_boom,
    );
    if start.deathmatch != 0 {
        level.netgame = true;
        level.deathmatch = start.deathmatch;
        body.cards = [true; 6];
        if let Some(mins) = start.level_timer_mins {
            level.level_timer_tics = Some(mins * 60 * 35);
        }
    }
    if compat.contains(CompatFlags::BOOM_SPECIALS) {
        doom_sim::boom::boom_spawn_level_limits(
            &mut level,
            start.boom_avg,
            start.boom_timer_secs,
            start.boom_frags,
        );
    }

    let title = if demo_playback {
        format!("Vudu Doom - Demo ({})", map_name)
    } else if start.autostart {
        format!("Vudu Doom - {}", map_name)
    } else {
        "Vudu Doom".to_string()
    };
    let fallback_avail = vudu_platform::primary_window_client_area().unwrap_or((640, 480));
    let fallback_monitor = vudu_platform::primary_monitor_bounds();
    let fallback_aspect = choose_display_aspect(
        fallback_monitor.map(|b| (b.full.width, b.full.height)),
        fallback_avail,
    );
    let (window_width, window_height) = profile
        .as_ref()
        .and_then(|p| p.forced_resolution())
        .unwrap_or_else(|| windowed_target_size(cfg, fallback_avail, fallback_aspect));
    let mut window = open_app_window(
        title.as_str(),
        window_width,
        window_height,
        cfg.window_mode,
    )
    .unwrap_or_else(|e| {
        eprintln!("Failed to open window: {}", e);
        process::exit(1);
    });
    // Reflect the mode actually active after open (for example if a platform
    // fullscreen request fell back to windowed).
    cfg.window_mode = window.window_mode();
    // Profiling-only render-target override: the OS may clamp a window larger
    // than the monitor work area, so keep the presentation target at the
    // requested profiling resolution and let present compose it into whatever
    // client the platform actually opened. Disabled unless VUDU_PROFILE_RES
    // was set at startup.
    let forced_target = profile.as_ref().and_then(|p| p.forced_resolution());
    let mut present_target = forced_target.unwrap_or_else(|| window.client_size());
    let mut display_area = choose_display_area(
        window.windowed_client_area(),
        vudu_platform::primary_window_client_area(),
        fallback_avail,
    );
    let mut display_aspect = choose_display_aspect(
        window
            .current_monitor_bounds()
            .map(|b| (b.full.width, b.full.height))
            .or_else(|| {
                vudu_platform::primary_monitor_bounds().map(|b| (b.full.width, b.full.height))
            }),
        display_area,
    );
    let mut base_scale_percent = config::normalize_resolution_scale(cfg.resolution_scale);
    let mut effective_scale_percent = base_scale_percent;
    let mut effective_render_height: Option<usize> = None;
    let mut render_size =
        presentation_framebuffer_size(present_target, effective_scale_percent);
    let mut base_render_height = render_size.1;
    let mut drs = render::dynamic_res::DynamicResolution::new();
    let mut drs_target_refresh = render::dynamic_res::target_refresh_hz(
        cfg.uncapped_fps,
        cfg.fps_limit,
        window.current_display_refresh_hz(),
    );
    drs.reset(drs_target_refresh);
    let mut drs_last_focus = window.has_focus();

    // Effective VSync: an explicit config choice wins; untouched configs use
    // the detected refresh-rate policy (ON for 60/75 Hz, OFF otherwise). This
    // auto value is runtime-only and not persisted as a manual choice.
    if !cfg.vsync_manual {
        cfg.vsync = config::default_vsync_for_refresh(window.current_display_refresh_hz());
    }
    window.set_vsync(cfg.vsync);
    window.set_pixel_scaling(platform_scaling_filter(cfg.pixel_scaling));

    let playpal = stack.lump_data_by_name("PLAYPAL").unwrap_or_else(|| {
        eprintln!("PLAYPAL lump not found in WAD");
        process::exit(1);
    });
    let mut pal = render::Palette::from_playpal(playpal);
    let backdrop_flat = render::load_backdrop_flat(stack, mode);
    let mut sbar = render::statusbar::StatusBar::load(|name| stack.lump_data_by_name(name));
    sbar.set_backdrop(backdrop_flat);
    sbar.start(&body);
    let mut hud = render::hud::HudMessenger::load(stack);
    hud.start(map_mission, episode, current_map, &deh.state);
    let mut menu = render::menu::Menu::load_with_deh(stack, mode, &deh.state);
    menu.sync_from_config(cfg, display_area);
    menu.set_display_info(display_area, display_aspect);
    menu.set_base_render_height(base_render_height);
    menu.configure_boom_menu(
        compat.contains(CompatFlags::BOOM_BASE),
        start.skill,
    );
    pal.set_gamma(menu.usegamma);
    let mut view_border = render::viewport::ViewBorder::load(stack, backdrop_flat);
    let pause_patch = stack.lump_data_by_name("M_PAUSE").map(|b| b.to_vec());
    let wi_render = render::intermission::IntermissionRenderer::load(stack);
    let fin_render = render::finale::FinaleRenderer::load_with_deh(stack, &deh.state);
    let mut wipe = render::wipe::ScreenWipe::new();
    let mut turn_carry = input::TurnCarry::new();
    let mut mouse_fwd_accum: f64 = 0.0;
    let mut atlas = render::textures::TextureAtlas::load_with_tables_compat(
        stack,
        &level.tables,
        compat,
    );
    let brightmap_set = render::brightmaps::BrightmapSet::load(
        stack,
        brightmap_files,
        mode,
        &level.tables.sprnames,
    );
    let mut rmap = render::viewport::RenderMap::build(
        &lumps,
        &level,
        stack,
        &mut atlas,
        mode,
        episode,
        current_map,
    );
    let mut tables = render::ColorTables::build_with_extra_colormaps_mode(
        &pal,
        atlas.colormap_lump(),
        atlas.boom_extra_colormaps(),
        menu.usegamma,
        cfg.lighting_mode,
    );
    let mut fb = render::Framebuffer::with_size_and_widescreen(
        render_size.0,
        render_size.1,
        cfg.widescreen,
    );
    let mut vp_renderer = render::viewport::ViewportRenderer::new();
    vp_renderer.reset_mapped(&mut level);
    let mut automap = render::am_map::Automap::load_with_deh(stack, &deh.state);
    if let Some(p) = profile.as_mut() {
        let client = window.client_size();
        p.set_session_info(format!(
            "iwad={} map={} client={}x{} target={}x{} fb={}x{} scale={}% widescreen={} window_mode={:?} cfg_res={}x{} screenblocks={} uncapped={} fps_limit={} show_fps={} sound_channels={}",
            iwad_path,
            map_name,
            client.0,
            client.1,
            present_target.0,
            present_target.1,
            render_size.0,
            render_size.1,
            effective_scale_percent,
            cfg.widescreen,
            window.window_mode(),
            cfg.resolution_width,
            cfg.resolution_height,
            cfg.screenblocks,
            cfg.uncapped_fps,
            cfg.fps_limit,
            cfg.show_fps,
            cfg.snd_channels,
        ));
        window.set_present_profiling(true);
        fb.set_2d_profiling(true);
    }
    let sf_path = if cfg.soundfont.is_empty() {
        None
    } else {
        Some(std::path::Path::new(&cfg.soundfont))
    };
    let mut sound = sound::DoomSound::new(
        stack,
        menu.sfx_volume,
        menu.music_volume,
        sf_path,
        &deh.state,
    );
    sound.set_num_channels(menu.snd_channels as usize);

    let mut gamestate = if demo_playback || start.autostart {
        if !(demo_playback && skiptic > 0) {
            sound.start_level_with_idmus(stack, mode, episode, current_map, level.boom.idmusnum);
        }
        GameState::Level
    } else {
        sound.start_music(stack, sound::title_music(mode));
        GameState::DemoScreen
    };
    // Vanilla initializes `wipegamestate = GS_DEMOSCREEN` (`d_main.c:188`).
    // Starting directly into a map (`-warp` / `-playdemo`) therefore wipes
    // from the initial screen, while the normal title screen does not.
    let mut wipe_gamestate = Some(GameState::DemoScreen);
    let mut usergame = start.autostart && !demo_playback;
    let mut gameaction = GameAction::Nothing;
    let mut intermission: Option<Intermission> = None;
    let mut finale: Option<Finale> = None;
    let mut last_exit = ExitKind::Normal;
    let mut didsecret = false;
    let mut dofrags_accum: i32 = 0;
    let mut level_time = 0i32;
    let mut paused = false;
    let mut app_tic = 0i32;
    let mut cheat_system = cheats::CheatSystem::from_deh(&deh.state);
    let mut boom_cheat_system = if compat.contains(CompatFlags::BOOM_BASE) {
        Some(cheats::BoomCheatSystem::from_deh(&deh.state))
    } else {
        None
    };
    let boom_game_mode = cheats::BoomGameMode::detect(stack, mode);
    let mut deferred_warp: Option<(u8, u8, u8)> = None;

    // Renderer-owned interpolation snapshots (read-only mirror of sim state).
    // `snap_requested` marks discontinuities (level swaps, respawn, warp,
    // pause/resume, wipe, demo skip, Uncapped toggle) that must snap.
    let mut render_interp = render::interp::RenderInterp::new();
    let mut snap_requested = true;

    // Vanilla `G_DoNewGame` + `G_InitNew` (`doom_og/g_game.c:1345-1483`):
    // fresh single-player game state, level/player reload, and tic-boundary swap.
    macro_rules! start_new_game {
        ($new_skill:expr, $new_episode:expr, $new_map:expr) => {{
            let new_skill = $new_skill;
            let new_episode = $new_episode;
            let new_map = $new_map;
            demo_playback = false;
            singledemo = false;
            paused = false;
            if compat.contains(CompatFlags::BOOM_BASE) {
                // Boom `G_ReloadDefaults` restores raw flags from the command line.
                nomonsters = cli_nomonsters;
                fast = cli_fast;
                respawn = cli_respawn;
            } else {
                // Vanilla `G_DoNewGame` clears these flags.
                nomonsters = false;
                fast = false;
                respawn = false;
            }
            current_skill = new_skill;
            episode = new_episode;
            current_map = new_map;
            map_name = format_map_name(mode, episode, current_map);
            if compat.contains(CompatFlags::BOOM_BASE) {
                // `G_InitNew` -> `G_SetFastParms(fastparm || skill == sk_nightmare)`.
                fast_parms.set(&mut deh.tables, fast || current_skill == 4);
            }
            rng = DoomRng::new();
            let prev_boom = if compat.contains(CompatFlags::BOOM_BASE) {
                Some(level.boom)
            } else {
                None
            };
            let boom_state = if compat.contains(CompatFlags::BOOM_BASE) {
                boom_state_new_game(
                    &mut boom_rngseed,
                    host_millis_now(),
                    app_tic,
                    respawn,
                    fast,
                    nomonsters,
                    cfg,
                    compat,
                    cfg.demo_insurance == 1,
                    prev_boom.as_ref(),
                )
            } else {
                BoomState::default()
            };
            let (new_lumps, new_level, new_body) = load_level_and_player(
                stack,
                mode,
                episode,
                current_map,
                &map_name,
                current_skill,
                nomonsters,
                fast,
                respawn,
                false,
                false,
                compat,
                demo_overrun,
                force_blockmap_rebuild,
                &deh.tables,
                &mut rng,
                boom_state,
            );
            rmap = render::viewport::RenderMap::build(
                &new_lumps,
                &new_level,
                stack,
                &mut atlas,
                mode,
                episode,
                current_map,
            );
            level = new_level;
            if compat.contains(CompatFlags::BOOM_SPECIALS) {
                doom_sim::boom::boom_spawn_level_limits(
                    &mut level,
                    start.boom_avg,
                    start.boom_timer_secs,
                    start.boom_frags,
                );
            }
            body = new_body;
            sbar.start(&body);
            hud.start(map_mission, episode, current_map, &deh.state);
            vp_renderer.reset_mapped(&mut level);
            automap.stop();
            sound.start_level_with_idmus(stack, mode, episode, current_map, level.boom.idmusnum);
            intermission = None;
            finale = None;
            level_time = 0;
            didsecret = false;
            last_exit = ExitKind::Normal;
            dofrags_accum = 0;
            usergame = true;
            gamestate = GameState::Level;
            wipe_gamestate = None;
            gameaction = GameAction::Nothing;
            deferred_warp = None;
            turn_carry.clear();
            mouse_fwd_accum = 0.0;
        }};
    }

    // Atomic commit of a fully validated staging load. All fallible load work
    // happened in `save_io::load_slot`; this point only builds the render map
    // from the new map lumps and swaps every interactive runtime local at once.
    macro_rules! commit_loaded_game {
        ($loaded:expr) => {{
            let loaded = $loaded;
            let new_episode = loaded.header.episode;
            let new_map = loaded.header.map;
            let new_skill = loaded.header.skill;
            let new_map_name = format_map_name(mode, new_episode, new_map);
            let new_rmap = render::viewport::RenderMap::build(
                &loaded.lumps,
                &loaded.level,
                stack,
                &mut atlas,
                mode,
                new_episode,
                new_map,
            );
            let restored_level_time = loaded.level.level_time;
            let restored_game_time = loaded.level.game_time;
            let loaded_fast_target =
                loaded.level.fastparm || loaded.header.skill == 4;

            // --- Commit (infallible) ---
            rmap = new_rmap;
            level = loaded.level;
            if compat.contains(CompatFlags::BOOM_BASE) {
                // Boom `G_DoLoadGame` -> `G_InitNew` -> `G_SetFastParms`.
                // Keep the persistent fast-parm state and private table copy
                // in sync with the loaded game's effective fastparm.
                fast_parms.set(&mut deh.tables, loaded_fast_target);
                level.tables = deh.tables.clone();
            }
            if compat.contains(CompatFlags::BOOM_SPECIALS) {
                doom_sim::boom::boom_spawn_level_limits(
                    &mut level,
                    start.boom_avg,
                    start.boom_timer_secs,
                    start.boom_frags,
                );
            }
            body = loaded.body;
            rng = loaded.rng;
            episode = new_episode;
            current_map = new_map;
            current_skill = new_skill;
            map_name = new_map_name;
            level_time = restored_level_time;
            didsecret = loaded.didsecret;
            // Loading a save does not change the raw CLI/demo flags. The
            // loaded level keeps its saved effective `fastparm`/
            // `respawnmonsters`; do not copy those effective values back into
            // the raw globals used for the demo header.
            // `level.game_time` is assigned `app_tic - 1` after the loop's
            // pre-increment, so setting `app_tic` to the restored value makes
            // the next tick's assignment reproduce the loaded `game_time`.
            app_tic = restored_game_time;
            demo_playback = false;
            singledemo = false;
            paused = false;
            intermission = None;
            finale = None;
            gameaction = GameAction::Nothing;
            last_exit = ExitKind::Normal;
            dofrags_accum = 0;
            usergame = true;
            gamestate = GameState::Level;
            wipe_gamestate = None;
            menu.clear_menus();
            sbar.start(&body);
            hud.start(map_mission, episode, current_map, &deh.state);
            vp_renderer.reset_mapped(&mut level);
            automap.stop();
            sound.start_level_with_idmus(stack, mode, episode, current_map, level.boom.idmusnum);
            turn_carry.clear();
            mouse_fwd_accum = 0.0;
        }};
    }

    // Startup `-loadgame <slot>`: staged load, then atomic commit on success.
    // Failures (and silent extension refusals) leave the title/startup state
    // intact. Core/I/O failures show an error message.
    if let Some(slot) = start.loadgame {
        match save_io::load_slot_with_tables_fast(
            stack,
            mode,
            slot,
            compat,
            &deh.tables,
            nomonsters,
            fast,
            respawn,
            fast_parms.fast,
            force_blockmap_rebuild,
        ) {
            Ok(loaded) => {
                commit_loaded_game!(loaded);
            }
            Err(failure) => {
                if !failure.silent {
                    eprintln!("Load failed: {}", failure.message);
                    menu.show_message(
                        format!("{}\n\npress a key.", failure.message),
                        false,
                    );
                }
                demo_playback = false;
                singledemo = false;
                paused = false;
                nomonsters = cli_nomonsters;
                fast = cli_fast;
                respawn = cli_respawn;
                usergame = false;
                gamestate = GameState::DemoScreen;
                gameaction = GameAction::Nothing;
                intermission = None;
                finale = None;
                sound.start_music(stack, sound::title_music(mode));
                wipe_gamestate = Some(GameState::DemoScreen);
            }
        }
    }

    // `G_BeginRecording`: capture the header once from the resolved startup
    // state and raw flags; it stays immutable across all later transitions.
    let (record_name, mut recorder) = match record {
        Some(rec) => {
            let recorder = if compat.contains(CompatFlags::BOOM_DEMO_SAVE) {
                // Boom `G_RecordDemo` enforces a minimum `0x20000` buffer.
                let max_size = rec.max_size.max(BOOM_MIN_MAX_DEMO_SIZE);
                let mut options = level.boom.options;
                options.respawnparm = respawn;
                options.fastparm = fast;
                options.nomonsters = nomonsters;
                let header = BoomDemoHeader {
                    compatibility: level.boom.compatibility,
                    skill: current_skill,
                    episode,
                    map: current_map,
                    deathmatch: level.deathmatch,
                    console_player: level.consoleplayer as u8,
                    options,
                    player_in_game: level.playeringame,
                };
                BoomDemoRecorder::new(header, max_size).map(AppDemoRecorder::Boom)
            } else {
                let header = build_demo_header(
                    current_skill,
                    episode,
                    current_map,
                    level.deathmatch,
                    respawn,
                    fast,
                    nomonsters,
                    level.consoleplayer,
                    level.playeringame,
                );
                DemoRecorder::new(header, rec.max_size).map(AppDemoRecorder::Vanilla)
            };
            let recorder = match recorder {
                Some(r) => Some(r),
                None => {
                    eprintln!(
                        "Failed to start demo recording '{}': buffer size {} is too small",
                        rec.name, rec.max_size
                    );
                    None
                }
            };
            (Some(rec.name), recorder)
        }
        None => (None, None),
    };
    // Cheats/menu state changes stay disabled for the whole `-record` session,
    // including after the recording is finalized by `q` or buffer-full while the
    // game remains open (Vudu continues play instead of Vanilla's `I_Error` exit).
    let recording_session = record_name.is_some();

    // `G_CheckDemoStatus` (recording branch): append `0x80`, write `<name>.lmp`
    // in CWD, and report success/failure. Taking the recorder prevents
    // double-finalization from multiple stop paths.
    macro_rules! finalize_recording {
        () => {{
            if let (Some(mut rec), Some(name)) = (recorder.take(), record_name.as_deref()) {
                let result = match &mut rec {
                    AppDemoRecorder::Vanilla(r) => demo_io::finalize_recording(r, name),
                    AppDemoRecorder::Boom(r) => demo_io::finalize_boom_recording(r, name),
                };
                match result {
                    Ok(path) => println!("Demo {} recorded", path.display()),
                    Err(message) => eprintln!("{}", message),
                }
            }
        }};
    }

    // `snap_requested` starts set so the first presentation/tic captures the
    // startup level/title state (or any startup loadgame commit) cleanly.

    // Fixed-timestep presentation scheduler (UNCAPPED_AUDIT.md Â§2).
    // `time_origin` anchors all monotonic nanosecond deadlines; the simulation
    // accumulator is exact integer `nanoseconds * 35` units and never discards
    // wall-clock debt.
    let time_origin = Instant::now();
    let mut sim_clock = timing::SimAccumulator::new();
    let mut last_sim_ns: u128 = 0;
    let mut clock_running = false;
    let mut ui_clock = timing::SimAccumulator::new();
    let mut last_ui_ns: u128 = 0;
    let mut frame_pacer = timing::FramePacer::new(if cfg.uncapped_fps {
        timing::effective_fps_limit(cfg.fps_limit, window.has_focus())
    } else {
        timing::TIC_HZ as i32
    });
    // Measured presented-frame window: always active (presentation telemetry
    // only, independent of show_fps/pacer/simulation).
    let mut fps_window = timing::PresentFpsWindow::new();
    // Repeated-frame reuse (Rank 10): paused interactive menus and static
    // title/intermission/finale frames between simulation tics. Cleared on
    // every non-eligible render/wipe frame.
    let mut repeated_frame_cache: Option<RepeatedFrameCache> = None;
    // Persistent outside-view border strips and statusbar band: `true` only
    // when the current framebuffer still contains those exact cached pixels.
    // Any later writer that can overlap them clears the corresponding flag.
    let mut border_region_valid = false;
    let mut statusbar_region_valid = false;
    let mut region_fb_identity = 0usize;
    let mut region_layout_key: Option<(usize, usize, bool, u8)> = None;
    let mut sim_tic_serial: u64 = 0;
    let mut pending_mouse_dx: f64 = 0.0;
    let mut pending_mouse_dy: f64 = 0.0;
    let mut mouse_batch_locked: bool;

    'app: while window.is_open() {
        if let Some(p) = profile.as_mut() {
            p.begin_frame();
        }
        let poll_start = profile.as_ref().map(|p| p.phase_start());
        window.poll_events();
        if !window.is_open() {
            break;
        }
        let focused_now = window.has_focus();
        if focused_now != drs_last_focus {
            drs_last_focus = focused_now;
            refresh_display_info(&window, &mut display_area, &mut display_aspect);
            menu.set_display_info(display_area, display_aspect);
            refresh_display_timing(&mut window, &mut cfg, &mut menu, &mut drs_target_refresh);
            // Focus transitions reset DRS history (Nugget resets on window
            // events) and skip the next eligible frame.
            drs.reset(drs_target_refresh);
        }
        // Follow platform-driven target changes (async X11 fullscreen resize or
        // WM/monitor changes) and sync mode changes back to config/menu.
        if forced_target.is_none() {
            let live_client = window.client_size();
            let target_resized = live_client != present_target;
            if target_resized {
                effective_render_height = None;
                effective_scale_percent = base_scale_percent;
                drs.restore_base();
                repeated_frame_cache = None;
            }
            let target_changed = sync_presentation_target(
                &window,
                effective_scale_percent,
                effective_render_height,
                cfg.widescreen,
                &mut present_target,
                &mut render_size,
                &mut fb,
                &mut wipe,
            );
            if target_resized || target_changed {
                refresh_display_info(&window, &mut display_area, &mut display_aspect);
                menu.set_display_info(display_area, display_aspect);
                refresh_display_timing(&mut window, &mut cfg, &mut menu, &mut drs_target_refresh);
                drs.reset(drs_target_refresh);
            }
            if target_changed {
                base_render_height = presentation_framebuffer_size(
                    present_target,
                    base_scale_percent,
                )
                .1;
                menu.set_base_render_height(base_render_height);
            }
        }
        if profile.is_some() {
            fb.set_2d_profiling(true);
        }
        let live_mode = window.window_mode();
        if live_mode != menu.window_mode {
            menu.set_window_mode(live_mode);
            cfg.window_mode = live_mode;
            refresh_display_info(&window, &mut display_area, &mut display_aspect);
            menu.set_display_info(display_area, display_aspect);
            refresh_display_timing(&mut window, &mut cfg, &mut menu, &mut drs_target_refresh);
            drs.reset(drs_target_refresh);
            let _ = cfg.save(config_path);
        }
        if let Some(p) = profile.as_mut() {
            p.record_phase(profile::Phase::PollEvents, poll_start);
        }
        // Vanilla `G_WriteDemoTiccmd` (`g_game.c:1508-1509`): `q` stops recording.
        if recorder.is_some() && window.is_key_down(Key::Char('q')) {
            finalize_recording!();
        }
        // Runtime presentation cadence: Uncapped Off always presents at the
        // 35 Hz tic boundary; Uncapped On follows FPS Limit (or 35 FPS when
        // the window is unfocused, while simulation keeps full real-time pace).
        let desired_fps = if cfg.uncapped_fps {
            timing::effective_fps_limit(cfg.fps_limit, window.has_focus())
        } else {
            timing::TIC_HZ as i32
        };
        frame_pacer.set_limit(desired_fps);

        // Vanilla AM_Responder clears pan/zoom state on key-up events; emulate that
        // from the platform's live key state (no key-up event queue is exposed).
        // Poll before routing key-down events so a quick one-frame tap still gets
        // one tic of pan/zoom before the following frame's poll clears it.
        if automap.is_active() {
            automap.update_key_state(
                window.is_key_down(Key::Right),
                window.is_key_down(Key::Left),
                window.is_key_down(Key::Up),
                window.is_key_down(Key::Down),
                window.is_key_down(Key::Equals),
                window.is_key_down(Key::Minus),
            );
        }

        // Route discrete key-down events through the menu/responder chain.
        let mut quit_requested = false;
        let key_events = window.take_key_events();
        let had_key_event = !key_events.is_empty();
        let is_boom = compat.contains(CompatFlags::BOOM_BASE);
        for key in key_events {
            if !is_boom
                && gamestate == GameState::DemoScreen
                && !menu.is_active()
                && matches!(key, Key::Enter | Key::Space)
            {
                menu.start_control_panel();
                continue;
            }
            let was_menu_active = menu.is_active();
            let netgame = level.netgame || level.deathmatch != 0;
            let can_play = usergame && !demo_playback;
            let mut automap_handled = false;
            let mut boom_key_consumed = false;
            let mut menu_cmd: Option<render::menu::MenuCommand> = None;
            let mut menu_consumed = false;
            let mut boom_responder_consumed = false;
            if is_boom {
                // Boom `D_ProcessEvents` (`D_MAIN.C:155-161`): `M_Responder`
                // gets first refusal; only an unconsumed event reaches
                // `G_Responder`.
                let (cmd, consumed) = menu.handle_key_with_consumed(
                    key,
                    can_play,
                    gamestate == GameState::Level,
                    netgame,
                    app_tic,
                    automap.is_active(),
                );
                menu_cmd = cmd;
                menu_consumed = consumed;
                if !consumed {
                    if gameaction == GameAction::Nothing
                        && !singledemo
                        && (demo_playback || gamestate == GameState::DemoScreen)
                    {
                        // Boom `G_Responder`: any key pops the control panel
                        // during demo playback or on the title screen.
                        menu.start_control_panel();
                        boom_responder_consumed = true;
                    } else if gamestate == GameState::Level {
                        // `HU_Responder` has no chat input to consume here;
                        // `ST_Responder` runs `M_FindCheats` before
                        // `AM_Responder` (`G_GAME.C:630-638`).
                        if let Some(byte) = cheats::key_to_doom_byte(key) {
                            let boom_ctx = cheats::BoomCheatContext {
                                mode: boom_game_mode,
                                skill: current_skill,
                                deathmatch: level.deathmatch != 0,
                                netgame,
                                menu_active: menu.is_active(),
                                demo: demo_playback || recording_session,
                                automap_active: automap.is_active(),
                                deh_parm: start.deh_parm,
                            };
                            let resp = {
                                let mut world = cheats::BoomCheatWorld {
                                    body: &mut body,
                                    level: &mut level,
                                    rng: &mut rng,
                                    deh: &deh.state,
                                };
                                match boom_cheat_system.as_mut() {
                                    Some(sys) => sys.handle_key(byte, &boom_ctx, &mut world),
                                    None => cheats::BoomCheatResponse::default(),
                                }
                            };
                            if resp.eaten {
                                boom_key_consumed = true;
                                if let Some(id) = resp.effects.change_music {
                                    sound.change_music(stack, id, true);
                                }
                                if let Some(warp) = resp.effects.warp {
                                    deferred_warp =
                                        Some((warp.skill, warp.episode, warp.map));
                                }
                                if let Some(msg) = resp.effects.hud_message {
                                    hud.push_owned_message(msg, false);
                                }
                                if resp.effects.automap_ddt {
                                    automap.cycle_cheating();
                                }
                                if let Some(on) = resp.effects.fast_parms {
                                    fast = on;
                                    level.fastparm = on;
                                    // Boom `G_SetFastParms`: mutate the
                                    // persistent tables and live level clone.
                                    fast_parms.set(&mut deh.tables, on);
                                    level.tables = deh.tables.clone();
                                }
                            }
                        }
                        if !boom_key_consumed {
                            // Boom `iddt` lives in the cheat table, so the
                            // automap itself must not also consume it.
                            automap_handled = automap.handle_keydown(
                                key,
                                episode,
                                current_map,
                                &level,
                                &body,
                                level.deathmatch != 0,
                                false,
                                fb.width,
                                fb.height,
                                fb.widescreen,
                            );
                            if let Some(msg) = automap.take_message() {
                                hud.push_message(&msg, false);
                            }
                        }
                    }
                }
            } else {
            if !was_menu_active && gamestate == GameState::Level {
                // Vanilla M_Responder handles Escape/F-keys (and `-`/`=` screen size only
                // when the automap is not active); otherwise G_Responder routes to AM_Responder.
                let menu_takes_precedence = matches!(
                    key,
                    Key::Escape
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
                ) || (matches!(key, Key::Minus | Key::Equals) && !automap.is_active());
                if !menu_takes_precedence {
                    let cheat_ctx = cheats::CheatContext {
                        mode,
                        skill: current_skill,
                        deathmatch: level.deathmatch != 0,
                        coop: level.netgame && level.deathmatch == 0,
                        netgame: level.netgame || level.deathmatch != 0,
                        menu_active: false,
                        demo: demo_playback,
                        nightmare: current_skill == 4,
                    };
                    // Vanilla `G_Responder` calls `ST_Responder` before `AM_Responder`
                    // for `GS_LEVEL` key events; cheats are app-side and gated off in
                    // demos / network / menu-excluded modes by their masks. While
                    // recording, cheats/idclev are disabled because their state
                    // changes are not encoded in the tic stream.
                        let cheat_input_allowed = cheat_sequence_input_allowed(
                            usergame,
                            demo_playback,
                            recording_session,
                        );
                        if cheat_input_allowed {
                            if let Some(byte) = cheats::key_to_doom_byte(key) {
                                if let Some(outcome) = cheat_system.handle_key(
                                    byte,
                                    &cheat_ctx,
                                    &mut body,
                                    &level.tables,
                                ) {
                                    match outcome {
                                        cheats::CheatOutcome::ChangeMusic { id } => {
                                            sound.change_music(stack, id, true);
                                        }
                                        cheats::CheatOutcome::Warp {
                                            skill,
                                            episode: ep,
                                            map,
                                        } => {
                                            deferred_warp = Some((skill, ep, map));
                                        }
                                        cheats::CheatOutcome::DynamicMessage(msg) => {
                                            hud.push_owned_message(msg, false);
                                        }
                                    }
                                }
                            }
                        }
                    let iddt_allowed = iddt_input_allowed(recording_session, &cheat_ctx);
                    automap_handled = automap.handle_keydown(
                        key,
                        episode,
                        current_map,
                        &level,
                        &body,
                        level.deathmatch != 0,
                        iddt_allowed,
                        fb.width,
                        fb.height,
                        fb.widescreen,
                    );
                    if let Some(msg) = automap.take_message() {
                        hud.push_message(&msg, false);
                    }
                }
            }
                if !automap_handled && !boom_key_consumed {
                    menu_cmd = menu.handle_key(
                        key,
                        can_play,
                        gamestate == GameState::Level,
                        netgame,
                        app_tic,
                    );
                }
            }
            if let Some(cmd) = menu_cmd {
                    if recording_blocks_menu_command(&cmd, recording_session) {
                        menu.show_message(
                            "you can't do that while recording a demo!\n\npress a key."
                                .to_string(),
                            false,
                        );
                    } else {
                    match cmd {
                    render::menu::MenuCommand::NewGame { skill, episode: ep, map } => {
                        // Vanilla `G_CheckDemoStatus`: reset demo flags when leaving demo playback.
                        demo_playback = false;
                        singledemo = false;
                        paused = false;
                        if compat.contains(CompatFlags::BOOM_BASE) {
                            // Boom `G_ReloadDefaults` restores raw CLI flags.
                            nomonsters = cli_nomonsters;
                            fast = cli_fast;
                            respawn = cli_respawn;
                        } else {
                            // Vanilla `G_DoNewGame` clears raw gameplay flags before
                            // `G_InitNew`; they do not fall back to CLI values.
                            nomonsters = false;
                            fast = false;
                            respawn = false;
                        }
                        current_skill = skill;
                        episode = ep;
                        current_map = map;
                        map_name = format_map_name(mode, episode, current_map);
                        if compat.contains(CompatFlags::BOOM_BASE) {
                            fast_parms.set(&mut deh.tables, fast || current_skill == 4);
                        }
                        rng = DoomRng::new();
                        let prev_boom = if compat.contains(CompatFlags::BOOM_BASE) {
                            Some(level.boom)
                        } else {
                            None
                        };
                        let boom_state = if compat.contains(CompatFlags::BOOM_BASE) {
                            boom_state_new_game(
                                &mut boom_rngseed,
                                host_millis_now(),
                                app_tic,
                                respawn,
                                fast,
                                nomonsters,
                                cfg,
                                compat,
                                cfg.demo_insurance == 1,
                                prev_boom.as_ref(),
                            )
                        } else {
                            BoomState::default()
                        };
                        let (new_lumps, new_level, new_body) = load_level_and_player(
                            stack,
                            mode,
                            episode,
                            current_map,
                            &map_name,
                            current_skill,
                            nomonsters,
                            fast,
                            respawn,
                            false,
                            false,
                            compat,
                            demo_overrun,
                            force_blockmap_rebuild,
                            &deh.tables,
                            &mut rng,
                            boom_state,
                        );
                        rmap = render::viewport::RenderMap::build(
                            &new_lumps,
                            &new_level,
                            stack,
                            &mut atlas,
                            mode,
                            episode,
                            current_map,
                        );
                        level = new_level;
                        if compat.contains(CompatFlags::BOOM_SPECIALS) {
                            doom_sim::boom::boom_spawn_level_limits(
                                &mut level,
                                start.boom_avg,
                                start.boom_timer_secs,
                                start.boom_frags,
                            );
                        }
                        body = new_body;
                        sbar.start(&body);
                        hud.start(map_mission, episode, current_map, &deh.state);
                        vp_renderer.reset_mapped(&mut level);
                        automap.stop();
                        sound.start_level_with_idmus(stack, mode, episode, current_map, level.boom.idmusnum);
                        intermission = None;
                        finale = None;
                        level_time = 0;
                        usergame = true;
                        gamestate = GameState::Level;
                        wipe_gamestate = None;
                        gameaction = GameAction::Nothing;
                        turn_carry.clear();
                        mouse_fwd_accum = 0.0;
                        pending_mouse_dx = 0.0;
                        pending_mouse_dy = 0.0;
                        snap_requested = true;
                    }
                    render::menu::MenuCommand::SaveGame { slot, description }
                    | render::menu::MenuCommand::QuickSave { slot, description } => {
                        if demo_playback || gamestate != GameState::Level || !usergame {
                            menu.show_message(deh.state.string_text("SAVEDEAD"), false);
                        } else if level.netgame || level.deathmatch != 0 {
                            menu.show_message(
                                "you can't save in a network game!\n\npress a key."
                                    .to_string(),
                                false,
                            );
                        } else {
                            match save_io::save_slot(
                                stack,
                                &level,
                                &body,
                                &rng,
                                vp_renderer.mapped_lines(),
                                slot,
                                &description,
                                didsecret,
                            ) {
                                Ok(()) => {
                                    hud.push_message(&deh.state.string_text("GGSAVED"), true);
                                    menu.set_slot_summaries(save_io::read_slot_summaries());
                                }
                                Err(failure) => {
                                    eprintln!("Save failed: {}", failure.message);
                                    menu.show_message(
                                        format!("Save failed: {}\n\npress a key.", failure.message),
                                        false,
                                    );
                                }
                            }
                        }
                    }
                    render::menu::MenuCommand::LoadGame { slot }
                    | render::menu::MenuCommand::QuickLoad { slot } => {
                        if level.netgame || level.deathmatch != 0 {
                            menu.show_message(
                                "you can't do load while in a net game!\n\npress a key."
                                    .to_string(),
                                false,
                            );
                        } else {
                            match save_io::load_slot_with_tables_fast(
                                stack,
                                mode,
                                slot,
                                compat,
                                &deh.tables,
                                nomonsters,
                                fast,
                                respawn,
                                fast_parms.fast,
                                force_blockmap_rebuild,
                            ) {
                                Ok(loaded) => {
                                    commit_loaded_game!(loaded);
                                    pending_mouse_dx = 0.0;
                                    pending_mouse_dy = 0.0;
                                    // Discard any other key events queued for this
                                    // frame so they cannot act on the loaded level.
                                    break;
                                }
                                Err(failure) => {
                                    if !failure.silent {
                                        eprintln!("Load failed: {}", failure.message);
                                        menu.show_message(
                                            format!("{}\n\npress a key.", failure.message),
                                            false,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    render::menu::MenuCommand::EndGame => {
                        demo_playback = false;
                        singledemo = false;
                        paused = false;
                        nomonsters = cli_nomonsters;
                        fast = cli_fast;
                        respawn = cli_respawn;
                        intermission = None;
                        finale = None;
                        automap.stop();
                        usergame = false;
                        gamestate = GameState::DemoScreen;
                        sound.start_music(stack, sound::title_music(mode));
                        wipe_gamestate = None;
                        gameaction = GameAction::Nothing;
                        turn_carry.clear();
                        mouse_fwd_accum = 0.0;
                        pending_mouse_dx = 0.0;
                        pending_mouse_dy = 0.0;
                        snap_requested = true;
                    }
                    render::menu::MenuCommand::SettingsChanged => {
                        let prev_uncapped = cfg.uncapped_fps;
                        let prev_fps_limit = cfg.fps_limit;
                        menu.write_to_config(cfg);
                        cfg.fps_limit = timing::clamp_fps_limit(cfg.fps_limit);
                        let new_fps = if cfg.uncapped_fps {
                            timing::effective_fps_limit(cfg.fps_limit, window.has_focus())
                        } else {
                            timing::TIC_HZ as i32
                        };
                        if new_fps != frame_pacer.limit_fps() {
                            frame_pacer.set_limit(new_fps);
                        }
                        // Show FPS is display-only and intentionally excluded
                        // from pacer/interpolation-snap side effects.
                        if cfg.uncapped_fps != prev_uncapped
                            || cfg.fps_limit != prev_fps_limit
                        {
                            snap_requested = true;
                            frame_pacer.reset();
                        }
                        window.set_pixel_scaling(platform_scaling_filter(cfg.pixel_scaling));
                        if let Err(err) = window.set_window_mode(cfg.window_mode) {
                            eprintln!("Failed to set window mode: {}", err);
                        }
                        let live_mode = window.window_mode();
                        if live_mode != cfg.window_mode {
                            cfg.window_mode = live_mode;
                            menu.set_window_mode(live_mode);
                        }
                        refresh_display_info(&window, &mut display_area, &mut display_aspect);
                        menu.set_display_info(display_area, display_aspect);
                        let refresh_hz = window.current_display_refresh_hz();
                        if !cfg.vsync_manual {
                            cfg.vsync = config::default_vsync_for_refresh(refresh_hz);
                            menu.vsync = cfg.vsync;
                        }
                        window.set_vsync(cfg.vsync);
                        // Resolution/widescreen changes resize the existing window in
                        // place on its current monitor; fullscreen covers the
                        // monitor and remembers the windowed target for exit.
                        if window.window_mode() == WindowMode::Windowed {
                            let (want_w, want_h) =
                                windowed_target_size(cfg, display_area, display_aspect);
                            if window.client_size() != (want_w, want_h) {
                                if let Err(err) = window.resize_windowed_client(want_w, want_h) {
                                    eprintln!(
                                        "Failed to resize window to {}x{}: {}",
                                        want_w, want_h, err
                                    );
                                }
                            }
                        }
                        let new_base_scale = config::normalize_resolution_scale(cfg.resolution_scale);
                        base_scale_percent = new_base_scale;
                        effective_scale_percent = base_scale_percent;
                        effective_render_height = None;
                        drs_target_refresh = render::dynamic_res::target_refresh_hz(
                            cfg.uncapped_fps,
                            cfg.fps_limit,
                            refresh_hz,
                        );
                        drs.restore_base();
                        drs.reset(drs_target_refresh);
                        pal.set_gamma(menu.usegamma);
                        tables.sync_lighting_mode(
                            &pal,
                            atlas.colormap_lump(),
                            atlas.boom_extra_colormaps(),
                            cfg.lighting_mode,
                        );
                        repeated_frame_cache = None;
                        let _ = cfg.save(config_path);
                        sound.set_num_channels(cfg.snd_channels.clamp(1, 8) as usize);
                        if forced_target.is_none() {
                            sync_presentation_target(
                                &window,
                                effective_scale_percent,
                                effective_render_height,
                                cfg.widescreen,
                                &mut present_target,
                                &mut render_size,
                                &mut fb,
                                &mut wipe,
                            );
                        } else {
                            let client = present_target;
                            apply_presentation_target(
                                client,
                                effective_scale_percent,
                                cfg.widescreen,
                                &mut present_target,
                                &mut render_size,
                                &mut fb,
                                &mut wipe,
                            );
                        }
                        base_render_height = presentation_framebuffer_size(
                            present_target,
                            base_scale_percent,
                        )
                        .1;
                        menu.set_base_render_height(base_render_height);
                    }
                    render::menu::MenuCommand::Quit => {
                        quit_requested = true;
                        break;
                    }
                    }
                    }
                } else if !automap_handled
                    && !boom_key_consumed
                    && !menu_consumed
                    && !boom_responder_consumed
                    && !was_menu_active
                    && !menu.is_active()
                    && gamestate == GameState::Level
                    && key == Key::Enter
                {
                    hud.on_key_enter();
                }
            if menu.take_slot_refresh_request() {
                menu.set_slot_summaries(save_io::read_slot_summaries());
            }
            if let Some((msg, force)) = menu.take_hud_message() {
                hud.push_message(&msg, force);
            }
        }
        // Vanilla menu behavior audited during demo recording: while the menu
        // is active the game is paused and no demo tics are written; recording
        // resumes normally when the menu closes. Restore `app_tic` so the
        // recorded tic stream and `level.game_time` stay aligned across the
        // skipped menu interval.
        let menu_pauses_tick = menu_pauses_interactive_tick(menu.is_active(), demo_playback);
        let skip_recorded_menu_tic = skips_demo_tic_for_playing_menu(
            recorder.is_some(),
            menu.is_active(),
            demo_playback,
        );
        if quit_requested {
            break;
        }

        // Deferred `idclev` warp (`G_DeferedInitNew` -> `ga_newgame` ->
        // `G_DoNewGame`): swap in the fresh level before this tic's sim/action
        // processing, mirroring the interactive NewGame menu path.
        if let Some((warp_skill, warp_episode, warp_map)) = deferred_warp.take() {
            start_new_game!(warp_skill, warp_episode, warp_map);
            clock_running = false;
            sim_clock.clear();
            pending_mouse_dx = 0.0;
            pending_mouse_dy = 0.0;
        }

        // ----------------------------------------------------------------
        // Fixed-timestep clock and frame pacer (UNCAPPED_AUDIT.md Â§2, Â§7).
        // Events are processed once per pass; simulation tics are detached
        // from rendered frames below.
        // ----------------------------------------------------------------
        let skipping_fast = demo_playback && demo_tic_idx < skiptic;
        let sim_running_pre = gamestate != GameState::DemoScreen && !menu_pauses_tick;
        let pacer_start = profile.as_ref().map(|p| p.phase_start());
        if !skipping_fast {
            // Never sleep while due simulation tics are waiting: render is
            // sacrificed before simulation, and wall-clock debt is retained.
            let backlog_due = clock_running
                && sim_running_pre
                && sim_clock.tics_due() > 0;
            if !backlog_due {
                let uncapped_off_sim = !cfg.uncapped_fps && sim_running_pre;
                if uncapped_off_sim {
                    // Uncapped Off presents once per simulation tic boundary.
                    // Wake directly on the exact integer accumulator deadline
                    // instead of an independent 35 Hz pacer so wake jitter can
                    // never skip a boundary frame. When the clock is not yet
                    // running there is no deadline; the clock init pass below
                    // rebases and the following pass waits normally.
                    if clock_running {
                        let wait_ns = sim_clock.ns_until_next_tic();
                        if wait_ns > 0 {
                            timing::wait_until(
                                time_origin,
                                last_sim_ns.saturating_add(wait_ns),
                            );
                        }
                    }
                } else {
                    let pre_wait_ns = timing::now_ns(time_origin);
                    let deadline = frame_pacer.plan_wait(pre_wait_ns);
                    timing::wait_until(time_origin, deadline);
                }
            }
            // Drain OS input that arrived during the pacer sleep before the
            // frame's tic/render work so raw mouse motion is not delayed by an
            // extra presentation slot.
            window.poll_events();
            if !window.is_open() {
                break;
            }
        }
        if let Some(p) = profile.as_mut() {
            p.record_phase(profile::Phase::PacerWait, pacer_start);
        }
        // Single monotonic sample after any pacer wait; used for the
        // simulation accumulator, UI ticker, and render fraction.
        let now_ns = timing::now_ns(time_origin);

        let ui_start = profile.as_ref().map(|p| p.phase_start());
        if !skipping_fast {
            ui_clock.add_elapsed_ns(now_ns.saturating_sub(last_ui_ns));
            last_ui_ns = now_ns;
            while ui_clock.consume_tic() {
                menu.tick();
            }
        } else {
            // `-skiptic` fast-forwards without pacing or UI ticks.
            last_ui_ns = now_ns;
        }
        if let Some(p) = profile.as_mut() {
            p.record_phase(profile::Phase::UiTick, ui_start);
        }

        let sim_running = gamestate != GameState::DemoScreen && !menu_pauses_tick;
        if skipping_fast {
            sim_clock.clear();
            clock_running = false;
            last_sim_ns = now_ns;
        } else if sim_running {
            if !clock_running {
                // Entering a running state (startup/menu close/pause resume):
                // rebase without a catch-up burst.
                clock_running = true;
                sim_clock.clear();
                last_sim_ns = now_ns;
                snap_requested = true;
            } else {
                // Credit all elapsed wall time; never clamp/drop low-FPS debt.
                sim_clock.add_elapsed_ns(now_ns.saturating_sub(last_sim_ns));
                last_sim_ns = now_ns;
            }
        } else {
            if clock_running {
                clock_running = false;
                snap_requested = true;
            }
            sim_clock.clear();
            last_sim_ns = now_ns;
        }

        // Pointer capture is evaluated once per presentation pass; raw mouse
        // displacement is accumulated here and consumed once by the first
        // simulation tic of the batch (never multiplied across catch-up tics).
        let input_start = profile.as_ref().map(|p| p.phase_start());
        let want_capture =
            wants_mouse_capture(cfg.use_mouse != 0, menu.is_active(), demo_playback, gamestate);
        window.set_mouse_capture(want_capture);
        // Capture loss (focus loss, alt-tab, UI release) must not replay stale
        // accumulated mouse motion once play resumes. Keep requesting capture
        // as before, but only feed input/carry while the window is focused.
        let capture_active = want_capture && window.has_focus();
        let (raw_dx, raw_dy) = window.take_mouse_delta();
        if capture_active {
            pending_mouse_dx += raw_dx;
            pending_mouse_dy += raw_dy;
        } else {
            pending_mouse_dx = 0.0;
            pending_mouse_dy = 0.0;
            turn_carry.clear();
            mouse_fwd_accum = 0.0;
        }
        // Whether the current frame's pending mouse X maps to strafing rather
        // than turning (same rule as the per-tic input builder below). Used
        // only to project immediate visual yaw on render-only frames.
        let strafe_held = {
            let key_down_now = |code: i32| {
                config::doom_code_to_platform_key(code).is_some_and(|k| {
                    if automap.consumes_arrow_keys()
                        && matches!(k, Key::Up | Key::Down | Key::Left | Key::Right)
                    {
                        false
                    } else {
                        window.is_key_down(k)
                    }
                })
            };
            let mouse_down_now = |code: i32| -> bool {
                if !capture_active {
                    return false;
                }
                match code {
                    0 => window.is_mouse_button_down(MouseButton::Left),
                    1 => window.is_mouse_button_down(MouseButton::Right),
                    2 => window.is_mouse_button_down(MouseButton::Middle),
                    _ => false,
                }
            };
            key_down_now(cfg.key_strafe) || mouse_down_now(cfg.mouseb_strafe)
        };
        mouse_batch_locked = false;
        if let Some(p) = profile.as_mut() {
            p.record_phase(profile::Phase::InputBuild, input_start);
        }

        let mut tics_done: usize = 0;
        let mut skip_completed = false;
        let mut quit_app = false;
        let sim_start = profile.as_ref().map(|p| p.phase_start());
        loop {
            let skipping = demo_playback && demo_tic_idx < skiptic;
            if skipping {
                if tics_done >= timing::MAX_CATCHUP_BATCH {
                    break;
                }
            } else if !sim_running
                || tics_done >= timing::MAX_CATCHUP_BATCH
                || sim_clock.tics_due() == 0
            {
                break;
            }
            // Any executed tic may change intermission/finale/automap draw
            // state; invalidate repeated-frame reuse for this pass.
            sim_tic_serial = sim_tic_serial.wrapping_add(1);
            // `app_tic` advances once per simulation tic (never per render
            // frame). The menu-paused recording path keeps its old restore.
            // Move the last post-tic snapshot into `prev` before any sim
            // mutation. Pending snaps skip this so the new state is captured
            // cleanly after the tic without mixing level epochs.
            if !skipping && !snap_requested {
                render_interp.before_tic();
            }
            let prev_app_tic = app_tic;
            app_tic = app_tic.wrapping_add(1);
            if skip_recorded_menu_tic {
                app_tic = prev_app_tic;
            }

        // Vanilla `G_Ticker`: during demo playback, `PST_REBORN` reloads the current level
        // at the start of the tic (matching `G_DoReborn` -> `G_DoLoadLevel`).
        if demo_playback
            && gamestate == GameState::Level
            && body.player_state == doom_sim::player::PlayerState::Reborn
        {
            let boom_state =
                boom_state_level_transition(&level, app_tic.wrapping_sub(1));
            let (new_lumps, new_level, new_body) = load_level_and_player(
                stack,
                mode,
                episode,
                current_map,
                &map_name,
                current_skill,
                nomonsters,
                fast,
                respawn,
                true,
                true,
                compat,
                demo_overrun,
                force_blockmap_rebuild,
                &deh.tables,
                &mut rng,
                boom_state,
            );
            rmap = render::viewport::RenderMap::build(
                &new_lumps,
                &new_level,
                stack,
                &mut atlas,
                mode,
                episode,
                current_map,
            );
            level = new_level;
            if compat.contains(CompatFlags::BOOM_SPECIALS) {
                doom_sim::boom::boom_spawn_level_limits(
                    &mut level,
                    start.boom_avg,
                    start.boom_timer_secs,
                    start.boom_frags,
                );
            }
            body = new_body;
            sbar.start(&body);
            hud.start(map_mission, episode, current_map, &deh.state);
            vp_renderer.reset_mapped(&mut level);
            automap.stop();
            if !skipping {
                sound.start_level_with_idmus(stack, mode, episode, current_map, level.boom.idmusnum);
                wipe_gamestate = None;
            }
            level_time = 0;
            turn_carry.clear();
            mouse_fwd_accum = 0.0;
            pending_mouse_dx = 0.0;
            pending_mouse_dy = 0.0;
            snap_requested = true;
        }

        // Process pending GameAction at start of tic (`G_Ticker`), except while
        // the pause menu holds the interactive game frozen (including
        // intermission/finale transitions).
        while !menu_pauses_tick && gameaction != GameAction::Nothing {
            match gameaction {
                GameAction::Completed => {
                    gameaction = GameAction::Nothing;
                    automap.stop();
                    let exit = level.exit_requested.take().unwrap_or(ExitKind::Normal);
                    last_exit = exit;
                    if mode == GameMode::Doom1 && current_map == 8 {
                        finale = Some(Finale::start_doom1(
                            episode,
                            current_map,
                            render::finale::doom1_finale_text_len(episode, &deh.state),
                        ));
                        if !skipping {
                            sound.change_music(stack, sound::MusicId::Victor, true);
                        }
                        gamestate = GameState::Finale;
                    } else {
                        if mode == GameMode::Doom1 && current_map == 9 {
                            didsecret = true;
                        }
                        if level.netgame {
                            let mut players_arr = [body; doom_sim::player::MAXPLAYERS];
                            for i in 0..doom_sim::player::MAXPLAYERS {
                                players_arr[i] = *doom_sim::player::pbody(&level, &body, i);
                            }
                            intermission = Some(Intermission::start_netgame(
                                &level.tables,
                                mode,
                                episode,
                                current_map,
                                exit,
                                didsecret,
                                level_time,
                                &players_arr,
                                level.playeringame,
                                level.netgame,
                                level.deathmatch,
                                level.totalkills.max(1) as i32,
                                level.totalitems.max(1) as i32,
                                level.totalsecret.max(1) as i32,
                                level.compat,
                                &mut dofrags_accum,
                                Some(&level.umap_info),
                            ));
                        } else {
                            intermission = Some(Intermission::start(
                                &level.tables,
                                mode,
                                episode,
                                current_map,
                                exit,
                                didsecret,
                                level_time,
                                level.killcount as i32,
                                level.totalkills.max(1) as i32,
                                body.item_count as i32,
                                level.totalitems.max(1) as i32,
                                body.secret_count as i32,
                                level.totalsecret.max(1) as i32,
                                level.compat,
                                Some(&level.umap_info),
                            ));
                        }
                        if exit == ExitKind::Secret {
                            didsecret = true;
                        }
                        if !skipping {
                            // Vanilla `WI_Ticker` (`wi_stuff.c:1503-1515`) starts
                            // intermission music on the same transition tick as
                            // `WI_Start`, independent of the screen wipe.
                            sound.change_music(stack, sound::intermission_music(mode), true);
                        }
                        gamestate = GameState::Intermission;
                    }
                    snap_requested = true;
                }
                GameAction::WorldDone => {
                    gameaction = GameAction::Nothing;
                    if let Some(wi) = intermission.take() {
                        current_map = wi.next_map;
                        episode = wi.next_episode.max(1);
                    } else if let Some(fin) = finale.take() {
                        current_map = fin.next_map;
                    }
                    map_name = format_map_name(mode, episode, current_map);
                    let was_dead = body.player_state == doom_sim::player::PlayerState::Dead;
                    let prev_weapons = body.weapons;
                    let prev_health = body.health;
                    let prev_armorpoints = body.armorpoints;
                    let prev_armortype = body.armortype;
                    // Vanilla `G_PlayerFinishLevel` clears powers/cards but keeps
                    // `player_t.cheats` (iddqd/idclip persist across map exits).
                    let prev_cheats = body.cheats;
                    // Preserve multiplayer mode across level transitions so
                    // netgame/deathmatch cheat exclusions stay active.
                    let net = NetGameConfig {
                        netgame: level.netgame,
                        deathmatch: level.deathmatch,
                        playeringame: level.playeringame,
                        consoleplayer: level.consoleplayer,
                    };
                    let (prev_usedown, prev_attackdown) = if was_dead {
                        (true, true)
                    } else {
                        (body.usedown, body.attackdown)
                    };
                    let mut boom_state =
                        boom_state_level_transition(&level, app_tic.wrapping_sub(1));
                    if compat.contains(CompatFlags::BOOM_BASE) {
                        // Boom `G_DoWorldDone`: allow the next level's music.
                        boom_state.idmusnum = -1;
                    }
                    let (new_lumps, mut new_level, mut new_body) = load_level_and_player_net(
                        stack,
                        mode,
                        episode,
                        current_map,
                        &map_name,
                        current_skill,
                        nomonsters,
                        fast,
                        respawn,
                        prev_usedown,
                        prev_attackdown,
                        compat,
                        demo_overrun,
                        force_blockmap_rebuild,
                        &deh.tables,
                        &mut rng,
                        net,
                        boom_state,
                    );
                    rmap = render::viewport::RenderMap::build(
                        &new_lumps,
                        &new_level,
                        stack,
                        &mut atlas,
                        mode,
                        episode,
                        current_map,
                    );
                    if !was_dead {
                        new_body.weapons = prev_weapons;
                        new_body.weapons.setup_psprites(&new_level.tables);
                        new_body.health = prev_health;
                        // `G_DoLoadLevel` -> `P_SpawnPlayer` sets
                        // `mobj->health = p->health` on the new level mobj.
                        new_body.mobj_health = prev_health;
                        new_body.armorpoints = prev_armorpoints;
                        new_body.armortype = prev_armortype;
                        new_body.cheats = prev_cheats;
                    }
                    assign_player_start_health(&mut new_level, &new_body);
                    level = new_level;
                    if compat.contains(CompatFlags::BOOM_SPECIALS) {
                        doom_sim::boom::boom_spawn_level_limits(
                            &mut level,
                            start.boom_avg,
                            start.boom_timer_secs,
                            start.boom_frags,
                        );
                    }
                    body = new_body;
                    sbar.start(&body);
                    hud.start(map_mission, episode, current_map, &deh.state);
                    vp_renderer.reset_mapped(&mut level);
                    automap.stop();
                    if !skipping {
                        sound.start_level_with_idmus(stack, mode, episode, current_map, level.boom.idmusnum);
                        // Vanilla `P_SetupPsprites` -> `P_BringUpWeapon` (`p_pspr.c:145-146`):
                        // entering a level while holding the chainsaw plays `sfx_sawup` immediately.
                        if body.weapons.ready_weapon == doom_sim::weapons::WP_CHAINSAW {
                            sound.handle_event(
                                doom_sim::sound::SoundEvent::Start {
                                    sfx: doom_sim::sound::SfxId::Sawup,
                                    origin: doom_sim::sound::SoundOrigin::Player,
                                },
                                body.x.0,
                                body.y.0,
                                body.angle,
                                current_map,
                            );
                        }
                    }
                    level_time = 0;
                    gamestate = GameState::Level;
                    turn_carry.clear();
                    mouse_fwd_accum = 0.0;
                    pending_mouse_dx = 0.0;
                    pending_mouse_dy = 0.0;
                    snap_requested = true;
                }
                GameAction::Nothing => {}
            }
        }

        let mouse_btn_down = |code: i32| -> bool {
            if !capture_active {
                return false;
            }
            match code {
                0 => window.is_mouse_button_down(MouseButton::Left),
                1 => window.is_mouse_button_down(MouseButton::Right),
                2 => window.is_mouse_button_down(MouseButton::Middle),
                _ => false,
            }
        };

        // Config-driven Vanilla `G_BuildTiccmd` (`doom_og/g_game.c:260-355`).
        const FORWARDMOVE: [i8; 2] = [0x19, 0x32]; // [25, 50]
        const SIDEMOVE: [i8; 2] = [0x18, 0x28];    // [24, 40]
        const ANGLETURN: [i16; 2] = [640, 1280];
        const MAXPLMOVE: i32 = 50;

        let key_down = |code: i32| {
            config::doom_code_to_platform_key(code).is_some_and(|k| {
                // When the automap consumes pan arrows (`!followplayer`), Vanilla
                // AM_Responder eats their key-down events so they don't turn/move.
                if automap.consumes_arrow_keys()
                    && matches!(k, Key::Up | Key::Down | Key::Left | Key::Right)
                {
                    false
                } else {
                    window.is_key_down(k)
                }
            })
        };
        let speed = usize::from(input::effective_run(
            cfg.always_run,
            key_down(cfg.key_speed),
        ));
        let strafe = key_down(cfg.key_strafe) || mouse_btn_down(cfg.mouseb_strafe);

        let mut forward_move_i32: i32 = 0;
        if key_down(cfg.key_up) || mouse_btn_down(cfg.mouseb_forward) {
            forward_move_i32 += FORWARDMOVE[speed] as i32;
        }
        if key_down(cfg.key_down) {
            forward_move_i32 -= FORWARDMOVE[speed] as i32;
        }
        let mut side_move_i32: i32 = 0;
        if key_down(cfg.key_straferight) {
            side_move_i32 += SIDEMOVE[speed] as i32;
        }
        if key_down(cfg.key_strafeleft) {
            side_move_i32 -= SIDEMOVE[speed] as i32;
        }
        let mut keyboard_turn: i16 = 0;
        if strafe {
            if key_down(cfg.key_right) {
                side_move_i32 += SIDEMOVE[speed] as i32;
            }
            if key_down(cfg.key_left) {
                side_move_i32 -= SIDEMOVE[speed] as i32;
            }
        } else {
            if key_down(cfg.key_left) {
                keyboard_turn = keyboard_turn.saturating_add(ANGLETURN[speed]);
            }
            if key_down(cfg.key_right) {
                keyboard_turn = keyboard_turn.saturating_sub(ANGLETURN[speed]);
            }
        }

        // Unaccelerated raw mouse input (pure linear sensitivity, zero
        // acceleration). The pending frame displacement is consumed once by
        // the first simulation tic of this batch; later catch-up tics see only
        // held state. Mouse turn enters the legal turn carry; overflow is
        // retained across tics rather than clamped and discarded.
        let mut mouse_turn_delta: f64 = 0.0;
        if capture_active {
            let (raw_dx, raw_dy) = if !mouse_batch_locked {
                mouse_batch_locked = true;
                let dx = pending_mouse_dx;
                let dy = pending_mouse_dy;
                pending_mouse_dx = 0.0;
                pending_mouse_dy = 0.0;
                (dx, dy)
            } else {
                (0.0, 0.0)
            };
            let sens = (menu.mouse_sensitivity as f64 + 5.0) * 1.6;
            if strafe {
                side_move_i32 +=
                    (raw_dx * (menu.mouse_sensitivity as f64 + 5.0) * 0.2).round() as i32;
            } else {
                mouse_turn_delta = -raw_dx * sens;
            }
            if cfg.novert == 0 {
                mouse_fwd_accum -= raw_dy * (menu.mouse_sensitivity as f64 + 5.0) * 0.1;
                let fwd_delta = mouse_fwd_accum.trunc();
                mouse_fwd_accum -= fwd_delta;
                forward_move_i32 += fwd_delta as i32;
            } else {
                mouse_fwd_accum = 0.0;
            }
        } else {
            turn_carry.clear();
            mouse_fwd_accum = 0.0;
        }
        if capture_active {
            turn_carry.add(mouse_turn_delta);
        }

        let forward_move = forward_move_i32.clamp(-MAXPLMOVE, MAXPLMOVE) as i8;
        let side_move = side_move_i32.clamp(-MAXPLMOVE, MAXPLMOVE) as i8;

        let mut buttons: u8 = 0;
        if key_down(cfg.key_use) {
            buttons |= BT_USE;
        }
        if key_down(cfg.key_fire) || mouse_btn_down(cfg.mouseb_fire) {
            buttons |= BT_ATTACK;
        }
        if compat.contains(CompatFlags::BOOM_ITEMS_WEAPONS) {
            // Boom `G_BuildTiccmd` (`G_GAME.C:338-408`): auto-switch on empty
            // weapon / toggle key, then weapon keys with fist/chainsaw and
            // shotgun/SSG preference resolution. cl9 `demo_compatibility` is
            // always false; SSG uses the extended 4-bit weapon field.
            use doom_sim::weapons::{
                boom_check_ammo, switch_weapon, weapon_preferred, WP_BFG, WP_CHAINGUN,
                WP_CHAINSAW, WP_FIST, WP_MISSILE, WP_NOCHANGE, WP_PISTOL, WP_PLASMA,
                WP_SHOTGUN, WP_SUPERSHOTGUN,
            };
            let shareware = boom_game_mode.is_shareware();
            let commercial = mode == GameMode::Commercial;
            let key_char = |ch: char| window.is_key_down(Key::Char(ch));
            let new_weapon = if (body.attackdown && !boom_check_ammo(&body)) || key_char('0') {
                switch_weapon(&body, commercial, shareware, false)
            } else {
                let mut nw = if key_char('1') {
                    WP_FIST
                } else if key_char('2') {
                    WP_PISTOL
                } else if key_char('3') {
                    WP_SHOTGUN
                } else if key_char('4') {
                    WP_CHAINGUN
                } else if key_char('5') {
                    WP_MISSILE
                } else if key_char('6') && !shareware {
                    WP_PLASMA
                } else if key_char('7') && !shareware {
                    WP_BFG
                } else if key_char('8') {
                    WP_CHAINSAW
                } else if key_char('9') && commercial {
                    WP_SUPERSHOTGUN
                } else {
                    WP_NOCHANGE
                };
                let ready = body.weapons.ready_weapon;
                if nw == WP_FIST
                    && body.weapons.owned[WP_CHAINSAW]
                    && ready != WP_CHAINSAW
                    && (ready == WP_FIST
                        || body.strength_tics == 0
                        || weapon_preferred(WP_CHAINSAW, WP_FIST))
                {
                    nw = WP_CHAINSAW;
                }
                if nw == WP_SHOTGUN
                    && commercial
                    && body.weapons.owned[WP_SUPERSHOTGUN]
                    && (!body.weapons.owned[WP_SHOTGUN]
                        || ready == WP_SHOTGUN
                        || (ready != WP_SUPERSHOTGUN
                            && weapon_preferred(WP_SUPERSHOTGUN, WP_SHOTGUN)))
                {
                    nw = WP_SUPERSHOTGUN;
                }
                nw
            };
            if new_weapon != WP_NOCHANGE {
                buttons |= BT_CHANGE | ((new_weapon as u8) << BT_WEAPONSHIFT);
            }
        } else {
            // Vanilla `G_BuildTiccmd` (`doom_og/g_game.c:342-348`): keys '1'..'8' (`0..NUMWEAPONS-1`).
            for i in 0u8..8 {
                let ch = (b'1' + i) as char;
                if window.is_key_down(Key::Char(ch)) {
                    buttons |= BT_CHANGE | (i << BT_WEAPONSHIFT);
                    break;
                }
            }
        }

        // Legal turn quantum for this tic: recorded shorttics steer on 256-unit
        // steps so `encode_short_tic` preserves our already-legal value; normal
        // play keeps full i16 precision. Residual/overflow stays in turn_carry.
        let turn_mode = if !demo_playback
            && !skip_recorded_menu_tic
            && recorder.is_some()
        {
            input::TurnQuantum::ShortTic
        } else {
            input::TurnQuantum::Unit
        };
        let angle_turn = if demo_playback {
            turn_carry.clear();
            keyboard_turn
        } else {
            turn_carry.take(turn_mode, keyboard_turn)
        };

        let mut cmd = if demo_playback {
            if let Some(demo) = playdemo.as_ref() {
                if let Some(demo_cmd) = demo.raw_tic(demo_tic_idx) {
                    demo_tic_idx += 1;
                    // Vanilla `G_Ticker` (`doom_og/g_game.c`): handle `BT_SPECIAL | BTS_PAUSE`.
                    if (demo_cmd.buttons & 0x80) != 0 && (demo_cmd.buttons & 0x03) == 1 {
                        paused = !paused;
                    }
                    demo_cmd
                } else {
                    // Vanilla `G_CheckDemoStatus` (`g_game.c:1660`): quit cleanly when `singledemo`.
                    if singledemo {
                        quit_app = true;
                        break;
                    }
                    demo_playback = false;
                    TicCmd::default()
                }
            } else {
                demo_playback = false;
                TicCmd::default()
            }
        } else {
            TicCmd {
                forward_move,
                side_move,
                angle_turn,
                buttons,
            }
        };
        // DSDA/Doom `G_Ticker` clears `BT_SPECIAL` buttons before intermission/finale ticks.
        if (cmd.buttons & 0x80) != 0 {
            cmd.buttons = 0;
        }

        // Record one command per interactive game tic across all game states
        // (Level/Intermission/Finale and paused/rebirth tics), except while the
        // menu is active (game paused, no demo tic written). `write_tic` writes
        // the 4-byte short-tic record and replaces `cmd` with Vanilla's
        // `G_ReadDemoTiccmd` quantization; the quantized command is what the
        // simulation below executes for this tic. `run_demo_check` and
        // `demo_playback` never reach this recording path.
        if !demo_playback && !skip_recorded_menu_tic {
            let recorded = match recorder.as_mut() {
                Some(rec) => rec.write_tic(&mut cmd),
                None => true,
            };
            if !recorded {
                // Vanilla buffer full: `write_tic` already appended the end
                // marker and left this tic's command unquantized; finalize the
                // file now. Boom grows its buffer and does not stop here.
                finalize_recording!();
            }
        }

        // Vanilla `P_Ticker` (`p_tick.c:139-145`): pause single-player simulation while menu
        // is active on every interactive screen (Level, Intermission, Finale/ending, cast),
        // EXCEPT during `demoplayback` (demo keeps running behind the menu).
        level.game_time = app_tic.wrapping_sub(1);
        if !menu_pauses_tick {
            match gamestate {
                GameState::Level => {
                    if !paused {
                        body.tick_movement_in_level(&cmd, &mut level, &mut rng);
                        if body.player_state == doom_sim::player::PlayerState::Dead
                            && automap.is_active()
                        {
                            // Vanilla `P_DamageMobj` (`p_inter.c:707-712`):
                            // don't die in automap; switch view prior to dying.
                            automap.stop();
                        }
                        sbar.tick(&body);
                        hud.tick(&mut body.message, menu.show_messages, &deh.state);
                        level_time += 1;
                        if !demo_playback
                            && body.player_state == doom_sim::player::PlayerState::Reborn
                        {
                            rng = DoomRng::new();
                            let net = NetGameConfig {
                                netgame: level.netgame,
                                deathmatch: level.deathmatch,
                                playeringame: level.playeringame,
                                consoleplayer: level.consoleplayer,
                            };
                            let boom_state =
                                boom_state_level_transition(&level, app_tic);
                            let (new_lumps, new_level, new_body) = load_level_and_player_net(
                                stack,
                                mode,
                                episode,
                                current_map,
                                &map_name,
                                current_skill,
                                nomonsters,
                                fast,
                                respawn,
                                true,
                                true,
                                compat,
                                demo_overrun,
                                force_blockmap_rebuild,
                                &deh.tables,
                                &mut rng,
                                net,
                                boom_state,
                            );
                            level = new_level;
                            if compat.contains(CompatFlags::BOOM_SPECIALS) {
                                doom_sim::boom::boom_spawn_level_limits(
                                    &mut level,
                                    start.boom_avg,
                                    start.boom_timer_secs,
                                    start.boom_frags,
                                );
                            }
                            body = new_body;
                            sbar.start(&body);
                            hud.start(map_mission, episode, current_map, &deh.state);
                            vp_renderer.reset_mapped(&mut level);
                            automap.stop();
                            sound.start_level_with_idmus(stack, mode, episode, current_map, level.boom.idmusnum);
                            rmap = render::viewport::RenderMap::build(
                                &new_lumps,
                                &level,
                                stack,
                                &mut atlas,
                                mode,
                                episode,
                                current_map,
                            );
                            level_time = 0;
                            wipe_gamestate = None;
                            turn_carry.clear();
                            mouse_fwd_accum = 0.0;
                            pending_mouse_dx = 0.0;
                            pending_mouse_dy = 0.0;
                            snap_requested = true;
                        }
                        if skipping {
                            level.sound_events.clear();
                        } else {
                            // All sim sound events are queued on `Level` in exact
                            // chronological order (player + world thinkers), so drain
                            // once here to preserve Vanilla `S_StartSound` ordering.
                            for ev in level.sound_events.drain(..) {
                                sound.handle_event(ev, body.x.0, body.y.0, body.angle, current_map);
                            }
                            sound.update(body.x.0, body.y.0, body.angle, current_map);
                        }
                        if level.exit_requested.is_some() {
                            gameaction = GameAction::Completed;
                        }
                    }
                    automap.tick(&body);
                }
                GameState::Intermission => {
                    if let Some(wi) = intermission.as_mut() {
                        let done = wi.tick(&cmd, &mut body.attackdown, &mut body.usedown);
                        if !skipping {
                            if let Some(sfx) = wi.take_sound() {
                                sound.play_global(sfx);
                            }
                        } else {
                            let _ = wi.take_sound();
                        }
                        if done {
                            match prepare_finale(
                                mode,
                                current_map,
                                last_exit,
                                Some(&level.umap_info),
                            ) {
                                FinaleDecision::StartFinale(text) => {
                                    let next_map = wi.next_map;
                                    intermission = None;
                                    let fin = Finale::start(current_map, next_map).with_text_len(
                                        finale_text_len_for(
                                            text,
                                            map_mission,
                                            current_map,
                                            &deh.state,
                                        ),
                                    );
                                    finale = Some(fin);
                                    if !skipping {
                                        sound.change_music(stack, sound::MusicId::ReadM, true);
                                    }
                                    gamestate = GameState::Finale;
                                }
                                FinaleDecision::NextMap => {
                                    gameaction = GameAction::WorldDone;
                                }
                            }
                        }
                    }
                }
                GameState::Finale => {
                    if let Some(fin) = finale.as_mut() {
                        let prev_stage = fin.stage;
                        let done = if compat.contains(CompatFlags::BOOM_BASE)
                            && mode == GameMode::Commercial
                        {
                            fin.tick_boom_commercial(
                                &cmd,
                                &mut body.attackdown,
                                &mut body.usedown,
                                &level.tables,
                            )
                        } else {
                            fin.tick(&cmd, &level.tables)
                        };
                        if done {
                            gameaction = GameAction::WorldDone;
                        } else {
                            if !skipping && prev_stage != fin.stage {
                                // Vanilla `F_Ticker` (`f_finale.c:245`) and
                                // `F_StartCast` (`f_finale.c:379`) force a melt
                                // when the finale advances to its next stage.
                                wipe_gamestate = None;
                            }
                            if !skipping
                                && prev_stage == 0
                                && fin.stage == 1
                                && mode == GameMode::Doom1
                                && episode == 3
                            {
                                // Vanilla `F_Ticker` (`f_finale.c:246-247`): E3 bunny scroll music
                                sound.start_music(stack, sound::MusicId::Bunny);
                            }
                            if !skipping && prev_stage != 2 && fin.stage == 2 {
                                // Vanilla `F_StartCast` (`f_finale.c:377-389`):
                                // the Doom II cast call changes to `mus_evil`.
                                sound.change_music(stack, sound::MusicId::Evil, true);
                            }
                        }
                        if !skipping {
                            if let Some(sfx) = fin.take_sound() {
                                sound.play_global(sfx);
                            }
                        } else {
                            let _ = fin.take_sound();
                        }
                        if !skipping
                            && fin.mode == GameMode::Doom1
                            && fin.episode == 3
                            && fin.stage == 1
                            && fin.count >= 1185
                            && (fin.count - 1180) % 5 == 0
                            && (fin.count - 1180) / 5 <= 6
                        {
                            // Vanilla `F_BunnyScroll` (`f_finale.c:690`): pistol shot on END1..END6
                            sound.play_global(doom_sim::sound::SfxId::Pistol);
                        }
                    }
                }
                GameState::DemoScreen => {}
            }
        }

        if !skipping {
            if snap_requested {
                render_interp.snap_all(&body, &level);
                snap_requested = false;
            } else {
                render_interp.after_tic(&body, &level);
            }
        }

        if skipping {
            wipe_gamestate = Some(gamestate);
            if demo_tic_idx >= skiptic {
                println!(
                    "Skipping complete: starting playback at gametic {} ({})",
                    demo_tic_idx, map_name
                );
                match gamestate {
                    GameState::Level => sound.start_level_with_idmus(
                        stack,
                        mode,
                        episode,
                        current_map,
                        level.boom.idmusnum,
                    ),
                    GameState::Intermission => {
                        sound.change_music(stack, sound::intermission_music(mode), true)
                    }
                    GameState::Finale => {
                        let mus = if mode == GameMode::Commercial {
                            if finale.as_ref().is_some_and(|f| f.stage == 2) {
                                sound::MusicId::Evil
                            } else {
                                sound::MusicId::ReadM
                            }
                        } else if episode == 3 && finale.as_ref().is_some_and(|f| f.stage >= 1) {
                            sound::MusicId::Bunny
                        } else {
                            sound::MusicId::Victor
                        };
                        sound.change_music(stack, mus, true);
                    }
                    GameState::DemoScreen => {}
                }
                skip_completed = true;
                tics_done += 1;
                break;
            }
            tics_done += 1;
            continue;
        }

        // Consume exactly one accumulator tic for this executed simulation
        // tick. Wall-clock debt for any remaining tics stays in the clock.
        if !sim_clock.consume_tic() {
            break;
        }
        tics_done += 1;
        } // end per-tic loop
        if let Some(p) = profile.as_mut() {
            p.record_phase(profile::Phase::SimTicks, sim_start);
        }

        if skip_completed {
            // Real-time playback starts cleanly without catch-up debt.
            sim_clock.clear();
            clock_running = false;
            last_sim_ns = now_ns;
            snap_requested = true;
            continue 'app;
        }
        if skipping_fast && demo_playback && demo_tic_idx < skiptic {
            continue 'app;
        }
        if quit_app {
            break 'app;
        }
        // More wall-clock tics due: skip render/pacing, poll events, and run
        // the next catch-up batch immediately. Simulation is never slowed.
        if sim_running && sim_clock.tics_due() > 0 {
            continue 'app;
        }
        // Uncapped Off: no render-only frames while a simulation is running;
        // present once per tic boundary at the latest state (frac = 1.0).
        if !cfg.uncapped_fps && sim_running && tics_done == 0 {
            continue 'app;
        }

        // Presentation interpolation factor from the same post-wait clock
        // sample/accumulator state used to execute tics. Uncapped Off always
        // samples the latest tic (`frac = 1.0`).
        let interp_start = profile.as_ref().map(|p| p.phase_start());
        let render_frac = if cfg.uncapped_fps {
            sim_clock.frac()
        } else {
            1.0
        };

        sound.set_sfx_volume(menu.sfx_volume);
        sound.set_music_volume(menu.music_volume);
        if let Some(sfx) = menu.take_sound() {
            sound.play_global(sfx);
        }

        // Keep the gamma-baked tables in sync with the menu setting before
        // drawing; `sync_gamma` only rebuilds when the level actually changes.
        pal.set_gamma(menu.usegamma);
        tables.sync_gamma_with_extra_colormaps(
            &pal,
            atlas.colormap_lump(),
            atlas.boom_extra_colormaps(),
            menu.usegamma,
        );

        let need_wipe = wipe_gamestate != Some(gamestate);
        if need_wipe {
            snap_requested = true;
            // Screen changes/level loads flush DRS history and skip the next
            // eligible rendered frame (matching Nugget's reset hooks).
            drs.reset(drs_target_refresh);
        }
        if snap_requested {
            render_interp.snap_all(&body, &level);
            snap_requested = false;
        }
        // Live single-player mouse look: present the latest executed sim yaw
        // plus input not yet consumed by a simulation tic. This keeps turns
        // frame-rate smooth with zero tic interpolation lag and prevents mouse
        // input overflow from visibly spinning the view while sim catches up.
        // Recording (shorttics-exact aim), demo playback, death and pauses keep
        // standard shortest-arc tic interpolation.
        let immediate_yaw_units = if capture_active
            && !demo_playback
            && recorder.is_none()
            && gamestate == GameState::Level
            && body.player_state == doom_sim::player::PlayerState::Live
            && body.reactiontime == 0
            && !paused
            && !menu_pauses_tick
        {
            let sens = (menu.mouse_sensitivity as f64 + 5.0) * 1.6;
            let pending_mouse_turn = if strafe_held {
                0.0
            } else {
                -pending_mouse_dx * sens
            };
            Some(turn_carry.pending() + pending_mouse_turn)
        } else {
            None
        };
        let frame_state = render_interp.sample_with_yaw(render_frac, immediate_yaw_units);
        if let Some(p) = profile.as_mut() {
            p.record_phase(profile::Phase::InterpSnapshot, interp_start);
        }
        // Full-target snapshots: 4:3 screens already include their black bars,
        // and gameplay includes the full-width 3D view + statusbar composition.
        let start_pixels = if need_wipe {
            Some(fb.pixels.clone())
        } else {
            None
        };

        let screen = ScreenClass::classify(gamestate, automap.is_active());
        let screenblocks = menu.screen_size + 3;
        let menu_active = menu.is_active();
        if let Some(p) = profile.as_mut() {
            p.add_tag(match screen {
                ScreenClass::Automap => profile::TAG_AUTOMAP,
                ScreenClass::Gameplay3d => profile::TAG_GAMEPLAY,
                ScreenClass::Intermission => profile::TAG_INTERMISSION,
                ScreenClass::Finale => profile::TAG_FINALE,
                ScreenClass::DemoScreen => profile::TAG_TITLE,
            });
            if menu_active {
                p.add_tag(profile::TAG_MENU);
            }
        }
        // Compute the active palette choice and repeated-frame cache key before
        // drawing so an unchanged frame can skip both scene and overlay redraw
        // while still presenting at the normal cadence.
        let mut repeat_key = None;
        let mut reused_frame = false;
        let pal_idx = if start_pixels.is_none() {
            let pal_idx = profile
                .as_ref()
                .and_then(|p| p.forced_flash_palette())
                .unwrap_or_else(|| {
                    if gamestate == GameState::Level {
                        body.active_palette()
                    } else {
                        0
                    }
                });
            if let Some(p) = profile.as_mut() {
                if pal_idx != 0 {
                    p.add_tag(profile::TAG_FLASH);
                }
            }
            if repeat_frame_cache_eligible(screen, menu_pauses_tick, need_wipe) {
                let key = RepeatedFrameKey {
                    width: fb.width,
                    height: fb.height,
                    resolution_scale: effective_scale_percent,
                    widescreen: fb.widescreen,
                    gamma: menu.usegamma,
                    lighting_mode: cfg.lighting_mode,
                    brightmaps: cfg.brightmaps,
                    stretch_sky: cfg.stretch_sky,
                    aniso_flats: cfg.aniso_flats,
                    sky_projection: cfg.sky_projection,
                    screen,
                    screenblocks,
                    paused,
                    tic_serial: sim_tic_serial,
                    flash_palette: pal_idx,
                    show_fps: cfg.show_fps,
                    fps_display: if cfg.show_fps { fps_window.fps() } else { None },
                    menu_active,
                    menu_revision: menu.draw_revision(),
                    focused: window.has_focus(),
                    recording: recording_session || recorder.is_some(),
                    had_key_event,
                };
                if let Some(cache) = repeated_frame_cache.as_ref() {
                    reused_frame = cache.lookup(&key);
                }
                repeat_key = Some(key);
            } else {
                repeated_frame_cache = None;
            }
            pal_idx
        } else {
            // Wipes always draw in the base palette and force a fresh render
            // afterwards so stale cached pixels can never leak into or out of
            // the transition.
            repeated_frame_cache = None;
            0
        };
        let flash_start = profile.as_ref().map(|p| p.phase_start());
        tables.select_palette(&pal, pal_idx);
        if let Some(p) = profile.as_mut() {
            p.record_phase(profile::Phase::Flash, flash_start);
        }
        // Dynamic-resolution timing covers only this frame's CPU rendering
        // (scene + 2D overlays), sampled before presentation. Reused/wiped
        // frames are excluded by the eligibility check below.
        let drs_render_start = if !reused_frame && start_pixels.is_none() {
            Some(Instant::now())
        } else {
            None
        };
        if !reused_frame {
            // Persistent 2D regions belong to one framebuffer allocation and
            // layout. Any resize/reallocation/widescreen/screenblocks change
            // forces a full border/statusbar redraw first.
            let fb_identity = fb.pixels.as_ptr() as usize;
            let layout_key = (fb.width, fb.height, fb.widescreen, screenblocks);
            if fb_identity != region_fb_identity
                || region_layout_key != Some(layout_key)
            {
                border_region_valid = false;
                statusbar_region_valid = false;
                region_fb_identity = fb_identity;
                region_layout_key = Some(layout_key);
            }
            // Only the gameplay branch establishes/preserves these regions.
            // Wipe target frames are redrawn from scratch and then overwritten
            // by the melt, so never carry resident flags through them.
            if start_pixels.is_some() || screen != ScreenClass::Gameplay3d {
                border_region_valid = false;
                statusbar_region_valid = false;
            }
            match screen {
                ScreenClass::Automap => {
                    // Vanilla `D_Display`: automap replaces the 3D viewport with a
                    // full-width map above the status bar, the status bar is
                    // forced on (`ST_Drawer` with `automapactive`), and the pause
                    // pic stays centered on the 4:3 overlay canvas.
                    let phase_start = profile.as_ref().map(|p| p.phase_start());
                    automap.draw_interpolated(
                        &mut fb,
                        &tables.pal_u32,
                        &level,
                        &body,
                        vp_renderer.mapped_lines(),
                        Some(frame_state),
                    );
                    if let Some(p) = profile.as_mut() {
                        p.record_phase(profile::Phase::Automap, phase_start);
                    }
                    if screen.shows_statusbar(screenblocks) {
                        let phase_start = profile.as_ref().map(|p| p.phase_start());
                        sbar.draw(&mut fb, &tables.pal_u32, &body);
                        if let Some(p) = profile.as_mut() {
                            p.record_phase(profile::Phase::Statusbar, phase_start);
                        }
                    }
                    let phase_start = profile.as_ref().map(|p| p.phase_start());
                    hud.draw(&mut fb, &tables.pal_u32, true);
                    if let Some(p) = profile.as_mut() {
                        p.record_phase(profile::Phase::Hud, phase_start);
                    }
                    if paused {
                        if let Some(patch) = pause_patch.as_deref() {
                            let phase_start = profile.as_ref().map(|p| p.phase_start());
                            fb.draw_patch(&tables.pal_u32, 126, 4, patch);
                            if let Some(p) = profile.as_mut() {
                                p.record_phase(profile::Phase::PauseOverlay, phase_start);
                            }
                        }
                    }
                }
                ScreenClass::Gameplay3d => {
                    // Clear pillarbox/letterbox bars outside the centered 4:3
                    // content. On Hor+ widescreen the 3D stage/statusbar wings
                    // cover the side columns; otherwise all four content bars
                    // stay black/base-palette.
                    let layout = fb.layout();
                    if !layout.content_is_full_target() {
                        let phase_start = profile.as_ref().map(|p| p.phase_start());
                        let clear_color = tables.base_pal_color(0);
                        clear_outside_content_bars(&mut fb, layout, clear_color);
                        if let Some(p) = profile.as_mut() {
                            p.record_phase(profile::Phase::ScreenClear, phase_start);
                        }
                    }
                    if screenblocks < 10 {
                        let phase_start = profile.as_ref().map(|p| p.phase_start());
                        view_border.draw_for_viewport_region(
                            &mut fb,
                            &tables.pal_u32,
                            screenblocks,
                            border_region_valid,
                        );
                        border_region_valid = true;
                        if let Some(p) = profile.as_mut() {
                            p.record_phase(profile::Phase::ViewBorder, phase_start);
                        }
                    } else {
                        border_region_valid = false;
                    }
                    let mut vp_stats = profile
                        .as_ref()
                        .map(|_| render::viewport::ViewportStats::default());
                    render::viewport::render_viewport(
                        &mut fb,
                        &mut vp_renderer,
                        &tables,
                        &body,
                        &level,
                        frame_state,
                        &rmap,
                        &atlas,
                        screenblocks,
                        0, // Graphic Detail Low/High removed: always high detail.
                        cfg.aniso_flats,
                        cfg.sky_projection,
                        if cfg.brightmaps {
                            Some(&brightmap_set)
                        } else {
                            None
                        },
                        cfg.stretch_sky,
                        vp_stats.as_mut(),
                    );
                    if let (Some(p), Some(s)) = (profile.as_mut(), vp_stats.as_ref()) {
                        p.record_viewport_stats(s);
                    }
                    if screen.shows_statusbar(screenblocks) {
                        let phase_start = profile.as_ref().map(|p| p.phase_start());
                        let band_rewritten = sbar.draw_region(
                            &mut fb,
                            &tables.pal_u32,
                            &body,
                            statusbar_region_valid,
                        );
                        if let Some(p) = profile.as_mut() {
                            p.record_phase(profile::Phase::Statusbar, phase_start);
                        }
                        // At the maximum display with the statusbar still visible
                        // (`screenblocks == 10`), the screenblocks bottom border
                        // forms the upper part of the statusbar side wings; the
                        // centered STBAR content drawn above stays untouched.
                        // If the cached band was left intact, its prior wing
                        // overlay is still present and must not be redrawn.
                        let phase_start = profile.as_ref().map(|p| p.phase_start());
                        if band_rewritten {
                            view_border.draw_statusbar_wing_border(
                                &mut fb,
                                &tables.pal_u32,
                                screenblocks,
                            );
                        }
                        statusbar_region_valid = true;
                        if let Some(p) = profile.as_mut() {
                            p.record_phase(profile::Phase::StatusbarWings, phase_start);
                        }
                    } else {
                        statusbar_region_valid = false;
                    }
                    let phase_start = profile.as_ref().map(|p| p.phase_start());
                    hud.draw(&mut fb, &tables.pal_u32, false);
                    if hud.has_visible_message() {
                        // The gameplay message starts at the target's top-left
                        // and can overlap the reduced-size view border strips.
                        border_region_valid = false;
                    }
                    if let Some(p) = profile.as_mut() {
                        p.record_phase(profile::Phase::Hud, phase_start);
                    }
                    if paused {
                        if let Some(patch) = pause_patch.as_deref() {
                            let phase_start = profile.as_ref().map(|p| p.phase_start());
                            let view = render::viewport::virtual_view_rect(screenblocks);
                            let px = view.x as i32 + (view.width as i32 - 68) / 2;
                            let py = view.y as i32 + 4;
                            fb.draw_patch(&tables.pal_u32, px, py, patch);
                            if let Some(p) = profile.as_mut() {
                                p.record_phase(profile::Phase::PauseOverlay, phase_start);
                            }
                        }
                    }
                }
                ScreenClass::Intermission => {
                    let phase_start = profile.as_ref().map(|p| p.phase_start());
                    if let Some(wi) = intermission.as_ref() {
                        wi_render.draw(&mut fb, &tables.pal_u32, wi);
                    } else {
                        // 4:3 screen with no data: still clear the full target so
                        // widescreen/letterbox bars stay black.
                        fb.clear(&tables.pal_u32, 0);
                    }
                    if let Some(p) = profile.as_mut() {
                        p.record_phase(profile::Phase::Intermission, phase_start);
                    }
                }
                ScreenClass::Finale => {
                    let phase_start = profile.as_ref().map(|p| p.phase_start());
                    if let Some(fin) = finale.as_ref() {
                        fin_render.draw(
                            &mut fb,
                            &tables.pal_u32,
                            fin,
                            &atlas,
                            &level.tables,
                            map_mission,
                        );
                    } else {
                        fb.clear(&tables.pal_u32, 0);
                    }
                    if let Some(p) = profile.as_mut() {
                        p.record_phase(profile::Phase::Finale, phase_start);
                    }
                }
                ScreenClass::DemoScreen => {
                    let phase_start = profile.as_ref().map(|p| p.phase_start());
                    menu.draw_title(&mut fb, &tables.pal_u32);
                    if let Some(p) = profile.as_mut() {
                        p.record_phase(profile::Phase::Title, phase_start);
                    }
                }
            }
        }

        if let Some(start) = start_pixels {
            border_region_valid = false;
            statusbar_region_valid = false;
            // The next frame (including black bars for 4:3 screens) is the end
            // image; the melt spans the entire presentation target.
            let end = fb.pixels.clone();
            wipe_gamestate = Some(gamestate);
            if profile.is_some() {
                // Discard 2D counters accumulated while drawing the target
                // frame; wipe frames report their own compositing work.
                let _ = fb.take_2d_profile();
            }
            let target_before_wipe = present_target;
            if !run_screen_wipe(
                &mut window,
                &tables.pal_u32,
                effective_scale_percent,
                effective_render_height,
                cfg.widescreen,
                &mut present_target,
                &mut render_size,
                &mut fb,
                &mut wipe,
                &start,
                &end,
                time_origin,
                cfg.uncapped_fps,
                cfg.fps_limit,
                false,
                Some(&menu),
                cfg.show_fps,
                &hud,
                &mut fps_window,
                profile.as_mut(),
            ) {
                break 'app;
            }
            // run_screen_wipe aborts the melt when a live target change forces
            // a reallocation. That target sync happened before the outer loop
            // could observe it, so restore the base render size and reset DRS
            // here instead of leaving an adaptive height/base stale.
            if present_target != target_before_wipe && forced_target.is_none() {
                effective_scale_percent = base_scale_percent;
                effective_render_height = None;
                repeated_frame_cache = None;
                refresh_display_info(&window, &mut display_area, &mut display_aspect);
                menu.set_display_info(display_area, display_aspect);
                refresh_display_timing(&mut window, &mut cfg, &mut menu, &mut drs_target_refresh);
                drs.restore_base();
                drs.reset(drs_target_refresh);
                apply_presentation_target(
                    present_target,
                    base_scale_percent,
                    cfg.widescreen,
                    &mut present_target,
                    &mut render_size,
                    &mut fb,
                    &mut wipe,
                );
                base_render_height =
                    presentation_framebuffer_size(present_target, base_scale_percent).1;
                menu.set_base_render_height(base_render_height);
            }
            // The blocking melt freezes simulation by pausing the outer
            // clock. Rebase on exit so no catch-up burst is owed and no
            // pointer motion from the transition leaks into the new screen.
            let _ = window.take_mouse_delta();
            pending_mouse_dx = 0.0;
            pending_mouse_dy = 0.0;
            sim_clock.clear();
            clock_running = false;
            last_sim_ns = timing::now_ns(time_origin);
            last_ui_ns = last_sim_ns;
            ui_clock.clear();
            turn_carry.clear();
            snap_requested = true;
        } else if reused_frame {
            // Repeated frame with identical cache key: `fb` already holds the
            // complete composed frame (scene, overlay, FPS overlay, palette).
            // Present it again through the normal path so pacer timing and FPS
            // counting stay unchanged.
            present_and_record(
                &mut window,
                &fb.pixels,
                fb.width,
                fb.height,
                time_origin,
                &mut fps_window,
                profile.as_mut(),
                false,
            );
            if let Some(p) = profile.as_mut() {
                let fb2d = fb.take_2d_profile();
                p.record_fb2d(fb2d);
                p.record_focus(window.has_focus());
                if p.commit_frame() {
                    break 'app;
                }
            }
        } else {
            // Menus/pause/modal text are 4:3 content-anchored overlays for
            // every screen class; they never clear the background behind them.
            let menu_start = profile.as_ref().map(|p| p.phase_start());
            menu.draw(&mut fb, &tables.pal_u32);
            if menu_active {
                // Menus/modal messages can overlap both the border and the
                // statusbar band (e.g. full-screen HELP pages).
                border_region_valid = false;
                statusbar_region_valid = false;
            }
            if let Some(p) = profile.as_mut() {
                p.record_phase(profile::Phase::MenuOverlay, menu_start);
            }
            if cfg.show_fps {
                let fps_start = profile.as_ref().map(|p| p.phase_start());
                hud.draw_fps_overlay(&mut fb, &tables.pal_u32, fps_window.fps());
                border_region_valid = false;
                if let Some(p) = profile.as_mut() {
                    p.record_phase(profile::Phase::FpsOverlay, fps_start);
                }
            }
            // Automap flashes its full map/statusbar band while tall-target
            // letterbox rows outside the centered 4:3 content stay at the
            // base palette, matching the pre-flash letterbox fill.
            if screen == ScreenClass::Automap && tables.active_palette_index() != 0 {
                let layout = fb.layout();
                let bar = tables.base_pal_color(0);
                clear_outside_content_bars(&mut fb, layout, bar);
            }
            let drs_render_ns = drs_render_start
                .map(|start| start.elapsed().as_nanos().min(u64::MAX as u128) as u64)
                .unwrap_or(0);
            present_and_record(
                &mut window,
                &fb.pixels,
                fb.width,
                fb.height,
                time_origin,
                &mut fps_window,
                profile.as_mut(),
                false,
            );
            // Dynamic resolution observes only eligible gameplay 3D frames:
            // no menu overlay, pause, wipe, static/reused frame, or unfocused
            // presentation. The controller itself handles disabled/minimum
            // height, skip-frame, cooldown and hysteresis.
            let drs_adjustment = if screen == ScreenClass::Gameplay3d
                && !menu_active
                && !paused
                && window.has_focus()
                && cfg.dynamic_resolution
                && base_render_height > render::dynamic_res::DRS_MIN_HEIGHT
            {
                drs.observe(
                    drs_render_ns,
                    fb.height,
                    base_render_height,
                    drs_target_refresh,
                    true,
                )
            } else {
                None
            };
            if let Some(adjustment) = drs_adjustment {
                if adjustment.new_height >= base_render_height {
                    effective_render_height = None;
                    effective_scale_percent = base_scale_percent;
                    if forced_target.is_some() {
                        let client = present_target;
                        apply_presentation_target(
                            client,
                            base_scale_percent,
                            cfg.widescreen,
                            &mut present_target,
                            &mut render_size,
                            &mut fb,
                            &mut wipe,
                        );
                    } else {
                        sync_presentation_target(
                            &window,
                            base_scale_percent,
                            None,
                            cfg.widescreen,
                            &mut present_target,
                            &mut render_size,
                            &mut fb,
                            &mut wipe,
                        );
                    }
                } else {
                    effective_render_height = Some(adjustment.new_height);
                    let target_h = present_target.1.max(1);
                    effective_scale_percent = (((adjustment.new_height * 100
                        + target_h / 2)
                        / target_h) as i32)
                        .clamp(1, base_scale_percent);
                    if forced_target.is_some() {
                        let client = present_target;
                        apply_presentation_target_height(
                            client,
                            adjustment.new_height,
                            cfg.widescreen,
                            &mut present_target,
                            &mut render_size,
                            &mut fb,
                            &mut wipe,
                        );
                    } else {
                        sync_presentation_target(
                            &window,
                            effective_scale_percent,
                            Some(adjustment.new_height),
                            cfg.widescreen,
                            &mut present_target,
                            &mut render_size,
                            &mut fb,
                            &mut wipe,
                        );
                    }
                }
                repeated_frame_cache = None;
            } else if let Some(key) = repeat_key {
                repeated_frame_cache = Some(RepeatedFrameCache { key });
            }
            if let Some(p) = profile.as_mut() {
                let fb2d = fb.take_2d_profile();
                p.record_fb2d(fb2d);
                p.record_focus(window.has_focus());
                if p.commit_frame() {
                    break 'app;
                }
            }
        }

    }

    // Clean quit/window close finalizes any still-active recording (usability
    // deviation from Vanilla `I_Quit`, which does not flush demo recordings).
    finalize_recording!();

    // Sync in-game menu settings back to `DoomConfig` and persist (`M_SaveDefaults`).
    menu.write_to_config(cfg);
    let _ = cfg.save(config_path);
}

fn main() {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let mut playdemo_arg: Option<String> = None;
    let mut skiptic: usize = 0;
    let mut tel_check = false;
    let mut tel_demo: Option<String> = None;
    let mut tel_csv: Option<String> = None;
    let mut trace_rng: Option<(usize, usize)> = None;
    let mut trace_sim: Option<(usize, usize)> = None;
    let mut ep_arg: Option<u8> = None;
    let mut warp_args: Option<Vec<u8>> = None;
    let mut skill_arg: Option<u8> = None;
    let mut nomonsters = false;
    let mut fast = false;
    let mut respawn = false;
    let mut deathmatch: u8 = 0;
    let mut level_timer_mins: Option<i32> = None;
    let mut boom_avg = false;
    let mut boom_timer_secs: Option<i32> = None;
    let mut boom_frags: Option<i32> = None;
    let mut loadgame_slot: Option<u8> = None;
    let mut record_arg: Option<String> = None;
    let mut maxdemo_bytes: Option<usize> = None;
    let mut compat_level: Option<CompatLevel> = None;
    let mut dsda = false;
    let mut force_blockmap_rebuild = false;
    let mut config_path = config::DoomConfig::default_path();
    let mut pwad_files: Vec<String> = Vec::new();
    let mut deh_files: Vec<String> = Vec::new();
    let mut brightmap_files: Vec<Vec<u8>> = Vec::new();
    let mut nodeh = false;
    let mut nocheats = false;
    let mut args: Vec<String> = Vec::new();

    let mut i = 0;
    while i < raw_args.len() {
        match raw_args[i].as_str() {
            "-cl" => {
                if i + 1 < raw_args.len() {
                    let s = raw_args[i + 1].as_str();
                    match s.parse::<u32>().ok().and_then(CompatLevel::from_cl) {
                        Some(level) => {
                            compat_level = Some(level);
                            i += 1;
                        }
                        None => {
                            eprintln!(
                                "-cl requires one of 2, 3, 4, 9, 11, 21, 66 (got '{}')",
                                s
                            );
                            usage();
                        }
                    }
                } else {
                    eprintln!("-cl requires a complevel value");
                    usage();
                }
            }
            "-dsda" => dsda = true,
            "-blockmap" => force_blockmap_rebuild = true,
            "-deh" => {
                if i + 1 < raw_args.len()
                    && !raw_args[i + 1].is_empty()
                    && !raw_args[i + 1].starts_with('-')
                {
                    i += 1;
                    deh_files.push(raw_args[i].clone());
                } else {
                    eprintln!("-deh requires a .deh/.bex path");
                    usage();
                }
            }
            "-brightmap" => {
                if i + 1 < raw_args.len() && !raw_args[i + 1].is_empty() {
                    i += 1;
                    let path = &raw_args[i];
                    let data = fs::read(path).unwrap_or_else(|e| {
                        eprintln!("Failed to read brightmap '{}': {}", path, e);
                        process::exit(1);
                    });
                    brightmap_files.push(data);
                } else {
                    eprintln!("-brightmap requires a file path");
                    usage();
                }
            }
            "-nodeh" => nodeh = true,
            "-nocheats" => nocheats = true,
            "-ep" | "-episode" => {
                let flag = if raw_args[i] == "-episode" { "-episode" } else { "-ep" };
                if i + 1 < raw_args.len() {
                    if let Some(ep) = parse_two_digit_pos(&raw_args[i + 1]) {
                        ep_arg = Some(ep);
                        i += 1;
                    } else {
                        eprintln!("{} requires a 1-2 digit positive integer (got '{}')", flag, raw_args[i + 1]);
                        usage();
                    }
                } else {
                    eprintln!("{} requires an episode number", flag);
                    usage();
                }
            }
            "-warp" => {
                if i + 1 < raw_args.len() {
                    if let Some(first) = parse_two_digit_pos(&raw_args[i + 1]) {
                        let mut vals = vec![first];
                        i += 1;
                        if i + 1 < raw_args.len() {
                            if let Some(second) = parse_two_digit_pos(&raw_args[i + 1]) {
                                vals.push(second);
                                i += 1;
                            }
                        }
                        warp_args = Some(vals);
                    } else {
                        eprintln!("-warp requires a 1-2 digit positive integer (got '{}')", raw_args[i + 1]);
                        usage();
                    }
                } else {
                    eprintln!("-warp requires a map number");
                    usage();
                }
            }
            "-skill" => {
                if i + 1 < raw_args.len() {
                    let s = raw_args[i + 1].as_str();
                    if s.len() == 1 && matches!(s.as_bytes()[0], b'1'..=b'5') {
                        skill_arg = Some(s.as_bytes()[0] - b'1');
                        i += 1;
                    } else {
                        eprintln!("-skill requires an integer from 1 to 5 (got '{}')", s);
                        usage();
                    }
                } else {
                    eprintln!("-skill requires a skill level (1-5)");
                    usage();
                }
            }
            "-playdemo" => {
                if i + 1 < raw_args.len() {
                    playdemo_arg = Some(raw_args[i + 1].clone());
                    i += 1;
                } else {
                    eprintln!("-playdemo requires a demo path or lump name");
                    usage();
                }
            }
            "-record" => {
                if i + 1 < raw_args.len() {
                    let name = &raw_args[i + 1];
                    if name.is_empty() {
                        eprintln!("-record requires a non-empty demo name");
                        usage();
                    }
                    record_arg = Some(name.clone());
                    i += 1;
                } else {
                    eprintln!("-record requires a demo name");
                    usage();
                }
            }
            "-maxdemo" => {
                if i + 1 < raw_args.len() {
                    let s = raw_args[i + 1].as_str();
                    match parse_maxdemo_bytes(s) {
                        Some(bytes) => {
                            maxdemo_bytes = Some(bytes);
                            i += 1;
                        }
                        None => {
                            eprintln!(
                                "-maxdemo requires a positive integer size in KB (got '{}')",
                                s
                            );
                            usage();
                        }
                    }
                } else {
                    eprintln!("-maxdemo requires a size in KB");
                    usage();
                }
            }
            "-skiptic" => {
                if i + 1 < raw_args.len() {
                    if let Ok(t) = raw_args[i + 1].parse::<usize>() {
                        skiptic = t;
                    }
                    i += 1;
                }
            }
            "-tel_check" => tel_check = true,
            "-tel_demo" => {
                if i + 1 < raw_args.len() {
                    tel_demo = Some(raw_args[i + 1].clone());
                    i += 1;
                } else {
                    eprintln!("-tel_demo requires a directory or .lmp path");
                    usage();
                }
            }
            "-tel_csv" => {
                if i + 1 < raw_args.len() {
                    tel_csv = Some(raw_args[i + 1].clone());
                    i += 1;
                } else {
                    eprintln!("-tel_csv requires a directory or .csv path");
                    usage();
                }
            }
            "-trace-rng" => {
                if i + 1 < raw_args.len() {
                    let s = &raw_args[i + 1];
                    if let Some((a, b)) = s.split_once(':') {
                        if let (Ok(start), Ok(end)) = (a.parse::<usize>(), b.parse::<usize>()) {
                            trace_rng = Some((start, end));
                        }
                    } else if let Ok(t) = s.parse::<usize>() {
                        trace_rng = Some((t, t));
                    }
                    i += 1;
                }
            }
            "-trace-sim" => {
                if i + 1 < raw_args.len() {
                    let s = &raw_args[i + 1];
                    if let Some((a, b)) = s.split_once(':') {
                        if let (Ok(start), Ok(end)) = (a.parse::<usize>(), b.parse::<usize>()) {
                            trace_sim = Some((start, end));
                        }
                    } else if let Ok(t) = s.parse::<usize>() {
                        trace_sim = Some((t, t));
                    }
                    i += 1;
                }
            }
            "-nomonsters" => nomonsters = true,
            "-fast" => fast = true,
            "-respawn" => respawn = true,
            "-deathmatch" => deathmatch = 1,
            "-altdeath" => deathmatch = 2,
            "-avg" => {
                level_timer_mins = Some(20);
                boom_avg = true;
            }
            "-loadgame" => {
                if i + 1 < raw_args.len() {
                    let s = raw_args[i + 1].as_str();
                    if s.len() == 1 && matches!(s.as_bytes()[0], b'0'..=b'5') {
                        loadgame_slot = Some(s.as_bytes()[0] - b'0');
                        i += 1;
                    } else {
                        eprintln!(
                            "-loadgame requires a single slot digit from 0 to 5 (got '{}')",
                            s
                        );
                        usage();
                    }
                } else {
                    eprintln!("-loadgame requires a slot from 0 to 5");
                    usage();
                }
            }
            "-timer" => {
                if i + 1 < raw_args.len() {
                    boom_timer_secs = Some(parse_atoi_c(&raw_args[i + 1]));
                    if let Ok(m) = raw_args[i + 1].parse::<i32>() {
                        if m > 0 {
                            level_timer_mins = Some(m);
                        }
                    }
                    i += 1;
                } else {
                    boom_timer_secs = Some(0);
                }
            }
            "-frags" => {
                if i + 1 < raw_args.len() {
                    boom_frags = Some(parse_atoi_c(&raw_args[i + 1]));
                    i += 1;
                } else {
                    boom_frags = Some(0);
                }
            }
            "-config" => {
                if i + 1 < raw_args.len() {
                    config_path = std::path::PathBuf::from(&raw_args[i + 1]);
                    i += 1;
                }
            }
            // Vanilla `D_DoomMain` (`doom_og/d_main.c:938-946`): consume all following
            // arguments until end of argv or another `-`-prefixed parameter.
            "-file" => {
                while i + 1 < raw_args.len() && !raw_args[i + 1].starts_with('-') {
                    i += 1;
                    if deh_io::is_deh_or_bex_path(&raw_args[i]) {
                        eprintln!(
                            "-file does not accept DeH/BEX patches ('{}'); use -deh <path> instead",
                            raw_args[i]
                        );
                        usage();
                    }
                    pwad_files.push(raw_args[i].clone());
                }
            }
            _ => args.push(raw_args[i].clone()),
        }
        i += 1;
    }

    let Some(compat_level) = compat_level else {
        eprintln!("-cl <complevel> is required (e.g. -cl 3)");
        usage();
    };
    let compat_flags = compat_level.flags_with_dsda(dsda);

    if record_arg.is_some() {
        if playdemo_arg.is_some() {
            eprintln!("-record cannot be combined with -playdemo");
            usage();
        }
        if tel_check {
            eprintln!("-record cannot be combined with -tel_check");
            usage();
        }
        if loadgame_slot.is_some() {
            eprintln!("-record cannot be combined with -loadgame");
            usage();
        }
        if deathmatch != 0 {
            eprintln!("-record is single-player only and cannot be combined with -deathmatch or -altdeath");
            usage();
        }
    }

    if !tel_check && (trace_rng.is_some() || trace_sim.is_some()) {
        eprintln!("Note: -trace-rng and -trace-sim are only active in -tel_check mode; ignoring.");
        trace_rng = None;
        trace_sim = None;
    }

    let mut cfg = config::DoomConfig::load(&config_path);
    let profile_config = profile::ProfileConfig::from_env();
    render::simd::set_simd_override(profile_config.simd_override);

    if let Some(demo_name) = playdemo_arg {
        if args.len() != 1 {
            usage();
        }
        let stack = load_wad_stack(&args[0], &pwad_files);
        let mut deh = load_deh_or_exit(&stack, &deh_files, nodeh, nocheats, compat_level);
        let demo_bytes = load_playdemo_bytes(&stack, &demo_name);
        let demo = PlaybackDemo::parse(&demo_bytes, compat_flags).unwrap_or_else(|message| {
            eprintln!("Failed to parse demo '{}': {}", demo_name, message);
            process::exit(1);
        });
        run_interactive_map(
            &stack,
            &args[0],
            &mut deh,
            StartParams {
                deh_parm: !deh_files.is_empty(),
                ..StartParams::default()
            },
            nomonsters,
            fast,
            respawn,
            Some(demo),
            None,
            skiptic,
            &mut cfg,
            &config_path,
            compat_flags,
            force_blockmap_rebuild,
            profile_config,
            &brightmap_files,
        );
        return;
    }

    if !tel_check {
        if args.len() != 1 {
            usage();
        }
        let stack = load_wad_stack(&args[0], &pwad_files);
        let mut deh = load_deh_or_exit(&stack, &deh_files, nodeh, nocheats, compat_level);
        if record_arg.is_some() && deh.tables.deh_active {
            eprintln!(
                "Warning: recording a demo with DeHackEd/BEX patches active; playback requires the same DeH stack and load order (.lmp stores no DeH metadata)."
            );
        }
        let mode = if stack.find_lump("MAP01").is_some() {
            GameMode::Commercial
        } else {
            GameMode::Doom1
        };

        let autostart = ep_arg.is_some()
            || warp_args.is_some()
            || skill_arg.is_some()
            || record_arg.is_some();
        let skill = skill_arg.unwrap_or(if compat_level == CompatLevel::Boom {
            // `G_ReloadDefaults`: startskill defaults to `defaultskill-1`
            // (0-based) when `-skill` was not supplied.
            (cfg.default_skill.clamp(1, 5) - 1) as u8
        } else {
            2
        });
        let (episode, map) = match mode {
            GameMode::Commercial => {
                let m = warp_args.as_deref().and_then(|v| v.first().copied()).unwrap_or(1);
                (1, m.max(1))
            }
            GameMode::Doom1 => {
                let max_ep = if stack.find_lump("E4M1").is_some() {
                    4
                } else if stack.find_lump("E2M1").is_some() || stack.find_lump("E3M1").is_some() {
                    3
                } else {
                    1
                };
                let (ep, m) = match warp_args.as_deref() {
                    Some(&[e, m]) => (e, m),
                    Some(&[m]) => (ep_arg.unwrap_or(1), m),
                    _ => (ep_arg.unwrap_or(1), 1),
                };
                (ep.clamp(1, max_ep), m.clamp(1, 9))
            }
        };
        let record = record_arg.map(|name| {
            let requested = maxdemo_bytes.unwrap_or(DEFAULT_MAX_DEMO_SIZE);
            let max_size = if compat_level == CompatLevel::Boom {
                requested.max(BOOM_MIN_MAX_DEMO_SIZE)
            } else {
                requested
            };
            RecordParams { name, max_size }
        });

        run_interactive_map(
            &stack,
            &args[0],
            &mut deh,
            StartParams {
                autostart,
                episode,
                map,
                skill,
                deathmatch,
                level_timer_mins,
                boom_avg,
                boom_timer_secs,
                boom_frags,
                loadgame: loadgame_slot,
                deh_parm: !deh_files.is_empty(),
            },
            nomonsters,
            fast,
            respawn,
            None,
            record,
            0,
            &mut cfg,
            &config_path,
            compat_flags,
            force_blockmap_rebuild,
            profile_config,
            &brightmap_files,
        );
        return;
    }

    if args.len() != 1 {
        usage();
    }
    let Some(demo_target) = tel_demo else {
        eprintln!("-tel_check requires -tel_demo <dir_or_lmp>");
        usage();
    };

    let stack = load_wad_stack(&args[0], &pwad_files);
    let deh = load_deh_or_exit(&stack, &deh_files, nodeh, nocheats, compat_level);

    let mode = if stack.find_lump("MAP01").is_some() {
        GameMode::Commercial
    } else if stack.find_lump("E1M1").is_some() {
        GameMode::Doom1
    } else {
        eprintln!("Neither MAP01 nor E1M1 found in WAD");
        process::exit(1);
    };
    let map_mission = mission_from_iwad(mode, &args[0]);

    let demo_arg = Path::new(&demo_target);
    if demo_arg.is_dir() {
        let csv_dir = tel_csv.as_deref().map(Path::new).unwrap_or(demo_arg);
        run_batch_csv_check(
            &stack,
            mode,
            map_mission,
            demo_arg,
            csv_dir,
            compat_flags,
            force_blockmap_rebuild,
            &deh.tables,
            &deh.state,
        );
        return;
    }

    if !demo_arg.is_file() {
        eprintln!("Telemetry demo path '{}' does not exist", demo_target);
        process::exit(1);
    }

    let demo_bytes = fs::read(demo_arg).unwrap_or_else(|e| {
        eprintln!("Failed to read demo '{}': {}", demo_target, e);
        process::exit(1);
    });

    let demo = PlaybackDemo::parse(&demo_bytes, compat_flags).unwrap_or_else(|message| {
        eprintln!("Failed to parse demo '{}': {}", demo_target, message);
        process::exit(1);
    });

    let resolved_csv: Option<PathBuf> = tel_csv.as_deref().map(|csv_str| {
        let p = Path::new(csv_str);
        if p.is_dir() {
            let stem = demo_arg
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("demo");
            p.join(format!("{}.csv", stem))
        } else {
            p.to_path_buf()
        }
    });

    let ref_rows = resolved_csv.as_ref().map(|p| {
        let txt = fs::read_to_string(p).unwrap_or_else(|e| {
            eprintln!("Failed to read CSV '{}': {}", p.display(), e);
            process::exit(1);
        });
        parse_ref_csv(&txt)
    });

    let res = run_demo_check(
        &stack,
        mode,
        map_mission,
        &demo,
        ref_rows.as_deref(),
        trace_rng,
        trace_sim,
        compat_flags,
        force_blockmap_rebuild,
        &deh.tables,
        &deh.state,
        None,
    );

    println!(
        "Last map: {} | Demo tics: {} | State: {:?} | Exit: {:?} | Intermission active: {}",
        res.last_map,
        res.demo_tics,
        res.final_gamestate,
        res.last_exit,
        res.intermission_active
    );
    if ref_rows.is_some() {
        println!("Exact tics matched: {}", res.matched);
        match res.first_mismatch {
            None => println!("Result: 100% bit-exact match across all compared tics!"),
            Some((tic, map, r, b, our_prnd)) => {
                println!("First divergence at gametic {} ({}):", tic, map);
                println!(
                    "  DSDA : x={} y={} z={} angle={} momx={} momy={} prnd={:?}",
                    r.x, r.y, r.z, r.angle, r.momx, r.momy, r.prndindex
                );
                println!(
                    "  Vudu : x={} y={} z={} angle={} momx={} momy={} prnd={}",
                    b.x.0, b.y.0, b.z.0, b.angle, b.momx.0, b.momy.0, our_prnd
                );
                if let Some((pt, pm, dp, vp)) = res.first_prnd_drift {
                    println!(
                        "First prnd drift at gametic {} ({}): DSDA={} Vudu={}",
                        pt, pm, dp, vp
                    );
                }
            }
        }
    } else {
        println!(
            "Final pos: x={} y={} z={} angle={} momx={} momy={}",
            res.final_body.x.0,
            res.final_body.y.0,
            res.final_body.z.0,
            res.final_body.angle,
            res.final_body.momx.0,
            res.final_body.momy.0
        );
    }
}

fn finale_text_len_for(
    source: FinaleText,
    mission: render::hud::Mission,
    current_map: u8,
    deh: &doom_sim::deh::DehState,
) -> usize {
    match source {
        FinaleText::Custom(len) => len,
        FinaleText::LegacyCommercial => {
            render::finale::commercial_finale_text_len(mission, current_map, deh)
        }
        FinaleText::TheEnd => 7,
    }
}

struct DemoCheckResult {
    last_map: String,
    demo_tics: usize,
    matched: usize,
    first_mismatch: Option<(usize, String, RefRow, PlayerBody, u8)>,
    first_prnd_drift: Option<(usize, String, u8, u8)>,
    final_body: PlayerBody,
    final_gamestate: GameState,
    last_exit: ExitKind,
    intermission_active: bool,
}

const BATCH_PROGRESS_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
struct DemoProgress<'a> {
    index: usize,
    total: usize,
    name: &'a str,
}

fn print_demo_progress(progress: DemoProgress<'_>, tic: usize, total_tics: usize) {
    println!(
        "[progress] {}/{} tic={}/{} demo={}",
        progress.index, progress.total, tic, total_tics, progress.name
    );
    let _ = std::io::Write::flush(&mut std::io::stdout());
}

fn run_demo_check(
    stack: &WadStack,
    mode: GameMode,
    map_mission: render::hud::Mission,
    demo: &PlaybackDemo,
    ref_rows: Option<&[RefRow]>,
    trace_rng: Option<(usize, usize)>,
    trace_sim: Option<(usize, usize)>,
    compat: CompatFlags,
    force_blockmap_rebuild: bool,
    game_tables: &GameTables,
    deh: &doom_sim::deh::DehState,
    progress: Option<DemoProgress<'_>>,
) -> DemoCheckResult {
    let mut episode = demo.episode().max(1);
    let mut current_map = demo.map().max(1);
    let mut map_name = format_map_name(mode, episode, current_map);
    let mut rng = DoomRng::new();
    // Boom `G_DoPlayDemo` -> `G_InitNew` -> `G_SetFastParms`: the mutated tables
    // persist for the whole demo (including map transitions). Each demo-check
    // starts from a fresh copy of the base tables with `fast` state unset.
    let mut demo_tables = game_tables.clone();
    if compat.contains(CompatFlags::BOOM_BASE) {
        let mut fast_parms = FastParmsState::default();
        fast_parms.set(&mut demo_tables, demo.fast() || demo.skill() == 4);
    }
    let initial_boom = boom_state_from_demo(demo, 0);
    let (_lumps, mut level, mut body) = load_level_and_player_net(
        stack,
        mode,
        episode,
        current_map,
        &map_name,
        demo.skill(),
        demo.nomonsters(),
        demo.fast(),
        demo.respawn(),
        true,
        true,
        compat,
        demo.overrun(),
        force_blockmap_rebuild,
        &demo_tables,
        &mut rng,
        demo.net_config(),
        initial_boom,
    );

    let mut gamestate = GameState::Level;
    let mut gameaction = GameAction::Nothing;
    let mut intermission: Option<Intermission> = None;
    let mut finale: Option<Finale> = None;
    let mut last_exit = ExitKind::Normal;
    let mut didsecret = false;
    let mut dofrags_accum: i32 = 0;
    let mut level_time = 0i32;
    let mut paused = false;

    let mut matched = 0usize;
    let mut first_mismatch: Option<(usize, String, RefRow, PlayerBody, u8)> = None;
    let mut first_prnd_drift: Option<(usize, String, u8, u8)> = None;
    let mut row_cursor = 0usize;

    let console_p = (demo.console_player() as usize).min(doom_sim::player::MAXPLAYERS - 1);
    let num_tics = demo.num_game_tics();
    let mut last_progress = Instant::now();
    for tic_idx in 0..num_tics {
        if let Some(progress) = progress {
            if last_progress.elapsed() >= BATCH_PROGRESS_INTERVAL {
                print_demo_progress(progress, tic_idx, num_tics);
                last_progress = Instant::now();
            }
        }
        let Some(mut cmds) = demo.cmds_for_tic(tic_idx) else {
            break;
        };
        // Vanilla `G_Ticker`: `PST_REBORN` reloads the level in SP, or respawns the player in netgame (`G_DoReborn`).
        if gamestate == GameState::Level {
            if !level.netgame {
                if body.player_state == doom_sim::player::PlayerState::Reborn {
                    let boom_state =
                        boom_state_level_transition(&level, tic_idx as i32);
                    let (_new_lumps, new_level, new_body) = load_level_and_player_net(
                        stack,
                        mode,
                        episode,
                        current_map,
                        &map_name,
                        demo.skill(),
                        demo.nomonsters(),
                        demo.fast(),
                        demo.respawn(),
                        true,
                        true,
                        compat,
                        demo.overrun(),
                        force_blockmap_rebuild,
                        &demo_tables,
                        &mut rng,
                        demo.net_config(),
                        boom_state,
                    );
                    level = new_level;
                    body = new_body;
                    level_time = 0;
                }
            } else {
                for i in 0..doom_sim::player::MAXPLAYERS {
                    if !level.playeringame[i] {
                        continue;
                    }
                    let is_reborn = doom_sim::player::pbody(&level, &body, i).player_state
                        == doom_sim::player::PlayerState::Reborn;
                    if is_reborn {
                        let mut players_arr = [body; doom_sim::player::MAXPLAYERS];
                        for j in 0..doom_sim::player::MAXPLAYERS {
                            players_arr[j] = *doom_sim::player::pbody(&level, &body, j);
                        }
                        // Vanilla `G_DoReborn` keeps the old player mobj in the
                        // world as a detached corpse; only the console sentinel
                        // needs unlinking before its live body moves.
                        if i == level.consoleplayer {
                            level.player_unlink(i);
                        }
                        level.do_reborn(&mut players_arr, i, &mut rng);
                        if i == console_p {
                            body = players_arr[i];
                            level.player_link(&body);
                        } else {
                            let pb = players_arr[i];
                            level.pbodies[i] = Some(pb);
                            level.player_link(&pb);
                        }
                    }
                }
            }
        }

        // Process pending GameAction at start of tic (`G_Ticker`).
        while gameaction != GameAction::Nothing {
            match gameaction {
                GameAction::Completed => {
                    gameaction = GameAction::Nothing;
                    let exit = level.exit_requested.take().unwrap();
                    last_exit = exit;
                    if mode == GameMode::Doom1 && current_map == 8 {
                        finale = Some(Finale::start_doom1(
                            episode,
                            current_map,
                            render::finale::doom1_finale_text_len(episode, deh),
                        ));
                        gamestate = GameState::Finale;
                    } else {
                        if mode == GameMode::Doom1 && current_map == 9 {
                            didsecret = true;
                        }
                        if level.netgame {
                            let mut players_arr = [body; doom_sim::player::MAXPLAYERS];
                            for i in 0..doom_sim::player::MAXPLAYERS {
                                players_arr[i] = *doom_sim::player::pbody(&level, &body, i);
                            }
                            intermission = Some(Intermission::start_netgame(
                                &level.tables,
                                mode,
                                episode,
                                current_map,
                                exit,
                                didsecret,
                                level_time,
                                &players_arr,
                                level.playeringame,
                                level.netgame,
                                level.deathmatch,
                                level.totalkills.max(1) as i32,
                                level.totalitems.max(1) as i32,
                                level.totalsecret.max(1) as i32,
                                level.compat,
                                &mut dofrags_accum,
                                Some(&level.umap_info),
                            ));
                        } else {
                            intermission = Some(Intermission::start(
                                &level.tables,
                                mode,
                                episode,
                                current_map,
                                exit,
                                didsecret,
                                level_time,
                                level.killcount as i32,
                                level.totalkills.max(1) as i32,
                                body.item_count as i32,
                                level.totalitems.max(1) as i32,
                                body.secret_count as i32,
                                level.totalsecret.max(1) as i32,
                                level.compat,
                                Some(&level.umap_info),
                            ));
                        }
                        if exit == ExitKind::Secret {
                            didsecret = true;
                        }
                        gamestate = GameState::Intermission;
                    }
                }
                GameAction::WorldDone => {
                    gameaction = GameAction::Nothing;
                    if let Some(wi) = intermission.take() {
                        current_map = wi.next_map;
                        episode = wi.next_episode.max(1);
                    } else if let Some(fin) = finale.take() {
                        current_map = fin.next_map;
                    }
                    map_name = format_map_name(mode, episode, current_map);
                    let mut prev_players = [body; doom_sim::player::MAXPLAYERS];
                    for i in 0..doom_sim::player::MAXPLAYERS {
                        prev_players[i] = *doom_sim::player::pbody(&level, &body, i);
                    }
                    let console_dead = prev_players[console_p].player_state
                        == doom_sim::player::PlayerState::Dead;
                    let (prev_usedown, prev_attackdown) = if console_dead {
                        // Vanilla `G_DoLoadLevel` -> `P_SpawnPlayer` -> `G_PlayerReborn`
                        // resets a dead player with `usedown = attackdown = true`.
                        (true, true)
                    } else {
                        (body.usedown, body.attackdown)
                    };
                    let mut boom_state =
                        boom_state_level_transition(&level, tic_idx as i32);
                    if compat.contains(CompatFlags::BOOM_BASE) {
                        boom_state.idmusnum = -1;
                    }
                    let (_new_lumps, mut new_level, mut new_body) = load_level_and_player_net(
                        stack,
                        mode,
                        episode,
                        current_map,
                        &map_name,
                        demo.skill(),
                        demo.nomonsters(),
                        demo.fast(),
                        demo.respawn(),
                        prev_usedown,
                        prev_attackdown,
                        compat,
                        demo.overrun(),
                        force_blockmap_rebuild,
                        &demo_tables,
                        &mut rng,
                        demo.net_config(),
                        boom_state,
                    );
                    if prev_players[console_p].player_state != doom_sim::player::PlayerState::Dead {
                        new_body.weapons = prev_players[console_p].weapons;
                        new_body.weapons.setup_psprites(&new_level.tables);
                        new_body.health = prev_players[console_p].health;
                        new_body.mobj_health = prev_players[console_p].health;
                        new_body.armorpoints = prev_players[console_p].armorpoints;
                        new_body.armortype = prev_players[console_p].armortype;
                    }
                    let transition_tables = new_level.tables.clone();
                    for i in 0..doom_sim::player::MAXPLAYERS {
                        if i == console_p {
                            continue;
                        }
                        if let Some(pb) = new_level.pbodies[i].as_mut() {
                            if prev_players[i].player_state
                                != doom_sim::player::PlayerState::Dead
                            {
                                pb.usedown = prev_players[i].usedown;
                                pb.attackdown = prev_players[i].attackdown;
                            }
                            if prev_players[i].player_state != doom_sim::player::PlayerState::Dead {
                                pb.weapons = prev_players[i].weapons;
                                pb.weapons.setup_psprites(&transition_tables);
                                pb.health = prev_players[i].health;
                                pb.mobj_health = prev_players[i].health;
                                pb.armorpoints = prev_players[i].armorpoints;
                                pb.armortype = prev_players[i].armortype;
                            }
                        }
                    }
                    assign_player_start_health(&mut new_level, &new_body);
                    level = new_level;
                    body = new_body;
                    level_time = 0;
                    gamestate = GameState::Level;
                }
                GameAction::Nothing => {}
            }
        }

        // Vanilla `G_Ticker` (`doom_og/g_game.c:697-712`,
        // `chocolate-doom/g_game.c:1018-1040`): handle `BT_SPECIAL | BTS_PAUSE`
        // for every active player. Coop demos may record the pause command in a
        // non-console player's ticcmd.
        for i in 0..doom_sim::player::MAXPLAYERS {
            if !level.playeringame[i] {
                continue;
            }
            let Some(c) = cmds[i].as_mut() else {
                continue;
            };
            if (c.buttons & 0x80) != 0 {
                if (c.buttons & 0x03) == 1 {
                    paused = !paused;
                }
                c.buttons = 0;
            }
        }
        let cmd_val = cmds[console_p]
            .or_else(|| cmds.iter().flatten().copied().next())
            .unwrap_or_default();
        let cmd = &cmd_val;

        // Run current gamestate tic.
        match gamestate {
            GameState::Level => {
                if !paused {
                    let tracing_rng = trace_rng.is_some_and(|(s, e)| tic_idx >= s && tic_idx <= e);
                    let tracing_sim = trace_sim.is_some_and(|(s, e)| tic_idx >= s && tic_idx <= e);
                    if tracing_rng || tracing_sim {
                        eprintln!(
                            "[TRACE] gametic={} leveltime={} prnd_before={}",
                            tic_idx,
                            level_time,
                            telemetry_rnd_index(&level, &rng)
                        );
                    }

                    rng.trace = tracing_rng;
                    level.game_time = tic_idx as i32;
                    if level.playeringame.iter().filter(|p| **p).count() > 1 {
                        let mut arr = [doom_sim::demo::TicCmd::default(); doom_sim::player::MAXPLAYERS];
                        for (i, c) in cmds.iter().enumerate() {
                            arr[i] = c.unwrap_or_default();
                        }
                        doom_sim::player::tick_players(&mut body, &arr, &mut level, &mut rng);
                    } else {
                        body.tick_movement_in_level(cmd, &mut level, &mut rng);
                    }
                    rng.trace = false;
                    level_time += 1;

                    if level.exit_requested.is_some() {
                        gameaction = GameAction::Completed;
                    }
                }

                if let Some(rows) = ref_rows {
                    let tic_i32 = tic_idx as i32;
                    while row_cursor < rows.len() && rows[row_cursor].gametic < tic_i32 {
                        row_cursor += 1;
                    }
                    if let Some(&r) = rows.get(row_cursor).filter(|r| r.gametic == tic_i32) {
                        let our_rnd = telemetry_rnd_index(&level, &rng);
                        if first_prnd_drift.is_none() {
                            if let Some(ref_prnd) = r.prndindex {
                                if our_rnd != ref_prnd {
                                    first_prnd_drift = Some((
                                        tic_idx,
                                        map_name.clone(),
                                        ref_prnd,
                                        our_rnd,
                                    ));
                                }
                            }
                        }
                        let exact = body.x.0 == r.x
                            && body.y.0 == r.y
                            && body.z.0 == r.z
                            && body.angle == r.angle
                            && body.momx.0 == r.momx
                            && body.momy.0 == r.momy;

                        if exact {
                            matched += 1;
                        } else {
                            first_mismatch = Some((tic_idx, map_name.clone(), r, body, our_rnd));
                            break;
                        }
                    }
                }
            }
            GameState::Intermission => {
                if let Some(wi) = intermission.as_mut() {
                    let done = if level.netgame {
                        let mut players_arr = [body; doom_sim::player::MAXPLAYERS];
                        for i in 0..doom_sim::player::MAXPLAYERS {
                            players_arr[i] = *doom_sim::player::pbody(&level, &body, i);
                        }
                        let d = wi.tick_mp(&cmds, &mut players_arr);
                        body.attackdown = players_arr[console_p].attackdown;
                        body.usedown = players_arr[console_p].usedown;
                        for i in 0..doom_sim::player::MAXPLAYERS {
                            if i != console_p {
                                if let Some(pb) = level.pbodies[i].as_mut() {
                                    pb.attackdown = players_arr[i].attackdown;
                                    pb.usedown = players_arr[i].usedown;
                                }
                            }
                        }
                        d
                    } else {
                        wi.tick(cmd, &mut body.attackdown, &mut body.usedown)
                    };
                    if done {
                        match prepare_finale(mode, current_map, last_exit, Some(&level.umap_info))
                        {
                            FinaleDecision::StartFinale(text) => {
                                let next_map = wi.next_map;
                                intermission = None;
                                let fin = Finale::start(current_map, next_map).with_text_len(
                                    finale_text_len_for(text, map_mission, current_map, deh),
                                );
                                finale = Some(fin);
                                gamestate = GameState::Finale;
                            }
                            FinaleDecision::NextMap => {
                                gameaction = GameAction::WorldDone;
                            }
                        }
                    }
                }
            }
            GameState::Finale => {
                if let Some(fin) = finale.as_mut() {
                    let boom_commercial =
                        compat.contains(CompatFlags::BOOM_BASE) && mode == GameMode::Commercial;
                    let done = if level.netgame {
                        let mut players_arr = [body; doom_sim::player::MAXPLAYERS];
                        for i in 0..doom_sim::player::MAXPLAYERS {
                            players_arr[i] = *doom_sim::player::pbody(&level, &body, i);
                        }
                        let d = if boom_commercial {
                            fin.tick_mp_boom(
                                &cmds,
                                &mut players_arr,
                                level.playeringame,
                                &level.tables,
                            )
                        } else {
                            fin.tick_mp(&cmds, &level.tables)
                        };
                        body.attackdown = players_arr[console_p].attackdown;
                        body.usedown = players_arr[console_p].usedown;
                        for i in 0..doom_sim::player::MAXPLAYERS {
                            if i != console_p {
                                if let Some(pb) = level.pbodies[i].as_mut() {
                                    pb.attackdown = players_arr[i].attackdown;
                                    pb.usedown = players_arr[i].usedown;
                                }
                            }
                        }
                        d
                    } else if boom_commercial {
                        fin.tick_boom_commercial(
                            cmd,
                            &mut body.attackdown,
                            &mut body.usedown,
                            &level.tables,
                        )
                    } else {
                        fin.tick(cmd, &level.tables)
                    };
                    if done {
                        gameaction = GameAction::WorldDone;
                    }
                }
            }
            GameState::DemoScreen => {}
        }
    }

    DemoCheckResult {
        last_map: map_name,
        demo_tics: demo.raw_tics_len(),
        matched,
        first_mismatch,
        first_prnd_drift,
        final_body: body,
        final_gamestate: gamestate,
        last_exit,
        intermission_active: intermission.is_some(),
    }
}

fn run_batch_csv_check(
    stack: &WadStack,
    mode: GameMode,
    map_mission: render::hud::Mission,
    demos_dir: &Path,
    csvs_dir: &Path,
    compat: CompatFlags,
    force_blockmap_rebuild: bool,
    game_tables: &GameTables,
    deh: &doom_sim::deh::DehState,
) {
    let entries = fs::read_dir(demos_dir).unwrap_or_else(|e| {
        eprintln!("Failed to read demos directory '{}': {}", demos_dir.display(), e);
        process::exit(1);
    });

    let mut demo_paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|de| de.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("lmp"))
        })
        .collect();
    demo_paths.sort();

    if demo_paths.is_empty() {
        eprintln!("No .lmp files found in '{}'", demos_dir.display());
        process::exit(1);
    }

    let mut passed = 0usize;
    let mut failed: Vec<(String, usize, String, Option<(usize, String, u8, u8)>)> = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();
    let mut errors: Vec<(String, String)> = Vec::new();

    for (demo_idx, demo_path) in demo_paths.iter().enumerate() {
        let file_name = demo_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("<unknown>")
            .to_string();
        let stem = match demo_path.file_stem().and_then(|s| s.to_str()) {
            Some(s) => s,
            None => {
                errors.push((file_name, "invalid filename".to_string()));
                continue;
            }
        };

        let csv_path = csvs_dir.join(format!("{}.csv", stem));
        if !csv_path.is_file() {
            skipped.push((file_name, format!("missing CSV '{}'", csv_path.display())));
            continue;
        }

        let demo_bytes = match fs::read(demo_path) {
            Ok(b) => b,
            Err(e) => {
                errors.push((file_name, format!("failed to read demo: {}", e)));
                continue;
            }
        };
        let demo = match PlaybackDemo::parse(&demo_bytes, compat) {
            Ok(d) => d,
            Err(message) => {
                errors.push((file_name, format!("failed to parse demo: {}", message)));
                continue;
            }
        };
        let init_map = format_map_name(mode, demo.episode().max(1), demo.map().max(1));
        if MapLumps::load_with_options_ex(stack, &init_map, true, force_blockmap_rebuild).is_none()
        {
            errors.push((file_name, format!("missing map {}", init_map)));
            continue;
        }
        let csv_text = match fs::read_to_string(&csv_path) {
            Ok(t) => t,
            Err(e) => {
                errors.push((file_name, format!("failed to read CSV: {}", e)));
                continue;
            }
        };
        let ref_rows = parse_ref_csv(&csv_text);
        let total_tics = demo.num_game_tics();
        let progress = DemoProgress {
            index: demo_idx + 1,
            total: demo_paths.len(),
            name: &file_name,
        };
        print_demo_progress(progress, 0, total_tics);

        let res = run_demo_check(
            stack,
            mode,
            map_mission,
            &demo,
            Some(&ref_rows),
            None,
            None,
            compat,
            force_blockmap_rebuild,
            game_tables,
            deh,
            Some(progress),
        );
        let final_tics = res
            .first_mismatch
            .as_ref()
            .map(|(tic, _, _, _, _)| *tic)
            .unwrap_or(total_tics);
        print_demo_progress(progress, final_tics, total_tics);

        match res.first_mismatch {
            None => passed += 1,
            Some((tic, map, _, _, _)) => {
                failed.push((file_name, tic, map, res.first_prnd_drift));
            }
        }
    }

    println!(
        "Batch check complete: {} demos | {} passed | {} failed | {} skipped | {} errors",
        demo_paths.len(),
        passed,
        failed.len(),
        skipped.len(),
        errors.len()
    );

    if failed.is_empty() && errors.is_empty() {
        if passed > 0 {
            println!("All checked demos passed 100% bit-exact!");
        }
    } else {
        if !failed.is_empty() {
            println!("Failed demos:");
            for (name, tic, map, prnd_drift) in &failed {
                if let Some((pt, pm, dp, vp)) = prnd_drift {
                    println!(
                        "  - {} (div tic {} on {}, prnd drift tic {} on {}: DSDA={} Vudu={})",
                        name, tic, map, pt, pm, dp, vp
                    );
                } else {
                    println!("  - {} (div tic {} on {})", name, tic, map);
                }
            }
        }
        if !errors.is_empty() {
            println!("Errors:");
            for (name, reason) in &errors {
                println!("  - {}: {}", name, reason);
            }
        }
    }

    if !skipped.is_empty() {
        println!("Skipped:");
        for (name, reason) in &skipped {
            println!("  - {}: {}", name, reason);
        }
    }

    if !failed.is_empty() || !errors.is_empty() {
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_start_angle_matches_vanilla_45_degree_quantization() {
        assert_eq!(mapthing_angle_to_bam(0), 0);
        assert_eq!(mapthing_angle_to_bam(45), 0x2000_0000);
        assert_eq!(mapthing_angle_to_bam(200), 0x8000_0000);
        assert_eq!(mapthing_angle_to_bam(-14), 0);
        assert_eq!(mapthing_angle_to_bam(-90), 0xC000_0000);
    }

    #[test]
    fn maxdemo_parses_positive_kb_and_multiplies_by_1024() {
        assert_eq!(parse_maxdemo_bytes("1"), Some(1024));
        assert_eq!(parse_maxdemo_bytes("002"), Some(2048));
        assert_eq!(parse_maxdemo_bytes("128"), Some(0x20000));
    }

    #[test]
    fn maxdemo_rejects_zero_invalid_and_overflow() {
        for bad in ["", "0", "-1", "+1", "1k", "abc", " 1", "1 "] {
            assert_eq!(parse_maxdemo_bytes(bad), None, "input {:?}", bad);
        }
        let overflow = format!("{}", usize::MAX);
        assert_eq!(parse_maxdemo_bytes(&overflow), None);
        assert_eq!(
            parse_maxdemo_bytes("999999999999999999999999999999999999"),
            None
        );
    }

    #[test]
    fn iddt_allowed_during_demo_while_other_cheats_and_recording_stay_gated() {
        let demo = cheats::CheatContext {
            mode: GameMode::Doom1,
            skill: 2,
            deathmatch: false,
            coop: false,
            netgame: false,
            menu_active: false,
            demo: true,
            nightmare: false,
        };
        // Vanilla AM_Responder iddt is not demo-gated; ST_Responder cheats are.
        assert!(iddt_input_allowed(false, &demo));
        assert!(!cheat_sequence_input_allowed(true, true, false));
        assert!(!cheat_sequence_input_allowed(false, true, false));
        // Recording still disables every cheat, including iddt.
        assert!(!iddt_input_allowed(true, &demo));
        assert!(!cheat_sequence_input_allowed(true, false, true));
        // Non-demo interactive single-player remains unchanged.
        assert!(cheat_sequence_input_allowed(true, false, false));
        let live = cheats::CheatContext {
            demo: false,
            ..demo
        };
        assert!(iddt_input_allowed(false, &live));
        // Other exclusion masks (deathmatch/network/nightmare) still hold for iddt.
        let dm = cheats::CheatContext {
            deathmatch: true,
            netgame: true,
            ..demo
        };
        assert!(!iddt_input_allowed(false, &dm));
        let nightmare = cheats::CheatContext {
            nightmare: true,
            skill: 4,
            ..live
        };
        assert!(!iddt_input_allowed(false, &nightmare));
    }

    #[test]
    fn mouse_capture_follows_game_input_screens_including_finale_and_intermission() {
        for state in [GameState::Level, GameState::Intermission, GameState::Finale] {
            assert!(wants_mouse_capture(true, false, false, state), "{state:?}");
            assert!(!wants_mouse_capture(false, false, false, state), "{state:?}");
            assert!(!wants_mouse_capture(true, true, false, state), "{state:?}");
            assert!(!wants_mouse_capture(true, false, true, state), "{state:?}");
        }
        assert!(!wants_mouse_capture(true, false, false, GameState::DemoScreen));
    }

    #[test]
    fn display_target_helpers_prefer_current_monitor_and_build_full_target() {
        assert_eq!(
            choose_display_area(Some((1600, 900)), Some((1920, 1040)), (640, 480)),
            (1600, 900)
        );
        assert_eq!(
            choose_display_area(None, Some((1920, 1040)), (640, 480)),
            (1920, 1040)
        );
        assert_eq!(choose_display_area(Some((0, 0)), None, (640, 480)), (640, 480));

        let mut cfg = config::DoomConfig::default();
        cfg.widescreen = true;
        cfg.resolution_width = 1280;
        cfg.resolution_height = 720;
        // Windowed resolution is remembered independently of fullscreen.
        let win = windowed_target_size(&cfg, (1600, 900), (1920, 1080));
        assert_eq!(win, (1280, 720));
        // The framebuffer is full presentation target; only the 4:3 content
        // rectangle is centered inside it by FrameLayout.
        assert_eq!(presentation_framebuffer_size(win, 100), (1280, 720));
        let win_layout = render::FrameLayout::new(win.0, win.1);
        assert_eq!(
            (
                win_layout.content.x,
                win_layout.content.y,
                win_layout.content.width,
                win_layout.content.height
            ),
            (160, 0, 960, 720)
        );
        // Internal resolution scaling preserves the target aspect.
        assert_eq!(presentation_framebuffer_size(win, 50), (640, 360));
        // Minimum internal height is 240px, so 25% of 1280x720 clamps up to
        // the 34% step to preserve the 16:9 target aspect.
        assert_eq!(presentation_framebuffer_size(win, 25), (435, 245));
        assert_eq!(presentation_framebuffer_size((1920, 1080), 75), (1440, 810));
        let wide = presentation_framebuffer_size((1920, 1080), 100);
        assert_eq!(wide, (1920, 1080));
        let wide_layout = render::FrameLayout::new(wide.0, wide.1);
        assert_eq!(
            (
                wide_layout.content.x,
                wide_layout.content.y,
                wide_layout.content.width,
                wide_layout.content.height
            ),
            (240, 0, 1440, 1080)
        );
        let tall = presentation_framebuffer_size((1280, 1024), 100);
        assert_eq!(tall, (1280, 1024));
        let tall_layout = render::FrameLayout::new(tall.0, tall.1);
        assert_eq!(
            (
                tall_layout.content.x,
                tall_layout.content.y,
                tall_layout.content.width,
                tall_layout.content.height
            ),
            (0, 32, 1280, 960)
        );
        // Returning to windowed reuses the persisted remembered resolution.
        assert_eq!(
            windowed_target_size(&cfg, (1600, 900), (1920, 1080)),
            (1280, 720)
        );
        // Widescreen OFF ignores the 16:9 remembered resolution and picks the
        // largest 4:3 target inside the available client area.
        cfg.widescreen = false;
        assert_eq!(
            windowed_target_size(&cfg, (1920, 1080), (1920, 1080)),
            (1440, 1080)
        );
        // Widescreen ON on a 5:4 display letterboxes to a 4:3-safe target.
        cfg.widescreen = true;
        assert_eq!(
            windowed_target_size(&cfg, (1280, 1024), (1280, 1024)),
            (1280, 960)
        );
        // Auto on a 16:9 display ignores the remembered 4:3/16:9 resolution.
        cfg.resolution_width = 0;
        cfg.resolution_height = 0;
        let native = windowed_target_size(&cfg, (1366, 768), (1920, 1080));
        assert_eq!(native, (1366, 768));
        assert_eq!(presentation_framebuffer_size(native, 100), (1366, 768));
        let native_layout = render::FrameLayout::new(native.0, native.1);
        assert_eq!(
            (
                native_layout.content.x,
                native_layout.content.y,
                native_layout.content.width,
                native_layout.content.height
            ),
            (171, 0, 1024, 768)
        );
        // Widescreen OFF auto selects the largest 4:3 fit.
        cfg.widescreen = false;
        assert_eq!(
            windowed_target_size(&cfg, (1920, 1080), (1920, 1080)),
            (1440, 1080)
        );
    }

    #[test]
    fn apply_presentation_target_rebuilds_full_target_and_wipe() {
        let mut present_target = (640usize, 480usize);
        let mut render_size = (640usize, 480usize);
        let mut fb = render::Framebuffer::new(640, 480);
        fb.clear_u32(7);
        let mut wipe = render::wipe::ScreenWipe::new();
        let old = vec![1u32; 640 * 480];
        wipe.init_melt(640, 480, &old, &old);

        // Zero dimensions are ignored; re-applying the current target is a
        // no-op and preserves existing pixels/wipe state.
        assert!(!apply_presentation_target(
            (0, 0),
            100,
            true,
            &mut present_target,
            &mut render_size,
            &mut fb,
            &mut wipe
        ));
        assert!(!apply_presentation_target(
            (640, 480),
            100,
            true,
            &mut present_target,
            &mut render_size,
            &mut fb,
            &mut wipe
        ));
        assert_eq!(present_target, (640, 480));
        assert!(fb.pixels.iter().all(|&p| p == 7));

        // Live resize/mode change reallocates full-target fb 1:1 and resets
        // in-progress wipe state; FrameLayout derives new centered content.
        assert!(apply_presentation_target(
            (1920, 1080),
            100,
            true,
            &mut present_target,
            &mut render_size,
            &mut fb,
            &mut wipe
        ));
        assert_eq!(present_target, (1920, 1080));
        assert_eq!(render_size, (1920, 1080));
        assert_eq!((fb.width, fb.height), (1920, 1080));
        assert_eq!(fb.pixels.len(), 1920 * 1080);
        let wide_layout = fb.layout();
        assert_eq!(
            (
                wide_layout.content.x,
                wide_layout.content.y,
                wide_layout.content.width,
                wide_layout.content.height
            ),
            (240, 0, 1440, 1080)
        );

        // Changing only the Widescreen policy keeps the allocation/pixels and
        // updates the layout policy.
        fb.clear_u32(9);
        assert!(apply_presentation_target(
            (1920, 1080),
            100,
            false,
            &mut present_target,
            &mut render_size,
            &mut fb,
            &mut wipe
        ));
        assert_eq!((fb.width, fb.height), (1920, 1080));
        assert!(!fb.widescreen);
        assert!(fb.pixels.iter().all(|&p| p == 9));
        let off_layout = fb.layout();
        assert_eq!(
            (
                off_layout.content.x,
                off_layout.content.y,
                off_layout.content.width,
                off_layout.content.height
            ),
            (240, 0, 1440, 1080)
        );

        // Resolution scaling changes the internal render size while keeping
        // the presentation target authoritative.
        assert!(apply_presentation_target(
            (1920, 1080),
            50,
            true,
            &mut present_target,
            &mut render_size,
            &mut fb,
            &mut wipe
        ));
        assert_eq!(present_target, (1920, 1080));
        assert_eq!(render_size, (960, 540));
        assert_eq!((fb.width, fb.height), (960, 540));
        assert!(fb.widescreen);
        let scaled_layout = fb.layout();
        assert_eq!(
            (
                scaled_layout.content.x,
                scaled_layout.content.y,
                scaled_layout.content.width,
                scaled_layout.content.height
            ),
            (120, 0, 720, 540)
        );

        // Letterboxed 5:4 target with scale 100 is full-target 1:1.
        assert!(apply_presentation_target(
            (1280, 1024),
            100,
            true,
            &mut present_target,
            &mut render_size,
            &mut fb,
            &mut wipe
        ));
        assert_eq!((fb.width, fb.height), (1280, 1024));
        let tall_layout = fb.layout();
        assert_eq!(
            (
                tall_layout.content.x,
                tall_layout.content.y,
                tall_layout.content.width,
                tall_layout.content.height
            ),
            (0, 32, 1280, 960)
        );
        // A stale 640x480 wipe cannot survive the target change: stepping the
        // reset wipe on the old dimensions must be a no-op.
        let mut stale_fb = render::Framebuffer::new(640, 480);
        stale_fb.clear_u32(0x00AB_CDEF);
        assert!(wipe.step_melt(&mut stale_fb));
        assert!(stale_fb.pixels.iter().all(|&p| p == 0x00AB_CDEF));
    }

    #[test]
    fn recording_header_encodes_raw_flags_for_all_combinations() {
        for bits in 0..8u8 {
            let raw_respawn = bits & 1 != 0;
            let raw_fast = bits & 2 != 0;
            let raw_nomonsters = bits & 4 != 0;
            // Nightmare skill must not infer the raw header bytes 5/6.
            let header = build_demo_header(
                4,
                2,
                5,
                0,
                raw_respawn,
                raw_fast,
                raw_nomonsters,
                0,
                [true, false, false, false],
            );
            let mut recorder = DemoRecorder::new(header, DEFAULT_MAX_DEMO_SIZE).unwrap();
            let bytes = recorder.finish().to_vec();
            assert_eq!(bytes.len(), DEMO_HEADER_SIZE + 1);
            assert_eq!(bytes[bytes.len() - 1], 0x80);
            assert_eq!(
                &bytes[5..8],
                &[
                    u8::from(raw_respawn),
                    u8::from(raw_fast),
                    u8::from(raw_nomonsters),
                ]
            );

            let demo = VanillaDemo::parse(&bytes).unwrap();
            assert_eq!(demo.header.version, 109);
            assert_eq!(demo.header.skill, 4);
            assert_eq!(demo.header.episode, 2);
            assert_eq!(demo.header.map, 5);
            assert_eq!(demo.header.deathmatch, 0);
            assert_eq!(demo.header.respawn, raw_respawn);
            assert_eq!(demo.header.fast, raw_fast);
            assert_eq!(demo.header.nomonsters, raw_nomonsters);
            assert_eq!(demo.header.console_player, 0);
            assert_eq!(demo.header.player_in_game, [true, false, false, false]);
            assert!(!demo.header.longtics);
        }
    }

    #[test]
    fn recording_header_encodes_resolved_skills_maps_and_singleplayer_slots() {
        for skill in 0..=4u8 {
            for (episode, map) in [(1u8, 1u8), (1, 2), (2, 3), (4, 9)] {
                let header = build_demo_header(
                    skill,
                    episode,
                    map,
                    0,
                    false,
                    false,
                    false,
                    0,
                    [true, false, false, false],
                );
                let bytes = header.encode_v19();
                assert_eq!(
                    bytes,
                    [
                        109,
                        skill,
                        episode,
                        map,
                        0,
                        0,
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        0,
                    ]
                );
                let demo = VanillaDemo::parse(&bytes).unwrap();
                assert_eq!(demo.header.skill, skill);
                assert_eq!(demo.header.episode, episode);
                assert_eq!(demo.header.map, map);
                assert_eq!(demo.header.deathmatch, 0);
                assert!(!demo.header.respawn);
                assert!(!demo.header.fast);
                assert!(!demo.header.nomonsters);
                assert_eq!(demo.header.player_in_game, [true, false, false, false]);
            }
        }
    }

    #[test]
    fn recording_gates_menu_state_changes_but_allows_quit() {
        let blocked = [
            render::menu::MenuCommand::NewGame {
                skill: 2,
                episode: 1,
                map: 1,
            },
            render::menu::MenuCommand::LoadGame { slot: 0 },
            render::menu::MenuCommand::SaveGame {
                slot: 0,
                description: "slot".to_string(),
            },
            render::menu::MenuCommand::QuickSave {
                slot: 0,
                description: "quick".to_string(),
            },
            render::menu::MenuCommand::QuickLoad { slot: 0 },
            render::menu::MenuCommand::EndGame,
        ];
        for cmd in &blocked {
            assert!(recording_blocks_menu_command(cmd, true));
            assert!(!recording_blocks_menu_command(cmd, false));
        }
        assert!(!recording_blocks_menu_command(
            &render::menu::MenuCommand::Quit,
            true
        ));
        assert!(!recording_blocks_menu_command(
            &render::menu::MenuCommand::SettingsChanged,
            true
        ));
    }

    #[test]
    fn screen_classification_separates_gameplay_from_4x3_screens_and_automap() {
        assert_eq!(
            ScreenClass::classify(GameState::Level, false),
            ScreenClass::Gameplay3d
        );
        assert_eq!(
            ScreenClass::classify(GameState::Level, true),
            ScreenClass::Automap
        );
        assert_eq!(
            ScreenClass::classify(GameState::Intermission, false),
            ScreenClass::Intermission
        );
        assert_eq!(
            ScreenClass::classify(GameState::Finale, false),
            ScreenClass::Finale
        );
        assert_eq!(
            ScreenClass::classify(GameState::DemoScreen, false),
            ScreenClass::DemoScreen
        );

        // Gameplay hides the statusbar at screenblocks 11; automap always forces
        // it on; non-gameplay 4:3 screens never draw it.
        assert!(ScreenClass::Gameplay3d.shows_statusbar(10));
        assert!(!ScreenClass::Gameplay3d.shows_statusbar(11));
        assert!(ScreenClass::Automap.shows_statusbar(11));
        for screen in [
            ScreenClass::Intermission,
            ScreenClass::Finale,
            ScreenClass::DemoScreen,
        ] {
            assert!(!screen.shows_statusbar(10));
            assert!(!screen.shows_statusbar(11));
        }
    }

    #[test]
    fn recorded_menu_tic_is_skipped_only_for_live_recording_menu() {
        assert!(skips_demo_tic_for_playing_menu(true, true, false));
        assert!(!skips_demo_tic_for_playing_menu(true, false, false));
        assert!(!skips_demo_tic_for_playing_menu(true, true, true));
        assert!(!skips_demo_tic_for_playing_menu(false, true, false));
        // The same pause guard is used by the Level/Intermission/Finale
        // match and pending GameAction transitions, so every screen pauses.
        assert!(menu_pauses_interactive_tick(true, false));
        assert!(!menu_pauses_interactive_tick(false, false));
        assert!(!menu_pauses_interactive_tick(true, true));
        // Cache eligibility: paused interactive menu on any screen, or a
        // static-capable non-gameplay screen between tics. Running gameplay
        // (including demo playback with a menu overlay) and wipes never reuse.
        assert!(repeat_frame_cache_eligible(ScreenClass::Gameplay3d, true, false));
        assert!(!repeat_frame_cache_eligible(ScreenClass::Gameplay3d, true, true));
        assert!(!repeat_frame_cache_eligible(ScreenClass::Gameplay3d, false, false));
        assert!(!repeat_frame_cache_eligible(ScreenClass::Automap, false, false));
        assert!(repeat_frame_cache_eligible(ScreenClass::Intermission, false, false));
        assert!(repeat_frame_cache_eligible(ScreenClass::Finale, false, false));
        assert!(repeat_frame_cache_eligible(ScreenClass::DemoScreen, false, false));
        assert!(!repeat_frame_cache_eligible(ScreenClass::Intermission, false, true));
    }

    #[test]
    fn repeated_frame_cache_invalidates_on_every_key_component() {
        let base = RepeatedFrameKey {
            width: 1920,
            height: 1080,
            resolution_scale: 100,
            widescreen: true,
            gamma: 0,
            lighting_mode: config::LightingMode::TrueColor,
            brightmaps: false,
            stretch_sky: false,
            aniso_flats: false,
            sky_projection: config::SkyProjection::Cylindrical,
            screen: ScreenClass::Gameplay3d,
            screenblocks: 10,
            paused: false,
            tic_serial: 3,
            flash_palette: 0,
            show_fps: false,
            fps_display: None,
            menu_active: true,
            menu_revision: 7,
            focused: true,
            recording: false,
            had_key_event: false,
        };
        let cache = RepeatedFrameCache { key: base };
        assert!(cache.lookup(&base));

        let variants = [
            RepeatedFrameKey { width: 1280, ..base },
            RepeatedFrameKey { height: 720, ..base },
            RepeatedFrameKey { resolution_scale: 50, ..base },
            RepeatedFrameKey { widescreen: false, ..base },
            RepeatedFrameKey { gamma: 1, ..base },
            RepeatedFrameKey { lighting_mode: config::LightingMode::Vanilla, ..base },
            RepeatedFrameKey { brightmaps: true, ..base },
            RepeatedFrameKey { stretch_sky: true, ..base },
            RepeatedFrameKey { aniso_flats: true, ..base },
            RepeatedFrameKey { sky_projection: config::SkyProjection::Linear, ..base },
            RepeatedFrameKey { screen: ScreenClass::Automap, ..base },
            RepeatedFrameKey { screenblocks: 11, ..base },
            RepeatedFrameKey { paused: true, ..base },
            RepeatedFrameKey { tic_serial: 4, ..base },
            RepeatedFrameKey { flash_palette: 1, ..base },
            RepeatedFrameKey { show_fps: true, fps_display: Some(120), ..base },
            RepeatedFrameKey { fps_display: Some(60), ..base },
            RepeatedFrameKey { menu_active: false, ..base },
            RepeatedFrameKey { menu_revision: 8, ..base },
            RepeatedFrameKey { focused: false, ..base },
            RepeatedFrameKey { recording: true, ..base },
            RepeatedFrameKey { had_key_event: true, ..base },
        ];
        for key in variants {
            assert_ne!(key, base);
            assert!(!cache.lookup(&key));
        }
    }

    #[test]
    fn dsda_flag_only_changes_boom_flags_and_cl9_defaults() {
        let boom = CompatLevel::Boom.flags();
        assert!(!boom.contains(CompatFlags::DSDA));
        assert_eq!(CompatLevel::Boom.flags_with_dsda(false), boom);
        let boom_dsda = CompatLevel::Boom.flags_with_dsda(true);
        assert!(boom_dsda.contains(CompatFlags::DSDA));
        assert_eq!(boom_dsda, boom.union(CompatFlags::DSDA));

        for level in [
            CompatLevel::Doom2,
            CompatLevel::UltimateDoom,
            CompatLevel::FinalDoom,
            CompatLevel::Mbf,
            CompatLevel::Mbf21,
            CompatLevel::Vudu,
        ] {
            assert_eq!(level.flags_with_dsda(false), level.flags(), "{level:?}");
            assert_eq!(level.flags_with_dsda(true), level.flags(), "{level:?}");
        }

        let mut cfg = config::DoomConfig::default();
        cfg.monsters_remember = false;
        cfg.weapon_recoil = true;
        cfg.player_bobbing = false;
        cfg.orig_doom_compatibility = true;

        let mut seed = BOOM_DEFAULT_RNGSEED;
        let normal = boom_state_new_game(
            &mut seed, 0, 0, true, true, true, &cfg, boom, true, None,
        );
        assert!(!normal.options.monsters_remember);
        assert!(normal.options.variable_friction);
        assert!(normal.options.weapon_recoil);
        assert!(normal.options.allow_pushers);
        assert!(!normal.options.player_bobbing);
        assert!(normal.options.respawnparm);
        assert!(normal.options.fastparm);
        assert!(normal.options.nomonsters);
        assert!(normal.options.demo_insurance);
        assert!(normal.compatibility);
        assert_eq!(normal.options.rngseed, BOOM_DEFAULT_RNGSEED);

        let mut seed = BOOM_DEFAULT_RNGSEED;
        let dsda = boom_state_new_game(
            &mut seed, 0, 0, true, true, true, &cfg, boom_dsda, true, None,
        );
        assert!(dsda.options.monsters_remember);
        assert!(dsda.options.variable_friction);
        assert!(!dsda.options.weapon_recoil);
        assert!(dsda.options.allow_pushers);
        assert!(dsda.options.player_bobbing);
        assert!(dsda.options.respawnparm);
        assert!(dsda.options.fastparm);
        assert!(dsda.options.nomonsters);
        assert!(!dsda.options.demo_insurance);
        assert!(!dsda.compatibility);
        assert_eq!(dsda.options.rngseed, BOOM_DEFAULT_RNGSEED);
    }
}