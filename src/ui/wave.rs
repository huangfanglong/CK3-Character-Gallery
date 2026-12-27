//! The wave that runs through a character's sheet when its DNA was copied. It starts at the bottom,
//! bends and blurs the sheet like a lens, and carries colors along, which stay at the edges for a
//! moment.
//!
//! This is the vertical wave of distortion-waves 0.1.0 by Jakub Antalik, which version 4 used, with
//! the settings from there. Its license is in `assets/DISTORTION-WAVES-LICENSE.txt`.

use std::sync::LazyLock;
use std::time::Duration;

use rune::{El, ElementShader, ShaderSpec, Tx, col};

/// How long all of it takes.
const SECONDS: f64 = 3.24;

/// A wave that was started.
#[derive(Clone, Copy)]
pub struct Wave {
    /// The time of [`Tx::t`], the clock of shaders. It stands still while nothing moves in the
    /// window, so it is behind the other one.
    pub started: f64,
    /// The time of [`Tx::clock`].
    ends: f64,
}

impl Wave {
    pub fn start(tx: &mut Tx) -> Wave {
        tx.wake_after(Duration::from_secs_f64(SECONDS + 0.05));
        Wave {
            started: tx.t(),
            ends: tx.clock() + SECONDS,
        }
    }

    pub fn is_over(self, now: f64) -> bool {
        now >= self.ends
    }
}

/// Where the wave is. `rune_param(0)` is when it started. Lengths are those of the original, in
/// which the area is about as large as a phone.
const FRONT: &str = r#"
const PI: f32 = 3.14159265;

struct Wave {
    time: f32,
    // Without the moment at the beginning, in which the sheet is pulled towards the source.
    running: f32,
    gathered: f32,
    progress: f32,
    moved: f32,
    fading: f32,
    energy: f32,
    // The size of a length of 1 on the screen, the area of the sheet, and its round corners.
    unit: f32,
    area: vec2<f32>,
    corner: f32,
    at: vec2<f32>,
    from_source: vec2<f32>,
    source: f32,
    farthest: f32,
    radius: f32,
    // How far this is from the front of the wave, which bends. Outside of it is positive.
    front: f32,
    steep: f32,
    outward: vec2<f32>,
}

fn hill(x: f32) -> f32 {
    return exp(-x * x);
}

// Where the curve a * t + b * t^2 + c * t^3 reaches x.
fn time_on_curve(x: f32, a: f32, b: f32, c: f32) -> f32 {
    var t = x;
    for (var i = 0; i < 5; i += 1) {
        t -= (t * (a + t * (b + t * c)) - x) / (a + t * (2.0 * b + 3.0 * c * t));
    }
    return clamp(t, 0.0, 1.0);
}

// cubic-bezier(0.22, 1, 0.36, 1)
fn rushing(x: f32) -> f32 {
    let left = 1.0 - time_on_curve(clamp(x, 0.0, 1.0), 0.66, -0.24, 0.58);
    return 1.0 - left * left * left;
}

// cubic-bezier(0.42, 0, 0.58, 1)
fn gentle(x: f32) -> f32 {
    return smoothstep(0.0, 1.0, time_on_curve(clamp(x, 0.0, 1.0), 1.26, -0.78, 0.52));
}

