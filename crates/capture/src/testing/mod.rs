//! What the tests of several modules share, and those of the app.

#[cfg(test)]
pub mod player;
pub mod window;

use crate::encoder::{Encoder, MISSING};
use crate::frame::Frame;
use crate::mp4;
use crate::pace::FRAME_TIME;

/// A short loop as the recorder saves it. Nothing if this computer has no Media Foundation.
pub fn video() -> Option<Vec<u8>> {
    const SIDE: u16 = 64;
    let mut encoder = match Encoder::open(SIDE, SIDE) {
        Err(message) if message == MISSING => {
            println!("skipped: this computer has no Media Foundation");
            return None;
        }
        encoder => encoder.unwrap(),
    };
    let side = u32::from(SIDE);
    for index in 0..10 {
        let picture = Frame {
            width: side,
            height: side,
            pixels: [index as u8 * 20, 90, 160, 255].repeat((side * side) as usize),
        };
        encoder.encode(&picture, index * FRAME_TIME).unwrap();
    }
    Some(mp4::write(&encoder.finish().unwrap(), 10 * FRAME_TIME).unwrap())
}
