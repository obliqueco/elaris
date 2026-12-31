// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::{radius, space, type_};
use elaris_ui::{Anim, Curve, Cx, El, SurfaceFit, Transition, col, el, icon, row, text};

use super::sidebar::hover::{self, FADE_DURATION};
use super::{icons, theme::Theme};
use crate::app::AppState;
use crate::engine::THUMBNAIL_ASPECT;
use crate::tab::Tab;
#[cfg(test)]
use crate::tab::TabSection;
use crate::ui::components::surface;
use elaris_core::address::host_for_address;

const LABELS: f32 = 34.0;
const PADDING: f32 = space::S2;
const GAP: f32 = space::S2;

mod placement;
#[cfg(test)]
mod scroll_tests;

fn address(tab: &Tab) -> &str {
    if tab.is_internal() {
        return &tab.url;
    }
    let url = &tab.url;
    let host = url.split_once("://").map_or("", |(_, rest)| {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        host_for_address(
            authority
                .rsplit_once('@')
                .map_or(authority, |(_, host)| host),
        )
    });
    if host.is_empty() { &tab.url } else { host }
}

fn symbol(tab: &Tab, size: f32, theme: &Theme) -> El {
    let glyph = crate::ui::internal::page_icon(tab.internal.as_ref());
    tab.favicon.as_ref().map_or_else(
        || icon(glyph, size).color(theme.icon),
        |pixels| el().size(size, size).pixels_fit(pixels, SurfaceFit::Fit),
    )
}

fn reveal(reduced: bool) -> Transition {
    if reduced {
        Transition::none()
    } else {
        Transition::asymmetric(Transition::scale(0.97), Transition::none())
    }
}

pub(super) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    reduced: bool,
) -> Option<El> {
    let (id, fading) = state.sidebar.hover.display()?;
    if !hover::allowed(state) || !hover::eligible(state, id) {
        return None;
    }
    let tab = state.browser.tab(id)?;
    let placement = placement::Placement::for_tab(state, cx, tab)?;
    let label = |value: &str, secondary: bool| {
        text(value)
            .font(if secondary { type_::LABEL } else { type_::BODY })
            .color(if secondary {
                theme.text_muted
            } else {
                theme.text
            })
            .single_line()
            .truncate()
    };
    let media = el()
        .w_full()
        .h(placement.media_height)
        .min_h(0.0)
        .shrink()
        .center()
        .fill(theme.address_field)
        .radius(radius::MD)
        .clip_rounded(radius::MD);
    let media = if let Some(pixels) = state.browser.thumbnail(id) {
        media.pixels_fit(&pixels, SurfaceFit::Fill)
    } else {
        media.child(symbol(tab, 30.0, theme))
    };
    Some(
        el().key(format!("tab-preview-layer-{}", id.raw()))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .inert()
            .transition(Transition::none())
            .a11y_hidden()
            .child(
                placement
                    .place(surface::popover(
                        el(),
                        state.chrome_radius(),
                        theme.overlay_panel,
                        theme,
                    ))
                    .key("tab-preview")
                    .matched("tab-preview")
                    .matched_in_place()
                    .opacity(if fading { 0.0 } else { 1.0 })
                    .opacity_motion(if reduced {
                        Anim::INSTANT
                    } else {
                        Anim::new(Curve::tween(FADE_DURATION, elaris_ui::Easing::EASE_OUT))
                    })
                    .transition(reveal(reduced))
                    .child(
                        col()
                            .key(format!("tab-preview-content-{}", id.raw()))
                            .transition(if reduced {
                                Transition::none()
                            } else {
                                Transition::asymmetric(Transition::opacity(), Transition::none())
                            })
                            .w_full()
                            .padding(PADDING)
                            .gap(GAP)
                            .child(media)
                            .child(
                                row()
                                    .w_full()
                                    .h(LABELS)
                                    .items_center()
                                    .gap(GAP)
                                    .child(symbol(tab, 16.0, theme))
                                    .child(
                                        col()
                                            .min_w(0.0)
                                            .grow(1.0)
                                            .child(label(
                                                &crate::ui::sidebar::tabs::spoken_label(state, tab),
                                                false,
                                            ))
                                            .child(label(address(tab), true)),
                                    ),
                            )
                            .children(memory_status(state, tab, theme)),
                    ),
            ),
    )
}

