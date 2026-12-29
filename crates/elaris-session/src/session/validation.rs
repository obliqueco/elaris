// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;

use super::{
    CONTAINERS_VERSION, PROFILES_VERSION, Session, SessionFavicon, SessionIdentity, SessionSplit,
};
use crate::spaces::MAX_SPACES;

impl Session {
    pub fn is_supported(&self) -> bool {
        let valid_owners = match self.version {
            1..PROFILES_VERSION => self.has_valid_legacy_owners(),
            PROFILES_VERSION if self.contexts.is_empty() => self.has_valid_owners(None),
            CONTAINERS_VERSION if self.contexts.len() == self.tabs.len() => {
                self.has_valid_owners(Some(&self.contexts))
            }
            _ => false,
        };
        valid_owners
            && (self.tabs.is_empty() || self.active_tab < self.tabs.len())
            && self
                .split
                .iter()
                .chain(&self.parked_splits)
                .all(|split| split.is_valid(self.tabs.len()))
            && self.tabs.iter().all(|tab| {
                tab.favicon.as_deref().is_none_or(SessionFavicon::is_valid)
                    && tab.pinned_page.as_ref().is_none_or(|page| {
                        page.favicon.as_deref().is_none_or(SessionFavicon::is_valid)
                    })
            })
    }

    fn has_valid_legacy_owners(&self) -> bool {
        self.favourite_profiles.is_empty()
            && self.favourite_spaces.is_empty()
            && self.tab_profiles.is_empty()
            && self.contexts.is_empty()
            && self
                .identity
                .is_none_or(|owner| owner.profile != 0 && owner.container != 0)
            && self.spaces.iter().all(|space| {
                space.profile.is_none()
                    && space.default_container.is_none()
                    && space.tabs.iter().all(|index| *index < self.tabs.len())
            })
            && self.favourites.iter().all(|index| *index < self.tabs.len())
            && self.pinned.iter().all(|index| *index < self.tabs.len())
            && (self.pinned.is_empty() || {
                let favourites: HashSet<_> = self.favourites.iter().copied().collect();
                self.pinned.iter().all(|index| !favourites.contains(index))
            })
    }

    /// A version 7 session names a profile for every space and favourite, lists each favourite
    /// once and every other tab in exactly one space, keeps either no favourite or each one's
    /// entry in `favourite_spaces`, names other tabs' own profiles only for
    /// tabs it has, and puts folders in its spaces. More spaces than a window holds would leave
    /// some tabs in the wrong space.
    fn has_valid_owners(&self, contexts: Option<&[SessionIdentity]>) -> bool {
        if !(1..=MAX_SPACES).contains(&self.spaces.len())
            || self.identity.is_some()
            || self.favourite_profiles.len() != self.favourites.len()
            || !self.favourite_spaces.is_empty()
                && self.favourite_spaces.len() != self.favourites.len()
        {
            return false;
        }
        let valid_owner = |index: usize, profile: u64| {
            profile != 0
                && contexts.is_none_or(|contexts| {
                    let context = contexts[index];
                    context.profile == profile && context.container != 0
                })
        };

        #[derive(Clone, Copy)]
        enum Listing {
            Missing,
            Favourite,
            Override,
            Space(u8),
        }
        const { assert!(MAX_SPACES <= u8::MAX as usize) }
        let mut listed = vec![Listing::Missing; self.tabs.len()];
        let favourites = self
            .favourites
            .iter()
            .zip(&self.favourite_profiles)
            .map(|(&index, &profile)| (index, profile, Listing::Favourite));
        let overrides = self
            .tab_profiles
            .iter()
            .map(|(&index, &profile)| (index, profile, Listing::Override));
        for (index, profile, listing) in favourites.chain(overrides) {
            let Some(slot) = listed.get_mut(index) else {
                return false;
            };
            if !matches!(slot, Listing::Missing) || !valid_owner(index, profile) {
                return false;
            }
            *slot = listing;
        }
        for (position, space) in self.spaces.iter().enumerate() {
            let Some(profile) = space.profile.filter(|&profile| profile != 0) else {
                return false;
            };
            if space.id.raw() == 0
                || space.default_container == Some(0)
                || self.spaces[..position]
                    .iter()
                    .any(|other| other.id == space.id)
            {
                return false;
            }
            let position = position as u8;
            for &index in &space.tabs {
                let Some(slot) = listed.get_mut(index) else {
                    return false;
                };
                match *slot {
                    Listing::Missing if valid_owner(index, profile) => {}
                    Listing::Override => {}
                    Listing::Space(previous) if previous == position => continue,
                    _ => return false,
                }
                *slot = Listing::Space(position);
            }
        }
        listed
            .iter()
            .all(|slot| matches!(slot, Listing::Favourite | Listing::Space(_)))
            && self
                .pinned
                .iter()
                .all(|&index| matches!(listed.get(index), Some(Listing::Space(_))))
            && self.folders.iter().all(|folder| {
                folder
                    .space
                    .is_none_or(|id| self.spaces.iter().any(|space| space.id == id))
            })
    }
}

impl SessionSplit {
    pub(super) fn is_valid(&self, tabs: usize) -> bool {
        self.additional.len() + 2 <= crate::split::MAX_PANES
            && self.left < tabs
            && self.right < tabs
            && self.left != self.right
            && self.additional.iter().all(|index| *index < tabs)
            && !self.additional.contains(&self.left)
            && !self.additional.contains(&self.right)
            && self
                .additional
                .iter()
                .enumerate()
                .all(|(i, index)| !self.additional[i + 1..].contains(index))
            && (self.rows.is_empty()
                || (!self.rows.contains(&0)
                    && self
                        .rows
                        .iter()
                        .try_fold(0usize, |sum, row| sum.checked_add(*row))
                        == Some(self.additional.len() + 2)))
            && self.layout().is_some()
    }
}

impl SessionFavicon {
    fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && usize::try_from(self.width)
                .ok()
                .and_then(|width| {
                    usize::try_from(self.height)
                        .ok()
                        .and_then(|height| width.checked_mul(height))
                })
                .and_then(|pixels| pixels.checked_mul(4))
                == Some(self.rgba.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_validation_rejects_duplicate_additional_indices_and_excess_panes() {
        let valid = SessionSplit {
            left: 0,
            right: 1,
            additional: vec![2, 3],
            ratio: Some(5000),
            dividers: Vec::new(),
            rows: Vec::new(),
        };
        assert!(valid.is_valid(4));

        let duplicate = SessionSplit {
            additional: vec![2, 2],
            ..valid.clone()
        };
        assert!(!duplicate.is_valid(4));

        let too_many = SessionSplit {
            additional: (2..=crate::split::MAX_PANES).collect(),
            ..valid
        };
        assert!(!too_many.is_valid(crate::split::MAX_PANES + 2));
    }
}
