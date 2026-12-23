use std::fs::{self, File};

use archive::{Crop, GifInfo, PORTRAIT_SIZE, crop_gif, inspect_gif, read_gif};
use gif::{ColorOutput, DecodeOptions, DisposalMethod, Encoder, Extension, Frame, Repeat};

use crate::TestFolder;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
const CLEAR: [u8; 4] = [0; 4];
/// Frames refer to these colors by position. Position 4 is meant for transparent pixels.
const PALETTE: &[u8] = &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0, 9, 9, 9];

fn frame(width: u16, height: u16, indexes: &[u8]) -> Frame<'static> {
    Frame {
        width,
        height,
        buffer: indexes.to_vec().into(),
        ..Frame::default()
    }
}

fn write_gif(width: u16, height: u16, repeat: Repeat, frames: &[Frame]) -> Vec<u8> {
    let mut encoder = Encoder::new(Vec::new(), width, height, PALETTE).unwrap();
    encoder.set_repeat(repeat).unwrap();
    for frame in frames {
        encoder.write_frame(frame).unwrap();
    }
    encoder.into_inner().unwrap()
}

struct Portrait {
    repeat: Repeat,
    frames: Vec<Frame<'static>>,
}

impl Portrait {
    /// The color at a position from 0 to 1. Even areas next to a border between two colors may
    /// be a trace away from their own, because all of them share the palette.
    fn pixel(&self, frame: usize, x: f64, y: f64) -> [u8; 4] {
        let position = |part: f64| (part * PORTRAIT_SIZE as f64) as usize;
        let index = (position(y) * PORTRAIT_SIZE + position(x)) * 4;
        let pixel: [u8; 4] = self.frames[frame].buffer[index..index + 4]
            .try_into()
            .unwrap();
        let is_close = |color: &[u8; 4]| color.iter().zip(pixel).all(|(a, b)| a.abs_diff(b) <= 2);
        [RED, GREEN, BLUE, YELLOW]
            .into_iter()
            .find(is_close)
            .unwrap_or(pixel)
    }
}

fn read_portrait(bytes: &[u8]) -> Portrait {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    let mut decoder = options.read_info(bytes).unwrap();
    assert_eq!((decoder.width(), decoder.height()), (450, 450));
    let repeat = decoder.repeat();
    let mut frames = Vec::new();
    while let Some(frame) = decoder.read_next_frame().unwrap() {
        assert_eq!(
            (frame.left, frame.top, frame.width, frame.height),
            (0, 0, 450, 450)
        );
        assert!(frame.palette.is_none(), "All frames share one palette.");
        frames.push(frame.clone());
    }
    Portrait { repeat, frames }
}

fn crop(bytes: &[u8], x: f64, y: f64, size: f64) -> Portrait {
    read_portrait(&crop_gif(bytes, Crop { x, y, size }).unwrap())
}

#[test]
fn an_animation_keeps_its_frames_timing_and_repetitions() {
    let source = write_gif(
        4,
        3,
        Repeat::Finite(2),
        &[
            Frame {
                delay: 8,
                ..frame(4, 3, &[0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1])
            },
            Frame {
                delay: 12,
                ..frame(4, 3, &[2, 3, 3, 3, 2, 3, 3, 3, 2, 3, 3, 3])
            },
            frame(4, 3, &[0; 12]),
        ],
    );
    assert_eq!(
        inspect_gif(&source).unwrap(),
        GifInfo {
            width: 4,
            height: 3,
            frames: 3,
            animated: true
        }
    );
    let portrait = crop(&source, 1.0, 0.0, 3.0);
    let delays: Vec<u16> = portrait.frames.iter().map(|frame| frame.delay).collect();
    assert_eq!(delays, [8, 12, 0]);
    assert_eq!(portrait.repeat, Repeat::Finite(2));
    for (frame, color) in portrait.frames.iter().zip([GREEN, YELLOW, RED]) {
        assert!(
            frame
                .buffer
                .as_chunks()
                .0
                .iter()
                .all(|pixel| *pixel == color)
        );
    }
}

#[test]
fn a_gif_with_one_frame_is_no_animation() {
    let source = write_gif(2, 1, Repeat::Finite(0), &[frame(2, 1, &[0, 2])]);
    assert!(!inspect_gif(&source).unwrap().animated);
    let portrait = crop(&source, 1.0, 0.0, 1.0);
    assert_eq!(
        (portrait.frames.len(), portrait.repeat),
        (1, Repeat::Finite(0))
    );
    assert_eq!(portrait.pixel(0, 0.5, 0.5), BLUE);
}

