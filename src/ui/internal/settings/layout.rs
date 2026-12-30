// SPDX-License-Identifier: GPL-3.0-only

//! Tabs & sidebar. Each row names the part of the sample window it affects.

use elaris_core::settings::{
    AddressBarPosition, BookmarksBar, CompactToolbarStyle, NewTabPosition, NewTabTarget, PeekClick,
    PinnedClose, SidebarSide, TabLayout,
};
use elaris_ui::tok::space;
use elaris_ui::{El, text};
use elaris_ui_kit::SegmentedControl;

use crate::app::AppState;
use crate::ui::components::menu::Dropdown;
use crate::ui::components::widgets;
use crate::ui::internal::PageContext;
use crate::ui::theme;

use super::entry::Entry;
use super::preview::{self, Part};
use super::row::{preference, setting};

pub(super) const CATEGORY: &str = "settings-layout";
const POSITION: Entry = Entry::new("browser-layout", "Tab position (sidebar or top tabs)", "")
    .row_title("Tab position")
    .keywords(&[
        "browser layout",
        "horizontal",
        "dynamic",
        "vertical",
        "preset",
        "sidebar",
        "top",
    ]);
const ADDRESS_BAR: Entry = Entry::new("address-bar", "Address bar", "").keywords(&[
    "position", "omnibox", "url", "compact", "toolbar", "sidebar", "below", "beside",
]);
const COMPACT_TOOLBAR_STYLE: Entry = Entry::new("compact-toolbar-style", "Compact toolbar", "")
    .keywords(&["floating", "docked", "address bar", "scroll", "shrink"])
    .when(AppState::compact_toolbar);
const SIDEBAR_SIDE: Entry = Entry::new("sidebar-position", "Sidebar position", "")
    .keywords(&["left", "right", "edge"])
    .when(vertical);
const NEW_TAB_BUTTON: Entry = Entry::new("new-tab-button", "New Tab button", "")
    .keywords(&[
        "plus", "add tab", "top", "bottom", "above", "below", "hidden",
    ])
    .when(vertical);
const SPACE_NAME: Entry = Entry::new("show-space-name", "Show the space name", "")
    .keywords(&["menu", "sidebar"])
    .when(vertical);
const HIDDEN_SIDEBAR: Entry = Entry::new(
    "hidden-sidebar",
    "Keep the address bar when the sidebar is hidden",
    "",
)
.keywords(&["collapse", "toolbar", "full window", "reveal"])
.when(|state| vertical(state) && state.settings.address_bar == AddressBarPosition::Sidebar);
const BOOKMARKS_BAR: Entry = Entry::new("bookmarks-bar", "Bookmarks bar", "")
    .keywords(&["show", "hide", "new tab", "favorites", "favourites"])
    .when(AppState::horizontal_tabs);
const CONNECTED_TABS: Entry = Entry::new(
    "horizontal-connected-tabs",
    "Connect tabs to the toolbar",
    "",
)
.keywords(&[
    "tab style",
    "connected",
    "chrome",
    "rounded",
    "shape",
    "horizontal",
    "separate",
    "edge to edge",
])
.when(two_rows);
const EMPTY_STRIP: Entry = Entry::new(
    "show-tab-strip-when-empty",
    "Show the tab strip in empty windows (off for Dynamic)",
    "",
)
.row_title("Show the tab strip in empty windows")
.keywords(&["horizontal", "hide"])
.when(two_rows);

const AUTO_ARCHIVE: Entry = Entry::new(
    "auto-archive",
    "Archive inactive tabs",
    "Pinned tabs, folders, splits and tabs playing audio stay open.",
)
.keywords(&[
    "automatically",
    "cleanup",
    "idle",
    "history",
    "tabs you haven’t used",
    "tabs you haven't used",
]);
const LAST_TAB: Entry = Entry::new("close-last-tab", "When closing the last tab", "")
    .keywords(&["quit", "window", "new tab", "keep open", "horizontal"])
    .when(AppState::horizontal_tabs);
const NEW_TAB_OPENS: Entry = Entry::new(
    "new-tab-opens",
    "New tab opens",
    "Show the command bar on the current page or in a new tab.",
)
.keywords(&["command bar", "new tab page", "blank", "omnibox"])
.when(vertical);
const FOLDER_DELETE: Entry = Entry::new(
    "confirm-folder-delete",
    "Ask before deleting a folder with tabs",
    "",
)
.keywords(&["confirm", "close"]);
const SPLIT_LIMIT: Entry = Entry::new(
    "split-view-limit",
    "Split view panes",
    "The most pages that can share a tab.",
)
.keywords(&["maximum", "limit", "grid", "side by side"]);
const SPLIT_ALL_TITLES: Entry = Entry::new(
    "split-all-titles",
    "Show every pane’s title in split view",
    "",
)
.keywords(&["pane titles", "icons", "focused", "all titles"]);

