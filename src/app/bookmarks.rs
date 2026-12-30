// SPDX-License-Identifier: GPL-3.0-only

//! Bookmarks for every window: one list the process shares and saves, the editor the star opens,
//! and opening a bookmark. Bookmarks are saved links, apart from Favourites, which are live tabs;
//! a bookmark can be added to Favourites, and a tab bookmarked.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};

use elaris_ui::{TextEdit, Tx};

use super::AppState;
use crate::browser::Polled;
use crate::tab::{Tab, TabId, TabSection};
use elaris_core::bookmarks::{Bookmark, BookmarkId, Bookmarks, Error, Favicon};
use elaris_core::context::ProfileId;
use elaris_session::internal::InternalPage;

mod edit;
mod import;
mod page;
mod selection;
mod undo;
pub(crate) use page::Rows;
pub(crate) use selection::{DropPosition, SelectionDialog};

pub(crate) type SharedBookmarks = Arc<BookmarkList>;

pub(crate) struct BookmarkList {
    bookmarks: Mutex<Arc<Bookmarks>>,
    /// True while the profile worker owns the next commit. Only imports wait.
    writer: Mutex<bool>,
    saved: Condvar,
    /// Details passed to the current commit by windows leaving this profile.
    departing: Mutex<HashMap<String, Details>>,
    /// Counts changes to this list, so every window of its profile redraws after one.
    revision: AtomicU64,
    reload_revision: AtomicU64,
    ready: std::sync::atomic::AtomicBool,
    /// Pages fetched this run for their title and icon, by the window that fetched each. Each is
    /// fetched once, until a bookmark is moved to it.
    fetched: Mutex<HashMap<String, u64>>,
}

impl Default for BookmarkList {
    fn default() -> Self {
        Self {
            bookmarks: Mutex::default(),
            writer: Mutex::default(),
            saved: Condvar::default(),
            departing: Mutex::default(),
            revision: AtomicU64::default(),
            reload_revision: AtomicU64::default(),
            ready: std::sync::atomic::AtomicBool::new(true),
            fetched: Mutex::default(),
        }
    }
}

impl BookmarkList {
    fn fetched_pages(&self) -> MutexGuard<'_, HashMap<String, u64>> {
        self.fetched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn current(&self) -> MutexGuard<'_, Arc<Bookmarks>> {
        self.bookmarks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn lock(&self) -> BookmarkGuard<'_> {
        BookmarkGuard(self.current())
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    /// Called with the writer held. Polls defer while a snapshot owns the tree;
    /// a departing window has no next poll, so its final batch can detach it.
    fn fill_details(
        &self,
        found: &HashMap<String, Details>,
        storage: Option<&crate::storage::Storage>,
        leaving: bool,
    ) -> Option<bool> {
        let mut bookmarks = self.current();
        let tree = if leaving {
            Arc::make_mut(&mut bookmarks)
        } else {
            Arc::get_mut(&mut bookmarks)?
        };
        let changed = tree.fill_details_from(|url| {
            found
                .get(url)
                .map(|details| (details.title.as_deref(), details.favicon.as_ref()))
        });
        if changed {
            self.revision.fetch_add(1, Ordering::Relaxed);
            if let Some(storage) = storage
                && let Err(error) = storage.save_bookmark_details(Arc::clone(&bookmarks))
            {
                elaris_core::log::error!("storage", "cannot save bookmark details: {error}");
            }
        }
        drop(bookmarks);
        if leaving {
            let mut fetched = self.fetched_pages();
            for (url, details) in found {
                if let Some(owner) = details.release_claim
                    && fetched.get(url) == Some(&owner)
                {
                    fetched.remove(url);
                }
            }
        }
        Some(changed)
    }

    fn departing(&self) -> MutexGuard<'_, HashMap<String, Details>> {
        self.departing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Pair the handoff with the commit's last empty check and writer release.
    /// Neither side holds the handoff lock across a tree traversal or storage wait.
    /// Returns whether it woke the windows; the commit wakes them after a handoff.
    fn leave(
        &self,
        pending: HashMap<String, Details>,
        storage: Option<&crate::storage::Storage>,
    ) -> bool {
        let mut departing = self.departing();
        let Ok(writer) = self.try_writer() else {
            if departing.is_empty() {
                *departing = pending;
                return false;
            }
            for (url, details) in pending {
                let entry = departing.entry(url).or_default();
                entry.title = entry.title.take().or(details.title);
                entry.favicon = entry.favicon.take().or(details.favicon);
                entry.release_claim = details.release_claim.or(entry.release_claim);
            }
            return false;
        };
        drop(departing);
        let releasing = pending
            .values()
            .any(|details| details.release_claim.is_some());
        let changed = self.fill_details(&pending, storage, true) == Some(true);
        drop(writer);
        if changed || releasing {
            // Another window can now fetch what these details still lack.
            crate::engine::wake_all_windows();
        }
        changed || releasing
    }
}

pub(crate) struct BookmarkGuard<'a>(MutexGuard<'a, Arc<Bookmarks>>);

impl std::ops::Deref for BookmarkGuard<'_> {
    type Target = Bookmarks;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(test)]
impl std::ops::DerefMut for BookmarkGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

const BOOKMARKS_LOADING: &str = "Bookmarks are still loading.";
const BOOKMARKS_BUSY: &str = "A bookmark save is in progress. Try again.";
const PROFILE_UNAVAILABLE: &str = "These bookmarks are unavailable.";

#[derive(Default)]
struct Details {
    title: Option<String>,
    favicon: Option<Favicon>,
    release_claim: Option<u64>,
}

#[derive(Default)]
struct MissingDetails {
    title: bool,
    favicon: bool,
}

