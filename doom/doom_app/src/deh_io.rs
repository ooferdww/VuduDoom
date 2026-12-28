//! App-side DeHackEd/BEX loading and CLI policy.
//!
//! `doom_sim::deh` is pure (bytes + include resolver callback); this module is
//! the host boundary that reads `-deh` files, resolves relative `INCLUDE`
//! paths, enumerates WAD `DEHACKED` lumps, and records diagnostics.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use doom_sim::compat::CompatLevel;
use doom_sim::deh::{
    DehIncludeFile, DehIncludeResolver, DehParserOptions, DehSource, DehSourceInfo,
    DehSourceKind, DehState,
};
use doom_sim::game_tables::GameTables;
use doom_wad::stack::{LumpSourceKind, WadStack};

pub struct DehLoadOptions<'a> {
    /// Explicit `-deh <path>` files in command-line order.
    pub deh_files: &'a [String],
    /// `false` for `-nodeh` (skips WAD `DEHACKED` lumps only; explicit `-deh`
    /// files still load, matching DSDA).
    pub load_wad_lumps: bool,
    /// `false` for `-nocheats` (does not apply DeH `Cheat 0` plaintext edits).
    pub apply_cheats: bool,
    pub compat_level: CompatLevel,
}

pub struct DehLoadResult {
    pub state: DehState,
    pub tables: GameTables,
}

/// True for `.deh`/`.bex` paths (case-insensitive), which `-file` rejects so
/// they are not silently turned into single-lump WAD entries.
pub fn is_deh_or_bex_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("deh") || ext.eq_ignore_ascii_case("bex")
        })
}

/// Map compat selection to parser behavior. Boom/cl9 accepts Boom's 32-bit
/// mobj flag bits and DSDA extended `Thing`/`Frame` records while keeping the
/// default DEH key comparison and `Bits` delimiter behavior; the optional
/// forced Boom-parser mode is not enabled by the compatibility level alone.
pub fn parser_options(compat_level: CompatLevel, apply_cheats: bool) -> DehParserOptions {
    let mut options = DehParserOptions::vanilla();
    options.apply_cheats = apply_cheats;
    if compat_level == CompatLevel::Boom {
        options.boom_mobj_flags = true;
        options.extended_tables = true;
    }
    options
}

fn path_id(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(stripped) => stripped.to_string(),
        None => text.into_owned(),
    }
}

struct FileIncludeResolver {
    paths: HashMap<String, PathBuf>,
}

impl FileIncludeResolver {
    fn new() -> Self {
        Self {
            paths: HashMap::new(),
        }
    }

    fn register(&mut self, id: String, path: PathBuf) {
        self.paths.insert(id, path);
    }
}

impl DehIncludeResolver for FileIncludeResolver {
    fn resolve(
        &mut self,
        from: &DehSourceInfo<'_>,
        requested_path: &[u8],
    ) -> Option<DehIncludeFile> {
        if from.kind != DehSourceKind::File {
            return None;
        }
        let from_path = self
            .paths
            .get(from.id)
            .cloned()
            .unwrap_or_else(|| PathBuf::from(from.id));
        let parent = from_path.parent().unwrap_or_else(|| Path::new("."));
        let requested = String::from_utf8_lossy(requested_path);
        let joined = parent.join(requested.as_ref());
        let canonical = fs::canonicalize(&joined).ok()?;
        if !canonical.is_file() {
            return None;
        }
        let data = fs::read(&canonical).ok()?;
        let id = path_id(&canonical);
        self.paths.insert(id.clone(), canonical);
        Some(DehIncludeFile { id, data })
    }
}

