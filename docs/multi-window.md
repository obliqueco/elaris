# Multi-window browser state

Each native browser window is a separate Elaris UI `AppState` with its own `Browser`, tabs, active tab,
sidebar, focus, menus and popovers. Runtime window keys and tab IDs are unique for the process.
Ladybird remains process-wide: windows send commands through cloned handles to the one engine
thread, and engine updates are routed by tab ID. Closing a tab removes its ID from the live set so
late notifications are discarded.

## Spaces and windows

All regular windows share the [Space catalog](profiles-spaces-containers-plan.md).
A window keeps its own tabs, folders, splits, and selection. Switching Spaces
selects which settings, bookmarks, and history the window shows. Each tab keeps
its own container and unsaved work.

[Start in](configuration.md#starting-space) selects the Space for the first window
at startup and for new regular windows. The catalog stores its ID. Deletion clears
that choice across windows. Opening a link in its own window keeps the source tab's
container. **Open in New Window** on a Space opens that Space directly.

Over the sidebar, the Back and Forward mouse buttons switch to the previous and next
Space. They stop at either end. Over a web page, they navigate that page's history.

See [Spaces and containers](browsing-contexts.md) for the difference between
opening a copy, moving a live tab, and reloading it in a different container.

**Move to Space** and its shortcuts move a tab to the end of its section in the
destination Space. The tab keeps its live page and container. Moving any tab of a
split moves the entire split with its layout. When the picked tab, or one it is split with, is among the selected
tabs, the rest of the selection moves too. Otherwise the selection stays. Favourites stay. A
split with more panes than that Space allows stays where it is, along with anything selected
with it, and a message says why.

History writes, page downloads, popups, searches for selected text, and links
opened in split view follow the originating tab. A Space keeps its own **Maximum
panes** limit even when another Space is visible. An extension's New Tab page
applies only to eligible tabs with the original container. A pending engine check
can supply that page later. Installing an extension leaves existing tabs alone.

Spaces that share history show the same favourites by default. If no Space can
show a favourite, it stays saved but hidden until a suitable Space exists again.
Deleting the last Space that can show a favourite asks whether to move or remove it.

With **Separate favourites by space** on, each favourite appears only in its own
Space. If that Space disappears or switches to separate data, Elaris chooses
another Space with the same history. Turning the setting off preserves the
assignments. A favourite moved to another window stays in the Space shown there.

## Startup and restore

The Default profile stores the application's collection of ordinary window snapshots.
Version 7 records each Space's profile, each tab's owner and the Space each favourite is
kept in. Windows with named containers use version 8 and record a profile and container
for every tab, including favourites and ordinary tabs. Missing entries, invalid IDs and
profile mismatches invalidate the snapshot. A missing container leaves its tabs out
and preserves the original file. Windows through version 7 use their original container.
Snapshots from before version 7 inherit their
saved profile, or Default if none was recorded. If a profile cannot open, its tabs are
skipped, never reopened as Default. Remaining Spaces that lost their profile use Default
for new tabs. The original session file is held against writes to preserve recovery data.
An older file holding a window of another profile or container is held the same way.

A window left closed at launch still counts as a user of its saved containers.
It can [prevent erasure](browsing-contexts.md#delete-a-space) even when no live
tab needs those containers.

Launching the same link again can replace its untouched launch window. Initial redirects
count as part of that launch. A later address change keeps the window even if the page
replaced its only history entry.

Existing single-window session files load as one-window collections. Closing one of several windows removes that
window from the collection. Closing the final window, on every platform, keeps its last snapshot and
leaves the collection marked for restoration, so quitting afterwards restores that window on the
next launch. That "last closed" snapshot is dropped once a later window saves a snapshot with tabs;
a later window that never saves tabs, one holding only an automatic New Tab, and a
final window that closes without tabs do not evict it.
Older snapshots explicitly marked not to restore stay closed.
Dock activation creates a fresh window in the still-running process, with the final window's
Favourites and pinned tabs beside New Tab. A full window opened from a mini window that outlived
the final window brings them back too. Launching with a URL opens one window, with the first saved
window's Favourites and pinned tabs and the requested page in front; the other saved windows stay
in the collection for the next launch. Quitting with windows open
marks the collection for normal startup restoration. Private and mini windows never count toward
"several": closing the last normal window takes the final-window path even while a private window
stays open (see [Private browsing](private-browsing.md)).

Favourites and pinned tabs come back with either **On startup** option. With **Open a
blank window**, the first saved window opens with only those tabs, and each other window that has
any does the same. **Reopen the pinned page at startup** decides whether they open on their pinned page
or on the page they were last on.

## Mini windows

A mini window is an `AppState` flagged `mini`: one page under a slim header (its address and
reload) with no sidebar or omnibox. **Open in Elaris** in the page's context menu moves it to a
full window. Extensions can move tabs into or out of it. It is never part of the saved session or
window count, and closes with its last page, though not while that page is still moving to another
window.

- **Links from other apps.** Every window installs Elaris UI's `on_open_url` hook. A plain `http` or
  `https` link routes to a matching Space rule when configured, or otherwise opens a mini window.
  The hook ignores other inputs. Elaris UI delivers the link on macOS (the get-URL Apple event) and on
  Linux through `single_instance`, scoped to the data and profile directories so a second launch
  forwards its links to the running process instead of starting another browser window. On Linux,
  a domain, search, absolute path or `file://` address passed on the command line opens in a tab
  using the same address-bar rules as a fresh launch. If only mini or private windows remain,
  Elaris opens a regular window for command-line tabs and links routed to a Space. Unmatched
  web links still open in a mini window.
- **Links from a page.** Cmd+Option-click on macOS, Ctrl+Alt-click on Linux, or **Open Link in Mini
  Window** opens a link in a mini window with the page's container and privacy mode. It loads the
  navigation the page prepared, so the referrer and origin are kept. Headless tooling and windows
  that cannot create a matching mini window open it as a tab in the page's Space with its container.
- **Popups.** `window.open` popups no longer become tabs. The opener's browser reports the pending
  popup, the app opens a mini window, and that window adopts the popup's view once its engine
  connection is up, so `window.opener` keeps working. Private windows open private popups.
  Headless tooling and windows that cannot create a matching mini window keep the popup
  as a tab in its opener's context.
- **Sizes.** `MINI_WINDOW_SIZE` and `MINI_WINDOW_MIN_SIZE` in `ui/theme.rs`.

## Manual desktop checks

- Run the bundled app, make it the default browser, and open a link from another app. It should
  open in a mini window; closing it leaves the other windows and session untouched.
- Open a page that calls `window.open` (an OAuth button). The popup should appear in a mini
  window and close itself when the page calls `window.close()`.

- Use Cmd+N on macOS or Ctrl+N on Linux to open two windows; navigate each to a different site.
- Switch tabs, reorder tabs, use Back/Forward and reload in both windows, and verify the other
  window stays on its own page.
- Open the site controls popover and native File menu in each window; close one window and repeat
  in the remaining window.
- For the relaunch checks below, set Settings → General → **On startup** to **Restore
  previous session** (the default).
- Close the final window while it still has tabs, then quit and launch again: that window's tabs
  should restore. On macOS also activate Elaris from the Dock, open a new window with a page, then
  quit with Cmd+Q: only the new window should restore.
- Close a final window that has no tabs, or only the automatic blank tab, then quit and launch
  again: it restores nothing new and keeps any earlier last-closed window.
- Quit with multiple windows open and launch again to verify each window and its active tab restore.
- Pin a tab in each of two windows, choose **Open a blank window**, then quit and launch again: both
  windows should open with only their pinned tabs.
