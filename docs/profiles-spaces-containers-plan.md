# How Elaris stores containers

[Spaces and containers](browsing-contexts.md) describes the controls. A Space is the
unit users see. The pair `(profile, container)` identifies its container in storage.
Several Spaces can use the same pair. A tab stores its own pair so a move, a restore,
or an edit to its Space cannot silently change the tab's website data.

## Storage boundaries

| Owner | Data |
| --- | --- |
| Space catalog | Stable IDs, order, names, appearance, search choices, default containers, and the optional starting Space |
| Window | Tabs, folders, splits, and active Space, saved in the shared window collection for ordinary windows |
| Profile | History, bookmarks, extensions, settings, permissions, Shields rules, and download records |
| Container within a profile | A Ladybird session with cookies, website storage, and cache |

A Space stores `profile` and `default_container`. Both `None` and `Some(1)` select
the profile's default container. Older Spaces with no recorded choice need no data
move. A named container holds leases on both registries. Ladybird uses its own
`data/Identity-N` and `cache/Identity-N` directories for that container. The first
profile's default session keeps the original layout.

The Space editor lists active profiles by name. Switching profiles selects
the profile's ordinary session. Creating a container writes its record
immediately. **New Profile** allocates a profile only when the new Space
is saved. Editing any Space can change its profile and container.

## Names and tab ownership

`AppState::containers` lists distinct pairs in Space order, then the remaining
profile defaults and named containers. It skips profiles being deleted.
`AppState::container_info` reads a named container's name, colour and optional
icon from its registry record. The default container uses the profile record.
The picker calls the default **None**. Tab menus call it **No Container** for
the current profile and use profile names for other profiles. Missing icons use the person glyph.

`Browser::space_tab_targets` selects the regular and pinned tabs eligible for an
explicit reload. It skips tabs already using the target pair. Moving a tab keeps
its live view. The tab mark and accessible name use the same comparison
between the tab and its Space. The engine checks the tab's owner for every view
command. Only the original ordinary context can manage extensions. The tab
archive stores no container ID, so it skips tabs in named containers.

## Deletion checks

`src/app/space_delete.rs` plans the [confirmed action](browsing-contexts.md#delete-a-space)
from the current catalog and live tabs. A named container can be removed on its own.
Erasing a default container removes its whole profile, so the check covers every
container in that profile. The first profile's default container cannot be removed.

Before confirmation and again before committing, other regular windows publish
pending edits. Elaris checks the catalog, live and saved windows, favourites,
active downloads, and sibling containers. A transfer can block deletion. A changed
plan invalidates the confirmation. For a move, `Browser::space_successor` prefers
a Space using the same pair, then a neighbour. Favourites that only the deleted
Space shows need an answer first. They close with the Space or
`Browser::move_stranded_favourites` reopens their pinned pages with the
successor's site. The whole batch must pass container and restore checks before
any view is replaced.

Erasure waits for normal tab close approval and the session write. If the engine
still holds a lease, Elaris retries for up to ten seconds and checks for new users
on every attempt. Once the registry blocks access, Elaris invalidates recently
closed entries and their undo actions across windows. A failure before that
point leaves the containers available. A later failure leaves the remaining
files for cleanup on startup.

## Verification

- `src/app/tests/containers.rs` covers creation, failed creation, older sessions, tab moves, marks, and explicit reloads.
- `src/app/tests/space_delete.rs` covers the deletion guards, cancellation, retries, and failed writes.
- [Native session probes](browsing-contexts.md#verifying-site-containers) check website storage with Ladybird. Host tests alone cannot establish native isolation.
