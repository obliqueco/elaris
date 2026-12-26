// SPDX-License-Identifier: GPL-3.0-only

use super::{AppState, TabId, open_extensions};
use elaris_core::pinned_extensions::PinnedExtensions;
use elaris_core::settings::{SettingsChange, ToolbarArea, ToolbarItem};
use elaris_ui::{Pixels, Tx};

pub(super) struct PinIcon {
    original: Pixels,
    inactive: Pixels,
}

impl PinIcon {
    fn new(original: &Pixels) -> Self {
        let inactive = original
            .to_rgba()
            .map(|(width, height, bytes)| crate::tab::greyscale_icon(width, height, bytes))
            .unwrap_or_default();
        Self {
            original: original.clone(),
            inactive,
        }
    }
}

impl AppState {
    /// The pinned extensions. Extensions are the default profile's alone, and so are their pins,
    /// whichever profile's space is on screen.
    pub(crate) fn pinned_extensions(&self) -> PinnedExtensions {
        self.app_setting(|settings| settings.pinned_extensions.clone())
    }

    pub(crate) fn is_extension_pinned(&self, id: &str) -> bool {
        self.app_setting(|settings| settings.pinned_extensions.is_pinned(id))
    }

    pub(crate) fn extension_popup_pin(&self) -> Option<&str> {
        let (source, id) = self.extensions_page.pin_launch.as_ref()?;
        let popup = self.browser.extension_popup()?;
        let tab = self.browser.active_tab()?;
        (tab.id() == *source
            && self.is_extension_pinned(id)
            && (self.toolbar().contains(ToolbarItem::Extensions)
                || (!self.horizontal_tabs() && self.settings.pinned_extensions.in_address_bar(id)))
            && tab
                .extensions
                .iter()
                .flatten()
                .any(|button| button.id == *id && button.name == popup.name))
        .then_some(id)
    }

    /// Pins an installed extension to the toolbar, or takes it off. The first pin also puts the
    /// Pinned Extensions button on the toolbar if the user had removed it.
    pub(crate) fn set_extension_pinned(&mut self, id: &str, pinned: bool) {
        let Some(name) = self
            .extensions_page
            .list
            .iter()
            .flatten()
            .find(|extension| extension.id == id)
            .map(|extension| extension.name.clone())
        else {
            return;
        };
        self.set_toolbar_pin(id, &name, pinned);
    }

    pub(crate) fn set_toolbar_pin(&mut self, id: &str, name: &str, pinned: bool) {
        self.sync_shared_settings();
        let mut pins = self.pinned_extensions();
        if !pins.set_pinned(id, name, pinned) {
            return;
        }
        self.save_pinned_extensions(pins);
        if pinned && !self.toolbar().contains(ToolbarItem::Extensions) {
            self.edit_toolbar(|toolbar| {
                toolbar.place(ToolbarItem::Extensions, None, (ToolbarArea::End, 0));
            });
        }
    }

    pub(crate) fn set_address_pin(&mut self, id: &str, name: &str, pinned: bool) {
        if self.horizontal_tabs() {
            self.set_toolbar_pin(id, name, pinned);
            return;
        }
        self.sync_shared_settings();
        let mut pins = self.pinned_extensions();
        if pins.set_address_pin(id, name, pinned) {
            self.save_pinned_extensions(pins);
        }
    }

    fn save_pinned_extensions(&mut self, pins: PinnedExtensions) {
        let change = SettingsChange::PinnedExtensions(pins.clone());
        self.save_app_setting(change, |settings| settings.pinned_extensions = pins);
        self.remember_pinned_icons();
    }

    /// Forgets the pins of extensions the engine no longer lists, and takes in renames.
    pub(in crate::app) fn sync_pinned_extensions(&mut self) {
        let Some(list) = &self.extensions_page.list else {
            return;
        };
        let installed = list
            .iter()
            .filter(|extension| !extension.removal_pending)
            .map(|extension| (extension.id.as_str(), extension.name.as_str()));
        let mut pins = self.pinned_extensions();
        if pins.sync(installed) {
            self.save_pinned_extensions(pins);
        }
    }

