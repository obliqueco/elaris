// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::time::Duration;

use elaris::engine_api::{Playback, PlaybackAction};
use elaris_ui::{Cx, El, ScrollSpec, Tx, col, el, icon, row, spacer};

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
                        .radius(theme::PLAYER_RADIUS)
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
    let source_icon = match (&tab.favicon, &tab.artwork) {
        (Some(favicon), _) => el().size(theme::ICON, theme::ICON).pixels(favicon),
        (None, Some(image)) => el()
            .size(theme::PLAYER_ICON, theme::PLAYER_ICON)
            .radius(theme::PLAYER_ARTWORK_RADIUS)
            .continuous_corners()
            .clip_soft(theme::PLAYER_ARTWORK_RADIUS)
            .pixels(image),
        _ => super::tabs::tab_icon(state, tab, false, theme::ICON, theme),
    };
    let key = |name: &str| {
        if multiple {
            format!("{name}-{}", id.raw())
        } else {
            name.to_owned()
        }
    };
    let frame =
        |name, label: &str| icon_button_frame(&key(name), label, size, theme).continuous_corners();
    let source = frame("player-source", &format!("Go to tab: {description}"))
        .help(description)
        .child(source_icon)
        .on_press(move |state: &mut AppState| state.activate(id));
    let button = |name, label, glyph, action| {
        let (available, x, y) = match action {
            PlaybackAction::Previous => (
                session.previous,
                -theme::PLAYER_SKIP_X,
                theme::PLAYER_SKIP_Y,
            ),
            PlaybackAction::Next => (session.next, theme::PLAYER_SKIP_X, theme::PLAYER_SKIP_Y),
            PlaybackAction::Play => (true, theme::PLAYER_PLAY_X, 0.0),
            _ => (true, 0.0, 0.0),
        };
        let control = frame(name, label).child(
            icon(glyph, theme::PLAYER_ICON)
                .color(theme.icon)
                .offset(x, y),
        );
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
    let speaker_x = match speaker {
        Speaker::Playing => theme::PLAYER_VOLUME_X,
        Speaker::Muted => theme::PLAYER_MUTED_X,
    };
    let mute = frame("player-mute", speaker.label())
        .child(
            icon(speaker.glyph(), theme::PLAYER_ICON)
                .color(theme.icon)
                .offset(speaker_x, 0.0),
        )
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
    controls
        .key(format!("player-card-{}", id.raw()))
        .padding(theme::PLAYER_INSET)
        .continuous_corners()
        .fill(fill)
        .glass_surface(
            glass,
            fill,
            theme::OMNIBOX_BACKDROP_BLUR,
            theme::PLAYER_RADIUS,
        )
}
