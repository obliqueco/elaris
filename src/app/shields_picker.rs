// SPDX-License-Identifier: GPL-3.0-only

mod selector;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};

use elaris_core::context::ProfileId;
use elaris_core::permissions::PermissionStore;
use elaris_core::settings::Settings;
use elaris_ui::{Key, KeyEvent, Tx};

use super::AppState;
use crate::browser::Polled;
use crate::engine::ViewCommand;
use crate::tab::{Tab, TabId};
pub(crate) use selector::Choice;
use selector::{Proposal, Similar};

static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

#[derive(serde::Deserialize)]
struct Bounds {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

/// An element that has no box of its own on the page reports none.
fn outlines(json: &str) -> Vec<Bounds> {
    let rects: Vec<serde_json::Value> = serde_json::from_str(json).unwrap_or_default();
    rects
        .into_iter()
        .filter_map(|rect| serde_json::from_value(rect).ok())
        .collect()
}

pub(super) struct Picker {
    tab: TabId,
    profile: ProfileId,
    url: String,
    request: Option<u64>,
    preview: u64,
    bounds: Vec<Bounds>,
    pointer: Option<[f32; 2]>,
    above: bool,
    /// Whether an earlier pick was reviewed in this run.
    resumed: bool,
    review: Option<Review>,
}

pub(crate) struct Review {
    pub choices: Vec<Choice>,
    pub index: usize,
    pub restoring: bool,
    /// Whether to hide every element like the selected one.
    pub similar: bool,
    /// Whether to let the page scroll again.
    pub unlock: bool,
    /// Rules that let the page scroll. Empty if it already does.
    unlock_rules: Vec<String>,
    pub(super) original: String,
}

impl Review {
    pub(crate) fn rule(&self) -> &str {
        let choice = &self.choices[self.index];
        match &choice.similar {
            Some(similar) if self.similar => &similar.rule,
            _ => &choice.rule,
        }
    }

    /// The similar elements to hide along with the selected one.
    fn similar(&self) -> Option<&Similar> {
        let similar = self.choices[self.index].similar.as_ref();
        similar.filter(|_| self.similar)
    }

    /// How many elements of the page a confirmation hides.
    pub(super) fn hides(&self) -> u32 {
        self.similar().map_or(1, |similar| similar.count)
    }

    pub(crate) fn can_unlock(&self) -> bool {
        !self.unlock_rules.is_empty()
    }

    /// The rules a confirmation adds.
    pub(super) fn added(&self) -> Vec<String> {
        if self.restoring {
            return Vec::new();
        }
        let unlock = self.unlock_rules.iter().filter(|_| self.unlock);
        std::iter::once(self.rule().to_owned())
            .chain(unlock.cloned())
            .collect()
    }

