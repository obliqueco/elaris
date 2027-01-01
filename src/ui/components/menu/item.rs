// SPDX-License-Identifier: GPL-3.0-only

//! One menu row: its icon slot, label, tick, hover and press.

use std::rc::Rc;

use elaris_ui::tok::type_;
use elaris_ui::{El, Icon, PopupItem, Side, Tx, el, icon, text};

use super::{Entry, highlight};
use crate::app::AppState;
use crate::ui::theme::{self, MenuStyle};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Slot {
    None,
    Icon,
    Check,
}

impl Slot {
    pub(super) fn for_entries(entries: &[Entry], style: MenuStyle<'_>) -> Self {
        let mut slot = Self::None;
        for entry in entries {
            if let Entry::Item(item) = entry {
                if item.has_glyph() {
                    return Self::Icon;
                }
                if style.context && item.checked.is_some() {
                    slot = Self::Check;
                }
            }
            if matches!(entry, Entry::Submenu(nested) if nested.icon.is_some()) {
                return Self::Icon;
            }
        }
        slot
    }
}

/// What choosing a row does. Shared so a native menu can run it after the platform reports the pick.
pub(crate) type Select = Rc<dyn Fn(&mut AppState, &mut Tx)>;

pub(crate) struct MenuItem {
    pub(super) label: String,
    label_width: Option<LabelWidth>,
    description: Option<&'static str>,
    icon: Option<&'static Icon>,
    lead: Option<El>,
    checked: Option<bool>,
    leading_check: bool,
    disabled: bool,
    /// The keys that do the same, shown at the trailing edge, such as "⌘D".
    shortcut: Option<String>,
    /// The same binding as an AppKit key equivalent on native context menus.
    key_equivalent: Option<elaris_ui::Shortcut>,
    /// Muted text in the shortcut's place, such as a count. Native menus put it after the label.
    hint: Option<String>,
    /// Ends the row in the arrow a submenu's row has.
    opens: bool,
    /// Extra space before the icon slot, for a row nested under the row above.
    indent: f32,
    select: Option<Select>,
}

enum LabelWidth {
    AtMost(f32),
    Preferred(f32),
}

