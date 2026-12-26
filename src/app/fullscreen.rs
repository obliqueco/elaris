// SPDX-License-Identifier: GPL-3.0-only

use super::AppState;
use elaris_ui::{Tx, WindowGeometry};

#[derive(Default)]
pub(super) struct PageFullscreen {
    window_fullscreen: bool,
    phase: Phase,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    PageOnly,
    OwnsWindowFullscreen,
    // The compositor has yet to confirm our request to leave fullscreen.
    RestoringWindow,
}

impl AppState {
    pub(crate) fn on_window_geometry(&mut self, geometry: WindowGeometry, tx: &mut Tx) -> bool {
        #[cfg(all(target_os = "linux", feature = "ladybird-bridge"))]
        self.browser
            .set_display(elaris::engine_api::DisplayMetadata {
                id: geometry.wayland_output,
                refresh_rate: geometry
                    .refresh_millihertz
                    .map_or(60.0, |mhz| f64::from(mhz) / 1000.0),
            });
        #[cfg(target_os = "linux")]
        if self.setup.is_none() && geometry.has_output && !geometry.full_screen {
            crate::platform::window_size::WindowSize::observe(
                &mut self.window_size,
                geometry.physical_size,
                geometry.scale_factor,
                geometry.maximized,
            );
        }
        #[cfg(target_os = "linux")]
        if geometry.full_screen {
            self.browser
                .confirm_fullscreen_size(geometry.physical_size, geometry.scale_factor);
        }
        let page_fullscreen = self
            .browser
            .active_tab()
            .is_some_and(crate::tab::Tab::wants_fullscreen);
        if let Some(fullscreen) = self
            .fullscreen
            .observe_window(geometry.full_screen, page_fullscreen)
        {
            tx.set_full_screen(fullscreen);
        }
        false
    }
}

impl PageFullscreen {
    pub(super) fn observe_window(
        &mut self,
        fullscreen: bool,
        page_fullscreen: bool,
    ) -> Option<bool> {
        if self.window_fullscreen
            && !fullscreen
            && matches!(self.phase, Phase::OwnsWindowFullscreen)
        {
            self.phase = Phase::PageOnly;
        }
        self.window_fullscreen = fullscreen;
        if !fullscreen && matches!(self.phase, Phase::RestoringWindow) {
            self.phase = Phase::Idle;
            return self.update_page(page_fullscreen);
        }
        None
    }

    pub(super) fn update_page(&mut self, fullscreen: bool) -> Option<bool> {
        use Phase::*;

        match (&self.phase, fullscreen) {
            (Idle, true) if self.window_fullscreen => {
                self.phase = PageOnly;
                None
            }
            // A delayed exit and a manual fullscreen look identical until the window
            // actually leaves fullscreen. Only take ownership once it does.
            (RestoringWindow, true) if self.window_fullscreen => None,
            (Idle | RestoringWindow, true) => {
                self.phase = OwnsWindowFullscreen;
                Some(true)
            }
            (PageOnly, false) => {
                self.phase = Idle;
                None
            }
            (OwnsWindowFullscreen, false) => {
                // Entry can still arrive after we request exit.
                self.phase = RestoringWindow;
                Some(false)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_fullscreen_preserves_an_already_fullscreen_window() {
        let mut state = PageFullscreen::default();
        assert_eq!(state.observe_window(true, false), None);
        assert_eq!(state.update_page(true), None);
        assert_eq!(state.update_page(false), None);
    }

    #[test]
    fn page_fullscreen_restores_a_window_it_took_fullscreen() {
        let mut state = PageFullscreen::default();
        assert_eq!(state.update_page(true), Some(true));
        assert_eq!(state.observe_window(true, true), None);
        assert_eq!(state.update_page(true), None);
        assert_eq!(state.update_page(false), Some(false));
        assert_eq!(state.observe_window(false, false), None);
        assert_eq!(state.update_page(false), None);
    }

    #[test]
    fn page_fullscreen_releases_ownership_on_native_exit() {
        let mut state = PageFullscreen::default();
        assert_eq!(state.update_page(true), Some(true));
        assert_eq!(state.observe_window(true, true), None);
        assert_eq!(state.observe_window(false, true), None);
        assert_eq!(state.update_page(false), None);

        assert_eq!(state.observe_window(true, false), None);
        assert_eq!(state.update_page(true), None);
        assert_eq!(state.observe_window(false, true), None);
        assert_eq!(state.update_page(false), None);
    }

    #[test]
    fn page_fullscreen_handles_late_entry_after_exit() {
        let mut state = PageFullscreen::default();
        assert_eq!(state.update_page(true), Some(true));
        assert_eq!(state.update_page(false), Some(false));
        assert_eq!(state.observe_window(true, false), None);
        assert_eq!(state.update_page(true), None);
        assert_eq!(state.observe_window(false, true), Some(true));
        assert_eq!(state.observe_window(true, true), None);
        assert_eq!(state.update_page(false), Some(false));
    }

    #[test]
    fn page_fullscreen_preserves_manual_entry_without_an_intervening_windowed_sample() {
        let mut state = PageFullscreen::default();
        assert_eq!(state.update_page(true), Some(true));
        assert_eq!(state.observe_window(true, true), None);
        assert_eq!(state.update_page(false), Some(false));
        assert_eq!(state.update_page(true), None);
        assert_eq!(state.update_page(false), None);
        assert_eq!(state.observe_window(false, false), None);
    }

    #[test]
    fn page_fullscreen_reenters_when_the_compositor_finally_confirms_exit() {
        let mut state = PageFullscreen::default();
        assert_eq!(state.update_page(true), Some(true));
        assert_eq!(state.observe_window(true, true), None);
        assert_eq!(state.update_page(false), Some(false));
        assert_eq!(state.update_page(true), None);
        assert_eq!(state.update_page(true), None);
        assert_eq!(state.observe_window(false, true), Some(true));
        assert_eq!(state.update_page(true), None);
        assert_eq!(state.update_page(false), Some(false));
    }
}
