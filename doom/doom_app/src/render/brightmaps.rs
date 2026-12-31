//! Nugget-compatible `BRGHTMPS` brightmap parser and lookup set.
//!
//! Brightmaps are pure render data: they map source palette indices of a
//! texture/flat/sprite/state to "bright" (unshaded colormap row 0). The parser
//! mirrors `nuggetdoom/src/r_bmaps.c` + `m_scanner.c` syntax:
//!
//! ```text
//! BRIGHTMAP NOTGRAY 220-255, 1-3
//! TEXTURE LITE3A NOTGRAY
//! FLAT FLOOR4_8 NOTGRAY DOOM
//! SPRITE TROO NOTGRAY DOOM2
//! STATE 16 NOTGRAY
//! ```
//!
//! Later definitions override earlier ones by name, later mappings override
//! earlier mappings. Malformed entries are warned about and skipped (Vudu is
//! more forgiving than Nugget's fatal `SC_Error`). The user's Brightmaps toggle
//! is authoritative; this module never forces activation.

use std::collections::HashMap;

use doom_sim::info::{SpriteNum, NUMSPRITES, NUMSTATES, SPRNAMES};
use doom_sim::intermission::GameMode;
use doom_wad::stack::WadStack;

use super::textures::normalize_name;

pub const COLORMASK_SIZE: usize = 256;
pub const EMPTY_MASK: [u8; COLORMASK_SIZE] = [0u8; COLORMASK_SIZE];
const UNMAPPED_MASK: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GameFilter {
    Both,
    Doom1Only,
    Doom2Only,
}

impl GameFilter {
    fn allows(self, game: GameMode) -> bool {
        match self {
            GameFilter::Both => true,
            GameFilter::Doom1Only => game == GameMode::Doom1,
            GameFilter::Doom2Only => game == GameMode::Commercial,
        }
    }
}

/// Immutable-in-use brightmap set. Construction/resolution happens once after
/// the WAD stack and `GameTables` are finalized; lookups are pure reads.
#[derive(Debug, Clone)]
pub struct BrightmapSet {
    /// Index 0 is the built-in all-zero `NOBRIGHTMAP`.
    masks: Vec<[u8; COLORMASK_SIZE]>,
    /// Uppercase definition names, parallel to `masks`.
    names: Vec<String>,
    /// Parallel cache of whether each mask has at least one bright index.
    mask_nonempty: Vec<bool>,
    textures: HashMap<[u8; 8], u32>,
    flats: HashMap<[u8; 8], u32>,
    /// Sprite index (`GameTables::sprnames` / `SpriteNum`) -> mask index
    /// (`UNMAPPED_MASK` when unmapped).
    sprites: Vec<u32>,
    /// Fixed state index (`StateNum` 0..NUMSTATES) -> mask index
    /// (`UNMAPPED_MASK` when unmapped).
    ///
    /// DeH extended states beyond the fixed `StateNum` enum are not addressable
    /// by the renderer's `Mobj::state` yet; their mappings are skipped with a
    /// warning rather than corrupting the fixed table.
    states: Vec<u32>,
}

impl Default for BrightmapSet {
    fn default() -> Self {
        Self::empty()
    }
}

impl BrightmapSet {
    /// A set containing only the built-in `NOBRIGHTMAP` definition.
    pub fn empty() -> Self {
        Self {
            masks: vec![EMPTY_MASK],
            names: vec!["NOBRIGHTMAP".to_string()],
            mask_nonempty: vec![false],
            textures: HashMap::new(),
            flats: HashMap::new(),
            sprites: vec![UNMAPPED_MASK; NUMSPRITES],
            states: vec![UNMAPPED_MASK; NUMSTATES],
        }
    }

