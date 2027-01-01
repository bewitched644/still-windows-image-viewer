//! Shared transparent circular controls and font-independent line icons.
//!
//! Source geometry follows Flutter StillGlyph (20-unit grid) and
//! _WindowGlyphPainter (16-unit grid). Icons are rasterized once into tiny
//! 64px RGBA textures, then tinted by the same near-ivory ink the original
//! ControlPalette used. No plus, minus, chevron or window glyph comes from a
//! font baseline.

use std::sync::Arc;

use gpui::{Div, ElementId, RenderImage, Stateful, div, img, prelude::*, px, rgba};

use super::render_image_from_rgba;

// Exhibition is the reference language for the whole shell: ivory copy,
// sage-grey secondary text, cool grey-cyan selection and near-white active
// indicators. The base values live in `theme` so other surfaces cannot drift.
pub(super) use super::theme::{EXHIBITION_INDICATOR, HOVER_CHAMPAGNE};
pub(super) const EXHIBITION_INK: u32 = super::theme::EXHIBITION_INK;
pub(super) const EXHIBITION_MUTED: u32 = super::theme::EXHIBITION_MUTED;
pub(super) const EXHIBITION_ACCENT: u32 = super::theme::COOL_ACCENT;
pub(super) const CONTROL_ACTIVE_FILL: u32 = 0x303e43;

#[allow(dead_code)] // Heart textures remain cached for the F-key favorite state.
#[derive(Clone, Copy)]
pub(super) enum Glyph {
    Heart,
    HeartFilled,
    ChevronLeft,
    ChevronRight,
    Plus,
    Minus,
    Settings,
    Monitor,
    Phone,
    Maximize,
    Restore,
    Close,
    Play,
    Folder,
    Edit,
    Download,
    Trash,
}

pub(super) struct ControlIcons {
    disc_idle: Arc<RenderImage>,
    disc_active: Arc<RenderImage>,
    thumb_ring_idle: Arc<RenderImage>,
    thumb_ring_active: Arc<RenderImage>,
    thumb_ring_hover: Arc<RenderImage>,
    heart: Arc<RenderImage>,
    heart_filled: Arc<RenderImage>,
    chevron_left: Arc<RenderImage>,
    chevron_right: Arc<RenderImage>,
    plus: Arc<RenderImage>,
    minus: Arc<RenderImage>,
    settings: Arc<RenderImage>,
    monitor: Arc<RenderImage>,
    phone: Arc<RenderImage>,
    maximize: Arc<RenderImage>,
    restore: Arc<RenderImage>,
    close: Arc<RenderImage>,
    play: Arc<RenderImage>,
    folder: Arc<RenderImage>,
    edit: Arc<RenderImage>,
    download: Arc<RenderImage>,
    trash: Arc<RenderImage>,
}

