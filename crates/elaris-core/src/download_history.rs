// SPDX-License-Identifier: GPL-3.0-only

//! Finished downloads kept across restarts. Ladybird itself restores only resumable unfinished
//! downloads; this keeps the list a user saw: completed, failed and cancelled records from
//! ordinary windows. Private downloads are never written.

use std::hash::{BuildHasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, UNIX_EPOCH};

use crate::downloads::{Download, DownloadId, Request, Status};
use serde::{Deserialize, Serialize};

/// The most records kept; older ones fall off.
const LIMIT: usize = 200;

/// Tells the records this process wrote from those of any other.
static RUN: LazyLock<u64> = LazyLock::new(|| RandomState::new().hash_one(std::process::id()));

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Record {
    #[serde(default = "ordinary_container")]
    container: u64,
    filename: String,
    source_url: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    browser_generated: bool,
    destination: Option<PathBuf>,
    status: RecordStatus,
    bytes_downloaded: u64,
    total_bytes: Option<u64>,
    error: Option<String>,
    /// Whole seconds since the Unix epoch.
    started_at: u64,
    /// The process that wrote the record and the download's identifier there. A profile loaded
    /// again by that process keeps its identifiers, which the engine may still report under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    listed_as: Option<(u64, u64)>,
    /// The rest of the start time. Files from older versions lack it, so those downloads read as
    /// starting at the beginning of their second.
    #[serde(default, skip_serializing_if = "is_zero")]
    started_at_nanos: u32,
}

fn ordinary_container() -> u64 {
    crate::context::ContainerId::DEFAULT.raw()
}

