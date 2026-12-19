//! Declarative native controls embedded in ordinary Elaris layouts.

use crate::El;

/// Layout children whose native glass surfaces share an AppKit proximity container.
pub struct GlassGroup {
    pub(crate) spacing: f32,
    pub(crate) children: Vec<El>,
}

impl GlassGroup {
    /// Creates an empty group with AppKit's default proximity distance.
    pub fn new() -> Self { Self { spacing: 0.0, children: Vec::new() } }

    /// Sets the distance at which compatible glass effect views may begin merging.
    pub fn spacing(mut self, points: f32) -> Self {
        if points.is_finite() { self.spacing = points.max(0.0); }
        self
    }

    /// Adds the group's layout children.
    pub fn children(mut self, children: impl IntoIterator<Item = El>) -> Self {
        self.children = children.into_iter().collect();
        self
    }
}

impl Default for GlassGroup {
    fn default() -> Self { Self::new() }
}

impl std::fmt::Debug for GlassGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlassGroup")
            .field("spacing", &self.spacing)
            .field("children", &self.children.len())
            .finish()
    }
}

/// AppKit button appearance. Glass styles use AppKit's public bezel styles when available.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeStyle { #[default] Standard, Glass, Toggle }

/// Native AppKit control sizing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeControlSize { Mini, Small, #[default] Regular, Large }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeSymbolWeight { Ultralight, Thin, Light, #[default] Regular, Medium, Semibold, Bold, Heavy, Black }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeSymbolScale { Small, #[default] Medium, Large }

/// Value reported by an interactive native value control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NativeValue { Boolean(bool), Number(f64), Selection(usize) }

/// An AppKit button with native interaction and optional SF Symbol content.
pub struct NativeButton {
    pub(crate) title: String, pub(crate) symbol: Option<String>, pub(crate) fallback: Option<El>,
    pub(crate) width: Option<f32>, pub(crate) height: Option<f32>, pub(crate) tooltip: Option<String>,
    pub(crate) accessibility_label: Option<String>, pub(crate) style: NativeStyle,
    pub(crate) size: NativeControlSize, pub(crate) enabled: bool, pub(crate) selected: bool,
    pub(crate) tint: Option<crate::Color>,
    pub(crate) symbol_size: Option<f64>, pub(crate) symbol_weight: Option<NativeSymbolWeight>, pub(crate) symbol_scale: Option<NativeSymbolScale>,
}

/// Native AppKit switch.
pub struct NativeSwitch { pub(crate) value: bool, pub(crate) fallback: Option<El>, pub(crate) width: Option<f32>, pub(crate) height: Option<f32>, pub(crate) enabled: bool, pub(crate) accessibility_label: Option<String> }
impl NativeSwitch {
    pub fn new(value: bool) -> Self { Self { value, fallback: None, width: None, height: None, enabled: true, accessibility_label: None } }
    pub fn fallback(mut self, el: El) -> Self { self.fallback = Some(el); self }
    pub fn width(mut self, v: f32) -> Self { self.width = Some(v); self }
    pub fn height(mut self, v: f32) -> Self { self.height = Some(v); self }
    pub fn enabled(mut self, v: bool) -> Self { self.enabled = v; self }
    pub fn accessibility_label(mut self, v: impl Into<String>) -> Self { self.accessibility_label = Some(v.into()); self }
}

/// Native AppKit slider with a finite, ordered range.
pub struct NativeSlider { pub(crate) value: f64, pub(crate) min: f64, pub(crate) max: f64, pub(crate) fallback: Option<El>, pub(crate) width: Option<f32>, pub(crate) height: Option<f32>, pub(crate) enabled: bool, pub(crate) accessibility_label: Option<String> }
impl NativeSlider {
    pub fn new(value: f64) -> Self { Self { value: if value.is_finite() { value } else { 0.0 }, min: 0.0, max: 1.0, fallback: None, width: None, height: None, enabled: true, accessibility_label: None } }
    pub fn range(mut self, r: std::ops::RangeInclusive<f64>) -> Self {
        let (min, max) = (*r.start(), *r.end());
        if min.is_finite() && max.is_finite() && min <= max { self.min = min; self.max = max; self.value = self.value.clamp(min, max); }
        self
    }
    pub fn fallback(mut self, el: El) -> Self { self.fallback = Some(el); self }
    pub fn width(mut self, v: f32) -> Self { self.width = Some(v); self }
    pub fn height(mut self, v: f32) -> Self { self.height = Some(v); self }
    pub fn enabled(mut self, v: bool) -> Self { self.enabled = v; self }
    pub fn accessibility_label(mut self, v: impl Into<String>) -> Self { self.accessibility_label = Some(v.into()); self }
}

