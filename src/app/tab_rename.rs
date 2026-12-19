// SPDX-License-Identifier: GPL-3.0-only

//! Renaming a tab from its inline name field. The name replaces the page's title wherever the
//! interface shows the tab, and the session keeps it.

use elaris_ui::{TextEdit, Tx};

use super::AppState;
use crate::tab::TabId;

/// The key of a tab's inline name field.
pub(crate) fn rename_key(tab: TabId) -> String {
    format!("tab-name-{}", tab.raw())
}

impl AppState {
    /// Opens `tab`'s inline name field with its sidebar label selected, saving any rename in
    /// progress. Focus shows as the change that opened it says: a rename the keys started hands
    /// focus back to the tab with its ring when the field closes, one the pointer started doesn't.
    pub(crate) fn start_tab_rename(&mut self, tab: TabId, tx: &mut Tx) {
        self.commit_tab_rename();
        let Some(name) = self.browser.tab(tab).map(|found| found.label().to_owned()) else {
            return;
        };
        let mut input = TextEdit::new(name.clone());
        input.anchor = 0;
        input.focus = input.text.len();
        self.tab_name_input = input;
        self.tab_name_start = name;
        self.renaming_tab = Some(tab);
        let ring = tx.by_keys();
        tx.focus(rename_key(tab), ring);
    }

    /// Names the tab being renamed from its field. A blank name gives the tab back its page's
    /// title. A field left as it opened names nothing, so a page title keeps updating even if
    /// the page changed it while the field was open.
    pub(crate) fn commit_tab_rename(&mut self) {
        let Some(tab) = self.renaming_tab.take() else {
            return;
        };
        let input = std::mem::take(&mut self.tab_name_input);
        if input.text.trim() != std::mem::take(&mut self.tab_name_start).trim() {
            self.browser.rename_tab(tab, &input.text);
        }
    }

    pub(crate) fn cancel_tab_rename(&mut self) {
        self.renaming_tab = None;
        self.tab_name_input = TextEdit::default();
        self.tab_name_start.clear();
    }
}
