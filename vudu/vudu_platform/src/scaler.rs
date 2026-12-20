//! OS-agnostic 32-bit ARGB framebuffer scaler with 4:3 CRT aspect ratio correction
//! and sharp subpixel (area-coverage box-filtered) vertical interpolation.
//!
//! Vanilla Doom renders 320×200 (16:10 square pixels), which CRT monitors stretched
//! vertically by 1.2× (6:5 pixel aspect ratio) to 4:3 (e.g. 640×480 at 2×, 960×720 at 3×).
//! Horizontally, `scale` is an exact integer multiple (100% sharp). Vertically, interior
//! scanlines of each source row are copied bit-exact (zero blur), while only the single
//! destination scanline straddling a source row boundary is blended by its exact subpixel
//! area coverage — eliminating uneven pixel doubling and vertical shimmering.

/// Presentation aspect ratio mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AspectMode {
    /// Stretch height by 6/5 (1.2×) to match 4:3 CRT geometry (e.g. 320×200 -> 640×480 at 2×).
    #[default]
    Correct4x3,
    /// Square pixels (1:1 pixel aspect ratio, e.g. 320×200 -> 640×400 at 2×).
    SquarePixels,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowSample {
    y0: usize,
    y1: usize,
    /// Fixed-point 0..=256 weight for `y1` (`0` = exact copy of `y0`, 100% sharp).
    w1: u16,
}

/// Precomputed sharp subpixel software scaler for 32-bit `0xAARRGGBB` framebuffers.
#[derive(Debug, Clone)]
pub struct Scaler {
    src_width: usize,
    src_height: usize,
    out_width: usize,
    out_height: usize,
    scale_x: usize,
    rows: Vec<RowSample>,
}

impl Scaler {
    /// Build a scaler for `(src_width, src_height)` at integer horizontal `scale` and `aspect`.
    /// Returns `None` on zero or overflowing dimensions.
    pub fn new(
        src_width: usize,
        src_height: usize,
        scale: usize,
        aspect: AspectMode,
    ) -> Option<Self> {
        if src_width == 0 || src_height == 0 || scale == 0 {
            return None;
        }
        let out_width = src_width.checked_mul(scale)?;
        let out_height = match aspect {
            AspectMode::SquarePixels => src_height.checked_mul(scale)?,
            AspectMode::Correct4x3 => {
                // Exact 6/5 vertical stretch, rounded to nearest integer.
                let num = src_height.checked_mul(scale)?.checked_mul(6)?;
                (num + 2) / 5
            }
        };
        if out_height == 0 {
            return None;
        }
        // Verify total pixel count doesn't overflow.
        out_width.checked_mul(out_height)?;

        let mut rows = Vec::with_capacity(out_height);
        for dst_y in 0..out_height {
            // Destination scanline `dst_y` covers source interval [s0, s1] in units of `1 / out_height`:
            //   s0 = dst_y * src_height / out_height
            //   s1 = (dst_y + 1) * src_height / out_height
            let s0_num = dst_y * src_height;
            let s1_num = (dst_y + 1) * src_height;
            let y0 = s0_num / out_height;
            // Last source row touched (exclusive upper bound `s1_num` -> subtract 1 before dividing).
            let y1 = (s1_num - 1) / out_height;

            if y0 == y1 || y0 + 1 >= src_height {
                // Entire destination scanline lies inside a single source row: 100% sharp copy.
                rows.push(RowSample {
                    y0: y0.min(src_height - 1),
                    y1: y0.min(src_height - 1),
                    w1: 0,
                });
            } else {
                // Destination scanline straddles the boundary at `boundary = (y0 + 1) * out_height`.
                // Fraction in `y1` is `(s1_num - boundary) / (s1_num - s0_num)`.
                let boundary = (y0 + 1) * out_height;
                let part1 = s1_num - boundary;
                let span = s1_num - s0_num; // == src_height
                let w1 = ((part1 * 256 + (span / 2)) / span).min(256) as u16;
                rows.push(RowSample {
                    y0,
                    y1: (y0 + 1).min(src_height - 1),
                    w1,
                });
            }
        }

        Some(Self {
            src_width,
            src_height,
            out_width,
            out_height,
            scale_x: scale,
            rows,
        })
    }

    #[inline]
    pub fn src_width(&self) -> usize {
        self.src_width
    }

    #[inline]
    pub fn src_height(&self) -> usize {
        self.src_height
    }

    #[inline]
    pub fn out_width(&self) -> usize {
        self.out_width
    }

    #[inline]
    pub fn out_height(&self) -> usize {
        self.out_height
    }

