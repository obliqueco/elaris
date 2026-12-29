// SPDX-License-Identifier: GPL-3.0-only

//! Arc's `StorableSidebar.json`. Bookmarks there are the pinned tabs and folders of each space,
//! and the favourites above them. Unpinned tabs are a separate, opt-in recovery.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::{
    BrowserData, BrowserSpace, Categories, Error, Import, Node, OpenTab, TabFolder, TabKind,
};

/// Seconds between 2001, which Arc counts from, and the Unix epoch.
const EPOCH_OFFSET: f64 = 978_307_200.0;
/// Folders nest no deeper than this, which guards the walk against a cyclic file.
const MAX_DEPTH: usize = 32;

/// Whether a parsed JSON document is an Arc sidebar rather than a Chromium bookmarks file.
pub(crate) fn is_sidebar(document: &Value) -> bool {
    document.pointer("/sidebar/containers").is_some()
}

pub(crate) fn parse(bytes: &[u8]) -> Result<Import, Error> {
    read_sidebar(bytes, "pinned")
}

pub fn recover_arc_tabs(path: &std::path::Path) -> Result<Import, Error> {
    read_sidebar(&crate::source::read_limited(path)?, "unpinned")
}

fn read_sidebar(bytes: &[u8], section: &str) -> Result<Import, Error> {
    let document: Value = serde_json::from_slice(bytes).map_err(Error::invalid)?;
    let containers = document
        .pointer("/sidebar/containers")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::invalid("it isn't an Arc sidebar file"))?;
    let mut import = Import::default();
    for (_, container) in item_containers(containers) {
        import.other.extend(read_container(container, section));
    }
    if import.link_count() == 0 {
        return Err(Error::Empty);
    }
    Ok(import)
}

fn read_container(container: &Value, section: &str) -> Vec<Node> {
    let tree = Tree::new(container);
    let mut other = Vec::new();
    if section == "pinned" {
        let favourites = tree.favourites(container);
        if !favourites.is_empty() {
            other.push(Node::folder("Favorites", 0, favourites));
        }
    }
    let mut spaces = tree.spaces(container, section);
    if spaces.len() == 1 && section == "pinned" {
        other.append(&mut spaces[0].children);
    } else {
        other.append(&mut spaces);
    }
    other
}

pub(crate) fn tabs(bytes: &[u8]) -> Result<Vec<OpenTab>, Error> {
    fn collect(nodes: Vec<Node>, kind: TabKind, group: &str, tabs: &mut Vec<OpenTab>) {
        for node in nodes {
            if let Some(url) = node.url {
                if let Some(tab) = OpenTab::new(&url, &node.title, kind, group) {
                    tabs.push(tab);
                }
            } else {
                collect(node.children, kind, &node.title, tabs);
            }
        }
    }
    let document: Value = serde_json::from_slice(bytes).map_err(Error::invalid)?;
    let containers = document
        .pointer("/sidebar/containers")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::invalid("it isn't an Arc sidebar file"))?;
    let mut tabs = Vec::new();
    for (_, container) in item_containers(containers) {
        let tree = Tree::new(container);
        collect(
            tree.favourites(container),
            TabKind::Favourite,
            "",
            &mut tabs,
        );
        collect(
            tree.spaces(container, "pinned"),
            TabKind::Pinned,
            "",
            &mut tabs,
        );
        collect(
            tree.spaces(container, "unpinned"),
            TabKind::Regular,
            "",
            &mut tabs,
        );
    }
    Ok(tabs)
}

struct Tree<'a> {
    items: HashMap<&'a str, &'a Value>,
    seen: RefCell<HashSet<&'a str>>,
}

impl<'a> Tree<'a> {
    fn new(container: &'a Value) -> Self {
        let items: HashMap<&str, &Value> = container
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|item| Some((item.get("id")?.as_str()?, item)))
            .collect();
        Self {
            items,
            seen: RefCell::default(),
        }
    }

    fn favourites(&self, container: &Value) -> Vec<Node> {
        strings(container.get("topAppsContainerIDs"))
            .into_iter()
            .flat_map(|id| self.children(id, 0))
            .collect()
    }

    fn spaces(&self, container: &Value, section_name: &str) -> Vec<Node> {
        container
            .get("spaces")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|space| space.is_object())
            .enumerate()
            .filter_map(|(index, space)| {
                let root = section(space, section_name)?;
                let children = self.children(root, 0);
                let title = space
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                Some(Node::folder(
                    title.map_or_else(|| format!("Space {}", index + 1), str::to_owned),
                    0,
                    children,
                ))
            })
            .filter(|space| !space.children.is_empty())
            .collect()
    }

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
            let saved = tab
                .get("savedTitle")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty());
            return Some(Node::link(saved.unwrap_or(title), url, added));
        }
        data.get("list")?;
        Some(Node::folder(title, added, self.children(id, depth)))
    }
}

