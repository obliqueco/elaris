// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;

use super::{Browser, Error};
use crate::engine::{ClearReply, Command, DownloadAction, Engine, SessionCommand, ViewCommand};
use crate::tab::TabId;
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::downloads::DownloadList;
use elaris_core::downloads::{
    self, Download, DownloadId, Request as DownloadRequest, Status as DownloadStatus,
};
use elaris_core::permissions::{PermissionKind, PermissionState};

pub(crate) struct DownloadReply {
    engine: Engine,
    generation: u64,
    tab: TabId,
    request_id: u64,
    keep_awake: std::sync::Arc<()>,
}

impl DownloadReply {
    pub(crate) fn send(self, destination: Option<std::path::PathBuf>) {
        // A restarted bridge can reuse request numbers while the dialog is open.
        if self.engine.generation() == self.generation {
            self.engine.send(Command::View(
                self.tab,
                ViewCommand::ReplyToDownload {
                    request_id: self.request_id,
                    destination,
                },
            ));
        }
        drop(self.keep_awake);
        // The tab's new window may be waiting to present its next request.
        crate::engine::wake_all_windows();
    }
}

impl Browser {
    pub(super) fn download_list(&self) -> std::sync::MutexGuard<'_, DownloadList> {
        self.downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The download list of `profile`'s pages: its own once shared, else this window's.
    pub(super) fn downloads_of(
        &self,
        profile: ProfileId,
    ) -> std::sync::MutexGuard<'_, DownloadList> {
        self.profile_downloads
            .get(&profile)
            .unwrap_or(&self.downloads)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Lets pages of `profile` list their downloads in `downloads`, that profile's shared list.
    pub(crate) fn share_profile_downloads(
        &mut self,
        profile: ProfileId,
        downloads: std::sync::Arc<std::sync::Mutex<DownloadList>>,
    ) {
        self.profile_downloads.insert(profile, downloads);
    }

    /// `profile`'s downloads for its storage: every ordinary one, finished or not.
    pub(crate) fn ordinary_downloads_of(&self, profile: ProfileId) -> Vec<Download> {
        self.downloads_of(profile).visible(false).cloned().collect()
    }

    /// Removing a profile also removes the state of its named containers.
    pub(crate) fn downloading_with(&self, profile: ProfileId, container: ContainerId) -> bool {
        if profile != self.downloads_owner && !self.profile_downloads.contains_key(&profile) {
            return false;
        }
        self.downloads_of(profile).visible(false).any(|download| {
            download.status.is_active()
                && (container == ContainerId::DEFAULT || download.container == container)
        })
    }

    pub(crate) fn has_unfinished_downloads(&self) -> bool {
        self.download_list().counts(self.private).active != 0
    }

    #[cfg(test)]
    pub(crate) fn download_rows(&self, limit: usize) -> (Vec<Download>, usize) {
        self.download_list().rows(self.private, limit)
    }

    pub(crate) fn map_download_rows<T>(
        &self,
        limit: usize,
        map: impl FnMut(&Download) -> T,
    ) -> (Vec<T>, usize) {
        self.download_list().map_rows(self.private, limit, map)
    }

    /// Lists `download` as is, for fixtures that need transfers in a given state.
    #[cfg(test)]
    pub(crate) fn seed_download(&self, download: Download) {
        self.download_list().push(download);
    }

    pub(crate) fn download_index_revision(&self) -> u64 {
        self.download_list().index_revision(self.private)
    }

    pub(crate) fn download_index(&self, query: &str) -> (Vec<downloads::DownloadRef>, usize) {
        self.download_list().index(self.private, query)
    }

    pub(crate) fn with_download<T>(
        &self,
        row: downloads::DownloadRef,
        read: impl FnOnce(&Download) -> T,
    ) -> Option<T> {
        self.download_list().resolve(self.private, row).map(read)
    }

    #[cfg(test)]
    pub(crate) fn downloads(&self) -> Vec<Download> {
        self.download_list()
            .visible(self.private)
            .cloned()
            .collect()
    }

    pub(crate) fn has_session_downloads(&self) -> bool {
        self.download_list().counts(self.private).this_session
    }

    pub(super) fn take_download_change(&mut self) -> bool {
        let current = (self.private, self.download_list().revision(self.private));
        std::mem::replace(&mut self.download_revision, current) != current
    }

