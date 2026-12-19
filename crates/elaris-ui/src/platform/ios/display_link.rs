//! `CADisplayLink` pacing handle and `UIApplication` foreground/background notification
//! observers for `RuneView`.

#![allow(unsafe_code)]

use std::ptr;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_foundation::NSString;

use super::machine::Event;
use super::view::step_view;

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

/// Thread-safe handle allowing background wakers and timed main-queue callbacks to reach a live
/// `RuneView` without ever dereferencing a freed pointer. Both clearing (`dealloc`/`Destroy`) and
/// reading happen exclusively on UIKit's main thread.
pub(super) struct WakeSlot {
    view_ptr: Mutex<usize>,
}

impl WakeSlot {
    pub(super) fn new(view: *mut AnyObject) -> Arc<Self> {
        Arc::new(Self {
            view_ptr: Mutex::new(view as usize),
        })
    }

    pub(super) fn clear(&self) {
        *self.view_ptr.lock().unwrap_or_else(|e| e.into_inner()) = 0;
    }

    pub(super) fn live_ptr(&self) -> *mut AnyObject {
        (*self.view_ptr.lock().unwrap_or_else(|e| e.into_inner())) as *mut AnyObject
    }
}

struct DisplayLinkIvars {
    slot: Arc<WakeSlot>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "RuneIosDisplayLinkTarget"]
    #[ivars = DisplayLinkIvars]
    struct DisplayLinkTarget;

    impl DisplayLinkTarget {
        #[unsafe(method(onDisplayLink:))]
        fn on_display_link(&self, _link: *mut AnyObject) {
            let ptr = self.ivars().slot.live_ptr();
            if !ptr.is_null() {
                // SAFETY: main-thread `CADisplayLink` callback while `WakeSlot` points to a live `RuneView`.
                unsafe { step_view(ptr, Event::DisplayLinkTick) };
            }
        }
    }
);

impl DisplayLinkTarget {
    fn new(slot: Arc<WakeSlot>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(DisplayLinkIvars { slot });
        // SAFETY: `NSObject`'s `init` initializes a freshly allocated instance.
        unsafe { msg_send![super(this), init] }
    }
}

unsafe fn scene_display_link(
    slot: &Arc<WakeSlot>,
    target: &DisplayLinkTarget,
) -> Option<Retained<AnyObject>> {
    let view = slot.live_ptr();
    if view.is_null() {
        return None;
    }
    // SAFETY: `WakeSlot` is read on UIKit's main thread and contains a live RuneView pointer.
    let window: *mut AnyObject = unsafe { msg_send![&*view, window] };
    if window.is_null() {
        return None;
    }
    // SAFETY: `UIWindow.windowScene` is available on modern UIKit; selector checks guard older OSes.
    let has_scene_selector = unsafe {
        msg_send![&*window, respondsToSelector: sel!(windowScene)]
    };
    if !has_scene_selector {
        return None;
    }
    // SAFETY: selector presence was checked above, and `window` remains live on the main thread.
    let scene: *mut AnyObject = unsafe { msg_send![&*window, windowScene] };
    if scene.is_null() {
        return None;
    }
    // SAFETY: runtime-check the scene-scoped display-link selector before invoking it.
    let supports_scene_link = unsafe {
        msg_send![&*scene, respondsToSelector: sel!(displayLinkWithTarget:selector:)]
    };
    if !supports_scene_link {
        return None;
    }
    // SAFETY: UIWindowScene returns an autoreleased CADisplayLink that targets this live object.
    unsafe {
        msg_send![&*scene, displayLinkWithTarget: target, selector: sel!(onDisplayLink:)]
    }
}

/// Owns a lazy `CADisplayLink` attached to `NSRunLoop.mainRunLoop` in common modes.
#[derive(Default)]
pub(super) struct DisplayLink {
    link: Option<Retained<AnyObject>>,
    _target: Option<Retained<DisplayLinkTarget>>,
}

