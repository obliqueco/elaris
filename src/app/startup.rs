// SPDX-License-Identifier: GPL-3.0-only

//! Applies launch data after the storage worker finishes loading nonessential profile files.

use super::AppState;

impl AppState {
    pub(crate) fn poll_startup_data(&mut self) -> bool {
        #[cfg(not(test))]
        {
            let Some(storage) = self.storage.clone() else {
                return false;
            };
            let Some(data) = storage.take_startup_data() else {
                return false;
            };

            let persist_downloads = self
                .shared
                .apply_startup_download_history(data.download_history);
            self.bookmarks.shared_list().apply_startup(data.bookmarks);
            self.passport.apply_startup(data.passport);
            storage.mark_startup_data_applied();
            if persist_downloads {
                self.shared
                    .persist_download_history(&storage, &self.browser);
            }
            true
        }
        #[cfg(test)]
        false
    }
}