impl ControlIcons {
    pub(super) fn new() -> Self {
        Self {
            disc_idle: raster_disc(false),
            disc_active: raster_disc(true),
            thumb_ring_idle: raster_thumb_ring(false),
            thumb_ring_active: raster_thumb_ring(true),
            thumb_ring_hover: raster_thumb_ring_hover(),
            heart: raster(20.0, |x, y| stroke_sdf(heart_sdf(x, y), 1.65, aa(20.0))),
            heart_filled: raster(20.0, |x, y| fill_sdf(heart_sdf(x, y), aa(20.0))),
            chevron_left: raster(20.0, |x, y| {
                polyline_stroke(
                    x,
                    y,
                    &[(12.5, 4.5), (7.0, 10.0), (12.5, 15.5)],
                    1.65,
                    aa(20.0),
                )
            }),
            chevron_right: raster(20.0, |x, y| {
                polyline_stroke(
                    x,
                    y,
                    &[(7.5, 4.5), (13.0, 10.0), (7.5, 15.5)],
                    1.65,
                    aa(20.0),
                )
            }),
            plus: raster(20.0, |x, y| {
                segment(x, y, (10.0, 4.4), (10.0, 15.6), 1.65, aa(20.0)).max(segment(
                    x,
                    y,
                    (4.4, 10.0),
                    (15.6, 10.0),
                    1.65,
                    aa(20.0),
                ))
            }),
            minus: raster(16.0, |x, y| {
                segment(x, y, (3.4, 8.0), (12.6, 8.0), WINDOW_STROKE, aa(16.0))
            }),
            settings: raster(20.0, |x, y| {
                let mut alpha: f32 = 0.0;
                for (line_y, knob_x) in [(5.0, 12.8), (10.0, 7.2), (15.0, 13.2)] {
                    alpha = alpha.max(segment(x, y, (3.8, line_y), (16.2, line_y), 1.65, aa(20.0)));
                    alpha = alpha.max(fill_sdf(distance(x, y, knob_x, line_y) - 1.7, aa(20.0)));
                }
                alpha
            }),
            monitor: raster(20.0, |x, y| {
                let screen = rounded_box(x, y, 10.0, 8.9, 6.8, 4.4, 1.35);
                stroke_sdf(screen, 1.25, aa(20.0))
                    .max(segment(x, y, (10.0, 13.3), (10.0, 16.0), 1.15, aa(20.0)))
                    .max(segment(x, y, (7.1, 16.0), (12.9, 16.0), 1.15, aa(20.0)))
            }),
            phone: raster(20.0, |x, y| {
                let body = rounded_box(x, y, 10.0, 10.0, 3.9, 6.2, 1.85);
                stroke_sdf(body, 1.25, aa(20.0)).max(segment(
                    x,
                    y,
                    (8.7, 14.6),
                    (11.3, 14.6),
                    1.05,
                    aa(20.0),
                ))
            }),
            maximize: raster(16.0, |x, y| {
                let sdf = rounded_box(x, y, 8.0, 8.0, 5.0, 4.7, 1.8);
                stroke_sdf(sdf, WINDOW_STROKE, aa(16.0))
            }),
            restore: raster(16.0, |x, y| {
                let front = rounded_box(x, y, 7.1, 9.3, 4.1, 3.9, 1.6);
                let back_line = polyline_stroke(
                    x,
                    y,
                    &[
                        (5.2, 6.0),
                        (5.2, 4.1),
                        (5.35, 3.4),
                        (5.85, 2.9),
                        (6.5, 2.8),
                        (11.7, 2.8),
                        (12.4, 2.9),
                        (12.9, 3.4),
                        (13.0, 4.1),
                        (13.0, 10.5),
                    ],
                    WINDOW_STROKE,
                    aa(16.0),
                );
                let back_visible = if front < -0.3 { 0.0 } else { back_line };
                back_visible.max(stroke_sdf(front, WINDOW_STROKE, aa(16.0)))
            }),
            close: raster(16.0, |x, y| {
                segment(x, y, (3.8, 3.8), (12.2, 12.2), WINDOW_STROKE, aa(16.0)).max(segment(
                    x,
                    y,
                    (12.2, 3.8),
                    (3.8, 12.2),
                    WINDOW_STROKE,
                    aa(16.0),
                ))
            }),
            play: raster(20.0, |x, y| {
                polyline_stroke(
                    x,
                    y,
                    &[(7.4, 5.3), (14.3, 10.0), (7.4, 14.7), (7.4, 5.3)],
                    1.45,
                    aa(20.0),
                )
            }),
            folder: raster(20.0, |x, y| {
                polyline_stroke(
                    x,
                    y,
                    &[
                        (3.2, 15.0),
                        (3.2, 6.3),
                        (7.9, 6.3),
                        (9.4, 8.0),
                        (16.8, 8.0),
                        (16.8, 15.0),
                        (3.2, 15.0),
                    ],
                    1.24,
                    aa(20.0),
                )
            }),
            edit: raster(20.0, |x, y| {
                polyline_stroke(
                    x,
                    y,
                    &[
                        (12.9, 4.1),
                        (15.9, 7.1),
                        (7.8, 15.2),
                        (4.1, 15.9),
                        (4.8, 12.2),
                        (12.9, 4.1),
                    ],
                    1.24,
                    aa(20.0),
                )
                .max(segment(x, y, (11.3, 5.7), (14.3, 8.7), 1.24, aa(20.0)))
            }),
            // Rasterize this small glyph at 128px so GPUI minifies by an
            // almost integral ratio to the 21px display size. The extra
            // samples keep both diagonals and the round joins smooth.
            download: raster_with_size(20.0, 128, |x, y| {
                segment(x, y, (10.0, 3.2), (10.0, 12.2), 1.8, aa(20.0))
                    .max(polyline_stroke(
                        x,
                        y,
                        &[(5.8, 8.3), (10.0, 12.5), (14.2, 8.3)],
                        1.8,
                        aa(20.0),
                    ))
                    .max(polyline_stroke(
                        x,
                        y,
                        &[(4.1, 13.1), (4.1, 16.2), (15.9, 16.2), (15.9, 13.1)],
                        1.55,
                        aa(20.0),
                    ))
            }),
            trash: raster(20.0, |x, y| {
                segment(x, y, (5.0, 5.0), (15.0, 5.0), 1.24, aa(20.0))
                    .max(polyline_stroke(
                        x,
                        y,
                        &[(8.0, 5.0), (8.0, 3.8), (12.0, 3.8), (12.0, 5.0)],
                        1.24,
                        aa(20.0),
                    ))
                    .max(polyline_stroke(
                        x,
                        y,
                        &[(6.2, 6.7), (6.7, 15.8), (13.3, 15.8), (13.8, 6.7)],
                        1.24,
                        aa(20.0),
                    ))
                    .max(segment(x, y, (8.4, 8.7), (8.6, 13.7), 1.15, aa(20.0)))
                    .max(segment(x, y, (11.6, 8.7), (11.4, 13.7), 1.15, aa(20.0)))
            }),
        }
    }

