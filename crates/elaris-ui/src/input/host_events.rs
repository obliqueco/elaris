//! Shared event translation used by desktop windows (`window::host`) and window-backed overlays
//! (`overlay`), so input units, modifiers, gestures, IME and keyboard routing stay identical across
//! hosts. The `*_core` functions operate on plain Rune values so unit tests run without a window.

use std::ops::Range;

use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, Ime as WIme, MouseScrollDelta, TouchPhase};
use winit::keyboard::{ModifiersState, PhysicalKey};
use winit::window::Window;

use crate::edit::Ime;
use crate::runtime::{AppDriver, RuntimeCore, Unhandled};
use crate::window::{consumed_mods, key_base, map_key_event, map_mods, platform_text};

mod wheel;
#[allow(unused_imports)]
pub(crate) use wheel::*;

/// Host-neutral key input over plain Rune types.
pub(crate) struct KeyInput {
    pub physical: Option<crate::PhysicalKeyCode>,
    pub logical: Option<crate::KeyEvent>,
    pub base: Option<char>,
    pub mods: crate::Mods,
    pub pressed: bool,
    pub repeat: bool,
    pub unhandled: Option<Unhandled>,
    /// The platform text for the key (`PhysicalInput::Key::text`).
    pub text: Option<String>,
    /// The modifiers the platform spent producing `text`.
    pub consumed_mods: crate::Mods,
}

/// Host-neutral wheel input in window points (before dividing by `rt.zoom()`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WheelInput {
    pub dx: f32,
    pub dy: f32,
    /// Vertical wheel ticks (notches) for line-delta wheels, independent of OS scroll-lines
    /// scaling; `None` for pixel-precise deltas or Shift-turned horizontal wheels.
    pub ticks: Option<f32>,
    pub mods: crate::Mods,
    pub phase: crate::GesturePhase,
    pub precise: bool,
    pub notch: bool,
    /// Whether Ctrl+wheel tries `pinch_wheel` before scrolling.
    pub pinch: bool,
}

/// How [`wheel_core`] handled a wheel input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WheelOutcome {
    /// Delivered to an `on_magnify` handler via Ctrl+wheel pinch.
    Pinched,
    /// Delivered as a `WheelEvent` (or pointer-less phase boundary notification).
    Scrolled,
    /// No pointer and no pointer-less phase boundary to report.
    Ignored,
}

/// Maps a winit touch/gesture phase to Rune's `GesturePhase`.
pub(crate) fn gesture_phase(phase: TouchPhase) -> crate::GesturePhase {
    match phase {
        TouchPhase::Started => crate::GesturePhase::Began,
        TouchPhase::Moved => crate::GesturePhase::Moved,
        TouchPhase::Ended | TouchPhase::Cancelled => crate::GesturePhase::Ended,
    }
}

/// Returns `(drop, dirty)` for a legacy mouse event: drops it while a finger is active or when
/// Windows promoted it from touch/pen (`MI_WP_SIGNATURE`). Pen promotion leaves touch mode when
/// `switch_on_pen` is true without double-firing the mouse event.
pub(crate) fn drop_touch_promoted_mouse(rt: &mut RuntimeCore, switch_on_pen: bool) -> (bool, bool) {
    if rt.touching() { return (true, false); }
    #[cfg(target_os = "windows")]
    match crate::platform::win32::touch_input::current_promoted_source() {
        crate::platform::win32::touch_input::PromotedSource::Mouse => (false, false),
        crate::platform::win32::touch_input::PromotedSource::Touch => (true, false),
        crate::platform::win32::touch_input::PromotedSource::Pen => {
            (true, switch_on_pen && rt.sync_primary_pointer(crate::runtime::PrimaryPointer::Hover))
        }
    }
    #[cfg(not(target_os = "windows"))] { let _ = switch_on_pen; (false, false) }
}

