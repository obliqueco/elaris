// SPDX-License-Identifier: GPL-3.0-only

//! Shared measurements, typography and motion for browser controls.

use elaris_ui::tok::{motion, radius, space};
use elaris_ui::{Anim, Color, Curve, Easing, Side, Spring, SpringPair, Transition};

pub(crate) const SIDEBAR_WIDTH: f32 = 260.0;
/// Faster than `SIDEBAR_TOGGLE` so the floating sidebar responds briskly on hover.
pub(crate) const SIDEBAR_PEEK_MOTION: Spring = Spring::new(0.20, 0.0);
/// Never narrower than the header, whose buttons must all fit.
pub(crate) const SIDEBAR_MIN_WIDTH: f32 = HEADER_MIN_WIDTH;
pub(crate) const SIDEBAR_MAX_WIDTH: f32 = 400.0;
pub(crate) const SIDEBAR_TOGGLE: Spring = Spring::new(0.25, 0.0);
/// Docking fades a frosted sidebar's blur late, once the page has slid out from under it.
pub(crate) const SIDEBAR_FROST_DOCK: elaris_ui::Curve =
    elaris_ui::Curve::tween(0.4, elaris_ui::Easing::cubic(0.9, 0.0, 0.5, 1.0));
/// Room for the window controls, the sidebar toggle and the navigation buttons.
pub(crate) const HEADER_MIN_WIDTH: f32 = 220.0;
pub(crate) const SETUP_SIZE: (f32, f32) = (WINDOW_MIN_SIZE.0, 470.0);
pub(crate) const SETUP_EXIT_SECONDS: f32 = 0.94;
pub(crate) const SETUP_TRANSFER_FLIGHT: Spring = Spring::new(0.5, 0.18);
pub(crate) const SETUP_PRESS_SCALE: f32 = 0.97;
pub(crate) const SETUP_STEP_SECONDS: f32 = 0.5;
pub(crate) const SETUP_CONTENT_WIDTH: f32 = 420.0;
pub(crate) const SETUP_TILE_WIDTH: f32 = 304.0;
pub(crate) const SETUP_TILE_HEIGHT: f32 = 64.0;
pub(crate) const SETUP_TILE_LOGO: f32 = 34.0;
pub(crate) const SETUP_TRANSFER_LOGO: f32 = 84.0;
pub(crate) const SETUP_RESULT_LOGO: f32 = 48.0;
pub(crate) const SETUP_TRANSFER_GAP: f32 = 150.0;
pub(crate) const SETUP_TRANSFER_DOTS: usize = 7;
pub(crate) const WINDOW_SIZE: (f32, f32) = (960.0, 640.0);
pub(crate) const MINI_WINDOW_SIZE: (f32, f32) = (480.0, 640.0);
pub(crate) const MINI_WINDOW_MIN_SIZE: (f32, f32) = (320.0, 240.0);
/// The widest sidebar beside a page still worth reading.
pub(crate) const WINDOW_MIN_SIZE: (f32, f32) = (SIDEBAR_MAX_WIDTH + 320.0, 360.0);
pub(crate) const RESIZE_HANDLE: f32 = 8.0;
pub(crate) const RUBBER_BAND_REACH: f32 = 44.0;
pub(crate) const SIDEBAR_SETTLE: Spring = Spring::new(0.32, 0.42);
pub(crate) const SIDEBAR_PADDING: f32 = space::S2 + space::S1 / 2.0;
/// Matches the page's inset so docked sidebar rows align symmetrically between the window edge and the page.
pub(crate) const SIDEBAR_PAGE_PADDING: f32 = VIEWPORT_INSET;
pub(crate) const SIDEBAR_GAP: f32 = space::S2;
pub(crate) const SIDEBAR_DIVIDER_PADDING: f32 = space::S1;
pub(crate) const SIDEBAR_CLEAR_GAP: f32 = space::S1;
pub(crate) const SIDEBAR_CLEAR_ICON: f32 = 12.0;
pub(crate) const TOOLBAR_FIELD_HEIGHT: f32 = FIELD_HEIGHT - 8.0;
pub(crate) const HORIZONTAL_STRIP_HEIGHT: f32 = HEADER_HEIGHT - 4.0;
pub(crate) const HORIZONTAL_FIELD_HEIGHT: f32 = FIELD_HEIGHT - 8.0;
pub(crate) const HORIZONTAL_NAV_HEIGHT: f32 = HORIZONTAL_FIELD_HEIGHT;
pub(crate) const COMPACT_ADDRESS_WIDTH: f32 = 320.0;
pub(crate) const HORIZONTAL_TAB_HEIGHT: f32 = ICON_BUTTON;
pub(crate) const HORIZONTAL_TAB_RADIUS: f32 = radius::SM;
pub(crate) const HORIZONTAL_FIELD_INSET: f32 = (HORIZONTAL_FIELD_HEIGHT - CLOSE_BUTTON) / 2.0;
pub(crate) const HORIZONTAL_CONTROL_RADIUS: f32 = HORIZONTAL_TAB_RADIUS - HORIZONTAL_FIELD_INSET;
pub(crate) const HORIZONTAL_COMPACT_TAB: f32 = HORIZONTAL_TAB_HEIGHT;
pub(crate) const HORIZONTAL_DIVIDER_HEIGHT: f32 = 16.0;
pub(crate) const HORIZONTAL_DIVIDER_SPACE: f32 = 1.0 + TAB_GAP;
pub(crate) const HORIZONTAL_TAB_MIN: f32 = 96.0;
pub(crate) const HORIZONTAL_TAB_MAX: f32 = 200.0;
/// How wide a tab grows for a long title while the strip has room to spare: about 40 characters.
pub(crate) const HORIZONTAL_TAB_ROOMY: f32 = 320.0;
/// The empty strip that tabs leave for dragging the window before they grow past
/// [`HORIZONTAL_TAB_MAX`].
pub(crate) const HORIZONTAL_DRAG_ROOM: f32 = 80.0;
pub(crate) const HORIZONTAL_EMPTY_SECTION: f32 = space::S2;
pub(crate) const HORIZONTAL_VIEWPORT_INSET: f32 = 4.0;
/// Win32 reserves the full caption band flush with the window edge.
pub(crate) const HORIZONTAL_STRIP_INSET: f32 = if cfg!(target_os = "windows") {
    0.0
} else {
    HORIZONTAL_VIEWPORT_INSET
};
pub(crate) const HORIZONTAL_VIEWPORT_RADIUS: f32 = ICON_BUTTON_RADIUS;
pub(crate) const COMPACT_TOOLBAR_WIDTH: f32 = 480.0;
pub(crate) const COMPACT_OMNIBOX_MOTION: Spring = Spring::new(0.29, 0.0);
pub(crate) const COMPACT_EDITOR_DELAY: f32 = 0.055;
pub(crate) fn compact_content_swap(reduced: bool) -> Transition {
    if reduced {
        return Transition::none();
    }
    Transition::blur(TOOLBAR_SWAP_BLUR).springs(SpringPair::new(
        Spring::new(0.21, 0.0),
        Spring::new(0.16, 0.0),
    ))
}
pub(crate) const COMPACT_OMNIBOX_WIDTH: f32 = 560.0;
pub(crate) const COMPACT_FIELD_HEIGHT: f32 = 34.0;
pub(crate) const COMPACT_PILL_WIDTH: f32 = 148.0;
pub(crate) const COMPACT_PILL_HEIGHT: f32 = 22.0;
pub(crate) const TOOLBAR_SCROLL: crate::tab::ToolbarScroll = crate::tab::ToolbarScroll {
    shrink_after: 24.0,
    return_after: 96.0,
    hold: std::time::Duration::from_millis(400),
};
pub(crate) const COMPACT_TOOLBAR_HEIGHT: f32 = COMPACT_FIELD_HEIGHT + 2.0 * space::S1;
pub(crate) const TOOLBAR_ADDRESS_MIN: f32 = 160.0;
/// Rounder than `FIELD_RADIUS` so the sidebar URL bar stays concentric with its inner controls.
pub(crate) const TOOLBAR_FIELD_RADIUS: f32 = radius::LG;
/// Matches the idle field inset so entering edit mode shifts nothing.
pub(crate) const TOOLBAR_EDIT_PADDING: f32 = ROW_PADDING;
pub(crate) const TOOLBAR_RESULTS_PADDING: f32 = space::S1;
/// Concentric with the editing field's corners: the radius less the gap to what sits inside.
pub(crate) const TOOLBAR_INNER_RADIUS: f32 = TOOLBAR_FIELD_RADIUS - TOOLBAR_RESULTS_PADDING;
pub(crate) const TOOLBAR_CHIP_RADIUS: f32 =
    TOOLBAR_FIELD_RADIUS - (TOOLBAR_FIELD_HEIGHT - CLOSE_BUTTON) / 2.0;
