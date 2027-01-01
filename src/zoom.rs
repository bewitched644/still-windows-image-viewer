//! 放大查看用视口细节管线。
//!
//! 适配帧只服务于完整细节尚未就绪时的即时预览。默认 `zoom=1` 起，本模块从原始分辨率
//! 细节源取当前可见裁切，用 `fast_image_resize` 的 SIMD 双三次重采样为
//! 屏幕物理像素尺寸；GPUI 最终按 1:1 绘制的是一张视口纹理，不再把缩小的
//! 适配帧交给 GPU 拉大。视口使用 Mitchell 双三次重采样，保留完整细节，
//! 同时避免锐化型核在高反差皮肤／嘴唇边缘制造额外色度反差。

use crate::i18n::{tfmt, tr};
use std::ffi::CString;
use std::path::Path;
use std::sync::Arc;

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use gpui::RenderImage;
#[cfg(test)]
use still_core::STILL_CORE_DETAIL_MAX_DECODED_BYTES;
use still_core::{
    StillCoreRaster, still_core_raster_free, still_core_render_detail_rgba,
    still_core_render_fit_rgba,
};

use crate::model::PhotoSpec;
use crate::orientation::ViewOrientation;
use crate::wall::render_image_from_rgba;

const MAX_VIEW_TEXTURE: u32 = 16_384;
pub(super) const DETAIL_SOURCE_MISSING: &str = "源文件已移动或删除，当前保留预览";

/// Viewer magnification range shared by wheel, keys and the Dock slider.
pub(super) const MIN_ZOOM: f32 = 1.0;
pub(super) const MAX_ZOOM: f32 = 8.0;

/// The Dock slider uses a logarithmic scale so equal travel gives equal
/// magnification ratios: one third is 2x, two thirds is 4x, the end is 8x.
pub(super) fn zoom_slider_fraction(zoom: f32) -> f32 {
    let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    (zoom.ln() / MAX_ZOOM.ln()).clamp(0.0, 1.0)
}

pub(super) fn zoom_slider_value(fraction: f32) -> f32 {
    let fraction = fraction.clamp(0.0, 1.0);
    (MIN_ZOOM * (MAX_ZOOM / MIN_ZOOM).powf(fraction)).clamp(MIN_ZOOM, MAX_ZOOM)
}

pub(super) struct DetailRaster {
    pub(super) pixels: Vec<u8>,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// Decode a bounded viewport-sized proxy for the default 1× view. The still_core
/// fit path uses reduced DCT/streaming decoders where available, so a 96MP
/// image no longer needs a full-resolution RGBA frame just to fill a ~900px
/// stage. The returned raster is only used to render the physical viewport and
/// is released after `zoom_view_ready`.
pub(super) fn decode_default_raster(
    path: &Path,
    max_width: u32,
    max_height: u32,
) -> Result<Arc<DetailRaster>, String> {
    let path_text = path
        .to_str()
        .ok_or_else(|| tr("细节源路径包含无法编码为 UTF-8 的字符").to_owned())?;
    let path_c =
        CString::new(path_text.as_bytes()).map_err(|_| tr("细节源路径包含 NUL").to_owned())?;
    if !path.is_file() {
        return Err(tr(DETAIL_SOURCE_MISSING).to_owned());
    }
    let mut raster = StillCoreRaster {
        data: std::ptr::null_mut(),
        data_len: 0,
        width: 0,
        height: 0,
        stride: 0,
    };
    let status = unsafe {
        still_core_render_fit_rgba(
            path_c.as_ptr(),
            max_width.max(1),
            max_height.max(1),
            &mut raster,
        )
    };
    if status != 0 || raster.data.is_null() || raster.data_len == 0 {
        if status == -3 {
            return Err(tr(DETAIL_SOURCE_MISSING).to_owned());
        }
        return Err(tfmt(
            "默认视口代理解码失败：{status}",
            &[("status", &status)],
        ));
    }
    let expected = (raster.width as usize)
        .checked_mul(raster.height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if expected != Some(raster.data_len) {
        unsafe { still_core_raster_free(&mut raster) };
        return Err(tr("默认视口代理像素长度异常").to_owned());
    }
    let width = raster.width;
    let height = raster.height;
    let pixels = crate::wall::take_raster_pixels(&mut raster);
    unsafe { still_core_raster_free(&mut raster) };
    Ok(Arc::new(DetailRaster {
        pixels,
        width,
        height,
    }))
}

pub(super) struct ZoomView {
    pub(super) key: ZoomRenderKey,
    pub(super) image: Arc<RenderImage>,
}

/// 请求完全相同才复用纹理。使用位模式保存 f32，避免拖动的微小变化错误
/// 命中旧视口；DPI 与布局尺寸也参与 key，resize／最大化不会留下旧裁切。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ZoomRenderKey {
    pub(super) index: usize,
    stage_width_bits: u32,
    stage_height_bits: u32,
    zoom_bits: u32,
    pan_x_bits: u32,
    pan_y_bits: u32,
    output_width: u32,
    output_height: u32,
    orientation: ViewOrientation,
}

impl ZoomRenderKey {
    pub(super) fn new(
        index: usize,
        stage_width: f32,
        stage_height: f32,
        zoom: f32,
        pan_x: f32,
        pan_y: f32,
        dpi_scale: f32,
    ) -> Self {
        let dpi_scale = dpi_scale.max(0.5);
        let output_width = (stage_width.max(1.0) * dpi_scale)
            .round()
            .clamp(1.0, MAX_VIEW_TEXTURE as f32) as u32;
        let output_height = (stage_height.max(1.0) * dpi_scale)
            .round()
            .clamp(1.0, MAX_VIEW_TEXTURE as f32) as u32;
        Self {
            index,
            stage_width_bits: stage_width.max(1.0).to_bits(),
            stage_height_bits: stage_height.max(1.0).to_bits(),
            zoom_bits: zoom.to_bits(),
            pan_x_bits: pan_x.to_bits(),
            pan_y_bits: pan_y.to_bits(),
            output_width,
            output_height,
            orientation: ViewOrientation::default(),
        }
    }

