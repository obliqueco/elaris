// SPDX-License-Identifier: GPL-3.0-only

//! Appearance: the page style, the window's material, font and motion. Where the tabs and
//! the address bar sit is in Tabs & sidebar.

#[cfg(test)]
mod tests;

use elaris_ui::tok::{space, type_};
use elaris_ui::{Drag, El, Key, Phase, col, el, row, text, text_input};

use crate::app::AppState;
use crate::platform::haptics::{self, Haptic};
use crate::ui::components::controls::settings_button;
use crate::ui::components::menu::Dropdown;
use crate::ui::customize::{PRESETS, selected_preset, swatch};
use crate::ui::internal::PageContext;
use crate::ui::theme;
use elaris_core::appearance::Accent;
use elaris_core::settings::{PageStyle, UI_SCALES};

use super::entry::Entry;
use super::row::{preference, setting, toggle};
use super::section;
use super::visual;

const SLIDER_HEIGHT: f32 = 22.0;
const SLIDER_TRACK: f32 = 18.0;
const SLIDER_KNOB: f32 = 16.0;
const SLIDER_TRAVEL: f32 = theme::PAGE_CONTROL_WIDTH - SLIDER_KNOB;

const PAGE_STYLE: Entry = Entry::new(
    "page-style",
    "Page style",
    "Add a border or let the page fill the window.",
)
.keywords(&["card", "rounded", "corners", "frame"]);
const FORCE_DARK: Entry = Entry::new(
    "force-dark",
    "Force dark mode on websites",
    "Darken sites that don’t have their own dark theme.",
)
.keywords(&["night", "dark", "theme", "invert"]);
const SPACE_COLOURS: Entry = Entry::new(
    "space-colours",
    "Space colours",
    "Choose colours for this Space’s window, menus and buttons.",
)
.keywords(&[
    "color",
    "accent",
    "blue",
    "highlight",
    "customize",
    "gradient",
]);
const SPACE_THEME: Entry = Entry::new(
    "space-theme",
    "Remove space theme",
    "Restore the default window effects for this Space.",
)
.keywords(&["reset", "customize", "tint", "blur", "grain"])
.when(|state| state.own_space_theme().is_some());
const GLASS: Entry = Entry::new(
    "glass",
    "Glass",
    "Show a blurred view of the desktop through the window.",
)
.keywords(&["blur", "translucent", "transparent", "vibrancy"])
.when(|_| theme::glass_supported());
#[cfg(not(elaris_ui = "linux"))]
const GLASS_STYLE: Entry = Entry::new(
    "glass-style",
    "Glass style",
    "Applies to the window and sidebar. Liquid Glass requires macOS 26 or later.",
)
.keywords(&["frosted", "liquid"])
.when(glass_style_shown);
const TRANSPARENCY: Entry = Entry::new(
    "glass-transparency",
    "Transparency",
    "Higher values show more of the desktop.",
)
.keywords(&["opacity", "tint", "glass"])
.when(glass_on);
const GRAIN: Entry = Entry::new(
    "grain",
    "Grain",
    "Add a subtle paper-like texture to the window.",
)
.keywords(&["noise", "texture"]);
const GRAIN_INTENSITY: Entry = Entry::new(
    "grain-intensity",
    "Grain intensity",
    "Higher values make the texture more visible.",
)
.keywords(&["noise", "strength"])
.when(grain_intensity_shown);
const UI_SCALE: Entry = Entry::new(
    "ui-scale",
    "UI scale",
    "Resize tabs, menus and controls without changing website zoom.",
)
.keywords(&["interface", "size", "scaling", "accessibility", "density"]);
const FONT: Entry = Entry::new(
    "font",
    "Interface font",
    "Change the font in tabs and menus without affecting websites.",
)
.keywords(&["typeface", "text", "family"]);
const REDUCE_MOTION: Entry = Entry::new(
    "reduce-motion",
    "Reduce motion",
    "Turn off most animations and transitions in Elaris.",
)
.keywords(&["animation", "transitions", "accessibility"]);

const COLOURS_DOT: f32 = 22.0;