impl MenuItem {
    pub(crate) fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            label_width: None,
            description: None,
            icon: None,
            lead: None,
            checked: None,
            leading_check: false,
            disabled: false,
            shortcut: None,
            key_equivalent: None,
            hint: None,
            opens: false,
            indent: 0.0,
            select: None,
        }
    }

    pub(crate) fn label_limit(mut self, width: f32) -> Self {
        self.label_width = Some(LabelWidth::AtMost(width));
        self
    }

    pub(crate) fn label_width(mut self, width: f32) -> Self {
        self.label_width = Some(LabelWidth::Preferred(width));
        self
    }

    pub(crate) fn description(mut self, description: &'static str) -> Self {
        self.description = Some(description);
        self
    }

    /// The keys that do the same, shown at the trailing edge.
    /// Shows the chord that runs `shortcut` now, if it has one.
    pub(crate) fn shortcut_of(self, shortcut: crate::shortcuts::Shortcut) -> Self {
        self.chord(shortcut.binding().map(|binding| binding.chord))
    }

    /// Shows the system's own key for an edit `command`, such as "Copy".
    pub(crate) fn edit_shortcut(self, command: &str) -> Self {
        self.chord(crate::shortcuts::reserved_chord(command))
    }

    fn chord(mut self, chord: Option<elaris_core::keybindings::Chord>) -> Self {
        self.shortcut = chord.map(crate::shortcuts::chord_label);
        self.key_equivalent = chord.and_then(key_equivalent);
        self
    }

    /// [`Self::shortcut_of`] while `same` holds: pressing `shortcut` now runs this row's command on
    /// this row's target. Most shortcuts act on the active tab, which a context menu may not be for.
    pub(crate) fn shortcut_if(self, same: bool, shortcut: crate::shortcuts::Shortcut) -> Self {
        if same {
            self.shortcut_of(shortcut)
        } else {
            self
        }
    }

    /// Muted text at the trailing edge, in the shortcut's place, such as a count.
    pub(crate) fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Marks a row that opens another list in the same menu, as a submenu's row is marked.
    pub(crate) fn opens(mut self) -> Self {
        self.opens = true;
        self
    }

    fn has_glyph(&self) -> bool {
        self.icon.is_some() || self.lead.is_some()
    }

    /// Nests the row `levels` steps under the rows above it, as a tree does.
    pub(crate) fn indent(mut self, levels: usize) -> Self {
        self.indent = levels as f32 * theme::MENU_INDENT;
        self
    }

    /// A static icon before the label.
    pub(crate) fn icon(mut self, icon: &'static Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Anything before the label, such as a search engine's mark.
    pub(crate) fn lead(mut self, lead: El) -> Self {
        self.lead = Some(lead);
        self
    }

    /// A checkmark row: shows a tick when `on`.
    pub(crate) fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }

    pub(crate) fn checked_before_icon(mut self, on: bool) -> Self {
        self.leading_check = true;
        self.checked(on)
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn on_select(mut self, select: impl Fn(&mut AppState) + 'static) -> Self {
        self.select = Some(Rc::new(move |state, _| select(state)));
        self
    }

    pub(crate) fn on_select_tx(
        mut self,
        select: impl Fn(&mut AppState, &mut Tx) + 'static,
    ) -> Self {
        self.select = Some(Rc::new(select));
        self
    }

    /// The row as a platform menu shows it, under `id`.
    pub(super) fn popup_item(&self, id: String) -> PopupItem {
        // Platform menus draw no indent, so a nested row leads with spaces instead.
        let levels = (self.indent / theme::MENU_INDENT).round() as usize;
        let mut title = format!("{}{}", "   ".repeat(levels), self.label);
        if let Some(hint) = &self.hint {
            title = format!("{title} ({hint})");
        }
        let item = PopupItem::new(id, title)
            .enabled(!self.disabled)
            .checked(self.checked == Some(true));
        let item = match self.description {
            Some(description) => item.accessibility_label(format!("{}, {description}", self.label)),
            None => item,
        };
        let item = match self.icon.and_then(native_symbol) {
            Some(symbol) => item.symbol(symbol),
            None => item,
        };
        match self.key_equivalent.clone() {
            Some(shortcut) => item.key_equivalent(shortcut),
            None => item,
        }
    }

    /// What choosing the row does, unless it is disabled.
    pub(super) fn selection(&self) -> Option<Select> {
        self.select.clone().filter(|_| !self.disabled)
    }

    pub(crate) fn quick_button(self, title: &'static str, style: MenuStyle<'_>) -> El {
        let select = self.selection();
        let mut button =
            super::quick_button(title, self.icon.expect("quick actions have icons"), style)
                .key(format!("tab-action-{title}"))
                .label(self.label)
                .role("menuitem")
                .disabled(self.disabled)
                .focusable(!self.disabled);
        if let Some(keys) = self.shortcut {
            button = button.shortcut_hint(keys);
        }
        if let Some(select) = select {
            button.on_press_tx(move |state: &mut AppState, tx| select(state, tx))
        } else {
            button.opacity(style.theme.disabled_opacity)
        }
    }

    pub(super) fn build(
        self,
        key: &str,
        index: usize,
        (delay, side): (f32, Side),
        slot: Slot,
        state: &AppState,
        style: MenuStyle<'_>,
    ) -> El {
        let theme = style.theme;
        let reduced = state.reduced_motion();
        let owner = format!("{key}-item{index}");
        let disabled = self.disabled;
        let mut entry = super::menu_row(style)
            .key(owner.clone())
            .role(if self.checked.is_some() {
                "menuitemcheckbox"
            } else {
                "menuitem"
            })
            .label(self.label.clone())
            .pl(style.row_padding + self.indent)
            .radius(style.row_radius())
            .continuous_corners()
            .hover(style.hover)
            .press(style.press)
            .focus_highlight(style.focus)
            .focusable(!disabled)
            .focus_selected(self.checked == Some(true))
            .disabled(disabled)
            .enter_delay(if reduced { 0.0 } else { delay })
            .transition(theme::overlay_row_transition(reduced, side))
            .animated_changes();
        if let Some(description) = self.description {
            entry = entry.description_static(description);
        }
        if disabled {
            entry = entry.opacity(theme.disabled_opacity);
        }
        let row = owner.clone();
        entry = entry.on_hover_change(move |state: &mut AppState, inside, tx| {
            highlight::hover_row(state, &row, inside, tx);
        });

        let ink = if disabled {
            theme.text_muted
        } else {
            style.text
        };
        let tick = |on: bool| {
            el().key(format!("{key}-{index}-tick"))
                .size(theme::MENU_ICON, theme::MENU_ICON)
                .center()
                .a11y_hidden()
                .children(on.then(|| {
                    let color = if self.leading_check {
                        theme.text_muted
                    } else {
                        style.accent_ink()
                    };
                    icon(&crate::ui::icons::CHECK, theme::MENU_ICON).color(color)
                }))
        };
        if self.leading_check {
            entry = entry.child(tick(self.checked == Some(true)));
        }
        // A ticked row without an icon of its own shows the tick in the slot.
        let tick_in_slot = match slot {
            Slot::None => false,
            Slot::Check => true,
            Slot::Icon => !self.has_glyph() && !self.leading_check,
        };
        if slot != Slot::None {
            let glyph = match (self.lead, self.icon) {
                (Some(lead), _) => Some(lead),
                (None, Some(icon_glyph)) => {
                    Some(icon(icon_glyph, theme::MENU_ICON).color(theme.icon))
                }
                (None, None) if tick_in_slot && self.checked == Some(true) => {
                    Some(icon(&crate::ui::icons::CHECK, theme::MENU_ICON).color(theme.text_muted))
                }
                (None, None) => None,
            };
            entry = entry.child(
                el().key(format!("{key}-{index}-slot"))
                    .size(theme::MENU_ICON, theme::MENU_ICON)
                    .center()
                    .a11y_hidden()
                    .children(glyph),
            );
        }
        let label = match self.label_width {
            Some(LabelWidth::AtMost(width)) => text(self.label).max_w(width).truncate().shrink(),
            Some(LabelWidth::Preferred(width)) => text(self.label.clone())
                .w(width)
                .min_w(0.0)
                .truncate()
                .help_when_truncated(self.label)
                .shrink(),
            None => text(self.label),
        };
        entry = entry.child(
            label
                .font(type_::BODY)
                .color(ink)
                .single_line()
                .a11y_hidden(),
        );
        if let Some(keys) = &self.shortcut {
            entry = entry.shortcut_hint(keys);
        }
        if let Some(keys) = self.shortcut.or(self.hint) {
            entry = entry
                .child(el().grow(1.0).min_w(theme::MENU_SHORTCUT_GAP))
                .child(
                    text(keys)
                        .font(type_::LABEL)
                        .color(theme.text_muted)
                        .single_line()
                        .truncate()
                        .shrink()
                        .a11y_hidden(),
                );
        }
        if let Some(on) = self.checked {
            entry = entry.checked(on);
        }
        if let Some(on) = self
            .checked
            .filter(|_| !self.leading_check && !tick_in_slot)
        {
            // A growing label measures as no width, so the panel could not widen to it; a spacer
            // pushes the tick to the trailing edge instead.
            entry = entry.child(el().grow(1.0)).child(tick(on));
        }
        if self.opens {
            entry = entry.child(el().grow(1.0)).child(
                icon(&crate::ui::icons::CHEVRON_RIGHT, theme::MENU_ICON)
                    .color(theme.text_muted)
                    .a11y_hidden(),
            );
        }
        match self.select {
            Some(select) if !disabled => {
                entry.on_press_tx(move |state: &mut AppState, tx: &mut Tx| select(state, tx))
            }
            _ => entry,
        }
    }
}

