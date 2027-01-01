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
