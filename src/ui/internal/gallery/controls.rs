// SPDX-License-Identifier: GPL-3.0-only

use super::{AppState, Gallery, PALETTES, PageContext, SCENES, SKIES, theme, widgets};
use elaris_ui::{El, row, text, tok::space};
use elaris_ui_kit::{Button, Progress, ProgressCircle, SegmentedControl, Slider, TextInput};

const WIDTH: f32 = theme::PAGE_CONTROL_WIDTH;

#[derive(Clone, Copy)]
enum Sample {
    Palette,
    Sky,
    Scene,
    Light,
    Stars,
    Count,
    Title,
    Next,
    Level,
    Gauge,
}

impl Sample {
    fn mount(self, cx: &mut PageContext, id: &str, fallback: El) -> El {
        let key = format!("gallery-{}-{id}", cx.side);
        #[cfg(target_os = "macos")]
        if cx.state.gallery.native {
            let scheme = if cx.theme.dark {
                elaris_ui::ColorScheme::Dark
            } else {
                elaris_ui::ColorScheme::Light
            };
            let view = self
                .swift(&cx.state.gallery, fallback)
                .tint(cx.theme.accent)
                .color_scheme(scheme);
            let element = cx.rune.native_view(key, view);
            return match self {
                Self::Palette => element.on_native_message(|s: &mut AppState, message| {
                    if let Ok(index) = message.parse() {
                        s.gallery.select_palette(index);
                    }
                }),
                Self::Title => element.on_native_message(|s: &mut AppState, title| {
                    s.gallery.title.replace_text(&title);
                }),
                Self::Next | Self::Level | Self::Gauge => element,
                _ => element.on_native_value_change(move |s: &mut AppState, value| {
                    use elaris_ui::NativeValue::*;
                    match (self, value) {
                        (Self::Sky, Selection(index)) => s.gallery.sky = index,
                        (Self::Scene, Selection(index)) => s.gallery.scene = index,
                        (Self::Light, Number(value)) => s.gallery.light = value as f32,
                        (Self::Stars, Boolean(on)) => s.gallery.stars = on,
                        (Self::Count, Number(value)) => s.gallery.count = value as usize,
                        _ => {}
                    }
                }),
            };
        }
        fallback.key(key)
    }

    #[cfg(target_os = "macos")]
    fn swift(self, g: &Gallery, fallback: El) -> elaris_ui::SwiftView {
        use elaris_ui::SwiftView;
        let level = f64::from(g.light) / 100.0;
        let view = match self {
            Self::Palette => {
                return SwiftView::custom("GalleryPalette", g.palette.to_string(), fallback);
            }
            Self::Sky => SwiftView::segmented("Time of day", SKIES, g.sky),
            Self::Scene => SwiftView::menu("Landscape", SCENES, g.scene),
            Self::Light => SwiftView::slider("Light", f64::from(g.light), 0.0..=100.0),
            Self::Stars => SwiftView::toggle("", g.stars).accessibility_label("Show stars"),
            Self::Count => SwiftView::stepper(g.star_count(), g.count as f64, 1.0..=24.0, 1.0),
            Self::Title => SwiftView::text_field("Scene name", &g.title.text),
            Self::Next => SwiftView::button("Next Scene")
                .with_symbol("arrow.right")
                .style(elaris_ui::NativeStyle::Standard),
            Self::Level => SwiftView::progress("Light", level),
            Self::Gauge => SwiftView::gauge(format!("{:.0}%", g.light), level)
                .accessibility_label("Light level"),
        };
        view.fallback(fallback)
    }
}

pub(super) fn next(cx: &mut PageContext) -> El {
    let button = Button::new("Next Scene").build(&cx.kit);
    Sample::Next
        .mount(cx, "next", button)
        .size(122.0, 32.0)
        .on_press(Gallery::next)
}

fn choice(
    cx: &PageContext,
    label: &str,
    items: &[&str],
    index: usize,
    pick: fn(&mut Gallery, usize),
) -> El {
    SegmentedControl::new(items, Some(index))
        .min_width(WIDTH)
        .label(label)
        .on_pick(move |s: &mut AppState, index, _| pick(&mut s.gallery, index))
        .build(&cx.kit)
}

