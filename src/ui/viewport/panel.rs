// SPDX-License-Identifier: GPL-3.0-only

use super::overlay::{indicator, labeled_indicator};
use super::page::page;
use super::panes::DropPreview;
use super::{picker, toolbar};
use crate::app::AppState;
use crate::tab::TabId;
use crate::ui::theme::Theme;
use elaris_ui::{El, el};

pub(super) struct Panel<'a> {
    state: &'a AppState,
    theme: &'a Theme,
    radius: f32,
    corners: [f32; 4],
    split: bool,
}

impl<'a> Panel<'a> {
    pub(super) fn new(state: &'a AppState, theme: &'a Theme, radius: f32, split: bool) -> Self {
        Self {
            state,
            theme,
            radius,
            corners: toolbar::page_corners(state, radius, !split),
            split,
        }
    }

    pub(super) fn view(
        &self,
        id: Option<TabId>,
        side: usize,
        cx: &mut elaris_ui::Cx<AppState>,
        overlays: &mut Vec<El>,
        reduced_motion: bool,
    ) -> El {
        let state = self.state;
        let theme = self.theme;
        let mut child = if self.split && id.is_none() {
            picker::view(state, theme, side)
        } else {
            page(state, cx, theme, overlays, reduced_motion, side)
        };
        if self.split
            && state.split_preview == Some(DropPreview::Side(side))
            && let Some(id) = id
        {
            let label = state.browser.tab(id).map_or("", |tab| tab.label());
            child = child.child(
                labeled_indicator(theme, self.radius, &format!("Replace {label}")).pin(
                    Some(0.0),
                    Some(0.0),
                    Some(0.0),
                    Some(0.0),
                ),
            );
        }
        self.wrap(id, side, child, overlays)
    }

    pub(super) fn preview(&self, overlays: &mut Vec<El>) -> El {
        self.wrap(None, 1, indicator(self.theme, self.radius), overlays)
    }

    fn wrap(&self, id: Option<TabId>, side: usize, child: El, overlays: &mut Vec<El>) -> El {
        let state = self.state;
        let theme = self.theme;
        let tab = id.and_then(|id| state.browser.tab(id));
        let internal = tab.is_some_and(crate::tab::Tab::is_internal);
        let themed_background = internal || id.is_none();
        let pane = el()
            .key(wrapper_key(id, side))
            .fill(if themed_background {
                theme.internal_page
            } else {
                theme.web_page()
            })
            // A page replaces another at once, as in a tab switch. An animated update, such as
            // the sidebar rows closing, must not fade the old pane out and the new one in.
            .transition(elaris_ui::Transition::none())
            .mount_together();
        let surface = tab
            .filter(|tab| {
                !tab.is_internal()
                    && !tab.page_covered
                    && !tab.reading()
                    && !tab.surface.graphics_error()
            })
            .map(|tab| &*tab.surface);
        if let Some(surface) = surface {
            surface.set_toolbar_visible(
                state.compact_toolbar()
                    && state.browser.fullscreen_tab().is_none()
                    && id == state.browser.selection.active(),
            );
        }
        let corners = self.corners;
        let pane = pane.corners(corners);
        let (mut pane, continuous) = if let Some(tab) = tab
            && id == state.browser.selection.active()
            && tab.responsive().is_some()
            && !tab.web_fullscreen
        {
            let preview = crate::ui::devtools::responsive::view(
                state,
                tab.id(),
                theme,
                overlays,
                surface,
                child,
            );
            (
                pane.fill(theme.overlay_panel)
                    .continuous_corners()
                    .clip_corners(corners)
                    .child(preview),
                true,
            )
        } else {
            pane_content(pane, child, surface, corners, theme)
        };
        if let Some(tab) = tab {
            let key = wrapper_key(id, side);
            let mut prompt = crate::ui::permission_prompt::passkey_pane(state, tab, theme, &key);
            prompt.extend(crate::ui::page_dialog::pane(state, tab, theme, &key));
            if !prompt.is_empty() {
                pane = pane.child(
                    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .clip_corners(corners)
                        .children(prompt),
                );
            }
        }
        if self.split && id.is_some() && id == state.browser.active_tab().map(crate::tab::Tab::id) {
            let border = el()
                .key("focused-pane-border")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(self.radius)
                .border(1.5, theme.accent.alpha(0.7))
                .inert()
                .a11y_hidden();
            pane = pane.child(if continuous {
                border.continuous_corners()
            } else {
                border
            });
        }
        pane
    }
}

#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
fn pane_content(
    pane: El,
    child: El,
    surface: Option<&crate::engine::Surface>,
    corners: [f32; 4],
    theme: &Theme,
) -> (El, bool) {
    #[cfg(any(test, target_os = "macos", target_os = "linux"))]
    // The surface cuts a hole in the pane, so it waits for the first frame; until then the
    // pane's own fill shows rather than the window behind it.
    if let Some(gpu) = surface
        .filter(|surface| surface.frames() > 0)
        .and_then(|surface| surface.gpu.as_ref())
        .filter(|gpu| !gpu.shows_bitmap())
    {
        #[cfg(target_os = "macos")]
        gpu.set_layer_background(
            surface
                .map_or(theme.web_page(), |surface| {
                    surface.background_or(theme.web_page())
                })
                .premul_srgb(1.0),
        );
        // A native surface already clips to its own radius. An additional rounded
        // clip multiplies its edge coverage and leaves dark fringes along the cutout.
        return (
            anchored_frame(pane.native_surface(gpu.native(), elaris_ui::SurfaceFit::Fill))
                .child(child.clip_corners(corners)),
            false,
        );
    }
    let pane = pane.continuous_corners().clip_corners(corners);
    let content = match surface {
        #[cfg(any(test, target_os = "macos", target_os = "linux"))]
        Some(surface) if surface.gpu.as_ref().is_some_and(|gpu| !gpu.shows_bitmap()) => {
            pane.child(child)
        }
        Some(surface) => {
            let frame =
                super::page::pixel_layer().pixels_fit(&surface.pixels, elaris_ui::SurfaceFit::Fill);
            pane.fill(surface.background_or(theme.web_page()))
                .child(anchored_frame(frame))
                .child(child)
        }
        None => pane.child(child),
    };
    (content, true)
}

/// Keep the last paint at device scale while Ladybird catches up with the pane.
/// Peek uses its own scaled surface for the card animation.
fn anchored_frame(frame: El) -> El {
    frame
        .surface_anchor(elaris_ui::Align::Start, elaris_ui::Align::Start)
        .surface_unscaled(true)
}

fn wrapper_key(id: Option<TabId>, side: usize) -> String {
    id.map_or_else(
        || format!("empty-web-pane-{side}"),
        |id| format!("web-pane-{}", id.raw()),
    )
}
