// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Arc;

use elaris_core::context::ProfileId;
use elaris_core::permissions::{PermissionKind, PermissionState};

use super::{ProfileServices, ProfileShared};
use crate::storage::Storage;

/// A lasting answer to a page's permission prompt, on its way to the engine with the reply. The
/// engine keeps it once the page's document has taken the reply. Dropped before that, it changes
/// nothing. It holds the page's profile open, so the tab and its window can close meanwhile.
pub(crate) struct PermissionAnswer {
    profile: ProfileId,
    origin: String,
    kind: PermissionKind,
    state: PermissionState,
    /// The user's own changes of this decision when they answered.
    changes: u64,
    shared: Arc<ProfileShared>,
    // Before the services, which wait for the storage's writes as they drop.
    storage: Option<Arc<Storage>>,
    _services: Option<Arc<ProfileServices>>,
}

impl PermissionAnswer {
    pub(crate) fn new(
        profile: ProfileId,
        (origin, kind): (String, PermissionKind),
        state: PermissionState,
        shared: Arc<ProfileShared>,
        storage: Option<Arc<Storage>>,
        services: Option<Arc<ProfileServices>>,
    ) -> Self {
        Self {
            profile,
            changes: shared.permission_changes(&origin, kind),
            origin,
            kind,
            state,
            shared,
            storage,
            _services: services,
        }
    }

    /// Makes the answer the profile's decision and saves it, unless the site or the permission's
    /// default was decided since the page asked. Returns what the profile holds now.
    #[cfg_attr(not(any(test, feature = "ladybird-bridge")), allow(dead_code))]
    pub(crate) fn keep(&self) -> PermissionState {
        let (origin, kind, state) = (self.origin.as_str(), self.kind, self.state);
        self.shared.edit_permissions(|shared| {
            let unchanged = shared.changes_of(origin, kind) == self.changes;
            if unchanged && shared.store.prompts(origin, kind) {
                shared.store.set(origin, kind, state);
                // Queued under the lock, so a later change is also saved later.
                if let Some(storage) = &self.storage
                    && let Err(error) = storage.save_permission(origin.to_owned(), kind, state)
                {
                    elaris_core::log::error!("storage", "cannot save a site permission: {error}");
                }
            }
            shared.store.state(origin, kind)
        })
    }

    #[cfg(feature = "ladybird-bridge")]
    pub(crate) fn profile(&self) -> ProfileId {
        self.profile
    }

    #[cfg(feature = "ladybird-bridge")]
    pub(crate) fn site(&self) -> (&str, PermissionKind) {
        (&self.origin, self.kind)
    }

    #[cfg(feature = "ladybird-bridge")]
    pub(crate) fn shared(&self) -> &Arc<ProfileShared> {
        &self.shared
    }
}

impl std::fmt::Debug for PermissionAnswer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PermissionAnswer")
            .field("profile", &self.profile)
            .field("origin", &self.origin)
            .field("kind", &self.kind)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// Each answer is given once, so it equals only itself.
impl PartialEq for PermissionAnswer {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