/// Whether the tab hibernates, or why it stays awake.
fn memory_status(state: &AppState, tab: &Tab, theme: &Theme) -> Option<El> {
    let mode = state.memory_saver_of(tab.profile());
    if mode == elaris_memory_saver::MemorySaver::Off && !tab.asleep {
        return None;
    }
    let status = if tab.asleep {
        "Hibernated".to_owned()
    } else {
        let reasons = state.awake_reasons(tab);
        if reasons.is_empty() {
            return None;
        }
        format!(
            "Kept awake: {}",
            elaris_memory_saver::AwakeReason::summary(&reasons)
        )
    };
    Some(
        row()
            .w_full()
            .gap(GAP)
            .items_center()
            .child(icon(&icons::BED, super::theme::PREVIEW_STATUS_ICON).color(theme.text_muted))
            .child(
                text(status)
                    .font(type_::LABEL)
                    .color(theme.text_muted)
                    .wrap()
                    .min_w(0.0)
                    .grow(1.0),
            ),
    )
}

#[cfg(test)]
mod tests {
    use elaris_ui::{Env, Runtime};

    use super::*;
    use crate::tab::TabId;

    fn runtime(reduced: bool) -> (Runtime<AppState>, [TabId; 3]) {
        let mut state = AppState::new(Some("one.example"));
        let regular = state.browser.active_tab().unwrap().id();
        let second = state.browser.open_tab("two.example").unwrap();
        let favourite = state.browser.open_tab("elaris://settings").unwrap();
        state
            .browser
            .move_tab_to(favourite, TabSection::Favourite, 0)
            .unwrap();
        let mut runtime = Runtime::new(state, super::super::view, (1000.0, 640.0), Env::default());
        runtime.poll = Some(crate::app::poll);
        runtime.set_system_reduced_motion(reduced);
        runtime.frame(0.0);
        (runtime, [regular, second, favourite])
    }

    fn point(runtime: &Runtime<AppState>, id: TabId, prefix: &str) -> [f32; 2] {
        let ([x, y, w, h], _) = runtime
            .presented(&format!("{prefix}-{}", id.raw()))
            .unwrap();
        [x + w / 2.0, y + h / 2.0]
    }

    fn hover(runtime: &mut Runtime<AppState>, id: TabId, prefix: &str, time: f64) {
        let [x, y] = point(runtime, id, prefix);
        runtime.pointer_move(x, y);
        runtime.frame(time);
    }

    fn preview(runtime: &Runtime<AppState>) -> Option<([f32; 4], f32)> {
        runtime.presented("tab-preview")
    }

    #[test]
    fn preview_hugs_the_sidebar_in_a_later_space_on_either_side() {
        use elaris_core::settings::SidebarSide;

        for side in [SidebarSide::Left, SidebarSide::Right] {
            let mut state = AppState::new(Some("one.example"));
            state.settings.sidebar_side = side;
            let work = state
                .browser
                .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
                .unwrap();
            state.browser.focus_space(work);
            state.browser.open_tab("elaris://extensions").unwrap();
            let tab = state.browser.open_tab("two.example").unwrap();
            let mut runtime =
                Runtime::new(state, super::super::view, (1200.0, 640.0), Env::default());
            runtime.poll = Some(crate::app::poll);
            runtime.set_system_reduced_motion(true);
            runtime.frame(0.0);
            hover(&mut runtime, tab, "tab", 0.01);
            runtime.frame(0.42);
            let ([x, _, w, _], _) = preview(&runtime).unwrap();
            let ([left, _, width, _], _) = runtime.presented("sidebar").unwrap();
            let ([row_x, ..], _) = runtime.presented(&format!("tab-{}", tab.raw())).unwrap();
            let gap = match side {
                SidebarSide::Left => x - (left + width),
                SidebarSide::Right => row_x - (x + w),
            };
            assert!(
                (gap - GAP).abs() < 0.5,
                "{side:?}: unexpected preview gap {gap}"
            );
        }
    }

