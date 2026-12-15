// The reference renderer: a path tracer.
//
// Each run of this shader follows one path of light per pixel, backwards
// from the camera, and folds it into the average of the paths before it.
// The scene's triangles, the tree of boxes around them and its materials
// are read from textures, so that this runs wherever the preview renderer
// does. Light is worked out in ACEScg with the same surface model and the
// same lights as the preview renderer.

const PI: f32 = 3.14159265359;
// Texels across each data texture.
const DATA_WIDTH: u32 = 1024u;
// Texels that describe each triangle.
const TRIANGLE_TEXELS: u32 = 11u;
const NONE: u32 = 0xffffffffu;
const MAX_LIGHTS: u32 = 16u;
// Times a path may pass through see-through surfaces.
const MAX_PASSES: u32 = 32u;

const LIGHT_DIRECTIONAL: u32 = 0u;
const LIGHT_SPOT: u32 = 2u;

const MODE_BEAUTY: u32 = 0u;
const MODE_NORMAL_DEPTH: u32 = 1u;
const MODE_ALBEDO: u32 = 2u;
const MODE_IDS: u32 = 3u;

struct Light {
    position: vec3<f32>,
    kind: u32,
    // The way the light shines.
    direction: vec3<f32>,
    range: f32,
    // Colour multiplied by intensity.
    color: vec3<f32>,
    // Which measured profile shapes the light, counting from 1, or 0.
    profile: f32,
    cone: vec4<f32>,
}

struct Trace {
    camera_position: vec3<f32>,
    seed: u32,
    camera_right: vec3<f32>,
    sample_index: u32,
    camera_up: vec3<f32>,
    max_bounces: u32,
    camera_forward: vec3<f32>,
    light_count: u32,
    // Half the picture's width and height: at one metre for a perspective
    // camera, in metres for an orthographic one.
    extent: vec2<f32>,
    // The picture's size in pixels.
    size: vec2<f32>,
    lens_radius: f32,
    focus_distance: f32,
    orthographic: u32,
    mode: u32,
    sky: vec3<f32>,
    node_count: u32,
    ground: vec3<f32>,
    emitter_count: u32,
    background: vec3<f32>,
    // 1 when some material is see-through.
    see_through: u32,
    working_from_rec709: mat3x3<f32>,
    // x: how many times narrower the lens opening is across than up.
    lens_shape: vec4<f32>,
    // The panorama that lights the scene. x: 1 when there is one; y: how
    // far it is turned; z: its strength; w: 1 when the camera sees it.
    sky_map: vec4<f32>,
    // Its width and height in pixels; and in z, what the light of
    // glowing surfaces is multiplied by: 1, or 0 to leave them dark.
    sky_size: vec4<f32>,
    // Up to four measured light profiles, 64 steps each.
    profiles: array<vec4<f32>, 64>,
    lights: array<Light, MAX_LIGHTS>,
}

@group(0) @binding(0) var<uniform> trace: Trace;
@group(0) @binding(1) var nodes: texture_2d<f32>;
@group(0) @binding(2) var triangles: texture_2d<f32>;
@group(0) @binding(3) var materials: texture_2d<f32>;
@group(0) @binding(4) var emitters: texture_2d<f32>;
@group(0) @binding(5) var images: texture_2d_array<f32>;
@group(0) @binding(6) var image_sampler: sampler;
// The panorama's pixels, a row at a time, and the table directions are
// picked from: the chance of each cell of a grid or one before it.
@group(0) @binding(7) var sky_pixels: texture_2d<f32>;
@group(0) @binding(8) var sky_pick: texture_2d<f32>;

const PICK_ACROSS: u32 = 128u;
const PICK_DOWN: u32 = 64u;

// The average of the paths so far.
@group(1) @binding(0) var average_so_far: texture_2d<f32>;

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
    let a = trace.profiles[first / 4u][first % 4u];
    let b = trace.profiles[(first + 1u) / 4u][(first + 1u) % 4u];
    return mix(a, b, part);
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the whole picture.
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn texel(source: texture_2d<f32>, index: u32) -> vec4<f32> {
    return textureLoad(source, vec2<i32>(i32(index % DATA_WIDTH), i32(index / DATA_WIDTH)), 0);
}

