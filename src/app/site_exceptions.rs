// SPDX-License-Identifier: GPL-3.0-only

//! The per-site settings Elaris has saved, as Settings lists them, and resetting one site's.
//!
//! The browser keeps them in three places: permissions and autoplay in the permission store, zoom
//! by origin and force dark by host in the settings. This brings them together by host, and
//! reuses the setters that already persist and notify the engine.

use std::collections::BTreeMap;

use elaris_core::permissions::{PermissionState, PermissionStore};
use elaris_core::settings::{Settings, SettingsChange, SiteForceDark};

/// One site's exceptions to the defaults, each a short phrase such as "Camera allowed".
pub(crate) struct SiteExceptions {
    pub(crate) host: String,
    pub(crate) notes: Vec<String>,
}

/// Every site with an exception, ordered by host.
pub(crate) fn collect(settings: &Settings, store: &PermissionStore) -> Vec<SiteExceptions> {
    let mut sites: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut note = |origin_or_host: &str, text: String| {
        let host =
            PermissionStore::host(origin_or_host).unwrap_or_else(|| origin_or_host.to_owned());
        sites.entry(host).or_default().push(text);
    };
    for (origin, kind, state) in store.entries() {
        let verdict = match state {
            PermissionState::Allow => "allowed",
            PermissionState::Block => "blocked",
            PermissionState::Ask => continue,
        };
        note(origin, format!("{} {verdict}", kind.label()));
    }
    for (origin, policy) in store.autoplay_entries() {
        note(origin, format!("Autoplay: {}", policy.label()));
    }
    for (origin, zoom) in &settings.site_zoom {
        note(origin, format!("Zoom {zoom}%"));
    }
    for (host, choice) in &settings.site_force_dark {
        match choice {
            SiteForceDark::ForceOn => note(host, "Dark mode forced on".to_owned()),
            SiteForceDark::ForceOff => note(host, "Dark mode forced off".to_owned()),
            SiteForceDark::FollowGlobal => {}
        }
    }
    sites
        .into_iter()
        .map(|(host, notes)| SiteExceptions { host, notes })
        .collect()
}

impl super::AppState {
    pub(crate) fn site_exceptions(&self) -> Vec<SiteExceptions> {
        collect(&self.settings, &self.permission_store)
    }

    /// Returns every saved setting of `host` to the defaults. Private windows keep nothing, and
    /// don't change what regular windows saved.
    pub(crate) fn reset_site_exceptions(&mut self, host: &str) {
        if self.browser.private {
            return;
        }
        let on_host = |origin: &str| PermissionStore::host(origin).as_deref() == Some(host);
        let mut origins: Vec<String> = self
            .permission_store
            .entries()
            .map(|(origin, ..)| origin)
            .chain(
                self.permission_store
                    .autoplay_entries()
                    .map(|(origin, _)| origin),
            )
            .filter(|origin| on_host(origin))
            .map(str::to_owned)
            .collect();
        origins.dedup();
        for origin in origins {
            self.reset_origin_permissions(origin);
        }
        let zoomed: Vec<String> = self
            .settings
            .site_zoom
            .keys()
            .filter(|origin| on_host(origin))
            .cloned()
            .collect();
        for origin in &zoomed {
            self.settings.site_zoom.remove(origin);
        }
        if !zoomed.is_empty() {
            self.browser.set_zoom_preferences(
                self.window_profile(),
                self.settings.page_zoom,
                &self.settings.site_zoom,
            );
            for origin in zoomed {
                self.save_setting(SettingsChange::SiteZoom(origin, None));
            }
        }
        if self.settings.site_force_dark.remove(host).is_some() {
            self.sync_engine_force_dark();
            self.save_setting(SettingsChange::SiteForceDark(
                host.to_owned(),
                SiteForceDark::FollowGlobal,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_core::permissions::{AutoplayPolicy, PermissionKind};

    #[test]
    fn exceptions_from_every_store_group_under_one_host() {
        let mut settings = Settings::default();
        settings.site_zoom.insert("https://example.com".into(), 125);
        settings
            .site_force_dark
            .insert("example.com".into(), SiteForceDark::ForceOn);
        let mut store = PermissionStore::default();
        store.set(
            "https://example.com",
            PermissionKind::Camera,
            PermissionState::Allow,
        );
        store.set(
            "https://other.test",
            PermissionKind::Location,
            PermissionState::Block,
        );
        store.set_autoplay("https://example.com", Some(AutoplayPolicy::Block));

        let sites = collect(&settings, &store);
        let hosts: Vec<_> = sites.iter().map(|site| site.host.as_str()).collect();
        assert_eq!(hosts, ["example.com", "other.test"]);
        assert_eq!(sites[0].notes.len(), 4);
        assert!(sites[0].notes.contains(&"Camera allowed".to_owned()));
        assert!(sites[0].notes.contains(&"Zoom 125%".to_owned()));
        assert_eq!(sites[1].notes, ["Location blocked"]);
    }

    #[test]
    fn defaults_leave_nothing_to_list() {
        assert!(collect(&Settings::default(), &PermissionStore::default()).is_empty());
    }
}
