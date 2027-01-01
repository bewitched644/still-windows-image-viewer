//! Implemented settings that coexist with the original planned placeholders.

use super::*;
use crate::export::ExportFormat;
use crate::i18n::{tfmt, tr};
use crate::settings::{
    TRAY_GAP_MAX_PX, TRAY_GAP_MIN_PX, TRAY_THUMBNAIL_MAX_PX, TRAY_THUMBNAIL_MIN_PX,
    canonical_tray_gap_px, canonical_tray_thumbnail_px, tray_thumbnail_height,
};
use crate::theme::with_alpha;
use std::sync::OnceLock;

const ABOUT_PROJECT_LEAD: &str = "一款融合美学与性能的本地看图软件。";
const ABOUT_PROJECT_BODY: &str = "我们希望，看图不只是打开一张图片，更是一段安静、流畅、赏心悦目的体验。从界面、动效到解码与呈现，每一个细节都围绕同一个目标：";
const ABOUT_PROJECT_CLOSING: &str = "让美看得见，也让速度感受得到。";
const ABOUT_AUTHOR_NAME: &str = "旧时尘与土";
const ABOUT_AUTHOR_STORY: &str = "静帧 STILL 由我一人独立设计与开发，本项目完全免费。";
const ABOUT_AUTHOR_THANKS: &str = "一个人开发不易，如果你喜欢它，还请多多支持。也欢迎关注我的 B 站，把静帧分享给更多喜欢看图的人。";
const ABOUT_SUPPORT_TITLE: &str = "请作者喝一杯奶茶";
const ABOUT_WECHAT_LABEL: &str = "微信收款码";
const ABOUT_ALIPAY_LABEL: &str = "支付宝收款码";
const ABOUT_CONTACT_TITLE: &str = "联系方式";
const ABOUT_WECHAT_CONTACT: &str = "微信：tianyu-game";
const ABOUT_EMAIL_CONTACT: &str = "邮箱：617280952@qq.com";
const ABOUT_WECHAT_QR_BYTES: &[u8] = include_bytes!("../../../assets/about/wechat-payment-qr.png");
const ABOUT_ALIPAY_QR_BYTES: &[u8] = include_bytes!("../../../assets/about/alipay-payment-qr.png");
static ABOUT_WECHAT_QR_IMAGE: OnceLock<std::sync::Arc<gpui::RenderImage>> = OnceLock::new();
static ABOUT_ALIPAY_QR_IMAGE: OnceLock<std::sync::Arc<gpui::RenderImage>> = OnceLock::new();

fn about_qr_image(
    bytes: &'static [u8],
    cache: &'static OnceLock<std::sync::Arc<gpui::RenderImage>>,
) -> std::sync::Arc<gpui::RenderImage> {
    cache
        .get_or_init(|| {
            let decoded = image::load_from_memory(bytes)
                .expect("embedded payment QR PNG must decode")
                .to_rgba8();
            let (width, height) = decoded.dimensions();
            crate::render_image_from_rgba(width as usize, height as usize, decoded.into_raw())
        })
        .clone()
}

