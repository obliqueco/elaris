// SPDX-License-Identifier: GPL-3.0-only

//! Page style choices in Appearance and the layout miniatures in setup.

use elaris_core::settings::{AddressBarPosition, LayoutPreset, PageStyle, SidebarSide, TabLayout};
use elaris_ui::tok::{radius, space, type_};
use elaris_ui::{Color, El, col, el, icon, row, text};

use crate::ui::components::widgets::row_title;
use crate::ui::icons;
use crate::ui::internal::PageContext;
use crate::ui::theme::{self, Theme};

use super::entry::Entry;
use super::row::marked;

const HEIGHT: f32 = 3.0 * theme::HORIZONTAL_STRIP_HEIGHT + theme::NAV_GAP;
const INSET: f32 = theme::ROW_PADDING;

/// One choice, drawn as `sketch` over its label. `index` and `count` place it in its group for
/// assistive technology; the caller adds the press handler.
pub(super) fn option(
    theme: &Theme,
    key: String,
    label: &str,
    selected: bool,
    (index, count): (usize, usize),
    sketch: El,
) -> El {
    let radius = theme::FIELD_RADIUS + theme::SELECTED_BORDER;
    let frame = col()
        .key("frame")
        .w_full()
        .radius(radius)
        .continuous_corners()
        .padding(theme::SELECTED_BORDER)
        .border(
            theme::SELECTED_BORDER,
            if selected {
                theme.accent
            } else {
                Color::TRANSPARENT
            },
        )
        .child(sketch);
    col()
        .w(0.0)
        .grow(1.0)
        .key(key)
        .role("radio")
        .label(label)
        .checked(selected)
        .position_in_set(index + 1, count)
        .focusable(true)
        .focus_selected(selected)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .radius(radius)
        .hover(theme.hover)
        .press(theme.press)
        .gap(space::S1)
        .child(frame)
        .child(
            row().w_full().center().child(
                text(label)
                    .font(type_::LABEL)
                    .color(if selected {
                        theme.text
                    } else {
                        theme.text_muted
                    })
                    .shrink()
                    .min_w(0.0)
                    .single_line()
                    .truncate()
                    .a11y_hidden(),
            ),
        )
}

/// The choices side by side, wrapping when the pane is narrow. Tab reaches the chosen one and
/// the arrow keys pick its neighbours.
pub(super) fn group(key: &str, label: &str, options: impl IntoIterator<Item = El>) -> El {
    row()
        .key(key)
        .role("radiogroup")
        .label(label)
        .focus_group()
        .w_full()
        .gap(theme::SETTINGS_OPTION_GAP)
        .children(options)
}

pub(super) fn setting(cx: &PageContext, entry: &Entry, note: Option<&str>, options: El) -> El {
    let theme = cx.theme;
    let copy = col()
        .gap(theme::PAGE_ROW_COPY_GAP)
        .child(row_title(entry.title, theme).wrap())
        .child(
            text(entry.description)
                .font(type_::BODY)
                .color(theme.text_muted)
                .wrap(),
        )
        .children(note.map(|note| text(note).font(type_::BODY).color(theme.text_muted).wrap()));
    let inline = pane_width(cx) >= theme::PAGE_CONTENT_WIDTH;
    let content = if inline {
        row()
            .w_full()
            .gap(theme::PAGE_ROW_GAP)
            .child(copy.grow(1.0).min_w(0.0).pt(space::S1))
            .child(options.w(2.0 * theme::PAGE_LIST_MIN_WIDTH))
    } else {
        col()
            .w_full()
            .gap(theme::PAGE_ROW_PADDING)
            .child(copy.w_full())
            .child(options)
    };
    marked(cx, entry.key(), content)
}

fn pane_width(cx: &PageContext) -> f32 {
    if cx.side_nav {
        cx.width - theme::PAGE_NAV_WIDTH - space::S2
    } else {
        cx.width
    }
}

fn frame(theme: &Theme, window: El) -> El {
    el().key("sketch")
        .w_full()
        .h(HEIGHT)
        .fill(theme.hover)
        .border(1.0, theme.separator)
        .radius(radius::MD)
        .clip_rounded(radius::MD)
        .a11y_hidden()
        .child(
            window
                .fill(theme.window.alpha(1.0))
                .border(1.0, theme.separator),
        )
}

