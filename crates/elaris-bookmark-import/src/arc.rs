// SPDX-License-Identifier: GPL-3.0-only

//! Arc's `StorableSidebar.json`. Bookmarks there are the pinned tabs and folders of each space,
//! and the favourites above them; tabs that aren't pinned are left behind.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::{Error, Import, Node};

/// Seconds between 2001, which Arc counts from, and the Unix epoch.
const EPOCH_OFFSET: f64 = 978_307_200.0;
/// Folders nest no deeper than this, which guards the walk against a cyclic file.
const MAX_DEPTH: usize = 32;

/// Whether a parsed JSON document is an Arc sidebar rather than a Chromium bookmarks file.
pub(crate) fn is_sidebar(document: &Value) -> bool {
    document.pointer("/sidebar/containers").is_some()
}

pub(crate) fn parse(bytes: &[u8]) -> Result<Import, Error> {
    let document: Value = serde_json::from_slice(bytes).map_err(Error::invalid)?;
    let container = document
        .pointer("/sidebar/containers")
        .and_then(Value::as_array)
        .and_then(|containers| containers.iter().find(|c| c.get("items").is_some()))
        .ok_or_else(|| Error::invalid("it isn't an Arc sidebar file"))?;
    let items: HashMap<&str, &Value> = container
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item.get("id")?.as_str()?, item)))
        .collect();
    let tree = Tree {
        items,
        seen: RefCell::default(),
    };

    let favourites: Vec<Node> = strings(container.get("topAppsContainerIDs"))
        .into_iter()
        .flat_map(|id| tree.children(id, 0))
        .collect();
    let mut spaces: Vec<Node> = container
        .get("spaces")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, space)| {
            let ids = strings(space.get("containerIDs"));
            let pinned = ids.iter().position(|id| *id == "pinned")?;
            let children = tree.children(ids.get(pinned + 1)?, 0);
            let title = space.get("title").and_then(Value::as_str);
            Some(Node::folder(
                title.map_or_else(|| format!("Space {}", index + 1), str::to_owned),
                0,
                children,
            ))
        })
        .filter(|space| !space.children.is_empty())
        .collect();

    let mut other = Vec::new();
    if !favourites.is_empty() {
        other.push(Node::folder("Favorites", 0, favourites));
    }
    // A single space needs no folder of its own.
    match spaces.len() {
        1 => other.append(&mut spaces[0].children),
        _ => other.append(&mut spaces),
    }
    Ok(Import {
        bar: Vec::new(),
        other,
    })
}

struct Tree<'a> {
    items: HashMap<&'a str, &'a Value>,
    /// Items already placed. Arc lists an item under more than one parent in places, and a
    /// damaged file can loop; each item is read once, where it is first reached.
    seen: RefCell<HashSet<&'a str>>,
}

impl<'a> Tree<'a> {
    /// The bookmarks under the item `id`, in Arc's order.
    fn children(&self, id: &str, depth: usize) -> Vec<Node> {
        let Some(item) = self.items.get(id) else {
            return Vec::new();
        };
        if depth >= MAX_DEPTH {
            return Vec::new();
        }
        strings(item.get("childrenIds"))
            .into_iter()
            .filter_map(|child| self.node(child, depth + 1))
            .collect()
    }

    fn node(&self, id: &str, depth: usize) -> Option<Node> {
        let (&id, item) = self.items.get_key_value(id)?;
        if !self.seen.borrow_mut().insert(id) {
            return None;
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let added = item
            .get("createdAt")
            .and_then(Value::as_f64)
            .map_or(0, |seconds| (seconds + EPOCH_OFFSET).max(0.0) as u64);
        let data = item.get("data")?;
        if let Some(tab) = data.get("tab") {
            let url = tab.get("savedURL")?.as_str()?;
            let saved = tab.get("savedTitle").and_then(Value::as_str);
            return Some(Node::link(saved.unwrap_or(title), url, added));
        }
        data.get("list")?;
        Some(Node::folder(title, added, self.children(id, depth)))
    }
}

fn strings(value: Option<&Value>) -> Vec<&str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}
