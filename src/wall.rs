use super::*;
#[cfg(test)]
use std::sync::OnceLock;
use still_presentation::{WALL_MATERIAL_MAX_COLORS, WallMaterial, WallMaterialLayout};

#[derive(Clone)]
pub(super) struct WallLayer {
    /// Cached static material frame used by the settings preview, the attached
    /// minimal rail's early frame and the album loading backdrop. Exhibition
    /// and minimal presentation read the live material from the final GPU pass.
    pub(super) blurred: Arc<RenderImage>,
    /// Two verbatim vivid photo pigments faded toward black, in Paper slot order.
    pub(super) material_colors: [[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    pub(super) material_color_count: u8,
    /// CPU rail reference texture, built lazily by the parity tests only.
    #[cfg(test)]
    rail_blurred: Arc<OnceLock<Arc<RenderImage>>>,
    /// Low dark-reserve exposure of the most frequent photo colour; Gaussian
    /// frost only scales pigment exposure and is never emitted as a colour.
    pub(super) absorber: [f32; 3],
}

pub(super) const AMBIENT_INTERVAL_MS: u64 = 48;
pub(super) const MATERIAL_COLOR_COUNT: usize = 6;
pub(super) const WALL_TEXTURE_W: usize = 480;
pub(super) const WALL_TEXTURE_H: usize = 288;
#[cfg(test)]
pub(super) const RAIL_TEXTURE_W: usize = 360;
#[cfg(test)]
pub(super) const RAIL_TEXTURE_H: usize = 54;
/// Effective Paper `u_time` at rest. `u_time = -1.5` gives trajectory t=20,
/// where the three cooler spots gather low/right and the warmer spots high/left.
pub(super) const MATERIAL_TIME_ORIGIN: f32 = -1.5;
/// Paper's default speed is energetic; 0.16 keeps the same trajectories
/// perceptibly flowing at exhibition cadence without becoming a screensaver.
pub(super) const MATERIAL_FLOW_SPEED: f32 = 0.16;
pub(super) const MATERIAL_DISTORTION: f32 = 0.62;
pub(super) const MATERIAL_SWIRL: f32 = 0.16;
pub(super) const MATERIAL_GRAIN_MIXER: f32 = 0.055;
pub(super) const MATERIAL_GRAIN_OVERLAY: f32 = 0.032;
pub(super) const MATERIAL_EXPOSURE: f32 = 1.0;
pub(super) const MATERIAL_VIGNETTE: f32 = 0.10;
/// Default pigment exposure keeps the photograph's real RGB hues while leaving
/// black the dominant tone. Raising brightness reveals more of the full colour;
/// lowering it fades those same pixels toward black.
pub(super) const MATERIAL_PALETTE_LEVEL: f32 = 0.56;
/// Peak channel of the dark reserve's tint. The most frequent photo colour
/// supplies its hue; the peak is calibrated low so the reserve stays dark.
pub(super) const MATERIAL_ABSORBER_LEVEL: f32 = 0.075;
pub(super) const DEFAULT_WALL_SATURATION: f32 = 1.0;
pub(super) const WALL_SATURATION_MIN: f32 = 0.40;
pub(super) const WALL_SATURATION_MAX: f32 = 1.60;
/// UI percent is the actual grain amount. The reference 0.32 reproduces the
/// original tuned mixer/overlay constants exactly.
pub(super) const DEFAULT_WALL_NOISE: f32 = 0.32;
pub(super) const WALL_NOISE_MIN: f32 = 0.0;
pub(super) const WALL_NOISE_MAX: f32 = 0.80;
pub(super) const DEFAULT_WALL_GLASS: f32 = 1.0;
pub(super) const WALL_GLASS_MIN: f32 = 0.0;
pub(super) const WALL_GLASS_MAX: f32 = 1.50;

pub(super) fn wall_noise_gain(noise: f32) -> f32 {
    if noise.is_finite() {
        (noise / DEFAULT_WALL_NOISE).max(0.0)
    } else {
        1.0
    }
}
const BAYER4: [f32; 16] = [
    0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
];

fn bayer_dither(x: usize, y: usize) -> f32 {
    (BAYER4[(y & 3) * 4 + (x & 3)] + 0.5) / 16.0 - 0.5
}

pub(super) fn render_image_from_rgba(
    width: usize,
    height: usize,
    mut rgba: Vec<u8>,
) -> Arc<RenderImage> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    render_image_from_bgra(width, height, rgba)
}

/// Takes already-swapped BGRA pixels, as stored by the disk preview cache, and
/// wraps them without another full-frame channel pass.
pub(super) fn render_image_from_bgra(
    width: usize,
    height: usize,
    bytes: Vec<u8>,
) -> Arc<RenderImage> {
    let buffer = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(
        width as u32,
        height as u32,
        bytes,
    )
    .expect("RGBA byte length matches low-resolution environment dimensions");
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

/// Returns a copy of a BGRA display texture whose alpha is masked by an
/// antialiased rounded rectangle. Exporting is used for the exhibition photo
/// stage; minimal mode keeps the original square texture.
pub(super) fn rounded_display_image(source: &Arc<RenderImage>, radius_px: f32) -> Arc<RenderImage> {
    let size = source.size(0);
    let (w, h) = (size.width.0 as usize, size.height.0 as usize);
    if radius_px <= 0.05 || w < 2 || h < 2 {
        return source.clone();
    }
    let Some(bytes) = source.as_bytes(0) else {
        return source.clone();
    };
    if bytes.len() != w * h * 4 {
        return source.clone();
    }
    let r = radius_px.min(w.min(h) as f32 * 0.5);
    let hw = w as f32 * 0.5;
    let hh = h as f32 * 0.5;
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let py = y as f32 + 0.5 - hh;
        for x in 0..w {
            let px = x as f32 + 0.5 - hw;
            let qx = px.abs() - (hw - r);
            let qy = py.abs() - (hh - r);
            let sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            let coverage = (0.5 - sdf).clamp(0.0, 1.0);
            let i = (y * w + x) * 4;
            rgba.extend_from_slice(&[
                bytes[i + 2],
                bytes[i + 1],
                bytes[i],
                (bytes[i + 3] as f32 * coverage).round() as u8,
            ]);
        }
    }
    render_image_from_rgba(w, h, rgba)
}

fn placeholder_rgba(width: usize, height: usize) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(width.max(1) * height.max(1) * 4);
    for y in 0..height.max(1) {
        let fy = y as f32 / height.max(1) as f32;
        for x in 0..width.max(1) {
            let fx = x as f32 / width.max(1) as f32;
            let base = 0.055 + 0.075 * fx + 0.035 * fy;
            rgba.extend_from_slice(&[
                (base * 0.88 * 255.0).min(255.0) as u8,
                (base * 255.0).min(255.0) as u8,
                (base * 1.06 * 255.0).min(255.0) as u8,
                255,
            ]);
        }
    }
    rgba
}

/// Used only when a built-in asset cannot be decoded: keeps the viewer alive
/// with a quiet dark placeholder instead of aborting startup.
pub(super) fn fallback_main_photo() -> (Arc<RenderImage>, WallLayer, WallRecipe) {
    let (width, height) = (882usize, 588usize);
    let rgba = placeholder_rgba(width, height);
    let recipe = prepare_wall_recipe(&rgba, width, height);
    let layer = render_wall_environment(&recipe, DEFAULT_WALL_BRIGHTNESS);
    (render_image_from_rgba(width, height, rgba), layer, recipe)
}

pub(super) fn fallback_thumbnail() -> Arc<RenderImage> {
    let (width, height) = (208usize, 136usize);
    render_image_from_rgba(width, height, placeholder_rgba(width, height))
}

const THUMBNAIL_TEXTURE_W: usize = 142;
const THUMBNAIL_TEXTURE_H: usize = 96;

