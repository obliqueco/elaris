// SPDX-License-Identifier: GPL-3.0-only

//! A page's accessibility tree: whole trees, numbered changes and focus.

use serde::Deserialize;

/// One node of a page's accessibility tree.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AccessibilityNode {
    pub id: i64,
    pub children: Vec<i64>,
    /// An ARIA role name, `"text leaf"` for text, or empty.
    pub role: String,
    pub name: String,
    pub description: String,
    pub value: String,
    pub url: String,
    /// The node's box in CSS pixels from the viewport's top-left: x, y, width, height.
    pub bounds: [i32; 4],
    pub focused: bool,
    pub disabled: bool,
    pub heading_level: i32,
    pub level: i32,
    pub live: String,
    pub selected: bool,
    /// 0 not applicable, 1 unchecked, 2 checked, 3 mixed.
    pub checked: u8,
    /// 0 not applicable, 1 collapsed, 2 expanded.
    pub expanded: u8,
    pub pressed: bool,
    pub editable: bool,
    pub multiline: bool,
    pub password: bool,
    pub read_only: bool,
    pub required: bool,
    pub invalid: bool,
    pub value_numeric: Option<f64>,
    pub value_minimum: Option<f64>,
    pub value_maximum: Option<f64>,
    pub value_step: Option<f64>,
    /// Unicode character offsets, -1 when there is no selection or caret in the node.
    pub selection_start: i32,
    pub selection_end: i32,
    pub caret: i32,
    /// The document root's BCP 47 language tag, empty elsewhere.
    pub language: String,
    /// An `accesskey` shortcut, empty when there is none.
    pub keybinding: String,
    pub multi_selectable: bool,
    pub visited: bool,
    /// Columns and rows a table cell covers. The bridge omits 1, so `None` means 1.
    pub column_span: Option<i32>,
    pub row_span: Option<i32>,
    /// A cell's 0-based column in its row, and a row's index among the table's rows (counting
    /// rows the tree leaves out). `None` outside tables.
    pub cell_column: Option<i32>,
    pub table_row: Option<i32>,
    /// A table's row and column counts.
    pub table_rows: Option<i32>,
    pub table_columns: Option<i32>,
}

/// What the page reported about its accessibility tree.
#[derive(Debug, Clone, PartialEq)]
pub enum AccessibilityEvent {
    /// The whole tree, replacing any held.
    Tree {
        seq: u64,
        nodes: Vec<AccessibilityNode>,
    },
    /// A change to the tree numbered `base`, making it `seq`.
    Change {
        base: u64,
        seq: u64,
        nodes: Vec<AccessibilityNode>,
        removed: Vec<i64>,
    },
    Focus(i64),
}
