// SPDX-License-Identifier: GPL-3.0-only

//! Mini windows: compact single-page windows for links other apps open and for page popups. They
//! have no tab strip, address bar or saved session, and close with their last page.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use elaris_ui::Tx;

use super::AppState;
use crate::tab::TabId;
use crate::ui::viewport::focus_key;

/// What a mini window opens once it exists.
pub(super) enum MiniStart {
    /// A web address another app asked to open.
    Url(String),
    /// A popup a page opened. It waits for the engine, then takes over the pending view.
    Popup { source: TabId, request: u64 },
}

static MINI_WINDOWS: OnceLock<Mutex<HashSet<u64>>> = OnceLock::new();

fn registry() -> std::sync::MutexGuard<'static, HashSet<u64>> {
    MINI_WINDOWS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn is_mini_window(id: u64) -> bool {
    MINI_WINDOWS.get().is_some_and(|windows| {
        windows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&id)
    })
}

pub(super) fn forget(id: u64) {
    if let Some(windows) = MINI_WINDOWS.get() {
        windows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
    }
}

impl AppState {
    fn external_window(url: String) -> Self {
        Self::build(None, false).into_mini(MiniStart::Url(url))
    }

    /// Ladybird adopts the view in the opener's session. Its UI must use the same profile.
    pub(super) fn popup_window(&self, source: TabId, request: u64) -> Option<Self> {
        Some(
            self.new_window_for_detach()?
                .into_mini(MiniStart::Popup { source, request }),
        )
    }

    fn into_mini(mut self, start: MiniStart) -> Self {
        self.omnibox.close();
        self.mini = true;
        self.sidebar.collapsed = true;
        registry().insert(self.window_id);
        self.mini_start = Some(start);
        self
    }

    pub(crate) fn is_mini(&self) -> bool {
        self.mini
    }
}

/// Opens the pending page once possible, and closes the window when its last page goes.
pub(super) fn poll(state: &mut AppState, tx: &mut Tx) -> bool {
    if let Some(url) = state.launch_link.take() {
        open_external_url(state, &url, tx);
        return true;
    }
    if !state.mini {
        return false;
    }
    match state.mini_start.take() {
        Some(MiniStart::Url(url)) => {
            if state.browser.open_tab(&url).is_ok() {
                tx.focus(focus_key(&state.browser), false);
            } else {
                tx.close_window();
            }
            true
        }
        Some(MiniStart::Popup { source, request }) if state.browser.engine_ready() => {
            state.browser.insert_popup(source, request, true);
            tx.focus(focus_key(&state.browser), false);
            true
        }
        pending @ Some(_) => {
            state.mini_start = pending;
            false
        }
        None => {
            if state.browser.tabs().is_empty() {
                tx.close_window();
            }
            false
        }
    }
}

/// Rune's hook for a link another app opened with Elaris.
pub(crate) fn open_external_url(state: &mut AppState, url: &str, tx: &mut Tx) {
    if let Some(url) = web_address(url)
        && !state.route_external(&url, tx)
    {
        crate::queue_browser_window(AppState::external_window(url), None);
    }
}

/// Moves the mini window's page into a full browser window.
pub(crate) fn open_in_browser(state: &mut AppState, tx: &mut Tx) {
    let Some(url) = state
        .browser
        .active_tab()
        .map(|tab| tab.url.clone())
        .filter(|url| url != "about:blank")
    else {
        return;
    };
    let Some(full) = destination(state, &url) else {
        state.toasts.show(tx, "Couldn’t open this page in Elaris");
        return;
    };
    crate::queue_browser_window(full, None);
    tx.close_window();
}

// Establish the same profile and privacy mode before the first navigation.
fn destination(state: &AppState, url: &str) -> Option<AppState> {
    let mut full = state.new_window_for_detach()?;
    if full.browser.open_tab(url).is_err() {
        super::unregister_window(full.window_id);
        return None;
    }
    Some(full)
}