pub(crate) const COMPACT_CLOSE_BUTTON: f32 = 18.0;
pub(crate) const COMPACT_CLOSE_ICON: f32 = 12.0;
pub(crate) const BOOKMARKS_MENU_WIDTH: f32 = 240.0;
pub(crate) const BOOKMARKS_BAR_MENU_WIDTH: f32 = 336.0;
pub(crate) const BOOKMARKS_BAR_HEIGHT: f32 = 24.0 + space::S1;
pub(crate) const BOOKMARKS_BAR_ITEM_MAX: f32 = 168.0;
pub(crate) const BOOKMARK_EDITOR_WIDTH: f32 = 290.0;
pub(crate) const BOOKMARK_EDITOR_FIELD_HEIGHT: f32 = 30.0;
pub(crate) const BOOKMARK_EDITOR_BODY_TOP_PADDING: f32 = space::S2;
pub(crate) const BOOKMARK_EDITOR_BODY_BOTTOM_PADDING: f32 = space::S2;
pub(crate) const DOWNLOADS_MAX_HEIGHT: f32 = 460.0;
/// The panel header has no search button, so the icon keeps the same inset from the top as from the left.
pub(crate) const DOWNLOADS_HEADER_HEIGHT: f32 = OMNIBOX_SEARCH_ICON + 2.0 * ROW_PADDING;
pub(crate) const DOWNLOAD_ROW_HEIGHT: f32 = 60.0;
pub(crate) const DOWNLOAD_TILE: f32 = 32.0;
pub(crate) const DOWNLOAD_EXTENSION: elaris_ui::TextStyle = elaris_ui::TextStyle::new(10.0, 600.0);
pub(crate) const DOWNLOAD_ACTION: f32 = 26.0;
pub(crate) const DOWNLOAD_PROGRESS_HEIGHT: f32 = 3.0;
pub(crate) const DOWNLOAD_PROGRESS_MOTION: Spring = Spring::new(0.4, 0.0);

pub(crate) const LOADING_LINE_HEIGHT: f32 = 1.5;
pub(crate) const LOADING_GLOW_RADIUS: [f32; 2] = [36.0, 16.0];
pub(crate) const LOADING_GLOW_ALPHA: f32 = 0.25;

pub(crate) const UPDATE_FILL_ALPHA: f32 = 0.12;
pub(crate) const UPDATE_AVAILABLE_BORDER_ALPHA: f32 = 0.8;
pub(crate) const UPDATE_IDLE_BORDER_ALPHA: f32 = 0.3;
pub(crate) const UPDATE_FAILED_BORDER_ALPHA: f32 = 0.6;

pub(crate) const LOADING_CORE_RADIUS: [f32; 2] = [15.0, 7.0];
pub(crate) const LOADING_CORE_ALPHA: f32 = 0.38;
/// The light the line casts up the field, as shadows of a strip this tall: how far above it each
/// lies, its blur (twice the deviation) and its alpha. The first two are the accent's, the last,
/// over them, the tip's. The strip is whole pixels tall at every quarter scale, so rounding it to
/// pixels never makes it brighter or dimmer.
pub(crate) const LOADING_TRAIL_HEIGHT: f32 = 4.0;
pub(crate) const LOADING_TRAIL: [(f32, f32, f32); 3] =
    [(6.25, 7.5, 0.16), (1.25, 5.75, 0.24), (-1.25, 6.0, 0.18)];
pub(crate) const LOADING_TIP_FADE: f32 = 10.0;
pub(crate) const LOADING_REFLECTION_ABOVE: f32 = 4.0;
pub(crate) const LOADING_REFLECTION_ALPHA: f32 = 0.037;
pub(crate) const LOADING_REFLECTION_BLUR: f32 = 1.5;
pub(crate) const LOADING_TAIL_ALPHA: f32 = 0.65;
pub(crate) const LOADING_TIP_START: f32 = 0.85;
pub(crate) const LOADING_TIP_WHITE: f32 = 0.6;
/// Long and evenly decelerating so the bar keeps gliding instead of jumping and idling.
pub(crate) const LOADING_CREEP: Anim =
    Anim::new(Curve::tween(1.6, Easing::cubic(0.3, 0.3, 0.4, 1.0)));
