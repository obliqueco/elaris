// SPDX-License-Identifier: GPL-3.0-only

//! Space definitions outlive windows. Only the window snapshot owns tabs and folders.

use crate::spaces::{Space, SpaceId, Spaces};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpaceCatalog {
    next: u64,
    entries: Vec<Space>,
    last_used: BTreeMap<u64, u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_in: Option<u64>,
}

impl SpaceCatalog {
    pub(crate) fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub(crate) fn valid(&self) -> bool {
        let mut owners = HashMap::new();
        self.entries.iter().all(|entry| {
            let Some(key) = entry.catalog_id else {
                return false;
            };
            key > 0
                && key <= self.next
                && entry.profile != 0
                && entry.default_container != Some(0)
                && !entry.name.trim().is_empty()
                && entry.name.chars().count() <= crate::spaces::MAX_NAME_CHARS
                && owners.insert(key, entry.profile).is_none()
        }) && self
            .last_used
            .iter()
            .all(|(&profile, &key)| owners.get(&key) == Some(&profile))
    }

    pub fn last_used(&self, profile: u64) -> Option<u64> {
        self.last_used.get(&profile).copied()
    }

    pub fn start_in(&self) -> Option<&Space> {
        let key = self.start_in?;
        self.entries
            .iter()
            .find(|entry| entry.catalog_id == Some(key))
    }

    pub fn set_start_in(&mut self, key: Option<u64>) {
        self.start_in = key.filter(|id| {
            self.entries
                .iter()
                .any(|entry| entry.catalog_id == Some(*id))
        });
    }

    pub fn entries(&self) -> &[Space] {
        &self.entries
    }

    fn uses_named_container(space: &Space) -> bool {
        space
            .default_container
            .is_some_and(|id| id != crate::SessionIdentity::DEFAULT.container)
    }

    pub fn container_spaces(&self) -> impl Iterator<Item = &Space> {
        self.entries
            .iter()
            .filter(|s| Self::uses_named_container(s))
    }

    /// A saved Space need not fit in any open window.
    pub fn reset_containers(&mut self) {
        for space in self
            .entries
            .iter_mut()
            .filter(|s| Self::uses_named_container(s))
        {
            space.default_container = None;
        }
    }

    pub fn was_deleted(&self, space: &Space) -> bool {
        space.catalog_id.is_some_and(|key| {
            key <= self.next
                && !self
                    .entries
                    .iter()
                    .any(|entry| entry.catalog_id == Some(key))
        })
    }

    /// Refresh metadata in place. An open window keeps its own tabs and their original owner.
    pub fn refresh(&self, spaces: &mut Spaces, available: impl Fn(u64) -> bool) -> bool {
        let before = spaces.clone();
        // Windows opened before the first edit share the untouched initial Space too.
        let profile = spaces.list[0].profile;
        if spaces.list[0].catalog_id.is_none() && *spaces == Spaces::starting_in(profile) {
            spaces.list[0].catalog_id = self
                .entries
                .iter()
                .find(|entry| entry.profile == profile && entry.id == SpaceId::FIRST)
                .and_then(|entry| entry.catalog_id);
        }
        for space in &mut spaces.list {
            if let Some(entry) = self
                .entries
                .iter()
                .find(|e| e.catalog_id == space.catalog_id && available(e.profile))
            {
                let id = space.id;
                space.clone_from(entry);
                space.id = id;
            }
        }
        spaces.list.sort_by_key(|s| {
            self.entries
                .iter()
                .position(|e| e.catalog_id == s.catalog_id)
                .unwrap_or(usize::MAX)
        });
        before != *spaces
    }

    pub fn uses_container(&self, profile: u64, container: u64) -> bool {
        self.entries
            .iter()
            .any(|e| e.profile == profile && e.default_container == Some(container))
    }

    pub(crate) fn forget_profile(&mut self, profile: u64) {
        self.entries.retain(|entry| entry.profile != profile);
        self.last_used.remove(&profile);
        self.set_start_in(self.start_in);
    }

