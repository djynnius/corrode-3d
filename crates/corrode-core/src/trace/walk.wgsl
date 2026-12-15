// Finding what a ray hits by walking the tree of boxes in `nodes`. Added to
// trace.wgsl where the graphics device cannot do this itself.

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
