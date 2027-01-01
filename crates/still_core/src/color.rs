//! 色彩管理唯一入口：把来源 ICC／CICP 的真实颜色映射到显示用 sRGB。
//!
//! 解码器仍负责产生原始 RGBA8。这里在缩放前完成颜色变换，像素解码、
//! 容器探测和 UI 不各自实现一套矩阵或 gamma。坏 profile、解码器不支持
//! 的色彩空间与资源不足均保守回退到原始像素；只有协作取消会中止渲染。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use moxcms::{
    CicpColorPrimaries, CicpProfile, ColorProfile, Layout, MatrixCoefficients, RenderingIntent,
    TransferCharacteristics, TransformOptions,
};

use crate::metadata::MAX_COLOR_PROFILE_BYTES;
use crate::raster::STILL_CORE_ERROR_CANCELLED;

const BLOCK_PIXELS: usize = 16_384;
/// 广色域 → sRGB 的越界颜色采用克制的感知收敛：相对色度先得到准确色相，
/// 只对已经撞到 8 位边界的通道收回 5% 色度，避免 Windows Photos 对比中
/// 观察到的 2%–3% 过艳。sRGB／线性 sRGB 照片完全不走这一步。
const WIDE_GAMUT_BOUNDARY_ROLLOFF: f32 = 0.05;
const IDENTITY_CACHE_ENTRIES: usize = 8;
const IDENTITY_CACHE_PROFILE_BYTES: usize = 64 * 1024;

/// 已通过完整数学校验的 sRGB profile 原字节缓存。只存很小的标准配置，
/// 最多八份；命中要求逐字节相等，不能仅凭名称、长度或哈希猜测。
static IDENTITY_SRGB_PROFILES: OnceLock<Mutex<Vec<Vec<u8>>>> = OnceLock::new();

/// PNG cICP 的四个原始码点。转换只接受 RGB 像素（单位矩阵）；YCbCr
/// 码流尚未在 STILL 的像素入口出现，不能把矩阵系数静默忽略。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cicp {
    pub(crate) primaries: u8,
    pub(crate) transfer: u8,
    pub(crate) matrix: u8,
    pub(crate) full_range: bool,
}

#[derive(Clone, Copy)]
enum IccPixelLayout {
    Rgba,
    GrayAlpha,
}

/// 把一个已展开为 RGBA8 的帧按嵌入 ICC 转到 sRGB，直接原地更新 RGB，
/// alpha 逐字节保持原值。返回 `true` 表示实际执行了颜色变换。
///
/// 输入像素必须来自与其 ICC 设备空间一致的分量；RGB profile 对应 RGBA，
/// Gray profile 对应规范化后的灰度＋alpha。CMYK／Lab 等 STILL 解码入口
/// 尚未保留相应原始通道的 profile 会安全跳过，不会先误当成 RGB。
pub(crate) fn apply_icc_rgba(
    rgba: &mut [u8],
    profile: Option<&[u8]>,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<bool, i32> {
    let Some(profile) = profile else {
        return Ok(false);
    };
    if !rgba.len().is_multiple_of(4)
        || !(132..=MAX_COLOR_PROFILE_BYTES).contains(&profile.len())
        || profile.get(36..40) != Some(b"acsp")
    {
        return Ok(false);
    }
    let layout = match profile.get(16..20) {
        Some(b"RGB ") => IccPixelLayout::Rgba,
        Some(b"GRAY") => IccPixelLayout::GrayAlpha,
        _ => return Ok(false),
    };
    if matches!(layout, IccPixelLayout::Rgba) && cached_identity_srgb(profile) {
        return Ok(false);
    }
    let Ok(source) = ColorProfile::new_from_slice(profile) else {
        return Ok(false);
    };
    if matches!(layout, IccPixelLayout::Rgba) && is_matrix_srgb_identity(&source) {
        remember_identity_srgb(profile);
        return Ok(false);
    }
    transform_rgba8(rgba, &source, layout, cancel)
}

fn identity_srgb_cache() -> &'static Mutex<Vec<Vec<u8>>> {
    IDENTITY_SRGB_PROFILES.get_or_init(|| Mutex::new(Vec::new()))
}

fn cached_identity_srgb(profile: &[u8]) -> bool {
    identity_srgb_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|known| known.as_slice() == profile)
}

