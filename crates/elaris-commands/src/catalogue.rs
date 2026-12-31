// SPDX-License-Identifier: GPL-3.0-only

use std::sync::LazyLock;

use elaris_core::keybindings::Chord;

use Shortcut::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    SelectSpace(usize),
    DuplicateTab,
    ToggleMute,
    ToggleFavourite,
    CloseOtherTabs,
    ClearInactiveTabs,
    NewFolder,
    FolderWithTab,
    RemoveFromFolder,
    NewSpace,
    EditSpace,
    MoveTabPreviousSpace,
    MoveTabNextSpace,
    MoveSpaceLeft,
    MoveSpaceRight,
    OpenPeek,
    PeekToTab,
    PeekToSplit,
    ClosePeek,
    ExitSplit,
    RemovePane,
    CommandPalette,
    OpenExtensions,
    CustomizeToolbar,
    CustomizeAppearance,
    OpenClearData,
    NewWindow,
    NewPrivateWindow,
    NewTab,
    OpenFile,
    ReopenClosedTab,
    Close,
    /// Hibernates the current selection or the active tab.
    SleepTab,
    /// A letter scoped to the open tab context menu.
    SleepTabMenu,
    /// Puts the active pinned tab or favourite back on its pinned page, as its back arrow does.
    BackToPinnedPage,
    /// Closes the active tab for good in one press, whatever the pinned close setting says.
    ClosePinnedTab,
    /// Pins the active tab, or unpins it when it is pinned.
    TogglePin,
    /// Open the omnibox with the active page address selected.
    FocusOmnibox,
    /// Copy the active page's address, and confirm with a toast.
    CopyAddress,
    Find,
    FindNext,
    FindPrevious,
    Reload,
    ReloadBypassingCache,
    /// Open the active page's source in a new tab.
    ViewSource,
    ZapElement,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    PreviousTab,
    NextTab,
    SearchTabs,
    CycleRecentTab,
    CycleRecentTabBack,
    PagePreviousTab,
    PageNextTab,
    PastePlainText,
    FocusNextRegion,
    FocusPreviousRegion,
    /// The tab at this position, from zero.
    SelectTab(usize),
    SelectLastTab,
    /// Show the space before or after the one on screen.
    PreviousSpace,
    NextSpace,
    ToggleSidebar,
    OpenSettings,
    OpenHistory,
    /// Show or hide the Downloads panel.
    OpenDownloads,
    /// Show the keyboard shortcut cheatsheet.
    OpenShortcutCheatsheet,
    /// Bookmark the active page, or edit its bookmark.
    BookmarkPage,
    /// Save every web page in the window to a new bookmark folder.
    BookmarkAllTabs,
    OpenBookmarks,
    ToggleBookmarksBar,
    /// Open the omnibox searching only bookmarks.
    SearchBookmarks,
    /// Go back in the active tab's history.
    Back,
    /// Go forward in the active tab's history.
    Forward,
    /// Has no key of its own; the menu bar and the internal pages' menu open it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    OpenTaskManager,
    /// Open the separate native frame diagnostics window.
    OpenPerformanceInspector,
    ToggleDevTools,
    /// Add an empty split pane to the right, starting a split when there is none.
    AddSplitPane,
    /// Add an empty split pane in a new row below.
    AddSplitPaneBelow,
    /// Focus the next or previous pane of the split on screen.
    FocusNextPane,
    FocusPreviousPane,
    /// Swap the focused pane with the one to its right or left in the same row.
    MovePaneRight,
    MovePaneLeft,
}

/// One chord that runs a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub shortcut: Shortcut,
    pub chord: Chord,
}

