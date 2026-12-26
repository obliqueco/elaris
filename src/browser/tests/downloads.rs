// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{DownloadAction, SessionCommand, Update};
use elaris_core::context::{ContextKey, ProfileId};
use elaris_core::downloads::{self, Request as DownloadRequest, Status as DownloadStatus};

#[test]
fn download_directory_updates_are_engine_commands_and_report_without_failing_the_browser() {
    let (mut browser, fake) = connected();
    let path = std::path::PathBuf::from("/tmp/elaris-downloads");
    browser.set_download_directory(Some(path.clone()));
    assert_eq!(sent(&fake), [Command::SetDownloadDirectory(Some(path))]);

    fake.updates
        .send(Update::DownloadDirectoryFailed(
            "directory is read-only".into(),
            ContextKey::DEFAULT,
        ))
        .unwrap();
    let polled = browser.poll();
    assert!(polled.changed);
    assert_eq!(
        polled.download_directory_errors,
        [(ProfileId::DEFAULT, "directory is read-only".to_owned())]
    );
    assert!(browser.engine_error.is_none());

    browser.set_download_directory(None);
    assert_eq!(sent(&fake), [Command::SetDownloadDirectory(None)]);
}

#[test]
fn downloads_are_queued_with_a_stable_id_and_can_be_cancelled() {
    let (mut browser, fake) = connected();
    let id = browser
        .start_download(
            DownloadRequest::new("https://example.com/archive.zip"),
            ProfileId::DEFAULT,
        )
        .expect("an HTTP download can be queued");

    let downloads = browser.downloads();
    let download = downloads
        .iter()
        .find(|download| download.id == id)
        .expect("queued download is visible immediately");
    assert_eq!(download.status, DownloadStatus::Pending);
    assert_eq!(download.source_url, "https://example.com/archive.zip");
    assert_eq!(download.filename, "archive.zip");
    assert_eq!(
        fake.commands.recv().expect("start command is queued"),
        Command::StartDownload(id, DownloadRequest::new("https://example.com/archive.zip"))
    );

    browser
        .cancel_download(id)
        .expect("pending download can be cancelled");
    assert_eq!(
        fake.commands.recv().expect("cancel command is queued"),
        Command::DownloadAction(id, DownloadAction::Cancel, ContextKey::DEFAULT)
    );
}

#[test]
fn downloads_reject_non_http_addresses_and_unavailable_engines() {
    let mut disconnected = Browser::default();
    assert_eq!(
        disconnected.start_download(
            DownloadRequest::new("https://example.com"),
            ProfileId::DEFAULT
        ),
        Err(Error::Download(downloads::Error::EngineUnavailable))
    );

    let (mut browser, _) = connected();
    assert_eq!(
        browser.start_download(
            DownloadRequest::new("file:///etc/passwd"),
            ProfileId::DEFAULT
        ),
        Err(Error::Download(downloads::Error::InvalidAddress))
    );
}

#[test]
fn downloads_accept_case_insensitive_http_schemes() {
    let (mut browser, fake) = connected();
    let request = DownloadRequest::new("HTTPS://example.com/archive.zip");

    let id = browser
        .start_download(request.clone(), ProfileId::DEFAULT)
        .expect("HTTP schemes are case-insensitive");

    assert!(matches!(
        fake.commands.recv().expect("start command is queued"),
        Command::StartDownload(command_id, command_request)
            if command_id == id && command_request == request
    ));
}

#[test]
fn clearing_finished_downloads_keeps_paused_downloads_resumable() {
    let (browser, _) = connected();
    let paused = record(&browser, DownloadStatus::Paused, true);
    let completed = record(&browser, DownloadStatus::Completed, false);

    browser.remove_finished_downloads(None);

    let remaining = browser.downloads();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, paused);
    assert!(remaining.iter().all(|download| download.id != completed));
}

#[test]
fn a_cleared_download_the_engine_resumed_stays_listed_once_it_finishes() {
    let (mut browser, _) = connected();
    let resumed = record(&browser, DownloadStatus::Downloading, true);
    let failed = record(&browser, DownloadStatus::Failed, false);
    let mut cleared = std::collections::HashSet::from([resumed, failed]);

    assert!(browser.forget_cleared_downloads(ProfileId::DEFAULT, &mut cleared));
    assert_eq!(cleared, std::collections::HashSet::from([failed]));

    let mut finished = browser.downloads();
    finished[0].status = DownloadStatus::Completed;
    browser.downloads = Default::default();
    browser.downloads.lock().unwrap().prepend_history(finished);
    assert!(!browser.forget_cleared_downloads(ProfileId::DEFAULT, &mut cleared));
    assert_eq!(browser.downloads()[0].id, resumed);
}