#[derive(Default)]
pub(crate) struct BookmarksState {
    list: SharedBookmarks,
    pending_edits: Vec<edit::PendingEdit>,
    deferred_open: Option<edit::Confirmation>,
    deferred_close: Option<edit::Confirmation>,
    editor_revision: u64,
    last_queued: bool,
    input_revision: u64,
    pending_details: HashMap<String, Details>,
    missing: Option<HashMap<String, MissingDetails>>,
    /// The list revision and half-open range of links in this window's bar viewport.
    pub(crate) visible_bar: std::rc::Rc<std::cell::Cell<(u64, usize, usize)>>,
    /// The last change this window drew.
    seen: u64,
    seen_reload: u64,
    /// The bookmark being edited in a popover or dialog.
    pub(crate) editor: Option<Editor>,
    /// The bar folder whose menu is open, and the folders opened within it.
    pub(crate) open_folders: Vec<BookmarkId>,
    pub(crate) bar_context: Option<BookmarkId>,
    /// The vertical sidebar's bookmarks menu is open.
    pub(crate) sidebar_menu: bool,
    /// The bookmark whose More menu is open on the bookmarks page.
    pub(crate) row_menu: Option<BookmarkId>,
    pub(crate) page: Page,
    /// Why the last change could not be made.
    pub(crate) error: Option<String>,
    /// Each window owns its image handles, not copies of the bookmark pixels.
    icons: std::cell::RefCell<std::collections::HashMap<BookmarkId, elaris_ui::Pixels>>,
}

/// Where to render the bookmark editor, independent of the active page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BookmarkEditorOrigin {
    Address,
    Page,
}

/// The bookmark's name, address and folder.
pub(crate) struct Editor {
    pub(crate) id: BookmarkId,
    pub(crate) title: TextEdit,
    /// Empty for a folder.
    pub(crate) url: TextEdit,
    pub(crate) folder: BookmarkId,
    pub(crate) folder_menu_open: bool,
    pub(crate) origin: BookmarkEditorOrigin,
}

/// The bookmarks page: the folder it shows, and its search.
pub(crate) struct Page {
    pub(crate) folder: BookmarkId,
    pub(crate) search: TextEdit,
    pub(crate) editing_multiple: bool,
    pub(crate) visible: std::ops::Range<usize>,
    pub(crate) drop_mark: Option<(BookmarkId, bool, DropPosition)>,
    list: std::cell::RefCell<RowList>,
}

/// The bookmarks the page lists, in order, so a row can be built from its index alone. Rebuilt
/// from the view whenever the folder, search or bookmarks change.
#[derive(Default)]
struct RowList {
    rows: Option<std::rc::Rc<Rows>>,
    selected: std::collections::HashSet<BookmarkId>,
    anchor: Option<BookmarkId>,
    dialog: Option<SelectionDialog>,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            folder: BookmarkId::BAR,
            search: TextEdit::default(),
            editing_multiple: false,
            visible: 0..0,
            drop_mark: None,
            list: Default::default(),
        }
    }
}

/// A profile's bookmark list, which stays unready until storage has read what was saved.
pub(crate) fn new_list(has_storage: bool) -> SharedBookmarks {
    Arc::new(BookmarkList {
        ready: std::sync::atomic::AtomicBool::new(!has_storage),
        ..Default::default()
    })
}

impl BookmarkList {
    /// Fills the list with what storage read at launch.
    pub(crate) fn apply_startup(&self, bookmarks: Bookmarks) {
        self.publish(bookmarks, None);
        self.ready.store(true, Ordering::Release);
        crate::engine::wake_all_windows();
    }
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl BookmarksState {
    pub(super) fn close_bar_menus(&mut self) {
        self.bar_context = None;
        if !self.sidebar_menu {
            self.open_folders.clear();
        }
    }

    pub(super) fn shared_list(&self) -> SharedBookmarks {
        Arc::clone(&self.list)
    }

    pub(super) fn with_list(list: SharedBookmarks) -> Self {
        Self {
            seen: list.revision.load(Ordering::Relaxed),
            seen_reload: list.reload_revision.load(Ordering::Relaxed),
            list,
            ..Self::default()
        }
    }
}

impl AppState {
    /// The revision of this window's profile's bookmarks, so caches can key on it.
    pub(crate) fn bookmarks_revision(&self) -> u64 {
        self.bookmarks.list.revision()
    }

    pub(crate) fn bookmarks(&self) -> BookmarkGuard<'_> {
        self.bookmarks.list.lock()
    }

    /// The bookmarks of `profile`, or None when it is not open here.
    pub(super) fn bookmarks_of(&self, profile: ProfileId) -> Option<SharedBookmarks> {
        match self.other_services(profile) {
            Ok(None) => Some(Arc::clone(&self.bookmarks.list)),
            Ok(Some(owner)) => Some(owner.shared().bookmarks(true)),
            Err(()) => None,
        }
    }

    /// Whether the tab's page is in the bookmarks of the tab's profile.
    pub(crate) fn is_bookmarked(&self, tab: &Tab) -> bool {
        self.bookmarks_of(tab.profile())
            .is_some_and(|list| list.lock().find_url(&tab.url).is_some())
    }

    /// Whether the address field shows its bookmark editor. The editor edits the window's list, so
    /// it stays away from a page of another profile.
    pub(crate) fn address_bookmark_editor_open(&self) -> bool {
        self.bookmarks
            .editor
            .as_ref()
            .is_some_and(|editor| editor.origin == BookmarkEditorOrigin::Address)
            && self
                .browser
                .active_tab()
                .is_none_or(|tab| matches!(self.other_services(tab.profile()), Ok(None)))
    }

