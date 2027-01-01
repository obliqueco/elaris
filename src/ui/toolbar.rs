// SPDX-License-Identifier: GPL-3.0-only

//! The toolbar's buttons in the two areas the settings keep, and Customize Toolbar: the page
//! area becomes a workbench of every button, dragged onto the toolbar or back off it.

mod extensions;
mod menu;
#[cfg(any(debug_assertions, test))]
pub(in crate::ui) use menu::button as gallery_menu;
mod preview;

use elaris_ui::tok::{space, type_};
use elaris_ui::{
    DragPayload, El, Icon, PayloadHover, PointerEvent, ScrollSpec, Tx, col, el, icon, row, text,
};
use elaris_ui_kit::{Button, ButtonVariant};
use preview::Preview;

use crate::app::{self, AppState};
use crate::shortcuts::Shortcut;
use crate::ui::components::controls::{self, CommandHint};
use crate::ui::icons;
use crate::ui::sidebar::{header, spaces};
use crate::ui::theme::{self, Theme};
use elaris_core::pinned_extensions::PinnedExtension;
use elaris_core::settings::{Toolbar, ToolbarArea, ToolbarItem, ToolbarSlot};

/// Customize Toolbar, while open in a window.
#[derive(Debug, Default)]
pub(crate) struct Customizing {
    /// The sidebar was hidden when customizing began, so it hides again at the end.
    pub(crate) sidebar_was_hidden: bool,
    /// The button being dragged, and the pointer in window points once a target has seen it.
    dragging: Option<(Dragged, Option<[f32; 2]>)>,
    /// Where a drop would place the dragged button.
    preview: Option<Preview>,
}

impl Customizing {
    pub(crate) fn new(sidebar_was_hidden: bool) -> Self {
        Self {
            sidebar_was_hidden,
            ..Self::default()
        }
    }
}

/// A button on its way somewhere, and the place it left: `None` from the workbench.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Dragged {
    item: ToolbarItem,
    from: Option<ToolbarSlot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Slot(ToolbarSlot),
    Center(ToolbarArea),
}

impl Target {
    fn place(self, toolbar: &mut Toolbar, dragged: Dragged) {
        match self {
            Self::Slot(slot) => toolbar.place(dragged.item, dragged.from, slot),
            Self::Center(area) => {
                // Split the flexible gap around the button using the existing saved layout.
                let items = match area {
                    ToolbarArea::Start => &mut toolbar.start,
                    ToolbarArea::End => &mut toolbar.end,
                };
                let Some(index) = items.iter().position(|item| *item == ToolbarItem::Spacer) else {
                    return;
                };
                items.insert(index, ToolbarItem::Spacer);
                toolbar.place(dragged.item, dragged.from, (area, index + 1));
            }
        }
    }
}

/// The rows an area sits in: the vertical layout's header and sidebar, where spacers share the
/// room left over, or a horizontal toolbar, which has none to spare and keeps a spacer narrow.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Bar {
    Vertical,
    Horizontal,
}

/// The workbench's groups of tiles, in order.
const GROUPS: [(&str, &[ToolbarItem]); 4] = [
    (
        "Navigation",
        &[ToolbarItem::Back, ToolbarItem::Forward, ToolbarItem::Reload],
    ),
    (
        "Tabs and pages",
        &[
            ToolbarItem::NewTab,
            ToolbarItem::Bookmarks,
            ToolbarItem::History,
        ],
    ),
    (
        "Tools",
        &[
            ToolbarItem::Downloads,
            ToolbarItem::Extensions,
            ToolbarItem::Menu,
            ToolbarItem::Settings,
        ],
    ),
    (
        "Layout",
        &[
            ToolbarItem::SidebarToggle,
            ToolbarItem::Spaces,
            ToolbarItem::Spacer,
        ],
    ),
];

const TILE_WIDTH: f32 = 96.0;
const TILE_HEIGHT: f32 = 72.0;
const CENTER_MARK: f32 = 2.0;
/// The narrowest a spacer gets while its row has room, and its width in a horizontal toolbar.
const SPACER: f32 = theme::HEADER_GROUP_GAP - theme::NAV_GAP;

/// One area's buttons in a row, or `None` for an empty area outside Customize Toolbar. While
/// customizing, the buttons drag and take drops, the row takes drops past its buttons, and an
/// empty area keeps a slot to drop into. `layer` holds the bookmarks menu.
pub(in crate::ui) fn area(
    state: &AppState,
    theme: &Theme,
    area: ToolbarArea,
    bar: Bar,
    layer: &mut Vec<El>,
) -> Option<El> {
    area_with_glass(state, theme, area, bar, layer, None)
}

