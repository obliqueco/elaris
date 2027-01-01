// SPDX-License-Identifier: GPL-3.0-only

use super::AppState;
use elaris_core::context::ProfileId;
use elaris_core::settings::SettingsChange;
use elaris_session::spaces::Space;
use elaris_ui::Tx;

#[derive(Default)]
pub(crate) struct RouteEditor {
    pub(crate) open: bool,
    pub(crate) original: Option<String>,
    pub(crate) input: elaris_ui::TextEdit,
    pub(crate) space: String,
    pub(crate) scope: &'static str,
}

impl AppState {
    pub(super) fn persist_routes(&mut self) {
        self.save_setting(SettingsChange::LinkRoutes(
            self.settings.link_routes.clone(),
        ));
    }

    pub(crate) fn default_link_space(&self) -> String {
        self.settings
            .link_routes
            .iter()
            .find(|(key, _)| key == "*")
            .map(|(_, space)| space.clone())
            .unwrap_or_default()
    }

    pub(crate) fn set_default_link_space(&mut self, space: String) {
        self.settings.link_routes.retain(|(key, _)| key != "*");
        if !space.is_empty() {
            self.settings.link_routes.push(("*".into(), space));
        }
        self.persist_routes();
    }

    pub(crate) fn edit_link_route(&mut self, host: Option<&str>, tx: &mut Tx) {
        let mut editor = RouteEditor {
            open: true,
            ..Default::default()
        };
        if let Some((key, space)) = self
            .settings
            .link_routes
            .iter()
            .find(|(key, _)| Some(key.as_str()) == host)
        {
            editor.original = Some(key.clone());
            editor.space.clone_from(space);
            editor.scope = if key.starts_with("*.") {
                "*."
            } else if key.starts_with('.') {
                "."
            } else {
                ""
            };
            editor
                .input
                .replace_text(key[editor.scope.len()..].to_owned());
        } else if let Some(space) = self.browser.spaces().get(self.browser.active_space()) {
            editor.space.clone_from(&space.name);
        }
        self.route_editor = editor;
        tx.focus("route-host", true);
        tx.scroll_into_view("route-save");
    }