#[test]
fn repetitions_are_found_anywhere_in_the_file() {
    for (name, count, expected) in [
        (b"NETSCAPE2.0", [1, 0, 0], Repeat::Infinite),
        (b"NETSCAPE2.0", [1, 5, 1], Repeat::Finite(261)),
        (b"ANIMEXTS1.0", [1, 7, 0], Repeat::Finite(7)),
    ] {
        let mut encoder = Encoder::new(Vec::new(), 1, 1, PALETTE).unwrap();
        encoder.write_frame(&frame(1, 1, &[0])).unwrap();
        encoder
            .write_raw_extension(Extension::Application.into(), &[name, &count])
            .unwrap();
        encoder.write_frame(&frame(1, 1, &[1])).unwrap();
        let source = encoder.into_inner().unwrap();
        assert_eq!(crop(&source, 0.0, 0.0, 1.0).repeat, expected);
    }
}

#[test]
fn transparent_pixels_stay_transparent() {
    let holes = Frame {
        transparent: Some(4),
        ..frame(2, 2, &[0, 4, 4, 2])
    };
    let portrait = crop(&write_gif(2, 2, Repeat::Finite(0), &[holes]), 0.0, 0.0, 2.0);
    assert_eq!(portrait.pixel(0, 0.1, 0.1), RED);
    assert_eq!(portrait.pixel(0, 0.9, 0.9), BLUE);
    assert_eq!(portrait.pixel(0, 0.9, 0.1)[3], 0);
    let is_pure = |pixel: &[u8; 4]| pixel[3] == 0 || *pixel == RED || *pixel == BLUE;
    let pixels = portrait.frames[0].buffer.as_chunks().0;
    let mixed = pixels
        .iter()
        .filter(|pixel| !is_pure(pixel) && pixel[0] < 30 && pixel[2] < 30);
    assert_eq!(mixed.count(), 0, "The edges around them do not turn dark.");
}

#[test]
fn transparency_outside_of_the_palette_samples_is_kept() {
    // Of 25 frames, only the one in the middle is no sample.
    let frames: Vec<Frame> = (0..25)
        .map(|index| {
            let corner = if index == 12 { 4 } else { 0 };
            let dispose = DisposalMethod::Background;
            Frame {
                transparent: Some(4),
                dispose,
                ..frame(2, 2, &[corner, 0, 0, 0])
            }
        })
        .collect();
    let portrait = crop(&write_gif(2, 2, Repeat::Infinite, &frames), 0.0, 0.0, 2.0);
    assert_eq!(portrait.frames.len(), 25);
    for index in 0..25 {
        let expected = if index == 12 { 0 } else { 255 };
        assert_eq!(
            portrait.pixel(index, 0.0, 0.0)[3],
            expected,
            "in frame {index}"
        );
    }
}

#[test]
fn every_frame_continues_the_picture_as_it_was_left() {
    let full = |dispose| Frame {
        dispose,
        ..frame(2, 2, &[0; 4])
    };
    let corner = |left, top, color, dispose| Frame {
        left,
        top,
        dispose,
        ..frame(1, 1, &[color])
    };
    let at_corners = |portrait: &Portrait, frame| {
        [(0.1, 0.1), (0.9, 0.1), (0.1, 0.9), (0.9, 0.9)].map(|(x, y)| portrait.pixel(frame, x, y))
    };

    let source = write_gif(
        2,
        2,
        Repeat::Infinite,
        &[
            full(DisposalMethod::Keep),
            corner(1, 0, 1, DisposalMethod::Previous),
            corner(0, 1, 2, DisposalMethod::Background),
            corner(1, 1, 3, DisposalMethod::Any),
            corner(1, 1, 3, DisposalMethod::Any),
        ],
    );
    let portrait = crop(&source, 0.0, 0.0, 2.0);
    assert_eq!(at_corners(&portrait, 0), [RED; 4]);
    assert_eq!(at_corners(&portrait, 1), [RED, GREEN, RED, RED]);
    assert_eq!(
        at_corners(&portrait, 2),
        [RED, RED, BLUE, RED],
        "The green corner is gone."
    );
    let [first, second, third, last] = at_corners(&portrait, 3);
    assert_eq!([first, second, last], [RED, RED, YELLOW]);
    assert_eq!(third[3], CLEAR[3], "The blue corner left a hole.");
    assert_eq!(at_corners(&portrait, 4), at_corners(&portrait, 3));
    assert!(
        portrait
            .frames
            .iter()
            .all(|frame| frame.dispose == DisposalMethod::Background)
    );
}