/// Every chord the browser answers to by default. `[keybindings]` in `config.toml` can replace
/// any action's chords; [`crate::resolve`] merges the two. Menus read their key equivalents from the
/// result, and the first entry for a shortcut is the one they show.
///
/// Chords kept out of this table on purpose:
/// - Native macOS keys (Cmd+Z/X/C/V/A, Cmd+Q, Cmd+H, Cmd+M, Ctrl+Cmd+F) are wired by AppKit in
///   `platform/macos/menu/construct.rs`, as every macOS app does. [`RESERVED`] keeps them free.
pub(super) const DEFAULTS: &[Binding] = &[
    bind(DuplicateTab, Chord::new('d', false, true)),
    bind(ToggleMute, Chord::new('m', true, false)),
    bind(ToggleFavourite, Chord::new('b', true, false)),
    bind(NewFolder, Chord::new('e', true, false)),
    bind(FolderWithTab, Chord::new('e', true, true)),
    bind(SelectTab(0), Chord::new('1', false, false)),
    bind(SelectTab(1), Chord::new('2', false, false)),
    bind(SelectTab(2), Chord::new('3', false, false)),
    bind(SelectTab(3), Chord::new('4', false, false)),
    bind(SelectTab(4), Chord::new('5', false, false)),
    bind(SelectTab(5), Chord::new('6', false, false)),
    bind(SelectTab(6), Chord::new('7', false, false)),
    bind(SelectTab(7), Chord::new('8', false, false)),
    bind(NewSpace, Chord::new('n', false, true)),
    bind(EditSpace, Chord::new('n', true, true)),
    bind(MoveTabPreviousSpace, Chord::new(',', true, true)),
    bind(MoveTabNextSpace, Chord::new('.', true, true)),
    bind(SelectSpace(0), Chord::new('1', false, true)),
    bind(SelectSpace(1), Chord::new('2', false, true)),
    bind(SelectSpace(2), Chord::new('3', false, true)),
    bind(SelectSpace(3), Chord::new('4', false, true)),
    bind(SelectSpace(4), Chord::new('5', false, true)),
    bind(SelectSpace(5), Chord::new('6', false, true)),
    bind(SelectSpace(6), Chord::new('7', false, true)),
    bind(SelectSpace(7), Chord::new('8', false, true)),
    bind(SelectSpace(8), Chord::new('9', false, true)),
    bind(OpenPeek, Chord::new('p', false, false)),
    bind(PeekToTab, Chord::new('p', false, true)),
    bind(PeekToSplit, Chord::new('p', true, true)),
    bind(ClosePeek, Chord::new('w', false, true)),
    bind(ExitSplit, Chord::new('\\', false, true)),
    bind(RemovePane, Chord::new('\\', true, true)),
    bind(CommandPalette, Chord::new('k', false, false)),
    bind(OpenExtensions, Chord::new('u', true, false)),
    bind(NewWindow, Chord::new('n', false, false)),
    bind(NewPrivateWindow, Chord::new('n', true, false)),
    bind(NewTab, Chord::new('t', false, false)),
    bind(ReopenClosedTab, Chord::new('t', true, false)),
    bind(OpenFile, Chord::new('o', false, false)),
    bind(Close, Chord::new('w', false, false)),
    bind(SleepTab, Chord::new('s', false, true)),
    bind(SleepTabMenu, Chord::menu_letter('z')),
    bind(BackToPinnedPage, Chord::new('h', true, false)),
    bind(ClosePinnedTab, Chord::new('w', true, false)),
    bind(TogglePin, Chord::new('p', true, false)),
    bind(FocusOmnibox, Chord::new('l', false, false)),
    bind(CopyAddress, Chord::new('c', true, false)),
    bind(Find, Chord::new('f', false, false)),
    bind(FindNext, Chord::new('g', false, false)),
    bind(FindPrevious, Chord::new('g', true, false)),
    bind(Reload, Chord::new('r', false, false)),
    bind(ReloadBypassingCache, Chord::new('r', true, false)),
    bind(ViewSource, Chord::new('u', false, true)),
    bind(ZapElement, Chord::new('x', true, false)),
    bind(Back, Chord::new('[', false, false)),
    bind(Forward, Chord::new(']', false, false)),
    bind(ZoomIn, Chord::new('=', false, false)),
    bind(ZoomIn, Chord::new('=', true, false)),
    bind(ZoomOut, Chord::new('-', false, false)),
    bind(ResetZoom, Chord::new('0', false, false)),
    bind(PreviousTab, Chord::new('[', true, false)),
    bind(NextTab, Chord::new(']', true, false)),
    bind(SearchTabs, Chord::new('a', true, false)),
    bind(CycleRecentTab, Chord::control('\t', false, false)),
    bind(CycleRecentTabBack, Chord::control('\t', true, false)),
    bind(
        PagePreviousTab,
        Chord::control(Chord::PAGE_UP, false, false),
    ),
    bind(PageNextTab, Chord::control(Chord::PAGE_DOWN, false, false)),
    bind(PastePlainText, Chord::new('v', true, false)),
    bind(FocusNextRegion, Chord::function(6, false)),
    bind(FocusPreviousRegion, Chord::function(6, true)),
    bind(SelectLastTab, Chord::new('9', false, false)),
    bind(PreviousSpace, Chord::new(',', false, true)),
    bind(NextSpace, Chord::new('.', false, true)),
    bind(ToggleSidebar, Chord::new('s', false, false)),
    bind(OpenHistory, Chord::new(HISTORY_KEY, false, false)),
    bind(OpenDownloads, Chord::new('j', DOWNLOADS_SHIFT, false)),
    bind(OpenShortcutCheatsheet, Chord::new('/', true, false)),
    bind(OpenSettings, Chord::new(',', false, false)),
    bind(ToggleDevTools, Chord::new('i', true, false)),
    #[cfg(target_os = "macos")]
    bind(ToggleDevTools, Chord::new('i', false, true)),
    bind(OpenPerformanceInspector, Chord::new('i', true, true)),
    bind(BookmarkPage, Chord::new('d', false, false)),
    bind(BookmarkAllTabs, Chord::new('d', true, false)),
    bind(OpenBookmarks, Chord::new('b', false, true)),
    bind(ToggleBookmarksBar, Chord::new('b', true, true)),
    bind(SearchBookmarks, Chord::new('o', true, false)),
    bind(AddSplitPane, Chord::new('\\', false, false)),
    bind(AddSplitPaneBelow, Chord::new('\\', true, false)),
    bind(FocusNextPane, Chord::new(']', false, true)),
    bind(FocusPreviousPane, Chord::new('[', false, true)),
    bind(MovePaneRight, Chord::new(']', true, true)),
    bind(MovePaneLeft, Chord::new('[', true, true)),
];

