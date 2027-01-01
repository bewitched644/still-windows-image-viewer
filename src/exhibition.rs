use super::controls::{
    EXHIBITION_ACCENT, EXHIBITION_INDICATOR, EXHIBITION_INK, EXHIBITION_MUTED, HOVER_CHAMPAGNE,
};
use super::thumbnail_hover::{ThumbnailSurface, thumbnail_shadow};
use super::*;
use gpui::prelude::*;

/// Rounded corner radius of the exhibition photo stage (logical px).
pub(super) const PHOTO_CORNER_RADIUS: f32 = 12.0;

const DOCK_CONTROL_SIZE: f32 = 34.0;
const DOCK_CONTROL_TOP: f32 = 37.0;
const DOCK_COMPACT_BUTTON_GAP: f64 = 8.0;
const DOCK_LEGACY_BUTTON_GAP: f64 = 14.0;
const DOCK_COMPACT_RIGHT_INSET: f64 = 16.0;
const DOCK_LEGACY_RIGHT_INSET: f64 = 20.0;
const DOCK_ZOOM_SLIDER_WIDTH: f32 = 112.0;
const DOCK_ZOOM_TRACK_PADDING: f32 = 8.0;
const DOCK_ZOOM_TRACK_WIDTH: f32 = DOCK_ZOOM_SLIDER_WIDTH - DOCK_ZOOM_TRACK_PADDING * 2.0;
const DOCK_ZOOM_TO_BUTTON_GAP: f32 = 12.0;
/// Horizontal geometry owned exclusively by the exhibition dock. Every value
/// is derived from the committed tray preferences and the dock's actual
/// width; the minimal attached rail has its own independent layout function.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ExhibitionTrayLayout {
    show_intro: bool,
    show_controls: bool,
    show_zoom_slider: bool,
    show_prev_next: bool,
    strip_x: f64,
    strip_width: f64,
    centered_left: f64,
    dock_buttons_x: f64,
    dock_buttons_step: f64,
    button_count: usize,
    visible_count: usize,
    first_visible: usize,
    thumb_w: f64,
    thumb_h: f64,
    gap: f64,
    outer_w: f64,
    outer_h: f64,
}

#[cfg(test)]
fn exhibition_tray_layout(
    dock: layout::RectF,
    total_count: usize,
    active_position: usize,
    preferences: &settings::ViewPreferences,
) -> ExhibitionTrayLayout {
    exhibition_tray_layout_with_history(dock, total_count, active_position, preferences, None)
}

fn exhibition_tray_layout_with_history(
    dock: layout::RectF,
    total_count: usize,
    active_position: usize,
    preferences: &settings::ViewPreferences,
    previous_first: Option<usize>,
) -> ExhibitionTrayLayout {
    let dock_inner = (dock.width - 40.0).max(0.0);
    // Keep the caption, thumbnail rail and controls anchored to the stable
    // dock rectangle. Changing the selected photograph never moves the dock.
    let show_intro = preferences.tray_show_intro && dock_inner >= 690.0;
    let show_controls = preferences.tray_show_controls && dock_inner >= 510.0;
    let show_zoom_slider = show_controls && dock_inner >= 919.5;
    let show_prev_next = show_controls && preferences.tray_show_prev_next;
    let button_count = if show_controls {
        usize::from(show_prev_next) * 2 + 1 // previous, next and open
    } else {
        0
    };
    let button_width = f64::from(DOCK_CONTROL_SIZE) * button_count as f64;
    let intro_width = if show_intro { 121.0 } else { 0.0 };
    let (controls_width, dock_buttons_x, dock_buttons_step) = if show_zoom_slider {
        let gaps = button_count.saturating_sub(1) as f64 * DOCK_COMPACT_BUTTON_GAP;
        let group_width = button_width + gaps;
        (
            // The slider sits 12px before the group and the group ends 16px
            // from the dock edge. 132px is that fixed chrome plus breathing
            // room between the slider hit area and the thumbnail strip.
            group_width + 132.0,
            dock.right() - DOCK_COMPACT_RIGHT_INSET - group_width,
            f64::from(DOCK_CONTROL_SIZE) + DOCK_COMPACT_BUTTON_GAP,
        )
    } else if show_controls {
        let gaps = button_count.saturating_sub(1) as f64 * DOCK_LEGACY_BUTTON_GAP;
        let group_width = button_width + gaps;
        (
            group_width + 32.0,
            dock.right() - DOCK_LEGACY_RIGHT_INSET - group_width,
            f64::from(DOCK_CONTROL_SIZE) + DOCK_LEGACY_BUTTON_GAP,
        )
    } else {
        (0.0, dock.right(), 0.0)
    };
    let strip_x = dock.left + 20.0 + intro_width;
    let strip_width = (dock_inner - intro_width - controls_width).max(1.0);

    let preferred_w = f64::from(settings::canonical_tray_thumbnail_px(
        preferences.tray_thumbnail_width_px,
    ));
    let preferred_gap = f64::from(settings::canonical_tray_gap_px(
        preferences.tray_thumbnail_gap_px,
    ));
    let mut thumb_w = preferred_w;
    let mut gap = preferred_gap;
    // Expose as many thumbnails as fit at the selected size. The dock never
    // squeezes a requested thumbnail below its setting; it reduces the number
    // of visible slots instead. A single oversized request on an unusually
    // narrow rail may shrink only as far as the available inner width.
    let mut visible_count = if total_count == 0 {
        0
    } else {
        (((strip_width + gap) / (thumb_w + gap)).floor() as usize).min(total_count)
    };
    if total_count > 0 && visible_count == 0 {
        let fitted = (strip_width - 8.0).min(preferred_w);
        if fitted >= f64::from(settings::TRAY_THUMBNAIL_MIN_PX) {
            thumb_w = fitted;
            gap = 0.0;
            visible_count = 1;
        }
    }
    let content_width = if visible_count == 0 {
        0.0
    } else {
        visible_count as f64 * thumb_w + visible_count.saturating_sub(1) as f64 * gap
    };
    let centered_left = ((strip_width - content_width) * 0.5).max(0.0);
    let first_visible = if visible_count == 0 || total_count <= visible_count {
        0
    } else if let Some(previous) = previous_first.filter(|&start| {
        start <= total_count - visible_count
            && active_position >= start
            && active_position < start + visible_count
    }) {
        // Pointer selection of an already visible tile must not move that
        // tile out from under the cursor. Re-centre only when navigation
        // reaches a photo outside the current visible window.
        previous
    } else if preferences.tray_auto_center {
        active_position
            .saturating_sub((visible_count - 1) / 2)
            .min(total_count - visible_count)
    } else {
        // Without auto-centering the window only advances when the selected
        // photo would leave it, keeping the active tile at the trailing edge.
        active_position
            .saturating_sub(visible_count - 1)
            .min(total_count - visible_count)
    };
    let thumb_h = f64::from(settings::tray_thumbnail_height(thumb_w as f32));
    ExhibitionTrayLayout {
        show_intro,
        show_controls,
        show_zoom_slider,
        show_prev_next,
        strip_x,
        strip_width,
        centered_left,
        dock_buttons_x,
        dock_buttons_step,
        button_count,
        visible_count,
        first_visible,
        thumb_w,
        thumb_h,
        gap,
        outer_w: thumb_w + 8.0,
        outer_h: thumb_h + 8.0,
    }
}

