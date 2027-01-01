// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::{radius, space};
use elaris_ui::{
    Cx, El, Key, KeyEvent, PhysicalInput, SurfaceFit, Transition, Tx, col, el, row, text,
};

use crate::app::AppState;
use crate::shortcuts::{self, Shortcut};
use crate::tab::{Tab, TabId};
use crate::ui::components::frosted::Frosted;
use crate::ui::components::{
    anchored_panel::AnchoredPanel,
    surface,
    tab_panel::{ROW, TabRows, tab_filter, tab_labels, tab_symbol},
    widgets,
};
use crate::ui::{
    theme::{self, Theme},
    viewport,
};

const PANEL: &str = "quick-tab-switcher";
const LIST: &str = "quick-tab-list";
const INPUT: &str = "tab-search-input";
const CARD: f32 = 208.0;
const GAP: f32 = space::S2;
const PREVIEW_RADIUS: f32 = radius::MD;
const CARD_RADIUS: f32 = PREVIEW_RADIUS + GAP;
const PANEL_RADIUS: f32 = CARD_RADIUS + GAP;
const STRIDE: f32 = CARD + GAP;
const HEIGHT: f32 = 166.0;

enum Mode {
    Cycle { control: bool },
    Search,
}

pub(crate) struct Switcher {
    mode: Mode,
    origin: Option<TabId>,
    previous_focus: Option<String>,
    candidates: Vec<TabId>,
    selected: TabId,
    revision: u64,
}

impl Switcher {
    fn selection(&self) -> Option<TabId> {
        (self.selected != TabId::NONE).then_some(self.selected)
    }

    fn advance(&mut self, backwards: bool) {
        let count = self.candidates.len();
        if count == 0 {
            return;
        }
        let index = self
            .candidates
            .iter()
            .position(|&id| id == self.selected)
            .unwrap_or(if backwards { 0 } else { count - 1 });
        self.selected = self.candidates[if backwards {
            (index + count - 1) % count
        } else {
            (index + 1) % count
        }];
    }
}

pub(crate) fn cycle_key(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    let backwards = match shortcuts::shortcut(event, tx) {
        Some(Shortcut::CycleRecentTab) => false,
        Some(Shortcut::CycleRecentTabBack) => true,
        Some(action @ (Shortcut::PagePreviousTab | Shortcut::PageNextTab)) => {
            if !state.tab_drag.is_dragging() {
                shortcuts::dispatch(state, action, tx);
            }
            return true;
        }
        _ => return false,
    };
    cycle(state, backwards, event.mods.ctrl, tx);
    if !event.mods.cmd
        && !event.mods.ctrl
        && state
            .tab_switcher
            .as_ref()
            .is_some_and(|s| matches!(s.mode, Mode::Cycle { .. }))
    {
        commit(state, tx);
    }
    true
}

pub(crate) fn cycle(state: &mut AppState, backwards: bool, control: bool, tx: &mut Tx) {
    if state.tab_drag.is_dragging() {
        return;
    }
    reconcile(state, tx);
    if let Some(switcher) = &mut state.tab_switcher
        && matches!(switcher.mode, Mode::Cycle { .. })
    {
        switcher.advance(backwards);
        tx.motion(theme::TAB_REORDER_MOTION);
    } else if let Some(switcher) = open(state, Mode::Cycle { control }, tx)
        && (switcher.origin.is_some() || backwards)
    {
        switcher.advance(backwards);
    }
}

pub(crate) fn search(state: &mut AppState, tx: &mut Tx) {
    if !state.is_mini() && !state.tab_drag.is_dragging() {
        open(state, Mode::Search, tx);
        tx.scroll_to_instant(LIST, 0.0, 0.0);
    }
}