    pub(crate) fn take_download_completion(&self) -> Option<(ProfileId, DownloadId, String)> {
        if let Some((id, filename)) = self.download_list().take_completion(self.private) {
            return Some((self.downloads_owner, id, filename));
        }
        let owner = self.active_tab()?.profile();
        if owner == self.downloads_owner || !self.profile_downloads.contains_key(&owner) {
            return None;
        }
        let (id, filename) = self.downloads_of(owner).take_completion(self.private)?;
        Some((owner, id, filename))
    }

    pub(crate) fn defer_download_completion(&self, owner: ProfileId, id: DownloadId) {
        if owner == self.downloads_owner {
            self.download_list().defer_completion(self.private, id);
        } else if self.profile_downloads.contains_key(&owner) {
            self.downloads_of(owner).defer_completion(self.private, id);
        }
    }

    pub(crate) fn active_download_count(&self) -> usize {
        self.download_list().counts(self.private).running
    }

    /// Whether any profile this window browses with still has a transfer, private or not.
    #[cfg(any(test, all(target_os = "linux", feature = "linux-updates")))]
    pub(crate) fn any_unfinished_downloads(&self) -> bool {
        // The list on screen is usually one of the profiles' lists too.
        let others = self
            .profile_downloads
            .values()
            .filter(|list| !std::sync::Arc::ptr_eq(list, &self.downloads));
        std::iter::once(&self.downloads).chain(others).any(|list| {
            let list = list
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            list.counts(false).active != 0 || list.counts(true).active != 0
        })
    }

    /// Forgets this private window's profile's private downloads as its last private window
    /// closes, with whatever the engine has still to report of them.
    pub(crate) fn forget_private_downloads(&self) {
        if let Some(engine) = &self.engine {
            engine.forget_private_downloads();
        }
        self.download_list().retain(|download| !download.private);
    }

    /// Shows `profile`'s downloads, `downloads`, as this window's list.
    pub(crate) fn share_downloads(
        &mut self,
        profile: ProfileId,
        downloads: std::sync::Arc<std::sync::Mutex<DownloadList>>,
    ) {
        self.downloads = downloads;
        self.downloads_owner = profile;
    }

    /// The profile whose downloads this window lists.
    pub(crate) fn downloads_owner(&self) -> ProfileId {
        self.downloads_owner
    }

    /// Request IDs increase across views. Present the oldest eligible request even when its
    /// tab arrived from another window, keeping background profiles' filenames out of sight.
    pub(crate) fn take_download_prompt(&mut self) -> Option<(ProfileId, String, DownloadReply)> {
        if !self.download_prompts_pending || self.engine_error.is_some() {
            return None;
        }
        let active = self.active_tab().map(crate::tab::Tab::profile);
        let mut pending = false;
        let next = self
            .tabs
            .iter()
            .chain(self.peek.as_ref().map(|peek| peek.page.as_ref()))
            .chain(self.sidebar_pages())
            .filter_map(|page| {
                let request = page.engine.download_prompts.front()?.0;
                pending = true;
                let owner = page.profile();
                let visible = owner == self.downloads_owner || Some(owner) == active;
                (visible
                    && page.engine.download_dialog.strong_count() == 0
                    && self.page(page.id()).is_some())
                .then_some((request, page.id()))
            })
            .min_by_key(|&(request, _)| request);
        self.download_prompts_pending = pending;
        let (_, id) = next?;
        let engine = self.tab_engine(id)?;
        let view = &mut self.page_mut(id)?.engine;
        let (request_id, filename) = view.download_prompts.pop_front()?;
        let keep_awake = std::sync::Arc::new(());
        view.download_dialog = std::sync::Arc::downgrade(&keep_awake);
        let owner = engine.context().profile();
        let reply = DownloadReply {
            generation: engine.generation(),
            engine,
            tab: id,
            request_id,
            keep_awake,
        };
        Some((owner, filename, reply))
    }

    /// The handle that reaches `profile`'s transfers: its own once connected, else the only one.
    fn download_engine(&self, profile: ProfileId) -> Result<&Engine, Error> {
        if self.engines.is_empty() {
            self.engine.as_ref()
        } else {
            self.engines.get(&profile)
        }
        .ok_or(Error::Download(downloads::Error::EngineUnavailable))
    }

    /// Where the window's profile saves downloads. Its private windows save there too, so either
    /// kind of window may say.
    pub(crate) fn set_download_directory(&self, directory: Option<std::path::PathBuf>) {
        if let Some(engine) = &self.engine {
            engine
                .in_mode(false)
                .send(Command::SetDownloadDirectory(directory));
        }
    }

