/// Vanilla Doom 256-byte random number lookup table (`m_random.c`).
pub const RNDTABLE: [u8; 256] = [
    0,   8, 109, 220, 222, 241, 149, 107,  75, 248, 254, 140,  16,  66,
    74,  21, 211,  47,  80, 242, 154,  27, 205, 128, 161,  89,  77,  36,
    95, 110,  85,  48, 212, 140, 211, 249,  22,  79, 200,  50,  28, 188,
    52, 140, 202, 120,  68, 145,  62,  70, 184, 190,  91, 197, 152, 224,
    149, 104,  25, 178, 252, 182, 202, 182, 141, 197,   4,  81, 181, 242,
    145,  42,  39, 227, 156, 198, 225, 193, 219,  93, 122, 175, 249,   0,
    175, 143,  70, 239,  46, 246, 163,  53, 163, 109, 168, 135,   2, 235,
    25,  92,  20, 145, 138,  77,  69, 166,  78, 176, 173, 212, 166, 113,
    94, 161,  41,  50, 239,  49, 111, 164,  70,  60,   2,  37, 171,  75,
    136, 156,  11,  56,  42, 146, 138, 229,  73, 146,  77,  61,  98, 196,
    135, 106,  63, 197, 195,  86,  96, 203, 113, 101, 170, 247, 181, 113,
    80, 250, 108,   7, 255, 237, 129, 226,  79, 107, 112, 166, 103, 241,
    24, 223, 239, 120, 198,  58,  60,  82, 128,   3, 184,  66, 143, 224,
    145, 224,  81, 206, 163,  45,  63,  90, 168, 114,  59,  33, 159,  95,
    28, 139, 123,  98, 125, 196,  15,  70, 194, 253,  54,  14, 109, 226,
    71,  17, 161,  93, 186,  87, 244, 138,  20,  52, 123, 251,  26,  36,
    17,  46,  52, 231, 232,  76,  31, 221,  84,  37, 216, 165, 212, 106,
    197, 242,  98,  43,  39, 175, 254, 145, 190,  84, 118, 222, 187, 136,
    120, 163, 236, 249,
];

/// Deterministic Vanilla RNG state (`rndindex` and `prndindex`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DoomRng {
    rnd_index: u8,
    prnd_index: u8,
    pub trace: bool,
    pub trace_sim: bool,
}

impl DoomRng {
    pub const fn new() -> Self {
        Self { rnd_index: 0, prnd_index: 0, trace: false, trace_sim: false }
    }

    pub fn clear(&mut self) {
        self.rnd_index = 0;
        self.prnd_index = 0;
    }

    /// Restore the two Vanilla RNG indices without touching transient trace flags.
    pub fn restore_indices(&mut self, rnd_index: u8, prnd_index: u8) {
        self.rnd_index = rnd_index;
        self.prnd_index = prnd_index;
    }

    /// Deterministic play-simulation random (`P_Random`).
    #[inline]
    #[track_caller]
    pub fn p_random(&mut self) -> u8 {
        self.prnd_index = self.prnd_index.wrapping_add(1);
        let val = RNDTABLE[self.prnd_index as usize];
        if self.trace {
            let loc = std::panic::Location::caller();
            eprintln!(
                "[RNG] prnd={} val={} @ {}:{}",
                self.prnd_index,
                val,
                loc.file(),
                loc.line()
            );
        }
        val
    }

    /// Non-simulation / misc random (`M_Random`).
    #[inline]
    pub fn m_random(&mut self) -> u8 {
        self.rnd_index = self.rnd_index.wrapping_add(1);
        RNDTABLE[self.rnd_index as usize]
    }

    #[inline]
    pub const fn rnd_index(&self) -> u8 {
        self.rnd_index
    }

    #[inline]
    pub const fn prnd_index(&self) -> u8 {
        self.prnd_index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p_random_and_m_random_match_vanilla() {
        let mut rng = DoomRng::new();
        assert_eq!(rng.p_random(), 8);
        assert_eq!(rng.p_random(), 109);
        assert_eq!(rng.prnd_index(), 2);
        assert_eq!(rng.rnd_index(), 0);

        assert_eq!(rng.m_random(), 8);
        assert_eq!(rng.rnd_index(), 1);

        rng.clear();
        assert_eq!(rng.prnd_index(), 0);
        assert_eq!(rng.rnd_index(), 0);
    }
}