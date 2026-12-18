use vudu_core::video::Palette;

use crate::error::WadError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WadKind {
    Iwad,
    Pwad,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LumpInfo {
    pub name: String,
    pub offset: usize,
    pub size: usize,
}

/// Bounds-checked in-memory WAD archive (IWAD or PWAD).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WadArchive {
    kind: WadKind,
    data: Vec<u8>,
    lumps: Vec<LumpInfo>,
}

impl WadArchive {
    /// Parse a WAD from raw bytes, validating the header, directory, and every lump range.
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, WadError> {
        if data.len() < 12 {
            return Err(WadError::TooSmall);
        }

        let magic: [u8; 4] = [data[0], data[1], data[2], data[3]];
        let kind = match &magic {
            b"IWAD" => WadKind::Iwad,
            b"PWAD" => WadKind::Pwad,
            _ => return Err(WadError::InvalidMagic(magic)),
        };

        let num_lumps_i32 = read_i32_le(&data, 4).ok_or(WadError::InvalidDirectory)?;
        let dir_offset_i32 = read_i32_le(&data, 8).ok_or(WadError::InvalidDirectory)?;
        if num_lumps_i32 < 0 || dir_offset_i32 < 0 {
            return Err(WadError::InvalidDirectory);
        }

        let num_lumps = num_lumps_i32 as usize;
        let dir_offset = dir_offset_i32 as usize;
        let dir_bytes = num_lumps.checked_mul(16).ok_or(WadError::InvalidDirectory)?;
        let dir_end = dir_offset.checked_add(dir_bytes).ok_or(WadError::InvalidDirectory)?;
        if dir_end > data.len() {
            return Err(WadError::InvalidDirectory);
        }

        let mut lumps = Vec::with_capacity(num_lumps);
        for i in 0..num_lumps {
            let entry = dir_offset + i * 16;
            let filepos = read_i32_le(&data, entry).ok_or(WadError::InvalidDirectory)?;
            let size = read_i32_le(&data, entry + 4).ok_or(WadError::InvalidDirectory)?;
            if filepos < 0 || size < 0 {
                return Err(WadError::LumpOutOfBounds { index: i });
            }

            let offset = filepos as usize;
            let size = size as usize;
            let end = offset
                .checked_add(size)
                .ok_or(WadError::LumpOutOfBounds { index: i })?;
            if end > data.len() {
                return Err(WadError::LumpOutOfBounds { index: i });
            }

            let name = parse_lump_name(&data[entry + 8..entry + 16]);
            lumps.push(LumpInfo { name, offset, size });
        }

        Ok(Self { kind, data, lumps })
    }

    #[inline]
    pub fn kind(&self) -> WadKind {
        self.kind
    }

    #[inline]
    pub fn lumps(&self) -> &[LumpInfo] {
        &self.lumps
    }

    /// Case-insensitive reverse lookup matching Vanilla Doom's `W_CheckNumForName`.
    pub fn find_lump(&self, name: &str) -> Option<usize> {
        self.lumps
            .iter()
            .rposition(|lump| lump.name.eq_ignore_ascii_case(name))
    }

    /// Borrow the raw bytes of lump `index`.
    pub fn lump_data(&self, index: usize) -> Option<&[u8]> {
        let lump = self.lumps.get(index)?;
        self.data.get(lump.offset..lump.offset + lump.size)
    }

    /// Convenience helper: find a lump by name and borrow its bytes.
    pub fn lump_data_by_name(&self, name: &str) -> Option<&[u8]> {
        let idx = self.find_lump(name)?;
        self.lump_data(idx)
    }

    /// Parse palette `palette_index` (0..13) from the `PLAYPAL` lump.
    pub fn load_palette(&self, palette_index: usize) -> Result<Palette, WadError> {
        let bytes = self.lump_data_by_name("PLAYPAL").ok_or(WadError::InvalidPalette)?;
        let start = palette_index.checked_mul(768).ok_or(WadError::InvalidPalette)?;
        let end = start.checked_add(768).ok_or(WadError::InvalidPalette)?;
        let slice = bytes.get(start..end).ok_or(WadError::InvalidPalette)?;
        Palette::from_rgb_bytes(slice).ok_or(WadError::InvalidPalette)
    }
}

fn read_i32_le(data: &[u8], offset: usize) -> Option<i32> {
    let bytes: [u8; 4] = data.get(offset..offset + 4)?.try_into().ok()?;
    Some(i32::from_le_bytes(bytes))
}

fn parse_lump_name(raw: &[u8]) -> String {
    let len = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    raw[..len]
        .iter()
        .map(|&b| (b as char).to_ascii_uppercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_test_wad(magic: &[u8; 4], lumps: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(magic);
        out.extend_from_slice(&(lumps.len() as i32).to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes()); // placeholder for dir_offset

        let mut entries = Vec::new();
        for &(name, bytes) in lumps {
            let offset = out.len() as i32;
            let size = bytes.len() as i32;
            out.extend_from_slice(bytes);
            entries.push((offset, size, name));
        }

        let dir_offset = out.len() as i32;
        out[8..12].copy_from_slice(&dir_offset.to_le_bytes());

        for (offset, size, name) in entries {
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            let mut raw_name = [0u8; 8];
            let nb = name.as_bytes();
            let copy_len = nb.len().min(8);
            raw_name[..copy_len].copy_from_slice(&nb[..copy_len]);
            out.extend_from_slice(&raw_name);
        }

        out
    }

    #[test]
    fn parses_iwad_and_reverse_lookup() {
        let raw = build_test_wad(b"IWAD", &[("TEST", b"old"), ("TEST", b"new")]);
        let wad = WadArchive::from_bytes(raw).unwrap();
        assert_eq!(wad.kind(), WadKind::Iwad);
        assert_eq!(wad.lump_data_by_name("test"), Some(b"new".as_slice()));
    }

    #[test]
    fn loads_playpal() {
        let mut pal_bytes = vec![0u8; 768];
        pal_bytes[0] = 10;
        pal_bytes[1] = 20;
        pal_bytes[2] = 30;
        let raw = build_test_wad(b"IWAD", &[("PLAYPAL", &pal_bytes)]);
        let wad = WadArchive::from_bytes(raw).unwrap();
        let pal = wad.load_palette(0).unwrap();
        assert_eq!(pal.get(0).r, 10);
        assert_eq!(pal.get(0).g, 20);
        assert_eq!(pal.get(0).b, 30);
    }

    #[test]
    fn rejects_truncated_wad() {
        assert_eq!(WadArchive::from_bytes(vec![0; 4]), Err(WadError::TooSmall));
    }
}