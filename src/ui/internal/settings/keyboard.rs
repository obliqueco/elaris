// SPDX-License-Identifier: GPL-3.0-only

//! Keyboard shortcuts: every rebindable action with its keys. Clicking the keys listens for new
//! ones; the changes are saved to `[keybindings]` in `config.toml`.

use elaris_core::keybindings::Chord;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, memo, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::shortcuts::{self, Conflict, Shortcut};
use crate::ui::components::controls;
use crate::ui::components::keycap::keycap_row;
use crate::ui::components::widgets::{self, inline_setting, row_title, setting_with};
use crate::ui::icons;
use crate::ui::internal::PageContext;
use crate::ui::theme;

use super::row::highlight;

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let conflicts = shortcuts::conflicts(&cx.state.settings.keybindings);
    let mut sections = vec![overview(cx, &conflicts)];
    let query = cx.state.shortcut_filter.text.trim().to_lowercase();
    let colours = cx.theme.digest();
    for group in shortcuts::settings_list().chunk_by(|a, b| a.0 == b.0) {
        let heading = group[0].0;
        let show_all = query.is_empty() || heading.to_lowercase().contains(&query);
        let mut matches = group
            .iter()
            .filter(|(_, _, title)| show_all || title.to_lowercase().contains(&query))
            .peekable();
        if matches.peek().is_none() {
            continue;
        }
        let rows = matches.map(|(_, shortcut, title)| {
            let name = shortcut.name().unwrap_or_default();
            let keys = Keys::new(cx.state, *shortcut, &conflicts);
            let row = memo(
                format!("shortcut-row-{}-{name}", cx.tab.raw()),
                (colours, cx.compact, &keys),
                || action(cx, *shortcut, name, title, &keys),
            );
            let key = format!("shortcut-{name}");
            let glow = highlight(cx, &key, [0.0; 2]);
            widgets::padded_row().key(key).children(glow).child(row)
        });
        let group = widgets::group(cx.theme)
            .instant_changes()
            .children(widgets::divided_rows(cx.theme, rows));
        sections.push(super::section_content(heading, "", cx.theme, None, group));
    }
    if sections.len() == 1 {
        sections.push(super::section(
            "Results",
            "",
            cx.theme,
            [super::row::unmatched(
                cx,
                "No matching shortcuts",
                "shortcut-filter",
                |state, _| state.shortcut_filter.clear(),
            )],
        ));
    }
    sections
}

/// How to change a shortcut, what the last change did, or what conflicts in `config.toml`,
/// beside Reset All Shortcuts.
fn overview(cx: &PageContext, conflicts: &[Conflict]) -> El {
    let theme = cx.theme;
    let recorder = &cx.state.shortcut_recorder;
    let unlisted = conflicts
        .iter()
        .find(|conflict| conflict.shortcut.is_none());
    // A refused key is explained in the row that is listening, which may be far below.
    let news = recorder.notice.as_ref().filter(|_| !recorder.problem);
    let detail = match (news, conflicts.len(), unlisted) {
        (Some(notice), _, _) => text(notice.as_str())
            .font(type_::BODY)
            .color(theme.text)
            .wrap()
            .role("status"),
        (None, 1, Some(conflict)) => problem(&conflict.message, cx),
        (None, 0, _) => {
            text("Select a shortcut and press the new keys. Use Backspace to remove it or Escape to cancel.")
                .font(type_::BODY)
                .color(theme.text_muted)
                .wrap()
        }
        (None, 1, None) => problem(
            "One shortcut in config.toml can’t be used. Choose new keys or reset it.",
            cx,
        ),
        (None, count, _) => problem(
            &format!(
                "{count} shortcuts in config.toml can’t be used. Choose new keys or reset them."
            ),
            cx,
        ),
    };
    let resettable = !conflicts.is_empty()
        || shortcuts::settings_list()
            .iter()
            .any(|(_, shortcut, _)| cx.state.shortcut_customized(*shortcut));
    let reset = Button::new("Reset All Shortcuts")
        .variant(ButtonVariant::Neutral)
        .disabled(!resettable)
        .on_press(|state: &mut AppState| state.reset_all_shortcuts())
        .build(&cx.kit);
    let filter = super::row::filter(
        cx,
        &cx.state.shortcut_filter,
        "shortcut-filter",
        "Filter shortcuts",
        |state| &mut state.shortcut_filter,
        |state, _| state.shortcut_filter.clear(),
    );
    // The page title already says what this is, so the overview needs no heading of its own.
    super::settings_rows(
        theme,
        [setting_with(cx, "Change a shortcut", detail, reset), filter],
    )
}

fn problem(message: &str, cx: &PageContext) -> El {
    text(message)
        .font(type_::BODY)
        .color(cx.theme.danger)
        .wrap()
        .role("alert")
}

