// SPDX-License-Identifier: GPL-3.0-only

//! The browser's native settings page: a sidebar of categories and search beside the page.
//!
//! To add a category, write a module with its [`Entry`] statics, an `ENTRIES` list and a
//! `sections` function, and list it in [`CATEGORIES`]. Rows are built with [`row::setting`] from an
//! entry, so search and the page can't disagree.

mod about;
mod advanced;
mod appearance;
mod blocking;
mod bookmarks;
mod engines;
mod entry;
mod experimental;
mod general;
mod keyboard;

mod layout;
mod link_routes;
mod memory;
mod nav;
mod preview;
pub(crate) use preview::LayoutPreview;
mod privacy;
mod profiles;
mod results;
mod row;
mod search;
mod sharing;
mod shell;
mod sites;
mod style;
mod versions;
mod visual;
pub(in crate::ui) use visual::layout_sketch;

#[cfg(test)]
mod tests;

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, Tx, col, text};

use crate::app::AppState;
use crate::ui::icons;
use crate::ui::theme::{self, Theme};

use super::widgets;
use super::{PageAction, PageContext};
use elaris_session::internal::{InternalPage, InternalRoute};
use entry::{Category, Entry};
use nav::NavItem;

pub(super) const SCROLL: &str = "settings-scroll";
pub(crate) const ABOUT_CATEGORY: &str = "settings-about";
const KEYBOARD_CATEGORY: &str = "settings-keyboard";
const SECTION_PREFIX: &str = "settings-section-";

pub(super) const ACTIONS: &[PageAction] = &[
    PageAction {
        label: "Edit config.toml",
        enabled: |_| true,
        run: |state, _| state.open_config_file(),
    },
    PageAction {
        label: "Reload config.toml",
        enabled: |_| true,
        run: |state, _| state.reload_configuration(),
    },
];

static CATEGORIES: &[Category] = &[
    Category {
        nav: NavItem {
            key: "settings-general",
            title: "General",
            short: "General",
            icon: &icons::SETTINGS,
        },
        summary: "Set the default browser, startup options, downloads and Spaces.",
        entries: general::ENTRIES,
        sections: general::sections,
    },
    Category {
        nav: NavItem {
            key: "settings-appearance",
            title: "Appearance",
            short: "Style",
            icon: &icons::PALETTE,
        },
        summary: "Choose colours, fonts, window effects and how websites look.",
        entries: appearance::ENTRIES,
        sections: appearance::sections,
    },
    Category {
        nav: NavItem {
            key: layout::CATEGORY,
            title: "Tabs & sidebar",
            short: "Tabs",
            icon: &icons::SIDEBAR,
        },
        summary: "Arrange tabs and the address bar, and choose how tabs and links open.",
        entries: layout::ENTRIES,
        sections: layout::sections,
    },
    Category {
        nav: NavItem {
            key: "settings-search",
            title: "Search",
            short: "Search",
            icon: &icons::SEARCH,
        },
        summary: "Choose a default search engine and set up search keywords.",
        entries: engines::ENTRIES,
        sections: engines::sections,
    },
    Category {
        nav: NavItem {
            key: "settings-privacy",
            title: "Privacy & security",
            short: "Privacy",
            icon: &icons::LOCK,
        },
        summary: "Clear browsing data, send privacy requests and block ads and trackers.",
        entries: privacy::ENTRIES,
        sections: privacy::sections,
    },
    Category {
        nav: NavItem {
            key: "settings-sites",
            title: "Site settings",
            short: "Sites",
            icon: &icons::SITE_CONTROLS,
        },
        summary: "Set zoom and autoplay defaults, or review permissions for individual sites.",
        entries: sites::ENTRIES,
        sections: sites::sections,
    },
    Category {
        nav: NavItem {
            key: "settings-performance",
            title: "Performance",
            short: "Memory",
            icon: &icons::ACTIVITY,
        },
        summary: "Put inactive tabs to sleep and choose which sites stay awake.",
        entries: memory::ENTRIES,
        sections: memory::sections,
    },
    Category {
        nav: NavItem {
            key: "settings-bookmarks",
            title: "Bookmarks & import",
            short: "Import",
            icon: &icons::STAR,
        },
        summary: "Import bookmarks, tabs and history, or export bookmarks to a file.",
        entries: bookmarks::ENTRIES,
        sections: bookmarks::sections,
    },
    Category {
        nav: NavItem {
            key: KEYBOARD_CATEGORY,
            title: "Keyboard shortcuts",
            short: "Shortcuts",
            icon: &icons::KEYBOARD,
        },
        summary: "Find, change or reset keyboard shortcuts.",
        entries: keyboard::ENTRIES,
        sections: keyboard::sections,
    },
    Category {
        nav: NavItem {
            key: "settings-advanced",
            title: "Advanced",
            short: "Advanced",
            icon: &icons::SYSTEM,
        },
        summary: "Edit the configuration file or restore the default settings.",
        entries: advanced::ENTRIES,
        sections: advanced::sections,
    },
    Category {
        nav: NavItem {
            key: "settings-experimental",
            title: "Experimental",
            short: "Labs",
            icon: &icons::FLASK,
        },
        summary: "Try features that are still in development.",
        entries: experimental::ENTRIES,
        sections: experimental::sections,
    },
    Category {
        nav: NavItem {
            key: ABOUT_CATEGORY,
            title: "About",
            short: "About",
            icon: &icons::INFO,
        },
        summary: "Check the installed version of Elaris and look for updates.",
        entries: about::ENTRIES,
        sections: about::sections,
    },
];

