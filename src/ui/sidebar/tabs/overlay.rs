// SPDX-License-Identifier: GPL-3.0-only

//! Floating drag visuals for tabs: the overlay layer that follows the pointer and settles into place.

use elaris_ui::tok::type_;
use elaris_ui::{Color, El, Spring, Transition, el, icon, row, text};

use super::icon::tab_icon;
use crate::app::AppState;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::icons;
use crate::ui::sidebar::drag::DragVisual;
use crate::ui::theme::{self, Theme};

pub(in crate::ui) fn drag_overlay(
    state: &AppState,
    theme: &Theme,
    overlays: &mut Vec<El>,
    reduced_motion: bool,
) {
    let active = state.browser.active_tab().map(Tab::id);
    // A full-width card can cover the entire highlighted header.
    let card_opacity = if state.tab_drag.drop_header().is_some() {
        0.35
    } else {
        1.0
    };
    let show_inline = {
        #[cfg(elaris_ui = "macos")]
        let show = !crate::platform::macos::drag_overlay::shown();
        #[cfg(not(elaris_ui = "macos"))]
        let show = true;
        show
    };
    let incoming = show_inline
        .then(|| {
            crate::app::cross_window_drag::incoming_visual(state.window_id, |appearance, visual| {
                floating_drag_preview(appearance, visual, theme, reduced_motion)
            })
        })
        .flatten();
    if let Some(incoming) = incoming {
        overlays.push(incoming);
    } else if show_inline
        && !crate::app::cross_window_drag::shows_elsewhere(state.window_id)
        && let Some(visual) = state.tab_drag.visual()
        && let Some(folder) = state
            .tab_drag
            .dragged_folder()
            .and_then(|folder| state.browser.folder(folder))
    {
        overlays.push(
            single_drag_visual(
                &folder.name,
                icon(
                    folder.icon.map_or(&icons::FOLDER, icons::folder_icon),
                    theme::ICON,
                )
                .color(theme.text_muted),
                false,
                visual,
                theme,
                reduced_motion,
                DragPresentation::Local {
                    settling: false,
                    selected: false,
                    badge_room: 0.0,
                },
            )
            .opacity(card_opacity),
        );
    } else if show_inline
        && !crate::app::cross_window_drag::shows_elsewhere(state.window_id)
        && let Some(visual) = state.tab_drag.visual()
        && let Some(tab) = state.browser.tab(visual.tab)
    {
        // The drag lists a split's panes in pane order, whichever of them was pressed.
        let members: Vec<&Tab> = state
            .tab_drag
            .card_members()
            .iter()
            .filter_map(|id| state.browser.tab(*id))
            .filter(|member| member.section() == visual.section)
            .collect();
        if state.tab_drag.is_incoming_settle(visual.tab) && members.len() < 2 {
            let icon_size = if visual.section == TabSection::Favourite {
                theme::FAVOURITE_ICON
            } else {
                theme::ICON
            };
            // Start with the floating card's colors, then settle to the active row's appearance.
            let active = visual.settling;
            overlays.push(single_drag_visual(
                tab.sidebar_title(),
                tab_icon(state, tab, active, icon_size, theme),
                active,
                visual,
                theme,
                reduced_motion,
                DragPresentation::Incoming,
            ));
        } else {
            let badge = drag_count(state, visual).map(|count| count_badge(count, visual, theme));
            overlays.push(
                tab_drag_visual(state, tab, &members, active, visual, theme, reduced_motion)
                    .children(badge)
                    .opacity(card_opacity),
            );
        }
    }
}

