// SPDX-License-Identifier: GPL-3.0-only

//! Privacy & security: browsing data, website privacy, content blocking and the privacy notice.

use elaris_core::settings::{BrowsingDataKind, ContentBlockList};
use elaris_ui::tok::type_;
use elaris_ui::{El, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::{self, AppState};
use crate::ui::components::widgets;
use crate::ui::internal::PageContext;
use crate::ui::internal::clear_data;

use super::blocking;
use super::entry::Entry;
use super::row::{described, preference, setting};
use super::section;

const GPC: Entry = Entry::new(
    "global-privacy-control",
    "Ask websites not to sell or share my personal information",
    "Send the Global Privacy Control signal in all profiles and private windows. Restart Elaris to apply changes.",
)
.keywords(&["gpc", "sec-gpc", "do not sell", "website privacy"]);
const NOTICE: Entry = Entry::new(
    "privacy-notice",
    "How Elaris handles your data",
    "See what stays on this device, what gets shared and how private windows work.",
)
.keywords(&[
    "private browsing",
    "private windows",
    "incognito",
    "policy",
    "telemetry",
]);
const CLEAR_DATA: Entry = Entry::new(
    "clear-browsing-data",
    "Clear browsing data",
    "Choose which history, cookies, site data and cached files to remove.",
)
.keywords(&["delete", "cookies", "cache", "history", "wipe"]);
const CLEAR_ON_QUIT: Entry = Entry::new(
    "clear-on-quit",
    "Clear on quit",
    "Choose what Elaris deletes when you quit.",
)
.keywords(&[
    "cookies",
    "site data",
    "history",
    "cache",
    "download history",
    "exit",
    "close",
    "automatic",
    "delete",
]);

pub(super) const ENTRIES: &[&Entry] = &[
    &CLEAR_DATA,
    &CLEAR_ON_QUIT,
    &GPC,
    &blocking::BLOCKING,
    &blocking::MODE,
    &blocking::filter(ContentBlockList::EasyList),
    &blocking::filter(ContentBlockList::EasyPrivacy),
    &blocking::filter(ContentBlockList::CookieNotices),
    &blocking::filter(ContentBlockList::Annoyances),
    &blocking::filter(ContentBlockList::German),
    &blocking::filter(ContentBlockList::French),
    &blocking::filter(ContentBlockList::Spanish),
    &blocking::SUBSCRIPTION,
    &blocking::FILTER_FILE,
    &blocking::CUSTOM_RULES,
    &NOTICE,
];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let mut sections = vec![
        browsing_data(cx),
        website_privacy(cx),
        blocking::content_blocking(cx),
    ];
    sections.extend(blocking::filter_lists(cx));
    sections.extend(blocking::custom_filters(cx));
    sections.push(notice(cx));
    sections
}

fn website_privacy(cx: &mut PageContext) -> El {
    let row = if cx.state.engine_owner().default_session() {
        preference(
            cx,
            &GPC,
            AppState::gpc_switch_value,
            AppState::set_global_privacy_control,
        )
    } else {
        let value = if cx.state.global_privacy_control() {
            "On"
        } else {
            "Off"
        };
        described(
            cx,
            &GPC,
            "Manage Global Privacy Control in a regular window of the default profile. Changes apply after you restart Elaris.",
            text(value).font(type_::BODY).color(cx.theme.text_muted),
        )
    };
    section("Website privacy", cx.theme, [row])
}

fn notice(cx: &mut PageContext) -> El {
    let control = Button::new("Read")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(app::open_privacy_notice)
        .build(&cx.kit)
        .key("settings-privacy-notice");
    section("Privacy notice", cx.theme, [setting(cx, &NOTICE, control)])
}

fn browsing_data(cx: &mut PageContext) -> El {
    if let Some(dialog) = cx.state.clear_data {
        clear_data::dialog(dialog, cx);
    }
    let open = Button::new("Clear data…")
        .variant(ButtonVariant::Neutral)
        .on_press(AppState::open_clear_data)
        .build(&cx.kit)
        .key("settings-clear-data");
    let description = match (
        cx.state.clear_data_failure(),
        cx.state.browsing_data_size_bytes,
    ) {
        (Some(failure), _) => failure.to_owned(),
        (None, Some(bytes)) => {
            format!(
                "{} Using {}.",
                CLEAR_DATA.description,
                format_data_size(bytes)
            )
        }
        (None, None) => CLEAR_DATA.description.to_owned(),
    };
    let mut rows = vec![described(cx, &CLEAR_DATA, &description, open)];
    let expanded = cx.state.clear_on_quit_expanded;
    let chosen = &cx.state.settings.clear_on_quit;
    let summary = if cx.state.previous_quit_cleanup_incomplete() {
        "The last cleanup may not have finished. You can clear data manually above.".to_owned()
    } else if expanded {
        "Clear the selected data each time you quit. Force quitting may skip this.".to_owned()
    } else if chosen.is_empty() {
        "Off. Nothing is set to clear automatically.".to_owned()
    } else {
        chosen
            .iter()
            .map(|kind| kind.label())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let choose = Button::new(if expanded {
        "Hide options"
    } else {
        "Show options"
    })
    .variant(ButtonVariant::Neutral)
    .on_press(|state: &mut AppState| state.clear_on_quit_expanded = !state.clear_on_quit_expanded)
    .build(&cx.kit)
    .key("settings-clear-on-quit-options")
    .expanded(expanded)
    .label("Choose what to clear on quit");
    rows.push(described(cx, &CLEAR_ON_QUIT, &summary, choose));
    if expanded {
        rows.extend(clear_on_quit(cx));
    }
    super::settings_rows(cx.theme, rows)
}

fn clear_on_quit(cx: &mut PageContext) -> [El; 4] {
    BrowsingDataKind::ALL.map(|kind| {
        let control = cx.switch(
            kind.key(),
            kind.label(),
            move |s| s.settings.clear_on_quit.contains(&kind),
            move |state, _, _| state.toggle_clear_on_quit(kind),
        );
        let description = match kind {
            BrowsingDataKind::History => "Removes visited pages, not bookmarks or open tabs.",
            BrowsingDataKind::SiteData => {
                "Signs you out of websites and removes saved website data."
            }
            BrowsingDataKind::Cache => "Removes local copies of previously loaded content.",
            BrowsingDataKind::DownloadHistory => {
                "Removes finished download records, not files on disk."
            }
        };
        widgets::switch_setting(cx, kind.label(), description, control).key(kind.key())
    })
}

fn format_data_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut amount = bytes as f64;
    let mut unit = 0;
    while amount >= 1024.0 && unit < UNITS.len() - 1 {
        amount /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{amount:.1} {}", UNITS[unit])
    }
}