    /// Load brightmaps from every `BRGHTMPS` lump in the stack (IWAD, PWADs,
    /// standalone single-lump files, in stack order), then from explicit CLI
    /// `-brightmap <path>` file bytes in argument order. Later files override
    /// earlier definitions and mappings.
    pub fn load(
        stack: &WadStack,
        cli_files: &[Vec<u8>],
        game: GameMode,
        sprite_names: &[[u8; 4]; NUMSPRITES],
    ) -> Self {
        let mut set = Self::empty();
        for (idx, _kind) in stack.lumps_named("BRGHTMPS") {
            if let Some(data) = stack.lump_data(idx) {
                set.parse_data(data, game, sprite_names);
            }
        }
        for data in cli_files {
            set.parse_data(data, game, sprite_names);
        }
        set
    }

    fn find_definition(&self, name: &str) -> Option<u32> {
        self.names
            .iter()
            .rposition(|n| n.eq_ignore_ascii_case(name))
            .map(|i| i as u32)
    }

    pub fn parse_data(&mut self, data: &[u8], game: GameMode, sprite_names: &[[u8; 4]; NUMSPRITES]) {
        let mut scanner = Scanner::new(data);
        while let Some(tok) = scanner.next_token() {
            let TokKind::Ident(dir) = tok.kind else {
                scanner.skip_rest_of_line(tok.line);
                continue;
            };
            let dir_line = tok.line;
            // Remember where the directive's line started consuming tokens so a
            // malformed entry can discard only its own partial parse without
            // eating an identifier already read from the following line.
            let checkpoint = scanner.checkpoint();
            if dir.eq_ignore_ascii_case("BRIGHTMAP") {
                let parsed = (|| -> Result<(), ()> {
                    let tok = scanner.next_token().ok_or(())?;
                    let TokKind::Ident(name) = tok.kind else {
                        return Err(());
                    };
                    let mask = scanner.read_colormask()?;
                    let nonempty = mask.iter().any(|&v| v != 0);
                    self.masks.push(mask);
                    self.names.push(name.to_ascii_uppercase());
                    self.mask_nonempty.push(nonempty);
                    Ok(())
                })();
                if parsed.is_err() {
                    warn_malformed(dir_line, "BRIGHTMAP");
                    scanner.restore(checkpoint);
                    scanner.skip_rest_of_line(dir_line);
                }
            } else if dir.eq_ignore_ascii_case("TEXTURE") {
                let parsed = (|| -> Result<(), ()> {
                    let (name, _) = scanner.next_raw_string().ok_or(())?;
                    let key = normalize_name(name.as_bytes());
                    if key[0] == 0 {
                        return Err(());
                    }
                    match self.parse_property(&mut scanner, game)? {
                        Some(idx) => {
                            self.textures.insert(key, idx);
                        }
                        None => {}
                    }
                    Ok(())
                })();
                if parsed.is_err() {
                    warn_malformed(dir_line, "TEXTURE");
                    scanner.restore(checkpoint);
                    scanner.skip_rest_of_line(dir_line);
                }
            } else if dir.eq_ignore_ascii_case("SPRITE") {
                let parsed = (|| -> Result<(), ()> {
                    let (name, _) = scanner.next_raw_string().ok_or(())?;
                    match self.parse_property(&mut scanner, game)? {
                        Some(idx) => {
                            let name_b = name.as_bytes();
                            for (i, spr) in sprite_names.iter().enumerate() {
                                let len = spr.iter().position(|&b| b == 0).unwrap_or(spr.len());
                                if spr[..len].eq_ignore_ascii_case(name_b) {
                                    self.sprites[i] = idx;
                                    break;
                                }
                            }
                        }
                        None => {}
                    }
                    Ok(())
                })();
                if parsed.is_err() {
                    warn_malformed(dir_line, "SPRITE");
                    scanner.restore(checkpoint);
                    scanner.skip_rest_of_line(dir_line);
                }
            } else if dir.eq_ignore_ascii_case("FLAT") {
                let parsed = (|| -> Result<(), ()> {
                    let (name, _) = scanner.next_raw_string().ok_or(())?;
                    let key = normalize_name(name.as_bytes());
                    if key[0] == 0 {
                        return Err(());
                    }
                    match self.parse_property(&mut scanner, game)? {
                        Some(idx) => {
                            self.flats.insert(key, idx);
                        }
                        None => {}
                    }
                    Ok(())
                })();
                if parsed.is_err() {
                    warn_malformed(dir_line, "FLAT");
                    scanner.restore(checkpoint);
                    scanner.skip_rest_of_line(dir_line);
                }
            } else if dir.eq_ignore_ascii_case("STATE") {
                let parsed = (|| -> Result<(), ()> {
                    let tok = scanner.next_token().ok_or(())?;
                    let TokKind::Int(state) = tok.kind else {
                        return Err(());
                    };
                    if state < 0 || state as usize >= NUMSTATES {
                        return Err(());
                    }
                    let tok = scanner.next_token().ok_or(())?;
                    let TokKind::Ident(mask_name) = tok.kind else {
                        return Err(());
                    };
                    let idx = self.find_definition(&mask_name).ok_or(())?;
                    self.states[state as usize] = idx;
                    Ok(())
                })();
                if parsed.is_err() {
                    warn_malformed(dir_line, "STATE");
                    scanner.restore(checkpoint);
                    scanner.skip_rest_of_line(dir_line);
                }
            } else {
                scanner.skip_rest_of_line(dir_line);
            }
        }
    }

