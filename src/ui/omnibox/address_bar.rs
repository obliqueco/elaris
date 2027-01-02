// SPDX-License-Identifier: GPL-3.0-only

//! The compact toolbar expands around the shared editor. Other toolbars edit in place.

use super::editor::{editor, leading};
use super::results::{DROPDOWN_RADIUS, results};
use crate::app::{self, AppState};
use crate::omnibox::Suggestion;
use crate::ui::components::controls::CommandHint;
use crate::ui::theme::{self, Theme};
use crate::ui::{bookmarks, loading_bar, permission_prompt, sidebar, translate, viewport};
use elaris_core::settings::ToolbarItem;
use elaris_ui::tok::type_;
use elaris_ui::{Cx, El, Spring, Transition, col, el, row, text};

/// Whether the toolbar field is currently the omnibox editor.
pub(crate) fn editing(state: &AppState) -> bool {
    state.inline_omnibox()
        && state.omnibox.open
        && state.browser.peek.is_none()
        && state.tab_switcher.is_none()
}

/// A popover whose button leaves with it hands focus back to the page.
pub(in crate::ui) fn crowded_out(state: &AppState) -> bool {
    state.compact_tabs()
        && elaris_ui::memo::layout_size("toolbar-address-bar")
            .is_some_and(|[width, _]| launcher_minimum(state, width).is_none())
}

const FIELD_GAP: f32 = theme::TOOLBAR_EDIT_PADDING + theme::ICON + theme::ROW_GAP
    - theme::HORIZONTAL_FIELD_INSET
    - theme::CLOSE_BUTTON;

/// The narrowest field with room for site controls, a readable piece of the URL and the star.
const STAR_FIELD_MIN: f32 =
    2.0 * (theme::HORIZONTAL_FIELD_INSET + theme::CLOSE_BUTTON) + FIELD_GAP + theme::ICON_BUTTON;

/// None when the address field must drop actions to keep the URL readable.
fn launcher_minimum(state: &AppState, width: f32) -> Option<f32> {
    if !width.is_finite() {
        return Some(0.0);
    }
    if width < theme::TOOLBAR_ADDRESS_MIN {
        return None;
    }
    let Some(tab) = state.browser.active_tab() else {
        return Some(0.0);
    };
    let mut actions = permission_prompt::address_activity(tab).count() as f32 * theme::ICON;
    if !tab.is_internal() && !tab.reading() {
        if translate::offered(tab) {
            actions += theme::ICON_BUTTON;
        }
        if let Some(width) = sidebar::header::zoom_indicator_width(state) {
            actions += width + theme::NAV_GAP;
        }
    }
    (width >= STAR_FIELD_MIN + actions)
        .then_some(theme::ICON_BUTTON + theme::CLOSE_BUTTON + actions)
}