#[test]
fn clearing_finished_downloads_keeps_those_of_the_other_mode() {
    for clearing_private in [false, true] {
        let mut browser = Browser {
            private: !clearing_private,
            ..Browser::default()
        };
        let kept = record(&browser, DownloadStatus::Completed, false);
        browser.private = clearing_private;
        record(&browser, DownloadStatus::Completed, false);

        browser.remove_finished_downloads(None);

        assert!(browser.downloads().is_empty());
        browser.private = !clearing_private;
        let remaining: Vec<_> = browser.downloads().iter().map(|item| item.id).collect();
        assert_eq!(remaining, [kept], "clearing private: {clearing_private}");
    }
}

#[test]
fn private_and_ordinary_windows_each_list_only_their_own_downloads() {
    let mut browser = Browser::default();
    let download = |private| downloads::Download {
        private,
        ..downloads::Download::pending(
            downloads::DownloadId::next().unwrap(),
            &DownloadRequest::new("https://example.com/file.zip"),
            "https://example.com/file.zip".into(),
        )
    };
    browser.download_list().push(download(false));
    browser.download_list().push(download(true));
    assert!(browser.downloads().iter().all(|d| !d.private) && browser.downloads().len() == 1);
    assert_eq!(browser.active_download_count(), 1);
    assert!(browser.take_download_change());
    assert!(!browser.take_download_change());
    browser.private = true;
    assert!(browser.downloads().iter().all(|d| d.private) && browser.downloads().len() == 1);
    assert_eq!(browser.active_download_count(), 1);
    assert!(browser.take_download_change());
    assert!(!browser.take_download_change());
    browser.forget_private_downloads();
    assert!(browser.downloads().is_empty());
    browser.private = false;
    assert_eq!(browser.downloads().len(), 1, "ordinary downloads stay");
}

#[test]
fn only_current_downloads_in_the_same_mode_reveal_the_button() {
    let (mut browser, _fake) = connected();
    assert!(!browser.has_session_downloads());

    // Exercise the real history decoder rather than hand-marking a record as restored.
    record(&browser, DownloadStatus::Completed, false);
    let history = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        history.path(),
        elaris_core::download_history::encode(&browser.downloads()).unwrap(),
    )
    .unwrap();
    browser.downloads = Default::default();
    browser
        .download_list()
        .prepend_history(elaris_core::download_history::load(history.path()).unwrap());
    assert_eq!(browser.downloads().len(), 1);
    assert!(!browser.has_session_downloads());

    browser.private = true;
    let private = downloads::Download::saved(
        downloads::DownloadId::next().unwrap(),
        "https://example.com/private".into(),
        Ok(std::path::PathBuf::from("/tmp/private.png")),
        true,
    );
    browser.downloads.lock().unwrap().push(private);
    assert!(browser.has_session_downloads());
    browser.private = false;
    assert!(!browser.has_session_downloads());

    let current = browser
        .start_download(
            DownloadRequest::new("https://example.com/current.zip"),
            ProfileId::DEFAULT,
        )
        .unwrap();
    assert!(browser.has_session_downloads());
    browser
        .download_list()
        .record_error(current, "offline".into(), true);
    assert!(browser.has_session_downloads());
    browser.remove_download(current).unwrap();
    assert_eq!(
        browser.downloads().len(),
        1,
        "saved history stays accessible"
    );
    assert!(!browser.has_session_downloads());
}

fn record(browser: &Browser, status: DownloadStatus, can_resume: bool) -> downloads::DownloadId {
    let request = DownloadRequest::new("https://example.com/big.iso").suggested_filename("big.iso");
    let mut download = downloads::Download::pending(
        downloads::DownloadId::next().unwrap(),
        &request,
        request.url.clone(),
    );
    download.private = browser.private;
    download.status = status;
    download.can_resume = can_resume;
    download.destination = Some(std::path::PathBuf::from("/tmp/big.iso"));
    let id = download.id;
    browser.downloads.lock().unwrap().push(download);
    id
}

