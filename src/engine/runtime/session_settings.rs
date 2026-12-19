// SPDX-License-Identifier: GPL-3.0-only

//! What each profile chose for its own native session. The engine keeps the choices, so a session
//! that retires while idle comes back with them when it next opens, and none of them is ever
//! another profile's or the engine's own.

use std::collections::{BTreeMap, BTreeSet};

use elaris_core::context::ContextKey;
use elaris_core::permissions::AutoplayPolicy;

use super::Runtime;
use crate::engine::{SessionCommand, Update};

#[derive(Default)]
pub(super) struct SessionSettings {
    /// Permissions blocked for sites with no decision. Meaningful once `permissions_chosen`, and
    /// until then the session blocks every prompt.
    blocked: BTreeSet<&'static str>,
    permissions_chosen: bool,
    /// Decisions by site and permission.
    sites: BTreeMap<(String, &'static str), bool>,
    /// Force dark and its host overrides, before they follow the colour scheme.
    force_dark: Option<(bool, Vec<(String, bool)>)>,
    autoplay: Option<(AutoplayPolicy, Vec<(String, AutoplayPolicy)>)>,
    content_blocking: Option<bool>,
}

/// What a session follows until its profile chooses: Elaris's own defaults, never the engine's
/// own session's settings, which belong to another profile.
const DEFAULT_AUTOPLAY: AutoplayPolicy = AutoplayPolicy::BlockAudio;
const DEFAULT_CONTENT_BLOCKING: bool = true;

impl Runtime {
    /// Records a session setting and applies it now if the session is open. A session that is not
    /// open takes it when it opens.
    pub(super) fn change_session_setting(
        &mut self,
        key: ContextKey,
        setting: SessionCommand,
    ) -> Option<Update> {
        let open = self.sessions.contains_key(&key);
        let settings = self.session_settings.entry(key).or_default();
        match setting {
            SessionCommand::PermissionDefault(kind, blocked) => {
                settings.permissions_chosen = true;
                if blocked {
                    settings.blocked.insert(kind.key());
                } else {
                    settings.blocked.remove(kind.key());
                }
                if open {
                    return self
                        .apply_permission_defaults(key)
                        .err()
                        .map(Update::Failed);
                }
            }
            SessionCommand::Permission(origin, kind, state) => {
                settings.permissions_chosen = true;
                let choice = state.choice();
                match choice {
                    Some(choice) => settings.sites.insert((origin.clone(), kind.key()), choice),
                    None => settings.sites.remove(&(origin.clone(), kind.key())),
                };
                if open {
                    return self
                        .ladybird
                        .set_context_permission(key, &origin, kind.key(), choice)
                        .err()
                        .map(Update::Failed);
                }
            }
            SessionCommand::Permissions(store) => {
                settings.permissions_chosen = true;
                let reset: Vec<_> = std::mem::take(&mut settings.sites).into_keys().collect();
                for (origin, kind, state) in store.entries() {
                    settings.sites.insert(
                        (origin.to_string(), kind.key()),
                        state.choice() == Some(true),
                    );
                }
                if open {
                    // Whatever the old list decided and the new one does not is forgotten.
                    let mut failed = None;
                    for (origin, kind) in reset {
                        let result = self
                            .ladybird
                            .set_context_permission(key, &origin, kind, None);
                        failed = failed.or(result.err());
                    }
                    let result = self.apply_site_permissions(key);
                    return failed.or(result.err()).map(Update::Failed);
                }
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
            SessionCommand::ContentBlocking(enabled) => {
                settings.content_blocking = Some(enabled);
                if open {
                    return self
                        .apply_session_content_blocking(key)
                        .err()
                        .map(Update::Failed);
                }
            }
            SessionCommand::Start(..)
            | SessionCommand::Action(..)
            | SessionCommand::Directory(_)
            | SessionCommand::ClearBrowsingData(..) => {
                unreachable!("downloads and clearing are handled before settings")
            }
        }
        None
    }

    /// Gives a session that has just opened everything its profile chose for it.
    pub(super) fn apply_session_settings(&mut self, key: ContextKey) -> Result<(), String> {
        // Autoplay and content blocking always apply, with a default when nothing was chosen, so a
        // session never inherits the engine's own settings.
        self.apply_session_autoplay(key)?;
        self.apply_session_content_blocking(key)?;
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

    fn apply_session_content_blocking(&mut self, key: ContextKey) -> Result<(), String> {
        let enabled = self
            .session_settings
            .get(&key)
            .and_then(|settings| settings.content_blocking)
            .unwrap_or(DEFAULT_CONTENT_BLOCKING);
        self.ladybird
            .set_context_content_blocking(key, enabled, &[])
    }

    fn apply_permission_defaults(&mut self, key: ContextKey) -> Result<(), String> {
        let blocked: Vec<&str> = self
            .session_settings
            .get(&key)
            .map(|settings| settings.blocked.iter().copied().collect())
            .unwrap_or_default();
        self.ladybird.set_context_permission_defaults(key, &blocked)
    }

    fn apply_site_permissions(&mut self, key: ContextKey) -> Result<(), String> {
        let sites: Vec<(String, &str, bool)> = self
            .session_settings
            .get(&key)
            .map(|settings| {
                settings
                    .sites
                    .iter()
                    .map(|((origin, kind), choice)| (origin.clone(), *kind, *choice))
                    .collect()
            })
            .unwrap_or_default();
        for (origin, kind, choice) in sites {
            self.ladybird
                .set_context_permission(key, &origin, kind, Some(choice))?;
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
