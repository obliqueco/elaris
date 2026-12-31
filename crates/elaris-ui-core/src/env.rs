//! Process environment access, keeping `std::env` lookups in one place.

/// Reads the UTF-8 environment variable `name`, or `None` if unset or non-UTF-8.
pub fn var(name: &str) -> Option<String> {
    #[allow(clippy::disallowed_methods)]
    std::env::var(name).ok()
}

/// Reads the OS-string environment variable `name`, or `None` if unset.
pub fn var_os(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name)
}

/// Returns `true` when `name` is set to `"1"`, `"true"`, `"TRUE"`, or `"yes"`.
pub fn flag(name: &str) -> bool {
    matches!(var(name).as_deref(), Some("1" | "true" | "TRUE" | "yes"))
}
