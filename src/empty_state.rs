//! 首次打开 / 无图时的扁平空态。
//!
//! 采用扁平 Logo v3 定稿的四枚品牌色：静墨 `#0D1418`、墨青 `#17323C`、
//! 雾青 `#A6C2CC`、暖白 `#F1F4ED`。整个空态只用纯色平面、1px 细线和文字，
//! 不使用渐变、阴影、模糊、发光或颗粒；中央「打开图片」是唯一高亮主按钮。

use super::mode_nav::{self, ModeNavActive};
use super::*;
use crate::controls::{ControlIcons, Glyph};
use crate::theme::{FLAT_INK, FLAT_IVORY, FLAT_MIST, FLAT_TEAL};
use gpui::{
    AnyElement, Div, ElementId, FontWeight, Role, Stateful, div, img, prelude::*, px, rgb, rgba,
};

const FLAT_LINE: u32 = 0x1e3d47;
const TITLEBAR_BUTTON_SIZE: f32 = 32.0;

/// 主舞台：把扁平 Logo 的「暖白圆日＋雾青山峦」放大成一张空画。
/// 山形坐标以 934×623 设计稿为基准，在 GPUI 里用一条平面填充路径直接绘制，
/// 无纹理、无渐变、无阴影。
const EMPTY_ART_W: f32 = 934.0;
const EMPTY_ART_H: f32 = 623.0;
const EMPTY_SUN_LEFT: f32 = 624.0;
const EMPTY_SUN_TOP: f32 = 92.0;
const EMPTY_SUN_DIAMETER: f32 = 152.0;

/// 在给定舞台边界内绘制单块雾青山形。GPUI 的 SVG 元素只支持单色 alpha
/// 蒙版，无法承载品牌多色平面，因此这里直接用 PathBuilder 填一条纯色路径。
fn paint_flat_mountain(bounds: gpui::Bounds<gpui::Pixels>, window: &mut Window) {
    let sx = bounds.size.width.as_f32() / EMPTY_ART_W;
    let sy = bounds.size.height.as_f32() / EMPTY_ART_H;
    let origin = bounds.origin;
    let map = |x: f32, y: f32| origin + gpui::point(px(x * sx), px(y * sy));
    let mut path = gpui::PathBuilder::fill();
    path.move_to(map(-20.0, 520.0));
    path.cubic_bezier_to(map(294.0, 410.0), map(95.0, 460.0), map(190.0, 392.0));
    path.cubic_bezier_to(map(500.0, 490.0), map(378.0, 425.0), map(424.0, 492.0));
    path.cubic_bezier_to(map(712.0, 398.0), map(580.0, 488.0), map(626.0, 424.0));
    path.cubic_bezier_to(map(960.0, 492.0), map(800.0, 372.0), map(880.0, 430.0));
    path.line_to(map(960.0, 660.0));
    path.line_to(map(-20.0, 660.0));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(FLAT_MIST));
    }
}

fn flat_titlebar_button(
    id: impl Into<ElementId>,
    glyph: Glyph,
    icons: &ControlIcons,
    icon_size: f32,
    dim: bool,
) -> Stateful<Div> {
    let button = div()
        .id(id)
        .role(Role::Button)
        .relative()
        .size(px(TITLEBAR_BUTTON_SIZE))
        .rounded_full()
        .border_1()
        .border_color(rgb(FLAT_LINE))
        .bg(rgb(FLAT_INK))
        .flex()
        .items_center()
        .justify_center();
    let button = if dim {
        button.opacity(0.38)
    } else {
        button
            .cursor_pointer()
            .occlude()
            .hover(|style| style.bg(rgb(FLAT_TEAL)))
    };
    button.child(img(icons.image(glyph)).size(px(icon_size)).opacity(0.95))
}

