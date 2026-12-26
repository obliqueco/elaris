// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::ui::site_control_style as design;
use elaris::engine_api::{ExternalUrl, PermissionPrompt};
use elaris_ui::tok::type_;
use elaris_ui::{ScrollSpec, icon, text};
use elaris_ui_kit::ControlSize;

pub(crate) const WIDTH: f32 = 300.;

#[derive(Clone, PartialEq)]
pub(crate) enum Request {
    Permission(PermissionPrompt, PermissionKind, bool),
    External(ExternalUrl),
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Answer {
    Dismiss,
    Block,
    Allow,
    Visiting,
    Open,
}

pub(crate) fn needs_anchor(state: &AppState) -> bool {
    !state.is_mini()
        && !state.toolbar_hidden()
        && state.browser.fullscreen_tab().is_none()
        && state.browser.peek.is_none()
        && !crate::ui::editing_address(state)
        && prompt_tab(state)
            .is_some_and(|tab| tab.permission_prompt.is_some() || tab.external_url.is_some())
}

pub(crate) fn current(state: &AppState) -> Option<(TabId, Request)> {
    let tab = prompt_tab(state)?;
    let request = match &tab.permission_prompt {
        Some(prompt) => Request::Permission(
            prompt.clone(),
            PermissionKind::from_key(&prompt.key)?,
            state.browser.private,
        ),
        None => Request::External(tab.external_url.clone()?),
    };
    Some((tab.id(), request))
}

pub(crate) fn rearm(state: &mut AppState, clock: f64) {
    let guards = &mut state.page_guards;
    guards.prompt_armed = false;
    if let Some((_, _, _, deadline)) = &mut guards.prompt {
        *deadline = clock + theme::PERMISSION_PROMPT_ARM_SECONDS;
    }
}

impl Request {
    pub(crate) fn armed(&self, state: &AppState, tab: TabId) -> bool {
        let (kind, id) = match self {
            Self::Permission(p, ..) => (PromptKind::Permission, p.request_id),
            Self::External(r) => (PromptKind::ExternalUrl, r.request_id),
        };
        state.page_guards.armed(tab, kind, id)
    }

