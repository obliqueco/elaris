//! The builders for `--html` exports and fonts by URL.

use super::*;

/// Default HTML attribute name emitted for [`El::test_id`](crate::El::test_id).
pub(crate) const DEFAULT_TEST_ID_ATTRIBUTE: &str = "data-testid";

/// Validates and normalizes an HTML attribute name for [`App::test_id_attribute`].
/// Returns `None` (falling back to [`DEFAULT_TEST_ID_ATTRIBUTE`]) for empty strings, non-ASCII or
/// unsafe characters, HTML `on*` event handlers, `aria-*`, `data-rune-*`, or attributes managed
/// by Rune's web mirror, focus proxies, and `--html` export.
pub(crate) fn normalize_test_id_attribute(attr: &str) -> Option<String> {
    let bytes = attr.as_bytes();
    if bytes.is_empty()
        || !bytes[0].is_ascii_alphabetic()
        || !bytes[1..].iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
    {
        return None;
    }
    let lower = attr.to_ascii_lowercase();
    if (lower.starts_with("on") && !lower.contains('-'))
        || lower.starts_with("aria-")
        || lower.starts_with("data-rune-")
        || matches!(
            lower.as_str(),
            "id" | "class" | "style" | "role" | "href" | "src" | "srcset" | "sizes"
                | "alt" | "title" | "type" | "name" | "value" | "tabindex" | "inert"
                | "hidden" | "disabled" | "readonly" | "required" | "placeholder"
                | "autocomplete" | "autocorrect" | "autocapitalize" | "inputmode"
                | "spellcheck" | "dir" | "lang" | "start" | "target" | "rel"
                | "width" | "height" | "loading" | "decoding" | "wrap" | "novalidate"
                | "slot" | "is" | "contenteditable" | "draggable" | "popover"
        )
    {
        return None;
    }
    Some(lower)
}

/// `fonts` and one more, kept for the life of the process as `AppSpec::fonts` requires.
pub(crate) fn with_font(fonts: &'static [&'static [u8]], bytes: Vec<u8>) -> &'static [&'static [u8]] {
    let mut all = fonts.to_vec();
    all.push(Box::leak(bytes.into_boxed_slice()));
    Box::leak(all.into_boxed_slice())
}

fn load_font_url(fonts: &mut &'static [&'static [u8]], url: &str) {
    match crate::image::font_file(url) {
        Ok(bytes) => *fonts = with_font(fonts, bytes),
        Err(e) => eprintln!("rune: font {url}: {e}"),
    }
}

impl<S: 'static> App<S> {
    /// Lay the root out at its natural height, like [`Self::fit_content_height`], and have
    /// `--html` export it as a whole scrolling page. Give the root no fixed or `fill` height.
    pub fn web_document(mut self) -> Self {
        self.web_document = true;
        self.fit_content_height = true;
        self
    }

    /// Add a font file (TrueType or OpenType, not WOFF) to [`AppSpec::fonts`] from a path or a
    /// `file:` URL, read now as [`ImageCache::url`](crate::ImageCache::url) reads one. A font
    /// that fails to load is reported on stderr and skipped.
    pub fn font_url(mut self, url: &str) -> Self {
        load_font_url(&mut self.spec.fonts, url);
        self
    }

    /// HTML attribute name emitted for [`El::test_id`](crate::El::test_id) on web accessibility
    /// mirror nodes, active focused text-input proxies, and `--html` static exports (default
    /// `"data-testid"`).
    ///
    /// ASCII letters are lowercased. Invalid or reserved names (empty, starting with a
    /// non-letter, containing characters outside ASCII letters, digits, `-` and `_`, `on*`
    /// event handlers, `aria-*`, `data-rune-*`, or attributes managed by Rune's mirror and
    /// export) fall back to `"data-testid"`.
    ///
    /// ```no_run
    /// use elaris_ui::{App, AppSpec, el};
    ///
    /// App::new(AppSpec::new("App", (640.0, 480.0), || (), |_, _| el().test_id("root")))
    ///     .test_id_attribute("data-qa")
    ///     .run();
    /// ```
    pub fn test_id_attribute(mut self, attr: impl Into<String>) -> Self {
        let attr = attr.into();
        self.runtime.test_id_attribute = normalize_test_id_attribute(&attr);
        self
    }
}
