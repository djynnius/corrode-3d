// Preview renderer: metallic-roughness surfaces lit by punctual lights, one
// shadow map and a soft sky. Output is scene-linear ACEScg; exposure and the
// view transform happen in a later pass.

const PI: f32 = 3.14159265359;
const MAX_LIGHTS: u32 = 16u;

const LIGHT_DIRECTIONAL: u32 = 0u;
const LIGHT_POINT: u32 = 1u;
const LIGHT_SPOT: u32 = 2u;

struct Light {
    position: vec3<f32>,
    kind: u32,
    // The way the light travels.
    direction: vec3<f32>,
    // Distance beyond which the light has no effect, or 0 for no limit.
    range: f32,
    // Colour multiplied by intensity.
    color: vec3<f32>,
    // Which measured profile shapes the light, counting from 1, or 0.
    profile: f32,
    // Scale and offset that turn the cosine of the angle from a spot light's
    // axis into its falloff.
    cone: vec4<f32>,
}

struct Frame {
    clip_from_world: mat4x4<f32>,
    shadow_from_world: mat4x4<f32>,
    // Scene files give colours in linear Rec.709; lighting is done in ACEScg.
    working_from_rec709: mat3x3<f32>,
    camera_position: vec3<f32>,
    light_count: u32,
    sky: vec3<f32>,
    // Index of the light that casts shadows, or -1.
    shadow_light: i32,
    ground: vec3<f32>,
    // Size of one shadow map texel, in texture coordinates.
    shadow_texel: f32,
    // Distance in metres to move along the normal before looking up a shadow.
    shadow_offset: f32,
    // 1 when a panorama lights the scene in place of the sky and ground.
    sky_map: f32,
    // How far the panorama is turned about the upright, in radians.
    sky_turn: f32,
    // The panorama as nine spherical harmonics, before it is turned.
    harmonics: array<vec4<f32>, 9>,
    // Up to four measured light profiles, 64 steps each.
    profiles: array<vec4<f32>, 64>,
    lights: array<Light, MAX_LIGHTS>,
}

struct Material {
    base_color: vec4<f32>,
    emissive: vec3<f32>,
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    occlusion_strength: f32,
    // Alpha below this is not drawn. Negative when the material has no cutoff.
    alpha_cutoff: f32,
    has_normal_map: u32,
}

struct Object {
    world_from_model: mat4x4<f32>,
    // Inverse transpose of the above, for normals.
    normal_from_model: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;

@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_color_texture: texture_2d<f32>;
@group(1) @binding(2) var metallic_roughness_texture: texture_2d<f32>;
@group(1) @binding(3) var normal_texture: texture_2d<f32>;
@group(1) @binding(4) var occlusion_texture: texture_2d<f32>;
@group(1) @binding(5) var emissive_texture: texture_2d<f32>;
@group(1) @binding(6) var material_sampler: sampler;

@group(2) @binding(0) var<uniform> object: Object;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
}

// How much of a measured light's peak strength goes the way of a surface.
// `along_axis` is the cosine of the angle from the light's axis.
fn profile_share(light: Light, along_axis: f32) -> f32 {
    let place = acos(clamp(along_axis, -1.0, 1.0)) * light.cone.z;
    if (place > 63.0) {
        return 0.0;
    }
    let below = min(u32(place), 62u);
    let part = place - f32(below);
    let first = (u32(light.profile) - 1u) * 64u + below;
    let a = frame.profiles[first / 4u][first % 4u];
    let b = frame.profiles[(first + 1u) / 4u][(first + 1u) % 4u];
    return mix(a, b, part);
}

@vertex
fn vertex(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let world = object.world_from_model * vec4<f32>(in.position, 1.0);
    out.clip_position = frame.clip_from_world * world;
    out.world_position = world.xyz;
    out.world_normal = (object.normal_from_model * vec4<f32>(in.normal, 0.0)).xyz;
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

// GGX distribution of microfacet normals.
fn distribution(n_dot_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

// Height-correlated Smith visibility for GGX.
fn visibility(n_dot_v: f32, n_dot_l: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let v = n_dot_l * sqrt(n_dot_v * n_dot_v * (1.0 - a2) + a2);
    let l = n_dot_v * sqrt(n_dot_l * n_dot_l * (1.0 - a2) + a2);
    return 0.5 / max(v + l, 1e-5);
}

fn fresnel(f0: vec3<f32>, v_dot_h: f32) -> vec3<f32> {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - v_dot_h, 0.0, 1.0), 5.0);
}

