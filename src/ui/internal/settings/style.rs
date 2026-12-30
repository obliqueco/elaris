// SPDX-License-Identifier: GPL-3.0-only

//! Icons for Settings sections.

use elaris_ui::Icon;

use crate::ui::icons;

pub(super) fn section_icon(title: &str) -> &'static Icon {
    match title {
        "Browser" | "Window" | "Dock" => &icons::SYSTEM,
        "Startup & quitting" => &icons::POWER,
        "Downloads" => &icons::DOWNLOAD,
        "Interface" => &icons::PALETTE,
        "Window effects" | "Layout" => &icons::LAYERS,
        "Websites" | "Saved site settings" | "Regional filters" => &icons::GLOBE,
        "Tabs" | "New tabs" | "Windows and tabs" | "Tab actions" => &icons::OPEN_TAB,
        "Tab positions" => &icons::GRID,
        "Spaces" => &icons::SPACES,
        "Page" | "Peek" => &icons::PAGE,
        "Navigation" => &icons::FORWARD,
        "Developer" => &icons::INSPECT,
        "Pinned tabs" => &icons::PIN,
        "Split view" => &icons::SPLIT_VIEW,
        "Links" => &icons::LINK,
        "Address bar" => &icons::SEARCH,
        "Custom engines" => &icons::GLOBE,
        "Search keywords" => &icons::KEYBOARD,
        "Browsing data" => &icons::HISTORY,
        "Website privacy" => &icons::LOCK,
        "Elaris Shields" | "Sites without protection" => &icons::SHIELD,
        "What to block" | "Ad filter sources" | "Custom filters" => &icons::FILTER,
        "Privacy notice" => &icons::INFO,
        "Help & feedback" => &icons::FEEDBACK,
        "Defaults" | "Configuration" | "Exceptions" => &icons::SLIDERS,
        "Memory Saver" => &icons::BED,
        "Import options" | "Bookmarks and history" => &icons::STAR,
        "Import from a browser" => &icons::DOWNLOAD,
        "Import from a file" | "Folders" => &icons::FOLDER,
        "Export" => &icons::OPEN,
        "Reset" => &icons::RELOAD,
        _ => super::CATEGORIES
            .iter()
            .find(|category| category.nav.title == title)
            .map_or(&icons::KEYBOARD, |category| category.nav.icon),
    }
}
