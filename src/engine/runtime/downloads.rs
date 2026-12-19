// SPDX-License-Identifier: GPL-3.0-only

use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use super::{Ladybird, Runtime};
use crate::engine::{DownloadAction, SessionCommand, SessionScope, Update};
use elaris_core::context::{ContextKey, NativeSessionId};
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
                self.download_dirs.get(&key).map(PathBuf::as_path),
            ),
        }?;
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
            SessionCommand::ClearBrowsingData(since, data) => self
                .bind(key, Some(scope.lease))
                .and_then(|_| self.ladybird.clear_context_data(key, since, data, 0))
                .err()
                .map(Update::Failed),
            setting @ (SessionCommand::ForceDark(..)
            | SessionCommand::Autoplay(..)
            | SessionCommand::ContentBlocking(_)
            | SessionCommand::PermissionDefault(..)
            | SessionCommand::Permission(..)
            | SessionCommand::Permissions(_)) => self.change_session_setting(key, setting),
            SessionCommand::Directory(path) => {
                let result = match &path {
                    None => Ok(()),
                    Some(path) => validate_download_directory(path),
                };
                if result.is_ok() {
                    match path {
                        Some(path) => self.download_dirs.insert(key, path),
                        None => self.download_dirs.remove(&key),
                    };
                }
                result
                    .err()
                    .map(|error| Update::DownloadDirectoryFailed(error, key))
            }
        }
    }

    /// A transfer of a session other than the engine's own, under the browser identifier it was
    /// started with. One this runtime did not start, such as one Ladybird restored, is new.
    pub(super) fn session_download_update(
        &mut self,
        session: NativeSessionId,
        update: elaris_core::downloads::Update,
    ) -> Option<Update> {
        let key = self.ladybird.context_of(session)?;
        let native = (Some(key), update.native_id());
        let id = match self.native_download_ids.get(&native) {
            Some(id) => *id,
            None => DownloadId::next().ok()?,
        };
        if update.status.is_active() {
            self.native_download_ids.insert(native, id);
            self.native_ids_by_download.insert(id, native);
        } else {
            // Finished: nothing of it needs the session any more.
            self.native_download_ids.remove(&native);
            self.native_ids_by_download.remove(&id);
        }
        self.downloads.insert(id, update.clone().into_download(id));
        Some(Update::Download(id, update, key))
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
        .map(|_| ())
        .map_err(|error| format!("could not open download: {error}"))
}
