// SPDX-License-Identifier: GPL-3.0-only

use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use super::{Ladybird, Runtime};
use crate::engine::{DownloadAction, SessionCommand, SessionScope, Update};
use elaris::ladybird::Event;
use elaris_core::context::{ContainerId, ContextKey, NativeSessionId, ProfileId};
use elaris_core::downloads::{DownloadId, Request as DownloadRequest};

/// A transfer by the session it runs in, then Ladybird's number for it. `None` is the engine's own.
pub(super) type NativeDownload = (Option<ContextKey>, u64);

impl Runtime {
    pub(super) fn start_download(
        &mut self,
        session: Option<ContextKey>,
        id: DownloadId,
        request: DownloadRequest,
    ) -> Result<(), String> {
        let started = match (session, &request.destination) {
            (None, Some(destination)) => self.ladybird.start_download_to(&request.url, destination),
            (None, None) => self
                .ladybird
                .start_download(&request.url, request.suggested_filename.as_deref()),
            (Some(key), Some(destination)) => {
                self.ladybird
                    .start_context_download_to(key, &request.url, destination)
            }
            (Some(key), None) => self.ladybird.start_context_download(
                key,
                &request.url,
                request.suggested_filename.as_deref(),
            ),
        }?;
        self.interrupted
            .forget(session.unwrap_or(ContextKey::DEFAULT), started);
        self.native_download_ids.insert((session, started), id);
        self.native_ids_by_download.insert(id, (session, started));
        Ok(())
    }

    pub(super) fn download_action(
        &mut self,
        session: Option<ContextKey>,
        id: DownloadId,
        action: DownloadAction,
    ) -> Result<(), String> {
        // Another session's transfer is never found, whatever number the caller guessed.
        let native = self
            .native_ids_by_download
            .get(&id)
            .filter(|(owner, _)| *owner == session)
            .map(|(_, native)| *native);
        match action {
            DownloadAction::Cancel => {
                let Some(native_id) = native else {
                    // A cancel queued behind a request that failed to start is already satisfied.
                    return Ok(());
                };
                match session {
                    None => self.ladybird.cancel_download(native_id),
                    Some(key) => self.ladybird.cancel_context_download(key, native_id),
                }
            }
            DownloadAction::Pause | DownloadAction::Resume => {
                let Some(native_id) = native else {
                    return Err("download is not running in this session".to_owned());
                };
                let pause = action == DownloadAction::Pause;
                match session {
                    None => self.ladybird.pause_download(native_id, pause),
                    Some(key) => self.ladybird.pause_context_download(key, native_id, pause),
                }
            }
            // The browser checked the record; a restored history entry has no engine state.
            DownloadAction::Open(path) => open_download(&path, false),
            DownloadAction::Reveal(path) => open_download(&path, true),
        }
    }

    /// An action on a transfer of the engine's own sessions, from a window of `key`. It reaches
    /// only transfers of that context, whichever identifier it names.
    pub(super) fn engine_download_action(
        &mut self,
        id: DownloadId,
        action: DownloadAction,
        key: ContextKey,
    ) -> Result<(), String> {
        let owner = match self.native_ids_by_download.get(&id) {
            Some((Some(session), _)) => Some(*session),
            Some((None, native)) => match self.private_transfers.get(native) {
                Some(profile) => profile.map(ContextKey::Private),
                None => Some(ContextKey::DEFAULT),
            },
            // Not running, so there is nothing of another context's to reach.
            None => Some(key),
        };
        if owner != Some(key) {
            return Err("download belongs to another session".to_owned());
        }
        self.download_action(None, id, action)
    }