// ---------------------------------------------------------------------------
// Random numbers: the same for the same pixel, sample and seed.

fn next_random(state: ptr<function, u32>) -> f32 {
    // PCG, by Melissa O'Neill.
    *state = *state * 747796405u + 2891336453u;
    let word = ((*state >> ((*state >> 28u) + 4u)) ^ *state) * 277803737u;
    return f32(((word >> 22u) ^ word) >> 8u) * (1.0 / 16777216.0);
}

// ---------------------------------------------------------------------------
// Finding what a ray hits.

struct Hit {
    distance: f32,
    triangle: u32,
    // Where in the triangle, as weights of its second and third corners.
    u: f32,
    v: f32,
}

// The nearest triangle along a ray within `reach`. With `any`, the first
// one found, which is enough to know that something is in the way.
fn intersect(origin: vec3<f32>, direction: vec3<f32>, reach: f32, any_hit: bool) -> Hit {
    var hit = Hit(reach, NONE, 0.0, 0.0);
    // Keep the division below finite for rays that run along an axis.
    let safe = select(direction, vec3<f32>(1e-12), abs(direction) < vec3<f32>(1e-12));
    let inverse = 1.0 / safe;

    var node = 0u;
    while (node < trace.node_count) {
        let a = texel(nodes, node * 2u);
        let b = texel(nodes, node * 2u + 1u);
        let near = (a.xyz - origin) * inverse;
        let far = (b.xyz - origin) * inverse;
        let low = min(near, far);
        let high = max(near, far);
        let enter = max(max(low.x, low.y), max(low.z, 0.0));
        let leave = min(min(high.x, high.y), min(high.z, hit.distance));
        if (enter <= leave) {
            if (b.w >= 0.0) {
                // A leaf: its first triangle and how many it holds.
                let packed = u32(b.w);
                let first = packed / 4u;
                let count = packed % 4u + 1u;
                for (var k = 0u; k < count; k++) {
                    let index = first + k;
                    let corner = texel(triangles, index * TRIANGLE_TEXELS).xyz;
                    let edge1 = texel(triangles, index * TRIANGLE_TEXELS + 1u).xyz;
                    let edge2 = texel(triangles, index * TRIANGLE_TEXELS + 2u).xyz;
                    // Moller and Trumbore's test.
                    let p = cross(direction, edge2);
                    let determinant = dot(edge1, p);
                    if (abs(determinant) < 1e-20) {
                        continue;
                    }
                    let scale = 1.0 / determinant;
                    let offset = origin - corner;
                    let u = dot(offset, p) * scale;
                    let q = cross(offset, edge1);
                    let v = dot(direction, q) * scale;
                    if (u < 0.0 || v < 0.0 || u + v > 1.0) {
                        continue;
                    }
                    let distance = dot(edge2, q) * scale;
                    if (distance > 0.0 && distance < hit.distance) {
                        hit = Hit(distance, index, u, v);
                        if (any_hit) {
                            return hit;
                        }
                    }
                }
            }
            // Children follow their parent, so the next node is the one to
            // look in.
            node += 1u;
        } else {
            node = u32(a.w);
        }
    }
    return hit;
}

// ---------------------------------------------------------------------------
// What the surface is like where a ray hits it.

struct Surface {
    position: vec3<f32>,
    // The flat triangle's normal, on the side the ray came from.
    geometric_normal: vec3<f32>,
    // The normal used for shading, smoothed and bumped.
    normal: vec3<f32>,
    // Colours in ACEScg.
    base: vec3<f32>,
    emission: vec3<f32>,
    // 1 is solid and 0 lets everything through.
    opacity: f32,
    metallic: f32,
    roughness: f32,
    // Chance per square metre of this spot being picked as a light.
    emitter_density: f32,
    material: u32,
    object: u32,
}

