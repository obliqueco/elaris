// SPDX-License-Identifier: GPL-3.0-only

//! The window's display state: viewport, scale, appearance, focus, and page thumbnails.

use super::Browser;
use std::sync::Arc;

use crate::engine::{Command, ViewCommand};
use crate::tab::{Tab, TabId};

impl Browser {
    pub(crate) fn fullscreen_tab(&self) -> Option<&Tab> {
        self.active_tab().filter(|tab| tab.web_fullscreen)
    }

    pub(crate) fn exit_web_fullscreen(&self) -> bool {
        if let Some(tab) = self.active_tab().filter(|tab| tab.wants_fullscreen()) {
            self.send(tab.id(), ViewCommand::ExitWebFullscreen);
            return true;
        }
        false
    }

    pub(crate) fn note_scale(&self, display_scale: f32, ui_zoom: f32) {
        self.window.display_scale.set(display_scale);
        self.window.ui_zoom.set(ui_zoom);
    }

    pub(crate) fn ui_zoom(&self) -> f32 {
        self.window.ui_zoom.get()
    }

    /// Web pages and global screen coordinates use the desktop's pixels per point.
    pub(crate) fn display_scale(&self) -> f32 {
        self.window.display_scale.get()
    }

    /// Device pixels per interface point for layout and input.
    pub(crate) fn scale(&self) -> f32 {
        self.display_scale() * self.ui_zoom()
    }

    /// Records whether the interface is dark, so pages follow it. The view calls it as it
    /// builds, because only the view knows the system's appearance; a change goes to the engine
    /// at once, since no poll may follow this build.
    pub(crate) fn note_dark(&self, dark: bool) {
        self.window.dark.set(Some(dark));
        self.send_color_scheme();
    }

    /// Records this window's page text selection colours, as `0xAARRGGBB` for light and dark
    /// pages. A change goes to the window's open pages at once, since no poll may follow this
    /// build; [`Self::sync_engine`] tells the pages that open or arrive later.
    pub(crate) fn note_selection_colors(&self, light: u32, dark: u32) {
        let colors = Some([light, dark]);
        if self.window.selection_colors.replace(colors) == colors {
            return;
        }
        let Some(engine) = &self.engine else {
            return;
        };
        let pass = engine.batch();
        for tab in self
            .tabs
            .iter()
            .chain(self.peek.as_ref().map(|peek| peek.page.as_ref()))
            .chain(self.sidebar_pages())
        {
            if let Some(engine) = tab.handle(&self.engines)
                && let Some(command) = tab.selection_colors_command(colors)
            {
                pass.through(&engine).send(command);
            }
        }
    }

    /// Whether the interface drew dark last, once it has drawn.
    #[cfg(elaris_ui = "macos")]
    pub(crate) fn interface_dark(&self) -> Option<bool> {
        self.window.dark.get()
    }

