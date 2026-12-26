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
use super::row::{described, preference, setting, with_detail};
use super::section;

const STARTUP: Entry = Entry::new(
    "startup",
    "When Elaris opens",
    "Reopen your tabs or start with a blank window.",
)
.keywords(&[
    "launch", "restore", "session", "startup", "continue", "previous",
]);
const QUIT: Entry = Entry::new(
    "confirm-quit",
    "Ask before quitting",
    "Prevents closing Elaris and all your tabs by accident.",
)
.keywords(&["exit", "close", "warn", "quit confirmation"]);
const DEFAULT_BROWSER: Entry = Entry::new(
    "default-browser",
    "Default web browser",
    "Open web links from other apps in Elaris.",
)
.keywords(&["links", "make default"]);
const DOWNLOADS: Entry = Entry::new(
    "download-location",
    "Download location",
    "The folder your downloads are saved to.",
)
.keywords(&["folder", "directory", "save"]);
const PROFILE_SWITCH: Entry = Entry::new(
    "profile-switch",
    "Switching profiles",
    "Set the current space’s profile, or open the other profile in a new window.",
)
.keywords(&["profiles", "window", "personal", "work"]);
const CLOSE_PREVIOUS: Entry = Entry::new(
    "close-previous-window",
    "Close previous window",
    "Close this window once the new profile window is ready.",
)
.when(|state| state.settings.profile_switch_mode == ProfileSwitchMode::NewWindow);

const FEEDBACK_BAR: Entry = Entry::new(
    "feedback-button",
    "Show the Send feedback button",
    "Closing the button hides it only until you restart Elaris.",
)
.keywords(&["feedback", "report", "bug", "suggestion", "sidebar", "hide"]);
const HIDE_IDLE_DOWNLOADS: Entry = Entry::new(
    "hide-idle-downloads",
    "Hide the Downloads button at startup",
    "It appears after your first download and stays until you quit.",
)
.keywords(&["toolbar", "sidebar", "history", "hide", "downloads"]);
pub(super) const ENTRIES: &[&Entry] = &[
    &STARTUP,
    &QUIT,
    &DEFAULT_BROWSER,
    &DOWNLOADS,
    &FEEDBACK_BAR,
    &HIDE_IDLE_DOWNLOADS,
    &PROFILE_SWITCH,
    &CLOSE_PREVIOUS,
    &super::profiles::PROFILES,
    &super::profiles::SHARE_SETTINGS,
    &super::profiles::ASK_NEW_TAB_PROFILE,
    &super::profiles::PROFILE_TABS_IN_OWN_SPACE,
];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let startup = super::settings_rows(
        cx.theme,
        [
            default_browser(cx),
            startup(cx),
            preference(
                cx,
                &QUIT,
                |s| s.settings.confirm_quit,
                AppState::set_confirm_quit,
            ),
            preference(
                cx,
                &FEEDBACK_BAR,
                |s| s.settings.show_feedback_bar,
                AppState::set_show_feedback_bar,
            ),
        ],
    );
    vec![startup, downloads(cx), super::profiles::profiles(cx)]
}

fn startup(cx: &mut PageContext) -> El {
    const OPTIONS: [StartupMode; 2] = [StartupMode::RestoreSession, StartupMode::BlankWindow];
    let select = Dropdown::new("settings-startup", "Startup behavior")
        .width(super::shell::control_width(cx))
        .options(OPTIONS.map(|option| (option, option.label())))
        .current(cx.state.app_setting(|settings| settings.startup))
        .on_choose(AppState::set_startup)
        .build(cx.state, cx.theme, cx.overlays);
    setting(cx, &STARTUP, select)
}

pub(super) fn profile_switch(cx: &mut PageContext) -> Vec<El> {
    let select = Dropdown::new("settings-profile-switch", "Profile switching")
        .width(super::shell::control_width(cx))
        .options(ProfileSwitchMode::ALL.map(|mode| (mode, mode.label())))
        .current(cx.state.settings.profile_switch_mode)
        .on_choose(AppState::set_profile_switch_mode)
        .build(cx.state, cx.theme, cx.overlays);
    let mut rows = vec![setting(cx, &PROFILE_SWITCH, select)];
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
    let change = Button::new("Change…")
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
        cx.theme,
        [
            with_detail(cx, &DOWNLOADS, path, actions([change, restore]).flex_wrap()),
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
