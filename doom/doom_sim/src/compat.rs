/// User-facing complevel selector (`-cl`). Used at demo load time to compute
/// `level.compat`; simulation code never matches on this enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CompatLevel {
    Doom2,
    UltimateDoom,
    FinalDoom,
    Boom,
    Mbf,
    Mbf21,
    Vudu,
}

impl CompatLevel {
    /// Map a `-cl` CLI value to a complevel variant (DSDA numbering).
    pub fn from_cl(cl: u32) -> Option<Self> {
        Some(match cl {
            2 => Self::Doom2,
            3 => Self::UltimateDoom,
            4 => Self::FinalDoom,
            9 => Self::Boom,
            11 => Self::Mbf,
            21 => Self::Mbf21,
            66 => Self::Vudu,
            _ => return None,
        })
    }

    /// Compose the simulation-facing flag bitset for this complevel.
    pub fn flags(self) -> CompatFlags {
        match self {
            Self::Doom2 => DOOM2_BASE,
            Self::UltimateDoom => ULTIMATE_DOOM_BASE,
            Self::FinalDoom => FINAL_DOOM_BASE,
            // Boom/MBF/MBF21 placeholder bits are deferred to Phase 3.
            Self::Boom | Self::Mbf | Self::Mbf21 => DOOM2_BASE,
            // Vudu experimental starts from the current Ultimate Doom baseline.
            Self::Vudu => ULTIMATE_DOOM_BASE,
        }
    }
}

/// Sim-facing compatibility feature bitset (`COMPAT_PLAN.md` §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompatFlags(u32);

impl CompatFlags {
    pub const EMPTY: Self = Self(0);

    // cl3 (Ultimate Doom) behaviors
    /// Post-Ultimate Doom 1.9 `A_BossDeath`/`CheckBossEnd` episode-map boss
    /// constraints (cl3/cl4). Absent = pre-Ultimate `exe_doom_1_9` rules (cl2).
    pub const TAG666_ULTIMATE_DOOM: Self = Self(1 << 0);
    pub const E4_MAPS: Self = Self(1 << 1);
    pub const PARS_OVERFLOW_CL3: Self = Self(1 << 2);
    pub const E1M8_HELL_HACK: Self = Self(1 << 3);

    // cl4 (Final Doom) behaviors
    pub const TELEPORTER_BUG_UNFIXED: Self = Self(1 << 4);

    // cl2 (Doom 2) behaviors
    pub const DOOM2_SPECIFIC: Self = Self(1 << 5);

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Remove the bits in `other` from `self`.
    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Raw bitset value for exact savegame/extension persistence.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Rebuild a bitset from persisted raw bits. Callers must validate against
    /// a known base map/compat level before using it for simulation decisions.
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

/// Ultimate Doom (cl3) baseline flag set.
pub const ULTIMATE_DOOM_BASE: CompatFlags = CompatFlags::TAG666_ULTIMATE_DOOM
    .union(CompatFlags::E4_MAPS)
    .union(CompatFlags::PARS_OVERFLOW_CL3)
    .union(CompatFlags::E1M8_HELL_HACK);

/// Doom 2 v1.9 (cl2) base: Ultimate Doom base - `TAG666_ULTIMATE_DOOM` + `DOOM2_SPECIFIC`.
pub const DOOM2_BASE: CompatFlags = ULTIMATE_DOOM_BASE
    .difference(CompatFlags::TAG666_ULTIMATE_DOOM)
    .union(CompatFlags::DOOM2_SPECIFIC);

/// Final Doom (cl4) base: Ultimate Doom base + `TELEPORTER_BUG_UNFIXED`.
pub const FINAL_DOOM_BASE: CompatFlags = ULTIMATE_DOOM_BASE
    .union(CompatFlags::TELEPORTER_BUG_UNFIXED);
