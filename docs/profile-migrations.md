# Profile migrations

Elaris updates its own profile data in place. The migrator does not touch Ladybird's storage, move profile directories, or change the separation between dev and release profiles.

| Data | How upgrades work |
| --- | --- |
| `config.toml` | An unversioned file is version 1. Elaris loads older formats in memory, without rewriting the file on launch. The next settings save writes the current format and its `[elaris_schema]` version atomically. Unrelated settings, custom keys, and comments are kept. Malformed or newer files are not overwritten, even by Reset Settings. |
| `session.json` | The existing reader accepts supported single- and multi-window snapshots. Launch does not rewrite the file. A corrupt or unsupported snapshot is left untouched; session saves are disabled for that run. |
| `history.sqlite` | The first migration adopts the original table and indexes without deleting visits. Schema changes and SQLite's `user_version` commit together. A failed migration rolls back; a newer database is not changed. |

If your config or session was written by a newer build, reopen it in that build. If a file is corrupt and you want to start fresh, close Elaris, move the file somewhere safe, then reopen Elaris. Do not change a version number to force a downgrade. Builds released before these checks cannot be retroactively protected.

## Adding a migration

- For config, append a step to `CONFIG_MIGRATIONS` in `elaris-core`. Change only the affected keys and leave unrelated TOML intact. Adding an optional key with a default does not usually need a migration.
- For browsing history, append SQL to the migration list in `history.rs` without changing the meaning of older steps. Do not use transaction-control statements within a step.
- For session changes, retain the old readers or add explicit version-specific decoding. Test with saved single- and multi-window fixtures. Never replace a snapshot that could not be decoded.

Use fixtures from the previous release, run each upgrade twice, and test failure separately from success.
