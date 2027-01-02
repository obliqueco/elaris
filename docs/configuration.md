# Configuration

Most preferences are in Settings. A few advanced ones are set only in `config.toml`.
In **Settings → Advanced**, choose **Open File** to edit it or **Open Folder** to see
[where it’s stored](architecture.md#storage-and-privacy). **Reload** applies most changes
without restarting. Settings reports invalid entries and skips them. The rest of the file still applies.
**Reset…** asks for confirmation before restoring default settings and shortcuts. It keeps
site permissions, custom search engines and custom filters.
See [profile migrations](profile-migrations.md) for how Elaris handles older or newer config files.

The window follows the system light or dark appearance by default. Adjust Space colours, glass and transparency in Settings → Appearance.

## Space themes

Right-click empty space in the sidebar or horizontal tab bar and choose **Customize…**.
You can also assign a shortcut to **Customize appearance** in Settings → Keyboard shortcuts.
Drag a dot to reveal the colour wheel. Use **−** and **+** for one to three colours, pick a
swatch or roll the die. The sun, half-circle and moon choose light, system or dark for
the browser, not websites. Click outside to keep the mix or press Escape to undo this edit.
Each Space remembers its mix after a restart, even when Spaces share settings.

The wave controls how strong and how opaque the tint is. At zero the desktop shows clearly
through the window. Moving right adds colour and covers more of the desktop and, on macOS,
blends in more frosted material. On Linux the compositor sets the blur radius. The round dial
controls noise only. Menus, panels and Settings keep at least half of the first colour's full tint.

While a Space has a mix, **Settings → Appearance → Window effects** edits that Space alone.
**Transparency** there is the wave in reverse: 30% transparency is 70% tint. Turning **Glass**
off makes the Space's background solid, and moving the wave turns it back on. Right-click the
colour field to remove it and restore the previous accent and effects.

**Settings → Appearance → Space colours → Customize…** opens the same mixer. Without a mix,
a Space uses its profile’s accent unless it has an accent saved in an older version.
Choose **Remove Accent** to return that Space to the profile’s accent. **Reset…** clears
the colours of all Spaces in this window that share the current Space’s history.

A saved Space accent or a profile accent set in `config.toml` lightly tints menus, panels
and Settings. Grey (`"gray"`), the default accent and the desktop accent leave them neutral.
For blue controls with a light tint, set `accent = "tinted-blue"` under `[appearance]`.
On Linux, `"blue"` also adds the tint. Elsewhere, older versions used `"blue"` by default,
so it keeps those surfaces neutral.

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

## Interface size

In **Settings → Appearance → UI scale**, choose 75% to 125% in 5% steps.
This resizes tabs, menus, controls and internal pages immediately. Choose 100% to
return to the desktop scale. Website [page zoom](#page-zoom) stays independent.

```toml
[appearance]
ui_scale = 100
```

## Linux desktop appearance

On Linux, the interface follows the desktop font family and accent colour when available, unless set explicitly.

The default window is solid. Turn on **Settings → Appearance → Window effects →
Glass** to show the desktop through a tint. An existing choice stays in effect.

The compositor controls the blur. If it offers no blur support or the system asks for reduced
transparency, Elaris uses a solid background. On Hyprland, Elaris also checks the desktop’s
blur switch once a second, even when another window has focus. While the switch is off or
cannot be read, the window is solid and asks for no blur. Glass returns when blur is on again.

Without Increase Contrast, Glass has no minimum tint strength so the transparency slider reaches
clear blurred glass on every compositor; if text is hard to read over a bright or busy wallpaper,
lower transparency or turn Increase Contrast on. With Increase Contrast on, the tint keeps a
minimum strength even at maximum transparency, so text stays readable over any wallpaper. In dark
mode that minimum is stronger unless Hyprland confirms standard dynamic range blending, because
HDR and linear blending let more of a bright wallpaper through.

## Spare renderer

**Open new tabs faster** trades idle memory for faster new tabs with the original
container. The setting is off by default. You can change it in a regular window
that uses the original settings, or in any regular window while Performance is shared.

```toml
[performance]
keep_spare_renderer = false
```

## Starting Space

In **Settings → General → Spaces → Start in**, choose a Space for startup and new
regular windows. **Last used** keeps the active Space of a restored window. For a
new window it selects the last Space used among those sharing the current Space's
history. **On startup** still controls whether to restore tabs or open a blank window.

Elaris saves the choice with the Space list in the session file. Renaming or reordering
a Space keeps the choice. Deleting it in any window restores **Last used**.
See [upgrades](profile-migrations.md) for the former `[profiles].default` key.

## Share settings

Spaces that share history also share settings. When you turn on **Separate Profile**,
**Settings → General → Spaces → Share settings** lets you keep selected preferences
the same across all Spaces. Appearance, Tabs & sidebar, Performance, and Keyboard
shortcuts start shared. Open windows keep their sidebar width and visibility.

Choose **Edit…** to change the groups or add Search. A newly shared group takes the
current Space's settings. Groups already shared keep their values. Removing a group
restores the separate values. Private windows use shared settings but cannot change
which groups you share.

A Space with its own search engine keeps it even when Search is shared. Spaces set
to **Default** use the shared engine. Sharing preferences never combines containers,
history, bookmarks, downloads, site permissions, or website data. Space colours,
per-site exceptions, link rules, page zoom, Shields, **Clear data on quit**, Memory
Saver exceptions, and the archive interval also stay separate.

Elaris reads `shared-settings.toml` beside the original `config.toml` at startup.
Changes to a shared group in an individual `config.toml` take effect when you stop
sharing it. **Reset…** resets shared groups in all Spaces.

## Containers and website data

**Settings → Experimental → Containers** saves `containers = true` under
`[experimental]` for the current profile. It defaults to off. Turning it off
hides the controls without changing saved containers or extension access.

See [Spaces and containers](browsing-contexts.md) to choose what to share, open a
page in a different container, or delete a Space. On a focused tab, press Shift+F10
to open the tab menu. Use the arrow keys and Enter to choose an action.

**Clear browsing data** includes all containers that share the current Space's
history. A page's cache command affects only its own session. On startup, Elaris
requests session cookies for restored web tabs unless you cleared cookies on quit.

## Extensions and containers

To manage extensions, open `elaris://extensions` in a regular tab using the original
container. Open an extension's details to choose where it can run.

The first time you add an extension from a file or Firefox Add-ons, Elaris warns you
about the risks. **Continue** saves `install_warning_acknowledged = true` under
`[extensions]` in the original `config.toml` for all windows. You still review each
extension separately. **Cancel** discards the selection and leaves the warning on.

- With **Containers** enabled, **Works in** lists your containers. Enabled extensions always
  have access to the original container. Separate profiles start with access off.
  **Copy profile extensions** gives a new container the enabled extensions allowed in
  its profile’s ordinary session at creation. Turn it off to start empty. Later changes
  are independent. Spaces that share a container use the same switches.
- **Allow in private windows** lets the extension see or change activity in private
  windows opened from Spaces that share the original history. Other private sessions
  do not inherit this grant.

Each additional container runs its own copy while you have a page open there. It sees
only that container’s tabs, requests and cookies. Sign in to a password manager separately
in each copy. Optional permissions are separate too. The first new tab may show Elaris’s
own page until the copy starts.

Reload open pages after turning access on. Turning access off stops the copy immediately.
Reload to clear any changes it already made to open pages. Its data stays until you
remove the extension or erase the container. A closed container cleans up removed extensions
the next time it opens. Clearing site data clears IndexedDB but keeps extension local storage.

Copies cannot open private windows, close windows that contain other containers, use
bookmarks, history, recently closed tabs or DNS lookups, or change browser-wide
settings. Extensions loaded from a folder run only with the original container.

## Elaris Shields

Spaces that share history use the same Shields settings. Standard uses the selected lists.
`aggressive` adds two more without changing the switches. Exceptions are exact
hostnames, not URLs or wildcards. Temporary pauses and logs are never written.
See [Elaris Shields](content-blocking.md) for updates and migration.

`easylist` is the **Ads** switch. `ad_sources` chooses the lists it enables.
Omit `ad_sources` for the combined default below, use `["ublock", "brave"]`
for just those two sources, or `[]` for none. Turning Ads off preserves the
selection. Elaris reports unknown entries and uses the recognised ones. If
a nonempty list has no recognised entries, it keeps the combined default.
`easyprivacy` controls **Trackers** independently.

```toml
[content_blocking]
enabled = true
aggressive = false
easylist = true
ad_sources = ["easylist", "ublock", "brave", "urlhaus"]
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
It is on by default. In a regular Space that shares the original history, go to **Settings → Privacy
& security → Website privacy** and switch **Ask sites not to sell or share your personal
data** on or off. You can also set it in the original `config.toml`:

```toml
[privacy]
global_privacy_control = true
```

Quit and reopen Elaris after changing the setting. All Spaces and private windows share
the setting. When enabled, pages see `navigator.globalPrivacyControl` as `true`.
Ladybird sends `Sec-GPC: 1` on page navigations, page fetches, dedicated worker
script loads and fetches from dedicated workers. Requests from service workers
and separately hosted shared workers can omit the header. This includes page
requests forwarded by a service worker.

An existing `false` value stays off. If Elaris cannot read the configuration or the
GPC value is invalid at startup, it leaves the signal off. When off, Elaris omits the
header and pages see `false`. Removing the key or resetting settings in a regular
window that uses the original settings restores the default. A private reset preserves the
choice. The signal is independent of Elaris Shields and does not itself block trackers.

## Clear browsing data on quit

Under **Settings → Privacy & security → Clear data on quit**, select the kinds of data to delete.
Select a highlighted choice again to keep that data.
Nothing is selected by default. Spaces that share history use the same selection.
Elaris clears the selected data for each group you used during the session, even
if you closed all its windows before quitting. Closing a window alone skips cleanup.
Clearing cookies and site data signs you out. Clearing history also removes archived tabs, and
regular tabs won’t reopen the next time you start Elaris. Bookmarks, favourites and pinned tabs
stay. Clearing finished download records does not remove the downloaded files.
Force quit and power loss can interrupt cleanup. Elaris reports an unconfirmed cleanup in
Privacy settings the next time it starts.

```toml
[privacy]
clear_on_quit = ["history", "cache"]
```

The available categories are `history`, `site_data`, `cache` and `download_history`.

## Feedback button

The **Send feedback** button appears in the sidebar on every launch. Closing it hides it until
you relaunch Elaris. To keep it hidden, turn off **Show the feedback button in the sidebar**
in **Settings → About → Help & feedback**. **Send Feedback…** remains available there.

```toml
[appearance]
show_feedback_bar = false
```

## Downloads

In **Settings → General → Downloads**, select **Choose Folder…** next to **Downloads folder**.
**Ask where to save each file** is off by default. Turn it on to choose
a name and folder for each download. The dialog starts in the configured downloads folder each time.

**Show the Downloads button only after a download** keeps the button hidden at startup
until the first download of the session. You can still open the history with
**Command+Shift+J** on macOS or **Ctrl+J** on Linux.

```toml
[downloads]
directory = "default"
ask_where_to_save = false
hide_idle_button = true
```

## Separate favourites by space

Spaces that share history also share favourites by default. In **Settings → Tabs & sidebar → Pinned tabs**,
turn on **Separate favourites by space** to show each favourite only in its own space. It
applies to every Space and window. No favourite is lost either way, and turning it on
again puts each back in its space.

```toml
[pinned_tabs]
separate_favourites = true
```

## Links

In **Settings → Tabs & sidebar → Links**, **Switch to links opened in new tabs** brings a link to
the front when you Ctrl-click it (Command-click on macOS), middle-click it or choose **Open Link in
New Tab**. Adding Shift to the Ctrl-click or Command-click then opens it in the background. It is off
by default, which is the other way round.

**Preview links with** sets which click opens a link in Peek: **Shift-click** (the default),
**Alt-click** (**Option-click** on macOS) or **Off**. With either of the others, Shift-click opens the
link in a new window. Downloads and SVG links keep their normal behavior. A change applies from
the next click, in pages that are already open too.
**Peek Link** in the page menu always works.

Some Linux desktops, Xfce for one, keep Alt-click or Alt-drag for moving windows, so the click never
reaches Elaris. Change that key in the desktop's window settings, or keep Shift-click.

Neither changes an ordinary click, or a link the website itself opens in a new tab or window.

```toml
[tabs]
switch_to_link_tabs = false
peek_click = "shift" # "alt" or "off"
```

## Page zoom

Set the default under **Settings → Site settings**. Zooming with the shortcut or zoom menu
remembers the level for the current HTTP(S) origin (scheme, host and port). The zoom level appears in the
top right of the page for two seconds. If it differs from the default, it then appears in the
address bar. Click either percentage to adjust the zoom. **Reset Page Zoom**, or zooming back to
the default level, removes that site's override. Pinch gestures don't save a zoom level.

Regular-window overrides are stored by origin in `[site_zoom]` in `config.toml`:

```toml
[site_zoom]
"https://example.com" = 120
```

Private windows start from the browser default and keep their own changes until the window closes.

## Pinned tabs in the sidebar

With vertical tabs, go to **Settings → Tabs & sidebar → Pinned tabs**.
Set **Show as** to **Grid** to show pinned
tabs as icons, up to four in a row. Folders and splits keep a full row, and the tabs in an open
folder show as icons under it. Hover an icon to see its page. The default is **List**.

```toml
[appearance]
pinned_tabs_grid = true
```

## New tabs in the sidebar

With vertical tabs, **Settings → Tabs & sidebar → Tabs → New tab opens** controls the New Tab
button and `mod+t`. **Command bar** (the default) keeps the current page visible until you
submit a search or address. **New Tab page** immediately selects a new tab with the search
field focused. Typing an address and pressing Enter uses that tab. Press `mod+w` to close
the new tab or Escape to dismiss just the search field.

```toml
[appearance]
new_tab_opens = "command-bar" # or "new-tab-page"
```

This does not change startup, horizontal tabs, the container menu or a New Tab page supplied
by an extension.

## Horizontal tabs

In **Settings → Tabs & sidebar → Layout**, set **Tab position** to **Top**.
Choose **Below tabs** or **Beside tabs** for the address bar. With the bar below the tabs,
turn off **Show the tab strip in empty windows** for the Dynamic layout.
The default is **Sidebar**.
Switching layouts keeps your tabs, favourites, pins and folders.

As the strip fills, tabs shorten their titles and then show just their icons.
The overflow menu appears only once the square icon buttons no longer fit.
In Compact, a full toolbar narrows the address field to keep the active tab in view.
When space is tight, the field hides the zoom, translation and bookmark buttons as
needed to keep the address and permission indicators visible.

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
horizontal_full_pinned_tabs = false
bookmarks_bar = false
horizontal_connected_tabs = false
close_window_with_last_tab = true

[horizontal_toolbar]
start = ["back", "forward", "reload"]
end = ["downloads", "extensions", "menu"]
```

Right-click empty space in the sidebar, tab strip or toolbar and open
**Show Bookmarks Bar**, or go to **Settings → Tabs & sidebar → Bookmarks bar**.
Set `bookmarks_bar` to `false` (always hide, the default), `true` (always show)
or `"new_tab"` (show only on the New Tab page). Press `mod+alt+shift+b` to
toggle the bar. The same preference applies when you switch tab layouts.

Turn on **Connect tabs to the toolbar** (`horizontal_connected_tabs`) to curve the
active tab into the toolbar in Horizontal and Dynamic layouts. This uses edge-to-edge
pages without changing the saved page style. Compact uses one row,
so it keeps the flat tabs. Under **Pinned tabs**, turn on **Show page titles**
(`horizontal_full_pinned_tabs = true`) to include titles with the icons. When the strip hides in an
empty window, the address bar fills the available space.

The horizontal toolbar keeps its own button order on either side
of the address bar. `extensions` groups all pinned actions, including address-bar pins,
beside the puzzle button. Open it to run or pin an extension, view its details, or
choose **Manage Extensions**. If you removed the group, **Pin to toolbar** on the Extensions
page adds it back. Switching back to vertical tabs restores address-bar pins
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

On Linux, an empty `start` row gives its space to the sidebar's content. Add a `spacer` to keep the
row without any buttons. On macOS the row always stays, since it holds the window controls.
With the row empty, the address bar's outer corner follows the window's rounded corner on Hyprland and
Umbriel, which report their corner radius setting. A window rule that changes it for Elaris alone is not seen.

An area left out of the file keeps its default buttons, except those the other area lists. A button
listed in both areas stays in `start`.

`extensions` stands for one button per pinned extension, in pin order, and shows nothing while
none is pinned. With vertical tabs, **Pin to address bar** on the Extensions page puts an extension
beside the copy link button; with horizontal tabs, **Pin to toolbar** adds it to the toolbar.
Choose **Unpin** there to remove it from either. You can also right-click an extension in Site
Control Center to pin or unpin it, or to move a toolbar button with **Pin to Address Bar** when
tabs are vertical. Address bar pins have `location = "address-bar"` in the same list.
A pinned extension's button runs the extension on the active website tab, in that tab's container, and
opens the Extensions page where that website has no button for it. On Elaris pages the icon is
dimmed and inactive. Buttons are matched to pins by extension ID, so one drawn before another window
removed its pin does nothing. Elaris saves pins under `[extensions]` in the original `config.toml`, regardless of the Space
you pin from. Removing an extension also removes its pin.

```toml
[extensions]
pinned = [{ id = "uBlock0@raymondhill.net", name = "uBlock Origin" }]
```

The same section keeps where each extension [works](#extensions-and-containers) beside the ordinary container,
by profile and container number. The first container of every profile is its default one, number 1:

```toml
[extensions]
works_in = [{ id = "uBlock0@raymondhill.net", profile = 1, container = 2 }]
```

A hidden sidebar always keeps its toggle atop the window. The toolbar it leaves there has the
sidebar layout's `start` buttons and the horizontal layout's `end` buttons. A mini window shows only
the page's address and reload.

## Custom search engines

Use **Add engine…** in **Settings → Search** to add a search engine. Remove a custom engine
from its row. Each one is saved as a table under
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

## Search keywords

Type an engine's keyword and a space in the address bar to search with that engine once: `k rust`
searches Kagi in the example above. The address bar shows the engine's name in place of the keyword.
Pasting the keyword and space, or committing them from an input method, works too. Deleting text
up to a space doesn't. Escape, Tab, or Backspace at the start of the query turns it back into
ordinary text.

The built-in engines start with `@g` (Google), `@b` (Bing), `@ddg` (DuckDuckGo) and `@br` (Brave).
In **Settings → Search**, select an engine’s keyword or **Add keyword** to edit it.
Custom engines save theirs in their own table, and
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

## Copied links

Elaris can offer to open a web link you copied when you use the address bar. This is off by default.
Turn it on in **Settings → Search → Suggest copied links**, or here:

```toml
[search]
suggest_copied_links = true
```

**Open copied link** appears until you type, and nothing opens until you choose it. Elaris reads the
clipboard when you open the address bar or come back to its window, and offers only an `http` or
`https` link. What you copied stays on your device, and private windows never look at it. macOS may
ask whether Elaris can read the clipboard.

## Linux page rendering

On Wayland, Elaris presents each page in a separate compositor layer. With see-through chrome
(`glass` under `[appearance]`), it draws the page in the window through the GPU instead, so the page
can't show through the chrome. A fullscreen page always gets its own layer.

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

Type `>` first in the address bar to search commands by name and see their current shortcuts.
The command palette excludes menu-only actions such as `hibernate_tab_menu`. Use Up and Down
to select a command and Enter to run it. Press Escape or Tab to leave the palette, or Backspace
when the search is empty.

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
toggle_sidebar = ["mod+shift+s", "mod+e"]  # menus show the first usable chord
copy_address = ""                          # no keys at all
```

A chord is `mod` or `ctrl`, then optionally `shift` and `alt`, then one key, joined with `+`. `mod` is the
platform's shortcut modifier: Command on macOS and Control on Linux, so one file works on both.
`alt` (or `option`) is Option on macOS. Write the key unshifted, `[` rather than `{`, and the `+`
key as `plus`. Use `ctrl` for physical Control on either platform. Named keys include `tab`,
`pageup` and `pagedown`. Function keys `f1` to `f19` can be used alone or with `shift`.
Modifier names are case-insensitive.

On Linux a chord can also use `alt` alone or with `shift`. Write the unshifted key on your
layout, for example `alt+shift+1` for Alt+Shift+1 on a US keyboard, even though Shift+1 types
`!`. The browser gets a matching shortcut before a web page or extension, unless the desktop
takes it first. AltGr still types characters.

On macOS, Option types characters. Elaris reports and skips Alt-only chords but keeps them
in the file when you edit other shortcuts. For example, `find = ["mod+g", "alt+1"]` binds
Command+G on macOS. If every chord for an action is Alt-only, its default keys stay active
on macOS. Clearing or resetting the action still replaces or removes its entire entry.

Overrides win: a chord you assign is removed from whichever action had it by default. These are
reported in Settings and skipped:

- an unknown action name;
- two actions claiming the same chord (the first in alphabetical order keeps it);
- a chord reserved for editing or the application: `mod` with `z`, `shift+z`, `x`, `c`, `v`, `a`
  or `q`, on macOS `h` and `m`, and on Linux `alt+tab`.

By default, Control+Page Up and Control+Page Down switch immediately to the previous or
next tab in the current space. Control+Tab and Control+Shift+Tab preview recently used
tabs until you release Control. Rebind each direction separately in **Settings → Keyboard shortcuts**.
With a `mod` binding, release Command on macOS or Control on Linux to select the tab.
Function keys and Linux `alt` chords without a primary modifier switch immediately.

To hibernate tabs, select them with Ctrl-click (Command-click on macOS) or Shift-click for a range,
then press `mod+alt+s`. With no selection, this hibernates the active tab. You can also right-click
a tab and press `Z`. This affects the selection only if you right-click one of its tabs. If a page
asks to stay open, choosing Stay cancels the whole batch.

In **Settings → Keyboard shortcuts**, change **Hibernate tab or selection** and **Hibernate from
tab menu** independently. The menu accepts one letter, written as `menu+z` in the configuration
file. It only works while the tab menu is open.

Escape remains contextual. Use `mod+k` to search commands by name, including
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
| `new_window` | `mod+n` |
| `new_private_window` | `mod+shift+n` |
| `new_tab` | `mod+t` (opens a tab immediately in horizontal layouts; follows [New tab opens](#new-tabs-in-the-sidebar) in vertical layouts, toggling the command bar by default) |
| `reopen_closed_tab` | `mod+shift+t` |
| `open_file` | `mod+o` |
| `close_tab` | `mod+w` |
| `hibernate_tab` | `mod+alt+s` |
| `hibernate_tab_menu` | `menu+z` |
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
| `zap_element` | `mod+shift+x` |
| `back` | `mod+[` |
| `forward` | `mod+]` |
| `zoom_in` | `mod+=`, `mod+shift+=` |
| `zoom_out` | `mod+-` |
| `reset_zoom` | `mod+0` |
| `previous_tab` | `mod+shift+[` |
| `next_tab` | `mod+shift+]` |
| `search_tabs` | `mod+shift+a` (search open tabs in this Space by title or address; use ↑/↓ to select, Enter to switch or Escape to cancel) |
| `cycle_recent_tab` | `ctrl+tab` |
| `cycle_recent_tab_back` | `ctrl+shift+tab` |
| `page_previous_tab` | `ctrl+pageup` |
| `page_next_tab` | `ctrl+pagedown` |
| `focus_next_region` | `f6` |
| `focus_previous_region` | `shift+f6` |
| `paste_plain_text` | `mod+shift+v` |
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

After **Reload config.toml**, menus show the shortcuts for the focused window's
current Space. Spaces that share history use the same `[keybindings]`. You can
also [share shortcuts across all Spaces](#share-settings).

## Editing bookmarks

New page bookmarks go into the **Bookmarks Bar** folder. Moving a link or folder
there doesn't make the bar visible. Elaris doesn't run `javascript:` bookmarklets.

- For a **bookmarks menu** with vertical tabs, right-click empty
  space in the sidebar and choose **Customize Toolbar…**. Drag **Bookmarks** from
  **Tabs and pages** onto the toolbar and click **Done**. This button lists the
  folder's contents. The star inside the address field edits the current page's
  bookmark instead.
- In either layout, right-click empty space in the sidebar or tab strip and choose
  **Show Bookmarks Bar → Always Show** to see the row on regular pages. The grid
  button on the left opens the manager. **All Bookmarks** on the right also lists
  items from **Other Bookmarks**, where imports stay grouped under **Imported from [browser]**.

In either layout, press `mod+alt+b` to manage bookmarks. Right-click a link or
folder and choose **Move to Bookmarks Bar** or **Move to Other Bookmarks**.
Use **Edit…** to choose a different folder.

Viewing the manager, bar or menu doesn’t load bookmarked pages. When you visit
a saved address in a regular tab in the same profile, Elaris can fill in a missing
title or icon. It keeps existing names and icons. Private tabs don’t update them.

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
