// SPDX-License-Identifier: GPL-3.0-only

//! Tabs & sidebar: the browser layout, where tabs, the sidebar and the address bar sit, pinned
//! tabs and Split View. Each choice with a shape is drawn as a miniature window. The page style
//! is in Appearance.

use elaris_ui::El;
use elaris_ui_kit::SegmentedControl;

use crate::app::AppState;
use crate::ui::components::menu::Dropdown;
use crate::ui::internal::PageContext;
use crate::ui::theme;
use elaris_core::settings::{
    AddressBarPosition, CompactToolbarStyle, LAYOUT_PRESETS, NewTabPosition, PinnedClose,
    SidebarSide,
};

use super::entry::Entry;
use super::row::{described, preference, setting};
use super::{section, visual};

const LAYOUT: Entry = Entry::new(
    "browser-layout",
    "Browser layout",
    "Choose where your tabs and address bar go.",
)
.keywords(&[
    "toolbar",
    "compact",
    "horizontal",
    "vertical",
    "dynamic",
    "preset",
]);
const CONNECTED_TABS: Entry = Entry::new(
    "horizontal-connected-tabs",
    "Tab style",
    "Connected tabs curve into the toolbar and show pages edge to edge.",
)
.keywords(&[
    "chrome",
    "rounded",
    "shape",
    "horizontal",
    "separate",
    "connect active tab to toolbar",
])
.when(|state| state.horizontal_tabs() && !state.compact_tabs());
const HORIZONTAL_PINNED: Entry = Entry::new(
    "horizontal-pinned-tabs",
    "Pinned tabs",
    "Show pinned tabs as icons, or as full tabs with their titles.",
)
.keywords(&["favourites", "icons"])
.when(horizontal);
const SIDEBAR_PINNED: Entry = Entry::new(
    "sidebar-pinned-tabs",
    "Pinned tabs",
    "Use a list for titles or a grid to save space.",
)
.keywords(&["grid", "icons", "compact", "tiles", "rows"])
.when(vertical);
const LAST_TAB: Entry = Entry::new(
    "close-last-tab",
    "When closing the last tab",
    "Close the window along with its last tab, or keep it open on a new tab.",
)
.keywords(&["quit", "window", "new tab", "keep open", "horizontal"])
.when(horizontal);
const EMPTY_ADDRESS_BAR: Entry = Entry::new(
    "empty-window-address-bar",
    "Empty window address bar",
    "How wide the address bar is when a window has no page open.",
)
.keywords(&["width", "centered", "full width"])
.when(horizontal);
const NEW_TAB_BUTTON: Entry = Entry::new(
    "new-tab-button",
    "New Tab button",
    "Put it above or below your tabs, or hide it.",
)
.keywords(&["plus", "add tab", "top", "bottom"])
.when(vertical);
const PINNED_CLOSE: Entry = Entry::new(
    "pinned-close",
    "When closing a pinned tab",
    "Keep the tab pinned or close it like a regular tab.",
)
.keywords(&[
    "favourite",
    "favorite",
    "hibernate",
    "reset",
    "switch",
    "sleep",
]);
const PINNED_RESTORE: Entry = Entry::new(
    "pinned-restore-home",
    "Open pinned pages on launch",
    "Return to the original page instead of the last page you visited.",
)
.keywords(&["favourite", "restore", "session", "startup"]);
const PINNED_NEW_TAB: Entry = Entry::new(
    "pinned-other-sites",
    "Open other sites in a new tab",
    "Typing a different site\u{2019}s address in a pinned tab leaves that tab where it is.",
)
.keywords(&["favourite", "navigate"]);
const SEPARATE_FAVOURITES: Entry = Entry::new(
    "separate-favourites",
    "Separate favourites by space",
    "Each favourite shows only in its own space. When off, spaces with the same profile share their favourites.",
)
.keywords(&["favourite", "favorite", "space", "profile", "shared"]);
const FOLDER_DELETE: Entry = Entry::new(
    "confirm-folder-delete",
    "Ask before deleting a folder with tabs",
    "Empty folders are always deleted straight away.",
)
.keywords(&["folder", "delete", "confirm", "close"]);
const AUTO_ARCHIVE: Entry = Entry::new(
    "auto-archive",
    "Archive tabs you haven\u{2019}t used",
    "Closes old tabs and keeps them in History → Tab archive. Pinned tabs, folders, splits and tabs playing audio stay open.",
).keywords(&["automatically", "inactive", "cleanup", "idle", "history"]);
pub(super) const LINK_ROUTES: Entry = Entry::new(
    "link-routes",
    "Open links in",
    "Where links from Mail, Messages and other apps open. Add a rule to send a website somewhere else.",
)
.keywords(&["routing", "rules", "spaces", "mini", "domain", "default", "other apps"]);
const SPACE_NAME: Entry = Entry::new(
    "show-space-name",
    "Show the Space name",
    "Shows the current Space and its menu above your tabs.",
)
.when(vertical);
const SIDEBAR_SIDE: Entry = Entry::new(
    "sidebar-position",
    "Sidebar position",
    "Which side of the window the sidebar is on.",
)
.keywords(&["left", "right", "edge"])
.when(vertical);
const ADDRESS_BAR: Entry = Entry::new(
    "address-bar",
    "Address bar",
    "Keep it in the sidebar, above the page, or in a small toolbar over the page.",
)
.keywords(&["omnibox", "url", "compact", "toolbar", "sidebar"])
.when(vertical);
const HIDDEN_SIDEBAR: Entry = Entry::new(
    "hidden-sidebar",
    "When the sidebar is hidden",
    "Keep a toolbar with the address bar above the page, or let the page fill the window.",
)
.keywords(&["collapse", "toolbar", "full window", "reveal"])
.when(hidden_sidebar_choice);
const COMPACT_TOOLBAR_STYLE: Entry = Entry::new(
    "compact-toolbar-style",
    "Compact toolbar",
    "Keep the toolbar in a row above the page, or float it over the page, shrinking as you scroll.",
)
.keywords(&["floating", "docked", "address bar", "scroll", "shrink"])
.when(compact_toolbar_choice);
const SPLIT_LIMIT: Entry = Entry::new(
    "split-view-limit",
    "Maximum panes",
    "How many pages you can view side by side.",
)
.keywords(&["split view", "grid", "side by side"]);
const SPLIT_ALL_TITLES: Entry = Entry::new(
    "split-all-titles",
    "Pane titles",
    "Show every title or just the active page’s. Icons replace titles when space is tight.",
)
.keywords(&["split view", "pane", "icons", "every", "focused"]);

