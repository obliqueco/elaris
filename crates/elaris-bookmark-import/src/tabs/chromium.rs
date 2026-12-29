// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use super::{OpenTab, TabKind};
use crate::Error;

pub(super) fn session(profile: &Path) -> Option<PathBuf> {
    std::fs::read_dir(profile.join("Sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let stamp = entry
                .file_name()
                .to_str()?
                .strip_prefix("Session_")?
                .parse::<u64>()
                .ok()?;
            entry
                .file_type()
                .ok()?
                .is_file()
                .then(|| (stamp, entry.path()))
        })
        .max()
        .map(|(_, path)| path)
        .or_else(|| {
            ["Current Session", "Last Session"]
                .map(|name| profile.join(name))
                .into_iter()
                .find(|p| p.is_file())
        })
}

#[derive(Default)]
struct Tab {
    window: Option<i32>,
    position: i32,
    pinned: bool,
    selected: Option<i32>,
    pages: BTreeMap<i32, (String, String)>,
    group: Option<[u8; 16]>,
}

impl Tab {
    fn prune(&mut self, start: i32, count: i32) {
        if start < 0 || count <= 0 {
            return;
        }
        let end = start.saturating_add(count);
        let tail = self.pages.split_off(&end);
        self.pages.split_off(&start);
        self.pages
            .extend(tail.into_iter().map(|(index, page)| (index - count, page)));
        if let Some(index) = self.selected.as_mut()
            && *index >= start
        {
            *index = if *index >= end {
                *index - count
            } else {
                (start - 1).max(0)
            };
        }
    }
}

fn int(bytes: &[u8], start: usize) -> Option<i32> {
    Some(i32::from_le_bytes(*bytes.get(start..)?.first_chunk()?))
}

fn title(bytes: &[u8]) -> Option<String> {
    let len = usize::try_from(int(bytes, 0)?).ok()?;
    let words = bytes
        .get(4..)?
        .get(..len.checked_mul(2)?)?
        .as_chunks::<2>()
        .0;
    Some(String::from_utf16_lossy(
        &words
            .iter()
            .map(|word| u16::from_le_bytes(*word))
            .collect::<Vec<_>>(),
    ))
}

fn navigation(bytes: &[u8]) -> Option<(i32, i32, String, String)> {
    let len = usize::try_from(int(bytes, 12)?).ok()?;
    let url = std::str::from_utf8(bytes.get(16..)?.get(..len)?).ok()?;
    let title = title(bytes.get(16 + len.next_multiple_of(4)..)?)?;
    Some((int(bytes, 4)?, int(bytes, 8)?, url.to_owned(), title))
}

pub(super) fn parse(bytes: &[u8]) -> Result<Vec<OpenTab>, Error> {
    if !bytes.starts_with(b"SNSS") || !matches!(int(bytes, 4), Some(1 | 3)) {
        return Err(Error::invalid("unsupported Chromium session"));
    }
    let mut tabs = BTreeMap::<i32, Tab>::new();
    let mut groups = HashMap::<[u8; 16], String>::new();
    let mut selected = HashMap::new();
    let mut rest = &bytes[8..];
    while !rest.is_empty() {
        let invalid = || Error::invalid("incomplete Chromium session");
        let len = u16::from_le_bytes(*rest.first_chunk().ok_or_else(invalid)?) as usize;
        let (command, tail) = rest[2..].split_at_checked(len).ok_or_else(invalid)?;
        rest = tail;
        let (&code, data) = command.split_first().ok_or_else(invalid)?;
        let Some(id) = int(data, 0) else { continue };
        let second = || int(data, 4).ok_or_else(invalid);
        match code {
            0 => tabs.entry(second()?).or_default().window = Some(id),
            2 => tabs.entry(id).or_default().position = second()?,
            3 | 16 => {
                tabs.remove(&id);
            }
            4 | 17 => tabs.retain(|_, tab| tab.window != Some(id)),
            5 => {
                let prune_at = second()?;
                let tab = tabs.entry(id).or_default();
                tab.pages.split_off(&prune_at);
                if tab.selected.is_some_and(|sel| sel >= prune_at) {
                    tab.selected = tab.pages.last_key_value().map(|(&idx, _)| idx);
                }
            }
            6 => {
                let (tab, index, url, name) = navigation(data).ok_or_else(invalid)?;
                tabs.entry(tab)
                    .or_default()
                    .pages
                    .insert(index, (url, name));
            }
            7 => tabs.entry(id).or_default().selected = Some(second()?),
            8 => {
                selected.insert(id, second()?);
            }
            11 => tabs.entry(id).or_default().prune(0, second()?),
            12 => tabs.entry(id).or_default().pinned = *data.get(4).ok_or_else(invalid)? != 0,
            24 => tabs
                .entry(id)
                .or_default()
                .prune(second()?, int(data, 8).ok_or_else(invalid)?),
            25 if data.len() >= 25 => {
                tabs.entry(id).or_default().group =
                    (data[24] != 0).then(|| *data[8..].first_chunk::<16>().unwrap());
            }
            27 if data.len() >= 20 => {
                if let Some(name) = title(&data[20..]) {
                    groups.insert(*data[4..].first_chunk::<16>().unwrap(), name);
                }
            }
            _ => {}
        }
    }
    let mut tabs: Vec<_> = tabs
        .into_values()
        .filter(|tab| tab.window.is_some())
        .collect();
    tabs.sort_by_key(|tab| (tab.window, tab.position));
    Ok(tabs
        .into_iter()
        .filter_map(|tab| {
            let (url, title) = match tab.selected {
                Some(index) => tab.pages.get(&index)?,
                None => tab.pages.last_key_value()?.1,
            };
            let kind = if tab.pinned {
                TabKind::Pinned
            } else {
                TabKind::Regular
            };
            let group = tab
                .group
                .and_then(|id| groups.get(&id))
                .map_or("", String::as_str);
            let mut page = OpenTab::new(url, title, kind, group)?;
            let window = tab.window?;
            page.window = window.to_string();
            page.selected = selected.get(&window) == Some(&tab.position);
            if let Some(id) = tab.group {
                let mut folder = super::TabFolder::named(group);
                folder.key = format!("{:032x}", u128::from_le_bytes(id));
                page.folders = vec![folder];
            }
            Some(page)
        })
        .collect())
}
