//! What a click on one of the dock's round buttons sets in motion: a bright drop of ink falls into
//! the button and spreads, and once the work is done, the dock lights up around it.

use std::sync::LazyLock;

use rune::{Color, El, ElementShader, ShaderSpec, Tx, el};

use super::icons::{SPINNER, icon};
use super::ink;
use super::moment::Moment;
use super::theme::rgba;

/// How long the drop is to be seen, and the light in the dock.
pub const DROP_SECONDS: f64 = 1.1;
pub const LIGHT_SECONDS: f64 = 1.3;

/// How far the light reaches beyond the bar of the dock, at the sides and below.
const REACH: (f32, f32) = (12.0, 40.0);

/// Stands for a time that has not come yet.
const LATER: f64 = 1e9;

/// Lengths are shares of the button's height. `rune_param(0)` is when the drop fell, and the next
/// two say where, measured from the upper left corner. `rune_param(3)` is 1 for the blue ink of the
/// button with the dark ring.
const DROP: &str = r#"
const WHITE = vec3<f32>(1.0);
const VIOLET = vec3<f32>(0.47, 0.22, 0.98);
const BLUE = vec3<f32>(0.02, 0.26, 0.85);

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let age = max(u_rune.time - rune_param(0u), 0.0);
    let half = 0.5 * u_rune.size / u_rune.size.y;
    let at = 2.0 * in.uv * half;
    let pixels = u_rune.size.y * u_rune.scale;
    let has_ring = rune_param(3u) == 1.0;
    let source = vec2<f32>(rune_param(1u), rune_param(2u));
    // The currents bend the way from the drop to here.
    let water = vec2<f32>(3.0, 1.0);
    let way = stirred(at - source + water, 5.0 * age) - stirred(water, 5.0 * age);
    let far = length(way) / (0.26 + 2.6 * sqrt(min(age / 0.7, 1.0)));

    // As in a real drop, most of the pigment is at the rim.
    let strength = smoothstep(0.0, 0.03, age) * (1.0 - smoothstep(0.3, 1.1, age));
    let from_rim = (far - 0.86) / 0.24;
    let pigment = 0.85 * strength * exp(-from_rim * from_rim);
    var core = 0.96 * strength * exp(-far * far / 0.3);
    if (has_ring) {
        // White would only make the ring gray.
        let glass = half - vec2<f32>(32.0, 22.0) / 180.0;
        core *= covered(outside(at - half, glass), pixels);
    }
    let alpha = 1.0 - (1.0 - pigment) * (1.0 - core);
    let dark = select(VIOLET, BLUE, has_ring);
    let color = (dark * pigment * (1.0 - core) + WHITE * core) / max(alpha, 0.001);
    let inside = covered(outside(at - half, half), pixels);
    return rune_from_srgb(vec4<f32>(color, alpha * inside));
}
"#;

/// `rune_param(0)` is when the drop fell, `rune_param(1)` when the work was done. The next four are
/// the middle of the button and half of its size, in points. `rune_param(6)` is 1 for blue ink.
/// `rune_param(7)` and `rune_param(8)` say how far this reaches beyond the bar.
const AROUND: &str = r#"
const SKY = vec3<f32>(0.36, 0.66, 1.0);
const LILAC = vec3<f32>(0.66, 0.60, 1.0);
const ROSE = vec3<f32>(1.0, 0.60, 0.82);
const SAND = vec3<f32>(1.0, 0.80, 0.58);
const BEAT = vec3<f32>(0.36, 0.45, 1.0);
const VIOLET = vec3<f32>(0.42, 0.36, 1.0);
const BLUE = vec3<f32>(0.1, 0.5, 1.0);

