// SPDX-License-Identifier: GPL-3.0-only

//! The macOS Dock icon's optional build tag and active download badge.

use std::cell::Cell;

use elaris_core::downloads::PublicProgress;
use objc2_05::msg_send;
use objc2_05::rc::{Retained, autoreleasepool};
use objc2_05::runtime::{AnyClass, AnyObject};
use objc2_06::MainThreadMarker;
use objc2_foundation_02::{NSBundle, NSPoint, NSRect, NSSize, NSString};

const CHANNEL_KEY: &str = "ElarisChannel";

/// Brand colours as (r, g, b): the logo's yellow for the pill and the icon background for the text.
const TAG_FILL: (f64, f64, f64) = (1.0, 0.788, 0.122);
/// How strongly the pill's inner edge catches light.
const TAG_EDGE_ALPHA: f64 = 0.35;
const TAG_INK: (f64, f64, f64) = (0.161, 0.169, 0.2);

/// Tag geometry as fractions of the Dock tile. The icon's rounded square ends about 10% in from the tile's
/// edge, so a tag ending at 98% sits over the corner.
const TAG_RIGHT: f64 = 0.98;
const TAG_BOTTOM: f64 = 0.04;
const TAG_HEIGHT: f64 = 0.26;
const TAG_TEXT: f64 = 0.15;
const TAG_PADDING: f64 = 0.07;
/// `NSFontWeightHeavy`.
const TAG_WEIGHT: f64 = 0.56;

/// The channel from the app bundle, or `None` for unbundled runs.
pub(crate) fn channel() -> Option<&'static str> {
    let key = NSString::from_str(CHANNEL_KEY);
    let value = unsafe { NSBundle::mainBundle().objectForInfoDictionaryKey(&key) }?;
    [
        ("stable", "stable"),
        ("alpha", "alpha"),
        ("dev", "dev"),
        ("canary", "canary"),
    ]
    .into_iter()
    .find_map(|(name, channel)| {
        let name = NSString::from_str(name);
        // SAFETY: `isEqual:` takes any object and returns a BOOL.
        let matches: bool = unsafe { msg_send![&*value, isEqual: &*name] };
        matches.then_some(channel)
    })
}

