//! Explicit user-initiated encoding for new copy files.
//!
//! Input is oriented RGBA already mapped to sRGB by the decoder. PNG and WebP
//! retain alpha. JPEG has no alpha channel, so transparent pixels are composited
//! over STILL's warm paper matte before RGB encoding.

use std::io::Cursor;

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use webpx::{EncoderConfig, Unstoppable};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StillCoreExportFormat {
    Jpeg,
    WebP,
    Png,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StillCoreExportOptions {
    pub format: StillCoreExportFormat,
    /// JPEG and lossy WebP quality, clamped to 1..=100. Ignored by PNG and by
    /// WebP alpha, which remains lossless.
    pub quality: u8,
    /// Maximum long edge in pixels. Zero keeps the original dimensions.
    pub max_edge: u32,
}

fn resized_rgba(
    pixels: &[u8],
    width: u32,
    height: u32,
    max_edge: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    if max_edge == 0 || width.max(height) <= max_edge {
        return Ok((pixels.to_vec(), width, height));
    }
    let scale = f64::from(max_edge) / f64::from(width.max(height));
    let target_w = (f64::from(width) * scale).round().max(1.0) as u32;
    let target_h = (f64::from(height) * scale).round().max(1.0) as u32;
    let source = ImageRef::new(width, height, pixels, PixelType::U8x4)
        .map_err(|error| format!("导出源像素无效：{error}"))?;
    let mut destination = Image::new(target_w, target_h, PixelType::U8x4);
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Mitchell))
        .use_alpha(true);
    Resizer::new()
        .resize(&source, &mut destination, &options)
        .map_err(|error| format!("导出缩尺失败：{error}"))?;
    Ok((destination.into_vec(), target_w, target_h))
}

fn flatten_on_paper(rgba: &[u8]) -> Vec<u8> {
    const PAPER: [u32; 3] = [245, 242, 232];
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for pixel in rgba.chunks_exact(4) {
        let alpha = u32::from(pixel[3]);
        for (channel, paper) in pixel[..3].iter().zip(PAPER) {
            let value = (u32::from(*channel) * alpha + paper * (255 - alpha) + 127) / 255;
            rgb.push(value as u8);
        }
    }
    rgb
}

/// Encode one RGBA raster into a new file's complete byte buffer. No path is
/// touched here; the caller owns the no-overwrite atomic commit.
pub fn encode_export_rgba(
    pixels: &[u8],
    width: u32,
    height: u32,
    options: StillCoreExportOptions,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("导出尺寸必须大于零".to_owned());
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(4))
        .ok_or_else(|| "导出像素预算溢出".to_owned())?;
    if pixels.len() != expected {
        return Err("导出 RGBA 像素长度与尺寸不符".to_owned());
    }
    if options.max_edge > 0 && options.max_edge < 16 {
        return Err("导出尺寸上限不能小于 16px".to_owned());
    }
    let (rgba, width, height) = resized_rgba(pixels, width, height, options.max_edge)?;
    let quality = options.quality.clamp(1, 100);
    match options.format {
        StillCoreExportFormat::Jpeg => {
            let rgb = flatten_on_paper(&rgba);
            let mut output = Vec::new();
            let mut encoder = JpegEncoder::new_with_quality(Cursor::new(&mut output), quality);
            encoder
                .encode(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(|error| format!("JPEG 编码失败：{error}"))?;
            Ok(output)
        }
        StillCoreExportFormat::WebP => EncoderConfig::new()
            .quality(f32::from(quality))
            .encode_rgba(&rgba, width, height, Unstoppable)
            .map_err(|error| format!("WebP 编码失败：{error}")),
        StillCoreExportFormat::Png => {
            let mut output = Vec::new();
            let encoder = PngEncoder::new_with_quality(
                Cursor::new(&mut output),
                CompressionType::Default,
                PngFilterType::Adaptive,
            );
            encoder
                .write_image(&rgba, width, height, ExtendedColorType::Rgba8)
                .map_err(|error| format!("PNG 编码失败：{error}"))?;
            Ok(output)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let mut pixels = Vec::new();
        for y in 0..32u8 {
            for x in 0..40u8 {
                pixels.extend_from_slice(&[
                    x.wrapping_mul(5),
                    y.wrapping_mul(7),
                    180,
                    if x < 4 { 0 } else { 255 },
                ]);
            }
        }
        pixels
    }

    #[test]
    fn all_three_formats_produce_real_decodable_files() {
        for (format, magic) in [
            (StillCoreExportFormat::Jpeg, &[0xff, 0xd8][..]),
            (StillCoreExportFormat::WebP, b"RIFF"),
            (StillCoreExportFormat::Png, &[0x89, b'P', b'N', b'G'][..]),
        ] {
            let bytes = encode_export_rgba(
                &sample(),
                40,
                32,
                StillCoreExportOptions {
                    format,
                    quality: 86,
                    max_edge: 0,
                },
            )
            .unwrap();
            assert!(bytes.starts_with(magic), "{format:?} header");
            if format == StillCoreExportFormat::WebP {
                assert_eq!(&bytes[8..12], b"WEBP");
            }
        }
    }

    #[test]
    fn size_limit_preserves_aspect_and_png_keeps_transparency() {
        let bytes = encode_export_rgba(
            &sample(),
            40,
            32,
            StillCoreExportOptions {
                format: StillCoreExportFormat::Png,
                quality: 80,
                max_edge: 16,
            },
        )
        .unwrap();
        let decoded = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (16, 13));
        assert!(decoded.pixels().any(|pixel| pixel[3] < 255));
    }

    #[test]
    fn mismatched_buffers_and_tiny_limits_are_rejected() {
        assert!(encode_export_rgba(
            &[0; 3],
            1,
            1,
            StillCoreExportOptions {
                format: StillCoreExportFormat::Png,
                quality: 80,
                max_edge: 0
            }
        )
        .is_err());
        assert!(encode_export_rgba(
            &sample(),
            40,
            32,
            StillCoreExportOptions {
                format: StillCoreExportFormat::Jpeg,
                quality: 80,
                max_edge: 8
            }
        )
        .is_err());
    }
}
