//! Persistence-agnostic dev reload state hooks on [`App`](crate::App).
//!
//! Apps pass opaque byte serialization callbacks to [`App::dev_state`](crate::App::dev_state).
//! In release builds (`!cfg!(debug_assertions)`), the builder is a zero-cost no-op.
//! - On desktop dev builds (`scripts/rune-dev`, `rune dev`, or any launch with
//!   `RUNE_DEV_STATE_FILE` set), the desktop host consumes the snapshot file once right after
//!   `init` (before `setup` and the first `view`) and saves fresh snapshots off the UI thread
//!   when the dev launcher sends a save request over `RUNE_DEV_STATE_CONTROL`, on Unix `SIGTERM`,
//!   or on clean exit.

/// Environment variable naming the desktop dev-restart snapshot handoff file.
#[cfg(any(debug_assertions, test))]
pub(crate) const STATE_FILE_ENV: &str = "RUNE_DEV_STATE_FILE";

/// Optional environment variable naming the launcher's loopback `host:port` save-trigger socket.
#[cfg(any(debug_assertions, test))]
pub(crate) const STATE_CONTROL_ENV: &str = "RUNE_DEV_STATE_CONTROL";

/// Maximum raw snapshot size (3 MiB).
#[cfg(any(debug_assertions, test))]
pub(crate) const MAX_RAW_BYTES: usize = 3 * 1024 * 1024;

/// Magic header for desktop dev-state snapshot files.
#[cfg(any(debug_assertions, test))]
pub(crate) const DESKTOP_SNAPSHOT_MAGIC: [u8; 8] = *b"RNDS0001";

/// Fixed header length in bytes: 8-byte magic + 4-byte LE body length + 32-byte BLAKE3 digest.
#[cfg(any(debug_assertions, test))]
pub(crate) const DESKTOP_HEADER_LEN: usize = 8 + 4 + 32;

/// Maximum number of per-window entries accepted in one desktop snapshot bundle.
#[cfg(any(debug_assertions, test))]
pub(crate) const DESKTOP_MAX_ENTRIES: usize = 256;

/// Maximum UTF-8 byte length of a window key in a desktop snapshot bundle.
#[cfg(any(debug_assertions, test))]
pub(crate) const DESKTOP_MAX_KEY_BYTES: usize = 1024;

/// Maximum framed body size: [`MAX_RAW_BYTES`] of raw app payloads plus key/length framing slack.
#[cfg(any(debug_assertions, test))]
pub(crate) const DESKTOP_MAX_BODY_BYTES: usize = MAX_RAW_BYTES + 4096;

/// Maximum on-disk size of a valid desktop dev-state snapshot file.
#[cfg(any(debug_assertions, test))]
pub(crate) const DESKTOP_MAX_FILE_BYTES: usize = DESKTOP_HEADER_LEN + DESKTOP_MAX_BODY_BYTES;

#[cfg(any(debug_assertions, test))]
type SaveFn<S> = Box<dyn Fn(&S) -> Vec<u8>>;
#[cfg(any(debug_assertions, test))]
type RestoreFn<S> = Box<dyn Fn(&mut S, Vec<u8>)>;

/// Save and restore callbacks registered by [`App::dev_state`](crate::App::dev_state).
#[cfg(any(debug_assertions, test))]
pub(crate) struct DevState<S> {
    save: SaveFn<S>,
    restore: RestoreFn<S>,
}

#[cfg(any(debug_assertions, test))]
impl<S> DevState<S> {
    pub(crate) fn new(
        save: impl Fn(&S) -> Vec<u8> + 'static,
        restore: impl Fn(&mut S, Vec<u8>) + 'static,
    ) -> Self {
        Self {
            save: Box::new(save),
            restore: Box::new(restore),
        }
    }

    pub(crate) fn save(&self, state: &S) -> Vec<u8> {
        (self.save)(state)
    }

    pub(crate) fn restore(&self, state: &mut S, bytes: Vec<u8>) {
        (self.restore)(state, bytes);
    }
}

impl<S: 'static> crate::App<S> {
    /// Carries developer-chosen app state across a dev reload or restart (a no-op in release
    /// builds).
    ///
    /// - On desktop debug/dev builds launched with `RUNE_DEV_STATE_FILE` (set automatically by
    ///   `scripts/rune-dev --local`, `scripts/rune-hot`, `scripts/rune-dev --desk`, and
    ///   `rune dev`), Rune saves the size-capped snapshot (3 MiB raw) atomically off the UI thread
    ///   when the launcher requests a restart handoff via `RUNE_DEV_STATE_CONTROL`, on Unix
    ///   `SIGTERM`, or on clean exit.
    ///
    /// On the next startup, right after `init` and before `AppSpec::setup` or the first `view`,
    /// Rune reads and clears/removes the stored snapshot once and calls `restore(&mut state, bytes)`
    /// (ignoring missing, corrupt, or oversized snapshots safely). Passing owned bytes lets apps
    /// either hydrate synchronously or stash the bytes until asynchronous data arrives.
    ///
    /// ```no_run
    /// use elaris_ui::{App, AppSpec, el};
    ///
    /// #[derive(Default)]
    /// struct State { draft: String }
    ///
    /// let spec = AppSpec::new("Notes", (480.0, 320.0), State::default, |_, _| el());
    /// App::new(spec)
    ///     .dev_state(
    ///         |s| s.draft.as_bytes().to_vec(),
    ///         |s, bytes| {
    ///             if let Ok(text) = String::from_utf8(bytes) {
    ///                 s.draft = text;
    ///             }
    ///         },
    ///     )
    ///     .run();
    /// ```
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    pub fn dev_state(
        mut self,
        save: impl Fn(&S) -> Vec<u8> + 'static,
        restore: impl Fn(&mut S, Vec<u8>) + 'static,
    ) -> Self {
        #[cfg(debug_assertions)]
        {
            self.dev_state = Some(DevState::new(save, restore));
        }
        #[cfg(not(debug_assertions))]
        let _ = (save, restore);
        self
    }
}

