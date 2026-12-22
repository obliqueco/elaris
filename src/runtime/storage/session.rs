// SPDX-License-Identifier: GPL-3.0-only

use elaris_session::Session;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(1);

pub(super) fn load_sessions(path: &Path) -> io::Result<Option<Vec<Session>>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    elaris_session::decode(&bytes)
}

pub(super) fn write_sessions_atomic(
    path: &Path,
    sessions: &[Session],
    restore_on_launch: bool,
) -> io::Result<()> {
    write_private_atomic(
        path,
        &elaris_session::encode(sessions, restore_on_launch)?,
        "session",
    )
}

/// Replaces `path` with `bytes` in one rename, readable only by the user, syncing it to disk.
pub(crate) fn write_private_atomic(path: &Path, bytes: &[u8], prefix: &str) -> io::Result<()> {
    write_private_file(path, bytes, prefix, true)
}

/// Writes a complete private file without replacing an existing destination.
pub(super) fn create_private_atomic(path: &Path, bytes: &[u8], prefix: &str) -> io::Result<()> {
    write_private_file(path, bytes, prefix, false)
}

fn write_private_file(path: &Path, bytes: &[u8], prefix: &str, replace: bool) -> io::Result<()> {
    let id = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = path.with_file_name(format!(
        ".{prefix}-{}-{timestamp}-{id}.tmp",
        std::process::id()
    ));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        if replace {
            fs::rename(&temp, path)?;
        } else {
            fs::hard_link(&temp, path)?;
            let _ = fs::remove_file(&temp);
        }
        if let Some(parent) = path.parent()
            && let Ok(directory) = File::open(parent)
        {
            let _ = directory.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
pub(super) fn load_session(path: &Path) -> io::Result<Option<Session>> {
    Ok(load_sessions(path)?.and_then(|sessions| sessions.into_iter().next()))
}

#[cfg(test)]
pub(super) fn write_session_atomic(path: &Path, session: &Session) -> io::Result<()> {
    write_sessions_atomic(path, std::slice::from_ref(session), true)
}