fn controls(theme: &Theme, size: f32) -> El {
    row().center().gap(size / 2.0).children((0..3).map(|_| {
        el().size(size, size)
            .radius(size / 2.0)
            .fill(theme.window_control)
    }))
}

fn below_toolbar(theme: &Theme, style: PageStyle) -> El {
    let card = style == PageStyle::Card;
    col()
        .w_full()
        .h(0.0)
        .grow(1.0)
        .padding(if card { space::S1 } else { 0.0 })
        .child(
            el().w_full()
                .h_full()
                .fill(theme.page)
                .radius(if card { radius::MD } else { 0.0 }),
        )
}

fn mini_address(theme: &Theme) -> El {
    row()
        .h(space::S3)
        .center_y()
        .px(space::S1)
        .radius(radius::SM)
        .fill(theme.opaque_tab())
        .child(icon(&icons::SEARCH, space::S2).color(theme.icon))
}

fn mini_tab(theme: &Theme, active: bool) -> El {
    row()
        .h(space::S3)
        .center_y()
        .px(space::S1)
        .gap(space::S1)
        .radius(space::S1)
        .fill(if active {
            theme.accent.alpha(theme::PAGE_HIGHLIGHT_ALPHA)
        } else {
            theme.hover
        })
        .child(
            el().size(space::S1, space::S1)
                .radius(space::S1)
                .fill(if active {
                    theme.accent
                } else {
                    theme.control_border
                }),
        )
        .child(el().h(space::S1 / 2.0).grow(1.0).fill(theme.control_border))
}

fn mini_window(theme: &Theme, body: El) -> El {
    frame(
        theme,
        body.pin(Some(INSET), Some(INSET), Some(INSET), Some(INSET))
            .padding(space::S1)
            .radius(radius::SM),
    )
}

fn mini_sidebar(
    theme: &Theme,
    side: SidebarSide,
    address: AddressBarPosition,
    style: PageStyle,
    tabs: El,
) -> El {
    let rail = col()
        .w(2.0 * space::S6)
        .gap(space::S1)
        .child(controls(theme, space::S1).h(space::S3))
        .children((address == AddressBarPosition::Sidebar).then(|| mini_address(theme)))
        .child(tabs);
    let content = col()
        .w(0.0)
        .grow(1.0)
        .children((address == AddressBarPosition::CompactToolbar).then(|| mini_address(theme)))
        .child(below_toolbar(theme, style));
    let columns = match side {
        SidebarSide::Left => [rail, content],
        SidebarSide::Right => [content, rail],
    };
    mini_window(
        theme,
        col()
            .children((address == AddressBarPosition::Toolbar).then(|| mini_address(theme)))
            .child(row().grow(1.0).h(0.0).gap(space::S1).children(columns)),
    )
}

fn tabs(theme: &Theme) -> El {
    col()
        .gap(space::S1)
        .children([true, false, false].map(|active| mini_tab(theme, active)))
}

pub(in crate::ui) fn layout_sketch(
    theme: &Theme,
    preset: &LayoutPreset,
    side: SidebarSide,
    style: PageStyle,
) -> El {
    match preset.tab_layout {
        TabLayout::Vertical => mini_sidebar(theme, side, preset.address_bar, style, tabs(theme)),
        TabLayout::Horizontal => {
            let strip = row()
                .center_y()
                .gap(space::S1)
                .child(controls(theme, space::S1).h(space::S3));
            let mut window = col().gap(space::S1);
            if preset.show_tab_strip_when_empty {
                window = window
                    .child(
                        strip
                            .child(mini_tab(theme, true).grow(1.0))
                            .child(mini_tab(theme, false).grow(1.0)),
                    )
                    .child(mini_address(theme));
            } else {
                window = window.child(
                    strip
                        .children(
                            preset
                                .compact_tabs
                                .then(|| mini_tab(theme, true).w(space::S6)),
                        )
                        .child(mini_address(theme).grow(1.0)),
                );
            }
            mini_window(theme, window.child(below_toolbar(theme, style)))
        }
    }
}

pub(super) fn page_style_sketch(theme: &Theme, style: PageStyle) -> El {
    mini_sidebar(
        theme,
        SidebarSide::Left,
        AddressBarPosition::Sidebar,
        style,
        tabs(theme),
    )
}