fn open<'a>(state: &'a mut AppState, mode: Mode, tx: &mut Tx) -> Option<&'a mut Switcher> {
    let candidates = state.browser.recent_tabs();
    let (focus, revision) = match mode {
        Mode::Cycle { .. } if candidates.len() < 2 => return None,
        Mode::Cycle { .. } => (PANEL, state.browser.tab_membership_revision()),
        Mode::Search => (INPUT, state.browser.tabs_revision()),
    };
    if matches!(mode, Mode::Search) || state.tab_switcher.is_some() {
        state.tab_search_input = Default::default();
    }
    let previous_focus = state.tab_switcher.take().map_or_else(
        || tx.focused().map(str::to_owned),
        |switcher| switcher.previous_focus,
    );
    state.dismiss_context_menu();
    state.dismiss_page_menu();
    tx.focus(focus, false);
    tx.motion(theme::TAB_PRESENCE_MOTION);
    Some(state.tab_switcher.insert(Switcher {
        mode,
        origin: state.browser.active_tab().map(Tab::id),
        previous_focus,
        selected: candidates.first().copied().unwrap_or(TabId::NONE),
        candidates,
        revision,
    }))
}

pub(crate) fn commit(state: &mut AppState, tx: &mut Tx) {
    if let Some(id) = state.tab_switcher.as_ref().and_then(Switcher::selection) {
        finish(state, Some(id), tx);
    }
}

pub(crate) fn finish(state: &mut AppState, target: Option<TabId>, tx: &mut Tx) {
    let Some(switcher) = state.tab_switcher.take() else {
        return;
    };
    let active = state.browser.active_tab();
    let same_origin = switcher.origin == active.map(Tab::id);
    let searching = matches!(switcher.mode, Mode::Search);
    let target = target.filter(|&id| {
        same_origin
            && switcher.candidates.contains(&id)
            && state.browser.tab(id).is_some_and(|tab| {
                state.browser.shows(tab)
                    && (!searching || tab_filter(&state.tab_search_input.text)(tab))
            })
    });
    if searching {
        state.tab_search_input = Default::default();
    }
    if let Some(target) = target {
        if active.and_then(Tab::display_address).is_some() {
            state.omnibox.close();
        }
        state.dismiss_find();
        state.shortcut_cheatsheet_open = false;
        state.downloads_open = false;
        state.choose_open_tab(target);
        crate::app::focus_opened_tab(state, tx);
    } else if same_origin {
        let focus = switcher
            .previous_focus
            .as_deref()
            .filter(|&key| key != "omnibox-input" || state.omnibox.open)
            .unwrap_or_else(|| viewport::focus_key(&state.browser));
        tx.focus(focus, false);
    }
    tx.instant();
}

pub(crate) fn reconcile(state: &mut AppState, tx: &mut Tx) -> bool {
    let Some(switcher) = &mut state.tab_switcher else {
        return false;
    };
    if switcher.origin != state.browser.active_tab().map(Tab::id) {
        finish(state, None, tx);
        return true;
    }
    if matches!(switcher.mode, Mode::Search) {
        return filter(state, false, tx);
    }
    let revision = state.browser.tab_membership_revision();
    if switcher.revision == revision {
        return false;
    }
    let before = switcher.candidates.len();
    let live: std::collections::HashSet<_> = state.browser.space_tabs().map(Tab::id).collect();
    switcher.candidates.retain(|id| live.contains(id));
    switcher.revision = revision;
    if switcher.candidates.len() < 2 || !switcher.candidates.contains(&switcher.selected) {
        finish(state, None, tx);
        true
    } else {
        before != switcher.candidates.len()
    }
}

fn filter(state: &mut AppState, edited: bool, tx: &mut Tx) -> bool {
    let Some(switcher) = state
        .tab_switcher
        .as_mut()
        .filter(|s| matches!(s.mode, Mode::Search))
    else {
        return false;
    };
    let revision = state.browser.tabs_revision();
    if !edited && switcher.revision == revision {
        return false;
    }
    let matches = tab_filter(&state.tab_search_input.text);
    let mut found = state.browser.recent_tabs();
    found.retain(|&id| state.browser.tab(id).is_some_and(&matches));
    if edited || switcher.candidates.is_empty() {
        switcher.selected = found.first().copied().unwrap_or(TabId::NONE);
        tx.scroll_to_instant(LIST, 0.0, 0.0);
    } else if !found.contains(&switcher.selected) {
        switcher.selected = TabId::NONE;
    } else if found != switcher.candidates {
        tx.scroll_into_view_in(LIST, entry_key(switcher.selected));
    }
    switcher.candidates = found;
    switcher.revision = revision;
    true
}