/// Native AppKit segmented control. Segment identifiers are stable positional indices.
pub struct NativeSegmentedControl { pub(crate) labels: Vec<String>, pub(crate) symbols: Vec<Option<String>>, pub(crate) selected: usize, pub(crate) disabled: Vec<usize>, pub(crate) accessibility_label: Option<String>, pub(crate) fallback: Option<El>, pub(crate) width: Option<f32>, pub(crate) height: Option<f32>, pub(crate) enabled: bool }
impl NativeSegmentedControl {
    pub fn new(labels: impl IntoIterator<Item = impl Into<String>>, selected: usize) -> Self { let labels: Vec<String> = labels.into_iter().map(Into::into).collect(); Self { symbols: vec![None; labels.len()], labels, selected, disabled: Vec::new(), accessibility_label: None, fallback: None, width: None, height: None, enabled: true } }
    pub fn fallback(mut self, el: El) -> Self { self.fallback = Some(el); self }
    pub fn width(mut self, v: f32) -> Self { self.width = Some(v); self }
    pub fn height(mut self, v: f32) -> Self { self.height = Some(v); self }
    pub fn enabled(mut self, v: bool) -> Self { self.enabled = v; self }
    pub fn disabled_segments(mut self, values: impl IntoIterator<Item = usize>) -> Self { self.disabled = values.into_iter().collect(); self }
    pub fn symbol(mut self, index: usize, name: impl Into<String>) -> Self { if index < self.labels.len() { self.symbols[index] = Some(name.into()); } self }
    pub fn accessibility_label(mut self, value: impl Into<String>) -> Self { self.accessibility_label = Some(value.into()); self }
}

impl NativeButton {
    pub fn new(title: impl Into<String>) -> Self { Self::base(title.into(), None) }
    /// Creates a button identified by an SF Symbol name.
    pub fn symbol(name: impl Into<String>) -> Self { Self::base(String::new(), Some(name.into())) }
    /// Adds an SF Symbol beside this button's text label.
    pub fn with_symbol(mut self, name: impl Into<String>) -> Self { self.symbol = Some(name.into()); self }
    fn base(title: String, symbol: Option<String>) -> Self { Self { title, symbol, fallback: None, width: None, height: None, tooltip: None, accessibility_label: None, style: NativeStyle::Standard, size: NativeControlSize::Regular, enabled: true, selected: false, tint: None, symbol_size: None, symbol_weight: None, symbol_scale: None } }
    pub fn fallback(mut self, content: El) -> Self { self.fallback = Some(content); self }
    pub fn width(mut self, width: f32) -> Self { self.width = Some(width); self }
    pub fn height(mut self, height: f32) -> Self { self.height = Some(height); self }
    pub fn tooltip(mut self, value: impl Into<String>) -> Self { self.tooltip = Some(value.into()); self }
    pub fn accessibility_label(mut self, value: impl Into<String>) -> Self { self.accessibility_label = Some(value.into()); self }
    pub fn style(mut self, value: NativeStyle) -> Self { self.style = value; self }
    pub fn control_size(mut self, value: NativeControlSize) -> Self { self.size = value; self }
    pub fn enabled(mut self, value: bool) -> Self { self.enabled = value; self }
    pub fn selected(mut self, value: bool) -> Self { self.selected = value; self }
    pub fn tint(mut self, value: crate::Color) -> Self { self.tint = Some(value); self }
    pub fn symbol_size(mut self, points: f64) -> Self { if points.is_finite() && points > 0.0 { self.symbol_size = Some(points); } self }
    pub fn symbol_weight(mut self, weight: NativeSymbolWeight) -> Self { self.symbol_weight = Some(weight); self }
    pub fn symbol_scale(mut self, scale: NativeSymbolScale) -> Self { self.symbol_scale = Some(scale); self }
}

/// A genuine SwiftUI button hosted in AppKit; experimental and opt-in.
#[cfg(feature = "native-swiftui")]
pub struct SwiftButton { pub(crate) label: String, pub(crate) symbol: Option<String>, pub(crate) fallback: Option<El>, pub(crate) width: Option<f32>, pub(crate) height: Option<f32> }
#[cfg(feature = "native-swiftui")]
impl SwiftButton {
    pub fn new(label: impl Into<String>) -> Self { Self { label: label.into(), symbol: None, fallback: None, width: None, height: None } }
    pub fn symbol(name: impl Into<String>) -> Self { Self { label: String::new(), symbol: Some(name.into()), fallback: None, width: None, height: None } }
    pub fn fallback(mut self, content: El) -> Self { self.fallback = Some(content); self }
    pub fn width(mut self, width: f32) -> Self { self.width = Some(width); self }
    pub fn height(mut self, height: f32) -> Self { self.height = Some(height); self }
}

