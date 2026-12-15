// Folds one lens sample into the running average of the samples so far.

struct Accumulate {
    // How much the new sample counts: 1 / n for sample number n.
    weight: f32,
}

@group(0) @binding(0) var sample_color: texture_2d<f32>;
@group(0) @binding(1) var average_so_far: texture_2d<f32>;
@group(0) @binding(2) var<uniform> accumulate: Accumulate;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the whole picture.
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let sample = textureLoad(sample_color, at, 0);
    // The first sample replaces whatever was left from an earlier picture.
    if (accumulate.weight >= 1.0) {
        return sample;
    }
    return mix(textureLoad(average_so_far, at, 0), sample, accumulate.weight);
}