/// Load DeH/BEX patches in the agreed DSDA-parity order:
/// IWAD `DEHACKED` lumps -> PWAD/other `DEHACKED` lumps -> `-deh` files.
/// Empty `DEHACKED` lumps are skipped. Explicit `-deh` files are required to
/// exist; missing `INCLUDE` targets emit a parser diagnostic and continue.
pub fn load_deh(stack: &WadStack, config: &DehLoadOptions<'_>) -> Result<DehLoadResult, String> {
    let mut state = DehState::new();
    let mut tables = if config.compat_level == CompatLevel::Boom {
        GameTables::boom()
    } else {
        GameTables::vanilla()
    };
    let options = parser_options(config.compat_level, config.apply_cheats);
    let mut resolver = FileIncludeResolver::new();

    if config.load_wad_lumps {
        let lumps = stack.lumps_named("DEHACKED");
        // First IWAD lumps, then PWAD + standalone-lump sources, preserving
        // directory/stack order inside each phase.
        for iwad_phase in [true, false] {
            for &(idx, kind) in &lumps {
                if (kind == LumpSourceKind::Iwad) != iwad_phase {
                    continue;
                }
                let Some(data) = stack.lump_data(idx) else {
                    continue;
                };
                if data.is_empty() {
                    continue;
                }
                let label = match kind {
                    LumpSourceKind::Iwad => "IWAD",
                    LumpSourceKind::Pwad => "PWAD",
                    LumpSourceKind::SingleLump => "SINGLE",
                };
                let id = format!("{}:DEHACKED[{}]", label, idx);
                let _ = state.apply_source(
                    &mut tables,
                    DehSource::lump(&id, data),
                    None,
                    &options,
                );
            }
        }
    }

    for file in config.deh_files {
        let canonical = fs::canonicalize(file)
            .map_err(|e| format!("DeH file '{}' not found or unreadable: {}", file, e))?;
        if !canonical.is_file() {
            return Err(format!("DeH path '{}' is not a file", file));
        }
        let data = fs::read(&canonical)
            .map_err(|e| format!("Failed to read DeH file '{}': {}", file, e))?;
        let id = path_id(&canonical);
        resolver.register(id.clone(), canonical);
        let resolver_ref: &mut dyn DehIncludeResolver = &mut resolver;
        let _ = state.apply_source(
            &mut tables,
            DehSource::file(&id, &data),
            Some(resolver_ref),
            &options,
        );
    }

    Ok(DehLoadResult { state, tables })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deh_extensions_are_detected_case_insensitively() {
        assert!(is_deh_or_bex_path("patch.deh"));
        assert!(is_deh_or_bex_path(r"C:\mods\PATCH.BEX"));
        assert!(!is_deh_or_bex_path("patch.wad"));
        assert!(!is_deh_or_bex_path("deh"));
        assert!(!is_deh_or_bex_path("patch.deh.bak"));
    }

    #[test]
    fn parser_options_follow_compat_level_and_nocheats() {
        let boom = parser_options(CompatLevel::Boom, true);
        assert!(!boom.key_case_sensitive);
        assert!(!boom.boom_bit_delimiters);
        assert!(boom.boom_mobj_flags);
        assert!(boom.extended_tables);
        assert!(boom.apply_cheats);

        for level in [
            CompatLevel::Doom2,
            CompatLevel::UltimateDoom,
            CompatLevel::FinalDoom,
            CompatLevel::Mbf,
            CompatLevel::Mbf21,
            CompatLevel::Vudu,
        ] {
            let options = parser_options(level, false);
            assert!(!options.key_case_sensitive);
            assert!(!options.boom_bit_delimiters);
            assert!(!options.boom_mobj_flags);
            assert!(!options.extended_tables);
            assert!(!options.apply_cheats);
        }
    }

    #[test]
    fn boom_parser_options_preserve_first_bits_mnemonic() {
        use doom_sim::info::{
            MobjType, MF_COUNTKILL, MF_FLOAT, MF_NOGRAVITY, MF_SHOOTABLE, MF_SOLID,
        };
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"Thing 25\nBits = SOLID+SHOOTABLE+NOGRAVITY+FLOAT+COUNTKILL\n";
        let _ = state.apply_source(
            &mut tables,
            DehSource::file("boom_bits.deh", data),
            None,
            &parser_options(CompatLevel::Boom, true),
        );
        assert_eq!(
            tables.mobjinfo[MobjType::MT_KEEN as usize].flags,
            MF_SOLID | MF_SHOOTABLE | MF_NOGRAVITY | MF_FLOAT | MF_COUNTKILL
        );
    }
}
