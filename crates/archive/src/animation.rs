//! Animated portraits: checks a GIF, cuts a square out of it and writes it again.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

use gif::{
    DecodeOptions, Decoder, DecodingError, DisposalMethod, Encoder, EncodingError, Frame, Repeat,
};

use crate::crop::{Crop, Filter, PORTRAIT_SIZE, Pixel, Scaler};
use crate::files::file_error;
use crate::palette::{Samples, is_opaque};

const MAX_BYTES: usize = 50 * 1024 * 1024;
const MAX_FRAMES: usize = 300;
const MAX_PIXELS: usize = 4_000_000;
/// The pixels of all frames together.
const MAX_TOTAL_PIXELS: usize = 20_000_000;
const MAX_MEMORY: usize = 256 * 1024 * 1024;
/// All frames share one palette, which is made from this many of them.
const PALETTE_SAMPLES: usize = 24;

const TOO_LARGE: &str = "Animated portrait exceeds the 50 MB file-size limit.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GifInfo {
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    /// Whether there is more than one frame.
    pub animated: bool,
}

/// Reads a GIF file, unless it is too large for a portrait.
pub fn read_gif(path: &Path) -> Result<Vec<u8>, String> {
    let size = fs::metadata(path).map_err(file_error(path))?.len();
    if size > MAX_BYTES as u64 {
        return Err(TOO_LARGE.into());
    }
    fs::read(path).map_err(file_error(path))
}

/// Checks whether [`crop_gif`] accepts a GIF, without decoding the frames.
pub fn inspect_gif(bytes: &[u8]) -> Result<GifInfo, String> {
    if bytes.len() > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    let mut decoder = open(bytes)?;
    let (width, height) = (usize::from(decoder.width()), usize::from(decoder.height()));
    let mut frames = 0;
    let mut frame_pixels = 0;
    let mut frames_fit = true;
    while let Ok(Some(frame)) = decoder.next_frame_info() {
        let (frame_width, frame_height) = (usize::from(frame.width), usize::from(frame.height));
        frames += 1;
        frame_pixels += frame_width * frame_height;
        frames_fit &= frame_width > 0
            && frame_height > 0
            && usize::from(frame.left) + frame_width <= width
            && usize::from(frame.top) + frame_height <= height;
    }

    if width == 0 || height == 0 || frames == 0 {
        return Err("The portrait dimensions or frames could not be read.".into());
    }
    if width * height > MAX_PIXELS {
        return Err("Animated portrait dimensions exceed the logical frame pixel limit.".into());
    }
    if frames > MAX_FRAMES {
        return Err("Animated portrait exceeds the 300 frames limit.".into());
    }
    if width * height * frames > MAX_TOTAL_PIXELS {
        return Err("Animated portrait exceeds the aggregate frame pixel limit.".into());
    }
    if !frames_fit {
        return Err("Animated portrait frame dimensions are invalid.".into());
    }
    // A generous estimate: the frames, the pictures they add up to, the palette samples and
    // copies of the file.
    let samples = frames.min(PALETTE_SAMPLES) * PORTRAIT_SIZE * PORTRAIT_SIZE;
    let memory = (frame_pixels * 2 + width * height * 3 + samples * 2) * 4 + bytes.len() * 3;
    if memory > MAX_MEMORY {
        let needed = memory.div_ceil(1024 * 1024);
        let limit = MAX_MEMORY / (1024 * 1024);
        return Err(format!(
            "Animated portrait needs about {needed} MB of decoded working memory, exceeding the {limit} MB limit. Choose a smaller or shorter GIF."
        ));
    }
    Ok(GifInfo {
        width: width as u32,
        height: height as u32,
        frames,
        animated: frames > 1,
    })
}

/// Turns a GIF into a portrait, which is a GIF with the same timing.
pub fn crop_gif(bytes: &[u8], crop: Crop) -> Result<Vec<u8>, String> {
    let info = inspect_gif(bytes)?;
    let scaler = Scaler::new(
        crop,
        info.width as usize,
        info.height as usize,
        Filter::Linear,
    );

    let sampled = sample_positions(info.frames);
    let mut samples = Samples::new();
    let mut has_holes = false;
    play(bytes, |position, picture, _| {
        has_holes |= scaler
            .rows(picture)
            .flatten()
            .any(|[.., alpha]| *alpha == 0);
        if sampled.contains(&position) {
            samples.add(&scaler.scale(picture));
        }
        Ok(())
    })?;
    let mut palette = samples.palette(if has_holes { 255 } else { 256 });
    let mut colors = palette.to_bytes();
    let transparent = has_holes.then_some((colors.len() / 3) as u8);
    if has_holes {
        colors.extend([0; 3]);
    }

    let failed = |_: EncodingError| "Animated portrait processing failed.".to_owned();
    let size = PORTRAIT_SIZE as u16;
    let mut encoder = Encoder::new(Vec::new(), size, size, &colors).map_err(failed)?;
    encoder.set_repeat(repeat(bytes)).map_err(failed)?;
    play(bytes, |_, picture, delay| {
        let positions = scaler
            .scale(picture)
            .into_iter()
            .map(|pixel| match transparent {
                Some(position) if !is_opaque(&pixel) => position,
                _ => palette.position([pixel[0], pixel[1], pixel[2]]),
            });
        let frame = Frame {
            delay,
            dispose: DisposalMethod::Background,
            transparent,
            width: size,
            height: size,
            buffer: positions.collect(),
            ..Frame::default()
        };
        encoder.write_frame(&frame).map_err(failed)
    })?;
    encoder.into_inner().map_err(failed)
}

