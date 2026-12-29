// SPDX-License-Identifier: GPL-3.0-only

//! Download state and requests, independent of Rune and Ladybird's C++ types.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DOWNLOAD_ID: AtomicU64 = AtomicU64::new(1);

/// A browser-assigned identifier that stays stable for the lifetime of a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DownloadId(u64);

impl DownloadId {
    /// The numeric value, useful for logs and persistence.
    pub fn get(self) -> u64 {
        self.0
    }

    /// The identifier whose value is `raw`, which [`Self::next`] must have given out in this
    /// process.
    pub(crate) fn from_this_process(raw: u64) -> Self {
        Self(raw)
    }

    /// Reserves a process-unique identifier for a new download.
    ///
    /// # Errors
    /// Returns [`Error::IdExhausted`] when the counter cannot advance without wrapping.
    pub fn next() -> Result<Self, Error> {
        let mut id = NEXT_DOWNLOAD_ID.load(Ordering::Relaxed);
        loop {
            let next = id.checked_add(1).ok_or(Error::IdExhausted)?;
            match NEXT_DOWNLOAD_ID.compare_exchange_weak(
                id,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(Self(id)),
                Err(actual) => id = actual,
            }
        }
    }
}

/// A request to save a URL using Ladybird's browser networking stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The HTTP or HTTPS URL to fetch.
    pub url: String,
    /// An optional name supplied by the caller; Ladybird sanitizes it before saving.
    pub suggested_filename: Option<String>,
    /// A path chosen by the user. Ladybird numbers the file if the name is taken.
    pub destination: Option<PathBuf>,
}

/// Whether `url` has a scheme a direct download can fetch: HTTP or HTTPS.
pub fn web(url: &str) -> bool {
    ["http://", "https://"].iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
    })
}

impl Request {
    /// Direct downloads require an explicit web scheme, including after normalization.
    pub fn normalize(&mut self) -> Result<(), Error> {
        if !web(&self.url) {
            return Err(Error::InvalidAddress);
        }
        let url = crate::address::url_for_address(&self.url).map_err(|_| Error::InvalidAddress)?;
        if !web(&url) {
            return Err(Error::InvalidAddress);
        }
        self.url = url;
        Ok(())
    }

    /// Creates a request with no caller supplied filename.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            suggested_filename: None,
            destination: None,
        }
    }

    /// Sets the filename Ladybird uses if the response does not suggest one.
    pub fn suggested_filename(mut self, filename: impl Into<String>) -> Self {
        self.suggested_filename = Some(filename.into());
        self
    }

    /// Uses this path in place of the default download location.
    pub fn destination(mut self, path: PathBuf) -> Self {
        self.destination = Some(path);
        self
    }
}

/// The lifecycle of a download shown by Elaris.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Status {
    /// Elaris queued the request and Ladybird has not confirmed it yet.
    Pending,
    /// Ladybird is receiving and writing response data.
    Downloading,
    /// Stopped part way by the user or a previous shutdown; it can resume.
    Paused,
    /// The completed file is available at [`Download::destination`].
    Completed,
    /// Ladybird could not finish or save the file.
    Failed,
    /// The user or browser stopped the transfer.
    Cancelled,
}

/// A transition in a live transfer. Stopping clears any progress notice without reporting success.
#[derive(Debug, PartialEq, Eq)]
pub enum Notice {
    Started(String),
    /// Clears progress here. A window showing the profile claims the filename with `take_completion`.
    Completed,
    Stopped,
}

/// A download's current, UI-independent state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub container: crate::context::ContainerId,
    /// The stable browser identifier.
    pub id: DownloadId,
    /// The suggested filename, after Ladybird has sanitized it when available.
    pub filename: String,
    /// The original URL that initiated the download.
    pub source_url: String,
    /// The final destination, once Ladybird has selected one.
    pub destination: Option<PathBuf>,
    /// The current lifecycle state.
    pub status: Status,
    /// Bytes written so far.
    pub bytes_downloaded: u64,
    /// Response length, when the server supplied it.
    pub total_bytes: Option<u64>,
    /// A transfer, file-system, open, or reveal error, if one has occurred.
    pub error: Option<String>,
    /// When this browser first learned of the download, for time-ranged clearing.
    pub started_at: std::time::SystemTime,
    /// Started from a private window, so only private windows list it.
    pub private: bool,
    /// A browser-generated file, such as a screenshot. Its URL identifies the page, not the file.
    pub browser_generated: bool,
    /// Restored from a previous run and not yet resumed in this one.
    pub from_previous_session: bool,
    /// The server supports ranges, so a pause or restart can continue where it stopped.
    pub can_resume: bool,
    /// Ladybird lost the connection and will try again by itself.
    pub retrying: bool,
}

