// SPDX-License-Identifier: GPL-3.0-only

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use elaris_updater::{Channel, Failure, Operation, Release, Service, State};

pub(super) struct Preview {
    service: Service,
    failure: Option<Failure>,
    automatic_downloads: bool,
    automatic_checks: bool,
}

fn shared() -> &'static Mutex<Preview> {
    static PREVIEW: OnceLock<Mutex<Preview>> = OnceLock::new();
    PREVIEW.get_or_init(|| {
        Mutex::new(Preview {
            service: Service::new(
                env!("ELARIS_BUILD_VERSION")
                    .parse()
                    .expect("valid package version"),
                Channel::Alpha,
                std::env::var_os("ELARIS_UPDATE_PREVIEW").is_some(),
            ),
            failure: None,
            automatic_downloads: false,
            automatic_checks: true,
        })
    })
}

pub(super) fn state() -> State {
    shared().lock().unwrap().service.state().clone()
}

pub(super) fn preferences() -> (bool, bool) {
    let preview = shared().lock().unwrap();
    (preview.automatic_checks, preview.automatic_downloads)
}

pub(super) fn toggle(checks: bool) {
    let mut preview = shared().lock().unwrap();
    if checks {
        preview.automatic_checks = !preview.automatic_checks;
    } else {
        preview.automatic_downloads = !preview.automatic_downloads;
        if preview.automatic_downloads
            && let Some(token) = preview.service.download(false)
        {
            std::thread::spawn(move || download(token, 0));
        }
    }
    drop(preview);
    wake();
}

fn release() -> Release {
    let mut version: elaris_updater::Version = env!("ELARIS_BUILD_VERSION")
        .parse()
        .expect("valid package version");
    version.patch += 1;
    version.pre = "alpha.1".parse().expect("valid preview prerelease");
    version.build = Default::default();
    Release {
        version,
        channel: Channel::Alpha,
        notes: "Preview release with browser stability improvements.".into(),
        size: Some(100),
    }
}

pub(crate) fn start() {
    static START: OnceLock<()> = OnceLock::new();
    START.get_or_init(|| {
        let Ok(scenario) = std::env::var("ELARIS_UPDATE_PREVIEW") else {
            return;
        };
        let mut preview = shared().lock().unwrap();
        preview.automatic_checks = scenario != "manual";
        preview.automatic_downloads = scenario == "automatic";
        if !preview.automatic_checks {
            return;
        }
        preview.failure = match scenario.as_str() {
            "download-failure" => Some(Failure::Download),
            "verification-failure" => Some(Failure::Verification),
            "preparation-failure" | "read-only" => Some(Failure::ReadOnly),
            "failed" => Some(Failure::Installation),
            _ => None,
        };
        let Some(token) = preview.service.check() else {
            return;
        };
        let candidate = (scenario != "up-to-date").then(release);
        preview.service.checked(token, Ok(candidate));
        if matches!(
            scenario.as_str(),
            "automatic" | "downloading" | "verifying" | "ready"
        ) && let Some(operation) = preview.service.download(false)
        {
            let initial = match scenario.as_str() {
                "verifying" | "ready" => 100,
                "downloading" => 45,
                _ => 0,
            };
            preview.service.progress(operation, initial);
            if scenario == "verifying" || scenario == "ready" {
                preview.service.downloaded(operation);
            }
            if scenario == "ready" {
                preview.service.verified(operation, Ok(()));
                preview.service.prepared(operation, Ok(()));
            } else {
                std::thread::spawn(move || download(operation, initial));
            }
        }
    });
    wake();
}

pub(super) fn activate() {
    let mut preview = shared().lock().unwrap();
    match preview.service.state() {
        State::Available(_) => {
            if let Some(token) = preview.service.download(true) {
                std::thread::spawn(move || download(token, 0));
            }
        }
        State::Ready(_) => install(&mut preview),
        State::Failed(_) => {
            if let Some(check) = preview.service.check() {
                preview.service.checked(check, Ok(Some(release())));
                if let Some(token) = preview.service.download(true) {
                    std::thread::spawn(move || download(token, 0));
                }
            }
        }
        State::Idle | State::UpToDate => {
            if let Some(token) = preview.service.check() {
                std::thread::spawn(move || {
                    pause();
                    change(|preview| preview.service.checked(token, Ok(Some(release()))));
                    change(|preview| {
                        if preview.automatic_downloads
                            && let Some(token) = preview.service.download(false)
                        {
                            std::thread::spawn(move || download(token, 0));
                        }
                    });
                });
            }
        }
        _ => {}
    }
    drop(preview);
    wake();
}