fn horizontal(state: &AppState) -> bool {
    state.horizontal_tabs()
}

fn vertical(state: &AppState) -> bool {
    !state.horizontal_tabs()
}

fn hidden_sidebar_choice(state: &AppState) -> bool {
    vertical(state) && state.settings.address_bar == AddressBarPosition::Sidebar
}

fn compact_toolbar_choice(state: &AppState) -> bool {
    state.compact_toolbar()
}

pub(super) const ENTRIES: &[&Entry] = &[
    &LAYOUT,
    &HORIZONTAL_PINNED,
    &CONNECTED_TABS,
    &EMPTY_ADDRESS_BAR,
    &LAST_TAB,
    &NEW_TAB_BUTTON,
    &SIDEBAR_PINNED,
    &FOLDER_DELETE,
    &AUTO_ARCHIVE,
    &LINK_ROUTES,
    &PINNED_CLOSE,
    &PINNED_RESTORE,
    &PINNED_NEW_TAB,
    &SEPARATE_FAVOURITES,
    &SIDEBAR_SIDE,
    &SPACE_NAME,
    &ADDRESS_BAR,
    &HIDDEN_SIDEBAR,
    &COMPACT_TOOLBAR_STYLE,
    &SPLIT_LIMIT,
    &SPLIT_ALL_TITLES,
];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let mut sections = vec![layout(cx)];
    if vertical(cx.state) {
        sections.push(sidebar(cx));
    }
    sections.extend([
        tabs(cx),
        pinned_tabs(cx),
        split_view(cx),
        super::link_routes::view(cx),
    ]);
    sections
}

