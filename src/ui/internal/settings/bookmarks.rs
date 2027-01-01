// SPDX-License-Identifier: GPL-3.0-only

//! Bookmarks: importing from other browsers or a file, and exporting for them.

use elaris_bookmark_import::Source;
use elaris_ui::El;
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::components::bookmark_import::{import_status, source_control};
use crate::ui::internal::PageContext;

use super::entry::Entry;
use super::row::{preference, setting};
use super::section;

const KEYWORDS: &[&str] = &[
    "import from a browser",
    "bookmarks",
    "favorites",
    "favourites",
    "migrate",
    "switch",
];
const PROFILES: &str = "Import all available profiles and keep them separate.";

macro_rules! browser_entries {
    ($($browser:ident => $id:literal, $description:expr;)+) => {
        const BROWSERS: &[Source] = &[$(Source::$browser,)+];

        const fn browser_entry(source: Source) -> &'static Entry {
            match source {
                $(Source::$browser => {
                    const ENTRY: Entry = Entry::new($id, Source::$browser.label(), $description)
                        .keywords(KEYWORDS)
                        .when(|state| state.bookmark_import.is_available(Source::$browser));
                    &ENTRY
                },)+
            }
        }

        pub(super) const ENTRIES: &[&Entry] = &[
            &TABS, &HISTORY,
            $(browser_entry(Source::$browser),)+
            &FILE, &ARC_TABS, &EXPORT,
        ];
    };
}

browser_entries! {
    Arc => "import-arc", "Keep spaces grouped by profile. Favourites and pinned tabs also become bookmarks.";
    Ardia => "import-ardia", "Import bookmarks and saved tabs. History stays in Ardia.";
    Brave => "import-brave", PROFILES;
    Chrome => "import-chrome", PROFILES;
    Chromium => "import-chromium", PROFILES;
    Dia => "import-dia", "Close private Dia windows first. Dia can share tabs from all open windows.";
    Edge => "import-edge", PROFILES;
    Firefox => "import-firefox", PROFILES;
    Floorp => "import-floorp", PROFILES;
    Helium => "import-helium", PROFILES;
    LibreWolf => "import-librewolf", PROFILES;
    Opera => "import-opera", PROFILES;
    Safari => "import-safari", "Include the Favourites bar. Safari may require Full Disk Access.";
    Vivaldi => "import-vivaldi", PROFILES;
    Waterfox => "import-waterfox", PROFILES;
    Zen => "import-zen", "Keep workspaces and folders grouped by profile.";
}

const TABS: Entry = Entry::new(
    "import-open-tabs",
    "Include open tabs",
    "Reopen saved windows and workspaces as spaces. You’ll need to sign in again.",
);
const HISTORY: Entry = Entry::new(
    "import-browsing-history",
    "Include browsing history",
    "Copy up to 50,000 recent addresses per profile on the next browser import only.",
);
const FILE: Entry = Entry::new(
    "import-bookmarks-file",
    "Import bookmarks or tabs",
    "Choose HTML, Chromium or Safari bookmarks, an Arc sidebar or a Dia Markdown export.",
)
.keywords(&[
    "html",
    "json",
    "plist",
    "chrome",
    "chromium",
    "firefox",
    "safari",
    "arc",
    "open",
    "dia",
    "markdown",
    "md",
    "import a browser export",
    "from a file",
]);
const ARC_TABS: Entry = Entry::new(
    "import-arc-tabs",
    "Recover unpinned Arc tabs",
    "Choose StorableSidebar.json to bookmark unpinned tabs by space without opening them.",
)
.keywords(&["arc", "recover", "today", "tabs", "spaces"]);
const EXPORT: Entry = Entry::new(
    "export-bookmarks",
    "Export bookmarks",
    "Save bookmarks as an HTML file you can import into another browser.",
)
.keywords(&["html", "backup", "save", "download"]);

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let tabs = preference(
        cx,
        &TABS,
        |s| !s.bookmark_import.skip_tabs,
        |s, on| s.bookmark_import.skip_tabs = !on,
    );
    let history = preference(
        cx,
        &HISTORY,
        |s| s.bookmark_import.include_history,
        |s, on| s.bookmark_import.include_history = on,
    );
    let options = section("Import options", cx.theme, [tabs, history]);
    let mut sections = vec![options];
    let mut available: Vec<_> = import_status(cx, false).into_iter().collect();
    for &source in BROWSERS {
        let entry = browser_entry(source);
        if (entry.visible)(cx.state) {
            available.push(setting(cx, entry, source_control(cx, source)));
        }
    }
    if !available.is_empty() {
        sections.push(section("Import from a browser", cx.theme, available));
    }
    sections.extend([from_file(cx), export(cx)]);
    sections
}

fn from_file(cx: &PageContext) -> El {
    let choose = Button::new("Choose File…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(AppState::import_browser_export)
        .build(&cx.kit)
        .key("bookmark-import-file");
    let recover = Button::new("Choose Sidebar…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(AppState::recover_arc_tabs)
        .build(&cx.kit)
        .key("bookmark-recover-arc-tabs");
    let rows = [setting(cx, &FILE, choose), setting(cx, &ARC_TABS, recover)]
        .into_iter()
        .chain(import_status(cx, true));
    section("Import from a file", cx.theme, rows)
}

fn export(cx: &PageContext) -> El {
    let save = Button::new("Export…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut AppState, tx| state.export_bookmarks(tx))
        .build(&cx.kit)
        .key("bookmark-export");
    section("Export", cx.theme, [setting(cx, &EXPORT, save)])
}
