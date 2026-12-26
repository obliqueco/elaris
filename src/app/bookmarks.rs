// SPDX-License-Identifier: GPL-3.0-only

//! Bookmarks for every window: one list the process shares and saves, the editor the star opens,
//! and opening a bookmark. Bookmarks are saved links, apart from Favourites, which are live tabs;
//! a bookmark can be added to Favourites, and a tab bookmarked.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use elaris_ui::{TextEdit, Tx};

use super::AppState;
use crate::browser::Polled;
use crate::tab::{Tab, TabId, TabSection};
use elaris_core::bookmarks::{Bookmark, BookmarkId, Bookmarks, Error, Favicon};
use elaris_core::context::ProfileId;
use elaris_session::internal::InternalPage;

mod page;
mod selection;
pub(crate) use page::Rows;
pub(crate) use selection::{DropPosition, SelectionDialog};

pub(crate) type SharedBookmarks = Arc<BookmarkList>;

pub(crate) struct BookmarkList {
    bookmarks: Mutex<Bookmarks>,
    /// Counts changes to this list, so every window of its profile redraws after one.
    revision: AtomicU64,
    reload_revision: AtomicU64,
    ready: std::sync::atomic::AtomicBool,
    /// Pages fetched this run for their title and icon, by the window that fetched each. Each is
    /// fetched once, until a bookmark is moved to it.
    fetched: Mutex<std::collections::HashMap<String, u64>>,
}

impl Default for BookmarkList {
    fn default() -> Self {
        Self {
            bookmarks: Mutex::default(),
            revision: AtomicU64::default(),
            reload_revision: AtomicU64::default(),
            ready: std::sync::atomic::AtomicBool::new(true),
            fetched: Mutex::default(),
        }
    }
}

