# Multi-window browser state

Each native browser window is a separate Elaris UI `AppState` with its own `Browser`, tabs, active tab,
sidebar, focus, menus and popovers. Runtime window keys and tab IDs are unique for the process.
Ladybird remains process-wide: windows send commands through cloned handles to the one engine
thread, and engine updates are routed by tab ID. Closing a tab removes its ID from the live set so
late notifications are discarded.

## Profiles and Spaces

**Set Profile** in the sidebar's menu, the toolbar's profile button and **Switch** in
Settings give the current Space that profile, exactly as choosing it in **Edit Space**
does. The Space keeps its name and color, and other Spaces keep their profiles, so several
can share one. Settings can open a new window instead. A private or mini window always
opens a separate ordinary window.

Over the sidebar, the Back and Forward mouse buttons switch to the previous and next
Space. They stop at either end. Over a web page, they navigate that page's history.

A Space sets the default profile for new tabs. Right-click its indicator, choose a profile
in **Edit Space**, and save to reopen its pinned and regular tabs in that profile.
Tabs already in the selected profile, and tabs in a named container, stay open as they
are. Other tabs keep their addresses, pins, folders and positions, but start with the
selected profile's cookies and storage and a fresh Back and Forward history. If a page asks
to stay, the entire change is cancelled.

A named container follows its opener, including into a new tab, a popup, Peek or a mini
window. **Open in Container** opens a separate copy of the address in the selected
session of the source profile. The New Tab menu can also select a different profile for one
tab; one for the default profile opens on an extension's New Tab page, when it has one, in
any Space. A New Tab opened before the engine first says whether an extension has such a page
opens on it once shown; if there is none then, one installed later leaves that tab alone. The
tab list marks tabs that differ from their Space, on the icon when only that
shows. History writes, popups, page downloads, searches for selected text and links opened in
another window or in split view follow the originating tab, even after a switch. Windows using
the same profile share its settings, site permissions and download records. The splits of a
Space keep to the **Maximum panes** of its profile, whichever Space is on screen.

Favourites belong to a profile, and Spaces with that profile share them. When no Space has
it, they stay saved but hidden, and return once a Space takes the profile again, even after
a restart. Until then the profile cannot be deleted. Deleting the last Space that shows a
favourite is refused. With **Separate favourites by space**
on, each favourite shows only in its own Space. A favourite without one goes to the last
Space used for its profile, and so does one whose Space takes another profile. Deleting a
Space hands its favourites to the Space that takes its tabs if the profiles match. Turning
the setting off shares every favourite again and remembers where each was. A favourite
moved to another window is kept in the Space on screen there.

Only tabs in the Default profile’s ordinary container can manage installed extensions,
even in a Space that mixes profiles. Installing an extension also requires a connected engine.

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

A saved window that a launch leaves closed still counts as using its profiles. Deleting
one of those profiles is refused with an offer to restore its closed windows.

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

Favourites and pinned tabs come back whichever way **When Elaris opens** is set. With **Open a
blank window**, the first saved window opens with only those tabs, and each other window that has
any does the same. **Open pinned pages on launch** decides whether they open on their pinned page
or on the page they were last on.

## Mini windows

A mini window is an `AppState` flagged `mini`: one page under a slim header (its address and
reload) with no sidebar or omnibox. **Open in Elaris** in the page's context menu moves it to a
full window. Extensions can move tabs into or out of it. It is never part of the saved session or
window count, and closes with its last page, though not while that page is still moving to another
window.

- **Links from other apps.** Every window installs Elaris UI's `on_open_url` hook. A plain `http` or
  `https` link opens a mini window; anything else is dropped. Elaris UI delivers the link on macOS
  (the get-URL Apple event). On Linux a link launches a new process, which opens its
  page in a full window as before.
- **Links from a page.** Cmd+Option-click on macOS, Ctrl+Alt-click on Linux, or **Open Link in Mini
  Window** opens a link in a mini window of the page's own profile and privacy mode. It loads the
  navigation the page prepared, so the referrer and origin are kept. Headless tooling and windows
  that cannot create a matching mini window open it as a tab in the page's space and profile.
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
- For the relaunch checks below, set Settings → General → **When Elaris opens** to **Restore
  previous session** (the default).
- Close the final window while it still has tabs, then quit and launch again: that window's tabs
  should restore. On macOS also activate Elaris from the Dock, open a new window with a page, then
  quit with Cmd+Q: only the new window should restore.
- Close a final window that has no tabs, or only the automatic blank tab, then quit and launch
  again: it restores nothing new and keeps any earlier last-closed window.
- Quit with multiple windows open and launch again to verify each window and its active tab restore.
- Pin a tab in each of two windows, choose **Open a blank window**, then quit and launch again: both
  windows should open with only their pinned tabs.
