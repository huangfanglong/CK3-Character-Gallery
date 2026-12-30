//! Asks Windows about windows.

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetSystemMetrics, GetWindowRect, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::geometry::Rect;

/// Lets this thread see physical pixels until dropped. Without it, Windows hides the scale of a
/// display from a thread that has another DPI awareness.
pub(crate) struct PhysicalPixels(DPI_AWARENESS_CONTEXT);

impl PhysicalPixels {
    pub fn enter() -> PhysicalPixels {
        // SAFETY: the constant is a valid context, which only concerns this thread.
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        PhysicalPixels(previous)
    }
}

impl Drop for PhysicalPixels {
    fn drop(&mut self) {
        // SAFETY: the context comes from the same thread. It is null only if nothing was changed.
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

/// Where a window is on the screen, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    /// The whole window with its title bar and borders, also the invisible ones for resizing.
    pub window: Rect,
    /// The picture of the program itself. Empty while the window is minimized.
    pub client: Rect,
}

impl Placement {
    /// Nothing if the window is gone.
    pub fn of(hwnd: HWND) -> Option<Placement> {
        let _pixels = PhysicalPixels::enter();
        loop {
            let window = window_rect(hwnd)?;
            let client = client_rect(hwnd)?;
            // If the window moved meanwhile, the two do not belong together.
            if window_rect(hwnd)? == window {
                return Some(Placement { window, client });
            }
        }
    }
}

/// The smallest rectangle around all displays, in physical pixels.
pub(crate) fn screen() -> Rect {
    let _pixels = PhysicalPixels::enter();
    // SAFETY: only asks for a number.
    let metric = |index| unsafe { GetSystemMetrics(index) };
    Rect {
        x: metric(SM_XVIRTUALSCREEN),
        y: metric(SM_YVIRTUALSCREEN),
        width: metric(SM_CXVIRTUALSCREEN),
        height: metric(SM_CYVIRTUALSCREEN),
    }
}

fn window_rect(hwnd: HWND) -> Option<Rect> {
    let mut window = RECT::default();
    // SAFETY: `window` is a valid place, and Windows checks the handle.
    let found = unsafe { GetWindowRect(hwnd, &mut window) } != 0;
    found.then(|| rect(window))
}

fn client_rect(hwnd: HWND) -> Option<Rect> {
    let (mut client, mut corner) = (RECT::default(), POINT::default());
    // SAFETY: as above.
    let found =
        unsafe { GetClientRect(hwnd, &mut client) != 0 && ClientToScreen(hwnd, &mut corner) != 0 };
    found.then(|| Rect {
        x: corner.x,
        y: corner.y,
        ..rect(client)
    })
}

pub(crate) fn rect(rect: RECT) -> Rect {
    Rect {
        x: rect.left,
        y: rect.top,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    }
}
