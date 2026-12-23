//! The colors a character's name and title have in the gallery.

use archive::Character;
use rune::TextEdit;

use super::{Dialog, Gallery};

pub const PRESETS: [(&str, [u8; 3]); 8] = [
    ("Ivory", [0xeb, 0xe7, 0xdc]),
    ("Copper", [0xdf, 0x96, 0x6d]),
    ("Gold", [0xd6, 0xb7, 0x6b]),
    ("Sage", [0xa9, 0xc1, 0x8e]),
    ("Sea glass", [0x7a, 0xc7, 0xb4]),
    ("Sky", [0x8f, 0xb8, 0xc9]),
    ("Rose", [0xd9, 0x9a, 0xa5]),
    ("Violet", [0xc3, 0xa6, 0xe8]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorField {
    Name,
    Title,
    Glow,
}

impl ColorField {
    pub const ALL: [ColorField; 3] = [ColorField::Name, ColorField::Title, ColorField::Glow];

    pub fn label(self) -> &'static str {
        match self {
            ColorField::Name => "Name color",
            ColorField::Title => "Title color",
            ColorField::Glow => "Title glow",
        }
    }

    pub fn none_label(self) -> &'static str {
        if self == ColorField::Glow {
            "No glow"
        } else {
            "Default"
        }
    }

    /// Where the color picker starts while no color is chosen.
    fn start(self) -> [u8; 3] {
        match self {
            ColorField::Name => [0xeb, 0xe7, 0xdc],
            ColorField::Title => [0xc8, 0xce, 0xc5],
            ColorField::Glow => [0xdf, 0x96, 0x6d],
        }
    }
}

pub struct Appearance {
    pub character: String,
    colors: [Option<[u8; 3]>; 3],
    /// The field whose own color is being mixed, with hue, saturation and brightness from 0 to 1.
    pub mixing: Option<(ColorField, [f32; 3])>,
    pub hex: TextEdit,
}

impl Appearance {
    fn new(character: &Character) -> Appearance {
        Appearance {
            character: character.id.clone(),
            colors: [
                character.name_color,
                character.title_color,
                character.title_glow_color,
            ],
            mixing: None,
            hex: TextEdit::default(),
        }
    }

    pub fn color(&self, field: ColorField) -> Option<[u8; 3]> {
        self.colors[field as usize]
    }

    pub fn is_custom(&self, field: ColorField) -> bool {
        self.color(field)
            .is_some_and(|color| PRESETS.iter().all(|(_, preset)| *preset != color))
    }

    pub fn set(&mut self, field: ColorField, color: Option<[u8; 3]>) {
        self.colors[field as usize] = color;
        if self.mixing.is_some_and(|(mixed, _)| mixed == field) {
            match color {
                Some(color) => self.start_mixing(field, color),
                None => self.mixing = None,
            }
        }
    }

    pub fn reset(&mut self) {
        self.colors = [None; 3];
        self.mixing = None;
    }

    pub fn toggle_mixing(&mut self, field: ColorField) {
        if self.mixing.is_some_and(|(mixed, _)| mixed == field) {
            self.mixing = None;
        } else {
            self.start_mixing(field, self.color(field).unwrap_or(field.start()));
        }
    }

    fn start_mixing(&mut self, field: ColorField, color: [u8; 3]) {
        self.mixing = Some((field, to_hsv(color)));
        self.hex.replace_text(to_hex(color));
    }

    pub fn mix(&mut self, change: impl FnOnce(&mut [f32; 3])) {
        let Some((field, hsv)) = &mut self.mixing else {
            return;
        };
        change(hsv);
        let color = from_hsv(*hsv);
        self.colors[*field as usize] = Some(color);
        self.hex.replace_text(to_hex(color));
    }

    pub fn typed_hex(&mut self) {
        let typed = archive::parse_color(&format!("#{}", self.hex.text.trim_start_matches('#')));
        if let (Some(color), Some((field, hsv))) = (typed, &mut self.mixing) {
            *hsv = to_hsv(color);
            self.colors[*field as usize] = Some(color);
        }
    }
}

impl Gallery {
    pub fn customize_appearance(&mut self) {
        self.popup = None;
        if let Some(character) = self.selected_character() {
            self.dialog = Some(Dialog::Appearance(Appearance::new(character)));
        }
    }
}

pub fn to_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn to_hsv(color: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = color.map(|channel| f32::from(channel) / 255.0);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let range = high - low;
    let hue = if range == 0.0 {
        0.0
    } else if high == r {
        ((g - b) / range).rem_euclid(6.0) / 6.0
    } else if high == g {
        ((b - r) / range + 2.0) / 6.0
    } else {
        ((r - g) / range + 4.0) / 6.0
    };
    [hue, if high == 0.0 { 0.0 } else { range / high }, high]
}

pub fn from_hsv([hue, saturation, value]: [f32; 3]) -> [u8; 3] {
    let channel = |offset: f32| {
        let k = (offset + hue * 6.0).rem_euclid(6.0);
        let level = value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0);
        (level * 255.0).round() as u8
    };
    [channel(5.0), channel(3.0), channel(1.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_starts_at_exactly_the_chosen_color() {
        for (_, color) in PRESETS {
            assert_eq!(from_hsv(to_hsv(color)), color);
        }
        assert_eq!(from_hsv(to_hsv([0, 0, 0])), [0, 0, 0]);
        assert_eq!(to_hex([0x0a, 0xff, 0x10]), "#0aff10");
    }
}
