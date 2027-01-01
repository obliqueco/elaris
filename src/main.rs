// SPDX-License-Identifier: GPL-3.0-only

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod app;
mod browser;
mod engine;
use elaris::page_accessibility;
mod platform;
mod runtime;
mod shields;
mod ui;

pub(crate) use browser::{shortcuts, site_controls, tab};
pub(crate) use runtime::{
    clean_link, input, omnibox, passkey, profiles, startup_perf, storage, toast,
};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use elaris_core::perf;
use elaris_ui::{App, AppSpec, Chrome, WindowOptions, WindowSpec};

#[cfg(target_os = "macos")]
use platform::macos::{drag_overlay, menu};
#[cfg(elaris_ui = "macos")]
use platform::macos::{titlebar, window};

static FIRST_INTERACTIVE_UI_POLL: AtomicBool = AtomicBool::new(false);
static FIRST_UI_FRAME_DRAWN: AtomicBool = AtomicBool::new(false);

fn main() {
    startup_perf::start();
    #[cfg(debug_assertions)]
    let gallery = ui::gallery::requested();
    #[cfg(not(debug_assertions))]
    let gallery = false;
    // Linux launches a new process for every desktop activation or external link, and direct
    // macOS development runs bypass bundle handoff. Scope the instance by data and profile
    // directories so side-by-side runs stay independent.
    #[cfg(any(
        target_os = "linux",
        all(target_os = "macos", debug_assertions, feature = "ladybird-bridge")
    ))]
    if !gallery
        && !elaris_ui::is_headless()
        && let Ok(paths) = elaris_core::paths::Paths::resolve()
        && !claim_single_instance(&paths)
    {
        return;
    }
    // AppState opens this argument in the main window. Dispatching it again as an
    // external link would load and composite the same page in a second window.
    if let Some(page) = elaris_ui::extra_args().first() {
        elaris_ui::claim_launch_url(page);
    }
    elaris_ui::fast_exit(finish_shutdown);
    #[cfg(all(target_os = "macos", feature = "sparkle-test-feed", not(test)))]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--sparkle-fixture-probe")
    {
        let accepted = elaris_updater::sparkle::fixture_probe(
            env!("ELARIS_BUILD_VERSION"),
            env!("ELARIS_CHANNEL"),
        );
        std::process::exit(if accepted { 0 } else { 1 });
    }
    // Matches the desktop entry's id, so Linux desktops show Elaris's name and icon for its windows.
    #[cfg(target_os = "linux")]
    elaris_ui::set_app_id("org.elarisbrowser.Elaris");
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    platform::app_icon::install();
    let app = startup_perf::measure_once("application_setup", || {
        let mut spec = app_spec(app::AppState::default, false);
        if !gallery
            && elaris_ui::extra_args().is_empty()
            && let Ok(paths) = elaris_core::paths::Paths::resolve()
            && let Some(setup) = app::onboarding::Setup::detect(
                &paths,
                std::env::var_os("ELARIS_ONBOARDING").is_some_and(|value| value == "1"),
            )
        {
            spec.size = ui::theme::SETUP_SIZE;
            spec.min_size = Some(spec.size);
            #[cfg(elaris_ui = "macos")]
            if setup.launch.is_some() {
                spec.size = platform::macos::startup_overlay::window_size(spec.size);
            }
            configure_app(
                App::new(spec).init(move || {
                    let mut state = app::AppState::default();
                    state.setup = Some(setup);
                    state
                }),
                true,
            )
        } else {
            #[cfg(target_os = "linux")]
            let app = if !gallery
                && let Ok(paths) = storage::Paths::resolve()
                && let Some(size) = platform::window_size::WindowSize::load(&paths)
            {
                spec.size = size.normal;
                App::new(spec).maximized(size.maximized).init(move || {
                    let mut state = app::AppState::default();
                    state.window_size = Some(size);
                    state
                })
            } else {
                App::new(spec)
            };
            #[cfg(not(target_os = "linux"))]
            let app = App::new(spec);
            configure_app(app, false)
        }
    });
    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app.keep_running().release_gpu_when_closed();
        drag_overlay::install(&mut app);
        #[cfg(elaris_ui = "macos")]
        {
            platform::macos::customize::install(&mut app);
            platform::macos::folder_style::install(&mut app);
            platform::macos::space_icons::install(&mut app);
            platform::macos::site_controls::install(&mut app);
            platform::macos::site_prompt::install(&mut app);
        }
        app
    };
    let app_handle = app.handle();
    let app = app.on_ready(move |_| {
        #[cfg(target_os = "macos")]
        {
            menu::install(app_handle.clone());
            app_handle.update(|state, _| {
                platform::macos::dock_tag::set_enabled(state.settings.show_dock_tag);
            });
        }
        start_window_workers(app_handle.clone());
        if matches!(env!("ELARIS_CHANNEL"), "beta" | "stable") && !elaris_ui::is_headless() {
            let window = app_handle.clone();
            app_handle.update(move |state, _| state.check_for_upgrade(window));
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let wake_handle = app_handle.clone();
            app::termination::install(move || wake_handle.wake());
        }
    });
    app.run();
    finish_shutdown();
}

