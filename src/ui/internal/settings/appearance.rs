// SPDX-License-Identifier: GPL-3.0-only

//! Appearance: the page style, the window's material, font and motion. Where the tabs and
//! the address bar sit is in Tabs & sidebar.

#[cfg(test)]
mod tests;

use elaris_core::appearance::{Accent, AccentColor};
use elaris_ui::tok::{space, type_};
use elaris_ui::{Drag, El, Key, Phase, col, el, row, text, text_input};

use crate::app::{AppState, GrainOwner};
use crate::platform::haptics::{self, Haptic};
use crate::ui::components::menu::Dropdown;
use crate::ui::internal::PageContext;
use crate::ui::theme::{self, Theme};
use elaris_core::settings::PageStyle;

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
const ACCENT: Entry = Entry::new(
    "accent-colour",
    "Accent colour",
    "Each space can use its own colour for buttons and switches.",
)
.keywords(&["color", "highlight", "blue"]);
const SPACE_THEME: Entry = Entry::new(
    "space-theme",
    "Remove space theme",
    "Use the profile’s window effects in this space.",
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
.when(glass_on);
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

const ACCENT_SWATCH_SIZE: f32 = (theme::PAGE_CONTROL_WIDTH
    - ACCENT_GAP * (AccentColor::ALL.len() - 1) as f32)
    / AccentColor::ALL.len() as f32;
const ACCENT_DOT_SIZE: f32 = 20.0;
const ACCENT_GAP: f32 = space::S1;

fn accent_color_control(selected: Accent, theme: &Theme) -> El {
    let mut choices = row()
        .key("accent-colour-options")
        .role("radiogroup")
        .label(ACCENT.title)
        .focus_group()
        .w(theme::PAGE_CONTROL_WIDTH)
        .gap(ACCENT_GAP)
        .center_y();

    for (index, accent) in AccentColor::ALL.into_iter().enumerate() {
        let is_selected = theme.wash.is_none() && selected == Accent::Named(accent);
        let mut choice = el()
            .key(format!("accent-colour-{}", accent.config_key()))
            .role("radio")
            .label(accent.label())
            .help(accent.label())
            .focusable(true)
            .focus_selected(is_selected)
            .checked(is_selected)
            .position_in_set(index + 1, AccentColor::ALL.len())
            .size(ACCENT_SWATCH_SIZE, ACCENT_SWATCH_SIZE)
            .radius(ACCENT_SWATCH_SIZE / 2.0)
            .center()
            .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
            .hover(theme.hover)
            .press(theme.press)
            .on_press(move |state: &mut AppState| state.set_accent_color(accent))
            .child(
                el().key("swatch")
                    .size(ACCENT_DOT_SIZE, ACCENT_DOT_SIZE)
                    .radius(ACCENT_DOT_SIZE / 2.0)
                    .fill(theme::accent_color(accent))
                    .a11y_hidden(),
            );
        if is_selected {
            choice = choice.border(2.0, theme.accent);
        }
        choices = choices.child(choice);
    }

    choices
}
fn glass_on(state: &AppState) -> bool {
    theme::glass_supported() && state.settings.glass_enabled
}

fn grain_on(state: &AppState) -> bool {
    state.space_grain().0
}

/// A space theme's grain is off at 0%, so its slider stays: hiding it would end a drag to 0%.
fn grain_intensity_shown(state: &AppState) -> bool {
    grain_on(state) || state.own_space_theme().is_some()
}

pub(super) const ENTRIES: &[&Entry] = &[
    &ACCENT,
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
    vec![
        interface(cx),
        material(cx),
        page(cx),
        super::row::related(cx, &["settings-layout", "settings-sites"]),
    ]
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
            visual::setting(cx, &PAGE_STYLE, state.connected_tabs().then_some("Connected tabs require edge-to-edge pages. To change this, go to Tabs & sidebar → Tab style and choose Separate."), styles, PageStyle::ALL.len()),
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
    let glass = cx.switch(GLASS.id, GLASS.title, glass_on, |state, next, tx| {
        state.set_glass_enabled(next);
        tx.animated();
    });
    let mut rows = vec![toggle(cx, &GLASS, glass)];
    // The other glass settings only show through glass, so their rows leave while it is off.
    if glass_on(state) {
        // Compositor blur has one look, so the style choice is the Mac's alone.
        #[cfg(not(elaris_ui = "linux"))]
        rows.push(setting(cx, &GLASS_STYLE, glass_style(cx)));
        let control = material_slider(
            cx,
            &TRANSPARENCY,
            "transparency-slider",
            |state| 100u8.saturating_sub(state.settings.tint_opacity),
            |state, value| state.set_tint_opacity(100u8.saturating_sub(value)),
        );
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
    let grain = cx.switch(GRAIN.id, GRAIN.title, grain_on, |state, next, tx| {
        state.set_space_grain_enabled(next);
        tx.animated();
    });
    rows.push(toggle(cx, &GRAIN, grain));
    if grain_intensity_shown(state) {
        let owner = state.grain_owner();
        // A held drag follows a rebuilt control at the same path. A new owner ends it.
        let key = match owner {
            GrainOwner::Space(id) => format!("grain-space-{}", id.raw()),
            GrainOwner::Profile(id) => format!("grain-profile-{}", id.raw()),
        };
        let control = material_slider(
            cx,
            &GRAIN_INTENSITY,
            "grain-slider",
            move |state| owner.get(state).1,
            move |state, value| owner.set(state, value),
        );
        rows.push(setting(cx, &GRAIN_INTENSITY, control.key(key)));
    }
    if let Some(mix) = state.own_space_theme() {
        let reset = crate::ui::components::controls::settings_button("Remove Space Theme")
            .on_press(|s: &mut AppState| s.set_space_theme(None))
            .build(&cx.kit);
        super::captioned_section(
            cx,
            "Window effects",
            &SPACE_THEME,
            Some(if mix.noise_only {
                "This space uses its own grain instead of the profile default. Grain changes below apply only here."
            } else {
                "This space uses its own tint and blur instead of the profile defaults. Grain changes below apply only here."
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
        "Colour, font and motion",
        cx.theme,
        [
            setting(
                cx,
                &ACCENT,
                accent_color_control(cx.state.accent(), cx.theme),
            ),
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
