// SPDX-License-Identifier: GPL-3.0-only

//! The `Bookmarks` JSON file Chrome and every Chromium browser (Dia, Ardia, Helium) keep.

use serde_json::Value;

use crate::{Error, Import, Node};

/// Seconds between 1601, which Chromium counts from, and the Unix epoch.
const EPOCH_OFFSET: u64 = 11_644_473_600;

pub(crate) fn parse(text: &str) -> Result<Import, Error> {
    let document: Value = serde_json::from_str(text).map_err(Error::invalid)?;
    let roots = document
        .get("roots")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::invalid("it isn't a bookmarks file"))?;
    let children = |key: &str| {
        roots
            .get(key)
            .map(|root| nodes(root.get("children")))
            .unwrap_or_default()
    };
    let mut other = children("other");
    let mobile = children("synced");
    if !mobile.is_empty() {
        other.push(Node::folder("Mobile Bookmarks", 0, mobile));
    }
    Ok(Import {
        bar: children("bookmark_bar"),
        other,
    })
}

fn nodes(children: Option<&Value>) -> Vec<Node> {
    children
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(node)
        .collect()
}

fn node(value: &Value) -> Option<Node> {
    let text = |key| value.get(key).and_then(Value::as_str);
    let title = text("name").unwrap_or_default();
    let added = text("date_added")
        .and_then(|micros| micros.parse::<u64>().ok())
        .map_or(0, |micros| {
            (micros / 1_000_000).saturating_sub(EPOCH_OFFSET)
        });
    match text("type")? {
        "url" => Some(Node::link(title, text("url")?, added)),
        "folder" => Some(Node::folder(title, added, nodes(value.get("children")))),
        _ => None,
    }
}
