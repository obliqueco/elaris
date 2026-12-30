// SPDX-License-Identifier: GPL-3.0-only

use crate::app::AppState;
use crate::ui::theme;
use elaris_ui::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use elaris_ui::{Color, Cx, El, Env, Key, KeyEvent, Mods, Runtime, Transition, el, row};

const SIZE: (u32, u32) = (960, 640);
const STRIPE: f32 = 8.0;

/// The omnibox over black and white stripes, on a desktop that can blur.
fn over_stripes(state: &AppState, cx: &mut Cx<AppState>) -> El {
    theme::follow_compositor_blur(true);
    let theme = theme::for_settings(&state.settings, cx.system_dark());
    let stripes = (0..SIZE.0 / STRIPE as u32).map(|index| {
        let color = [Color::BLACK, Color::WHITE][index as usize % 2];
        el().w(STRIPE).h_full().fill(color)
    });
    el().w_full()
        .h_full()
        .child(
            row()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .transition(Transition::none())
                .children(stripes),
        )
        .child(super::view(state, cx, &theme, true))
}

/// How far apart the darkest and lightest pixels of a line are, in linear light.
fn contrast(pixels: &[u8], y: f32) -> f32 {
    let line = y as usize * SIZE.0 as usize;
    let light = |x: usize| {
        let value = f32::from(pixels[(line + x) * 4 + 1]) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let (low, high) = (320..640)
        .map(light)
        .fold((1.0_f32, 0.0_f32), |(a, b), v| (a.min(v), b.max(v)));
    high - low
}

/// Reads the pixels of every frame as the glass panel opens and closes. What shows through it may
/// only be as sharp as the part of it still missing.
#[test]
#[ignore = "requires a GPU"]
fn the_panel_blurs_what_is_behind_it_while_it_opens_and_closes() {
    let gpu = Gpu::headless();
    for dark in [true, false] {
        let mut state = AppState::new(None);
        state.settings.glass_enabled = true;
        let size = (SIZE.0 as f32, SIZE.1 as f32);
        let mut window = Runtime::new(state, over_stripes, size, Env::new(dark, 1.0));
        window.frame(0.0);
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, SIZE.0, SIZE.1);
        let mut partial = 0;
        for step in 0..100 {
            match step {
                0 => window.update(|state, tx| {
                    tx.animated();
                    crate::app::open_new_tab_omnibox(state, tx);
                }),
                50 => {
                    window.key(KeyEvent {
                        key: Key::Escape,
                        mods: Mods::default(),
                    });
                }
                _ => {}
            }
            window.frame(1.0 / 120.0);
            let Some(([_, y, _, _], shown)) = window.presented("omnibox-panel") else {
                assert!(step >= 50, "missing at {step}");
                continue;
            };
            renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut window);
            let pixels = target.read(&gpu.device);
            let page = contrast(&pixels, 40.0);
            // Above the text, inside the panel's own padding.
            let through = contrast(&pixels, y + 8.0);
            assert!(page > 0.3, "the stripes show around the panel: {page}");
            assert!(
                through <= (1.0 - shown) * page + 0.02,
                "dark {dark}, frame {step}: {through} of {page} shows through at {shown}"
            );
            partial += usize::from(shown > 0.05 && shown < 0.95);
        }
        assert!(partial > 10, "only {partial} frames were part way");
    }
}
