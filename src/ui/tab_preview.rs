// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::{radius, space, type_};
use elaris_ui::{Anim, Curve, Cx, El, SurfaceFit, Transition, col, el, icon, row, text};

use super::sidebar::hover::{self, FADE_DURATION};
use super::{icons, theme::Theme};
use crate::app::AppState;
use crate::engine::THUMBNAIL_ASPECT;
use crate::tab::Tab;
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
