// SPDX-License-Identifier: GPL-3.0-only

//! Leveled diagnostics for Elaris's own failures, written to stderr and filtered by `ELARIS_LOG`.
//!
//! ```sh
//! ELARIS_LOG=debug ./elaris run                 # everything at debug and above
//! ELARIS_LOG=warn,engine=trace,storage=debug    # a default, then per-subsystem overrides
//! ELARIS_LOG=off                                # silence
//! ```
//!
//! Without `ELARIS_LOG` only warnings and errors print, as the browser's plain `eprintln!`s did. Output stays on
//! this machine and is never sent anywhere. Because a log may be pasted into a bug report, a message must not
//! carry anything a person browsed: no URLs, titles, search or address text, form data, or the names of files a person saved or
//! downloaded. Say what failed and give identifiers instead (a tab id, a count, an error kind). The fixed
//! locations of Elaris's own profile files are fine.
//!
//! ```ignore
//! elaris_core::log::warn!("storage", "cannot record a visit: {error}");
//! ```
//!
//! Arguments are only evaluated when the message prints, so never put a call with side effects in one.
//!
//! The target names the subsystem. Reuse one of [`targets`] so `ELARIS_LOG` filters stay predictable.

use std::fmt;
use std::sync::OnceLock;
use std::time::Instant;

/// Subsystem names for the first argument of the logging macros.
pub mod targets {
    /// Opening, restoring and saving the profile: session, history, downloads, Passport.
    pub const STORAGE: &str = "storage";
    /// The Ladybird bridge and the pages it renders.
    pub const ENGINE: &str = "engine";
    /// Tabs, windows, transfers and everything else about the open browser's state.
    pub const BROWSER: &str = "browser";
    /// Launch, shutdown, signals and updates.
    pub const LIFECYCLE: &str = "lifecycle";
    /// Native integrations: menus, dialogs, default browser, clipboard.
    pub const PLATFORM: &str = "platform";
    /// Keyboard shortcuts and commands.
    pub const COMMANDS: &str = "commands";
    /// Interface surfaces: pickers, menus, drag handling.
    pub const UI: &str = "ui";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Off,
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl Level {
    fn parse(name: &str) -> Option<Level> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Level::Off,
            "error" => Level::Error,
            "warn" | "warning" => Level::Warn,
            "info" => Level::Info,
            "debug" => Level::Debug,
            "trace" | "all" => Level::Trace,
            _ => return None,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Level::Off => "OFF",
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        }
    }
}

/// What `ELARIS_LOG` allows: a default level and a level per target.
#[derive(Debug, PartialEq, Eq)]
struct Filter {
    default: Level,
    targets: Vec<(String, Level)>,
}

impl Filter {
    const DEFAULT: Level = Level::Warn;

    /// Parses `level` or `target=level`, comma separated. Returns the filter and the entries it could not read.
    fn parse(spec: &str) -> (Filter, Vec<String>) {
        let mut filter = Filter {
            default: Self::DEFAULT,
            targets: Vec::new(),
        };
        let mut rejected = Vec::new();
        for entry in spec.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            match entry.split_once('=') {
                Some((target, level)) => match Level::parse(level) {
                    Some(level) if !target.trim().is_empty() => {
                        filter.targets.push((target.trim().to_owned(), level));
                    }
                    _ => rejected.push(entry.to_owned()),
                },
                None => match Level::parse(entry) {
                    Some(level) => filter.default = level,
                    None => rejected.push(entry.to_owned()),
                },
            }
        }
        (filter, rejected)
    }

    fn allows(&self, level: Level, target: &str) -> bool {
        let limit = self
            .targets
            .iter()
            .rev()
            .find(|(name, _)| name == target)
            .map_or(self.default, |(_, level)| *level);
        level != Level::Off && level <= limit
    }
}

struct Logger {
    filter: Filter,
    started: Instant,
}

fn logger() -> &'static Logger {
    static LOGGER: OnceLock<Logger> = OnceLock::new();
    LOGGER.get_or_init(|| {
        let spec = std::env::var("ELARIS_LOG").unwrap_or_default();
        let (filter, rejected) = Filter::parse(&spec);
        for entry in rejected {
            eprintln!("elaris: ignoring ELARIS_LOG entry {entry:?}; use LEVEL or TARGET=LEVEL");
        }
        Logger {
            filter,
            started: Instant::now(),
        }
    })
}

/// Whether a message at `level` for `target` would print. The macros check this before formatting anything.
pub fn enabled(level: Level, target: &str) -> bool {
    logger().filter.allows(level, target)
}

#[doc(hidden)]
pub fn emit(level: Level, target: &str, message: fmt::Arguments<'_>) {
    let seconds = logger().started.elapsed().as_secs_f64();
    eprintln!("[{seconds:8.3}] {:<5} {target}: {message}", level.label());
}

#[doc(hidden)]
#[macro_export]
macro_rules! __log {
    ($level:ident, $target:expr, $($arg:tt)+) => {
        if $crate::log::enabled($crate::log::Level::$level, $target) {
            $crate::log::emit($crate::log::Level::$level, $target, format_args!($($arg)+));
        }
    };
}

#[macro_export]
macro_rules! log_error { ($target:expr, $($arg:tt)+) => { $crate::__log!(Error, $target, $($arg)+) }; }
#[macro_export]
macro_rules! log_warn { ($target:expr, $($arg:tt)+) => { $crate::__log!(Warn, $target, $($arg)+) }; }
#[macro_export]
macro_rules! log_info { ($target:expr, $($arg:tt)+) => { $crate::__log!(Info, $target, $($arg)+) }; }
#[macro_export]
macro_rules! log_debug { ($target:expr, $($arg:tt)+) => { $crate::__log!(Debug, $target, $($arg)+) }; }
#[macro_export]
macro_rules! log_trace { ($target:expr, $($arg:tt)+) => { $crate::__log!(Trace, $target, $($arg)+) }; }

pub use crate::{
    log_debug as debug, log_error as error, log_info as info, log_trace as trace, log_warn as warn,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(spec: &str) -> Filter {
        Filter::parse(spec).0
    }

    #[test]
    fn unset_shows_warnings_and_errors_only() {
        let filter = filter("");
        assert!(filter.allows(Level::Error, "storage"));
        assert!(filter.allows(Level::Warn, "storage"));
        assert!(!filter.allows(Level::Info, "storage"));
    }

    #[test]
    fn a_bare_level_sets_the_default() {
        let filter = filter("debug");
        assert!(filter.allows(Level::Debug, "engine"));
        assert!(!filter.allows(Level::Trace, "engine"));
    }

    #[test]
    fn a_target_overrides_the_default_in_either_direction() {
        let filter = filter("warn,engine=trace,storage=off");
        assert!(filter.allows(Level::Trace, "engine"));
        assert!(!filter.allows(Level::Error, "storage"));
        assert!(!filter.allows(Level::Info, "browser"));
    }

    #[test]
    fn the_last_entry_for_a_target_wins() {
        let filter = filter("engine=trace,engine=error");
        assert!(!filter.allows(Level::Warn, "engine"));
    }

    #[test]
    fn unreadable_entries_are_reported_and_ignored() {
        let (filter, rejected) = Filter::parse("loud, =debug, ui=verbose, info");
        assert_eq!(rejected, ["loud", "=debug", "ui=verbose"]);
        assert_eq!(filter.default, Level::Info);
        assert!(filter.targets.is_empty());
    }

    #[test]
    fn off_silences_everything() {
        assert!(!filter("off").allows(Level::Error, "ui"));
    }
}
