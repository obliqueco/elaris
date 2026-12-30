// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;

/// Why bookmarks could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The browser isn't installed, or has no bookmarks file.
    NotFound(&'static str),
    /// The system won't let Elaris read the file.
    Denied(&'static str),
    /// The file holds no bookmarks.
    Empty,
    /// The file isn't in a format that can be read.
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(name) => write!(f, "Couldn't find any {name} bookmarks on this device"),
            Self::Denied(name) if cfg!(windows) => write!(
                f,
                "Elaris couldn't read the {name} profile. Close {name} and try again, or export bookmarks and use Import from a file."
            ),
            Self::Denied(name) => write!(
                f,
                "{name} keeps its bookmarks where Elaris isn't allowed to read them. Allow Full Disk Access, or export them from {name} and use Import from a file"
            ),
            Self::Empty => f.write_str("There were no bookmarks to import"),
            Self::Invalid(reason) => write!(f, "That file couldn't be read: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    pub(crate) fn file(error: std::io::Error, source: Option<crate::Source>) -> Self {
        // Windows returns sharing or lock violations for files held open exclusively.
        if error.kind() == std::io::ErrorKind::PermissionDenied
            || cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
        {
            return match source {
                Some(source) => Self::Denied(source.label()),
                None => Self::invalid("it can't be read"),
            };
        }
        Self::invalid(error)
    }

    pub(crate) fn invalid(reason: impl fmt::Display) -> Self {
        Self::Invalid(reason.to_string())
    }
}
