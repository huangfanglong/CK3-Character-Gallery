//! The light in the button that adds what was copied: a glowing pill in a dark ring, after the
//! button study "Halo" by Merge.

use std::f32::consts::PI;
use std::sync::LazyLock;

use rune::{El, ElementShader, ShaderSpec, el};

use super::ink;
use super::theme::{rgb, rgba, shadow};

/// The pill from top to bottom. The shader has the same colors, this is for the moment before it is
/// ready.
const COLORS: [(f32, u32); 3] = [(0.0, 0x9ad0ff), (0.55, 0x4aa3ff), (1.0, 0x8fe3d9)];
const RING: u32 = 0x20242e;

/// How far the glow reaches beyond the ring, as a share of the height.
const REACH: f32 = 0.3;

/// Lengths are those of the design, in which the ring is 180 high and the pill 136. `rune_param(0)`
/// is `REACH`. `rune_param(1)` is 0 for a still button and 1 for a moving one. Then the colors of
/// the pill behave like ink in water, and the glow around it breathes. All of that repeats after
/// 12 seconds.
const LIGHT: &str = r#"
const SKY = vec3<f32>(0.604, 0.816, 1.0);
const BLUE = vec3<f32>(0.290, 0.639, 1.0);
const MINT = vec3<f32>(0.561, 0.890, 0.851);
const RING = vec3<f32>(0.125, 0.141, 0.180);
const GLOW = vec3<f32>(0.231, 0.608, 1.0);
const INNER_GLOW = vec3<f32>(0.722, 1.0, 0.941);
const WHITE = vec3<f32>(1.0);

fn colors(place: f32) -> vec3<f32> {
    let upper = mix(SKY, BLUE, clamp(place / 0.55, 0.0, 1.0));
    return mix(upper, MINT, clamp((place - 0.55) / 0.45, 0.0, 1.0));
}

// How far this is outside of a pill around the middle, or inside if it is negative.
fn outside(at: vec2<f32>, half: vec2<f32>) -> f32 {
    return length(vec2<f32>(max(abs(at.x) - half.x + half.y, 0.0), at.y)) - half.y;
}

// What is left of a blurred shape this far outside of its edge.
fn blurred(outside: f32, blur: f32) -> f32 {
    let x = outside / (blur * 0.5);
    return 1.0 / (1.0 + exp(1.5976 * x + 0.0706 * x * x * x));
}

// How much of this pixel a shape covers whose edge is this far away.
fn covered(outside: f32, pixels: f32) -> f32 {
    return clamp(0.5 - outside * pixels, 0.0, 1.0);
}

// The color of the ink, as its place between the top and the bottom of the still pill.
fn ink(at: vec2<f32>, width: f32, time: f32) -> f32 {
    let place = stirred(at, time);
    let to_sky = vec3<f32>(-0.6, -0.45, -0.6);
    let to_mint = vec3<f32>(0.5);
    let added = drops(place, width, time, to_sky, to_mint);
    return 0.3 + 0.5 * place.y + added;
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let unit = u_rune.size.y / (180.0 * (1.0 + 2.0 * rune_param(0u)));
    let at = (in.uv - 0.5) * u_rune.size / unit;
    let ring = vec2<f32>(u_rune.size.x * 0.5 / unit - 180.0 * rune_param(0u), 90.0);
    let pill = ring - vec2<f32>(32.0, 22.0);
    // Pixels in a length of 1. No line is thinner than one of them.
    let pixels = unit * u_rune.scale;
    let edge = max(3.0, 1.0 / pixels);
    let line = max(1.0, 1.0 / pixels);

    let from_corner = (at + pill) / (2.0 * pill.y);
    var color = colors(from_corner.y);
    var strength = 0.65;
    var reach = 48.0;
    if (rune_param(1u) == 1.0) {
        // Away from the rim, they stay closer to the blue, where white words are easiest to read.
        let calm = 0.45 * smoothstep(0.0, 26.0, -outside(at, pill));
        color = vec3<f32>(0.0);
        for (var i = 0; i < 8; i += 1) {
            let place = ink(from_corner + nearby(i), pill.x / pill.y, u_rune.time);
            color += colors(mix(place, 0.55, calm)) / 8.0;
        }
        let breath = sin(6.28318 * u_rune.time / 4.0);
        strength = 0.78 + 0.22 * breath;
        reach += 16.0 * breath;
    }
    let below_edge = covered(outside(at - vec2<f32>(0.0, edge), pill), pixels);
    color = mix(color, WHITE, 0.55 * (1.0 - below_edge));
    let above_glow = blurred(outside(at + vec2<f32>(0.0, 12.0), pill), 28.0);
    color = mix(color, INNER_GLOW, 0.6 * (1.0 - above_glow));

    let glow = strength * blurred(outside(at, pill), reach);
    let within_line = covered(outside(at, ring) + line, pixels);
    let ring_color = mix(mix(RING, WHITE, 0.08 * (1.0 - within_line)), GLOW, glow);
    let on_ring = covered(outside(at, ring), pixels);
    let alpha = on_ring + glow * (1.0 - on_ring);
    let around = (ring_color * on_ring + GLOW * glow * (1.0 - on_ring)) / max(alpha, 0.001);

    let on_pill = covered(outside(at, pill), pixels);
    return rune_from_srgb(vec4<f32>(mix(around, color, on_pill), mix(alpha, 1.0, on_pill)));
}
"#;

static HALO: LazyLock<ShaderSpec> = LazyLock::new(|| ink::shader(LIGHT));

/// Leaves this much space at both sides, and this much above and below.
fn within(sides: f32, ends: f32) -> El {
    el().pin(Some(sides), Some(ends), Some(sides), Some(ends))
}

/// Fills a button of this height and the space around it. Without movement, it looks like the
/// design.
pub fn light(height: f32, moves: bool) -> El {
    let shader = ElementShader::new(&*HALO).uniform_f32(REACH);
    let shader = if moves {
        shader.uniform_f32(1.0).with_clock()
    } else {
        shader
    };
    let (unit, reach) = (height / 180.0, height * REACH);
    let pill = within(32.0 * unit, 22.0 * unit)
        .radius(68.0 * unit)
        .linear_gradient(PI, COLORS.map(|(at, color)| (at, rgb(color))));
    let ring = within(reach, reach)
        .radius(height / 2.0)
        .fill(rgb(RING))
        .child(pill);
    within(-reach, -reach).shader(shader).child(ring).inert()
}

/// What the pointer adds: the halo flares up.
pub fn more_light(height: f32) -> El {
    within(0.0, 0.0)
        .radius(height / 2.0)
        .box_shadow(shadow(0.0, height * 0.45, rgba(0x3b9bff, 0.9)))
        .group_opacity(0.0, 1.0)
        .inert()
}
