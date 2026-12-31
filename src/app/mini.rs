// SPDX-License-Identifier: GPL-3.0-only

//! Mini windows: compact single-page windows for links other apps open and for page popups. They
//! have no tab strip, address bar or saved session, and close with their last page.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use elaris_ui::Tx;

use super::AppState;
use crate::engine::{Command, Engine, ViewCommand};
use crate::tab::TabId;
use crate::ui::viewport::focus_key;

/// What a window opens once it exists.
pub(super) enum WindowStart {
    /// A web address another app asked to open.
    Url(String),
    #[cfg(target_os = "linux")]
    Routed {
        url: String,
        space: Box<elaris_session::spaces::Space>,
    },
    Link {
        site: crate::tab::Site,
        url: String,
        pending: PendingLink,
    },
    /// A popup a page opened. It waits for the engine, then takes over the pending view.
    Popup {
        source: TabId,
        request: u64,
        site: crate::tab::Site,
    },
}

/// The source view owns the request until the destination connects. If the window never
/// starts, release it there. A restarted engine may have reused the request number.
pub(super) struct PendingLink {
    source: TabId,
    request: u64,
    owner: Option<Engine>,
    generation: u64,
}

impl Drop for PendingLink {
    fn drop(&mut self) {
        if let Some(owner) = &self.owner
            && self.source.is_live()
            && owner.generation() == self.generation
        {
            owner.send(Command::View(
                self.source,
                ViewCommand::DiscardPrepared(self.request),
            ));
        }
    }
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
    /// Fall back to a tab in the source session when no matching window can open.
    pub(crate) fn open_prepared_link(
        &mut self,
        source: TabId,
        url: String,
        request: u64,
        mini: bool,
    ) {
        // A later update in this poll can hide or replace the source sidebar.
        if !self.browser.can_open_link_tab(source, &url) {
            self.browser.discard_prepared(source, request);
            return;
        }
        if !elaris_ui::is_headless()
            && let Some(window) = self.prepared_window(source, &url, request, mini)
        {
            crate::queue_browser_window(window, None);
        } else {
            self.browser.insert_prepared(source, url, request, true);
        }
    }

    /// The prepared link loads only in the session of the page it came from.
    fn prepared_window(&self, source: TabId, url: &str, request: u64, mini: bool) -> Option<Self> {
        let site = self.browser.page(source)?.site();
        let owner = self.browser.tab_engine(source)?;
        let mut window = self.empty_window_in(site.profile)?;
        if mini {
            window.make_mini();
        } else {
            window.adopt_closed_pins();
        }
        window.window_start = Some(WindowStart::Link {
            site,
            url: url.to_owned(),
            pending: PendingLink {
                source,
                request,
                generation: owner.generation(),
                owner: Some(owner),
            },
        });
        Some(window)
    }

    #[cfg(test)]
    fn external_window(url: String) -> Self {
        Self::build(None, false).into_mini(WindowStart::Url(url))
    }

    fn unmatched_link_window(&self, url: String) -> Option<Self> {
        // Linux may deliver a link from another app to the last private window.
        let window = if cfg!(target_os = "linux") {
            self.empty_regular_window()?
        } else {
            self.empty_related_window()?
        };
        Some(window.into_mini(WindowStart::Url(url)))
    }

    #[cfg(target_os = "linux")]
    fn routed_window(url: String, space: elaris_session::spaces::Space) -> Self {
        let mut window = Self::build(None, false);
        window.adopt_closed_pins();
        window.open_start_page(None, None);
        if window.address_error.is_none() {
            window.window_start = Some(WindowStart::Routed {
                url,
                space: Box::new(space),
            });
        }
        window
    }

    /// Ladybird adopts the view in the opener's session. Its UI must use the same profile.
    pub(super) fn popup_window(&self, source: TabId, request: u64) -> Option<Self> {
        let profile = self.browser.page(source)?.profile();
        Some(
            self.empty_window_in(profile)?
                .into_mini(WindowStart::Popup {
                    source,
                    request,
                    site: self.browser.page(source)?.site(),
                }),
        )
    }

