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

#[cfg(test)]
mod tests {
    use elaris_core::settings::AddressBarPosition;
    use elaris_ui::{Env, Mods, Runtime};

    use super::*;
    use crate::tab::TabSection;
    use crate::ui::VIEWPORT;

    fn runtime() -> (Runtime<AppState>, Vec<TabId>) {
        let mut state = AppState::new(Some("first.example"));
        let ids = [
            state.browser.active_tab().unwrap().id(),
            state
                .browser
                .restore_tab_in_section("elaris://history", "", true, TabSection::Favourite)
                .unwrap(),
            state
                .browser
                .restore_tab_in_section("third.example", "Third", true, TabSection::Regular)
                .unwrap(),
        ];
        state.activate(ids[1]);
        state.activate(ids[0]);
        let mut runtime =
            Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
        runtime.frame(0.0);
        runtime.update(|_, tx| tx.focus(VIEWPORT, false));
        runtime.frame(0.0);
        (runtime, ids.to_vec())
    }

    fn cycle(runtime: &mut Runtime<AppState>, shift: bool) {
        runtime.key(KeyEvent {
            key: Key::Tab,
            mods: Mods {
                ctrl: true,
                shift,
                ..Mods::default()
            },
        });
        runtime.frame(0.0);
    }

    fn release(runtime: &mut Runtime<AppState>) {
        runtime.physical_input(PhysicalInput::Modifiers(Mods::default()));
        runtime.frame(0.0);
    }

    fn search_chord() -> KeyEvent {
        KeyEvent {
            key: Key::Command('a'),
            mods: Mods {
                cmd: true,
                ctrl: cfg!(not(target_os = "macos")),
                logo: cfg!(target_os = "macos"),
                shift: true,
                ..Mods::default()
            },
        }
    }

