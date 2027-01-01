//! 高动态范围图片的显示映射。
//!
//! HEIC／AVIF 由 heifer 解码为线性浮点 HDR；Radiance 与 OpenEXR 由 image／exr
//! 解码为 RGB(A)32F。当前 Windows 最终表面固定是 8 位 sRGB，因此这里只做
//! 显示前的 SDR 色调映射，不把“能看 HDR 文件”冒充成 HDR 显示器原生输出。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::raster::{STILL_CORE_ERROR_CANCELLED, STILL_CORE_ERROR_DECODE_FAILED};

/// 把线性浮点像素压到 SDR 白点并按 sRGB 编码为 RGBA8。
///
/// RGB 输入使用半通道白点以下保持线性的软肩曲线，亮度只按最大通道收缩，
/// 因而不改色相；这与 heifer `HdrImage::tone_map(1.0)` 的 SoftShoulder 策略一致。
/// 额外保留 RGBA32F 的 alpha，因为 heifer 的 HDR 结构只携带三通道。
///
/// Radiance／OpenEXR 的浮点值按其已经是线性 Rec.709／sRGB 原色解释；带任意
/// ACEScg 或其它相机工作空间色度的 EXR 仍需后续色彩空间适配。
pub(crate) fn tone_map_linear_to_rgba8(
    pixels: &[f32],
    width: u32,
    height: u32,
    channels: usize,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if width == 0
        || height == 0
        || !matches!(channels, 3 | 4)
        || pixels.len()
            != (width as usize)
                .checked_mul(height as usize)
                .and_then(|count| count.checked_mul(channels))
                .ok_or(STILL_CORE_ERROR_DECODE_FAILED)?
    {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let pixel_count = (width as usize) * (height as usize);
    let mut actual_max = 0.0f32;
    for pixel in pixels.chunks_exact(channels) {
        for &value in &pixel[..3] {
            actual_max = actual_max.max(sanitize_rgb(value));
        }
    }

    // 与原库相同的 hue-preserving soft shoulder。用 f64 计算斜率，避免
    // 合法但极大的 EXR 高光让 f32 的 (max - knee) / (1 - knee) 溢出。
    const KNEE: f64 = 0.5;
    let span = f64::from(actual_max) - KNEE;
    let slope = span / KNEE;
    let compress = actual_max > 1.0;

    let mut rgba = Vec::with_capacity(pixel_count * 4);
    for (index, pixel) in pixels.chunks_exact(channels).enumerate() {
        if index & 0x3fff == 0 && cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(STILL_CORE_ERROR_CANCELLED);
        }
        let rgb = [
            sanitize_rgb(pixel[0]),
            sanitize_rgb(pixel[1]),
            sanitize_rgb(pixel[2]),
        ];
        let largest = rgb[0].max(rgb[1]).max(rgb[2]);
        let scale = if compress && largest > KNEE as f32 {
            let x = f64::from(largest);
            let t = ((x - KNEE) / span).clamp(0.0, 1.0);
            let mapped = KNEE + KNEE * slope * t / (1.0 + (slope - 1.0) * t);
            (mapped / x) as f32
        } else {
            1.0
        };
        rgba.extend_from_slice(&[
            linear_to_srgb_u8(rgb[0] * scale),
            linear_to_srgb_u8(rgb[1] * scale),
            linear_to_srgb_u8(rgb[2] * scale),
            if channels == 4 {
                linear_alpha_u8(pixel[3])
            } else {
                255
            },
        ]);
    }
    Ok(rgba)
}

fn sanitize_rgb(value: f32) -> f32 {
    if value.is_nan() || value <= 0.0 {
        0.0
    } else if value.is_infinite() {
        // 正无穷只代表过曝裁剪；落成 SDR 白点，不能让它决定全图归一化。
        1.0
    } else {
        value
    }
}

fn linear_to_srgb_u8(linear: f32) -> u8 {
    let value = f64::from(linear.clamp(0.0, 1.0));
    let encoded = if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

fn linear_alpha_u8(alpha: f32) -> u8 {
    if alpha.is_nan() {
        0
    } else {
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_roll_off_while_diffuse_tones_stay_linear() {
        let pixels = [0.25, 0.1, 0.05, 4.0, 2.0, 1.0, 2.0, 1.5, 1.0];
        let rgba = tone_map_linear_to_rgba8(&pixels, 3, 1, 3, None).unwrap();
        // 0.25 线性光在 SDR 白点以下原样保留，再按 sRGB 编码。
        assert_eq!(&rgba[0..4], &[137, 89, 63, 255]);
        // 4.0 是图像最高光，映射到 SDR 白点；2.0 的次高光必须保留层次，
        // 不能像直接 clamp 那样和 4.0 一起变成三个 255。
        assert_eq!(&rgba[4..8], &[255, 188, 137, 255]);
        assert!(rgba[8] > 220 && rgba[8] < 250, "{}", rgba[8]);
        assert!(rgba[9] > rgba[10]);
        assert!(rgba[10] > 180);
    }

    #[test]
    fn soft_shoulder_tracks_heifer_and_rgba_keeps_alpha() {
        let rgb = [2.0, 1.5, 1.0, 0.25, 0.1, 0.05];
        let ours = tone_map_linear_to_rgba8(&rgb, 2, 1, 3, None).unwrap();
        let theirs = heifer::HdrImage::new(2, 1, 2.0, rgb.to_vec()).to_srgb_rgba8();
        for (index, (&a, &b)) in ours.iter().zip(&theirs.data).enumerate() {
            let delta = a.abs_diff(b);
            assert!(delta <= 1, "channel {index}: ours={a}, heifer={b}");
        }

        let rgba = tone_map_linear_to_rgba8(
            &[0.25, 0.1, 0.05, 0.25, f32::NAN, -1.0, f32::INFINITY, 0.5],
            2,
            1,
            4,
            None,
        )
        .unwrap();
        assert_eq!(&rgba[0..4], &[137, 89, 63, 64]);
        assert_eq!(&rgba[4..8], &[0, 0, 255, 128]);
    }

    #[test]
    fn tone_mapping_honors_cancellation_and_rejects_bad_layout() {
        let cancelled = Arc::new(AtomicBool::new(true));
        assert_eq!(
            tone_map_linear_to_rgba8(&[1.0; 3], 1, 1, 3, Some(&cancelled)),
            Err(STILL_CORE_ERROR_CANCELLED)
        );
        assert_eq!(
            tone_map_linear_to_rgba8(&[1.0; 12], 0, 0, 3, None),
            Err(STILL_CORE_ERROR_DECODE_FAILED)
        );
        assert_eq!(
            tone_map_linear_to_rgba8(&[1.0; 12], 2, 1, 3, None),
            Err(STILL_CORE_ERROR_DECODE_FAILED)
        );
    }
}