/// The space's own colours, or the accent it uses without them, beside the way to change them.
fn space_colours(cx: &PageContext) -> El {
    let state = cx.state;
    let (colours, description) = match state.color_mix() {
        Some(mix) => {
            let description = match selected_preset(mix) {
                Some(index) => format!("This Space uses the {} preset.", PRESETS[index]),
                None => "This Space uses a custom mix.".into(),
            };
            (swatch(mix, COLOURS_DOT, cx.theme), description)
        }
        None => {
            let accent = state.accent();
            let description = match accent {
                Accent::Named(color) => format!("This Space uses the {} accent.", color.label()),
                Accent::Desktop(_) => "This Space uses the desktop accent.".into(),
            };
            let dot = el()
                .size(COLOURS_DOT, COLOURS_DOT)
                .radius(COLOURS_DOT / 2.0)
                .fill(theme::accent_of(accent));
            (dot, description)
        }
    };
    let remove = state.has_removable_accent().then(|| {
        settings_button("Remove Accent")
            .on_press(AppState::remove_space_accent)
            .build(&cx.kit)
            .key("space-accent-remove")
    });
    row()
        .gap(space::S2)
        .center_y()
        .child(colours.key("space-colours-swatch").a11y_hidden())
        .children(remove)
        .child(
            settings_button("Customize…")
                .on_press(AppState::open_customize)
                .build(&cx.kit)
                .description(description)
                .key("space-colours-customize"),
        )
}

fn glass_on(state: &AppState) -> bool {
    theme::glass_supported() && state.glass_owner().glass(state)
}

/// A space's own colours always tint the same glass.
#[cfg(not(elaris_ui = "linux"))]
fn glass_style_shown(state: &AppState) -> bool {
    glass_on(state) && state.own_space_theme().is_none_or(|mix| mix.noise_only)
}

fn grain_on(state: &AppState) -> bool {
    state.space_grain().0
}

/// A space theme's grain is off at 0%, so its slider stays: hiding it would end a drag to 0%.
fn grain_intensity_shown(state: &AppState) -> bool {
    grain_on(state) || state.own_space_theme().is_some()
}

pub(super) const ENTRIES: &[&Entry] = &[
    &SPACE_COLOURS,
    &UI_SCALE,
    &FONT,
    &REDUCE_MOTION,
    &SPACE_THEME,
    &GLASS,
    #[cfg(not(elaris_ui = "linux"))]
    &GLASS_STYLE,
    &TRANSPARENCY,
    &GRAIN,
    &GRAIN_INTENSITY,
    &PAGE_STYLE,
    &FORCE_DARK,
];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    vec![interface(cx), material(cx), page(cx)]
}

/// How the page sits in the window, drawn as miniature windows.
fn page(cx: &mut PageContext) -> El {
    let state = cx.state;
    let theme = cx.theme;
    let styles = PageStyle::ALL.iter().enumerate().map(|(index, &style)| {
        visual::option(
            theme,
            format!("page-style-{}", style.config_key()),
            style.label(),
            state.page_style() == style,
            (index, PageStyle::ALL.len()),
            visual::page_style_sketch(theme, style),
        )
        .disabled(state.connected_tabs())
        .on_press_tx(move |state: &mut AppState, tx| {
            state.set_page_style(style);
            tx.animated();
        })
    });
    let styles = visual::group("page-style-options", PAGE_STYLE.title, styles);
    section(
        "Websites",
        "Page borders and dark mode",
        theme,
        [
            visual::setting(cx, &PAGE_STYLE, state.connected_tabs().then_some("Connected tabs require edge-to-edge pages. Turn off “Connect tabs to the toolbar” in Tabs & sidebar to change the page style."), styles),
            preference(
                cx,
                &FORCE_DARK,
                |s| s.settings.force_dark,
                AppState::set_force_dark,
            ),
        ],
    )
}

/// Glass and its style and transparency. Elaris draws glass on macOS and on Linux compositors that
/// blur behind windows.
fn glass_rows(cx: &mut PageContext) -> Vec<El> {
    let state = cx.state;
    if !(GLASS.visible)(state) {
        return Vec::new();
    }
    let owner = state.glass_owner();
    let key = owner.key(GLASS.id);
    let glass = cx.switch(&key, GLASS.title, glass_on, move |state, next, tx| {
        if state.glass_owner() == owner {
            owner.set_glass(state, next);
            tx.animated();
        }
    });
    let mut rows = vec![toggle(cx, &GLASS, glass)];
    // The other glass settings only show through glass, so their rows leave while it is off.
    if glass_on(state) {
        // Compositor blur has one look, so the style choice is the Mac's alone.
        #[cfg(not(elaris_ui = "linux"))]
        if glass_style_shown(state) {
            rows.push(setting(cx, &GLASS_STYLE, glass_style(cx)));
        }
        let control = material_slider(
            cx,
            &TRANSPARENCY,
            "transparency-slider",
            move |state| owner.transparency(state),
            move |state, value| owner.set_transparency(state, value),
        );
        let control = control.key(owner.key("transparency"));
        rows.push(setting(cx, &TRANSPARENCY, control));
    }
    rows
}