impl Status {
    pub fn is_running(self) -> bool {
        matches!(self, Self::Pending | Self::Downloading)
    }

    /// Still transferring or able to continue: not yet part of the download history.
    pub fn is_active(self) -> bool {
        self.is_running() || self == Self::Paused
    }
}

impl Download {
    pub fn can_pause(&self) -> bool {
        self.status == Status::Downloading && self.can_resume
    }

    pub fn can_retry(&self) -> bool {
        matches!(self.status, Status::Failed | Status::Cancelled)
            && !self.private
            && !self.browser_generated
            && web(&self.source_url)
    }

    /// Creates the initial state before Ladybird confirms a queued request.
    pub fn pending(id: DownloadId, request: &Request, url: String) -> Self {
        let filename = request
            .destination
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .or_else(|| request.suggested_filename.clone())
            .or_else(|| url.rsplit('/').next().map(str::to_owned))
            .filter(|filename| !filename.is_empty())
            .unwrap_or_else(|| "download".to_owned());
        Self {
            id,
            container: crate::context::ContainerId::DEFAULT,
            filename,
            source_url: url,
            destination: None,
            status: Status::Pending,
            bytes_downloaded: 0,
            total_bytes: None,
            error: None,
            started_at: std::time::SystemTime::now(),
            private: false,
            browser_generated: false,
            from_previous_session: false,
            can_resume: false,
            retrying: false,
        }
    }

    /// A file the browser saved itself, such as a screenshot, already complete at `path`; or, without
    /// a path, one it could not save, and why.
    pub fn saved(
        id: DownloadId,
        source_url: String,
        path: Result<PathBuf, String>,
        private: bool,
    ) -> Self {
        let (filename, destination, status, error, bytes) = match path {
            Ok(path) => {
                let bytes = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
                let name = path
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                (name, Some(path), Status::Completed, None, bytes)
            }
            Err(error) => (
                "Screenshot".to_owned(),
                None,
                Status::Failed,
                Some(error),
                0,
            ),
        };
        Self {
            id,
            container: crate::context::ContainerId::DEFAULT,
            filename,
            source_url,
            destination,
            status,
            bytes_downloaded: bytes,
            total_bytes: Some(bytes),
            error,
            started_at: std::time::SystemTime::now(),
            private,
            browser_generated: true,
            from_previous_session: false,
            can_resume: false,
            retrying: false,
        }
    }
}

/// The status an app-wide download indicator may show outside the browser.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PublicProgress {
    /// Pending and running non-private transfers, excluding paused entries.
    pub count: usize,
    /// Byte-weighted completion (0–100), when every active transfer has a known length.
    pub percent: Option<u8>,
}

impl PublicProgress {
    /// Summarizes active downloads without exposing activity from private windows.
    pub fn from_downloads<'a>(downloads: impl IntoIterator<Item = &'a Download>) -> Self {
        let mut count = 0;
        let mut received = 0_u128;
        let mut total = 0_u128;
        let mut known = true;
        for download in downloads {
            if download.private || !matches!(download.status, Status::Pending | Status::Downloading)
            {
                continue;
            }
            count += 1;
            if let Some(length) = download.total_bytes.filter(|length| *length > 0) {
                received += u128::from(download.bytes_downloaded.min(length));
                total += u128::from(length);
            } else {
                known = false;
            }
        }
        let percent = if known && total > 0 {
            Some((received * 100 / total) as u8)
        } else {
            None
        };
        Self { count, percent }
    }
}

