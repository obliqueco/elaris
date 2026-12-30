// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Color, El, Spring, Transition, Tx, col, el, icon, row, tok::space};

use crate::app::{AppState, space_actions::SpaceEditor};
use crate::ui::components::controls::icon_button_frame;
use crate::ui::icons;
use crate::ui::theme::{self, Theme};

const BUTTON: &str = "space-icon-button";
const COLUMNS: usize = 7;
const CELL: f32 = 37.0;
const HEIGHT: f32 = 34.0;
const FLIGHT: Spring = Spring::new(0.245, 0.0);
const DROP: Spring = Spring::new(0.32, 0.0);
const GAP: f32 = 2.0;
pub(crate) const INSET: f32 = space::S2;
const COUNT: usize = super::SYMBOLS.len() + 1;

const GRID_HEIGHT: f32 = (HEIGHT + GAP) * COUNT.div_ceil(COLUMNS) as f32 - GAP + 2.0 * INSET;
#[cfg(elaris_ui = "macos")]
pub(crate) fn size() -> (f32, f32) {
    (
        (CELL + GAP) * COLUMNS as f32 - GAP + 2.0 * INSET,
        GRID_HEIGHT,
    )
}

pub(crate) fn key(token: Option<&str>) -> String {
    format!("space-icon-{}", token.unwrap_or("none"))
}

pub(crate) fn settle(state: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    let Some(landing) = state
        .spaces_ui
        .editor
        .as_ref()
        .and_then(|e| e.icon_lands_at)
    else {
        return false;
    };
    if clock < landing && !state.reduced_motion() {
        tx.wake_at(landing);
        return false;
    }
    close(state, tx);
    true
}

pub(super) fn close(state: &mut AppState, tx: &mut Tx) {
    if let Some(editor) = &mut state.spaces_ui.editor {
        editor.closed_height = None;
        editor.icon_lands_at = None;
    }
    motion(state, tx);
    tx.focus_when_shown(BUTTON, tx.focus_visible());
}

pub(in crate::ui) fn container_grid(state: &AppState, theme: &Theme) -> El {
    let editor = state.container_editor.as_ref().unwrap();
    let color = theme::accent_color(editor.color);
    panel(
        editor.icon.as_deref(),
        theme,
        Grid::Container(color),
        |state: &mut AppState, choice, _| {
            if let Some(editor) = &mut state.container_editor {
                editor.icon = choice.map(str::to_owned);
            }
        },
    )
    .w_full()
    .items_center()
    .padding(INSET)
    .radius(20.0)
    .fill(
        theme
            .dialog_well()
            .mix(color, if theme.dark { 0.05 } else { 0.16 }),
    )
}

fn motion(state: &AppState, tx: &mut Tx) {
    if state.reduced_motion() {
        tx.instant();
    } else {
        tx.animated();
        tx.motion(DROP);
    }
}

pub(super) fn header(state: &AppState, editor: &SpaceEditor, theme: &Theme, compact: bool) -> El {
    let size = if compact { 40.0 } else { 56.0 };
    let gap = if compact { space::S1 } else { space::S3 };
    let open = editor.closed_height.is_some();
    let grid = open.then(|| {
        let kind = if state.reduced_motion() {
            Grid::Still
        } else {
            Grid::Drawer {
                flying: editor.icon_lands_at.is_some(),
            }
        };
        panel(
            editor.icon.as_deref(),
            theme,
            kind,
            |state: &mut AppState, choice, tx| {
                if choice.is_some()
                    && !state.reduced_motion()
                    && let Some(editor) = &mut state.spaces_ui.editor
                    && editor.icon.as_deref() != choice
                {
                    editor.icon_lands_at = Some(tx.clock() + f64::from(FLIGHT.duration));
                    motion(state, tx);
                } else {
                    close(state, tx);
                }
                state.pick_space_icon(choice);
            },
        )
        .w_full()
        .items_center()
        .padding(INSET)
        .radius(20.0)
        .fill(theme.dialog_well())
        .absolute(0.0, gap)
        .h(GRID_HEIGHT)
        .mount_together()
        .transition(Transition::identity())
        .transition_motion(DROP, DROP)
    });
    let mut header = row().key("space-order").w_full().center();
    let editing = editor.target.is_some();
    if editing && state.can_add_space() && !open {
        header = header.child(
            icon_button_frame("space-new", "New Space", theme::ACTION_HEIGHT, theme)
                .radius(theme::ACTION_HEIGHT / 2.0)
                .fill(theme.dialog_well())
                .role("button")
                .press_on_return()
                .pin(None, Some(0.0), Some(0.0), None)
                .transition(Transition::opacity().combined(Transition::scale(0.7)))
                .child(icon(&icons::PLUS, theme::ICON).color(theme.icon))
                .on_press_tx(|state: &mut AppState, tx| state.open_space_editor(None, tx)),
        );
    }
    let neighbour = |step| {
        editor
            .target
            .filter(|_| state.browser.spaces().len() > 1)
            .map(|id| order_side(state, theme, id, step, open))
    };
    let row = row()
        .key("space-order-icons")
        .w_full()
        .center()
        .gap(10.0)
        .mt(if editing {
            if compact {
                space::S3
            } else {
                theme::ACTION_HEIGHT
            }
        } else {
            0.0
        })
        .children(neighbour(-1))
        .child(button(state, editor, theme, size))
        .children(neighbour(1));
    let drawer = el()
        .key("space-icon-drawer")
        .w_full()
        .h(if open { gap + GRID_HEIGHT } else { 0.0 })
        .clip_rounded(20.0)
        .children(grid);
    col()
        .key("space-icon-picker")
        .w_full()
        .child(header.child(row))
        .child(drawer)
}

