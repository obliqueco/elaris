// SPDX-License-Identifier: GPL-3.0-only

//! Bookmarks: importing from other browsers or a file, and exporting for them.

use elaris_bookmark_import::Source;
use elaris_ui::El;
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::components::bookmark_import::{import_status, source_control};
use crate::ui::internal::PageContext;
use crate::ui::theme;

use super::entry::Entry;
use super::row::{described, setting};
use super::section;

const KEYWORDS: &[&str] = &["bookmarks", "favorites", "favourites", "migrate", "switch"];

const fn source(id: &'static str, title: &'static str, description: &'static str) -> Entry {
    Entry::new(id, title, description).keywords(KEYWORDS)
}

/// One entry per browser, in [`Source::ALL`] order.
static SOURCES: [Entry; 16] = [
    Entry::new(
        "import-arc",
        "Arc",
        "Save favorites, pinned tabs and folders as bookmarks. Profiles and passwords stay in Arc.",
    ),
    source("import-dia", "Dia", "Bookmarks from Dia."),
    source("import-ardia", "Ardia", "Bookmarks from Ardia."),
    source("import-helium", "Helium", "Bookmarks from Helium."),
    Entry::new(
        "import-chrome",
        "Chrome",
        "Bookmarks from Chrome's most recent profile.",
    ),
    Entry::new(
        "import-safari",
        "Safari",
        "Bookmarks and the Favorites bar.",
    ),
    Entry::new(
        "import-firefox",
        "Firefox",
        "Bookmarks from Firefox's most recent profile.",
    ),
    source(
        "import-brave",
        "Brave",
        "Bookmarks from Brave's most recent profile.",
    ),
    source(
        "import-edge",
        "Edge",
        "Bookmarks from Edge's most recent profile.",
    ),
    source(
        "import-vivaldi",
        "Vivaldi",
        "Bookmarks from Vivaldi's most recent profile.",
    ),
    source("import-opera", "Opera", "Bookmarks from Opera."),
    source(
        "import-chromium",
        "Chromium",
        "Bookmarks from Chromium's most recent profile.",
    ),
    source(
        "import-zen",
        "Zen",
        "Bookmarks from Zen's most recent profile.",
    ),
    source(
        "import-librewolf",
        "LibreWolf",
        "Bookmarks from LibreWolf's most recent profile.",
    ),
    source(
        "import-waterfox",
        "Waterfox",
        "Bookmarks from Waterfox's most recent profile.",
    ),
    source(
        "import-floorp",
        "Floorp",
        "Bookmarks from Floorp's most recent profile.",
    ),
];
const FILE: Entry = Entry::new(
    "import-bookmarks-file",
    "Import from a file",
    "Use a bookmarks file exported from any browser: HTML, a Chromium or Safari bookmarks file, or Arc's StorableSidebar.json.",
)
.keywords(&[
    "html", "json", "plist", "chrome", "firefox", "safari", "arc", "open",
]);
const ARC_TABS: Entry = Entry::new(
    "import-arc-tabs",
    "Recover unpinned Arc tabs",
    "Choose StorableSidebar.json to save unpinned links as bookmarks by Space, without opening them.",
)
.keywords(&["arc", "recover", "today", "tabs", "spaces"]);
const EXPORT: Entry = Entry::new(
    "export-bookmarks",
    "Export bookmarks",
    "Save your bookmarks as an HTML file that Chrome, Safari, Firefox and others can import.",
)
.keywords(&["html", "backup", "save", "download"]);

pub(super) const ENTRIES: &[&Entry] = &[
    &SOURCES[0],
    &SOURCES[1],
    &SOURCES[2],
    &SOURCES[3],
    &SOURCES[4],
    &SOURCES[5],
    &SOURCES[6],
    &SOURCES[7],
    &SOURCES[8],
    &SOURCES[9],
    &SOURCES[10],
    &SOURCES[11],
    &SOURCES[12],
    &SOURCES[13],
    &SOURCES[14],
    &SOURCES[15],
    &FILE,
    &ARC_TABS,
    &EXPORT,
];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    vec![from_browsers(cx), from_file(cx), export(cx)]
}

/// Browsers found here come first; the rest stay listed beneath, dimmed.
fn from_browsers(cx: &PageContext) -> El {
    let mut sources: Vec<_> = Source::ALL.into_iter().zip(&SOURCES).collect();
    sources.sort_by_key(|(source, _)| !cx.state.bookmark_import.is_available(*source));
    let rows = sources.into_iter().map(|(source, entry)| {
        let control = source_control(cx, source);
        if cx.state.bookmark_import.is_available(source) {
            described(cx, entry, entry.description, control)
        } else {
            described(cx, entry, "No bookmarks found.", control).opacity(theme::UNAVAILABLE_OPACITY)
        }
    });
    section(
        "Import from a browser",
        cx.theme,
        rows.chain(import_status(cx, false)),
    )
}

fn from_file(cx: &PageContext) -> El {
    let choose = Button::new("Choose File…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut AppState, tx| state.import_bookmarks_from_file(tx, false))
        .build(&cx.kit)
        .key("bookmark-import-file");
    let recover = Button::new("Choose Sidebar…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut AppState, tx| state.import_bookmarks_from_file(tx, true))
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