pub(in crate::ui) fn area_with_glass(
    state: &AppState,
    theme: &Theme,
    area: ToolbarArea,
    bar: Bar,
    layer: &mut Vec<El>,
    mut glass_cx: Option<&mut elaris_ui::Cx<AppState>>,
) -> Option<El> {
    let items = area_items(state, area, bar);
    let reserved = reserved(state, area);
    let Some(customizing) = &state.toolbar_customize else {
        let pins = visible_pins(state, false);
        let mut row_pins = pins.iter();
        let shown = shown(state, area, bar, pins.len());
        let size = RowSize::measure(shown.iter().map(|&(_, item)| item));
        // A hidden sidebar's toolbar keeps the dock its start area had.
        let docks = bar == Bar::Vertical || (state.collapsed_bar() && area == ToolbarArea::Start);
        let minimum_dock = minimum_dock_width(state, bar);
        let spacing = size.shown_spacing(state.sidebar.width, reserved, minimum_dock, bar);
        let dock_width = if docks && size.docks > 0 {
            let count = state.browser.spaces().len() as f32;
            // A Start row outside the sidebar is not constrained by the remembered sidebar width.
            let budget = if area == ToolbarArea::Start && !header::start_in_sidebar(state) {
                None
            } else {
                Some(state.sidebar.width - reserved.unwrap_or_else(|| row_padding(state)))
            };
            size.dock_width(budget, spacing, minimum_dock, count * theme::SPACE_CELL_MAX)
        } else {
            theme::ICON_BUTTON
        };
        let parts: Vec<_> = shown
            .into_iter()
            .map(|(index, item)| {
                if item == ToolbarItem::Extensions && bar == Bar::Vertical {
                    let pin = row_pins.next().expect("visible toolbar pin");
                    return (item, pinned_extension_button(state, theme, pin));
                }
                if item == ToolbarItem::Spaces && docks {
                    return (
                        item,
                        spaces::dock(state, theme, dock_width, glass_cx.as_deref_mut())
                            .unwrap_or_else(el),
                    );
                }
                let slot = (area, index);
                (item, button(state, theme, item, slot, bar, &pins, layer))
            })
            .collect();
        return (!parts.is_empty()).then(|| arrange(area, bar, parts, spacing, dock_width));
    };
    let spacing = customize_spacing(state, area, bar, items);
    let dragging = customizing.dragging.map(|(dragged, _)| dragged);
    let last = items.len();
    let one_spacer = bar == Bar::Vertical
        && items
            .iter()
            .filter(|&&item| item == ToolbarItem::Spacer)
            .count()
            == 1;
    let mut parts = Vec::new();
    for (index, &item) in items.iter().enumerate() {
        let dragged = Dragged {
            item,
            from: Some((area, index)),
        };
        let button = customize_button(theme, item, area, bar, index);
        let mut button =
            drags(button, dragged).opacity(if dragging == Some(dragged) { 0.35 } else { 1.0 });
        if dragging.is_some() {
            // The control under the pointer can move away in the preview.
            button.set_help("");
        }
        let center = one_spacer && item == ToolbarItem::Spacer;
        if center && dragging.is_some_and(|drag| drag.item != ToolbarItem::Spacer) {
            button = button.center().child(
                el().w(CENTER_MARK)
                    .h(theme::ICON)
                    .fill(theme.control_border)
                    .inert(),
            );
        }
        if index + 1 < last {
            button = button.child(gap_target(area, index + 1, bar));
        }
        let button = takes_drops(button, bar, move |point, dragged| {
            let middle = (point.x - point.w / 2.0).abs() <= point.w / 6.0;
            if center && middle && dragged.item != ToolbarItem::Spacer {
                Target::Center(area)
            } else {
                Target::Slot((area, index + usize::from(point.x > point.w / 2.0)))
            }
        });
        parts.push((item, button));
    }
    if items.is_empty() {
        parts.push((ToolbarItem::Back, empty_slot(theme, area)));
    }
    // The preview owns the reorder motion. On release the controls take its places at once.
    let row = arrange(area, bar, parts, spacing, theme::ICON_BUTTON)
        .key("toolbar-targets")
        .instant_changes();
    let targets = takes_drops(row, bar, move |_, _| Target::Slot((area, last)));
    let frame = if dragging.is_some() {
        Preview::show(
            customizing.preview.as_ref(),
            state,
            theme,
            area,
            bar,
            targets,
        )
    } else {
        area_row(area, bar).child(targets)
    };
    Some(frame.frame_motion(elaris_ui::Anim::INSTANT))
}

fn empty_slot(theme: &Theme, area: ToolbarArea) -> El {
    el().key(format!("toolbar-{}-slot", area.config_key()))
        .size(theme::ICON_BUTTON, theme::ICON_BUTTON)
        .radius(theme::ICON_BUTTON_RADIUS)
        .border(1.0, theme.control_border)
        .label("Empty toolbar area")
}

/// Takes drops in the gap after a button, its parent, for the slot `index` past the gap.
fn gap_target(area: ToolbarArea, index: usize, bar: Bar) -> El {
    let gap = el()
        .key("gap")
        .pin(None, Some(0.0), Some(-theme::NAV_GAP), None)
        .size(theme::NAV_GAP, theme::ICON_BUTTON);
    takes_drops(gap, bar, move |_, _| Target::Slot((area, index)))
}

/// Lays out `area`'s row from its items and the elements built for them. In the sidebar,
/// spacers take the room the buttons leave. The first spacer and the buttons before it share one
/// end of the row with the last spacer and the buttons after it, so two spacers put the buttons
/// between them at the center, or as near it as `spacing` leaves room for. A horizontal toolbar
/// keeps each spacer a narrow gap.
fn arrange(
    area: ToolbarArea,
    bar: Bar,
    parts: Vec<(ToolbarItem, El)>,
    Spacing { spacer, centered }: Spacing,
    dock_width: f32,
) -> El {
    let size = RowSize::measure(parts.iter().map(|&(item, _)| item));
    let row = area_row(area, bar);
    let spacers: Vec<usize> = parts
        .iter()
        .enumerate()
        .filter(|(_, (item, _))| *item == ToolbarItem::Spacer)
        .map(|(index, _)| index)
        .collect();
    let mut parts: Vec<El> = parts
        .into_iter()
        .map(|(item, part)| match item {
            ToolbarItem::Spacer => part.min_w(spacer),
            _ => part,
        })
        .collect();
    let (Bar::Vertical, Some(&first), Some(&last)) = (bar, spacers.first(), spacers.last()) else {
        return row.children(parts);
    };
    // Ends that take the same room centre what lies between them. Otherwise each keeps only its
    // own, and the end with room to spare takes the rest.
    let start = size.start_width(spacer, dock_width);
    let (start_min, end_min) = match size.balanced_ends(spacer, dock_width) {
        Some((a, b)) if centered => (a.max(b), a.max(b)),
        ends => ends.unwrap_or((start, 0.0)),
    };
    let end = |name: &str, children: Vec<El>, minimum: f32| {
        elaris_ui::row()
            .key(format!("toolbar-{}-{name}", area.config_key()))
            .h(theme::ICON_BUTTON)
            .gap(theme::NAV_GAP)
            .center_y()
            .grow(1.0)
            .min_w(minimum)
            .children(children)
    };
    let tail = (first != last).then(|| parts.split_off(last));
    let middle = parts.split_off(first + 1);
    let row = row.child(end("start", parts, start_min)).children(middle);
    match tail {
        Some(tail) => row.child(end("end", tail, end_min)),
        None => row,
    }
}

/// The buttons `area` holds in `bar`. A hidden sidebar's toolbar keeps the start area of the
/// vertical layout and ends like the horizontal one. While customizing, both areas must
/// belong to the toolbar being edited, even if the sidebar is hidden by a shortcut.
fn area_items(state: &AppState, area: ToolbarArea, bar: Bar) -> &[ToolbarItem] {
    if state.toolbar_customize.is_none()
        && state.collapsed_bar()
        && bar == Bar::Horizontal
        && area == ToolbarArea::End
    {
        state.settings.horizontal_toolbar.area(area)
    } else {
        state.toolbar().area(area)
    }
}

pub(in crate::ui) fn bookmarks_in_sidebar(state: &AppState) -> bool {
    let item = ToolbarItem::Bookmarks;
    (header::start_in_sidebar(state) && state.toolbar().start.contains(&item))
        || (state.toolbar().end.contains(&item)
            && !shown_elsewhere(state, ToolbarArea::End, Bar::Vertical, item))
}

/// Whether a hidden sidebar's toolbar already shows `item`, so that `area` leaves it out: its end
/// skips what its start has, and the floating sidebar's bottom row skips what its end has.
fn shown_elsewhere(state: &AppState, area: ToolbarArea, bar: Bar, item: ToolbarItem) -> bool {
    if state.toolbar_customize.is_some()
        || !state.collapsed_bar()
        || area != ToolbarArea::End
        || item == ToolbarItem::Spacer
    {
        return false;
    }
    match bar {
        Bar::Horizontal => state.settings.toolbar.start.contains(&item),
        // The sidebar's dock of spaces is more than the toolbar's menu of them.
        Bar::Vertical => {
            item != ToolbarItem::Spaces && state.settings.horizontal_toolbar.end.contains(&item)
        }
    }
}