pub(crate) const LOADING_FINISH: Anim = Anim::new(Curve::tween(0.3, Easing::EASE_OUT));
pub(crate) const LOADING_SWEEP_WIDTH: f32 = 0.25;
pub(crate) const LOADING_SWEEP_ALPHA: f32 = 0.085;
pub(crate) const LOADING_SWEEP_BLUR: f32 = 4.0;
pub(crate) const LOADING_SWEEP_PERIOD: f64 = 1.2;
pub(crate) const LOADING_PULSE_PERIOD: f64 = 2.2;
pub(crate) const LOADING_PULSE_LOW: f32 = 0.65;
pub(crate) const LOADING_FADE: Anim = Anim::new(Curve::tween(0.45, Easing::EASE_OUT));
/// The finish run plus a short hold at full width before fading out.
pub(crate) const LOADING_FADE_DELAY: f32 = 0.45;
pub(crate) const DOWNLOAD_INDETERMINATE_PERIOD: f64 = 1.2;
pub(crate) const DOWNLOAD_STRIP_PADDING: f32 = space::S2;
pub(crate) const DOWNLOAD_STRIP_GAP: f32 = space::S1;
pub(crate) const DOWNLOAD_STRIP_TILE: f32 = 28.0;
pub(crate) const DOWNLOAD_STRIP_ENTER_OFFSET: f32 = 8.0;
pub(crate) const DOWNLOAD_SHELF_LINGER: f64 = 30.0;
pub(crate) const DOWNLOAD_SHELF_ITEMS: usize = 2;
/// Grace period before hiding the hover-shown shelf after the pointer leaves the Downloads button.
pub(crate) const DOWNLOAD_SHELF_GRACE: f64 = 0.35;
pub(crate) const MENU_SHORTCUT_GAP: f32 = space::S6;
pub(crate) const BOOKMARKS_TREE_INDENT: f32 = space::S3;
pub(crate) const SPLIT_MARKER_THICKNESS: f32 = 2.0;
pub(crate) const HEADER_HEIGHT: f32 = 38.0;
pub(crate) const SIDEBAR_HOT_ZONE: f32 = 6.0;
pub(crate) const SIDEBAR_PEEK_SLOP: f32 = 8.0;
/// Grace period after the pointer leaves the floating sidebar so a brief slip onto the page keeps it open.
pub(crate) const SIDEBAR_PEEK_KEEP: f64 = 0.15;
/// Threshold from the sidebar edge when leaving the window that still floats the sidebar in,
/// catching fast pointer exits that skip `SIDEBAR_HOT_ZONE`.
pub(crate) const SIDEBAR_PEEK_EXIT: f32 = 10.0;
/// Excludes the top and bottom window corners from edge-exit sidebar peeking.
pub(crate) const SIDEBAR_PEEK_CORNER: f32 = 16.0;
#[cfg(elaris_ui = "linux")]
pub(crate) const TITLEBAR_HOT_ZONE: f32 = 24.0;
#[cfg(elaris_ui = "linux")]
pub(crate) const SPLIT_TITLEBAR_HOT_ZONE: f32 = 14.0;
pub(crate) const WINDOW_FOCUS_FADE: f32 = 0.2;
#[cfg(elaris_ui = "linux")]
pub(crate) const CAPTION_WIDTH: f32 = 3.0 * elaris_ui::Titlebar::CAPTION_BUTTON_WIDTH;
#[cfg(elaris_ui = "linux")]
pub(crate) const TITLEBAR_REVEAL: Spring = Spring::new(0.28, 0.0);
/// The native window controls' diameter and the distance between their leading edges. macOS 26
/// draws them larger and wider apart than earlier releases, so the sidebar's placeholder circles
/// and the controls' position follow what the running system draws.
#[derive(Clone, Copy)]
pub(crate) struct TrafficLights {
    pub(crate) size: f32,
    /// Only the macOS layout spaces placeholder circles by it; the Linux layout draws none.
    #[cfg_attr(elaris_ui = "linux", allow(dead_code))]
    pub(crate) pitch: f32,
}

impl TrafficLights {
    pub(crate) fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            crate::platform::macos::titlebar::traffic_lights()
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self {
                size: elaris_ui::Chrome::TRAFFIC_LIGHT,
                pitch: elaris_ui::Chrome::TRAFFIC_PITCH,
            }
        }
    }

    #[cfg(not(elaris_ui = "linux"))]
    pub(crate) fn gap(self) -> f32 {
        self.pitch - self.size
    }

    #[cfg(not(elaris_ui = "linux"))]
    pub(crate) fn width(self) -> f32 {
        2.0 * self.pitch + self.size
    }
}

/// Centred vertically in the header with equal top and leading insets.
pub(crate) fn traffic_lights_origin() -> (f32, f32) {
    let inset = (HEADER_HEIGHT - TrafficLights::current().size) / 2.0;
    (inset, inset)
}

#[cfg(elaris_ui = "macos")]
pub(crate) fn native_titlebar(height: f32, inset: f32) -> elaris_ui::Titlebar {
    elaris_ui::Titlebar::new(height).traffic_lights(
        traffic_lights_origin().0 + inset,
        (height - TrafficLights::current().size) / 2.0 + inset,
    )
}

pub(crate) const ICON_BUTTON: f32 = 28.0;
pub(crate) const ICON_BUTTON_RADIUS: f32 = radius::MD;
pub(crate) const LOADING_PERIOD: f64 = 1.0;
pub(crate) const ICON: f32 = 16.0;
pub(crate) const ASLEEP_OPACITY: f32 = 0.9;
/// The title stays near full contrast, so the favicon carries most of the sleeping-tab fade.
pub(crate) const ASLEEP_ICON_OPACITY: f32 = 0.55;
pub(crate) const ASLEEP_FILL: f32 = 0.3;
pub(crate) const PREVIEW_STATUS_ICON: f32 = 12.0;
pub(crate) const CLOSE_BUTTON: f32 = 24.0;
#[cfg(elaris_ui = "linux")]
pub(crate) const WINDOW_BUTTON_INACTIVE_OPACITY: f32 = 0.48;
#[cfg(elaris_ui = "linux")]
pub(crate) const WINDOW_BUTTON_PRESS_BRIGHTNESS: f32 = 0.8;
/// Aligns an icon button's glyph with the sidebar rows' icon column (`ROW_PADDING` minus the button's own margin).
pub(crate) const ICON_BUTTON_INSET: f32 = ROW_PADDING - (ICON_BUTTON - ICON) / 2.0;
pub(crate) const AUDIO_BUTTON: f32 = 20.0;
pub(crate) const AUDIO_ICON: f32 = 14.0;
pub(crate) const AUDIO_GAP: f32 = space::S1;
pub(crate) const PLAYER_INSET: f32 = space::S1;
pub(crate) const PLAYER_RADIUS: f32 = ICON_BUTTON_RADIUS + PLAYER_INSET;
pub(crate) const PLAYER_ICON: f32 = 20.0;
pub(crate) const PLAYER_ARTWORK_RADIUS: f32 =
    ICON_BUTTON_RADIUS - (ICON_BUTTON - PLAYER_ICON) / 2.0;
