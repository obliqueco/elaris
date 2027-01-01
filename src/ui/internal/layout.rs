// SPDX-License-Identifier: GPL-3.0-only

//! The shared frame around every native page: header, optional toolbar and scrolling content.

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, Live, ScrollFade, ScrollSpec, Transition, col, el, row, text};

use crate::app::AppState;
use crate::tab::TabId;
use crate::ui::theme::{self, Theme};

/// What a page renderer returns; the frame supplies the title, alignment and scrolling.
pub(super) struct PageLayout {
    /// A stable key for the scroll region, so scroll position survives re-renders.
    pub(super) scroll_key: &'static str,
    /// Controls that stay pinned under the title while the content scrolls.
    toolbar: Option<El>,
    /// One line under the title saying what the page is for.
    description: Option<String>,
    /// Category navigation: a sticky column beside the content, or a row in the toolbar when
    /// the pane is too narrow for both.
    nav: Option<El>,
    /// What the page shows, for [`resume_scroll`]. Without it the page opens at the top.
    resume: Option<String>,
    content: El,
}

impl PageLayout {
    pub(super) fn new(scroll_key: &'static str, content: El) -> Self {
        Self {
            scroll_key,
            toolbar: None,
            description: None,
            nav: None,
            resume: None,
            content,
        }
    }

    pub(super) fn toolbar(mut self, toolbar: El) -> Self {
        self.toolbar = Some(toolbar);
        self
    }

    pub(super) fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub(super) fn nav(mut self, nav: El) -> Self {
        self.nav = Some(nav);
        self
    }

    /// Keeps the scroll position across tab switches for as long as the page shows `view`.
    pub(super) fn resume(mut self, view: String) -> Self {
        self.resume = Some(view);
        self
    }

    pub(super) fn view(self, title: &str, cx: &super::PageContext) -> El {
        let (side, top) = match self.nav {
            Some(nav) if cx.side_nav => (Some(nav), None),
            nav => (None, nav),
        };
        let inset = inset(cx);
        let gap = if cx.compact {
            space::S2
        } else {
            theme::PAGE_GROUP_PADDING
        };
        let body_gap = if self.toolbar.is_none() && !cx.compact {
            theme::PAGE_SECTION_GAP
        } else if cx.narrow() {
            space::S3
        } else {
            theme::PAGE_GROUP_GAP
        };
        let header = col()
            .key("internal-page-header")
            .w_full()
            .gap(gap)
            .pt(inset)
            .child(header(
                title,
                self.description.as_deref(),
                cx.theme,
                cx.compact,
            ))
            .children(top)
            .children(self.toolbar);
        let body = col()
            .w_full()
            .pt(body_gap)
            .pb(theme::PAGE_CATEGORY_GAP)
            // Swapping categories replaces the content outright rather than overlapping it.
            .child_exit(Transition::none())
            .child(self.content);
        let scroll = col()
            .key(self.scroll_key)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(centered(body, inset).key(content_key(cx.tab)));
        let scroll = match &self.resume {
            Some(view) => resume_scroll(scroll, content_key(cx.tab), view, cx),
            None => scroll,
        };
        let detail = col()
            .h_full()
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(centered(header, inset))
            .child(page_scroll(scroll, cx, side.is_some()).min_h(theme::PAGE_MIN_LIST_HEIGHT));
        let Some(nav) = side else {
            return detail.key("internal-page").w_full();
        };
        let tree = col()
            .key("internal-page-nav")
            .w_full()
            .h_full()
            .padding(space::S1)
            .scroll(ScrollSpec::default())
            .child(nav);
        let nav = col()
            .w(theme::PAGE_NAV_WIDTH)
            .h_full()
            .min_h(0.0)
            .padding(space::S1)
            .child(tree);
        with_sidebar(cx.theme, nav, detail).key("internal-page")
    }
}

const PANEL_BORDER: f32 = 1.0;

