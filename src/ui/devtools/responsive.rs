// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::browser::devtools::responsive::{DEFAULT_SIZE, MAX, MIN, Responsive};
use crate::ui::components::controls::icon_button_style;
use crate::ui::components::menu::MenuItem;
use elaris_ui::{InputMode, Key, icon, memo};

pub(super) const DEVICES: &str = "responsive-devices";
pub(super) const ZOOM: &str = "responsive-zoom";
const STAGE: &str = "responsive-stage";
const FRAME: &str = "responsive-frame";
const GUTTER: f32 = 20.0;
const CAMERA_WIDTH: f32 = 166.0;
const PRESETS: [(&str, [i32; 2]); 7] = [
    ("Responsive", DEFAULT_SIZE),
    ("Small phone", [320, 568]),
    ("Phone", [390, 844]),
    ("Large phone", [430, 932]),
    ("Tablet", [768, 1024]),
    ("Laptop", [1366, 768]),
    ("Desktop", [1920, 1080]),
];

fn resize(tx: &mut elaris_ui::Tx) {
    tx.instant();
    tx.wake_after(std::time::Duration::ZERO);
}

pub(in crate::ui) fn page_transform(state: &AppState) -> Option<([f32; 2], f32)> {
    let tab = state.browser.active_tab()?;
    if state.browser.input_page() != Some(tab.id()) {
        return None;
    }
    let r = tab.responsive()?;
    let [left, top, width, _] = memo::window_layout(FRAME)?;
    Some((
        [left, top],
        width / (r.size[0] as f32 * r.ratio(state.browser.display_scale())),
    ))
}

pub(in crate::ui) fn page_point(state: &AppState, [x, y]: [i32; 2]) -> Option<[f32; 2]> {
    let ([left, top], scale) = page_transform(state)?;
    Some([left + x as f32 * scale, top + y as f32 * scale])
}

fn menu(
    id: TabId,
    key: &'static str,
    label: &str,
    title: &str,
    state: &AppState,
    theme: &Theme,
) -> Menu {
    let content = if label.is_empty() {
        icon(&icons::PHONE, 16.0).color(theme.icon)
    } else {
        text(label)
            .font(type_::LABEL)
            .color(theme.text)
            .single_line()
    };
    let trigger = keyboard_reachable(row())
        .key(format!("{key}-trigger"))
        .h(26.0)
        .center()
        .px(space::S1)
        .gap(space::S1)
        .label(title)
        .help(title)
        .radius(6.0)
        .hover(theme.hover)
        .press(theme.press)
        .child(content)
        .child(icon(&icons::CHEVRON_DOWN, 10.0).color(theme.text_muted));
    dropdown(id, key, trigger, state)
}

fn devices(state: &AppState, id: TabId, theme: &Theme, width: f32) -> Menu {
    let [w, h] = inspector(state, id).responsive.size;
    let selected = PRESETS
        .iter()
        .position(|(_, size)| *size == [w, h] || *size == [h, w]);
    let name = PRESETS[selected.unwrap_or(0)].0;
    let label = if width < 376.0 { "" } else { name };
    let title = format!("Viewport presets: {name}");
    let mut list = menu(id, DEVICES, label, &title, state, theme).min_width(226.0);
    if state.open_dropdown != Some(DEVICES) {
        return list;
    }
    for (i, (name, [width, height])) in PRESETS.into_iter().enumerate() {
        list = list.item(
            MenuItem::new(name)
                .checked(Some(i) == selected)
                .hint(format!("{width} × {height}"))
                .on_select_tx(move |s, tx| {
                    let Some(t) = s.browser.devtools_mut(id) else {
                        return;
                    };
                    s.open_dropdown = None;
                    let r = &mut t.responsive;
                    r.set_size([width, height]);
                    r.zoom = None;
                    tx.scroll_to_instant(STAGE, 0.0, 0.0);
                    resize(tx);
                }),
        );
    }
    list = list.separator();
    for (title, full) in [("Capture viewport", false), ("Capture full page", true)] {
        if !full && width >= CAMERA_WIDTH {
            continue;
        }
        list = list.item(
            MenuItem::new(title)
                .icon(&icons::CAMERA)
                .on_select(move |s| {
                    if s.browser.devtools_mut(id).is_some() {
                        s.open_dropdown = None;
                        s.browser.take_screenshot(id, full);
                    }
                }),
        );
    }
    list
}

