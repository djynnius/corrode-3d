//! A standing person as a simple proxy, and where the parts of a body are.
//!
//! Heights are fractions of stature, from the body segment proportions of
//! Drillis and Contini (1966), which are widely used in biomechanics.

use corrode_core::glam::Vec3;
use corrode_core::scene::{Mesh, Primitive};
use corrode_core::shapes;

/// Height of the eyes as a fraction of stature.
pub const EYE: f32 = 0.936;
pub const CHIN: f32 = 0.870;
pub const SHOULDER: f32 = 0.818;
pub const CHEST: f32 = 0.720;
/// The waist, about level with the elbows.
pub const WAIST: f32 = 0.580;
/// The hip joint and crotch.
pub const HIP: f32 = 0.530;
pub const MID_THIGH: f32 = 0.400;
pub const KNEE: f32 = 0.285;
/// Width across the shoulders as a fraction of stature.
pub const SHOULDER_WIDTH: f32 = 0.259;

/// Height used when a figure does not give one, in metres.
pub const DEFAULT_HEIGHT: f32 = 1.7;

/// Add a shape to a mesh, stretched to `size` and moved to `center`.
fn add(mesh: &mut Mesh, part: Mesh, center: Vec3, size: Vec3) {
    for mut primitive in part.primitives {
        for vertex in &mut primitive.vertices {
            let position = Vec3::from(vertex.position) * size + center;
            vertex.position = position.to_array();
            // Stretching a shape tilts its surfaces the opposite way.
            vertex.normal = (Vec3::from(vertex.normal) / size)
                .normalize_or_zero()
                .to_array();
        }
        mesh.primitives.push(Primitive {
            material: None,
            ..primitive
        });
    }
}

/// A standing figure `height` metres tall, with its feet around the origin
/// and facing along positive Z.
pub fn mesh(height: f32) -> Mesh {
    let mut mesh = Mesh {
        name: Some("figure".into()),
        primitives: Vec::new(),
    };
    let cube = || shapes::cuboid(1.0, 1.0, 1.0);
    // Sizes and positions as fractions of stature.
    let mut part = |shape: Mesh, center: [f32; 3], size: [f32; 3]| {
        add(
            &mut mesh,
            shape,
            Vec3::from(center) * height,
            Vec3::from(size) * height,
        );
    };

    // Head, with a nose to show which way it faces.
    part(
        shapes::sphere(0.5, 24),
        [0.0, 0.935, 0.0],
        [0.090, 0.130, 0.110],
    );
    part(cube(), [0.0, 0.925, 0.058], [0.014, 0.022, 0.016]);
    part(cube(), [0.0, 0.845, 0.0], [0.055, 0.060, 0.055]);
    // Trunk from the hips to the shoulders.
    part(cube(), [0.0, 0.675, 0.0], [0.210, 0.290, 0.110]);
    for side in [-1.0, 1.0] {
        // Arm, hanging.
        part(cube(), [side * 0.129, 0.635, 0.0], [0.045, 0.350, 0.055]);
        // Leg and foot.
        part(cube(), [side * 0.055, 0.285, 0.0], [0.080, 0.490, 0.085]);
        part(cube(), [side * 0.055, 0.020, 0.030], [0.080, 0.040, 0.150]);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stands_on_the_floor_and_is_as_tall_as_asked() {
        for height in [1.2_f32, 1.7, 2.0] {
            let mesh = mesh(height);
            let ys = mesh
                .primitives
                .iter()
                .flat_map(|primitive| &primitive.vertices)
                .map(|vertex| vertex.position[1]);
            let (low, high) = ys.fold((f32::MAX, f32::MIN), |(low, high), y| {
                (low.min(y), high.max(y))
            });
            assert!(low.abs() < 1e-5, "{low}");
            assert!((high - height).abs() < 1e-4, "{high}");
        }
    }

    #[test]
    fn is_as_wide_as_its_shoulders() {
        let mesh = mesh(1.0);
        let widest = mesh
            .primitives
            .iter()
            .flat_map(|primitive| &primitive.vertices)
            .map(|vertex| vertex.position[0].abs())
            .fold(0.0, f32::max);
        assert!((widest * 2.0 - 0.303).abs() < 1e-3, "{widest}");
    }
}
