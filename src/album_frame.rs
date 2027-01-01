//! White gallery frame skin for photographs in an opened album.
//!
//! The photo itself stays a separate, untouched texture. This module paints
//! only the surround as a cached RGBA overlay: a satin lacquer moulding, a
//! cotton-rag mat, its cut bevel and the soft shadow the raised layers cast
//! onto the artwork. Fractional layout coordinates are rounded to physical
//! overlay pixels, so the same artwork can scale with hover without rebuilding
//! a texture every frame.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gpui::RenderImage;

use super::render_image_from_rgba;

/// Logical thickness of the satin moulding and the mat at 1x UI scale.
pub(super) const FRAME_MOULDING: f32 = 7.0;
pub(super) const FRAME_MAT: f32 = 11.0;
/// Each side of the artwork gains this much outside its original rectangle.
pub(super) const FRAME_BORDER: f32 = FRAME_MOULDING + FRAME_MAT;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct FrameKey {
    art_w: usize,
    art_h: usize,
    mould_px: usize,
    mat_px: usize,
}

static FRAME_CACHE: OnceLock<Mutex<HashMap<FrameKey, Arc<RenderImage>>>> = OnceLock::new();

/// Returns the transparent-centered skin for an artwork rectangle. The cached
/// texture covers the expanded outer frame and casts a narrow inner shadow
/// through its transparent aperture; the original photo remains visible below.
pub(super) fn overlay(art_w: f32, art_h: f32, frame_scale: f32) -> Arc<RenderImage> {
    let scale = frame_scale.max(0.2);
    let art_px_w = art_w.round().max(2.0) as usize;
    let art_px_h = art_h.round().max(2.0) as usize;
    let total_px = ((FRAME_BORDER * scale).round() as usize).max(2);
    let mould_px = ((FRAME_MOULDING * scale).round() as usize).clamp(1, total_px - 1);
    let mat_px = total_px - mould_px;
    let key = FrameKey {
        art_w: art_px_w,
        art_h: art_px_h,
        mould_px,
        mat_px,
    };
    let cache = FRAME_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(cached) = cache.get(&key) {
        return cached.clone();
    }
    if cache.len() >= 96 {
        cache.clear();
    }
    let image = raster_overlay(key);
    cache.insert(key, image.clone());
    image
}

fn raster_overlay(key: FrameKey) -> Arc<RenderImage> {
    let border = key.mould_px + key.mat_px;
    let width = key.art_w + border * 2;
    let height = key.art_h + border * 2;
    let mut rgba = vec![0u8; width * height * 4];

    for y in 0..height {
        for x in 0..width {
            let top = y;
            let left = x;
            let right = width - 1 - x;
            let bottom = height - 1 - y;
            let (side, first, second) = nearest_side(top, left, right, bottom);
            let p = (y * width + x) * 4;
            if first < border {
                let color = if first < key.mould_px {
                    let mut rgb = profile_color(lacquer_profile(side), first, key.mould_px);
                    let horizontal = side == 0 || side == 3;
                    let along = if horizontal { x } else { y } as f64;
                    let grain = rail_grain(along, first as f64, side * 23 + height);
                    rgb = shift(rgb, grain * 0.95);
                    if second == first {
                        rgb = multiply(rgb, 0.88);
                    }
                    if first == key.mould_px - 1 {
                        rgb = multiply(rgb, 0.89);
                    }
                    rgb
                } else {
                    mat_pixel(width, height, x, y, side, first - key.mould_px, key.mat_px)
                };
                rgba[p..p + 3].copy_from_slice(&color);
                rgba[p + 3] = 255;
            } else {
                // Transparent aperture: only the frame's soft inner shadow is
                // stored here, so the full-resolution photograph below stays
                // untouched by resampling in this texture.
                let inside_left = x - border;
                let inside_top = y - border;
                let inside_right = width - border - 1 - x;
                let inside_bottom = height - border - 1 - y;
                let dx = inside_left as f64 + 0.5;
                let dy = inside_top as f64 + 0.5;
                let right_inset = inside_right as f64 + 0.5;
                let bottom_inset = inside_bottom as f64 + 0.5;
                let shade = (1.0 - 0.215 * (-dy / 2.15).exp())
                    * (1.0 - 0.088 * (-dx / 2.45).exp())
                    * (1.0 - 0.035 * (-right_inset / 1.65).exp())
                    * (1.0 - 0.058 * (-bottom_inset / 1.75).exp());
                let alpha = ((1.0 - shade).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[p..p + 3].copy_from_slice(&[9, 8, 7]);
                rgba[p + 3] = alpha;
            }
        }
    }
    render_image_from_rgba(width, height, rgba)
}

fn nearest_side(top: usize, left: usize, right: usize, bottom: usize) -> (usize, usize, usize) {
    let values = [top, left, right, bottom];
    let mut side = 0usize;
    let mut first = values[0];
    let mut second = usize::MAX;
    for (index, &value) in values.iter().enumerate().skip(1) {
        if value < first {
            second = first;
            first = value;
            side = index;
        } else if value < second {
            second = value;
        }
    }
    (side, first, second)
}

fn lacquer_profile(side: usize) -> &'static [[u8; 3]; 7] {
    static TOP: [[u8; 3]; 7] = [
        [0xD7, 0xD0, 0xC4],
        [0xF6, 0xF1, 0xE8],
        [0xFF, 0xFE, 0xF8],
        [0xF3, 0xED, 0xE2],
        [0xEA, 0xE3, 0xD6],
        [0xF4, 0xEE, 0xE3],
        [0xB7, 0xAF, 0xA2],
    ];
    static LEFT: [[u8; 3]; 7] = [
        [0xCE, 0xC7, 0xBA],
        [0xED, 0xE7, 0xDD],
        [0xF8, 0xF4, 0xEB],
        [0xF0, 0xEA, 0xDF],
        [0xE6, 0xDF, 0xD3],
        [0xEE, 0xE8, 0xDC],
        [0xA9, 0xA1, 0x95],
    ];
    static RIGHT: [[u8; 3]; 7] = [
        [0xB3, 0xAC, 0xA1],
        [0xD9, 0xD2, 0xC7],
        [0xE6, 0xE0, 0xD5],
        [0xDC, 0xD5, 0xCA],
        [0xD2, 0xCB, 0xBF],
        [0xDC, 0xD5, 0xCA],
        [0x92, 0x8A, 0x7F],
    ];
    static BOTTOM: [[u8; 3]; 7] = [
        [0xA9, 0xA2, 0x96],
        [0xCE, 0xC7, 0xBB],
        [0xDB, 0xD4, 0xC8],
        [0xD2, 0xCB, 0xC0],
        [0xC8, 0xC1, 0xB5],
        [0xD1, 0xCA, 0xBE],
        [0x84, 0x7D, 0x73],
    ];
    [&TOP, &LEFT, &RIGHT, &BOTTOM][side]
}