#[test]
fn pause_resume_open_and_remove_follow_each_downloads_state() {
    let (browser, fake) = connected();
    let running = record(&browser, DownloadStatus::Downloading, true);
    let fixed = record(&browser, DownloadStatus::Downloading, false);
    let paused = record(&browser, DownloadStatus::Paused, true);
    let done = record(&browser, DownloadStatus::Completed, false);

    assert!(browser.pause_download(running).is_ok());
    assert!(
        browser.pause_download(fixed).is_err(),
        "a server without ranges can't pause"
    );
    assert!(browser.resume_download(paused).is_ok());
    assert!(browser.resume_download(running).is_err());
    assert!(
        browser.cancel_download(paused).is_ok(),
        "a paused download can be cancelled"
    );
    assert!(browser.open_download(done).is_ok());
    assert!(browser.open_download(running).is_err());
    assert_eq!(
        sent(&fake),
        [
            Command::DownloadAction(running, DownloadAction::Pause, ContextKey::DEFAULT),
            Command::DownloadAction(paused, DownloadAction::Resume, ContextKey::DEFAULT),
            Command::DownloadAction(paused, DownloadAction::Cancel, ContextKey::DEFAULT),
            Command::DownloadAction(
                done,
                DownloadAction::Open("/tmp/big.iso".into()),
                ContextKey::DEFAULT,
            ),
        ]
    );

    assert!(
        browser.remove_download(running).is_err(),
        "active downloads stay listed"
    );
    assert!(browser.remove_download(done).is_ok());
    assert!(
        browser
            .downloads()
            .iter()
            .all(|download| download.id != done)
    );
}

#[test]
fn retry_starts_the_address_again_in_place_of_the_failed_record() {
    let (mut browser, fake) = connected();
    let failed = record(&browser, DownloadStatus::Failed, false);
    let retried = browser
        .retry_download(failed)
        .expect("a failed download can be retried");
    let downloads = browser.downloads();
    assert!(downloads.iter().all(|download| download.id != failed));
    assert_eq!(
        downloads
            .iter()
            .find(|d| d.id == retried)
            .map(|d| d.filename.as_str()),
        Some("big.iso")
    );
    assert!(matches!(
        sent(&fake).as_slice(),
        [Command::StartDownload(id, request)] if *id == retried && request.url == "https://example.com/big.iso"
    ));
    let done = record(&browser, DownloadStatus::Completed, false);
    assert!(browser.retry_download(done).is_err());
}

/// A private window acts on its own profile's downloads, whichever profile that is.
#[test]
fn a_profiles_private_window_acts_on_its_own_downloads() {
    let (engine, fake) = Engine::fake();
    let work = crate::profiles::other_profile_id();
    let mut browser = Browser::default();
    browser.start_in_profile(work, None);
    browser.share_downloads(work, browser.downloads.clone());
    browser.enter_private_mode();
    browser.connect(engine);
    let running = record(&browser, DownloadStatus::Downloading, true);
    let paused = record(&browser, DownloadStatus::Paused, true);
    let done = record(&browser, DownloadStatus::Completed, false);

    browser.pause_download(running).unwrap();
    browser.cancel_download(running).unwrap();
    browser.resume_download(paused).unwrap();
    browser.open_download(done).unwrap();
    browser.reveal_download(done).unwrap();
    let file = std::path::PathBuf::from("/tmp/big.iso");
    let act = |id, action| Command::DownloadAction(id, action, ContextKey::Private(work));
    assert_eq!(
        sent(&fake),
        [
            act(running, DownloadAction::Pause),
            act(running, DownloadAction::Cancel),
            act(paused, DownloadAction::Resume),
            act(done, DownloadAction::Open(file.clone())),
            act(done, DownloadAction::Reveal(file)),
        ]
    );
}

/// What the engine does not take is reported, and leaves the list as it was.
#[test]
fn a_download_request_the_engine_does_not_take_fails() {
    let (mut browser, fake) = connected();
    let running = record(&browser, DownloadStatus::Downloading, true);
    let failed = record(&browser, DownloadStatus::Failed, false);
    drop(fake);

    let unavailable = Error::Download(downloads::Error::EngineUnavailable);
    let request = DownloadRequest::new("https://example.com/file.zip");
    assert_eq!(browser.pause_download(running), Err(unavailable.clone()));
    assert_eq!(browser.cancel_download(running), Err(unavailable.clone()));
    assert_eq!(
        browser.start_download(request, ProfileId::DEFAULT),
        Err(unavailable.clone())
    );
    assert_eq!(browser.retry_download(failed), Err(unavailable));
    let listed: Vec<_> = browser.downloads().iter().map(|item| item.id).collect();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&running) && listed.contains(&failed));
}

