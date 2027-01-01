// SPDX-License-Identifier: GPL-3.0-only

//! Tab rows and favourite tiles: the rendered element for one tab in either section.

use std::borrow::Cow;

use elaris_core::settings::PinnedClose;
use elaris_ui::{El, Spring, el, row};

use super::context_menu::open_tab_menu;
use super::drag_handler::tab_drag_handler;
use super::favicon_border;
use super::icon::{
    Mark, Speaker, dim_if_asleep, favourite_split_fill, hint_if_asleep, looks_asleep, row_leading,
    tile_fill, with_audio,
};
use super::split;
use crate::app::{AppState, Container};
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::components::controls::{
    compact_icon_button_style, current_row_title, icon_button_style, keyboard_reachable,
    row_button_titled,
};
use crate::ui::components::surface;
use crate::ui::horizontal_tabs::hold_for_close;
use crate::ui::icons;
use crate::ui::profiles;
use crate::ui::sidebar::hover;
use crate::ui::split_tabs::{self, SplitItem};
use crate::ui::tab_name;
use crate::ui::theme::{self, Theme};

/// Shows the pressed tab, or changes the selection under Ctrl (Cmd on macOS) or Shift. Web pages
/// switch instantly because their surface may not be ready; internal pages render in this frame.
pub(in crate::ui) fn activate_pressed(state: &mut AppState, id: TabId, tx: &mut elaris_ui::Tx) {
    if !state.browser.tab(id).is_some_and(Tab::is_internal) {
        tx.instant();
    }
    tx.color_motion(theme::SELECTION_MOTION);
    state.press_tab(id, tx);
}

/// The viewport already replaces its pane without a transition. Let a removed
/// sidebar row fold as it does when the engine approves the close asynchronously.
fn close_motion(state: &AppState, id: TabId, tx: &mut elaris_ui::Tx) {
    if state.horizontal_tabs() || state.browser.tab(id).is_some() {
        tx.instant();
    } else {
        tx.animated();
    }
}

pub(in crate::ui) fn close_pressed(state: &mut AppState, id: TabId, tx: &mut elaris_ui::Tx) {
    if state.tab_drag.is_hidden(id) {
        return;
    }
    hold_for_close(state, id);
    state.close(id);
    close_motion(state, id, tx);
}

/// The title of the pinned page `tab` has left, where `section` draws the button back to it.
fn left_page(tab: &Tab, section: TabSection) -> Option<&str> {
    (section == TabSection::Pinned && tab.left_pinned_page())
        .then(|| tab.pinned_page().map_or("", |page| page.title.as_str()))
}

/// The buttons at the end of a tab in `section` of the horizontal strip.
pub(in crate::ui) fn end_button(
    state: &AppState,
    tab: &Tab,
    section: TabSection,
    active: bool,
    theme: &Theme,
) -> Option<El> {
    let action = end_action(state, tab, section);
    let left_page = left_page(tab, section);
    end_buttons(
        tab.id(),
        action,
        left_page,
        active,
        Some(section),
        state.tab_container(tab),
        theme,
    )
}

