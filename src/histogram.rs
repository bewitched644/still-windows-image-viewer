//! Per-image RGB histogram, following Oculante's reference approach: count
//! every decoded pixel into 256 levels per channel, then draw RGB distributions
//! without axes or grid. STILL renders them into one tiny RGBA skin using a
//! quieter warm/cool palette so the card stays secondary to the photograph.

use std::sync::Arc;

use gpui::RenderImage;

use super::render_image_from_rgba;

const TEXTURE_W: usize = 560;
const TEXTURE_H: usize = 136;
const PLOT_TOP: f32 = 5.0;
const PLOT_BOTTOM: f32 = 4.0;

pub(super) struct HistogramData {
    pub(super) texture: Arc<RenderImage>,
    pub(super) mean_brightness: u8,
    pub(super) median_brightness: u8,
    pub(super) shadow_ratio: u8,
    pub(super) highlight_ratio: u8,
}

impl HistogramData {
    pub(super) fn analyze(image: &Arc<RenderImage>) -> Self {
        let mut red = [0u32; 256];
        let mut green = [0u32; 256];
        let mut blue = [0u32; 256];
        let mut luma = [0u32; 256];
        let mut pixels = 0u32;
        if let Some(bytes) = image.as_bytes(0) {
            for pixel in bytes.as_chunks::<4>().0 {
                // GPUI RenderImage is BGRA.
                blue[pixel[0] as usize] += 1;
                green[pixel[1] as usize] += 1;
                red[pixel[2] as usize] += 1;
                let y = ((54u32 * pixel[2] as u32
                    + 183u32 * pixel[1] as u32
                    + 19u32 * pixel[0] as u32
                    + 128)
                    >> 8)
                    .min(255) as usize;
                luma[y] += 1;
                pixels += 1;
            }
        }
        let count = pixels.max(1) as f64;
        let mean = luma
            .iter()
            .enumerate()
            .map(|(level, &n)| level as f64 * n as f64)
            .sum::<f64>()
            / count;
        let mut cumulative = 0u32;
        let median = luma
            .iter()
            .position(|&n| {
                cumulative += n;
                cumulative as f64 >= count * 0.5
            })
            .unwrap_or(0);
        let shadows: u32 = luma[..64].iter().sum();
        let highlights: u32 = luma[192..].iter().sum();
        Self {
            texture: raster(red, green, blue),
            mean_brightness: (mean * 100.0 / 255.0).round().clamp(0.0, 100.0) as u8,
            median_brightness: ((median as f64 * 100.0 / 255.0).round().clamp(0.0, 100.0)) as u8,
            shadow_ratio: (shadows as f64 * 100.0 / count).round().clamp(0.0, 100.0) as u8,
            highlight_ratio: (highlights as f64 * 100.0 / count)
                .round()
                .clamp(0.0, 100.0) as u8,
        }
    }
}

fn smooth(counts: &[u32; 256]) -> [f32; 256] {
    let mut out = [0.0f32; 256];
    for index in 0usize..256 {
        let left = counts[index.saturating_sub(1)] as f32;
        let middle = counts[index] as f32;
        let right = counts[(index + 1).min(255)] as f32;
        out[index] = (left + 2.0 * middle + right) * 0.25;
    }
    out
}

fn raster(red: [u32; 256], green: [u32; 256], blue: [u32; 256]) -> Arc<RenderImage> {
    let red = smooth(&red);
    let green = smooth(&green);
    let blue = smooth(&blue);
    let peak = red
        .iter()
        .chain(green.iter())
        .chain(blue.iter())
        .copied()
        .fold(1.0f32, f32::max);
    // sqrt compresses tall clipped-black/white spikes so midtone structure
    // remains readable, without changing the measured channel counts.
    let normalize = |values: &[f32; 256]| -> [f32; 256] {
        std::array::from_fn(|index| (values[index] / peak).max(0.0).sqrt())
    };
    let red = normalize(&red);
    let green = normalize(&green);
    let blue = normalize(&blue);
    let colour = [
        [0.84f32, 0.48, 0.43],
        [0.48, 0.69, 0.57],
        [0.49, 0.64, 0.78],
    ];
    let mut rgba = Vec::with_capacity(TEXTURE_W * TEXTURE_H * 4);
    let sample = |values: &[f32; 256], x: usize| -> f32 {
        let position = x as f32 * 255.0 / (TEXTURE_W - 1) as f32;
        let low = position.floor() as usize;
        let high = (low + 1).min(255);
        let fraction = position - low as f32;
        values[low] * (1.0 - fraction) + values[high] * fraction
    };
    for y in 0..TEXTURE_H {
        let from_bottom = (TEXTURE_H - 1 - y) as f32;
        for x in 0..TEXTURE_W {
            let mut premultiplied = [0.0f32; 3];
            let mut inverse_transmission = 1.0f32;
            for (channel, values) in [&red, &green, &blue].into_iter().enumerate() {
                let height = sample(values, x) * (TEXTURE_H as f32 - PLOT_TOP - PLOT_BOTTOM);
                let distance = (from_bottom - height).abs();
                let stroke = ((1.65 - distance) / 1.65).clamp(0.0, 1.0);
                let fill = if from_bottom <= height {
                    0.095 + 0.10 * (from_bottom / height.max(1.0))
                } else {
                    0.0
                };
                let contribution = (stroke * 0.72 + fill * (1.0 - stroke)).clamp(0.0, 0.84);
                if contribution > 0.0 {
                    for component in 0..3 {
                        premultiplied[component] +=
                            colour[channel][component] * contribution * (1.0 - contribution * 0.38);
                    }
                    inverse_transmission *= 1.0 - contribution;
                }
            }
            let alpha = 1.0 - inverse_transmission;
            let straight = premultiplied.map(|value| {
                if alpha > 0.0001 {
                    (value / alpha).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            });
            rgba.extend_from_slice(&[
                (straight[0] * 255.0).round() as u8,
                (straight[1] * 255.0).round() as u8,
                (straight[2] * 255.0).round() as u8,
                (alpha * 255.0).round() as u8,
            ]);
        }
    }
    render_image_from_rgba(TEXTURE_W, TEXTURE_H, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histogram_counts_real_bgra_channels_and_emits_translucent_skin() {
        let mut rgba = vec![40, 50, 60, 255].repeat(16);
        rgba[..4].copy_from_slice(&[200, 100, 20, 255]);
        let source = render_image_from_rgba(4, 4, rgba);
        let data = HistogramData::analyze(&source);
        assert_eq!(data.texture.size(0).width.0, 560);
        assert_eq!(data.texture.size(0).height.0, 136);
        assert!((20..=23).contains(&data.mean_brightness));
        assert!((19..=21).contains(&data.median_brightness));
        assert!(data.shadow_ratio > 90);
        assert_eq!(data.highlight_ratio, 0);
        let pixels = data.texture.as_bytes(0).unwrap();
        assert!(pixels.chunks_exact(4).any(|pixel| pixel[3] == 0));
        assert!(pixels.chunks_exact(4).any(|pixel| pixel[3] > 100));
    }
}
