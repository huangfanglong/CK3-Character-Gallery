//! Everything around the window of Crusader Kings III: finding it, taking pictures of it without
//! the mouse pointer, recording them as seamless loops, and following it for an overlay.
//!
//! Places and sizes on the screen are physical pixels, whatever DPI awareness a thread has.

pub mod cue;
mod cursor;
mod encoder;
mod frame;
pub mod geometry;
mod grabber;
mod h264;
mod loops;
mod monitor;
mod mp4;
mod pace;
mod preview;
mod recorder;
pub mod settings;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod win;

pub use cursor::{CursorGuard, Guard};
pub use frame::Frame;
pub use grabber::{GameWindow, Grabber, game_windows, is_behind_game, is_minimized};
pub use monitor::{Game, Monitor, window_and_picture};
pub use preview::{Preview, Shown};
pub use recorder::{Event, Recorder};