/// A Ladybird snapshot copied across the bridge and assigned a browser identifier by Rust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// The current suggested or final filename.
    pub filename: String,
    /// The original URL that initiated the download.
    pub source_url: String,
    /// The selected destination, when it can be represented as a native path.
    pub destination: Option<PathBuf>,
    /// The lifecycle state.
    pub status: Status,
    /// Bytes written so far.
    pub bytes_downloaded: u64,
    /// Response length, when known.
    pub total_bytes: Option<u64>,
    /// The transfer error, when Ladybird reports one.
    pub error: Option<String>,
    /// Started from a private window.
    pub private: bool,
    /// The server supports ranges.
    pub can_resume: bool,
    /// Waiting to retry a lost connection.
    pub retrying: bool,
    /// The engine's first report of this transfer.
    pub announced: bool,
    pub native_id: u64,
}

impl Update {
    /// The Ladybird-side identifier used internally to cancel this transfer.
    pub fn native_id(&self) -> u64 {
        self.native_id
    }

    /// Applies this snapshot to the stable browser identifier assigned by Rust.
    pub fn into_download(self, id: DownloadId) -> Download {
        Download {
            id,
            container: crate::context::ContainerId::DEFAULT,
            filename: self.filename,
            source_url: self.source_url,
            destination: self.destination,
            status: self.status,
            bytes_downloaded: self.bytes_downloaded,
            total_bytes: self.total_bytes,
            error: self.error,
            started_at: std::time::SystemTime::now(),
            private: self.private,
            browser_generated: false,
            from_previous_session: false,
            can_resume: self.can_resume,
            retrying: self.retrying,
        }
    }
}

/// A stable transfer identity with a hint into the shared list, not a copy of its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DownloadRef {
    pub id: DownloadId,
    slot: usize,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadCounts {
    pub active: usize,
    pub running: usize,
    pub this_session: bool,
}

#[derive(Default)]
struct Mode {
    revision: u64,
    index_revision: u64,
    counts: std::sync::OnceLock<DownloadCounts>,
    completions: std::collections::BTreeSet<DownloadId>,
}

/// One process-wide list. Windows retain only the last revision they observed.
#[derive(Default)]
pub struct DownloadList {
    items: Vec<Download>,
    modes: [Mode; 2],
}

impl DownloadList {
    pub fn revision(&self, private: bool) -> u64 {
        self.modes[usize::from(private)].revision
    }

    pub fn index_revision(&self, private: bool) -> u64 {
        self.modes[usize::from(private)].index_revision
    }

    pub fn counts(&self, private: bool) -> DownloadCounts {
        *self.modes[usize::from(private)].counts.get_or_init(|| {
            let mut counts = DownloadCounts::default();
            for item in self.visible(private) {
                counts.active += usize::from(item.status.is_active());
                counts.running += usize::from(item.status.is_running());
                counts.this_session |= !item.from_previous_session;
            }
            counts
        })
    }

    fn progress_changed(&mut self, private: bool) {
        let mode = &mut self.modes[usize::from(private)];
        mode.revision = mode.revision.wrapping_add(1);
    }

    fn slots_changed(&mut self, private: bool) {
        let mode = &mut self.modes[usize::from(private)];
        mode.index_revision = mode.index_revision.wrapping_add(1);
    }

    fn changed(&mut self, private: bool) {
        self.progress_changed(private);
        self.slots_changed(private);
        self.modes[usize::from(private)].counts.take();
    }

    pub fn all(&self) -> &[Download] {
        &self.items
    }

    pub fn visible(&self, private: bool) -> impl DoubleEndedIterator<Item = &Download> + Clone {
        self.items
            .iter()
            .filter(move |item| item.private == private)
    }

    pub fn push(&mut self, item: Download) {
        self.changed(item.private);
        self.items.push(item);
    }

    /// Lists `history` before what is listed already. A record of a download that is listed only
    /// gives it its start time, as the list has the later state.
    pub fn prepend_history(&mut self, mut history: Vec<Download>) {
        let mut listed = false;
        history.retain(
            |record| match self.items.iter_mut().find(|item| item.id == record.id) {
                Some(item) => {
                    item.started_at = record.started_at;
                    listed = true;
                    false
                }
                None => !record.private,
            },
        );
        if listed {
            self.changed(false);
        }
        if history.is_empty() {
            return;
        }
        if self.items.iter().any(|item| item.private) {
            self.slots_changed(true);
        }
        history.append(&mut self.items);
        self.items = history;
        self.changed(false);
    }

