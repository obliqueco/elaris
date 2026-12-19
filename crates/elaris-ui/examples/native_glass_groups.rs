//! Native AppKit glass grouping, proximity merging, and mixed Elaris content.

#[cfg(target_os = "macos")]
mod demo {
    use elaris_ui::{
        App, AppSpec, Color, Cx, El, GlassGroup, NativeButton, NativeSlider, NativeStyle,
        NativeValue, TextStyle, Transition, Tx, col, el, oklch, row, text,
    };

    struct State {
        distance: f64,
        expanded: bool,
        extra: bool,
        clicks: u32,
    }

    impl Default for State {
        fn default() -> Self {
            Self { distance: 180.0, expanded: false, extra: false, clicks: 0 }
        }
    }

    fn action(label: &'static str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
        text(label).padding(8.0).role("button").focusable(true).on_press_tx(f)
    }

    fn view(state: &State, cx: &mut Cx<State>) -> El {
        let ink = if cx.system_dark() { Color::WHITE } else { Color::BLACK };
        let backdrop = row().absolute(0.0, 0.0).w_full().h_full().children(
            (0..10).map(|index| el().grow(1.0).h_full().fill(oklch(0.64, 0.2, index as f32 * 36.0))),
        );

        let surface_a = cx.native_glass("merge-a", 28, el().size(68.0, 68.0)
            .center().child(text("A").font(TextStyle::new(24.0, 700.0)).color(ink)));
        let surface_b = cx.native_glass("merge-b", 28, el().size(68.0, 68.0)
            .center().child(text("B").font(TextStyle::new(24.0, 700.0)).color(ink)));
        let proximity = cx.native_glass_group(
            "proximity",
            GlassGroup::new().spacing(42.0).children([
                surface_a.absolute(24.0, 10.0),
                surface_b.absolute(24.0 + state.distance as f32, 10.0),
            ]),
        ).w_full().h(90.0);
        let slider_fallback = el().w(260.0).h(30.0).role("slider")
            .range_value(state.distance, 16.0, 240.0).range_step(1.0)
            .on_set_value(|s: &mut State, value, _| s.distance = value);
        let distance_slider = cx.native_view(
            "merge-distance",
            NativeSlider::new(state.distance.max(16.0)).range(16.0..=240.0)
                .fallback(slider_fallback).width(260.0).accessibility_label("Glass surface distance"),
        ).on_native_value_change(|s: &mut State, value| {
            if let NativeValue::Number(value) = value { s.distance = value; }
        });

        let nav_back = cx.native_view("nav-back", NativeButton::symbol("chevron.left").style(NativeStyle::Glass).width(36.0).height(36.0)
            .fallback(text("Back").padding(10.0)).accessibility_label("Back"))
            .on_press(|s: &mut State| s.clicks += 1);
        let nav_forward = cx.native_view("nav-forward", NativeButton::symbol("chevron.right").style(NativeStyle::Glass).width(36.0).height(36.0)
            .fallback(text("Forward").padding(10.0)).accessibility_label("Forward"))
            .on_press(|s: &mut State| s.clicks += 1);
        let nav_reload = cx.native_view("nav-reload", NativeButton::symbol("arrow.clockwise").style(NativeStyle::Glass).width(36.0).height(36.0)
            .fallback(text("Reload").padding(10.0)).accessibility_label("Reload"))
            .on_press(|s: &mut State| s.clicks += 1);
        let nav_row = row().gap(4.0).children([nav_back, nav_forward, nav_reload]);
        let navigation = cx.native_glass_group("navigation-group",
            GlassGroup::new().spacing(8.0).children([nav_row]));
        let independent_navigation = row().gap(8.0).children([
            cx.native_view("independent-back", NativeButton::symbol("chevron.left").style(NativeStyle::Glass).width(36.0).height(36.0)
                .accessibility_label("Independent back")),
            cx.native_view("independent-forward", NativeButton::symbol("chevron.right").style(NativeStyle::Glass).width(36.0).height(36.0)
                .accessibility_label("Independent forward")),
        ]);

        let expand_main = cx.native_view("expand-main", NativeButton::new("New tab").style(NativeStyle::Glass))
            .on_press(|s: &mut State| s.clicks += 1);
        let expand_extra = state.expanded.then(|| cx.native_view("expand-extra", NativeButton::new("New window").style(NativeStyle::Glass))
            .transition(Transition::offset(0.0, 12.0).combined(Transition::opacity()))
            .on_press(|s: &mut State| s.clicks += 1));
        let compact = cx.native_glass("expand-card", 20, col().gap(10.0).padding(14.0)
            .child(text("Quick actions").font(TextStyle::new(15.0, 600.0)).color(ink))
            .child(expand_main).children(expand_extra));
        let expansion = cx.native_glass_group("expansion-group", GlassGroup::new().spacing(20.0)
            .children([compact]));

        let dynamic_members = (0..(2 + usize::from(state.extra))).map(|index| {
                    cx.native_glass(
                        match index { 0 => "dynamic-0", 1 => "dynamic-1", _ => "dynamic-2" },
                        20,
                        el().size(52.0, 52.0).center()
                            .child(text(format!("{}", index + 1)).color(ink)),
                    ).absolute(16.0 + index as f32 * 66.0, 0.0)
                }).collect::<Vec<_>>();
        let dynamic = cx.native_glass_group("dynamic-group",
            GlassGroup::new().spacing(28.0).children(dynamic_members)).w_full().h(64.0);

        let mixed_button = cx.native_view("mixed-action", NativeButton::new("Native action")
            .style(NativeStyle::Glass).accessibility_label("Mixed panel action"))
            .on_press(|s: &mut State| s.clicks += 1);
        let mixed_surface = cx.native_glass("mixed-panel", 22, col().gap(8.0).padding(16.0)
            .child(text("Elaris text and AppKit control").font(TextStyle::new(16.0, 600.0)).color(ink))
            .child(text("The colourful GPU backdrop remains visible through the native material.").w_full().wrap().color(ink))
            .child(mixed_button));
        let mixed = cx.native_glass_group("mixed-group", GlassGroup::new().spacing(12.0)
            .children([mixed_surface.w(360.0)]));

        let independent_a = cx.native_glass("independent-a", 20, text("Independent group one").padding(14.0).color(ink));
        let independent_b = cx.native_glass("independent-b", 20, text("Independent group two").padding(14.0).color(ink));
        let groups = row().gap(16.0).children([
            cx.native_glass_group("independent-group-a", GlassGroup::new().spacing(34.0).children([independent_a])),
            cx.native_glass_group("independent-group-b", GlassGroup::new().spacing(34.0).children([independent_b])),
        ]);

        let actions = row().gap(8.0)
            .child(action(if state.expanded { "Collapse" } else { "Expand" }, |s, tx| { s.expanded = !s.expanded; tx.animated(); }))
            .child(action(if state.extra { "Remove surface" } else { "Add surface" }, |s, tx| { s.extra = !s.extra; tx.animated(); }));

        col().w_full().h_full().padding(24.0).gap(8.0).child(backdrop)
            .child(text("Native Glass Composition").font(TextStyle::new(26.0, 700.0)).color(ink))
            .child(text(format!("Native control activations: {}", state.clicks)).color(ink))
            .child(text("A · Move these independent glass surfaces together and apart").color(ink))
            .child(distance_slider).child(proximity)
            .child(text("B · Grouped native navigation and independent controls").color(ink))
            .child(navigation).child(independent_navigation)
            .child(text("C · Expand the component; D · change group membership").color(ink))
            .child(actions).child(expansion).child(dynamic)
            .child(text("E · Mixed AppKit and Elaris content").color(ink)).child(mixed)
            .child(text("F · Separate groups in one window").color(ink)).child(groups)
    }

    pub(super) fn run() {
        App::new(AppSpec::new("Native glass groups", (760.0, 940.0), State::default, view)).run();
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    demo::run();
}
