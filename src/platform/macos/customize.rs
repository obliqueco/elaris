// SPDX-License-Identifier: GPL-3.0-only

//! The Customize popover on macOS: a native `NSPopover` beside the sidebar holding Rune's
//! [`customize::panel`]. AppKit draws its arrow and material, animates it in, out and through
//! size changes, and closes it on a click outside.
//!
//! It is one overlay for the app with its own copy of the settings. An edit applies to that copy
//! at once, so the controls never wait on a window, and queues for the window that opened the
//! popover, which saves it and sends its settings back.

use std::cell::{Cell, RefCell};

use elaris_ui::{
    App, Cx, El, NativePopover, OverlayHandle, OverlayInput, OverlayOptions, OverlaySpec,
    PopoverEdge, Side, Tx,
};

use crate::app::AppState;
use crate::ui::customize::{self, Change, Mixer};
use crate::ui::theme;
use elaris_core::settings::Settings;
use elaris_session::spaces::SpaceId;

struct Popover {
    settings: Settings,
    mixer: Mixer,
    showing: u64,
}

#[derive(Clone, Copy)]
struct Edit {
    showing: u64,
    mixer: Mixer,
    grain: Option<(bool, u8)>,
    close: Option<Change>,
}

/// What the overlay was last given, so a poll only sends what changed.
#[derive(Clone, PartialEq)]
struct Shown {
    popover: NativePopover,
    settings: Settings,
    space: SpaceId,
}

struct Host {
    handle: OverlayHandle<Popover>,
    /// The window that opened the popover.
    owner: Option<u64>,
    shown: Option<Shown>,
    /// Counts shows, so a hide reported for an earlier one is ignored.
    showing: u64,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static EDIT: Cell<Option<Edit>> = const { Cell::new(None) };
    /// The show AppKit closed by itself.
    static DISMISSED: Cell<Option<u64>> = const { Cell::new(None) };
}

pub(crate) fn install(app: &mut App<AppState>) {
    let settings = Settings::default();
    let spec = OverlaySpec {
        name: "Elaris customize",
        size: customize::size(),
        edge: elaris_ui::ScreenEdge::Top,
        margin: 0.0,
        align: elaris_ui::Align::Start,
        inset: 0.0,
        interactive: true,
        view,
    }
    .options(OverlayOptions {
        input: OverlayInput::All,
        keys: elaris_ui::KeyPolicy::OnDemand,
        popover: Some(NativePopover::new([0.0; 4])),
        ..OverlayOptions::default()
    })
    .on_key(|popover, event, tx| {
        if event.key != elaris_ui::Key::Enter {
            return false;
        }
        edit(popover, Change::Close, tx);
        true
    });
    let handle = app.overlay(
        spec,
        Popover {
            settings,
            mixer: Mixer::default(),
            showing: 0,
        },
    );
    HOST.replace(Some(Host {
        handle,
        owner: None,
        shown: None,
        showing: 0,
    }));
}

fn view(popover: &Popover, cx: &mut Cx<Popover>) -> El {
    let settings = &popover.settings;
    cx.press_on_return();
    if settings.reduce_motion {
        cx.reduced_motion(true);
    }
    let theme = match popover.mixer.theme.filter(|mix| !mix.noise_only) {
        Some(mix) => theme::for_mix(settings, mix, cx.system_dark()),
        None => theme::for_settings(settings, cx.system_dark()),
    };
    elaris_ui::el()
        .w_full()
        .h_full()
        .fill(if cx.system_reduced_transparency() {
            theme.overlay_panel
        } else {
            theme.overlay_panel.alpha(0.92)
        })
        .child(customize::panel(
            popover.mixer,
            customize::profile_grain(settings),
            &theme,
            theme::CUSTOMIZE_PADDING,
            edit,
        ))
}

#[cfg(test)]
#[test]
fn native_mixer_sends_the_visible_roll_and_escape_to_its_owner() {
    use elaris_ui::{Env, Key, KeyEvent, Runtime};
    let popover = Popover {
        settings: Settings::default(),
        mixer: Mixer::default(),
        showing: 12,
    };
    let mut ui = Runtime::new(popover, view, customize::size(), Env::default());
    ui.frame(0.016);
    let (x, y) = ui.find("customize-noise").unwrap();
    ui.pointer_move(x, y - 18.);
    ui.pointer_down(x, y - 18.);
    ui.frame(0.016);
    let preview = EDIT.take().unwrap();
    assert_eq!(preview.mixer.grain_preview, Some((true, 50)));
    assert_eq!(preview.grain, None);
    ui.pointer_up(x, y - 18.);
    ui.frame(0.016);
    let (x, y) = ui.find("customize-shuffle").unwrap();
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    ui.frame(0.016);
    let edit = EDIT.take().unwrap();
    assert_eq!(edit.showing, 12);
    assert_eq!(edit.grain, Some((true, 50)));
    assert_eq!(edit.mixer, ui.state.mixer);
    assert_eq!(edit.mixer.theme.unwrap().noise, 50);
    ui.key(KeyEvent {
        key: Key::Escape,
        mods: Default::default(),
    });
    ui.frame(0.016);
    assert_eq!(EDIT.take().unwrap().close, Some(Change::Cancel));
}

