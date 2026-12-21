// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::paths::Paths;
use elaris_ui::Tx;
use std::{fs, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    Welcome,
    Look,
    Preferences,
    Bookmarks,
    DefaultBrowser,
}

/// A browser import shown as its logo handing bookmarks over to Elaris.
pub(crate) struct Transfer {
    pub source: elaris_bookmark_import::Source,
    started: Option<f64>,
    /// Seconds since the import began.
    pub elapsed: f32,
    /// When the outcome showed, in `elapsed` seconds: once the read finished and the hand-over
    /// had run for at least [`TRANSFER_MIN_SECONDS`].
    pub landed: Option<f32>,
}

/// The hand-over always plays this long, so a fast read still reads as a transfer.
pub(crate) const TRANSFER_MIN_SECONDS: f32 = 1.4;
/// How long the arrival or the failure plays after landing.
pub(crate) const TRANSFER_LAND_SECONDS: f32 = 1.2;

pub(crate) struct Setup {
    pending: Option<PathBuf>,
    pub step: Step,
    pub progress: f32,
    started: Option<f64>,
    intro: bool,
    pub finishing: bool,
    pub transfer: Option<Transfer>,
    /// Whether finishing setup asks to make Elaris the default browser.
    pub make_default: bool,
    /// An explicit opt-in for the next browser import only.
    pub include_history: bool,
    /// Whether the last move went back a step, so the new one enters from the other side.
    pub back: bool,
}

impl Setup {
    // Check before storage creates the history database. A pending file keeps
    // interrupted launches eligible even after the first preference is saved.
    pub fn detect(paths: &Paths, replay: bool) -> Option<Self> {
        let pending = Self::pending_file(paths);
        if pending.is_none() && !replay {
            return None;
        }
        // Read the browser icons while the welcome plays, so the import step opens without a stall.
        crate::ui::components::browser_logo::preload();
        Some(Self {
            pending,
            step: Step::Welcome,
            progress: 0.,
            started: None,
            intro: true,
            finishing: false,
            transfer: None,
            make_default: true,
            include_history: false,
            back: false,
        })
    }

    // A replay on an existing profile must not schedule another first run.
    fn pending_file(paths: &Paths) -> Option<PathBuf> {
        let pending = paths.application_dir.join("setup.pending");
        if !pending.exists() {
            if [
                &paths.history_file,
                &paths.session_file,
                &paths.config_file,
                &paths.bookmarks_file,
                &paths.passport_file,
            ]
            .iter()
            .any(|p| p.exists())
            {
                return None;
            }
            fs::create_dir_all(&paths.application_dir).ok()?;
            fs::File::create_new(&pending).ok()?;
        }
        Some(pending)
    }

    pub fn animate(&mut self, clock: f64, reduced: bool, tx: &mut Tx) -> bool {
        if self.progress >= 1. {
            return false;
        }
        if self.intro && self.started.is_none() {
            tx.add_font(include_bytes!("../../assets/fonts/allo/AlloVariable.ttf").as_slice());
        }
        let duration = if self.finishing {
            crate::ui::theme::SETUP_EXIT_SECONDS
        } else if self.intro {
            1.8
        } else {
            crate::ui::theme::SETUP_STEP_SECONDS
        };
        self.progress = if reduced {
            1.
        } else {
            ((clock - *self.started.get_or_insert(clock)) as f32 / duration).clamp(0., 1.)
        };
        if self.progress < 1. {
            // Pace the first-run animation to the display instead of spinning the UI thread.
            tx.wake_after(std::time::Duration::from_millis(16));
        }
        true
    }

    /// How far the browser has assembled behind the closing setup, or `None` outside the exit.
    pub fn entrance(&self) -> Option<f32> {
        self.finishing.then_some(self.progress)
    }

    pub fn intro(&self) -> bool {
        self.intro && self.progress < 1.
    }
}