/// Command-Y on macOS, and Control-H elsewhere.
const HISTORY_KEY: char = if cfg!(target_os = "macos") { 'y' } else { 'h' };

/// Command-Shift-J on macOS, and Control-J elsewhere.
const DOWNLOADS_SHIFT: bool = cfg!(target_os = "macos");

const fn bind(shortcut: Shortcut, chord: Chord) -> Binding {
    Binding { shortcut, chord }
}

/// Chords the system's edit and application keys own, which a page and the menu bar rely on.
pub(super) const RESERVED: &[(Chord, &str)] = &[
    (Chord::new('z', false, false), "Undo"),
    (Chord::new('z', true, false), "Redo"),
    (Chord::new('x', false, false), "Cut"),
    (Chord::new('c', false, false), "Copy"),
    (Chord::new('v', false, false), "Paste"),
    (Chord::new('a', false, false), "Select All"),
    (Chord::new('q', false, false), "Quit"),
    #[cfg(target_os = "macos")]
    (Chord::new('h', false, false), "Hide Elaris"),
    #[cfg(target_os = "macos")]
    (Chord::new('h', false, true), "Hide Others"),
    #[cfg(target_os = "macos")]
    (Chord::new('m', false, false), "Minimize"),
    #[cfg(not(target_os = "macos"))]
    (Chord::alt('\t', false), "switching windows"),
    #[cfg(not(target_os = "macos"))]
    (Chord::alt('\t', true), "switching windows"),
];

/// An action, its name in `[keybindings]` and its title in Settings.
type Action = (Shortcut, &'static str, &'static str);