fn profile_color(profile: &[[u8; 3]; 7], index: usize, count: usize) -> [u8; 3] {
    if count <= 1 {
        return profile[0];
    }
    let t = index as f64 * (profile.len() - 1) as f64 / (count - 1) as f64;
    let base = t.floor() as usize;
    let next = (base + 1).min(profile.len() - 1);
    let mix = t - base as f64;
    let mut out = [0u8; 3];
    for channel in 0..3 {
        out[channel] = (profile[base][channel] as f64 * (1.0 - mix)
            + profile[next][channel] as f64 * mix)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    out
}

fn mat_pixel(
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    side: usize,
    d: usize,
    mat_width: usize,
) -> [u8; 3] {
    let nx = x as f64 / (width - 1).max(1) as f64;
    let ny = y as f64 / (height - 1).max(1) as f64;
    let light = 1.015 - 0.036 * ny - 0.014 * nx;
    let fiber = 0.62 * (x as f64 * 2.73 + y as f64 * 1.31).sin()
        + 0.38 * (x as f64 * 0.47 - y as f64 * 1.91 + 1.7).sin();
    let mut rgb = [
        round_byte(245.0 * light + fiber * 0.55),
        round_byte(242.0 * light + fiber * 0.52),
        round_byte(235.0 * light + fiber * 0.48),
    ];
    let cast = match side {
        0 => 0.225,
        1 => 0.145,
        2 => 0.075,
        _ => 0.095,
    };
    let loss = cast * (-(d as f64) / 1.15).exp();
    rgb = multiply(rgb, 1.0 - loss);
    if d == mat_width - 1 {
        rgb = match side {
            0 => [205, 198, 187],
            1 => [228, 222, 212],
            2 => [252, 249, 241],
            _ => [255, 253, 247],
        };
    }
    rgb
}

fn rail_grain(along: f64, across: f64, seed: usize) -> f64 {
    let phase = seed as f64 * 0.371;
    0.46 * (along * 0.31 + across * 1.73 + phase).sin()
        + 0.30 * (along * 0.087 + across * 0.63 + phase * 1.9).sin()
        + 0.15 * (along * 0.71 - across * 2.31 + phase * 0.7).sin()
        + 0.09 * (along * 0.027 + across * 3.1 + phase * 2.3).sin()
}

fn shift(rgb: [u8; 3], amount: f64) -> [u8; 3] {
    [
        round_byte(rgb[0] as f64 + amount),
        round_byte(rgb[1] as f64 + amount * 0.98),
        round_byte(rgb[2] as f64 + amount * 0.93),
    ]
}

fn multiply(rgb: [u8; 3], factor: f64) -> [u8; 3] {
    [
        round_byte(rgb[0] as f64 * factor),
        round_byte(rgb[1] as f64 * factor),
        round_byte(rgb[2] as f64 * factor),
    ]
}

fn round_byte(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_frame_has_opaque_layered_rails_and_transparent_center() {
        let image = raster_overlay(FrameKey {
            art_w: 90,
            art_h: 60,
            mould_px: 7,
            mat_px: 11,
        });
        let bytes = image.as_bytes(0).expect("frame BGRA texture");
        let size = image.size(0);
        assert_eq!(size.width.0, 90 + 36);
        assert_eq!(size.height.0, 60 + 36);
        let pixel = |x: usize, y: usize| {
            let p = (y * size.width.0 as usize + x) * 4;
            [bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]
        };
        let top_moulding = pixel(60, 1);
        let bottom_moulding = pixel(60, 94);
        let mat = pixel(60, 12);
        assert_eq!(top_moulding[3], 255);
        assert_eq!(bottom_moulding[3], 255);
        assert_eq!(mat[3], 255);
        let luma = |p: [u8; 4]| p[0] as u32 + p[1] as u32 + p[2] as u32;
        assert!(luma(top_moulding) > luma(bottom_moulding));
        assert!(luma(mat) > luma(bottom_moulding));
        assert_eq!(pixel(60, 17)[3], 255, "mat bevel is opaque");
        let inner_shadow = pixel(40, 18);
        assert!(inner_shadow[3] > 0 && inner_shadow[3] < 80);
        let center = pixel(80, 70);
        assert_eq!(center[3], 0, "center lets the original photo show through");
    }
}
