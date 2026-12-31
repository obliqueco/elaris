// SPDX-License-Identifier: GPL-3.0-only

//! Spaces in the sidebar: the dock of icons and dots, which sits in the bottom toolbar row where
//! Customize Toolbar can move it, and the pager that carries the tab list aside as a swipe pulls
//! it and brings the next space's tabs in beside it.

use std::cell::Cell;

use elaris_session::spaces::{Space, SpaceId};
use elaris_ui::{Anim, Color, El, Live, Spring, col, el, icon, row};

use crate::app::AppState;
use crate::ui::theme::{self, Theme};

/// The key of the dock, which the editor popover opens above when it creates a space.
pub(crate) const DOCK: &str = "space-dock";

pub(crate) fn tab_key(id: SpaceId) -> String {
    format!("space-tab-{}", id.raw())
}

fn cell_width(count: usize, room: f32) -> f32 {
    let width = room.max(0.0) / count.max(1) as f32;
    (width * 2.0).floor().min(theme::SPACE_DOT_PITCH * 2.0) / 2.0
}

/// How lit the cell of the space at `at` is: fully for the one on screen, and trading places with
/// the one a swipe is pulling in as the fingers move.
/// Past either end there is no neighbour, so the open cell stays lit.
fn ink(at: usize, open: usize, count: usize, position: f32) -> f32 {
    let toward = if position < 0.0 {
        open.checked_sub(1)
    } else {
        Some(open + 1).filter(|next| *next < count)
    };
    let pulled = toward.map_or(0.0, |_| position.abs().min(1.0));
    if at == open {
        1.0 - pulled
    } else if Some(at) == toward {
        pulled
    } else {
        0.0
    }
}

/// The centered row of compact space indicators. Absent where spaces are.
pub(crate) fn dock(
    state: &AppState,
    theme: &Theme,
    room: f32,
    cx: Option<&mut elaris_ui::Cx<AppState>>,
) -> Option<El> {
    if !state.has_spaces() {
        return None;
    }
    let spaces = state.browser.spaces();
    let reduced = state.reduced_motion();
    let open = spaces.index_of(state.browser.active_space()).unwrap_or(0);
    let icons = spaces
        .all()
        .iter()
        .any(|entry| crate::ui::spaces::symbol(entry.icon.as_deref()).is_some());
    let width = if icons {
        let count = spaces.len() as f32;
        let inset = (room - count * (theme::ICON + 2.0)).clamp(0.0, elaris_ui::tok::space::S2);
        ((room - inset) / count).min(theme::SPACE_CELL_MAX)
    } else {
        cell_width(spaces.len(), room)
    };
    let height = theme::SPACE_PILL_HEIGHT;
    let pill_width = (width * spaces.len() as f32 + 16.0).min(room);
    let accent = theme.window_accent_ink();
    let ui = &state.spaces_ui;
    let motion = if ui.swiping() || reduced {
        Spring::NONE
    } else {
        theme::SPACE_SETTLE
    };
    let mut radios = row()
        .key("space-dock-radios")
        .role("radiogroup")
        .label("Spaces")
        .focus_group()
        .directional_focus();
    for (at, entry) in spaces.all().iter().enumerate() {
        let id = entry.id;
        let lit = ink(at, open, spaces.len(), ui.position);
        let selected = lit > 0.5 || (lit == 0.5 && at == open);
        let (color, hover, press) = if selected {
            (accent, Color::TRANSPARENT, Color::TRANSPARENT)
        } else {
            (theme.text, theme.hover, theme.press)
        };
        radios = radios.child(
            el().key(tab_key(id))
                .role("radio")
                .label(entry.name.clone())
                .help(entry.name.clone())
                .checked(at == open)
                .focus_selected(at == open)
                .position_in_set(at + 1, spaces.len())
                .focusable(true)
                .hover_group()
                .w(width)
                .h(height)
                .radius(width.min(height) / 2.0)
                .center()
                .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
                .continuous_corners()
                .hover(hover)
                .press(press)
                .on_press_tx(move |state: &mut AppState, tx| state.switch_space(id, tx))
                .on_double_press_tx(move |state: &mut AppState, tx| {
                    state.open_space_editor(Some(id), tx);
                })
                .on_secondary_press(move |state: &mut AppState, _, tx| {
                    state.open_space_editor(Some(id), tx);
                })
                .child(mark(entry, lit, motion, width, reduced, color)),
        );
    }
    let pill = el()
        .key("space-pill")
        .animate_paint_on(state.browser.active_space().raw())
        .interactive_glass()
        .press_scale(if reduced { 1.0 } else { 1.055 })
        .press_motion(Spring::new(0.2, 0.24), theme::SIDEBAR_SETTLE)
        .size(pill_width, height)
        .radius(height / 2.0)
        .fill(theme.window.alpha(0.8))
        .border(0.5, theme.control_border)
        .center()
        .child(radios);
    let pill = if let Some(cx) = cx {
        theme.native_glass_panel(cx, true, "space-pill", height / 2.0, pill)
    } else {
        pill
    };
    Some(
        row()
            .key(DOCK)
            .size(room, theme::ICON_BUTTON)
            .center()
            .child(pill),
    )
}