fn physical(state: &mut AppState, input: &PhysicalInput, tx: &mut Tx) -> bool {
    match input {
        PhysicalInput::Modifiers(mods) => {
            let Some(Switcher {
                mode: Mode::Cycle { control },
                ..
            }) = &state.tab_switcher
            else {
                return false;
            };
            let held = if *control { mods.ctrl } else { mods.cmd };
            if held {
                return false;
            }
            commit(state, tx);
            true
        }
        _ => false,
    }
}

fn key(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    if cycle_key(state, event, tx) {
        return true;
    }
    let Some(switcher) = &mut state.tab_switcher else {
        return false;
    };
    let searching = matches!(switcher.mode, Mode::Search);
    match event.key {
        Key::Escape => finish(state, None, tx),
        Key::Up | Key::Down if searching => {
            switcher.advance(event.key == Key::Up);
            if let Some(id) = switcher.selection() {
                tx.scroll_into_view_in(LIST, entry_key(id));
            }
        }
        Key::Left | Key::Right if !searching => {
            switcher.advance(event.key == Key::Left);
            tx.motion(theme::TAB_REORDER_MOTION);
        }
        Key::Enter => commit(state, tx),
        _ if searching || event.mods.cmd || event.mods.logo => return false,
        _ => {}
    }
    true
}

fn entry_key(id: TabId) -> String {
    format!("quick-tab-{}", id.raw())
}

pub(crate) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    reduced: bool,
) -> Option<El> {
    let switcher = state.tab_switcher.as_ref()?;
    if matches!(switcher.mode, Mode::Search) {
        return Some(search_view(state, switcher, cx, theme));
    }
    let tabs = &switcher.candidates;
    let selected = tabs.iter().position(|&id| id == switcher.selected)?;
    let available = super::window::size(state)[0] - 2.0 * (space::S6 + GAP);
    let visible = ((available + GAP) / STRIDE).floor().clamp(1.0, 5.0) as usize;
    let visible = visible.min(tabs.len());
    let width = visible as f32 * STRIDE - GAP;
    let first = selected
        .saturating_sub(visible / 2)
        .min(tabs.len() - visible);
    let x = |index: usize| (index as f32 - first as f32) * STRIDE;
    let motion = theme::spatial_motion(reduced, theme::TAB_REORDER_MOTION);
    let range = first.saturating_sub(1)..(first + visible + 1).min(tabs.len());
    let items = range.filter_map(|i| {
        let tab = state.browser.tab(tabs[i])?;
        Some(
            entry(state, tab, i == selected, theme)
                .key(entry_key(tabs[i]))
                .position_in_set(i + 1, tabs.len())
                .absolute(x(i), 0.0)
                .frame_motion(motion),
        )
    });

    let native_glass = theme::window_panel_glass(state) && !cx.system_reduced_transparency();
    let mut reveal = Transition::identity();
    if !reduced {
        reveal.insertion.scale = 0.92;
    }
    let panel = surface::popover(col(), PANEL_RADIUS, theme.overlay_panel, theme)
        .key(PANEL)
        .w(width + 2.0 * GAP)
        .padding(GAP)
        .liquid_glass(
            native_glass,
            theme.overlay_glass,
            theme::OMNIBOX_BACKDROP_BLUR,
        )
        .focusable(true)
        .role("listbox")
        .label("Recently used tabs")
        .active_descendant(entry_key(switcher.selected))
        .description_static(
            "Release Control or press Enter to switch tabs. Press Escape to cancel.",
        )
        .preserve_focus_on_press(true)
        .on_physical_input(physical)
        .on_key(key)
        .transition(Transition::none())
        .child(
            el().key(LIST)
                .size(width, HEIGHT)
                .continuous_corners()
                .clip_rounded(CARD_RADIUS)
                .child(
                    el().key("quick-tab-selection")
                        .absolute(x(selected), 0.0)
                        .size(CARD, HEIGHT)
                        .radius(CARD_RADIUS)
                        .continuous_corners()
                        .fill(theme.accent.alpha(0.13))
                        .border(2.0, theme.accent)
                        .frame_motion(motion)
                        .inert(),
                )
                .children(items),
        );

    let panel = theme.native_glass_panel(cx, native_glass, PANEL, PANEL_RADIUS, panel);

    Some(
        col()
            .key("quick-tab-overlay")
            .transition(reveal)
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .px(space::S6)
            .pb(space::S6)
            .center()
            .child(
                el().key("quick-tab-dismiss")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .preserve_focus_on_press(true)
                    .on_press_tx(|state: &mut AppState, tx| finish(state, None, tx))
                    .on_wheel(|_: &mut AppState, _, _| true),
            )
            .child(panel),
    )
}

