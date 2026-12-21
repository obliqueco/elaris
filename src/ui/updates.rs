// SPDX-License-Identifier: GPL-3.0-only

//! Native About status and sidebar entry point for application updates.

use elaris_ui::tok::type_;
use elaris_ui::{El, Live, text};
use elaris_ui_kit::{Button, ButtonVariant, Progress};
use elaris_updater::{Failure, State};

use crate::ui::components::widgets;
use crate::ui::internal::PageContext;
use crate::ui::theme::{self, Theme};

pub(crate) fn section(cx: &PageContext) -> El {
    let state = state();
    let title = status(&state);
    let mut rows = vec![
        text(format!("{} · {}", env!("ELARIS_BUILD_VERSION"), channel()))
            .font(type_::LABEL)
            .color(cx.theme.text_muted)
            .wrap(),
        text(title).font(type_::BODY).color(cx.theme.text).wrap(),
    ];
    #[cfg(all(
        target_os = "macos",
        feature = "sparkle",
        not(all(feature = "update-preview", debug_assertions))
    ))]
    if let Some(date) = elaris_updater::sparkle::last_check() {
        let elapsed = date.elapsed().unwrap_or_default().as_secs();
        let summary = match elapsed / 3600 {
            0 => "Last checked within the past hour".to_owned(),
            1 => "Last checked an hour ago".to_owned(),
            hours => format!("Last checked {hours} hours ago"),
        };
        rows.push(text(summary).font(type_::LABEL).color(cx.theme.text_muted));
    }
    #[cfg(all(
        target_os = "linux",
        feature = "linux-updates",
        not(all(feature = "update-preview", debug_assertions))
    ))]
    if let Some(date) = crate::app::linux_updates::last_check() {
        let hours = date.elapsed().unwrap_or_default().as_secs() / 3600;
        let summary = if hours == 0 {
            "Last checked within the past hour".to_owned()
        } else {
            format!("Last checked {hours} hours ago")
        };
        rows.push(text(summary).font(type_::LABEL).color(cx.theme.text_muted));
    }
    let release = match &state {
        State::Available(release)
        | State::Preparing(release)
        | State::Verifying(release)
        | State::Ready(release)
        | State::Downloading { release, .. } => Some(release),
        _ => None,
    };
    if let Some(release) = release {
        let summary = if release.notes.is_empty() {
            format!("Version {}", release.version)
        } else {
            format!("{} · {}", release.version, release.notes)
        };
        rows.push(
            text(summary)
                .font(type_::BODY)
                .color(cx.theme.text_muted)
                .wrap(),
        );
    }
    if let State::Downloading { bytes, release } = &state {
        let fraction = release
            .size
            .filter(|size| *size != 0)
            .map(|size| *bytes as f32 / size as f32);
        rows.push(if let Some(fraction) = fraction {
            Progress::new(Some(fraction))
                .label(title)
                .show_value()
                .build(&cx.kit)
        } else {
            text("Download size unavailable")
                .font(type_::LABEL)
                .color(cx.theme.text_muted)
        });
    }
    if release.is_some()
        || (cfg!(any(
            all(target_os = "macos", feature = "sparkle"),
            all(target_os = "linux", feature = "linux-updates")
        )) && state == State::Unsupported
            && env!("ELARIS_CHANNEL") != "alpha")
    {
        let (label, url) = if release.is_some() {
            (
                "Release notes",
                "https://github.com/obliqueco/elaris/releases",
            )
        } else {
            ("Download Elaris", "https://www.elarisbrowser.com/downloads")
        };
        rows.push(
            Button::new(label)
                .on_press_tx(move |_: &mut crate::app::AppState, tx| {
                    let _ = tx.open_url(url);
                })
                .build(&cx.kit),
        );
    }
    if actionable(&state) {
        let action = match state {
            State::Available(_) => "Download and restart",
            State::Ready(_) => "Restart to update",
            State::Failed(_) => "Retry update",
            _ => "Check for updates",
        };
        rows.push(action_button(action, ButtonVariant::Neutral, true).build(&cx.kit));
    }
    #[cfg(any(
        all(feature = "update-preview", debug_assertions),
        all(target_os = "linux", feature = "linux-updates"),
        all(target_os = "macos", feature = "sparkle")
    ))]
    if state != State::Unsupported {
        rows.extend(preferences(cx));
    }
    widgets::section(
        "about-updates",
        "Software updates",
        cx.theme,
        widgets::rows(cx.theme, rows),
    )
}

