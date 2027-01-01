// SPDX-License-Identifier: GPL-3.0-only

use elaris_session::folder_style::FolderIcon;
use elaris_ui::tok::{space, type_};
use elaris_ui::{
    Align, Color, Cursor, Cx, El, Icon, Shape, Side, Tx, canvas, col, el, icon, row, text,
};

use crate::app::AppState;
use crate::tab::FolderId;
use crate::ui::components::menu::Popover;
use crate::ui::icons;
use crate::ui::theme::{self, Theme};

const COLUMNS: usize = 6;
const CELL: f32 = 32.0;
/// How far the arrow reaches out of the panel toward the header; also the panel's gap to the
/// sidebar.
const ARROW: f32 = 6.0;
const MENU: &str = "folder-style-menu";

/// Opens the picker on `folder` with keyboard focus on the folder's current icon.
pub(in crate::ui) fn open(state: &mut AppState, folder: FolderId, tx: &mut Tx) {
    state.customize_folder(folder);
    #[cfg(elaris_ui = "macos")]
    if crate::platform::macos::folder_style::claim(state.window_id) {
        return;
    }
    let current = state.browser.folder(folder).and_then(|found| found.icon);
    tx.focus(icon_key(current.map_or("Folder", FolderIcon::label)), false);
}

pub(crate) fn icon_key(label: &str) -> String {
    format!("folder-style-icon-{}", label.to_lowercase())
}

pub(super) fn view(state: &AppState, cx: &mut Cx<AppState>, theme: &Theme, overlays: &mut Vec<El>) {
    let Some((folder, point)) = state.folder_style_picker() else {
        return;
    };
    let Some(found) = state.browser.folder(folder) else {
        return;
    };
    let return_to = crate::ui::sidebar::tabs::folder_key(folder);
    let header = cx.window_layout(&return_to);
    // A collapsed sidebar's docked rect is a zero-width strip at the window's edge; while it
    // floats, the panel over the page is the sidebar the picker sits beside.
    let sidebar = cx.window_layout(if state.sidebar.peeking {
        "sidebar-peek"
    } else {
        "sidebar"
    });
    let on_right = state.sidebar_on_right();
    #[cfg(elaris_ui = "macos")]
    if crate::platform::macos::folder_style::installed() {
        use elaris_ui::PopoverEdge;
        let (rect, edge) = match (header, sidebar) {
            (Some(chip), _) if state.horizontal_tabs() => (chip, PopoverEdge::Bottom),
            (Some(header), Some(sidebar)) => {
                let x = if on_right {
                    sidebar[0]
                } else {
                    sidebar[0] + sidebar[2]
                };
                (
                    [x, header[1], 1.0, header[3]],
                    if on_right {
                        PopoverEdge::Left
                    } else {
                        PopoverEdge::Right
                    },
                )
            }
            _ => ([point.x, point.y, 1.0, 1.0], PopoverEdge::Bottom),
        };
        overlays.push(crate::platform::macos::folder_style::anchor(rect, edge));
        return;
    }
    let body = panel(found.icon, theme, move |state: &mut AppState, change| {
        change.apply(state, folder)
    });
    let popover = Popover::new("folder-style")
        .label(format!("Customize \u{201c}{}\u{201d}", found.name))
        .open(true)
        .on_close_anywhere(AppState::close_folder_style_picker)
        .child(body);
    // Beside the sidebar, level with the header, so the picker never covers the folder it
    // restyles; under the chip in the tab strip. A header that is not laid out falls back to
    // where the menu was.
    let popover = match (header, sidebar) {
        (Some(chip), _) if state.horizontal_tabs() => popover
            .placement(Side::Bottom, Align::Center)
            .beside(chip, ARROW, return_to),
        (Some(header), Some(sidebar)) => {
            let edge = if on_right {
                sidebar[0]
            } else {
                sidebar[0] + sidebar[2]
            };
            let side = if on_right { Side::Left } else { Side::Right };
            popover.placement(side, Align::Start).beside(
                [edge, header[1], 0.0, header[3]],
                ARROW,
                return_to,
            )
        }
        _ => popover.at(point.x, point.y, return_to),
    };
    popover.build(state, theme, overlays);
    if let Some((header, panel)) = header.zip(cx.window_layout(MENU)) {
        overlays.extend(arrow(header, panel, theme.panel_fill(state), theme));
    }
}

