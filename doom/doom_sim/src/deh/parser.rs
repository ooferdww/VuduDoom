//! DSDA-compatible DeH/BEX cursor and block handlers.
//!
//! This is a safe transcription of `prboom2/src/d_deh.c`'s parser behavior.
//! It intentionally keeps the line-buffer sizing, `fgets`/lump EOF, `deh_GetData`
//! key-dropping, and BEX re-dispatch quirks, while bounds-checking all fixed
//! array indices; extended DeH Thing/Frame records go to side tables under
//! `DehParserOptions::extended_tables`.

use super::tables::{
    ascii_equals_ci, lookup_bex_pointer, lookup_deh_cheat, sfx_from_index,
    BexPointerLookup, DEH_MOBJ_FLAGS, NUM_MUSIC_NAMES, NUM_SFX_NAMES,
};
use super::{
    DehCheatPatch, DehDiagnostic, DehDiagnosticSeverity, DehIncludeFile, DehIncludeResolver,
    DehParserOptions, DehSource, DehSourceInfo, DehSourceKind, DehState, DehTextReplacement,
};
use crate::game_tables::GameTables;
use crate::info::{NUMSPRITES, NUMSTATES, NUMMOBJTYPES};
use crate::savegame_tables::{sprite_from_index, state_from_index};
use crate::sound::SfxId;
use crate::weapons::{AM_NOAMMO, WP_BFG};

/// Summary of one top-level [`DehState::apply_source`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DehApplyReport {
    pub source_id: String,
    /// Number of sources processed in this call, including nested includes.
    pub sources_processed: usize,
    /// Diagnostics appended during this call (also stored in `DehState`).
    pub new_diagnostics: Vec<DehDiagnostic>,
    /// Current cumulative fingerprint after this call.
    pub fingerprint: u64,
}

impl DehApplyReport {
    pub fn has_errors(&self) -> bool {
        self.new_diagnostics
            .iter()
            .any(|d| d.severity == DehDiagnosticSeverity::Error)
    }
}

const DEH_BUFFERMAX: usize = 1024;
const DEH_MAXKEYLEN: usize = 32;
const DEH_BLOCKMAX: usize = 18;
const LAST_DUMMY_BLOCK: usize = DEH_BLOCKMAX - 1;

const BLOCK_KEYS: [&str; 17] = [
    "Thing",
    "Frame",
    "Pointer",
    "Sound",
    "Ammo",
    "Weapon",
    "Sprite",
    "Cheat",
    "Misc",
    "Text",
    "[STRINGS]",
    "[PARS]",
    "[CODEPTR]",
    "[HELPER]",
    "[SPRITES]",
    "[SOUNDS]",
    "[MUSIC]",
];

fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn lstrip(bytes: &[u8]) -> &[u8] {
    let mut i = 0;
    while i < bytes.len() && is_c_space(bytes[i]) {
        i += 1;
    }
    &bytes[i..]
}

fn rstrip_in_place(bytes: &mut Vec<u8>) {
    while bytes.last().is_some_and(|&b| is_c_space(b)) {
        bytes.pop();
    }
}

fn lfstrip(mut line: Vec<u8>) -> Vec<u8> {
    while line.last().is_some_and(|&b| b == b'\r' || b == b'\n') {
        line.pop();
    }
    line
}

fn to_ascii_lowercase(bytes: &mut [u8]) {
    for b in bytes {
        *b = b.to_ascii_lowercase();
    }
}

/// C `strncasecmp(a, b, n) == 0` for NUL-terminated conceptual byte strings.
fn c_strncasecmp_eq(a: &[u8], b: &[u8], n: usize) -> bool {
    for i in 0..n {
        let ba = if i < a.len() { a[i] } else { 0 };
        let bb = if i < b.len() { b[i] } else { 0 };
        if ba.to_ascii_lowercase() != bb.to_ascii_lowercase() {
            return false;
        }
        if ba == 0 {
            return true;
        }
    }
    true
}

