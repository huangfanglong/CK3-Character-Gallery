//! The square over the game that shows what the portrait will contain.

use capture::geometry::{Corner, Crop, Point, Size};
use rune::{AppHandle, Color, Cx, El, Phase, col, el, row, text};

use super::window::FRAME_TITLE;
use crate::gallery::Gallery;
use crate::ui::theme::*;
use crate::windows::settle_overlay;

const HANDLE: f32 = 18.0;

/// What the pointer holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    Frame,
    Corner(Corner),
}

pub struct FrameView {
    gallery: AppHandle<Gallery>,
    crop: Crop,
    movable: bool,
    /// The size of the game's picture, in pixels.
    picture: Size,
    scale: f32,
    grip: Option<(Grip, Crop)>,
    /// Whether the window has the right styles.
    settled: bool,
}

impl FrameView {
    pub fn new(gallery: AppHandle<Gallery>) -> FrameView {
        FrameView {
            gallery,
            crop: Crop {
                x: 0,
                y: 0,
                size: 0,
            },
            movable: false,
            picture: Size {
                width: 0,
                height: 0,
            },
            scale: 1.0,
            grip: None,
            settled: false,
        }
    }

    /// Runs before every frame. Nothing of it has to be drawn.
    pub fn settle(&mut self) -> bool {
        self.settled = self.settled || settle_overlay(FRAME_TITLE);
        false
    }

    pub fn receive(&mut self, crop: Crop, movable: bool, picture: Size, scale: f32) {
        /* While the user drags, only their pointer decides. */
        if self.grip.is_none() || !movable {
            self.crop = crop;
            self.grip = None;
        }
        (self.movable, self.picture, self.scale) = (movable, picture, scale);
    }

    /// Where the frame is in the window, in points: left, top, side.
    fn rect(&self) -> (f32, f32, f32) {
        let points = |pixels: i32| pixels as f32 / self.scale;
        (
            points(self.crop.x),
            points(self.crop.y),
            points(self.crop.size),
        )
    }

    fn grab(&mut self, x: f32, y: f32) {
        let (left, top, side) = self.rect();
        let near = |a: f32, b: f32| (a - b).abs() <= HANDLE;
        let (right, bottom) = (left + side, top + side);
        let corner = match (near(x, left), near(x, right), near(y, top), near(y, bottom)) {
            (true, _, true, _) => Some(Corner::TopLeft),
            (_, true, true, _) => Some(Corner::TopRight),
            (_, true, _, true) => Some(Corner::BottomRight),
            (true, _, _, true) => Some(Corner::BottomLeft),
            _ => None,
        };
        self.grip = Some((corner.map_or(Grip::Frame, Grip::Corner), self.crop));
    }

    /// `x` and `y` is where the pointer is now, `dx` and `dy` how far it went.
    fn drag(&mut self, (x, y): (f32, f32), (dx, dy): (f32, f32)) {
        let Some((grip, start)) = self.grip else {
            return;
        };
        let pixels = |points: f32| f64::from(points * self.scale);
        self.crop = match grip {
            Grip::Frame => start.moved(pixels(dx), pixels(dy), self.picture),
            Grip::Corner(corner) => {
                let to = Point {
                    x: pixels(x),
                    y: pixels(y),
                };
                start.resized(corner, to, self.picture, Crop::min_size(self.picture))
            }
        };
    }

    fn send(&self, done: bool) {
        let crop = self.crop;
        self.gallery.update(move |s, tx| {
            s.set_live_crop(crop, done, tx);
            s.publish_dock();
        });
    }
}

pub fn frame_view(view: &FrameView, _: &mut Cx<FrameView>) -> El {
    let (left, top, side) = view.rect();
    let movable = view.movable;
    let line = |x: f32, y: f32, w: f32, h: f32| {
        el().absolute(x, y)
            .size(w, h)
            .fill(rgba(0xffffff, 0.28))
            .inert()
    };
    let thirds = [1.0, 2.0].map(|n| side * n / 3.0);
    let handle = |x: f32, y: f32, cursor| {
        let handle = el()
            .absolute(x - HANDLE / 2.0, y - HANDLE / 2.0)
            .size(HANDLE, HANDLE)
            .radius(5.0)
            .fill(accent())
            .border(2.0, Color::WHITE)
            .box_shadow(shadow(1.0, 4.0, rgba(0x1c1d24, 0.3)))
            .cursor(cursor);
        handle.hit()
    };
    let label = if movable {
        "450 × 450 · drag to frame"
    } else {
        "Frame locked"
    };
    let label = row()
        .absolute(0.0, side + 8.0)
        .w(side)
        .justify_center()
        .child(
            col()
                .px(9.0)
                .py(5.0)
                .radius(9.0)
                .fill(rgba(0xf9f9fc, 0.95))
                .border(1.0, rgba(0xffffff, 0.8))
                .box_shadow(shadow(4.0, 14.0, rgba(0x25213d, 0.15)))
                .child(text(label).font(font(CAPTION, 400.0)).color(ink())),
        );
    let frame = el()
        .key("portrait-frame")
        .role("group")
        .label("Portrait frame. Drag to move, corners to resize.")
        .absolute(left, top)
        .size(side, side)
        .radius(3.0)
        .border(1.0, rgba(0xffffff, 0.96))
        .box_shadow(ring(1.0, rgba(0x1c1d24, 0.55)))
        .box_shadow(inner_ring(2.0, rgba(0x1c1d24, 0.3)))
        .children(thirds.map(|at| line(at, 0.0, 1.0, side)))
        .children(thirds.map(|at| line(0.0, at, side, 1.0)));
    let frame = if movable {
        use rune::Cursor::{Move, ResizeNesw, ResizeNwse};
        frame
            .cursor(Move)
            .hit()
            .child(handle(0.0, 0.0, ResizeNwse))
            .child(handle(side, 0.0, ResizeNesw))
            .child(handle(side, side, ResizeNwse))
            .child(handle(0.0, side, ResizeNesw))
    } else {
        frame
    };
    let page = el().w_full().h_full().child(frame.child(label));
    if !movable {
        return page;
    }
    /* On the page, not on the frame: the frame moves away under the pointer. */
    page.on_drag(|view: &mut FrameView, drag, tx| {
        tx.instant();
        match drag.phase {
            Phase::Down => view.grab(drag.x, drag.y),
            _ => {
                view.drag(
                    (drag.x, drag.y),
                    (drag.x - drag.start_x, drag.y - drag.start_y),
                );
                let done = drag.phase == Phase::Up;
                view.send(done);
                if done {
                    view.grip = None;
                }
            }
        }
    })
}