/// The layout presets, then the choices that only make sense for the chosen layout.
fn layout(cx: &mut PageContext) -> El {
    let state = cx.state;
    let theme = cx.theme;
    let settings = &state.settings;
    let presets = LAYOUT_PRESETS
        .iter()
        .map(|preset| {
            let sketch =
                visual::layout_sketch(theme, preset, settings.sidebar_side, settings.page_style);
            (preset.id, preset.label, sketch)
        })
        .collect();
    let current = state.layout_preset();
    // Rows below can arrange a layout no preset matches, and then none is marked.
    let custom = current
        .is_none()
        .then_some("Custom: the choices below match no preset.");
    let mut rows = vec![visual::pictures(
        cx,
        &LAYOUT,
        custom,
        current,
        presets,
        AppState::set_layout_preset,
        None,
    )];
    if horizontal(state) {
        if !state.compact_tabs() {
            rows.push(visual::pictures(
                cx,
                &CONNECTED_TABS,
                None,
                Some(settings.horizontal_connected_tabs),
                [(false, "Separate"), (true, "Connected")]
                    .map(|(connected, label)| {
                        (connected, label, visual::tab_style_sketch(theme, connected))
                    })
                    .into(),
                AppState::set_horizontal_connected_tabs,
                None,
            ));
        }
        rows.extend([
            visual::pictures(
                cx,
                &HORIZONTAL_PINNED,
                None,
                Some(settings.horizontal_full_pinned_tabs),
                [(false, "Icons"), (true, "Full tabs")]
                    .map(|(full, label)| (full, label, visual::pinned_sketch(state, theme, full)))
                    .into(),
                AppState::set_horizontal_full_pinned_tabs,
                Some(theme::SIDEBAR_TOGGLE),
            ),
            visual::pictures(
                cx,
                &EMPTY_ADDRESS_BAR,
                None,
                Some(settings.horizontal_address_bar_full_width),
                [(false, "Centered compact"), (true, "Full width")]
                    .map(|(full, label)| {
                        (
                            full,
                            label,
                            visual::empty_address_sketch(state, theme, full),
                        )
                    })
                    .into(),
                AppState::set_horizontal_address_bar_full_width,
                Some(theme::SIDEBAR_TOGGLE),
            ),
        ]);
        let last_tab = Dropdown::new("settings-close-last-tab", LAST_TAB.title)
            .options([(true, "Close the window"), (false, "Open a new tab")])
            .current(settings.close_window_with_last_tab)
            .on_choose(AppState::set_close_window_with_last_tab)
            .build(state, theme, cx.overlays);
        rows.push(setting(cx, &LAST_TAB, last_tab));
    } else {
        rows.push(visual::pictures(
            cx,
            &NEW_TAB_BUTTON,
            None,
            Some(settings.new_tab_position),
            NewTabPosition::ALL
                .map(|position| {
                    let sketch = visual::new_tab_sketch(state, theme, position);
                    (position, position.label(), sketch)
                })
                .into(),
            AppState::set_new_tab_position,
            Some(theme::TAB_REORDER_MOTION),
        ));
        rows.push(visual::pictures(
            cx,
            &SIDEBAR_PINNED,
            None,
            Some(settings.pinned_tabs_grid),
            [(false, "List"), (true, "Grid")]
                .map(|(grid, label)| {
                    (
                        grid,
                        label,
                        visual::sidebar_pinned_sketch(state, theme, grid),
                    )
                })
                .into(),
            AppState::set_pinned_tabs_grid,
            Some(theme::TAB_REORDER_MOTION),
        ));
    }
    super::settings_rows(theme, rows)
}

/// What happens to tabs as they close, age or go with their folder.
fn tabs(cx: &mut PageContext) -> El {
    let state = cx.state;
    let theme = cx.theme;
    let settings = &state.settings;
    let mut rows = vec![preference(
        cx,
        &FOLDER_DELETE,
        |s| s.settings.confirm_folder_delete,
        AppState::set_confirm_folder_delete,
    )];
    let archive = Dropdown::new("archive-hours", AUTO_ARCHIVE.title)
        .options([
            (0, "Off"),
            (12, "After 12 hours"),
            (24, "After 1 day"),
            (72, "After 3 days"),
            (168, "After 1 week"),
            (720, "After 30 days"),
        ])
        .current(settings.archive_hours)
        .on_choose(AppState::set_archive_hours)
        .build(state, theme, cx.overlays);
    rows.push(setting(cx, &AUTO_ARCHIVE, archive));
    section("Tabs", theme, rows)
}

