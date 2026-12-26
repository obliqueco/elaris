// SPDX-License-Identifier: GPL-3.0-only

//! Elaris-owned data paths, history worker, and versioned session files.

mod bookmarks;
mod browsing_data;
mod config_saves;
mod history;
mod history_cache;
mod history_titles;
mod queue;
mod session;
mod session_saves;
mod store;
mod worker;

pub(crate) use config_saves::{Preferences, UnsavedConfig};
#[cfg(feature = "ladybird-bridge")]
pub(crate) use elaris_core::paths::display_path;
pub(crate) use elaris_core::paths::{Paths, default_download_directory};
pub(crate) use history::{DownloadClear, HistoryEvent, HistoryMutation};
pub(crate) use session::write_private_atomic;
pub(crate) use store::LoadedPassport;
pub(crate) use store::{SessionMigration, Storage};

#[cfg(test)]
mod tests;
