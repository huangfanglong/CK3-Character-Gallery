//! Colors that spread like ink in water, for the light in the dock's buttons.

use rune::ShaderSpec;

/// Lengths are shares of the height of the button. All of this repeats after 12 seconds.
const WATER: &str = r#"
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
"#;

/// A shader that can use the functions above.
pub fn shader(light: &str) -> ShaderSpec {
    ShaderSpec::new(format!("{WATER}{light}"))
}
