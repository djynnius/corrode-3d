//! Simple built-in shapes, used as proxies for sets and props.

use std::f32::consts::{PI, TAU};

use crate::scene::{Mesh, Primitive, Vertex};

impl Mesh {
    /// Use one material for the whole mesh.
    pub fn with_material(mut self, material: usize) -> Self {
        for primitive in &mut self.primitives {
            primitive.material = Some(material);
        }
        self
    }

    fn single(name: &str, vertices: Vec<Vertex>, indices: Vec<u32>) -> Self {
        Self {
            name: Some(name.into()),
            primitives: vec![Primitive {
                vertices,
                indices,
                material: None,
            }],
        }
    }
}

/// A flat rectangle on the ground, facing up, centred on the origin.
/// `width` runs along X and `depth` along Z, in metres.
pub fn plane(width: f32, depth: f32) -> Mesh {
    let (x, z) = (width * 0.5, depth * 0.5);
    let up = [0.0, 1.0, 0.0];
    let vertices = vec![
        Vertex::new([-x, 0.0, -z], up, [0.0, 0.0]),
        Vertex::new([-x, 0.0, z], up, [0.0, 1.0]),
        Vertex::new([x, 0.0, z], up, [1.0, 1.0]),
        Vertex::new([x, 0.0, -z], up, [1.0, 0.0]),
    ];
    Mesh::single("plane", vertices, vec![0, 1, 2, 0, 2, 3])
}

/// A box centred on the origin. `width` runs along X, `height` along Y and
/// `depth` along Z, in metres.
pub fn cuboid(width: f32, height: f32, depth: f32) -> Mesh {
    let half = [width * 0.5, height * 0.5, depth * 0.5];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);

    // Each face is described by the axis it faces along and the two axes
    // that span it, chosen so the corners run counter-clockwise from outside.
    for (axis, sign) in [
        (0, 1.0),
        (0, -1.0),
        (1, 1.0),
        (1, -1.0),
        (2, 1.0),
        (2, -1.0),
    ] {
        let (u_axis, v_axis) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut normal = [0.0; 3];
        normal[axis] = sign;

        let base = vertices.len() as u32;
        for (u, v) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let mut position = [0.0; 3];
            position[axis] = sign * half[axis];
            // Flipping one spanning axis on the negative faces keeps the
            // winding counter-clockwise.
            position[u_axis] = u * sign * half[u_axis];
            position[v_axis] = v * half[v_axis];
            vertices.push(Vertex::new(
                position,
                normal,
                [u * 0.5 + 0.5, 0.5 - v * 0.5],
            ));
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    Mesh::single("cuboid", vertices, indices)
}

/// A sphere centred on the origin, with `segments` divisions around the
/// equator (at least 3).
pub fn sphere(radius: f32, segments: u32) -> Mesh {
    let around = segments.max(3);
    let rings = (around / 2).max(2);
    let mut vertices = Vec::with_capacity(((around + 1) * (rings + 1)) as usize);
    let mut indices = Vec::with_capacity((around * rings * 6) as usize);

    for ring in 0..=rings {
        let v = ring as f32 / rings as f32;
        let polar = v * PI;
        for step in 0..=around {
            let u = step as f32 / around as f32;
            let azimuth = u * TAU;
            let normal = [
                polar.sin() * azimuth.sin(),
                polar.cos(),
                polar.sin() * azimuth.cos(),
            ];
            vertices.push(Vertex::new(
                [normal[0] * radius, normal[1] * radius, normal[2] * radius],
                normal,
                [u, v],
            ));
        }
    }
    for ring in 0..rings {
        for step in 0..around {
            let a = ring * (around + 1) + step;
            let b = a + around + 1;
            // The top and bottom rings are fans of single triangles.
            if ring != 0 {
                indices.extend([a, b, a + 1]);
            }
            if ring != rings - 1 {
                indices.extend([a + 1, b, b + 1]);
            }
        }
    }
    Mesh::single("sphere", vertices, indices)
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;

    /// Every triangle should face away from the middle of a closed shape.
    fn assert_faces_outward(mesh: &Mesh) {
        let primitive = &mesh.primitives[0];
        for triangle in primitive.indices.as_chunks::<3>().0.iter() {
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]]
                .map(|index| Vec3::from(primitive.vertices[index as usize].position));
            let face = (b - a).cross(c - a);
            assert!(face.length() > 1e-9, "degenerate triangle");
            assert!(face.dot(a + b + c) > 0.0, "triangle faces inward");
        }
    }

    fn assert_normals_match_faces(mesh: &Mesh) {
        let primitive = &mesh.primitives[0];
        for triangle in primitive.indices.as_chunks::<3>().0.iter() {
            let corners = [triangle[0], triangle[1], triangle[2]]
                .map(|index| primitive.vertices[index as usize]);
            let [a, b, c] = corners.map(|vertex| Vec3::from(vertex.position));
            let face = (b - a).cross(c - a).normalize();
            for vertex in corners {
                assert!(face.dot(Vec3::from(vertex.normal)) > 0.5);
            }
        }
    }

    #[test]
    fn plane_faces_up() {
        let mesh = plane(2.0, 4.0);
        assert_normals_match_faces(&mesh);
        assert_eq!(mesh.primitives[0].indices.len(), 6);
    }

    #[test]
    fn cuboid_is_closed_and_faces_outward() {
        let mesh = cuboid(1.0, 2.0, 3.0);
        assert_eq!(mesh.primitives[0].vertices.len(), 24);
        assert_eq!(mesh.primitives[0].indices.len(), 36);
        assert_faces_outward(&mesh);
        assert_normals_match_faces(&mesh);
    }

    #[test]
    fn sphere_faces_outward_and_has_the_right_radius() {
        let mesh = sphere(2.0, 16);
        assert_faces_outward(&mesh);
        assert_normals_match_faces(&mesh);
        for vertex in &mesh.primitives[0].vertices {
            assert!((Vec3::from(vertex.position).length() - 2.0).abs() < 1e-5);
        }
        // 16 around and 8 rings: two fans of 16 and six bands of 32.
        assert_eq!(mesh.primitives[0].indices.len() / 3, 16 * 2 + 6 * 32);
    }
}
