// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::Tx;

use super::new_tab;
use crate::browser::Browser;
use crate::omnibox::{self, Action, Completion, Navigation, Scope, Suggestion};
use crate::storage::Storage;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::viewport::focus_key;
use elaris_core::address::{self, Destination, SearchEngine, SearchEngineRef};
use elaris_core::context::ProfileId;
use elaris_core::permissions::PermissionStore;
use elaris_core::settings::{NewTabPosition, Settings};
use elaris_session::internal::InternalRoute;
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

#[cfg(test)]
mod search_tests;

/// How many matching history entries the omnibox reads from a search.
const HISTORY_SEARCH_LIMIT: usize = 100;

/// Everything the omnibox suggestions were computed from. Building it is cheap: mostly
/// revision counters and booleans, with only the query, the inline completion, the search
/// engine label and the copied link as small strings. The cache in [`AppState::suggestions`]
/// compares these, so a frame that changed none of them reuses its result.
#[derive(PartialEq, Eq)]
pub(crate) struct SuggestionCacheKey {
    query: String,
    scope: Scope,
    completion: Option<Completion>,
    history_revision: u64,
    bookmarks_revision: u64,
    tabs_revision: u64,
    /// Whose history, bookmarks, tabs and engines these are.
    profile: ProfileId,
    sidebar_collapsed: bool,
    horizontal: bool,
    search_engine: String,
    copied_link: Option<String>,
}

impl SuggestionCacheKey {
    fn of(state: &super::AppState) -> Self {
        let mut key = Self {
            query: state.omnibox.query().to_owned(),
            horizontal: state.horizontal_tabs(),
            scope: state.omnibox.scope,
            completion: None,
            history_revision: 0,
            bookmarks_revision: 0,
            tabs_revision: 0,
            profile: state.omnibox_profile(),
            sidebar_collapsed: false,
            search_engine: String::new(),
            copied_link: None,
        };
        if matches!(key.scope, Scope::All | Scope::Engine) {
            key.search_engine = state.omnibox_engine_name();
        }
        if key.scope == Scope::All {
            key.completion = state.omnibox.site().cloned();
            key.sidebar_collapsed = state.sidebar.collapsed;
            key.copied_link = state.copied_link().map(str::to_owned);
        }
        if key.scope.searches_sites() {
            key.history_revision = state
                .omnibox_storage()
                .map_or(0, |storage| storage.history().search_revision());
            key.bookmarks_revision = state
                .bookmarks_of(key.profile)
                .map_or(0, |list| list.revision());
            key.tabs_revision = state.browser.tabs_revision();
        }
        key
    }
}

impl super::AppState {
    /// The profile the omnibox searches and opens pages with: that of the tab it navigates, or
    /// the space's when it opens a new one.
    pub(super) fn omnibox_profile(&self) -> ProfileId {
        self.browser
            .active_tab()
            .filter(|tab| {
                !self.browser.private
                    && (self.omnibox.mode != omnibox::Mode::New
                        || tab.internal.as_ref().is_some_and(InternalRoute::is_new_tab))
            })
            .map_or_else(|| self.browser.active_profile(), Tab::profile)
    }

    /// The storage whose history the omnibox reads. None in a private window, and when its
    /// profile is not open here.
    fn omnibox_storage(&self) -> Option<&Arc<Storage>> {
        if self.browser.private {
            return None;
        }
        self.history_storage(self.omnibox_profile())
    }

    /// The open tabs the omnibox may suggest or switch to: those of its own profile, so one
    /// profile's pages never surface in another, without favourites no space can show.
    fn profile_tabs(&self) -> Vec<&crate::tab::Tab> {
        let profile = self.omnibox_profile();
        self.browser
            .tabs()
            .iter()
            .filter(|tab| tab.profile() == profile && self.browser.home_space(tab).is_some())
            .collect()
    }

