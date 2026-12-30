// SPDX-License-Identifier: GPL-3.0-only

//! The tabs of the strip: its sections, the dividers between them, and each tab.

use super::columns::REGULAR;
use super::folders::{self, Entry, Strip, chip, folder_slot, holder};
use super::key;
use super::overflow::Tracker;
use super::widths::{CAPSULE_GAP, CAPSULE_INSET, Joined, Widths, unit_width};
use crate::app::AppState;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::components::controls::{current_row_title, row_button_titled};
use crate::ui::components::hover_highlight;
use crate::ui::components::rule::HAIRLINE;
use crate::ui::components::surface;
use crate::ui::sidebar::drag::{PreviewItem, RowKind};
use crate::ui::sidebar::hover;
use crate::ui::sidebar::tabs::{
    Speaker, activate_pressed, clear_at_once, close_pressed, dim_if_asleep, drop_boxes, end_button,
    favourite_split_fill, hint_if_asleep, line_key, measure_slot, open_tab_menu, outgoing_slot,
    slot_shows_box, spoken_label, tab_drag_handler, tab_icon, tile_fill, with_audio,
};
use crate::ui::split_tabs::{self, SplitItem, Unit, units};
use crate::ui::tab_name;
use crate::ui::theme::{self, Theme};
use elaris_ui::{El, Spring, Tx, el, row};

/// The hairline before `section`, which sets it apart from the one before, as in the sidebar.
pub(super) fn divider(section: TabSection, theme: &Theme) -> El {
    el().key(match section {
        TabSection::Favourite => "horizontal-divider-favourites",
        TabSection::Pinned => "horizontal-divider-pinned",
        TabSection::Regular => "horizontal-divider-regular",
    })
    .w(HAIRLINE)
    .h(theme::HORIZONTAL_DIVIDER_HEIGHT)
    .mr(theme::HORIZONTAL_DIVIDER_SPACE - HAIRLINE)
    .fill(theme.overlay_border)
    .a11y_hidden()
}

pub(super) struct SectionLayout {
    pub(super) pinned_shows: bool,
    pub(super) favourite_overlap: f32,
}

/// The regular tabs lay out from `strip`, with their folders.
pub(super) fn section_view(
    state: &AppState,
    entry: &(TabSection, Vec<PreviewItem>),
    layout: &SectionLayout,
    strip: &Strip,
    widths: &Widths,
    tracker: &mut Tracker,
    theme: &Theme,
) -> El {
    let (section, items) = entry;
    let section = *section;
    let pinned_shows = layout.pinned_shows;
    let roomless = section == TabSection::Pinned && strip.only_holds_press();
    let mut group = row()
        .key(match section {
            TabSection::Favourite => "horizontal-favourites",
            TabSection::Pinned => "horizontal-pinned",
            TabSection::Regular => REGULAR,
        })
        .h(theme::HORIZONTAL_TAB_HEIGHT)
        .min_w(if roomless {
            0.0
        } else {
            theme::HORIZONTAL_EMPTY_SECTION
        })
        .pr(if section == TabSection::Regular || roomless {
            0.0
        } else {
            theme::TAB_GAP
        })
        .gap(theme::TAB_GAP)
        .on_layout_tx(move |state: &mut AppState, mut rect, tx| {
            // Without room it still takes the tabs back, at the edge they left.
            if roomless {
                rect[2] = theme::HORIZONTAL_EMPTY_SECTION;
            }
            state.tab_drag.set_section_rect(section, rect);
            // The Pinned section leaves the strip with its last tab, or while a drag holds them
            // all elsewhere; Regular then lays out again.
            if section == TabSection::Regular && !pinned_shows {
                state.tab_drag.forget_section_rect(TabSection::Pinned);
            }
            tx.live_only();
        });

    let motion = theme::spatial_motion(state.reduced_motion(), theme::TAB_REORDER_MOTION);
    if section == TabSection::Regular
        && let Some(columns) = tracker.columns(&mut group)
    {
        return columns.mount(group, theme, motion);
    }
    if items.is_empty() && strip.lines.is_empty() && !roomless && state.tab_drag.has_preview() {
        group = group.child(
            el().size(theme::HORIZONTAL_EMPTY_SECTION / 2.0, theme::CLOSE_BUTTON)
                .radius(theme::HORIZONTAL_TAB_RADIUS)
                .fill(theme.hover)
                .a11y_hidden(),
        );
    }
    if section != TabSection::Favourite {
        group = group
            .children(landing_boxes(
                state,
                section,
                folders::spans(state, strip, &widths.tabs),
                theme,
            ))
            .children(strip.outgoing.map(|tab| {
                let kind = RowKind::Item(PreviewItem::SourceSlot(tab));
                el().key(line_key(state, section, kind, None, "strip-"))
                    .absolute(0.0, 0.0)
                    .child(outgoing_slot(state, tab, section))
            }));
        return group
            .children((0..strip.lines.len()).filter_map(|index| {
                line_view(state, strip, index, widths, tracker, theme, motion)
            }));
    }
    let units = units(state, section, items);
    let mut x = 0.0;
    if layout.favourite_overlap > 0.0
        && !items.is_empty()
        && state.tab_drag.has_preview()
        && state.browser.section_tabs(section).next().is_none()
    {
        x = layout.favourite_overlap;
        group = group.ml(-x).pl(x);
    }
    let mut spans = Vec::new();
    for unit in &units {
        let width = unit_width(state, section, unit, &widths.tabs);
        if let Unit::Item(item) = unit {
            spans.push((*item, [x, width]));
        }
        x += width + theme::TAB_GAP;
    }
    group = group
        .children(landing_boxes(state, section, spans, theme))
        .children(
            state
                .tab_drag
                .gathered_away(section)
                .map(|tab| outgoing_slot(state, tab, section)),
        );
    for (index, unit) in units.iter().enumerate() {
        let width = unit_width(state, section, unit, &widths.tabs);
        let element = match unit {
            Unit::Split(item) => split_view(state, section, item, widths, tracker, theme),
            Unit::Item(item) => item_view(state, section, *item, width, tracker, theme),
        };
        let Some(element) = element else {
            continue;
        };
        group = group.child(
            element
                .size(width, theme::HORIZONTAL_TAB_HEIGHT)
                .position_in_set(index + 1, units.len())
                .motion(motion)
                .animate_layout(),
        );
    }
    group
}