fn mark(space: &Space, lit: f32, motion: Spring, cell: f32, reduced: bool, color: Color) -> El {
    let opacity = theme::SPACE_DIM_OPACITY + (1.0 - theme::SPACE_DIM_OPACITY) * lit;
    let mark = match crate::ui::spaces::symbol(space.icon.as_deref()) {
        Some(glyph) => {
            let size = theme::ICON.min((cell - 2.0).max(0.0));
            let glyph = icon(glyph, size).color(color);
            if reduced {
                glyph
            } else {
                glyph
                    .scale(0.84 + 0.16 * lit)
                    .scale_motion(motion)
                    .group_scale(1.0, 1.12)
                    .group_motion(motion, motion)
            }
        }
        None => {
            let room = cell - 2.0;
            let grown = if room > theme::SPACE_DOT_SQUEEZED {
                theme::SPACE_DOT_OPEN.min(room) / theme::SPACE_DOT_SQUEEZED
            } else {
                1.0
            };
            crate::ui::spaces::dot(cell, color)
                .scale(1.0 + (grown - 1.0) * lit)
                .scale_motion(motion)
        }
    };
    mark.key(format!("space-mark-{}", space.id.raw()))
        .matched(creation_match(space.id))
        .matched_motion(theme::SPACE_CREATOR_LAND)
        .opacity(opacity)
        .opacity_motion(motion)
        .inert()
        .a11y_hidden()
}

/// The creator's front card becomes the new mark in the dock.
pub(crate) fn creation_match(id: SpaceId) -> String {
    format!("space-creation-{}", id.raw())
}

pub(crate) fn edge(state: &AppState, theme: &Theme) -> Option<El> {
    state.has_spaces().then(|| {
        state
            .space_swipe_motion
            .space_layer(state.new_space_pull(), theme, state.reduced_motion())
    })
}

#[derive(Clone, Copy)]
struct PagePosition {
    space: SpaceId,
    home: f32,
    swipe: Option<u64>,
}

pub(super) struct Pager {
    slide: Live<[f32; 2]>,
    pub(super) viewport: Live<[f32; 4]>,
    drawn: Live<[f32; 4]>,
    last: Cell<Option<PagePosition>>,
    origin: Cell<f32>,
    jump: Cell<Option<Jump>>,
    held: Cell<Option<Jump>>,
}

impl Default for Pager {
    fn default() -> Self {
        Self {
            slide: Live::new([0.0; 2]),
            viewport: Live::new([0.0; 4]),
            drawn: Live::new([0.0; 4]),
            last: Cell::new(None),
            origin: Cell::new(0.0),
            jump: Cell::new(None),
            held: Cell::new(None),
        }
    }
}