fn finish_shutdown() {
    if let Some(profiles) = &profiles::opened() {
        app::clear_browsing_data_on_quit(profiles);
    }
    // An approved update replaces this process with the new version, so the engine finishes first.
    engine::finish(|| {
        startup_perf::write_report();
        // Release the socket once files and engine are closed, before an update execs or a queued
        // relaunch claims it.
        elaris_ui::release_instance();
        #[cfg(all(target_os = "linux", feature = "linux-updates"))]
        app::linux_updates::finish();
    });
}

#[cfg(any(
    target_os = "linux",
    all(target_os = "macos", debug_assertions, feature = "ladybird-bridge")
))]
fn claim_single_instance(paths: &elaris_core::paths::Paths) -> bool {
    #[cfg(target_os = "linux")]
    elaris_ui::url_schemes(["http", "https"]);
    elaris_ui::single_instance(&single_instance_id(paths))
}

#[cfg(any(
    test,
    target_os = "linux",
    all(target_os = "macos", debug_assertions, feature = "ladybird-bridge")
))]
fn single_instance_id(paths: &elaris_core::paths::Paths) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let mut key = DefaultHasher::new();
    paths.application_dir.hash(&mut key);
    paths.profile_dir.hash(&mut key);
    let prefix = if cfg!(debug_assertions) {
        "elaris-dev"
    } else {
        "elaris"
    };
    format!("{prefix}-{:x}", key.finish())
}

fn app_spec(init: fn() -> app::AppState, mini: bool) -> AppSpec<app::AppState> {
    let (size, min_size) = if mini {
        (ui::theme::MINI_WINDOW_SIZE, ui::theme::MINI_WINDOW_MIN_SIZE)
    } else {
        (ui::theme::WINDOW_SIZE, ui::WINDOW_MIN_SIZE)
    };
    AppSpec {
        // Headless tooling has no native `on_ready`; connect workers there.
        setup: Some(app::setup_headless),
        poll: Some(|state, clock, tx| {
            let changed = perf::time(perf::Stage::PollWork, || app::poll(state, clock, tx));
            if !FIRST_INTERACTIVE_UI_POLL.swap(true, Ordering::Relaxed) {
                startup_perf::mark_once("first_interactive_ui_poll");
            }
            state.poll_setup(clock, tx) || changed
        }),
        on_key: Some(shortcuts::on_key),
        min_size: Some(min_size),
        ..AppSpec::new(app::APP_NAME, size, init, |state, cx| {
            perf::time(perf::Stage::BuildView, || ui::view(state, cx))
        })
    }
}

