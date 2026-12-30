// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Image, ImageLimits, Latest, Pixels, TextEdit, Waker};
use std::collections::HashMap;
use tempfile::TempPath;

use super::mozilla::{self, Addon, Listings};
use super::{AppState, TabId};

#[derive(Default)]
pub(crate) struct Catalog {
    pub(crate) open: bool,
    pub(crate) input: TextEdit,
    pub(crate) query: String,
    pub(crate) results: Vec<Addon>,
    pub(crate) more: bool,
    pub(crate) error: Option<&'static str>,
    pub(crate) downloading: Option<String>,
    page: usize,
    owner: Option<(TabId, u64)>,
    work: Latest<Result<Reply, &'static str>>,
    icons: HashMap<String, Pixels>,
    decoding: Vec<(String, Image)>,
    icon_work: Latest<Vec<(String, Vec<u8>)>>,
}

enum Reply {
    Listings(usize, Listings),
    Package(TempPath),
}

impl Catalog {
    fn cancel_request(&mut self) {
        self.work.cancel();
        self.owner = None;
        self.downloading = None;
    }

    pub(super) fn cancel_download(&mut self, tab: TabId, visit: u64) {
        if self.owner == Some((tab, visit)) && self.downloading.is_some() {
            self.cancel_request();
        }
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        self.work.set_waker(waker.clone());
        self.icon_work.set_waker(waker);
    }

    pub(crate) fn icon(&self, id: &str) -> Option<&Pixels> {
        self.icons.get(id)
    }

    pub(crate) fn busy(&self) -> bool {
        self.owner.is_some()
    }
}

impl AppState {
    fn catalog_owner(&self) -> Option<(TabId, u64)> {
        let tab = self.active_extensions_tab()?;
        let review = self.browser.tab(tab)?.extension_review.as_ref()?;
        (self.extensions_manageable() && self.extensions_page.list.is_some())
            .then_some((tab, review.visit))
    }

    pub(crate) fn discover_extensions(&mut self) {
        self.extensions_page.catalog.open = true;
        if self.extensions_page.catalog.page == 0 && !self.extensions_page.catalog.busy() {
            self.search_extensions(false);
        }
    }

    pub(crate) fn search_extensions(&mut self, more: bool) {
        let Some(owner) = self.catalog_owner() else {
            return;
        };
        let catalog = &mut self.extensions_page.catalog;
        if !catalog.open || catalog.downloading.is_some() {
            return;
        }
        if !more {
            catalog.query = catalog.input.text.trim().to_owned();
            catalog.results.clear();
            catalog.icon_work.cancel();
            catalog.icons.clear();
            catalog.decoding.clear();
            catalog.page = 0;
            catalog.more = false;
        }
        catalog.error = None;
        if catalog.query.len() > 256 {
            catalog.work.cancel();
            catalog.owner = None;
            catalog.error = Some("Try a shorter search.");
            return;
        }
        catalog.owner = Some(owner);
        catalog.work.request(
            (catalog.query.clone(), catalog.page + 1),
            |(query, page)| mozilla::search(&query, page).map(|list| Reply::Listings(page, list)),
        );
    }

    pub(crate) fn download_extension(&mut self, id: &str) {
        let Some((tab, visit)) = self.catalog_owner() else {
            return;
        };
        if self.browser.tab(tab).is_some_and(|t| {
            t.extension_review
                .as_ref()
                .is_some_and(|r| r.download.is_some())
        }) {
            return;
        }
        let catalog = &mut self.extensions_page.catalog;
        if !catalog.open || catalog.busy() {
            return;
        }
        let Some(addon) = catalog.results.iter().find(|item| item.guid == id) else {
            return;
        };
        catalog.owner = Some((tab, visit));
        catalog.downloading = Some(id.to_owned());
        catalog.error = None;
        catalog.work.request(addon.package(), |file| {
            mozilla::download(file).map(Reply::Package)
        });
    }

    pub(super) fn poll_catalog(&mut self) -> bool {
        let mut changed = false;
        let catalog = &mut self.extensions_page.catalog;
        if let Some(icons) = catalog.icon_work.take() {
            let limits = ImageLimits::new()
                .with_max_side(128)
                .with_max_alloc(1024 * 1024);
            for (id, bytes) in icons {
                catalog
                    .decoding
                    .push((id, self.images.load_with_limits(bytes, limits)));
            }
        }
        for (id, image) in catalog
            .decoding
            .extract_if(.., |(_, image)| image.is_ready())
        {
            if image.size().is_some() {
                catalog.icons.insert(id, image.pixels().clone());
                changed = true;
            }
        }
        let Some((tab, visit)) = self.extensions_page.catalog.owner else {
            return changed;
        };
        let current = self.catalog_owner();
        let catalog = &mut self.extensions_page.catalog;
        if current != Some((tab, visit)) || !catalog.open {
            catalog.cancel_request();
            if catalog.page == 0 {
                catalog.open = false;
            }
            return true;
        }
        let Some(reply) = catalog.work.take() else {
            return changed;
        };
        catalog.owner = None;
        catalog.downloading = None;
        match reply {
            Err(error) => catalog.error = Some(error),
            Ok(Reply::Listings(page, list)) => {
                catalog.page = page;
                catalog.more = list.next.is_some();
                let mut urls = Vec::new();
                for item in list.results {
                    if item.is_public() && !catalog.results.iter().any(|old| old.guid == item.guid)
                    {
                        urls.extend(item.icon_url());
                        catalog.results.push(item);
                    }
                }
                if !urls.is_empty() {
                    catalog.icon_work.request(urls, mozilla::icons);
                }
            }
            Ok(Reply::Package(path)) => {
                if let Some(review) = self
                    .browser
                    .tab_mut(tab)
                    .and_then(|t| t.extension_review.as_mut())
                {
                    review.packages.push_back(path.to_path_buf());
                    review.download = Some(path);
                    self.advance_extension_review(tab);
                }
            }
        }
        true
    }
}

#[cfg(test)]
impl Catalog {
    pub(in crate::app) fn stage_request(&mut self, owner: (TabId, u64), downloading: bool) {
        self.open = true;
        self.owner = Some(owner);
        self.downloading = downloading.then(|| "notes@example.org".into());
    }

    pub(in crate::app) fn stage_package(&mut self) -> std::path::PathBuf {
        let package = tempfile::Builder::new()
            .suffix(".xpi")
            .tempfile()
            .unwrap()
            .into_temp_path();
        let path = package.to_path_buf();
        let (ready, landed) = std::sync::mpsc::channel();
        self.work
            .set_waker(std::sync::Arc::new(move || ready.send(()).unwrap()));
        self.work.request(package, |path| Ok(Reply::Package(path)));
        landed
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        path
    }
}
