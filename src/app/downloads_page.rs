// SPDX-License-Identifier: GPL-3.0-only

//! State for the Downloads page. Its filter belongs to the tab's route (`?q=`), so it deep-links,
//! restores and differs per tab; the text field here only mirrors it for editing.

use std::cell::RefCell;
use std::rc::Rc;

use elaris_core::downloads::Download;
use elaris_session::internal::{InternalPage, InternalRoute};
use elaris_ui::{TextEdit, Tx};

use super::AppState;
use crate::browser::Browser;
use crate::tab::Tab;

/// Each row's place among the downloads and how many there are, for assistive technology; none
/// for headings.
pub(crate) type Positions = Vec<Option<(usize, Option<usize>)>>;

/// One row of the page's list: a heading or a download.
#[derive(Clone)]
pub(crate) enum Item {
    Heading(&'static str),
    Download(Download),
}

/// The list as last built, which rows are addressed in by index. Rebuilt when the filter or the
/// downloads change, from the view, so it never goes stale however the page was opened.
#[derive(Default)]
struct Cache {
    key: Option<(String, u64, bool)>,
    items: Vec<Item>,
    total: usize,
    active: usize,
    /// Rows that are headings.
    headings: Vec<usize>,
    /// Each row's place among the downloads, for assistive technology; none for headings.
    positions: Rc<Positions>,
}

#[derive(Default)]
pub(crate) struct DownloadsPage {
    pub(crate) input: TextEdit,
    cache: RefCell<Cache>,
}

impl DownloadsPage {
    /// Brings the list up to date with `filter` and the downloads, and returns how many downloads
    /// match and how many of those are in progress.
    pub(crate) fn refresh(&self, browser: &Browser, filter: &str) -> (usize, usize) {
        let key = (
            filter.trim().to_owned(),
            browser.download_revision(),
            browser.private,
        );
        let mut cache = self.cache.borrow_mut();
        if cache.key.as_ref() != Some(&key) {
            let found = browser.search_downloads(filter, usize::MAX);
            let finished = if browser.private {
                "This session"
            } else {
                "Earlier"
            };
            let (active, rest) = found.rows.split_at(found.active.min(found.rows.len()));
            cache.items.clear();
            for (heading, rows) in [("In progress", active), (finished, rest)] {
                if !rows.is_empty() {
                    cache.items.push(Item::Heading(heading));
                    cache.items.extend(rows.iter().cloned().map(Item::Download));
                }
            }
            (cache.total, cache.active) = (found.total, found.active);
            let mut place = 0;
            let (mut headings, mut positions) = (Vec::new(), Vec::new());
            for (index, item) in cache.items.iter().enumerate() {
                positions.push(match item {
                    Item::Heading(_) => {
                        headings.push(index);
                        None
                    }
                    Item::Download(_) => {
                        place += 1;
                        Some((place, Some(found.total)))
                    }
                });
            }
            (cache.headings, cache.positions) = (headings, Rc::new(positions));
            cache.key = Some(key);
        }
        (cache.total, cache.active)
    }

    pub(crate) fn len(&self) -> usize {
        self.cache.borrow().items.len()
    }

    pub(crate) fn item(&self, index: usize) -> Option<Item> {
        self.cache.borrow().items.get(index).cloned()
    }

    pub(crate) fn heading_rows(&self) -> Vec<usize> {
        self.cache.borrow().headings.clone()
    }

    pub(crate) fn positions(&self) -> Rc<Positions> {
        Rc::clone(&self.cache.borrow().positions)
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