    pub(super) fn with_orientation(mut self, orientation: ViewOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub(super) fn zoom(self) -> f32 {
        f32::from_bits(self.zoom_bits)
    }

    pub(super) fn output_width(self) -> u32 {
        self.output_width
    }

    pub(super) fn output_height(self) -> u32 {
        self.output_height
    }

    pub(super) fn pan_x(self) -> f32 {
        f32::from_bits(self.pan_x_bits)
    }

    pub(super) fn pan_y(self) -> f32 {
        f32::from_bits(self.pan_y_bits)
    }

    pub(super) fn orientation(self) -> ViewOrientation {
        self.orientation
    }
}

/// 首次进入放大时才解码细节源。它不进入启动首屏，不创建 GPUI 纹理，
/// 只保留一份当前照片的完整原像素 CPU RGBA 缓存供拖动时反复裁切。
pub(super) fn decode_detail_raster(
    path: &Path,
    spec: &PhotoSpec,
) -> Result<Arc<DetailRaster>, String> {
    let path_text = path
        .to_str()
        .ok_or_else(|| tr("细节源路径包含无法编码为 UTF-8 的字符").to_owned())?;
    let path_c = std::ffi::CString::new(path_text.as_bytes())
        .map_err(|_| tr("细节源路径包含 NUL").to_owned())?;
    let mut raster = StillCoreRaster {
        data: std::ptr::null_mut(),
        data_len: 0,
        width: 0,
        height: 0,
        stride: 0,
    };
    if !path.is_file() {
        return Err(tr(DETAIL_SOURCE_MISSING).to_owned());
    }
    let status = unsafe { still_core_render_detail_rgba(path_c.as_ptr(), &mut raster) };
    if status != 0 || raster.data.is_null() || raster.data_len == 0 {
        if status == -3 {
            return Err(tr(DETAIL_SOURCE_MISSING).to_owned());
        }
        return Err(tfmt(
            "完整原像素细节源解码失败：{status}（不会用降采样代理代替原图）",
            &[("status", &status)],
        ));
    }
    let expected = (raster.width as usize)
        .checked_mul(raster.height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if expected != Some(raster.data_len) {
        unsafe { still_core_raster_free(&mut raster) };
        return Err(tr("细节源像素长度异常").to_owned());
    }
    let width = raster.width;
    let height = raster.height;
    let pixels = crate::wall::take_raster_pixels(&mut raster);
    unsafe { still_core_raster_free(&mut raster) };
    if (width, height) != (spec.width, spec.height) {
        return Err(tfmt(
            "细节源不是完整原像素：得到 {width}×{height}，应为 {}×{}；拒绝使用缩小的代理",
            &[
                ("width", &width),
                ("height", &height),
                ("", &spec.width),
                ("", &spec.height),
            ],
        ));
    }
    Ok(Arc::new(DetailRaster {
        pixels,
        width,
        height,
    }))
}

/// 把 zoomed 图像在舞台内的位移反推回源图浮点裁切。裁切允许亚像素，
/// 因而高刷新拖动不会为了整数坐标产生跳格；最终边界仍钳制在源图内。
#[cfg(test)]
pub(super) fn source_crop(
    key: ZoomRenderKey,
    source_width: u32,
    source_height: u32,
) -> (f64, f64, f64, f64) {
    source_crop_values(
        key.zoom(),
        f32::from_bits(key.stage_width_bits),
        f32::from_bits(key.stage_height_bits),
        key.pan_x(),
        key.pan_y(),
        source_width,
        source_height,
    )
}

#[allow(clippy::too_many_arguments)]
fn source_crop_values(
    zoom: f32,
    stage_width: f32,
    stage_height: f32,
    pan_x: f32,
    pan_y: f32,
    source_width: u32,
    source_height: u32,
) -> (f64, f64, f64, f64) {
    let zoom = f64::from(zoom).max(1.0);
    let stage_width = f64::from(stage_width).max(1.0);
    let stage_height = f64::from(stage_height).max(1.0);
    let pan_x = f64::from(pan_x);
    let pan_y = f64::from(pan_y);
    let source_width_f = f64::from(source_width.max(1));
    let source_height_f = f64::from(source_height.max(1));
    let crop_width = (source_width_f / zoom).clamp(1.0, source_width_f);
    let crop_height = (source_height_f / zoom).clamp(1.0, source_height_f);
    let visible_left = (stage_width * zoom - stage_width) * 0.5 - pan_x;
    let visible_top = (stage_height * zoom - stage_height) * 0.5 - pan_y;
    let left = (visible_left / (stage_width * zoom) * source_width_f)
        .clamp(0.0, source_width_f - crop_width);
    let top = (visible_top / (stage_height * zoom) * source_height_f)
        .clamp(0.0, source_height_f - crop_height);
    (left, top, crop_width, crop_height)
}

/// 只产出当前视口的物理像素 RGBA。浮点 CropBox 让 fast_image_resize 在
/// 一次 SIMD 卷积中完成裁切＋Mitchell，不先复制整块裁切，也不放大中间帧。
pub(super) fn render_viewport(
    source: &DetailRaster,
    key: ZoomRenderKey,
) -> Result<Vec<u8>, String> {
    let orientation = key.orientation();
    let stage_width = f32::from_bits(key.stage_width_bits);
    let stage_height = f32::from_bits(key.stage_height_bits);
    let (virtual_stage_width, virtual_stage_height) = if orientation.swaps_axes() {
        (stage_height, stage_width)
    } else {
        (stage_width, stage_height)
    };
    let (virtual_pan_x, virtual_pan_y) =
        orientation.inverse_display_vector(key.pan_x(), key.pan_y());
    let (left, top, width, height) = source_crop_values(
        key.zoom(),
        virtual_stage_width,
        virtual_stage_height,
        virtual_pan_x,
        virtual_pan_y,
        source.width,
        source.height,
    );
    let source_view = ImageRef::new(
        source.width,
        source.height,
        source.pixels.as_slice(),
        PixelType::U8x4,
    )
    .map_err(|error| tfmt("细节源视图无效：{error}", &[("error", &error)]))?;
    let (virtual_output_width, virtual_output_height) = if orientation.swaps_axes() {
        (key.output_height(), key.output_width())
    } else {
        (key.output_width(), key.output_height())
    };
    let mut destination = Image::new(virtual_output_width, virtual_output_height, PixelType::U8x4);
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Mitchell))
        .crop(left, top, width, height)
        .use_alpha(true);
    let mut resizer = Resizer::new();
    resizer
        .resize(&source_view, &mut destination, &options)
        .map_err(|error| tfmt("视口 Mitchell 重采样失败：{error}", &[("error", &error)]))?;
    let pixels = destination.into_vec();
    let (pixels, output_width, output_height) =
        orientation.transform_rgba(pixels, virtual_output_width, virtual_output_height)?;
    if (output_width, output_height) != (key.output_width(), key.output_height()) {
        return Err(tr("查看方向输出尺寸不一致").to_owned());
    }
    Ok(pixels)
}

pub(super) fn viewport_render_image(pixels: Vec<u8>, width: u32, height: u32) -> Arc<RenderImage> {
    render_image_from_rgba(width as usize, height as usize, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_tracks_zoom_centre_and_pan_edges() {
        let centre = ZoomRenderKey::new(0, 400.0, 300.0, 2.0, 0.0, 0.0, 1.0);
        assert_eq!(source_crop(centre, 800, 600), (200.0, 150.0, 400.0, 300.0));

        let right_bottom = ZoomRenderKey::new(0, 400.0, 300.0, 2.0, 200.0, 150.0, 1.0);
        assert_eq!(
            source_crop(right_bottom, 800, 600),
            (0.0, 0.0, 400.0, 300.0)
        );

        let left_top = ZoomRenderKey::new(0, 400.0, 300.0, 2.0, -200.0, -150.0, 1.0);
        assert_eq!(
            source_crop(left_top, 800, 600),
            (400.0, 300.0, 400.0, 300.0)
        );
    }

    #[test]
    fn native_resolution_viewport_preserves_single_pixel_detail() {
        let (width, height) = (1600u32, 1200u32);
        let mut source = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let light = (x + y) & 1 == 0;
                source.extend_from_slice(if light {
                    &[245, 238, 226, 255]
                } else {
                    &[20, 34, 42, 255]
                });
            }
        }
        let detail = DetailRaster {
            pixels: source,
            width,
            height,
        };
        // 4× 放大后可见源裁切为 400×300，与输出物理像素一一对应。旧管线
        // 会先缩成 400×300 适配帧再拉大，单像素棋盘格会消失成灰块。
        let key = ZoomRenderKey::new(0, 400.0, 300.0, 4.0, 0.0, 0.0, 1.0);
        let rendered = render_viewport(&detail, key).unwrap();
        assert_eq!(rendered.len(), 400 * 300 * 4);
        for y in 0..300usize {
            let source_offset = ((y + 450) * 1600 + 600) * 4;
            let expected = &detail.pixels[source_offset..source_offset + 400 * 4];
            let actual = &rendered[y * 400 * 4..(y + 1) * 400 * 4];
            assert_eq!(actual, expected, "row {y} lost native detail");
        }
    }

