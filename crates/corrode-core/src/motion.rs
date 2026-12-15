//! Motion vectors: how far, in pixels, what is seen through each pixel
//! moves across the picture by a later moment.

use glam::{Mat4, Vec2, Vec3};

use crate::scene::{Projection, Scene, View};

/// Where a point in the world falls in a picture, in pixels from its top
/// left corner.
fn pixel_of(view: &View, point: Vec3, (width, height): (u32, u32)) -> Option<Vec2> {
    let aspect = width as f32 / height as f32;
    let seen = view.rotation.inverse() * (point - view.position);
    let across = match view.projection {
        Projection::Perspective { yfov, .. } => {
            let half = (yfov * 0.5).tan();
            if seen.z >= -1e-6 {
                return None;
            }
            Vec2::new(
                seen.x / (-seen.z * half * aspect),
                seen.y / (-seen.z * half),
            )
        }
        Projection::Orthographic { ymag, .. } => Vec2::new(seen.x / (ymag * aspect), seen.y / ymag),
    };
    Some(Vec2::new(
        (across.x + 1.0) * 0.5 * width as f32,
        (1.0 - across.y) * 0.5 * height as f32,
    ))
}

/// For each pixel, how far across and down the picture the surface seen
/// through it has moved by a later moment, in pixels: two values a pixel,
/// row by row from the top. Zero where nothing is seen.
///
/// `depth` holds, as every fourth value, the distance of that surface
/// along the way the camera looks, and `ids` as every fourth value from
/// the first the scene node it belongs to (negative for none): the
/// [`crate::trace::Pass::NormalAndDepth`] and [`crate::trace::Pass::Ids`]
/// passes. Each thing is taken to move as its node moves, in one piece.
pub fn vectors(
    depth: &[f32],
    ids: &[f32],
    size: (u32, u32),
    (scene, view): (&Scene, &View),
    (later_scene, later_view): (&Scene, &View),
) -> Vec<f32> {
    let (width, height) = size;
    let aspect = width as f32 / height as f32;
    let now = scene.world_matrices();
    let later = later_scene.world_matrices();
    // What carries a point on each node from now to later.
    let carried: Vec<Mat4> = now
        .iter()
        .enumerate()
        .map(|(node, matrix)| {
            later
                .get(node)
                .map_or(Mat4::IDENTITY, |later| *later * matrix.inverse())
        })
        .collect();
    let (right, up, forward) = (
        view.rotation * Vec3::X,
        view.rotation * Vec3::Y,
        view.rotation * Vec3::NEG_Z,
    );
    let mut vectors = Vec::with_capacity((width * height * 2) as usize);
    for y in 0..height {
        for x in 0..width {
            let at = ((y * width + x) * 4) as usize;
            let node = ids[at];
            let moved = (node >= 0.0)
                .then(|| carried.get(node as usize))
                .flatten()
                .and_then(|carried| {
                    let middle = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let across = Vec2::new(
                        middle.x / width as f32 * 2.0 - 1.0,
                        1.0 - middle.y / height as f32 * 2.0,
                    );
                    let distance = depth[at + 3];
                    let point = match view.projection {
                        Projection::Perspective { yfov, .. } => {
                            let half = (yfov * 0.5).tan();
                            let aim = right * (across.x * half * aspect) + up * (across.y * half);
                            view.position + (forward + aim) * distance
                        }
                        Projection::Orthographic { ymag, .. } => {
                            view.position
                                + right * (across.x * ymag * aspect)
                                + up * (across.y * ymag)
                                + forward * distance
                        }
                    };
                    let then = pixel_of(later_view, carried.transform_point3(point), size)?;
                    Some(then - middle)
                })
                .unwrap_or(Vec2::ZERO);
            vectors.extend([moved.x, moved.y]);
        }
    }
    vectors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Transform;
    use crate::shapes;
    use glam::Quat;

    /// A scene with one thing in it, two metres ahead of a camera at the
    /// origin, and the passes a renderer would give for a picture that
    /// thing fills.
    fn seen(size: (u32, u32), projection: Projection) -> (Scene, View, Vec<f32>, Vec<f32>) {
        let mut scene = Scene::default();
        let node = scene.add_mesh(
            shapes::plane(1.0, 1.0),
            Transform::from_translation(Vec3::new(0.0, 0.0, -2.0)),
        );
        let view = View {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            projection,
            lens: None,
        };
        let count = (size.0 * size.1) as usize;
        let depth = [0.0, 0.0, 1.0, 2.0].repeat(count);
        let ids = [node as f32, 0.0, 0.0, 1.0].repeat(count);
        (scene, view, depth, ids)
    }

    const LENS: Projection = Projection::Perspective {
        yfov: std::f32::consts::FRAC_PI_2,
        znear: 0.1,
    };

    #[test]
    fn nothing_moves_when_nothing_changes() {
        let (scene, view, depth, mut ids) = seen((8, 4), LENS);
        // One pixel sees nothing.
        ids[0] = -1.0;
        let vectors = vectors(&depth, &ids, (8, 4), (&scene, &view), (&scene, &view));
        assert_eq!(vectors.len(), 8 * 4 * 2);
        assert!(
            vectors.iter().all(|value| value.abs() < 1e-4),
            "{vectors:?}"
        );
    }

    #[test]
    fn a_thing_that_moves_crosses_as_many_pixels_as_the_lens_makes_of_it() {
        let size = (200, 100);
        let (scene, view, depth, ids) = seen(size, LENS);
        // Half a metre to the right and a quarter up, two metres away.
        // The picture is four metres high and eight wide there.
        let mut later = scene.clone();
        later.nodes[0].transform.translation += Vec3::new(0.5, 0.25, 0.0);
        let vectors = vectors(&depth, &ids, size, (&scene, &view), (&later, &view));
        for pair in vectors.as_chunks::<2>().0 {
            assert!((pair[0] - 0.5 / 8.0 * 200.0).abs() < 1e-2, "{pair:?}");
            assert!((pair[1] + 0.25 / 4.0 * 100.0).abs() < 1e-2, "{pair:?}");
        }

        // Coming closer, it spreads out from the middle of the picture.
        let mut nearer = scene.clone();
        nearer.nodes[0].transform.translation.z = -1.0;
        let vectors = super::vectors(&depth, &ids, size, (&scene, &view), (&nearer, &view));
        let at = |x: u32, y: u32| {
            let index = ((y * 200 + x) * 2) as usize;
            (vectors[index], vectors[index + 1])
        };
        assert!(at(150, 50).0 > 10.0 && at(49, 50).0 < -10.0);
        assert!(at(100, 80).1 > 5.0 && at(100, 20).1 < -5.0);
        // Twice as close is twice as far from the middle.
        assert!((at(150, 50).0 - 50.5).abs() < 1e-2);
    }

    #[test]
    fn a_camera_that_moves_makes_still_things_move_the_other_way() {
        let size = (200, 100);
        let (scene, view, depth, ids) = seen(size, LENS);
        // Trucking right by half a metre slides everything left.
        let mut trucked = view;
        trucked.position.x += 0.5;
        let vectors = vectors(&depth, &ids, size, (&scene, &view), (&scene, &trucked));
        assert!((vectors[0] + 12.5).abs() < 1e-2 && vectors[1].abs() < 1e-3);

        // Panning left by a tenth of a radian slides the middle right by
        // the tangent of that, as a share of the half-width.
        let mut panned = view;
        panned.rotation = Quat::from_rotation_y(0.1);
        let vectors = super::vectors(&depth, &ids, size, (&scene, &view), (&scene, &panned));
        let middle = ((50 * 200 + 100) * 2) as usize;
        let expected = 0.1f32.tan() / 2.0 * 100.0;
        assert!(
            (vectors[middle] - expected).abs() < 0.3,
            "{} {expected}",
            vectors[middle]
        );

        // Without perspective, distance does not come into it.
        let flat = Projection::Orthographic {
            ymag: 2.0,
            znear: 0.1,
            zfar: 100.0,
        };
        let (scene, view, depth, ids) = seen(size, flat);
        let mut later = scene.clone();
        later.nodes[0].transform.translation += Vec3::new(1.0, 0.0, -5.0);
        let vectors = super::vectors(&depth, &ids, size, (&scene, &view), (&later, &view));
        assert!((vectors[0] - 25.0).abs() < 1e-2, "{}", vectors[0]);
    }
}
