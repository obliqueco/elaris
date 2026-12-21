// SPDX-License-Identifier: GPL-3.0-only

//! Suspends page rendering while a browser window is out of view.

use elaris_ui::Tx;

use super::AppState;

impl AppState {
    /// Pauses page rendering while the window is hidden or inactive, then resumes immediately
    /// when it becomes visible and active again.
    pub(crate) fn poll_idle(&mut self, tx: &mut Tx) -> bool {
        let focused = self.browser.window_focused();
        #[cfg(target_os = "macos")]
        let application_active = !focused && crate::platform::macos::window::application_active();
        #[cfg(target_os = "linux")]
        let application_active = !focused;
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let application_active = false;

        let active = browser_window_active(
            tx.window_visible(),
            self.is_mini(),
            focused,
            application_active,
        );
        let previous = self.window_active.replace(active);
        if previous == Some(active) {
            return false;
        }

        if active {
            self.browser.resume_window();
            // The first activation finds nothing focused; keys then go to the page, as in other browsers.
            if previous == Some(false) || tx.focused().is_none() {
                tx.focus_when_shown(crate::ui::viewport::page_focus_key(&self.browser), false);
            }
        } else {
            self.browser.suspend_window();
        }
        true
    }
}

fn browser_window_active(
    visible: bool,
    mini: bool,
    focused: bool,
    application_active: bool,
) -> bool {
    visible
        && (mini
            || focused
            || (cfg!(any(target_os = "macos", target_os = "linux")) && application_active))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_windows_follow_visibility_without_requiring_focus() {
        assert!(browser_window_active(true, true, false, false));
        assert!(!browser_window_active(false, true, true, true));
    }

    #[test]
    fn a_visible_focused_window_is_active() {
        assert!(browser_window_active(true, false, true, false));
    }

    #[test]
    fn a_hidden_window_is_inactive_even_when_the_app_is_active() {
        assert!(!browser_window_active(false, false, false, true));
    }

    #[test]
    fn native_ui_keeps_pages_visible_while_the_app_is_active() {
        assert_eq!(
            browser_window_active(true, false, false, true),
            cfg!(any(target_os = "macos", target_os = "linux"))
        );
        assert!(!browser_window_active(true, false, false, false));
    }
}