fn aperture_card(left: f32, top: f32) -> Div {
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(info_panel::CARD_W))
        .h(px(info_panel::CARD_H))
        .rounded(px(20.0))
        .bg(rgb(FLAT_INK))
        .border_1()
        .border_color(rgb(FLAT_LINE))
        .pt(px(25.0))
        .pb(px(24.0))
        .pl(px(24.0))
        .pr(px(24.0))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(FLAT_MIST))
                        .child(tr("展签 · 等待中")),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(div().w(px(12.0)).h(px(1.0)).bg(rgb(FLAT_MIST)))
                        .child(div().w(px(9.0)).h(px(1.0)).bg(rgb(FLAT_MIST)))
                        .child(div().w(px(6.0)).h(px(1.0)).bg(rgb(FLAT_MIST))),
                ),
        )
        .child(
            div().flex_1().flex().items_center().justify_center().child(
                div()
                    .relative()
                    .size(px(132.0))
                    .child(
                        div()
                            .absolute()
                            .left(px(11.0))
                            .top(px(11.0))
                            .size(px(110.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(0xa6c2cc85)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(18.0))
                            .top(px(18.0))
                            .size(px(96.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(0xa6c2cc40)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(30.0))
                            .top(px(30.0))
                            .size(px(72.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(0xa6c2cc57)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(63.0))
                            .top(px(63.0))
                            .size(px(6.0))
                            .rounded_full()
                            .bg(rgb(FLAT_IVORY)),
                    ),
            ),
        )
        .child(
            div()
                .font_family("Noto Serif SC")
                .text_size(px(21.0))
                .line_height(px(29.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(FLAT_IVORY))
                .mb(px(10.0))
                .child(tr("尚未打开照片")),
        )
        .child(
            div()
                .text_size(px(11.5))
                .line_height(px(21.0))
                .text_color(rgba(0xa6c2ccd1))
                .child(tr("打开后，这里会显示真实尺寸、色彩、文件与位置信息。")),
        )
}

fn local_card(left: f32, top: f32) -> Div {
    let item = |label: &'static str| {
        div()
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(div().size(px(5.0)).bg(rgb(FLAT_MIST)))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(FLAT_IVORY))
                    .child(tr(label)),
            )
    };
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(info_panel::CARD_W))
        .h(px(info_panel::HIST_H))
        .rounded(px(20.0))
        .bg(rgb(FLAT_INK))
        .border_1()
        .border_color(rgb(FLAT_LINE))
        .pt(px(23.0))
        .pb(px(22.0))
        .pl(px(24.0))
        .pr(px(24.0))
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .text_size(px(9.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(FLAT_MIST))
                .child(tr("ALWAYS LOCAL · 始终本地")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(9.0))
                .child(item("本地解码"))
                .child(item("原图只读"))
                .child(item("不上传")),
        )
}

fn ghost_round(glyph: Glyph, icons: &ControlIcons) -> Div {
    div()
        .size(px(30.0))
        .rounded_full()
        .border_1()
        .border_color(rgb(FLAT_LINE))
        .flex()
        .items_center()
        .justify_center()
        .child(img(icons.image(glyph)).size(px(11.0)).opacity(0.8))
}

/// 托盘空位数量：宽窗口固定 6 格；窄窗口按可用宽度减少，绝不和右侧控件相撞。
fn empty_slot_count(dock_width: f32) -> usize {
    let available = dock_width - 30.0 * 2.0 - 152.0 - 2.0 - 190.0;
    ((available + 8.0) / (59.0 + 8.0)).floor().clamp(0.0, 6.0) as usize
}