    fn into_mini(mut self, start: WindowStart) -> Self {
        self.make_mini();
        self.window_start = Some(start);
        self
    }

    pub(super) fn make_mini(&mut self) {
        self.omnibox.close();
        self.mini = true;
        self.sidebar.collapsed = true;
        registry().insert(self.window_id);
    }

    pub(crate) fn is_mini(&self) -> bool {
        self.mini
    }
}

/// Whether the window has lost its last page for good. One moving out can still come back.
pub(super) fn out_of_pages(state: &AppState) -> bool {
    state.browser.tabs().is_empty() && !super::transfer::involves(state.window_id)
}

/// Opens the pending page once possible. Mini windows close when their last page goes.
pub(super) fn poll(state: &mut AppState, tx: &mut Tx) -> bool {
    if let Some(url) = state.launch_link.take() {
        open_external_url(state, &url, tx);
        return true;
    }
    if state.pending_detach || (!state.mini && state.window_start.is_none()) {
        return false;
    }
    match state.window_start.take() {
        #[cfg(target_os = "linux")]
        Some(WindowStart::Routed { url, space }) => {
            state.route_link(&url, Some(&space), tx);
            true
        }
        Some(WindowStart::Url(url)) => {
            if state.browser.open_tab(&url).is_ok() {
                tx.focus(focus_key(&state.browser), false);
            } else {
                tx.close_window();
            }
            true
        }
        Some(WindowStart::Link { site, pending, .. })
            if !pending.source.is_live()
                || state.browser.engine_error().is_some()
                || (state.browser.engine_ready()
                    && state
                        .browser
                        .profile_engine(site.profile)
                        .is_none_or(|engine| engine.generation() != pending.generation)) =>
        {
            if out_of_pages(state) {
                tx.close_window();
            }
            true
        }
        Some(WindowStart::Link {
            site,
            url,
            mut pending,
        }) if state.browser.can_open_views(site.profile) => {
            state
                .browser
                .adopt_prepared(pending.source, url, pending.request, true, site);
            pending.owner = None;
            tx.focus(focus_key(&state.browser), false);
            true
        }
        Some(WindowStart::Popup {
            source,
            request,
            site,
        }) if state.browser.can_open_views(site.profile) => {
            state.browser.adopt_popup(source, request, true, site);
            tx.focus(focus_key(&state.browser), false);
            true
        }
        pending @ Some(_) => {
            state.window_start = pending;
            false
        }
        None => {
            if out_of_pages(state) {
                tx.close_window();
            }
            false
        }
    }
}

