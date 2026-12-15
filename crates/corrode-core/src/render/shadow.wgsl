// Depth-only pass that draws the scene from a light's point of view.

struct Shadow {
    clip_from_world: mat4x4<f32>,
}

struct Object {
    world_from_model: mat4x4<f32>,
    normal_from_model: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> shadow: Shadow;
@group(1) @binding(0) var<uniform> object: Object;

@vertex
fn vertex(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return shadow.clip_from_world * object.world_from_model * vec4<f32>(position, 1.0);
}