/// Builds a `ModifiersState` from individual shift/ctrl/alt/meta flags.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
pub(crate) fn modifiers_from_flags(shift: bool, ctrl: bool, alt: bool, meta: bool) -> ModifiersState {
    let mut state = ModifiersState::empty();
    if shift { state |= ModifiersState::SHIFT; }
    if ctrl { state |= ModifiersState::CONTROL; }
    if alt { state |= ModifiersState::ALT; }
    if meta { state |= ModifiersState::SUPER; }
    state
}

/// Extracts extended lock and modifier flags (`CapsLock`, `NumLock`, `ScrollLock`, `AltGraph`,
/// `Hyper`, and XKB `Meta`) from a winit `ModifiersState`.
pub(crate) fn map_key_modifier_state(m: ModifiersState) -> crate::KeyModifierState {
    crate::KeyModifierState::default()
        .with_caps_lock(m.caps_lock())
        .with_num_lock(m.num_lock())
        .with_scroll_lock(m.scroll_lock())
        .with_alt_graph(m.alt_graph())
        .with_hyper(m.hyper_key())
        .with_xkb_meta(m.xkb_meta_key())
}

/// Layout-level logical modifier override for a winit `KeyEvent`, checked ahead of the physical
/// key code in `ModifierKeys` so AltGr, Hyper, and dedicated XKB Meta keys report their logical
/// modifier instead of the underlying physical key (such as `AltRight`, `CapsLock`, or
/// `SuperLeft`). When `Meta` only appears as a shifted level on an `Alt` key (e.g. XKB's
/// default `[ Alt_L, Meta_L ]`), `key_without_modifiers` is `NamedKey::Alt` and this returns
/// `None` so `Shift+Alt` still pairs cleanly as `AltLeft`/`AltRight`.
pub(crate) fn logical_modifier_from_winit(
    key: &winit::keyboard::Key,
    location: winit::keyboard::KeyLocation,
    key_without_modifiers: Option<&winit::keyboard::Key>,
) -> Option<crate::Modifier> {
    use winit::keyboard::{Key as WKey, KeyLocation, NamedKey};
    match key {
        WKey::Named(NamedKey::AltGraph) => Some(crate::Modifier::AltGraph),
        WKey::Named(NamedKey::Hyper) => Some(match location {
            KeyLocation::Right => crate::Modifier::HyperRight,
            _ => crate::Modifier::HyperLeft,
        }),
        WKey::Named(NamedKey::Meta) => {
            if matches!(key_without_modifiers, Some(WKey::Named(NamedKey::Alt))) {
                return None;
            }
            Some(match location {
                KeyLocation::Right => crate::Modifier::MetaRight,
                _ => crate::Modifier::MetaLeft,
            })
        }
        _ => None,
    }
}

/// Notifies the runtime of the current modifier state; returns whether a redraw is needed.
pub(crate) fn modifiers_core(
    rt: &mut RuntimeCore,
    app: &mut dyn AppDriver,
    mods: crate::Mods,
) -> bool {
    rt.physical_observation(app, crate::PhysicalInput::Modifiers(mods))
}

/// Updates tracked modifiers and notifies the runtime; returns whether a redraw is needed.
pub(crate) fn modifiers(
    rt: &mut RuntimeCore,
    app: &mut dyn AppDriver,
    mods: &mut ModifiersState,
    next: ModifiersState,
) -> bool {
    *mods = next;
    rt.set_key_modifier_state(map_key_modifier_state(next));
    modifiers_core(rt, app, map_mods(*mods))
}

/// Translates a host-neutral key input into runtime physical/logical key calls. Returns whether a
/// redraw is needed.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn keyboard_core(
    rt: &mut RuntimeCore,
    app: &mut dyn AppDriver,
    input: KeyInput,
) -> bool {
    keyboard_core_with_modifier(rt, app, input, None)
}