impl ExhibitionTrayLayout {
    fn content_width(&self) -> f64 {
        if self.visible_count == 0 {
            0.0
        } else {
            self.visible_count as f64 * self.thumb_w
                + self.visible_count.saturating_sub(1) as f64 * self.gap
        }
    }

    fn fits_horizontally(&self) -> bool {
        self.content_width() <= self.strip_width + 0.01
    }
}

fn exhibition_indicator_gap(outer_h: f32) -> f32 {
    (6.0 - (outer_h - 56.0).max(0.0) * 0.35).max(4.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ExhibitionThumbnailPresentation {
    slot: usize,
    index: usize,
    active: bool,
    hover: f32,
}

/// Hover only changes how an existing tile is painted. It must never move the
/// interactive node to another child position, because GPUI hit-testing and
/// accessibility order follow that position while the pointer is pressed.
fn exhibition_thumbnail_presentations(
    visible_indices: &[usize],
    active_index: usize,
    hover_amounts: &[f32],
) -> Vec<ExhibitionThumbnailPresentation> {
    visible_indices
        .iter()
        .copied()
        .zip(hover_amounts.iter().copied())
        .enumerate()
        .map(|(slot, (index, hover))| ExhibitionThumbnailPresentation {
            slot,
            index,
            active: index == active_index,
            hover,
        })
        .collect()
}

#[derive(Clone)]
struct DockZoomDrag {
    track_left: f32,
    track_width: f32,
}

impl gpui::Render for DockZoomDrag {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::Empty
    }
}

fn dock_zoom_slider(
    zoom_value: f32,
    left: f32,
    top: f32,
    track_left: f32,
    cx: &mut Context<StillApp>,
) -> gpui::Stateful<gpui::Div> {
    let fraction = zoom::zoom_slider_fraction(zoom_value);
    let active_width = DOCK_ZOOM_TRACK_WIDTH * fraction;
    let thumb_center = DOCK_ZOOM_TRACK_WIDTH * fraction;
    let track_top = (DOCK_CONTROL_SIZE - 3.0) * 0.5;
    let track_left_local = DOCK_ZOOM_TRACK_PADDING;
    let thumb_box = 16.0;
    let thumb_left = track_left_local + thumb_center - thumb_box * 0.5;
    let drag = DockZoomDrag {
        track_left,
        track_width: DOCK_ZOOM_TRACK_WIDTH,
    };
    div()
        .id("dock-zoom-slider")
        .role(gpui::Role::Slider)
        .aria_label(tr("拖动缩放照片"))
        .aria_numeric_value(zoom_value as f64)
        .aria_min_numeric_value(zoom::MIN_ZOOM as f64)
        .aria_max_numeric_value(zoom::MAX_ZOOM as f64)
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(DOCK_ZOOM_SLIDER_WIDTH))
        .h(px(DOCK_CONTROL_SIZE))
        .cursor_pointer()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseDownEvent, _window, cx| {
                let fraction = ((event.position.x.as_f32() - track_left) / DOCK_ZOOM_TRACK_WIDTH)
                    .clamp(0.0, 1.0);
                this.set_zoom_from_slider(fraction, cx);
            }),
        )
        .on_drag(drag, |drag, _, _, cx| {
            cx.stop_propagation();
            cx.new(|_| drag.clone())
        })
        .on_drag_move(cx.listener(
            move |this, event: &gpui::DragMoveEvent<DockZoomDrag>, _window, cx| {
                let drag = event.drag(cx);
                let fraction = ((event.event.position.x.as_f32() - drag.track_left)
                    / drag.track_width)
                    .clamp(0.0, 1.0);
                this.set_zoom_from_slider(fraction, cx);
            },
        ))
        .child(
            div()
                .absolute()
                .left(px(track_left_local))
                .top(px(track_top))
                .w(px(DOCK_ZOOM_TRACK_WIDTH))
                .h(px(3.0))
                .rounded_full()
                .bg(gpui::rgba((EXHIBITION_INK << 8) | 0x30)),
        )
        .when(active_width > 0.01, |slider| {
            slider.child(
                div()
                    .absolute()
                    .left(px(track_left_local))
                    .top(px(track_top))
                    .w(px(active_width))
                    .h(px(3.0))
                    .rounded_full()
                    .bg(gpui::rgba((EXHIBITION_ACCENT << 8) | 0xd9)),
            )
        })
        .child(
            div()
                .absolute()
                .left(px(thumb_left))
                .top(px((DOCK_CONTROL_SIZE - thumb_box) * 0.5))
                .size(px(thumb_box))
                .rounded_full()
                .bg(gpui::rgba((EXHIBITION_ACCENT << 8) | 0x26))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(10.0))
                        .rounded_full()
                        .bg(rgb(EXHIBITION_ACCENT))
                        .border_1()
                        .border_color(gpui::rgba(0xe8f3f5b8))
                        .shadow(vec![
                            gpui::BoxShadow::new(px(0.0), px(1.5), gpui::rgba(0x05101466).into())
                                .blur_radius(px(4.0)),
                        ]),
                ),
        )
}