/// One stationary slot holds the backing and both sets of controls. Only the backing
/// changes width. The slot clips the two layers as they crossfade and retract.
pub(in crate::ui) fn compact_bar(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    reduced: bool,
    overlays: &mut Vec<El>,
) -> El {
    use crate::ui::components::anchored_panel::AnchoredPanel;
    use crate::ui::components::frosted::Frosted;
    let expanded = super::compact_editor(state);
    let floating = viewport::floating_toolbar(state);
    let motion = theme::spatial_motion(reduced, theme::COMPACT_OMNIBOX_MOTION);
    let increased_contrast = cx.system_increased_contrast();
    let blurred =
        cfg!(target_os = "macos") && !increased_contrast && !cx.system_reduced_transparency();
    let height = if viewport::toolbar_shrunk(state) {
        theme::COMPACT_PILL_HEIGHT
    } else {
        theme::COMPACT_FIELD_HEIGHT
    };
    let top = viewport::top_inset(state) + (theme::COMPACT_TOOLBAR_HEIGHT - height) / 2.0;
    let width = if expanded {
        theme::COMPACT_OMNIBOX_WIDTH
    } else {
        viewport::field_width(state)
    };
    let key = "compact-toolbar-surface";
    let (surface, controls) = if expanded {
        let anchor = AnchoredPanel::at_top(state, cx, key, true, top).with_radius(DROPDOWN_RADIUS);
        let surface = anchor.raised_surface(theme).padding(0.0);
        let panel = col()
            .key("omnibox-panel")
            .no_window_drag()
            .padding(theme::OMNIBOX_PADDING);
        let controls = super::panel::editor_panel(state, cx, theme, &anchor, panel);
        (surface, controls)
    } else {
        let radius = if viewport::toolbar_shrunk(state) {
            height / 2.0
        } else {
            state.chrome_radius()
        };
        let page_background = state
            .browser
            .active_tab()
            .filter(|tab| !tab.is_internal())
            .map(|tab| tab.surface.toolbar_background(theme.web_page()));
        let page_theme = page_background.map(|background| theme::toolbar_theme(state, background));
        let theme = page_theme.as_ref().unwrap_or(theme);
        // Over the page, a field that does not blur it is opaque, so the page cannot show through.
        let field = match page_background {
            _ if increased_contrast => theme.opaque_field(),
            Some(background) if floating && !blurred => {
                viewport::opaque_over(theme.address_field, background)
            }
            _ => theme.address_field,
        };

        let field = if state.sidebar.compact_bar_hovered {
            field.mix(theme.hover.alpha(1.0), theme.hover.a)
        } else {
            field
        };
        let surface = el()
            .key(key)
            .radius(radius)
            .continuous_corners()
            .fill(field);
        // Keep the shadow layers present so their ink can ease away on retraction.
        let surface = theme::OMNIBOX_DEPTH
            .into_iter()
            .fold(surface, |surface, (y, blur, _)| {
                surface.shadow(y, blur, theme.overlay_shadow.alpha(0.0))
            });
        // A separate AppKit overlay would cover the controls painted above this backing.
        let surface = surface.liquid_glass(blurred, field, theme::OMNIBOX_BACKDROP_BLUR);
        let bar = row()
            .key("toolbar-address-bar")
            .no_window_drag()
            .h(height)
            .px(theme::NAV_GAP)
            .center_y()
            .radius(radius)
            .continuous_corners();
        let bar = launcher(bar, state, theme, reduced, f32::INFINITY, overlays).on_hover_change(
            move |state: &mut AppState, inside, tx| {
                if state.sidebar.compact_bar_hovered != inside {
                    state.sidebar.compact_bar_hovered = inside;
                    if !inside {
                        state.sidebar.link_tick_shown = false;
                    }
                    tx.animated();
                }
                if floating {
                    viewport::toolbar_hovered(state, inside, tx);
                }
            },
        );
        let bar = if floating {
            bar.on_pointer_move_local(|state: &mut AppState, _, tx| {
                viewport::toolbar_hovered(state, true, tx);
            })
        } else {
            bar
        };

        (surface, bar)
    };
    let surface = surface
        .w_full()
        .max_w(width)
        .h_full()
        .frame_motion(motion)
        .token_motion(motion)
        .transition(Transition::none())
        .inert();
    let backdrop = col()
        .key("compact-backdrop")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0)
        .px(theme::ROW_PADDING)
        .items_center()
        .frame_motion(motion)
        .child(surface);
    let layers = col()
        .key("compact-layers")
        .w_full()
        .px(theme::ROW_PADDING)
        .items_center()
        .clip_soft(0.0)
        .frame_motion(motion)
        .child(
            controls
                .w_full()
                .max_w(width)
                .mount_together()
                .transition(theme::compact_content_swap(reduced))
                .enter_delay(if expanded && !reduced {
                    theme::COMPACT_EDITOR_DELAY
                } else {
                    0.0
                }),
        );
    col()
        .key("compact-toolbar-slot")
        .w_full()
        .absolute(0.0, top)
        .frame_motion(motion)
        .child(backdrop)
        .child(layers)
}