    pub(crate) fn route_pattern(&self) -> Result<String, &'static str> {
        let editor = &self.route_editor;
        let input = editor.input.text.trim();
        let invalid = "Enter a website like github.com or paste a full web address.";
        let url = if input.contains("://") {
            input.to_owned()
        } else {
            format!("https://{input}")
        };
        let authority = url
            .split_once("://")
            .ok_or(invalid)?
            .1
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default();
        if authority.is_empty()
            || authority.contains(['@', '\\'])
            || authority
                .split_once(':')
                .is_some_and(|(_, port)| port.parse::<u16>().is_err())
        {
            return Err(invalid);
        }
        let host = elaris_core::permissions::PermissionStore::host(&url).ok_or(invalid)?;
        let domain = host.trim_end_matches('.');
        if !valid_domain(domain) {
            return Err(invalid);
        }
        let key = format!("{}{domain}", editor.scope);
        if editor.original.as_ref() != Some(&key)
            && self
                .settings
                .link_routes
                .iter()
                .any(|(other, _)| *other == key)
        {
            return Err("This rule already exists. Edit it in the list below.");
        }
        if !editor.space.is_empty()
            && !self
                .browser
                .spaces()
                .all()
                .iter()
                .any(|s| s.name == editor.space)
        {
            return Err("That Space no longer exists. Choose another destination.");
        }
        Ok(key)
    }

    pub(crate) fn save_link_route(&mut self) {
        let Ok(host) = self.route_pattern() else {
            return;
        };
        let editor = std::mem::take(&mut self.route_editor);
        let routes = &mut self.settings.link_routes;
        if let Some(original) = editor.original {
            let Some(rule) = routes.iter_mut().find(|(key, _)| *key == original) else {
                return;
            };
            *rule = (host, editor.space);
        } else {
            let index = routes
                .iter()
                .position(|(key, _)| key == "*")
                .unwrap_or(routes.len());
            routes.insert(index, (host, editor.space));
        }
        self.persist_routes();
    }

    pub(crate) fn move_route_up(&mut self, host: &str) {
        let routes = &mut self.settings.link_routes;
        let Some(index) = routes.iter().position(|(key, _)| key == host) else {
            return;
        };
        if index > 0 && host != "*" {
            routes.swap(index, index - 1);
            self.persist_routes();
        }
    }

    pub(crate) fn remove_route(&mut self, host: &str, tx: &mut Tx) {
        let routes = &mut self.settings.link_routes;
        let Some(index) = routes.iter().position(|(key, _)| key == host) else {
            return;
        };
        let rule = routes.remove(index);
        if self.route_editor.original.as_deref() == Some(host) {
            self.route_editor = Default::default();
        }
        self.persist_routes();
        let owner = self.window_profile();
        self.toasts.show(
            tx,
            crate::toast::Toast::new("Link rule removed").action("Undo", move |state, _| {
                state.restore_route(owner, index, rule);
            }),
        );
    }

    /// Puts a removed rule back in `owner`'s settings, whichever profile is on screen by then.
    fn restore_route(&mut self, owner: ProfileId, index: usize, rule: (String, String)) {
        if owner == self.window_profile() {
            if insert_route(&mut self.settings.link_routes, index, rule) {
                self.persist_routes();
            }
            return;
        }
        self.change_profile_settings(owner, |settings| {
            insert_route(&mut settings.link_routes, index, rule)
                .then(|| SettingsChange::LinkRoutes(settings.link_routes.clone()))
        });
    }

    pub(super) fn link_destination(&self, url: &str) -> Option<&str> {
        let host = elaris_core::permissions::PermissionStore::host(url)?;
        let host = host.trim_end_matches('.');
        self.settings
            .link_routes
            .iter()
            .find_map(|(pattern, space)| {
                let matches = pattern == "*"
                    || pattern == host
                    || pattern
                        .strip_prefix('.')
                        .is_some_and(|root| host == root || host.ends_with(pattern))
                    || pattern.strip_prefix("*.").is_some_and(|domain| {
                        host.strip_suffix(domain)
                            .is_some_and(|prefix| prefix.ends_with('.'))
                    });
                matches.then_some(space.as_str())
            })
    }

    /// Mini windows don't sync Spaces. Check the shared catalog before opening a full window
    /// for a rule whose destination may have been deleted.
    #[cfg(target_os = "linux")]
    pub(super) fn link_space(&self, url: &str) -> Option<Space> {
        let name = self.link_destination(url)?;
        let shared = self.session_shared();
        let sessions = shared.sessions();
        let spaces = match sessions.catalog.entries() {
            [] => self.browser.spaces().all(),
            entries => entries,
        };
        spaces.iter().find(|space| space.name == name).cloned()
    }

    /// False lets the caller open a mini window. A failed Space route still consumes the link.
    pub(super) fn route_external(&mut self, url: &str, tx: &mut Tx) -> bool {
        self.route_link(url, None, tx)
    }

    pub(super) fn route_link(&mut self, url: &str, resolved: Option<&Space>, tx: &mut Tx) -> bool {
        if !self.has_spaces() {
            return false;
        }
        self.sync_space_catalog();
        let Some(name) = resolved
            .map(|space| space.name.as_str())
            .or_else(|| self.link_destination(url))
        else {
            return false;
        };
        // Local IDs are window-specific. Only an unpublished Space needs the name fallback.
        let key = resolved.and_then(|target| target.catalog_id);
        let matches = |space: &&Space| match key {
            Some(key) => space.catalog_id == Some(key),
            None => space.name == name,
        };
        let destination = self.browser.spaces().all().iter().find(matches);
        let entry = self.browser.catalog.entries().iter().find(matches);
        let unavailable = |entry: &Space| {
            destination.is_none_or(|space| {
                space.catalog_id != entry.catalog_id
                    || space.profile != entry.profile
                    || space.default_container != entry.default_container
            })
        };
        if (key.is_some() && entry.is_none())
            || entry.is_some_and(unavailable)
            || resolved.is_some_and(unavailable)
        {
            self.toasts.show(tx, "This Space is unavailable");
            return true;
        }
        let Some(space) = destination else {
            return false;
        };
        self.open_in_space(space.id, url, tx);
        true
    }
}