impl super::AppState {
    pub(crate) fn poll_setup(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let reduced = self.reduced_motion();
        let Some(setup) = self.setup.as_mut() else {
            return false;
        };
        let mut changed = setup.animate(clock, reduced, tx);
        if setup.step == Step::Bookmarks && !crate::ui::components::browser_logo::loaded() {
            tx.wake_after(std::time::Duration::from_millis(100));
            changed = true;
        }
        if let Some(transfer) = setup.transfer.as_mut() {
            let running = self.bookmark_import.running.is_some();
            transfer.elapsed = (clock - *transfer.started.get_or_insert(clock)) as f32;
            if transfer.landed.is_none()
                && !running
                && (reduced || transfer.elapsed >= TRANSFER_MIN_SECONDS)
            {
                transfer.landed = Some(transfer.elapsed);
            }
            let settled = transfer
                .landed
                .is_some_and(|at| reduced || transfer.elapsed >= at + TRANSFER_LAND_SECONDS);
            if !settled {
                tx.wake_after(std::time::Duration::from_millis(16));
                changed = true;
            }
        }
        if setup.finishing && setup.progress >= 1. {
            let should_ask_default = setup.make_default && self.default_browser != Some(true);
            self.setup = None;
            if should_ask_default {
                self.make_default_browser();
            }
        }
        changed
    }

    /// Imports `source` and shows it flying into Elaris.
    pub(crate) fn setup_import(&mut self, source: elaris_bookmark_import::Source, tx: &mut Tx) {
        if self.bookmark_import.running.is_some() {
            return;
        }
        let Some(setup) = self.setup.as_mut() else {
            return;
        };
        let include_history = std::mem::take(&mut setup.include_history);
        setup.transfer = Some(Transfer {
            source,
            started: None,
            elapsed: 0.,
            landed: None,
        });
        self.import_browser_data(source, include_history);
        if !self.reduced_motion() {
            tx.animated();
            tx.motion(crate::ui::theme::SETUP_TRANSFER_FLIGHT);
        }
        tx.wake_after(std::time::Duration::ZERO);
    }

    /// Back from a finished transfer to the list of browsers.
    pub(crate) fn setup_import_another(&mut self, tx: &mut Tx) {
        if self.bookmark_import.running.is_some() {
            return;
        }
        if let Some(setup) = self.setup.as_mut() {
            setup.transfer = None;
        }
        self.bookmark_import.status = None;
        if !self.reduced_motion() {
            tx.animated();
            tx.motion(crate::ui::theme::SETUP_TRANSFER_FLIGHT);
        }
    }