/// 双击沉浸查看：全窗只保留一张按比例最大化的照片，不绘制任何文字、
/// 控件、底栏、墙面、信息卡或通知。再次双击由根节点捕获并恢复原状态。
pub(super) fn render_image_only(
    app: &mut StillApp,
    window: &mut Window,
    cx: &mut Context<StillApp>,
) -> gpui::AnyElement {
    let viewport = window.viewport_size();
    let width = viewport.width.as_f32().max(1.0);
    let height = viewport.height.as_f32().max(1.0);
    let aspect = app
        .view_orientation
        .oriented_aspect(app.photos[app.index].aspect()) as f32;
    let (base_w, base_h) = if width / height > aspect {
        (height * aspect, height)
    } else {
        (width, width / aspect)
    };
    app.stage_metrics = Some(super::app::StageMetrics {
        logical_width: base_w,
        dpi_scale: window.scale_factor(),
    });
    app.clamp_pan(base_w, base_h);
    let detail = app.ensure_zoom_view(base_w, base_h, window.scale_factor(), 0.0, cx);
    let fallback = app.full_frames[app.index]
        .as_ref()
        .unwrap_or(&app.thumbs[app.index])
        .clone();
    let mut root = div()
        .id("image-only-view")
        .role(gpui::Role::Image)
        .aria_label(tr("图片全屏查看"))
        .track_focus(&app.focus_handle)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(StillApp::on_image_only_mouse_down),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(StillApp::on_photo_right_click),
        )
        .on_mouse_move(cx.listener(StillApp::on_photo_mouse_move))
        .on_mouse_up(MouseButton::Left, cx.listener(StillApp::stop_drag))
        .on_mouse_up_out(MouseButton::Left, cx.listener(StillApp::stop_drag))
        .on_scroll(cx.listener(StillApp::on_scroll))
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
        .on_action(cx.listener(StillApp::close_settings_action))
        .occlude()
        .relative()
        .size_full()
        .overflow_hidden()
        .bg(rgb(0x04070b))
        .child(if let Some(detail) = detail {
            div()
                .absolute()
                .left(px((width - base_w) * 0.5))
                .top(px((height - base_h) * 0.5))
                .w(px(base_w))
                .h(px(base_h))
                .child(img(detail).size_full().object_fit(gpui::ObjectFit::Fill))
                .into_any_element()
        } else {
            let shown_w = base_w * app.zoom;
            let shown_h = base_h * app.zoom;
            div()
                .absolute()
                .left(px((width - shown_w) * 0.5 + app.pan_x))
                .top(px((height - shown_h) * 0.5 + app.pan_y))
                .w(px(shown_w))
                .h(px(shown_h))
                .child(
                    img(fallback)
                        .size_full()
                        .object_fit(gpui::ObjectFit::Contain),
                )
                .into_any_element()
        });
    if let Some(menu) = super::context_menu::overlay(app, width, height, cx) {
        root = root.child(menu);
    }
    if let Some(export) = super::export::overlay(app, width, height, cx) {
        root = root.child(export);
    }
    root.into_any_element()
}

