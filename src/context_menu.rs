//! Glass context menu shown over the photograph.

use crate::i18n::tr;
use gpui::{AnyElement, Context, IntoElement, MouseButton, div, prelude::*, px, rgba};

use crate::app::{ContextAction, ContextMenuTarget, StillApp};
use crate::controls::{EXHIBITION_ACCENT, EXHIBITION_INK, TITLEBAR_CONTROL_HOVER_FILL};

// Compact ink-glass menu. Width and outer chrome are reduced to roughly
// two-thirds of the old 230px / 18px-radius panel. Rows use 26px: the original
// 38px felt too tall and a half-height 19px was too cramped. Text is 10px on
// a 15px line box.
const MENU_WIDTH: f32 = 154.0;
const PANEL_RADIUS: f32 = 12.0;
const PANEL_PADDING_Y: f32 = 5.0;
const PANEL_EDGE_MARGIN: f32 = 8.0;
const PANEL_HORIZONTAL_ALLOWANCE: f32 = 12.0;
const ITEM_HEIGHT: f32 = 26.0;
const ITEM_MARGIN_X: f32 = 4.0;
const ITEM_PADDING_X: f32 = 8.0;
const ITEM_RADIUS: f32 = 7.0;
const ITEM_FONT_SIZE: f32 = 10.0;
const ITEM_LINE_HEIGHT: f32 = 15.0;
const SEPARATOR_MARGIN_X: f32 = 7.0;
const SEPARATOR_MARGIN_Y: f32 = 3.0;
const SEPARATOR_HEIGHT: f32 = 1.0;
const SEPARATOR_SPACE: f32 = SEPARATOR_MARGIN_Y * 2.0 + SEPARATOR_HEIGHT;

fn panel_height(item_count: usize, separator_count: usize) -> f32 {
    item_count as f32 * ITEM_HEIGHT
        + separator_count as f32 * SEPARATOR_SPACE
        + PANEL_PADDING_Y * 2.0
}

fn clamped_origin(
    menu_x: f32,
    menu_y: f32,
    viewport_width: f32,
    viewport_height: f32,
    menu_height: f32,
) -> (f32, f32) {
    let left = menu_x
        .min(viewport_width - MENU_WIDTH - PANEL_HORIZONTAL_ALLOWANCE)
        .max(PANEL_EDGE_MARGIN);
    let top = menu_y
        .min((viewport_height - menu_height - PANEL_EDGE_MARGIN).max(PANEL_EDGE_MARGIN))
        .max(PANEL_EDGE_MARGIN);
    (left, top)
}

fn separator() -> gpui::Div {
    div()
        .mx(px(SEPARATOR_MARGIN_X))
        .my(px(SEPARATOR_MARGIN_Y))
        .h(px(SEPARATOR_HEIGHT))
        .bg(rgba((EXHIBITION_INK << 8) | 0x1f))
}

fn menu_item(
    id: &'static str,
    label: &'static str,
    action: ContextAction,
    accent: bool,
    danger: bool,
    cx: &mut Context<StillApp>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .h(px(ITEM_HEIGHT))
        .mx(px(ITEM_MARGIN_X))
        .px(px(ITEM_PADDING_X))
        .rounded(px(ITEM_RADIUS))
        .cursor_pointer()
        .occlude()
        .flex()
        .items_center()
        .text_size(px(ITEM_FONT_SIZE))
        .line_height(px(ITEM_LINE_HEIGHT))
        .font_weight(if accent {
            gpui::FontWeight::MEDIUM
        } else {
            gpui::FontWeight::NORMAL
        })
        .text_color(if danger {
            rgba(0xffb4a4eb)
        } else if accent {
            rgba((EXHIBITION_ACCENT << 8) | 0xff)
        } else {
            rgba((EXHIBITION_INK << 8) | 0xed)
        })
        // 静止时完全透明：整张菜单只保留一层外框。悬停仅给当前一行
        // 一块灰青高光，不再为每一行绘制独立深色圆角框。
        .bg(rgba(0x00000000))
        .hover(|style| {
            style
                .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                .text_color(rgba((EXHIBITION_INK << 8) | 0xff))
        })
        .child(label)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.perform_context_action(action, window, cx);
        }))
}