/// Buttons available before a collapsed toolbar takes any of them, at their original indices.
/// A sidebar row draws each pin as a button of its own.
fn available_items<'a>(
    state: &'a AppState,
    items: &'a [ToolbarItem],
    bar: Bar,
    pins: usize,
) -> impl Iterator<Item = (usize, ToolbarItem)> + Clone + 'a {
    items
        .iter()
        .copied()
        .enumerate()
        .filter(move |&(_, item)| match item {
            ToolbarItem::SidebarToggle => !state.horizontal_tabs(),
            ToolbarItem::Spaces => state.shows_spaces(),
            ToolbarItem::Back | ToolbarItem::Forward | ToolbarItem::Reload => {
                !state.compact_toolbar()
            }
            ToolbarItem::Downloads => crate::ui::downloads::trigger_visible(state),
            _ => true,
        })
        .flat_map(move |(index, item)| {
            let copies = match item {
                ToolbarItem::Extensions if bar == Bar::Vertical => pins,
                _ => 1,
            };
            std::iter::repeat_n((index, item), copies)
        })
}

fn visible_items<'a>(
    state: &'a AppState,
    area: ToolbarArea,
    items: &'a [ToolbarItem],
    bar: Bar,
    pins: usize,
) -> impl Iterator<Item = (usize, ToolbarItem)> + 'a {
    let visible = available_items(state, items, bar, pins)
        .filter(move |&(_, item)| !shown_elsewhere(state, area, bar, item));
    // Once the toolbar takes the other buttons, the hidden dock's spacers have nothing to centre.
    let empty_footer = bar == Bar::Vertical
        && area == ToolbarArea::End
        && state.toolbar_customize.is_none()
        && state.collapsed_bar()
        && items.contains(&ToolbarItem::Spaces)
        && visible.clone().all(|(_, item)| item == ToolbarItem::Spacer);
    visible.filter(move |_| !empty_footer)
}

/// A horizontal toolbar also has no spacer at either end or beside another.
fn shown(state: &AppState, area: ToolbarArea, bar: Bar, pins: usize) -> Vec<(usize, ToolbarItem)> {
    let items = area_items(state, area, bar);
    let mut shown: Vec<_> = visible_items(state, area, items, bar, pins).collect();
    if bar == Bar::Horizontal {
        let spacer = |&(_, item): &(usize, ToolbarItem)| item == ToolbarItem::Spacer;
        shown.dedup_by(|a, b| spacer(a) && spacer(b));
        if shown.last().is_some_and(spacer) {
            shown.pop();
        }
        if shown.first().is_some_and(spacer) {
            shown.remove(0);
        }
    }
    shown
}

/// Whether `area` holds a row when docked, including an explicit spacer-only row.
pub(in crate::ui) fn holds_row(state: &AppState, area: ToolbarArea) -> bool {
    available_items(
        state,
        state.toolbar().area(area),
        Bar::Vertical,
        pin_count(state),
    )
    .next()
    .is_some()
}

/// The width of `count` buttons side by side.
fn buttons_width(count: usize) -> f32 {
    (count as f32 * (theme::ICON_BUTTON + theme::NAV_GAP) - theme::NAV_GAP).max(0.0)
}

/// How a row shares its room among spacers: the narrowest each gets, and whether the row keeps
/// the buttons between its first and last spacers centred.
#[derive(Clone, Copy)]
struct Spacing {
    spacer: f32,
    centered: bool,
}

/// Sidebar width is checked on every poll. Count visible items without allocating a row.
#[derive(Default)]
struct RowSize {
    items: usize,
    spacers: usize,
    docks: usize,
    first: Option<usize>,
    last: Option<usize>,
    start_docks: usize,
    end_docks: usize,
}

impl RowSize {
    fn measure(items: impl Iterator<Item = ToolbarItem>) -> Self {
        let mut size = Self::default();
        for item in items {
            match item {
                ToolbarItem::Spacer => {
                    size.first.get_or_insert(size.items);
                    size.last = Some(size.items);
                    size.spacers += 1;
                    size.end_docks = 0;
                }
                ToolbarItem::Spaces => {
                    size.docks += 1;
                    if size.first.is_none() {
                        size.start_docks += 1;
                    }
                    size.end_docks += 1;
                }
                _ => {}
            }
            size.items += 1;
        }
        size
    }

    fn start_width(&self, spacer: f32, dock: f32) -> f32 {
        self.first.map_or(0.0, |first| {
            buttons_width(first + 1) - (theme::ICON_BUTTON - spacer)
                + self.start_docks as f32 * (dock - theme::ICON_BUTTON)
        })
    }

    fn balanced_ends(&self, spacer: f32, dock: f32) -> Option<(f32, f32)> {
        let (first, last) = (self.first?, self.last?);
        (first != last).then(|| {
            (
                self.start_width(spacer, dock),
                buttons_width(self.items - last) - (theme::ICON_BUTTON - spacer)
                    + self.end_docks as f32 * (dock - theme::ICON_BUTTON),
            )
        })
    }

    fn unbalanced_width(&self, spacer: f32, dock: f32) -> f32 {
        buttons_width(self.items) - self.spacers as f32 * (theme::ICON_BUTTON - spacer)
            + self.docks as f32 * (dock - theme::ICON_BUTTON)
    }

    fn width(&self, Spacing { spacer, centered }: Spacing, dock: f32, bar: Bar) -> f32 {
        let extra = if centered && bar == Bar::Vertical {
            self.balanced_ends(spacer, dock)
                .map_or(0.0, |(a, b)| (a - b).abs())
        } else {
            0.0
        };
        self.unbalanced_width(spacer, dock) + extra
    }

    /// A narrow spacer where the widest sidebar fits the row, or zero for crowded rows.
    fn spacing(&self, centered: bool, reserved: Option<f32>, dock: f32, bar: Bar) -> Spacing {
        let narrow = Spacing {
            spacer: SPACER,
            centered,
        };
        let fits = reserved.is_none_or(|reserved| {
            reserved + self.width(narrow, dock, bar) <= theme::SIDEBAR_MAX_WIDTH
        });
        if fits {
            narrow
        } else {
            Spacing {
                spacer: 0.0,
                centered,
            }
        }
    }

    /// How the row shows outside Customize Toolbar: centred where the `sidebar` has room for it.
    fn shown_spacing(&self, sidebar: f32, reserved: Option<f32>, dock: f32, bar: Bar) -> Spacing {
        let centered = self.spacing(true, reserved, dock, bar);
        // Layout reports only moves past half a point.
        let fits = reserved
            .is_none_or(|reserved| reserved + self.width(centered, dock, bar) <= sidebar + 0.5);
        if fits {
            centered
        } else {
            self.spacing(false, reserved, dock, bar)
        }
    }

