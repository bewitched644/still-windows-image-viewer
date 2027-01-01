use std::ffi::c_char;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use zune_jpeg::zune_core::bytestream::{ZByteReaderTrait, ZCursor};
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::{JpegDecoder, JpegScale};

use crate::STILL_CORE_OK;
use crate::color;
use crate::hdr::tone_map_linear_to_rgba8;
use crate::image_info::{
    FORMAT_AVIF, FORMAT_BMP, FORMAT_GIF, FORMAT_HEIF, FORMAT_JPEG, FORMAT_JPEG2000, FORMAT_JXL,
    FORMAT_OPENEXR, FORMAT_PNG, FORMAT_PSD, FORMAT_QOI, FORMAT_RADIANCE_HDR, FORMAT_RAW,
    FORMAT_SVG, FORMAT_TIFF, FORMAT_WEBP, StillCoreImageInfo, probe_path,
};

pub const STILL_CORE_ERROR_PIXEL_LIMIT: i32 = -7;
pub const STILL_CORE_ERROR_DECODE_FAILED: i32 = -8;
pub const STILL_CORE_ERROR_RESIZE_FAILED: i32 = -9;
pub const STILL_CORE_PANIC_GUARDED: i32 = -10;
pub const STILL_CORE_ERROR_CANCELLED: i32 = -11;

/// 单次解码的压缩输入上限。防止异常路径把整个超大文件先读入内存。
pub const DEFAULT_MAX_COMPRESSED_BYTES: u64 = 512 * 1024 * 1024;
/// zune-jpeg 中间解码缓冲上限。目标尺寸缩小时会优先使用 reduced IDCT。
pub const DEFAULT_MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;
/// 返回给调用方的 RGBA 缓冲上限。
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 128 * 1024 * 1024;
/// 细节入口的基础预算，约可容纳 2 亿像素 RGBA8。它不再是超大原图的拒收
/// 上限：`render_detail_rgba` 会按原始显示尺寸计算真实 RGBA 字节数，超过
/// 该值时继续按原像素申请内存，绝不为省内存而降采样或使用有损代理。
pub const STILL_CORE_DETAIL_MAX_DECODED_BYTES: usize = 768 * 1024 * 1024;

/// 每次渲染可独立配置的内存上限，由 Dart 或 Rust 作业调用方传入。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StillCoreRenderLimits {
    pub max_compressed_bytes: u64,
    pub max_decoded_bytes: usize,
    pub max_output_bytes: usize,
}

impl Default for StillCoreRenderLimits {
    fn default() -> Self {
        Self {
            max_compressed_bytes: DEFAULT_MAX_COMPRESSED_BYTES,
            max_decoded_bytes: DEFAULT_MAX_DECODED_BYTES,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        }
    }
}

/// Rust 持有所有权的 RGBA 栅格。Dart 必须复制或消费完像素后调用
/// still_core_raster_free；不能自行 free，也不能在释放后继续读取 data。
#[repr(C)]
#[derive(Debug)]
pub struct StillCoreRaster {
    pub data: *mut u8,
    pub data_len: usize,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
}

impl StillCoreRaster {
    pub(crate) const fn empty() -> Self {
        Self {
            data: ptr::null_mut(),
            data_len: 0,
            width: 0,
            height: 0,
            stride: 0,
        }
    }

