//! STILL Rust 核心的 R0 边界。
//!
//! 本阶段只提供版本握手与能力查询，不接管现有 Dart/Flutter 解码路径。
//! 后续模块只能通过版本化的扁平 C ABI 暴露给 Dart FFI。

mod color;
mod export;
mod hdr;
mod image_info;
mod job;
mod metadata;
mod motion_photo;
mod palette;
mod raster;

use std::ffi::c_uint;
use std::os::raw::c_char;

pub use export::{encode_export_rgba, StillCoreExportFormat, StillCoreExportOptions};
pub use metadata::{
    StillCoreColorFacts, COLOR_FLAG_CICP, COLOR_FLAG_DIRECT_SRGB_SAFE, COLOR_FLAG_ICC_DESCRIPTION,
    COLOR_FLAG_ICC_VALID, MAX_COLOR_PROFILE_BYTES,
};
pub use motion_photo::{
    extract_motion_photo_video, probe_motion_photo_path, MotionPhotoFacts, MotionPhotoKind,
    MAX_MOTION_PHOTO_PROBE_BYTES,
};
// Read-only EXIF facts already parsed by this crate; the GPUI presentation
// consumes the same Rust implementation instead of duplicating a parser.
pub use metadata::{read_exif_path, StillCoreExifFacts};
pub use palette::{extract_rgba, STILL_CORE_PALETTE_COLORS};

pub use image_info::{
    StillCoreImageInfo, StillCoreProbeError, FORMAT_AVIF, FORMAT_BMP, FORMAT_GIF, FORMAT_HEIF,
    FORMAT_JPEG, FORMAT_JPEG2000, FORMAT_JXL, FORMAT_OPENEXR, FORMAT_PNG, FORMAT_PSD, FORMAT_QOI,
    FORMAT_RADIANCE_HDR, FORMAT_RAW, FORMAT_SVG, FORMAT_TIFF, FORMAT_UNKNOWN, FORMAT_WEBP,
    IMAGE_FLAG_HAS_ALPHA, IMAGE_FLAG_ORIENTATION_VALID, STILL_COLOR_MODEL_BGRA,
    STILL_COLOR_MODEL_CMYK, STILL_COLOR_MODEL_GRAY, STILL_COLOR_MODEL_GRAY_ALPHA,
    STILL_COLOR_MODEL_INDEXED, STILL_COLOR_MODEL_RGB, STILL_COLOR_MODEL_RGBA,
    STILL_COLOR_MODEL_YUV_RGB,
};
pub use raster::{
    hdr_preview_headroom, render_hdr_preview_rgba16, still_core_raster_free,
    still_core_render_detail_rgba, still_core_render_fit_rgba, HdrPreviewRgba16, StillCoreRaster,
    StillCoreRenderLimits, DEFAULT_MAX_COMPRESSED_BYTES, DEFAULT_MAX_DECODED_BYTES,
    DEFAULT_MAX_OUTPUT_BYTES, STILL_CORE_DETAIL_MAX_DECODED_BYTES, STILL_CORE_ERROR_CANCELLED,
    STILL_CORE_ERROR_DECODE_FAILED, STILL_CORE_ERROR_PIXEL_LIMIT, STILL_CORE_ERROR_RESIZE_FAILED,
    STILL_CORE_PANIC_GUARDED,
};

/// 当前 C ABI 的主版本。破坏性字段或调用约定变化时必须递增。
pub const STILL_CORE_API_VERSION: u32 = 1;

/// 核心语义版本，由 Cargo 包版本生成数字供 Dart 侧展示。
pub const STILL_CORE_VERSION_MAJOR: u32 = 0;
pub const STILL_CORE_VERSION_MINOR: u32 = 16;
pub const STILL_CORE_VERSION_PATCH: u32 = 0;

/// 能力位：Rust 可直接探测常见图片头部并返回显示方向。
pub const STILL_CORE_CAPABILITY_BASIC_IMAGE_PROBE: u64 = 1 << 0;
/// 能力位：JPEG 按目标框 reduced-IDCT 解码、SIMD 缩放并输出方向校正 RGBA。
pub const STILL_CORE_CAPABILITY_JPEG_FIT_RGBA: u64 = 1 << 1;
/// 能力位：后台 JPEG／PNG 作业句柄、协作取消、非阻塞轮询与自定义预算。
pub const STILL_CORE_CAPABILITY_ASYNC_FIT_RGBA: u64 = 1 << 2;
/// 能力位：WebP 静态／透明首帧解码、后台作业与目标框缩放。
pub const STILL_CORE_CAPABILITY_WEBP_FIT_RGBA: u64 = 1 << 3;
/// 能力位：GIF 静态首帧 RGBA、后台作业与目标框缩放。
pub const STILL_CORE_CAPABILITY_GIF_FIRST_FRAME: u64 = 1 << 4;
/// 能力位：AVIF／HEIC／JPEG XL／PSD／SVG／相机 RAW 的探测与目标框 RGBA 解码。
pub const STILL_CORE_CAPABILITY_EXTENDED_FORMATS: u64 = 1 << 5;
/// 能力位：JPEG 2000（JP2 容器与 J2K 原始码流）的探测与目标框 RGBA 解码。
pub const STILL_CORE_CAPABILITY_JPEG2000: u64 = 1 << 6;
/// 能力位：在缩放前按嵌入 ICC／PNG cICP 将来源颜色真实映射到显示 sRGB。
pub const STILL_CORE_CAPABILITY_COLOR_MANAGEMENT: u64 = 1 << 7;
/// 能力位：按原始显示尺寸解码高位查看细节源，不把大图先缩小成代理。
pub const STILL_CORE_CAPABILITY_FULL_RES_DETAIL: u64 = 1 << 8;
/// 能力位：纯 Rust 识别 Motion Photo / Live Photo 容器并无损提取内嵌视频。
pub const STILL_CORE_CAPABILITY_MOTION_PHOTO: u64 = 1 << 9;
/// 能力位：HDR 增益图合成／PQ HLG 映射与 Radiance、OpenEXR 浮点解码后色调映射到 SDR。
pub const STILL_CORE_CAPABILITY_HDR_TO_SDR: u64 = 1 << 10;

