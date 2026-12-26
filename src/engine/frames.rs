// SPDX-License-Identifier: GPL-3.0-only

//! Which of Ladybird's frames the engine shows. A ready-to-paint event can repeat a frame already
//! shown, and during a scale change Ladybird can still present frames laid out at the old one;
//! copying either would be wasted work, or show the page at the wrong size.

/// Frames laid out at a different display scale than the viewport's are stale.
const SCALE_TOLERANCE: f64 = 1e-3;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// The frame on show already.
    Duplicate,
    /// Laid out at a display scale the viewport no longer has.
    Stale,
    /// New, after `skipped` frames Ladybird presented that were replaced before the engine took
    /// them.
    Show { skipped: u64 },
}

#[derive(Default)]
pub(super) struct FrameGate {
    /// The display scale the view was last laid out at.
    scale: Option<f64>,
    /// The serial of the frame on show.
    serial: Option<u64>,
    /// A renderer handoff may replay the current frame before the next layout finishes.
    allow_stale_once: bool,
    popup: Option<PopupPaint>,
}

#[derive(Default)]
struct PopupPaint {
    preferred: Option<[u32; 2]>,
    layout: Option<[u32; 2]>,
    viewport: [u32; 2],
}

impl PopupPaint {
    fn confirmed(&self) -> bool {
        self.preferred.is_some() && self.preferred == self.layout
    }
}

// Only the engine thread shows frames, which a build without the bridge lacks.
#[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
impl FrameGate {
    pub(super) fn new(extension_popup: bool) -> Self {
        Self {
            popup: extension_popup.then(PopupPaint::default),
            ..Self::default()
        }
    }

    pub(super) fn laid_out_at(&mut self, scale: f64) {
        self.scale = Some(scale);
    }

    pub(super) fn matches_scale(&self, scale: f64) -> bool {
        self.scale
            .is_none_or(|wanted| (scale - wanted).abs() <= SCALE_TOLERANCE)
    }

    /// Whether to show the frame with `serial`, laid out at `scale`.
    pub(super) fn check(&self, serial: u64, scale: f64) -> Verdict {
        if self.serial == Some(serial) {
            Verdict::Duplicate
        } else if !self.allow_stale_once && !self.matches_scale(scale) {
            Verdict::Stale
        } else {
            Verdict::Show {
                skipped: self.serial.map_or(0, |s| serial.saturating_sub(s + 1)),
            }
        }
    }

    /// Whether a frame is on show and no renderer handoff waits to replay it.
    pub(super) fn has_frame(&self) -> bool {
        self.serial.is_some()
    }

    pub(super) fn resize_popup(&mut self, viewport: [u32; 2]) {
        if let Some(popup) = &mut self.popup {
            popup.viewport = viewport;
        }
    }

    pub(super) fn wait_for_popup_frame(&mut self, size: [u32; 2]) -> bool {
        let Some(popup) = &mut self.popup else {
            return false;
        };
        popup.preferred = Some(size);
        true
    }

    pub(super) fn confirm_popup_layout(&mut self, size: [u32; 2]) {
        if let Some(popup) = &mut self.popup {
            popup.layout = Some(size);
        }
    }

    pub(super) fn popup_laid_out(&self) -> bool {
        self.popup.as_ref().is_some_and(PopupPaint::confirmed)
    }

    pub(super) fn accepts_size(&self, size: [u32; 2]) -> bool {
        self.popup
            .as_ref()
            .is_none_or(|popup| popup.confirmed() && popup.viewport == size)
    }

    pub(super) fn take_painted_popup(&mut self) -> Option<[u32; 2]> {
        if self.popup_laid_out() && self.has_frame() {
            return self.popup.take()?.preferred;
        }
        None
    }

    pub(super) fn forget_frame(&mut self) {
        self.serial = None;
    }

    /// Lets a renderer handoff replay the displayed frame even if a resize is still settling.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) fn replay_current_frame(&mut self) {
        self.serial = None;
        self.allow_stale_once = true;
    }

    /// Records the frame as on show.
    pub(super) fn shown(&mut self, serial: u64) {
        self.serial = Some(serial);
        self.allow_stale_once = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_sizing_frames_never_take_a_render_buffer_before_the_first_full_paint() {
        for (scale, width) in [(1, 302), (2, 302), (2, 220)] {
            let mut gate = FrameGate::new(true);
            let initial = [25 * scale; 2];
            let viewport = [width * scale, 308 * scale];
            gate.resize_popup(initial);
            for _ in 0..10 {
                assert!(!gate.accepts_size(initial));
            }
            gate.confirm_popup_layout([302, 100]);
            assert!(!gate.popup_laid_out());
            assert!(gate.wait_for_popup_frame([302, 100]));
            assert!(gate.popup_laid_out());
            assert!(gate.wait_for_popup_frame([302, 308]));
            gate.confirm_popup_layout([302, 100]);
            assert!(!gate.popup_laid_out());
            gate.resize_popup(viewport);
            assert!(!gate.accepts_size(viewport));
            gate.confirm_popup_layout([302, 308]);
            assert!(gate.popup_laid_out());
            assert!(!gate.accepts_size(initial));
            assert!(!gate.accepts_size([width * scale, 25 * scale]));
            assert_eq!(gate.take_painted_popup(), None);
            assert!(gate.accepts_size(viewport));
            gate.shown(11);
            assert_eq!(gate.take_painted_popup(), Some([302, 308]));
            assert_eq!(gate.take_painted_popup(), None);
            assert!(!gate.wait_for_popup_frame([300, 200]));
            assert!(gate.accepts_size([300 * scale, 200 * scale]));
        }
    }

    #[test]
    fn shows_new_frames_and_counts_those_it_missed() {
        let mut gate = FrameGate::default();
        assert_eq!(gate.check(1, 2.0), Verdict::Show { skipped: 0 });
        gate.shown(1);
        assert_eq!(gate.check(1, 2.0), Verdict::Duplicate);
        assert_eq!(gate.check(4, 2.0), Verdict::Show { skipped: 2 });
    }

    #[test]
    fn drops_frames_at_an_old_scale() {
        let mut gate = FrameGate::default();
        gate.laid_out_at(2.0);
        assert_eq!(gate.check(1, 1.0), Verdict::Stale);
        assert_eq!(gate.check(1, 2.0 + 1e-6), Verdict::Show { skipped: 0 });
    }

    #[test]
    fn records_the_newest_frame() {
        let mut gate = FrameGate::default();
        gate.shown(1);
        gate.shown(2);
        assert_eq!(gate.check(2, 1.0), Verdict::Duplicate);
        assert_eq!(gate.check(3, 1.0), Verdict::Show { skipped: 0 });
    }

    #[test]
    fn a_replay_is_due_until_its_frame_shows() {
        let mut gate = FrameGate::default();
        assert!(!gate.has_frame());
        gate.shown(1);
        assert!(gate.has_frame());
        gate.replay_current_frame();
        assert!(!gate.has_frame());
        gate.shown(1);
        assert!(gate.has_frame());
    }

    #[test]
    fn renderer_handoff_replays_one_frame_at_the_previous_scale() {
        let mut gate = FrameGate::default();
        gate.laid_out_at(2.0);
        gate.shown(1);
        gate.replay_current_frame();

        assert_eq!(gate.check(1, 1.0), Verdict::Show { skipped: 0 });
        gate.shown(1);
        assert_eq!(gate.check(2, 1.0), Verdict::Stale);
    }
}