// Lays a color over others. They are multiplied with their opacity.
fn over(others: vec4<f32>, color: vec3<f32>, opacity: f32) -> vec4<f32> {
    return others * (1.0 - opacity) + vec4<f32>(color, 1.0) * opacity;
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let at = in.uv * u_rune.size;
    let from_button = at - vec2<f32>(rune_param(2u), rune_param(3u));
    let clicked = u_rune.time - rune_param(0u);
    let done = u_rune.time - rune_param(1u);

    // Color spreads from the button through the whole bar and gets thinner. Below the bar and at
    // its sides, only a glow of it is left.
    let water = vec2<f32>(5.0, 2.0);
    let age = max(done, 0.0);
    let start = from_button / 46.0 * vec2<f32>(0.6, 1.0) + water;
    let way = stirred(start, 7.0 * age) - stirred(water, 7.0 * age);
    let life = min(age / 1.3, 1.0);
    let far = length(way) / (0.9 + 7.6 * sqrt(life));
    let reach = vec2<f32>(rune_param(7u), rune_param(8u));
    let bar = vec2<f32>(u_rune.size.x - 2.0 * reach.x, u_rune.size.y - reach.y);
    // The bar has round corners only at the bottom.
    let half = vec2<f32>(0.5 * bar.x, bar.y);
    let corner = abs(vec2<f32>(at.x - 0.5 * u_rune.size.x, at.y)) - half + 16.0;
    let beyond = length(max(corner, vec2<f32>(0.0))) - 16.0;
    let from_end = min(vec2<f32>(at.x, u_rune.size.y - at.y), u_rune.size - at) / reach;
    let shine = smoothstep(0.0, 0.07, age) * (1.0 - smoothstep(0.4, 1.0, life))
        * exp(-1.3 * far * far - max(beyond, 0.0) / 15.0)
        * smoothstep(0.0, 1.0, from_end.x) * smoothstep(0.0, 1.0, from_end.y);
    var color = mix(SKY, LILAC, smoothstep(0.0, 0.45, far));
    color = mix(color, ROSE, smoothstep(0.4, 0.85, far));
    color = mix(color, SAND, smoothstep(0.8, 1.3, far));
    var light = over(vec4<f32>(0.0), color, shine);

    // The button glows in the beat of its work, and brightly when the drop falls.
    let beside = max(outside(from_button, vec2<f32>(rune_param(4u), rune_param(5u))), 0.0);
    let works = smoothstep(0.0, 0.2, clicked) * (1.0 - smoothstep(0.0, 0.2, done));
    let beat = 0.75 * (0.6 + 0.4 * sin(9.0 * u_rune.time));
    light = over(light, BEAT, works * beat * exp(-beside / 6.0));
    let flash = smoothstep(0.0, 0.05, clicked) * (1.0 - smoothstep(0.2, 0.9, clicked));
    let glow = select(VIOLET, BLUE, rune_param(6u) == 1.0);
    light = over(light, glow, 0.85 * flash * exp(-beside / 7.0));
    return rune_from_srgb(vec4<f32>(light.rgb / max(light.a, 0.001), light.a));
}
"#;

/// Turns what the element shows.
const TURNING: &str = r#"
@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let turn = 8.0 * u_rune.time;
    let at = in.uv - 0.5;
    let before = vec2<f32>(
        cos(turn) * at.x + sin(turn) * at.y, cos(turn) * at.y - sin(turn) * at.x);
    return rune_sample(before + 0.5);
}
"#;

static FALLEN: LazyLock<ShaderSpec> = LazyLock::new(|| ink::shader(DROP));
static LIT: LazyLock<ShaderSpec> = LazyLock::new(|| ink::shader(AROUND));
static TURNED: LazyLock<ShaderSpec> = LazyLock::new(|| ShaderSpec::new(TURNING));

/// A click as it is to be seen.
#[derive(Clone, Copy, Default)]
pub struct Splash {
    /// Where the drop fell, in points from the upper left corner of the button.
    pub at: [f32; 2],
    /// The drop, unless there was no click.
    pub drop: Option<Moment>,
    /// The light, once the work is done.
    pub light: Option<Moment>,
    /// The button in blue has ink of the same color. The others have violet ink.
    pub is_blue: bool,
}

impl Splash {
    fn blue(self) -> f32 {
        f32::from(u8::from(self.is_blue))
    }

    /// The ink in a button of this height, below its words.
    pub fn ink(self, height: f32) -> Option<El> {
        let drop = self.drop?;
        let shader = ElementShader::new(&*FALLEN)
            .uniform_f32(drop.started as f32)
            .uniform_vec2(self.at.map(|at| at / height))
            .uniform_f32(self.blue())
            .with_clock();
        Some(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(height / 2.0)
                .shader(shader)
                .inert(),
        )
    }

    /// The light behind everything in a bar of this size, which is at the top edge of the game.
    /// The button is measured from the bar's upper left corner.
    pub fn around(self, (width, height): (f32, f32), [x, y, w, h]: [f32; 4]) -> El {
        let time = |moment: Option<Moment>| moment.map_or(LATER, |m| m.started) as f32;
        let shader = ElementShader::new(&*LIT)
            .uniform_f32(time(self.drop))
            .uniform_f32(time(self.light))
            .uniform_vec4([x + w / 2.0 + REACH.0, y + h / 2.0, w / 2.0, h / 2.0])
            .uniform_f32(self.blue())
            .uniform_vec2([REACH.0, REACH.1])
            .with_clock();
        el().absolute(-REACH.0, 0.0)
            .size(width + 2.0 * REACH.0, height + REACH.1)
            .shader(shader)
            .inert()
    }
}

/// What holding a button of this height adds: its glass gets deeper.
pub fn pressed(height: f32) -> El {
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(height / 2.0)
        .group_press()
        .press(rgba(0x1c4dff, 0.36))
}

/// Something that turns while the user waits.
pub fn spinner(size: f32, color: Color) -> El {
    icon(&SPINNER, size, color).shader(ElementShader::new(&*TURNED).with_clock())
}

/// Makes the first click splash without a delay.
pub fn prepare(tx: &mut Tx) {
    tx.prewarm_shaders([FALLEN.clone(), LIT.clone(), TURNED.clone()]);
}