/// SF Symbols are intentionally mapped here rather than using the Rune icon name directly. The
/// browser icons use semantic names for their vector artwork, while AppKit expects its own symbol
/// catalogue for native menu images.
fn native_symbol(icon: &'static Icon) -> Option<&'static str> {
    Some(match icon.name {
        "external-link" => "arrow.up.right",
        "arrow-up-right-square" => "rectangle.portrait.and.arrow.forward",
        "download" => "arrow.down.circle",
        "copy" => "doc.on.doc",
        "link" => "link",
        "search" => "magnifyingglass",
        "back" => "chevron.backward",
        "forward" => "chevron.forward",
        "reload" => "arrow.clockwise",
        "pause" => "pause",
        "play" => "play",
        "volume-x" => "speaker.slash",
        "folder" => "folder",
        "star" | "star-filled" => "star",
        "history" => "clock.arrow.circlepath",
        "close" => "xmark",
        "files" => "plus.square.on.square",
        "plus" => "plus",
        "lock" => "lock",
        "translate" => "character.book.closed",
        "info" => "info.circle",
        "bookmarks-grid" | "grid" => "square.grid.2x2",
        "planet" | "globe" => "globe",
        "flask" => "flask",
        "graduation" => "graduationcap",
        "pizza" => "fork.knife",
        "person" => "person",
        "location" => "mappin",
        "palette" => "paintpalette",
        "camera" => "camera",
        "sun" => "sun.max",
        "moon" => "moon",
        "dice" => "die.face.5",
        "keyboard" => "keyboard",
        "microphone" => "mic",
        "activity" => "gauge.with.dots.needle.33percent",
        "layers" => "square.3.layers.3d",
        "layout-columns" => "rectangle.split.2x1",
        "sidebar" => "sidebar.left",
        "extension" => "puzzlepiece.extension",
        "extension-pin" => "pin",
        "extension-pin-filled" => "pin.fill",
        "bed" => "bed.double",
        "chevron-down" => "chevron.down",
        "chevron-up" => "chevron.up",
        "cut" => "scissors",
        "edit" => "pencil",
        "eye" => "eye",
        "feedback" => "exclamationmark.bubble",
        "folder-book" => "book",
        "folder-code" => "chevron.left.forwardslash.chevron.right",
        "folder-heart" => "heart",
        "folder-minus" => "folder.badge.minus",
        "folder-plus" => "folder.badge.plus",
        "full-page" => "arrow.up.and.down",
        "gauge" => "speedometer",
        "inspect" => "scope",
        "paste" => "doc.on.clipboard",
        "picture-in-picture" => "pip",
        "reload-fresh" => "arrow.triangle.2.circlepath",
        "return" => "arrow.uturn.backward",
        "select-all" => "rectangle.dashed",
        "settings-3" => "gearshape",
        "sliders" => "slider.horizontal.3",
        "sort" => "arrow.up.arrow.down",
        "swap" => "arrow.left.arrow.right",
        "title" => "textformat",
        "trash" => "trash",
        "volume-1" => "speaker.wave.1",
        _ => return None,
    })
}

/// The current binding in the UI framework's native menu representation.
pub(super) fn key_equivalent(
    chord: elaris_core::keybindings::Chord,
) -> Option<elaris_ui::Shortcut> {
    if chord.menu {
        return chord.key_name().parse().ok();
    }
    if chord.function_number().is_some() {
        return chord.to_string().parse().ok();
    }
    let key = if chord.key == '=' {
        "equal".to_owned()
    } else {
        chord.key_name()
    };
    let shift = if chord.shift { "shift+" } else { "" };
    let option = if chord.option { "alt+" } else { "" };
    let primary = match chord {
        chord if chord.alt_only => "",
        chord if chord.control => "ctrl+",
        _ => "mod+",
    };
    format!("{primary}{option}{shift}{key}").parse().ok()
}
