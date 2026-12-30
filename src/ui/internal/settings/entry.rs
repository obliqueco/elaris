// SPDX-License-Identifier: GPL-3.0-only

//! The registry every Settings row renders from, and search reads.
//!
//! A setting can use a shorter label under a section heading. Search results and accessible
//! names use the full title, which also makes sense on its own.

use crate::app::AppState;
use elaris_ui::El;

use super::PageContext;
use super::nav::NavItem;

/// One searchable setting.
pub(crate) struct Entry {
    /// Names the row's key (`setting-{id}`) and the target of a search result.
    pub(super) id: &'static str,
    pub(super) title: &'static str,
    /// The label beside the control, where the section heading already gives context.
    pub(super) row_title: &'static str,
    pub(super) description: &'static str,
    /// Words a user might type that the title and description don't contain.
    pub(super) keywords: &'static [&'static str],
    /// Whether the row is on its page now. A row that depends on another setting hides with it,
    /// and search skips it.
    pub(super) visible: fn(&AppState) -> bool,
}

impl Entry {
    pub(super) const fn new(
        id: &'static str,
        title: &'static str,
        description: &'static str,
    ) -> Self {
        Self {
            id,
            title,
            row_title: title,
            description,
            keywords: &[],
            visible: always,
        }
    }

    pub(super) const fn row_title(mut self, title: &'static str) -> Self {
        self.row_title = title;
        self
    }

    pub(super) const fn keywords(mut self, keywords: &'static [&'static str]) -> Self {
        self.keywords = keywords;
        self
    }

    pub(super) const fn when(mut self, visible: fn(&AppState) -> bool) -> Self {
        self.visible = visible;
        self
    }

    /// The key of the row that shows this entry.
    pub(super) fn key(&self) -> String {
        format!("setting-{}", self.id)
    }
}

fn always(_: &AppState) -> bool {
    true
}

/// A page of Settings: its place in the navigation, its entries and its sections.
pub(super) struct Category {
    pub(super) nav: NavItem,
    /// Accessible description of the page's heading.
    pub(super) summary: &'static str,
    pub(super) entries: &'static [&'static Entry],
    pub(super) sections: fn(&mut PageContext) -> Vec<El>,
}
