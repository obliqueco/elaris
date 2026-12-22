// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::WindowHandle;
use objc2_05::{msg_send, rc::Retained};
use objc2_06::{AnyThread, rc::autoreleasepool};
use objc2_app_kit_02::{
    NSBackingStoreType, NSColor, NSScreen, NSStatusWindowLevel, NSWindow,
    NSWindowAnimationBehavior, NSWindowOrderingMode, NSWindowStyleMask, NSWorkspace,
};
use objc2_app_kit_06::NSSound;
use objc2_foundation_02::{MainThreadMarker, NSRect};
use objc2_foundation_06::NSData;
use std::{sync::mpsc, time::Duration};

use super::window;

const TIMELINE_FPS: f64 = 60.;

pub(crate) fn window_size(minimum: (f32, f32)) -> (f32, f32) {
    let mut width = 1280.;
    if !elaris_ui::is_headless()
        && let Some(screen) = MainThreadMarker::new().and_then(NSScreen::mainScreen)
    {
        let area = screen.visibleFrame().size;
        width = (area.width as f32 - 48.)
            .min((area.height as f32 - 48.) * 1.6)
            .min(width);
    }
    (
        width.round().max(minimum.0),
        (width / 1.6).round().max(minimum.1),
    )
}

#[derive(Default)]
pub(crate) struct Launch {
    backdrops: Vec<Retained<NSWindow>>,
    music: Option<mpsc::Sender<()>>,
    shadow_to_restore: Option<WindowHandle>,
    waiting_since: Option<f64>,
    started: Option<f64>,
    pub frame: f32,
}

impl Launch {
    pub fn showing(&self) -> bool {
        self.started.is_some()
    }

    pub fn advance(&mut self, id: u64, clock: f64) -> bool {
        if !self.showing() && !elaris_ui::is_headless() {
            let Some(handle) =
                crate::app::native_window(id).filter(|_| window::application_active())
            else {
                return clock - *self.waiting_since.get_or_insert(clock) < 0.5;
            };
            self.backdrops = window::with_window(&handle, backdrops).unwrap_or_default();
            self.music = start_music();
            if window::with_window(&handle, |w| {
                let shadow = w.hasShadow();
                w.setHasShadow(false);
                shadow
            }) == Some(true)
            {
                self.shadow_to_restore = Some(handle);
            }
        }
        let elapsed = clock - *self.started.get_or_insert(clock);
        self.frame = (elapsed * TIMELINE_FPS) as f32;
        if self.frame >= 266. {
            self.restore_shadow();
        }
        if self.frame >= 447. {
            self.hide_backdrops();
        } else {
            let opacity = dim(self.frame).into();
            for panel in &self.backdrops {
                unsafe { panel.setAlphaValue(opacity) };
            }
        }
        self.frame < 600.
    }

    fn hide_backdrops(&mut self) {
        for panel in self.backdrops.drain(..) {
            panel.orderOut(None);
        }
    }

    fn restore_shadow(&mut self) {
        if let Some(handle) = self.shadow_to_restore.take() {
            window::with_window(&handle, |w| w.setHasShadow(true));
        }
    }
}

impl Drop for Launch {
    fn drop(&mut self) {
        self.hide_backdrops();
        self.restore_shadow();
    }
}

fn backdrops(owner: &NSWindow) -> Vec<Retained<NSWindow>> {
    let (Some(main), Some(screen)) = (MainThreadMarker::new(), owner.screen()) else {
        return Vec::new();
    };
    unsafe {
        let workspace = NSWorkspace::sharedWorkspace();
        let reduced: bool = msg_send![&workspace, accessibilityDisplayShouldReduceTransparency];
        if reduced {
            return Vec::new();
        }
    }
    let (desktop, menu_bar) = backdrop_frames(screen.frame(), screen.visibleFrame());
    let panel = dim_panel(main, desktop);
    unsafe {
        panel.orderWindow_relativeTo(NSWindowOrderingMode::NSWindowBelow, owner.windowNumber());
    }
    let mut panels = vec![panel];
    if let Some(frame) = menu_bar {
        let strip = dim_panel(main, frame);
        strip.setLevel(NSStatusWindowLevel + 1);
        strip.orderFront(None);
        panels.push(strip);
    }
    panels
}

fn backdrop_frames(mut screen: NSRect, visible: NSRect) -> (NSRect, Option<NSRect>) {
    let height = screen.max().y - visible.max().y;
    if height <= 0. {
        return (screen, None);
    }
    let mut bar = screen;
    bar.origin.y = visible.max().y;
    bar.size.height = height;
    screen.size.height -= height;
    (screen, Some(bar))
}

fn dim_panel(main: MainThreadMarker, frame: NSRect) -> Retained<NSWindow> {
    unsafe {
        let panel = NSWindow::initWithContentRect_styleMask_backing_defer(
            main.alloc(),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::NSBackingStoreBuffered,
            false,
        );
        panel.setReleasedWhenClosed(false);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setExcludedFromWindowsMenu(true);
        panel.setHidesOnDeactivate(true);
        panel.setIgnoresMouseEvents(true);
        panel.setHasShadow(false);
        panel.setBackgroundColor(Some(&NSColor::blackColor()));
        panel.setAlphaValue(0.);
        panel
    }
}

fn dim(frame: f32) -> f32 {
    let t = (frame / 82.).min((447. - frame) / 139.).clamp(0., 1.);
    0.87 * t * t * (3. - 2. * t)
}

fn start_music() -> Option<mpsc::Sender<()>> {
    let (lifetime, stopped) = mpsc::channel();
    let start = std::time::Instant::now();
    std::thread::Builder::new()
        .name("first-launch-music".into())
        .spawn(move || {
            autoreleasepool(|_| {
                let data =
                    NSData::with_bytes(include_bytes!("../../../assets/audio/first-launch.m4a"));
                let Some(sound) = NSSound::initWithData(NSSound::alloc(), &data) else {
                    return;
                };
                if !matches!(stopped.try_recv(), Err(mpsc::TryRecvError::Empty)) || !sound.play() {
                    return;
                }
                sound.setCurrentTime(start.elapsed().as_secs_f64());
                let _ = stopped.recv_timeout(Duration::from_secs_f64(sound.duration()));
                sound.stop();
            });
        })
        .ok()?;
    Some(lifetime)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation_02::{NSPoint, NSSize};

    #[test]
    fn only_the_menu_bar_strip_goes_above_the_browser() {
        let screen = NSRect::new(NSPoint::new(-1710., 100.), NSSize::new(1710., 1107.));
        let visible = NSRect::new(NSPoint::new(-1710., 217.), NSSize::new(1710., 956.));
        let (desktop, bar) = backdrop_frames(screen, visible);
        let bar = bar.unwrap();
        assert_eq!(bar.origin, NSPoint::new(-1710., 1173.));
        assert_eq!(bar.size, NSSize::new(1710., 34.));
        assert_eq!(desktop.origin, screen.origin);
        assert_eq!(desktop.max().y, bar.origin.y);
    }

    #[test]
    fn a_side_dock_without_a_menu_bar_needs_no_strip() {
        let screen = NSRect::new(NSPoint::ZERO, NSSize::new(1920., 1080.));
        let visible = NSRect::new(NSPoint::new(80., 0.), NSSize::new(1840., 1080.));
        assert_eq!(backdrop_frames(screen, visible), (screen, None));
    }
}
