// SPDX-License-Identifier: GPL-3.0-only

//! Site settings: how pages load by default, and the exceptions saved for individual sites.

use elaris_ui::El;
use elaris_ui::text;
use elaris_ui::tok::type_;
use elaris_ui_kit::{Button, ButtonVariant, SegmentedControl};

use crate::app::AppState;
use crate::ui::components::menu::Dropdown;
use crate::ui::components::widgets::setting_with;
use crate::ui::internal::PageContext;
use elaris_core::permissions::AutoplayPolicy;

use super::entry::Entry;
use super::row::{marked, setting};
use super::section;

const ZOOM: Entry = Entry::new(
    "page-zoom",
    "Default page zoom",
    "Set the size of text and images. Sites with a saved zoom level keep it.",
)
.keywords(&["scale", "size", "magnify"]);
const AUTOPLAY: Entry = Entry::new(
    "autoplay",
    "Autoplay",
    "Choose what can play automatically. “Block audio” still allows muted video.",
)
.keywords(&["video", "audio", "media", "sound"]);
const EXCEPTIONS: Entry = Entry::new(
    "site-exceptions",
    "Saved site settings",
    "Review or reset permissions, zoom, autoplay and dark mode for individual sites.",
)
.keywords(&[
    "saved sites",
    "exceptions",
    "camera",
    "microphone",
    "location",
    "notifications",
    "permissions",
    "reset",
    "remove",
])
.when(|state| !state.browser.private);

pub(super) const ENTRIES: &[&Entry] = &[&ZOOM, &AUTOPLAY, &EXCEPTIONS];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    vec![defaults(cx), saved(cx)]
}

fn defaults(cx: &mut PageContext) -> El {
    const ZOOM_OPTIONS: [u16; 5] = [75, 90, 100, 125, 150];
    let current = cx.state.settings.page_zoom;
    let mut levels = ZOOM_OPTIONS.to_vec();
    if let Err(index) = levels.binary_search(&current) {
        levels.insert(index, current);
    }
    let zoom = Dropdown::setting("settings-page-zoom", ZOOM.title)
        .width(super::shell::control_width(cx))
        .options(levels.into_iter().map(|zoom| (zoom, format!("{zoom}%"))))
        .current(current)
        .on_choose(AppState::set_page_zoom)
        .build(cx.state, cx.theme, cx.overlays);
    let autoplay = SegmentedControl::new(
        &AutoplayPolicy::ALL.map(AutoplayPolicy::label),
        AutoplayPolicy::ALL
            .iter()
            .position(|policy| *policy == cx.state.settings.autoplay),
    )
    .min_width(super::shell::control_width(cx))
    .label(AUTOPLAY.title)
    .on_pick(|state: &mut AppState, index, _| {
        state.set_autoplay_default(AutoplayPolicy::ALL[index]);
    })
    .build(&cx.kit);
    section(
        "Defaults",
        cx.theme,
        [setting(cx, &ZOOM, zoom), setting(cx, &AUTOPLAY, autoplay)],
    )
}

/// The sites with saved settings, filtered by host, each with a reset.
fn saved(cx: &mut PageContext) -> El {
    // A private window keeps no site settings of its own, and leaves the saved ones alone.
    if cx.state.browser.private {
        return section(
            EXCEPTIONS.title,
            cx.theme,
            [text("Open a regular window to review saved site settings.")
                .font(type_::BODY)
                .color(cx.theme.text_muted)
                .wrap()],
        );
    }
    let all = cx.state.site_exceptions();
    if all.is_empty() {
        let hint = text("No saved settings yet. Changes to a site’s permissions, zoom, autoplay or dark mode will appear here.")
            .font(type_::BODY)
            .color(cx.theme.text_muted)
            .wrap();
        return section(
            EXCEPTIONS.title,
            cx.theme,
            [marked(cx, EXCEPTIONS.key(), hint)],
        );
    }
    let filter = super::row::filter(
        cx,
        &cx.state.site_filter,
        "site-filter",
        "Filter saved sites",
        |state| &mut state.site_filter,
        |state, _| state.site_filter.clear(),
    );
    let query = cx.state.site_filter.text.trim().to_lowercase();
    let mut rows = vec![marked(cx, EXCEPTIONS.key(), filter)];
    let last_site = all.len() == 1;
    let shown = all
        .into_iter()
        .filter(|site| site.host.contains(&query))
        .map(|site| {
            let detail = text(site.notes.join(" · "))
                .font(type_::BODY)
                .color(cx.theme.text_muted)
                .wrap();
            let host = site.host.clone();
            let reset = Button::new("Reset")
                .variant(ButtonVariant::Neutral)
                .on_press_tx(move |state: &mut AppState, tx| {
                    state.reset_site_exceptions(&host);
                    let target = if last_site {
                        state.site_filter.clear();
                        super::shell::SEARCH_FIELD
                    } else {
                        "site-filter"
                    };
                    if tx.by_keys() {
                        tx.focus(target, true);
                    }
                })
                .build(&cx.kit)
                .label(format!("Reset settings for {}", site.host));
            setting_with(cx, &site.host, detail, reset).key(format!("site-{}", site.host))
        });
    rows.extend(shown);
    if rows.len() == 1 {
        rows.push(super::row::unmatched(
            cx,
            "No matching sites",
            "site-filter",
            |state, _| state.site_filter.clear(),
        ));
    }
    section(EXCEPTIONS.title, cx.theme, rows)
}