    /// Blocks or allows prompts for `kind` on sites with no decision, in this window's profile. A
    /// private window's pages follow that profile too.
    pub(crate) fn set_permission_default(&self, kind: PermissionKind, blocked: bool) {
        if let Some(engine) = &self.engine {
            engine
                .in_mode(false)
                .send(Command::SetPermissionDefault(kind, blocked));
        }
    }

    /// Gives this window's profile its decision for a site. A private window's pages follow the
    /// profile's blocks too.
    pub(crate) fn set_site_permission(
        &self,
        origin: String,
        kind: PermissionKind,
        state: PermissionState,
    ) {
        if let Some(engine) = &self.engine {
            engine
                .in_mode(false)
                .send(Command::SetPermission(origin, kind, state));
        }
    }

    /// Asks the page for a screenshot, saved later under the page's profile and address. A page
    /// asks for one at a time, and only while its view is open.
    pub(crate) fn take_screenshot(&mut self, id: TabId, full: bool) {
        let Some(tab) = self.page(id) else {
            return;
        };
        let Some(engine) = tab.handle(&self.engines) else {
            return;
        };
        if tab.asleep || !tab.engine.opened || tab.engine.screenshot.is_some() {
            return;
        }
        let request = (tab.profile(), tab.url.clone());
        let command = Command::View(id, crate::engine::ViewCommand::Screenshot { full });
        if engine.try_send(command)
            && let Some(tab) = self.page_mut(id)
        {
            tab.engine.screenshot = Some(request);
        }
    }

    /// Lists a screenshot the page saved, or why it could not, under the profile and address
    /// it was asked for with. Returns that profile, or None when nobody asked for it or that
    /// profile's list is no longer in this window.
    pub(super) fn finish_screenshot(
        &mut self,
        id: TabId,
        path: Result<std::path::PathBuf, String>,
    ) -> Option<ProfileId> {
        let (profile, source) = self.page_mut(id)?.engine.screenshot.take()?;
        let held = self.profile_downloads.contains_key(&profile) || self.downloads_owner == profile;
        held.then(|| {
            self.list_saved_file(profile, source, path);
            profile
        })
    }

    /// Lists a file the page in `id` saved among `profile`'s downloads.
    #[cfg(test)]
    pub(crate) fn add_saved_file(
        &self,
        id: TabId,
        profile: ProfileId,
        path: Result<std::path::PathBuf, String>,
    ) {
        let source = self
            .page(id)
            .map_or_else(String::new, |tab| tab.url.clone());
        self.list_saved_file(profile, source, path);
    }

    fn list_saved_file(
        &self,
        profile: ProfileId,
        source: String,
        path: Result<std::path::PathBuf, String>,
    ) {
        let Ok(download_id) = DownloadId::next() else {
            return;
        };
        self.downloads_of(profile)
            .push(Download::saved(download_id, source, path, self.private));
    }

