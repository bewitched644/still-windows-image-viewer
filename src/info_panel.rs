//! Exhibition-only optical glass information card.
//!
//! The right rail is deliberately quiet: one frosted dark card with real
//! hairlines, warm ivory type, a restrained warm aperture ring and one soft
//! gold location mark. The lower “continue viewing” mock card is intentionally
//! omitted.

use crate::i18n::{tfmt, tr};
use std::sync::{Arc, OnceLock};

use gpui::{AnyElement, Context, FontWeight, RenderImage, div, img, prelude::*, px, rgb, rgba};

use super::controls::{EXHIBITION_ACCENT, EXHIBITION_INK, TITLEBAR_CONTROL_HOVER_FILL};
use super::model::PhotoSpec;
use super::{StillApp, render_image_from_rgba};
use crate::theme::{BRIGHT_IVORY, WARM_IVORY, with_alpha};
use still_core::{MotionPhotoFacts, StillCoreExifFacts};

pub(super) const CARD_W: f32 = 316.0;
pub(super) const CARD_H: f32 = 347.0;
pub(super) const HIST_GAP: f32 = 14.0;
pub(super) const HIST_H: f32 = 124.0;
const OPEN_GAP: f32 = 14.0;
const OPEN_H: f32 = 48.0;
const OUTER_H: f32 = CARD_H + HIST_GAP + HIST_H + OPEN_GAP + OPEN_H;
/// Original exhibition info column is 306px wide; keep that centre unchanged
/// and let the new 316px glass card grow 5px on each side around it.
pub(super) const ORIGINAL_INFO_COLUMN_W: f32 = 306.0;
const CARD_RADIUS: f32 = 28.0;
const CARD_PAD_X: f32 = 25.0;

const INK_84: u32 = with_alpha(EXHIBITION_INK, 0xd6);
const INK_62: u32 = with_alpha(EXHIBITION_INK, 0x9e);
const INK_48: u32 = with_alpha(EXHIBITION_INK, 0x7a);
const INK_45: u32 = with_alpha(EXHIBITION_INK, 0x73);
const INK_36: u32 = with_alpha(EXHIBITION_INK, 0x5c);
const VALUE_84: u32 = with_alpha(EXHIBITION_INK, 0xd6);
const GLASS: u32 = 0x0d141870;
/// The information card is intentionally airier than the action/control
/// surfaces so the live photo-derived wall colour remains visible through it.
const CARD_GLASS: u32 = 0x0d141838;
const HAIRLINE_BORDER: u32 = 0xffffff21;
const HAIRLINE_DIVIDER: u32 = 0xffffff18;

struct OpticalArt {
    aperture: Arc<RenderImage>,
    pin: Arc<RenderImage>,
}

/// View model for the card. Every string comes from the selected PhotoSpec,
/// its still_core file facts, or real container EXIF. There is no fixed sample
/// camera/location copy in the rendered path.
#[derive(Debug, PartialEq)]
struct CardContent {
    hero_value: String,
    hero_unit: &'static str,
    badge: String,
    labels: [&'static str; 4],
    values: [String; 4],
    place: String,
    time: Option<String>,
}

fn ratio(num: u32, den: u32) -> Option<f64> {
    (num > 0 && den > 0).then(|| num as f64 / den as f64)
}

fn format_focal(num: u32, den: u32) -> Option<String> {
    let value = ratio(num, den)?;
    Some(if (value - value.round()).abs() < 0.05 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    })
}

fn format_aperture(num: u32, den: u32) -> Option<String> {
    let value = ratio(num, den)?;
    Some(format!("f/{value:.1}"))
}

fn format_exposure(num: u32, den: u32) -> Option<String> {
    let value = ratio(num, den)?;
    if value >= 1.0 {
        return Some(if (value - value.round()).abs() < 0.05 {
            format!("{value:.0} s")
        } else {
            format!("{value:.1} s")
        });
    }
    let reciprocal = den as f64 / num as f64;
    if (reciprocal - reciprocal.round()).abs() < 0.05 {
        Some(format!("1/{} s", reciprocal.round() as u32))
    } else {
        Some(format!("{value:.2} s"))
    }
}

fn exif_time(facts: Option<StillCoreExifFacts>) -> Option<String> {
    let bytes = facts?.date_time_original;
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    if text.starts_with("0000:00:00") {
        return None;
    }
    let time = text.split_whitespace().nth(1)?;
    (time.len() >= 5).then(|| time[..5].to_owned())
}

fn card_content(spec: &PhotoSpec, facts: Option<StillCoreExifFacts>) -> CardContent {
    let info = spec.info();
    let focal = facts.and_then(|f| format_focal(f.focal_num, f.focal_den));
    let aperture = facts.and_then(|f| format_aperture(f.fnumber_num, f.fnumber_den));
    let shutter = facts.and_then(|f| format_exposure(f.exposure_num, f.exposure_den));
    let iso = facts.map(|f| f.iso).filter(|&iso| iso > 0);
    let has_exif_params =
        focal.is_some() || aperture.is_some() || shutter.is_some() || iso.is_some();
    let dimensions = format!("{} × {}", spec.width, spec.height);
    let file_fact = format!("{} · {}", spec.file, info.size);

    let (hero_value, hero_unit) = match focal {
        Some(value) => (value, "mm"),
        None => (info.megapixels.clone(), "MP"),
    };
    let badge = aperture.unwrap_or_else(|| spec.format.to_string());
    let (labels, values) = if has_exif_params {
        (
            [
                tr("快\u{200a}门"),
                tr("感\u{200a}光"),
                tr("画\u{200a}幅"),
                tr("文\u{200a}件"),
            ],
            [
                shutter.unwrap_or_else(|| "—".to_owned()),
                iso.map_or_else(|| "—".to_owned(), |iso| format!("ISO {iso}")),
                dimensions,
                file_fact,
            ],
        )
    } else {
        (
            [
                tr("尺\u{200a}寸"),
                tr("色\u{200a}彩"),
                tr("帧\u{200a}数"),
                tr("文\u{200a}件"),
            ],
            [
                dimensions,
                info.depth.clone(),
                info.frames.clone(),
                file_fact,
            ],
        )
    };

    let (place, time) = if spec.location == "LOCAL IMAGE" {
        (tr("位置未记录").to_owned(), exif_time(facts))
    } else if let Some((place, time)) = spec.location.split_once(" · ") {
        (place.to_owned(), Some(time.to_owned()))
    } else {
        (spec.location.to_string(), exif_time(facts))
    };
    CardContent {
        hero_value,
        hero_unit,
        badge,
        labels,
        values,
        place,
        time: exif_time(facts).or(time),
    }
}