    fn mask_by_idx(&self, idx: u32) -> Option<&[u8; COLORMASK_SIZE]> {
        let i = idx as usize;
        if *self.mask_nonempty.get(i)? {
            self.masks.get(i)
        } else {
            None
        }
    }

    /// Brightmap for a wall texture (resolved/animated frame name).
    /// Returns `None` when unmapped or the mask is all zero.
    #[inline]
    pub fn texture_mask(&self, name: &[u8; 8]) -> Option<&[u8; COLORMASK_SIZE]> {
        let key = normalize_name(name);
        let &idx = self.textures.get(&key)?;
        self.mask_by_idx(idx)
    }

    /// Brightmap for a flat (resolved/animated frame name).
    #[inline]
    pub fn flat_mask(&self, name: &[u8; 8]) -> Option<&[u8; COLORMASK_SIZE]> {
        let key = normalize_name(name);
        let &idx = self.flats.get(&key)?;
        self.mask_by_idx(idx)
    }

    /// Brightmap for a sprite index (`SpriteNum as usize`).
    #[inline]
    pub fn sprite_mask_index(&self, sprite: usize) -> Option<&[u8; COLORMASK_SIZE]> {
        let idx = *self.sprites.get(sprite)?;
        if idx == UNMAPPED_MASK {
            return None;
        }
        self.mask_by_idx(idx)
    }

    #[inline]
    pub fn sprite_mask(&self, sprite: SpriteNum) -> Option<&[u8; COLORMASK_SIZE]> {
        self.sprite_mask_index(sprite as usize)
    }

    /// Resolve a raw vanilla 4-byte FX sprite name (`PUFF`, `MISL`, ...) through
    /// `SPRNAMES` to its sprite index, then look up the sprite brightmap.
    #[inline]
    pub fn fx_sprite_mask(&self, raw_name: &[u8; 4]) -> Option<&[u8; COLORMASK_SIZE]> {
        let idx = SPRNAMES.iter().position(|n| n == raw_name)?;
        self.sprite_mask_index(idx)
    }

    /// Brightmap for a fixed state index (`StateNum as usize`).
    #[inline]
    pub fn state_mask(&self, state: usize) -> Option<&[u8; COLORMASK_SIZE]> {
        let idx = *self.states.get(state)?;
        if idx == UNMAPPED_MASK {
            return None;
        }
        self.mask_by_idx(idx)
    }

    /// State mask overrides sprite mask when both are present (Nugget
    /// `R_ProjectSprite`: `R_BrightmapForState` then fallback to
    /// `R_BrightmapForSprite`). A state mapped to an all-zero mask still
    /// suppresses the sprite fallback, while returning `None` (no brightening).
    #[inline]
    pub fn state_or_sprite_mask(
        &self,
        state: usize,
        sprite: SpriteNum,
    ) -> Option<&[u8; COLORMASK_SIZE]> {
        if let Some(&idx) = self.states.get(state) {
            if idx != UNMAPPED_MASK {
                return self.mask_by_idx(idx);
            }
        }
        self.sprite_mask(sprite)
    }

