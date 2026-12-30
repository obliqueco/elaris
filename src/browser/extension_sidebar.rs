// SPDX-License-Identifier: GPL-3.0-only

use super::{Browser, Command, Tab, TabId};
use elaris_core::context::{ContainerId, ProfileId};

pub(crate) struct ExtensionSidebar {
    pub(crate) page: Box<Tab>,
    pub(crate) name: String,
    pub(crate) visible: bool,
    pub(crate) focused: bool,
    pub(crate) width: f32,
    pub(crate) bounds: Option<[f32; 4]>,
}

fn container(page: &Tab) -> (ProfileId, ContainerId) {
    (page.profile(), page.container_id())
}

impl Browser {
    /// The open sidebar, while a page of its own container is on screen. Another container's pages
    /// never show it, and it comes back with its own.
    pub(crate) fn shown_sidebar(&self) -> Option<&ExtensionSidebar> {
        self.extension_sidebar
            .as_ref()
            .filter(|panel| self.sidebar_matches(panel))
    }

    fn sidebar_matches(&self, panel: &ExtensionSidebar) -> bool {
        panel.visible
            && self.extensions_run_in(&panel.page)
            && self.container_on_screen() == Some(container(&panel.page))
    }

    pub(crate) fn container_on_screen(&self) -> Option<(ProfileId, ContainerId)> {
        self.active_tab()
            .map(container)
            .or_else(|| self.space_container_key(self.active_space()))
    }

    /// Ladybird keeps a separate open sidebar for each container. Switching containers alone
    /// does not cause it to send a visibility change.
    pub(super) fn select_extension_sidebar(&mut self) {
        if self.hidden_sidebars.is_empty() || self.shown_sidebar().is_some() {
            return;
        }
        if let Some(index) = self
            .hidden_sidebars
            .iter()
            .position(|p| self.sidebar_matches(p))
        {
            let panel = self.hidden_sidebars.swap_remove(index);
            if let Some(mut old) = self.extension_sidebar.replace(panel) {
                old.focused = false;
                self.hidden_sidebars.push(old);
            }
        }
    }

    /// Every extension sidebar page this window holds, on screen or not.
    pub(super) fn sidebar_pages(&self) -> impl Iterator<Item = &Tab> {
        self.extension_sidebar
            .iter()
            .chain(&self.hidden_sidebars)
            .map(|panel| panel.page.as_ref())
    }

    pub(super) fn open_extension_sidebar(&mut self, source: TabId, request: u64, name: String) {
        let Some((site, engine)) = self
            .tab(source)
            .filter(|page| self.extensions_run_in(page))
            .and_then(|page| Some((page.site(), page.handle(&self.engines)?)))
        else {
            return;
        };
        let id = TabId::next_in(self.window.id);
        let mut page = Box::new(Tab::new(id, "about:blank".into()));
        page.engine.pending_load = None;
        page.engine.opened = true;
        page.zoom_override = Some(100);
        page.set_site(site);
        page.set_space(self.active_space);
        engine.send(Command::AdoptExtensionSidebar {
            source,
            request,
            tab: id,
            surface: page.surface.clone(),
            display: self.display,
        });
        let width = self.extension_sidebar.as_ref().map_or(320.0, |p| p.width);
        self.show_sidebar(ExtensionSidebar {
            page,
            name,
            visible: true,
            focused: false,
            width,
            bounds: None,
        });
    }

    fn show_sidebar(&mut self, panel: ExtensionSidebar) {
        let owner = container(&panel.page);
        if let Some(mut old) = self.extension_sidebar.replace(panel) {
            old.focused = false;
            self.hidden_sidebars.push(old);
        }
        for old in &mut self.hidden_sidebars {
            if container(&old.page) == owner {
                old.visible = false;
            }
        }
        self.sync_engine();
    }

    pub(super) fn set_sidebar_visible(&mut self, id: TabId, visible: bool) {
        if let Some(panel) = self
            .extension_sidebar
            .as_mut()
            .filter(|p| p.page.id() == id)
        {
            panel.visible = visible;
            panel.focused &= visible;
            self.sync_engine();
        } else if let Some(index) = self.hidden_sidebars.iter().position(|p| p.page.id() == id) {
            self.hidden_sidebars[index].visible = visible;
            if visible {
                let panel = self.hidden_sidebars.swap_remove(index);
                self.show_sidebar(panel);
            }
        }
    }

    pub(crate) fn layout_extension_sidebar(&mut self, id: TabId, rect: [f32; 4]) {
        if let Some(panel) = self
            .extension_sidebar
            .as_mut()
            .filter(|p| p.page.id() == id)
            && panel.bounds != Some(rect)
        {
            panel.bounds = Some(rect);
            self.sync_engine();
        }
    }

    pub(crate) fn resize_extension_sidebar(&mut self, width: f32) {
        if let Some(panel) = &mut self.extension_sidebar {
            panel.width = width;
        }
    }

    pub(crate) fn focus_extension_sidebar(&mut self, focused: bool) {
        if let Some(panel) = &mut self.extension_sidebar
            && panel.visible
            && panel.focused != focused
        {
            panel.focused = focused;
            self.reset_input();
            self.sync_engine();
        }
    }

    pub(crate) fn close_extension_sidebar(&mut self) -> bool {
        let Some(panel) = self.extension_sidebar.take() else {
            return false;
        };
        if panel.focused {
            self.reset_input();
        }
        self.release_sidebar(panel);
        true
    }

    pub(super) fn sidebar_closed(&mut self, id: TabId) {
        if self
            .extension_sidebar
            .as_ref()
            .is_some_and(|p| p.page.id() == id)
        {
            self.close_extension_sidebar();
        } else if let Some(index) = self.hidden_sidebars.iter().position(|p| p.page.id() == id) {
            let panel = self.hidden_sidebars.swap_remove(index);
            self.release_sidebar(panel);
        }
    }

    pub(super) fn close_all_sidebars(&mut self) {
        self.close_extension_sidebar();
        for panel in std::mem::take(&mut self.hidden_sidebars) {
            self.release_sidebar(panel);
        }
    }

    fn release_sidebar(&self, panel: ExtensionSidebar) {
        let id = panel.page.id();
        if let Some(engine) = panel.page.handle(&self.engines) {
            engine.send(Command::Close(id));
            engine.discard_tab_updates(id);
        }
        id.release();
    }
}