    pub(crate) fn setup_step(&mut self, next: Option<Step>, tx: &mut Tx) {
        let reduced = self.reduced_motion();
        if self.setup.as_ref().is_none_or(|setup| setup.finishing) {
            return;
        }
        if next == Some(Step::DefaultBrowser) {
            self.refresh_default_browser();
        }
        let Some(setup) = self.setup.as_mut() else {
            return;
        };
        if let Some(step) = next {
            // The setup clock drives the entrance. Rune’s default crossfade would
            // superimpose the previous page on the new controls.
            tx.instant();
            setup.back = step < setup.step;
            setup.step = step;
            setup.intro = false;
            setup.started = None;
            setup.progress = 0.;
            tx.wake_after(std::time::Duration::ZERO);
        } else {
            if let Some(path) = &setup.pending
                && let Err(error) = fs::remove_file(path)
            {
                elaris_core::log::error!("setup", "Cannot finish setup: {error}");
            }
            if reduced {
                let should_ask_default = setup.make_default && self.default_browser != Some(true);
                self.setup = None;
                tx.instant();
                if should_ask_default {
                    self.make_default_browser();
                }
            } else {
                setup.intro = false;
                setup.finishing = true;
                setup.started = None;
                setup.progress = 0.;
                tx.animated();
                tx.motion(crate::ui::theme::SIDEBAR_TOGGLE);
                tx.wake_after(std::time::Duration::ZERO);
            }
            tx.set_window_size_limits(Some(crate::ui::WINDOW_MIN_SIZE), None);
            #[cfg(elaris_ui = "macos")]
            if let Some(window) = super::native_window(self.window_id) {
                crate::platform::macos::window::finish_setup(&window);
            }
            tx.set_resize_anchor(elaris_ui::ResizeAnchor::Center);
            // Keep the native resize separate from the onboarding fade. Animating both in one
            // transaction composites the outgoing overlay over the newly sized window.
            tx.resize_window_instant(crate::ui::theme::AFTER_SETUP_SIZE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_lands_after_the_read_and_the_minimum_hand_over() {
        let mut state = crate::app::AppState::new(None);
        state.settings.reduce_motion = false;
        state.setup = Some(Setup {
            pending: None,
            step: Step::Bookmarks,
            progress: 1.,
            started: None,
            intro: false,
            finishing: false,
            transfer: Some(Transfer {
                source: elaris_bookmark_import::Source::Chrome,
                started: None,
                elapsed: 0.,
                landed: None,
            }),
            make_default: true,
            include_history: false,
            back: false,
        });
        let landed = |state: &crate::app::AppState| {
            state
                .setup
                .as_ref()
                .unwrap()
                .transfer
                .as_ref()
                .unwrap()
                .landed
        };
        let mut tx = Tx::default();
        state.bookmark_import.running = Some("Chrome".to_owned());
        state.poll_setup(0., &mut tx);
        state.poll_setup(2., &mut tx);
        assert_eq!(landed(&state), None, "still reading");
        state.bookmark_import.running = None;
        state.poll_setup(2.1, &mut tx);
        assert!(landed(&state).is_some_and(|at| (at - 2.1).abs() < 1e-3));

        // A read that finishes at once still plays the minimum hand-over.
        let transfer = state.setup.as_mut().unwrap().transfer.as_mut().unwrap();
        (transfer.started, transfer.landed) = (None, None);
        state.poll_setup(10., &mut tx);
        state.poll_setup(10.5, &mut tx);
        assert_eq!(landed(&state), None);
        state.poll_setup(10. + f64::from(TRANSFER_MIN_SECONDS), &mut tx);
        assert!(landed(&state).is_some());
    }

    #[test]
    fn exit_keeps_setup_mounted_during_expansion_unless_motion_is_reduced() {
        for reduced in [false, true] {
            let mut state = crate::app::AppState::new(None);
            state.settings.reduce_motion = reduced;
            state.setup = Some(Setup {
                pending: None,
                step: Step::Bookmarks,
                progress: 1.,
                started: None,
                intro: false,
                finishing: false,
                transfer: None,
                make_default: false,
                include_history: false,
                back: false,
            });
            let mut tx = Tx::default();
            state.setup_step(None, &mut tx);
            assert_eq!(state.setup.is_none(), reduced);
            state.poll_setup(0., &mut tx);
            state.poll_setup(0.3, &mut tx);
            assert_eq!(state.setup.is_some(), !reduced);
            state.poll_setup(1.8, &mut tx);
            assert!(state.setup.is_none());
        }
    }

    #[test]
    fn setup_resumes_until_completed_and_skips_existing_installations() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::resolve_with(
            elaris_core::paths::Platform::Linux,
            Some(dir.path()),
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();
        let setup = Setup::detect(&paths, false).unwrap();
        assert!(!setup.include_history);
        fs::write(&paths.history_file, []).unwrap();
        assert!(Setup::detect(&paths, false).is_some());
        fs::remove_file(setup.pending.unwrap()).unwrap();
        assert!(Setup::detect(&paths, false).is_none());
        let replay = Setup::detect(&paths, true).unwrap();
        assert!(replay.pending.is_none());
        assert!(!replay.include_history);
        assert!(Setup::detect(&paths, false).is_none());
    }

    fn setup_at(step: Step) -> Setup {
        Setup {
            pending: None,
            step,
            progress: 1.,
            started: None,
            intro: false,
            finishing: false,
            transfer: None,
            make_default: true,
            include_history: false,
            back: false,
        }
    }

    #[test]
    fn escape_skips_setup_without_asking_to_become_default_browser() {
        let mut state = crate::app::AppState::new(None);
        state.settings.reduce_motion = false;
        state.setup = Some(setup_at(Step::Look));
        let mut tx = Tx::default();
        let escape = elaris_ui::KeyEvent {
            key: elaris_ui::Key::Escape,
            mods: elaris_ui::Mods::default(),
        };
        assert!(crate::shortcuts::on_key(&mut state, &escape, &mut tx));
        let setup = state.setup.as_ref().unwrap();
        assert!(setup.finishing);
        assert!(!setup.make_default);

        let mut state = crate::app::AppState::new(None);
        state.settings.reduce_motion = false;
        let mut committed = setup_at(Step::DefaultBrowser);
        committed.finishing = true;
        state.setup = Some(committed);
        assert!(crate::shortcuts::on_key(&mut state, &escape, &mut tx));
        assert!(state.setup.as_ref().unwrap().make_default);
    }

    #[test]
    fn tab_during_setup_reaches_focus_traversal() {
        let mut state = crate::app::AppState::new(None);
        state.setup = Some(setup_at(Step::Welcome));
        let mut tx = Tx::default();
        let tab = elaris_ui::KeyEvent {
            key: elaris_ui::Key::Tab,
            mods: elaris_ui::Mods::default(),
        };
        assert!(!crate::shortcuts::on_key(&mut state, &tab, &mut tx));
        assert!(state.setup.as_ref().unwrap().step == Step::Welcome);
    }
}
