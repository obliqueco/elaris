// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::time::Duration;

use elaris::engine_api::{Playback, PlaybackAction};
use elaris_ui::{Cx, El, Key, Phase, ScrollSpec, Tx, col, el, icon, row, spacer};

use crate::app::AppState;
use crate::engine::ViewCommand;
use crate::tab::{Tab, TabId};
use crate::ui::components::controls::icon_button_frame;
use crate::ui::components::frosted::Frosted;
use crate::ui::icons;
use crate::ui::sidebar::tabs::Speaker;
use crate::ui::theme::{self, Theme};

const STACK: &str = "sidebar-player";
const PREVIEW_LAYERS: usize = 2;

/// Whether the background players are spread out, and the order that holds while the pointer or the
/// keyboard is on them.
#[derive(Default)]
pub(super) struct Stack {
    pub(super) open: bool,
    order: HashMap<TabId, usize>,
}

pub(super) fn view(state: &AppState, cx: &mut Cx<AppState>, theme: &Theme) -> Option<El> {
    let mut players = state.browser.background_players();
    if players.is_empty() {
        return None;
    }
    let Stack { open, order } = &state.sidebar.players;
    let held = !order.is_empty();
    if held {
        players.sort_by_key(|(tab, _)| order.get(&tab.id()).copied().unwrap_or(usize::MAX));
    }
    if !open {
        players.truncate(PREVIEW_LAYERS + 1);
    }
    let several = players.len() > 1;
    let mut stack = col().key("sidebar-players").w_full();
    // The front player is last, and every one keeps its slot, so a new order moves them.
    for (depth, &(tab, playback)) in players.iter().enumerate().rev() {
        let slot = col()
            .key(format!("player-layer-{}", tab.id().raw()))
            .w_full();
        let slot = if several { slot.clip_soft(0.0) } else { slot };
        stack = stack.child(if depth == 0 {
            slot.child(card(state, cx, theme, tab, playback, several))
        } else if *open {
            slot.pb(theme::SIDEBAR_GAP)
                .child(card(state, cx, theme, tab, playback, true))
        } else {
            let depth = depth as f32;
            slot.h(theme::TOAST_PEEK)
                .px(depth * theme::SIDEBAR_GAP)
                .a11y_hidden()
                .child(
                    el().w_full()
                        .h(theme::ICON_BUTTON)
                        .radius(state.chrome_radius())
                        .continuous_corners()
                        .fill(theme.overlay_border)
                        .opacity(1.0 - depth * theme::TOAST_STACK_FADE),
                )
        });
    }
    let outer = col().key(STACK).w_full();
    if !held && !several {
        return Some(outer.child(stack));
    }
    if *open && several {
        stack = stack
            .max_h(cx.window_size().1 * 0.45)
            .scroll(ScrollSpec { stick_bottom: true });
    }
    Some(
        outer
            .on_hover_change(|state: &mut AppState, inside, tx| {
                let focused = tx.focus_visible() && tx.focus_within(STACK);
                let open = focused || (inside && state.sidebar.players.open);
                hold(state, inside || focused, open, tx);
            })
            .on_focus_within_change(|state: &mut AppState, focused, tx| {
                let focused = focused && tx.focus_visible();
                let hovered = tx.is_hovered(STACK);
                let open = focused || (hovered && state.sidebar.players.open);
                hold(state, hovered || focused, open, tx);
            })
            .child(
                stack
                    .on_hover_change(|state: &mut AppState, inside, tx| {
                        if inside {
                            hold(state, true, true, tx);
                        }
                    })
                    .hover_delays(theme::PLAYER_STACK_OPEN_DELAY, Duration::ZERO),
            ),
    )
}

/// Holds the players' order while they are in use, so pausing one never moves another under the
/// pointer, and spreads them out or stacks them.
fn hold(state: &mut AppState, in_use: bool, open: bool, tx: &mut Tx) {
    let stack = &mut state.sidebar.players;
    if in_use == !stack.order.is_empty() && open == stack.open {
        return;
    }
    if !in_use {
        stack.order.clear();
    } else if stack.order.is_empty() {
        let players = state.browser.background_players();
        stack.order = (players.iter().enumerate())
            .map(|(rank, (tab, _))| (tab.id(), rank))
            .collect();
    }
    if stack.open && !open && tx.focus_within(STACK) {
        tx.blur();
    }
    stack.open = open;
    tx.animated();
    tx.motion(theme::TOAST_STACK);
}

