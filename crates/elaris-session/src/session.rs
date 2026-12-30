// SPDX-License-Identifier: GPL-3.0-only

//! Versioned session snapshots. File permissions and atomic writes belong to the storage worker.
use crate::SpaceCatalog;
use crate::folder_style::{FolderColor, FolderIcon};
use crate::internal::InternalPage;
use crate::spaces::{MAX_SPACES, Space, SpaceId, SpaceTheme, Spaces};
use crate::split::{MAX_PANES, Split};
use crate::tabs::{TabId, TabSection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::sync::Arc;

mod validation;

const SESSION_VERSION: u8 = 5;
/// Sessions that name the default profile of every space, the profile of every favourite and
/// of every other tab outside its space's. Each window and space can mix profiles.
const PROFILES_VERSION: u8 = 7;
const CONTAINERS_VERSION: u8 = 8;
/// A collection that holds the windows of every profile. Each profile's own session file is
/// read once, while the collection is still in the format before this one, and never again.
const COLLECTION_FORMAT: u8 = 2;
const LEGACY_COLLECTION_FORMAT: u8 = 1;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    version: u8,
    /// Saves share the list; a later snapshot can reuse each unchanged tab independently.
    pub tabs: Arc<Vec<Arc<SessionTab>>>,
    pub active_tab: usize,
    /// Positions in `tabs`, kept in sidebar order. Missing fields in version 1 mean regular tabs.
    #[serde(default)]
    pub favourites: Vec<usize>,
    /// Positions in `tabs`, kept in sidebar order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<SessionSplit>,
    /// Splits put away while another page was on screen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parked_splits: Vec<SessionSplit>,
    /// No tab is active: the window shows its blank page with every tab kept asleep or unseen.
    #[serde(default, skip_serializing_if = "is_showing_a_tab")]
    pub blank: bool,
    /// Tab folders in sidebar order. Metadata that does not parse is dropped, keeping the tabs.
    #[serde(
        default,
        deserialize_with = "lenient",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub folders: Vec<SessionFolder>,
    /// The profile and container the window's tabs belong to, as the registry's raw numbers.
    /// Left out for the default profile's default container, so sessions from before profiles
    /// read as that and its files stay readable by older builds. Never a runtime handle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    identity: Option<SessionIdentity>,
    /// The window's spaces in switcher order. Left out while the window has only the default
    /// one, so such sessions stay readable by older builds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<SessionSpace>,
    /// The space on screen, by id. Unset means the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_space: Option<SpaceId>,
    /// The profile of each favourite, matching `favourites` by position. Version 7 and later;
    /// older sessions' favourites belong to the identity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    favourite_profiles: Vec<u64>,
    /// The space each favourite is kept in while favourites are separate, matching `favourites`
    /// by position. Left out until one has a space, so such sessions stay readable by older
    /// builds. A space that is gone or has another profile counts as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    favourite_spaces: Vec<Option<SpaceId>>,
    /// The profile of each other tab whose profile is not its space's, by position in `tabs`.
    /// Version 7 and later.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tab_profiles: BTreeMap<usize, u64>,
    /// Version 8 records the complete owner for every tab, including ordinary tabs. A
    /// missing entry or changed Space owner must never silently select a different login.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    contexts: Vec<SessionIdentity>,
    /// The link an outside launch opened this window with, while the window still shows only
    /// that tab. A later launch of the same link replaces the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launched: Option<String>,
}

/// A space and the tabs in it, as positions in the session's tabs. Favourites belong to no
/// space. Before version 7 a tab listed nowhere belongs to the first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSpace {
    pub id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    import_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remembered_tab: Option<usize>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, alias = "icon", skip_serializing_if = "Option::is_none")]
    symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_engine: Option<String>,
    /// The registry's raw profile number. Required from version 7; older spaces take the
    /// session's identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_container: Option<u64>,
    #[serde(
        default,
        deserialize_with = "SpaceTheme::read",
        skip_serializing_if = "Option::is_none"
    )]
    pub theme: Option<SpaceTheme>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<usize>,
}

/// Raw registry numbers; both nonzero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionIdentity {
    pub profile: u64,
    pub container: u64,
}

impl SessionIdentity {
    /// The profile and container every session before profiles belonged to.
    pub const DEFAULT: Self = Self {
        profile: 1,
        container: 1,
    };
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionFolder {
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// Positions in the session's tabs of the tabs directly inside. Restoring skips ones it
    /// cannot use.
    pub tabs: Vec<usize>,
    /// The enclosing folder's position in the session's folders, which comes earlier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<usize>,
    /// The section; sessions from before nested folders leave it out and take it from the tabs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    /// Where the folder sits among its parent's entries. Restore uses it when none of the
    /// folder's tabs came back to place it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<usize>,
    /// The space it sits in. Unset in the first space, and in sessions from before spaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceId>,
    /// Unset draws the plain folder. An icon this build does not know reads as unset.
    #[serde(
        default,
        deserialize_with = "lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<FolderIcon>,
    /// Unset draws the folder in the interface's own colours. Unknown colours read as unset.
    #[serde(
        default,
        deserialize_with = "lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub color: Option<FolderColor>,
}

/// Reads a value that does not parse as its default, so a session from another build keeps its
/// tabs and only loses the metadata it cannot read.
pub(crate) fn lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionSplit {
    pub left: usize,
    pub right: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional: Vec<usize>,
    /// Older sessions stored one ratio for all rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<u16>,
    /// Row boundaries in ten-thousandths, indexed by the pane on their left.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dividers: Vec<u16>,
    /// How many panes each row holds, once arranged by hand; empty for an even grid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub favicon: Option<std::sync::Arc<SessionFavicon>>,
    /// Favourites and pinned tabs only. Sessions before version 5 pinned them where they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_page: Option<PinnedPage>,
    /// The name the user gave the tab, shown in place of `title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_title: Option<String>,
}

impl SessionTab {
    /// Forgets where the tab went since it was pinned.
    fn return_to_pinned_page(&mut self) {
        let home = self.pinned_page.get_or_insert_with(|| PinnedPage {
            url: self.url.clone(),
            title: self.title.clone(),
            favicon: self.favicon.clone(),
            landing: None,
        });
        home.landing = None;
        self.url.clone_from(&home.url);
        self.title.clone_from(&home.title);
        self.favicon.clone_from(&home.favicon);
    }
}

/// The page a favourite or pinned tab was pinned on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedPage {
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<std::sync::Arc<SessionFavicon>>,
    /// Where loading `url` last ended up when the site sent it elsewhere, as a home page sent to
    /// `/questions`. That address still counts as the pinned page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landing: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionFavicon {
    pub width: u32,
    pub height: u32,
    #[serde(with = "rgba_hex")]
    rgba: Arc<[u8]>,
}

/// Store favicon pixels as compact hex while continuing to read older numeric JSON arrays.
mod rgba_hex {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    use std::sync::Arc;

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        let mut encoded = String::with_capacity(bytes.len().saturating_mul(2));
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for &byte in bytes {
            encoded.push(HEX[usize::from(byte >> 4)] as char);
            encoded.push(HEX[usize::from(byte & 0x0f)] as char);
        }
        serializer.serialize_str(&encoded)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Arc<[u8]>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum EncodedRgba {
            Legacy(Vec<u8>),
            Hex(String),
        }

        match EncodedRgba::deserialize(deserializer)? {
            EncodedRgba::Legacy(bytes) => Ok(bytes.into()),
            EncodedRgba::Hex(text) => decode(&text).map(Arc::from).map_err(D::Error::custom),
        }
    }

    fn decode(text: &str) -> Result<Vec<u8>, &'static str> {
        if !text.len().is_multiple_of(2) {
            return Err("invalid hex");
        }
        text.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let high = hex_digit(pair[0]).ok_or("invalid hex")?;
                let low = hex_digit(pair[1]).ok_or("invalid hex")?;
                Ok((high << 4) | low)
            })
            .collect()
    }

    fn hex_digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
}

/// The space listing each saved tab and its place among the favourites, by position in `tabs`.
struct Membership {
    space: Vec<Option<usize>>,
    favourite: Vec<Option<usize>>,
}

/// Which saved pages the startup settings allow this window to reopen.
#[derive(Clone, Copy)]
pub enum Restore {
    All,
    Persistent,
}

impl Session {
    /// Preserve holes for omitted pages. Folder and split references use original indices.
    pub fn restore_tabs(
        &self,
        mode: Restore,
        mut open: impl FnMut(usize, &SessionTab, bool, TabSection) -> Option<TabId>,
    ) -> Vec<Option<TabId>> {
        let mut sections = vec![TabSection::Regular; self.tabs.len()];
        for (indices, section) in [
            (&self.pinned, TabSection::Pinned),
            (&self.favourites, TabSection::Favourite),
        ] {
            for &index in indices {
                if let Some(slot) = sections.get_mut(index) {
                    *slot = section;
                }
            }
        }
        self.tabs
            .iter()
            .zip(sections)
            .enumerate()
            .map(|(index, (tab, section))| {
                let deferred = match mode {
                    Restore::Persistent if section == TabSection::Regular => return None,
                    Restore::Persistent => true,
                    Restore::All => self.blank || index != self.active_tab,
                };
                open(index, tab, deferred, section)
            })
            .collect()
    }

    /// An automatic blank tab alone should not replace the last closed window. Keep persistent
    /// tabs even when their current page is blank, and folders, even empty ones.
    pub fn has_restorable_tabs(&self) -> bool {
        self.has_pins()
            || !self.folders.is_empty()
            || self.has_configured_spaces()
            || self.tabs.iter().any(|tab| {
                !tab.url.is_empty()
                    && tab.url != "about:blank"
                    && tab.url != InternalPage::NewTab.address()
            })
    }