fn configure_app(app: App<app::AppState>, onboarding: bool) -> App<app::AppState> {
    let app = if onboarding { app.centered() } else { app };
    #[cfg(all(elaris_ui = "linux", not(target_os = "windows")))]
    let borderless = app::LinuxDecorations::current() == app::LinuxDecorations::Elaris;
    let app = app
        .on_key_capture(shortcuts::capture)
        .window_options(WindowOptions {
            transparent: true,
            #[cfg(all(elaris_ui = "linux", not(target_os = "windows")))]
            borderless,
            ..WindowOptions::default()
        })
        // The tab strip shares the native titlebar band. Rune owns window dragging so
        // AppKit does not steal a drag that started on a tab.
        .chrome(Chrome {
            traffic_lights: Some(ui::traffic_lights_origin()),
            drag_regions: true,
            ..Chrome::DEFAULT
        });
    #[cfg(all(elaris_ui = "linux", not(target_os = "windows")))]
    let app = if borderless {
        app.resize_edges(elaris_ui::ResizeEdges::Borderless)
    } else {
        app
    };
    #[cfg(elaris_ui = "macos")]
    let app = app.titlebar(ui::theme::native_titlebar(ui::theme::HEADER_HEIGHT, 0.0));
    #[cfg(target_os = "macos")]
    let app = app.macos_window(elaris_ui::MacWindowOptions::default().prefer_display_rate(true));
    // Keep the custom frame for resizing and Snap. The view reveals its caption on hover.
    #[cfg(target_os = "windows")]
    let app = if app::LinuxDecorations::current() == app::LinuxDecorations::Elaris {
        app.titlebar(elaris_ui::Titlebar::new(ui::theme::HEADER_HEIGHT).controls(false))
    } else {
        app
    };
    #[cfg(elaris_ui = "linux")]
    let app = {
        let app_handle = app.handle();
        app.on_window(move |window| {
            startup_perf::mark_once("native_window_created");
            #[cfg(target_os = "linux")]
            engine::wayland::start_for(window);
            let retained_window = window.clone();
            let register_handle = app_handle.clone();
            register_handle.update(move |state, _| {
                app::register_window(state.window_id, retained_window);
            });
        })
    };
    #[cfg(all(target_os = "windows", feature = "ladybird-bridge"))]
    let app = {
        let app_handle = app.handle();
        let mut last_display = None;
        app.on_frame_encoded(move |frame| {
            let Some(refresh_rate) = frame.refresh_hz() else {
                return;
            };
            let display = elaris::engine_api::DisplayMetadata {
                id: frame.display_id(),
                refresh_rate,
            };
            if last_display != Some(display) {
                last_display = Some(display);
                app_handle.update(move |state, _| state.browser.set_display(display));
            }
        })
    };
    #[cfg(elaris_ui = "macos")]
    let app = {
        let app_handle = app.handle();
        app.on_window(move |window| {
            startup_perf::mark_once("native_window_created");
            window::install(window, onboarding);
            titlebar::install(window);
            let retained_window = window.clone();
            app_handle.update(move |state, _| {
                if state.browser.display_id().is_none()
                    && let Some(display) = titlebar::display_metadata(&retained_window)
                {
                    state.browser.set_display(display);
                }
                app::register_window(state.window_id, retained_window);
            });
        })
    };
    #[cfg(target_os = "linux")]
    let app = app.on_open_args(app::AppState::open_launch_args);
    app.modifier_keys()
        .on_frame_drawn(|_| {
            perf::frame_drawn();
            if !FIRST_UI_FRAME_DRAWN.swap(true, Ordering::Relaxed) {
                startup_perf::mark_once("first_ui_frame_drawn");
            }
        })
        .on_ime(ui::viewport::ime)
        .on_focus(app::on_window_focus)
        .on_window_geometry(app::AppState::on_window_geometry)
        .on_close_request(app::AppState::close_requested)
        .on_accessibility_active(|state, active, _| state.browser.set_accessibility(active))
        .on_accessibility_action(|state, request, _| {
            state.browser.accessibility_action(&request);
        })
        .on_close(app::window_closed)
        .on_quit(app::shut_down)
        .on_reopen(app::on_reopen)
        .on_open_url(app::open_external_url)
}

fn start_window_workers(handle: elaris_ui::AppHandle<app::AppState>) {
    let wake_handle = handle.clone();
    let app_handle = handle.clone();
    let waker: elaris_ui::Waker = Arc::new(move || wake_handle.wake());
    #[cfg(target_os = "macos")]
    let menu_handle = handle.clone();
    handle.update(move |state, _| {
        app::register_app_handle(state.window_id, app_handle);
        app::start_workers(state, waker);
        #[cfg(target_os = "macos")]
        menu::register_window(state.window_id, menu_handle);
        restore_additional_windows(state);
    });
}

fn restore_additional_windows(state: &mut app::AppState) {
    for session in state.take_restored_windows() {
        if let Some(window) = state.new_window_from_session(session) {
            queue_browser_window(window, None);
        }
    }
}

/// Queues a full browser window in Rune's current event loop turn.
pub(crate) fn open_browser_window() {
    queue_browser_window(app::AppState::new_window(), None);
}

/// Queues a private browser window in Rune's current event loop turn.
#[cfg(target_os = "macos")]
pub(crate) fn open_private_browser_window() {
    queue_browser_window(app::AppState::new_private_window(), None);
}

fn queue_browser_window(
    state: app::AppState,
    placement: Option<platform::desktop_drag::Placement>,
) -> (elaris_ui::WindowHandle, elaris_ui::AppHandle<app::AppState>) {
    let key = format!("elaris-window-{}", state.window_id);
    let window_id = state.window_id;
    let mini = state.is_mini();
    let app = configure_app(
        App::new(app_spec(app::AppState::new_window, mini)).init(move || state),
        false,
    );
    #[cfg(target_os = "macos")]
    let app = app.keep_running().release_gpu_when_closed();
    let handle = app.handle();
    let workers = handle.clone();
    let mut placement = placement;
    let app = app.on_ready(move |window| {
        if let Some(placement) = placement.take() {
            placement.apply(window);
        }
        start_window_workers(workers.clone());
    });
    let native = elaris_ui::open_window(WindowSpec::from_app(key, app));
    app::register_window(window_id, native.clone());
    native.open();
    (native, handle)
}

