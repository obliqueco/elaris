// SPDX-License-Identifier: GPL-3.0-only

//! A decorative window drawn from the active preferences. The sample pages never use browsing data.

use elaris_core::appearance::AccentColor;
use elaris_core::settings::{
    AddressBarPosition, BookmarksBar, CompactToolbarStyle, NewTabPosition, SidebarSide,
};
use elaris_ui::tok::{radius, space, type_};
use elaris_ui::{Color, El, col, el, icon, row, text};

use crate::app::AppState;
use crate::tab::TabId;
use crate::ui::icons;
use crate::ui::internal::{PageContext, layout::inset};
use crate::ui::theme::{self, Theme};

const WIDTH: f32 = 640.0;
const HEIGHT: f32 = 360.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Tabs,
    Address,
    Sidebar,
    NewTab,
    Space,
    Bookmarks,
    Pins,
    Page,
    Hidden,
    Empty,
    Split,
    Titles,
}

#[derive(Default)]
pub(crate) struct LayoutPreview {
    hovered: Option<(TabId, Part)>,
    focused: Option<(TabId, Part)>,
}

impl LayoutPreview {
    fn focus(&mut self, owner: (TabId, Part)) {
        self.hovered = None;
        self.focused = Some(owner);
    }
}

pub(super) fn watch(tab: TabId, part: Part, row: El) -> El {
    let owner = (tab, part);
    row.on_hover_change(move |state: &mut AppState, inside, tx| {
        let preview = &mut state.layout_preview;
        if inside {
            preview.hovered = Some(owner);
        } else if preview.hovered == Some(owner) {
            preview.hovered = None;
        }
        tx.animated();
    })
    // Arrow keys can move between segments without leaving their row.
    .on_key_preview(move |state: &mut AppState, _, _| {
        state.layout_preview.focus(owner);
        false
    })
    .on_focus_within_change(move |state: &mut AppState, inside, tx| {
        let preview = &mut state.layout_preview;
        if inside && tx.focus_visible() {
            preview.focus(owner);
        } else if preview.focused == Some(owner) {
            preview.focused = None;
        }
        tx.animated();
    })
}

/// Keep the drawing above the scroll region only when the rows have room below it.
pub(super) fn view(cx: &PageContext) -> (El, bool) {
    let nav = if cx.side_nav {
        theme::PAGE_NAV_WIDTH + space::S2
    } else {
        0.0
    };
    let width =
        (cx.width - nav).clamp(theme::PAGE_MIN_WIDTH, theme::PAGE_CONTENT_WIDTH) - 2.0 * inset(cx);
    let scale = width / WIDTH;
    let (w, h) = cx.rune.window_size();
    let height = cx
        .state
        .browser
        .displayed_split()
        .map_or(h, |split| split.pane_rect([0.0, 0.0, w, h], cx.side)[3]);
    let pin = height - HEIGHT * scale >= if cx.side_nav { 390.0 } else { 500.0 };
    let preview = &cx.state.layout_preview;
    let hot = preview
        .hovered
        .filter(|(tab, _)| *tab == cx.tab)
        .or(preview.focused.filter(|(tab, _)| *tab == cx.tab))
        .map(|(_, part)| part);
    let drawing = Window {
        state: cx.state,
        theme: cx.theme,
        hot,
    };
    let window = if cx.state.horizontal_tabs() {
        drawing.top()
    } else {
        drawing.sidebar()
    };
    let frame = el()
        .key("layout-preview")
        .w_full()
        .h(HEIGHT * scale)
        .radius(theme::PAGE_GROUP_RADIUS)
        .clip_rounded(theme::PAGE_GROUP_RADIUS)
        .fill(cx.theme.window.alpha(1.0))
        .border(1.0, cx.theme.separator)
        .inert()
        .a11y_hidden()
        .child(
            window
                .absolute(0.0, 0.0)
                .size(WIDTH, HEIGHT)
                .origin(0.0, 0.0)
                .scale(scale),
        );
    (frame, pin)
}

struct Window<'a> {
    state: &'a AppState,
    theme: &'a Theme,
    hot: Option<Part>,
}