    /// Holds a favourite or pinned tab, which come back whatever the startup setting.
    pub fn has_pins(&self) -> bool {
        !self.favourites.is_empty() || !self.pinned.is_empty()
    }

    /// Only the selected index and page-supplied titles and icons may wait for a later save.
    pub(crate) fn differs_only_in_labels_or_selection(&self, other: &Self) -> bool {
        let relabelled = |tab: &SessionTab, other: &SessionTab| {
            // Every field is named, so a new one has to be put on one side or the other.
            let SessionTab {
                url,
                title: _,
                favicon: _,
                pinned_page,
                custom_title,
            } = tab;
            *url == other.url
                && *pinned_page == other.pinned_page
                && *custom_title == other.custom_title
        };
        (Arc::ptr_eq(&self.tabs, &other.tabs)
            || self.tabs.len() == other.tabs.len()
                && std::iter::zip(&*self.tabs, &*other.tabs)
                    .all(|(tab, other)| Arc::ptr_eq(tab, other) || relabelled(tab, other)))
            && *self
                == Self {
                    tabs: Arc::clone(&self.tabs),
                    active_tab: self.active_tab,
                    ..other.clone()
                }
    }

    /// Holds no tab, no folder and no space the user set up, as a window whose last tab moved
    /// away.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty() && self.folders.is_empty() && !self.has_configured_spaces()
    }

    /// The user named, styled or gave a profile to a space, beyond the one every window starts
    /// with.
    fn has_configured_spaces(&self) -> bool {
        self.spaces.len() > 1
            || self.spaces.iter().any(|space| {
                space.name != crate::spaces::default_name(1)
                    || space.color.is_some()
                    || space.theme.is_some()
                    || space.symbol.is_some()
                    || space.search_engine.is_some()
                    || space.default_container.is_some()
                    || space
                        .profile
                        .is_some_and(|profile| profile != crate::spaces::DEFAULT_PROFILE)
            })
    }

    pub fn new(tabs: Vec<SessionTab>, active_tab: usize) -> Self {
        Self::new_with_sections(
            tabs.into_iter().map(Arc::new).collect(),
            active_tab,
            Vec::new(),
            Vec::new(),
        )
    }

    pub fn new_with_sections(
        tabs: Vec<Arc<SessionTab>>,
        active_tab: usize,
        favourites: Vec<usize>,
        pinned: Vec<usize>,
    ) -> Self {
        Self {
            version: SESSION_VERSION,
            active_tab: if tabs.is_empty() {
                0
            } else {
                active_tab.min(tabs.len() - 1)
            },
            tabs: Arc::new(tabs),
            favourites,
            pinned,
            split: None,
            parked_splits: Vec::new(),
            blank: false,
            folders: Vec::new(),
            identity: None,
            spaces: Vec::new(),
            active_space: None,
            favourite_profiles: Vec::new(),
            favourite_spaces: Vec::new(),
            tab_profiles: BTreeMap::new(),
            contexts: Vec::new(),
            launched: None,
        }
    }

    /// Records the window's spaces, `tab_space` naming each tab's by position, and
    /// `tab_profile` each tab's profile. A tab in its space's profile leaves that implicit.
    pub fn set_spaces(
        &mut self,
        spaces: &Spaces,
        active: SpaceId,
        tab_space: impl Fn(usize) -> Option<SpaceId>,
        tab_profile: impl Fn(usize) -> u64,
    ) {
        self.spaces = spaces
            .all()
            .iter()
            .map(|space| SessionSpace {
                id: space.id,
                import_source: space.import_source.clone(),
                remembered_tab: None,
                name: space.name.clone(),
                color: space.color.clone(),
                symbol: space.icon.clone(),
                search_engine: space.search_engine.clone(),
                profile: Some(space.profile),
                catalog_id: space.catalog_id,
                default_container: space.default_container,
                theme: space.theme,
                tabs: Vec::new(),
            })
            .collect();
        // Tabs normally arrive grouped by space. Resolve a space's position
        // once per run and read each tab assignment only once.
        let mut position = 0;
        for index in 0..self.tabs.len() {
            let Some(id) = tab_space(index) else { continue };
            if self.spaces[position].id != id {
                let Some(next) = spaces.index_of(id) else {
                    continue;
                };
                position = next;
            }
            self.spaces[position].tabs.push(index);
        }
        self.active_space = (active != spaces.first()).then_some(active);
        self.favourite_profiles = self.favourites.iter().map(|&i| tab_profile(i)).collect();
        self.identity = None;
        self.version = if self.contexts.is_empty() {
            PROFILES_VERSION
        } else {
            CONTAINERS_VERSION
        };
        let membership = self.membership();
        self.tab_profiles = (0..self.tabs.len())
            .filter(|&index| membership.favourite[index].is_none())
            .map(|index| (index, tab_profile(index)))
            .filter(|&(index, profile)| self.space_profile(membership.space[index]) != profile)
            .collect();
    }

    pub fn set_containers(&mut self, containers: impl Iterator<Item = u64>) {
        self.contexts = self
            .tab_owners()
            .into_iter()
            .zip(containers)
            .map(|(profile, container)| SessionIdentity { profile, container })
            .collect();
        assert_eq!(self.contexts.len(), self.tabs.len());
        if self
            .contexts
            .iter()
            .all(|owner| owner.container == SessionIdentity::DEFAULT.container)
        {
            self.contexts.clear();
            self.version = PROFILES_VERSION;
        } else {
            self.version = CONTAINERS_VERSION;
        }
    }

    pub fn tab_container(&self, index: usize) -> Option<u64> {
        if self.version >= CONTAINERS_VERSION {
            self.contexts.get(index).map(|owner| owner.container)
        } else {
            Some(self.identity().container)
        }
    }

    /// Reads every tab's space and favourite in one pass.
    fn membership(&self) -> Membership {
        let mut space = vec![None; self.tabs.len()];
        for (position, saved) in self.spaces.iter().enumerate() {
            for &index in &saved.tabs {
                if let Some(slot) = space.get_mut(index) {
                    slot.get_or_insert(position);
                }
            }
        }
        let mut favourite = vec![None; self.tabs.len()];
        for (position, &index) in self.favourites.iter().enumerate() {
            if let Some(slot) = favourite.get_mut(index) {
                slot.get_or_insert(position);
            }
        }
        Membership { space, favourite }
    }

    /// The saved spaces, repaired, or one space of the identity's profile for a session from
    /// before spaces.
    pub fn saved_spaces(&self) -> Spaces {
        let owner = self.identity().profile;
        if self.spaces.is_empty() {
            return Spaces::starting_in(owner);
        }
        Spaces::from_saved(self.spaces.iter().map(|space| Space {
            id: space.id,
            import_source: space.import_source.clone(),
            name: space.name.clone(),
            color: space.color.clone(),
            theme: space.theme,
            icon: space.symbol.clone(),
            search_engine: space.search_engine.clone(),
            profile: space.profile.unwrap_or(owner),
            catalog_id: space.catalog_id,
            default_container: space.default_container,
        }))
    }

    /// The space the saved tab at `index` belongs to in `spaces`: the first when none lists it.
    pub fn space_of(&self, index: usize, spaces: &Spaces) -> SpaceId {
        self.spaces
            .iter()
            .find(|space| space.tabs.contains(&index))
            .map(|space| space.id)
            .filter(|id| spaces.contains(*id))
            .unwrap_or_else(|| spaces.first())
    }

    /// The profile each saved tab browses with, by position: a favourite's own, any other
    /// tab's own or else its space's.
    pub fn tab_owners(&self) -> Vec<u64> {
        let membership = self.membership();
        let owner = self.identity().profile;
        (0..self.tabs.len())
            .map(|index| match membership.favourite[index] {
                Some(position) => self
                    .favourite_profiles
                    .get(position)
                    .copied()
                    .unwrap_or(owner),
                None => self
                    .tab_profiles
                    .get(&index)
                    .copied()
                    .unwrap_or_else(|| self.space_profile(membership.space[index])),
            })
            .collect()
    }

    /// The profile of one saved tab. Read [`Self::tab_owners`] once for several.
    pub fn profile_of(&self, index: usize) -> u64 {
        self.tab_owners()[index]
    }

    /// Records the space each favourite is kept in, `space` naming it by position in `tabs`.
    pub fn set_favourite_spaces(&mut self, space: impl Fn(usize) -> Option<SpaceId>) {
        let spaces: Vec<_> = self.favourites.iter().map(|&index| space(index)).collect();
        self.favourite_spaces = if spaces.iter().any(Option::is_some) {
            spaces
        } else {
            Vec::new()
        };
    }

    /// The space each favourite that has one is kept in while favourites are separate, by the
    /// favourite's position in `tabs`.
    pub fn kept_favourites(&self) -> BTreeMap<usize, SpaceId> {
        self.favourites
            .iter()
            .zip(&self.favourite_spaces)
            .filter_map(|(&index, space)| Some((index, (*space)?)))
            .collect()
    }

    /// The default profile of the space at `position`, or of the first.
    fn space_profile(&self, position: Option<usize>) -> u64 {
        self.spaces
            .get(position.unwrap_or(0))
            .and_then(|space| space.profile)
            .unwrap_or(self.identity().profile)
    }

    /// Every profile the window browses with: its spaces', its favourites' and, before spaces,
    /// its identity's. Each appears once.
    pub fn profiles(&self) -> Vec<u64> {
        let owner = self.identity().profile;
        let mut profiles: Vec<u64> = self
            .spaces
            .iter()
            .map(|space| space.profile.unwrap_or(owner))
            .chain(self.tab_owners())
            .chain(self.spaces.is_empty().then_some(owner))
            .collect();
        profiles.sort_unstable();
        profiles.dedup();
        profiles
    }

    /// Whether any space, favourite or legacy identity names `profile`.
    pub fn uses_profile(&self, profile: u64) -> bool {
        self.spaces_of(profile).next().is_some()
            || self.tab_owners().contains(&profile)
            || (self.spaces.is_empty() && self.identity().profile == profile)
    }

    /// Whether any tab or space uses `container` of `profile`.
    pub fn uses_container(&self, profile: u64, container: u64) -> bool {
        if self.spaces.iter().any(|space| {
            space.profile == Some(profile) && space.default_container == Some(container)
        }) {
            return true;
        }
        let owners = self.tab_owners();
        (0..owners.len())
            .any(|index| owners[index] == profile && self.tab_container(index) == Some(container))
    }

    /// The names of the saved spaces that browse with `profile`.
    pub fn spaces_of(&self, profile: u64) -> impl Iterator<Item = &str> {
        let owner = self.identity().profile;
        self.spaces
            .iter()
            .filter(move |space| space.profile.unwrap_or(owner) == profile)
            .map(|space| space.name.as_str())
    }

    /// Drops every tab that browses with `profile`, and the splits holding one. Spaces stay,
    /// with their default profiles.
    pub fn forget_profile(&mut self, profile: u64) {
        self.retain_tabs(|_, owner| owner != profile);
    }

    /// Takes the browsing of every tab `cleared` picks, by original index and owner, out of the
    /// session. Regular tabs go. Favourites and pinned tabs were put there on purpose, so they
    /// stay where they are, back on their pinned page. One saved without a pinned page is pinned
    /// on its own address.
    pub fn clear_history(&mut self, cleared: impl Fn(usize, u64) -> bool) {
        self.upgrade("");
        let cleared: Vec<bool> = self
            .tab_owners()
            .into_iter()
            .enumerate()
            .map(|(index, owner)| cleared(index, owner))
            .collect();
        if !cleared.contains(&true) {
            return;
        }
        self.launched = None;
        let mut dropped = cleared.clone();
        for &index in self.favourites.iter().chain(&self.pinned) {
            if let Some(dropped) = dropped.get_mut(index) {
                *dropped = false;
            }
        }
        let tabs = Arc::make_mut(&mut self.tabs);
        for (index, tab) in tabs.iter_mut().enumerate() {
            if cleared[index] && !dropped[index] {
                Arc::make_mut(tab).return_to_pinned_page();
            }
        }
        let lost_active = dropped.get(self.active_tab).copied().unwrap_or(false);
        self.retain_tabs(|index, _| !dropped[index]);
        // Showing another tab instead could bring a different space on screen.
        self.blank = !self.tabs.is_empty() && (self.blank || lost_active);
    }

    /// Filters by original index and owner, remapping every saved tab reference.
    pub fn retain_tabs(&mut self, retain: impl Fn(usize, u64) -> bool) {
        self.upgrade("");
        let keep: Vec<bool> = self
            .tab_owners()
            .into_iter()
            .enumerate()
            .map(|(index, owner)| retain(index, owner))
            .collect();
        if keep.iter().all(|kept| *kept) {
            return;
        }
        self.launched = None;
        let mut position = vec![None; keep.len()];
        let mut tabs = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            if keep[index] {
                position[index] = Some(tabs.len());
                tabs.push(Arc::clone(tab));
            }
        }
        let map = |index: &usize| position.get(*index).copied().flatten();
        let kept_spaces: BTreeMap<usize, SpaceId> = self
            .kept_favourites()
            .iter()
            .filter_map(|(index, space)| Some((map(index)?, *space)))
            .collect();
        let mut kept_favourites = Vec::new();
        let mut kept_owners = Vec::new();
        for (index, owner) in self.favourites.iter().zip(&self.favourite_profiles) {
            if let Some(index) = map(index) {
                kept_favourites.push(index);
                kept_owners.push(*owner);
            }
        }
        self.favourites = kept_favourites;
        self.favourite_profiles = kept_owners;
        self.set_favourite_spaces(|index| kept_spaces.get(&index).copied());
        self.tab_profiles = self
            .tab_profiles
            .iter()
            .filter_map(|(index, owner)| Some((map(index)?, *owner)))
            .collect();
        self.pinned = self.pinned.iter().filter_map(map).collect();
        for space in &mut self.spaces {
            space.remembered_tab = space.remembered_tab.as_ref().and_then(map);
            space.tabs = space.tabs.iter().filter_map(map).collect();
        }
        let remap_split = |split: &SessionSplit| {
            Some(SessionSplit {
                left: map(&split.left)?,
                right: map(&split.right)?,
                additional: split.additional.iter().map(map).collect::<Option<_>>()?,
                ..split.clone()
            })
        };
        self.split = self.split.as_ref().and_then(remap_split);
        self.parked_splits = self.parked_splits.iter().filter_map(remap_split).collect();
        for folder in &mut self.folders {
            folder.tabs = folder.tabs.iter().filter_map(map).collect();
        }
        self.active_tab = map(&self.active_tab).unwrap_or(0);
        let mut index = 0;
        self.contexts.retain(|_| {
            index += 1;
            keep[index - 1]
        });
        self.tabs = Arc::new(tabs);
    }

    /// Whether the two windows differ at most in the active tab's address, title and icon,
    /// which the page itself changes as it loads and redirects. The launch link is ignored too.
    pub fn same_but_launch_page(&self, other: &Self) -> bool {
        let page_only = |session: &Self| {
            let mut session = session.clone();
            session.launched = None;
            let active = session.active_tab;
            if let Some(tab) = Arc::make_mut(&mut session.tabs).get_mut(active) {
                let tab = Arc::make_mut(tab);
                tab.url.clear();
                tab.title.clear();
                tab.favicon = None;
            }
            session
        };
        page_only(self) == page_only(other)
    }

    /// Gives every space whose default is `profile` the default profile instead.
    pub fn replace_space_profile(&mut self, profile: u64) {
        self.upgrade("");
        for space in &mut self.spaces {
            if space.profile == Some(profile) {
                space.profile = Some(crate::spaces::DEFAULT_PROFILE);
                space.default_container = None;
                space.import_source = None;
            }
        }
    }

    /// Rewrites a session from before version 7 as one: explicit spaces, each with the
    /// identity's profile, a profile for each favourite, and every other tab in a space. A
    /// session without spaces gets one, named `name` unless that is blank. Older versions allowed
    /// spaces [`Spaces::from_saved`] drops, repeated favourites and folders in missing spaces;
    /// what was in a dropped space goes to the first.
    pub fn upgrade(&mut self, name: &str) {
        if self.version >= PROFILES_VERSION {
            return;
        }
        let owner = self.identity().profile;
        let homes: Vec<Option<SpaceId>> = self
            .membership()
            .space
            .into_iter()
            .map(|position| Some(self.spaces[position?].id))
            .collect();
        for space in std::mem::take(&mut self.spaces) {
            if space.id.raw() != 0
                && self.spaces.len() < MAX_SPACES
                && self.spaces.iter().all(|kept| kept.id != space.id)
            {
                self.spaces.push(SessionSpace {
                    tabs: Vec::new(),
                    ..space
                });
            }
        }
        if self.spaces.is_empty() {
            let name = if name.trim().is_empty() {
                Spaces::default().all()[0].name.clone()
            } else {
                name.trim().to_owned()
            };
            self.spaces.push(SessionSpace {
                id: SpaceId::FIRST,
                import_source: None,
                remembered_tab: None,
                name,
                color: None,
                symbol: None,
                search_engine: None,
                profile: None,
                catalog_id: None,
                default_container: None,
                theme: None,
                tabs: Vec::new(),
            });
        }
        let mut favourites = HashSet::new();
        self.favourites.retain(|index| favourites.insert(*index));
        let position = |spaces: &[SessionSpace], id: Option<SpaceId>| {
            spaces.iter().position(|space| Some(space.id) == id)
        };
        for (index, home) in homes.into_iter().enumerate() {
            if !favourites.contains(&index) {
                let home = position(&self.spaces, home).unwrap_or(0);
                self.spaces[home].tabs.push(index);
            }
        }
        for folder in &mut self.folders {
            folder
                .space
                .take_if(|space| position(&self.spaces, Some(*space)).is_none());
        }
        self.active_space
            .take_if(|space| position(&self.spaces, Some(*space)).is_none());
        for space in &mut self.spaces {
            space.profile.get_or_insert(owner);
        }
        self.favourite_profiles = vec![owner; self.favourites.len()];
        self.identity = None;
        self.version = PROFILES_VERSION;
    }

    /// Adds `other`'s tabs, folders and splits to this window as extra spaces browsing with
    /// `profile`. A window from before spaces becomes one space named `name`. Its split waits
    /// parked, and this window's selection stays. Changes nothing and returns false when the
    /// spaces would pass [`MAX_SPACES`].
    pub fn absorb(&mut self, other: &Session, profile: u64, name: &str) -> bool {
        if !other.contexts.is_empty()
            || other
                .spaces
                .iter()
                .any(|space| space.default_container.is_some() && space.profile != Some(profile))
        {
            // Legacy profile import rewrites ownership; never reassign a named container.
            return false;
        }
        if self.spaces.len().max(1) + other.spaces.len().max(1) > MAX_SPACES {
            return false;
        }
        let mut other = other.clone();
        other.upgrade(name);
        self.upgrade("");
        let offset = self.tabs.len();
        let folder_offset = self.folders.len();
        let shift = |index: &usize| index + offset;
        // Ids past the highest, or the lowest free ones when those would run out.
        let highest = self.spaces.iter().map(|space| space.id.raw()).max();
        let start = highest
            .filter(|highest| highest.checked_add(MAX_SPACES as u64).is_some())
            .map_or(1, |highest| highest + 1);
        let used: Vec<SpaceId> = self.spaces.iter().map(|space| space.id).collect();
        let free = (start..).map(SpaceId).filter(|id| !used.contains(id));
        let mut ids = Vec::new();
        for (space, id) in other.spaces.iter().zip(free) {
            ids.push((space.id, id));
            self.spaces.push(SessionSpace {
                id,
                profile: Some(profile),
                remembered_tab: space
                    .remembered_tab
                    .filter(|i| space.tabs.contains(i))
                    .as_ref()
                    .map(shift),
                tabs: space.tabs.iter().map(shift).collect(),
                ..space.clone()
            });
        }
        let mapped = |space: SpaceId| {
            ids.iter()
                .find(|(old, _)| *old == space)
                .map(|(_, new)| *new)
        };
        let other_first = other.spaces[0].id;
        let mut favourite_spaces = self.kept_favourites();
        favourite_spaces.extend(
            other
                .kept_favourites()
                .iter()
                .filter_map(|(index, space)| Some((shift(index), mapped(*space)?))),
        );
        let mut tabs = (*self.tabs).clone();
        if self.version == CONTAINERS_VERSION {
            self.contexts.extend(std::iter::repeat_n(
                SessionIdentity {
                    profile,
                    container: SessionIdentity::DEFAULT.container,
                },
                other.tabs.len(),
            ));
        }
        tabs.extend(other.tabs.iter().cloned());
        self.tabs = Arc::new(tabs);
        self.favourites.extend(other.favourites.iter().map(shift));
        self.favourite_profiles
            .extend(std::iter::repeat_n(profile, other.favourites.len()));
        self.set_favourite_spaces(|index| favourite_spaces.get(&index).copied());
        self.pinned.extend(other.pinned.iter().map(shift));
        let shift_split = |split: &SessionSplit| SessionSplit {
            left: shift(&split.left),
            right: shift(&split.right),
            additional: split.additional.iter().map(shift).collect(),
            ..split.clone()
        };
        self.parked_splits.extend(
            other
                .split
                .iter()
                .chain(&other.parked_splits)
                .map(shift_split),
        );
        // Files may name tabs and enclosing folders that do not exist. Shifted, those could
        // overflow or point at this window's.
        let folders = other.folders.iter().enumerate();
        self.folders.extend(folders.map(|(position, folder)| {
            SessionFolder {
                tabs: folder
                    .tabs
                    .iter()
                    .filter(|index| **index < other.tabs.len())
                    .map(shift)
                    .collect(),
                parent: folder
                    .parent
                    .filter(|parent| *parent < position)
                    .map(|parent| parent + folder_offset),
                space: mapped(folder.space.unwrap_or(other_first)),
                ..folder.clone()
            }
        }));
        true
    }

    /// Records who owns the tabs. The default identity is left implicit.
    pub fn set_identity(&mut self, identity: SessionIdentity) {
        self.identity = (identity != SessionIdentity::DEFAULT).then_some(identity);
    }

    /// Who owns the tabs; a session that never recorded one belongs to the default.
    pub fn identity(&self) -> SessionIdentity {
        self.identity.unwrap_or(SessionIdentity::DEFAULT)
    }

    pub fn section_at(&self, index: usize) -> TabSection {
        if self.favourites.contains(&index) {
            TabSection::Favourite
        } else if self.pinned.contains(&index) {
            TabSection::Pinned
        } else {
            TabSection::Regular
        }
    }
}

