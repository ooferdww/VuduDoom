//! Pure DeHackEd/BEX parser and patch state.
//!
//! This module never touches the filesystem or platform layer: callers supply
//! the patch bytes (WAD lump or `-deh` file contents) and, for file sources,
//! an [`DehIncludeResolver`] callback. The parser mirrors DSDA-Doom's
//! `prboom2/src/d_deh.c` line/block quirks while bounds-checking all indices;
//! extended `Thing`/`Frame` records can be kept in side tables for DSDA/cl9.
//!
//! Parser state is persistent across sources (`DehState`), while gameplay
//! table mutations live in [`GameTables`]. With no source applied, neither is
//! modified, preserving the zero-DeH vanilla baseline.

mod parser;
mod strings;
mod tables;

use crate::game_tables::GameTables;
use crate::info::{NUMSPRITES, SPRNAMES};
use crate::sound::SfxId;

pub use parser::DehApplyReport;

use strings::DEH_STRING_DEFAULTS;
use tables::{
    NUM_MUSIC_NAMES, NUM_SFX_NAMES, MUSIC_ORIGINAL_NAMES, SFX_ORIGINAL_NAMES,
};

/// Origin of a DeH/BEX byte buffer. WAD lumps intentionally disallow `INCLUDE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DehSourceKind {
    /// Real `.deh`/`.bex` file supplied by the host (resolved from `-deh` or
    /// an `INCLUDE` directive). May include other files if a resolver is
    /// supplied and `include_files` is enabled.
    File,
    /// A `DEHACKED` lump from an IWAD/PWAD. Includes are always rejected.
    Lump,
}

/// One patch source handed to [`DehState::apply_source`].
#[derive(Debug, Clone, Copy)]
pub struct DehSource<'a> {
    /// Stable diagnostic/cycle-detection identifier (for example a path or
    /// `"IWAD:DEHACKED"`). The resolver should use the same kind of ID for
    /// included files.
    pub id: &'a str,
    pub kind: DehSourceKind,
    pub data: &'a [u8],
}

impl<'a> DehSource<'a> {
    pub fn file(id: &'a str, data: &'a [u8]) -> Self {
        Self {
            id,
            kind: DehSourceKind::File,
            data,
        }
    }

    pub fn lump(id: &'a str, data: &'a [u8]) -> Self {
        Self {
            id,
            kind: DehSourceKind::Lump,
            data,
        }
    }
}

/// Source metadata passed to the include resolver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DehSourceInfo<'a> {
    pub id: &'a str,
    pub kind: DehSourceKind,
}

/// An included file returned by a host-provided resolver. The parser does not
/// restrict `data` to UTF-8; `id` is used for diagnostics, fingerprinting, and
/// active-include cycle detection.
#[derive(Debug, Clone)]
pub struct DehIncludeFile {
    pub id: String,
    pub data: Vec<u8>,
}

/// Host callback resolving `INCLUDE` paths relative to the including file.
pub trait DehIncludeResolver {
    fn resolve(
        &mut self,
        from: &DehSourceInfo<'_>,
        requested_path: &[u8],
    ) -> Option<DehIncludeFile>;
}

/// Parser behavior options, decided by the application loader from compat
/// level/flags. `key_case_sensitive` and `boom_bit_delimiters` mirror DSDA's
/// `PC_BOOM_DEH_PARSER` behavior without referencing compat levels in `doom_sim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DehParserOptions {
    /// Use exact key comparison (`strcmp`) instead of ASCII case-insensitive
    /// (`strcasecmp`) for normal block field keys (`deh_strcasecmp`).
    pub key_case_sensitive: bool,
    /// Use only `+` as the `Bits` mnemonic delimiter instead of DSDA's
    /// default `",+| \t\x0c\r"` set.
    pub boom_bit_delimiters: bool,
    /// Accept Boom's 32-bit mobj flag bit (`MF_TRANSLUCENT`, bit 31) in
    /// `Thing Bits` lines. Kept off for vanilla DeH parsing.
    pub boom_mobj_flags: bool,
    /// Accept DSDA extended `Thing`/`Frame` records beyond the fixed
    /// `NUMMOBJTYPES`/`NUMSTATES` tables and store them as side metadata.
    pub extended_tables: bool,
    /// Apply `Cheat 0` plaintext replacements unless `false` (`-nocheats`).
    pub apply_cheats: bool,
    /// Permit `INCLUDE` from `DehSourceKind::File` sources when a resolver is
    /// available. WAD lump sources never include files regardless.
    pub include_files: bool,
    /// Maximum nested `INCLUDE` depth (top-level source is depth 0).
    pub max_include_depth: usize,
}

