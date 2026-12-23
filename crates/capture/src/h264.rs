//! Takes H.264 streams apart and names their colors.

pub(crate) const SLICE: u8 = 1;
pub(crate) const KEY_SLICE: u8 = 5;
pub(crate) const SEQUENCE_PARAMETERS: u8 = 7;
pub(crate) const PICTURE_PARAMETERS: u8 = 8;

/// The units of a stream in which each one follows a start code (0, 0, 1).
pub(crate) fn units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = after_start_code(stream);
    std::iter::from_fn(move || {
        let current = rest?;
        rest = after_start_code(current);
        let end = rest.map_or(current.len(), |rest| current.len() - rest.len() - 3);
        // Zeros before the next start code are padding: a unit never ends with one.
        let end = current[..end]
            .iter()
            .rposition(|&byte| byte != 0)
            .map_or(0, |last| last + 1);
        Some(&current[..end])
    })
    .filter(|unit| !unit.is_empty())
}

fn after_start_code(stream: &[u8]) -> Option<&[u8]> {
    let start = stream.windows(3).position(|bytes| bytes == [0, 0, 1])?;
    Some(&stream[start + 3..])
}

pub(crate) fn kind(unit: &[u8]) -> u8 {
    unit[0] & 0x1f
}

/// Adds to the sequence parameters that the colors are those of BT.709 with limited range. The
/// encoder of Windows leaves this out, and players would then guess the colors of old TV sets
/// for such a small video. Returns nothing if the parameters have an unexpected form.
pub(crate) fn with_bt709(parameters: &[u8]) -> Option<Vec<u8>> {
    let mut bits = Bits {
        bits: to_bits(&without_escapes(parameters)),
        at: 0,
    };
    let has_vui = bits.skip_to_vui()?;
    // The signal is described: format 5 (unspecified), limited range, and with colors. Their
    // primaries, transfer function and matrix all have the number 1, which is BT.709.
    let mut colors = vec![1, 1, 0, 1, 0, 1];
    colors.extend([0, 0, 0, 0, 0, 0, 0, 1].repeat(3));
    let start = if has_vui {
        bits.skip_to_signal_type()?;
        let start = bits.at;
        bits.skip_signal_type()?;
        start
    } else {
        // Only the colors, everything else is absent.
        colors.splice(0..0, [1, 0, 0]);
        colors.extend([0; 6]);
        bits.at - 1
    };
    let end = bits.at;
    let mut all = bits.bits;
    let stop = all
        .iter()
        .rposition(|&bit| bit == 1)
        .filter(|&stop| stop >= end)?;
    all.truncate(stop + 1);
    all.splice(start..end, colors);
    all.resize(all.len().next_multiple_of(8), 0);
    Some(with_escapes(&from_bits(&all)))
}

/// Reads the sequence parameters from the start.
struct Bits {
    bits: Vec<u8>,
    at: usize,
}

impl Bits {
    fn take(&mut self, count: usize) -> Option<u32> {
        let bits = self.bits.get(self.at..self.at + count)?;
        self.at += count;
        Some(
            bits.iter()
                .fold(0, |value, &bit| value << 1 | u32::from(bit)),
        )
    }

    fn flag(&mut self) -> Option<bool> {
        self.take(1).map(|bit| bit == 1)
    }

    /// A number that is stored with as many zeros before it as bits after its first one.
    fn number(&mut self) -> Option<u32> {
        let zeros = self.bits.get(self.at..)?.iter().position(|&bit| bit == 1)?;
        self.at += zeros;
        (zeros < 32)
            .then(|| self.take(zeros + 1))?
            .map(|value| value - 1)
    }

    /// Goes behind the flag that tells whether there is usability information, and returns it.
    fn skip_to_vui(&mut self) -> Option<bool> {
        self.take(8)?;
        let profile = self.take(8)?;
        self.take(16)?;
        self.number()?;
        if matches!(profile, 100 | 110 | 122) {
            let color_format = self.number()?;
            self.number()?;
            self.number()?;
            let _lossless = self.flag()?;
            let has_scaling_lists = self.flag()?;
            if color_format != 1 || has_scaling_lists {
                return None;
            }
        }
        self.number()?;
        match self.number()? {
            0 => self.number()?,
            2 => 0,
            _ => return None,
        };
        let (_references, _gaps) = (self.number()?, self.flag()?);
        let (_width, _height) = (self.number()?, self.number()?);
        let only_whole_frames = self.flag()?;
        if !only_whole_frames {
            self.flag()?;
        }
        self.flag()?;
        let is_cropped = self.flag()?;
        if is_cropped {
            for _ in ["left", "right", "top", "bottom"] {
                self.number()?;
            }
        }
        self.flag()
    }

    fn skip_to_signal_type(&mut self) -> Option<()> {
        let has_aspect_ratio = self.flag()?;
        if has_aspect_ratio && self.take(8)? == 255 {
            self.take(32)?;
        }
        let has_overscan = self.flag()?;
        if has_overscan {
            self.flag()?;
        }
        Some(())
    }

