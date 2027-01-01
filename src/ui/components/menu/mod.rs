// SPDX-License-Identifier: GPL-3.0-only

//! Menus, context menus and dropdowns. The panel is a rounded container with its rows inset
//! inside it, as the Settings category list is, and its hover fills are concentric with its
//! corners. Opening reveals the panel and staggers its rows from the trigger edge; an icon may play
//! its animated glyph while its row is hovered.
//!
//! The builder mirrors the subset of Rune Kit's menu the browser uses, so call sites only change
//! their import. Rune Kit draws its own surface and rows, which these must replace to animate.
//!
//! | Module | Holds |
//! |---|---|
//! | `item` | One row: icon slot, label, tick, hover and press |
//! | `surface` | The panel, its entrance, anchoring beside a trigger and dismissal |
//! | `highlight` | Tracks the hovered or focused row for animated icons |
//! | `popover`, `dropdown` | The two other surfaces built on the same panel |

mod dropdown;
mod highlight;
mod item;
mod layout;
mod native;
mod popover;
mod submenu;
mod surface;

use std::rc::Rc;

use elaris_ui::tok::type_;
use elaris_ui::{Align, El, PointerPress, Side, Stagger, Vec2, col, el, row, text};
use elaris_ui_kit::popover as kit_popover;

use crate::app::AppState;
use crate::ui::theme::{self, MenuStyle, Theme};

pub(crate) use dropdown::Dropdown;
pub(crate) use highlight::poll as poll_highlight;
pub(crate) use item::MenuItem;
pub(crate) use layout::{layout_presets, layout_tools};
pub(crate) use native::{NativeMenus, enabled as native_menus, present as present_native};
#[cfg(test)]
pub(crate) use native::{forced as with_native, queued as queued_native, row_id as native_row};
pub(crate) use popover::Popover;
#[cfg(test)]
pub(crate) use submenu::open_titled as open_submenu;
use surface::Anchored;
#[cfg(not(elaris_ui = "macos"))]
pub(crate) use surface::origin;
pub(crate) use surface::{dismissal, reveal, surface};

/// Applies a stored handler to a row or panel. Keeps the state type out of [`Menu`] and
/// [`MenuItem`], which take closures over any state.
pub(crate) type Apply = Box<dyn FnOnce(El) -> El>;

/// Closes a menu, as pressing outside it or choosing a row does.
type Close = Rc<dyn Fn(&mut AppState)>;

/// Whether the state still has a menu open, rather than none or another.
type Current = Rc<dyn Fn(&AppState) -> bool>;

pub(crate) struct Menu {
    key: String,
    trigger: Option<El>,
    entries: Vec<Entry>,
    open: bool,
    context_style: bool,
    /// The window point a context menu opens at. Otherwise the menu opens beside its trigger.
    at: Option<(f32, f32)>,
    /// The window height, used to choose which side a point-anchored menu opens on.
    window_height: Option<f32>,
    side: Side,
    align: Align,
    min_width: f32,
    fixed_width: bool,
    picker: bool,
    /// The scrim behind an open menu, and the Escape handler for its panel.
    dismiss: Option<(El, Apply)>,
    close: Option<Close>,
    /// Set when the platform draws the menu where it has one. See [`Menu::native`].
    native: Option<Current>,
    /// The band above the rows, and what leads the rows inside the body card below it.
    header: Option<Header>,
    /// What keyboard focus returns to when the menu closes. See [`Menu::focus_return`].
    return_to: Option<String>,
    /// A field above the rows that stays put while they scroll, such as a search field.
    search: Option<El>,
}

pub(crate) enum Entry {
    Item(Box<MenuItem>),
    Control(Box<El>, f32),
    Separator,
    /// A muted heading over the rows after it, stepped in by its levels.
    Label(String, usize),
    Submenu(Box<Submenu>),
}

/// A row that opens a panel of its own beside the menu, with its own rows and, for a long list,
/// a field above them that stays put while they scroll.
/// The rows under a menu's search field. Its Down key focuses this, which lands on the first
/// row that can be picked.
pub(crate) const SEARCH_RESULTS: &str = "menu-search-results";

pub(crate) struct Submenu {
    title: String,
    icon: Option<&'static elaris_ui::Icon>,
    entries: Vec<Entry>,
    search: Option<El>,
}