    /// Applies a download command in one profile's session, opening the session if this is its
    /// first use.
    pub(super) fn session_download(
        &mut self,
        scope: SessionScope,
        operation: SessionCommand,
    ) -> Option<Update> {
        let key = scope.key;
        match operation {
            SessionCommand::Start(id, request) => self
                .bind(key, Some(scope.lease))
                .and_then(|_| self.start_download(Some(key), id, request))
                .err()
                .map(|error| Update::DownloadStartFailed(id, error, key)),
            SessionCommand::Action(id, action) => self
                .download_action(Some(key), id, action)
                .err()
                .map(|error| Update::DownloadActionFailed(id, error, key)),
            SessionCommand::ClearBrowsingData(since, data, reply) => {
                self.clear_data(Some(scope), since, data, reply);
                None
            }
            SessionCommand::SearchSuggestions(request) => {
                self.request_suggestions(Some(scope), request);
                None
            }
            setting @ (SessionCommand::RestoreSessionCookies
            | SessionCommand::ForceDark(..)
            | SessionCommand::Autoplay(..)
            | SessionCommand::Shields(_)
            | SessionCommand::PermissionDefault(..)
            | SessionCommand::Permission(..)
            | SessionCommand::Permissions(_)) => self.change_session_setting(key, setting),
            SessionCommand::DownloadPrompt(ask) => {
                self.change_download_prompt(key.profile(), ask);
                None
            }
            SessionCommand::Directory(path) => self
                .change_download_directory(key, path)
                .err()
                .map(|error| Update::DownloadDirectoryFailed(error, key)),
        }
    }

    /// The same choice applies to the profile's ordinary, container and private views.
    pub(super) fn change_download_prompt(&mut self, profile: ProfileId, ask: bool) {
        let changed = if ask {
            self.download_prompts.insert(profile)
        } else {
            self.download_prompts.remove(&profile)
        };
        if changed {
            for view in self.views.values() {
                if view.view.context().key().profile() == profile {
                    view.view.set_download_prompt(ask);
                }
            }
        }
    }

    /// Records where a profile saves downloads and tells its sessions that are open, private one
    /// included. Those that are not open take it when they open.
    pub(super) fn change_download_directory(
        &mut self,
        key: ContextKey,
        path: Option<PathBuf>,
    ) -> Result<(), String> {
        match path {
            Some(path) => {
                validate_download_directory(&path)?;
                self.download_dirs.insert(key, path);
            }
            None => {
                self.download_dirs.remove(&key);
            }
        }
        if self.sessions.contains_key(&key) {
            self.apply_download_directory(key)?;
        }
        for other in self.named_sessions(key) {
            self.apply_download_directory(other)?;
        }
        if self.private_views_open(key.profile()) {
            self.apply_private_download_directory(key.profile())?;
        }
        Ok(())
    }

    pub(super) fn private_views_open(&self, profile: ProfileId) -> bool {
        let private = ContextKey::Private(profile);
        self.views
            .values()
            .any(|view| view.view.context().key() == private)
    }

    pub(super) fn apply_download_directory(&mut self, key: ContextKey) -> Result<(), String> {
        let ordinary = ContextKey::Persistent(key.profile(), ContainerId::DEFAULT);
        let directory = self.download_dirs.get(&ordinary).map(PathBuf::as_path);
        self.ladybird.set_context_download_directory(key, directory)
    }

    /// Points the open private session at the folder of `profile`, which it serves. The default
    /// profile's follows the engine's own directory.
    pub(super) fn apply_private_download_directory(
        &mut self,
        profile: ProfileId,
    ) -> Result<(), String> {
        if profile == ProfileId::DEFAULT {
            return Ok(());
        }
        let ordinary = ContextKey::Persistent(profile, ContainerId::DEFAULT);
        let directory = self.download_dirs.get(&ordinary).map(PathBuf::as_path);
        self.ladybird.set_private_download_directory(directory)
    }

    /// A transfer of a session other than the engine's own, under the browser identifier it was
    /// started with. One Ladybird restored after the engine failed keeps the identifier it had;
    /// any other this runtime did not start is new.
    pub(super) fn session_download_update(
        &mut self,
        session: NativeSessionId,
        update: elaris_core::downloads::Update,
    ) -> Option<Update> {
        let key = self.ladybird.context_of(session)?;
        self.download_update(Some(key), key, update)
    }