/// The buttons at the end of a tab, shown on hover or when the tab is active. A pinned tab away
/// from its pinned page always shows a back arrow, so the list tells which ones have wandered
/// off; the action button sits right of it, as [`end_action`] picks. The horizontal strip, which
/// passes its section as `strip`, draws them smaller, and a pin on a pinned tab at rest unless the
/// container icon occupies the same slot.
fn end_buttons(
    id: TabId,
    action: Option<EndAction>,
    left_page: Option<&str>,
    active: bool,
    strip: Option<TabSection>,
    owner: Option<Container>,
    theme: &Theme,
) -> Option<El> {
    let button = action.map(|action| {
        let (label, glyph) = match action {
            EndAction::Close | EndAction::CloseNow => ("Close tab", &icons::CLOSE),
            EndAction::Unload(label) => (label, &icons::MINIMIZE),
        };
        let key = format!("close-{}", id.raw());
        if strip.is_some() {
            compact_icon_button_style(
                &key,
                label,
                glyph,
                theme::COMPACT_CLOSE_BUTTON,
                theme::COMPACT_CLOSE_ICON,
                theme,
            )
        } else {
            icon_button_style(&key, label, glyph, theme::CLOSE_BUTTON, theme).hover(theme.hover)
        }
        // Closing is Cmd+W or the tab's menu; a stop on every row would bury the tab list.
        // Taking no focus, it would draw its ring whenever the row draws its own.
        .focusable(false)
        .no_focus_ring()
        .on_press_tx(move |state: &mut AppState, tx| {
            if action == EndAction::CloseNow {
                hold_for_close(state, id);
                state.close_now(id);
                close_motion(state, id, tx);
            } else {
                close_pressed(state, id, tx);
            }
        })
    });
    let resting = if active {
        None
    } else if let Some(info) = owner {
        Some(profiles::container_icon(info, theme).key(format!("tab-container-{}", id.raw())))
    } else if strip == Some(TabSection::Pinned) && left_page.is_none() && button.is_some() {
        Some(
            elaris_ui::icon(&icons::PIN, theme::COMPACT_CLOSE_ICON)
                .color(theme.text_muted)
                .inert(),
        )
    } else {
        None
    };
    let button = if let Some(resting) = resting {
        let size = if strip.is_some() {
            theme::COMPACT_CLOSE_BUTTON
        } else {
            theme::CLOSE_BUTTON
        };
        let resting = if button.is_some() {
            resting.group_opacity(1.0, 0.0)
        } else {
            resting
        };
        Some(
            el().size(size, size)
                .center()
                .child(resting)
                .children(button.map(|b| b.absolute(0.0, 0.0).group_opacity(0.0, 1.0))),
        )
    } else if active {
        button
    } else {
        button.map(|b| b.group_opacity(0.0, 1.0))
    };
    let Some(page) = left_page else {
        return button;
    };
    Some(
        row()
            .center_y()
            .child(pinned_back(id, page, theme))
            .children(button),
    )
}

/// What the action button at the end of a tab does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum EndAction {
    /// Closes as the pinned close setting says, which for this tab closes it.
    Close,
    /// Closes a hibernated pinned tab for good, without waking or resetting it.
    CloseNow,
    /// A "-" that does what the pinned close setting says, named by its label.
    Unload(&'static str),
}

/// The action button a tab in `section` shows. A regular tab, or any tab when the pinned close
/// setting closes, gets a close button. A hibernated pinned tab has nothing left to unload, so it
/// gets one that closes it for good. An awake one gets a "-" that does what the setting says, and
/// none when the setting would do nothing to it: switching away from a tab not on screen.
fn end_action(state: &AppState, tab: &Tab, section: TabSection) -> Option<EndAction> {
    let behaviour = state.settings.pinned_close;
    if section == TabSection::Regular || behaviour == PinnedClose::Close {
        return Some(EndAction::Close);
    }
    if tab.asleep {
        return Some(EndAction::CloseNow);
    }
    // Resetting a tab away from its pinned page is what the back arrow does, and resetting one on
    // it changes nothing it shows, so a reset alone earns no "-".
    let resets = behaviour.resets() && tab.left_pinned_page();
    let label = if behaviour.sleeps() {
        if resets {
            "Reset and hibernate tab"
        } else {
            "Hibernate tab"
        }
    } else if behaviour.switches() && state.browser.visible_tabs().contains(&Some(tab.id())) {
        if resets {
            "Reset and switch away"
        } else {
            "Switch away"
        }
    } else {
        return None;
    };
    Some(EndAction::Unload(label))
}

/// What the button back to a pinned tab's own page, titled `page`, says.
pub(super) fn pinned_back_label(page: &str) -> String {
    if page.is_empty() {
        "Back to pinned page".to_owned()
    } else {
        format!("Back to {page}")
    }
}

/// Takes pinned tab `id` back to its pinned `page`, named in the button's tooltip.
fn pinned_back(id: TabId, page: &str, theme: &Theme) -> El {
    icon_button_style(
        &format!("pinned-back-{}", id.raw()),
        &pinned_back_label(page),
        &icons::RETURN,
        theme::CLOSE_BUTTON,
        theme,
    )
    .hover(theme.hover)
    .on_press(move |state: &mut AppState| {
        state.reset_pinned(id);
    })
}

/// The card animates separately. From release through landing, its hit target
/// belongs at the final slot, above any tile sliding away.
pub(super) fn landing_tile(tile: El, landing: bool) -> El {
    if landing {
        tile.instant_changes().paint_order(1)
    } else {
        tile
    }
}

