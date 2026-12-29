// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;

use crate::source::{Layout, profile_dirs, read_limited_for};
use crate::{Error, Import, OpenTab, Source, Visit, arc, ardia, chromium, firefox, history};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub struct Categories {
    pub bookmarks: bool,
    pub tabs: bool,
    pub history: bool,
}

#[derive(Default)]
pub struct BrowserData {
    pub profiles: Vec<BrowserProfile>,
    pub spaces: Vec<BrowserSpace>,
    pub bookmark_error: Option<Error>,
    pub tab_error: Option<Error>,
    pub history_error: Option<Error>,
}

#[derive(Default)]
pub struct BrowserProfile {
    pub key: String,
    pub name: String,
    pub bookmarks: Import,
    pub history: Vec<Visit>,
}

#[derive(Default)]
pub struct BrowserSpace {
    pub profile: String,
    pub key: String,
    pub name: String,
    pub tabs: Vec<OpenTab>,
}

fn record<T>(result: Result<T, Error>, issue: &mut Option<Error>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            if issue.is_none() || matches!(error, Error::Denied(_)) {
                *issue = Some(error);
            }
            None
        }
    }
}

impl Source {
    pub fn migrate(self, categories: Categories) -> BrowserData {
        let mut data = BrowserData::default();
        let layout = self.layout();
        let root = match layout {
            Layout::Firefox(..) => self
                .firefox_profile()
                .and_then(|dir| Some(dir.parent()?.to_owned())),
            _ => layout.chromium_data(),
        };
        match layout {
            Layout::Arc if categories.bookmarks || categories.tabs => {
                let sidebar = self
                    .find()
                    .ok_or(Error::NotFound(self.label()))
                    .and_then(|path| read_limited_for(&path, Some(self)))
                    .and_then(|bytes| arc::migrate(&bytes, categories));
                match sidebar {
                    Ok(sidebar) => data = sidebar,
                    Err(error) => {
                        if categories.tabs {
                            data.tab_error = Some(error.clone());
                        }
                        if categories.bookmarks {
                            data.bookmark_error = Some(error);
                        }
                    }
                }
            }
            Layout::Ardia => {
                if categories.bookmarks
                    && let Some(path) = self.find()
                    && let Some(trees) = record(
                        read_limited_for(&path, Some(self))
                            .and_then(|bytes| ardia::profiles(&bytes)),
                        &mut data.bookmark_error,
                    )
                {
                    for (id, tree) in trees {
                        data.profile(&id).bookmarks = tree;
                    }
                }
                if categories.tabs
                    && let Some(tabs) = record(self.load_tabs(), &mut data.tab_error)
                {
                    data.add_tabs(tabs);
                }
            }
            Layout::Safari => {
                if categories.bookmarks
                    && let Some(tree) = record(self.load(), &mut data.bookmark_error)
                {
                    data.profile("Default").bookmarks = tree;
                }
                if categories.history
                    && let Some(visits) = record(self.load_history(), &mut data.history_error)
                {
                    data.profile("Default").history = visits;
                }
                if categories.tabs
                    && let Some(tabs) = record(self.load_tabs(), &mut data.tab_error)
                {
                    data.add_tabs(tabs);
                }
            }
            _ => {}
        }
        let dia_tab_file = (matches!(layout, Layout::Dia) && categories.tabs)
            .then(|| self.tab_file())
            .flatten()
            .filter(|p| p.ends_with("StorableProfileContainers.json"));
        if let Some(root) = root {
            data.read_profiles(
                self,
                &root,
                Categories {
                    tabs: categories.tabs && dia_tab_file.is_none(),
                    ..categories
                },
            );
        }
        if let Some(path) = dia_tab_file
            && let Some(tabs) = record(self.read_tabs(&path), &mut data.tab_error)
        {
            data.add_dia_tabs(tabs);
        }
        data.profiles.retain(|p| {
            !p.bookmarks.bar.is_empty()
                || !p.bookmarks.other.is_empty()
                || !p.history.is_empty()
                || data.spaces.iter().any(|s| s.profile == p.key)
        });
        data
    }
}

