// SPDX-License-Identifier: GPL-3.0-only

//! A page's accessibility tree, kept from Ladybird's whole trees and numbered changes, and turned
//! into the AccessKit updates Rune grafts under the page's element.

use std::collections::{HashMap, HashSet};

use crate::engine_api::{AccessibilityEvent, AccessibilityNode};
use elaris_ui::accesskit::{
    Action, ActionData, Live, Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo, TreeUpdate, Uuid,
};

/// High bits of every page tree's id, so page trees never collide with other grafted trees.
const TREE_ID_PREFIX: u128 = 0x454c_4152_4953_5041_u128 << 64;

/// What the page asked of the browser after an event: nothing, or its whole tree again.
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    Done,
    /// A change didn't fit the tree held; ask the page for the whole tree.
    NeedsWholeTree,
}

/// One page's accessibility tree and the AccessKit updates not yet handed to Rune.
#[derive(Debug, Default)]
pub struct PageAccessibility {
    nodes: HashMap<i64, AccessibilityNode>,
    /// Each node's parent, kept as nodes arrive so set positions and table cells find theirs.
    parents: HashMap<i64, i64>,
    root: Option<i64>,
    seq: Option<u64>,
    focus: Option<i64>,
    /// Points per CSS pixel the bounds were last converted with.
    scale: f32,
    pending: Vec<TreeUpdate>,
}

/// The id Rune grafts a tab's page tree under.
pub fn tree_id(tab: u64) -> TreeId {
    TreeId(Uuid::from_u128(TREE_ID_PREFIX | u128::from(tab)))
}

impl PageAccessibility {
    /// Applies what the page reported. `scale` converts its CSS pixels to points (the page zoom).
    pub fn apply(&mut self, tree: TreeId, event: AccessibilityEvent, scale: f32) -> Applied {
        match event {
            AccessibilityEvent::Tree { seq, nodes } => {
                self.root = nodes.first().map(|node| node.id);
                self.nodes = nodes.into_iter().map(|node| (node.id, node)).collect();
                self.parents = self
                    .nodes
                    .values()
                    .flat_map(|node| node.children.iter().map(|child| (*child, node.id)))
                    .collect();
                self.seq = Some(seq);
                self.focus = self
                    .nodes
                    .values()
                    .find(|node| node.focused)
                    .map(|node| node.id);
                self.scale = scale;
                let reachable = self.reachable();
                self.keep_focus_in(&reachable);
                self.push_whole(tree);
            }
            AccessibilityEvent::Change {
                base,
                seq,
                nodes,
                removed,
            } => {
                if self.seq != Some(base) {
                    return Applied::NeedsWholeTree;
                }
                let before = self.reachable();
                let removed_nodes = !removed.is_empty();
                for id in removed {
                    self.nodes.remove(&id);
                    self.parents.remove(&id);
                }
                let mut changed: Vec<i64> = nodes.iter().map(|node| node.id).collect();
                for node in nodes {
                    if node.focused {
                        self.focus = Some(node.id);
                    }
                    for child in &node.children {
                        self.parents.insert(*child, node.id);
                    }
                    self.nodes.insert(node.id, node);
                }
                let reachable = self.reachable();
                // Blank text is left out of the graft, so it needs no update of its own. One that
                // just went blank is removed through its parent's child list instead.
                let dropped: Vec<i64> = changed
                    .iter()
                    .copied()
                    .filter(|id| before.contains(id) && !reachable.contains(id))
                    .filter_map(|id| self.parents.get(&id).copied())
                    .collect();
                changed.retain(|id| !self.nodes.get(id).is_some_and(blank_text));
                changed.extend(dropped);
                if changed.iter().any(|id| !reachable.contains(id)) {
                    // The stored tree no longer matches AccessKit's, so refuse later changes too
                    // until the page sends a whole tree.
                    self.seq = None;
                    return Applied::NeedsWholeTree;
                }
                if removed_nodes {
                    // AccessKit removes nodes through their parent's child list.
                    changed.extend(reachable.iter().copied().filter(|id| {
                        self.nodes[id]
                            .children
                            .iter()
                            .any(|child| !self.nodes.contains_key(child))
                    }));
                    changed.sort_unstable();
                    changed.dedup();
                }
                self.seq = Some(seq);
                self.keep_focus_in(&reachable);
                self.add_dependents(&mut changed, &reachable);
                // A subtree that just became reachable is new to AccessKit, and its parent may not
                // be in this update, which AccessKit rejects. Graft the whole tree instead.
                let grafted = reachable.iter().any(|id| !before.contains(id));
                if grafted || scale != self.scale {
                    self.scale = scale;
                    self.push_whole(tree);
                } else {
                    self.push(tree, &changed, false);
                }
            }
            AccessibilityEvent::Focus(id) => {
                self.focus = self.reachable().contains(&id).then_some(id);
                self.push(tree, &[], false);
            }
        }
        Applied::Done
    }