/// Overlap a broad, soft blur with a stronger one close to the edge. Both stay outside
/// the scrolling content so the masks stay pinned as rows pass underneath.
pub(super) fn page_scroll(scroll: El, cx: &super::PageContext, bordered: bool) -> El {
    // Each strip cuts through the panel clip, so the backdrop needs its own inner corners.
    let (inset, radius) = if bordered {
        (PANEL_BORDER, theme::PAGE_SECTION_RADIUS - PANEL_BORDER)
    } else {
        (0.0, cx.state.page_radius())
    };
    let top = Live::new(0.0);
    let bottom = Live::new(0.0);
    let edge = |start: bool, opacity: &Live<f32>| {
        let corners = if start {
            [radius, radius, 0.0, 0.0]
        } else {
            [0.0, 0.0, radius, radius]
        };
        let band = |height: f32, sigma: f32| {
            let height = height - inset;
            let (fade_top, fade_bottom) = if start {
                (space::S2, height)
            } else {
                (height, space::S2)
            };
            el().pin(
                Some(inset),
                start.then_some(inset),
                Some(inset),
                (!start).then_some(inset),
            )
            .h(height)
            .clip_fade(space::S2, fade_top, space::S2, fade_bottom)
            .inert()
            .a11y_hidden()
            .child(
                el().w_full()
                    .h_full()
                    .corners(corners)
                    .continuous_corners()
                    .backdrop_blur(sigma)
                    .live_opacity(opacity),
            )
        };
        [
            band(theme::PAGE_EDGE_HEIGHT, 1.5),
            band(theme::PAGE_EDGE_HEIGHT * 0.65, 3.5),
        ]
    };
    let masks = edge(true, &top).into_iter().chain(edge(false, &bottom));
    let scroll = scroll
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll_margin(theme::PAGE_EDGE_HEIGHT)
        .scroll_fade(ScrollFade::strength(theme::PAGE_EDGE_HEIGHT).full_at(theme::PAGE_ROW_PADDING))
        .chain_scroll_offset(move |pos| {
            let strength = |hidden: f32| (hidden / theme::PAGE_ROW_PADDING).clamp(0.0, 1.0);
            top.set(strength(pos.offset[1]));
            bottom.set(strength(pos.max[1] - pos.offset[1]));
        });
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_soft(0.0)
        .child(scroll)
        .children(masks)
}

/// Names what scrolls in `tab`'s page. Panes showing the same page share its scroll key, so a
/// request to scroll one of them names this instead.
pub(crate) fn content_key(tab: TabId) -> String {
    format!("internal-page-content-{}", tab.raw())
}

/// Scrolls `region` back to where the tab left it, if it still shows `view`. `key` names the
/// region or something in it.
pub(super) fn resume_scroll(
    region: El,
    key: impl Into<String>,
    view: &str,
    cx: &super::PageContext,
) -> El {
    let Some(tab) = cx.state.browser.tab(cx.tab) else {
        return region;
    };
    let key = key.into();
    let offset = tab.page_scroll(view);
    let resume = offset.get();
    region
        .on_mount(move |_: &mut AppState, tx| {
            if resume > 0.0 {
                tx.scroll_from(key.clone(), resume);
            }
            tx.live_only();
        })
        .on_scroll_offset(move |pos| offset.set(pos.offset[1]))
}

pub(super) fn with_sidebar(theme: &Theme, sidebar: El, content: El) -> El {
    row()
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(theme.overlay_well)
        .py(space::S2)
        .pr(space::S2)
        .child(sidebar)
        .child(
            content
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .fill(
                    theme
                        .internal_page
                        .mix(theme.settings_panel, 0.4)
                        .alpha(1.0),
                )
                .border(PANEL_BORDER, theme.separator)
                .radius(theme::PAGE_SECTION_RADIUS)
                .continuous_corners()
                .clip_rounded(theme::PAGE_SECTION_RADIUS),
        )
}

pub(super) fn inset(cx: &super::PageContext) -> f32 {
    if cx.narrow() {
        space::S2
    } else if cx.compact {
        space::S3
    } else {
        theme::PAGE_SECTION_GAP
    }
}

pub(super) fn heading(title: &str, theme: &Theme, compact: bool) -> El {
    text(title)
        .font(if compact {
            theme::PAGE_CATEGORY_TITLE
        } else {
            theme::PAGE_TITLE
        })
        .color(theme.text)
        .role("heading")
        .px(space::S1)
        .wrap()
}

pub(super) fn search_tools(field: El, actions: El, stacked: bool) -> El {
    if stacked {
        col()
            .w_full()
            .gap(space::S2)
            .child(field)
            .child(row().w_full().justify_end().child(actions))
    } else {
        row()
            .w_full()
            .center_y()
            .gap(space::S2)
            .child(field.w(0.0).grow(1.0))
            .child(actions)
    }
}

pub(in crate::ui) fn header(
    title: &str,
    description: Option<&str>,
    theme: &Theme,
    compact: bool,
) -> El {
    let summary = description.map(|summary| {
        text(summary)
            .key("internal-page-description")
            .px(space::S1)
            .font(type_::BODY)
            .color(theme.text_muted)
            .wrap()
    });
    col()
        .w_full()
        .gap(theme::PAGE_ROW_COPY_GAP)
        .child(heading(title, theme, compact))
        .children(summary)
}

fn centered(content: El, inset: f32) -> El {
    row().w_full().justify_center().child(
        col()
            .w_full()
            .max_w(theme::PAGE_CONTENT_WIDTH)
            .px(inset)
            .child(content),
    )
}
