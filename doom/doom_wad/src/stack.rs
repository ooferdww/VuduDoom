use vudu_core::video::Palette;

use crate::archive::{LumpInfo, WadArchive};
use crate::error::WadError;

#[derive(Debug, Clone)]
enum Source {
    Wad(WadArchive),
    SingleLump { name: String, data: Vec<u8> },
}

#[derive(Debug, Clone, Copy)]
struct StackEntry {
    source_idx: usize,
    lump_idx: usize,
}

/// Ordered stack of IWAD + PWADs + standalone lump files.
/// Lookups scan backwards so later files override earlier ones (Vanilla `W_CheckNumForName`).
#[derive(Debug, Default, Clone)]
pub struct WadStack {
    sources: Vec<Source>,
    directory: Vec<StackEntry>,
}

impl WadStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_wad(&mut self, wad: WadArchive) {
        let source_idx = self.sources.len();
        let count = wad.lumps().len();
        self.sources.push(Source::Wad(wad));
        for lump_idx in 0..count {
            self.directory.push(StackEntry { source_idx, lump_idx });
        }
    }

    /// Add a standalone single-lump file (e.g., a raw lump outside a WAD).
    pub fn add_single_lump(&mut self, name: &str, data: Vec<u8>) {
        let source_idx = self.sources.len();
        let clean: String = name.chars().take(8).map(|c| c.to_ascii_uppercase()).collect();
        self.sources.push(Source::SingleLump { name: clean, data });
        self.directory.push(StackEntry { source_idx, lump_idx: 0 });
    }

    /// Add a WAD (`.wad`, case-insensitive) or standalone single-lump file from raw bytes,
    /// matching Vanilla Doom's `W_AddFile` (`doom_og/w_wad.c:141-226`).
    pub fn add_file_bytes(&mut self, filename: &str, data: Vec<u8>) -> Result<(), WadError> {
        let is_wad = filename.len() >= 4
            && filename[filename.len() - 4..].eq_ignore_ascii_case(".wad");
        if is_wad {
            let wad = WadArchive::from_bytes(data)?;
            self.add_wad(wad);
        } else {
            let name = extract_file_base(filename)?;
            self.add_single_lump(&name, data);
        }
        Ok(())
    }

    #[inline]
    pub fn num_lumps(&self) -> usize {
        self.directory.len()
    }

    pub fn lump_name(&self, global_idx: usize) -> Option<&str> {
        let entry = self.directory.get(global_idx)?;
        match &self.sources[entry.source_idx] {
            Source::Wad(w) => w.lumps().get(entry.lump_idx).map(|l| l.name.as_str()),
            Source::SingleLump { name, .. } => Some(name.as_str()),
        }
    }

    pub fn lump_info(&self, global_idx: usize) -> Option<LumpInfo> {
        let entry = self.directory.get(global_idx)?;
        match &self.sources[entry.source_idx] {
            Source::Wad(w) => w.lumps().get(entry.lump_idx).cloned(),
            Source::SingleLump { name, data } => Some(LumpInfo {
                name: name.clone(),
                offset: 0,
                size: data.len(),
            }),
        }
    }

    pub fn lump_data(&self, global_idx: usize) -> Option<&[u8]> {
        let entry = self.directory.get(global_idx)?;
        match &self.sources[entry.source_idx] {
            Source::Wad(w) => w.lump_data(entry.lump_idx),
            Source::SingleLump { data, .. } => Some(data.as_slice()),
        }
    }

    /// Case-insensitive reverse search (`W_CheckNumForName`).
    pub fn find_lump(&self, name: &str) -> Option<usize> {
        (0..self.directory.len())
            .rev()
            .find(|&idx| self.lump_name(idx).is_some_and(|n| n.eq_ignore_ascii_case(name)))
    }

    pub fn lump_data_by_name(&self, name: &str) -> Option<&[u8]> {
        let idx = self.find_lump(name)?;
        self.lump_data(idx)
    }

    pub fn load_palette(&self, palette_index: usize) -> Result<Palette, WadError> {
        let bytes = self.lump_data_by_name("PLAYPAL").ok_or(WadError::InvalidPalette)?;
        let start = palette_index.checked_mul(768).ok_or(WadError::InvalidPalette)?;
        let end = start.checked_add(768).ok_or(WadError::InvalidPalette)?;
        let slice = bytes.get(start..end).ok_or(WadError::InvalidPalette)?;
        Palette::from_rgb_bytes(slice).ok_or(WadError::InvalidPalette)
    }
}

/// Extract an uppercase 1..=8 character lump name from a file path,
/// matching Vanilla Doom's `ExtractFileBase` (`doom_og/w_wad.c:86-114`).
pub fn extract_file_base(path: &str) -> Result<String, WadError> {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = base.split('.').next().unwrap_or(base);
    if stem.is_empty() || stem.len() > 8 {
        return Err(WadError::InvalidSingleLumpName(path.to_string()));
    }
    Ok(stem.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_lump_overrides_earlier() {
        let mut stack = WadStack::new();
        stack.add_single_lump("DEMO1", b"iwad".to_vec());
        stack.add_single_lump("demo1", b"pwad".to_vec());
        assert_eq!(stack.num_lumps(), 2);
        assert_eq!(stack.lump_data_by_name("DEMO1"), Some(b"pwad".as_slice()));
    }

    #[test]
    fn extract_file_base_matches_vanilla() {
        assert_eq!(extract_file_base("demo1.lmp").unwrap(), "DEMO1");
        assert_eq!(extract_file_base("/path/to/my_lump.raw").unwrap(), "MY_LUMP");
        assert_eq!(extract_file_base(r"C:\doom\playpal.dat").unwrap(), "PLAYPAL");
        assert!(extract_file_base("toolongname.lmp").is_err());
        assert!(extract_file_base(".hidden").is_err());
    }

    #[test]
    fn add_file_bytes_handles_pwad_and_single_lump() {
        // Minimal 1-lump PWAD containing lump "MAP01" with bytes b"pwad".
        let mut pwad = Vec::new();
        pwad.extend_from_slice(b"PWAD");
        pwad.extend_from_slice(&1i32.to_le_bytes());
        pwad.extend_from_slice(&16i32.to_le_bytes()); // dir offset
        pwad.extend_from_slice(b"pwad"); // lump data at offset 12..16
        pwad.extend_from_slice(&12i32.to_le_bytes()); // filepos
        pwad.extend_from_slice(&4i32.to_le_bytes()); // size
        pwad.extend_from_slice(b"MAP01\0\0\0");

        let mut stack = WadStack::new();
        stack.add_single_lump("MAP01", b"iwad".to_vec());
        stack.add_file_bytes("vandacts.WAD", pwad).unwrap();
        assert_eq!(stack.lump_data_by_name("MAP01"), Some(b"pwad".as_slice()));

        stack.add_file_bytes("demos/demo1.lmp", b"demo".to_vec()).unwrap();
        assert_eq!(stack.lump_data_by_name("DEMO1"), Some(b"demo".as_slice()));
    }
}