    fn draft(&self) -> String {
        let mut draft = self.original.clone();
        if self.restoring {
            let rule = self.rule();
            let host = rule.split_once("##").map_or("", |(host, _)| host);
            let note = unlock_note(rule);
            let mut noted = false;
            return draft
                .split_inclusive('\n')
                .filter(|line| {
                    let line = line.trim();
                    let unlock = std::mem::replace(&mut noted, line == note);
                    let owned = unlock && selector::unlocks(host, line);
                    !(line == rule || noted || owned)
                })
                .collect();
        }
        let mut add = |line: &str| {
            if !draft.is_empty() && !draft.ends_with('\n') {
                draft.push('\n');
            }
            draft.push_str(line);
        };
        let missing = |rule: &str| !self.original.lines().any(|line| line.trim() == rule);
        let rule = self.rule();
        if missing(rule) {
            add(rule);
        }
        for unlock in self.unlock_rules.iter().filter(|_| self.unlock) {
            if missing(unlock) {
                add(&unlock_note(rule));
                add(unlock);
            }
        }
        draft
    }
}

/// The comment before each scroll rule added along with `rule`, so that restoring the element
/// removes that rule and never one the user wrote.
fn unlock_note(rule: &str) -> String {
    format!("! Scrolling unlocked with {rule}")
}

fn host(tab: &Tab) -> Option<String> {
    let host = PermissionStore::host(&tab.committed_url)?;
    let host = host.strip_suffix('.').unwrap_or(&host).to_owned();
    selector::valid_host(&host).then_some(host)
}

impl AppState {
    fn picker_target(&self) -> Option<&Tab> {
        self.browser.active_tab().filter(|tab| {
            !self.is_mini()
                && self.browser.engine_ready()
                && self.browser.input_page() == Some(tab.id())
                && (self.content_blocking_dialog.is_none() || self.element_review().is_some())
                && !tab.is_internal()
                && matches!(
                    tab.reader,
                    crate::browser::reader::Reader::Off
                        | crate::browser::reader::Reader::Ready
                        | crate::browser::reader::Reader::Checking(_)
                        | crate::browser::reader::Reader::Unavailable
                )
                && tab.devtools.is_none()
                && !tab.asleep
                && !tab.loading
                && !tab.web_fullscreen
                && tab.crash.is_none()
                && tab.error.is_none()
                && !tab.surface.graphics_error()
                && tab.page_dialog.is_none()
                && tab.pending_view_reset.is_none()
                && tab.url == tab.committed_url
        })
    }

    pub(crate) fn can_start_shields_picker(&self) -> bool {
        self.shields_picker.is_none()
            && self.filter_save.is_none()
            && self.picker_target().and_then(host).is_some()
            && self.page_owner().is_ok()
    }

    pub(crate) fn toggle_element_picker(&mut self, tx: &mut Tx) {
        if self.dismiss_element_picker(tx) {
            return;
        }
        let message = if self.filter_save.is_some() {
            "Saving custom filters…"
        } else if self
            .browser
            .active_tab()
            .is_some_and(|tab| tab.devtools.is_some())
        {
            "Close Developer Tools to hide elements"
        } else if self
            .site_shields()
            .is_some_and(|site| !site.enabled || site.paused || site.excluded)
        {
            "Turn on Shields for this site to hide elements"
        } else if !self.can_start_shields_picker() {
            "Open a loaded web page to hide elements"
        } else {
            self.start_shields_picker(tx);
            return;
        };
        self.toasts.show(tx, message);
    }

    pub(crate) fn dismiss_element_picker(&mut self, tx: &mut Tx) -> bool {
        if self.shields_picker.is_none() {
            return false;
        }
        self.cancel_shields_picker();
        tx.focus(crate::ui::viewport::page_focus_key(&self.browser), false);
        true
    }