    #[test]
    fn detail_budget_covers_a_200mp_rgba_raster_without_downsampling() {
        let rgba_bytes = 200_000_000u64 * 4;
        assert!(rgba_bytes <= STILL_CORE_DETAIL_MAX_DECODED_BYTES as u64);
    }

    #[test]
    fn missing_detail_source_is_reported_as_removed_without_raw_core_code() {
        let missing = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/definitely-missing-still-detail-source.jpg");
        let error = decode_detail_raster(&missing, &crate::model::PHOTOS[0])
            .err()
            .expect("missing source must not decode");
        assert_eq!(error, DETAIL_SOURCE_MISSING);
        assert!(!error.contains("-3"));
    }

    #[test]
    fn dock_zoom_slider_maps_equal_travel_to_equal_ratios() {
        assert!((zoom_slider_fraction(1.0) - 0.0).abs() < 0.0001);
        assert!((zoom_slider_fraction(2.0) - 1.0 / 3.0).abs() < 0.0001);
        assert!((zoom_slider_fraction(4.0) - 2.0 / 3.0).abs() < 0.0001);
        assert!((zoom_slider_fraction(8.0) - 1.0).abs() < 0.0001);
        assert!((zoom_slider_value(1.0 / 3.0) - 2.0).abs() < 0.0001);
        assert!((zoom_slider_value(2.0 / 3.0) - 4.0).abs() < 0.0001);
        assert_eq!(zoom_slider_value(0.0), MIN_ZOOM);
        assert_eq!(zoom_slider_value(1.0), MAX_ZOOM);
        assert_eq!(zoom_slider_value(-2.0), MIN_ZOOM);
        assert_eq!(zoom_slider_value(12.0), MAX_ZOOM);
    }
}
