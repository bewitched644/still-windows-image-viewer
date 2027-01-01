//! Top-level window silhouette contract.
//!
//! Views describe only logical shapes. The STILL presentation surface owns
//! the real HWND output, creates analytic coverage in its fragment shader and
//! submits premultiplied alpha once. No GPUI view calls Win32 or builds a
//! native region.

use super::layout::RectF;
use still_presentation::{PresentationShape, RoundedRect};

/// Opaque GPUI canvas extends this far beyond every visible silhouette. GPUI
/// antialiases its own image/background quads on fractional right/bottom
/// bounds; without bleed that internal fade falls inside our mask and becomes
/// a grey rim. The bleed is clipped away by the final presentation pass, so
/// only fully opaque interior scene pixels ever reach the silhouette.
pub(super) const CONTENT_BLEED: f32 = 8.0;
/// Corner radius of the floating minimal card in logical px.
pub(super) const MINIMAL_CORNER_RADIUS: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RoundedRegion {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    radius: f32,
}

impl RoundedRegion {
    fn from_rect(rect: RectF, radius: f32) -> Self {
        Self {
            left: rect.left as f32,
            top: rect.top as f32,
            width: rect.width as f32,
            height: rect.height as f32,
            radius,
        }
    }

    /// Converts logical layout units to physical presentation pixels and snaps
    /// the four straight bounds to the physical pixel grid. Fractional bounds
    /// would make a straight bottom/right edge claim a fractional-alpha column
    /// or row, which reads as a grey line over a light desktop. Snapping moves
    /// a bound by less than half a pixel; corners keep analytic SDF coverage
    /// over the snapped rectangle.
    fn physical(self, scale: f32) -> RoundedRect {
        let left = (self.left * scale).round();
        let top = (self.top * scale).round();
        RoundedRect {
            left,
            top,
            right: ((self.left + self.width) * scale).round(),
            bottom: ((self.top + self.height) * scale).round(),
            radius: self.radius * scale,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum WindowShape {
    Full,
    Exhibition {
        panel: RoundedRegion,
    },
    Minimal {
        photo: RoundedRegion,
        dock: RoundedRegion,
    },
}

impl WindowShape {
    pub(super) fn exhibition(panel: RectF, maximized: bool) -> Self {
        if maximized {
            Self::Full
        } else {
            Self::Exhibition {
                panel: RoundedRegion::from_rect(panel, 24.0),
            }
        }
    }

    pub(super) fn minimal(photo: RectF, dock: RectF, maximized: bool) -> Self {
        if maximized {
            Self::Full
        } else {
            Self::Minimal {
                // One continuous outer silhouette with a small radius: the
                // photo/rail seam stays straight so no notch appears.
                photo: RoundedRegion::from_rect(photo, MINIMAL_CORNER_RADIUS),
                dock: RoundedRegion::from_rect(dock, MINIMAL_CORNER_RADIUS),
            }
        }
    }

    pub(super) fn presentation(&self, scale: f32) -> PresentationShape {
        match self {
            Self::Full => PresentationShape::Full,
            Self::Exhibition { panel } => PresentationShape::single(panel.physical(scale)),
            Self::Minimal { photo, dock } => {
                let photo = photo.physical(scale);
                let dock = dock.physical(scale);
                // Photo and attached rail form one opaque silhouette. A single
                // snapped rectangle rounds only the four outer corners.
                PresentationShape::single(RoundedRect {
                    left: photo.left.min(dock.left),
                    top: photo.top.min(dock.top),
                    right: photo.right.max(dock.right),
                    bottom: photo.bottom.max(dock.bottom),
                    radius: MINIMAL_CORNER_RADIUS * scale,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_shape_scales_geometry_and_radius_together() {
        let rect = RectF {
            left: 47.0,
            top: 65.0,
            width: 1506.0,
            height: 906.0,
        };
        let shape = WindowShape::exhibition(rect, false).presentation(1.5);
        let PresentationShape::Rounded(regions) = shape else {
            panic!("windowed exhibition must be rounded");
        };
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].left, 71.0);
        assert_eq!(regions[0].top, 98.0);
        assert_eq!(regions[0].right, 2330.0);
        assert_eq!(regions[0].bottom, 1457.0);
        assert_eq!(regions[0].radius, 36.0);
    }

    #[test]
    fn maximized_shape_is_full_and_minimal_is_one_small_rounded_region() {
        let rect = RectF {
            left: 0.0,
            top: 0.0,
            width: 100.0,
            height: 80.0,
        };
        assert_eq!(
            WindowShape::exhibition(rect, true).presentation(1.0),
            PresentationShape::Full
        );
        let dock = RectF {
            left: 10.0,
            top: 90.0,
            width: 80.0,
            height: 44.0,
        };
        let PresentationShape::Rounded(regions) =
            WindowShape::minimal(rect, dock, false).presentation(1.0)
        else {
            panic!("minimal must expose one small rounded region");
        };
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].radius, MINIMAL_CORNER_RADIUS);
        assert_eq!(regions[0].left, 0.0);
        assert_eq!(regions[0].top, 0.0);
        assert_eq!(regions[0].right, 100.0);
        assert_eq!(regions[0].bottom, 134.0);
    }
}
