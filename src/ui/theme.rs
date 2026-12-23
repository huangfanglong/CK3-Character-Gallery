//! Colors, type sizes and shadows shared by the gallery and the dock.

use rune::tok::TextStyle;
use rune::{BackdropBlur, Color, Shadow, Spring};

pub const FONT: &[u8] = include_bytes!("../../assets/manrope.woff2");
pub const FAMILIES: (&str, &str) = (
    "Manrope ExtraLight, Segoe UI",
    "Cascadia Mono, Consolas, monospace",
);

/// Type sizes. Metadata stays compact, nothing is smaller than 10 points.
pub const MICRO: f32 = 10.0;
pub const CAPTION: f32 = 11.0;
pub const BODY: f32 = 12.0;
pub const CONTROL: f32 = 13.0;
pub const READING: f32 = 14.0;

pub fn rgb(hex: u32) -> Color {
    Color::srgb(hex)
}

pub fn rgba(hex: u32, alpha: f32) -> Color {
    Color::srgb(hex).alpha(alpha)
}

pub fn ink() -> Color {
    rgb(0x1c1d24)
}
pub fn canvas() -> Color {
    rgb(0xf1f1f5)
}
pub fn accent() -> Color {
    rgb(0x6c5ce7)
}
pub fn accent_soft() -> Color {
    rgb(0xeeebff)
}
pub fn sage() -> Color {
    rgb(0x3e7659)
}
pub fn line() -> Color {
    rgba(0x1c1d24, 0.09)
}
pub fn line_bright() -> Color {
    rgba(0x1c1d24, 0.16)
}
pub fn muted() -> Color {
    rgb(0x858692)
}
pub fn faint() -> Color {
    rgb(0x9a9ba6)
}
/// Selected text.
pub fn selected_text() -> Color {
    rgb(0xdcd6ff)
}
pub fn dark_button() -> Color {
    rgb(0x24242e)
}

/// A text style with letter spacing given in ems, as designers write it.
pub fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight)
}

pub fn spaced(size: f32, weight: f32, em: f32) -> TextStyle {
    TextStyle::new(size, weight).tracking(size * em)
}

/// How far DNA is indented by a tab.
pub const TAB: std::num::NonZeroU8 = std::num::NonZeroU8::new(8).unwrap();

pub fn mono(size: f32) -> TextStyle {
    TextStyle::new(size, 400.0).mono()
}

pub fn shadow(y: f32, blur: f32, color: Color) -> Shadow {
    Shadow {
        x: 0.0,
        y,
        blur,
        spread: 0.0,
        color,
        inset: false,
    }
}

/// A ring outside the border, drawn as a shadow so that it takes no room.
pub fn ring(width: f32, color: Color) -> Shadow {
    Shadow {
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: width,
        color,
        inset: false,
    }
}

pub fn inner_ring(width: f32, color: Color) -> Shadow {
    Shadow {
        inset: true,
        ..ring(width, color)
    }
}

pub fn frost(blur: f32, saturation: f32) -> BackdropBlur {
    BackdropBlur::new(blur).saturate(saturation)
}

pub const QUICK: Spring = Spring::new(0.24, 0.0);
pub const SETTLE: Spring = Spring::new(0.34, 0.0);