    pub fn retain(&mut self, keep: impl Fn(&Download) -> bool) {
        let mut removed = [false; 2];
        let mut shifted = [false; 2];
        self.items.retain(|item| {
            let kept = keep(item);
            let mode = usize::from(item.private);
            if kept {
                shifted[mode] |= removed[1 - mode];
            } else {
                removed[mode] = true;
                self.modes[mode].completions.remove(&item.id);
            }
            kept
        });
        for private in [false, true] {
            if removed[usize::from(private)] {
                self.changed(private);
            } else if shifted[usize::from(private)] {
                self.slots_changed(private);
            }
        }
    }

    pub fn record_error(&mut self, id: DownloadId, error: String, start_failed: bool) {
        let Some(item) = self.items.iter_mut().find(|item| item.id == id) else {
            return;
        };
        if start_failed {
            item.status = Status::Failed;
        }
        item.error = Some(error);
        let private = item.private;
        self.changed(private);
    }

    /// The window applying the update can be showing a different profile. Keep completions with
    /// the shared list until a window displaying this profile and privacy mode can show them.
    pub fn take_completion(&mut self, private: bool) -> Option<(DownloadId, String)> {
        while let Some(id) = self.modes[usize::from(private)].completions.pop_first() {
            if let Some(item) = self.visible(private).rev().find(|item| item.id == id)
                && item.status == Status::Completed
            {
                return Some((id, item.filename.clone()));
            }
        }
        None
    }

    /// An incoming toast interrupted this completion before its timer ran out.
    pub fn defer_completion(&mut self, private: bool, id: DownloadId) {
        self.modes[usize::from(private)].completions.insert(id);
    }

    /// Report transitions only to the window applying the update in the matching privacy mode.
    pub fn apply(&mut self, id: DownloadId, update: Update, private: bool) -> Option<Notice> {
        self.apply_in(id, update, private, crate::context::ContainerId::DEFAULT)
    }

    pub fn apply_in(
        &mut self,
        id: DownloadId,
        update: Update,
        private: bool,
        container: crate::context::ContainerId,
    ) -> Option<Notice> {
        if let Some(item) = self.items.iter_mut().rev().find(|item| item.id == id) {
            let mut next = update.into_download(id);
            next.container = container;
            next.started_at = item.started_at;
            next.from_previous_session = item.from_previous_session && !next.status.is_running();
            let notice = match next.status {
                Status::Completed if item.status.is_active() => {
                    self.modes[usize::from(next.private)].completions.insert(id);
                    (item.private == private && next.private == private)
                        .then_some(Notice::Completed)
                }
                _ if item.private != private || next.private != private => None,
                Status::Paused | Status::Failed | Status::Cancelled if item.status.is_running() => {
                    Some(Notice::Stopped)
                }
                _ => None,
            };
            if *item != next {
                let old_mode = item.private;
                let new_mode = next.private;
                let progress_only = old_mode == new_mode
                    && item.status == next.status
                    && item.from_previous_session == next.from_previous_session
                    && item.filename == next.filename
                    && item.source_url == next.source_url;
                *item = next;
                if progress_only {
                    self.progress_changed(old_mode);
                } else {
                    self.changed(old_mode);
                    if old_mode != new_mode {
                        self.changed(new_mode);
                    }
                }
            }
            return notice;
        }
        // Late callbacks must not resurrect a closed private session.
        if update.private && !update.announced {
            return None;
        }
        let notice = match update.status {
            Status::Completed if update.announced => {
                self.modes[usize::from(update.private)]
                    .completions
                    .insert(id);
                (update.private == private).then_some(Notice::Completed)
            }
            _ if update.private != private => None,
            status if status.is_running() => Some(Notice::Started(update.filename.clone())),
            _ => None,
        };
        let mut item = update.into_download(id);
        item.container = container;
        item.from_previous_session = item.status == Status::Paused;
        self.push(item);
        notice
    }