fn wave_at(uv: vec2<f32>) -> Wave {
    var wave: Wave;
    wave.time = u_rune.time - rune_param(0u);
    wave.running = wave.time - 0.12;
    wave.gathered = smoothstep(0.0, 0.12, wave.time);
    wave.progress = clamp(wave.running / 1.55, 0.0, 1.0);
    wave.moved = rushing(wave.progress);
    wave.fading = 1.0 - smoothstep(0.2, 0.55, wave.progress);
    wave.energy = smoothstep(0.0, 0.05, wave.progress) * wave.fading;
    wave.unit = clamp(sqrt(u_rune.size.x * u_rune.size.y / (393.0 * 852.0)), 0.6, 2.2);
    wave.area = u_rune.size / wave.unit;
    wave.corner = 24.0 / wave.unit;
    wave.at = uv * wave.area;
    wave.from_source = wave.at - vec2<f32>(wave.area.x * 0.5, wave.area.y);
    wave.source = 29.0 / wave.unit;
    wave.farthest = length(vec2<f32>(wave.area.x * 0.7, wave.area.y));
    wave.radius = mix(wave.source, wave.farthest + 214.8, wave.moved);
    if (wave.running < 0.0) {
        wave.radius = wave.source + 36.0 * (1.0 - wave.gathered);
    }

    let squash = 1.0 + 0.4 * smoothstep(0.0, 0.5, wave.moved);
    let wide = wave.from_source.x * squash;
    let far = max(length(vec2<f32>(wide, wave.from_source.y)), 0.001);
    let slope = vec2<f32>(wide * squash, wave.from_source.y) / far;
    let bend = 0.62 * sin(wide * 0.0058 + wave.time * 1.1)
        + 0.38 * sin(wide * 0.01218 - wave.time * 1.5 + 1.7);
    wave.steep = max(length(slope), 0.001);
    wave.outward = slope / wave.steep;
    wave.front = (far - wave.radius) / wave.steep + 22.0 * smoothstep(0.0, 0.3, wave.moved) * bend;
    return wave;
}

// The sheet at this place, or at the closest one that it has.
fn sheet(at: vec2<f32>, wave: Wave) -> vec4<f32> {
    let half = wave.area * 0.5 - vec2<f32>(1.0);
    let straight = half - vec2<f32>(wave.corner);
    let from_middle = clamp(at - wave.area * 0.5, -half, half);
    let beyond = max(abs(from_middle) - straight, vec2<f32>(0.0));
    let round = min(wave.corner / max(length(beyond), 0.001), 1.0);
    let place = sign(from_middle) * (min(abs(from_middle), straight) + beyond * round);
    return rune_sample_srgb(place / wave.area + 0.5);
}
"#;

/// Blurs the sheet around the front, in the direction of `rune_param(1)` and `rune_param(2)`.
const BLUR: &str = r#"
@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let wave = wave_at(in.uv);
    let blur = wave.energy * 18.0 * hill(wave.front / select(240.0, 90.0, wave.front > 0.0));
    if (wave.time <= 0.0 || blur < 0.25) {
        return rune_sample(in.uv);
    }
    let direction = vec2<f32>(rune_param(1u), rune_param(2u));
    var sum = vec4<f32>(0.0);
    var weight = 0.0;
    for (var i = -16; i <= 16; i += 1) {
        let away = f32(i) / 16.0 * 2.5;
        let share = exp(-0.5 * away * away);
        let seen = sheet(wave.at + direction * blur * away, wave);
        sum += vec4<f32>(seen.rgb * seen.a, seen.a) * share;
        weight += share;
    }
    return rune_from_srgb(vec4<f32>(sum.rgb / max(sum.a, 0.001), sum.a / weight));
}
"#;

/// Bends the blurred sheet like a lens and adds the colors.
const LIGHT: &str = r#"
// The colors of the wave in OKLab, in the order in which they flow.
fn palette(x: f32) -> vec3<f32> {
    let colors = array<vec3<f32>, 7>(
        vec3<f32>(0.8597, 0.0043, 0.1727), vec3<f32>(0.7967, -0.0461, -0.0999),
        vec3<f32>(0.5886, 0.1866, -0.1896), vec3<f32>(0.6875, 0.1765, -0.0154),
        vec3<f32>(0.8215, 0.0669, 0.0947), vec3<f32>(0.7398, 0.0231, -0.1346),
        vec3<f32>(0.8365, -0.0750, -0.0515));
    let place = fract(x) * 7.0;
    let first = min(i32(place), 6);
    return mix(colors[first], colors[(first + 1) % 7], smoothstep(0.0, 1.0, fract(place)));
}

fn to_srgb(lab: vec3<f32>) -> vec3<f32> {
    let l = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    let m = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    let s = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    let cubes = vec3<f32>(l * l * l, m * m * m, s * s * s);
    return rune_linear_to_srgb(vec3<f32>(
        dot(cubes, vec3<f32>(4.0767416621, -3.3077115913, 0.2309699292)),
        dot(cubes, vec3<f32>(-1.2684380046, 2.6097574011, -0.3413193965)),
        dot(cubes, vec3<f32>(-0.0041960863, -0.7034186147, 1.7076147010))));
}