/// A tab in the favourites or the pinned grid, shown as its icon alone.
#[allow(clippy::too_many_arguments)]
pub(super) fn tab_tile(
    state: &AppState,
    tab: &Tab,
    section: TabSection,
    active: bool,
    index: usize,
    count: usize,
    width: f32,
    motion: Spring,
    theme: &Theme,
) -> El {
    let id = tab.id();
    let label = spoken_label(state, tab);
    let hidden = state.tab_drag.is_hidden(id);
    let key = super::tab_key(state, id, section);
    let menu_key = key.clone();
    let pinned = section == TabSection::Pinned;
    let (height, icon) = if pinned {
        let icon = split_tabs::badged_icon(state, tab, active, theme::ICON, theme);
        (
            theme::ROW_HEIGHT,
            with_audio(icon, Speaker::of(tab), id, active, theme),
        )
    } else {
        (
            theme::FAVOURITE_TILE_HEIGHT,
            split_tabs::badged_icon(state, tab, active, theme::FAVOURITE_ICON, theme),
        )
    };
    let icon = if hidden { icon.inert() } else { icon };
    let mut tile = keyboard_reachable(el())
        .key(key)
        .w(width)
        .h(height)
        .center()
        .radius(theme::FAVOURITE_TILE_RADIUS)
        .continuous_corners()
        .motion(motion)
        .hover(theme.hover)
        .press(theme.press)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .press_scale(theme::PRESS_SCALE)
        .label(label)
        .role("tab")
        .checked(active)
        .focus_selected(active)
        .child(icon.key(if pinned {
            format!("tab-icon-{}", id.raw())
        } else {
            format!("favourite-icon-{}", id.raw())
        }))
        .position_in_set(index + 1, count)
        .on_press_tx(move |state: &mut AppState, tx| activate_pressed(state, id, tx))
        .on_middle_press(move |state: &mut AppState, tx| close_pressed(state, id, tx))
        .on_secondary_press(move |state: &mut AppState, press, tx| {
            open_tab_menu(state, id, press, &menu_key, tx);
        })
        .on_layout_tx(move |state: &mut AppState, rect, tx| {
            let target_ready = state.tab_drag.record_tab_rect(section, id, rect);
            if target_ready {
                tx.animated();
                tx.motion(theme::TAB_REORDER_MOTION);
                tx.wake_after(std::time::Duration::ZERO);
            } else {
                tx.live_only();
            }
        });
    tile = tab_drag_handler(tile, id, move |_| vec![id]);
    if active {
        tile = surface::current_tab(tile, theme);
    } else if state.tab_selected(id) {
        tile = tile.fill(theme.tab_drag);
    } else {
        tile = tile.fill(tile_fill(tab.asleep, theme));
    }
    let border = (active && !pinned)
        .then(|| favicon_border::colors(tab, theme))
        .flatten();
    if split::marked(state, id) {
        let marker = split::marker(id, active, true, theme);
        // The marker sits just inside the border.
        tile = tile.child(if border.is_some() {
            marker.pb(theme::FAVICON_BORDER)
        } else {
            marker
        });
    }
    tile =
        tile.children(border.map(|colors| {
            favicon_border::view(format!("favicon-border-{}", id.raw()), colors, width)
        }));
    tile = profiles::container_fade(tile, state.tab_container(tab).map(|c| c.color), true, theme);
    let show_hint = tab.asleep && !active && tab_name::allows_tooltip(state, id);
    tile = hint_if_asleep(tile, tab.asleep, show_hint, Some(&spoken_label(state, tab)));
    tile = dim_if_asleep(tile, tab);
    if hidden {
        tile = tile.layer_opacity(0.);
    }
    landing_tile(
        hover::attach(tile, id),
        state.tab_drag.is_incoming_settle(id),
    )
}