#[cfg(test)]
pub(crate) fn settings_categories() -> impl Iterator<Item = &'static str> {
    CATEGORIES.iter().map(|category| category.nav.key)
}

/// The category a route's section names; General when it names none.
pub(crate) fn category_for(section: Option<&str>) -> &'static str {
    section
        .and_then(|slug| {
            CATEGORIES
                .iter()
                .find(|category| category.nav.key.strip_prefix("settings-") == Some(slug))
        })
        .map_or(CATEGORIES[0].nav.key, |category| category.nav.key)
}

/// The route that opens Settings at `category`.
pub(crate) fn route_for(category: &str) -> InternalRoute {
    let section = InternalPage::Settings
        .sections()
        .iter()
        .find(|slug| category.strip_prefix("settings-") == Some(**slug));
    InternalRoute::parse(&format!(
        "{}/{}",
        InternalPage::Settings.address(),
        section.copied().unwrap_or_default()
    ))
    .unwrap_or(InternalRoute::Page(InternalPage::Settings))
}

/// What the About category lists, for the standalone About page.
pub(super) fn about_sections(cx: &mut PageContext) -> Vec<El> {
    about::sections(cx)
}

pub(super) fn open_bookmark_import(state: &mut AppState, tx: &mut Tx) {
    crate::app::open_settings(state, tx);
    nav::open_category(state, "settings-bookmarks", tx);
}

pub(super) fn view(cx: &mut PageContext) -> El {
    let current = CATEGORIES
        .iter()
        .find(|category| category.nav.key == category_for(cx.route.section()))
        .unwrap_or(&CATEGORIES[0]);
    shell::shell(cx, current)
}

/// A settings section, keyed by its title so tests and focus can find it. Its rows pad
/// themselves, so each is a [`row::setting`] or another full row.
fn section(title: &str, hint: &str, theme: &Theme, rows: impl IntoIterator<Item = El>) -> El {
    section_content(title, hint, theme, None, settings_rows(theme, rows))
}

/// A section introduced by `entry`'s description under its heading, for a group whose rows
/// share one explanation. `caption` replaces the description when the state has more to say.
fn captioned_section(
    cx: &PageContext,
    title: &str,
    entry: &Entry,
    caption: Option<&str>,
    action: Option<El>,
    rows: impl IntoIterator<Item = El>,
) -> El {
    let caption = text(caption.unwrap_or(entry.description))
        .font(type_::BODY)
        .color(cx.theme.text_muted)
        .wrap();
    if let Some(action) = action {
        let header = widgets::section_heading_captioned(
            cx,
            style::section_icon(title),
            title,
            caption,
            action,
        );
        let key = entry.key();
        let glow = row::highlight(cx, &key, [0.0, space::S1])
            .map(|glow| glow.radius(theme::PAGE_GROUP_RADIUS));
        // The sidebar targets section/section-heading, while search targets the entry inside it.
        let heading = col()
            .key("section-heading")
            .w_full()
            .child(header.key(key).children(glow));
        return widgets::section_frame(cx.theme)
            .key(format!("{SECTION_PREFIX}{title}"))
            .child(heading)
            .child(settings_rows(cx.theme, rows));
    }
    section_content(
        title,
        "",
        cx.theme,
        None,
        col()
            .w_full()
            .gap(theme::PAGE_ROW_PADDING)
            .child(row::marked(cx, entry.key(), caption).px(theme::PAGE_GROUP_PADDING))
            .child(settings_rows(cx.theme, rows)),
    )
}

fn section_content(title: &str, hint: &str, theme: &Theme, action: Option<El>, content: El) -> El {
    let glyph = style::section_icon(title);
    let header = match action {
        Some(action) => widgets::section_heading_with(glyph, title, action, theme),
        None => widgets::section_heading(glyph, title, hint, theme),
    };
    widgets::section_frame(theme)
        .key(format!("{SECTION_PREFIX}{title}"))
        .child(header)
        .child(content)
}

/// Settings groups resize immediately when their contents change.
fn settings_rows(theme: &Theme, rows: impl IntoIterator<Item = El>) -> El {
    widgets::group(theme)
        .instant_changes()
        .children(widgets::padded_rows(theme, rows))
}