#[derive(Debug, PartialEq)]
struct RawDetailsContent {
    file_name: String,
    camera: String,
    sections: Vec<(&'static str, Vec<(&'static str, String)>)>,
}

#[derive(Debug, PartialEq)]
struct MotionDetailsContent {
    subtitle: String,
    badge: String,
    sections: Vec<(&'static str, Vec<(&'static str, String)>)>,
}

fn grouped_decimal(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn motion_byte_count(bytes: u64) -> String {
    let exact = format!("{} B", grouped_decimal(bytes));
    if bytes < 1024 {
        exact
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB · {exact}", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB · {exact}", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!(
            "{:.2} GB · {exact}",
            bytes as f64 / (1024.0 * 1024.0 * 1024.0)
        )
    }
}

fn motion_duration(duration_ms: Option<u64>) -> String {
    match duration_ms {
        Some(ms) if ms < 60_000 => format!("{:.3} s", ms as f64 / 1000.0),
        Some(ms) => {
            let total_seconds = ms / 1000;
            format!(
                "{}:{:02}.{:03}",
                total_seconds / 60,
                total_seconds % 60,
                ms % 1000
            )
        }
        None => "—".to_owned(),
    }
}

fn motion_timestamp_us(timestamp: Option<i64>) -> String {
    match timestamp {
        Some(us) if us >= 0 => format!("{:.3} s", us as f64 / 1_000_000.0),
        Some(us) => format!("{us} µs"),
        None => "—".to_owned(),
    }
}

fn motion_details_content(spec: &PhotoSpec, facts: &MotionPhotoFacts) -> MotionDetailsContent {
    let mut video_rows: Vec<(&'static str, String)> = vec![
        (tr("视频时长"), motion_duration(facts.video_duration_ms)),
        (
            tr("视频数据大小"),
            facts
                .video_length
                .map(motion_byte_count)
                .unwrap_or_else(|| "—".to_owned()),
        ),
    ];
    if let Some(offset) = facts.video_offset {
        video_rows.push((
            tr("文件内偏移"),
            format!("{} B · 0x{offset:X}", grouped_decimal(offset)),
        ));
    }
    if facts.presentation_timestamp_us.is_some() {
        video_rows.push((
            tr("封面时间点"),
            motion_timestamp_us(facts.presentation_timestamp_us),
        ));
    }
    if let Some(asset_id) = facts.asset_id.as_ref() {
        video_rows.push((tr("资产标识"), asset_id.clone()));
    }

    let mut sections = vec![
        (
            tr("动态照片"),
            vec![
                (tr("类型"), facts.kind.label().to_owned()),
                (tr("容器"), facts.container.to_owned()),
                (tr("规格"), facts.version_label.to_owned()),
                (tr("版本代码"), facts.version_code.unwrap_or("—").to_owned()),
                (tr("存储方式"), facts.storage.to_owned()),
                (tr("源文件大小"), motion_byte_count(facts.file_size)),
            ],
        ),
        (tr("动态视频"), video_rows),
    ];
    if let Some(paired) = facts.paired_video.as_ref() {
        sections.push((
            tr("关联文件"),
            vec![(tr("配对视频"), paired.display().to_string())],
        ));
    }
    MotionDetailsContent {
        subtitle: spec.file.to_string(),
        badge: facts.kind.label().to_owned(),
        sections,
    }
}

fn fixed_text(bytes: &[u8]) -> Option<String> {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    let text = String::from_utf8_lossy(&bytes[..end]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn camera_name(facts: Option<StillCoreExifFacts>) -> Option<String> {
    let facts = facts?;
    let make = fixed_text(&facts.make);
    let model = fixed_text(&facts.model);
    match (make, model) {
        (Some(make), Some(model)) => {
            if model
                .to_ascii_lowercase()
                .contains(&make.to_ascii_lowercase())
            {
                Some(model)
            } else {
                Some(format!("{make} {model}"))
            }
        }
        (None, Some(model)) => Some(model),
        (Some(make), None) => Some(make),
        (None, None) => None,
    }
}

fn exif_datetime_full(facts: Option<StillCoreExifFacts>) -> Option<String> {
    let text = fixed_text(&facts?.date_time_original)?;
    if text.starts_with("0000:00:00") {
        return None;
    }
    let mut parts = text.split_whitespace();
    let date = parts.next()?.replace(':', "-");
    Some(match parts.next() {
        Some(time) => format!("{date} {time}"),
        None => date,
    })
}

fn format_exposure_bias(facts: Option<StillCoreExifFacts>) -> String {
    let Some(facts) = facts.filter(|facts| facts.exposure_bias_den > 0) else {
        return "—".to_owned();
    };
    let value = facts.exposure_bias_num as f64 / facts.exposure_bias_den as f64;
    if value.abs() < 0.005 {
        "0 EV".to_owned()
    } else {
        format!("{value:+.1} EV")
    }
}

fn orientation_label(facts: Option<StillCoreExifFacts>) -> &'static str {
    match facts.map_or(0, |facts| facts.orientation) {
        1 => tr("正常"),
        2 => tr("水平镜像"),
        3 => tr("旋转 180°"),
        4 => tr("垂直镜像"),
        5 => tr("转置"),
        6 => tr("顺时针 90°"),
        7 => tr("反转"),
        8 => tr("逆时针 90°"),
        _ => tr("未记录"),
    }
}

fn exif_color_space(facts: Option<StillCoreExifFacts>) -> String {
    match facts.map_or(0, |facts| facts.color_space) {
        0 => "—".to_owned(),
        1 => "sRGB".to_owned(),
        65_535 => tr("未校准（Uncalibrated）").to_owned(),
        other => format!("EXIF ColorSpace {other}"),
    }
}

fn raw_details_content(spec: &PhotoSpec, facts: Option<StillCoreExifFacts>) -> RawDetailsContent {
    let info = spec.info();
    let camera = camera_name(facts).unwrap_or_else(|| "—".to_owned());
    let lens = facts
        .and_then(|facts| fixed_text(&facts.lens_model))
        .unwrap_or_else(|| "—".to_owned());
    let software = facts
        .and_then(|facts| fixed_text(&facts.software))
        .unwrap_or_else(|| "—".to_owned());
    let focal = facts
        .and_then(|facts| format_focal(facts.focal_num, facts.focal_den))
        .map(|value| format!("{value} mm"))
        .unwrap_or_else(|| "—".to_owned());
    let focal_35mm = facts
        .map(|facts| facts.focal_length_35mm)
        .filter(|&value| value > 0)
        .map(|value| format!("{value} mm"))
        .unwrap_or_else(|| "—".to_owned());
    let aperture = facts
        .and_then(|facts| format_aperture(facts.fnumber_num, facts.fnumber_den))
        .unwrap_or_else(|| "—".to_owned());
    let shutter = facts
        .and_then(|facts| format_exposure(facts.exposure_num, facts.exposure_den))
        .unwrap_or_else(|| "—".to_owned());
    let iso = facts
        .map(|facts| facts.iso)
        .filter(|&iso| iso > 0)
        .map(|iso| format!("ISO {iso}"))
        .unwrap_or_else(|| "—".to_owned());
    let extension = spec
        .file
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_uppercase());
    let format_label = extension.map_or_else(
        || spec.format.to_string(),
        |extension| format!("{} · {extension}", spec.format),
    );
    let bit_depth = if spec.bits_per_channel > 0 {
        format!("{} bit", spec.bits_per_channel)
    } else {
        "—".to_owned()
    };
    let datetime = exif_datetime_full(facts).unwrap_or_else(|| "—".to_owned());
    RawDetailsContent {
        file_name: spec.file.to_string(),
        camera,
        sections: vec![
            (
                tr("拍摄设备"),
                vec![
                    (
                        tr("相机"),
                        camera_name(facts).unwrap_or_else(|| "—".to_owned()),
                    ),
                    (tr("镜头"), lens),
                    (tr("相机软件"), software),
                ],
            ),
            (
                tr("曝光参数"),
                vec![
                    (tr("焦距"), focal),
                    (tr("35mm 等效"), focal_35mm),
                    (tr("光圈"), aperture),
                    (tr("快门"), shutter),
                    (tr("感光度"), iso),
                    (tr("曝光补偿"), format_exposure_bias(facts)),
                ],
            ),
            (
                tr("RAW 文件"),
                vec![
                    (tr("格式"), format_label),
                    (tr("位深"), bit_depth),
                    (tr("像素尺寸"), info.dimensions),
                    (tr("像素总数"), format!("{} MP", info.megapixels)),
                    (tr("帧结构"), info.frames),
                    (
                        tr("透明通道"),
                        if spec.has_alpha { tr("有") } else { tr("无") }.to_owned(),
                    ),
                    (tr("EXIF 色彩空间"), exif_color_space(facts)),
                    (tr("显影显示色彩"), info.colour.to_owned()),
                    (tr("方向"), orientation_label(facts).to_owned()),
                    (tr("拍摄时间"), datetime),
                    (tr("文件大小"), info.size),
                    (tr("文件名"), spec.file.to_string()),
                ],
            ),
        ],
    }
}

fn art() -> &'static OpticalArt {
    static ART: OnceLock<OpticalArt> = OnceLock::new();
    ART.get_or_init(|| OpticalArt {
        aperture: raster_aperture(),
        pin: raster_pin(),
    })
}