fn srgb_decode(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = pow((encoded + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, encoded <= vec3<f32>(0.04045));
}

fn image(layer: f32, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(images, image_sampler, uv, i32(layer), 0.0);
}

fn surface_at(hit: Hit, origin: vec3<f32>, direction: vec3<f32>) -> Surface {
    let at = hit.triangle * TRIANGLE_TEXELS;
    let t0 = texel(triangles, at);
    let t1 = texel(triangles, at + 1u);
    let t2 = texel(triangles, at + 2u);
    let n0 = texel(triangles, at + 3u).xyz;
    let n1 = texel(triangles, at + 4u).xyz;
    let n2 = texel(triangles, at + 5u).xyz;
    let uv01 = texel(triangles, at + 6u);
    let uv2 = texel(triangles, at + 7u).xy;
    let w = 1.0 - hit.u - hit.v;

    var out: Surface;
    out.position = origin + direction * hit.distance;
    out.material = u32(t0.w);
    out.object = u32(t1.w);
    out.emitter_density = t2.w;

    var facet = normalize(cross(t1.xyz, t2.xyz));
    var shading = n0 * w + n1 * hit.u + n2 * hit.v;
    if (dot(shading, shading) < 1e-12) {
        shading = facet;
    }
    shading = normalize(shading);
    // Keep the two on the same side, then turn both towards the ray.
    if (dot(shading, facet) < 0.0) {
        facet = -facet;
    }
    if (dot(facet, direction) > 0.0) {
        facet = -facet;
        shading = -shading;
    }
    out.geometric_normal = facet;

    let uv = uv01.xy * w + uv01.zw * hit.u + uv2 * hit.v;
    let m = out.material * 4u;
    let m0 = texel(materials, m);
    let m1 = texel(materials, m + 1u);
    let m2 = texel(materials, m + 2u);
    let layers = texel(materials, m + 3u);

    let color = texel(triangles, at + 8u) * w + texel(triangles, at + 9u) * hit.u + texel(triangles, at + 10u) * hit.v;
    var base = m0 * color;
    if (layers.x >= 0.0) {
        let texel_value = image(layers.x, uv);
        base *= vec4<f32>(srgb_decode(texel_value.rgb), texel_value.a);
    }
    out.base = trace.working_from_rec709 * base.rgb;
    // The third value says how transparency is handled: -1 not at all,
    // -2 by blending, otherwise a cut-off below which there is nothing.
    if (m1.z > -1.5 && m1.z < -0.5) {
        out.opacity = 1.0;
    } else if (m1.z <= -1.5) {
        out.opacity = clamp(base.a, 0.0, 1.0);
    } else {
        out.opacity = select(0.0, 1.0, base.a >= m1.z);
    }

    var metallic = m1.x;
    var roughness = m1.y;
    if (layers.y >= 0.0) {
        let texel_value = image(layers.y, uv);
        metallic *= texel_value.b;
        roughness *= texel_value.g;
    }
    out.metallic = clamp(metallic, 0.0, 1.0);
    out.roughness = clamp(roughness, 0.045, 1.0);

    var emission = m2.rgb;
    if (layers.w >= 0.0) {
        emission *= srgb_decode(image(layers.w, uv).rgb);
    }
    out.emission = trace.working_from_rec709 * emission * trace.sky_size.z;

    if (layers.z >= 0.0) {
        // The directions texture coordinates grow in across the triangle,
        // built the same way the preview renderer builds them.
        let duv1 = uv01.zw - uv01.xy;
        let duv2 = uv2 - uv01.xy;
        let perp2 = cross(t2.xyz, shading);
        let perp1 = cross(shading, t1.xyz);
        let tangent = perp2 * duv1.x + perp1 * duv2.x;
        let bitangent = perp2 * duv1.y + perp1 * duv2.y;
        let scale = max(dot(tangent, tangent), dot(bitangent, bitangent));
        if (scale > 0.0) {
            let inv = inverseSqrt(scale);
            var mapped = image(layers.z, uv).xyz * 2.0 - 1.0;
            mapped = vec3<f32>(mapped.xy * m2.w, mapped.z);
            let bumped = normalize(tangent * inv * mapped.x + bitangent * inv * mapped.y + shading * mapped.z);
            // A bump may not tip the surface to face away from the ray.
            if (dot(bumped, direction) < 0.0) {
                shading = bumped;
            }
        }
    }
    out.normal = shading;
    return out;
}

// A point a little off a surface, so that a ray leaving it does not hit
// the surface it starts on.
fn lifted(position: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let size = max(1.0, max(abs(position.x), max(abs(position.y), abs(position.z))));
    return position + normal * (1e-4 * size);
}

// Whether light gets from a point to another `reach` away in a direction.
// See-through surfaces let it through in proportion to how clear they are.
fn reaches(start: vec3<f32>, direction: vec3<f32>, reach: f32, rng: ptr<function, u32>) -> bool {
    if (trace.see_through == 0u) {
        return intersect(start, direction, reach, true).triangle == NONE;
    }
    var origin = start;
    var left = reach;
    for (var passes = 0u; passes < MAX_PASSES; passes++) {
        let hit = intersect(origin, direction, left, false);
        if (hit.triangle == NONE) {
            return true;
        }
        let blocker = surface_at(hit, origin, direction);
        if (next_random(rng) < blocker.opacity) {
            return false;
        }
        origin = lifted(blocker.position, -blocker.geometric_normal);
        left -= hit.distance;
    }
    return false;
}

// ---------------------------------------------------------------------------
// How a surface reflects light: the same model as the preview renderer.

fn distribution(n_dot_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

fn visibility(n_dot_v: f32, n_dot_l: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let v = n_dot_l * sqrt(n_dot_v * n_dot_v * (1.0 - a2) + a2);
    let l = n_dot_v * sqrt(n_dot_l * n_dot_l * (1.0 - a2) + a2);
    return 0.5 / max(v + l, 1e-5);
}

fn fresnel(f0: vec3<f32>, v_dot_h: f32) -> vec3<f32> {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - v_dot_h, 0.0, 1.0), 5.0);
}

