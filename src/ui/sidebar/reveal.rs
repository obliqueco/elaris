// SPDX-License-Identifier: GPL-3.0-only

//! Scrolling the tab list to the active tab's row when that row changes, or when the list gets too
//! short for it. Returning to a space or a previous tab keeps a visible row in place even if the
//! rows above it changed. A list scrolled away by hand keeps its offset instead.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use elaris_session::spaces::{SpaceId, Spaces};
use elaris_ui::Tx;

use super::drag::{PreviewItem, RowKind};
use super::tabs::{covering_folder, reveal_folder, reveal_tab};
use crate::app::AppState;
use crate::tab::{FolderId, Tab, TabId, TabSection};
use crate::ui::{horizontal_tabs, split_tabs, theme};

/// Which row stands for the active tab, and in which list.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    tab: TabId,
    space: SpaceId,
    section: TabSection,
    folder: Option<FolderId>,
    /// The first pane of its split, whose row the panes share.
    leader: Option<TabId>,
}

impl Place {
    fn new(state: &AppState, space: SpaceId, tab: &Tab) -> Self {
        let (id, section) = (tab.id(), tab.section());
        Self {
            tab: id,
            space,
            section,
            folder: tab.folder(),
            leader: split_tabs::members(state, section, id).map(|panes| panes[0]),
        }
    }
}

/// How a space's list was while it was last there.
#[derive(Default)]
struct View {
    /// Where the active tab's row was.
    active: Option<Place>,
    /// How tall the list was, how far it was scrolled, and whether the row showed whole in it.
    height: f32,
    offset: f32,
    shown: bool,
    /// Whether the open players cut the row off, or something else did meanwhile.
    waiting: bool,
    /// The collapsed folder whose header stood for the row, and how far below the top of the list
    /// the row or header was while it showed whole.
    covering: Option<FolderId>,
    row: Option<f32>,
    /// The last place saved for each previously active tab, newest last. Going back to one
    /// restores its offset and row unless the list was scrolled by hand since.
    back: Vec<(Place, f32, Option<f32>)>,
}

/// The preview reads the same position the real list will restore and consume on landing.
struct Position {
    offset: f32,
    top: Option<f32>,
    back: Option<usize>,
}

impl View {
    fn position(&self, at: Place, entering: bool) -> Position {
        if self.active.is_some_and(|from| from.tab != at.tab)
            && let Some(index) = self.back.iter().rposition(|(place, ..)| *place == at)
        {
            let (_, offset, top) = self.back[index];
            return Position {
                offset,
                top,
                back: Some(index),
            };
        }
        Position {
            offset: self.offset,
            top: self.row.filter(|_| entering && self.active == Some(at)),
            back: None,
        }
    }
}

/// Whether a row `top` below the top of a list `height` tall shows whole.
fn fits(top: f32, height: f32) -> bool {
    (-0.5..=height - theme::ROW_HEIGHT + 0.5).contains(&top)
}

#[derive(Default)]
pub(super) struct Reveal {
    /// The list of the space on screen.
    view: View,
    /// The space `view` is of.
    space: Option<SpaceId>,
    /// The sidebar may stay hidden through several switches before it can restore a row.
    entering: bool,
    /// The lists of the spaces this window left, until it goes back to them.
    left: HashMap<SpaceId, View>,
    /// The space of the list that was laid out last, whose scroll offset is the live one.
    pub(super) listed: Option<SpaceId>,
    /// The user scrolled the list since the last poll.
    pub(super) by_hand: Rc<Cell<bool>>,
}

impl Reveal {
    /// Forgets where every list was, but not which one is laid out.
    pub(super) fn reset(&mut self) {
        *self = Self {
            listed: self.listed,
            ..Self::default()
        };
    }

    /// How far the list of `space` was scrolled when it was last there. `live` is the offset of
    /// the list laid out last.
    pub(super) fn offset(&self, space: SpaceId, live: f32) -> f32 {
        if self.listed.is_none_or(|listed| listed == space) {
            live
        } else if self.space == Some(space) {
            self.view.offset
        } else {
            self.left.get(&space).map_or(0.0, |view| view.offset)
        }
    }

    /// Puts the list that was left away and takes out the one of `space`. The strip of
    /// `horizontal` tabs is one list for every space, so it keeps none.
    fn enter(&mut self, space: SpaceId, live: f32, horizontal: bool, spaces: &Spaces) {
        if self.space == Some(space) {
            return;
        }
        self.entering = !horizontal;
        let mut view = std::mem::take(&mut self.view);
        if horizontal {
            self.space = Some(space);
            return;
        }
        if let Some(left) = self.space.replace(space) {
            // The new list may be laid out already, which makes the live offset its own.
            if self.listed == Some(left) {
                view.offset = live;
            }
            self.left.insert(left, view);
        }
        self.view = self.left.remove(&space).unwrap_or_default();
        self.left.retain(|space, _| spaces.contains(*space));
    }
}

