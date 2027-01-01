// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn internal_pages_reject_find_requests() {
    let (mut browser, fake) = ready();
    let internal = browser.open_tab("elaris://settings").unwrap();
    assert_eq!(
        browser.find(internal, "settings"),
        Err(Error::InternalPage(internal))
    );
    assert_eq!(
        browser.find_next(internal),
        Err(Error::InternalPage(internal))
    );
    assert!(sent(&fake).is_empty());
}
