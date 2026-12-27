// SPDX-License-Identifier: GPL-3.0-only

//! What each profile chose for its own native session. The engine keeps the choices, so a session
//! that retires while idle comes back with them when it next opens, and none of them is ever
//! another profile's or the engine's own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak};

use elaris_core::context::{ContainerId, ContextKey, ProfileId};
use elaris_core::permissions::{AutoplayPolicy, PermissionKind};

use super::Runtime;
use crate::engine::{SessionCommand, Update};
use crate::profiles::{PermissionAnswer, ProfileShared};

#[derive(Default, Clone)]
pub(super) struct SessionSettings {
    pub(super) shields: Option<crate::shields::Policy>,
    /// Permissions blocked for sites with no decision. Meaningful once `permissions_chosen`, and
    /// until then the session blocks every prompt.
    blocked: BTreeSet<&'static str>,
    permissions_chosen: bool,
    /// Decisions by site and permission.
    sites: BTreeMap<(String, &'static str), bool>,
    /// Whether the profile has handed over its whole list, so a decision only the session's own
    /// file still holds is one the profile no longer has.
    sites_complete: bool,
    /// The profile's own decisions, once the engine kept a prompt's answer in them. A list a window
    /// sent before then lacks the answer.
    kept_in: Option<Weak<ProfileShared>>,
    /// Force dark and its host overrides, before they follow the colour scheme.
    force_dark: Option<(bool, Vec<(String, bool)>)>,
    autoplay: Option<(AutoplayPolicy, Vec<(String, AutoplayPolicy)>)>,
}

/// What a session follows until its profile chooses: Elaris's own defaults, never the engine's
/// own session's settings, which belong to another profile.
const DEFAULT_AUTOPLAY: AutoplayPolicy = AutoplayPolicy::BlockAudio;

impl Runtime {
    /// Settings are profile-wide, but each native session needs its own copy before first load.
    pub(super) fn inherit_settings(&mut self, key: ContextKey) {
        let ContextKey::Persistent(profile, container) = key else {
            return;
        };
        if container == ContainerId::DEFAULT {
            return;
        }
        let ordinary = ContextKey::Persistent(profile, ContainerId::DEFAULT);
        let settings = self
            .session_settings
            .get(&ordinary)
            .cloned()
            .unwrap_or_default();
        self.session_settings.insert(key, settings);
    }

    pub(super) fn named_sessions(&self, key: ContextKey) -> Vec<ContextKey> {
        let ContextKey::Persistent(profile, ContainerId::DEFAULT) = key else {
            return Vec::new();
        };
        self.sessions
            .keys()
            .copied()
            .filter(|other| other.profile() == profile && *other != key)
            .collect()
    }

    pub(super) fn change_shields(
        &mut self,
        key: ContextKey,
        policy: crate::shields::Policy,
    ) -> Result<(), String> {
        for other in self.named_sessions(key) {
            self.change_shields(other, policy.clone())?;
        }
        let settings = self.session_settings.entry(key).or_default();
        let previous = settings.shields.as_ref();
        if previous == Some(&policy) {
            return Ok(());
        }
        if let Some(view) = self.views.values().find(|v| match v.view.context() {
            elaris_core::context::BrowsingContextId::Persistent(p, c) => {
                key == ContextKey::Persistent(p, c)
            }
            elaris_core::context::BrowsingContextId::Ephemeral(p, _) => {
                key == ContextKey::Private(p)
            }
        }) {
            let changed =
                previous.is_none_or(|old| !std::sync::Arc::ptr_eq(&old.rules, &policy.rules));
            view.view.set_shields(
                policy.enabled,
                &policy.exceptions,
                changed.then_some(&policy.rules),
            )?;
        }
        settings.shields = Some(policy);
        Ok(())
    }

    /// Records a session setting and applies it now if the session is open. A session that is not
    /// open takes it when it opens.
    pub(super) fn change_session_setting(
        &mut self,
        key: ContextKey,
        setting: SessionCommand,
    ) -> Option<Update> {
        let mut failure = None;
        for other in self.named_sessions(key) {
            let copy = match &setting {
                SessionCommand::PermissionDefault(kind, blocked) => {
                    SessionCommand::PermissionDefault(*kind, *blocked)
                }
                SessionCommand::Permission(origin, kind, state) => {
                    SessionCommand::Permission(origin.clone(), *kind, *state)
                }
                SessionCommand::Permissions(store) => SessionCommand::Permissions(store.clone()),
                SessionCommand::ForceDark(enabled, sites) => {
                    SessionCommand::ForceDark(*enabled, sites.clone())
                }
                SessionCommand::Autoplay(default, sites) => {
                    SessionCommand::Autoplay(*default, sites.clone())
                }
                _ => break,
            };
            failure = self.change_one_setting(other, copy).or(failure);
        }
        self.change_one_setting(key, setting).or(failure)
    }