fn remember_identity_srgb(profile: &[u8]) {
    if profile.len() > IDENTITY_CACHE_PROFILE_BYTES {
        return;
    }
    let mut cache = identity_srgb_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.iter().any(|known| known.as_slice() == profile) {
        return;
    }
    if cache.len() == IDENTITY_CACHE_ENTRIES {
        cache.remove(0);
    }
    cache.push(profile.to_vec());
}

/// 识别数学上已经是显示 sRGB 的矩阵／TRC profile，避免启动照片对每个像素
/// 做一次恒等变换。只接受没有 LUT、D50 PCS、三原色与标准 sRGB 相容且三条
/// 传递曲线在完整 8 位取样域都吻合的 RGB profile；任何额外 LUT、非标准
/// 原色或不同的曲线都会继续走完整 moxcms 转换，不依据描述字符串猜测。
fn is_matrix_srgb_identity(profile: &ColorProfile) -> bool {
    use moxcms::DataColorSpace;

    if profile.color_space != DataColorSpace::Rgb
        || profile.pcs != DataColorSpace::Xyz
        || profile.lut_a_to_b_perceptual.is_some()
        || profile.lut_a_to_b_colorimetric.is_some()
        || profile.lut_a_to_b_saturation.is_some()
        || profile.lut_b_to_a_perceptual.is_some()
        || profile.lut_b_to_a_colorimetric.is_some()
        || profile.lut_b_to_a_saturation.is_some()
        || profile.gamut.is_some()
    {
        return false;
    }
    let reference = ColorProfile::new_srgb();
    fn xyz_close(left: moxcms::Xyzd, right: moxcms::Xyzd) -> bool {
        // Profile 的 s15Fixed16 色度与 moxcms 内存中的 D50 适应常数
        // 量化方式不同；0.001 远小于一个 8 位显示码值的色差，同时仍会
        // 拒绝 Adobe RGB、Display P3、ProPhoto 等不同原色。
        (left.x - right.x).abs() < 0.001
            && (left.y - right.y).abs() < 0.001
            && (left.z - right.z).abs() < 0.001
    }
    if !xyz_close(profile.red_colorant, reference.red_colorant)
        || !xyz_close(profile.green_colorant, reference.green_colorant)
        || !xyz_close(profile.blue_colorant, reference.blue_colorant)
        || !xyz_close(profile.white_point, reference.white_point)
    {
        return false;
    }
    let Ok(reference_curve) = reference
        .red_trc
        .as_ref()
        .expect("built-in sRGB has a red curve")
        .make_linear_evaluator()
    else {
        return false;
    };
    [
        profile.red_trc.as_ref(),
        profile.green_trc.as_ref(),
        profile.blue_trc.as_ref(),
    ]
    .into_iter()
    .all(|curve| {
        curve.is_some_and(|curve| tone_curve_matches_srgb(curve, reference_curve.as_ref()))
    })
}

fn tone_curve_matches_srgb(
    curve: &moxcms::ToneReprCurve,
    reference: &dyn moxcms::ToneCurveEvaluator,
) -> bool {
    let Ok(candidate) = curve.make_linear_evaluator() else {
        return false;
    };
    // 8 位输出只有 256 个码值。参数曲线均匀取 257 点，LUT 则检查每个
    // 16 位节点；允许的最大偏差小于四分之一个 8 位量化步长。
    let samples = match curve {
        moxcms::ToneReprCurve::Lut(lut) => lut.len().saturating_sub(1),
        moxcms::ToneReprCurve::Parametric(_) => 256,
    };
    if samples == 0 {
        return false;
    }
    (0..=samples).all(|index| {
        let value = index as f32 / samples as f32;
        (candidate.evaluate_value(value) - reference.evaluate_value(value)).abs() < 0.000_25
    })
}