    /// Number of defined brightmap masks including built-in `NOBRIGHTMAP`.
    #[cfg(test)]
    pub fn definition_count(&self) -> usize {
        self.masks.len()
    }

    /// `ParseProperty`: identifier mask name, then optional game filter.
    /// Returns `Ok(None)` when the entry is valid but filtered out for the
    /// active game, and `Err(())` for malformed/unknown-brightmap entries.
    fn parse_property(
        &self,
        scanner: &mut Scanner<'_>,
        game: GameMode,
    ) -> Result<Option<u32>, ()> {
        let tok = scanner.next_token().ok_or(())?;
        let TokKind::Ident(name) = tok.kind else {
            scanner.rewind(tok);
            return Err(());
        };
        let idx = self.find_definition(&name).ok_or(())?;
        let mut filter = GameFilter::Both;
        if let Some(tok) = scanner.next_token() {
            match &tok.kind {
                TokKind::Ident(word)
                    if word.eq_ignore_ascii_case("DOOM")
                        || word.eq_ignore_ascii_case("DOOM1") =>
                {
                    filter = GameFilter::Doom1Only;
                    if let Some(next) = scanner.next_token() {
                        if matches!(next.kind, TokKind::Punct('|')) {
                            let after = scanner.next_token().ok_or(())?;
                            match after.kind {
                                TokKind::Ident(w) if w.eq_ignore_ascii_case("DOOM2") => {
                                    filter = GameFilter::Both;
                                }
                                _ => return Err(()),
                            }
                        } else {
                            scanner.rewind(next);
                        }
                    }
                }
                TokKind::Ident(word) if word.eq_ignore_ascii_case("DOOM2") => {
                    filter = GameFilter::Doom2Only;
                }
                _ => {
                    scanner.rewind(tok);
                }
            }
        }
        if filter.allows(game) {
            Ok(Some(idx))
        } else {
            Ok(None)
        }
    }
}

fn warn_malformed(line: usize, directive: &str) {
    eprintln!("brightmaps: malformed {} entry near line {}", directive, line);
}

#[derive(Debug, Clone, PartialEq)]
enum TokKind {
    Ident(String),
    Int(i64),
    Str(String),
    Punct(char),
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokKind,
    line: usize,
}

struct ScannerCheckpoint {
    pos: usize,
    line: usize,
    pending: Option<Token>,
}

struct Scanner<'a> {
    data: &'a [u8],
    pos: usize,
    line: usize,
    pending: Option<Token>,
}