    /// Scale `src` (`src_width * src_height` `0xAARRGGBB` pixels) into `dst` (`out_width * out_height`).
    /// Returns `false` if slice lengths do not match.
    pub fn scale_argb(&self, src: &[u32], dst: &mut [u32]) -> bool {
        let src_len = self.src_width * self.src_height;
        let dst_len = self.out_width * self.out_height;
        if src.len() < src_len || dst.len() < dst_len {
            return false;
        }

        let sx = self.scale_x;
        let sw = self.src_width;
        let ow = self.out_width;

        for (dst_y, sample) in self.rows.iter().enumerate() {
            let dst_row = &mut dst[dst_y * ow..(dst_y + 1) * ow];
            let row0 = &src[sample.y0 * sw..(sample.y0 + 1) * sw];

            if sample.w1 == 0 {
                if sx == 1 {
                    dst_row.copy_from_slice(row0);
                } else {
                    for (x, &px) in row0.iter().enumerate() {
                        let base = x * sx;
                        dst_row[base..base + sx].fill(px);
                    }
                }
            } else if sample.w1 == 256 {
                let row1 = &src[sample.y1 * sw..(sample.y1 + 1) * sw];
                if sx == 1 {
                    dst_row.copy_from_slice(row1);
                } else {
                    for (x, &px) in row1.iter().enumerate() {
                        let base = x * sx;
                        dst_row[base..base + sx].fill(px);
                    }
                }
            } else {
                let row1 = &src[sample.y1 * sw..(sample.y1 + 1) * sw];
                let w1 = sample.w1 as u32;
                let w0 = 256 - w1;
                for x in 0..sw {
                    let c0 = row0[x];
                    let c1 = row1[x];
                    let blended = if c0 == c1 {
                        c0
                    } else {
                        blend_argb(c0, c1, w0, w1)
                    };
                    let base = x * sx;
                    if sx == 1 {
                        dst_row[base] = blended;
                    } else {
                        dst_row[base..base + sx].fill(blended);
                    }
                }
            }
        }

        true
    }
}

#[inline(always)]
fn blend_argb(c0: u32, c1: u32, w0: u32, w1: u32) -> u32 {
    // Fast SIMD-within-a-register channel blend for 0xAARRGGBB:
    // Blend R and B together, and G separately, preserving 0xFF alpha.
    let rb0 = c0 & 0x00FF_00FF;
    let rb1 = c1 & 0x00FF_00FF;
    let g0 = c0 & 0x0000_FF00;
    let g1 = c1 & 0x0000_FF00;

    let rb = ((rb0 * w0 + rb1 * w1 + 0x0080_0080) >> 8) & 0x00FF_00FF;
    let g = ((g0 * w0 + g1 * w1 + 0x0000_8000) >> 8) & 0x0000_FF00;
    0xFF00_0000 | rb | g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correct_4x3_dimensions() {
        let s2 = Scaler::new(320, 200, 2, AspectMode::Correct4x3).unwrap();
        assert_eq!((s2.out_width(), s2.out_height()), (640, 480));

        let s3 = Scaler::new(320, 200, 3, AspectMode::Correct4x3).unwrap();
        assert_eq!((s3.out_width(), s3.out_height()), (960, 720));

        let sq = Scaler::new(320, 200, 2, AspectMode::SquarePixels).unwrap();
        assert_eq!((sq.out_width(), sq.out_height()), (640, 400));
    }

    #[test]
    fn interior_rows_are_sharp_and_boundaries_blend() {
        // At scale 2: 1x5 -> 2x12 (2.4x vertical, same ratio as 200 -> 480).
        // Row 0 covers [0, 5/12) -> interior of y=0 (sharp).
        // Row 1 covers [5/12, 10/12) -> interior of y=0 (sharp).
        // Row 2 covers [10/12, 15/12) -> straddles y=0 (2/5) and y=1 (3/5) -> blended!
        let scaler = Scaler::new(1, 5, 2, AspectMode::Correct4x3).unwrap();
        assert_eq!((scaler.out_width(), scaler.out_height()), (2, 12));

        let src = [
            0xFF00_0000,
            0xFFFF_FFFF,
            0xFF00_0000,
            0xFFFF_FFFF,
            0xFF00_0000,
        ];
        let mut dst = vec![0u32; 24];
        assert!(scaler.scale_argb(&src, &mut dst));

        // Each source column expands to two output pixels.
        assert_eq!(dst[0], 0xFF00_0000);
        assert_eq!(dst[1], 0xFF00_0000);
        assert_eq!(dst[2], 0xFF00_0000);
        assert_eq!(dst[3], 0xFF00_0000);
        // 3/5 of 255 = 153 (0x99).
        assert_eq!(dst[4], 0xFF99_9999);
        assert_eq!(dst[5], 0xFF99_9999);
        assert_eq!(dst[6], 0xFFFF_FFFF);
        assert_eq!(dst[7], 0xFFFF_FFFF);
    }
}
