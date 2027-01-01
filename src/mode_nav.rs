//! Quick mode navigation shared by exhibition, minimal, album and wallpaper views.
//!
//! Exhibition and album use the editorial "brand + text tabs" treatment chosen
//! by the user; minimal has no brand strip, so it uses the same four text tabs
//! inside one compact floating glass capsule over the photograph.

use super::controls::{
    EXHIBITION_INDICATOR, EXHIBITION_INK, EXHIBITION_MUTED, TITLEBAR_CONTROL_IDLE_FILL,
};
use super::*;
use gpui::{Div, FontWeight, Role, Stateful, rgba};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ModeNavActive {
    Exhibition,
    Minimal,
    Album,
    Wallpaper,
}

fn text_tab(id: &'static str, label: &'static str, active: bool) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(tfmt("切换到{label}模式", &[("label", &label)]))
        .occlude()
        .cursor_pointer()
        .h(px(32.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .text_size(px(11.5))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            rgb(EXHIBITION_INK)
        } else {
            rgb(EXHIBITION_MUTED)
        })
        .hover(|style| style.text_color(rgb(EXHIBITION_INK)))
        .child(div().child(label))
        .child(div().w(px(22.0)).h(px(2.0)).rounded_full().bg(if active {
            rgba((EXHIBITION_INDICATOR << 8) | 0xff)
        } else {
            rgba(EXHIBITION_INDICATOR << 8)
        }))
}

/// Brand + vertical divider + text tabs, used by exhibition and album top bars.
pub(super) fn brand_tabs(active: ModeNavActive, cx: &mut Context<StillApp>) -> impl IntoElement {
    let tabs = div()
        .flex()
        .items_center()
        .gap(px(20.0))
        .child(
            text_tab(
                "mode-nav-exhibition",
                tr("展陈"),
                active == ModeNavActive::Exhibition,
            )
            .on_click(cx.listener(StillApp::nav_exhibition_click)),
        )
        .child(
            text_tab(
                "mode-nav-minimal",
                tr("精简"),
                active == ModeNavActive::Minimal,
            )
            .on_click(cx.listener(StillApp::nav_minimal_click)),
        )
        .child(
            text_tab("mode-nav-album", tr("相册"), active == ModeNavActive::Album)
                .on_click(cx.listener(StillApp::nav_album_click)),
        )
        .child(
            text_tab(
                "mode-nav-wallpaper",
                tr("壁纸"),
                active == ModeNavActive::Wallpaper,
            )
            .on_click(cx.listener(StillApp::nav_wallpaper_click)),
        );
    div()
        .flex()
        .items_center()
        .h(px(32.0))
        .gap(px(13.0))
        .child(
            div()
                .text_size(px(10.0))
                .font_weight(FontWeight::BOLD)
                .child(tr("静帧  STILL")),
        )
        .child(div().w(px(1.0)).h(px(16.0)).bg(rgba(0xffffff22)))
        .child(tabs)
}

fn compact_tab(id: &'static str, label: &'static str, active: bool, width: f32) -> Stateful<Div> {
    // 英文标签比双字中文长得多：窄胶囊里按可用格宽收紧字号，避免相邻标签叠字换行。
    let label_size = if crate::i18n::is_en() {
        (width / 5.6).clamp(7.0, 10.5)
    } else {
        10.5
    };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(tfmt("切换到{label}模式", &[("label", &label)]))
        .occlude()
        .cursor_pointer()
        .w(px(width))
        .h(px(26.0))
        .rounded_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(1.0))
        .text_size(px(label_size))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            rgb(EXHIBITION_INK)
        } else {
            rgb(EXHIBITION_MUTED)
        })
        .hover(|style| style.text_color(rgb(EXHIBITION_INK)))
        .child(div().whitespace_nowrap().child(label))
        .child(div().w(px(12.0)).h(px(1.5)).rounded_full().bg(if active {
            rgba((EXHIBITION_INDICATOR << 8) | 0xff)
        } else {
            rgba(EXHIBITION_INDICATOR << 8)
        }))
}

/// Compact floating fallback for minimal mode where no brand bar exists.
pub(super) fn compact_minimal_tabs(
    active: ModeNavActive,
    left: f32,
    top: f32,
    width: f32,
    cx: &mut Context<StillApp>,
) -> Stateful<Div> {
    let item_width = ((width - 10.0) / 4.0).max(24.0);
    div()
        .id("minimal-mode-nav")
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width))
        .h(px(32.0))
        .rounded_full()
        // The compact form of the exhibition brand tabs: quiet dark glass with
        // ivory active text and a near-white underline.
        .bg(rgba(TITLEBAR_CONTROL_IDLE_FILL))
        .border_1()
        .border_color(rgba(0xffffff30))
        .occlude()
        .flex()
        .items_center()
        .gap(px(1.0))
        .pl(px(4.0))
        .pr(px(4.0))
        .child(
            compact_tab(
                "minimal-mode-nav-exhibition",
                tr("展陈"),
                active == ModeNavActive::Exhibition,
                item_width,
            )
            .on_click(cx.listener(StillApp::nav_exhibition_click)),
        )
        .child(
            compact_tab(
                "minimal-mode-nav-minimal",
                tr("精简"),
                active == ModeNavActive::Minimal,
                item_width,
            )
            .on_click(cx.listener(StillApp::nav_minimal_click)),
        )
        .child(
            compact_tab(
                "minimal-mode-nav-album",
                tr("相册"),
                active == ModeNavActive::Album,
                item_width,
            )
            .on_click(cx.listener(StillApp::nav_album_click)),
        )
        .child(
            compact_tab(
                "minimal-mode-nav-wallpaper",
                tr("壁纸"),
                active == ModeNavActive::Wallpaper,
                item_width,
            )
            .on_click(cx.listener(StillApp::nav_wallpaper_click)),
        )
}
