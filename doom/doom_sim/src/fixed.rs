use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

pub const FRACBITS: i32 = 16;
pub const FRACUNIT: i32 = 1 << FRACBITS;

/// Doom 16.16 signed fixed-point value (`fixed_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Hash)]
#[repr(transparent)]
pub struct Fixed(pub i32);

impl Fixed {
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(FRACUNIT);

    #[inline]
    pub const fn from_int(v: i32) -> Self {
        Self(v.wrapping_shl(FRACBITS as u32))
    }

    #[inline]
    pub const fn to_int(self) -> i32 {
        self.0 >> FRACBITS
    }

    #[inline]
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Vanilla `FixedMul`: `((i64)a * (i64)b) >> 16`.
    #[inline]
    pub const fn mul(self, rhs: Self) -> Self {
        Self((((self.0 as i64) * (rhs.0 as i64)) >> FRACBITS) as i32)
    }

    /// Vanilla `FixedDiv`: clamps on `(abs(a) >> 14) >= abs(b)` and uses 64-bit integer division.
    #[inline]
    pub const fn div(self, rhs: Self) -> Self {
        if (self.0.unsigned_abs() >> 14) >= rhs.0.unsigned_abs() {
            if (self.0 ^ rhs.0) < 0 {
                return Self(i32::MIN);
            } else {
                return Self(i32::MAX);
            }
        }
        let num = (self.0 as i64) << FRACBITS;
        let den = rhs.0 as i64;
        Self((num / den) as i32)
    }
}

impl Add for Fixed {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self(self.0.wrapping_add(rhs.0))
    }
}

impl AddAssign for Fixed {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        self.0 = self.0.wrapping_add(rhs.0);
    }
}

impl Sub for Fixed {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self(self.0.wrapping_sub(rhs.0))
    }
}

impl SubAssign for Fixed {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        self.0 = self.0.wrapping_sub(rhs.0);
    }
}

impl Neg for Fixed {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self(self.0.wrapping_neg())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_mul_and_div_match_vanilla() {
        let a = Fixed::from_int(3);
        let b = Fixed::from_int(4);
        assert_eq!(a.mul(b), Fixed::from_int(12));
        assert_eq!(Fixed::from_int(10).div(Fixed::from_int(4)), Fixed(2 * FRACUNIT + FRACUNIT / 2));
    }

    #[test]
    fn fixed_div_clamps_zero_and_min() {
        assert_eq!(Fixed::ONE.div(Fixed::ZERO), Fixed(i32::MAX));
        assert_eq!((-Fixed::ONE).div(Fixed::ZERO), Fixed(i32::MIN));
        assert_eq!(Fixed(i32::MIN).div(Fixed::ONE), Fixed(i32::MIN));
    }
}