    pub(crate) fn from_rgba(
        pixels: Vec<u8>,
        width: u32,
        height: u32,
        max_output_bytes: usize,
    ) -> Result<Self, i32> {
        let expected = checked_rgba_len(width, height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
        if pixels.len() != expected || expected > max_output_bytes {
            return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
        }
        let stride = width.checked_mul(4).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
        let data_len = pixels.len();
        let data = Box::into_raw(pixels.into_boxed_slice()) as *mut u8;
        Ok(Self {
            data,
            data_len,
            width,
            height,
            stride,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_null() || self.data_len == 0
    }
}

/// 输出初值全零，调用方即使遇到错误也可以安全传给 free。
#[no_mangle]
pub extern "C" fn still_core_raster_empty() -> StillCoreRaster {
    StillCoreRaster::empty()
}

/// 仅解码 JPEG，按显示方向缩放并返回 RGBA。
///
/// JPEG 优先走纯 Rust SIMD libjpeg-turbo 的 DCT 缩尺解码，保留该实现的
/// 彩色／灰度／CMYK 输出；不支持的文件再回退 zune-jpeg reduced IDCT。其它格式
/// 按各自解码器读取后用 SIMD 重采样到目标框内。目标不会放大原图。整个函数
/// 是同步工作，不应在 UI isolate 调用。
///
/// # Safety
/// path_utf8 必须为 NUL 结尾 UTF-8；out 必须指向可写结构。失败时 out 被清空，
/// 成功时调用方拥有一次释放责任，必须调用 still_core_raster_free。
#[no_mangle]
pub unsafe extern "C" fn still_core_render_fit_rgba(
    path_utf8: *const c_char,
    max_width: u32,
    max_height: u32,
    out: *mut StillCoreRaster,
) -> i32 {
    if out.is_null() {
        return crate::STILL_CORE_ERROR_NULL_POINTER;
    }
    out.write(StillCoreRaster::empty());
    if path_utf8.is_null() {
        return crate::STILL_CORE_ERROR_NULL_POINTER;
    }
    if max_width == 0 || max_height == 0 || max_width > 16_384 || max_height > 16_384 {
        return STILL_CORE_ERROR_PIXEL_LIMIT;
    }
    let Ok(path) = std::ffi::CStr::from_ptr(path_utf8).to_str() else {
        return -2;
    };
    match catch_unwind(AssertUnwindSafe(|| {
        render_fit_rgba(path, max_width, max_height)
    })) {
        Ok(Ok(raster)) => {
            out.write(raster);
            STILL_CORE_OK
        }
        Ok(Err(code)) => code,
        Err(_) => STILL_CORE_PANIC_GUARDED,
    }
}

/// 按图片原始显示尺寸解码完整 RGBA8 细节源，专供查看器放大与拖动时裁切。
/// 与适配帧接口不同，本入口不会把大图缩成代理；768MiB 只是基础预算，
/// 更大的原图按真实像素字节数扩展，内存不足时返回分配／像素上限错误。
///
/// # Safety
/// 与 `still_core_render_fit_rgba` 相同；成功返回的 raster 必须用
/// `still_core_raster_free` 释放。
#[no_mangle]
pub unsafe extern "C" fn still_core_render_detail_rgba(
    path_utf8: *const c_char,
    out: *mut StillCoreRaster,
) -> i32 {
    if out.is_null() {
        return crate::STILL_CORE_ERROR_NULL_POINTER;
    }
    out.write(StillCoreRaster::empty());
    if path_utf8.is_null() {
        return crate::STILL_CORE_ERROR_NULL_POINTER;
    }
    let Ok(path) = std::ffi::CStr::from_ptr(path_utf8).to_str() else {
        return -2;
    };
    match catch_unwind(AssertUnwindSafe(|| render_detail_rgba(path))) {
        Ok(Ok(raster)) => {
            out.write(raster);
            STILL_CORE_OK
        }
        Ok(Err(code)) => code,
        Err(_) => STILL_CORE_PANIC_GUARDED,
    }
}

fn render_detail_rgba(path: &str) -> Result<StillCoreRaster, i32> {
    let probed = probe_path(path).map_err(|error| error.code())?;
    let swapped = (5..=8).contains(&probed.orientation.clamp(1, 8));
    let (display_width, display_height) = if swapped {
        (probed.height, probed.width)
    } else {
        (probed.width, probed.height)
    };
    let required =
        checked_rgba_len(display_width, display_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let source_bytes = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let limits = detail_render_limits(required, source_bytes);
    let rendered = render_fit_rgba_controlled(path, display_width, display_height, limits, None)?;
    if rendered.width != display_width || rendered.height != display_height {
        return Err(STILL_CORE_ERROR_RESIZE_FAILED);
    }
    StillCoreRaster::from_rgba(
        rendered.pixels,
        rendered.width,
        rendered.height,
        limits.max_output_bytes,
    )
}

/// Native detail requests grow their budgets to the real RGBA frame size.
/// 768 MiB stays as a floor for compatibility, never as a reason to reject or
/// downsample a user-selected original photo.
fn detail_render_limits(required: usize, source_bytes: u64) -> StillCoreRenderLimits {
    let native_output = STILL_CORE_DETAIL_MAX_DECODED_BYTES.max(required);
    StillCoreRenderLimits {
        max_compressed_bytes: DEFAULT_MAX_COMPRESSED_BYTES.max(source_bytes),
        max_decoded_bytes: native_output,
        max_output_bytes: native_output,
    }
}

/// 释放 render_fit_rgba 返回的像素，并立刻把句柄清空。重复释放安全。
///
/// # Safety
/// raster 必须是全零结构，或由本库成功返回且尚未释放的句柄。
#[no_mangle]
pub unsafe extern "C" fn still_core_raster_free(raster: *mut StillCoreRaster) {
    if raster.is_null() {
        return;
    }
    let value = &mut *raster;
    if !value.data.is_null() && value.data_len != 0 {
        let slice = ptr::slice_from_raw_parts_mut(value.data, value.data_len);
        drop(Box::from_raw(slice));
    }
    *value = StillCoreRaster::empty();
}

fn render_fit_rgba(path: &str, max_width: u32, max_height: u32) -> Result<StillCoreRaster, i32> {
    let rendered = render_fit_rgba_controlled(
        path,
        max_width,
        max_height,
        StillCoreRenderLimits::default(),
        None,
    )?;
    StillCoreRaster::from_rgba(
        rendered.pixels,
        rendered.width,
        rendered.height,
        DEFAULT_MAX_OUTPUT_BYTES,
    )
}

pub(crate) struct RenderedRgba {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// 原生 HDR 预览的线性 RGBA16F 帧。1.0 以 SDR 白点（约203 nit）为参考，
/// 超过1.0的值是真实高光，由 Windows scRGB 表面输出，不再压到 SDR。
pub struct HdrPreviewRgba16 {
    pub width: u32,
    pub height: u32,
    pub headroom: f32,
    pub rgba16f: Vec<u16>,
}

/// 判断当前文件是否具有可交给原生 HDR 表面的超过 SDR 白点的内容。
/// 静态手机 HDR HEIC／AVIF 与实况照片走同一判定，不依赖是否存在视频。
pub fn hdr_preview_headroom(path: &str) -> Result<f32, i32> {
    let probed = probe_path(path).map_err(|error| error.code())?;
    if matches!(probed.format, FORMAT_RADIANCE_HDR | FORMAT_OPENEXR) {
        return Ok(f32::INFINITY);
    }
    if !matches!(probed.format, FORMAT_AVIF | FORMAT_HEIF) {
        return Err(-5);
    }
    let bytes = std::fs::read(path).map_err(|_| -4)?;
    if bytes.len() as u64 > DEFAULT_MAX_COMPRESSED_BYTES {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let options = heifer::Options::new().with_fallback_to_coded_color(true);
    if let Ok(Some(map)) = heifer::read_gain_map_with_options(&bytes, &options) {
        if map.headroom > 1.001 {
            return Ok(map.headroom);
        }
    }
    let hdr = heifer::decode_hdr_with_options(&bytes, &options, f32::INFINITY)
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    if hdr.headroom > 1.001 {
        Ok(hdr.headroom)
    } else {
        Err(-5)
    }
}

/// 仅在用户进入原生 HDR 预览时按原分辨率解码，不进入普通看图常驻缓存。
pub fn render_hdr_preview_rgba16(
    path: &str,
    target_headroom: f32,
) -> Result<HdrPreviewRgba16, i32> {
    let probed = probe_path(path).map_err(|error| error.code())?;
    let target = if target_headroom.is_finite() {
        target_headroom.clamp(1.0, 12.0)
    } else {
        1.0
    };
    let bytes = std::fs::read(path).map_err(|_| -4)?;
    if bytes.len() as u64 > DEFAULT_MAX_COMPRESSED_BYTES {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let mapped = if matches!(probed.format, FORMAT_AVIF | FORMAT_HEIF) {
        let options = heifer::Options::new().with_fallback_to_coded_color(true);
        heifer::decode_hdr_with_options(&bytes, &options, f32::INFINITY)
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?
            .tone_map(target)
    } else if matches!(probed.format, FORMAT_RADIANCE_HDR | FORMAT_OPENEXR) {
        let decoded = if probed.format == FORMAT_RADIANCE_HDR {
            let decoder = image::codecs::hdr::HdrDecoder::new(std::io::Cursor::new(&bytes))
                .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
            image::DynamicImage::from_decoder(decoder)
                .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?
        } else {
            let decoder = image::codecs::openexr::OpenExrDecoder::new(std::io::Cursor::new(&bytes))
                .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
            image::DynamicImage::from_decoder(decoder)
                .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?
        };
        let (data, channels) = match decoded {
            image::DynamicImage::ImageRgb32F(image) => (image.into_raw(), 3),
            image::DynamicImage::ImageRgba32F(image) => {
                let raw = image.into_raw();
                let mut rgb = Vec::with_capacity(raw.len() / 4 * 3);
                for p in raw.chunks_exact(4) {
                    rgb.extend_from_slice(&p[..3]);
                }
                (rgb, 4)
            }
            _ => return Err(STILL_CORE_ERROR_DECODE_FAILED),
        };
        let _ = channels;
        let peak = data
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(0.0f32, f32::max)
            .max(1.0);
        heifer::HdrImage::new(probed.width, probed.height, peak, data).tone_map(target)
    } else {
        return Err(-5);
    };
    let expected = (mapped.width as usize)
        .checked_mul(mapped.height as usize)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if mapped.data.len() != expected.saturating_mul(3) {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let mut pixels = Vec::with_capacity(expected.saturating_mul(4));
    for rgb in mapped.data.chunks_exact(3) {
        for value in rgb {
            pixels.push(
                half::f16::from_f32(if value.is_finite() {
                    value.max(0.0)
                } else {
                    0.0
                })
                .to_bits(),
            );
        }
        pixels.push(half::f16::from_f32(1.0).to_bits());
    }
    Ok(HdrPreviewRgba16 {
        width: mapped.width,
        height: mapped.height,
        headroom: mapped.headroom,
        rgba16f: pixels,
    })
}

fn is_cancelled(cancel: Option<&Arc<AtomicBool>>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

/// Temporary stage diagnostics enabled only when the parent app sets
/// `STILL_CORE_TRACE` to a writable log path. Normal runs never open a file.
fn core_trace_path() -> Option<&'static std::path::PathBuf> {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("STILL_CORE_TRACE").map(std::path::PathBuf::from))
        .as_ref()
}

fn core_trace_enabled() -> bool {
    core_trace_path().is_some()
}

fn core_trace(message: &str) {
    let Some(path) = core_trace_path() else {
        return;
    };
    use std::io::Write as _;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{message}");
    }
}

pub(crate) fn render_fit_rgba_controlled(
    path: &str,
    max_width: u32,
    max_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<RenderedRgba, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let probed = probe_path(path).map_err(|error| error.code())?;
    let metadata = std::fs::metadata(path).map_err(|_| -3)?;
    if metadata.len() == 0 {
        return Err(-6);
    }
    // Uncompressed 24/32-bit BMP can be read row by row straight from the
    // file. Prefer that path for every downscaled fit request (not only when
    // the full RGBA frame exceeds the default budget), so a 24MP bitmap does
    // not allocate a complete ~96MB RGBA frame just to produce a viewport.
    // Compressed, non-24/32-bit or embedded-profile BMPs return None from the
    // streaming helper and continue through the generic decoder unchanged.
    let full_bytes = checked_rgba_len(probed.width, probed.height);
    let over_budget = metadata.len() > limits.max_compressed_bytes
        || full_bytes.is_none_or(|bytes| bytes > limits.max_decoded_bytes);
    if probed.format == FORMAT_BMP {
        if let Some(rendered) =
            stream_uncompressed_bmp(path, &probed, max_width, max_height, limits, cancel)?
        {
            return Ok(rendered);
        }
    }
    // JPEG previews use the pure-Rust SIMD libjpeg-turbo decoder first. It
    // performs the reduced DCT at the codec level; exotic files fall back to
    // zune-jpeg's reduced IDCT without changing the public result contract.
    if probed.format == FORMAT_JPEG {
        return stream_jpeg_path(path, &probed, max_width, max_height, limits, cancel);
    }
    // Classic uncompressed strip TIFF can be read row by row from disk. The
    // two common giant-scan layouts (one tall strip, or one row per strip)
    // therefore open as a small preview without ever holding the RGB frame.
    if probed.format == FORMAT_TIFF && over_budget {
        if let Some(rendered) =
            stream_uncompressed_tiff_path(path, &probed, max_width, max_height, limits, cancel)?
        {
            return Ok(rendered);
        }
    }
    if metadata.len() > limits.max_compressed_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let encoded = std::fs::read(path).map_err(|_| -4)?;
    if encoded.len() as u64 != metadata.len() {
        return Err(-4);
    }
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    render_fit_rgba_encoded_controlled(&encoded, probed, max_width, max_height, limits, cancel)
}

#[allow(clippy::too_many_arguments)]
fn stream_uncompressed_bmp(
    path: &str,
    probed: &StillCoreImageInfo,
    max_width: u32,
    max_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Option<RenderedRgba>, i32> {
    let mut file = std::fs::File::open(path).map_err(|_| -4)?;
    let mut file_header = [0u8; 14];
    file.read_exact(&mut file_header)
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    if &file_header[0..2] != b"BM" {
        return Ok(None);
    }
    let pixel_offset = u64::from(u32::from_le_bytes(file_header[10..14].try_into().unwrap()));
    let mut size_bytes = [0u8; 4];
    file.read_exact(&mut size_bytes)
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let dib_size = u32::from_le_bytes(size_bytes) as usize;
    if !(40..=4096).contains(&dib_size) {
        return Ok(None);
    }
    let mut dib = vec![0u8; dib_size - 4];
    file.read_exact(&mut dib)
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let width = i32::from_le_bytes(dib[0..4].try_into().unwrap());
    let height = i32::from_le_bytes(dib[4..8].try_into().unwrap());
    let planes = u16::from_le_bytes(dib[8..10].try_into().unwrap());
    let bpp = u16::from_le_bytes(dib[10..12].try_into().unwrap());
    let compression = u32::from_le_bytes(dib[12..16].try_into().unwrap());
    if width <= 0
        || height == 0
        || planes != 1
        || compression != 0
        || (bpp != 24 && bpp != 32)
        || width as u32 != probed.width
        || height.unsigned_abs() != probed.height
    {
        return Ok(None);
    }
    // A V5 header with an embedded profile is colour-managed by the generic
    // path; leave it untouched.
    if dib_size >= 124 && dib.len() >= 116 {
        let profile_size = u32::from_le_bytes(dib[112..116].try_into().unwrap());
        if profile_size > 0 {
            return Ok(None);
        }
    }
    let top_down = height < 0;
    let raw_w = width as usize;
    let raw_h = height.unsigned_abs() as usize;
    let (target_w, target_h) = fit_dimensions(raw_w as u32, raw_h as u32, max_width, max_height);
    if (target_w as usize, target_h as usize) == (raw_w, raw_h) {
        return Ok(None);
    }
    let target_bytes = checked_rgba_len(target_w, target_h).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if target_bytes > limits.max_output_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let row_stride = ((raw_w as u64 * u64::from(bpp)).div_ceil(32) * 4) as usize;
    let mut row = vec![0u8; row_stride];
    let mut row_rgba = vec![0u8; raw_w * 4];
    let mut resizer = StreamingAreaResizer::new(raw_w, raw_h, target_w as usize, target_h as usize);
    for y in 0..raw_h {
        if is_cancelled(cancel) {
            return Err(STILL_CORE_ERROR_CANCELLED);
        }
        let source_row = if top_down { y } else { raw_h - 1 - y };
        let offset = pixel_offset + source_row as u64 * row_stride as u64;
        file.seek(SeekFrom::Start(offset))
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
        file.read_exact(&mut row)
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
        let bytes_per_pixel = (bpp / 8) as usize;
        for x in 0..raw_w {
            let source = &row[x * bytes_per_pixel..x * bytes_per_pixel + 3];
            let target = &mut row_rgba[x * 4..x * 4 + 4];
            target[0] = source[2];
            target[1] = source[1];
            target[2] = source[0];
            target[3] = 255;
        }
        resizer.push_row(&row_rgba);
    }
    Ok(Some(RenderedRgba {
        pixels: resizer.finish(),
        width: target_w,
        height: target_h,
    }))
}

#[derive(Clone, Copy)]
struct PathFitGeometry {
    raw_width: u32,
    raw_height: u32,
    orientation: u32,
    output_width: u32,
    output_height: u32,
    coded_width: u32,
    coded_height: u32,
}

fn path_fit_geometry(
    probed: &StillCoreImageInfo,
    max_width: u32,
    max_height: u32,
) -> PathFitGeometry {
    let orientation = probed.orientation.clamp(1, 8);
    let swapped = (5..=8).contains(&orientation);
    let display_width = if swapped { probed.height } else { probed.width };
    let display_height = if swapped { probed.width } else { probed.height };
    let (output_width, output_height) =
        fit_dimensions(display_width, display_height, max_width, max_height);
    let (coded_width, coded_height) = if swapped {
        (output_height, output_width)
    } else {
        (output_width, output_height)
    };
    PathFitGeometry {
        raw_width: probed.width,
        raw_height: probed.height,
        orientation,
        output_width,
        output_height,
        coded_width,
        coded_height,
    }
}

fn finish_path_fit(
    coded: Vec<u8>,
    geometry: &PathFitGeometry,
    limits: StillCoreRenderLimits,
) -> Result<RenderedRgba, i32> {
    let (oriented, final_width, final_height) = orient_rgba(
        coded,
        geometry.coded_width,
        geometry.coded_height,
        geometry.orientation,
    )?;
    if final_width != geometry.output_width || final_height != geometry.output_height {
        return Err(STILL_CORE_ERROR_RESIZE_FAILED);
    }
    let expected =
        checked_rgba_len(final_width, final_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if oriented.len() != expected || expected > limits.max_output_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    Ok(RenderedRgba {
        pixels: oriented,
        width: final_width,
        height: final_height,
    })
}

fn stream_jpeg_path(
    path: &str,
    probed: &StillCoreImageInfo,
    max_width: u32,
    max_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<RenderedRgba, i32> {
    let geometry = path_fit_geometry(probed, max_width, max_height);
    let coded_bytes = checked_rgba_len(geometry.coded_width, geometry.coded_height)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if coded_bytes > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let turbo_started = std::time::Instant::now();
    if let Some(coded) = decode_jpeg_turbo_rust(path, &geometry, limits, cancel)? {
        let turbo_ms = turbo_started.elapsed().as_secs_f64() * 1000.0;
        let finish_started = std::time::Instant::now();
        let result = finish_path_fit(coded, &geometry, limits)?;
        if core_trace_enabled() {
            let name = std::path::Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("?");
            core_trace(&format!(
                "core_jpeg_stream file={name} target={}x{} turbo_path_ms={:.3} finish_ms={:.3} total_ms={:.3}",
                geometry.coded_width,
                geometry.coded_height,
                turbo_ms,
                finish_started.elapsed().as_secs_f64() * 1000.0,
                turbo_started.elapsed().as_secs_f64() * 1000.0,
            ));
        }
        return Ok(result);
    }
    let file = std::fs::File::open(path).map_err(|_| -3)?;
    let reader = BufReader::with_capacity(1024 * 1024, file);
    let coded = decode_jpeg_reader_rgba(
        reader,
        geometry.raw_width,
        geometry.raw_height,
        geometry.coded_width,
        geometry.coded_height,
        limits,
        cancel,
    )?;
    finish_path_fit(coded, &geometry, limits)
}

/// Pure-Rust SIMD libjpeg-turbo path for JPEGs (vendored `libjpeg-turbo-rs`,
/// the same DCT-scaled preview strategy used by the downloaded LightningView
/// reference). It returns the requested target size directly, or `Ok(None)`
/// when the codec declines so the portable zune reader can retry.
fn decode_jpeg_turbo_rust(
    path: &str,
    geometry: &PathFitGeometry,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Option<Vec<u8>>, i32> {
    let started = std::time::Instant::now();
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let selected_scale = select_jpeg_scale(
        geometry.raw_width,
        geometry.raw_height,
        geometry.coded_width,
        geometry.coded_height,
    );
    let Some(scale) = libjpeg_scale_for(selected_scale) else {
        return Ok(None);
    };
    let predicted_width = scaled_dimension(geometry.raw_width, selected_scale);
    let predicted_height = scaled_dimension(geometry.raw_height, selected_scale);
    let predicted_bytes =
        checked_rgba_len(predicted_width, predicted_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if predicted_bytes > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let read_started = std::time::Instant::now();
    let encoded = std::fs::read(path).map_err(|_| -4)?;
    let read_ms = read_started.elapsed().as_secs_f64() * 1000.0;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let decode_started = std::time::Instant::now();
    let Ok(mut decoder) = libjpeg_turbo_rs::Decoder::new(&encoded) else {
        return Ok(None);
    };
    decoder.set_scale(scale);
    decoder.set_output_format(libjpeg_turbo_rs::PixelFormat::Rgba);
    let Ok(image) = decoder.decode_image() else {
        return Ok(None);
    };
    let decode_ms = decode_started.elapsed().as_secs_f64() * 1000.0;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let (width, height) = (image.width, image.height);
    let Some(expected) = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return Ok(None);
    };
    if image.data.len() != expected
        || width < geometry.coded_width as usize
        || height < geometry.coded_height as usize
        || expected > limits.max_decoded_bytes
    {
        return Ok(None);
    }
    let width = u32::try_from(width).map_err(|_| STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let height = u32::try_from(height).map_err(|_| STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let mut pixels = image.data;
    let profile_started = std::time::Instant::now();
    let profile = read_jpeg_icc_profile(path);
    let profile_ms = profile_started.elapsed().as_secs_f64() * 1000.0;
    let color_started = std::time::Instant::now();
    color::apply_icc_rgba(&mut pixels, profile.as_deref(), cancel)?;
    let color_ms = color_started.elapsed().as_secs_f64() * 1000.0;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let resize_started = std::time::Instant::now();
    let fitted = resize_rgba(
        pixels,
        width,
        height,
        geometry.coded_width,
        geometry.coded_height,
        false,
    )?;
    let resize_ms = resize_started.elapsed().as_secs_f64() * 1000.0;
    if core_trace_enabled() {
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("?");
        core_trace(&format!(
            "core_jpeg_turbo file={name} src={}x{} target={}x{} scale={:?} bytes={} read_ms={:.3} decode_ms={:.3} profile_ms={:.3} color_ms={:.3} resize_ms={:.3} total_ms={:.3}",
            geometry.raw_width,
            geometry.raw_height,
            geometry.coded_width,
            geometry.coded_height,
            selected_scale,
            encoded.len(),
            read_ms,
            decode_ms,
            profile_ms,
            color_ms,
            resize_ms,
            started.elapsed().as_secs_f64() * 1000.0,
        ));
    }
    Ok(Some(fitted))
}

fn libjpeg_scale_for(scale: Option<JpegScale>) -> Option<libjpeg_turbo_rs::ScalingFactor> {
    let (numerator, denominator) = match scale {
        None => (1, 1),
        Some(JpegScale::Eighth) => (1, 8),
        Some(JpegScale::Quarter) => (1, 4),
        Some(JpegScale::ThreeEighths) => (3, 8),
        Some(JpegScale::Half) => (1, 2),
        Some(JpegScale::FiveEighths) => (5, 8),
        Some(JpegScale::ThreeQuarters) => (3, 4),
        Some(JpegScale::SevenEighths) => (7, 8),
    };
    libjpeg_turbo_rs::ScalingFactor::try_new(numerator, denominator).ok()
}

/// Reads only JPEG header markers through zune; no entropy decode occurs.
fn read_jpeg_icc_profile(path: &str) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let reader = BufReader::with_capacity(64 * 1024, file);
    let mut decoder = JpegDecoder::new_with_options(reader, jpeg_decoder_options(None));
    decoder.decode_headers().ok()?;
    decoder
        .icc_profile()
        .filter(|profile| profile.len() <= crate::metadata::MAX_COLOR_PROFILE_BYTES)
}

#[derive(Clone, Copy)]
struct TiffIfdEntry {
    kind: u16,
    count: u32,
    value: [u8; 4],
}

fn tiff_u16(bytes: &[u8], little: bool) -> u16 {
    if little {
        u16::from_le_bytes([bytes[0], bytes[1]])
    } else {
        u16::from_be_bytes([bytes[0], bytes[1]])
    }
}

fn tiff_u32(bytes: &[u8], little: bool) -> u32 {
    if little {
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    } else {
        u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }
}

fn tiff_inline_uint(entry: TiffIfdEntry, little: bool) -> Option<u32> {
    if entry.count != 1 {
        return None;
    }
    match entry.kind {
        1 => Some(u32::from(entry.value[0])),
        3 => Some(u32::from(tiff_u16(&entry.value[..2], little))),
        4 => Some(tiff_u32(&entry.value, little)),
        _ => None,
    }
}

fn tiff_uint_array(
    reader: &mut std::fs::File,
    entry: TiffIfdEntry,
    little: bool,
    file_len: u64,
    max_count: u32,
) -> Option<Vec<u32>> {
    if entry.count == 0 || entry.count > max_count {
        return None;
    }
    let element_size = match entry.kind {
        1 => 1u64,
        3 => 2,
        4 => 4,
        _ => return None,
    };
    let total = u64::from(entry.count).checked_mul(element_size)?;
    let bytes = if total <= 4 {
        entry.value[..usize::try_from(total).ok()?].to_vec()
    } else {
        let offset = u64::from(tiff_u32(&entry.value, little));
        if offset.checked_add(total)? > file_len {
            return None;
        }
        let restore = reader.stream_position().ok()?;
        reader.seek(SeekFrom::Start(offset)).ok()?;
        let mut bytes = vec![0u8; usize::try_from(total).ok()?];
        let read = reader.read_exact(&mut bytes);
        let _ = reader.seek(SeekFrom::Start(restore));
        read.ok()?;
        bytes
    };
    let mut values = Vec::with_capacity(entry.count as usize);
    match entry.kind {
        1 => values.extend(bytes.into_iter().map(u32::from)),
        3 => values.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| u32::from(tiff_u16(chunk, little))),
        ),
        4 => values.extend(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| tiff_u32(chunk, little)),
        ),
        _ => return None,
    }
    Some(values)
}

/// Row-streams classic uncompressed chunky TIFF files straight from disk.
/// Returns `Ok(None)` for layouts handled by the existing in-memory decoder.
fn stream_uncompressed_tiff_path(
    path: &str,
    probed: &StillCoreImageInfo,
    max_width: u32,
    max_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Option<RenderedRgba>, i32> {
    const TAG_IMAGE_WIDTH: u16 = 256;
    const TAG_IMAGE_LENGTH: u16 = 257;
    const TAG_BITS_PER_SAMPLE: u16 = 258;
    const TAG_COMPRESSION: u16 = 259;
    const TAG_PHOTOMETRIC: u16 = 262;
    const TAG_FILL_ORDER: u16 = 266;
    const TAG_STRIP_OFFSETS: u16 = 273;
    const TAG_SAMPLES_PER_PIXEL: u16 = 277;
    const TAG_ROWS_PER_STRIP: u16 = 278;
    const TAG_STRIP_BYTE_COUNTS: u16 = 279;
    const TAG_PLANAR_CONFIGURATION: u16 = 284;
    const TAG_PREDICTOR: u16 = 317;
    const TAG_TILE_OFFSETS: u16 = 324;
    const TAG_TILE_BYTE_COUNTS: u16 = 325;
    const TAG_SAMPLE_FORMAT: u16 = 339;
    const TAG_ICC_PROFILE: u16 = 34675;
    const MAX_IFD_ENTRIES: u16 = 512;
    const MAX_STRIPS: u32 = 16_000_000;

    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let metadata = std::fs::metadata(path).map_err(|_| -3)?;
    let file_len = metadata.len();
    let mut file = std::fs::File::open(path).map_err(|_| -3)?;
    let mut header = [0u8; 8];
    file.read_exact(&mut header)
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let little = match &header[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return Ok(None),
    };
    if tiff_u16(&header[2..4], little) != 42 {
        return Ok(None);
    }
    let ifd_offset = u64::from(tiff_u32(&header[4..8], little));
    if ifd_offset < 8 || ifd_offset + 2 > file_len {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(ifd_offset))
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let mut count_bytes = [0u8; 2];
    file.read_exact(&mut count_bytes)
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let entry_count = tiff_u16(&count_bytes, little);
    if entry_count == 0 || entry_count > MAX_IFD_ENTRIES {
        return Ok(None);
    }
    let mut raw_entries = vec![0u8; usize::from(entry_count) * 12];
    file.read_exact(&mut raw_entries)
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let mut entries: Vec<(u16, TiffIfdEntry)> = Vec::new();
    for raw in raw_entries.as_chunks::<12>().0 {
        let tag = tiff_u16(&raw[..2], little);
        let value = [raw[8], raw[9], raw[10], raw[11]];
        entries.push((
            tag,
            TiffIfdEntry {
                kind: tiff_u16(&raw[2..4], little),
                count: tiff_u32(&raw[4..8], little),
                value,
            },
        ));
    }
    let find = |tag: u16| -> Option<TiffIfdEntry> {
        entries
            .iter()
            .rev()
            .find(|(candidate, _)| *candidate == tag)
            .map(|(_, entry)| *entry)
    };

    let Some(width) = find(TAG_IMAGE_WIDTH).and_then(|e| tiff_inline_uint(e, little)) else {
        return Ok(None);
    };
    let Some(height) = find(TAG_IMAGE_LENGTH).and_then(|e| tiff_inline_uint(e, little)) else {
        return Ok(None);
    };
    if width != probed.width || height != probed.height || width == 0 || height == 0 {
        return Ok(None);
    }
    if find(TAG_TILE_OFFSETS).is_some() || find(TAG_TILE_BYTE_COUNTS).is_some() {
        return Ok(None);
    }
    if find(TAG_ICC_PROFILE).is_some_and(|entry| entry.count > 0) {
        return Ok(None);
    }
    let compression = find(TAG_COMPRESSION)
        .and_then(|e| tiff_inline_uint(e, little))
        .unwrap_or(1);
    let fill_order = find(TAG_FILL_ORDER)
        .and_then(|e| tiff_inline_uint(e, little))
        .unwrap_or(1);
    let planar = find(TAG_PLANAR_CONFIGURATION)
        .and_then(|e| tiff_inline_uint(e, little))
        .unwrap_or(1);
    let predictor = find(TAG_PREDICTOR)
        .and_then(|e| tiff_inline_uint(e, little))
        .unwrap_or(1);
    if compression != 1 || fill_order != 1 || planar != 1 || predictor != 1 {
        return Ok(None);
    }
    let Some(photometric) = find(TAG_PHOTOMETRIC).and_then(|e| tiff_inline_uint(e, little)) else {
        return Ok(None);
    };
    let samples = find(TAG_SAMPLES_PER_PIXEL)
        .and_then(|e| tiff_inline_uint(e, little))
        .unwrap_or(1);
    let channels = match (samples, photometric) {
        (1, 0 | 1) => 1usize,
        (2, 1) => 2,
        (3, 2) => 3,
        (4, 2) => 4,
        _ => return Ok(None),
    };
    let Some(bits_entry) = find(TAG_BITS_PER_SAMPLE) else {
        return Ok(None);
    };
    let Some(bits) = tiff_uint_array(&mut file, bits_entry, little, file_len, 8) else {
        return Ok(None);
    };
    if bits.len() != channels || bits.iter().any(|value| *value != 8) {
        return Ok(None);
    }
    if let Some(format_entry) = find(TAG_SAMPLE_FORMAT) {
        let Some(formats) = tiff_uint_array(&mut file, format_entry, little, file_len, 8) else {
            return Ok(None);
        };
        if formats.len() != channels || formats.iter().any(|value| *value != 1) {
            return Ok(None);
        }
    }
    let rows_per_strip = find(TAG_ROWS_PER_STRIP)
        .and_then(|e| tiff_inline_uint(e, little))
        .unwrap_or(height)
        .min(height);
    if rows_per_strip == 0 {
        return Ok(None);
    }
    let expected_strips_u64 =
        (u64::from(height) + u64::from(rows_per_strip) - 1) / u64::from(rows_per_strip);
    let Ok(expected_strips) = u32::try_from(expected_strips_u64) else {
        return Ok(None);
    };
    if expected_strips == 0 || expected_strips > MAX_STRIPS {
        return Ok(None);
    }
    let Some(offsets_entry) = find(TAG_STRIP_OFFSETS) else {
        return Ok(None);
    };
    let Some(counts_entry) = find(TAG_STRIP_BYTE_COUNTS) else {
        return Ok(None);
    };
    if offsets_entry.count != expected_strips || counts_entry.count != expected_strips {
        return Ok(None);
    }
    let Some(strip_offsets) =
        tiff_uint_array(&mut file, offsets_entry, little, file_len, expected_strips)
    else {
        return Ok(None);
    };
    let Some(strip_counts) =
        tiff_uint_array(&mut file, counts_entry, little, file_len, expected_strips)
    else {
        return Ok(None);
    };

    let geometry = path_fit_geometry(probed, max_width, max_height);
    if geometry.coded_width >= geometry.raw_width && geometry.coded_height >= geometry.raw_height {
        return Ok(None);
    }
    let target_bytes = checked_rgba_len(geometry.coded_width, geometry.coded_height)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if target_bytes > limits.max_output_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let width_usize = usize::try_from(width).map_err(|_| STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let height_usize = usize::try_from(height).map_err(|_| STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let row_bytes = width_usize
        .checked_mul(channels)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let rgba_row_bytes = width_usize
        .checked_mul(4)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if row_bytes > limits.max_decoded_bytes || rgba_row_bytes > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    let mut row = vec![0u8; row_bytes];
    let mut rgba_row = vec![0u8; rgba_row_bytes];
    let mut resizer = StreamingAreaResizer::new(
        width_usize,
        height_usize,
        geometry.coded_width as usize,
        geometry.coded_height as usize,
    );
    let invert_gray = photometric == 0;
    let mut file_position: Option<u64> = None;
    let mut rows_seen: u64 = 0;
    for strip in 0..expected_strips as usize {
        if is_cancelled(cancel) {
            return Err(STILL_CORE_ERROR_CANCELLED);
        }
        let remaining = u64::from(height) - rows_seen;
        let strip_rows = remaining.min(u64::from(rows_per_strip));
        let offset = u64::from(strip_offsets[strip]);
        let byte_count = u64::from(strip_counts[strip]);
        let needed = strip_rows
            .checked_mul(row_bytes as u64)
            .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
        if byte_count < needed || offset.checked_add(needed).is_none_or(|end| end > file_len) {
            return Ok(None);
        }
        if file_position != Some(offset) {
            reader
                .seek(SeekFrom::Start(offset))
                .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
            file_position = Some(offset);
        }
        for _ in 0..strip_rows {
            if is_cancelled(cancel) {
                return Err(STILL_CORE_ERROR_CANCELLED);
            }
            reader
                .read_exact(&mut row)
                .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
            file_position = file_position.and_then(|pos| pos.checked_add(row_bytes as u64));
            match channels {
                1 => {
                    for (source, target) in row.iter().zip(rgba_row.as_chunks_mut::<4>().0) {
                        let value = if invert_gray { 255 - *source } else { *source };
                        target.copy_from_slice(&[value, value, value, 255]);
                    }
                }
                2 => {
                    for (source, target) in row
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .zip(rgba_row.as_chunks_mut::<4>().0)
                    {
                        target.copy_from_slice(&[source[0], source[0], source[0], source[1]]);
                    }
                }
                3 => {
                    for (source, target) in row
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .zip(rgba_row.as_chunks_mut::<4>().0)
                    {
                        target.copy_from_slice(&[source[0], source[1], source[2], 255]);
                    }
                }
                _ => rgba_row.copy_from_slice(&row),
            }
            resizer.push_row(&rgba_row);
            rows_seen += 1;
        }
    }
    if rows_seen != u64::from(height) {
        return Ok(None);
    }
    finish_path_fit(resizer.finish(), &geometry, limits).map(Some)
}

fn qoi_emit_pixel(
    pixel: [u8; 4],
    row: &mut [u8],
    x: &mut usize,
    y: &mut usize,
    width: usize,
    resizer: &mut StreamingAreaResizer,
) {
    row[*x * 4..*x * 4 + 4].copy_from_slice(&pixel);
    *x += 1;
    if *x == width {
        resizer.push_row(row);
        *x = 0;
        *y += 1;
    }
}

fn qoi_index_hash(pixel: [u8; 4]) -> usize {
    (usize::from(pixel[0]) * 3
        + usize::from(pixel[1]) * 5
        + usize::from(pixel[2]) * 7
        + usize::from(pixel[3]) * 11)
        % 64
}

/// QOI chunk decoder that emits source rows straight into the area resizer.
/// Only used when a whole-frame RGBA allocation would exceed the budget.
fn decode_qoi_streaming(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if encoded.len() < 22 || &encoded[..4] != b"qoif" {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let width = u32::from_be_bytes(encoded[4..8].try_into().unwrap());
    let height = u32::from_be_bytes(encoded[8..12].try_into().unwrap());
    if width != raw_width || height != raw_height || width == 0 || height == 0 {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let w = width as usize;
    let h = height as usize;
    let mut resizer =
        StreamingAreaResizer::new(w, h, target_width as usize, target_height as usize);
    let mut row = vec![0u8; w * 4];
    let mut index = [[0u8; 4]; 64];
    let mut px = [0u8, 0, 0, 255];
    let mut position = 14usize;
    let mut x = 0usize;
    let mut y = 0usize;
    while y < h {
        if is_cancelled(cancel) {
            return Err(STILL_CORE_ERROR_CANCELLED);
        }
        if position >= encoded.len() {
            return Err(STILL_CORE_ERROR_DECODE_FAILED);
        }
        let tag = encoded[position];
        position += 1;
        if tag == 0xFE {
            if position + 3 > encoded.len() {
                return Err(STILL_CORE_ERROR_DECODE_FAILED);
            }
            px[0] = encoded[position];
            px[1] = encoded[position + 1];
            px[2] = encoded[position + 2];
            position += 3;
            qoi_emit_pixel(px, &mut row, &mut x, &mut y, w, &mut resizer);
            index[qoi_index_hash(px)] = px;
        } else if tag == 0xFF {
            if position + 4 > encoded.len() {
                return Err(STILL_CORE_ERROR_DECODE_FAILED);
            }
            px.copy_from_slice(&encoded[position..position + 4]);
            position += 4;
            qoi_emit_pixel(px, &mut row, &mut x, &mut y, w, &mut resizer);
            index[qoi_index_hash(px)] = px;
        } else {
            match tag & 0xC0 {
                0x00 => {
                    px = index[usize::from(tag & 0x3F)];
                    qoi_emit_pixel(px, &mut row, &mut x, &mut y, w, &mut resizer);
                }
                0x40 => {
                    let dr = i32::from((tag >> 4) & 0x03) - 2;
                    let dg = i32::from((tag >> 2) & 0x03) - 2;
                    let db = i32::from(tag & 0x03) - 2;
                    px[0] = (i32::from(px[0]) + dr) as u8;
                    px[1] = (i32::from(px[1]) + dg) as u8;
                    px[2] = (i32::from(px[2]) + db) as u8;
                    qoi_emit_pixel(px, &mut row, &mut x, &mut y, w, &mut resizer);
                    index[qoi_index_hash(px)] = px;
                }
                0x80 => {
                    if position >= encoded.len() {
                        return Err(STILL_CORE_ERROR_DECODE_FAILED);
                    }
                    let b2 = encoded[position];
                    position += 1;
                    let dg = i32::from(tag & 0x3F) - 32;
                    let dr = dg + i32::from(b2 >> 4) - 8;
                    let db = dg + i32::from(b2 & 0x0F) - 8;
                    px[0] = (i32::from(px[0]) + dr) as u8;
                    px[1] = (i32::from(px[1]) + dg) as u8;
                    px[2] = (i32::from(px[2]) + db) as u8;
                    qoi_emit_pixel(px, &mut row, &mut x, &mut y, w, &mut resizer);
                    index[qoi_index_hash(px)] = px;
                }
                _ => {
                    let run = usize::from(tag & 0x3F) + 1;
                    for _ in 0..run {
                        if y >= h {
                            break;
                        }
                        qoi_emit_pixel(px, &mut row, &mut x, &mut y, w, &mut resizer);
                    }
                }
            }
        }
    }
    Ok(resizer.finish())
}

/// TIFF preview: 8-bit strip-organized RGB/RGBA/gray images without an ICC
/// tag stream strip-by-strip when the full RGBA frame exceeds the budget.
fn decode_tiff_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    let expected = checked_rgba_len(raw_width, raw_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if expected > limits.max_decoded_bytes
        && (target_width < raw_width || target_height < raw_height)
    {
        use image::ImageDecoder as _;
        let has_icc = image::codecs::tiff::TiffDecoder::new(std::io::Cursor::new(encoded))
            .ok()
            .and_then(|mut decoder| decoder.icc_profile().ok().flatten())
            .is_some();
        if !has_icc {
            if let Some(pixels) = decode_tiff_streaming(
                encoded,
                raw_width,
                raw_height,
                target_width,
                target_height,
                limits,
                cancel,
            )? {
                return Ok(pixels);
            }
        }
    }
    decode_image_crate_rgba(
        encoded,
        image::ImageFormat::Tiff,
        raw_width,
        raw_height,
        target_width,
        target_height,
        limits,
        cancel,
    )
}

fn decode_tiff_streaming(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Option<Vec<u8>>, i32> {
    use tiff::ColorType as TiffColorType;
    use tiff::decoder::{ChunkType, Decoder, DecodingResult};

    let mut decoder =
        Decoder::new(std::io::Cursor::new(encoded)).map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let (width, height) = decoder
        .dimensions()
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    if (width, height) != (raw_width, raw_height) || width == 0 || height == 0 {
        return Ok(None);
    }
    if matches!(decoder.get_chunk_type(), ChunkType::Tile) {
        return Ok(None);
    }
    let channels = match decoder
        .colortype()
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?
    {
        TiffColorType::Gray(8) => 1usize,
        TiffColorType::GrayA(8) => 2,
        TiffColorType::RGB(8) => 3,
        TiffColorType::RGBA(8) => 4,
        _ => return Ok(None),
    };
    let strip_count = decoder
        .strip_count()
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    if strip_count == 0 {
        return Ok(None);
    }
    let w = width as usize;
    let h = height as usize;
    let mut resizer =
        StreamingAreaResizer::new(w, h, target_width as usize, target_height as usize);
    let mut row_rgba = vec![0u8; w * 4];
    let mut rows_seen = 0usize;
    for strip in 0..strip_count {
        if is_cancelled(cancel) {
            return Err(STILL_CORE_ERROR_CANCELLED);
        }
        let (chunk_w, chunk_h) = decoder.chunk_data_dimensions(strip);
        if chunk_w != width || chunk_h == 0 {
            return Ok(None);
        }
        let expected_strip = (chunk_w as usize)
            .checked_mul(chunk_h as usize)
            .and_then(|pixels| pixels.checked_mul(channels))
            .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
        if expected_strip > limits.max_decoded_bytes {
            return Ok(None);
        }
        let decoded = decoder
            .read_chunk(strip)
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
        let bytes = match decoded {
            DecodingResult::U8(values) => values,
            _ => return Ok(None),
        };
        if bytes.len() != expected_strip {
            return Ok(None);
        }
        for row in 0..chunk_h as usize {
            let start = row * w * channels;
            for x in 0..w {
                let source = &bytes[start + x * channels..start + (x + 1) * channels];
                let target = &mut row_rgba[x * 4..x * 4 + 4];
                match channels {
                    1 => {
                        let value = source[0];
                        target.copy_from_slice(&[value, value, value, 255]);
                    }
                    2 => {
                        let value = source[0];
                        target.copy_from_slice(&[value, value, value, source[1]]);
                    }
                    3 => target.copy_from_slice(&[source[0], source[1], source[2], 255]),
                    _ => target.copy_from_slice(&[source[0], source[1], source[2], source[3]]),
                }
            }
            resizer.push_row(&row_rgba);
            rows_seen += 1;
        }
    }
    if rows_seen != h {
        return Ok(None);
    }
    Ok(Some(resizer.finish()))
}

/// 对调用方拥有的编码字节按目标框解码。输入可以是 Rust 作业启动时复制
/// 的编码缓冲，不要求存在路径或临时文件。
pub(crate) fn render_fit_rgba_encoded_controlled(
    encoded: &[u8],
    probed: StillCoreImageInfo,
    max_width: u32,
    max_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<RenderedRgba, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    if encoded.is_empty() {
        return Err(-6);
    }
    if encoded.len() as u64 > limits.max_compressed_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    if probed.format != FORMAT_JPEG
        && probed.format != FORMAT_PNG
        && probed.format != FORMAT_WEBP
        && probed.format != FORMAT_GIF
        && probed.format != FORMAT_BMP
        && probed.format != FORMAT_TIFF
        && probed.format != FORMAT_QOI
        && probed.format != FORMAT_AVIF
        && probed.format != FORMAT_HEIF
        && probed.format != FORMAT_JXL
        && probed.format != FORMAT_PSD
        && probed.format != FORMAT_SVG
        && probed.format != FORMAT_RAW
        && probed.format != FORMAT_JPEG2000
        && probed.format != FORMAT_RADIANCE_HDR
        && probed.format != FORMAT_OPENEXR
    {
        return Err(-5);
    }
    let raw_width = probed.width;
    let raw_height = probed.height;
    let orientation = probed.orientation.clamp(1, 8);
    let swapped = (5..=8).contains(&orientation);
    let display_width = if swapped { raw_height } else { raw_width };
    let display_height = if swapped { raw_width } else { raw_height };
    let (output_width, output_height) =
        fit_dimensions(display_width, display_height, max_width, max_height);
    let (coded_target_width, coded_target_height) = if swapped {
        (output_height, output_width)
    } else {
        (output_width, output_height)
    };

    let coded_rgba = if probed.format == FORMAT_PNG {
        decode_png_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_WEBP {
        decode_webp_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_GIF {
        decode_gif_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_BMP {
        decode_image_crate_rgba(
            encoded,
            image::ImageFormat::Bmp,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_TIFF {
        decode_tiff_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_QOI {
        let expected =
            checked_rgba_len(raw_width, raw_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
        if expected > limits.max_decoded_bytes
            && (coded_target_width < raw_width || coded_target_height < raw_height)
        {
            decode_qoi_streaming(
                encoded,
                raw_width,
                raw_height,
                coded_target_width,
                coded_target_height,
                cancel,
            )?
        } else {
            decode_image_crate_rgba(
                encoded,
                image::ImageFormat::Qoi,
                raw_width,
                raw_height,
                coded_target_width,
                coded_target_height,
                limits,
                cancel,
            )?
        }
    } else if probed.format == FORMAT_AVIF || probed.format == FORMAT_HEIF {
        decode_heif_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_JXL {
        decode_jxl_rgba(
            encoded,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_JPEG2000 {
        decode_jpeg2000_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_RADIANCE_HDR {
        decode_radiance_hdr_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_OPENEXR {
        decode_openexr_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_PSD {
        decode_psd_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_SVG {
        decode_svg_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else if probed.format == FORMAT_RAW {
        decode_raw_rgba(
            encoded,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    } else {
        decode_jpeg_rgba(
            encoded,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            limits,
            cancel,
        )?
    };
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }

    let (oriented, final_width, final_height) = orient_rgba(
        coded_rgba,
        coded_target_width,
        coded_target_height,
        orientation,
    )?;
    if final_width != output_width || final_height != output_height {
        return Err(STILL_CORE_ERROR_RESIZE_FAILED);
    }
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let expected =
        checked_rgba_len(final_width, final_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if oriented.len() != expected || expected > limits.max_output_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    Ok(RenderedRgba {
        pixels: oriented,
        width: final_width,
        height: final_height,
    })
}

/// BMP / TIFF / QOI through image-rs' mature decoders. These decoders emit a
/// full-frame RGBA raster; the existing still_core limits, cancellation check,
/// orientation pass and fast_image_resize path remain authoritative.
#[allow(clippy::too_many_arguments)]
fn decode_image_crate_rgba(
    encoded: &[u8],
    format: image::ImageFormat,
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let decoded_bytes =
        checked_rgba_len(raw_width, raw_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if decoded_bytes > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    // image 的固定入口会先丢掉 TIFF tag 34675；在像素展开前单独读取
    // profile，之后仍走同一条 RGBA／缩放路径。BMP、QOI 没有通用嵌入 ICC。
    let source_profile = match format {
        image::ImageFormat::Tiff => {
            use image::ImageDecoder as _;
            image::codecs::tiff::TiffDecoder::new(std::io::Cursor::new(encoded))
                .ok()
                .and_then(|mut decoder| decoder.icc_profile().ok().flatten())
        }
        image::ImageFormat::Bmp => color::bmp_icc_profile(encoded).map(<[u8]>::to_vec),
        _ => None,
    };
    let color_profile =
        source_profile.filter(|profile| profile.len() <= crate::metadata::MAX_COLOR_PROFILE_BYTES);
    let dynamic = if format == image::ImageFormat::Tiff {
        use image::ImageDecoder as _;
        let mut decoder = image::codecs::tiff::TiffDecoder::new(std::io::Cursor::new(encoded))
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
        // `load_from_memory_with_format` installs image-rs' default 512 MiB
        // allocation ceiling, which rejects genuine large originals after we
        // have already authorized their exact RGBA size above.
        decoder
            .set_limits(image::Limits::no_limits())
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
        image::DynamicImage::from_decoder(decoder).map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?
    } else {
        image::load_from_memory_with_format(encoded, format)
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?
    };
    let decoded = dynamic.to_rgba8();
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    if decoded.dimensions() != (raw_width, raw_height) {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let mut pixels = decoded.into_raw();
    color::apply_icc_rgba(&mut pixels, color_profile.as_deref(), cancel)?;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    resize_rgba(
        pixels,
        raw_width,
        raw_height,
        target_width,
        target_height,
        true,
    )
}

/// HEIC/HEIF and AVIF both go through heifer's pure-Rust decoder. It returns
/// display-oriented sRGB RGBA8 (clap/irot/imir already applied), so the probe
/// reports display dimensions and orientation 1; STILL's resize and output
/// budgets remain authoritative.
fn decode_heif_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let expected = checked_rgba_len(raw_width, raw_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let max_pixels = u64::try_from(limits.max_decoded_bytes / 4)
        .map_err(|_| STILL_CORE_ERROR_PIXEL_LIMIT)?
        .max(1);
    let options = heifer::Options::new()
        .with_max_pixels(max_pixels)
        .with_fallback_to_coded_color(true);
    // 普通 SDR 与只有 PQ／HLG 传输曲线的照片继续使用轻量 8 位 sRGB 路径。
    // Apple／ISO 增益图需要把基础图还原成线性光、叠加增益图后再压回显示白点；
    // 只有确实存在增益图时才进入较重的 HDR 浮点路径。
    let has_gain_map = expected <= limits.max_decoded_bytes
        && matches!(
            heifer::read_gain_map_with_options(encoded, &options),
            Ok(Some(_))
        );
    if has_gain_map {
        if let Ok(decoded) = heifer::decode_hdr_with_options(encoded, &options, f32::INFINITY) {
            if (decoded.width, decoded.height) == (raw_width, raw_height)
                && decoded.data.len() == expected / 4 * 3
            {
                if is_cancelled(cancel) {
                    return Err(STILL_CORE_ERROR_CANCELLED);
                }
                let rgba =
                    tone_map_linear_to_rgba8(&decoded.data, raw_width, raw_height, 3, cancel)?;
                return resize_rgba(
                    rgba,
                    raw_width,
                    raw_height,
                    target_width,
                    target_height,
                    true,
                );
            }
        }
        // 损坏或超出解码器能力的增益图只放弃 HDR 增益，仍尽力显示兼容的
        // SDR 基础图，不能把原本能打开的普通 HEIC／AVIF 变成整张失败。
    }
    if expected > limits.max_decoded_bytes {
        // A grid HEIC can be decoded tile-by-tile straight into a small preview
        // buffer; this keeps peak memory tied to the tile and preview instead
        // of the full canvas. Only a genuinely downscaled target qualifies: a
        // same-size preview would be the full canvas again.
        let needed =
            checked_rgba_len(target_width, target_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
        let downscaled = target_width < raw_width || target_height < raw_height;
        if !downscaled || needed > limits.max_output_bytes {
            return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
        }
        let preview_options =
            heifer::PreviewOptions::new(target_width, target_height).with_decode_options(options);
        if let Ok(preview) = heifer::decode_preview_rgba8(encoded, &preview_options) {
            if (preview.width, preview.height) == (target_width, target_height)
                && preview.data.len() == needed
            {
                if is_cancelled(cancel) {
                    return Err(STILL_CORE_ERROR_CANCELLED);
                }
                return Ok(preview.data);
            }
        }
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let decoded =
        heifer::decode_srgb_rgba8(encoded, &options).map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    if (decoded.width, decoded.height) != (raw_width, raw_height) || decoded.data.len() != expected
    {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    resize_rgba(
        decoded.data,
        raw_width,
        raw_height,
        target_width,
        target_height,
        true,
    )
}

/// Radiance RGBE 先解成线性 RGB32F。共享指数能表达远高于 1.0 的高光；
/// 必须在浮点域完成色调映射，不能经 `to_rgba8()` 提前截成白块。
#[allow(clippy::too_many_arguments)]
fn decode_radiance_hdr_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    check_hdr_full_frame_budget(raw_width, raw_height, limits)?;
    let decoder = image::codecs::hdr::HdrDecoder::new(std::io::Cursor::new(encoded))
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let decoded =
        image::DynamicImage::from_decoder(decoder).map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let image::DynamicImage::ImageRgb32F(image) = decoded else {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    };
    if image.dimensions() != (raw_width, raw_height) {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let rgba = tone_map_linear_to_rgba8(image.as_raw(), raw_width, raw_height, 3, cancel)?;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    resize_rgba(
        rgba,
        raw_width,
        raw_height,
        target_width,
        target_height,
        false,
    )
}

/// OpenEXR 由纯 Rust `exr` 解码器读首个非 deep RGB／RGBA 图层。半精度与
/// 单精度通道都提升到 f32 后统一做柔和高光肩映射，RGBA 的 alpha 单独保留。
#[allow(clippy::too_many_arguments)]
fn decode_openexr_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    check_hdr_full_frame_budget(raw_width, raw_height, limits)?;
    let decoder = image::codecs::openexr::OpenExrDecoder::new(std::io::Cursor::new(encoded))
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let decoded =
        image::DynamicImage::from_decoder(decoder).map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let (rgba, channels) = match decoded {
        image::DynamicImage::ImageRgb32F(image) => {
            if image.dimensions() != (raw_width, raw_height) {
                return Err(STILL_CORE_ERROR_DECODE_FAILED);
            }
            (
                tone_map_linear_to_rgba8(image.as_raw(), raw_width, raw_height, 3, cancel)?,
                3,
            )
        }
        image::DynamicImage::ImageRgba32F(image) => {
            if image.dimensions() != (raw_width, raw_height) {
                return Err(STILL_CORE_ERROR_DECODE_FAILED);
            }
            (
                tone_map_linear_to_rgba8(image.as_raw(), raw_width, raw_height, 4, cancel)?,
                4,
            )
        }
        _ => return Err(STILL_CORE_ERROR_DECODE_FAILED),
    };
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    resize_rgba(
        rgba,
        raw_width,
        raw_height,
        target_width,
        target_height,
        channels == 4,
    )
}

fn check_hdr_full_frame_budget(
    width: u32,
    height: u32,
    limits: StillCoreRenderLimits,
) -> Result<(), i32> {
    let rgba_bytes = checked_rgba_len(width, height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if rgba_bytes > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    Ok(())
}

fn decode_jxl_rgba(
    encoded: &[u8],
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let mut image = jxl_oxide::JxlImage::builder()
        .read(std::io::Cursor::new(encoded))
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    image.request_color_encoding(jxl_oxide::EnumColourEncoding::srgb(
        jxl_oxide::RenderingIntent::Perceptual,
    ));
    let render = image
        .render_frame(0)
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let frame = render.image();
    let width = u32::try_from(frame.width()).map_err(|_| STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let height = u32::try_from(frame.height()).map_err(|_| STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let needed = checked_rgba_len(width, height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if needed > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let bytes: Vec<u8> = frame
        .buf()
        .iter()
        .map(|v| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8)
        .collect();
    let rgba = match image.pixel_format() {
        jxl_oxide::PixelFormat::Rgba => bytes,
        jxl_oxide::PixelFormat::Rgb => {
            let mut out = Vec::with_capacity(needed);
            for p in bytes.as_chunks::<3>().0 {
                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
            out
        }
        jxl_oxide::PixelFormat::Graya => {
            let mut out = Vec::with_capacity(needed);
            for p in bytes.as_chunks::<2>().0 {
                out.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
            out
        }
        jxl_oxide::PixelFormat::Gray => {
            let mut out = Vec::with_capacity(needed);
            for p in bytes {
                out.extend_from_slice(&[p, p, p, 255]);
            }
            out
        }
        _ => return Err(STILL_CORE_ERROR_DECODE_FAILED),
    };
    if rgba.len() != needed {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    resize_rgba(rgba, width, height, target_width, target_height, true)
}

fn decode_psd_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let expected_decoded =
        checked_rgba_len(raw_width, raw_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let over_decoded_budget = expected_decoded > limits.max_decoded_bytes;
    // zune-psd 只读取文件末尾的 RGB 主合成图；它跳过图层、蒙版与
    // 149MB 级资源区块，不进入旧 psd crate 的图层解析／未实现分支。
    let mut decoder =
        zune_psd::PSDDecoder::new(zune_psd::zune_core::bytestream::ZCursor::new(encoded));
    decoder
        .decode_headers()
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    if decoder.dimensions() != Some((raw_width as usize, raw_height as usize)) {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let pixels = (raw_width as usize)
        .checked_mul(raw_height as usize)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let compression = psd_image_data_offset(encoded)
        .and_then(|offset| encoded.get(offset..offset.checked_add(2)?))
        .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
        .ok_or(STILL_CORE_ERROR_DECODE_FAILED)?;
    let color_profile = color::psd_icc_profile(encoded);
    let mut rgba = if compression == 0 {
        // zune-psd 0.5.1 的未压缩 RGB 分支只写入一小段缓冲区；这里按
        // Adobe 规范读取三段独立的 8 位平面，直接交错为 RGBA8。
        let offset = psd_image_data_offset(encoded).ok_or(STILL_CORE_ERROR_DECODE_FAILED)? + 2;
        let plane = pixels;
        let needed = plane.checked_mul(3).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
        let data = encoded
            .get(
                offset
                    ..offset
                        .checked_add(needed)
                        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?,
            )
            .ok_or(STILL_CORE_ERROR_DECODE_FAILED)?;
        if over_decoded_budget {
            let downscaled = target_width < raw_width || target_height < raw_height;
            let target_bytes = checked_rgba_len(target_width, target_height)
                .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
            if !downscaled || color_profile.is_some() || target_bytes > limits.max_output_bytes {
                return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
            }
            let w = raw_width as usize;
            let h = raw_height as usize;
            let mut resizer =
                StreamingAreaResizer::new(w, h, target_width as usize, target_height as usize);
            let mut row = vec![0u8; w * 4];
            for y in 0..h {
                if is_cancelled(cancel) {
                    return Err(STILL_CORE_ERROR_CANCELLED);
                }
                let base = y * w;
                for x in 0..w {
                    let index = base + x;
                    let target = &mut row[x * 4..x * 4 + 4];
                    target[0] = data[index];
                    target[1] = data[plane + index];
                    target[2] = data[2 * plane + index];
                    target[3] = 255;
                }
                resizer.push_row(&row);
            }
            return Ok(resizer.finish());
        }
        let mut rgba = Vec::with_capacity(pixels * 4);
        for index in 0..pixels {
            rgba.extend_from_slice(&[
                data[index],
                data[plane + index],
                data[2 * plane + index],
                255,
            ]);
        }
        rgba
    } else {
        if over_decoded_budget {
            return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
        }
        let raw = decoder
            .decode_raw()
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
        if raw.len() == pixels.saturating_mul(4) {
            raw
        } else if raw.len() == pixels.saturating_mul(3) {
            let mut rgba = Vec::with_capacity(pixels * 4);
            for pixel in raw.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
            rgba
        } else {
            return Err(STILL_CORE_ERROR_DECODE_FAILED);
        }
    };
    color::apply_icc_rgba(&mut rgba, color_profile, cancel)?;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    resize_rgba(
        rgba,
        raw_width,
        raw_height,
        target_width,
        target_height,
        true,
    )
}

/// PSD Image Data 区块起点：文件头后依次跳过色彩模式数据、图像资源和
/// 图层／蒙版信息三个带长度前缀的区块。全部使用 checked 运算，损坏长度
/// 只会返回 None，不会越界或按攻击者声明的值分配内存。
fn psd_image_data_offset(encoded: &[u8]) -> Option<usize> {
    let mut position = 26usize;
    for _ in 0..3 {
        let length_bytes = encoded.get(position..position.checked_add(4)?)?;
        let length = u32::from_be_bytes([
            length_bytes[0],
            length_bytes[1],
            length_bytes[2],
            length_bytes[3],
        ]) as usize;
        position = position.checked_add(4)?.checked_add(length)?;
        if position > encoded.len() {
            return None;
        }
    }
    Some(position)
}

fn decode_jpeg2000_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    use hayro_jpeg2000::{
        CancelHandle, ColorSpace, DecodeError, DecodeSettings, DecoderContext, Image as Jp2Image,
    };

    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    if checked_rgba_len(raw_width, raw_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?
        > limits.max_decoded_bytes
    {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let mut settings = DecodeSettings {
        target_resolution: Some((target_width.max(1), target_height.max(1))),
        ..DecodeSettings::default()
    };
    // Hayro can skip JPEG 2000 resolution levels while decoding coefficients.
    // It may land on the next lower power-of-two size; the final SIMD resize
    // below still fits the exact STILL target box.
    if let Some(flag) = cancel {
        let flag = Arc::clone(flag);
        settings.cancel = Some(CancelHandle::new(move || flag.load(Ordering::Relaxed)));
    }
    let image = Jp2Image::new(encoded, &settings).map_err(|error| match error {
        DecodeError::Cancelled => STILL_CORE_ERROR_CANCELLED,
        _ => STILL_CORE_ERROR_DECODE_FAILED,
    })?;
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 || width > raw_width || height > raw_height {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let decoded_bytes = checked_rgba_len(width, height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if decoded_bytes > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let color = image.color_space().clone();
    let has_alpha = image.has_alpha();

    // Gray/RGB are already in the final display space after hayro's sYCC/Lab
    // transforms. Decode those directly so cooperative cancellation is visible
    // as DecodeError::Cancelled. CMYK and arbitrary ICC need colour management;
    // hayro's image integration converts them to sRGB using moxcms's Rust code.
    let direct_channels = match &color {
        ColorSpace::Gray => Some(1),
        ColorSpace::RGB => Some(3),
        ColorSpace::Icc {
            profile,
            num_channels,
        } => color::icc_passthrough_channels(profile)
            .filter(|channels| *channels == usize::from(*num_channels)),
        _ => None,
    };
    let direct_icc = match &color {
        ColorSpace::Icc { profile, .. } if direct_channels.is_some() => Some(profile.as_slice()),
        _ => None,
    };
    let mut rgba = if let Some(primary_channels) = direct_channels {
        let mut context = DecoderContext::default();
        let decoded = image.decode(&mut context).map_err(|error| match error {
            DecodeError::Cancelled => STILL_CORE_ERROR_CANCELLED,
            _ => STILL_CORE_ERROR_DECODE_FAILED,
        })?;
        let samples = decoded.data_u8().map_err(|_| STILL_CORE_ERROR_CANCELLED)?;
        let channels = samples
            .len()
            .checked_div(pixels)
            .ok_or(STILL_CORE_ERROR_DECODE_FAILED)?;
        if channels == 0 || channels > 4 || samples.len() != pixels * channels {
            return Err(STILL_CORE_ERROR_DECODE_FAILED);
        }
        if has_alpha && channels != primary_channels + 1
            || !has_alpha && channels != primary_channels
        {
            return Err(STILL_CORE_ERROR_DECODE_FAILED);
        }
        pack_jpeg2000_rgba(samples, channels, pixels)?
    } else {
        use image::ImageDecoder as _;
        let color_type = image.color_type();
        let channels = match color_type {
            image::ColorType::L8 => 1,
            image::ColorType::La8 => 2,
            image::ColorType::Rgb8 => 3,
            image::ColorType::Rgba8 => 4,
            _ => return Err(STILL_CORE_ERROR_DECODE_FAILED),
        };
        let mut output = vec![0u8; pixels * channels];
        image.read_image(&mut output).map_err(|_| {
            if is_cancelled(cancel) {
                STILL_CORE_ERROR_CANCELLED
            } else {
                STILL_CORE_ERROR_DECODE_FAILED
            }
        })?;
        pack_jpeg2000_rgba(output, channels, pixels)?
    };
    color::apply_icc_rgba(&mut rgba, direct_icc, cancel)?;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    resize_rgba(rgba, width, height, target_width, target_height, true)
}

fn pack_jpeg2000_rgba(samples: Vec<u8>, channels: usize, pixels: usize) -> Result<Vec<u8>, i32> {
    match channels {
        1 => {
            let mut rgba = Vec::with_capacity(pixels * 4);
            for v in samples {
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
            Ok(rgba)
        }
        2 => {
            let mut rgba = Vec::with_capacity(pixels * 4);
            for p in samples.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
            Ok(rgba)
        }
        3 => {
            let mut rgba = Vec::with_capacity(pixels * 4);
            for p in samples.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
            Ok(rgba)
        }
        4 if samples.len() == pixels * 4 => Ok(samples),
        _ => Err(STILL_CORE_ERROR_DECODE_FAILED),
    }
}

fn decode_svg_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    if checked_rgba_len(target_width, target_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?
        > limits.max_output_bytes
    {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    static FONTDB: std::sync::OnceLock<std::sync::Arc<usvg::fontdb::Database>> =
        std::sync::OnceLock::new();
    let fontdb = std::sync::Arc::clone(FONTDB.get_or_init(|| {
        let mut database = usvg::fontdb::Database::new();
        database.load_system_fonts();
        std::sync::Arc::new(database)
    }));
    let options = usvg::Options {
        fontdb,
        ..Default::default()
    };
    let tree =
        usvg::Tree::from_data(encoded, &options).map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let mut pixmap = tiny_skia::Pixmap::new(target_width, target_height)
        .ok_or(STILL_CORE_ERROR_DECODE_FAILED)?;
    let transform = tiny_skia::Transform::from_scale(
        target_width as f32 / raw_width as f32,
        target_height as f32 / raw_height as f32,
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    Ok(pixmap.take_demultiplied())
}

fn decode_raw_rgba(
    encoded: &[u8],
    target_width: u32,
    target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let raw = flashraw::FlashRaw::open(encoded).map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let max_rgba_pixels = u64::try_from(limits.max_decoded_bytes / 4)
        .map_err(|_| STILL_CORE_ERROR_PIXEL_LIMIT)?
        .max(1);
    let mut options = flashraw::DecodeOptions::new(flashraw::OutputFormat::Rgba8);
    options.limits = flashraw::Limits::default().with_max_output_pixels(max_rgba_pixels);
    if let Some(flag) = cancel {
        options = options.with_cancel(flashraw::CancelToken::from_flag(Arc::clone(flag)));
    }
    let frame = match raw.decode(options) {
        Ok(frame) => frame,
        Err(flashraw::Error::Cancelled) => return Err(STILL_CORE_ERROR_CANCELLED),
        Err(flashraw::Error::LimitExceeded(_)) => return Err(STILL_CORE_ERROR_PIXEL_LIMIT),
        Err(_) => return Err(STILL_CORE_ERROR_DECODE_FAILED),
    };
    let (width, height) = (frame.width(), frame.height());
    let needed = checked_rgba_len(width, height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if needed > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let rgba = frame
        .as_u8()
        .ok_or(STILL_CORE_ERROR_DECODE_FAILED)?
        .to_vec();
    if rgba.len() != needed {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    resize_rgba(rgba, width, height, target_width, target_height, true)
}

fn decode_jpeg_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    coded_target_width: u32,
    coded_target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if !encoded.starts_with(&[0xFF, 0xD8]) {
        return Err(-6);
    }
    decode_jpeg_reader_rgba(
        ZCursor::new(encoded),
        raw_width,
        raw_height,
        coded_target_width,
        coded_target_height,
        limits,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
fn decode_jpeg_reader_rgba<R: ZByteReaderTrait>(
    reader: R,
    raw_width: u32,
    raw_height: u32,
    coded_target_width: u32,
    coded_target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    let selected_scale = select_jpeg_scale(
        raw_width,
        raw_height,
        coded_target_width,
        coded_target_height,
    );
    let options = jpeg_decoder_options(selected_scale);
    let mut decoder = JpegDecoder::new_with_options(reader, options);
    if let Some(flag) = cancel {
        let cancel_flag = Arc::clone(flag);
        decoder.set_cancel(move || cancel_flag.load(Ordering::Relaxed));
        decoder.set_cancel_interval(128);
    }
    decoder
        .decode_headers()
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let color_profile = decoder
        .icc_profile()
        .filter(|profile| profile.len() <= crate::metadata::MAX_COLOR_PROFILE_BYTES);
    let predicted_width = scaled_dimension(raw_width, selected_scale);
    let predicted_height = scaled_dimension(raw_height, selected_scale);
    let predicted_bytes =
        checked_rgba_len(predicted_width, predicted_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if predicted_bytes > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }

    let mut decoded = match decoder.decode() {
        Ok(pixels) => pixels,
        Err(_) if is_cancelled(cancel) => return Err(STILL_CORE_ERROR_CANCELLED),
        Err(_) => return Err(STILL_CORE_ERROR_DECODE_FAILED),
    };
    let (decoded_width, decoded_height) = decoder
        .output_dimensions()
        .map(|(w, h)| (w as u32, h as u32))
        .unwrap_or((predicted_width, predicted_height));
    let expected =
        checked_rgba_len(decoded_width, decoded_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if decoded.len() != expected || expected > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    color::apply_icc_rgba(&mut decoded, color_profile.as_deref(), cancel)?;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    resize_rgba(
        decoded,
        decoded_width,
        decoded_height,
        coded_target_width,
        coded_target_height,
        false,
    )
}

/// JPEG's SOF dimensions are 16-bit, but zune-jpeg defaults to a 16384px
/// safety limit. Large scans (22000×22000 in the reported library) were
/// rejected before reduced-IDCT decoding; allow the full 16-bit range, while
/// the caller's decoded/output limits remain the actual memory authority.
fn jpeg_decoder_options(selected_scale: Option<JpegScale>) -> DecoderOptions {
    DecoderOptions::default()
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX))
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .jpeg_set_scale(selected_scale)
}

/// Row-by-row area filter used when a PNG cannot fit the decoded-frame
/// budget. Every source pixel contributes to exactly one destination pixel;
/// memory is destination size plus one row, independent of image height.
struct StreamingAreaResizer {
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
    next_row: usize,
    /// Precomputed horizontal destination for every source column. Keeping
    /// this out of the inner loop avoids an integer division per source pixel
    /// on giga-pixel panorama scans.
    x_to_dst: Vec<u32>,
    /// Sums of r*a, g*a, b*a and a for each destination pixel.
    sums: Vec<[u64; 4]>,
    counts: Vec<u64>,
}

impl StreamingAreaResizer {
    fn new(src_w: usize, src_h: usize, dst_w: usize, dst_h: usize) -> Self {
        let len = dst_w.max(1) * dst_h.max(1);
        let src_w = src_w.max(1);
        let dst_w = dst_w.max(1);
        let x_to_dst = (0..src_w).map(|x| (x * dst_w / src_w) as u32).collect();
        Self {
            src_w,
            src_h: src_h.max(1),
            dst_w,
            dst_h: dst_h.max(1),
            next_row: 0,
            x_to_dst,
            sums: vec![[0; 4]; len],
            counts: vec![0; len],
        }
    }

    fn push_row(&mut self, rgba: &[u8]) {
        if self.next_row >= self.src_h || rgba.len() < self.src_w * 4 {
            return;
        }
        let oy = self.next_row * self.dst_h / self.src_h;
        let dst_row = oy * self.dst_w;
        for (x, ox) in self.x_to_dst.iter().copied().enumerate() {
            let pixel = &rgba[x * 4..x * 4 + 4];
            let alpha = u64::from(pixel[3]);
            let index = dst_row + ox as usize;
            let sum = &mut self.sums[index];
            sum[0] += u64::from(pixel[0]) * alpha;
            sum[1] += u64::from(pixel[1]) * alpha;
            sum[2] += u64::from(pixel[2]) * alpha;
            sum[3] += alpha;
            self.counts[index] += 1;
        }
        self.next_row += 1;
    }

    fn finish(self) -> Vec<u8> {
        let mut output = Vec::with_capacity(self.dst_w * self.dst_h * 4);
        for (sum, count) in self.sums.iter().zip(self.counts.iter().copied()) {
            if count == 0 || sum[3] == 0 {
                output.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let alpha = (sum[3] + count / 2) / count;
            output.extend_from_slice(&[
                ((sum[0] + sum[3] / 2) / sum[3]).min(255) as u8,
                ((sum[1] + sum[3] / 2) / sum[3]).min(255) as u8,
                ((sum[2] + sum[3] / 2) / sum[3]).min(255) as u8,
                alpha.min(255) as u8,
            ]);
        }
        output
    }
}

fn decode_png_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    coded_target_width: u32,
    coded_target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(encoded));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.set_limits(png::Limits {
        bytes: limits.max_decoded_bytes,
    });
    let mut reader = decoder
        .read_info()
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    if reader.info().width != raw_width || reader.info().height != raw_height {
        return Err(-6);
    }
    let (output_color, output_depth) = reader.output_color_type();
    let color_profile = reader
        .info()
        .icc_profile
        .as_deref()
        .filter(|profile| profile.len() <= crate::metadata::MAX_COLOR_PROFILE_BYTES)
        .map(<[u8]>::to_vec);
    let cicp = reader
        .info()
        .coding_independent_code_points
        .map(|cicp| color::Cicp {
            primaries: cicp.color_primaries,
            transfer: cicp.transfer_function,
            matrix: cicp.matrix_coefficients,
            full_range: cicp.is_video_full_range_image,
        });
    if output_depth != png::BitDepth::Eight {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let expected = checked_rgba_len(raw_width, raw_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let exceeds_decoded_budget = expected > limits.max_decoded_bytes;

    // 非隔行 PNG 逐行解码，每行后检查取消并直接写入最终 RGBA，避免先分配
    // 完整 RGB 缓冲再原地扩容。隔行 Adam7 由 png crate 重组后一次交付。
    if !reader.info().interlaced {
        if exceeds_decoded_budget
            && (coded_target_width < raw_width || coded_target_height < raw_height)
            && color_profile.is_none()
            && cicp.is_none()
        {
            let mut resizer = StreamingAreaResizer::new(
                raw_width as usize,
                raw_height as usize,
                coded_target_width as usize,
                coded_target_height as usize,
            );
            let mut row_rgba = vec![0u8; raw_width as usize * 4];
            for _ in 0..raw_height {
                if is_cancelled(cancel) {
                    return Err(STILL_CORE_ERROR_CANCELLED);
                }
                let row = reader
                    .next_row()
                    .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?
                    .ok_or(STILL_CORE_ERROR_DECODE_FAILED)?;
                write_png_row_to_rgba(row.data(), output_color, raw_width as usize, &mut row_rgba)?;
                resizer.push_row(&row_rgba);
            }
            reader
                .finish()
                .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
            if is_cancelled(cancel) {
                return Err(STILL_CORE_ERROR_CANCELLED);
            }
            return Ok(resizer.finish());
        }
        if exceeds_decoded_budget {
            return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
        }
        let mut rgba = vec![0u8; expected];
        let row_rgba_bytes = usize::try_from(raw_width)
            .ok()
            .and_then(|width| width.checked_mul(4))
            .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
        for y in 0..raw_height as usize {
            if is_cancelled(cancel) {
                return Err(STILL_CORE_ERROR_CANCELLED);
            }
            let row = reader
                .next_row()
                .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?
                .ok_or(STILL_CORE_ERROR_DECODE_FAILED)?;
            let destination = &mut rgba[y * row_rgba_bytes..(y + 1) * row_rgba_bytes];
            write_png_row_to_rgba(row.data(), output_color, raw_width as usize, destination)?;
        }
        reader
            .finish()
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
        apply_png_color(&mut rgba, color_profile.as_deref(), cicp, cancel)?;
        return resize_rgba(
            rgba,
            raw_width,
            raw_height,
            coded_target_width,
            coded_target_height,
            matches!(
                output_color,
                png::ColorType::Rgba | png::ColorType::GrayscaleAlpha
            ),
        );
    }

    let buffer_size = reader
        .output_buffer_size()
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if buffer_size > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let mut buffer = vec![0u8; buffer_size];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    if frame.width != raw_width || frame.height != raw_height {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    buffer.truncate(frame.buffer_size());
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let mut rgba = expand_png_pixels_to_rgba(buffer, frame.color_type)?;
    if rgba.len() != expected || rgba.len() > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    apply_png_color(&mut rgba, color_profile.as_deref(), cicp, cancel)?;
    resize_rgba(
        rgba,
        raw_width,
        raw_height,
        coded_target_width,
        coded_target_height,
        true,
    )
}

/// PNG 规范中 cICP 优先于 iCCP。即使 cICP 使用了当前转换器不支持的
/// 码点，也不回退到低优先级 ICC，避免两个配置给出互相冲突的显示颜色。
fn apply_png_color(
    rgba: &mut [u8],
    icc: Option<&[u8]>,
    cicp: Option<color::Cicp>,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<(), i32> {
    let converted = if let Some(cicp) = cicp {
        color::apply_cicp_rgba(rgba, cicp, cancel)?
    } else {
        color::apply_icc_rgba(rgba, icc, cancel)?
    };
    let _ = converted;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    Ok(())
}

fn expand_png_pixels_to_rgba(
    mut buffer: Vec<u8>,
    color_type: png::ColorType,
) -> Result<Vec<u8>, i32> {
    match color_type {
        png::ColorType::Rgba => Ok(buffer),
        png::ColorType::Rgb => expand_rgb_to_rgba(buffer),
        png::ColorType::Grayscale => {
            let pixels = buffer.len();
            buffer.resize(pixels * 4, 0);
            for index in (0..pixels).rev() {
                let gray = buffer[index];
                let destination = index * 4;
                buffer[destination..destination + 4].copy_from_slice(&[gray, gray, gray, 255]);
            }
            Ok(buffer)
        }
        png::ColorType::GrayscaleAlpha => {
            if !buffer.len().is_multiple_of(2) {
                return Err(STILL_CORE_ERROR_DECODE_FAILED);
            }
            let pixels = buffer.len() / 2;
            buffer.resize(pixels * 4, 0);
            for index in (0..pixels).rev() {
                let gray = buffer[index * 2];
                let alpha = buffer[index * 2 + 1];
                let destination = index * 4;
                buffer[destination..destination + 4].copy_from_slice(&[gray, gray, gray, alpha]);
            }
            Ok(buffer)
        }
        // normalize_to_color8 + tRNS expansion should leave no indexed output.
        png::ColorType::Indexed => Err(STILL_CORE_ERROR_DECODE_FAILED),
    }
}

fn expand_rgb_to_rgba(mut buffer: Vec<u8>) -> Result<Vec<u8>, i32> {
    if !buffer.len().is_multiple_of(3) {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let pixels = buffer.len() / 3;
    buffer.resize(pixels * 4, 0);
    for index in (0..pixels).rev() {
        let source = index * 3;
        let red = buffer[source];
        let green = buffer[source + 1];
        let blue = buffer[source + 2];
        let destination = index * 4;
        buffer[destination..destination + 4].copy_from_slice(&[red, green, blue, 255]);
    }
    Ok(buffer)
}

fn write_png_row_to_rgba(
    row: &[u8],
    color_type: png::ColorType,
    width: usize,
    destination: &mut [u8],
) -> Result<(), i32> {
    if destination.len() != width * 4 {
        return Err(STILL_CORE_ERROR_RESIZE_FAILED);
    }
    let source_pixel_bytes = match color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(STILL_CORE_ERROR_DECODE_FAILED),
    };
    if row.len() != width * source_pixel_bytes {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    for (source, target) in row
        .chunks_exact(source_pixel_bytes)
        .zip(destination.as_chunks_mut::<4>().0)
    {
        match color_type {
            png::ColorType::Grayscale => {
                target.copy_from_slice(&[source[0], source[0], source[0], 255])
            }
            png::ColorType::GrayscaleAlpha => {
                target.copy_from_slice(&[source[0], source[0], source[0], source[1]]);
            }
            png::ColorType::Rgb => target.copy_from_slice(&[source[0], source[1], source[2], 255]),
            png::ColorType::Rgba => target.copy_from_slice(source),
            png::ColorType::Indexed => return Err(STILL_CORE_ERROR_DECODE_FAILED),
        }
    }
    Ok(())
}

fn decode_webp_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    coded_target_width: u32,
    coded_target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let source_pixels = u64::from(raw_width)
        .checked_mul(u64::from(raw_height))
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    // libwebp 通过缩小解码直接产出目标 RGBA，不再分配整张源尺寸 RGBA。
    // max_decoded_bytes 因此作为源像素的保守上限（每源像素至少一个预算
    // 字节）；同时保留 webpx 自带 64 MiP 硬上限，不因新后端放宽源尺寸。
    let allowed_source_pixels = u64::try_from(limits.max_decoded_bytes)
        .unwrap_or(u64::MAX)
        .min(64 * 1024 * 1024);
    if source_pixels > allowed_source_pixels {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let target_bytes = checked_rgba_len(coded_target_width, coded_target_height)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if target_bytes > limits.max_output_bytes || target_bytes > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let webp_limits = webpx::Limits::default()
        .with_max_input_bytes(limits.max_compressed_bytes)
        .with_max_pixels(source_pixels);
    let config = webpx::DecoderConfig::new()
        .limits(webp_limits)
        .scale(coded_target_width, coded_target_height)
        .use_threads(true);
    let decoded =
        webpx::Decoder::new(encoded).and_then(|decoder| decoder.config(config).decode_rgba_raw());
    let (mut rgba, decoded_width, decoded_height) = match decoded {
        Ok(value) => value,
        Err(error) => return Err(webpx_error_code(error.error())),
    };
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    if (decoded_width, decoded_height) != (coded_target_width, coded_target_height)
        || rgba.len() != target_bytes
    {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    // libwebp 在做缩尺解码时先输出目标尺寸的 coded-space RGBA，再在
    // 这里转到 sRGB。常见预览缩放下避免整张 4K 中间帧，同时保持颜色
    // profile 真正生效；逐像素 alpha 由统一入口原值保留。
    color::apply_icc_rgba(&mut rgba, color::webp_icc_profile(encoded), cancel)?;
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    Ok(rgba)
}

fn webpx_error_code(error: &webpx::Error) -> i32 {
    match error {
        webpx::Error::LimitExceeded(_)
        | webpx::Error::OutOfMemory
        | webpx::Error::DecodeFailed(webpx::DecodingError::OutOfMemory) => {
            STILL_CORE_ERROR_PIXEL_LIMIT
        }
        webpx::Error::Stopped(_) => STILL_CORE_ERROR_CANCELLED,
        _ => STILL_CORE_ERROR_DECODE_FAILED,
    }
}

fn decode_gif_rgba(
    encoded: &[u8],
    raw_width: u32,
    raw_height: u32,
    coded_target_width: u32,
    coded_target_height: u32,
    limits: StillCoreRenderLimits,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    if is_cancelled(cancel) {
        return Err(STILL_CORE_ERROR_CANCELLED);
    }
    let indexed_bytes = usize::try_from(raw_width)
        .ok()
        .and_then(|width| {
            usize::try_from(raw_height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let target_bytes = checked_rgba_len(coded_target_width, coded_target_height)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if indexed_bytes
        .checked_add(target_bytes)
        .filter(|bytes| *bytes <= limits.max_decoded_bytes)
        .is_none()
        || target_bytes > limits.max_output_bytes
    {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let mut options = gif::DecodeOptions::new();
    // 首帧保留一字节调色板索引，直接做面积缩尺；只有非整画布／特殊几何
    // 才回退到 RGBA 逻辑画布。这样 24MP GIF 不再需要整张 96 MiB RGBA。
    options.set_color_output(gif::ColorOutput::Indexed);
    let memory_limit = std::num::NonZeroU64::new(limits.max_decoded_bytes.max(1) as u64)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    options.set_memory_limit(gif::MemoryLimit::Bytes(memory_limit));
    let mut decoder = options
        .read_info(std::io::Cursor::new(encoded))
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    if u32::from(decoder.width()) != raw_width || u32::from(decoder.height()) != raw_height {
        return Err(-6);
    }
    let (frame_width, frame_height, left, top, transparent, indices) = {
        let frame = decoder
            .read_next_frame()
            .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?
            .ok_or(STILL_CORE_ERROR_DECODE_FAILED)?;
        let frame_width = usize::from(frame.width);
        let frame_height = usize::from(frame.height);
        let frame_bytes = frame_width
            .checked_mul(frame_height)
            .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
        if frame.buffer.len() != frame_bytes {
            return Err(STILL_CORE_ERROR_DECODE_FAILED);
        }
        if is_cancelled(cancel) {
            return Err(STILL_CORE_ERROR_CANCELLED);
        }
        let left = usize::from(frame.left);
        let top = usize::from(frame.top);
        if left + frame_width > raw_width as usize || top + frame_height > raw_height as usize {
            return Err(STILL_CORE_ERROR_DECODE_FAILED);
        }
        // `Frame` 借用解码器，先结束借用再读取有效的局部／全局调色板。索引
        // 的一字节复制远小于 RGBA 展开，且使后续直接面积缩尺成为可能。
        (
            frame_width,
            frame_height,
            left,
            top,
            frame.transparent.map(usize::from),
            frame.buffer.to_vec(),
        )
    };
    let palette = decoder
        .palette()
        .map_err(|_| STILL_CORE_ERROR_DECODE_FAILED)?;
    let palette_entries = palette.len() / 3;
    if palette_entries == 0 || palette_entries > 256 {
        return Err(STILL_CORE_ERROR_DECODE_FAILED);
    }
    let mut palette_rgb = [[0u8; 3]; 256];
    for (index, color) in palette.as_chunks::<3>().0.iter().take(256).enumerate() {
        palette_rgb[index].copy_from_slice(color);
    }
    if left == 0
        && top == 0
        && frame_width == raw_width as usize
        && frame_height == raw_height as usize
        && coded_target_width <= raw_width
        && coded_target_height <= raw_height
    {
        return resize_gif_indexed(
            &indices,
            raw_width as usize,
            raw_height as usize,
            coded_target_width as usize,
            coded_target_height as usize,
            &palette_rgb,
            palette_entries,
            transparent,
            cancel,
        );
    }

    // 局部首帧放在透明逻辑画布上；后续动图帧的 disposal／合成属于播放会话。
    let expected = checked_rgba_len(raw_width, raw_height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if expected > limits.max_decoded_bytes {
        return Err(STILL_CORE_ERROR_PIXEL_LIMIT);
    }
    let mut rgba = vec![0u8; expected];
    let canvas_stride = raw_width as usize * 4;
    let frame_stride = frame_width * 4;
    for y in 0..frame_height {
        let source = &indices[y * frame_width..(y + 1) * frame_width];
        let destination_start = (top + y) * canvas_stride + left * 4;
        let destination = &mut rgba[destination_start..destination_start + frame_stride];
        for (x, index) in source.iter().copied().enumerate() {
            let index = usize::from(index);
            if index >= palette_entries {
                return Err(STILL_CORE_ERROR_DECODE_FAILED);
            }
            let color = palette_rgb[index];
            let offset = x * 4;
            destination[offset] = color[0];
            destination[offset + 1] = color[1];
            destination[offset + 2] = color[2];
            destination[offset + 3] = if transparent == Some(index) { 0 } else { 255 };
        }
    }
    resize_rgba(
        rgba,
        raw_width,
        raw_height,
        coded_target_width,
        coded_target_height,
        true,
    )
}

type GifAxisSpan = (usize, f64);

fn gif_axis_spans(source: usize, target: usize) -> Vec<Vec<GifAxisSpan>> {
    let scale = source as f64 / target as f64;
    let mut spans = Vec::with_capacity(target);
    for target_index in 0..target {
        let start = target_index as f64 * scale;
        let end = (target_index + 1) as f64 * scale;
        let first = start.floor() as usize;
        let last = (end.ceil() as usize).min(source);
        let mut axis = Vec::with_capacity(last.saturating_sub(first));
        for source_index in first..last {
            let pixel_start = source_index as f64;
            let pixel_end = pixel_start + 1.0;
            let overlap = end.min(pixel_end) - start.max(pixel_start);
            if overlap > 0.0 {
                axis.push((source_index, overlap));
            }
        }
        spans.push(axis);
    }
    spans
}

/// 在调色板索引上做可分离面积滤波。颜色先按 alpha 预乘，全透明像素不污染
/// RGB；输出直接是紧凑目标 RGBA，内存与源尺寸无关。
#[allow(clippy::too_many_arguments)]
fn resize_gif_indexed(
    indices: &[u8],
    source_width: usize,
    source_height: usize,
    target_width: usize,
    target_height: usize,
    palette: &[[u8; 3]; 256],
    palette_entries: usize,
    transparent: Option<usize>,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, i32> {
    let x_spans = gif_axis_spans(source_width, target_width);
    let y_spans = gif_axis_spans(source_height, target_height);
    let output_len = checked_rgba_len(target_width as u32, target_height as u32)
        .ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    let mut output = vec![0u8; output_len];
    for (target_y, y_axis) in y_spans.iter().enumerate() {
        if is_cancelled(cancel) {
            return Err(STILL_CORE_ERROR_CANCELLED);
        }
        for (target_x, x_axis) in x_spans.iter().enumerate() {
            let mut total_weight = 0.0;
            let mut alpha_weight = 0.0;
            let mut sum_r = 0.0;
            let mut sum_g = 0.0;
            let mut sum_b = 0.0;
            for &(source_y, weight_y) in y_axis {
                let row = source_y * source_width;
                for &(source_x, weight_x) in x_axis {
                    let weight = weight_x * weight_y;
                    total_weight += weight;
                    let index = usize::from(indices[row + source_x]);
                    if index >= palette_entries {
                        return Err(STILL_CORE_ERROR_DECODE_FAILED);
                    }
                    if transparent == Some(index) {
                        continue;
                    }
                    let color = palette[index];
                    alpha_weight += weight;
                    sum_r += f64::from(color[0]) * weight;
                    sum_g += f64::from(color[1]) * weight;
                    sum_b += f64::from(color[2]) * weight;
                }
            }
            let output_offset = (target_y * target_width + target_x) * 4;
            if alpha_weight > 0.0 && total_weight > 0.0 {
                output[output_offset] = (sum_r / alpha_weight).round().clamp(0.0, 255.0) as u8;
                output[output_offset + 1] = (sum_g / alpha_weight).round().clamp(0.0, 255.0) as u8;
                output[output_offset + 2] = (sum_b / alpha_weight).round().clamp(0.0, 255.0) as u8;
                output[output_offset + 3] = (255.0 * alpha_weight / total_weight)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok(output)
}

fn resize_rgba(
    decoded: Vec<u8>,
    decoded_width: u32,
    decoded_height: u32,
    target_width: u32,
    target_height: u32,
    with_alpha: bool,
) -> Result<Vec<u8>, i32> {
    if decoded_width == target_width && decoded_height == target_height {
        return Ok(decoded);
    }
    let source = Image::from_vec_u8(decoded_width, decoded_height, decoded, PixelType::U8x4)
        .map_err(|_| STILL_CORE_ERROR_RESIZE_FAILED)?;
    let mut destination = Image::new(target_width, target_height, PixelType::U8x4);
    // Mitchell 双三次针对自然图像减少负瓣过冲；相比 Catmull-Rom 的锐化观感，
    // 它把嘴唇、发丝与皮肤边缘的额外局部反差继续压低到系统看图软件附近。
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Mitchell))
        .use_alpha(with_alpha);
    let mut resizer = Resizer::new();
    resizer
        .resize(&source, &mut destination, &options)
        .map_err(|_| STILL_CORE_ERROR_RESIZE_FAILED)?;
    Ok(destination.into_vec())
}

/// 在不超过目标框的前提下保留完整构图，且绝不放大。
pub fn fit_dimensions(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    if width <= max_width && height <= max_height {
        return (width, height);
    }
    let width_ratio = max_width as f64 / width as f64;
    let height_ratio = max_height as f64 / height as f64;
    let ratio = width_ratio.min(height_ratio);
    let fitted_width = ((width as f64 * ratio).round() as u32).clamp(1, max_width);
    let fitted_height = ((height as f64 * ratio).round() as u32).clamp(1, max_height);
    (fitted_width, fitted_height)
}

fn scaled_dimension(source: u32, scale: Option<JpegScale>) -> u32 {
    match scale {
        Some(scale) => {
            let numerator = scale.numerator() as u64;
            let denominator = scale.denominator() as u64;
            (u64::from(source) * numerator).div_ceil(denominator).max(1) as u32
        }
        None => source,
    }
}

pub fn select_jpeg_scale(
    width: u32,
    height: u32,
    target_width: u32,
    target_height: u32,
) -> Option<JpegScale> {
    const REDUCED: [JpegScale; 7] = [
        JpegScale::Eighth,
        JpegScale::Quarter,
        JpegScale::ThreeEighths,
        JpegScale::Half,
        JpegScale::FiveEighths,
        JpegScale::ThreeQuarters,
        JpegScale::SevenEighths,
    ];
    REDUCED.into_iter().find(|&scale| {
        scaled_dimension(width, Some(scale)) >= target_width
            && scaled_dimension(height, Some(scale)) >= target_height
    })
}

fn checked_rgba_len(width: u32, height: u32) -> Option<usize> {
    usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(4)
}

fn orient_rgba(
    source: Vec<u8>,
    width: u32,
    height: u32,
    orientation: u32,
) -> Result<(Vec<u8>, u32, u32), i32> {
    if orientation <= 1 || orientation > 8 {
        return Ok((source, width, height));
    }
    let expected = checked_rgba_len(width, height).ok_or(STILL_CORE_ERROR_PIXEL_LIMIT)?;
    if source.len() != expected {
        return Err(STILL_CORE_ERROR_RESIZE_FAILED);
    }
    let swapped = (5..=8).contains(&orientation);
    let output_width = if swapped { height } else { width };
    let output_height = if swapped { width } else { height };
    let mut output = vec![0u8; expected];
    for y in 0..height {
        for x in 0..width {
            let (destination_x, destination_y) = match orientation {
                2 => (width - 1 - x, y),
                3 => (width - 1 - x, height - 1 - y),
                4 => (x, height - 1 - y),
                5 => (y, x),
                6 => (height - 1 - y, x),
                7 => (height - 1 - y, width - 1 - x),
                8 => (y, width - 1 - x),
                _ => (x, y),
            };
            let source_offset = ((y * width + x) * 4) as usize;
            let destination_offset = ((destination_y * output_width + destination_x) * 4) as usize;
            output[destination_offset..destination_offset + 4]
                .copy_from_slice(&source[source_offset..source_offset + 4]);
        }
    }
    Ok((output, output_width, output_height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_never_upscales_and_preserves_aspect_within_box() {
        assert_eq!(fit_dimensions(2400, 1600, 184, 140), (184, 123));
        assert_eq!(fit_dimensions(640, 480, 800, 800), (640, 480));
        assert_eq!(fit_dimensions(3062, 2400, 200, 400), (200, 157));
    }

    #[test]
    fn reduced_idct_picks_smallest_sufficient_scale() {
        assert_eq!(
            select_jpeg_scale(2400, 1600, 184, 123),
            Some(JpegScale::Eighth)
        );
        assert_eq!(
            select_jpeg_scale(2400, 1600, 700, 467),
            Some(JpegScale::ThreeEighths)
        );
        assert_eq!(select_jpeg_scale(2400, 1600, 2300, 1500), None);
    }

    #[test]
    fn orientation_six_rotates_clockwise_and_swaps_dimensions() {
        let source = vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 255];
        let (output, width, height) = orient_rgba(source, 2, 2, 6).unwrap();
        assert_eq!((width, height), (2, 2));
        // top-left -> top-right, top-right -> bottom-right, etc.
        assert_eq!(output[0], 3);
        assert_eq!(output[4], 1);
        assert_eq!(output[8], 4);
        assert_eq!(output[12], 2);
    }

    fn lossless_webp_fixture(width: u32, height: u32, with_alpha: bool) -> (Vec<u8>, Vec<u8>) {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[
                    (x * 255 / (width - 1)) as u8,
                    (y * 255 / (height - 1)) as u8,
                    ((x + y) * 3) as u8,
                    if !with_alpha {
                        255
                    } else if x == 0 {
                        0
                    } else if x == 1 {
                        128
                    } else {
                        255
                    },
                ]);
            }
        }
        let encoded = webpx::Encoder::new_rgba(&rgba, width, height)
            .lossless(true)
            .encode(webpx::Unstoppable)
            .expect("encode lossless WebP fixture");
        (rgba, encoded)
    }

    #[test]
    fn webp_scale_decoder_preserves_lossless_rgba_when_target_needs_no_resize() {
        let (source, encoded) = lossless_webp_fixture(64, 48, false);
        let decoded = decode_webp_rgba(
            &encoded,
            64,
            48,
            64,
            48,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        assert_eq!(decoded, source);
    }

    #[test]
    fn webp_scale_decoder_emits_rgba_at_requested_target_with_alpha() {
        let (_source, encoded) = lossless_webp_fixture(64, 48, true);
        let decoded = decode_webp_rgba(
            &encoded,
            64,
            48,
            32,
            24,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        assert_eq!(decoded.len(), 32 * 24 * 4);
        let alphas: Vec<u8> = decoded.chunks_exact(4).map(|pixel| pixel[3]).collect();
        assert!(alphas.iter().copied().min().unwrap() < 128);
        assert!(alphas.iter().any(|&alpha| alpha > 0 && alpha < 255));
        assert!(alphas.contains(&255));
    }

    #[test]
    fn webp_scale_decoder_maps_limits_cancel_and_corruption_to_existing_codes() {
        let (_source, encoded) = lossless_webp_fixture(64, 48, true);
        let limited = StillCoreRenderLimits {
            max_decoded_bytes: 1024,
            ..StillCoreRenderLimits::default()
        };
        assert_eq!(
            decode_webp_rgba(&encoded, 64, 48, 32, 24, limited, None),
            Err(STILL_CORE_ERROR_PIXEL_LIMIT)
        );
        let cancelled = Arc::new(AtomicBool::new(true));
        assert_eq!(
            decode_webp_rgba(
                &encoded,
                64,
                48,
                32,
                24,
                StillCoreRenderLimits::default(),
                Some(&cancelled),
            ),
            Err(STILL_CORE_ERROR_CANCELLED)
        );
        assert_eq!(
            decode_webp_rgba(
                b"not a webp",
                64,
                48,
                32,
                24,
                StillCoreRenderLimits::default(),
                None,
            ),
            Err(STILL_CORE_ERROR_DECODE_FAILED)
        );
    }

    #[test]
    fn gif_indexed_area_filter_preserves_binary_alpha_without_color_bleed() {
        let mut palette = [[0u8; 3]; 256];
        // 透明索引即使带洋红调色板值，也不得污染相邻红色或蓝色像素。
        palette[0] = [255, 0, 255];
        palette[1] = [255, 0, 0];
        palette[2] = [0, 0, 255];
        let indices = [
            0, 1, 0, 0, // row 0: 左格半红，右格全透明
            0, 1, 0, 0, // row 1
            0, 2, 0, 0, // row 2: 左格半蓝，右格全透明
            0, 2, 0, 0, // row 3
        ];
        let rgba = resize_gif_indexed(&indices, 4, 4, 2, 2, &palette, 3, Some(0), None).unwrap();
        assert_eq!(rgba.len(), 2 * 2 * 4);
        assert_eq!(&rgba[0..4], &[255, 0, 0, 128]);
        assert_eq!(&rgba[4..8], &[0, 0, 0, 0]);
        assert_eq!(&rgba[8..12], &[0, 0, 255, 128]);
        assert_eq!(&rgba[12..16], &[0, 0, 0, 0]);
    }

    #[test]
    #[ignore = "manual Release profiling for GIF index decode versus area filtering"]
    fn profile_gif_indexed_stages() {
        use std::time::Instant;

        for relative in [
            "../../benchmark/fixtures/still_12MP_gif_ocean.gif",
            "../../benchmark/fixtures/still_24MP_gif_ocean.gif",
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
            let encoded = std::fs::read(path).unwrap();
            let decode_start = Instant::now();
            let mut options = gif::DecodeOptions::new();
            options.set_color_output(gif::ColorOutput::Indexed);
            let mut decoder = options.read_info(std::io::Cursor::new(&encoded)).unwrap();
            let (indices, width, height, transparent) = {
                let frame = decoder.read_next_frame().unwrap().unwrap();
                (
                    frame.buffer.to_vec(),
                    usize::from(frame.width),
                    usize::from(frame.height),
                    frame.transparent.map(usize::from),
                )
            };
            let palette = decoder.palette().unwrap();
            let mut colors = [[0u8; 3]; 256];
            for (index, color) in palette.chunks_exact(3).take(256).enumerate() {
                colors[index].copy_from_slice(color);
            }
            let decode_ms = decode_start.elapsed().as_secs_f64() * 1000.0;
            let resize_start = Instant::now();
            let target_width = if width == 4000 { 831 } else { 935 };
            let rgba = resize_gif_indexed(
                &indices,
                width,
                height,
                target_width,
                623,
                &colors,
                256,
                transparent,
                None,
            );
            assert_eq!(rgba.unwrap().len(), target_width * 623 * 4);
            let resize_ms = resize_start.elapsed().as_secs_f64() * 1000.0;
            eprintln!(
                "{width}x{height}: indexed_decode_ms={decode_ms:.2} area_resize_ms={resize_ms:.2}"
            );
        }
    }

    #[test]
    fn bmp_tiff_qoi_probe_decode_and_resize_through_image_rs() {
        use crate::image_info::{FORMAT_BMP, FORMAT_QOI, FORMAT_TIFF};
        let rgba = image::RgbaImage::from_raw(4, 4, [12u8, 34, 56, 255].repeat(16)).unwrap();
        for (format, expected) in [
            (image::ImageFormat::Bmp, FORMAT_BMP),
            (image::ImageFormat::Tiff, FORMAT_TIFF),
            (image::ImageFormat::Qoi, FORMAT_QOI),
        ] {
            let mut cursor = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(rgba.clone())
                .write_to(&mut cursor, format)
                .unwrap();
            let encoded = cursor.into_inner();
            let info = crate::image_info::probe_bytes(&encoded).unwrap();
            assert_eq!((info.width, info.height, info.format), (4, 4, expected));
            let pixels = decode_image_crate_rgba(
                &encoded,
                format,
                4,
                4,
                2,
                2,
                StillCoreRenderLimits::default(),
                None,
            )
            .unwrap();
            assert_eq!(pixels, [12u8, 34, 56, 255].repeat(4));
        }
    }

    const PROPHOTO_ICC: &[u8] = include_bytes!("../testdata/color/prophoto-gamma18-rel.icc");
    fn color_fixture_4x4() -> Vec<u8> {
        let colors = [
            [24u8, 156, 219, 255],
            [213, 44, 37, 128],
            [72, 81, 69, 0],
            [249, 235, 211, 37],
        ];
        colors
            .iter()
            .cycle()
            .take(16)
            .flat_map(|pixel| *pixel)
            .collect()
    }

    fn maximum_rgb_delta(left: &[u8], right: &[u8]) -> u8 {
        assert_eq!(left.len(), right.len());
        left.chunks_exact(4)
            .zip(right.chunks_exact(4))
            .flat_map(|(a, b)| (0..3).map(move |channel| a[channel].abs_diff(b[channel])))
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn png_icc_is_applied_to_pixels_and_alpha_is_unchanged() {
        let fixture = color_fixture_4x4();
        let encode = |profile: Option<&[u8]>| {
            let mut info = png::Info::with_size(4, 4);
            info.color_type = png::ColorType::Rgba;
            info.bit_depth = png::BitDepth::Eight;
            info.icc_profile = profile.map(|bytes| std::borrow::Cow::Owned(bytes.to_vec()));
            let mut output = Vec::new();
            {
                let encoder = png::Encoder::with_info(&mut output, info).unwrap();
                let mut writer = encoder.write_header().unwrap();
                writer.write_image_data(&fixture).unwrap();
                writer.finish().unwrap();
            }
            output
        };
        let plain = encode(None);
        let embedded = encode(Some(PROPHOTO_ICC));
        let original =
            decode_png_rgba(&plain, 4, 4, 4, 4, StillCoreRenderLimits::default(), None).unwrap();
        let managed = decode_png_rgba(
            &embedded,
            4,
            4,
            4,
            4,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        assert_eq!(original, fixture);
        assert!(maximum_rgb_delta(&original, &managed) >= 3);
        assert_eq!(
            original.iter().skip(3).step_by(4).collect::<Vec<_>>(),
            managed.iter().skip(3).step_by(4).collect::<Vec<_>>()
        );

        // cICP 在 PNG 规范中优先于 iCCP；同时写入 ProPhoto ICC 与 sRGB
        // cICP 时必须得到原始 sRGB 像素，不能暗中改走 ICC。
        let mut precedence = encode(Some(PROPHOTO_ICC));
        // png 0.18 的编码器认识 cICP 字段但尚未写出该块，测试直接按 PNG
        // 三块结构（长度、类型、数据、CRC）插入标准 sRGB cICP。
        let cicp_data = [1u8, 13, 0, 1];
        let mut crc_input = Vec::from(*b"cICP");
        crc_input.extend_from_slice(&cicp_data);
        let mut crc = !0u32;
        for byte in crc_input {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)));
            }
        }
        crc = !crc;
        let mut chunk = Vec::new();
        chunk.extend_from_slice(&4u32.to_be_bytes());
        chunk.extend_from_slice(b"cICP");
        chunk.extend_from_slice(&cicp_data);
        chunk.extend_from_slice(&crc.to_be_bytes());
        precedence.splice(33..33, chunk);
        let cicp_first = decode_png_rgba(
            &precedence,
            4,
            4,
            4,
            4,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        assert_eq!(cicp_first, original);
    }

    fn jpeg_with_replaced_icc(encoded: &[u8], profile: &[u8]) -> Vec<u8> {
        assert!(encoded.starts_with(&[0xFF, 0xD8]));
        let chunk_size = 65_519usize;
        let count = profile.len().div_ceil(chunk_size);
        assert!((1..=255).contains(&count));
        let mut icc_segments = Vec::new();
        for (index, chunk) in profile.chunks(chunk_size).enumerate() {
            let payload_len = 14 + chunk.len();
            icc_segments.extend_from_slice(&[0xFF, 0xE2]);
            icc_segments.extend_from_slice(&((payload_len + 2) as u16).to_be_bytes());
            icc_segments.extend_from_slice(b"ICC_PROFILE\0");
            icc_segments.push(index as u8 + 1);
            icc_segments.push(count as u8);
            icc_segments.extend_from_slice(chunk);
        }

        let mut output = Vec::with_capacity(encoded.len() + icc_segments.len());
        output.extend_from_slice(&encoded[..2]);
        let mut position = 2usize;
        loop {
            assert_eq!(encoded[position], 0xFF);
            while encoded[position] == 0xFF {
                position += 1;
            }
            let marker = encoded[position];
            let marker_start = position - 1;
            if marker == 0xDA || marker == 0xD9 {
                output.extend_from_slice(&icc_segments);
                output.extend_from_slice(&encoded[marker_start..]);
                break;
            }
            let length = usize::from(u16::from_be_bytes(
                encoded[position + 1..position + 3].try_into().unwrap(),
            ));
            let end = position + 1 + length;
            let is_old_icc = marker == 0xE2
                && encoded
                    .get(position + 3..end)
                    .is_some_and(|payload| payload.starts_with(b"ICC_PROFILE\0"));
            if !is_old_icc {
                output.extend_from_slice(&encoded[marker_start..end]);
            }
            position = end;
        }
        output
    }

    #[test]
    fn jpeg_app2_icc_reaches_pixels_before_resize() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/photos/ocean.jpg");
        let encoded = std::fs::read(path).unwrap();
        let info = crate::image_info::probe_bytes(&encoded).unwrap();
        let profiled = jpeg_with_replaced_icc(&encoded, PROPHOTO_ICC);
        let plain = decode_jpeg_rgba(
            &encoded,
            info.width,
            info.height,
            96,
            64,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        let managed = decode_jpeg_rgba(
            &profiled,
            info.width,
            info.height,
            96,
            64,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        assert_eq!(plain.len(), 96 * 64 * 4);
        assert!(maximum_rgb_delta(&plain, &managed) >= 3);
        assert_eq!(
            plain.iter().skip(3).step_by(4).collect::<Vec<_>>(),
            managed.iter().skip(3).step_by(4).collect::<Vec<_>>()
        );
    }

    #[test]
    fn webp_and_tiff_embedded_icc_reach_pixels() {
        let fixture = color_fixture_4x4();
        let plain_webp = webpx::Encoder::new_rgba(&fixture, 4, 4)
            .lossless(true)
            .encode(webpx::Unstoppable)
            .unwrap();
        let profiled_webp = webpx::Encoder::new_rgba(&fixture, 4, 4)
            .lossless(true)
            .icc_profile(PROPHOTO_ICC)
            .encode(webpx::Unstoppable)
            .unwrap();
        assert!(color::webp_icc_profile(&profiled_webp).is_some());
        let plain = decode_webp_rgba(
            &plain_webp,
            4,
            4,
            4,
            4,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        let managed = decode_webp_rgba(
            &profiled_webp,
            4,
            4,
            4,
            4,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        assert!(
            plain
                .iter()
                .skip(3)
                .step_by(4)
                .eq(fixture.iter().skip(3).step_by(4))
        );
        assert!(maximum_rgb_delta(&plain, &managed) >= 3);
        assert_eq!(
            plain.iter().skip(3).step_by(4).collect::<Vec<_>>(),
            managed.iter().skip(3).step_by(4).collect::<Vec<_>>()
        );

        use image::ImageEncoder as _;
        let mut cursor = std::io::Cursor::new(Vec::new());
        let mut encoder = image::codecs::tiff::TiffEncoder::new(&mut cursor);
        encoder.set_icc_profile(PROPHOTO_ICC.to_vec()).unwrap();
        encoder
            .write_image(&fixture, 4, 4, image::ExtendedColorType::Rgba8)
            .unwrap();
        let encoded = cursor.into_inner();
        let managed = decode_image_crate_rgba(
            &encoded,
            image::ImageFormat::Tiff,
            4,
            4,
            4,
            4,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        assert!(maximum_rgb_delta(&fixture, &managed) >= 3);
        assert_eq!(
            fixture.iter().skip(3).step_by(4).collect::<Vec<_>>(),
            managed.iter().skip(3).step_by(4).collect::<Vec<_>>()
        );
    }

    fn psd_with_icc(profile: &[u8]) -> Vec<u8> {
        let fixture = color_fixture_4x4();
        let mut resource = Vec::new();
        resource.extend_from_slice(b"8BIM");
        resource.extend_from_slice(&1039u16.to_be_bytes());
        resource.extend_from_slice(&[3, b'i', b'c', b'c']);
        resource.extend_from_slice(&(profile.len() as u32).to_be_bytes());
        resource.extend_from_slice(profile);
        if profile.len() & 1 != 0 {
            resource.push(0);
        }

        let mut psd = Vec::new();
        psd.extend_from_slice(b"8BPS");
        psd.extend_from_slice(&1u16.to_be_bytes());
        psd.extend_from_slice(&[0u8; 6]);
        psd.extend_from_slice(&3u16.to_be_bytes());
        psd.extend_from_slice(&4u32.to_be_bytes());
        psd.extend_from_slice(&4u32.to_be_bytes());
        psd.extend_from_slice(&8u16.to_be_bytes());
        psd.extend_from_slice(&3u16.to_be_bytes());
        psd.extend_from_slice(&0u32.to_be_bytes());
        psd.extend_from_slice(&(resource.len() as u32).to_be_bytes());
        psd.extend_from_slice(&resource);
        psd.extend_from_slice(&0u32.to_be_bytes());
        psd.extend_from_slice(&0u16.to_be_bytes());
        for channel in 0..3 {
            for pixel in fixture.chunks_exact(4) {
                psd.push(pixel[channel]);
            }
        }
        psd
    }

    #[test]
    fn psd_resource_1039_icc_reaches_planar_composite_pixels() {
        let encoded = psd_with_icc(PROPHOTO_ICC);
        let managed =
            decode_psd_rgba(&encoded, 4, 4, 4, 4, StillCoreRenderLimits::default(), None).unwrap();
        let fixture = color_fixture_4x4();
        assert!(maximum_rgb_delta(&fixture, &managed) >= 3);
        assert!(managed.iter().skip(3).step_by(4).all(|&alpha| alpha == 255));
    }

    fn jp2_with_prophoto_icc() -> Vec<u8> {
        let mut encoded = include_bytes!("../testdata/sample.jp2").to_vec();
        // sample.jp2 的 jp2h 从 32 开始；内容从 40 开始，ihdr 占 22 B，
        // 因而枚举式 colr 位于 62..77。
        assert_eq!(&encoded[62..66], &[0, 0, 0, 15]);
        assert_eq!(&encoded[66..70], b"colr");
        let mut colr = Vec::with_capacity(11 + PROPHOTO_ICC.len());
        colr.extend_from_slice(&((11 + PROPHOTO_ICC.len()) as u32).to_be_bytes());
        colr.extend_from_slice(b"colr");
        colr.extend_from_slice(&[2, 0, 0]);
        colr.extend_from_slice(PROPHOTO_ICC);
        let new_jp2h_len = u32::from_be_bytes(encoded[32..36].try_into().unwrap()) - 15
            + u32::try_from(colr.len()).unwrap();
        encoded[32..36].copy_from_slice(&new_jp2h_len.to_be_bytes());
        encoded.splice(62..77, colr);
        encoded
    }

    #[test]
    fn jpeg2000_rgb_icc_is_not_left_as_untagged_srgb() {
        let plain = include_bytes!("../testdata/sample.jp2");
        let profiled = jp2_with_prophoto_icc();
        let original = decode_jpeg2000_rgba(
            plain,
            256,
            256,
            256,
            256,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        let managed = decode_jpeg2000_rgba(
            &profiled,
            256,
            256,
            256,
            256,
            StillCoreRenderLimits::default(),
            None,
        )
        .unwrap();
        assert!(maximum_rgb_delta(&original, &managed) >= 3);
        assert_eq!(
            original.iter().skip(3).step_by(4).collect::<Vec<_>>(),
            managed.iter().skip(3).step_by(4).collect::<Vec<_>>()
        );
    }
}

#[cfg(test)]
mod streaming_area_tests {
    use super::*;

    #[test]
    fn streaming_area_average_preserves_alpha_and_never_allocates_full_frame() {
        let mut resizer = StreamingAreaResizer::new(2, 1, 1, 1);
        resizer.push_row(&[255, 0, 0, 255, 0, 255, 0, 255]);
        assert_eq!(resizer.finish(), vec![128, 128, 0, 255]);

        let mut transparent = StreamingAreaResizer::new(2, 1, 1, 1);
        transparent.push_row(&[255, 0, 0, 255, 0, 0, 255, 0]);
        assert_eq!(transparent.finish(), vec![255, 0, 0, 128]);
    }

    #[test]
    fn non_interlaced_large_png_uses_streaming_area_preview() {
        let (width, height) = (64u32, 64u32);
        let source = [10u8, 20, 30, 255].repeat((width * height) as usize);
        let mut info = png::Info::with_size(width, height);
        info.color_type = png::ColorType::Rgba;
        info.bit_depth = png::BitDepth::Eight;
        let mut encoded = Vec::new();
        {
            let encoder = png::Encoder::with_info(&mut encoded, info).unwrap();
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&source).unwrap();
            writer.finish().unwrap();
        }
        let limits = StillCoreRenderLimits {
            max_compressed_bytes: 1024 * 1024,
            // The 64×64 RGBA frame is 16 KiB; the 1 KiB decoded budget forces
            // the row streaming path instead of a full-frame allocation.
            max_decoded_bytes: 1024,
            max_output_bytes: 64 * 1024,
        };
        let preview = decode_png_rgba(&encoded, width, height, 8, 8, limits, None).unwrap();
        assert_eq!(preview.len(), 8 * 8 * 4);
        assert!(
            preview
                .chunks_exact(4)
                .all(|pixel| pixel == [10, 20, 30, 255])
        );
    }

    #[test]
    fn huge_uncompressed_bmp_streams_from_disk_under_budgets() {
        let (width, height) = (64u32, 64u32);
        let row_stride = 64 * 3usize;
        let pixel_bytes = row_stride * height as usize;
        let file_size = 54 + pixel_bytes;
        let mut bmp = Vec::with_capacity(file_size);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
        bmp.extend_from_slice(&[0u8; 4]);
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&(width as i32).to_le_bytes());
        bmp.extend_from_slice(&(height as i32).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&24u16.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        bmp.extend_from_slice(&[0u8; 16]);
        for _ in 0..pixel_bytes / 3 {
            // BGR 30,20,10 -> RGBA 10,20,30,255
            bmp.extend_from_slice(&[30, 20, 10]);
        }
        let path =
            std::env::temp_dir().join(format!("still-core-bmp-stream-{}.bmp", std::process::id()));
        std::fs::write(&path, &bmp).unwrap();
        let limits = StillCoreRenderLimits {
            // Both the encoded file and the 16 KiB RGBA frame exceed budgets.
            max_compressed_bytes: 4096,
            max_decoded_bytes: 1024,
            max_output_bytes: 64 * 1024,
        };
        let rendered = render_fit_rgba_controlled(path.to_str().unwrap(), 8, 8, limits, None);
        let _ = std::fs::remove_file(&path);
        let rendered = rendered.unwrap();
        assert_eq!((rendered.width, rendered.height), (8, 8));
        assert_eq!(rendered.pixels.len(), 8 * 8 * 4);
        assert!(
            rendered
                .pixels
                .chunks_exact(4)
                .all(|pixel| pixel == [10, 20, 30, 255])
        );
    }

    #[test]
    fn huge_qoi_streams_chunks_into_small_preview() {
        let (width, height) = (64u32, 64u32);
        let mut encoded = b"qoif".to_vec();
        encoded.extend_from_slice(&width.to_be_bytes());
        encoded.extend_from_slice(&height.to_be_bytes());
        encoded.push(4);
        encoded.push(0);
        for _ in 0..(width * height) {
            encoded.push(0xFF);
            encoded.extend_from_slice(&[10, 20, 30, 255]);
        }
        encoded.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        let preview = decode_qoi_streaming(&encoded, width, height, 8, 8, None).unwrap();
        assert_eq!(preview.len(), 8 * 8 * 4);
        assert!(
            preview
                .chunks_exact(4)
                .all(|pixel| pixel == [10, 20, 30, 255])
        );
    }

    #[test]
    fn huge_uncompressed_psd_streams_planar_rows() {
        let (width, height) = (64u32, 64u32);
        let mut psd = Vec::new();
        psd.extend_from_slice(b"8BPS");
        psd.extend_from_slice(&1u16.to_be_bytes());
        psd.extend_from_slice(&[0u8; 6]);
        psd.extend_from_slice(&3u16.to_be_bytes());
        psd.extend_from_slice(&height.to_be_bytes());
        psd.extend_from_slice(&width.to_be_bytes());
        psd.extend_from_slice(&8u16.to_be_bytes());
        psd.extend_from_slice(&3u16.to_be_bytes());
        psd.extend_from_slice(&[0u8; 12]);
        psd.extend_from_slice(&0u16.to_be_bytes());
        psd.extend_from_slice(&[10u8; 64 * 64]);
        psd.extend_from_slice(&[20u8; 64 * 64]);
        psd.extend_from_slice(&[30u8; 64 * 64]);
        let limits = StillCoreRenderLimits {
            max_compressed_bytes: 1024 * 1024,
            max_decoded_bytes: 1024,
            max_output_bytes: 64 * 1024,
        };
        let preview = decode_psd_rgba(&psd, width, height, 8, 8, limits, None).unwrap();
        assert_eq!(preview.len(), 8 * 8 * 4);
        assert!(
            preview
                .chunks_exact(4)
                .all(|pixel| pixel == [10, 20, 30, 255])
        );
    }

    #[test]
    fn huge_rgb_tiff_streams_strips_into_small_preview() {
        use image::ImageEncoder as _;
        let (width, height) = (64u32, 64u32);
        let source = [10u8, 20, 30].repeat((width * height) as usize);
        let mut cursor = std::io::Cursor::new(Vec::new());
        let encoder = image::codecs::tiff::TiffEncoder::new(&mut cursor);
        encoder
            .write_image(&source, width, height, image::ExtendedColorType::Rgb8)
            .unwrap();
        let encoded = cursor.into_inner();
        let limits = StillCoreRenderLimits {
            max_compressed_bytes: 1024 * 1024,
            // Full RGBA is 16 KiB; the RGB strip (64×64×3 = 12 KiB) fits.
            max_decoded_bytes: 14_000,
            max_output_bytes: 64 * 1024,
        };
        let preview = decode_tiff_rgba(&encoded, width, height, 8, 8, limits, None).unwrap();
        assert_eq!(preview.len(), 8 * 8 * 4);
        assert!(
            preview
                .chunks_exact(4)
                .all(|pixel| pixel == [10, 20, 30, 255])
        );
    }

    fn synthetic_uncompressed_rgb_tiff(width: u32, height: u32, rows_per_strip: u32) -> Vec<u8> {
        fn push_entry(out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32) {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&value.to_le_bytes());
        }

        let entry_count = 10u16;
        let extra_start = 8 + 2 + usize::from(entry_count) * 12 + 4;
        let bits_offset = extra_start;
        let offsets_offset = bits_offset + 6;
        let strip_count = height.div_ceil(rows_per_strip);
        let counts_offset = offsets_offset + strip_count as usize * 4;
        let pixels_offset = counts_offset + strip_count as usize * 4;
        let offsets_field = if strip_count == 1 {
            pixels_offset as u32
        } else {
            offsets_offset as u32
        };
        let counts_field = if strip_count == 1 {
            rows_per_strip * width * 3
        } else {
            counts_offset as u32
        };

        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&entry_count.to_le_bytes());
        push_entry(&mut tiff, 256, 4, 1, width);
        push_entry(&mut tiff, 257, 4, 1, height);
        push_entry(&mut tiff, 258, 3, 3, bits_offset as u32);
        push_entry(&mut tiff, 259, 3, 1, 1);
        push_entry(&mut tiff, 262, 3, 1, 2);
        push_entry(&mut tiff, 273, 4, strip_count, offsets_field);
        push_entry(&mut tiff, 277, 3, 1, 3);
        push_entry(&mut tiff, 278, 4, 1, rows_per_strip);
        push_entry(&mut tiff, 279, 4, strip_count, counts_field);
        push_entry(&mut tiff, 284, 3, 1, 1);
        tiff.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(tiff.len(), bits_offset);
        for bits in [8u16; 3] {
            tiff.extend_from_slice(&bits.to_le_bytes());
        }

        for strip in 0..strip_count {
            let row_start = strip * rows_per_strip;
            let offset = pixels_offset + row_start as usize * width as usize * 3;
            tiff.extend_from_slice(&(offset as u32).to_le_bytes());
        }
        for strip in 0..strip_count {
            let row_start = strip * rows_per_strip;
            let rows = rows_per_strip.min(height - row_start);
            tiff.extend_from_slice(&(rows * width * 3).to_le_bytes());
        }
        assert_eq!(tiff.len(), pixels_offset);
        for y in 0..height {
            for _ in 0..width {
                tiff.extend_from_slice(&[(y * 4) as u8, 60, 110]);
            }
        }
        tiff
    }

    #[test]
    fn oversize_uncompressed_tiff_files_stream_both_strip_layouts_without_loss() {
        for (case, rows_per_strip) in [1u32, 64].into_iter().enumerate() {
            let encoded = synthetic_uncompressed_rgb_tiff(64, 64, rows_per_strip);
            let path = std::env::temp_dir().join(format!(
                "still-core-native-tiff-{}-{case}.tif",
                std::process::id()
            ));
            std::fs::write(&path, &encoded).unwrap();
            let limits = StillCoreRenderLimits {
                // Both the 12.6 KiB file and the 16 KiB RGBA frame exceed
                // these budgets; row streaming must still produce the true
                // area-averaged preview from every original row.
                max_compressed_bytes: 1024,
                max_decoded_bytes: 1024,
                max_output_bytes: 64 * 1024,
            };
            let rendered = render_fit_rgba_controlled(path.to_str().unwrap(), 8, 8, limits, None);
            let _ = std::fs::remove_file(&path);
            let rendered = rendered.unwrap();
            assert_eq!((rendered.width, rendered.height), (8, 8));
            for y in 0..8usize {
                for x in 0..8usize {
                    let offset = (y * 8 + x) * 4;
                    assert_eq!(
                        &rendered.pixels[offset..offset + 4],
                        &[(14 + y * 32) as u8, 60, 110, 255],
                        "rows_per_strip={rows_per_strip} pixel=({x},{y})"
                    );
                }
            }
        }
    }

    #[test]
    fn native_detail_limits_grow_beyond_baseline_for_giant_scans() {
        let baseline = detail_render_limits(1_000, 100);
        assert_eq!(
            baseline.max_decoded_bytes,
            STILL_CORE_DETAIL_MAX_DECODED_BYTES
        );
        for (width, height, source_bytes) in [
            (22_000u32, 22_000u32, 1_452_176_210u64),
            (132_778, 5_000, 1_991_688_628),
        ] {
            let required = checked_rgba_len(width, height).unwrap();
            assert!(required > STILL_CORE_DETAIL_MAX_DECODED_BYTES);
            let limits = detail_render_limits(required, source_bytes);
            assert_eq!(limits.max_decoded_bytes, required);
            assert_eq!(limits.max_output_bytes, required);
            assert_eq!(limits.max_compressed_bytes, source_bytes);
        }
    }

    #[test]
    fn jpeg_options_accept_the_full_16bit_dimension_range() {
        for scale in [None, Some(JpegScale::Eighth)] {
            let options = jpeg_decoder_options(scale);
            assert_eq!(options.max_width(), usize::from(u16::MAX));
            assert_eq!(options.max_height(), usize::from(u16::MAX));
        }
    }

    #[test]
    fn pure_rust_large_jpeg_path_handles_scaled_preview_and_native_frame() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/photos/ocean.jpg");
        let path = path.to_str().unwrap();
        let probed = crate::image_info::probe_path(path).unwrap();
        let limits = StillCoreRenderLimits::default();

        let preview_geometry = path_fit_geometry(&probed, 240, 160);
        let preview = decode_jpeg_turbo_rust(path, &preview_geometry, limits, None)
            .unwrap()
            .expect("libjpeg-turbo-rs DCT-scaled preview");
        assert_eq!(preview.len(), 240 * 160 * 4);

        let native_geometry = path_fit_geometry(&probed, 2400, 1600);
        let native = decode_jpeg_turbo_rust(path, &native_geometry, limits, None)
            .unwrap()
            .expect("libjpeg-turbo-rs native frame");
        assert_eq!(native.len(), 2400 * 1600 * 4);
        assert!(
            native
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }
}
