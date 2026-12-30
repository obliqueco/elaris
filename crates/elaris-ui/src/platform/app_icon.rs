//! The app's icon: the bundle's own, image bytes, or a light/dark pair (the Dock's on macOS, its
//! windows' and the taskbar's on Windows, its windows' on Linux), so an app needs no platform glue
//! of its own.

#[cfg(any(target_os = "macos", target_os = "windows", all(unix, not(target_os = "macos"))))]
use std::sync::Mutex;

#[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
use winit::window::Icon;

/// What the app's icon is: the bundle's (or executable's) own, one image, or a light/dark pair
/// that follows the app's Appearance. Pass it to [`set_app_icon_choice`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppIcon {
    /// The icon the app was built with. On macOS this hands the Dock back the bundle's compiled
    /// icon (`setApplicationIconImage(nil)`), so a layered icon keeps the system's dark and tinted
    /// styles.
    Bundle,
    /// One image, whatever the Appearance.
    Image(Vec<u8>),
    /// `light` under a light Appearance and `dark` under a dark one.
    Pair { light: Vec<u8>, dark: Vec<u8> },
}

impl AppIcon {
    /// The image shown when the app's Appearance is dark (`dark`) or light: `None` for the
    /// bundle's own icon. Pure, so a test can check the choice without AppKit.
    pub fn shown(&self, dark: bool) -> Option<&[u8]> {
        match self {
            AppIcon::Bundle => None,
            AppIcon::Image(bytes) => Some(bytes.as_slice()),
            AppIcon::Pair { light, dark: night } => Some(if dark { night.as_slice() } else { light.as_slice() }),
        }
    }

    /// Whether the shown icon changes with the Appearance.
    pub fn follows_appearance(&self) -> bool {
        matches!(self, AppIcon::Pair { .. })
    }

    /// The images it holds, to check before showing any.
    #[cfg(any(target_os = "macos", test))]
    fn images(&self) -> impl Iterator<Item = &[u8]> {
        let (a, b): (Option<&[u8]>, Option<&[u8]>) = match self {
            AppIcon::Bundle => (None, None),
            AppIcon::Image(bytes) => (Some(bytes.as_slice()), None),
            AppIcon::Pair { light, dark } => (Some(light.as_slice()), Some(dark.as_slice())),
        };
        a.into_iter().chain(b)
    }
}

/// The icon the app asked for and how many times it has asked, newest wins. `None` until it
/// asks, so Rune leaves the Dock alone.
#[cfg(target_os = "macos")]
static CURRENT: Mutex<Option<(u64, AppIcon)>> = Mutex::new(None);
/// The event loop has started, so AppKit is ours to call.
#[cfg(target_os = "macos")]
static LAUNCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The app's icon while it runs, in place of the bundle's or executable's. Call it from any
/// thread. A headless run sets nothing. Fails when the bytes aren't an image. The same as
/// `set_app_icon_choice(AppIcon::Image(bytes))`.
///
/// - **macOS:** `bytes` is an `.icns`, PNG, TIFF or anything else `NSImage` reads, shown as the
///   Dock and app-switcher icon. Before `run`, Rune sets it once the app finishes launching; a
///   later call replaces it. (`AppHandle::set_dock_icon` shows or hides the Dock icon instead.)
/// - **Windows:** `bytes` is a PNG or JPEG, best square and 256 px or more. Each window opened
///   after the call shows it in its title bar, on the taskbar and in Alt+Tab, so call it before
///   `run`.
/// - **Linux:** `bytes` is a PNG or JPEG, best square and 256 px or more. Each window opened
///   after the call carries it, so call it before `run`: on Wayland through
///   `xdg-toplevel-icon-v1` where the compositor has it (KWin, Labwc, Muffin; elsewhere the
///   compositor keeps using the desktop entry), on X11 as `_NET_WM_ICON`. Either way the window
///   shows it in title bars and window switchers when no desktop entry matches the app id.
/// - Does nothing elsewhere.
pub fn set_app_icon(bytes: impl Into<Vec<u8>>) -> Result<(), String> {
    set_app_icon_choice(AppIcon::Image(bytes.into())).map_err(|e| e.replacen("set_app_icon_choice", "set_app_icon", 1))
}