    /// The value a slider would take after `action`, kept inside its range. `None` when the node
    /// isn't a slider holding a value, or the action isn't one that changes it.
    pub fn slider_value(
        &self,
        node: i64,
        action: Action,
        data: Option<&ActionData>,
    ) -> Option<f64> {
        let slider = self.nodes.get(&node)?;
        let current = slider.value_numeric?;
        let step = slider.value_step.filter(|step| *step > 0.0).unwrap_or(1.0);
        let target = match (action, data) {
            (Action::SetValue, Some(ActionData::NumericValue(value))) => *value,
            (Action::Increment, _) => current + step,
            (Action::Decrement, _) => current - step,
            _ => return None,
        };
        let low = slider.value_minimum.unwrap_or(f64::MIN);
        let high = slider.value_maximum.unwrap_or(f64::MAX);
        Some(target.clamp(low, high))
    }

    /// Converts every node again after the page zoom changed.
    pub fn rescale(&mut self, tree: TreeId, scale: f32) {
        if self.root.is_some() && scale != self.scale {
            self.scale = scale;
            self.push_whole(tree);
        }
    }

    pub fn take_updates(&mut self) -> Vec<TreeUpdate> {
        std::mem::take(&mut self.pending)
    }

    /// Forgets a focus the update no longer holds. AccessKit panics on a focus outside the tree,
    /// which a removed or detached focused node would otherwise leave behind.
    fn keep_focus_in(&mut self, reachable: &HashSet<i64>) {
        self.focus = self.focus.filter(|id| reachable.contains(id));
    }

    /// Ids of the nodes reached from the root. AccessKit rejects a node no parent in the update
    /// holds, so detached nodes the page still reports are left out.
    fn reachable(&self) -> HashSet<i64> {
        let mut seen = HashSet::new();
        let mut stack: Vec<i64> = self.root.into_iter().collect();
        while let Some(id) = stack.pop() {
            if let Some(node) = self.nodes.get(&id)
                && !blank_text(node)
                && seen.insert(id)
            {
                stack.extend(node.children.iter().copied());
            }
        }
        seen
    }

    /// Adds the nodes whose own data follows their parent's: a list's items and a row's cells
    /// carry their place among their siblings, which a change to the parent's children moves.
    fn add_dependents(&self, changed: &mut Vec<i64>, reachable: &HashSet<i64>) {
        let mut more: Vec<i64> = Vec::new();
        for id in changed.iter() {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            more.extend(
                node.children
                    .iter()
                    .copied()
                    .filter(|child| reachable.contains(child))
                    .filter(|child| {
                        self.nodes
                            .get(child)
                            .is_some_and(|child| in_set(role(child)) || is_cell(role(child)))
                    }),
            );
        }
        changed.extend(more);
        changed.sort_unstable();
        changed.dedup();
    }

    fn push_whole(&mut self, tree: TreeId) {
        let ids: Vec<i64> = self.reachable().into_iter().collect();
        self.push(tree, &ids, true);
    }

    fn push(&mut self, tree: TreeId, ids: &[i64], whole: bool) {
        let Some(root) = self.root else { return };
        let nodes = ids
            .iter()
            .filter_map(|id| self.nodes.get(id))
            .map(|node| (node_id(node.id), self.node(node)))
            .collect();
        self.pending.push(TreeUpdate {
            nodes,
            tree: whole.then(|| TreeInfo {
                root: node_id(root),
                toolkit_name: Some("Ladybird".into()),
                toolkit_version: None,
            }),
            tree_id: tree,
            focus: node_id(self.focus.unwrap_or(root)),
        });
    }