/// A favourite split: one tile holding each pane's icon, any of which shows that pane.
pub(super) fn favourite_split_tile(
    state: &AppState,
    item: &SplitItem,
    index: usize,
    count: usize,
    width: f32,
    motion: Spring,
    theme: &Theme,
) -> El {
    let panes = item.panes.clone();
    let tile = row()
        .key(item.key())
        .w(width)
        .h(theme::FAVOURITE_TILE_HEIGHT)
        .center()
        .gap(theme::SPLIT_TILE_GAP)
        .radius(theme::FAVOURITE_TILE_RADIUS)
        .continuous_corners()
        .motion(motion)
        .position_in_set(index + 1, count)
        .on_layout_tx(move |state: &mut AppState, rect, tx| {
            if state
                .tab_drag
                .record_group_rect(TabSection::Favourite, &panes, rect)
            {
                tx.animated();
                tx.motion(theme::TAB_REORDER_MOTION);
                tx.wake_after(std::time::Duration::ZERO);
            } else {
                tx.live_only();
            }
        });
    let mut tile = surface::split_tab(tile, item.shown, theme);
    if !item.shown {
        tile = tile.fill(favourite_split_fill(state, &item.panes, theme));
    }
    let members = item.panes.clone();
    tile = tab_drag_handler(tile, item.focus, move |_| members.clone());
    if item.panes.iter().all(|id| state.tab_drag.is_hidden(*id)) {
        tile = tile.layer_opacity(0.);
    }
    let active = state.browser.active_tab().map(|tab| tab.id());
    for id in item.panes.iter().copied() {
        let Some(tab) = state.browser.tab(id) else {
            continue;
        };
        let mut pane = keyboard_reachable(el())
            .key(format!("favourite-{}", id.raw()))
            .size(theme::SPLIT_TILE_PANE, theme::SPLIT_TILE_PANE)
            .center()
            .radius(theme::SPLIT_TILE_PANE_RADIUS)
            .press_scale(theme::PRESS_SCALE)
            .label(spoken_label(state, tab))
            .role("tab")
            .checked(Some(id) == active)
            .child(
                split_tabs::badged_icon(
                    state,
                    tab,
                    Some(id) == active,
                    theme::FAVOURITE_ICON,
                    theme,
                )
                .key(format!("favourite-icon-{}", id.raw())),
            )
            .on_press_tx(move |state: &mut AppState, tx| activate_pressed(state, id, tx))
            .on_middle_press(move |state: &mut AppState, tx| close_pressed(state, id, tx))
            .on_secondary_press(move |state: &mut AppState, press, tx| {
                open_tab_menu(state, id, press, &format!("favourite-{}", id.raw()), tx);
            })
            .on_layout_tx(move |state: &mut AppState, rect, tx| {
                state
                    .tab_drag
                    .record_tab_rect(TabSection::Favourite, id, rect);
                tx.live_only();
            });
        if Some(id) != active && state.tab_selected(id) {
            pane = pane.fill(theme.tab_drag);
        } else if item.shown && id == item.focus {
            pane = pane.fill(theme.address_field);
        }
        pane =
            profiles::container_fade(pane, state.tab_container(tab).map(|c| c.color), true, theme);
        let show_hint = tab.asleep && Some(id) != active && tab_name::allows_tooltip(state, id);
        pane = hint_if_asleep(pane, tab.asleep, show_hint, Some(&spoken_label(state, tab)));
        let members = item.panes.clone();
        pane = tab_drag_handler(dim_if_asleep(pane, tab), id, move |_| members.clone());
        tile = tile.child(hover::attach(pane, id));
    }
    let border = state
        .browser
        .tab(item.focus)
        .filter(|_| item.shown)
        .and_then(|tab| favicon_border::colors(tab, theme));
    let tile = tile.children(border.map(|colors| {
        favicon_border::view(
            format!("favicon-border-{}", item.focus.raw()),
            colors,
            width,
        )
    }));
    landing_tile(tile, state.tab_drag.is_incoming_settle(item.focus))
}

/// Everything a tab's row in the pinned or regular list shows, apart from the theme. The list
/// keeps a row it has drawn while this stays the same, so [`TabLook::row`] gets nothing else to
/// draw from: what a row shows has to be compared here first.
#[derive(Hash)]
pub(super) struct TabLook<'a> {
    pub(super) id: TabId,
    section: TabSection,
    pub(super) active: bool,
    label: Cow<'a, str>,
    title: &'a str,
    mark: Mark<'a>,
    pub(super) speaker: Option<Speaker>,
    asleep: bool,
    show_hint: bool,
    /// The title of the pinned page the tab has left, for the button back to it.
    left_page: Option<&'a str>,
    action: Option<EndAction>,
    owner: Option<Container<'a>>,
    /// Lifted by a drag, which draws the tab under the pointer.
    lifted: bool,
    selected: bool,
    /// Shown in the split on screen, by a mark of its own.
    marked: bool,
}

impl<'a> TabLook<'a> {
    pub(super) fn of(state: &'a AppState, tab: &'a Tab, section: TabSection, active: bool) -> Self {
        let id = tab.id();
        let owner = state.tab_container(tab);
        let asleep = looks_asleep(tab);
        Self {
            id,
            section,
            active,
            label: spoken(owner, tab),
            title: tab.sidebar_title(),
            mark: Mark::of(state, tab),
            speaker: Speaker::of(tab),
            asleep,
            show_hint: asleep && !active && tab_name::allows_tooltip(state, id),
            left_page: left_page(tab, section),
            action: end_action(state, tab, section),
            owner,
            lifted: state.tab_drag.is_hidden(id),
            selected: state.tab_selected(id),
            marked: split::marked(state, id),
        }
    }

