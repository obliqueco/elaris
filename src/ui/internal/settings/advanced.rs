// SPDX-License-Identifier: GPL-3.0-only

//! Advanced: platform options and the configuration file.

use elaris_ui::tok::type_;
use elaris_ui::{El, col, text};
use elaris_ui_kit::{Button, ButtonVariant, Dialog};

use crate::app::AppState;
#[cfg(elaris_ui = "linux")]
use crate::ui::components::menu::Dropdown;
use crate::ui::components::widgets::{actions, dialog_actions, dialog_message, row_title};
use crate::ui::internal::PageContext;
use crate::ui::theme;

use super::entry::Entry;
#[cfg(elaris_ui = "linux")]
use super::row::described;
#[cfg(elaris_ui = "macos")]
use super::row::preference;
use super::row::setting;
use super::section;

#[cfg(elaris_ui = "macos")]
const DOCK_TAG: Entry = Entry::new(
    "dock-tag",
    "Show a build label on the Dock icon",
    "Identify test versions of Elaris with a DEV or ALPHA badge.",
)
.keywords(&["dock", "icon", "badge", "dev", "alpha"]);
#[cfg(elaris_ui = "linux")]
const WINDOW_FRAME: Entry = Entry::new(
    "window-frame",
    "Window frame",
    "Choose whether Elaris or the system draws the title bar and borders. Restart Elaris to apply changes.",
)
.keywords(&["decorations", "titlebar", "tiling", "csd", "ssd"]);
const CONFIG_FILE: Entry = Entry::new(
    "config-file",
    "Configuration file",
    "Edit config.toml, then select Reload to apply your changes.",
)
.keywords(&["toml", "edit", "reload", "settings file"]);
const CONFIG_FOLDER: Entry = Entry::new(
    "config-folder",
    "Configuration folder",
    "Open the folder that contains the config.toml used by this Space.",
)
.keywords(&["reveal", "finder", "directory", "show in folder"]);
const RESET: Entry = Entry::new(
    "reset-settings",
    "Reset settings and shortcuts",
    "Site permissions, custom search engines and custom filters won’t change.",
)
.keywords(&["defaults", "restore", "factory", "reset all settings"]);

pub(super) const ENTRIES: &[&Entry] = &[
    &CONFIG_FILE,
    &CONFIG_FOLDER,
    #[cfg(elaris_ui = "macos")]
    &DOCK_TAG,
    #[cfg(elaris_ui = "linux")]
    &WINDOW_FRAME,
    &RESET,
];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    vec![
        configuration(cx),
        #[cfg(elaris_ui = "macos")]
        dock_icon(cx),
        #[cfg(elaris_ui = "linux")]
        window_frame(cx),
        reset(cx),
    ]
}

#[cfg(elaris_ui = "macos")]
fn dock_icon(cx: &mut PageContext) -> El {
    section(
        "Dock",
        "Test builds",
        cx.theme,
        [preference(
            cx,
            &DOCK_TAG,
            |s| s.settings.show_dock_tag,
            AppState::set_show_dock_tag,
        )],
    )
}

#[cfg(elaris_ui = "linux")]
fn window_frame(cx: &mut PageContext) -> El {
    use crate::app::LinuxDecorations;
    use elaris_core::settings::WindowDecorations;

    let select = Dropdown::setting("settings-window-frame", WINDOW_FRAME.title)
        .options(WindowDecorations::ALL.map(|mode| (mode, mode.label())))
        .current(cx.state.settings.window_decorations)
        .on_choose(AppState::set_window_decorations)
        .build(cx.state, cx.theme, cx.overlays);
    let description = match LinuxDecorations::override_setting() {
        Some(mode) => format!(
            "ELARIS_LINUX_DECORATIONS is set, so Elaris uses the {} frame.",
            mode.label().to_lowercase()
        ),
        None if cfg!(target_os = "windows") => {
            "Automatic uses the Elaris frame. Choose System for \
            the Windows title bar. Restart Elaris to apply changes."
                .to_owned()
        }
        None => "Automatic uses the system frame on tiling desktops. With a system frame, \
                 the toolbar stays visible. Restart Elaris to apply changes."
            .to_owned(),
    };
    if cx.state.restart_notice {
        restart_notice(cx);
    }
    section(
        "Window",
        "Title bar and borders",
        cx.theme,
        [described(cx, &WINDOW_FRAME, &description, select)],
    )
}

