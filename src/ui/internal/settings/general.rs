// SPDX-License-Identifier: GPL-3.0-only

//! General: startup, quitting, the default browser and downloads.

use std::path::{Path, PathBuf};

use elaris_ui::tok::type_;
use elaris_ui::{El, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::components::menu::Dropdown;
use crate::ui::components::widgets::actions;
use crate::ui::internal::PageContext;
use elaris_core::settings::{DownloadDirectory, ProfileSwitchMode, StartupMode};

use super::entry::Entry;
use super::row::{described, page_link, preference, with_detail};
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
const PROFILE_SWITCH: Entry = Entry::new(
    "profile-switch",
    "When switching profiles",
    "Apply the profile to this space or open it in a new window.",
)
.keywords(&["profiles", "window", "personal", "work"]);
const CLOSE_PREVIOUS: Entry = Entry::new(
    "close-previous-window",
    "Close previous window",
    "Close this window when the new profile opens.",
)
.when(|state| state.settings.profile_switch_mode == ProfileSwitchMode::NewWindow);

const FEEDBACK_BAR: Entry = Entry::new(
    "feedback-button",
    "Show the feedback button in the sidebar",
    "Closing “Send feedback” hides it until you restart Elaris. Turn this off to keep it hidden.",
)
.keywords(&["hide", "dismiss"]);
const ASK_DOWNLOAD_LOCATION: Entry = Entry::new(
    "ask-download-location",
    "Ask where to save each file",
    "Choose a name and folder for each download.",
)
.keywords(&["downloads", "folder", "location", "prompt", "save as"]);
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
    &super::profiles::PROFILES,
    &super::profiles::DEFAULT_PROFILE,
    &PROFILE_SWITCH,
    &CLOSE_PREVIOUS,
    &super::profiles::ASK_NEW_TAB_PROFILE,
    &super::profiles::PROFILE_TABS_IN_OWN_SPACE,
    &super::profiles::SHARE_SETTINGS,
    &super::profiles::SITE_CONTAINERS,
    &FEEDBACK_BAR,
];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let browser = section(
        "Browser",
        "Links and imports",
        cx.theme,
        [
            default_browser(cx),
            page_link(cx, "settings-bookmarks", Some("Import or export data")),
        ],
    );
    let launch = section(
        "Startup & quitting",
        "Open tabs",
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
    vec![
        browser,
        launch,
        downloads(cx),
        super::profiles::profiles(cx),
        section(
            "Help & feedback",
            "Updates and support",
            cx.theme,
            [
                page_link(cx, super::ABOUT_CATEGORY, Some("About Elaris")),
                preference(
                    cx,
                    &FEEDBACK_BAR,
                    |s| s.settings.show_feedback_bar,
                    AppState::set_show_feedback_bar,
                ),
            ],
        ),
    ]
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
    let select = Dropdown::setting("settings-startup", STARTUP.title)
        .width(super::shell::control_width(cx))
        .options(OPTIONS.map(|option| (option, option.label())))
        .current(startup)
        .on_choose(AppState::set_startup)
        .build(cx.state, cx.theme, cx.overlays);
    described(cx, &STARTUP, description, select)
}

pub(super) fn profile_switch(cx: &mut PageContext) -> Vec<El> {
    let mode = cx.state.settings.profile_switch_mode;
    let description = match mode {
        ProfileSwitchMode::SameWindow => {
            "Tabs in this space reopen in the new profile, using its sign-ins."
        }
        ProfileSwitchMode::NewWindow => "Open the new profile in a separate window.",
    };
    let select = Dropdown::setting("settings-profile-switch", PROFILE_SWITCH.title)
        .width(super::shell::control_width(cx))
        .options(ProfileSwitchMode::ALL.map(|mode| (mode, mode.label())))
        .current(mode)
        .on_choose(AppState::set_profile_switch_mode)
        .build(cx.state, cx.theme, cx.overlays);
    let mut rows = vec![described(cx, &PROFILE_SWITCH, description, select)];
    if (CLOSE_PREVIOUS.visible)(cx.state) {
        rows.push(preference(
            cx,
            &CLOSE_PREVIOUS,
            |state| state.settings.close_previous_window,
            AppState::set_close_previous_window,
        ));
    }
    rows
}

fn default_browser(cx: &PageContext) -> El {
    let description = match (&cx.state.default_browser_error, cx.state.default_browser) {
        (Some(error), _) => error.as_str(),
        (None, Some(true)) => "Elaris opens web links from other apps.",
        (None, _) => DEFAULT_BROWSER.description,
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
    let restore = Button::new("Restore Default")
        .variant(ButtonVariant::GhostMuted)
        .disabled(cx.state.settings.download_directory == DownloadDirectory::Default)
        .on_press(|state: &mut AppState| state.set_download_directory(DownloadDirectory::Default))
        .build(&cx.kit);
    section(
        "Downloads",
        "Save location and prompts",
        cx.theme,
        [
            with_detail(cx, &DOWNLOADS, path, actions([change, restore]).flex_wrap()),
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
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from)
        && let Ok(relative) = path.strip_prefix(home)
    {
        if relative.as_os_str().is_empty() {
            "~".to_owned()
        } else {
            format!("~/{}", relative.display())
        }
    } else {
        path.display().to_string()
    }
}
