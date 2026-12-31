//! The fonts text falls back to when the app registers none, with the `embedded-fonts` feature:
//! Inter on native, Inter and IBM Plex Mono on web. An app that registers its own fonts
//! (`AppSpec::fonts`) builds without the feature and carries none of these bytes.

#[cfg(any(test, feature = "embedded-fonts"))]
pub(crate) const DEFAULT_FONTS: &[&[u8]] = &[
    include_bytes!("../../../elaris-ui/assets/Inter-Regular.ttf"),
    include_bytes!("../../../elaris-ui/assets/Inter-Medium.ttf"),
    include_bytes!("../../../elaris-ui/assets/Inter-SemiBold.ttf"),
];
#[cfg(not(any(test, feature = "embedded-fonts")))]
pub(crate) const DEFAULT_FONTS: &[&[u8]] = &[];

#[cfg(test)]
#[path = "default_fonts_tests.rs"]
mod tests;
