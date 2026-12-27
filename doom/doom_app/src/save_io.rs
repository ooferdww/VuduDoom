//! App-side save/load file I/O and transactional load staging (Phase 4).
//!
//! OS file access stays above the simulation boundary. The simulation-side
//! `doom_sim::savegame` module only parses/applies already-loaded bytes.

use std::fs::{self, File};
use std::io::{Read, Write};

use doom_sim::boom::FastParmsState;
use doom_sim::compat::CompatFlags;
use doom_sim::game_tables::GameTables;
use doom_sim::intermission::GameMode;
use doom_sim::level::Level;
use doom_sim::player::{NetGameConfig, PlayerBody};
use doom_sim::rng::DoomRng;
use doom_sim::savegame::{
    self, SaveError, VanillaHeader, VanillaWadTables, MAX_NATIVE_SAVE_SIZE,
};
use doom_wad::map::{MapLumps, ML_MAPPED};
use doom_wad::stack::WadStack;

use crate::config::DoomConfig;

/// Fully loaded and validated staging game ready to be swapped into the app.
pub struct LoadedGame {
    pub header: VanillaHeader,
    pub lumps: MapLumps,
    pub level: Level,
    pub body: PlayerBody,
    pub rng: DoomRng,
    pub didsecret: bool,
}

/// Load failure with policy metadata.
///
/// `silent` marks extension-level refusals (bad magic/version/CRC/extension
/// validation against the current WAD/map/compat), which are refused without a
/// user-visible error message; core I/O/header/map errors are shown. DeH/BEX
/// identity mismatches (`native.session.deh`) are explicitly user-visible.
#[derive(Debug, Clone)]
pub struct LoadFailure {
    pub silent: bool,
    pub message: String,
}

impl LoadFailure {
    fn visible(message: impl Into<String>) -> Self {
        Self {
            silent: false,
            message: message.into(),
        }
    }

    fn from_save_error(e: SaveError) -> Self {
        // Native-extension parsing/validation contexts are all prefixed
        // `native.`; core/header/apply errors are user-visible. DeH identity
        // mismatches are the one extension error the player must see so they
        // can load the matching patch stack.
        let silent = e.context.starts_with("native.") && e.context != "native.session.deh";
        Self {
            silent,
            message: e.to_string(),
        }
    }
}

/// Save failure from the app-side persistence layer.
#[derive(Debug, Clone)]
pub struct SaveFailure {
    pub message: String,
}

impl SaveFailure {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Number of fixed save slots (`doomsav0.dsg`..`doomsav5.dsg`).
pub const SAVE_SLOT_COUNT: usize = 6;

/// Metadata for one fixed save slot, read by the app I/O layer when the
/// Load/Save menu opens. The menu receives these summaries as pure data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlotSummary {
    pub exists: bool,
    pub corrupt: bool,
    pub description: String,
}

impl SlotSummary {
    pub fn is_loadable(&self) -> bool {
        self.exists && !self.corrupt
    }
}

/// Read the six fixed slot headers. Missing or unreadable/corrupt slots are
/// reported as unavailable (`exists=false` or `corrupt=true`) without showing
/// any error dialog. Only the 50-byte Vanilla header is inspected, matching
/// the menu's slot-summary role.
pub fn read_slot_summaries() -> [SlotSummary; SAVE_SLOT_COUNT] {
    std::array::from_fn(|i| read_slot_summary(i as u8))
}

fn read_slot_summary(slot: u8) -> SlotSummary {
    let Some(path) = DoomConfig::save_slot_path(slot) else {
        return SlotSummary::default();
    };
    read_slot_summary_from_path(&path)
}

fn read_slot_summary_from_path(path: &std::path::Path) -> SlotSummary {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return SlotSummary::default();
        }
        Err(_) => {
            return SlotSummary {
                exists: true,
                corrupt: true,
                description: String::new(),
            };
        }
    };
    let mut summary = SlotSummary {
        exists: true,
        corrupt: false,
        description: String::new(),
    };
    if let Ok(meta) = file.metadata() {
        if meta.len() > MAX_NATIVE_SAVE_SIZE as u64 {
            summary.corrupt = true;
            return summary;
        }
    }
    let mut header_bytes = Vec::with_capacity(50);
    if Read::by_ref(&mut file)
        .take(50)
        .read_to_end(&mut header_bytes)
        .is_err()
        || header_bytes.len() < 50
    {
        summary.corrupt = true;
        return summary;
    }
    match savegame::parse_header(&header_bytes) {
        Ok(header) => summary.description = header.description_string(),
        Err(_) => summary.corrupt = true,
    }
    summary
}