    /// A transfer of the engine's own sessions: the default profile's ordinary one, or the one
    /// private session. Nothing is reported of a private transfer its profile has forgotten.
    pub(super) fn engine_download_update(
        &mut self,
        update: elaris_core::downloads::Update,
    ) -> Option<Update> {
        if !update.private {
            return self.download_update(None, ContextKey::DEFAULT, update);
        }
        let native = update.native_id();
        let owner = self.own_private_transfer(native);
        if !update.status.is_active() {
            self.private_transfers.remove(&native);
        }
        let origin = ContextKey::Private(owner.unwrap_or(ProfileId::DEFAULT));
        let update = self.download_update(None, origin, update);
        owner.and(update)
    }

    /// Whose a private transfer is, which is settled the first time it is seen.
    fn own_private_transfer(&mut self, native: u64) -> Option<ProfileId> {
        let owner = self.private_owner;
        *self.private_transfers.entry(native).or_insert(owner)
    }

    /// Follows the private session to `profile` as a view of it opens. Reports still queued are
    /// of the session before, since opening another one waits for that to end.
    pub(super) fn own_private_session(&mut self, profile: ProfileId) {
        if self.private_owner == Some(profile) {
            return;
        }
        let earlier: Vec<u64> = self
            .events
            .borrow()
            .iter()
            .filter_map(|(_, event)| match event {
                Event::Download(update) if update.private => Some(update.native_id()),
                _ => None,
            })
            .collect();
        for native in earlier {
            self.own_private_transfer(native);
        }
        self.private_owner = Some(profile);
    }

    /// Stops reporting `profile`'s private transfers, those that have yet to be seen included.
    pub(super) fn forget_private_downloads(&mut self, profile: ProfileId) {
        let owners = self.private_transfers.values_mut();
        for owner in owners.chain([&mut self.private_owner]) {
            if *owner == Some(profile) {
                *owner = None;
            }
        }
    }

    pub(super) fn download_update(
        &mut self,
        session: Option<ContextKey>,
        origin: ContextKey,
        update: elaris_core::downloads::Update,
    ) -> Option<Update> {
        let native = (session, update.native_id());
        let id = match self.native_download_ids.get(&native) {
            Some(id) => *id,
            None if update.announced || update.status.is_active() => {
                match self.interrupted.take(origin, &update) {
                    Some(id) => id,
                    None => DownloadId::next().ok()?,
                }
            }
            None => return None,
        };
        if update.status.is_active() {
            self.native_download_ids.insert(native, id);
            self.native_ids_by_download.insert(id, native);
            self.downloads.insert(id, update.clone().into_download(id));
        } else {
            // Finished: nothing of it needs the session any more.
            self.native_download_ids.remove(&native);
            self.native_ids_by_download.remove(&id);
            self.downloads.remove(&id);
        }
        Some(Update::Download(id, update, origin))
    }
}

pub(super) fn configure_download_directory(
    ladybird: &mut Ladybird,
    path: Option<&Path>,
) -> Result<(), String> {
    let Some(path) = path else {
        return ladybird.clear_download_directory();
    };
    validate_download_directory(path)?;
    ladybird.set_download_directory(path)
}

/// Makes sure `path` is an absolute directory downloads can be saved in.
fn validate_download_directory(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("download directory must be an absolute path".to_owned());
    }
    std::fs::create_dir_all(path).map_err(|error| {
        format!(
            "cannot create download directory {}: {error}",
            crate::storage::display_path(path)
        )
    })
}

fn open_download(path: &std::path::Path, reveal: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = ProcessCommand::new("open");
        if reveal {
            command.arg("-R");
        }
        command.arg(path);
        command
    };
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut command = ProcessCommand::new("xdg-open");
        command.arg(if reveal {
            path.parent().unwrap_or(path)
        } else {
            path
        });
        command
    };
    command
        .spawn()
        .map(|mut child| {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        })
        .map_err(|error| format!("could not open download: {error}"))
}
