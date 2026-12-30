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
use objc2_05::rc::Weak;
use objc2_app_kit_02::{NSApplication, NSView};
use objc2_foundation_02::MainThreadMarker;

use crate::app::AppState;
use crate::ui::customize::{self, Change, ColorInput, Mixer};
use crate::ui::theme;
use elaris_core::settings::Settings;
use elaris_session::spaces::SpaceId;

struct Popover {
    settings: Settings,
    mixer: Mixer,
    color_input: ColorInput,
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
    view: Option<Weak<NSView>>,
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
    .on_created(|created| {
        let (Some(main), Some(number)) = (MainThreadMarker::new(), created.window_number) else {
            return;
        };
        let app = NSApplication::sharedApplication(main);
        // SAFETY: Rune just created this panel on the main thread. Its view moves to the
        // NSPopover's own window on show, so the panel number cannot tell us who has the keys.
        let panel = unsafe { app.windowWithWindowNumber(number as isize) };
        let view = panel.and_then(|panel| panel.contentView());
        HOST.with_borrow_mut(|host| {
            if let Some(host) = host {
                host.view = view.as_ref().map(Weak::from_retained);
            }
        });
    })
    .on_key(key);
    let handle = app.overlay(
        spec,
        Popover {
            settings,
            mixer: Mixer::default(),
            color_input: ColorInput::default(),
            showing: 0,
        },
    );
    HOST.replace(Some(Host {
        handle,
        view: None,
        owner: None,
        shown: None,
        showing: 0,
    }));
}

fn key(popover: &mut Popover, event: &elaris_ui::KeyEvent, tx: &mut Tx) -> bool {
    if event.key != elaris_ui::Key::Enter || popover.color_input.draft.focused {
        return false;
    }
    edit(popover, Change::Close, tx);
    true
}

pub(super) fn menu_key(event: elaris_ui::KeyEvent) -> bool {
    HOST.with_borrow(|host| {
        let Some(host) = host.as_ref().filter(|host| host.owns_keys()) else {
            return false;
        };
        host.handle.update(deliver_key(host.showing, event));
        true
    })
}

fn deliver_key(showing: u64, event: elaris_ui::KeyEvent) -> impl FnOnce(&mut Popover, &mut Tx) {
    move |popover, tx| {
        if popover.showing == showing
            && popover.color_input.draft.focused
            && HOST.with_borrow(|host| {
                host.as_ref()
                    .is_some_and(|host| host.showing == showing && host.owns_keys())
            })
        {
            tx.send_key(event);
        }
    }
}