fn edit(popover: &mut Popover, change: Change, tx: &mut Tx) {
    tx.motion(theme::CUSTOMIZE_SPRING);
    let grain = popover.mixer.apply(change, &popover.settings);
    if let Some((enabled, value)) = grain {
        popover.settings.set_grain_enabled(enabled);
        popover.settings.set_grain(value);
    }
    let previous_grain = EDIT
        .get()
        .filter(|e| e.showing == popover.showing)
        .and_then(|e| e.grain);
    EDIT.set(Some(Edit {
        showing: popover.showing,
        mixer: popover.mixer,
        grain: grain.or(previous_grain),
        close: matches!(change, Change::Cancel | Change::Close).then_some(change),
    }));
    crate::engine::wake_all_windows();
}

/// Makes `window` the popover's owner; a window that had it closes its own on its next poll.
pub(crate) fn claim(window: u64) {
    HOST.with_borrow_mut(|host| {
        if let Some(host) = host
            && host.owner != Some(window)
        {
            host.hide();
            host.owner = Some(window);
        }
    });
}

/// Shows, moves, refreshes or hides the popover for `state`, saving its edits. Returns whether
/// the window's state changed.
pub(crate) fn poll(state: &mut AppState) -> bool {
    let Some((owner, showing)) =
        HOST.with_borrow(|host| host.as_ref().map(|host| (host.owner, host.showing)))
    else {
        return false;
    };
    if owner != Some(state.window_id) {
        // Another window took the popover.
        let was_open = state.customize.is_some();
        state.close_customize();
        return was_open;
    }
    let edit = EDIT
        .take()
        .filter(|e| e.showing == showing && state.customize.is_some());
    if edit.is_some() {
        state.sync_shared_settings();
    }
    let switched = state
        .customize
        .is_some_and(|open| open.space != state.browser.active_space());
    if switched {
        state.close_customize();
    } else if let Some(edit) = edit
        && let Some(open) = &mut state.customize
    {
        open.mixer = edit.mixer;
        if edit.close != Some(Change::Cancel) {
            state.set_space_theme(edit.mixer.theme);
            if let Some((enabled, grain)) = edit.grain {
                state.set_grain_from_dial(enabled, grain);
            }
        }
        if let Some(change) = edit.close {
            state.apply_customize(change);
        }
    }
    let dismissed = DISMISSED.get() == Some(showing);
    if dismissed {
        DISMISSED.set(None);
        state.close_customize();
    }
    HOST.with_borrow_mut(|host| {
        let Some(host) = host else { return };
        if host.owner != owner || host.showing != showing {
            return;
        }
        if dismissed {
            host.owner = None;
            host.shown = None;
            return;
        }
        match state.customize {
            Some(open) => {
                if let Some(anchor) = open.screen_anchor {
                    let edge = match customize::side(state) {
                        Side::Top => PopoverEdge::Top,
                        Side::Bottom => PopoverEdge::Bottom,
                        Side::Left => PopoverEdge::Left,
                        Side::Right => PopoverEdge::Right,
                    };
                    let next = Shown {
                        popover: super::popover(state, anchor).edge(edge),
                        settings: state.drawn_settings(),
                        space: open.space,
                    };
                    host.show(next, open.mixer);
                }
            }
            None => host.hide(),
        }
    });
    edit.is_some() || switched || dismissed
}

impl Host {
    fn show(&mut self, next: Shown, mixer: Mixer) {
        let previous = self.shown.replace(next.clone());
        if previous.as_ref() == Some(&next) {
            return;
        }
        let first = previous.is_none();
        if first {
            self.showing += 1;
        }
        if first || previous.as_ref().is_some_and(|p| p.popover != next.popover) {
            self.handle.set_popover(Some(next.popover));
        }
        if first
            || previous
                .as_ref()
                .is_some_and(|p| p.settings != next.settings || p.space != next.space)
        {
            let settings = next.settings;
            let showing = self.showing;
            let reset = first || previous.as_ref().is_some_and(|p| p.space != next.space);
            self.handle.update(move |popover, tx| {
                AppState::apply_interface_font(tx, &settings.font);
                popover.settings = settings;
                if reset {
                    popover.mixer = mixer;
                    popover.showing = showing;
                    tx.instant();
                } else {
                    tx.animated();
                }
            });
        }
        if first {
            let show = self.showing;
            self.handle.show();
            self.handle.request_keys();
            // Queued with the show, so it waits for that show's hide.
            self.handle.after_hidden(move |_, _| {
                DISMISSED.set(Some(show));
                crate::engine::wake_all_windows();
            });
        }
    }

    fn hide(&mut self) {
        if self.shown.take().is_some() {
            self.showing += 1;
            self.owner = None;
            self.handle.hide();
        }
    }
}
