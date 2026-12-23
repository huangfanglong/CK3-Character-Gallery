use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::frame::Frame;
use crate::geometry::Size;
use crate::grabber::{CHANGED, Grabber, NO_PICTURE, is_minimized};
use crate::pace::{Pace, SystemClock};

/// How long a window may be empty without being minimized. That happens while it is restored.
const GRACE: Duration = Duration::from_secs(1);

/// One picture of a preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub frame: Frame,
    /// The size of the game's own picture before it was scaled down, in which crops are measured.
    pub size: Size,
}

/// Shows what the game looks like, at most 30 times a second, until it is dropped.
pub struct Preview {
    stopped: Arc<AtomicBool>,
}

impl Preview {
    /// Delivers the game's whole picture, scaled down to fit into the given size, from a thread
    /// of its own. When the window is resized, the pictures follow; while it is minimized, there
    /// are none. An error is the last thing that is delivered.
    pub fn start(
        hwnd: isize,
        max_width: u32,
        max_height: u32,
        on_frame: impl Fn(Result<Shown, String>) + Send + 'static,
    ) -> Preview {
        let stopped = Arc::new(AtomicBool::new(false));
        let is_stopped = stopped.clone();
        thread::spawn(move || {
            let mut grabber = None;
            let mut pace = Pace::start(SystemClock::start());
            let mut last_picture = Instant::now();
            loop {
                let shown = show(&mut grabber, hwnd, max_width, max_height);
                if is_stopped.load(Ordering::Relaxed) {
                    return;
                }
                if shown.is_ok() || is_minimized(hwnd) {
                    last_picture = Instant::now();
                }
                match shown {
                    Ok(shown) => on_frame(Ok(shown)),
                    Err(problem) if is_temporary(&problem, last_picture.elapsed()) => {}
                    Err(problem) => return on_frame(Err(problem)),
                }
                pace.wait();
            }
        });
        Preview { stopped }
    }
}

impl Drop for Preview {
    /// Does not wait for the thread, because the game may be busy and hold up its last picture.
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

/// Takes the next picture.
fn show(
    grabber: &mut Option<Grabber>,
    hwnd: isize,
    max_width: u32,
    max_height: u32,
) -> Result<Shown, String> {
    if grabber.as_ref().is_some_and(Grabber::is_outdated) {
        *grabber = None;
    }
    let grabber = match grabber {
        Some(grabber) => grabber,
        None => grabber.insert(Grabber::open(hwnd)?),
    };
    let size = grabber.size();
    let Size { width, height } = scaled_down(size, max_width, max_height);
    Ok(Shown {
        frame: grabber.grab(None, width, height)?,
        size,
    })
}

/// Whether the window is only being resized, minimized or restored, so that the next picture can
/// work. `quiet` is the time since it had one or was minimized.
fn is_temporary(problem: &str, quiet: Duration) -> bool {
    problem == CHANGED || problem == NO_PICTURE && quiet < GRACE
}

/// The largest size with the same proportions that fits, but never more than the original.
fn scaled_down(size: Size, max_width: u32, max_height: u32) -> Size {
    let shares = [(max_width, size.width), (max_height, size.height)];
    let scale = shares.iter().fold(1.0, |scale: f64, &(max, length)| {
        scale.min(f64::from(max) / f64::from(length))
    });
    let scaled = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
    Size {
        width: scaled(size.width),
        height: scaled(size.height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::window::{CORNERS, TestWindow, corners};
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, SW_RESTORE, ShowWindow};

    const PATIENCE: Duration = Duration::from_secs(5);

    type Delivery = Result<Shown, String>;

    fn start(
        window: &TestWindow,
        max_width: u32,
        max_height: u32,
    ) -> (Preview, Receiver<Delivery>) {
        let (send, receive) = mpsc::channel();
        let deliver = move |shown| {
            let _ = send.send(shown);
        };
        (
            Preview::start(window.hwnd, max_width, max_height, deliver),
            receive,
        )
    }

    /// Waits for a picture of a window with this size. None of the earlier ones may be an error.
    fn wait_for(size: (u32, u32), shown: &Receiver<Delivery>) -> Shown {
        let start = Instant::now();
        loop {
            let shown = shown.recv_timeout(PATIENCE).unwrap().unwrap();
            if (shown.size.width, shown.size.height) == size {
                return shown;
            }
            assert!(
                start.elapsed() < PATIENCE,
                "no picture of the size {size:?}"
            );
        }
    }

    #[test]
    fn a_preview_keeps_the_proportions_and_never_grows() {
        let fitted = |width, height, max_width, max_height| {
            let Size { width, height } = scaled_down(Size { width, height }, max_width, max_height);
            (width, height)
        };
        assert_eq!(fitted(1920, 1080, 960, 960), (960, 540));
        assert_eq!(fitted(1920, 1080, 960, 270), (480, 270));
        assert_eq!(fitted(800, 600, 1600, 1200), (800, 600));
        assert_eq!(fitted(2000, 1, 100, 100), (100, 1));
    }

    #[test]
    fn a_preview_follows_the_window() {
        let mut window = TestWindow::open("Test", 800, 600, corners);
        let (_preview, shown) = start(&window, 400, 400);
        let picture = wait_for((800, 600), &shown).frame;
        assert_eq!((picture.width, picture.height), (400, 300));
        assert!(picture.pixels.starts_with(&CORNERS[0]));
        assert!(picture.pixels.ends_with(&CORNERS[3]));

        window.resize(500, 1000);
        let picture = wait_for((500, 1000), &shown).frame;
        assert_eq!((picture.width, picture.height), (200, 400));

        // Nothing comes while the window is minimized, and that is no error either.
        window.run(|hwnd| unsafe { ShowWindow(hwnd, SW_MINIMIZE) });
        let quiet = Duration::from_millis(300);
        let end = (0..20).find_map(|_| shown.recv_timeout(quiet).err());
        assert_eq!(end, Some(RecvTimeoutError::Timeout));
        window.run(|hwnd| unsafe { ShowWindow(hwnd, SW_RESTORE) });
        wait_for((500, 1000), &shown);

        window.close();
        let error = loop {
            if let Err(message) = shown.recv_timeout(PATIENCE).unwrap() {
                break message;
            }
        };
        assert_eq!(error, "The CK3 capture window is no longer available.");
        assert_eq!(
            shown.recv(),
            Err(mpsc::RecvError),
            "the error is the last delivery"
        );
    }

    /// While a window is restored it is no longer minimized, but has no size yet either.
    #[test]
    fn a_window_without_a_picture_gets_a_moment() {
        let (moment, long) = (Duration::from_millis(100), Duration::from_secs(2));
        assert!(is_temporary(NO_PICTURE, moment) && !is_temporary(NO_PICTURE, long));
        assert!(is_temporary(CHANGED, moment) && is_temporary(CHANGED, long));
        assert!(!is_temporary("Windows could not render it.", moment));
    }

    #[test]
    fn a_dropped_preview_is_silent() {
        let window = TestWindow::open("Test", 400, 300, corners);
        let (preview, shown) = start(&window, 400, 300);
        wait_for((400, 300), &shown);
        drop(preview);
        // At most a picture that was being delivered is left, and then the thread ends.
        let left = std::iter::from_fn(|| shown.recv_timeout(PATIENCE).ok()).count();
        assert!(left <= 3, "{left} pictures after the end");
        assert_eq!(shown.recv(), Err(mpsc::RecvError));
    }
}
