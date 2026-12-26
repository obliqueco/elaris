// SPDX-License-Identifier: GPL-3.0-only

//! Spaces: named groups of pinned and regular tabs inside a window, each with its own colour
//! and profile. Several spaces may share a profile; its cookies, storage and history are
//! what the space's tabs browse with. Favourites belong to a profile, not a space.

use serde::{Deserialize, Serialize};

/// The longest a space's name may be, in characters.
pub const MAX_NAME_CHARS: usize = 60;
/// The most spaces a window holds, so the switcher stays usable.
pub const MAX_SPACES: usize = 16;
/// The registry's raw number for the default profile, which every space from before profiles
/// belongs to.
pub const DEFAULT_PROFILE: u64 = 1;

/// A space's identity within a window: stable for as long as the space exists, and never reused
/// while the window lives, so a stale id can only miss.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct SpaceId(pub(crate) u64);

impl SpaceId {
    /// The space every window starts with, and the one tabs from before spaces belong to.
    pub const FIRST: Self = Self(1);

    pub fn raw(self) -> u64 {
        self.0
    }
}

/// How a space is named and drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The search provider this space searches with, by its settings key. Unset follows the
    /// browser's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_engine: Option<String>,
    /// The profile the space's tabs browse with, as the registry's raw number. Never zero.
    pub profile: u64,
}

/// A window's spaces in the order the switcher shows them. Never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spaces {
    list: Vec<Space>,
    next: Option<u64>,
}

impl Default for Spaces {
    fn default() -> Self {
        Self::starting_in(DEFAULT_PROFILE)
    }
}

pub(crate) fn default_name(number: usize) -> String {
    format!("Space {number}")
}

/// `name` trimmed and cut to [`MAX_NAME_CHARS`].
fn clean(name: &str) -> String {
    name.trim().chars().take(MAX_NAME_CHARS).collect()
}

impl Spaces {
    /// The one space a new window starts with, browsing with `profile`.
    pub fn starting_in(profile: u64) -> Self {
        Self {
            list: vec![Space {
                id: SpaceId::FIRST,
                name: default_name(1),
                color: None,
                search_engine: None,
                profile,
            }],
            next: Some(SpaceId::FIRST.0 + 1),
        }
    }

    /// Spaces read from a saved session: ones with a repeated id are dropped, blank names get a
    /// default, and a list with nothing usable becomes the default one.
    pub fn from_saved(saved: impl IntoIterator<Item = Space>) -> Self {
        let mut list: Vec<Space> = Vec::new();
        for mut space in saved {
            if space.id.0 == 0 || space.profile == 0 || list.iter().any(|kept| kept.id == space.id)
            {
                continue;
            }
            space.name = clean(&space.name);
            if space.name.is_empty() {
                space.name = default_name(list.len() + 1);
            }
            list.push(space);
            if list.len() == MAX_SPACES {
                break;
            }
        }
        if list.is_empty() {
            Self::default()
        } else {
            let next = list
                .iter()
                .map(|space| space.id.0)
                .max()
                .unwrap_or(0)
                .checked_add(1);
            Self { list, next }
        }
    }