/// The link as an http or https address, or None for anything else. It comes from outside the
/// app, so nothing but a plain web address gets through.
pub(super) fn web_address(link: &str) -> Option<String> {
    let link = link.trim();
    let (scheme, rest) = link.split_once("://")?;
    let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (web && !host.is_empty() && !link.chars().any(|c| c.is_control() || c.is_whitespace()))
        .then(|| link.to_owned())
}

#[cfg(test)]
mod tests {
    use super::web_address;
    use crate::app::{AppState, is_mini_window};
    use crate::omnibox::Mode;

    #[test]
    fn mini_window_has_no_sidebar_address_bar_or_saved_session() {
        let mut mini = AppState::external_window("https://example.com/".into());
        assert!(mini.is_mini() && mini.sidebar.collapsed && !mini.omnibox.open);
        assert!(is_mini_window(mini.window_id));
        mini.open_omnibox(Mode::New);
        assert!(!mini.omnibox.open);
        assert!(!AppState::new_window().is_mini());
        crate::app::unregister_window(mini.window_id);
        assert!(!is_mini_window(mini.window_id));
    }

    #[test]
    fn mini_promotion_preserves_privacy_before_navigation() {
        for private in [false, true] {
            let mut opener = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
            opener.discard_startup_tab();
            if private {
                opener.make_private();
            }
            let popup = opener.popup_window(crate::tab::TabId::next(), 1).unwrap();
            assert_eq!(popup.browser.private, private);
            assert!(popup.is_mini());
            assert!(std::sync::Arc::ptr_eq(&opener.shared, &popup.shared));
            let url = "https://example.com/private";
            let full = super::destination(&popup, url).unwrap();
            assert!(std::sync::Arc::ptr_eq(&popup.shared, &full.shared));
            assert_eq!(full.browser.private, private);
            assert_eq!(full.browser.active_tab().unwrap().url, url);
            assert!(!full.is_mini());
            crate::app::unregister_window(full.window_id);
            crate::app::unregister_window(popup.window_id);
            crate::app::unregister_window(opener.window_id);
        }
    }

    #[test]
    fn mini_find_and_notifications_are_visible() {
        let mut state = AppState::external_window("https://example.com/".into());
        super::poll(&mut state, &mut elaris_ui::Tx::default());
        state.settings.address_bar = elaris_core::settings::AddressBarPosition::CompactToolbar;
        assert!(!state.toolbar_address_bar());
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            crate::ui::theme::MINI_WINDOW_MIN_SIZE,
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.update(|state, tx| {
            state.open_find(tx);
            state.toasts.show(tx, "Link copied");
        });
        runtime.frame(0.01);
        let elements = runtime.elements();
        let page = elements
            .iter()
            .find(|e| e.key.as_deref() == Some(crate::ui::VIEWPORT))
            .unwrap();
        assert_eq!(page.target[1], crate::ui::theme::HEADER_HEIGHT);
        for key in ["find-bar", "toasts"] {
            assert!(
                elements.iter().any(|e| e.key.as_deref() == Some(key)),
                "{key}"
            );
        }
        crate::app::unregister_window(runtime.state.window_id);
    }

    #[test]
    fn page_popup_keeps_its_originating_privacy_mode() {
        for opener in [AppState::new_window(), AppState::new_private_window()] {
            let popup = opener
                .popup_window(opener.browser.active_tab().unwrap().id(), 1)
                .unwrap();
            assert_eq!(popup.browser.private, opener.browser.private);
            assert!(popup.browser.tabs().is_empty());
            crate::app::unregister_window(popup.window_id);
            crate::app::unregister_window(opener.window_id);
        }
    }

    #[test]
    fn external_links_must_be_plain_web_addresses() {
        assert_eq!(
            web_address(" https://example.com/a?b#c "),
            Some("https://example.com/a?b#c".into())
        );
        assert!(web_address("HTTP://example.com").is_some());
        for rejected in [
            "file:///etc/passwd",
            "elaris://settings",
            "javascript:alert(1)",
            "https://",
            "https:///path",
            "https://exa mple.com",
            "https://exa\0mple.com",
            "example.com",
        ] {
            assert_eq!(web_address(rejected), None, "{rejected}");
        }
    }
}