pub(super) fn line_view(
    state: &AppState,
    strip: &Strip,
    index: usize,
    widths: &Widths,
    tracker: &mut Tracker,
    theme: &Theme,
    motion: Spring,
) -> Option<El> {
    let section = strip.section;
    let dragged_folder = state.tab_drag.dragged_folder();
    let line = &strip.lines[index];
    let element = match line.entry {
        Entry::Chip(folder) => state
            .browser
            .folder(folder)
            .map(|folder| tracker.chip(folder.id, chip(state, folder, theme))),
        Entry::Unit(at) => {
            let unit = &strip.units[at];
            let width = unit_width(state, section, unit, &widths.tabs);
            let size = |element: El| element.size(width, theme::HORIZONTAL_TAB_HEIGHT);
            match (unit, dragged_folder) {
                (Unit::Item(PreviewItem::SourceSlot(_)), Some(folder)) => {
                    Some(folder_slot(state, folder, false, theme))
                }
                (Unit::Item(PreviewItem::DropSlot(_, true)), Some(folder)) => {
                    Some(folder_slot(state, folder, true, theme))
                }
                (Unit::Split(item), _) => {
                    split_view(state, section, item, widths, tracker, theme).map(size)
                }
                (Unit::Item(item), _) => {
                    item_view(state, section, *item, width, tracker, theme).map(size)
                }
            }
        }
    }?;
    let element = element.position_in_set(index + 1, strip.lines.len());
    Some(
        holder(state, strip, index, element, theme)
            .motion(motion)
            .animate_layout(),
    )
}

/// The boxes a dragged selection lands in, from where each of the section's items starts and how
/// wide it is.
fn landing_boxes(
    state: &AppState,
    section: TabSection,
    spans: Vec<(PreviewItem, [f32; 2])>,
    theme: &Theme,
) -> impl Iterator<Item = El> {
    let rects = spans
        .into_iter()
        .filter(|(item, _)| matches!(item, PreviewItem::DropSlot(..) | PreviewItem::PeerSlot(_)))
        .map(|(_, [x, width])| [x, 0.0, width, theme::HORIZONTAL_TAB_HEIGHT]);
    drop_boxes(
        state,
        section,
        rects,
        theme::HORIZONTAL_TAB_RADIUS,
        theme::HORIZONTAL_BOX_OPACITY,
        theme,
    )
}