pub(crate) fn indicator(theme: &Theme, reduced: bool, trim: &Live<[f32; 2]>) -> Option<El> {
    indicator_for(&state(), theme, reduced, trim)
}

#[cfg(any(
    all(feature = "update-preview", debug_assertions),
    all(target_os = "linux", feature = "linux-updates"),
    all(target_os = "macos", feature = "sparkle")
))]
pub(crate) fn sync_outline(trim: &Live<[f32; 2]>) {
    let end = activity(&state()).map_or(0.0, |progress| progress.unwrap_or(1.0));
    trim.set([0.0, end]);
}

fn indicator_for(state: &State, theme: &Theme, reduced: bool, trim: &Live<[f32; 2]>) -> Option<El> {
    sidebar_label(state).map(|label| {
        let enabled = actionable(state);
        let activity = activity(state);
        let kit = theme.kit(theme.page);
        let radius = kit.radius.md;
        let button = action_button(label, ButtonVariant::Ghost, enabled)
            .build(&kit)
            .disabled(!enabled)
            .key("sidebar-update")
            .w_full()
            .fill(theme.accent.alpha(theme::UPDATE_FILL_ALPHA))
            .radius(radius)
            .transition(if reduced {
                elaris_ui::Transition::none()
            } else {
                elaris_ui::Transition::opacity().springs(elaris_ui::tok::motion::pair::SNAP)
            });
        let button = button.child(update_border(state, radius, theme, reduced));
        match activity {
            Some(value) => button.child(progress_outline(value, radius, theme, reduced, trim)),
            None => button,
        }
    })
}

fn update_border(state: &State, radius: f32, theme: &Theme, reduced: bool) -> El {
    let (color, dashed) = match state {
        State::Available(_) => (
            theme.accent.alpha(theme::UPDATE_AVAILABLE_BORDER_ALPHA),
            true,
        ),
        State::Failed(_) => (theme.danger.alpha(theme::UPDATE_FAILED_BORDER_ALPHA), false),
        State::Ready(_) | State::Installing => (theme.accent, false),
        _ => (theme.accent.alpha(theme::UPDATE_IDLE_BORDER_ALPHA), true),
    };
    let available = matches!(state, State::Available(_));
    let mut border = elaris_ui::el()
        .key(if available {
            "sidebar-update-available-border"
        } else {
            "sidebar-update-border"
        })
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(radius)
        .border(1.0, color)
        .a11y_hidden();
    if dashed {
        border = border.border_dash(4.0, 3.0);
    }
    if available && !reduced {
        border = border.looping(elaris_ui::LoopSpec::opacity(
            crate::ui::theme::LOADING_PULSE_PERIOD,
            0.0,
            crate::ui::theme::LOADING_PULSE_LOW,
            1.0,
        ));
    }
    border
}

fn action_button(label: &str, variant: ButtonVariant, enabled: bool) -> Button {
    let button = Button::new(label).variant(variant).label_with({
        let label = label.to_owned();
        move |font, color| text(label).font(font).color(color).truncate()
    });
    if enabled {
        button.on_press(|_: &mut crate::app::AppState| activate())
    } else {
        button
    }
}

fn sidebar_label(state: &State) -> Option<&'static str> {
    match state {
        State::Available(_) => Some("Update Elaris"),
        State::Downloading { .. } => Some("Updating Elaris…"),
        State::Verifying(_) => Some("Verifying update…"),
        State::Preparing(_) => Some("Preparing update…"),
        State::Ready(_) => Some("Restart to update"),
        State::Installing => Some("Restarting…"),
        State::Failed(Failure::Check) => None,
        State::Failed(_) => Some("Retry update"),
        _ => None,
    }
}

