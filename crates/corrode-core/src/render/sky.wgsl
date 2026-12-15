// The panorama of the surroundings, drawn behind everything.

const PI: f32 = 3.14159265359;

struct Sky {
    right: vec3<f32>,
    // 1 for a camera with no perspective.
    orthographic: f32,
    up: vec3<f32>,
    turn: f32,
    forward: vec3<f32>,
    strength: f32,
    // Half the picture's width and height at one metre.
    extent: vec2<f32>,
}

@group(0) @binding(0) var<uniform> sky: Sky;
@group(0) @binding(1) var panorama: texture_2d<f32>;
@group(0) @binding(2) var panorama_sampler: sampler;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) across: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Corner {
    // One triangle that covers the whole picture, as far away as can be.
    let x = f32((index << 1u) & 2u) * 2.0 - 1.0;
    let y = 1.0 - f32(index & 2u) * 2.0;
    var corner: Corner;
    corner.position = vec4<f32>(x, y, 0.0, 1.0);
    corner.across = vec2<f32>(x, y);
    return corner;
}

@fragment
fn fragment(corner: Corner) -> @location(0) vec4<f32> {
    var direction = sky.forward;
    if (sky.orthographic < 0.5) {
        direction = normalize(sky.forward
            + sky.right * (corner.across.x * sky.extent.x)
            + sky.up * (corner.across.y * sky.extent.y));
    }
    let around = atan2(direction.x, -direction.z) + sky.turn;
    let down = acos(clamp(direction.y, -1.0, 1.0)) / PI;
    let place = vec2<f32>(around / (2.0 * PI) + 0.5, down);
    return vec4<f32>(textureSampleLevel(panorama, panorama_sampler, place, 0.0).rgb * sky.strength, 1.0);
}
