# Downloads

Open **Downloads** to see progress and manage saved files. Spaces that share
history also share a downloads list and folder setting. The list follows the
Space on screen. A download from a different list shows its name only while
its page is visible. Private windows have their own list. Closing the last
window in a private session clears its list and keeps your files.

To choose a filename and folder each time, turn on **Settings → General → Downloads →
Ask where to save each file**. The native Save dialog starts with
the suggested filename in the configured downloads folder, including in private windows.
This applies to page downloads, the PDF viewer’s **Save** button and **Retry**.
Each window shows one Save dialog at a time. If you move a tab to another window,
any requests still waiting for a dialog follow the tab.
Cancelling creates no file and leaves a failed or cancelled entry available to retry.
Picking a different folder for one file keeps the **Downloads folder** setting unchanged.
**Save Link As…** and **Save Image As…** still ask once. If the chosen filename is
already taken when the download finishes, Elaris saves a numbered copy and keeps
the existing file, even if the system dialog offered to replace it.

The transfer uses the initiating tab's container. **Retry** uses the same
container, even if the tab moved to a different Space. If you erased the container,
Elaris refuses the retry. Files already on disk stay in place.

Elaris uses the pinned Ladybird `LibWebView::FileDownloader` for page initiated and direct HTTP(S) downloads. The bridge does not implement HTTP, write response bodies, or maintain a second transfer engine.

## Ladybird integration

The vendored Ladybird revision is pinned by the `vendor/ladybird` submodule. Its `WebContentPage` reports a download URL, response suggested filename, optional content length, and any response bytes already received. `Application` routes the request to `FileDownloader`, which owns the network transfer, progress, temporary `.download` file, final rename, collision protection, cancellation, and transfer errors. The Qt front end observes these downloads and supplies open, reveal, and cancel actions.

Elaris's C++ bridge observes `FileDownloader` and copies URL, filename, destination, status, byte counts, and errors into the C callback for the duration of that call. Rust copies those values into owned `Download` snapshots. The browser maps Ladybird's private numeric IDs to stable `DownloadId`s. Closing the source tab cancels any unanswered destination requests. Transfers that have already started keep running.

Automatic downloads use the folder for Spaces that share the initiating tab's history or the platform Downloads directory from `Core::StandardPaths`. Ladybird sanitizes suggested names and adds collision suffixes. While a Save dialog is open, the bridge holds the original response, so choosing a path does not issue another request. `ELARIS_DOWNLOAD_DIR` can set an absolute destination for an Elaris process, and the low-level Rust bridge also has a per-instance directory override for isolated fixtures.

## Rust API and UI

`elaris_core::downloads` owns transfer records, progress updates and the active-first ordering shared by the panel, shelf and keyboard navigation. Each window observes the revision for its browsing mode. An unchanged poll compares a pair of values without walking or cloning the history. Direct starts, cancel, open, and reveal are queued to the engine thread; Ladybird transfers and filesystem activity stay off Elaris UI's UI thread. Ladybird throttles transfer notifications, which also limits progress redraws.

The compact Downloads and appearance icon buttons share the sidebar footer, aligned with the page container's bottom inset. An active-count badge appears when transfers start. The Downloads popover lists current-process downloads, showing a determinate bar when the response length is known and an animated indeterminate bar otherwise, alongside transferred bytes. It can cancel active transfers, open completed files with the OS default handler, or reveal the file in Finder/the Linux file manager. The app does not execute downloaded files. Downloads the server lets resume (byte ranges with a strong `ETag` or `Last-Modified`) can be paused and resumed. At shutdown the bridge pauses them and cancels the rest; Ladybird restores the paused ones next launch, and Elaris lists them paused for the user to resume or cancel. A lost connection shows "retrying" while Ladybird tries again by itself. In ordinary windows, failed or cancelled downloads offer **Retry**, which starts the address again in place of the old record. Finished entries can be removed from either list; their files stay. **Retry** and **Save Image As…** are not offered in private windows because those actions currently start in the ordinary engine session.

Ladybird keeps resumable unfinished downloads. Elaris saves up to 200 completed,
failed, or cancelled transfers per profile in `downloads.json`, newest first.
Each record has a `DownloadId` that survives unloading and reopening a profile in
the same process. Records from an earlier run receive fresh IDs.

When the engine restarts, a resumed transfer reclaims its failed row. Once the
session reports what it restored, Elaris drops the addresses and paths of transfers
that stayed failed. Erasing a Space's entire profile drops this information and
pending reports immediately. Later reports for that profile are ignored.

If Elaris cannot read the file, it lists new downloads for that run only. The
unreadable file stays in place until you clear all download history. Clearing a
readable file also works before the list appears. A failed write leaves the list
intact and reports the failure. For older records timed to whole seconds, a
time-limited clear keeps entries in the cutoff second. Private records stay in memory.

## Fixture coverage

The C++ bridge smoke test covers streamed files, missing content length, attachment and link suggested filenames, duplicate names, a 404, cancellation, closing the source tab, and shutdown. It also answers Save prompts for an HTTP link and a PDF blob and compares the saved bytes. It uses a build-directory profile and Downloads directory and refuses to clear a root inside the user's Downloads folder. The Rust two-profile fixture checks cancellation, a private save, rejected destinations and another profile downloading while a prompt is pending. `examples/ladybird_smoke.rs` exercises the Rust FFI callback, sanitized destination and cancellation using a second local fixture and an isolated profile.

For manual graphical checks, set `ELARIS_DOWNLOAD_DIR` to a disposable absolute directory before launching Elaris. This keeps verification downloads out of the user's actual Downloads folder.
