# Configuration

Most preferences are in Settings. A few advanced ones are set only in `config.toml`. The file's location is listed in
[the architecture notes](architecture.md#storage-and-privacy). Settings → Advanced has **Open File** and **Reveal** for `config.toml`, **Reload** to apply
most changes without restarting, and **Reset…** to restore every setting to its default after a confirmation.
Invalid entries are reported on the Settings
page and skipped; the rest of the file still applies.
See [profile migrations](profile-migrations.md) for how Elaris handles older or newer config files.

The window follows the system light or dark appearance. Adjust the accent colour, glass and transparency in Settings > Appearance.

In a window with several spaces, **Accent colour** changes only the space on screen, even when others
use the same profile. The window takes that colour whenever you return to the space, also after a
restart. A space you never coloured uses its profile's accent, which is what the setting changes in
a window with one space. **Reset…** also clears the colours of the profile's spaces in that window.

## Glass on macOS

In **Settings → Appearance → Window effects**, turn on Glass and choose **Frosted** for the
classic macOS blur or **Liquid** for Liquid Glass on the window and sidebar. The default
is Frosted. Turning Glass off makes the window background opaque. The address bar
and floating panels such as the omnibox and Downloads keep their own glass unless
Reduce Transparency is enabled. On macOS versions before 26, Liquid falls back to Frosted.

```toml
[appearance]
glass = true
glass_style = "frosted" # or "liquid"
```

## Linux desktop appearance

On Linux, the interface follows the desktop font family and accent colour when available, unless set explicitly.

New and reset profiles start with a **Solid** window. Right-click the sidebar and choose
**Customize → Frosted** to show the desktop through a tint. This uses the same Glass switch as
**Settings → Appearance → Window effects**. Existing profiles keep their saved choice.

The compositor controls the blur. If it offers no blur support or the system asks for reduced
transparency, Elaris uses a solid background. On Hyprland, Elaris also checks the desktop’s
blur switch at startup and when the window regains focus. Glass returns when blur is available
again. The tint keeps a minimum strength even at maximum transparency for compositors that
advertise blur without applying it.

## Spare renderer

**Open new tabs faster** in the default profile trades idle memory for faster new tabs.
The setting applies to the whole engine and is off by default. While profiles share Performance,
it can be changed from any of them, but only the default profile's ordinary tabs open faster.

```toml
[performance]
keep_spare_renderer = false
```

## Switching profiles

In **Settings → General → Profiles**, **Same window** gives the current space the selected
profile and reopens its pinned and regular tabs there, except those in a named container.
Other spaces do not change. The space's favourites stay with their profile and return when
a space uses it again. **Open a new window** always creates a fresh window. Turn on
**Close previous window** to request closing the original once the new one is ready. Pages
can still ask about unsaved work. These preferences belong to the profile you switch from.

```toml
[profiles]
switch = "same-window" # or "new-window"
close_previous_window = false
```

## Sharing settings across profiles

Profiles share the browser's controls: Appearance, Tabs & sidebar, Performance and Keyboard
shortcuts. Changing one of these in any profile changes it in all of them and in every open window,
so the sidebar stays on its side as you move between spaces. Sharing starts when you create a second
profile, from what the default profile uses then. The sidebar's width, and whether it is hidden, are
what new windows start with. Windows already open keep their own.

Under **Settings → General → Profiles → Share settings across profiles**, **Edit…** changes what is
shared, and can add Search. Groups that stay shared keep their values, and a newly chosen one starts
from the profile on screen. Leaving a group out, or turning the switch off, gives each profile back
the settings it had. Elaris keeps your choice, including sharing nothing. Private windows follow
shared settings but can't choose what is shared.

While Search is shared, a space that chose its own search engine keeps using it, including one only
its profile has. Spaces set to **Default** use the shared engine.

History, bookmarks, downloads, sign-ins, site data, containers, permissions, accent colours and a
space's own search engine are never shared. Neither are per-site exceptions, link rules, page zoom,
content blocking, Clear on quit, the sites Memory Saver keeps awake or how long before inactive tabs
are archived.

Shared values are kept in `shared-settings.toml` beside the default profile's `config.toml`, and
each profile's own values stay in its own `config.toml`. While a group is shared, editing it in a
profile's `config.toml` has no effect until sharing is turned off. Elaris reads
`shared-settings.toml` only at startup, and **Reset…** also resets the groups you share, in every
profile.

## Site containers

In **Settings → General → Profiles → Site containers**, choose **New Container**, enter
a name and pick a colour. In an ordinary window, right-click a tab or a link and choose
**Open in Container**. The address opens in a new tab. Your original tab and its form
stay in place. Files and addresses with sign-in details only open in the container they are
in. Choose **Default** to open a copy outside a named container. On a focused tab,
Shift+F10 opens the same menu; use the arrow keys and Enter to choose.
The New Tab menu also lists containers.

The name and colour appear at the end of the address field while the tab is active;
the tab itself looks like any other. A new tab opened
from a named tab inherits its container. Choosing a profile explicitly, with
**Open in Profile** or from the New Tab menu, starts in that profile’s default
container. Spaces organise tabs; moving one keeps its sign-in.
Changing a Space’s profile leaves tabs in a named container open with their own
profile and container. The tab archive cannot record a container, so these tabs are
never archived; reopen a closed one with Reopen Closed Tab.
Elaris never assigns a container based on the website.

Each container uses its own Ladybird session for cookies, website storage and cache.
Bookmarks, history, settings, site permission decisions and the downloads list belong
to the profile. System credentials and passkeys are shared across profiles. Containers
provide no network anonymity. Private windows cannot use named containers.

Close the container’s tabs in every window and finish its downloads before deleting
it in Settings. Saved windows can also keep it in use. Deletion erases the container’s
site data. Shared history and files you downloaded remain. **Clear browsing data**
includes every container of the selected profile. A page’s cache command targets
only its own session.

Extensions belong to the default profile’s default container. In a regular window,
open `elaris://extensions` and select an extension's details to **Allow in private
windows**. Access is off by default;
granting it lets that extension see or change private browsing activity in this profile.
Other profiles do not inherit the grant.

Session cookies are requested on startup for the sessions whose web tabs Elaris restores.
Clearing cookies on quit takes precedence over restoration.

## Elaris Shields

These settings belong to the current profile. Standard uses the selected lists;
`aggressive` adds two more without changing the switches. Exceptions are exact
hostnames, not URLs or wildcards. Temporary pauses and logs are never written.
See [Elaris Shields](content-blocking.md) for updates and migration.

```toml
[content_blocking]
enabled = true
aggressive = false
easylist = true
easyprivacy = true
cookie_notices = false
annoyances = false
german = false
french = false
spanish = false
disabled_sites = ["news.example"]
custom_filters = """
||ads.example^$script
news.example##.sponsor
"""
```

## Global Privacy Control

Global Privacy Control (GPC) asks websites not to sell or share your personal information.
It is on by default. In a regular window of the default profile, go to **Settings → Privacy
& security → Website privacy** and switch **Ask websites not to sell or share my personal
information** on or off. You can also set it in the default profile's `config.toml`:

```toml
[privacy]
global_privacy_control = true
```

Quit and reopen Elaris after changing the setting. All profiles and private windows share
the setting. When enabled, pages see `navigator.globalPrivacyControl` as `true`.
Ladybird sends `Sec-GPC: 1` on page navigations, page fetches, dedicated worker
script loads and fetches from dedicated workers. Requests from service workers
and separately hosted shared workers can omit the header. This includes page
requests forwarded by a service worker.

An existing `false` value stays off. If Elaris cannot read the configuration or the
GPC value is invalid at startup, it leaves the signal off. When off, Elaris omits the
header and pages see `false`. Removing the key or resetting settings in a regular
window of the default profile restores the default. A private reset preserves the
choice. The signal is independent of Elaris Shields and does not itself block trackers.

## Clear browsing data on quit

Under **Settings → Privacy & security → Clear on quit**, select the categories Elaris
should clear at the end of a normal quit. Nothing is selected by default. Each profile used
during the session has its own selection. Closing a window doesn't trigger cleanup, but a
profile whose windows were all closed earlier is still cleared on quit if you opted in.
Clearing cookies and site data signs you out. Clearing history or finished download records
does not remove bookmarks, open tabs, or downloaded files.
Force quit and power loss can interrupt cleanup. Elaris reports an unconfirmed cleanup in
Privacy settings the next time it starts.

```toml
[privacy]
clear_on_quit = ["history", "cache"]
```

The available categories are `history`, `site_data`, `cache` and `download_history`.

## Feedback button

The **Send feedback** button appears in the sidebar on every launch. Closing it hides it until
you relaunch Elaris. To remove it for good, turn off **Show the Send feedback button** in
**Settings → General**.

```toml
[appearance]
show_feedback_bar = false
```

## Downloads

In **Settings → General → Downloads**, **Download location** sets this profile’s folder.
**Ask where to save each file before downloading** is off by default. Turn it on to choose
a name and folder for each download. The dialog starts in the profile’s folder each time.

**Hide the Downloads button at startup** keeps the button hidden until the first download
of the session. You can still open the history with **Command+Shift+J** on macOS or
**Ctrl+J** on Linux.

```toml
[downloads]
directory = "default"
ask_where_to_save = false
hide_idle_button = true
```

## Separate favourites by space

Spaces with the same profile share their favourites. In **Settings → Tabs & sidebar → Pinned tabs**,
turn on **Separate favourites by space** to show each favourite only in its own space. It
applies to every profile and window. No favourite is lost either way, and turning it on
again puts each back in its space.

```toml
[pinned_tabs]
separate_favourites = true
```

## Page zoom

Set the default under **Settings → Site settings**. Zooming with the shortcut or zoom menu
remembers the level for the current HTTP(S) origin (scheme, host and port). The zoom level appears in the
top right of the page for two seconds. On pages with an override, it then appears in the
address bar. Click either percentage to adjust the zoom. **Reset Page Zoom** removes that site's override and returns
to the browser default. Pinch gestures don't save a zoom level.

Regular-window overrides are stored by origin in `[site_zoom]` in `config.toml`:

```toml
[site_zoom]
"https://example.com" = 120
```

Private windows start from the browser default and keep their own changes until the window closes.

## Pinned tabs in the sidebar

With vertical tabs, set **Settings → Tabs & sidebar → Pinned tabs** to **Grid** to show pinned
tabs as icons, up to four in a row. Folders and splits keep a full row, and the tabs in an open
folder show as icons under it. Hover an icon to see its page. The default is **List**.

```toml
[appearance]
pinned_tabs_grid = true
```

## Horizontal tabs

Choose **Horizontal** under **Settings → Tabs & sidebar → Browser layout** for tabs above
the address bar. **Compact** puts both on one row. The vertical layout remains the default.
Switching layouts keeps your tabs, favourites, pins and folders.

As the strip fills, tabs shorten their titles and then show just their icons.
The overflow menu appears only once the square icon buttons no longer fit.

A horizontal window starts on **New Tab** when it has no page to show. New tabs open
at the right end of the strip regardless of the vertical sidebar's New Tab button
position. `mod+t` opens a tab immediately and focuses the address field. `mod+w`
closes the active tab even when the address field has focus.

Closing the last tab closes the window. To keep the window open on a new tab instead, set
**When closing the last tab** to **Open a new tab** (`close_window_with_last_tab = false`).
Tabs in other Spaces count, so the window stays open while any remain.

```toml
[appearance]
tab_layout = "horizontal"
compact_tabs = false
show_tab_strip_when_empty = true
horizontal_address_bar_full_width = true
horizontal_full_pinned_tabs = false
bookmarks_bar = false
horizontal_connected_tabs = false
close_window_with_last_tab = true

[horizontal_toolbar]
start = ["back", "forward", "reload"]
end = ["downloads", "extensions", "profile", "menu"]
```

With horizontal tabs, right-click empty space on the tab strip or toolbar and choose
**Show Bookmarks Bar**, or press `mod+alt+shift+b`. The `bookmarks_bar` setting
remembers your choice. Vertical tabs keep their existing bookmarks menu.

Choose **Connected** under **Tab style** (`horizontal_connected_tabs`) to curve the
active tab into the toolbar in Horizontal and Dynamic layouts. This uses edge-to-edge
pages without changing the saved page style. Compact uses one row,
so it keeps the flat tabs. Set `horizontal_full_pinned_tabs` to show titles on pinned tabs. If the strip hides when
empty, `horizontal_address_bar_full_width` controls whether the idle address bar fills
the available space. The horizontal toolbar keeps its own button order on either side
of the address bar. `extensions` groups all pinned actions, including address-bar pins,
beside the puzzle button. Open it to run or pin an extension, view its details, or
choose **Manage Extensions**. Switching back to vertical tabs restores address-bar pins
to their saved location.

## Toolbar buttons

Right-click the sidebar and choose **Customize Toolbar…**. The page turns into a
palette of buttons: drag one onto the toolbar to add it, drag a placed one to move it, and drag it
back to the palette to hide it. **Reset** brings back the defaults.

The toolbar has two areas: `start` is the row atop the sidebar and `end` is the row below the
tabs. Both are saved in `[toolbar]`:

```toml
[toolbar]
start = ["sidebar", "spacer", "back", "forward", "reload"]
end = ["downloads", "bookmarks", "spacer", "settings"]
```

The buttons are `sidebar`, `back`, `forward`, `reload`, `new_tab`, `downloads`, `bookmarks`,
`history`, `spaces`, `extensions` and `settings`, each listed once, plus `spacer`, which can repeat. Spacers split a sidebar
row into groups: the first group keeps to the row's start, the last to its end, and the spacers
share the room left over. Two spacers put the buttons between them in the center. Two spacers side
by side merge into one. A row takes buttons and spacers while it has room for them, and the sidebar
is never narrower than its rows need.

On Linux, a `start` row with no buttons gives its space to the sidebar's content. On macOS the row
stays, since it holds the window controls.

An area left out of the file keeps its default buttons, except those the other area lists. A button
listed in both areas stays in `start`.

`extensions` stands for one button per pinned extension, in pin order, and shows nothing while
none is pinned. Pin an extension with **Pin to toolbar** on the Extensions page; the first pin adds
the button to the `end` area. To put an extension beside the copy link button instead, right-click
it in Site Control Center and choose **Pin to Address Bar**. Choose **Unpin from Address Bar**
to remove it. Address bar pins have `location = "address-bar"` in the same list.
A pinned extension's button runs the extension on the active website tab, and
opens the Extensions page where that website has no button for it. On Elaris pages the icon is
dimmed and inactive. Buttons are matched to pins by extension ID, so one drawn before another window
removed its pin does nothing. Pins are kept in `[extensions]` of
the default profile, whichever profile's space you pin from, and drop out when the extension is
removed:

```toml
[extensions]
pinned = [{ id = "uBlock0@raymondhill.net", name = "uBlock Origin" }]
```

A hidden sidebar always keeps its toggle atop the window. The toolbar it leaves there has the
sidebar layout's `start` buttons and the horizontal layout's `end` buttons. A mini window shows only
the page's address and reload.

## Custom search engines

Settings → Search adds and removes search engines. Each one is saved as a table under
`[search.engines]`, which you can also write by hand. Select an engine in Settings, the omnibox's
search engine menu, or `[search].engine`:

```toml
[search]
engine = "kagi"

[search.engines.kagi]
name = "Kagi"
url = "https://kagi.com/search?q=%s"
keyword = "k"

[search.engines.docs]
url = "https://docs.rs/releases/search?query=%s"
```

| Key | Required | Meaning |
|---|---|---|
| table key (`kagi`) | Yes | What `[search].engine` refers to. Letters, digits, `-` and `_`. It cannot reuse a built-in key: `duckduckgo`, `google`, `bing` or `brave`. |
| `url` | Yes | An `http` or `https` URL containing `%s`. Each `%s` becomes the URL-encoded query. |
| `name` | No | The name shown in menus. Defaults to the table key. |
| `keyword` | No | What to type before a space in the address bar to search with this engine. See [Search keywords](#search-keywords). |

Custom engines follow the built-in ones in menus, in the order they appear in the file. They show a
generic search glyph instead of a brand mark.

## Search suggestions

**Settings → Search → Search suggestions** adds up to five suggestions from the search engine below
the address bar's other results. It is off by default:

```toml
[search]
suggestions = true
```

When it is on, what you type is sent to the engine the address bar searches with, before you press
Enter, once you pause for a moment. The engine can also see your IP address. Elaris sends and stores
no cookies with these requests and doesn't cache the answers.

Nothing is sent:

- from a private window
- for text that looks like a web address, or that has a `/`, `\`, `@` or a colon inside a word, as
  addresses, file paths and account names do
- for text over 100 characters
- while you search only bookmarks or commands
- for a custom search engine

Each profile has its own switch, shared with the rest of Search when you share those settings. A tab
follows its own profile, even in a space of another one.

The start of an address, such as `git` in `github.com`, looks like a search until you type the dot,
so it can be sent. Enter still does what it did before; a suggestion is used only when you pick it.

Suggestions need a build with Ladybird. Without it the setting has no effect.

## Search keywords

Type an engine's keyword and a space in the address bar to search with that engine once: `k rust`
searches Kagi in the example above. The address bar shows the engine's name in place of the keyword.
Pasting the keyword and space, or committing them from an input method, works too. Deleting text
up to a space doesn't. Escape, Tab, or Backspace at the start of the query turns it back into
ordinary text.

The built-in engines start with `@g` (Google), `@b` (Bing), `@ddg` (DuckDuckGo) and `@br` (Brave).
Settings → Search changes any engine's keyword. Custom engines save theirs in their own table, and
built-in ones in `[search.keywords]`, where an empty string turns a keyword off:

```toml
[search.keywords]
google = "goo"
bing = ""
```

A keyword cannot contain spaces or `/`, or start with `>`. Capital letters make no difference. No two
engines can share one: in a hand-edited file the first is kept, custom engines before built-in ones,
and Settings reports the other. In this file, a keyword you set also takes over the same built-in
default. Settings refuses one a built-in engine still has, so clear that engine's keyword first.

## Linux page rendering

On Wayland, Elaris normally presents each page in a separate compositor layer. To draw pages through
Rune's GPU path instead, turn on **Draw pages in Rune** in Settings → Advanced, or set:

```toml
[linux]
rune_compositor = true
```

Elaris shows frames through the CPU instead, with no GPU sharing, when no Wayland compositor
answers. With the proprietary NVIDIA driver installed, it also does so unless it finds which GPU the
desktop runs on, and that GPU either uses another driver, as on many hybrid laptops, or can render
into one of the explicit tiled buffer layouts the desktop accepts.

Pages are drawn in this order: the compositor layer, then Rune's GPU path, then the CPU. Elaris
falls back to the CPU when Vulkan does not start, the Compositor cannot share a GPU buffer, or Rune
cannot import one. It then shows a notice over the page, which you can close; it returns the next
time Elaris opens while the GPU is still unavailable.

The setting takes effect immediately. Rune still imports Ladybird's dmabuf frames, so this can
help with Wayland layer presentation issues; it does not disable GPU sharing.

## Keyboard shortcuts

Type `>` first in the address bar to list every action below, searchable by name, with its current
key beside it. Up and Down move, Enter runs, and
Escape, Tab, or Backspace on an empty search leave it.

Settings → Keyboard shortcuts lists every action with its keys. Click the keys, then press the new
chord: Backspace removes the action's keys, Escape or a click elsewhere cancels, and the reset button
restores the default. A chord that another action had moves to the one you're recording, and
Settings says which action lost it. While Settings is listening, the macOS menu bar's shortcut keys
pause, so a chord reaches the recorder instead of running its menu item.

Settings saves the result to `[keybindings]` and replaces that table, so comments inside it are not
kept. `[keybindings]` replaces the keys of any action listed below. Actions not listed keep their
defaults.

```toml
[keybindings]
new_tab = "mod+k"                          # one chord
toggle_sidebar = ["mod+shift+s", "mod+e"]  # several; menus show the first
copy_address = ""                          # no keys at all
```

A chord is `mod`, then optionally `shift` and `alt`, then one key, joined with `+`. `mod` is the
platform's shortcut modifier: Command on macOS and Control on Linux, so one file works on both.
`alt` (or `option`) is Option on macOS. Write the key unshifted, `[` rather than `{`, and the `+`
key as `plus`. Modifier names are case-insensitive. Chords that use `cmd` or `ctrl` are rejected,
so their meaning on another platform is never a surprise.

Overrides win: a chord you assign is removed from whichever action had it by default. These are
reported in Settings and skipped:

- an unknown action name;
- two actions claiming the same chord (the first in alphabetical order keeps it);
- a chord reserved for editing or the application: `mod` with `z`, `shift+z`, `x`, `c`, `v`, `a`
  or `q`, and on macOS `h` and `m`.

Control+Page Up and Control+Page Down are fixed shortcuts. They switch immediately to the
previous or next tab in the current space, wrapping at either end. Control+Tab previews
recently used tabs instead.

Escape and Control-Tab remain contextual. Use `mod+k` to search commands by name, including
ones without a default shortcut. Numbered shortcuts follow the current order of tabs and spaces.
With a tab open, press `mod+p`, enter a web address or search, and press Enter to preview it
in Peek. Escape closes the preview without replacing the original tab.

| Action | Default |
|---|---|
| `duplicate_tab` | `mod+alt+d` |
| `toggle_mute` | `mod+shift+m` |
| `toggle_favourite` | `mod+shift+b` |
| `close_other_tabs` | Unassigned |
| `clear_inactive_tabs` | Unassigned |
| `new_folder` | `mod+shift+e` |
| `folder_with_tab` | `mod+alt+shift+e` |
| `remove_from_folder` | Unassigned |
| `select_tab_1` | `mod+1` |
| `select_tab_2` | `mod+2` |
| `select_tab_3` | `mod+3` |
| `select_tab_4` | `mod+4` |
| `select_tab_5` | `mod+5` |
| `select_tab_6` | `mod+6` |
| `select_tab_7` | `mod+7` |
| `select_tab_8` | `mod+8` |
| `new_space` | `mod+alt+n` |
| `previous_space` | `mod+alt+,` |
| `next_space` | `mod+alt+.` |
| `edit_space` | `mod+alt+shift+n` |
| `move_tab_previous_space` | `mod+alt+shift+,` |
| `move_tab_next_space` | `mod+alt+shift+.` |
| `move_space_left` | Unassigned |
| `move_space_right` | Unassigned |
| `select_space_1` | `mod+alt+1` |
| `select_space_2` | `mod+alt+2` |
| `select_space_3` | `mod+alt+3` |
| `select_space_4` | `mod+alt+4` |
| `select_space_5` | `mod+alt+5` |
| `select_space_6` | `mod+alt+6` |
| `select_space_7` | `mod+alt+7` |
| `select_space_8` | `mod+alt+8` |
| `select_space_9` | `mod+alt+9` |
| `open_peek` | `mod+p` |
| `peek_to_tab` | `mod+alt+p` |
| `peek_to_split` | `mod+alt+shift+p` |
| `close_peek` | `mod+alt+w` |
| `exit_split` | `mod+alt+\` |
| `remove_pane` | `mod+alt+shift+\` |
| `command_palette` | `mod+k` |
| `open_extensions` | `mod+shift+u` |
| `customize_toolbar` | Unassigned |
| `customize_appearance` | Unassigned |
| `open_clear_data` | Unassigned |
| `new_profile` | Unassigned |
| `new_window` | `mod+n` |
| `new_private_window` | `mod+shift+n` |
| `new_tab` | `mod+t` (opens a tab immediately in horizontal layouts; toggles the new-tab omnibox in vertical layouts) |
| `reopen_closed_tab` | `mod+shift+t` |
| `open_file` | `mod+o` |
| `close_tab` | `mod+w` |
| `hibernate_tab` | `mod+alt+s` |
| `back_to_pinned_page` | `mod+shift+h` |
| `close_pinned_tab` | `mod+shift+w` |
| `toggle_pin` | `mod+shift+p` |
| `focus_address_bar` | `mod+l` |
| `copy_address` | `mod+shift+c` |
| `find` | `mod+f` |
| `find_next` | `mod+g` |
| `find_previous` | `mod+shift+g` |
| `reload` | `mod+r` |
| `reload_bypassing_cache` | `mod+shift+r` |
| `view_source` | `mod+alt+u` |
| `back` | `mod+[` |
| `forward` | `mod+]` |
| `zoom_in` | `mod+=`, `mod+shift+=` |
| `zoom_out` | `mod+-` |
| `reset_zoom` | `mod+0` |
| `previous_tab` | `mod+shift+[` |
| `next_tab` | `mod+shift+]` |
| `select_last_tab` | `mod+9` |
| `toggle_sidebar` | `mod+s` |
| `open_history` | `mod+y` on macOS, `mod+h` on Linux |
| `open_downloads` | `mod+shift+j` on macOS, `mod+j` on Linux |
| `open_settings` | `mod+,` |
| `open_shortcut_cheatsheet` | `mod+shift+/` |
| `open_performance_inspector` | `mod+shift+i` |
| `bookmark_page` | `mod+d` |
| `bookmark_all_tabs` | `mod+shift+d` |
| `open_bookmarks` | `mod+alt+b` |
| `toggle_bookmarks_bar` | `mod+alt+shift+b` |
| `search_bookmarks` | `mod+shift+o` |
| `open_task_manager` | none |
| `add_split_pane` | `mod+\` |
| `add_split_pane_below` | `mod+shift+\` |
| `focus_next_pane` | `mod+alt+]` |
| `focus_previous_pane` | `mod+alt+[` |
| `move_pane_right` | `mod+alt+shift+]` |
| `move_pane_left` | `mod+alt+shift+[` |

Menus and the shortcut hints in Elaris's own menus follow the keymap after Reload config.toml. Each
profile has its own `[keybindings]` unless they are [shared](#sharing-settings-across-profiles), and
the profile shown in the focused window decides which apply.

## Editing bookmarks

New page bookmarks go into **Bookmarks Bar**. Only its immediate links and folders
appear on the horizontal row. **All Bookmarks** on the right also lists items from
**Other Bookmarks**, where imports stay grouped under **Imported from [browser]**.

Use the grid button on the left to manage bookmarks. Right-click a link or folder
in the manager and choose **Move to Bookmarks Bar** to put it on the row. To take
it off without deleting it, right-click it on the row and choose **Move to Other
Bookmarks**. Use **Edit…** to choose a different folder.

Open the Bookmarks page and right-click a blank area for **Edit bookmarks.toml** and
**Reload bookmarks.toml**. Save in your editor, then reload to apply the changes in every
window. Restarting Elaris also reads the file.

`bookmarks.toml` lives beside `config.toml`. On upgrade, Elaris creates it from the old
`bookmarks.json` if the TOML file does not already exist. The original JSON stays in the
data folder as a backup. If it is invalid, Elaris starts a new bookmarks file and
shows a warning without modifying the JSON.

```toml
version = 1

[[bar]]
title = "Elaris"
url = "https://elarisbrowser.com/"

[[other]]
title = "Work"

[[other.children]]
title = "Rust documentation"
url = "https://doc.rust-lang.org/"
```

`[[bar]]` entries go in the Bookmarks Bar and `[[other]]` entries go in Other Bookmarks.
An entry without a URL is a folder. Keep its children directly after it and add another
`.children` for each level below it. The order in the file is the order in Elaris. IDs
are not required; Elaris may add optional timestamps and cached icons.

If reload reports an error, the current bookmarks stay in place and the file is left
untouched. If the file already changed on disk, reload before making browser edits.
If an external save lands during the browser's save, Elaris keeps the displaced file in
a private `bookmarks-recovery-*` folder beside `bookmarks.toml` and shows its location.
Use an editor that saves by replacing the file, or close Elaris before running a script
that writes directly into it. If the filesystem cannot safely swap files, Elaris refuses
the save.
After a successful browser edit, Elaris rewrites the file in its standard format, so
custom comments and spacing are not retained.
