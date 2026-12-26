// SPDX-License-Identifier: GPL-3.0-only

use std::time::Instant;

use super::{Browser, Tab, should_host_layer};
use crate::browser::{extension_sidebar::ExtensionSidebar, peek};
use crate::engine::{Command, ViewCommand};
use crate::input;

pub(super) fn auxiliary<'a>(
    peek: &'a mut Option<peek::PeekState>,
    sidebar: &'a mut Option<ExtensionSidebar>,
    hidden: &'a mut [ExtensionSidebar],
) -> impl Iterator<Item = &'a mut Tab> {
    peek.iter_mut()
        .map(|p| p.page.as_mut())
        .chain(sidebar.iter_mut().chain(hidden).map(|p| p.page.as_mut()))
}

impl Browser {
    pub(in crate::browser) fn send_color_scheme(&self) {
        if let Some(engine) = &self.engine
            && let Some(command) = self.color_scheme_command()
        {
            engine.send(command);
        }
    }

    fn color_scheme_command(&self) -> Option<Command> {
        let dark = self.window.dark.get()?;
        (self.window.applied_dark.replace(Some(dark)) != Some(dark))
            .then_some(Command::ColorScheme(dark))
    }

    /// Tells the engine what changed about each tab: whether it is shown and focused, the
    /// viewport it lays out in, and its first page.
    pub(in crate::browser) fn sync_engine(&mut self) {
        self.sync_engine_with_resize(true);
    }

