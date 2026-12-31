// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;
#[cfg(feature = "ladybird-bridge")]
use std::process::Command;

pub(crate) fn replace_bookmarks(
    target: &Path,
    staged: &Path,
    backup: &Path,
) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;

    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let (target, staged, backup) = (wide(target), wide(staged), wide(backup));
    // SAFETY: All three paths remain NUL-terminated and live until ReplaceFileW returns.
    if unsafe {
        ReplaceFileW(
            target.as_ptr(),
            staged.as_ptr(),
            backup.as_ptr(),
            0,
            null(),
            null(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(feature = "ladybird-bridge")]
pub(crate) fn download_command(path: &Path, reveal: bool) -> Result<Command, String> {
    use std::path::PathBuf;

    if !path.is_absolute() {
        return Err("download path must be absolute".to_owned());
    }
    let root = std::env::var_os("SystemRoot").ok_or("Windows directory is unavailable")?;
    let mut command = Command::new(PathBuf::from(root).join("explorer.exe"));
    if reveal {
        command.arg("/select,");
    }
    command.arg(path);
    Ok(command)
}
