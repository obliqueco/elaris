//! Drag a round native glass lens over a colourful backdrop.

#[cfg(target_os = "macos")]
mod demo {
    use elaris_ui::{App, AppSpec, Color, Cx, Drag, El, Phase, Tx, col, el, oklch, row};

    const RESTING_SIZE: f32 = 112.0;
    const HELD_SIZE: f32 = 156.0;

    #[derive(Default)]
    struct State {
        centre: [f32; 2],
        drag_origin: [f32; 2],
        held: bool,
    }

    fn view(state: &State, cx: &mut Cx<State>) -> El {
        let (width, height) = cx.window_size();
        let mut state_centre = state.centre;
        if state_centre == [0.0, 0.0] {
            state_centre = [width * 0.5, height * 0.5];
        }

        let backdrop = col().w_full().h_full().gap(0.0).children((0..8).map(|row_index| {
            row().grow(1.0).w_full().children((0..8).map(move |column_index| {
                let hue = (row_index * 43 + column_index * 19) as f32;
                el().grow(1.0).h_full().fill(oklch(0.62, 0.16, hue))
            }))
        }));

        let size = if state.held { HELD_SIZE } else { RESTING_SIZE };
        let lens = cx.native_glass(
            "lens",
            (HELD_SIZE * 0.5) as u32,
            el().key("lens-hit-area")
                .absolute(state_centre[0] - size * 0.5, state_centre[1] - size * 0.5)
                .size(size, size)
                // Keep the largest radius while the layout springs between sizes so the glass
                // stays circular on every intermediate frame.
                .radius(HELD_SIZE * 0.5)
                .fill(Color::WHITE.alpha(0.08))
                .shadow(8.0, 24.0, Color::BLACK.alpha(0.28))
                .on_drawn_layout(|state: &mut State, rect| {
                    if state.centre == [0.0, 0.0] {
                        state.centre = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
                    }
                })
                .on_drag(|state: &mut State, drag: &mut Drag, tx: &mut Tx| {
                    match drag.phase {
                        Phase::Down => {
                            state.drag_origin = state.centre;
                            state.held = true;
                        }
                        Phase::Move => {
                            state.centre = [state.drag_origin[0] + drag.dx, state.drag_origin[1] + drag.dy];
                        }
                        Phase::Up => {
                            if drag.cancelled() {
                                state.centre = state.drag_origin;
                            }
                            state.held = false;
                        }
                    }
                    tx.animated();
                }),
        );

        el().w_full().h_full().child(backdrop).child(lens)
    }

    pub(super) fn run() {
        App::new(AppSpec::new("Liquid glass lens", (720.0, 520.0), State::default, view)).run();
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    demo::run();
    #[cfg(not(target_os = "macos"))]
    eprintln!("The liquid glass lens example requires macOS.");
}