impl<'a> Scanner<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            line: 1,
            pending: None,
        }
    }

    fn checkpoint(&self) -> ScannerCheckpoint {
        ScannerCheckpoint {
            pos: self.pos,
            line: self.line,
            pending: self.pending.clone(),
        }
    }

    fn restore(&mut self, checkpoint: ScannerCheckpoint) {
        self.pos = checkpoint.pos;
        self.line = checkpoint.line;
        self.pending = checkpoint.pending;
    }

    fn rewind(&mut self, tok: Token) {
        self.pending = Some(tok);
    }

    fn skip_trivia(&mut self) {
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            match b {
                b' ' | b'\t' | b'\r' | 0 => {
                    self.pos += 1;
                }
                b'\n' => {
                    self.pos += 1;
                    self.line += 1;
                }
                b'/' if self.pos + 1 < self.data.len() => {
                    let next = self.data[self.pos + 1];
                    if next == b'/' {
                        self.pos += 2;
                        while self.pos < self.data.len() && self.data[self.pos] != b'\n' {
                            self.pos += 1;
                        }
                    } else if next == b'*' {
                        self.pos += 2;
                        while self.pos < self.data.len() {
                            if self.data[self.pos] == b'*'
                                && self.pos + 1 < self.data.len()
                                && self.data[self.pos + 1] == b'/'
                            {
                                self.pos += 2;
                                break;
                            }
                            if self.data[self.pos] == b'\n' {
                                self.line += 1;
                            }
                            self.pos += 1;
                        }
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
    }

    fn next_token(&mut self) -> Option<Token> {
        if let Some(tok) = self.pending.take() {
            return Some(tok);
        }
        self.skip_trivia();
        if self.pos >= self.data.len() {
            return None;
        }
        let line = self.line;
        let b = self.data[self.pos];
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = self.pos;
            self.pos += 1;
            while self.pos < self.data.len() {
                let c = self.data[self.pos];
                if c.is_ascii_alphanumeric() || c == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let s = String::from_utf8_lossy(&self.data[start..self.pos]).into_owned();
            return Some(Token {
                kind: TokKind::Ident(s),
                line,
            });
        }
        if b.is_ascii_digit() {
            let start = self.pos;
            let mut base = 10u32;
            if b == b'0' {
                base = 8;
            }
            self.pos += 1;
            while self.pos < self.data.len() {
                let c = self.data[self.pos];
                if (c == b'x' || c == b'X') && self.pos == start + 1 && b == b'0' {
                    base = 16;
                    self.pos += 1;
                    continue;
                }
                let ok = match base {
                    8 => (b'0'..=b'7').contains(&c),
                    16 => c.is_ascii_hexdigit(),
                    _ => c.is_ascii_digit(),
                };
                if !ok {
                    break;
                }
                self.pos += 1;
            }
            let mut text = std::str::from_utf8(&self.data[start..self.pos]).unwrap_or("");
            if base == 16 && (text.starts_with("0x") || text.starts_with("0X")) {
                text = &text[2..];
            }
            let value = i64::from_str_radix(text, base).unwrap_or(0);
            return Some(Token {
                kind: TokKind::Int(value),
                line,
            });
        }
        if b == b'"' {
            self.pos += 1;
            let mut out: Vec<u8> = Vec::new();
            while self.pos < self.data.len() {
                let c = self.data[self.pos];
                if c == b'"' {
                    self.pos += 1;
                    break;
                }
                if c == b'\n' || c == b'\r' {
                    break;
                }
                if c == b'\\' && self.pos + 1 < self.data.len() {
                    let esc = self.data[self.pos + 1];
                    self.pos += 2;
                    out.push(match esc {
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        other => other,
                    });
                } else {
                    out.push(c);
                    self.pos += 1;
                }
            }
            let s = String::from_utf8_lossy(&out).into_owned();
            return Some(Token {
                kind: TokKind::Str(s),
                line,
            });
        }
        self.pos += 1;
        Some(Token {
            kind: TokKind::Punct(b as char),
            line,
        })
    }

    /// `SC_GetNextRawString`: whitespace-delimited bare name or quoted string.
    fn next_raw_string(&mut self) -> Option<(String, usize)> {
        if let Some(tok) = self.pending.take() {
            return match tok.kind {
                TokKind::Str(s) | TokKind::Ident(s) => Some((s, tok.line)),
                TokKind::Int(v) => Some((v.to_string(), tok.line)),
                TokKind::Punct(c) => Some((c.to_string(), tok.line)),
            };
        }
        self.skip_trivia();
        if self.pos >= self.data.len() {
            return None;
        }
        let line = self.line;
        if self.data[self.pos] == b'"' {
            let tok = self.next_token()?;
            return match tok.kind {
                TokKind::Str(s) => Some((s, line)),
                _ => None,
            };
        }
        let start = self.pos;
        while self.pos < self.data.len() {
            let c = self.data[self.pos];
            if c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' || c == 0 {
                break;
            }
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let s = String::from_utf8_lossy(&self.data[start..self.pos]).into_owned();
        Some((s, line))
    }

    fn skip_rest_of_line(&mut self, line: usize) {
        loop {
            let Some(tok) = self.next_token() else {
                break;
            };
            if tok.line != line {
                self.rewind(tok);
                break;
            }
        }
    }

    fn read_colormask(&mut self) -> Result<[u8; COLORMASK_SIZE], ()> {
        let mut mask = [0u8; COLORMASK_SIZE];
        loop {
            let t1 = self.next_token().ok_or(())?;
            let c1 = match t1.kind {
                TokKind::Int(v) => v,
                _ => return Err(()),
            };
            if (0..COLORMASK_SIZE as i64).contains(&c1) {
                mask[c1 as usize] = 1;
            }
            match self.next_token() {
                Some(t) if matches!(t.kind, TokKind::Punct('-')) => {
                    let t2 = self.next_token().ok_or(())?;
                    let c2 = match t2.kind {
                        TokKind::Int(v) => v,
                        _ => return Err(()),
                    };
                    if (0..COLORMASK_SIZE as i64).contains(&c2) {
                        let start = (c1 + 1).clamp(0, COLORMASK_SIZE as i64);
                        if start <= c2 {
                            for i in (start as usize)..=(c2 as usize) {
                                mask[i] = 1;
                            }
                        }
                    }
                }
                Some(t) => self.rewind(t),
                None => {}
            }
            match self.next_token() {
                Some(t) if matches!(t.kind, TokKind::Punct(',')) => continue,
                Some(t) => {
                    self.rewind(t);
                    break;
                }
                None => break,
            }
        }
        Ok(mask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doom_sim::info::SPRNAMES;

    fn sprite_index(name: &[u8; 4]) -> usize {
        SPRNAMES
            .iter()
            .position(|n| n == name)
            .expect("known vanilla sprite")
    }

    fn parse(text: &str, game: GameMode) -> BrightmapSet {
        let mut set = BrightmapSet::empty();
        set.parse_data(text.as_bytes(), game, &SPRNAMES);
        set
    }

    fn key(name: &[u8]) -> [u8; 8] {
        normalize_name(name)
    }

    #[test]
    fn parses_definitions_mappings_ranges_comments_and_filters() {
        let text = r#"
            // line comment
            BRIGHTMAP NOTGRAY 220-255, 1-3
            /* block
               comment */
            BRIGHTMAP GLOW 0x10, 020
            TEXTURE "LITE3A" NOTGRAY
            FLAT FLOOR4_8 GLOW DOOM2
            SPRITE TROO NOTGRAY DOOM
        "#;
        let set = parse(text, GameMode::Doom1);
        assert_eq!(set.definition_count(), 3);
        let lite = set.texture_mask(&key(b"LITE3A")).expect("LITE3A mask");
        assert_eq!(lite[1], 1);
        assert_eq!(lite[3], 1);
        assert_eq!(lite[4], 0);
        assert_eq!(lite[220], 1);
        assert_eq!(lite[255], 1);
        assert_eq!(lite[219], 0);
        // DOOM2-only flat is filtered out for Doom1.
        assert!(set.flat_mask(&key(b"FLOOR4_8")).is_none());
        // DOOM1-filtered sprite applies to Doom1.
        assert!(set
            .sprite_mask_index(sprite_index(b"TROO"))
            .is_some());

        let commercial = parse(text, GameMode::Commercial);
        let flat = commercial
            .flat_mask(&key(b"FLOOR4_8"))
            .expect("DOOM2 flat");
        assert_eq!(flat[0x10], 1);
        assert_eq!(flat[0o20], 1);
        // DOOM1-only sprite filtered out for Doom2.
        assert!(commercial
            .sprite_mask_index(sprite_index(b"TROO"))
            .is_none());
    }

    #[test]
    fn later_definitions_and_mappings_override_earlier_ones() {
        let text = r#"
            BRIGHTMAP ALPHA 1
            BRIGHTMAP BETA 2
            TEXTURE LITE3A ALPHA
            TEXTURE LITE3A BETA
            BRIGHTMAP BETA 3
        "#;
        let set = parse(text, GameMode::Commercial);
        let mask = set.texture_mask(&key(b"LITE3A")).unwrap();
        // Mappings store the mask index resolved when parsed (BETA at index 2);
        // redefining BETA later (index 3) does not retarget that mapping.
        assert_eq!(mask[2], 1);
        assert_eq!(mask[3], 0);

        // A mapping parsed after the redefinition resolves the newest mask.
        let after = parse(
            "BRIGHTMAP BETA 2\nBRIGHTMAP BETA 3\nTEXTURE LITE3A BETA\n",
            GameMode::Commercial,
        );
        let mask = after.texture_mask(&key(b"LITE3A")).unwrap();
        assert_eq!(mask[2], 0);
        assert_eq!(mask[3], 1);

        // Later files (CLI order) override earlier stack mappings.
        let mut stack = WadStack::new();
        stack.add_single_lump("BRGHTMPS", b"BRIGHTMAP ONE 5\nTEXTURE LITE3A ONE\n".to_vec());
        let cli = vec![
            b"BRIGHTMAP TWO 6\nTEXTURE LITE3A TWO\n".to_vec(),
            b"TEXTURE LITE3A ONE\n".to_vec(),
        ];
        let set = BrightmapSet::load(&stack, &cli, GameMode::Commercial, &SPRNAMES);
        let mask = set.texture_mask(&key(b"LITE3A")).unwrap();
        assert_eq!(mask[5], 1);
        assert_eq!(mask[6], 0);
    }

    #[test]
    fn malformed_entries_skip_without_corrupting_following_lines() {
        let text = r#"
            TEXTURE LITE3A UNKNOWN
            TEXTURE LITE3A
            BRIGHTMAP GOOD 7
            TEXTURE LITE3A GOOD
            STATE 9999 GOOD
            STATE 16
            STATE 16 GOOD
            SPRITE TROO
            STATE 17 GOOD
        "#;
        let set = parse(text, GameMode::Commercial);
        let mask = set.texture_mask(&key(b"LITE3A")).unwrap();
        assert_eq!(mask[7], 1);
        assert_eq!(set.definition_count(), 2);
        assert!(set.state_mask(16).is_some());
        assert!(set.state_mask(17).is_some());
        assert!(set.state_mask(9999).is_none());
    }

    #[test]
    fn state_override_suppresses_sprite_fallback_even_for_empty_mask() {
        let text = r#"
            BRIGHTMAP NOTGRAY 4
            BRIGHTMAP EMPTY 999
            SPRITE TROO NOTGRAY
            STATE 16 EMPTY
            STATE 17 NOTGRAY
        "#;
        let set = parse(text, GameMode::Commercial);
        // Vanilla state 16 maps to an all-zero mask: no sprite fallback.
        assert!(set
            .state_or_sprite_mask(16, SpriteNum::SPR_TROO)
            .is_none());
        // State 17 maps to NOTGRAY and wins over the sprite mask.
        assert_eq!(
            set.state_or_sprite_mask(17, SpriteNum::SPR_TROO)
                .unwrap()[4],
            1
        );
        // Unmapped state falls back to the sprite mapping.
        assert_eq!(
            set.state_or_sprite_mask(18, SpriteNum::SPR_TROO)
                .unwrap()[4],
            1
        );
    }

    #[test]
    fn fx_sprite_masks_resolve_through_vanilla_sprnames_and_deh_renames() {
        let mut names = SPRNAMES;
        let troo = sprite_index(b"TROO");
        names[troo] = *b"IMPX";
        let mut set = BrightmapSet::empty();
        set.parse_data(
            b"BRIGHTMAP GLOW 9\nSPRITE IMPX GLOW\nSPRITE PUFF GLOW\n",
            GameMode::Commercial,
            &names,
        );
        assert!(set.sprite_mask_index(sprite_index(b"PUFF")).is_some());
        assert!(set.sprite_mask_index(sprite_index(b"MISL")).is_none());
        assert!(set.fx_sprite_mask(b"PUFF").is_some());
        assert!(set.sprite_mask_index(troo).is_some());
    }
}