/// The small arrow on the panel's edge that points at the header's middle. It follows the
/// panel's laid-out rect, so it still points at the header when the panel shifts up near the
/// bottom of the window or flips to the other side. Under a chip in the tab strip it sits on the
/// panel's top edge, even when the panel shifts sideways to stay in the window.
fn arrow(header: [f32; 4], panel: [f32; 4], fill: Color, theme: &Theme) -> Option<El> {
    if panel[1] >= header[1] + header[3] {
        let middle = header[0] + header[2] / 2.0;
        let left = panel[0] + theme::MENU_RADIUS / 2.0;
        let right = panel[0] + panel[2] - theme::MENU_RADIUS / 2.0;
        if middle - ARROW < left || middle + ARROW > right {
            return None;
        }
        let outline = vec![[0.0, ARROW + 1.0], [ARROW, 0.0], [2.0 * ARROW, ARROW + 1.0]];
        let shape = Shape::new()
            .fill(outline.clone(), fill)
            .stroke(outline, 1.0, theme.overlay_border)
            .view_box(2.0 * ARROW, ARROW + 1.0);
        return Some(
            canvas(shape)
                .key("folder-style-arrow")
                .absolute(middle - ARROW, panel[1] - ARROW)
                .size(2.0 * ARROW, ARROW + 1.0)
                .a11y_hidden(),
        );
    }
    let middle = header[1] + header[3] / 2.0;
    // Kept off the rounded corners, where its base would leave a gap to the panel's edge.
    let top = panel[1] + theme::MENU_RADIUS / 2.0;
    let bottom = panel[1] + panel[3] - theme::MENU_RADIUS / 2.0;
    if middle - ARROW < top || middle + ARROW > bottom {
        return None;
    }
    // The panel is right of the header when its left edge is past the header's middle.
    let pointing_left = panel[0] > header[0] + header[2] / 2.0;
    let (x, tip, base) = if pointing_left {
        (panel[0] - ARROW, 0.0, ARROW + 1.0)
    } else {
        (panel[0] + panel[2] - 1.0, ARROW + 1.0, 0.0)
    };
    let outline = vec![[base, 0.0], [tip, ARROW], [base, 2.0 * ARROW]];
    let shape = Shape::new()
        .fill(vec![[base, 0.0], [tip, ARROW], [base, 2.0 * ARROW]], fill)
        .stroke(outline, 1.0, theme.overlay_border)
        .view_box(ARROW + 1.0, 2.0 * ARROW);
    Some(
        canvas(shape)
            .key("folder-style-arrow")
            .absolute(x, middle - ARROW)
            .size(ARROW + 1.0, 2.0 * ARROW)
            .a11y_hidden(),
    )
}

#[derive(Clone, Copy)]
pub(crate) enum Change {
    Icon(Option<FolderIcon>),
    Reset,
}

impl Change {
    pub(crate) fn apply(self, state: &mut AppState, folder: FolderId) {
        match self {
            Self::Icon(icon) => state.browser.set_folder_icon(folder, icon),
            Self::Reset => {
                state.browser.set_folder_icon(folder, None);
                state.browser.set_folder_color(folder, None);
            }
        }
    }
}

#[cfg(elaris_ui = "macos")]
pub(crate) fn size() -> (f32, f32) {
    let padding = 2.0 * space::S3;
    let width = COLUMNS as f32 * (CELL + space::S1) - space::S1;
    let height = 2.0 * theme::MENU_ROW_HEIGHT
        + 2.0 * CELL
        + 4.0 * space::S1
        + 1.0
        + 2.0 * theme::MENU_SEPARATOR_GAP;
    (width + padding, height + padding)
}

pub(crate) fn panel<S: 'static>(
    selected: Option<FolderIcon>,
    theme: &Theme,
    edit: impl Fn(&mut S, Change) + Copy + 'static,
) -> El {
    let ink = theme.text_muted;
    let choices = std::iter::once(None).chain(FolderIcon::ALL.map(Some));
    let cells: Vec<El> = choices
        .map(|choice| {
            let glyph = choice.map_or(&icons::FOLDER, icons::folder_icon);
            let label = choice.map_or("Folder", FolderIcon::label);
            icon_cell(edit, choice, glyph, label, selected == choice, ink, theme)
        })
        .collect();
    let mut grid = col().gap(space::S1);
    let mut cells = cells.into_iter().peekable();
    while cells.peek().is_some() {
        grid = grid.child(row().gap(space::S1).children(cells.by_ref().take(COLUMNS)));
    }
    let reset = row()
        .key("folder-style-reset")
        .h(theme::MENU_ROW_HEIGHT)
        .px(theme::MENU_ROW_PADDING)
        .center_y()
        .radius(theme::MENU_ITEM_RADIUS)
        .continuous_corners()
        .hover(theme.hover)
        .press(theme.press)
        .focus_highlight(theme.overlay_selected)
        .focusable(true)
        .press_on_return()
        .role("button")
        .label("Use Default Folder")
        .on_press(move |state| edit(state, Change::Reset))
        .child(
            text("Use Default Folder")
                .font(type_::BODY)
                .color(theme.text),
        );
    col()
        .gap(space::S1)
        .child(heading("Icon", theme))
        .child(grid.role("radiogroup").label("Icon").focus_group())
        .child(separator(theme))
        .child(reset)
}

fn icon_cell<S: 'static>(
    edit: impl Fn(&mut S, Change) + 'static,
    choice: Option<FolderIcon>,
    glyph: &'static Icon,
    label: &'static str,
    chosen: bool,
    ink: Color,
    theme: &Theme,
) -> El {
    let cell = el()
        .key(icon_key(label))
        .size(CELL, CELL)
        .center()
        .radius(theme::MENU_ITEM_RADIUS)
        .continuous_corners()
        .hover(theme.hover)
        .press(theme.press)
        .focus_highlight(theme.overlay_selected)
        .focusable(true)
        .focus_selected(chosen)
        .press_on_return()
        .role("radio")
        .label(label)
        .help(label)
        .checked(chosen)
        .cursor(Cursor::Pointer)
        .on_press(move |state| edit(state, Change::Icon(choice)))
        .child(icon(glyph, theme::ICON).color(if chosen { ink } else { theme.icon }));
    if chosen {
        cell.fill(theme.overlay_selected).border(1.0, theme.accent)
    } else {
        cell
    }
}

fn heading(label: &'static str, theme: &Theme) -> El {
    row()
        .h(theme::MENU_ROW_HEIGHT)
        .center_y()
        .a11y_hidden()
        .child(text(label).font(type_::LABEL).color(theme.text_muted))
}

fn separator(theme: &Theme) -> El {
    el().h(1.0)
        .my(theme::MENU_SEPARATOR_GAP)
        .fill(theme.separator)
        .a11y_hidden()
}