/// 当前已经启用并经过本地验证的能力集合。
pub const STILL_CORE_CAPABILITIES: u64 = STILL_CORE_CAPABILITY_BASIC_IMAGE_PROBE
    | STILL_CORE_CAPABILITY_JPEG_FIT_RGBA
    | STILL_CORE_CAPABILITY_ASYNC_FIT_RGBA
    | STILL_CORE_CAPABILITY_WEBP_FIT_RGBA
    | STILL_CORE_CAPABILITY_GIF_FIRST_FRAME
    | STILL_CORE_CAPABILITY_EXTENDED_FORMATS
    | STILL_CORE_CAPABILITY_JPEG2000
    | STILL_CORE_CAPABILITY_COLOR_MANAGEMENT
    | STILL_CORE_CAPABILITY_FULL_RES_DETAIL
    | STILL_CORE_CAPABILITY_MOTION_PHOTO
    | STILL_CORE_CAPABILITY_HDR_TO_SDR;

pub const STILL_CORE_OK: i32 = 0;
pub const STILL_CORE_ERROR_NULL_POINTER: i32 = -1;

/// 读取文件头部并返回基础图片事实。此函数只读路径与头部，不把整张图
/// 复制进核心或返回给 Dart。
///
/// # Safety
/// path_utf8 必须是 NUL 结尾的 UTF-8 C 字符串；out 必须指向可写的
/// StillCoreImageInfo。返回后不会保留任何调用方指针。
#[no_mangle]
pub unsafe extern "C" fn still_core_probe_path(
    path_utf8: *const c_char,
    out: *mut StillCoreImageInfo,
) -> i32 {
    if path_utf8.is_null() || out.is_null() {
        return STILL_CORE_ERROR_NULL_POINTER;
    }
    let Ok(text) = std::ffi::CStr::from_ptr(path_utf8).to_str() else {
        return StillCoreProbeError::InvalidData.code();
    };
    match image_info::probe_path(text) {
        Ok(info) => {
            out.write(info);
            STILL_CORE_OK
        }
        Err(error) => error.code(),
    }
}

/// 跨 FFI 的只读构建信息。保持 repr(C)，字段只允许在 ABI 主版本变化时
/// 删除或改变含义；新增信息应通过新函数或新结构体暴露。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StillCoreBuildInfo {
    pub api_version: u32,
    pub version_major: u32,
    pub version_minor: u32,
    pub version_patch: u32,
    pub capabilities: u64,
}

impl StillCoreBuildInfo {
    pub const fn current() -> Self {
        Self {
            api_version: STILL_CORE_API_VERSION,
            version_major: STILL_CORE_VERSION_MAJOR,
            version_minor: STILL_CORE_VERSION_MINOR,
            version_patch: STILL_CORE_VERSION_PATCH,
            capabilities: STILL_CORE_CAPABILITIES,
        }
    }
}

/// 最早可调用的握手函数：即使调用方尚不知道结构体布局，也能先确认 DLL
/// 属于兼容的 STILL 核心。
#[no_mangle]
pub extern "C" fn still_core_api_version() -> c_uint {
    STILL_CORE_API_VERSION
}

/// 将构建信息写入调用方提供的 C 结构体。
///
/// # Safety
/// out 必须指向由 Dart FFI 分配、至少可写一个 StillCoreBuildInfo 的有效内存。
#[no_mangle]
pub unsafe extern "C" fn still_core_build_info(out: *mut StillCoreBuildInfo) -> i32 {
    if out.is_null() {
        return STILL_CORE_ERROR_NULL_POINTER;
    }
    out.write(StillCoreBuildInfo::current());
    STILL_CORE_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r0_handshake_reports_the_current_boundary() {
        assert_eq!(still_core_api_version(), 1);
        let mut info = StillCoreBuildInfo {
            api_version: 0,
            version_major: 0,
            version_minor: 0,
            version_patch: 0,
            capabilities: u64::MAX,
        };
        let status = unsafe { still_core_build_info(&mut info) };
        assert_eq!(status, STILL_CORE_OK);
        assert_eq!(info, StillCoreBuildInfo::current());
        assert_eq!(info.capabilities, STILL_CORE_CAPABILITIES);
    }

    #[test]
    fn null_output_is_rejected_without_panicking() {
        let status = unsafe { still_core_build_info(std::ptr::null_mut()) };
        assert_eq!(status, STILL_CORE_ERROR_NULL_POINTER);
    }
}

#[cfg(test)]
mod expanded_format_tests;
