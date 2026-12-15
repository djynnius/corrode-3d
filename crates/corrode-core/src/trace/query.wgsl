// Finding what a ray hits with the graphics device's own ray tracing. Added
// to trace.wgsl in place of walk.wgsl, and gives the same answers.

@group(0) @binding(9) var world: acceleration_structure;

// See walk.wgsl.
fn intersect(origin: vec3<f32>, direction: vec3<f32>, reach: f32, any_hit: bool) -> Hit {
    var query: ray_query;
    // Treat everything as solid: what is see-through is settled by the
    // caller. Stop at the first thing found if any will do.
    let flags = 1u | select(0u, 4u, any_hit);
    rayQueryInitialize(&query, world, RayDesc(flags, 0xffu, 0.0, reach, origin, direction));
    while (rayQueryProceed(&query)) {}
    let found = rayQueryGetCommittedIntersection(&query);
    if (found.kind == RAY_QUERY_INTERSECTION_NONE) {
        return Hit(reach, NONE, 0.0, 0.0);
    }
    return Hit(found.t, found.primitive_index, found.barycentrics.x, found.barycentrics.y);
}
