//! Shared motion timing tokens.
//!
//! Durations live in one place so the photo crossfade, wall colour transition,
//! album page turn and wheel gesture gate keep the same rhythm when tuned.

use std::time::Duration;

/// Main photo crossfade in exhibition and minimal.
pub(super) const PHOTO_CROSSFADE: Duration = Duration::from_millis(320);
/// Wall material transition after selecting another photograph.
pub(super) const WALL_CROSSFADE: Duration = Duration::from_millis(520);
/// Album salon page turn and wallpaper detail flow.
pub(super) const PAGE_TURN: Duration = Duration::from_millis(280);
/// Wallpaper gallery page turn.
pub(super) const GALLERY_PAGE_TURN: Duration = Duration::from_millis(220);
/// Wheel velocity gate shared by album and tray page turns.
pub(super) const WHEEL_COOLDOWN: Duration = Duration::from_millis(360);
