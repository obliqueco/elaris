// SPDX-License-Identifier: GPL-3.0-only

//! Draws the passkey sheet to PNG, light and dark: each step at rest, and its motion frame by
//! frame as the engine's events arrive (the sheet coming up, a phone connecting, the success,
//! and the sheet leaving).
//!
//! Ignored by default, since it needs a GPU and writes files:
//!
//! ```sh
//! ELARIS_PASSKEY_SHOTS=/some/dir cargo test --locked passkey_screenshots -- --ignored
//! ```

use super::*;
use crate::passkey::PasskeyState;
use elaris::engine_api::PasskeyPrompt;
use elaris_ui::render::{Gpu, Offscreen, Renderer, write_png};

const SIZE: (f32, f32) = (900.0, 700.0);
const SCALE: f32 = 2.0;
const SITE: &str = "passkeys.example";

/// A QR code's three finder squares around a fixed scatter: enough to look like one.
fn qr_json() -> String {
    let size = 25;
    let finder = |c: usize, r: usize| {
        [(0, 0), (size - 7, 0), (0, size - 7)]
            .iter()
            .any(|&(x, y)| {
                let (dx, dy) = (c.wrapping_sub(x), r.wrapping_sub(y));
                dx < 7
                    && dy < 7
                    && (dx % 6 == 0 || dy % 6 == 0 || (2..5).contains(&dx) && (2..5).contains(&dy))
            })
    };
    let in_finder_zone = |c: usize, r: usize| {
        [(0, 0), (size - 8, 0), (0, size - 8)]
            .iter()
            .any(|&(x, y)| c.wrapping_sub(x) < 8 && r.wrapping_sub(y) < 8)
    };
    let modules: String = (0..size * size)
        .map(|i| {
            let (c, r) = (i % size, i / size);
            let dark = if in_finder_zone(c, r) {
                finder(c, r)
            } else {
                (c * 7 + r * 13 + c * r) % 5 < 2
            };
            if dark { '1' } else { '0' }
        })
        .collect();
    format!(r#""qr_code":{{"size":{size},"modules":"{modules}"}}"#)
}

pub(super) fn step(request_id: u64, json: &str) -> PasskeyPrompt {
    PasskeyPrompt::parse(request_id, &format!(r#"{{"rp_id":"{SITE}",{json}}}"#)).expect("a step")
}

fn code() -> PasskeyPrompt {
    step(
        1,
        &format!(
            r#""step":"security_key","action":"sign_in","phone":"shows_qr_code",{}"#,
            qr_json()
        ),
    )
}

fn phone(state: &str) -> PasskeyPrompt {
    step(
        1,
        &format!(
            r#""step":"security_key","action":"sign_in","phone":"{state}",{}"#,
            qr_json()
        ),
    )
}

/// The resting steps, by name.
fn resting() -> Vec<(&'static str, PasskeyPrompt)> {
    vec![
        ("code", code()),
        ("phone", phone("waiting_for_user")),
        ("bluetooth-off", phone("bluetooth_is_off")),
        (
            "key",
            step(
                2,
                r#""step":"security_key","action":"create_passkey","phone":null,"qr_code":null"#,
            ),
        ),
        (
            "pin",
            step(
                3,
                r#""step":"pin","reason":"security_key_wrong","shortest":4"#,
            ),
        ),
        (
            "new-pin",
            step(3, r#""step":"pin","reason":"new_browser_pin","shortest":6"#),
        ),
        (
            "choice",
            step(
                4,
                r#""step":"choice","choice":"account_or_security_key","options":["ada@passkeys.example","grace@passkeys.example","Use a security key"]"#,
            ),
        ),
        (
            "message",
            step(5, r#""step":"message","message":"phone_has_no_passkey""#),
        ),
        (
            "none",
            step(6, r#""step":"choice","choice":"account","options":[]"#),
        ),
    ]
}

/// Draws one runtime's frames. The renderer lives as long as the runtime: the runtime uploads
/// each glyph once, so a fresh renderer per frame would draw without text.
struct Camera<'a> {
    gpu: &'a Gpu,
    dir: &'a std::path::Path,
    renderer: Renderer,
    target: Offscreen,
    pixels: (u32, u32),
}

impl<'a> Camera<'a> {
    fn new(gpu: &'a Gpu, dir: &'a std::path::Path, size: (f32, f32)) -> Self {
        let (width, height) = ((size.0 * SCALE) as u32, (size.1 * SCALE) as u32);
        Self {
            gpu,
            dir,
            pixels: (width, height),
            renderer: Renderer::new(&gpu.device, elaris_ui::render::OFFSCREEN_FORMAT),
            target: Offscreen::new(&gpu.device, width, height),
        }
    }

    fn capture(&mut self, runtime: &mut elaris_ui::Runtime<AppState>, name: &str) {
        let (width, height) = self.pixels;
        self.renderer.render_runtime_to_offscreen(
            &self.gpu.device,
            &self.gpu.queue,
            &self.target,
            runtime,
        );
        let pixels = self.target.read(&self.gpu.device);
        write_png(
            &self.dir.join(format!("{name}.png")),
            width,
            height,
            &pixels,
        )
        .unwrap();
    }
}

/// A runtime over a new tab, and the tab the sheet belongs to.
pub(super) fn runtime(dark: bool) -> (elaris_ui::Runtime<AppState>, crate::tab::TabId) {
    runtime_at(dark, SIZE)
}

fn runtime_at(dark: bool, size: (f32, f32)) -> (elaris_ui::Runtime<AppState>, crate::tab::TabId) {
    let mut state = AppState::new(Some("elaris://newtab"));
    state.settings.glass_enabled = false;
    let tab = state.browser.active_tab().expect("a tab").id();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        size,
        elaris_ui::Env::new(dark, SCALE),
    );
    for _ in 0..60 {
        runtime.frame(0.016);
    }
    (runtime, tab)
}

/// Delivers what the engine reports for the tab and polls the prompt guards at `clock`, as the
/// app's poll does on the same commit.
pub(super) fn deliver(
    runtime: &mut elaris_ui::Runtime<AppState>,
    tab: crate::tab::TabId,
    clock: f64,
    prompt: Option<Option<PasskeyPrompt>>,
) {
    runtime.update(move |state, tx| {
        if let Some(prompt) = prompt {
            let page = state.browser.page_mut(tab).expect("the tab");
            PasskeyState::apply(&mut page.passkey, prompt);
        }
        crate::ui::permission_prompt::poll(state, clock, tx);
    });
}

/// Runs frames to `seconds` after the last event, capturing at each mark.
fn film(
    camera: &mut Camera,
    runtime: &mut elaris_ui::Runtime<AppState>,
    name: &str,
    marks: &[f64],
) {
    let mut elapsed = 0.0;
    runtime.frame(0.0);
    for &mark in marks {
        while elapsed + 1e-6 < mark {
            let dt = (mark - elapsed).min(1.0 / 120.0);
            runtime.frame(dt);
            elapsed += dt;
        }
        camera.capture(
            runtime,
            &format!("{name}-{:04}ms", (mark * 1000.0).round() as u32),
        );
    }
}

#[test]
#[ignore = "writes screenshots to $ELARIS_PASSKEY_SHOTS"]
fn passkey_screenshots() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("ELARIS_PASSKEY_SHOTS").expect("set ELARIS_PASSKEY_SHOTS to a folder"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let gpu = Gpu::headless();
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };

        let smallest = crate::ui::WINDOW_MIN_SIZE;
        let sizes = [("", SIZE), ("-min", smallest)];
        for (name, prompt) in resting() {
            for (suffix, size) in sizes {
                let (mut runtime, tab) = runtime_at(dark, size);
                deliver(&mut runtime, tab, 0.0, Some(Some(prompt.clone())));
                // Past the guard's arming, so the controls show as the user can use them.
                deliver(&mut runtime, tab, 1.0, None);
                for _ in 0..120 {
                    runtime.frame(0.016);
                }
                Camera::new(&gpu, &dir, size)
                    .capture(&mut runtime, &format!("rest-{name}{suffix}-{theme}"));
            }
        }

        // The ceremony end to end, as the engine reports it.
        let (mut runtime, tab) = runtime(dark);
        let mut camera = Camera::new(&gpu, &dir, SIZE);
        deliver(&mut runtime, tab, 0.0, Some(Some(code())));
        film(
            &mut camera,
            &mut runtime,
            &format!("1-enter-{theme}"),
            &[0.04, 0.1, 0.18, 0.3, 0.6],
        );
        deliver(&mut runtime, tab, 1.0, Some(Some(phone("connecting"))));
        film(
            &mut camera,
            &mut runtime,
            &format!("2-connect-{theme}"),
            &[0.06, 0.14, 0.25, 0.5],
        );
        deliver(
            &mut runtime,
            tab,
            2.0,
            Some(Some(phone("waiting_for_user"))),
        );
        film(
            &mut camera,
            &mut runtime,
            &format!("3-waiting-{theme}"),
            &[0.3],
        );
        deliver(
            &mut runtime,
            tab,
            3.0,
            Some(Some(step(1, r#""step":"succeeded""#))),
        );
        film(
            &mut camera,
            &mut runtime,
            &format!("4-success-{theme}"),
            &[0.08, 0.2, 0.32, 0.45, 0.6, 0.8, 1.2],
        );
        // The guard's clock passes the success's hold, and the sheet leaves on its own.
        deliver(
            &mut runtime,
            tab,
            3.0 + crate::ui::theme::PASSKEY_SUCCESS_SECONDS,
            None,
        );
        runtime.update(move |state, _| {
            let page = state.browser.page_mut(tab).expect("the tab");
            assert!(
                page.passkey.is_none(),
                "the succeeded sheet goes once it has shown its check"
            );
        });
        film(
            &mut camera,
            &mut runtime,
            &format!("5-leave-{theme}"),
            &[0.05, 0.12, 0.3],
        );
    }
}