const HORIZONTAL_PINNED: Entry = Entry::new(
    "horizontal-pinned-tabs",
    "Show page titles on pinned tabs",
    "",
)
.row_title("Show page titles")
.keywords(&["layout for pinned tabs", "favourites", "icons", "full tabs"])
.when(AppState::horizontal_tabs);
const SIDEBAR_PINNED: Entry = Entry::new("sidebar-pinned-tabs", "Show pinned tabs as", "")
    .row_title("Show as")
    .keywords(&[
        "layout for pinned tabs",
        "grid",
        "list",
        "icons",
        "tiles",
        "rows",
    ])
    .when(vertical);
const PINNED_CLOSE: Entry = Entry::new("pinned-close", "When closing a pinned tab", "")
    .row_title("When closed")
    .keywords(&[
        "when closed",
        "favourite",
        "favorite",
        "hibernate",
        "reset",
        "switch",
        "sleep",
        "unload",
    ]);
const PINNED_RESTORE: Entry = Entry::new(
    "pinned-restore-home",
    "Reopen the pinned page at startup",
    "",
)
.keywords(&[
    "favourite",
    "restore",
    "session",
    "open pinned pages on launch",
    "original page",
]);
const PINNED_NEW_TAB: Entry = Entry::new("pinned-other-sites", "Open other sites in a new tab", "")
    .keywords(&["pinned tab", "favourite", "navigate", "address"]);
const SEPARATE_FAVOURITES: Entry =
    Entry::new("separate-favourites", "Separate favourites by space", "")
        .keywords(&["favorite", "profile", "shared"]);

const SWITCH_TO_LINK_TABS: Entry = Entry::new(
    "switch-to-link-tabs",
    "Switch to links opened in new tabs",
    "Hold Shift as well to do the opposite.",
)
.keywords(&[
    "background",
    "foreground",
    "immediately",
    "focus",
    "middle-click",
    "ctrl-click",
    "command-click",
]);
const PEEK_CLICK: Entry = Entry::new("peek-click", "Preview links with", "").keywords(&[
    "peek",
    "glance",
    "shift",
    "alt",
    "option",
    "modifier",
    "new window",
]);
pub(super) const LINK_ROUTES: Entry =
    Entry::new("link-routes", "Open links from other apps in", "").keywords(&[
        "default destination",
        "routing",
        "spaces",
        "mini",
        "mail",
        "messages",
    ]);
pub(super) const WEBSITE_RULES: Entry = Entry::new(
    "website-rules",
    "Website rules",
    "Send a site’s links to a space of its own.",
)
.keywords(&[
    "routing",
    "domain",
    "other apps",
    "add rule",
    "first matching rule",
]);

fn vertical(state: &AppState) -> bool {
    !state.horizontal_tabs()
}

fn two_rows(state: &AppState) -> bool {
    state.horizontal_tabs() && !state.compact_tabs()
}

pub(super) const ENTRIES: &[&Entry] = &[
    &POSITION,
    &ADDRESS_BAR,
    &COMPACT_TOOLBAR_STYLE,
    &SIDEBAR_SIDE,
    &NEW_TAB_BUTTON,
    &SPACE_NAME,
    &HIDDEN_SIDEBAR,
    &BOOKMARKS_BAR,
    &CONNECTED_TABS,
    &EMPTY_STRIP,
    &AUTO_ARCHIVE,
    &LAST_TAB,
    &NEW_TAB_OPENS,
    &FOLDER_DELETE,
    &SPLIT_LIMIT,
    &SPLIT_ALL_TITLES,
    &HORIZONTAL_PINNED,
    &SIDEBAR_PINNED,
    &PINNED_CLOSE,
    &PINNED_RESTORE,
    &PINNED_NEW_TAB,
    &SEPARATE_FAVOURITES,
    &SWITCH_TO_LINK_TABS,
    &PEEK_CLICK,
    &LINK_ROUTES,
    &WEBSITE_RULES,
];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    vec![layout(cx), tabs(cx), pinned_tabs(cx), links(cx)]
}

