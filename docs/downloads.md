# Downloads

Open **Downloads** to see progress and manage saved files. The list is that of the profile whose
Space is on screen, and each profile saves to its own download folder. A download that starts for
another profile is named only while its page is on screen. Private windows have a separate list per
profile; closing the last private window of a profile forgets that list, but does not remove files
already saved to disk.

Named containers share the profile’s downloads list. The transfer runs in the
initiating tab’s session, and the saved entry records the container for **Retry**.
If that container has been removed, Elaris refuses the retry. Files already saved
on disk remain in place.

Elaris uses the pinned Ladybird `LibWebView::FileDownloader` for page initiated and direct HTTP(S) downloads. The bridge does not implement HTTP, write response bodies, or maintain a second transfer engine.

## Ladybird integration

The vendored Ladybird revision is pinned by the `vendor/ladybird` submodule. Its `WebContentPage` reports a download URL, response suggested filename, optional content length, and any response bytes already received. `Application` routes the request to `FileDownloader`, which owns the network transfer, progress, temporary `.download` file, final rename, collision protection, cancellation, and transfer errors. The Qt front end observes these downloads and supplies open, reveal, and cancel actions.

Elaris's C++ bridge observes `FileDownloader` and copies URL, filename, destination, status, byte counts, and errors into the C callback for the duration of that call. Rust copies those values into owned `Download` snapshots. The browser maps Ladybird's private numeric IDs to stable `DownloadId`s. Page initiated transfers belong to Ladybird's application, so they keep running when their source tab closes.

Ladybird's application uses the platform Downloads directory from `Core::StandardPaths`; its filename utilities sanitize suggested names and add collision suffixes. Elaris leaves that behavior intact by default. Page-initiated transfers use the default Downloads destination. **Save Image As…** uses the user-selected path in ordinary windows. `ELARIS_DOWNLOAD_DIR` can set an absolute destination for an Elaris process, and the low-level Rust bridge also has a per-instance directory override for isolated fixtures.

## Rust API and UI

`elaris_core::downloads` owns transfer records, progress updates and the active-first ordering shared by the panel, shelf and keyboard navigation. Each window observes the revision for its browsing mode. An unchanged poll compares a pair of values without walking or cloning the history. Direct starts, cancel, open, and reveal are queued to the engine thread; Ladybird transfers and filesystem activity stay off Elaris UI's UI thread. Ladybird throttles transfer notifications, which also limits progress redraws.

The compact Downloads and appearance icon buttons share the sidebar footer, aligned with the page container's bottom inset. An active-count badge appears when transfers start. The Downloads popover lists current-process downloads, showing a determinate bar when the response length is known and an animated indeterminate bar otherwise, alongside transferred bytes. It can cancel active transfers, open completed files with the OS default handler, or reveal the file in Finder/the Linux file manager. The app does not execute downloaded files. Downloads the server lets resume (byte ranges with a strong `ETag` or `Last-Modified`) can be paused and resumed. At shutdown the bridge pauses them and cancels the rest; Ladybird restores the paused ones next launch, and Elaris lists them paused for the user to resume or cancel. A lost connection shows "retrying" while Ladybird tries again by itself. In ordinary windows, failed or cancelled downloads offer **Retry**, which starts the address again in place of the old record. Finished entries can be removed from either list; their files stay. **Retry** and **Save Image As…** are not offered in private windows because those actions currently start in the ordinary engine session.

Ladybird keeps only resumable unfinished downloads, so Elaris keeps the list itself: completed, failed and cancelled downloads from ordinary windows are written to `downloads.json` in the application data directory (at most 200, newest kept) and listed again at launch. Each record also carries its `DownloadId` with a number drawn once per process, so a profile unloaded and loaded again in one run keeps its identifiers and a transfer the restarted engine resumes takes up its own failed row. The engine waits for such a transfer only until its session has opened and reported what it restored; one that did not come back stays failed and its address and path are dropped. Deleting a profile drops them for its transfers at once, even while the engine restarts, along with every report that was waiting for its windows; later reports of it are dropped too. Records of any other run get fresh identifiers. When that file cannot be read, Elaris leaves it untouched and new downloads are listed for that run only, until the whole download history is cleared from Clear Browsing Data or on quit. Clearing works on a readable file even before the launch data is listed. Entries leave the list only after the file is rewritten, so a failed write loses nothing and is reported. Records saved by older versions store whole seconds; one from the same second as a time-ranged clear's cutoff is kept. Private downloads are never written; private windows list their own, and they are forgotten when the last private window closes.

## Fixture coverage

The C++ bridge smoke test serves local HTTP responses for a small file, streamed files, missing content length, attachment and link suggested filenames, duplicate names, a 404, cancellation, closing the source tab, and shutdown. It uses a build-directory profile and Downloads directory and refuses to clear a root inside the user's Downloads folder. `examples/ladybird_smoke.rs` exercises the Rust FFI callback, sanitized destination and cancellation using a second local fixture and an isolated profile.

For manual graphical checks, set `ELARIS_DOWNLOAD_DIR` to a disposable absolute directory before launching Elaris. This keeps verification downloads out of the user's actual Downloads folder.