    pub(crate) fn defer_fullscreen_resize(&mut self, deadline: f64) {
        self.window.fullscreen_resize_deadline = Some(deadline);
        self.window.sidebar_resize_hold = None;
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn confirm_fullscreen_size(&mut self, size: (u32, u32), scale: f64) {
        // Geometry can arrive before layout. Only release the wait for the bounds we already have.
        let window = &self.window;
        if window.fullscreen_resize_deadline.is_some()
            && self.display_scale() == scale as f32
            && window
                .size
                .map(|n| crate::input::device(n, self.scale()) as u32)
                == [size.0, size.1]
        {
            self.window.fullscreen_resize_deadline = None;
            self.sync_engine();
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn answer_fullscreen_resize(&mut self) {
        if self.active_tab().is_some_and(|tab| {
            tab.engine.fullscreen_resize_pending
                && (!tab.wants_fullscreen() || self.window.fullscreen_resize_deadline.is_none())
        }) {
            self.sync_engine();
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn window_size(&self) -> [f32; 2] {
        self.window.size
    }

    pub(crate) fn contains_window_point(&self, [x, y]: [f32; 2]) -> bool {
        let [width, height] = self.window.size;
        (0.0..width).contains(&x) && (0.0..height).contains(&y)
    }

    pub(crate) fn window_resized(&mut self, size: [f32; 2]) {
        if self.window.size != size {
            self.window.size = size;
            self.window.sidebar_resize_hold = None;
        }
        #[cfg(target_os = "linux")]
        {
            self.window.fullscreen_resize_deadline = None;
            self.answer_fullscreen_resize();
        }
    }

    pub(crate) fn expire_fullscreen_resize(&mut self, clock: f64) {
        if self
            .window
            .fullscreen_resize_deadline
            .is_some_and(|deadline| clock >= deadline)
        {
            self.window.fullscreen_resize_deadline = None;
        }
    }

    pub(crate) fn hold_sidebar_resize(&mut self, deadline: f64) {
        let tabs = self.visible_tabs().into_iter().flatten().collect();
        self.window.sidebar_resize_hold = Some(super::state::SidebarResizeHold { tabs, deadline });
    }

    pub(crate) fn release_sidebar_resize(&mut self) {
        if self.window.sidebar_resize_hold.take().is_some() {
            self.sync_engine_with_resize(false);
        }
    }

    pub(crate) fn expire_sidebar_resize(&mut self, clock: f64) {
        if self
            .window
            .sidebar_resize_hold
            .as_ref()
            .is_some_and(|hold| clock >= hold.deadline)
        {
            self.release_sidebar_resize();
        }
    }

    pub(crate) fn set_viewport(&mut self, size: [f32; 2]) {
        self.update_viewport(size, true);
    }

    pub(crate) fn resize_viewport_async(&mut self, size: [f32; 2]) {
        self.update_viewport(size, false);
    }

    fn update_viewport(&mut self, size: [f32; 2], wait_for_frame: bool) {
        let previous = std::mem::replace(&mut self.window.viewport, size);
        // Wait for the wider layout on close. A poll before it can still see the
        // narrower target of an opening that the user just reversed.
        if size[0] > previous[0] {
            self.window.sidebar_resize_hold = None;
        }
        // Leave first loads to the normal poll. During a resize, let Ladybird
        // start layout before the host presents the new bounds.
        if previous != size && previous.into_iter().all(|extent| extent > 0.0) {
            self.sync_engine_with_resize(wait_for_frame);
        }
    }

    pub(crate) fn content_width(&self) -> f32 {
        self.window.viewport[0]
    }

    pub(crate) fn pane_width(&self, side: usize) -> f32 {
        self.displayed_split()
            .map_or(self.content_width(), |split| {
                split.pane_rect(
                    [0.0, 0.0, self.content_width(), self.window.viewport[1]],
                    side,
                )[2]
            })
    }

    pub(crate) fn window_focused(&self) -> bool {
        self.window.focused
    }

    pub(crate) fn thumbnail(&self, id: TabId) -> Option<Arc<elaris_ui::Pixels>> {
        let tab = self.tab(id).filter(|tab| !tab.is_internal())?;
        tab.thumbnail.as_ref()?.get(&tab.surface)
    }

    pub(crate) fn set_window_focus(&mut self, focused: bool) {
        if !focused {
            #[cfg(target_os = "linux")]
            self.release_window_keys();
            self.reset_input();
        }
        self.window.focused = focused;
    }

    /// Pauses the window's pages until the window becomes visible again.
    pub(crate) fn suspend_window(&mut self) {
        self.hide_window_views(false);
    }

    pub(super) fn hide_window_views(&mut self, closing: bool) {
        self.set_window_focus(false);
        self.window.suspended = true;
        self.dismiss_peek();
        for tab in &mut self.tabs {
            let Some(engine) = tab.handle(&self.engines) else {
                continue;
            };
            if tab.is_internal() || !tab.engine.opened {
                continue;
            }
            if !closing
                && let Some(tools) = &mut tab.devtools
                && let Some(command) = tools.watch_elements(false)
            {
                let command = ViewCommand::DevTools(tools.document, command);
                engine.send(Command::View(tab.id(), command));
            }
            if tab.engine.focused {
                tab.engine.focused = false;
                engine.send(Command::View(tab.id(), ViewCommand::Focus(false)));
            }
            if !tab.engine.hidden {
                tab.engine.hidden = true;
                if closing {
                    // This view will be destroyed before it can use a final preview.
                    tab.surface.request_preview_invalidation();
                }
                engine.send(Command::View(tab.id(), ViewCommand::Visible(false)));
            }
        }
    }

    /// Lets the next engine sync show the pages that are visible in this window again.
    pub(crate) fn resume_window(&mut self) {
        self.window.suspended = false;
    }

    pub(crate) fn set_viewport_focus(&mut self, focused: bool) -> bool {
        let changed = self.window.viewport_focused != focused;
        if self.window.viewport_focused && !focused {
            self.reset_input();
        }
        self.window.viewport_focused = focused;
        changed
    }
    pub(crate) fn page_focused(&self) -> bool {
        self.window.focused && self.window.viewport_focused
    }
}