    /// Where the node sits: its place among its siblings, its table cell or the table's size, and
    /// the properties a reader announces about it.
    fn set_structure(&self, node: &mut Node, page: &AccessibilityNode, role: Role) {
        if !page.language.is_empty() {
            node.set_language(page.language.as_str());
        }
        if !page.keybinding.is_empty() {
            node.set_keyboard_shortcut(page.keybinding.as_str());
        }
        if page.multi_selectable {
            node.set_multiselectable();
        }
        if page.visited {
            node.set_visited();
        }
        if in_set(role) {
            let siblings = self.siblings(page.id, role);
            if let Some(at) = siblings.iter().position(|id| *id == page.id) {
                node.set_position_in_set(at + 1);
                node.set_size_of_set(siblings.len());
            }
        }
        if matches!(role, Role::Table | Role::Grid) {
            if let Some(rows) = page.table_rows.and_then(|n| usize::try_from(n).ok()) {
                node.set_row_count(rows);
            }
            if let Some(columns) = page.table_columns.and_then(|n| usize::try_from(n).ok()) {
                node.set_column_count(columns);
            }
        }
        if (role == Role::Row || is_cell(role))
            && let Some(row) = page.table_row.and_then(|n| usize::try_from(n).ok())
        {
            node.set_row_index(row);
        }
        if is_cell(role) {
            if let Some(column) = page.cell_column.and_then(|n| usize::try_from(n).ok()) {
                node.set_column_index(column);
            }
            if let Some(span) = page.column_span.and_then(|n| usize::try_from(n).ok()) {
                node.set_column_span(span);
            }
            if let Some(span) = page.row_span.and_then(|n| usize::try_from(n).ok()) {
                node.set_row_span(span);
            }
        }
    }

    /// The nodes of `role` among `id`'s parent's children, in order: the set `id` is counted in.
    fn siblings(&self, id: i64, role: Role) -> Vec<i64> {
        let Some(parent) = self
            .parents
            .get(&id)
            .and_then(|parent| self.nodes.get(parent))
        else {
            return vec![id];
        };
        parent
            .children
            .iter()
            .copied()
            .filter(|child| {
                self.nodes
                    .get(child)
                    .is_some_and(|node| self::role(node) == role)
            })
            .collect()
    }

    fn node(&self, page: &AccessibilityNode) -> Node {
        let role = role(page);
        let mut node = Node::new(role);
        node.set_children(
            page.children
                .iter()
                .filter(|id| self.nodes.get(id).is_some_and(|child| !blank_text(child)))
                .copied()
                .map(node_id)
                .collect::<Vec<_>>(),
        );
        let [x, y, w, h] = page.bounds.map(|v| f64::from(v as f32 * self.scale));
        node.set_bounds(Rect {
            x0: x,
            y0: y,
            x1: x + w.max(0.0),
            y1: y + h.max(0.0),
        });
        if !page.name.is_empty() {
            node.set_label(page.name.as_str());
        }
        if !page.description.is_empty() {
            node.set_description(page.description.as_str());
        }
        if !page.value.is_empty() && !page.password {
            node.set_value(page.value.as_str());
        }
        if !page.url.is_empty() {
            node.set_url(page.url.as_str());
        }
        if page.heading_level > 0 {
            node.set_level(page.heading_level as usize);
        } else if page.level > 0 {
            node.set_level(page.level as usize);
        }
        match page.checked {
            1 => node.set_toggled(Toggled::False),
            2 => node.set_toggled(Toggled::True),
            3 => node.set_toggled(Toggled::Mixed),
            _ if page.pressed => node.set_toggled(Toggled::True),
            _ => {}
        }
        match page.expanded {
            1 => node.set_expanded(false),
            2 => node.set_expanded(true),
            _ => {}
        }
        match page.live.as_str() {
            "assertive" => node.set_live(Live::Assertive),
            "polite" => node.set_live(Live::Polite),
            _ => {}
        }
        if page.selected {
            node.set_selected(true);
        }
        if page.disabled {
            node.set_disabled();
        }
        if page.read_only {
            node.set_read_only();
        }
        if page.required {
            node.set_required();
        }
        if page.invalid {
            node.set_invalid(elaris_ui::accesskit::Invalid::True);
        }
        if let Some(value) = page.value_numeric {
            node.set_numeric_value(value);
        }
        if let Some(value) = page.value_minimum {
            node.set_min_numeric_value(value);
        }
        if let Some(value) = page.value_maximum {
            node.set_max_numeric_value(value);
        }
        if let Some(value) = page.value_step {
            node.set_numeric_value_step(value);
        }
        self.set_structure(&mut node, page, role);
        if role != Role::Label && !page.disabled {
            node.add_action(Action::Focus);
            node.add_action(Action::ScrollIntoView);
            if presses(role) {
                node.add_action(Action::Click);
            }
            // Ladybird sets a value for range inputs only, so only a slider offers to be set.
            if role == Role::Slider && page.value_numeric.is_some() {
                node.add_action(Action::SetValue);
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
            }
        }
        node
    }
}