/// [`keyboard_core`] with a layout-level logical modifier override (such as
/// [`Modifier::AltGraph`](crate::Modifier::AltGraph)).
pub(crate) fn keyboard_core_with_modifier(
    rt: &mut RuntimeCore,
    app: &mut dyn AppDriver,
    input: KeyInput,
    logical_modifier: Option<crate::Modifier>,
) -> bool {
    let logical = input.logical.filter(|ev| rt.media_keys() || !matches!(ev.key, crate::Key::Media(_)));
    if let Some(key) = input.physical {
        rt.physical_then_with_modifier(
            app,
            crate::PhysicalInput::Key {
                key,
                mods: input.mods,
                pressed: input.pressed,
                repeat: input.repeat,
                text: input.text,
                consumed_mods: input.consumed_mods,
            },
            logical,
            input.base,
            input.unhandled,
            logical_modifier,
        )
    } else if let Some(ev) = logical {
        if !input.pressed {
            rt.key_up(app, ev)
        } else {
            if input.repeat {
                rt.repeat_key(ev);
            } else {
                rt.key(ev);
            }
            true
        }
    } else {
        false
    }
}

/// Translates a non-synthetic winit `KeyboardInput` into runtime physical/logical key calls.
/// Returns whether a redraw is needed.
pub(crate) fn keyboard(
    rt: &mut RuntimeCore,
    app: &mut dyn AppDriver,
    event: &winit::event::KeyEvent,
    mods: ModifiersState,
    unhandled: Option<Unhandled>,
    suppress_logical: bool,
) -> bool {
    rt.set_key_modifier_state(map_key_modifier_state(mods));
    let pressed = event.state == ElementState::Pressed;
    let logical = (!suppress_logical && (pressed || rt.wants_key_up()))
        .then(|| map_key_event(event, mods))
        .flatten()
        .filter(|ev| rt.media_keys() || !matches!(ev.key, crate::Key::Media(_)));
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    let key_without_mods = {
        use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
        Some(event.key_without_modifiers())
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let key_without_mods: Option<winit::keyboard::Key> = None;
    let logical_modifier = logical_modifier_from_winit(&event.logical_key, event.location, key_without_mods.as_ref());
    let physical = match event.physical_key {
        PhysicalKey::Code(key) => Some(key),
        PhysicalKey::Unidentified(_) => None,
    };
    let text = (!suppress_logical).then(|| platform_text(event)).flatten();
    let consumed_mods = consumed_mods(event, text.as_deref(), map_mods(mods));
    keyboard_core_with_modifier(
        rt,
        app,
        KeyInput {
            physical,
            logical,
            base: key_base(event, mods),
            mods: map_mods(mods),
            pressed,
            repeat: event.repeat,
            unhandled: (!suppress_logical).then_some(unhandled).flatten(),
            text,
            consumed_mods,
        },
        logical_modifier,
    )
}

/// Translates a host-neutral IME event (with any reconversion selection range) into the runtime.
pub(crate) fn ime_core(rt: &mut RuntimeCore, select: Option<Range<usize>>, ime: Ime) {
    // A reconversion the input method confirmed comes first: the composition it starts replaces
    // that range.
    if let Some(range) = select {
        rt.ime(Ime::Select(range));
    }
    rt.ime(ime);
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum ImeAllowed {
    #[default]
    Disabled,
    Enabled { sent: Option<([f32; 4], f32)> },
}

/// Native IME work for the window after routing one event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ImeOutcome {
    pub(crate) redraw: bool,
    /// The platform just enabled IME and needs the candidate-window position resent.
    pub(crate) sync_area: bool,
}

/// Host-side IME sync state (avoiding redundant Wayland `zwp_text_input_v3` commits) and
/// pending dead-key tracking for one window or overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImeSync {
    allowed: ImeAllowed,
    /// Last availability reported by the platform, independent of the host's allowance.
    platform_enabled: Option<bool>,
    /// Last IME purpose published to the host window, or `None` when unknown after `clear()`.
    purpose: Option<crate::ImePurpose>,
    dead_key: super::dead_key::State,
}

impl Default for ImeSync {
    fn default() -> Self {
        Self { allowed: ImeAllowed::Disabled, platform_enabled: None, purpose: Some(crate::ImePurpose::Normal), dead_key: Default::default() }
    }
}

/// Native window IME calls needed for one frame or focus sync.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImeStep {
    pub(crate) cancel: bool,
    pub(crate) set_allowed: Option<bool>,
    pub(crate) set_purpose: Option<crate::ImePurpose>,
    pub(crate) cursor_area: Option<[f32; 4]>,
}