impl SessionSplit {
    /// Rebuilds a saved split from the tabs `restored` by session index, dropping missing ones.
    pub fn restore(&self, restored: &[Option<TabId>]) -> Option<Split> {
        let mut panes = [None; MAX_PANES];
        let indices = [self.left, self.right]
            .into_iter()
            .chain(self.additional.iter().copied());
        for (pane, index) in panes.iter_mut().zip(indices) {
            *pane = restored.get(index).copied().flatten();
        }
        let mut split = self.layout()?;
        split.panes = panes;
        split.compacted(None)
    }

    fn layout(&self) -> Option<Split> {
        let rows = (!self.rows.is_empty()).then(|| {
            let mut rows = [0; MAX_PANES];
            let lengths = self.rows.iter().enumerate();
            let numbers = lengths.flat_map(|(row, length)| std::iter::repeat_n(row, *length));
            for (pane, row) in rows.iter_mut().zip(numbers) {
                *pane = u8::try_from(row).unwrap_or(u8::MAX);
            }
            rows
        });
        let mut split = Split {
            panes: [None; MAX_PANES],
            pane_count: (self.additional.len() + 2).min(MAX_PANES),
            dividers: [0.0; MAX_PANES],
            rows,
        };
        if let Some(ratio) = self.ratio {
            if ratio > 10_000 || !self.dividers.is_empty() {
                return None;
            }
            split.apply_ratio(f32::from(ratio) / 10_000.0);
        } else if !self.dividers.is_empty() {
            if self.dividers.len() != split.pane_count {
                return None;
            }
            for (divider, saved) in split.dividers.iter_mut().zip(&self.dividers) {
                *divider = f32::from(*saved) / 10_000.0;
            }
            if !split.valid_dividers() {
                return None;
            }
        }
        Some(split)
    }

