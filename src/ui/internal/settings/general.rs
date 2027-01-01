// SPDX-License-Identifier: GPL-3.0-only

//! General: startup, quitting, the default browser and downloads.

use std::path::Path;

use elaris_ui::tok::type_;
use elaris_ui::{El, text};
use elaris_ui_kit::{Button, ButtonVariant, SegmentedControl};

use crate::app::AppState;
use crate::ui::components::menu::Dropdown;
use crate::ui::components::widgets::actions;
use crate::ui::internal::PageContext;
use elaris_core::settings::{DownloadDirectory, StartupMode};

use super::entry::Entry;
use super::row::{described, preference, with_detail};
use super::section;

const STARTUP: Entry = Entry::new(
    "startup",
    "On startup",
    "Restore your previous session or open a blank window.",
)
.keywords(&[
    "launch",
    "restore tabs",
    "session",
    "continue",
    "previous",
    "when Elaris opens",
]);
const QUIT: Entry = Entry::new(
    "confirm-quit",
    "Ask before quitting",
    "Prevents closing Elaris and all your tabs by accident.",
)
.keywords(&["exit", "close", "warn", "quit confirmation"]);
const DEFAULT_BROWSER: Entry = Entry::new(
    "default-browser",
    "Default browser",
    "Use Elaris to open web links from other apps.",
)
.keywords(&["links", "make default", "web browser"]);
const DOWNLOADS: Entry = Entry::new(
    "download-location",
    "Downloads folder",
    "Choose the folder where Elaris saves downloads.",
)
.keywords(&["download location", "directory", "save"]);
const ASK_DOWNLOAD_LOCATION: Entry =
    Entry::new("ask-download-location", "Ask where to save each file", "").keywords(&[
        "downloads",
        "folder",
        "location",
        "prompt",
        "save as",
        "name",
    ]);
const HIDE_IDLE_DOWNLOADS: Entry = Entry::new(
    "hide-idle-downloads",
    "Show the Downloads button only after a download",
    "Starts hidden each time you open Elaris. The keyboard shortcut still opens Downloads.",
)
.keywords(&[
    "toolbar",
    "sidebar",
    "history",
    "hide",
    "downloads",
    "startup",
    "Hide the Downloads button at startup",
]);
pub(super) const ENTRIES: &[&Entry] = &[
    &DEFAULT_BROWSER,
    &STARTUP,
    &QUIT,
    &DOWNLOADS,
    &ASK_DOWNLOAD_LOCATION,
    &HIDE_IDLE_DOWNLOADS,
    &super::profiles::SPACES,
    &super::profiles::START_IN,
    &super::profiles::SHARE_SETTINGS,
    &super::profiles::CONTAINERS,
];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let browser = section("Browser", cx.theme, [default_browser(cx)]);
    let launch = section(
        "Startup & quitting",
        cx.theme,
        [
            startup(cx),
            preference(
                cx,
                &QUIT,
                |s| s.settings.confirm_quit,
                AppState::set_confirm_quit,
            ),
        ],
    );
    let mut sections = vec![browser, launch, downloads(cx)];
    if (super::profiles::SPACES.visible)(cx.state) {
        sections.push(super::profiles::section(cx));
    }

    sections
}

fn startup(cx: &mut PageContext) -> El {
    const OPTIONS: [StartupMode; 2] = [StartupMode::RestoreSession, StartupMode::BlankWindow];
    let startup = cx.state.app_setting(|settings| settings.startup);
    let description = match startup {
        StartupMode::RestoreSession => "Reopen the tabs you had open when you quit.",
        StartupMode::BlankWindow => {
            "Start with no page open. Only favourites and pinned tabs come back."
        }
    };
    let width = super::shell::shrinking_control_width(cx);
    if cx.narrow() {
        let select = Dropdown::setting("settings-startup", STARTUP.title)
            .width(width)
            .options(OPTIONS.map(|option| (option, option.label())))
            .current(startup)
            .on_choose(AppState::set_startup)
            .build(cx.state, cx.theme, cx.overlays);
        return described(cx, &STARTUP, description, select);
    }
    let select = SegmentedControl::new(
        &["Last session", "Blank window"],
        OPTIONS.iter().position(|&mode| mode == startup),
    )
    .min_width(width)
    .label(STARTUP.title)
    .description(0, OPTIONS[0].label())
    .description(1, OPTIONS[1].label())
    .on_pick(|state: &mut AppState, index, _| state.set_startup(OPTIONS[index]))
    .build(&cx.kit)
    .key("settings-startup");
    described(cx, &STARTUP, description, select)
}

fn default_browser(cx: &PageContext) -> El {
    let description = match (&cx.state.default_browser_error, cx.state.default_browser) {
        (Some(error), _) => error.as_str(),
        (None, Some(true)) => "Elaris opens web links from other apps.",
        (None, _) => "",
    };
    let control = if cx.state.default_browser == Some(true) {
        text("Current default")
            .font(type_::LABEL)
            .color(cx.theme.text_muted)
    } else {
        Button::new("Make Default")
            .variant(ButtonVariant::Neutral)
            .on_press(|state: &mut AppState| state.make_default_browser())
            .build(&cx.kit)
    };
    described(cx, &DEFAULT_BROWSER, description, control)
}

fn downloads(cx: &mut PageContext) -> El {
    let directory = cx.state.download_directory();
    let full_path = directory.display().to_string();
    let path = text(display_path(&directory))
        .font(type_::BODY)
        .color(cx.theme.text_muted)
        .truncate()
        .help_when_truncated(full_path);
    let change = Button::new("Choose Folder…")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(AppState::choose_download_directory)
        .build(&cx.kit);
    let restore = (cx.state.settings.download_directory != DownloadDirectory::Default).then(|| {
        Button::new("Restore Default")
            .variant(ButtonVariant::GhostMuted)
            .on_press(|state: &mut AppState| {
                state.set_download_directory(DownloadDirectory::Default)
            })
            .build(&cx.kit)
    });
    section(
        "Downloads",
        cx.theme,
        [
            with_detail(
                cx,
                &DOWNLOADS,
                path,
                actions([change].into_iter().chain(restore)).flex_wrap(),
            ),
            preference(
                cx,
                &ASK_DOWNLOAD_LOCATION,
                |s| s.settings.ask_download_location,
                AppState::set_ask_download_location,
            ),
            preference(
                cx,
                &HIDE_IDLE_DOWNLOADS,
                |s| s.settings.hide_idle_downloads_button,
                AppState::set_hide_idle_downloads_button,
            ),
        ],
    )
}

/// Shortens paths under the home directory to `~/…`.
fn display_path(path: &Path) -> String {
    if let Some(home) = std::env::home_dir()
        && let Ok(relative) = path.strip_prefix(home)
    {
        if relative.as_os_str().is_empty() {
            "~".to_owned()
        } else {
            Path::new("~").join(relative).display().to_string()
        }
    } else {
        path.display().to_string()
    }
}