fn tab_drag_visual(
    state: &AppState,
    tab: &Tab,
    members: &[&Tab],
    active_tab: Option<TabId>,
    visual: DragVisual,
    theme: &Theme,
    reduced_motion: bool,
) -> El {
    let favourite = visual.section == TabSection::Favourite;
    let icon_size = if favourite {
        theme::FAVOURITE_ICON
    } else {
        theme::ICON
    };
    let badge_room = drag_count(state, visual)
        .filter(|_| badge_inside(visual))
        .map_or(0.0, |count| badge_width(count) + theme::ROW_GAP);
    if members.len() > 1 && active_tab.is_some() {
        let faces = members
            .iter()
            .map(|member| {
                let active = active_tab == Some(member.id());
                (
                    tab_icon(state, member, active, icon_size, theme),
                    member.sidebar_title(),
                    active,
                )
            })
            .collect();
        return split_drag_visual(
            faces,
            visual,
            theme,
            reduced_motion,
            SplitPresentation {
                observe: visual.settling && state.tab_drag.has_settle(),
                flat: state.tab_drag.is_selection_settle().then(|| {
                    let split = state.browser.displayed_split();
                    if split.is_some_and(|split| split.contains(tab.id())) {
                        theme.tab_active
                    } else {
                        theme.address_field
                    }
                }),
                badge_room,
            },
        );
    }
    let active = active_tab == Some(tab.id());
    single_drag_visual(
        tab.sidebar_title(),
        tab_icon(state, tab, active, icon_size, theme),
        active,
        visual,
        theme,
        reduced_motion,
        DragPresentation::Local {
            settling: state.tab_drag.has_settle(),
            selected: state.tab_drag.is_selection_settle(),
            badge_room,
        },
    )
}

const BADGE_HEIGHT: f32 = 18.0;
/// The narrowest card that keeps its title readable with the badge inside it.
const BADGE_INSIDE: f32 = 96.0;

/// How many tabs move with the card, once that is more than one and until it lands.
fn drag_count(state: &AppState, visual: DragVisual) -> Option<usize> {
    let count = state.tab_drag.selection().len();
    (count > 1 && !visual.settling).then_some(count)
}

fn badge_width(count: usize) -> f32 {
    BADGE_HEIGHT + 7.0 * count.to_string().len().saturating_sub(1) as f32
}

fn badge_inside(visual: DragVisual) -> bool {
    !visual.tile && visual.to_size[0] >= BADGE_INSIDE
}

/// How many tabs a dragged selection moves: at the end of its card, or on the corner of a card
/// too small to hold it.
fn count_badge(count: usize, visual: DragVisual, theme: &Theme) -> El {
    let width = badge_width(count);
    let [x, y] = visual.to;
    let [card_width, card_height] = visual.to_size;
    let (x, y) = if badge_inside(visual) {
        (
            x + card_width - width - theme::ROW_PADDING / 2.0,
            y + (card_height - BADGE_HEIGHT) / 2.0,
        )
    } else {
        (x + card_width - width + 4.0, y - 4.0)
    };
    row()
        .key("tab-drag-count")
        .absolute(x, y)
        .size(width, BADGE_HEIGHT)
        .center()
        .radius(BADGE_HEIGHT / 2.0)
        .fill(theme.icon)
        .instant_changes()
        .transition(Transition::none())
        .child(
            text(count.to_string())
                .font(type_::LABEL)
                .color(theme.page)
                .single_line(),
        )
}

pub(crate) fn floating_drag_preview(
    appearance: &crate::app::cross_window_drag::DragAppearance,
    visual: DragVisual,
    theme: &Theme,
    reduced_motion: bool,
) -> El {
    let size = if visual.section == TabSection::Favourite {
        theme::FAVOURITE_ICON
    } else {
        theme::ICON
    };
    let page_icon = || icon(&icons::PAGE, size).color(theme.text);
    let icon = |face: &crate::app::cross_window_drag::TabFace| {
        face.favicon.as_ref().map_or_else(page_icon, |favicon| {
            el().size(size, size).center().pixels(favicon)
        })
    };
    if appearance.faces.len() > 1 {
        return split_drag_visual(
            appearance
                .faces
                .iter()
                .map(|face| (icon(face), face.label.as_str(), false))
                .collect(),
            visual,
            theme,
            reduced_motion,
            SplitPresentation::default(),
        );
    }
    let face = appearance.faces.first();
    single_drag_visual(
        face.map_or("", |face| face.label.as_str()),
        face.map_or_else(page_icon, icon),
        false,
        visual,
        theme,
        reduced_motion,
        DragPresentation::External,
    )
}