/// The channel's Dock label, or `None` for channels without a tag and unbundled runs.
fn channel_tag() -> Option<&'static str> {
    match channel()? {
        "dev" => Some("DEV"),
        "alpha" => Some("ALPHA"),
        _ => None,
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Overlays {
    tag: Option<&'static str>,
    download: PublicProgress,
}

thread_local! {
    static OVERLAYS: Cell<Overlays> = Cell::new(Overlays::default());
}

/// Shows or removes the build label without changing download progress.
pub(crate) fn set_enabled(enabled: bool) {
    update(|overlays| overlays.tag = enabled.then(channel_tag).flatten());
}

/// Coalesces engine updates onto the main thread, even when no browser window is open.
#[cfg(feature = "ladybird-bridge")]
pub(crate) fn queue_progress(progress: PublicProgress) {
    use std::sync::Mutex;

    static PENDING: Mutex<Option<PublicProgress>> = Mutex::new(None);

    let Some(queue_class) = AnyClass::get("NSOperationQueue") else {
        return;
    };
    if PENDING
        .lock()
        .expect("Dock progress lock poisoned")
        .replace(progress)
        .is_some()
    {
        return;
    }
    let apply = block2::RcBlock::new(|| {
        let progress = PENDING.lock().expect("Dock progress lock poisoned").take();
        if let Some(progress) = progress {
            update(|overlays| overlays.download = progress);
        }
    });
    // SAFETY: mainQueue is Foundation's process-wide queue. It copies the block, which only
    // captures static state, then calls it on the main thread.
    autoreleasepool(|_| unsafe {
        let queue: *mut AnyObject = msg_send![queue_class, mainQueue];
        let _: () = msg_send![queue, addOperationWithBlock: &*apply];
    });
}

fn update(change: impl FnOnce(&mut Overlays)) {
    if MainThreadMarker::new().is_none() || elaris_ui::is_headless() {
        return;
    }
    autoreleasepool(|_| {
        OVERLAYS.with(|current| {
            let mut next = current.get();
            change(&mut next);
            if current.replace(next) != next {
                render(next);
            }
        });
    });
}

fn render(overlays: Overlays) {
    let (Some(app_class), Some(view_class)) =
        (AnyClass::get("NSApplication"), AnyClass::get("NSImageView"))
    else {
        return;
    };
    // SAFETY: AppKit's Dock tile is manipulated only on the main thread. Message arguments match
    // the declared selectors, and the tile retains its new content view.
    unsafe {
        let app: *mut AnyObject = msg_send![app_class, sharedApplication];
        let Some(app) = app.as_ref() else { return };
        let tile: *mut AnyObject = msg_send![app, dockTile];
        let Some(tile) = tile.as_ref() else { return };
        let view = if overlays.tag.is_none() && overlays.download.count == 0 {
            // Nil restores the normal app icon.
            std::ptr::null_mut()
        } else {
            let icon: *mut AnyObject = msg_send![app, applicationIconImage];
            let Some(icon) = icon.as_ref() else { return };
            let size: NSSize = msg_send![tile, size];
            let Some(image) = composited_icon(icon, size, overlays) else {
                return;
            };
            let view: *mut AnyObject = msg_send![view_class, imageViewWithImage: &*image];
            let Some(view_ref) = view.as_ref() else {
                return;
            };
            let _: () = msg_send![view_ref, setFrame: NSRect::new(NSPoint::new(0.0, 0.0), size)];
            view
        };
        let _: () = msg_send![tile, setContentView: view];
        let _: () = msg_send![tile, display];
    }
}

/// Called on the main thread with an NSImage.
unsafe fn composited_icon(
    icon: &AnyObject,
    size: NSSize,
    overlays: Overlays,
) -> Option<Retained<AnyObject>> {
    let image_class = AnyClass::get("NSImage")?;
    let path_class = AnyClass::get("NSBezierPath")?;
    // SAFETY: the owned image comes from alloc/init; drawing is bracketed by lock/unlockFocus.
    unsafe {
        let image: *mut AnyObject = msg_send![image_class, alloc];
        let image: *mut AnyObject = msg_send![image, initWithSize: size];
        let image = Retained::from_raw(image)?;
        let _: () = msg_send![&*image, lockFocus];
        let _: () = msg_send![
            icon,
            drawInRect: NSRect::new(NSPoint::new(0.0, 0.0), size),
            fromRect: NSRect::ZERO,
            operation: 2usize, // NSCompositingOperationSourceOver
            fraction: 1.0f64
        ];
        // The download indicator owns the lower-right corner while transfers are active.
        if let (0, Some(tag)) = (overlays.download.count, overlays.tag) {
            draw_tag(path_class, size, tag);
        }
        if overlays.download.count > 0 {
            draw_download(path_class, size, overlays.download);
        }
        let _: () = msg_send![&*image, unlockFocus];
        Some(image)
    }
}

/// Draws the existing build pill in the bottom-right corner.
unsafe fn draw_tag(path_class: &AnyClass, size: NSSize, label: &str) {
    // SAFETY: documented AppKit drawing selectors; the caller holds the image focus.
    unsafe {
        let (w, h) = (size.width, size.height);
        let label = NSString::from_str(label);
        let Some(attributes) = text_attributes(h * TAG_TEXT, TAG_INK) else {
            return;
        };
        let text: NSSize = msg_send![&*label, sizeWithAttributes: attributes];
        let pill_h = h * TAG_HEIGHT;
        let pill_w = (text.width + 2.0 * w * TAG_PADDING).max(pill_h);
        let pill = NSRect::new(
            NSPoint::new(w * TAG_RIGHT - pill_w, h * TAG_BOTTOM),
            NSSize::new(pill_w, pill_h),
        );
        let radius = pill_h / 2.0;
        let shape: *mut AnyObject = msg_send![path_class, bezierPathWithRoundedRect: pill, xRadius: radius, yRadius: radius];
        if let Some(context_class) = AnyClass::get("NSGraphicsContext") {
            let _: () = msg_send![context_class, saveGraphicsState];
            if let Some(shadow_class) = AnyClass::get("NSShadow") {
                let shadow: *mut AnyObject = msg_send![shadow_class, new];
                if let Some(shadow) = Retained::from_raw(shadow) {
                    let _: () =
                        msg_send![&*shadow, setShadowColor: color_alpha((0.0, 0.0, 0.0), 0.45)];
                    let _: () = msg_send![&*shadow, setShadowBlurRadius: h * 0.03];
                    let _: () = msg_send![&*shadow, setShadowOffset: NSSize::new(0.0, -h * 0.01)];
                    let _: () = msg_send![&*shadow, set];
                }
            }
            let _: () = msg_send![color(TAG_FILL), setFill];
            let _: () = msg_send![shape, fill];
            let _: () = msg_send![context_class, restoreGraphicsState];
        }
        let inset = (h * 0.006).max(0.5);
        let edge_rect = NSRect::new(
            NSPoint::new(pill.origin.x + inset, pill.origin.y + inset),
            NSSize::new(pill_w - 2.0 * inset, pill_h - 2.0 * inset),
        );
        let edge_radius = radius - inset;
        let edge: *mut AnyObject = msg_send![path_class, bezierPathWithRoundedRect: edge_rect, xRadius: edge_radius, yRadius: edge_radius];
        let _: () = msg_send![color_alpha((1.0, 1.0, 1.0), TAG_EDGE_ALPHA), setStroke];
        let _: () = msg_send![edge, setLineWidth: 2.0 * inset];
        let _: () = msg_send![edge, stroke];
        let origin = NSPoint::new(
            pill.origin.x + (pill_w - text.width) / 2.0,
            pill.origin.y + (pill_h - text.height) / 2.0,
        );
        let _: () = msg_send![&*label, drawAtPoint: origin, withAttributes: attributes];
    }
}

/// Draws a count inside a progress ring in the build pill's lower-right slot.
unsafe fn draw_download(path_class: &AnyClass, size: NSSize, progress: PublicProgress) {
    const FILL: (f64, f64, f64) = (0.94, 0.97, 1.0);
    const TRACK: (f64, f64, f64) = (0.64, 0.78, 0.96);
    const ACCENT: (f64, f64, f64) = (0.10, 0.42, 0.89);

    let edge = size.width.min(size.height);
    let center = NSPoint::new(edge * 0.80, edge * 0.23);
    let radius = edge * 0.155;
    let stroke = edge * 0.046;
    let circle = NSRect::new(
        NSPoint::new(center.x - radius, center.y - radius),
        NSSize::new(2.0 * radius, 2.0 * radius),
    );
    let label = if progress.count > 99 {
        "99+".to_owned()
    } else {
        progress.count.to_string()
    };
    let font_size = edge * if label.len() > 1 { 0.128 } else { 0.168 };
    // SAFETY: the caller holds the image focus; selectors use AppKit's CGFloat and NSGeometry types.
    unsafe {
        let disk: *mut AnyObject = msg_send![path_class, bezierPathWithOvalInRect: circle];
        let _: () = msg_send![color(FILL), setFill];
        let _: () = msg_send![disk, fill];
        let _: () = msg_send![color(TRACK), setStroke];
        let _: () = msg_send![disk, setLineWidth: stroke];
        let _: () = msg_send![disk, stroke];
        // A fixed arc indicates unknown length without animating the Dock or pretending a percentage.
        let _: () = msg_send![color(ACCENT), setStroke];
        match progress.percent {
            Some(0) => {}
            Some(100) => {
                let _: () = msg_send![disk, stroke];
            }
            percent => {
                let sweep = percent.map_or(90.0, |percent| f64::from(percent) * 3.6);
                let arc: *mut AnyObject = msg_send![path_class, bezierPath];
                let _: () = msg_send![
                    arc, appendBezierPathWithArcWithCenter: center
                    radius: radius startAngle: 90.0f64 endAngle: 90.0 - sweep clockwise: true
                ];
                let _: () = msg_send![arc, setLineWidth: stroke];
                let _: () = msg_send![arc, stroke];
            }
        }
        if let Some(attributes) = text_attributes(font_size, TAG_INK) {
            let label = NSString::from_str(&label);
            let text: NSSize = msg_send![&*label, sizeWithAttributes: attributes];
            let origin = NSPoint::new(center.x - text.width / 2.0, center.y - text.height / 2.0);
            let _: () = msg_send![&*label, drawAtPoint: origin, withAttributes: attributes];
        }
    }
}

/// Returns autoreleased text attributes for drawing in the current pool.
unsafe fn text_attributes(size: f64, ink: (f64, f64, f64)) -> Option<*mut AnyObject> {
    let font_class = AnyClass::get("NSFont")?;
    let dictionary_class = AnyClass::get("NSMutableDictionary")?;
    // SAFETY: AppKit produces the font, colour and autoreleased dictionary on the main thread.
    unsafe {
        let font: *mut AnyObject =
            msg_send![font_class, systemFontOfSize: size, weight: TAG_WEIGHT];
        let attributes: *mut AnyObject = msg_send![dictionary_class, dictionary];
        let _: () = msg_send![attributes, setObject: font, forKey: &*NSString::from_str("NSFont")];
        let _: () =
            msg_send![attributes, setObject: color(ink), forKey: &*NSString::from_str("NSColor")];
        Some(attributes)
    }
}

fn color((r, g, b): (f64, f64, f64)) -> *mut AnyObject {
    color_alpha((r, g, b), 1.0)
}

fn color_alpha((r, g, b): (f64, f64, f64), alpha: f64) -> *mut AnyObject {
    let Some(class) = AnyClass::get("NSColor") else {
        return std::ptr::null_mut();
    };
    // SAFETY: `colorWithSRGBRed:green:blue:alpha:` takes four CGFloats and returns an autoreleased colour.
    unsafe { msg_send![class, colorWithSRGBRed: r, green: g, blue: b, alpha: alpha] }
}
