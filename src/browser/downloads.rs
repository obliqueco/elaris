// SPDX-License-Identifier: GPL-3.0-only

use super::{Browser, Error};
use crate::engine::{Command, DownloadAction, SessionCommand};
use crate::tab::TabId;
use elaris_core::downloads::DownloadList;
use elaris_core::downloads::{
    self, Download, DownloadId, Request as DownloadRequest, Status as DownloadStatus,
};

impl Browser {
    pub(super) fn download_list(&self) -> std::sync::MutexGuard<'_, DownloadList> {
        self.downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn has_unfinished_downloads(&self) -> bool {
        self.download_list()
            .visible(self.private)
            .any(|item| item.status.is_active())
    }

    pub(crate) fn download_rows(&self, limit: usize) -> (Vec<Download>, usize) {
        self.download_list().rows(self.private, limit)
    }

    /// Lists `download` as is, for fixtures that need transfers in a given state.
    #[cfg(test)]
    pub(crate) fn seed_download(&self, download: Download) {
        self.download_list().push(download);
    }

    /// Changes whenever a download in this window's mode is added, changed or removed.
    pub(crate) fn download_revision(&self) -> u64 {
        self.download_list().revision(self.private)
    }

    /// The downloads page's rows: those matching `query`, up to `limit`.
    pub(crate) fn search_downloads(&self, query: &str, limit: usize) -> downloads::Search {
        self.download_list().search(self.private, query, limit)
    }

    #[cfg(test)]
    pub(crate) fn downloads(&self) -> Vec<Download> {
        self.download_list()
            .visible(self.private)
            .cloned()
            .collect()
    }

    pub(crate) fn has_session_downloads(&self) -> bool {
        self.download_list()
            .visible(self.private)
            .any(|item| !item.from_previous_session)
    }

    pub(super) fn take_download_change(&mut self) -> bool {
        let current = (self.private, self.download_list().revision(self.private));
        std::mem::replace(&mut self.download_revision, current) != current
    }

    pub(crate) fn active_download_count(&self) -> usize {
        self.download_list()
            .visible(self.private)
            .filter(|item| item.status.is_running())
            .count()
    }

    pub(crate) fn encoded_download_history(&self) -> String {
        elaris_core::download_history::encode(self.download_list().all())
    }

    #[cfg(all(target_os = "linux", feature = "linux-updates"))]
    pub(crate) fn any_unfinished_downloads(&self) -> bool {
        self.download_list()
            .all()
            .iter()
            .any(|item| item.status.is_active())
    }

    /// Forgets private downloads once the private session they belonged to has ended, with any
    /// of their progress still queued.
    pub(crate) fn forget_private_downloads(&self) {
        if let Some(engine) = &self.engine {
            engine.discard_private_downloads();
        }
        self.download_list().retain(|download| !download.private);
    }

    #[cfg(not(test))]
    pub(crate) fn share_downloads(
        &mut self,
        downloads: std::sync::Arc<std::sync::Mutex<DownloadList>>,
    ) {
        self.downloads = downloads;
    }

    pub(crate) fn set_download_directory(&self, directory: Option<std::path::PathBuf>) {
        if let Some(engine) = &self.engine {
            engine.send(match engine.session_scope() {
                Some(scope) => Command::InSession(scope, SessionCommand::Directory(directory)),
                None => Command::SetDownloadDirectory(directory),
            });
        }
    }

    /// Lists a file the engine saved for tab `id`, such as a screenshot, among the downloads.
    pub(crate) fn add_saved_file(&self, id: TabId, path: Result<std::path::PathBuf, String>) {
        let Ok(download_id) = DownloadId::next() else {
            return;
        };
        let source = self
            .page(id)
            .map_or_else(String::new, |tab| tab.url.clone());
        self.download_list()
            .push(Download::saved(download_id, source, path, self.private));
    }

    /// Starts a Ladybird transfer and returns its stable browser identifier immediately.
    pub(crate) fn start_download(
        &mut self,
        mut request: DownloadRequest,
    ) -> Result<DownloadId, Error> {
        // The browser-level start command currently targets the ordinary engine session.
        if self.private {
            return Err(Error::Download(downloads::Error::InvalidState));
        }
        let Some(engine) = &self.engine else {
            return Err(Error::Download(downloads::Error::EngineUnavailable));
        };
        request.normalize().map_err(Error::Download)?;
        let id = DownloadId::next().map_err(Error::Download)?;
        self.download_list()
            .push(Download::pending(id, &request, request.url.clone()));
        engine.send(match engine.session_scope() {
            Some(scope) => Command::InSession(scope, SessionCommand::Start(id, request)),
            None => Command::StartDownload(id, request),
        });
        Ok(id)
    }