impl DisplayLink {
    unsafe fn ensure(&mut self, slot: &Arc<WakeSlot>) {
        if self.link.is_some() {
            return;
        }
        let Some(link_cls) = AnyClass::get(c"CADisplayLink") else {
            return;
        };
        let target = DisplayLinkTarget::new(Arc::clone(slot));
        // Prefer the scene's display link: UIKit retargets it when its window moves to another
        // display. Older systems fall back to CADisplayLink's native default cadence.
        let scene_link = unsafe { scene_display_link(slot, &target) };
        // SAFETY: `CADisplayLink.displayLinkWithTarget:selector:` returns an autoreleased link.
        let link: Option<Retained<AnyObject>> = scene_link.or_else(|| unsafe {
            msg_send![link_cls, displayLinkWithTarget: &*target, selector: sel!(onDisplayLink:)]
        });
        let Some(link) = link else { return };
        // Leave the native default frame-rate range intact. UIKit follows the scene display's
        // available cadence and applies system policy such as Low Power Mode and thermal limits.
        unsafe {
            let _: () = msg_send![&*link, setPaused: true];
            if let Some(rl_cls) = AnyClass::get(c"NSRunLoop") {
                let run_loop: *mut AnyObject = msg_send![rl_cls, mainRunLoop];
                if !run_loop.is_null() {
                    let mode = NSString::from_str("kCFRunLoopCommonModes");
                    let _: () = msg_send![&*link, addToRunLoop: run_loop, forMode: &*mode];
                }
            }
        }
        self.link = Some(link);
        self._target = Some(target);
    }

    pub(super) unsafe fn set_paused(&mut self, slot: &Arc<WakeSlot>, paused: bool) {
        if !paused {
            // SAFETY: main-thread `RuneView` initialization.
            unsafe { self.ensure(slot) };
        }
        if let Some(link) = &self.link {
            // SAFETY: `CADisplayLink.paused` is a standard main-thread property.
            unsafe {
                let _: () = msg_send![&**link, setPaused: paused];
            }
        }
    }

    pub(super) unsafe fn invalidate(&mut self) {
        if let Some(link) = self.link.take() {
            // SAFETY: invalidating detaches the link from its run loop and breaks its retain on target.
            unsafe {
                let _: () = msg_send![&*link, invalidate];
            }
        }
        self._target = None;
    }
}

/// Registers `UIApplication` foreground/background observers forwarding into `RuneView`.
pub(super) unsafe fn register_lifecycle_observers(slot: Arc<WakeSlot>) -> Vec<Retained<AnyObject>> {
    let Some(center_cls) = AnyClass::get(c"NSNotificationCenter") else {
        return Vec::new();
    };
    // SAFETY: `NSNotificationCenter.defaultCenter` is a process-lifetime singleton.
    let center: Retained<AnyObject> = unsafe { msg_send![center_cls, defaultCenter] };
    let pairs: &[(&str, Event)] = &[
        ("UIApplicationDidEnterBackgroundNotification", Event::Backgrounded),
        ("UIApplicationWillEnterForegroundNotification", Event::Foregrounded),
        ("UIApplicationDidBecomeActiveNotification", Event::Foregrounded),
    ];
    let mut tokens = Vec::with_capacity(pairs.len());
    for &(name, event) in pairs {
        let slot_cb = Arc::clone(&slot);
        let block = RcBlock::new(move |_: *mut AnyObject| {
            let ptr = slot_cb.live_ptr();
            if !ptr.is_null() {
                // SAFETY: UIKit delivers app lifecycle notifications on the main thread while `slot` is live.
                unsafe { step_view(ptr, event) };
            }
        });
        let ns_name = NSString::from_str(name);
        // SAFETY: `addObserverForName:object:queue:usingBlock:` returns a retained token we remove on teardown.
        let token: Option<Retained<AnyObject>> = unsafe {
            msg_send![
                &*center,
                addObserverForName: &*ns_name,
                object: ptr::null::<AnyObject>(),
                queue: ptr::null::<AnyObject>(),
                usingBlock: &*block
            ]
        };
        if let Some(token) = token {
            tokens.push(token);
        }
    }
    tokens
}

/// Removes all notification tokens previously returned by [`register_lifecycle_observers`].
pub(super) unsafe fn remove_lifecycle_observers(observers: &mut Vec<Retained<AnyObject>>) {
    if observers.is_empty() {
        return;
    }
    if let Some(center_cls) = AnyClass::get(c"NSNotificationCenter") {
        // SAFETY: `NSNotificationCenter.defaultCenter` is a process-lifetime singleton.
        let center: Retained<AnyObject> = unsafe { msg_send![center_cls, defaultCenter] };
        for token in observers.drain(..) {
            // SAFETY: each `token` was returned by `addObserverForName:object:queue:usingBlock:`.
            unsafe {
                let _: () = msg_send![&*center, removeObserver: &*token];
            }
        }
    } else {
        observers.clear();
    }
}