/// Inserts `rule` near `index`, before the rule for every other site. False when its site already
/// has a rule.
fn insert_route(routes: &mut Vec<(String, String)>, index: usize, rule: (String, String)) -> bool {
    if routes.iter().any(|(key, _)| *key == rule.0) {
        return false;
    }
    let end = routes
        .iter()
        .position(|(key, _)| key == "*")
        .unwrap_or(routes.len());
    routes.insert(index.min(end), rule);
    true
}

fn valid_domain(domain: &str) -> bool {
    domain.len() <= 253
        && domain.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_mini_window_only_requests_a_full_window_for_an_existing_space() {
        let mut regular = AppState::new(Some("start.example"));
        let mut mini = regular.empty_related_window().unwrap();
        mini.make_mini();
        mini.settings.link_routes = vec![
            ("route.example".into(), "Space 1".into()),
            ("work.example".into(), "Work".into()),
        ];
        assert!(mini.link_space("https://route.example/").is_some());
        assert!(mini.link_space("https://work.example/").is_none());
        assert!(mini.link_space("https://unmatched.example/").is_none());
        regular
            .browser
            .create_space("Work", None, None, ProfileId::DEFAULT)
            .unwrap();
        regular.publish_spaces();
        assert!(mini.link_space("https://work.example/").is_some());
        crate::app::unregister_window(mini.window_id);
        crate::app::unregister_window(regular.window_id);
    }

    #[test]
    fn routes_external_web_links_by_order_and_exact_domain_boundaries() {
        let mut state = AppState::new(Some("start.example"));
        let work = state
            .browser
            .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
            .unwrap();
        let mut tx = elaris_ui::Tx::default();
        assert!(!state.route_external("https://github.com/", &mut tx));
        for (host, space, scope) in [
            ("github.com", "", "*."),
            ("API.github.com", "Work", ""),
            ("github.com", "Work", ""),
        ] {
            state.route_editor.input.replace_text(host);
            state.route_editor.space = space.to_owned();
            state.route_editor.scope = scope;
            state.save_link_route();
        }
        assert_eq!(state.link_destination("https://api.github.com"), Some(""));
        state.move_route_up("api.github.com");
        assert!(state.route_external("https://API.github.com:443/docs", &mut tx));
        assert_eq!(state.browser.active_space(), work);
        assert_eq!(
            state.browser.active_tab().unwrap().url,
            "https://API.github.com:443/docs"
        );
        for url in [
            "https://notgithub.com",
            "https://github.com.evil.test",
            "https://github.com@evil.test",
        ] {
            assert!(!state.route_external(url, &mut tx));
        }
        state.browser.delete_space(work).unwrap();
        assert!(!state.route_external("https://github.com/", &mut tx));
        let mut private = AppState::new_private_window();
        private.settings.link_routes = state.settings.link_routes.clone();
        assert!(!private.route_external("https://github.com/", &mut tx));
    }

    #[test]
    fn rule_editor_accepts_urls_edits_in_place_and_rejects_duplicates() {
        let mut state = AppState::new(Some("start.example"));
        let mut tx = elaris_ui::Tx::default();
        state.set_default_link_space("Work".into());
        state
            .route_editor
            .input
            .replace_text("https://GitHub.com:443/org/repo?q=1");
        state.route_editor.scope = ".";
        state.save_link_route();
        for url in ["https://github.com", "https://docs.github.com"] {
            assert_eq!(state.link_destination(url), Some(""));
        }
        assert_eq!(
            state.link_destination("https://notgithub.com"),
            Some("Work")
        );
        state.route_editor.scope = ".";
        for invalid in [
            "github.com",
            "https://user@other.test",
            "not a website",
            "file:///docs",
        ] {
            state.route_editor.input.replace_text(invalid);
            assert!(state.route_pattern().is_err());
        }
        state.edit_link_route(Some(".github.com"), &mut tx);
        assert_eq!(state.route_editor.input.text, "github.com");
        state.route_editor.scope = "";
        state.save_link_route();
        assert_eq!(
            state.link_destination("https://docs.github.com"),
            Some("Work")
        );
        state.remove_route("github.com", &mut tx);
        let toast = state.toasts.shown.last().unwrap().id;
        crate::toast::Toasts::run_action(&mut state, toast, &mut tx);
        assert_eq!(state.link_destination("https://github.com"), Some(""));
    }
}