    pub(super) fn image(&self, glyph: Glyph) -> Arc<RenderImage> {
        match glyph {
            Glyph::Heart => self.heart.clone(),
            Glyph::HeartFilled => self.heart_filled.clone(),
            Glyph::ChevronLeft => self.chevron_left.clone(),
            Glyph::ChevronRight => self.chevron_right.clone(),
            Glyph::Plus => self.plus.clone(),
            Glyph::Minus => self.minus.clone(),
            Glyph::Settings => self.settings.clone(),
            Glyph::Monitor => self.monitor.clone(),
            Glyph::Phone => self.phone.clone(),
            Glyph::Maximize => self.maximize.clone(),
            Glyph::Restore => self.restore.clone(),
            Glyph::Close => self.close.clone(),
            Glyph::Play => self.play.clone(),
            Glyph::Folder => self.folder.clone(),
            Glyph::Edit => self.edit.clone(),
            Glyph::Download => self.download.clone(),
            Glyph::Trash => self.trash.clone(),
        }
    }

    pub(super) fn thumbnail_ring(&self, active: bool) -> Arc<RenderImage> {
        if active {
            self.thumb_ring_active.clone()
        } else {
            self.thumb_ring_idle.clone()
        }
    }

    pub(super) fn thumbnail_hover_ring(&self) -> Arc<RenderImage> {
        self.thumb_ring_hover.clone()
    }
}

/// New control material: exactly the same glass fill values as the add/open
/// button. The idle raster contributes only the antialiased ivory ring so the
/// interior colour is owned directly by this GPUI element.
pub(super) fn round_button(
    id: impl Into<ElementId>,
    glyph: Glyph,
    icons: &ControlIcons,
    size: f32,
    icon_size: f32,
    active: bool,
) -> Stateful<Div> {
    let disc = if active {
        &icons.disc_active
    } else {
        &icons.disc_idle
    };
    div()
        .id(id)
        .role(gpui::Role::Button)
        .relative()
        .size(px(size))
        .rounded_full()
        .bg(if active {
            rgba((CONTROL_ACTIVE_FILL << 8) | 0xe6)
        } else {
            rgba(TITLEBAR_CONTROL_IDLE_FILL)
        })
        .hover(|style| style.bg(rgba(TITLEBAR_CONTROL_HOVER_FILL)))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .occlude()
        .child(img(disc.clone()).absolute().left_0().top_0().size(px(size)))
        .child(
            img(icons.image(glyph))
                .size(px(icon_size))
                .opacity(if active { 1.0 } else { 0.96 }),
        )
}

/// Shared material for the quiet controls on a dark exhibition surface. The
/// round titlebar actions and the album import action read the same tokens so
/// idle and hover states cannot drift apart.
pub(super) const TITLEBAR_CONTROL_IDLE_FILL: u32 = 0x0d141870;
pub(super) const TITLEBAR_CONTROL_HOVER_FILL: u32 = 0x17323c9c;

