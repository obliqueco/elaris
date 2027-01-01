// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::tab::TabSection;

#[test]
fn private_windows_keep_no_favourites_or_pinned_tabs() {
    let mut browser = Browser {
        private: true,
        ..Default::default()
    };
    let tab = browser.open_tab("a.example").unwrap();
    for section in [TabSection::Favourite, TabSection::Pinned] {
        assert_eq!(
            browser.move_tab_to(tab, section, 0),
            Err(Error::PrivateSection)
        );
    }
    assert_eq!(
        browser.tab(tab).map(Tab::section),
        Some(TabSection::Regular)
    );
}