/// Many GIFs in circulation lost their last bytes. The zeros behind the file complete them.
fn open(bytes: &[u8]) -> Result<Decoder<impl Read>, String> {
    DecodeOptions::new()
        .read_info(bytes.chain(io::repeat(0)))
        .map_err(|_| "The selected file is not a valid GIF image.".to_owned())
}

/// Calls `show` for every frame with its position, the whole picture that is visible then, and
/// the time until the next frame.
fn play(
    bytes: &[u8],
    mut show: impl FnMut(usize, &[Pixel], u16) -> Result<(), String>,
) -> Result<(), String> {
    let mut decoder = open(bytes)?;
    let width = usize::from(decoder.width());
    let mut picture = vec![[0; 4]; width * usize::from(decoder.height())];
    let mut position = 0;
    while let Ok(Some(frame)) = decoder.next_frame_info() {
        let frame = frame.clone();
        let colors = decoder.palette().unwrap_or_default().as_chunks().0.to_vec();
        // Pixels that are missing in the file are transparent if possible.
        let missing = frame.transparent.unwrap_or(0);
        let mut indexes = vec![missing; usize::from(frame.width) * usize::from(frame.height)];
        if let Err(DecodingError::LzwError(_)) = decoder.read_into_buffer(&mut indexes) {
            // The decoder loses its place in damaged data. From the start of the file, it finds
            // the next frame by skipping this one.
            decoder = open(bytes)?;
            for _ in 0..=position {
                let _ = decoder.next_frame_info();
            }
        }

        let before = (frame.dispose == DisposalMethod::Previous).then(|| picture.clone());
        let rows = covered_rows(&mut picture, width, &frame);
        for (row, indexes) in rows.zip(indexes.chunks_exact(frame.width.into())) {
            for (pixel, index) in row.iter_mut().zip(indexes) {
                if frame.transparent != Some(*index) {
                    let [red, green, blue] = colors.get(usize::from(*index)).unwrap_or(&[0; 3]);
                    *pixel = [*red, *green, *blue, 255];
                }
            }
        }
        show(position, &picture, frame.delay)?;
        if let Some(before) = before {
            picture = before;
        } else if frame.dispose == DisposalMethod::Background {
            covered_rows(&mut picture, width, &frame).for_each(|row| row.fill([0; 4]));
        }
        position += 1;
    }
    Ok(())
}

/// The part of the picture that a frame draws on.
fn covered_rows<'a>(
    picture: &'a mut [Pixel],
    width: usize,
    frame: &Frame,
) -> impl Iterator<Item = &'a mut [Pixel]> {
    let left = usize::from(frame.left);
    let right = left + usize::from(frame.width);
    let rows = picture
        .chunks_exact_mut(width)
        .skip(frame.top.into())
        .take(frame.height.into());
    rows.map(move |row| &mut row[left..right])
}

/// Frames that are spread evenly from the first to the last.
fn sample_positions(frames: usize) -> HashSet<usize> {
    let count = frames.min(PALETTE_SAMPLES);
    let distance = (frames - 1) as f64 / (count - 1).max(1) as f64;
    (0..count)
        .map(|index| (index as f64 * distance).round() as usize)
        .collect()
}

/// How often the animation repeats. This can stand anywhere in the file and under two names,
/// while the decoder only reads one of them, and only in front of the first frame.
fn repeat(bytes: &[u8]) -> Repeat {
    const HEADS: [&[u8; 16]; 2] = [
        b"\x21\xff\x0bNETSCAPE2.0\x03\x01",
        b"\x21\xff\x0bANIMEXTS1.0\x03\x01",
    ];
    let block = bytes
        .windows(18)
        .find(|block| HEADS.iter().any(|head| block.starts_with(*head)));
    match block.map(|block| u16::from_le_bytes([block[16], block[17]])) {
        None => Repeat::Finite(0),
        Some(0) => Repeat::Infinite,
        Some(count) => Repeat::Finite(count),
    }
}
