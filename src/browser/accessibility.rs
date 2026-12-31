// SPDX-License-Identifier: GPL-3.0-only

//! Page accessibility trees, built only while an assistive client reads the window.

use std::collections::HashSet;

use elaris::engine_api::AccessibilityEvent;
use elaris_ui::accesskit::{Action, ActionData, ActionRequest, TreeId, TreeUpdate};

use super::Browser;
use crate::engine::ViewCommand;
use crate::page_accessibility::{Applied, PageAccessibility, tree_id};
use crate::tab::TabId;

#[derive(Default)]
pub(super) struct TabAccessibility {
    pub(super) pending: Vec<AccessibilityEvent>,
    page: PageAccessibility,
}

/// What the window should hand Rune for its page trees this turn.
#[derive(Debug, Default)]
pub(crate) struct AccessibilityChanges {
    pub(crate) updates: Vec<TreeUpdate>,
    pub(crate) removed: Vec<TreeId>,
}

impl Browser {
    pub(crate) fn accessibility_active(&self) -> bool {
        self.accessibility
    }

    /// Starts or stops page accessibility for every page in this window.
    pub(crate) fn set_accessibility(&mut self, active: bool) {
        if self.accessibility == active {
            return;
        }
        self.accessibility = active;
        let ids: Vec<TabId> = self
            .tabs
            .iter_mut()
            .filter_map(|tab| {
                tab.accessibility = None;
                (!tab.is_internal() && tab.engine.opened).then(|| tab.id())
            })
            .collect();
        for id in ids {
            self.send(id, ViewCommand::SetAccessibility(active));
        }
    }

    /// The tree Rune grafts under `tab`'s page, while page accessibility is on.
    pub(crate) fn accessibility_tree(&self, tab: TabId) -> Option<TreeId> {
        (self.accessibility
            && self
                .tab(tab)
                .is_some_and(|tab| !tab.is_internal() && !tab.asleep))
        .then(|| tree_id(tab.raw()))
    }

    /// Applies the pages' reports and returns the updates and forgotten trees for Rune.
    pub(crate) fn take_accessibility_changes(&mut self) -> AccessibilityChanges {
        let mut changes = AccessibilityChanges::default();
        let mut live = HashSet::new();
        let mut reload = Vec::new();
        if self.accessibility {
            let display_scale = self.display_scale();
            let ui_zoom = self.ui_zoom();
            for tab in self
                .tabs
                .iter_mut()
                .filter(|tab| !tab.is_internal() && !tab.asleep)
            {
                let id = tab.id();
                let tree = tree_id(id.raw());
                live.insert(tree);
                let profile = tab.profile();
                let responsive = tab
                    .responsive()
                    .filter(|_| self.selection.active() == Some(id))
                    .map(|r| r.local_scale(display_scale));
                let Some(accessibility) = &mut tab.accessibility else {
                    continue;
                };
                let zoom = tab
                    .zoom_override
                    .unwrap_or_else(|| self.zoom.get(&profile).map_or(100, |zoom| zoom.default));
                let scale = responsive.unwrap_or(f32::from(zoom) / 100.0) / ui_zoom;
                let page = &mut accessibility.page;
                for event in accessibility.pending.drain(..) {
                    if page.apply(tree, event, scale) == Applied::NeedsWholeTree {
                        reload.push(id);
                    }
                }
                page.rescale(tree, scale);
                changes.updates.extend(page.take_updates());
            }
        }
        for id in reload {
            self.send(id, ViewCommand::SetAccessibility(true));
        }
        changes.removed = self
            .accessibility_trees
            .difference(&live)
            .copied()
            .collect();
        self.accessibility_trees = live;
        changes
    }

    /// Runs an assistive client's request on a page node, if it names one of this window's pages.
    pub(crate) fn accessibility_action(&self, request: &ActionRequest) -> bool {
        let Some(tab) = self.tabs.iter().find(|tab| {
            !tab.asleep && !tab.reading() && tree_id(tab.id().raw()) == request.target_tree
        }) else {
            return false;
        };
        let node = request.target_node.0 as i64;
        let page = tab.accessibility.as_ref().map(|state| &state.page);
        let command = match (request.action, &request.data) {
            (Action::Click, _) => ViewCommand::AccessibilityAction {
                node,
                action: "press",
            },
            (Action::Focus, _) => ViewCommand::AccessibilityAction {
                node,
                action: "focus",
            },
            (Action::ScrollIntoView, _) => ViewCommand::AccessibilityAction {
                node,
                action: "scroll_into_view",
            },
            (Action::SetTextSelection, Some(ActionData::SetTextSelection(selection)))
                if selection.anchor.node == selection.focus.node =>
            {
                let Some(node) =
                    page.and_then(|page| page.selection_target(node, selection.anchor.node))
                else {
                    return false;
                };
                let offset = |index: usize| i32::try_from(index).unwrap_or(i32::MAX);
                let (a, b) = (
                    offset(selection.anchor.character_index),
                    offset(selection.focus.character_index),
                );
                ViewCommand::AccessibilitySelect {
                    node,
                    start: a.min(b),
                    end: a.max(b),
                }
            }
            (Action::SetValue | Action::ReplaceSelectedText, Some(ActionData::Value(value)))
                if page.is_some_and(|page| page.can_edit_text(node)) =>
            {
                ViewCommand::AccessibilitySetText {
                    node,
                    text: value.to_string(),
                    replace_selection: request.action == Action::ReplaceSelectedText,
                }
            }
            (Action::SetValue | Action::Increment | Action::Decrement, data) => {
                let Some(value) =
                    page.and_then(|page| page.slider_value(node, request.action, data.as_ref()))
                else {
                    return false;
                };
                ViewCommand::AccessibilitySetValue { node, value }
            }
            _ => return false,
        };
        self.send(tab.id(), command);
        true
    }
}