/// A direct jump across several pages leaves a third colour on screen
/// when a swipe takes over. Both weights decay with the remaining distance
/// to the active page, including when the return spring is caught again.
#[derive(Clone, Copy)]
struct Jump {
    from: SpaceId,
    pages: f32,
    departure: f32,
    neighbour: f32,
}

impl Jump {
    fn dragged(self, caught: f32, position: f32) -> Option<Self> {
        if caught * self.pages <= 0.0 || position * caught <= 0.0 {
            return None;
        }
        let remaining = (caught / self.pages).min(1.0);
        let travel = position.abs() - caught.abs();
        // Pulling back toward home unwinds the captured blend. Pulling
        // further brings in the actual neighbour by the end of the drag.
        let toward = (travel / (1.0 - caught.abs()).max(0.5)).clamp(0.0, 1.0);
        let keep = remaining * (position / caught).min(1.0) * (1.0 - toward);
        Some(Self {
            from: self.from,
            pages: position,
            departure: self.departure * keep,
            neighbour: self.neighbour * keep + toward,
        })
    }
}

pub(in crate::ui) fn preview(state: &AppState) -> impl Iterator<Item = (&Space, f32)> {
    let ui = &state.spaces_ui;
    let spaces = state.browser.spaces();
    let layers = || {
        if !ui.swiping() || state.reduced_motion() || state.settings.webpage_themes {
            return None;
        }
        let pager = &state.sidebar.pager;
        let index = spaces.index_of(state.browser.active_space())?;
        let width = state.sidebar.width;
        let home = -(index as f32) * width;
        let caught = (home - pager.drag_origin(state, home)) / width;
        let position = caught + ui.position;
        let at = index.checked_add_signed(position.signum() as isize)?;
        let neighbour = spaces.all().get(at)?;
        let mut progress = position.abs().min(1.0);
        let mut departure = None;
        if let Some(jump) = pager
            .jump_for(ui.swipe_revision)
            .and_then(|j| j.dragged(caught, position))
            && let Some(from) = spaces.get(jump.from)
        {
            progress = jump.neighbour;
            // The second interpolation scales down the first by 1 - progress.
            if progress < 1.0 && jump.departure > 0.0 {
                departure = Some((from, jump.departure / (1.0 - progress)));
            }
        }
        Some([departure, (progress > 0.0).then_some((neighbour, progress))])
    };
    layers().unwrap_or_default().into_iter().flatten()
}

impl Pager {
    // The window builds before the strip and the page after it. Both must
    // see the held blend when a new touch replaces an unfinished swipe.
    fn jump_for(&self, revision: u64) -> Option<Jump> {
        match self.last.get()?.swipe {
            Some(old) if old != revision => self.held.get(),
            _ => self.jump.get(),
        }
    }

    fn drag_origin(&self, state: &AppState, home: f32) -> f32 {
        let Some(last) = self.last.get() else {
            return home;
        };
        if last.space == state.browser.active_space() {
            if last.home != home {
                return home;
            }
            if last.swipe == Some(state.spaces_ui.swipe_revision) {
                return self.origin.get();
            }
        }
        // Both rects include the sidebar's own translation.
        let [x, _, width, _] = self.drawn.get();
        if width > 0.0 {
            x - self.viewport.get()[0]
        } else {
            home
        }
    }

