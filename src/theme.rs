//! Shared STILL design tokens.
//!
//! The ink-glass language uses a small set of base colours. Keeping them here
//! lets every surface derive alpha variants from the same RGB value instead of
//! copying near-identical literals across settings, wallpaper and viewer code.

/// Warm ivory body copy shared by the viewer, settings cards and export panel.
pub(super) const WARM_IVORY: u32 = 0xf5f0e7;
/// Brighter ivory used for headings, selected labels and primary values.
pub(super) const BRIGHT_IVORY: u32 = 0xfff8ed;
/// Exhibition's near-white ink, also reused by minimal rail controls.
pub(super) const EXHIBITION_INK: u32 = 0xf5f2e8;
/// Sage-grey secondary copy.
pub(super) const EXHIBITION_MUTED: u32 = 0x93a6a1;
/// Cool grey-cyan selection accent.
pub(super) const COOL_ACCENT: u32 = 0xa6c2cc;
/// Deeper grey-cyan used for accent text on bright glass.
pub(super) const COOL_ACCENT_DEEP: u32 = 0x6f9ba6;
/// Near-white active indicator.
pub(super) const EXHIBITION_INDICATOR: u32 = 0xf1f4ed;
/// Warm champagne hover accent reserved for unselected thumbnails.
pub(super) const HOVER_CHAMPAGNE: u32 = 0xf3c790;
/// Soft warm hairline used on settings glass cards.
pub(super) const WARM_HAIRLINE: u32 = 0xf5f2ea;

/// Flat Logo v3 final brand colours used by the first-launch empty state.
/// The empty stage is deliberately flat: solid fills and 1px lines only.
pub(super) const FLAT_INK: u32 = 0x0d1418;
pub(super) const FLAT_TEAL: u32 = 0x17323c;
pub(super) const FLAT_MIST: u32 = 0xa6c2cc;
pub(super) const FLAT_IVORY: u32 = 0xf1f4ed;

/// Combines a six-digit RGB token with an alpha byte into the `0xRRGGBBAA`
/// form GPUI's `rgba` expects.
pub(super) const fn with_alpha(rgb: u32, alpha: u8) -> u32 {
    ((rgb & 0x00ff_ffff) << 8) | alpha as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_preserves_the_source_rgb_channels() {
        assert_eq!(with_alpha(WARM_IVORY, 0x88), 0xf5f0e788);
        assert_eq!(with_alpha(COOL_ACCENT, 0xff), 0xa6c2ccff);
        assert_eq!(with_alpha(0x123456, 0x00), 0x12345600);
    }
}
