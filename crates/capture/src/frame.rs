use std::sync::Arc;

use crate::loops::Picture;

/// The side of the grid that a picture is reduced to for comparing it with others.
const SUMMARY_CELLS: usize = 32;

/// A picture: opaque pixels, row by row from the top, with one byte each for red, green, blue and
/// alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Picture for Frame {
    /// The average brightness and color of every cell of a small grid. The two color values are
    /// scaled like brightness, so that all three count the same.
    fn summary(&self) -> Vec<f32> {
        let (width, height) = (self.width as usize, self.height as usize);
        let edge = |cell: usize, length: usize| cell * length / SUMMARY_CELLS;
        let (pixels, _) = self.pixels.as_chunks::<4>();
        let mut summary = Vec::with_capacity(SUMMARY_CELLS * SUMMARY_CELLS * 3);
        for row in 0..SUMMARY_CELLS {
            let lines = &pixels[edge(row, height) * width..edge(row + 1, height) * width];
            for cell in 0..SUMMARY_CELLS {
                let columns = edge(cell, width)..edge(cell + 1, width);
                let (mut sums, mut count) = ([0u32; 3], 0u32);
                for line in lines.chunks_exact(width) {
                    for &[red, green, blue, _] in &line[columns.clone()] {
                        sums[0] += u32::from(red);
                        sums[1] += u32::from(green);
                        sums[2] += u32::from(blue);
                        count += 1;
                    }
                }
                let [red, green, blue] = sums.map(|sum| sum as f32 / (count.max(1) * 255) as f32);
                let luma = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
                summary.extend([luma, (blue - luma) / 1.8556, (red - luma) / 1.5748]);
            }
        }
        summary
    }

    fn mixed(&self, other: &Frame, share: f32) -> Frame {
        let share = (share * 256.0).round() as u32;
        let pixels = self.pixels.iter().zip(&other.pixels).map(|(&from, &to)| {
            ((u32::from(from) * (256 - share) + u32::from(to) * share + 128) >> 8) as u8
        });
        Frame {
            pixels: pixels.collect(),
            ..*self
        }
    }
}

/// A picture that something else may still look at.
impl Picture for Arc<Frame> {
    fn summary(&self) -> Vec<f32> {
        Frame::summary(self)
    }

    fn mixed(&self, other: &Self, share: f32) -> Self {
        Arc::new(Frame::mixed(self, other, share))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(color: [u8; 4]) -> Frame {
        Frame {
            width: 450,
            height: 450,
            pixels: color.repeat(450 * 450),
        }
    }

    #[test]
    fn a_summary_holds_brightness_and_color() {
        let summary = plain([255, 0, 0, 255]).summary();
        assert_eq!(summary.len(), 32 * 32 * 3);
        for cell in summary.as_chunks::<3>().0 {
            assert!((cell[0] - 0.2126).abs() < 1e-5, "{cell:?}");
            assert!((cell[1] + 0.2126 / 1.8556).abs() < 1e-5, "{cell:?}");
            assert!((cell[2] - 0.5).abs() < 1e-5, "{cell:?}");
        }
    }

    #[test]
    fn a_summary_keeps_places_apart() {
        let mut frame = plain([0, 0, 0, 255]);
        // The bottom right cell covers the last 15 lines and columns.
        for line in 435..450 {
            let start = (line * 450 + 435) * 4;
            frame.pixels[start..start + 15 * 4].fill(255);
        }
        let summary = frame.summary();
        let luma: Vec<f32> = summary.iter().copied().step_by(3).collect();
        assert!((luma[32 * 32 - 1] - 1.0).abs() < 1e-5);
        assert!(luma[..32 * 32 - 1].iter().all(|&luma| luma == 0.0));
    }

    #[test]
    fn mixing_starts_with_one_picture_and_ends_with_the_other() {
        let (dark, light) = (plain([10, 20, 30, 255]), plain([210, 120, 30, 255]));
        assert_eq!(dark.mixed(&light, 0.0), dark);
        assert_eq!(dark.mixed(&light, 1.0), light);
        assert_eq!(dark.mixed(&light, 0.5), plain([110, 70, 30, 255]));
    }
}