/// Round control used by the four upper-right titlebar actions. The ordinary
/// dark glass hover is intentionally quiet and works on the lighter information
/// panel, but disappears against the deeper exhibition wall. These controls
/// therefore add only a low-opacity deep-teal fill on hover. The ivory rim and
/// glyph deliberately keep their idle textures and opacity, so no white line
/// brightens with the hover.
pub(super) fn titlebar_button(
    id: impl Into<ElementId>,
    glyph: Glyph,
    icons: &ControlIcons,
    size: f32,
    icon_size: f32,
) -> Stateful<Div> {
    titlebar_button_with_material(
        id,
        glyph,
        icons,
        size,
        icon_size,
        TITLEBAR_CONTROL_IDLE_FILL,
        TITLEBAR_CONTROL_HOVER_FILL,
    )
}

/// The same titlebar control on a photograph instead of the exhibition wall.
/// It uses the same quiet glass and deep-teal hover as exhibition titlebar
/// controls so button material and pointer feedback stay identical in every
/// mode.
pub(super) fn photo_titlebar_button(
    id: impl Into<ElementId>,
    glyph: Glyph,
    icons: &ControlIcons,
    size: f32,
    icon_size: f32,
) -> Stateful<Div> {
    titlebar_button_with_material(
        id,
        glyph,
        icons,
        size,
        icon_size,
        TITLEBAR_CONTROL_IDLE_FILL,
        TITLEBAR_CONTROL_HOVER_FILL,
    )
}

fn titlebar_button_with_material(
    id: impl Into<ElementId>,
    glyph: Glyph,
    icons: &ControlIcons,
    size: f32,
    icon_size: f32,
    idle_fill: u32,
    hover_fill: u32,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .relative()
        .size(px(size))
        .rounded_full()
        .bg(rgba(idle_fill))
        .hover(move |style| style.bg(rgba(hover_fill)))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .occlude()
        .child(
            img(icons.disc_idle.clone())
                .absolute()
                .left_0()
                .top_0()
                .size(px(size)),
        )
        .child(img(icons.image(glyph)).size(px(icon_size)).opacity(0.96))
}

pub(super) fn icon(
    icons: &ControlIcons,
    glyph: Glyph,
    display_size: f32,
    opacity: f32,
) -> impl IntoElement {
    img(icons.image(glyph))
        .size(px(display_size))
        .opacity(opacity)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoticeTone {
    Info,
    Error,
    Zoom,
}

#[derive(Clone, Debug)]
pub(super) struct Notice {
    pub(super) text: String,
    pub(super) tone: NoticeTone,
    pub(super) generation: u64,
}

/// Transient notice centred over the visible photo stage, never over the dock.
/// The wrapper deliberately has no occluding hitbox so zooming and dragging stay
/// usable while the pill is visible.
pub(super) fn stage_notice_overlay(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    notice: &Notice,
) -> gpui::Div {
    let (background, border, text_color, text_size, padding_x, padding_y, radius, weight) =
        match notice.tone {
            NoticeTone::Info => (
                0x0d1418eb,
                0xffffff2e,
                0xf5f0e7ff,
                13.0,
                16.0,
                8.0,
                12.0,
                gpui::FontWeight::MEDIUM,
            ),
            NoticeTone::Error => (
                0x2b1418f0,
                0xff9c8a80,
                0xfff4edff,
                13.0,
                16.0,
                8.0,
                12.0,
                gpui::FontWeight::MEDIUM,
            ),
            NoticeTone::Zoom => (
                0x0d1418b8,
                0xffffff24,
                0xf5f2e8ff,
                12.0,
                12.0,
                6.5,
                16.0,
                gpui::FontWeight::MEDIUM,
            ),
        };
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width.max(1.0)))
        .h(px(height.max(1.0)))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .max_w(px((width - 40.0).clamp(160.0, 560.0)))
                .px(px(padding_x))
                .py(px(padding_y))
                .rounded(px(radius))
                .bg(rgba(background))
                .border_1()
                .border_color(rgba(border))
                .text_size(px(text_size))
                .font_weight(weight)
                .text_color(rgba(text_color))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(notice.text.clone()),
        )
}

const ICON_INK: [u8; 3] = [245, 240, 231];
/// Window controls occupy a 16-unit grid at display size 16. Matching the
/// StillGlyph controls at roughly 1.2px keeps minimize, maximize, restore and
/// close visually in the same thin line family instead of reading as bold.
const WINDOW_STROKE: f32 = 1.24;

fn aa(grid: f32) -> f32 {
    grid / 64.0 * 0.55
}