impl Submenu {
    pub(crate) fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            icon: None,
            entries: Vec::new(),
            search: None,
        }
    }

    pub(crate) fn icon(mut self, glyph: &'static elaris_ui::Icon) -> Self {
        self.icon = Some(glyph);
        self
    }

    pub(crate) fn group_label(mut self, title: &str) -> Self {
        self.entries.push(Entry::Label(title.into(), 0));
        self
    }

    pub(crate) fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(Entry::Item(Box::new(item)));
        self
    }

    pub(crate) fn items(self, items: impl IntoIterator<Item = MenuItem>) -> Self {
        items.into_iter().fold(self, Self::item)
    }

    /// A row that opens a further panel. Only a platform menu shows more than one level, so a
    /// window menu's rows inside it are not reachable.
    pub(crate) fn nested(mut self, submenu: Submenu) -> Self {
        self.entries.push(Entry::Submenu(Box::new(submenu)));
        self
    }

    pub(crate) fn separator(mut self) -> Self {
        self.entries.push(Entry::Separator);
        self
    }

    /// A field above the rows, such as a search field, that stays put while they scroll.
    pub(crate) fn search(mut self, field: El) -> Self {
        self.search = Some(field);
        self
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn entries(&self) -> &[Entry] {
        &self.entries
    }
}

/// A menu at a window point, such as where a secondary press landed. Clear the point in
/// `on_close` and in item handlers.
pub(crate) fn context_menu(
    key: impl Into<String>,
    trigger: El,
    point: Option<PointerPress>,
    window_height: f32,
) -> Menu {
    let menu = Menu::new(key)
        .trigger(trigger)
        .open(point.is_some())
        .window_height(window_height);
    match point {
        Some(point) => menu.context_style().at(point.x, point.y),
        None => menu,
    }
}