    /// The key of the tab's row.
    pub(super) fn key(&self) -> String {
        format!("tab-{}", self.id.raw())
    }

    /// The row of a tab on its own.
    pub(super) fn row(&self, theme: &Theme) -> El {
        let row = self.frame(
            self.leading(theme),
            self.name(theme, self.selected),
            self.end(theme),
            theme,
        );
        self.actions(self.alone(row, theme), false, None)
    }

    /// The row of a tab on its own whose name is being changed. The field in place of its title
    /// takes the presses and drags.
    pub(super) fn renamed_row(&self, state: &AppState, theme: &Theme) -> El {
        let field = tab_name::field(state, self.id, theme);
        let row = self.frame(self.leading(theme), field, self.end(theme), theme);
        self.actions(self.alone(row, theme), true, None)
    }

    pub(super) fn leading(&self, theme: &Theme) -> El {
        let mark = self.mark.show(self.active, theme::ICON, theme);
        row_leading(mark, self.speaker, self.id, self.active, theme)
    }

    pub(super) fn name(&self, theme: &Theme, filled: bool) -> El {
        current_row_title(self.title, self.active, theme.tab_text(self.active, filled))
    }

    pub(super) fn end(&self, theme: &Theme) -> Option<El> {
        end_buttons(
            self.id,
            self.action,
            self.left_page,
            self.active,
            None,
            self.owner,
            theme,
        )
    }

    /// What every tab's row shares, in a split or not, around `leading`, `title` and `end`.
    pub(super) fn frame(&self, leading: El, title: El, end: Option<El>, theme: &Theme) -> El {
        let Self { id, section, .. } = *self;
        let key = self.key();
        let (leading, end) = if self.lifted {
            (leading.inert(), end.map(El::inert))
        } else {
            (leading, end)
        };
        let mut row = row_button_titled(&key, leading, &self.label, title, theme)
            .role("tab")
            .checked(self.active)
            .focus_selected(self.active)
            .hover_group()
            .children(end)
            .on_middle_press(move |state: &mut AppState, tx| close_pressed(state, id, tx))
            .on_secondary_press(move |state: &mut AppState, press, tx| {
                open_tab_menu(state, id, press, &key, tx);
            })
            .on_layout_tx(move |state: &mut AppState, rect, tx| {
                let target_ready = state.tab_drag.record_tab_rect(section, id, rect);
                if target_ready {
                    tx.animated();
                    tx.motion(theme::TAB_REORDER_MOTION);
                    tx.wake_after(std::time::Duration::ZERO);
                } else {
                    tx.live_only();
                }
            });
        row = profiles::container_fade(row, self.owner.map(|c| c.color), false, theme);
        if self.asleep {
            row = row.opacity(theme::ASLEEP_OPACITY);
        }
        if self.lifted {
            // The landing overlay paints the card. The row still takes the next press.
            row = row.layer_opacity(0.);
        }
        hover::attach(row, id)
    }

    /// The name field takes presses and drags while renaming. The tab still announces sleep.
    pub(super) fn actions(&self, row: El, renaming: bool, untitled: Option<&str>) -> El {
        let title = self.owner.map(|_| self.label.as_ref()).or(untitled);
        let row = hint_if_asleep(row, self.asleep, self.show_hint, title);
        if renaming {
            return row;
        }
        let Self { id, section, .. } = *self;
        let row = row.on_press_tx(move |state: &mut AppState, tx| activate_pressed(state, id, tx));
        tab_drag_handler(row, id, move |state| {
            split_tabs::members(state, section, id).unwrap_or_else(|| vec![id])
        })
    }

    /// `row` as it looks outside a split: raised when active, filled when selected.
    fn alone(&self, row: El, theme: &Theme) -> El {
        let row = if self.active {
            surface::current_tab(row, theme)
        } else if self.lifted || self.selected {
            row.fill(theme.tab_drag)
        } else {
            row
        };
        row.children(
            self.marked
                .then(|| split::marker(self.id, self.active, false, theme)),
        )
    }
}

fn spoken<'a>(owner: Option<Container>, tab: &'a Tab) -> Cow<'a, str> {
    match owner {
        Some(owner) => format!("{}, {} {}", tab.label(), owner.label, owner.kind()).into(),
        None => tab.label().into(),
    }
}

pub(in crate::ui) fn spoken_label<'a>(state: &AppState, tab: &'a Tab) -> Cow<'a, str> {
    spoken(state.tab_container(tab), tab)
}