/// Software-antialiased hairline drawn at 4x resolution. For idle controls the
/// fill is transparent because `round_button` paints the shared glass colour
/// itself; only the antialiased ivory outline lives in this texture.
fn raster_disc(active: bool) -> Arc<RenderImage> {
    const SIZE: usize = 128;
    const GRID: f32 = 32.0;
    let antialias = GRID / SIZE as f32 * 0.55;
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        let py = (y as f32 + 0.5) * GRID / SIZE as f32;
        for x in 0..SIZE {
            let px = (x as f32 + 0.5) * GRID / SIZE as f32;
            let radius = (px - 16.0).hypot(py - 16.0);
            let coverage = ((16.0 + antialias - radius) / (2.0 * antialias)).clamp(0.0, 1.0);
            if active {
                rgba.extend_from_slice(&[166, 194, 204, (coverage * 238.0).round() as u8]);
            } else {
                let ring =
                    ((0.5 + antialias - (radius - 15.5).abs()) / (2.0 * antialias)).clamp(0.0, 1.0);
                rgba.extend_from_slice(&[255, 255, 255, (ring * 0.13 * 255.0).round() as u8]);
            }
        }
    }
    render_image_from_rgba(SIZE, SIZE, rgba)
}

/// 79x56 outer thumbnail frame with an antialiased 12px radius and 1px
/// hairline. GPUI's rounded border and child clipping both fall back to hard
/// rectangular silhouettes on this D3D path, so the frame is a tiny RGBA skin.
fn raster_thumb_ring(active: bool) -> Arc<RenderImage> {
    const WIDTH: usize = 316;
    const HEIGHT: usize = 224;
    const LOGICAL_W: f32 = 79.0;
    const LOGICAL_H: f32 = 56.0;
    const RADIUS: f32 = 12.0;
    let antialias = 0.25 * 0.55;
    let mut rgba = Vec::with_capacity(WIDTH * HEIGHT * 4);
    for y in 0..HEIGHT {
        let py = (y as f32 + 0.5) * LOGICAL_H / HEIGHT as f32;
        for x in 0..WIDTH {
            let px = (x as f32 + 0.5) * LOGICAL_W / WIDTH as f32;
            let qx = (px - LOGICAL_W * 0.5).abs() - (LOGICAL_W * 0.5 - RADIUS);
            let qy = (py - LOGICAL_H * 0.5).abs() - (LOGICAL_H * 0.5 - RADIUS);
            let outer_sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - RADIUS;
            // The 1px stroke lies inside the outer silhouette.
            let coverage =
                ((0.5 + antialias - (outer_sdf + 0.5).abs()) / (2.0 * antialias)).clamp(0.0, 1.0);
            if active {
                rgba.extend_from_slice(&[62, 137, 130, (coverage * 255.0).round() as u8]);
            } else {
                rgba.extend_from_slice(&[242, 245, 239, (coverage * 0.50 * 255.0).round() as u8]);
            }
        }
    }
    render_image_from_rgba(WIDTH, HEIGHT, rgba)
}

/// Warm champagne rim overlaid only while an unselected thumbnail is hovered.
/// It preserves the selected tile's teal identity while making pointer focus
/// unambiguous on both the dark exhibition dock and photo-coloured rail.
fn raster_thumb_ring_hover() -> Arc<RenderImage> {
    const WIDTH: usize = 316;
    const HEIGHT: usize = 224;
    const LOGICAL_W: f32 = 79.0;
    const LOGICAL_H: f32 = 56.0;
    const RADIUS: f32 = 12.0;
    let antialias = 0.25 * 0.55;
    let mut rgba = Vec::with_capacity(WIDTH * HEIGHT * 4);
    for y in 0..HEIGHT {
        let py = (y as f32 + 0.5) * LOGICAL_H / HEIGHT as f32;
        for x in 0..WIDTH {
            let px = (x as f32 + 0.5) * LOGICAL_W / WIDTH as f32;
            let qx = (px - LOGICAL_W * 0.5).abs() - (LOGICAL_W * 0.5 - RADIUS);
            let qy = (py - LOGICAL_H * 0.5).abs() - (LOGICAL_H * 0.5 - RADIUS);
            let outer_sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - RADIUS;
            let coverage =
                ((0.5 + antialias - (outer_sdf + 0.5).abs()) / (2.0 * antialias)).clamp(0.0, 1.0);
            rgba.extend_from_slice(&[243, 205, 151, (coverage * 0.82 * 255.0).round() as u8]);
        }
    }
    render_image_from_rgba(WIDTH, HEIGHT, rgba)
}