#[test]
fn private_windows_do_not_issue_ordinary_download_requests() {
    let (mut browser, fake) = connected();
    browser.private = true;
    let id = record(&browser, DownloadStatus::Failed, false);

    assert_eq!(
        browser.start_download(
            DownloadRequest::new("https://example.com/file.zip"),
            ProfileId::DEFAULT
        ),
        Err(Error::Download(downloads::Error::InvalidState))
    );
    assert_eq!(
        browser.retry_download(id),
        Err(Error::Download(downloads::Error::InvalidState))
    );
    assert!(sent(&fake).is_empty());
    assert_eq!(browser.downloads().len(), 1);
    assert!(browser.remove_download(id).is_ok());
}

#[test]
fn screenshots_are_listed_among_the_downloads() {
    let (mut browser, fake) = ready();
    let tab = browser.open_tab("example.com").unwrap();
    browser.poll();
    browser.take_screenshot(tab, true);
    browser.take_screenshot(tab, false);
    let sent = sent(&fake);
    assert!(sent.contains(&view(tab, ViewCommand::Screenshot { full: true })));
    assert!(
        !sent.contains(&view(tab, ViewCommand::Screenshot { full: false })),
        "a page asks for one screenshot at a time"
    );

    let path = std::env::temp_dir().join("elaris-screenshot-test.png");
    fake.updates
        .send(Update::Screenshot(tab, Ok(path.clone())))
        .unwrap();
    let polled = browser.poll();
    assert_eq!(polled.screenshots, [(ProfileId::DEFAULT, true)]);
    assert_eq!(polled.downloads_changed, [ProfileId::DEFAULT]);
    browser.take_screenshot(tab, false);
    fake.updates
        .send(Update::Screenshot(tab, Err("No space left".into())))
        .unwrap();
    browser.poll();
    let downloads = browser.downloads();
    assert_eq!(downloads[0].status, DownloadStatus::Completed);
    assert_eq!(downloads[0].destination.as_ref(), Some(&path));
    assert_eq!(downloads[0].filename, "elaris-screenshot-test.png");
    assert_eq!(downloads[0].source_url, "https://example.com");
    assert_eq!(downloads[1].status, DownloadStatus::Failed);
    assert_eq!(downloads[1].error.as_deref(), Some("No space left"));
}

#[test]
fn a_screenshot_of_a_page_closed_before_it_finished_is_dropped() {
    let (mut browser, fake) = ready();
    let tab = browser.open_tab("example.com").unwrap();
    browser.poll();
    browser.take_screenshot(tab, false);
    browser.close_tab(tab);
    browser.poll();
    fake.updates
        .send(Update::Screenshot(tab, Err("closed".into())))
        .unwrap();
    assert!(browser.poll().screenshots.is_empty());
    assert!(browser.downloads().is_empty());
}

#[test]
fn a_screenshot_asked_for_before_a_move_finishes_in_the_destination() {
    let (mut source, fake) = ready();
    let mut destination = Browser::default();
    destination.connect(source.engine.clone().unwrap());
    let tab = source.open_tab("example.com").unwrap();
    source.poll();
    source.take_screenshot(tab, false);
    source
        .transfer_tab(&mut destination, tab, crate::tab::TabSection::Regular, 0)
        .unwrap();
    destination.tab_mut(tab).unwrap().url = "https://b.example/".into();
    sent(&fake);
    destination.take_screenshot(tab, false);
    assert!(
        !sent(&fake).contains(&view(tab, ViewCommand::Screenshot { full: false })),
        "the moved page still waits for its first screenshot"
    );

    let path = std::env::temp_dir().join("elaris-moved-screenshot.png");
    fake.updates
        .send(Update::Screenshot(tab, Ok(path)))
        .unwrap();
    assert_eq!(destination.poll().screenshots, [(ProfileId::DEFAULT, true)]);
    assert_eq!(destination.downloads()[0].source_url, "https://example.com");
    destination.take_screenshot(tab, true);
    assert!(sent(&fake).contains(&view(tab, ViewCommand::Screenshot { full: true })));
}

