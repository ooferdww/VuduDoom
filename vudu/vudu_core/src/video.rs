/// 32-bit RGBA pixel (8 bits per channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0, a: 255 };

    #[inline]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Pack into 0xAARRGGBB (matches Win32 32-bit DIB / common software blitters).
    #[inline]
    pub const fn to_argb_u32(self) -> u32 {
        ((self.a as u32) << 24)
            | ((self.r as u32) << 16)
            | ((self.g as u32) << 8)
            | (self.b as u32)
    }
}

/// 256-color palette (e.g., a single 768-byte PLAYPAL entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    colors: [Rgba8; 256],
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            colors: [Rgba8::BLACK; 256],
        }
    }
}

impl Palette {
    /// Build a palette from 768 raw RGB bytes (256 * 3).
    pub fn from_rgb_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 256 * 3 {
            return None;
        }
        let mut colors = [Rgba8::BLACK; 256];
        for (i, chunk) in bytes.chunks_exact(3).take(256).enumerate() {
            colors[i] = Rgba8::rgb(chunk[0], chunk[1], chunk[2]);
        }
        Some(Self { colors })
    }

    #[inline]
    pub fn get(&self, index: u8) -> Rgba8 {
        self.colors[index as usize]
    }
}

/// 8-bit palettized framebuffer (e.g., 320x200).
#[derive(Debug, Clone)]
pub struct IndexedFramebuffer {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl IndexedFramebuffer {
    /// Allocate a zeroed indexed framebuffer. Returns `None` on zero or overflowing dimensions.
    pub fn new(width: usize, height: usize) -> Option<Self> {
        let len = width.checked_mul(height)?;
        if len == 0 {
            return None;
        }
        Some(Self {
            width,
            height,
            pixels: vec![0; len],
        })
    }

    #[inline]
    pub fn width(&self) -> usize {
        self.width
    }

    #[inline]
    pub fn height(&self) -> usize {
        self.height
    }

    #[inline]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    #[inline]
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    pub fn clear(&mut self, color_index: u8) {
        self.pixels.fill(color_index);
    }

    /// Bounds-checked pixel write. Out-of-bounds writes are safely ignored.
    #[inline]
    pub fn set_pixel(&mut self, x: usize, y: usize, color_index: u8) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = color_index;
        }
    }

    #[inline]
    pub fn get_pixel(&self, x: usize, y: usize) -> Option<u8> {
        if x < self.width && y < self.height {
            Some(self.pixels[y * self.width + x])
        } else {
            None
        }
    }
}

/// 32-bit ARGB framebuffer ready for OS presentation.
#[derive(Debug, Clone)]
pub struct RgbaFramebuffer {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

impl RgbaFramebuffer {
    pub fn new(width: usize, height: usize) -> Option<Self> {
        let len = width.checked_mul(height)?;
        if len == 0 {
            return None;
        }
        Some(Self {
            width,
            height,
            pixels: vec![Rgba8::BLACK.to_argb_u32(); len],
        })
    }

    #[inline]
    pub fn width(&self) -> usize {
        self.width
    }

    #[inline]
    pub fn height(&self) -> usize {
        self.height
    }

    #[inline]
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// Convert an 8-bit indexed framebuffer into 32-bit ARGB using `palette`.
    /// Returns `false` if dimensions do not match.
    pub fn blit_indexed(&mut self, src: &IndexedFramebuffer, palette: &Palette) -> bool {
        if self.width != src.width() || self.height != src.height() {
            return false;
        }
        for (dst_px, &src_idx) in self.pixels.iter_mut().zip(src.pixels().iter()) {
            *dst_px = palette.get(src_idx).to_argb_u32();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero_or_overflow_dimensions() {
        assert!(IndexedFramebuffer::new(0, 200).is_none());
        assert!(IndexedFramebuffer::new(320, 0).is_none());
        assert!(IndexedFramebuffer::new(usize::MAX, 2).is_none());
    }

    #[test]
    fn out_of_bounds_writes_are_ignored() {
        let mut fb = IndexedFramebuffer::new(4, 4).unwrap();
        fb.set_pixel(1, 2, 42);
        fb.set_pixel(99, 99, 7); // Must not panic
        assert_eq!(fb.get_pixel(1, 2), Some(42));
        assert_eq!(fb.get_pixel(99, 99), None);
    }

    #[test]
    fn blit_indexed_applies_palette() {
        let mut raw_pal = vec![0u8; 256 * 3];
        raw_pal[3] = 0xAA;
        raw_pal[4] = 0xBB;
        raw_pal[5] = 0xCC;
        let pal = Palette::from_rgb_bytes(&raw_pal).unwrap();

        let mut indexed = IndexedFramebuffer::new(2, 2).unwrap();
        indexed.set_pixel(1, 0, 1);

        let mut rgba = RgbaFramebuffer::new(2, 2).unwrap();
        assert!(rgba.blit_indexed(&indexed, &pal));
        assert_eq!(rgba.pixels()[0], 0xFF00_0000);
        assert_eq!(rgba.pixels()[1], 0xFFAA_BBCC);
    }
}