/// Rune's hook for a link another app opened with Elaris.
pub(crate) fn open_external_url(state: &mut AppState, url: &str, tx: &mut Tx) {
    let Some(url) = web_address(url) else {
        return;
    };
    #[cfg(target_os = "linux")]
    if !state.has_spaces() {
        if let Some(handle) = super::registry::ordinary_handle() {
            handle.update(move |state, tx| open_external_url(state, &url, tx));
            return;
        }
        if let Some(space) = state.link_space(&url) {
            crate::queue_browser_window(AppState::routed_window(url, space), None);
            return;
        }
    }
    if state.route_external(&url, tx) {
        if let Some(window) = super::native_window(state.window_id) {
            window.open();
        }
    } else if let Some(window) = state.unmatched_link_window(url) {
        crate::queue_browser_window(window, None);
    } else {
        state
            .toasts
            .show(tx, "Could not open the link with this container");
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
    // Check first: a window that cannot open must not take the closed window's pins with it.
    elaris_core::address::url_for_address(url).ok()?;
    if let Some(page) = state.browser.active_tab() {
        return state.link_window(page.id(), url, false);
    }
    state.related_window(Some(url), false)
}

pub(super) fn web_authority(link: &str) -> Option<&str> {
    let (scheme, rest) = link.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    rest.split(['/', '?', '#']).next()
}

/// The link as an http or https address, or None for anything else. It comes from outside the
/// app, so nothing but a plain web address gets through.
pub(super) fn web_address(link: &str) -> Option<String> {
    let link = link.trim();
    let authority = web_authority(link)?;
    (!authority.is_empty() && !link.chars().any(|c| c.is_control() || c.is_whitespace()))
        .then(|| link.to_owned())
}

#[cfg(test)]
mod tests {
    use super::web_address;
    use crate::app::{AppState, is_mini_window};
    use crate::omnibox::Mode;
    use crate::tab::TabSection;
    use elaris_session::Session;
    use elaris_session::internal::InternalPage;

    #[cfg(target_os = "linux")]
    #[test]
    fn forwarded_links_from_private_listeners_open_in_regular_mini_windows() {
        use crate::engine::{Command, Engine};
        use elaris_core::context::ContextKey;

        let url = "https://external.example/";
        for mini in [false, true] {
            let mut listener = AppState::new_private_window_with_url("https://private.example/");
            if mini {
                listener.make_mini();
            }
            let mut window = listener.unmatched_link_window(url.into()).unwrap();
            assert!(window.is_mini());
            let (engine, fake) = Engine::fake();
            window.browser.connect(engine);
            assert!(super::poll(&mut window, &mut elaris_ui::Tx::default()));
            let page = window.browser.active_tab().unwrap();
            assert_eq!(page.url, url);
            let context = fake.commands.try_iter().find_map(|command| match command {
                Command::Open(id, _, context, ..) if id == page.id() => Some(context.key),
                _ => None,
            });
            assert_eq!(context, Some(ContextKey::DEFAULT));
            assert!(listener.browser.private);
            crate::app::unregister_window(window.window_id);
            crate::app::unregister_window(listener.window_id);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_forwarded_link_keeps_the_mini_windows_space_across_profiles() {
        use elaris_core::context::ProfileId;
        let root = tempfile::tempdir().unwrap();
        let host =
            crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
        let work = host.create("Work").unwrap();
        let mut regular = AppState::new(None);
        regular.represent_profile(work.raw()).unwrap();
        regular
            .browser
            .create_space("Office", None, None, work)
            .unwrap();
        regular.set_start_space(Some(regular.browser.active_space()));
        let mut mini = regular.empty_window_in(work).unwrap();
        mini.make_mini();
        mini.settings.link_routes = vec![("route.example".into(), "Office".into())];
        crate::app::unregister_window(regular.window_id);

        let url = "https://route.example/";
        let mut window = AppState::routed_window(url.into(), mini.link_space(url).unwrap());
        assert_eq!(window.window_profile(), ProfileId::DEFAULT);
        assert_eq!(window.link_destination(url), None);
        assert!(super::poll(&mut window, &mut elaris_ui::Tx::default()));
        let page = window.browser.active_tab().unwrap();
        assert_eq!(page.url, url);
        assert_eq!(page.profile(), work);
        assert_eq!(
            window.browser.spaces().get(page.space()).unwrap().name,
            "Office"
        );
        crate::app::unregister_window(window.window_id);
        crate::app::unregister_window(mini.window_id);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_forwarded_link_cannot_open_in_a_replacement_space_with_the_same_name() {
        use elaris_core::context::ProfileId;
        let mut regular = AppState::new(None);
        let office = regular
            .browser
            .create_space("Office", None, None, ProfileId::DEFAULT)
            .unwrap();
        regular.publish_spaces();
        let mut mini = regular.empty_related_window().unwrap();
        mini.make_mini();
        mini.settings.link_routes = vec![("route.example".into(), "Office".into())];
        let url = "https://route.example/";
        let mut window = AppState::routed_window(url.into(), mini.link_space(url).unwrap());
        regular.browser.delete_space(office).unwrap();
        regular
            .browser
            .create_space("Office", None, None, ProfileId::DEFAULT)
            .unwrap();
        regular.publish_spaces();
        assert!(super::poll(&mut window, &mut elaris_ui::Tx::default()));
        assert!(window.browser.tabs().is_empty());
        assert!(!window.toasts.shown.is_empty());
        for state in [&window, &mini, &regular] {
            crate::app::unregister_window(state.window_id);
        }
    }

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
    fn mini_promotion_preserves_a_page_from_a_separate_space() {
        let root = tempfile::tempdir().unwrap();
        let host =
            crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
        let work = host.create("Work").unwrap();
        let mut mini = AppState::new(None);
        mini.represent_profile(work.raw()).unwrap();
        let url = "https://work.example/";
        mini.browser.open_tab_as(url, work).unwrap();
        mini.make_mini();
        let full = super::destination(&mini, url).unwrap();
        assert_eq!(full.browser.active_tab().unwrap().profile(), work);
        crate::app::unregister_window(full.window_id);
        crate::app::unregister_window(mini.window_id);
    }

    #[test]
    fn mini_promotion_preserves_privacy_before_navigation() {
        for private in [false, true] {
            let mut opener = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
            if private {
                opener.make_private();
            }
            let source = opener.browser.open_tab("https://example.com/").unwrap();
            let popup = opener.popup_window(source, 1).unwrap();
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
    fn a_popup_from_a_foreign_preview_opens_in_that_profiles_window() {
        use crate::engine::{Engine, Update};
        let root = tempfile::tempdir().unwrap();
        let host =
            crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
        let work = host.create("Work").unwrap();
        let container = host
            .services(work)
            .unwrap()
            .lease()
            .create_container("Mail", "blue")
            .unwrap();
        let mut opener = AppState::new(None);
        opener.represent_profile(work.raw()).unwrap();
        let (engine, fake) = Engine::fake();
        opener.browser.connect(engine.clone());
        let space = opener.browser.active_space();
        let site = opener.browser.site(work, container).unwrap();
        let source = opener
            .browser
            .restore_tab_into(
                "https://work.example/",
                "",
                false,
                TabSection::Regular,
                space,
                site,
            )
            .unwrap();
        opener.browser.activate_tab(source);
        opener.browser.poll();
        fake.updates
            .send(Update::Peek(source, "https://preview.example/".into(), 1))
            .unwrap();
        opener.browser.poll();
        let preview = opener.browser.peek.as_ref().unwrap().page.id();
        let mut popup = opener.popup_window(preview, 2).unwrap();
        assert!(popup.is_mini());
        assert_eq!(popup.window_profile(), work);
        popup.browser.connect_with_pending_profiles(engine, &[work]);
        assert!(!super::poll(&mut popup, &mut elaris_ui::Tx::default()));
        assert!(popup.browser.tabs().is_empty());
        popup.browser.defer_profile_views(work, false);
        super::poll(&mut popup, &mut elaris_ui::Tx::default());
        let page = popup.browser.active_tab().unwrap();
        assert_eq!(page.container_id(), container);
        assert!(fake.commands.try_iter().any(|cmd| matches!(
            cmd, crate::engine::Command::AdoptPopup { source, tab, .. }
                if source == preview && tab == page.id()
        )));
        crate::app::unregister_window(popup.window_id);
        crate::app::unregister_window(opener.window_id);
    }

    #[test]
    fn prepared_windows_wait_for_the_engine_and_keep_the_opener_site() {
        use crate::engine::{Command, Engine, ViewCommand};
        const LINK: &str = "https://link.example/";
        let root = tempfile::tempdir().unwrap();
        let host =
            crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
        let work = host.create("Work").unwrap();
        let container = host
            .services(work)
            .unwrap()
            .lease()
            .create_container("Mail", "blue")
            .unwrap();
        let mut opener = AppState::new(Some("https://front.example/"));
        opener.represent_profile(work.raw()).unwrap();
        let (engine, fake) = Engine::fake();
        opener.browser.connect(engine.clone());
        let site = opener.browser.site(work, container).unwrap();
        let space = opener.browser.active_space();
        let source = opener
            .browser
            .restore_tab_into(
                "https://work.example/",
                "",
                false,
                TabSection::Regular,
                space,
                site,
            )
            .unwrap();
        assert_ne!(opener.browser.active_tab().unwrap().id(), source);

        for (request, mini) in [(2, true), (3, false)] {
            let mut window = opener.prepared_window(source, LINK, request, mini).unwrap();
            assert_eq!(window.is_mini(), mini);
            assert!(!window.browser.private);
            assert_eq!(window.window_profile(), work);
            super::poll(&mut window, &mut elaris_ui::Tx::default());
            assert!(window.browser.tabs().is_empty(), "it waits for the engine");
            window
                .browser
                .connect_with_pending_profiles(engine.clone(), &[work]);
            assert!(!super::poll(&mut window, &mut elaris_ui::Tx::default()));
            assert!(window.browser.tabs().is_empty());
            window.browser.defer_profile_views(work, false);
            super::poll(&mut window, &mut elaris_ui::Tx::default());
            window.browser.poll();
            let page = window.browser.active_tab().unwrap();
            assert_eq!(
                (page.url.as_str(), page.profile(), page.container_id()),
                (LINK, work, container)
            );
            let commands: Vec<_> = fake.commands.try_iter().collect();
            assert!(commands.contains(&Command::View(
                page.id(),
                ViewCommand::LoadPrepared { source, request }
            )));
            assert!(!commands.contains(&Command::View(
                source,
                ViewCommand::DiscardPrepared(request)
            )));
            assert!(!commands.iter().any(
                |cmd| matches!(cmd, Command::View(id, ViewCommand::Load(_)) if *id == page.id())
            ));
            crate::app::unregister_window(window.window_id);
        }
        crate::app::unregister_window(opener.window_id);
    }

    #[test]
    fn prepared_windows_keep_private_links_private_and_release_abandoned_requests() {
        use crate::engine::{Command, Engine, ViewCommand};
        let mut opener = AppState::new_private_window_with_url("https://source.example/");
        let source = opener.browser.active_tab().unwrap().id();
        let (engine, fake) = Engine::fake();
        opener.browser.connect(engine.clone());
        for (request, mini) in [(1, true), (2, false)] {
            let mut window = opener
                .prepared_window(source, "https://link.example/", request, mini)
                .unwrap();
            assert!(window.browser.private);
            assert!(std::sync::Arc::ptr_eq(&opener.shared, &window.shared));
            window.browser.connect(engine.clone());
            super::poll(&mut window, &mut elaris_ui::Tx::default());
            let target = window.browser.active_tab().unwrap().id();
            assert!(
                fake.commands.try_iter().any(|cmd| cmd
                    == Command::View(target, ViewCommand::LoadPrepared { source, request }))
            );
            crate::app::unregister_window(window.window_id);
        }
        let mut failed = opener
            .prepared_window(source, "https://link.example/", 3, false)
            .unwrap();
        failed.browser.fail("connection failed".into());
        super::poll(&mut failed, &mut elaris_ui::Tx::default());
        assert!(failed.window_start.is_none());
        assert!(
            fake.commands
                .try_iter()
                .any(|cmd| cmd == Command::View(source, ViewCommand::DiscardPrepared(3)))
        );
        crate::app::unregister_window(failed.window_id);
        crate::app::unregister_window(opener.window_id);
    }

    #[test]
    fn a_full_window_from_a_mini_window_brings_back_the_closed_windows_pins() {
        type Open = fn(&AppState) -> Option<AppState>;
        const PAGE: &str = "https://example.com/";
        let pins = |state: &AppState| {
            let tabs = state.browser.section_tabs(TabSection::Pinned);
            tabs.map(|tab| tab.url.clone()).collect::<Vec<_>>()
        };
        let ways: [(Open, &str); 3] = [
            (|mini| super::destination(mini, PAGE), PAGE),
            (|mini| mini.related_window(Some(PAGE), false), PAGE),
            (
                |mini| mini.related_window(None, false),
                InternalPage::NewTab.address(),
            ),
        ];
        for (open, page) in ways {
            let shared = crate::profiles::ProfileShared::detached();
            let mut last = AppState::new_in(&shared, Some("https://pin.example/"));
            let pin = last.browser.active_tab().unwrap().id();
            last.browser
                .move_tab_to(pin, TabSection::Pinned, 0)
                .unwrap();
            let mini = last.popup_window(pin, 1).unwrap();
            shared
                .sessions()
                .store(last.window_id, last.session_snapshot());
            shared.sessions().close_final(last.window_id);

            // Neither of these can keep the pins, so they wait for a window that does.
            assert!(super::destination(&mini, "blob:https://example.com/1").is_none());
            let private = mini.related_window(None, true).unwrap();
            assert!(pins(&private).is_empty());

            let full = open(&mini).unwrap();
            assert_eq!(pins(&full), ["https://pin.example/"]);
            assert_eq!(full.browser.active_tab().unwrap().url, page);
            let later = open(&mini).unwrap();
            assert!(pins(&later).is_empty(), "only one window takes them");
            // They stay saved even if another window saves before the one that took them.
            shared
                .sessions()
                .store(later.window_id, later.session_snapshot());
            assert!(shared.sessions().snapshot().iter().any(Session::has_pins));
            for window in [last, mini, private, full, later] {
                crate::app::unregister_window(window.window_id);
            }
        }
    }

    /// The pins that come back bring the closed window's spaces, whose profile may be another.
    #[test]
    fn adopted_pins_set_the_space_for_a_blank_tab_but_do_not_change_a_promoted_page() {
        use elaris_core::context::{ContainerId, ProfileId};
        const PAGE: &str = "https://work.example/";
        type Open = fn(&AppState) -> Option<AppState>;
        let ways: [(Open, &str); 2] = [
            (|mini| super::destination(mini, PAGE), PAGE),
            (
                |mini| mini.related_window(None, false),
                InternalPage::NewTab.address(),
            ),
        ];
        for named in [false, true] {
            for (open, page) in ways {
                let root = tempfile::tempdir().unwrap();
                let paths = crate::storage::Paths::for_profile_root(root.path());
                let host = crate::profiles::host(paths).unwrap();
                let work = host.create("Work").unwrap();
                let container = if named {
                    let services = host.services(work).unwrap();
                    services.lease().create_container("Mail", "blue").unwrap()
                } else {
                    ContainerId::DEFAULT
                };
                let mut last = AppState::new(Some("https://pin.example/"));
                let pin = last.browser.active_tab().unwrap().id();
                last.browser
                    .move_tab_to(pin, TabSection::Pinned, 0)
                    .unwrap();
                let opener = AppState::build_inner(None, false, work);
                let mut mini = opener.empty_related_window().unwrap();
                let space = mini.browser.active_space();
                let site = mini.browser.site(work, container).unwrap();
                mini.browser
                    .restore_tab_into(PAGE, "", false, TabSection::Regular, space, site)
                    .unwrap();
                let shared = last.session_shared();
                shared
                    .sessions()
                    .store(last.window_id, last.session_snapshot());
                shared.sessions().close_final(last.window_id);

                let mut full = open(&mini).unwrap();
                let check = |full: &AppState| {
                    let pins = full.browser.section_tabs(TabSection::Pinned);
                    let pins: Vec<_> = pins.map(|tab| (tab.url.as_str(), tab.profile())).collect();
                    assert_eq!(pins, [("https://pin.example/", ProfileId::DEFAULT)]);
                    let tab = full.browser.active_tab().unwrap();
                    let expected = if page == PAGE {
                        (work, container)
                    } else {
                        (ProfileId::DEFAULT, ContainerId::DEFAULT)
                    };
                    assert_eq!(tab.url, page);
                    assert_eq!((tab.profile(), tab.container_id()), expected);
                };
                check(&full);
                full.follow_space_profile();
                full.persist_session_if_changed();
                check(&full);
                for window in [last, opener, mini, full] {
                    crate::app::unregister_window(window.window_id);
                }
            }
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
    fn mini_header_shows_only_the_address_and_reload() {
        let mut state = AppState::external_window("https://example.com/".into());
        super::poll(&mut state, &mut elaris_ui::Tx::default());
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            crate::ui::theme::MINI_WINDOW_MIN_SIZE,
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        let elements = runtime.elements();
        let shown = |key: &str| elements.iter().any(|e| e.key.as_deref() == Some(key));
        assert!(shown("mini-site") && shown("reload"));
        for key in ["back", "forward", "mini-open-in-elaris", "private-window"] {
            assert!(!shown(key), "{key}");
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
