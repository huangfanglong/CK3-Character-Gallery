//! The windows over the game: one for the dock, one for the portrait frame. Both are always on
//! top, are left out of recordings, and never take the keyboard from the game by themselves.

use capture::Game;
use capture::geometry::{Crop, Rect};
use rune::{
    App, AppHandle, DisplayTarget, KeyPolicy, OverlayHandle, OverlayInput, OverlayLevel,
    OverlayOptions, OverlayPlacement, OverlaySpec,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

use super::DockState;
use super::frame::{FrameView, frame_view};
use super::view::{DockView, dock_view, poll};
use crate::gallery::Gallery;
use crate::windows::{display_with, is_on_display, own_window, set_takes_keyboard};

pub const DOCK_TITLE: &str = "Bloodline CK3 game dock";
pub const FRAME_TITLE: &str = "Bloodline CK3 portrait frame";

/// Large enough for every panel and menu of the dock, in points. The rest stays invisible and
/// lets every click through to the game.
pub const DOCK_SIZE: (f32, f32) = (704.0, 480.0);

/// How far the dock's window reaches above the screen, in pixels.
///
/// Who throws the pointer against the edge of the screen aims beyond it. Windows stops the
/// pointer at the edge, but Rune hears where it aimed. That has to count as pointing at the dock.
const LIFT: f32 = 800.0;

/// Where a window over the game is: its display, and its place there in points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    screen: (i32, i32),
    scale: f32,
    rect: [f32; 4],
    /// How much of the window is above the game.
    lift: f32,
}

pub struct Surface {
    dock: OverlayHandle<DockView>,
    frame: OverlayHandle<FrameView>,
    dock_place: Option<Placement>,
    frame_place: Option<Placement>,
    /// Windows may have moved the windows, so what is known about their places is not certain.
    displaced: bool,
}

impl Surface {
    pub fn new(app: &mut App<Gallery>, handle: AppHandle<Gallery>) -> Surface {
        let options = |level, keys| OverlayOptions {
            level,
            keys,
            input: OverlayInput::Regions,
            exclude_from_capture: true,
            ..Default::default()
        };
        let mut dock = OverlaySpec::new(DOCK_TITLE, DOCK_SIZE, dock_view)
            .options(options(OverlayLevel::AboveOverlays, KeyPolicy::OnDemand));
        dock.poll = Some(poll);
        let mut frame = OverlaySpec::new(FRAME_TITLE, DOCK_SIZE, frame_view)
            .options(options(OverlayLevel::AboveStatus, KeyPolicy::None));
        frame.poll = Some(|view, _, _| view.settle());
        Surface {
            dock: app.overlay(dock, DockView::new(handle.clone())),
            frame: app.overlay(frame, FrameView::new(handle)),
            dock_place: None,
            frame_place: None,
            displaced: false,
        }
    }

    /// Lets the next `show` put the windows into place even if they seem to be there.
    pub fn place_again(&mut self) {
        self.displaced = true;
    }

    /// `crop` is the portrait frame and whether it can be moved.
    pub fn show(&mut self, state: &DockState, game: Option<&Game>, crop: Option<(Crop, bool)>) {
        let Some(game) = game else {
            if self.dock_place.take().is_some() {
                self.dock.update(|view, tx| view.leave(tx));
                self.dock.hide();
            }
            if self.frame_place.take().is_some() {
                self.frame.hide();
            }
            return;
        };
        let client = game.client;
        let displays = rune::displays();
        let edges = [client.x, client.y, client.right(), client.bottom()];
        let Some(display) = display_with(&displays, edges) else {
            return;
        };
        let scale = display.scale as f32;
        let points = |pixels: i32| pixels as f32 / scale;
        let origin = (
            points(client.x - display.position.0),
            points(client.y - display.position.1),
        );
        let (width, height) = (points(client.width), points(client.height));
        let place = |lift, [x, y, width, height]: [f32; 4]| Placement {
            screen: display.position,
            scale,
            rect: [x, y - lift, width, height + lift],
            lift,
        };
        let target = || {
            display
                .id
                .clone()
                .map_or(DisplayTarget::Primary, DisplayTarget::Id)
        };

        let dock_width = width.min(DOCK_SIZE.0);
        let left = super::view::window_left(width, dock_width, state.position);
        let dock_height = height.min(DOCK_SIZE.1);
        /* With another display above, the pointer is not stopped at the edge. */
        let middle = client.x + client.width / 2;
        let has_nothing_above = !is_on_display(&displays, middle, client.y - 1);
        let lift = if has_nothing_above { LIFT / scale } else { 0.0 };
        let dock_place = place(lift, [origin.0 + left, origin.1, dock_width, dock_height]);
        let displaced = std::mem::take(&mut self.displaced);
        let new_state = state.clone();
        self.dock
            .update(move |view, tx| view.receive(new_state, width, lift, tx));
        if displaced || self.dock_place != Some(dock_place) {
            self.dock.set_display(target());
            self.dock.set_placement(Some(overlay_rect(dock_place.rect)));
        }
        if self.dock_place.replace(dock_place).is_none() {
            self.dock.show();
        }

        let Some((crop, movable)) = crop else {
            if self.frame_place.take().is_some() {
                self.frame.hide();
            }
            return;
        };
        let frame_place = place(0.0, [origin.0, origin.1, width, height]);
        let picture = capture::geometry::Size {
            width: client.width.max(0) as u32,
            height: client.height.max(0) as u32,
        };
        self.frame
            .update(move |view, _| view.receive(crop, movable, picture, scale));
        if displaced || self.frame_place != Some(frame_place) {
            self.frame.set_display(target());
            self.frame
                .set_placement(Some(overlay_rect(frame_place.rect)));
        }
        if self.frame_place.replace(frame_place).is_none() {
            self.frame.show();
        }
    }

    /// Turns a part of the dock, measured from the top edge of the game, into a place on the
    /// screen.
    pub fn on_screen(&self, [x, y, width, height]: [f32; 4]) -> Option<Rect> {
        let Placement {
            screen,
            scale,
            rect,
            lift,
        } = self.dock_place?;
        let pixels = |points: f32| (points * scale).round() as i32;
        Some(Rect {
            x: screen.0 + pixels(rect[0] + x),
            y: screen.1 + pixels(rect[1] + lift + y),
            width: pixels(width),
            height: pixels(height),
        })
    }
}

fn overlay_rect([x, y, width, height]: [f32; 4]) -> OverlayPlacement {
    OverlayPlacement::Rect {
        x,
        y,
        width,
        height,
    }
}

/// Clicks on the dock leave the keyboard with the game from now on.
pub fn let_go_of_keyboard() {
    if let Some(hwnd) = own_window(DOCK_TITLE) {
        set_takes_keyboard(hwnd, false);
    }
}

/// Takes the keyboard for a text field of the dock. False if Windows does not allow it.
pub fn take_keyboard() -> bool {
    let Some(hwnd) = own_window(DOCK_TITLE) else {
        /* Tests have no window, but they do have a keyboard. */
        return cfg!(test);
    };
    set_takes_keyboard(hwnd, true);
    // SAFETY: Windows checks the handle.
    unsafe { SetForegroundWindow(hwnd) != 0 }
}