    pub fn all(&self) -> &[Space] {
        &self.list
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn first(&self) -> SpaceId {
        self.list[0].id
    }

    pub fn get(&self, id: SpaceId) -> Option<&Space> {
        self.list.iter().find(|space| space.id == id)
    }

    pub fn contains(&self, id: SpaceId) -> bool {
        self.get(id).is_some()
    }

    pub fn index_of(&self, id: SpaceId) -> Option<usize> {
        self.list.iter().position(|space| space.id == id)
    }

    pub fn can_create(&self) -> bool {
        self.list.len() < MAX_SPACES && self.next.is_some()
    }

    /// Identity a draft will keep when it joins this list.
    pub fn next_id(&self) -> Option<SpaceId> {
        self.can_create().then_some(SpaceId(self.next?))
    }

    /// Adds a space browsing with `profile` after the others. A blank name takes the next
    /// default one. `None` at the limit.
    pub fn create(
        &mut self,
        name: &str,
        color: Option<String>,
        search_engine: Option<String>,
        profile: u64,
    ) -> Option<SpaceId> {
        if profile == 0 {
            return None;
        }
        let id = self.next_id()?;
        self.next = id.0.checked_add(1);
        let mut name = clean(name);
        if name.is_empty() {
            name = default_name(self.list.len() + 1);
        }
        self.list.push(Space {
            id,
            name,
            color,
            search_engine,
            profile,
        });
        Some(id)
    }

    /// The profile the space `id` browses with.
    pub fn profile_of(&self, id: SpaceId) -> Option<u64> {
        self.get(id).map(|space| space.profile)
    }

    /// Whether anything changed. Zero is no profile and is refused.
    pub fn set_profile(&mut self, id: SpaceId, profile: u64) -> bool {
        match self.list.iter_mut().find(|space| space.id == id) {
            Some(space) if profile != 0 && space.profile != profile => {
                space.profile = profile;
                true
            }
            _ => false,
        }
    }

    /// Whether anything changed. A blank name leaves the old one.
    pub fn rename(&mut self, id: SpaceId, name: &str) -> bool {
        let name = clean(name);
        match self.list.iter_mut().find(|space| space.id == id) {
            Some(space) if !name.is_empty() && space.name != name => {
                space.name = name;
                true
            }
            _ => false,
        }
    }

    /// Sets the provider `id` searches with, or none to follow the browser's. Whether anything
    /// changed.
    pub fn set_search_engine(&mut self, id: SpaceId, engine: Option<String>) -> bool {
        match self.list.iter_mut().find(|space| space.id == id) {
            Some(space) if space.search_engine != engine => {
                space.search_engine = engine;
                true
            }
            _ => false,
        }
    }

    /// Removes a space, and refuses the last one: a window always has somewhere for its tabs.
    pub fn remove(&mut self, id: SpaceId) -> bool {
        if self.list.len() < 2 {
            return false;
        }
        let before = self.list.len();
        self.list.retain(|space| space.id != id);
        self.list.len() != before
    }

    /// Moves a space to `index`, clamped. Whether the order changed.
    pub fn move_to(&mut self, id: SpaceId, index: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let to = index.min(self.list.len() - 1);
        if from == to {
            return false;
        }
        let space = self.list.remove(from);
        self.list.insert(to, space);
        true
    }

    /// The space `offset` places from `id`, or `None` past either end: switching does not wrap.
    pub fn neighbour(&self, id: SpaceId, offset: isize) -> Option<SpaceId> {
        let target = self.index_of(id)?.checked_add_signed(offset)?;
        self.list.get(target).map(|space| space.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_starts_with_one_space() {
        let spaces = Spaces::default();
        assert_eq!(spaces.len(), 1);
        assert_eq!(spaces.first(), SpaceId::FIRST);
    }

    #[test]
    fn created_spaces_get_new_ids_in_order() {
        let mut spaces = Spaces::default();
        let work = spaces
            .create("  Work  ", Some("blue".into()), None, 1)
            .unwrap();
        let blank = spaces.create("   ", None, None, 1).unwrap();
        assert_ne!(work, blank);
        assert_eq!(spaces.get(work).unwrap().name, "Work");
        assert_eq!(spaces.get(blank).unwrap().name, "Space 3");
        assert_eq!(spaces.index_of(blank), Some(2));
    }

    #[test]
    fn names_are_cut_to_the_limit() {
        let mut spaces = Spaces::default();
        let id = spaces.create(&"é".repeat(200), None, None, 1).unwrap();
        assert_eq!(spaces.get(id).unwrap().name.chars().count(), MAX_NAME_CHARS);
    }

    #[test]
    fn the_count_is_limited() {
        let mut spaces = Spaces::default();
        while spaces.create("x", None, None, 1).is_some() {}
        assert_eq!(spaces.len(), MAX_SPACES);
        assert!(!spaces.can_create());
    }

    #[test]
    fn the_last_space_cannot_be_removed() {
        let mut spaces = Spaces::default();
        assert!(!spaces.remove(SpaceId::FIRST));
        let second = spaces.create("Two", None, None, 1).unwrap();
        assert!(spaces.remove(SpaceId::FIRST));
        assert_eq!(spaces.first(), second);
        assert!(!spaces.remove(second));
        assert!(!spaces.remove(SpaceId::FIRST));
    }

    #[test]
    fn a_removed_space_id_stays_unused() {
        let mut spaces = Spaces::default();
        spaces.create("Two", None, None, 1).unwrap();
        let three = spaces.create("Three", None, None, 1).unwrap();
        spaces.remove(three);
        let four = spaces.create("Four", None, None, 1).unwrap();
        assert!(four > three);
    }

    #[test]
    fn exhausted_space_ids_do_not_wrap() {
        let mut spaces = Spaces::default();
        spaces.list[0].id = SpaceId(u64::MAX);
        let mut restored = Spaces::from_saved(spaces.list);
        assert!(!restored.can_create());
        assert!(restored.create("Two", None, None, 1).is_none());
    }

    #[test]
    fn neighbours_stop_at_the_ends() {
        let mut spaces = Spaces::default();
        let two = spaces.create("Two", None, None, 1).unwrap();
        assert_eq!(spaces.neighbour(SpaceId::FIRST, 1), Some(two));
        assert_eq!(spaces.neighbour(SpaceId::FIRST, -1), None);
        assert_eq!(spaces.neighbour(two, 1), None);
        assert_eq!(spaces.neighbour(two, -1), Some(SpaceId::FIRST));
    }

    #[test]
    fn reordering_clamps_and_reports_changes() {
        let mut spaces = Spaces::default();
        let two = spaces.create("Two", None, None, 1).unwrap();
        assert!(spaces.move_to(SpaceId::FIRST, 99));
        assert_eq!(spaces.first(), two);
        assert!(!spaces.move_to(SpaceId::FIRST, 99));
    }

    #[test]
    fn renaming_ignores_blank_and_unchanged_names() {
        let mut spaces = Spaces::default();
        assert!(!spaces.rename(SpaceId::FIRST, "  "));
        assert!(!spaces.rename(SpaceId::FIRST, "Space 1"));
        assert!(spaces.rename(SpaceId::FIRST, "Home"));
        assert!(!spaces.rename(SpaceId(99), "Nope"));
    }

    #[test]
    fn saved_spaces_are_repaired() {
        let saved = |id, name: &str| Space {
            id: SpaceId(id),
            name: name.into(),
            color: None,
            search_engine: None,
            profile: 1,
        };
        let no_profile = Space {
            profile: 0,
            ..saved(3, "none")
        };
        let spaces =
            Spaces::from_saved([saved(0, "zero"), saved(2, " "), saved(2, "dup"), no_profile]);
        assert_eq!(spaces.len(), 1);
        assert_eq!(spaces.all()[0].name, "Space 1");
        assert_eq!(Spaces::from_saved([]), Spaces::default());
    }
}