/// Compact tabs pass the field's available width so the idle bar can leave out controls
/// that menus also offer. Elsewhere `width` is infinite.
pub(in crate::ui) fn address_bar(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    reduced: bool,
    width: f32,
    overlays: &mut Vec<El>,
) -> El {
    let editing = editing(state);
    let radius = field_radius(state);
    let horizontal = state.horizontal_bar();
    let increased_contrast = cx.system_increased_contrast();
    let connected = state.connected_tabs();
    let opaque = connected || increased_contrast;
    let field = match (horizontal && !connected, opaque) {
        (true, false) => theme.tab_active,
        (true, true) => theme.opaque_tab(),
        (false, false) => theme.address_field,
        (false, true) => theme.opaque_field(),
    };
    #[cfg(target_os = "macos")]
    let blurred = !horizontal && !increased_contrast && !cx.system_reduced_transparency();
    let mut bar = row()
        .key("toolbar-address-bar")
        .no_window_drag()
        .w(0.0)
        .min_w(0.0)
        .grow(1.0)
        .h(theme::TOOLBAR_FIELD_HEIGHT)
        .px(if horizontal {
            theme::HORIZONTAL_FIELD_INSET
        } else if editing {
            theme::TOOLBAR_EDIT_PADDING
        } else {
            theme::ROW_PADDING
        })
        .gap(if horizontal && !editing {
            FIELD_GAP
        } else {
            theme::ROW_GAP
        })
        .center_y()
        .radius(radius)
        .continuous_corners()
        .fill(field)
        // The field swaps between its states at once: no springing size, corners or fill.
        .token_motion(Spring::NONE);
    if horizontal {
        bar = bar
            .frame_motion(Spring::NONE)
            .transition(Transition::none());
        if editing {
            bar = bar.pl(theme::TOOLBAR_EDIT_PADDING);
        }
    }
    if !editing {
        #[cfg(target_os = "macos")]
        if blurred {
            if !theme::window_glass(state) {
                return theme.native_glass_panel(
                    cx,
                    true,
                    "toolbar-address-bar",
                    radius,
                    launcher(bar, state, theme, reduced, width, overlays),
                );
            }
            bar = bar.system_material(elaris_ui::SystemMaterial::Glass);
        }
        return launcher(bar, state, theme, reduced, width, overlays);
    }

    // The field becomes the omnibox: it takes the panel's surface and a focus ring while empty.
    // With suggestions below it drops the ring and squares its lower corners, so the two read as
    // one borderless surface.
    let suggestions = state.suggestions();
    let input = &state.omnibox.input;
    let initial = horizontal
        && state.omnibox.scope == crate::omnibox::Scope::All
        && !state.omnibox.selection_moved
        && (input.text.is_empty()
            || (state.omnibox.mode == crate::omnibox::Mode::Current
                && input.range() == (0, input.text.len())
                && state
                    .browser
                    .active_tab()
                    .and_then(crate::tab::Tab::display_address)
                    .is_some_and(|url| crate::omnibox::editing_address(url) == input.text)));
    // Until something is typed, only a copied link shows, with what Enter opens above it.
    let shown = if initial {
        suggestions
            .iter()
            .position(|entry| entry.glyph == crate::omnibox::Glyph::Link)
            .map_or(0, |index| index + 1)
    } else {
        suggestions.len()
    };
    let suggestions = &suggestions[..shown];
    let bounds = cx.window_layout("toolbar-address-bar");
    let hangs = bounds.is_some() && (!suggestions.is_empty() || state.address_error.is_some());
    let prefix = leading(state, theme, reduced).or_else(|| {
        horizontal.then(|| {
            let glyph = suggestions
                .first()
                .filter(|entry| {
                    !initial
                        && entry.glyph != crate::omnibox::Glyph::Link
                        && matches!(
                            entry.action,
                            crate::omnibox::Action::SwitchTab(_)
                                | crate::omnibox::Action::Navigate(_)
                                | crate::omnibox::Action::VisitRecent(_)
                        )
                })
                .map_or_else(
                    || elaris_ui::icon(&crate::ui::icons::SEARCH, theme::ICON).color(theme.icon),
                    |entry| super::results::glyph_for(state, entry, theme),
                );
            el().key("address-leading-icon")
                .transition(Transition::none())
                .mount_together()
                .size(theme::ICON, theme::ICON)
                .center()
                .child(glyph)
        })
    });
    let use_field = horizontal && !hangs && !state.compact_tabs();
    let placeholder = if use_field && !opaque {
        theme.control_muted()
    } else {
        theme.text_muted
    };
    let mut input = editor(state, suggestions, theme, placeholder).transition(Transition::none());
    if horizontal {
        let slot = address_slot()
            .instant_changes()
            .pr(theme::TOOLBAR_EDIT_PADDING - theme::HORIZONTAL_FIELD_INSET);
        input = slot.child(input);
    }
    bar = bar
        .fill(if use_field {
            field
        } else {
            theme.overlay_panel
        })
        // The focus ring sits outside the field, so it never moves what's inside.
        .outline(
            if hangs {
                0.0
            } else {
                theme::OMNIBOX_FOCUS_BORDER_WIDTH
            },
            0.0,
            if horizontal {
                theme.text_muted
            } else {
                theme.focus
            },
        )
        .corners(if hangs {
            [radius, radius, 0.0, 0.0]
        } else {
            [radius; 4]
        })
        .children(prefix)
        .child(input);
    overlays.push(dismiss_layer(state));
    if let Some(bounds) = bounds.filter(|_| hangs) {
        overlays.push(suggestions_panel(state, cx, theme, suggestions, bounds));
    }
    bar
}