fn view(popover: &Popover, cx: &mut Cx<Popover>) -> El {
    let settings = &popover.settings;
    theme::follow_system_contrast(cx.system_increased_contrast());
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
        .fill(
            if cx.system_reduced_transparency() || cx.system_increased_contrast() {
                theme.overlay_panel
            } else {
                theme.menu_glass(theme.overlay_panel)
            },
        )
        .child(customize::panel(
            popover.mixer,
            &popover.color_input,
            |popover: &mut Popover| &mut popover.color_input,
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
        color_input: ColorInput::default(),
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

#[cfg(test)]
#[test]
fn native_colour_entry_applies_to_the_owner_and_escape_restores_the_opening_mix() {
    use elaris_ui::{Env, Key, KeyEvent, Runtime};

    let mut app = App::new(crate::app_spec(AppState::new_window, false));
    install(&mut app);
    let mut owner = AppState::new(None);
    for (input, cancel) in [("#800000", false), ("rgb(255,0,0)", true)] {
        owner.open_customize();
        owner.customize.as_mut().unwrap().screen_anchor = Some([0., 0., 1., 1.]);
        poll(&mut owner);
        let showing = HOST.with_borrow(|host| host.as_ref().unwrap().showing);
        let popover = Popover {
            settings: owner.drawn_settings(),
            mixer: owner.customize.unwrap().mixer,
            color_input: ColorInput::default(),
            showing,
        };
        let mut ui = Runtime::new(popover, view, customize::size(), Env::default());
        ui.on_key = Some(key);
        let clipboard = elaris_ui::clipboard::memory();
        clipboard.set_text(input);
        ui.use_clipboard(&clipboard);
        ui.frame(0.016);
        ui.update(|_, tx| tx.focus("customize-color-input", true));
        ui.frame(0.016);
        let original = owner.space_theme();
        let command = |ui: &mut Runtime<Popover>, key, shift| {
            let event = KeyEvent {
                key: Key::Command(key),
                mods: elaris_ui::Mods {
                    cmd: true,
                    logo: true,
                    shift,
                    ..Default::default()
                },
            };
            ui.update(deliver_key(showing, event));
            for _ in 0..3 {
                ui.frame(0.016);
            }
        };
        command(&mut ui, 'v', false);
        assert!(poll(&mut owner));
        assert_ne!(owner.space_theme(), original);
        command(&mut ui, 'z', false);
        assert!(poll(&mut owner));
        assert_eq!(owner.space_theme(), original);
        command(&mut ui, 'z', true);
        assert_eq!(ui.state.color_input.draft.text, input);
        ui.key(KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        ui.frame(0.016);
        assert!(!ui.state.color_input.draft.focused);
        assert!(poll(&mut owner));
        assert!(owner.customize.is_some());
        assert_eq!(owner.space_theme(), ui.state.mixer.theme);
        if cancel {
            assert_eq!(
                owner.space_theme().unwrap().colors[0].rgb,
                Some([255, 0, 0])
            );
            ui.update(|_, tx| tx.focus("customize-color-input", true));
            ui.frame(0.016);
            ui.key(KeyEvent {
                key: Key::Escape,
                mods: Default::default(),
            });
            ui.frame(0.016);
        } else {
            DISMISSED.set(Some(showing));
        }
        assert!(poll(&mut owner));
        assert!(owner.customize.is_none());
        assert_eq!(
            owner.space_theme().unwrap().colors[0].rgb,
            Some([128, 0, 0])
        );
    }
    HOST.replace(None);
}

#[cfg(test)]
#[test]
fn menu_edits_recheck_the_focused_draft_and_show_before_delivery() {
    use elaris_ui::{Env, Key, KeyEvent, Runtime};

    let mut app = App::new(crate::app_spec(AppState::new_window, false));
    install(&mut app);
    let mut owner = AppState::new(None);
    let show = |owner: &mut AppState| {
        owner.open_customize();
        owner.customize.as_mut().unwrap().screen_anchor = Some([0., 0., 1., 1.]);
        poll(owner);
        HOST.with_borrow(|host| host.as_ref().unwrap().showing)
    };
    let showing = show(&mut owner);
    let popover = Popover {
        settings: owner.drawn_settings(),
        mixer: owner.customize.unwrap().mixer,
        color_input: ColorInput::default(),
        showing,
    };
    let mut ui = Runtime::new(popover, view, customize::size(), Env::default());
    let clipboard = elaris_ui::clipboard::memory();
    clipboard.set_text("#FF8000");
    ui.use_clipboard(&clipboard);
    ui.frame(0.016);
    let event = |key| KeyEvent {
        key: Key::Command(key),
        mods: elaris_ui::Mods {
            cmd: true,
            logo: true,
            ..Default::default()
        },
    };
    let send = |ui: &mut Runtime<Popover>, key| {
        ui.update(deliver_key(showing, event(key)));
        for _ in 0..3 {
            ui.frame(0.016);
        }
    };
    send(&mut ui, 'v');
    assert!(ui.state.color_input.draft.text.is_empty());
    assert!(ui.state.mixer.theme.is_none());
    ui.update(|_, tx| tx.focus("customize-color-input", true));
    ui.frame(0.016);
    super::menu::set_active_window(owner.window_id, true);
    send(&mut ui, 'v');
    assert!(ui.state.mixer.theme.is_none());
    super::menu::set_active_window(owner.window_id, false);
    send(&mut ui, 'v');
    assert_eq!(
        ui.state.mixer.theme.unwrap().colors[0].rgb,
        Some([255, 128, 0])
    );
    send(&mut ui, 'a');
    assert_eq!(ui.state.color_input.draft.selected(), "#FF8000");
    clipboard.set_text("fixture");
    send(&mut ui, 'c');
    assert_eq!(clipboard.content().unwrap().text(), "#FF8000");
    send(&mut ui, 'x');
    assert!(ui.state.color_input.draft.text.is_empty());
    DISMISSED.set(Some(showing));
    assert!(!menu_key(event('v')));
    send(&mut ui, 'v');
    assert!(ui.state.color_input.draft.text.is_empty());
    poll(&mut owner);
    let reopened = show(&mut owner);
    assert_ne!(showing, reopened);
    send(&mut ui, 'v');
    assert!(ui.state.color_input.draft.text.is_empty());
    ui.state.showing = reopened;
    send(&mut ui, 'v');
    assert!(ui.state.color_input.draft.text.is_empty());
    HOST.with_borrow_mut(|host| host.as_mut().unwrap().view = Some(Weak::default()));
    assert!(!menu_key(event('v')));
    HOST.replace(None);
}

#[cfg(test)]
#[test]
fn a_pending_popover_edit_cannot_overwrite_a_new_catalog_colour() {
    let root = tempfile::tempdir().unwrap();
    let _profiles =
        crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
    let mut app = App::new(crate::app_spec(AppState::new_window, false));
    install(&mut app);
    let mut owner = AppState::new(None);
    let space = owner.browser.active_space();
    owner.browser.rename_space(space, "Home");
    owner.persist_session_if_changed();
    let mut other = AppState::new_window();
    for (change, rgb) in [
        (Change::Select(1), [128, 0, 0]),
        (Change::Exact([1, 2, 3]), [255, 0, 0]),
    ] {
        owner.open_customize();
        owner.customize.as_mut().unwrap().screen_anchor = Some([0., 0., 1., 1.]);
        poll(&mut owner);
        let mut popover = Popover {
            settings: owner.drawn_settings(),
            mixer: owner.customize.unwrap().mixer,
            color_input: ColorInput::default(),
            showing: HOST.with_borrow(|host| host.as_ref().unwrap().showing),
        };
        let mut updated = Mixer::new(other.space_theme());
        updated.apply(Change::Exact(rgb), &other.settings);
        let mix = updated.theme.unwrap();
        other.set_space_theme(Some(mix));
        other.persist_session_if_changed();
        if matches!(change, Change::Select(_)) {
            assert!(owner.sync_shared_settings());
        }
        edit(&mut popover, change, &mut Tx::default());
        poll(&mut owner);
        assert_eq!(owner.space_theme(), Some(mix));
        assert!(owner.customize.is_none());
        assert!(HOST.with_borrow(|host| host.as_ref().unwrap().shown.is_none()));
        assert!(EDIT.get().is_none());
    }
    HOST.replace(None);
    for window in [owner, other] {
        crate::app::unregister_window(window.window_id);
    }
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
    HOST.with_borrow_mut(|host| {
        let Some(host) = host else { return false };
        let window = state.window_id;
        if host.owner != Some(window) {
            // Another window took the popover.
            let was_open = state.customize.is_some();
            state.close_customize();
            return was_open;
        }
        if state
            .customize
            .is_some_and(|open| open.space != state.browser.active_space())
        {
            state.close_customize();
            host.hide();
            return true;
        }
        let edit = EDIT.take().filter(|e| e.showing == host.showing);
        let mut edited = edit.is_some() && state.sync_space_catalog();
        if let Some(edit) = edit
            && let Some(open) = &mut state.customize
        {
            let previous = open.mixer.theme;
            open.mixer = edit.mixer;
            if edit.close != Some(Change::Cancel) {
                if edit.mixer.theme != previous {
                    state.set_space_theme(edit.mixer.theme);
                }
                if let Some((enabled, grain)) = edit.grain {
                    state.sync_shared_settings();
                    state.set_grain_from_dial(enabled, grain);
                }
            }
            if let Some(change) = edit.close {
                state.apply_customize(change);
            }
            edited = true;
        }
        if DISMISSED.get().is_some_and(|show| show == host.showing) {
            DISMISSED.set(None);
            host.owner = None;
            host.shown = None;
            state.close_customize();
            return true;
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
        edited
    })
}

impl Host {
    fn owns_keys(&self) -> bool {
        let Some(owner) = self.owner else {
            return false;
        };
        let active = super::menu::active_window();
        if self.shown.is_none()
            || DISMISSED.get() == Some(self.showing)
            || active.is_some_and(|window| window != owner)
        {
            return false;
        }
        match &self.view {
            Some(view) => view
                .load()
                .and_then(|view| view.window())
                .is_some_and(|window| window.isKeyWindow()),
            None => active.is_none(),
        }
    }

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
                    popover.color_input = ColorInput::default();
                    popover.showing = showing;
                    tx.blur();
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