fn actionable(state: &State) -> bool {
    matches!(
        state,
        State::Idle | State::UpToDate | State::Available(_) | State::Ready(_) | State::Failed(_)
    )
}

fn activity(state: &State) -> Option<Option<f32>> {
    match state {
        State::Downloading { release, bytes } => Some(
            release
                .size
                .filter(|size| *size > 0)
                .map(|size| *bytes as f32 / size as f32),
        ),
        State::Verifying(_) | State::Preparing(_) => Some(None),
        _ => None,
    }
}

fn progress_outline(
    value: Option<f32>,
    radius: f32,
    theme: &Theme,
    reduced: bool,
    trim: &Live<[f32; 2]>,
) -> El {
    let smooth = !reduced;
    let accent = theme.accent;
    let outline = elaris_ui::canvas_with(move |[width, height], _| {
        let inset = 0.5;
        let points = elaris_ui::shape::rounded_rect_points(
            [inset, inset, width - 2.0 * inset, height - 2.0 * inset],
            [(radius - inset).max(0.0); 4],
        );
        elaris_ui::Shape::new()
            .stroke_with(points, true, 1.0, elaris_ui::LineCap::Round, accent)
            .trimmed(0.0, if smooth { 1.0 } else { value.unwrap_or(1.0) })
    })
    .key("update-progress-outline")
    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
    .a11y_hidden();
    let outline = if smooth {
        outline.live_trim(trim.smooth(crate::ui::theme::DOWNLOAD_PROGRESS_MOTION))
    } else {
        outline
    };
    if value.is_none() && !reduced {
        outline.looping(elaris_ui::LoopSpec::opacity(
            crate::ui::theme::DOWNLOAD_INDETERMINATE_PERIOD,
            0.0,
            0.1,
            0.85,
        ))
    } else {
        outline
    }
}

fn channel() -> &'static str {
    #[cfg(all(feature = "update-preview", debug_assertions))]
    if state() != State::Unsupported {
        return "Alpha · preview";
    }
    env!("ELARIS_CHANNEL")
}

fn status(state: &State) -> &'static str {
    #[cfg(target_os = "linux")]
    if *state == State::Unsupported {
        match crate::platform::linux::package_manager() {
            Some("APT") => return "Update with APT or install a newer .deb package.",
            Some("DNF") => return "Update with DNF or install a newer .rpm package.",
            _ => {}
        }
    }
    match state {
        State::Unsupported if cfg!(all(target_os = "macos", feature = "sparkle")) => {
            "Automatic updates are unavailable for this installation. Use the signed Elaris DMG to update manually."
        }
        State::Unsupported => "Automatic updates are unavailable in this build",
        State::Idle => "Ready to check for updates",
        State::Checking => "Checking for updates…",
        State::UpToDate => "Elaris is up to date",
        State::Available(_) => "Update available",
        State::Downloading { .. } => "Downloading update…",
        State::Verifying(_) => "Verifying update…",
        State::Preparing(_) => "Preparing update…",
        State::Ready(_) => "Update verified and ready to install",
        State::Installing => "Restarting…",
        State::Failed(Failure::Check) => "Unable to check for updates",
        State::Failed(Failure::Download) => "Download interrupted",
        State::Failed(Failure::Verification) => "Update verification failed",
        State::Failed(Failure::Installation) => "Installation could not be completed",
        State::Failed(Failure::ReadOnly) => "Installation location is read-only",
        State::Failed(Failure::DiskFull) => "Not enough disk space for the update",
    }
}

#[cfg(all(feature = "update-preview", debug_assertions))]
mod preview;

#[cfg(all(feature = "update-preview", debug_assertions))]
pub(crate) use preview::{revision, start as start_preview};

