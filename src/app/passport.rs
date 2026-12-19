// SPDX-License-Identifier: GPL-3.0-only

//! The profile's Passport for every window: one copy the process shares and saves, the editor, the
//! expanded view and sharing it as an image.
//!
//! Private windows show the Passport but never change it or earn stamps for it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use elaris_core::passport::card::Card;
use elaris_core::passport::stamps::{
    ANNIVERSARY_WINDOWS, AnniversaryWindow, PUBLIC_RELEASE, THE_ORBIT,
};
use elaris_core::passport::{Appearance, Artwork, Palette, Passport};
use elaris_ui::{FileDialogOptions, TextEdit, Tx};

use super::AppState;
use crate::ui::icons;
use crate::ui::passport::export::{self, Rendered};

/// Counts finished artwork decodes. Artwork is the same for every profile, so this is application-wide.
static ARTWORK_REVISION: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Shared {
    passport: Passport,
    /// Counts changes to this profile's Passport, so every window of it redraws.
    revision: u64,
    /// False when the file on disk is from a newer Elaris, which this run must not overwrite.
    writable: bool,
    loaded: bool,
    /// Stamps earned this run that haven't been on show yet, which are pressed on as they appear.
    fresh: Vec<&'static str>,
}

impl Shared {
    /// A Passport made this launch has just been given The Orbit, which is pressed on when first seen.
    fn new(passport: Passport, writable: bool, created: bool) -> Self {
        Self {
            passport,
            revision: 0,
            writable,
            loaded: true,
            fresh: if created { vec![THE_ORBIT] } else { Vec::new() },
        }
    }

    fn loading() -> Self {
        Self {
            passport: unsaved_passport(),
            revision: 0,
            writable: false,
            loaded: false,
            fresh: Vec::new(),
        }
    }
}

pub(crate) type SharedPassport = Arc<Mutex<Shared>>;

/// A Passport that is never saved but can be edited, for tests.
pub(crate) fn editable_unsaved_shared() -> SharedPassport {
    Arc::new(Mutex::new(Shared::new(unsaved_passport(), true, false)))
}

/// A profile's Passport, which stays loading until storage has read or created it.
pub(crate) fn new_shared(has_storage: bool) -> SharedPassport {
    let shared = if has_storage {
        Shared::loading()
    } else {
        // Without storage the Passport lives for this run only.
        Shared::new(unsaved_passport(), false, false)
    };
    Arc::new(Mutex::new(shared))
}

impl PassportState {
    /// Fills the Passport with what storage read or created at launch.
    #[cfg_attr(test, allow(dead_code))]
    pub(super) fn apply_startup(&self, loaded: crate::storage::LoadedPassport) {
        let mut shared = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let revision = shared.revision + 1;
        *shared = Shared::new(loaded.passport, loaded.writable, loaded.created);
        shared.revision = revision;
        drop(shared);
        crate::engine::wake_all_windows();
    }

    /// Everything that should redraw this window's Passport when it moves.
    fn revision(&self) -> u64 {
        let own = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .revision;
        own + ARTWORK_REVISION.load(Ordering::Acquire)
    }
}

fn unsaved_passport() -> Passport {
    Passport::new(
        elaris_core::passport::PassportId::generate(),
        elaris_core::passport::now(),
        env!("ELARIS_BUILD_VERSION"),
    )
}

/// The Passport dialog being edited: changes show on its preview and save together.
pub(crate) struct Editor {
    pub(crate) name: TextEdit,
    pub(crate) appearance: Appearance,
}

/// An image of the card being drawn on a worker thread, and what to do with it.
struct Export {
    action: ExportAction,
    result: Arc<Mutex<Option<Result<Rendered, String>>>>,
}

#[derive(Clone)]
enum ExportAction {
    Copy,
    Save(std::path::PathBuf),
}

