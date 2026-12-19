//! Static redraw causes shared by window scheduling and opt-in runtime diagnostics.

/// A compact cause that can be distinguished when a window requests a redraw.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(not(feature = "frame-profile"), allow(dead_code))]
#[non_exhaustive]
pub enum RedrawReason {
    InitialWindow,
    PointerInput,
    KeyboardInput,
    ReactiveState,
    Animation,
    WindowResize,
    LayoutInvalidation,
    PaintInvalidation,
    ThemeChange,
    ExternalSurfaceUpdate,
    OverlayUpdate,
    ExplicitRequest,
    PlatformRequest,
    Unclassified,
}

#[cfg_attr(not(feature = "frame-profile"), allow(dead_code))]
impl RedrawReason {
    pub(crate) const ALL: [Self; 14] = [
        Self::InitialWindow,
        Self::PointerInput,
        Self::KeyboardInput,
        Self::ReactiveState,
        Self::Animation,
        Self::WindowResize,
        Self::LayoutInvalidation,
        Self::PaintInvalidation,
        Self::ThemeChange,
        Self::ExternalSurfaceUpdate,
        Self::OverlayUpdate,
        Self::ExplicitRequest,
        Self::PlatformRequest,
        Self::Unclassified,
    ];

    pub(crate) fn index(self) -> usize { self as usize }

    /// Stable, privacy-safe label for captures and aggregate views.
    pub fn name(self) -> &'static str {
        match self {
            Self::InitialWindow => "initial_window",
            Self::PointerInput => "pointer_input",
            Self::KeyboardInput => "keyboard_input",
            Self::ReactiveState => "reactive_state",
            Self::Animation => "animation",
            Self::WindowResize => "window_resize",
            Self::LayoutInvalidation => "layout_invalidation",
            Self::PaintInvalidation => "paint_invalidation",
            Self::ThemeChange => "theme_change",
            Self::ExternalSurfaceUpdate => "external_surface_update",
            Self::OverlayUpdate => "overlay_update",
            Self::ExplicitRequest => "explicit_request",
            Self::PlatformRequest => "platform_request",
            Self::Unclassified => "unclassified",
        }
    }
}