impl BookmarkList {
    fn fetched_pages(&self) -> MutexGuard<'_, std::collections::HashMap<String, u64>> {
        self.fetched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Bookmarks> {
        self.bookmarks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    /// Tells every window of the profile to redraw, and returns the new revision.
    fn changed(&self) -> u64 {
        let revision = self.revision.fetch_add(1, Ordering::Relaxed) + 1;
        crate::engine::wake_all_windows();
        revision
    }

    /// Commit a user edit only after storage accepts it, so a conflict leaves the live list intact.
    fn change<T>(
        &self,
        storage: Option<&crate::storage::Storage>,
        change: impl FnOnce(&mut Bookmarks) -> Result<T, Error>,
    ) -> Result<T, String> {
        if storage.is_some() && !self.ready.load(Ordering::Acquire) {
            return Err(BOOKMARKS_LOADING.to_owned());
        }
        let mut bookmarks = self.lock();
        let mut updated = bookmarks.clone();
        let value = change(&mut updated).map_err(|error| error.to_string())?;
        if let Some(storage) = storage {
            storage.save_bookmarks(updated.encode_toml())?;
        }
        *bookmarks = updated;
        Ok(value)
    }
}

const BOOKMARKS_LOADING: &str = "Bookmarks are still loading.";
const PROFILE_UNAVAILABLE: &str = "This profile cannot be opened.";

#[derive(Default)]
pub(crate) struct BookmarksState {
    list: SharedBookmarks,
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
        *self.lock() = bookmarks;
        self.ready.store(true, Ordering::Release);
        self.revision.fetch_add(1, Ordering::Release);
        crate::engine::wake_all_windows();
    }
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl BookmarksState {
    #[cfg(test)]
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

    pub(crate) fn bookmarks(&self) -> MutexGuard<'_, Bookmarks> {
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

    /// Whether another window changed the bookmarks since this one last drew them.
    pub(super) fn poll_bookmarks(&mut self) -> bool {
        let reload = self.bookmarks.list.reload_revision.load(Ordering::Relaxed);
        if std::mem::replace(&mut self.bookmarks.seen_reload, reload) != reload {
            // The replacement uses fresh IDs; discard views and editors tied to the old tree.
            self.bookmarks.editor = None;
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
        if self.bookmarks_ready() && self.bookmarks.error.as_deref() == Some(BOOKMARKS_LOADING) {
            self.bookmarks.error = None;
        }
        if changed {
            self.prune_bookmark_icons();
        }
        changed
    }

    fn prune_bookmark_icons(&self) {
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
            let mut bookmarks = self.bookmarks();
            storage
                .reload_bookmarks(bookmarks.clone())
                .map(|replacement| {
                    *bookmarks = replacement;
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
        self.bookmarks.seen = self.bookmarks.list.changed();
        self.prune_bookmark_icons();
    }

    /// Changes the window's bookmarks, or keeps why they could not change in the page's error.
    pub(super) fn change_bookmarks<T>(
        &mut self,
        change: impl FnOnce(&mut Bookmarks) -> Result<T, Error>,
    ) -> Option<T> {
        match self.bookmarks.list.change(self.storage.as_deref(), change) {
            Ok(value) => {
                self.bookmarks.error = None;
                self.bookmarks_changed();
                Some(value)
            }
            Err(error) => {
                self.bookmarks.error = Some(error);
                None
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn bookmark_tab(&mut self, tab: TabId, edit: bool) {
        let _ = self.bookmark_tab_change(tab, edit);
    }

    /// Bookmarks the tab in the Bookmarks Bar of its own profile, or finds its bookmark; and with
    /// `edit`, opens the editor on it when that profile is the window's. Returns whether it added
    /// one, or what to tell someone whose bookmark belongs to another profile.
    fn bookmark_tab_change(&mut self, tab: TabId, edit: bool) -> Result<bool, String> {
        let Some((title, url, profile)) = self
            .browser
            .tab(tab)
            .filter(|tab| !tab.is_internal() && !tab.url.is_empty() && tab.url != "about:blank")
            .map(|tab| (tab.title.trim().to_owned(), tab.url.clone(), tab.profile()))
        else {
            return Ok(false);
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
                return Err("This page is already bookmarked in its profile.".to_owned());
            }
            list.change(Some(owner.storage()), add)?;
            list.changed();
            return Ok(true);
        }
        let existing = self.bookmarks().find_url(&url).map(|bookmark| bookmark.id);
        let added = existing.is_none();
        let Some(id) = existing.or_else(|| self.change_bookmarks(add)) else {
            return Ok(false);
        };
        if edit {
            self.edit_bookmark(id, BookmarkEditorOrigin::Address);
        }
        Ok(added)
    }

    /// Bookmarks a tab and confirms a new bookmark.
    pub(crate) fn bookmark_tab_with_toast(&mut self, tab: TabId, edit: bool, tx: &mut Tx) {
        match self.bookmark_tab_change(tab, edit) {
            Ok(true) => self.toasts.show(tx, "Bookmark added"),
            Ok(false) => {}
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
                list.change(Some(owner.storage()), |bookmarks| {
                    let id = bookmarks.find_url(url).ok_or(Error::NotFound)?.id;
                    bookmarks.remove(id)
                })
                .map(|_| list.changed())
            }
        };
        match removed {
            Ok(_) => self.toasts.show(tx, "Bookmark removed"),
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
        let mut found: Vec<(String, Option<String>, Option<Favicon>)> = polled
            .fetched
            .iter()
            .filter(|fetch| fetch.profile == self.window_profile())
            .map(|fetched| {
                (
                    fetched.url.clone(),
                    fetched.title.clone(),
                    fetched.favicon.clone(),
                )
            })
            .collect();
        // Tabs only gain titles and icons in polls that changed something.
        if polled.changed {
            let bookmarks = self.bookmarks();
            let needed: std::collections::HashSet<_> = bookmarks
                .links()
                .filter(|link| link.missing_details())
                .filter_map(Bookmark::url)
                .collect();
            let profile = self.window_profile();
            for tab in self.browser.tabs() {
                if tab.loading || tab.is_internal() || tab.profile() != profile {
                    continue;
                }
                if needed.contains(tab.url.as_str()) {
                    let favicon = tab
                        .favicon_data
                        .as_ref()
                        .and_then(|icon| Favicon::new(icon.width, icon.height, icon.rgba()));
                    let title = (!tab.title.trim().is_empty()).then(|| tab.title.clone());
                    if title.is_some() || favicon.is_some() {
                        found.push((tab.url.clone(), title, favicon));
                    }
                }
            }
        }
        let mut changed = false;
        if !found.is_empty() {
            {
                let mut bookmarks = self.bookmarks();
                for (url, title, favicon) in &found {
                    changed |= bookmarks.fill_details(url, title.as_deref(), favicon.as_ref());
                }
                if changed
                    && let Some(storage) = &self.storage
                    && let Err(error) = storage.save_bookmark_details(bookmarks.encode_toml())
                {
                    elaris_core::log::error!("storage", "cannot save bookmark details: {error}");
                }
            }
            if changed {
                self.bookmarks_changed();
            }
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
        let wanted = self.bookmarks_on_show();
        if wanted.is_empty() {
            return;
        }
        let mut fetched = self.bookmarks.list.fetched_pages();
        for url in wanted {
            if !fetched.contains_key(&url) && self.browser.fetch_page(&url) {
                fetched.insert(url, self.window_id);
                if !self.browser.can_fetch_page() {
                    break;
                }
            }
        }
    }

    /// Lets another window fetch the pages this closing window was still fetching.
    pub(super) fn release_bookmark_fetches(&self) {
        let mut fetched = self.bookmarks.list.fetched_pages();
        let mut released = false;
        for url in self.browser.fetch_urls() {
            if fetched.get(url) == Some(&self.window_id) {
                fetched.remove(url);
                released = true;
            }
        }
        drop(fetched);
        if released {
            crate::engine::wake_all_windows();
        }
    }

    /// The addresses of links on show in the sidebar's menu or the bookmarks page that
    /// still lack a title or icon.
    fn bookmarks_on_show(&self) -> Vec<String> {
        let bar_visible = self.horizontal_tabs()
            && self.settings.bookmarks_bar
            && self.browser.fullscreen_tab().is_none();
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
        if menu_open || bar_visible {
            shown.extend(bookmarks.bar());
        }
        if let Some(folder) = self
            .bookmarks
            .open_folders
            .last()
            .and_then(|id| bookmarks.get(*id))
        {
            shown.extend(folder.children());
        }
        if on_page {
            let query = self.bookmarks.page.search.text.trim();
            if query.is_empty() {
                if let Some(folder) = bookmarks.get(self.bookmarks.page.folder) {
                    shown.extend(folder.children());
                }
            } else {
                shown.extend(bookmarks.search(query));
            }
        }
        shown
            .into_iter()
            .filter(|bookmark| bookmark.missing_details())
            .filter_map(|bookmark| bookmark.url().map(str::to_owned))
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
        let Some(folder) = self.change_bookmarks(|bookmarks| {
            let folder = bookmarks.add_folder(BookmarkId::OTHER, "Saved Tabs", added)?;
            for (title, url) in &pages {
                bookmarks.add_link(folder, title, url, added)?;
            }
            Ok(folder)
        }) else {
            return;
        };
        let count = pages.len();
        let message = if count == 1 {
            "1 tab bookmarked".to_owned()
        } else {
            format!("{count} tabs bookmarked")
        };
        self.toasts.show(tx, message);
        open_bookmarks(self, tx);
        self.name_new_bookmark_folder(BookmarkId::OTHER, folder, tx);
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
        self.bookmarks.editor = Some(editor);
    }

    /// Saves the editor's name, address and folder, and closes it.
    pub(crate) fn save_bookmark_editor(&mut self) {
        self.save_bookmark_editor_change();
    }

    fn save_bookmark_editor_change(&mut self) -> bool {
        let Some(editor) = self.bookmarks.editor.take() else {
            return false;
        };
        let url = editor.url.text.trim().to_owned();
        let saved = self.change_bookmarks(|bookmarks| {
            let old_url = bookmarks
                .get(editor.id)
                .ok_or(Error::NotFound)?
                .url()
                .map(str::to_owned);
            let new_url = (old_url.is_some() && !url.is_empty()).then_some(url.as_str());
            bookmarks.edit(editor.id, &editor.title.text, new_url)?;
            if bookmarks.parent(editor.id).map(|(folder, _)| folder) != Some(editor.folder) {
                bookmarks.move_to(editor.id, editor.folder, usize::MAX)?;
            }
            Ok(new_url.is_some_and(|new_url| old_url.as_deref() != Some(new_url)))
        });
        match saved {
            // Its new page may have been fetched for another bookmark, or for this one before.
            Some(true) => {
                self.bookmarks.list.fetched_pages().remove(&url);
            }
            Some(false) => {}
            None => self.bookmarks.editor = Some(editor),
        }
        saved.is_some()
    }

    /// Saves the editor and confirms that the bookmark was saved.
    pub(crate) fn save_bookmark_editor_with_toast(&mut self, tx: &mut Tx) {
        if self.save_bookmark_editor_change() {
            self.toasts.show(tx, "Bookmark saved");
        }
    }

    pub(crate) fn close_bookmark_editor(&mut self) {
        self.bookmarks.editor = None;
    }

    #[cfg(test)]
    pub(crate) fn remove_bookmark(&mut self, id: BookmarkId) {
        self.remove_bookmark_change(id);
    }

    fn remove_bookmark_change(&mut self, id: BookmarkId) -> bool {
        let removed = self
            .change_bookmarks(|bookmarks| bookmarks.remove(id))
            .is_some();
        if removed
            && self
                .bookmarks
                .editor
                .as_ref()
                .is_some_and(|editor| editor.id == id)
        {
            self.bookmarks.editor = None;
        }
        removed
    }

    /// Removes a bookmark and confirms the change.
    pub(crate) fn remove_bookmark_with_toast(&mut self, id: BookmarkId, tx: &mut Tx) {
        if self.remove_bookmark_change(id) {
            self.toasts.show(tx, "Bookmark removed");
        }
    }

    /// Adds a folder to the end of `parent` and opens the editor to name it.
    pub(crate) fn add_bookmark_folder(&mut self, parent: BookmarkId, tx: &mut Tx) {
        if let Some(id) =
            self.change_bookmarks(|bookmarks| bookmarks.add_folder(parent, "New Folder", now()))
        {
            self.name_new_bookmark_folder(parent, id, tx);
        }
    }

    pub(crate) fn move_bookmark(&mut self, id: BookmarkId, folder: BookmarkId, index: usize) {
        self.change_bookmarks(|bookmarks| bookmarks.move_to(id, folder, index));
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
            Ok(()) => tx.focus(crate::ui::viewport::focus_key(&self.browser), false),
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