    fn strip(&self, state: &AppState, home: f32) -> El {
        let ui = &state.spaces_ui;
        let space = state.browser.active_space();
        let swipe = (ui.swiping() || ui.position != 0.0).then_some(ui.swipe_revision);
        let current = PagePosition { space, home, swipe };
        let previous = self.last.get();
        let last = previous.unwrap_or(current);
        let switched = space != last.space;
        let reset = previous.is_none()
            || state.reduced_motion()
            || (switched && ui.trail != Some(last.space))
            || (!switched && home != last.home);
        let drag = ui.position * state.sidebar.width;
        if reset {
            self.origin.set(home);
            self.slide.snap([home - drag, 0.0]);
        } else if swipe.is_some() {
            self.origin.set(self.drag_origin(state, home));
            self.slide.snap([self.origin.get() - drag, 0.0]);
        } else {
            self.slide.set([home, 0.0]);
        }
        if reset || switched {
            let width = state.sidebar.width;
            let distance = (home - last.home) / width;
            let pages = (home - self.drag_origin(state, home)) / width;
            let remaining = pages - distance;
            self.jump.set(if reset {
                None
            } else if distance.abs() > 1.5 {
                Some(Jump {
                    from: last.space,
                    pages: distance,
                    departure: 1.0,
                    neighbour: 0.0,
                })
            } else if remaining * distance > 0.0 {
                // A second click can leave part of the first Space visible
                // behind the one just left, even on two adjacent switches.
                state
                    .browser
                    .spaces()
                    .neighbour(last.space, remaining.signum() as isize)
                    .map(|from| {
                        let departure = remaining.abs().min(1.0);
                        Jump {
                            from,
                            pages,
                            departure,
                            neighbour: 1.0 - departure,
                        }
                    })
            } else {
                None
            });
        } else if last.swipe.is_some() && swipe != last.swipe {
            self.jump.set(self.held.take());
        }
        if swipe.is_some() {
            let caught = (home - self.origin.get()) / state.sidebar.width;
            self.held.set(
                self.jump
                    .get()
                    .and_then(|j| j.dragged(caught, caught + ui.position)),
            );
        }
        self.last.set(Some(current));
        col()
            .key("space-pages")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .drawn_rect_into(&self.drawn)
            .live_offset(self.slide.smooth(theme::SPACE_SETTLE))
    }
}

/// The tab lists of the spaces as one strip, a page wide each, which a swipe slides along and a
/// switch settles onto the new space: the page being left stays beside it until it is out of
/// sight, so the two move as one surface instead of one replacing the other.
pub(super) fn pager(state: &AppState, theme: &Theme, content: El) -> El {
    if !state.has_spaces() {
        return content;
    }
    let ui = &state.spaces_ui;
    let width = state.sidebar.width;
    let spaces = state.browser.spaces();
    let active = state.browser.active_space();
    let place = |id| spaces.index_of(id).unwrap_or(0) as f32 * width;
    let page = |id: SpaceId, body: El| {
        col()
            .key(format!("space-page-{}", id.raw()))
            // Layout callbacks anchor previews and drop targets in window coordinates.
            // Offset pages in paint, like the strip, so their offsets cancel at rest.
            .absolute(0.0, 0.0)
            .offset(place(id), 0.0)
            .offset_motion(Anim::INSTANT)
            .w_full()
            .h_full()
            .child(body)
    };
    let mut strip = state
        .sidebar
        .pager
        .strip(state, -place(active))
        .child(page(active, content));
    let pulled = state.neighbour_space(ui.ghost).filter(|id| *id != active);
    let left = ui.trail.filter(|id| *id != active && Some(*id) != pulled);
    // Two keys, so a space pulled back in starts from the top as its own list will.
    for (id, key) in [(pulled, "space-ghost"), (left, "space-trail")] {
        if let Some(id) = id {
            strip = strip.child(page(id, super::tabs::ghost_page(state, theme, id, key)));
        }
    }
    strip
}