fn item_containers(containers: &[Value]) -> impl Iterator<Item = (usize, &Value)> {
    containers.iter().enumerate().filter(|(index, c)| {
        c["items"].is_array() && !(*index > 0 && containers[*index - 1].get("incognito").is_some())
    })
}

fn strings(value: Option<&Value>) -> Vec<&str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn profile(marker: &Value) -> &str {
    marker
        .pointer("/custom/_0/directoryBasename")
        .or_else(|| marker.get("directoryBasename"))
        .unwrap_or(marker)
        .as_str()
        .filter(|id| !id.is_empty())
        .unwrap_or("Default")
}

fn section<'a>(space: &'a Value, label: &str) -> Option<&'a str> {
    ["containerIDs", "newContainerIDs"]
        .into_iter()
        .find_map(|field| {
            space[field]
                .as_array()?
                .as_chunks::<2>()
                .0
                .iter()
                .find(|pair| pair[0] == label || pair[0].get(label).is_some())?[1]
                .as_str()
        })
}

fn collect(nodes: &[Node], kind: TabKind, path: &mut Vec<TabFolder>, tabs: &mut Vec<OpenTab>) {
    for (i, node) in nodes.iter().enumerate() {
        if let Some(url) = &node.url {
            if let Some(mut tab) = OpenTab::new(url, &node.title, kind, "") {
                tab.folders.clone_from(path);
                tabs.push(tab);
            }
        } else {
            let mut folder = TabFolder::named(&node.title);
            folder.key = i.to_string();
            path.push(folder);
            collect(&node.children, kind, path, tabs);
            path.pop();
        }
    }
}

pub(crate) fn migrate(bytes: &[u8], options: Categories) -> Result<BrowserData, Error> {
    let document: Value = serde_json::from_slice(bytes).map_err(Error::invalid)?;
    let containers = document
        .pointer("/sidebar/containers")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::invalid("it isn't an Arc sidebar file"))?;
    let mut data = BrowserData::default();
    for (index, container) in item_containers(containers) {
        let tree = Tree::new(container);
        let mut favourites = Vec::new();
        let mut owner = "Default";
        for marker in container["topAppsContainerIDs"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(id) = marker.as_str() else {
                owner = profile(marker);
                continue;
            };
            let items = tree.children(id, 0);
            if items.is_empty() {
                continue;
            }
            let mut tabs = Vec::new();
            if options.tabs {
                collect(&items, TabKind::Favourite, &mut Vec::new(), &mut tabs);
            }
            if options.bookmarks {
                data.profile(owner).bookmarks.bar.extend(items);
            }
            favourites.push((owner, tabs));
        }
        let first = data.spaces.len();
        let mut spaces: Vec<_> = container["spaces"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s.is_object())
            .collect();
        let positions: HashMap<_, _> = strings(container.get("spaceIDs"))
            .into_iter()
            .enumerate()
            .map(|(index, id)| (id, index))
            .collect();
        if !positions.is_empty() {
            spaces.sort_by_key(|space| {
                space["id"]
                    .as_str()
                    .and_then(|id| positions.get(id))
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        for (position, space) in spaces.into_iter().enumerate() {
            let owner = profile(&space["profile"]);
            let title = space["title"]
                .as_str()
                .filter(|name| !name.trim().is_empty())
                .map_or_else(|| format!("Space {}", position + 1), str::to_owned);
            let pinned = section(space, "pinned")
                .map(|id| tree.children(id, 0))
                .unwrap_or_default();
            if options.tabs {
                let mut tabs = Vec::new();
                collect(&pinned, TabKind::Pinned, &mut Vec::new(), &mut tabs);
                if let Some(id) = section(space, "unpinned") {
                    collect(
                        &tree.children(id, 0),
                        TabKind::Regular,
                        &mut Vec::new(),
                        &mut tabs,
                    );
                }
                let id = space["id"]
                    .as_str()
                    .map_or_else(|| format!("{index}:{position}"), str::to_owned);
                data.profile(owner);
                data.spaces.push(BrowserSpace {
                    key: id,
                    name: title.clone(),
                    profile: owner.to_owned(),
                    tabs,
                });
            }
            if options.bookmarks && !pinned.is_empty() {
                data.profile(owner)
                    .bookmarks
                    .other
                    .push(Node::folder(title, 0, pinned));
            }
        }
        for (owner, tabs) in favourites {
            if tabs.is_empty() {
                continue;
            }
            if let Some(space) = data.spaces[first..].iter_mut().find(|s| s.profile == owner) {
                space.tabs.splice(..0, tabs);
            } else {
                data.profile(owner);
                data.spaces.push(BrowserSpace {
                    profile: owner.to_owned(),
                    key: format!("favorites:{index}"),
                    tabs,
                    ..Default::default()
                });
            }
        }
    }
    Ok(data)
}
