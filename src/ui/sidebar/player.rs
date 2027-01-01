// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::time::Duration;

use elaris::engine_api::{Playback, PlaybackAction};
use elaris_ui::tok::type_;
use elaris_ui::{Cx, El, Key, Phase, ScrollSpec, Tx, col, el, row, text};

use crate::app::AppState;
use crate::engine::ViewCommand;
use crate::tab::{Tab, TabId};
use crate::ui::components::controls::{icon_button, keyboard_reachable};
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
    let sidebar_title = tab.sidebar_title();
    let title = match session.title.trim() {
        "" => sidebar_title,
        title => title,
    };
    let artist = match session.artist.trim() {
        "" => elaris_core::address::compact_address(&tab.url),
        artist => artist,
    };
    // The tab's own title helps only where it says more than the card does.
    let label = tab.label();
    let told = title == label
        || title == sidebar_title
        || label
            .rsplit_once(" | ")
            .is_some_and(|(name, _)| name == title);
    let name = text(title)
        .font(type_::LABEL)
        .color(theme.text)
        .single_line()
        .truncate();
    let name = if told {
        name.help_when_truncated(label)
    } else {
        name
    };
    let size = theme::ICON_BUTTON;
    let tile = el()
        .size(size, size)
        .center()
        .radius(theme::COMPACT_BUTTON_RADIUS)
        .continuous_corners();
    let artwork = match &tab.artwork {
        Some(image) => tile.clip_soft(theme::COMPACT_BUTTON_RADIUS).pixels(image),
        None => tile.fill(theme.hover).child(super::tabs::tab_icon(
            state,
            tab,
            false,
            theme::ICON,
            theme,
        )),
    };
    let key = |name: &str| {
        if multiple {
            format!("{name}-{}", id.raw())
        } else {
            name.to_owned()
        }
    };
    let source = keyboard_reachable(row())
        .key(key("player-source"))
        .role("button")
        .label(format!("Go to tab: {title}"))
        .help(if told { "" } else { label })
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .gap(theme::SIDEBAR_GAP)
        .radius(theme::COMPACT_BUTTON_RADIUS)
        .continuous_corners()
        .hover(theme.hover)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .child(artwork)
        .child(
            col().grow(1.0).min_w(0.0).child(name).child(
                text(artist)
                    .font(theme::PLAYER_ARTIST)
                    .color(theme.control_muted())
                    .single_line()
                    .truncate(),
            ),
        )
        .on_press(move |state: &mut AppState| state.activate(id));
    let button = |name, label, glyph, action| {
        icon_button(&key(name), label, glyph, size, theme).on_press(move |state: &mut AppState| {
            state.browser.send(id, ViewCommand::Playback(action))
        })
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
    let mute = icon_button(
        &key("player-mute"),
        speaker.label(),
        speaker.glyph(),
        size,
        theme,
    )
    .on_press(move |state: &mut AppState| state.browser.toggle_muted(id));
    let controls = row()
        .w_full()
        .center_y()
        .child(source)
        .children(session.previous.then(|| {
            button(
                "player-previous",
                "Previous track",
                &icons::PREVIOUS_TRACK,
                PlaybackAction::Previous,
            )
        }))
        .child(toggle)
        .children(session.next.then(|| {
            button(
                "player-next",
                "Next track",
                &icons::NEXT_TRACK,
                PlaybackAction::Next,
            )
        }))
        .child(mute);
    let padding = theme::SIDEBAR_GAP;
    let player = col()
        .key(format!("player-card-{}", id.raw()))
        .w_full()
        .px(padding)
        .pt(padding)
        .radius(state.chrome_radius())
        .continuous_corners()
        .fill(if multiple {
            theme.tab_active
        } else {
            theme.address_field
        })
        .child(controls);
    match session.elapsed.zip(session.duration) {
        Some((elapsed, duration))
            if duration.is_finite() && duration > 0.0 && elapsed.is_finite() =>
        {
            player.child(scrubber(state, cx, theme, id, elapsed, duration))
        }
        _ => player.pb(padding),
    }
}

fn scrubber(
    state: &AppState,
    _cx: &mut Cx<AppState>,
    theme: &Theme,
    id: TabId,
    elapsed: f64,
    duration: f64,
) -> El {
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
    let fallback = el()
        .role("slider")
        .label(label)
        .range_value(position, 0.0, duration)
        .range_step(STEP)
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .w_full()
        .h(theme::AUDIO_ICON)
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
        });
    #[cfg(elaris_ui = "macos")]
    {
        use elaris_ui::{NativeControlSize, NativeValue, SwiftView};

        let slider = SwiftView::scrubber(label, position, 0.0..=duration)
            .keyboard_step(STEP)
            .control_size(NativeControlSize::Small)
            .height(theme::AUDIO_BUTTON)
            .color_scheme(theme.glass_scheme())
            .tint(theme.accent)
            .fallback(fallback);
        _cx.native_view(key, slider)
            .on_native_value_change(move |state: &mut AppState, value| {
                if let NativeValue::Number(seconds) = value {
                    seek(state, seconds);
                }
            })
    }
    #[cfg(not(elaris_ui = "macos"))]
    fallback.key(key)
}
