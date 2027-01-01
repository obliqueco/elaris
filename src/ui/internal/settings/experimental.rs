// SPDX-License-Identifier: GPL-3.0-only

use super::{PageContext, entry::Entry, row::preference, section};
use crate::app::AppState;
use elaris_ui::El;

struct Experiment {
    entry: Entry,
    enabled: fn(&AppState) -> bool,
    set: fn(&mut AppState, bool),
}

const EXPERIMENTS: &[Experiment] = &[
    Experiment {
        entry: Entry::new(
            "webpage-themes",
            "Use webpage themes",
            "Match the window to the active page’s colour instead of your space theme.",
        )
        .keywords(&[
            "experimental",
            "labs",
            "website",
            "theme-color",
            "tint",
            "custom",
        ]),
        enabled: |s| s.settings.webpage_themes,
        set: AppState::set_webpage_themes,
    },
    Experiment {
        entry: Entry::new(
            "enable-containers",
            "Containers",
            "Keep logins and site data separate within a profile.",
        )
        .keywords(&["experimental", "beta", "spaces", "accounts", "cookies"]),
        enabled: |s| s.settings.containers_enabled,
        set: AppState::set_containers_enabled,
    },
];

pub(super) const ENTRIES: &[&Entry] = &{
    let mut entries = [&EXPERIMENTS[0].entry; EXPERIMENTS.len()];
    let mut i = 0;
    while i < entries.len() {
        entries[i] = &EXPERIMENTS[i].entry;
        i += 1;
    }
    entries
};

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let theme = cx.theme;
    let rows = EXPERIMENTS
        .iter()
        .map(|feature| preference(cx, &feature.entry, feature.enabled, feature.set));
    vec![section("Experiments", theme, rows)]
}
