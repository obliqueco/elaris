// SPDX-License-Identifier: GPL-3.0-only

use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn download_command(path: &Path, reveal: bool) -> Result<Command, String> {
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