#[cfg(all(feature = "update-preview", debug_assertions))]
use preview::{activate, state};

#[cfg(all(
    target_os = "macos",
    feature = "sparkle",
    not(all(feature = "update-preview", debug_assertions))
))]
pub(crate) use elaris_updater::sparkle::revision;
#[cfg(all(
    target_os = "macos",
    feature = "sparkle",
    not(all(feature = "update-preview", debug_assertions))
))]
use elaris_updater::sparkle::{activate, state};

#[cfg(all(
    target_os = "linux",
    feature = "linux-updates",
    not(all(feature = "update-preview", debug_assertions))
))]
pub(crate) use crate::app::linux_updates::revision;
#[cfg(all(
    target_os = "linux",
    feature = "linux-updates",
    not(all(feature = "update-preview", debug_assertions))
))]
use crate::app::linux_updates::{activate, state};

#[cfg(not(any(
    all(feature = "update-preview", debug_assertions),
    all(target_os = "linux", feature = "linux-updates"),
    all(target_os = "macos", feature = "sparkle")
)))]
fn state() -> State {
    State::Unsupported
}

#[cfg(not(any(
    all(feature = "update-preview", debug_assertions),
    all(target_os = "linux", feature = "linux-updates"),
    all(target_os = "macos", feature = "sparkle")
)))]
fn activate() {}