/// Returns a crop origin that keeps the strongest local visual evidence in
/// the visible 71:48 window. This is deliberately a local, model-free
/// attention estimate: colour edges, saturated detail, skin-like chroma and
/// deviation from the scene's average colour vote for each cell. It requires
/// no network or model files and never changes source pixels. Flat images,
/// missing buffers and windows that do not improve on the centre fall back to
/// the historical centre crop.
fn subject_aware_crop_origin(
    bytes: &[u8],
    source_w: usize,
    source_h: usize,
    visible_w: f32,
    visible_h: f32,
) -> Option<(f32, f32)> {
    let centre_left = (source_w as f32 - visible_w) * 0.5;
    let centre_top = (source_h as f32 - visible_h) * 0.5;
    if source_w < 2
        || source_h < 2
        || bytes.len() < source_w.saturating_mul(source_h).saturating_mul(4)
    {
        return None;
    }
    let max_dimension = source_w.max(source_h);
    let grid_w = (96usize.saturating_mul(source_w) / max_dimension)
        .max(1)
        .min(source_w);
    let grid_h = (96usize.saturating_mul(source_h) / max_dimension)
        .max(1)
        .min(source_h);
    if grid_w < 2 || grid_h < 2 {
        return None;
    }

    // Point samples are enough for crop selection and keep this bounded even
    // when the source is a full-size frame or an imported 520px preview.
    let mut cells = Vec::with_capacity(grid_w * grid_h);
    let mut mean = [0.0f32; 3];
    for gy in 0..grid_h {
        let source_y = ((gy as f32 + 0.5) * source_h as f32 / grid_h as f32)
            .floor()
            .min((source_h - 1) as f32) as usize;
        for gx in 0..grid_w {
            let source_x = ((gx as f32 + 0.5) * source_w as f32 / grid_w as f32)
                .floor()
                .min((source_w - 1) as f32) as usize;
            let index = (source_y * source_w + source_x) * 4;
            // RenderImage stores BGRA; all colour calculations use RGB.
            let rgb = [
                bytes[index + 2] as f32 / 255.0,
                bytes[index + 1] as f32 / 255.0,
                bytes[index] as f32 / 255.0,
            ];
            for channel in 0..3 {
                mean[channel] += rgb[channel];
            }
            cells.push(rgb);
        }
    }
    let cell_count = (grid_w * grid_h) as f32;
    for channel in &mut mean {
        *channel /= cell_count;
    }

    let luma = |rgb: [f32; 3]| 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    let mut energy = vec![0.0f32; grid_w * grid_h];
    for gy in 0..grid_h {
        for gx in 0..grid_w {
            let index = gy * grid_w + gx;
            let rgb = cells[index];
            let mut gradient = 0.0f32;
            let mut neighbours = 0.0f32;
            if gx + 1 < grid_w {
                let other = cells[index + 1];
                let colour = (rgb[0] - other[0]).abs()
                    + (rgb[1] - other[1]).abs()
                    + (rgb[2] - other[2]).abs();
                gradient += (luma(rgb) - luma(other)).abs() * 0.7 + colour / 3.0;
                neighbours += 1.0;
            }
            if gy + 1 < grid_h {
                let other = cells[index + grid_w];
                let colour = (rgb[0] - other[0]).abs()
                    + (rgb[1] - other[1]).abs()
                    + (rgb[2] - other[2]).abs();
                gradient += (luma(rgb) - luma(other)).abs() * 0.7 + colour / 3.0;
                neighbours += 1.0;
            }
            gradient /= neighbours.max(1.0);
            let saturation = rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2]);

            let r = rgb[0] * 255.0;
            let g = rgb[1] * 255.0;
            let b = rgb[2] * 255.0;
            let y = 0.299 * r + 0.587 * g + 0.114 * b;
            let cb = 128.0 - 0.168736 * r - 0.331264 * g + 0.5 * b;
            let cr = 128.0 + 0.5 * r - 0.418688 * g - 0.081312 * b;
            let skin_like =
                y > 48.0 && (80.0..=136.0).contains(&cb) && (132.0..=180.0).contains(&cr);
            let skin = if skin_like { 1.0 } else { 0.0 };
            let deviation = ((rgb[0] - mean[0]).powi(2)
                + (rgb[1] - mean[1]).powi(2)
                + (rgb[2] - mean[2]).powi(2))
            .sqrt()
                / 3.0f32.sqrt();
            energy[index] = 0.58 * gradient + 0.16 * saturation + 0.20 * skin + 0.24 * deviation;
        }
    }

    let horizontal: Vec<f32> = (0..grid_w)
        .map(|x| (0..grid_h).map(|y| energy[y * grid_w + x]).sum())
        .collect();
    let vertical: Vec<f32> = (0..grid_h)
        .map(|y| energy[y * grid_w..(y + 1) * grid_w].iter().sum())
        .collect();
    let crop_axis = |weights: &[f32], visible_fraction: f32| -> Option<f32> {
        let total: f32 = weights.iter().sum();
        if weights.len() < 2 || total <= 1.0e-6 || !visible_fraction.is_finite() {
            return None;
        }
        let span = ((visible_fraction.clamp(0.0, 1.0) * weights.len() as f32).round() as usize)
            .clamp(1, weights.len());
        if span >= weights.len() {
            return None;
        }
        let centre_start = (weights.len() - span) / 2;
        let centre_score: f32 = weights[centre_start..centre_start + span].iter().sum();
        let mut best_start = centre_start;
        let mut best_score = centre_score;
        for start in 0..=weights.len() - span {
            let score: f32 = weights[start..start + span].iter().sum();
            let better = score > best_score + 1.0e-6;
            let equally_good_but_centrer = (score - best_score).abs() <= 1.0e-6
                && (start as f32 - (weights.len() - span) as f32 * 0.5).abs()
                    < (best_start as f32 - (weights.len() - span) as f32 * 0.5).abs();
            if better || equally_good_but_centrer {
                best_start = start;
                best_score = score;
            }
        }
        // Small sensor noise must not make a thumbnail wander. A 0.4% gain in
        // captured attention is required before leaving the exact centre.
        if best_score <= centre_score + total * 0.004 {
            return None;
        }
        Some(best_start as f32 / weights.len() as f32)
    };

    let mut left = centre_left;
    if centre_left > 0.05
        && let Some(fraction) = crop_axis(&horizontal, visible_w / source_w as f32)
    {
        left = (fraction * source_w as f32).clamp(0.0, centre_left * 2.0);
    }
    let mut top = centre_top;
    if centre_top > 0.05
        && let Some(fraction) = crop_axis(&vertical, visible_h / source_h as f32)
    {
        top = (fraction * source_h as f32).clamp(0.0, centre_top * 2.0);
    }
    Some((left, top))
}

/// Builds the canonical rail thumbnail from any source aspect ratio.
///
/// Flutter's _Thumb paints every photo with `BoxFit.cover` inside the 71×48
/// rounded frame, then applies the 20-coefficient saturation matrix once.
/// Baking a rounded mask onto an unscaled portrait/panorama texture and
/// letting GPUI crop later moves the mask away from the visible corners.
/// Instead we crop with a weighted source-area filter here, producing one
/// fixed 2× texture whose aspect exactly equals 71:48. The default is a
/// centre crop; the opt-in subject-aware path only changes the crop origin.
/// Saturation and the 8px logical corner mask are baked on this final visible
/// composition; the two tray modules scale the same prepared texture in
/// their own layouts.
#[cfg(test)]
pub(super) fn thumbnail_display_image(image: &Arc<RenderImage>) -> Arc<RenderImage> {
    thumbnail_display_image_with_crop(image, false)
}