fn item_view(
    state: &AppState,
    section: TabSection,
    item: PreviewItem,
    width: f32,
    tracker: &mut Tracker,
    theme: &Theme,
) -> Option<El> {
    let mut element = match item {
        PreviewItem::Tab(id) => tab_view(state, state.browser.tab(id)?, width, theme),
        PreviewItem::PeerSlot(id) => clear_at_once(state, el().key(key(id)).a11y_hidden()),
        PreviewItem::SourceSlot(id) => held_slot(state, el().key(key(id)), id),
        PreviewItem::DropSlot(id, same_section) => {
            let slot = el()
                .key(if same_section {
                    key(id)
                } else {
                    format!("{}-drop", key(id))
                })
                .radius(theme::HORIZONTAL_TAB_RADIUS)
                .fill(theme.tab_drop_indicator)
                .opacity(if slot_shows_box(state) {
                    theme::HORIZONTAL_BOX_OPACITY
                } else {
                    0.0
                });
            let slot = measure_slot(state, slot, section);
            clear_at_once(
                state,
                if same_section {
                    held_slot(state, slot, id)
                } else {
                    slot
                },
            )
        }
    };
    if !matches!(item, PreviewItem::DropSlot(_, false)) {
        tracker.tab(&mut element);
    }
    Some(element)
}

/// The slot of the dragged tab, which keeps holding the press. A dragged split's slot stays under
/// its group's key, so the press keeps its path when the split stops being drawn as one item.
fn held_slot(state: &AppState, slot: El, id: TabId) -> El {
    let members = state.tab_drag.members(id);
    let group = (members.len() > 1).then(|| split_tabs::group_key(members[0]));
    let slot = tab_drag_handler(slot.w_full().h_full(), id, move |_| members.clone());
    match group {
        Some(key) => row().key(key).child(slot),
        None => slot,
    }
}

/// A split joined into one item: a capsule of icons or a row of segments.
fn split_view(
    state: &AppState,
    section: TabSection,
    item: &SplitItem,
    widths: &Widths,
    tracker: &mut Tracker,
    theme: &Theme,
) -> Option<El> {
    let panes = item.panes.clone();
    let record = move |state: &mut AppState, rect, tx: &mut Tx| {
        if state.tab_drag.record_group_rect(section, &panes, rect) {
            tx.animated();
            tx.motion(theme::TAB_REORDER_MOTION);
            tx.wake_after(std::time::Duration::ZERO);
        } else {
            tx.live_only();
        }
    };
    let joined = &widths.joined;
    let layout = joined.get(&item.panes[0]).copied()?;
    let capsule = matches!(layout, Joined::Capsule);
    let inset = if capsule {
        CAPSULE_INSET
    } else {
        theme::SPLIT_INSET
    };
    let group = row()
        .key(item.key())
        .h(theme::HORIZONTAL_TAB_HEIGHT)
        .px(inset)
        .gap(if capsule {
            CAPSULE_GAP
        } else {
            theme::SPLIT_PANE_GAP
        })
        .center_y()
        .radius(theme::HORIZONTAL_TAB_RADIUS)
        .continuous_corners()
        .on_layout_tx(record);
    let mut group = if item.shown {
        active_tab(state.connected_tabs(), group, theme)
    } else {
        surface::split_tab(group, false, theme)
    };
    if section == TabSection::Favourite && !item.shown {
        group = group.fill(favourite_split_fill(state, &item.panes, theme));
    }
    if item.panes.iter().all(|id| state.tab_drag.is_hidden(*id)) {
        group = group.layer_opacity(0.);
    }
    let reorder = theme::spatial_motion(state.reduced_motion(), theme::TAB_REORDER_MOTION);
    let lit = |id: TabId| id == item.focus || hover_highlight::hovered(state, &key(id));
    let mut previous = None;
    for id in item.panes.iter().copied() {
        let Some(tab) = state.browser.tab(id) else {
            continue;
        };
        let active = state.browser.active_tab().is_some_and(|tab| tab.id() == id);
        let folded = match joined.get(&id) {
            Some(Joined::Segment { folded }) => *folded,
            _ => true,
        };
        let selected = !active && state.tab_selected(id);
        let filled = !item.shown || !state.connected_tabs() || selected;
        let color = theme.tab_text(active, filled);
        let width = widths
            .tabs
            .get(&id)
            .copied()
            .unwrap_or(theme::HORIZONTAL_COMPACT_TAB);
        let bare = capsule || (!folded && icon_only(tab, width));
        let mut pane = if bare {
            el().key(key(id))
                .center()
                .child(split_tabs::badged_icon(
                    state,
                    tab,
                    active,
                    theme::ICON,
                    theme,
                ))
                .hover_group()
                .children(split_tabs::folded_close(state, tab, theme))
        } else {
            let icon = if folded {
                split_tabs::badged_icon(state, tab, active, theme::ICON, theme)
            } else {
                tab_icon(state, tab, active, theme::ICON, theme)
            };
            let title = if tab_name::renaming(state, id) {
                tab_name::field(state, id, theme)
            } else {
                current_row_title(tab.label(), active, color)
            };
            let title = title
                .opacity(if folded { 0.0 } else { 1.0 })
                .opacity_motion(theme::spatial_motion(
                    state.reduced_motion(),
                    theme::TAB_PRESENCE_MOTION,
                ));
            let end = if folded {
                split_tabs::folded_close(state, tab, theme)
            } else if width >= theme::HORIZONTAL_TAB_MIN {
                tab_end(state, tab, section, active, theme)
            } else {
                None
            };
            row_button_titled(
                &key(id),
                if state.tab_drag.is_hidden(id) {
                    icon.inert()
                } else {
                    with_audio(icon, Speaker::of(tab), id, active, theme)
                },
                tab.label(),
                title,
                theme,
            )
            .hover_group()
            .children(end)
        };
        pane = pane
            .h(theme::HORIZONTAL_TAB_HEIGHT - 2.0 * inset)
            .radius(theme::HORIZONTAL_TAB_RADIUS - inset)
            .continuous_corners()
            .min_w(0.0)
            .motion(reorder)
            .animate_layout();
        pane = if !capsule {
            pane.w(width).min_w(width).grow(0.0)
        } else {
            pane.w(0.0).grow(1.0)
        };
        if selected {
            pane = pane.fill(theme.tab_drag);
        } else if item.shown && id == item.focus {
            pane = pane.fill(theme.address_field);
        }
        if let Some(previous) = previous {
            pane = pane.child(split_tabs::separator(
                state,
                !lit(previous) && !lit(id),
                5.0,
                theme,
            ));
        }
        previous = Some(id);
        pane = crate::ui::profiles::container_fade(
            pane,
            state.tab_container(tab).map(|c| c.color),
            bare && section != TabSection::Regular,
            theme,
        );
        tracker.tab(&mut pane);
        group = group.child(tab_actions(
            dim_if_asleep(pane, tab),
            state,
            tab,
            active,
            bare || folded,
            item.panes.clone(),
        ));
    }
    Some(group)
}

