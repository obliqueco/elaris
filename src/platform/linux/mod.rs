// SPDX-License-Identifier: GPL-3.0-only

//! Linux integration: desktop-file default browser handling and X11 window placement.

pub(crate) mod default_browser;
pub(crate) mod x11;

pub(crate) fn package_manager() -> Option<&'static str> {
    static MANAGER: std::sync::OnceLock<Option<&str>> = std::sync::OnceLock::new();
    *MANAGER.get_or_init(|| match std::env::current_exe().ok()?.to_str()? {
        "/usr/lib/elaris/bin/elaris" => Some("APT"),
        "/usr/lib64/elaris/bin/elaris" => Some("DNF"),
        _ => None,
    })
}