/// Text made only of whitespace, as the page's markup indentation leaves between elements. It
/// says nothing to a reader and would only add a stop for each gap, so the graft drops it.
fn blank_text(node: &AccessibilityNode) -> bool {
    node.role == "text leaf" && node.name.trim().is_empty()
}

fn in_set(role: Role) -> bool {
    matches!(
        role,
        Role::ListItem
            | Role::ListBoxOption
            | Role::Tab
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::TreeItem
            | Role::RadioButton
    )
}

fn is_cell(role: Role) -> bool {
    matches!(
        role,
        Role::Cell | Role::GridCell | Role::ColumnHeader | Role::RowHeader
    )
}

fn node_id(id: i64) -> NodeId {
    NodeId(id as u64)
}

/// Roles a click activates, as a pointer press on the element would.
fn presses(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::Link
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::Tab
            | Role::ListBoxOption
            | Role::TreeItem
            | Role::ComboBox
            | Role::DisclosureTriangle
    )
}

/// AccessKit's role for a page node's ARIA role.
fn role(node: &AccessibilityNode) -> Role {
    if node.editable {
        return if node.password {
            Role::PasswordInput
        } else if node.multiline {
            Role::MultilineTextInput
        } else {
            Role::TextInput
        };
    }
    match node.role.as_str() {
        "text leaf" => Role::Label,
        "document" | "rootwebarea" => Role::Document,
        "iframe" => Role::Iframe,
        "button" => Role::Button,
        "link" => Role::Link,
        "heading" => Role::Heading,
        "paragraph" => Role::Paragraph,
        "image" | "img" => Role::Image,
        "figure" => Role::Figure,
        "checkbox" => Role::CheckBox,
        "radio" => Role::RadioButton,
        "radiogroup" => Role::RadioGroup,
        "switch" => Role::Switch,
        "slider" => Role::Slider,
        "spinbutton" => Role::SpinButton,
        "progressbar" => Role::ProgressIndicator,
        "meter" => Role::Meter,
        "combobox" => Role::ComboBox,
        "listbox" => Role::ListBox,
        "option" => Role::ListBoxOption,
        "list" => Role::List,
        "listitem" => Role::ListItem,
        "menu" => Role::Menu,
        "menubar" => Role::MenuBar,
        "menuitem" => Role::MenuItem,
        "menuitemcheckbox" => Role::MenuItemCheckBox,
        "menuitemradio" => Role::MenuItemRadio,
        "tab" => Role::Tab,
        "tablist" => Role::TabList,
        "tabpanel" => Role::TabPanel,
        "table" => Role::Table,
        "grid" => Role::Grid,
        "rowgroup" => Role::RowGroup,
        "caption" => Role::Caption,
        "row" => Role::Row,
        "cell" | "gridcell" => Role::Cell,
        "columnheader" => Role::ColumnHeader,
        "rowheader" => Role::RowHeader,
        "tree" => Role::Tree,
        "treeitem" => Role::TreeItem,
        "dialog" => Role::Dialog,
        "alertdialog" => Role::AlertDialog,
        "alert" => Role::Alert,
        "status" => Role::Status,
        "navigation" => Role::Navigation,
        "main" => Role::Main,
        "banner" => Role::Banner,
        "contentinfo" => Role::ContentInfo,
        "complementary" => Role::Complementary,
        "region" => Role::Region,
        "search" => Role::Search,
        "form" => Role::Form,
        "article" => Role::Article,
        "separator" => Role::Splitter,
        "toolbar" => Role::Toolbar,
        "tooltip" => Role::Tooltip,
        "group" => Role::Group,
        "textbox" | "searchbox" => Role::TextInput,
        _ => Role::GenericContainer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: i64, role: &str, children: &[i64]) -> AccessibilityNode {
        AccessibilityNode {
            id,
            role: role.into(),
            name: format!("node {id}"),
            children: children.to_vec(),
            bounds: [10, 20, 100, 40],
            ..AccessibilityNode::default()
        }
    }

    #[test]
    fn detached_nodes_stay_out_of_the_graft() {
        let tree = tree_id(7);
        let mut page = PageAccessibility::default();
        let whole = AccessibilityEvent::Tree {
            seq: 1,
            nodes: vec![
                node(1, "document", &[2]),
                node(2, "button", &[]),
                node(9, "link", &[]),
            ],
        };
        assert_eq!(page.apply(tree, whole, 1.0), Applied::Done);
        let ids: Vec<NodeId> = page.take_updates()[0]
            .nodes
            .iter()
            .map(|(id, _)| *id)
            .collect();
        assert!(!ids.contains(&NodeId(9)));

        let orphan = AccessibilityEvent::Change {
            base: 1,
            seq: 2,
            nodes: vec![node(10, "link", &[])],
            removed: vec![],
        };
        assert_eq!(page.apply(tree, orphan, 1.0), Applied::NeedsWholeTree);
    }

    #[test]
    fn a_whole_tree_then_changes_become_graftable_updates() {
        let tree = tree_id(7);
        let mut page = PageAccessibility::default();
        let whole = AccessibilityEvent::Tree {
            seq: 1,
            nodes: vec![node(1, "document", &[2]), node(2, "button", &[])],
        };
        assert_eq!(page.apply(tree, whole, 2.0), Applied::Done);
        let updates = page.take_updates();
        assert_eq!(updates.len(), 1);
        assert_eq!(
            updates[0].tree.as_ref().map(|info| info.root),
            Some(NodeId(1))
        );
        let (_, button) = updates[0]
            .nodes
            .iter()
            .find(|(id, _)| *id == NodeId(2))
            .unwrap();
        assert_eq!(button.role(), Role::Button);
        assert!(button.supports_action(Action::Click));
        assert_eq!(button.bounds().map(|r| (r.x0, r.y1)), Some((20.0, 120.0)));

        let stale = AccessibilityEvent::Change {
            base: 5,
            seq: 6,
            nodes: Vec::new(),
            removed: Vec::new(),
        };
        assert_eq!(page.apply(tree, stale, 2.0), Applied::NeedsWholeTree);

        let mut renamed = node(2, "button", &[]);
        renamed.focused = true;
        let change = AccessibilityEvent::Change {
            base: 1,
            seq: 2,
            nodes: vec![renamed],
            removed: Vec::new(),
        };
        assert_eq!(page.apply(tree, change, 2.0), Applied::Done);
        let updates = page.take_updates();
        assert!(updates[0].tree.is_none() && updates[0].nodes.len() == 1);
        assert_eq!(updates[0].focus, NodeId(2));

        page.rescale(tree, 1.0);
        assert!(
            page.take_updates()[0].tree.is_some(),
            "a zoom change resends the whole tree"
        );
    }

    #[test]
    fn focus_never_names_a_node_outside_the_tree() {
        let tree = tree_id(7);
        let mut page = PageAccessibility::default();
        let mut detached = node(9, "link", &[]);
        detached.focused = true;
        let whole = AccessibilityEvent::Tree {
            seq: 1,
            nodes: vec![node(1, "document", &[2]), node(2, "button", &[]), detached],
        };
        page.apply(tree, whole, 1.0);
        assert_eq!(page.take_updates()[0].focus, NodeId(1));

        let mut focused = node(2, "button", &[]);
        focused.focused = true;
        let focus_button = AccessibilityEvent::Change {
            base: 1,
            seq: 2,
            nodes: vec![focused],
            removed: Vec::new(),
        };
        page.apply(tree, focus_button, 1.0);
        assert_eq!(page.take_updates()[0].focus, NodeId(2));

        let remove_button = AccessibilityEvent::Change {
            base: 2,
            seq: 3,
            nodes: vec![node(1, "document", &[])],
            removed: vec![2],
        };
        assert_eq!(page.apply(tree, remove_button, 1.0), Applied::Done);
        assert_eq!(page.take_updates()[0].focus, NodeId(1));
    }

    #[test]
    fn a_removal_only_update_reports_the_surviving_parent_and_focus() {
        let tree = tree_id(7);
        let mut page = PageAccessibility::default();
        let mut button = node(2, "button", &[]);
        button.focused = true;
        page.apply(
            tree,
            AccessibilityEvent::Tree {
                seq: 1,
                nodes: vec![node(1, "document", &[2]), button],
            },
            1.0,
        );
        page.take_updates();
        assert_eq!(
            page.apply(
                tree,
                AccessibilityEvent::Change {
                    base: 1,
                    seq: 2,
                    nodes: vec![],
                    removed: vec![2],
                },
                1.0
            ),
            Applied::Done
        );
        let update = page.take_updates().pop().unwrap();
        assert_eq!(update.focus, NodeId(1));
        assert_eq!(update.nodes.len(), 1);
        assert_eq!(update.nodes[0].0, NodeId(1));
        assert!(update.nodes[0].1.children().is_empty());
    }

    #[test]
    fn a_subtree_attached_without_its_parent_is_grafted_whole() {
        let tree = tree_id(7);
        let mut page = PageAccessibility::default();
        let whole = AccessibilityEvent::Tree {
            seq: 1,
            nodes: vec![
                node(1, "document", &[]),
                node(5, "group", &[6]),
                node(6, "button", &[]),
            ],
        };
        page.apply(tree, whole, 1.0);
        page.take_updates();

        // The page attaches group 5 under the document and renames button 6, but does not resend 5.
        let attach = AccessibilityEvent::Change {
            base: 1,
            seq: 2,
            nodes: vec![node(1, "document", &[5]), node(6, "button", &[])],
            removed: Vec::new(),
        };
        assert_eq!(page.apply(tree, attach, 1.0), Applied::Done);
        let updates = page.take_updates();
        assert!(
            updates[0].tree.is_some(),
            "new nodes are grafted with the whole tree"
        );
        assert_eq!(updates[0].nodes.len(), 3);
    }

    #[test]
    fn changes_wait_for_a_whole_tree_after_a_failed_change() {
        let tree = tree_id(7);
        let mut page = PageAccessibility::default();
        let whole = AccessibilityEvent::Tree {
            seq: 1,
            nodes: vec![node(1, "document", &[2]), node(2, "button", &[])],
        };
        page.apply(tree, whole, 1.0);
        page.take_updates();

        let orphan = AccessibilityEvent::Change {
            base: 1,
            seq: 2,
            nodes: vec![node(10, "link", &[])],
            removed: Vec::new(),
        };
        assert_eq!(page.apply(tree, orphan, 1.0), Applied::NeedsWholeTree);

        let next = AccessibilityEvent::Change {
            base: 2,
            seq: 3,
            nodes: vec![node(2, "button", &[])],
            removed: Vec::new(),
        };
        assert_eq!(page.apply(tree, next, 1.0), Applied::NeedsWholeTree);
        assert!(page.take_updates().is_empty());
    }

    #[test]
    fn editable_and_text_nodes_get_input_and_label_roles() {
        let mut field = node(1, "textbox", &[]);
        field.editable = true;
        assert_eq!(role(&field), Role::TextInput);
        field.password = true;
        assert_eq!(role(&field), Role::PasswordInput);
        assert_eq!(role(&node(2, "text leaf", &[])), Role::Label);
        assert_eq!(role(&node(3, "made-up", &[])), Role::GenericContainer);
    }

    fn text(id: i64, name: &str) -> AccessibilityNode {
        let mut leaf = node(id, "text leaf", &[]);
        leaf.name = name.into();
        leaf
    }

    fn held(nodes: Vec<AccessibilityNode>) -> std::collections::HashMap<NodeId, Node> {
        let mut page = PageAccessibility::default();
        page.apply(tree_id(1), AccessibilityEvent::Tree { seq: 1, nodes }, 1.0);
        page.take_updates()
            .into_iter()
            .flat_map(|update| update.nodes)
            .collect()
    }

    #[test]
    fn blank_text_between_elements_is_left_out() {
        let nodes = held(vec![
            node(1, "document", &[2, 3, 4]),
            text(2, "\n    "),
            node(3, "button", &[]),
            text(4, "Hello"),
        ]);
        assert!(!nodes.contains_key(&NodeId(2)));
        assert_eq!(nodes[&NodeId(1)].children(), &[NodeId(3), NodeId(4)]);
    }

    #[test]
    fn items_know_their_place_in_their_set() {
        let nodes = held(vec![
            node(1, "list", &[2, 3, 4]),
            node(2, "listitem", &[]),
            text(3, " "),
            node(4, "listitem", &[]),
        ]);
        let place = |id| {
            let node = &nodes[&NodeId(id)];
            (node.position_in_set(), node.size_of_set())
        };
        assert_eq!(
            (place(2), place(4)),
            ((Some(1), Some(2)), (Some(2), Some(2)))
        );
    }

    #[test]
    fn tables_keep_their_size_and_cells_their_place_and_span() {
        let mut table = node(1, "table", &[2]);
        table.table_rows = Some(3);
        table.table_columns = Some(4);
        let mut row = node(2, "row", &[3]);
        row.table_row = Some(2);
        let mut cell = node(3, "cell", &[]);
        cell.cell_column = Some(1);
        cell.column_span = Some(2);
        let nodes = held(vec![table, row, cell]);
        let (table, row, cell) = (&nodes[&NodeId(1)], &nodes[&NodeId(2)], &nodes[&NodeId(3)]);
        assert_eq!(
            (table.row_count(), table.column_count()),
            (Some(3), Some(4))
        );
        assert_eq!(row.row_index(), Some(2));
        assert_eq!(
            (cell.column_index(), cell.column_span(), cell.row_span()),
            (Some(1), Some(2), None)
        );
    }

    #[test]
    fn grids_and_row_groups_keep_their_roles() {
        assert_eq!(role(&node(1, "grid", &[])), Role::Grid);
        assert_eq!(role(&node(2, "rowgroup", &[])), Role::RowGroup);
    }

    #[test]
    fn language_shortcut_and_selection_mode_reach_the_node() {
        let mut document = node(1, "document", &[2]);
        document.language = "fr-CA".into();
        let mut link = node(2, "link", &[]);
        link.keybinding = "Alt+H".into();
        link.visited = true;
        let mut list = node(3, "listbox", &[]);
        list.multi_selectable = true;
        let nodes = held(vec![document, link, list]);
        assert_eq!(nodes[&NodeId(1)].language(), Some("fr-CA"));
        assert_eq!(nodes[&NodeId(2)].keyboard_shortcut(), Some("Alt+H"));
        assert!(nodes[&NodeId(2)].is_visited());
    }

    #[test]
    fn a_text_node_turning_blank_leaves_through_its_parent() {
        let tree = tree_id(1);
        let mut page = PageAccessibility::default();
        page.apply(
            tree,
            AccessibilityEvent::Tree {
                seq: 1,
                nodes: vec![node(1, "document", &[2]), text(2, "Hi")],
            },
            1.0,
        );
        page.take_updates();
        let change = AccessibilityEvent::Change {
            base: 1,
            seq: 2,
            nodes: vec![text(2, " ")],
            removed: Vec::new(),
        };
        assert_eq!(page.apply(tree, change, 1.0), Applied::Done);
        let update = page.take_updates().remove(0);
        assert_eq!(update.nodes.len(), 1);
        assert!(update.nodes[0].1.children().is_empty());
    }

    #[test]
    fn a_slider_steps_and_sets_within_its_range() {
        let mut slider = node(2, "slider", &[]);
        slider.value_numeric = Some(9.0);
        slider.value_minimum = Some(0.0);
        slider.value_maximum = Some(10.0);
        slider.value_step = Some(2.0);
        let mut page = PageAccessibility::default();
        page.apply(
            tree_id(1),
            AccessibilityEvent::Tree {
                seq: 1,
                nodes: vec![node(1, "document", &[2]), slider],
            },
            1.0,
        );
        let at = |action, data: Option<ActionData>| page.slider_value(2, action, data.as_ref());
        assert_eq!(at(Action::Increment, None), Some(10.0));
        assert_eq!(at(Action::Decrement, None), Some(7.0));
        assert_eq!(
            at(Action::SetValue, Some(ActionData::NumericValue(-4.0))),
            Some(0.0)
        );
        assert_eq!(at(Action::Click, None), None);
        assert_eq!(page.slider_value(1, Action::Increment, None), None);
        let update = page.take_updates().remove(0);
        let (_, slider) = update
            .nodes
            .iter()
            .find(|(id, _)| *id == NodeId(2))
            .unwrap();
        assert!(
            slider.supports_action(Action::Increment) && slider.supports_action(Action::SetValue)
        );
    }
}
