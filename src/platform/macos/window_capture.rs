// SPDX-License-Identifier: GPL-3.0-only

//! Captures the visible display composite for a browser window. This includes native glass
//! mirror windows that macOS treats as separate windows from the Rune window.

use std::path::Path;

use objc2_06::AnyThread;
use objc2_06::runtime::AnyObject;
use objc2_app_kit_06::{NSBitmapImageFileType, NSBitmapImageRep, NSBitmapImageRepPropertyKey};
use objc2_core_foundation_06::{CGPoint, CGRect, CGSize};
#[allow(deprecated)]
use objc2_core_graphics_06::{
    CGWindowImageOption, CGWindowListCreateImage, CGWindowListOption, kCGNullWindowID,
};
use objc2_foundation_02::MainThreadMarker;
use objc2_foundation_06::{NSDictionary, NSURL};

/// Capture the on-screen browser window and save it as a PNG at `path`.
pub(crate) fn capture(window_id: u64, path: &Path) -> Result<(), String> {
    let window = crate::app::native_window(window_id)
        .ok_or_else(|| "the browser window is no longer available".to_owned())?;
    let frame = crate::platform::macos::window::with_window(&window, |native| {
        let frame = native.frame();
        let main = MainThreadMarker::new().expect("window capture runs on the main thread");
        let screen = objc2_app_kit_02::NSScreen::mainScreen(main)
            .expect("AppKit has a main screen while a window is open");
        let screen_frame = screen.frame();
        CGRect::new(
            CGPoint::new(
                frame.origin.x,
                screen_frame.origin.y + screen_frame.size.height
                    - frame.origin.y
                    - frame.size.height,
            ),
            CGSize::new(frame.size.width, frame.size.height),
        )
    })
    .ok_or_else(|| "could not read the browser window frame".to_owned())?;

    // This deprecated Quartz API remains available on macOS 14, which Elaris supports. It
    // captures the visible desktop composite within the frame, including the separate glass panel.
    #[allow(deprecated)]
    let image = CGWindowListCreateImage(
        frame,
        CGWindowListOption::OptionOnScreenOnly,
        kCGNullWindowID,
        CGWindowImageOption::Default,
    )
    .ok_or_else(|| "macOS did not return an image for the browser window".to_owned())?;

    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
    let properties = NSDictionary::<NSBitmapImageRepPropertyKey, AnyObject>::new();
    // SAFETY: `properties` is an empty dictionary, so it contains no values with an invalid type.
    let data = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &properties)
    }
    .ok_or_else(|| "macOS could not encode the screenshot as PNG".to_owned())?;

    let path = path.to_string_lossy();
    let path = objc2_foundation_06::NSString::from_str(&path);
    let file_url = NSURL::fileURLWithPath(&path);
    if !data.writeToURL_atomically(&file_url, true) {
        return Err("macOS could not write the screenshot file".to_owned());
    }
    Ok(())
}