/// Serialize and atomically persist the current level to slot `slot` (`0..=5`).
///
/// All serialization/validation happens before any filesystem mutation. The
/// bytes are written to a fixed temp file in the same directory, flushed and
/// synced, then atomically renamed over `doomsav{slot}.dsg`; on any failure the
/// temp file is cleaned up and an existing save is left untouched.
pub fn save_slot(
    stack: &WadStack,
    level: &Level,
    body: &PlayerBody,
    rng: &DoomRng,
    mapped_lines: &[bool],
    slot: u8,
    description: &str,
    didsecret: bool,
) -> Result<(), SaveFailure> {
    let Some(path) = DoomConfig::save_slot_path(slot) else {
        return Err(SaveFailure::new(format!(
            "Invalid save slot {} (expected 0..=5)",
            slot
        )));
    };
    save_slot_to_path(
        stack,
        level,
        body,
        rng,
        mapped_lines,
        slot,
        &path,
        description,
        didsecret,
    )
}

#[allow(clippy::too_many_arguments)]
fn save_slot_to_path(
    stack: &WadStack,
    level: &Level,
    body: &PlayerBody,
    rng: &DoomRng,
    mapped_lines: &[bool],
    slot: u8,
    path: &std::path::Path,
    description: &str,
    didsecret: bool,
) -> Result<(), SaveFailure> {
    let Some(dir) = path.parent() else {
        return Err(SaveFailure::new(format!(
            "Invalid save path for slot {}",
            slot
        )));
    };
    fs::create_dir_all(dir).map_err(|e| {
        SaveFailure::new(format!(
            "Could not create saves directory {}: {}",
            dir.display(),
            e
        ))
    })?;

    let wad_tables = VanillaWadTables::from_stack(stack)
        .map_err(|e| SaveFailure::new(format!("Could not inspect WAD tables: {}", e)))?;
    // Vanilla `P_ArchiveWorld` persists each linedef's flags, including
    // `ML_MAPPED`. Apply the presentation-side seen bitset to a serialization
    // copy so the live `doom_sim` line flags stay untouched; on load,
    // `ViewportRenderer::reset_mapped` consumes the bits back out.
    let mut save_level = level.clone();
    for (i, &seen) in mapped_lines.iter().enumerate().take(save_level.lines.len()) {
        if seen {
            save_level.lines[i].flags |= ML_MAPPED;
        }
    }
    let data = savegame::encode_native_save(
        &save_level,
        body,
        rng,
        &wad_tables,
        description,
        didsecret,
    )
    .map_err(|e| SaveFailure::new(e.to_string()))?;

    let temp_path = dir.join(format!("doomsav{}.dsg.tmp", slot));
    if let Err(e) = persist_atomic(&temp_path, &data, || fs::rename(&temp_path, path)) {
        return Err(SaveFailure::new(format!(
            "Could not write save slot {} ({}): {}",
            slot,
            path.display(),
            e
        )));
    }
    Ok(())
}

