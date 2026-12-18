use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WadError {
    TooSmall,
    InvalidMagic([u8; 4]),
    InvalidDirectory,
    LumpOutOfBounds { index: usize },
    InvalidPalette,
    InvalidPatch,
    InvalidSingleLumpName(String),
}

impl fmt::Display for WadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooSmall => write!(f, "WAD data is smaller than the 12-byte header"),
            Self::InvalidMagic(m) => write!(f, "invalid WAD magic: {:?}", m),
            Self::InvalidDirectory => write!(f, "WAD lump directory is out of bounds or invalid"),
            Self::LumpOutOfBounds { index } => write!(f, "lump {} extends past end of WAD", index),
            Self::InvalidPalette => write!(f, "PLAYPAL lump is missing or smaller than 768 bytes"),
            Self::InvalidPatch => write!(f, "patch lump header or column data is malformed"),
            Self::InvalidSingleLumpName(path) => {
                write!(f, "filename base of '{}' is empty or > 8 chars", path)
            }
        }
    }
}

impl std::error::Error for WadError {}