fn noise(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

// How far this is outside of the sheet's edge, measured from its middle.
fn outside(at: vec2<f32>, half: vec2<f32>, corner: f32) -> f32 {
    let q = abs(at) - (half - vec2<f32>(corner));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - corner;
}

// The closest place on the edge, clockwise from the middle of the top, and the edge's length.
fn along_edge(at: vec2<f32>, half: vec2<f32>, corner: f32) -> vec2<f32> {
    let straight = max(half - vec2<f32>(corner), vec2<f32>(0.0));
    let arc = 0.5 * PI * corner;
    let whole = 4.0 * (straight.x + straight.y + arc);
    let from_middle = abs(at);
    if (from_middle.x > straight.x && from_middle.y > straight.y) {
        let v = at - sign(at) * straight;
        var turn = atan2(-v.y, -v.x);
        var before = 3.0 * straight.x + 3.0 * arc + 4.0 * straight.y;
        if (at.x >= 0.0 && at.y < 0.0) {
            turn = atan2(v.x, -v.y);
            before = straight.x;
        } else if (at.x >= 0.0) {
            turn = atan2(v.y, v.x);
            before = straight.x + arc + 2.0 * straight.y;
        } else if (at.y >= 0.0) {
            turn = atan2(-v.x, v.y);
            before = 3.0 * straight.x + 2.0 * arc + 2.0 * straight.y;
        }
        return vec2<f32>(before + corner * clamp(turn, 0.0, 0.5 * PI), whole);
    }
    let is_side = from_middle.x > straight.x
        || (from_middle.y <= straight.y && half.x - from_middle.x < half.y - from_middle.y);
    if (is_side && at.x >= 0.0) {
        return vec2<f32>(straight.x + arc + straight.y + at.y, whole);
    }
    if (is_side) {
        return vec2<f32>(3.0 * straight.x + 3.0 * arc + 3.0 * straight.y - at.y, whole);
    }
    if (at.y >= 0.0) {
        return vec2<f32>(2.0 * straight.x + 2.0 * arc + 2.0 * straight.y - at.x, whole);
    }
    return vec2<f32>(select(whole + at.x, at.x, at.x >= 0.0), whole);
}

// The glow at the edge is thicker in seven places, which wander.
fn thickness(edge: vec2<f32>, time: f32) -> f32 {
    let lumps = array<vec3<f32>, 7>(
        vec3<f32>(0.9045, 0.3840, 0.5218), vec3<f32>(0.8160, 0.4667, 0.1141),
        vec3<f32>(0.5302, 0.2850, 0.2689), vec3<f32>(0.5515, 0.6023, 0.2743),
        vec3<f32>(0.2426, 0.6108, 0.6847), vec3<f32>(0.1600, 0.8226, 0.6981),
        vec3<f32>(0.0009, 0.7500, 0.6745));
    var sum = 0.08;
    for (var i = 0; i < 7; i += 1) {
        let lump = lumps[i];
        let place = edge.y * (f32(i) + 0.35 * lump.x) / 7.0 + time * (96.8 * lump.y - 48.4);
        let breath = 0.43 * sin(time * (1.76 + 1.92 * lump.x) + 2.4 * f32(i));
        var away = edge.x - place;
        away -= edge.y * floor(away / edge.y + 0.5);
        let height = (0.2 + 2.6 * lump.y) * (1.0 + breath);
        sum += height * hill(away / (edge.y / 7.0 * (0.2 + 0.25 * lump.z)));
    }
    return max(sum / 1.0498, 0.04);
}

// The sheet behind the lens, which bends every color of the spectrum a little differently.
fn through_lens(at: vec2<f32>, split: vec2<f32>, wave: Wave) -> vec4<f32> {
    if (length(split) < 0.25) {
        return sheet(at, wave);
    }
    var sum = vec3<f32>(0.0);
    var weight = vec3<f32>(0.0);
    var alpha = 0.0;
    for (var i = 0; i < 25; i += 1) {
        let color = f32(i) / 12.0 - 1.0;
        let seen = sheet(at + split * color, wave);
        let share = vec3<f32>(
            1.0 - smoothstep(-1.0, 0.5, color), 1.0 - smoothstep(0.0, 1.0, abs(color)),
            smoothstep(-0.5, 1.0, color));
        sum += seen.rgb * share;
        weight += share;
        alpha += seen.a / 25.0;
    }
    return vec4<f32>(sum / weight, alpha);
}

// Small sparks that rise from the source.
fn sparks(wave: Wave) -> f32 {
    let running = wave.running;
    var light = 0.0;
    if (running <= 0.0 || abs(wave.from_source.x) > wave.source * 1.13 + 15.0) {
        return light;
    }
    let pixels = wave.unit * u_rune.scale;
    for (var i = 1; i <= 64; i += 1) {
        let n = f32(i);
        let phase = 2.0 * PI * fract(n * 0.61803399);
        let column = (fract(n * 0.75487766) * 2.0 - 1.0) * 0.92;
        let pace = 0.35 + 0.72 * sqrt(fract(n * 0.81917251));
        let life = 2.19 * (0.4 + 0.6 * fract(n * 0.64575131));
        let flicker = wave.time * (8.0 + 12.0 * fract(n * 0.23606798)) + phase;
        let bright = (0.3 + 0.7 * fract(n * 0.60555128)) * (0.85 + 0.15 * sin(flicker))
            * (1.0 - smoothstep(life * 0.55, life, running));
        let sway = (3.0 + 11.0 * fract(n * 0.41421356)) * min(running / 0.25, 1.0)
            * sin((2.5 + 3.5 * fract(n * 0.73205081)) * running + phase);
        let spark = vec2<f32>(
            column * wave.source * (1.0 + 0.22 * wave.moved * pace) + sway,
            -mix(wave.source, wave.radius, pace) * (1.0 - 0.3 * column * column)
                - (15.0 + 50.0 * fract(n * 0.67104361)) * running);
        let large = fract(n * 0.54970048);
        let size = 0.9 / sqrt(wave.unit) * (0.55 + 0.45 * large * large);
        let inside = size - length(wave.from_source - spark);
        light = max(light, bright * clamp(inside * pixels + 0.5, 0.0, 1.0));
    }
    return light;
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let wave = wave_at(in.uv);
    let time = wave.time;
    if (time <= 0.0 || time >= WHOLE_TIME) {
        return rune_sample(in.uv);
    }
    let front = wave.front;
    let lens = wave.energy * 34.0 * hill(front / select(225.0, 127.5, front > 0.0));
    let lifted = wave.outward * lens;
    let distance = max(length(wave.from_source), 1.0);
    let pull = 18.0 * wave.gathered * (1.0 - smoothstep(0.0, 0.22, wave.running));
    let inward = wave.from_source / distance * pull;
    let split = (lifted - inward * exp(-distance / 240.0)) * 0.78;
    let bent = through_lens(wave.at - lifted + inward * exp(-distance / 900.0), split, wave);

    // The colors that the wave carries along.
    let along = wave.from_source.x * 0.0068;
    let lobes = 0.5 + 0.5 * sin(along * 1.3 + time * 1.4) * cos(along * 0.6 - time * 0.7 + 1.2);
    let half = wave.area * 0.5;
    let from_middle = wave.at - half;
    let inset = max(-outside(from_middle, half, wave.corner), 0.0);
    let near = clamp(1.0 - front / 130.0, 0.0, 1.0);
    let ahead = near * near * near * (near * (near * 6.0 - 15.0) + 10.0);
    let behind = pow(clamp(1.0 + front / (300.0 * mix(0.6, 1.3, lobes)), 0.0, 1.0), 2.3);
    let lit = mix(0.165, 1.0, smoothstep(0.0, 0.07, wave.progress)) * wave.fading;
    let glow = select(0.165 * wave.gathered, lit, wave.running >= 0.0);
    let band = 0.92 * glow * mix(0.6, 1.0, exp(-inset / 140.0))
        * select(behind, ahead, front >= 0.0);

    // The glow at the edge and a thin line in it, once the wave has reached them.
    let edge = along_edge(from_middle, half, wave.corner);
    let thick = thickness(edge, time);
    let shimmer = 0.5 + 0.5 * sin(time * 3.4 - edge.x / edge.y * 4.0 * PI);
    let shown = 0.82 * smoothstep(0.0, 0.1, wave.progress) * (1.0 - smoothstep(-91.0, 65.0, front))
        * (1.0 - smoothstep(0.9, 1.0, time / WHOLE_TIME));
    let start = wave.source - 343.0;
    let end = wave.farthest + 511.0;
    let rim_end = mix(start, end, gentle((wave.running + 0.35) / 3.03));
    let line_end = mix(start, end, gentle((wave.running - 0.12) / 3.0));
    let rim = shown * hill(inset / (14.0 * thick)) * mix(1.0, 0.7 + 0.3 * shimmer, 0.6)
        * smoothstep(-343.0, 343.0, front + (wave.radius - rim_end) / wave.steep);
    let thin = 0.75 / sqrt(wave.unit);
    let line = shown * (1.0 - smoothstep(thin, thin + 0.75, inset)) * 0.9
        * mix(0.5, 1.0, smoothstep(0.1, 1.5, thick)) * mix(1.0, 0.55 + 0.45 * shimmer, 0.6)
        * smoothstep(-343.0, 343.0, front + (wave.radius - line_end) / wave.steep);

    var lab = palette(0.62 + along * 0.2 + time * 0.13 + front * 0.0015
        + 0.05 * sin(wave.from_source.y * 0.009 + time));
    lab = mix(lab, vec3<f32>(0.7505, 0.1722, -0.0188), 0.5 * hill((front - 30.0) / 50.0));
    lab = mix(lab, vec3<f32>(0.7685, -0.0657, -0.1144), 0.5 * hill((front + 84.0) / 72.0));
    lab = lab * vec3<f32>(1.0, 1.22, 1.22);
    lab = mix(lab, vec3<f32>(0.99, 0.0, 0.0), 0.7 * hill((front + 8.0) / 26.0));
    let around = atan2(from_middle.y / wave.area.y, from_middle.x / wave.area.x) / (2.0 * PI);
    let rim_lab = palette(around + time * 0.27 + inset * 0.0012) * vec3<f32>(1.0, 1.1, 1.1);
    lab = mix(lab, rim_lab, rim / (rim + band + 0.0001));

    let light = 1.0 - (1.0 - band) * (1.0 - rim);
    let grain = (noise(in.pos.xy) - 0.5) / 128.0;
    let covered = clamp(1.0 - (1.0 - light) * (1.0 - line) + grain, 0.0, 1.0);
    let line_color = mix(to_srgb(rim_lab), vec3<f32>(1.0), 0.95 * (0.5 + 0.5 * shimmer));
    let light_color = (to_srgb(lab) * light * (1.0 - line) + line_color * line)
        / max(light * (1.0 - line) + line, 0.0001);
    let color = mix(bent.rgb, light_color, covered);
    let spark = sparks(wave);
    // The sheet is a little transparent, its light is not.
    return rune_from_srgb(vec4<f32>(
        mix(color, vec3<f32>(1.0), spark), mix(bent.a, 1.0, max(covered, spark))));
}
"#;

fn shader(step: &str) -> ShaderSpec {
    ShaderSpec::new(format!("const WHOLE_TIME: f32 = {SECONDS};{FRONT}{step}"))
}

static BLURRED: LazyLock<ShaderSpec> = LazyLock::new(|| shader(BLUR));
static LIT: LazyLock<ShaderSpec> = LazyLock::new(|| shader(LIGHT));

/// Sends the wave, if there is one, through a sheet with corners of 24 points.
///
/// The layers for it are always there. Otherwise a wave would turn the sheet into a new one.
pub fn layers(sheet: El, wave: Option<Wave>) -> El {
    let steps: [(&ShaderSpec, [f32; 2]); 3] = [
        (&BLURRED, [1.0, 0.0]),
        (&BLURRED, [0.0, 1.0]),
        (&LIT, [0.0, 0.0]),
    ];
    steps.into_iter().fold(sheet, |inner, (spec, direction)| {
        let layer = col().h_full().child(inner);
        let Some(wave) = wave else {
            return layer;
        };
        layer.clip_rounded(24.0).shader(
            ElementShader::new(spec)
                .uniform_f32(wave.started as f32)
                .uniform_vec2(direction)
                .with_clock(),
        )
    })
}

/// Makes the first wave start without a delay.
pub fn prepare(tx: &mut Tx) {
    tx.prewarm_shaders([BLURRED.clone(), LIT.clone()]);
}
