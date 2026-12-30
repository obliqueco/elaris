// SPDX-License-Identifier: GPL-3.0-only

mod authentication;

use elaris::engine_api::PageDialogKind;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, ScrollSpec, col, text};
use elaris_ui_kit::{ButtonVariant, Dialog, ScrollBar};

use crate::app::AppState;
use crate::engine::ViewCommand;
use crate::tab::{Tab, TabId};
use crate::ui::components::{controls, widgets};
use crate::ui::theme::{self, Theme};

/// The Peek page's prompt, over the whole window as Peek is. A tab's own prompt sits in its
/// page instead: see [`pane`].
pub(super) fn view(state: &AppState, theme: &Theme, overlays: &mut Vec<El>) {
    if let Some(peek) = &state.browser.peek {
        build(state, &peek.page, theme, None, overlays);
    } else if let Some(panel) = state.browser.shown_sidebar() {
        build(
            state,
            &panel.page,
            theme,
            Some(super::extension_sidebar::PAGE),
            overlays,
        );
    }
}

/// The prompt of the tab shown in the pane keyed `pane`. It dims and blocks only that page, so
/// the sidebar and other panes stay usable. Hidden while Peek covers the window.
pub(super) fn pane(state: &AppState, tab: &Tab, theme: &Theme, pane: &str) -> Vec<El> {
    let mut layer = Vec::new();
    if state.browser.peek.is_none() {
        if let Some(review) = &tab.extension_review
            && review.install_warning
        {
            super::extensions::install_warning(tab.id(), review.visit, theme, pane, &mut layer);
        } else {
            build(state, tab, theme, Some(pane), &mut layer);
        }
    }
    layer
}

fn build(state: &AppState, tab: &Tab, theme: &Theme, scope: Option<&str>, layer: &mut Vec<El>) {
    if let Some(prompt) = &tab.extension_prompt {
        super::extensions::dialog(tab, prompt, theme, scope, layer);
        return;
    }
    let Some(dialog) = tab.page_dialog.as_ref() else {
        if let Some(auth) = tab.authentication.as_deref() {
            authentication::view(tab.id(), auth, theme, scope, layer);
        }
        return;
    };
    let id = tab.id();
    let request_id = dialog.request_id;
    let before_unload = dialog.kind == PageDialogKind::BeforeUnload;
    let alert = dialog.kind == PageDialogKind::Alert;
    let prompt = dialog.kind == PageDialogKind::Prompt;
    let title = if before_unload {
        "Leave this page?".to_owned()
    } else {
        elaris_core::permissions::PermissionStore::origin(&tab.committed_url)
            .unwrap_or_else(|| "This page says".into())
    };
    let compact = state.is_mini()
        || scope == Some(super::extension_sidebar::PAGE)
        || (scope.is_some() && state.browser.displayed_split().is_some());
    let kit = widgets::dialog_kit(theme, compact);
    // A long message scrolls, so the buttons stay on screen in a short page.
    let message = col()
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            text(if before_unload {
                "Changes you made may not be saved."
            } else {
                &dialog.message
            })
            .font(type_::BODY)
            .color(theme.text)
            .wrap_anywhere(),
        )
        .scroll_bar(&kit);
    let mut body = col()
        .w_full()
        .shrink()
        .min_h(0.0)
        .px(widgets::dialog_inset(&kit))
        .gap(space::S2)
        .child(message);
    if prompt {
        let response = widgets::editor(
            theme,
            &dialog.response,
            "page-dialog-response",
            "Response",
            "",
            move |state| {
                &mut state
                    .browser
                    .page_mut(id)
                    .expect("displayed dialog tab must exist")
                    .page_dialog
                    .as_mut()
                    .expect("dialog input belongs to the displayed request")
                    .response
            },
        )
        .autofocus()
        .on_input_key(move |state: &mut AppState, event, tx| {
            if event.key == elaris_ui::Key::Enter {
                if !tx.key_repeat() {
                    answer(state, id, request_id, true);
                }
                true
            } else {
                false
            }
        });
        body = body.child(widgets::field_frame(theme, response).h(theme::TOOLBAR_FIELD_HEIGHT));
    }
    let cancel = (!alert).then(|| {
        let cancel = controls::settings_button(if before_unload { "Stay" } else { "Cancel" })
            .on_press(move |state: &mut AppState| answer(state, id, request_id, false))
            .build(&kit);
        if prompt { cancel } else { cancel.autofocus() }
    });
    let accept = controls::settings_button(if before_unload { "Leave" } else { "OK" })
        .variant(ButtonVariant::Submit)
        .on_press(move |state: &mut AppState| answer(state, id, request_id, true))
        .build(&kit);
    let accept = if alert { accept.autofocus() } else { accept };
    let actions = widgets::dialog_actions(&kit, cancel.into_iter().chain([accept]));
    let dialog = Dialog::new(format!("page-dialog-{}", id.raw()), title).instance(request_id);
    let dialog = match scope {
        Some(host) => dialog.scope(host),
        None => dialog,
    };
    dialog
        .open(true)
        .fit()
        .truncate_title()
        .width(440.0)
        .click_outside(false)
        .on_close(move |state: &mut AppState| answer(state, id, request_id, false))
        .child(body)
        .child(actions)
        .build(&kit, layer);
}

fn answer(state: &mut AppState, id: TabId, request_id: u64, accepted: bool) {
    let Some(tab) = state.browser.page_mut(id) else {
        return;
    };
    let Some(mut dialog) = tab
        .page_dialog
        .take_if(|dialog| dialog.request_id == request_id)
    else {
        return;
    };
    let stay = !accepted && dialog.kind == PageDialogKind::BeforeUnload;
    let response = accepted.then(|| std::mem::take(&mut dialog.response.text));
    state.page_prompt_answered(id, stay);
    state.browser.send(
        id,
        ViewCommand::ReplyToDialog {
            request_id,
            response,
        },
    );
}
