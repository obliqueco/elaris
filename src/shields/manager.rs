// SPDX-License-Identifier: GPL-3.0-only

//! Profile-local filter sources. Only the Shields worker owns a writable manager.

mod download;
mod migration;
mod store;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use elaris::engine_api::CustomContentBlockerList as List;
use elaris_core::settings::{AdSource, ContentBlockList};

use download::Downloader;

const MAX_CUSTOM_LISTS: usize = 64;

pub(super) struct Manager {
    root: PathBuf,
    custom: Vec<List>,
    read_only: bool,
    skipped: usize,
    pub(super) ad_sources: BTreeSet<AdSource>,
    pub(super) loaded_ads: BTreeMap<AdSource, usize>,
}

#[derive(Default)]
pub(super) struct Refresh {
    pub changed: bool,
    pub failed: usize,
}

fn builtin(list: ContentBlockList) -> List {
    use ContentBlockList::*;
    let (id, url) = match list {
        EasyList => ("easyList", "https://easylist.to/easylist/easylist.txt"),
        EasyPrivacy => (
            "easyPrivacy",
            "https://easylist.to/easylist/easyprivacy.txt",
        ),
        CookieNotices => (
            "easyListCookie",
            "https://secure.fanboy.co.nz/fanboy-cookiemonster.txt",
        ),
        Annoyances => (
            "fanboyAnnoyances",
            "https://secure.fanboy.co.nz/fanboy-annoyance.txt",
        ),
        German => (
            "easyListGermany",
            "https://easylist.to/easylistgermany/easylistgermany.txt",
        ),
        French => (
            "listeFR",
            "https://easylist-downloads.adblockplus.org/liste_fr.txt",
        ),
        Spanish => (
            "easyListSpanish",
            "https://easylist-downloads.adblockplus.org/easylistspanish.txt",
        ),
    };
    remote(id, url)
}

fn supplements(selected: &BTreeSet<ContentBlockList>) -> impl Iterator<Item = List> + '_ {
    use ContentBlockList::*;
    const SOURCES: &[(&[ContentBlockList], &str, &str)] = &[
        (
            &[EasyList],
            "uBlockFilters",
            "https://ublockorigin.github.io/uAssetsCDN/filters/filters.min.txt",
        ),
        (
            &[EasyList],
            "uBlockBadware",
            "https://ublockorigin.github.io/uAssetsCDN/filters/badware.min.txt",
        ),
        (
            &[EasyPrivacy],
            "uBlockPrivacy",
            "https://ublockorigin.github.io/uAssetsCDN/filters/privacy.min.txt",
        ),
        (
            &[EasyList, EasyPrivacy],
            "uBlockQuickFixes",
            "https://ublockorigin.github.io/uAssetsCDN/filters/quick-fixes.min.txt",
        ),
        (
            &[EasyList, EasyPrivacy],
            "uBlockUnbreak",
            "https://ublockorigin.github.io/uAssetsCDN/filters/unbreak.min.txt",
        ),
        (
            &[CookieNotices],
            "uBlockCookieNotices",
            "https://ublockorigin.github.io/uAssetsCDN/filters/annoyances-cookies.txt",
        ),
        (
            &[Annoyances],
            "uBlockAnnoyances",
            "https://ublockorigin.github.io/uAssetsCDN/filters/annoyances-others.txt",
        ),
        (
            &[EasyList],
            "braveUnbreak",
            "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-unbreak.txt",
        ),
        (
            &[EasyList],
            "braveFirstParty",
            "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/brave-firstparty.txt",
        ),
        (
            &[EasyList],
            "braveFirstPartyRegional",
            "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/brave-firstparty-regional.txt",
        ),
        (
            &[EasyList],
            "braveFacebookEmbeds",
            "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/embed-exceptions-facebook.txt",
        ),
        (
            &[EasyList],
            "braveTwitterEmbeds",
            "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/embed-exceptions-twitter.txt",
        ),
        (
            &[EasyList],
            "urlHaus",
            "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-agh-online.txt",
        ),
        (
            &[EasyPrivacy],
            "peterLowe",
            "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=1&mimetype=plaintext",
        ),
    ];
    SOURCES
        .iter()
        .filter(|(groups, _, _)| groups.iter().any(|group| selected.contains(group)))
        .map(|(_, id, url)| remote(id, url))
}