    /// While customizing, a spacer is a button wide to grab where `available` has room. Spacers
    /// narrow to keep a row centred before it gives that up.
    fn customize_spacing(&self, available: f32) -> Spacing {
        let share = |width| (available - width) / self.spacers.max(1) as f32;
        let tightest = Spacing {
            spacer: 0.0,
            centered: true,
        };
        let balanced = share(self.width(tightest, theme::ICON_BUTTON, Bar::Vertical));
        // Layout reports only moves past half a point.
        let centered = balanced + 0.5 >= SPACER;
        let spacer = if centered {
            balanced
        } else {
            share(self.unbalanced_width(0.0, theme::ICON_BUTTON))
        };
        Spacing {
            spacer: spacer.clamp(0.0, theme::ICON_BUTTON),
            centered,
        }
    }

    /// Find a dock width using the same row model as layout and minimum sidebar width.
    /// The minimum keeps every Space visible and clickable even in an overfull saved layout.
    fn dock_width(&self, budget: Option<f32>, spacing: Spacing, minimum: f32, maximum: f32) -> f32 {
        let Some(budget) = budget else { return maximum };
        let fits = |dock| self.width(spacing, dock, Bar::Vertical) <= budget;
        if fits(maximum) {
            return maximum;
        }
        let (mut low, mut high) = (minimum, maximum);
        for _ in 0..12 {
            let mid = (low + high) / 2.0;
            if fits(mid) {
                low = mid;
            } else {
                high = mid;
            }
        }
        low
    }
}

fn minimum_dock_width(state: &AppState, bar: Bar) -> f32 {
    if bar == Bar::Vertical {
        state.browser.spaces().len() as f32 * theme::SPACE_DOT_SQUEEZED
    } else {
        theme::ICON_BUTTON
    }
}

fn row_padding(state: &AppState) -> f32 {
    crate::ui::sidebar::leading_padding(state)
        + crate::ui::sidebar::trailing_padding(state)
        + 2.0 * theme::ICON_BUTTON_INSET
}

/// How `area`'s row lays out `items` in Customize Toolbar, as it is or as a drop would leave it.
fn customize_spacing(
    state: &AppState,
    area: ToolbarArea,
    bar: Bar,
    items: &[ToolbarItem],
) -> Spacing {
    match (bar, reserved(state, area)) {
        (Bar::Vertical, Some(reserved)) => RowSize::measure(items.iter().copied())
            .customize_spacing(state.sidebar.width - reserved),
        _ => Spacing {
            spacer: theme::ICON_BUTTON,
            centered: true,
        },
    }
}

/// The narrowest a row being customized can get, centred or not. It keeps a drop slot even when
/// empty.
fn customize_width(items: &[ToolbarItem], reserved: f32) -> f32 {
    let size = RowSize::measure(items.iter().copied());
    let width = size.unbalanced_width(SPACER, theme::ICON_BUTTON);
    if reserved + width <= theme::SIDEBAR_MAX_WIDTH {
        width.max(theme::ICON_BUTTON)
    } else {
        size.unbalanced_width(0.0, theme::ICON_BUTTON)
    }
}

/// The width an area takes in a horizontal toolbar, each button with the gap after it, for rows
/// that lay out by measure.
pub(in crate::ui) fn area_width(state: &AppState, area: ToolbarArea) -> f32 {
    let items = area_items(state, area, Bar::Horizontal);
    let step = theme::ICON_BUTTON + theme::NAV_GAP;
    if let Some(customizing) = &state.toolbar_customize {
        let items = customizing
            .preview
            .as_ref()
            .map_or(items, |preview| preview.toolbar.area(area));
        return items.len().max(1) as f32 * step;
    }
    let pins = pin_count(state);
    shown(state, area, Bar::Horizontal, pins)
        .into_iter()
        .map(|(_, item)| match item {
            ToolbarItem::Spacer => SPACER + theme::NAV_GAP,
            ToolbarItem::Extensions => step + horizontal_pin_width(state, pins),
            _ => step,
        })
        .sum()
}

/// Makes a sidebar row note how much of the sidebar's width it can't use, which sets how many
/// buttons it has room for and how narrow the sidebar can get.
pub(in crate::ui) fn measure(row: El, area: ToolbarArea) -> El {
    row.on_layout_tx(move |state: &mut AppState, [_, _, width, _], tx| {
        let previous = state.sidebar.toolbar_reserved[area as usize];
        let reserved = state.sidebar.width - width;
        let items = state.toolbar().area(area);
        let spacers = items.iter().filter(|&&item| item == ToolbarItem::Spacer);
        // The budget sizes a dock, and decides whether two spacers centre what is between them.
        let uses_budget = state.toolbar_customize.is_none()
            && (spacers.count() > 1
                || (state.shows_spaces() && items.contains(&ToolbarItem::Spaces)));
        let changed = previous.is_none_or(|old| (old - reserved).abs() >= 0.5);
        // Compare to the last committed budget so successive small changes accumulate instead of
        // leaving the row indefinitely laid out for an old width.
        if !uses_budget || changed {
            state.sidebar.toolbar_reserved[area as usize] = Some(reserved);
        }
        if state.sidebar.width < sidebar_min_width(state) {
            // The next poll widens the sidebar.
            tx.wake_after(std::time::Duration::ZERO);
        }
        // Rebuild for a changed budget, not every layout callback during a sidebar drag.
        if !uses_budget || !changed {
            tx.live_only();
        }
    })
}

/// How much of the sidebar's width `area`'s row can't use, or `None` for a row outside it.
fn reserved(state: &AppState, area: ToolbarArea) -> Option<f32> {
    if area == ToolbarArea::Start && !header::start_in_sidebar(state) {
        return None;
    }
    state.sidebar.toolbar_reserved[area as usize]
}

/// The narrowest `area`'s sidebar row shows all of `items` in outside Customize Toolbar, with
/// those between its first and last spacers `centered` or not.
fn sidebar_row_width(
    state: &AppState,
    area: ToolbarArea,
    items: &[ToolbarItem],
    pins: usize,
    reserved: f32,
    centered: bool,
) -> f32 {
    let items = visible_items(state, area, items, Bar::Vertical, pins).map(|(_, item)| item);
    let size = RowSize::measure(items);
    let dock = minimum_dock_width(state, Bar::Vertical);
    let spacing = size.spacing(centered, Some(reserved), dock, Bar::Vertical);
    size.width(spacing, dock, Bar::Vertical)
}