pub(crate) enum Control {
    AppKitButton { title: String, symbol: Option<String>, tooltip: Option<String>, accessibility_label: Option<String>, style: NativeStyle, size: NativeControlSize, enabled: bool, selected: bool, tint: Option<crate::Color>, symbol_size: Option<f64>, symbol_weight: Option<NativeSymbolWeight>, symbol_scale: Option<NativeSymbolScale> },
    Switch { value: bool, enabled: bool, accessibility_label: Option<String> },
    Slider { value: f64, min: f64, max: f64, enabled: bool, accessibility_label: Option<String> },
    Segmented { labels: Vec<String>, symbols: Vec<Option<String>>, disabled: Vec<usize>, accessibility_label: Option<String>, selected: usize, enabled: bool },
    #[cfg(feature = "native-swiftui")] SwiftUi { label: String, symbol: Option<String> }
}
#[doc(hidden)] pub struct NativeControl { pub(crate) control: Control, pub(crate) fallback: El, pub(crate) width: Option<f32>, pub(crate) height: Option<f32> }
impl From<NativeButton> for NativeControl {
    fn from(button: NativeButton) -> Self {
        let fallback_label = if button.title.is_empty() { button.symbol.as_deref().unwrap_or_default() } else { &button.title };
        let fallback = button.fallback.unwrap_or_else(|| crate::text(fallback_label).padding(12.0).py(6.0))
            .role("button").focusable(true).disabled(!button.enabled);
        Self { control: Control::AppKitButton { title: button.title, symbol: button.symbol, tooltip: button.tooltip, accessibility_label: button.accessibility_label, style: button.style, size: button.size, enabled: button.enabled, selected: button.selected, tint: button.tint, symbol_size: button.symbol_size, symbol_weight: button.symbol_weight, symbol_scale: button.symbol_scale }, fallback, width: button.width, height: button.height }
    }
}
impl From<NativeSwitch> for NativeControl { fn from(v: NativeSwitch) -> Self { let fallback = v.fallback.unwrap_or_else(|| crate::text(if v.value { "On" } else { "Off" }).padding(8.0)); Self { control: Control::Switch { value: v.value, enabled: v.enabled, accessibility_label: v.accessibility_label }, fallback, width: v.width, height: v.height } } }
impl From<NativeSlider> for NativeControl { fn from(v: NativeSlider) -> Self { let value = v.value.clamp(v.min, v.max); let fallback = v.fallback.unwrap_or_else(|| crate::text(format!("{value:.2}")).padding(8.0)); Self { control: Control::Slider { value, min: v.min, max: v.max, enabled: v.enabled, accessibility_label: v.accessibility_label }, fallback, width: v.width, height: v.height } } }
impl From<NativeSegmentedControl> for NativeControl { fn from(v: NativeSegmentedControl) -> Self { let fallback = v.fallback.unwrap_or_else(|| crate::text(v.labels.join("   ")).padding(8.0)); Self { control: Control::Segmented { labels: v.labels, symbols: v.symbols, disabled: v.disabled, accessibility_label: v.accessibility_label, selected: v.selected, enabled: v.enabled }, fallback, width: v.width, height: v.height } } }
#[cfg(feature = "native-swiftui")]
impl From<SwiftButton> for NativeControl {
    fn from(button: SwiftButton) -> Self { let fallback = button.fallback.unwrap_or_else(|| crate::text(button.symbol.as_deref().unwrap_or(&button.label)).padding(12.0).py(6.0)); Self { control: Control::SwiftUi { label: button.label, symbol: button.symbol }, fallback, width: button.width, height: button.height } }
}

#[derive(Clone, Debug, PartialEq)] pub(crate) struct Declaration {
    pub(crate) key: String, pub(crate) control: ControlKind, pub(crate) label: String,
    pub(crate) disabled_segments: Vec<usize>,
    pub(crate) segment_symbols: Vec<Option<String>>,
    pub(crate) value: Option<NativeValue>, pub(crate) range: Option<(f64, f64)>, pub(crate) segments: Vec<String>,
    pub(crate) symbol: Option<String>, pub(crate) tooltip: Option<String>, pub(crate) accessibility_label: Option<String>,
    pub(crate) style: NativeStyle, pub(crate) size: NativeControlSize, pub(crate) enabled: bool, pub(crate) selected: bool,
    pub(crate) tint: Option<crate::Color>,
    pub(crate) symbol_size: Option<f64>, pub(crate) symbol_weight: Option<NativeSymbolWeight>, pub(crate) symbol_scale: Option<NativeSymbolScale>,
    pub(crate) width: Option<f32>, pub(crate) height: Option<f32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub(crate) enum ControlKind { AppKitButton, Switch, Slider, Segmented, #[cfg(feature = "native-swiftui")] SwiftUi }