    pub(super) fn remember_pinned_icons(&mut self) {
        let pins = self.pinned_extensions();
        let icons = &mut self.extensions_page.pins;
        icons.retain(|id, _| pins.is_pinned(id));
        if pins.is_empty() {
            return;
        }
        let buttons = self
            .browser
            .active_tab()
            .and_then(|tab| tab.extensions.as_ref())
            .into_iter()
            .flatten();
        for pin in pins.iter() {
            let icon = self
                .extensions_page
                .installed_icons
                .as_ref()
                .and_then(|installed| installed.get(&pin.id))
                .or_else(|| {
                    buttons
                        .clone()
                        .find(|button| button.id == pin.id)
                        .and_then(|button| button.icon.as_ref())
                });
            if let Some(icon) = icon
                && icons
                    .get(&pin.id)
                    .is_none_or(|old| old.original.signature() != icon.signature())
            {
                icons.insert(pin.id.clone(), PinIcon::new(icon));
            }
        }
    }

    pub(crate) fn inactive_extension_icon(&self, id: &str) -> Option<&Pixels> {
        self.extensions_page.pins.get(id).map(|icon| &icon.inactive)
    }

    pub(crate) fn pinned_extension_icon(&self, id: &str) -> Option<&elaris_ui::Pixels> {
        self.extensions_page
            .installed_icons
            .as_ref()
            .and_then(|icons| icons.get(id))
            .or_else(|| self.extensions_page.pins.get(id).map(|icon| &icon.original))
            .or_else(|| {
                self.browser
                    .tabs()
                    .iter()
                    .flat_map(|tab| tab.extensions.iter().flatten())
                    .find(|button| button.id == id && button.icon.is_some())
                    .and_then(|button| button.icon.as_ref())
            })
    }

    /// The live button of the extension `id` and the tab to press it on. Only the active website
    /// tab has buttons to press.
    pub(crate) fn pinned_extension_target(
        &self,
        id: &str,
    ) -> Option<(TabId, std::sync::Arc<crate::tab::TabExtensionButton>)> {
        let tab = self.browser.active_tab().filter(|tab| !tab.is_internal())?;
        let button = tab
            .extensions
            .iter()
            .flatten()
            .find(|button| button.id == id)?;
        Some((tab.id(), button.clone()))
    }

    pub(crate) fn run_toolbar_extension(&mut self, id: &str, serial: u64, pinned: bool) {
        if !self.extension_actions_allowed() {
            return;
        }
        let Some(tab) = self.browser.active_tab().filter(|tab| !tab.is_internal()) else {
            return;
        };
        if !tab
            .extensions
            .iter()
            .flatten()
            .any(|button| button.enabled && button.id == id && button.serial == serial)
        {
            return;
        }
        self.extensions_page.pin_launch = pinned.then(|| (tab.id(), id.to_owned()));
        self.browser.send(
            tab.id(),
            crate::engine::ViewCommand::Extension(elaris::ladybird::ExtensionCommand::Click(
                serial,
            )),
        );
    }

    /// Presses the toolbar button of the pinned extension `id`: the extension's own button on the
    /// page being shown, or the Extensions page when that page has none to press. A button drawn
    /// before another window took the pin away does nothing.
    pub(crate) fn press_pinned_extension(&mut self, id: &str, tx: &mut Tx) {
        self.sync_shared_settings();
        if !self.extension_actions_allowed() || !self.is_extension_pinned(id) {
            return;
        }
        if self
            .browser
            .active_tab()
            .is_none_or(|tab| tab.is_internal())
        {
            return;
        }
        let live = self.pinned_extension_target(id);
        match live {
            Some((_, button)) => self.run_toolbar_extension(&button.id, button.serial, true),
            None if self.extension_controls_allowed() => open_extensions(self, tx),
            None => {}
        }
    }
}
