//! Windows GPUI rendering for the original Flutter minimal floating viewer.
//! Geometry comes from layout::minimal; this module owns only the transparent
//! photo stage, its ghost controls and the attached same-width rail.

use gpui::{
    AnyElement, Context, FontWeight, MouseButton, SharedString, Window, WindowControlArea, div,
    img, linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba,
};

use super::controls::{
    EXHIBITION_INDICATOR, EXHIBITION_INK, EXHIBITION_MUTED, Glyph, HOVER_CHAMPAGNE,
    TITLEBAR_CONTROL_HOVER_FILL, TITLEBAR_CONTROL_IDLE_FILL, icon, photo_titlebar_button,
    round_button,
};
use super::thumbnail_hover::{ThumbnailSurface, thumbnail_shadow};
use super::{StillApp, trace};
use crate::i18n::{tfmt, tr};
use crate::settings;

// Photo-overlay controls reuse exhibition button material and ivory ink. The
// only local difference is the lighter hairline suited to the photo stage.
const PHOTO_GLASS_BORDER: u32 = 0xffffff21;
const PHOTO_GLASS_INK: u32 = (EXHIBITION_INK << 8) | 0xeb;
const PHOTO_GLASS_INK_HOVER: u32 = (EXHIBITION_INK << 8) | 0xff;

/// Minimal mode's top disclosure band. It covers the floating open pill,
/// compact mode tabs and the right-hand action/window controls with a little
/// vertical tolerance, while excluding the bottom thumbnail rail.
pub(super) const MINIMAL_TOP_REVEAL_HEIGHT: f32 = 72.0;
const MINIMAL_TOP_CONTROL_TOP: f32 = 19.0;
const MINIMAL_TOP_CONTROL_SIZE: f32 = 32.0;
const MINIMAL_AUXILIARY_ACTIONS_MIN_WIDTH: f32 = 620.0;

/// Slideshow and favorite shortcuts stay available from the photo context
/// menu. Only show their extra top buttons on a reasonably wide landscape or
/// square minimal stage; a portrait already spends its width on the open pill,
/// compact mode tabs and settings/window controls, so two more circles crowd
/// the photograph and its tabs. Exhibition owns a separate top control row.
fn minimal_show_auxiliary_actions(photo_width: f32, display_aspect: f64) -> bool {
    photo_width >= MINIMAL_AUXILIARY_ACTIONS_MIN_WIDTH && display_aspect >= 1.0
}

pub(super) fn minimal_top_band_contains(
    stage_left: f32,
    stage_top: f32,
    photo_w: f32,
    x: f32,
    y: f32,
) -> bool {
    x >= stage_left
        && x <= stage_left + photo_w.max(0.0)
        && y >= stage_top
        && y <= stage_top + MINIMAL_TOP_REVEAL_HEIGHT
}