fn luminance(color: vec3<f32>) -> f32 {
    // Weights of the ACEScg primaries.
    return dot(color, vec3<f32>(0.2722287, 0.6740818, 0.0536895));
}

// The chance of following the shiny part of a surface rather than the
// matte part when choosing where a path goes next.
fn shiny_chance(surface: Surface, view: vec3<f32>) -> f32 {
    let n_dot_v = clamp(dot(surface.normal, view), 1e-4, 1.0);
    let f0 = mix(vec3<f32>(0.04), surface.base, surface.metallic);
    let shiny = luminance(fresnel(f0, n_dot_v));
    let matte = luminance(surface.base * (1.0 - surface.metallic)) * (1.0 - shiny);
    return clamp(shiny / max(shiny + matte, 1e-6), 0.05, 0.95);
}

// How much light arriving from `light` leaves towards `view`, and in the
// fourth value how likely `scatter` is to choose `light`.
fn reflectance(surface: Surface, view: vec3<f32>, light: vec3<f32>) -> vec4<f32> {
    let n = surface.normal;
    let n_dot_l = dot(n, light);
    if (n_dot_l <= 0.0) {
        return vec4<f32>(0.0);
    }
    let n_dot_v = clamp(dot(n, view), 1e-4, 1.0);
    let half = normalize(view + light);
    let n_dot_h = clamp(dot(n, half), 0.0, 1.0);
    let v_dot_h = clamp(dot(view, half), 0.0, 1.0);
    let alpha = surface.roughness * surface.roughness;

    let diffuse_color = surface.base * (1.0 - surface.metallic);
    let f0 = mix(vec3<f32>(0.04), surface.base, surface.metallic);
    let f = fresnel(f0, v_dot_h);
    let d = distribution(n_dot_h, alpha);
    let specular = f * d * visibility(n_dot_v, n_dot_l, alpha);
    let diffuse = (1.0 - f) * diffuse_color / PI;

    let chance = shiny_chance(surface, view);
    let density = chance * d * n_dot_h / max(4.0 * v_dot_h, 1e-6) + (1.0 - chance) * n_dot_l / PI;
    return vec4<f32>(diffuse + specular, density);
}