    /// Cancels an active or paused download without waiting for Ladybird's callback.
    pub(crate) fn cancel_download(&self, id: DownloadId) -> Result<(), Error> {
        if !self.download(id)?.status.is_active() {
            return Err(Error::Download(downloads::Error::InvalidState));
        }
        self.send_download_action(id, DownloadAction::Cancel)
    }

    /// Pauses a running download the server lets resume.
    pub(crate) fn pause_download(&self, id: DownloadId) -> Result<(), Error> {
        let download = self.download(id)?;
        if download.status != DownloadStatus::Downloading || !download.can_resume {
            return Err(Error::Download(downloads::Error::InvalidState));
        }
        self.send_download_action(id, DownloadAction::Pause)
    }

    /// Continues a paused download where it stopped.
    pub(crate) fn resume_download(&self, id: DownloadId) -> Result<(), Error> {
        if self.download(id)?.status != DownloadStatus::Paused {
            return Err(Error::Download(downloads::Error::InvalidState));
        }
        self.send_download_action(id, DownloadAction::Resume)
    }

    /// Starts a failed or cancelled download again from its address, in place of the old record.
    pub(crate) fn retry_download(&mut self, id: DownloadId) -> Result<DownloadId, Error> {
        let download = self.download(id)?;
        if !matches!(
            download.status,
            DownloadStatus::Failed | DownloadStatus::Cancelled
        ) {
            return Err(Error::Download(downloads::Error::InvalidState));
        }
        let request =
            DownloadRequest::new(download.source_url).suggested_filename(download.filename);
        let retried = self.start_download(request)?;
        self.remove_download(id)?;
        Ok(retried)
    }

    /// Forgets a finished download. The file itself stays.
    pub(crate) fn remove_download(&self, id: DownloadId) -> Result<(), Error> {
        if self.download(id)?.status.is_active() {
            return Err(Error::Download(downloads::Error::InvalidState));
        }
        self.download_list().retain(|download| download.id != id);
        Ok(())
    }

    /// Opens a completed file through the operating system's default handler.
    pub(crate) fn open_download(&self, id: DownloadId) -> Result<(), Error> {
        let path = self.completed_path(id)?;
        self.send_download_action(id, DownloadAction::Open(path))
    }

    /// Opens the completed file's containing folder in the system file manager.
    pub(crate) fn reveal_download(&self, id: DownloadId) -> Result<(), Error> {
        let path = self.completed_path(id)?;
        self.send_download_action(id, DownloadAction::Reveal(path))
    }

    fn completed_path(&self, id: DownloadId) -> Result<std::path::PathBuf, Error> {
        let download = self.download(id)?;
        match (download.status, download.destination) {
            (DownloadStatus::Completed, Some(path)) => Ok(path),
            _ => Err(Error::Download(downloads::Error::InvalidState)),
        }
    }

    fn download(&self, id: DownloadId) -> Result<Download, Error> {
        self.download_list()
            .visible(self.private)
            .find(|download| download.id == id)
            .cloned()
            .ok_or(Error::Download(downloads::Error::NoSuchDownload))
    }

    fn send_download_action(&self, id: DownloadId, action: DownloadAction) -> Result<(), Error> {
        let Some(engine) = &self.engine else {
            return Err(Error::Download(downloads::Error::EngineUnavailable));
        };
        engine.send(match engine.session_scope() {
            Some(scope) => Command::InSession(scope, SessionCommand::Action(id, action)),
            None => Command::DownloadAction(id, action, self.private),
        });
        Ok(())
    }

    /// Forgets finished downloads that started at or after `since`, or all of them.
    pub(crate) fn remove_finished_downloads(&self, since: Option<std::time::SystemTime>) {
        self.download_list().retain(|download| {
            download.status.is_active() || since.is_some_and(|since| download.started_at < since)
        });
    }

    pub(crate) fn clear_browsing_data(
        &self,
        since: Option<std::time::SystemTime>,
        data: elaris::engine_api::BrowsingData,
    ) {
        if data.download_history {
            self.remove_finished_downloads(since);
        }
        let since_ms = since.map(|since| {
            since
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
                .min(i64::MAX as u128) as i64
        });
        if let Some(engine) = &self.engine {
            engine.send(Command::ClearBrowsingData(since_ms, data));
        }
    }
}
