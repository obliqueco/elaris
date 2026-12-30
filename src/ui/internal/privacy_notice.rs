// SPDX-License-Identifier: GPL-3.0-only

//! A concise, in-browser notice describing Elaris's data practices.

use elaris_ui::tok::type_;
use elaris_ui::{Icon, col, text};

use crate::ui::{components::widgets, icons, theme};

use super::PageContext;
use super::layout::PageLayout;

const SECTIONS: &[(&Icon, &str, &[&str])] = &[
    (
        &icons::SYSTEM,
        "On this device",
        &[
            "Elaris saves your history, open tabs, bookmarks, settings, site permissions and download records on this device. Ladybird, the web engine, keeps cookies and cached files separate for each container.",
            "In Settings → Privacy & security → Clear browsing data, you can remove visits, site data, cached files and download history. Clearing download history keeps the files you downloaded. You can remove bookmarks and reset settings separately.",
        ],
    ),
    (
        &icons::LOCK,
        "Private windows",
        &[
            "Elaris doesn’t save private visits in History or reopen private tabs when you restart. Spaces that share history also share a private session. Closing its last private window clears private cookies, site storage and the private download list. Shields also forgets which parts of pages you chose to hide in private windows.",
            "Bookmarks and downloaded files stay on your device. Private browsing doesn’t hide your activity from websites, your network or your internet provider.",
        ],
    ),
    (
        &icons::GLOBE,
        "Websites and search",
        &[
            "Elaris and Ladybird request content from the sites you visit and the services they embed. Those services receive your IP address and other details of the request.",
            "Your selected search provider receives your search terms when you submit a search or choose a search suggestion in the address bar. Elaris doesn’t send what you type for remote autocomplete.",
            "When you view bookmarks in a regular window, Elaris may load bookmarked pages in the background to get missing titles or icons. Private windows skip this step.",
        ],
    ),
    (
        &icons::SHIELD,
        "Privacy controls",
        &[
            "By default, Elaris sends the Global Privacy Control signal to ask websites not to sell or share your personal information. To turn it off, go to Settings → Privacy & security → Website privacy in a regular window using the original container. Restart Elaris to apply the change to all Spaces and private windows.",
            "Elaris Shields updates enabled filter lists daily and checks requests on this device. The optional log of blocked hosts stays in memory for the current page only. It isn’t available in private windows.",
        ],
    ),
    (
        &icons::FEEDBACK,
        "Diagnostics and feedback",
        &[
            "Elaris doesn’t use telemetry, analytics or automatic crash reporting. Feedback you submit creates a public GitHub issue. Only share details you’re comfortable making public. Don’t attach history or session files.",
            "This notice covers the current alpha and may change as Elaris develops. You can ask privacy questions or report concerns at github.com/obliqueco/elaris/issues.",
        ],
    ),
];

pub(super) fn view(cx: &mut PageContext) -> PageLayout {
    let sections = SECTIONS.iter().map(|(glyph, title, paragraphs)| {
        let copy = widgets::group(cx.theme)
            .padding(theme::PAGE_GROUP_PADDING)
            .gap(theme::PAGE_GROUP_PADDING)
            .children(paragraphs.iter().map(|paragraph| {
                text(*paragraph)
                    .max_w(theme::PAGE_READING_WIDTH)
                    .font(type_::BODY.lh(20.0))
                    .color(cx.theme.text)
                    .wrap_anywhere()
                    .selectable(true)
            }));
        widgets::section(
            format!("privacy-section-{title}"),
            glyph,
            title,
            cx.theme,
            copy,
        )
    });

    PageLayout::new(
        "privacy-notice-scroll",
        col().w_full().gap(theme::PAGE_GROUP_GAP).children(sections),
    )
}
