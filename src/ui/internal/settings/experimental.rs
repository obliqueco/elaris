// SPDX-License-Identifier: GPL-3.0-only

use super::row::{marked, preference};
use super::{PageContext, entry::Entry, section};
use crate::app::AppState;
use crate::ui::components::widgets;
use crate::ui::theme;
use elaris_ui::El;
use elaris_ui_kit::{Button, ButtonVariant, Dialog};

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

const MOVE_SPACES: Entry = Entry::new(
    "move-spaces",
    "Move Back…",
    "Return each Space to its profile’s original container.",
)
.when(|state| state.container_space_count() > 0);

pub(super) const ENTRIES: &[&Entry] = &{
    let mut entries = [&MOVE_SPACES; EXPERIMENTS.len() + 1];
    let mut i = 0;
    while i < EXPERIMENTS.len() {
        entries[i] = &EXPERIMENTS[i].entry;
        i += 1;
    }
    entries
};

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let theme = cx.theme;
    let mut rows: Vec<_> = EXPERIMENTS
        .iter()
        .map(|feature| preference(cx, &feature.entry, feature.enabled, feature.set))
        .collect();
    let count = cx.state.container_space_count();
    if count > 0 {
        let (title, description) = if count == 1 {
            (
                "1 Space still uses a container".to_owned(),
                "Return it to its profile’s original container.",
            )
        } else {
            (
                format!("{count} Spaces still use containers"),
                MOVE_SPACES.description,
            )
        };
        let action = Button::new(MOVE_SPACES.title)
            .disabled(cx.state.moving_spaces())
            .on_press(AppState::ask_move_spaces)
            .build(&cx.kit)
            .key(MOVE_SPACES.id);
        let row = widgets::setting(cx, &title, description, action);
        rows.push(marked(cx, MOVE_SPACES.key(), row));
        if cx.state.spaces_ui.move_confirm.is_some() {
            move_dialog(cx, count);
        }
    }
    vec![section("Experiments", theme, rows)]
}

fn move_dialog(cx: &mut PageContext, count: usize) {
    let kit = cx.theme.dialog_kit();
    let cancel = |state: &mut AppState| state.spaces_ui.move_confirm = None;
    let keep = Button::new("Cancel")
        .on_press(cancel)
        .build(&kit)
        .autofocus();
    let confirm = Button::new("Move Back")
        .variant(ButtonVariant::Submit)
        .on_press_tx(AppState::move_spaces_back)
        .build(&kit)
        .key("move-spaces-confirm");
    let title = if count == 1 {
        "Move 1 Space back?".to_owned()
    } else {
        format!("Move {count} Spaces back?")
    };
    Dialog::new("move-spaces-dialog", title)
        .open(true)
        .fit()
        .width(theme::PAGE_DIALOG_WIDTH)
        .on_close(cancel)
        .child(widgets::dialog_message(
            cx.theme,
            "Save your work first. Affected tabs will reload in all windows and you may need to sign in again. Your containers and their data stay saved.",
        ))
        .child(widgets::dialog_actions(&kit, [keep, confirm]))
        .build(&kit, cx.overlays);
}
