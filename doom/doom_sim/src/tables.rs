use crate::fixed::Fixed;
use crate::tables_data::{FINESINE, FINETANGENT, TANTOANGLE};

pub const FINEANGLES: usize = 8192;
pub const FINEMASK: usize = FINEANGLES - 1;
pub const ANGLETOFINESHIFT: u32 = 19;

pub const ANG45: u32 = 0x2000_0000;
pub const ANG90: u32 = 0x4000_0000;
pub const ANG180: u32 = 0x8000_0000;
pub const ANG270: u32 = 0xC000_0000;

pub const SLOPERANGE: usize = 2048;

/// Vanilla `finesine[angle >> ANGLETOFINESHIFT]`.
#[inline]
pub fn fine_sine(angle: u32) -> Fixed {
    let idx = (angle >> ANGLETOFINESHIFT) as usize & FINEMASK;
    Fixed(FINESINE[idx])
}

/// Vanilla `finecosine[angle >> ANGLETOFINESHIFT]` (`finesine` shifted by `FINEANGLES / 4`).
#[inline]
pub fn fine_cosine(angle: u32) -> Fixed {
    let idx = ((angle >> ANGLETOFINESHIFT) as usize & FINEMASK) + (FINEANGLES / 4);
    Fixed(FINESINE[idx])
}

/// Vanilla `finetangent[idx]` (clamped to valid range `0..4096`).
#[inline]
pub fn fine_tangent(idx: usize) -> Fixed {
    Fixed(FINETANGENT[idx.min(FINETANGENT.len() - 1)])
}

/// Vanilla `tantoangle[idx]` (clamped to `0..=SLOPERANGE`).
#[inline]
pub fn tan_to_angle(idx: usize) -> u32 {
    TANTOANGLE[idx.min(SLOPERANGE)]
}

/// Vanilla `SlopeDiv(num, den)` (`tables.c`).
#[inline]
pub fn slope_div(num: u32, den: u32) -> usize {
    if den < 512 {
        return SLOPERANGE;
    }
    let ans = num.wrapping_shl(3) / (den >> 8);
    if (ans as usize) <= SLOPERANGE {
        ans as usize
    } else {
        SLOPERANGE
    }
}

/// Vanilla `R_PointToAngle2(x1, y1, x2, y2)` (`r_main.c:250-325`).
pub fn point_to_angle2(x1: Fixed, y1: Fixed, x2: Fixed, y2: Fixed) -> u32 {
    let mut x = x2.0.wrapping_sub(x1.0);
    let mut y = y2.0.wrapping_sub(y1.0);
    if x == 0 && y == 0 {
        return 0;
    }
    if x >= 0 {
        if y >= 0 {
            if x > y {
                tan_to_angle(slope_div(y as u32, x as u32))
            } else {
                ANG90.wrapping_sub(1).wrapping_sub(tan_to_angle(slope_div(x as u32, y as u32)))
            }
        } else {
            y = y.wrapping_neg();
            if x > y {
                tan_to_angle(slope_div(y as u32, x as u32)).wrapping_neg()
            } else {
                ANG270.wrapping_add(tan_to_angle(slope_div(x as u32, y as u32)))
            }
        }
    } else {
        x = x.wrapping_neg();
        if y >= 0 {
            if x > y {
                ANG180.wrapping_sub(1).wrapping_sub(tan_to_angle(slope_div(y as u32, x as u32)))
            } else {
                ANG90.wrapping_add(tan_to_angle(slope_div(x as u32, y as u32)))
            }
        } else {
            y = y.wrapping_neg();
            if x > y {
                ANG180.wrapping_add(tan_to_angle(slope_div(y as u32, x as u32)))
            } else {
                ANG270.wrapping_sub(1).wrapping_sub(tan_to_angle(slope_div(x as u32, y as u32)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trig_tables_match_vanilla_quadrants() {
        assert_eq!(fine_sine(0), Fixed(25));
        assert_eq!(fine_cosine(0), Fixed(65535));
        assert_eq!(fine_sine(ANG90), Fixed(65535));
        assert_eq!(fine_cosine(ANG90), Fixed(-25));
        assert_eq!(slope_div(1000, 100), SLOPERANGE);
    }
}