#[cfg(test)]
mod tests {
    use super::single_instance_id;
    use elaris_core::paths::{Paths, Platform};
    use std::path::Path;

    #[test]
    fn single_instance_id_separates_data_and_profile_directories() {
        let home = Path::new("/home/tester");
        let release =
            Paths::resolve_with(Platform::Linux, None, Some(home), None, None, None, false)
                .unwrap();
        let release_again =
            Paths::resolve_with(Platform::Linux, None, Some(home), None, None, None, false)
                .unwrap();
        let dev =
            Paths::resolve_with(Platform::Linux, None, Some(home), None, None, None, true).unwrap();
        let custom_profile = Paths::resolve_with(
            Platform::Linux,
            None,
            Some(home),
            None,
            None,
            Some(Path::new("/tmp/other-profile")),
            false,
        )
        .unwrap();

        let id = single_instance_id(&release);
        assert_eq!(id, single_instance_id(&release_again));
        assert_ne!(id, single_instance_id(&dev));
        assert_ne!(id, single_instance_id(&custom_profile));
        // Flatpak XDG_RUNTIME_DIR is `/run/user/<uid>/app/org.elarisbrowser.Elaris` (~44 bytes);
        // keep the socket filename well within Linux's 107-byte `sun_path` limit.
        assert!(
            format!("/run/user/1000/app/org.elarisbrowser.Elaris/rune-instance-{id}.sock").len()
                <= 107
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_single_instance_hands_off_and_releases_per_data_dir() {
        use super::claim_single_instance;
        use std::io::{BufRead, BufReader, Read, Write};
        use std::process::{Command, Stdio};

        const ROLE: &str = "ELARIS_SINGLE_INSTANCE_TEST_ROLE";
        if let Ok(role) = std::env::var(ROLE) {
            let paths = Paths::resolve().expect("test paths");
            match role.as_str() {
                "holder" => {
                    assert!(claim_single_instance(&paths), "first process must claim");
                    let mut out = std::io::stdout();
                    writeln!(out, "READY").unwrap();
                    out.flush().unwrap();
                    let mut buf = Vec::new();
                    let _ = std::io::stdin().read_to_end(&mut buf);
                    elaris_ui::release_instance();
                }
                "contender" => {
                    assert!(
                        !claim_single_instance(&paths),
                        "second process for the same data dir must hand off"
                    );
                }
                "independent" => {
                    assert!(
                        claim_single_instance(&paths),
                        "a separate data dir must claim its own instance"
                    );
                    elaris_ui::release_instance();
                }
                other => panic!("unexpected test role: {other}"),
            }
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let runtime_dir = dir.path().join("runtime");
        let data_a = dir.path().join("data-a");
        let data_b = dir.path().join("data-b");
        std::fs::create_dir_all(&runtime_dir).unwrap();
        let exe = std::env::current_exe().unwrap();
        let test_name = "tests::linux_single_instance_hands_off_and_releases_per_data_dir";

        let child = |role: &str, data: &Path| {
            let mut command = Command::new(&exe);
            command
                .args(["--exact", test_name, "--nocapture"])
                .env(ROLE, role)
                .env("XDG_RUNTIME_DIR", &runtime_dir)
                .env("ELARIS_DATA_DIR", data)
                .env_remove("ELARIS_LADYBIRD_PROFILE_DIR");
            command
        };
        let mut holder = child("holder", &data_a)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(holder.stdout.take().unwrap());
        let mut ready = false;
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 0 {
            if line.trim() == "READY" {
                ready = true;
                break;
            }
            line.clear();
        }
        assert!(ready, "holder did not claim the socket");

        let holder_paths = Paths::resolve_with(
            Platform::Linux,
            Some(&data_a),
            None,
            None,
            None,
            None,
            cfg!(debug_assertions),
        )
        .unwrap();
        let socket = runtime_dir.join(format!(
            "rune-instance-{}.sock",
            single_instance_id(&holder_paths)
        ));
        assert!(
            socket.exists(),
            "holder must bind the single-instance socket"
        );

        let contender = child("contender", &data_a)
            .arg("https://example.com/")
            .status()
            .unwrap();
        assert!(contender.success());

        let independent = child("independent", &data_b).status().unwrap();
        assert!(independent.success());

        drop(holder.stdin.take());
        assert!(holder.wait().unwrap().success());
        assert!(!socket.exists(), "release_instance must unlink the socket");

        let reclaimed = child("independent", &data_a).status().unwrap();
        assert!(reclaimed.success());
    }
}