/// The narrowest sidebar each row shows all its buttons in, and the narrowest that also centres
/// them. A row being customized does not widen the sidebar to centre.
fn sidebar_widths(state: &AppState) -> impl Iterator<Item = (f32, f32)> + '_ {
    let pins = pin_count(state);
    [ToolbarArea::Start, ToolbarArea::End]
        .into_iter()
        .filter_map(move |area| {
            let items = state.toolbar().area(area);
            let reserved = reserved(state, area)?;
            let width = |centered| {
                reserved
                    + if state.toolbar_customize.is_some() {
                        customize_width(items, reserved)
                    } else {
                        sidebar_row_width(state, area, items, pins, reserved, centered)
                    }
            };
            Some((width(false), width(true)))
        })
}

/// The narrowest the sidebar can get with every button in its rows in view.
pub(crate) fn sidebar_min_width(state: &AppState) -> f32 {
    sidebar_widths(state)
        .map(|(narrowest, _)| narrowest)
        .fold(theme::SIDEBAR_MIN_WIDTH, f32::max)
        .min(theme::SIDEBAR_MAX_WIDTH)
}

/// The width a sidebar too narrow for its rows grows to, or `None` where they fit. A row that has
/// to grow gets the room to centre too, if the widest sidebar has it.
pub(in crate::ui) fn widened_sidebar(state: &AppState) -> Option<f32> {
    // Layout reports only moves past half a point.
    let fits = |width: f32| width <= state.sidebar.width + 0.5;
    let width = sidebar_widths(state)
        .map(|(narrowest, centered)| {
            if fits(narrowest) || centered > theme::SIDEBAR_MAX_WIDTH {
                narrowest
            } else {
                centered
            }
        })
        .fold(theme::SIDEBAR_MIN_WIDTH, f32::max)
        .min(theme::SIDEBAR_MAX_WIDTH);
    (!fits(width)).then_some(width)
}

/// The layout after dropping `dragged` at `to` if its row has room for every button, also once
/// customizing ends and each pinned extension has its own, and for centring them. A row with no
/// room left still takes a drop that makes it no wider.
fn fitting_layout(state: &AppState, dragged: Dragged, to: Target, bar: Bar) -> Option<Toolbar> {
    let (Target::Slot((area, _)) | Target::Center(area)) = to;
    let mut toolbar = state.toolbar().clone();
    to.place(&mut toolbar, dragged);
    let budget = if bar == Bar::Horizontal {
        let slots = |toolbar: &Toolbar| toolbar.start.len().max(1) + toolbar.end.len().max(1);
        let before = slots(state.toolbar());
        let width = state
            .sidebar
            .horizontal_strip_width
            .unwrap_or(theme::WINDOW_MIN_SIZE.0);
        let reserve = theme::TOOLBAR_ADDRESS_MIN
            + if state.compact_tabs() {
                theme::HORIZONTAL_COMPACT_TAB + theme::ROW_HEIGHT + 6.0 * theme::ICON_BUTTON
            } else {
                2.0 * theme::HORIZONTAL_VIEWPORT_INSET
            };
        if slots(&toolbar) > before && buttons_width(slots(&toolbar)) + reserve > width {
            return None;
        }
        if !state.collapsed_bar()
            || (area == ToolbarArea::Start && header::spans_window_when_docked(state))
        {
            return Some(toolbar);
        }
        // The same items must still fit their measured sidebar row when it reopens.
        state.sidebar.toolbar_reserved[area as usize]
    } else {
        reserved(state, area)
    };
    let Some(reserved) = budget else {
        return Some(toolbar);
    };
    let pins = pin_count(state);
    let widths = |items: &[ToolbarItem]| {
        let shown = |centered| sidebar_row_width(state, area, items, pins, reserved, centered);
        [customize_width(items, reserved), shown(false), shown(true)]
    };
    let widest = theme::SIDEBAR_MAX_WIDTH;
    let before = widths(state.toolbar().area(area));
    let after = widths(toolbar.area(area));
    // Each width counts on its own: a row too lopsided to centre can fill up without its centred
    // width growing.
    [state.sidebar.width, widest, widest]
        .into_iter()
        .zip(before.into_iter().zip(after))
        .all(|(sidebar, (before, after))| after <= before || after <= sidebar - reserved + 0.5)
        .then_some(toolbar)
}

fn area_row(area: ToolbarArea, bar: Bar) -> El {
    let row = row()
        .key(format!("toolbar-{}", area.config_key()))
        .h(theme::ICON_BUTTON)
        .gap(theme::NAV_GAP)
        .center_y();
    // The sidebar's rows have room for spacers to share: all of the bottom row, and what the
    // top row's other contents leave.
    match (bar, area) {
        (Bar::Vertical, ToolbarArea::End) => row.w_full(),
        (Bar::Vertical, ToolbarArea::Start) => row.grow(1.0).min_w(0.0),
        (Bar::Horizontal, _) => row,
    }
}

/// `item` as `bar` draws it in its slot. `pins` are the toolbar's [`visible_pins`].
fn button(
    state: &AppState,
    theme: &Theme,
    item: ToolbarItem,
    (area, index): ToolbarSlot,
    bar: Bar,
    pins: &[PinnedExtension],
    layer: &mut Vec<El>,
) -> El {
    let plain =
        |key, glyph| controls::icon_button(key, item.label(), glyph, theme::ICON_BUTTON, theme);
    match item {
        ToolbarItem::SidebarToggle => header::toggle_button(state, theme),
        ToolbarItem::Back | ToolbarItem::Forward | ToolbarItem::Reload => {
            header::navigation_button(state, theme, item)
        }
        ToolbarItem::NewTab => plain("toolbar-new-tab", &icons::PLUS)
            .command_hint(Shortcut::NewTab)
            .on_press_tx(app::open_new_tab_omnibox)
            .on_secondary_press(app::open_new_tab_menu),
        ToolbarItem::Downloads => {
            crate::ui::downloads::trigger(state, theme).command_hint(Shortcut::OpenDownloads)
        }
        ToolbarItem::Bookmarks => {
            // The sidebar's bottom row opens its menu upward; every other row sits at the top.
            let up = bar == Bar::Vertical && area == ToolbarArea::End;
            crate::ui::bookmarks::toolbar_button(state, theme, layer, up)
        }
        ToolbarItem::History => plain("toolbar-history", &icons::HISTORY)
            .command_hint(Shortcut::OpenHistory)
            .on_press_tx(app::open_history),
        ToolbarItem::Settings => plain("sidebar-settings", &icons::SETTINGS)
            .command_hint(Shortcut::OpenSettings)
            .on_press_tx(app::open_settings),
        ToolbarItem::Spaces => crate::ui::spaces::switcher(state, theme, layer, theme::ICON_BUTTON),
        ToolbarItem::Menu => {
            let up = bar == Bar::Vertical && area == ToolbarArea::End;
            menu::button(state, theme, up, layer)
        }
        ToolbarItem::Extensions => row()
            .key("horizontal-extensions")
            .center_y()
            .hover_group()
            .radius(theme::ICON_BUTTON_RADIUS)
            .child(
                row()
                    .key(EXTENSION_PINS)
                    .w(horizontal_pin_width(state, pins.len()))
                    .h(theme::ICON_BUTTON)
                    .scroll_x()
                    .clip_soft(0.0)
                    .children(
                        pins.iter()
                            .map(|pin| pinned_extension_button(state, theme, pin)),
                    ),
            )
            .child(extensions::trigger(state, theme, layer))
            .children((!pins.is_empty()).then(|| {
                el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(theme::ICON_BUTTON_RADIUS)
                    .border(1.0, theme.text_muted.alpha(0.55))
                    .group_opacity(0.0, 1.0)
                    .inert()
                    .a11y_hidden()
            })),
        ToolbarItem::Spacer => {
            let spacer = el().key(key(item, area, index));
            match bar {
                Bar::Vertical => spacer.grow(1.0),
                Bar::Horizontal => spacer.w(SPACER),
            }
        }
    }
}