/// Write bytes to `temp_path`, sync, and invoke `rename` to publish into
/// `path`; on any error remove the temp file and leave the existing target
/// untouched.
fn persist_atomic(
    temp_path: &std::path::Path,
    data: &[u8],
    rename: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<()> {
    let result = (|| -> std::io::Result<()> {
        let mut file = File::create(temp_path)?;
        file.write_all(data)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        rename()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp_path);
    }
    result
}
/// Read at most `MAX_NATIVE_SAVE_SIZE` bytes from a slot file. A file larger
/// than the cap is rejected without reading the rest.
fn read_bounded(path: &std::path::Path, slot: u8) -> Result<Vec<u8>, LoadFailure> {
    let file = File::open(path).map_err(|e| {
        LoadFailure::visible(format!(
            "Could not open save slot {} ({}): {}",
            slot,
            path.display(),
            e
        ))
    })?;
    let mut data = Vec::new();
    let max_read = (MAX_NATIVE_SAVE_SIZE as u64).saturating_add(1);
    let mut limited = file.take(max_read);
    limited.read_to_end(&mut data).map_err(|e| {
        LoadFailure::visible(format!(
            "Could not read save slot {} ({}): {}",
            slot,
            path.display(),
            e
        ))
    })?;
    if data.len() > MAX_NATIVE_SAVE_SIZE {
        return Err(LoadFailure::visible(format!(
            "Save slot {} exceeds the maximum save size of {} bytes",
            slot, MAX_NATIVE_SAVE_SIZE
        )));
    }
    Ok(data)
}

fn validate_header_map(
    mode: GameMode,
    header: &VanillaHeader,
    slot: u8,
) -> Result<(), LoadFailure> {
    match mode {
        GameMode::Commercial => {
            if header.episode != 1 || !(1..=99).contains(&header.map) {
                return Err(LoadFailure::visible(format!(
                    "Save slot {} has invalid episode/map {}/{} for Doom 2",
                    slot, header.episode, header.map
                )));
            }
        }
        GameMode::Doom1 => {
            if !(1..=4).contains(&header.episode) || !(1..=9).contains(&header.map) {
                return Err(LoadFailure::visible(format!(
                    "Save slot {} has invalid episode/map {}/{} for Ultimate Doom",
                    slot, header.episode, header.map
                )));
            }
        }
    }
    Ok(())
}

/// Transactionally load slot `slot` (`0..=5`) into fresh staging state.
///
/// Live game state is not touched here; the caller swaps the returned
/// `LoadedGame` into the app only after this returns `Ok`. Any error discards
/// staging state and leaves the caller's live state and RNG untouched.
#[cfg(test)]
pub fn load_slot(
    stack: &WadStack,
    mode: GameMode,
    slot: u8,
    compat: CompatFlags,
    raw_nomonsters: bool,
    raw_fast: bool,
    raw_respawn: bool,
) -> Result<LoadedGame, LoadFailure> {
    let vanilla = GameTables::vanilla();
    load_slot_with_tables(
        stack,
        mode,
        slot,
        compat,
        &vanilla,
        raw_nomonsters,
        raw_fast,
        raw_respawn,
    )
}

/// Transactional slot load using the active (possibly DeH/BEX-patched) game
/// tables for the staging level and body.
///
/// Native v2 saves validate the stored DeH active/fingerprint identity against
/// `game_tables`; a mismatch is refused as a visible `native.session.deh`
/// failure. Legacy v1 saves decode as vanilla (`false`, `0`), so they load with
/// no DeH active and are visibly refused when DeH is active. Core-only Vanilla
/// saves carry no identity and require a matching external DeH stack.
#[cfg(test)]
pub fn load_slot_with_tables(
    stack: &WadStack,
    mode: GameMode,
    slot: u8,
    compat: CompatFlags,
    game_tables: &GameTables,
    raw_nomonsters: bool,
    raw_fast: bool,
    raw_respawn: bool,
) -> Result<LoadedGame, LoadFailure> {
    load_slot_with_tables_fast(
        stack,
        mode,
        slot,
        compat,
        game_tables,
        raw_nomonsters,
        raw_fast,
        raw_respawn,
        false,
        false,
    )
}

/// cl9 variant of [`load_slot_with_tables`]: `current_fast` mirrors Boom's
/// persistent `G_SetFastParms` static state for the tables in `game_tables`.
/// Staging tables are converted back to the base non-fast form before decode;
/// `savegame::apply_native_staging` then applies the saved game's effective
/// `fastparm || skill == sk_nightmare` state before rebuilding mobjs.
#[allow(clippy::too_many_arguments)]
pub fn load_slot_with_tables_fast(
    stack: &WadStack,
    mode: GameMode,
    slot: u8,
    compat: CompatFlags,
    game_tables: &GameTables,
    raw_nomonsters: bool,
    raw_fast: bool,
    raw_respawn: bool,
    current_fast: bool,
    force_blockmap_rebuild: bool,
) -> Result<LoadedGame, LoadFailure> {
    let Some(path) = DoomConfig::save_slot_path(slot) else {
        return Err(LoadFailure::visible(format!(
            "Invalid save slot {} (expected 0..=5)",
            slot
        )));
    };
    load_slot_from_path_with_tables_fast(
        stack,
        mode,
        slot,
        &path,
        compat,
        game_tables,
        raw_nomonsters,
        raw_fast,
        raw_respawn,
        current_fast,
        force_blockmap_rebuild,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn load_slot_from_path(
    stack: &WadStack,
    mode: GameMode,
    slot: u8,
    path: &std::path::Path,
    compat: CompatFlags,
    raw_nomonsters: bool,
    raw_fast: bool,
    raw_respawn: bool,
) -> Result<LoadedGame, LoadFailure> {
    let vanilla = GameTables::vanilla();
    load_slot_from_path_with_tables(
        stack,
        mode,
        slot,
        path,
        compat,
        &vanilla,
        raw_nomonsters,
        raw_fast,
        raw_respawn,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn load_slot_from_path_with_tables(
    stack: &WadStack,
    mode: GameMode,
    slot: u8,
    path: &std::path::Path,
    compat: CompatFlags,
    game_tables: &GameTables,
    raw_nomonsters: bool,
    raw_fast: bool,
    raw_respawn: bool,
) -> Result<LoadedGame, LoadFailure> {
    load_slot_from_path_with_tables_fast(
        stack,
        mode,
        slot,
        path,
        compat,
        game_tables,
        raw_nomonsters,
        raw_fast,
        raw_respawn,
        false,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn load_slot_from_path_with_tables_fast(
    stack: &WadStack,
    mode: GameMode,
    slot: u8,
    path: &std::path::Path,
    compat: CompatFlags,
    game_tables: &GameTables,
    raw_nomonsters: bool,
    raw_fast: bool,
    raw_respawn: bool,
    current_fast: bool,
    force_blockmap_rebuild: bool,
) -> Result<LoadedGame, LoadFailure> {
    let data = read_bounded(path, slot)?;

    // Parse/validate the 50-byte Vanilla header first so the fresh base map
    // can be selected from the header's skill/episode/map.
    let header = savegame::parse_header(&data).map_err(LoadFailure::from_save_error)?;
    validate_header_map(mode, &header, slot)?;
    if header.playeringame != [true, false, false, false] {
        return Err(LoadFailure::visible(format!(
            "Save slot {} is not single-player (playeringame must be [1,0,0,0])",
            slot
        )));
    }

    let map_name = crate::format_map_name(mode, header.episode, header.map);
    let lumps = MapLumps::load_with_options_ex(stack, &map_name, true, force_blockmap_rebuild)
        .ok_or_else(|| {
            LoadFailure::visible(format!(
                "Save slot {} references map {} which is not present in the loaded WAD stack",
                slot, map_name
            ))
        })?;

    // Fresh staging RNG/base map: live RNG is never passed or consumed.
    // For cl9, `game_tables` reflects Boom's persistent `G_SetFastParms`
    // state; normalize the staging copy back to the base form (same one-step
    // transition Boom performs when it toggles fast state off) because
    // `apply_native_staging` applies the saved game's effective fast state.
    let mut staging_tables = game_tables.clone();
    if compat.contains(CompatFlags::BOOM_BASE) && current_fast {
        FastParmsState { fast: true }.set(&mut staging_tables, false);
    }
    let mut staging_rng = DoomRng::new();
    let mut staging_level = Level::from_map_lumps_with_netgame_tables(
        &lumps,
        header.skill,
        raw_nomonsters,
        NetGameConfig::default(),
        compat,
        staging_tables,
        &mut staging_rng,
    )
    .ok_or_else(|| {
        LoadFailure::visible(format!(
            "Failed to construct base level {} for save slot {}",
            map_name, slot
        ))
    })?;
    staging_level.episode = header.episode;
    staging_level.map = header.map;
    staging_level.is_commercial = mode == GameMode::Commercial;
    if compat.contains(CompatFlags::BOOM_BASE) {
        staging_level.boom.is_shareware =
            crate::cheats::BoomGameMode::detect(stack, mode).is_shareware();
    }
    if compat.contains(CompatFlags::BOOM_BASE) {
        staging_level.fastparm = raw_fast;
    } else {
        staging_level.fastparm = raw_fast || header.skill == 4;
    }
    staging_level.respawnmonsters = raw_respawn || header.skill == 4;
    staging_level.load_texture_heights(stack);
    if compat.contains(CompatFlags::BOOM_BASE) {
        staging_level.load_boom_switches(stack, crate::boom_switch_episode(stack, mode));
    }
    if compat.contains(CompatFlags::BOOM_LOADING) {
        staging_level.load_boom_side_specials(stack);
    }

    let (sx, sy, sangle) = crate::find_player_start(&lumps, 1);
    let ss_idx = staging_level.point_in_subsector(sx, sy);
    let sec_idx = staging_level
        .subsectors
        .get(ss_idx)
        .map(|s| s.sector)
        .unwrap_or(0);
    let sec = &staging_level.sectors[sec_idx];
    let mut staging_body = PlayerBody::spawn_with_tables(
        &staging_level.tables,
        sx,
        sy,
        sec.floor_height,
        sec.ceiling_height,
        sangle,
    );
    staging_body.player_index = 0;
    staging_level.player_link(&staging_body);

    let wad_tables = VanillaWadTables::from_stack(stack).map_err(LoadFailure::from_save_error)?;

    let info = savegame::load_native_into_staging(
        &data,
        &wad_tables,
        &mut staging_level,
        &mut staging_body,
        &mut staging_rng,
    )
    .map_err(LoadFailure::from_save_error)?;

    // Post-build structural consistency pass; extension failures stay silent
    // (DeH identity mismatches were already surfaced visibly above), concrete
    // Vanilla-core staging failures are visible.
    savegame::validate_loaded_state(
        &staging_level,
        &staging_body,
        &staging_rng,
        &wad_tables,
        info.didsecret,
    )
    .map_err(|e| LoadFailure {
        silent: info.has_extension,
        message: e.to_string(),
    })?;

    // Vanilla `P_UnArchivePlayers` (`doom_og/p_saveg.c:96`) sets
    // `players[i].message = NULL` after restoring a save; never replay a stale
    // HUD/cheat message from the saved state. (The native extension validates
    // the saved message before we clear it here.)
    staging_body.message = None;

    Ok(LoadedGame {
        header: info.header,
        lumps,
        level: staging_level,
        body: staging_body,
        rng: staging_rng,
        didsecret: info.didsecret,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use doom_sim::compat::CompatLevel;
    use doom_sim::fixed::Fixed;
    use doom_sim::player::NetGameConfig;
    use doom_sim::info::StateNum;
    use doom_wad::map::MapLumps;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "vudu_save_test_{}_{}_{}_{}",
                std::process::id(),
                seq,
                nanos,
                tag
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn workspace_path(rel: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel)
    }

    fn load_stack(wad_name: &str) -> WadStack {
        let path = workspace_path(wad_name);
        let mut stack = WadStack::new();
        stack
            .add_file_bytes(wad_name, fs::read(&path).unwrap())
            .unwrap();
        stack
    }

    const ANG45: u32 = 0x2000_0000;

    fn make_state(
        stack: &WadStack,
        mode: GameMode,
        episode: u8,
        map: u8,
        skill: u8,
        compat: CompatFlags,
    ) -> (Level, PlayerBody, DoomRng) {
        let map_name = crate::format_map_name(mode, episode, map);
        let lumps = MapLumps::load(stack, &map_name).expect("map lumps");
        let mut rng = DoomRng::new();
        let mut level = Level::from_map_lumps_with_netgame(
            &lumps,
            skill,
            false,
            NetGameConfig::default(),
            compat,
            &mut rng,
        )
        .expect("base level");
        level.episode = episode;
        level.map = map;
        level.is_commercial = mode == GameMode::Commercial;
        level.fastparm = skill == 4;
        level.respawnmonsters = skill == 4;
        level.load_texture_heights(stack);

        let start = lumps
            .things
            .iter()
            .rfind(|t| t.thing_type == 1)
            .expect("player 1 start");
        let x = Fixed::from_int(start.x as i32);
        let y = Fixed::from_int(start.y as i32);
        let deg = start.angle.rem_euclid(360) as u32;
        let angle = if deg % 45 == 0 {
            ANG45.wrapping_mul(deg / 45)
        } else {
            ((deg as f64) * (4_294_967_296.0 / 360.0)).round() as u32
        };
        let ss_idx = level.point_in_subsector(x, y);
        let sec_idx = level
            .subsectors
            .get(ss_idx)
            .map(|s| s.sector)
            .unwrap_or(0);
        let floorz = level.sectors[sec_idx].floor_height;
        let ceilingz = level.sectors[sec_idx].ceiling_height;
        let mut body =
            PlayerBody::spawn_with_tables(&level.tables, x, y, floorz, ceilingz, angle);
        body.player_index = 0;
        level.player_link(&body);
        (level, body, rng)
    }

    fn header_bytes(desc: &str) -> Vec<u8> {
        let mut b = vec![0u8; 50];
        let d = desc.as_bytes();
        b[..d.len().min(23)].copy_from_slice(&d[..d.len().min(23)]);
        b[24..36].copy_from_slice(b"version 110\0");
        b[40] = 2;
        b[41] = 1;
        b[42] = 1;
        b[43] = 1;
        b[47] = 0x01;
        b[48] = 0x02;
        b[49] = 0x03;
        b
    }

    #[test]
    fn slot_paths_and_summaries_validate_headers_without_touching_slots() {
        for slot in 0..SAVE_SLOT_COUNT as u8 {
            let path = DoomConfig::save_slot_path(slot).expect("fixed slot path");
            assert_eq!(
                path.file_name().and_then(|n| n.to_str()),
                Some(format!("doomsav{}.dsg", slot).as_str())
            );
        }
        assert!(DoomConfig::save_slot_path(SAVE_SLOT_COUNT as u8).is_none());
        assert!(DoomConfig::save_slot_path(255).is_none());

        let dir = TempDir::new("summary");
        let missing = dir.path("missing.dsg");
        let missing_summary = read_slot_summary_from_path(&missing);
        assert!(!missing_summary.exists);
        assert!(!missing_summary.is_loadable());

        let valid = dir.path("valid.dsg");
        fs::write(&valid, header_bytes("TEST SLOT")).unwrap();
        let summary = read_slot_summary_from_path(&valid);
        assert!(summary.exists);
        assert!(!summary.corrupt);
        assert!(summary.is_loadable());
        assert_eq!(summary.description, "TEST SLOT");

        let short = dir.path("short.dsg");
        fs::write(&short, [0u8; 49]).unwrap();
        let summary = read_slot_summary_from_path(&short);
        assert!(summary.exists && summary.corrupt);
        assert!(!summary.is_loadable());

        let bad_version = dir.path("badver.dsg");
        let mut bad = header_bytes("OLD");
        bad[24..36].copy_from_slice(b"version 111\0");
        fs::write(&bad_version, bad).unwrap();
        let summary = read_slot_summary_from_path(&bad_version);
        assert!(summary.exists && summary.corrupt);

        let oversized = dir.path("oversized.dsg");
        let file = File::create(&oversized).unwrap();
        file.set_len(MAX_NATIVE_SAVE_SIZE as u64 + 1).unwrap();
        let summary = read_slot_summary_from_path(&oversized);
        assert!(summary.exists && summary.corrupt);
        assert!(!summary.is_loadable());
    }

    #[test]
    fn atomic_persist_failure_preserves_existing_save_and_cleans_temp() {
        let dir = TempDir::new("atomic");
        let target = dir.path("doomsav0.dsg");
        let temp = dir.path("doomsav0.dsg.tmp");
        fs::write(&target, b"OLD SAVE DATA").unwrap();

        let err = persist_atomic(&temp, b"NEW SAVE DATA", || {
            Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "injected rename failure",
            ))
        })
        .unwrap_err();
        assert!(err.to_string().contains("injected rename failure"));
        assert_eq!(fs::read(&target).unwrap(), b"OLD SAVE DATA");
        assert!(!temp.exists(), "failed atomic write must remove temp file");

        persist_atomic(&temp, b"NEW SAVE DATA", || fs::rename(&temp, &target)).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"NEW SAVE DATA");
        assert!(!temp.exists());
    }

    #[test]
    fn save_load_slot_roundtrip_and_failure_policy() {
        let stack = load_stack("doom.wad");
        let mode = GameMode::Doom1;
        let compat = CompatLevel::UltimateDoom.flags();
        let (mut level, mut body, mut rng) =
            make_state(&stack, mode, 1, 1, 3, compat);

        // Advance and mutate enough state that the round-trip is not trivial.
        let _ = rng.p_random();
        let _ = rng.p_random();
        let _ = rng.m_random();
        level.level_time = 0x0123_4567;
        level.game_time = 0x0065_4321;
        body.health = 73;
        body.cheats = 3;
        body.cards[2] = true;
        body.allmap_tics = 77;
        body.attacker_pos = Some((Fixed::from_int(12), Fixed::from_int(-34)));
        body.just_attacked = true;
        body.weapons.ps_state = StateNum::S_PISTOL2;
        body.weapons.ps_tics = 4;
        let rng_before = (rng.rnd_index(), rng.prnd_index());
        let mut mapped = vec![false; level.lines.len()];
        mapped[0] = true;

        let dir = TempDir::new("roundtrip");
        let path = dir.path("doomsav0.dsg");
        save_slot_to_path(
            &stack,
            &level,
            &body,
            &rng,
            &mapped,
            0,
            &path,
            "PHASE 7 SAVE",
            true,
        )
        .unwrap();
        let saved_bytes = fs::read(&path).unwrap();
        assert!(!saved_bytes.is_empty());
        assert!(!dir.path("doomsav0.dsg.tmp").exists());

        let summary = read_slot_summary_from_path(&path);
        assert!(summary.is_loadable());
        assert_eq!(summary.description, "PHASE 7 SAVE");

        let loaded = load_slot_from_path(
            &stack,
            mode,
            0,
            &path,
            compat,
            false,
            false,
            false,
        )
        .unwrap();
        assert_eq!(loaded.header.description_string(), "PHASE 7 SAVE");
        assert!(loaded.didsecret);
        assert_eq!(loaded.level.level_time, 0x0123_4567);
        assert_eq!(loaded.level.game_time, 0x0065_4321);
        assert_eq!(loaded.body.health, 73);
        assert_eq!(loaded.body.cheats, 3);
        assert!(loaded.body.cards[2]);
        assert_eq!(loaded.body.allmap_tics, 77);
        assert_eq!(
            loaded.body.attacker_pos,
            Some((Fixed::from_int(12), Fixed::from_int(-34)))
        );
        assert!(loaded.body.just_attacked);
        assert_eq!(loaded.body.weapons.ps_state, StateNum::S_PISTOL2);
        assert_eq!(
            (loaded.rng.rnd_index(), loaded.rng.prnd_index()),
            rng_before
        );
        assert_ne!(loaded.level.lines[0].flags & ML_MAPPED, 0);
        let reencoded = savegame::encode_native_save(
            &loaded.level,
            &loaded.body,
            &loaded.rng,
            &VanillaWadTables::from_stack(&stack).unwrap(),
            "PHASE 7 SAVE",
            loaded.didsecret,
        )
        .unwrap();
        assert_eq!(reencoded, saved_bytes);

        // Serialization/description failure leaves an existing target untouched.
        let bad_target = dir.path("doomsav1.dsg");
        fs::write(&bad_target, b"KEEP ME").unwrap();
        let failure = save_slot_to_path(
            &stack,
            &level,
            &body,
            &rng,
            &mapped,
            1,
            &bad_target,
            "BAD\nDESC",
            false,
        )
        .unwrap_err();
        assert!(failure.message.contains("description"));
        assert_eq!(fs::read(&bad_target).unwrap(), b"KEEP ME");
        assert!(!dir.path("doomsav1.dsg.tmp").exists());

        // Public slot API enforces fixed slot bounds before touching files.
        let invalid = save_slot(&stack, &level, &body, &rng, &mapped, 6, "BAD SLOT", false)
            .unwrap_err();
        assert!(invalid.message.contains("Invalid save slot 6"));
        let invalid_load = load_slot(&stack, mode, 6, compat, false, false, false)
            .err()
            .expect("slot 6 must be rejected");
        assert!(!invalid_load.silent);
        assert!(invalid_load.message.contains("Invalid save slot 6"));

        // Wrong complevel -> silent native refusal.
        let wrong_compat = load_slot_from_path(
            &stack,
            mode,
            0,
            &path,
            CompatLevel::Doom2.flags(),
            false,
            false,
            false,
        )
        .err()
        .expect("compat mismatch must be rejected");
        assert!(wrong_compat.silent);
        assert!(wrong_compat.message.contains("native.session.compat"));

        // Same map but different WAD stack -> silent WAD identity refusal.
        let mut wrong_wad_stack = stack.clone();
        wrong_wad_stack.add_single_lump("ZZTESTLUMP", vec![1, 2, 3]);
        let wrong_wad = load_slot_from_path(
            &wrong_wad_stack,
            mode,
            0,
            &path,
            compat,
            false,
            false,
            false,
        )
        .err()
        .expect("WAD mismatch must be rejected");
        assert!(wrong_wad.silent);
        assert!(wrong_wad.message.contains("native.session.wad"));

        // Corrupt extension checksum -> silent refusal.
        let corrupt = dir.path("corrupt.dsg");
        let mut corrupt_bytes = saved_bytes.clone();
        *corrupt_bytes.last_mut().unwrap() ^= 0x40;
        fs::write(&corrupt, &corrupt_bytes).unwrap();
        let failure = load_slot_from_path(
            &stack,
            mode,
            0,
            &corrupt,
            compat,
            false,
            false,
            false,
        )
        .err()
        .expect("checksum mismatch must be rejected");
        assert!(failure.silent);
        assert!(failure.message.contains("native.checksum"));

        // Truncated header is a visible core failure.
        let truncated = dir.path("truncated.dsg");
        fs::write(&truncated, &saved_bytes[..10]).unwrap();
        let failure = load_slot_from_path(
            &stack,
            mode,
            0,
            &truncated,
            compat,
            false,
            false,
            false,
        )
        .err()
        .expect("truncated save must be rejected");
        assert!(!failure.silent);
        assert!(failure.message.contains("header"));

        // Oversized file is rejected by the bounded reader.
        let oversized = dir.path("oversized.dsg");
        let file = File::create(&oversized).unwrap();
        file.set_len(MAX_NATIVE_SAVE_SIZE as u64 + 1).unwrap();
        let failure = load_slot_from_path(
            &stack,
            mode,
            0,
            &oversized,
            compat,
            false,
            false,
            false,
        )
        .err()
        .expect("oversized save must be rejected");
        assert!(!failure.silent);
        assert!(failure.message.contains("maximum save size"));
    }

    #[test]
    fn cheat_state_saves_and_loads_with_message_reset() {
        let stack = load_stack("doom2.wad");
        let mode = GameMode::Commercial;
        let compat = CompatLevel::Doom2.flags();
        let (level, mut body, rng) = make_state(&stack, mode, 1, 1, 2, compat);
        let combined = doom_sim::cheats::CF_GODMODE | doom_sim::cheats::CF_NOCLIP;
        body.cheats = combined;
        body.message = Some(doom_sim::player::MessageKey::CheatGodOn);
        body.invulnerability_tics = 123;
        body.allmap_tics = 1;
        body.armorpoints = 200;
        body.armortype = 2;

        let dir = TempDir::new("cheat-roundtrip");
        let path = dir.path("doomsav0.dsg");
        let mapped = vec![false; level.lines.len()];
        save_slot_to_path(
            &stack,
            &level,
            &body,
            &rng,
            &mapped,
            0,
            &path,
            "CHEAT SAVE",
            false,
        )
        .expect("save with active cheat state and static cheat message");
        let loaded = load_slot_from_path(
            &stack,
            mode,
            0,
            &path,
            compat,
            false,
            false,
            false,
        )
        .expect("load cheat save");

        assert_eq!(loaded.body.cheats, combined);
        assert!(doom_sim::cheats::player_immune_to_damage(&loaded.body, 50));
        assert!(doom_sim::cheats::player_noclip(&loaded.body));
        assert_eq!(loaded.body.invulnerability_tics, 123);
        assert_eq!(loaded.body.allmap_tics, 1);
        assert_eq!(loaded.body.armorpoints, 200);
        assert_eq!(loaded.body.armortype, 2);
        // Vanilla `P_UnArchivePlayers` clears message on load.
        assert_eq!(loaded.body.message, None);
    }

    #[test]
    fn deh_identity_mismatch_is_visible_and_matching_stack_loads() {
        let stack = load_stack("doom.wad");
        let mode = GameMode::Doom1;
        let compat = CompatLevel::UltimateDoom.flags();
        let (mut level, body, rng) = make_state(&stack, mode, 1, 1, 3, compat);
        let mut active_tables = GameTables::vanilla();
        active_tables.deh_active = true;
        active_tables.deh_fingerprint = 0xA1B2_C3D4_E5F6_0718;
        level.tables = active_tables.clone();
        let dir = TempDir::new("deh-identity");
        let active_path = dir.path("active.dsg");
        let mapped = vec![false; level.lines.len()];
        save_slot_to_path(
            &stack,
            &level,
            &body,
            &rng,
            &mapped,
            0,
            &active_path,
            "ACTIVE DEH",
            false,
        )
        .expect("save active DeH identity");

        let loaded = load_slot_from_path_with_tables(
            &stack,
            mode,
            0,
            &active_path,
            compat,
            &active_tables,
            false,
            false,
            false,
        )
        .expect("matching DeH stack loads");
        assert!(loaded.level.tables.deh_active);
        assert_eq!(
            loaded.level.tables.deh_fingerprint,
            active_tables.deh_fingerprint
        );

        let failure = load_slot_from_path(
            &stack,
            mode,
            0,
            &active_path,
            compat,
            false,
            false,
            false,
        )
        .err()
        .expect("vanilla stack must mismatch active DeH save");
        assert!(!failure.silent);
        assert!(failure.message.contains("native.session.deh"));

        let mut other_tables = active_tables.clone();
        other_tables.deh_fingerprint ^= 1;
        let failure = load_slot_from_path_with_tables(
            &stack,
            mode,
            0,
            &active_path,
            compat,
            &other_tables,
            false,
            false,
            false,
        )
        .err()
        .expect("different DeH stack must mismatch");
        assert!(!failure.silent);
        assert!(failure.message.contains("native.session.deh"));

        // A no-DeH save is refused when a DeH stack is active.
        let vanilla_path = dir.path("vanilla.dsg");
        let (vanilla_level, body, rng) = make_state(&stack, mode, 1, 1, 3, compat);
        save_slot_to_path(
            &stack,
            &vanilla_level,
            &body,
            &rng,
            &mapped,
            1,
            &vanilla_path,
            "NO DEH",
            false,
        )
        .expect("save vanilla identity");
        let failure = load_slot_from_path_with_tables(
            &stack,
            mode,
            1,
            &vanilla_path,
            compat,
            &active_tables,
            false,
            false,
            false,
        )
        .err()
        .expect("active DeH stack must mismatch no-DeH save");
        assert!(!failure.silent);
        assert!(failure.message.contains("native.session.deh"));
    }

    #[test]
    fn slot_load_rejects_multiplayer_and_invalid_map_headers() {
        let dir = TempDir::new("header-policy");
        let stack = WadStack::new();

        let mut multiplayer = header_bytes("TWO PLAYERS");
        multiplayer[44] = 1;
        let path = dir.path("multi.dsg");
        fs::write(&path, multiplayer).unwrap();
        let failure = load_slot_from_path(
            &stack,
            GameMode::Doom1,
            0,
            &path,
            CompatFlags::EMPTY,
            false,
            false,
            false,
        )
        .err()
        .expect("multiplayer header must be rejected");
        assert!(!failure.silent);
        assert!(failure.message.contains("not single-player"));

        let mut bad_map = header_bytes("BAD MAP");
        bad_map[41] = 2;
        let path = dir.path("badmap.dsg");
        fs::write(&path, bad_map).unwrap();
        let failure = load_slot_from_path(
            &stack,
            GameMode::Commercial,
            0,
            &path,
            CompatFlags::EMPTY,
            false,
            false,
            false,
        )
        .err()
        .expect("Doom 2 episode mismatch must be rejected");
        assert!(!failure.silent);
        assert!(failure.message.contains("invalid episode/map"));
    }
}
