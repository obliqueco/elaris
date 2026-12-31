// SPDX-License-Identifier: GPL-3.0-only

//! The compact Find in Page bar anchored to the active webpage.

use elaris_ui::tok::type_;
use elaris_ui::{El, Key, KeyEvent, Spring, Transition, Tx, el, icon, row, text, text_input};

use crate::app::AppState;
use crate::tab::{FindState, Tab};
use crate::ui::components::frosted::Frosted;
use crate::ui::components::widgets::block_pointer;
use crate::ui::theme::{self, Theme};

pub(super) const MIN_WIDTH: f32 = theme::FIND_BUTTON + theme::CLOSE_BUTTON + 2.0 * theme::FIND_GAP;

/// Window-relative left and right insets shared by Find and the zoom HUD.
pub(super) fn horizontal_insets(window: f32, left: f32, right_gap: f32) -> (f32, f32) {
    let gap = right_gap.clamp(0.0, (window - theme::FIND_BUTTON).max(0.0));
    let pane = window - gap - left;
    let inset = ((pane - MIN_WIDTH) / 2.0).clamp(0.0, theme::FIND_INSET);
    let right = gap + inset;
    // A grid cell can be smaller than the editor. Keep its right edge clear of the docks.
    let left = (left + inset)
        .min(window - right - theme::FIND_BUTTON)
        .max(0.0);
    (left, right)
}

pub(crate) fn view(state: &AppState, reduced_motion: bool, page_origin: [f32; 2]) -> Option<El> {
    if !state.find_open {
        return None;
    }

    let surface = theme::find_surface();
    let theme = &theme::toolbar_theme(state, surface);
    let tab = state
        .find_tab
        .and_then(|id| state.browser.tab(id))
        .filter(|tab| Some(tab.id()) == state.browser.active_tab().map(Tab::id));
    let unavailable = match tab {
        Some(tab) if tab.is_internal() => Some("Can’t search this Elaris page"),
        Some(_) if !cfg!(feature = "ladybird-bridge") => Some("Find requires Ladybird"),
        None => Some("No page to search"),
        _ => None,
    };
    let no_matches = tab.is_none_or(|tab| {
        tab.find.query.is_empty()
            || tab
                .find
                .result
                .is_some_and(|result| result.total_match_count == Some(0))
    });

    let window = super::window::size(state)[0];
    let right_gap = crate::ui::viewport::pane_right_gap(state);
    let (left, right) = horizontal_insets(window, page_origin[0], right_gap);
    let width = window - left - right;
    let compact = width < 240.0;
    let (size, padding, gap) = if compact {
        let padding =
            ((width - theme::CLOSE_BUTTON - theme::FIND_BUTTON) / 2.0).clamp(0.0, theme::FIND_GAP);
        (theme::CLOSE_BUTTON, padding, 0.0)
    } else {
        (theme::FIND_BUTTON, theme::FIND_PADDING, theme::FIND_GAP)
    };
    let room = width - 2.0 * padding;
    let mut bar = block_pointer(row())
        .key("find-bar")
        .w_full()
        .min_w(0.0)
        .max_w(theme::FIND_WIDTH)
        .h(theme::FIND_HEIGHT)
        .px(padding)
        .gap(gap)
        .center_y()
        .radius(theme::FIND_RADIUS)
        .continuous_corners()
        .fill(surface)
        .frosted(
            theme::frosts(state),
            surface.alpha(theme::FIND_GLASS_ALPHA),
            theme::OMNIBOX_BACKDROP_BLUR,
        )
        .border(theme::OMNIBOX_BORDER_WIDTH, theme.overlay_border)
        .shadow(
            theme::FIND_SHADOW_Y,
            theme::FIND_SHADOW_BLUR,
            theme.overlay_shadow.alpha(theme::FIND_SHADOW_ALPHA),
        )
        .preserve_focus_on_press(true)
        .role("group")
        .label("Find in page")
        .keys_scroll(crate::ui::viewport::focus_key(&state.browser))
        .transition(theme::overlay_reveal(reduced_motion))
        .token_motion(if reduced_motion {
            Spring::NONE
        } else {
            theme::FIND_MOTION
        })
        .children((!compact).then(|| {
            el().size(theme::FIND_BUTTON, theme::FIND_BUTTON)
                .center()
                .child(icon(&crate::ui::icons::SEARCH, theme::FIND_ICON).color(theme.text_muted))
        }));

    if let Some(message) = unavailable {
        bar = bar.child(
            text(message)
                .key("find-unavailable")
                .font(type_::LABEL)
                .color(theme::FIND_INK)
                .wrap()
                .max_lines(2)
                .grow(1.0)
                .min_w(0.0),
        );
    } else {
        let field = text_input(&state.find_input, theme::FIND_INPUT_TEXT)
            .key(crate::ui::FIND_INPUT)
            .single_line()
            .grow(1.0)
            .min_w(room.clamp(0.0, theme::FIND_BUTTON))
            .color(theme::FIND_INK)
            .caret(theme::FIND_INK, theme.selection)
            .placeholder("Search this page", theme::find_secondary_ink())
            .label("Find in page")
            .autofocus()
            .on_edit(|state: &mut AppState| &mut state.find_input)
            .on_input_change(|state: &mut AppState, tx| {
                tx.instant();
                state.find_input_changed();
            })
            .on_input_key(find_input_key);
        bar = bar
            .child(field)
            .child(counter(tab.map(|tab| &tab.find), theme, width >= 160.0));
    }

    // In the narrowest splits, Enter, Shift+Enter and Escape still work in the field.
    if unavailable.is_none() && room >= 3.0 * size + theme::FIND_BUTTON {
        bar = bar
            .child(button(
                "find-previous-button",
                "Previous match",
                &crate::ui::icons::CHEVRON_UP,
                size,
                theme,
                no_matches,
                |state, tx| {
                    if let Some(tab) = state.find_tab {
                        let _ = state.browser.find_previous(tab);
                        tx.focus(crate::ui::FIND_INPUT, false);
                    }
                },
            ))
            .child(button(
                "find-next-button",
                "Next match",
                &crate::ui::icons::CHEVRON_DOWN,
                size,
                theme,
                no_matches,
                |state, tx| {
                    if let Some(tab) = state.find_tab {
                        let _ = state.browser.find_next(tab);
                        tx.focus(crate::ui::FIND_INPUT, false);
                    }
                },
            ));
    }

    if room >= size + theme::FIND_BUTTON {
        bar = bar
            .children((!compact).then(|| divider(theme::FIND_CLOSE_RULE, theme)))
            .child(button(
                "find-close-button",
                "Close find",
                &crate::ui::icons::CLOSE,
                size,
                theme,
                false,
                |state, tx| state.close_find(tx),
            ));
    }

    Some(
        row()
            .key("find-position")
            .pin(
                Some(left),
                Some(page_origin[1] + theme::FIND_INSET),
                Some(right),
                None,
            )
            .h(theme::FIND_HEIGHT)
            .justify_end()
            .center_y()
            .transition(if reduced_motion {
                Transition::none()
            } else {
                Transition::opacity()
            })
            .child(bar),
    )
}

