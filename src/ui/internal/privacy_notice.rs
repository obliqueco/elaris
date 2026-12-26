// SPDX-License-Identifier: GPL-3.0-only

//! A concise, in-browser notice describing Elaris's data practices.

use elaris_ui::tok::type_;
use elaris_ui::{col, text};

use crate::ui::{icons, theme};

use super::PageContext;
use super::layout::PageLayout;

const SECTIONS: &[(&str, &[&str])] = &[
    (
        "Data stored on this device",
        &[
            "Elaris stores browsing history, open tabs, bookmarks, settings, website permission choices, and download records in your local application data. Ladybird keeps website data such as cookies and cache in the browser profile.",
            "History, settings, bookmarks, and completed download records can be removed from the browser. Use Settings → Privacy & security → Clear browsing data to clear browsing data and site data.",
        ],
    ),
    (
        "Data sent to websites and providers",
        &[
            "When you visit a website, Elaris and Ladybird make network requests to that site and its embedded resources. The site receives the request data needed to provide its content, such as your IP address and browser request details.",
            "By default, Elaris sends Global Privacy Control to ask websites not to sell or share your personal information. You can turn it off under Settings → Privacy & security → Website privacy in the default profile. Restart Elaris to apply the change to all profiles and private windows.",
            "When you show bookmarks in an ordinary window, Elaris may load bookmarked pages in the background to fill in missing titles or icons. Private windows do not do this.",
            "Search terms entered in the address bar are sent to your selected search provider when you choose a search suggestion or submit the search. If you turn on search suggestions, what you type is also sent to that provider as you type, except in private windows. This is off by default.",
            "Elaris Shields refreshes enabled filter lists daily. Requests are checked locally. The optional blocked-host log stays in memory for the current page and is unavailable in private windows.",
        ],
    ),
    (
        "Private windows",
        &[
            "Private windows do not add visits to saved history or save their tabs in session restore. Their cookies and site storage are held in a temporary private session that is cleared when the last private window closes.",
            "Private browsing does not hide your activity from websites, your network, or your internet provider. Files you download are kept on disk, even after the private session closes.",
        ],
    ),
    (
        "Diagnostics and contact",
        &[
            "Elaris does not use telemetry, analytics, or automatic crash reporting. If you report a problem, include only diagnostic details you are comfortable sharing; do not attach history or session files.",
            "This notice describes the current alpha and may change as Elaris develops. Report privacy questions or concerns at github.com/obliqueco/elaris/issues.",
        ],
    ),
];

pub(super) fn view(cx: &mut PageContext) -> PageLayout {
    // A notice is read, not scanned: prose sits straight on the page under its headings, at a
    // comfortable line length, rather than inside grouped surfaces.
    let sections = SECTIONS.iter().map(|(title, paragraphs)| {
        col()
            .key(format!("privacy-section-{title}"))
            .w_full()
            .gap(theme::PAGE_GROUP_PADDING)
            .child(
                text(*title)
                    .font(theme::PAGE_SECTION_TITLE)
                    .color(cx.theme.text)
                    .role("heading"),
            )
            .children(paragraphs.iter().map(|paragraph| {
                text(*paragraph)
                    .font(type_::BODY)
                    .color(cx.theme.text)
                    .wrap()
                    .selectable(true)
            }))
    });

    PageLayout::new(
        "privacy-notice-scroll",
        &icons::LOCK,
        col()
            .w_full()
            .max_w(theme::PAGE_READING_WIDTH)
            .gap(theme::PAGE_SECTION_GAP)
            .children(sections),
    )
    .description("What Elaris keeps on this device, and what it sends.")
}
