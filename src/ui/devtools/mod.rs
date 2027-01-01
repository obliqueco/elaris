// SPDX-License-Identifier: GPL-3.0-only

mod console;
mod dom;
mod elements;
mod navigator;
mod network;
mod picker;
pub(super) mod responsive;
mod sources;
mod styles;
#[cfg(test)]
mod tests;
mod toolbar;

pub(in crate::ui) use picker::{highlight, picker};

use crate::app::AppState;
use crate::browser::devtools::{Panel, State};
use crate::tab::{Tab, TabId};
use crate::ui::components::controls::keyboard_reachable;
use crate::ui::components::menu::Menu;
use crate::ui::components::rule::hairline;
use crate::ui::theme::Theme;
use crate::ui::{icons, viewport};
use elaris::engine_api::devtools::Command;
use elaris_ui::tok::{space, type_};
use elaris_ui::{Anim, Cursor, Cx, El, Phase, ScrollSpec, Spring, Transition, col, el, row, text};
use elaris_ui_kit::TextInput;
use std::rc::Rc;

#[derive(Clone)]
struct Rows {
    len: usize,
    indices: Option<Rc<[usize]>>,
}

impl Rows {
    fn new(len: usize, filtered: bool, matches: impl Fn(usize) -> bool) -> Self {
        if !filtered {
            return Self { len, indices: None };
        }
        let indices: Rc<[usize]> = (0..len).filter(|&i| matches(i)).collect();
        Self {
            len: indices.len(),
            indices: Some(indices),
        }
    }

    fn index(&self, i: usize) -> usize {
        self.indices.as_ref().map_or(i, |indices| indices[i])
    }
}

fn update_tools(id: TabId, action: impl Fn(&mut State) + 'static) -> impl Fn(&mut AppState) {
    move |s| {
        if let Some(t) = s.browser.devtools_mut(id) {
            action(t);
        }
    }
}

fn inspector(state: &AppState, id: TabId) -> &State {
    state
        .browser
        .tab(id)
        .and_then(|tab| tab.devtools.as_deref())
        .expect("mounted inspector")
}

fn run(state: &mut AppState, id: TabId, action: impl FnOnce(&mut State) -> Option<Command>) {
    if let Some(command) = state.browser.devtools_mut(id).and_then(action) {
        state.browser.inspect(id, command);
    }
}