fn search_view(state: &AppState, switcher: &Switcher, cx: &mut Cx<AppState>, theme: &Theme) -> El {
    let anchor = AnchoredPanel::new(state, cx, PANEL, true);
    let selected = switcher.selection();
    let input = &state.tab_search_input;
    let mut field = widgets::search_editor(theme, input, INPUT, "Search open tabs", |state| {
        &mut state.tab_search_input
    })
    .description_static("Use the arrow keys to select a tab, Enter to switch or Escape to cancel.")
    .on_input_change(|state, tx| {
        filter(state, true, tx);
    })
    .on_input_key(key);
    if let Some(id) = selected {
        field = field.active_descendant(entry_key(id));
    }
    let search = widgets::search_field(
        theme,
        field,
        INPUT,
        "tab-search-clear",
        !input.text.is_empty(),
        |state, tx| {
            state.tab_search_input.replace_text("");
            filter(state, true, tx);
        },
    );
    let height = anchor.list_limit(theme::FIELD_HEIGHT + GAP);
    let results = TabRows {
        key: "tab-search-items",
        tabs: &switcher.candidates,
        selected,
        full_address: true,
        option_key: entry_key,
    }
    .search_results(state, theme, "tab-search-empty", |entry, tab| {
        let id = tab.id();
        entry.on_press_tx(move |state: &mut AppState, tx| finish(state, Some(id), tx))
    })
    .key(LIST)
    .label("Open tabs")
    .h((switcher.candidates.len().max(1) as f32 * ROW).min(height));
    let panel = anchor
        .surface(theme)
        .role("dialog")
        .label("Search tabs")
        .modal_tx(true, |state, tx| finish(state, None, tx))
        .preserve_focus_on_press(true)
        .keys_scroll(LIST)
        .gap(GAP)
        .child(search)
        .child(results);
    anchor.wrap(cx, theme, "quick-tab-overlay", panel)
}

fn entry(state: &AppState, tab: &Tab, selected: bool, theme: &Theme) -> El {
    let id = tab.id();
    let (title, address) = tab_labels(tab);
    let preview = col()
        .w_full()
        .h(112.0)
        .center()
        .gap(GAP)
        .fill(theme.address_field)
        .radius(PREVIEW_RADIUS)
        .continuous_corners()
        .clip_rounded(PREVIEW_RADIUS);
    let preview = if let Some(pixels) = state.browser.thumbnail(id) {
        preview.pixels_fit(&pixels, SurfaceFit::Fill)
    } else {
        preview.child(tab_symbol(tab, 32.0, theme)).child(
            text(address)
                .font(elaris_ui::tok::type_::LABEL)
                .color(theme.text_muted)
                .single_line()
                .truncate(),
        )
    };
    col()
        .size(CARD, HEIGHT)
        .padding(GAP)
        .role("option")
        .label(if selected {
            format!("{title}, selected")
        } else {
            title.to_owned()
        })
        .preserve_focus_on_press(true)
        .child(preview)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .items_center()
                .gap(GAP)
                .px(space::S1)
                .child(tab_symbol(tab, 16.0, theme))
                .child(
                    text(title)
                        .min_w(0.0)
                        .grow(1.0)
                        .font(theme::row_type(selected))
                        .color(theme.text)
                        .single_line()
                        .truncate(),
                ),
        )
        .on_pointer_move_local(move |state: &mut AppState, _, tx| {
            if let Some(switcher) = &mut state.tab_switcher
                && switcher.selected != id
            {
                switcher.selected = id;
                tx.motion(theme::TAB_REORDER_MOTION);
            }
        })
        .on_press_tx(move |state: &mut AppState, tx| finish(state, Some(id), tx))
}
