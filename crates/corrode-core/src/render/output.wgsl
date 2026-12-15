// Final pass: exposure, tone mapping and encoding for the display.

struct Output {
    // Multiplier applied to scene light before tone mapping.
    exposure: f32,
    // 0 for none, 1 for the Khronos PBR Neutral curve.
    tone_mapping: u32,
    // 1 when the target does not encode sRGB itself.
    encode_srgb: u32,
}

@group(0) @binding(0) var<uniform> output: Output;
@group(0) @binding(1) var scene_color: texture_2d<f32>;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the whole picture.
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

// Khronos PBR Neutral tone mapper. Colours below 0.8 pass through almost
// unchanged, so base colours match their materials; brighter values are
// compressed towards white without shifting hue.
fn pbr_neutral(input: vec3<f32>) -> vec3<f32> {
    let start_compression = 0.8 - 0.04;
    let desaturation = 0.15;

    let low = min(input.r, min(input.g, input.b));
    var offset = 0.04;
    if (low < 0.08) {
        offset = low - 6.25 * low * low;
    }
    var color = input - offset;

    let peak = max(color.r, max(color.g, color.b));
    if (peak < start_compression) {
        return color;
    }

    let d = 1.0 - start_compression;
    let new_peak = 1.0 - d * d / (peak + d - start_compression);
    color *= new_peak / peak;

    let g = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
    return mix(color, vec3<f32>(new_peak), g);
}

fn srgb_encode(linear: vec3<f32>) -> vec3<f32> {
    let low = linear * 12.92;
    let high = 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, linear <= vec3<f32>(0.0031308));
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    var color = textureLoad(scene_color, vec2<i32>(position.xy), 0).rgb * output.exposure;
    color = max(color, vec3<f32>(0.0));
    if (output.tone_mapping == 1u) {
        color = pbr_neutral(color);
    }
    color = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    if (output.encode_srgb != 0u) {
        color = srgb_encode(color);
    }
    return vec4<f32>(color, 1.0);
}