#[test]
fn a_screenshot_that_cannot_be_sent_is_not_waited_for() {
    let (mut browser, fake) = ready();
    let tab = browser.open_tab("example.com").unwrap();
    browser.poll();
    drop(fake);
    browser.take_screenshot(tab, false);
    assert!(browser.tab(tab).unwrap().engine.screenshot.is_none());
}

#[test]
fn only_a_newly_started_download_is_announced() {
    let browser = Browser::default();
    let id = downloads::DownloadId::next().unwrap();
    let update = |status| downloads::Update {
        filename: "file.zip".into(),
        source_url: "https://example.com/file.zip".into(),
        destination: None,
        status,
        bytes_downloaded: 0,
        total_bytes: None,
        error: None,
        private: false,
        can_resume: false,
        retrying: false,
        announced: status == DownloadStatus::Downloading,
        native_id: 1,
    };
    assert_eq!(
        browser
            .download_list()
            .apply(id, update(DownloadStatus::Downloading), browser.private),
        Some("file.zip".into())
    );
    assert_eq!(
        browser
            .download_list()
            .apply(id, update(DownloadStatus::Completed), browser.private),
        None
    );
    browser.remove_download(id).unwrap();
    assert!(!browser.has_session_downloads());

    // A paused download a previous run restored only reveals the button after resuming.
    let restored = downloads::DownloadId::next().unwrap();
    assert_eq!(
        browser
            .download_list()
            .apply(restored, update(DownloadStatus::Paused), browser.private),
        None
    );
    assert!(!browser.has_session_downloads());
    browser.download_list().apply(
        restored,
        update(DownloadStatus::Downloading),
        browser.private,
    );
    assert!(browser.has_session_downloads());
}

#[test]
fn download_announcements_follow_window_privacy_in_either_poll_order() {
    for private_first in [false, true] {
        let (engine, fake) = Engine::fake();
        let mut ordinary = Browser::default();
        let mut private = Browser::default();
        private.enter_private_mode();
        private.downloads = ordinary.downloads.clone();
        ordinary.connect(engine.clone());
        private.connect(engine);
        for is_private in [false, true] {
            fake.updates
                .send(Update::Download(
                    downloads::DownloadId::next().unwrap(),
                    downloads::Update {
                        filename: if is_private {
                            "private.zip"
                        } else {
                            "ordinary.zip"
                        }
                        .into(),
                        source_url: "https://example.com/file.zip".into(),
                        destination: None,
                        status: DownloadStatus::Downloading,
                        bytes_downloaded: 0,
                        total_bytes: None,
                        error: None,
                        private: is_private,
                        can_resume: false,
                        retrying: false,
                        announced: true,
                        native_id: 1,
                    },
                    if is_private {
                        ContextKey::Private(ProfileId::DEFAULT)
                    } else {
                        ContextKey::DEFAULT
                    },
                ))
                .unwrap();
        }
        let (ordinary_polled, private_polled) = if private_first {
            let private_polled = private.poll();
            (ordinary.poll(), private_polled)
        } else {
            (ordinary.poll(), private.poll())
        };
        assert_eq!(
            ordinary_polled.started_downloads,
            [(ProfileId::DEFAULT, "ordinary.zip".to_owned())]
        );
        assert_eq!(
            private_polled.started_downloads,
            [(ProfileId::DEFAULT, "private.zip".to_owned())]
        );
        assert_eq!(ordinary.downloads().len(), 1);
        assert_eq!(private.downloads().len(), 1);
    }
}

#[test]
fn a_closed_private_session_leaves_nothing_for_the_next_private_window() {
    let (engine, fake) = Engine::fake();
    let mut ordinary = Browser::default();
    ordinary.connect(engine.clone());
    let id = downloads::DownloadId::next().unwrap();
    for status in [DownloadStatus::Downloading, DownloadStatus::Cancelled] {
        fake.updates
            .send(Update::Download(
                id,
                downloads::Update {
                    filename: "private.zip".into(),
                    source_url: "https://example.com/file.zip".into(),
                    destination: None,
                    status,
                    bytes_downloaded: 0,
                    total_bytes: None,
                    error: None,
                    private: true,
                    can_resume: false,
                    retrying: false,
                    announced: status == DownloadStatus::Downloading,
                    native_id: 1,
                },
                ContextKey::Private(ProfileId::DEFAULT),
            ))
            .unwrap();
    }
    assert!(ordinary.poll().started_downloads.is_empty());

    let mut private = Browser::default();
    private.enter_private_mode();
    private.downloads = ordinary.downloads.clone();
    private.connect(engine);
    assert!(private.poll().started_downloads.is_empty());
    assert!(private.downloads().is_empty());
}