    pub(crate) fn element_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if event.key == Key::Escape {
            return self.dismiss_element_picker(tx);
        }
        if event.edit_command() == Some('z') && !event.mods.shift && !tx.key_repeat() {
            return self.undo_element(tx);
        }
        if event.mods != Default::default() {
            return false;
        }
        let Some(review) = self.element_review() else {
            return false;
        };
        let index = review.index;
        match event.key {
            Key::Up => self.select_element(index + 1),
            Key::Down => self.select_element(index.saturating_sub(1)),
            Key::Enter => {
                if tx.focused() != Some(crate::ui::viewport::page_focus_key(&self.browser)) {
                    return false;
                }
                if !tx.key_repeat() {
                    self.save_custom_content_blocker_rules(tx);
                }
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn forget_filter_undo(&mut self) {
        self.filter_undo = None;
    }

    pub(crate) fn undo_element(&mut self, tx: &mut Tx) -> bool {
        let Some((tab, Some(toast))) = self.filter_undo else {
            return false;
        };
        if tx.focused() != Some(crate::ui::viewport::page_focus_key(&self.browser))
            || self.omnibox.open
            || self.find_open
            || self.page_menu.open()
            || self.element_review().is_some()
            || self.element_pending()
            || self
                .picker_target()
                .is_none_or(|t| t.id() != tab || t.ime_caret.is_some())
            || self
                .toasts
                .shown
                .last()
                .is_none_or(|shown| shown.id != toast)
        {
            return false;
        }
        crate::toast::Toasts::run_action(self, toast, tx);
        true
    }

    pub(crate) fn start_shields_picker(&mut self, tx: &mut Tx) {
        if !self.can_start_shields_picker() {
            return;
        }
        let Some(tab) = self.browser.active_tab() else {
            return;
        };
        let id = tab.id();
        self.shields_picker = Some(Picker {
            tab: id,
            profile: tab.profile(),
            url: tab.committed_url.clone(),
            request: None,
            preview: 0,
            bounds: Vec::new(),
            pointer: None,
            above: false,
            resumed: false,
            review: None,
        });
        self.filter_undo = None;
        let point = self.browser.begin_element_pick(id);
        if tx.is_hovered(crate::ui::viewport::page_focus_key(&self.browser)) {
            self.preview_element(id, Some(point));
        }
        self.omnibox.close();
        self.site_permissions_open = false;
        self.dismiss_find();
        self.dismiss_page_menu();
        tx.focus(crate::ui::viewport::page_focus_key(&self.browser), false);
    }

    pub(crate) fn picking_element(&self, id: TabId) -> bool {
        self.shields_picker.as_ref().is_some_and(|picker| {
            picker.tab == id
                && self.picker_target().is_some_and(|tab| {
                    tab.id() == id
                        && tab.profile() == picker.profile
                        && tab.committed_url == picker.url
                })
        })
    }

    pub(crate) fn cancel_shields_picker(&mut self) {
        if let Some(picker) = self.shields_picker.take() {
            self.browser.send(
                picker.tab,
                ViewCommand::PreviewElement {
                    request_id: 0,
                    point: None,
                    depth: None,
                    classes: 0,
                },
            );
            if picker.review.is_some() {
                self.close_content_blocking_dialog();
            }
        }
    }

    /// Ends the current review and waits for another click, until Escape.
    pub(super) fn resume_shields_picker(&mut self, tx: &mut Tx) {
        let Some(picker) = &mut self.shields_picker else {
            return;
        };
        picker.review = None;
        picker.request = None;
        picker.above = false;
        picker.resumed = true;
        let id = picker.tab;
        self.close_content_blocking_dialog();
        self.preview_element(id, None);
        tx.focus(crate::ui::viewport::page_focus_key(&self.browser), false);
    }

    /// What the picker waits for, and what Escape does meanwhile.
    pub(crate) fn picker_hint(&self) -> (&'static str, &'static str) {
        match &self.shields_picker {
            Some(picker) if picker.request.is_some() => ("Selecting…", "Escape cancels"),
            Some(picker) if picker.resumed => ("Click another element to hide", "Escape when done"),
            _ => ("Click an element to hide", "Escape cancels"),
        }
    }

    pub(crate) fn preview_element(&mut self, id: TabId, point: Option<[f32; 2]>) {
        let Some(picker) = &mut self.shields_picker else {
            return;
        };
        if picker.tab != id || picker.request.is_some() || picker.review.is_some() {
            return;
        }
        picker.pointer = point;
        if point.is_none() {
            picker.preview = 0;
            picker.bounds.clear();
        } else if picker.preview == 0 {
            picker.preview = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
        }
        let scale = self.browser.scale();
        self.browser.send(
            id,
            ViewCommand::PreviewElement {
                request_id: picker.preview,
                point: point.map(|p| p.map(|pos| crate::input::device(pos, scale))),
                depth: None,
                classes: 0,
            },
        );
    }

    /// A zoom reply can arrive after the pointer has moved or left the page.
    pub(crate) fn refresh_element_preview(&mut self, id: TabId, point: Option<[f32; 2]>) {
        if let Some(picker) = &mut self.shields_picker
            && picker.tab == id
            && picker.request.is_none()
            && picker.review.is_none()
            && let Some(point) = point.or(picker.pointer)
        {
            // The outlines of the last request are where the elements used to be.
            picker.preview = 0;
            picker.bounds.clear();
            self.preview_element(id, Some(point));
        }
    }

    /// The outlined elements, clipped to the page.
    pub(crate) fn element_bounds(&self, tab: &Tab) -> Vec<[f32; 4]> {
        let Some(picker) = self.shields_picker.as_ref().filter(|p| p.tab == tab.id()) else {
            return Vec::new();
        };
        let visible = |rect| self.visible_bounds(tab, picker.pointer, rect);
        picker.bounds.iter().filter_map(visible).collect()
    }

    fn visible_bounds(
        &self,
        tab: &Tab,
        pointer: Option<[f32; 2]>,
        rect: &Bounds,
    ) -> Option<[f32; 4]> {
        let (width, height, _) = tab.engine.viewport?;
        let zoom = f32::from(self.browser.page_zoom(tab)) / 100.0 / self.browser.ui_zoom();
        let x = (rect.x * zoom).max(0.0);
        let y = (rect.y * zoom).max(0.0);
        let right = ((rect.x + rect.width) * zoom).min(width as f32 / self.browser.scale());
        let bottom = ((rect.y + rect.height) * zoom).min(height as f32 / self.browser.scale());
        // A hit test that misses produces no callback. Never leave an earlier outline behind.
        if let Some([px, py]) = pointer
            && (px < x || px > right || py < y || py > bottom)
        {
            return None;
        }
        (right > x && bottom > y).then_some([x, y, right - x, bottom - y])
    }

    pub(crate) fn element_pending(&self) -> bool {
        self.filter_save.is_some()
            || self.custom_filter_validation.is_pending()
            || self
                .shields_picker
                .as_ref()
                .is_some_and(|p| p.request.is_some())
    }

    pub(super) fn recheck_element(&mut self) {
        let Some(picker) = &mut self.shields_picker else {
            return;
        };
        let Some(review) = &picker.review else {
            return;
        };
        let request_id = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
        picker.request = Some(request_id);
        self.browser.send(
            picker.tab,
            ViewCommand::RecheckElement {
                request_id,
                depth: review.index as u8,
            },
        );
    }

    pub(crate) fn element_review(&self) -> Option<&Review> {
        self.shields_picker.as_ref()?.review.as_ref()
    }

    pub(crate) fn picker_above(&self) -> bool {
        self.shields_picker.as_ref().is_some_and(|p| p.above)
    }

    pub(super) fn hidden_elements<'a>(
        filters: &'a str,
        host: &'a str,
    ) -> impl DoubleEndedIterator<Item = &'a str> {
        filters.lines().map(str::trim).filter(move |line| {
            line.strip_prefix(host)
                .and_then(|s| s.strip_prefix("##"))
                .is_some_and(|selector| {
                    !selector.is_empty()
                        && !selector.starts_with("+js(")
                        && !selector.contains(":style(")
                })
        })
    }

