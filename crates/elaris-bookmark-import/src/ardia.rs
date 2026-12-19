// SPDX-License-Identifier: GPL-3.0-only

//! Ardia's `bookmarks-cache.json`: trees of folders and links, rooted at its bar and other folders.

use serde_json::Value;

use crate::{Error, Import, Node};

const MAX_DEPTH: usize = 32;

pub(crate) fn parse(bytes: &[u8]) -> Result<Import, Error> {
    let document: Value = serde_json::from_slice(bytes).map_err(Error::invalid)?;
    let roots = document
        .pointer("/trees")
        .and_then(Value::as_object)
        .and_then(|trees| trees.values().next())
        .and_then(Value::as_array)
        .ok_or_else(|| Error::invalid("it isn't an Ardia bookmarks file"))?;
    let mut import = Import::default();
    for root in roots {
        let id = root.get("id").and_then(Value::as_str).unwrap_or_default();
        let children = nodes(root.get("children"), 0);
        if id.starts_with("bar@") {
            import.bar.extend(children);
        } else {
            import.other.extend(children);
        }
    }
    Ok(import)
}

fn nodes(children: Option<&Value>, depth: usize) -> Vec<Node> {
    if depth >= MAX_DEPTH {
        return Vec::new();
    }
    children
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| {
            let text = |key| value.get(key).and_then(Value::as_str);
            let title = text("title").unwrap_or_default();
            // Added times are in milliseconds.
            let added = value.get("addedAt").and_then(Value::as_u64).unwrap_or(0) / 1000;
            match text("url") {
                Some(url) => Some(Node::link(title, url, added)),
                None if value.get("children").is_some() => Some(Node::folder(
                    title,
                    added,
                    nodes(value.get("children"), depth + 1),
                )),
                None => None,
            }
        })
        .collect()
}
