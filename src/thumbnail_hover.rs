//! Pointer feedback for the thumbnail rails shared by exhibition and minimal.
//! State changes only on hover enter/leave; window animation frames drive the
//! transforms for ~180ms and then stop. No image is decoded or re-uploaded.

use super::*;

pub(super) const THUMB_HOVER_DURATION_MS: u64 = 110;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ThumbnailSurface {
    Exhibition,
    Minimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HoveredThumbnail {
    surface: ThumbnailSurface,
    index: usize,
}

pub(super) struct ThumbnailHoverState {
    active: Option<HoveredThumbnail>,
    /// Starting opacity/transform weight for every thumbnail touched by the
    /// current transition. Retaining the measured current values makes quick
    /// A→B→A movement continue from where it was instead of snapping.
    levels: Vec<(HoveredThumbnail, f32)>,
    started: Option<Instant>,
}

impl ThumbnailHoverState {
    pub(super) fn new() -> Self {
        Self {
            active: None,
            levels: Vec::new(),
            started: None,
        }
    }

    fn progress(&self, now: Instant) -> f32 {
        let Some(started) = self.started else {
            return 1.0;
        };
        let t = (now.saturating_duration_since(started).as_secs_f32()
            / (THUMB_HOVER_DURATION_MS as f32 / 1000.0))
            .clamp(0.0, 1.0);
        // Cubic ease-out: immediate response with a soft landing. The old
        // smoothstep started too slowly and was perceived as sluggish.
        1.0 - (1.0 - t).powi(3)
    }

    fn amount_at(&self, thumbnail: HoveredThumbnail, progress: f32) -> f32 {
        let from = self
            .levels
            .iter()
            .find(|(level, _)| *level == thumbnail)
            .map_or(0.0, |(_, level)| *level);
        let target = if self.active == Some(thumbnail) {
            1.0
        } else {
            0.0
        };
        (from + (target - from) * progress).clamp(0.0, 1.0)
    }

    fn snapshot(&mut self, now: Instant) {
        let progress = self.progress(now);
        let active = self.active;
        for (level, from) in &mut self.levels {
            let target = if active == Some(*level) { 1.0 } else { 0.0 };
            *from = (*from + (target - *from) * progress).clamp(0.0, 1.0);
        }
        if let Some(thumbnail) = active
            && !self.levels.iter().any(|(level, _)| *level == thumbnail)
        {
            self.levels.push((thumbnail, progress));
        }
    }
}

impl StillApp {
    pub(super) fn thumbnail_hover_is_animating(&self) -> bool {
        self.thumbnail_hover.started.is_some_and(|started| {
            started.elapsed() < Duration::from_millis(THUMB_HOVER_DURATION_MS)
        })
    }

    pub(super) fn thumbnail_hover_amount(&self, surface: ThumbnailSurface, index: usize) -> f32 {
        let thumbnail = HoveredThumbnail { surface, index };
        self.thumbnail_hover
            .amount_at(thumbnail, self.thumbnail_hover.progress(Instant::now()))
    }

    /// Called by thumbnail `.on_hover(...)` listeners. Leaving an old tile can
    /// arrive just before entering its neighbour; only the currently active
    /// tile may clear hover state.
    pub(super) fn on_thumbnail_hover(
        &mut self,
        surface: ThumbnailSurface,
        index: usize,
        hovered: &bool,
        cx: &mut Context<Self>,
    ) {
        let thumbnail = HoveredThumbnail { surface, index };
        let next = if *hovered {
            Some(thumbnail)
        } else if self.thumbnail_hover.active == Some(thumbnail) {
            None
        } else {
            return;
        };
        if self.thumbnail_hover.active == next {
            return;
        }

        let now = Instant::now();
        self.thumbnail_hover.snapshot(now);
        self.thumbnail_hover.active = next;
        if let Some(active) = next
            && !self
                .thumbnail_hover
                .levels
                .iter()
                .any(|(level, _)| *level == active)
        {
            self.thumbnail_hover.levels.push((active, 0.0));
        }
        self.thumbnail_hover
            .levels
            .retain(|(level, value)| *value > 0.001 || Some(*level) == next);
        self.thumbnail_hover.started = Some(now);
        cx.notify();
    }

    pub(super) fn clear_thumbnail_hover(&mut self) {
        self.thumbnail_hover.active = None;
        self.thumbnail_hover.levels.clear();
        self.thumbnail_hover.started = None;
        self.album_detail_hovered = None;
        self.album_wall_hovered = None;
    }

    pub(super) fn on_album_detail_hover(
        &mut self,
        index: usize,
        hovered: &bool,
        cx: &mut Context<Self>,
    ) {
        let next = if *hovered {
            Some(index)
        } else if self.album_detail_hovered == Some(index) {
            None
        } else {
            return;
        };
        if self.album_detail_hovered != next {
            self.album_detail_hovered = next;
            cx.notify();
        }
    }

    pub(super) fn on_album_wall_hover(
        &mut self,
        id: String,
        hovered: &bool,
        cx: &mut Context<Self>,
    ) {
        let next = if *hovered {
            Some(id.clone())
        } else if self.album_wall_hovered.as_deref() == Some(id.as_str()) {
            None
        } else {
            return;
        };
        if self.album_wall_hovered != next {
            self.album_wall_hovered = next;
            cx.notify();
        }
    }
}

/// Soft shadow depends only on selection. Pointer focus uses light and colour,
/// never geometry, so the rail never reflows or resamples during hover.
pub(super) fn thumbnail_shadow(active: bool) -> (f32, f32, u32) {
    if active {
        (6.0, 12.0, 0xa3u32)
    } else {
        (3.0, 8.0, 0x52u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_keeps_its_soft_lift_without_pointer_geometry() {
        let inactive = thumbnail_shadow(false);
        let selected = thumbnail_shadow(true);
        assert_eq!(inactive, (3.0, 8.0, 0x52));
        assert_eq!(selected, (6.0, 12.0, 0xa3));
        assert!(selected.0 > inactive.0);
        assert!(selected.1 > inactive.1);
        assert!(selected.2 > inactive.2);
    }
}