    pub(crate) fn reply(&self, state: &mut AppState, tab: TabId, answer: Answer) {
        let command = match self {
            Self::Permission(p, kind, private) => {
                let request_id = p.request_id;
                match answer {
                    Answer::Visiting
                        if !private && kind.allows_while_visiting() && !p.os_denied =>
                    {
                        ViewCommand::AllowPermissionWhileVisiting { request_id }
                    }
                    _ => {
                        let choice = match answer {
                            Answer::Allow if !p.os_denied => Some(true),
                            Answer::Block if !p.os_denied => Some(false),
                            _ => None,
                        };
                        state.answer_permission(tab, request_id, choice);
                        return;
                    }
                }
            }
            Self::External(r) => ViewCommand::ReplyToExternalUrl {
                request_id: r.request_id,
                open: answer == Answer::Open && !r.unavailable,
            },
        };
        state.browser.send(tab, command);
    }
}

pub(crate) fn content<S: 'static>(
    request: &Request,
    theme: &Theme,
    armed: bool,
    answer: impl Fn(&mut S, Answer) + Copy + 'static,
) -> El {
    let kit = theme.kit(theme.overlay_panel);
    let button = |label, choice| {
        Button::new(label)
            .control_size(ControlSize::Large)
            .disabled(!armed)
            .on_press(move |state| answer(state, choice))
            .build(&kit)
            .w(0.)
            .grow(1.)
            .min_w(0.)
            .h(design::ACTION_HEIGHT)
            .radius(design::INNER_RADIUS)
    };
    let mut actions = row().w_full().gap(design::ACTION_GAP);
    let mut visiting = None;
    let (glyph, title, detail) = match request {
        Request::Permission(p, kind, private) => {
            let site = if p.requesting_origin == p.origin {
                p.origin
                    .strip_prefix("https://")
                    .unwrap_or(&p.origin)
                    .to_owned()
            } else {
                format!("{} embedded on {}", p.requesting_origin, p.origin)
            };
            if p.os_denied {
                actions = actions.child(button("OK", Answer::Dismiss));
                (
                    permission_glyph(*kind),
                    format!("System settings block {}", kind.label().to_lowercase()),
                    Some(site),
                )
            } else {
                actions = actions
                    .child(button("Block", Answer::Block))
                    .child(button("Not now", Answer::Dismiss))
                    .child(button("Allow", Answer::Allow));
                if !private && kind.allows_while_visiting() {
                    visiting = Some(
                        row()
                            .w_full()
                            .child(button("Allow while visiting", Answer::Visiting)),
                    );
                }
                (
                    permission_glyph(*kind),
                    format!("Allow {site} to {}?", request_phrase(*kind)),
                    private.then(|| "Applies only to this private session.".to_owned()),
                )
            }
        }
        Request::External(r) if r.unavailable => {
            actions = actions.child(button("OK", Answer::Dismiss));
            (
                &icons::LINK,
                "Can't open this link".to_owned(),
                Some(r.url.clone()),
            )
        }
        Request::External(r) => {
            actions = actions
                .child(button("Cancel", Answer::Dismiss))
                .child(button("Open", Answer::Open));
            let site = if r.origin.is_empty() || r.origin == "null" {
                "This page"
            } else {
                &r.origin
            };
            (
                &icons::LINK,
                format!("Open {}?", r.application),
                Some(format!("{site} wants to open {}", r.url)),
            )
        }
    };
    let words = col()
        .grow(1.)
        .min_w(0.)
        .gap(space::S1)
        .child(
            text(title)
                .font(type_::TITLE)
                .color(theme.text)
                .wrap_anywhere(),
        )
        .children(detail.map(|s| {
            text(s)
                .font(type_::LABEL)
                .color(theme.text_muted)
                .wrap_anywhere()
        }));
    let tile = col()
        .w(theme::ICON_TILE)
        .h(theme::ICON_TILE)
        .center()
        .radius(theme::ICON_TILE / 2.)
        .fill(theme.overlay_control)
        .child(icon(glyph, theme::ICON).color(theme.text));
    col()
        .w(WIDTH)
        .padding(design::PADDING)
        .gap(design::ACTION_GAP)
        .child(
            col()
                .w_full()
                .max_h(240.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(design::ICON_GAP)
                        .child(tile)
                        .child(words),
                ),
        )
        .child(actions)
        .children(visiting)
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_ui::{Env, Runtime};

    fn notification() -> Request {
        Request::Permission(
            PermissionPrompt {
                request_id: 7,
                origin: "https://www.hindustantimes.com".into(),
                requesting_origin: "https://www.hindustantimes.com".into(),
                key: "notifications".into(),
                os_denied: false,
            },
            PermissionKind::Notifications,
            false,
        )
    }

    #[test]
    fn notification_actions_wait_for_arming_and_keep_dismiss_distinct() {
        for (label, expected) in [
            ("Block", Answer::Block),
            ("Not now", Answer::Dismiss),
            ("Allow", Answer::Allow),
        ] {
            let mut ui = Runtime::new(
                (false, None),
                |state, _| {
                    let theme = theme::for_settings(&Default::default(), true);
                    content(
                        &notification(),
                        &theme,
                        state.0,
                        |s: &mut (bool, Option<Answer>), choice| s.1 = Some(choice),
                    )
                },
                (WIDTH, 104.),
                Env::new(true, 2.),
            );
            for armed in [false, true] {
                ui.update(move |s, _| s.0 = armed);
                ui.frame(0.);
                ui.frame(1.);
                let buttons: Vec<_> = ui
                    .elements()
                    .into_iter()
                    .filter(|e| e.role == "button")
                    .collect();
                assert_eq!(buttons.len(), 3);
                let [x, y, w, h] = buttons
                    .iter()
                    .find(|e| e.label.as_deref() == Some(label))
                    .unwrap()
                    .rect;
                assert!(w >= 84. && y + h <= 104.);
                let (x, y) = (x + w / 2., y + h / 2.);
                ui.pointer_move(x, y);
                ui.pointer_down(x, y);
                ui.pointer_up(x, y);
                ui.frame(0.);
                assert!(ui.state.1 == armed.then_some(expected));
            }
        }
    }

    #[test]
    fn only_allow_and_block_send_a_lasting_answer() {
        use crate::engine::{Command, Engine};
        for (answer, os_denied, choice) in [
            (Answer::Allow, false, Some(true)),
            (Answer::Block, false, Some(false)),
            (Answer::Dismiss, false, None),
            (Answer::Allow, true, None),
        ] {
            let mut state = AppState::new(Some("https://www.hindustantimes.com"));
            let tab = state.browser.active_tab().unwrap().id();
            let (engine, fake) = Engine::fake();
            state.browser.connect(engine);
            let Request::Permission(mut prompt, kind, private) = notification() else {
                unreachable!()
            };
            prompt.os_denied = os_denied;
            state.browser.tab_mut(tab).unwrap().permission_prompt = Some(prompt.clone());
            fake.commands.try_iter().for_each(drop);

            Request::Permission(prompt, kind, private).reply(&mut state, tab, answer);
            let sent: Vec<_> = fake
                .commands
                .try_iter()
                .filter_map(|command| match command {
                    Command::View(_, ViewCommand::ReplyToPermission { choice, answer, .. }) => {
                        Some((choice, answer.is_some()))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(sent, [(choice, choice.is_some())]);
        }
    }

    #[test]
    fn incoming_request_reveals_the_anchor_without_hover() {
        for preset in elaris_core::settings::LAYOUT_PRESETS {
            let mut state = AppState::new(Some("https://www.hindustantimes.com"));
            state.set_layout_preset(preset.id);
            let tab = state.browser.active_tab().unwrap().id();
            let mut ui = Runtime::new(state, crate::ui::view, (1080., 720.), Env::new(false, 1.));
            ui.frame(0.);
            ui.update(move |state, _| {
                let Request::Permission(prompt, ..) = notification() else {
                    unreachable!()
                };
                state.browser.tab_mut(tab).unwrap().permission_prompt = Some(prompt);
                state.page_guards.native = true;
            });
            ui.frame(0.);
            ui.frame(1.);
            assert!(ui.presented("site-controls").is_some(), "{:?}", preset.id);
            assert!(ui.presented("website-permission").is_none());
        }
    }
}