#[test]
fn a_private_download_that_finishes_before_its_window_polls_still_appears() {
    let (engine, fake) = Engine::fake();
    let mut ordinary = Browser::default();
    let mut private = Browser::default();
    private.enter_private_mode();
    private.downloads = ordinary.downloads.clone();
    ordinary.connect(engine.clone());
    private.connect(engine);
    let id = downloads::DownloadId::next().unwrap();
    for status in [DownloadStatus::Downloading, DownloadStatus::Completed] {
        fake.updates
            .send(Update::Download(
                id,
                downloads::Update {
                    filename: "private.zip".into(),
                    source_url: "https://example.com/file.zip".into(),
                    destination: None,
                    status,
                    bytes_downloaded: 0,
                    total_bytes: None,
                    error: None,
                    private: true,
                    can_resume: false,
                    retrying: false,
                    announced: status == DownloadStatus::Downloading,
                    native_id: 1,
                },
                ContextKey::Private(ProfileId::DEFAULT),
            ))
            .unwrap();
    }
    assert!(ordinary.poll().started_downloads.is_empty());
    assert_eq!(
        private.poll().started_downloads,
        [(ProfileId::DEFAULT, "private.zip".to_owned())]
    );
    assert_eq!(private.downloads().len(), 1);
    assert_eq!(private.downloads()[0].status, DownloadStatus::Completed);
}

#[test]
fn a_private_download_that_finished_after_its_window_closed_stays_gone() {
    let (engine, fake) = Engine::fake();
    let mut ordinary = Browser::default();
    let mut private = Browser::default();
    private.enter_private_mode();
    private.downloads = ordinary.downloads.clone();
    ordinary.connect(engine.clone());
    private.connect(engine.clone());
    let id = downloads::DownloadId::next().unwrap();
    for status in [DownloadStatus::Downloading, DownloadStatus::Completed] {
        fake.updates
            .send(Update::Download(
                id,
                downloads::Update {
                    filename: "private.zip".into(),
                    source_url: "https://example.com/file.zip".into(),
                    destination: None,
                    status,
                    bytes_downloaded: 0,
                    total_bytes: None,
                    error: None,
                    private: true,
                    can_resume: false,
                    retrying: false,
                    announced: status == DownloadStatus::Downloading,
                    native_id: 1,
                },
                ContextKey::Private(ProfileId::DEFAULT),
            ))
            .unwrap();
    }
    assert!(ordinary.poll().started_downloads.is_empty());
    // The last private window closes before it polls.
    private.forget_private_downloads();
    drop(private);

    let mut next = Browser::default();
    next.enter_private_mode();
    next.downloads = ordinary.downloads.clone();
    next.connect(engine);
    assert!(next.poll().started_downloads.is_empty());
    assert!(next.downloads().is_empty());
}

#[test]
fn private_progress_reported_after_its_session_closed_stays_gone() {
    let (engine, fake) = Engine::fake();
    let mut ordinary = Browser::default();
    ordinary.connect(engine.clone());
    let mut closing = Browser::default();
    closing.enter_private_mode();
    closing.downloads = ordinary.downloads.clone();
    closing.connect(engine.clone());
    let id = downloads::DownloadId::next().unwrap();
    let update = |status, announced| {
        Update::Download(
            id,
            downloads::Update {
                filename: "private.zip".into(),
                source_url: "https://example.com/file.zip".into(),
                destination: None,
                status,
                bytes_downloaded: 0,
                total_bytes: None,
                error: None,
                private: true,
                can_resume: false,
                retrying: false,
                announced,
                native_id: 1,
            },
            ContextKey::Private(ProfileId::DEFAULT),
        )
    };
    fake.updates
        .send(update(DownloadStatus::Downloading, true))
        .unwrap();
    assert_eq!(
        closing.poll().started_downloads,
        [(ProfileId::DEFAULT, "private.zip".to_owned())]
    );
    closing.forget_private_downloads();
    drop(closing);
    // The engine reports more before it resets the private session.
    for status in [DownloadStatus::Downloading, DownloadStatus::Completed] {
        fake.updates.send(update(status, false)).unwrap();
    }

    let mut next = Browser::default();
    next.enter_private_mode();
    next.downloads = ordinary.downloads.clone();
    next.connect(engine);
    assert!(next.poll().started_downloads.is_empty());
    assert!(next.downloads().is_empty());
}