    fn change_one_setting(&mut self, key: ContextKey, setting: SessionCommand) -> Option<Update> {
        let open = self.sessions.contains_key(&key);
        let settings = self.session_settings.entry(key).or_default();
        match setting {
            SessionCommand::RestoreSessionCookies => self.cookie_sessions.insert(key),
            SessionCommand::PermissionDefault(kind, blocked) => {
                settings.permissions_chosen = true;
                if blocked {
                    settings.blocked.insert(kind.key());
                } else {
                    settings.blocked.remove(kind.key());
                }
                let result = if open {
                    self.apply_permission_defaults(key)
                } else {
                    Ok(())
                };
                return self.permissions_changed(key, result);
            }
            SessionCommand::Permission(origin, kind, state) => {
                settings.permissions_chosen = true;
                let choice = state.choice();
                let site = (origin.clone(), kind.key());
                match choice {
                    Some(choice) => settings.sites.insert(site, choice),
                    None => settings.sites.remove(&site),
                };
                let result = if open {
                    self.ladybird
                        .set_context_permission(key, &origin, kind.key(), choice)
                } else {
                    Ok(())
                };
                return self.permissions_changed(key, result);
            }
            SessionCommand::Permissions(store) => {
                settings.permissions_chosen = true;
                settings.sites_complete = true;
                let store = match settings.kept_in.as_ref().and_then(Weak::upgrade) {
                    Some(shared) => shared.permissions(store).0,
                    None => store,
                };
                settings.sites = store
                    .entries()
                    .map(|(origin, kind, state)| {
                        let site = (origin.to_owned(), kind.key());
                        (site, state.choice() == Some(true))
                    })
                    .collect();
                let result = if open {
                    self.apply_site_permissions(key)
                } else {
                    Ok(())
                };
                return self.permissions_changed(key, result);
            }
            SessionCommand::ForceDark(enabled, sites) => {
                settings.force_dark = Some((enabled, sites));
                if open {
                    return self.apply_session_force_dark(key).err().map(Update::Failed);
                }
            }
            SessionCommand::Autoplay(default, sites) => {
                settings.autoplay = Some((default, sites));
                if open {
                    return self.apply_session_autoplay(key).err().map(Update::Failed);
                }
            }
            SessionCommand::Shields(policy) => {
                return self.change_shields(key, policy).err().map(|_| {
                    Update::ContentBlockerRulesRejected(
                        "Could not apply Shields policy".into(),
                        key,
                    )
                });
            }
            SessionCommand::Start(..)
            | SessionCommand::Action(..)
            | SessionCommand::Directory(_)
            | SessionCommand::DownloadPrompt(_)
            | SessionCommand::ClearBrowsingData(..)
            | SessionCommand::SearchSuggestions(_) => {
                unreachable!("downloads, clearing and suggestions are handled before settings")
            }
        }
        None
    }

    /// Keeps an answer the page has taken as its profile's decision. The session then follows what
    /// the profile decided, which is something else when the site was decided since the page asked.
    pub(super) fn keep_permission_answer(&mut self, answer: &PermissionAnswer) -> Option<Update> {
        let state = answer.keep();
        let (origin, kind) = answer.site();
        let key = ContextKey::Persistent(answer.profile(), ContainerId::DEFAULT);
        if key == ContextKey::DEFAULT
            && let Err(error) = self
                .ladybird
                .set_permission(origin, kind.key(), state.choice())
        {
            return Some(Update::Failed(error));
        }
        for context in self.named_sessions(key).into_iter().chain([key]) {
            self.session_settings.entry(context).or_default().kept_in =
                Some(Arc::downgrade(answer.shared()));
        }
        self.change_session_setting(
            key,
            SessionCommand::Permission(origin.to_owned(), kind, state),
        )
    }