/// Frosted or Liquid Glass.
#[cfg(not(elaris_ui = "linux"))]
fn glass_style(cx: &PageContext) -> El {
    use elaris_core::appearance::GlassStyle;

    elaris_ui_kit::SegmentedControl::new(
        &GlassStyle::ALL.map(GlassStyle::label),
        GlassStyle::ALL
            .iter()
            .position(|style| *style == cx.state.settings.glass_style),
    )
    .min_width(super::shell::control_width(cx))
    .label(GLASS_STYLE.title)
    .on_pick(|state: &mut AppState, index, _| state.set_glass_style(GlassStyle::ALL[index]))
    .build(&cx.kit)
}

/// What the window is made of: glass and grain, each with its strength while on.
fn material(cx: &mut PageContext) -> El {
    let state = cx.state;
    let mut rows = glass_rows(cx);
    let owner = state.grain_owner();
    let key = owner.key(GRAIN.id);
    let grain = cx.switch(&key, GRAIN.title, grain_on, move |state, next, tx| {
        if state.grain_owner() == owner {
            state.set_space_grain_enabled(next);
            tx.animated();
        }
    });
    rows.push(toggle(cx, &GRAIN, grain));
    if grain_intensity_shown(state) {
        let control = material_slider(
            cx,
            &GRAIN_INTENSITY,
            "grain-slider",
            move |state| owner.grain(state).1,
            move |state, value| owner.set_grain(state, value),
        );
        rows.push(setting(
            cx,
            &GRAIN_INTENSITY,
            control.key(owner.key("grain")),
        ));
    }
    if let Some(mix) = state.own_space_theme() {
        let reset = settings_button("Remove Space Theme")
            .on_press(|s: &mut AppState| s.set_space_theme(None))
            .build(&cx.kit);
        super::captioned_section(
            cx,
            "Window effects",
            &SPACE_THEME,
            Some(if mix.noise_only {
                "This Space uses its own grain. Grain changes below apply only here."
            } else if glass_on(state) {
                "This Space has its own colours. Changes below apply only here, and higher transparency also fades the colours."
            } else {
                "This Space has its own colours. Changes below apply only here."
            }),
            Some(reset),
            rows,
        )
    } else {
        let hint = if theme::glass_supported() {
            "Glass and grain"
        } else {
            "Texture"
        };
        section("Window effects", hint, cx.theme, rows)
    }
}

const FONT_SEARCH: &str = "settings-font-search";

fn interface(cx: &mut PageContext) -> El {
    let state = cx.state;
    let input = text_input(&state.font_search, type_::BODY)
        .key(FONT_SEARCH)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(cx.theme.text)
        .caret(cx.theme.text, cx.theme.selection)
        .no_focus_ring()
        .placeholder("Search fonts", cx.theme.text_muted)
        .label("Search fonts")
        .on_edit(|state: &mut AppState| &mut state.font_search)
        .on_input_key(|state: &mut AppState, event, _| {
            if event.key == Key::Escape {
                state.open_dropdown = None;
                true
            } else {
                false
            }
        });
    let search = row()
        .h(theme::FIELD_HEIGHT)
        .min_h(theme::FIELD_HEIGHT)
        .center_y()
        .px(theme::FIELD_PADDING)
        .radius(theme::FIELD_RADIUS)
        .continuous_corners()
        .fill(cx.theme.overlay_control)
        .child(input);
    let families = if state.open_dropdown == Some(AppState::FONT_PICKER) {
        state.font_choices()
    } else {
        vec![state.settings.font.clone()]
    };
    let scale = Dropdown::setting(UI_SCALE.id, UI_SCALE.title)
        .options(UI_SCALES.into_iter().map(|n| (n, format!("{n}%"))))
        .current(state.settings.ui_scale)
        .on_choose(AppState::set_ui_scale)
        .build(state, cx.theme, cx.overlays);
    let font = Dropdown::setting(AppState::FONT_PICKER, FONT.title)
        .options(families.into_iter().map(|family| (family.clone(), family)))
        .current(state.settings.font.clone())
        .search(search)
        .on_open(|state, tx| {
            state.prepare_font_picker();
            tx.focus_when_shown(FONT_SEARCH, false);
        })
        .on_choose(|state, family: String| state.set_font(&family))
        .build(state, cx.theme, cx.overlays);
    section(
        "Interface",
        "Colour, size, font and motion",
        cx.theme,
        [
            setting(cx, &SPACE_COLOURS, space_colours(cx)),
            setting(cx, &UI_SCALE, scale),
            setting(cx, &FONT, font),
            preference(
                cx,
                &REDUCE_MOTION,
                |s| s.settings.reduce_motion,
                AppState::set_reduce_motion,
            ),
        ],
    )
}