fn raster(grid: f32, alpha: impl Fn(f32, f32) -> f32) -> Arc<RenderImage> {
    raster_with_size(grid, 64, alpha)
}

fn raster_with_size(grid: f32, size: usize, alpha: impl Fn(f32, f32) -> f32) -> Arc<RenderImage> {
    let scale = size as f32;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        let py = (y as f32 + 0.5) * grid / scale;
        for x in 0..size {
            let px = (x as f32 + 0.5) * grid / scale;
            let coverage = alpha(px, py).clamp(0.0, 1.0);
            rgba.extend_from_slice(&[
                ICON_INK[0],
                ICON_INK[1],
                ICON_INK[2],
                (coverage * 255.0).round() as u8,
            ]);
        }
    }
    render_image_from_rgba(size, size, rgba)
}

fn segment(x: f32, y: f32, start: (f32, f32), end: (f32, f32), width: f32, antialias: f32) -> f32 {
    let distance = segment_distance(x, y, start, end);
    let half = width * 0.5;
    ((half + antialias - distance) / (2.0 * antialias)).clamp(0.0, 1.0)
}

fn polyline_stroke(x: f32, y: f32, points: &[(f32, f32)], width: f32, antialias: f32) -> f32 {
    points
        .windows(2)
        .map(|pair| segment(x, y, pair[0], pair[1], width, antialias))
        .fold(0.0, f32::max)
}

fn segment_distance(x: f32, y: f32, start: (f32, f32), end: (f32, f32)) -> f32 {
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
    (wx - vx * t).hypot(wy - vy * t)
}

fn distance(x: f32, y: f32, cx: f32, cy: f32) -> f32 {
    (x - cx).hypot(y - cy)
}

fn fill_sdf(signed_distance: f32, antialias: f32) -> f32 {
    ((antialias - signed_distance) / (2.0 * antialias)).clamp(0.0, 1.0)
}

fn stroke_sdf(signed_distance: f32, width: f32, antialias: f32) -> f32 {
    let half = width * 0.5;
    ((half + antialias - signed_distance.abs()) / (2.0 * antialias)).clamp(0.0, 1.0)
}

fn rounded_box(
    x: f32,
    y: f32,
    cx: f32,
    cy: f32,
    half_width: f32,
    half_height: f32,
    radius: f32,
) -> f32 {
    let qx = (x - cx).abs() - (half_width - radius);
    let qy = (y - cy).abs() - (half_height - radius);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

fn heart_points() -> &'static [(f32, f32)] {
    static POINTS: std::sync::OnceLock<Vec<(f32, f32)>> = std::sync::OnceLock::new();
    POINTS.get_or_init(|| {
        let mut points = Vec::new();
        let curves = [
            ((10.0, 16.3), (8.4, 15.1), (3.8, 12.1), (3.8, 7.8)),
            ((3.8, 7.8), (3.8, 5.1), (6.0, 4.1), (8.1, 4.8)),
            ((8.1, 4.8), (9.1, 5.1), (9.7, 5.7), (10.0, 6.4)),
            ((10.0, 6.4), (10.3, 5.7), (10.9, 5.1), (11.9, 4.8)),
            ((11.9, 4.8), (14.0, 4.1), (16.2, 5.1), (16.2, 7.8)),
            ((16.2, 7.8), (16.2, 12.1), (11.6, 15.1), (10.0, 16.3)),
        ];
        for (start, c1, c2, end) in curves {
            const STEPS: usize = 8;
            for step in 0..STEPS {
                let t = step as f32 / STEPS as f32;
                let u = 1.0 - t;
                points.push((
                    u * u * u * start.0
                        + 3.0 * u * u * t * c1.0
                        + 3.0 * u * t * t * c2.0
                        + t * t * t * end.0,
                    u * u * u * start.1
                        + 3.0 * u * u * t * c1.1
                        + 3.0 * u * t * t * c2.1
                        + t * t * t * end.1,
                ));
            }
        }
        points
    })
}