impl Menu {
    pub(crate) fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            trigger: None,
            entries: Vec::new(),
            open: false,
            context_style: false,
            at: None,
            window_height: None,
            side: Side::Bottom,
            align: Align::Start,
            min_width: theme::MENU_MIN_WIDTH,
            fixed_width: false,
            picker: false,
            dismiss: None,
            close: None,
            native: None,
            header: None,
            return_to: None,
            search: None,
        }
    }

    pub(crate) fn trigger(mut self, trigger: El) -> Self {
        self.trigger = Some(trigger);
        self
    }

    pub(crate) fn context_style(mut self) -> Self {
        self.context_style = true;
        self
    }

    pub(crate) fn control(mut self, control: El, height: f32) -> Self {
        self.entries
            .push(Entry::Control(Box::new(control.h(height)), height));
        self
    }

    pub(crate) fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(Entry::Item(Box::new(item)));
        self
    }

    pub(crate) fn separator(mut self) -> Self {
        self.entries.push(Entry::Separator);
        self
    }

    pub(crate) fn submenu(
        self,
        title: impl Into<String>,
        items: impl IntoIterator<Item = MenuItem>,
    ) -> Self {
        self.nested(Submenu::new(title).items(items))
    }

    pub(crate) fn nested(mut self, submenu: Submenu) -> Self {
        self.entries.push(Entry::Submenu(Box::new(submenu)));
        self
    }

    pub(crate) fn inline(mut self, submenu: Submenu) -> Self {
        self.entries.extend(submenu.entries);
        self
    }

    pub(crate) fn group_label(self, label: impl Into<String>) -> Self {
        self.nested_label(label, 0)
    }

    /// A group label stepped in by `levels`, as [`MenuItem::indent`] steps in a row.
    pub(crate) fn nested_label(mut self, label: impl Into<String>, levels: usize) -> Self {
        self.entries.push(Entry::Label(label.into(), levels));
        self
    }

    /// Puts `band` above the rows on the panel itself, and the rows in a raised card led by
    /// `lead`, as the page menu's title and navigation buttons are.
    pub(crate) fn header(mut self, band: El, lead: Option<El>, height: f32) -> Self {
        self.header = Some(Header { band, lead, height });
        self
    }

    pub(crate) fn search(mut self, field: El) -> Self {
        self.search = Some(field);
        self
    }

    pub(crate) fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Which side of the trigger the menu opens on, and how it aligns along that side. It flips
    /// when it doesn't fit.
    pub(crate) fn placement(mut self, side: Side, align: Align) -> Self {
        self.side = side;
        self.align = align;
        self
    }

    pub(crate) fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }

    pub(crate) fn fixed_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self.fixed_width = true;
        self
    }

    pub(crate) fn at(mut self, x: f32, y: f32) -> Self {
        self.at = Some((x, y));
        self
    }

    fn window_height(mut self, height: f32) -> Self {
        self.window_height = Some(height);
        self
    }

    /// Pressing outside the menu, or pressing Escape while it has focus, calls `close`.
    pub(crate) fn on_close(mut self, close: impl Fn(&mut AppState) + Clone + 'static) -> Self {
        let close = move |state: &mut AppState| {
            state.open_menu_submenu = None;
            close(state);
        };
        self.dismiss = Some(dismissal(&self.key, close.clone()));
        self.close = Some(Rc::new(close));
        self
    }

    /// Returns focus to the element keyed `key` when the menu closes with focus inside it, in
    /// place of the trigger. A context menu's trigger is empty, so it names what opened it.
    pub(crate) fn focus_return(mut self, key: impl Into<String>) -> Self {
        self.return_to = Some(key.into());
        self
    }

    /// Lets the platform draw this menu, when it opens at a point and the platform has menus of
    /// its own. Give it `on_close`, which the platform menu runs when it is dismissed.
    ///
    /// The platform menu can answer after the state it was built from has moved on. `current` says
    /// whether this very menu is still the open one; its rows and `on_close` only run while it is.
    pub(crate) fn native(mut self, current: impl Fn(&AppState) -> bool + 'static) -> Self {
        self.native = Some(Rc::new(current));
        self
    }

    /// Adds the menu to `layer` when open and returns the trigger in its place.
    pub(crate) fn build(self, state: &AppState, theme: &Theme, layer: &mut Vec<El>) -> El {
        let mut style = theme.menu_style(self.context_style);
        if !style.context {
            style = style.with_radius(surface::menu_radius(state));
        }
        self.build_styled(state, style, layer)
    }

    pub(crate) fn build_styled(
        mut self,
        state: &AppState,
        style: MenuStyle<'_>,
        layer: &mut Vec<El>,
    ) -> El {
        if let (Some(current), true, Some(at)) =
            (self.native.take(), native::enabled(state), self.at)
        {
            if self.open {
                let menus = &state.native_menus;
                native::request(menus, &self.entries, at, self.close.take(), current);
            }
            return self.trigger.take().unwrap_or_else(el);
        }
        if let (Some((_, y)), Some(window_height)) = (self.at, self.window_height) {
            self.side = self.point_side(y, window_height, style);
        }
        let mut entries = std::mem::take(&mut self.entries);
        let submenu = self
            .open
            .then(|| submenu::active(state, &self.key, &mut entries))
            .flatten();
        let key = self.key.clone();
        let min_width = self.min_width;
        let fixed_width = self.fixed_width;
        let picker = self.picker;
        let side = self.side;
        let header = self.header.take();
        let mut flyout_style = style;
        if header.is_some() {
            flyout_style.submenu_gap += style.inset;
        }
        let search = self.search.take();
        let trigger = self.anchored().attach(layer, |origin| {
            let panel = panel(
                entries,
                (header, search),
                &key,
                min_width,
                state,
                style,
                (origin, side),
            );
            let panel = if picker {
                panel
                    .clip_rounded(style.radius)
                    .transition(surface::picker_reveal(state.reduced_motion()))
            } else {
                panel
            };
            highlight::track(if fixed_width {
                panel.w(min_width)
            } else {
                panel
            })
        });
        layer.extend(
            submenu.map(|(index, items)| submenu::panel(&key, index, items, state, flyout_style)),
        );
        trigger
    }

    /// Matches Rune's fit placement: keep the preferred bottom side when it fits, otherwise use
    /// the top when it fits, then use whichever side has more room for a scrolling menu.
    fn point_side(&self, y: f32, window_height: f32, style: MenuStyle<'_>) -> Side {
        let row_height = |label: &str| {
            let (_, line) = elaris_ui::text::measure(label, &[], style.label_font(), None);
            style.row_height.max(line + 2.0 * style.separator_gap)
        };
        let rows_height: f32 = self
            .entries
            .iter()
            .map(|entry| match entry {
                Entry::Control(_, height) => *height,
                Entry::Separator => 1.0 + 2.0 * style.separator_gap,
                Entry::Item(item) => row_height(&item.label),
                Entry::Label(_, _) if style.context => theme::MENU_ROW_HEIGHT,
                Entry::Label(label, _) => row_height(label),
                Entry::Submenu(submenu) => row_height(&submenu.title),
            })
            .sum();
        let header_height = self.header.as_ref().map_or(0.0, |header| {
            header.height + theme::MENU_BODY_BOTTOM_GAP + 2.0 * style.inset
        });
        let (rows_height, search_height) = if self.search.is_some() {
            (
                rows_height.min(theme::MENU_SEARCH_ROWS * style.row_height),
                theme::FIELD_HEIGHT + style.inset,
            )
        } else {
            (rows_height, 0.0)
        };
        let height = rows_height + header_height + search_height + 2.0 * style.inset;
        let above = (y - theme::MENU_WINDOW_MARGIN).max(0.0);
        let below = (window_height - y - theme::MENU_WINDOW_MARGIN).max(0.0);
        if height <= below || (height > above && below >= above) {
            Side::Bottom
        } else {
            Side::Top
        }
    }

    fn anchored(&mut self) -> Anchored {
        Anchored {
            picker: self.picker,
            key: self.key.clone(),
            trigger: self.trigger.take(),
            open: self.open,
            at: self.at.map(|(x, y)| ([x, y, 0.0, 0.0], 0.0)),
            side: self.side,
            align: self.align,
            dismiss: self.dismiss.take(),
            return_to: self.return_to.take(),
        }
    }
}