fn active_tab(connected: bool, tile: El, theme: &Theme) -> El {
    if !connected {
        return surface::current_tab(tile, theme);
    }
    let radius = theme::ICON_BUTTON_RADIUS;
    let base = (theme::HORIZONTAL_STRIP_HEIGHT - theme::HORIZONTAL_TAB_HEIGHT) / 2.0;
    let fill = theme.opaque_tab();
    let corner = |glyph, left, right| {
        elaris_ui::icon(glyph, 2.0 * radius)
            .color(fill)
            .pin(left, None, right, Some(-base))
            .inert()
            .a11y_hidden()
    };
    tile.corners([radius, radius, 0.0, 0.0])
        .fill(fill)
        .hover(fill)
        .press(fill)
        .press_scale(1.0)
        .child(
            el().key("connected-tab-base")
                .pin(Some(0.0), None, Some(0.0), Some(-base))
                .h(base)
                .fill(fill)
                .inert()
                .a11y_hidden(),
        )
        .child(corner(
            &crate::ui::icons::TAB_CORNER_LEFT,
            Some(-radius),
            None,
        ))
        .child(corner(
            &crate::ui::icons::TAB_CORNER_RIGHT,
            None,
            Some(-radius),
        ))
}

fn tab_end(
    state: &AppState,
    tab: &Tab,
    section: TabSection,
    active: bool,
    theme: &Theme,
) -> Option<El> {
    let end = end_button(state, tab, section, active, theme);
    if state.tab_drag.is_hidden(tab.id()) {
        end.map(El::inert)
    } else {
        end
    }
}

pub(in crate::ui) fn icon_only(tab: &Tab, width: f32) -> bool {
    let audio = if tab.playing_audio || tab.muted {
        theme::AUDIO_GAP + theme::AUDIO_BUTTON
    } else {
        0.0
    };
    width < 2.0 * theme::HORIZONTAL_COMPACT_TAB + audio
}