    pub(crate) fn bookmarks_ready(&self) -> bool {
        self.bookmarks.list.ready.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn set_bookmarks_ready(&self, ready: bool) {
        self.bookmarks.list.ready.store(ready, Ordering::Release);
    }

    /// Whether another window changed the bookmarks since this one last drew them.
    pub(super) fn poll_bookmarks(&mut self) -> bool {
        if !self.bookmarks_bar_visible() {
            self.bookmarks.visible_bar.set((0, 0, 0));
            self.bookmarks.close_bar_menus();
        }
        let reload = self.bookmarks.list.reload_revision.load(Ordering::Relaxed);
        if std::mem::replace(&mut self.bookmarks.seen_reload, reload) != reload {
            // The replacement uses fresh IDs; discard views and editors tied to the old tree.
            self.bookmarks.editor = None;
            self.bookmarks.detach_edit();
            self.bookmarks.open_folders.clear();
            self.bookmarks.bar_context = None;
            self.bookmarks.sidebar_menu = false;
            self.bookmarks.row_menu = None;
            self.bookmarks.page.folder = BookmarkId::BAR;
            self.bookmarks.page.clear_selection();
            self.bookmarks.page.drop_mark = None;
            self.bookmarks.icons.get_mut().clear();
            self.bookmarks.error = None;
        }
        let revision = self.bookmarks_revision();
        let changed = std::mem::replace(&mut self.bookmarks.seen, revision) != revision;
        let clear_error = match self.bookmarks.error.as_deref() {
            Some(BOOKMARKS_LOADING) => self.bookmarks_ready(),
            Some(BOOKMARKS_BUSY) => self.bookmarks.list.try_writer().is_ok(),
            _ => false,
        };
        if clear_error {
            self.bookmarks.error = None;
        }
        if changed {
            self.prune_bookmark_caches();
        }
        changed || clear_error
    }

    fn prune_bookmark_caches(&mut self) {
        self.bookmarks.missing = None;
        if self.bookmarks.icons.borrow().is_empty() {
            return;
        }
        let bookmarks = self.bookmarks();
        let live: std::collections::HashSet<_> = bookmarks
            .links()
            .filter(|link| link.favicon.is_some())
            .map(|link| link.id)
            .collect();
        self.bookmarks
            .icons
            .borrow_mut()
            .retain(|id, _| live.contains(id));
    }

    pub(crate) fn bookmark_file_error(&self) -> Option<String> {
        self.storage.as_ref()?.bookmarks_save_error()
    }

    pub(crate) fn can_edit_bookmark_file(&self) -> bool {
        self.storage.is_some() && self.bookmarks_ready()
    }

    pub(crate) fn open_bookmark_file(&mut self) {
        let Some(path) = self
            .storage
            .as_ref()
            .map(|storage| storage.bookmarks_path())
        else {
            return;
        };
        match super::settings_actions::open_path(path) {
            Ok(()) => self.bookmarks.error = None,
            Err(error) => {
                self.bookmarks.error = Some(format!("Cannot open bookmarks.toml: {error}"));
            }
        }
    }

    pub(crate) fn reload_bookmark_file(&mut self, tx: &mut Tx) {
        if !self.bookmarks_ready() {
            self.bookmarks.error = Some(BOOKMARKS_LOADING.to_owned());
            return;
        }
        let Some(storage) = &self.storage else { return };
        let result = {
            let Ok(_writer) = self.bookmarks.list.try_writer() else {
                self.bookmarks.error = Some(BOOKMARKS_BUSY.to_owned());
                return;
            };
            let current = Arc::clone(&self.bookmarks.list.current());
            storage
                .reload_bookmarks((*current).clone())
                .map(|replacement| {
                    self.bookmarks.list.publish(replacement, None);
                })
        };
        match result {
            Ok(()) => {
                self.bookmarks
                    .list
                    .reload_revision
                    .fetch_add(1, Ordering::Relaxed);
                self.bookmarks_changed();
                self.poll_bookmarks();
                self.toasts.show(tx, "Bookmarks reloaded");
            }
            Err(error) => self.bookmarks.error = Some(error),
        }
    }

    fn bookmarks_changed(&mut self) {
        self.bookmarks.seen = self.bookmarks_revision();
        self.prune_bookmark_caches();
        crate::engine::wake_all_windows();
    }

    #[cfg(test)]
    pub(crate) fn bookmark_tab(&mut self, tab: TabId, edit: bool) {
        self.bookmark_tab_with_toast(tab, edit, &mut Tx::default());
    }

    /// Bookmarks the tab in the Bookmarks Bar of its own profile, or finds its bookmark; and with
    /// `edit`, opens the editor on an existing local bookmark. Returns the ID of a new link.
    fn bookmark_tab_change(
        &mut self,
        tab: TabId,
        edit: bool,
        tx: &mut Tx,
    ) -> Result<Option<BookmarkId>, String> {
        let Some((title, url, profile)) = self
            .browser
            .tab(tab)
            .filter(|tab| !tab.is_internal() && !tab.url.is_empty() && tab.url != "about:blank")
            .map(|tab| (tab.title.trim().to_owned(), tab.url.clone(), tab.profile()))
        else {
            return Ok(None);
        };
        let favicon = self
            .browser
            .tab(tab)
            .and_then(|tab| tab.favicon_data.as_ref())
            .and_then(|icon| Favicon::new(icon.width, icon.height, icon.rgba()));
        let add = |bookmarks: &mut Bookmarks| -> Result<BookmarkId, Error> {
            let id = bookmarks.add_link(BookmarkId::BAR, &title, &url, now())?;
            bookmarks.fill_details(&url, None, favicon.as_ref());
            Ok(id)
        };
        let owner = self
            .other_services(profile)
            .map_err(|()| PROFILE_UNAVAILABLE.to_owned())?;
        if let Some(owner) = owner {
            let list = owner.shared().bookmarks(true);
            if list.lock().find_url(&url).is_some() {
                return Err("This page is already bookmarked.".to_owned());
            }
            return self
                .edit_list(list, Some(owner.storage().clone()), |tree, _| add(tree))
                .map(Some);
        }
        let existing = self.bookmarks().find_url(&url).map(|bookmark| bookmark.id);
        if let Some(id) = existing {
            if edit {
                self.open_address_bookmark(id, tx);
            }
            return Ok(None);
        }
        self.change_bookmarks(add).map(Some)
    }

    fn open_address_bookmark(&mut self, id: BookmarkId, tx: &mut Tx) {
        self.edit_bookmark(id, BookmarkEditorOrigin::Address);
        tx.focus(crate::ui::BOOKMARK_EDITOR_TITLE, false);
    }

    /// A delayed save must not redirect subsequent typing to a new editor.
    pub(crate) fn cancel_pending_bookmark_focus(&mut self) {
        if self.bookmarks.deferred_open.is_some() || !self.bookmarks.pending_edits.is_empty() {
            self.bookmarks.input_revision = self.bookmarks.input_revision.wrapping_add(1);
        }
    }

    /// Confirm the save immediately, but only open an editor once Rune has
    /// dispatched any input queued for the control that still has focus.
    fn after_editor_save(
        &mut self,
        tx: &mut Tx,
        message: Option<String>,
        open: impl FnOnce(&mut Self, &mut Tx) + 'static,
    ) {
        let input = self.bookmarks.input_revision;
        let field = tx.field_edit_revision();
        let focus = tx.focused().map(str::to_owned);
        // A closing menu or editor returns focus to its own trigger.
        let anchor = if tx.focus_within("bookmarks-sidebar-menu-menu") {
            Some("bookmarks-sidebar-menu-anchor")
        } else if self.bookmarks.deferred_close.is_some() && tx.focus_within("bookmark-editor-menu")
        {
            Some("bookmark-editor-anchor")
        } else {
            None
        };
        self.after_save(tx, move |state, tx| {
            if let Some(message) = message {
                state.toasts.show(tx, message);
            }
            let show = move |state: &mut Self, tx: &mut Tx| {
                if state.bookmarks.input_revision == input
                    && tx.field_edit_revision() == field
                    && (tx.focused() == focus.as_deref()
                        || anchor.is_some_and(|key| tx.focus_within(key)))
                    && state.bookmarks.editor.is_none()
                {
                    open(state, tx);
                }
            };
            if tx.input_waiting() {
                state.bookmarks.deferred_open = Some(Box::new(show));
            } else {
                show(state, tx);
            }
        });
    }

    /// Bookmarks a tab and confirms a new bookmark.
    pub(crate) fn bookmark_tab_with_toast(&mut self, tab: TabId, edit: bool, tx: &mut Tx) {
        match self.bookmark_tab_change(tab, edit, tx) {
            Ok(Some(id)) => {
                self.after_editor_save(tx, Some("Bookmark added".into()), move |state, tx| {
                    if edit
                        && let Some(active) = state.browser.active_tab()
                        && active.id() == tab
                        && matches!(state.other_services(active.profile()), Ok(None))
                        && state.bookmarks().get(id).and_then(Bookmark::url)
                            == Some(active.url.as_str())
                    {
                        state.open_address_bookmark(id, tx);
                    }
                })
            }
            Ok(None) => {}
            Err(message) => self.toasts.show(tx, message),
        }
    }

    /// Removes the bookmark of `url`, a page the tab showed, from the tab's own profile.
    pub(crate) fn remove_tab_bookmark(&mut self, tab: TabId, url: &str, tx: &mut Tx) {
        let Some(profile) = self.browser.tab(tab).map(Tab::profile) else {
            return;
        };
        let removed = match self.other_services(profile) {
            Err(()) => Err(PROFILE_UNAVAILABLE.to_owned()),
            Ok(None) => {
                let id = self.bookmarks().find_url(url).map(|bookmark| bookmark.id);
                if let Some(id) = id {
                    self.remove_bookmark_with_toast(id, tx);
                }
                return;
            }
            Ok(Some(owner)) => {
                let list = owner.shared().bookmarks(true);
                self.edit_list(
                    list.clone(),
                    Some(owner.storage().clone()),
                    |bookmarks, _| {
                        let id = bookmarks.find_url(url).ok_or(Error::NotFound)?.id;
                        bookmarks.remove_many(&[id].into())
                    },
                )
                .map(|removed| (removed, list))
            }
        };
        match removed {
            Ok((removed, list)) => self.show_bookmarks_removed(removed, profile, &list, tx),
            Err(message) => self.toasts.show(tx, message),
        }
    }

    /// Fills in bookmarks' missing titles and icons: from what fetched pages found, from open tabs
    /// of the bookmarks' profile showing bookmarked pages, and by fetching the pages of bookmarks on show that still lack
    /// them. Reports whether any changed.
    pub(super) fn poll_bookmark_details(&mut self, polled: &Polled, tx: &mut Tx) -> bool {
        if self.browser.private
            || self.window_profile() != self.browser.active_profile()
            || !self.bookmarks_ready()
        {
            return false;
        }
        let mut found = std::mem::take(&mut self.bookmarks.pending_details);
        let mut collect = |url: &str, title: Option<&str>, favicon: Option<Favicon>| {
            let title = title
                .map(str::trim)
                .filter(|title| !title.is_empty() && *title != url.trim());
            if title.is_none() && favicon.is_none() {
                return;
            }
            let details = found.entry(url.to_owned()).or_default();
            if details.title.is_none() {
                details.title = title.map(str::to_owned);
            }
            if details.favicon.is_none() {
                details.favicon = favicon;
            }
        };
        for fetched in &polled.fetched {
            if fetched.profile == self.window_profile() {
                collect(
                    &fetched.url,
                    fetched.title.as_deref(),
                    fetched.favicon.clone(),
                );
            }
        }
        // Tabs only gain titles and icons in polls that changed something.
        if polled.changed {
            let profile = self.window_profile();
            let needed = self.bookmarks.missing.get_or_insert_with(|| {
                let mut missing = HashMap::<String, MissingDetails>::new();
                for link in self.bookmarks.list.lock().links() {
                    let title = !link.has_title();
                    let favicon = link.favicon.is_none();
                    if (title || favicon)
                        && let Some(url) = link.url()
                    {
                        let fields = missing.entry(url.to_owned()).or_default();
                        fields.title |= title;
                        fields.favicon |= favicon;
                    }
                }
                missing
            });
            for tab in self.browser.tabs() {
                if tab.loading || tab.is_internal() || tab.profile() != profile {
                    continue;
                }
                if let Some(fields) = needed.get(&tab.url) {
                    let favicon = tab
                        .favicon_data
                        .as_ref()
                        .filter(|_| fields.favicon)
                        .and_then(|icon| Favicon::new(icon.width, icon.height, icon.rgba()));
                    collect(&tab.url, fields.title.then_some(&tab.title), favicon);
                }
            }
        }
        let changed = if found.is_empty() {
            false
        } else if let Ok(_writer) = self.bookmarks.list.try_writer()
            && let Some(changed) =
                self.bookmarks
                    .list
                    .fill_details(&found, self.storage.as_deref(), false)
        {
            changed
        } else {
            self.bookmarks.pending_details = found;
            false
        };
        if changed {
            self.bookmarks_changed();
        }
        if self.browser.can_fetch_page() {
            self.start_bookmark_fetches();
        }
        if self.browser.fetching() {
            tx.wake_after(std::time::Duration::from_millis(500));
        }
        changed
    }

    fn start_bookmark_fetches(&mut self) {
        // Check the tree and its claims together: a commit can finish a handoff
        // and release its claims while this window is deciding what to fetch.
        let mut fetched = self.bookmarks.list.fetched_pages();
        for url in self.bookmarks_on_show() {
            if !fetched.contains_key(&url) && self.browser.fetch_page(&url) {
                fetched.insert(url, self.window_id);
                if !self.browser.can_fetch_page() {
                    break;
                }
            }
        }
    }

    /// Finish this window's pending details against its original list and storage.
    pub(super) fn release_bookmark_fetches(&mut self) {
        let mut pending = std::mem::take(&mut self.bookmarks.pending_details);
        let mut fetched = self.bookmarks.list.fetched_pages();
        let mut released = false;
        for url in self.browser.fetch_urls() {
            if fetched.get(url) != Some(&self.window_id) {
                continue;
            }
            if let Some(details) = pending.get_mut(url) {
                // A tab supplied details while this hidden fetch was still active.
                details.release_claim = Some(self.window_id);
            } else {
                fetched.remove(url);
                released = true;
            }
        }
        drop(fetched);
        let woken =
            !pending.is_empty() && self.bookmarks.list.leave(pending, self.storage.as_deref());
        if released && !woken {
            crate::engine::wake_all_windows();
        }
    }

    /// Links in the visible part of the bar or page, or the current menu level,
    /// that still lack a title or icon.
    fn bookmarks_on_show(&self) -> Vec<String> {
        let bar_visible = self.bookmarks_bar_visible();
        let menu_open = self.bookmarks.sidebar_menu || !self.bookmarks.open_folders.is_empty();
        let on_page = self.browser.active_tab().is_some_and(|tab| {
            tab.internal
                == Some(elaris_session::internal::InternalRoute::Page(
                    InternalPage::Bookmarks,
                ))
        });
        if !menu_open && !on_page && !bar_visible {
            return Vec::new();
        }
        let bookmarks = self.bookmarks();
        let mut shown: Vec<&Bookmark> = Vec::new();
        let (revision, start, end) = self.bookmarks.visible_bar.get();
        if bar_visible
            && revision == self.bookmarks_revision()
            && let Some(visible) = bookmarks.bar().get(start..end)
        {
            shown.extend(visible);
        }
        if let Some(id) = self.bookmarks.open_folders.last() {
            if *id == BookmarkId::OTHER && !self.bookmarks.sidebar_menu {
                shown.extend(bookmarks.bar());
            }
            if let Some(folder) = bookmarks.get(*id) {
                shown.extend(folder.children());
            }
        } else if self.bookmarks.sidebar_menu {
            shown.extend(bookmarks.bar());
        }
        let page = &self.bookmarks.page;
        if on_page && let Some(rows) = page.cached_rows(self.bookmarks_revision()) {
            shown.extend(
                page.visible
                    .clone()
                    .filter_map(|index| rows.item(&bookmarks, index).map(|(item, _)| item)),
            );
        }
        shown
            .into_iter()
            .filter_map(|bookmark| {
                let url = bookmark.url()?;
                let pending = self.bookmarks.pending_details.get(url);
                let needs_title =
                    !bookmark.has_title() && pending.is_none_or(|d| d.title.is_none());
                let needs_icon =
                    bookmark.favicon.is_none() && pending.is_none_or(|d| d.favicon.is_none());
                (needs_title || needs_icon).then(|| url.to_owned())
            })
            .collect()
    }

    /// A bookmark's icon as the interface draws it, made once per icon.
    pub(crate) fn bookmark_icon(&self, bookmark: &Bookmark) -> Option<elaris_ui::Pixels> {
        let favicon = bookmark.favicon.as_ref()?;
        let mut icons = self.bookmarks.icons.borrow_mut();
        // A title edit shares the same immutable pixels. A new icon gets a new
        // allocation, so cache hits need not hash the whole buffer on every draw.
        if let Some(pixels) = icons.get(&bookmark.id)
            && pixels.with_rgba(|w, h, bytes| {
                (w, h) == (favicon.width, favicon.height)
                    && std::ptr::eq(bytes, favicon.rgba.as_ref())
            }) == Some(true)
        {
            return Some(pixels.clone());
        }
        let pixels =
            elaris_ui::Pixels::from_shared(favicon.width, favicon.height, favicon.rgba.clone());
        icons.insert(bookmark.id, pixels.clone());
        Some(pixels)
    }

    /// The icon of an open tab at a bookmark's address, for one with no icon saved. Only tabs of
    /// the profile whose list [`Self::bookmarks`] is count.
    pub(crate) fn bookmark_tab_icon(&self, bookmark: &Bookmark) -> Option<&elaris_ui::Pixels> {
        let owner = self.bookmark_owner();
        self.browser
            .tabs()
            .iter()
            .filter(|tab| self.browser.private || tab.profile() == owner)
            .find(|tab| Some(tab.url.as_str()) == bookmark.url())
            .and_then(|tab| tab.favicon.as_ref())
    }

    /// The star and Cmd+D: bookmarks the active page, or edits its bookmark.
    #[cfg(test)]
    pub(crate) fn bookmark_active_tab(&mut self) {
        if let Some(tab) = self.browser.active_tab().map(crate::tab::Tab::id) {
            self.bookmark_tab(tab, true);
        }
    }

    /// Bookmarks the active page and confirms a new bookmark.
    pub(crate) fn bookmark_active_tab_with_toast(&mut self, tx: &mut Tx) {
        if let Some(tab) = self.browser.active_tab().map(crate::tab::Tab::id) {
            self.bookmark_tab_with_toast(tab, true, tx);
        }
    }

    /// Saves every web page the window has open in the profile on screen to a new folder in Other
    /// Bookmarks, then shows it on the bookmarks page with its name ready to change.
    pub(crate) fn bookmark_all_tabs(&mut self, tx: &mut Tx) {
        self.follow_space_profile();
        let profile = self.browser.active_profile();
        if !matches!(self.other_services(profile), Ok(None)) {
            self.toasts.show(tx, PROFILE_UNAVAILABLE);
            return;
        }
        let private = self.browser.private;
        let pages: Vec<(String, String)> = self
            .browser
            .tabs()
            .iter()
            .filter(|tab| private || tab.profile() == profile)
            .filter(|tab| !tab.is_internal() && !tab.url.is_empty() && tab.url != "about:blank")
            .map(|tab| (tab.title.trim().to_owned(), tab.url.clone()))
            .collect();
        if pages.is_empty() {
            return;
        }
        let added = now();
        let folder = match self.change_bookmarks(|bookmarks| {
            let folder = bookmarks.add_folder(BookmarkId::OTHER, "Saved Tabs", added)?;
            for (title, url) in &pages {
                bookmarks.add_link(folder, title, url, added)?;
            }
            Ok(folder)
        }) {
            Ok(folder) => folder,
            Err(error) => {
                self.toasts.show(tx, error);
                return;
            }
        };
        let count = pages.len();
        let message = if count == 1 {
            "1 tab bookmarked".to_owned()
        } else {
            format!("{count} tabs bookmarked")
        };
        let tab = self.browser.active_tab().map(Tab::id);
        self.after_editor_save(tx, Some(message), move |state, tx| {
            if state.browser.active_tab().map(Tab::id) == tab {
                open_bookmarks(state, tx);
                state.name_new_bookmark_folder(BookmarkId::OTHER, folder, tx);
            }
        });
    }

    /// Scrolls the bookmarks page to `folder`, just made in `parent`, and opens the editor to
    /// name it. A search is cleared first, as its results may leave the folder out.
    fn name_new_bookmark_folder(&mut self, parent: BookmarkId, folder: BookmarkId, tx: &mut Tx) {
        self.bookmarks.page.open_folder(parent);
        tx.scroll_into_view(format!("bookmarks-row-{}", folder.get()));
        self.edit_bookmark(folder, BookmarkEditorOrigin::Page);
    }

    /// Opens the editor on a bookmark or folder.
    pub(crate) fn edit_bookmark(&mut self, id: BookmarkId, origin: BookmarkEditorOrigin) {
        let bookmarks = self.bookmarks();
        let (Some(bookmark), Some((folder, _))) = (bookmarks.get(id), bookmarks.parent(id)) else {
            return;
        };
        let mut title = TextEdit::default();
        title.replace_text(bookmark.title.clone());
        let mut url = TextEdit::default();
        url.replace_text(bookmark.url().unwrap_or_default().to_owned());
        let editor = Editor {
            id,
            title,
            url,
            folder,
            folder_menu_open: false,
            origin,
        };
        drop(bookmarks);
        self.bookmarks.editor_revision = self.bookmarks.editor_revision.wrapping_add(1);
        self.bookmarks.editor = Some(editor);
    }

    /// Saves the editor's name, address and folder, and closes it.
    pub(crate) fn save_bookmark_editor(&mut self) {
        self.save_bookmark_editor_change(&mut Tx::default(), false);
    }

    fn save_bookmark_editor_change(&mut self, tx: &mut Tx, toast: bool) {
        let Some(editor) = &self.bookmarks.editor else {
            return;
        };
        if self.removed_editor_waiting_to_close(editor.id) {
            return;
        }
        let revision = self.bookmarks.editor_revision;
        let (id, title, folder) = (editor.id, editor.title.text.clone(), editor.folder);
        let url = editor.url.text.trim().to_owned();
        let saved = self.edit_list(
            self.bookmarks.shared_list(),
            self.storage.clone(),
            |bookmarks, readdressed| {
                let old_url = bookmarks
                    .get(id)
                    .ok_or(Error::NotFound)?
                    .url()
                    .map(str::to_owned);
                let new_url = (old_url.is_some() && !url.is_empty()).then_some(url.as_str());
                bookmarks.edit(id, &title, new_url)?;
                if bookmarks.parent(id).map(|(folder, _)| folder) != Some(folder) {
                    bookmarks.move_to(id, folder, usize::MAX)?;
                }
                if new_url.is_some_and(|new_url| old_url.as_deref() != Some(new_url)) {
                    *readdressed = Some(url.clone());
                }
                Ok(())
            },
        );
        if saved.is_ok() {
            self.after_save(tx, move |state, tx| {
                state.close_editor_after_input(tx, move |state, _| {
                    if state.bookmarks.editor.as_ref().is_some_and(|draft| {
                        state.bookmarks.editor_revision == revision
                            && draft.title.text == title
                            && !draft.title.is_composing()
                            && draft.folder == folder
                            && draft.url.text.trim() == url
                            && !draft.url.is_composing()
                    }) {
                        state.close_bookmark_editor();
                    }
                });
                if toast {
                    state.toasts.show(tx, "Bookmark saved");
                }
            });
        }
    }

    /// Saves the editor and confirms that the bookmark was saved.
    pub(crate) fn save_bookmark_editor_with_toast(&mut self, tx: &mut Tx) {
        self.save_bookmark_editor_change(tx, true);
    }

    pub(crate) fn close_bookmark_editor(&mut self) {
        self.bookmarks.editor = None;
    }

    #[cfg(test)]
    pub(crate) fn remove_bookmark(&mut self, id: BookmarkId) {
        self.remove_bookmark_with_toast(id, &mut Tx::default());
    }

    fn editing_bookmark(&self, id: BookmarkId) -> bool {
        self.bookmarks
            .editor
            .as_ref()
            .is_some_and(|editor| editor.id == id)
    }

    // Queued presses still reach the old editor until focus can safely return to the star.
    fn removed_editor_waiting_to_close(&self, id: BookmarkId) -> bool {
        self.bookmarks.deferred_close.is_some()
            && self.editing_bookmark(id)
            && self.bookmarks().get(id).is_none()
    }

    /// Removes a bookmark or folder and offers Undo after storage accepts it.
    pub(crate) fn remove_bookmark_with_toast(&mut self, id: BookmarkId, tx: &mut Tx) {
        if self.removed_editor_waiting_to_close(id) {
            return;
        }
        match self.change_bookmarks(|bookmarks| bookmarks.remove_many(&[id].into())) {
            Ok(removed) => {
                let list = self.bookmarks.shared_list();
                self.show_bookmarks_removed(removed, self.bookmark_owner(), &list, tx);
                self.after_save(tx, move |state, tx| {
                    if state.editing_bookmark(id) {
                        state.close_editor_after_input(tx, move |state, _| {
                            if state.editing_bookmark(id) {
                                state.close_bookmark_editor();
                            }
                        });
                    }
                });
            }
            Err(error) => self.toasts.show(tx, error),
        }
    }

    /// Adds a folder to the end of `parent` and opens the editor to name it.
    pub(crate) fn add_bookmark_folder(&mut self, parent: BookmarkId, tx: &mut Tx) {
        if let Ok(id) =
            self.change_bookmarks(|bookmarks| bookmarks.add_folder(parent, "New Folder", now()))
        {
            let tab = self.browser.active_tab().map(Tab::id);
            self.after_editor_save(tx, None, move |state, tx| {
                if state.browser.active_tab().map(Tab::id) == tab {
                    state.name_new_bookmark_folder(parent, id, tx);
                }
            });
        }
    }

    pub(crate) fn move_bookmark(&mut self, id: BookmarkId, folder: BookmarkId, index: usize) {
        let _ = self.change_bookmarks(|bookmarks| bookmarks.move_to(id, folder, index));
    }

    /// The profile whose list [`Self::bookmarks`] is. A space whose profile the window has yet to
    /// follow still lists the window's.
    fn bookmark_owner(&self) -> ProfileId {
        if self.browser.private {
            self.browser.active_profile()
        } else {
            self.window_profile()
        }
    }

    /// Opens a bookmark in the active tab, or in a new one of the profile whose list holds it when
    /// asked to or when the active tab browses with another.
    pub(crate) fn open_bookmark(&mut self, id: BookmarkId, new_tab: bool, tx: &mut Tx) {
        let Some(url) = self
            .bookmarks()
            .get(id)
            .and_then(|bookmark| bookmark.url().map(str::to_owned))
        else {
            return;
        };
        self.bookmarks.open_folders.clear();
        self.bookmarks.sidebar_menu = false;
        let owner = self.bookmark_owner();
        let here = self
            .browser
            .active_tab()
            .filter(|tab| !new_tab && !tx.mods().cmd && tab.profile() == owner)
            .map(Tab::id);
        let result = match here {
            Some(tab) => self.navigate_to(tab, &url),
            None => self.open_tab_as(&url, owner).map(|tab| {
                if !tx.mods().cmd || tx.mods().shift {
                    self.activate(tab);
                }
            }),
        };
        match result {
            Ok(()) => {
                if here.is_some() {
                    self.omnibox.close();
                }
                tx.focus(crate::ui::viewport::focus_key(&self.browser), false);
            }
            Err(error) => self.bookmarks.error = Some(error.to_string()),
        }
    }

    /// Opens every link in a folder, each in a new background tab.
    pub(crate) fn open_bookmark_folder(&mut self, id: BookmarkId) {
        let urls: Vec<String> = self
            .bookmarks()
            .get(id)
            .map(|folder| {
                folder
                    .children()
                    .iter()
                    .filter_map(|child| child.url().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        self.bookmarks.open_folders.clear();
        self.bookmarks.sidebar_menu = false;
        let owner = self.bookmark_owner();
        for url in urls {
            let _ = self.open_tab_as(&url, owner);
        }
    }

    /// Opens the bookmark as a new tab among the Favourites.
    pub(crate) fn add_bookmark_to_favourites(&mut self, id: BookmarkId) {
        let Some(url) = self
            .bookmarks()
            .get(id)
            .and_then(|bookmark| bookmark.url().map(str::to_owned))
        else {
            return;
        };
        let was_blank = self.browser.active_tab().is_none();
        let open = self.browser.tabs().len();
        let added = self
            .open_tab_as(&url, self.bookmark_owner())
            .and_then(|tab| {
                let end = self
                    .browser
                    .section_tabs(TabSection::Favourite)
                    .filter(|other| other.id() != tab)
                    .count();
                self.browser
                    .move_tab_to(tab, TabSection::Favourite, end)
                    .inspect_err(|_| {
                        // Settings may have been open already, and stays.
                        if self.browser.tabs().len() > open {
                            if was_blank {
                                self.browser.show_no_tab();
                            }
                            self.browser.close_tab(tab);
                        }
                    })
            });
        if let Err(error) = added {
            self.bookmarks.error = Some(format!("Cannot add to Favourites: {error}"));
        }
    }

    fn navigate_to(&mut self, tab: TabId, url: &str) -> Result<(), crate::browser::Error> {
        if let Some(route) = elaris_session::internal::InternalRoute::parse(url) {
            return self.browser.navigate_internal(tab, route);
        }
        self.browser.navigate(tab, url)
    }
}

/// Opens the bookmarks page, or goes to the one already open.
pub(crate) fn open_bookmarks(state: &mut AppState, tx: &mut Tx) {
    state.dismiss_find();
    state.omnibox.close();
    let tab = state
        .browser
        .internal_tab(InternalPage::Bookmarks)
        .unwrap_or_else(|| {
            state
                .browser
                .open_tab(InternalPage::Bookmarks.address())
                .expect("valid built-in Bookmarks route")
        });
    state.activate_internal_tab(tab, tx);
    tx.focus(crate::ui::BOOKMARKS_SEARCH, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_and_edits_share_pixels_until_the_bookmark_address_changes() {
        let mut state = AppState::new(None);
        let mut other = AppState::new(None);
        other.bookmarks = BookmarksState::with_list(state.bookmarks.shared_list());
        let url = "https://first.example/";
        let icon = Favicon::new(2, 1, &[1, 2, 3, 255, 4, 5, 6, 240]).unwrap();
        let id = state
            .change_bookmarks(|bookmarks| {
                let id = bookmarks.add_link(BookmarkId::BAR, "First", url, 0)?;
                bookmarks.fill_details(url, None, Some(&icon));
                Ok(id)
            })
            .unwrap();
        let draw = |window: &AppState| {
            let bookmarks = window.bookmarks();
            let pixels = window.bookmark_icon(bookmarks.get(id).unwrap()).unwrap();
            pixels
                .with_rgba(|w, h, bytes| {
                    assert_eq!((w, h), (2, 1));
                    assert!(std::ptr::eq(bytes, icon.rgba.as_ref()));
                })
                .unwrap();
            pixels.signature()
        };
        let first = draw(&state);
        let second = draw(&other);
        state
            .change_bookmarks(|b| b.edit(id, "Renamed", None))
            .unwrap();
        other.poll_bookmarks();
        assert_eq!(draw(&state), first);
        assert_eq!(draw(&other), second);
        state
            .change_bookmarks(|b| b.edit(id, "New page", Some("https://other.example/")))
            .unwrap();
        other.poll_bookmarks();
        for window in [&state, &other] {
            assert!(!window.bookmarks.icons.borrow().contains_key(&id));
        }
    }

    #[test]
    fn deleting_a_folder_prunes_descendant_icons_in_every_window() {
        use elaris_core::bookmarks::Favicon;
        let mut state = AppState::new(None);
        let mut other = AppState::new(None);
        other.bookmarks =
            crate::app::bookmarks::BookmarksState::with_list(state.bookmarks.shared_list());
        let (folder, child, kept) = state
            .change_bookmarks(|bookmarks| {
                let folder = bookmarks.add_folder(BookmarkId::BAR, "Folder", 0)?;
                let nested = bookmarks.add_folder(folder, "Nested", 0)?;
                let child = bookmarks.add_link(nested, "Child", "https://child.example/", 0)?;
                let kept =
                    bookmarks.add_link(BookmarkId::BAR, "Kept", "https://kept.example/", 0)?;
                let icon = Favicon::new(1, 1, &[1, 2, 3, 255]).unwrap();
                bookmarks.fill_details("https://child.example/", None, Some(&icon));
                bookmarks.fill_details("https://kept.example/", None, Some(&icon));
                Ok((folder, child, kept))
            })
            .unwrap();
        for window in [&state, &other] {
            let bookmarks = window.bookmarks();
            assert!(
                window
                    .bookmark_icon(bookmarks.get(child).unwrap())
                    .is_some()
            );
            assert!(window.bookmark_icon(bookmarks.get(kept).unwrap()).is_some());
        }
        state.remove_bookmark(folder);
        other.poll_bookmarks();
        for window in [&state, &other] {
            assert!(!window.bookmarks.icons.borrow().contains_key(&child));
            assert!(window.bookmarks.icons.borrow().contains_key(&kept));
        }
    }
}