// Optical offsets for the 20 pt Lunicons glyphs inside the player buttons.
pub(crate) const PLAYER_PLAY_X: f32 = 1.0;
pub(crate) const PLAYER_SKIP_X: f32 = 1.0;
pub(crate) const PLAYER_SKIP_Y: f32 = -0.5;
pub(crate) const PLAYER_VOLUME_X: f32 = 1.5;
pub(crate) const PLAYER_MUTED_X: f32 = 1.0;
pub(crate) const PLAYER_DISABLED_OPACITY: f32 = 0.35;
/// Prevents crossing the player stack on the way to the sidebar footer from fanning it out.
pub(crate) const PLAYER_STACK_OPEN_DELAY: std::time::Duration =
    std::time::Duration::from_millis(120);
pub(crate) const NAV_GAP: f32 = space::S1;
pub(crate) const HEADER_GROUP_GAP: f32 = space::S3;

pub(crate) const PRESS_SCALE: f32 = 0.97;
pub(crate) const COPY_LINK_CONFIRM: f64 = 1.5;
pub(crate) const COPY_LINK_RETURN_DELAY: f32 = 0.08;
pub(crate) const CONFIRM_TICK_DRAW: SpringPair =
    SpringPair::new(Spring::new(0.38, 0.0), Spring::new(0.18, 0.0));
pub(crate) const TICK_STROKE: f32 = 1.5;

pub(crate) const SWIPE_RADIUS: f32 = 29.25;
pub(crate) const SWIPE_REACH: f32 = 80.0;
pub(crate) const SWIPE_STRETCH: f32 = 7.0;
pub(crate) const SWIPE_SNAP: Spring = Spring::new(0.10, 0.32);
pub(crate) const SWIPE_REJOIN: Spring = Spring::new(0.15, 0.24);
pub(crate) const SWIPE_COMMIT: Curve = Curve::tween(0.21, Easing::cubic(0.64, 0.38, 0.20, 0.63));
pub(crate) const SWIPE_CANCEL: Curve = Curve::tween(0.22, Easing::EASE_OUT);
pub(crate) const HOVERED_LINK_DODGE_HEIGHT: f32 = 48.0;

pub(in crate::ui) const HOVER_ENTER: Anim = Anim::new(Curve::tween(0.08, Easing::EASE_OUT));
pub(in crate::ui) const HOVER_EXIT: Anim = Anim::new(Curve::tween(0.15, Easing::EASE_OUT));
pub(crate) const GLYPH_MORPH_SCALE: f32 = 0.6;
pub(crate) const GLYPH_MORPH_BLUR: f32 = 2.0;
pub(crate) const GLYPH_MORPH_MOTION: SpringPair =
    SpringPair::new(Spring::new(0.3, 0.35), Spring::new(0.15, 0.0));

pub(crate) fn glyph_morph(reduced_motion: bool) -> Transition {
    if reduced_motion {
        return Transition::none();
    }
    Transition::scale(GLYPH_MORPH_SCALE)
        .combined(Transition::blur(GLYPH_MORPH_BLUR))
        .springs(GLYPH_MORPH_MOTION)
        .allow_small_scale()
}

pub(in crate::ui) fn overlay_reveal(reduced_motion: bool) -> Transition {
    const ENTER_OFFSET: f32 = -4.0;
    const PRESENCE: SpringPair = SpringPair::new(Spring::new(0.25, 0.0), Spring::new(0.15, 0.0));

    if reduced_motion {
        return Transition::none();
    }

    Transition::asymmetric(
        Transition::offset(0.0, ENTER_OFFSET).combined(Transition::opacity()),
        Transition::opacity(),
    )
    .springs(PRESENCE)
}

/// The centred omnibox drops into place as one unit and leaves the way it came. It starts part
/// visible, so the first frame already shows what is typed.
///
/// Native glass keeps its size and strength: AppKit draws it, resizing rebuilds its swapchain, and
/// fading a glass view stops it sampling the page. There the glass slides in while its contents
/// fade, and it leaves at once.
pub(in crate::ui) fn omnibox_reveal(reduced_motion: bool, native_glass: bool) -> Transition {
    const ENTER: Spring = Spring::new(0.17, 0.0);
    if reduced_motion {
        return Transition::none();
    }
    let mut enter = Transition::offset(0.0, -8.0);
    enter.insertion.opacity = 0.4;
    if native_glass {
        return Transition::asymmetric(enter, Transition::identity())
            .springs(SpringPair::new(ENTER, Spring::NONE));
    }
    (enter.insertion.scale, enter.removal.scale) = (0.97, 0.97);
    enter.springs(SpringPair::new(ENTER, Spring::new(0.12, 0.0)))
}

/// The dim behind the omnibox fades on its own: a fade around the panel would isolate the glass
/// from the page it blurs.
pub(in crate::ui) fn omnibox_dim_reveal(reduced_motion: bool) -> Transition {
    if reduced_motion {
        return Transition::none();
    }
    Transition::opacity().springs(SpringPair::new(
        Spring::new(0.16, 0.0),
        Spring::new(0.12, 0.0),
    ))
}

pub(crate) const PAGE_TITLE: elaris_ui::TextStyle = elaris_ui::TextStyle::new(26.0, 600.0).lh(32.0);
pub(crate) const PAGE_SECTION_TITLE: elaris_ui::TextStyle =
    elaris_ui::TextStyle::new(14.0, 600.0).lh(MENU_TITLE_LINE);
pub(crate) const PAGE_SECTION_TITLE_GAP: f32 = space::S2;
pub(crate) const PAGE_CATEGORY_TITLE: elaris_ui::TextStyle =
    elaris_ui::TextStyle::new(20.0, 600.0).lh(26.0);
pub(crate) const PAGE_ROW_TITLE: elaris_ui::TextStyle =
    elaris_ui::TextStyle::new(14.0, 500.0).lh(19.0);
pub(crate) const PAGE_GROUP_RADIUS: f32 = radius::LG;
pub(crate) const PAGE_GROUP_PADDING: f32 = space::S3 + space::S1 / 2.0;
pub(crate) const PAGE_SECTION_RADIUS: f32 = PAGE_GROUP_RADIUS + space::S1;
pub(crate) const PAGE_GROUP_GAP: f32 = space::S3 + space::S2;
pub(crate) const PAGE_CONTENT_WIDTH: f32 = 760.0;
/// Narrower than `PAGE_CONTENT_WIDTH` so prose lines stay comfortable to read.
pub(crate) const PAGE_READING_WIDTH: f32 = 640.0;
pub(crate) const DEFAULT_BROWSER_BANNER_MIN_WIDTH: f32 = 304.0;
pub(crate) const PAGE_MIN_WIDTH: f32 =
    PAGE_CONTROL_WIDTH + 2.0 * (PAGE_GROUP_PADDING + PAGE_SECTION_GAP);