pub(super) fn render_empty_state(
    app: &mut StillApp,
    window: &mut Window,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    let viewport = window.viewport_size();
    let width = viewport.width.as_f32();
    let height = viewport.height.as_f32();
    let layout = layout::soft(
        width as f64,
        height as f64,
        window.is_maximized(),
        false,
        1.5,
    );
    let photo = layout.photo;
    let stage_w = photo.width as f32;
    let stage_h = photo.height as f32;
    let panel_left = layout.panel.left as f32;
    let panel_top = layout.panel.top as f32;
    let panel_w = layout.panel.width as f32;
    let panel_h = layout.panel.height as f32;

    let settings_button_left = layout.panel.right() as f32 - 22.0 - 147.0;
    let favorite_button_left = settings_button_left - 40.0;
    let slideshow_button_left = settings_button_left - 80.0;
    let active_nav = if app.settings.committed.appearance == settings::AppearanceMode::Minimal {
        ModeNavActive::Minimal
    } else {
        ModeNavActive::Exhibition
    };

    let mut root = div()
        .id("still-empty-root")
        .role(Role::Application)
        .aria_label(tr("静帧 STILL 看图"))
        .track_focus(&app.focus_handle)
        .on_key_down(cx.listener(StillApp::empty_state_key_down))
        .relative()
        .size_full()
        .bg(rgb(FLAT_INK))
        .text_color(rgb(FLAT_IVORY))
        // Client-side drag backdrop: later buttons and the stage sit above it.
        .child(
            div()
                .id("empty-client-drag-surface")
                .absolute()
                .left(px(panel_left))
                .top(px(panel_top))
                .w(px(panel_w))
                .h(px(panel_h))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .id("empty-titlebar-drag")
                .absolute()
                .left(px(panel_left + 300.0))
                .top(px(panel_top + 8.0))
                .w(px(
                    (slideshow_button_left - 12.0 - (panel_left + 300.0)).max(1.0)
                ))
                .h(px(42.0))
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(panel_left + 38.0))
                .top(px(panel_top + 18.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .child(mode_nav::brand_tabs(active_nav, cx)),
        );

    // 右上：设置可点；收藏与幻灯片无照片时只做低对比占位，不接收点击。
    root = root.child(
        flat_titlebar_button(
            "empty-settings-button",
            Glyph::Settings,
            &app.icons,
            15.0,
            false,
        )
        .aria_label(tr("打开设置"))
        .absolute()
        .left(px(settings_button_left))
        .top(px(panel_top + 18.0))
        .on_click(cx.listener(StillApp::open_settings_click)),
    );
    root = root
        .child(
            flat_titlebar_button(
                "empty-favorite-button",
                Glyph::Heart,
                &app.icons,
                15.0,
                true,
            )
            .aria_label(tr("收藏当前照片（F）"))
            .absolute()
            .left(px(favorite_button_left))
            .top(px(panel_top + 18.0)),
        )
        .child(
            flat_titlebar_button(
                "empty-slideshow-button",
                Glyph::Play,
                &app.icons,
                15.0,
                true,
            )
            .aria_label(tr("幻灯片播放（F5）"))
            .absolute()
            .left(px(slideshow_button_left))
            .top(px(panel_top + 18.0)),
        );

    let controls_left = settings_button_left + 39.0;
    for (index, (glyph, label)) in [
        (Glyph::Minus, tr("最小化窗口")),
        (
            if window.is_maximized() {
                Glyph::Restore
            } else {
                Glyph::Maximize
            },
            tr("最大化或还原窗口"),
        ),
        (Glyph::Close, tr("关闭窗口")),
    ]
    .into_iter()
    .enumerate()
    {
        let button = flat_titlebar_button(
            SharedString::from(format!("empty-window-control-{index}")),
            glyph,
            &app.icons,
            16.0,
            false,
        )
        .aria_label(label)
        .absolute()
        .left(px(controls_left + index as f32 * 38.0))
        .top(px(panel_top + 18.0));
        let button = match index {
            0 => button.on_click(cx.listener(StillApp::minimize_click)),
            1 => button.on_click(cx.listener(StillApp::maximize_click)),
            _ => button.on_click(cx.listener(StillApp::close_window_click)),
        };
        root = root.child(button);
    }

    // ————— 主舞台：扁平静帧山景 —————
    let headline_size = if stage_w < 700.0 { 26.0 } else { 32.0 };
    let button_w = if stage_w < 620.0 { 220.0 } else { 248.0 };
    let stage = div()
        .id("empty-photo-stage")
        .absolute()
        .left(px(photo.left as f32))
        .top(px(photo.top as f32))
        .w(px(stage_w))
        .h(px(stage_h))
        .rounded(px(12.0))
        .overflow_hidden()
        .bg(rgb(FLAT_TEAL))
        .border_1()
        .border_color(rgba(0xf1f4ed1f))
        .child(
            div()
                .absolute()
                .left(px(EMPTY_SUN_LEFT * stage_w / EMPTY_ART_W))
                .top(px(EMPTY_SUN_TOP * stage_h / EMPTY_ART_H))
                .size(px(EMPTY_SUN_DIAMETER * stage_w / EMPTY_ART_W))
                .rounded_full()
                .bg(rgb(FLAT_IVORY)),
        )
        .child(
            gpui::canvas(
                |_, _, _| (),
                |bounds, (), window, _| paint_flat_mountain(bounds, window),
            )
            .absolute()
            .left_0()
            .top_0()
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .left(px(28.0))
                .top(px(25.0))
                .flex()
                .items_center()
                .gap(px(9.0))
                .child(div().size(px(7.0)).rounded_full().bg(rgb(FLAT_IVORY)))
                .child(
                    div()
                        .text_size(px(9.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(0xf1f4ed9e))
                        .child("STILL · 000"),
                ),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .w(px(stage_w))
                .h(px(stage_h))
                .pb(px(4.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(11.0))
                        .mb(px(15.0))
                        .child(div().w(px(24.0)).h(px(1.0)).bg(rgba(0xa6c2cc8f)))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(FLAT_MIST))
                                .child(tr("等待第一张照片")),
                        )
                        .child(div().w(px(24.0)).h(px(1.0)).bg(rgba(0xa6c2cc8f))),
                )
                .child(
                    div()
                        .font_family("Noto Serif SC")
                        .text_size(px(headline_size))
                        .line_height(px(headline_size * 1.4))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(FLAT_IVORY))
                        .child(tr("从一张照片开始")),
                )
                .child(
                    div()
                        .id("empty-open-button")
                        .role(Role::Button)
                        .aria_label(tr("打开图片"))
                        .mt(px(28.0))
                        .w(px(button_w))
                        .h(px(58.0))
                        .rounded(px(29.0))
                        .bg(rgb(FLAT_IVORY))
                        .hover(|style| style.bg(rgb(FLAT_MIST)))
                        .cursor_pointer()
                        .occlude()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(13.0))
                        .child(
                            div()
                                .relative()
                                .size(px(27.0))
                                .rounded_full()
                                .border_1()
                                .border_color(rgb(FLAT_INK))
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(7.0))
                                        .top(px(12.5))
                                        .w(px(11.0))
                                        .h(px(1.5))
                                        .bg(rgb(FLAT_INK)),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(11.75))
                                        .top(px(7.75))
                                        .w(px(1.5))
                                        .h(px(11.0))
                                        .bg(rgb(FLAT_INK)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(FLAT_INK))
                                .child(tr("打开图片")),
                        )
                        .on_click(cx.listener(StillApp::open_click)),
                )
                .child(
                    div()
                        .mt(px(17.0))
                        .flex()
                        .items_center()
                        .gap(px(9.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(FLAT_MIST))
                                .child(tr("或将照片、文件夹拖到这里")),
                        )
                        .child(div().size(px(3.0)).rounded_full().bg(rgba(0xa6c2cc99)))
                        .child(
                            div()
                                .h(px(20.0))
                                .px(px(7.0))
                                .rounded(px(5.0))
                                .border_1()
                                .border_color(rgba(0xf1f4ed6b))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(9.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(FLAT_IVORY))
                                .child("Enter"),
                        ),
                ),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(stage_h - 38.0))
                .w(px(stage_w))
                .h(px(14.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(14.0))
                .child(div().w(px(28.0)).h(px(1.0)).bg(rgba(0x0d141857)))
                .child(
                    div()
                        .text_size(px(9.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(0x0d1418b8))
                        .child(tr("JPEG · PNG · WEBP · HEIC · RAW · PSD · SVG · 更多格式")),
                )
                .child(div().w(px(28.0)).h(px(1.0)).bg(rgba(0x0d141857))),
        );
    root = root.child(stage);

    // ————— 右侧：与 info_panel 同列的平面描边卡 —————
    if let Some(info_rect) = layout.info {
        let card_left =
            info_rect.left as f32 + (info_panel::ORIGINAL_INFO_COLUMN_W - info_panel::CARD_W) * 0.5;
        let card_top = info_rect.top as f32 + layout::INFO_CARD_RENDER_TOP_PAD as f32;
        root = root
            .child(aperture_card(card_left, card_top))
            .child(local_card(
                card_left,
                card_top + info_panel::CARD_H + info_panel::HIST_GAP,
            ));
    }

    // ————— 底栏：正式布局的空状态 —————
    let dock = layout.dock;
    let dock_w = dock.width as f32;
    let slots = empty_slot_count(dock_w);
    let mut strip = div().flex().items_center().gap(px(8.0)).ml(px(2.0));
    for slot in 0..slots {
        if slot == 0 {
            strip = strip.child(
                div()
                    .relative()
                    .w(px(59.0))
                    .h(px(40.0))
                    .rounded(px(8.0))
                    .bg(rgb(FLAT_TEAL))
                    .child(
                        div()
                            .absolute()
                            .left(px(23.75))
                            .top(px(19.0))
                            .w(px(11.5))
                            .h(px(1.5))
                            .bg(rgb(FLAT_MIST)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(28.75))
                            .top(px(14.0))
                            .w(px(1.5))
                            .h(px(11.5))
                            .bg(rgb(FLAT_MIST)),
                    ),
            );
        } else {
            strip = strip.child(
                div()
                    .w(px(59.0))
                    .h(px(40.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(rgb(FLAT_LINE)),
            );
        }
    }
    let slider = div()
        .relative()
        .w(px(86.0))
        .h(px(14.0))
        .mr(px(5.0))
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(6.5))
                .w(px(86.0))
                .h(px(1.0))
                .bg(rgb(FLAT_LINE)),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(2.5))
                .size(px(9.0))
                .rounded_full()
                .bg(rgb(FLAT_IVORY)),
        );
    let dock_element = div()
        .id("empty-dock")
        .absolute()
        .left(px(dock.left as f32))
        .top(px(dock.top as f32))
        .w(px(dock_w))
        .h(px(dock.height as f32))
        .rounded(px(20.0))
        .bg(rgb(FLAT_INK))
        .border_1()
        .border_color(rgb(FLAT_LINE))
        .px(px(30.0))
        .flex()
        .items_center()
        .child(
            div()
                .w(px(152.0))
                .flex_shrink_0()
                .child(
                    div()
                        .font_family("Noto Serif SC")
                        .text_size(px(16.5))
                        .line_height(px(22.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(FLAT_IVORY))
                        .child(tr(model::DOCK_EPIGRAPH)),
                )
                .child(
                    div()
                        .mt(px(5.0))
                        .text_size(px(7.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(FLAT_MIST))
                        .child(model::DOCK_EPIGRAPH_META),
                ),
        )
        .child(strip)
        .child(
            div()
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(slider)
                .child(ghost_round(Glyph::ChevronLeft, &app.icons))
                .child(ghost_round(Glyph::ChevronRight, &app.icons)),
        );
    root = root.child(dock_element);

    if let Some(notice) = app.notice.as_ref() {
        root = root.child(super::controls::stage_notice_overlay(
            photo.left as f32,
            photo.top as f32,
            stage_w,
            stage_h,
            notice,
        ));
    }

    root.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_slots_shrink_instead_of_overlapping_dock_controls() {
        assert_eq!(empty_slot_count(960.0), 6);
        assert_eq!(empty_slot_count(900.0), 6);
        assert!(empty_slot_count(700.0) <= 4);
        assert_eq!(empty_slot_count(320.0), 0);
    }
}