pub(crate) struct PassportState {
    shared: SharedPassport,
    /// The last change this window drew.
    seen: u64,
    pub(crate) editor: Option<Editor>,
    /// The larger card in the share dialog.
    pub(crate) sharing: bool,
    /// The light on the About page card, following the pointer.
    pub(crate) light: crate::ui::passport::Light,
    next_anniversary_check: f64,
    export: Option<Export>,
    /// When the fresh stamps on show in this window finish being pressed on.
    impressions_end: Option<f64>,
}

impl Default for PassportState {
    /// A Passport of its own that is never saved, for tests and windows without storage.
    fn default() -> Self {
        Self::with_shared(editable_unsaved_shared())
    }
}

impl PassportState {
    pub(super) fn with_shared(shared: SharedPassport) -> Self {
        let mut state = Self {
            shared,
            seen: 0,
            editor: None,
            sharing: false,
            light: Default::default(),
            next_anniversary_check: 0.0,
            export: None,
            impressions_end: None,
        };
        state.seen = state.revision();
        state
    }

    pub(crate) fn exporting(&self) -> bool {
        self.export.is_some()
    }
}

impl AppState {
    /// A decoder worker finished a bundled image that the Passport may be waiting for.
    pub(crate) fn passport_artwork_changed() {
        ARTWORK_REVISION.fetch_add(1, Ordering::Release);
        crate::engine::wake_all_windows();
    }

    fn shared_passport(&self) -> MutexGuard<'_, Shared> {
        self.passport
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(crate) fn local_passport_id(&self) -> elaris_core::passport::PassportId {
        self.shared_passport().passport.id().clone()
    }

    /// The offline card, shared by the About page and image export.
    pub(crate) fn passport_card(&self) -> Card {
        self.shared_passport().passport.card()
    }

    /// The card with the editor's unsaved changes, for its preview.
    pub(crate) fn passport_preview(&self) -> Option<Card> {
        let editor = self.passport.editor.as_ref()?;
        let mut passport = self.shared_passport().passport.clone();
        passport.set_display_name(editor.name.text.as_str(), 0);
        passport.set_appearance(editor.appearance, 0);
        Some(passport.card())
    }