pub(crate) const PAGE_LIST_MIN_WIDTH: f32 = 176.0;
pub(crate) const LIST_OVERSCAN: f32 = 1.0;
pub(crate) const LIST_REMOUNT_EDGE: f32 = 0.4;
pub(crate) const PAGE_COMPACT_BREAKPOINT: f32 = 560.0;
/// Floor for native page lists so a short pane scrolls the header away instead of hiding the list.
pub(crate) const PAGE_MIN_LIST_HEIGHT: f32 = 120.0;
pub(crate) const PAGE_HEADER_ICON: f32 = 32.0;
pub(crate) const CRASH_PAGE_WIDTH: f32 = 420.0;
pub(crate) const PAGE_SECTION_GAP: f32 = space::S6 + space::S1;
pub(crate) const DIALOG_ACTION_INSET: f32 = space::S3 + space::S1;
pub(crate) const DIALOG_RADIUS: f32 = DIALOG_ACTION_INSET + ACTION_HEIGHT / 2.0;
pub(crate) const DIALOG_INSET: f32 = space::S3 + space::S2;
pub(crate) const DIALOG_MESSAGE: elaris_ui::TextStyle = elaris_ui::tok::type_::BODY.lh(20.0);
pub(crate) const DIALOG_TITLE: elaris_ui::TextStyle =
    elaris_ui::TextStyle::new(17.0, 600.0).lh(20.0);

pub(crate) const PAGE_DIALOG_WIDTH: f32 = 400.0;
pub(crate) const PAGE_CATEGORY_GAP: f32 = PAGE_SECTION_GAP * 2.0;
pub(crate) const PAGE_EDGE_HEIGHT: f32 = 2.0 * space::S6;
pub(crate) const PAGE_ROW_PADDING: f32 = space::S3;
pub(crate) const PAGE_ROW_MIN_HEIGHT: f32 = 48.0;
pub(crate) const PAGE_ROW_GAP: f32 = space::S3 + space::S1;
pub(crate) const PAGE_ROW_COPY_GAP: f32 = space::S1;
pub(crate) const PAGE_NAV_WIDTH: f32 = 224.0;
pub(crate) const PAGE_NAV_ROW_HEIGHT: f32 = 32.0;
pub(crate) const PAGE_NAV_ROW_PADDING: f32 = space::S2;
pub(crate) const PAGE_NAV_BREAKPOINT: f32 = 760.0;
pub(crate) const PAGE_NAV_INSET: f32 = space::S1;
pub(crate) const PAGE_NAV_GAP: f32 = space::S1;
pub(crate) const SELECTED_BORDER: f32 = 2.0;
pub(crate) const SETTINGS_HIGHLIGHT_SECONDS: f64 = 1.6;
pub(crate) const PAGE_HIGHLIGHT_ALPHA: f32 = 0.16;
pub(crate) const PRESS_RIPPLE_SECONDS: f64 = 0.42;
pub(crate) const PRESS_RIPPLE_EXPAND_SECONDS: f64 = 0.28;
pub(crate) const PRESS_RIPPLE_FADE_START_SECONDS: f64 = 0.12;
pub(crate) const PRESS_RIPPLE_ALPHA: f32 = 0.12;
pub(crate) const PRESS_RIPPLE_START_SCALE: f32 = 0.08;
pub(crate) const PAGE_CONTROL_WIDTH: f32 = 220.0;
pub(crate) const TASK_MANAGER_ROW_HEIGHT: f32 = 36.0;
pub(crate) const TASK_MANAGER_NOTE_MIN_WIDTH: f32 = 96.0;
pub(crate) const TASK_MANAGER_METRIC_WIDTH: f32 = 84.0;
pub(crate) const TASK_MANAGER_PID_WIDTH: f32 = 64.0;
pub(crate) const TASK_MANAGER_INDENT: f32 = space::S6;

pub(crate) const FOCUS_WIDTH: f32 = 2.0;
pub(crate) const FIELD_HEIGHT: f32 = 36.0;
pub(crate) const ACTION_HEIGHT: f32 = FIELD_HEIGHT - space::S1;
pub(crate) const FIELD_PADDING: f32 = space::S3;
pub(crate) const FIELD_RADIUS: f32 = radius::MD;
/// Wide enough for `"Ctrl+Shift+Alt+X"`.
pub(crate) const SHORTCUT_FIELD_WIDTH: f32 = 136.0;
pub(crate) const KEYCAP_SIZE: f32 = 20.0;
/// Matches adjacent button height so shortcut lists stay compact.
pub(crate) const SHORTCUT_FIELD_HEIGHT: f32 = FIELD_HEIGHT - 8.0;

pub(crate) const OMNIBOX_WIDTH: f32 = 680.0;
pub(crate) const OMNIBOX_MAX_HEIGHT: f32 = 500.0;
pub(crate) const OMNIBOX_TOP_OFFSET: f32 = 150.0;
pub(crate) const OMNIBOX_MOTION: Spring = Spring::new(0.24, 0.0);
/// Retains a small outside-dismissal cue without darkening a native glass panel's backdrop.
pub(crate) const NATIVE_GLASS_SCRIM_FACTOR: f32 = 0.25;
/// The new tab omnibox dims the page about twice as much as other panels so it stands out
/// against pages of the same colour. Much more would make a white page flash on every new tab.
pub(crate) const OMNIBOX_SCRIM_DARK: f32 = 0.30;
pub(crate) const OMNIBOX_SCRIM_LIGHT: f32 = 0.22;
/// How much of that dim native glass keeps, since it also darkens what the glass samples.
pub(crate) const OMNIBOX_NATIVE_SCRIM_FACTOR: f32 = 0.5;
/// The omnibox's height as its list shortens, and the highlight moving between its rows.
pub(crate) const OMNIBOX_SHRINK_MOTION: Spring = Spring::new(0.14, 0.0);
pub(crate) const OMNIBOX_GLIDE_MOTION: Spring = Spring::new(0.16, 0.0);
pub(crate) const OMNIBOX_LABEL_HEIGHT: f32 = 22.0;
pub(crate) const OMNIBOX_PADDING: f32 = space::S1 + space::S1 / 2.0;
/// Tall enough for the search button with an even inset above and below it.
pub(crate) const OMNIBOX_INPUT_HEIGHT: f32 = 64.0;
pub(crate) const OMNIBOX_COMPACT_INPUT_HEIGHT: f32 = 48.0;
pub(crate) const OMNIBOX_ROW_HEIGHT: f32 = 46.0;
pub(crate) const OMNIBOX_ROW_GAP: f32 = 4.0;
pub(crate) const OMNIBOX_GLASS_TINT: f32 = 0.16;
pub(crate) const OMNIBOX_GLYPH_WIDTH: f32 = space::S3 + space::S2;
pub(crate) const OMNIBOX_INPUT_TEXT: elaris_ui::TextStyle = elaris_ui::TextStyle::new(18.0, 400.0);
pub(crate) const OMNIBOX_BORDER_WIDTH: f32 = 1.0;
pub(crate) const OMNIBOX_FOCUS_BORDER_WIDTH: f32 = 2.0;
pub(crate) const OMNIBOX_SHADOW_Y: f32 = 10.0;
pub(crate) const OMNIBOX_SHADOW_BLUR: f32 = 22.0;
/// The omnibox floats higher than other panels: a tight contact shadow under a wide soft one.
/// Each is its y offset, blur and share of the theme's shadow strength.
pub(crate) const OMNIBOX_DEPTH: [(f32, f32, f32); 2] = [(2.0, 6.0, 0.55), (20.0, 48.0, 0.95)];
/// The top-lit rim in dark mode, from the top edge's strength to the bottom's.
pub(crate) const OMNIBOX_RIM: (f32, f32) = (0.26, 0.07);
pub(crate) const OMNIBOX_BACKDROP_BLUR: f32 = 24.0;
pub(crate) const OMNIBOX_SEARCH_ICON: f32 = 16.0;
pub(crate) const OMNIBOX_SEARCH_BUTTON_HEIGHT: f32 = 28.0;
pub(crate) const OMNIBOX_SEARCH_BUTTON_PADDING: f32 = 6.0;
pub(crate) const OMNIBOX_SEARCH_BUTTON_GAP: f32 = 4.0;
/// Truncates long search engine names so room stays available for the query.
pub(crate) const OMNIBOX_CHIP_TEXT_MAX: f32 = 160.0;
const OVERLAY_ROW_OFFSET: f32 = 2.0;
/// Keep the last row responsive even for long menus and download lists.
pub(crate) const OVERLAY_ROW_STAGGER: f32 = 0.004;
pub(crate) const OVERLAY_ROW_MAX_DELAY: f32 = 0.02;