/// “关于”页由项目与作者两张独立墨玻璃卡片构成。收款码只嵌入裁去
/// 平台页眉页脚后的二维码本体，并在界面中提供明确标签。
pub(super) fn d2_about_page(_width: f32) -> AnyElement {
    let project_card = d2_card(tr("关于项目"), Some(tr("版本 1.0")))
        .w(px(900.0))
        .h(px(220.0))
        .child(
            div()
                .mt(px(18.0))
                .w_full()
                .flex()
                .flex_col()
                .items_start()
                .child(
                    div()
                        .text_size(px(17.5))
                        .line_height(px(29.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(with_alpha(WARM, 0xeb)))
                        .child(tr(ABOUT_PROJECT_LEAD)),
                )
                .child(
                    div()
                        .mt(px(8.0))
                        .text_size(px(12.8))
                        .line_height(px(23.0))
                        .text_color(rgba(with_alpha(WARM, 0xb8)))
                        .child(tr(ABOUT_PROJECT_BODY)),
                )
                .child(
                    div()
                        .mt(px(9.0))
                        .font_family("Noto Serif SC")
                        .text_size(px(21.0))
                        .line_height(px(32.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(with_alpha(ACCENT, 0xf0)))
                        .child(tr(ABOUT_PROJECT_CLOSING)),
                ),
        );

    let author_card = d2_card(tr("关于作者"), None)
        .w(px(900.0))
        .h(px(314.0))
        .child(
            div()
                .mt(px(16.0))
                .w_full()
                .flex()
                .gap(px(24.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .items_start()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .line_height(px(15.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(with_alpha(ACCENT, 0xb8)))
                                .child(tr("作者")),
                        )
                        .child(
                            div()
                                .mt(px(2.0))
                                .font_family("Noto Serif SC")
                                .text_size(px(29.0))
                                .line_height(px(40.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgba(with_alpha(BRIGHT, 0xf2)))
                                .child(tr(ABOUT_AUTHOR_NAME)),
                        )
                        .child(
                            div()
                                .mt(px(11.0))
                                .text_size(px(12.8))
                                .line_height(px(23.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(with_alpha(WARM, 0xd1)))
                                .child(tr(ABOUT_AUTHOR_STORY)),
                        )
                        .child(
                            div()
                                .mt(px(6.0))
                                .text_size(px(12.8))
                                .line_height(px(23.0))
                                .text_color(rgba(with_alpha(WARM, 0xa8)))
                                .child(tr(ABOUT_AUTHOR_THANKS)),
                        )
                        .child(
                            div()
                                .mt(px(13.0))
                                .pt(px(11.0))
                                .w_full()
                                .border_t_1()
                                .border_color(rgba(0xffffff12))
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .line_height(px(15.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgba(with_alpha(ACCENT, 0xb8)))
                                        .child(tr(ABOUT_CONTACT_TITLE)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.2))
                                        .line_height(px(20.0))
                                        .text_color(rgba(with_alpha(WARM, 0xd1)))
                                        .child(tr(ABOUT_WECHAT_CONTACT)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.2))
                                        .line_height(px(20.0))
                                        .text_color(rgba(with_alpha(WARM, 0xd1)))
                                        .child(tr(ABOUT_EMAIL_CONTACT)),
                                ),
                        ),
                )
                .child(
                    div()
                        .w(px(310.0))
                        .flex_shrink_0()
                        .border_l_1()
                        .border_color(rgba(0xffffff11))
                        .pl(px(26.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(15.0))
                                .line_height(px(22.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgba(with_alpha(BRIGHT, 0xeb)))
                                .child(tr(ABOUT_SUPPORT_TITLE)),
                        )
                        .child(
                            div()
                                .mt(px(11.0))
                                .flex()
                                .items_start()
                                .justify_center()
                                .gap(px(14.0))
                                .child(d2_payment_qr(
                                    "about-wechat-qr",
                                    tr(ABOUT_WECHAT_LABEL),
                                    about_qr_image(ABOUT_WECHAT_QR_BYTES, &ABOUT_WECHAT_QR_IMAGE),
                                ))
                                .child(d2_payment_qr(
                                    "about-alipay-qr",
                                    tr(ABOUT_ALIPAY_LABEL),
                                    about_qr_image(ABOUT_ALIPAY_QR_BYTES, &ABOUT_ALIPAY_QR_IMAGE),
                                )),
                        ),
                ),
        );

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(16.0))
        .px(px(26.0))
        .pt(px(24.0))
        .child(project_card)
        .child(author_card)
        .into_any_element()
}

fn d2_payment_qr(
    id: &'static str,
    label: &'static str,
    image: std::sync::Arc<gpui::RenderImage>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .id(id)
                .role(gpui::Role::Image)
                .aria_label(label)
                .size(px(124.0))
                .child(img(image).size_full().object_fit(gpui::ObjectFit::Contain)),
        )
        .child(
            div()
                .mt(px(8.0))
                .text_size(px(12.0))
                .line_height(px(18.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(with_alpha(WARM, 0xc7)))
                .child(label),
        )
}

pub(super) fn d2_output_page(
    app: &StillApp,
    _width: f32,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    let draft = &app.settings.draft;
    let format = draft.export_format;
    let mut format_card = d2_card(tr("默认格式"), None).flex_1().h(px(330.0));
    for candidate in [ExportFormat::Jpeg, ExportFormat::WebP, ExportFormat::Png] {
        format_card = format_card.child(
            d2_mode_button(
                match candidate {
                    ExportFormat::Jpeg => "settings-output-jpeg",
                    ExportFormat::WebP => "settings-output-webp",
                    ExportFormat::Png => "settings-output-png",
                },
                candidate.label(),
                candidate.description(),
                if format == candidate {
                    tr("默认")
                } else {
                    ""
                },
                format == candidate,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings.draft.export_format = candidate;
                trace(&format!("settings_draft export_format={}", candidate.key()));
                cx.notify();
            })),
        );
    }
    format_card = format_card.child(
        div()
            .mt(px(4.0))
            .text_size(px(11.5))
            .line_height(px(18.0))
            .text_color(rgba(with_alpha(WARM, 0x88)))
            .child(tr("每次导出仍可单独调整格式、质量与尺寸。")),
    );

    let lossless = format == ExportFormat::Png;
    let mut qualities = div().flex().items_center().gap(px(7.0));
    for quality in [60u8, 75, 85, 92, 100] {
        let mut chip = d2_choice_chip(
            format!("settings-export-quality-{quality}"),
            format!("{quality}%"),
            draft.export_quality == quality,
        );
        if lossless {
            chip = chip.opacity(0.38);
        } else {
            chip = chip.on_click(cx.listener(move |this, _, _, cx| {
                this.settings.draft.export_quality = quality;
                trace(&format!("settings_draft export_quality={quality}"));
                cx.notify();
            }));
        }
        qualities = qualities.child(chip);
    }
    let mut edges = div().flex().items_center().gap(px(7.0));
    for (edge, label) in [
        (0u32, tr("原始")),
        (4096, "≤ 4096"),
        (2560, "≤ 2560"),
        (1920, "≤ 1920"),
        (1280, "≤ 1280"),
    ] {
        edges = edges.child(
            d2_choice_chip(
                format!("settings-export-edge-{edge}"),
                label,
                draft.export_max_edge == edge,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings.draft.export_max_edge = edge;
                trace(&format!("settings_draft export_max_edge={edge}"));
                cx.notify();
            })),
        );
    }
    let quality_note = if lossless {
        tr("无损 RGBA · 保留透明").to_owned()
    } else {
        format!(
            "{}% · {}",
            draft.export_quality,
            if format == ExportFormat::Jpeg {
                tr("体积优先")
            } else {
                tr("有损 RGB · 无损透明")
            }
        )
    };
    let size_note = if draft.export_max_edge == 0 {
        tr("保持原始尺寸").to_owned()
    } else {
        tfmt("长边不超过 {} px", &[("", &(draft.export_max_edge))])
    };
    let compression_card = d2_card(tr("压缩与尺寸"), None)
        .flex_1()
        .h(px(330.0))
        .child(
            div()
                .mt(px(20.0))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(d2_value_label(tr("默认质量")))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(16.0))
                                .text_color(rgba(if lossless {
                                    with_alpha(WARM, 0x88)
                                } else {
                                    with_alpha(ACCENT, 0xc2)
                                }))
                                .child(quality_note),
                        ),
                )
                .child(qualities),
        )
        .child(
            div()
                .mt(px(24.0))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(d2_value_label(tr("长边上限")))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(16.0))
                                .text_color(rgba(with_alpha(ACCENT, 0xc2)))
                                .child(size_note),
                        ),
                )
                .child(edges),
        );

    let current = d2_mode_button(
        "settings-export-scope-current",
        tr("默认当前照片"),
        tr("打开时只选中眼前这一张"),
        if draft.export_batch { "" } else { tr("当前") },
        !draft.export_batch,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.settings.draft.export_batch = false;
        trace("settings_draft export_batch=false");
        cx.notify();
    }));
    let batch = d2_mode_button(
        "settings-export-scope-batch",
        tr("默认当前列表"),
        tr("为列表中的每一张各存一份"),
        if draft.export_batch { tr("当前") } else { "" },
        draft.export_batch,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.settings.draft.export_batch = true;
        trace("settings_draft export_batch=true");
        cx.notify();
    }));
    let (current, batch) = if draft.export_batch {
        (current.opacity(0.58), batch)
    } else {
        (current, batch.opacity(0.78))
    };
    let transform = Switch::new("settings-export-include-transform")
        .checked(draft.export_include_view_transform)
        .color(rgb(ACCENT_DEEP))
        .accessibility_label(tr("副本写入当前旋转与翻转"))
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.settings.draft.export_include_view_transform = *checked;
            trace(&format!(
                "settings_draft export_include_view_transform={checked}"
            ));
            cx.notify();
        }));
    let rules_card = d2_card(tr("导出范围与方向"), None)
        .flex_1()
        .h(px(330.0))
        .child(div().mt(px(16.0)).w_full().child(current))
        .child(div().w_full().child(batch))
        .child(div().mt(px(12.0)).w_full().child(d2_switch_row(
            tr("写入当前查看方向"),
            tr("当前照片的旋转与翻转写入副本"),
            transform.into_any_element(),
            false,
        )))
        .child(
            div()
                .mt(px(10.0))
                .text_size(px(11.5))
                .line_height(px(17.0))
                .text_color(rgba(with_alpha(WARM, 0x88)))
                .child(tr("始终另存新文件，不覆盖原图。")),
        );

    div()
        .w_full()
        .h_full()
        .flex()
        .items_start()
        .gap(px(16.0))
        .px(px(26.0))
        .pt(px(24.0))
        .child(format_card)
        .child(compression_card)
        .child(rules_card)
        .into_any_element()
}

