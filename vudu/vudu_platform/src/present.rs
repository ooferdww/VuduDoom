//! OS-agnostic present-fit math shared by every window backend.
//!
//! `present_rect` decides where a source framebuffer lands inside the current
//! window client area. `Contain` preserves the source aspect ratio, centers it,
//! and leaves the remaining target pixels as black bars (pillarbox or letterbox).

/// Packed black pixel used for presentation bars (`0x00RRGGBB`).
pub const BLACK_PIXEL: u32 = 0;

/// Backend path used for one `present_argb` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PresentPath {
    #[default]
    Skipped,
    /// Full-target identity hand-off (no compose copy).
    Identity,
    /// Scaled/composed staging buffer path.
    Compose,
}

/// Profiling-only timings captured inside the platform backend for the most
/// recent `present_argb` call. All durations are nanoseconds; zero when the
/// backend did not execute that stage. Disabled by default so the normal
/// presentation path does not read a clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PresentProfile {
    pub total_ns: u64,
    pub compose_ns: u64,
    pub blit_ns: u64,
    pub path: PresentPath,
}

/// How a source framebuffer is fitted into the current window client area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PresentFit {
    /// Legacy behavior: stretch the source across the entire window client.
    #[default]
    Fill,
    /// Preserve source aspect ratio, center it, and fill unused area with black.
    Contain,
}

/// Destination rectangle for the presented source image, in client pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresentRect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// Compute the destination rectangle for `source_width x source_height` inside
/// a `target_width x target_height` window client area.
///
/// Returns `None` if either image is empty. `Contain` always returns a
/// non-empty rectangle within the target, centering with integer division
/// (any odd leftover pixel goes to the right/bottom bar).
pub fn present_rect(
    source_width: usize,
    source_height: usize,
    target_width: usize,
    target_height: usize,
    fit: PresentFit,
) -> Option<PresentRect> {
    if source_width == 0 || source_height == 0 || target_width == 0 || target_height == 0 {
        return None;
    }
    match fit {
        PresentFit::Fill => Some(PresentRect {
            x: 0,
            y: 0,
            width: target_width,
            height: target_height,
        }),
        PresentFit::Contain => {
            // Compare target aspect (W/H) against source aspect (sw/sh) without
            // floating point or overflow: target_wider iff W * sh >= sw * H.
            let target_wider = (target_width as u128) * (source_height as u128)
                >= (source_width as u128) * (target_height as u128);
            let (width, height) = if target_wider {
                // Height-limited (pillarbox on 16:9/ultrawide targets).
                let height = target_height;
                let width = (((height as u128) * (source_width as u128))
                    / (source_height as u128))
                    .max(1)
                    .min(target_width as u128) as usize;
                (width, height)
            } else {
                // Width-limited (letterbox on taller-than-source targets).
                let width = target_width;
                let height = (((width as u128) * (source_height as u128))
                    / (source_width as u128))
                    .max(1)
                    .min(target_height as u128) as usize;
                (width, height)
            };
            Some(PresentRect {
                x: (target_width - width) / 2,
                y: (target_height - height) / 2,
                width,
                height,
            })
        }
    }
}

/// Nearest-neighbour stretch of a `0x00RRGGBB` source into a destination buffer.
/// Used by backends whose window target size changed (for example borderless
/// fullscreen) while the renderer still supplies its original framebuffer size.
/// Returns `false` when any dimension is zero or either slice is too short.
pub fn stretch_nearest_argb(
    src: &[u32],
    src_width: usize,
    src_height: usize,
    dst: &mut [u32],
    dst_width: usize,
    dst_height: usize,
) -> bool {
    stretch_nearest_argb_into(
        src,
        src_width,
        src_height,
        dst,
        dst_width,
        0,
        0,
        dst_width,
        dst_height,
    )
}

/// Nearest-neighbour stretch into a sub-rectangle of a strided destination
/// buffer (client target with bars around the content rectangle).
#[allow(clippy::too_many_arguments)]
pub fn stretch_nearest_argb_into(
    src: &[u32],
    src_width: usize,
    src_height: usize,
    dst: &mut [u32],
    dst_stride: usize,
    dst_x: usize,
    dst_y: usize,
    dst_width: usize,
    dst_height: usize,
) -> bool {
    if src_width == 0 || src_height == 0 || dst_width == 0 || dst_height == 0 || dst_stride == 0 {
        return false;
    }
    let Some(src_len) = src_width.checked_mul(src_height) else {
        return false;
    };
    if src.len() < src_len {
        return false;
    }
    let Some(dst_right) = dst_x.checked_add(dst_width) else {
        return false;
    };
    let Some(dst_bottom) = dst_y.checked_add(dst_height) else {
        return false;
    };
    if dst_right > dst_stride {
        return false;
    }
    let Some(dst_needed) = dst_bottom.checked_mul(dst_stride) else {
        return false;
    };
    if dst.len() < dst_needed {
        return false;
    }
    for dy in 0..dst_height {
        let sy = ((dy as u128 * src_height as u128) / dst_height as u128) as usize;
        let src_row = &src[sy * src_width..(sy + 1) * src_width];
        let row_start = (dst_y + dy) * dst_stride + dst_x;
        let dst_row = &mut dst[row_start..row_start + dst_width];
        let mut sx = 0usize;
        let mut step = 0usize;
        for x in 0..dst_width {
            dst_row[x] = src_row[sx];
            step += src_width;
            while step >= dst_width {
                step -= dst_width;
                sx += 1;
            }
        }
    }
    true
}