pub(crate) fn overlay_row_delay(index: usize, reduced: bool) -> f32 {
    if reduced {
        0.0
    } else {
        (index as f32 * OVERLAY_ROW_STAGGER).min(OVERLAY_ROW_MAX_DELAY)
    }
}

/// Rows fade in from the trigger edge after the panel; they keep their place under reduced motion.
pub(crate) fn overlay_row_transition(reduced: bool, side: Side) -> Transition {
    if reduced {
        Transition::none()
    } else {
        let (x, y) = match side {
            Side::Bottom => (0.0, -OVERLAY_ROW_OFFSET),
            Side::Top => (0.0, OVERLAY_ROW_OFFSET),
            Side::Left => (OVERLAY_ROW_OFFSET, 0.0),
            Side::Right => (-OVERLAY_ROW_OFFSET, 0.0),
        };
        Transition::asymmetric(
            Transition::offset(x, y).combined(Transition::opacity()),
            Transition::opacity(),
        )
    }
}

pub(crate) const OMNIBOX_SCOPE_SCALE: f32 = 0.92;

pub(crate) const CUSTOMIZE_WIDTH: f32 = 292.0;
pub(crate) const CUSTOMIZE_HEIGHT: f32 = 381.0;
pub(crate) const CUSTOMIZE_PADDING: f32 = 8.0;
pub(crate) const CUSTOMIZE_SPRING: Spring = Spring::new(0.34, 0.32);
pub(crate) const CUSTOMIZE_FIELD: [f32; 2] = [276.0, 262.0];
pub(crate) const CUSTOMIZE_RADII: [f32; 2] = [114.0, 82.0];
pub(crate) const CUSTOMIZE_WAVE: f32 = 196.0;
pub(crate) const CUSTOMIZE_DIAL: f32 = 44.0;
pub(crate) const SETTINGS_OPTION_GAP: f32 = space::S2;
/// Popover gap when drawn in-process by Elaris UI rather than native `NSPopover`.
#[cfg(not(elaris_ui = "macos"))]
pub(crate) const CUSTOMIZE_ANCHOR_GAP: f32 = space::S2;

pub(crate) const FIND_WIDTH: f32 = 376.0;
pub(crate) const ELEMENT_PICKER_WIDTH: f32 = 264.0;
pub(crate) fn find_surface() -> Color {
    elaris_ui::oklch(0.465, 0.008, 95.0)
}
pub(crate) const FIND_GLASS_ALPHA: f32 = 0.96;
pub(crate) const FIND_INK: Color = Color::WHITE;
pub(crate) fn find_secondary_ink() -> Color {
    FIND_INK.alpha(0.8)
}
pub(crate) const FIND_ICON: f32 = 22.0;
pub(crate) const FIND_COUNT_GAP: f32 = 8.0;
pub(crate) const FIND_COUNT_RULE: f32 = 13.0;
pub(crate) const FIND_CLOSE_RULE: f32 = 20.0;
pub(crate) const FIND_COUNT_TEXT: elaris_ui::TextStyle = elaris_ui::TextStyle::new(13.0, 500.0);
pub(crate) const FIND_HEIGHT: f32 = 44.0;
pub(crate) const FIND_INSET: f32 = 16.0;
/// Ignores early clicks on website permission prompts so a page cannot time one under the pointer.
pub(crate) const PERMISSION_PROMPT_ARM_SECONDS: f64 = 0.2;
pub(crate) const PASSKEY_QR_SIDE: f32 = 184.0;
pub(crate) const PASSKEY_QR_QUIET_MODULES: f32 = 4.0;
/// Phone cameras require high-contrast dark-on-light QR modules regardless of browser theme.
pub(crate) const PASSKEY_QR_DARK: Color = Color::BLACK;
pub(crate) const PASSKEY_QR_LIGHT: Color = Color::WHITE;
pub(crate) const PASSKEY_TOUCH_ICON: f32 = 32.0;
pub(crate) const PASSKEY_SHEET_WIDTH: f32 = 340.0;

pub(crate) const PASSKEY_SHEET_PADDING: f32 = space::S6;
pub(crate) const PASSKEY_SHEET_GAP: f32 = 16.0;
pub(crate) const PASSKEY_SITE_FONT: elaris_ui::TextStyle = elaris_ui::TextStyle::new(17.0, 600.0);
pub(crate) const PASSKEY_SHEET_SCALE: f32 = 0.94;
pub(crate) const PASSKEY_SHEET_SPRINGS: SpringPair =
    SpringPair::new(Spring::new(0.46, 0.2), Spring::new(0.22, 0.0));
pub(crate) const PASSKEY_STAGE_MOTION: Spring = Spring::new(0.42, 0.0);
/// Delaying the incoming fade reduces overlap between passkey stages.
pub(crate) const PASSKEY_STAGE_SPRINGS: SpringPair =
    SpringPair::new(Spring::new(0.36, 0.0), Spring::new(0.12, 0.0));