#[derive(Default)]
struct SplitPresentation {
    /// Report when the card has landed.
    observe: bool,
    /// The fill of the row a dragged selection's card lands on. The card takes it and drops its
    /// shadow.
    flat: Option<Color>,
    badge_room: f32,
}

/// The joined card a split is dragged as: each face is a tab's icon, title and whether it is the
/// active tab, in pane order. A favourite split shows its icons alone, as its tile does.
fn split_drag_visual(
    faces: Vec<(El, &str, bool)>,
    visual: DragVisual,
    theme: &Theme,
    reduced_motion: bool,
    presentation: SplitPresentation,
) -> El {
    let SplitPresentation {
        observe,
        flat,
        badge_room,
    } = presentation;
    let tile = visual.tile;
    let mut group = row()
        .key("tab-drag-visual")
        .size(visual.to_size[0], visual.to_size[1])
        .gap(2.0)
        .pl(3.0)
        .pr(3.0 + badge_room)
        .center_y()
        .radius(if visual.horizontal {
            theme::HORIZONTAL_TAB_RADIUS
        } else if tile {
            theme::FAVOURITE_TILE_RADIUS
        } else {
            theme::ROW_RADIUS
        })
        .continuous_corners()
        .clip_soft(0.0)
        .fill(flat.unwrap_or(theme.tab_active));
    if flat.is_none() {
        group = group.shadow(
            theme::TAB_DRAG_SHADOW_Y,
            theme::TAB_DRAG_SHADOW_BLUR,
            theme.tab_active_shadow,
        );
    }
    for (index, (icon, label, active)) in faces.into_iter().enumerate() {
        let pane = row()
            .key(format!("tab-drag-pane-{index}"))
            .w(0.0)
            .h(visual.to_size[1] - 6.0)
            .grow(1.0)
            .center_y()
            .radius(if visual.horizontal {
                theme::HORIZONTAL_TAB_RADIUS
            } else if tile {
                theme::SPLIT_TILE_PANE_RADIUS
            } else {
                theme::ROW_RADIUS - 3.0
            })
            .fill(theme.address_field)
            .child(icon);
        group = group.child(if tile {
            pane.justify_center()
        } else {
            pane.px(theme::ROW_PADDING / 2.0).gap(theme::ROW_GAP).child(
                text(label)
                    .font(type_::BODY)
                    .color(if active { theme.text } else { theme.text_muted })
                    .single_line()
                    .truncate()
                    .shrink()
                    .min_w(0.0)
                    .grow(1.0),
            )
        });
    }
    let group = follow_pointer(
        group,
        visual,
        theme::spatial_motion(reduced_motion, theme::TAB_REORDER_MOTION),
    );
    el().key(format!("tab-drag-layer-{}", visual.tab.raw()))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .inert()
        .a11y_hidden()
        .child(observe_landing(
            group.absolute(visual.to[0], visual.to[1]),
            visual,
            observe,
        ))
}

enum DragPresentation {
    Local {
        settling: bool,
        selected: bool,
        badge_room: f32,
    },
    Incoming,
    External,
}

fn should_observe_landing(settling: bool, presentation: &DragPresentation) -> bool {
    settling
        && matches!(
            presentation,
            DragPresentation::Incoming | DragPresentation::Local { settling: true, .. }
        )
}