/// Ivory type and warm-gold line icon placed in the exact original
/// `layout.info` column. No shadow layer is painted: the translucent glass
/// itself is the only silhouette around the card.
pub(super) fn render(
    app: &StillApp,
    info_left: f32,
    info_top: f32,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    let left = info_left + (ORIGINAL_INFO_COLUMN_W - CARD_W) * 0.5;
    let show_histogram = app.settings.committed.show_histogram;
    let open_top = if show_histogram {
        CARD_H + HIST_GAP + HIST_H + OPEN_GAP
    } else {
        CARD_H + OPEN_GAP
    };
    let outer_h = if show_histogram {
        OUTER_H
    } else {
        open_top + OPEN_H
    };
    let art = art();
    let spec = &app.photos[app.index];
    let tone = app
        .histograms
        .get(app.index)
        .and_then(Option::as_ref)
        .map(|histogram| {
            (
                histogram.mean_brightness,
                histogram.median_brightness,
                histogram.shadow_ratio,
                histogram.highlight_ratio,
            )
        })
        .unwrap_or((0, 0, 0, 0));
    let content = card_content(spec, app.exif_facts.get(app.index).copied().flatten());
    let CardContent {
        hero_value,
        hero_unit,
        badge,
        labels: [label_a, label_b, label_c, label_d],
        values: [value_a, value_b, value_c, value_d],
        place,
        time,
    } = content;
    let mut location_row = div()
        .mt(px(14.0))
        .h(px(16.0))
        .w_full()
        .flex()
        .items_center()
        .gap(px(7.0))
        .child(img(art.pin.clone()).size(px(13.0)))
        .child(
            div()
                .text_size(px(10.0))
                .line_height(px(15.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(INK_62))
                .child(place),
        );
    if let Some(time) = time {
        location_row = location_row
            .child(
                div()
                    .size(px(2.4))
                    .rounded_full()
                    .bg(rgba(with_alpha(WARM_IVORY, 0x59))),
            )
            .child(
                div()
                    .text_size(px(10.0))
                    .line_height(px(15.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(INK_62))
                    .child(time),
            );
    }

    let native_hdr = app.hdr_original_available(app.index);
    let header_trailing: AnyElement = if native_hdr {
        div()
            .id("hdr-original-button")
            .role(gpui::Role::Button)
            .aria_label(tr("查看原始HDR"))
            .h(px(20.0))
            .px(px(8.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(rgba((EXHIBITION_ACCENT << 8) | 0x66))
            .bg(rgba((EXHIBITION_ACCENT << 8) | 0x14))
            .hover(|style| {
                style
                    .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                    .border_color(rgba((EXHIBITION_ACCENT << 8) | 0x99))
            })
            .cursor_pointer()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(9.0))
            .line_height(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgba((EXHIBITION_ACCENT << 8) | 0xe6))
            .child(tr("原始HDR"))
            .on_click(cx.listener(StillApp::open_hdr_original_click))
            .into_any_element()
    } else if app.motion_facts.get(app.index).is_some_and(Option::is_some) {
        div()
            .id("motion-details-button")
            .role(gpui::Role::Button)
            .aria_label(tr("查看动态照片信息"))
            .h(px(20.0))
            .px(px(8.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(rgba((EXHIBITION_ACCENT << 8) | 0x66))
            .bg(rgba((EXHIBITION_ACCENT << 8) | 0x14))
            .hover(|style| {
                style
                    .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                    .border_color(rgba((EXHIBITION_ACCENT << 8) | 0x99))
            })
            .cursor_pointer()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(9.0))
            .line_height(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgba((EXHIBITION_ACCENT << 8) | 0xe6))
            .child(tr("动态照片"))
            .on_click(cx.listener(StillApp::open_motion_details))
            .into_any_element()
    } else if spec.format == "RAW" {
        div()
            .id("raw-details-button")
            .role(gpui::Role::Button)
            .aria_label(tr("查看 RAW 详细信息"))
            .h(px(20.0))
            .px(px(8.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(rgba(0xffffff24))
            .bg(rgba(0xffffff10))
            .hover(|style| {
                style
                    .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                    .border_color(rgba(0xffffff2b))
            })
            .cursor_pointer()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(9.0))
            .line_height(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgba(INK_84))
            .child(tr("详细信息"))
            .on_click(cx.listener(StillApp::open_raw_details))
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(3.0))
            .child(div().w(px(12.4)).h(px(1.4)).rounded_full().bg(rgba(INK_45)))
            .child(div().w(px(8.4)).h(px(1.4)).rounded_full().bg(rgba(INK_45)))
            .child(div().w(px(4.4)).h(px(1.4)).rounded_full().bg(rgba(INK_45)))
            .into_any_element()
    };

    let card = div()
        .id("optical-glass-info")
        .role(gpui::Role::Group)
        .aria_label(tr("光线记录与照片参数"))
        .w(px(CARD_W))
        .h(px(CARD_H))
        .rounded(px(CARD_RADIUS))
        .bg(rgba(CARD_GLASS))
        .border_1()
        .border_color(rgba(HAIRLINE_BORDER))
        .px(px(CARD_PAD_X))
        .pt(px(25.0))
        .pb(px(22.0))
        .text_color(rgba(INK_84))
        .flex()
        .flex_col()
        // Header: generous tracking is approximated with hair spaces because
        // GPUI 0.3.0 does not expose CSS letter-spacing.
        .child(
            div()
                .h(px(12.0))
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(9.0))
                        .line_height(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(INK_45))
                        .child(tfmt(
                            "光\u{200a}线\u{200a}记\u{200a}录\u{200a} · {}",
                            &[("", &spec.format)],
                        )),
                )
                .child(header_trailing),
        )
        // Optical hero: thin 50 with baseline-aligned mm, paired with the
        // muted warm-metal aperture medallion.
        .child(
            div()
                .mt(px(22.0))
                .h(px(48.0))
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_end()
                        .child(
                            div()
                                .text_size(px(48.0))
                                .line_height(px(48.0))
                                .font_weight(FontWeight::LIGHT)
                                .text_color(rgb(BRIGHT_IVORY))
                                .child(hero_value),
                        )
                        .child(
                            div()
                                .pb(px(6.0))
                                .pl(px(5.0))
                                .text_size(px(12.0))
                                .line_height(px(13.0))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(rgba(INK_48))
                                .child(hero_unit),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .size(px(48.0))
                        .child(
                            img(art.aperture.clone())
                                .absolute()
                                .left_0()
                                .top_0()
                                .size(px(48.0)),
                        )
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .size(px(48.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.0))
                                .line_height(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(with_alpha(WARM_IVORY, 0xd9)))
                                .child(badge),
                        ),
                ),
        )
        .child(
            div()
                .mt(px(24.0))
                .w_full()
                .h(px(1.0))
                .bg(rgba(HAIRLINE_DIVIDER)),
        )
        // Two equal columns, two quiet rows. All values are forced single-line.
        .child(
            div()
                .mt(px(16.0))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(15.0))
                .child(
                    div()
                        .flex()
                        .gap(px(16.0))
                        .child(metric(label_a, value_a))
                        .child(metric(label_b, value_b)),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(16.0))
                        .child(metric(label_c, value_c))
                        .child(metric(label_d, value_d)),
                ),
        )
        .child(
            div()
                .mt(px(17.0))
                .w_full()
                .h(px(1.0))
                .bg(rgba(HAIRLINE_DIVIDER)),
        )
        // Real tonal statistics from the current image's luma histogram.
        .child(
            div()
                .mt(px(12.0))
                .w_full()
                .flex()
                .justify_between()
                .child(tone_stat(
                    tr("平\u{200a}均\u{200a}亮\u{200a}度"),
                    format!("{}%", tone.0),
                ))
                .child(tone_stat(
                    tr("中\u{200a}位\u{200a}亮\u{200a}度"),
                    format!("{}%", tone.1),
                ))
                .child(tone_stat(
                    tr("暗\u{200a}部\u{200a}占\u{200a}比"),
                    format!("{}%", tone.2),
                ))
                .child(tone_stat(
                    tr("高\u{200a}光\u{200a}占\u{200a}比"),
                    format!("{}%", tone.3),
                )),
        )
        .child(
            div()
                .mt(px(14.0))
                .w_full()
                .h(px(1.0))
                .bg(rgba(HAIRLINE_DIVIDER)),
        )
        .child(location_row);

    let mut graph = div().mt(px(10.0)).w_full().h(px(68.0)).relative();
    if let Some(histogram) = app.histograms.get(app.index).and_then(Option::as_ref) {
        graph = graph.child(
            img(histogram.texture.clone())
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .object_fit(gpui::ObjectFit::Fill),
        );
    }
    let histogram = div()
        .id("optical-histogram")
        .role(gpui::Role::Group)
        .aria_label(tr("当前图片 RGB 直方图"))
        .absolute()
        .left_0()
        .top(px(CARD_H + HIST_GAP))
        .w(px(CARD_W))
        .h(px(HIST_H))
        .rounded(px(CARD_RADIUS))
        .bg(rgba(CARD_GLASS))
        .border_1()
        .border_color(rgba(HAIRLINE_BORDER))
        .px(px(18.0))
        .pt(px(16.0))
        .pb(px(16.0))
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(12.0))
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(9.0))
                        .line_height(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(INK_45))
                        .child(tr("色\u{200a}彩\u{200a}直\u{200a}方\u{200a}图 · HISTOGRAM")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(7.5))
                        .line_height(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().text_color(rgba(0xd67a6eb8)).child("R"))
                        .child(div().text_color(rgba(0x7ab091b8)).child("G"))
                        .child(div().text_color(rgba(0x7da3c7b8)).child("B")),
                ),
        )
        .child(graph);

    // The original visible rail began this far below `layout.info.top`; keeping
    // that optical top edge also leaves the window controls clear.
    let mut panel = div()
        .absolute()
        .left(px(left))
        .top(px(info_top + super::layout::INFO_CARD_RENDER_TOP_PAD as f32))
        .w(px(CARD_W))
        .h(px(outer_h))
        .child(card);
    if show_histogram {
        panel = panel.child(histogram);
    }
    // Same-width primary action directly below the visible glass cards. It
    // uses the same quiet material and invokes the existing native file picker.
    panel
        .child(
            div()
                .id("info-open-button")
                .role(gpui::Role::Button)
                .aria_label(tr("打开图片"))
                .absolute()
                .left_0()
                .top(px(open_top))
                .w(px(CARD_W))
                .h(px(OPEN_H))
                .rounded(px(16.0))
                // Reference material for every control: deep translucent
                // glass, quiet ivory border and a small lightening on hover.
                .bg(rgba(GLASS))
                .border_1()
                .border_color(rgba(HAIRLINE_BORDER))
                .hover(|style| {
                    style
                        .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                        .border_color(rgba(0xffffff2b))
                })
                .cursor_pointer()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(9.0))
                .text_size(px(11.5))
                .line_height(px(16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(INK_84))
                .child(
                    // Thin-line plus, matching the 1.4px card icon family.
                    div()
                        .relative()
                        .w(px(13.0))
                        .h(px(13.0))
                        .child(
                            div()
                                .absolute()
                                .left(px(0.5))
                                .top(px(5.8))
                                .w(px(12.0))
                                .h(px(1.4))
                                .rounded_full()
                                .bg(rgba(INK_84)),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(5.8))
                                .top(px(0.5))
                                .w(px(1.4))
                                .h(px(12.0))
                                .rounded_full()
                                .bg(rgba(INK_84)),
                        ),
                )
                .child(tr("打开图片"))
                .on_click(cx.listener(StillApp::open_click)),
        )
        .into_any_element()
}

