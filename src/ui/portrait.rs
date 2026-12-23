//! A character's picture, or a silhouette while there is none.

use rune::native_surface::Matrix;
use rune::{El, ElementShader, MediaSource, Player, ShaderSpec, SurfaceFit, el};

use super::theme::rgb;
use crate::gallery::{Gallery, Picture, PictureSize};
use archive::Character;

/// Windows reads the colors of a small WebM video by the rules of old television (BT.601), but
/// version 3 and 4 of the gallery recorded theirs by those of HD (BT.709). This goes back to
/// what is stored in the file and reads it by the right rules.
const HD_COLORS: &str = r#"
@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let read = rune_sample_srgb(in.uv);
    let light = dot(read.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let blue = (read.b - light) / 1.772;
    let red = (read.r - light) / 1.402;
    let color = vec3<f32>(
        light + 1.5748 * red, light - 0.1873 * blue - 0.4681 * red, light + 1.8556 * blue);
    return rune_from_srgb(vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(read.a)), read.a));
}
"#;

/// The picture fills the element it is put in. `playing` starts a recorded loop, otherwise its
/// first picture stands still.
pub fn portrait(
    s: &Gallery,
    character: &Character,
    variant: usize,
    size: PictureSize,
    scale: f32,
    radius: f32,
    playing: bool,
) -> El {
    fitted(
        s,
        character,
        variant,
        size,
        scale,
        radius,
        playing,
        SurfaceFit::Fill,
    )
}

/// The whole picture, with empty space beside it where the shapes differ.
pub fn whole_portrait(
    s: &Gallery,
    character: &Character,
    variant: usize,
    scale: f32,
    playing: bool,
) -> El {
    fitted(
        s,
        character,
        variant,
        PictureSize::Large,
        scale,
        0.0,
        playing,
        SurfaceFit::Fit,
    )
}

#[allow(clippy::too_many_arguments)]
fn fitted(
    s: &Gallery,
    character: &Character,
    variant: usize,
    size: PictureSize,
    scale: f32,
    radius: f32,
    playing: bool,
    fit: SurfaceFit,
) -> El {
    let frame = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(radius);
    let label = format!("{} portrait", character.name);
    match s.picture(character, variant, size, scale) {
        Some(Picture::Still(image)) => frame
            .role("image")
            .label(label)
            .pixels_fit(image.pixels(), fit),
        Some(Picture::Loop(player)) => {
            /* A dialog in front stops every loop behind it. */
            if playing && s.dialog.is_none() {
                player.play();
            } else {
                player.pause();
            }
            let frame = frame.role("image").label(label).video(&player, fit);
            if has_wrong_colors(&player) {
                frame.shader(ElementShader::new(ShaderSpec::new(HD_COLORS)))
            } else {
                frame
            }
        }
        None => silhouette(size == PictureSize::Thumb, radius),
    }
}

fn has_wrong_colors(player: &Player) -> bool {
    let is_old = matches!(player.source(), MediaSource::File(path)
        if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("webm")));
    is_old
        && player
            .surface()
            .latest()
            .is_none_or(|picture| picture.color.matrix == Matrix::Bt601)
}

fn silhouette(small: bool, radius: f32) -> El {
    let part = |left: f32, top: f32, right: f32, bottom: f32| {
        el().pin_frac(Some(left), Some(top), Some(right), Some(bottom))
    };
    let round = 400.0;
    let (head, shoulders) = if small {
        (part(0.31, 0.19, 0.31, 0.43), part(0.09, 0.71, 0.09, -0.05))
    } else {
        (
            part(0.345, 0.24, 0.345, 0.475),
            part(0.14, 0.71, 0.14, -0.05),
        )
    };
    let halo = part(0.14, 0.13, 0.14, 0.30)
        .radius(round)
        .fill(rgb(0xd4d1dc));
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(radius)
        .clip_rounded(radius)
        .fill(rgb(0xe2e0e8))
        .role("image")
        .label("No portrait available")
        .children((!small).then_some(halo))
        .child(head.radius(round).fill(rgb(0xaaa5b4)))
        .child(
            shoulders
                .corners([round, round, 0.0, 0.0])
                .fill(rgb(0xaaa5b4)),
        )
}