fn order_side(
    state: &AppState,
    theme: &Theme,
    id: elaris_session::spaces::SpaceId,
    step: isize,
    open: bool,
) -> El {
    let spaces = state.browser.spaces();
    let neighbour = spaces.neighbour(id, step).and_then(|n| spaces.get(n));
    let earlier = step < 0;
    let arrow = icon_button_frame(
        &format!("space-move-{step}"),
        if earlier {
            "Move earlier"
        } else {
            "Move later"
        },
        theme::ACTION_HEIGHT,
        theme,
    )
    .role("button")
    .press_on_return()
    .radius(theme::ACTION_HEIGHT / 2.0)
    .child(
        icon(&icons::CHEVRON_RIGHT, theme::ICON)
            .rotate(if earlier { std::f32::consts::PI } else { 0.0 })
            .color(theme.text_muted),
    );
    let arrow = if neighbour.is_some() {
        arrow.on_press_tx(move |state: &mut AppState, tx| state.move_space(id, step, tx))
    } else {
        arrow.disabled(true).opacity(theme.disabled_opacity)
    };
    let picture = el()
        .size(36.0, 36.0)
        .center()
        .inert()
        .a11y_hidden()
        .children(neighbour.map(|space| {
            el().key(format!("space-neighbour-{}", space.id.raw()))
                .size(36.0, 36.0)
                .center()
                .fill(theme.dialog_well())
                .radius(18.0)
                .transition(
                    Transition::opacity().combined(Transition::offset(12.0 * step as f32, 0.0)),
                )
                .child(super::mark(space.icon.as_deref(), theme.text_muted))
        }));
    let side = row()
        .center_y()
        .gap(10.0)
        .key(format!("space-side-{step}"))
        .offset(if open { 26.0 * step as f32 } else { 0.0 }, 0.0)
        .opacity(if open { 0.0 } else { 1.0 })
        .opacity_motion(theme::SPACE_SETTLE);
    let side = if earlier {
        side.child(arrow).child(picture)
    } else {
        side.child(picture).child(arrow)
    };
    if open {
        side.inert().a11y_hidden()
    } else {
        side
    }
}