/// Notes where the list and the row of the tab that was active last are. Runs before a poll drops
/// the rows of a space that was left.
pub(crate) fn measure_row(state: &mut AppState) {
    let reveal = &mut state.sidebar.reveal;
    if !reveal.entering && reveal.listed.is_some() && reveal.listed == reveal.space {
        let view = &mut reveal.view;
        view.row = view
            .active
            .and_then(|place| state.tab_drag.row_top(place.tab, view.covering));
    }
}

/// A space may never have been laid out, or its favourites may have changed while away.
pub(super) fn list_shift(state: &AppState, space: SpaceId) -> f32 {
    let Some(listed) = state.sidebar.reveal.listed else {
        return 0.0;
    };
    if listed == space || state.horizontal_tabs() {
        return 0.0;
    }
    super::tabs::favourites_height(state, space) - super::tabs::favourites_height(state, listed)
}

/// Scrolls the preview a swipe pulls in to where the list of `space` will open. Its folders show
/// flat, so the active tab's row goes where it will be rather than the offset.
pub(crate) fn place_preview(state: &AppState, space: SpaceId, tx: &mut Tx) {
    let empty = View::default();
    let view = state.sidebar.reveal.left.get(&space).unwrap_or(&empty);
    let shift = list_shift(state, space);
    // Only a shorter grid needs a scroll adjustment. The inset handles a taller one.
    let scroll = (-shift).max(0.0);
    let Some(tab) = state
        .browser
        .tab_to_show(space)
        .and_then(|id| state.browser.tab(id))
    else {
        tx.scroll_from("space-ghost", view.offset + scroll);
        return;
    };
    let at = Place::new(state, space, tab);
    let Position { offset, top, .. } = view.position(at, true);
    tx.scroll_from("space-ghost", offset + scroll);
    let (row, inset) = super::tabs::ghost_target(state, tab);
    let height = state.tab_drag.list_height() - shift;
    if let Some(top) = top.filter(|top| fits(*top, height)) {
        tx.scroll_key_to(row, top - scroll - inset);
    } else if top.is_some() || view.active != Some(at) {
        tx.scroll_into_view_in("space-ghost", row);
    }
}

/// The key of the line that holds `tab`, or the header of the collapsed `covering` folder.
fn line_key(state: &AppState, tab: &Tab, covering: Option<FolderId>) -> String {
    let row = covering.map_or(RowKind::Item(PreviewItem::Tab(tab.id())), RowKind::Header);
    super::tabs::line_key(state, tab.section(), row, None, "")
}

/// Whether the sidebar has a tab list to scroll.
fn has_list(state: &AppState) -> bool {
    let sidebar = &state.sidebar;
    state.setup.as_ref().is_none_or(|setup| setup.finishing)
        && !state.is_mini()
        && state.browser.fullscreen_tab().is_none()
        && (state.horizontal_tabs()
            || !sidebar.collapsed
            || sidebar.collapsing
            || sidebar.peeking
            || sidebar.peek_closing)
}