pub(crate) fn quick_button(
    title: &'static str,
    glyph: &'static elaris_ui::Icon,
    style: MenuStyle<'_>,
) -> El {
    let theme = style.theme;
    row()
        .role("button")
        .center()
        .grow(1.0)
        .gap(theme::MENU_GAP)
        .radius(style.row_radius())
        .continuous_corners()
        .fill(theme.overlay_control.mix(theme.text, 0.16))
        .hover(style.hover)
        .press(style.press)
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .child(
            elaris_ui::icon(glyph, theme::ICON)
                .color(theme.icon)
                .a11y_hidden(),
        )
        .child(
            text(title)
                .font(type_::TITLE)
                .color(style.text)
                .single_line()
                .a11y_hidden(),
        )
}

struct Header {
    band: El,
    lead: Option<El>,
    height: f32,
}

/// Keep the same clearance around labels when a font needs a taller line box.
fn menu_row(style: MenuStyle<'_>) -> El {
    row()
        .min_h(style.row_height)
        .px(style.row_padding)
        .py(style.separator_gap)
        .gap(if style.context {
            style.row_padding
        } else {
            theme::MENU_ICON_GAP
        })
        .center_y()
}

/// The rows' panel: a rounded container whose content sits inset inside it, under the header
/// and the search field when the menu has them.
fn panel(
    entries: Vec<Entry>,
    (header, search): (Option<Header>, Option<El>),
    key: &str,
    min_width: f32,
    state: &AppState,
    style: MenuStyle<'_>,
    placement: (Vec2, Side),
) -> El {
    let theme = style.theme;
    let (origin, side) = placement;
    let reduced = state.reduced_motion();
    let slot = item::Slot::for_entries(&entries, style);
    let items = entries
        .iter()
        .filter(|entry| matches!(entry, Entry::Item(_)))
        .count();
    let stagger = Stagger::new(theme::OVERLAY_ROW_STAGGER).from(if side == Side::Top {
        elaris_ui::StaggerFrom::Last
    } else {
        elaris_ui::StaggerFrom::First
    });
    let mut rows = Vec::with_capacity(entries.len());
    let mut item_index = 0;
    for (index, entry) in entries.into_iter().enumerate() {
        rows.push(match entry {
            Entry::Control(control, _) => *control,
            Entry::Item(item) => {
                let delay = stagger
                    .delay(item_index, items)
                    .min(theme::OVERLAY_ROW_MAX_DELAY);
                item_index += 1;
                item.build(key, index, (delay, side), slot, state, style)
            }
            Entry::Separator => el()
                .key(format!("{key}-sep{index}"))
                .h(1.0)
                .my(style.separator_gap)
                .mx(style.row_padding)
                .fill(theme.separator)
                .a11y_hidden(),
            Entry::Label(label, levels) => menu_row(style)
                .min_h(if style.context {
                    theme::MENU_ROW_HEIGHT
                } else {
                    style.row_height
                })
                .py(if style.context {
                    theme::MENU_SEPARATOR_GAP
                } else {
                    style.separator_gap
                })
                .key(format!("{key}-label{index}"))
                .pl(style.row_padding + levels as f32 * theme::MENU_INDENT)
                .child(
                    text(label)
                        .font(if style.context {
                            type_::TITLE
                        } else {
                            type_::BODY
                        })
                        .single_line()
                        .color(theme.text_muted)
                        .a11y_hidden(),
                ),
            Entry::Submenu(nested) => submenu::trigger_row(key, index, &nested, slot, state, style),
        });
    }
    let rows_key = if search.is_some() {
        SEARCH_RESULTS
    } else {
        "rows"
    };
    let rows = kit_popover::fit_scroll(col().key(rows_key).items_stretch().children(rows));
    let rows = match search {
        // A searchable list can be long, so it scrolls past a few rows.
        Some(field) => col()
            .items_stretch()
            .shrink()
            .min_h(0.0)
            .gap(style.inset)
            .child(field)
            .child(rows.max_h(theme::MENU_SEARCH_ROWS * style.row_height)),
        None => rows,
    };
    let glass = theme::menu_panel_glass(state);
    let radius = style.panel_radius(header.is_some());
    let body_fill = if glass {
        theme.menu_glass(style.panel)
    } else {
        style.panel
    };
    let (fill, content) = match header {
        None => (style.panel, rows),
        Some(Header { band, lead, .. }) => (
            theme.overlay_header,
            col().items_stretch().shrink().min_h(0.0).child(band).child(
                col()
                    .key("body")
                    .items_stretch()
                    .shrink()
                    .min_h(0.0)
                    .padding(style.inset)
                    .pb(style.inset + theme::MENU_BODY_BOTTOM_GAP)
                    .radius((radius - style.inset).max(0.0))
                    .continuous_corners()
                    .fill(body_fill)
                    .children(lead)
                    .child(rows),
            ),
        ),
    };
    let panel = surface(
        key,
        "menu",
        min_width,
        radius,
        reveal(reduced, origin),
        fill,
        state,
        theme,
        content,
    );
    if !style.context {
        return panel;
    }
    panel
        .padding(style.inset)
        .outline(0.5, 0.0, theme.overlay_shadow)
}

