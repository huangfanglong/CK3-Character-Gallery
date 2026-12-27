//! Colors that spread like ink in water, for the light in the dock's buttons.

use rune::{ElementShader, ShaderSpec};

/// Lengths are shares of the height of the button. All of this repeats after 12 seconds.
const WATER: &str = r#"
// The time for the colors. They can be ahead by `rune_param(first)`. From the time in the next one
// on, and for as long as the third one says, they move four times as fast.
fn flowing(first: u32) -> f32 {
    let hurried = clamp(u_rune.time - rune_param(first + 1u), 0.0, rune_param(first + 2u));
    return u_rune.time + rune_param(first) + 3.0 * hurried;
}

// Where the currents carried what is here now.
fn stirred(at: vec2<f32>, time: f32) -> vec2<f32> {
    let turn = 6.28318 * time / 12.0;
    var place = at;
    for (var i = 1.0; i < 4.0; i += 1.0) {
        place.x += 0.3 / (i * i) * sin(1.6 * i * place.y + turn * 3.0 + i * 1.7);
        place.y += 0.2 / (i * i) * sin(1.3 * i * place.x - turn * 4.0 + i * 2.9);
    }
    return place;
}

// What is left of a drop at this distance from its middle. During its life from 0 to 1, it
// spreads as ink does: evenly in area, and thinner the wider it gets.
fn drop(distance: vec2<f32>, life: f32, first: f32, last: f32) -> f32 {
    let area = mix(first * first, last * last, life);
    let strength = smoothstep(0.0, 0.25, life) * (1.0 - smoothstep(0.35, 1.0, life));
    return strength * exp(-dot(distance, distance) / area);
}

// What six drops add up to here, which take turns with these strengths. Each one lives for 3
// seconds and then comes back somewhere else in the button. The strengths are not an array, because
// Windows refuses a shader that passes one to a function.
fn drops(place: vec2<f32>, width: f32, time: f32, first: vec3<f32>, second: vec3<f32>) -> f32 {
    var sum = 0.0;
    for (var i = 0; i < 6; i += 1) {
        let age = time / 3.0 + f32(i) / 6.0;
        let number = f32(i) + 6.0 * (floor(age) % 4.0);
        let middle = vec2<f32>(width, 1.0) * fract(vec2<f32>(0.7549, 0.5698) * number + 0.5);
        let strength = select(first[i / 2], second[i / 2], i % 2 == 1);
        sum += strength * drop(place - middle, fract(age), 0.25, 0.75);
    }
    return sum;
}

// The way to one of eight places nearby, by its number. The mean of their colors has no sharp
// borders.
fn nearby(number: i32) -> vec2<f32> {
    let angle = 2.4 * f32(number);
    return 0.22 * sqrt((f32(number) + 0.5) / 8.0) * vec2<f32>(cos(angle), sin(angle));
}

// How far this is outside of a pill around the middle, or inside if it is negative.
fn outside(at: vec2<f32>, half: vec2<f32>) -> f32 {
    return length(vec2<f32>(max(abs(at.x) - half.x + half.y, 0.0), at.y)) - half.y;
}

// How much of this pixel a shape covers whose edge is this far away.
fn covered(outside: f32, pixels: f32) -> f32 {
    return clamp(0.5 - outside * pixels, 0.0, 1.0);
}
"#;

/// How far the colors of a button have moved on. Two buttons with the same colors never look the
/// same if one of them is ahead.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flow {
    /// In seconds.
    pub ahead: f32,
    /// Since when ([`rune::Tx::t`]) and for how many seconds they hurry.
    pub hurry: (f32, f32),
}

impl Flow {
    /// The colors as they are when the hurry is over.
    pub fn afterwards(self) -> Flow {
        Flow {
            ahead: (self.ahead + 3.0 * self.hurry.1) % 12.0,
            hurry: (0.0, 0.0),
        }
    }

    pub fn pass_to(self, shader: ElementShader) -> ElementShader {
        shader
            .uniform_f32(self.ahead)
            .uniform_f32(self.hurry.0)
            .uniform_f32(self.hurry.1)
    }
}

/// A shader that can use the functions above.
pub fn shader(light: &str) -> ShaderSpec {
    ShaderSpec::new(format!("{WATER}{light}"))
}
