// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::type_;
use elaris_ui::{Align, El, PopupItem, PopupMenu, Side, icon, row, text};

use super::{Menu, MenuItem};
use crate::app::AppState;
use crate::ui::theme::{self, Theme};

type Lead<T> = fn(&AppState, &Theme, &T) -> Option<El>;

enum FieldStyle {
    Outlined,
    Filled,
    Pill(f32),
}

/// A dropdown: a field showing the current choice, which opens a menu of every choice with the
/// current one ticked.
pub(crate) struct Dropdown<T> {
    key: &'static str,
    label: String,
    width: Option<f32>,
    style: FieldStyle,
    current: Option<T>,
    options: Vec<(T, String)>,
    separator: Option<usize>,
    on_open: Option<fn(&mut AppState, &mut elaris_ui::Tx)>,
    choose: Option<fn(&mut AppState, T)>,
    search: Option<El>,
    lead: Option<Lead<T>>,
}

impl<T: Clone + PartialEq + 'static> Dropdown<T> {
    pub(crate) fn new(key: &'static str, label: impl Into<String>) -> Self {
        Self {
            key,
            label: label.into(),
            width: None,
            style: FieldStyle::Outlined,
            current: None,
            options: Vec::new(),
            separator: None,
            on_open: None,
            choose: None,
            search: None,
            lead: None,
        }
    }

    pub(crate) fn options<L: Into<String>>(
        mut self,
        options: impl IntoIterator<Item = (T, L)>,
    ) -> Self {
        self.options = options
            .into_iter()
            .map(|(value, label)| (value, label.into()))
            .collect();
        self
    }

    pub(crate) fn separate_option(mut self, value: T, label: &str) -> Self {
        if !self.options.is_empty() {
            self.separator = Some(self.options.len());
        }
        self.options.push((value, label.into()));
        self
    }

    /// How wide the closed control is, where a page's usual width does not fit.
    pub(crate) fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub(crate) fn lead(mut self, lead: Lead<T>) -> Self {
        self.lead = Some(lead);
        self
    }

    pub(crate) fn pill(mut self, height: f32) -> Self {
        self.style = FieldStyle::Pill(height);
        self
    }

    pub(crate) fn setting(key: &'static str, label: impl Into<String>) -> Self {
        Self {
            style: FieldStyle::Filled,
            ..Self::new(key, label)
        }
    }

    pub(crate) fn current(mut self, current: T) -> Self {
        self.current = Some(current);
        self
    }

    pub(crate) fn on_open(mut self, on_open: fn(&mut AppState, &mut elaris_ui::Tx)) -> Self {
        self.on_open = Some(on_open);
        self
    }

    pub(crate) fn search(mut self, field: El) -> Self {
        self.search = Some(field);
        self
    }

    pub(crate) fn on_choose(mut self, choose: fn(&mut AppState, T)) -> Self {
        self.choose = Some(choose);
        self
    }

    fn control_width(&self, theme: &Theme) -> f32 {
        self.width
            .unwrap_or_else(|| theme.widen(theme::PAGE_CONTROL_WIDTH))
    }

    fn field(&self, state: &AppState, theme: &Theme) -> El {
        let open = state.open_dropdown == Some(self.key);
        let shown = self
            .options
            .iter()
            .find(|(value, _)| Some(value) == self.current.as_ref())
            .map_or("", |(_, label)| label.as_str());
        let field = match self.style {
            FieldStyle::Pill(height) => row().h(height).px(10.0).radius(height / 2.0).fill(
                theme
                    .dialog_well()
                    .mix(theme.text, if theme.dark { 0.02 } else { 0.07 }),
            ),
            FieldStyle::Filled => row()
                .h(theme::ACTION_HEIGHT)
                .px(theme::FIELD_PADDING)
                .radius(theme::FIELD_RADIUS)
                .continuous_corners()
                .fill(theme.overlay_control)
                .border(1.0, if open { theme.focus } else { theme.separator }),
            FieldStyle::Outlined => row()
                .h(theme::FIELD_HEIGHT)
                .px(theme::FIELD_PADDING)
                .radius(theme::FIELD_RADIUS)
                .continuous_corners()
                .border(1.0, theme.control_border),
        };
        field
            .key(format!("{}-field", self.key))
            .w(self.control_width(theme))
            .gap(theme::MENU_ICON_GAP)
            .center_y()
            .hover(theme.hover)
            .press(theme.press)
            .focusable(true)
            .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
            .role("combobox")
            .expanded(open)
            .a11y_value(shown)
            .label(self.label.clone())
            .children(
                self.lead
                    .and_then(|lead| lead(state, theme, self.current.as_ref()?)),
            )
            .child(
                text(shown)
                    .font(type_::BODY)
                    .color(theme.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .single_line()
                    .truncate()
                    .a11y_hidden(),
            )
            .child(
                icon(&crate::ui::icons::CHEVRON_DOWN, theme::ICON)
                    .color(theme.icon)
                    .a11y_hidden(),
            )
    }

    /// A plain picker above independently hosted native material. AppKit tracks it in front of
    /// the window; it is not painted into the Metal layer beneath the glass.
    pub(crate) fn build_platform_popup(self, state: &AppState, theme: &Theme) -> El {
        debug_assert!(
            self.search.is_none(),
            "a platform picker has no search field"
        );
        let key = self.key;
        let anchor = format!("{key}-field");
        let field = self.field(state, theme);
        field.on_press_tx(move |state: &mut AppState, tx| {
            if state.open_dropdown == Some(key) {
                return;
            }
            let generation = state.open_keyed_dropdown(key);
            if let Some(on_open) = self.on_open {
                on_open(state, tx);
            }
            let mut menu = PopupMenu::new();
            if !matches!(self.style, FieldStyle::Pill(_)) {
                menu = menu.hide_state_column();
            }
            for (index, (value, label)) in self.options.iter().enumerate() {
                if self.separator == Some(index) {
                    menu = menu.separator();
                }
                menu = menu.item(
                    PopupItem::new(index.to_string(), label.clone())
                        .checked(Some(value) == self.current.as_ref()),
                );
            }
            let values = self
                .options
                .iter()
                .map(|(value, _)| value.clone())
                .collect::<Vec<_>>();
            tx.popup_menu(
                menu,
                anchor.clone(),
                move |state: &mut AppState, picked, _| {
                    // A late answer must not close or edit a subsequently opened picker.
                    if !state.finish_keyed_dropdown(key, generation) {
                        return;
                    }
                    if let (Some(choose), Some(value)) = (
                        self.choose,
                        picked
                            .and_then(|id| id.parse::<usize>().ok())
                            .and_then(|index| values.get(index)),
                    ) {
                        choose(state, value.clone());
                    }
                },
            );
        })
    }

    pub(crate) fn build(self, state: &AppState, theme: &Theme, layer: &mut Vec<El>) -> El {
        let key = self.key;
        let open = state.open_dropdown == Some(key);
        let width = self.control_width(theme);
        let field = self.field(state, theme);
        let field = field.on_press_tx(move |state: &mut AppState, tx| {
            if state.open_dropdown == Some(key) {
                state.open_dropdown = None;
            } else {
                state.open_keyed_dropdown(key);
                if let Some(on_open) = self.on_open {
                    on_open(state, tx);
                }
            }
        });
        let mut menu = Menu::new(key)
            .trigger(field)
            .open(open)
            .on_close(move |state| {
                state.open_dropdown.take_if(|current| *current == key);
            })
            .min_width(width);
        if let Some(field) = self.search {
            menu = menu.search(field);
        }
        if matches!(self.style, FieldStyle::Pill(_)) {
            menu = menu.placement(Side::Bottom, Align::End);
        }
        for (index, (value, label)) in self.options.into_iter().enumerate() {
            if self.separator == Some(index) {
                menu = menu.separator();
            }
            let selected = Some(&value) == self.current.as_ref();
            let item = MenuItem::new(label);
            let mut item = if matches!(self.style, FieldStyle::Pill(_)) {
                item.checked(selected)
            } else {
                item.selected(selected)
            };
            if let Some(lead) = self.lead.and_then(|lead| lead(state, theme, &value)) {
                item = item.lead(lead);
            }
            if let Some(choose) = self.choose {
                item = item.on_select(move |state: &mut AppState| {
                    state.open_dropdown = None;
                    choose(state, value.clone());
                });
            }
            menu = menu.item(item);
        }
        menu.build(state, theme, layer)
    }
}
