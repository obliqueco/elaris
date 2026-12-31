// SPDX-License-Identifier: GPL-3.0-only

//! Rounded webpage panes and their pointer, wheel, and keyboard input.

mod arrange;
mod crash;
mod divider;
mod input;
mod layout;
pub(crate) mod menu;
mod overlay;
mod page;
mod panel;
mod panes;
mod picker;
mod shell;
mod swipe;
mod toolbar;

pub(crate) use arrange::{PaneDrag, PaneHandle, poll_handle};
#[cfg(target_os = "macos")]
pub(crate) use input::{PageEdit, menu_edit, redo};
pub(crate) use input::{ime, ime_target, paste};
pub(super) use input::{mouse_kind, page_key};
pub(super) use overlay::header_right_gap;
pub(crate) use overlay::{page_origin, pane_right_gap};
pub(super) use page::{page_hover, page_surface};
pub(crate) use panes::{DropPreview, drop_preview, focus_key, over_page, page_focus_key};
pub(crate) use picker::PICKER;
pub(super) use shell::top_inset;
pub(crate) use shell::view;
pub(crate) use swipe::SwipeMotion;
pub(super) use toolbar::{
    field_width, floating as floating_toolbar, hovered as toolbar_hovered, opaque_over,
    shrunk as toolbar_shrunk,
};

pub(super) fn ime_cursor(
    state: &crate::app::AppState,
    tab: &crate::tab::Tab,
    key: &'static str,
) -> Option<elaris_ui::El> {
    let caret = tab.ime_caret.as_ref()?;
    let browser = &state.browser;
    (browser.page_focused() && browser.input_page() == Some(tab.id())).then(|| {
        elaris_ui::el()
            .key(key)
            .absolute(0.0, 0.0)
            .live_rect(caret.sync_area(browser.scale()))
            .ime_cursor()
    })
}