impl ImeSync {
    pub(crate) fn is_enabled(self) -> bool { matches!(self.allowed, ImeAllowed::Enabled { .. }) }

    pub(crate) fn clear(&mut self) {
        let purpose = (self.purpose == Some(crate::ImePurpose::Normal)).then_some(crate::ImePurpose::Normal);
        *self = Self { purpose, ..Self::default() };
    }

    pub(crate) fn step_dead_key(&mut self, event: &winit::event::KeyEvent) -> bool {
        self.dead_key.step_winit(event)
    }

    #[cfg(test)]
    pub(crate) fn step_dead_key_parts(&mut self, logical: &winit::keyboard::Key, text: Option<&str>, pressed: bool, repeat: bool) -> bool {
        let has_printable = text.is_some_and(|t| !t.is_empty() && !t.chars().any(char::is_control));
        let ev = super::dead_key::classify(logical, has_printable, pressed, repeat);
        super::dead_key::step(&mut self.dead_key, ev).into_iter().any(|e| e == super::dead_key::Effect::SwallowEscape)
    }

    pub(crate) fn reset_dead_key(&mut self) { self.dead_key.reset(); }

    /// Drops the last-sent cursor area while keeping the current enabled state.
    pub(crate) fn invalidate_area(&mut self) {
        if let ImeAllowed::Enabled { sent } = &mut self.allowed { *sent = None; }
    }

    /// Advances host IME state for one sync and returns the window calls to issue.
    pub(crate) fn step(&mut self, reset: bool, area: Option<[f32; 4]>, purpose: crate::ImePurpose, secure_focus: bool, focused: bool, scale: f32) -> ImeStep {
        let allowed = area.is_some() && !secure_focus && focused;
        let changed = reset || allowed != self.is_enabled();
        if changed || !focused { self.dead_key.reset(); }
        let set_allowed = changed.then(|| {
            // The next platform reply belongs to the new allowance, even if its value repeats.
            self.platform_enabled = None;
            self.allowed = if allowed { ImeAllowed::Enabled { sent: None } } else { ImeAllowed::Disabled };
            allowed
        });
        let set_purpose = (allowed && self.purpose != Some(purpose)).then(|| { self.purpose = Some(purpose); purpose });
        let cursor_area = match (&mut self.allowed, area) {
            (ImeAllowed::Enabled { sent }, Some(a)) if *sent != Some((a, scale)) => { *sent = Some((a, scale)); Some(a) }
            _ => None,
        };
        ImeStep { cancel: reset, set_allowed, set_purpose, cursor_area }
    }
}

/// Queues native IME work without letting idle empty events lift frame pacing or reset dead keys.
pub(crate) fn ime_event_core(
    rt: &mut RuntimeCore,
    app: &mut dyn AppDriver,
    state: &mut ImeSync,
    select: Option<Range<usize>>,
    event: Ime,
) -> ImeOutcome {
    let availability = match &event {
        Ime::Enabled => Some(true),
        Ime::Disabled => Some(false),
        _ => None,
    };
    let mut sync_area = false;
    if let Some(enabled) = availability {
        let changed = state.platform_enabled.replace(enabled) != Some(enabled);
        if changed {
            state.reset_dead_key();
            state.invalidate_area();
            sync_area = enabled && state.is_enabled();
        }
        let notifies_app = app.has_on_ime()
            && (changed || !enabled && rt.has_active_or_queued_ime_composition(app));
        if select.is_none() && !notifies_app {
            return ImeOutcome { redraw: false, sync_area };
        }
    } else if select.is_none()
        && matches!(&event, Ime::Preedit(text, ..) | Ime::Commit(text) if text.is_empty())
        && !rt.has_active_or_queued_ime_composition(app)
    {
        return ImeOutcome::default();
    }

    state.reset_dead_key();
    ime_core(rt, select, event);
    ImeOutcome { redraw: true, sync_area: false }
}

