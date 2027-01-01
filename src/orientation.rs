//! View-only orientation shared by the GPU viewport and exported copies.
use crate::i18n::tr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ViewOrientation {
    /// Clockwise quarter turns, 0..=3.
    pub(super) quarter: u8,
    /// Reflections in final displayed coordinates.
    pub(super) flip_horizontal: bool,
    pub(super) flip_vertical: bool,
}

impl ViewOrientation {
    pub(super) fn is_identity(self) -> bool {
        self.quarter == 0 && !self.flip_horizontal && !self.flip_vertical
    }

    pub(super) fn swaps_axes(self) -> bool {
        self.quarter % 2 == 1
    }

    pub(super) fn oriented_aspect(self, source_aspect: f64) -> f64 {
        if self.swaps_axes() {
            1.0 / source_aspect.max(f64::EPSILON)
        } else {
            source_aspect
        }
    }

    pub(super) fn oriented_dimensions(self, width: u32, height: u32) -> (u32, u32) {
        if self.swaps_axes() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Rotate what the user currently sees clockwise. Reflecting in display
    /// coordinates swaps the two reflection flags when crossed by a turn.
    pub(super) fn rotate_clockwise(&mut self) {
        self.quarter = (self.quarter + 1) % 4;
        std::mem::swap(&mut self.flip_horizontal, &mut self.flip_vertical);
    }

    pub(super) fn flip_horizontal(&mut self) {
        self.flip_horizontal = !self.flip_horizontal;
    }

    pub(super) fn flip_vertical(&mut self) {
        self.flip_vertical = !self.flip_vertical;
    }

    /// Convert a pan vector expressed on the displayed photograph into the
    /// unrotated virtual viewport that is resampled before pixel rotation.
    pub(super) fn inverse_display_vector(self, x: f32, y: f32) -> (f32, f32) {
        let mut x = if self.flip_horizontal { -x } else { x };
        let mut y = if self.flip_vertical { -y } else { y };
        let inverse = match self.quarter {
            1 => (y, -x),
            2 => (-x, -y),
            3 => (-y, x),
            _ => (x, y),
        };
        x = inverse.0;
        y = inverse.1;
        (x, y)
    }

    pub(super) fn summary(self) -> String {
        let turns = match self.quarter {
            0 => "",
            1 => tr("顺时针 90°"),
            2 => "180°",
            3 => tr("逆时针 90°"),
            _ => unreachable!(),
        };
        let horizontal = if self.flip_horizontal {
            tr("水平翻转")
        } else {
            ""
        };
        let vertical = if self.flip_vertical {
            tr("垂直翻转")
        } else {
            ""
        };
        let parts: Vec<&str> = [turns, horizontal, vertical]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        if parts.is_empty() {
            tr("原始方向").to_owned()
        } else {
            parts.join(" · ")
        }
    }

    /// Lossless RGBA reorder for export copies. The returned vector has the
    /// oriented dimensions; the caller's source file is never touched.
    pub(super) fn transform_rgba(
        self,
        pixels: Vec<u8>,
        width: u32,
        height: u32,
    ) -> Result<(Vec<u8>, u32, u32), String> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|count| count.checked_mul(4))
            .ok_or_else(|| tr("像素尺寸溢出").to_owned())?;
        if pixels.len() != expected {
            return Err(tr("RGBA 像素长度与尺寸不符").to_owned());
        }
        if self.is_identity() {
            return Ok((pixels, width, height));
        }
        let (out_w, out_h) = self.oriented_dimensions(width, height);
        let mut output = vec![0u8; pixels.len()];
        for y in 0..height {
            for x in 0..width {
                let (mut tx, mut ty) = match self.quarter {
                    0 => (x, y),
                    1 => (height - 1 - y, x),
                    2 => (width - 1 - x, height - 1 - y),
                    3 => (y, width - 1 - x),
                    _ => unreachable!(),
                };
                if self.flip_horizontal {
                    tx = out_w - 1 - tx;
                }
                if self.flip_vertical {
                    ty = out_h - 1 - ty;
                }
                let source = ((y as usize * width as usize) + x as usize) * 4;
                let target = ((ty as usize * out_w as usize) + tx as usize) * 4;
                output[target..target + 4].copy_from_slice(&pixels[source..source + 4]);
            }
        }
        Ok((output, out_w, out_h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn indexed(width: u32, height: u32) -> Vec<u8> {
        let mut pixels = Vec::new();
        for value in 0..width * height {
            pixels.extend_from_slice(&[value as u8, 10, 20, 255]);
        }
        pixels
    }

    fn ids(pixels: &[u8]) -> Vec<u8> {
        pixels.chunks_exact(4).map(|pixel| pixel[0]).collect()
    }

    #[test]
    fn clockwise_rotation_swaps_axes_and_places_top_left_at_top_right() {
        // 3x2 source: [0 1 2 / 3 4 5] -> clockwise [3 0 / 4 1 / 5 2].
        let mut orientation = ViewOrientation::default();
        orientation.rotate_clockwise();
        let (pixels, width, height) = orientation.transform_rgba(indexed(3, 2), 3, 2).unwrap();
        assert_eq!((width, height), (2, 3));
        assert_eq!(ids(&pixels), vec![3, 0, 4, 1, 5, 2]);
        assert_eq!(orientation.oriented_aspect(1.5), 1.0 / 1.5);
    }

    #[test]
    fn flips_apply_to_the_currently_visible_orientation() {
        let mut orientation = ViewOrientation::default();
        orientation.rotate_clockwise(); // [3 0 / 4 1 / 5 2]
        orientation.flip_horizontal(); // [0 3 / 1 4 / 2 5]
        let (pixels, _, _) = orientation.transform_rgba(indexed(3, 2), 3, 2).unwrap();
        assert_eq!(ids(&pixels), vec![0, 3, 1, 4, 2, 5]);
        orientation.rotate_clockwise();
        // Rotate the visible portrait clockwise: [2 1 0 / 5 4 3].
        let (pixels, width, height) = orientation.transform_rgba(indexed(3, 2), 3, 2).unwrap();
        assert_eq!((width, height), (3, 2));
        assert_eq!(ids(&pixels), vec![2, 1, 0, 5, 4, 3]);
    }

    #[test]
    fn four_turns_and_double_flips_return_to_the_original() {
        let original = indexed(3, 2);
        let mut orientation = ViewOrientation::default();
        for _ in 0..4 {
            orientation.rotate_clockwise();
        }
        orientation.flip_horizontal();
        orientation.flip_horizontal();
        orientation.flip_vertical();
        orientation.flip_vertical();
        assert!(orientation.is_identity());
        assert_eq!(
            orientation
                .transform_rgba(original.clone(), 3, 2)
                .unwrap()
                .0,
            original
        );
    }

    #[test]
    fn inverse_pan_matches_the_pixel_rotation_screen_axes() {
        let mut orientation = ViewOrientation::default();
        orientation.rotate_clockwise();
        // In the clockwise-displayed viewport a rightward pan is upward in
        // the unrotated virtual viewport.
        assert_eq!(orientation.inverse_display_vector(10.0, 0.0), (0.0, -10.0));
        orientation.flip_horizontal();
        assert_eq!(orientation.inverse_display_vector(10.0, 0.0), (0.0, 10.0));
    }
}
