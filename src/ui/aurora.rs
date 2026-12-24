//! The light in the buttons that read and change the game: a pill of glass with moving colors,
//! after the button study "Aurora" by Merge.

use std::f32::consts::PI;
use std::sync::LazyLock;

use rune::{Color, El, ElementShader, ShaderSpec, el};

use super::ink;
use super::theme::rgb;

/// The glass from left to right. The shader has the same colors, this is for the moment before it
/// is ready.
const COLORS: [(f32, u32); 4] = [
    (0.0, 0x0a73fd),
    (0.48, 0x72bcff),
    (0.76, 0xb2c7fe),
    (1.0, 0xffddb7),
];

/// Lengths are shares of the pill's height, which is 136 in the design. `rune_param(1)` is 0 for
/// the still design and 1 for the moving one. Then the colors behave like ink in water: currents
/// bend them, and drops of them well up, spread and fade. The light at the lower rim does the same.
/// All of that repeats after 12 seconds. `rune_param(0)` sets one button ahead of another.
const LIGHT: &str = r#"
const BLUE = vec3<f32>(0.039, 0.451, 0.992);
const SKY = vec3<f32>(0.447, 0.737, 1.0);
const LILAC = vec3<f32>(0.698, 0.780, 0.996);
const SAND = vec3<f32>(1.0, 0.867, 0.718);
const WHITE = vec3<f32>(1.0);

fn glass(x: f32) -> vec3<f32> {
    let left = mix(BLUE, SKY, clamp(x / 0.48, 0.0, 1.0));
    let right = mix(left, LILAC, clamp((x - 0.48) / 0.28, 0.0, 1.0));
    return mix(right, SAND, clamp((x - 0.76) / 0.24, 0.0, 1.0));
}

// How much of a shadow that falls inwards from the rim arrives here.
fn inner_shadow(at: vec2<f32>, width: f32, down: f32, blur: f32) -> f32 {
    let beside = max(abs(at.x - width * 0.5) - (width - 1.0) * 0.5, 0.0);
    let outside = (length(vec2<f32>(beside, at.y - down - 0.5)) - 0.5) / (blur * 0.5);
    return 1.0 / (1.0 + exp(-1.5976 * outside - 0.0706 * outside * outside * outside));
}

// The color of the ink, as its place in the glass. Mixing places instead of colors keeps out the
// gray between blue and sand.
fn ink(at: vec2<f32>, width: f32, time: f32) -> f32 {
    let place = stirred(at, time);
    let bluer = vec3<f32>(-0.8, -0.6, -0.8);
    let warmer = vec3<f32>(0.7, 0.6, 0.7);
    let added = drops(place, width, time, bluer, warmer);
    // The darkest blue would make the words on it hard to read.
    return max(0.2 + 0.6 * place.x / width + added, 0.05);
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let time = u_rune.time + rune_param(0u);
    let width = u_rune.size.x / u_rune.size.y;
    let at = vec2<f32>(in.uv.x * width, in.uv.y);

    var color = vec3<f32>(0.0);
    var light = 0.0;
    if (rune_param(1u) == 0.0) {
        color = glass(in.uv.x);
        let along = (in.uv.x - 0.5) / 0.255;
        let down = (at.y - 116.0 / 136.0) / (12.0 / 136.0);
        light = 0.4 * exp(-along * along * along * along - 0.5 * down * down);
    } else {
        for (var i = 0; i < 8; i += 1) {
            color += glass(ink(at + nearby(i), width, time)) / 8.0;
        }
        let beside = stirred(at, time).x;
        for (var i = 0; i < 3; i += 1) {
            let age = time / 3.0 + f32(i) / 3.0;
            let number = f32(i) + 3.0 * (floor(age) % 4.0);
            let middle = width * (0.18 + 0.64 * fract(0.618 * number + 0.3));
            let distance = vec2<f32>((beside - middle) * 0.45, at.y - 0.9);
            light += 0.38 * drop(distance, fract(age), 0.08, 0.2);
        }
    }
    color = mix(color, WHITE, 0.9 * inner_shadow(at, width, 4.0 / 136.0, 30.0 / 136.0));
    color = mix(color, WHITE, 0.35 * inner_shadow(at, width, 8.0 / 136.0, 60.0 / 136.0));
    color += WHITE * light;

    return rune_from_srgb(vec4<f32>(color, rune_sample(in.uv).a));
}
"#;

static AURORA: LazyLock<ShaderSpec> = LazyLock::new(|| ink::shader(LIGHT));

fn whole_pill(height: f32) -> El {
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(height / 2.0)
        .inert()
}

/// Fills a pill of this height. Without movement, it looks like the design.
pub fn light(height: f32, ahead: f32, moves: bool) -> El {
    let shader = ElementShader::new(&*AURORA);
    let shader = if moves {
        shader.uniform_f32(ahead).uniform_f32(1.0).with_clock()
    } else {
        shader
    };
    whole_pill(height)
        .linear_gradient(PI / 2.0, COLORS.map(|(at, color)| (at, rgb(color))))
        .shader(shader)
}

/// What the pointer adds: the pill glows more from below.
pub fn more_light(height: f32) -> El {
    let white = [(0.2, Color::WHITE.alpha(0.0)), (1.0, Color::WHITE)];
    whole_pill(height)
        .linear_gradient(PI, white)
        .group_opacity(0.0, 0.55)
}
