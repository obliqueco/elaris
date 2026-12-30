// SPDX-License-Identifier: GPL-3.0-only

//! The settings every profile shares, held once for the whole process.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use elaris_core::config;
use elaris_core::settings::{Settings, SettingsChange};
use elaris_core::shared_settings::{SettingsGroup, SharedSettings};

/// [`SharedSettings`] with the file they are saved to. The default shares nothing and has no file.
#[derive(Default)]
pub(crate) struct Sharing {
    file: Option<PathBuf>,
    shared: RwLock<SharedSettings>,
    revision: AtomicU64,
    /// Whether anything decided what is shared, sharing nothing included.
    chosen: AtomicBool,
    /// Held while the file is written, so the newest values are what it ends up with whichever
    /// profile's storage worker writes them.
    writing: Mutex<()>,
    /// What was wrong with the file, until a window reports it.
    issue: Mutex<Option<String>>,
}

impl Sharing {
    pub(super) fn load(file: PathBuf) -> Self {
        // A file that can't be read holds a choice too.
        let chosen = !matches!(file.try_exists(), Ok(false));
        let (shared, issues) = config::load_shared(&file)
            .unwrap_or_else(|error| (SharedSettings::default(), vec![error]));
        Self {
            file: Some(file),
            shared: RwLock::new(shared),
            chosen: AtomicBool::new(chosen),
            issue: Mutex::new((!issues.is_empty()).then(|| issues.join("\n"))),
            ..Self::default()
        }
    }

    pub(super) fn chosen(&self) -> bool {
        self.chosen.load(Ordering::Acquire)
    }

    /// Saves sharing [`SettingsGroup::BY_DEFAULT`] as `settings` have them as the choice, then
    /// shares them. When that can't be saved nothing changes, so it can be tried again, and
    /// [`Self::take_issue`] says why.
    pub(super) fn share_by_default(&self, settings: &Settings) {
        let result = self.save_and_share_by_default(settings);
        *self.issue.lock().unwrap_or_else(PoisonError::into_inner) = result.err();
    }

    fn save_and_share_by_default(&self, settings: &Settings) -> Result<(), String> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if self.chosen() {
            return Ok(());
        }
        let mut by_default = self.read().clone();
        by_default.choose(SettingsGroup::BY_DEFAULT.into(), settings);
        self.write_file(&by_default)?;
        // What the user chose during the write stands, and its own save comes after this one.
        self.edit(|shared| {
            if !self.chosen.swap(true, Ordering::AcqRel) {
                *shared = by_default;
            }
        });
        Ok(())
    }

    pub(crate) fn take_issue(&self) -> Option<String> {
        self.issue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Changes with the shared settings.
    pub(super) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub(super) fn read(&self) -> RwLockReadGuard<'_, SharedSettings> {
        self.shared.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, SharedSettings> {
        self.shared.write().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn groups(&self) -> BTreeSet<SettingsGroup> {
        self.read().groups().clone()
    }

    pub(crate) fn shares(&self, group: SettingsGroup) -> bool {
        self.read().shares(group)
    }

    /// See [`SharedSettings::choose`].
    pub(crate) fn choose(&self, groups: BTreeSet<SettingsGroup>, settings: &Settings) {
        self.edit(|shared| {
            self.chosen.store(true, Ordering::Release);
            shared.choose(groups, settings);
        });
    }

    pub(super) fn update(&self, change: &SettingsChange, settings: &Settings) -> bool {
        change.group().is_some() && self.edit(|shared| shared.update_setting(change, settings))
    }

    pub(crate) fn reset(&self) {
        self.edit(SharedSettings::reset);
    }

    fn edit<R>(&self, edit: impl FnOnce(&mut SharedSettings) -> R) -> R {
        let mut shared = self.write();
        let before = shared.clone();
        let result = edit(&mut shared);
        if *shared != before {
            self.revision.fetch_add(1, Ordering::Release);
            drop(shared);
            crate::engine::wake_all_windows();
        }
        result
    }

    /// Writes the shared settings as they are now.
    pub(crate) fn save(&self) -> Result<(), String> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let shared = self.read().clone();
        self.write_file(&shared)
    }

    /// Call with `writing` held.
    fn write_file(&self, shared: &SharedSettings) -> Result<(), String> {
        self.file.as_ref().map_or(Ok(()), |file| {
            config::save_shared(file, shared).map_err(config::WriteError::into_message)
        })
    }
}