/// RAW-only detail dialog. All fields come from `PhotoSpec` file facts and real
/// container EXIF; missing values stay as an em dash instead of guessed copy.
pub(super) fn render_raw_details(app: &StillApp, cx: &mut Context<StillApp>) -> AnyElement {
    let spec = &app.photos[app.index];
    let content = raw_details_content(spec, app.exif_facts.get(app.index).copied().flatten());
    let subtitle = format!("{} · {}", content.camera, content.file_name);
    let mut sections = div().mt(px(22.0)).flex().flex_col().gap(px(18.0));
    for (title, rows) in content.sections {
        let mut pair_rows = div().flex().flex_col().gap(px(12.0));
        let mut rows = rows.into_iter();
        while let Some((label, value)) = rows.next() {
            let mut row = div()
                .flex()
                .gap(px(26.0))
                .child(raw_detail_metric(label, value));
            if let Some((second_label, second_value)) = rows.next() {
                row = row.child(raw_detail_metric(second_label, second_value));
            } else {
                row = row.child(div().flex_1());
            }
            pair_rows = pair_rows.child(row);
        }
        sections = sections.child(
            div()
                .flex()
                .flex_col()
                .gap(px(11.0))
                .child(
                    div()
                        .w_full()
                        .pb(px(8.0))
                        .border_b_1()
                        .border_color(rgba(HAIRLINE_DIVIDER))
                        .text_size(px(9.0))
                        .line_height(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(INK_45))
                        .child(title),
                )
                .child(pair_rows),
        );
    }

    let card = div()
        .id("raw-details-dialog")
        .role(gpui::Role::Group)
        .aria_label(tr("RAW 详细信息"))
        .occlude()
        .relative()
        .w(px(680.0))
        .rounded(px(26.0))
        .bg(rgba(0x0d1418f7))
        .border_1()
        .border_color(rgba(0xffffff2b))
        .px(px(30.0))
        .pt(px(26.0))
        .pb(px(22.0))
        .text_color(rgba(INK_84))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(20.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(
                            div()
                                .text_size(px(20.0))
                                .line_height(px(24.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(BRIGHT_IVORY))
                                .child(tr("RAW 详细信息")),
                        )
                        .child(
                            div()
                                .text_size(px(10.0))
                                .line_height(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(INK_62))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(subtitle),
                        ),
                )
                .child(
                    div()
                        .h(px(24.0))
                        .px(px(10.0))
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(rgba((EXHIBITION_ACCENT << 8) | 0x66))
                        .bg(rgba((EXHIBITION_ACCENT << 8) | 0x14))
                        .flex()
                        .items_center()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba((EXHIBITION_ACCENT << 8) | 0xe6))
                        .child(spec.format.to_string()),
                ),
        )
        .child(sections)
        .child(
            div()
                .mt(px(22.0))
                .pt(px(16.0))
                .border_t_1()
                .border_color(rgba(HAIRLINE_DIVIDER))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(9.0))
                        .line_height(px(12.0))
                        .text_color(rgba(INK_45))
                        .child(tr("只读元数据 · 不修改原始文件")),
                )
                .child(
                    div()
                        .id("raw-details-close")
                        .role(gpui::Role::Button)
                        .aria_label(tr("关闭 RAW 详细信息"))
                        .h(px(36.0))
                        .px(px(20.0))
                        .rounded(px(14.0))
                        .border_1()
                        .border_color(rgba(HAIRLINE_BORDER))
                        .bg(rgba(GLASS))
                        .hover(|style| {
                            style
                                .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                                .border_color(rgba(0xffffff2b))
                        })
                        .cursor_pointer()
                        .occlude()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(INK_84))
                        .child(tr("关闭"))
                        .on_click(cx.listener(StillApp::close_raw_details_click)),
                ),
        );

    div()
        .absolute()
        .left_0()
        .top_0()
        .size_full()
        .child(
            div()
                .id("raw-details-backdrop")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .bg(rgba(0x020607bd))
                .occlude()
                .on_click(cx.listener(StillApp::close_raw_details_click)),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(card),
        )
        .into_any_element()
}

