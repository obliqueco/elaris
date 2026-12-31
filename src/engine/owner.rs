// SPDX-License-Identifier: GPL-3.0-only

//! Which window owns which engine view, and which commands it may send, checked as a command is
//! queued.
//!
//! Every window sends through its own [`Engine`](super::Engine) handle, which carries the owner it
//! was given. Opening a view registers the tab to that owner. A later command for the tab from any
//! other owner is refused before it is queued, so it cannot reach another profile's page, and a
//! view cannot open in a session its window does not belong to. A tab stays its owner's while it
//! sleeps, resets or moves between windows, until the browser releases its identity as it closes
//! for good. Identities are never reused, so a released one cannot open again, and a command for it
//! that finds no entry is left for the engine to drop.

use std::collections::HashMap;
use std::sync::Mutex;

use elaris_core::context::{ContainerId, ContextKey, ProfileId};

use super::{Command, SessionCommand};
use crate::tab::TabId;

/// The profile, container and browsing mode a window's views belong to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Owner {
    pub(crate) profile: ProfileId,
    pub(crate) container: ContainerId,
    pub(crate) private: bool,
}

impl Owner {
    /// What the engine is asked to create this owner's views in.
    pub(crate) fn key(self) -> ContextKey {
        if self.private {
            ContextKey::Private(self.profile)
        } else {
            ContextKey::Persistent(self.profile, self.container)
        }
    }

    /// Whether the engine's own sessions serve this owner without being told which to use.
    pub(crate) fn is_engine_default(self) -> bool {
        self.profile == ProfileId::DEFAULT && self.container == ContainerId::DEFAULT
    }

    /// Whether this is the default profile's ordinary session, whose data and settings the
    /// engine-wide commands change. A private window of that profile is not.
    pub(crate) fn default_session(self) -> bool {
        self.is_engine_default() && !self.private
    }

    /// Whether extensions run here only when a person turns them on: every container but the
    /// default one, and never another profile's private windows.
    pub(crate) fn runs_granted_extensions(self) -> bool {
        !self.private && !self.is_engine_default()
    }

    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(crate) const DEFAULT: Self = Self {
        profile: ProfileId::DEFAULT,
        container: ContainerId::DEFAULT,
        private: false,
    };
}

/// How a command is authorized. Which windows may send it is decided here, at the boundary of the
/// engine, and never by what a window's interface happens to offer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Scope {
    /// Looks of the whole application, such as the colour scheme. Any window may send it.
    Appearance,
    /// Work for every profile, which any ordinary window may ask for with the application's
    /// authority.
    Application,
    /// Reads or ends engine processes, or stops the engine. Needs the
    /// application's authority; a private window may hold it, since nothing here is stored.
    Diagnostic,
    /// Application controls exclusive to the default profile's ordinary windows.
    DefaultApplication,
    /// A setting, permission or data of the default profile's own session. Only that profile's
    /// ordinary windows may change it.
    DefaultSession,
    /// An action on a transfer of the engine's own sessions, ordinary or private.
    Transfer,
    /// One profile's own session, which the command names and holds the lease for.
    Session,
    /// A view, which only the tab's owner may command.
    View,
}

impl Command {
    fn scope(&self) -> Scope {
        match self {
            Self::ColorScheme(_) => Scope::Appearance,
            #[cfg(feature = "ladybird-bridge")]
            Self::ClearOnQuit(..) => Scope::Application,
            Self::SetExtensionAccess(_) => Scope::Application,
            #[cfg(any(test, feature = "ladybird-bridge"))]
            Self::Shutdown => Scope::Diagnostic,
            Self::Processes(_) | Self::MeasureMemory(_) | Self::EndProcess(..) => Scope::Diagnostic,
            Self::Extensions(..) | Self::SetSpareRenderer(_) => Scope::DefaultApplication,
            Self::StartDownload(..)
            | Self::DownloadAction(..)
            | Self::ForgetPrivateDownloads(_) => Scope::Transfer,
            Self::SetDownloadDirectory(_)
            | Self::SetDownloadPrompt(_)
            | Self::SetAutoplay(..)
            | Self::SetForceDark(..)
            | Self::ClearBrowsingData(..)
            | Self::SetPermissionDefault(..)
            | Self::SetPermission(..) => Scope::DefaultSession,
            #[cfg(feature = "ladybird-bridge")]
            Self::SetPermissions(_) => Scope::DefaultSession,
            Self::InSession(..) => Scope::Session,
            _ => Scope::View,
        }
    }

