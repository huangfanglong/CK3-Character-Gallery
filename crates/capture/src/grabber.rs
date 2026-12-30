use std::ffi::c_void;
use std::iter::successors;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GdiFlush, HALFTONE, HBITMAP, HDC, HGDIOBJ, SRCCOPY, SelectObject,
    SetStretchBltMode, StretchBlt,
};
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_HWNDPREV, GetWindow, GetWindowTextW, IsIconic, IsWindowVisible,
    PW_RENDERFULLCONTENT,
};
use windows_sys::core::BOOL;

use crate::frame::Frame;
use crate::geometry::{Crop, Rect, Size};
use crate::monitor::window_and_picture;
use crate::win::{PhysicalPixels, Placement, screen};

const GAME_TITLE: &str = "crusader kings iii";

const GONE: &str = "The CK3 capture window is no longer available.";
pub(crate) const CHANGED: &str = "CK3 capture resolution changed.";
pub(crate) const NO_PICTURE: &str = "The detected CK3 window cannot be captured. Use windowed or borderless mode and keep it visible.";

/// How often a blank picture is taken again, and the pause before that. The first retry has always
/// been enough so far, so a recording leaves it at that.
const RETRIES: usize = 4;
pub(crate) const RETRIES_IN_RECORDING: usize = 1;
const RETRY_PAUSE: Duration = Duration::from_millis(5);

/// An open window that may be the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameWindow {
    pub hwnd: isize,
    pub title: String,
}

/// All windows whose title names the game and which are neither hidden nor minimized, starting
/// with the one in front.
pub fn game_windows() -> Vec<GameWindow> {
    unsafe extern "system" fn add(hwnd: HWND, windows: LPARAM) -> BOOL {
        if let Some(window) = as_game(hwnd) {
            // SAFETY: `EnumWindows` passes on the pointer from below, which nothing else uses
            // meanwhile.
            unsafe { &mut *(windows as *mut Vec<GameWindow>) }.push(window);
        }
        1
    }
    let mut windows = Vec::<GameWindow>::new();
    // SAFETY: the function above gets its pointer back only during this call.
    unsafe { EnumWindows(Some(add), &raw mut windows as LPARAM) };
    windows
}

/// Describes a window if its title names the game and it is neither hidden nor minimized.
fn as_game(hwnd: HWND) -> Option<GameWindow> {
    let mut title = [0; 512];
    let mut cloaked = 0u32;
    // SAFETY: Windows accepts any value as a window. The pointers belong to local values of the
    // given sizes.
    let length = unsafe {
        let cloaked_ptr = (&raw mut cloaked).cast::<c_void>();
        let size = size_of_val(&cloaked) as u32;
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, cloaked_ptr, size);
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 || cloaked != 0 {
            return None;
        }
        GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32)
    };
    let title = String::from_utf16_lossy(&title[..length as usize]);
    let is_game = title.to_lowercase().contains(GAME_TITLE);
    is_game.then_some(GameWindow {
        hwnd: hwnd as isize,
        title,
    })
}

/// Whether the game lies over everything of a window that is on the screen.
pub fn is_behind_game(hwnd: isize) -> bool {
    // There are never that many windows. Their order can change while this goes through them.
    const MAX_WINDOWS: usize = 2000;
    let above = |hwnd: &HWND| {
        // SAFETY: Windows accepts any value here.
        let above = unsafe { GetWindow(*hwnd, GW_HWNDPREV) };
        (!above.is_null()).then_some(above)
    };
    let Some((window, _)) = window_and_picture(hwnd) else {
        return false;
    };
    let screen = screen();
    successors(above(&(hwnd as HWND)), above)
        .take(MAX_WINDOWS)
        .filter_map(as_game)
        .filter_map(|game| window_and_picture(game.hwnd))
        .any(|(game, _)| game.hides(window, screen))
}

/// Whether the window is minimized and therefore has no picture.
pub fn is_minimized(hwnd: isize) -> bool {
    // SAFETY: Windows accepts any value here.
    unsafe { IsIconic(hwnd as HWND) != 0 }
}

/// Takes pictures of a window. It may be covered by others, and the mouse pointer never shows,
/// because the window is drawn again instead of copied from the screen.
///
/// Stays on the thread that opened it.
pub struct Grabber {
    hwnd: HWND,
    window: Size,
    client: Size,
    drawn: Option<Canvas>,
    scaled: Option<Canvas>,
    /// How often a blank picture is taken again.
    pub(crate) retries: usize,
    /// The last picture was blank, also after all the retries.
    stays_blank: bool,
}

