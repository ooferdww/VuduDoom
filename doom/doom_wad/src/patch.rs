use vudu_core::video::IndexedFramebuffer;

use crate::error::WadError;

/// Header for a Doom picture/patch lump (e.g., TITLEPIC, status bar, sprites).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatchHeader {
    pub width: u16,
    pub height: u16,
    pub left_offset: i16,
    pub top_offset: i16,
}

/// Borrowed view over a validated Doom patch lump.
#[derive(Debug, Clone, Copy)]
pub struct Patch<'a> {
    header: PatchHeader,
    data: &'a [u8],
}

impl<'a> Patch<'a> {
    /// Validate the 8-byte header and column offset table.
    pub fn parse(data: &'a [u8]) -> Result<Self, WadError> {
        if data.len() < 8 {
            return Err(WadError::InvalidPatch);
        }

        let width = u16::from_le_bytes([data[0], data[1]]);
        let height = u16::from_le_bytes([data[2], data[3]]);
        let left_offset = i16::from_le_bytes([data[4], data[5]]);
        let top_offset = i16::from_le_bytes([data[6], data[7]]);

        let col_table_bytes = (width as usize)
            .checked_mul(4)
            .ok_or(WadError::InvalidPatch)?;
        let header_end = 8usize
            .checked_add(col_table_bytes)
            .ok_or(WadError::InvalidPatch)?;
        if header_end > data.len() {
            return Err(WadError::InvalidPatch);
        }

        Ok(Self {
            header: PatchHeader {
                width,
                height,
                left_offset,
                top_offset,
            },
            data,
        })
    }

    #[inline]
    pub fn header(&self) -> PatchHeader {
        self.header
    }

    /// Draw the patch onto `fb` at `(x, y)` (applying the patch's left/top offsets).
    /// Out-of-bounds pixels and negative coordinates are safely clipped.
    pub fn draw(&self, fb: &mut IndexedFramebuffer, x: i32, y: i32) {
        let base_x = x - (self.header.left_offset as i32);
        let base_y = y - (self.header.top_offset as i32);

        for col in 0..(self.header.width as usize) {
            let draw_x = base_x + (col as i32);
            if draw_x < 0 || draw_x >= (fb.width() as i32) {
                continue;
            }

            let ofs_pos = 8 + col * 4;
            let col_offset = u32::from_le_bytes([
                self.data[ofs_pos],
                self.data[ofs_pos + 1],
                self.data[ofs_pos + 2],
                self.data[ofs_pos + 3],
            ]) as usize;

            self.draw_column(fb, draw_x as usize, base_y, col_offset);
        }
    }

    fn draw_column(&self, fb: &mut IndexedFramebuffer, draw_x: usize, base_y: i32, mut pos: usize) {
        while let Some(&top_delta) = self.data.get(pos) {
            if top_delta == 0xFF {
                break;
            }

            let Some(&length) = self.data.get(pos + 1) else {
                break;
            };
            let len = length as usize;

            // Post layout: [top_delta, length, unused_pad, pixels[length], unused_pad]
            let Some(pixels_start) = pos.checked_add(3) else {
                break;
            };
            let Some(pixels_end) = pixels_start.checked_add(len) else {
                break;
            };
            let Some(pixels) = self.data.get(pixels_start..pixels_end) else {
                break;
            };

            let post_y = base_y + (top_delta as i32);
            for (row, &color) in pixels.iter().enumerate() {
                let draw_y = post_y + (row as i32);
                if draw_y >= 0 {
                    fb.set_pixel(draw_x, draw_y as usize, color);
                }
            }

            let Some(next_pos) = pixels_end.checked_add(1) else {
                break;
            };
            pos = next_pos;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_patch_and_clips_negative_coords() {
        // 2x2 patch, left_offset=0, top_offset=0
        let mut raw = Vec::new();
        raw.extend_from_slice(&2u16.to_le_bytes()); // width
        raw.extend_from_slice(&2u16.to_le_bytes()); // height
        raw.extend_from_slice(&0i16.to_le_bytes()); // left_offset
        raw.extend_from_slice(&0i16.to_le_bytes()); // top_offset
        // Column 0 starts at byte 16, Column 1 starts at byte 23
        raw.extend_from_slice(&16u32.to_le_bytes());
        raw.extend_from_slice(&23u32.to_le_bytes());
        // Column 0: top_delta=0, len=2, pad=0, pixels=[11, 22], pad=0, end=0xFF
        raw.extend_from_slice(&[0, 2, 0, 11, 22, 0, 0xFF]);
        // Column 1: top_delta=1, len=1, pad=0, pixels=[33], pad=0, end=0xFF
        raw.extend_from_slice(&[1, 1, 0, 33, 0, 0xFF]);

        let patch = Patch::parse(&raw).unwrap();
        let mut fb = IndexedFramebuffer::new(4, 4).unwrap();
        patch.draw(&mut fb, 1, 1);

        assert_eq!(fb.get_pixel(1, 1), Some(11));
        assert_eq!(fb.get_pixel(1, 2), Some(22));
        assert_eq!(fb.get_pixel(2, 2), Some(33));

        // Negative coordinate clipping (e.g. TNT -35, -5 quirk) must not panic
        patch.draw(&mut fb, -1, -1);
        assert_eq!(fb.get_pixel(0, 0), Some(33));
    }
}