/// Escape closes the topmost open menu, popover or dropdown. A menu that opened on a press rarely
/// holds keyboard focus, so the shortcut hook asks here before the page sees the key.
pub(crate) fn escape(state: &mut AppState) -> bool {
    if state.context_menu().is_some() {
        state.dismiss_context_menu();
    } else if state.page_menu.open() {
        state.dismiss_page_menu();
    } else if state.navigation_menu.is_some() {
        state.dismiss_navigation_menu();
    } else if state.reload_menu.is_some() {
        state.reload_menu = None;
    } else if state.zoom_menu.is_some() {
        state.zoom_menu = None;
    } else if state.pane_menu.is_some() {
        state.pane_menu = None;
    } else if state.translate_menu.is_some() {
        state.translate_menu = None;
    } else if state.bookmarks.bar_context.is_some() {
        state.bookmarks.bar_context = None;
    } else if state.bookmarks.row_menu.is_some() {
        state.bookmarks.row_menu = None;
    } else if state.bookmarks.sidebar_menu || !state.bookmarks.open_folders.is_empty() {
        state.bookmarks.sidebar_menu = false;
        state.bookmarks.open_folders.clear();
    } else if state
        .bookmarks
        .editor
        .as_ref()
        .is_some_and(|editor| editor.folder_menu_open)
    {
        if let Some(editor) = &mut state.bookmarks.editor {
            editor.folder_menu_open = false;
        }
    } else if state.bookmarks.editor.is_some() {
        state.close_bookmark_editor();
    } else if state.container_editor.is_some() {
        state.close_container_editor();
    } else if state.space_actions_menu.is_some() {
        state.space_actions_menu = None;
    } else if state.sidebar.overflow_menu_open {
        state.sidebar.overflow_menu_open = false;
    } else if state.downloads_open {
        state.downloads_open = false;
    } else if state.open_dropdown.take().is_none() {
        return crate::ui::form_picker::cancel(state);
    }
    true
}