/// Compose a source framebuffer into the content rectangle of a target buffer
/// using `fit` (`Fill` stretches across the full target; `Contain` centers
/// preserving aspect ratio). Only content pixels are written; the caller must
/// clear the target buffer to [`BLACK_PIXEL`] when the target/layout changes so
/// bars remain black. The centered 1:1 case uses a direct row copy.
pub fn compose_present_argb(
    src: &[u32],
    src_width: usize,
    src_height: usize,
    dst: &mut [u32],
    dst_width: usize,
    dst_height: usize,
    fit: PresentFit,
) -> bool {
    let Some(rect) = present_rect(src_width, src_height, dst_width, dst_height, fit) else {
        return false;
    };
    let Some(src_len) = src_width.checked_mul(src_height) else {
        return false;
    };
    let Some(dst_len) = dst_width.checked_mul(dst_height) else {
        return false;
    };
    if src.len() < src_len || dst.len() < dst_len {
        return false;
    }
    if rect.width == src_width && rect.height == src_height {
        for y in 0..src_height {
            let src_start = y * src_width;
            let dst_start = (rect.y + y) * dst_width + rect.x;
            dst[dst_start..dst_start + src_width]
                .copy_from_slice(&src[src_start..src_start + src_width]);
        }
        return true;
    }
    stretch_nearest_argb_into(
        src,
        src_width,
        src_height,
        dst,
        dst_width,
        rect.x,
        rect.y,
        rect.width,
        rect.height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_covers_entire_target() {
        assert_eq!(
            present_rect(640, 480, 1920, 1080, PresentFit::Fill),
            Some(PresentRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            })
        );
    }

    #[test]
    fn contain_pillarboxes_4x3_in_widescreen_targets() {
        assert_eq!(
            present_rect(1440, 1080, 1920, 1080, PresentFit::Contain),
            Some(PresentRect {
                x: 240,
                y: 0,
                width: 1440,
                height: 1080,
            })
        );
        assert_eq!(
            present_rect(960, 720, 1280, 720, PresentFit::Contain),
            Some(PresentRect {
                x: 160,
                y: 0,
                width: 960,
                height: 720,
            })
        );
        assert_eq!(
            present_rect(1600, 1200, 1920, 1200, PresentFit::Contain),
            Some(PresentRect {
                x: 160,
                y: 0,
                width: 1600,
                height: 1200,
            })
        );
        assert_eq!(
            present_rect(1920, 1440, 3440, 1440, PresentFit::Contain),
            Some(PresentRect {
                x: 760,
                y: 0,
                width: 1920,
                height: 1440,
            })
        );
    }

    #[test]
    fn contain_letterboxes_4x3_in_taller_targets() {
        assert_eq!(
            present_rect(1280, 960, 1280, 1024, PresentFit::Contain),
            Some(PresentRect {
                x: 0,
                y: 32,
                width: 1280,
                height: 960,
            })
        );
    }

    #[test]
    fn contain_exact_aspect_has_no_bars() {
        assert_eq!(
            present_rect(1024, 768, 1024, 768, PresentFit::Contain),
            Some(PresentRect {
                x: 0,
                y: 0,
                width: 1024,
                height: 768,
            })
        );
    }

    #[test]
    fn contain_handles_odd_remainder_centering() {
        // 1366-1024 is even (171 each side); 1367-1024 leaves one extra pixel
        // on the right bar (integer floor centering).
        assert_eq!(
            present_rect(1024, 768, 1366, 768, PresentFit::Contain),
            Some(PresentRect {
                x: 171,
                y: 0,
                width: 1024,
                height: 768,
            })
        );
        assert_eq!(
            present_rect(1024, 768, 1367, 768, PresentFit::Contain),
            Some(PresentRect {
                x: 171,
                y: 0,
                width: 1024,
                height: 768,
            })
        );
        // A target slightly taller than 4:3 uses the height-limited branch
        // and floors the scaled width while still centering the content.
        assert_eq!(
            present_rect(1024, 768, 1367, 769, PresentFit::Contain),
            Some(PresentRect {
                x: 171,
                y: 0,
                width: 1025,
                height: 769,
            })
        );
    }

    #[test]
    fn contain_respects_source_orientation() {
        // 16:9 source inside a 4:3 target is height-limited -> letterbox.
        assert_eq!(
            present_rect(1920, 1080, 1440, 1080, PresentFit::Contain),
            Some(PresentRect {
                x: 0,
                y: 135,
                width: 1440,
                height: 810,
            })
        );
        // Tall 3:4 source inside a 4:3 target is width-limited -> pillarbox.
        assert_eq!(
            present_rect(600, 800, 800, 600, PresentFit::Contain),
            Some(PresentRect {
                x: 175,
                y: 0,
                width: 450,
                height: 600,
            })
        );
    }

    #[test]
    fn zero_dimensions_have_no_present_rect() {
        assert_eq!(present_rect(0, 480, 640, 480, PresentFit::Contain), None);
        assert_eq!(present_rect(640, 480, 0, 480, PresentFit::Fill), None);
    }

    #[test]
    fn nearest_stretch_maps_pixels_and_rejects_bad_buffers() {
        let src = [1u32, 2, 3, 4];
        let mut dst = [0u32; 8];
        assert!(stretch_nearest_argb(&src, 2, 2, &mut dst, 4, 2));
        assert_eq!(dst, [1, 1, 2, 2, 3, 3, 4, 4]);

        let mut one = [0u32; 6];
        assert!(stretch_nearest_argb(&[9], 1, 1, &mut one, 3, 2));
        assert_eq!(one, [9, 9, 9, 9, 9, 9]);

        let mut tall = [0u32; 3];
        assert!(stretch_nearest_argb(&[5, 6], 1, 2, &mut tall, 1, 3));
        assert_eq!(tall, [5, 5, 6]);

        assert!(!stretch_nearest_argb(&src, 2, 2, &mut dst, 0, 2));
        assert!(!stretch_nearest_argb(&src[..3], 2, 2, &mut dst, 4, 2));
        assert!(!stretch_nearest_argb(&src, 2, 2, &mut dst[..7], 4, 2));
    }

    #[test]
    fn compose_contained_centers_content_and_leaves_bars_untouched() {
        let src: Vec<u32> = (1..=12).collect();
        let mut dst = [0xDEAD_BEEFu32; 8 * 3];
        assert!(compose_present_argb(
            &src,
            4,
            3,
            &mut dst,
            8,
            3,
            PresentFit::Contain
        ));
        // 4x3 inside 8x3: 2px bars each side.
        for y in 0..3 {
            assert_eq!(&dst[y * 8..y * 8 + 2], &[0xDEAD_BEEF; 2]);
            assert_eq!(
                &dst[y * 8 + 2..y * 8 + 6],
                &src[y * 4..y * 4 + 4]
            );
            assert_eq!(&dst[y * 8 + 6..y * 8 + 8], &[0xDEAD_BEEF; 2]);
        }

        // Clear first: black bars remain outside the centered content.
        dst.fill(BLACK_PIXEL);
        assert!(compose_present_argb(
            &src,
            4,
            3,
            &mut dst,
            8,
            3,
            PresentFit::Contain
        ));
        for y in 0..3 {
            assert_eq!(&dst[y * 8..y * 8 + 2], &[BLACK_PIXEL; 2]);
            assert_eq!(&dst[y * 8 + 6..y * 8 + 8], &[BLACK_PIXEL; 2]);
        }

        // Fill writes every target pixel.
        let mut filled = [0u32; 8 * 3];
        assert!(compose_present_argb(
            &src,
            4,
            3,
            &mut filled,
            8,
            3,
            PresentFit::Fill
        ));
        assert!(filled.iter().all(|&px| px != 0));
    }

    #[test]
    fn compose_scales_into_contained_rect_and_rejects_short_buffers() {
        let src = [1u32, 2, 3, 4];
        let mut dst = [0u32; 8 * 3];
        assert!(compose_present_argb(
            &src,
            2,
            2,
            &mut dst,
            8,
            3,
            PresentFit::Contain
        ));
        // 2x2 inside 8x3: height-limited 3x3 at x = (8-3)/2 = 2.
        assert_eq!(&dst[0..2], &[0, 0]);
        assert_eq!(&dst[2..5], &[1, 1, 2]);
        assert_eq!(&dst[5..8], &[0, 0, 0]);
        assert_eq!(&dst[8 + 2..8 + 5], &[1, 1, 2]);
        assert_eq!(&dst[16 + 2..16 + 5], &[3, 3, 4]);
        assert!(!compose_present_argb(
            &src[..3],
            2,
            2,
            &mut dst,
            8,
            3,
            PresentFit::Contain
        ));
    }
}