fn address_slot() -> El {
    row()
        .key("omnibox-launcher")
        .w(0.0)
        .min_w(0.0)
        .grow(1.0)
        .h_full()
        .center_y()
}

/// The idle bar: the page's address and the controls that sit in it.
fn launcher(
    bar: El,
    state: &AppState,
    theme: &Theme,
    reduced: bool,
    width: f32,
    overlays: &mut Vec<El>,
) -> El {
    let minimum = launcher_minimum(state, width);
    let crowded = minimum.is_none();
    let squeezed = width < STAR_FIELD_MIN;
    let tab = state.browser.active_tab();
    let address = tab.and_then(crate::tab::Tab::display_address);
    let label = address
        .map(crate::omnibox::compact_address)
        .unwrap_or("Search or type a URL".into());
    // An open menu keeps the button it hangs from.
    let zoom = (!crowded || state.zoom_menu.is_some())
        .then(|| sidebar::header::zoom_indicator(state, theme, overlays))
        .flatten();
    let activity = tab
        .map(|tab| permission_prompt::address_indicators(tab, theme))
        .unwrap_or_default();
    let editing_bookmark = state.address_bookmark_editor_open();
    let anchored = editing_bookmark
        || state.translate_menu.is_some()
        || matches!(
            state.zoom_menu,
            Some((_, crate::ui::ZoomAnchor::AddressBar))
        );
    let starred = !crowded || (!squeezed && !anchored && activity.is_empty()) || editing_bookmark;
    let launcher = address_slot().min_w(minimum.unwrap_or_default());
    let bar = if squeezed { bar.gap(0.0) } else { bar };
    let bar = bar
        .role("button")
        .label("Search or type a URL")
        .help(state.status().or(address).unwrap_or("Search or type a URL"))
        .focusable(true)
        .command_hint(crate::shortcuts::Shortcut::FocusOmnibox)
        .press_scale(
            if reduced || state.horizontal_bar() || state.compact_toolbar() {
                1.0
            } else {
                theme::PRESS_SCALE
            },
        )
        .on_press_tx(app::open_from_launcher);
    let bar = if state.horizontal_bar() {
        bar.press_on_down()
    } else {
        bar
    };
    let title = text(label)
        .font(type_::BODY)
        .color(if address.is_some() {
            theme.text
        } else if state.connected_tabs() {
            theme.text_muted
        } else {
            theme.control_muted()
        })
        .single_line()
        .truncate();
    let compact = state.compact_toolbar();
    // Keep one label and one font as the glass resizes. Only the buttons come and go.
    let compact_launcher = |launcher: El, title: El| {
        launcher
            .center()
            .child(title.key("compact-address").font(type_::LABEL).min_w(0.0))
    };
    let bar = if compact && viewport::toolbar_shrunk(state) {
        bar.child(compact_launcher(launcher, title))
    } else if compact {
        let controls = |key: &'static str| {
            row()
                .key(key)
                .center_y()
                .transition(theme::toolbar_content_swap(reduced))
        };
        let nav = |item| sidebar::header::navigation_button(state, theme, item);
        let star = bookmarks::star(state, theme, overlays);
        let actions = sidebar::address_actions(
            state,
            theme,
            reduced,
            state.sidebar.compact_bar_hovered,
            star,
        );
        // Balance the actual control widths, including the variable-width zoom label.
        let width = |key| elaris_ui::memo::layout_size(key).map_or(0.0, |size| size[0]);
        let balance = width("toolbar-actions") - width("toolbar-navigation");
        bar.child(
            controls("toolbar-navigation")
                .child(nav(ToolbarItem::Back))
                .child(nav(ToolbarItem::Forward)),
        )
        .child(
            compact_launcher(launcher, title)
                .pl(balance.max(0.0))
                .pr((-balance).max(0.0))
                .children(activity),
        )
        .child(
            // Hover-revealed buttons come first: the row grows leftwards, so translate, zoom and
            // reload don't move under the pointer. All but reload can leave, so they ride the row's
            // trailing edge and fade where they were instead of jumping as the row narrows.
            controls("toolbar-actions")
                .children(
                    actions
                        .into_iter()
                        .chain(translate::button(state, theme, overlays))
                        .chain(zoom.map(|chip| chip.mx(theme::NAV_GAP)))
                        .map(El::ride_trailing),
                )
                .child(nav(ToolbarItem::Reload)),
        )
    } else {
        let translate = (!crowded || state.translate_menu.is_some())
            .then(|| translate::button(state, theme, overlays))
            .flatten();
        let star = starred
            .then(|| bookmarks::star(state, theme, overlays))
            .flatten();
        // Standing in for the sidebar's launcher, the toolbar keeps its copy button.
        let copy_link = address
            .filter(|_| !state.horizontal_tabs())
            .map(|url| sidebar::copy_link(state, url, theme, reduced));
        let launcher = if state.horizontal_bar() {
            launcher.instant_changes()
        } else {
            launcher.transition(Transition::none()).mount_together()
        };
        bar.children(tab.map(|_| {
            let button = sidebar::site_controls(theme, theme::CLOSE_BUTTON)
                .press_scale(1.0)
                .transition(Transition::none())
                .mount_together();
            if state.horizontal_bar() {
                button
                    .radius(theme::HORIZONTAL_CONTROL_RADIUS)
                    .continuous_corners()
            } else {
                button
            }
        }))
        .child(
            launcher
                .child(title.grow(1.0))
                .children(activity)
                .children(translate)
                .children(star)
                .children(crate::ui::toolbar::address_pins(state, theme))
                .children(copy_link)
                .children(zoom.map(|chip| chip.ml(theme::NAV_GAP))),
        )
    };
    let radius = if compact && viewport::toolbar_shrunk(state) {
        theme::COMPACT_PILL_HEIGHT / 2.0
    } else if compact {
        state.chrome_radius()
    } else {
        field_radius(state)
    };
    bar.children(
        tab.and_then(|tab| loading_bar::loading_bar("address", tab, radius, theme, reduced)),
    )
}

