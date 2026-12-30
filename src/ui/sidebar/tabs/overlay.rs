// SPDX-License-Identifier: GPL-3.0-only

//! Floating drag visuals for tabs: the overlay layer that follows the pointer and settles into place.

use crate::ui::profiles::container_fade;
use elaris_core::appearance::AccentColor;
use elaris_ui::tok::type_;
use elaris_ui::{Color, El, Spring, Transition, el, icon, row, text};

use super::favicon_border;
use super::icon::tab_icon;
use crate::app::AppState;
use crate::browser::tab::FaviconColors;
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
        #[cfg(target_os = "linux")]
        let show = crate::app::cross_window_drag::wayland::show_inline(state);
        #[cfg(not(any(elaris_ui = "macos", target_os = "linux")))]
        let show = true;
        show
    };
    let show_local =
        show_inline && !crate::app::cross_window_drag::shows_elsewhere(state.window_id);
    #[cfg(target_os = "linux")]
    let show_local =
        show_local || crate::app::cross_window_drag::wayland::capturing(state.window_id);
    let incoming = show_inline
        .then(|| {
            crate::app::cross_window_drag::incoming_visual(state.window_id, |appearance, visual| {
                floating_drag_preview(appearance, visual, theme, reduced_motion)
            })
        })
        .flatten();
    if let Some(incoming) = incoming {
        overlays.push(incoming);
    } else if show_local
        && let Some(visual) = state.tab_drag.visual()
        && let Some(folder) = state
            .tab_drag
            .dragged_folder()
            .and_then(|folder| state.browser.folder(folder))
    {
        overlays.push(
            single_drag_visual(
                (
                    icon(
                        folder.icon.map_or(&icons::FOLDER, icons::folder_icon),
                        theme::ICON,
                    )
                    .color(theme.text_muted),
                    &folder.name,
                    false,
                    None,
                ),
                visual,
                theme,
                reduced_motion,
                DragPresentation::Local {
                    settling: false,
                    selected: false,
                    badge_room: 0.0,
                    border: None,
                },
            )
            .opacity(card_opacity),
        );
    } else if show_local
        && let Some(visual) = state.tab_drag.visual()
        && let Some(tab) = state.browser.tab(visual.tab)
    {
        #[cfg(target_os = "linux")]
        if crate::app::cross_window_drag::wayland::active(state.window_id)
            && let Some(image) = crate::app::cross_window_drag::wayland::snapshot()
        {
            overlays.push(captured_card(&image, visual, theme));
            return;
        }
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
                (
                    tab_icon(state, tab, active, icon_size, theme),
                    tab.sidebar_title(),
                    active,
                    state.tab_container(tab).map(|c| c.color),
                ),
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
                    state.tab_container(member).map(|c| c.color),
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
                border: members
                    .iter()
                    .find(|member| active_tab == Some(member.id()))
                    .and_then(|member| card_border(state, member, true, visual, theme)),
            },
        );
    }
    let active = active_tab == Some(tab.id());
    single_drag_visual(
        (
            tab_icon(state, tab, active, icon_size, theme),
            tab.sidebar_title(),
            active,
            state.tab_container(tab).map(|c| c.color),
        ),
        visual,
        theme,
        reduced_motion,
        DragPresentation::Local {
            settling: state.tab_drag.has_settle(),
            selected: state.tab_drag.is_selection_settle(),
            badge_room,
            border: card_border(state, tab, active, visual, theme),
        },
    )
}

/// The border the card of the `active` favourite carries over from its tile. A card that changes
/// shape as it lands has none, since the border would not take part in the change.
fn card_border(
    state: &AppState,
    tab: &Tab,
    active: bool,
    visual: DragVisual,
    theme: &Theme,
) -> Option<FaviconColors> {
    (active
        && visual.section == TabSection::Favourite
        && !visual.horizontal
        && !state.tab_drag.settles_across())
    .then(|| favicon_border::colors(tab, theme))
    .flatten()
}

/// `card` with that border.
fn bordered(card: El, border: Option<FaviconColors>, visual: DragVisual) -> El {
    card.children(border.map(|colors| {
        favicon_border::view("drag-favicon-border".to_owned(), colors, visual.to_size[0])
            .transition(Transition::none())
    }))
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
    #[cfg(target_os = "linux")]
    if let Some(image) = &appearance.snapshot {
        return captured_card(image, visual, theme);
    }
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
    let border = appearance
        .colors
        .filter(|_| visual.section == TabSection::Favourite && !visual.horizontal)
        .map(|colors| favicon_border::on_tile(colors, theme));
    if appearance.faces.len() > 1 {
        return split_drag_visual(
            appearance
                .faces
                .iter()
                .map(|face| (icon(face), face.label.as_str(), false, face.color))
                .collect(),
            visual,
            theme,
            reduced_motion,
            SplitPresentation {
                border,
                ..Default::default()
            },
        );
    }
    let face = appearance.faces.first();
    single_drag_visual(
        (
            face.map_or_else(page_icon, icon),
            face.map_or("", |face| face.label.as_str()),
            false,
            face.and_then(|f| f.color),
        ),
        visual,
        theme,
        reduced_motion,
        DragPresentation::External { border },
    )
}