fn button(state: &AppState, editor: &SpaceEditor, theme: &Theme, size: f32) -> El {
    let picker = AppState::SPACE_ICON_PICKER;
    let open = editor.closed_height.is_some() || state.open_dropdown == Some(picker);
    let selected = editor.icon.as_deref();
    let focus = key(selected);
    let panel_key = super::editor::panel_key(editor.target.is_none());
    let flying = open && editor.icon_lands_at.is_some();
    let mark = super::symbol(selected).unwrap_or(&icons::IMAGES);
    let ink = theme.text_muted;
    let glyph = icon(mark, size * 0.46)
        .key(format!("{focus}-glyph"))
        .color(ink)
        .inert()
        .a11y_hidden();
    let glyph = if flying {
        glyph.matched(focus.clone()).matched_motion(FLIGHT)
    } else {
        glyph.transition(Transition::asymmetric(
            Transition::identity(),
            Transition::opacity(),
        ))
    };
    let diameter = size * 0.5;
    let badge = el()
        .key("space-icon-badge")
        .pin(None, None, Some(-3.0), Some(-3.0))
        .size(diameter, diameter)
        .center()
        .radius(diameter / 2.0)
        .border(3.0, theme.overlay_panel)
        .fill(
            theme
                .overlay_panel
                .mix(theme.text, if theme.dark { 0.09 } else { 0.40 }),
        )
        .inert()
        .a11y_hidden()
        .child(
            icon(
                if open { &icons::CLOSE } else { &icons::EDIT },
                diameter * 0.46,
            )
            .color(theme.text)
            .rotate(if open {
                std::f32::consts::FRAC_PI_2
            } else {
                0.0
            }),
        );
    let button = el()
        .key(BUTTON)
        .center()
        .fill(
            theme
                .overlay_panel
                .mix(theme.text, if theme.dark { 0.025 } else { 0.09 }),
        )
        .border(1.0, theme.overlay_border)
        .role("button")
        .label("Choose icon")
        .help(if open { "Close icons" } else { "Choose icon" })
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(theme::FOCUS_WIDTH, space::S1, theme.focus)
        .size(size, size)
        .radius(size / 2.0)
        .hover(theme.hover)
        .press(theme.press)
        .on_press_tx(move |state: &mut AppState, tx| {
            if open {
                if state.open_dropdown == Some(picker) {
                    state.open_dropdown = None;
                } else {
                    close(state, tx);
                }
                return;
            }
            #[cfg(elaris_ui = "macos")]
            if crate::platform::macos::space_icons::installed() {
                let generation = state.open_keyed_dropdown(picker);
                crate::platform::macos::space_icons::claim(state.window_id, generation);
                return;
            }
            tx.read_layout(panel_key, |state: &mut AppState, rect, _| {
                if let Some(editor) = &mut state.spaces_ui.editor {
                    editor.closed_height = rect.map(|r| r[3]);
                }
            });
            motion(state, tx);
            tx.focus_when_shown(focus.clone(), tx.focus_visible());
        })
        .child(glyph)
        .child(badge);
    #[cfg(elaris_ui = "macos")]
    if open && crate::platform::macos::space_icons::installed() {
        return button.child(crate::platform::macos::space_icons::anchor(size));
    }
    button
}

#[derive(Clone, Copy)]
pub(crate) enum Grid {
    Still,
    Drawer { flying: bool },
    Container(Color),
}

pub(crate) fn panel<S: 'static>(
    selected: Option<&str>,
    theme: &Theme,
    kind: Grid,
    choose: impl Fn(&mut S, Option<&'static str>, &mut Tx) + Copy + 'static,
) -> El {
    let tint = match kind {
        Grid::Container(color) => Some(color),
        _ => None,
    };
    let choices = super::SYMBOLS
        .iter()
        .filter(|&&(token, _, _)| tint.is_none() || token != "folder")
        .map(|&(token, name, _)| (Some(token), name))
        .chain(tint.is_none().then_some((None, "No icon")));
    let count = choices.clone().count();
    let mut grid = col()
        .key("space-icons")
        .role("radiogroup")
        .label(if tint.is_some() {
            "Container icon"
        } else {
            "Space icon"
        })
        .directional_focus()
        .gap(GAP);
    let mut cells = choices.enumerate().map(|(index, (token, label))| {
        let active = selected == token;
        let ink = if active { theme.text } else { theme.icon };
        let mark = super::symbol(token).map_or_else(
            || super::dot(theme::ICON, ink),
            |glyph| icon(glyph, theme::ICON).color(ink),
        );
        let mark = match kind {
            Grid::Drawer { flying: true } if active => mark,
            Grid::Drawer { .. } => mark
                .key(format!("space-option-{index}"))
                .matched(key(token))
                .matched_motion(elaris_ui::Anim::INSTANT),
            _ => mark,
        };
        let cell = el()
            .key(key(token))
            .role("radio")
            .label(label)
            .help(label)
            .checked(active)
            .focus_selected(active)
            .position_in_set(index + 1, count)
            .focusable(true)
            .press_on_return()
            .size(CELL, HEIGHT)
            .radius(12.0)
            .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
            .hover(theme.hover)
            .press(theme.press)
            .center()
            .child(mark.inert().a11y_hidden())
            .on_press_tx(move |state, tx| choose(state, token, tx));
        if active {
            cell.fill(tint.map_or_else(
                || theme.dialog_well().mix(theme.text, 0.07),
                |color| color.alpha(0.16),
            ))
        } else {
            cell
        }
    });
    for _ in 0..count.div_ceil(COLUMNS) {
        grid = grid.child(row().gap(GAP).children(cells.by_ref().take(COLUMNS)));
    }
    grid
}
