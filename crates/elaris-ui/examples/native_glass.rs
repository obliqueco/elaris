//! A native glass view over the parent window's GPU-rendered backdrop.

#[cfg(target_os = "macos")]
mod demo {
    use elaris_ui::{App, AppSpec, Color, Cx, El, Pixels, TextEdit, TextStyle, Transition, col, el, oklch, row, text, text_input};
    use std::sync::OnceLock;

    #[derive(Default)]
    struct State {
        open: bool,
        count: u32,
        note: TextEdit,
    }

    fn view(state: &State, cx: &mut Cx<State>) -> El {
        static FAVICON: OnceLock<Pixels> = OnceLock::new();
        let favicon = FAVICON.get_or_init(|| Pixels::from_rgba(16, 16, (0_i32..16 * 16)
            .flat_map(|i| {
                let (x, y) = (i % 16, i / 16);
                if (x - 8).pow(2) + (y - 8).pow(2) < 45 { [76, 132, 220, 255] } else { [0, 0, 0, 0] }
            }).collect()));
        let ink = if cx.system_dark() { Color::WHITE } else { Color::BLACK };
        let toggle = text(if state.open { "Hide glass" } else { "Show glass" })
            .key("toggle").padding(12.0).color(ink).role("button").focusable(true)
            .on_press_tx(|state: &mut State, tx| {
                state.open = !state.open;
                tx.focus(if state.open { "note" } else { "toggle" }, true);
            });
        let backdrop = row().grow(1.0).w_full().children((0..8).map(|i| {
            el().grow(1.0).h_full().fill(oklch(0.58, 0.15, i as f32 * 45.0))
        }));
        let card = state.open.then(|| cx.native_glass("glass", 24,
            col().absolute(80.0, 105.0).w(330.0 + (state.count % 2) as f32 * 60.0).padding(20.0).gap(12.0)
                .child(text("Native glass").color(ink))
                .child(row().w_full().padding(8.0).gap(10.0).radius(10.0)
                    .fill(oklch(0.58, 0.08, 250.0).alpha(0.24))
                    .child(el().size(18.0, 18.0).pixels(favicon))
                    .child(col().grow(1.0).min_w(0.0).gap(2.0)
                        .child(text("Elaris — a browser for the open web").color(ink))
                        .child(text("elarisbrowser.com / downloads").font(TextStyle::new(12.0, 400.0)).color(ink))))
                .child(text_input(&state.note, TextStyle::new(16.0, 400.0))
                    .key("note").single_line().color(ink).label("Note")
                    .on_edit(|state: &mut State| &mut state.note))
                .child(text("Increment").key("increment").padding(8.0).color(ink)
                    .role("button").focusable(true)
                    .on_press_tx(|state: &mut State, tx| {
                        state.count += 1;
                        tx.animated();
                    }))
                .child(el().key("meter").h(6.0).radius(3.0).fill(ink)
                    .w(180.0)
                    .opacity(if state.count.is_multiple_of(2) { 0.25 } else { 1.0 })
                    .transition(Transition::opacity()))
        ));
        let summary = state.open.then(|| cx.native_glass("summary", 16,
            col().absolute(400.0, 105.0).w(120.0).padding(12.0)
                .child(text(format!("Count: {}", state.count)).color(ink))
        ));
        col().w_full().h_full().child(toggle)
            .child(text(format!("Count: {}   Note: {}", state.count, state.note.text)).color(ink))
            .child(backdrop).children(card).children(summary)
    }

    pub(super) fn run() {
        App::new(AppSpec::new("Native glass prototype", (560.0, 420.0), State::default, view)).run();
    }

    #[cfg(test)]
    #[test]
    fn hosted_controls_update_parent_state() {
        let mut rt = elaris_ui::Runtime::new(
            State { open: true, ..State::default() }, view, (560.0, 420.0), elaris_ui::Env::default(),
        );
        rt.frame(0.0);
        let (x, y) = rt.find("increment").expect("hosted button is laid out");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.01);
        assert_eq!(rt.state.count, 1);

        let (x, y) = rt.find("note").expect("hosted editor is laid out");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.01);
        rt.ime(elaris_ui::Ime::Commit("日本".into()));
        rt.frame(0.01);
        assert_eq!(rt.state.note.text, "日本");
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    demo::run();
}