// Two directions at right angles to a normal and to each other.
fn frame_around(n: vec3<f32>) -> mat3x3<f32> {
    // Duff et al., "Building an Orthonormal Basis, Revisited".
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    return mat3x3<f32>(
        vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x),
        vec3<f32>(b, s + n.y * n.y * a, -n.y),
        n,
    );
}

// Choose a direction for a path to continue in, favouring those the
// surface reflects most.
fn scatter(surface: Surface, view: vec3<f32>, rng: ptr<function, u32>) -> vec3<f32> {
    let frame = frame_around(surface.normal);
    let u1 = next_random(rng);
    let angle = 2.0 * PI * next_random(rng);
    if (next_random(rng) < shiny_chance(surface, view)) {
        // A mirror tilted the way the surface's roughness scatters them.
        let alpha = surface.roughness * surface.roughness;
        let cos_tilt = sqrt((1.0 - u1) / (1.0 + (alpha * alpha - 1.0) * u1));
        let sin_tilt = sqrt(max(1.0 - cos_tilt * cos_tilt, 0.0));
        let half = frame * vec3<f32>(sin_tilt * cos(angle), sin_tilt * sin(angle), cos_tilt);
        return reflect(-view, half);
    }
    // Matte: more often near the normal, in proportion to the cosine.
    let radius = sqrt(u1);
    return frame * vec3<f32>(radius * cos(angle), radius * sin(angle), sqrt(max(1.0 - u1, 0.0)));
}

// ---------------------------------------------------------------------------
// Light arriving straight from the lights.

// Light given off by a triangle at a point inside it.
fn emission_at(triangle: u32, u: f32, v: f32) -> vec3<f32> {
    let at = triangle * TRIANGLE_TEXELS;
    let m = u32(texel(triangles, at).w) * 4u;
    var emission = texel(materials, m + 2u).rgb;
    let layer = texel(materials, m + 3u).w;
    if (layer >= 0.0) {
        let uv01 = texel(triangles, at + 6u);
        let uv2 = texel(triangles, at + 7u).xy;
        let uv = uv01.xy * (1.0 - u - v) + uv01.zw * u + uv2 * v;
        emission *= srgb_decode(image(layer, uv).rgb);
    }
    return trace.working_from_rec709 * emission * trace.sky_size.z;
}