fn item(
    id: &'static str,
    label: &'static str,
    action: ContextAction,
    accent: bool,
    cx: &mut Context<StillApp>,
) -> gpui::Stateful<gpui::Div> {
    menu_item(id, label, action, accent, false, cx)
}

fn danger_item(
    id: &'static str,
    label: &'static str,
    action: ContextAction,
    cx: &mut Context<StillApp>,
) -> gpui::Stateful<gpui::Div> {
    menu_item(id, label, action, false, true, cx)
}

pub(super) fn overlay(
    app: &StillApp,
    width: f32,
    height: f32,
    cx: &mut Context<StillApp>,
) -> Option<AnyElement> {
    let menu = app.context_menu?;
    if let ContextMenuTarget::Album(selection) = menu.target {
        let imported = matches!(selection, crate::album::AlbumSelection::Imported(_));
        let item_count = if imported { 2 } else { 1 };
        let menu_h = panel_height(item_count, usize::from(imported));
        let (left, top) = clamped_origin(menu.x, menu.y, width, height, menu_h);
        let mut panel = div()
            .id("album-context-menu")
            .role(gpui::Role::Group)
            .aria_label(tr("相册菜单"))
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(MENU_WIDTH))
            .py(px(PANEL_PADDING_Y))
            .rounded(px(PANEL_RADIUS))
            .border_1()
            .border_color(rgba((EXHIBITION_INK << 8) | 0x38))
            .bg(rgba(0x182024f7))
            .occlude()
            .flex()
            .flex_col()
            .child(item(
                "album-context-open",
                tr("打开相册"),
                ContextAction::OpenAlbum,
                false,
                cx,
            ));
        if imported {
            panel = panel.child(separator()).child(danger_item(
                "album-context-delete",
                tr("删除相册"),
                ContextAction::DeleteAlbum,
                cx,
            ));
        }
        return Some(
            div()
                .id("context-menu-layer")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .child(
                    div()
                        .id("context-menu-dismiss")
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, cx.listener(StillApp::close_context_menu))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(StillApp::close_context_menu),
                        ),
                )
                .child(panel)
                .into_any_element(),
        );
    }
    let ContextMenuTarget::Photo { index } = menu.target else {
        return None;
    };
    let has_hdr = app.hdr_original_available(index);
    let oriented = !app.view_orientation.is_identity();
    // Fourteen fixed entries after removing the redundant Image Info command.
    let item_count = 14 + usize::from(has_hdr) + usize::from(oriented);
    let menu_h = panel_height(item_count, 3);
    let (left, top) = clamped_origin(menu.x, menu.y, width, height, menu_h);
    let mut panel = div()
        .id("photo-context-menu")
        .role(gpui::Role::Group)
        .aria_label(tr("图片菜单"))
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(MENU_WIDTH))
        .max_h(px((height - PANEL_EDGE_MARGIN * 2.0).max(240.0)))
        .overflow_y_scroll()
        .py(px(PANEL_PADDING_Y))
        .rounded(px(PANEL_RADIUS))
        .border_1()
        .border_color(rgba((EXHIBITION_INK << 8) | 0x38))
        .bg(rgba(0x182024f7))
        .occlude()
        .flex()
        .flex_col()
        .child(item(
            "context-fullscreen",
            if app.image_only.is_some() {
                tr("退出全屏")
            } else {
                tr("全屏查看")
            },
            ContextAction::ToggleFullscreen,
            false,
            cx,
        ))
        .child(item(
            "context-slideshow",
            if app.slideshow.active {
                tr("停止幻灯片")
            } else {
                tr("幻灯片播放（F5）")
            },
            ContextAction::ToggleSlideshow,
            false,
            cx,
        ))
        .child(item(
            "context-fit",
            tr("适应窗口"),
            ContextAction::ResetView,
            false,
            cx,
        ))
        .child(item(
            "context-actual-size",
            if app.zoom_100_active {
                tr("实际大小 100% · 返回")
            } else {
                tr("实际大小 100%（1）")
            },
            ContextAction::ActualSize,
            app.zoom_100_active,
            cx,
        ))
        .child(item(
            "context-rotate",
            tr("顺时针旋转 90°（R）"),
            ContextAction::RotateClockwise,
            false,
            cx,
        ))
        .child(item(
            "context-flip-horizontal",
            tr("水平翻转（X）"),
            ContextAction::FlipHorizontal,
            false,
            cx,
        ))
        .child(item(
            "context-flip-vertical",
            tr("垂直翻转（Y）"),
            ContextAction::FlipVertical,
            false,
            cx,
        ));
    if oriented {
        panel = panel.child(item(
            "context-reset-orientation",
            tr("重置查看方向"),
            ContextAction::ResetOrientation,
            false,
            cx,
        ));
    }
    if has_hdr {
        panel = panel.child(item(
            "context-original-hdr",
            tr("原始 HDR"),
            ContextAction::OriginalHdr,
            true,
            cx,
        ));
    }
    panel = panel
        .child(separator())
        .child(item(
            "context-favorite",
            if app.favorites.get(index).copied().unwrap_or(false) {
                tr("取消收藏（F）")
            } else {
                tr("收藏当前照片（F）")
            },
            ContextAction::ToggleFavorite,
            false,
            cx,
        ))
        .child(item(
            "context-favorites-only",
            if app.favorites_only {
                tr("显示全部照片")
            } else {
                tr("只看收藏（Ctrl+F）")
            },
            ContextAction::ToggleFavoritesOnly,
            false,
            cx,
        ))
        .child(separator())
        .child(item(
            "context-save-copy",
            tr("另存副本与分享…"),
            ContextAction::SaveCopy,
            true,
            cx,
        ))
        .child(item(
            "context-copy-image",
            tr("复制图片"),
            ContextAction::CopyImage,
            false,
            cx,
        ))
        .child(item(
            "context-copy-file",
            tr("复制文件"),
            ContextAction::CopyFile,
            false,
            cx,
        ))
        .child(item(
            "context-copy-path",
            tr("复制文件路径"),
            ContextAction::CopyPath,
            false,
            cx,
        ))
        .child(separator())
        .child(item(
            "context-reveal",
            tr("在资源管理器中显示"),
            ContextAction::RevealFile,
            false,
            cx,
        ));

    Some(
        div()
            .id("context-menu-layer")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .child(
                div()
                    .id("context-menu-dismiss")
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, cx.listener(StillApp::close_context_menu))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(StillApp::close_context_menu),
                    ),
            )
            .child(panel)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_menu_balances_two_third_height_with_ten_pixel_text() {
        // Previous panel: 230px wide, 18px radius, 38px rows.
        assert!((MENU_WIDTH - 230.0 * 2.0 / 3.0).abs() <= 0.7);
        assert_eq!(PANEL_RADIUS, 12.0);
        assert_eq!(ITEM_HEIGHT, 26.0);
        assert_eq!(ITEM_FONT_SIZE, 10.0);
        assert_eq!(ITEM_LINE_HEIGHT, 15.0);
        assert!(ITEM_LINE_HEIGHT < ITEM_HEIGHT);
    }

    #[test]
    fn photo_and_album_panel_heights_follow_compact_rows() {
        // Ordinary photo: fourteen items and three separators.
        assert_eq!(panel_height(14, 3), 395.0);
        // Plus optional reset-orientation and original-HDR entries.
        assert_eq!(panel_height(16, 3), 447.0);
        // Album menu has no separators for one item; imported adds one.
        assert_eq!(panel_height(1, 0), 36.0);
        assert_eq!(panel_height(2, 1), 69.0);
    }

    #[test]
    fn compact_menu_stays_inside_viewport_and_flips_before_overflowing() {
        let normal_h = panel_height(14, 3);
        assert_eq!(
            clamped_origin(0.0, 0.0, 1600.0, 1000.0, normal_h),
            (8.0, 8.0)
        );
        assert_eq!(
            clamped_origin(10_000.0, 10_000.0, 1600.0, 1000.0, normal_h),
            (1434.0, 597.0)
        );
        let (left, top) = clamped_origin(1_590.0, 990.0, 1600.0, 1000.0, normal_h);
        assert!(left + MENU_WIDTH <= 1600.0 - PANEL_EDGE_MARGIN + 0.001);
        assert!(top + normal_h <= 1000.0 - PANEL_EDGE_MARGIN + 0.001);
    }
}