/// Builds the canonical rail texture using either the historical centre crop
/// or STILL's local visual-attention heuristic. Both modes share the exact
/// same texture dimensions, colour treatment and rounded mask.
pub(super) fn thumbnail_display_image_with_crop(
    image: &Arc<RenderImage>,
    subject_aware: bool,
) -> Arc<RenderImage> {
    let size = image.size(0);
    let source_w = size.width.0 as usize;
    let source_h = size.height.0 as usize;
    let bytes = image.as_bytes(0).expect("decoded thumbnail BGRA pixels");
    let mut rgba = Vec::with_capacity(THUMBNAIL_TEXTURE_W * THUMBNAIL_TEXTURE_H * 4);

    // BoxFit.cover: scale so both target axes are filled. The inverse scale
    // converts target footprints to source px. Without saliency information
    // (or when it is flat/uniform) this remains the original centre crop.
    let scale = (THUMBNAIL_TEXTURE_W as f32 / source_w.max(1) as f32)
        .max(THUMBNAIL_TEXTURE_H as f32 / source_h.max(1) as f32);
    let visible_w = THUMBNAIL_TEXTURE_W as f32 / scale;
    let visible_h = THUMBNAIL_TEXTURE_H as f32 / scale;
    let centre_left = (source_w as f32 - visible_w) * 0.5;
    let centre_top = (source_h as f32 - visible_h) * 0.5;
    let (crop_left, crop_top) = if subject_aware {
        subject_aware_crop_origin(bytes, source_w, source_h, visible_w, visible_h)
            .unwrap_or((centre_left, centre_top))
    } else {
        (centre_left, centre_top)
    };

    for oy in 0..THUMBNAIL_TEXTURE_H {
        let y0 = crop_top + oy as f32 / scale;
        let y1 = crop_top + (oy + 1) as f32 / scale;
        let sy_start = (y0.floor() as isize).clamp(0, source_h as isize - 1) as usize;
        let sy_end = (y1.ceil() as isize).clamp(sy_start as isize + 1, source_h as isize) as usize;
        for ox in 0..THUMBNAIL_TEXTURE_W {
            let x0 = crop_left + ox as f32 / scale;
            let x1 = crop_left + (ox + 1) as f32 / scale;
            let sx_start = (x0.floor() as isize).clamp(0, source_w as isize - 1) as usize;
            let sx_end =
                (x1.ceil() as isize).clamp(sx_start as isize + 1, source_w as isize) as usize;
            let mut sums = [0.0f32; 4];
            let mut total_weight = 0.0f32;
            for sy in sy_start..sy_end {
                let wy = (y1.min((sy + 1) as f32) - y0.max(sy as f32)).max(0.0);
                if wy <= 0.0 {
                    continue;
                }
                for sx in sx_start..sx_end {
                    let wx = (x1.min((sx + 1) as f32) - x0.max(sx as f32)).max(0.0);
                    let weight = wx * wy;
                    if weight <= 0.0 {
                        continue;
                    }
                    let index = (sy * source_w + sx) * 4;
                    for channel in 0..4 {
                        sums[channel] += bytes[index + channel] as f32 * weight;
                    }
                    total_weight += weight;
                }
            }
            let inverse = 1.0 / total_weight.max(f32::EPSILON);
            let blue = (sums[0] * inverse).round().clamp(0.0, 255.0) as u32;
            let green = (sums[1] * inverse).round().clamp(0.0, 255.0) as u32;
            let red = (sums[2] * inverse).round().clamp(0.0, 255.0) as u32;
            let alpha = (sums[3] * inverse).clamp(0.0, 255.0);
            let red_out = ((red * 59344 + green * 5625 + blue * 568 + 32768) >> 16).min(255) as u8;
            let green_out =
                ((red * 1672 + green * 63296 + blue * 568 + 32768) >> 16).min(255) as u8;
            let blue_out =
                ((red * 1672 + green * 5625 + blue * 64793 + 32768) >> 16).min(255) as u8;

            // Evaluate the corner mask in the final visible 71×48 logical
            // frame. Texture pixels are exactly 2× that frame.
            let display_x = (ox as f32 + 0.5) * 71.0 / THUMBNAIL_TEXTURE_W as f32;
            let display_y = (oy as f32 + 0.5) * 48.0 / THUMBNAIL_TEXTURE_H as f32;
            let radius = 8.0f32;
            let qx = (display_x - 35.5).abs() - (35.5 - radius);
            let qy = (display_y - 24.0).abs() - (24.0 - radius);
            let sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let corner_coverage = (0.5 - sdf).clamp(0.0, 1.0);
            rgba.extend_from_slice(&[
                red_out,
                green_out,
                blue_out,
                (alpha * corner_coverage).round() as u8,
            ]);
        }
    }
    render_image_from_rgba(THUMBNAIL_TEXTURE_W, THUMBNAIL_TEXTURE_H, rgba)
}

fn small_dimensions(width: usize, height: usize, long_side: usize) -> (usize, usize) {
    if width >= height {
        (
            long_side,
            ((long_side as f32 * height as f32 / width.max(1) as f32).round() as usize).max(1),
        )
    } else {
        (
            ((long_side as f32 * width as f32 / height.max(1) as f32).round() as usize).max(1),
            long_side,
        )
    }
}

/// Point-samples the photograph on a compact grid without area averaging.
/// Palette extraction needs the colours actually present in the image; mixing
/// adjacent pixels first would flatten the very accents we want to retain.
fn sample_rgb_points(rgba: &[u8], width: usize, height: usize, long_side: usize) -> Vec<[f32; 3]> {
    let (sample_w, sample_h) = small_dimensions(width, height, long_side);
    let mut result = Vec::with_capacity(sample_w * sample_h);
    for oy in 0..sample_h {
        let y = ((oy as f32 + 0.5) * height as f32 / sample_h as f32)
            .floor()
            .clamp(0.0, height.saturating_sub(1) as f32) as usize;
        for ox in 0..sample_w {
            let x = ((ox as f32 + 0.5) * width as f32 / sample_w as f32)
                .floor()
                .clamp(0.0, width.saturating_sub(1) as f32) as usize;
            let index = (y * width + x) * 4;
            result.push([
                rgba[index] as f32 / 255.0,
                rgba[index + 1] as f32 / 255.0,
                rgba[index + 2] as f32 / 255.0,
            ]);
        }
    }
    result
}

/// CSS-like background-size: cover with an additional zoom around the centre.
/// The crop extends beyond the visible canvas so low-resolution blur never
/// reveals a transparent or clamped edge.
fn resample_cover_zoomed(
    rgba: &[u8],
    width: usize,
    height: usize,
    out_width: usize,
    out_height: usize,
    zoom: f32,
) -> Vec<[f32; 3]> {
    let source_aspect = width as f32 / height.max(1) as f32;
    let target_aspect = out_width as f32 / out_height.max(1) as f32;
    let (mut crop_width, mut crop_height) = if target_aspect >= source_aspect {
        (width as f32, width as f32 / target_aspect)
    } else {
        (height as f32 * target_aspect, height as f32)
    };
    crop_width /= zoom.max(1.0);
    crop_height /= zoom.max(1.0);
    let crop_left = (width as f32 - crop_width) * 0.5;
    let crop_top = (height as f32 - crop_height) * 0.5;
    let mut result = vec![[0.0f32; 3]; out_width * out_height];
    for oy in 0..out_height {
        let y0 = (crop_top + oy as f32 * crop_height / out_height as f32).floor() as isize;
        let y1 = (crop_top + (oy + 1) as f32 * crop_height / out_height as f32)
            .ceil()
            .max((y0 + 1) as f32) as isize;
        for ox in 0..out_width {
            let x0 = (crop_left + ox as f32 * crop_width / out_width as f32).floor() as isize;
            let x1 = (crop_left + (ox + 1) as f32 * crop_width / out_width as f32)
                .ceil()
                .max((x0 + 1) as f32) as isize;
            let mut sum = [0.0f32; 3];
            let mut count = 0.0f32;
            for sy in y0..y1 {
                let sy = sy.clamp(0, height as isize - 1) as usize;
                for sx in x0..x1 {
                    let sx = sx.clamp(0, width as isize - 1) as usize;
                    let index = (sy * width + sx) * 4;
                    sum[0] += rgba[index] as f32 / 255.0;
                    sum[1] += rgba[index + 1] as f32 / 255.0;
                    sum[2] += rgba[index + 2] as f32 / 255.0;
                    count += 1.0;
                }
            }
            result[oy * out_width + ox] = [
                sum[0] / count.max(1.0),
                sum[1] / count.max(1.0),
                sum[2] / count.max(1.0),
            ];
        }
    }
    result
}

pub(super) fn luma(color: [f32; 3]) -> f32 {
    0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]
}

const PALETTE_CLUSTERS: usize = 12;

#[derive(Clone, Copy, Debug)]
struct SampledPaletteColor {
    rgb: [f32; 3],
    count: usize,
}

#[derive(Clone, Debug)]
pub(super) struct PhotoPalette {
    /// Six distinct colours sampled from the photograph, ordered coolest to
    /// warmest. Every entry is an actual point-sampled photo pixel chosen as
    /// its cluster's representative. The chromatic gate chooses the primary
    /// and secondary from these verbatim pigments; no hue is synthesized.
    pub(super) lights: [[u8; 3]; MATERIAL_COLOR_COUNT],
    /// Most populated real photo representative: the material's primary hue.
    pub(super) primary: [u8; 3],
    /// A populated representative far from the primary in perceptual palette
    /// space: the secondary hue. Both are verbatim sampled photo pixels.
    pub(super) secondary: [u8; 3],
    /// Representative of the most populated chromatic cluster in the photo
    /// sample. Only a small dark-reserve exposure uses it; it is never promoted
    /// to a third vivid mesh pigment.
    pub(super) dominant: [u8; 3],
}

