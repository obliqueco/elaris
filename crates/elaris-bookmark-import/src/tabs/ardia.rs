// SPDX-License-Identifier: GPL-3.0-only

//! Ardia's `session.json`. A top tile or pinned row says so in its own `pin`, which also names the
//! folder a tile is in. A tab in a pinned folder has no `pin`: its group carries the flag instead.

use std::collections::{HashMap, HashSet};

use elaris_session::folder_style::FolderColor;
use serde_json::Value;

use super::{OpenTab, TabFolder, TabKind};
use crate::Error;

/// Deeper than Ardia nests folders, and an end to a chain of parents that loops.
const MAX_DEPTH: usize = 32;

/// A tab as its window holds it.
struct Held<'a> {
    id: &'a str,
    profile: &'a str,
    tab: &'a Value,
    /// The folders around it, outermost first.
    folders: Vec<&'a Value>,
    /// Whether an ordinary tab in this place is a pin.
    pinned: bool,
}

impl<'a> Held<'a> {
    /// Whether its own pin makes it a top tile or a row, and the folder of tiles it is in.
    fn pin(&self) -> (bool, bool, Option<&'a Value>) {
        let pin = &self.tab["pin"];
        // Files before version 6 said it in fields of the tab.
        let old = pin.is_null() && self.tab["pinned"] == true;
        let row = pin["as"] == "row" || old && self.tab["pinnedAsRow"] == true;
        let tile = !row && (pin["as"] == "tile" || old);
        let folder = match old {
            true => &self.tab["tileFolder"],
            false => &pin["folder"],
        };
        (
            tile,
            row,
            Some(folder).filter(|folder| tile && folder["id"].is_string()),
        )
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Vec<OpenTab>, Error> {
    let root: Value = serde_json::from_slice(bytes).map_err(Error::invalid)?;
    if !root["tabs"].is_array() && !root["tabs"].is_object() {
        return Err(Error::invalid("missing Ardia tabs"));
    }
    let mut held = shown(&root);
    held.retain(|held| !held.profile.starts_with("incognito:"));
    let mut tile_folders = HashMap::new();
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for (at, held) in held.iter().enumerate() {
        let tab = held.tab;
        let (tile, row, tile_folder) = held.pin();
        let pinned = tile || row || held.pinned;
        // Every window of a profile shows the same pins, and the same ordinary tabs if the user
        // chose that, each as a tab of its own.
        let key = tab["pinKey"].as_str().unwrap_or(held.id);
        if seen.contains(&(held.profile, key)) {
            continue;
        }
        // Favourites hold no folders.
        let kind = match (tile && tile_folder.is_none(), pinned) {
            (true, _) => TabKind::Favourite,
            (_, true) => TabKind::Pinned,
            _ => TabKind::Regular,
        };
        let title = tab["title"].as_str().unwrap_or_default();
        let home = tab["pinnedUrl"].as_str().filter(|_| pinned);
        // The title is of the page it shows, not of the one it was pinned on.
        let shown = OpenTab::new(tab["url"].as_str().unwrap_or_default(), title, kind, "");
        let Some(mut open) = shown.or_else(|| OpenTab::new(home?, "", kind, "")) else {
            continue;
        };
        // Only now, as another copy of the tab may show a page that can be opened.
        seen.insert((held.profile, key));
        open.profile = held.profile.to_owned();
        open.window = tab["windowId"].as_str().unwrap_or_default().to_owned();
        open.set_pinned_url(home);
        open.set_custom_title(tab["customTitle"].as_str());
        if let Some(tiles) = tile_folder {
            open.folders = vec![folder(tiles)];
        } else if !tile && !row {
            open.folders = held.folders.iter().map(|group| folder(group)).collect();
        }
        // Tiles sit above the rows, and a folder of tiles where its first one is.
        let place = tile.then(|| match tile_folder {
            Some(tiles) => *tile_folders
                .entry((held.profile, tiles["id"].as_str()))
                .or_insert(at),
            None => at,
        });
        result.push((place.unwrap_or(usize::MAX), open));
    }
    result.sort_by_key(|(place, _)| *place);
    Ok(result.into_iter().map(|(_, tab)| tab).collect())
}

/// The tabs in Ardia's main windows.
fn shown(root: &Value) -> Vec<Held<'_>> {
    let tabs = by_id(&root["tabs"]);
    let groups = by_id(&root["groups"]);
    // A folder also lists the tabs of the folders inside it, so the longest path is a tab's own.
    let mut paths: HashMap<&str, Vec<&Value>> = HashMap::new();
    for group in rows(&root["groups"]) {
        let path = path(&groups, group);
        for tab in strings(&group["tabIds"]) {
            let held = paths.entry(tab).or_default();
            if held.len() < path.len() {
                held.clone_from(&path);
            }
        }
    }
    let order: Vec<&str> = strings(&root["windowOrder"]).collect();
    // Ardia saves only main windows, and some versions don't say so.
    let mut windows: Vec<_> = rows(&root["windows"])
        .filter(|window| window["kind"].is_null() || window["kind"] == "main")
        .collect();
    windows.sort_by_key(|window| {
        let place = order.iter().position(|id| window["id"] == **id);
        place.unwrap_or(usize::MAX)
    });
    let mut held = Vec::new();
    for window in windows {
        for id in strings(&window["tabIds"]) {
            let Some(tab) = tabs.get(id).filter(|tab| tab["windowId"] == window["id"]) else {
                continue;
            };
            let folders = paths.get(id).cloned().unwrap_or_default();
            held.push(Held {
                id,
                profile: tab["profileId"].as_str().unwrap_or_default(),
                tab,
                pinned: folders.last().is_some_and(|group| group["pinned"] == true),
                folders,
            });
        }
    }
    held
}

/// A table's rows, which Ardia writes as a list or keyed by id.
fn rows(table: &Value) -> impl Iterator<Item = &Value> {
    let list = table.as_array().into_iter().flatten();
    list.chain(table.as_object().into_iter().flat_map(|map| map.values()))
}

fn by_id(table: &Value) -> HashMap<&str, &Value> {
    rows(table)
        .filter_map(|row| Some((row["id"].as_str()?, row)))
        .collect()
}

fn strings(list: &Value) -> impl Iterator<Item = &str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// `group` and the folders around it, outermost first.
fn path<'a>(groups: &HashMap<&str, &'a Value>, group: &'a Value) -> Vec<&'a Value> {
    let mut seen = HashSet::new();
    let mut path = Vec::new();
    let mut current = Some(group);
    while let Some(node) = current
        && path.len() < MAX_DEPTH
    {
        if let Some(id) = node["id"].as_str()
            && !seen.insert(id)
        {
            break;
        }
        path.push(node);
        current = node["parentId"]
            .as_str()
            .and_then(|id| groups.get(id).copied());
    }
    path.reverse();
    path
}

fn folder(group: &Value) -> TabFolder {
    let [icon, name] = ["icon", "name"].map(|field| group[field].as_str().unwrap_or_default());
    // An emoji goes in front of the name. Ardia's own symbols, as in `symbol:star`, are left out.
    let icon = if icon.is_ascii() { "" } else { icon };
    TabFolder {
        key: group["id"].as_str().unwrap_or_default().to_owned(),
        collapsed: group["collapsed"] == true,
        color: match group["color"].as_str() {
            Some("red") => Some(FolderColor::Red),
            Some("orange") => Some(FolderColor::Orange),
            Some("yellow") => Some(FolderColor::Yellow),
            Some("green") => Some(FolderColor::Green),
            Some("cyan") => Some(FolderColor::Teal),
            Some("blue") => Some(FolderColor::Blue),
            Some("purple") => Some(FolderColor::Purple),
            Some("pink") => Some(FolderColor::Pink),
            _ => None,
        },
        ..TabFolder::named(&format!("{icon} {name}"))
    }
}
