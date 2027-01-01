//! Exact port of Flutter `AerViewerLayout.soft` geometry (client coordinates).

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl RectF {
    pub fn right(self) -> f64 {
        self.left + self.width
    }
    #[cfg(test)]
    pub fn bottom(self) -> f64 {
        self.top + self.height
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    SoftWide,
    SoftCompact,
    Minimal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewerLayout {
    pub mode: Mode,
    pub edge: f64,
    pub panel: RectF,
    pub panel_radius: f64,
    pub photo: RectF,
    pub info: Option<RectF>,
    pub dock: RectF,
    pub info_overlay: bool,
}

/// `info_panel::render` draws the visible glass card this far below
/// `layout.info.top`.
pub const INFO_CARD_RENDER_TOP_PAD: f64 = 38.5;
/// At the 1600×1000 3:2 reference the framed photo starts at y=138.6 and the
/// visible card at y=143.5 (a 4.9px optical inset). Keep that relation for
/// every aspect ratio instead of pinning the info anchor to y=105.
const INFO_TO_PHOTO_TOP_OFFSET: f64 = INFO_CARD_RENDER_TOP_PAD - 4.9;

fn scaled_photo(frame: RectF) -> RectF {
    RectF {
        left: frame.left + frame.width * 0.05,
        top: frame.top + frame.height * 0.05,
        width: frame.width * 0.9,
        height: frame.height * 0.9,
    }
}

/// Same nominal ratios often differ by a single source pixel (the built-in
/// 3:2 photos are 2400×1598, 2400×1600 and 2400×1601). Snap only very small
/// deviations around common photographic ratios so the framed photo and its
/// dock do not jitter when such photos are switched; genuinely different
/// ratios retain their exact value.
fn stable_aspect_ratio(aspect: f64) -> f64 {
    const COMMON: [f64; 16] = [
        1.0 / 2.0,
        9.0 / 21.0,
        9.0 / 16.0,
        2.0 / 3.0,
        3.0 / 4.0,
        4.0 / 5.0,
        1.0,
        5.0 / 4.0,
        4.0 / 3.0,
        7.0 / 5.0,
        3.0 / 2.0,
        8.0 / 5.0,
        16.0 / 9.0,
        21.0 / 9.0,
        2.0,
        3.0,
    ];
    const TOLERANCE: f64 = 0.0025;
    for target in COMMON {
        if ((aspect - target) / target).abs() <= TOLERANCE {
            return target;
        }
    }
    aspect
}

fn framed_photo(envelope: RectF, aspect: f64) -> RectF {
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        stable_aspect_ratio(aspect)
    } else {
        1.5
    };
    let width = envelope.width.min(envelope.height * aspect);
    let height = width / aspect;
    RectF {
        left: envelope.left + (envelope.width - width) / 2.0,
        top: envelope.top + (envelope.height - height) / 2.0,
        width,
        height,
    }
}

/// `aspect_ratio` is source width / height. `maximized` removes the outer
/// rounded shell, `overlay_info_visible` matches the compact info overlay.
pub fn soft(
    width: f64,
    height: f64,
    maximized: bool,
    overlay_info_visible: bool,
    aspect_ratio: f64,
) -> ViewerLayout {
    let edge = if width >= 1280.0 {
        26.0
    } else if width >= 760.0 {
        18.0
    } else {
        10.0
    };
    let w = width - 2.0 * edge;
    let h = height - 2.0 * edge;
    let wide = w >= 1320.0 && h >= 790.0;
    let mut info = None;
    let mut info_overlay = false;
    let (photo_envelope, dock, content_left, content_top, content_right, content_bottom);
    if wide {
        let photo_top = 104.0;
        let dock_height = 100.0;
        let dock_bottom = 32.0;
        let gap = 20.0;
        let photo_height = h - photo_top - dock_height - dock_bottom - gap;
        let card_width = 306.0;
        let info_gap = 68.0;
        let max_photo_width = w - card_width - info_gap - 48.0;
        let photo_width = (photo_height * 1.5).min(max_photo_width);
        let group_width = photo_width + info_gap + card_width;
        let photo_left = (w - group_width) / 2.0;
        let card_left = photo_left + photo_width + info_gap;
        // Wide exhibition windows keep one stable Dock width so the new
        // mid-rail zoom slider never causes thumbnail/control geometry to jump
        // between landscape and portrait photographs.
        let dock_width = 960.0f64.min(photo_width);
        let dock_left = photo_left + (photo_width - dock_width) / 2.0;
        photo_envelope = RectF {
            left: photo_left,
            top: photo_top,
            width: photo_width,
            height: photo_height,
        };
        info = Some(RectF {
            left: card_left,
            top: 105.0,
            width: card_width,
            height: 0.0,
        });
        dock = RectF {
            left: dock_left,
            top: h - dock_bottom - dock_height,
            width: dock_width,
            height: dock_height,
        };
        content_left = photo_left.min(dock_left);
        content_top = photo_top;
        content_right =
            (card_left + card_width).max((photo_left + photo_width).max(dock_left + dock_width));
        content_bottom = h - dock_bottom;
    } else {
        let very_compact = w < 760.0;
        let dock_bottom = if very_compact { 16.0 } else { 24.0 };
        let dock_width = 900.0f64.min(w - if very_compact { 24.0 } else { 72.0 });
        let dock_left = (w - dock_width) / 2.0;
        let photo_top = if very_compact { 96.0 } else { 99.0 };
        let photo_bottom = dock_bottom + 100.0 + 20.0;
        let photo_height = (h - photo_top - photo_bottom).max(260.0);
        let max_photo_width = w - if very_compact { 28.0 } else { 72.0 };
        let photo_width = if very_compact {
            max_photo_width
        } else {
            max_photo_width.min(photo_height * 1.5)
        };
        let photo_left = (w - photo_width) / 2.0;
        photo_envelope = RectF {
            left: photo_left,
            top: photo_top,
            width: photo_width,
            height: photo_height,
        };
        dock = RectF {
            left: dock_left,
            top: h - dock_bottom - 100.0,
            width: dock_width,
            height: 100.0,
        };
        let mut left = photo_left.min(dock_left);
        let mut top = photo_top;
        let mut right = (photo_left + photo_width).max(dock_left + dock_width);
        let mut bottom = (photo_top + photo_height).max(dock_bottom + 100.0);
        if overlay_info_visible {
            info_overlay = true;
            let info_width = 306.0f64.min(w - 24.0);
            let info_right = w - if very_compact { 12.0 } else { 24.0 };
            info = Some(RectF {
                left: info_right - info_width,
                top: 28.0,
                width: info_width,
                height: h - 24.0 - 28.0,
            });
            left = left.min(info_right - info_width);
            top = top.min(28.0);
            right = right.max(info_right);
            bottom = bottom.max(h - 24.0);
        }
        content_left = left;
        content_top = top;
        content_right = right;
        content_bottom = bottom;
    }
    let panel = if maximized {
        RectF {
            left: 0.0,
            top: 0.0,
            width,
            height,
        }
    } else {
        let left = ((edge + content_left) / 2.0).clamp(0.0, width);
        let top = ((edge + content_top) / 2.0).clamp(0.0, height);
        let right = (width - (width - edge - content_right) / 2.0).clamp(0.0, width);
        let bottom = (height - (height - edge - content_bottom) / 2.0).clamp(0.0, height);
        RectF {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    };
    let envelope = scaled_photo(photo_envelope);
    let photo = framed_photo(envelope, aspect_ratio);
    let info_gap = info.map_or(0.0, |card| (card.left - envelope.right()) / 2.0);
    if wide && let Some(card) = info.as_mut() {
        card.left = (card.left - info_gap).max(photo.right() + info_gap);
        // `photo.top` moves down for aspect ratios wider than the 3:2
        // envelope because framed_photo centres the visible frame vertically.
        // Move the info anchor with it so the visible card top stays aligned
        // with the framed photo top for 16:9, 2:1, 21:9 and portrait images.
        card.top = photo.top - INFO_TO_PHOTO_TOP_OFFSET;
    }
    ViewerLayout {
        mode: if wide {
            Mode::SoftWide
        } else {
            Mode::SoftCompact
        },
        edge,
        panel,
        panel_radius: if maximized { 0.0 } else { 24.0 },
        photo,
        info,
        dock,
        info_overlay,
    }
}

/// Exact port of Flutter `AerViewerLayout.minimal`: a transparent floating
/// window containing only the framed photo and the attached same-width rail.
pub fn minimal(width: f64, height: f64, aspect_ratio: f64) -> ViewerLayout {
    let roomy = width >= 1440.0 && height >= 860.0;
    let very_compact = width < 760.0;
    let horizontal_margin = if roomy {
        80.0
    } else if very_compact {
        12.0
    } else {
        32.0
    };
    let top_margin = if roomy {
        30.0
    } else if height >= 700.0 {
        18.0
    } else {
        12.0
    };
    let bottom_margin = if roomy {
        48.0
    } else if height >= 700.0 {
        22.0
    } else {
        14.0
    };
    let gap = if roomy {
        24.0
    } else if height >= 700.0 {
        18.0
    } else {
        12.0
    };
    let dock_height = 88.0;
    let available_photo_height =
        (height - top_margin - gap - dock_height - bottom_margin).max(220.0);
    let max_photo_width = (width - 2.0 * horizontal_margin).max(260.0);
    let photo_height = available_photo_height.min(max_photo_width / 1.5);
    let photo_width = photo_height * 1.5;
    let photo_top = top_margin + (available_photo_height - photo_height) / 2.0;
    let photo_left = (width - photo_width) / 2.0;
    let visible_photo = framed_photo(
        scaled_photo(RectF {
            left: photo_left,
            top: photo_top,
            width: photo_width,
            height: photo_height,
        }),
        aspect_ratio,
    );
    let dock = RectF {
        left: visible_photo.left,
        top: visible_photo.top + visible_photo.height,
        width: visible_photo.width,
        height: dock_height,
    };
    ViewerLayout {
        mode: Mode::Minimal,
        edge: 0.0,
        panel: RectF {
            left: 0.0,
            top: 0.0,
            width: 0.0,
            height: 0.0,
        },
        panel_radius: 0.0,
        photo: visible_photo,
        info: None,
        dock,
        info_overlay: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 0.001, "{a} vs {b}");
    }

    #[test]
    fn default_1600_matches_flutter_reference_geometry() {
        let l = soft(1600.0, 1000.0, false, false, 1.5);
        assert_eq!(l.mode, Mode::SoftWide);
        close(l.edge, 26.0);
        assert_eq!(
            l.panel,
            RectF {
                left: 47.0,
                top: 65.0,
                width: 1506.0,
                height: 906.0
            }
        );
        close(l.photo.left, 119.9);
        close(l.photo.top, 138.6);
        close(l.photo.right(), 1054.1);
        close(l.photo.bottom(), 761.4);
        close(l.info.unwrap().left, 1114.05);
        assert_eq!(
            l.dock,
            RectF {
                left: 107.0,
                top: 816.0,
                width: 960.0,
                height: 100.0
            }
        );
        close(l.panel_radius, 24.0);
    }

    #[test]
    fn compact_overlay_matches_flutter_reference_geometry() {
        let l = soft(1024.0, 768.0, false, true, 1.5);
        assert_eq!(l.mode, Mode::SoftCompact);
        assert!(l.info_overlay);
        close(l.photo.left, 163.925);
        close(l.photo.top, 123.45);
        close(l.photo.right(), 824.075);
        close(l.photo.bottom(), 563.55);
        let card = l.info.unwrap();
        close(card.left, 658.0);
        close(card.top, 28.0);
        close(card.right(), 964.0);
        close(card.bottom(), 708.0);
    }

    #[test]
    fn info_card_tracks_framed_photo_top_for_other_aspect_ratios() {
        for aspect in [1.5, 16.0 / 9.0, 2.0, 21.0 / 9.0, 4.0 / 3.0, 2.0 / 3.0] {
            let layout = soft(1600.0, 1000.0, false, false, aspect);
            assert_eq!(layout.mode, Mode::SoftWide);
            let info = layout.info.expect("wide layout has an info anchor");
            let visible_card_top = info.top + INFO_CARD_RENDER_TOP_PAD;
            let inset = visible_card_top - layout.photo.top;
            assert!(
                (inset - 4.9).abs() < 0.001,
                "aspect {aspect}: card top {visible_card_top} vs photo top {} (inset {inset})",
                layout.photo.top
            );
        }
        close(
            soft(1600.0, 1000.0, false, false, 1.5).info.unwrap().top,
            105.0,
        );
    }

    #[test]
    fn minimal_floating_layout_matches_flutter_reference_geometry() {
        let landscape = minimal(1600.0, 1000.0, 1.5);
        assert_eq!(landscape.mode, Mode::Minimal);
        close(landscape.photo.left, 253.25);
        close(landscape.photo.top, 70.5);
        close(landscape.photo.width, 1093.5);
        close(landscape.photo.height, 729.0);
        close(landscape.dock.left, landscape.photo.left);
        close(landscape.dock.top, 799.5);
        close(landscape.dock.width, 1093.5);
        close(landscape.dock.height, 88.0);

        let portrait = minimal(1600.0, 1000.0, 0.784);
        close(portrait.photo.height, 729.0);
        close(portrait.photo.width, 571.536);
        close(portrait.photo.left, 514.232);
        close(portrait.dock.left, portrait.photo.left);
        close(portrait.dock.width, portrait.photo.width);
    }

    #[test]
    fn near_identical_ratios_share_one_stable_photo_and_rail_width() {
        let tall = minimal(1600.0, 1000.0, 2400.0 / 1598.0);
        let exact = minimal(1600.0, 1000.0, 2400.0 / 1600.0);
        let short = minimal(1600.0, 1000.0, 2400.0 / 1601.0);
        assert_eq!(tall.photo, exact.photo);
        assert_eq!(exact.photo, short.photo);
        assert_eq!(tall.dock, exact.dock);
        assert_eq!(exact.dock, short.dock);

        let different = minimal(1600.0, 1000.0, 4.0 / 3.0);
        assert!(different.photo.width < exact.photo.width - 1.0);
    }
}
