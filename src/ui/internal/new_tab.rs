// SPDX-License-Identifier: GPL-3.0-only

//! The New Tab page and the empty window share a backdrop and a default-browser prompt.

use crate::app::{AppState, DefaultBrowserBanner};
use crate::ui::{
    components::widgets,
    icons,
    theme::{self, Theme},
    window,
};
use elaris_ui::tok::{space, type_};
use elaris_ui::{Color, El, Pixels, Transition, col, el, row, text};
use elaris_ui_kit::{Button, ButtonVariant, IconButton, IconButtonVariant};

pub(in crate::ui) fn blank_page(state: &AppState, theme: &Theme) -> El {
    let mut page = el().key("new-tab-page").w_full().h_full();
    let [width, height] =
        elaris_ui::memo::layout_size("new-tab-page").unwrap_or_else(|| window::size(state));
    if let Some(wash) = theme.wash {
        page = page
            .transition(Transition::none())
            .child(corner(width, height, [0.0, 1.03], 0.91, wash.home[1]))
            .child(corner(width, height, [1.0, 0.0], 0.96, wash.home[0]));
    }
    if !state.browser.private
        && !state.is_mini()
        && width >= theme::DEFAULT_BROWSER_BANNER_MIN_WIDTH
        && let Some(banner) = state.default_browser_banner
    {
        page = page.child(default_browser(state, theme, banner, width));
    }
    page
}

fn corner(width: f32, height: f32, center: [f32; 2], scale: f32, color: Color) -> El {
    el().absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .radial_gradient(
            center,
            [width * scale, height * scale],
            [(0.0, color), (1.0, color.alpha(0.0))],
        )
        .inert()
        .a11y_hidden()
}

fn banner_planet() -> El {
    thread_local! {
        static PLANET: Pixels = elaris_ui::image::svg_rgba(
            include_bytes!("../../../assets/brand-kit/monotone-planet.svg"),
            (theme::PAGE_HEADER_ICON * 2.0) as u32,
        )
        .map(|(w, h, bytes)| Pixels::from_rgba(w, h, bytes))
        .unwrap_or_else(|_| Pixels::new());
    }
    PLANET.with(|image| {
        let (width, height) = image.size();
        el().size(width as f32 / 2.0, height as f32 / 2.0)
            .pixels(image)
            .a11y_hidden()
    })
}

fn default_browser(
    state: &AppState,
    theme: &Theme,
    banner: DefaultBrowserBanner,
    width: f32,
) -> El {
    let (message, secondary, primary) = match banner {
        DefaultBrowserBanner::Offer => (
            "Make Elaris your default browser?",
            Button::new("Try for 7 Days")
                .help("Set Elaris as your default now. In 7 days, choose whether to keep it or switch back.")
                .on_press(AppState::try_default_browser),
            Button::new("Set as Default").on_press(AppState::make_default_browser),
        ),
        DefaultBrowserBanner::Review => (
            "Keep Elaris as your default browser?",
            Button::new("Switch Back")
                .help("Restore your previous default browser")
                .on_press(AppState::restore_default_browser),
            Button::new("Keep Elaris").on_press(AppState::keep_default_browser),
        ),
    };
    let mut kit = theme.kit(theme.settings_panel.alpha(1.0));
    kit.c.border_muted = theme.separator;
    let primary = primary
        .variant(ButtonVariant::Contrast)
        .build(&kit)
        .key("default-browser-primary");
    let message = state.default_browser_error.as_deref().unwrap_or(message);
    let trial = banner == DefaultBrowserBanner::Offer && state.default_browser_error.is_none();
    let copy = row()
        .center_y()
        .gap(space::S3)
        .child(banner_planet())
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(theme::PAGE_ROW_COPY_GAP)
                .child(widgets::row_title(message, theme).wrap_anywhere())
                .children(trial.then(|| {
                    text("Try it for 7 days, then keep Elaris or switch back.")
                        .font(type_::LABEL)
                        .color(theme.text_muted)
                        .wrap()
                })),
        );
    let actions = row()
        .center_y()
        .gap(space::S2)
        .child(
            secondary
                .variant(ButtonVariant::Outline)
                .build(&kit)
                .key("default-browser-secondary"),
        )
        .child(primary);
    let close = IconButton::new(&icons::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help("Dismiss until next launch")
        .on_press(AppState::dismiss_default_browser)
        .build(&kit)
        .key("default-browser-dismiss");
    let compact = width < theme::PAGE_READING_WIDTH;
    let inset = if compact {
        space::S2
    } else {
        theme::PAGE_SECTION_GAP
    };
    let content = if compact {
        col()
            .gap(space::S2)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(copy.grow(1.0).min_w(0.0))
                    .child(close),
            )
            .child(actions.w_full().flex_wrap().justify_end())
    } else {
        row()
            .center_y()
            .gap(space::S3)
            .child(copy.min_w(0.0).grow(1.0))
            .child(actions)
            .child(close)
    };
    row()
        .key("default-browser-banner")
        .pin(Some(inset), None, Some(inset), Some(space::S3))
        .justify_center()
        .child(
            widgets::group(theme)
                .max_w(theme::PAGE_CONTENT_WIDTH)
                .padding(space::S3)
                .child(content.w_full()),
        )
}

pub(super) fn view(cx: &mut super::PageContext) -> El {
    let page = blank_page(cx.state, cx.theme);
    if !cx.state.browser.private {
        return page;
    }
    let detail = "Elaris won’t save your history or restore these tabs. Bookmarks and downloaded files stay on this device.";
    page.center().child(widgets::message(
        &icons::LOCK,
        "Private browsing",
        detail,
        cx.theme,
    ))
}