fn card(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    tab: &Tab,
    session: &Playback,
    multiple: bool,
) -> El {
    let id = tab.id();
    let title = match session.title.trim() {
        "" => tab.sidebar_title(),
        title => title,
    };
    let artist = match session.artist.trim() {
        "" => elaris_core::address::compact_address(&tab.url),
        artist => artist,
    };
    let description = format!("{title} — {artist}");
    let size = theme::ICON_BUTTON;
    let artwork = match &tab.artwork {
        Some(image) => el()
            .size(theme::PLAYER_ICON, theme::PLAYER_ICON)
            .radius(theme::COMPACT_BUTTON_RADIUS)
            .clip_soft(theme::COMPACT_BUTTON_RADIUS)
            .pixels(image),
        None => super::tabs::tab_icon(state, tab, false, theme::ICON, theme),
    };
    let key = |name: &str| {
        if multiple {
            format!("{name}-{}", id.raw())
        } else {
            name.to_owned()
        }
    };
    let source = icon_button_frame(
        &key("player-source"),
        &format!("Go to tab: {description}"),
        size,
        theme,
    )
    .help(description)
    .child(artwork)
    .on_press(move |state: &mut AppState| state.activate(id));
    let button = |name, label, glyph, action| {
        let control = icon_button_frame(&key(name), label, size, theme)
            .child(icon(glyph, theme::PLAYER_ICON).color(theme.icon));
        let available = match action {
            PlaybackAction::Previous => session.previous,
            PlaybackAction::Next => session.next,
            _ => true,
        };
        if available {
            control.on_press(move |state: &mut AppState| {
                state.browser.send(id, ViewCommand::Playback(action))
            })
        } else {
            control
                .disabled(true)
                .opacity(theme::PLAYER_DISABLED_OPACITY)
        }
    };
    let toggle = if session.playing {
        button(
            "player-pause",
            "Pause",
            &icons::PAUSE_FILLED,
            PlaybackAction::Pause,
        )
    } else {
        button("player-play", "Play", &icons::PLAY, PlaybackAction::Play)
    };
    // A stream that is quiet for now can still be muted, so the button stays.
    let speaker = Speaker::of(tab).unwrap_or(Speaker::Playing);
    let mute = icon_button_frame(&key("player-mute"), speaker.label(), size, theme)
        .child(icon(speaker.glyph(), theme::PLAYER_ICON).color(theme.icon))
        .on_press(move |state: &mut AppState| state.browser.toggle_muted(id));
    let controls = row()
        .w_full()
        .center_y()
        .gap(theme::SIDEBAR_GAP)
        .child(source)
        .child(spacer())
        .child(button(
            "player-previous",
            "Previous track",
            &icons::PREVIOUS_TRACK,
            PlaybackAction::Previous,
        ))
        .child(toggle)
        .child(button(
            "player-next",
            "Next track",
            &icons::NEXT_TRACK,
            PlaybackAction::Next,
        ))
        .child(spacer())
        .child(mute);
    let glass = cfg!(elaris_ui = "macos")
        && !cx.system_reduced_transparency()
        && !cx.system_increased_contrast();
    let fill = if multiple {
        theme.tab_active
    } else {
        theme.address_field
    };
    let player = col()
        .key(format!("player-card-{}", id.raw()))
        .w_full()
        .px(theme::PLAYER_INSET)
        .pt(theme::PLAYER_INSET)
        .continuous_corners()
        .fill(fill)
        .glass_surface(
            glass,
            fill,
            theme::OMNIBOX_BACKDROP_BLUR,
            state.chrome_radius(),
        )
        .child(controls);
    match session.elapsed.zip(session.duration) {
        Some((elapsed, duration))
            if duration.is_finite() && duration > 0.0 && elapsed.is_finite() =>
        {
            player.child(
                el().w_full()
                    .px(theme::SIDEBAR_GAP)
                    .child(scrubber(state, theme, id, elapsed, duration)),
            )
        }
        _ => player.pb(theme::PLAYER_INSET),
    }
}

fn scrubber(state: &AppState, theme: &Theme, id: TabId, elapsed: f64, duration: f64) -> El {
    const STEP: f64 = 5.0;
    let key = format!("player-seek-{}", id.raw());
    let label = "Playback position in seconds";
    let position = state
        .sidebar
        .scrub
        .filter(|(tab, _)| *tab == id)
        .map_or(elapsed, |(_, seconds)| seconds)
        .clamp(0.0, duration);
    let height = theme::PLAYER_TRACK_HEIGHT;
    let track = el()
        .w_full()
        .h(height)
        .radius(height / 2.0)
        .fill(theme.overlay_border)
        .child(
            el().h_full()
                .w_frac((position / duration) as f32)
                .radius(height / 2.0)
                .fill(theme.icon),
        );
    let seek = move |state: &mut AppState, seconds: f64| {
        state.sidebar.scrub = None;
        state.browser.send(
            id,
            ViewCommand::Playback(PlaybackAction::Seek(seconds.clamp(0.0, duration))),
        );
    };
    el().key(key)
        .role("slider")
        .label(label)
        .range_value(position, 0.0, duration)
        .range_step(STEP)
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .w_full()
        .h(theme::SIDEBAR_GAP)
        .center_y()
        .child(track)
        .on_drag(move |state: &mut AppState, drag, tx| {
            let seconds = f64::from((drag.x / drag.w.max(1.0)).clamp(0.0, 1.0)) * duration;
            tx.instant();
            if drag.phase == Phase::Up {
                seek(state, seconds);
            } else {
                state.sidebar.scrub = Some((id, seconds));
            }
        })
        .on_key(move |state: &mut AppState, event, _| {
            let seconds = match event.key {
                Key::Left | Key::Down => position - STEP,
                Key::Right | Key::Up => position + STEP,
                _ => return false,
            };
            seek(state, seconds);
            true
        })
}