    pub fn capture(split: &Split, index: impl Fn(TabId) -> Option<usize>) -> Option<Self> {
        let mut indices = split.tabs().filter_map(index);
        let left = indices.next()?;
        let right = indices.next()?;
        let additional: Vec<_> = indices.collect();
        let split = split.compacted(None)?;
        let complete = split.pane_count == additional.len() + 2;
        let rows = if complete && split.rows.is_some() {
            split.row_ranges().iter().map(|range| range.len()).collect()
        } else {
            Vec::new()
        };
        let dividers = if complete && !split.is_even() {
            split.dividers[..split.pane_count]
                .iter()
                .map(|share| (share * 10_000.0).round() as u16)
                .collect()
        } else {
            Vec::new()
        };
        Some(Self {
            left,
            right,
            additional,
            ratio: None,
            dividers,
            rows,
        })
    }
}

impl SessionFavicon {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self {
            width,
            height,
            rgba: rgba.into(),
        }
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn shared_rgba(&self) -> Arc<[u8]> {
        self.rgba.clone()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionCollection<T> {
    format: u8,
    #[serde(default = "restore_sessions_by_default")]
    restore_on_launch: bool,
    windows: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped: Option<T>,
    #[serde(default, skip_serializing_if = "SpaceCatalog::is_empty")]
    catalog: Arc<SpaceCatalog>,
}

fn is_showing_a_tab(blank: &bool) -> bool {
    !blank
}

fn restore_sessions_by_default() -> bool {
    true
}

/// A session file as read.
pub struct SavedWindows {
    pub catalog: Arc<SpaceCatalog>,
    pub windows: Vec<Session>,
    pub restore_on_launch: bool,
    /// Windows no launch reopens, whatever `restore_on_launch` says of the others.
    pub skipped: Vec<Session>,
    /// Whether the file already holds the windows of every profile, so their own session files
    /// are no longer read.
    pub merged: bool,
}

/// Reads a session file, including ones that do not reopen at launch.
pub fn read(bytes: &[u8]) -> io::Result<SavedWindows> {
    let invalid = |error: serde_json::Error| io::Error::new(io::ErrorKind::InvalidData, error);
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(invalid)?;
    let saved = if value.get("windows").is_some() {
        let collection: SessionCollection<Vec<Session>> =
            serde_json::from_value(value).map_err(invalid)?;
        if !matches!(
            collection.format,
            LEGACY_COLLECTION_FORMAT | COLLECTION_FORMAT
        ) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "unsupported session collection format {}",
                    collection.format
                ),
            ));
        }
        SavedWindows {
            windows: collection.windows,
            catalog: collection.catalog,
            restore_on_launch: collection.restore_on_launch,
            skipped: collection.skipped.unwrap_or_default(),
            merged: collection.format == COLLECTION_FORMAT,
        }
    } else {
        // Version 1 through 5 single-window files remain valid and migrate on their next save.
        SavedWindows {
            windows: vec![serde_json::from_value(value).map_err(invalid)?],
            restore_on_launch: true,
            skipped: Vec::new(),
            merged: false,
            catalog: Arc::default(),
        }
    };
    if !saved.catalog.valid() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Space catalog",
        ));
    }
    if let Some(unsupported) = saved
        .windows
        .iter()
        .chain(&saved.skipped)
        .find(|session| !session.is_supported())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported session version {}", unsupported.version),
        ));
    }
    Ok(saved)
}

/// The windows a session file reopens at launch, if any.
pub fn decode(bytes: &[u8]) -> io::Result<Option<Vec<Session>>> {
    let saved = read(bytes)?;
    Ok((saved.restore_on_launch && !saved.windows.is_empty()).then_some(saved.windows))
}

pub fn encode(sessions: &[Session], restore_on_launch: bool) -> io::Result<Vec<u8>> {
    encode_collection(
        sessions,
        restore_on_launch,
        None,
        Arc::default(),
        COLLECTION_FORMAT,
    )
}

/// A session file whose `windows` reopen at launch, and whose `skipped` ones are only kept.
pub(crate) fn encode_with_skipped(
    windows: &[&Session],
    skipped: &[&Session],
    catalog: Arc<SpaceCatalog>,
) -> io::Result<Vec<u8>> {
    encode_collection(
        windows,
        true,
        (!skipped.is_empty()).then_some(skipped),
        catalog,
        COLLECTION_FORMAT,
    )
}