/// Motion Photo / Live Photo detail dialog. Values are container facts
/// reported by `still_core`; no playback or image-editing state is implied.
pub(super) fn render_motion_details(app: &StillApp, cx: &mut Context<StillApp>) -> AnyElement {
    let spec = &app.photos[app.index];
    let Some(facts) = app.motion_facts.get(app.index).and_then(Option::as_ref) else {
        return div().into_any_element();
    };
    let content = motion_details_content(spec, facts);
    let mut sections = div().mt(px(22.0)).flex().flex_col().gap(px(18.0));
    for (title, rows) in content.sections {
        let mut pair_rows = div().flex().flex_col().gap(px(12.0));
        let mut rows = rows.into_iter();
        while let Some((label, value)) = rows.next() {
            let mut row = div()
                .flex()
                .gap(px(26.0))
                .child(raw_detail_metric(label, value));
            if let Some((second_label, second_value)) = rows.next() {
                row = row.child(raw_detail_metric(second_label, second_value));
            } else {
                row = row.child(div().flex_1());
            }
            pair_rows = pair_rows.child(row);
        }
        sections = sections.child(
            div()
                .flex()
                .flex_col()
                .gap(px(11.0))
                .child(
                    div()
                        .w_full()
                        .pb(px(8.0))
                        .border_b_1()
                        .border_color(rgba(HAIRLINE_DIVIDER))
                        .text_size(px(9.0))
                        .line_height(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(INK_45))
                        .child(title),
                )
                .child(pair_rows),
        );
    }

    let card = div()
        .id("motion-details-dialog")
        .role(gpui::Role::Group)
        .aria_label(tr("动态照片信息"))
        .occlude()
        .relative()
        .w(px(680.0))
        .rounded(px(26.0))
        .bg(rgba(0x0d1418f7))
        .border_1()
        .border_color(rgba(0xffffff2b))
        .px(px(30.0))
        .pt(px(26.0))
        .pb(px(22.0))
        .text_color(rgba(INK_84))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(20.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(
                            div()
                                .text_size(px(20.0))
                                .line_height(px(24.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(BRIGHT_IVORY))
                                .child(tr("动态照片信息")),
                        )
                        .child(
                            div()
                                .text_size(px(10.0))
                                .line_height(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(INK_62))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(content.subtitle),
                        ),
                )
                .child(
                    div()
                        .h(px(24.0))
                        .px(px(10.0))
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(rgba((EXHIBITION_ACCENT << 8) | 0x66))
                        .bg(rgba((EXHIBITION_ACCENT << 8) | 0x14))
                        .flex()
                        .items_center()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba((EXHIBITION_ACCENT << 8) | 0xe6))
                        .child(content.badge),
                ),
        )
        .child(sections)
        .child(
            div()
                .mt(px(22.0))
                .pt(px(16.0))
                .border_t_1()
                .border_color(rgba(HAIRLINE_DIVIDER))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(9.0))
                        .line_height(px(12.0))
                        .text_color(rgba(INK_45))
                        .child(tr("只读容器元数据 · 不修改原始文件")),
                )
                .child(
                    div()
                        .id("motion-details-close")
                        .role(gpui::Role::Button)
                        .aria_label(tr("关闭动态照片信息"))
                        .h(px(36.0))
                        .px(px(20.0))
                        .rounded(px(14.0))
                        .border_1()
                        .border_color(rgba(HAIRLINE_BORDER))
                        .bg(rgba(GLASS))
                        .hover(|style| {
                            style
                                .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                                .border_color(rgba(0xffffff2b))
                        })
                        .cursor_pointer()
                        .occlude()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(INK_84))
                        .child(tr("关闭"))
                        .on_click(cx.listener(StillApp::close_motion_details_click)),
                ),
        );

    div()
        .absolute()
        .left_0()
        .top_0()
        .size_full()
        .child(
            div()
                .id("motion-details-backdrop")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .bg(rgba(0x020607bd))
                .occlude()
                .on_click(cx.listener(StillApp::close_motion_details_click)),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(card),
        )
        .into_any_element()
}