/// Encodes one or more keyed window snapshots into the integrity-checked desktop handoff envelope.
///
/// Returns `None` when `entries` is empty, exceeds entry/key limits, or exceeds the 3 MiB raw
/// payload cap ([`MAX_RAW_BYTES`]).
#[cfg(any(debug_assertions, test))]
pub(crate) fn encode_desktop_bundle(entries: &[(&str, &[u8])]) -> Option<Vec<u8>> {
    if entries.is_empty() || entries.len() > DESKTOP_MAX_ENTRIES {
        return None;
    }
    let mut raw_total = 0usize;
    let mut body_len = 4usize;
    for (key, payload) in entries {
        if key.is_empty() || key.len() > DESKTOP_MAX_KEY_BYTES {
            return None;
        }
        raw_total = raw_total.checked_add(payload.len())?;
        if raw_total > MAX_RAW_BYTES {
            return None;
        }
        body_len = body_len
            .checked_add(4)?
            .checked_add(key.len())?
            .checked_add(4)?
            .checked_add(payload.len())?;
        if body_len > DESKTOP_MAX_BODY_BYTES {
            return None;
        }
    }
    let mut out = Vec::with_capacity(DESKTOP_HEADER_LEN + body_len);
    out.extend_from_slice(&DESKTOP_SNAPSHOT_MAGIC);
    out.extend_from_slice(&(body_len as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 32]);
    let body_start = out.len();
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (key, payload) in entries {
        out.extend_from_slice(&(key.len() as u32).to_le_bytes());
        out.extend_from_slice(key.as_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
    }
    let digest = blake3::hash(&out[body_start..]);
    out[12..44].copy_from_slice(digest.as_bytes());
    Some(out)
}

/// Decodes and verifies a desktop dev-state snapshot bundle written by [`encode_desktop_bundle`].
///
/// Rejects truncated, oversized, tampered, or structurally malformed inputs by returning `None`.
#[cfg(any(debug_assertions, test))]
pub(crate) fn decode_desktop_bundle(bytes: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    if bytes.len() < DESKTOP_HEADER_LEN || bytes.len() > DESKTOP_MAX_FILE_BYTES {
        return None;
    }
    if bytes[..8] != DESKTOP_SNAPSHOT_MAGIC {
        return None;
    }
    let declared_body_len = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    let body = &bytes[DESKTOP_HEADER_LEN..];
    if declared_body_len != body.len() || declared_body_len > DESKTOP_MAX_BODY_BYTES {
        return None;
    }
    let expected_hash = blake3::hash(body);
    if expected_hash.as_bytes() != &bytes[12..44] {
        return None;
    }
    if body.len() < 4 {
        return None;
    }
    let count = u32::from_le_bytes(body[..4].try_into().ok()?) as usize;
    if count == 0 || count > DESKTOP_MAX_ENTRIES {
        return None;
    }
    let mut cursor = 4usize;
    let mut raw_total = 0usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let key_len = read_u32_le(body, &mut cursor)? as usize;
        if key_len == 0 || key_len > DESKTOP_MAX_KEY_BYTES {
            return None;
        }
        let key_bytes = read_slice(body, &mut cursor, key_len)?;
        let key = std::str::from_utf8(key_bytes).ok()?.to_owned();
        let val_len = read_u32_le(body, &mut cursor)? as usize;
        raw_total = raw_total.checked_add(val_len)?;
        if raw_total > MAX_RAW_BYTES {
            return None;
        }
        let val = read_slice(body, &mut cursor, val_len)?.to_vec();
        out.push((key, val));
    }
    if cursor != body.len() {
        return None;
    }
    Some(out)
}

#[cfg(any(debug_assertions, test))]
fn read_u32_le(buf: &[u8], cursor: &mut usize) -> Option<u32> {
    let slice = read_slice(buf, cursor, 4)?;
    Some(u32::from_le_bytes(slice.try_into().ok()?))
}

#[cfg(any(debug_assertions, test))]
fn read_slice<'a>(buf: &'a [u8], cursor: &mut usize, len: usize) -> Option<&'a [u8]> {
    let end = cursor.checked_add(len)?;
    let slice = buf.get(*cursor..end)?;
    *cursor = end;
    Some(slice)
}

#[cfg(test)]
#[path = "dev_state_tests.rs"]
mod tests;