/// Translates a winit event, retaining native reconversion and preedit-clause handling.
pub(crate) fn ime(
    rt: &mut RuntimeCore,
    app: &mut dyn AppDriver,
    window: &Window,
    ime_state: &mut ImeSync,
    ime: WIme,
) -> ImeOutcome {
    #[cfg(all(unix, not(target_os = "macos")))]
    let is_text_event = matches!(ime, WIme::Preedit(..) | WIme::Commit(_));
    let select = crate::platform::ime::take_select(window);
    let event = match ime {
        WIme::Preedit(s, cur) => {
            let clauses = crate::platform::ime::take_clauses(window, &s);
            Ime::Preedit(s, cur, clauses)
        }
        WIme::Commit(s) => Ime::Commit(s),
        WIme::Enabled => Ime::Enabled,
        WIme::Disabled => Ime::Disabled,
    };
    let outcome = ime_event_core(rt, app, ime_state, select, event);
    #[cfg(all(unix, not(target_os = "macos")))]
    if outcome.redraw && is_text_event {
        window.reset_dead_keys();
    }
    outcome
}

/// Returns the current IME cursor area converted to window points.
pub(crate) fn ime_area_window(rt: &RuntimeCore) -> Option<[f32; 4]> {
    rt.ime_area.map(|a| rt.to_window(a))
}

/// Takes any pending IME reset flag and returns the current IME cursor area in window points.
pub(crate) fn ime_sync_state(rt: &mut RuntimeCore) -> (bool, Option<[f32; 4]>) {
    let reset = std::mem::take(&mut rt.edit.ime_reset);
    let area = ime_area_window(rt);
    (reset, area)
}

/// Computes the IME sync step for `rt` and advances `ime_state`.
pub(crate) fn ime_sync_step(rt: &mut RuntimeCore, ime_state: &mut ImeSync, focused: bool) -> ImeStep {
    let (reset, area) = ime_sync_state(rt);
    ime_state.step(reset, area, rt.edit.ime_purpose, rt.has_secure_focus(), focused, rt.window_scale())
}

/// Maps Rune's [`ImePurpose`](crate::ImePurpose) to winit's `ImePurpose`.
pub(crate) fn winit_ime_purpose(purpose: crate::ImePurpose) -> winit::window::ImePurpose {
    match purpose {
        crate::ImePurpose::Normal => winit::window::ImePurpose::Normal,
        crate::ImePurpose::Password => winit::window::ImePurpose::Password,
        crate::ImePurpose::Terminal => winit::window::ImePurpose::Terminal,
    }
}

/// Maps Rune's active `OptionAsAlt` mode and IME allowance to winit's macOS `OptionAsAlt`.
#[cfg(target_os = "macos")]
pub(crate) fn winit_option_as_alt(
    ime_allowed: bool,
    mode: crate::OptionAsAlt,
) -> winit::platform::macos::OptionAsAlt {
    use winit::platform::macos::OptionAsAlt as WinitOptionAsAlt;
    if !ime_allowed {
        return WinitOptionAsAlt::None;
    }
    match mode {
        crate::OptionAsAlt::None => WinitOptionAsAlt::None,
        crate::OptionAsAlt::Left => WinitOptionAsAlt::OnlyLeft,
        crate::OptionAsAlt::Right => WinitOptionAsAlt::OnlyRight,
        crate::OptionAsAlt::Both => WinitOptionAsAlt::Both,
    }
}

/// Ordered native window IME calls produced by [`sync_ime`] for one [`ImeStep`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ImeOp {
    Cancel,
    SetAllowed(bool),
    SetPurpose(crate::ImePurpose),
    SetCursorArea([f32; 4]),
}