fn download(token: Operation, initial: u64) {
    for bytes in (initial + 5..=100).step_by(5) {
        std::thread::sleep(Duration::from_millis(120));
        change(|preview| preview.service.progress(token, bytes));
    }
    let failed = change(|preview| {
        if preview.failure == Some(Failure::Download) {
            preview.failure = None;
            preview.service.download_failed(token, Failure::Download);
            true
        } else {
            preview.service.downloaded(token);
            false
        }
    });
    if failed {
        return;
    }
    pause();
    change(|preview| {
        let result = take_failure(preview, Failure::Verification);
        preview.service.verified(token, result);
    });
    pause();
    change(|preview| {
        let result = take_failure(preview, Failure::ReadOnly);
        preview.service.prepared(token, result);
        if preview.service.restart_requested() {
            install(preview);
        }
    });
}

fn install(preview: &mut Preview) {
    if let Some(token) = preview.service.install() {
        std::thread::spawn(move || {
            pause();
            change(|preview| {
                let result = take_failure(preview, Failure::Installation);
                preview.service.installed(token, result);
            });
        });
    }
}

fn take_failure(preview: &mut Preview, failure: Failure) -> Result<(), Failure> {
    if preview.failure == Some(failure) {
        preview.failure = None;
        Err(failure)
    } else {
        Ok(())
    }
}

fn pause() {
    std::thread::sleep(Duration::from_millis(900));
}

fn change<T>(update: impl FnOnce(&mut Preview) -> T) -> T {
    let result = update(&mut shared().lock().unwrap());
    wake();
    result
}

static REVISION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

fn wake() {
    REVISION.fetch_add(1, Ordering::Release);
    crate::engine::wake_all_windows();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppState;
    use elaris_ui::{Env, Runtime, col};

    #[test]
    fn sidebar_click_runs_shared_preview_and_retry_recovers() {
        {
            let mut preview = shared().lock().unwrap();
            preview.service = Service::new(
                env!("ELARIS_BUILD_VERSION").parse().unwrap(),
                Channel::Alpha,
                true,
            );
            preview.failure = Some(Failure::Verification);
            let operation = preview.service.check().unwrap();
            preview.service.checked(operation, Ok(Some(release())));
        }
        let view = |state: &AppState, _: &mut elaris_ui::Cx<AppState>| {
            let theme = crate::ui::theme::for_settings(&Default::default(), false);
            col().children(crate::ui::updates::indicator(
                &theme,
                true,
                &state.update_outline_trim,
            ))
        };
        let mut first = Runtime::new(
            AppState::new(None),
            view,
            (220.0, 100.0),
            Env::new(false, 1.0),
        );
        let mut second = Runtime::new(
            AppState::new(None),
            view,
            (220.0, 100.0),
            Env::new(false, 1.0),
        );
        first.frame(0.0);
        second.frame(0.0);

        let click = |window: &mut Runtime<AppState>, time| {
            let button = window
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("sidebar-update"))
                .unwrap();
            let [x, y, width, height] = button.rect;
            let (x, y) = (x + width / 2.0, y + height / 2.0);
            window.pointer_down(x, y);
            window.pointer_up(x, y);
            window.frame(time);
        };
        click(&mut first, 0.0);
        assert!(matches!(state(), State::Downloading { .. }));
        second.update(|_, _| {});
        second.frame(0.1);
        assert!(second.elements().iter().any(|element| {
            element.key.as_deref() == Some("sidebar-update")
                && element.label.as_deref() == Some("Updating Elaris…")
        }));
        wait_for(|state| matches!(state, State::Failed(Failure::Verification)));
        first.update(|_, _| {});
        first.frame(4.0);
        click(&mut first, 4.0);
        wait_for(|state| matches!(state, State::UpToDate));

        first.update(|_, _| {});
        first.frame(12.0);
        assert!(
            !first
                .elements()
                .iter()
                .any(|element| element.key.as_deref() == Some("sidebar-update"))
        );
    }

    fn wait_for(expected: impl Fn(&State) -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(12);
        loop {
            let current = state();
            if expected(&current) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "last update state: {current:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