fn rgb_to_u8(color: [f32; 3]) -> [u8; 3] {
    std::array::from_fn(|channel| (color[channel] * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn chroma(color: [f32; 3]) -> f32 {
    color[0].max(color[1]).max(color[2]) - color[0].min(color[1]).min(color[2])
}

/// Strict chromatic pigment gate for the black-reserve material. Desaturated
/// slate, taupe, grey-blue and dusty mauve are rejected even though their RGB
/// channels are not exactly equal. A truly greyscale source is handled by the
/// explicit fallback in palette extraction, never by relaxing this gate.
pub(super) fn chromatic_pigment(color: [f32; 3]) -> bool {
    let peak = color[0].max(color[1]).max(color[2]).max(0.0001);
    let spread = chroma(color);
    luma(color) >= 0.10 && spread >= 0.20 && spread / peak >= 0.35
}

fn rgb_distance(left: [f32; 3], right: [f32; 3]) -> f32 {
    (left[0] - right[0]).powi(2) + (left[1] - right[1]).powi(2) + (left[2] - right[2]).powi(2)
}

/// Perceptual selection space for palette diversity. Chromaticity dominates,
/// with a smaller luminance axis so related dark/mid/bright shades can coexist
/// without crowding out a genuinely different hue.
fn palette_feature(color: [f32; 3]) -> [f32; 3] {
    let sum = (color[0] + color[1] + color[2]).max(0.0001);
    let rg = color[0] / sum - color[1] / sum;
    let bg = color[2] / sum - color[1] / sum;
    [rg * 6.0, bg * 6.0, (luma(color) - 0.42) * 0.20]
}

fn palette_feature_distance(left: [f32; 3], right: [f32; 3]) -> f32 {
    rgb_distance(palette_feature(left), palette_feature(right)).sqrt()
}

/// Extracts a multi-hue ambient palette exclusively from the photograph.
///
/// The image is area-sampled to a compact grid, near-black/near-white and
/// neutral pixels are skipped when enough chromatic material exists, and
/// deterministic k-means finds twelve recurring colours. Six well-populated,
/// visually distinct clusters become the GPU fields. No fixed hue, saturation
/// boost or colour-to-colour tint is added here: opacity carries the light
/// volume while RGB comes straight from the photo's own clusters.
pub(super) fn extract_photo_palette(rgba: &[u8], width: usize, height: usize) -> PhotoPalette {
    let sample = sample_rgb_points(rgba, width, height, 80);
    let all_mean = sample.iter().fold([0.0f32; 3], |mut sum, color| {
        for channel in 0..3 {
            sum[channel] += color[channel];
        }
        sum
    });
    let all_mean = std::array::from_fn(|channel| all_mean[channel] / sample.len() as f32);
    let valid: Vec<[f32; 3]> = sample
        .iter()
        .copied()
        .filter(|color| {
            let y = luma(*color);
            (0.035..=0.96).contains(&y) && chroma(*color) > 0.025
        })
        .collect();
    let pixels = if valid.is_empty() { sample } else { valid };
    let mut centers = vec![[
        pixels.iter().map(|pixel| pixel[0]).sum::<f32>() / pixels.len() as f32,
        pixels.iter().map(|pixel| pixel[1]).sum::<f32>() / pixels.len() as f32,
        pixels.iter().map(|pixel| pixel[2]).sum::<f32>() / pixels.len() as f32,
    ]];
    while centers.len() < PALETTE_CLUSTERS && centers.len() < pixels.len() {
        let next = pixels
            .iter()
            .copied()
            .max_by(|left, right| {
                let distance = |color: [f32; 3]| {
                    centers
                        .iter()
                        .map(|center| rgb_distance(color, *center))
                        .fold(f32::MAX, f32::min)
                };
                distance(*left).total_cmp(&distance(*right))
            })
            .unwrap_or(all_mean);
        if centers
            .iter()
            .any(|center| rgb_distance(*center, next) < 0.000001)
        {
            break;
        }
        centers.push(next);
    }
    let mut counts = vec![0usize; centers.len()];
    for _ in 0..12 {
        let mut sums = vec![[0.0f32; 3]; centers.len()];
        counts.fill(0);
        for color in &pixels {
            let nearest = centers
                .iter()
                .enumerate()
                .min_by(|(_, left), (_, right)| {
                    rgb_distance(*color, **left).total_cmp(&rgb_distance(*color, **right))
                })
                .map(|(index, _)| index)
                .unwrap_or(0);
            counts[nearest] += 1;
            for channel in 0..3 {
                sums[nearest][channel] += color[channel];
            }
        }
        for (index, center) in centers.iter_mut().enumerate() {
            if counts[index] > 0 {
                for channel in 0..3 {
                    center[channel] = sums[index][channel] / counts[index] as f32;
                }
            }
        }
    }
    let mut candidates: Vec<SampledPaletteColor> = centers
        .into_iter()
        .zip(counts)
        .filter(|(_, count)| *count > 0)
        .map(|(center, count)| {
            // A centroid describes the cluster, but the emitted colour is the
            // real member pixel closest to it. Thus every palette RGB exists
            // verbatim in the photo sample instead of being a synthesized
            // average or a boosted approximation.
            let rgb = pixels
                .iter()
                .copied()
                .min_by(|left, right| {
                    rgb_distance(*left, center).total_cmp(&rgb_distance(*right, center))
                })
                .unwrap_or(center);
            SampledPaletteColor { rgb, count }
        })
        .collect();
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.count));
    let dominant = rgb_to_u8(candidates[0].rgb);

    let mut selected: Vec<SampledPaletteColor> = Vec::with_capacity(MATERIAL_COLOR_COUNT);
    while selected.len() < MATERIAL_COLOR_COUNT {
        let next = candidates
            .iter()
            .filter(|candidate| {
                !selected
                    .iter()
                    .any(|chosen| chosen.count == candidate.count && chosen.rgb == candidate.rgb)
            })
            .filter(|candidate| luma(candidate.rgb) >= 0.11 && chroma(candidate.rgb) >= 0.025)
            .max_by(|left, right| {
                let relevance = |candidate: &SampledPaletteColor| {
                    let weight = (candidate.count as f32).powf(0.20);
                    if selected.is_empty() {
                        weight * chroma(candidate.rgb)
                    } else {
                        let novelty = selected
                            .iter()
                            .map(|chosen| palette_feature_distance(candidate.rgb, chosen.rgb))
                            .fold(f32::MAX, f32::min);
                        weight * novelty
                    }
                };
                relevance(left).total_cmp(&relevance(right))
            })
            .copied();
        let Some(next) = next else {
            break;
        };
        selected.push(next);
    }
    for candidate in &candidates {
        if selected.len() == MATERIAL_COLOR_COUNT {
            break;
        }
        selected.push(*candidate);
    }
    while selected.len() < MATERIAL_COLOR_COUNT {
        // A very low-colour or greyscale photo legitimately has fewer than six
        // representatives. Reuse real sampled colours instead of padding with
        // the mean centroid, which would be a newly synthesized tint.
        selected.push(candidates[selected.len() % candidates.len()]);
    }
    // Pick two actual representatives for the high-contrast material. The
    // primary balances cluster population with visible colour energy; the
    // secondary must also be perceptually distinct. Neither is synthesized.
    let salience = |candidate: &SampledPaletteColor| {
        (candidate.count as f32).max(1.0).powf(0.22)
            * (chroma(candidate.rgb) + 0.035)
            * (0.38 + luma(candidate.rgb))
    };
    let pigmented: Vec<SampledPaletteColor> = selected
        .iter()
        .copied()
        .filter(|candidate| chromatic_pigment(candidate.rgb))
        .collect();
    let pigment_pool = if pigmented.is_empty() {
        // A genuinely greyscale photograph contains no chromatic pixel to
        // sample. Only in that case may its own neutral representatives pass.
        selected.clone()
    } else {
        pigmented
    };
    let primary = pigment_pool
        .iter()
        .copied()
        .max_by(|left, right| salience(left).total_cmp(&salience(right)))
        .unwrap_or(pigment_pool[0])
        .rgb;
    let secondary = pigment_pool
        .iter()
        .copied()
        .filter(|candidate| candidate.rgb != primary)
        .max_by(|left, right| {
            (salience(left) * palette_feature_distance(primary, left.rgb))
                .total_cmp(&(salience(right) * palette_feature_distance(primary, right.rgb)))
        })
        .unwrap_or_else(|| pigment_pool[0])
        .rgb;
    selected.sort_by(|left, right| {
        (left.rgb[0] - left.rgb[2]).total_cmp(&(right.rgb[0] - right.rgb[2]))
    });
    let lights = std::array::from_fn(|index| rgb_to_u8(selected[index].rgb));
    PhotoPalette {
        lights,
        primary: rgb_to_u8(primary),
        secondary: rgb_to_u8(secondary),
        dominant,
    }
}

/// Separable Gaussian blur used by the frosted colour-sampling recipe.
fn gaussian_blur(pixels: &mut [[f32; 3]], width: usize, height: usize, sigma: f32) {
    let radius = (sigma * 3.0).ceil().max(1.0) as isize;
    let mut kernel = Vec::with_capacity((radius * 2 + 1) as usize);
    let mut total = 0.0f32;
    for offset in -radius..=radius {
        let weight = (-(offset as f32 * offset as f32) / (2.0 * sigma * sigma)).exp();
        kernel.push(weight);
        total += weight;
    }
    for weight in &mut kernel {
        *weight /= total;
    }
    let mut horizontal = vec![[0.0f32; 3]; pixels.len()];
    for y in 0..height {
        for x in 0..width {
            for (kernel_index, weight) in kernel.iter().enumerate() {
                let source_x = (x as isize + kernel_index as isize - radius)
                    .clamp(0, width as isize - 1) as usize;
                let source = pixels[y * width + source_x];
                for channel in 0..3 {
                    horizontal[y * width + x][channel] += source[channel] * weight;
                }
            }
        }
    }
    for y in 0..height {
        for x in 0..width {
            let mut result = [0.0f32; 3];
            for (kernel_index, weight) in kernel.iter().enumerate() {
                let source_y = (y as isize + kernel_index as isize - radius)
                    .clamp(0, height as isize - 1) as usize;
                let source = horizontal[source_y * width + x];
                for channel in 0..3 {
                    result[channel] += source[channel] * weight;
                }
            }
            pixels[y * width + x] = result;
        }
    }
}

/// Smooth Hermite interpolation used by the CPU snapshot and vignette math.
fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0).max(0.0001)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(super) const DEFAULT_WALL_BRIGHTNESS: f32 = 0.54;

