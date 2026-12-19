// SPDX-License-Identifier: GPL-3.0-only

//! Runs a native menu action against the shared browser state.

use elaris_ui::FileDialogOptions;
use elaris_ui::Tx;
use objc2_05::sel;
use objc2_app_kit_02::NSApplication;
use objc2_foundation_02::MainThreadMarker;

use super::items::{Action, EditAction};
use crate::app::AppState;
use crate::shortcuts;
use crate::tab::{Tab, TabSection};

pub(super) fn perform_action(state: &mut AppState, action: Action, key_repeat: bool, tx: &mut Tx) {
    let tab = state.browser.active_tab().map(Tab::id);
    match action {
        Action::Shortcut(shortcut) => {
            shortcuts::dispatch_with_repeat(state, shortcut, key_repeat, tx)
        }
        Action::Pin | Action::Favourite => {
            if let Some(tab) = tab {
                let section = state.browser.tab(tab).map(Tab::section);
                let target = if action == Action::Pin {
                    TabSection::Pinned
                } else {
                    TabSection::Favourite
                };
                let destination = if section == Some(target) {
                    TabSection::Regular
                } else {
                    target
                };
                state.move_tab_to_section_animated(tab, destination, tx);
            }
        }
        Action::SplitLeft | Action::SplitRight => {
            if let Some(tab) = tab {
                state.dismiss_find();
                if state.split_to_side(tab, action == Action::SplitLeft) {
                    tx.focus(crate::ui::viewport::PICKER, false);
                } else {
                    tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
                }
                tx.animated();
            }
        }
        Action::ExitSplit => {
            if let Some(tab) = tab {
                state.exit_split_of(tab, tx);
            }
            tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
            tx.animated();
        }
        Action::CaptureWindowWithPanels => {
            let options = FileDialogOptions {
                title: "Capture Window with Panels".into(),
                file_name: Some("Elaris Window.png".into()),
                ..Default::default()
            }
            .filter("PNG image", &["png"]);
            tx.save_file(options, |state: &mut AppState, result, _| match result {
                Ok(Some(path)) => {
                    if let Err(error) =
                        crate::platform::macos::window_capture::capture(state.window_id, &path)
                    {
                        elaris_core::log::warn!(
                            "platform",
                            "could not capture the window: {error}"
                        );
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    elaris_core::log::warn!(
                        "platform",
                        "could not open the screenshot save dialog: {error}"
                    )
                }
            });
        }
        Action::Edit(edit) => {
            let page_edit = match edit {
                EditAction::Cut => Some(crate::ui::viewport::PageEdit::Cut),
                EditAction::Copy => Some(crate::ui::viewport::PageEdit::Copy),
                EditAction::Paste => Some(crate::ui::viewport::PageEdit::Paste),
                EditAction::SelectAll => Some(crate::ui::viewport::PageEdit::SelectAll),
                EditAction::Undo | EditAction::Redo => None,
            };
            let handled =
                page_edit.is_some_and(|edit| crate::ui::viewport::menu_edit(state, edit, tx));
            if !handled {
                let selector = match edit {
                    EditAction::Undo => sel!(undo:),
                    EditAction::Redo => sel!(redo:),
                    EditAction::Cut => sel!(cut:),
                    EditAction::Copy => sel!(copy:),
                    EditAction::Paste => sel!(paste:),
                    EditAction::SelectAll => sel!(selectAll:),
                };
                let mtm =
                    MainThreadMarker::new().expect("menu actions run on AppKit's main thread");
                let application = NSApplication::sharedApplication(mtm);
                // SAFETY: AppKit resolves a nil target through the active native responder chain.
                unsafe { application.sendAction_to_from(selector, None, None) };
            }
        }
    }
}