impl Default for DehParserOptions {
    fn default() -> Self {
        Self {
            key_case_sensitive: false,
            boom_bit_delimiters: false,
            boom_mobj_flags: false,
            extended_tables: false,
            apply_cheats: true,
            include_files: true,
            max_include_depth: 16,
        }
    }
}

impl DehParserOptions {
    pub fn vanilla() -> Self {
        Self::default()
    }
}

/// Severity for parser diagnostics. Parsing continues after both warnings and
/// recoverable errors unless DSDA's own handler aborts a malformed block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DehDiagnosticSeverity {
    Warning,
    Error,
}

/// One parser diagnostic tied to a source and approximate line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DehDiagnostic {
    pub source_id: String,
    pub line: usize,
    pub severity: DehDiagnosticSeverity,
    pub message: String,
}

/// A BEX/DeH string registry entry. `original` is the immutable snapshot used
/// by old-style `Text` lookup; `current` is mutable through `Text`/`[STRINGS]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DehStringEntry {
    pub key: &'static str,
    pub original: Vec<u8>,
    pub current: Vec<u8>,
}

/// One legacy old-style `Text` replacement whose original string is not in
/// Vudu's BEX key registry (for example startup/copyright banners, DOS CLI
/// messages, or new-style arbitrary `DEH_String` substitutions). Keeping the
/// replacement preserves Chocolate-compatible DeH behavior instead of
/// rejecting valid patches just because Vudu does not display that string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DehTextReplacement {
    pub original: Vec<u8>,
    pub current: Vec<u8>,
}

/// Vudu cheat-sequence target named by the DeH `Cheat` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DehCheatTarget {
    Mus,
    Choppers,
    God,
    /// Vudu `CheatKind::Ammo` / `idkfa` (DeH name `"Ammo & Keys"`).
    Ammo,
    /// Vudu `CheatKind::AmmoNoKey` / `idfa` (DeH name `"Ammo"`).
    AmmoNoKey,
    NoClip,
    CommercialNoClip,
    Powerup(usize),
    Clev,
    MyPos,
    MapCheat,
}

/// One parsed `Cheat 0` replacement. `sequence` is the plaintext value after
/// 0xFF truncation and leading-space stripping. `applied` records whether
/// `DehParserOptions::apply_cheats` allowed applying it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DehCheatPatch {
    pub target: DehCheatTarget,
    pub deh_name: String,
    pub sequence: Vec<u8>,
    pub applied: bool,
}

/// Persistent DeH/BEX state shared across all loaded sources.
#[derive(Debug, Clone)]
pub struct DehState {
    /// BEX/old-style string registry in `deh_strlookup[]` order.
    pub strings: Vec<DehStringEntry>,
    /// Legacy old-style `Text` replacements for strings outside the BEX
    /// registry, updated case-insensitively in patch order.
    pub legacy_text: Vec<DehTextReplacement>,
    /// Original/current sprite names (vanilla 0..137 plus Boom `SPR_TNT1`).
    pub sprite_original: [[u8; 4]; NUMSPRITES],
    pub sprite_current: [[u8; 4]; NUMSPRITES],
    /// Per-sprite one-time edit flags used by legacy `Text 4 4` lookup.
    pub sprite_text_edited: [bool; NUMSPRITES],
    /// Sound names (index 0 = `SfxId::None`) without DSDA's internal `ds`
    /// prefix, in `SfxId` order.
    pub sfx_original: Vec<Vec<u8>>,
    pub sfx_current: Vec<Vec<u8>>,
    /// Per-sound one-time edit flags used by legacy `Text` lookup.
    pub sfx_text_edited: Vec<bool>,
    /// `Sound n` `Value` (priority) and `Zero 2` (pitch) overrides. `None`
    /// means the host's vanilla metadata value is unchanged.
    pub sfx_priority_override: Vec<Option<i32>>,
    pub sfx_pitch_override: Vec<Option<i32>>,
    /// Music names (index 0 = none, 1..67 = Doom music) in `MusicId` order.
    pub music_original: Vec<Vec<u8>>,
    pub music_current: Vec<Vec<u8>>,
    /// Per-music one-time edit flags used by legacy `Text` lookup.
    pub music_text_edited: Vec<bool>,
    /// Parsed `Cheat 0` mutations in load order.
    pub cheat_patches: Vec<DehCheatPatch>,
    /// DSDA `deh_pars` flag: at least one valid `[PARS]` entry was applied.
    pub pars_modified: bool,
    /// All diagnostics accumulated across sources.
    pub diagnostics: Vec<DehDiagnostic>,
    /// Deterministic FNV-1a fingerprint of the applied source/include stack
    /// (0 means no source has been applied).
    pub fingerprint: u64,
    /// Number of sources processed, including nested includes.
    pub sources_processed: usize,
    sfx_names_modified: bool,
    music_names_modified: bool,
}

impl Default for DehState {
    fn default() -> Self {
        Self::new()
    }
}