fn remote(id: &str, url: &str) -> List {
    List {
        identifier: id.to_owned(),
        name: url.to_owned(),
        url: Some(url.to_owned()),
    }
}

fn ad_source(list: &List, trackers: bool) -> Option<AdSource> {
    match list.identifier.as_str() {
        "easyList" => Some(AdSource::EasyList),
        "uBlockFilters" | "uBlockBadware" => Some(AdSource::UBlockOrigin),
        "uBlockQuickFixes" | "uBlockUnbreak" if !trackers => Some(AdSource::UBlockOrigin),
        "braveUnbreak"
        | "braveFirstParty"
        | "braveFirstPartyRegional"
        | "braveFacebookEmbeds"
        | "braveTwitterEmbeds" => Some(AdSource::Brave),
        "urlHaus" => Some(AdSource::UrlHaus),
        _ => None,
    }
}

impl Manager {
    pub(super) fn open(root: &Path, legacy: Option<(&Path, &Path)>) -> Result<Self, String> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(root).map_err(|error| error.to_string())?;
        let mut manager = Self::read_only(root)?;
        manager.read_only = false;
        if let Some((settings, lists)) = legacy {
            manager.migrate(settings, lists)?;
        }
        Ok(manager)
    }

    pub(super) fn read_only(root: &Path) -> Result<Self, String> {
        Ok(Self {
            root: root.to_owned(),
            custom: store::custom(root).map_err(|error| error.to_string())?,
            read_only: true,
            skipped: 0,
            ad_sources: AdSource::ALL.into(),
            loaded_ads: BTreeMap::new(),
        })
    }

    pub(super) fn lists(&self) -> Vec<List> {
        self.custom.clone()
    }

    fn sources(&self, selected: &BTreeSet<ContentBlockList>, aggressive: bool) -> Vec<List> {
        let mut lists: Vec<_> = selected.iter().copied().map(builtin).collect();
        lists.extend(supplements(selected));
        let trackers = selected.contains(&ContentBlockList::EasyPrivacy);
        lists.retain(|list| {
            ad_source(list, trackers).is_none_or(|ad| self.ad_sources.contains(&ad))
        });
        if aggressive {
            lists.push(remote(
                "fanboySocial",
                "https://easylist.to/easylist/fanboy-social.txt",
            ));
            lists.push(remote(
                "adguardTracking",
                "https://filters.adtidy.org/extension/chromium/filters/17.txt",
            ));
        }
        // Match the order on disk even immediately after an import or subscription.
        let first_custom = lists.len();
        lists.extend_from_slice(&self.custom);
        lists[first_custom..].sort_by(|a, b| a.identifier.cmp(&b.identifier));
        let mut seen = BTreeSet::new();
        lists.retain(|list| list.url.as_ref().is_none_or(|url| seen.insert(url.clone())));
        lists
    }

    pub(super) fn cached(
        &mut self,
        selected: &BTreeSet<ContentBlockList>,
        aggressive: bool,
    ) -> String {
        let mut rules = String::new();
        if selected.contains(&ContentBlockList::EasyPrivacy) {
            rules.push_str(if aggressive {
                elaris_core::shields::AGGRESSIVE_PRIVACY_RULES
            } else {
                elaris_core::shields::PRIVACY_RULES
            });
        }
        self.skipped = 0;
        self.loaded_ads.clear();
        let trackers = selected.contains(&ContentBlockList::EasyPrivacy);
        for list in self.sources(selected, aggressive) {
            let start = rules.len();
            if let Ok(skipped) = store::append(&self.root, &list, &mut rules) {
                self.skipped += skipped;
                if rules.len() > start
                    && let Some(source) = ad_source(&list, trackers)
                {
                    *self.loaded_ads.entry(source).or_default() += 1;
                }
            }
        }
        rules
    }

    pub(super) fn prepare(&self, source: std::ffi::CString, publish: impl FnOnce(super::Rules)) {
        #[cfg(feature = "ladybird-bridge")]
        super::Rules::prepare(source, &self.root, self.read_only, publish);
        #[cfg(not(feature = "ladybird-bridge"))]
        publish(source);
    }

    pub(super) fn skipped(&self) -> usize {
        self.skipped
    }

    fn pending(
        &self,
        selected: &BTreeSet<ContentBlockList>,
        aggressive: bool,
        force: bool,
    ) -> Vec<List> {
        let mut pending = self.sources(selected, aggressive);
        pending.retain(|list| list.url.is_some() && (force || !store::fresh(&self.root, list)));
        pending
    }

    pub(super) fn refresh(
        &mut self,
        selected: &BTreeSet<ContentBlockList>,
        aggressive: bool,
        force: bool,
        mut cancelled: impl FnMut() -> bool,
    ) -> Refresh {
        let mut result = Refresh::default();
        if self.read_only {
            return result;
        }
        let pending = self.pending(selected, aggressive, force);
        if pending.is_empty() || cancelled() {
            return result;
        }
        let Ok(client) = Downloader::new() else {
            result.failed = pending.len();
            return result;
        };
        for list in pending {
            if cancelled() {
                break;
            }
            let url = list.url.as_deref().unwrap();
            match client.fetch(url, &mut cancelled) {
                Ok(None) => break,
                Ok(Some(data)) => {
                    if store::save(&self.root, &list, &data.rules, data.skipped, None).is_ok() {
                        result.changed = true;
                    } else {
                        result.failed += 1;
                    }
                }
                Err(_) => result.failed += 1,
            }
        }
        result
    }

    fn writable(&self) -> Result<(), String> {
        if self.read_only {
            return Err("Private windows can only read saved filter lists.".into());
        }
        Ok(())
    }

    fn new_id(&self) -> Result<String, String> {
        self.writable()?;
        if self.custom.len() >= MAX_CUSTOM_LISTS {
            return Err(format!(
                "You can add up to {MAX_CUSTOM_LISTS} filter lists across Spaces that share history."
            ));
        }
        let mut bytes = [0; 16];
        aws_lc_rs::rand::fill(&mut bytes)
            .map_err(|_| "Could not create a filter list identifier.")?;
        Ok(format!("list-{:032x}", u128::from_le_bytes(bytes)))
    }

    pub(super) fn subscribe(&mut self, url: &str) -> Result<(), String> {
        let id = self.new_id()?;
        let url = download::subscription_url(url)?;
        if self
            .custom
            .iter()
            .any(|list| list.url.as_ref() == Some(&url))
        {
            return Err("You already subscribe to that list.".into());
        }
        let data = Downloader::new()?
            .fetch(&url, || false)?
            .ok_or("Download cancelled.")?;
        let list = remote(&id, &url);
        store::save(&self.root, &list, &data.rules, data.skipped, None)?;
        self.custom.push(list);
        Ok(())
    }

    pub(super) fn import(&mut self, name: &str, rules: &str) -> Result<(), String> {
        let list = List {
            identifier: self.new_id()?,
            name: name.trim().to_owned(),
            url: None,
        };
        let prepared = elaris_core::shields::prepare_rules(rules)?;
        if list.name.is_empty() || prepared.rules.is_empty() || prepared.skipped != 0 {
            return Err("Choose a named filter list containing rules.".into());
        }
        store::save(&self.root, &list, &prepared.rules, 0, None)?;
        self.custom.push(list);
        Ok(())
    }

    pub(super) fn remove(&mut self, identifier: &str) -> Result<(), String> {
        self.writable()?;
        let index = self
            .custom
            .iter()
            .position(|list| list.identifier == identifier)
            .ok_or("Filter list not found.")?;
        fs::remove_file(store::path(&self.root, &self.custom[index]))
            .map_err(|error| error.to_string())?;
        self.custom.remove(index);
        Ok(())
    }

    pub(super) fn update(&mut self, identifier: &str) -> Result<(), String> {
        self.writable()?;
        let list = self
            .custom
            .iter()
            .find(|list| list.identifier == identifier)
            .cloned()
            .ok_or("Filter list not found.")?;
        let url = list
            .url
            .as_deref()
            .ok_or("Imported filter lists cannot be updated.")?;
        let data = Downloader::new()?
            .fetch(url, || false)?
            .ok_or("Filter list update cancelled.")?;
        store::save(&self.root, &list, &data.rules, data.skipped, None)?;
        Ok(())
    }
}