#[test]
fn interlaced_frames_are_put_in_order() {
    // The file contains the first and third row before the second and fourth.
    let source = Frame {
        interlaced: true,
        ..frame(4, 4, &[[0; 4], [2; 4], [1; 4], [3; 4]].concat())
    };
    let portrait = crop(
        &write_gif(4, 4, Repeat::Finite(0), &[source]),
        0.0,
        0.0,
        4.0,
    );
    let rows = [0.1, 0.375, 0.625, 0.9].map(|y| portrait.pixel(0, 0.5, y));
    assert_eq!(rows, [RED, GREEN, BLUE, YELLOW]);
}

#[test]
fn many_colors_are_reproduced_closely() {
    let palette: Vec<u8> = (0..=255)
        .flat_map(|step: u8| [step, 255 - step, step / 2])
        .collect();
    let indexes: Vec<u8> = (0..256).flat_map(|_| 0..=255).collect();
    let mut encoder = Encoder::new(Vec::new(), 256, 256, &palette).unwrap();
    encoder.write_frame(&frame(256, 256, &indexes)).unwrap();
    let portrait = crop(&encoder.into_inner().unwrap(), 0.0, 0.0, 256.0);
    for x in 0..450 {
        let position = f64::from(x) / 450.0;
        let step = (position * 256.0).clamp(0.0, 255.0);
        let expected = [step, 255.0 - step, step / 2.0];
        for (channel, expected) in portrait.pixel(0, position, 0.5).into_iter().zip(expected) {
            assert!(
                (f64::from(channel) - expected).abs() < 5.0,
                "{channel} is not {expected}"
            );
        }
    }
}

#[test]
fn incomplete_files_are_shown_as_far_as_possible() {
    let frames = [frame(2, 2, &[0; 4]), frame(2, 2, &[1; 4])];
    let source = write_gif(2, 2, Repeat::Finite(3), &frames);
    let without_end = &source[..source.len() - 1];
    assert_eq!(crop_gif(without_end, WHOLE), crop_gif(&source, WHOLE));
    let cut = crop(&source[..source.len() - 4], 0.0, 0.0, 2.0);
    assert_eq!((cut.frames.len(), cut.pixel(0, 0.5, 0.5)), (2, RED));

    // The data ends after two of four pixels. The rest is transparent, or has the first color.
    let mut short = frame(2, 1, &[1, 1]);
    short.make_lzw_pre_encoded();
    short.height = 2;
    for (transparent, expected) in [(None, RED), (Some(4), YELLOW)] {
        let mut encoder = Encoder::new(Vec::new(), 2, 2, PALETTE).unwrap();
        encoder.write_frame(&frame(2, 2, &[3; 4])).unwrap();
        encoder
            .write_lzw_pre_encoded_frame(&Frame {
                transparent,
                ..short.clone()
            })
            .unwrap();
        let portrait = crop(&encoder.into_inner().unwrap(), 0.0, 0.0, 2.0);
        assert_eq!(
            [portrait.pixel(1, 0.5, 0.1), portrait.pixel(1, 0.5, 0.9)],
            [GREEN, expected]
        );
    }
}

const WHOLE: Crop = Crop {
    x: 0.0,
    y: 0.0,
    size: 2.0,
};

