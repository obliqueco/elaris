// SPDX-License-Identifier: GPL-3.0-only

//! State for the Downloads page. Its filter belongs to the tab's route (`?q=`), so it deep-links,
//! restores and differs per tab; the text field here only mirrors it for editing.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use elaris_core::context::ProfileId;
use elaris_core::downloads::DownloadRef;
use elaris_session::internal::{InternalPage, InternalRoute};
use elaris_ui::{TextEdit, Tx};

use super::AppState;
use crate::browser::Browser;
use crate::tab::Tab;

pub(crate) enum Row {
    Active,
    Finished,
    Transfer(usize, DownloadRef),
}

pub(crate) struct Rows {
    filter: String,
    owner: ProfileId,
    revision: u64,
    private: bool,
    pub(crate) transfers: Vec<DownloadRef>,
    pub(crate) active: usize,
    pub(crate) version: u64,
}

impl Rows {
    fn new(browser: &Browser, filter: &str, revision: u64) -> Self {
        let (transfers, active) = browser.download_index(filter);
        let owner = browser.downloads_owner();
        let mut keys = DefaultHasher::new();
        (owner, active, &transfers).hash(&mut keys);
        Self {
            filter: filter.to_owned(),
            owner,
            revision,
            private: browser.private,
            transfers,
            active,
            version: keys.finish(),
        }
    }

    pub(crate) fn headings(&self) -> impl Iterator<Item = usize> + use<> {
        let active = self.active > 0;
        let finished = self.active < self.transfers.len();
        active
            .then_some(0)
            .into_iter()
            .chain(finished.then_some(self.active + usize::from(active)))
    }

    pub(crate) fn len(&self) -> usize {
        self.transfers.len() + self.headings().count()
    }

    pub(crate) fn row(&self, index: usize) -> Row {
        let first = usize::from(self.active > 0);
        if index < first {
            return Row::Active;
        }
        let offset = index - first;
        if offset == self.active {
            return Row::Finished;
        }
        let transfer = offset - usize::from(offset > self.active);
        Row::Transfer(transfer, self.transfers[transfer])
    }
}

#[derive(Default)]
pub(crate) struct DownloadsPage {
    pub(crate) input: TextEdit,
    all: RefCell<Option<Rc<Rows>>>,
    filtered: RefCell<Option<Rc<Rows>>>,
}

impl DownloadsPage {
    fn cache(&self, filter: &str) -> &RefCell<Option<Rc<Rows>>> {
        if filter.is_empty() {
            &self.all
        } else {
            &self.filtered
        }
    }

    pub(crate) fn rows(&self, browser: &Browser, filter: &str) -> Rc<Rows> {
        let filter = filter.trim();
        let revision = browser.download_index_revision();
        let mut cache = self.cache(filter).borrow_mut();
        if let Some(rows) = cache.as_ref()
            && rows.filter == filter
            && rows.owner == browser.downloads_owner()
            && rows.revision == revision
            && rows.private == browser.private
        {
            return Rc::clone(rows);
        }
        let rows = Rc::new(Rows::new(browser, filter, revision));
        *cache = Some(Rc::clone(&rows));
        rows
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.cache(self.input.text.trim())
            .borrow()
            .as_ref()
            .map_or(0, |rows| rows.len())
    }
}

impl AppState {
    /// The filter the active tab's Downloads route holds: what the page lists by.
    pub(crate) fn downloads_route_filter(&self) -> Option<&str> {
        let route = self.browser.active_tab()?.internal.as_ref()?;
        (route.page() == Some(InternalPage::Downloads)).then(|| route.query().unwrap_or_default())
    }

    /// Points the text field at the active tab's filter, which changes when the route does: Back,
    /// Forward, a deep link or switching tabs.
    pub(crate) fn sync_downloads_filter(&mut self) {
        let Some(filter) = self.downloads_route_filter() else {
            return;
        };
        if self.downloads_page.input.text.trim() != filter.trim() {
            let filter = filter.to_owned();
            self.downloads_page.input.replace_text(filter);
        }
    }

    pub(crate) fn downloads_filter_changed(&mut self, tx: &mut Tx) {
        let Some(id) = self.browser.active_tab().map(Tab::id) else {
            return;
        };
        let route =
            InternalRoute::filtered(InternalPage::Downloads, &self.downloads_page.input.text);
        self.browser.replace_internal(id, route);
        tx.instant();
        tx.scroll_to_instant(crate::ui::DOWNLOADS_SCROLL, 0.0, 0.0);
    }

    pub(crate) fn clear_downloads_filter(&mut self, tx: &mut Tx) {
        self.downloads_page.input.replace_text(String::new());
        self.downloads_filter_changed(tx);
        tx.focus(crate::ui::DOWNLOADS_SEARCH, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_core::downloads::{Download, DownloadId, Request};

    #[test]
    fn rows_of_one_profile_never_stand_in_for_anothers_at_the_same_revision() {
        let list = |url: &str| {
            let mut list = elaris_core::downloads::DownloadList::default();
            let id = DownloadId::next().unwrap();
            list.push(Download::pending(id, &Request::new(url), url.to_owned()));
            std::sync::Arc::new(std::sync::Mutex::new(list))
        };
        let mut browser = Browser::default();
        let page = DownloadsPage::default();
        browser.share_downloads(ProfileId::DEFAULT, list("https://home.example/a.zip"));
        let home = page.rows(&browser, "");
        let revision = browser.download_index_revision();

        let other = crate::profiles::other_profile_id();
        browser.share_downloads(other, list("https://work.example/b.zip"));
        assert_eq!(browser.download_index_revision(), revision);
        let work = page.rows(&browser, "");
        assert!(!Rc::ptr_eq(&home, &work));
        assert_ne!(home.version, work.version);
        assert!(Rc::ptr_eq(&work, &page.rows(&browser, "")));
    }
}