#[test]
fn shelf_is_a_prefix_of_the_keyboard_order_and_counts_hidden_transfers() {
    let (mut browser, _) = connected();
    let paused = record(&browser, DownloadStatus::Paused, true);
    let completed = record(&browser, DownloadStatus::Completed, false);
    let pending = record(&browser, DownloadStatus::Pending, false);
    let (rows, active) = browser.download_rows(usize::MAX);
    assert_eq!(active, 2);
    assert_eq!(
        rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        [pending, paused, completed]
    );
    let (shelf, total) = browser.download_rows(1);
    assert_eq!(shelf, rows[..1]);
    assert_eq!(total, active);
    browser.private = true;
    assert_eq!(browser.download_rows(1), (vec![], 0));
}

/// A page in a space off screen still reports its downloads, to its own profile's list rather than
/// the one on screen.
#[test]
fn notices_of_a_profile_off_screen_reach_that_profile() {
    let (mut browser, fake) = connected();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let theirs = std::sync::Arc::new(std::sync::Mutex::new(downloads::DownloadList::default()));
    browser.share_profile_downloads(other, theirs.clone());
    browser.create_space("Work", None, None, other).unwrap();
    let key = ContextKey::Persistent(other, elaris_core::context::ContainerId::DEFAULT);
    fake.updates
        .send(Update::Download(
            downloads::DownloadId::next().unwrap(),
            downloads::Update {
                filename: "work.zip".into(),
                source_url: "https://work.example/work.zip".into(),
                destination: None,
                status: DownloadStatus::Downloading,
                bytes_downloaded: 0,
                total_bytes: None,
                error: None,
                private: false,
                can_resume: false,
                retrying: false,
                announced: true,
                native_id: 1,
            },
            key,
        ))
        .unwrap();
    let polled = browser.poll();
    assert_eq!(polled.downloads_changed, [other]);
    assert_eq!(theirs.lock().unwrap().all().len(), 1);
    assert!(
        browser.downloads().is_empty(),
        "the list on screen is the default's"
    );
}

/// Save Link As on a page of another profile than the space's downloads in that page's session
/// and lists the file among that profile's downloads.
#[test]
fn a_download_starts_in_the_profile_it_was_asked_for() {
    let (mut browser, fake) = connected();
    let dir = tempfile::tempdir().unwrap();
    let profiles =
        crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(dir.path()))
            .unwrap();
    let work = profiles.create("Work").unwrap();
    browser.add_profile(work, Some(profiles.services(work).unwrap().lease()));
    let list = std::sync::Arc::<std::sync::Mutex<elaris_core::downloads::DownloadList>>::default();
    browser.share_profile_downloads(work, list.clone());
    let request = DownloadRequest::new("https://example.com/work.zip");
    let id = browser.start_download(request.clone(), work).unwrap();

    assert!(browser.downloads().is_empty());
    assert!(list.lock().unwrap().all().iter().any(|item| item.id == id));
    match fake.commands.try_recv().unwrap() {
        Command::InSession(scope, SessionCommand::Start(started, _)) => {
            assert_eq!(started, id);
            assert_eq!(scope.key.profile(), work);
        }
        other => panic!("expected a start in Work's session, got {other:?}"),
    }
}

#[test]
fn a_transfer_of_a_profile_off_screen_counts_as_unfinished() {
    let (mut browser, _fake) = connected();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    browser.share_profile_downloads(ProfileId::DEFAULT, browser.downloads.clone());
    let theirs = std::sync::Arc::new(std::sync::Mutex::new(downloads::DownloadList::default()));
    browser.share_profile_downloads(other, theirs.clone());
    assert!(!browser.any_unfinished_downloads());

    let id = record(&browser, DownloadStatus::Downloading, false);
    let transfer = browser.downloads.lock().unwrap().all()[0].clone();
    assert!(browser.any_unfinished_downloads());
    browser
        .downloads
        .lock()
        .unwrap()
        .retain(|download| download.id != id);
    assert!(!browser.any_unfinished_downloads());

    theirs.lock().unwrap().push(transfer);
    assert!(!browser.has_unfinished_downloads());
    assert!(browser.any_unfinished_downloads());
}