fn field_radius(state: &AppState) -> f32 {
    if state.horizontal_bar() {
        theme::HORIZONTAL_TAB_RADIUS
    } else {
        theme::TOOLBAR_FIELD_RADIUS
    }
}

/// A press outside the field closes the omnibox.
fn dismiss_layer(state: &AppState) -> El {
    let top = if state.horizontal_tabs() {
        crate::ui::horizontal_tabs::chrome_height(state)
    } else if state.bookmarks_bar_visible() {
        viewport::top_inset(state)
    } else {
        theme::HEADER_HEIGHT
    };
    el().key("address-results-dismiss")
        .transition(Transition::none())
        .absolute(0.0, top)
        .w_full()
        .h_full()
        .a11y_hidden()
        .on_press_tx(|state: &mut AppState, tx| {
            state.omnibox.close();
            tx.focus(viewport::focus_key(&state.browser), false);
        })
}

/// The suggestions, flush under the field and as wide as it, sharing its surface and border.
fn suggestions_panel(
    state: &AppState,
    cx: &Cx<AppState>,
    theme: &Theme,
    suggestions: &[Suggestion],
    [x, y, width, height]: [f32; 4],
) -> El {
    // Flush with the field, which has no border while the suggestions hang from it.
    let top = y + height;
    let available = (cx.window_size().1 - top).min(theme::OMNIBOX_MAX_HEIGHT);
    let radius = if state.horizontal_bar() {
        theme::HORIZONTAL_TAB_RADIUS + theme::TOOLBAR_RESULTS_PADDING
    } else {
        DROPDOWN_RADIUS
    };
    let panel = col()
        .key("address-suggestions")
        .absolute(x, top)
        .w(width)
        .padding(theme::TOOLBAR_RESULTS_PADDING)
        .corners([0.0, 0.0, radius, radius])
        .continuous_corners()
        .fill(theme.overlay_panel)
        .preserve_focus_on_press(true)
        .transition(Transition::none())
        .child(results(
            state,
            suggestions,
            theme,
            available - 2.0 * theme::TOOLBAR_RESULTS_PADDING,
            cx.is_reduced_motion(),
        ));
    let panel = if state.horizontal_bar() {
        panel
    } else {
        panel.shadow(
            theme::OMNIBOX_SHADOW_Y,
            theme::OMNIBOX_SHADOW_BLUR,
            theme.overlay_shadow,
        )
    };
    match &state.address_error {
        Some(error) => panel.child(
            text(error)
                .font(type_::LABEL)
                .color(theme.text_muted)
                .px(theme::ROW_PADDING),
        ),
        None => panel,
    }
}