/// Swipe previews carry the destination name without a second interactive menu.
pub(super) fn heading(
    state: &AppState,
    theme: &Theme,
    id: SpaceId,
    overlays: Option<&mut Vec<El>>,
) -> Option<El> {
    use crate::ui::components::{
        controls,
        menu::{Menu, MenuItem},
    };
    use crate::ui::icons;
    use elaris_ui::{text, tok::type_};
    if !state.has_spaces() || !state.settings.show_space_name {
        return None;
    }
    let space = state.browser.spaces().get(id)?;
    let heading = row()
        .key(format!("space-heading-{}", id.raw()))
        .w_full()
        .h(theme::ICON_BUTTON)
        .pl(theme::ROW_PADDING)
        .center_y()
        .hover_group()
        .child(
            text(space.name.clone())
                .font(type_::TITLE)
                .color(theme.text_muted)
                .single_line()
                .grow(1.0)
                .min_w(0.0),
        );
    let Some(layer) = overlays else {
        return Some(heading);
    };
    let open = state.spaces_ui.menu_open;
    let mut trigger = controls::icon_button(
        "space-actions",
        "Space options",
        &icons::MORE,
        theme::ICON_BUTTON,
        theme,
    )
    .on_press_tx(|state: &mut AppState, tx| {
        state.spaces_ui.menu_open = !state.spaces_ui.menu_open;
        if state.spaces_ui.menu_open {
            tx.focus_when_shown("space-actions-menu-item0", true);
        }
    });
    if !open {
        trigger = trigger.group_opacity(0.0, 1.0);
    }
    let menu = Menu::new("space-actions-menu")
        .trigger(trigger)
        .focus_return("space-actions")
        .placement(elaris_ui::Side::Right, elaris_ui::Align::Start)
        .open(open)
        .on_close(|state: &mut AppState| state.spaces_ui.menu_open = false)
        .item(
            MenuItem::new("Edit Space…").on_select_tx(move |state: &mut AppState, tx| {
                state.spaces_ui.menu_open = false;
                state.open_space_editor(Some(id), tx);
            }),
        )
        .item(
            MenuItem::new("Open in New Window").on_select_tx(move |state: &mut AppState, tx| {
                state.spaces_ui.menu_open = false;
                state.open_space_window(id, tx);
            }),
        )
        .separator()
        .item(
            MenuItem::new("New Folder").on_select_tx(|state: &mut AppState, tx| {
                state.spaces_ui.menu_open = false;
                state.new_empty_folder(crate::tab::TabSection::Regular, None, tx);
            }),
        )
        .item(
            MenuItem::new("New Space…")
                .disabled(!state.can_add_space())
                .on_select_tx(|state: &mut AppState, tx| {
                    state.spaces_ui.menu_open = false;
                    state.open_space_editor(None, tx);
                }),
        )
        .separator()
        .item(
            MenuItem::new("Delete Space…")
                .disabled(state.browser.spaces().len() == 1)
                .on_select_tx(move |state: &mut AppState, tx| {
                    state.spaces_ui.menu_open = false;
                    state.open_space_editor(Some(id), tx);
                    state.ask_delete_space(tx);
                }),
        );
    Some(heading.child(menu.build(state, theme, layer)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_cells_fit_the_room_without_changing_the_roomy_dock() {
        assert_eq!(cell_width(4, 217.0), 14.0);
        assert_eq!(cell_width(6, 116.0), 14.0);
        assert_eq!(cell_width(16, 116.0), 7.0);
        for count in 1..=16 {
            for room in [0.0, 20.0, 90.0, 116.0, 217.0] {
                let width = cell_width(count, room);
                assert!((0.0..=theme::SPACE_DOT_PITCH).contains(&width));
                assert!(width * count as f32 <= room);
            }
        }
    }

    #[test]
    fn a_swipe_trades_light_between_the_open_cell_and_the_one_pulled_in() {
        assert_eq!(ink(1, 1, 3, 0.0), 1.0);
        assert_eq!(ink(2, 1, 3, 0.25), 0.25);
        assert_eq!(ink(1, 1, 3, 0.25), 0.75);
        assert_eq!(ink(0, 1, 3, -0.5), 0.5);
        assert_eq!(ink(0, 1, 3, 0.5), 0.0);
    }

    #[test]
    fn past_either_end_the_open_cell_stays_lit() {
        assert_eq!(ink(0, 0, 3, -0.4), 1.0);
        assert_eq!(ink(2, 2, 3, 0.4), 1.0);
    }
}