fn single_drag_visual(
    label: &str,
    icon: El,
    active: bool,
    visual: DragVisual,
    theme: &Theme,
    reduced_motion: bool,
    presentation: DragPresentation,
) -> El {
    let incoming = matches!(presentation, DragPresentation::Incoming);
    let badge_room = match presentation {
        DragPresentation::Local { badge_room, .. } => badge_room,
        _ => 0.0,
    };
    // Selected rows are filled, so a dragged selection's card lands filled and flat like them.
    let selected = matches!(presentation, DragPresentation::Local { selected: true, .. });
    // A cross-section or incoming settle has no destination until the target row lays out.
    // Don't observe its initial, stationary source pose: that would finish the settle before
    // `record_tab_rect` can retarget the card to the destination.
    let observe = should_observe_landing(visual.settling, &presentation);
    let tile = visual.tile;
    let title_visible = !tile;
    let title_width = if tile { 0.0 } else { 1.0 };
    let motion = theme::spatial_motion(reduced_motion, theme::TAB_REORDER_MOTION);
    let mut row = row()
        .key("tab-drag-visual")
        .size(visual.to_size[0], visual.to_size[1])
        .pl(if tile { 0.0 } else { theme::ROW_PADDING })
        .pr(if tile {
            0.0
        } else {
            theme::ROW_PADDING / 2.0 + badge_room
        })
        .gap(if tile { 0.0 } else { theme::ROW_GAP })
        .center_y()
        .radius(if visual.horizontal {
            theme::HORIZONTAL_TAB_RADIUS
        } else if tile {
            theme::FAVOURITE_TILE_RADIUS
        } else {
            theme::ROW_RADIUS
        })
        .continuous_corners()
        .clip_soft(0.0)
        .child(icon.key("drag-tab-icon").motion(motion))
        .child(
            text(label)
                .key("drag-tab-title")
                .font(type_::BODY)
                .color(if active { theme.text } else { theme.text_muted })
                .single_line()
                .truncate()
                .shrink()
                .min_w(0.0)
                .grow(title_width)
                .opacity(if title_visible { 1.0 } else { 0.0 })
                .opacity_motion(motion),
        );
    if tile {
        row = row.justify_center();
    }
    if active {
        row = row.fill(theme.tab_active);
    } else if tile {
        row = row.fill(theme.address_field);
    } else if selected || !visual.settling {
        row = row.fill(theme.tab_drag);
    }
    if !(incoming || selected) || !visual.settling {
        row = row.shadow(
            theme::TAB_DRAG_SHADOW_Y,
            theme::TAB_DRAG_SHADOW_BLUR,
            theme.tab_active_shadow,
        );
    }
    let row = follow_pointer(row, visual, motion).absolute(visual.to[0], visual.to[1]);
    el().key(format!("tab-drag-layer-{}", visual.tab.raw()))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .inert()
        .a11y_hidden()
        .child(observe_landing(row, visual, observe))
}

/// A dragged card sticks to the pointer, then springs into its slot once it lands.
fn follow_pointer(card: El, visual: DragVisual, motion: Spring) -> El {
    if visual.settling {
        card.motion(motion)
    } else {
        card.instant_changes()
    }
}

fn observe_landing(row: El, visual: DragVisual, observe: bool) -> El {
    if !observe {
        return row;
    }
    row.on_motion_settled_tx(
        u64::from(visual.settling),
        move |state: &mut AppState, _, tx| {
            if state.tab_drag.finish_settle(visual) {
                tx.instant();
            } else {
                tx.live_only();
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{DragPresentation, should_observe_landing};

    #[test]
    fn landing_observer_waits_until_the_destination_is_ready() {
        assert!(!should_observe_landing(
            false,
            &DragPresentation::Local {
                settling: true,
                selected: false,
                badge_room: 0.0
            }
        ));
        assert!(should_observe_landing(
            true,
            &DragPresentation::Local {
                settling: true,
                selected: false,
                badge_room: 0.0
            }
        ));
        assert!(!should_observe_landing(false, &DragPresentation::Incoming));
        assert!(should_observe_landing(true, &DragPresentation::Incoming));
        assert!(!should_observe_landing(true, &DragPresentation::External));
    }
}
