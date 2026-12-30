// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::rc::Rc;

use elaris_ui::{El, Phase, Tx, el, row};
use elaris_ui_kit::{Kit, headless::Switch};

use crate::ui::theme::{
    SWITCH_HEIGHT as H, SWITCH_INSET as INSET, SWITCH_LEAD, SWITCH_PRESS, SWITCH_STRETCH,
    SWITCH_TRAIL, SWITCH_WIDTH as W,
};

const TRAVEL: f32 = W - H;
const DIAMETER: f32 = H - 2.0 * INSET;

/// One pointer capture per window. The setting changes only on release.
#[derive(Default)]
pub(crate) struct SwitchDrag(Rc<RefCell<Option<(String, f32)>>>);

fn track(kit: &Kit, on: bool, drag: Option<f32>) -> El {
    let start = if on { TRAVEL } else { 0.0 };
    let position = (start + drag.unwrap_or_default()).clamp(0.0, TRAVEL);
    let progress = position / TRAVEL;
    let middle = 1.0 - (2.0 * progress - 1.0).abs();
    let stretch = if drag.is_some() {
        SWITCH_PRESS + SWITCH_STRETCH * middle
    } else {
        0.0
    };
    let squash = INSET * middle;
    let fill = if drag.is_some() {
        0.45 + 0.55 * (2.0 * progress).min(1.0)
    } else {
        progress
    };
    let accent = el()
        .key("switch-fill")
        .absolute(0.0, 0.0)
        .size(H + position, H)
        .radius(H / 2.0)
        .fill(kit.c.bg_accent)
        .opacity(fill)
        .motion(SWITCH_LEAD);
    let thumb = el()
        .key("thumb")
        .absolute(INSET + progress * (TRAVEL - stretch), INSET + squash / 2.0)
        .size(DIAMETER + stretch, DIAMETER - squash)
        .radius(DIAMETER / 2.0)
        .fill(kit.c.knob)
        .motion(SWITCH_TRAIL)
        .lead(SWITCH_LEAD, SWITCH_TRAIL);
    let track = el()
        .key("control")
        .size(W, H)
        .radius(H / 2.0)
        .fill(kit.c.layer_04)
        .a11y_hidden()
        .child(accent)
        .child(thumb);
    let hit = elaris_ui_kit::SwitchMetrics::NS_SWITCH.small;
    row()
        .size(hit.track_width, hit.track_height)
        .center_y()
        .justify_end()
        .child(kit.focus_ring(track, 2.0, 2.0))
}

pub(crate) fn indicator(kit: &Kit, on: bool) -> El {
    track(kit, on, None)
}