    /// The filters the picker edits for the active page. Those of private windows are never saved.
    pub(super) fn page_filters(&self) -> String {
        if self.browser.private {
            return self.shared.shields.private_filters();
        }
        let settings = self.site_preferences().0;
        settings.content_blocking.custom_filters.clone()
    }

    /// Whether [`Self::page_filters`] is `text`, without copying the filters.
    fn page_filters_are(&self, text: &str) -> bool {
        if self.browser.private {
            return self.shared.shields.private_filters_are(text);
        }
        let same = |settings: &Settings| settings.content_blocking.custom_filters == text;
        match self.page_owner() {
            Ok(None) => same(&self.settings),
            Ok(Some(owner)) => owner
                .shared()
                .read_settings(same)
                .unwrap_or_else(|| self.page_filters() == text),
            Err(()) => text.is_empty(),
        }
    }

    pub(super) fn restore_shields_elements(&mut self, host: &str, tx: &mut Tx) {
        if !self.can_start_shields_picker() {
            return;
        }
        let choices: Vec<_> = Self::hidden_elements(&self.page_filters(), host)
            .rev()
            .map(|rule| Choice {
                rule: rule.to_owned(),
                similar: None,
            })
            .collect();
        if !choices.is_empty() {
            self.start_shields_picker(tx);
            if let Some(picker) = &self.shields_picker
                && picker.preview != 0
            {
                self.preview_element(picker.tab, None);
            }
            let unlock = Vec::new();
            self.review_elements(Proposal { choices, unlock }, true);
        }
    }