pub(crate) const PASSKEY_STAGE_ENTER_DELAY: f32 = 0.09;
pub(crate) const PASSKEY_STAGE_SCALE: f32 = 0.92;
pub(crate) const PASSKEY_RING_SIDE: f32 = 88.0;
pub(crate) const PASSKEY_RING_STROKE: f32 = 3.5;
pub(crate) const PASSKEY_RING_ARC: f32 = 0.26;
pub(crate) const PASSKEY_RING_PERIOD: f64 = 1.1;
pub(crate) const PASSKEY_RING_TRACK_ALPHA: f32 = 0.16;
pub(crate) const PASSKEY_RING_CLOSE: SpringPair =
    SpringPair::new(Spring::new(0.55, 0.0), Spring::new(0.18, 0.0));
pub(crate) const PASSKEY_CHECK_DELAY: f32 = 0.36;
pub(crate) const PASSKEY_SUCCESS_SECONDS: f64 = 1.5;
pub(crate) const PASSKEY_LIST_MAX_HEIGHT: f32 = 208.0;
pub(crate) const ZOOM_CHIP_SECONDS: f64 = 2.0;
/// Keeps the page-zoom stepper's value width stable as the percentage changes.
pub(crate) const ZOOM_VALUE_MIN_WIDTH: f32 = 48.0;
pub(crate) const FIND_RADIUS: f32 = radius::LG;
pub(crate) const ICON_TILE: f32 = 36.0;
pub(crate) const PROMPT_PADDING: f32 = 16.0;
pub(crate) const FIND_MOTION: Spring = Spring::new(0.22, 0.0);
pub(crate) const FIND_BUTTON: f32 = 28.0;
pub(crate) const FIND_PADDING: f32 = 6.0;
pub(crate) const FIND_GAP: f32 = 4.0;
pub(crate) const FIND_SHADOW_ALPHA: f32 = 0.18;
pub(crate) const FIND_SHADOW_Y: f32 = 2.0;
pub(crate) const FIND_SHADOW_BLUR: f32 = 8.0;
pub(crate) const FIND_INPUT_TEXT: elaris_ui::TextStyle = elaris_ui::TextStyle::new(16.0, 400.0);

pub(crate) const TOAST_WIDTH: f32 = 200.0;
pub(crate) const TOAST_WIDE_WIDTH: f32 = 340.0;
pub(crate) const TOAST_HEIGHT: f32 = 38.0;
pub(crate) const TOAST_DETAIL_HEIGHT: f32 = 52.0;
pub(crate) const TOAST_RADIUS: f32 = radius::MD;
pub(crate) const TOAST_INSET: f32 = 16.0;
pub(crate) const TOAST_GAP: f32 = 8.0;
pub(crate) const TOAST_PEEK: f32 = 8.0;
pub(crate) const TOAST_STACK_SHRINK: f32 = 0.05;
pub(crate) const TOAST_STACK_FADE: f32 = 0.25;
pub(crate) const TOAST_ICON: f32 = 14.0;
pub(crate) const TOAST_PAD_X: f32 = 12.0;
pub(crate) const TOAST_SHADOW_Y: f32 = 4.0;
pub(crate) const TOAST_SHADOW_BLUR: f32 = 14.0;

pub(crate) const SIDEBAR_PEEK_SHADOW_Y: f32 = 0.0;
pub(crate) const SIDEBAR_PEEK_SHADOW_BLUR: f32 = 18.0;
pub(crate) const SIDEBAR_PEEK_BLUR: f32 = 48.0;
pub(crate) const SIDEBAR_PEEK_TINT_ALPHA: f32 = 0.84;
pub(crate) const SIDEBAR_PEEK_GLASS_TINT_ALPHA: f32 = 0.22;
/// The least a tint covers the blurred page under a frosted floating sidebar, so its labels stay
/// readable over a white page in a dark theme and a black one in a light theme.
pub(crate) const SIDEBAR_PEEK_COVER: f32 = 0.82;
pub(crate) const TOAST_RISE: f32 = 12.0;
pub(crate) const PEEK_BACKGROUND_SCALE: f32 = 0.985;
/// Critically damped so toasts never overshoot into neighbouring cards.
pub(crate) const TOAST_PRESENCE: SpringPair =
    SpringPair::new(Spring::new(0.35, 0.0), Spring::new(0.25, 0.0));
/// Critically damped so stacked cards settle without crossing each other.
pub(crate) const TOAST_STACK: Spring = Spring::new(0.3, 0.0);
/// How strongly an icon's round badge is tinted with the icon's own colour.
pub(crate) const BADGE_TINT: f32 = 0.14;

/// Concentric panel/item radii: `MENU_ITEM_RADIUS = MENU_RADIUS - MENU_INSET`.
pub(crate) const MENU_RADIUS: f32 = radius::LG;
pub(crate) const MENU_INSET: f32 = PAGE_NAV_INSET;
pub(crate) const MENU_ITEM_RADIUS: f32 = MENU_RADIUS - MENU_INSET;
pub(crate) const MENU_MIN_WIDTH: f32 = 160.0;
pub(crate) const BROWSER_MENU_WIDTH: f32 = 304.0;
pub(crate) const MENU_GAP: f32 = 6.0;
/// Matches Elaris UI's anchored-overlay window margin when choosing a side for point-anchored menus.
pub(crate) const MENU_WINDOW_MARGIN: f32 = 8.0;
pub(crate) const MENU_ROW_HEIGHT: f32 = 23.0;
pub(crate) const MENU_SEARCH_ROWS: f32 = 10.0;
pub(crate) const MENU_ROW_PADDING: f32 = space::S2;
pub(crate) const MENU_ICON: f32 = 14.0;
pub(crate) const MENU_ICON_GAP: f32 = space::S2;
pub(crate) const MENU_INDENT: f32 = space::S3;
pub(crate) const MENU_SEPARATOR_GAP: f32 = 3.0;
pub(crate) const MENU_SHADOW_Y: f32 = 8.0;
pub(crate) const MENU_SHADOW_BLUR: f32 = 22.0;
pub(crate) const MENU_GLASS_DARK_ALPHA: f32 = 0.96;
pub(crate) const MENU_GLASS_LIGHT_ALPHA: f32 = 0.86;
pub(crate) const MENU_BACKDROP_BLUR: f32 = OMNIBOX_BACKDROP_BLUR;
pub(crate) const MENU_SCALE_FROM: f32 = 0.985;
pub(crate) const MENU_HEADER_TILE: f32 = 34.0;
pub(crate) const MENU_HEADER_ICON: f32 = 16.0;
const MENU_TITLE_LINE: f32 = 19.0;
pub(crate) const MENU_ADDRESS_LINE: f32 = 15.0;
pub(crate) const MENU_HEADER_TITLE: elaris_ui::TextStyle =
    elaris_ui::TextStyle::new(14.0, 600.0).lh(19.0);
pub(crate) const MENU_HEADER_PADDING: f32 = 8.0;
// Reserve both text lines even when the page icon is smaller.
pub(crate) const MENU_IDENTITY_HEIGHT: f32 =
    MENU_TITLE_LINE + MENU_ADDRESS_LINE + 2.0 * MENU_HEADER_PADDING;
