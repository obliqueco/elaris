// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use crate::app::AppState;
use crate::app::downloads_page::{Row, Rows};
use crate::ui::components::{controls, widgets};
use crate::ui::icons;
use crate::ui::theme::{self, Theme};
use elaris_core::downloads::{Download, DownloadId};
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, GrowthSpec, col, el, row, text};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Page { stacked: bool },
    Panel,
}

impl Surface {
    fn row_height(self) -> f32 {
        match self {
            Self::Page { stacked: true } => theme::DOWNLOAD_ROW_HEIGHT + theme::DOWNLOAD_ACTION,
            _ => theme::DOWNLOAD_ROW_HEIGHT,
        }
    }
}

pub(super) fn panel_key(id: DownloadId) -> String {
    format!("download-row-{}", id.get())
}

pub(in crate::ui) fn page(rows: Rc<Rows>, theme: &Theme, reduced: bool, stacked: bool) -> El {
    let headings = rows.headings();
    let list = container().key("downloads-rows");
    windowed(list, rows, theme, reduced, Surface::Page { stacked }).virtual_sticky_headers(headings)
}

pub(super) fn panel(state: &AppState, rows: Rc<Rows>, theme: &Theme, reduced: bool) -> El {
    let list = container().key("downloads-panel-rows").gap(theme::TAB_GAP);
    if rows.len() as f32 * theme::DOWNLOAD_ROW_HEIGHT <= 2.0 * theme::DOWNLOADS_MAX_HEIGHT {
        return list.children((0..rows.len()).map(|index| {
            let item = rows.row(index);
            let key = row_key(Surface::Panel, &item);
            let entry = build(state, &item, index, theme, reduced, Surface::Panel).key(key);
            match item {
                Row::Transfer(position, _) => {
                    entry.position_in_set(position + 1, rows.transfers.len())
                }
                _ => entry,
            }
        }));
    }
    windowed(list, rows, theme, reduced, Surface::Panel)
}

fn container() -> El {
    col().w_full().role("list").label("Downloads")
}

fn windowed(list: El, rows: Rc<Rows>, theme: &Theme, reduced: bool, surface: Surface) -> El {
    let theme = theme.clone();
    let keys = Rc::clone(&rows);
    let positions = Rc::clone(&rows);
    let version = rows.version;
    list.growth(GrowthSpec::default())
        .virtual_rows(
            rows.len(),
            surface.row_height(),
            move |_: &AppState, index| row_key(surface, &keys.row(index)),
            move |state: &AppState, index| {
                build(state, &rows.row(index), index, &theme, reduced, surface)
            },
        )
        .virtual_rows_version(version)
        // A download started while the list is at its top shows there.
        .scroll_anchor()
        .virtual_overscan(theme::LIST_OVERSCAN, theme::LIST_REMOUNT_EDGE)
        .virtual_row_set_pos(move |index| match positions.row(index) {
            Row::Transfer(position, _) => Some((position + 1, Some(positions.transfers.len()))),
            _ => None,
        })
}

fn row_key(surface: Surface, item: &Row) -> std::borrow::Cow<'static, str> {
    match (surface, item) {
        (Surface::Page { .. }, Row::Active) => "downloads-in-progress".into(),
        (Surface::Panel, Row::Active) => "downloads-panel-in-progress".into(),
        (Surface::Page { .. }, Row::Finished) => "downloads-finished".into(),
        (Surface::Panel, Row::Finished) => "downloads-panel-finished".into(),
        (Surface::Panel, Row::Transfer(_, entry)) => panel_key(entry.id).into(),
        (Surface::Page { .. }, Row::Transfer(_, entry)) => {
            format!("download-{}", entry.id.get()).into()
        }
    }
}

fn build(
    state: &AppState,
    item: &Row,
    index: usize,
    theme: &Theme,
    reduced: bool,
    surface: Surface,
) -> El {
    let row = match *item {
        Row::Active => heading("In progress", &icons::DOWNLOAD, theme, surface),
        Row::Finished => {
            let title = match (state.browser.private, surface) {
                (true, _) => "This session",
                (_, Surface::Page { .. }) => "Earlier",
                (_, Surface::Panel) => "History",
            };
            heading(title, &icons::HISTORY, theme, surface)
        }
        Row::Transfer(position, entry) => {
            let selected = surface == Surface::Panel
                && state
                    .downloads_shelf
                    .selected
                    .is_some_and(|(id, _)| id == entry.id);
            let Some(row) = state.browser.with_download(entry, |download| {
                download_row(state, download, theme, reduced, selected, surface)
            }) else {
                return el();
            };
            if surface != Surface::Panel {
                return row;
            }
            let highlight = move |state: &mut AppState, inside, tx: &mut elaris_ui::Tx| {
                let selection = Some((entry.id, position));
                if inside && state.downloads_shelf.selected != selection {
                    state.downloads_shelf.selected = selection;
                    tx.animated();
                } else {
                    tx.live_only();
                }
            };
            // As in the omnibox, only a pointer that moves picks a row.
            row.on_pointer_move_local(move |state: &mut AppState, _, tx| highlight(state, true, tx))
                .on_focus_within_change(highlight)
        }
    };
    if surface == Surface::Panel
        && index as f32 * theme::DOWNLOAD_ROW_HEIGHT < theme::DOWNLOADS_MAX_HEIGHT
    {
        row.transition(theme::overlay_row_transition(
            reduced,
            elaris_ui::Side::Bottom,
        ))
        .enter_delay(theme::overlay_row_delay(index, reduced))
    } else {
        row
    }
}

fn heading(
    title: &'static str,
    glyph: &'static elaris_ui::Icon,
    theme: &Theme,
    surface: Surface,
) -> El {
    if let Surface::Page { .. } = surface {
        return widgets::section_heading(glyph, title, theme).fill(elaris_ui_kit::over(
            widgets::section_tint(theme),
            theme.internal_page.alpha(1.0),
        ));
    }
    row()
        .w_full()
        .h(theme::OMNIBOX_LABEL_HEIGHT)
        .pl(theme::ROW_PADDING)
        .center_y()
        .child(
            text(title)
                .font(type_::LABEL)
                .color(theme.text_muted)
                .role("heading"),
        )
}

fn download_row(
    state: &AppState,
    download: &Download,
    theme: &Theme,
    reduced: bool,
    selected: bool,
    surface: Surface,
) -> El {
    let scope = match surface {
        Surface::Page { .. } => "page-download",
        Surface::Panel => "download",
    };
    let status = super::status_text(download);
    let title = text(download.filename.clone())
        .font(type_::BODY)
        .color(theme.text)
        .single_line()
        .truncate();
    let mut details = widgets::stacked_copy(title, &status, theme)
        .key(format!("{scope}-details-{}", download.id.get()));
    if download.status.is_active() {
        details = details.child(super::progress_bar(download, theme, reduced, scope));
    }
    let actions = super::actions::buttons(state, download, theme, scope);
    let entry = controls::result_row(theme, selected, state.chrome_radius())
        .h(surface.row_height())
        .px(theme::ROW_PADDING)
        .role("listitem")
        .label(format!("{}, {}", download.filename, status));
    if let Surface::Page { stacked: true } = surface {
        return entry.child(
            col()
                .w_full()
                .gap(space::S1)
                .child(details)
                .child(actions.justify_end()),
        );
    }
    entry
        .gap(theme::ROW_GAP + 4.0)
        .child(super::file_tile(
            download,
            theme::DOWNLOAD_TILE,
            theme,
            scope,
        ))
        .child(details.grow(1.0))
        .child(actions)
}
