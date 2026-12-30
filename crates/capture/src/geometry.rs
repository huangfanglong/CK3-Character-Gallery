//! The square frame around a portrait, and where it and the dock are drawn.

/// The smallest side a user can draw or shrink a frame to, in any picture.
const MIN_CROP: u32 = 32;

/// The size of a picture in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    fn sides(self) -> (f64, f64) {
        (f64::from(self.width), f64::from(self.height))
    }
}

/// A rectangle on the screen, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn right(self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(self) -> i32 {
        self.y + self.height
    }

    /// The right and bottom edges belong to the neighbour.
    pub fn contains(self, x: i32, y: i32) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }

    /// Whether this covers everything of another one that is on the screen.
    pub fn hides(self, other: Rect, screen: Rect) -> bool {
        self.x <= other.x.max(screen.x)
            && self.y <= other.y.max(screen.y)
            && self.right() >= other.right().min(screen.right())
            && self.bottom() >= other.bottom().min(screen.bottom())
    }
}

/// A place in a view, in the view's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A part of a view, in the view's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    /// Where a picture lies in a view of this size that shows it completely and centered.
    pub fn of_picture(view_width: f64, view_height: f64, picture: Size) -> Area {
        let (width, height) = picture.sides();
        if !(view_width > 0.0 && view_height > 0.0 && width > 0.0 && height > 0.0) {
            return Area {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            };
        }
        let scale = (view_width / width).min(view_height / height);
        let (width, height) = (width * scale, height * scale);
        Area {
            x: (view_width - width) / 2.0,
            y: (view_height - height) / 2.0,
            width,
            height,
        }
    }
}

/// The corner of a frame that a user drags; the opposite one stays where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

/// The square that becomes the portrait, in pixels of CK3's own picture (its client area).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x: i32,
    pub y: i32,
    pub size: i32,
}

/// A frame that keeps its place when the size of the picture changes: the center as shares of the
/// width and height, the side as a share of the shorter one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Normalized {
    pub center_x: f64,
    pub center_y: f64,
    pub size: f64,
}

impl Crop {
    /// The largest square in the middle of the picture.
    pub fn largest(picture: Size) -> Crop {
        let size = picture.width.min(picture.height);
        Crop {
            x: ((picture.width - size) / 2) as i32,
            y: ((picture.height - size) / 2) as i32,
            size: size as i32,
        }
    }

    /// The smallest side that is still useful in a picture of this width.
    pub fn min_size(picture: Size) -> i32 {
        round(f64::from(picture.width) / 40.0).max(f64::from(MIN_CROP)) as i32
    }

    fn fitted(x: f64, y: f64, size: f64, picture: Size) -> Crop {
        let (width, height) = picture.sides();
        let size = round(size).min(width).min(height).max(1.0);
        Crop {
            x: round(x).min(width - size).max(0.0) as i32,
            y: round(y).min(height - size).max(0.0) as i32,
            size: size as i32,
        }
    }

    /// The nearest frame that lies completely in the picture.
    pub fn clamped(self, picture: Size) -> Crop {
        Crop::fitted(self.x.into(), self.y.into(), self.size.into(), picture)
    }

    pub fn moved(self, right: f64, down: f64, picture: Size) -> Crop {
        let (x, y) = (f64::from(self.x) + right, f64::from(self.y) + down);
        Crop::fitted(x, y, self.size.into(), picture)
    }

    pub fn centered(self, picture: Size) -> Crop {
        let ((width, height), size) = (picture.sides(), f64::from(self.size));
        Crop::fitted((width - size) / 2.0, (height - size) / 2.0, size, picture)
    }

    /// Drags a corner to `pointer`, a place in the picture.
    pub fn resized(self, corner: Corner, pointer: Point, picture: Size, min_size: i32) -> Crop {
        if !(pointer.x.is_finite() && pointer.y.is_finite()) {
            return self.clamped(picture);
        }
        let (x, y, size) = (f64::from(self.x), f64::from(self.y), f64::from(self.size));
        let (width, height) = picture.sides();
        let left = matches!(corner, Corner::TopLeft | Corner::BottomLeft);
        let up = matches!(corner, Corner::TopLeft | Corner::TopRight);
        // How far the pointer and the end of the picture are from the edges that stay.
        let (across, room_across) = if left {
            (x + size - pointer.x, x + size)
        } else {
            (pointer.x - x, width - x)
        };
        let (along, room_along) = if up {
            (y + size - pointer.y, y + size)
        } else {
            (pointer.y - y, height - y)
        };
        let wanted = round(across).max(round(along)).max(f64::from(min_size));
        let new_size = wanted.min(room_across).min(room_along).max(1.0);
        let x = if left { x + size - new_size } else { x };
        let y = if up { y + size - new_size } else { y };
        Crop::fitted(x, y, new_size, picture)
    }