// How much of the surrounding light a surface reflects towards the viewer,
// from a fitted curve (Karis, "Physically Based Shading on Mobile").
// The panorama's light around a direction, from its harmonics. `first`
// and `second` scale the two higher bands: 1 for the light itself, 2/3
// and 1/4 for what falls on a matte surface, over pi.
fn harmonic_light(world: vec3<f32>, first: f32, second: f32) -> vec3<f32> {
    // The direction as the panorama, which may be turned, has it.
    let sine = sin(frame.sky_turn);
    let cosine = cos(frame.sky_turn);
    let n = vec3<f32>(world.x * cosine - world.z * sine, world.y, world.z * cosine + world.x * sine);
    var sum = frame.harmonics[0].rgb * 0.282095;
    sum += first * 0.488603 * (frame.harmonics[1].rgb * n.y + frame.harmonics[2].rgb * n.z
        + frame.harmonics[3].rgb * n.x);
    sum += second * (1.092548 * (frame.harmonics[4].rgb * n.x * n.y + frame.harmonics[5].rgb * n.y * n.z
        + frame.harmonics[7].rgb * n.x * n.z)
        + frame.harmonics[6].rgb * 0.315392 * (3.0 * n.z * n.z - 1.0)
        + frame.harmonics[8].rgb * 0.546274 * (n.x * n.x - n.y * n.y));
    return max(sum, vec3<f32>(0.0));
}