/// The room a compact strip keeps for its active tab. Below the normal minimum window width it only
/// stays open to scrolling.
pub(in crate::ui) fn compact_tab_room(window: f32) -> f32 {
    if window < theme::WINDOW_MIN_SIZE.0 {
        1.0
    } else {
        theme::HORIZONTAL_COMPACT_TAB
    }
}

/// The horizontal toolbar's row of pins, which scrolls when it is too narrow for them all.
const EXTENSION_PINS: &str = "horizontal-extension-pins";

fn pinned_extension_key(id: &str) -> String {
    format!("toolbar-pinned-extension-{id}")
}

/// Scrolls the button of an extension the user just pinned into view.
pub(crate) fn reveal_extension_pin(id: &str, tx: &mut elaris_ui::Tx) {
    tx.scroll_into_view_in(EXTENSION_PINS, pinned_extension_key(id));
}

fn horizontal_pin_width(state: &AppState, pins: usize) -> f32 {
    if pins == 0 {
        return 0.0;
    }
    let width = super::window::size(state)[0];
    let limit = (width / (theme::ICON_BUTTON * 8.0)).floor() as usize;
    let limit = if state.compact_tabs() {
        let step = theme::ICON_BUTTON + theme::NAV_GAP;
        // Count the actual toolbar items without recursively measuring the pin strip itself.
        let fixed: f32 = [ToolbarArea::Start, ToolbarArea::End]
            .into_iter()
            .flat_map(|area| shown(state, area, Bar::Horizontal, pins))
            .map(|(_, item)| {
                if item == ToolbarItem::Spacer {
                    SPACER + theme::NAV_GAP
                } else {
                    step
                }
            })
            .sum();
        #[cfg(elaris_ui = "linux")]
        let controls = super::sidebar::header::controls_width(state, theme::NAV_GAP);
        #[cfg(not(elaris_ui = "linux"))]
        // Allow room for the native titlebar inset even when the titlebar has not been measured.
        let controls = 3.0 * step;
        // The compact strip also needs the address field, New Tab, overflow and drag region.
        let switcher = crate::ui::spaces::titlebar_width(state, 0.0);
        let reserve = controls
            + if switcher > 0.0 { step } else { 0.0 }
            + 2.0 * theme::HORIZONTAL_STRIP_INSET
            + theme::TOOLBAR_ADDRESS_MIN
            + 2.0 * step
            + theme::ROW_HEIGHT
            + 2.0 * theme::NAV_GAP
            + theme::ROW_PADDING
            + compact_tab_room(width);
        let available = (width - fixed - reserve).max(0.0);
        if available < theme::ICON_BUTTON {
            // A full toolbar still shows one pin, which the address field makes room for. Below the
            // normal minimum window width, keep a positive scroll viewport as space allows.
            return if width < theme::WINDOW_MIN_SIZE.0 {
                available
            } else {
                theme::ICON_BUTTON
            };
        }
        limit.min((available / theme::ICON_BUTTON).floor() as usize)
    } else {
        limit
    };
    pins.min(limit) as f32 * theme::ICON_BUTTON
}

fn key(item: ToolbarItem, area: ToolbarArea, index: usize) -> String {
    if item == ToolbarItem::Spacer {
        format!("toolbar-spacer-{}-{index}", area.config_key())
    } else {
        format!("toolbar-{}", item.config_key())
    }
}

fn glyph(item: ToolbarItem) -> Option<&'static Icon> {
    Some(match item {
        ToolbarItem::SidebarToggle => &icons::SIDEBAR,
        ToolbarItem::Back => &icons::BACK,
        ToolbarItem::Forward => &icons::FORWARD,
        ToolbarItem::Reload => &icons::RELOAD,
        ToolbarItem::NewTab => &icons::PLUS,
        ToolbarItem::Downloads => &icons::DOWNLOAD,
        ToolbarItem::Bookmarks => &icons::STAR,
        ToolbarItem::History => &icons::HISTORY,
        ToolbarItem::Settings => &icons::SETTINGS,
        ToolbarItem::Spaces => &icons::SPACES,
        ToolbarItem::Extensions => &icons::EXTENSION,
        ToolbarItem::Menu => &icons::MORE,
        ToolbarItem::Spacer => return None,
    })
}

/// A button as Customize Toolbar shows it, on a faint fill that marks it movable. A spacer shows
/// as an outline, sharing its row's room in the sidebar.
fn customize_button(
    theme: &Theme,
    item: ToolbarItem,
    area: ToolbarArea,
    bar: Bar,
    index: usize,
) -> El {
    let key = key(item, area, index);
    let button = match glyph(item) {
        Some(glyph) => {
            controls::icon_button_style(&key, item.label(), glyph, theme::ICON_BUTTON, theme)
        }
        None => {
            let space = el()
                .key(key)
                .h(theme::ICON_BUTTON)
                .radius(theme::ICON_BUTTON_RADIUS)
                .border(1.0, theme.control_border)
                .label(item.label())
                .help(item.label());
            if bar == Bar::Vertical {
                space.grow(1.0)
            } else {
                space.w(theme::ICON_BUTTON)
            }
        }
    };
    button.fill(theme.hover)
}

fn drags(source: El, dragged: Dragged) -> El {
    source
        .drag_payload(dragged)
        .on_payload_drag_start(move |state: &mut AppState, _, tx: &mut Tx| {
            if let Some(customizing) = &mut state.toolbar_customize {
                customizing.dragging = Some((dragged, None));
                tx.animated();
            }
        })
        .on_payload_drag_end(|state: &mut AppState, _, tx: &mut Tx| {
            if let Some(customizing) = &mut state.toolbar_customize {
                customizing.dragging = None;
                customizing.preview = None;
                tx.animated();
            }
        })
}