/// The app's icon: the bundle's own, one image, or a light/dark pair. Call it from any thread,
/// before `run` or later; a later call replaces the earlier one. A headless run sets nothing.
/// Fails when any of the bytes aren't an image.
///
/// - **macOS:** the Dock and app-switcher icon, set once the app finishes launching (AppKit
///   paints the bundle's icon over an earlier one). `AppIcon::Bundle` gives back the bundle's
///   compiled icon exactly as macOS shows it. `AppIcon::Pair` follows the app's
///   `effectiveAppearance`, with or without a window open, so an app that forces Light or Dark
///   gets the matching side. Finder's icon for the bundle doesn't change.
/// - **Windows:** as [`set_app_icon`] for `Image`. `Pair` follows the desktop appearance, independent of the window theme. `Bundle` drops the image for windows opened
///   afterwards: they show the icon resource given to `set_app_icon_resource` if the app gave
///   one, else Windows' default window icon (Rune doesn't load the executable's icon by itself).
/// - **Linux:** as [`set_app_icon`] for `Image`. `Pair` follows the desktop appearance.
///   `Bundle` drops the image, so windows opened afterwards carry none and the compositor or
///   window manager finds one through the app's desktop entry.
/// - Does nothing elsewhere.
pub fn set_app_icon_choice(icon: AppIcon) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use std::sync::atomic::Ordering;
        if icon.images().any(|bytes| decode(bytes).is_none()) {
            return Err("set_app_icon_choice: the bytes aren't an image AppKit reads".into());
        }
        {
            let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
            let asked = current.as_ref().map_or(0, |(n, _)| n + 1);
            *current = Some((asked, icon));
        }
        if LAUNCHED.load(Ordering::SeqCst) { crate::platform::main_queue::on_main(apply); }
    }
    #[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
    {
        let icons = icon.shown(false).map(|bytes| {
            let light = WindowIcon::decode(bytes)?;
            let dark = match &icon {
                AppIcon::Pair { dark, .. } => Some(WindowIcon::decode(dark)?),
                _ => None,
            };
            Ok::<_, String>((light, dark))
        }).transpose()?;
        *ICONS.lock().unwrap_or_else(|e| e.into_inner()) = icons;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", all(unix, not(target_os = "macos")))))]
    let _ = icon;
    Ok(())
}

/// Windows: the app's icon from the executable's own icon resource `id` (the one Explorer shows),
/// in place of `set_app_icon`'s bytes: each window loads it at the size it shows with
/// `LoadImageW`, so nothing is decoded or resized at launch. Give the resource bitmap images up to
/// 128 px (a PNG-compressed image larger than that is never asked for). Call it before `run`.
#[cfg(target_os = "windows")]
pub fn set_app_icon_resource(id: u16) {
    *RESOURCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
    *ICONS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(target_os = "windows")]
static RESOURCE: Mutex<Option<u16>> = Mutex::new(None);

#[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
static ICONS: Mutex<Option<(WindowIcon, Option<WindowIcon>)>> = Mutex::new(None);

#[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
#[derive(Clone)]
struct WindowIcon {
    window: Icon,
    #[cfg(target_os = "windows")]
    taskbar: Icon,
}

#[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
impl WindowIcon {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let image = image::load_from_memory(bytes).map_err(|e| format!("set_app_icon_choice: {e}"))?.into_rgba8();
        let at = |px| {
            let rgba = image::imageops::resize(&image, px, px, image::imageops::FilterType::Lanczos3);
            Icon::from_rgba(rgba.into_raw(), px, px).map_err(|e| format!("set_app_icon_choice: {e}"))
        };
        Ok(Self {
            #[cfg(target_os = "windows")]
            window: at(32)?,
            #[cfg(target_os = "windows")]
            taskbar: at(256)?,
            #[cfg(not(target_os = "windows"))]
            window: at(256)?,
        })
    }
}

