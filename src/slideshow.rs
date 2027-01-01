//! Slideshow policy and generation tokens, independent of GPUI timers.

pub(super) const INTERVALS: [u32; 3] = [3, 5, 10];

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SlideshowRun {
    pub(super) active: bool,
    pub(super) looped: bool,
    pub(super) generation: u64,
}

impl SlideshowRun {
    pub(super) fn start(&mut self, looped: bool) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.active = true;
        self.looped = looped;
        self.generation
    }

    pub(super) fn stop(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.active = false;
        self.generation
    }

    pub(super) fn is_current(&self, generation: u64) -> bool {
        self.active && self.generation == generation
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SlideStep {
    Advance(usize),
    Completed,
}

/// The final photograph is never shown twice in one-shot mode: a timer flush
/// after reaching it completes the run. Looping wraps explicitly to the first
/// available slide. An empty collection is a completed run, never a panic.
pub(super) fn next_slide(current: usize, count: usize, looped: bool) -> SlideStep {
    if count <= 1 || current + 1 >= count {
        if looped && count > 1 {
            SlideStep::Advance(0)
        } else {
            SlideStep::Completed
        }
    } else {
        SlideStep::Advance(current + 1)
    }
}

pub(super) fn normalize_interval(seconds: u32) -> u32 {
    INTERVALS
        .into_iter()
        .find(|candidate| *candidate == seconds)
        .unwrap_or(5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_advances_then_completes_at_the_last_photo() {
        assert_eq!(next_slide(0, 3, false), SlideStep::Advance(1));
        assert_eq!(next_slide(1, 3, false), SlideStep::Advance(2));
        assert_eq!(next_slide(2, 3, false), SlideStep::Completed);
        assert_eq!(next_slide(0, 1, false), SlideStep::Completed);
        assert_eq!(next_slide(0, 1, true), SlideStep::Completed);
    }

    #[test]
    fn looping_is_explicit_and_stale_generations_cannot_fire() {
        assert_eq!(next_slide(2, 3, true), SlideStep::Advance(0));
        let mut run = SlideshowRun::default();
        let first = run.start(false);
        assert!(run.is_current(first));
        let stopped = run.stop();
        assert!(!run.is_current(first));
        let second = run.start(true);
        assert!(run.is_current(second));
        assert!(!run.is_current(first));
        assert!(stopped != second);
        run.stop();
        assert!(!run.is_current(second));
    }

    #[test]
    fn only_the_three_offered_intervals_are_accepted() {
        assert_eq!(normalize_interval(3), 3);
        assert_eq!(normalize_interval(5), 5);
        assert_eq!(normalize_interval(10), 10);
        assert_eq!(normalize_interval(0), 5);
        assert_eq!(normalize_interval(99), 5);
    }
}