    fn skip_signal_type(&mut self) -> Option<()> {
        let is_present = self.flag()?;
        if is_present {
            self.take(4)?;
            let has_colors = self.flag()?;
            if has_colors {
                self.take(24)?;
            }
        }
        Some(())
    }
}

fn to_bits(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |shift| byte >> shift & 1))
        .collect()
}

fn from_bits(bits: &[u8]) -> Vec<u8> {
    bits.chunks(8)
        .map(|bits| bits.iter().fold(0, |byte, bit| byte << 1 | bit))
        .collect()
}

/// In a unit, a 3 follows two zeros that could otherwise look like a start code.
fn without_escapes(unit: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(unit.len());
    let mut zeros = 0;
    for &byte in unit {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        plain.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    plain
}

fn with_escapes(plain: &[u8]) -> Vec<u8> {
    let mut unit = Vec::with_capacity(plain.len() + 4);
    let mut zeros = 0;
    for &byte in plain {
        if zeros == 2 && byte <= 3 {
            unit.push(3);
            zeros = 0;
        }
        unit.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    unit
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// What the encoder of Windows 11 writes for 450 x 450 pixels: no word about colors.
    const PLAIN: [u8; 28] = [
        0x67, 0x64, 0x00, 0x1e, 0xac, 0x2b, 0x40, 0xe8, 0x77, 0xc4, 0x44, 0x60, 0x22, 0x00, 0x00,
        0x03, 0x00, 0x02, 0x00, 0x00, 0x03, 0x00, 0x78, 0x1b, 0x41, 0x10, 0x8d, 0x40,
    ];

    /// The numbers for primaries, transfer function and matrix if they are given and the range
    /// is limited.
    pub(crate) fn colors_of(parameters: &[u8]) -> Option<[u32; 3]> {
        let mut bits = Bits {
            bits: to_bits(&without_escapes(parameters)),
            at: 0,
        };
        let has_vui = bits.skip_to_vui()?;
        bits.skip_to_signal_type()?;
        let (has_signal_type, _format) = (bits.flag()?, bits.take(3)?);
        let (has_full_range, has_colors) = (bits.flag()?, bits.flag()?);
        let colors = [bits.take(8)?, bits.take(8)?, bits.take(8)?];
        (has_vui && has_signal_type && !has_full_range && has_colors).then_some(colors)
    }

    #[test]
    fn a_stream_is_split_at_its_start_codes() {
        let stream = [
            0, 0, 0, 1, 9, 16, 0, 0, 0, 1, 0x67, 1, 0, 0, 3, 0, 5, 0, 0, 1, 0x65, 7, 0, 0,
        ];
        let units: Vec<&[u8]> = units(&stream).collect();
        assert_eq!(units, [&[9, 16][..], &[0x67, 1, 0, 0, 3, 0, 5], &[0x65, 7]]);
        assert_eq!(
            units.iter().map(|unit| kind(unit)).collect::<Vec<_>>(),
            [9, 7, 5]
        );
        assert_eq!(super::units(&[1, 2, 3]).count(), 0);
        assert_eq!(super::units(&[]).count(), 0);
    }

    #[test]
    fn colors_are_added_and_everything_else_stays() {
        assert_eq!(colors_of(&PLAIN), None);
        let named = with_bt709(&PLAIN).unwrap();
        assert_eq!(colors_of(&named), Some([1, 1, 1]));

        let bits = |unit: &[u8]| to_bits(&without_escapes(unit));
        let (before, after) = (bits(&PLAIN), bits(&named));
        let start = before.iter().zip(&after).position(|(a, b)| a != b).unwrap();
        let rest = |bits: &[u8], from: usize| {
            let stop = bits.iter().rposition(|&bit| bit == 1).unwrap();
            bits[from..=stop].to_vec()
        };
        assert_eq!(rest(&before, start + 1), rest(&after, start + 30));
        // Colors that are already there are replaced.
        assert_eq!(with_bt709(&named), Some(named));
    }

    #[test]
    fn colors_are_added_without_other_usability_information() {
        // The same parameters up to the flag for that information, which is now 0.
        let mut bits = Bits {
            bits: to_bits(&without_escapes(&PLAIN)),
            at: 0,
        };
        bits.skip_to_vui().unwrap();
        let mut short = bits.bits[..bits.at - 1].to_vec();
        short.extend([0, 1]);
        short.resize(short.len().next_multiple_of(8), 0);
        let named = with_bt709(&with_escapes(&from_bits(&short))).unwrap();
        assert_eq!(colors_of(&named), Some([1, 1, 1]));
        assert!(with_bt709(&[0x67, 100, 0]).is_none(), "too short");
    }

    #[test]
    fn units_never_contain_a_start_code() {
        let plain = [0, 0, 0, 0, 0, 1, 0, 0, 2, 0, 0, 3, 0, 0, 4];
        let unit = with_escapes(&plain);
        assert_eq!(
            unit,
            [0, 0, 3, 0, 0, 3, 0, 1, 0, 0, 3, 2, 0, 0, 3, 3, 0, 0, 4]
        );
        assert_eq!(without_escapes(&unit), plain);
    }
}