    /// Whether the command names a view or transfer of the engine its sender last knew, or creates
    /// one, which waits until the sender has given a restarted engine its settings.
    pub(super) fn needs_noticed_engine(&self) -> bool {
        match self {
            Self::InSession(_, command) => matches!(
                command,
                SessionCommand::Start(..) | SessionCommand::Action(..)
            ),
            _ => matches!(self.scope(), Scope::View | Scope::Transfer),
        }
    }

    /// The one tab a command acts on, when it acts on exactly one.
    fn tab(&self) -> Option<TabId> {
        match self {
            Self::View(tab, _)
            | Self::ShieldsSnapshot(tab, _)
            | Self::CloseForReset(tab, _)
            | Self::CloseForSleep(tab)
            | Self::ForgetSleep(tab)
            | Self::PreflightClose(tab)
            | Self::ClearCacheAndReload(tab)
            | Self::PrivateSitePermissions(tab, ..)
            | Self::PrivateSiteForceDark(tab, ..)
            | Self::Processes(tab)
            | Self::EndProcess(tab, ..)
            | Self::Extensions(tab, ..) => Some(*tab),
            _ => None,
        }
    }
}

/// A sender: the owner a handle was given, and whether it holds the application's authority.
#[derive(Clone, Copy)]
pub(super) struct Caller {
    pub(super) owner: Owner,
    pub(super) application: bool,
}

#[derive(Default)]
pub(super) struct Ownership {
    /// Every tab that has opened a view and who it belongs to. A view that closed keeps its entry
    /// while the browser keeps the tab, which is what lets a sleeping tab wake.
    tabs: Mutex<Registry>,
}

#[derive(Default)]
struct Registry {
    owners: HashMap<TabId, Owner>,
    /// How many tabs to hold before looking for released ones again.
    prune_at: usize,
}

impl Registry {
    /// The fewest tabs worth looking through.
    const MIN_PRUNE: usize = 64;

    /// Who the tab belongs to, if anyone has claimed it.
    fn owner(&self, tab: &TabId) -> Option<Owner> {
        self.owners.get(tab).copied()
    }

    /// Whether `owner` may command the tab: it is theirs, or nobody's, in which case no view
    /// exists for the engine to act on and the command is dropped there.
    fn owns(&self, owner: Owner, tab: &TabId) -> bool {
        self.owner(tab).is_none_or(|current| current == owner)
    }

    /// Whether `owner` may take a tab nobody has opened, or take it again after a reset or sleep.
    /// Only identities the browser issued can be claimed.
    fn claimable(&self, owner: Owner, tab: &TabId) -> bool {
        tab.is_live() && self.owner(tab).is_none_or(|current| current == owner)
    }

    /// Gives `tab` to `owner`. Released tabs are forgotten each time the registry doubles, which
    /// bounds it without every claim looking through every tab. One still held grants nothing:
    /// claims check that a tab is live.
    fn claim(&mut self, owner: Owner, tab: TabId) {
        if self.owners.len() >= self.prune_at.max(Self::MIN_PRUNE) {
            self.owners.retain(|tab, _| tab.is_live());
            self.prune_at = self.owners.len() * 2;
        }
        self.owners.insert(tab, owner);
    }
}

impl Ownership {
    /// The tabs the registry holds.
    #[cfg(test)]
    pub(super) fn tabs(&self) -> Vec<TabId> {
        self.tabs.lock().unwrap().owners.keys().copied().collect()
    }