    /// The downloads whose name or source contains `query` (ignoring case; all of them when it is
    /// blank), in [`Self::rows`] order. Returns at most `limit` of them, how many are in progress,
    /// and how many match in all.
    pub fn search(&self, private: bool, query: &str, limit: usize) -> Search {
        let (rows, active, total) = self.matching_rows(private, query, limit);
        Search {
            active,
            total,
            rows: rows
                .into_iter()
                .map(|row| self.items[row.slot].clone())
                .collect(),
        }
    }

    /// Matches in display order and the length of the active prefix.
    pub fn index(&self, private: bool, query: &str) -> (Vec<DownloadRef>, usize) {
        let (rows, active, _) = self.matching_rows(private, query, usize::MAX);
        (rows, active)
    }

    fn matching_rows(
        &self,
        private: bool,
        query: &str,
        limit: usize,
    ) -> (Vec<DownloadRef>, usize, usize) {
        let query = query.trim().to_lowercase();
        let mut buffer = String::new();
        let mut matches =
            |field: &str| crate::search::lowercase_into(field, &mut buffer).contains(&query);
        let mut running = Vec::new();
        let mut finished = Vec::new();
        let (mut active, mut total) = (0, 0);
        for (slot, item) in self.items.iter().enumerate().rev() {
            if item.private != private
                || !(query.is_empty() || matches(&item.filename) || matches(&item.source_url))
            {
                continue;
            }
            total += 1;
            let row = DownloadRef { id: item.id, slot };
            if item.status.is_active() {
                active += 1;
                if active <= limit {
                    running.push(row);
                }
            } else if total <= limit {
                finished.push(row);
            }
        }
        if running.is_empty() {
            return (finished, active, total);
        }
        finished.truncate(limit - running.len());
        running.append(&mut finished);
        (running, active, total)
    }

    /// A retained row can outlive its slot. Never substitute the new occupant for the original ID.
    pub fn resolve(&self, private: bool, row: DownloadRef) -> Option<&Download> {
        self.items
            .get(row.slot)
            .filter(|item| item.private == private && item.id == row.id)
            .or_else(|| self.visible(private).find(|item| item.id == row.id))
    }

    /// Panel, shelf and keyboard navigation use the same active-first, newest-first order.
    pub fn rows(&self, private: bool, limit: usize) -> (Vec<Download>, usize) {
        self.map_rows(private, limit, Download::clone)
    }

    /// Projects only the requested prefix, without copying URLs or paths for display.
    pub fn map_rows<T>(
        &self,
        private: bool,
        limit: usize,
        map: impl FnMut(&Download) -> T,
    ) -> (Vec<T>, usize) {
        let visible = self.visible(private).rev();
        let mut rows = Vec::with_capacity(limit.min(self.items.len()));
        let active = self.counts(private).active;
        rows.extend(
            visible
                .clone()
                .filter(|item| item.status.is_active())
                .take(active)
                .chain(visible.filter(|item| !item.status.is_active()))
                .take(limit)
                .map(map),
        );
        (rows, active)
    }
}

/// What [`DownloadList::search`] found.
#[derive(Debug, Default)]
pub struct Search {
    /// The first matches, active ones first.
    pub rows: Vec<Download>,
    /// How many matches are in progress.
    pub active: usize,
    /// How many downloads match, including those beyond `rows`.
    pub total: usize,
}

