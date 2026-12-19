// SPDX-License-Identifier: GPL-3.0-only

//! Ordinary tabs stay blank. Private tabs explain what persists.

use crate::ui::{components::widgets, icons};
use elaris_ui::{El, el};

pub(super) fn view(cx: &mut super::PageContext) -> El {
    let theme = cx.theme;
    let page = el().key("new-tab-page").w_full().h_full();
    if !cx.state.browser.private {
        return page;
    }
    let detail = "Pages you visit here won’t appear in History. Bookmarks and downloaded files stay on this device.";
    page.center().child(widgets::message(
        &icons::LOCK,
        "Private browsing",
        detail,
        theme,
    ))
}
