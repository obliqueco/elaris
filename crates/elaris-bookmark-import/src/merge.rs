// SPDX-License-Identifier: GPL-3.0-only

//! Adding imported bookmarks to Elaris without disturbing what is there.

use elaris_core::bookmarks::{BookmarkId, Bookmarks, Error, FolderMerge};

use crate::{Import, Node};

/// Folders nest no deeper than this; anything below is flattened into its parent.
const MAX_DEPTH: usize = 32;
/// Where bookmarks from other browsers go when a file has no bar of its own.
const OTHER_TITLE: &str = "Other bookmarks";

/// What an import changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub added: usize,
    /// Links already in Elaris, which are not added twice.
    pub skipped: usize,
}

pub fn restore_roots(
    bookmarks: &mut Bookmarks,
    import: &Import,
    now: u64,
) -> Result<Summary, Error> {
    let mut summary = Summary::default();
    for (id, nodes) in [
        (BookmarkId::BAR, &import.bar),
        (BookmarkId::OTHER, &import.other),
    ] {
        bookmarks.merge_into(id, |folder| {
            add_all(folder, nodes, now, 0, &mut summary, true)
        })?;
    }
    Ok(summary)
}

/// Adds `import` in a folder named "Imported from `source`" in Other Bookmarks. Importing again
/// fills the same folder and skips links it already holds, so it can be repeated safely.
pub fn merge(
    bookmarks: &mut Bookmarks,
    import: Import,
    source: &str,
    now: u64,
) -> Result<Summary, Error> {
    merge_ref(bookmarks, &import, source, now)
}

/// Like [`merge`], retaining the input for retries against a newer bookmark list.
pub fn merge_ref(
    bookmarks: &mut Bookmarks,
    import: &Import,
    source: &str,
    now: u64,
) -> Result<Summary, Error> {
    bookmarks.merge_into(BookmarkId::OTHER, |other| {
        let mut summary = Summary::default();
        let mut folder = other.folder(&format!("Imported from {source}"), now);
        add_all(&mut folder, &import.bar, now, 0, &mut summary, false);
        if !import.bar.is_empty() && !import.other.is_empty() {
            let mut others = folder.folder(OTHER_TITLE, now);
            add_all(&mut others, &import.other, now, 0, &mut summary, false);
        } else {
            add_all(&mut folder, &import.other, now, 0, &mut summary, false);
        }
        summary
    })
}

fn add_all(
    folder: &mut FolderMerge<'_>,
    nodes: &[Node],
    now: u64,
    depth: usize,
    summary: &mut Summary,
    distinct: bool,
) {
    let mut occurrences = std::collections::HashMap::new();
    add_nodes(
        folder,
        nodes,
        now,
        depth,
        summary,
        distinct,
        &mut occurrences,
    );
}

fn add_nodes<'a>(
    folder: &mut FolderMerge<'_>,
    nodes: &'a [Node],
    now: u64,
    depth: usize,
    summary: &mut Summary,
    distinct: bool,
    occurrences: &mut std::collections::HashMap<(bool, &'a str), usize>,
) {
    for node in nodes {
        let added = if node.added == 0 { now } else { node.added };
        match &node.url {
            Some(url) => {
                let occurrence = occurrences.entry((true, url.trim())).or_insert(0);
                let inserted = folder.add_link_at(&node.title, url, added, *occurrence);
                *occurrence += usize::from(distinct);
                if inserted {
                    summary.added += 1;
                } else if !url.trim().is_empty() {
                    summary.skipped += 1;
                }
            }
            None if depth >= MAX_DEPTH => {
                add_nodes(
                    folder,
                    &node.children,
                    now,
                    depth + 1,
                    summary,
                    distinct,
                    occurrences,
                );
            }
            None => {
                let occurrence = occurrences.entry((false, node.title.trim())).or_insert(0);
                let mut target = folder.folder_at(&node.title, added, *occurrence);
                *occurrence += usize::from(distinct);
                add_all(
                    &mut target,
                    &node.children,
                    now,
                    depth + 1,
                    summary,
                    distinct,
                );
            }
        }
    }
}