/// An invalid request or an operation that cannot be applied to the current download state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The request is not an HTTP or HTTPS URL.
    InvalidAddress,
    /// The engine is not connected.
    EngineUnavailable,
    /// No download has this identifier.
    NoSuchDownload,
    /// The requested action does not match the download's state.
    InvalidState,
    /// The browser exhausted its 64-bit download identifier space.
    IdExhausted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidAddress => "download URL must use HTTP or HTTPS",
            Self::EngineUnavailable => "the web engine is unavailable",
            Self::NoSuchDownload => "no download has that identifier",
            Self::InvalidState => "the download is not in a state that allows this action",
            Self::IdExhausted => "download identifiers are exhausted",
        })
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn private_changes_do_not_invalidate_public_rows() {
        let mut list = DownloadList::default();
        list.push(download(None, 0));
        let public = list.revision(false);
        let mut private = download(None, 1);
        private.private = true;
        list.push(private);
        assert_eq!(list.revision(false), public);
        assert_eq!(list.rows(true, 0), (vec![], 1));
        let revision = list.revision(true);
        list.retain(|item| !item.private);
        assert_ne!(list.revision(true), revision);
        assert_eq!(list.revision(false), public);
        assert_eq!(list.rows(false, 1).0.len(), 1);
    }

    fn download(length: Option<u64>, bytes: u64) -> Download {
        let request = Request::new("https://example.com/file");
        let mut download =
            Download::pending(DownloadId::next().unwrap(), &request, request.url.clone());
        download.status = Status::Downloading;
        download.total_bytes = length;
        download.bytes_downloaded = bytes;
        download
    }

    #[test]
    fn progress_keeps_the_row_index_but_not_stale_bytes_or_badge_counts() {
        let mut list = DownloadList::default();
        let id = DownloadId::next().unwrap();
        let mut event = Update {
            filename: "first".into(),
            source_url: "https://example.com/file".into(),
            destination: None,
            status: Status::Paused,
            bytes_downloaded: 1,
            total_bytes: Some(10),
            error: None,
            private: false,
            can_resume: true,
            retrying: false,
            announced: false,
            native_id: 1,
        };
        list.apply(id, event.clone(), false);
        assert_eq!(
            list.counts(false),
            DownloadCounts {
                active: 1,
                running: 0,
                this_session: false
            }
        );
        event.status = Status::Downloading;
        list.apply(id, event.clone(), false);
        assert_eq!(
            list.counts(false),
            DownloadCounts {
                active: 1,
                running: 1,
                this_session: true
            }
        );
        let row = list.index(false, "first").0[0];
        let index = list.index_revision(false);
        let revision = list.revision(false);
        event.bytes_downloaded += 2;
        list.apply(id, event.clone(), false);
        assert_ne!(list.revision(false), revision);
        assert_eq!(list.index_revision(false), index);
        assert_eq!(list.resolve(false, row).unwrap().bytes_downloaded, 3);
        event.filename = "second".into();
        list.apply(id, event.clone(), false);
        assert_ne!(list.index_revision(false), index);
        assert!(list.index(false, "first").0.is_empty());
        event.status = Status::Completed;
        list.apply(id, event, false);
        assert_eq!(
            list.counts(false),
            DownloadCounts {
                active: 0,
                running: 0,
                this_session: true
            }
        );
        list.retain(|_| false);
        assert_eq!(list.counts(false), DownloadCounts::default());
    }

    #[test]
    fn a_restored_transfer_takes_up_only_its_own_failed_row() {
        let mut list = DownloadList::default();
        let mut failed = download(None, 5);
        failed.status = Status::Failed;
        failed.destination = Some("/downloads/file".into());
        let id = failed.id;
        let mut attempt = failed.clone();
        attempt.id = DownloadId::next().unwrap();
        let kept = attempt.id;
        list.push(attempt);
        list.push(failed);
        let restored = Update {
            filename: "file".into(),
            source_url: "https://example.com/file".into(),
            destination: Some("/downloads/file".into()),
            status: Status::Paused,
            bytes_downloaded: 5,
            total_bytes: None,
            error: None,
            private: false,
            can_resume: true,
            retrying: false,
            announced: true,
            native_id: 1,
        };
        let another = DownloadId::next().unwrap();
        list.apply(id, restored.clone(), false);
        list.apply(another, restored, false);
        let rows: Vec<_> = list
            .items
            .iter()
            .map(|item| (item.id, item.status))
            .collect();
        assert_eq!(
            rows,
            [
                (kept, Status::Failed),
                (id, Status::Paused),
                (another, Status::Paused)
            ]
        );
    }

    #[test]
    fn a_transfer_restored_before_the_history_loads_is_listed_once() {
        let mut list = DownloadList::default();
        let mut failed = download(None, 5);
        failed.status = Status::Failed;
        failed.started_at = std::time::UNIX_EPOCH;
        let mut restored = failed.clone();
        restored.status = Status::Paused;
        restored.started_at = std::time::SystemTime::now();
        let mut unrelated = failed.clone();
        unrelated.id = DownloadId::next().unwrap();
        let expected = [
            (unrelated.id, Status::Failed),
            (restored.id, Status::Paused),
        ];
        list.push(restored);
        list.prepend_history(vec![failed, unrelated]);
        let rows: Vec<_> = list
            .items
            .iter()
            .map(|item| (item.id, item.status))
            .collect();
        assert_eq!(rows, expected);
        assert_eq!(list.items[1].started_at, std::time::UNIX_EPOCH);
    }

    #[test]
    fn badge_counts_follow_history_import_failure_and_private_cleanup() {
        let mut list = DownloadList::default();
        let mut private = download(None, 0);
        private.private = true;
        list.push(private);
        assert_eq!(list.counts(true).running, 1);
        assert_eq!(list.counts(false), DownloadCounts::default());
        let mut history = download(None, 0);
        history.from_previous_session = true;
        let id = history.id;
        list.prepend_history(vec![history]);
        assert_eq!(list.counts(false).running, 1);
        assert!(!list.counts(false).this_session);
        list.record_error(id, "Could not start".into(), true);
        assert_eq!(list.counts(false), DownloadCounts::default());
        assert_eq!(list.counts(true).running, 1);
        list.retain(|d| !d.private);
        assert_eq!(list.counts(true), DownloadCounts::default());
    }

    #[test]
    fn moving_slots_reindexes_only_affected_rows_without_broadcasting_private_changes() {
        let mut list = DownloadList::default();
        let mut private = download(None, 0);
        private.private = true;
        list.push(private);
        let private_index = list.index_revision(true);
        list.prepend_history(vec![download(None, 1)]);
        assert_ne!(list.index_revision(true), private_index);
        let public_index = list.index_revision(false);
        list.retain(|item| !item.private);
        assert_eq!(list.index_revision(false), public_index);
        let mut private = download(None, 2);
        private.private = true;
        list.push(private);
        list.push(download(None, 3));
        let public_index = list.index_revision(false);
        let public_revision = list.revision(false);
        list.retain(|item| !item.private);
        assert_ne!(list.index_revision(false), public_index);
        assert_eq!(list.revision(false), public_revision);
        let (rows, _) = list.index(false, "");
        assert_eq!(rows[0].slot, 1);
        assert_eq!(rows[1].slot, 0);
    }

    #[test]
    fn limited_download_search_keeps_full_counts_and_active_first_order() {
        let mut list = DownloadList::default();
        for n in 0..60 {
            let mut item = download(None, n);
            if n % 3 != 0 {
                item.status = Status::Completed;
            }
            list.push(item);
        }
        for limit in [0, 1, 12, 20, 21, 42, 100, usize::MAX] {
            let found = list.search(false, "EXAMPLE", limit);
            assert_eq!((found.total, found.active), (60, 20));
            assert_eq!(found.rows, list.rows(false, limit).0);
        }
    }

    #[test]
    fn indexed_rows_never_resolve_a_replacement_or_another_modes_record() {
        let mut list = DownloadList::default();
        let mut private = download(None, 0);
        private.private = true;
        list.push(private);
        list.push(download(None, 1));
        list.push(download(None, 2));
        let (rows, _) = list.index(false, "");
        assert!(list.resolve(true, rows[1]).is_none());
        list.retain(|item| !item.private);
        assert_eq!(list.resolve(false, rows[1]).unwrap().bytes_downloaded, 1);
        assert_eq!(list.resolve(false, rows[0]).unwrap().bytes_downloaded, 2);
        list.retain(|item| item.id != rows[1].id);
        list.push(download(None, 3));
        assert!(list.resolve(false, rows[1]).is_none());
    }

    #[test]
    fn search_matches_name_or_source_and_keeps_active_downloads_first() {
        let mut list = DownloadList::default();
        for (name, status, private) in [
            ("Report.PDF", Status::Completed, false),
            ("photo.png", Status::Downloading, false),
            ("report-draft.pdf", Status::Downloading, false),
            ("secret-report.pdf", Status::Completed, true),
        ] {
            let mut item = download(None, 0);
            item.filename = name.into();
            item.status = status;
            item.private = private;
            list.push(item);
        }
        let found = list.search(false, " REPORT ", 10);
        assert_eq!((found.total, found.active), (2, 1));
        assert_eq!(found.rows[0].filename, "report-draft.pdf");
        assert_eq!(found.rows[1].filename, "Report.PDF");
        assert_eq!(list.search(false, "", 1).rows.len(), 1);
        assert_eq!(list.search(false, "", 1).total, 3);
        assert_eq!(list.search(false, "example.com/file", 10).total, 3);
        assert_eq!(list.search(true, "report", 10).total, 1);
    }

    #[test]
    fn download_filter_preserves_contextual_and_expanding_lowercase() {
        let mut list = DownloadList::default();
        let mut item = download(None, 0);
        item.filename = "ΟΣ".into();
        item.source_url = "https://example.com/İD".into();
        list.push(item);
        assert_eq!(list.index(false, "ος").0.len(), 1);
        assert_eq!(list.index(false, "i\u{307}d").0.len(), 1);
    }

    #[test]
    fn progress_is_weighted_by_bytes_across_downloads() {
        let downloads = [download(Some(100), 50), download(Some(900), 750)];
        assert_eq!(
            PublicProgress::from_downloads(&downloads),
            PublicProgress {
                count: 2,
                percent: Some(80)
            }
        );
    }

    #[test]
    fn a_pending_or_unknown_size_transfer_keeps_the_count_without_a_percentage() {
        let finished_part = download(Some(100), 75);
        let mut unknown = download(None, 0);
        unknown.status = Status::Pending;
        assert_eq!(
            PublicProgress::from_downloads([&finished_part, &unknown]),
            PublicProgress {
                count: 2,
                percent: None
            }
        );
        unknown.total_bytes = Some(0);
        assert_eq!(PublicProgress::from_downloads([&unknown]).percent, None);
    }

    #[test]
    fn only_public_transfers_that_are_running_or_pending_are_shown() {
        let mut private = download(Some(100), 90);
        private.private = true;
        let mut inactive = [
            Status::Paused,
            Status::Completed,
            Status::Failed,
            Status::Cancelled,
        ]
        .map(|status| {
            let mut download = download(Some(100), 100);
            download.status = status;
            download
        });
        let ignored = inactive.iter().chain([&private]);
        assert_eq!(
            PublicProgress::from_downloads(ignored.clone()),
            PublicProgress::default()
        );
        let active = download(Some(100), 10);
        assert_eq!(
            PublicProgress::from_downloads(ignored.chain([&active])),
            PublicProgress {
                count: 1,
                percent: Some(10)
            }
        );
        inactive[0].status = Status::Downloading;
        assert_eq!(PublicProgress::from_downloads(&inactive).count, 1);
    }

    #[test]
    fn inconsistent_byte_counts_are_clamped_and_large_totals_do_not_overflow() {
        let downloads = [
            download(Some(1), u64::MAX),
            download(Some(u64::MAX), u64::MAX),
        ];
        assert_eq!(
            PublicProgress::from_downloads(&downloads).percent,
            Some(100)
        );
    }

    #[test]
    fn cross_mode_apply_queues_completion_for_the_downloads_own_mode() {
        let mut list = DownloadList::default();
        let id = DownloadId::next().unwrap();
        let mut event = Update {
            filename: "file.bin".into(),
            source_url: "https://example.com/file.bin".into(),
            destination: Some(PathBuf::from("/tmp/file.bin")),
            status: Status::Downloading,
            bytes_downloaded: 0,
            total_bytes: Some(100),
            error: None,
            private: false,
            can_resume: true,
            retrying: false,
            announced: true,
            native_id: 1,
        };
        assert!(matches!(
            list.apply(id, event.clone(), false),
            Some(Notice::Started(_))
        ));

        event.bytes_downloaded = 100;
        event.status = Status::Completed;
        assert_eq!(list.apply(id, event, true), None);
        assert_eq!(list.take_completion(true), None);
        assert_eq!(list.take_completion(false).map(|(done, _)| done), Some(id));
    }
}