/// Writes a slider value, snapping once as it reaches either end.
fn set_with_haptic(
    state: &mut AppState,
    value: u8,
    get: impl Fn(&AppState) -> u8,
    set: impl Fn(&mut AppState, u8),
) {
    let before = get(state);
    set(state, value);
    if before != value && matches!(value, 0 | 100) {
        haptics::play(Haptic::Snap);
    }
}

/// A 0 through 100 slider for the value `get` reads from the state and `set` writes back.
fn material_slider(
    cx: &mut PageContext,
    entry: &Entry,
    key: &'static str,
    get: impl Fn(&AppState) -> u8 + Copy + 'static,
    set: impl Fn(&mut AppState, u8) + Copy + 'static,
) -> El {
    let theme = cx.theme;
    let value = get(cx.state).min(100);
    let position = SLIDER_KNOB / 2.0 + f32::from(value) / 100.0 * SLIDER_TRAVEL;
    let fallback = el()
        .size(theme::PAGE_CONTROL_WIDTH, SLIDER_HEIGHT)
        .radius(SLIDER_HEIGHT / 2.0)
        .on_step_limit(move |state: &mut AppState, end, _| {
            set_with_haptic(state, if end { 100 } else { 0 }, get, set);
        })
        .on_step(move |state: &mut AppState, steps, _| {
            let next = (i16::from(get(state)) + steps as i16).clamp(0, 100) as u8;
            set_with_haptic(state, next, get, set);
        })
        .on_drag(
            move |state: &mut AppState, drag: &mut Drag, _| match drag.phase {
                Phase::Down => {
                    drag.data = f32::from(get(state));
                    set(state, slider_value_at(drag.x));
                }
                Phase::Move => set_with_haptic(state, slider_value_at(drag.x), get, set),
                Phase::Up if drag.cancelled() => set(state, drag.data.clamp(0.0, 100.0) as u8),
                Phase::Up => {}
            },
        )
        .child(
            el().key("track")
                .absolute(0.0, (SLIDER_HEIGHT - SLIDER_TRACK) / 2.0)
                .size(theme::PAGE_CONTROL_WIDTH, SLIDER_TRACK)
                .radius(SLIDER_TRACK / 2.0)
                .fill(theme.overlay_control)
                .border(1.0, theme.separator),
        )
        .child(
            el().key("fill")
                .absolute(0.0, (SLIDER_HEIGHT - SLIDER_TRACK) / 2.0)
                .size(position + SLIDER_KNOB / 2.0, SLIDER_TRACK)
                .radius(SLIDER_TRACK / 2.0)
                .gradient(
                    theme.accent,
                    theme.accent.mix(elaris_ui::Color::WHITE, 0.23),
                ),
        )
        .child(
            el().key("knob")
                .absolute(
                    position - SLIDER_KNOB / 2.0,
                    (SLIDER_HEIGHT - SLIDER_KNOB) / 2.0,
                )
                .size(SLIDER_KNOB, SLIDER_KNOB)
                .radius(SLIDER_KNOB / 2.0)
                .fill(elaris_ui::Color::WHITE)
                .shadow(1.0, space::S1, theme.tab_active_shadow),
        );
    let slider = crate::ui::components::controls::percent_slider(
        cx.rune,
        theme,
        key,
        entry.title,
        value,
        fallback,
        move |state, value, _| set_with_haptic(state, value, get, set),
    );
    let percent = text(format!("{value}%"))
        .font(type_::LABEL)
        .color(theme.text_muted)
        .a11y_hidden();
    if cx.compact {
        col()
            .gap(theme::PAGE_ROW_COPY_GAP)
            .child(slider)
            .child(row().w_full().justify_end().child(percent))
    } else {
        row()
            .gap(space::S2)
            .center_y()
            .child(slider)
            .child(row().w(theme::FIELD_HEIGHT).justify_end().child(percent))
    }
}

/// The 0 through 100 value under a pointer `x` points from the slider's left edge.
fn slider_value_at(x: f32) -> u8 {
    (((x - SLIDER_KNOB / 2.0) / SLIDER_TRAVEL).clamp(0.0, 1.0) * 100.0).round() as u8
}