/// Scrolls to the active tab's row when another tab or list takes the screen, when the row moves
/// to another section, folder or split, or when the list gets too short for it. Returns whether it
/// asked.
pub(crate) fn reveal_active(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut offset = state.tab_drag.scroll_live().get()[0];
    let space = state.browser.active_space();
    let horizontal = state.horizontal_tabs();
    let reveal = &mut state.sidebar.reveal;
    // Before another space's list takes its place.
    if reveal.by_hand.take() || state.tab_drag.drag_over() {
        reveal.view.back.clear();
    }
    reveal.enter(space, offset, horizontal, state.browser.spaces());
    if !has_list(state) {
        return false;
    }
    let entering = std::mem::take(&mut state.sidebar.reveal.entering);
    // Until this space's own list is laid out, the offset and height are those of another.
    let laid_out = horizontal || state.sidebar.reveal.listed == Some(space);
    if state.tab_drag.drag_over() {
        // A drag scrolls the list itself, and the list stays where that leaves it.
        let view = &mut state.sidebar.reveal.view;
        view.shown &= !laid_out || offset == view.offset;
        return false;
    }
    let Some(tab) = state.browser.active_tab() else {
        // The list of an empty space is another one, so the next tab's row is asked for afresh.
        state.sidebar.reveal.view.active = None;
        return false;
    };
    let (id, section) = (tab.id(), tab.section());
    let at = Place::new(state, space, tab);
    let covering = covering_folder(state, tab);
    let last = &state.sidebar.reveal.view;
    if horizontal && last.active == Some(at) && tx.viewport_changed() {
        let key = covering.map_or_else(
            || horizontal_tabs::reveal_key(state, tab),
            super::tabs::folder_key,
        );
        keep_visible_on_resize(at, key, tx);
        return false;
    }
    let height = state.tab_drag.list_height() - list_shift(state, space);
    // A row scrolled away in the frame that made the list shorter wouldn't show at the old height
    // either.
    let cut_off = laid_out
        && last.shown
        && height < last.height
        && state.tab_drag.row_whole_in(last.height, id, covering) != Some(false);
    // The open players take the end of the list's room only while they are in use, so a row cut off
    // meanwhile waits for them to close. By then it has its room back, or the list moves for it.
    let waited = last.waiting && last.active == Some(at) && offset == last.offset;
    let waiting = state.sidebar.players.open && (cut_off || waited);
    let cut_off = !state.sidebar.players.open && (cut_off || waited);
    let position = last.position(at, entering);
    // A favourite has no row in the list.
    let asks = (horizontal || section != TabSection::Favourite)
        && (last.active != Some(at) || cut_off || position.top.is_some());
    let from = last.active.filter(|from| !horizontal && from.tab != id);
    if !asks && !laid_out && from.is_none() {
        return false;
    }
    // A long list forgets the row it no longer has room for. Until it scrolls, that row still
    // counts as shown, as it was before the list got shorter.
    let whole = state.tab_drag.row_whole(id, covering);
    let shown = asks
        || if laid_out {
            whole.unwrap_or(last.shown && offset == last.offset)
        } else {
            last.shown
        };
    if let Some(index) = position.back {
        state.sidebar.reveal.view.back.truncate(index);
    }
    if let Some(from) = from {
        let view = &mut state.sidebar.reveal.view;
        view.back
            .retain(|(place, ..)| place.tab != from.tab && state.browser.tab(place.tab).is_some());
        if state.browser.tab(from.tab).is_some() {
            let departing = if laid_out { offset } else { view.offset };
            view.back.push((from, departing, view.row));
        }
    }
    if position.back.is_some() {
        offset = position.offset;
        state.sidebar.reveal.view.offset = offset;
        // Before the row below is asked for, so the list moves on only if that row needs it.
        tx.scroll_from("tabs-scroll", offset);
    }
    if let Some(top) = position.top.filter(|top| asks && fits(*top, height)) {
        // Tabs opened or closed above it since don't move it.
        let key = match covering {
            Some(folder) => super::tabs::folder_key(folder),
            None => super::tabs::tab_key(state, id, section),
        };
        let key = if covering.is_none() && super::tabs::tiled(state, tab) {
            key
        } else {
            format!("{}/{key}", line_key(state, tab, covering))
        };
        tx.scroll_key_to(key, top);
    } else if asks {
        match covering {
            Some(folder) => reveal_folder(state, folder, tx),
            None => reveal_tab(state, tab, tx),
        }
    }
    let view = &mut state.sidebar.reveal.view;
    if view.active != Some(at) {
        view.row = None;
    }
    view.active = Some(at);
    view.shown = shown;
    view.waiting = waiting;
    view.covering = covering;
    if laid_out {
        view.height = height;
        view.offset = offset;
    }
    asks || position.back.is_some()
}

#[test]
fn moving_tabs_between_activations_keeps_only_their_latest_positions() {
    let mut state = AppState::new(Some("one.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("two.example").unwrap();
    let folder = state
        .browser
        .create_empty_folder(TabSection::Regular, None, "Work")
        .unwrap();
    state.sidebar.reveal.listed = Some(state.browser.active_space());
    reveal_active(&mut state, &mut Tx::default());
    for (next, offset) in [(b, 10.0), (a, 20.0), (b, 30.0), (a, 40.0)] {
        state.tab_drag.scroll_live().set([offset, 100.0]);
        state.move_tab_into_folder(next, folder);
        state.activate(next);
        reveal_active(&mut state, &mut Tx::default());
        state.move_tab_out_of_folder(next);
        reveal_active(&mut state, &mut Tx::default());
    }
    let back = &state.sidebar.reveal.view.back;
    assert_eq!(back.len(), 2);
    assert_eq!((back[0].0.tab, back[0].1), (a, 30.0));
    assert_eq!((back[1].0.tab, back[1].1), (b, 40.0));
}

fn keep_visible_on_resize(at: Place, key: String, tx: &mut Tx) {
    let viewport = Rc::new(Cell::new(None));
    let read = viewport.clone();
    tx.read_layout_if(horizontal_tabs::SCROLL, move |_: &mut AppState, rect, _| {
        read.set(rect);
        false
    });
    tx.read_layout_if(key.clone(), move |state: &mut AppState, rect, tx| {
        let Some([left, _, width, _]) = viewport.get() else {
            return false;
        };
        let view = &mut state.sidebar.reveal.view;
        if !state.tab_drag.drag_over() && view.active == Some(at) {
            view.height = width;
            view.offset = state.tab_drag.scroll_live().get()[0];
            view.shown =
                rect.is_some_and(|[x, _, w, _]| x >= left - 0.5 && x + w <= left + width + 0.5);
            if view.shown {
                tx.scroll_into_view_in(horizontal_tabs::SCROLL, key);
            }
        }
        false
    });
}
