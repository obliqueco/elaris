# Switch to Elaris

During setup, select a browser. The sidebar shows what Elaris can import: bookmarks and folders, open tabs and up to 50,000 recent addresses. All supported categories start on. Turn off anything you don’t want, then choose **Import**. With no browser or categories selected, choose **Skip**. Elaris reads the saved data without changing the original. Keep the original browser and a backup until you’ve checked the result.

For individual options or file imports, open **Settings → Bookmarks**:

1. Leave **Include open tabs** on to add saved web tabs to your current space. Turn it off to bring only bookmarks and folders.
2. Turn on **Include browsing history** if you want up to 50,000 recent addresses. This applies to the next browser import only, not file imports.
3. Choose the browser. Look for the imported tabs in the sidebar and **Imported from …** under **Other bookmarks**. Pages load when you select them. Repeating the import skips matching tabs open in the space’s own profile and bookmarks already in the same folder.

## Dia

Choose **Dia** to import bookmarks, optional history and saved tabs. If the saved tabs aren’t readable on macOS, Elaris can ask Dia for open tabs directly. **Close private Dia windows before confirming.** Dia doesn’t distinguish private windows in its scripting interface. The live import reads tabs from all open windows and profiles. macOS may ask for Automation permission. Choose **Skip Tabs** to keep the rest of the import without giving access.

If the direct transfer isn’t available, export your tabs, profile or group **as Markdown** in Dia. Choose **Settings → Bookmarks → Import from a file → Choose File**. Select the `.md` file, not the database. The **Choose Dia tab export** recovery action also accepts a backup of `StorableProfileContainers.json` from older versions.

Markdown links become tabs. Named sections can become folders, and headings such as **Favorites** and **Pinned Tabs** identify those sections. If the export omits that information, the tabs come over as regular tabs. Check each profile you want to keep. Exports can contain private links; don’t post them in issue reports.

## What transfers

- Chromium browsers and Firefox variants use the most recent profile and a saved session. Encrypted or missing sessions can’t be read. The last saved session may differ from the windows currently on screen.
- [Arc](arc-migration.md) uses its sidebar, Safari uses `LastSession.plist` when available, and Ardia uses saved main windows, with its top tiles as favourites and its pinned folders. Favourites can’t hold folders, so a folder of top tiles becomes a pinned folder. Every Ardia profile’s tabs go in your current space. Ardia history isn’t supported.
- Tabs are HTTP and HTTPS pages, not internal pages, local files or navigation history. Where available, Elaris keeps titles, pin state and group names. From Ardia it also keeps nested folders with their colours, names you gave tabs, the page each tab was pinned on, and site icons it has saved. A folder’s emoji goes in front of its name. It doesn’t recreate separate windows, isolated profiles, split layouts, cookies, passwords, extensions or browser settings.
- If a browser isn’t detected, a bookmarks HTML export still works under **Import from a file**. It won’t restore open tabs.
