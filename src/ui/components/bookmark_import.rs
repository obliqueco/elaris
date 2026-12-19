// SPDX-License-Identifier: GPL-3.0-only

//! The pieces of the bookmark import offer, shared by Settings and any first-run screen: one
//! control per browser, and the line saying how the last attempt went.

use elaris_bookmark_import::Source;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, el, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::internal::PageContext;

/// What trails a browser's row: a one-click import, which turns into a loading button while it
/// reads. Nothing trails a browser that has no bookmarks here.
pub(crate) fn source_control(cx: &PageContext, source: Source) -> El {
    let import = &cx.state.bookmark_import;
    if import.running.as_deref() == Some(source.label()) {
        Button::new("Importing…")
            .variant(ButtonVariant::Loading)
            .build(&cx.kit)
    } else if import.is_available(source) {
        Button::new("Import")
            .variant(ButtonVariant::Neutral)
            .on_press(move |state: &mut AppState| state.import_bookmarks_from(source))
            .build(&cx.kit)
            .key(format!("bookmark-import-{}", source.label()))
    } else {
        el()
    }
}

/// How the last import failed, when it did and came from a file (or a browser, per `from_file`),
/// with a way to fix a blocked read. It shows beside the control that was used.
pub(crate) fn failure(cx: &PageContext, from_file: bool) -> Option<El> {
    let status = cx.state.bookmark_import.status.as_ref()?;
    if !status.failed || status.from_file != from_file {
        return None;
    }
    let message = text(status.message.clone())
        .font(type_::BODY)
        .color(cx.theme.danger)
        .wrap();
    let fix = status.needs_disk_access.then(|| {
        Button::new("Open Full Disk Access")
            .variant(ButtonVariant::Neutral)
            .on_press(|state: &mut AppState| state.open_disk_access_settings())
            .build(&cx.kit)
            .key("bookmark-import-disk-access")
    });
    Some(
        col()
            .key("bookmark-import-error")
            .w_full()
            .gap(space::S2)
            .child(message)
            .children(fix),
    )
}