impl Grabber {
    pub fn open(hwnd: isize) -> Result<Grabber, String> {
        let hwnd = hwnd as HWND;
        let place = Placement::of(hwnd).ok_or(GONE)?;
        let (window, client) = sizes(&place);
        if client.width == 0 || client.height == 0 {
            return Err(NO_PICTURE.into());
        }
        Ok(Grabber {
            hwnd,
            window,
            client,
            drawn: None,
            scaled: None,
            retries: RETRIES,
            stays_blank: false,
        })
    }

    /// The size of the game's own picture, without title bar and borders, in physical pixels.
    pub fn size(&self) -> Size {
        self.client
    }

    /// Whether the window has another size than when it was opened, so that it can only be used
    /// again with a new grabber.
    pub(crate) fn is_outdated(&self) -> bool {
        Placement::of(self.hwnd).is_some_and(|place| sizes(&place) != (self.window, self.client))
    }

    /// Where the window is now, if it still has the size it had at the start.
    fn place(&self) -> Result<Placement, String> {
        let place = Placement::of(self.hwnd).ok_or(GONE)?;
        if sizes(&place) == (self.window, self.client) {
            Ok(place)
        } else {
            Err(CHANGED.into())
        }
    }

    /// Takes a picture of the frame, or of everything, and scales it to the given size.
    pub fn grab(&mut self, crop: Option<Crop>, width: u32, height: u32) -> Result<Frame, String> {
        let (retries, mut stays_blank) = (self.retries, self.stays_blank);
        let take = || self.take(crop, width, height);
        let frame = take_until_visible(retries, &mut stays_blank, take)?;
        self.stays_blank = stays_blank;
        Ok(frame)
    }

    fn take(&mut self, crop: Option<Crop>, width: u32, height: u32) -> Result<Frame, String> {
        let _pixels = PhysicalPixels::enter();
        let Placement { window, client } = self.place()?;
        let part = match crop {
            Some(Crop { x, y, size }) => Rect {
                x,
                y,
                width: size,
                height: size,
            },
            None => Rect {
                x: 0,
                y: 0,
                ..client
            },
        };
        let fits = |start: i32, length: i32, room: i32| {
            start >= 0 && length > 0 && start.checked_add(length).is_some_and(|end| end <= room)
        };
        if !fits(part.x, part.width, client.width) || !fits(part.y, part.height, client.height) {
            return Err("The portrait frame no longer fits the CK3 window.".into());
        }
        // Windows draws the title bar and the borders as well, so the game starts further in.
        let left = client.x - window.x + part.x;
        let top = client.y - window.y + part.y;
        // The canvas ends with the frame. What lies to the right of it and below is not drawn,
        // which saves much time on large displays.
        let drawn = Canvas::reuse(&mut self.drawn, left + part.width, top + part.height)?;
        // SAFETY: the canvas is valid. Without this flag, the picture lacks everything that the
        // game draws with DirectX.
        let is_drawn = unsafe { PrintWindow(self.hwnd, drawn.dc, PW_RENDERFULLCONTENT) } != 0;
        let source = drawn.dc;
        if !is_drawn {
            // It may have been closed or resized at this very moment.
            self.place()?;
            return Err("Windows could not render the CK3 window without the cursor.".into());
        }
        let scaled = Canvas::reuse(&mut self.scaled, width as i32, height as i32)?;
        if !scaled.copy(
            source,
            Rect {
                x: left,
                y: top,
                ..part
            },
        ) {
            return Err("Windows could not scale the cursor-free portrait.".into());
        }
        Ok(Frame {
            width,
            height,
            pixels: scaled.pixels(),
        })
    }
}

/// Now and then Windows has nothing of the game yet and fills its picture with black without an
/// error, above all soon after its window was opened. The next picture is usually right. If the game
/// really has only one color, just the first of its pictures takes longer.
fn take_until_visible(
    retries: usize,
    stays_blank: &mut bool,
    mut take: impl FnMut() -> Result<Frame, String>,
) -> Result<Frame, String> {
    let is_blank = |frame: &Frame| {
        let (pixels, _) = frame.pixels.as_chunks::<4>();
        pixels.iter().all(|pixel| *pixel == pixels[0])
    };
    let mut frame = take()?;
    for _ in 0..retries {
        if *stays_blank || !is_blank(&frame) {
            break;
        }
        thread::sleep(RETRY_PAUSE);
        frame = take()?;
    }
    *stays_blank = is_blank(&frame);
    Ok(frame)
}