    fn review_elements(&mut self, proposal: Proposal, restoring: bool) {
        let original = self.page_filters();
        let Some(picker) = &mut self.shields_picker else {
            return;
        };
        picker.review = Some(Review {
            choices: proposal.choices,
            index: 0,
            restoring,
            similar: false,
            unlock: false,
            unlock_rules: proposal.unlock,
            original,
        });
        self.select_element(0);
    }

    pub(crate) fn select_element(&mut self, index: usize) {
        if self.element_pending() {
            return;
        }
        let Some(picker) = &mut self.shields_picker else {
            return;
        };
        let Some(review) = &mut picker.review else {
            return;
        };
        if index >= review.choices.len() {
            return;
        }
        review.index = index;
        review.similar = false;
        if !review.restoring {
            picker.bounds.clear();
            self.outline_review();
        }
        self.draft_element_rules();
    }

    /// Asks for the outlines of what the review would hide. The current ones stay until then.
    fn outline_review(&mut self) {
        let Some(picker) = &mut self.shields_picker else {
            return;
        };
        let Some(review) = &picker.review else {
            return;
        };
        picker.preview = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
        self.browser.send(
            picker.tab,
            ViewCommand::PreviewElement {
                request_id: picker.preview,
                point: None,
                depth: Some(review.index as u8),
                classes: review.similar().map_or(0, |similar| similar.classes),
            },
        );
    }

    pub(crate) fn toggle_similar_elements(&mut self) {
        if self.change_review(|review| review.similar = !review.similar) {
            self.outline_review();
        }
    }

    pub(crate) fn toggle_scroll_unlock(&mut self) {
        let _ = self.change_review(|review| review.unlock = !review.unlock);
    }

    fn change_review(&mut self, change: impl FnOnce(&mut Review)) -> bool {
        if self.element_pending() {
            return false;
        }
        let review = self
            .shields_picker
            .as_mut()
            .and_then(|picker| picker.review.as_mut());
        let Some(review) = review else {
            return false;
        };
        change(review);
        self.draft_element_rules();
        true
    }

    fn draft_element_rules(&mut self) {
        let Some(draft) = self.element_review().map(Review::draft) else {
            return;
        };
        self.custom_filter_validation.cancel();
        self.content_blocking_dialog = Some(super::ContentBlockingDialog::CustomRules);
        self.content_blocking_error = None;
        self.custom_content_blocker_filters = elaris_ui::TextEdit::new(draft);
    }

    pub(crate) fn pick_shields_element(&mut self, id: TabId, point: [f32; 2]) {
        if self.picking_element(id)
            && self.filter_save.is_none()
            && let Some(picker) = &mut self.shields_picker
            && picker.request.is_none()
            && picker.review.is_none()
        {
            let request_id = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
            picker.request = Some(request_id);
            picker.pointer = None;
            picker.preview = 0;
            picker.bounds.clear();
            picker.above = self
                .browser
                .tab(id)
                .and_then(|tab| tab.engine.viewport)
                .is_some_and(|(_, height, _)| {
                    point[1] * self.browser.scale() > height as f32 / 2.0
                });
            let point = point.map(|pos| crate::input::device(pos, self.browser.scale()));
            self.browser
                .send(id, ViewCommand::PickElement { request_id, point });
        }
    }

