// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;

use elaris_ui::{
    App, Cx, El, NativePopover, OverlayHandle, OverlayInput, OverlayOptions, OverlaySpec,
    PopoverEdge, el,
};

use super::Appearance;
use crate::app::AppState;
use crate::ui::spaces::icon_picker;

#[derive(Clone, Copy, PartialEq)]
struct Owner {
    window: u64,
    generation: u64,
}

struct Picker {
    owner: Owner,
    appearance: Appearance,
    selected: Option<String>,
}

enum Answer {
    Pick(Option<&'static str>),
    Dismiss,
}

struct Host {
    handle: OverlayHandle<Option<Picker>>,
    owner: Option<Owner>,
    shown: bool,
    answer: Option<Answer>,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

pub(crate) fn install(app: &mut App<AppState>) {
    let spec = OverlaySpec::new("Space Icon", icon_picker::size(), view).options(OverlayOptions {
        input: OverlayInput::All,
        popover: Some(NativePopover::new([0.0; 4])),
        ..OverlayOptions::default()
    });
    HOST.replace(Some(Host {
        handle: app.overlay(spec, None),
        owner: None,
        shown: false,
        answer: None,
    }));
}

pub(crate) fn installed() -> bool {
    HOST.with_borrow(Option::is_some)
}

fn view(picker: &Option<Picker>, cx: &mut Cx<Option<Picker>>) -> El {
    let Some(picker) = picker else { return el() };
    let owner = picker.owner;
    el().w_full()
        .h_full()
        .padding(icon_picker::INSET)
        .role("dialog")
        .label("Space icon")
        .on_escape(move |_: &mut Option<Picker>, _| answer(owner, Answer::Dismiss))
        .child(icon_picker::panel(
            picker.selected.as_deref(),
            &picker.appearance.palette(cx.system_dark()),
            icon_picker::Grid::Still,
            move |_: &mut Option<Picker>, choice, _| answer(owner, Answer::Pick(choice)),
        ))
}

fn answer(owner: Owner, answer: Answer) {
    HOST.with_borrow_mut(|host| {
        if let Some(host) = host
            && host.owner == Some(owner)
            && host.answer.is_none()
        {
            host.answer = Some(answer);
            crate::engine::wake_all_windows();
        }
    });
}

pub(crate) fn claim(window: u64, generation: u64) -> bool {
    HOST.with_borrow_mut(|host| {
        let Some(host) = host else { return false };
        if host.shown {
            host.handle.hide();
        }
        host.owner = Some(Owner { window, generation });
        host.shown = false;
        host.answer = None;
        true
    })
}

pub(crate) fn anchor(size: f32) -> El {
    el().key("space-icon-anchor")
        .absolute(0.0, 0.0)
        .size(size, size)
        .a11y_hidden()
        .on_screen_layout(|state: &mut AppState, rect| {
            HOST.with_borrow_mut(|host| {
                let Some(host) = host else { return };
                let Some(owner) = host.owner.filter(|o| o.window == state.window_id) else {
                    return;
                };
                let Some(editor) = &state.spaces_ui.editor else {
                    return;
                };
                host.handle
                    .set_popover(Some(super::popover(state, rect).edge(PopoverEdge::Bottom)));
                if host.shown {
                    return;
                }
                host.shown = true;
                let picker = Picker {
                    owner,
                    appearance: Appearance::from_window(state),
                    selected: editor.icon.clone(),
                };
                host.handle.update(move |state, tx| {
                    tx.focus(icon_picker::key(picker.selected.as_deref()), false);
                    *state = Some(picker);
                });
                host.handle.show();
                host.handle
                    .after_hidden(move |_, _| answer(owner, Answer::Dismiss));
            });
        })
}

pub(crate) fn poll(state: &mut AppState) -> bool {
    HOST.with_borrow_mut(|host| {
        let Some(host) = host else { return false };
        let open = state.open_dropdown == Some(AppState::SPACE_ICON_PICKER);
        let Some(owner) = host.owner.filter(|o| o.window == state.window_id) else {
            if open {
                state.open_dropdown = None;
            }
            return open;
        };
        if open && host.answer.is_none() {
            return false;
        }
        host.owner = None;
        if host.shown {
            host.handle.hide();
            host.shown = false;
        }
        if state.finish_keyed_dropdown(AppState::SPACE_ICON_PICKER, owner.generation)
            && let Some(Answer::Pick(icon)) = host.answer.take()
        {
            state.pick_space_icon(icon);
        }
        true
    })
}
