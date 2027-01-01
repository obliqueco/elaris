//! winit makes even borderless windows eligible to become key and main on click.

#![allow(unsafe_code)]

use std::ffi::CString;

use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::sel;
use objc2_app_kit::{NSWindowAnimationBehavior, NSWindowOrderingMode};
use winit::window::Window;

use crate::platform::macos::{content_origin, kvo_observed, ns_window, set_window_frame};

unsafe extern "C" fn refuse_focus(_: &AnyObject, _: Sel) -> Bool {
    Bool::NO
}

pub(super) fn configure(window: &Window) -> Option<()> {
    let ns = ns_window(window)?;
    let object: &AnyObject = &ns;
    // SAFETY: winit owns this live window on the AppKit main thread.
    if unsafe { kvo_observed(object) } { return None; }
    let base = object.class();
    let name = CString::new(format!("ElarisPopup_{}", base.name().to_string_lossy())).ok()?;
    let class = match ClassBuilder::new(&name, base) {
        Some(mut builder) => {
            // SAFETY: both NSWindow selectors take no arguments and return BOOL.
            unsafe {
                builder.add_method(sel!(canBecomeKeyWindow), refuse_focus as unsafe extern "C" fn(_, _) -> _);
                builder.add_method(sel!(canBecomeMainWindow), refuse_focus as unsafe extern "C" fn(_, _) -> _);
            }
            builder.register()
        }
        None => AnyClass::get(&name)?,
    };
    // SAFETY: this instance alone adopts an ivar-free subclass of its current class,
    // preserving winit's layout and deallocation. Never replace a KVO subclass.
    unsafe { AnyObject::set_class(object, class) };
    ns.setAnimationBehavior(NSWindowAnimationBehavior::None);
    ns.setExcludedFromWindowsMenu(true);
    ns.setAcceptsMouseMovedEvents(true);
    Some(())
}

pub(super) fn place(window: &Window, owner: &Window, rect: [i32; 4]) -> Option<()> {
    let (cx, cy) = content_origin(owner)?;
    let scale = owner.scale_factor() as f32;
    let [x, y, w, h] = rect.map(|v| v as f32 / scale);
    set_window_frame(window, [cx + x, cy + y, w, h]);
    Some(())
}

pub(super) fn reveal(window: &Window, owner: &Window) {
    let (Some(child), Some(parent)) = (ns_window(window), ns_window(owner)) else { return };
    // SAFETY: both windows are live on the main thread. The newly created popup
    // is distinct from its owner and cannot be its ancestor.
    unsafe { parent.addChildWindow_ordered(&child, NSWindowOrderingMode::Above) };
    child.orderFront(None);
}