    pub(super) fn poll_shields_picker(&mut self, polled: &Polled, tx: &mut Tx) -> bool {
        if let Some((id, toast)) = self.filter_undo
            && (polled.engine_restarted
                || polled.committed.iter().any(|(tab, ..)| *tab == id)
                || self.picker_target().is_none_or(|tab| tab.id() != id)
                || toast.is_some_and(|id| !self.toasts.shown.iter().any(|shown| shown.id == id)))
        {
            self.filter_undo = None;
        }
        let Some(picker) = &self.shields_picker else {
            return false;
        };
        if !self.picking_element(picker.tab)
            || self.omnibox.open
            || self.find_open
            || self.page_menu.open()
            || self.site_permissions_open
            || self.page_owner().is_err()
            || polled.engine_restarted
            || polled.committed.iter().any(|(id, ..)| *id == picker.tab)
        {
            self.cancel_shields_picker();
            return true;
        }
        let picker = self.shields_picker.as_mut().unwrap();
        let mut changed = false;
        if picker.preview != 0
            && let Some((_, _, json)) = polled
                .element_overlays
                .iter()
                .rev()
                .find(|(id, request, _)| *id == picker.tab && *request == picker.preview)
        {
            picker.bounds = outlines(json);
            changed = true;
        }
        let picker = self.shields_picker.as_ref().unwrap();
        if let Some(review) = &picker.review
            && !self.page_filters_are(&review.original)
        {
            if review.restoring {
                self.cancel_shields_picker();
            } else {
                self.resume_shields_picker(tx);
            }
            self.toasts
                .show(tx, "Filters changed. Select the element again.");
            return true;
        }
        let Some((_, _, path)) = polled
            .picked_elements
            .iter()
            .find(|(id, request, _)| *id == picker.tab && Some(*request) == picker.request)
        else {
            return changed;
        };
        let Some(host) = self.picker_target().and_then(host) else {
            self.cancel_shields_picker();
            return true;
        };
        if self
            .site_shields()
            .is_none_or(|site| !site.enabled || site.paused || site.excluded)
        {
            self.cancel_shields_picker();
            self.toasts.show(tx, "Shields is off for this site");
            return true;
        }
        let proposal = selector::propose(&host, path);
        if let Some(review) = &picker.review {
            let choice = proposal
                .as_ref()
                .and_then(|proposal| proposal.choices.first());
            // How many elements the reviewed rule hides now.
            let count = choice.and_then(|choice| match &choice.similar {
                Some(similar) if review.similar => {
                    (similar.rule == review.rule()).then_some(similar.count)
                }
                _ => (!review.similar && choice.rule == review.rule()).then_some(1),
            });
            if let Some(count) = count.filter(|count| *count != review.hides()) {
                let picker = self.shields_picker.as_mut().unwrap();
                picker.request = None;
                let review = picker.review.as_mut().unwrap();
                if let Some(similar) = &mut review.choices[review.index].similar {
                    similar.count = count;
                }
                self.outline_review();
                self.toasts.show(
                    tx,
                    format!("This now hides {count} elements. Confirm again."),
                );
            } else if count.is_some() {
                let filters = self.custom_content_blocker_filters.text.clone();
                self.commit_custom_content_blocker_rules(filters, tx);
            } else {
                self.resume_shields_picker(tx);
                self.toasts
                    .show(tx, "The page changed. Select the element again.");
            }
            return true;
        }
        let Some(proposal) = proposal else {
            let picker_tab = picker.tab;
            self.shields_picker.as_mut().unwrap().request = None;
            self.preview_element(picker_tab, None);
            self.toasts.show(
                tx,
                "No safe filter for this element. Try another or press Esc.",
            );
            return true;
        };
        self.shields_picker.as_mut().unwrap().request = None;
        self.review_elements(proposal, false);
        true
    }
}