/// What favourites and pinned tabs do on close, on launch, and when the address bar leaves their
/// site, and which spaces show a favourite.
fn pinned_tabs(cx: &mut PageContext) -> El {
    let settings = &cx.state.settings;
    let behavior = match settings.pinned_close {
        PinnedClose::ResetSleepSwitch => {
            "Return to the pinned page, free its memory and switch to another tab."
        }
        PinnedClose::SleepSwitch => {
            "Free the tab’s memory and switch to another tab. The page stays pinned."
        }
        PinnedClose::ResetSwitch => "Return to the pinned page and switch to another tab.",
        PinnedClose::Switch => "Leave the pinned page as it is and switch to another tab.",
        PinnedClose::Reset => "Return to the pinned page and stay on this tab.",
        PinnedClose::Close => "Remove the pinned tab just like a regular tab.",
    };
    let close = Dropdown::new("settings-pinned-close", "When closing a pinned tab")
        .options(PinnedClose::ALL.map(|option| (option, option.label())))
        .current(settings.pinned_close)
        .on_choose(AppState::set_pinned_close)
        .build(cx.state, cx.theme, cx.overlays);
    section(
        "Pinned tabs",
        cx.theme,
        [
            described(cx, &PINNED_CLOSE, behavior, close),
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
        ],
    )
}

/// The sidebar's side and, for vertical tabs, where the address bar lives and what a hidden
/// sidebar leaves.
fn sidebar(cx: &mut PageContext) -> El {
    let state = cx.state;
    let theme = cx.theme;
    let settings = &state.settings;
    let mut rows = vec![visual::pictures(
        cx,
        &SIDEBAR_SIDE,
        None,
        Some(settings.sidebar_side),
        SidebarSide::ALL
            .map(|side| {
                let sketch = visual::sidebar_sketch(state, theme, side, settings.address_bar);
                (side, side.label(), sketch)
            })
            .into(),
        AppState::set_sidebar_side,
        Some(theme::SIDEBAR_TOGGLE),
    )];
    rows.push(preference(
        cx,
        &SPACE_NAME,
        |s| s.settings.show_space_name,
        AppState::set_show_space_name,
    ));
    if vertical(state) {
        rows.push(visual::pictures(
            cx,
            &ADDRESS_BAR,
            None,
            Some(settings.address_bar),
            AddressBarPosition::ALL
                .map(|address| {
                    let sketch =
                        visual::sidebar_sketch(state, theme, settings.sidebar_side, address);
                    (address, address.label(), sketch)
                })
                .into(),
            AppState::set_address_bar,
            None,
        ));
        if hidden_sidebar_choice(state) {
            rows.push(visual::pictures(
                cx,
                &HIDDEN_SIDEBAR,
                None,
                Some(settings.collapsed_toolbar),
                [(true, "Keep toolbar"), (false, "Fill window")]
                    .map(|(kept, label)| {
                        (
                            kept,
                            label,
                            visual::hidden_sidebar_sketch(state, theme, kept),
                        )
                    })
                    .into(),
                AppState::set_collapsed_toolbar,
                Some(theme::SIDEBAR_TOGGLE),
            ));
        }
    }
    if compact_toolbar_choice(state) {
        let style = SegmentedControl::new(
            &CompactToolbarStyle::ALL.map(CompactToolbarStyle::label),
            CompactToolbarStyle::ALL
                .iter()
                .position(|style| *style == settings.compact_toolbar_style),
        )
        .width(Some(theme::PAGE_CONTROL_WIDTH))
        .label("Compact toolbar")
        .on_pick(|state: &mut AppState, index, tx| {
            state.set_compact_toolbar_style(CompactToolbarStyle::ALL[index]);
            tx.instant();
        })
        .build(&cx.kit);
        rows.push(setting(cx, &COMPACT_TOOLBAR_STYLE, style));
    }
    section("Sidebar", theme, rows)
}

fn split_view(cx: &mut PageContext) -> El {
    const OPTIONS: [usize; 3] = [2, 3, 4];
    let selected = OPTIONS
        .iter()
        .position(|limit| *limit == cx.state.settings.split_view_limit);
    let limit = SegmentedControl::new(&["2", "3", "4"], selected)
        .width(Some(theme::PAGE_CONTROL_WIDTH))
        .label("Maximum split panes")
        .on_pick(|state: &mut AppState, index, _| state.set_split_view_limit(OPTIONS[index]))
        .build(&cx.kit);
    let state = cx.state;
    let theme = cx.theme;
    section(
        "Split view",
        theme,
        [
            setting(cx, &SPLIT_LIMIT, limit),
            visual::pictures(
                cx,
                &SPLIT_ALL_TITLES,
                state
                    .compact_tabs()
                    .then_some("The compact bar keeps only the focused tab's title."),
                Some(state.settings.split_all_titles),
                [(true, "All titles"), (false, "Focused title only")]
                    .map(|(all, label)| {
                        (all, label, visual::split_titles_sketch(state, theme, all))
                    })
                    .into(),
                AppState::set_split_all_titles,
                None,
            ),
        ],
    )
}
