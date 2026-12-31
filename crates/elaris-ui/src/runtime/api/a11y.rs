//! Accessibility, web a11y and page-mode forwarders on `Runtime`.

use super::*;

#[allow(dead_code)]
impl<S: 'static> Runtime<S> {
    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn a11y_action(&mut self, request: &accesskit::ActionRequest) -> bool { self.core_mut().a11y_action(request) }

    #[inline(always)]
    pub fn accessibility_action(&mut self, key: &str, action: accesskit::Action, data: Option<accesskit::ActionData>) -> bool {
        self.core_mut().accessibility_action(key, action, data)
    }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn a11y_activate(&mut self, name: &str) { self.core_mut().a11y_activate(name); }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn a11y_deactivate(&mut self) { self.core_mut().a11y_deactivate(); }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn a11y_changes(&self) -> crate::a11y::tree::Changes { self.core().a11y_changes() }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn a11y_update(&mut self) -> Option<accesskit::TreeUpdate> { self.core_mut().a11y_update() }

    #[inline(always)]
    pub fn accessibility_tree(&self) -> accesskit::TreeUpdate { self.core().accessibility_tree() }

    #[inline(always)]
    pub fn accessibility_json(&self) -> serde_json::Value { self.core().accessibility_json() }

    #[inline(always)]
    pub fn a11y_json(&self) -> String { self.core().a11y_json() }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn web_a11y_items(&self) -> Vec<web_a11y::A11yItem> { self.core().web_a11y_items() }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn web_a11y_patch<'a>(&self, mirror: &'a mut web_a11y::A11yMirror) -> Option<&'a str> { self.core().web_a11y_patch(mirror) }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn web_a11y<'a>(&self, mirror: &'a mut web_a11y::A11yMirror) -> Option<&'a str> { self.core().web_a11y(mirror) }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn web_a11y_action(&mut self, event: &serde_json::Value) -> bool { self.core_mut().web_a11y_action(event) }

    #[inline(always)]
    pub(crate) fn export_nodes(&self) -> Vec<web_export::ExportNode> { self.core().export_nodes() }

    #[inline(always)]
    pub(crate) fn page_mode(&mut self) { self.core_mut().page_mode(); }

    #[inline(always)]
    pub(crate) fn page_height(&self) -> f32 { self.core().page_height() }

    #[inline(always)]
    pub(crate) fn set_band(&mut self, band: f32, view: f32) -> bool { self.core_mut().set_band(band, view) }

    #[inline(always)]
    pub(crate) fn set_page_scroll(&mut self, y: f32) -> bool { self.core_mut().set_page_scroll(y) }

    #[inline(always)]
    pub(crate) fn page_scroll_y(&self) -> f32 { self.core().page_scroll_y() }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn page_window(&self) -> (f32, f32) { self.core().page_window() }

    #[inline(always)]
    pub(crate) fn set_page_scroll_x(&mut self, path: &str, x: f32) -> bool { self.core_mut().set_page_scroll_x(path, x) }

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn page_offset(&self) -> f32 { self.core().page_offset() }
}