/// Expands `step` into the host window IME calls to issue, given whether IME was already enabled
/// before `step`. Enabling from a disabled state skips a redundant `set_ime_allowed(false)`,
/// while resetting an already-enabled session (for example switching between editable fields)
/// still toggles `false -> true` to drop any prior composition.
pub(crate) fn ime_ops(was_enabled: bool, step: ImeStep) -> crate::machine::Effects<ImeOp> {
    let mut ops = crate::machine::Effects::none();
    if step.cancel { ops.push(ImeOp::Cancel); }
    if let Some(allowed) = step.set_allowed {
        if !allowed || was_enabled { ops.push(ImeOp::SetAllowed(false)); }
        if allowed {
            if let Some(purpose) = step.set_purpose { ops.push(ImeOp::SetPurpose(purpose)); }
            ops.push(ImeOp::SetAllowed(true));
        }
    } else if let Some(purpose) = step.set_purpose {
        ops.push(ImeOp::SetPurpose(purpose));
    }
    if let Some(a) = step.cursor_area { ops.push(ImeOp::SetCursorArea(a)); }
    ops
}

/// Synchronizes a window's OS IME allowance, cursor area, and published text with the runtime.
pub(crate) fn sync_ime(window: &Window, rt: &mut RuntimeCore, ime_state: &mut ImeSync, focused: bool) {
    let was_enabled = ime_state.is_enabled();
    let step = ime_sync_step(rt, ime_state, focused);
    let ime_allowed = ime_state.is_enabled();
    let mut cursor_area = None;
    for op in ime_ops(was_enabled, step) {
        match op {
            ImeOp::Cancel => crate::platform::ime::cancel(window),
            ImeOp::SetAllowed(allowed) => window.set_ime_allowed(allowed),
            ImeOp::SetPurpose(purpose) => window.set_ime_purpose(winit_ime_purpose(purpose)),
            ImeOp::SetCursorArea(a) => cursor_area = Some(a),
        }
    }
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::WindowExtMacOS;
        let want = winit_option_as_alt(ime_allowed, rt.edit.ime_option_as_alt);
        if window.option_as_alt() != want {
            window.set_option_as_alt(want);
        }
    }
    crate::platform::ime::sync(window, if ime_allowed { rt.ime_text() } else { None });
    if let Some(a) = cursor_area {
        window.set_ime_cursor_area(
            LogicalPosition::new(a[0] as f64, a[1] as f64),
            LogicalSize::new(a[2] as f64, a[3] as f64),
        );
    }
}

/// Samples OS accessibility preferences (reduced motion, contrast theme, increased contrast,
/// full keyboard access, and Linux double-click interval) onto `rt`.
///
/// Called on window and overlay construction and before reveal so non-activating hosts—which never
/// receive `WindowEvent::Focused` and have no native handle to hear `WM_SETTINGCHANGE` before
/// creation or while parked—reflect current preferences on their first draw.
pub(crate) fn refresh_accessibility_preferences(rt: &mut RuntimeCore) {
    rt.set_system_reduced_motion(crate::platform::preferences::reduced_motion());
    rt.set_system_caret_blink(crate::platform::caret_blink::current());
    #[cfg(target_os = "linux")]
    { rt.double_click_interval = crate::platform::preferences::double_click_interval(); }
    let contrast = crate::platform::preferences::contrast();
    rt.set_system_contrast(contrast);
    rt.set_system_increased_contrast(crate::platform::preferences::increased_contrast_with(contrast.is_some()));
    rt.set_system_text_scale(crate::platform::text_scale::current());
    rt.set_system_reduced_transparency(crate::platform::preferences::reduced_transparency());
    rt.set_full_keyboard_access(crate::platform::preferences::full_keyboard_access());
    #[cfg(target_os = "windows")]
    rt.sync_windows_tablet_mode();
}

/// Refreshes OS accessibility and appearance preferences sampled on window/overlay focus changes.
pub(crate) fn refresh_focus_preferences(
    rt: &mut RuntimeCore,
    scroll_bars_override: Option<crate::platform::scroll_bars::ScrollBars>,
) {
    refresh_accessibility_preferences(rt);
    rt.set_system_scroll_bars_state(crate::platform::scroll_bars::reread().with_override(scroll_bars_override));
}

#[cfg(test)]
#[path = "host_events_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "host_events_wheel_tests.rs"]
mod wheel_tests;

#[cfg(test)]
#[path = "host_events_ime_tests.rs"]
mod ime_tests;
