// SPDX-License-Identifier: GPL-3.0-only

#[cfg(test)]
use elaris_session::Session;
use elaris_session::WindowSessions;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(1);

pub(super) fn load_sessions(path: &Path) -> io::Result<Option<elaris_session::SavedWindows>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    elaris_session::read(&bytes).map(Some)
}

pub(super) fn write_sessions_atomic(path: &Path, sessions: &WindowSessions) -> io::Result<()> {
    write_private_atomic(path, &sessions.encode()?, "session")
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
    Ok(load_sessions(path)?
        .filter(|saved| saved.restore_on_launch)
        .and_then(|saved| saved.windows.into_iter().next()))
}

#[cfg(test)]
pub(super) fn write_session_atomic(path: &Path, session: &Session) -> io::Result<()> {
    write_sessions_atomic(path, &std::iter::once(session.clone()).collect())
}