/// 应用 PNG cICP。规范规定 cICP 存在时优先于 iCCP；无法解释的码点
/// 只跳过 cICP，由调用方决定是否保留原始像素，不拿另一个 profile 猜色。
pub(crate) fn apply_cicp_rgba(
    rgba: &mut [u8],
    cicp: Cicp,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<bool, i32> {
    if !rgba.len().is_multiple_of(4) || cicp.matrix != 0 {
        return Ok(false);
    }
    // sRGB／BT.709 primaries + sRGB transfer 已是本软件显示空间。
    if cicp.primaries == 1 && cicp.transfer == 13 {
        return Ok(false);
    }
    let Ok(color_primaries) = CicpColorPrimaries::try_from(cicp.primaries) else {
        return Ok(false);
    };
    let Ok(transfer) = TransferCharacteristics::try_from(cicp.transfer) else {
        return Ok(false);
    };
    let Ok(matrix) = MatrixCoefficients::try_from(cicp.matrix) else {
        return Ok(false);
    };
    let cicp_profile = CicpProfile {
        color_primaries,
        transfer_characteristics: transfer,
        matrix_coefficients: matrix,
        full_range: cicp.full_range,
    };
    let mut source = ColorProfile::new_srgb();
    // moxcms 0.8.2 的该函数在校验成功、更新色彩后返回 false；结果以
    // 创建的源 profile 是否真的获得了 primaries 与 transfer 为准。
    let _ = source.update_rgb_colorimetry_from_cicp(cicp_profile);
    if !cicp_has_rgb_gamut(color_primaries) {
        return Ok(false);
    }
    transform_rgba8(rgba, &source, IccPixelLayout::Rgba, cancel)
}

/// JPEG 2000 的 image 集成只对 RGB／Gray ICC 返回原始分量；调用方须先
/// 确认通道数与 profile 设备空间一致，再交给本模块转换。
pub(crate) fn icc_passthrough_channels(profile: &[u8]) -> Option<usize> {
    match profile.get(16..20) {
        Some(b"RGB ") => Some(3),
        Some(b"GRAY") => Some(1),
        _ => None,
    }
}

fn cicp_has_rgb_gamut(primaries: CicpColorPrimaries) -> bool {
    !matches!(
        primaries,
        CicpColorPrimaries::Reserved | CicpColorPrimaries::Unspecified | CicpColorPrimaries::Xyz
    )
}

fn transform_rgba8(
    rgba: &mut [u8],
    source: &ColorProfile,
    layout: IccPixelLayout,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<bool, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    // 对屏幕目标是保留可表示颜色关系的相对色度；矩阵／TRC profile
    // 的意图不会替换原色域矩阵，LUT profile 则由 moxcms 选对应表。
    let options = TransformOptions {
        rendering_intent: RenderingIntent::RelativeColorimetric,
        ..TransformOptions::default()
    };
    let target = ColorProfile::new_srgb();
    let transform = match layout {
        IccPixelLayout::Rgba => {
            source.create_transform_8bit(Layout::Rgba, &target, Layout::Rgba, options)
        }
        IccPixelLayout::GrayAlpha => {
            source.create_transform_8bit(Layout::GrayAlpha, &target, Layout::Rgba, options)
        }
    };
    let Ok(transform) = transform else {
        return Ok(false);
    };
    let soften_boundary =
        matches!(layout, IccPixelLayout::Rgba) && is_wide_gamut_rgb(source, &target);

    let mut output = vec![0u8; BLOCK_PIXELS * 4];
    let mut gray_input = Vec::new();
    for block in rgba.chunks_mut(BLOCK_PIXELS * 4) {
        if is_cancelled(cancel) {
            return Err(STILL_CORE_ERROR_CANCELLED);
        }
        let bytes = block.len();
        let source_bytes: &[u8] = match layout {
            IccPixelLayout::Rgba => &*block,
            IccPixelLayout::GrayAlpha => {
                gray_input.clear();
                gray_input.reserve(bytes / 2);
                for pixel in block.as_chunks::<4>().0 {
                    gray_input.extend_from_slice(&[pixel[0], pixel[3]]);
                }
                &gray_input
            }
        };
        if transform
            .transform(source_bytes, &mut output[..bytes])
            .is_err()
        {
            // 构造成功后执行器只会在长度／格式错误时失败。此时不能留下
            // 已改色的前半帧，也不能把坏结果当正常图像继续缩放。
            return Err(crate::raster::STILL_CORE_ERROR_DECODE_FAILED);
        }
        for (pixel, converted) in block
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(output[..bytes].as_chunks::<4>().0)
        {
            pixel[0] = converted[0];
            pixel[1] = converted[1];
            pixel[2] = converted[2];
            if soften_boundary {
                soften_clipped_wide_gamut_rgb(pixel);
            }
            // alpha 是覆盖信息，不属于 ICC 设备颜色空间。逐像素保留
            // 原值也避免透明区域在多轮格式转换中产生漂移。
        }
    }
    Ok(true)
}

fn is_wide_gamut_rgb(source: &ColorProfile, srgb: &ColorProfile) -> bool {
    use moxcms::{DataColorSpace, Xyzd};

    if source.color_space != DataColorSpace::Rgb || source.pcs != DataColorSpace::Xyz {
        return false;
    }
    fn differs(left: Xyzd, right: Xyzd) -> bool {
        (left.x - right.x).abs() > 0.012
            || (left.y - right.y).abs() > 0.012
            || (left.z - right.z).abs() > 0.012
    }
    differs(source.red_colorant, srgb.red_colorant)
        || differs(source.green_colorant, srgb.green_colorant)
        || differs(source.blue_colorant, srgb.blue_colorant)
}

fn soften_clipped_wide_gamut_rgb(pixel: &mut [u8]) {
    let clipped = pixel[..3].iter().any(|&value| value <= 2 || value >= 253);
    if !clipped {
        return;
    }
    let red = f32::from(pixel[0]);
    let green = f32::from(pixel[1]);
    let blue = f32::from(pixel[2]);
    let luma = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    let keep = 1.0 - WIDE_GAMUT_BOUNDARY_ROLLOFF;
    pixel[0] = (luma + (red - luma) * keep).round().clamp(0.0, 255.0) as u8;
    pixel[1] = (luma + (green - luma) * keep).round().clamp(0.0, 255.0) as u8;
    pixel[2] = (luma + (blue - luma) * keep).round().clamp(0.0, 255.0) as u8;
    // 明度权重和保持 1，只收色度，不整体压暗照片；alpha 完全不动。
}

fn is_cancelled(cancel: Option<&Arc<AtomicBool>>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

/// WebP 顶层 `ICCP` 块的有界只读提取。容器长度、偶数字节填充与上限都按
/// RIFF 校验；损坏长度不会触发额外分配或切片越界。
pub(crate) fn webp_icc_profile(encoded: &[u8]) -> Option<&[u8]> {
    if encoded.len() < 12 || &encoded[..4] != b"RIFF" || &encoded[8..12] != b"WEBP" {
        return None;
    }
    let riff_size = usize::try_from(u32::from_le_bytes(encoded[4..8].try_into().ok()?)).ok()?;
    let declared_end = 8usize.checked_add(riff_size)?;
    if declared_end != encoded.len() {
        return None;
    }
    let mut position = 12usize;
    while position < declared_end {
        let header = encoded.get(position..position.checked_add(8)?)?;
        let id = &header[..4];
        let size = usize::try_from(u32::from_le_bytes(header[4..8].try_into().ok()?)).ok()?;
        let data_start = position.checked_add(8)?;
        let data_end = data_start.checked_add(size)?;
        if data_end > declared_end {
            return None;
        }
        if id == b"ICCP" {
            return encoded
                .get(data_start..data_end)
                .filter(|profile| profile.len() <= MAX_COLOR_PROFILE_BYTES);
        }
        position = data_end.checked_add(size & 1)?;
        if position > declared_end {
            return None;
        }
    }
    None
}

/// BMP V5 的嵌入 profile。`MBED` 是当前 Windows SDK 的嵌入标记，
/// 同时接受历史 `PROF`；`LINK` 指向机器外部文件，不越权读取也不猜测。
/// bV5ProfileData 相对 DIB header 起点，所有长度都须落在输入内。
pub(crate) fn bmp_icc_profile(encoded: &[u8]) -> Option<&[u8]> {
    if encoded.len() < 18 || &encoded[..2] != b"BM" {
        return None;
    }
    let dib = le_u32(encoded, 10)? as usize;
    let header_size = le_u32(encoded, dib)? as usize;
    if header_size < 124 || dib.checked_add(header_size)? > encoded.len() {
        return None;
    }
    let color_space = le_u32(encoded, dib.checked_add(56)?)?;
    let embedded = [*b"MBED", *b"PROF"]
        .map(u32::from_be_bytes)
        .contains(&color_space);
    if !embedded {
        return None;
    }
    let offset = le_u32(encoded, dib.checked_add(112)?)? as usize;
    let size = le_u32(encoded, dib.checked_add(116)?)? as usize;
    if size > MAX_COLOR_PROFILE_BYTES {
        return None;
    }
    let start = dib.checked_add(offset)?;
    let end = start.checked_add(size)?;
    encoded.get(start..end)
}

fn le_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// PSD Image Resources 中 resource ID 1039 的 ICC profile。只扫描 8BIM
/// 资源目录，不解析图层／蒙版，也不恢复旧 psd crate 的重路径；Pascal
/// 名称与资源数据都按偶数边界前进，所有偏移均 checked。
pub(crate) fn psd_icc_profile(encoded: &[u8]) -> Option<&[u8]> {
    if encoded.len() < 30 || &encoded[..4] != b"8BPS" {
        return None;
    }
    let color_mode_len = be_u32(encoded, 26)? as usize;
    let resources_len_pos = 30usize.checked_add(color_mode_len)?;
    let resources_len = be_u32(encoded, resources_len_pos)? as usize;
    let resources_start = resources_len_pos.checked_add(4)?;
    let resources_end = resources_start.checked_add(resources_len)?;
    if resources_end > encoded.len() {
        return None;
    }
    let mut position = resources_start;
    while position < resources_end {
        let signature = encoded.get(position..position.checked_add(4)?)?;
        if signature != b"8BIM" {
            return None;
        }
        let id = u16::from_be_bytes(
            encoded
                .get(position.checked_add(4)?..position.checked_add(6)?)?
                .try_into()
                .ok()?,
        );
        let name_len = usize::from(*encoded.get(position.checked_add(6)?)?);
        let name_total = name_len.checked_add(1)?;
        let name_padded = name_total.checked_add(name_total & 1)?;
        let size_pos = position.checked_add(6)?.checked_add(name_padded)?;
        let size = be_u32(encoded, size_pos)? as usize;
        let data_start = size_pos.checked_add(4)?;
        let data_end = data_start.checked_add(size)?;
        if data_end > resources_end {
            return None;
        }
        if id == 1039 {
            return (size <= MAX_COLOR_PROFILE_BYTES)
                .then(|| encoded.get(data_start..data_end))
                .flatten();
        }
        position = data_end.checked_add(size & 1)?;
    }
    None
}

fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRGB: &[u8] = include_bytes!("../testdata/color/srgb-rel.icc");
    const PROPHOTO: &[u8] = include_bytes!("../testdata/color/prophoto-gamma18-rel.icc");
    const GRAY: &[u8] = include_bytes!("../testdata/color/gray-d65-srgb-rel.icc");

    fn fixture_rgba() -> Vec<u8> {
        [
            [24u8, 156, 219, 255],
            [213, 44, 37, 128],
            [72, 81, 69, 0],
            [249, 235, 211, 37],
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn max_rgb_difference(before: &[u8], after: &[u8]) -> u8 {
        before
            .chunks_exact(4)
            .zip(after.chunks_exact(4))
            .flat_map(|(a, b)| (0..3).map(move |channel| a[channel].abs_diff(b[channel])))
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn real_prophoto_profile_changes_color_but_never_alpha() {
        let original = fixture_rgba();
        let mut managed = original.clone();
        assert_eq!(apply_icc_rgba(&mut managed, Some(PROPHOTO), None), Ok(true));
        assert!(max_rgb_difference(&original, &managed) >= 3);
        let original_alpha: Vec<_> = original.chunks_exact(4).map(|p| p[3]).collect();
        let managed_alpha: Vec<_> = managed.chunks_exact(4).map(|p| p[3]).collect();
        assert_eq!(original_alpha, managed_alpha);
        // 透明像素的 RGB 也必须完成同一颜色变换，不能因 alpha=0 跳过。
        assert_ne!(&original[8..11], &managed[8..11]);
    }

    #[test]
    fn real_srgb_profile_takes_verified_identity_fast_path() {
        let original = fixture_rgba();
        let mut managed = original.clone();
        let source = ColorProfile::new_from_slice(SRGB).unwrap();
        assert_eq!(apply_icc_rgba(&mut managed, Some(SRGB), None), Ok(false));
        assert_eq!(managed, original);

        // 快路径的旁证：绕过它直接执行同一个 profile，最大通道差不超过
        // 两个码值，alpha 仍严格不变。
        let mut transformed = original.clone();
        assert_eq!(
            transform_rgba8(&mut transformed, &source, IccPixelLayout::Rgba, None),
            Ok(true)
        );
        assert!(max_rgb_difference(&original, &transformed) <= 2);
        assert_eq!(
            original.iter().skip(3).step_by(4).collect::<Vec<_>>(),
            transformed.iter().skip(3).step_by(4).collect::<Vec<_>>()
        );
    }

    #[test]
    fn wide_gamut_boundary_rolloff_keeps_luma_and_in_gamut_pixels() {
        let source = ColorProfile::new_from_slice(PROPHOTO).unwrap();
        let srgb = ColorProfile::new_srgb();
        assert!(is_wide_gamut_rgb(&source, &srgb));

        let mut clipped = [0u8, 180, 240, 37];
        let before_luma = 0.2126 * f32::from(clipped[0])
            + 0.7152 * f32::from(clipped[1])
            + 0.0722 * f32::from(clipped[2]);
        let before_chroma = 240i32 - 0i32;
        soften_clipped_wide_gamut_rgb(&mut clipped);
        let after_luma = 0.2126 * f32::from(clipped[0])
            + 0.7152 * f32::from(clipped[1])
            + 0.0722 * f32::from(clipped[2]);
        assert!((before_luma - after_luma).abs() < 1.0);
        assert!(i32::from(clipped[2]) - i32::from(clipped[0]) < before_chroma);
        assert_eq!(clipped[3], 37);

        let mut interior = [96, 118, 137, 221];
        let unchanged = interior;
        soften_clipped_wide_gamut_rgb(&mut interior);
        assert_eq!(interior, unchanged);
    }

    #[test]
    fn shipped_ocean_srgb_profile_qualifies_for_identity_fast_path() {
        use zune_jpeg::zune_core::bytestream::ZCursor;
        use zune_jpeg::JpegDecoder;

        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/photos/ocean.jpg");
        let encoded = std::fs::read(path).unwrap();
        let mut decoder = JpegDecoder::new(ZCursor::new(&encoded));
        decoder.decode_headers().unwrap();
        let bytes = decoder.icc_profile().unwrap();
        let profile = ColorProfile::new_from_slice(&bytes).unwrap();
        assert!(is_matrix_srgb_identity(&profile));
    }

    #[test]
    fn embedded_gray_profile_uses_gray_alpha_layout() {
        let original = vec![128, 128, 128, 17, 190, 190, 190, 233];
        let mut managed = original.clone();
        assert_eq!(apply_icc_rgba(&mut managed, Some(GRAY), None), Ok(true));
        for (before, after) in original.chunks_exact(4).zip(managed.chunks_exact(4)) {
            assert_eq!(after[0], after[1]);
            assert_eq!(after[1], after[2]);
            assert_eq!(before[3], after[3]);
        }
    }

    #[test]
    fn malformed_profile_falls_back_and_cancelled_transform_is_observable() {
        let original = fixture_rgba();
        let mut malformed = original.clone();
        assert_eq!(
            apply_icc_rgba(&mut malformed, Some(b"not an icc"), None),
            Ok(false)
        );
        assert_eq!(malformed, original);

        let cancelled = Arc::new(AtomicBool::new(true));
        let mut untouched = original.clone();
        assert_eq!(
            apply_icc_rgba(&mut untouched, Some(PROPHOTO), Some(&cancelled)),
            Err(STILL_CORE_ERROR_CANCELLED)
        );
        assert_eq!(untouched, original);
    }

    #[test]
    fn p3_cicp_converts_and_srgb_cicp_is_identity() {
        let original = fixture_rgba();
        let mut p3 = original.clone();
        assert_eq!(
            apply_cicp_rgba(
                &mut p3,
                Cicp {
                    primaries: 12,
                    transfer: 13,
                    matrix: 0,
                    full_range: true,
                },
                None,
            ),
            Ok(true)
        );
        assert!(max_rgb_difference(&original, &p3) >= 3);
        assert_eq!(
            original.iter().skip(3).step_by(4).collect::<Vec<_>>(),
            p3.iter().skip(3).step_by(4).collect::<Vec<_>>()
        );

        let mut srgb = original.clone();
        assert_eq!(
            apply_cicp_rgba(
                &mut srgb,
                Cicp {
                    primaries: 1,
                    transfer: 13,
                    matrix: 0,
                    full_range: true,
                },
                None,
            ),
            Ok(false)
        );
        assert_eq!(srgb, original);
    }

    fn push_riff_chunk(output: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
        output.extend_from_slice(id);
        output.extend_from_slice(&(data.len() as u32).to_le_bytes());
        output.extend_from_slice(data);
        if data.len() & 1 != 0 {
            output.push(0);
        }
    }

    #[test]
    fn webp_iccp_reader_honours_padding_bounds_and_profile_limit() {
        let profile = b"one-odd-profile";
        let mut webp = Vec::from(*b"RIFF\0\0\0\0WEBP");
        push_riff_chunk(&mut webp, b"VP8X", &[0; 10]);
        push_riff_chunk(&mut webp, b"ICCP", profile);
        let riff_size = (webp.len() - 8) as u32;
        webp[4..8].copy_from_slice(&riff_size.to_le_bytes());
        assert_eq!(webp_icc_profile(&webp), Some(profile.as_slice()));

        let mut truncated = webp.clone();
        truncated.pop();
        assert_eq!(webp_icc_profile(&truncated), None);
        let mut wrong_size = webp.clone();
        wrong_size[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(webp_icc_profile(&wrong_size), None);

        let huge = vec![0u8; MAX_COLOR_PROFILE_BYTES + 1];
        let mut oversized = Vec::from(*b"RIFF\0\0\0\0WEBP");
        push_riff_chunk(&mut oversized, b"ICCP", &huge);
        let riff_size = (oversized.len() - 8) as u32;
        oversized[4..8].copy_from_slice(&riff_size.to_le_bytes());
        assert_eq!(webp_icc_profile(&oversized), None);
    }

    fn psd_with_icc(name: &[u8], profile: &[u8], declared_size: u32) -> Vec<u8> {
        let mut resource = Vec::new();
        resource.extend_from_slice(b"8BIM");
        resource.extend_from_slice(&1039u16.to_be_bytes());
        resource.push(name.len() as u8);
        resource.extend_from_slice(name);
        if (name.len() + 1) & 1 != 0 {
            resource.push(0);
        }
        resource.extend_from_slice(&declared_size.to_be_bytes());
        resource.extend_from_slice(profile);
        if profile.len() & 1 != 0 {
            resource.push(0);
        }

        let mut psd = vec![0u8; 26];
        psd[..4].copy_from_slice(b"8BPS");
        psd.extend_from_slice(&0u32.to_be_bytes());
        psd.extend_from_slice(&(resource.len() as u32).to_be_bytes());
        psd.extend_from_slice(&resource);
        psd
    }

    #[test]
    fn psd_reader_finds_aligned_resource_1039_and_rejects_truncation() {
        let profile = b"psd ICC profile payload";
        for name in [b"icc".as_slice(), b"icc-name".as_slice()] {
            let psd = psd_with_icc(name, profile, profile.len() as u32);
            assert_eq!(psd_icc_profile(&psd), Some(profile.as_slice()));
            assert_eq!(psd_icc_profile(&psd[..psd.len() - 1]), None);
        }
        let lying = psd_with_icc(b"icc", profile, u32::MAX);
        assert_eq!(psd_icc_profile(&lying), None);
    }

    #[test]
    fn bmp_v5_embedded_profile_is_bounded_and_linked_profile_is_ignored() {
        let profile = b"bmp v5 embedded ICC payload";
        let mut bmp = vec![0u8; 14 + 124];
        bmp[..2].copy_from_slice(b"BM");
        bmp[10..14].copy_from_slice(&14u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&124u32.to_le_bytes());
        bmp[14 + 56..14 + 60].copy_from_slice(&u32::from_be_bytes(*b"MBED").to_le_bytes());
        let offset = bmp.len() - 14;
        bmp[14 + 112..14 + 116].copy_from_slice(&(offset as u32).to_le_bytes());
        bmp[14 + 116..14 + 120].copy_from_slice(&(profile.len() as u32).to_le_bytes());
        bmp.extend_from_slice(profile);
        assert_eq!(bmp_icc_profile(&bmp), Some(profile.as_slice()));
        assert_eq!(bmp_icc_profile(&bmp[..bmp.len() - 1]), None);
        bmp[14 + 56..14 + 60].copy_from_slice(&u32::from_be_bytes(*b"LINK").to_le_bytes());
        assert_eq!(bmp_icc_profile(&bmp), None);
    }
}
