# Switch to Elaris

During setup, select a browser. Elaris imports the available local profiles separately, including bookmarks and folders, open tabs and up to 50,000 recent addresses per profile. All supported categories start on. Turn off anything you don’t want, then choose **Import**. With no browser or categories selected, choose **Skip**. Elaris reads the saved data without changing the original. Keep the original browser and a backup until you’ve checked the result.

When the import ends, setup lists what was added, what was already in Elaris and what couldn’t be read, for each kind of item. If you finish setup first, a notice reports the result. Settings shows the same list after an import there.

**Open tabs can come over, but being signed in can’t.** Sign in to your sites again in Elaris. Passwords, extensions and browser settings also stay in the original browser. Elaris has no password import, so keep that browser or your password manager to look them up.

For individual options or file imports, open **Settings → Bookmarks & import**:

1. Leave **Include open tabs** on to restore saved Spaces and windows alongside your existing Spaces. Turn it off to skip the session.
2. Turn on **Include browsing history** for the next browser import only. This doesn’t apply to file imports.
3. Choose the browser. Switch to an imported Space to see its bookmarks and history. If a source profile has no imported Space, open **Settings → General → Spaces → Containers** and choose **Make a Space**. Pages load when selected.

Elaris recognises the source browser's profile on repeat imports and reuses matching Spaces in the same window. A matching display name alone does not count. Elaris adds missing items rather than overwriting edits or removing tabs. A bookmarks file, unlike a browser import, goes into **Imported from …** under **Other bookmarks** in the current Space's bookmarks.

## Dia

Choose **Dia** to import bookmarks, optional history and saved tabs. If the saved tabs aren’t readable on macOS, Elaris can ask Dia for open tabs directly. **Close private Dia windows before confirming.** Dia doesn’t distinguish private windows in its scripting interface. The live import reads tabs from all open windows and profiles. macOS may ask for Automation permission. Choose **Skip Tabs** to keep the rest of the import without giving access.

If the direct transfer isn’t available, export your tabs, profile or group **as Markdown** in Dia. Choose **Settings → Bookmarks & import → Import from a file → Choose File**. Select the `.md` file, not the database. The **Choose Dia tab export** recovery action also accepts a backup of `StorableProfileContainers.json` from older versions.

Markdown links become tabs. Named sections can become folders, and headings such as **Favorites** and **Pinned Tabs** identify those sections. If the export omits that information, the tabs come over as regular tabs. Check each profile you want to keep. Exports can contain private links; don’t post them in issue reports.

## What transfers

- Chromium and Firefox variants use each detected profile’s own saved session. Saved windows become separate Spaces, and named tab groups become folders. Zen’s `zen-sessions.jsonlz4` supplies workspace names and nested folders when available. Encrypted or missing sessions can’t be read. The last save may differ from the windows on screen.
- [Arc](arc-migration.md) uses its sidebar. Safari uses `LastSession.plist` when available. Ardia uses saved main windows, with its top tiles as favourites and its pinned folders. Favourites can’t hold folders, so a folder of top tiles becomes a pinned folder. Ardia history isn’t supported.
- Elaris can keep only the identities and layout the source files expose. An import handles up to 16 profiles. A window holds 16 Spaces including existing ones. If a Space won't fit, Elaris reports it and skips its tabs. Tab folders nest up to five levels. Deeper tabs stay in the deepest supported folder.
- Tabs are HTTP and HTTPS pages, not internal pages, local files or back/forward navigation history. Where available, Elaris keeps titles, pins and group names. It doesn’t recreate separate operating-system windows, split layouts, cookies, passwords, extensions or browser settings.
- If a browser isn’t detected, a bookmarks HTML export still works under **Import from a file**. It won’t restore open tabs.