// `alone` says that the path ends here, so that glowing surfaces can only be
// counted this way and take the whole credit.
fn direct(surface: Surface, view: vec3<f32>, alone: bool, rng: ptr<function, u32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let start = lifted(surface.position, surface.geometric_normal);

    for (var i = 0u; i < trace.light_count; i++) {
        let light = trace.lights[i];
        var to_light: vec3<f32>;
        var arriving = light.color;
        var reach = 1e30;
        if (light.kind == LIGHT_DIRECTIONAL) {
            to_light = -light.direction;
        } else {
            let offset = light.position - surface.position;
            let distance = max(length(offset), 1e-4);
            to_light = offset / distance;
            reach = distance;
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
        let n_dot_l = dot(surface.normal, to_light);
        if (n_dot_l <= 0.0 || dot(surface.geometric_normal, to_light) <= 0.0) {
            continue;
        }
        if (max(arriving.x, max(arriving.y, arriving.z)) <= 0.0) {
            continue;
        }
        if (reaches(start, to_light, reach, rng)) {
            sum += reflectance(surface, view, to_light).rgb * n_dot_l * arriving;
        }
    }

    if (trace.emitter_count > 0u) {
        // Pick a glowing triangle, brighter and larger ones more often,
        // then a point on it.
        let pick = next_random(rng);
        var low = 0u;
        var high = trace.emitter_count - 1u;
        while (low < high) {
            let middle = (low + high) / 2u;
            if (texel(emitters, middle).x < pick) {
                low = middle + 1u;
            } else {
                high = middle;
            }
        }
        let triangle = u32(texel(emitters, low).y);
        let root = sqrt(next_random(rng));
        let u = 1.0 - root;
        let v = next_random(rng) * root;
        let t0 = texel(triangles, triangle * TRIANGLE_TEXELS);
        let t1 = texel(triangles, triangle * TRIANGLE_TEXELS + 1u);
        let t2 = texel(triangles, triangle * TRIANGLE_TEXELS + 2u);
        let point = t0.xyz + t1.xyz * u + t2.xyz * v;

        let offset = point - surface.position;
        let distance2 = dot(offset, offset);
        let distance = sqrt(distance2);
        let to_light = offset / max(distance, 1e-6);
        let n_dot_l = dot(surface.normal, to_light);
        let facing = abs(dot(normalize(cross(t1.xyz, t2.xyz)), to_light));
        if (n_dot_l > 0.0 && dot(surface.geometric_normal, to_light) > 0.0 && facing > 1e-6 && distance > 1e-5) {
            // How likely this direction was, as a share of all directions,
            // so that it can be weighed against the surface's own choice.
            let density = t2.w * distance2 / facing;
            let response = reflectance(surface, view, to_light);
            if (density > 0.0 && reaches(start, to_light, distance * 0.999, rng)) {
                let weight = select(density / (density + response.w), 1.0, alone);
                sum += response.rgb * n_dot_l * emission_at(triangle, u, v) * weight / density;
            }
        }
    }
    if (trace.sky_map.x > 0.5) {
        // Light straight from the panorama, from a direction picked for
        // its brightness.
        let picked = sky_pick_direction(rng);
        let to_sky = picked.xyz;
        let n_dot_l = dot(surface.normal, to_sky);
        if (n_dot_l > 0.0 && dot(surface.geometric_normal, to_sky) > 0.0 && picked.w > 0.0) {
            let response = reflectance(surface, view, to_sky);
            if (reaches(start, to_sky, 1e30, rng)) {
                let weight = select(picked.w / (picked.w + response.w), 1.0, alone);
                sum += response.rgb * n_dot_l * sky_light(to_sky) * weight / picked.w;
            }
        }
    }
    return sum;
}

// Light from the surroundings in a direction: a gradient from the ground
// colour straight down to the sky colour straight up.
fn surroundings(direction: vec3<f32>) -> vec3<f32> {
    return mix(trace.ground, trace.sky, direction.y * 0.5 + 0.5);
}

// Where a direction falls in the panorama: across and down, 0 to 1.
fn sky_place(direction: vec3<f32>) -> vec2<f32> {
    let around = atan2(direction.x, -direction.z) + trace.sky_map.y;
    return vec2<f32>(fract(around / (2.0 * PI) + 0.5), acos(clamp(direction.y, -1.0, 1.0)) / PI);
}

fn sky_pixel(x: i32, y: i32) -> vec3<f32> {
    let width = i32(trace.sky_size.x);
    let height = i32(trace.sky_size.y);
    // Round the back it joins up; at the poles it stops.
    let column = ((x % width) + width) % width;
    let row = clamp(y, 0, height - 1);
    return texel(sky_pixels, u32(row * width + column)).rgb;
}

// The panorama's light from a direction, blended between its pixels.
fn sky_light(direction: vec3<f32>) -> vec3<f32> {
    let place = sky_place(direction) * trace.sky_size.xy - 0.5;
    let base = floor(place);
    let part = place - base;
    let x = i32(base.x);
    let y = i32(base.y);
    let top = mix(sky_pixel(x, y), sky_pixel(x + 1, y), part.x);
    let bottom = mix(sky_pixel(x, y + 1), sky_pixel(x + 1, y + 1), part.x);
    return mix(top, bottom, part.y) * trace.sky_map.z;
}

// How likely a cell of the picking grid is, spread over the directions
// it covers at an angle `polar` from straight up.
fn sky_cell_density(cell: u32, polar: f32) -> f32 {
    var before = 0.0;
    if (cell > 0u) {
        before = texel(sky_pick, cell - 1u).x;
    }
    let chance = texel(sky_pick, cell).x - before;
    return chance * f32(PICK_ACROSS * PICK_DOWN) / (2.0 * PI * PI * max(sin(polar), 1e-4));
}

// How likely `sky_pick_direction` is to choose a direction.
fn sky_density(direction: vec3<f32>) -> f32 {
    let place = sky_place(direction);
    let column = min(u32(place.x * f32(PICK_ACROSS)), PICK_ACROSS - 1u);
    let row = min(u32(place.y * f32(PICK_DOWN)), PICK_DOWN - 1u);
    return sky_cell_density(row * PICK_ACROSS + column, place.y * PI);
}

// A direction chosen in proportion to the light the panorama sends from
// it, with how likely it was.
fn sky_pick_direction(rng: ptr<function, u32>) -> vec4<f32> {
    let pick = next_random(rng);
    var low = 0u;
    var high = PICK_ACROSS * PICK_DOWN - 1u;
    while (low < high) {
        let middle = (low + high) / 2u;
        if (texel(sky_pick, middle).x < pick) {
            low = middle + 1u;
        } else {
            high = middle;
        }
    }
    let across = (f32(low % PICK_ACROSS) + next_random(rng)) / f32(PICK_ACROSS);
    let polar = (f32(low / PICK_ACROSS) + next_random(rng)) / f32(PICK_DOWN) * PI;
    let around = (across - 0.5) * 2.0 * PI - trace.sky_map.y;
    let direction = vec3<f32>(sin(around) * sin(polar), cos(polar), -cos(around) * sin(polar));
    return vec4<f32>(direction, sky_cell_density(low, polar));
}

// ---------------------------------------------------------------------------

// The light arriving at the camera along a ray.
fn radiance(start: vec3<f32>, start_direction: vec3<f32>, rng: ptr<function, u32>) -> vec3<f32> {
    var origin = start;
    var direction = start_direction;
    var throughput = vec3<f32>(1.0);
    var result = vec3<f32>(0.0);
    var bounce = 0u;
    var passes = 0u;
    // How likely the surface was to send the path this way, and how far it
    // has come since.
    var density = 0.0;
    var travelled = 0.0;

    loop {
        let hit = intersect(origin, direction, 1e30, false);
        if (hit.triangle == NONE) {
            if (trace.sky_map.x > 0.5) {
                if (bounce > 0u) {
                    // This direction could also have been picked from the
                    // panorama at the last surface: share the credit.
                    let picked = sky_density(direction);
                    result += throughput * sky_light(direction) * density / (density + picked);
                } else if (trace.sky_map.w > 0.5) {
                    result += throughput * sky_light(direction);
                } else {
                    result += throughput * trace.background;
                }
            } else if (bounce == 0u) {
                result += throughput * trace.background;
            } else {
                result += throughput * surroundings(direction);
            }
            break;
        }
        let here = surface_at(hit, origin, direction);
        travelled += hit.distance;

        if (here.opacity < 1.0 && next_random(rng) >= here.opacity) {
            // Straight through a see-through surface.
            passes += 1u;
            if (passes > MAX_PASSES) {
                break;
            }
            origin = lifted(here.position, -here.geometric_normal);
            continue;
        }

        if (max(here.emission.x, max(here.emission.y, here.emission.z)) > 0.0) {
            var weight = 1.0;
            if (bounce > 0u && here.emitter_density > 0.0) {
                // This light could also have been picked directly from the
                // last surface. Share the credit so it is not counted twice.
                let facing = max(abs(dot(here.geometric_normal, direction)), 1e-6);
                let picked = here.emitter_density * travelled * travelled / facing;
                weight = density / (density + picked);
            }
            result += throughput * here.emission * weight;
        }
        let view = -direction;
        let last = bounce >= trace.max_bounces;
        result += throughput * direct(here, view, last, rng);
        if (last) {
            break;
        }

        let onward = scatter(here, view, rng);
        let response = reflectance(here, view, onward);
        if (response.w <= 1e-8 || dot(here.geometric_normal, onward) <= 0.0) {
            break;
        }
        throughput *= response.rgb * dot(here.normal, onward) / response.w;
        density = response.w;
        travelled = 0.0;
        origin = lifted(here.position, here.geometric_normal);
        direction = onward;
        bounce += 1u;

        // Paths that carry little light are ended at random, and those
        // that survive are counted for more, which keeps the average right.
        if (bounce >= 3u) {
            let keep = clamp(max(throughput.x, max(throughput.y, throughput.z)), 0.05, 1.0);
            if (next_random(rng) >= keep) {
                break;
            }
            throughput /= keep;
        }
    }
    return result;
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(position.xy);
    var rng = (pixel.x * 1973u + pixel.y * 9277u + trace.sample_index * 26699u + trace.seed * 104729u) | 1u;
    // Stir, so that neighbouring pixels and samples are unrelated.
    next_random(&rng);
    next_random(&rng);

    // Where in the pixel this path starts: anywhere for a picture, the
    // middle for the passes that describe what is there.
    var within = vec2<f32>(0.5);
    if (trace.mode == MODE_BEAUTY) {
        within = vec2<f32>(next_random(&rng), next_random(&rng));
    }
    let across = (vec2<f32>(pixel) + within) / trace.size * 2.0 - 1.0;
    let aim = trace.camera_right * (across.x * trace.extent.x) - trace.camera_up * (across.y * trace.extent.y);

    var origin = trace.camera_position;
    var direction = trace.camera_forward;
    if (trace.orthographic != 0u) {
        origin += aim;
    } else {
        direction = normalize(trace.camera_forward + aim);
        if (trace.lens_radius > 0.0 && trace.mode == MODE_BEAUTY) {
            // A real lens: start anywhere on its opening and head for the
            // point the pinhole ray would reach on the plane in focus.
            let focus = origin + (trace.camera_forward + aim) * trace.focus_distance;
            let radius = sqrt(next_random(&rng)) * trace.lens_radius;
            let angle = 2.0 * PI * next_random(&rng);
            origin += (trace.camera_right * cos(angle) / trace.lens_shape.x + trace.camera_up * sin(angle)) * radius;
            direction = normalize(focus - origin);
        }
    }

    if (trace.mode == MODE_BEAUTY) {
        var light_in = radiance(origin, direction, &rng);
        // A path that went wrong must not spoil the whole average.
        if (!(light_in.x >= 0.0 && light_in.y >= 0.0 && light_in.z >= 0.0) || max(light_in.x, max(light_in.y, light_in.z)) > 1e30) {
            light_in = vec3<f32>(0.0);
        }
        if (trace.sample_index == 0u) {
            return vec4<f32>(light_in, 1.0);
        }
        let before = textureLoad(average_so_far, vec2<i32>(pixel), 0).rgb;
        return vec4<f32>(mix(before, light_in, 1.0 / f32(trace.sample_index + 1u)), 1.0);
    }

    // Passes: the first surface the camera sees, skipping cut-outs.
    for (var passes = 0u; passes < MAX_PASSES; passes++) {
        let hit = intersect(origin, direction, 1e30, false);
        if (hit.triangle == NONE) {
            break;
        }
        let here = surface_at(hit, origin, direction);
        if (here.opacity <= 0.0) {
            origin = lifted(here.position, -here.geometric_normal);
            continue;
        }
        if (trace.mode == MODE_NORMAL_DEPTH) {
            let depth = dot(here.position - trace.camera_position, trace.camera_forward);
            return vec4<f32>(here.normal, depth);
        }
        if (trace.mode == MODE_ALBEDO) {
            return vec4<f32>(here.base, 1.0);
        }
        return vec4<f32>(f32(here.object), f32(here.material), f32(hit.triangle), 1.0);
    }
    if (trace.mode == MODE_IDS) {
        return vec4<f32>(-1.0, -1.0, -1.0, 0.0);
    }
    return vec4<f32>(0.0);
}