fn section(cx: &PageContext, title: &str, rows: impl IntoIterator<Item = (Part, El)>) -> El {
    let theme = cx.theme;
    let rows = rows.into_iter().map(|(part, row)| {
        let mut padded = widgets::padded_row();
        if let Some(key) = row.key_ref() {
            padded = padded.key(format!("preview-{key}"));
        }
        preview::watch(cx.tab, part, padded.child(row))
    });
    widgets::section_frame(theme)
        .key(format!("{}{title}", super::SECTION_PREFIX))
        .child(
            widgets::heading_row().child(
                text(title)
                    .font(theme::PAGE_SECTION_TITLE)
                    .color(theme.text)
                    .role("heading"),
            ),
        )
        .child(
            widgets::group(theme)
                .instant_changes()
                .children(widgets::divided_rows(theme, rows)),
        )
}

pub(super) fn control_width(cx: &PageContext) -> f32 {
    let padding = super::super::layout::inset(cx) + theme::PAGE_GROUP_PADDING + space::S1;
    cx.theme
        .widen(272.0)
        .min(cx.width.max(theme::PAGE_MIN_WIDTH) - 2.0 * padding)
}

fn choice<T: Copy + PartialEq + 'static, const N: usize>(
    cx: &PageContext,
    entry: &Entry,
    options: [(T, &'static str); N],
    current: T,
    set: fn(&mut AppState, T),
) -> El {
    let selected = options.iter().position(|&(value, _)| value == current);
    let control = SegmentedControl::new(&options.map(|(_, label)| label), selected)
        .min_width(control_width(cx))
        .label(entry.title)
        .on_pick(move |state: &mut AppState, index, _| set(state, options[index].0))
        .build(&cx.kit);
    setting(cx, entry, control)
}

fn layout(cx: &mut PageContext) -> El {
    let state = cx.state;
    let s = &state.settings;
    let position = choice(
        cx,
        &POSITION,
        [
            (TabLayout::Vertical, "Sidebar"),
            (TabLayout::Horizontal, "Top"),
        ],
        s.tab_layout,
        AppState::set_tab_layout,
    );
    let mut rows = vec![(Part::Tabs, position)];
    if state.horizontal_tabs() {
        rows.push((
            Part::Address,
            choice(
                cx,
                &ADDRESS_BAR,
                [(false, "Below tabs"), (true, "Beside tabs")],
                s.compact_tabs,
                AppState::set_compact_tabs,
            ),
        ));
        rows.push((
            Part::Bookmarks,
            choice(
                cx,
                &BOOKMARKS_BAR,
                [
                    (BookmarksBar::Always, "Always"),
                    (BookmarksBar::NewTab, "New tabs"),
                    (BookmarksBar::Hidden, "Never"),
                ],
                s.bookmarks_bar,
                AppState::set_bookmarks_bar,
            ),
        ));
        if two_rows(state) {
            rows.push((
                Part::Tabs,
                preference(
                    cx,
                    &CONNECTED_TABS,
                    |s| s.settings.horizontal_connected_tabs,
                    AppState::set_horizontal_connected_tabs,
                ),
            ));
            rows.push((
                Part::Empty,
                preference(
                    cx,
                    &EMPTY_STRIP,
                    |s| s.settings.show_tab_strip_when_empty,
                    AppState::set_show_tab_strip_when_empty,
                ),
            ));
        }
    } else {
        rows.push((
            Part::Address,
            choice(
                cx,
                &ADDRESS_BAR,
                AddressBarPosition::ALL.map(|p| (p, p.label())),
                s.address_bar,
                AppState::set_address_bar,
            ),
        ));
        if state.compact_toolbar() {
            rows.push((
                Part::Address,
                choice(
                    cx,
                    &COMPACT_TOOLBAR_STYLE,
                    CompactToolbarStyle::ALL.map(|p| (p, p.label())),
                    s.compact_toolbar_style,
                    AppState::set_compact_toolbar_style,
                ),
            ));
        }
        rows.push((
            Part::Sidebar,
            choice(
                cx,
                &SIDEBAR_SIDE,
                SidebarSide::ALL.map(|p| (p, p.label())),
                s.sidebar_side,
                AppState::set_sidebar_side,
            ),
        ));
        rows.push((
            Part::NewTab,
            choice(
                cx,
                &NEW_TAB_BUTTON,
                NewTabPosition::ALL.map(|p| (p, p.label())),
                s.new_tab_position,
                AppState::set_new_tab_position,
            ),
        ));
        rows.push((
            Part::Space,
            preference(
                cx,
                &SPACE_NAME,
                |s| s.settings.show_space_name,
                AppState::set_show_space_name,
            ),
        ));
        if (HIDDEN_SIDEBAR.visible)(state) {
            rows.push((
                Part::Hidden,
                preference(
                    cx,
                    &HIDDEN_SIDEBAR,
                    |s| s.settings.collapsed_toolbar,
                    AppState::set_collapsed_toolbar,
                ),
            ));
        }
    }
    section(cx, "Layout", rows)
}

fn tabs(cx: &mut PageContext) -> El {
    let state = cx.state;
    let archive = Dropdown::setting("archive-hours", AUTO_ARCHIVE.title)
        .width(control_width(cx))
        .options([
            (0, "Off"),
            (12, "After 12 hours"),
            (24, "After 1 day"),
            (72, "After 3 days"),
            (168, "After 1 week"),
            (720, "After 30 days"),
        ])
        .current(state.settings.archive_hours)
        .on_choose(AppState::set_archive_hours)
        .build(state, cx.theme, cx.overlays);
    let mut rows = vec![(Part::Tabs, setting(cx, &AUTO_ARCHIVE, archive))];
    if state.horizontal_tabs() {
        let last_tab = Dropdown::setting("settings-close-last-tab", LAST_TAB.title)
            .width(control_width(cx))
            .options([(true, "Close the window"), (false, "Open a new tab")])
            .current(state.settings.close_window_with_last_tab)
            .on_choose(AppState::set_close_window_with_last_tab)
            .build(state, cx.theme, cx.overlays);
        rows.push((Part::Tabs, setting(cx, &LAST_TAB, last_tab)));
    } else {
        rows.push((
            Part::NewTab,
            choice(
                cx,
                &NEW_TAB_OPENS,
                [
                    (NewTabTarget::CommandBar, "Command bar"),
                    (NewTabTarget::Page, "New Tab page"),
                ],
                state.settings.new_tab_opens,
                AppState::set_new_tab_opens,
            ),
        ));
    }
    rows.push((
        Part::Tabs,
        preference(
            cx,
            &FOLDER_DELETE,
            |s| s.settings.confirm_folder_delete,
            AppState::set_confirm_folder_delete,
        ),
    ));
    rows.push((
        Part::Split,
        choice(
            cx,
            &SPLIT_LIMIT,
            [(2, "2"), (3, "3"), (4, "4")],
            state.settings.split_view_limit,
            AppState::set_split_view_limit,
        ),
    ));
    let titles = preference(
        cx,
        &SPLIT_ALL_TITLES,
        |s| s.settings.split_all_titles,
        AppState::set_split_all_titles,
    );
    let titles = if state.compact_tabs() {
        titles.help("Compact tabs always show only the active title.")
    } else {
        titles
    };
    rows.push((Part::Titles, titles));
    section(cx, "Tabs", rows)
}

fn pinned_tabs(cx: &mut PageContext) -> El {
    let state = cx.state;
    let layout = if state.horizontal_tabs() {
        preference(
            cx,
            &HORIZONTAL_PINNED,
            |s| s.settings.horizontal_full_pinned_tabs,
            AppState::set_horizontal_full_pinned_tabs,
        )
    } else {
        choice(
            cx,
            &SIDEBAR_PINNED,
            [(false, "List"), (true, "Grid")],
            state.settings.pinned_tabs_grid,
            AppState::set_pinned_tabs_grid,
        )
    };
    let close = Dropdown::setting("settings-pinned-close", PINNED_CLOSE.title)
        .width(control_width(cx))
        .options(PinnedClose::ALL.map(|option| (option, option.label())))
        .current(state.settings.pinned_close)
        .on_choose(AppState::set_pinned_close)
        .build(state, cx.theme, cx.overlays);
    let rows = [
        layout,
        setting(cx, &PINNED_CLOSE, close),
        preference(
            cx,
            &PINNED_RESTORE,
            |s| s.settings.pinned_restore_home,
            AppState::set_pinned_restore_home,
        ),
        preference(
            cx,
            &PINNED_NEW_TAB,
            |s| s.settings.pinned_other_sites_in_new_tab,
            AppState::set_pinned_other_sites_in_new_tab,
        ),
        preference(
            cx,
            &SEPARATE_FAVOURITES,
            |s| s.app_setting(|settings| settings.separate_favourites),
            AppState::set_separate_favourites,
        ),
    ];
    section(
        cx,
        "Pinned tabs",
        rows.into_iter().map(|row| (Part::Pins, row)),
    )
}

fn links(cx: &mut PageContext) -> El {
    let rows = [
        preference(
            cx,
            &SWITCH_TO_LINK_TABS,
            |s| s.settings.switch_to_link_tabs,
            AppState::set_switch_to_link_tabs,
        ),
        choice(
            cx,
            &PEEK_CLICK,
            PeekClick::ALL.map(|click| (click, click.label())),
            cx.state.settings.peek_click,
            AppState::set_peek_click,
        ),
    ];
    let rows = rows.into_iter().chain(super::link_routes::rows(cx));
    section(cx, "Links", rows.map(|row| (Part::Page, row)))
}