fn d2_value_label(label: &'static str) -> Div {
    div()
        .text_size(px(12.5))
        .line_height(px(18.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgba(with_alpha(WARM, 0xc7)))
        .child(label)
}

fn d2_tray_slider(
    title: &'static str,
    value: String,
    low: String,
    high: String,
    slider: AnyElement,
) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(with_alpha(WARM, 0xd4)))
                        .child(title),
                )
                .child(
                    div()
                        .font_family("Bahnschrift")
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(rgba(with_alpha(ACCENT, 0xd6)))
                        .child(value),
                ),
        )
        .child(div().mt(px(8.0)).w_full().child(slider))
        .child(
            div()
                .mt(px(5.0))
                .w_full()
                .flex()
                .justify_between()
                .text_size(px(11.0))
                .line_height(px(15.0))
                .text_color(rgba(with_alpha(WARM, 0xa8)))
                .child(low)
                .child(high),
        )
}

pub(super) fn d2_tray_page(app: &StillApp, width: f32, cx: &mut Context<StillApp>) -> AnyElement {
    let draft = &app.settings.draft;
    let show_intro = draft.tray_show_intro;
    let show_controls = draft.tray_show_controls;
    let show_markers = draft.tray_favorite_markers;
    let preview_width = f32::from(canonical_tray_thumbnail_px(draft.tray_thumbnail_width_px));
    let preview_height = tray_thumbnail_height(preview_width);
    let preview_gap = f32::from(canonical_tray_gap_px(draft.tray_thumbnail_gap_px));
    let preview_inner = (((width - 16.0) * 0.5) - 44.0 - 22.0).max(120.0);
    let intro_reserved = if show_intro { 71.0 } else { 0.0 };
    let preview_buttons = if show_controls {
        1 + usize::from(draft.tray_show_prev_next) * 2
    } else {
        0
    };
    let controls_reserved = if preview_buttons == 0 {
        0.0
    } else {
        97.0 + preview_buttons as f32 * 25.0 + preview_buttons.saturating_sub(1) as f32 * 5.0
    };
    let preview_budget = (preview_inner - intro_reserved - controls_reserved).max(preview_width);
    let capacity =
        (((preview_budget + preview_gap) / (preview_width + preview_gap)).floor() as usize).max(1);
    let available: Vec<usize> = (0..app.thumbs.len())
        .filter(|index| {
            !draft.favorites_only || app.favorites.get(*index).copied().unwrap_or(false)
        })
        .collect();
    let active_pos = available
        .iter()
        .position(|index| *index == app.index)
        .unwrap_or(0);
    let limit = available.len().min(capacity);
    let start = if available.len() <= limit {
        0
    } else if draft.tray_auto_center {
        active_pos
            .saturating_sub((limit - 1) / 2)
            .min(available.len() - limit)
    } else {
        active_pos
            .saturating_sub(limit - 1)
            .min(available.len() - limit)
    };
    let preview: Vec<usize> = available.into_iter().skip(start).take(limit).collect();
    let active_preview = preview
        .iter()
        .copied()
        .find(|index| *index == app.index)
        .or_else(|| preview.first().copied());
    let mut tray = div()
        .w_full()
        .h(px(82.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(preview_gap));
    if show_intro {
        tray = tray.child(
            div()
                .w(px(68.0))
                .mr(px(3.0))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .text_size(px(9.2))
                        .line_height(px(15.0))
                        .text_color(rgba(with_alpha(WARM, 0xd4)))
                        .child(tr("此刻，静帧。")),
                )
                .child(
                    div()
                        .mt(px(2.0))
                        .font_family("Bahnschrift")
                        .text_size(px(7.5))
                        .text_color(rgba(with_alpha(WARM, 0x6e)))
                        .child("STILL · LIGHT"),
                ),
        );
    }
    for index in preview {
        let active = active_preview == Some(index);
        let marked = show_markers && app.favorites.get(index).copied().unwrap_or(false);
        tray = tray.child(
            div()
                .relative()
                .flex_shrink_0()
                .w(px(preview_width))
                .h(px(preview_height))
                .rounded(px(8.0))
                .border_1()
                .border_color(rgba(if active {
                    with_alpha(ACCENT, 0xd9)
                } else {
                    0xffffff26
                }))
                .overflow_hidden()
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.0), px(2.0), rgba(0x04090b80).into())
                        .blur_radius(px(5.0)),
                ])
                .child(
                    img(app.thumbs[index].clone())
                        .size_full()
                        .object_fit(gpui::ObjectFit::Cover)
                        .opacity(if active { 1.0 } else { 0.76 }),
                )
                .when(marked, |thumb| {
                    thumb.child(
                        div()
                            .absolute()
                            .right(px(2.0))
                            .top(px(2.0))
                            .size(px(15.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(0xf5f2e83d))
                            .bg(rgba(0x0d1418ed))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(img(app.icons.image(Glyph::HeartFilled)).size(px(8.0))),
                    )
                }),
        );
    }
    if show_controls {
        let mut preview_glyphs = Vec::with_capacity(3);
        if draft.tray_show_prev_next {
            preview_glyphs.push(Glyph::ChevronLeft);
            preview_glyphs.push(Glyph::ChevronRight);
        }
        preview_glyphs.push(Glyph::Plus);
        tray = tray.child(
            div()
                .ml(px(3.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .children(preview_glyphs.into_iter().map(|glyph| {
                    div()
                        .size(px(25.0))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(0xf5f2e824))
                        .bg(rgba(TITLEBAR_CONTROL_IDLE_FILL))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(app.icons.image(glyph)).size(px(11.0)))
                })),
        );
    }
    let intro = Switch::new("settings-tray-intro")
        .checked(show_intro)
        .color(rgb(ACCENT_DEEP))
        .accessibility_label(tr("托盘显示引言"))
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.settings.draft.tray_show_intro = *checked;
            trace(&format!("settings_draft tray_show_intro={checked}"));
            cx.notify();
        }));
    let controls = Switch::new("settings-tray-controls")
        .checked(show_controls)
        .color(rgb(ACCENT_DEEP))
        .accessibility_label(tr("托盘显示操作按钮"))
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.settings.draft.tray_show_controls = *checked;
            trace(&format!("settings_draft tray_show_controls={checked}"));
            cx.notify();
        }));
    let markers = Switch::new("settings-tray-markers")
        .checked(show_markers)
        .color(rgb(ACCENT_DEEP))
        .accessibility_label(tr("托盘显示收藏标记"))
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.settings.draft.tray_favorite_markers = *checked;
            trace(&format!("settings_draft tray_favorite_markers={checked}"));
            cx.notify();
        }));
    let subject_crop = Switch::new("settings-tray-subject-crop")
        .checked(draft.tray_subject_aware_crop)
        .color(rgb(ACCENT_DEEP))
        .accessibility_label(tr("托盘主体感知裁切"))
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.settings.draft.tray_subject_aware_crop = *checked;
            trace(&format!("settings_draft tray_subject_aware_crop={checked}"));
            cx.notify();
        }));
    let auto_center = Switch::new("settings-tray-auto-center")
        .checked(draft.tray_auto_center)
        .color(rgb(ACCENT_DEEP))
        .accessibility_label(tr("托盘当前缩略图自动居中"))
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.settings.draft.tray_auto_center = *checked;
            trace(&format!("settings_draft tray_auto_center={checked}"));
            cx.notify();
        }));
    let prev_next = Switch::new("settings-tray-prev-next")
        .checked(draft.tray_show_prev_next)
        .color(rgb(ACCENT_DEEP))
        .accessibility_label(tr("托盘显示上一张与下一张"))
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.settings.draft.tray_show_prev_next = *checked;
            trace(&format!("settings_draft tray_show_prev_next={checked}"));
            cx.notify();
        }));

    let preview_material = app.wall_current.blurred.clone();
    let material_drafts_differ = (draft.wall_brightness - app.settings.committed.wall_brightness)
        .abs()
        > f32::EPSILON
        || (draft.wall_saturation - app.settings.committed.wall_saturation).abs() > f32::EPSILON
        || (draft.wall_noise - app.settings.committed.wall_noise).abs() > f32::EPSILON
        || (draft.wall_glass - app.settings.committed.wall_glass).abs() > f32::EPSILON;
    let preview_card =
        d2_card(tr("实时预览"), None)
            .flex_1()
            .h(px(224.0))
            .child(
                div()
                    .mt(px(16.0))
                    .w_full()
                    .relative()
                    .rounded(px(18.0))
                    .border_1()
                    .border_color(rgba(with_alpha(INK_HAIRLINE, 0x24)))
                    .bg(rgba(0x07101280))
                    .overflow_hidden()
                    .px(px(10.0))
                    .py(px(10.0))
                    .child(
                        img(preview_material)
                            .absolute()
                            .left_0()
                            .top_0()
                            .size_full()
                            .object_fit(gpui::ObjectFit::Cover)
                            .opacity(0.84),
                    )
                    .child(tray),
            )
            .child(
                div()
                    .mt(px(12.0))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .child(div().size(px(4.0)).rounded_full().bg(rgb(
                        if active_preview.is_some() {
                            ACCENT
                        } else {
                            0x8a7770
                        },
                    )))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(17.0))
                            .text_color(rgba(with_alpha(ACCENT, 0xbd)))
                            .child(if active_preview.is_some() {
                                if draft.tray_subject_aware_crop
                                    != app.settings.committed.tray_subject_aware_crop
                                {
                                    tr("尺寸与间距即时预览 · 主体裁切应用后更新")
                                } else if material_drafts_differ {
                                    tr("缩略图草稿即时生效 · 墙色在应用后更新")
                                } else {
                                    tr("真实缩略图 · 草稿即时生效")
                                }
                            } else {
                                tr("当前筛选没有可展示的缩略图")
                            }),
                    ),
            );

    let tray_reset = div()
        .id("settings-tray-reset-defaults")
        .role(gpui::Role::Button)
        .aria_label(tr("恢复缩略图托盘默认设置"))
        .h(px(24.0))
        .px(px(9.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(rgba(with_alpha(ACCENT, 0x3d)))
        .bg(rgba(with_alpha(ACCENT, 0x10)))
        .hover(|style| style.bg(rgba(TITLEBAR_CONTROL_HOVER_FILL)))
        .cursor_pointer()
        .flex()
        .items_center()
        .text_size(px(11.5))
        .line_height(px(16.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgba(with_alpha(ACCENT, 0xd6)))
        .child(tr("恢复默认"))
        .on_click(cx.listener(|this, _, window, cx| {
            this.settings.reset_tray_defaults(window, cx);
            trace("settings_draft tray_reset_defaults");
            cx.notify();
        }));

    let content_card = d2_card_with_action(tr("托盘内容"), tray_reset)
        .flex_1()
        .h(px(224.0))
        .child(d2_switch_row(
            tr("显示引言"),
            tr("保留「此刻，静帧。」与小型字标"),
            intro.into_any_element(),
            false,
        ))
        .child(d2_switch_row(
            tr("显示操作按钮"),
            tr("打开图片；展陈含缩放滑块，前后切换可单独控制"),
            controls.into_any_element(),
            true,
        ))
        .child(d2_switch_row(
            tr("显示收藏标记"),
            tr("在已收藏缩略图右上角点亮小心形"),
            markers.into_any_element(),
            true,
        ));

    // 四条真实偏好各自写入草稿；两张托盘渲染器在应用后读取同值并按
    // 自己的高度、可用栏宽和控件规则重新排版。
    let slider_width = ((width - 96.0) * 0.44).floor();
    let size_label = format!("{preview_width:.0} px");
    let gap_label = format!("{preview_gap:.0} px");
    let size_slider = Slider::new(&app.settings.tray_thumbnail_slider)
        .accessibility_label(tr("缩略图尺寸"))
        .bg(rgb(ACCENT_DEEP))
        .text_color(rgb(ACCENT_DEEP));
    let gap_slider = Slider::new(&app.settings.tray_gap_slider)
        .accessibility_label(tr("缩略图图片间距"))
        .bg(rgb(ACCENT_DEEP))
        .text_color(rgb(ACCENT_DEEP));
    let saturation_slider = Slider::new(&app.settings.wall_saturation_slider)
        .accessibility_label(tr("墙面色彩饱和度"))
        .bg(rgb(ACCENT_DEEP))
        .text_color(rgb(ACCENT_DEEP));
    let material_brightness_slider = Slider::new(&app.settings.brightness_slider)
        .accessibility_label(tr("墙面亮度"))
        .bg(rgb(ACCENT_DEEP))
        .text_color(rgb(ACCENT_DEEP));
    let noise_slider = Slider::new(&app.settings.wall_noise_slider)
        .accessibility_label(tr("墙面杂色强度"))
        .bg(rgb(ACCENT_DEEP))
        .text_color(rgb(ACCENT_DEEP));
    let glass_slider = Slider::new(&app.settings.wall_glass_slider)
        .accessibility_label(tr("墙面玻璃质感"))
        .bg(rgb(ACCENT_DEEP))
        .text_color(rgb(ACCENT_DEEP));
    let geometry_card = d2_card(tr("尺寸与外观"), Some(tr("展陈／极简")))
        .w_full()
        .h(px(230.0))
        .child(
            div()
                .mt(px(18.0))
                .w_full()
                .flex()
                .items_start()
                .gap(px(32.0))
                .child(
                    div()
                        .w(px(slider_width))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .child(d2_tray_slider(
                            tr("缩略图尺寸"),
                            size_label,
                            tfmt(
                                "小 · {TRAY_THUMBNAIL_MIN_PX} px",
                                &[("TRAY_THUMBNAIL_MIN_PX", &TRAY_THUMBNAIL_MIN_PX)],
                            ),
                            tfmt(
                                "大 · {TRAY_THUMBNAIL_MAX_PX} px",
                                &[("TRAY_THUMBNAIL_MAX_PX", &TRAY_THUMBNAIL_MAX_PX)],
                            ),
                            size_slider.into_any_element(),
                        ))
                        .child(div().mt(px(18.0)).w_full().child(d2_tray_slider(
                            tr("图片间距"),
                            gap_label,
                            tfmt(
                                "紧凑 · {TRAY_GAP_MIN_PX} px",
                                &[("TRAY_GAP_MIN_PX", &TRAY_GAP_MIN_PX)],
                            ),
                            tfmt(
                                "宽松 · {TRAY_GAP_MAX_PX} px",
                                &[("TRAY_GAP_MAX_PX", &TRAY_GAP_MAX_PX)],
                            ),
                            gap_slider.into_any_element(),
                        ))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(d2_switch_row(
                            tr("主体感知裁切"),
                            tr("用局部对比、肤色与饱和度保留主体，平淡画面回退居中"),
                            subject_crop.into_any_element(),
                            false,
                        ))
                        .child(d2_switch_row(
                            tr("当前缩略图自动居中"),
                            tr("多图时只移动托盘窗口，展陈页面保持不动"),
                            auto_center.into_any_element(),
                            true,
                        ))
                        .child(d2_switch_row(
                            tr("显示上一张与下一张"),
                            tr("独立于打开按钮；窄栏空间不足时优先保留缩略图"),
                            prev_next.into_any_element(),
                            true,
                        )),
                ),
        );

    let material_card = d2_card(tr("墙色细节"), Some(tr("应用后写入")))
        .w_full()
        .h(px(144.0))
        .child(
            div()
                .mt(px(8.0))
                .w_full()
                .flex()
                .items_start()
                .gap(px(24.0))
                .child(div().flex_1().min_w_0().child(d2_tray_slider(
                    tr("色彩饱和度"),
                    format!("{:.0}%", draft.wall_saturation * 100.0),
                    tr("克制 · 40%").to_owned(),
                    tr("浓郁 · 160%").to_owned(),
                    saturation_slider.into_any_element(),
                )))
                .child(div().flex_1().min_w_0().child(d2_tray_slider(
                    tr("亮度"),
                    format!("{:.0}%", draft.wall_brightness * 100.0),
                    tr("暗 · 28%").to_owned(),
                    tr("亮 · 78%").to_owned(),
                    material_brightness_slider.into_any_element(),
                )))
                .child(div().flex_1().min_w_0().child(d2_tray_slider(
                    tr("杂色"),
                    format!("{:.0}%", draft.wall_noise * 100.0),
                    tr("干净 · 0%").to_owned(),
                    tr("粗粝 · 80%").to_owned(),
                    noise_slider.into_any_element(),
                )))
                .child(div().flex_1().min_w_0().child(d2_tray_slider(
                    tr("玻璃"),
                    format!("{:.0}%", draft.wall_glass * 100.0),
                    tr("素面 · 0%").to_owned(),
                    tr("通透 · 150%").to_owned(),
                    glass_slider.into_any_element(),
                ))),
        );

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .px(px(26.0))
        .pt(px(22.0))
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(16.0))
                .child(preview_card)
                .child(content_card),
        )
        .child(geometry_card)
        .child(material_card)
        .into_any_element()
}