#[test]
fn one_damaged_frame_does_not_cost_the_others() {
    // Enough different pixels for several blocks of data, of which the last ones are damaged.
    let mut number = 1_u32;
    let mut next_color = || {
        number = number.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (number >> 16) as u8 % 4
    };
    let indexes: Vec<u8> = (0..64 * 64).map(|_| next_color()).collect();
    let mut damaged = frame(64, 64, &indexes);
    damaged.make_lzw_pre_encoded();
    let mut data = damaged.buffer.to_vec();
    assert!(data.len() > 600);
    data[600..].fill(0xff);
    damaged.buffer = data.into();
    let mut encoder = Encoder::new(Vec::new(), 64, 64, PALETTE).unwrap();
    encoder.write_frame(&frame(64, 64, &[0; 64 * 64])).unwrap();
    encoder.write_lzw_pre_encoded_frame(&damaged).unwrap();
    encoder.write_frame(&frame(64, 64, &[2; 64 * 64])).unwrap();
    encoder.write_frame(&frame(64, 64, &[3; 64 * 64])).unwrap();
    let portrait = crop(&encoder.into_inner().unwrap(), 0.0, 0.0, 64.0);
    assert_eq!(portrait.frames.len(), 4);
    let centers = [0, 2, 3].map(|frame| portrait.pixel(frame, 0.5, 0.5));
    assert_eq!(centers, [RED, BLUE, YELLOW]);
}

/// A GIF whose frames have no real data. Checking it does not need any.
fn describe_gif(width: u16, height: u16, frames: usize, frame_size: (u16, u16)) -> Vec<u8> {
    let mut encoder = Encoder::new(Vec::new(), width, height, PALETTE).unwrap();
    let mut frame = frame(1, 1, &[0]);
    frame.make_lzw_pre_encoded();
    (frame.width, frame.height) = frame_size;
    for _ in 0..frames {
        encoder.write_lzw_pre_encoded_frame(&frame).unwrap();
    }
    encoder.into_inner().unwrap()
}

#[test]
fn gifs_that_need_too_much_are_refused() {
    let refused = |source: &[u8]| {
        let error = inspect_gif(source).unwrap_err();
        assert_eq!(crop_gif(source, WHOLE).unwrap_err(), error);
        error
    };
    let small = (1, 1);
    assert!(inspect_gif(&describe_gif(2000, 2000, 5, small)).is_ok());
    assert_eq!(
        refused(&describe_gif(2001, 2000, 1, small)),
        "Animated portrait dimensions exceed the logical frame pixel limit."
    );
    assert!(inspect_gif(&describe_gif(1, 1, 300, small)).is_ok());
    assert_eq!(
        refused(&describe_gif(1, 1, 301, small)),
        "Animated portrait exceeds the 300 frames limit."
    );
    assert_eq!(
        refused(&describe_gif(2000, 2000, 6, small)),
        "Animated portrait exceeds the aggregate frame pixel limit."
    );
    for size in [(5, 1), (1, 4), (0, 1)] {
        assert_eq!(
            refused(&describe_gif(4, 3, 2, size)),
            "Animated portrait frame dimensions are invalid."
        );
    }

    let mut source = describe_gif(2000, 2000, 5, (2000, 2000));
    assert!(inspect_gif(&source).is_ok());
    source.resize(20 * 1024 * 1024, 0);
    assert_eq!(
        refused(&source),
        "Animated portrait needs about 267 MB of decoded working memory, exceeding the 256 MB limit. Choose a smaller or shorter GIF."
    );
    source.resize(50 * 1024 * 1024 + 1, 0);
    assert_eq!(
        refused(&source),
        "Animated portrait exceeds the 50 MB file-size limit."
    );
}

#[test]
fn a_file_is_only_read_if_it_is_small_enough() {
    let folder = TestFolder::new();
    let source = write_gif(1, 1, Repeat::Finite(0), &[frame(1, 1, &[0])]);
    let path = folder.join("portrait.gif");
    fs::write(&path, &source).unwrap();
    assert_eq!(read_gif(&path).unwrap(), source);
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(50 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(
        read_gif(&path).unwrap_err(),
        "Animated portrait exceeds the 50 MB file-size limit."
    );
    assert!(
        read_gif(&folder.join("missing.gif"))
            .unwrap_err()
            .contains("missing.gif")
    );
}

#[test]
fn other_files_are_refused() {
    for source in [
        &b""[..],
        b"GIF",
        b"not a gif",
        b"GIF88a and more",
        b"\x89PNG\r\n\x1a\n",
    ] {
        assert_eq!(
            inspect_gif(source).unwrap_err(),
            "The selected file is not a valid GIF image."
        );
    }
    let no_frames = write_gif(1, 1, Repeat::Finite(0), &[]);
    for source in [&b"GIF89a"[..], &no_frames, &describe_gif(0, 1, 1, (1, 1))] {
        assert_eq!(
            inspect_gif(source).unwrap_err(),
            "The portrait dimensions or frames could not be read."
        );
    }
}