#[derive(Hash)]
struct Keys<'a> {
    chord: Option<Chord>,
    recording: bool,
    pending: bool,
    customized: bool,
    conflict: Option<&'a str>,
    /// Why the key just pressed for this action was refused.
    refused: Option<&'a str>,
}

impl<'a> Keys<'a> {
    fn new(state: &'a AppState, shortcut: Shortcut, conflicts: &'a [Conflict]) -> Self {
        let recorder = &state.shortcut_recorder;
        let recording = recorder.recording == Some(shortcut);
        let pending = recorder
            .pending
            .filter(|(_, other)| recording || *other == shortcut);
        let conflict = conflicts
            .iter()
            .find(|conflict| conflict.shortcut == Some(shortcut))
            .map(|conflict| conflict.message.as_str());
        Self {
            chord: if recording {
                pending.map(|(chord, _)| chord)
            } else {
                shortcut.binding().map(|binding| binding.chord)
            },
            recording,
            pending: pending.is_some(),
            customized: conflict.is_some() || state.shortcut_customized(shortcut),
            conflict,
            refused: recorder
                .notice
                .as_deref()
                .filter(|_| recording && recorder.problem),
        }
    }
}

/// One action: its title, why the key just pressed was refused or any conflict its `config.toml`
/// keys have, a reset button while its keys aren't the defaults, and its keys.
fn action(cx: &PageContext, shortcut: Shortcut, name: &str, title: &str, keys: &Keys) -> El {
    let mut copy = row_title(title, cx.theme).wrap();
    if let Some(refused) = keys.refused {
        copy = col()
            .gap(theme::PAGE_ROW_COPY_GAP)
            .child(copy)
            .child(problem(refused, cx));
    } else if let Some(conflict) = keys.conflict {
        let reason = conflict
            .split_once(": ")
            .map_or(conflict, |(_, reason)| reason);
        copy = col()
            .gap(theme::PAGE_ROW_COPY_GAP)
            .child(copy)
            .child(problem(
                &format!("{reason}. Choose other keys or reset it."),
                cx,
            ));
    }
    let mut field = recorder(cx, shortcut, title, name, keys);
    if keys.customized {
        let reset = controls::icon_button(
            &format!("shortcut-reset-{name}"),
            &format!("Reset {title} to its default keys"),
            &icons::RELOAD,
            theme::CLOSE_BUTTON,
            cx.theme,
        )
        .focusable(true)
        .on_press(move |state: &mut AppState| state.reset_shortcut(shortcut));
        field = row().gap(space::S2).center_y().child(reset).child(field);
    }
    inline_setting(cx, copy.grow(1.0).min_w(0.0), field)
}

/// The action's keys as a field. Pressing it listens for new ones: the field holds focus as a
/// modal until a chord arrives, Escape or Backspace, or a click outside.
///
/// Its border turns red after a refused key, and while its keys conflict: in `config.toml`, or
/// with a chord just pressed for another action, which marks both.
fn recorder(cx: &PageContext, shortcut: Shortcut, title: &str, name: &str, keys: &Keys) -> El {
    let theme = cx.theme;
    let (shown, field) = if let Some(chord) = keys.chord {
        (
            shortcuts::chord_label(chord),
            keycap_row(theme, &shortcuts::chord_keycaps(chord)),
        )
    } else {
        let hint = if keys.recording {
            "Press keys…"
        } else {
            "None"
        };
        (
            hint.to_owned(),
            row().child(hint_text(hint, theme.text_muted)),
        )
    };
    let field = field
        .key(format!("shortcut-keys-{name}"))
        .min_w(theme::SHORTCUT_FIELD_WIDTH)
        .h(theme::SHORTCUT_FIELD_HEIGHT)
        .px(theme::FIELD_PADDING)
        .center()
        .radius(theme::FIELD_RADIUS)
        .continuous_corners()
        // The keycaps carry the look at rest; the field only outlines itself to say it is
        // listening, or that its keys conflict.
        .border(
            1.0,
            if keys.pending || keys.refused.is_some() || keys.conflict.is_some() {
                theme.danger
            } else if keys.recording {
                theme.focus
            } else {
                elaris_ui::Color::TRANSPARENT
            },
        )
        .hover(theme.hover)
        .press(theme.press)
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .role("button")
        .label(format!("{title}: {shown}"))
        .help("Select this shortcut and press the new keys")
        .on_press(move |state: &mut AppState| state.toggle_recording(shortcut));
    if keys.recording {
        field
            .on_key(|state: &mut AppState, event, tx| {
                tx.key_repeat() || state.record_key(event, tx.key_base())
            })
            .modal(true, |state: &mut AppState| state.stop_recording())
    } else {
        field
    }
}

fn hint_text(shown: &str, color: elaris_ui::Color) -> El {
    text(shown)
        .font(type_::BODY)
        .color(color)
        .single_line()
        .a11y_hidden()
}

/// Shortcuts are searched from the keymap's own list, so this page has no entries of its own.
pub(super) const ENTRIES: &[&super::entry::Entry] = &[];