impl StillApp {
    pub(super) fn render_exhibition(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let viewport = window.viewport_size();
        let width = viewport.width.as_f32();
        let height = viewport.height.as_f32();
        let photo_mix = self.photo_transition_mix();
        if photo_mix >= 1.0 {
            self.photo_transition = None;
        } else {
            window.request_animation_frame();
        }
        if self.thumbnail_hover_is_animating() {
            window.request_animation_frame();
        }
        let spec = &self.photos[self.index];
        let display_aspect = self.view_orientation.oriented_aspect(spec.aspect());
        let layout = layout::soft(
            width as f64,
            height as f64,
            window.is_maximized(),
            false,
            display_aspect,
        );
        let photo = layout.photo;
        let (photo_w, photo_h) = (photo.width as f32, photo.height as f32);
        self.clamp_pan(photo_w, photo_h);
        let zoom = self.zoom;
        self.stage_metrics = Some(super::app::StageMetrics {
            logical_width: photo_w,
            dpi_scale: window.scale_factor(),
        });
        let shown_w = photo_w * zoom;
        let shown_h = photo_h * zoom;
        let shown_left = photo.left as f32 + (photo_w - shown_w) * 0.5 + self.pan_x;
        let shown_top = photo.top as f32 + (photo_h - shown_h) * 0.5 + self.pan_y;
        let zoom_detail = self.ensure_zoom_view(
            photo_w,
            photo_h,
            window.scale_factor(),
            PHOTO_CORNER_RADIUS,
            cx,
        );
        let playback_image = self.current_playback_image();
        let playback_active = playback_image.is_some();
        let main_image = playback_image.unwrap_or_else(|| self.exhibition_main_image(photo_w));
        let previous_photo = if photo_mix < 1.0 {
            self.photo_transition.as_ref().map(|transition| {
                let previous_layout = layout::soft(
                    width as f64,
                    height as f64,
                    window.is_maximized(),
                    false,
                    self.photos[transition.index].aspect(),
                );
                (transition.image.clone(), previous_layout.photo)
            })
        } else {
            None
        };
        let dock = layout.dock;
        let warm = rgb(EXHIBITION_INK);
        let all_indices: Vec<usize> = (0..self.photos.len())
            .filter(|index| {
                !self.favorites_only || self.favorites.get(*index).copied().unwrap_or(false)
            })
            .collect();
        let total_count = all_indices.len();
        let active_position = all_indices
            .iter()
            .position(|index| *index == self.index)
            .unwrap_or(0);
        let tray = exhibition_tray_layout_with_history(
            dock,
            total_count,
            active_position,
            &self.settings.committed,
            self.exhibition_tray_first,
        );
        if self.exhibition_tray_first != Some(tray.first_visible) {
            self.exhibition_tray_first = Some(tray.first_visible);
            trace(&format!(
                "exhibition_tray_window first={} active_position={} total={} visible={}",
                tray.first_visible, active_position, total_count, tray.visible_count
            ));
        }
        debug_assert!(tray.fits_horizontally());
        let first_visible = tray.first_visible;
        let visible_indices: Vec<usize> = all_indices
            .into_iter()
            .skip(first_visible)
            .take(tray.visible_count)
            .collect();
        self.ensure_visible_thumbnails(&visible_indices, cx);
        let show_intro = tray.show_intro;
        let show_controls = tray.show_controls;
        let show_zoom_slider = tray.show_zoom_slider;
        let strip_x = tray.strip_x;
        let intro_left = 20.0;
        let centered_left = tray.centered_left;
        let dock_buttons_x = tray.dock_buttons_x;
        let dock_buttons_step = tray.dock_buttons_step;
        // The active thumbnail's visible top sits 22px below the dock origin.
        // Put the hairline at the vertical midpoint between the framed photo's
        // bottom and that top edge.
        let thumbnail_top = dock.top + 22.0;
        let divider_y = (photo.top + photo_h as f64 + thumbnail_top) / 2.0;
        let active_index = self.index;

        let settings_button_left = layout.panel.right() as f32 - 22.0 - 147.0;
        let favorite_button_left = settings_button_left - 40.0;
        let slideshow_button_left = settings_button_left - 80.0;
        let panel_w = layout.panel.width as f32;
        let panel_h = layout.panel.height as f32;
        // The wall is evaluated by the final D3D11 presentation pass beneath
        // this transparent GPUI surface. Photographs, cards, glyphs and the
        // dock's translucent controls retain their own alpha and blend over it.
        let panel_surface = div()
            .absolute()
            .left(px(layout.panel.left as f32))
            .top(px(layout.panel.top as f32))
            .w(px(panel_w))
            .h(px(panel_h));
        let mut root = div()
            .id("still-root")
            .role(gpui::Role::Application)
            .aria_label(tr("静帧 STILL 看图"))
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::previous))
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::reset_zoom))
            .on_action(cx.listener(Self::toggle_actual_size_action))
            .on_action(cx.listener(Self::rotate_clockwise_action))
            .on_action(cx.listener(Self::flip_horizontal_action))
            .on_action(cx.listener(Self::flip_vertical_action))
            .on_action(cx.listener(Self::reset_orientation_action))
            .on_action(cx.listener(Self::toggle_favorite))
            .on_action(cx.listener(Self::toggle_slideshow_action))
            .on_action(cx.listener(Self::toggle_favorites_only_action))
            .on_action(cx.listener(Self::toggle_hdr_original_action))
            .on_action(cx.listener(Self::close_settings_action))
            .relative()
            .size_full()
            .text_color(warm)
            .child(panel_surface)
            // Client-side drag backdrop: deliberately no WindowControlArea.
            // It must not turn the whole panel into a native HTCAPTION hit;
            // buttons added later receive the click, while empty wall/card
            // areas start the same posted drag from their own mouse handler.
            .child(
                div()
                    .id("exhibition-client-drag-surface")
                    .absolute()
                    .left(px(layout.panel.left as f32))
                    .top(px(layout.panel.top as f32))
                    .w(px(panel_w))
                    .h(px(panel_h))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::titlebar_mouse_down)),
            )
            .child(
                // Windows receives HTCAPTION for this top strip, so dragging
                // and double-click maximize use the native window manager.
                div()
                    .id("titlebar-drag")
                    .absolute()
                    // The old y=0..54 band was above panel.top and was
                    // transparent, so it never received mouse presses.
                    .left(px(layout.panel.left as f32 + 300.0))
                    .top(px(layout.panel.top as f32 + 8.0))
                    .w(px((slideshow_button_left
                        - 12.0
                        - (layout.panel.left as f32 + 300.0))
                        .max(1.0)))
                    .h(px(42.0))
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::titlebar_mouse_down)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(layout.panel.left as f32 + 38.0))
                    .top(px(layout.panel.top as f32 + 18.0))
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .child(super::mode_nav::brand_tabs(
                        super::mode_nav::ModeNavActive::Exhibition,
                        cx,
                    )),
            );
        root = root.child(
            titlebar_button("settings-button", Glyph::Settings, &self.icons, 32.0, 15.0)
                .aria_label(tr("打开设置"))
                .absolute()
                .left(px(settings_button_left))
                .top(px(layout.panel.top as f32 + 18.0))
                .on_click(cx.listener(Self::open_settings_click)),
        );
        let controls_left = settings_button_left + 39.0;
        root = root
            .child(
                titlebar_button(
                    "favorite-button",
                    if self.favorites.get(self.index).copied().unwrap_or(false) {
                        Glyph::HeartFilled
                    } else {
                        Glyph::Heart
                    },
                    &self.icons,
                    32.0,
                    15.0,
                )
                .aria_label(
                    if self.favorites.get(self.index).copied().unwrap_or(false) {
                        tr("取消收藏（F）")
                    } else {
                        tr("收藏当前照片（F）")
                    },
                )
                .absolute()
                .left(px(favorite_button_left))
                .top(px(layout.panel.top as f32 + 18.0))
                .on_click(cx.listener(Self::toggle_favorite_click)),
            )
            .child(
                titlebar_button("slideshow-button", Glyph::Play, &self.icons, 32.0, 15.0)
                    .aria_label(tr("幻灯片播放（F5）"))
                    .absolute()
                    .left(px(slideshow_button_left))
                    .top(px(layout.panel.top as f32 + 18.0))
                    .on_click(cx.listener(Self::toggle_slideshow_click)),
            );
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
            let mut button = titlebar_button(
                SharedString::from(format!("window-control-{index}")),
                glyph,
                &self.icons,
                32.0,
                16.0,
            )
            .aria_label(label)
            .absolute()
            .left(px(controls_left + index as f32 * 38.0))
            .top(px(layout.panel.top as f32 + 18.0));
            button = match index {
                0 => button.on_click(cx.listener(Self::minimize_click)),
                1 => button.on_click(cx.listener(Self::maximize_click)),
                _ => button.on_click(cx.listener(Self::close_window_click)),
            };
            root = root.child(button);
        }

        // Switching photos is a pure optical dissolve. The outgoing photograph
        // stays at its own original bounds and fades away; the incoming one
        // fades in at its target bounds. Neither rectangle is interpolated or
        // scaled, so landscape↔portrait changes never feel like a zoom.
        if let Some((previous_image, previous_rect)) = previous_photo {
            root = root.child(
                div()
                    .absolute()
                    .left(px(previous_rect.left as f32))
                    .top(px(previous_rect.top as f32))
                    .w(px(previous_rect.width as f32))
                    .h(px(previous_rect.height as f32))
                    .rounded(px(PHOTO_CORNER_RADIUS))
                    .overflow_hidden()
                    .opacity((1.0 - photo_mix).clamp(0.0, 1.0))
                    .child(
                        img(previous_image)
                            .size_full()
                            .object_fit(gpui::ObjectFit::Fill),
                    ),
            );
        }

        // Fixed stage clips zoom/pan; only the image layer changes bounds.
        let stage_left = photo.left as f32;
        let stage_top = photo.top as f32;
        root = root.child(
            div()
                .id("photo-stage")
                .absolute()
                .left(px(stage_left))
                .top(px(stage_top))
                .w(px(photo_w))
                .h(px(photo_h))
                .bg(rgb(0x071014))
                .rounded(px(PHOTO_CORNER_RADIUS))
                .opacity(photo_mix.clamp(0.0, 1.0))
                .overflow_hidden()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(Self::on_photo_mouse_down))
                .on_mouse_down(MouseButton::Right, cx.listener(Self::on_photo_right_click))
                .on_mouse_move(cx.listener(Self::on_photo_mouse_move))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::stop_drag))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::stop_drag))
                .on_scroll(cx.listener(Self::on_scroll))
                .child(if let Some(detail) = zoom_detail {
                    // 纹理已经是舞台物理像素尺寸的 Lanczos3 视口裁切，
                    // 直接 1:1 放入舞台；不再随 zoom 拉大。
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full()
                        .child(img(detail).size_full().object_fit(gpui::ObjectFit::Fill))
                        .into_any_element()
                } else {
                    // 细节任务尚在解码／重采样时保留旧的低分辨率即时缩放，
                    // 拖动和滚轮不会等待后台完成。
                    div()
                        .absolute()
                        .left(px(shown_left - stage_left))
                        .top(px(shown_top - stage_top))
                        .w(px(shown_w))
                        .h(px(shown_h))
                        .child(img(main_image).size_full().object_fit(if playback_active {
                            gpui::ObjectFit::Contain
                        } else {
                            gpui::ObjectFit::Fill
                        }))
                        .into_any_element()
                }),
        );

        if self.settings.committed.show_image_info
            && let Some(info_rect) = layout.info
        {
            // One restrained optical-glass card replaces the old centered
            // telemetry stack and the omitted lower “continue viewing” card.
            root = root.child(super::info_panel::render(
                self,
                info_rect.left as f32,
                info_rect.top as f32,
                cx,
            ));
        }

        // Dock: all six targets are clickable; selection is shared with the
        // keyboard actions and the information rail.
        let mut dock_element = div()
            .id("exhibition-dock")
            .absolute()
            .left(px(dock.left as f32))
            .top(px(dock.top as f32))
            .w(px(dock.width as f32))
            .h(px(dock.height as f32))
            .on_scroll(
                cx.listener(move |this, event: &gpui::ScrollEvent, _window, cx| {
                    let x = event.position.x.as_f32();
                    let strip_left = tray.strip_x as f32;
                    let strip_right = (tray.strip_x + tray.strip_width) as f32;
                    if (strip_left..strip_right).contains(&x) {
                        this.on_tray_scroll(
                            ThumbnailSurface::Exhibition,
                            tray.first_visible,
                            tray.visible_count,
                            event,
                            cx,
                        );
                    }
                }),
            );
        if show_intro {
            dock_element = dock_element
                .child(
                    div()
                        .absolute()
                        .left(px(intro_left))
                        .top(px(36.0))
                        .text_size(px(14.0))
                        .child(tr(model::DOCK_EPIGRAPH)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(intro_left))
                        .top(px(57.0))
                        .text_size(px(7.0))
                        .text_color(rgb(EXHIBITION_MUTED))
                        .child(model::DOCK_EPIGRAPH_META),
                );
        }
        let hover_amounts: Vec<f32> = visible_indices
            .iter()
            .map(|&index| self.thumbnail_hover_amount(ThumbnailSurface::Exhibition, index))
            .collect();
        let presentations =
            exhibition_thumbnail_presentations(&visible_indices, active_index, &hover_amounts);
        // Keep interactive children in stable visible order. Reordering the
        // hovered tile to the end during its 110ms animation also changes the
        // hit-test/listener order; a press on the second tile and release
        // after reordering could then select the previously active tile.
        // Hit frames never overlap (the configured gap is at least 8px), so
        // stable order renders the hover ring cleanly without that race.
        dock_element = dock_element.children(presentations.into_iter().map(|presentation| {
            let ExhibitionThumbnailPresentation {
                slot,
                index,
                active,
                hover,
            } = presentation;
            let image = self.thumbs[index].clone();
            let outer_w = tray.outer_w as f32;
            let outer_h = tray.outer_h as f32;
            let inner_w = tray.thumb_w as f32;
            let inner_h = tray.thumb_h as f32;
            let base_top = 22.0 - if active { 4.0 } else { 0.0 };
            let left = strip_x
                + centered_left
                + slot as f64 * (tray.thumb_w + tray.gap)
                + tray.thumb_w * 0.5
                - dock.left
                - tray.outer_w * 0.5;
            let top = base_top;
            // Larger tiles have less vertical room; the shared calculation
            // guarantees the 92px upper limit still clears the dock bottom.
            let indicator_gap = exhibition_indicator_gap(outer_h);
            let (shadow_y, shadow_blur, shadow_alpha) = thumbnail_shadow(active);
            div()
                .id(SharedString::from(format!("thumb-{index}")))
                .role(gpui::Role::Button)
                .aria_label(tfmt(
                    "查看 {}",
                    &[("", &model::photo_title(&self.photos[index]))],
                ))
                .absolute()
                .left(px(left as f32))
                .top(px(top))
                .w(px(outer_w))
                .h(px(outer_h))
                .rounded(px(12.0))
                .cursor_pointer()
                // Keep tile clicks isolated while allowing wheel events to
                // bubble to the dock's thumbnail pager.
                .block_mouse_except_scroll()
                .child(
                    img(self.icons.thumbnail_ring(active))
                        .absolute()
                        .left_0()
                        .top_0()
                        .w(px(outer_w))
                        .h(px(outer_h)),
                )
                .when(hover > 0.001, |element| {
                    element.child(
                        img(self.icons.thumbnail_hover_ring())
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
                        .absolute()
                        .left(px((outer_w - inner_w) * 0.5))
                        .top(px((outer_h - inner_h) * 0.5 - 0.8 * hover))
                        .w(px(inner_w))
                        .h(px(inner_h))
                        .rounded(px(8.0))
                        .overflow_hidden()
                        .shadow(vec![
                            gpui::BoxShadow::new(
                                px(0.0),
                                px(shadow_y),
                                gpui::rgba(0x05171300 | shadow_alpha).into(),
                            )
                            .blur_radius(px(shadow_blur)),
                        ])
                        .child(img(image).size_full().opacity(if active {
                            1.0
                        } else {
                            0.82 + 0.18 * hover
                        })),
                )
                .when(
                    self.settings.committed.tray_favorite_markers
                        && self.favorites.get(index).copied().unwrap_or(false),
                    |element| {
                        element.child(
                            div()
                                .absolute()
                                .right(px(-2.0))
                                .top(px(-2.0))
                                .size(px(17.0))
                                .rounded_full()
                                .border_1()
                                .border_color(gpui::rgba(0xf5f2e83d))
                                .bg(gpui::rgba(0x0d1418e8))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(img(self.icons.image(Glyph::HeartFilled)).size(px(9.0))),
                        )
                    },
                )
                .when(active || hover > 0.001, |element| {
                    let indicator_width = 24.0;
                    let indicator_alpha = (hover * 220.0).round().clamp(0.0, 255.0) as u32;
                    element.child(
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
                                gpui::rgba((HOVER_CHAMPAGNE << 8) | indicator_alpha)
                            }),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| this.select(index, cx)))
                .on_hover(cx.listener(move |this, hovered, _window, cx| {
                    this.on_thumbnail_hover(ThumbnailSurface::Exhibition, index, hovered, cx)
                }))
        }));
        if show_zoom_slider {
            let slider_left =
                dock_buttons_x - DOCK_ZOOM_TO_BUTTON_GAP as f64 - DOCK_ZOOM_SLIDER_WIDTH as f64;
            let slider_left_in_dock = slider_left - dock.left;
            let track_left = slider_left + DOCK_ZOOM_TRACK_PADDING as f64;
            dock_element = dock_element.child(dock_zoom_slider(
                self.zoom,
                slider_left_in_dock as f32,
                DOCK_CONTROL_TOP,
                track_left as f32,
                cx,
            ));
        }
        if show_controls {
            let mut controls = Vec::with_capacity(tray.button_count);
            if tray.show_prev_next {
                controls.push((Glyph::ChevronLeft, tr("上一张"), 15.0, 0usize));
                controls.push((Glyph::ChevronRight, tr("下一张"), 15.0, 1usize));
            }
            controls.push((Glyph::Plus, tr("打开图片"), 17.0, 2usize));
            dock_element = dock_element.children(controls.into_iter().enumerate().map(
                |(index, (glyph, label, icon_size, action))| {
                    let x = dock_buttons_x + index as f64 * dock_buttons_step - dock.left;
                    round_button(
                        SharedString::from(format!("dock-control-{action}")),
                        glyph,
                        &self.icons,
                        DOCK_CONTROL_SIZE,
                        icon_size,
                        false,
                    )
                    .aria_label(label)
                    .absolute()
                    .left(px(x as f32))
                    .top(px(DOCK_CONTROL_TOP))
                    .when(action == 0, |button| {
                        button.on_click(cx.listener(Self::previous_click))
                    })
                    .when(action == 1, |button| {
                        button.on_click(cx.listener(Self::next_click))
                    })
                    .when(action == 2, |button| {
                        button.on_click(cx.listener(Self::open_click))
                    })
                },
            ));
        }
        root = root
            .child(
                div()
                    .absolute()
                    .left(px(photo.left as f32))
                    .top(px(divider_y as f32))
                    .w(px(photo_w))
                    .h(px(1.0))
                    .bg(gpui::rgba(0xffffff24)),
            )
            .child(dock_element);
        if self.raw_details_open && self.photos[self.index].format == "RAW" {
            root = root.child(super::info_panel::render_raw_details(self, cx));
        }
        if self.motion_details_open
            && self
                .motion_facts
                .get(self.index)
                .is_some_and(Option::is_some)
        {
            root = root.child(super::info_panel::render_motion_details(self, cx));
        }
        if let Some(notice) = self.notice.as_ref() {
            root = root.child(super::controls::stage_notice_overlay(
                photo.left as f32,
                photo.top as f32,
                photo.width as f32,
                photo.height as f32,
                notice,
            ));
        }
        if let Some(menu) = super::context_menu::overlay(self, width, height, cx) {
            root = root.child(menu);
        }
        if let Some(export) = super::export::overlay(self, width, height, cx) {
            root = root.child(export);
        }
        root.into_any_element()
    }
}