    /// The provider a plain search in `profile` uses, with the settings it is one of: the one the
    /// space on screen chose, or else the browser's. A space whose provider was removed since
    /// follows the browser's too, and its choice is only for pages of its own profile.
    pub(super) fn plain_search(&self, profile: ProfileId) -> (Cow<'_, Settings>, SearchEngine) {
        let chosen = self
            .browser
            .spaces()
            .get(self.browser.active_space())
            .filter(|_| profile == self.browser.active_profile())
            .and_then(|space| space.search_engine.as_deref());
        let settings = match chosen {
            Some(_) => self.space_search_settings(profile),
            None => self.settings_of(profile),
        };
        let engine = chosen
            .and_then(|key| SearchEngine::from_config_key(key, &settings.custom_search_engines))
            .unwrap_or(settings.search_engine);
        (settings, engine)
    }

    /// The name of the provider [`Self::search_from_page`] uses for the page in `source`.
    pub(crate) fn page_search_label(&self, source: TabId) -> String {
        let (settings, engine) = self.plain_search(self.page_profile(source));
        settings.search_engine_label(engine).to_owned()
    }

    /// Searches for text selected on the page in `source`, with its profile's provider, in a new
    /// tab of that profile.
    pub(crate) fn search_from_page(
        &mut self,
        source: TabId,
        query: &str,
    ) -> Result<TabId, crate::browser::Error> {
        let site = self
            .browser
            .page(source)
            .ok_or(crate::browser::Error::NoSuchTab(source))?
            .site();
        let profile = site.profile;
        let (settings, engine) = self.plain_search(profile);
        let url = settings.search_url_with(engine, query);
        if site.container.is_some() {
            let tab = self.browser.restore_tab_into(
                &url,
                "",
                false,
                TabSection::Regular,
                self.browser.active_space(),
                site,
            )?;
            return self.bring_to_front(tab, true);
        }
        self.open_tab_in_front_as(&url, profile)
    }

    /// The profile the page in `source` browses with, or the space's once it has closed.
    fn page_profile(&self, source: TabId) -> ProfileId {
        self.browser
            .page(source)
            .map_or_else(|| self.browser.active_profile(), Tab::profile)
    }

    /// The engine the omnibox searches with, and the settings it is one of: the one whose keyword
    /// was typed, or else the default. `None` when the typed one has been removed since.
    fn omnibox_engine(&self) -> Option<(Cow<'_, Settings>, SearchEngine)> {
        let profile = self.omnibox_profile();
        let Some(typed) = self.omnibox.engine() else {
            return Some(self.plain_search(profile));
        };
        let settings = self.settings_of(profile);
        let engine = typed.resolve(&settings.custom_search_engines)?;
        Some((settings, engine))
    }

    /// The name of the engine the omnibox searches with, or the typed keyword once it is removed.
    pub(crate) fn omnibox_engine_name(&self) -> String {
        match self.omnibox_engine() {
            Some((settings, engine)) => settings.search_engine_label(engine).to_owned(),
            None => self.omnibox.keyword().to_owned(),
        }
    }

    /// Searches `scope` for what is typed, showing its results from the first.
    pub(crate) fn set_omnibox_scope(&mut self, scope: Scope, tx: &mut Tx) {
        self.omnibox.set_scope(scope);
        self.request_history_search();
        tx.scroll_to_instant(crate::ui::OMNIBOX_RESULTS, 0.0, 0.0);
        if self.inline_omnibox() || self.omnibox_list_shrinks() {
            tx.animated();
        } else {
            tx.instant();
        }
    }

    /// Goes back to searching everything.
    pub(crate) fn leave_omnibox_scope(&mut self, tx: &mut Tx) {
        self.set_omnibox_scope(Scope::All, tx);
    }

    /// Loads what the omnibox holds in the active tab.
    pub(crate) fn submit_omnibox(&mut self) {
        let address = self.omnibox.input.text.clone();
        let result = match omnibox::destination_for_input(&address) {
            Ok(Destination::Url(url)) => self.navigate_destination(&url, None),
            Ok(Destination::Search(query)) => {
                let (settings, engine) = self.plain_search(self.omnibox_profile());
                let url = settings.search_url_with(engine, &query);
                self.navigate_destination(&url, Some(&query))
            }
            Err(error) => Err(crate::browser::Error::Address(error)),
        };
        self.address_error = result.err().map(|error| error.to_string());
    }