#[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
pub(crate) fn with_icon(
    attrs: winit::window::WindowAttributes,
    desktop_dark: impl FnOnce() -> bool,
) -> winit::window::WindowAttributes {
    #[cfg(target_os = "windows")]
    use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
    let icons = ICONS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some((light, dark)) = icons {
        let icon = dark.filter(|_| desktop_dark()).unwrap_or(light);
        #[cfg(target_os = "windows")]
        let attrs = attrs.with_taskbar_icon(Some(icon.taskbar));
        return attrs.with_window_icon(Some(icon.window));
    }
    #[cfg(target_os = "windows")]
    if let Some(id) = *RESOURCE.lock().unwrap_or_else(|e| e.into_inner()) {
        // Use bitmap sizes to avoid loading the Windows PNG decoder at startup.
        let at = |px| Icon::from_resource(id, Some(winit::dpi::PhysicalSize::new(px, px))).ok();
        return attrs.with_window_icon(at(32)).with_taskbar_icon(at(128));
    }
    attrs
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[derive(Default)]
pub(crate) struct IconAppearance {
    dark: Option<bool>,
    #[cfg(target_os = "windows")]
    generation: usize,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
impl IconAppearance {
    pub(crate) fn sample(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) -> bool {
        #[cfg(target_os = "windows")]
        let dark = {
            self.generation = super::win32::dark_mode::color_generation();
            super::win32::dark_mode::with_system_theme_query(|| {
                event_loop.system_theme() == Some(winit::window::Theme::Dark)
            })
        };
        #[cfg(target_os = "linux")]
        let dark = {
            let _ = event_loop;
            super::preferences::resolved_linux_dark(None)
        };
        self.dark = Some(dark);
        dark
    }

    pub(crate) fn refresh(&mut self, window: &winit::window::Window, event_loop: &winit::event_loop::ActiveEventLoop) {
        let Some(previous) = self.dark else { return };
        #[cfg(target_os = "windows")]
        if self.generation == super::win32::dark_mode::color_generation() { return; }
        let dark = self.sample(event_loop);
        if previous != dark { apply_pair(window, dark); }
    }
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn apply_pair(window: &winit::window::Window, dark: bool) {
    let icon = {
        let icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
        let Some((day, Some(night))) = icons.as_ref() else { return };
        if dark { night.clone() } else { day.clone() }
    };
    window.set_window_icon(Some(icon.window));
    #[cfg(target_os = "windows")]
    winit::platform::windows::WindowExtWindows::set_taskbar_icon(window, Some(icon.taskbar));
}

/// Whether the app has asked for a custom icon (`AppIcon::Image` or `AppIcon::Pair`) rather
/// than leaving the bundle's/executable's default icon in place.
#[cfg(all(target_os = "macos", test))]
pub(crate) fn has_custom_icon() -> bool {
    CURRENT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|(_, icon)| !matches!(icon, AppIcon::Bundle))
}

/// The event loop exists: registers a one-shot `NSApplicationDidFinishLaunchingNotification`
/// observer so an icon asked for before `run` (or during launch) is applied only after AppKit
/// finishes launching and winit has set the activation policy for bare executables, instead of
/// racing `-[NSApplication finishLaunching]` via an earlier main-queue dispatch.
#[cfg(target_os = "macos")]
pub(crate) fn launched() {
    mac::observe_launch();
}

/// Each turn of the event loop: fallback if AppKit had already finished launching before
/// `launched()` registered its notification observer. Once launch has settled this is one
/// atomic load.
#[cfg(target_os = "macos")]
pub(crate) fn settle() {
    if LAUNCHED.load(std::sync::atomic::Ordering::Acquire) || crate::platform::macos::launching() {
        return;
    }
    mac::finish_launch();
}

#[cfg(target_os = "macos")]
fn decode(bytes: &[u8]) -> Option<objc2::rc::Retained<objc2_app_kit::NSImage>> {
    use objc2::AnyThread;
    use objc2_app_kit::NSImage;
    use objc2_foundation::NSData;
    // NSImage may be created and read on any thread; it's nil for data it can't read.
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes))?;
    // An image with no readable representation has no size.
    let size = image.size();
    (size.width > 0.0 && size.height > 0.0).then_some(image)
}

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac::apply;

#[cfg(test)]
#[path = "app_icon_tests.rs"]
mod tests;
