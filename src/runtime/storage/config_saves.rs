// SPDX-License-Identifier: GPL-3.0-only

//! Configuration writes, keeping every change that failed until it or a newer one is saved.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use elaris_core::config::{self, ConfigChange, ConfigLoad, ResetScope, WriteError};
use elaris_core::permissions::PermissionStore;
use elaris_core::settings::{Settings, SettingsChange};

/// What a profile's configuration file could not take yet. The profile keeps it from one storage
/// worker to the next, so closing the profile never brings back what the file still says.
#[derive(Default)]
pub(crate) struct UnsavedConfig(Mutex<Unsaved>);

#[derive(Default)]
struct Unsaved {
    /// Oldest first.
    changes: Vec<ConfigChange>,
    last_seen: Preferences,
}

/// A profile's settings and site decisions as its windows see them. None for what none has read.
#[derive(Default)]
pub(crate) struct Preferences {
    pub(crate) settings: Option<Settings>,
    pub(crate) permissions: Option<PermissionStore>,
}

impl UnsavedConfig {
    /// Keeps what the windows of a closing profile saw, for reopening it while its file cannot be
    /// read.
    pub(crate) fn remember(&self, last_seen: Preferences) {
        self.lock().last_seen = last_seen;
    }

    /// What a reopened profile starts with instead of its file. Empty when the file could be read, or
    /// holds every change.
    pub(crate) fn take_last_seen(&self) -> Preferences {
        let mut unsaved = self.lock();
        let last_seen = std::mem::take(&mut unsaved.last_seen);
        if unsaved.changes.is_empty() {
            Preferences::default()
        } else {
            last_seen
        }
    }

    fn lock(&self) -> MutexGuard<'_, Unsaved> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct ConfigSaves {
    path: PathBuf,
    unsaved: Arc<UnsavedConfig>,
    /// Why the last change that can never be saved was dropped, until a reload reports it.
    refused: Option<String>,
    saved_gpc: Option<bool>,
}

impl ConfigSaves {
    pub(super) fn new(path: PathBuf, unsaved: Arc<UnsavedConfig>) -> Self {
        Self {
            path,
            unsaved,
            refused: None,
            saved_gpc: None,
        }
    }

    /// Loads the file for a profile that opens. An earlier change it still cannot take counts over
    /// what it says, and everything else loads as it is. Only a file that cannot be read leaves the
    /// profile to start with [`UnsavedConfig::take_last_seen`].
    pub(super) fn open(&mut self) -> Result<ConfigLoad, String> {
        let load = self.load().or_else(|error| {
            let mut load = config::load_with(&self.path, &self.unsaved.lock().changes)?;
            load.issues.push(error);
            Ok(load)
        });
        if load.is_ok() {
            self.unsaved.remember(Preferences::default());
        }
        load
    }

    /// Saves a change after every unsaved one. A failed change is kept, so the file is never
    /// loaded over it. A Global Privacy Control choice that failed is dropped instead: its switch
    /// goes back to what is in effect, so a later write must not turn it over unseen.
    pub(super) fn save(&mut self, change: ConfigChange) -> Result<(), String> {
        let gpc = global_privacy_control(&change);
        {
            let mut unsaved = self.unsaved.lock();
            unsaved.changes.retain(|older| !change.replaces(older));
            unsaved.changes.push(change);
        }
        let earlier = self.refused.take();
        let saved = self.save_unsaved();
        if let Some(enabled) = gpc {
            let mut unsaved = self.unsaved.lock();
            let kept = unsaved.changes.len();
            unsaved
                .changes
                .retain(|change| global_privacy_control(change).is_none());
            let written = unsaved.changes.len() == kept && self.refused.is_none();
            self.saved_gpc = written.then_some(enabled);
        }
        match &self.refused {
            Some(refusal) => saved.and(Err(refusal.clone())),
            None => {
                self.refused = earlier;
                saved
            }
        }
    }

    /// The Global Privacy Control choice the last save wrote, once.
    pub(super) fn take_saved_gpc(&mut self) -> Option<bool> {
        self.saved_gpc.take()
    }

    /// Writes the unsaved changes, keeping all of them while the file cannot be written. One the file
    /// has no place for stays unsaved without holding back the others. Fails while any remains.
    fn save_unsaved(&mut self) -> Result<(), String> {
        let mut unsaved = self.unsaved.lock();
        if unsaved.changes.is_empty() {
            return Ok(());
        }
        let mut written = config::write_changes(&self.path, &unsaved.changes)
            .map_err(WriteError::into_message)?
            .into_iter();
        let mut blocked = None;
        unsaved.changes.retain(|_| match written.next() {
            Some(Err(WriteError::Refused(error))) => {
                self.refused = Some(error);
                false
            }
            Some(Err(error)) => {
                blocked.get_or_insert(error.into_message());
                true
            }
            Some(Ok(())) | None => false,
        });
        blocked.map_or(Ok(()), Err)
    }

    /// Tries the unsaved changes once more as the worker ends. What remains waits for the profile
    /// to open again.
    pub(super) fn finish(mut self) -> Result<(), String> {
        let saved = self.save_unsaved();
        if saved.is_ok() {
            self.unsaved.remember(Preferences::default());
        }
        saved
    }

    /// Loads the file once it holds every change, or fails without loading it.
    pub(super) fn load(&mut self) -> Result<ConfigLoad, String> {
        self.save_unsaved()?;
        let mut load = config::load_or_create(&self.path)?;
        load.issues.extend(self.refused.take());
        Ok(load)
    }

    /// Restores the default settings in `scope` and loads the result.
    pub(super) fn reset(&mut self, scope: ResetScope) -> Result<ConfigLoad, String> {
        self.save_unsaved()?;
        config::reset_settings(&self.path, scope).map_err(WriteError::into_message)?;
        self.load()
    }
}

fn global_privacy_control(change: &ConfigChange) -> Option<bool> {
    match change {
        ConfigChange::Setting(SettingsChange::GlobalPrivacyControl(enabled)) => Some(*enabled),
        _ => None,
    }
}