pub(super) fn appearance(cx: &mut PageContext) -> El {
    let g = &cx.state.gallery;
    let palette = choice(cx, "Palette", &PALETTES, g.palette, Gallery::select_palette);
    let sky = choice(cx, "Time of day", &SKIES, g.sky, |g, i| g.sky = i);
    let slider = Slider::new(format!("light-{}", cx.side), g.light)
        .range(0.0..=100.0)
        .width(WIDTH)
        .label("Light")
        .hide_label()
        .on_change(|s: &mut AppState, value, _| s.gallery.light = value)
        .build(&cx.kit);
    let colors = if g.native {
        "Custom SwiftUI view"
    } else {
        "Rune segmented control"
    };
    let palette_detail = format!("{colors} · {}", PALETTES[g.palette]);
    let value = format!("Slider · {:.0}%", g.light);
    let palette = Sample::Palette
        .mount(cx, "palette", palette)
        .size(WIDTH, 36.0);
    let sky = Sample::Sky.mount(cx, "sky", sky).size(WIDTH, 28.0);
    let slider = Sample::Light.mount(cx, "light", slider).size(WIDTH, 28.0);
    widgets::rows(
        cx.theme,
        [
            widgets::setting(cx, "Palette", &palette_detail, palette),
            widgets::setting(cx, "Time of day", "Segmented control", sky),
            widgets::setting(cx, "Light", &value, slider),
        ],
    )
}

fn stepper(cx: &PageContext) -> El {
    let g = &cx.state.gallery;
    let minus = Button::new("−")
        .help("Remove a star")
        .disabled(!g.stars || g.count == 1)
        .on_press(|s: &mut AppState| s.gallery.count = (s.gallery.count - 1).max(1))
        .build(&cx.kit);
    let plus = Button::new("+")
        .help("Add a star")
        .disabled(!g.stars || g.count == 24)
        .on_press(|s: &mut AppState| s.gallery.count = (s.gallery.count + 1).min(24))
        .build(&cx.kit);
    row().gap(space::S2).center_y().justify_center().children([
        minus,
        text(g.star_count()).color(cx.theme.text),
        plus,
    ])
}

pub(super) fn details(cx: &mut PageContext) -> El {
    let g = &cx.state.gallery;
    let field = TextInput::new(&g.title)
        .label("Scene name")
        .placeholder("Scene name")
        .on_edit(|s: &mut AppState| &mut s.gallery.title)
        .build(&cx.kit);
    let menu = choice(cx, "Landscape", &SCENES, g.scene, |g, i| g.scene = i);
    let toggle = cx.state.switch_drag.switch(
        &cx.kit,
        "stars",
        "Show stars",
        g.stars,
        true,
        |s: &mut AppState, _| s.gallery.stars = !s.gallery.stars,
    );
    let step = stepper(cx);
    let disabled = !g.stars;
    let menu_label = if g.native {
        "Menu picker"
    } else {
        "Segmented control"
    };
    let field = Sample::Title.mount(cx, "name", field).size(WIDTH, 30.0);
    let menu = Sample::Scene.mount(cx, "scene", menu).size(WIDTH, 28.0);
    let toggle = Sample::Stars.mount(cx, "stars", toggle).size(56.0, 26.0);
    let step = Sample::Count
        .mount(cx, "count", step)
        .size(152.0, 30.0)
        .disabled(disabled);
    widgets::rows(
        cx.theme,
        [
            widgets::setting(cx, "Scene name", "Text field", field),
            widgets::setting(cx, "Landscape", menu_label, menu),
            widgets::switch_setting(cx, "Show stars", "Toggle", toggle),
            widgets::setting(cx, "Star count", "Stepper · 1 to 24", step),
        ],
    )
}

pub(super) fn meters(cx: &mut PageContext) -> El {
    let fraction = cx.state.gallery.light / 100.0;
    let bar = Progress::new(Some(fraction)).build(&cx.kit).label("Light");
    let gauge = ProgressCircle::new(fraction)
        .label("Light")
        .size(32.0)
        .build(&cx.kit);
    let meters = row()
        .center_y()
        .gap(space::S3)
        .child(
            Sample::Level
                .mount(cx, "progress", bar)
                .size(WIDTH - 60.0, 24.0),
        )
        .child(Sample::Gauge.mount(cx, "gauge", gauge).size(44.0, 44.0));
    widgets::rows(
        cx.theme,
        [widgets::setting(
            cx,
            "Light level",
            "Progress bar and gauge",
            meters,
        )],
    )
}
