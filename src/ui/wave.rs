//! The colorful wave that runs up a sheet when its character's DNA was copied.

use rune::{ElementShader, ShaderSpec};

/// How long the wave takes, in seconds.
pub const SECONDS: f64 = 1.1;

/// The wave starts at the button below and spreads as a circle. It bends what it passes and
/// colors it for a moment. `rune_param(0)` is when it started.
const WAVE: &str = r#"
fn palette(x: f32) -> vec3<f32> {
    let phase = vec3<f32>(0.0, 0.33, 0.67);
    return 0.5 + 0.5 * cos(6.28318 * (x + phase));
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let progress = clamp((u_rune.time - rune_param(0u)) / 1.1, 0.0, 1.0);
    let size = u_rune.size;
    let at = in.uv * size;
    let from_source = at - vec2<f32>(size.x * 0.5, size.y);
    let distance = max(length(from_source), 1.0);
    let reach = length(vec2<f32>(size.x * 0.5, size.y)) + 160.0;
    let front = distance - progress * reach;
    let fading = 1.0 - smoothstep(0.7, 1.0, progress);

    let ripple = sin(from_source.x * 0.012 + progress * 9.0) * 10.0;
    let near = exp(-pow((front + ripple) / 46.0, 2.0)) * fading;
    let bent = in.uv - (from_source / distance) * near * 16.0 / size;
    let split = (from_source / distance) * near * 3.0 / size;
    let base = rune_sample_srgb(bent);
    let color = vec3<f32>(
        rune_sample_srgb(bent + split).r, base.g, rune_sample_srgb(bent - split).b);

    let trail = exp(-pow(min(front + ripple, 0.0) / 120.0, 2.0)) * step(front + ripple, 0.0);
    let glow = clamp(near * 0.75 + trail * 0.35 * fading, 0.0, 0.85);
    let tint = palette(distance / 420.0 - progress * 0.6);
    let mixed = mix(color, tint * 0.9 + 0.1, glow) * base.a;
    return rune_from_srgb(vec4<f32>(mixed, base.a));
}
"#;

/// The effect of a wave that started at this time of the window's clock.
pub fn effect(started: f64) -> ElementShader {
    ElementShader::new(ShaderSpec::new(WAVE))
        .uniform_f32(started as f32)
        .with_clock()
}