#[cfg(test)]
mod tray_layout_tests {
    use super::*;

    #[test]
    fn exhibition_dock_never_squeezes_controls_or_clips_extreme_tiles() {
        for dock_width in [220.0f64, 360.0, 480.0, 600.0, 716.0, 900.0, 960.0] {
            let dock = layout::RectF {
                left: 100.0,
                top: 700.0,
                width: dock_width,
                height: 100.0,
            };
            for width_px in [44u16, 73, 92] {
                for gap_px in [8u16, 12, 24] {
                    let mut preferences = settings::ViewPreferences::default();
                    preferences.tray_thumbnail_width_px = width_px;
                    preferences.tray_thumbnail_gap_px = gap_px;
                    for controls in [false, true] {
                        preferences.tray_show_controls = controls;
                        for prev_next in [false, true] {
                            preferences.tray_show_prev_next = prev_next;
                            for intro in [false, true] {
                                preferences.tray_show_intro = intro;
                                let tray = exhibition_tray_layout(dock, 40, 19, &preferences);
                                assert!(
                                    tray.fits_horizontally(),
                                    "dock={dock_width} width={width_px} gap={gap_px} count={} strip={} used={}",
                                    tray.visible_count,
                                    tray.strip_width,
                                    tray.content_width()
                                );
                                assert!(tray.visible_count <= 40);
                                if tray.visible_count > 0 {
                                    assert_eq!(tray.thumb_w, f64::from(width_px));
                                    assert!((tray.outer_w - (tray.thumb_w + 8.0)).abs() < 0.001);
                                    assert!((tray.outer_h - (tray.thumb_h + 8.0)).abs() < 0.001);
                                    let outer_h = tray.outer_h as f32;
                                    let gap = exhibition_indicator_gap(outer_h);
                                    let inactive_hover_bottom = 22.0 + outer_h + gap + 2.0;
                                    assert!(
                                        inactive_hover_bottom <= 100.0 + 0.01,
                                        "width={width_px} outer_h={outer_h} gap={gap} bottom={inactive_hover_bottom}"
                                    );
                                    assert!(18.0 + outer_h + gap + 2.0 <= 100.0 + 0.01);
                                    let content_left = tray.strip_x + tray.centered_left;
                                    assert!(content_left >= tray.strip_x - 0.001);
                                    assert!(tray.centered_left >= 0.0);
                                }
                                if tray.visible_count > 1 {
                                    assert_eq!(tray.gap, f64::from(gap_px));
                                }
                                if tray.show_controls {
                                    assert!(tray.button_count == 1 || tray.button_count == 3);
                                    let last_right = tray.dock_buttons_x
                                        + (tray.button_count - 1) as f64 * tray.dock_buttons_step
                                        + f64::from(DOCK_CONTROL_SIZE);
                                    assert!(last_right <= dock.right() + 0.001);
                                    let strip_right = tray.strip_x + tray.strip_width;
                                    if tray.show_zoom_slider {
                                        let slider_left = tray.dock_buttons_x
                                            - f64::from(DOCK_ZOOM_TO_BUTTON_GAP)
                                            - f64::from(DOCK_ZOOM_SLIDER_WIDTH);
                                        assert!(strip_right <= slider_left + 0.001);
                                    } else {
                                        assert!(strip_right <= tray.dock_buttons_x + 0.001);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn exhibition_auto_center_scrolls_only_the_selected_window() {
        let dock = layout::RectF {
            left: 0.0,
            top: 0.0,
            width: 960.0,
            height: 100.0,
        };
        let preferences = settings::ViewPreferences::default();
        let centered = exhibition_tray_layout(dock, 10, 6, &preferences);
        assert_eq!(centered.visible_count, 6);
        assert_eq!(centered.first_visible, 4);
        assert_eq!(6 - centered.first_visible, 2);

        let mut trailing = preferences.clone();
        trailing.tray_auto_center = false;
        let edge = exhibition_tray_layout(dock, 10, 6, &trailing);
        assert_eq!(edge.first_visible, 1);
        assert_eq!(edge.strip_x, centered.strip_x);
        assert_eq!(edge.thumb_w, centered.thumb_w);
        assert_eq!(edge.dock_buttons_x, centered.dock_buttons_x);
        assert_eq!(
            exhibition_tray_layout(dock, 10, 9, &trailing).first_visible,
            4
        );
    }

    #[test]
    fn hover_amounts_never_reorder_interactive_thumbnail_nodes() {
        let visible = [3usize, 4, 5, 6, 7, 8];
        let before =
            exhibition_thumbnail_presentations(&visible, 3, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let during =
            exhibition_thumbnail_presentations(&visible, 4, &[0.0, 0.35, 1.0, 0.8, 0.0, 0.0]);
        assert_eq!(
            before
                .iter()
                .map(|tile| (tile.slot, tile.index))
                .collect::<Vec<_>>(),
            during
                .iter()
                .map(|tile| (tile.slot, tile.index))
                .collect::<Vec<_>>(),
            "hover animation must not move hit targets or listeners"
        );
        assert_eq!(
            during
                .iter()
                .copied()
                .filter(|tile| tile.active)
                .collect::<Vec<_>>(),
            vec![ExhibitionThumbnailPresentation {
                slot: 1,
                index: 4,
                active: true,
                hover: 0.35,
            }],
            "the requested index owns the only lifted frame and active underline"
        );
        assert_eq!(during[2].hover, 1.0);
        assert!(!during[2].active);
    }

    #[test]
    fn visible_thumbnail_click_keeps_the_tray_window_stationary() {
        let dock = layout::RectF {
            left: 0.0,
            top: 0.0,
            width: 960.0,
            height: 100.0,
        };
        let mut preferences = settings::ViewPreferences::default();
        preferences.tray_thumbnail_width_px = 73;
        preferences.tray_thumbnail_gap_px = 16;
        // Imported collection: sixteen photos, window [4..10), active at 6.
        let before = exhibition_tray_layout_with_history(dock, 16, 6, &preferences, Some(4));
        assert_eq!(before.visible_count, 6);
        assert_eq!(before.first_visible, 4);

        // Clicking the second visible tile (position 5) selects it in place.
        let clicked = exhibition_tray_layout_with_history(
            dock,
            16,
            5,
            &preferences,
            Some(before.first_visible),
        );
        assert_eq!(clicked.first_visible, 4);
        assert_eq!(clicked.first_visible, before.first_visible);

        // Keyboard selection may move inside the same window without drifting.
        for active in 4..10 {
            let selected = exhibition_tray_layout_with_history(
                dock,
                16,
                active,
                &preferences,
                Some(before.first_visible),
            );
            assert_eq!(selected.first_visible, 4, "active={active}");
        }

        // Only a photo outside the visible window triggers a scroll.
        let next_window = exhibition_tray_layout_with_history(dock, 16, 10, &preferences, Some(4));
        assert_eq!(next_window.first_visible, 8);
        preferences.tray_auto_center = false;
        let edge_window = exhibition_tray_layout_with_history(dock, 16, 10, &preferences, Some(4));
        assert_eq!(edge_window.first_visible, 5);
    }
}
