// SPDX-License-Identifier: GPL-3.0-only

//! The containers that a person let each extension work in, beside the ordinary one: the default
//! container of the default profile, where every extension works without being listed here.

use crate::context::{ContainerId, ContextKey, ProfileId};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtensionAccess(BTreeSet<Grant>);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Grant {
    pub(crate) extension: String,
    pub(crate) profile: u64,
    pub(crate) container: u64,
}

impl Grant {
    fn is_for(&self, profile: ProfileId, container: ContainerId) -> bool {
        (self.profile, self.container) == (profile.raw(), container.raw())
    }

    /// The grant that a person may have, by its saved numbers.
    pub(crate) fn saved(extension: &str, profile: u64, container: u64) -> Option<Self> {
        let key = ContextKey::Persistent(
            ProfileId::from_raw(profile)?,
            ContainerId::from_raw(container)?,
        );
        let valid = !extension.is_empty() && !extension.contains(['\n', '\0']);
        (valid && key != ContextKey::DEFAULT).then(|| Self {
            extension: extension.to_owned(),
            profile,
            container,
        })
    }
}

impl ExtensionAccess {
    pub(crate) fn new(grants: impl IntoIterator<Item = Grant>) -> Self {
        Self(grants.into_iter().collect())
    }

    pub(crate) fn grants(&self) -> impl Iterator<Item = &Grant> {
        self.0.iter()
    }

    /// Turns `extension` on or off for a container. Returns whether anything changed, which it never
    /// does for the ordinary container.
    pub fn set(
        &mut self,
        extension: &str,
        profile: ProfileId,
        container: ContainerId,
        on: bool,
    ) -> bool {
        let Some(grant) = Grant::saved(extension, profile.raw(), container.raw()) else {
            return false;
        };
        if on {
            self.0.insert(grant)
        } else {
            self.0.remove(&grant)
        }
    }

    /// Whether `extension` works in a container.
    pub fn allows(&self, extension: &str, profile: ProfileId, container: ContainerId) -> bool {
        ContextKey::Persistent(profile, container) == ContextKey::DEFAULT
            || self
                .extensions_in(profile, container)
                .any(|id| id == extension)
    }

    /// Whether any extension may work in a container.
    pub fn any(&self, profile: ProfileId, container: ContainerId) -> bool {
        ContextKey::Persistent(profile, container) == ContextKey::DEFAULT
            || self.extensions_in(profile, container).next().is_some()
    }

    /// The extensions turned on for a container. Nothing for the ordinary one, which has them all.
    pub fn extensions_in(
        &self,
        profile: ProfileId,
        container: ContainerId,
    ) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(move |grant| grant.is_for(profile, container))
            .map(|grant| grant.extension.as_str())
    }

    /// Returns whether anything changed, as the two below.
    pub fn forget_extension(&mut self, extension: &str) -> bool {
        self.forget(|grant| grant.extension == extension)
    }

    pub fn forget_container(&mut self, profile: ProfileId, container: ContainerId) -> bool {
        self.forget(|grant| grant.is_for(profile, container))
    }

    pub fn forget_profile(&mut self, profile: ProfileId) -> bool {
        self.forget(|grant| grant.profile == profile.raw())
    }

    fn forget(&mut self, gone: impl Fn(&Grant) -> bool) -> bool {
        let before = self.0.len();
        self.0.retain(|grant| !gone(grant));
        self.0.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(profile: u64, container: u64) -> (ProfileId, ContainerId) {
        (
            ProfileId::from_raw(profile).unwrap(),
            ContainerId::from_raw(container).unwrap(),
        )
    }

    #[test]
    fn a_grant_reaches_only_its_extension_and_container() {
        let mut access = ExtensionAccess::default();
        let (profile, work) = site(1, 2);
        assert!(!access.any(profile, work));
        assert!(access.set("a@x", profile, work, true));
        assert!(!access.set("a@x", profile, work, true));
        assert!(access.allows("a@x", profile, work) && access.any(profile, work));
        assert!(!access.allows("b@x", profile, work));
        for (profile, container) in [site(1, 3), site(2, 1), site(2, 2)] {
            assert!(!access.allows("a@x", profile, container));
            assert!(!access.any(profile, container));
        }
        assert!(access.set("a@x", profile, work, false));
        assert!(!access.any(profile, work));
    }

    #[test]
    fn the_ordinary_container_always_has_every_extension() {
        let mut access = ExtensionAccess::default();
        let (profile, container) = site(1, 1);
        assert!(!access.set("a@x", profile, container, false));
        assert!(access.allows("a@x", profile, container) && access.any(profile, container));
        assert_eq!(access.extensions_in(profile, container).count(), 0);
    }

    #[test]
    fn removals_forget_only_their_own_grants() {
        let mut all = ExtensionAccess::default();
        for (extension, profile, container) in
            [("a@x", 1, 2), ("b@x", 1, 2), ("a@x", 2, 1), ("a@x", 2, 2)]
        {
            let (profile, container) = site(profile, container);
            assert!(all.set(extension, profile, container, true));
        }
        let left = |forget: &dyn Fn(&mut ExtensionAccess) -> bool| {
            let mut access = all.clone();
            assert!(forget(&mut access));
            assert!(!forget(&mut access));
            access
                .grants()
                .map(|grant| (grant.extension.clone(), grant.profile, grant.container))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            left(&|access| access.forget_extension("a@x")),
            [("b@x".into(), 1, 2)]
        );
        let (profile, container) = site(2, 1);
        assert_eq!(
            left(&|access| access.forget_container(profile, container)),
            [
                ("a@x".into(), 1, 2),
                ("a@x".into(), 2, 2),
                ("b@x".into(), 1, 2)
            ]
        );
        assert_eq!(
            left(&|access| access.forget_profile(profile)),
            [("a@x".into(), 1, 2), ("b@x".into(), 1, 2)]
        );
    }
}
