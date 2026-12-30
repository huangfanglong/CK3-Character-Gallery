//! Cuts a square out of a picture and brings it to the size of a portrait.

use std::f64::consts::PI;

/// Width and height of every portrait in pixels.
pub const PORTRAIT_SIZE: usize = 450;

/// The square of a picture that becomes the portrait, in pixels of that picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub size: f64,
}

/// Turns a still picture into a portrait. Both are rows of RGBA pixels.
pub fn crop_still(rgba: &[u8], width: u32, height: u32, crop: Crop) -> Result<Vec<u8>, String> {
    let (width, height) = (width as usize, height as usize);
    let (picture, incomplete) = rgba.as_chunks();
    if picture.is_empty() || picture.len() != width * height || !incomplete.is_empty() {
        return Err("The clipboard image could not be decoded.".into());
    }
    let scaler = Scaler::new(crop, width, height, Filter::Lanczos);
    Ok(scaler.scale(picture).into_flattened())
}

/// Red, green, blue and alpha.
pub(crate) type Pixel = [u8; 4];

#[derive(Clone, Copy)]
pub(crate) enum Filter {
    /// Soft, and adds no colors that lie outside of what the picture has.
    Linear,
    /// Sharp.
    Lanczos,
}

impl Filter {
    /// How many pixels away a pixel still counts.
    fn radius(self) -> f64 {
        match self {
            Self::Linear => 1.0,
            Self::Lanczos => 3.0,
        }
    }

    fn weight(self, distance: f64) -> f64 {
        let distance = distance.abs();
        if distance >= self.radius() {
            return 0.0;
        }
        let wave = |x: f64| {
            if x == 0.0 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            }
        };
        match self {
            Self::Linear => 1.0 - distance,
            Self::Lanczos => wave(distance) * wave(distance / 3.0),
        }
    }
}

/// The source pixels that one output pixel is mixed from.
struct Mix {
    first: usize,
    weights: Vec<f32>,
}

/// Scales the same square of several pictures that all have the same size.
pub(crate) struct Scaler {
    width: usize,
    x: usize,
    y: usize,
    size: usize,
    mixes: Vec<Mix>,
}

impl Scaler {
    /// The square is moved and shrunk until it lies within the picture.
    pub(crate) fn new(crop: Crop, width: usize, height: usize, filter: Filter) -> Self {
        let x = (crop.x.round() as usize).min(width - 1);
        let y = (crop.y.round() as usize).min(height - 1);
        let size = (crop.size.round() as usize)
            .min(width - x)
            .min(height - y)
            .max(1);
        Self {
            width,
            x,
            y,
            size,
            mixes: mixes(size, filter),
        }
    }

    /// The rows of the square.
    pub(crate) fn rows<'a>(&self, picture: &'a [Pixel]) -> impl Iterator<Item = &'a [Pixel]> {
        let columns = self.x..self.x + self.size;
        let rows = picture
            .chunks_exact(self.width)
            .skip(self.y)
            .take(self.size);
        rows.map(move |row| &row[columns.clone()])
    }

    pub(crate) fn scale(&self, picture: &[Pixel]) -> Vec<Pixel> {
        let mut portrait = vec![[0.0; 4]; PORTRAIT_SIZE * PORTRAIT_SIZE];
        let (portrait_rows, _) = portrait.as_chunks_mut::<PORTRAIT_SIZE>();
        for (position, row) in self.rows(picture).enumerate() {
            let row = self.scale_row(row);
            for (sums, mix) in portrait_rows.iter_mut().zip(&self.mixes) {
                let index = position.checked_sub(mix.first);
                if let Some(weight) = index.and_then(|index| mix.weights.get(index)) {
                    for (sum, pixel) in sums.iter_mut().zip(&row) {
                        add(sum, pixel, *weight);
                    }
                }
            }
        }
        portrait.into_iter().map(from_sum).collect()
    }

    fn scale_row(&self, row: &[Pixel]) -> Vec<[f32; 4]> {
        let row: Vec<[f32; 4]> = row.iter().map(to_summand).collect();
        self.mixes
            .iter()
            .map(|mix| {
                let mut sum = [0.0; 4];
                for (pixel, weight) in row[mix.first..].iter().zip(&mix.weights) {
                    add(&mut sum, pixel, *weight);
                }
                sum
            })
            .collect()
    }
}

fn mixes(size: usize, filter: Filter) -> Vec<Mix> {
    let scale = size as f64 / PORTRAIT_SIZE as f64;
    // A smaller portrait needs all pixels of the picture, not only the nearest.
    let stretch = scale.max(1.0);
    let radius = filter.radius() * stretch;
    (0..PORTRAIT_SIZE)
        .map(|output| {
            let center = (output as f64 + 0.5) * scale;
            let first = (center - radius).max(0.0) as usize;
            let last = ((center + radius).ceil() as usize).min(size);
            let weights: Vec<f64> = (first..last)
                .map(|pixel| filter.weight((pixel as f64 + 0.5 - center) / stretch))
                .collect();
            let sum: f64 = weights.iter().sum();
            Mix {
                first,
                weights: weights.iter().map(|weight| (weight / sum) as f32).collect(),
            }
        })
        .collect()
}

fn add(sum: &mut [f32; 4], pixel: &[f32; 4], weight: f32) {
    for (sum, channel) in sum.iter_mut().zip(pixel) {
        *sum += channel * weight;
    }
}

/// Colors count as much as they are visible. The black that is usually behind transparent
/// pixels would otherwise darken the edge around them.
fn to_summand([red, green, blue, alpha]: &Pixel) -> [f32; 4] {
    let alpha = f32::from(*alpha);
    let visible = |channel: &u8| f32::from(*channel) * alpha / 255.0;
    [visible(red), visible(green), visible(blue), alpha]
}

fn from_sum([red, green, blue, alpha]: [f32; 4]) -> Pixel {
    let color = |channel: f32| (channel * 255.0 / alpha).round() as u8;
    match alpha.round() as u8 {
        0 => [0; 4],
        rounded => [color(red), color(green), color(blue), rounded],
    }
}
