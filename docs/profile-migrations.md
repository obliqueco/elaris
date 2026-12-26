# Profile migrations

Elaris updates its own profile data in place. The migrator does not touch Ladybird's storage, move profile directories, or change the separation between dev and release profiles.

| Data | How upgrades work |
| --- | --- |
| `config.toml` | An unversioned file is version 1. Elaris loads older formats in memory, without rewriting the file on launch. The next settings save writes the current format and its `[elaris_schema]` version atomically. Unrelated settings, custom keys, and comments are kept. Malformed or newer files are not overwritten, even by Reset Settings. |
| `session.json` | The existing reader accepts supported single- and multi-window snapshots. The first launch with shared window sessions merges every profile's own `session.json` into the default profile's, including windows that stay closed at launch, then records completion in `session-migrated` beside it. A window that belongs to another profile or container is left out, and the original file is then held unmerged. Until the merged file is saved, each launch tries again; afterwards the old files stay on disk but are never imported on their own. Windows that stay closed at launch are kept in `skipped` through every later save, and still count when a profile is deleted, where Elaris offers to reopen them. If the merged file later goes missing, or an older build replaces it with its own, Elaris starts fresh and offers to reopen the windows in the old files it can read, saying so when some could not be read. The older build's file is kept as `session-unmerged-<time>.json`. Clearing a profile's history leaves a `session-cleared-<id>` marker, and regular tabs of that profile in the old files are never offered or imported again; its favourites and pinned tabs come back on their pinned pages. A corrupt or unsupported snapshot is left untouched; session saves are disabled for that run. |
| `history.sqlite` | The first migration adopts the original table and indexes without deleting visits. Schema changes and SQLite's `user_version` commit together. A failed migration rolls back; a newer database is not changed. |

Windows that use named containers require the [version 8 session reader](multi-window.md#startup-and-restore). Back up `profiles/default/containers` and `profiles/<id>/containers` together with the shared `session.json`. Recreating a container with the same name allocates another ID and cannot recover its tabs or sign-in.

If your config or session was written by a newer build, reopen it in that build. If a file is corrupt and you want to start fresh, close Elaris, move the file somewhere safe, then reopen Elaris. Do not change a version number to force a downgrade. Builds released before these checks cannot be retroactively protected.

## Adding a migration

- For config, append a step to `CONFIG_MIGRATIONS` in `elaris-core`. Change only the affected keys and leave unrelated TOML intact. Adding an optional key with a default does not usually need a migration.
- For browsing history, append SQL to the migration list in `history.rs` without changing the meaning of older steps. Do not use transaction-control statements within a step.
- For session changes, retain the old readers or add explicit version-specific decoding. Test with saved single- and multi-window fixtures. Never replace a snapshot that could not be decoded.

Use fixtures from the previous release, run each upgrade twice, and test failure separately from success.