fn tab_view(state: &AppState, tab: &Tab, width: f32, theme: &Theme) -> El {
    let id = tab.id();
    let active = state.browser.active_tab().is_some_and(|tab| tab.id() == id);
    let section = tab.section();
    let label = tab.label();
    let selected = !active && state.tab_selected(id);
    let mut tile = if !icon_only(tab, width) {
        let icon = tab_icon(state, tab, active, theme::ICON, theme);
        let color = theme.tab_text(active, selected || section == TabSection::Favourite);
        let title = if tab_name::renaming(state, id) {
            tab_name::field(state, id, theme)
        } else {
            current_row_title(label, active, color)
        };
        row_button_titled(
            &key(id),
            if state.tab_drag.is_hidden(id) {
                icon.inert()
            } else {
                with_audio(icon, Speaker::of(tab), id, active, theme)
            },
            label,
            title,
            theme,
        )
        .hover_group()
        .children(if width >= theme::HORIZONTAL_TAB_MIN {
            tab_end(state, tab, section, active, theme)
        } else {
            split_tabs::folded_close(state, tab, theme)
        })
    } else {
        el().key(key(id))
            .center()
            .radius(theme::HORIZONTAL_TAB_RADIUS)
            .continuous_corners()
            .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
            .child(split_tabs::badged_icon(
                state,
                tab,
                active,
                theme::ICON,
                theme,
            ))
            .hover_group()
            .children(split_tabs::folded_close(state, tab, theme))
    };
    tile = dim_if_asleep(
        tile.radius(theme::HORIZONTAL_TAB_RADIUS)
            .continuous_corners()
            .hover(theme.hover)
            .press(theme.press)
            .press_scale(theme::PRESS_SCALE),
        tab,
    );
    if active {
        tile = active_tab(state.connected_tabs(), tile, theme);
    } else if selected {
        tile = tile.fill(theme.tab_drag);
    } else if section == TabSection::Favourite {
        tile = tile.fill(tile_fill(tab.asleep, theme));
    }
    if split_tabs::scattered(state, id) {
        tile = tile.child(
            row()
                .pin(
                    Some(0.0),
                    None,
                    Some(0.0),
                    Some(theme::SPLIT_MARKER_THICKNESS),
                )
                .justify_center()
                .inert()
                .a11y_hidden()
                .child(
                    el().key(format!("split-tab-marker-{}", id.raw()))
                        .size(theme::ICON, theme::SPLIT_MARKER_THICKNESS)
                        .radius(theme::SPLIT_MARKER_THICKNESS / 2.0)
                        .fill(if active {
                            theme.accent
                        } else {
                            theme.text_muted
                        }),
                ),
        );
    }
    let bare = icon_only(tab, width);
    tile = crate::ui::profiles::container_fade(
        tile,
        state.tab_container(tab).map(|c| c.color),
        bare && section != TabSection::Regular,
        theme,
    );
    tab_actions(tile, state, tab, active, bare, vec![id])
}

/// What every tab in the strip answers to: its label and role, presses, its place for drops,
/// dragging `members` with it, and the hover preview or, asleep, a tooltip. A `bare` tab shows no
/// title.
fn tab_actions(
    tile: El,
    state: &AppState,
    tab: &Tab,
    active: bool,
    bare: bool,
    members: Vec<TabId>,
) -> El {
    let id = tab.id();
    let section = tab.section();
    let owner = state.tab_container(tab);
    let mut tile = tile;
    if state.tab_drag.is_hidden(id) {
        tile = tile.layer_opacity(0.);
    }
    let renaming = tab_name::renaming(state, id);
    let mut tile = tile
        .label(spoken_label(state, tab))
        .role("tab")
        .checked(active)
        .focusable(true);
    let show_hint = tab.asleep && !active && tab_name::allows_tooltip(state, id);
    tile = hint_if_asleep(
        tile,
        tab.asleep,
        show_hint,
        (bare || owner.is_some()).then_some(&spoken_label(state, tab)),
    );
    if !renaming {
        tile = tile.on_press_tx(move |state: &mut AppState, tx| {
            activate_pressed(state, id, tx);
        });
    }
    let tile = tile
        .on_middle_press(move |state: &mut AppState, tx| {
            close_pressed(state, id, tx);
        })
        .on_secondary_press(move |state: &mut AppState, press, tx| {
            open_tab_menu(state, id, press, &key(id), tx);
        })
        .on_layout_tx(move |state: &mut AppState, rect, tx| {
            let settled = state.tab_drag.record_tab_rect(section, id, rect);
            if settled {
                tx.animated();
                tx.motion(theme::TAB_REORDER_MOTION);
                tx.wake_after(std::time::Duration::ZERO);
            } else {
                tx.live_only();
            }
        });
    let tile = if renaming {
        tile
    } else {
        tab_drag_handler(tile, id, move |_| members.clone())
    };
    hover::attach(tile, id)
}