fn is_zero(nanos: &u32) -> bool {
    *nanos == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RecordStatus {
    Completed,
    Failed,
    Cancelled,
}

/// The records to keep from `downloads`, newest last, as the JSON the storage worker writes.
pub fn encode(downloads: &[Download]) -> serde_json::Result<String> {
    let mut records: Vec<Record> = downloads
        .iter()
        .rev()
        .filter(|download| !download.private)
        .filter_map(record)
        .take(LIMIT)
        .collect();
    records.reverse();
    serde_json::to_string(&records)
}

/// Reads the kept records as finished downloads. Those another process wrote get fresh ids. A
/// missing file is no history.
pub fn load(path: &Path) -> io::Result<Vec<Download>> {
    let contents = match std::fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let records: Vec<Record> = serde_json::from_str(&contents).map_err(io::Error::other)?;
    Ok(records.into_iter().filter_map(download).collect())
}

fn record(download: &Download) -> Option<Record> {
    let status = match download.status {
        Status::Completed => RecordStatus::Completed,
        Status::Failed => RecordStatus::Failed,
        Status::Cancelled => RecordStatus::Cancelled,
        _ => return None,
    };
    let started_at = download
        .started_at
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Some(Record {
        container: download.container.raw(),
        filename: download.filename.clone(),
        source_url: download.source_url.clone(),
        browser_generated: download.browser_generated,
        destination: download.destination.clone(),
        status,
        bytes_downloaded: download.bytes_downloaded,
        total_bytes: download.total_bytes,
        error: download.error.clone(),
        started_at: started_at.as_secs(),
        started_at_nanos: started_at.subsec_nanos(),
        listed_as: Some((*RUN, download.id.get())),
    })
}

fn download(record: Record) -> Option<Download> {
    let id = match record.listed_as {
        Some((run, id)) if run == *RUN => DownloadId::from_this_process(id),
        _ => DownloadId::next().ok()?,
    };
    let mut download = Download::pending(id, &Request::new(&record.source_url), record.source_url);
    download.from_previous_session = true;
    download.container = crate::context::ContainerId::from_raw(record.container)?;
    download.browser_generated = record.browser_generated;
    download.filename = record.filename;
    download.destination = record.destination;
    download.status = match record.status {
        RecordStatus::Completed => Status::Completed,
        RecordStatus::Failed => Status::Failed,
        RecordStatus::Cancelled => Status::Cancelled,
    };
    download.bytes_downloaded = record.bytes_downloaded;
    download.total_bytes = record.total_bytes;
    download.error = record.error;
    download.started_at = UNIX_EPOCH
        .checked_add(Duration::from_secs(record.started_at))?
        .checked_add(Duration::from_nanos(record.started_at_nanos.into()))?;
    Some(download)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finished(status: Status, private: bool) -> Download {
        let request = Request::new("https://example.com/a.zip");
        let mut download =
            Download::pending(DownloadId::next().unwrap(), &request, request.url.clone());
        download.status = status;
        download.private = private;
        download.destination = Some(PathBuf::from("/tmp/a.zip"));
        download.started_at = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        download
    }

    #[test]
    fn a_retry_keeps_its_container_after_restart_and_rejects_zero() {
        let mut failed = finished(Status::Failed, false);
        failed.container = crate::context::ContainerId::from_raw(7).unwrap();
        let saved = encode(&[failed.clone()]).unwrap();
        let mut record = serde_json::from_str::<Vec<Record>>(&saved)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(
            download(record.clone()).unwrap().container,
            failed.container
        );
        record.container = 0;
        assert!(download(record).is_none());
    }

    #[test]
    fn failed_screenshots_keep_their_source_but_only_web_transfers_can_be_retried() {
        let failed = finished(Status::Failed, false);
        let capture = Download::saved(
            DownloadId::next().unwrap(),
            failed.source_url.clone(),
            Err("Disk full".into()),
            false,
        );
        let stored = encode(&[failed, capture]).unwrap();
        assert_eq!(stored.matches("browser_generated").count(), 1);
        let mut records = serde_json::from_str::<Vec<Record>>(&stored)
            .unwrap()
            .into_iter();
        let transfer = download(records.next().unwrap()).unwrap();
        let screenshot = download(records.next().unwrap()).unwrap();
        assert_eq!(screenshot.source_url, transfer.source_url);
        assert!(transfer.can_retry());
        assert!(!screenshot.can_retry());
    }

    #[test]
    fn only_finished_ordinary_downloads_round_trip() {
        let downloads = [
            finished(Status::Completed, false),
            finished(Status::Downloading, false),
            finished(Status::Paused, false),
            finished(Status::Failed, true),
            finished(Status::Cancelled, false),
        ];
        let path = std::env::temp_dir().join(format!(
            "elaris-download-history-{}.json",
            std::process::id()
        ));
        std::fs::write(&path, encode(&downloads).unwrap()).unwrap();
        let loaded = load(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let statuses: Vec<Status> = loaded.iter().map(|download| download.status).collect();
        assert_eq!(statuses, [Status::Completed, Status::Cancelled]);
        assert!(loaded.iter().all(|download| download.from_previous_session));
        assert_eq!(
            loaded[0].destination.as_deref(),
            Some(Path::new("/tmp/a.zip"))
        );
        assert_eq!(loaded[0].started_at, downloads[0].started_at);
    }

    #[test]
    fn a_transfer_resumed_after_its_profile_reloads_takes_only_its_own_row() {
        use crate::downloads::{DownloadList, Update};

        let failed = finished(Status::Failed, false);
        // An unrelated failure of the same address and file.
        let other = finished(Status::Failed, false);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("downloads.json");
        std::fs::write(&path, encode(&[failed.clone(), other.clone()]).unwrap()).unwrap();

        let mut list = DownloadList::default();
        list.prepend_history(load(&path).unwrap());
        let restored = Update {
            filename: failed.filename.clone(),
            source_url: failed.source_url.clone(),
            destination: failed.destination.clone(),
            status: Status::Paused,
            bytes_downloaded: 5,
            total_bytes: None,
            error: None,
            private: false,
            can_resume: true,
            retrying: false,
            announced: false,
            native_id: 1,
        };
        list.apply(failed.id, restored, false);
        let rows: Vec<_> = list
            .all()
            .iter()
            .map(|item| (item.id, item.status))
            .collect();
        assert_eq!(
            rows,
            [(failed.id, Status::Paused), (other.id, Status::Failed)]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_non_utf8_destination_fails_encoding_instead_of_erasing_history() {
        use std::os::unix::ffi::OsStrExt;

        let valid = finished(Status::Completed, false);
        let mut invalid = finished(Status::Completed, false);
        invalid.destination = Some(std::ffi::OsStr::from_bytes(b"/tmp/\xff").into());
        assert!(encode(&[valid, invalid]).is_err());
    }

    #[test]
    fn records_of_another_run_get_fresh_ids() {
        let download_kept = finished(Status::Completed, false);
        let mut foreign = record(&download_kept).unwrap();
        foreign.listed_as = Some((RUN.wrapping_add(1), download_kept.id.get()));
        let mut unmarked = foreign.clone();
        unmarked.listed_as = None;
        for record in [foreign, unmarked] {
            assert_ne!(download(record).unwrap().id, download_kept.id);
        }
    }

    #[test]
    fn an_out_of_range_timestamp_does_not_hide_other_downloads() {
        let valid = finished(Status::Completed, false);
        let mut invalid = record(&valid).unwrap();
        invalid.started_at = u64::MAX;
        let records = [invalid, record(&valid).unwrap()];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("downloads.json");
        std::fs::write(&path, serde_json::to_vec(&records).unwrap()).unwrap();

        let loaded = load(&path).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].started_at, valid.started_at);
    }

    #[test]
    fn start_times_keep_their_fraction_and_whole_second_records_stay_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("downloads.json");
        let mut precise = finished(Status::Completed, false);
        precise.started_at += Duration::from_nanos(123_456_789);
        std::fs::write(&path, encode(std::slice::from_ref(&precise)).unwrap()).unwrap();
        assert_eq!(load(&path).unwrap()[0].started_at, precise.started_at);

        let whole = r#"[{"filename":"a.zip","source_url":"https://example.com/a.zip","destination":"/tmp/a.zip","status":"completed","bytes_downloaded":1,"total_bytes":1,"error":null,"started_at":1700000000}]"#;
        std::fs::write(&path, whole).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(
            loaded[0].started_at,
            UNIX_EPOCH + Duration::from_secs(1_700_000_000)
        );
        assert!(!encode(&loaded).unwrap().contains("started_at_nanos"));
    }

    #[test]
    fn a_missing_file_is_an_empty_history() {
        let path = std::env::temp_dir().join("elaris-download-history-missing.json");
        assert!(load(&path).unwrap().is_empty());
    }
}