/// Tells the user the new frame needs a restart. Open windows keep the frame they opened with.
#[cfg(elaris_ui = "linux")]
fn restart_notice(cx: &mut PageContext) {
    let kit = cx.theme.dialog_kit();
    let dismiss = |state: &mut AppState| state.restart_notice = false;
    let ok = Button::new("OK")
        .variant(ButtonVariant::Neutral)
        .on_press(dismiss)
        .build(&kit)
        .key("restart-notice-ok")
        .autofocus();
    Dialog::new("restart-notice", "Restart to apply")
        .open(true)
        .fit()
        .width(theme::PAGE_DIALOG_WIDTH)
        .on_close(dismiss)
        .child(dialog_message(
            cx.theme,
            "Elaris will use the new window frame the next time it opens.",
        ))
        .child(dialog_actions(&kit, [ok]))
        .build(&kit, cx.overlays);
}

fn configuration(cx: &mut PageContext) -> El {
    let open = Button::new("Open File")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut AppState| state.open_config_file())
        .build(&cx.kit);
    let reload = Button::new("Reload")
        .variant(ButtonVariant::GhostMuted)
        .on_press(|state: &mut AppState| state.reload_configuration())
        .build(&cx.kit);
    let reveal = Button::new("Open Folder")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut AppState| state.open_config_folder())
        .build(&cx.kit);
    let mut rows = vec![
        setting(cx, &CONFIG_FILE, actions([open, reload])),
        setting(cx, &CONFIG_FOLDER, reveal),
    ];
    let issues = [
        cx.state.configuration_issue.as_deref(),
        cx.state.configuration_save_issue.as_deref(),
    ];
    if issues.iter().any(Option::is_some) {
        rows.push(
            col()
                .key("configuration-issue")
                .w_full()
                .gap(theme::PAGE_ROW_COPY_GAP)
                .role("alert")
                .child(row_title("Configuration needs attention", cx.theme))
                .child(
                    text(issues.into_iter().flatten().collect::<Vec<_>>().join("\n"))
                        .font(type_::BODY)
                        .color(cx.theme.text_muted)
                        .wrap_anywhere(),
                ),
        );
    }
    section("Configuration", "Manual edits", cx.theme, rows)
}

/// Putting every setting back is destructive, so it asks first.
fn reset(cx: &mut PageContext) -> El {
    if cx.state.settings_reset_confirm {
        reset_dialog(cx);
    }
    let control = Button::new("Reset\u{2026}")
        .variant(ButtonVariant::Danger)
        .on_press(|state: &mut AppState| state.settings_reset_confirm = true)
        .build(&cx.kit);
    section(
        "Reset",
        "Default settings",
        cx.theme,
        [setting(cx, &RESET, control)],
    )
}

fn reset_dialog(cx: &mut PageContext) {
    let kit = cx.theme.dialog_kit();
    let cancel = |state: &mut AppState| state.settings_reset_confirm = false;
    let confirm = Button::new("Reset Settings")
        .variant(ButtonVariant::Danger)
        .on_press(|state: &mut AppState| state.reset_settings())
        .build(&kit)
        .key("reset-settings-confirm");
    let keep = Button::new("Cancel")
        .variant(ButtonVariant::Neutral)
        .on_press(cancel)
        .build(&kit)
        .key("reset-settings-cancel")
        .autofocus();
    let shared = if cx.state.shared_groups().is_empty() {
        ""
    } else {
        " Settings shared across all Spaces reset everywhere."
    };
    Dialog::new("reset-settings", "Reset settings?")
        .open(true)
        .fit()
        .width(theme::PAGE_DIALOG_WIDTH)
        .on_close(cancel)
        .child(dialog_message(
            cx.theme,
            format!(
                "This resets settings and keyboard shortcuts for this Space and others that share its history. It also removes link rules, Shields exceptions, sites kept awake, and zoom and dark mode choices for individual sites.{shared} Site permissions, custom search engines and custom filters are kept."
            ),
        ))
        .child(dialog_actions(&kit, [keep, confirm]))
        .build(&kit, cx.overlays);
}