/// Makes `target` take dragged buttons at the place `at` gives for the pointer and the button,
/// where `bar`'s row has room for them. A drag's first hover can come before the view is built
/// for it, so `at` must not rely on what was being dragged at build time.
fn takes_drops(
    target: El,
    bar: Bar,
    at: impl Fn(&PointerEvent, Dragged) -> Target + Copy + 'static,
) -> El {
    target
        .accepts_payload(ours)
        .on_payload_hover(move |state: &mut AppState, hover: &PayloadHover, tx| {
            let dragged = state
                .toolbar_customize
                .as_ref()
                .and_then(|customizing| customizing.dragging);
            let Some((dragged, _)) = dragged else {
                return;
            };
            let room = |point: &PointerEvent| {
                let to = at(point, dragged);
                Preview::new(fitting_layout(state, dragged, to, bar)?, dragged, to)
            };
            let drop = hover.point().as_ref().and_then(room);
            follow(state, hover, drop);
            tx.motion(theme::spatial_motion(
                state.reduced_motion(),
                theme::TAB_REORDER_MOTION,
            ));
        })
        .on_payload_drop_as(
            move |state: &mut AppState, &dragged: &Dragged, point, tx: &mut Tx| {
                let to = at(&point, dragged);
                if fitting_layout(state, dragged, to, bar).is_some() {
                    state.edit_toolbar(|toolbar| to.place(toolbar, dragged));
                }
                tx.animated();
            },
        )
}

/// Whether `payload` is a button this window is dragging. Each window tracks only its own drag,
/// so a button dragged in from another window is refused rather than placed unseen.
fn ours(state: &AppState, payload: &DragPayload) -> bool {
    payload.is::<Dragged>()
        && state
            .toolbar_customize
            .as_ref()
            .is_some_and(|customizing| customizing.dragging.is_some())
}

/// Tracks the pointer for the dragged button and the place a drop at it would take.
fn follow(state: &mut AppState, hover: &PayloadHover, preview: Option<Preview>) {
    let Some(customizing) = &mut state.toolbar_customize else {
        return;
    };
    let point = hover.point();
    customizing.preview = preview;
    if let (Some((_, pointer)), Some(point)) = (&mut customizing.dragging, point) {
        *pointer = Some([point.window_x, point.window_y]);
    }
}

/// Lets a dragged button follow the pointer over the whole window, `window` being its root.
pub(in crate::ui) fn track_drags(state: &AppState, window: El) -> El {
    if state.toolbar_customize.is_none() {
        return window;
    }
    window.accepts_payload(ours).on_payload_hover(
        |state: &mut AppState, hover: &PayloadHover, _| {
            follow(state, hover, None);
        },
    )
}

/// Whether the [`workbench`] stands in for the page, which then takes no tab drops.
pub(in crate::ui) fn covers_page(state: &AppState) -> bool {
    state.toolbar_customize.is_some() && state.browser.fullscreen_tab().is_none()
}

/// The page area while customizing: every button as a tile to drag onto the toolbar, and the
/// place to drop one to take it off. The dragged button follows the pointer in `overlays`.
pub(in crate::ui) fn workbench(state: &AppState, theme: &Theme, overlays: &mut Vec<El>) -> El {
    let customizing = state.toolbar_customize.as_ref();
    let dragging = customizing.and_then(|customizing| customizing.dragging);
    if let Some((dragged, Some([x, y]))) = dragging {
        overlays.push(ghost(theme, dragged.item, x, y));
    }
    let kit = theme.kit(theme.page);
    let actions = row()
        .gap(space::S2)
        .child(
            Button::new("Reset")
                .variant(ButtonVariant::Neutral)
                .on_press(|state: &mut AppState| state.reset_toolbar())
                .build(&kit),
        )
        .child(
            Button::new("Done")
                .variant(ButtonVariant::Submit)
                .on_press_tx(AppState::close_toolbar_customize)
                .build(&kit),
        );
    let heading = row()
        .w_full()
        .gap(space::S3)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::S1)
                .child(
                    text("Customize Toolbar")
                        .font(type_::TITLE)
                        .color(theme.text),
                )
                .child(
                    text("Drag a button onto the toolbar. Drag one back here to hide it.")
                        .font(type_::BODY)
                        .color(theme.text_muted)
                        .wrap(),
                ),
        )
        .child(actions);
    let mut groups = col()
        .key("toolbar-workbench-groups")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(space::S6)
        .scroll(ScrollSpec::default());
    for (name, items) in GROUPS {
        let mut tiles = row().w_full().flex_wrap().gap(space::S2);
        for &item in items {
            if state.horizontal_tabs() && item == ToolbarItem::SidebarToggle {
                continue;
            }
            tiles = tiles.child(tile(
                state,
                theme,
                item,
                dragging.map(|(dragged, _)| dragged),
            ));
        }
        groups = groups.child(
            col()
                .w_full()
                .gap(space::S2)
                .child(text(name).font(type_::LABEL).color(theme.text_muted))
                .child(tiles),
        );
    }
    let board = col()
        .key("toolbar-workbench")
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .padding(space::S6)
        .gap(space::S6)
        .fill(theme.page)
        .radius(state.page_radius())
        .child(heading)
        .child(groups);
    board
        .accepts_payload(ours)
        .on_payload_hover(|state: &mut AppState, hover: &PayloadHover, _| {
            follow(state, hover, None);
        })
        .on_payload_drop_as(|state: &mut AppState, &dragged: &Dragged, _, tx: &mut Tx| {
            state.edit_toolbar(|toolbar| toolbar.remove(dragged.item, dragged.from));
            tx.animated();
        })
}

/// A button on the workbench. One already on the toolbar dims, and still drags to move it. A
/// spacer never dims: a row takes as many as it has room for.
fn tile(state: &AppState, theme: &Theme, item: ToolbarItem, dragging: Option<Dragged>) -> El {
    let dragged = Dragged { item, from: None };
    let placed = item != ToolbarItem::Spacer && state.toolbar().contains(item);
    let mark = match glyph(item) {
        Some(glyph) => icon(glyph, theme::ICON).color(theme.icon),
        None => el()
            .size(theme::ICON * 1.75, theme::ICON * 0.75)
            .radius(theme::ICON_BUTTON_RADIUS / 2.0)
            .border(1.5, theme.icon),
    };
    let caption = match item {
        ToolbarItem::Extensions => "Extensions",
        ToolbarItem::Menu => "Menu",
        _ => item.label(),
    };
    let tile = col()
        .key(format!("toolbar-tile-{}", item.config_key()))
        .size(TILE_WIDTH, TILE_HEIGHT)
        .center()
        .gap(space::S2)
        .radius(theme::ICON_BUTTON_RADIUS * 1.5)
        .fill(theme.hover)
        .hover(theme.press)
        .border(1.0, theme.control_border)
        .label(item.label())
        .child(mark)
        .child(
            text(caption)
                .font(type_::LABEL)
                .color(theme.text)
                .single_line(),
        )
        .opacity(if dragging == Some(dragged) {
            0.35
        } else if placed {
            0.5
        } else {
            1.0
        });
    drags(
        if placed {
            tile.help("On the toolbar. Drag to move it.")
        } else {
            tile.help("Drag onto the toolbar")
        },
        dragged,
    )
}