#[cfg(any(
    all(feature = "update-preview", debug_assertions),
    all(target_os = "linux", feature = "linux-updates"),
    all(target_os = "macos", feature = "sparkle")
))]
fn preferences(cx: &PageContext) -> Vec<El> {
    use crate::app::AppState;
    use elaris_ui_kit::Switch;

    #[cfg(all(
        target_os = "linux",
        feature = "linux-updates",
        not(all(feature = "update-preview", debug_assertions))
    ))]
    use crate::app::linux_updates::{preferences, toggle};
    #[cfg(all(
        target_os = "macos",
        feature = "sparkle",
        not(all(feature = "update-preview", debug_assertions))
    ))]
    use elaris_updater::sparkle::{preferences, toggle};
    #[cfg(all(feature = "update-preview", debug_assertions))]
    use preview::{preferences, toggle};
    let (checks, downloads) = preferences();
    [
        (checks, "Automatically check for updates", true),
        (downloads, "Automatically download updates", false),
    ]
    .into_iter()
    .map(|(enabled, label, is_check)| {
        Switch::new(enabled)
            .standard()
            .label(label)
            .on_toggle(move |state: &mut AppState| {
                toggle(is_check);
                #[cfg(not(all(feature = "update-preview", debug_assertions)))]
                state.save_automatic_update(is_check, !enabled);
                #[cfg(all(feature = "update-preview", debug_assertions))]
                let _ = state;
            })
            .build(&widgets::switch_kit(&cx.kit))
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_updater::{Channel, Release};

    #[test]
    fn sidebar_only_offers_actions_when_ready_for_input() {
        let release = Release {
            version: "0.2.0".parse().unwrap(),
            channel: Channel::Stable,
            notes: String::new(),
            size: Some(100),
        };
        for (state, label, enabled) in [
            (State::Available(release.clone()), "Update Elaris", true),
            (
                State::Downloading {
                    release: release.clone(),
                    bytes: 40,
                },
                "Updating Elaris…",
                false,
            ),
            (
                State::Verifying(release.clone()),
                "Verifying update…",
                false,
            ),
            (
                State::Preparing(release.clone()),
                "Preparing update…",
                false,
            ),
            (State::Ready(release), "Restart to update", true),
            (State::Installing, "Restarting…", false),
            (State::Failed(Failure::Verification), "Retry update", true),
        ] {
            assert_eq!(sidebar_label(&state), Some(label));
            assert_eq!(actionable(&state), enabled);
        }
        for state in [
            State::Unsupported,
            State::Idle,
            State::Checking,
            State::UpToDate,
        ] {
            assert_eq!(sidebar_label(&state), None);
        }
    }
    #[test]
    fn sidebar_button_retains_height_and_reduced_motion_stops_progress_loop() {
        let release = Release {
            version: "0.2.0".parse().unwrap(),
            channel: Channel::Stable,
            notes: String::new(),
            size: None,
        };
        for reduced in [false, true] {
            let mut runtime = elaris_ui::Runtime::new(
                (
                    State::Available(release.clone()),
                    reduced,
                    Live::new([0.0, 0.0]),
                ),
                |(state, reduced, trim), _| {
                    let theme = crate::ui::theme::for_settings(&Default::default(), false);
                    elaris_ui::col().children(indicator_for(state, &theme, *reduced, trim))
                },
                (220.0, 100.0),
                elaris_ui::Env::new(false, 1.0),
            );
            runtime.frame(0.0);
            let available = runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("sidebar-update"))
                .expect("available button");
            assert!(available.focusable);
            let theme = crate::ui::theme::for_settings(&Default::default(), false);
            assert_eq!(available.fill, theme.accent.alpha(theme::UPDATE_FILL_ALPHA));
            let border = |runtime: &elaris_ui::Runtime<_>| {
                runtime
                    .elements()
                    .into_iter()
                    .find(|element| {
                        matches!(
                            element.key.as_deref(),
                            Some("sidebar-update-border" | "sidebar-update-available-border")
                        )
                    })
                    .expect("update border")
            };
            assert_eq!(
                border(&runtime).border_color,
                Some(theme.accent.alpha(theme::UPDATE_AVAILABLE_BORDER_ALPHA))
            );
            assert_eq!(border(&runtime).loop_phase.is_none(), reduced);
            runtime.update(|(state, _, _), _| *state = State::Verifying(release.clone()));
            runtime.frame(0.1);
            let verifying = runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("sidebar-update"))
                .expect("verifying button");
            assert_eq!(available.target[3], verifying.target[3]);
            assert_eq!(verifying.label.as_deref(), Some("Verifying update…"));
            assert!(!verifying.focusable);
            let outline = runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("update-progress-outline"))
                .expect("progress outline");
            assert_eq!(outline.loop_phase.is_none(), reduced);
            assert_eq!(outline.target, verifying.target);
            for (state, color) in [
                (State::Ready(release.clone()), theme.accent),
                (
                    State::Failed(Failure::Verification),
                    theme.danger.alpha(theme::UPDATE_FAILED_BORDER_ALPHA),
                ),
            ] {
                runtime.update(|(current, _, _), _| *current = state);
                runtime.frame(0.1);
                let button = runtime
                    .elements()
                    .into_iter()
                    .find(|element| element.key.as_deref() == Some("sidebar-update"))
                    .expect("update button");
                assert_eq!(button.target, available.target);
                for _ in 0..120 {
                    runtime.frame(1.0 / 60.0);
                }
                assert_eq!(border(&runtime).border_color, Some(color));
                assert!(border(&runtime).loop_phase.is_none());
            }
        }
    }
    #[test]
    fn outline_animates_to_latest_progress_only_when_motion_is_enabled() {
        for reduced in [false, true] {
            let trim = Live::new([0.0, 0.25]);
            let mut runtime = elaris_ui::Runtime::new(
                (trim.clone(), reduced),
                |(trim, reduced), _| {
                    let theme = crate::ui::theme::for_settings(&Default::default(), false);
                    progress_outline(Some(0.25), 6.0, &theme, *reduced, trim)
                },
                (220.0, 28.0),
                elaris_ui::Env::new(false, 1.0),
            );
            runtime.frame(0.0);
            trim.set([0.0, 0.75]);
            assert_eq!(runtime.live_pending(), !reduced);
            assert_eq!(runtime.frame(1.0 / 60.0), !reduced);
            for _ in 0..120 {
                runtime.frame(1.0 / 60.0);
            }
            assert!(!runtime.frame(1.0 / 60.0));
        }
    }
}