    /// Starts a Ladybird transfer in `profile`'s session, listed among its downloads, and
    /// returns its stable browser identifier immediately.
    pub(crate) fn start_download(
        &mut self,
        mut request: DownloadRequest,
        site: impl Into<crate::tab::Site>,
    ) -> Result<DownloadId, Error> {
        // Private downloads can only start from a page.
        if self.private {
            return Err(Error::Download(downloads::Error::InvalidState));
        }
        let site = site.into();
        let profile = site.profile;
        let engine = self.download_engine(profile)?;
        let engine = match &site.container {
            Some(lease) => engine
                .in_container(lease)
                .ok_or(Error::Download(downloads::Error::EngineUnavailable))?,
            None => engine.clone(),
        };
        // Another profile's download without its session would run in the default one.
        let scope = engine.session_scope();
        if scope.is_none() && profile != ProfileId::DEFAULT {
            return Err(Error::Download(downloads::Error::EngineUnavailable));
        }
        request.normalize().map_err(Error::Download)?;
        let id = DownloadId::next().map_err(Error::Download)?;
        let mut download = Download::pending(id, &request, request.url.clone());
        if let Some(lease) = site.container {
            download.container = lease.container_id();
        }
        let sent = engine.try_send(match scope {
            Some(scope) => Command::InSession(scope, SessionCommand::Start(id, request)),
            None => Command::StartDownload(id, request),
        });
        if !sent {
            return Err(Error::Download(downloads::Error::EngineUnavailable));
        }
        self.downloads_of(profile).push(download);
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
        if !self.download(id)?.can_pause() {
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
        self.retry_download_to(id, None)
    }

    pub(crate) fn retry_download_to(
        &mut self,
        id: DownloadId,
        destination: Option<std::path::PathBuf>,
    ) -> Result<DownloadId, Error> {
        let download = self.download(id)?;
        if !download.can_retry() {
            return Err(Error::Download(downloads::Error::InvalidState));
        }
        let mut request =
            DownloadRequest::new(download.source_url).suggested_filename(download.filename);
        request.destination = destination;
        let site = self
            .site(self.downloads_owner, download.container)
            .ok_or(Error::Download(downloads::Error::EngineUnavailable))?;
        let retried = self.start_download(request, site)?;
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

    pub(crate) fn download(&self, id: DownloadId) -> Result<Download, Error> {
        self.download_list()
            .visible(self.private)
            .find(|download| download.id == id)
            .cloned()
            .ok_or(Error::Download(downloads::Error::NoSuchDownload))
    }

    fn send_download_action(&self, id: DownloadId, action: DownloadAction) -> Result<(), Error> {
        let engine = self.download_engine(self.downloads_owner)?;
        // The file still belongs to the user after its originating container is removed.
        let container = match &action {
            DownloadAction::Open(_) | DownloadAction::Reveal(_) => {
                elaris_core::context::ContainerId::DEFAULT
            }
            _ => self.download(id)?.container,
        };
        let site = self
            .site(self.downloads_owner, container)
            .ok_or(Error::Download(downloads::Error::EngineUnavailable))?;
        let engine = match site.container {
            Some(lease) => engine
                .in_container(&lease)
                .ok_or(Error::Download(downloads::Error::EngineUnavailable))?,
            None => engine.clone(),
        };
        let sent = engine.try_send(match engine.session_scope() {
            Some(scope) => Command::InSession(scope, SessionCommand::Action(id, action)),
            None => Command::DownloadAction(id, action, engine.context()),
        });
        if sent {
            Ok(())
        } else {
            Err(Error::Download(downloads::Error::EngineUnavailable))
        }
    }

    /// Forgets the finished downloads this window lists that started at or after `since`, or all of
    /// them. Private and ordinary windows of a profile share the list, and neither clears the
    /// other's.
    pub(crate) fn remove_finished_downloads(&self, since: Option<std::time::SystemTime>) {
        self.download_list().retain(|download| {
            download.private != self.private
                || download.status.is_active()
                || since.is_some_and(|since| download.started_at < since)
        });
    }

    /// Drops `profile`'s finished downloads whose saved records were cleared, and says whether any
    /// were listed. One the engine resumed since is no longer cleared, so it is saved again once it
    /// finishes.
    pub(crate) fn forget_cleared_downloads(
        &self,
        profile: ProfileId,
        cleared: &mut HashSet<DownloadId>,
    ) -> bool {
        if cleared.is_empty() {
            return false;
        }
        let mut list = self.downloads_of(profile);
        for download in list.all() {
            if download.status.is_active() {
                cleared.remove(&download.id);
            }
        }
        let before = list.all().len();
        list.retain(|download| !cleared.contains(&download.id));
        list.all().len() != before
    }

    /// Clears what `data` selects from the engine. Returns where the engine tells how its part
    /// went, or `None` when it has no part in it. With no engine, clearing what only it can reach
    /// fails. Elaris's own download list follows its saved history instead.
    pub(crate) fn clear_browsing_data(
        &self,
        since: Option<std::time::SystemTime>,
        data: elaris::engine_api::BrowsingData,
        container: Option<&std::sync::Arc<elaris_core::profiles::ProfileLease>>,
    ) -> Option<std::sync::mpsc::Receiver<Result<(), String>>> {
        let since_ms = since.map(|since| {
            since
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
                .min(i64::MAX as u128) as i64
        });
        let engine_only = data.cache || data.site_data;
        if !engine_only && (self.engine.is_none() || !data.download_history) {
            return None;
        }
        let (reply, answer) = ClearReply::new();
        let engine = match container {
            Some(lease) => self
                .engine
                .as_ref()
                .and_then(|engine| engine.in_container(lease)),
            None => self.engine.clone(),
        };
        if let Some(engine) = engine {
            engine.send(Command::ClearBrowsingData(since_ms, data, reply));
        }
        Some(answer)
    }
}