    /// Whether the caller may send `command`. Registers tabs as they open.
    pub(super) fn admit(&self, caller: Caller, command: &Command) -> bool {
        let Caller { owner, application } = caller;
        let mut registry = self
            .tabs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match command {
            // The extensions of the default container see windows through it, and those a person
            // turned on elsewhere through their own.
            Command::ReportWindow(report) => {
                application
                    && owner.private == report.private
                    && match report.container {
                        None => owner.is_engine_default(),
                        Some(key) => owner.runs_granted_extensions() && key == owner.key(),
                    }
            }
            Command::ExtensionWindowsReady | Command::WindowRequestDone(..) => {
                application && owner.is_engine_default()
            }
            Command::Open(tab, _, context, ..) => {
                // The lease must be of the profile the context is in, or it protects another's.
                let leased = context.lease.as_ref().map_or(
                    owner.container == ContainerId::DEFAULT,
                    |lease| {
                        lease.id() == context.key.profile()
                            && lease.container_id() == owner.container
                    },
                );
                let admitted =
                    context.key == owner.key() && leased && registry.claimable(owner, tab);
                if admitted {
                    registry.claim(owner, *tab);
                }
                admitted
            }
            Command::AdoptPopup { source, tab, .. }
            | Command::AdoptExtensionSidebar { source, tab, .. } => {
                // A popup joins its opener's session, so the opener has to be this owner's, and
                // the popup's identity must be a new one. An opener that is released and forgotten
                // has no view either, and the engine answers by closing the popup.
                let joins = match registry.owner(source) {
                    Some(opener) => opener == owner,
                    None => !source.is_live(),
                };
                let admitted = joins && tab.is_live() && registry.owner(tab).is_none();
                if admitted {
                    registry.claim(owner, *tab);
                }
                admitted
            }
            Command::View(tab, super::ViewCommand::ExtensionShortcut(key)) => {
                (owner.is_engine_default() || owner.runs_granted_extensions())
                    && registry.owners.get(tab) == Some(&owner)
                    && !key.is_empty()
            }
            Command::Close(tab) => registry.owns(owner, tab),
            Command::Shields(key, _) => {
                *key == owner.key() && (owner.private || owner.default_session())
            }
            Command::SetDisplay(many, _) => many.iter().all(|tab| registry.owns(owner, tab)),
            Command::View(tab, super::ViewCommand::Extension(action)) => {
                // The bridge refuses an extension that was not turned on for the page's container.
                use elaris::ladybird::ExtensionCommand;
                registry.owns(owner, tab)
                    && match action {
                        ExtensionCommand::Click(_) => {
                            owner.is_engine_default() || owner.runs_granted_extensions()
                        }
                        ExtensionCommand::Answer(..) => !owner.private,
                        ExtensionCommand::Remove(_) => owner.default_session(),
                    }
            }
            _ => match command.scope() {
                Scope::Appearance => true,
                // Held by a handle for the application's own interface, never by default.
                Scope::Diagnostic => {
                    application && command.tab().is_none_or(|tab| registry.owns(owner, &tab))
                }
                Scope::Application => application && !owner.private,
                Scope::DefaultApplication => {
                    application
                        && owner.default_session()
                        && command.tab().is_none_or(|tab| registry.owns(owner, &tab))
                }
                Scope::DefaultSession => owner.default_session(),
                // The default profile starts and acts on its own transfers, and a private window
                // acts on those of its profile's private session. The engine then checks whose
                // the identifier names.
                Scope::Transfer => match command {
                    Command::DownloadAction(_, _, key) => {
                        *key == owner.key() && (owner.private || owner.is_engine_default())
                    }
                    Command::ForgetPrivateDownloads(profile) => {
                        owner.private && *profile == owner.profile
                    }
                    _ => owner.default_session(),
                },
                // A session's downloads are for the profile whose session it is, and no other's.
                Scope::Session => match command {
                    Command::InSession(scope, _) => {
                        scope.key == owner.key()
                            && !owner.private
                            && !owner.is_engine_default()
                            && scope.lease.id() == owner.profile
                            && scope.lease.container_id() == owner.container
                    }
                    _ => false,
                },
                Scope::View => command.tab().is_none_or(|tab| registry.owns(owner, &tab)),
            },
        }
    }
}
