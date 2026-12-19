// SPDX-License-Identifier: GPL-3.0-only

//! Safari's `Bookmarks.plist`, which is a binary or XML property list.

use std::io::Cursor;

use plist::Value;

use crate::{Error, Import, Node};

const MAX_DEPTH: usize = 32;

pub(crate) fn parse(bytes: &[u8]) -> Result<Import, Error> {
    let root = Value::from_reader(Cursor::new(bytes)).map_err(Error::invalid)?;
    let root = root
        .as_dictionary()
        .filter(|root| root.contains_key("Children"))
        .ok_or_else(|| Error::invalid("it isn't a Safari bookmarks file"))?;
    let mut import = Import::default();
    for entry in children(root.get("Children"), 0) {
        match entry.title.as_str() {
            "BookmarksBar" => import.bar = entry.children,
            // The menu's contents are what the user sees as top-level bookmarks.
            "BookmarksMenu" => import.other.extend(entry.children),
            // Reading List and History are proxies, not bookmarks.
            "com.apple.ReadingList" | "History" => {}
            _ => import.other.push(entry),
        }
    }
    Ok(import)
}

fn children(value: Option<&Value>, depth: usize) -> Vec<Node> {
    if depth >= MAX_DEPTH {
        return Vec::new();
    }
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| node(entry.as_dictionary()?, depth))
        .collect()
}

fn node(entry: &plist::Dictionary, depth: usize) -> Option<Node> {
    let text = |key| entry.get(key).and_then(Value::as_string);
    match text("WebBookmarkType")? {
        "WebBookmarkTypeLeaf" => {
            let title = entry
                .get("URIDictionary")
                .and_then(Value::as_dictionary)
                .and_then(|titles| titles.get("title"))
                .and_then(Value::as_string)
                .unwrap_or_default();
            Some(Node::link(title, text("URLString")?, 0))
        }
        "WebBookmarkTypeList" => Some(Node::folder(
            text("Title").unwrap_or_default(),
            0,
            children(entry.get("Children"), depth + 1),
        )),
        _ => None,
    }
}
