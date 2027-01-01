// SPDX-License-Identifier: GPL-3.0-only

//! State for the Extensions page, which lists the extensions the user installed and manages them
//! through the engine. The engine answers every action with the list as it then is, so the page
//! never shows a guess.

mod access;
mod catalog;
mod mozilla;
mod pins;

pub(crate) use mozilla::Addon as CatalogAddon;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use elaris::ladybird::{
    ExtensionManagement, ExtensionPrompt, ExtensionPromptKind, InstalledExtension,
};
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::settings::SettingsChange;
use elaris_session::internal::{InternalPage, InternalRoute};
use elaris_ui::{TextEdit, Tx};

use super::AppState;
use crate::browser::Polled;
use crate::engine::ExtensionTarget;
use crate::tab::{ExtensionPageWait, TabId};
use crate::toast::Toast;

thread_local! {
    // All windows run on the UI thread. An ID can name a different installation after removal.
    static REMOVALS: Cell<u64> = const { Cell::new(0) };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExtensionFilter {
    #[default]
    All,
    Enabled,
    Disabled,
    Pinned,
    Private,
    Attention,
}

#[derive(Default)]
pub(crate) struct ExtensionsPage {
    pub(crate) pin_launch: Option<(TabId, String)>,
    pub(crate) catalog: catalog::Catalog,
    pub(crate) search: TextEdit,
    pub(crate) filter: ExtensionFilter,
    pub(crate) removing: Option<String>,
    /// The installed extensions, once the engine has listed them.
    pub(crate) list: Option<Vec<InstalledExtension>>,
    pub(crate) list_revision: u64,
    /// Why they could not be listed.
    pub(crate) load_error: Option<String>,
    /// Extensions showing what they may do, by ID.
    pub(crate) expanded: BTreeSet<String>,
    active: Option<TabId>,
    /// The other Elaris page last shown, which asked the engine for the list so the site controls
    /// can name the installed extensions there.
    listed_for: Option<TabId>,
    pins: BTreeMap<String, pins::PinIcon>,
    pub(super) installed_icons: Option<crate::engine::ExtensionIcons>,
}

impl AppState {
    /// Gives the waiting New Tab on screen the extension's page once the engine has named it. The
    /// others wait until they are shown, and one the user typed in or navigated keeps its own page.
    pub(super) fn finish_pending_new_tab(&mut self) -> bool {
        let Some(tab) = self
            .browser
            .active_tab()
            .filter(|tab| tab.extension_page_wait != ExtensionPageWait::None)
        else {
            return false;
        };
        let (id, profile, fresh) = (tab.id(), tab.profile(), tab.is_fresh_new_tab());
        // The omnibox can still hold what was typed in the tab shown before.
        self.sync_omnibox_tab();
        let typed = self.omnibox.open && !self.omnibox.input.text.is_empty();
        if fresh && !typed {
            if self.browser.awaiting_extension_bindings(profile) {
                return false;
            }
            if self.browser.finish_initial_new_tab() {
                return true;
            }
        }
        if let Some(tab) = self.browser.tab_mut(id) {
            tab.extension_page_wait = ExtensionPageWait::None;
        }
        false
    }

    pub(crate) fn open_toolbar_extensions(&mut self) {
        self.open_keyed_dropdown("toolbar-extensions");
        if self.extensions_manageable()
            && let Some(tab) = self.browser.active_tab()
            && !tab.is_internal()
        {
            self.request_extensions(tab.id(), ExtensionManagement::List);
        }
    }

    pub(super) fn active_extensions_tab(&self) -> Option<TabId> {
        let tab = self.browser.active_tab()?;
        (tab.internal == Some(InternalRoute::Page(InternalPage::Extensions))).then(|| tab.id())
    }

    /// Whether the page on screen may pin, remove and open the settings of extensions: only the
    /// default profile's pages in an ordinary window.
    pub(crate) fn extension_controls_allowed(&self) -> bool {
        !self.browser.private
            && self.browser.container_on_screen()
                == Some((ProfileId::DEFAULT, ContainerId::DEFAULT))
    }

    /// Whether any extension may run in the page on screen, whose buttons can then be shown.
    pub(crate) fn extension_actions_allowed(&self) -> bool {
        self.browser
            .container_on_screen()
            .is_some_and(|site| self.browser.extensions_allowed_for(site))
    }

    pub(crate) fn extension_actions_loading(&self) -> bool {
        self.extension_actions_allowed()
            && (self.browser.engine_ready() || cfg!(feature = "ladybird-bridge"))
            && self.browser.engine_error().is_none()
            && self
                .browser
                .active_tab()
                .is_some_and(|tab| !tab.is_internal() && tab.extensions.is_none())
    }

    /// Whether the page on screen can manage the installed extensions now.
    pub(crate) fn extensions_manageable(&self) -> bool {
        self.browser
            .active_tab()
            .is_some_and(|tab| self.browser.extension_engine(tab.id()).is_some())
    }

    /// Lists the extensions when the page is shown, and takes in the engine's answers.
    pub(super) fn poll_extensions(&mut self, polled: &mut Polled, tx: &mut Tx) -> bool {
        let icons = self.browser.extension_icons();
        let icons_changed = match (&icons, &self.extensions_page.installed_icons) {
            (Some(current), Some(old)) => !std::sync::Arc::ptr_eq(current, old),
            (None, None) => false,
            _ => true,
        };
        self.extensions_page.installed_icons = icons;
        if polled.engine_restarted {
            self.extensions_page.pins.clear();
        }
        if polled.changed || icons_changed {
            self.remember_pinned_icons();
        }
        if let Some(error) = self.browser.engine_error() {
            polled.extensions.clear();
            let page = &mut self.extensions_page;
            page.removing = None;
            if page.list.is_none() && page.load_error.as_deref() == Some(error) {
                return false;
            }
            page.list = None;
            page.load_error = Some(error.to_owned());
            return true;
        }
        if polled.engine_restarted {
            polled.extensions.clear();
            polled.extension_installs.clear();
            self.extensions_page.list = None;
            self.extensions_page.removing = None;
        }
        let stale = self.extensions_page.list_revision != REMOVALS.get();
        if stale {
            self.extensions_page.list = None;
            self.extensions_page.list_revision = REMOVALS.get();
        }
        let active = self.active_extensions_tab();
        // Navigation can leave and return to the same tab between polls.
        let needs_list = self.extensions_manageable()
            && self
                .browser
                .active_tab()
                .is_some_and(|tab| tab.is_internal() && tab.extension_review.is_none());
        let mut changed =
            stale || active != self.extensions_page.active || (active.is_some() && needs_list);
        if changed {
            self.extensions_page.removing = None;
            self.extensions_page.active = active;
            if active.is_some() {
                self.extensions_page.load_error = None;
                self.send_extension_action(ExtensionManagement::List);
            }
        }
        let other = self
            .browser
            .active_tab()
            .filter(|tab| tab.is_internal() && Some(tab.id()) != active)
            .map(|tab| tab.id());
        if other != self.extensions_page.listed_for || (other.is_some() && (stale || needs_list)) {
            self.extensions_page.listed_for = other;
            if let Some(tab) = other
                && self.extensions_manageable()
            {
                self.request_extensions(tab, ExtensionManagement::List);
            }
        }
        for (name, tabs) in std::mem::take(&mut polled.extension_installs) {
            self.suggest_reloading_tabs(&name, &tabs, tx);
            changed = true;
        }
        for (tab, target, result) in std::mem::take(&mut polled.extensions) {
            changed = true;
            let revision = REMOVALS.get();
            let visit = match target {
                ExtensionTarget::Visit(visit) => visit,
                ExtensionTarget::Removal { id, visit } => {
                    if let Ok(list) = &result {
                        self.confirm_extension_removal(&id, &list.extensions);
                    }
                    let Some(visit) = visit else {
                        continue;
                    };
                    visit
                }
            };
            let Some(review) = self
                .browser
                .tab_mut(tab)
                .and_then(|page| page.extension_review.as_mut())
                .filter(|review| review.visit == visit)
            else {
                if let Ok(list) = result
                    && let Some(prompt) = list.prompt.map(|p| p.into_prompt())
                    && prompt.kind == ExtensionPromptKind::Install
                {
                    self.browser.manage_extensions(
                        tab,
                        ExtensionTarget::Visit(visit),
                        ExtensionManagement::Answer(prompt.token, false),
                    );
                }
                continue;
            };
            let current = review.pending.pop_front() == Some(revision);
            match result {
                Ok(list) => {
                    if let Some(prompt) = list.prompt {
                        review.prompts.push_back(prompt.into_prompt());
                    }
                    // A package review still needs its answer even when its list is obsolete.
                    if !current {
                        self.advance_extension_review(tab);
                        continue;
                    }
                    let page = &mut self.extensions_page;
                    page.list_revision = REMOVALS.get();
                    page.load_error = None;
                    page.expanded
                        .retain(|id| list.extensions.iter().any(|extension| extension.id == *id));
                    page.removing.take_if(|id| {
                        !list
                            .extensions
                            .iter()
                            .any(|e| e.id == *id && !e.removal_pending)
                    });
                    page.list = Some(list.extensions);
                    self.sync_pinned_extensions();
                    if let Some(url) = list.options_url
                        && self.active_extensions_tab() == Some(tab)
                        && self.browser.extensions_allowed(tab)
                    {
                        self.show_extension_options(url, tx);
                    }
                }
                Err(error)
                    if self.extensions_page.list.is_some() || !review.packages.is_empty() =>
                {
                    review.prompts.push_back(notice(&error));
                }
                Err(error) => self.extensions_page.load_error = Some(error),
            }
            self.advance_extension_review(tab);
        }
        self.poll_catalog() || changed || icons_changed
    }

    /// Ladybird runs a new extension only in pages loaded after it, so the open ones need a reload.
    pub(super) fn suggest_reloading_tabs(&mut self, name: &str, tabs: &[TabId], tx: &mut Tx) {
        if self.browser.has_open_extension_website(tabs) {
            self.toasts.show(
                tx,
                Toast::new(format!("{name} installed"))
                    .detail("Reload open tabs to use it there")
                    .persistent(),
            );
        }
    }

    /// Only reconcile the requested extension: another window may have pinned a new install
    /// since the engine took this snapshot.
    fn confirm_extension_removal(&mut self, id: &str, installed: &[InstalledExtension]) {
        if installed.iter().any(|e| e.id == id && !e.removal_pending) {
            return;
        }
        REMOVALS.set(REMOVALS.get() + 1);
        crate::engine::wake_all_windows();
        self.set_toolbar_pin(id, "", false);
        self.change_extension_access(|access| access.forget_extension(id));
        self.extensions_page.expanded.remove(id);
        if let Some(cached) = &mut self.extensions_page.list {
            cached.retain(|e| e.id != id);
        }
    }

    /// Asks the engine to do `action` for the page, which it answers with the list after.
    fn send_extension_action(&mut self, action: ExtensionManagement) {
        let Some(tab) = self
            .active_extensions_tab()
            .filter(|id| Some(*id) == self.extensions_page.active)
        else {
            return;
        };
        if !self.browser.engine_ready() {
            #[cfg(feature = "ladybird-bridge")]
            if self.shields.starting.is_some() {
                return;
            }
            self.extensions_page.load_error =
                Some("Extensions require a build with Ladybird.".into());
            return;
        }
        if !self.browser.extensions_allowed(tab) {
            self.extensions_page.load_error =
                Some("Manage extensions in a regular tab using the original container.".into());
            return;
        }
        self.request_extensions(tab, action);
    }

    fn request_extensions(&mut self, tab: TabId, action: ExtensionManagement) {
        let Some(page) = self.browser.tab_mut(tab) else {
            return;
        };
        let review = page.extension_review.get_or_insert_default();
        let visit = review.visit;
        let target = match &action {
            ExtensionManagement::Remove(id) => ExtensionTarget::Removal {
                id: id.clone(),
                visit: Some(visit),
            },
            _ => ExtensionTarget::Visit(visit),
        };
        review.pending.push_back(REMOVALS.get());
        if !self.browser.manage_extensions(tab, target, action) {
            self.extensions_page.load_error = Some("This build has no web engine.".into());
            if let Some(page) = self.browser.tab_mut(tab) {
                page.extension_review = None;
            }
        }
    }

    pub(crate) fn set_extension_enabled(&mut self, id: &str, enabled: bool) {
        self.send_extension_action(ExtensionManagement::SetEnabled(id.to_owned(), enabled));
    }

    pub(crate) fn retry_extensions(&mut self) {
        self.extensions_page.load_error = None;
        self.send_extension_action(ExtensionManagement::List);
    }

    pub(crate) fn reset_extension_filters(&mut self, tx: &mut Tx) {
        self.extensions_page.search.clear();
        self.extensions_page.filter = ExtensionFilter::All;
        tx.scroll_to_instant(crate::ui::EXTENSIONS_SCROLL, 0.0, 0.0);
    }

    pub(crate) fn show_extension_details(&mut self, id: &str, tx: &mut Tx) {
        open_extensions(self, tx);
        self.extensions_page.expanded.insert(id.to_owned());
        tx.focus_when_shown(format!("extension-permissions-{id}"), true);
    }

    pub(crate) fn set_extension_private_browsing_allowed(&mut self, id: &str, allowed: bool) {
        self.send_extension_action(ExtensionManagement::SetPrivateBrowsingAllowed(
            id.to_owned(),
            allowed,
        ));
    }

    pub(crate) fn remove_extension(&mut self, id: &str) {
        self.send_extension_action(ExtensionManagement::Remove(id.to_owned()));
    }

    pub(crate) fn review_extension(&mut self, id: &str) {
        self.send_extension_action(ExtensionManagement::Review(id.to_owned()));
    }

    pub(crate) fn open_extension_options(&mut self, id: &str) {
        self.send_extension_action(ExtensionManagement::Options(id.to_owned()));
    }

    fn show_extension_options(&mut self, url: String, tx: &mut Tx) {
        let existing = self.browser.tabs().iter().find(|tab| {
            tab.default_context()
                && self.browser.home_space(tab).is_some()
                && tab.url.split('#').next() == url.split('#').next()
        });
        if let Some(tab) = existing {
            self.activate(tab.id());
        } else {
            // Like an extension new-tab override, this is a package URL verified by Ladybird.
            let tab = self.browser.insert_tab(url, ProfileId::DEFAULT);
            if let Err(error) = self.bring_to_front(tab, true) {
                self.address_error = Some(error.to_string());
                return;
            }
        }
        super::focus_opened_tab(self, tx);
    }

    pub(crate) fn toggle_extension_permissions(&mut self, id: &str) {
        let expanded = &mut self.extensions_page.expanded;
        if !expanded.remove(id) {
            expanded.insert(id.to_owned());
        }
    }

    pub(crate) fn choose_extension_to_install(&mut self, tx: &mut Tx) {
        let Some(tab) = self
            .active_extensions_tab()
            .filter(|_| self.extensions_manageable())
        else {
            return;
        };
        let Some(review) = self
            .browser
            .tab(tab)
            .and_then(|page| page.extension_review.as_ref())
        else {
            return;
        };
        let visit = review.visit;
        let options = elaris_ui::FileDialogOptions {
            title: "Install Extension".into(),
            ..Default::default()
        }
        .filter("Extension", &["xpi", "zip"]);
        tx.open_files(
            options,
            move |state: &mut AppState, result, tx| match result {
                Ok(Some(paths)) => {
                    if state.browser.extension_engine(tab).is_some()
                        && let Some(page) = state.browser.tab_mut(tab)
                        && let Some(review) = &mut page.extension_review
                        && review.visit == visit
                    {
                        review.packages.extend(paths);
                        state.sync_shared_settings();
                        state.advance_extension_review(tab);
                    }
                }
                Ok(None) => {}
                Err(error) => state.toasts.show(tx, error.to_string()),
            },
        );
    }

    // Every management action returns a list and may include a prompt. Drain all
    // replies and dismiss any notices before asking about the next package.
    fn advance_extension_review(&mut self, tab: TabId) {
        let acknowledged = self.app_setting(|settings| settings.extension_warning_acknowledged);
        let Some(page) = self.browser.tab_mut(tab) else {
            return;
        };
        let Some(review) = &mut page.extension_review else {
            return;
        };
        if page.extension_prompt.is_some() || review.install_warning {
            return;
        }
        if let Some(prompt) = review.prompts.pop_front() {
            page.extension_prompt = Some(prompt);
        } else if review.pending.is_empty() {
            if !acknowledged && !review.packages.is_empty() {
                review.install_warning = true;
            } else if let Some(path) = review.packages.pop_front() {
                self.request_extensions(tab, ExtensionManagement::Install(path));
            } else {
                review.download = None;
            }
        }
    }

    pub(crate) fn answer_extension_warning(&mut self, tab: TabId, visit: u64, proceed: bool) {
        if !self.browser.visible_tabs().contains(&Some(tab))
            || !self
                .browser
                .extension_engine(tab)
                .is_some_and(|engine| engine.generation() == engine.restarts())
        {
            return;
        }
        let Some(review) = self
            .browser
            .tab_mut(tab)
            .and_then(|page| page.extension_review.as_mut())
            .filter(|review| review.visit == visit && review.install_warning)
        else {
            return;
        };
        review.install_warning = false;
        if proceed {
            self.save_app_setting(SettingsChange::ExtensionWarningAcknowledged, |settings| {
                settings.extension_warning_acknowledged = true;
            });
        } else {
            review.packages.clear();
            review.download = None;
            self.extensions_page.catalog.cancel_download(tab, visit);
        }
        self.advance_extension_review(tab);
    }

    /// Answers a prompt on `tab`: an install is accepted or declined by the engine, and a notice
    /// is only dismissed. A web page's prompt goes to its own view.
    pub(crate) fn answer_extension_prompt(&mut self, tab: TabId, token: u64, accepted: bool) {
        use elaris::ladybird::ExtensionCommand;
        let Some(page) = self.browser.page_mut(tab) else {
            return;
        };
        let Some(prompt) = page
            .extension_prompt
            .take_if(|prompt| prompt.token == token)
        else {
            return;
        };
        let on_extensions = page.internal == Some(InternalRoute::Page(InternalPage::Extensions));
        if !page.is_internal() {
            self.browser.send(
                tab,
                crate::engine::ViewCommand::Extension(ExtensionCommand::Answer(token, accepted)),
            );
        } else if on_extensions
            && prompt.kind == ExtensionPromptKind::Install
            && self.browser.extension_engine(tab).is_some()
        {
            self.request_extensions(tab, ExtensionManagement::Answer(token, accepted));
        } else {
            self.advance_extension_review(tab);
        }
    }
}

/// What a failed action tells the user, shaped as the engine's own notices are.
fn notice(error: &str) -> ExtensionPrompt {
    ExtensionPrompt {
        token: 0,
        kind: ExtensionPromptKind::Notice,
        message: format!("Extensions\n\n{error}"),
    }
}

/// Opens the existing Extensions tab, or creates it once. From a page that may manage extensions
/// that is a tab of the default profile, whichever profile the space browses with.
pub(crate) fn open_extensions(state: &mut AppState, tx: &mut Tx) {
    state.dismiss_find();
    state.omnibox.close();
    state.extensions_page.catalog.open = false;
    state.extensions_page.removing = None;
    state.reset_extension_filters(tx);
    let page = InternalPage::Extensions;
    let (existing, owner) = if state.extension_controls_allowed() {
        let owner = ProfileId::DEFAULT;
        (state.browser.internal_tab_of(page, owner), owner)
    } else {
        let owner = state.browser.active_profile();
        (state.browser.internal_tab(page), owner)
    };
    let tab = existing.unwrap_or_else(|| {
        state
            .open_tab_as(page.address(), owner)
            .expect("valid built-in Extensions route")
    });
    state.activate_internal_tab(tab, tx);
    tx.focus_when_shown(crate::ui::EXTENSIONS_SEARCH, false);
}