impl DehState {
    pub fn new() -> Self {
        let strings = DEH_STRING_DEFAULTS
            .iter()
            .map(|&(key, value)| {
                let bytes = value.as_bytes().to_vec();
                DehStringEntry {
                    key,
                    original: bytes.clone(),
                    current: bytes,
                }
            })
            .collect();

        let sfx_original: Vec<Vec<u8>> = SFX_ORIGINAL_NAMES
            .iter()
            .map(|name| name.as_bytes().to_vec())
            .collect();
        let sfx_current = sfx_original.clone();

        let music_original: Vec<Vec<u8>> = MUSIC_ORIGINAL_NAMES
            .iter()
            .map(|name| name.as_bytes().to_vec())
            .collect();
        let music_current = music_original.clone();

        debug_assert_eq!(sfx_original.len(), NUM_SFX_NAMES);
        debug_assert_eq!(music_original.len(), NUM_MUSIC_NAMES);

        Self {
            strings,
            legacy_text: Vec::new(),
            sprite_original: SPRNAMES,
            sprite_current: SPRNAMES,
            sprite_text_edited: [false; NUMSPRITES],
            sfx_original,
            sfx_current,
            sfx_text_edited: vec![false; NUM_SFX_NAMES],
            sfx_priority_override: vec![None; NUM_SFX_NAMES],
            sfx_pitch_override: vec![None; NUM_SFX_NAMES],
            music_original,
            music_current,
            music_text_edited: vec![false; NUM_MUSIC_NAMES],
            cheat_patches: Vec::new(),
            pars_modified: false,
            diagnostics: Vec::new(),
            fingerprint: 0,
            sources_processed: 0,
            sfx_names_modified: false,
            music_names_modified: false,
        }
    }

    /// Apply one patch source (plus any resolved `INCLUDE` files) to `tables`.
    ///
    /// A resolver is only needed for file sources containing `INCLUDE`; pass
    /// `None` for WAD lumps or standalone patches without includes.
    pub fn apply_source(
        &mut self,
        tables: &mut GameTables,
        source: DehSource<'_>,
        resolver: Option<&mut dyn DehIncludeResolver>,
        options: &DehParserOptions,
    ) -> DehApplyReport {
        parser::Parser::new(self, tables, resolver, options).apply(source)
    }

    pub fn is_active(&self) -> bool {
        self.sources_processed > 0
    }

    pub fn string_entry_by_key(&self, key: &[u8]) -> Option<&DehStringEntry> {
        self.strings.iter().find(|entry| {
            entry.key.len() == key.len() && entry.key.as_bytes().eq_ignore_ascii_case(key)
        })
    }

    pub fn string_entry_by_original(&self, original: &[u8]) -> Option<&DehStringEntry> {
        self.strings
            .iter()
            .find(|entry| tables::ascii_equals_ci(&entry.original, original))
    }

    /// Current replacement for a legacy old-style `Text` string that is not
    /// part of the BEX key registry.
    pub fn legacy_text_current(&self, original: &[u8]) -> Option<&[u8]> {
        self.legacy_text
            .iter()
            .find(|entry| tables::ascii_equals_ci(&entry.original, original))
            .map(|entry| entry.current.as_slice())
    }

    pub fn current_string(&self, key: &[u8]) -> Option<&[u8]> {
        self.string_entry_by_key(key).map(|entry| entry.current.as_slice())
    }