#[cfg(target_os = "linux")]
fn captured_card(image: &elaris_ui::Pixels, visual: DragVisual, theme: &Theme) -> El {
    el().key(format!("tab-drag-layer-{}", visual.tab.raw()))
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .inert()
        .a11y_hidden()
        .child(
            el().key("tab-drag-visual")
                .absolute(visual.to[0], visual.to[1])
                .size(visual.to_size[0], visual.to_size[1])
                .fill(theme.carried(theme.tab_drag))
                .radius(if visual.horizontal {
                    theme::HORIZONTAL_TAB_RADIUS
                } else if visual.tile {
                    theme::FAVOURITE_TILE_RADIUS
                } else {
                    theme::ROW_RADIUS
                })
                .continuous_corners()
                .shadow(
                    theme::TAB_DRAG_SHADOW_Y,
                    theme::TAB_DRAG_SHADOW_BLUR,
                    theme.tab_active_shadow,
                )
                .pixels(image)
                .transition(Transition::none())
                .instant_changes(),
        )
        .transition(Transition::none())
}

#[derive(Default)]
struct SplitPresentation {
    /// Report when the card has landed.
    observe: bool,
    /// The fill of the row a dragged selection's card lands on. The card takes it and drops its
    /// shadow.
    flat: Option<Color>,
    badge_room: f32,
    border: Option<FaviconColors>,
}

type Face<'a> = (El, &'a str, bool, Option<AccentColor>);

/// The joined card a split is dragged as: each face is a tab's icon, title and whether it is the
/// active tab, in pane order. A favourite split shows its icons alone, as its tile does.
fn split_drag_visual(
    faces: Vec<Face<'_>>,
    visual: DragVisual,
    theme: &Theme,
    reduced_motion: bool,
    presentation: SplitPresentation,
) -> El {
    let SplitPresentation {
        observe,
        flat,
        badge_room,
        border,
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
        .fill(flat.unwrap_or_else(|| {
            if visual.settling {
                theme.tab_active
            } else {
                theme.carried(theme.tab_active)
            }
        }));
    if flat.is_none() {
        group = group.shadow(
            theme::TAB_DRAG_SHADOW_Y,
            theme::TAB_DRAG_SHADOW_BLUR,
            theme.tab_active_shadow,
        );
    }
    for (index, (icon, label, active, color)) in faces.into_iter().enumerate() {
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
        let pane = container_fade(pane, color, tile, theme);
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
        bordered(group, border, visual),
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
        border: Option<FaviconColors>,
    },
    Incoming,
    External {
        border: Option<FaviconColors>,
    },
}

fn should_observe_landing(settling: bool, presentation: &DragPresentation) -> bool {
    settling
        && matches!(
            presentation,
            DragPresentation::Incoming | DragPresentation::Local { settling: true, .. }
        )
}

fn single_drag_visual(
    (icon, label, active, color): Face<'_>,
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
    let border = match presentation {
        DragPresentation::Local { border, .. } | DragPresentation::External { border } => border,
        DragPresentation::Incoming => None,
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
    let resting = if active {
        Some(theme.tab_active)
    } else if tile {
        Some(theme.address_field)
    } else {
        (selected || !visual.settling).then_some(theme.tab_drag)
    };
    if let Some(resting) = resting {
        row = row.fill(if visual.settling {
            resting
        } else {
            theme.carried(resting)
        });
    }
    if !(incoming || selected) || !visual.settling {
        row = row.shadow(
            theme::TAB_DRAG_SHADOW_Y,
            theme::TAB_DRAG_SHADOW_BLUR,
            theme.tab_active_shadow,
        );
    }
    let row = container_fade(row, color, tile, theme);
    let row = follow_pointer(bordered(row, border, visual), visual, motion)
        .absolute(visual.to[0], visual.to[1]);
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
                badge_room: 0.0,
                border: None,
            }
        ));
        assert!(should_observe_landing(
            true,
            &DragPresentation::Local {
                settling: true,
                selected: false,
                badge_room: 0.0,
                border: None,
            }
        ));
        assert!(!should_observe_landing(false, &DragPresentation::Incoming));
        assert!(should_observe_landing(true, &DragPresentation::Incoming));
        assert!(!should_observe_landing(
            true,
            &DragPresentation::External { border: None }
        ));
    }
}