fn heart_sdf(x: f32, y: f32) -> f32 {
    let points = heart_points();
    let mut inside = false;
    let mut minimum = f32::MAX;
    let mut previous = *points.last().expect("heart has points");
    for &current in points {
        minimum = minimum.min(segment_distance(x, y, previous, current));
        if (current.1 > y) != (previous.1 > y)
            && x < (previous.0 - current.0) * (y - current.1) / (previous.1 - current.1) + current.0
        {
            inside = !inside;
        }
        previous = current;
    }
    if inside { -minimum } else { minimum }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_glyph_rasterizes_centered_ink_without_corners() {
        let icons = ControlIcons::new();
        for (name, glyph) in [
            ("heart", Glyph::Heart),
            ("heart_filled", Glyph::HeartFilled),
            ("chevron_left", Glyph::ChevronLeft),
            ("chevron_right", Glyph::ChevronRight),
            ("plus", Glyph::Plus),
            ("minus", Glyph::Minus),
            ("settings", Glyph::Settings),
            ("monitor", Glyph::Monitor),
            ("phone", Glyph::Phone),
            ("maximize", Glyph::Maximize),
            ("restore", Glyph::Restore),
            ("close", Glyph::Close),
            ("play", Glyph::Play),
            ("folder", Glyph::Folder),
            ("edit", Glyph::Edit),
            ("download", Glyph::Download),
            ("trash", Glyph::Trash),
        ] {
            let image = icons.image(glyph);
            let bytes = image.as_bytes(0).expect("BGRA control glyph");
            let side = if matches!(glyph, Glyph::Download) {
                128
            } else {
                64
            };
            assert_eq!(bytes.len(), side * side * 4, "{name}");
            let mut ink = 0usize;
            let mut partial = 0usize;
            for (index, pixel) in bytes.as_chunks::<4>().0.iter().enumerate() {
                let x = index % side;
                let y = index / side;
                if x == 0 || x + 1 == side || y == 0 || y + 1 == side {
                    assert_eq!(pixel[3], 0, "{name} must not touch texture bounds");
                }
                if pixel[3] > 0 && pixel[3] < 255 {
                    partial += 1;
                }
                if pixel[3] > 128 {
                    ink += 1;
                }
            }
            assert!(ink > 24, "{name} contains visible vector ink");
            assert!(partial > 40, "{name} needs antialiased edge coverage");
        }
    }

    #[test]
    fn idle_disc_has_antialiased_ring_and_minus_is_centered() {
        let icons = ControlIcons::new();
        let disc = icons.disc_idle.as_bytes(0).expect("idle disc RGBA");
        let pixel = |x: usize, y: usize| disc[(y * 128 + x) * 4 + 3];
        assert_eq!(pixel(0, 0), 0, "outside the circle stays transparent");
        assert_eq!(
            pixel(64, 64),
            0,
            "glass fill is painted by the button; texture carries the ring only"
        );
        let row: Vec<u8> = (0..128).map(|x| pixel(x, 64)).collect();
        let all_alpha = disc.as_chunks::<4>().0.iter().map(|pixel| pixel[3]);
        assert!(
            all_alpha.clone().any(|alpha| alpha > 0 && alpha < 10)
                && row.iter().any(|&alpha| alpha > 20 && alpha < 34),
            "disc edge and hairline need intermediate antialias coverage"
        );
        for (x, mirrored) in row.iter().zip(row.iter().rev()) {
            assert_eq!(x, mirrored, "disc is left-right symmetric");
        }

        let minus = icons.minus.as_bytes(0).expect("minus RGBA");
        let mut total = 0.0f32;
        let mut weighted_y = 0.0f32;
        for (index, value) in minus.as_chunks::<4>().0.iter().enumerate() {
            let alpha = value[3] as f32;
            total += alpha;
            weighted_y += alpha * (index / 64) as f32;
        }
        let centroid_y = weighted_y / total;
        assert!(
            (centroid_y - 31.5).abs() < 0.5,
            "minus vertical centroid {centroid_y} stays on texture centre"
        );
    }

    #[test]
    fn thumbnail_ring_has_round_antialiased_edges_and_hollow_centre() {
        let icons = ControlIcons::new();
        for (active, ring) in [
            (false, &icons.thumb_ring_idle),
            (true, &icons.thumb_ring_active),
        ] {
            let bytes = ring.as_bytes(0).expect("thumbnail ring RGBA");
            let alpha = |x: usize, y: usize| bytes[(y * 316 + x) * 4 + 3];
            assert_eq!(alpha(0, 0), 0, "rounded corner stays transparent");
            assert_eq!(alpha(158, 112), 0, "inside of frame is hollow");
            assert!(alpha(158, 0) > 0, "top hairline is visible");
            assert!(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] > 0 && pixel[3] < 100),
                "active={active} ring contains antialias coverage"
            );
        }
    }
}