impl SwitchDrag {
    pub(crate) fn switch<S: 'static>(
        &self,
        kit: &Kit,
        key: &str,
        label: &str,
        on: bool,
        enabled: bool,
        toggle: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> El {
        let dx = self
            .0
            .borrow()
            .as_ref()
            .filter(|(id, _)| id == key)
            .map(|(_, dx)| *dx);
        let control = kit.disabled_dim(track(kit, on, dx), !enabled);
        let switch = Switch::new(on, control).label(label).disabled(!enabled);
        if !enabled {
            return switch.build();
        }
        let active = self.0.clone();
        let key = key.to_owned();
        let toggle = Rc::new(toggle);
        let click = toggle.clone();
        switch
            .on_toggle_tx(move |state, tx| click(state, tx))
            .build()
            .touch_drag_axis(true)
            .on_drag(move |state: &mut S, drag, tx| match drag.phase {
                Phase::Down => {
                    active.replace(Some((key.clone(), 0.0)));
                    tx.animated();
                }
                Phase::Move => {
                    if let Some((_, dx)) = active.borrow_mut().as_mut() {
                        *dx = drag.dx;
                    }
                }
                Phase::Up => {
                    active.take();
                    tx.animated();
                    // Short clicks go through on_toggle_tx, as do keyboard and accessibility presses.
                    let travel = if on { -drag.dx } else { drag.dx };
                    if !drag.cancelled() && travel >= TRAVEL / 2.0 {
                        toggle(state, tx);
                    }
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_ui::{Env, Key, KeyEvent, Runtime};

    #[derive(Default)]
    struct Model {
        drag: SwitchDrag,
        on: bool,
        disabled: bool,
    }

    fn runtime() -> Runtime<Model> {
        let mut rt = Runtime::new(
            Model::default(),
            |s, _| {
                let theme = crate::ui::theme::palette(false, false, 100);
                let kit = theme.kit(theme.settings_surface);
                row().child(
                    s.drag
                        .switch(
                            &kit,
                            "wifi",
                            "Wi-Fi",
                            s.on,
                            !s.disabled,
                            |s: &mut Model, _| s.on = !s.on,
                        )
                        .key("wifi"),
                )
            },
            (120.0, 60.0),
            Env::new(false, 1.0),
        );
        rt.set_system_reduced_motion(true);
        rt.frame(0.0);
        rt
    }

    #[test]
    fn press_stretches_drag_fills_and_cancel_restores() {
        let mut rt = runtime();
        let (x, y) = rt.find("wifi").unwrap();
        let rect = |r: &Runtime<Model>, key| r.presented(key).unwrap().0;
        let [_, _, w, h] = rect(&rt, "control");
        assert_eq!((w, h), (36.0, 18.0));
        let off = rect(&rt, "thumb");
        assert_eq!(off[2], 14.0);
        rt.pointer_down(x - 9., y);
        rt.frame(0.016);
        assert_eq!(rect(&rt, "thumb")[2], 18.0);
        rt.pointer_move(x, y);
        rt.frame(0.016);
        assert_eq!(rect(&rt, "thumb")[2], 25.0);
        assert_eq!(rect(&rt, "switch-fill")[2], 27.0);
        assert!(!rt.state.on);
        rt.cancel_pointer();
        rt.frame(0.016);
        assert!(!rt.state.on);
        assert_eq!(rect(&rt, "thumb"), off);
        for direction in [1., -1.] {
            rt.pointer_down(x - direction * 9., y);
            rt.pointer_move(x + direction * 9., y);
            rt.pointer_up(x + direction * 9., y);
            rt.frame(0.016);
            assert_eq!(rt.state.on, direction > 0.);
            assert_eq!(
                rect(&rt, "thumb")[0],
                off[0] + if rt.state.on { 18. } else { 0. }
            );
        }
    }

    #[test]
    fn a_click_animates_both_the_fill_and_the_thumb() {
        let mut rt = runtime();
        rt.set_system_reduced_motion(false);
        rt.frame(0.);
        let (x, y) = rt.find("wifi").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        rt.frame(0.032);
        let fill = rt.presented("switch-fill").unwrap().0;
        let thumb = rt.presented("thumb").unwrap().0;
        assert!(fill[2] > 18. && fill[2] < 36., "{fill:?}");
        assert!(thumb[2] > 14., "{thumb:?}");
        rt.settle_all();
        rt.frame(0.016);
        assert_eq!(rt.presented("thumb").unwrap().0[2], 14.);
        assert_eq!(rt.presented("switch-fill").unwrap().0[2], 36.);
    }

    #[test]
    fn click_and_keyboard_toggle_once_and_disabled_rejects_input() {
        let mut rt = runtime();
        let (x, y) = rt.find("wifi").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert!(rt.state.on);
        rt.update(|_, tx| tx.focus("wifi", true));
        rt.frame(0.);
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Default::default(),
        });
        rt.frame(0.016);
        assert!(!rt.state.on);
        rt.update(|s, _| s.disabled = true);
        rt.frame(0.);
        rt.pointer_down(x, y);
        rt.pointer_move(x + 12., y);
        rt.pointer_up(x + 12., y);
        rt.frame(0.016);
        assert!(!rt.state.on);
    }
}