fn raw_detail_metric(label: &'static str, value: String) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .text_size(px(8.5))
                .line_height(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(INK_45))
                .child(label),
        )
        .child(
            div()
                .mt(px(4.0))
                .text_size(px(12.0))
                .line_height(px(16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(VALUE_84))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(value),
        )
}

fn metric(label: &'static str, value: String) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .text_size(px(8.0))
                .line_height(px(10.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(INK_36))
                .child(label),
        )
        .child(
            div()
                .mt(px(4.0))
                .text_size(px(12.0))
                .line_height(px(16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(VALUE_84))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(value),
        )
}

fn tone_stat(label: &'static str, value: String) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .text_size(px(8.0))
                .line_height(px(10.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(INK_36))
                .whitespace_nowrap()
                .child(label),
        )
        .child(
            div()
                .mt(px(3.0))
                .text_size(px(11.0))
                .line_height(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(VALUE_84))
                .child(value),
        )
}

/// 4× texture for a 48px aperture medallion. The ring cycles through muted
/// bronze, warm gold, parchment grey and deep charcoal; only the outside
/// receives a low-energy warm halo.
fn raster_aperture() -> Arc<RenderImage> {
    const SIZE: usize = 192;
    const GRID: f32 = 48.0;
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        let py = (y as f32 + 0.5) * GRID / SIZE as f32;
        for x in 0..SIZE {
            let px = (x as f32 + 0.5) * GRID / SIZE as f32;
            let dx = px - 24.0;
            let dy = py - 24.0;
            let radius = dx.hypot(dy);
            let angle = dy.atan2(dx);
            let warm = (((angle + 0.78).cos() * 0.5 + 0.5).clamp(0.0, 1.0)).powi(3);
            let pale = (((angle + 2.36).cos() * 0.5 + 0.5).clamp(0.0, 1.0)).powi(4);
            let cool = (((angle - 2.55).cos() * 0.5 + 0.5).clamp(0.0, 1.0)).powi(2);
            let mut ring = [47.0f32, 40.0, 33.0];
            let warm_colour = [205.0, 168.0, 112.0];
            let pale_colour = [196.0, 197.0, 190.0];
            let cool_colour = [104.0, 122.0, 132.0];
            for channel in 0..3 {
                ring[channel] += (warm_colour[channel] - ring[channel]) * warm;
                ring[channel] += (pale_colour[channel] - ring[channel]) * pale * 0.72;
                ring[channel] += (cool_colour[channel] - ring[channel]) * cool * 0.50;
            }

            let aa = 0.24;
            let outer = ((24.0 + aa - radius) / (2.0 * aa)).clamp(0.0, 1.0);
            let inner = ((radius - 20.1 + aa) / (2.0 * aa)).clamp(0.0, 1.0);
            let ring_coverage = outer * inner;
            let centre_coverage = ((20.4 + aa - radius) / (2.0 * aa)).clamp(0.0, 1.0);
            let halo = if radius > 23.0 {
                (-((radius - 23.4) / 3.0).powi(2)).exp() * 0.085
            } else {
                0.0
            };

            let centre = [10.0f32, 18.0, 22.0];
            let ring_weight = ring_coverage;
            let centre_weight = centre_coverage * (1.0 - ring_coverage);
            let halo_weight = halo * (1.0 - outer);
            let total = (ring_weight + centre_weight + halo_weight).max(f32::EPSILON);
            let halo_colour = [214.0f32, 171.0, 111.0];
            let mut colour = [0.0f32; 3];
            for channel in 0..3 {
                colour[channel] = (ring[channel] * ring_weight
                    + centre[channel] * centre_weight
                    + halo_colour[channel] * halo_weight)
                    / total;
            }
            let alpha = (ring_weight * 0.92 + centre_weight * 0.965 + halo_weight).clamp(0.0, 1.0);
            rgba.extend_from_slice(&[
                colour[0].round().clamp(0.0, 255.0) as u8,
                colour[1].round().clamp(0.0, 255.0) as u8,
                colour[2].round().clamp(0.0, 255.0) as u8,
                (alpha * 255.0).round() as u8,
            ]);
        }
    }
    render_image_from_rgba(SIZE, SIZE, rgba)
}

