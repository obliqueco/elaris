// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::sync::Arc;

use elaris_bookmark_import::{BrowserProfile, BrowserSpace, TabKind, restore_roots};
use elaris_session::spaces::MAX_SPACES;
use elaris_ui::Tx;

use super::{AppState, IncomingTab, Loaded, Report, TabSection, Tally};
use crate::profiles::ProfileServices;

pub(super) type Destinations = HashMap<String, Arc<ProfileServices>>;

fn name(browser: &str, profile: &BrowserProfile) -> String {
    let clean: String = profile
        .name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    if clean.is_empty() || clean == "Default" {
        browser.to_owned()
    } else {
        clean
    }
}

impl AppState {
    pub(super) fn apply_migration(&mut self, mut data: Loaded, tx: &mut Tx) {
        let Some(mut migration) = data.migration.take() else {
            return;
        };
        if !self.has_spaces() || !self.at_import_destination() {
            self.bookmark_import.fail(
                "Import again in the original, non-private window.".into(),
                false,
            );
            return;
        }
        if migration.profiles.is_empty() {
            self.apply_import(data, tx);
            return;
        }
        let Some(destinations) = data.destinations.take() else {
            let Some(host) = crate::profiles::opened() else {
                self.bookmark_import
                    .fail("Elaris couldn’t open storage for the import.".into(), false);
                return;
            };
            self.bookmark_import.work.request(data, move |mut data| {
                let mut destinations = Destinations::new();
                if migration.profiles.len() > MAX_SPACES {
                    data.report.missing_profiles();
                    data.report.warnings.push(format!(
                        "Only the first {MAX_SPACES} profiles were imported."
                    ));
                    migration.profiles.truncate(MAX_SPACES);
                }
                for profile in &migration.profiles {
                    let source = format!("{}:{}", data.name, profile.key);
                    let services = host
                        .imported_profile(&name(&data.name, profile), &source)
                        .and_then(|id| host.services(id));
                    if let Ok(services) = services {
                        if !services.storage().startup_data_applied() {
                            let _ = services.storage().flush_on_close();
                        }
                        destinations.insert(profile.key.clone(), services);
                    }
                }
                data.destinations = Some(destinations);
                data.migration = Some(migration);
                Ok(data)
            });
            return;
        };
        self.sync_profile_directory();
        let mut writes = Vec::new();
        let mut owners = HashMap::new();
        let expected = migration.profiles.len();
        for profile in migration.profiles {
            let Some(services) = destinations.get(&profile.key) else {
                continue;
            };
            let Some(id) = self.represent_profile(services.id().raw()) else {
                continue;
            };
            owners.insert(profile.key.clone(), (id, name(&data.name, &profile)));
            if !profile.history.is_empty()
                || !profile.bookmarks.bar.is_empty()
                || !profile.bookmarks.other.is_empty()
            {
                writes.push((services.clone(), profile));
            }
        }
        data.report.profiles = owners.len();
        if owners.len() != expected {
            data.report.missing_profiles();
            data.report
                .warnings
                .push("Some profiles couldn’t be opened.".into());
        }
        self.apply_startup_data();
        let mut numbers = HashMap::new();
        let mut full = false;
        for space in migration.spaces.drain(..) {
            let Some((profile, name)) = owners.get(&space.profile) else {
                continue;
            };
            let number = numbers.entry(*profile).or_insert(0);
            *number += 1;
            let title = if !space.name.trim().is_empty() {
                space.name.clone()
            } else if *number == 1 {
                name.clone()
            } else {
                format!("{name} · Window {number}")
            };
            let Some(id) = self
                .browser
                .import_space(*profile, space.key.clone(), &title)
            else {
                full = true;
                continue;
            };
            self.restore_space(space, id, &mut data.report);
        }
        if full {
            data.report.tabs.incomplete = true;
            data.report.warnings.push(format!(
                "This window holds {MAX_SPACES} spaces. Some spaces weren’t imported."
            ));
        }
        if writes.is_empty() {
            self.apply_import(data, tx);
        } else {
            self.bookmark_import
                .save(data, move || Ok(save_profiles(writes)));
        }
    }

    fn restore_space(
        &mut self,
        space: BrowserSpace,
        id: elaris_session::spaces::SpaceId,
        report: &mut Report,
    ) {
        let count = space.tabs.len();
        let pages = space
            .tabs
            .into_iter()
            .map(|page| {
                let section = match page.kind {
                    TabKind::Favourite => TabSection::Favourite,
                    TabKind::Pinned => TabSection::Pinned,
                    TabKind::Regular => TabSection::Regular,
                };
                IncomingTab { section, page }
            })
            .collect();
        let added = self.browser.append_in_space(id, pages, true);
        report.tabs.absorb(Tally::of(added, count - added));
        report.spaces += 1;
    }
}

fn save_profiles(writes: Vec<(Arc<ProfileServices>, BrowserProfile)>) -> Report {
    let mut report = Report::default();
    let now = super::super::bookmarks::now();
    for (services, profile) in writes {
        let storage = services.storage();
        if !profile.bookmarks.bar.is_empty() || !profile.bookmarks.other.is_empty() {
            let list = services.shared().bookmarks(true);
            match list.import(Some(storage), |tree| {
                restore_roots(tree, &profile.bookmarks, now)
            }) {
                Ok(summary) => {
                    let saved = Tally::of(summary.added, summary.skipped);
                    report.bookmarks.absorb(saved);
                }
                Err(reason) => {
                    report.bookmarks.incomplete = true;
                    report
                        .warnings
                        .push(format!("Couldn’t save bookmarks. {reason}"));
                }
            }
        }
        if !profile.history.is_empty() {
            let count = profile.history.len();
            let visits = profile
                .history
                .into_iter()
                .map(|v| (v.url, v.title, v.last_visited, v.visit_count))
                .collect();
            match storage.history().import(visits) {
                Ok(added) => {
                    let saved = Tally::of(added, count.saturating_sub(added));
                    report.history.absorb(saved);
                }
                Err(_) => {
                    report.history.incomplete = true;
                    report.warnings.push("Couldn’t save history.".into());
                }
            }
        }
    }
    report
}