fn zoom_menu(state: &AppState, id: TabId, theme: &Theme, fit: f32, zoom: f32) -> Menu {
    let r = &inspector(state, id).responsive;
    let label = format!("{:.0}%", zoom * 100.0);
    let title = format!(
        "Preview zoom: {label}, pixel ratio: {}×",
        r.ratio(state.browser.display_scale())
    );
    let mut list = menu(id, ZOOM, &label, &title, state, theme);
    if state.open_dropdown != Some(ZOOM) {
        return list;
    }
    for value in [
        None,
        Some(25),
        Some(50),
        Some(75),
        Some(100),
        Some(125),
        Some(150),
    ] {
        let title = value.map_or_else(|| format!("Fit ({:.0}%)", fit * 100.0), |v| format!("{v}%"));
        list = list.item(MenuItem::new(title).checked(r.zoom == value).on_select_tx(
            move |s, tx| {
                let Some(t) = s.browser.devtools_mut(id) else {
                    return;
                };
                s.open_dropdown = None;
                t.responsive.zoom = value;
                tx.scroll_to_instant(STAGE, 0.0, 0.0);
                tx.instant();
            },
        ));
    }
    list = list.separator().group_label("Device pixel ratio");
    for (name, density) in [("Automatic", None), ("1×", Some(1)), ("2×", Some(2))] {
        list = list.item(
            MenuItem::new(name)
                .checked(r.density == density)
                .on_select_tx(move |s, tx| {
                    let Some(t) = s.browser.devtools_mut(id) else {
                        return;
                    };
                    s.open_dropdown = None;
                    t.responsive.density = density;
                    resize(tx);
                }),
        );
    }
    list
}

fn field(id: TabId, r: &Responsive, axis: usize, theme: &Theme) -> El {
    let (key, label) = [
        ("responsive-width", "Viewport width"),
        ("responsive-height", "Viewport height"),
    ][axis];
    TextInput::new(&r.fields[axis])
        .width(Some(54.0))
        .height(25.0)
        .text_style(type_::MONO_CAPTION.mono())
        .input_mode(InputMode::Numeric)
        .label(label)
        .try_on_edit(move |s: &mut AppState| {
            Some(&mut s.browser.devtools_mut(id)?.responsive.fields[axis])
        })
        .on_submit(move |s: &mut AppState, tx| {
            let Some(t) = s.browser.devtools_mut(id) else {
                return;
            };
            let r = &mut t.responsive;
            r.commit(axis, 0);
            let field = &mut r.fields[axis];
            field.set_selection(0, field.text.len());
            resize(tx);
        })
        .on_blur(move |s: &mut AppState, tx| {
            if let Some(t) = s.browser.devtools_mut(id) {
                t.responsive.commit(axis, 0);
                resize(tx);
            }
        })
        .on_key(move |s: &mut AppState, event, tx| {
            if event.mods.cmd || event.mods.alt || event.mods.ctrl {
                return false;
            }
            let amount = if event.mods.shift { 10 } else { 1 };
            let step = match event.key {
                Key::Up => amount,
                Key::Down => -amount,
                Key::Escape => {
                    let Some(t) = s.browser.devtools_mut(id) else {
                        return false;
                    };
                    let r = &mut t.responsive;
                    r.set_size(r.size);
                    tx.focus(viewport::page_focus_key(&s.browser), false);
                    return true;
                }
                _ => return false,
            };
            let Some(t) = s.browser.devtools_mut(id) else {
                return false;
            };
            let r = &mut t.responsive;
            r.commit(axis, step);
            let field = &mut r.fields[axis];
            field.set_selection(0, field.text.len());
            resize(tx);
            true
        })
        .build(&theme.kit(theme.overlay_panel))
        .key(key)
        .help(format!("{label} in CSS pixels ({MIN}–{MAX})"))
}

fn toolbar(
    state: &AppState,
    id: TabId,
    theme: &Theme,
    overlays: &mut Vec<El>,
    width: f32,
    fit: f32,
    zoom: f32,
) -> El {
    let r = &inspector(state, id).responsive;
    let devices = devices(state, id, theme, width).build(state, theme, overlays);
    let zoom = zoom_menu(state, id, theme, fit, zoom).build(state, theme, overlays);
    let dimensions = row()
        .center()
        .gap(space::S1)
        .child(field(id, r, 0, theme))
        .child(text("×").font(type_::LABEL).color(theme.text_muted))
        .child(field(id, r, 1, theme));
    let rotate = icon_button_style(
        "responsive-rotate",
        "Rotate viewport",
        &icons::ROTATE,
        26.0,
        theme,
    )
    .on_press_tx(move |s: &mut AppState, tx| {
        let Some(t) = s.browser.devtools_mut(id) else {
            return;
        };
        t.responsive.rotate();
        tx.scroll_to_instant(STAGE, 0.0, 0.0);
        resize(tx);
    });
    let capture = icon_button_style(
        "responsive-capture",
        "Capture viewport",
        &icons::CAMERA,
        26.0,
        theme,
    )
    .on_press(move |s: &mut AppState| {
        if s.browser.devtools_mut(id).is_some() {
            s.browser.take_screenshot(id, false);
        }
    });
    let line = || row().center().gap(space::S1).h(32.0);
    let content = if width < 310.0 {
        col()
            .center()
            .child(line().child(devices).child(zoom).child(rotate))
            .child(
                line()
                    .child(dimensions)
                    .children((width >= CAMERA_WIDTH).then_some(capture)),
            )
    } else {
        line()
            .child(devices)
            .child(dimensions)
            .child(zoom)
            .child(rotate)
            .child(capture)
    };
    row()
        .key("responsive-toolbar")
        .role("toolbar")
        .label("Responsive viewport")
        .w_full()
        .h(if width < 310.0 { 72.0 } else { 40.0 })
        .scroll_x()
        .child(row().w_full().center().child(content))
}

