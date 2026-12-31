// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;

use elaris_core::bookmarks::{Bookmark, BookmarkId};
use elaris_ui::{DragPayload, El, el};

use crate::app::AppState;
use crate::app::bookmarks::DropPosition;
use crate::ui::theme::{self, Theme};

struct Dragged {
    window: u64,
    revision: u64,
    ids: HashSet<BookmarkId>,
    folders_only: bool,
    destinations: HashSet<BookmarkId>,
}

#[derive(Clone, Copy)]
pub(super) enum Site {
    Tree(usize),
    /// A row in the list of the folder shown.
    Row(BookmarkId),
    Search,
    End,
}

impl Site {
    fn position(
        self,
        folder: bool,
        nested: bool,
        folders_only: bool,
        ratio: f32,
    ) -> Option<DropPosition> {
        let beside = match self {
            Site::Row(_) => true,
            Site::Tree(depth) => depth > 0 && folders_only,
            Site::Search | Site::End => false,
        };
        if folder && (!beside || (ratio > 0.25 && ratio < 0.75)) {
            Some(DropPosition::Inside)
        } else if !beside {
            None
        } else if ratio < 0.5 {
            Some(DropPosition::Above)
        } else if matches!(self, Site::Tree(_)) && nested {
            Some(DropPosition::FirstChild)
        } else {
            Some(DropPosition::Below)
        }
    }
}

#[cfg(test)]
#[test]
fn folder_tree_accepts_only_folders_between_entries_and_search_has_no_gaps() {
    let tree = Site::Tree(1);
    assert_eq!(
        tree.position(true, false, true, 0.1),
        Some(DropPosition::Above)
    );
    assert_eq!(
        tree.position(true, false, true, 0.9),
        Some(DropPosition::Below)
    );
    assert_eq!(
        tree.position(true, true, true, 0.9),
        Some(DropPosition::FirstChild)
    );
    assert_eq!(
        tree.position(true, true, false, 0.9),
        Some(DropPosition::Inside)
    );
    assert_eq!(
        Site::Tree(0).position(true, true, true, 0.1),
        Some(DropPosition::Inside)
    );
    assert_eq!(Site::Search.position(false, false, false, 0.1), None);
    assert_eq!(
        Site::Search.position(true, false, false, 0.1),
        Some(DropPosition::Inside)
    );
}

pub(super) fn attach(
    mut element: El,
    state: &AppState,
    item: &Bookmark,
    site: Site,
    theme: &Theme,
) -> El {
    let id = item.id;
    let tree = matches!(site, Site::Tree(_));
    let folder = item.is_folder();
    let nested = tree && item.children().iter().any(Bookmark::is_folder);
    if !id.is_root() && !matches!(site, Site::End) {
        element = element
            .on_drag_payload(move |state: &AppState| {
                let page = &state.bookmarks.page;
                let ids = if !tree && page.selected(id) {
                    page.selection()
                } else {
                    HashSet::from([id])
                };
                let bookmarks = state.bookmarks();
                Some(DragPayload::new(Dragged {
                    window: state.window_id,
                    revision: state.bookmarks_revision(),
                    folders_only: !bookmarks.links().any(|link| ids.contains(&link.id)),
                    destinations: bookmarks
                        .folders_except(&ids)
                        .into_iter()
                        .map(|(_, folder)| folder.id)
                        .collect(),
                    ids,
                }))
            })
            .on_payload_drag_start(move |state: &mut AppState, _, _| {
                let page = &mut state.bookmarks.page;
                if !tree && !page.editing_multiple && !page.selected(id) {
                    page.clear_selection();
                }
            })
            .on_payload_drag_end(|state: &mut AppState, _, _| {
                state.bookmarks.page.drop_mark = None
            });
    }
    if let Some((target, in_tree, position)) = state.bookmarks.page.drop_mark
        && target == id
        && tree == in_tree
    {
        element = match position {
            DropPosition::Inside => element.border(theme::FOCUS_WIDTH, theme.tab_drop_indicator),
            _ => {
                let above = position == DropPosition::Above;
                let left = match site {
                    Site::Tree(depth) => {
                        theme::PAGE_NAV_ROW_PADDING
                            + (depth + usize::from(position == DropPosition::FirstChild)) as f32
                                * theme::BOOKMARKS_TREE_INDENT
                    }
                    _ => 0.0,
                };
                element.child(
                    el().pin(
                        Some(left),
                        above.then_some(0.0),
                        Some(0.0),
                        (!above).then_some(0.0),
                    )
                    .h(theme::FOCUS_WIDTH)
                    .fill(theme.tab_drop_indicator)
                    .inert()
                    .a11y_hidden(),
                )
            }
        };
    }
    let at = move |drag: &Dragged, ratio: f32| {
        if (folder && !drag.destinations.contains(&id))
            || matches!(site, Site::Row(parent) if !drag.destinations.contains(&parent))
        {
            return None;
        }
        site.position(folder, nested, drag.folders_only, ratio)
    };
    element
        .accepts_payload(|state: &AppState, payload| {
            payload.downcast_ref::<Dragged>().is_some_and(|drag| {
                drag.window == state.window_id && drag.revision == state.bookmarks_revision()
            })
        })
        .on_payload_hover(move |state: &mut AppState, hover, _| {
            state.bookmarks.page.drop_mark = hover.point().and_then(|point| {
                let position = at(hover.downcast_ref()?, point.y / point.h)?;
                Some((id, tree, position))
            });
        })
        .on_payload_drop_as(move |state: &mut AppState, drag: &Dragged, point, _| {
            if let Some(position) = at(drag, point.y / point.h) {
                state.drop_bookmarks(&drag.ids, id, position);
            }
        })
}