/// 13px display-size, 1.35-unit warm-gold line pin rasterized at 4×.
fn raster_pin() -> Arc<RenderImage> {
    const SIZE: usize = 80;
    const GRID: f32 = 16.0;
    let antialias = GRID / SIZE as f32 * 0.55;
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        let py = (y as f32 + 0.5) * GRID / SIZE as f32;
        for x in 0..SIZE {
            let px = (x as f32 + 0.5) * GRID / SIZE as f32;
            let head_ring = ((px - 8.0).hypot(py - 6.7) - 3.75).abs();
            let head = ((1.35 * 0.5 + antialias - head_ring) / (2.0 * antialias)).clamp(0.0, 1.0);
            let eye_ring = ((px - 8.0).hypot(py - 6.7) - 1.25).abs();
            let eye = ((1.05 * 0.5 + antialias - eye_ring) / (2.0 * antialias)).clamp(0.0, 1.0);
            let left_tail = segment_alpha(px, py, (5.25, 9.55), (8.0, 13.6), 1.35, antialias);
            let right_tail = segment_alpha(px, py, (10.75, 9.55), (8.0, 13.6), 1.35, antialias);
            let bottom = segment_alpha(px, py, (8.0, 13.65), (8.01, 13.65), 1.35, antialias);
            let coverage = head.max(eye).max(left_tail).max(right_tail).max(bottom);
            rgba.extend_from_slice(&[
                227,
                190,
                143,
                (coverage * 242.0).round().clamp(0.0, 255.0) as u8,
            ]);
        }
    }
    render_image_from_rgba(SIZE, SIZE, rgba)
}