fn button(
    key: &'static str,
    label: &'static str,
    glyph: &'static elaris_ui::Icon,
    size: f32,
    theme: &Theme,
    disabled: bool,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    crate::ui::components::controls::compact_icon_button_style(
        key,
        label,
        glyph,
        size,
        theme::FIND_ICON,
        theme,
    )
    .continuous_corners()
    .role("button")
    .focusable(!disabled)
    .disabled(disabled)
    .opacity(if disabled {
        theme.disabled_opacity
    } else {
        1.0
    })
    .preserve_focus_on_press(true)
    .on_press_tx(on_press)
}

fn result_label(find: &FindState) -> String {
    if find.query.is_empty() {
        return String::new();
    }
    match find.result {
        Some(result) => match result.total_match_count {
            Some(0) => "No matches".to_owned(),
            Some(total) => format!(
                "{}/{}",
                result.current_match_index.saturating_add(1).min(total),
                total
            ),
            None => "Searching…".to_owned(),
        },
        None => "Searching…".to_owned(),
    }
}

fn divider(height: f32, theme: &Theme) -> El {
    el().size(theme::OMNIBOX_BORDER_WIDTH, height)
        .fill(theme.overlay_border)
}

fn counter(find: Option<&FindState>, theme: &Theme, visible: bool) -> El {
    let label = find.map(result_label).unwrap_or_default();
    let count = row()
        .key("find-result-count")
        .live_region(elaris_ui::LiveRegion::Polite)
        .label(if label.is_empty() {
            "Search results".to_owned()
        } else {
            label.replace('/', " of ")
        });
    if !visible {
        return count;
    }
    let value = |s: &str| {
        text(s.to_owned())
            .font(theme::FIND_COUNT_TEXT)
            .single_line()
            .shrink()
            .truncate()
    };
    let count = count
        .center_y()
        .px(theme::FIND_GAP)
        .gap(theme::FIND_COUNT_GAP)
        .shrink();
    if let Some((current, total)) = label.split_once('/') {
        count
            .child(value(current).color(theme::FIND_INK))
            .child(divider(theme::FIND_COUNT_RULE, theme))
            .child(value(total).color(theme::find_secondary_ink()))
    } else if label.is_empty() {
        count
    } else {
        count.child(value(&label).color(theme::find_secondary_ink()))
    }
}

fn find_input_key(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    if crate::ui::tab_switcher::cycle_key(state, event, tx) {
        return true;
    }
    match &event.key {
        Key::Escape => {
            state.close_find(tx);
            true
        }
        Key::Enter => {
            if let Some(tab) = state.find_tab {
                if event.mods.shift {
                    let _ = state.browser.find_previous(tab);
                } else {
                    let _ = state.browser.find_next(tab);
                }
            }
            true
        }
        _ => match crate::shortcuts::shortcut(event, tx) {
            Some(crate::shortcuts::Shortcut::Find) => {
                state.find_input.anchor = 0;
                state.find_input.focus = state.find_input.text.len();
                tx.focus(crate::ui::FIND_INPUT, false);
                true
            }
            Some(
                action @ (crate::shortcuts::Shortcut::FindNext
                | crate::shortcuts::Shortcut::FindPrevious),
            ) => {
                crate::shortcuts::dispatch(state, action, tx);
                true
            }
            _ => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::FindResult;

    #[test]
    fn find_counter_uses_only_reported_ladybird_results() {
        let mut find = FindState::default();
        assert_eq!(result_label(&find), "");

        find.query = "match".into();
        assert_eq!(result_label(&find), "Searching…");

        find.result = Some(FindResult {
            current_match_index: 0,
            total_match_count: Some(1),
        });
        assert_eq!(result_label(&find), "1/1");

        find.result = Some(FindResult {
            current_match_index: 2,
            total_match_count: Some(12),
        });
        assert_eq!(result_label(&find), "3/12");

        find.result = Some(FindResult {
            current_match_index: 0,
            total_match_count: Some(0),
        });
        assert_eq!(result_label(&find), "No matches");
    }
}