    pub(crate) fn open_omnibox(&mut self, mode: omnibox::Mode) {
        // A mini window has no address bar to type into.
        if self.mini {
            return;
        }
        self.dismiss_find();
        self.dismiss_context_menu();
        self.dismiss_page_menu();
        self.downloads_open = false;
        self.shortcut_cheatsheet_open = false;
        self.omnibox.mode = mode;
        self.omnibox.owner = self.omnibox_profile();
        let use_active_url = mode == omnibox::Mode::Current;
        let query = if use_active_url {
            self.browser
                .active_tab()
                .and_then(Tab::display_address)
                .map(|url| omnibox::editing_address(url).into_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.omnibox
            .open(&query, use_active_url && !query.is_empty());
        self.omnibox_history_revision = self.omnibox_revision();
        self.request_history_search();
        self.address_error = None;
    }

    /// Keeps the omnibox with the tab it belongs to. Leaving a tab, the omnibox is remembered on
    /// it; arriving at one, the omnibox shows if that tab had it (every New Tab does) and hides
    /// otherwise. Runs each frame and on the paths that open a tab, so the omnibox is there in the
    /// same frame the tab is.
    pub(crate) fn sync_omnibox_tab(&mut self) {
        self.remember_omnibox_on_tab();
        let active = self.browser.active_tab();
        let id = active.map(Tab::id);
        if self.omnibox_tab != id {
            self.omnibox_tab = id;
            match active {
                Some(tab) if tab.omnibox_open => self.open_omnibox(omnibox::Mode::New),
                Some(_) => self.omnibox.close(),
                // With no tab left the omnibox stays, as the way to open one.
                None => {}
            }
        }
        // Refresh history only after the departing tab's query is closed or replaced.
        self.sync_omnibox_owner();
    }

    /// Drops what the omnibox worked out for another profile once it belongs to a new one: its
    /// completion, its selection and a search engine that profile may not have.
    fn sync_omnibox_owner(&mut self) {
        let owner = self.omnibox_profile();
        if std::mem::replace(&mut self.omnibox.owner, owner) == owner || !self.omnibox.open {
            return;
        }
        let scope = match self.omnibox.scope {
            Scope::Engine => Scope::All,
            scope => scope,
        };
        self.omnibox.set_scope(scope);
        self.request_history_search();
    }

    fn remember_omnibox_on_tab(&mut self) {
        let open = self.omnibox.open;
        if let Some(tab) = self.omnibox_tab.and_then(|id| self.browser.tab_mut(id)) {
            tab.omnibox_open = open && tab.display_address().is_none();
        }
    }

    /// Opens the omnibox searching only bookmarks, to open one in the active tab.
    pub(crate) fn open_bookmark_search(&mut self) {
        self.open_omnibox(omnibox::Mode::Current);
        if self.omnibox.open {
            self.omnibox.set_scope(omnibox::Scope::Bookmarks);
        }
    }

    /// Completes what was just typed to a site, when the edit allows it (`omnibox::State::note_edit`).
    pub(crate) fn omnibox_edited(&mut self) {
        // Typing `>` first, as in an editor's palette, turns the omnibox into the palette.
        if self.omnibox.scope == Scope::All && self.omnibox.input.text == ">" {
            self.omnibox.set_scope(Scope::Commands);
            self.omnibox.input.replace_text(String::new());
            self.omnibox.note_edit();
            return;
        }
        // A search engine's keyword and a space search that engine.
        if let Some((split, engine)) = self.omnibox.keyword_split().and_then(|split| {
            let settings = self.settings_of(self.omnibox_profile());
            let engine = settings.engine_for_keyword(&self.omnibox.input.text[..split.0])?;
            let engine = SearchEngineRef::new(engine, &settings.custom_search_engines);
            Some((split, engine))
        }) {
            self.omnibox.enter_engine(split, engine);
            return;
        }
        if self.omnibox.note_edit() {
            self.complete_omnibox();
        }
    }

    fn omnibox_revision(&self) -> Option<(ProfileId, (u64, u64))> {
        self.omnibox_storage()
            .map(|storage| (self.omnibox.owner, storage.history().omnibox_revision()))
    }

    pub(super) fn poll_omnibox_history(&mut self) -> bool {
        if !self.omnibox.open
            || !self.omnibox.scope.searches_sites()
            || self.omnibox.query().trim().is_empty()
        {
            return false;
        }
        let revision = self.omnibox_revision();
        if self.omnibox_history_revision == revision {
            return false;
        }
        let previous = std::mem::replace(&mut self.omnibox_history_revision, revision);
        if let (Some((owner, (_, before))), Some((profile, (_, after)))) = (previous, revision)
            && owner == profile
            && before != after
        {
            self.omnibox.set_scope(self.omnibox.scope);
            self.omnibox.input.clear_history();
            self.request_history_search();
        }
        if self.omnibox.completion_pending() {
            self.complete_omnibox();
        }
        true
    }

    /// Completes from history already in memory, the most visited sites with the search for what
    /// was typed (or while that runs, an earlier search it extends), with bookmarks and open tabs.
    fn complete_omnibox(&mut self) {
        let typed = self.omnibox.query();
        if !omnibox::completes(typed) {
            return;
        }
        let tabs = self.profile_tabs();
        let (completion, pending) = match self.omnibox_storage() {
            Some(storage) => {
                let history = storage.history();
                let pending = !history.has_search(typed);
                let searched = history.search(typed, HISTORY_SEARCH_LIMIT);
                let frequent = history.frequent(HISTORY_SEARCH_LIMIT);
                let completion = omnibox::site_completion(
                    typed,
                    &tabs,
                    &self.bookmark_hints(),
                    searched.iter().chain(&frequent),
                );
                (completion, pending)
            }
            None => (
                omnibox::site_completion(typed, &tabs, &self.bookmark_hints(), []),
                false,
            ),
        };
        self.omnibox.complete(completion, pending);
    }

    /// Measure the previous scope and rows before `suggestions` refreshes the cache.
    pub(super) fn omnibox_list_shrinks(&self) -> bool {
        let shown = self
            .suggestion_cache
            .borrow()
            .as_ref()
            .map(|(key, rows)| (key.scope, rows.len()));
        let next = self.omnibox_panel_height(self.omnibox.scope, self.suggestions().len());
        shown.is_some_and(|(scope, count)| next < self.omnibox_panel_height(scope, count))
    }

    /// The suggestions for what the omnibox holds, computed once per change and reused across
    /// the frames in between. The view calls this on every frame while the omnibox is open, so
    /// the computation must not run then: the cache key captures every input the result reads.
    pub(crate) fn suggestions(&self) -> Rc<[Suggestion]> {
        let key = SuggestionCacheKey::of(self);
        if let Some((cached, suggestions)) = self.suggestion_cache.borrow().as_ref()
            && *cached == key
        {
            return suggestions.clone();
        }
        let mut suggestions = self.compute_suggestions(&key);
        if key.horizontal {
            suggestions.retain(|entry| !matches!(entry.action, Action::ToggleSidebar));
        }
        let suggestions: Rc<[Suggestion]> = suggestions.into();
        *self.suggestion_cache.borrow_mut() = Some((key, suggestions.clone()));
        suggestions
    }

    /// Computes the suggestions from the cache key's inputs, reading nothing else.
    fn compute_suggestions(&self, key: &SuggestionCacheKey) -> Vec<Suggestion> {
        let query = key.query.trim();
        if key.scope == Scope::Commands {
            return omnibox::command_suggestions(query);
        }
        if key.scope == Scope::Engine {
            return omnibox::engine_suggestions(query, &key.search_engine);
        }
        let history = self.omnibox_storage().map_or_else(Vec::new, |storage| {
            let history = storage.history();
            if query.is_empty() {
                Vec::new()
            } else {
                history.search(query, HISTORY_SEARCH_LIMIT)
            }
        });
        let bookmarks = self.bookmark_hints();
        let tabs = self.profile_tabs();
        if key.scope == Scope::Bookmarks {
            return omnibox::bookmark_suggestions(query, &tabs, &bookmarks, &history);
        }
        let mut suggestions = omnibox::suggestions(
            query,
            &tabs,
            &bookmarks,
            &history,
            key.completion.as_ref(),
            key.sidebar_collapsed,
            &key.search_engine,
        );
        if let Some(url) = &key.copied_link {
            omnibox::add_copied_link(&mut suggestions, url);
        }
        suggestions
    }

    /// Whether the omnibox may look at the clipboard. A private window never does.
    fn suggests_copied_links(&self) -> bool {
        !self.browser.private
            && self
                .settings_of(self.omnibox_profile())
                .suggest_copied_links
    }

    /// The copied link the suggestions offer. An address error takes its place.
    fn copied_link(&self) -> Option<&str> {
        self.omnibox
            .copied_link()
            .filter(|_| self.address_error.is_none() && self.suggests_copied_links())
    }

    /// Reads the clipboard once each time the omnibox opens or its window comes back. The answer
    /// arrives on a later frame.
    pub(super) fn poll_copied_link(&mut self, tx: &mut Tx) -> bool {
        if !self.omnibox.wants_copied_link() || !self.suggests_copied_links() {
            return false;
        }
        // Only a real window reads the system clipboard, which is the one this counts.
        let revision = (self.workers_started && !elaris_ui::is_headless())
            .then(elaris_ui::clipboard::revision)
            .flatten();
        if let Some(url) = self.omnibox.copied.answer_unchanged(revision) {
            return self.take_copied_link(url, tx);
        }
        self.omnibox.copied.start_read();
        tx.read_clipboard_format(
            "text/plain;charset=utf-8",
            move |state: &mut Self, data, tx| {
                let text = data.and_then(|data| String::from_utf8(data).ok());
                let Some(url) = state.omnibox.copied.finish_read(revision, text.as_deref()) else {
                    tx.live_only();
                    tx.request_poll();
                    return;
                };
                if !state.take_copied_link(url, tx) {
                    tx.live_only();
                }
            },
        );
        false
    }

    /// Offers `url` in place of the last copied link. A picked result stays picked wherever its row
    /// ends up, and is let go if it was the link replaced.
    fn take_copied_link(&mut self, url: Option<String>, tx: &mut Tx) -> bool {
        let rows = self.suggestions();
        if !self.omnibox.set_copied_link(url) {
            return false;
        }
        if self.omnibox.selection_moved {
            let row = rows.get(self.omnibox.selected).and_then(|picked| {
                self.suggestions()
                    .iter()
                    .position(|row| row.action == picked.action)
            });
            self.omnibox.selected = row.unwrap_or(0);
            self.omnibox.selection_moved = row.is_some();
        }
        tx.animated();
        true
    }

    fn bookmark_hints(&self) -> Rc<[omnibox::BookmarkHint]> {
        let profile = self.omnibox_profile();
        let Some(list) = self.bookmarks_of(profile) else {
            return Rc::new([]);
        };
        let cutoff = if self.omnibox.scope == Scope::Bookmarks {
            None
        } else {
            self.omnibox_storage()
                .and_then(|storage| storage.history().last_clear())
        };
        let revision = (profile, list.revision(), cutoff);
        if let Some((cached, hints)) = self.bookmark_hint_cache.borrow().as_ref()
            && *cached == revision
        {
            return hints.clone();
        }
        fn walk(
            node: &elaris_core::bookmarks::Bookmark,
            path: &mut String,
            hints: &mut Vec<omnibox::BookmarkHint>,
            cutoff: Option<u64>,
        ) {
            let length = path.len();
            if length > 0 {
                path.push(' ');
            }
            path.push_str(node.label());
            let mut folders = None;
            for child in node.children() {
                if let Some(url) = child.url() {
                    if cutoff.is_some_and(|time| child.added <= time) {
                        continue;
                    }
                    let folders =
                        folders.get_or_insert_with(|| omnibox::BookmarkPath::new(path.clone()));
                    hints.push(omnibox::BookmarkHint::new(
                        &child.title,
                        url,
                        folders.clone(),
                    ));
                } else {
                    walk(child, path, hints, cutoff);
                }
            }
            path.truncate(length);
        }
        let mut hints = Vec::new();
        let mut path = String::new();
        for root in list.lock().roots() {
            walk(root, &mut path, &mut hints, cutoff);
        }
        let hints: Rc<[omnibox::BookmarkHint]> = hints.into();
        *self.bookmark_hint_cache.borrow_mut() = Some((revision, hints.clone()));
        hints
    }

    pub(crate) fn request_history_search(&self) {
        if self.omnibox.scope.searches_sites()
            && let Some(storage) = self.omnibox_storage()
            && let Err(error) = storage.history().request_search(self.omnibox.query())
        {
            elaris_core::log::warn!("storage", "cannot request a history search: {error}");
        }
    }

    pub(crate) fn choose_suggestion(&mut self, suggestion: Suggestion, tx: &mut Tx) {
        let result = match suggestion.action {
            Action::Navigate(url) => self.navigate_destination(&url, None),
            Action::Search(query) => {
                // The engine is gone: give the text back rather than send it to another one.
                let Some((settings, engine)) = self.omnibox_engine() else {
                    self.leave_omnibox_scope(tx);
                    tx.focus("omnibox-input", false);
                    return;
                };
                let url = settings.search_url_with(engine, &query);
                self.navigate_destination(&url, Some(&query))
            }
            Action::VisitRecent(url) => self.navigate_destination(&url, None),
            Action::SwitchTab(tab) => {
                self.choose_open_tab(tab);
                Ok(())
            }
            Action::NewTab => {
                new_tab(self, tx);
                return;
            }
            Action::ReloadPage => {
                self.with_active_tab(Browser::reload);
                Ok(())
            }
            Action::CloseTab => {
                self.close_active();
                if self.browser.tabs().is_empty() {
                    tx.focus("omnibox-input", false);
                    return;
                }
                Ok(())
            }
            Action::ToggleSidebar => {
                crate::ui::toggle_sidebar(self, tx);
                Ok(())
            }
            Action::OpenSettings => return super::open_settings(self, tx),
            Action::OpenHistory => return super::open_history(self, tx),
            Action::OpenBookmarks => return super::open_bookmarks(self, tx),
            Action::RunCommand(shortcut) => {
                // Close first and hand focus to the page, so a command that opens something
                // (the omnibox, find) takes focus after this and not before.
                self.omnibox.close();
                tx.focus(focus_key(&self.browser), false);
                crate::shortcuts::dispatch(self, shortcut, tx);
                return;
            }
        };
        self.address_error = result.err().map(|error| error.to_string());
        if self.address_error.is_none() {
            self.omnibox.close();
            self.focus_after_navigation(tx);
        }
    }

    pub(super) fn focus_after_navigation(&self, tx: &mut Tx) {
        if self.browser.peek.is_some() {
            tx.focus_when_shown(crate::ui::peek::PAGE, false);
        } else if self.has_split_picker() {
            tx.focus(crate::ui::viewport::PICKER, false);
        } else {
            tx.focus(focus_key(&self.browser), false);
        }
    }

    pub(super) fn poll_omnibox_navigation(
        &mut self,
        polled: &crate::browser::Polled,
        tx: &mut Tx,
    ) -> bool {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_LOOKUP: AtomicU64 = AtomicU64::new(1);

        if self.browser.private {
            return false;
        }
        for (id, owner, url, _) in &polled.committed {
            let Some(tab) = self.browser.tab_mut(*id) else {
                continue;
            };
            if tab.committed_url != *url || tab.url != *url || tab.engine.pending_load.is_some() {
                continue;
            }
            let Some(navigation) = tab.omnibox_navigation.take() else {
                continue;
            };
            match navigation {
                Navigation::Search { input, target } => {
                    if url != &target
                        && PermissionStore::origin(url) != PermissionStore::origin(&target)
                    {
                        continue;
                    }
                    let request = NEXT_LOOKUP.fetch_add(1, Ordering::Relaxed);
                    tab.omnibox_navigation = Some(Navigation::Checking(request));
                    self.browser.send(
                        *id,
                        crate::engine::ViewCommand::CheckSearchHost { input, request },
                    );
                }
                Navigation::Site(site) => {
                    if site != *url
                        && let Some(storage) = self.history_storage(*owner)
                        && let Err(error) = storage
                            .history()
                            .record_visit(&site, address::host_for_address(&site))
                    {
                        elaris_core::log::warn!(
                            "storage",
                            "cannot record the redirected site: {error}"
                        );
                    }
                }
                Navigation::Checking(_) | Navigation::Resolved(..) => {}
            }
        }

        self.sync_search_host_offer(tx)
    }

    fn sync_search_host_offer(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some((tab, request, toast)) = self.omnibox.local_offer {
            if self
                .browser
                .active_tab()
                .is_some_and(|active| active.id() == tab)
                && self.toasts.shown.iter().any(|shown| shown.id == toast)
                && matches!(self.browser.tab(tab).and_then(|tab| tab.omnibox_navigation.as_ref()),
                    Some(Navigation::Resolved(token, _)) if *token == request)
            {
                return false;
            }
            if let Some(previous) = self.browser.tab_mut(tab)
                && matches!(previous.omnibox_navigation, Some(Navigation::Resolved(token, _)) if token == request)
            {
                previous.omnibox_navigation = None;
            }
            self.omnibox.local_offer = None;
            changed = self.toasts.dismiss(toast);
        }
        if let Some(active) = self.browser.active_tab()
            && let Some(Navigation::Resolved(request, url)) = &active.omnibox_navigation
        {
            let (tab, request) = (active.id(), *request);
            let toast = crate::toast::Toast::new("Open this local address?")
                .detail(omnibox::editing_address(url))
                .persistent()
                .action("Open", move |state, _| {
                    if let Some(active) = state.browser.active_tab()
                        && active.id() == tab
                        && let Some(Navigation::Resolved(token, url)) = &active.omnibox_navigation
                        && *token == request
                    {
                        let url = url.clone();
                        if let Err(error) = state.browser.navigate(tab, &url) {
                            state.address_error = Some(error.to_string());
                        }
                    }
                });
            self.omnibox.local_offer = Some((tab, request, self.toasts.show_with_id(tx, toast)));
            changed = true;
        }
        changed
    }

    fn navigate_destination(
        &mut self,
        url: &str,
        search: Option<&str>,
    ) -> Result<(), crate::browser::Error> {
        self.site_permissions_open = false;
        if self.omnibox.mode == omnibox::Mode::Peek {
            return self.browser.peek_address(url).then_some(()).ok_or(
                crate::browser::Error::Address(
                    "Peek needs an open tab, a supported address and the browser engine",
                ),
            );
        }
        let route = InternalRoute::parse(url);
        // A pinned tab or favourite keeps its site: another site opens beside it.
        let current = self
            .browser
            .active_tab()
            .filter(|tab| !self.opens_beside_pinned(tab, url))
            .map(Tab::id);
        let new_tab_target = current.filter(|id| {
            self.browser
                .tab(*id)
                .is_some_and(|tab| tab.internal.as_ref().is_some_and(InternalRoute::is_new_tab))
        });
        match (self.omnibox.mode, current, new_tab_target, route) {
            (omnibox::Mode::New, _, Some(tab), Some(route)) => {
                self.browser.navigate_internal(tab, route)?;
            }
            (omnibox::Mode::New, _, Some(tab), None) => self.browser.navigate(tab, url)?,
            (omnibox::Mode::Current, Some(tab), _, Some(route)) => {
                self.browser.navigate_internal(tab, route)?;
            }
            (omnibox::Mode::Current, Some(tab), _, None) => self.browser.navigate(tab, url)?,
            // A page beside a pinned one of another profile stays in that profile.
            (_, _, _, None)
                if self.omnibox_profile() != self.browser.active_profile()
                    && self
                        .browser
                        .active_tab()
                        .is_none_or(|tab| tab.container().is_none()) =>
            {
                self.open_tab_in_front_as(url, self.omnibox_profile())?;
            }
            (_, _, _, _) => {
                self.open_tab_in_front(url)?;
            }
        }
        if !self.browser.private
            && let Some(id) = self.browser.active_tab().map(Tab::id)
            && let Some(tab) = self.browser.tab_mut(id)
        {
            tab.omnibox_navigation = match search {
                Some(input) if self.omnibox.scope == Scope::All => Navigation::search(input, url),
                Some(_) => None,
                None => Navigation::site(url),
            };
        }
        self.address_error = None;
        Ok(())
    }

    fn opens_beside_pinned(&self, tab: &Tab, url: &str) -> bool {
        self.settings.pinned_other_sites_in_new_tab
            && tab.section() != TabSection::Regular
            && tab.url != url
            && PermissionStore::host(&tab.url)
                .is_none_or(|host| PermissionStore::host(url) != Some(host))
    }

    /// Opens `url` in a new tab where the New Tab setting places it, and shows it.
    pub(crate) fn open_tab_in_front(&mut self, url: &str) -> Result<TabId, crate::browser::Error> {
        let count = self.browser.tabs().len();
        let tab = self.browser.open_tab(url)?;
        let added = self.browser.tabs().len() > count;
        self.bring_to_front(tab, added)
    }

    /// Opens a new active tab in the Space on screen with the selected container.
    pub(crate) fn open_tab_in_front_as(
        &mut self,
        url: &str,
        site: impl Into<crate::tab::Site>,
    ) -> Result<TabId, crate::browser::Error> {
        let tab = self.browser.open_tab_as(url, site)?;
        self.bring_to_front(tab, true)
    }

    /// Shows `tab`, moved to the top first when it was `added` and new tabs go there. A New Tab
    /// opened before the engine named the extension page for it waits to be replaced by that page.
    pub(super) fn bring_to_front(
        &mut self,
        tab: TabId,
        added: bool,
    ) -> Result<TabId, crate::browser::Error> {
        if added && !self.horizontal_tabs() && self.settings.new_tab_position == NewTabPosition::Top
        {
            self.browser.move_tab_to(tab, TabSection::Regular, 0)?;
        }
        if let Some(page) = self.browser.tab(tab)
            && page
                .internal
                .as_ref()
                .is_some_and(InternalRoute::is_new_tab)
            && self.browser.awaiting_extension_bindings(page.profile())
            && (page.default_context()
                || (!self.browser.engine_ready()
                    && self.app_setting(|settings| {
                        settings
                            .extension_access
                            .any(page.profile(), page.container_id())
                    })))
            && let Some(page) = self.browser.tab_mut(tab)
        {
            page.extension_page_wait = crate::tab::ExtensionPageWait::FirstAnswer;
        }
        self.browser.activate_tab(tab);
        self.sync_downloads_filter();
        Ok(tab)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_core::bookmarks::BookmarkId;

    #[test]
    fn bookmark_hints_keep_depth_first_order_and_folder_paths() {
        let mut state = super::super::AppState::new(None);
        state
            .change_bookmarks(|bookmarks| {
                let folder = bookmarks.add_folder(BookmarkId::BAR, "News", 0)?;
                let nested = bookmarks.add_folder(folder, "Daily", 0)?;
                bookmarks.add_link(nested, "First", "https://first.example/", 0)?;
                bookmarks.add_link(folder, "Second", "https://second.example/", 0)?;
                bookmarks.add_link(BookmarkId::OTHER, "Third", "https://third.example/", 0)?;
                Ok(())
            })
            .unwrap();
        let expected: Vec<_> = {
            let bookmarks = state.bookmarks();
            bookmarks
                .links()
                .map(|link| {
                    omnibox::BookmarkHint::new(
                        &link.title,
                        link.url().unwrap(),
                        omnibox::BookmarkPath::new(
                            bookmarks
                                .path(link.id)
                                .iter()
                                .map(|folder| folder.label())
                                .collect::<Vec<_>>()
                                .join(" "),
                        ),
                    )
                })
                .collect()
        };
        assert_eq!(&*state.bookmark_hints(), expected);
        state.omnibox.scope = Scope::Commands;
        state.bookmark_hint_cache.borrow_mut().take();
        state.compute_suggestions(&SuggestionCacheKey::of(&state));
        assert!(state.bookmark_hint_cache.borrow().is_none());
        state
            .change_bookmarks(|bookmarks| {
                bookmarks.add_link(BookmarkId::BAR, "Fourth", "https://fourth.example/", 0)
            })
            .unwrap();
        assert_eq!(state.bookmark_hints().len(), 4);
    }
}