/// The button under the pointer while it drags. It sticks to the pointer, never springs after it.
fn ghost(theme: &Theme, item: ToolbarItem, x: f32, y: f32) -> El {
    let size = theme::ICON_BUTTON;
    let ghost = el()
        .key("toolbar-drag-ghost")
        .absolute(x - size / 2.0, y - size / 2.0)
        .size(size, size)
        .center()
        .radius(theme::ICON_BUTTON_RADIUS)
        .fill(theme.settings_surface)
        .border(1.0, theme.control_border)
        .shadow(4.0, 12.0, theme.overlay_shadow)
        .instant_changes()
        .inert()
        .a11y_hidden();
    match glyph(item) {
        Some(glyph) => ghost.child(icon(glyph, theme::ICON).color(theme.icon)),
        None => ghost.w(size * 2.0),
    }
}

/// Whether a pin is drawn in the address bar or in the toolbar.
fn pin_visible(state: &AppState, address_bar: bool) -> impl Fn(&&PinnedExtension) -> bool {
    let horizontal = state.horizontal_tabs();
    let manage = state.extension_controls_allowed();
    move |pin| {
        (pin.address_bar && !horizontal) == address_bar
            && (manage || state.pinned_extension_target(&pin.id).is_some())
    }
}

/// The pins to draw in the address bar or in the toolbar, read once for everything that draws
/// them in a render.
fn visible_pins(state: &AppState, address_bar: bool) -> Vec<PinnedExtension> {
    if !state.extension_actions_allowed() {
        return Vec::new();
    }
    let visible = pin_visible(state, address_bar);
    state.app_setting(|settings| {
        let pins = settings.pinned_extensions.iter();
        pins.filter(visible).cloned().collect()
    })
}

/// How many pins the toolbar draws, for measuring it on every poll without copying them.
fn pin_count(state: &AppState) -> usize {
    if !state.extension_actions_allowed() {
        return 0;
    }
    let visible = pin_visible(state, false);
    state.app_setting(|settings| settings.pinned_extensions.iter().filter(visible).count())
}

pub(super) fn address_pins<'a>(
    state: &'a AppState,
    theme: &'a Theme,
) -> impl Iterator<Item = El> + 'a {
    visible_pins(state, true)
        .into_iter()
        .map(move |pin| pinned_extension_button(state, theme, &pin))
}

fn pinned_extension_button(state: &AppState, theme: &Theme, pin: &PinnedExtension) -> El {
    let live = state
        .pinned_extension_target(&pin.id)
        .map(|(_, button)| button);
    let key = pinned_extension_key(&pin.id);
    let inactive = state
        .browser
        .active_tab()
        .is_none_or(|tab| tab.is_internal());
    let image = if inactive {
        state.inactive_extension_icon(&pin.id)
    } else {
        live.as_ref()
            .and_then(|button| button.icon.as_ref())
            .or_else(|| state.pinned_extension_icon(&pin.id))
    };
    let glyph = match image {
        Some(icon) => el().size(theme::ICON, theme::ICON).pixels(icon),
        None => {
            crate::ui::components::identity::monogram(&pin.name, theme::ICON + space::S1, theme)
        }
    };
    let button =
        controls::icon_button_frame(&key, &pin.name, theme::ICON_BUTTON, theme).child(glyph);
    if inactive || state.extension_actions_loading() {
        return crate::ui::components::widgets::block_pointer(button.disabled(true)).opacity(0.65);
    }
    let id = pin.id.clone();
    let button = crate::ui::components::hover_highlight::attach(button)
        .on_press_tx(move |state: &mut AppState, tx| state.press_pinned_extension(&id, tx));
    if state.extension_popup_pin() == Some(&pin.id) {
        button.fill(theme.press).expanded(true)
    } else if live.is_some_and(|button| !button.enabled) {
        button.opacity(theme.disabled_opacity)
    } else {
        button
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;
    use elaris_ui::{Cx, Env, Runtime};

    #[test]
    fn balanced_row_width_includes_the_larger_end_twice() {
        use ToolbarItem::*;
        let row =
            RowSize::measure([Spacer, Spaces, Spacer, Settings, History, Bookmarks].into_iter());
        let minimum = 16.0 * theme::SPACE_DOT_SQUEEZED;
        let spacing = row.spacing(true, Some(18.0), minimum, Bar::Vertical);
        let (left, right) = row.balanced_ends(spacing.spacer, minimum).unwrap();
        let minimum_row = row.width(spacing, minimum, Bar::Vertical);
        assert_eq!(
            minimum_row,
            right.max(left) * 2.0 + minimum + 2.0 * theme::NAV_GAP
        );
        let dock = row.dock_width(
            Some(minimum_row),
            spacing,
            minimum,
            16.0 * theme::SPACE_CELL_MAX,
        );
        assert_eq!(dock, minimum);
        assert_eq!(row.dock_width(Some(0.0), spacing, minimum, 384.0), minimum);
        assert_eq!(row.dock_width(None, spacing, minimum, 384.0), 384.0);
    }

    #[test]
    fn toolbar_announces_current_bindings_and_drops_reload_when_loading() {
        let mut state = AppState::new(Some("example.org"));
        let tab = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(tab).unwrap().loading = false;
        let mut runtime = Runtime::new(
            state,
            |state: &AppState, _: &mut Cx<AppState>| {
                let theme = theme::for_settings(&state.settings, false);
                row().children(
                    [
                        ToolbarItem::NewTab,
                        ToolbarItem::SidebarToggle,
                        ToolbarItem::Reload,
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| {
                        button(
                            state,
                            &theme,
                            item,
                            (ToolbarArea::Start, index),
                            Bar::Vertical,
                            &[],
                            &mut Vec::new(),
                        )
                    }),
                )
            },
            (400.0, 80.0),
            Env::default(),
        );
        runtime.frame(0.0);
        let tree = runtime.accessibility_tree();
        for (key, command) in [
            ("toolbar-new-tab", Shortcut::NewTab),
            ("toggle-sidebar", Shortcut::ToggleSidebar),
            ("reload", Shortcut::Reload),
        ] {
            let (_, node) = tree
                .nodes
                .iter()
                .find(|(_, node)| node.author_id() == Some(key))
                .unwrap();
            assert_eq!(node.keyboard_shortcut().unwrap(), command.hint().unwrap());
        }
        runtime.update(|state, _| state.browser.tab_mut(tab).unwrap().loading = true);
        runtime.frame(0.1);
        let tree = runtime.accessibility_tree();
        let (_, stop) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("Stop loading"))
            .unwrap();
        assert_eq!(stop.keyboard_shortcut(), None);
    }
}