fn grip(
    id: TabId,
    theme: &Theme,
    [w, h]: [f32; 2],
    scale: f32,
    available: f32,
    axis: [bool; 2],
) -> El {
    let [horizontal, vertical] = axis;
    let (key, label, cursor, angle) = match axis {
        [true, false] => ("width", "Resize viewport width", Cursor::ResizeColumn, 0.0),
        [false, true] => (
            "height",
            "Resize viewport height",
            Cursor::ResizeRow,
            std::f32::consts::FRAC_PI_2,
        ),
        _ => (
            "corner",
            "Resize viewport",
            Cursor::ResizeNwse,
            std::f32::consts::FRAC_PI_4,
        ),
    };
    let x = if horizontal { w } else { 0.0 };
    let y = if vertical { h } else { 0.0 };
    let size = if horizontal && vertical {
        9.0
    } else {
        24.0_f32.min(w.min(h))
    };
    let bar = || {
        el().size(2.0, size)
            .radius(1.0)
            .fill(theme.text_muted.alpha(0.6))
    };
    el().key(format!("responsive-grip-{key}"))
        .absolute(x, y)
        .size(
            if horizontal { GUTTER } else { w },
            if vertical { GUTTER } else { h },
        )
        .cursor(cursor)
        .center()
        .label(label)
        .child(
            row()
                .gap(2.0)
                .rotate(angle)
                .child(bar())
                .child(bar())
                .inert(),
        )
        .on_drag(move |s: &mut AppState, drag, tx| {
            let Some(t) = s.browser.devtools_mut(id) else {
                return;
            };
            resize(tx);
            match drag.phase {
                Phase::Down => t.responsive.begin_drag(scale, available),
                Phase::Move | Phase::Up => {
                    let dx = if horizontal { drag.dx } else { 0.0 };
                    let dy = if vertical { drag.dy } else { 0.0 };
                    t.responsive
                        .resize([dx, dy], drag.phase == Phase::Up, drag.cancelled());
                }
            }
        })
}

pub(in crate::ui) fn view(
    state: &AppState,
    id: TabId,
    theme: &Theme,
    overlays: &mut Vec<El>,
    surface: Option<&crate::engine::Surface>,
    page: El,
) -> El {
    let r = &inspector(state, id).responsive;
    let [width, height] = memo::layout_size(STAGE).unwrap_or([400.0, 800.0]);
    let fit = r.fit([width - 2.0 * GUTTER, height - GUTTER]);
    let zoom = r.zoom.map_or(fit, |z| f32::from(z) / 100.0);
    let [w, h] = r.size.map(|n| n as f32 * zoom);
    let local = r.local_scale(state.browser.display_scale()) / state.browser.ui_zoom();
    let [lw, lh] = r.size.map(|n| n as f32 * local);
    let mut content = el()
        .absolute(0.0, 0.0)
        .size(lw, lh)
        .origin(0.0, 0.0)
        .scale(zoom / local)
        .scale_motion(Anim::INSTANT)
        .fill(theme.web_page());
    if let Some(surface) = surface {
        content = viewport::page_surface(content, surface, theme);
    }
    let frame = el()
        .key(FRAME)
        .size(w, h)
        .clip_rounded(0.0)
        .child(content.child(page))
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .border(1.0, theme.overlay_border)
                .inert(),
        );
    let mut device = el()
        .absolute(((width - w) / 2.0).max(GUTTER), 0.0)
        .size(w, h)
        .child(frame);
    for axis in [[true, false], [false, true], [true, true]] {
        device = device.child(grip(id, theme, [w, h], zoom, width - 2.0 * GUTTER, axis));
    }
    let stage = col()
        .key(STAGE)
        .w_full()
        .min_h(0.0)
        .h(0.0)
        .grow(1.0)
        .scroll_xy()
        .child(
            el().size((w + GUTTER * 2.0).max(width), h + GUTTER)
                .child(device),
        );
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .min_w(0.0)
        .instant_changes()
        .transition(Transition::none())
        .child(toolbar(state, id, theme, overlays, width, fit, zoom))
        .child(stage)
}
