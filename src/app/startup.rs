// SPDX-License-Identifier: GPL-3.0-only

//! Applies launch data after the storage worker finishes loading nonessential profile files.

use super::AppState;

impl AppState {
    pub(crate) fn check_for_upgrade(&self, window: elaris_ui::AppHandle<Self>) {
        if self.setup.is_some() || self.browser.private || !self.browser.engine_ready() {
            return;
        }
        // The browser was upgraded once, whichever profile is on screen.
        if let Some(storage) = self.session_storage() {
            storage.record_launch(env!("ELARIS_BUILD_VERSION"), move || {
                window.update(move |state, tx| {
                    if !state.browser.private {
                        state.open_release_notes(tx);
                    }
                });
            });
        }
    }

    pub(super) fn open_release_notes(&mut self, tx: &mut elaris_ui::Tx) {
        let url = concat!(
            "https://www.elarisbrowser.com/changelog#v",
            env!("ELARIS_BUILD_VERSION")
        );
        let existing = self
            .browser
            .tabs()
            .iter()
            .find(|tab| tab.url == url)
            .map(crate::tab::Tab::id);
        if let Some(tab) = existing {
            self.activate(tab);
        } else if self.open_tab_in_front(url).is_err() {
            return;
        }
        self.omnibox.close();
        self.focus_after_navigation(tx);
    }

    /// Applies what each profile's storage loaded at launch, see [`Self::apply_startup_data`].
    /// Tests apply it themselves, as it lands whenever the storage worker gets to it.
    pub(crate) fn poll_startup_data(&mut self) -> bool {
        !cfg!(test) && self.apply_startup_data()
    }

    /// Applies what storage loaded at launch: the window's own profile's, and that of other
    /// profiles its tabs and downloads use, whose history writes wait for it.
    pub(super) fn apply_startup_data(&mut self) -> bool {
        let window = self.window_profile();
        let owners: Vec<_> = self
            .storage
            .iter()
            .map(|storage| (window, storage.clone(), self.shared.clone()))
            .chain(
                self.represented
                    .iter()
                    .filter(|(profile, _)| **profile != window)
                    .map(|(profile, services)| {
                        (
                            *profile,
                            services.storage().clone(),
                            services.shared().clone(),
                        )
                    }),
            )
            .collect();
        let mut applied = false;
        for (profile, storage, shared) in owners {
            let Some(data) = storage.take_startup_data() else {
                continue;
            };
            let downloads = std::sync::Arc::unwrap_or_clone(data.download_history);
            let persist_downloads = shared.apply_startup_download_history(downloads);
            shared.bookmarks(true).apply_startup(data.bookmarks);
            super::passport::apply_startup(&shared.passport(true), data.passport);
            storage.mark_startup_data_applied();
            if persist_downloads {
                shared.persist_download_history(&storage, || {
                    self.browser.ordinary_downloads_of(profile)
                });
            }
            applied = true;
        }
        applied
    }
}
