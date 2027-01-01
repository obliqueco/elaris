//! Desktop popups share the owner's keyboard focus. Wayland has its own backend.

use std::sync::Arc;

use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(target_os = "linux", x11))]
use crate::platform::x11;
#[cfg(target_os = "windows")]
use crate::platform::win32;

pub(super) fn create(event_loop: &ActiveEventLoop, owner: &Arc<Window>, rect: [i32; 4]) -> Option<Arc<Window>> {
    let [_, _, w, h] = rect;
    if w <= 0 || h <= 0 { return None; }
    let attrs = Window::default_attributes()
        .with_visible(false)
        .with_active(false)
        .with_transparent(true)
        .with_decorations(false)
        .with_resizable(false)
        .with_inner_size(PhysicalSize::new(w as u32, h as u32));

    #[cfg(target_os = "macos")]
    let attrs = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attrs.with_accepts_first_mouse(true).with_has_shadow(false)
    };
    #[cfg(target_os = "windows")]
    let attrs = {
        use winit::platform::windows::WindowAttributesExtWindows;
        attrs.with_owner_window(win32::hwnd(owner)? as isize)
            .with_skip_taskbar(true)
            .with_undecorated_shadow(false)
            .with_no_redirection_bitmap(true)
    };
    #[cfg(all(target_os = "linux", x11))]
    let parent = x11::window_ids(owner)?.0;
    #[cfg(all(target_os = "linux", x11))]
    let attrs = {
        use winit::platform::x11::{WindowAttributesExtX11, WindowType};
        attrs.with_override_redirect(true).with_x11_window_type(vec![WindowType::PopupMenu])
    };
    #[cfg(not(target_os = "macos"))]
    let attrs = attrs.with_position(position(owner, rect)?);

    let window = Arc::new(event_loop.create_window(attrs).ok()?);
    #[cfg(target_os = "macos")]
    {
        macos::configure(&window)?;
        macos::place(&window, owner, rect)?;
    }
    #[cfg(target_os = "windows")]
    win32::apply_hwnd_styles(win32::hwnd(&window)?, true, true);
    #[cfg(all(target_os = "linux", x11))]
    {
        use crate::window::spec::{TransientOutcome, TransientParent};
        let parent = TransientParent::X11Window(parent);
        if !matches!(x11::transient::apply(&window, &parent, false), TransientOutcome::Applied) {
            return None;
        }
    }
    Some(window)
}

pub(super) fn protect(window: &Window, exclude: bool) -> bool {
    #[cfg(target_os = "windows")]
    return win32::set_exclude_from_capture(window, exclude);
    #[cfg(target_os = "macos")]
    crate::platform::macos::set_exclude_from_capture(window, exclude);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = (window, exclude);
    #[cfg(not(target_os = "windows"))]
    true
}

pub(super) fn reveal(window: &Window, owner: &Window) {
    #[cfg(target_os = "macos")]
    macos::reveal(window, owner);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = owner;
        window.set_visible(true);
    }
}

#[cfg(not(target_os = "macos"))]
fn position(owner: &Window, [x, y, _, _]: [i32; 4]) -> Option<winit::dpi::PhysicalPosition<i32>> {
    if !cfg!(any(target_os = "windows", all(target_os = "linux", x11))) { return None; }
    let origin = owner.inner_position().ok()?;
    Some(winit::dpi::PhysicalPosition::new(origin.x.checked_add(x)?, origin.y.checked_add(y)?))
}

pub(super) fn place(window: &Window, owner: &Window, rect: [i32; 4]) -> bool {
    let [_, _, w, h] = rect;
    if w <= 0 || h <= 0 { return false; }
    #[cfg(target_os = "macos")]
    { macos::place(window, owner, rect).is_some() }
    #[cfg(not(target_os = "macos"))]
    {
        let Some(origin) = position(owner, rect) else { return false };
        #[cfg(target_os = "windows")]
        win32::set_window_rect(window, origin.into(), (w as u32, h as u32));
        #[cfg(not(target_os = "windows"))]
        {
            window.set_outer_position(origin);
            let _requested = window.request_inner_size(PhysicalSize::new(w as u32, h as u32));
        }
        true
    }
}

pub(super) fn bounds(owner: &Window) -> Option<[f32; 4]> {
    #[cfg(target_os = "macos")]
    {
        use crate::platform::macos::{content_origin, window_geometry};
        let (cx, cy) = content_origin(owner)?;
        let (_, [x, y, w, h], _) = window_geometry(owner)?;
        Some([x - cx, y - cy, w, h])
    }
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(all(target_os = "linux", x11))]
        x11::window_ids(owner)?;
        let origin = position(owner, [0; 4])?;
        let monitor = owner.current_monitor()?;
        let area: ((i32, i32), (u32, u32)) = (monitor.position().into(), monitor.size().into());
        #[cfg(target_os = "windows")]
        let area = win32::work_area(&monitor).unwrap_or(area);
        #[cfg(all(target_os = "linux", x11))]
        let area = x11::wm_state::work_area(area.0, area.1).unwrap_or(area);
        let ((x, y), (w, h)) = area;
        let scale = owner.scale_factor() as f32;
        Some([(x - origin.x) as f32 / scale, (y - origin.y) as f32 / scale, w as f32 / scale, h as f32 / scale])
    }
}
