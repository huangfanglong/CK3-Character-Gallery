//! Finds the few colors that represent a picture best.

use std::ops::Range;

use crate::crop::Pixel;

/// Colors that agree in this many leading bits of every channel are counted as one.
const BITS: usize = 6;
const CELLS: usize = 1 << (3 * BITS);
/// How often the colors are moved to the middle of the pixels that use them.
const REFINEMENTS: usize = 4;

fn cell([red, green, blue]: [u8; 3]) -> usize {
    let leading = |channel: u8| usize::from(channel >> (8 - BITS));
    leading(red) << (2 * BITS) | leading(green) << BITS | leading(blue)
}

/// A GIF knows no half transparent pixels.
pub(crate) fn is_opaque([.., alpha]: &Pixel) -> bool {
    *alpha >= 128
}

/// The colors of sample pictures.
pub(crate) struct Samples {
    /// The sums of red, green and blue, and the number of pixels.
    cells: Vec<[u64; 4]>,
}

impl Samples {
    pub(crate) fn new() -> Self {
        Self {
            cells: vec![[0; 4]; CELLS],
        }
    }

    pub(crate) fn add(&mut self, picture: &[Pixel]) {
        for &[red, green, blue, _] in picture.iter().filter(|pixel| is_opaque(pixel)) {
            let sums = &mut self.cells[cell([red, green, blue])];
            for (sum, value) in sums.iter_mut().zip([red, green, blue, 1]) {
                *sum += u64::from(value);
            }
        }
    }

    /// At most `max` colors.
    pub(crate) fn palette(&self, max: usize) -> Palette {
        let mut colors: Vec<Color> = self
            .cells
            .iter()
            .enumerate()
            .filter(|(_, sums)| sums[3] > 0)
            .map(|(cell, &[red, green, blue, pixels])| {
                let mean = [red, green, blue].map(|sum| sum as f64 / pixels as f64);
                Color {
                    cell,
                    mean,
                    pixels: pixels as f64,
                }
            })
            .collect();

        let groups = split(&mut colors, max);
        let mut palette: Vec<[f64; 3]> = groups
            .into_iter()
            .filter_map(|group| mean(&colors[group]))
            .collect();
        for _ in 0..REFINEMENTS {
            let mut users = vec![Vec::new(); palette.len()];
            for color in &colors {
                users[nearest(&palette, color.mean)].push(*color);
            }
            for (color, users) in palette.iter_mut().zip(&users) {
                *color = mean(users).unwrap_or(*color);
            }
        }

        let mut positions = vec![None; CELLS];
        for color in &colors {
            positions[color.cell] = Some(nearest(&palette, color.mean) as u8);
        }
        Palette {
            colors: palette,
            positions,
        }
    }
}

pub(crate) struct Palette {
    colors: Vec<[f64; 3]>,
    /// The nearest of the colors for every cell that is known so far.
    positions: Vec<Option<u8>>,
}

impl Palette {
    /// Red, green and blue of all colors in a row.
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        self.colors
            .iter()
            .flatten()
            .map(|channel| channel.round() as u8)
            .collect()
    }

    /// The position of the color that is nearest to the given one.
    pub(crate) fn position(&mut self, color: [u8; 3]) -> u8 {
        *self.positions[cell(color)]
            .get_or_insert_with(|| nearest(&self.colors, color.map(f64::from)) as u8)
    }
}

/// The pixels of one cell.
#[derive(Clone, Copy)]
struct Color {
    cell: usize,
    mean: [f64; 3],
    pixels: f64,
}

/// Weighted sums, from which a mean and the distance to it follow.
#[derive(Clone, Copy, Default)]
struct Sums {
    values: [f64; 3],
    squares: [f64; 3],
    weight: f64,
}

impl Sums {
    /// The root keeps a large background from taking all colors from small details.
    fn of(colors: &[Color]) -> Self {
        let mut sums = Self::default();
        for color in colors {
            sums.add(color.mean, color.pixels.sqrt());
        }
        sums
    }

    fn add(&mut self, color: [f64; 3], weight: f64) {
        for (channel, value) in color.into_iter().enumerate() {
            self.values[channel] += value * weight;
            self.squares[channel] += value * value * weight;
        }
        self.weight += weight;
    }

    /// How far the colors are from their mean, per channel.
    fn errors(&self) -> [f64; 3] {
        [0, 1, 2].map(|channel| {
            self.squares[channel] - self.values[channel] * self.values[channel] / self.weight
        })
    }
}

/// The mean of all pixels, so that a large even area keeps exactly its color.
fn mean(colors: &[Color]) -> Option<[f64; 3]> {
    let mut sums = Sums::default();
    for color in colors {
        sums.add(color.mean, color.pixels);
    }
    (sums.weight > 0.0).then(|| sums.values.map(|sum| sum / sums.weight))
}

/// Divides the group whose colors differ most, until there are enough groups.
fn split(colors: &mut [Color], max: usize) -> Vec<Range<usize>> {
    let error = |colors: &[Color]| match colors.len() {
        0 | 1 => 0.0,
        _ => Sums::of(colors).errors().iter().sum(),
    };
    let mut groups = vec![(error(colors), 0..colors.len())];
    while groups.len() < max {
        let widest = (0..groups.len())
            .filter(|index| groups[*index].1.len() > 1)
            .max_by(|a, b| groups[*a].0.total_cmp(&groups[*b].0));
        let Some(widest) = widest else { break };
        let (_, group) = groups.swap_remove(widest);
        let middle = group.start + divide(&mut colors[group.clone()]);
        for half in [group.start..middle, middle..group.end] {
            groups.push((error(&colors[half.clone()]), half));
        }
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

/// Sorts at least two colors and returns where to cut them so that both halves are even.
fn divide(colors: &mut [Color]) -> usize {
    let all = Sums::of(colors);
    let errors = all.errors();
    let channel = (0..3)
        .max_by(|a, b| errors[*a].total_cmp(&errors[*b]))
        .unwrap_or(0);
    colors.sort_unstable_by(|a, b| a.mean[channel].total_cmp(&b.mean[channel]));

    let mut below = Sums::default();
    let mut best = (f64::NEG_INFINITY, 1);
    for (index, color) in colors[..colors.len() - 1].iter().enumerate() {
        below.add(color.mean, color.pixels.sqrt());
        let evenness: f64 = (0..3)
            .map(|channel| {
                let low = below.values[channel];
                let high = all.values[channel] - low;
                low * low / below.weight + high * high / (all.weight - below.weight)
            })
            .sum();
        if evenness > best.0 {
            best = (evenness, index + 1);
        }
    }
    best.1
}

fn nearest(palette: &[[f64; 3]], color: [f64; 3]) -> usize {
    let mut best = (f64::INFINITY, 0);
    for (index, candidate) in palette.iter().enumerate() {
        let distance = (candidate[0] - color[0]).powi(2)
            + (candidate[1] - color[1]).powi(2)
            + (candidate[2] - color[2]).powi(2);
        if distance < best.0 {
            best = (distance, index);
        }
    }
    best.1
}