    #[test]
    fn right_sidebar_favourite_preview_stays_clear_of_the_sidebar() {
        use elaris_core::settings::SidebarSide;

        let mut state = AppState::new(Some("one.example"));
        state.settings.sidebar_side = SidebarSide::Right;
        let mut favourites = Vec::new();
        for url in [
            "elaris://settings",
            "https://recipes.example/",
            "https://travel.example/",
            "https://garden.example/",
        ] {
            let id = state.browser.open_tab(url).unwrap();
            state
                .browser
                .move_tab_to(id, TabSection::Favourite, 0)
                .unwrap();
            favourites.push(id);
        }
        let mut runtime = Runtime::new(state, super::super::view, (1000.0, 640.0), Env::default());
        runtime.poll = Some(crate::app::poll);
        runtime.set_system_reduced_motion(true);
        runtime.frame(0.0);
        let mut hovered = favourites[0];
        let mut rightmost = f32::MIN;
        for id in favourites {
            if let Some(([x, ..], _)) = runtime.presented(&format!("favourite-{}", id.raw()))
                && x > rightmost
            {
                rightmost = x;
                hovered = id;
            }
        }
        hover(&mut runtime, hovered, "favourite", 0.01);
        runtime.frame(0.42);
        let ([px, _, pw, _], _) = preview(&runtime).expect("preview opens");
        let ([sx, ..], _) = runtime.presented("sidebar").expect("sidebar rendered");
        let edge_gap = sx - (px + pw);
        assert!(
            edge_gap >= 2.0 - 0.5,
            "preview overlapped the right sidebar: gap {edge_gap}"
        );
        assert!(
            (edge_gap - 2.0).abs() < 0.5,
            "preview drifted from the right sidebar: gap {edge_gap}, expected 2"
        );
    }

