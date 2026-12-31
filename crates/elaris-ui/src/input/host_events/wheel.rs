use super::*;

/// Translates a host-neutral wheel input (window points) into runtime pinch-wheel, `WheelEvent`,
/// or pointer-less phase begin/end notifications, scaled into view points.
pub(crate) fn wheel_core(rt: &mut RuntimeCore, input: WheelInput) -> WheelOutcome {
    match rt.pointer() {
        // Off macOS a trackpad pinch is a Ctrl + wheel.
        Some((x, y)) if input.pinch && input.mods.ctrl && rt.pinch_wheel(x, y, input.dy, input.ticks) => WheelOutcome::Pinched,
        Some((x, y)) => {
            let zoom = rt.zoom();
            rt.wheel_event(
                crate::WheelEvent::new(input.dx / zoom, input.dy / zoom)
                    .at(x, y)
                    .mods(input.mods)
                    .phase(input.phase)
                    .precise(input.precise)
                    .notch(input.notch),
            );
            WheelOutcome::Scrolled
        }
        None if input.phase == crate::GesturePhase::Began => {
            rt.wheel_began();
            WheelOutcome::Scrolled
        }
        None if input.phase == crate::GesturePhase::Ended => {
            rt.wheel_ended();
            WheelOutcome::Scrolled
        }
        None => WheelOutcome::Ignored,
    }
}

/// Returns whether a winit wheel delta comes from a discrete mouse-wheel notch on a platform
/// whose browsers ease notched wheels (including Firefox's `DOM_DELTA_LINE` on web).
///
/// On macOS, AppKit's `hasPreciseScrollingDeltas == false` (mapped by winit to `LineDelta`)
/// already isolates discrete physical mouse wheels from trackpads, Magic Mouse, Mighty Mouse,
/// and smooth-scroll utilities (`PixelDelta`), while OS scroll acceleration makes those line
/// deltas fractional; matching Chromium (`components/input/web_input_event_builders_mac.mm`
/// and `cc/input/input_handler.cc::ShouldAnimateScroll`), every macOS `LineDelta` is a notch.
/// On Windows and Linux, whole lines are a notched wheel while a free-spinning wheel or a
/// precision touchpad sends fractions (the run decides, `WheelLock::notched`).
pub(crate) fn line_delta_is_notch(delta: MouseScrollDelta, is_macos: bool, is_win_or_linux: bool) -> bool {
    match delta {
        MouseScrollDelta::LineDelta(_, _) if is_macos => true,
        MouseScrollDelta::LineDelta(x, y) if is_win_or_linux => x.fract() == 0.0 && y.fract() == 0.0,
        _ => false,
    }
}

/// Translates a `MouseScrollDelta` with host-neutral `Mods` into runtime pinch-wheel,
/// `WheelEvent`, or pointer-less phase begin/end notifications, scaled into view points.
pub(crate) fn wheel_from_delta(
    rt: &mut RuntimeCore,
    delta: MouseScrollDelta,
    phase: crate::GesturePhase,
    scale: f32,
    mods: crate::Mods,
) -> WheelOutcome {
    let precise = matches!(delta, MouseScrollDelta::PixelDelta(_));
    #[cfg(target_os = "macos")]
    rt.enable_host_trackpad();
    // Shift turns mouse-wheel line deltas horizontal; pixel-precise touchpad deltas keep their
    // axes in `on_wheel` (matching macOS and Wayland layer-shell), while unhandled deltas still
    // go through `shift_scroll_delta` when scrolling.
    let shift = crate::runtime::SHIFT_TURNS_WHEEL && mods.shift && !mods.ctrl && !precise;
    // In window points: a wheel turns as far on screen at any zoom, as Chromium's does,
    // and a pinch is the same gesture whatever the zoom.
    #[cfg(target_os = "windows")]
    let points = rt.wheel_line().unwrap_or_else(|| rt.windows_wheel_points(delta, shift));
    #[cfg(not(target_os = "windows"))]
    let points = rt.wheel_line().unwrap_or(crate::runtime::LINE_POINTS);
    let (dx, dy) = crate::runtime::wheel_delta(delta, scale, shift, points);
    let ticks = match delta {
        MouseScrollDelta::LineDelta(_, y) if !shift => Some(y),
        _ => None,
    };
    let notch = line_delta_is_notch(
        delta,
        cfg!(target_os = "macos"),
        cfg!(any(target_os = "windows", all(unix, not(target_os = "macos")))),
    );
    wheel_core(
        rt,
        WheelInput {
            dx,
            dy,
            ticks,
            mods,
            phase,
            precise,
            notch,
            // On macOS too: Chromium hands a page Ctrl + wheel and a trackpad pinch alike, as a
            // wheel with `ctrlKey`, so a zoom handler hears both (`MagnifyEvent::wheel` tells them
            // apart); a real pinch still arrives as its own gesture.
            pinch: true,
        },
    )
}

/// Translates a winit `MouseWheel` event into runtime pinch-wheel, `WheelEvent`, or
/// pointer-less phase begin/end notifications, scaled into view points.
pub(crate) fn wheel(
    rt: &mut RuntimeCore,
    delta: MouseScrollDelta,
    phase: crate::GesturePhase,
    scale: f32,
    mods: ModifiersState,
) {
    let _ = wheel_from_delta(rt, delta, phase, scale, map_mods(mods));
}

/// Translates a winit `PinchGesture` at the current pointer; returns true when delivered.
pub(crate) fn magnify(rt: &mut RuntimeCore, delta: f64, phase: crate::GesturePhase) -> bool {
    let Some((x, y)) = rt.pointer() else { return false };
    rt.magnify_event(crate::MagnifyEvent::new(delta as f32).at(x, y).phase(phase));
    true
}

/// Translates a winit `RotationGesture` at the current pointer; returns true when delivered.
pub(crate) fn rotate(rt: &mut RuntimeCore, delta: f32, phase: crate::GesturePhase) -> bool {
    let Some((x, y)) = rt.pointer() else { return false };
    rt.rotate_event(crate::RotateEvent::new(delta).at(x, y).phase(phase));
    true
}

/// Translates a winit `DoubleTapGesture` at the current pointer; returns true when delivered.
pub(crate) fn smart_magnify(rt: &mut RuntimeCore) -> bool {
    let Some((x, y)) = rt.pointer() else { return false };
    rt.smart_magnify(x, y);
    true
}