    fn search(runtime: &mut Runtime<AppState>) {
        runtime.on_key = Some(shortcuts::on_key);
        runtime.set_on_key_capture(Some(shortcuts::capture));
        runtime.poll = Some(crate::app::poll);
        runtime.key(search_chord());
        runtime.frame(0.0);
        release(runtime);
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some(INPUT)));
    }

    fn press(runtime: &mut Runtime<AppState>, key: Key) {
        runtime.key(key.into());
        runtime.frame(0.016);
    }

    fn results(runtime: &Runtime<AppState>) -> &[TabId] {
        &runtime.state.tab_switcher.as_ref().unwrap().candidates
    }

    #[test]
    fn search_filters_open_tabs_with_the_sidebar_hidden() {
        let (mut runtime, ids) = runtime();
        runtime.update(|state, _| state.sidebar.collapsed = true);
        runtime.frame(1.0);
        search(&mut runtime);
        assert_eq!(results(&runtime), ids);
        press(&mut runtime, Key::Text("example".into()));
        assert_eq!(results(&runtime), [ids[0], ids[2]]);
        press(&mut runtime, Key::Down);
        runtime.pointer_move(2.0, 320.0);
        runtime.frame(0.1);
        runtime.pointer_move(480.0, 320.0);
        assert_eq!(runtime.state.browser.recent_tabs(), ids);
        assert!(
            runtime
                .state
                .browser
                .tab(ids[2])
                .unwrap()
                .engine
                .deferred_load
        );
        assert!(runtime.state.sidebar.collapsed && !runtime.state.sidebar.peeking);
        press(&mut runtime, Key::Enter);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[2]);
        assert!(runtime.state.tab_switcher.is_none());
        assert!(runtime.state.sidebar.collapsed && !runtime.state.sidebar.peeking);
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some(VIEWPORT)));
    }

    #[test]
    fn editing_and_cancelling_a_search_preserves_the_omnibox_and_recent_tabs() {
        let (mut runtime, ids) = runtime();
        runtime.update(|state, tx| {
            state.browser.tab_mut(ids[2]).unwrap().title = "Original title".into();
            state.browser.rename_tab(ids[2], "Résumé");
            state.open_omnibox(crate::omnibox::Mode::Current);
            state.omnibox.input.replace_text("unfinished");
            tx.focus("omnibox-input", false);
        });
        runtime.frame(0.0);
        search(&mut runtime);
        press(&mut runtime, Key::Text("rÉsumxé".into()));
        assert!(runtime.presented("tab-search-empty").is_some());
        press(&mut runtime, Key::Enter);
        press(&mut runtime, Key::Left);
        press(&mut runtime, Key::Backspace);
        assert_eq!(runtime.state.tab_search_input.text, "rÉsumé");
        assert_eq!(results(&runtime), [ids[2]]);
        press(&mut runtime, Key::Delete);
        assert_eq!(runtime.state.tab_search_input.text, "rÉsum");
        press(&mut runtime, Key::Escape);
        assert!(runtime.state.tab_switcher.is_none());
        assert_eq!(runtime.state.browser.recent_tabs(), ids);
        assert!(
            runtime
                .state
                .browser
                .tab(ids[2])
                .unwrap()
                .engine
                .deferred_load
        );
        assert_eq!(runtime.state.omnibox.input.text, "unfinished");
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
        search(&mut runtime);
        press(&mut runtime, Key::Text("original".into()));
        assert_eq!(results(&runtime), [ids[2]]);
    }

    #[test]
    fn a_live_search_tracks_titles_and_url_paths_even_with_one_tab() {
        let (mut runtime, ids) = runtime();
        runtime.update(|state, _| {
            state.browser.close_tab(ids[1]);
            state.browser.close_tab(ids[2]);
        });
        search(&mut runtime);
        press(&mut runtime, Key::Text("notes".into()));
        assert!(runtime.presented("tab-search-empty").is_some());
        runtime.update(|state, _| state.browser.rename_tab(ids[0], "Notes"));
        runtime.frame(0.0);
        assert_eq!(results(&runtime), [ids[0]]);
        runtime.update(|state, _| state.browser.rename_tab(ids[0], ""));
        runtime.frame(0.0);
        assert!(runtime.presented("tab-search-empty").is_some());
        runtime.update(|state, _| {
            state
                .browser
                .navigate(ids[0], "first.example/notes")
                .unwrap()
        });
        runtime.frame(0.0);
        press(&mut runtime, Key::Enter);
        assert!(runtime.state.tab_switcher.is_none());
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[0]);
    }

    #[test]
    fn losing_a_search_result_never_switches_to_its_neighbour() {
        for close in [false, true] {
            let (mut runtime, ids) = runtime();
            search(&mut runtime);
            press(&mut runtime, Key::Up);
            assert_eq!(
                runtime.state.tab_switcher.as_ref().unwrap().selected,
                ids[2]
            );
            runtime.update(|state, _| {
                if close {
                    state.browser.close_tab(ids[2]);
                } else {
                    let work = state
                        .browser
                        .create_space("Work", None, None, state.browser.active_profile())
                        .unwrap();
                    assert!(state.browser.move_tab_to_space(ids[2], work));
                }
            });
            runtime.frame(0.0);
            assert_eq!(results(&runtime), &ids[..2]);
            press(&mut runtime, Key::Enter);
            assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[0]);
            press(&mut runtime, Key::Up);
            press(&mut runtime, Key::Enter);
            assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[1]);
        }
    }

    #[test]
    fn search_rechecks_the_match_before_accepting_a_stale_row() {
        let (mut runtime, ids) = runtime();
        runtime.update(|state, _| state.browser.rename_tab(ids[2], "Notes"));
        search(&mut runtime);
        press(&mut runtime, Key::Text("notes".into()));
        runtime.update(|state, tx| {
            state.browser.rename_tab(ids[2], "Calendar");
            commit(state, tx);
        });
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[0]);
    }

    #[test]
    fn the_recorded_search_shortcut_replaces_its_default_in_an_empty_space() {
        let (mut runtime, ids) = runtime();
        runtime.on_key = Some(shortcuts::on_key);
        let event = KeyEvent::from(Key::Function(8));
        runtime.update(|state, _| {
            for id in ids {
                state.browser.close_tab(id);
            }
            state.toggle_recording(Shortcut::SearchTabs);
            assert!(state.record_key(&event, None));
        });
        runtime.frame(0.0);
        runtime.key(search_chord());
        runtime.frame(0.0);
        assert!(runtime.state.tab_switcher.is_none());
        runtime.key(event);
        runtime.frame(0.0);
        press(&mut runtime, Key::Down);
        press(&mut runtime, Key::Enter);
        assert!(runtime.presented("tab-search-empty").is_some());
        press(&mut runtime, Key::Escape);
        assert!(runtime.state.browser.tabs().is_empty());
        runtime.state.reset_shortcut(Shortcut::SearchTabs);
    }

    fn cancel_search_from_palette(runtime: &mut Runtime<AppState>) {
        runtime.update(|state, tx| shortcuts::dispatch(state, Shortcut::CommandPalette, tx));
        runtime.frame(0.0);
        press(runtime, Key::Text("search tabs".into()));
        press(runtime, Key::Enter);
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some(INPUT)));
        press(runtime, Key::Escape);
        assert!(!runtime.state.omnibox.open);
    }

    #[test]
    fn cancelling_a_search_run_from_the_command_palette_returns_to_the_page() {
        let (mut runtime, _) = runtime();
        cancel_search_from_palette(&mut runtime);
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some(VIEWPORT)));
    }

    #[test]
    fn cancelling_tab_search_from_the_inline_palette_restores_the_page() {
        let (mut runtime, _) = runtime();
        runtime.update(|state, _| state.sidebar.collapsed = true);
        runtime.frame(1.0);
        cancel_search_from_palette(&mut runtime);
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some(VIEWPORT)));
    }

    #[test]
    fn cancelling_tab_search_from_the_inline_palette_restores_the_active_split() {
        let (mut runtime, ids) = runtime();
        runtime.update(|state, tx| {
            state.sidebar.collapsed = true;
            state.place_split_tab(ids[2], 1);
            tx.focus(viewport::focus_key(&state.browser), false);
        });
        runtime.frame(1.0);
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some("right-page-viewport")));
        cancel_search_from_palette(&mut runtime);
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some("right-page-viewport")));
    }

    #[test]
    fn cancelling_tab_search_keeps_an_open_inline_omnibox_draft() {
        let (mut runtime, _) = runtime();
        runtime.update(|state, tx| {
            state.sidebar.collapsed = true;
            state.open_omnibox(crate::omnibox::Mode::Current);
            state.omnibox.input.replace_text("draft");
            tx.focus("omnibox-input", false);
        });
        runtime.frame(1.0);
        search(&mut runtime);
        press(&mut runtime, Key::Escape);
        assert!(runtime.state.omnibox.open);
        assert_eq!(runtime.state.omnibox.input.text, "draft");
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
    }

    #[test]
    fn cycling_from_a_search_uses_unfiltered_recent_tabs_and_commits_on_release() {
        let (mut runtime, ids) = runtime();
        search(&mut runtime);
        press(&mut runtime, Key::Text("third".into()));
        cycle(&mut runtime, false);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[0]);
        release(&mut runtime);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[1]);
        assert!(runtime.state.tab_switcher.is_none());
    }

    #[test]
    fn recorded_switcher_uses_its_new_direction_and_modifier() {
        let (mut runtime, ids) = runtime();
        let event = KeyEvent {
            key: Key::Command('j'),
            mods: Mods {
                cmd: true,
                shift: true,
                alt: true,
                ..Mods::default()
            },
        };
        runtime.state.toggle_recording(Shortcut::CycleRecentTab);
        assert!(runtime.state.record_key(&event, None));
        assert!(runtime.state.shortcut_recorder.recording.is_none());
        cycle(&mut runtime, false);
        assert!(runtime.state.tab_switcher.is_none());
        runtime.key(event);
        runtime.frame(0.0);
        runtime.physical_input(PhysicalInput::Modifiers(Mods {
            cmd: true,
            ..Mods::default()
        }));
        assert_eq!(
            runtime.state.tab_switcher.as_ref().unwrap().selected,
            ids[1]
        );
        release(&mut runtime);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[1]);
        runtime.state.reset_shortcut(Shortcut::CycleRecentTab);
        cycle(&mut runtime, false);
        assert!(runtime.state.tab_switcher.is_some());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn shifted_alt_cycles_immediately_on_the_unshifted_layout_key() {
        let (mut runtime, ids) = runtime();
        let event = KeyEvent {
            key: Key::Text("2".into()),
            mods: Mods {
                alt: true,
                shift: true,
                ..Mods::default()
            },
        };
        runtime.state.settings.keybindings.insert(
            "cycle_recent_tab".into(),
            vec![elaris_core::keybindings::Chord::alt('é', true)],
        );
        runtime.key_with(event, elaris_ui::PhysicalKeyCode::Digit2, Some('é'));
        runtime.frame(0.0);
        assert!(runtime.state.tab_switcher.is_none());
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[1]);
    }

    #[test]
    fn keyboard_previews_stable_entries_and_release_commits_mru() {
        let (mut runtime, ids) = runtime();
        assert_eq!(runtime.state.browser.recent_tabs(), ids);
        cycle(&mut runtime, false);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.tab_switcher.as_ref().unwrap().selected,
            ids[1]
        );
        assert!(
            runtime
                .elements()
                .iter()
                .any(|node| node.focused && node.key.as_deref() == Some(PANEL))
        );
        assert_eq!(
            runtime
                .elements()
                .iter()
                .find(|node| node.key.as_deref() == Some(LIST) && !node.exiting)
                .unwrap()
                .rect[2],
            3.0 * STRIDE - GAP
        );
        for _ in 0..16 {
            cycle(&mut runtime, true);
            cycle(&mut runtime, false);
        }
        cycle(&mut runtime, false);
        assert!(
            runtime
                .state
                .browser
                .tab(ids[2])
                .unwrap()
                .engine
                .deferred_load
        );
        assert_eq!(
            runtime.state.tab_switcher.as_ref().unwrap().selected,
            ids[2]
        );
        assert_eq!(runtime.state.browser.recent_tabs(), ids);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[0]);
        assert_eq!(
            runtime
                .state
                .browser
                .tabs()
                .iter()
                .map(Tab::id)
                .collect::<Vec<_>>(),
            [ids[1], ids[0], ids[2]]
        );
        release(&mut runtime);
        assert!(runtime.state.tab_switcher.is_none());
        assert_eq!(
            runtime.state.browser.recent_tabs(),
            [ids[2], ids[0], ids[1]]
        );
        assert!(
            runtime
                .elements()
                .iter()
                .any(|node| node.focused && node.key.as_deref() == Some(VIEWPORT))
        );
        cycle(&mut runtime, false);
        release(&mut runtime);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[0]);
    }

    #[test]
    fn escape_outside_click_and_window_blur_cancel_before_modifier_release() {
        let (mut runtime, ids) = runtime();
        cycle(&mut runtime, true);
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        runtime.frame(0.0);
        release(&mut runtime);
        cycle(&mut runtime, false);
        runtime.frame(1.0);
        runtime.pointer_down(40.0, 90.0);
        runtime.pointer_up(40.0, 90.0);
        runtime.frame(1.0);
        assert!(runtime.state.tab_switcher.is_none());
        release(&mut runtime);
        cycle(&mut runtime, false);
        runtime.update(|state, tx| crate::app::on_window_focus(state, false, tx));
        release(&mut runtime);
        assert!(runtime.state.tab_switcher.is_none());
        assert_eq!(runtime.state.browser.recent_tabs(), ids);
    }

    #[test]
    fn switching_skips_recent_tabs_in_other_spaces_but_keeps_favourites() {
        let (mut runtime, ids) = runtime();
        runtime.update(|state, _| {
            let work = state
                .browser
                .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
                .unwrap();
            state.activate(ids[2]);
            state.activate(ids[0]);
            assert!(state.browser.move_tab_to_space(ids[2], work));
        });
        cycle(&mut runtime, false);
        assert_eq!(
            runtime.state.tab_switcher.as_ref().unwrap().candidates,
            ids[..2]
        );
        release(&mut runtime);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[1]);
    }

    #[test]
    fn moving_the_selected_candidate_to_another_space_cancels_the_switch() {
        let (mut runtime, ids) = runtime();
        cycle(&mut runtime, true);
        runtime.update(|state, tx| {
            let work = state
                .browser
                .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
                .unwrap();
            assert!(state.browser.move_tab_to_space(ids[2], work));
            assert!(reconcile(state, tx));
            assert!(state.tab_switcher.is_none());
        });
        release(&mut runtime);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[0]);
    }

    #[test]
    fn changing_the_active_tab_during_a_cycle_keeps_the_new_focus() {
        let (mut runtime, _) = runtime();
        runtime.update(|state, _| state.settings.address_bar = AddressBarPosition::Toolbar);
        cycle(&mut runtime, false);
        runtime.update(|state, tx| {
            crate::app::new_tab(state, tx);
            assert!(reconcile(state, tx));
        });
        runtime.frame(0.0);
        assert!(runtime.state.tab_switcher.is_none());
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
    }

    #[test]
    fn switcher_reconciles_replaced_members_even_when_tab_count_stays_equal() {
        let (mut runtime, ids) = runtime();
        cycle(&mut runtime, false);
        runtime.update(|state, tx| {
            let revision = state.browser.tab_membership_revision();
            state
                .browser
                .move_tab_to(ids[0], TabSection::Regular, 1)
                .unwrap();
            state.browser.navigate(ids[0], "changed.example").unwrap();
            assert_eq!(state.browser.tab_membership_revision(), revision);
            assert!(!reconcile(state, tx));
            let selected = state.tab_switcher.as_ref().unwrap().selected;
            let count = state.browser.tabs().len();
            state.browser.close_tab(selected);
            state.browser.open_tab("replacement.example").unwrap();
            assert_eq!(state.browser.tabs().len(), count);
            assert!(reconcile(state, tx));
            assert!(state.tab_switcher.is_none());
        });
    }

    #[test]
    fn closing_selected_candidate_cancels_and_compacts_the_next_opening() {
        let (mut runtime, ids) = runtime();
        cycle(&mut runtime, false);
        runtime.update(|state, tx| {
            state
                .browser
                .move_tab_to(ids[1], TabSection::Regular, 0)
                .unwrap();
            state.close(ids[1]);
            assert!(reconcile(state, tx));
        });
        release(&mut runtime);
        assert_eq!(runtime.state.browser.recent_tabs(), [ids[0], ids[2]]);
        cycle(&mut runtime, false);
        runtime.frame(1.0);
        assert_eq!(
            runtime
                .elements()
                .iter()
                .find(|node| node.key.as_deref() == Some(LIST) && !node.exiting)
                .unwrap()
                .rect[2],
            2.0 * STRIDE - GAP
        );
        release(&mut runtime);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[2]);
    }

    #[test]
    fn switching_away_and_back_restores_a_new_tabs_omnibox() {
        let (mut runtime, ids) = runtime();
        runtime.update(|state, _| state.settings.address_bar = AddressBarPosition::Toolbar);
        runtime.poll = Some(crate::app::poll);
        runtime.update(crate::app::new_tab);
        runtime.frame(0.0);
        let blank = runtime.state.browser.active_tab().unwrap().id();
        assert!(runtime.state.omnibox.open);

        cycle(&mut runtime, false);
        release(&mut runtime);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[0]);
        assert!(!runtime.state.omnibox.open);

        cycle(&mut runtime, false);
        release(&mut runtime);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), blank);
        assert!(runtime.state.omnibox.open);
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
    }

    #[test]
    fn omnibox_focus_is_restored_on_cancel_and_closed_on_pointer_commit() {
        let (mut runtime, ids) = runtime();
        runtime.update(|state, tx| {
            state.open_omnibox(crate::omnibox::Mode::Current);
            tx.focus("omnibox-input", false);
        });
        runtime.frame(0.0);
        cycle(&mut runtime, false);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|node| node.focused && node.key.as_deref() == Some(PANEL))
        );
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        runtime.frame(0.0);
        release(&mut runtime);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|node| node.focused && node.key.as_deref() == Some("omnibox-input"))
        );
        cycle(&mut runtime, false);
        runtime.frame(1.0);
        let [x, y, w, h] = runtime
            .elements()
            .iter()
            .find(|node| node.key.as_deref() == Some(&entry_key(ids[1])))
            .unwrap()
            .rect;
        runtime.pointer_down(x + w / 2.0, y + h / 2.0);
        runtime.pointer_up(x + w / 2.0, y + h / 2.0);
        runtime.frame(1.0);
        assert!(!runtime.state.omnibox.open);
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), ids[1]);
    }

    #[test]
    fn selection_glides_then_overflow_scrolls_one_card() {
        let (mut ui, _) = runtime();
        for i in 0..6 {
            ui.state
                .browser
                .open_tab(&format!("tab{i}.example"))
                .unwrap();
        }
        cycle(&mut ui, false);
        ui.frame(1.0);
        let left = |ui: &Runtime<AppState>, key: &str| ui.presented(key).unwrap().0[0];
        let ring = "quick-tab-selection";
        let start = left(&ui, ring);
        cycle(&mut ui, false);
        ui.frame(0.04);
        assert!((start..start + STRIDE).contains(&left(&ui, ring)) && left(&ui, ring) > start);
        ui.frame(1.0);
        let card = entry_key(ui.state.tab_switcher.as_ref().unwrap().selected);
        let x = left(&ui, &card);
        assert!((x - start - STRIDE).abs() < 0.5);
        cycle(&mut ui, false);
        ui.frame(0.04);
        assert!(left(&ui, &card) < x && left(&ui, &card) > x - STRIDE);
        ui.frame(1.0);
        assert!((left(&ui, &card) - start).abs() < 0.5);
    }

    #[test]
    fn reduced_motion_long_list_reveals_the_wrapped_selection() {
        let (mut runtime, _) = runtime();
        runtime.set_system_reduced_motion(true);
        for i in 0..8 {
            runtime
                .state
                .browser
                .open_tab(&format!("tab{i}.example"))
                .unwrap();
        }
        cycle(&mut runtime, true);
        let selected = runtime.state.tab_switcher.as_ref().unwrap().selected;
        let nodes = runtime.elements();
        let list = nodes
            .iter()
            .find(|node| node.key.as_deref() == Some(LIST))
            .unwrap();
        let entry = nodes
            .iter()
            .find(|node| node.key.as_deref() == Some(&entry_key(selected)))
            .unwrap();
        assert_eq!(list.rect[2], 4.0 * STRIDE - GAP);
        assert!(entry.rect[0] >= list.rect[0]);
        assert!(entry.rect[0] + entry.rect[2] <= list.rect[0] + list.rect[2] + 0.01);
        assert!(entry.rect[1] >= list.rect[1]);
        assert!(entry.rect[1] + entry.rect[3] <= list.rect[1] + list.rect[3] + 0.01);
        release(&mut runtime);
        assert!(
            !runtime
                .elements()
                .iter()
                .any(|node| node.key.as_deref() == Some(PANEL))
        );
    }
    #[test]
    fn panel_scales_up_only_on_open_unless_motion_is_reduced() {
        for reduced in [false, true] {
            let (mut runtime, _) = runtime();
            runtime.set_system_reduced_motion(reduced);
            cycle(&mut runtime, false);
            runtime.frame(0.04);
            let scale = runtime.presented_pose(LIST).unwrap().scale();
            if reduced {
                assert_eq!(scale, 1.0);
            } else {
                assert!((0.92..1.0).contains(&scale), "{scale}");
            }
            runtime.frame(1.0);
            assert_eq!(runtime.presented_pose(LIST).unwrap().scale(), 1.0);
            cycle(&mut runtime, false);
            assert_eq!(runtime.presented_pose(LIST).unwrap().scale(), 1.0);
        }
    }

    #[test]
    fn selected_row_changes_without_moving_entries_and_panel_closes_at_once() {
        let (mut runtime, ids) = runtime();
        cycle(&mut runtime, false);
        runtime.frame(0.0);
        let before = runtime.elements();
        let before_selected = runtime.state.tab_switcher.as_ref().unwrap().selected;
        runtime.key(KeyEvent {
            key: Key::Tab,
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        });
        runtime.frame(0.0);
        let after = runtime.elements();
        let find = |nodes: &[elaris_ui::ElementInfo], key: &str| {
            let node = nodes
                .iter()
                .find(|node| node.key.as_deref() == Some(key))
                .unwrap();
            (node.path.clone(), node.rect)
        };
        assert!(
            after
                .iter()
                .all(|node| node.key.as_deref() != Some("quick-tab-highlight"))
        );
        assert_ne!(
            runtime.state.tab_switcher.as_ref().unwrap().selected,
            before_selected
        );
        assert_eq!(
            find(&after, &entry_key(ids[1])),
            find(&before, &entry_key(ids[1]))
        );
        runtime.physical_input(PhysicalInput::Modifiers(Mods::default()));
        runtime.frame(0.0);
        assert!(
            !runtime
                .elements()
                .iter()
                .any(|node| node.key.as_deref() == Some(PANEL))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn glass_respects_reduced_transparency() {
        let (mut glass, _) = runtime();
        glass.state.settings.glass_enabled = true;
        cycle(&mut glass, false);
        glass.frame(1.0);
        let panel = glass
            .elements()
            .iter()
            .find(|node| node.key.as_deref() == Some(PANEL))
            .unwrap()
            .rect;
        assert!(glass.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass && material.rect == panel
        }));

        let (mut opaque, _) = runtime();
        opaque.state.settings.glass_enabled = true;
        opaque.set_system_reduced_transparency(true);
        cycle(&mut opaque, false);
        opaque.frame(1.0);
        let panel = opaque
            .elements()
            .iter()
            .find(|node| node.key.as_deref() == Some(PANEL))
            .unwrap()
            .rect;
        assert!(!opaque.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass && material.rect == panel
        }));
    }
}