impl BrowserData {
    pub(crate) fn profile(&mut self, key: &str) -> &mut BrowserProfile {
        let key = if key.is_empty() { "Default" } else { key };
        if let Some(i) = self.profiles.iter().position(|p| p.key == key) {
            return &mut self.profiles[i];
        }
        self.profiles.push(BrowserProfile {
            key: key.to_owned(),
            name: key.to_owned(),
            ..Default::default()
        });
        self.profiles.last_mut().unwrap()
    }

    fn read_profiles(&mut self, source: Source, root: &Path, options: Categories) {
        let gecko = matches!(source.layout(), Layout::Firefox(..));
        for (key, name, dir) in profile_dirs(root, gecko) {
            self.profile(&key).name = name;
            let file = dir.join(if gecko { "places.sqlite" } else { "Bookmarks" });
            if options.bookmarks && file.is_file() {
                let tree = if gecko {
                    firefox::read(&file)
                } else {
                    read_limited_for(&file, Some(source))
                        .and_then(|bytes| chromium::parse(&String::from_utf8_lossy(&bytes)))
                };
                if let Some(tree) = record(tree, &mut self.bookmark_error) {
                    let bookmarks = &mut self.profile(&key).bookmarks;
                    bookmarks.bar.extend(tree.bar);
                    bookmarks.other.extend(tree.other);
                }
            }
            if options.history {
                let path = dir.join(if gecko { "places.sqlite" } else { "History" });
                let reader = if gecko {
                    history::firefox
                } else {
                    history::chromium
                };
                if path.is_file()
                    && let Some(visits) =
                        record(source.read_history(&path, reader), &mut self.history_error)
                {
                    self.profile(&key).history = visits;
                }
            }
            if !options.tabs || source == Source::Arc {
                continue;
            }
            let Some(path) = source.profile_session(&dir) else {
                continue;
            };
            if gecko {
                let session = read_limited_for(&path, Some(source))
                    .and_then(|bytes| crate::tabs::firefox::spaces(&bytes));
                if let Some(spaces) = record(session, &mut self.tab_error) {
                    for mut space in spaces {
                        space.profile.clone_from(&key);
                        self.spaces.push(space);
                    }
                }
            } else if let Some(mut tabs) = record(source.read_tabs(&path), &mut self.tab_error) {
                for tab in &mut tabs {
                    tab.profile.clone_from(&key);
                }
                self.add_tabs(tabs);
            }
        }
    }

    pub fn add_dia_tabs(&mut self, mut tabs: Vec<OpenTab>) {
        for tab in &mut tabs {
            if tab.profile.is_empty() {
                if !tab.folders.is_empty() {
                    let folder = tab.folders.remove(0);
                    let mut matches = self.profiles.iter().filter(|p| p.name == folder.name);
                    tab.profile = match (matches.next(), matches.next()) {
                        (Some(profile), None) => profile.key.clone(),
                        _ => folder.name,
                    };
                }
            } else if tab.folders.first().is_some_and(|f| {
                f.name == tab.profile
                    || self
                        .profiles
                        .iter()
                        .any(|p| p.key == tab.profile && p.name == f.name)
            }) {
                tab.folders.remove(0);
            }
        }
        let mut first = std::collections::HashMap::new();
        for tab in &tabs {
            if !tab.window.is_empty() {
                first
                    .entry(tab.profile.clone())
                    .or_insert_with(|| tab.window.clone());
            }
        }
        for tab in &mut tabs {
            if tab.window.is_empty()
                && let Some(window) = first.get(&tab.profile)
            {
                tab.window.clone_from(window);
            }
        }
        self.add_tabs(tabs);
    }

    fn add_tabs(&mut self, tabs: Vec<OpenTab>) {
        let mut indices = std::collections::HashMap::new();
        for mut tab in tabs {
            let profile = self.profile(&tab.profile).key.clone();
            let window = std::mem::take(&mut tab.window);
            let index = *indices
                .entry((profile.clone(), window.clone()))
                .or_insert_with(|| {
                    let i = self.spaces.len();
                    self.spaces.push(BrowserSpace {
                        profile,
                        key: window,
                        name: String::new(),
                        tabs: Vec::new(),
                    });
                    i
                });
            self.spaces[index].tabs.push(tab);
        }
    }
}