const FROST_RECIPE_W: usize = 96;
const FROST_RECIPE_H: usize = 58;
const FROST_SIGMA: f32 = 2.15;
pub(super) const MATERIAL_PRIMARY_SLOT: usize = 2;
pub(super) const MATERIAL_SECONDARY_SLOT: usize = 5;

/// Compact, brightness-independent palette retained after a full decode.
#[derive(Clone)]
pub(super) struct WallRecipe {
    pub(super) palette: PhotoPalette,
    /// Gaussian-frosted area average of the photo. Its luminance only scales
    /// how brightly the two vivid pigments emerge; its RGB is never emitted.
    pub(super) frosted_overall: [f32; 3],
}

/// Vivid pigments come from actual point-sampled photo colours. In parallel,
/// a separable Gaussian frost measures the broad image energy and attenuates
/// pigment brightness. The absorbent surround itself is always pure black, so
/// frost cannot introduce a grey or an invented tint.
pub(super) fn prepare_wall_recipe(rgba: &[u8], width: usize, height: usize) -> WallRecipe {
    let started = Instant::now();
    let palette_started = Instant::now();
    let palette = extract_photo_palette(rgba, width, height);
    let palette_ms = palette_started.elapsed().as_secs_f64() * 1000.0;
    let resample_started = Instant::now();
    let mut frosted =
        resample_cover_zoomed(rgba, width, height, FROST_RECIPE_W, FROST_RECIPE_H, 1.0);
    let resample_ms = resample_started.elapsed().as_secs_f64() * 1000.0;
    let blur_started = Instant::now();
    gaussian_blur(&mut frosted, FROST_RECIPE_W, FROST_RECIPE_H, FROST_SIGMA);
    let blur_ms = blur_started.elapsed().as_secs_f64() * 1000.0;
    let frosted_overall = frosted.iter().fold([0.0f32; 3], |mut sum, color| {
        for channel in 0..3 {
            sum[channel] += color[channel];
        }
        sum
    });
    let frosted_overall = std::array::from_fn(|channel| {
        frosted_overall[channel] / (FROST_RECIPE_W * FROST_RECIPE_H) as f32
    });
    if super::trace_enabled() {
        trace(&format!(
            "wall_recipe_stage in={}x{} frosted={}x{} resample_ms={:.3} blur_ms={:.3} palette_ms={:.3} total_ms={:.3}",
            width,
            height,
            FROST_RECIPE_W,
            FROST_RECIPE_H,
            resample_ms,
            blur_ms,
            palette_ms,
            started.elapsed().as_secs_f64() * 1000.0
        ));
    }
    WallRecipe {
        palette,
        frosted_overall,
    }
}

fn pigmented_material_colors(
    primary: [u8; 3],
    secondary: [u8; 3],
    gain: f32,
    frosted_attenuation: f32,
) -> ([[f32; 4]; WALL_MATERIAL_MAX_COLORS], u8, f32) {
    // Six trajectory slots, but only two carry pigment: the photograph's
    // populated chromatic primary and a distinct chromatic secondary,
    // byte-for-byte at full exposure. Unused slots carry no colour or alpha.
    // Black comes only from the luminance gate; no grey or invented tint is
    // ever inserted as a pigment.
    let mut colors = [[0.0f32; 4]; WALL_MATERIAL_MAX_COLORS];
    let intensity = (gain * MATERIAL_PALETTE_LEVEL * frosted_attenuation).clamp(0.28, 0.80);
    let pigment = |source: [u8; 3]| -> [f32; 4] {
        [
            (source[0] as f32 / 255.0 * intensity).clamp(0.0, 1.0),
            (source[1] as f32 / 255.0 * intensity).clamp(0.0, 1.0),
            (source[2] as f32 / 255.0 * intensity).clamp(0.0, 1.0),
            1.0,
        ]
    };
    colors[MATERIAL_PRIMARY_SLOT] = pigment(primary);
    colors[MATERIAL_SECONDARY_SLOT] = pigment(secondary);
    (colors, MATERIAL_COLOR_COUNT as u8, intensity)
}

pub(super) fn material_absorber(dominant: [u8; 3], gain: f32) -> [f32; 3] {
    // The single most frequent sampled photo colour supplies the hue. Keep
    // its channel ratios and calibrate only the darkest visible exposure, so
    // dark dominant colours still leave a readable coloured reserve without
    // introducing another hue.
    let source = dominant.map(|channel| channel as f32 / 255.0);
    let peak = source[0].max(source[1]).max(source[2]).max(0.0001);
    let intensity = (MATERIAL_ABSORBER_LEVEL * gain).clamp(0.0, 0.11);
    source.map(|channel| channel / peak * intensity)
}

/// Glassloom-style Gaussian frost may dim the pigment energy according to the
/// photo's broad mean light, but it is never allowed to emit a grey or tinted
/// pixel. The operation is a scalar fade of the two verbatim pigments toward
/// the black reserve.
fn frosted_attenuation(frosted_overall: [f32; 3]) -> f32 {
    (0.84 + 0.24 * luma(frosted_overall)).clamp(0.86, 1.0)
}

fn material_fract(value: f32) -> f32 {
    value - value.floor()
}

#[allow(clippy::approx_constant)] // preserve Paper Shaders' literal hash21 constant
fn material_hash21(mut p: [f32; 2]) -> f32 {
    p[0] = material_fract(p[0] * 0.3183099) + 0.1;
    p[1] = material_fract(p[1] * 0.3678794) + 0.1;
    let dot = p[0] * (p[0] + 19.19) + p[1] * (p[1] + 19.19);
    p[0] += dot;
    p[1] += dot;
    material_fract(p[0] * p[1])
}

fn material_value_noise(st: [f32; 2]) -> f32 {
    let i = [st[0].floor(), st[1].floor()];
    let f = [material_fract(st[0]), material_fract(st[1])];
    let a = material_hash21(i);
    let b = material_hash21([i[0] + 1.0, i[1]]);
    let c = material_hash21([i[0], i[1] + 1.0]);
    let d = material_hash21([i[0] + 1.0, i[1] + 1.0]);
    let u = [
        f[0] * f[0] * (3.0 - 2.0 * f[0]),
        f[1] * f[1] * (3.0 - 2.0 * f[1]),
    ];
    let x1 = a + (b - a) * u[0];
    let x2 = c + (d - c) * u[0];
    x1 + (x2 - x1) * u[1]
}

fn material_rotate(uv: [f32; 2], theta: f32) -> [f32; 2] {
    let (sin, cos) = theta.sin_cos();
    [cos * uv[0] - sin * uv[1], sin * uv[0] + cos * uv[1]]
}