    /// Gives a session that has just opened everything its profile chose for it.
    pub(super) fn apply_session_settings(&mut self, key: ContextKey) -> Result<(), String> {
        // Autoplay and content blocking always apply, with a default when nothing was chosen, so a
        // session never inherits the engine's own settings.
        self.apply_session_autoplay(key)?;
        self.ladybird.set_context_content_blocking(key, true, &[])?;
        self.apply_download_directory(key)?;
        let Some(settings) = self.session_settings.get(&key) else {
            return Ok(());
        };
        let (permissions, force_dark) =
            (settings.permissions_chosen, settings.force_dark.is_some());
        if permissions {
            self.apply_permission_defaults(key)?;
            self.apply_site_permissions(key)?;
        }
        if force_dark {
            self.apply_session_force_dark(key)?;
        }
        Ok(())
    }

    fn apply_session_autoplay(&mut self, key: ContextKey) -> Result<(), String> {
        let (default, sites) = self
            .session_settings
            .get(&key)
            .and_then(|settings| settings.autoplay.clone())
            .unwrap_or((DEFAULT_AUTOPLAY, Vec::new()));
        let sites: Vec<(String, i32)> = sites
            .into_iter()
            .map(|(site, policy)| (site, policy.engine_value()))
            .collect();
        self.ladybird
            .set_context_autoplay(key, default.engine_value(), &sites)
    }

    fn apply_permission_defaults(&mut self, key: ContextKey) -> Result<(), String> {
        let blocked: Vec<&str> = self
            .session_settings
            .get(&key)
            .map(|settings| settings.blocked.iter().copied().collect())
            .unwrap_or_default();
        self.ladybird.set_context_permission_defaults(key, &blocked)
    }

    /// Passes a change of `key`'s permissions, applied to its own session with `result`, on to the
    /// private session if that serves the same profile.
    fn permissions_changed(
        &mut self,
        key: ContextKey,
        mut result: Result<(), String>,
    ) -> Option<Update> {
        if self.private_views_open(key.profile()) {
            result = result.and(self.apply_private_permissions(key.profile()));
        }
        result.err().map(Update::Failed)
    }

    /// Has the open private session block what `profile`, which it serves, blocks by default and
    /// for a site, and every prompt until that is known. The profile's grants stay out of it. The
    /// default profile's follows the engine's own session.
    pub(super) fn apply_private_permissions(&mut self, profile: ProfileId) -> Result<(), String> {
        if profile == ProfileId::DEFAULT {
            return Ok(());
        }
        let ordinary = ContextKey::Persistent(profile, ContainerId::DEFAULT);
        let settings = self.session_settings.get(&ordinary);
        let blocked: Vec<&str> = match settings {
            Some(settings) if settings.permissions_chosen => {
                settings.blocked.iter().copied().collect()
            }
            _ => PermissionKind::ALL.map(PermissionKind::key).to_vec(),
        };
        let blocked_sites: Vec<_> = settings
            .into_iter()
            .flat_map(|settings| &settings.sites)
            .filter(|(_, allowed)| !**allowed)
            .map(|((origin, kind), _)| (origin.as_str(), *kind, 2))
            .collect();
        self.ladybird.set_private_permission_defaults(&blocked)?;
        self.ladybird.set_private_permissions(&blocked_sites)
    }

    /// Gives an open session its profile's decisions, in place of all it kept itself once the
    /// profile's whole list is known.
    fn apply_site_permissions(&mut self, key: ContextKey) -> Result<(), String> {
        let Some(settings) = self.session_settings.get(&key) else {
            return Ok(());
        };
        if settings.sites_complete {
            let rows: Vec<_> = settings
                .sites
                .iter()
                .map(|((origin, kind), allowed)| {
                    (origin.as_str(), *kind, if *allowed { 1 } else { 2 })
                })
                .collect();
            return self.ladybird.set_context_permissions(key, &rows);
        }
        for ((origin, kind), allowed) in &settings.sites {
            self.ladybird
                .set_context_permission(key, origin, kind, Some(*allowed))?;
        }
        Ok(())
    }

    /// Force dark follows the colour scheme, as the engine's own does: it only applies while pages
    /// see a dark scheme.
    pub(super) fn apply_session_force_dark(&mut self, key: ContextKey) -> Result<(), String> {
        let Some((enabled, sites)) = self
            .session_settings
            .get(&key)
            .and_then(|settings| settings.force_dark.as_ref())
        else {
            return Ok(());
        };
        let enabled = *enabled && self.dark;
        let sites: Vec<(String, bool)> = sites
            .iter()
            .map(|(host, on)| (host.clone(), *on && self.dark))
            .collect();
        self.ladybird.set_context_force_dark(key, enabled, &sites)
    }
}