    /// Vanilla English default for a BEX lookup key, if the key is known.
    pub fn default_string(key: &str) -> Option<&'static str> {
        DEH_STRING_DEFAULTS
            .iter()
            .find(|&&(candidate, _)| candidate.eq_ignore_ascii_case(key))
            .map(|&(_, value)| value)
    }

    /// Resolve a BEX string key to display text. The current (possibly DeH
    /// patched) value is treated as a C string (up to the first NUL) and
    /// decoded lossily; unknown keys return an empty string.
    pub fn string_text(&self, key: &str) -> String {
        let bytes = self.string_c_bytes(key);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Raw current C-string bytes for a BEX key (up to the first NUL), falling
    /// back to the vanilla default. Used where byte length matters (finale
    /// typewriter timing) or text is not valid UTF-8.
    pub fn string_c_bytes(&self, key: &str) -> Vec<u8> {
        if let Some(bytes) = self.current_string(key.as_bytes()) {
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            return bytes[..end].to_vec();
        }
        Self::default_string(key).unwrap_or("").as_bytes().to_vec()
    }

    /// Resolve a sim `PlayerBody::message` key to its current display text.
    pub fn message_text(&self, key: crate::player::MessageKey) -> String {
        self.string_text(key.deh_key())
    }

    pub fn sfx_name(&self, index: usize) -> Option<&[u8]> {
        self.sfx_current.get(index).map(Vec::as_slice)
    }

    pub fn original_sfx_name(&self, index: usize) -> Option<&[u8]> {
        self.sfx_original.get(index).map(Vec::as_slice)
    }

    pub fn sfx_priority(&self, index: usize) -> Option<i32> {
        self.sfx_priority_override.get(index).copied().flatten()
    }

    pub fn sfx_pitch(&self, index: usize) -> Option<i32> {
        self.sfx_pitch_override.get(index).copied().flatten()
    }

    pub fn music_name(&self, index: usize) -> Option<&[u8]> {
        self.music_current.get(index).map(Vec::as_slice)
    }

    pub fn original_music_name(&self, index: usize) -> Option<&[u8]> {
        self.music_original.get(index).map(Vec::as_slice)
    }

    pub fn sprite_name(&self, index: usize) -> Option<[u8; 4]> {
        self.sprite_current.get(index).copied()
    }

    pub fn sound_index(index: u32) -> Option<SfxId> {
        tables::sfx_from_index(index)
    }

    pub(crate) fn mark_sfx_names_modified(&mut self) {
        self.sfx_names_modified = true;
    }

    pub(crate) fn mark_music_names_modified(&mut self) {
        self.music_names_modified = true;
    }

    pub(crate) fn sfx_names_modified(&self) -> bool {
        self.sfx_names_modified
    }

    pub(crate) fn music_names_modified(&self) -> bool {
        self.music_names_modified
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_tables::GameTables;
    use crate::player::MessageKey;

    #[test]
    fn message_keys_resolve_through_string_registry_and_deh_patch() {
        let mut state = DehState::new();
        for id in 0..MessageKey::COUNT {
            let key = MessageKey::from_wire(id).expect("wire id must map to a message key");
            assert_eq!(state.message_text(key), key.default_text());
            assert_eq!(state.string_text(key.deh_key()), key.default_text());
        }

        // Defaults for presentation strings that are not MessageKeys.
        assert_eq!(state.string_text("PRESSKEY"), "press a key.");
        assert_eq!(state.string_text("SAVEDEAD"), "you can't save if you aren't playing!\n\npress a key.");
        assert_eq!(state.string_text("EMPTYSTRING"), "empty slot");
        assert_eq!(state.string_text("AMSTR_MARKEDSPOT"), "Marked Spot");

        let mut tables = GameTables::vanilla();
        let source = b"[STRINGS]\nSTSTR_DQDON = Custom god\nE1TEXT = Custom finale\nGOTARMOR = Picked up custom armor\\nline2\n";
        state.apply_source(
            &mut tables,
            DehSource::file("strings.deh", source),
            None,
            &DehParserOptions::vanilla(),
        );
        assert_eq!(state.message_text(MessageKey::CheatGodOn), "Custom god");
        assert_eq!(state.string_text("E1TEXT"), "Custom finale");
        assert_eq!(
            state.string_c_bytes("GOTARMOR"),
            b"Picked up custom armor\nline2"
        );
        assert_eq!(
            state.message_text(MessageKey::Armor),
            "Picked up custom armor\nline2"
        );

        // C-string truncation at the first NUL for display/timing helpers.
        let entry = state
            .strings
            .iter_mut()
            .find(|entry| entry.key == "AMSTR_GRIDON")
            .expect("known BEX key");
        entry.current = b"Grid\0hidden".to_vec();
        assert_eq!(state.string_c_bytes("AMSTR_GRIDON"), b"Grid");
        assert_eq!(state.string_text("AMSTR_GRIDON"), "Grid");
        assert_eq!(state.string_text("NOT_A_DEH_KEY"), "");
    }

    #[test]
    fn name_tables_and_sound_overrides_use_deh_state_and_game_tables() {
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let source = b"[SPRITES]\nTROO = ENEM\n\n[SOUNDS]\npistol = newgun\n\n[MUSIC]\ne1m1 = newmus\n\nSound 1\nValue = 90\nZero 2 = 160\n";
        state.apply_source(
            &mut tables,
            DehSource::file("names.deh", source),
            None,
            &DehParserOptions::vanilla(),
        );
        assert_eq!(state.sprite_name(0), Some(*b"ENEM"));
        assert_eq!(tables.sprnames[0], *b"ENEM");
        assert_eq!(state.sfx_name(1), Some(b"newgun".as_slice()));
        assert_eq!(tables.sfx_names[1], b"newgun".to_vec());
        assert_eq!(state.music_name(1), Some(b"newmus".as_slice()));
        assert_eq!(tables.music_names[1], b"newmus".to_vec());
        assert_eq!(state.sfx_priority(1), Some(90));
        assert_eq!(state.sfx_pitch(1), Some(160));
        assert_eq!(state.sfx_priority(2), None);
        assert_eq!(state.sfx_pitch(2), None);
    }
}