    /// Grows or shrinks by `change`; the center stays where it is.
    pub fn resized_from_center(self, change: f64, picture: Size, min_size: i32) -> Crop {
        let ((width, height), old_size) = (picture.sides(), f64::from(self.size));
        let size = (old_size + change)
            .min(width)
            .min(height)
            .max(f64::from(min_size));
        let x = f64::from(self.x) + (old_size - size) / 2.0;
        let y = f64::from(self.y) + (old_size - size) / 2.0;
        Crop::fitted(x, y, size, picture)
    }

    /// Pulls the frame to the edges, the middle and the thirds of the picture when it is at most
    /// `threshold` pixels away.
    pub fn snapped(self, picture: Size, threshold: f64) -> Crop {
        let crop = self.clamped(picture);
        let ((width, height), size) = (picture.sides(), f64::from(crop.size));
        let snap = |place: i32, length: f64| {
            let place = f64::from(place);
            let targets = [
                0.0,
                (length - size) / 2.0,
                length / 3.0 - size / 2.0,
                length * 2.0 / 3.0 - size / 2.0,
                length - size,
            ];
            let distance = |target: f64| (target - place).abs();
            let nearest = targets
                .into_iter()
                .min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
            nearest
                .filter(|&target| distance(target) <= threshold)
                .unwrap_or(place)
        };
        Crop::fitted(snap(crop.x, width), snap(crop.y, height), size, picture)
    }

    pub fn normalized(self, picture: Size) -> Normalized {
        let crop = self.clamped(picture);
        let ((width, height), size) = (picture.sides(), f64::from(crop.size));
        Normalized {
            center_x: (f64::from(crop.x) + size / 2.0) / width,
            center_y: (f64::from(crop.y) + size / 2.0) / height,
            size: size / width.min(height),
        }
    }

    /// The frame that a user draws from `start` to `end`, both measured from the corner of the
    /// part of the view that shows the picture.
    pub fn drawn(start: Point, end: Point, shown: Area, picture: Size) -> Crop {
        let left = start.x.min(end.x).min(shown.width).max(0.0);
        let top = start.y.min(end.y).min(shown.height).max(0.0);
        let width = (end.x - start.x).abs().min(shown.width - left);
        let height = (end.y - start.y).abs().min(shown.height - top);
        let scale = f64::from(picture.width) / shown.width;
        Crop::fitted(
            left * scale,
            top * scale,
            width.min(height) * scale,
            picture,
        )
    }

    /// Where the frame is drawn in a view that shows the picture in `shown`.
    pub fn in_view(self, shown: Area, picture: Size) -> Area {
        let scale = shown.width / f64::from(picture.width);
        let size = f64::from(self.size) * scale;
        Area {
            x: shown.x + f64::from(self.x) * scale,
            y: shown.y + f64::from(self.y) * scale,
            width: size,
            height: size,
        }
    }
}

impl Normalized {
    /// The same frame in a picture of this size, unless the saved numbers make no sense.
    pub fn restored(self, picture: Size) -> Option<Crop> {
        let share = 0.0..=1.0;
        let valid = share.contains(&self.center_x)
            && share.contains(&self.center_y)
            && share.contains(&self.size)
            && self.size > 0.0;
        let (width, height) = picture.sides();
        let size = self.size * width.min(height);
        valid.then(|| {
            let x = self.center_x * width - size / 2.0;
            let y = self.center_y * height - size / 2.0;
            Crop::fitted(x, y, size, picture)
        })
    }
}

/// Rounds to the nearest whole number and halves up, also below zero.
fn round(value: f64) -> f64 {
    let below = value.floor();
    if value - below < 0.5 {
        below
    } else {
        below + 1.0
    }
}

/// Where the user wants the dock along the top edge of the game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockPosition {
    Left,
    #[default]
    Center,
    Right,
}

/// The dock along the top edge of the game, measured from its left edge in the units of the
/// interface, not in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockStrip {
    pub x: f64,
    pub width: f64,
}

impl DockStrip {
    const MARGIN: f64 = 12.0;
    const MIN_WIDTH: f64 = 120.0;
    const RESTING_WIDTH: f64 = 280.0;
    const EXPANDED_WIDTH: f64 = 680.0;