    /// Stamps still to be pressed on when they show.
    pub(crate) fn fresh_stamps(&self) -> Vec<&'static str> {
        self.shared_passport().fresh.clone()
    }

    /// Whether this window can change the Passport.
    pub(crate) fn passport_editable(&self) -> bool {
        !self.browser.private && self.shared_passport().writable
    }

    pub(crate) fn passport_ready(&self) -> bool {
        self.shared_passport().loaded
    }

    /// Applies a change and saves it. Private windows and a Passport from a newer Elaris change
    /// nothing. Reports whether anything changed.
    fn change_passport(&mut self, change: impl FnOnce(&mut Passport) -> bool) -> bool {
        if self.browser.private {
            return false;
        }
        let mut shared = self.shared_passport();
        if !shared.loaded || !shared.writable || !change(&mut shared.passport) {
            return false;
        }
        let encoded = shared.passport.encode();
        drop(shared);
        if let Some(storage) = &self.storage
            && let Err(error) = storage.save_passport(encoded)
        {
            elaris_core::log::error!("storage", "cannot save the Passport: {error}");
        }
        self.shared_passport().revision += 1;
        self.passport.seen = self.passport.revision();
        crate::engine::wake_all_windows();
        true
    }

    /// Notices other windows' changes, finished exports, and fresh stamps that have now been
    /// pressed on. Reports whether the window should redraw.
    pub(super) fn poll_passport(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        let revision = self.passport.revision();
        changed |= std::mem::replace(&mut self.passport.seen, revision) != revision;
        changed |= self.finish_export(tx);
        if let Some(release) = PUBLIC_RELEASE
            && self.passport_editable()
            && clock >= self.passport.next_anniversary_check
        {
            self.passport.next_anniversary_check = clock + 60.0;
            tx.wake_at(self.passport.next_anniversary_check);
            changed |= self.award_passport_anniversaries(
                elaris_core::passport::now(),
                release,
                ANNIVERSARY_WINDOWS,
            );
        }
        changed | self.settle_impressions(clock, tx)
    }

    pub(super) fn award_passport_anniversaries(
        &mut self,
        now: u64,
        release: u64,
        windows: &[AnniversaryWindow],
    ) -> bool {
        let mut fresh = Vec::new();
        let changed = self.change_passport(|passport| {
            fresh = passport.award_anniversaries(now, Some(release), windows);
            !fresh.is_empty()
        });
        if changed {
            self.shared_passport().fresh.extend(fresh);
            self.passport.impressions_end = None;
        }
        changed
    }

    /// Fresh stamps play once while the Passport is on show, then stop being fresh.
    fn settle_impressions(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let fresh = self.shared_passport().fresh.len();
        if fresh == 0
            || !self.passport_on_show()
            || self.passport.impressions_end.is_none()
                && crate::ui::passport::card::artwork_pending(&self.passport_card())
        {
            self.passport.impressions_end = None;
            return false;
        }
        match self.passport.impressions_end {
            None => {
                let end = clock + crate::ui::passport::impression_seconds(fresh);
                self.passport.impressions_end = Some(end);
                tx.wake_at(end);
                false
            }
            Some(end) if clock >= end => {
                self.shared_passport().fresh.clear();
                self.passport.impressions_end = None;
                true
            }
            Some(_) => false,
        }
    }

    /// Whether the Passport is on screen: the About page or settings, or its expanded view.
    fn passport_on_show(&self) -> bool {
        use elaris_session::internal::InternalPage;
        self.passport.sharing
            || self.passport.editor.is_some()
            || self.browser.active_tab().is_some_and(|tab| {
                tab.internal
                    .as_ref()
                    .is_some_and(|route| match route.page() {
                        Some(InternalPage::About) => true,
                        Some(InternalPage::Settings) => {
                            self.settings_category() == crate::ui::internal::SETTINGS_ABOUT
                        }
                        _ => false,
                    })
            })
    }

    pub(crate) fn open_passport_share(&mut self) {
        if !self.passport_ready() {
            return;
        }
        self.passport.editor = None;
        self.passport.sharing = true;
        self.passport.light.rest();
    }

    pub(crate) fn close_passport_share(&mut self) {
        self.passport.sharing = false;
    }

    pub(crate) fn open_passport_editor(&mut self) {
        if !self.passport_editable() {
            return;
        }
        let (name, appearance) = {
            let passport = &self.shared_passport().passport;
            let name = if passport.has_name() {
                passport.display_name().to_owned()
            } else {
                String::new()
            };
            (name, passport.appearance())
        };
        self.passport.sharing = false;
        self.passport.editor = Some(Editor {
            name: TextEdit::new(name),
            appearance,
        });
    }

    pub(crate) fn passport_name_input(&mut self) -> &mut TextEdit {
        &mut self
            .passport
            .editor
            .get_or_insert_with(|| Editor {
                name: TextEdit::default(),
                appearance: Appearance::default(),
            })
            .name
    }

    pub(crate) fn preview_passport_palette(&mut self, palette: Palette) {
        if let Some(editor) = &mut self.passport.editor {
            editor.appearance.palette = palette;
        }
    }

    pub(crate) fn preview_passport_artwork(&mut self, artwork: Artwork) {
        if let Some(editor) = &mut self.passport.editor {
            editor.appearance.artwork = artwork;
        }
    }

    pub(crate) fn cancel_passport_editor(&mut self) {
        self.passport.editor = None;
    }

    /// Saves the editor's name and appearance and closes it.
    pub(crate) fn save_passport_editor(&mut self) {
        let Some(editor) = self.passport.editor.take() else {
            return;
        };
        let now = elaris_core::passport::now();
        self.change_passport(|passport| {
            let renamed = passport.set_display_name(editor.name.text.as_str(), now);
            passport.set_appearance(editor.appearance, now) | renamed
        });
    }

    /// Copies an image of the card.
    pub(crate) fn copy_passport_image(&mut self) {
        self.start_export(ExportAction::Copy);
    }

    /// Asks where to save an image of the card, then saves it there.
    pub(crate) fn save_passport_image(&mut self, tx: &mut Tx) {
        if self.passport.export.is_some() {
            return;
        }
        let options = FileDialogOptions {
            title: "Save Passport Image".into(),
            file_name: Some("Elaris Passport.png".into()),
            ..Default::default()
        }
        .filter("PNG image", &["png"]);
        tx.save_file(options, |state: &mut AppState, result, _| match result {
            Ok(Some(path)) => state.start_export(ExportAction::Save(path)),
            Ok(None) => {}
            Err(error) => {
                elaris_core::log::warn!("platform", "Passport save dialog failed: {error}")
            }
        });
    }

    fn start_export(&mut self, action: ExportAction) {
        if !self.passport_ready() || self.passport.export.is_some() {
            return;
        }
        let card = self.passport_card();
        let font = self.settings.font.clone();
        let result = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&result);
        let job_action = action.clone();
        let spawned = std::thread::Builder::new()
            .name("elaris-passport-export".to_owned())
            .spawn(move || {
                let rendered = export::render(card, &font).and_then(|rendered| {
                    if let ExportAction::Save(path) = &job_action {
                        rendered.save(path).map_err(|error| error.to_string())?;
                    }
                    Ok(rendered)
                });
                *slot
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(rendered);
                crate::engine::wake_all_windows();
            });
        match spawned {
            Ok(_) => self.passport.export = Some(Export { action, result }),
            Err(error) => {
                elaris_core::log::warn!("browser", "cannot start the Passport export: {error}")
            }
        }
    }

    /// Delivers a finished export: copies it, or confirms where it was saved.
    fn finish_export(&mut self, tx: &mut Tx) -> bool {
        let Some(export) = &self.passport.export else {
            return false;
        };
        let Some(result) = export
            .result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        else {
            return false;
        };
        let action = self.passport.export.take().map(|export| export.action);
        match (result, action) {
            (Ok(rendered), Some(ExportAction::Copy)) => {
                match elaris_ui::ClipboardImage::from_rgba(
                    rendered.width,
                    rendered.height,
                    &rendered.rgba,
                ) {
                    Some(image) => {
                        tx.copy_rich(elaris_ui::ClipboardContent::default().with_image(image));
                        self.toasts.show(
                            tx,
                            crate::toast::Toast::new("Passport copied").icon(&icons::COPY),
                        );
                    }
                    None => self.toasts.show(tx, "Couldn't copy the Passport"),
                }
            }
            (Ok(_), _) => self.toasts.show(tx, "Passport saved"),
            (Err(error), _) => {
                elaris_core::log::warn!("browser", "cannot export the Passport: {error}");
                self.toasts.show(tx, "Couldn't create the Passport image");
            }
        }
        true
    }
}

#[cfg(test)]
impl AppState {
    pub(crate) fn set_passport_loading(&mut self) {
        self.passport = PassportState::with_shared(Arc::new(Mutex::new(Shared::loading())));
    }

    pub(crate) fn passport_snapshot(&self) -> Passport {
        self.shared_passport().passport.clone()
    }

    /// Uses the Passport this window's storage read at launch, as the first window of a run does.
    pub(crate) fn load_passport_from_storage(&mut self) {
        let loaded = self
            .storage
            .as_ref()
            .and_then(|storage| storage.take_passport())
            .expect("storage read a Passport");
        self.passport = PassportState::with_shared(Arc::new(Mutex::new(Shared::new(
            loaded.passport,
            loaded.writable,
            loaded.created,
        ))));
    }

    pub(crate) fn share_passport_with(&mut self, other: &AppState) {
        self.passport = PassportState::with_shared(Arc::clone(&other.passport.shared));
    }
}
