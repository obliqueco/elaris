// SPDX-License-Identifier: GPL-3.0-only

//! What a tab shows once its page's process has crashed or been ended for its memory use, in
//! place of the blank page the engine stands in with, until a reload brings the page back.

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, el, icon, row, text};
use elaris_ui_kit::Button;

use crate::app::AppState;
use crate::shields::Action;
use crate::tab::Tab;
use crate::ui::icons;
use crate::ui::theme::{self, Theme};

pub(super) fn graphics_error(tab: &Tab, theme: &Theme) -> El {
    #[cfg(target_os = "linux")]
    let retry = tab.surface.gpu.is_some();
    #[cfg(not(target_os = "linux"))]
    let retry = false;
    let detail = if retry {
        "Elaris couldn’t display this page using the GPU. Try reloading it. If this keeps happening, update your graphics driver and restart Elaris."
    } else {
        "Web pages need a Vulkan driver that supports DMA-BUF sharing. Install or update your graphics driver, then restart Elaris."
    };
    error_card(
        tab,
        theme,
        &icons::INFO,
        "GPU rendering unavailable",
        detail.to_owned(),
        None,
        retry,
    )
    .transition(elaris_ui::Transition::none())
}

pub(super) fn crash_page(tab: &Tab, theme: &Theme) -> Option<El> {
    if tab.shields_blocked && tab.crash.is_none() {
        let id = tab.id();
        let url = tab.committed_url.clone();
        let host = elaris_core::permissions::PermissionStore::host(&url)?;
        let allow = Button::new("Allow Anyway")
            .on_press_tx(move |state: &mut AppState, tx| {
                if !state.browser.active_tab().is_some_and(|active| {
                    active.id() == id && active.shields_blocked && active.committed_url == url
                }) {
                    return;
                }
                if let Some(site) = state.site_shields() {
                    if site.paused || site.excluded || !site.enabled {
                        state.reload(id);
                    } else {
                        state.apply_shields(Action::TogglePause, tx);
                    }
                }
            })
            .build(&theme.kit(theme.page));
        return Some(error_card(
            tab,
            theme,
            &icons::SHIELD,
            "This page was blocked",
            format!(
                "Elaris Shields stopped {host} from loading. Allow Anyway pauses Shields for this site for the rest of this session."
            ),
            Some(allow),
            true,
        ));
    }
    let crash = tab.crash.as_ref()?;
    let site = elaris_core::permissions::PermissionStore::origin(&crash.url).map_or_else(
        || crash.url.clone(),
        |origin| origin.split("://").nth(1).unwrap_or(&origin).to_owned(),
    );
    let (glyph, title, detail) = if crash.out_of_memory {
        (
            &icons::ACTIVITY,
            "This page ran out of memory",
            format!(
                "{site} used so much memory that Elaris ended it to keep everything else running. Reloading may hit the same limit."
            ),
        )
    } else {
        (
            &icons::INFO,
            "This page crashed",
            format!(
                "The page process for {site} stopped unexpectedly. Reloading usually brings it back."
            ),
        )
    };
    Some(error_card(tab, theme, glyph, title, detail, None, true))
}

fn error_card(
    tab: &Tab,
    theme: &Theme,
    glyph: &'static elaris_ui::Icon,
    title: &str,
    detail: String,
    allow: Option<El>,
    retry: bool,
) -> El {
    let id = tab.id();
    let actions = retry.then(|| {
        let reload = Button::new("Try Again")
            .on_press(move |state: &mut AppState| state.reload(id))
            .build(&theme.kit(theme.page));
        row().gap(space::S2).child(reload).children(allow)
    });
    el().key(format!("page-error-{}", id.raw()))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(theme.page)
        .center()
        .role("alert")
        .child(
            col()
                .w_full()
                .max_w(theme::CRASH_PAGE_WIDTH)
                .gap(space::S3)
                .child(
                    col()
                        .w_full()
                        .gap(space::S3)
                        .px(theme::PAGE_GROUP_PADDING)
                        .py(theme::PAGE_GROUP_PADDING)
                        .fill(theme.settings_surface)
                        .radius(theme::PAGE_GROUP_RADIUS)
                        .border(1.0, theme.control_border)
                        .child(
                            row()
                                .size(42.0, 42.0)
                                .center()
                                .radius(12.0)
                                .fill(theme.syntax()[1])
                                .child(icon(glyph, 26.0).color(theme.page)),
                        )
                        .child(
                            text(title)
                                .font(theme::PAGE_SECTION_TITLE)
                                .color(theme.text)
                                .wrap()
                                .role("heading"),
                        )
                        .child(
                            text(detail)
                                .font(type_::BODY)
                                .color(theme.text_muted)
                                .w_full()
                                .wrap(),
                        ),
                )
                .children(actions),
        )
}