    /// Compare with this window's last publication, never with another window's whole list.
    /// A late tab save must not undo a rename or resurrect a deleted entry.
    pub fn publish(&mut self, spaces: &mut Spaces, previous: Option<&Spaces>, active: SpaceId) {
        let before = previous.map_or(&[][..], Spaces::all);
        for old in before {
            if !spaces.contains(old.id) && old.catalog_id.is_some() {
                self.entries.retain(|e| e.catalog_id != old.catalog_id);
            }
        }
        // Clear a deleted or unknown key before allocating ids for new Spaces.
        self.set_start_in(self.start_in);
        for space in &mut spaces.list {
            let old = before.iter().find(|s| s.id == space.id);
            if space.catalog_id.is_none() {
                let Some(next) = self.next.checked_add(1) else {
                    continue;
                };
                self.next = next;
                space.catalog_id = Some(next);
                self.entries.push(space.clone());
            } else if let Some(old) = old
                && old != space
                && let Some(entry) = self
                    .entries
                    .iter_mut()
                    .find(|e| e.catalog_id == space.catalog_id)
            {
                if old.name != space.name {
                    entry.name.clone_from(&space.name);
                }
                if old.icon != space.icon {
                    entry.icon.clone_from(&space.icon);
                }
                if old.color != space.color {
                    entry.color.clone_from(&space.color);
                }
                if old.theme != space.theme {
                    entry.theme = space.theme;
                }
                if old.search_engine != space.search_engine {
                    entry.search_engine.clone_from(&space.search_engine);
                }
                if old.profile != space.profile || old.default_container != space.default_container
                {
                    entry.profile = space.profile;
                    entry.default_container = space.default_container;
                    entry.import_source.clone_from(&space.import_source);
                }
            }
        }
        if previous.is_some()
            && !before
                .iter()
                .map(|s| s.id)
                .eq(spaces.all().iter().map(|s| s.id))
        {
            let mut ordered = spaces
                .all()
                .iter()
                .filter_map(|space| {
                    self.entries
                        .iter()
                        .find(|e| e.catalog_id == space.catalog_id)
                        .cloned()
                })
                .collect::<Vec<_>>()
                .into_iter();
            for entry in &mut self.entries {
                if spaces
                    .all()
                    .iter()
                    .any(|s| s.catalog_id == entry.catalog_id)
                    && let Some(next) = ordered.next()
                {
                    *entry = next;
                }
            }
        }
        let exists = |profile, key| {
            self.entries
                .iter()
                .any(|entry| entry.profile == profile && entry.catalog_id == Some(key))
        };
        self.last_used.retain(|&profile, key| exists(profile, *key));
        if let Some(space) = spaces.get(active)
            && let Some(key) = space.catalog_id
            && exists(space.profile, key)
        {
            self.last_used.insert(space.profile, key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WindowSessions, read};
    use std::sync::Arc;

    #[test]
    fn an_unknown_start_id_cannot_select_a_later_space_or_invalidate_the_session() {
        let mut windows = WindowSessions::default();
        let catalog = Arc::make_mut(&mut windows.catalog);
        let mut spaces = Spaces::default();
        let first = spaces.first();
        catalog.publish(&mut spaces, None, first);
        catalog.start_in = Some(2);
        let saved = read(&windows.encode().unwrap()).unwrap();
        assert_eq!(saved.catalog.start_in(), None);
        assert_eq!(saved.catalog.last_used(1), Some(1));
        let mut catalog = Arc::unwrap_or_clone(saved.catalog);
        let before = spaces.clone();
        spaces.create("Other", None, None, 1).unwrap();
        catalog.publish(&mut spaces, Some(&before), first);
        assert_eq!(catalog.start_in(), None);
    }

    #[test]
    fn windows_can_reuse_local_ids_without_overwriting_another_layout() {
        let mut windows = WindowSessions::default();
        let catalog = Arc::make_mut(&mut windows.catalog);
        let mut first = Spaces::starting_in(1);
        let mut second = Spaces::starting_in(2);
        let id = first.first();
        first.rename(id, "Work");
        second.rename(id, "Home");
        second.set_default_container(id, Some(3));
        catalog.publish(&mut first, None, id);
        catalog.publish(&mut second, None, id);
        let stale = first.clone();
        first.rename(id, "Projects");
        catalog.publish(&mut first, Some(&stale), id);
        catalog.publish(&mut stale.clone(), Some(&stale), id);
        let saved = read(&windows.encode().unwrap()).unwrap();
        assert!(saved.windows.is_empty());
        assert_eq!(saved.catalog, windows.catalog);
        assert_eq!(saved.catalog.entries()[0].name, "Projects");
        assert_ne!(saved.catalog.last_used(1), saved.catalog.last_used(2));
        assert!(saved.catalog.uses_container(2, 3));
        assert!(!saved.catalog.uses_container(1, 3));
    }
}
