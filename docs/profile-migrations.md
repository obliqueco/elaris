# Profile migrations

Elaris updates its own profile data in place. The migrator does not touch Ladybird's storage, move profile directories, or change the separation between dev and release profiles.

| Data | How upgrades work |
| --- | --- |
| `config.toml` | An unversioned file is version 1. Elaris normally upgrades in memory. The next settings save writes the current format and its `[elaris_schema]` version atomically. It preserves unrelated settings, custom keys, and comments. Even a reset leaves malformed or newer files untouched. |
| `session.json` | Elaris loads supported single-window and multi-window snapshots. A corrupt or unsupported snapshot disables session saves for that run. The shared catalog holds Space definitions and [Start in](configuration.md#starting-space). |
| `history.sqlite` | The first migration adopts the original table and indexes without deleting visits. Schema changes and SQLite's `user_version` commit together. A failed migration rolls back; a newer database is not changed. |

## Spaces and saved windows

An explicit `[profiles].default` triggers a one-time migration at startup.
If **Start in** is unset, Elaris selects the last Space used by that profile when
available. It saves the updated catalog before removing the old key from the
configuration file. A failed session write leaves the key in place for another try.

A Space with no stored `default_container` uses its profile's default container for
new tabs. Existing tabs keep their recorded containers. No website data moves.
Windows with named containers require the [version 8 session reader](multi-window.md#startup-and-restore).
Back up `profiles/default/containers` and `profiles/<id>/containers` with the shared
`session.json`. Recreating a container with the same name allocates a different ID.

The first launch with shared window sessions merges per-profile snapshots into the
default profile's `session.json`. Elaris skips windows that belong to a different profile or container
and leaves the original file untouched if it skipped any. It retries on the next
launch. After saving the merged file, Elaris records
completion in `session-migrated`. It keeps the old files. Windows left closed at
launch stay in `skipped` and prevent erasure of their containers.

If the merged file goes missing or an older build replaces it, Elaris offers to
reopen windows from readable old files. It preserves the replacement as
`session-unmerged-<time>.json`. Clearing history writes a `session-cleared-<id>`
marker. Later recovery skips that profile's regular tabs and restores favourites
and pins on their pinned pages.

If your config or session was written by a newer build, reopen it in that build. If a file is corrupt and you want to start fresh, close Elaris, move the file somewhere safe, then reopen Elaris. Do not change a version number to force a downgrade. Builds released before these checks cannot be retroactively protected.

## Adding a migration

- For config, append a step to `CONFIG_MIGRATIONS` in `elaris-core`. Change only the affected keys and leave unrelated TOML intact. Adding an optional key with a default does not usually need a migration.
- For browsing history, append SQL to the migration list in `history.rs` without changing the meaning of older steps. Do not use transaction-control statements within a step.
- For session changes, retain the old readers or add explicit version-specific decoding. Test with saved single- and multi-window fixtures. Never replace a snapshot that could not be decoded.

Use fixtures from the previous release, run each upgrade twice, and test failure separately from success.