fn sizes(place: &Placement) -> (Size, Size) {
    let size = |rect: Rect| Size {
        width: rect.width as u32,
        height: rect.height as u32,
    };
    (size(place.window), size(place.client))
}

/// A picture in memory that Windows draws into.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    /// Belongs to `bitmap`: blue, green, red and an unused byte, row by row from the top.
    data: *const u8,
    width: i32,
    height: i32,
}

impl Canvas {
    /// Returns the canvas in `slot`, which is replaced only if it has another size.
    fn reuse(slot: &mut Option<Canvas>, width: i32, height: i32) -> Result<&mut Canvas, String> {
        let canvas = match slot.take() {
            Some(canvas) if (canvas.width, canvas.height) == (width, height) => canvas,
            _ => Canvas::new(width, height)
                .ok_or("Windows could not allocate the cursor-free capture surfaces.")?,
        };
        Ok(slot.insert(canvas))
    }

    fn new(width: i32, height: i32) -> Option<Canvas> {
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // from the top
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let info = BITMAPINFO {
            bmiHeader: header,
            ..Default::default()
        };
        // SAFETY: every object is checked before it is used, and freed if a later one is missing.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut data = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            Some(Canvas {
                dc,
                bitmap,
                previous,
                data: data.cast(),
                width,
                height,
            })
        }
    }

    /// Fills the canvas with a part of another one. Returns whether that worked.
    fn copy(&self, source: HDC, part: Rect) -> bool {
        // SAFETY: both canvases are valid and belong to this thread.
        unsafe {
            SetStretchBltMode(self.dc, HALFTONE);
            StretchBlt(
                self.dc,
                0,
                0,
                self.width,
                self.height,
                source,
                part.x,
                part.y,
                part.width,
                part.height,
                SRCCOPY,
            ) != 0
        }
    }

    /// The opaque pixels with red first.
    fn pixels(&self) -> Vec<u8> {
        let bytes = self.width as usize * self.height as usize * 4;
        // SAFETY: the bitmap has four bytes for every pixel, and all drawing has ended.
        let data = unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.data, bytes)
        };
        let mut pixels = data.to_vec();
        for [blue, _, red, alpha] in pixels.as_chunks_mut().0 {
            std::mem::swap(blue, red);
            *alpha = 255;
        }
        pixels
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: a bitmap can only be deleted while it is not selected.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::window::{CORNERS, TestWindow, corners, create, wide};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
    use windows_sys::Win32::System::Threading::{
        GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyWindow, HWND_BOTTOM, HWND_TOP, HWND_TOPMOST, SW_MAXIMIZE, SW_MINIMIZE,
        SWP_NOACTIVATE, SetWindowPos, ShowWindow, WS_MINIMIZE, WS_OVERLAPPEDWINDOW, WS_POPUP,
        WS_VISIBLE,
    };

    fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * frame.width + x) * 4) as usize;
        frame.pixels[at..at + 4].try_into().unwrap()
    }

    /// The outermost pixels of a picture.
    fn corners_of(frame: &Frame) -> [[u8; 4]; 4] {
        let (right, bottom) = (frame.width - 1, frame.height - 1);
        [(0, 0), (right, 0), (0, bottom), (right, bottom)].map(|(x, y)| pixel(frame, x, y))
    }

    fn portrait(grabber: &mut Grabber, x: i32, y: i32, size: i32) -> Result<Frame, String> {
        grabber.grab(Some(Crop { x, y, size }), 450, 450)
    }

    /// Takes pictures of two pixels with these brightnesses until one is good enough. Returns how
    /// many were taken.
    fn take(retries: usize, stays_blank: &mut bool, pictures: &[[u8; 2]]) -> usize {
        let mut taken = 0;
        let frame = take_until_visible(retries, stays_blank, || {
            let [left, right] = pictures[taken];
            taken += 1;
            Ok(Frame {
                width: 2,
                height: 1,
                pixels: vec![left, left, left, 255, right, right, right, 255],
            })
        });
        let pixels = frame.unwrap().pixels;
        assert_eq!([pixels[0], pixels[4]], pictures[taken - 1], "the last one");
        taken
    }

    #[test]
    fn a_blank_picture_is_taken_again() {
        let mut stays_blank = false;
        let mut take = |pictures: &[[u8; 2]]| take(RETRIES, &mut stays_blank, pictures);
        assert_eq!(take(&[[0, 7]]), 1);
        assert_eq!(take(&[[0, 0], [255, 255], [0, 9]]), 3);
        assert_eq!(take(&[[0, 0]; 5]), 5, "the last one was not blank");
        assert_eq!(take(&[[0, 0]]), 1, "the game really is black");
        assert_eq!(take(&[[3, 0]]), 1);
        assert_eq!(take(&[[0, 0], [0, 4]]), 2);
        let gone = take_until_visible(RETRIES, &mut stays_blank, || Err(GONE.into()));
        assert_eq!(gone.unwrap_err(), GONE);
    }

    #[test]
    fn a_recording_loses_little_time_to_blank_pictures() {
        let mut stays_blank = false;
        let mut take =
            |pictures: &[[u8; 2]]| take(RETRIES_IN_RECORDING, &mut stays_blank, pictures);
        assert_eq!(take(&[[0, 0], [0, 9]]), 2);
        assert_eq!(take(&[[0, 0], [0, 0]]), 2);
        assert_eq!(take(&[[0, 0]]), 1, "the game really is black");
        assert_eq!(take(&[[5, 0]]), 1);
    }

    #[test]
    fn a_picture_shows_the_game_without_title_bar_and_borders() {
        let window = TestWindow::open("Test", 800, 600, corners);
        let mut grabber = Grabber::open(window.hwnd).unwrap();
        let Size { width, height } = grabber.size();
        assert_eq!((width, height), (800, 600));
        let picture = grabber.grab(None, width, height).unwrap();
        assert_eq!((picture.width, picture.height), (800, 600));
        assert_eq!(picture.pixels.len(), 800 * 600 * 4);
        assert_eq!(corners_of(&picture), CORNERS);
        let small = grabber.grab(None, 80, 60).unwrap();
        assert_eq!(corners_of(&small), CORNERS);
    }

    #[test]
    fn a_frame_is_cut_out_and_scaled() {
        let window = TestWindow::open("Test", 800, 600, corners);
        let mut grabber = Grabber::open(window.hwnd).unwrap();
        // The middle of the window is in the middle of the frame, or at its left edge.
        let middle = portrait(&mut grabber, 300, 200, 200).unwrap();
        assert_eq!(corners_of(&middle), CORNERS);
        assert_eq!(pixel(&middle, 220, 220), CORNERS[0]);
        assert_eq!(pixel(&middle, 229, 229), CORNERS[3]);
        let right = portrait(&mut grabber, 400, 200, 200).unwrap();
        let [_, upper, _, lower] = CORNERS;
        assert_eq!(corners_of(&right), [upper, upper, lower, lower]);
        let up_to_the_last_pixel = portrait(&mut grabber, 200, 0, 600).unwrap();
        assert_eq!(corners_of(&up_to_the_last_pixel), CORNERS);
    }

    #[test]
    fn a_frame_must_lie_in_the_picture() {
        let window = TestWindow::open("Test", 800, 600, corners);
        let mut grabber = Grabber::open(window.hwnd).unwrap();
        for (x, y, size) in [
            (201, 0, 600),
            (0, 401, 200),
            (-1, 0, 100),
            (0, -1, 100),
            (0, 0, 0),
            (0, 0, i32::MAX),
            (i32::MAX, 0, 1),
        ] {
            let error = portrait(&mut grabber, x, y, size).unwrap_err();
            let expected = "The portrait frame no longer fits the CK3 window.";
            assert_eq!(error, expected, "{x} {y} {size}");
        }
    }

    #[test]
    fn a_changed_or_closed_window_is_reported() {
        let mut window = TestWindow::open("Test", 800, 600, corners);
        let hwnd = window.hwnd;
        let error = |grabber: &mut Grabber| portrait(grabber, 0, 0, 100).unwrap_err();
        let mut grabber = Grabber::open(hwnd).unwrap();
        portrait(&mut grabber, 0, 0, 100).unwrap();
        window.resize(640, 480);
        assert_eq!(error(&mut grabber), "CK3 capture resolution changed.");
        let mut grabber = Grabber::open(hwnd).unwrap();
        portrait(&mut grabber, 0, 0, 100).unwrap();

        window.run(|hwnd| unsafe { ShowWindow(hwnd, SW_MINIMIZE) });
        assert_eq!(error(&mut grabber), "CK3 capture resolution changed.");
        let no_picture = Grabber::open(hwnd).err().unwrap();
        assert!(no_picture.starts_with("The detected CK3 window cannot be captured."));

        window.close();
        let gone = "The CK3 capture window is no longer available.";
        assert_eq!(error(&mut grabber), gone);
        assert_eq!(Grabber::open(hwnd).err().unwrap(), gone);
    }

    #[test]
    fn all_memory_of_windows_is_freed() {
        let window = TestWindow::open("Test", 400, 300, corners);
        let count = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
        let before = count();
        for _ in 0..100 {
            let mut grabber = Grabber::open(window.hwnd).unwrap();
            grabber.grab(None, 100, 75).unwrap();
            grabber.grab(None, 200, 150).unwrap();
        }
        // Tests that run at the same time have some objects of their own.
        let after = count();
        assert!(after < before + 100, "{before} objects became {after}");
    }

    #[test]
    fn only_visible_windows_of_the_game_are_listed() {
        let window = TestWindow::open("Crusader Kings III", 400, 300, corners);
        let game = window.hwnd;
        let (found, borderless) = window.run(|_| {
            let open = |title: &str, style| create(&wide(title), style, 300, 200);
            let borderless = open("CRUSADER KINGS III (debug)", WS_VISIBLE);
            let others = [
                open("crusader kings iii", WS_OVERLAPPEDWINDOW),
                open(
                    "Crusader Kings III",
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_MINIMIZE,
                ),
                open("Crusader Kings II", WS_OVERLAPPEDWINDOW | WS_VISIBLE),
            ];
            let found = game_windows();
            for hwnd in others.into_iter().chain([borderless]) {
                unsafe { DestroyWindow(hwnd) };
            }
            (found, borderless as isize)
        });
        let expected = |hwnd, title: &str| GameWindow {
            hwnd,
            title: title.into(),
        };
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.contains(&expected(game, "Crusader Kings III")));
        assert!(found.contains(&expected(borderless, "CRUSADER KINGS III (debug)")));
    }

    #[test]
    fn a_window_is_behind_the_game_if_nothing_of_it_shows() {
        let desktop = TestWindow::open("Test", 100, 50, corners);
        let checks = desktop.spawn(|| {
            let open = |title: &str, style| create(&wide(title), style | WS_VISIBLE, 400, 300);
            let put = |window: HWND, above, x, y, width, height| unsafe {
                SetWindowPos(window, above, x, y, width, height, SWP_NOACTIVATE);
            };
            let window = open("Gallery", WS_OVERLAPPEDWINDOW);
            let is_behind = || is_behind_game(window as isize);
            put(window, HWND_TOP, 120, 80, 400, 300);

            let other = open("Another program", WS_POPUP);
            put(other, HWND_TOP, 100, 60, 700, 500);
            assert!(!is_behind(), "there is no game");
            let game = open("Crusader Kings III", WS_POPUP);
            put(game, HWND_TOP, 100, 60, 700, 500);
            assert!(is_behind(), "the game covers it");
            put(other, HWND_TOP, 100, 60, 700, 500);
            assert!(is_behind(), "another program is in front of the game");
            put(game, HWND_BOTTOM, 100, 60, 700, 500);
            assert!(!is_behind(), "the game is behind it");
            put(game, HWND_TOP, 200, 60, 700, 500);
            assert!(!is_behind(), "the left side shows");
            put(game, HWND_TOP, 100, 60, 700, 200);
            assert!(!is_behind(), "the lower part shows");
            put(game, HWND_TOP, 100, 60, 700, 500);
            for (cloaked, is_shown) in [(1, false), (0, true)] {
                let (data, size) = ((&raw const cloaked).cast(), size_of_val(&cloaked) as u32);
                unsafe { DwmSetWindowAttribute(game, DWMWA_CLOAK as u32, data, size) };
                assert_eq!(is_behind(), is_shown, "as on another virtual desktop");
            }

            let all = screen();
            put(game, HWND_TOPMOST, all.x, all.y, all.width, all.height);
            put(window, HWND_TOP, all.x - 200, all.y + 100, 400, 300);
            assert!(is_behind(), "the left side is off the screen");
            unsafe { ShowWindow(window, SW_MAXIMIZE) };
            assert!(is_behind(), "both fill the screen");
            for hwnd in [window, other, game] {
                unsafe { DestroyWindow(hwnd) };
            }
            assert!(!is_behind(), "the window is gone");
        });
        checks.join().unwrap();
    }
}