pub(crate) const MENU_BODY_BOTTOM_GAP: f32 = 2.0;
pub(crate) const MENU_NAV_WIDTH: f32 = 80.0;
pub(crate) const MENU_NAV_HEIGHT: f32 = 26.0;
pub(crate) const MENU_NAV_GAP: f32 = space::S1;
pub(crate) const MENU_NAV_RADIUS: f32 = MENU_ITEM_RADIUS - MENU_INSET;

/// Emphasise the current item without changing text size or row height.
pub(crate) fn row_type(current: bool) -> elaris_ui::TextStyle {
    use elaris_ui::tok::type_;
    if current { type_::TITLE } else { type_::BODY }
}

pub(crate) const ROW_HEIGHT: f32 = 34.0;
pub(crate) const ROW_RADIUS: f32 = radius::MD;
pub(crate) const ROW_PADDING: f32 = space::S2;
pub(crate) const ROW_GAP: f32 = space::S2;
pub(crate) const TAB_GAP: f32 = space::S1;
pub(crate) const FOLDER_INDENT: f32 = 24.0;
pub(crate) const FOLDER_INDENT_SHARE: f32 = 0.3;
pub(crate) const TOOLBAR_COLOR_MOTION: Spring = motion::CALM;
pub(crate) const WEBPAGE_COLOR_MOTION: Spring = motion::SETTLE;
pub(crate) const TOOLBAR_FLOAT_MOTION: Spring = motion::SETTLE;
pub(crate) const TOOLBAR_SWAP_BLUR: f32 = 3.0;
pub(crate) fn toolbar_content_swap(reduced_motion: bool) -> Transition {
    if reduced_motion {
        return Transition::none();
    }
    Transition::opacity()
        .combined(Transition::blur(TOOLBAR_SWAP_BLUR))
        .springs(SpringPair::new(TOOLBAR_FLOAT_MOTION, TOOLBAR_FLOAT_MOTION))
}
pub(crate) const SELECTION_MOTION: Spring = motion::SNAPPY;
pub(crate) fn spatial_motion(reduced: bool, spring: Spring) -> Spring {
    if reduced { Spring::NONE } else { spring }
}

pub(crate) const TAB_REORDER_MOTION: Spring = Spring::new(0.2, 0.12);
pub(crate) const ROW_BOX_OPACITY: f32 = 0.28;
pub(crate) const HORIZONTAL_BOX_OPACITY: f32 = 0.38;
pub(crate) const TAB_PRESENCE_MOTION: Spring = Spring::new(0.22, 0.0);
pub(crate) const TAB_PRESENCE_EDGE: elaris_ui::StreamEdge = elaris_ui::edge::FAST_FEATHER;
/// Shared by folder folds and surrounding sections so rows below move in lockstep with the fold edge.
pub(crate) const TAB_FOLD_MOTION: Spring = Spring::new(0.12, 0.0);
pub(crate) const TAB_DRAG_SCROLL_EDGE: f32 = 34.0;
pub(crate) const TAB_DRAG_SCROLL_MAX: f32 = 520.0;
pub(crate) const TAB_DRAG_SHADOW_Y: f32 = 3.0;
pub(crate) const TAB_DRAG_SHADOW_BLUR: f32 = 8.0;
pub(crate) const FAVOURITE_TILE_HEIGHT: f32 = 48.0;
pub(crate) const FAVOURITE_TILE_MIN_WIDTH: f32 = 40.0;
pub(crate) const FAVOURITE_TILE_RADIUS: f32 = radius::MD;
pub(crate) const FAVICON_BORDER: f32 = 2.0;
pub(crate) const FAVOURITE_GAP: f32 = space::S2;
pub(crate) const FAVOURITE_COLUMNS: usize = 4;
pub(crate) const FAVOURITE_ICON: f32 = 20.0;
pub(crate) const SPLIT_FOLD_WIDTH: f32 = 96.0;
pub(crate) const SPLIT_FOLDED_PANE: f32 = ICON + 2.0 * ROW_PADDING;
pub(crate) const SPLIT_PANE_GAP: f32 = 2.0;
pub(crate) const SPLIT_INSET: f32 = 3.0;
pub(crate) const SPLIT_CLOSE_BADGE: f32 = 14.0;
pub(crate) const SPLIT_BACK_BADGE: f32 = 13.0;
pub(crate) const SPLIT_BADGE_RING: f32 = 1.5;
pub(crate) const SPLIT_TILE_PANE: f32 = FAVOURITE_ICON + 4.0;
pub(crate) const SPLIT_TILE_GAP: f32 = 4.0;
pub(crate) const SPLIT_TILE_PANE_RADIUS: f32 = 7.0;

pub(crate) const VIEWPORT_INSET: f32 = space::S1 + space::S1 / 2.0;
// Keep the page's corners concentric with the window's rounded edge: an inset surface
// needs the outer radius minus its inset, or its curve will look oversized at the edge.
pub(crate) const WINDOW_RADIUS: f32 = 20.0;
pub(crate) const VIEWPORT_RADIUS: f32 = (WINDOW_RADIUS - VIEWPORT_INSET).max(0.0);
#[cfg(not(feature = "ladybird-bridge"))]
pub(crate) const VIEWPORT_BADGE_INSET: f32 = space::S3;

/// Wider hit area than the visible space dot so indicators stay easy to click.
pub(crate) const SPACE_CELL_MAX: f32 = 24.0;
pub(crate) const SIDEBAR_FOOT_PADDING: f32 = space::S1;
pub(crate) const SPACE_DOT_SQUEEZED: f32 = 6.0;
pub(crate) const SPACE_DOT_OPEN: f32 = 8.0;
pub(crate) const SPACE_DOT_PITCH: f32 = 14.0;
pub(crate) const SPACE_PILL_HEIGHT: f32 = 24.0;
pub(crate) const SPACE_DIM_OPACITY: f32 = 0.45;

pub(crate) const SPACE_SETTLE: Spring = Spring::new(0.2, 0.0);
/// Critically damped so a long flight to the dock stops at the mark without overshooting the window.
pub(crate) const SPACE_CREATOR_LAND: Spring = Spring::new(0.4, 0.0);

pub(crate) const SWITCH_WIDTH: f32 = 36.0;
pub(crate) const SWITCH_HEIGHT: f32 = 18.0;
pub(crate) const SWITCH_INSET: f32 = 2.0;
pub(crate) const SWITCH_PRESS: f32 = 4.0;
pub(crate) const SWITCH_STRETCH: f32 = 7.0;
pub(crate) const SWITCH_LEAD: Spring = Spring::new(0.13, 0.0);
pub(crate) const SWITCH_TRAIL: Spring = Spring::new(0.24, 0.12);
