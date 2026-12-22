# Elaris Passport

The Passport is a personal membership card kept on this device. It's local, works offline and needs
no account. Open it from **Settings → About → Your Passport**.

## Where things live

| Responsibility | Location |
|---|---|
| Domain model, versioned file format, migration | `crates/elaris-core/src/passport/mod.rs` |
| Stamp catalogue | `crates/elaris-core/src/passport/stamps.rs` |
| Stamp artwork (bundled into the binary) | `assets/elaris-passport-stamps/0*.png` |
| Card, placement and collection model | `crates/elaris-core/src/passport/card.rs` |
| Persistence (`passport.json` in the profile) | `src/runtime/storage/store.rs`, `src/runtime/storage/worker.rs` |
| Shared state, editor, export jobs | `src/app/passport.rs` |
| Rendering, dialogs, PNG export | `src/ui/passport/` |
| Colours and light | `src/ui/passport/style.rs` |

The stamp PNGs are embedded with `include_bytes!`, so every build on every platform carries them.
They're decoded once, on first use. The Passport itself is laid out natively in Elaris UI, and the
on-screen card and the exported image are drawn by the same function from the same `Card`.

## Using it

**Edit Passport** changes the display name, colour and artwork. **Share Passport** shows a
larger card with actions to copy or save a high-resolution PNG. Hover over the ink to see the
stamp's description and collection date.

| Stamp | How it is collected |
|---|---|
| The Orbit | Added when a Passport is created. |
| Anniversary | Recorded locally while Elaris is running during an explicitly configured public-release anniversary window. |

Alpha ships without a public release date or anniversary window. To enable a future anniversary,
set the official public release timestamp and an inclusive-start, exclusive-end UTC window in
`stamps.rs`. Each year uses its own catalogue entry. The browser records each award once and
keeps it across restarts. The clock is the device's clock. Private windows cannot earn awards.

The card draws The Orbit and earned anniversary stamps. The other catalogue stamps are exclusive:
they're defined in `stamps.rs` with their artwork, but the browser has no way to add them to a
Passport, and a record of one in `passport.json` is never drawn. Local data isn't a security
boundary: anyone can edit their own file, which only changes what their browser shows.

## Storage and privacy

- `passport.json` sits beside the profile's other data and is written atomically with mode `0600`.
  It's kept separate from session and settings files, and from any future general sync of
  bookmarks, favourites, tabs, workspaces or settings.
- On first launch the Passport gets a random version 4 UUID, the neutral name "Explorer" and The
  Orbit. Elaris never reads the OS user name or other personal details.
- A file that can't be read is moved to `passport.unreadable.json` and replaced. A file from a newer
  Elaris is left untouched for that run. Neither stops the browser from starting.
- Format 1 files from development builds migrate on load: IDs are renamed and every old stamp
  record becomes a plain local record.
- Private windows show the Passport but can't change it.
- The Passport makes no network requests in standard alpha builds.
