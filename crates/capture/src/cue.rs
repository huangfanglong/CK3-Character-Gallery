//! The short sounds of a recording, for those who look at the game and not at the app.

use std::f64::consts::TAU;
use std::ptr::null_mut;
use std::sync::OnceLock;

use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

const SAMPLES_PER_SECOND: u32 = 48_000;

/// Tones swell from this volume to the loudest one and fade back to it.
const QUIET: f64 = 0.0001;
const LOUD: f64 = 0.12;
const SWELL_SECONDS: f64 = 0.012;
/// Tones go on a little after they have faded.
const REST_SECONDS: f64 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Start,
    Stop,
    Success,
    Failure,
}

impl Cue {
    /// The tones with their frequency in hertz, and their start and length in seconds.
    fn tones(self) -> &'static [(f64, f64, f64)] {
        match self {
            Cue::Start => &[(620.0, 0.0, 0.08), (880.0, 0.09, 0.11)],
            Cue::Stop => &[(740.0, 0.0, 0.08), (430.0, 0.09, 0.12)],
            Cue::Success => &[(520.0, 0.0, 0.07), (660.0, 0.08, 0.07), (880.0, 0.16, 0.14)],
            Cue::Failure => &[(330.0, 0.0, 0.12), (220.0, 0.13, 0.2)],
        }
    }
}

/// Plays a sound and returns at once. Without a sound device, nothing happens.
pub fn play(cue: Cue) {
    static SOUNDS: [OnceLock<Vec<u8>>; 4] = [const { OnceLock::new() }; 4];
    let sound = SOUNDS[cue as usize].get_or_init(|| wave_file(cue.tones()));
    let how = SND_MEMORY | SND_ASYNC | SND_NODEFAULT;
    // SAFETY: the sound is a complete file in memory that is never freed.
    unsafe { PlaySoundW(sound.as_ptr().cast(), null_mut(), how) };
}

/// The loudness of a tone `at` seconds after its start.
fn volume(at: f64, seconds: f64) -> f64 {
    let between = |from: f64, to: f64, progress: f64| from * (to / from).powf(progress);
    if at < SWELL_SECONDS {
        between(QUIET, LOUD, at / SWELL_SECONDS)
    } else if at < seconds {
        between(
            LOUD,
            QUIET,
            (at - SWELL_SECONDS) / (seconds - SWELL_SECONDS),
        )
    } else {
        QUIET
    }
}

/// Renders tones as a sound file with one channel and 16 bits.
fn wave_file(tones: &[(f64, f64, f64)]) -> Vec<u8> {
    let ends = tones
        .iter()
        .map(|&(_, start, seconds)| start + seconds + REST_SECONDS);
    let count = (ends.fold(0.0, f64::max) * f64::from(SAMPLES_PER_SECOND)).round() as u32;
    let samples = (0..count).map(|index| {
        let now = f64::from(index) / f64::from(SAMPLES_PER_SECOND);
        let waves = tones.iter().map(|&(hertz, start, seconds)| {
            let at = now - start;
            let is_playing = (0.0..seconds + REST_SECONDS).contains(&at);
            if is_playing {
                volume(at, seconds) * (TAU * hertz * at).sin()
            } else {
                0.0
            }
        });
        (waves.sum::<f64>() * f64::from(i16::MAX)).round() as i16
    });

    let (channels, bytes_per_sample) = (1u16, 2u16);
    let data_bytes = count * u32::from(bytes_per_sample);
    let mut file = Vec::with_capacity(44 + data_bytes as usize);
    file.extend(b"RIFF");
    file.extend((36 + data_bytes).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend(1u16.to_le_bytes()); // uncompressed
    file.extend(channels.to_le_bytes());
    file.extend(SAMPLES_PER_SECOND.to_le_bytes());
    file.extend((SAMPLES_PER_SECOND * u32::from(bytes_per_sample)).to_le_bytes());
    file.extend(bytes_per_sample.to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(data_bytes.to_le_bytes());
    file.extend(samples.flat_map(i16::to_le_bytes));
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(cue: Cue) -> Vec<i16> {
        let file = wave_file(cue.tones());
        let (samples, _) = file[44..].as_chunks();
        samples.iter().copied().map(i16::from_le_bytes).collect()
    }

    /// The frequency of a part of a sound, from how often it swings upwards through zero.
    fn hertz(samples: &[i16], from: f64, to: f64) -> f64 {
        let at = |seconds: f64| (seconds * f64::from(SAMPLES_PER_SECOND)) as usize;
        let rises = samples[at(from)..at(to)]
            .windows(2)
            .filter(|pair| pair[0] < 0 && pair[1] >= 0);
        rises.count() as f64 / (to - from)
    }

    #[test]
    fn sounds_are_complete_files() {
        for (cue, seconds) in [
            (Cue::Start, 0.22),
            (Cue::Stop, 0.23),
            (Cue::Success, 0.32),
            (Cue::Failure, 0.35),
        ] {
            let file = wave_file(cue.tones());
            let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
            assert_eq!(
                (&file[..4], &file[8..16], &file[36..40]),
                (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..])
            );
            assert_eq!(number(4) as usize, file.len() - 8);
            assert_eq!(number(40) as usize, file.len() - 44);
            assert_eq!(number(24), 48_000);
            let length = (file.len() - 44) as f64 / 2.0 / 48_000.0;
            assert!((length - seconds).abs() < 0.001, "{cue:?}: {length}");
        }
    }

    #[test]
    fn tones_have_their_pitch_and_do_not_click() {
        let start = samples(Cue::Start);
        assert!((hertz(&start, 0.005, 0.075) - 620.0).abs() < 20.0);
        assert!((hertz(&start, 0.105, 0.195) - 880.0).abs() < 20.0);
        let failure = samples(Cue::Failure);
        assert!((hertz(&failure, 0.01, 0.11) - 330.0).abs() < 15.0);
        assert!((hertz(&failure, 0.16, 0.32) - 220.0).abs() < 15.0);
        for cue in [Cue::Start, Cue::Stop, Cue::Success, Cue::Failure] {
            let samples = samples(cue);
            let loudest = samples
                .iter()
                .map(|sample| sample.unsigned_abs())
                .max()
                .unwrap();
            assert!((3_600..=3_932).contains(&loudest), "{cue:?}: {loudest}");
            assert!(
                samples[0].abs() < 5 && samples[samples.len() - 1].abs() < 5,
                "{cue:?}"
            );
        }
    }
}