fn encode_collection<T: Serialize>(
    windows: &[T],
    restore_on_launch: bool,
    skipped: Option<&[T]>,
    catalog: Arc<SpaceCatalog>,
    format: u8,
) -> io::Result<Vec<u8>> {
    let collection = SessionCollection {
        format,
        catalog,
        restore_on_launch,
        windows,
        skipped,
    };
    serde_json::to_vec(&collection)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_titles_icons_and_selection_can_wait() {
        let tab = SessionTab {
            url: "https://a.example/".into(),
            title: "A".into(),
            favicon: None,
            pinned_page: None,
            custom_title: None,
        };
        let session = Session::new(vec![tab.clone(), tab.clone()], 0);
        let with = |change: fn(&mut SessionTab)| {
            let mut changed = tab.clone();
            change(&mut changed);
            Session::new(vec![tab.clone(), changed], 0)
        };

        assert!(with(|tab| tab.title = "B".into()).differs_only_in_labels_or_selection(&session));
        assert!(
            with(|tab| tab.favicon = Some(Arc::new(SessionFavicon::new(1, 1, vec![0; 4]))))
                .differs_only_in_labels_or_selection(&session)
        );
        let mut selected = session.clone();
        selected.active_tab = 1;
        assert!(selected.differs_only_in_labels_or_selection(&session));
        selected.blank = true;
        assert!(!selected.differs_only_in_labels_or_selection(&session));

        for changed in [
            with(|tab| tab.url = "https://b.example/".into()),
            with(|tab| tab.custom_title = Some("Mine".into())),
            with(|tab| {
                tab.pinned_page = Some(PinnedPage {
                    url: tab.url.clone(),
                    title: tab.title.clone(),
                    favicon: None,
                    landing: None,
                });
            }),
            Session::new(vec![tab.clone()], 0),
            Session {
                favourites: vec![0],
                ..session.clone()
            },
            Session {
                active_tab: 1,
                identity: Some(SessionIdentity {
                    profile: 2,
                    container: 1,
                }),
                ..session.clone()
            },
            Session {
                active_tab: 1,
                active_space: Some(SpaceId::FIRST),
                ..session.clone()
            },
        ] {
            assert!(!changed.differs_only_in_labels_or_selection(&session));
        }
    }

    #[test]
    fn spaces_round_trip_and_old_sessions_read_as_the_first() {
        let tab = |url: &str| SessionTab {
            url: url.into(),
            title: String::new(),
            favicon: None,
            pinned_page: None,
            custom_title: None,
        };
        let mut spaces = Spaces::default();
        let work = spaces.create("Work", Some("blue".into()), None, 3).unwrap();
        let mut session = Session::new(vec![tab("a"), tab("b")], 0);
        session.set_spaces(
            &spaces,
            work,
            |index| Some(if index == 1 { work } else { spaces.first() }),
            |index| if index == 1 { 3 } else { 1 },
        );
        let bytes = encode(&[session], true).unwrap();
        let loaded = decode(&bytes).unwrap().unwrap().remove(0);
        let saved = loaded.saved_spaces();
        assert_eq!(saved, spaces);
        assert_eq!(loaded.active_space, Some(work));
        assert_eq!(loaded.space_of(1, &saved), work);
        assert_eq!(loaded.space_of(0, &saved), saved.first());
        assert_eq!(loaded.profile_of(1), 3);
        assert_eq!(loaded.profile_of(0), 1);

        let legacy = Session::new(vec![tab("a")], 0);
        assert!(legacy.spaces.is_empty());
        assert_eq!(legacy.saved_spaces(), Spaces::default());
        assert_eq!(legacy.space_of(0, &saved), saved.first());
    }

    fn blank_tab() -> SessionTab {
        SessionTab {
            url: "https://a.example/".into(),
            title: String::new(),
            favicon: None,
            pinned_page: None,
            custom_title: None,
        }
    }

    /// A version 7 session of `tabs` blank tabs, all in the first space.
    fn v7(tabs: usize, spaces: &Spaces) -> Session {
        let mut session = Session::new(vec![blank_tab(); tabs], 0);
        let first = spaces.first();
        session.set_spaces(spaces, first, |_| Some(first), |_| 1);
        assert!(session.is_supported());
        session
    }

    #[test]
    fn spaces_reject_duplicate_catalog_keys() {
        let mut spaces = Spaces::default();
        spaces.create("Other", None, None, 1).unwrap();
        let mut session = v7(1, &spaces);
        session.spaces[0].catalog_id = Some(1);
        session.spaces[1].catalog_id = Some(1);
        assert!(!session.is_supported());
        session.spaces[1].catalog_id = Some(2);
        assert!(session.is_supported());
    }

    #[test]
    fn a_profile_session_with_more_spaces_than_a_window_holds_is_rejected() {
        let mut session = v7(1, &Spaces::default());
        for id in 2..=MAX_SPACES as u64 + 1 {
            let mut space = session.spaces[0].clone();
            space.id = SpaceId(id);
            space.tabs.clear();
            session.spaces.push(space);
        }
        assert!(!session.is_supported());
        session.spaces.pop();
        assert!(session.is_supported());
    }

    #[test]
    fn a_tab_listed_twice_as_a_favourite_is_rejected() {
        let mut session = v7(1, &Spaces::default());
        session.spaces[0].tabs.clear();
        session.favourites = vec![0, 0];
        session.favourite_profiles = vec![1, 2];
        assert!(!session.is_supported());
    }

    #[test]
    fn pins_can_repeat_but_cannot_name_a_favourite_or_missing_tab() {
        let mut legacy = Session::new(vec![blank_tab(); 2], 0);
        legacy.favourites = vec![1];
        let mut upgraded = legacy.clone();
        upgraded.upgrade("");
        for mut session in [legacy, upgraded] {
            session.pinned = vec![0, 0];
            assert!(session.is_supported());
            for index in [1, usize::MAX] {
                session.pinned = vec![0, index];
                assert!(!session.is_supported());
            }
        }
    }

    #[test]
    fn an_empty_window_keeps_a_space_the_user_set_up() {
        let untouched = v7(0, &Spaces::default());
        assert!(untouched.is_empty());
        assert!(!untouched.has_restorable_tabs());

        let mut spaces = Spaces::starting_in(3);
        spaces.rename(spaces.first(), "Work");
        let work = v7(0, &spaces);
        assert!(!work.is_empty());
        assert!(work.has_restorable_tabs());
    }

    fn v6(tabs: &str, extra: &str) -> Session {
        let json = format!(r#"{{"version":6,"tabs":[{tabs}],"active_tab":0{extra}}}"#);
        decode(json.as_bytes()).unwrap().unwrap().remove(0)
    }

    fn page(url: &str) -> String {
        format!(r#"{{"url":"{url}","title":""}}"#)
    }

    #[test]
    fn a_secondary_profile_folds_in_as_extra_spaces_with_its_organisation() {
        let mut main = v6(
            &[page("a"), page("b")].join(","),
            r#","favourites":[0],"spaces":[{"id":1,"name":"Home"},{"id":4,"name":"Work","tabs":[1]}]"#,
        );
        let work = v6(
            &[page("w1"), page("w2"), page("w3"), page("fav")].join(","),
            r#","identity":{"profile":2,"container":1},"favourites":[3],"pinned":[0],
            "split":{"left":1,"right":2},
            "folders":[{"name":"F","tabs":[1]},{"name":"G","tabs":[2],"parent":0}]"#,
        );
        assert!(main.absorb(&work, 2, "Work profile"));
        let bytes = encode(std::slice::from_ref(&main), true).unwrap();
        let saved = read(&bytes).unwrap();
        assert!(saved.merged);
        let main = &saved.windows[0];

        let names: Vec<_> = main
            .spaces
            .iter()
            .map(|s| (s.id.raw(), s.name.as_str()))
            .collect();
        assert_eq!(names, [(1, "Home"), (4, "Work"), (5, "Work profile")]);
        assert_eq!(main.spaces_of(2).collect::<Vec<_>>(), ["Work profile"]);
        assert_eq!(
            main.spaces[0].tabs,
            [] as [usize; 0],
            "favourites leave the spaces"
        );
        assert_eq!(main.spaces[2].tabs, [2, 3, 4]);
        assert_eq!(
            (0..6).map(|i| main.profile_of(i)).collect::<Vec<_>>(),
            [1, 1, 2, 2, 2, 2]
        );
        assert_eq!(main.favourites, [0, 5]);
        assert_eq!(main.pinned, [2]);
        assert!(main.split.is_none(), "this window's selection stays");
        assert_eq!(
            (main.parked_splits[0].left, main.parked_splits[0].right),
            (3, 4)
        );
        assert_eq!(main.folders[0].tabs, [3]);
        assert_eq!(main.folders[1].parent, Some(0));
        assert!(
            main.folders
                .iter()
                .all(|f| f.space == Some(main.spaces[2].id))
        );
    }

    #[test]
    fn folding_past_the_space_limit_changes_nothing() {
        let spaces: Vec<_> = (1..=MAX_SPACES)
            .map(|id| format!(r#"{{"id":{id},"name":"S{id}"}}"#))
            .collect();
        let mut full = v6("", &format!(r#","spaces":[{}]"#, spaces.join(",")));
        let before = full.clone();
        assert!(!full.absorb(&v6(&page("x"), ""), 2, "Other"));
        assert_eq!(full, before);
    }

    #[test]
    fn older_sessions_with_broken_organisation_upgrade_to_readable_ones() {
        let tabs = ["a", "b", "c", "d", "e"].map(page).join(",");
        let many: Vec<_> = (1..=MAX_SPACES + 2)
            .map(|id| format!(r#"{{"id":{id},"name":"S{id}","tabs":[{}]}}"#, id % 5))
            .collect();
        for (extra, spaces, favourites) in [
            (
                r#","spaces":[{"id":0,"name":"Zero","tabs":[1]},{"id":3,"name":"A","tabs":[0]},{"id":3,"name":"B","tabs":[2]}],
                "favourites":[4,4],"active_space":0,"folders":[{"name":"F","tabs":[1],"space":9}]"#
                    .to_owned(),
                1,
                vec![4],
            ),
            (
                r#","spaces":[{"id":0,"name":"Zero","tabs":[1]}]"#.to_owned(),
                1,
                vec![],
            ),
            (
                format!(r#","spaces":[{}]"#, many.join(",")),
                MAX_SPACES,
                vec![],
            ),
        ] {
            let mut session = v6(&tabs, &extra);
            session.upgrade("Named");
            assert!(session.is_supported(), "{extra}");
            assert_eq!(session.spaces.len(), spaces);
            assert_eq!(session.favourites, favourites);
            assert_eq!(session.tabs.len(), 5);
            assert_eq!(session.active_space, None);
            assert!(session.folders.iter().all(|folder| folder.space.is_none()));
            let bytes = encode(std::slice::from_ref(&session), true).unwrap();
            assert_eq!(decode(&bytes).unwrap().unwrap(), [session]);
        }
    }

    #[test]
    fn absorbing_reads_extreme_ids_and_positions_without_overflow() {
        let mut main = v6(
            &page("a"),
            &format!(r#","spaces":[{{"id":{},"name":"Last"}}]"#, u64::MAX),
        );
        let last = usize::MAX;
        let other = v6(
            &page("b"),
            &format!(
                r#","spaces":[{{"id":{},"name":"Other"}}],
                "folders":[{{"name":"F","tabs":[0,{last}],"parent":{last}}},{{"name":"G","tabs":[],"parent":0}}]"#,
                u64::MAX
            ),
        );
        assert!(main.absorb(&other, 2, "Other"));
        assert!(main.is_supported());
        assert_eq!(main.spaces[1].id, SpaceId::FIRST);
        assert_eq!(main.folders[0].tabs, [1]);
        assert_eq!(main.folders[0].parent, None);
        assert_eq!(main.folders[1].parent, Some(0));
        assert_eq!(main.tab_owners(), [1, 2]);
    }

    #[test]
    fn container_restore_checks_every_owner_and_remaps_after_a_clear() {
        let mut session = v6(&[page("one"), page("two")].join(","), "");
        session.upgrade("");
        session.set_containers([1, 3].into_iter());
        assert!(session.is_supported());
        let mut damaged = session.clone();
        damaged.contexts.pop();
        assert!(!damaged.is_supported());
        damaged = session.clone();
        damaged.contexts[1].profile = 2;
        assert!(!damaged.is_supported());
        damaged = session.clone();
        damaged.contexts[1].container = 0;
        assert!(!damaged.is_supported());
        session.retain_tabs(|index, _| index == 1);
        assert!(session.is_supported());
        assert_eq!(session.tab_container(0), Some(3));
    }

    #[test]
    fn explicit_tab_owners_must_match_containers_and_do_not_replace_space_membership() {
        let mut spaces = Spaces::default();
        spaces.create("Work", None, None, 1).unwrap();
        let mut session = v7(3, &spaces);
        session.favourites = vec![0];
        session.favourite_profiles = vec![2];
        session.tab_profiles.insert(1, 3);
        session.spaces[0].tabs = vec![1, 1, 2];
        session.set_containers([2, 2, 2].into_iter());
        assert!(session.is_supported());

        for index in [0, 1] {
            let mut damaged = session.clone();
            damaged.contexts[index].profile = 1;
            assert!(!damaged.is_supported());
        }
        session.spaces[1].tabs.push(1);
        assert!(!session.is_supported());
        session.spaces[1].tabs.clear();
        session.spaces[0].tabs = vec![2];
        assert!(!session.is_supported());
    }

    #[test]
    fn version_7_sessions_with_missing_or_misplaced_owners_are_rejected() {
        let tabs = [page("a"), page("b")].join(",");
        let valid = r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0]},{"id":2,"name":"B","profile":2,"tabs":[1]}]"#;
        let session =
            |rest: &str| format!(r#"{{"version":7,"tabs":[{tabs}],"active_tab":0,{rest}}}"#);
        assert!(decode(session(valid).as_bytes()).is_ok());
        for rest in [
            r#""spaces":[{"id":1,"name":"A","tabs":[0,1]}]"#,
            r#""spaces":[{"id":1,"name":"A","profile":0,"tabs":[0,1]}]"#,
            r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0]}]"#,
            r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0,1]},{"id":1,"name":"B","profile":2}]"#,
            r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0,1]}],"favourites":[1]"#,
            r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0]}],"favourites":[1],"favourite_profiles":[1,2]"#,
            r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0]}],"favourites":[1],"favourite_profiles":[1],"favourite_spaces":[1,1]"#,
            r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0,1]}],"identity":{"profile":2,"container":1}"#,
            r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0,1]}],"tab_profiles":{"2":2}"#,
            r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0,1]}],"tab_profiles":{"1":0}"#,
            r#""spaces":[{"id":1,"name":"A","profile":1,"tabs":[0]}],"favourites":[1],"favourite_profiles":[2],"tab_profiles":{"1":2}"#,
        ] {
            assert!(decode(session(rest).as_bytes()).is_err(), "{rest}");
        }
        for rest in [
            r#""folders":[{"name":"F","tabs":[0,1]}]"#,
            r#""split":{"left":0,"right":1}"#,
            r#""tab_profiles":{"0":2}"#,
        ] {
            let mixed = session(&format!("{valid},{rest}"));
            assert!(decode(mixed.as_bytes()).is_ok(), "{rest}");
        }
        for older in [
            r#"{"version":6,"tabs":[],"active_tab":0,"spaces":[{"id":1,"name":"A","profile":2}]}"#,
            r#"{"version":6,"tabs":[{"url":"a","title":""}],"active_tab":0,"tab_profiles":{"0":2}}"#,
            r#"{"version":6,"tabs":[{"url":"a","title":""}],"active_tab":0,"favourites":[0],"favourite_spaces":[1]}"#,
        ] {
            assert!(decode(older.as_bytes()).is_err(), "profiles need version 7");
        }
    }

    #[test]
    fn each_tab_keeps_its_own_profile_and_one_in_its_space_profile_stays_implicit() {
        let mut spaces = Spaces::default();
        let work = spaces.create("Work", None, None, 3).unwrap();
        let mut session = Session::new(vec![blank_tab(); 4], 0);
        session.favourites = vec![3];
        let space = [spaces.first(), spaces.first(), work];
        let owner = [1, 3, 3, 2];
        session.set_spaces(
            &spaces,
            work,
            |index| (index < 3).then(|| space[index]),
            |index| owner[index],
        );
        let bytes = encode(&[session], true).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.contains(r#""tab_profiles":{"1":3}"#), "{text}");
        let loaded = decode(&bytes).unwrap().unwrap().remove(0);
        assert_eq!(
            (0..4).map(|i| loaded.profile_of(i)).collect::<Vec<_>>(),
            owner
        );
        assert_eq!(loaded.profiles(), [1, 2, 3]);
    }

    /// A version 7 session of `tabs` blank favourites in the first space's profile.
    fn favourites(tabs: usize, spaces: &Spaces) -> Session {
        let mut session = Session::new(vec![blank_tab(); tabs], 0);
        session.favourites = (0..tabs).collect();
        session.set_spaces(spaces, spaces.first(), |_| None, |_| 1);
        session
    }

    #[test]
    fn favourites_keep_their_spaces_through_a_save_and_dropped_tabs() {
        let mut spaces = Spaces::default();
        let first = spaces.first();
        let work = spaces.create("Work", None, None, 1).unwrap();
        let mut session = favourites(4, &spaces);
        let bytes = encode(std::slice::from_ref(&session), true).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(!text.contains("favourite_spaces"), "{text}");

        let kept = [Some(first), Some(work), None, Some(work)];
        session.set_favourite_spaces(|index| kept[index]);
        let bytes = encode(&[session], true).unwrap();
        let mut loaded = decode(&bytes).unwrap().unwrap().remove(0);
        let read = |session: &Session| {
            (0..session.tabs.len())
                .map(|index| session.kept_favourites().get(&index).copied())
                .collect::<Vec<_>>()
        };
        assert_eq!(read(&loaded), kept);
        loaded.retain_tabs(|index, _| index != 1);
        assert_eq!(read(&loaded), [Some(first), None, Some(work)]);
        assert!(loaded.is_supported());
        loaded.retain_tabs(|index, _| index == 1);
        assert_eq!(read(&loaded), [None]);
        assert!(loaded.favourite_spaces.is_empty() && loaded.is_supported());
    }

    #[test]
    fn absorbed_favourites_follow_their_spaces_to_new_ids() {
        let mut spaces = Spaces::default();
        let first = spaces.first();
        let work = spaces.create("Work", None, None, 1).unwrap();
        let mut main = favourites(1, &spaces);
        let mut other = favourites(2, &spaces);
        other.set_favourite_spaces(|index| (index == 1).then_some(work));
        assert!(main.absorb(&other, 2, "Other"));
        assert_eq!(main.kept_favourites().get(&0), None);
        assert_eq!(main.kept_favourites().get(&1), None);
        assert_eq!(main.kept_favourites().get(&2), Some(&main.spaces[3].id));
        assert!(main.is_supported());

        let mut main = favourites(1, &spaces);
        main.set_favourite_spaces(|_| Some(first));
        assert!(main.absorb(&favourites(1, &spaces), 2, "Other"));
        assert_eq!(main.kept_favourites().get(&0), Some(&first));
        assert_eq!(main.kept_favourites().get(&1), None);
        assert!(main.is_supported());
    }

    #[test]
    fn a_session_from_before_profiles_reads_every_tab_as_its_identity() {
        let v5 = format!(
            r#"{{"version":5,"tabs":[{},{}],"active_tab":0,"favourites":[1],
            "identity":{{"profile":2,"container":1}},"spaces":[{{"id":1,"name":"Home"}}]}}"#,
            page("a"),
            page("fav")
        );
        let session = decode(v5.as_bytes()).unwrap().unwrap().remove(0);
        assert_eq!((session.profile_of(0), session.profile_of(1)), (2, 2));
        assert_eq!(session.profiles(), [2]);
        assert_eq!(session.saved_spaces().all()[0].profile, 2);
    }

    #[test]
    fn clearing_history_keeps_pins_on_their_pinned_page_and_drops_regular_tabs() {
        let mut spaces = Spaces::default();
        let first = spaces.first();
        let work = spaces.create("Work", None, None, 2).unwrap();
        let icon = |shade| {
            Some(Arc::new(SessionFavicon {
                width: 1,
                height: 1,
                rgba: Arc::from([shade; 4]),
            }))
        };
        let visited = SessionTab {
            url: "https://visited.example/secret".into(),
            title: "Secret".into(),
            favicon: icon(1),
            pinned_page: None,
            custom_title: Some("Mine".into()),
        };
        let pin = PinnedPage {
            url: "https://pin.example/".into(),
            title: "Pin".into(),
            favicon: icon(2),
            landing: Some("https://pin.example/secret".into()),
        };
        let away = SessionTab {
            pinned_page: Some(pin.clone()),
            ..visited.clone()
        };
        // A favourite, two pinned tabs, the second from before pinned pages, a regular tab,
        // then another profile's pinned and regular tab.
        let mut session = Session::new_with_sections(
            [&away, &away, &visited, &visited, &away, &visited]
                .map(|tab| Arc::new(tab.clone()))
                .to_vec(),
            3,
            vec![0],
            vec![1, 2, 4],
        );
        session.set_spaces(
            &spaces,
            first,
            |index| (index > 0).then_some(if index < 4 { first } else { work }),
            |index| if index < 4 { 1 } else { 2 },
        );
        session.set_favourite_spaces(|_| Some(first));
        session.launched = Some("https://visited.example/launch".into());
        session.folders = v6(
            &[page("a"), page("b"), page("c"), page("d")].join(","),
            r#","pinned":[1,2],"folders":[{"name":"F","tabs":[1,2],"pinned":true},{"name":"G","tabs":[3]}]"#,
        )
        .folders;

        let untouched = session.clone();
        session.clear_history(|_, owner| owner == 3);
        assert_eq!(session, untouched);

        session.clear_history(|_, owner| owner == 1);
        let home = SessionTab {
            url: pin.url.clone(),
            title: pin.title.clone(),
            favicon: pin.favicon.clone(),
            pinned_page: Some(PinnedPage {
                landing: None,
                ..pin
            }),
            custom_title: Some("Mine".into()),
        };
        assert_eq!(*session.tabs[0], home);
        assert_eq!(*session.tabs[1], home);
        assert_eq!(session.tabs[2].url, visited.url);
        assert_eq!(
            session.tabs[2].pinned_page.as_ref().unwrap().url,
            visited.url
        );
        assert_eq!(*session.tabs[3], away, "another profile's pin");
        assert_eq!(*session.tabs[4], visited, "another profile's tab");
        assert_eq!(session.tabs.len(), 5);
        assert_eq!(
            (&session.favourites, &session.pinned),
            (&vec![0], &vec![1, 2, 3])
        );
        assert_eq!(session.kept_favourites().get(&0), Some(&first));
        assert_eq!(session.folders[0].tabs, [1, 2]);
        assert!(session.folders[1].tabs.is_empty());
        assert_eq!(session.spaces[0].tabs, [1, 2]);
        assert_eq!(session.spaces[1].tabs, [3, 4]);
        assert_eq!(session.launched, None);
        assert!(session.blank, "the page on screen was cleared");
        assert!(session.is_supported());

        let cleared = session.clone();
        session.clear_history(|_, owner| owner == 1);
        assert_eq!(session, cleared, "clearing again changes nothing");
    }

    #[test]
    fn forgetting_a_profile_drops_its_tabs_and_keeps_the_spaces() {
        let mut main = v6(
            &[page("a"), page("b")].join(","),
            r#","spaces":[{"id":1,"name":"Home"}],"folders":[{"name":"F","tabs":[1]}]"#,
        );
        let other = v6(
            &[page("secret"), page("fav")].join(","),
            r#","favourites":[1],"folders":[{"name":"S","tabs":[0]}]"#,
        );
        assert!(main.absorb(&other, 2, "Other"));
        main.tab_profiles.insert(1, 2);
        main.active_space = Some(main.spaces[1].id);
        main.forget_profile(2);
        assert_eq!(
            main.tabs.iter().map(|t| t.url.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
        assert_eq!(main.spaces.len(), 2);
        assert_eq!(main.active_space, Some(main.spaces[1].id));
        assert!(main.favourites.is_empty() && main.tab_profiles.is_empty());
        assert_eq!(main.folders.len(), 2);
        assert!(main.folders.iter().all(|folder| folder.tabs.is_empty()));
        assert!(main.is_supported());
        assert!(main.uses_profile(2), "the space keeps its default");
        main.replace_space_profile(2);
        assert!(!main.uses_profile(2) && main.is_supported());
    }

    #[test]
    fn files_before_the_merged_collection_are_not_merged() {
        let legacy = format!(
            r#"{{"format":1,"windows":[{{"version":5,"tabs":[{}],"active_tab":0}}]}}"#,
            page("a")
        );
        assert!(!read(legacy.as_bytes()).unwrap().merged);
        let single = format!(r#"{{"version":5,"tabs":[{}],"active_tab":0}}"#, page("a"));
        assert!(!read(single.as_bytes()).unwrap().merged);
    }

    #[test]
    fn saving_spaces_reads_each_assignment_once_and_skips_missing_spaces() {
        let mut spaces = Spaces::default();
        let removed = spaces.create("Gone", None, None, 1).unwrap();
        let work = spaces.create("Work", None, None, 1).unwrap();
        spaces.remove(removed);
        let assignments = [
            Some(work),
            None,
            Some(spaces.first()),
            Some(removed),
            Some(work),
        ];
        let tab = SessionTab {
            url: "https://example.org/".into(),
            title: String::new(),
            favicon: None,
            pinned_page: None,
            custom_title: None,
        };
        let mut session = Session::new(vec![tab; assignments.len()], 0);
        let reads = std::cell::Cell::new(0);
        session.set_spaces(
            &spaces,
            work,
            |index| {
                reads.set(reads.get() + 1);
                assignments[index]
            },
            |_| 1,
        );
        assert_eq!(reads.get(), assignments.len());
        assert_eq!(session.spaces[0].tabs, [2]);
        assert_eq!(session.spaces[1].tabs, [0, 4]);
    }

    #[test]
    fn a_mix_alone_keeps_an_empty_window_restorable() {
        let mut spaces = Spaces::default();
        let mut theme = SpaceTheme {
            count: 2,
            mode: crate::spaces::ThemeMode::Light,
            intensity: 0,
            noise: 100,
            ..SpaceTheme::default()
        };
        theme.colors[0].hue = 359;
        assert!(spaces.set_theme(spaces.first(), Some(theme)));
        let saved = encode(&[v7(0, &spaces)], true).unwrap();
        let restored = decode(&saved).unwrap().unwrap().remove(0);
        assert!(!restored.is_empty());
        assert!(restored.has_restorable_tabs());
        assert_eq!(restored.saved_spaces(), spaces);
        spaces.set_theme(spaces.first(), None);
        let cleared = v7(0, &spaces);
        assert!(cleared.is_empty());
        assert!(
            serde_json::to_value(cleared).unwrap()["spaces"][0]
                .get("theme")
                .is_none()
        );
    }

    #[test]
    fn exact_colour_metadata_is_optional_and_bad_channels_keep_the_wheel_point() {
        use serde_json::json;

        let mut spaces = Spaces::default();
        let mut mix = SpaceTheme::default();
        mix.colors[1] = crate::spaces::ThemePoint {
            hue: 0,
            saturation: 100,
            rgb: Some([128, 0, 0]),
        };
        spaces.set_theme(spaces.first(), Some(mix));
        let bytes = encode(&[v7(1, &spaces)], true).unwrap();
        assert_eq!(decode(&bytes).unwrap().unwrap()[0].saved_spaces(), spaces);

        let mut saved = serde_json::to_value(v7(1, &spaces)).unwrap();
        let points = &saved["spaces"][0]["theme"]["colors"];
        assert_eq!(points[1]["rgb"], json!([128, 0, 0]));
        assert!(points[0].get("rgb").is_none());
        mix.colors[1].rgb = None;
        spaces.set_theme(spaces.first(), Some(mix));
        for rgb in [json!([1, 2]), json!([0, 0, 256]), json!("red"), json!(null)] {
            saved["spaces"][0]["theme"]["colors"][1]["rgb"] = rgb;
            let bytes = serde_json::to_vec(&saved).unwrap();
            assert_eq!(decode(&bytes).unwrap().unwrap()[0].saved_spaces(), spaces);
        }
        let legacy = encode(&[v7(1, &spaces)], true).unwrap();
        assert_eq!(decode(&legacy).unwrap().unwrap()[0].saved_spaces(), spaces);
    }

    #[test]
    fn a_malformed_mix_does_not_cost_the_space_its_tabs_or_accent() {
        use serde_json::json;
        let mut spaces = Spaces::default();
        let id = spaces.first();
        spaces.set_color(id, Some("green".into()));
        let mut saved = serde_json::to_value(v7(1, &spaces)).unwrap();
        for (field, value) in [
            ("/count", json!(0)),
            ("/count", json!(4)),
            ("/noise", json!(101)),
            ("/intensity", json!(-1)),
            ("/mode", json!("unknown")),
            ("/colors", json!([])),
            ("/colors/0/hue", json!(360)),
            ("/colors/2/saturation", json!(101)),
        ] {
            let mut theme = json!(SpaceTheme::default());
            *theme.pointer_mut(field).unwrap() = value;
            saved["spaces"][0]["theme"] = theme;
            let bytes = serde_json::to_vec(&saved).unwrap();
            let restored = decode(&bytes).unwrap().unwrap().remove(0);
            assert_eq!(restored.saved_spaces(), spaces);
            assert_eq!(restored.tabs.len(), 1);
        }
    }

    #[test]
    fn a_space_symbol_survives_a_save_and_can_be_cleared() {
        let mut spaces = Spaces::default();
        let id = spaces.first();
        assert!(spaces.set_icon(id, Some("planet".into())));
        let saved = encode(&[v7(1, &spaces)], true).unwrap();
        let mut restored = decode(&saved).unwrap().unwrap()[0].saved_spaces();
        assert_eq!(restored.get(id).unwrap().icon.as_deref(), Some("planet"));
        assert!(restored.set_icon(id, None));
        assert!(!v7(1, &restored).has_configured_spaces());
    }

    #[test]
    fn old_space_icons_are_accepted_but_not_saved() {
        let old = br#"{"version":6,"tabs":[],"active_tab":0,"spaces":[{"id":1,"name":"Work","icon":"folder","search_engine":"brave"}]}"#;
        let sessions = decode(old).unwrap().unwrap();
        let spaces = sessions[0].saved_spaces();
        assert_eq!(spaces.all()[0].name, "Work");
        assert_eq!(spaces.all()[0].search_engine.as_deref(), Some("brave"));
        let saved = String::from_utf8(encode(&sessions, true).unwrap()).unwrap();
        assert!(!saved.contains("\"icon\""));
    }

    #[test]
    fn a_legacy_space_loads_without_resaving_its_theme() {
        let old = br#"{"version":6,"tabs":[],"active_tab":0,"spaces":[{"id":1,"name":"A","theme":"midnight"}]}"#;
        let sessions = decode(old).unwrap().unwrap();
        assert_eq!(sessions[0].saved_spaces().all()[0].name, "A");
        assert!(
            !String::from_utf8(encode(&sessions, true).unwrap())
                .unwrap()
                .contains("midnight")
        );
    }

    #[test]
    fn a_session_naming_a_tab_out_of_range_is_unsupported() {
        let json =
            r#"{"version":6,"tabs":[],"active_tab":0,"spaces":[{"id":1,"name":"A","tabs":[3]}]}"#;
        assert!(decode(json.as_bytes()).is_err());
    }

    #[test]
    fn folder_style_reads_unknown_or_missing_values_as_unset_and_keeps_the_folders() {
        let folders = |styles: &str| {
            let text = format!(r#"{{"version":5,"tabs":[],"active_tab":0,"folders":[{styles}]}}"#);
            let windows = decode(text.as_bytes()).unwrap().unwrap();
            windows[0]
                .folders
                .iter()
                .map(|folder| (folder.icon, folder.color))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            folders(
                r##"{"name":"A","tabs":[],"icon":"code","color":"teal"},
                {"name":"B","tabs":[]},
                {"name":"C","tabs":[],"icon":"rocket","color":"#ff0000"},
                {"name":"D","tabs":[],"icon":7,"color":null}"##
            ),
            [
                (Some(FolderIcon::Code), Some(FolderColor::Teal)),
                (None, None),
                (None, None),
                (None, None),
            ]
        );
    }

    #[test]
    fn the_default_identity_is_implicit_and_others_round_trip() {
        let mut session = Session::new(Vec::new(), 0);
        session.set_identity(SessionIdentity::DEFAULT);
        let json = serde_json::to_string(&session).unwrap();
        assert!(
            !json.contains("identity"),
            "default files stay unchanged: {json}"
        );
        assert_eq!(session.identity(), SessionIdentity::DEFAULT);

        let other = SessionIdentity {
            profile: 3,
            container: 2,
        };
        session.set_identity(other);
        let bytes = encode(&[session], true).unwrap();
        let loaded = decode(&bytes).unwrap().unwrap();
        assert_eq!(loaded[0].identity(), other);
        assert!(
            !String::from_utf8(bytes).unwrap().contains("native"),
            "runtime handles are never saved"
        );
    }

    #[test]
    fn folder_style_round_trips_and_unset_style_is_not_written() {
        let mut session = Session::new(Vec::new(), 0);
        let folder = |icon, color| SessionFolder {
            name: "F".into(),
            collapsed: false,
            tabs: Vec::new(),
            parent: None,
            pinned: Some(true),
            slot: None,
            space: None,
            icon,
            color,
        };
        session.folders = vec![
            folder(Some(FolderIcon::Home), Some(FolderColor::Pink)),
            folder(Some(FolderIcon::Game), None),
            folder(None, None),
        ];
        let bytes = encode(std::slice::from_ref(&session), true).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert_eq!(text.matches("\"icon\"").count(), 2);
        assert_eq!(text.matches("\"color\"").count(), 1);
        assert_eq!(decode(&bytes).unwrap().unwrap(), [session]);
    }

    #[test]
    fn zero_identities_are_rejected() {
        for owner in [
            r#"{"profile":0,"container":1}"#,
            r#"{"profile":1,"container":0}"#,
        ] {
            let json = format!(r#"{{"version":5,"tabs":[],"active_tab":0,"identity":{owner}}}"#);
            assert!(decode(json.as_bytes()).is_err(), "{owner}");
        }
    }

    #[test]
    fn legacy_session_preserves_indices_and_defers_persistent_tabs() {
        let legacy = br#"{"version":1,"tabs":[{"url":"about:blank","title":""},{"url":"https://example.org","title":"Example"}],"active_tab":1,"favourites":[1]}"#;
        let windows = decode(legacy).unwrap().unwrap();
        let session = &windows[0];
        for (mode, expected) in [(Restore::Persistent, true), (Restore::All, false)] {
            let id = TabId::from_raw(7);
            let restored = session.restore_tabs(mode, |_, tab, deferred, section| {
                if tab.url == "about:blank" {
                    // The blank page is a regular tab, which a persistent restore never opens.
                    assert_eq!(section, TabSection::Regular);
                    return None;
                }
                assert_eq!(section, TabSection::Favourite);
                assert_eq!(deferred, expected);
                Some(id)
            });
            assert_eq!(restored, [None, Some(id)]);
        }
        assert!(decode(&encode(&windows, false).unwrap()).unwrap().is_none());
        assert_eq!(
            decode(&encode(&windows, true).unwrap()).unwrap().unwrap(),
            windows
        );
    }

    #[test]
    fn split_restore_drops_missing_pages_without_shifting_other_indices() {
        let ids = [1, 2, 3].map(TabId::from_raw);
        let split = Split::of(&ids, 0.625).unwrap();
        let saved =
            SessionSplit::capture(&split, |id| ids.iter().position(|&tab| tab == id)).unwrap();
        let restored = saved.restore(&[Some(ids[0]), None, Some(ids[2])]).unwrap();
        assert_eq!(restored.tabs().collect::<Vec<_>>(), [ids[0], ids[2]]);
        assert!(restored.is_even());
    }

    #[test]
    fn old_split_ratio_restores_the_first_pane_and_shares_the_rest() {
        let saved: SessionSplit = serde_json::from_str(
            r#"{"left":0,"right":1,"additional":[2],"rows":[3],"ratio":6000}"#,
        )
        .unwrap();
        assert!(saved.is_valid(3));
        let split = saved
            .restore(&[1, 2, 3].map(|n| Some(TabId::from_raw(n))))
            .unwrap();
        assert_eq!(
            [0, 1, 2].map(|i| split.pane_rect([0.0, 0.0, 916.0, 400.0], i)[2]),
            [390.0, 255.0, 255.0]
        );
    }

    #[test]
    fn split_boundaries_round_trip_and_cannot_cross() {
        let ids = [1, 2, 3].map(TabId::from_raw);
        let mut split = Split::of(&ids, 0.5).unwrap();
        split.rows = Some([0; MAX_PANES]);
        split.resize(1016.0, 0, 300.0);
        split.resize(1016.0, 1, 750.0);
        let saved =
            SessionSplit::capture(&split, |id| ids.iter().position(|tab| *tab == id)).unwrap();
        let mut saved: SessionSplit =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert!(saved.is_valid(3));
        assert!(saved.restore(&ids.map(Some)) == Some(split));
        saved.dividers.swap(0, 1);
        assert!(!saved.is_valid(3));
        assert!(saved.restore(&ids.map(Some)).is_none());
    }

    #[test]
    fn row_counts_that_overflow_are_invalid() {
        // Wrapped, these rows would sum to the two panes the split holds.
        let split = SessionSplit {
            left: 0,
            right: 1,
            additional: Vec::new(),
            ratio: Some(5_000),
            dividers: Vec::new(),
            rows: vec![usize::MAX, 3],
        };
        assert!(!split.is_valid(2));
    }
}