    #[test]
    fn hover_waits_cancels_and_switches_between_sections() {
        let (mut runtime, [regular, second, favourite]) = runtime(false);
        hover(&mut runtime, second, "tab", 0.0);
        runtime.frame(0.25);
        assert!(preview(&runtime).is_none());
        runtime.pointer_move(700.0, 300.0);
        runtime.frame(0.0);
        runtime.frame(0.30);
        assert!(preview(&runtime).is_none());

        hover(&mut runtime, second, "tab", 0.0);
        runtime.frame(0.39);
        assert!(preview(&runtime).is_none());
        runtime.frame(0.02);
        assert_eq!(hover::displayed(&runtime.state), Some(second));
        let (rect, opacity) = preview(&runtime).unwrap();
        assert!(opacity < 1.0, "the delayed opening fades in");
        let ([sidebar_x, _, sidebar_w, _], _) = runtime.presented("sidebar").unwrap();
        assert!(rect[0] >= sidebar_x + sidebar_w);

        hover(&mut runtime, favourite, "favourite", 0.0);
        runtime.frame(0.07);
        assert_eq!(hover::displayed(&runtime.state), Some(favourite));
        assert!(
            runtime
                .presented(&format!("tab-preview-content-{}", favourite.raw()))
                .is_some()
        );
        let native = runtime.state.browser.tab(favourite).unwrap();
        assert_eq!(
            (native.label(), address(native)),
            ("Settings", "elaris://settings")
        );
        assert!(runtime.state.browser.thumbnail(favourite).is_none());
        assert_eq!(
            runtime
                .elements()
                .iter()
                .filter(|e| !e.exiting && e.path.contains("/tab-preview/"))
                .filter(|e| e.text.as_deref() == Some(native.label()))
                .count(),
            1
        );
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), regular);

        runtime.pointer_move(700.0, 300.0);
        runtime.frame(0.0);
        runtime.frame(0.11);
        assert_eq!(
            runtime.state.sidebar.hover.display(),
            Some((favourite, true))
        );
        runtime.frame(0.13);
        assert!(preview(&runtime).is_none());
    }

    #[test]
    fn sleeping_tabs_do_not_show_hover_previews() {
        let (mut runtime, [_, second, _]) = runtime(true);
        runtime.update(|state, _| state.browser.tab_mut(second).unwrap().asleep = true);

        hover(&mut runtime, second, "tab", 0.0);
        runtime.frame(0.45);
        assert!(preview(&runtime).is_none());
        assert_eq!(hover::displayed(&runtime.state), None);

        runtime.update(|state, _| state.browser.tab_mut(second).unwrap().asleep = false);
        runtime.pointer_move(700.0, 300.0);
        runtime.frame(0.0);
        hover(&mut runtime, second, "tab", 0.0);
        runtime.frame(0.45);
        assert!(preview(&runtime).is_some());

        runtime.update(|state, _| state.browser.tab_mut(second).unwrap().asleep = true);
        runtime.frame(0.01);
        assert!(preview(&runtime).is_none());
        assert_eq!(hover::displayed(&runtime.state), None);
    }

    #[test]
    fn resized_preview_stays_beside_the_tab_and_reduced_motion_is_instant() {
        let (mut runtime, [_, second, _]) = runtime(true);
        hover(&mut runtime, second, "tab", 0.01);
        runtime.frame(0.42);
        let ([before, _, width, _], opacity) = preview(&runtime).unwrap();
        assert_eq!(width, 266.0);
        assert_eq!(opacity, 1.0);
        runtime.update(|state, _| state.sidebar.width += 50.0);
        runtime.frame(0.01);
        runtime.frame(0.01);
        let ([wider, ..], _) = preview(&runtime).unwrap();
        assert!(wider > before);
        runtime.set_viewport((480.0, 410.0), 1.0);
        runtime.frame(0.01);
        runtime.frame(0.01);
        let ([x, y, w, h], _) = preview(&runtime).unwrap();
        assert!(x >= 0.0 && y >= 0.0 && x + w <= 480.0 && y + h <= 410.0);
        runtime.pointer_move(470.0, 400.0);
        runtime.frame(0.0);
        runtime.frame(0.11);
        assert!(preview(&runtime).is_none());
    }

    #[test]
    fn pressing_and_dragging_clear_the_preview_without_changing_split_focus() {
        let (mut runtime, [regular, second, _]) = runtime(true);
        runtime.update(|state, _| state.browser.place_split(second, 1));
        runtime.frame(0.01);
        let active = runtime.state.browser.active_tab().unwrap().id();
        hover(&mut runtime, regular, "tab", 0.0);
        runtime.frame(0.41);
        assert!(preview(&runtime).is_some());
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), active);
        assert_eq!(
            runtime.state.browser.visible_tabs(),
            [Some(regular), Some(second)]
        );
        let [x, y] = point(&runtime, regular, "tab");
        runtime.pointer_down(x, y);
        runtime.frame(0.01);
        assert!(preview(&runtime).is_none());
        runtime.pointer_move(550.0, 300.0);
        runtime.frame(0.01);
        assert!(runtime.state.tab_drag.is_dragging());
        runtime.frame(0.50);
        assert!(preview(&runtime).is_none());
    }

    #[test]
    fn focused_tab_has_no_preview_in_single_or_split_view() {
        let (mut runtime, [regular, second, _]) = runtime(true);
        hover(&mut runtime, regular, "tab", 0.0);
        runtime.frame(0.45);
        assert!(preview(&runtime).is_none());

        runtime.update(|state, _| state.browser.place_split(second, 1));
        runtime.frame(0.01);
        hover(&mut runtime, second, "tab", 0.0);
        runtime.frame(0.45);
        assert!(preview(&runtime).is_none());

        hover(&mut runtime, regular, "tab", 0.0);
        runtime.frame(0.45);
        assert_eq!(hover::displayed(&runtime.state), Some(regular));
        runtime.update(|state, _| state.browser.activate_tab(regular));
        runtime.frame(0.01);
        assert!(preview(&runtime).is_none());
    }

    #[test]
    fn closing_the_hovered_tab_cancels_its_preview() {
        let (mut runtime, [_, second, _]) = runtime(true);
        hover(&mut runtime, second, "tab", 0.01);
        runtime.frame(0.42);
        assert!(preview(&runtime).is_some());
        runtime.update(|state, _| state.close(second));
        runtime.frame(0.01);
        assert!(preview(&runtime).is_none());
    }
}