    pub(in crate::browser) fn sync_engine_with_resize(&mut self, _wait_for_frame: bool) {
        let Some(engine) = &self.engine else {
            return;
        };
        let pass = engine.batch();
        // Each page's commands go through the handle of the profile it lives in, and the whole
        // pass wakes the engine once.
        let batches: std::collections::HashMap<_, _> = self
            .engines
            .iter()
            .map(|(profile, engine)| (*profile, pass.through(engine)))
            .collect();
        // Before any first load, so the first page lays out in the right scheme.
        if let Some(command) = self.color_scheme_command() {
            pass.send(command);
        }
        let input_page = self.input_page();
        let previous_input = std::mem::replace(&mut self.window.synced_input, input_page);
        let window = &self.window;
        let scale = window.scale.get();
        let split = self.displayed_split();
        let selected = self.selection.active();
        let peek_id = self.peek.as_ref().map(|peek| peek.page.id());
        let peek_origin = match self.extension_popup() {
            Some(popup) => popup.bounds.map(|[x, y, ..]| [x, y]),
            None => self.input.peek_origin,
        };
        let panel_origin = self
            .extension_sidebar
            .as_ref()
            .and_then(|p| p.bounds)
            .map(|[x, y, ..]| [x, y]);
        let panel = self
            .shown_sidebar()
            .filter(|_| self.fullscreen_tab().is_none())
            .map(|p| {
                (
                    p.page.id(),
                    p.bounds
                        .map_or([p.width, window.viewport[1]], |[_, _, w, h]| [w, h]),
                )
            });
        let popup_size = self
            .extension_popup()
            .map(|popup| popup.size(window.viewport));
        let hosted_pages_allowed = self.hosted_pages_allowed;
        // Release the old focus before granting it to a different view.
        if let Some(previous) = previous_input.filter(|id| Some(*id) != input_page) {
            let page = self
                .tab_slot(previous)
                .map(|slot| &mut self.tabs[slot])
                .or_else(|| {
                    auxiliary(
                        &mut self.peek,
                        &mut self.extension_sidebar,
                        &mut self.hidden_sidebars,
                    )
                    .find(|page| page.id() == previous)
                });
            if let Some(page) = page
                && page.engine.focused
                && let Some(engine) = page.handle(&self.engines)
            {
                page.engine.focused = false;
                pass.through(&engine)
                    .send(Command::View(previous, ViewCommand::Focus(false)));
            }
        }
        let scheme_known = window.applied_dark.get().is_some();
        let setup = self.view_setup();
        let now = Instant::now();
        let extra = auxiliary(
            &mut self.peek,
            &mut self.extension_sidebar,
            &mut self.hidden_sidebars,
        );
        for tab in self.tabs.iter_mut().chain(extra) {
            if tab.is_internal() {
                continue;
            }
            let named = tab.container().and_then(|_| tab.handle(&self.engines));
            let batch = named.as_ref().map(|engine| pass.through(engine));
            let Some(engine) = (if tab.container().is_some() {
                batch.as_ref()
            } else {
                batches.get(&tab.profile())
            }) else {
                continue;
            };
            let id = tab.id();
            let active = input_page == Some(id);
            let side = match &split {
                Some(split) => split.panes().iter().position(|pane| *pane == Some(id)),
                None => (selected == Some(id)).then_some(0),
            };
            let is_peek = peek_id == Some(id);
            let panel_size = panel
                .filter(|(owner, _)| *owner == id)
                .map(|(_, size)| size);
            let on_screen =
                !window.suspended && (is_peek || side.is_some() || panel_size.is_some());
            if on_screen {
                tab.last_seen = now;
                tab.kept_awake.clear();
            } else if tab.asleep || (!tab.engine.opened && tab.engine.deferred_load) {
                continue;
            }
            if tab.asleep || !tab.engine.opened {
                setup.open(engine, tab, None);
            }
            let applied = &mut tab.engine;
            let send = |command| engine.send(Command::View(id, command));
            let origin = if is_peek {
                peek_origin
            } else if panel_size.is_some() {
                panel_origin
            } else {
                side.and_then(|i| self.input.pane_origins.get(i).copied().flatten())
            };
            if on_screen && let Some(origin) = origin {
                let pixels = origin.map(|p| input::device(p, scale));
                if applied.screen_origin != Some(pixels) {
                    applied.screen_origin = Some(pixels);
                    send(ViewCommand::ScreenOrigin(pixels));
                }
            }
            if applied.hidden == on_screen {
                applied.hidden = !on_screen;
                send(ViewCommand::Visible(on_screen));
            }
            // A Peek card scales its page, which a layer of its own can't follow; once promoted
            // to a tab, the page moves to one.
            let hosted = should_host_layer(
                hosted_pages_allowed,
                is_peek || panel_size.is_some(),
                tab.surface.hosts_layer(),
                window.suspended,
            );
            if applied.hosted != hosted {
                applied.hosted = hosted;
                send(ViewCommand::HostLayer(hosted));
            }
            // Hidden tabs keep their last layout, unless they have yet to load their first page.
            if on_screen || (applied.pending_load.is_some() && !applied.deferred_load) {
                // A page lays out for the size it is going to while the window still shows its last.
                let entering = tab.fullscreen_change == Some(true);
                let leaving = applied
                    .windowed
                    .filter(|_| tab.fullscreen_change == Some(false));
                let size = if let Some(size) = leaving {
                    size
                } else if entering {
                    window.size
                } else if let Some(size) = panel_size {
                    size
                } else if is_peek {
                    popup_size.unwrap_or_else(|| peek::geometry(window.viewport).page_size())
                } else {
                    side.zip(split).map_or(window.viewport, |(side, split)| {
                        let [width, height] = window.viewport;
                        let [_, _, width, height] =
                            split.pane_rect([0.0, 0.0, width, height], side);
                        [width, height]
                    })
                };
                let [width, height] = size.map(|points| input::device(points, scale));
                let scale = f64::from(scale);
                let wanted = (width, height, scale);
                if width > 0
                    && height > 0
                    && (applied.viewport != Some(wanted) || applied.fullscreen_resize_pending)
                    && (window.fullscreen_resize_deadline.is_none()
                        || applied.viewport.is_none()
                        || leaving.is_some())
                {
                    #[cfg(all(feature = "ladybird-bridge", target_os = "macos"))]
                    if _wait_for_frame && hosted && on_screen && applied.viewport.is_some() {
                        elaris::ladybird::schedule_resize(
                            id.raw(),
                            width,
                            height,
                            self.display.refresh_rate,
                        );
                    }
                    send(ViewCommand::Resize {
                        width,
                        height,
                        scale,
                    });
                    applied.fullscreen_resize_pending = false;
                    applied.viewport = Some(wanted);
                }
            }
            // The first load waits for a viewport and the colour scheme, so the page lays out
            // at its real size and never starts in the wrong scheme.
            if applied.viewport.is_some()
                && scheme_known
                && (on_screen || !applied.deferred_load)
                && let Some(url) = applied.pending_load.take()
            {
                tab.surface.request_preview_invalidation();
                send(if std::mem::take(&mut applied.restore) {
                    ViewCommand::Restore(url)
                } else {
                    tab.note_load(&url);
                    ViewCommand::Load(url)
                });
            }
            let focused = !window.suspended && active && window.focused && window.viewport_focused;
            if tab.engine.focused != focused {
                tab.engine.focused = focused;
                send(ViewCommand::Focus(focused));
            }
        }
    }
}