const GROUPS: &[(&str, &[Action])] = &[
    (
        "Windows and tabs",
        &[
            (NewWindow, "new_window", "New window"),
            (NewPrivateWindow, "new_private_window", "New private window"),
            (NewTab, "new_tab", "New tab"),
            (ReopenClosedTab, "reopen_closed_tab", "Reopen closed tab"),
            (Close, "close_tab", "Close tab"),
            (SleepTab, "hibernate_tab", "Hibernate tab or selection"),
            (
                SleepTabMenu,
                "hibernate_tab_menu",
                "Hibernate from tab menu",
            ),
            (
                BackToPinnedPage,
                "back_to_pinned_page",
                "Back to pinned page",
            ),
            (
                ClosePinnedTab,
                "close_pinned_tab",
                "Close pinned tab for good",
            ),
            (TogglePin, "toggle_pin", "Pin or unpin tab"),
            (PreviousTab, "previous_tab", "Previous tab"),
            (NextTab, "next_tab", "Next tab"),
            (SearchTabs, "search_tabs", "Search tabs"),
            (
                CycleRecentTab,
                "cycle_recent_tab",
                "Cycle recent tabs forward",
            ),
            (
                CycleRecentTabBack,
                "cycle_recent_tab_back",
                "Cycle recent tabs backward",
            ),
            (
                PagePreviousTab,
                "page_previous_tab",
                "Previous tab (alternate)",
            ),
            (PageNextTab, "page_next_tab", "Next tab (alternate)"),
            (SelectLastTab, "select_last_tab", "Last tab"),
            (ToggleSidebar, "toggle_sidebar", "Show or hide the sidebar"),
        ],
    ),
    (
        "Tab actions",
        &[
            (DuplicateTab, "duplicate_tab", "Duplicate tab"),
            (ToggleMute, "toggle_mute", "Mute or unmute tab"),
            (
                ToggleFavourite,
                "toggle_favourite",
                "Add or remove favourite",
            ),
            (CloseOtherTabs, "close_other_tabs", "Close other tabs"),
            (
                ClearInactiveTabs,
                "clear_inactive_tabs",
                "Clear inactive tabs",
            ),
        ],
    ),
    (
        "Folders",
        &[
            (NewFolder, "new_folder", "New folder"),
            (
                FolderWithTab,
                "folder_with_tab",
                "New folder with current tab",
            ),
            (
                RemoveFromFolder,
                "remove_from_folder",
                "Move tab out of folder",
            ),
        ],
    ),
    (
        "Tab positions",
        &[
            (SelectTab(0), "select_tab_1", "Select tab 1"),
            (SelectTab(1), "select_tab_2", "Select tab 2"),
            (SelectTab(2), "select_tab_3", "Select tab 3"),
            (SelectTab(3), "select_tab_4", "Select tab 4"),
            (SelectTab(4), "select_tab_5", "Select tab 5"),
            (SelectTab(5), "select_tab_6", "Select tab 6"),
            (SelectTab(6), "select_tab_7", "Select tab 7"),
            (SelectTab(7), "select_tab_8", "Select tab 8"),
        ],
    ),
    (
        "Spaces",
        &[
            (PreviousSpace, "previous_space", "Previous space"),
            (NextSpace, "next_space", "Next space"),
            (NewSpace, "new_space", "New space"),
            (EditSpace, "edit_space", "Edit current space"),
            (
                MoveTabPreviousSpace,
                "move_tab_previous_space",
                "Move tab to previous space",
            ),
            (
                MoveTabNextSpace,
                "move_tab_next_space",
                "Move tab to next space",
            ),
            (MoveSpaceLeft, "move_space_left", "Move space left"),
            (MoveSpaceRight, "move_space_right", "Move space right"),
            (SelectSpace(0), "select_space_1", "Select space 1"),
            (SelectSpace(1), "select_space_2", "Select space 2"),
            (SelectSpace(2), "select_space_3", "Select space 3"),
            (SelectSpace(3), "select_space_4", "Select space 4"),
            (SelectSpace(4), "select_space_5", "Select space 5"),
            (SelectSpace(5), "select_space_6", "Select space 6"),
            (SelectSpace(6), "select_space_7", "Select space 7"),
            (SelectSpace(7), "select_space_8", "Select space 8"),
            (SelectSpace(8), "select_space_9", "Select space 9"),
        ],
    ),
    (
        "Peek",
        &[
            (OpenPeek, "open_peek", "Peek at an address or search"),
            (PeekToTab, "peek_to_tab", "Open Peek in a tab"),
            (PeekToSplit, "peek_to_split", "Open Peek in split view"),
            (ClosePeek, "close_peek", "Close Peek"),
        ],
    ),
    (
        "Navigation",
        &[
            (FocusOmnibox, "focus_address_bar", "Address bar"),
            (CopyAddress, "copy_address", "Copy address"),
            (Back, "back", "Back"),
            (Forward, "forward", "Forward"),
            (Reload, "reload", "Reload"),
            (
                ReloadBypassingCache,
                "reload_bypassing_cache",
                "Reload without cache",
            ),
            (OpenFile, "open_file", "Open file"),
        ],
    ),
    (
        "Page",
        &[
            (Find, "find", "Find in page"),
            (
                PastePlainText,
                "paste_plain_text",
                "Paste as plain text in page",
            ),
            (
                FocusNextRegion,
                "focus_next_region",
                "Focus next window region",
            ),
            (
                FocusPreviousRegion,
                "focus_previous_region",
                "Focus previous window region",
            ),
            (FindNext, "find_next", "Find next"),
            (FindPrevious, "find_previous", "Find previous"),
            (ZoomIn, "zoom_in", "Zoom in"),
            (ZoomOut, "zoom_out", "Zoom out"),
            (ResetZoom, "reset_zoom", "Reset zoom"),
            (ViewSource, "view_source", "View page source"),
            (ZapElement, "zap_element", "Hide an element"),
        ],
    ),
    (
        "Split view",
        &[
            (AddSplitPane, "add_split_pane", "Add pane"),
            (AddSplitPaneBelow, "add_split_pane_below", "Add pane below"),
            (FocusNextPane, "focus_next_pane", "Focus next pane"),
            (
                FocusPreviousPane,
                "focus_previous_pane",
                "Focus previous pane",
            ),
            (MovePaneRight, "move_pane_right", "Move pane right"),
            (MovePaneLeft, "move_pane_left", "Move pane left"),
            (ExitSplit, "exit_split", "Exit split view"),
            (RemovePane, "remove_pane", "Remove pane from split"),
        ],
    ),
    (
        "Bookmarks and history",
        &[
            (BookmarkPage, "bookmark_page", "Bookmark this page"),
            (BookmarkAllTabs, "bookmark_all_tabs", "Bookmark all tabs"),
            (OpenBookmarks, "open_bookmarks", "Manage bookmarks"),
            (
                ToggleBookmarksBar,
                "toggle_bookmarks_bar",
                "Toggle bookmarks bar",
            ),
            (SearchBookmarks, "search_bookmarks", "Search bookmarks"),
            (OpenHistory, "open_history", "Show history"),
            (OpenDownloads, "open_downloads", "Show downloads"),
        ],
    ),
    (
        "Browser",
        &[
            (OpenSettings, "open_settings", "Settings"),
            (CommandPalette, "command_palette", "Command palette"),
            (OpenExtensions, "open_extensions", "Manage extensions"),
            (CustomizeToolbar, "customize_toolbar", "Customize toolbar"),
            (
                CustomizeAppearance,
                "customize_appearance",
                "Customize appearance",
            ),
            (
                OpenClearData,
                "open_clear_data",
                "Clear browsing data dialog",
            ),
            (OpenTaskManager, "open_task_manager", "Task manager"),
            (
                OpenShortcutCheatsheet,
                "open_shortcut_cheatsheet",
                "Keyboard shortcuts",
            ),
        ],
    ),
    (
        "Developer",
        &[
            (ToggleDevTools, "toggle_devtools", "Developer tools"),
            (
                OpenPerformanceInspector,
                "open_performance_inspector",
                "Performance inspector",
            ),
        ],
    ),
];

