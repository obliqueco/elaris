// SPDX-License-Identifier: GPL-3.0-only

use super::{AppState, TabId, open_extensions};
use elaris_core::pinned_extensions::{PinnedExtension, PinnedExtensions};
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
    /// Pins are shared by all containers and saved in the default profile.
    pub(crate) fn pinned_extensions(&self) -> PinnedExtensions {
        self.app_setting(|settings| settings.pinned_extensions.clone())
    }

    pub(crate) fn is_extension_pinned(&self, id: &str) -> bool {
        self.app_setting(|settings| settings.pinned_extensions.is_pinned(id))
    }

    /// Whether the window's tab layout has a button for the pinned extension `id`, in the toolbar
    /// or the address bar. Controls that pin offer to unpin only then, since a layout without the
    /// button must offer to add it.
    pub(crate) fn extension_pin_shown(&self, id: &str) -> bool {
        let shown = self.pin_shown();
        self.app_setting(|settings| {
            let mut pins = settings.pinned_extensions.iter();
            pins.any(|pin| pin.id == id && shown(pin))
        })
    }

    /// The pinned extensions the window's tab layout has buttons for.
    pub(crate) fn shown_extension_pins(&self) -> PinnedExtensions {
        let mut pins = self.pinned_extensions();
        pins.retain(self.pin_shown());
        pins
    }

    fn pin_shown(&self) -> impl Fn(&PinnedExtension) -> bool {
        let item = ToolbarItem::Extensions;
        // A hidden sidebar's toolbar ends like the horizontal one.
        let toolbar = self.toolbar().contains(item)
            || (self.collapsed_bar() && self.settings.horizontal_toolbar.end.contains(&item));
        let address_bar = !self.horizontal_tabs();
        move |pin| toolbar || (address_bar && pin.address_bar)
    }

    pub(crate) fn extension_popup_pin(&self) -> Option<&str> {
        let (source, id) = self.extensions_page.pin_launch.as_ref()?;
        let popup = self.browser.extension_popup()?;
        let tab = self.browser.active_tab()?;
        (tab.id() == *source
            && self.extension_pin_shown(id)
            && self
                .browser
                .extension_buttons(tab)
                .any(|button| button.id == *id && button.name == popup.name))
        .then_some(id)
    }

    /// Pins an installed extension to the toolbar, or takes it off. Pinning also puts the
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
        if pins.set_pinned(id, name, pinned) {
            self.save_pinned_extensions(pins);
        }
        if pinned && !self.toolbar().contains(ToolbarItem::Extensions) {
            self.edit_toolbar(|toolbar| {
                toolbar.place(ToolbarItem::Extensions, None, (ToolbarArea::End, 0));
            });
        }
    }

    /// Pins an extension where the tab layout offers it: the address bar, or the toolbar with
    /// horizontal tabs. Unpinning takes the pin away from either.
    pub(crate) fn set_address_pin(&mut self, id: &str, name: &str, pinned: bool) {
        if !pinned || self.horizontal_tabs() {
            self.set_toolbar_pin(id, name, pinned);
            return;
        }
        self.sync_shared_settings();
        let mut pins = self.pinned_extensions();
        if pins.set_address_pin(id, name, true) {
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
        let button = self
            .browser
            .extension_buttons(tab)
            .find(|button| button.id == id)?;
        Some((tab.id(), button.clone()))
    }

    pub(crate) fn run_toolbar_extension(&mut self, id: &str, serial: u64, pinned: bool) {
        let Some((tab, button)) = self.pinned_extension_target(id) else {
            return;
        };
        if !button.enabled || button.serial != serial {
            return;
        }
        self.extensions_page.pin_launch = pinned.then(|| (tab, id.to_owned()));
        self.browser.send(
            tab,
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
