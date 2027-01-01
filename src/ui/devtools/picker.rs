// SPDX-License-Identifier: GPL-3.0-only

use super::*;

fn cancel(s: &mut AppState, id: TabId) -> bool {
    let Some(t) = s.browser.devtools_mut(id) else {
        return false;
    };
    t.picking = false;
    t.hover = 0;
    s.browser.inspect(id, Command::Clear);
    true
}

pub(in crate::ui) fn highlight(t: &State, zoom: f32, theme: &Theme) -> Option<El> {
    let rect = &t.overlay;
    if t.hover == 0 || !rect.top || rect.width <= 0.0 || rect.height <= 0.0 {
        return None;
    }
    let blue = theme.syntax()[0];
    Some(
        el().key("devtools-highlight")
            .instant_changes()
            .motion(Spring::NONE)
            .inert()
            .a11y_hidden()
            .absolute(rect.x * zoom, rect.y * zoom)
            .size(rect.width * zoom, rect.height * zoom)
            .fill(blue.alpha(0.38))
            .border(1.0, blue)
            .transition(elaris_ui::Transition::none()),
    )
}

fn hint_placement(t: &State, zoom: f32) -> (f32, f32, Option<f32>, Option<f32>) {
    let [x, y, w, h] = t.pointer;
    let rect = &t.overlay;
    let width = 240.0_f32.min((w - 16.0).max(140.0));
    let bounds = t.hover != 0 && rect.top;
    let left =
        (if bounds { rect.x * zoom } else { x - 24.0 }).clamp(8.0, (w - width - 8.0).max(8.0));
    let top = rect.y * zoom;
    let bottom = (rect.y + rect.height) * zoom;
    let (start, end) = if bounds && top >= 150.0 {
        (None, Some(h - top + 8.0))
    } else if bounds && bottom < h - 150.0 {
        (Some(bottom + 8.0), None)
    } else if y > h * 0.55 {
        (None, Some(h - y + 16.0))
    } else {
        (Some(y + 22.0), None)
    };
    (width, left, start, end)
}

fn hint(t: &State, zoom: f32, theme: &Theme) -> El {
    let (width, left, start, end) = hint_placement(t, zoom);
    let rect = &t.overlay;
    let mut card = col()
        .key("devtools-hint")
        .instant_changes()
        .motion(Spring::NONE)
        .inert()
        .w(width)
        .pin(Some(left), start, None, end)
        .transition(elaris_ui::Transition::none())
        .fill(theme.overlay_panel)
        .border(1.0, theme.overlay_border)
        .radius(9.0)
        .padding(space::S3)
        .gap(space::S1);
    if let Some(node) = t.tree.get(t.hover) {
        let mut header = row().w_full().center_y().gap(space::S2).child(
            text(dom::selector(node))
                .font(type_::LABEL)
                .color(theme.syntax()[0])
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
        if rect.width > 0.0 {
            header = header.child(
                text(format!("{:.1} × {:.1}", rect.width, rect.height))
                    .font(type_::LABEL)
                    .color(theme.text),
            );
        }
        card = card.child(header).child(hairline(theme.separator)).child(
            text("ACCESSIBILITY")
                .font(type_::SECTION)
                .color(theme.text_muted),
        );
        for (label, value) in [
            ("Name", rect.name.as_str()),
            ("Role", rect.role.as_str()),
            ("Focusable", if rect.focusable { "Yes" } else { "No" }),
        ] {
            card = card.child(
                row()
                    .w_full()
                    .gap(space::S2)
                    .child(
                        text(label)
                            .font(type_::LABEL)
                            .color(theme.text_muted)
                            .grow(1.0),
                    )
                    .child(
                        text(if value.is_empty() { "—" } else { value })
                            .font(type_::LABEL)
                            .color(theme.text)
                            .min_w(0.0)
                            .shrink()
                            .truncate(),
                    ),
            );
        }
        return card;
    }
    card.child(
        text("Click to inspect · Esc to cancel")
            .font(type_::LABEL)
            .color(theme.text_muted),
    )
}

pub(in crate::ui) fn picker(
    page: El,
    id: TabId,
    side: usize,
    t: &State,
    zoom: f32,
    theme: &Theme,
) -> El {
    page.w_full()
        .h_full()
        .focusable(true)
        .no_focus_ring()
        .label("Select an element to inspect. Press Escape to cancel.")
        .cursor(Cursor::Crosshair)
        .on_screen_layout_tx(move |s: &mut AppState, rect, tx| {
            s.browser.layout_page_origin(Some(side), rect);
            tx.live_only();
        })
        .on_pointer_move_local(move |s: &mut AppState, p, tx| {
            let Some(t) = s.browser.devtools_mut(id) else {
                return;
            };
            let before = hint_placement(t, zoom);
            t.pointer = [p.x, p.y, p.w, p.h];
            if hint_placement(t, zoom) == before {
                tx.live_only();
            }
            let [x, y] = [p.x, p.y].map(|v| crate::input::device(v, s.browser.scale()));
            s.browser.inspect(id, Command::Hover { x, y });
        })
        .on_hover_change(move |s: &mut AppState, inside, _| {
            if !inside && let Some(t) = s.browser.devtools_mut(id) {
                t.hover = 0;
                s.browser.inspect(id, Command::Clear);
            }
        })
        .on_secondary_press_local(move |s: &mut AppState, _, _| {
            cancel(s, id);
        })
        .on_key(move |s: &mut AppState, event, _| {
            event.key == elaris_ui::Key::Escape && cancel(s, id)
        })
        .on_press_tx(move |s: &mut AppState, tx| {
            if let Some(p) = tx.press_point() {
                let [x, y] = [p.x, p.y].map(|v| crate::input::device(v, s.browser.scale()));
                s.browser.inspect(id, Command::Pick { x, y });
            }
        })
        .child(hint(t, zoom, theme))
}