pub(super) fn names() -> impl Iterator<Item = (Shortcut, &'static str)> {
    GROUPS
        .iter()
        .flat_map(|(_, actions)| actions.iter().map(|&(shortcut, name, _)| (shortcut, name)))
}

impl Shortcut {
    pub fn menu_only(self) -> bool {
        self == Self::SleepTabMenu
    }

    /// The action's name in `[keybindings]`.
    pub fn name(self) -> Option<&'static str> {
        names()
            .find(|(shortcut, _)| *shortcut == self)
            .map(|(_, name)| name)
    }
}

/// The action's title in Settings.
pub fn title(shortcut: Shortcut) -> String {
    settings_list()
        .iter()
        .find(|(_, listed, _)| *listed == shortcut)
        .map_or_else(String::new, |(_, _, title)| title.clone())
}

/// Every rebindable action in Settings order, as (group title, action, action title).
pub fn settings_list() -> &'static [(&'static str, Shortcut, String)] {
    // Only the names and order are fixed. Bindings are resolved at the point of use.
    static LIST: LazyLock<Vec<(&str, Shortcut, String)>> = LazyLock::new(|| {
        GROUPS
            .iter()
            .flat_map(|(group, actions)| {
                actions
                    .iter()
                    .map(move |(shortcut, _, title)| (*group, *shortcut, (*title).to_owned()))
            })
            .collect()
    });
    &LIST
}