fn starts_with_ci(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// Conservative top-level header detection used only when skipping the body
/// of a malformed/out-of-range block. DSDA's handler body loop consumes until
/// a blank line or a space-prefixed line, which also eats a following block
/// header when the patch omits the blank separator. Stop before such a header
/// so the next block is still parsed.
fn looks_like_block_header(line: &[u8]) -> bool {
    if starts_with_ci(line, b"INCLUDE") {
        return true;
    }
    const BEX_KEYS: [&str; 7] = [
        "[STRINGS]", "[PARS]", "[CODEPTR]", "[HELPER]", "[SPRITES]", "[SOUNDS]", "[MUSIC]",
    ];
    if BEX_KEYS.iter().any(|key| starts_with_ci(line, key.as_bytes())) {
        return true;
    }
    const NUMBERED_KEYS: [&str; 10] = [
        "Thing", "Frame", "Pointer", "Sound", "Ammo", "Weapon", "Sprite", "Cheat", "Misc",
        "Text",
    ];
    for key in NUMBERED_KEYS {
        if starts_with_ci(line, key.as_bytes()) {
            let mut pos = key.len();
            while pos < line.len() && is_c_space(line[pos]) {
                pos += 1;
            }
            if pos < line.len()
                && (line[pos].is_ascii_digit() || line[pos] == b'-' || line[pos] == b'+')
            {
                return true;
            }
        }
    }
    false
}

fn is_deh_metadata_assignment(line: &[u8], key: &[u8]) -> bool {
    if !starts_with_ci(line, key) {
        return false;
    }
    let mut pos = key.len();
    while pos < line.len() && (line[pos] == b' ' || line[pos] == b'\t') {
        pos += 1;
    }
    pos < line.len() && line[pos] == b'='
}

/// Standard DeHackEd patch-header metadata lines. These are not blocks and
/// are ignored by Chocolate/vanilla header handling; skipping them in
/// `process_source` (with `deh_proc_error` as a fallback) prevents every
/// normal patch from emitting three spurious "Unmatched block" warnings.
fn is_deh_metadata_line(line: &[u8]) -> bool {
    starts_with_ci(line, b"Patch File for DeHackEd")
        || is_deh_metadata_assignment(line, b"Doom version")
        || is_deh_metadata_assignment(line, b"Patch format")
}

fn convert_newlines(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'\\' && i + 1 < input.len() && (input[i + 1] == b'n' || input[i + 1] == b'N')
        {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    out
}

/// In-memory equivalent of DSDA's `DEHFILE` cursor (file vs WAD lump).
struct Cursor {
    id: String,
    kind: DehSourceKind,
    data: Vec<u8>,
    pos: usize,
    /// Mirrors stdio's EOF indicator for file cursors.
    file_eof: bool,
    next_line: usize,
    last_line: usize,
}

impl Cursor {
    fn new(id: &str, kind: DehSourceKind, data: Vec<u8>) -> Self {
        Self {
            id: id.to_string(),
            kind,
            data,
            pos: 0,
            file_eof: false,
            next_line: 1,
            last_line: 1,
        }
    }

    fn feof(&self) -> bool {
        match self.kind {
            DehSourceKind::File => self.file_eof,
            DehSourceKind::Lump => self.pos >= self.data.len() || self.data[self.pos] == 0,
        }
    }

    fn tell(&self) -> usize {
        self.pos
    }

    fn line(&self) -> usize {
        self.last_line
    }

    /// `dehfgets` with `DEH_BUFFERMAX = 1024`; returns the C-string-visible
    /// portion (truncated at an embedded NUL), without a trailing NUL.
    fn fgets(&mut self) -> Option<Vec<u8>> {
        match self.kind {
            DehSourceKind::File => {
                if self.pos >= self.data.len() {
                    self.file_eof = true;
                    return None;
                }
                let max_len = DEH_BUFFERMAX - 1;
                let start = self.pos;
                let limit = self.data.len().min(start + max_len);
                let mut end = start;
                let mut saw_nl = false;
                while end < limit {
                    let b = self.data[end];
                    end += 1;
                    if b == b'\n' {
                        saw_nl = true;
                        break;
                    }
                }
                let read_len = end - start;
                let start_line = self.next_line;
                let raw = &self.data[start..end];
                // Count newlines before borrowing self mutably again.
                let newlines = raw.iter().filter(|&&b| b == b'\n').count();
                self.pos = end;
                self.last_line = start_line;
                self.next_line += newlines;
                if !saw_nl && read_len < max_len && end >= self.data.len() {
                    self.file_eof = true;
                }
                let visible_len = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                Some(raw[..visible_len].to_vec())
            }
            DehSourceKind::Lump => {
                if self.pos >= self.data.len() || self.data[self.pos] == 0 {
                    return None;
                }
                let max_len = DEH_BUFFERMAX - 1;
                let start = self.pos;
                let limit = self.data.len().min(start + max_len);
                let mut end = start;
                while end < limit && self.data[end] != 0 {
                    let b = self.data[end];
                    end += 1;
                    if b == b'\n' {
                        break;
                    }
                }
                let raw = &self.data[start..end];
                let start_line = self.next_line;
                let newlines = raw.iter().filter(|&&b| b == b'\n').count();
                self.pos = end;
                self.last_line = start_line;
                self.next_line += newlines;
                Some(raw.to_vec())
            }
        }
    }

    fn fgetc(&mut self) -> Option<u8> {
        match self.kind {
            DehSourceKind::File => {
                if self.pos >= self.data.len() {
                    self.file_eof = true;
                    return None;
                }
                let b = self.data[self.pos];
                self.pos += 1;
                if b == b'\n' {
                    self.next_line += 1;
                }
                Some(b)
            }
            DehSourceKind::Lump => {
                if self.pos >= self.data.len() {
                    return None;
                }
                let b = self.data[self.pos];
                self.pos += 1;
                if b == b'\n' {
                    self.next_line += 1;
                }
                Some(b)
            }
        }
    }

    fn seek(&mut self, offset: usize) {
        let clamped = offset.min(self.data.len());
        self.pos = clamped;
        self.file_eof = false;
        let newlines = self.data[..clamped].iter().filter(|&&b| b == b'\n').count();
        self.next_line = 1 + newlines;
        self.last_line = self.next_line;
    }
}

struct Frame {
    cursor: Cursor,
    last_block: usize,
    filepos: usize,
    depth: usize,
}

#[derive(Debug, Clone)]
struct Pair {
    key: Vec<u8>,
    /// `deh_GetData` return code: 0 malformed/no value, 1 numeric, 2 string.
    okrc: u8,
    /// Sign-extended `int` stored in DSDA's `uint64_t`.
    value: u64,
    /// Raw bytes at/after the value pointer (C string remainder).
    strval: Vec<u8>,
}

/// ASCII `isspace` used by sscanf's whitespace matching.
fn skip_ws(bytes: &[u8], pos: &mut usize) {
    while *pos < bytes.len() && is_c_space(bytes[*pos]) {
        *pos += 1;
    }
}

fn scan_token(bytes: &[u8], pos: &mut usize) -> Option<Vec<u8>> {
    skip_ws(bytes, pos);
    if *pos >= bytes.len() {
        return None;
    }
    let start = *pos;
    while *pos < bytes.len() && !is_c_space(bytes[*pos]) {
        *pos += 1;
    }
    Some(bytes[start..*pos].to_vec())
}

fn parse_unsigned_digits(bytes: &[u8], pos: &mut usize, radix: u32) -> Option<u64> {
    let start = *pos;
    let mut value: u64 = 0;
    while *pos < bytes.len() {
        let b = bytes[*pos];
        let digit = match b {
            b'0'..=b'9' => (b - b'0') as u32,
            b'a'..=b'f' if radix == 16 => (b - b'a' + 10) as u32,
            b'A'..=b'F' if radix == 16 => (b - b'A' + 10) as u32,
            _ => break,
        };
        if digit >= radix {
            break;
        }
        value = value.checked_mul(radix as u64)?.checked_add(digit as u64)?;
        *pos += 1;
    }
    if *pos == start {
        None
    } else {
        Some(value)
    }
}

/// `sscanf("%i")`/`sscanf("%d")` style signed integer conversion. Stops at
/// the first non-digit, as scanf does.
fn scan_i32_with_radix(bytes: &[u8], pos: &mut usize, auto_base: bool) -> Option<i32> {
    skip_ws(bytes, pos);
    let mut p = *pos;
    let mut negative = false;
    if p < bytes.len() && (bytes[p] == b'+' || bytes[p] == b'-') {
        negative = bytes[p] == b'-';
        p += 1;
    }
    let value: u64;
    if auto_base {
        if p + 2 <= bytes.len() && bytes[p] == b'0' && (bytes[p + 1] == b'x' || bytes[p + 1] == b'X')
        {
            let mut hex_pos = p + 2;
            if let Some(v) = parse_unsigned_digits(bytes, &mut hex_pos, 16) {
                value = v;
                p = hex_pos;
            } else if p < bytes.len() && bytes[p] == b'0' {
                value = 0;
                p += 1;
            } else {
                return None;
            }
        } else if p < bytes.len() && bytes[p] == b'0' {
            let mut oct_pos = p;
            value = parse_unsigned_digits(bytes, &mut oct_pos, 8)?;
            p = oct_pos;
        } else {
            value = parse_unsigned_digits(bytes, &mut p, 10)?;
        }
    } else {
        value = parse_unsigned_digits(bytes, &mut p, 10)?;
    }
    *pos = p;
    let signed = if negative {
        -(value as i64)
    } else {
        value as i64
    };
    Some(signed as i32)
}

fn scan_i32(bytes: &[u8], pos: &mut usize) -> Option<i32> {
    scan_i32_with_radix(bytes, pos, true)
}

/// `M_StrToInt`: tries `" 0x%x"`, `" 0X%x"`, `" 0%o"`, `" %d"` in order.
fn str_to_int(s: &[u8]) -> Option<i32> {
    fn try_prefixed(s: &[u8], prefix_lower: &[u8], radix: u32, allow_exact_upper: bool) -> Option<i32> {
        let mut pos = 0;
        skip_ws(s, &mut pos);
        if pos + prefix_lower.len() > s.len() {
            return None;
        }
        let p = &s[pos..pos + prefix_lower.len()];
        let prefix_matches = if allow_exact_upper {
            p == prefix_lower
        } else {
            p.iter().zip(prefix_lower).all(|(a, b)| a == b)
        };
        if !prefix_matches {
            return None;
        }
        pos += prefix_lower.len();
        skip_ws(s, &mut pos);
        let mut negative = false;
        if pos < s.len() && (s[pos] == b'+' || s[pos] == b'-') {
            negative = s[pos] == b'-';
            pos += 1;
        }
        // `%x` accepts an additional 0x prefix after the format literal.
        if radix == 16
            && pos + 2 <= s.len()
            && s[pos] == b'0'
            && (s[pos + 1] == b'x' || s[pos + 1] == b'X')
        {
            let mut probe = pos + 2;
            if parse_unsigned_digits(s, &mut probe, 16).is_some() {
                pos += 2;
            }
        }
        let mut value = parse_unsigned_digits(s, &mut pos, radix)?;
        if negative {
            value = value.wrapping_neg();
        }
        Some(value as u32 as i32)
    }

    if let Some(v) = try_prefixed(s, b"0x", 16, true) {
        return Some(v);
    }
    if let Some(v) = try_prefixed(s, b"0X", 16, true) {
        return Some(v);
    }
    if let Some(v) = try_prefixed(s, b"0", 8, true) {
        return Some(v);
    }

    let mut pos = 0;
    skip_ws(s, &mut pos);
    let mut negative = false;
    if pos < s.len() && (s[pos] == b'+' || s[pos] == b'-') {
        negative = s[pos] == b'-';
        pos += 1;
    }
    let mut value = parse_unsigned_digits(s, &mut pos, 10)?;
    if negative {
        value = value.wrapping_neg();
    }
    Some(value as u32 as i32)
}

/// `deh_GetData` including its unconditional final-character key drop and
/// 32-byte key buffer quirks.
fn parse_pair(s: &[u8]) -> Pair {
    let mut t = 0usize;
    let mut i = 0usize;
    while t < s.len() && i < DEH_MAXKEYLEN {
        if s[t] == b'=' {
            break;
        }
        t += 1;
        i += 1;
    }
    let mut key = s[..i].to_vec();
    if !key.is_empty() {
        key.pop(); // buffer[--i] = '\0'
    }
    let key = lstrip(&key).to_vec();

    let mut value: u64 = 0;
    let mut okrc: u8 = 1;
    if t >= s.len() {
        okrc = 0;
        let strval = Vec::new();
        return Pair {
            key,
            okrc,
            value,
            strval,
        };
    }

    // C executes `if (!*++t) { val=0; okrc=0; }` and then unconditionally
    // tries M_StrToInt(t), so an empty value after `=` ends as okrc=2.
    t += 1;
    if t >= s.len() {
        okrc = 0;
    }
    let strval = s[t.min(s.len())..].to_vec();
    if let Some(v) = str_to_int(&strval) {
        value = v as i64 as u64;
        if t < s.len() {
            okrc = 1;
        }
    } else {
        value = 0;
        okrc = 2;
    }
    if t >= s.len() && okrc != 0 {
        okrc = 2;
    }
    Pair {
        key,
        okrc,
        value,
        strval,
    }
}

fn iv32(value: u64) -> i32 {
    value as u32 as i32
}

fn valid_state(value: u64) -> Option<usize> {
    let v = iv32(value);
    if v >= 0 && (v as usize) < NUMSTATES {
        Some(v as usize)
    } else {
        None
    }
}

fn valid_sfx(value: u64) -> Option<(usize, SfxId)> {
    let v = iv32(value);
    if v >= 0 {
        sfx_from_index(v as u32).map(|sfx| (v as usize, sfx))
    } else {
        None
    }
}

pub(super) struct Parser<'s, 't, 'r> {
    state: &'s mut DehState,
    tables: &'t mut GameTables,
    resolver: Option<&'r mut dyn DehIncludeResolver>,
    options: DehParserOptions,
    active_ids: Vec<String>,
    includenotext: bool,
    call_sources: usize,
}

impl<'s, 't, 'r> Parser<'s, 't, 'r> {
    pub(super) fn new(
        state: &'s mut DehState,
        tables: &'t mut GameTables,
        resolver: Option<&'r mut dyn DehIncludeResolver>,
        options: &DehParserOptions,
    ) -> Self {
        Self {
            state,
            tables,
            resolver,
            options: *options,
            active_ids: Vec::new(),
            includenotext: false,
            call_sources: 0,
        }
    }

    pub(super) fn apply(mut self, source: DehSource<'_>) -> DehApplyReport {
        let diag_start = self.state.diagnostics.len();
        let source_id = source.id.to_string();
        self.call_sources = 0;
        self.includenotext = false;
        self.process_source(source.id, source.kind, source.data.to_vec(), 0);
        let new_diagnostics = self.state.diagnostics[diag_start..].to_vec();
        DehApplyReport {
            source_id,
            sources_processed: self.call_sources,
            new_diagnostics,
            fingerprint: self.state.fingerprint,
        }
    }

    fn mix_fingerprint(&mut self, kind: DehSourceKind, id: &str, data: &[u8]) {
        const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut h = if self.state.fingerprint == 0 {
            FNV_OFFSET
        } else {
            self.state.fingerprint
        };
        let mut mix = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(FNV_PRIME);
            }
        };
        mix(&[match kind {
            DehSourceKind::File => 1,
            DehSourceKind::Lump => 2,
        }]);
        mix(&(id.len() as u64).to_le_bytes());
        mix(id.as_bytes());
        mix(&(data.len() as u64).to_le_bytes());
        mix(data);
        self.state.fingerprint = h;
    }

    fn diag(&mut self, frame: &Frame, severity: DehDiagnosticSeverity, message: impl Into<String>) {
        self.state.diagnostics.push(DehDiagnostic {
            source_id: frame.cursor.id.clone(),
            line: frame.cursor.line(),
            severity,
            message: message.into(),
        });
    }

    fn warn(&mut self, frame: &Frame, message: impl Into<String>) {
        self.diag(frame, DehDiagnosticSeverity::Warning, message);
    }

    fn err(&mut self, frame: &Frame, message: impl Into<String>) {
        self.diag(frame, DehDiagnosticSeverity::Error, message);
    }

    fn process_source(&mut self, id: &str, kind: DehSourceKind, data: Vec<u8>, depth: usize) {
        self.state.sources_processed += 1;
        self.call_sources += 1;
        self.mix_fingerprint(kind, id, &data);
        self.tables.deh_active = true;
        self.tables.deh_fingerprint = self.state.fingerprint;
        self.active_ids.push(id.to_string());

        let mut frame = Frame {
            cursor: Cursor::new(id, kind, data),
            last_block: LAST_DUMMY_BLOCK,
            filepos: 0,
            depth,
        };

        loop {
            let raw = match frame.cursor.fgets() {
                Some(line) => line,
                None => break,
            };
            let line = lfstrip(raw);
            if line.is_empty()
                || line[0] == b'#'
                || line[0] == b' '
                || is_deh_metadata_line(&line)
            {
                continue;
            }

            if starts_with_ci(&line, b"INCLUDE") {
                self.handle_include(&mut frame, &line);
                continue;
            }

            let mut block_idx = LAST_DUMMY_BLOCK;
            for (i, key) in BLOCK_KEYS.iter().enumerate() {
                if starts_with_ci(&line, key.as_bytes()) {
                    block_idx = i;
                    break;
                }
            }
            if block_idx < LAST_DUMMY_BLOCK {
                frame.last_block = block_idx;
            } else if frame.last_block >= 10 && frame.last_block < LAST_DUMMY_BLOCK {
                block_idx = frame.last_block;
                frame.cursor.seek(frame.filepos);
            }

            match block_idx {
                0 => self.deh_proc_thing(&mut frame, &line),
                1 => self.deh_proc_frame(&mut frame, &line),
                2 => self.deh_proc_pointer(&mut frame, &line),
                3 => self.deh_proc_sounds(&mut frame, &line),
                4 => self.deh_proc_ammo(&mut frame, &line),
                5 => self.deh_proc_weapon(&mut frame, &line),
                6 => self.deh_proc_sprite(&mut frame, &line),
                7 => self.deh_proc_cheat(&mut frame, &line),
                8 => self.deh_proc_misc(&mut frame, &line),
                9 => self.deh_proc_text(&mut frame, &line),
                10 => self.deh_proc_strings(&mut frame, &line),
                11 => self.deh_proc_pars(&mut frame, &line),
                12 => self.deh_proc_bex_code_pointers(&mut frame, &line),
                13 => self.deh_proc_helper(&mut frame, &line),
                14 => self.deh_proc_bex_sprites(&mut frame, &line),
                15 => self.deh_proc_bex_sounds(&mut frame, &line),
                16 => self.deh_proc_bex_music(&mut frame, &line),
                _ => self.deh_proc_error(&mut frame, &line),
            }
            frame.filepos = frame.cursor.tell();
        }

        if self.state.sfx_names_modified() {
            self.tables.sfx_names = self.state.sfx_current.clone();
        }
        if self.state.music_names_modified() {
            self.tables.music_names = self.state.music_current.clone();
        }
        self.tables.deh_fingerprint = self.state.fingerprint;
        self.tables.finalize_deh_compat();
        self.active_ids.pop();
    }

    fn handle_include(&mut self, frame: &mut Frame, line: &[u8]) {
        // DSDA checks the lump condition before parsing NOTEXT.
        if frame.cursor.kind == DehSourceKind::Lump {
            self.warn(frame, "No files may be included from wads");
            return;
        }

        let oldnotext = self.includenotext;
        let mut rest = lstrip(&line[7..]);
        if starts_with_ci(rest, b"NOTEXT") {
            self.includenotext = true;
            rest = lstrip(&rest[6..]);
        }
        let path = rest.to_vec();

        if path.is_empty() {
            self.warn(frame, "INCLUDE path is empty");
            self.includenotext = oldnotext;
            return;
        }
        if !self.options.include_files {
            self.warn(frame, "INCLUDE is disabled by parser options");
            self.includenotext = oldnotext;
            return;
        }
        if frame.depth >= self.options.max_include_depth {
            self.warn(frame, "INCLUDE nesting depth limit reached");
            self.includenotext = oldnotext;
            return;
        }
        if self.resolver.is_none() {
            self.warn(frame, "INCLUDE has no file resolver");
            self.includenotext = oldnotext;
            return;
        }

        let resolved: Option<DehIncludeFile> = {
            let from_info = DehSourceInfo {
                id: frame.cursor.id.as_str(),
                kind: frame.cursor.kind,
            };
            let resolver = self.resolver.as_deref_mut().unwrap();
            resolver.resolve(&from_info, &path)
        };

        match resolved {
            Some(file) => {
                if self.active_ids.iter().any(|id| id == &file.id) {
                    self.err(
                        frame,
                        format!("INCLUDE cycle detected for '{}'", file.id),
                    );
                } else {
                    self.process_source(&file.id, DehSourceKind::File, file.data, frame.depth + 1);
                }
            }
            None => {
                let shown = String::from_utf8_lossy(&path);
                self.warn(frame, format!("INCLUDE file not found: {}", shown));
            }
        }
        self.includenotext = oldnotext;
    }

    fn key_eq(&self, key: &[u8], expected: &str) -> bool {
        if self.options.key_case_sensitive {
            key == expected.as_bytes()
        } else {
            key.eq_ignore_ascii_case(expected.as_bytes())
        }
    }

    fn skip_block(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut current = header.to_vec();
        while !frame.cursor.feof() && !current.is_empty() && current[0] != b' ' {
            let saved = (
                frame.cursor.pos,
                frame.cursor.file_eof,
                frame.cursor.next_line,
                frame.cursor.last_line,
            );
            let raw = match frame.cursor.fgets() {
                Some(line) => line,
                None => break,
            };
            let line = lfstrip(raw);
            if line.is_empty() {
                break;
            }
            if looks_like_block_header(&line) {
                frame.cursor.pos = saved.0;
                frame.cursor.file_eof = saved.1;
                frame.cursor.next_line = saved.2;
                frame.cursor.last_line = saved.3;
                break;
            }
            current = line;
        }
    }

    fn body_line(&self, frame: &mut Frame, current: &mut Vec<u8>) -> Option<Vec<u8>> {
        if frame.cursor.feof() || current.is_empty() || current[0] == b' ' {
            return None;
        }
        let raw = frame.cursor.fgets()?;
        let line = lfstrip(raw);
        if line.is_empty() {
            *current = line;
            return None;
        }
        *current = line.clone();
        Some(line)
    }

    // ------------------------------------------------------------------
    // Vanilla DeH blocks
    // ------------------------------------------------------------------

    fn deh_proc_thing(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut pos = 0;
        let _key = scan_token(header, &mut pos);
        let indexnum = match scan_i32(header, &mut pos) {
            Some(v) => v,
            None => {
                self.warn(frame, "Invalid Thing header");
                self.skip_block(frame, header);
                return;
            }
        };
        if indexnum < 1
            || ((indexnum as usize) > NUMMOBJTYPES && !self.options.extended_tables)
        {
            self.warn(frame, format!("Bad thing number {}", indexnum));
            self.skip_block(frame, header);
            return;
        }
        if (indexnum as usize) > NUMMOBJTYPES {
            self.deh_proc_extended_thing(frame, header, indexnum);
            return;
        }
        let idx = (indexnum - 1) as usize;

        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let key = pair.key.clone();
            if self.key_eq(&key, "Bits") {
                let bits = self.parse_thing_bits(frame, indexnum, &pair);
                self.tables.mobjinfo[idx].flags = bits;
                self.tables.mobj_flags_edited[idx] = true;
                continue;
            }

            if self.key_eq(&key, "ID #") {
                self.tables.mobjinfo[idx].doomednum = iv32(pair.value);
            } else if self.key_eq(&key, "Initial frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.mobjinfo[idx].spawnstate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Thing {} Initial frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Hit points") {
                self.tables.mobjinfo[idx].spawnhealth = iv32(pair.value);
            } else if self.key_eq(&key, "First moving frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.mobjinfo[idx].seestate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Thing {} First moving frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Alert sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.mobjinfo[idx].seesound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Alert sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Reaction time") {
                self.tables.mobjinfo[idx].reactiontime = iv32(pair.value);
            } else if self.key_eq(&key, "Attack sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.mobjinfo[idx].attacksound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Attack sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Injury frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.mobjinfo[idx].painstate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Thing {} Injury frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Pain chance") {
                self.tables.mobjinfo[idx].painchance = iv32(pair.value);
            } else if self.key_eq(&key, "Pain sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.mobjinfo[idx].painsound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Pain sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Close attack frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.mobjinfo[idx].meleestate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Thing {} Close attack frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Far attack frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.mobjinfo[idx].missilestate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Thing {} Far attack frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Death frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.mobjinfo[idx].deathstate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Thing {} Death frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Exploding frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.mobjinfo[idx].xdeathstate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Thing {} Exploding frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Death sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.mobjinfo[idx].deathsound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Death sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Speed") {
                self.tables.mobjinfo[idx].speed = iv32(pair.value);
            } else if self.key_eq(&key, "Width") {
                self.tables.mobjinfo[idx].radius = iv32(pair.value);
            } else if self.key_eq(&key, "Height") {
                self.tables.mobjinfo[idx].height = iv32(pair.value);
            } else if self.key_eq(&key, "Mass") {
                self.tables.mobjinfo[idx].mass = iv32(pair.value);
            } else if self.key_eq(&key, "Missile damage") {
                self.tables.mobjinfo[idx].damage = iv32(pair.value);
            } else if self.key_eq(&key, "Action sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.mobjinfo[idx].activesound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Action sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Respawn frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.mobjinfo[idx].raisestate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Thing {} Respawn frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Bits2")
                || self.key_eq(&key, "Dropped item")
                || self.key_eq(&key, "Infighting group")
                || self.key_eq(&key, "Projectile group")
                || self.key_eq(&key, "Splash group")
                || self.key_eq(&key, "MBF21 Bits")
                || self.key_eq(&key, "Rip sound")
                || self.key_eq(&key, "Fast speed")
                || self.key_eq(&key, "Melee range")
                || self.key_eq(&key, "Blood color")
            {
                self.warn(
                    frame,
                    format!(
                        "Thing {} field '{}' is deferred/unsupported and was ignored",
                        indexnum,
                        String::from_utf8_lossy(&key)
                    ),
                );
            } else {
                self.warn(
                    frame,
                    format!(
                        "Invalid thing string index for '{}'",
                        String::from_utf8_lossy(&key)
                    ),
                );
            }
        }
    }

    fn parse_thing_bits(&mut self, frame: &Frame, indexnum: i32, pair: &Pair) -> u32 {
        if pair.okrc == 1 {
            let raw_bits = pair.value as u32;
            let supported_mask = if self.options.boom_mobj_flags {
                0x8fff_ffff
            } else {
                0x0fff_ffff
            };
            let supported = raw_bits & supported_mask;
            if raw_bits & !supported_mask != 0 {
                self.warn(
                    frame,
                    format!(
                        "Thing {} Bits: deferred/unsupported flags 0x{:08X} ignored",
                        indexnum,
                        raw_bits & !supported_mask
                    ),
                );
            }
            return supported;
        }
        let mut translated = 0u32;
        let delimiters: &[u8] = if self.options.boom_bit_delimiters {
            b"+"
        } else {
            // DSDA `deh_getBitsDelims`: ",+| \t\f\r" (space included).
            b",+| \t\x0c\r"
        };
        for token in pair.strval.split(|b| delimiters.contains(b)) {
            if token.is_empty() {
                continue;
            }
            if let Some(flag) = DEH_MOBJ_FLAGS.iter().find(|f| {
                if self.options.key_case_sensitive {
                    token == f.name.as_bytes()
                } else {
                    token.eq_ignore_ascii_case(f.name.as_bytes())
                }
            }) {
                if flag.supported
                    || (self.options.boom_mobj_flags
                        && flag.value == crate::info::MF_TRANSLUCENT)
                {
                    translated |= flag.value;
                } else {
                    self.warn(
                        frame,
                        format!(
                            "Thing {} Bits: deferred/unsupported flag '{}' ignored",
                            indexnum, flag.name
                        ),
                    );
                }
            } else {
                self.warn(
                    frame,
                    format!(
                        "Thing {} Bits: unknown bit mnemonic '{}'",
                        indexnum,
                        String::from_utf8_lossy(token)
                    ),
                );
            }
        }
        translated
    }

    fn deh_proc_extended_thing(&mut self, frame: &mut Frame, header: &[u8], indexnum: i32) {
        let slot = self.tables.ensure_extended_mobj((indexnum - 1) as u32);

        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let key = pair.key.clone();
            if self.key_eq(&key, "Bits") {
                let bits = self.parse_thing_bits(frame, indexnum, &pair);
                self.tables.extended_mobjinfo[slot].flags = bits;
            } else if self.key_eq(&key, "ID #") {
                self.tables.extended_mobjinfo[slot].doomednum = iv32(pair.value);
            } else if self.key_eq(&key, "Initial frame") {
                self.tables.extended_mobjinfo[slot].spawnstate = iv32(pair.value);
            } else if self.key_eq(&key, "Hit points") {
                self.tables.extended_mobjinfo[slot].spawnhealth = iv32(pair.value);
            } else if self.key_eq(&key, "First moving frame") {
                self.tables.extended_mobjinfo[slot].seestate = iv32(pair.value);
            } else if self.key_eq(&key, "Alert sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.extended_mobjinfo[slot].seesound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Alert sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Reaction time") {
                self.tables.extended_mobjinfo[slot].reactiontime = iv32(pair.value);
            } else if self.key_eq(&key, "Attack sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.extended_mobjinfo[slot].attacksound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Attack sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Injury frame") {
                self.tables.extended_mobjinfo[slot].painstate = iv32(pair.value);
            } else if self.key_eq(&key, "Pain chance") {
                self.tables.extended_mobjinfo[slot].painchance = iv32(pair.value);
            } else if self.key_eq(&key, "Pain sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.extended_mobjinfo[slot].painsound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Pain sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Close attack frame") {
                self.tables.extended_mobjinfo[slot].meleestate = iv32(pair.value);
            } else if self.key_eq(&key, "Far attack frame") {
                self.tables.extended_mobjinfo[slot].missilestate = iv32(pair.value);
            } else if self.key_eq(&key, "Death frame") {
                self.tables.extended_mobjinfo[slot].deathstate = iv32(pair.value);
            } else if self.key_eq(&key, "Exploding frame") {
                self.tables.extended_mobjinfo[slot].xdeathstate = iv32(pair.value);
            } else if self.key_eq(&key, "Death sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.extended_mobjinfo[slot].deathsound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Death sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Speed") {
                self.tables.extended_mobjinfo[slot].speed = iv32(pair.value);
            } else if self.key_eq(&key, "Width") {
                self.tables.extended_mobjinfo[slot].radius = iv32(pair.value);
            } else if self.key_eq(&key, "Height") {
                self.tables.extended_mobjinfo[slot].height = iv32(pair.value);
            } else if self.key_eq(&key, "Mass") {
                self.tables.extended_mobjinfo[slot].mass = iv32(pair.value);
            } else if self.key_eq(&key, "Missile damage") {
                self.tables.extended_mobjinfo[slot].damage = iv32(pair.value);
            } else if self.key_eq(&key, "Action sound") {
                if let Some((_, sfx)) = valid_sfx(pair.value) {
                    self.tables.extended_mobjinfo[slot].activesound = sfx;
                } else {
                    self.warn(frame, format!("Thing {} Action sound out of range", indexnum));
                }
            } else if self.key_eq(&key, "Respawn frame") {
                self.tables.extended_mobjinfo[slot].raisestate = iv32(pair.value);
            } else if self.key_eq(&key, "Bits2")
                || self.key_eq(&key, "Dropped item")
                || self.key_eq(&key, "Infighting group")
                || self.key_eq(&key, "Projectile group")
                || self.key_eq(&key, "Splash group")
                || self.key_eq(&key, "MBF21 Bits")
                || self.key_eq(&key, "Rip sound")
                || self.key_eq(&key, "Fast speed")
                || self.key_eq(&key, "Melee range")
                || self.key_eq(&key, "Blood color")
            {
                self.warn(
                    frame,
                    format!(
                        "Thing {} field '{}' is deferred/unsupported and was ignored",
                        indexnum,
                        String::from_utf8_lossy(&key)
                    ),
                );
            } else {
                self.warn(
                    frame,
                    format!("Invalid thing string index for '{}'", String::from_utf8_lossy(&key)),
                );
            }
        }
    }

    fn deh_proc_frame(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut pos = 0;
        let _key = scan_token(header, &mut pos);
        let indexnum = match scan_i32(header, &mut pos) {
            Some(v) => v,
            None => {
                self.warn(frame, "Invalid Frame header");
                self.skip_block(frame, header);
                return;
            }
        };
        if indexnum < 0 {
            // DSDA returns before consuming the body when the frame is negative.
            self.warn(frame, format!("Frame number must be positive ({})", indexnum));
            return;
        }
        if (indexnum as usize) >= NUMSTATES {
            if self.options.extended_tables {
                self.deh_proc_extended_frame(frame, header, indexnum);
            } else {
                self.warn(frame, format!("Bad frame number {}", indexnum));
                self.skip_block(frame, header);
            }
            return;
        }
        let idx = indexnum as usize;

        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let key = pair.key.clone();
            if self.key_eq(&key, "Sprite number") {
                let v = iv32(pair.value);
                if v >= 0 && (v as usize) < NUMSPRITES {
                    if let Some(sprite) = sprite_from_index(v as u32) {
                        self.tables.states[idx].sprite = sprite;
                    }
                } else {
                    self.warn(frame, format!("Frame {} Sprite number out of range", indexnum));
                }
            } else if self.key_eq(&key, "Sprite subnumber") {
                self.tables.states[idx].frame = pair.value as u32;
            } else if self.key_eq(&key, "Duration") {
                self.tables.states[idx].tics = iv32(pair.value);
            } else if self.key_eq(&key, "Next frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.states[idx].nextstate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Frame {} Next frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Codep Frame") {
                // Not set in Frame deh block (DSDA nop).
            } else if self.key_eq(&key, "Unknown 1") {
                self.tables.state_misc1[idx] = iv32(pair.value);
            } else if self.key_eq(&key, "Unknown 2") {
                self.tables.state_misc2[idx] = iv32(pair.value);
            } else if self.key_eq(&key, "Args1")
                || self.key_eq(&key, "Args2")
                || self.key_eq(&key, "Args3")
                || self.key_eq(&key, "Args4")
                || self.key_eq(&key, "Args5")
                || self.key_eq(&key, "Args6")
                || self.key_eq(&key, "Args7")
                || self.key_eq(&key, "Args8")
                || self.key_eq(&key, "MBF21 Bits")
            {
                self.warn(
                    frame,
                    format!(
                        "Frame {} field '{}' is deferred/unsupported and was ignored",
                        indexnum,
                        String::from_utf8_lossy(&key)
                    ),
                );
            } else {
                self.warn(
                    frame,
                    format!(
                        "Invalid frame string index for '{}'",
                        String::from_utf8_lossy(&key)
                    ),
                );
            }
        }
    }

    fn deh_proc_extended_frame(&mut self, frame: &mut Frame, header: &[u8], indexnum: i32) {
        let slot = self.tables.ensure_extended_state(indexnum as u32);

        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let key = pair.key.clone();
            if self.key_eq(&key, "Sprite number") {
                self.tables.extended_states[slot].sprite = iv32(pair.value);
            } else if self.key_eq(&key, "Sprite subnumber") {
                self.tables.extended_states[slot].frame = pair.value as u32;
            } else if self.key_eq(&key, "Duration") {
                self.tables.extended_states[slot].tics = iv32(pair.value);
            } else if self.key_eq(&key, "Next frame") {
                self.tables.extended_states[slot].nextstate = iv32(pair.value);
            } else if self.key_eq(&key, "Codep Frame") {
                // Not set in Frame deh block (DSDA nop).
            } else if self.key_eq(&key, "Unknown 1") {
                self.tables.extended_states[slot].misc1 = iv32(pair.value);
            } else if self.key_eq(&key, "Unknown 2") {
                self.tables.extended_states[slot].misc2 = iv32(pair.value);
            } else if self.key_eq(&key, "Args1")
                || self.key_eq(&key, "Args2")
                || self.key_eq(&key, "Args3")
                || self.key_eq(&key, "Args4")
                || self.key_eq(&key, "Args5")
                || self.key_eq(&key, "Args6")
                || self.key_eq(&key, "Args7")
                || self.key_eq(&key, "Args8")
                || self.key_eq(&key, "MBF21 Bits")
            {
                self.warn(
                    frame,
                    format!(
                        "Frame {} field '{}' is deferred/unsupported and was ignored",
                        indexnum,
                        String::from_utf8_lossy(&key)
                    ),
                );
            } else {
                self.warn(
                    frame,
                    format!("Invalid frame string index for '{}'", String::from_utf8_lossy(&key)),
                );
            }
        }
    }

    fn deh_proc_pointer(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut pos = 0;
        let parsed = (|| {
            let _pointer = scan_token(header, &mut pos)?;
            let _dummy = scan_i32(header, &mut pos)?;
            skip_ws(header, &mut pos);
            if pos >= header.len() || header[pos] != b'(' {
                return None;
            }
            pos += 1;
            let _frame_key = scan_token(header, &mut pos)?;
            let target = scan_i32(header, &mut pos)?;
            Some(target)
        })();
        let indexnum = match parsed {
            Some(v) => v,
            None => {
                // DSDA returns before consuming the body on a malformed header.
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(header)));
                return;
            }
        };
        if indexnum < 0 {
            // DSDA returns before consuming the body on a negative target.
            self.warn(frame, format!("Pointer number must be positive ({})", indexnum));
            return;
        }
        if (indexnum as usize) >= NUMSTATES {
            self.warn(frame, format!("Bad pointer frame number {}", indexnum));
            self.skip_block(frame, header);
            return;
        }
        let target = indexnum as usize;

        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let key = pair.key.clone();
            if self.key_eq(&key, "Codep Frame") {
                if let Some(src) = valid_state(pair.value) {
                    let original = self.tables.original_actions[src];
                    self.tables.states[target].action = original;
                    self.tables.state_actions_modified[target] = true;
                } else {
                    self.warn(
                        frame,
                        format!("Pointer {} Codep Frame source out of range", indexnum),
                    );
                }
            } else {
                self.warn(
                    frame,
                    format!(
                        "Invalid frame pointer index for '{}' at {}",
                        String::from_utf8_lossy(&key),
                        pair.value
                    ),
                );
            }
        }
    }

    fn deh_proc_sounds(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut pos = 0;
        let _key = scan_token(header, &mut pos);
        let indexnum = match scan_i32(header, &mut pos) {
            Some(v) => v,
            None => {
                self.warn(frame, "Invalid Sound header");
                self.skip_block(frame, header);
                return;
            }
        };
        if indexnum < 0 || (indexnum as usize) >= NUM_SFX_NAMES {
            self.warn(frame, format!("Bad sound number {}", indexnum));
            self.skip_block(frame, header);
            return;
        }
        let idx = indexnum as usize;

        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let key = pair.key.clone();
            if self.key_eq(&key, "Offset")
                || self.key_eq(&key, "Zero/One")
                || self.key_eq(&key, "Zero 1")
                || self.key_eq(&key, "Zero 3")
                || self.key_eq(&key, "Zero 4")
                || self.key_eq(&key, "Neg. One 1")
                || self.key_eq(&key, "Neg. One 2")
            {
                // Recognized legacy fields ignored by DSDA.
            } else if self.key_eq(&key, "Value") {
                self.state.sfx_priority_override[idx] = Some(iv32(pair.value));
            } else if self.key_eq(&key, "Zero 2") {
                self.state.sfx_pitch_override[idx] = Some(iv32(pair.value));
            } else {
                self.warn(
                    frame,
                    format!(
                        "Invalid sound string index for '{}'",
                        String::from_utf8_lossy(&key)
                    ),
                );
            }
        }
    }

    fn deh_proc_ammo(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut pos = 0;
        let _key = scan_token(header, &mut pos);
        let indexnum = match scan_i32(header, &mut pos) {
            Some(v) => v,
            None => {
                self.warn(frame, "Invalid Ammo header");
                self.skip_block(frame, header);
                return;
            }
        };
        if indexnum < 0 || (indexnum as usize) >= self.tables.max_ammo.len() {
            self.warn(frame, format!("Bad ammo number {}", indexnum));
            self.skip_block(frame, header);
            return;
        }
        let idx = indexnum as usize;

        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let key = pair.key.clone();
            if self.key_eq(&key, "Max ammo") {
                self.tables.max_ammo[idx] = iv32(pair.value);
            } else if self.key_eq(&key, "Per ammo") {
                self.tables.clip_ammo[idx] = iv32(pair.value);
            } else {
                self.warn(
                    frame,
                    format!(
                        "Invalid ammo string index for '{}'",
                        String::from_utf8_lossy(&key)
                    ),
                );
            }
        }
    }

    fn deh_proc_weapon(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut pos = 0;
        let _key = scan_token(header, &mut pos);
        let indexnum = match scan_i32(header, &mut pos) {
            Some(v) => v,
            None => {
                self.warn(frame, "Invalid Weapon header");
                self.skip_block(frame, header);
                return;
            }
        };
        if indexnum < 0 || (indexnum as usize) >= self.tables.weaponinfo.len() {
            self.warn(frame, format!("Bad weapon number {}", indexnum));
            self.skip_block(frame, header);
            return;
        }
        let idx = indexnum as usize;

        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let key = pair.key.clone();
            if self.key_eq(&key, "Ammo type") {
                let v = iv32(pair.value);
                if (0..=3).contains(&v) {
                    self.tables.weaponinfo[idx].ammo = v as usize;
                } else if v == 5 {
                    // Vanilla DeH uses 5 for `am_noammo`; Vudu's collapsed
                    // internal enum stores no-ammo at index 4.
                    self.tables.weaponinfo[idx].ammo = AM_NOAMMO;
                } else if v == 4 {
                    // Vanilla `NUMAMMO` is not a valid ammo slot. DSDA leaves
                    // it as its merged `am_phoenixrod` alias; keep Vudu
                    // memory-safe by ignoring the invalid value.
                    self.warn(
                        frame,
                        format!("Weapon {} Ammo type 4 is invalid in Vanilla; ignored", indexnum),
                    );
                } else {
                    self.warn(frame, format!("Weapon {} Ammo type out of range", indexnum));
                }
            } else if self.key_eq(&key, "Deselect frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.weaponinfo[idx].upstate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Weapon {} Deselect frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Select frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.weaponinfo[idx].downstate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Weapon {} Select frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Bobbing frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.weaponinfo[idx].readystate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Weapon {} Bobbing frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Shooting frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.weaponinfo[idx].atkstate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Weapon {} Shooting frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Firing frame") {
                if let Some(s) = valid_state(pair.value) {
                    self.tables.weaponinfo[idx].flashstate = state_from_index(s as u32).unwrap();
                } else {
                    self.warn(frame, format!("Weapon {} Firing frame out of range", indexnum));
                }
            } else if self.key_eq(&key, "Ammo per shot") || self.key_eq(&key, "MBF21 Bits") {
                self.warn(
                    frame,
                    format!(
                        "Weapon {} field '{}' is deferred/unsupported and was ignored",
                        indexnum,
                        String::from_utf8_lossy(&key)
                    ),
                );
            } else {
                self.warn(
                    frame,
                    format!(
                        "Invalid weapon string index for '{}'",
                        String::from_utf8_lossy(&key)
                    ),
                );
            }
        }
    }

    fn deh_proc_sprite(&mut self, frame: &mut Frame, header: &[u8]) {
        self.warn(frame, "Legacy Sprite block is not supported; ignored");
        self.skip_block(frame, header);
    }

    fn deh_proc_cheat(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let mut value = pair.strval.clone();
            if let Some(ff) = value.iter().position(|&b| b == 0xff) {
                value.truncate(ff);
            }
            while value.first() == Some(&b' ') {
                value.remove(0);
            }
            match lookup_deh_cheat(&pair.key) {
                Some((canonical, targets)) => {
                    if targets.is_empty() {
                        self.warn(
                            frame,
                            format!("DeH cheat '{}' has no Vudu target; ignored", canonical),
                        );
                    } else {
                        for &target in targets {
                            self.state.cheat_patches.push(DehCheatPatch {
                                target,
                                deh_name: canonical.to_string(),
                                sequence: value.clone(),
                                applied: self.options.apply_cheats,
                            });
                        }
                    }
                }
                None => {
                    self.warn(
                        frame,
                        format!(
                            "Unknown DeH cheat name '{}'",
                            String::from_utf8_lossy(&pair.key)
                        ),
                    );
                }
            }
        }
    }

    fn deh_proc_misc(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let key = pair.key.clone();
            let value = iv32(pair.value);
            if self.key_eq(&key, "Initial Health") {
                self.tables.misc.initial_health = value;
            } else if self.key_eq(&key, "Initial Bullets") {
                self.tables.misc.initial_bullets = value;
            } else if self.key_eq(&key, "Max Health") {
                self.tables.misc.max_health_modified = true;
                self.tables.misc.raw_max_health = value;
            } else if self.key_eq(&key, "Max Armor") {
                self.tables.misc.max_armor = value;
            } else if self.key_eq(&key, "Green Armor Class") {
                self.tables.misc.green_armor_class = value;
            } else if self.key_eq(&key, "Blue Armor Class") {
                self.tables.misc.blue_armor_class = value;
            } else if self.key_eq(&key, "Max Soulsphere") {
                self.tables.misc.max_soul_modified = true;
                self.tables.misc.raw_max_soul = value;
            } else if self.key_eq(&key, "Soulsphere Health") {
                self.tables.misc.soul_health = value;
            } else if self.key_eq(&key, "Megasphere Health") {
                self.tables.misc.mega_health_modified = true;
                self.tables.misc.raw_mega_health = value;
            } else if self.key_eq(&key, "God Mode Health") {
                self.tables.misc.god_health = value;
            } else if self.key_eq(&key, "IDFA Armor") {
                self.tables.misc.idfa_armor = value;
            } else if self.key_eq(&key, "IDFA Armor Class") {
                self.tables.misc.idfa_armor_class = value;
            } else if self.key_eq(&key, "IDKFA Armor") {
                self.tables.misc.idkfa_armor = value;
            } else if self.key_eq(&key, "IDKFA Armor Class") {
                self.tables.misc.idkfa_armor_class = value;
            } else if self.key_eq(&key, "BFG Cells/Shot") {
                self.tables.misc.bfg_cells = value;
                self.tables.weaponinfo[WP_BFG].ammo_per_shot = value;
            } else if self.key_eq(&key, "Monsters Infight") {
                if pair.value == 202 {
                    self.tables.misc.monsters_infight = 0;
                } else if pair.value == 221 {
                    self.tables.misc.monsters_infight = 1;
                } else {
                    self.warn(
                        frame,
                        format!("Invalid value for 'Monsters Infight': {}", pair.value),
                    );
                }
            } else {
                self.warn(
                    frame,
                    format!(
                        "Invalid misc item string index for '{}'",
                        String::from_utf8_lossy(&key)
                    ),
                );
            }
        }
    }

    fn deh_proc_text(&mut self, frame: &mut Frame, header: &[u8]) {
        if self.includenotext {
            let mut current = header.to_vec();
            while !frame.cursor.feof() && !current.is_empty() && current[0] != b' ' {
                match frame.cursor.fgets() {
                    Some(raw) => current = raw,
                    None => break,
                }
            }
            return;
        }

        let mut pos = 0;
        let _key = scan_token(header, &mut pos);
        let parsed = (|| {
            let from = scan_i32(header, &mut pos)?;
            let to = scan_i32(header, &mut pos)?;
            Some((from, to))
        })();
        let (fromlen, tolen) = match parsed {
            Some((f, t)) if f >= 0 && t >= 0 => {
                let sum = f as i64 + t as i64;
                if sum > (DEH_BUFFERMAX as i64 * 2 - 1) {
                    self.warn(frame, "Text lengths exceed DSDA buffer limit");
                    return;
                }
                (f as usize, t as usize)
            }
            _ => {
                self.warn(frame, "Invalid Text header");
                return;
            }
        };

        let total = fromlen + tolen;
        let mut raw = Vec::with_capacity(total);
        while raw.len() < total {
            match frame.cursor.fgetc() {
                Some(b) => {
                    if b != b'\r' {
                        raw.push(b);
                    }
                }
                None => break,
            }
        }
        let body_len = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        let body = &raw[..body_len];

        let mut found = false;

        if fromlen == 4 && tolen == 4 && body.len() >= 4 {
            let key = &body[..4];
            let mut match_idx = None;
            for i in 0..NUMSPRITES {
                let current = &self.state.sprite_current[i];
                if !self.state.sprite_text_edited[i]
                    && c_strncasecmp_eq(current, key, 4)
                {
                    self.state.sprite_text_edited[i] = true;
                    match_idx = Some(i);
                    break;
                }
            }
            if let Some(i) = match_idx {
                if body.len() >= fromlen + tolen {
                    let mut candidate = [0u8; 4];
                    candidate.copy_from_slice(&body[fromlen..fromlen + tolen]);
                    self.state.sprite_current[i] = candidate;
                    self.tables.sprnames[i] = candidate;
                    found = true;
                } else {
                    self.warn(frame, "Text sprite replacement is truncated");
                    return;
                }
            }
        }

        if !found && fromlen < 7 && tolen < 7 && body.len() >= fromlen {
            let key = &body[..fromlen];
            let mut sfx_match = None;
            for i in 1..NUM_SFX_NAMES {
                if !self.state.sfx_text_edited[i]
                    && self.state.sfx_current[i].len() == fromlen
                    && c_strncasecmp_eq(&self.state.sfx_current[i], key, fromlen)
                {
                    self.state.sfx_text_edited[i] = true;
                    sfx_match = Some(i);
                    break;
                }
            }
            if let Some(i) = sfx_match {
                let replacement = body[fromlen..].to_vec();
                self.state.sfx_current[i] = replacement;
                self.state.mark_sfx_names_modified();
                self.tables.sfx_names = self.state.sfx_current.clone();
                found = true;
            } else {
                let mut music_match = None;
                for i in 1..NUM_MUSIC_NAMES {
                    if !self.state.music_text_edited[i]
                        && self.state.music_current[i].len() == fromlen
                        && c_strncasecmp_eq(&self.state.music_current[i], key, fromlen)
                    {
                        self.state.music_text_edited[i] = true;
                        music_match = Some(i);
                        break;
                    }
                }
                if let Some(i) = music_match {
                    let replacement = body[fromlen..].to_vec();
                    self.state.music_current[i] = replacement;
                    self.state.mark_music_names_modified();
                    self.tables.music_names = self.state.music_current.clone();
                    found = true;
                }
            }
        }

        if !found {
            if fromlen > body.len() {
                self.warn(frame, "Text from length exceeds available body");
                return;
            }
            let lookfor = &body[..fromlen];
            let newstring = convert_newlines(&body[fromlen..]);
            let matched_key = self
                .state
                .strings
                .iter()
                .position(|entry| ascii_equals_ci(&entry.original, lookfor));
            if let Some(idx) = matched_key {
                self.state.strings[idx].current = newstring;
            } else if !lookfor.is_empty() {
                // Chocolate accepts old-style Text replacements for arbitrary
                // executable strings (startup/copyright banners, CLI messages,
                // etc.) even when they are not BEX string keys. Preserve them
                // in patch order instead of rejecting valid legacy patches.
                if let Some(entry) = self
                    .state
                    .legacy_text
                    .iter_mut()
                    .find(|entry| ascii_equals_ci(&entry.original, lookfor))
                {
                    entry.current = newstring;
                } else {
                    self.state.legacy_text.push(DehTextReplacement {
                        original: lookfor.to_vec(),
                        current: newstring,
                    });
                }
            } else {
                self.warn(
                    frame,
                    "Could not find string '' for old-style Text replacement",
                );
            }
        }
    }

    // ------------------------------------------------------------------
    // BEX blocks
    // ------------------------------------------------------------------

    fn deh_proc_strings(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut hold: Vec<u8> = Vec::new();
        let mut key: Vec<u8> = Vec::new();
        let mut current = header.to_vec();
        while !frame.cursor.feof() && !current.is_empty() {
            let raw = match frame.cursor.fgets() {
                Some(raw) => raw,
                None => break,
            };
            if raw.first() == Some(&b'#') {
                current = raw;
                continue;
            }
            let line = lfstrip(raw);
            if line.is_empty() && hold.is_empty() {
                break;
            }

            if hold.is_empty() {
                let pair = parse_pair(&line);
                if pair.okrc == 0 {
                    self.warn(
                        frame,
                        format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)),
                    );
                    current = line;
                    continue;
                }
                key = pair.key;
                hold.extend_from_slice(lstrip(&pair.strval));
            } else {
                hold.extend_from_slice(lstrip(&line));
            }
            rstrip_in_place(&mut hold);

            if hold.last() == Some(&b'\\') {
                hold.pop();
                current = line;
                continue;
            }

            if !hold.is_empty() {
                let matched = self.state.strings.iter_mut().find(|entry| {
                    entry.key.len() == key.len()
                        && entry.key.as_bytes().eq_ignore_ascii_case(&key)
                });
                if let Some(entry) = matched {
                    entry.current = convert_newlines(&hold);
                } else {
                    self.warn(
                        frame,
                        format!(
                            "Invalid string key '{}', substitution skipped",
                            String::from_utf8_lossy(&key)
                        ),
                    );
                }
                hold.clear();
            }
            current = line;
        }
    }

    fn deh_proc_pars(&mut self, frame: &mut Frame, header: &[u8]) {
        fn parse_par_values(line: &[u8], max_values: usize) -> Option<Vec<i32>> {
            if !line.starts_with(b"par") {
                return None;
            }
            let mut pos = 3usize;
            let mut values = Vec::with_capacity(max_values);
            for _ in 0..max_values {
                let v = scan_i32(line, &mut pos)?;
                values.push(v);
            }
            Some(values)
        }

        let mut current = header.to_vec();
        while !frame.cursor.feof() && !current.is_empty() && current[0] != b' ' {
            let raw = match frame.cursor.fgets() {
                Some(line) => line,
                None => break,
            };
            let mut line = raw;
            to_ascii_lowercase(&mut line);
            let line = lfstrip(line);
            if line.is_empty() {
                break;
            }
            current = line.clone();

            if let Some(values) = parse_par_values(&line, 3) {
                let episode = values[0];
                let level = values[1];
                let partime = values[2];
                if episode < 1 || episode > 3 || level < 1 || level > 9 {
                    self.warn(frame, format!("Invalid ExMx values E{}M{}", episode, level));
                } else {
                    self.tables.pars[episode as usize][level as usize] = partime;
                    self.state.pars_modified = true;
                }
            } else if let Some(values) = parse_par_values(&line, 2) {
                let level = values[0];
                let partime = values[1];
                if level < 1 || level > 32 {
                    self.warn(frame, format!("Invalid MAPnn value MAP{}", level));
                } else {
                    self.tables.cpars[(level - 1) as usize] = partime;
                    self.state.pars_modified = true;
                }
            } else {
                self.warn(
                    frame,
                    format!(
                        "Invalid par time setting string: {}",
                        String::from_utf8_lossy(&line)
                    ),
                );
            }
        }
    }

    fn deh_proc_bex_code_pointers(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut current = header.to_vec();
        while let Some(line) = self.body_line(frame, &mut current) {
            let mut pos = 0;
            let parsed = (|| {
                let key = scan_token(&line, &mut pos)?;
                let index = scan_i32(&line, &mut pos)?;
                skip_ws(&line, &mut pos);
                if pos >= line.len() || line[pos] != b'=' {
                    return None;
                }
                pos += 1;
                let mnemonic = scan_token(&line, &mut pos)?;
                Some((key, index, mnemonic))
            })();
            let (key, indexnum, mnemonic) = match parsed {
                Some(v) => v,
                None => {
                    self.warn(
                        frame,
                        format!(
                            "Invalid BEX codepointer line - must start with 'FRAME': '{}'",
                            String::from_utf8_lossy(&line)
                        ),
                    );
                    return;
                }
            };
            if !key.eq_ignore_ascii_case(b"FRAME") {
                self.warn(
                    frame,
                    format!(
                        "Invalid BEX codepointer line - must start with 'FRAME': '{}'",
                        String::from_utf8_lossy(&line)
                    ),
                );
                return;
            }
            if indexnum < 0 {
                self.warn(frame, format!("Bad codepointer frame index {}", indexnum));
                return;
            }
            if (indexnum as usize) >= NUMSTATES {
                // DSDA expands its state array here; Vudu rejects the index
                // safely and keeps parsing the remaining lines in the block.
                self.warn(frame, format!("Bad codepointer frame index {}", indexnum));
                continue;
            }
            let mut full_name = Vec::with_capacity(2 + mnemonic.len());
            full_name.extend_from_slice(b"A_");
            full_name.extend_from_slice(lstrip(&mnemonic));
            match lookup_bex_pointer(&full_name) {
                BexPointerLookup::Supported(action) => {
                    self.tables.states[indexnum as usize].action = action;
                    self.tables.state_actions_modified[indexnum as usize] = true;
                }
                BexPointerLookup::Unsupported => {
                    self.warn(
                        frame,
                        format!(
                            "Deferred/unsupported BEX codepointer '{}' ignored",
                            String::from_utf8_lossy(&full_name)
                        ),
                    );
                }
                BexPointerLookup::Invalid => {
                    self.warn(
                        frame,
                        format!(
                            "Invalid frame pointer mnemonic '{}' at {}",
                            String::from_utf8_lossy(&mnemonic),
                            indexnum
                        ),
                    );
                }
            }
        }
    }

    fn deh_proc_helper(&mut self, frame: &mut Frame, header: &[u8]) {
        self.warn(frame, "[HELPER] block is deferred/unsupported and was ignored");
        self.skip_block(frame, header);
    }

    fn match_original_sprite(&self, key: &[u8]) -> Option<usize> {
        (0..NUMSPRITES).find(|&i| c_strncasecmp_eq(&self.state.sprite_original[i], key, 4))
    }

    fn deh_proc_bex_sprites(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut current = header.to_vec();
        while !frame.cursor.feof() && !current.is_empty() && current[0] != b' ' {
            let raw = match frame.cursor.fgets() {
                Some(raw) => raw,
                None => break,
            };
            if raw.first() == Some(&b'#') {
                current = raw;
                continue;
            }
            let line = lfstrip(raw);
            if line.is_empty() {
                break;
            }
            current = line.clone();

            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let val = lstrip(&pair.strval);
            if val.len() < 4 {
                self.warn(
                    frame,
                    format!("Bad length for sprite name '{}'", String::from_utf8_lossy(val)),
                );
                continue;
            }
            let mut candidate = [0u8; 4];
            candidate.copy_from_slice(&val[..4]);

            let matched = if let Some(i) = self.match_original_sprite(&pair.key) {
                Some(i)
            } else if !pair.key.is_empty() && pair.key.iter().all(|b| b.is_ascii_digit()) {
                let mut n: usize = 0;
                let mut ok = true;
                for &b in &pair.key {
                    match n.checked_mul(10).and_then(|v| v.checked_add((b - b'0') as usize)) {
                        Some(v) => n = v,
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok && n < NUMSPRITES {
                    Some(n)
                } else {
                    self.warn(frame, format!("Sprite index out of range for '{}'", String::from_utf8_lossy(&pair.key)));
                    continue;
                }
            } else {
                None
            };

            match matched {
                Some(i) => {
                    self.state.sprite_current[i] = candidate;
                    self.tables.sprnames[i] = candidate;
                }
                None => {
                    self.warn(
                        frame,
                        format!(
                            "Unknown sprite name '{}'",
                            String::from_utf8_lossy(&pair.key)
                        ),
                    );
                }
            }
        }
    }

    fn match_original_sfx(&self, key: &[u8]) -> Option<usize> {
        (1..NUM_SFX_NAMES)
            .find(|&i| c_strncasecmp_eq(&self.state.sfx_original[i], key, 6))
    }

    fn deh_proc_bex_sounds(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut current = header.to_vec();
        while !frame.cursor.feof() && !current.is_empty() && current[0] != b' ' {
            let raw = match frame.cursor.fgets() {
                Some(raw) => raw,
                None => break,
            };
            if raw.first() == Some(&b'#') {
                current = raw;
                continue;
            }
            let line = lfstrip(raw);
            if line.is_empty() {
                break;
            }
            current = line.clone();

            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let val = lstrip(&pair.strval);
            if val.is_empty() {
                self.warn(frame, "Bad length for sound name ''");
                continue;
            }
            let candidate = val[..val.len().min(6)].to_vec();

            let matched = if let Some(i) = self.match_original_sfx(&pair.key) {
                Some(i)
            } else if !pair.key.is_empty() && pair.key.iter().all(|b| b.is_ascii_digit()) {
                let mut n: usize = 0;
                let mut ok = true;
                for &b in &pair.key {
                    match n.checked_mul(10).and_then(|v| v.checked_add((b - b'0') as usize)) {
                        Some(v) => n = v,
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok && n < NUM_SFX_NAMES {
                    Some(n)
                } else {
                    self.warn(frame, format!("Sound index out of range for '{}'", String::from_utf8_lossy(&pair.key)));
                    continue;
                }
            } else {
                None
            };

            match matched {
                Some(i) => {
                    self.state.sfx_current[i] = candidate;
                    self.state.mark_sfx_names_modified();
                    self.tables.sfx_names = self.state.sfx_current.clone();
                }
                None => {
                    self.warn(
                        frame,
                        format!(
                            "Unknown sound name '{}'",
                            String::from_utf8_lossy(&pair.key)
                        ),
                    );
                }
            }
        }
    }

    fn match_original_music(&self, key: &[u8]) -> Option<usize> {
        (1..NUM_MUSIC_NAMES)
            .find(|&i| c_strncasecmp_eq(&self.state.music_original[i], key, 6))
    }

    fn deh_proc_bex_music(&mut self, frame: &mut Frame, header: &[u8]) {
        let mut current = header.to_vec();
        while !frame.cursor.feof() && !current.is_empty() && current[0] != b' ' {
            let raw = match frame.cursor.fgets() {
                Some(raw) => raw,
                None => break,
            };
            if raw.first() == Some(&b'#') {
                current = raw;
                continue;
            }
            let line = lfstrip(raw);
            if line.is_empty() {
                break;
            }
            current = line.clone();

            let pair = parse_pair(&line);
            if pair.okrc == 0 {
                self.warn(frame, format!("Bad data pair in '{}'", String::from_utf8_lossy(&line)));
                continue;
            }
            let val = lstrip(&pair.strval);
            if val.is_empty() {
                self.warn(frame, "Bad length for music name ''");
                continue;
            }
            let candidate = val[..val.len().min(6)].to_vec();

            match self.match_original_music(&pair.key) {
                Some(i) => {
                    self.state.music_current[i] = candidate;
                    self.state.mark_music_names_modified();
                    self.tables.music_names = self.state.music_current.clone();
                }
                None => {
                    self.warn(
                        frame,
                        format!(
                            "Unknown music name '{}'",
                            String::from_utf8_lossy(&pair.key)
                        ),
                    );
                }
            }
        }
    }

    fn deh_proc_error(&mut self, frame: &mut Frame, header: &[u8]) {
        if is_deh_metadata_line(header) {
            return;
        }
        self.warn(
            frame,
            format!("Unmatched block: '{}'", String::from_utf8_lossy(header)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deh::DehState;
    use crate::game_tables::GameTables;
    use crate::info::{
        Action, MobjType, StateNum, MF_COUNTKILL, MF_NOSECTOR, MF_SHOOTABLE, MF_SOLID, MF_SPECIAL,
    };
    use crate::weapons::{AM_CLIP, AM_NOAMMO};

    fn fixture(name: &str) -> &'static [u8] {
        match name {
            "vanilla_core.deh" => {
                &include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/deh/vanilla_core.deh"))[..]
            }
            "bex_strings_pars.deh" => {
                &include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/deh/bex_strings_pars.deh"))[..]
            }
            "bex_codeptr.deh" => {
                &include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/deh/bex_codeptr.deh"))[..]
            }
            "bex_names.deh" => {
                &include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/deh/bex_names.deh"))[..]
            }
            "include_child.deh" => {
                &include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/deh/include_child.deh"))[..]
            }
            "include_plain_main.deh" => {
                &include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/deh/include_plain_main.deh"))[..]
            }
            "include_notext_main.deh" => {
                &include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/deh/include_notext_main.deh"))[..]
            }
            _ => panic!("unknown fixture"),
        }
    }

    fn apply(state: &mut DehState, tables: &mut GameTables, name: &str) -> DehApplyReport {
        let data = fixture(name);
        state.apply_source(
            tables,
            DehSource::file(name, data),
            None,
            &DehParserOptions::vanilla(),
        )
    }

    struct MapResolver {
        files: Vec<(String, Vec<u8>)>,
    }

    impl DehIncludeResolver for MapResolver {
        fn resolve(
            &mut self,
            _from: &DehSourceInfo<'_>,
            requested_path: &[u8],
        ) -> Option<DehIncludeFile> {
            let wanted = String::from_utf8_lossy(requested_path);
            self.files
                .iter()
                .find(|(name, _)| name.as_str() == wanted.as_ref())
                .map(|(name, data)| DehIncludeFile {
                    id: name.clone(),
                    data: data.clone(),
                })
        }
    }

    #[test]
    fn vanilla_fixture_mutates_expected_tables() {
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let report = apply(&mut state, &mut tables, "vanilla_core.deh");
        assert_eq!(report.sources_processed, 1);
        assert_eq!(
            tables.mobjinfo[MobjType::MT_SHOTGUY as usize].spawnhealth,
            45
        );
        assert_eq!(tables.mobjinfo[MobjType::MT_SHOTGUY as usize].speed, 10);
        assert_eq!(tables.mobjinfo[MobjType::MT_SHOTGUY as usize].damage, 5);
        assert_eq!(
            tables.mobjinfo[MobjType::MT_SHOTGUY as usize].flags,
            MF_SPECIAL | MF_SOLID | MF_COUNTKILL
        );
        assert!(tables.mobj_flags_edited[MobjType::MT_SHOTGUY as usize]);
        assert_eq!(tables.states[22].tics, 2);
        assert_eq!(tables.state_misc1[22], 7);
        assert_eq!(tables.state_misc2[22], -3);
        assert_eq!(
            tables.states[21].action,
            tables.original_actions[14]
        );
        assert!(tables.state_actions_modified[21]);
        assert_eq!(state.sfx_priority(1), Some(96));
        assert_eq!(state.sfx_pitch(1), Some(0));
        assert_eq!(tables.max_ammo[0], 250);
        assert_eq!(tables.clip_ammo[0], 12);
        assert_eq!(tables.weaponinfo[2].ammo, 0);
        assert_eq!(tables.weaponinfo[2].upstate, StateNum::S_SGUNDOWN);
        assert_eq!(tables.weaponinfo[2].downstate, StateNum::S_SGUNUP);
        assert_eq!(tables.misc.initial_health, 125);
        assert_eq!(tables.misc.initial_bullets, 60);
        assert_eq!(tables.misc.max_health, 125);
        assert_eq!(tables.misc.max_health_bonus, 250);
        assert_eq!(tables.misc.max_soul, 225);
        assert_eq!(tables.misc.mega_health, 225);
        assert_eq!(tables.misc.monsters_infight, 1);
        assert_eq!(tables.misc.bfg_cells, 50);
        assert_eq!(tables.weaponinfo[WP_BFG].ammo_per_shot, 50);
        assert_eq!(state.current_string(b"GOTARMOR"), Some(b"Picked up the DEH armor.".as_slice()));
        assert_eq!(state.cheat_patches.len(), 3);
        assert!(tables.deh_active);
        assert_ne!(tables.deh_fingerprint, 0);
    }

    #[test]
    fn bex_fixtures_apply() {
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let report = apply(&mut state, &mut tables, "bex_strings_pars.deh");
        assert_eq!(report.sources_processed, 1);
        assert_eq!(state.current_string(b"GOTARMOR"), Some(b"DeH armor!".as_slice()));
        assert_eq!(state.current_string(b"STSTR_FAADDED"), Some(b"Ammo (no keys) Added by BEX".as_slice()));
        assert_eq!(tables.pars[1][1], 45);
        assert_eq!(tables.cpars[0], 30);
        assert!(state.pars_modified);
        assert!(state
            .diagnostics
            .iter()
            .any(|d| d.message.contains("STSTR_ITALIC")));

        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let _ = apply(&mut state, &mut tables, "bex_codeptr.deh");
        assert_eq!(tables.states[21].action, Action::A_WeaponReady);
        assert!(tables.state_actions_modified[21]);

        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let _ = apply(&mut state, &mut tables, "bex_names.deh");
        assert_eq!(state.sprite_name(0), Some(*b"POSS"));
        assert_eq!(tables.sprnames[0], *b"POSS");
        assert_eq!(state.sfx_name(1), Some(b"shotgu".as_slice()));
        assert_eq!(state.music_name(1), Some(b"e1m2".as_slice()));
        assert_eq!(tables.sfx_names[1], b"shotgu".to_vec());
        assert_eq!(tables.music_names[1], b"e1m2".to_vec());
    }

    #[test]
    fn include_and_notext_apply() {
        let mut resolver = MapResolver {
            files: vec![(
                "include_child.deh".to_string(),
                fixture("include_child.deh").to_vec(),
            )],
        };
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = fixture("include_plain_main.deh");
        let report = state.apply_source(
            &mut tables,
            DehSource::file("include_plain_main.deh", data),
            Some(&mut resolver),
            &DehParserOptions::vanilla(),
        );
        assert_eq!(report.sources_processed, 2);
        assert_eq!(tables.misc.initial_health, 160);
        assert_eq!(
            state.current_string(b"GOTARMOR"),
            Some(b"Picked up the BEX armor.".as_slice())
        );

        let mut resolver = MapResolver {
            files: vec![(
                "include_child.deh".to_string(),
                fixture("include_child.deh").to_vec(),
            )],
        };
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = fixture("include_notext_main.deh");
        let report = state.apply_source(
            &mut tables,
            DehSource::file("include_notext_main.deh", data),
            Some(&mut resolver),
            &DehParserOptions::vanilla(),
        );
        assert_eq!(report.sources_processed, 2);
        assert_eq!(tables.misc.initial_health, 160);
        assert_eq!(
            state.current_string(b"GOTARMOR"),
            Some(b"Picked up the armor.".as_slice())
        );
    }

    #[test]
    fn lump_include_is_rejected_and_quirk_helpers_match() {
        assert_eq!(str_to_int(b" 0x1f"), Some(31));
        assert_eq!(str_to_int(b" 010"), Some(8));
        assert_eq!(str_to_int(b" -3"), Some(-3));
        assert_eq!(str_to_int(b" 12xyz"), Some(12));
        assert_eq!(str_to_int(b" nope"), None);
        assert_eq!(parse_pair(b"Key = 12").key.as_slice(), b"Key".as_slice());
        assert_eq!(parse_pair(b"Key = 12").okrc, 1);
        assert_eq!(parse_pair(b"Key = 12").value, 12);
        assert_eq!(parse_pair(b"Key = abc").okrc, 2);
        assert_eq!(parse_pair(b"Key=abc").key.as_slice(), b"Ke".as_slice());
        assert_eq!(parse_pair(b"Key =").okrc, 2);
        // `deh_GetData` only scans DEH_MAXKEYLEN (32) bytes and always drops
        // the final buffered character before the `=`.
        let long_key = parse_pair(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ123456=7");
        assert_eq!(
            long_key.key.as_slice(),
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZ12345".as_slice()
        );
        assert_eq!(long_key.okrc, 1);
        assert_eq!(long_key.value, 7);

        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"INCLUDE child.deh\nMisc 0\nInitial Health = 120\n";
        let mut resolver = MapResolver { files: Vec::new() };
        let report = state.apply_source(
            &mut tables,
            DehSource::lump("WAD:DEHACKED", data),
            Some(&mut resolver),
            &DehParserOptions::vanilla(),
        );
        assert_eq!(report.sources_processed, 1);
        assert_eq!(tables.misc.initial_health, 120);
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("included from wads")));
    }

    #[test]
    fn malformed_and_range_checks_are_safe() {
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        // Malformed/out-of-range headers must not consume the next top-level
        // block even when the blank separator is missing.
        let data = b"Thing 9999\nHit points = 1\nMisc 0\nInitial Health = 140\n\nFrame -1\nDuration = 2\nAmmo 0\nMax ammo = 333\n\nFrame 9999\nDuration = 2\nMisc 0\nInitial Health = 150\n\nPointer bad\nCodep Frame = 1\nMisc 0\nInitial Health = 161\n\nText -2 5\n";

        let report = state.apply_source(
            &mut tables,
            DehSource::file("malformed.deh", data),
            None,
            &DehParserOptions::vanilla(),
        );
        assert_eq!(report.sources_processed, 1);
        assert_eq!(tables.misc.initial_health, 161);
        assert_eq!(tables.max_ammo[0], 333);
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("Bad thing number 9999")));
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("Frame number must be positive")));
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("Bad frame number 9999")));
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("Bad data pair in 'Pointer bad'")));
    }

    #[test]
    fn extended_thing_and_frame_tables_are_parsed_only_when_enabled() {
        let data = b"Thing 151 (White Flower)\nID # = 150\nWidth = 1048576\nHeight = 1048576\nInitial frame = 1100\n\nFrame 1100\nSprite number = 146\nNext frame = 0\n\nThing 152 (White Shrub)\nID # = 151\nWidth = 4194304\nInitial frame = 1101\n\nFrame 1101\nSprite number = 147\nNext frame = 0\n";

        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let mut options = DehParserOptions::vanilla();
        options.extended_tables = true;
        let report = state.apply_source(
            &mut tables,
            DehSource::lump("ext.deh", data),
            None,
            &options,
        );
        assert!(
            report.new_diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            report.new_diagnostics
        );
        assert_eq!(tables.extended_mobjinfo.len(), 2);
        assert_eq!(tables.extended_mobjinfo[0].deh_index, 150);
        assert_eq!(tables.extended_mobjinfo[0].doomednum, 150);
        assert_eq!(tables.extended_mobjinfo[0].spawnstate, 1100);
        assert_eq!(tables.extended_mobjinfo[0].radius, 1048576);
        assert_eq!(tables.extended_mobjinfo[1].doomednum, 151);
        assert_eq!(tables.extended_mobjinfo[1].spawnstate, 1101);
        assert_eq!(tables.extended_mobjinfo[1].radius, 4194304);
        assert_eq!(tables.extended_states.len(), 2);
        assert_eq!(tables.extended_states[0].deh_index, 1100);
        assert_eq!(tables.extended_states[0].sprite, 146);
        assert_eq!(tables.extended_states[0].tics, -1);
        assert_eq!(tables.extended_states[0].nextstate, 0);
        assert_eq!(tables.extended_states[1].deh_index, 1101);
        assert_eq!(tables.extended_states[1].sprite, 147);
        assert_eq!(tables.extended_spawn_tics(1100, false), -1);

        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let report = state.apply_source(
            &mut tables,
            DehSource::lump("ext.deh", data),
            None,
            &DehParserOptions::vanilla(),
        );
        assert!(tables.extended_mobjinfo.is_empty());
        assert!(tables.extended_states.is_empty());
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("Bad thing number 151")));
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("Bad frame number 1100")));
    }

    #[test]
    fn standard_headers_are_silent_and_legacy_text_and_player_position_apply() {
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"Patch File for DeHackEd v3.0\n\n# comment\n\nDoom version = 19\nPatch format = 6\n\nCheat 0\nPlayer Position = knight\n\nText 11 9\n-nomonsters-nocybers\n\nText 11 7\n-nomonsters-knight\n";
        let mut options = DehParserOptions::vanilla();
        options.apply_cheats = true;
        let report = state.apply_source(
            &mut tables,
            DehSource::file("legacy.deh", data),
            None,
            &options,
        );
        assert!(
            report.new_diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            report.new_diagnostics
        );
        assert!(state.legacy_text_current(b"-nomonsters") == Some(b"-knight".as_slice()));
        assert_eq!(state.legacy_text.len(), 1);
        assert!(state.cheat_patches.iter().any(|patch| {
            patch.target == crate::deh::DehCheatTarget::MyPos
                && patch.sequence == b"knight"
        }));
    }

    #[test]
    fn malformed_unmatched_lines_still_diagnose() {
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let report = state.apply_source(
            &mut tables,
            DehSource::file("stray.deh", b"bogus line\n"),
            None,
            &DehParserOptions::vanilla(),
        );
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("Unmatched block: 'bogus line'")));
    }

    #[test]
    fn bit_delimiters_and_weapon_ammo_mapping() {
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"Thing 1\nBits = SOLID SHOOTABLE + NOSECTOR\n";
        let _ = state.apply_source(
            &mut tables,
            DehSource::file("bits.deh", data),
            None,
            &DehParserOptions::vanilla(),
        );
        assert_eq!(
            tables.mobjinfo[0].flags,
            MF_SOLID | MF_SHOOTABLE | MF_NOSECTOR
        );
        assert!(tables.mobj_flags_edited[0]);

        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let mut options = DehParserOptions::vanilla();
        options.boom_bit_delimiters = true;
        // Boom-mode `strtok(strval, "+")` leaves a space after `=` attached
        // to the first token; exact `strcmp` then rejects " SOLID".
        let data = b"Thing 1\nBits = SOLID+SHOOTABLE\n";
        let _ = state.apply_source(
            &mut tables,
            DehSource::file("boom_bits_space.deh", data),
            None,
            &options,
        );
        assert_eq!(tables.mobjinfo[0].flags, MF_SHOOTABLE);

        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"Thing 1\nBits =SOLID+SHOOTABLE\n";
        let _ = state.apply_source(
            &mut tables,
            DehSource::file("boom_bits.deh", data),
            None,
            &options,
        );
        assert_eq!(tables.mobjinfo[0].flags, MF_SOLID | MF_SHOOTABLE);

        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"Weapon 1\nAmmo type = 4\n";
        let report = state.apply_source(
            &mut tables,
            DehSource::file("ammo4.deh", data),
            None,
            &DehParserOptions::vanilla(),
        );
        assert_eq!(tables.weaponinfo[1].ammo, AM_CLIP);
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("Ammo type 4 is invalid")));

        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"Weapon 1\nAmmo type = 5\n";
        let _ = state.apply_source(
            &mut tables,
            DehSource::file("ammo5.deh", data),
            None,
            &DehParserOptions::vanilla(),
        );
        assert_eq!(tables.weaponinfo[1].ammo, AM_NOAMMO);
    }

    #[test]
    fn bex_sound_zero_and_include_policy_bounds() {
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"[SOUNDS]\n0 = custom\n";
        let _ = state.apply_source(
            &mut tables,
            DehSource::file("sound0.deh", data),
            None,
            &DehParserOptions::vanilla(),
        );
        assert_eq!(state.sfx_name(0), Some(b"custom".as_slice()));
        assert_eq!(tables.sfx_names[0], b"custom".to_vec());

        let mut resolver = MapResolver {
            files: vec![("self.deh".to_string(), b"INCLUDE self.deh\n".to_vec())],
        };
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"INCLUDE self.deh\nMisc 0\nInitial Health = 133\n";
        let report = state.apply_source(
            &mut tables,
            DehSource::file("self.deh", data),
            Some(&mut resolver),
            &DehParserOptions::vanilla(),
        );
        assert_eq!(report.sources_processed, 1);
        assert!(report.has_errors());
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("INCLUDE cycle")));
        assert_eq!(tables.misc.initial_health, 133);

        let mut resolver = MapResolver {
            files: vec![
                (
                    "a.deh".to_string(),
                    b"INCLUDE b.deh\nMisc 0\nInitial Health = 135\n\n".to_vec(),
                ),
                (
                    "b.deh".to_string(),
                    b"Misc 0\nInitial Health = 199\n".to_vec(),
                ),
            ],
        };
        let options = DehParserOptions {
            max_include_depth: 1,
            ..DehParserOptions::vanilla()
        };
        let mut state = DehState::new();
        let mut tables = GameTables::vanilla();
        let data = b"INCLUDE a.deh\n";
        let report = state.apply_source(
            &mut tables,
            DehSource::file("root.deh", data),
            Some(&mut resolver),
            &options,
        );
        assert_eq!(report.sources_processed, 2);
        assert_eq!(tables.misc.initial_health, 135);
        assert!(report
            .new_diagnostics
            .iter()
            .any(|d| d.message.contains("nesting depth limit")));
    }

    #[test]
    fn no_deh_defaults_are_untouched() {
        let tables = GameTables::vanilla();
        let state = DehState::new();
        assert_eq!(tables, GameTables::vanilla());
        assert!(!tables.deh_active);
        assert_eq!(tables.deh_fingerprint, 0);
        assert!(state.strings.iter().all(|entry| entry.original == entry.current));
        assert_eq!(
            state.current_string(b"GOTARMOR"),
            Some(b"Picked up the armor.".as_slice())
        );
    }
}