fn scroll(key: &'static str) -> El {
    col()
        .key(key)
        .w_full()
        .h(0.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
}

fn button(label: &str, theme: &Theme, active: bool) -> El {
    keyboard_reachable(row())
        .label(label)
        .px(space::S2)
        .h(26.0)
        .center()
        .radius(6.0)
        .hover(theme.hover)
        .press(theme.press)
        .press_motion(Anim::INSTANT, Anim::INSTANT)
        .child(text(label).font(type_::LABEL).color(if active {
            theme.accent
        } else {
            theme.text_muted
        }))
}

pub(crate) fn toggle(state: &mut AppState, id: TabId) {
    if state
        .browser
        .active_tab()
        .is_some_and(|tab| tab.id() == id && tab.devtools.is_some())
    {
        state
            .open_dropdown
            .take_if(|key| matches!(*key, toolbar::MENU | responsive::DEVICES | responsive::ZOOM));
    }
    state.browser.toggle_devtools(id, false);
}

fn dropdown(id: TabId, key: &'static str, trigger: El, state: &AppState) -> Menu {
    Menu::new(key)
        .trigger(trigger.on_press(move |s: &mut AppState| {
            if s.browser.devtools_mut(id).is_some() {
                s.open_keyed_dropdown(key);
            }
        }))
        .open(state.open_dropdown == Some(key))
        .on_close(move |s| {
            if s.browser.devtools_mut(id).is_some() {
                s.open_dropdown = None;
            }
        })
}

fn filter(id: TabId, state: &State, theme: &Theme, label: &'static str) -> El {
    TextInput::new(&state.filter)
        .width(None)
        .height(25.0)
        .leading_icon(&icons::SEARCH)
        .label(label)
        .placeholder(label)
        .try_on_edit(move |s: &mut AppState| Some(&mut s.browser.devtools_mut(id)?.filter))
        .build(&theme.kit(theme.overlay_panel))
        .key("devtools-filter")
        .min_w(0.0)
        .grow(1.0)
}

fn switch(state: &mut AppState, id: TabId, index: usize) {
    let Some(tools) = state.browser.devtools_mut(id) else {
        return;
    };
    let panel = match index {
        1 => Panel::Console,
        2 => Panel::Sources,
        3 => Panel::Network,
        _ => Panel::Elements,
    };
    if tools.panel == panel {
        return;
    }
    tools.panel = panel;
    tools.picking = false;
    tools.hover = 0;
    tools.filter = Default::default();
    let subscription = tools.watch_elements(true);
    state.browser.inspect(id, Command::Clear);
    if let Some(command) = subscription {
        state.browser.inspect(id, command);
    }
    if panel == Panel::Sources {
        state.browser.inspect(id, Command::Sources);
    }
}

pub(super) const MIN_WIDTH: f32 = 304.0;

/// The width beside the tab strip and the part the docks can share. Reserve space
/// even with Find closed so opening it never resizes the page.
pub(super) fn panel_space(state: &AppState) -> (f32, f32) {
    let sidebar = if state.horizontal_tabs() || state.sidebar.collapsed {
        0.0
    } else {
        state.sidebar.width
    };
    let available = super::window::size(state)[0] - sidebar;
    let insets = if sidebar == 0.0 { 2.0 } else { 1.0 } * state.page_inset();
    let page = if state.browser.displayed_split().is_some() {
        2.0 * super::find::MIN_WIDTH + crate::browser::split::DIVIDER
    } else {
        super::find::MIN_WIDTH
    };
    (available, (available - insets - page).max(0.0))
}

fn width(state: &AppState, tab: &Tab) -> (f32, f32) {
    let Some(tools) = tab.devtools.as_deref() else {
        return (0.0, MIN_WIDTH);
    };
    let (available, budget) = panel_space(state);
    let extension = super::extension_sidebar::panel_width(state);
    let mut limit = available * 0.72;
    if tab.responsive().is_some() {
        limit = limit.min(available - 320.0 - 2.0 * state.page_inset());
    }
    let limit = limit.max(MIN_WIDTH).min((budget - extension).max(0.0));
    (tools.width.max(MIN_WIDTH).min(limit), limit)
}

pub(in crate::ui) fn panel_width(state: &AppState) -> f32 {
    state
        .browser
        .active_tab()
        .map_or(0.0, |tab| width(state, tab).0)
}

pub(super) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    overlays: &mut Vec<El>,
) -> Option<El> {
    let tab = state.browser.active_tab()?;
    let t = tab.devtools.as_deref()?;
    let id = tab.id();
    let (width, limit) = width(state, tab);
    let handle = el()
        .key("devtools-resize")
        .absolute(-5.0, 0.0)
        .w(10.0)
        .h_full()
        .cursor(Cursor::ResizeColumn)
        .label("Resize developer tools")
        .on_drag(move |s: &mut AppState, drag, tx| {
            let Some(t) = s.browser.devtools_mut(id) else {
                return;
            };
            tx.instant();
            match drag.phase {
                Phase::Down => drag.data = width,
                Phase::Move | Phase::Up => {
                    let target = if drag.cancelled() {
                        drag.data
                    } else {
                        drag.data - drag.dx
                    };
                    if limit > MIN_WIDTH {
                        t.width = target.clamp(MIN_WIDTH, limit);
                    }
                }
            }
        });
    let inset = state.page_inset();
    let right = state.sidebar_on_right() && !state.sidebar.collapsed;
    let body = match t.panel {
        Panel::Elements => elements::view(id, t, theme),
        Panel::Console => console::view(id, t, theme),
        Panel::Sources => sources::view(id, t, theme, width),
        Panel::Network => network::view(id, t, theme, width - inset),
    };
    let panel = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(theme.overlay_panel)
        .border(1.0, theme.overlay_border)
        .radius(state.page_radius())
        .continuous_corners()
        .clip_rounded(state.page_radius())
        .child(toolbar::header(
            cx,
            id,
            state,
            theme,
            width - inset,
            overlays,
        ))
        .child(hairline(theme.separator))
        .children(t.error.as_ref().map(|message| {
            text(message)
                .font(type_::LABEL)
                .color(theme.danger)
                .padding(space::S2)
        }))
        .child(body);
    Some(
        col()
            .key("devtools")
            .transition(Transition::none())
            .instant_changes()
            .motion(Spring::NONE)
            .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
            .role("group")
            .label("Developer tools")
            .w(width)
            .h_full()
            .pt(viewport::top_inset(state))
            .pb(inset)
            .pl(if right { inset } else { 0.0 })
            .pr(if right { 0.0 } else { inset })
            .child(panel)
            .child(handle),
    )
}