fn segment_alpha(x: f32, y: f32, start: (f32, f32), end: (f32, f32), width: f32, aa: f32) -> f32 {
    let vx = end.0 - start.0;
    let vy = end.1 - start.1;
    let wx = x - start.0;
    let wy = y - start.1;
    let length_squared = vx * vx + vy * vy;
    let t = if length_squared > 0.0 {
        ((wx * vx + wy * vy) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let distance = (wx - vx * t).hypot(wy - vy * t);
    ((width * 0.5 + aa - distance) / (2.0 * aa)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PHOTOS;

    #[test]
    fn card_without_exif_uses_real_file_facts_instead_of_sample_copy() {
        let content = card_content(&PHOTOS[0], None);
        assert_eq!(content.hero_value, "3.84");
        assert_eq!(content.hero_unit, "MP");
        assert_eq!(content.badge, "JPEG");
        assert_eq!(content.values[0], "2400 × 1600");
        assert_eq!(content.values[1], "8 bit · 无透明");
        assert_eq!(content.values[2], "01 · 单帧");
        assert_eq!(content.values[3], "ocean.jpg · 467.3 KB");
        assert_eq!(content.place, "OSTEND");
        assert_eq!(content.time.as_deref(), Some("07:14 AM"));
        assert!(
            !content
                .values
                .iter()
                .any(|value| value.contains("DSC_04480"))
        );

        let other = card_content(&PHOTOS[1], None);
        assert_eq!(other.values[0], "2400 × 3062");
        assert_eq!(other.values[3], "architecture2.jpg · 857.3 KB");
    }

    #[test]
    fn card_with_exif_formats_actual_camera_values() {
        let mut date = [0u8; 32];
        date[..19].copy_from_slice(b"2026:12:24 22:41:08");
        let facts = StillCoreExifFacts {
            flags: 1,
            orientation: 1,
            iso: 400,
            focal_length_35mm: 75,
            color_space: 1,
            exposure_num: 1,
            exposure_den: 160,
            fnumber_num: 14,
            fnumber_den: 10,
            focal_num: 50,
            focal_den: 1,
            exposure_bias_num: 0,
            exposure_bias_den: 1,
            make: [0; 96],
            model: [0; 96],
            lens_model: [0; 96],
            software: [0; 96],
            date_time_original: date,
        };
        let content = card_content(&PHOTOS[0], Some(facts));
        assert_eq!(content.hero_value, "50");
        assert_eq!(content.hero_unit, "mm");
        assert_eq!(content.badge, "f/1.4");
        assert_eq!(content.values[0], "1/160 s");
        assert_eq!(content.values[1], "ISO 400");
        assert_eq!(content.values[2], "2400 × 1600");
        assert_eq!(content.values[3], "ocean.jpg · 467.3 KB");
        assert_eq!(content.time.as_deref(), Some("22:41"));
        assert_eq!(format_exposure(1, 1), Some("1 s".to_owned()));
        assert_eq!(format_exposure(2, 1), Some("2 s".to_owned()));
        assert_eq!(format_exposure(10, 1000), Some("1/100 s".to_owned()));
        assert_eq!(format_exposure(0, 100), None);
    }

    #[test]
    fn raw_details_use_real_exif_and_file_facts_without_fabricating_missing_values() {
        fn put(target: &mut [u8; 96], value: &str) {
            target[..value.len()].copy_from_slice(value.as_bytes());
        }

        let raw = PhotoSpec {
            file: std::borrow::Cow::Borrowed("sample-pixel.dng"),
            title: std::borrow::Cow::Borrowed("sample-pixel"),
            badge: std::borrow::Cow::Borrowed("LOCAL FILE · ORIGINAL"),
            location: std::borrow::Cow::Borrowed("LOCAL IMAGE"),
            width: 3866,
            height: 2908,
            bytes: 12_243_982,
            format: std::borrow::Cow::Borrowed("RAW"),
            bits_per_channel: 16,
            has_alpha: false,
            frames: 1,
        };
        let mut facts = StillCoreExifFacts {
            flags: 1,
            orientation: 6,
            iso: 142,
            focal_length_35mm: 24,
            color_space: 1,
            exposure_num: 1,
            exposure_den: 25,
            fnumber_num: 35,
            fnumber_den: 10,
            focal_num: 19,
            focal_den: 1,
            exposure_bias_num: 1,
            exposure_bias_den: 3,
            make: [0; 96],
            model: [0; 96],
            lens_model: [0; 96],
            software: [0; 96],
            date_time_original: [0; 32],
        };
        put(&mut facts.make, "Google");
        put(&mut facts.model, "Pixel 7 Pro");
        put(&mut facts.lens_model, "Pixel 7 Pro back camera");
        put(&mut facts.software, "HDR+ 1.0");
        facts.date_time_original[..19].copy_from_slice(b"2026:12:25 16:31:00");

        let content = raw_details_content(&raw, Some(facts));
        assert_eq!(content.camera, "Google Pixel 7 Pro");
        let value = |label: &str| {
            content
                .sections
                .iter()
                .flat_map(|(_, rows)| rows.iter())
                .find(|(candidate, _)| *candidate == label)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("相机"), Some("Google Pixel 7 Pro"));
        assert_eq!(value("镜头"), Some("Pixel 7 Pro back camera"));
        assert_eq!(value("相机软件"), Some("HDR+ 1.0"));
        assert_eq!(value("焦距"), Some("19 mm"));
        assert_eq!(value("35mm 等效"), Some("24 mm"));
        assert_eq!(value("光圈"), Some("f/3.5"));
        assert_eq!(value("快门"), Some("1/25 s"));
        assert_eq!(value("感光度"), Some("ISO 142"));
        assert_eq!(value("曝光补偿"), Some("+0.3 EV"));
        assert_eq!(value("格式"), Some("RAW · DNG"));
        assert_eq!(value("位深"), Some("16 bit"));
        assert_eq!(value("像素尺寸"), Some("3866 × 2908 px"));
        assert_eq!(value("EXIF 色彩空间"), Some("sRGB"));
        assert_eq!(value("方向"), Some("顺时针 90°"));
        assert_eq!(value("拍摄时间"), Some("2026-12-25 16:31:00"));

        let no_exif = raw_details_content(&raw, None);
        assert!(
            no_exif
                .sections
                .iter()
                .flat_map(|(_, rows)| rows.iter())
                .any(|(label, value)| { *label == "镜头" && value == "—" })
        );
    }

    #[test]
    fn motion_details_expose_only_real_container_facts() {
        let facts = MotionPhotoFacts {
            kind: still_core::MotionPhotoKind::LivePhotoPair,
            container: "HEIC",
            version_code: None,
            version_label: "Apple Live Photo 配对",
            storage: "与同名 MOV／MP4 配对",
            paired_video: Some(std::path::PathBuf::from(r"H:\Pictures\IMG_0042.MOV")),
            asset_id: Some("A1B2C3D4-0000-4000-8000-123456789ABC".to_owned()),
            video_offset: None,
            video_length: Some(15_728_640),
            video_duration_ms: Some(2_345),
            presentation_timestamp_us: Some(250_000),
            file_size: 16_000_000,
        };
        let content = motion_details_content(&PHOTOS[0], &facts);
        let value = |label: &str| {
            content
                .sections
                .iter()
                .flat_map(|(_, rows)| rows.iter())
                .find(|(candidate, _)| *candidate == label)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(content.subtitle, "ocean.jpg");
        assert_eq!(content.badge, "Apple Live Photo 配对");
        assert_eq!(value("类型"), Some("Apple Live Photo 配对"));
        assert_eq!(value("容器"), Some("HEIC"));
        assert_eq!(value("版本代码"), Some("—"));
        assert_eq!(value("视频时长"), Some("2.345 s"));
        assert_eq!(value("视频数据大小"), Some("15.0 MB · 15,728,640 B"));
        assert_eq!(value("文件内偏移"), None);
        assert_eq!(value("封面时间点"), Some("0.250 s"));
        assert_eq!(
            value("资产标识"),
            Some("A1B2C3D4-0000-4000-8000-123456789ABC")
        );
        assert_eq!(value("配对视频"), Some(r"H:\Pictures\IMG_0042.MOV"));
        assert!(content.sections.iter().all(|(_, rows)| {
            rows.iter()
                .all(|(_, value)| !value.contains("unknown") && !value.contains("fake"))
        }));
    }
}