impl Window<'_> {
    fn mark(&self, part: Part, item: El) -> El {
        let target = match self.hot {
            Some(Part::Empty | Part::Titles) => Some(Part::Tabs),
            Some(Part::Hidden) => Some(Part::Address),
            Some(Part::Split) => Some(Part::Page),
            other => other,
        };
        if target == Some(part) {
            item.border(theme::FOCUS_WIDTH, self.theme.accent)
        } else {
            item
        }
    }

    fn label(&self, name: &str) -> El {
        text(name)
            .font(type_::LABEL)
            .color(self.theme.text_muted)
            .single_line()
            .truncate()
            .shrink()
    }

    fn lights(&self) -> El {
        row()
            .h(space::S2 * 2.0)
            .gap(space::S1)
            .px(space::S1)
            .center_y()
            .children((0..3).map(|_| {
                el().size(9.0, 9.0)
                    .radius(radius::SM)
                    .fill(self.theme.window_control)
            }))
    }

    fn address(&self) -> El {
        let bar = row()
            .key("preview-address")
            .h(space::S6)
            .radius(radius::SM)
            .center_y()
            .px(space::S2)
            .fill(self.theme.overlay_control)
            .child(self.label("wikipedia.org"));
        self.mark(Part::Address, bar)
    }

    fn new_tab(&self) -> El {
        let button = row()
            .key("preview-new-tab")
            .h(space::S6)
            .center_y()
            .px(space::S2)
            .radius(radius::SM)
            .gap(space::S1)
            .child(icon(&icons::PLUS, space::S3).color(self.theme.icon))
            .children((!self.state.horizontal_tabs()).then(|| self.label("New Tab")));
        self.mark(Part::NewTab, button)
    }

    fn pins(&self) -> El {
        let top = self.state.horizontal_tabs();
        let icons = if top {
            !self.state.settings.horizontal_full_pinned_tabs
        } else {
            self.state.pinned_grid()
        };
        let pins = if top || icons { row() } else { col() };
        let count = if self.state.compact_tabs() {
            2
        } else if icons {
            4
        } else {
            3
        };
        let sites = [
            ("Mail", AccentColor::Orange),
            ("Maps", AccentColor::Blue),
            ("Music", AccentColor::Green),
            ("Chat", AccentColor::Purple),
        ];
        pins.key("preview-pins")
            .gap(space::S1)
            .children(sites.into_iter().take(count).map(|(name, color)| {
                let item = row()
                    .h(if !top && icons { 28.0 } else { space::S6 })
                    .radius(radius::SM)
                    .fill(self.theme.settings_panel)
                    .center_y()
                    .gap(space::S1)
                    .child(dot(theme::accent_color(color)));
                let item = if icons {
                    if top {
                        item.w(26.0).center()
                    } else {
                        item.grow(1.0).center()
                    }
                } else {
                    let item = item.px(space::S2).child(self.label(name));
                    if top { item.w(70.0) } else { item.w_full() }
                };
                self.mark(Part::Pins, item)
            }))
    }

    fn tabs(&self) -> El {
        let top = self.state.horizontal_tabs();
        let empty = self.hot == Some(Part::Empty);
        let split = matches!(self.hot, Some(Part::Titles | Part::Split));
        let title = if empty {
            "New Tab"
        } else if split && self.state.settings.split_all_titles && !self.state.compact_tabs() {
            "Reef + Map"
        } else {
            "Coral reef"
        };
        let tabs = if top { row().shrink() } else { col() };
        let sites = [
            (title, self.theme.text),
            ("Train times", theme::accent_color(AccentColor::Orange)),
            ("Weather", theme::accent_color(AccentColor::Blue)),
        ];
        tabs.key("preview-tabs").gap(space::S1).children(
            sites
                .into_iter()
                .take(if empty {
                    1
                } else if self.state.compact_tabs() {
                    2
                } else {
                    3
                })
                .enumerate()
                .map(|(i, (name, color))| {
                    let mut tab = row()
                        .h(space::S6)
                        .center_y()
                        .px(if top { space::S1 } else { space::S2 })
                        .gap(space::S1)
                        .radius(radius::SM)
                        .child(dot(color))
                        .child(self.label(name).color(if i == 0 {
                            self.theme.text
                        } else {
                            self.theme.text_muted
                        }));
                    if top {
                        tab = tab.shrink();
                    }
                    if i == 0 {
                        tab = tab.key("preview-active-tab");
                        tab = if self.state.connected_tabs() {
                            tab.h(32.0)
                                .corners([radius::SM, radius::SM, 0.0, 0.0])
                                .fill(self.theme.opaque_tab())
                        } else {
                            tab.fill(self.theme.accent.alpha(theme::PAGE_HIGHLIGHT_ALPHA))
                        };
                    }
                    self.mark(Part::Tabs, tab)
                }),
        )
    }

    fn page(&self) -> El {
        let pane = || {
            let line = |w, h| {
                el().size(w, h)
                    .radius(radius::MD)
                    .fill(self.theme.text.alpha(0.09))
            };
            let paper = col()
                .w(0.0)
                .grow(1.0)
                .h_full()
                .items_center()
                .pt(space::S6)
                .radius(radius::SM)
                .fill(self.theme.settings_panel)
                .child(
                    col()
                        .w_full()
                        .max_w(224.0)
                        .px(space::S3)
                        .gap(space::S2)
                        .child(line(108.0, space::S2 * 2.0))
                        .child(line(200.0, 7.0))
                        .child(line(150.0, 7.0)),
                );
            self.mark(Part::Page, paper)
        };
        let split = matches!(self.hot, Some(Part::Titles | Part::Split));
        row()
            .key("preview-page")
            .w_full()
            .h(0.0)
            .grow(1.0)
            .gap(space::S2)
            .child(pane())
            .children(split.then(|| pane().key("preview-second-pane")))
    }

    fn sidebar(&self) -> El {
        let s = &self.state.settings;
        let hidden = self.hot == Some(Part::Hidden);
        let toolbar =
            s.address_bar == AddressBarPosition::Toolbar || (hidden && s.collapsed_toolbar);
        let rail = || {
            let sidebar = col()
                .key("preview-sidebar")
                .w(160.0)
                .h_full()
                .padding(space::S1)
                .radius(radius::MD)
                .gap(space::S2)
                .child(self.lights())
                .children((s.address_bar == AddressBarPosition::Sidebar).then(|| self.address()))
                .children(s.show_space_name.then(|| {
                    self.mark(
                        Part::Space,
                        row()
                            .h(20.0)
                            .center_y()
                            .px(space::S2)
                            .radius(radius::SM)
                            .child(self.label("Personal")),
                    )
                }))
                .child(self.pins())
                .children((s.new_tab_position == NewTabPosition::Top).then(|| self.new_tab()))
                .child(self.tabs())
                .children((s.new_tab_position == NewTabPosition::Bottom).then(|| self.new_tab()));
            self.mark(Part::Sidebar, sidebar)
        };
        let compact = s.address_bar == AddressBarPosition::CompactToolbar && !hidden;
        let floating = compact && s.compact_toolbar_style == CompactToolbarStyle::Floating;
        let mut body = col()
            .w_full()
            .grow(1.0)
            .h(0.0)
            .gap(space::S2)
            .children((compact && !floating).then(|| self.address()))
            .child(self.page());
        if floating {
            body = body.child(
                self.address()
                    .pin(Some(96.0), Some(space::S2), Some(96.0), None)
                    .radius(radius::LG)
                    .fill(self.theme.overlay_control.alpha(1.0)),
            );
        }
        let content = row()
            .w_full()
            .h(0.0)
            .grow(1.0)
            .gap(space::S2)
            .children((!hidden && s.sidebar_side == SidebarSide::Left).then(rail))
            .child(
                col()
                    .grow(1.0)
                    .w(0.0)
                    .gap(space::S2)
                    .children(self.bookmarks())
                    .child(body),
            )
            .children((!hidden && s.sidebar_side == SidebarSide::Right).then(rail));
        col()
            .padding(space::S2)
            .gap(space::S2)
            .children(toolbar.then(|| self.address()))
            .child(content)
    }

    fn bookmarks(&self) -> Option<El> {
        let s = &self.state.settings;
        let bookmarks = s.bookmarks_bar == BookmarksBar::Always
            || (s.bookmarks_bar == BookmarksBar::NewTab && self.hot == Some(Part::Bookmarks));
        bookmarks.then(|| {
            self.mark(
                Part::Bookmarks,
                row()
                    .key("preview-bookmarks")
                    .h(20.0)
                    .center_y()
                    .radius(radius::SM)
                    .px(space::S1)
                    .child(self.label("Docs      Recipes      Travel")),
            )
        })
    }

    fn top(&self) -> El {
        let s = &self.state.settings;
        let compact = self.state.compact_tabs();
        let empty = self.hot == Some(Part::Empty);
        let strip = !empty || s.show_tab_strip_when_empty;
        let connected = self.state.connected_tabs() && strip;
        let titlebar = row()
            .w_full()
            .gap(space::S2)
            .px(space::S2)
            .pt(space::S2)
            .child(self.lights().h(space::S6))
            .children((compact || !strip).then(|| self.address().grow(1.0)))
            .children((!empty).then(|| self.pins()))
            .children(strip.then(|| self.tabs()))
            .children((!empty).then(|| self.new_tab()));
        let mut toolbar = col()
            .w_full()
            .padding(space::S2)
            .gap(space::S1)
            .children((strip && !compact).then(|| self.address()))
            .children(self.bookmarks());
        let mut page = self.page();
        if connected {
            toolbar = toolbar.fill(self.theme.opaque_tab());
        } else {
            page = page.px(space::S2).pb(space::S2);
        }
        col().child(titlebar).child(toolbar).child(page)
    }
}

fn dot(color: Color) -> El {
    el().size(11.0, 11.0).radius(space::S1 / 2.0).fill(color)
}