    /// The dock rests while it is not unfolded and shows only its controls or the portrait frame.
    /// What is drawn and what reacts to the pointer must both come from here, so that they also
    /// agree in a game window that is narrower than the dock.
    pub fn new(game_width: f64, resting: bool, position: DockPosition) -> DockStrip {
        let wanted = if resting {
            Self::RESTING_WIDTH
        } else {
            Self::EXPANDED_WIDTH
        };
        let inner_width = game_width - Self::MARGIN * 2.0;
        let width = wanted.min(inner_width.max(Self::MIN_WIDTH));
        let free = inner_width - width;
        let offset = match position {
            DockPosition::Left => 0.0,
            DockPosition::Center => free / 2.0,
            DockPosition::Right => free,
        };
        DockStrip {
            x: Self::MARGIN + offset,
            width,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: Size = Size {
        width: 1920,
        height: 1080,
    };

    const fn size(width: u32, height: u32) -> Size {
        Size { width, height }
    }

    const fn crop(x: i32, y: i32, size: i32) -> Crop {
        Crop { x, y, size }
    }

    const fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    const fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_picture_is_centered_in_its_view() {
        let shown = |width, height| Area::of_picture(640.0, 360.0, size(width, height));
        assert_eq!(shown(1920, 1080), area(0.0, 0.0, 640.0, 360.0));
        assert_eq!(shown(2560, 1080), area(0.0, 45.0, 640.0, 270.0));
        assert_eq!(shown(1080, 1920), area(218.75, 0.0, 202.5, 360.0));
        assert_eq!(shown(0, 1080), area(0.0, 0.0, 0.0, 0.0));
        assert_eq!(
            Area::of_picture(0.0, 360.0, FULL_HD),
            area(0.0, 0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn a_new_frame_is_the_largest_square_in_the_middle() {
        assert_eq!(Crop::largest(size(2560, 1080)), crop(740, 0, 1080));
        assert_eq!(Crop::largest(size(1081, 1920)), crop(0, 419, 1081));
    }

    #[test]
    fn a_drawn_frame_follows_the_pointer_and_is_shown_in_the_same_place() {
        let wide = size(2560, 1080);
        let shown = Area::of_picture(640.0, 360.0, wide);
        let drawn = Crop::drawn(point(160.0, 90.0), point(430.0, 270.0), shown, wide);
        assert_eq!(drawn, crop(640, 360, 720));
        assert_eq!(drawn.in_view(shown, wide), area(160.0, 135.0, 180.0, 180.0));
        let backwards = Crop::drawn(point(430.0, 270.0), point(160.0, 90.0), shown, wide);
        assert_eq!(backwards, drawn);

        let tall = size(1080, 1920);
        let shown = Area::of_picture(640.0, 360.0, tall);
        let drawn = Crop::drawn(point(10.0, 10.0), point(170.0, 300.0), shown, tall);
        assert_eq!(drawn, crop(53, 53, 853));
        assert_eq!(
            drawn.in_view(shown, tall),
            area(228.6875, 9.9375, 159.9375, 159.9375)
        );
    }

    #[test]
    fn a_moved_frame_stops_at_the_edges() {
        assert_eq!(
            crop(100, 80, 300).moved(75.0, -120.0, FULL_HD),
            crop(175, 0, 300)
        );
        assert_eq!(
            crop(1700, 900, 300).moved(50.0, 50.0, FULL_HD),
            crop(1620, 780, 300)
        );
        assert_eq!(crop(-5, 7, 5000).clamped(FULL_HD), crop(0, 0, 1080));
        assert_eq!(crop(3, 7, 0).clamped(FULL_HD), crop(3, 7, 1));
        // Halves are rounded up, wherever the frame is.
        assert_eq!(
            crop(100, 80, 300).moved(0.5, -0.5, FULL_HD),
            crop(101, 80, 300)
        );
    }

    #[test]
    fn the_corner_opposite_to_a_dragged_one_stays() {
        let start = crop(100, 100, 300);
        for (corner, pointer, expected) in [
            (Corner::TopLeft, point(40.0, 80.0), crop(40, 40, 360)),
            (Corner::TopRight, point(460.0, 70.0), crop(100, 40, 360)),
            (
                Corner::BottomRight,
                point(470.0, 440.0),
                crop(100, 100, 370),
            ),
            (Corner::BottomLeft, point(30.0, 450.0), crop(30, 100, 370)),
            (Corner::TopLeft, point(390.0, 390.0), crop(352, 352, 48)),
            (Corner::TopLeft, point(-900.0, -900.0), crop(0, 0, 400)),
            (Corner::BottomRight, point(f64::NAN, 440.0), start),
        ] {
            assert_eq!(
                start.resized(corner, pointer, FULL_HD, 48),
                expected,
                "{corner:?}"
            );
        }
    }

    #[test]
    fn a_frame_grows_and_shrinks_around_its_center() {
        assert_eq!(
            crop(100, 100, 300).resized_from_center(100.0, FULL_HD, 48),
            crop(50, 50, 400)
        );
        assert_eq!(
            crop(10, 10, 100).resized_from_center(-200.0, FULL_HD, 48),
            crop(36, 36, 48)
        );
        assert_eq!(crop(1200, 250, 500).centered(FULL_HD), crop(710, 290, 500));
    }

    #[test]
    fn a_useful_frame_has_a_minimum_size() {
        assert_eq!(Crop::min_size(size(800, 600)), 32);
        assert_eq!(Crop::min_size(size(2560, 1440)), 64);
    }

    #[test]
    fn a_frame_snaps_to_edges_middle_and_thirds() {
        assert_eq!(crop(705, 6, 500).snapped(FULL_HD, 8.0), crop(710, 0, 500));
        assert_eq!(crop(698, 20, 500).snapped(FULL_HD, 8.0), crop(698, 20, 500));
        assert_eq!(
            crop(395, 575, 500).snapped(FULL_HD, 8.0),
            crop(390, 580, 500)
        );
        assert_eq!(
            crop(1025, 115, 500).snapped(FULL_HD, 8.0),
            crop(1030, 110, 500)
        );
    }

    #[test]
    fn a_saved_frame_fits_another_size() {
        let saved = crop(1200, 270, 540).normalized(FULL_HD);
        assert_eq!(
            saved,
            Normalized {
                center_x: 0.765625,
                center_y: 0.5,
                size: 0.5
            }
        );
        assert_eq!(saved.restored(size(2560, 1440)), Some(crop(1600, 360, 720)));
        assert_eq!(saved.restored(FULL_HD), Some(crop(1200, 270, 540)));
        for broken in [
            Normalized {
                center_x: f64::NAN,
                ..saved
            },
            Normalized {
                center_y: -0.1,
                ..saved
            },
            Normalized {
                center_y: 1.1,
                ..saved
            },
            Normalized { size: 0.0, ..saved },
            Normalized {
                size: f64::INFINITY,
                ..saved
            },
        ] {
            assert_eq!(broken.restored(FULL_HD), None, "{broken:?}");
        }
    }

    #[test]
    fn the_dock_never_reaches_beyond_the_game() {
        let strip = |width, resting, position| {
            let DockStrip { x, width } = DockStrip::new(width, resting, position);
            (x, width)
        };
        assert_eq!(strip(1920.0, true, DockPosition::Center), (820.0, 280.0));
        assert_eq!(strip(1920.0, false, DockPosition::Center), (620.0, 680.0));
        assert_eq!(strip(1920.0, true, DockPosition::Left), (12.0, 280.0));
        assert_eq!(strip(1920.0, true, DockPosition::Right), (1628.0, 280.0));
        assert_eq!(strip(260.0, false, DockPosition::Center), (12.0, 236.0));
        assert_eq!(strip(260.0, true, DockPosition::Center), (12.0, 236.0));
        assert_eq!(strip(100.0, false, DockPosition::Center), (-10.0, 120.0));
    }

    #[test]
    fn a_rectangle_does_not_contain_its_far_edges() {
        let rect = Rect {
            x: -20,
            y: 10,
            width: 30,
            height: 5,
        };
        assert_eq!((rect.right(), rect.bottom()), (10, 15));
        assert!(rect.contains(-20, 10) && rect.contains(9, 14));
        assert!(!rect.contains(10, 12) && !rect.contains(0, 15) && !rect.contains(-21, 12));
    }

    #[test]
    fn a_rectangle_hides_what_the_screen_shows_of_another_one() {
        let area = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        // The game fills the left one of two displays.
        let (screen, game) = (area(0, 0, 4480, 1440), area(0, 0, 2560, 1440));
        for (x, y, is_hidden, place) in [
            (509, 106, true, "in the middle"),
            (0, 479, true, "in a corner"),
            (-600, 900, true, "partly off the screen"),
            (400, -8, true, "with an edge above the screen"),
            (1900, 100, false, "half on the other display"),
            (2600, 100, false, "on the other display"),
        ] {
            let other = area(x, y, 1542, 961);
            assert_eq!(game.hides(other, screen), is_hidden, "{place}");
        }
        assert!(game.hides(game, screen));
        assert!(!area(600, 200, 1600, 900).hides(area(509, 106, 1542, 961), screen));
    }
}