pub(super) fn material_position(index: usize, t: f32) -> [f32; 2] {
    let i = index as f32;
    let a = i * 0.37;
    let b = 0.6 + material_fract(i / 3.0) * 0.9;
    let c = 0.8 + material_fract((i + 1.0) / 4.0);
    [
        0.5 + 0.5 * (t * b + a).sin(),
        0.5 + 0.5 * (t * c + a * 1.5).cos(),
    ]
}

/// CPU twin of the final presentation shader's Paper MeshGradient port. It is
/// used only for small cached still frames (preview/rail fallback/album load);
/// live exhibition flow runs entirely in composite.hlsl.
fn wall_mesh_cpu(
    colors: &[[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    count: usize,
    mut uv: [f32; 2],
    time: f32,
) -> ([f32; 3], f32) {
    const FIRST_FRAME_OFFSET: f32 = 41.5;
    let t = 0.5 * (time + FIRST_FRAME_OFFSET);
    let grain_uv = [uv[0] * 1000.0, uv[1] * 1000.0];
    let mixer_grain = if MATERIAL_GRAIN_MIXER > 0.0 {
        0.4 * MATERIAL_GRAIN_MIXER * (material_value_noise(grain_uv) - 0.5)
    } else {
        0.0
    };
    let radius = smoothstep(0.0, 1.0, (uv[0] - 0.5).hypot(uv[1] - 0.5));
    let center = 1.0 - radius;
    for warp in 1..=2 {
        let fi = warp as f32;
        uv[0] += MATERIAL_DISTORTION * center / fi
            * (t + fi * 0.4 * smoothstep(0.0, 1.0, uv[1])).sin()
            * (0.2 * t + fi * 2.4 * smoothstep(0.0, 1.0, uv[1])).cos();
        uv[1] +=
            MATERIAL_DISTORTION * center / fi * (t + fi * 2.0 * smoothstep(0.0, 1.0, uv[0])).cos();
    }
    let rotated = material_rotate([uv[0] - 0.5, uv[1] - 0.5], -3.0 * MATERIAL_SWIRL * radius);
    let rotated = [rotated[0] + 0.5, rotated[1] + 0.5];
    let mut color = [0.0f32; 3];
    let mut total_weight = 0.0f32;
    let mut family_weights = [0.0f32; 2];
    for (index, sampled) in colors
        .iter()
        .take(count.min(WALL_MATERIAL_MAX_COLORS))
        .enumerate()
    {
        let position = material_position(index, t);
        let dx = rotated[0] - (position[0] + mixer_grain);
        let dy = rotated[1] - (position[1] + mixer_grain);
        let distance = dx.hypot(dy).powf(3.5);
        let weight = 1.0 / (distance + 1e-3);
        let active_weight = sampled[3] * weight;
        for channel in 0..3 {
            color[channel] += sampled[channel] * active_weight;
        }
        total_weight += active_weight;
        if sampled[3] > 0.0 {
            family_weights[usize::from(!(1..=3).contains(&index))] += active_weight;
        }
    }
    for channel in &mut color {
        *channel /= total_weight.max(1e-4);
    }
    if MATERIAL_GRAIN_OVERLAY > 0.0 {
        let rotated = material_rotate(grain_uv, 1.0);
        let grain = material_value_noise([rotated[0] + 3.0, rotated[1] + 3.0]);
        let rotated = material_rotate(grain_uv, 2.0);
        let grain_alt = material_value_noise([rotated[0] - 1.0, rotated[1] - 1.0]);
        let grain = (grain + (grain_alt - grain) * 0.5).powf(1.3);
        let grain_v = grain * 2.0 - 1.0;
        let grain_color = if grain_v >= 0.0 { 1.0 } else { 0.0 };
        let strength = MATERIAL_GRAIN_OVERLAY * grain_v.abs();
        let strength = strength.powf(0.8);
        let mix = (0.35 * strength).min(1.0);
        for channel in &mut color {
            *channel += (grain_color - *channel) * mix;
        }
    }
    let dominance = family_weights[0].max(family_weights[1]) / total_weight.max(1e-4);
    (color, dominance)
}

fn glass_gaussian(value: f32, center: f32, width: f32) -> f32 {
    let offset = (value - center) / width;
    (-offset * offset).exp()
}

/// CPU twin of Glassloom-inspired finish in composite.hlsl. It bends only the
/// material lookup, preserves the face's own hue under the directional crest,
/// and adds a small neutral glint/halo with a soft lower shadow.
pub(super) fn grade_wall_saturation_cpu(mut color: [f32; 3], saturation: f32) -> [f32; 3] {
    let luma = 0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2];
    for channel in &mut color {
        *channel = (luma + (*channel - luma) * saturation).max(0.0);
    }
    color
}

fn glass_finish_cpu(mut glass: [f32; 3], uv: [f32; 2], rail: bool, strength: f32) -> [f32; 3] {
    if strength <= 0.0001 {
        return glass.map(|channel| channel.clamp(0.0, 1.0));
    }
    let (hue_gain, glint, lower_shadow) = if rail {
        let left_shoulder = glass_gaussian(uv[0], 0.075, 0.070);
        let right_shoulder = 0.72 * glass_gaussian(uv[0], 0.925, 0.078);
        let shoulders = left_shoulder + right_shoulder;
        let crest = glass_gaussian(uv[1], 0.062, 0.072) * shoulders;
        let halo = glass_gaussian(uv[1], 0.075, 0.205) * (0.30 + 0.70 * shoulders.clamp(0.0, 1.0));
        let sweep_x = 0.705 - 0.255 * uv[1] + 0.028 * (std::f32::consts::TAU * uv[1] + 0.45).sin();
        let sweep = glass_gaussian(uv[0], sweep_x, 0.072);
        let lower = glass_gaussian(uv[1], 1.0, 0.105);
        (
            0.105 * halo + 0.085 * crest + 0.095 * sweep,
            0.060 * crest + 0.016 * halo + 0.030 * sweep,
            0.055 * lower,
        )
    } else {
        let left_shoulder = glass_gaussian(uv[0], 0.075, 0.095);
        let right_shoulder = 0.68 * glass_gaussian(uv[0], 0.925, 0.110);
        let shoulders = left_shoulder + right_shoulder;
        let shoulder_depth = 0.013 + 0.055 * (2.0 * uv[0] - 1.0).abs().powi(8);
        let crest = glass_gaussian(uv[1], shoulder_depth, 0.018) * shoulders;
        let halo = glass_gaussian(uv[1], 0.045, 0.112) * (0.34 + 0.66 * shoulders.clamp(0.0, 1.0));
        let sweep_x = 0.765 - 0.265 * uv[1] + 0.035 * (std::f32::consts::TAU * uv[1] + 0.65).sin();
        let sweep = glass_gaussian(uv[0], sweep_x, 0.112);
        let lower = glass_gaussian(uv[1], 1.0, 0.080);
        (
            0.105 * halo + 0.075 * crest + 0.070 * sweep,
            0.050 * crest + 0.015 * halo + 0.022 * sweep,
            0.040 * lower,
        )
    };
    let glint_tint = [0.92f32, 0.96, 0.985];
    for (index, channel) in glass.iter_mut().enumerate() {
        *channel = ((*channel * (1.0 + strength * hue_gain)
            + glint_tint[index] * strength * glint)
            * (1.0 - strength * lower_shadow))
            .clamp(0.0, 1.0);
    }
    glass
}

fn refract_surface_uv(window_uv: [f32; 2], glass_strength: f32) -> [f32; 2] {
    let top = (1.0 - window_uv[1] / 0.105).clamp(0.0, 1.0).powi(2);
    let bottom = (1.0 - (1.0 - window_uv[1]) / 0.105).clamp(0.0, 1.0).powi(2);
    let left = (1.0 - window_uv[0] / 0.085).clamp(0.0, 1.0).powi(2);
    let right = (1.0 - (1.0 - window_uv[0]) / 0.085).clamp(0.0, 1.0).powi(2);
    [
        (window_uv[0] + glass_strength * (0.016 * left - 0.016 * right)).clamp(0.0, 1.0),
        (window_uv[1] + glass_strength * (0.018 * top - 0.018 * bottom)).clamp(0.0, 1.0),
    ]
}

pub(super) fn wall_material_cpu(
    colors: &[[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    count: usize,
    absorber: [f32; 3],
    window_uv: [f32; 2],
    target_size: [f32; 2],
    time: f32,
) -> [f32; 3] {
    wall_material_tuned_cpu(
        colors,
        count,
        absorber,
        window_uv,
        target_size,
        time,
        DEFAULT_WALL_SATURATION,
        DEFAULT_WALL_GLASS,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn wall_material_tuned_cpu(
    colors: &[[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    count: usize,
    absorber: [f32; 3],
    window_uv: [f32; 2],
    target_size: [f32; 2],
    time: f32,
    saturation: f32,
    glass: f32,
) -> [f32; 3] {
    let sample_uv = refract_surface_uv(window_uv, glass);
    let short_side = target_size[0].min(target_size[1]).max(1.0);
    let ratio = (target_size[0].max(target_size[1]) / short_side).min(2.4);
    let object_uv = if target_size[0] >= target_size[1] {
        [(sample_uv[0] - 0.5) * ratio, 0.5 - sample_uv[1]]
    } else {
        [sample_uv[0] - 0.5, (0.5 - sample_uv[1]) * ratio]
    };
    let (mut color, dominance) = wall_mesh_cpu(
        colors,
        count,
        [object_uv[0] + 0.5, object_uv[1] + 0.5],
        time,
    );
    let visible_family = smoothstep(0.94, 0.9998, dominance);
    let black_field = 1.0 - visible_family;
    let centered = [window_uv[0] - 0.5, window_uv[1] - 0.5];
    let radial = (centered[0] * 1.02).hypot(centered[1] * 0.96);
    let edge = smoothstep(0.30, 0.80, radial);
    let rim = (1.0 - MATERIAL_VIGNETTE * edge) * MATERIAL_EXPOSURE;
    for (index, channel) in color.iter_mut().enumerate() {
        *channel = ((*channel * visible_family).max(0.0) * rim + absorber[index] * black_field)
            .clamp(0.0, 1.0);
    }
    let color = grade_wall_saturation_cpu(color, saturation);
    glass_finish_cpu(color, window_uv, false, glass)
}

#[cfg(test)]
fn rail_projection_cpu(
    colors: &[[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    count: usize,
    window_uv: [f32; 2],
    object_x: f32,
    phase: f32,
    flow_time: f32,
    pigment_peak: f32,
) -> [f32; 3] {
    let centered = [window_uv[0] - 0.5, window_uv[1] - 0.5];
    let radial = (centered[0] * 1.02).hypot(centered[1] * 0.96);
    let edge = smoothstep(0.30, 0.80, radial);
    let rim = (1.0 - MATERIAL_VIGNETTE * edge) * MATERIAL_EXPOSURE;
    let mut best_color = [0.0f32; 3];
    let mut best_peak = 0.0f32;
    for sample in 0..=8 {
        let object_y = (sample as f32 / 8.0 + phase).clamp(0.0, 1.0);
        let (mut color, dominance) = wall_mesh_cpu(colors, count, [object_x, object_y], flow_time);
        let visible_family = smoothstep(0.94, 0.9998, dominance);
        for channel in &mut color {
            *channel = ((*channel * visible_family).max(0.0) * rim).clamp(0.0, 1.0);
        }
        let peak = color[0].max(color[1]).max(color[2]);
        if peak > best_peak {
            best_peak = peak;
            best_color = color;
        }
    }
    let confidence = 0.88 * smoothstep(0.66, 0.96, best_peak / pigment_peak);
    for channel in &mut best_color {
        *channel *= confidence;
    }
    best_color
}

/// CPU twin of the minimal rail's optical projection of Paper's organic mesh.
/// Nine vertical samples per phase preserve the exhibition field's native
/// distortion, swirl, grain and family competition. A second phase 1.5 seconds
/// ahead prevents the rail from sinking into a briefly colourless interval.
#[cfg(test)]
pub(super) fn wall_rail_material_cpu(
    colors: &[[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    count: usize,
    window_uv: [f32; 2],
    time: f32,
) -> [f32; 3] {
    wall_rail_material_tuned_cpu(
        colors,
        count,
        window_uv,
        time,
        DEFAULT_WALL_SATURATION,
        DEFAULT_WALL_GLASS,
    )
}

#[cfg(test)]
pub(super) fn wall_rail_material_tuned_cpu(
    colors: &[[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    count: usize,
    window_uv: [f32; 2],
    time: f32,
    saturation: f32,
    glass: f32,
) -> [f32; 3] {
    let left_bend = (1.0 - window_uv[0] / 0.085).clamp(0.0, 1.0).powi(2);
    let right_bend = (1.0 - (1.0 - window_uv[0]) / 0.085).clamp(0.0, 1.0).powi(2);
    let sample_x = window_uv[0] + glass * (0.020 * left_bend - 0.020 * right_bend);
    let object_x = (sample_x - 0.5) * 2.4 + 0.5;
    let phase = (window_uv[1] - 0.5) * 0.055;
    let pigment_peak = colors
        .iter()
        .take(count.min(WALL_MATERIAL_MAX_COLORS))
        .map(|color| color[0].max(color[1]).max(color[2]).max(0.0) * color[3].clamp(0.0, 1.0))
        .fold(0.0001f32, f32::max);
    let nearest = rail_projection_cpu(
        colors,
        count,
        window_uv,
        object_x,
        phase,
        time,
        pigment_peak,
    );
    let distant = rail_projection_cpu(
        colors,
        count,
        window_uv,
        object_x,
        phase,
        time + 1.5,
        pigment_peak,
    );
    let nearest_peak = nearest[0].max(nearest[1]).max(nearest[2]);
    let distant_peak = distant[0].max(distant[1]).max(distant[2]);
    let color = if nearest_peak >= distant_peak {
        nearest
    } else {
        distant
    };
    let color = grade_wall_saturation_cpu(color, saturation);
    glass_finish_cpu(color, window_uv, true, glass)
}

pub(super) fn render_material_snapshot(
    colors: &[[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    count: u8,
    absorber: [f32; 3],
    time: f32,
) -> Arc<RenderImage> {
    let (width, height) = (WALL_TEXTURE_W, WALL_TEXTURE_H);
    let size = [width as f32, height as f32];
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let uv = [
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            ];
            let color = wall_material_cpu(colors, usize::from(count), absorber, uv, size, time);
            rgba.extend_from_slice(&[
                (color[0] * 255.0 + bayer_dither(x, y))
                    .round()
                    .clamp(0.0, 255.0) as u8,
                (color[1] * 255.0 + bayer_dither(x + 1, y))
                    .round()
                    .clamp(0.0, 255.0) as u8,
                (color[2] * 255.0 + bayer_dither(x + 2, y))
                    .round()
                    .clamp(0.0, 255.0) as u8,
                255,
            ]);
        }
    }
    render_image_from_rgba(width, height, rgba)
}

#[cfg(test)]
pub(super) fn render_rail_snapshot(
    colors: &[[f32; 4]; WALL_MATERIAL_MAX_COLORS],
    count: u8,
    time: f32,
) -> Arc<RenderImage> {
    let (width, height) = (RAIL_TEXTURE_W, RAIL_TEXTURE_H);
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let uv = [
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            ];
            let color = wall_rail_material_cpu(colors, usize::from(count), uv, time);
            rgba.extend_from_slice(&[
                (color[0] * 255.0 + bayer_dither(x, y))
                    .round()
                    .clamp(0.0, 255.0) as u8,
                (color[1] * 255.0 + bayer_dither(x + 1, y))
                    .round()
                    .clamp(0.0, 255.0) as u8,
                (color[2] * 255.0 + bayer_dither(x + 2, y))
                    .round()
                    .clamp(0.0, 255.0) as u8,
                255,
            ]);
        }
    }
    render_image_from_rgba(width, height, rgba)
}

pub(super) fn render_wall_environment(recipe: &WallRecipe, brightness: f32) -> WallLayer {
    let started = Instant::now();
    let gain = brightness.clamp(0.28, 0.78) / DEFAULT_WALL_BRIGHTNESS;
    let attenuation = frosted_attenuation(recipe.frosted_overall);
    let (material_colors, material_color_count, pigment_level) = pigmented_material_colors(
        recipe.palette.primary,
        recipe.palette.secondary,
        gain,
        attenuation,
    );
    let absorber = material_absorber(recipe.palette.dominant, gain);
    let blurred = render_material_snapshot(
        &material_colors,
        material_color_count,
        absorber,
        MATERIAL_TIME_ORIGIN,
    );
    let layer = WallLayer {
        blurred,
        material_colors,
        material_color_count,
        #[cfg(test)]
        rail_blurred: Arc::new(OnceLock::new()),
        absorber,
    };
    if super::trace_enabled() {
        trace(&format!(
            "wall_env_stage mode=black_reserve_mesh colors={} pigment_level={:.3} stops={:?} raw_lights={:?} total_ms={:.3}",
            material_color_count,
            pigment_level,
            material_colors[..usize::from(material_color_count)]
                .iter()
                .map(|color| format!("{:.3}/{:.3}/{:.3}", color[0], color[1], color[2]))
                .collect::<Vec<_>>(),
            recipe.palette.lights,
            started.elapsed().as_secs_f64() * 1000.0
        ));
    }
    layer
}

impl WallLayer {
    /// Packages the pigments for the presentation pass. During a photo or
    /// brightness transition both palettes are evaluated by the same GPU
    /// trajectories and dissolved with the established eased mix.
    pub(super) fn presentation_material(
        &self,
        previous: Option<&WallLayer>,
        time: f32,
        transition: f32,
        bounds: [f32; 4],
    ) -> WallMaterial {
        let mut material = WallMaterial::empty();
        material.colors = self.material_colors;
        material.color_count = self.material_color_count;
        if let Some(previous) = previous {
            material.previous_colors = previous.material_colors;
            material.previous_color_count = previous.material_color_count;
            material.transition = transition.clamp(0.0, 1.0);
        }
        material.time = time;
        material.bounds = bounds;
        material.distortion = MATERIAL_DISTORTION;
        material.swirl = MATERIAL_SWIRL;
        material.grain_mixer = MATERIAL_GRAIN_MIXER;
        material.grain_overlay = MATERIAL_GRAIN_OVERLAY;
        material.exposure = MATERIAL_EXPOSURE;
        material.vignette = MATERIAL_VIGNETTE;
        material.absorber = [self.absorber[0], self.absorber[1], self.absorber[2], 0.0];
        material
    }

    /// Same calibrated pigments and organic Paper mesh as the exhibition
    /// surface, evaluated as the rail's phase-stabilised optical projection.
    pub(super) fn presentation_rail_material(&self, time: f32, bounds: [f32; 4]) -> WallMaterial {
        let mut material = self.presentation_material(None, time, 1.0, bounds);
        material.layout = WallMaterialLayout::Rail;
        material
    }

    #[cfg(test)]
    pub(super) fn rail_snapshot(&self) -> Arc<RenderImage> {
        self.rail_blurred
            .get_or_init(|| {
                render_rail_snapshot(
                    &self.material_colors,
                    self.material_color_count,
                    MATERIAL_TIME_ORIGIN,
                )
            })
            .clone()
    }
}

/// STILL's own forest-green wall used when photo colour extraction is off.
/// It uses the same flowing material and finish, with only the established
/// neutral forest tones as pigment and no pixels from the selected photograph.
pub(super) fn build_still_base_wall(brightness: f32) -> WallLayer {
    let gain = brightness.clamp(0.28, 0.78) / DEFAULT_WALL_BRIGHTNESS;
    let warm = [118u8, 104, 70];
    let cold = [45u8, 102, 102];
    let (material_colors, material_color_count, _) =
        pigmented_material_colors(cold, warm, gain, 1.0);
    // Opting out of photo colour uses the average of the two fixed forest
    // pigments as the dark reserve's source, never a pixel from the photo.
    let forest_dominant =
        std::array::from_fn(|channel| ((cold[channel] as u16 + warm[channel] as u16) / 2) as u8);
    let absorber = material_absorber(forest_dominant, gain);
    let blurred = render_material_snapshot(
        &material_colors,
        material_color_count,
        absorber,
        MATERIAL_TIME_ORIGIN,
    );
    WallLayer {
        blurred,
        material_colors,
        material_color_count,
        #[cfg(test)]
        rail_blurred: Arc::new(OnceLock::new()),
        absorber,
    }
}

pub(super) type DecodedPhoto = (Arc<RenderImage>, Option<WallLayer>, Option<WallRecipe>);

/// Takes ownership of a still_core RGBA allocation without copying it.
///
/// still_core builds the raster with `Box::into_raw(Vec::into_boxed_slice())`,
/// so the pointer, length and capacity are identical and can become a Vec again.
/// The raster is cleared so a later `still_core_raster_free` is a harmless no-op.
pub(super) fn take_raster_pixels(raster: &mut StillCoreRaster) -> Vec<u8> {
    let pixels = unsafe { Vec::from_raw_parts(raster.data, raster.data_len, raster.data_len) };
    raster.data = null_mut();
    raster.data_len = 0;
    raster.width = 0;
    raster.height = 0;
    raster.stride = 0;
    pixels
}

/// Decodes a fitted frame. `wall_brightness = Some(brightness)` also derives
/// the photo palette and renders the wall environment once at that brightness
/// on the calling (background) thread. `None` skips palette and wall work.
pub(super) fn decode_photo(
    path: &Path,
    max_width: u32,
    max_height: u32,
    wall_brightness: Option<f32>,
) -> Result<DecodedPhoto, String> {
    let path_text = path
        .to_str()
        .ok_or_else(|| tr("路径包含无法编码为 UTF-8 的字符").to_owned())?;
    let bytes = CString::new(path_text.as_bytes()).map_err(|_| tr("路径包含 NUL").to_owned())?;
    let mut raster = StillCoreRaster {
        data: null_mut(),
        data_len: 0,
        width: 0,
        height: 0,
        stride: 0,
    };
    let trace_on = super::trace_enabled();
    let stage_started = Instant::now();
    let status =
        unsafe { still_core_render_fit_rgba(bytes.as_ptr(), max_width, max_height, &mut raster) };
    let ffi_ms = stage_started.elapsed().as_secs_f64() * 1000.0;
    if status != 0 || raster.data.is_null() || raster.data_len == 0 {
        return Err(tfmt(
            "still_core 解码失败：{status}",
            &[("status", &status)],
        ));
    }
    let (width, height) = (raster.width, raster.height);
    let take_started = Instant::now();
    let rgba = take_raster_pixels(&mut raster);
    unsafe { still_core_raster_free(&mut raster) };
    let take_ms = take_started.elapsed().as_secs_f64() * 1000.0;
    let (environment, recipe, recipe_ms, wall_ms) = if let Some(brightness) = wall_brightness {
        let recipe_started = Instant::now();
        let recipe = prepare_wall_recipe(&rgba, width as usize, height as usize);
        let recipe_ms = recipe_started.elapsed().as_secs_f64() * 1000.0;
        let wall_started = Instant::now();
        let layer = render_wall_environment(&recipe, brightness);
        let wall_ms = wall_started.elapsed().as_secs_f64() * 1000.0;
        (Some(layer), Some(recipe), recipe_ms, wall_ms)
    } else {
        (None, None, 0.0, 0.0)
    };
    let swap_started = Instant::now();
    let image = render_image_from_rgba(width as usize, height as usize, rgba);
    let swap_ms = swap_started.elapsed().as_secs_f64() * 1000.0;
    if trace_on {
        trace(&format!(
            "decode_photo_stage file={} out={}x{} ffi_ms={:.3} take_ms={:.3} recipe_ms={:.3} wall_ms={:.3} swap_ms={:.3} total_ms={:.3}",
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("?"),
            width,
            height,
            ffi_ms,
            take_ms,
            recipe_ms,
            wall_ms,
            swap_ms,
            stage_started.elapsed().as_secs_f64() * 1000.0
        ));
    }
    Ok((image, environment, recipe))
}

/// Derives the wall recipe and environment from an already decoded BGRA
/// display frame. Used after the photo itself has been handed to the UI, so
/// palette extraction and wall texture generation stay off the photo-ready
/// critical path. The temporary RGBA copy is freed before returning.
pub(super) fn derive_wall_from_image(
    image: &Arc<RenderImage>,
    brightness: f32,
) -> Option<(WallLayer, WallRecipe)> {
    let started = Instant::now();
    let size = image.size(0);
    let width = size.width.0 as usize;
    let height = size.height.0 as usize;
    if width == 0 || height == 0 {
        return None;
    }
    let bytes = image.as_bytes(0)?;
    if bytes.len() != width.checked_mul(height)?.checked_mul(4)? {
        return None;
    }
    let convert_started = Instant::now();
    let mut rgba = bytes.to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let convert_ms = convert_started.elapsed().as_secs_f64() * 1000.0;
    let recipe = prepare_wall_recipe(&rgba, width, height);
    let layer = render_wall_environment(&recipe, brightness);
    if super::trace_enabled() {
        trace(&format!(
            "wall_from_image_stage out={}x{} convert_ms={:.3} total_ms={:.3}",
            width,
            height,
            convert_ms,
            started.elapsed().as_secs_f64() * 1000.0
        ));
    }
    Some((layer, recipe))
}