fn environment_reflectance(f0: vec3<f32>, roughness: f32, n_dot_v: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

// Fraction of the shadow-casting light that reaches a point.
fn shadow(world_position: vec3<f32>, normal: vec3<f32>) -> f32 {
    let position = world_position + normal * frame.shadow_offset;
    let clip = frame.shadow_from_world * vec4<f32>(position, 1.0);
    let ndc = clip.xyz / clip.w;
    let uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z > 1.0) {
        return 1.0;
    }
    var lit = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let offset = vec2<f32>(f32(x), f32(y)) * frame.shadow_texel;
            lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset, ndc.z);
        }
    }
    return lit / 9.0;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    // Sample every texture and take every screen-space derivative before any
    // branching, as the language requires.
    let base_sample = textureSample(base_color_texture, material_sampler, in.uv);
    let metallic_roughness_sample = textureSample(metallic_roughness_texture, material_sampler, in.uv);
    let normal_sample = textureSample(normal_texture, material_sampler, in.uv);
    let occlusion_sample = textureSample(occlusion_texture, material_sampler, in.uv);
    let emissive_sample = textureSample(emissive_texture, material_sampler, in.uv);
    let position_dx = dpdx(in.world_position);
    let position_dy = dpdy(in.world_position);
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);

    let authored = material.base_color * in.color * base_sample;
    if (authored.a < material.alpha_cutoff) {
        discard;
    }
    let base = vec4<f32>(frame.working_from_rec709 * authored.rgb, authored.a);

    var normal = normalize(in.world_normal);
    if (!front_facing) {
        normal = -normal;
    }
    let geometric_normal = normal;

    if (material.has_normal_map != 0u) {
        // Build the tangent frame from how position and texture coordinates
        // change across the screen, so meshes need not carry tangents.
        let dy_perp = cross(position_dy, normal);
        let dx_perp = cross(normal, position_dx);
        let tangent = dy_perp * uv_dx.x + dx_perp * uv_dy.x;
        let bitangent = dy_perp * uv_dx.y + dx_perp * uv_dy.y;
        let scale = max(dot(tangent, tangent), dot(bitangent, bitangent));
        if (scale > 0.0) {
            let inv = inverseSqrt(scale);
            var mapped = normal_sample.xyz * 2.0 - 1.0;
            mapped = vec3<f32>(mapped.xy * material.normal_scale, mapped.z);
            normal = normalize(tangent * inv * mapped.x + bitangent * inv * mapped.y + normal * mapped.z);
        }
    }

    let metallic = clamp(material.metallic * metallic_roughness_sample.b, 0.0, 1.0);
    let roughness = clamp(material.roughness * metallic_roughness_sample.g, 0.045, 1.0);
    let alpha = roughness * roughness;
    let occlusion = 1.0 + material.occlusion_strength * (occlusion_sample.r - 1.0);

    let diffuse_color = base.rgb * (1.0 - metallic);
    let f0 = mix(vec3<f32>(0.04), base.rgb, metallic);

    let view = normalize(frame.camera_position - in.world_position);
    let n_dot_v = clamp(dot(normal, view), 1e-4, 1.0);

    var color = vec3<f32>(0.0);

    for (var i = 0u; i < frame.light_count; i++) {
        let light = frame.lights[i];
        var to_light: vec3<f32>;
        var arriving = light.color;

        if (light.kind == LIGHT_DIRECTIONAL) {
            to_light = -light.direction;
        } else {
            let offset = light.position - in.world_position;
            let distance = max(length(offset), 1e-4);
            to_light = offset / distance;
            // Inverse-square falloff, faded to nothing at the light's range.
            arriving /= distance * distance;
            if (light.range > 0.0) {
                let ratio = distance / light.range;
                arriving *= clamp(1.0 - ratio * ratio * ratio * ratio, 0.0, 1.0);
            }
            if (light.kind == LIGHT_SPOT) {
                let along_axis = dot(light.direction, -to_light);
                let cone = clamp(along_axis * light.cone.x + light.cone.y, 0.0, 1.0);
                arriving *= cone * cone;
            }
            if (light.profile > 0.5) {
                arriving *= profile_share(light, dot(light.direction, -to_light));
            }
        }

        let n_dot_l = dot(normal, to_light);
        if (n_dot_l <= 0.0) {
            continue;
        }
        if (i32(i) == frame.shadow_light) {
            arriving *= shadow(in.world_position, geometric_normal);
        }

        let half = normalize(view + to_light);
        let n_dot_h = clamp(dot(normal, half), 0.0, 1.0);
        let v_dot_h = clamp(dot(view, half), 0.0, 1.0);

        let f = fresnel(f0, v_dot_h);
        let specular = f * distribution(n_dot_h, alpha) * visibility(n_dot_v, n_dot_l, alpha);
        let diffuse = (1.0 - f) * diffuse_color / PI;
        color += (diffuse + specular) * arriving * n_dot_l;
    }

    // The surroundings are a gradient from the ground colour straight down
    // to the sky colour straight up. For such a gradient the light gathered
    // by a matte surface has an exact form: the average, plus two thirds of
    // the difference in the direction the surface faces.
    let average = (frame.sky + frame.ground) * 0.5;
    let difference = (frame.sky - frame.ground) * 0.5;
    var diffuse_surround = average + difference * normal.y * (2.0 / 3.0);
    // Rough surfaces see a blurred reflection, which flattens the gradient.
    let reflected = reflect(-view, normal);
    var specular_surround = average + difference * reflected.y * mix(1.0, 2.0 / 3.0, roughness);
    if (frame.sky_map > 0.5) {
        // A panorama: its smooth part lights matte surfaces exactly, and
        // stands in, blurred, for what shiny ones reflect.
        diffuse_surround = harmonic_light(normal, 2.0 / 3.0, 0.25);
        specular_surround = harmonic_light(reflected, mix(1.0, 2.0 / 3.0, roughness), mix(1.0, 0.25, roughness));
    }
    color += occlusion * (diffuse_color * diffuse_surround
        + environment_reflectance(f0, roughness, n_dot_v) * specular_surround);

    color += frame.working_from_rec709 * (material.emissive * emissive_sample.rgb);

    return vec4<f32>(color, base.a);
}