pub(super) fn render_minimal(
    app: &mut StillApp,
    window: &mut Window,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    app.ensure_minimal_top_timer(cx);
    let viewport = window.viewport_size();
    let photo_mix = app.photo_transition_mix();
    if photo_mix >= 1.0 {
        app.photo_transition = None;
    } else {
        window.request_animation_frame();
    }
    if app.thumbnail_hover_is_animating() {
        window.request_animation_frame();
    }
    let spec = &app.photos[app.index];
    let display_aspect = app.view_orientation.oriented_aspect(spec.aspect());
    let layout = super::layout::minimal(
        viewport.width.as_f32() as f64,
        viewport.height.as_f32() as f64,
        display_aspect,
    );
    let photo = layout.photo;
    let dock = layout.dock;
    let (photo_w, photo_h) = (photo.width as f32, photo.height as f32);
    app.stage_metrics = Some(super::app::StageMetrics {
        logical_width: photo_w,
        dpi_scale: window.scale_factor(),
    });
    let bleed = super::shell::CONTENT_BLEED;
    // Opaque paint extends above and sideways beyond the visible photo so
    // GPUI's boundary sampling happens outside the final mask. It must stop at
    // the attached rail: even the matte-coloured bleed below the photo would
    // cover the rail's first rows and read as a horizontal seam between them.
    let paint_w = photo_w + bleed * 2.0;
    let paint_h = photo_h + bleed;
    app.clamp_pan(photo_w, photo_h);
    let zoom = app.zoom;
    let shown_w = photo_w * zoom;
    let shown_h = photo_h * zoom;
    let shown_left = (photo_w - shown_w) * 0.5 + app.pan_x;
    let shown_top = (photo_h - shown_h) * 0.5 + app.pan_y;
    let zoom_detail = app.ensure_zoom_view(photo_w, photo_h, window.scale_factor(), 0.0, cx);
    let playback_image = app.current_playback_image();
    let playback_active = playback_image.is_some();
    let main_image = playback_image.unwrap_or_else(|| {
        app.full_frames[app.index]
            .as_ref()
            .unwrap_or(&app.thumbs[app.index])
            .clone()
    });
    let stage_left = photo.left as f32;
    let stage_top = photo.top as f32;
    let previous_photo = if photo_mix < 1.0 {
        app.photo_transition.as_ref().map(|transition| {
            let previous_layout = super::layout::minimal(
                viewport.width.as_f32() as f64,
                viewport.height.as_f32() as f64,
                app.photos[transition.index].aspect(),
            );
            (transition.image.clone(), previous_layout.photo)
        })
    } else {
        None
    };

    let mut root = div()
        .id("still-minimal-root")
        .role(gpui::Role::Application)
        .aria_label(tr("静帧 STILL 极简看图"))
        .track_focus(&app.focus_handle)
        .on_action(cx.listener(StillApp::previous))
        .on_action(cx.listener(StillApp::next))
        .on_action(cx.listener(StillApp::zoom_in))
        .on_action(cx.listener(StillApp::zoom_out))
        .on_action(cx.listener(StillApp::reset_zoom))
        .on_action(cx.listener(StillApp::toggle_actual_size_action))
        .on_action(cx.listener(StillApp::rotate_clockwise_action))
        .on_action(cx.listener(StillApp::flip_horizontal_action))
        .on_action(cx.listener(StillApp::flip_vertical_action))
        .on_action(cx.listener(StillApp::reset_orientation_action))
        .on_action(cx.listener(StillApp::toggle_favorite))
        .on_action(cx.listener(StillApp::toggle_slideshow_action))
        .on_action(cx.listener(StillApp::toggle_favorites_only_action))
        .on_action(cx.listener(StillApp::toggle_hdr_original_action))
        .on_action(cx.listener(StillApp::close_settings_action))
        .on_mouse_move(cx.listener(move |this, event, _window, cx| {
            this.on_minimal_mouse_move(event, stage_left, stage_top, photo_w, cx)
        }))
        .relative()
        .size_full()
        .text_color(rgb(0xf5f2e8));

    let stage = div()
        .id("minimal-photo-stage")
        .absolute()
        .left(px(stage_left - bleed))
        .top(px(stage_top - bleed))
        .w(px(paint_w))
        .h(px(paint_h))
        // Rectangular GPUI clipping keeps zoomed media inside the stage. The
        // presentation pass supplies the only rounded 12px outer silhouette.
        .overflow_hidden()
        .occlude()
        .bg(rgb(0x10241f))
        .opacity(photo_mix.clamp(0.0, 1.0))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(StillApp::on_photo_mouse_down),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(StillApp::on_photo_right_click),
        )
        .on_mouse_move(cx.listener(move |this, event, window, cx| {
            this.on_minimal_mouse_move(event, stage_left, stage_top, photo_w, cx);
            this.on_photo_mouse_move(event, window, cx);
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(StillApp::stop_drag))
        .on_mouse_up_out(MouseButton::Left, cx.listener(StillApp::stop_drag))
        .on_scroll(cx.listener(StillApp::on_scroll))
        .child(if let Some(detail) = zoom_detail {
            div()
                .absolute()
                .left(px(bleed))
                .top(px(bleed))
                .w(px(photo_w))
                .h(px(photo_h))
                .child(img(detail).size_full().object_fit(gpui::ObjectFit::Fill))
                .into_any_element()
        } else {
            div()
                .absolute()
                .left(px(bleed + shown_left))
                .top(px(bleed + shown_top))
                .w(px(shown_w))
                .h(px(shown_h))
                .child(img(main_image).size_full().object_fit(if playback_active {
                    gpui::ObjectFit::Contain
                } else {
                    gpui::ObjectFit::Fill
                }))
                .into_any_element()
        });
    // No reading veil or colour scrim is painted over the minimal photo.
    // The original pixels must stay unfiltered from top to bottom: white
    // paper and watermark strips previously turned grey/green under the
    // inherited top 0x030f0c33 and bottom 0x030f0c99 gradients. Top controls
    // own their glass fills and the acrylic rail is attached below the
    // photo, so neither needs a mask over the image itself.

    // Photo overlays are intentionally empty: only the functional open pill
    // and the bottom rail copy remain outside the image pixels.
    if let Some((previous_image, previous_rect)) = previous_photo {
        root = root.child(
            div()
                .absolute()
                .left(px(previous_rect.left as f32))
                .top(px(previous_rect.top as f32))
                .w(px(previous_rect.width as f32))
                .h(px(previous_rect.height as f32))
                .rounded(px(super::shell::MINIMAL_CORNER_RADIUS))
                .overflow_hidden()
                .opacity((1.0 - photo_mix).clamp(0.0, 1.0))
                .child(
                    img(previous_image)
                        .size_full()
                        .object_fit(gpui::ObjectFit::Fill),
                ),
        );
    }
    root = root.child(stage);
    let show_top_controls =
        !app.settings.committed.minimal_auto_hide_top || app.minimal_top_visible;
    // The open pill is a sibling above the photo stage, not its child: the
    // stage's on_mouse_down would otherwise also run on the same press and
    // start a window drag, swallowing the click. `.occlude()` keeps the
    // underlying stage out of the hit-test.
    if show_top_controls {
        root = root.child(
            div()
                .id("minimal-open-photo")
                .role(gpui::Role::Button)
                .aria_label(tr("打开图片"))
                .absolute()
                .left(px(stage_left + 20.0))
                .top(px(stage_top + MINIMAL_TOP_CONTROL_TOP))
                .h(px(MINIMAL_TOP_CONTROL_SIZE))
                .pl(px(10.0))
                .pr(px(13.0))
                .rounded_full()
                .bg(rgba(TITLEBAR_CONTROL_IDLE_FILL))
                .border_1()
                .border_color(rgba(PHOTO_GLASS_BORDER))
                .hover(|style| {
                    style
                        .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                        .text_color(rgba(PHOTO_GLASS_INK_HOVER))
                })
                .flex()
                .items_center()
                .gap(px(7.0))
                .cursor_pointer()
                .occlude()
                .text_size(px(9.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba(PHOTO_GLASS_INK))
                .child(icon(&app.icons, Glyph::Plus, 12.0, 0.96))
                .child(tr("打开图片"))
                .on_click(cx.listener(StillApp::open_click)),
        );
    }

    // Original ghost action group: settings (32), gap7, then three 32px
    // window controls with gap6, all inset 23px from the photo's right edge.
    if show_top_controls {
        let actions_right = stage_left + photo_w - 23.0;
        let settings_left = actions_right - 147.0;
        let favorite_left = settings_left - 38.0;
        let slideshow_left = settings_left - 74.0;
        let show_auxiliary_actions = minimal_show_auxiliary_actions(photo_w, display_aspect);
        // Open pill, compact tabs, settings and window circles all share the
        // same 32px box and top edge. Keeping the top offset in one constant
        // prevents one group from drifting a few pixels below the others.
        let actions_top = stage_top + MINIMAL_TOP_CONTROL_TOP;
        let drag_left = stage_left + 137.0;
        let drag_anchor = if show_auxiliary_actions {
            slideshow_left
        } else {
            settings_left
        };
        let drag_width = drag_anchor - 12.0 - drag_left;
        if drag_width > 1.0 {
            root = root.child(
                div()
                    .id("minimal-titlebar-drag")
                    .absolute()
                    .left(px(drag_left))
                    .top(px(stage_top))
                    .w(px(drag_width))
                    .h(px(58.0))
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(StillApp::titlebar_mouse_down),
                    ),
            );
        }

        root = root.child(
            photo_titlebar_button(
                "minimal-settings-button",
                Glyph::Settings,
                &app.icons,
                MINIMAL_TOP_CONTROL_SIZE,
                15.0,
            )
            .aria_label(tr("打开设置"))
            .absolute()
            .left(px(settings_left))
            .top(px(actions_top))
            .on_click(cx.listener(StillApp::open_settings_click)),
        );
        if show_auxiliary_actions {
            root = root
                .child(
                    photo_titlebar_button(
                        "minimal-favorite-button",
                        if app.favorites.get(app.index).copied().unwrap_or(false) {
                            Glyph::HeartFilled
                        } else {
                            Glyph::Heart
                        },
                        &app.icons,
                        MINIMAL_TOP_CONTROL_SIZE,
                        15.0,
                    )
                    .aria_label(tr("收藏当前照片（F）"))
                    .absolute()
                    .left(px(favorite_left))
                    .top(px(actions_top))
                    .on_click(cx.listener(StillApp::toggle_favorite_click)),
                )
                .child(
                    photo_titlebar_button(
                        "minimal-slideshow-button",
                        Glyph::Play,
                        &app.icons,
                        MINIMAL_TOP_CONTROL_SIZE,
                        15.0,
                    )
                    .aria_label(tr("幻灯片播放（F5）"))
                    .absolute()
                    .left(px(slideshow_left))
                    .top(px(actions_top))
                    .on_click(cx.listener(StillApp::toggle_slideshow_click)),
                );
        }

        let controls_left = settings_left + 39.0;
        for (index, (glyph, label)) in [
            (Glyph::Minus, tr("最小化窗口")),
            (
                if window.is_maximized() {
                    Glyph::Restore
                } else {
                    Glyph::Maximize
                },
                if window.is_maximized() {
                    tr("还原窗口")
                } else {
                    tr("最大化窗口")
                },
            ),
            (Glyph::Close, tr("关闭窗口")),
        ]
        .into_iter()
        .enumerate()
        {
            let mut button = photo_titlebar_button(
                SharedString::from(format!("minimal-window-control-{index}")),
                glyph,
                &app.icons,
                MINIMAL_TOP_CONTROL_SIZE,
                16.0,
            )
            .aria_label(label)
            .absolute()
            .left(px(controls_left + index as f32 * 38.0))
            .top(px(actions_top));
            button = match index {
                0 => button.on_click(cx.listener(StillApp::minimize_click)),
                1 => button.on_click(cx.listener(StillApp::maximize_click)),
                _ => button.on_click(cx.listener(StillApp::close_window_click)),
            };
            root = root.child(button);
        }

        // Editorial brand tabs do not fit on a floating photo, so minimal mode
        // uses the same four labels in one compact glass capsule centred between
        // the open pill and the window controls.
        // 英文标签更长，胶囊按语言加宽；极窄照片仍按可用宽度夹取。
        let preferred_nav_width: f32 = if crate::i18n::is_en() { 252.0 } else { 186.0 };
        let nav_width = preferred_nav_width.min((photo_w - 284.0).max(118.0));
        let nav_left = stage_left + (photo_w - nav_width) * 0.5;
        root = root.child(super::mode_nav::compact_minimal_tabs(
            super::mode_nav::ModeNavActive::Minimal,
            nav_left,
            stage_top + MINIMAL_TOP_CONTROL_TOP,
            nav_width,
            cx,
        ));
    }

    root = root.child(render_rail(
        app,
        dock.left as f32,
        dock.top as f32,
        dock.width as f32,
        cx,
    ));
    if let Some(notice) = app.notice.as_ref() {
        root = root.child(super::controls::stage_notice_overlay(
            stage_left, stage_top, photo_w, photo_h, notice,
        ));
    }
    if let Some(menu) =
        super::context_menu::overlay(app, viewport.width.as_f32(), viewport.height.as_f32(), cx)
    {
        root = root.child(menu);
    }
    if let Some(export) =
        super::export::overlay(app, viewport.width.as_f32(), viewport.height.as_f32(), cx)
    {
        root = root.child(export);
    }
    root.into_any_element()
}

const RAIL_HEIGHT: f32 = 88.0;
const RAIL_PADDING: f32 = 18.0;
const RAIL_BUTTON_SIZE: f32 = 34.0;
const RAIL_BUTTON_GAP: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct MinimalRailLayout {
    show_intro: bool,
    show_controls: bool,
    show_prev_next: bool,
    show_open: bool,
    uniform_narrow: bool,
    thumb_w: f32,
    thumb_h: f32,
    thumb_gap: f32,
    display_count: usize,
    display_start: usize,
    strip_space: f32,
}

impl MinimalRailLayout {
    fn visible_width(&self) -> f32 {
        if self.display_count == 0 {
            0.0
        } else {
            self.display_count as f32 * self.thumb_w
                + self.display_count.saturating_sub(1) as f32 * self.thumb_gap
                + 8.0
        }
    }

    fn fits_horizontally(&self) -> bool {
        self.visible_width() <= self.strip_space + 0.01
    }
}

/// Layout for the attached minimal acrylic rail. It consumes the shared
/// committed preferences but never calls into the exhibition dock layout:
/// the rail is 88px high, its width follows the floating photograph and it
/// hides controls before it would sacrifice the selected thumbnail region.
#[cfg(test)]
fn minimal_rail_layout(
    inner: f32,
    count_total: usize,
    active_position: usize,
    preferences: &settings::ViewPreferences,
) -> MinimalRailLayout {
    minimal_rail_layout_with_history(inner, count_total, active_position, preferences, None)
}

fn minimal_rail_layout_with_history(
    inner: f32,
    count_total: usize,
    active_position: usize,
    preferences: &settings::ViewPreferences,
    previous_start: Option<usize>,
) -> MinimalRailLayout {
    let roomy = inner >= 760.0;
    let uniform_narrow = !roomy;
    let show_intro = preferences.tray_show_intro && roomy;
    let show_controls = preferences.tray_show_controls && inner >= 250.0;
    let show_prev_next = show_controls && preferences.tray_show_prev_next;
    let show_open = show_controls && if show_prev_next { inner >= 631.0 } else { true };
    let button_count = if show_controls {
        usize::from(show_prev_next) * 2 + usize::from(show_open)
    } else {
        0
    };
    let group_width = if button_count == 0 {
        0.0
    } else {
        button_count as f32 * RAIL_BUTTON_SIZE
            + button_count.saturating_sub(1) as f32 * RAIL_BUTTON_GAP
    };
    let controls_width = if !show_controls {
        0.0
    } else if uniform_narrow {
        group_width
    } else {
        // The roomy rail keeps the original 32px breathing gap before its
        // action group; the tight rail gives every spare pixel to thumbnails.
        32.0 + group_width
    };
    let intro_width = if show_intro { 121.0 } else { 0.0 };
    let strip_space = (inner - intro_width - controls_width).max(0.0);
    // Each hit target includes four transparent pixels on either side of the
    // baked rounded thumbnail. Those eight pixels are part of layout even
    // though the visible image gap is exactly the requested preference.
    let usable = (strip_space - 8.0).max(0.0);
    let preferred_w = f32::from(settings::canonical_tray_thumbnail_px(
        preferences.tray_thumbnail_width_px,
    ));
    let preferred_gap = f32::from(settings::canonical_tray_gap_px(
        preferences.tray_thumbnail_gap_px,
    ));
    let mut thumb_w = preferred_w;
    let mut thumb_gap = preferred_gap;
    let mut display_count = if count_total == 0 {
        0
    } else {
        (((usable + preferred_gap) / (preferred_w + preferred_gap)).floor() as usize)
            .min(count_total)
    };
    if count_total > 0 && display_count == 0 {
        let fitted = usable.min(preferred_w);
        if fitted >= f32::from(settings::TRAY_THUMBNAIL_MIN_PX) {
            thumb_w = fitted;
            thumb_gap = 0.0;
            display_count = 1;
        }
    }
    let display_start = if display_count == 0 || count_total <= display_count {
        0
    } else if let Some(previous) = previous_start.filter(|&start| {
        start <= count_total - display_count
            && active_position >= start
            && active_position < start + display_count
    }) {
        // Selecting a thumbnail that is already visible must leave the rail
        // window (and its pointer hit area) stationary. Only reaching a photo
        // outside the current window activates centering / edge-follow.
        previous
    } else if preferences.tray_auto_center {
        active_position
            .saturating_sub(display_count / 2)
            .min(count_total - display_count)
    } else {
        active_position
            .saturating_sub(display_count - 1)
            .min(count_total - display_count)
    };
    MinimalRailLayout {
        show_intro,
        show_controls,
        show_prev_next,
        show_open,
        uniform_narrow,
        thumb_w,
        thumb_h: settings::tray_thumbnail_height(thumb_w),
        thumb_gap,
        display_count,
        display_start,
        strip_space,
    }
}

fn minimal_indicator_gap(outer_h: f32) -> f32 {
    (10.0 - (outer_h - 56.0).max(0.0) * 0.45).max(6.0)
}

fn render_rail(
    app: &mut StillApp,
    left: f32,
    top: f32,
    width: f32,
    cx: &mut Context<StillApp>,
) -> impl IntoElement {
    const H: f32 = RAIL_HEIGHT;
    const PADDING: f32 = RAIL_PADDING;
    let all_indices: Vec<usize> = (0..app.thumbs.len())
        .filter(|index| !app.favorites_only || app.favorites.get(*index).copied().unwrap_or(false))
        .collect();
    let count_total = all_indices.len();
    let active_position = all_indices
        .iter()
        .position(|index| *index == app.index)
        .unwrap_or(0);
    let inner = (width - PADDING * 2.0).max(0.0);
    let rail_layout = minimal_rail_layout_with_history(
        inner,
        count_total,
        active_position,
        &app.settings.committed,
        app.minimal_tray_first,
    );
    if app.minimal_tray_first != Some(rail_layout.display_start) {
        app.minimal_tray_first = Some(rail_layout.display_start);
        trace(&format!(
            "minimal_tray_window first={} active_position={} total={} visible={}",
            rail_layout.display_start, active_position, count_total, rail_layout.display_count
        ));
    }
    debug_assert!(rail_layout.fits_horizontally());
    let show_intro = rail_layout.show_intro;
    let show_controls = rail_layout.show_controls;
    let show_prev_next = rail_layout.show_prev_next;
    let show_open = rail_layout.show_open;
    let uniform_narrow = rail_layout.uniform_narrow;
    let thumb_w = rail_layout.thumb_w;
    let thumb_h = rail_layout.thumb_h;
    let thumb_gap = rail_layout.thumb_gap;
    let display_count = rail_layout.display_count;
    let display_start = rail_layout.display_start;
    let indicator_gap = minimal_indicator_gap((thumb_h + 8.0).max(0.0));

    let bleed = super::shell::CONTENT_BLEED;
    // The final presentation pass evaluates the current photo's live mesh
    // material inside this contour. GPUI paints the clipped glass highlight,
    // text, controls and thumbnails over it without an opaque rail background.
    let mut rail = div()
        .id("minimal-attached-rail")
        .absolute()
        .left(px(left - bleed))
        .top(px(top - bleed))
        .w(px(width + bleed * 2.0))
        .h(px(H + bleed * 2.0))
        // The shared final pass owns both the photo and rail rounded contours.
        .overflow_hidden()
        .text_color(rgb(EXHIBITION_INK))
        .flex()
        .items_center()
        // Compensate the left paint bleed so flow content keeps its original
        // position and width inside the visible rail. Symmetric vertical bleed
        // preserves the original centre with `items_center`.
        .pl(px(PADDING + bleed))
        .pr(px(PADDING))
        // Keep the existing translucent glass highlight, but clip it to the
        // visible rail. Its translucent top edge otherwise lands one row
        // upward on the photograph's bottom row and reads as a bright seam.
        .child(
            div()
                .absolute()
                .left(px(bleed))
                .top(px(bleed + 1.0))
                .w(px(width))
                .h(px(H + 1.0))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .bg(linear_gradient(
                            180.0,
                            // A light milky base only; the final D3D11 pass owns the
                            // sharper Glassloom-style crest, halo and hue-preserving
                            // reflection, so the flow graphics remain readable.
                            linear_color_stop(rgba(0xffffff1a), 0.0),
                            linear_color_stop(rgba(0xffffff06), 1.0),
                        ))
                        .opacity(app.settings.committed.wall_glass.clamp(0.0, 1.0)),
                ),
        );

    if show_intro {
        rail = rail
            .child(
                div()
                    .w(px(104.0))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(14.0))
                            .line_height(px(15.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(tr(super::model::DOCK_EPIGRAPH)),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(7.0))
                            .line_height(px(8.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(EXHIBITION_MUTED))
                            .child(super::model::DOCK_EPIGRAPH_META),
                    ),
            )
            .child(div().w(px(17.0)).flex_shrink_0());
    }

    let wrapper_gap = (thumb_gap - 8.0).max(0.0);
    let mut strip = div()
        .id("minimal-thumbnail-strip")
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(wrapper_gap))
        .on_scroll(
            cx.listener(move |this, event: &gpui::ScrollEvent, _window, cx| {
                this.on_tray_scroll(
                    ThumbnailSurface::Minimal,
                    display_start,
                    display_count,
                    event,
                    cx,
                );
            }),
        );
    let displayed_indices: Vec<usize> = all_indices
        .iter()
        .skip(display_start)
        .take(display_count)
        .copied()
        .collect();
    app.ensure_visible_thumbnails(&displayed_indices, cx);
    let hover_amounts: Vec<f32> = displayed_indices
        .iter()
        .map(|index| app.thumbnail_hover_amount(ThumbnailSurface::Minimal, *index))
        .collect();
    for (slot, index) in displayed_indices.into_iter().enumerate() {
        let active = index == app.index;
        let thumb = app.thumbs[index].clone();
        let hover = hover_amounts[slot];
        let outer_w = thumb_w + 8.0;
        let outer_h = thumb_h + 8.0;
        let inner_w = thumb_w;
        let inner_h = thumb_h;
        let (shadow_y, shadow_blur, shadow_alpha) = thumbnail_shadow(active);
        strip = strip.child(
            div()
                .id(SharedString::from(format!("minimal-thumb-{index}")))
                .role(gpui::Role::Button)
                .aria_label(tfmt(
                    "查看 {}",
                    &[("", &super::model::photo_title(&app.photos[index]))],
                ))
                .relative()
                .top(px(if active { -4.0 } else { 0.0 }))
                .w(px(outer_w))
                .h(px(outer_h))
                .flex_shrink_0()
                .rounded(px(12.0))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    img(app.icons.thumbnail_ring(active))
                        .absolute()
                        .left_0()
                        .top_0()
                        .w(px(outer_w))
                        .h(px(outer_h)),
                )
                .when(hover > 0.001, |element| {
                    element.child(
                        img(app.icons.thumbnail_hover_ring())
                            .absolute()
                            .left_0()
                            .top_0()
                            .w(px(outer_w))
                            .h(px(outer_h))
                            .opacity(hover * if active { 0.55 } else { 1.0 }),
                    )
                })
                .child(
                    div()
                        .relative()
                        .top(px(-0.8 * hover))
                        .w(px(inner_w))
                        .h(px(inner_h))
                        .rounded(px(8.0))
                        .overflow_hidden()
                        .shadow(vec![
                            gpui::BoxShadow::new(
                                px(0.0),
                                px(shadow_y),
                                rgba(0x05171300 | shadow_alpha).into(),
                            )
                            .blur_radius(px(shadow_blur)),
                        ])
                        .child(
                            img(thumb)
                                .size_full()
                                .object_fit(gpui::ObjectFit::Cover)
                                .opacity(if active { 1.0 } else { 0.82 + 0.18 * hover }),
                        ),
                )
                .when(
                    app.settings.committed.tray_favorite_markers
                        && app.favorites.get(index).copied().unwrap_or(false),
                    |thumb| {
                        thumb.child(
                            div()
                                .absolute()
                                .right(px(-2.0))
                                .top(px(-2.0))
                                .size(px(17.0))
                                .rounded_full()
                                .border_1()
                                .border_color(rgba(0xf5f2e83d))
                                .bg(rgba(0x0d1418e8))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(img(app.icons.image(Glyph::HeartFilled)).size(px(9.0))),
                        )
                    },
                )
                .when(active || hover > 0.001, |thumb| {
                    let indicator_width = 24.0;
                    let indicator_alpha = (hover * 220.0).round().clamp(0.0, 255.0) as u32;
                    thumb.child(
                        div()
                            .absolute()
                            .left(px((outer_w - indicator_width) * 0.5))
                            .top(px(outer_h + indicator_gap))
                            .w(px(indicator_width))
                            .h(px(2.0))
                            .rounded_full()
                            .bg(if active {
                                rgb(EXHIBITION_INDICATOR)
                            } else {
                                rgba((HOVER_CHAMPAGNE << 8) | indicator_alpha)
                            }),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| this.select(index, cx)))
                .on_hover(cx.listener(move |this, hovered, _window, cx| {
                    this.on_thumbnail_hover(ThumbnailSurface::Minimal, index, hovered, cx)
                })),
        );
    }
    rail = rail.child(strip);

    if show_controls {
        if !uniform_narrow {
            rail = rail.child(div().w(px(32.0)).flex_shrink_0());
        }
        let mut controls = div()
            .relative()
            .top(px(4.0))
            .flex()
            .items_center()
            .gap(px(RAIL_BUTTON_GAP))
            .flex_shrink_0();
        let mut buttons = Vec::with_capacity(3);
        if show_prev_next {
            buttons.push((Glyph::ChevronLeft, tr("上一张"), 15.0, 0usize));
            buttons.push((Glyph::ChevronRight, tr("下一张"), 15.0, 1usize));
        }
        if show_open {
            buttons.push((Glyph::Plus, tr("打开图片"), 17.0, 2usize));
        }
        for (glyph, label, icon_size, action) in buttons {
            let mut button = round_button(
                SharedString::from(format!("minimal-rail-control-{action}")),
                glyph,
                &app.icons,
                RAIL_BUTTON_SIZE,
                icon_size,
                false,
            )
            .aria_label(label);
            button = match action {
                0 => button.on_click(cx.listener(StillApp::previous_click)),
                1 => button.on_click(cx.listener(StillApp::next_click)),
                _ => button.on_click(cx.listener(StillApp::open_click)),
            };
            controls = controls.child(button);
        }
        rail = rail.child(controls);
    }
    rail
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_disclosure_band_covers_controls_but_not_photo_body_or_rail() {
        assert!(minimal_top_band_contains(100.0, 40.0, 800.0, 100.0, 40.0));
        assert!(minimal_top_band_contains(100.0, 40.0, 800.0, 900.0, 112.0));
        assert!(minimal_top_band_contains(100.0, 40.0, 800.0, 460.0, 70.0));
        assert!(!minimal_top_band_contains(100.0, 40.0, 800.0, 99.0, 70.0));
        assert!(!minimal_top_band_contains(100.0, 40.0, 800.0, 901.0, 70.0));
        assert!(!minimal_top_band_contains(100.0, 40.0, 800.0, 460.0, 39.0));
        assert!(!minimal_top_band_contains(100.0, 40.0, 800.0, 460.0, 113.0));
    }

    #[test]
    fn minimal_rail_geometry_survives_every_thumbnail_and_gap_extreme() {
        for rail_width in [
            100.0f32, 130.0, 180.0, 220.0, 280.0, 400.0, 600.0, 759.0, 760.0, 900.0, 1400.0,
        ] {
            let inner = rail_width - RAIL_PADDING * 2.0;
            for width_px in [44u16, 73, 92] {
                for gap_px in [8u16, 12, 24] {
                    let mut preferences = settings::ViewPreferences::default();
                    preferences.tray_thumbnail_width_px = width_px;
                    preferences.tray_thumbnail_gap_px = gap_px;
                    for controls in [false, true] {
                        preferences.tray_show_controls = controls;
                        for active in [0usize, 5, 11, 31] {
                            let layout = minimal_rail_layout(inner, 32, active, &preferences);
                            assert!(
                                layout.fits_horizontally(),
                                "rail={rail_width} width={width_px} gap={gap_px} count={} strip={} used={}",
                                layout.display_count,
                                layout.strip_space,
                                layout.visible_width()
                            );
                            assert!(layout.display_count <= 32);
                            if layout.display_count > 0 {
                                assert!(
                                    layout.thumb_w >= f32::from(settings::TRAY_THUMBNAIL_MIN_PX)
                                );
                                assert!(layout.thumb_w <= f32::from(width_px));
                                if rail_width >= 180.0 {
                                    assert_eq!(layout.thumb_w, f32::from(width_px));
                                }
                                assert!(
                                    (layout.thumb_h
                                        - settings::tray_thumbnail_height(layout.thumb_w))
                                    .abs()
                                        < 0.001
                                );
                                let outer_h = layout.thumb_h + 8.0;
                                assert!(
                                    outer_h <= RAIL_HEIGHT - 8.0,
                                    "outer ring must leave breathing room"
                                );
                                let base_top = (RAIL_HEIGHT - outer_h) * 0.5;
                                let gap = minimal_indicator_gap(outer_h);
                                let inactive_hover_bottom = base_top + outer_h + gap + 2.0;
                                assert!(
                                    inactive_hover_bottom <= RAIL_HEIGHT + 0.01,
                                    "width={width_px} outer_h={outer_h} gap={gap} bottom={inactive_hover_bottom}"
                                );
                                assert!(base_top - 4.0 + outer_h + gap + 2.0 <= RAIL_HEIGHT + 0.01);
                            }
                            if layout.display_count > 1 {
                                assert_eq!(layout.thumb_gap, f32::from(gap_px));
                            }
                            if layout.display_count < 32 {
                                let visible_end = layout.display_start + layout.display_count;
                                assert!(visible_end <= 32);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn minimal_auto_center_only_moves_the_tray_window() {
        let mut centered = settings::ViewPreferences::default();
        centered.tray_show_intro = false;
        centered.tray_show_controls = false;
        let mut trailing = centered.clone();
        trailing.tray_auto_center = false;

        let centered_layout = minimal_rail_layout(1000.0, 20, 9, &centered);
        assert_eq!(centered_layout.display_count, 11);
        assert_eq!(centered_layout.display_start, 4);
        assert_eq!(9 - centered_layout.display_start, 5);

        let trailing_layout = minimal_rail_layout(1000.0, 20, 9, &trailing);
        assert_eq!(trailing_layout.display_count, centered_layout.display_count);
        assert_eq!(trailing_layout.display_start, 0);
        assert_eq!(trailing_layout.thumb_w, centered_layout.thumb_w);
        assert_eq!(trailing_layout.thumb_gap, centered_layout.thumb_gap);

        // Reaching the end is clamped to the last complete tray window in
        // both policies; neither can address a non-existent slot.
        assert_eq!(
            minimal_rail_layout(1000.0, 20, 19, &centered).display_start,
            9
        );
        assert_eq!(
            minimal_rail_layout(1000.0, 20, 19, &trailing).display_start,
            9
        );
    }

    #[test]
    fn minimal_click_inside_window_keeps_hover_target_stationary() {
        let mut preferences = settings::ViewPreferences::default();
        preferences.tray_show_intro = false;
        preferences.tray_show_controls = false;
        preferences.tray_thumbnail_width_px = 73;
        preferences.tray_thumbnail_gap_px = 16;
        let before = minimal_rail_layout_with_history(1000.0, 20, 9, &preferences, Some(4));
        assert_eq!(before.display_count, 11);
        assert_eq!(before.display_start, 4);

        // Pointer selects any already visible tile; no hover/active target
        // may slide to a different slot beneath the stationary pointer.
        for active in before.display_start..before.display_start + before.display_count {
            let clicked = minimal_rail_layout_with_history(
                1000.0,
                20,
                active,
                &preferences,
                Some(before.display_start),
            );
            assert_eq!(clicked.display_start, 4, "active={active}");
        }
        let next = minimal_rail_layout_with_history(1000.0, 20, 15, &preferences, Some(4));
        assert_eq!(next.display_start, 9);
    }

    #[test]
    fn portrait_minimal_top_omits_play_and_favorite_only_for_auxiliary_actions() {
        // A wide-enough portrait that previously crossed photo_width>=620.
        assert!(!minimal_show_auxiliary_actions(656.0, 0.9));
        assert!(!minimal_show_auxiliary_actions(700.0, 0.667));
        // Landscape and square stages keep them once there is room.
        assert!(minimal_show_auxiliary_actions(620.0, 1.0));
        assert!(minimal_show_auxiliary_actions(900.0, 1.5));
        // Narrow landscape already hid them before this change.
        assert!(!minimal_show_auxiliary_actions(619.0, 1.5));
    }

    #[test]
    fn minimal_top_controls_share_one_geometry_centerline() {
        // Open pill, compact mode tabs, settings and window buttons all use
        // this same 32px box at the same top offset.
        assert_eq!(MINIMAL_TOP_CONTROL_TOP, 19.0);
        assert_eq!(MINIMAL_TOP_CONTROL_SIZE, 32.0);
        let center_y = MINIMAL_TOP_CONTROL_TOP + MINIMAL_TOP_CONTROL_SIZE * 0.5;
        assert_eq!(center_y, 35.0);
        assert!(center_y * 2.0 < MINIMAL_TOP_REVEAL_HEIGHT);
    }
}
