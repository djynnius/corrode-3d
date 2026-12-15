// Puts the window together: the picture in its place, a reference laid
// over it, and the bars on top. All three hold values already encoded for
// the display.

struct Compose {
    // Left, top, width and height of the picture, in pixels.
    picture: vec4<f32>,
    // How much of the reference shows: 0 is none.
    reference: f32,
    // 1 when the bars are drawn.
    bars: f32,
    // 1 when the window stores linear light and encodes it itself.
    decode: f32,
    unused: f32,
}

@group(0) @binding(0) var<uniform> compose: Compose;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var reference: texture_2d<f32>;
@group(0) @binding(3) var bars: texture_2d<f32>;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the whole window.
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn to_linear(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = pow((encoded + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, encoded <= vec3<f32>(0.04045));
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    var color = vec3<f32>(0.0);
    let within = position.xy - compose.picture.xy;
    if (within.x >= 0.0 && within.y >= 0.0 && within.x < compose.picture.z
        && within.y < compose.picture.w) {
        let at = vec2<i32>(within);
        color = textureLoad(picture, at, 0).rgb;
        if (compose.reference > 0.0) {
            color = mix(color, textureLoad(reference, at, 0).rgb, compose.reference);
        }
    }
    if (compose.bars > 0.0) {
        let bar = textureLoad(bars, vec2<i32>(position.xy), 0);
        color = mix(color, bar.rgb, bar.a);
    }
    if (compose.decode > 0.0) {
        color = to_linear(color);
    }
    return vec4<f32>(color, 1.0);
}
