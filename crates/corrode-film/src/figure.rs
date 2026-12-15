//! A person as a simple jointed proxy, the poses it can take, and where
//! the parts of a body are.
//!
//! Heights are fractions of stature, from the body segment proportions of
//! Drillis and Contini (1966), which are widely used in biomechanics.

use corrode_core::glam::{Quat, Vec3};
use corrode_core::scene::{Mesh, Primitive};
use corrode_core::shapes;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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

/// How a figure holds itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PoseName {
    #[default]
    Standing,
    /// On a seat at knee height, hands on the thighs.
    Sitting,
    /// Sitting with the forearms forward, as at a table or a wheel.
    SeatedAtTable,
    /// In mid stride. Along a path the legs keep step with the ground.
    Walking,
    Running,
    /// Squatting on the heels, leaning forward.
    Crouching,
    /// On both knees, upright.
    Kneeling,
    /// Flat on the back, head away from the way the figure faces.
    Lying,
}

impl PoseName {
    /// Length of one step as a fraction of stature, for poses that step.
    pub fn step(self) -> Option<f32> {
        match self {
            Self::Walking => Some(0.41),
            Self::Running => Some(0.70),
            _ => None,
        }
    }
}

/// The angles of a pose, in degrees. Legs and arms are left then right.
struct Angles {
    /// The trunk tipped forward from the hips.
    lean: f32,
    /// Thighs raised forward.
    hip: [f32; 2],
    /// Shins folded back.
    knee: [f32; 2],
    /// Upper arms raised forward.
    shoulder: [f32; 2],
    /// Forearms folded up.
    elbow: [f32; 2],
}

fn angles(pose: PoseName, phase: f32) -> Angles {
    let both = |value: f32| [value, value];
    // A stride: each leg swings forward with its knee bent and back with
    // it straight, half a cycle from the other, and the arms swing
    // against the legs.
    let stride = |swing: f32, knee: (f32, f32), lean: f32, elbow: f32| {
        let turn = phase * std::f32::consts::TAU;
        let leg = |turn: f32| (swing * turn.sin(), knee.0 + knee.1 * turn.cos().max(0.0));
        let (left, right) = (leg(turn), leg(turn + std::f32::consts::PI));
        Angles {
            lean,
            hip: [left.0, right.0],
            knee: [left.1, right.1],
            shoulder: [right.0 * 0.8, left.0 * 0.8],
            elbow: both(elbow),
        }
    };
    match pose {
        PoseName::Standing | PoseName::Lying => Angles {
            lean: 0.0,
            hip: both(0.0),
            knee: both(0.0),
            shoulder: both(0.0),
            elbow: both(0.0),
        },
        PoseName::Sitting => Angles {
            lean: 0.0,
            hip: both(90.0),
            knee: both(90.0),
            shoulder: both(25.0),
            elbow: both(60.0),
        },
        PoseName::SeatedAtTable => Angles {
            lean: 5.0,
            hip: both(90.0),
            knee: both(90.0),
            shoulder: both(40.0),
            elbow: both(55.0),
        },
        PoseName::Walking => stride(25.0, (5.0, 40.0), 3.0, 15.0),
        PoseName::Running => stride(40.0, (15.0, 70.0), 10.0, 85.0),
        PoseName::Crouching => Angles {
            lean: 30.0,
            hip: both(110.0),
            knee: both(140.0),
            shoulder: both(45.0),
            elbow: both(30.0),
        },
        PoseName::Kneeling => Angles {
            lean: 0.0,
            hip: both(0.0),
            knee: both(90.0),
            shoulder: both(0.0),
            elbow: both(0.0),
        },
    }
}

/// A figure in a pose.
#[derive(Clone, Debug)]
pub struct Figure {
    /// Around the origin, facing along positive Z, resting on the ground.
    pub mesh: Mesh,
    /// Height of the hip joints above the ground, in metres.
    pub hip_rise: f32,
    /// How far the trunk tips forward, in radians.
    pub lean: f32,
    /// Where the eyes are, relative to where the figure stands.
    pub eye: Vec3,
    /// Whether the trunk is upright, so that the figure is still framed
    /// by the parts of its body. A lying figure is framed as a thing.
    pub upright: bool,
}

impl Figure {
    /// Where a part of the body is, relative to where the figure stands,
    /// given the part's height on a standing figure as a fraction of
    /// stature. Above the hips it follows the trunk; below, the legs are
    /// taken to run straight from the hips to the ground.
    pub fn part(&self, height: f32, fraction: f32) -> Vec3 {
        if fraction >= HIP {
            let along = (fraction - HIP) * height;
            Vec3::new(
                0.0,
                self.hip_rise + along * self.lean.cos(),
                along * self.lean.sin(),
            )
        } else {
            Vec3::Y * self.hip_rise * (fraction / HIP)
        }
    }
}

/// Add a shape to a mesh, stretched to `size`, turned, and moved to
/// `center`.
fn add(mesh: &mut Mesh, part: Mesh, center: Vec3, size: Vec3, turn: Quat) {
    for mut primitive in part.primitives {
        for vertex in &mut primitive.vertices {
            let position = turn * (Vec3::from(vertex.position) * size) + center;
            vertex.position = position.to_array();
            // Stretching a shape tilts its surfaces the opposite way.
            vertex.normal =
                (turn * (Vec3::from(vertex.normal) / size).normalize_or_zero()).to_array();
        }
        mesh.primitives.push(Primitive {
            material: None,
            ..primitive
        });
    }
}

/// A turn that tips something hanging straight down forward by an angle.
fn forward(degrees: f32) -> Quat {
    Quat::from_rotation_x(-degrees.to_radians())
}

/// Add a part given in fractions of stature.
fn put(mesh: &mut Mesh, height: f32, shape: Mesh, center: Vec3, size: [f32; 3], turn: Quat) {
    add(
        mesh,
        shape,
        center * height,
        Vec3::from(size) * height,
        turn,
    );
}

/// Add a limb segment hanging from `joint`, tipped forward. Gives its far
/// end.
fn segment(
    mesh: &mut Mesh,
    height: f32,
    joint: Vec3,
    degrees: f32,
    length: f32,
    size: [f32; 2],
) -> Vec3 {
    let turn = forward(degrees);
    let end = joint + turn * Vec3::NEG_Y * length;
    let cube = shapes::cuboid(1.0, 1.0, 1.0);
    put(
        mesh,
        height,
        cube,
        (joint + end) * 0.5,
        [size[0], length, size[1]],
        turn,
    );
    end
}

/// A figure `height` metres tall in a pose. `phase` is how far through a
/// stride a walking or running figure is, from 0 to 1.
pub fn posed(height: f32, pose: PoseName, phase: f32) -> Figure {
    let angles = angles(pose, phase);
    let mut built = Mesh {
        name: Some("figure".into()),
        primitives: Vec::new(),
    };
    let cube = || shapes::cuboid(1.0, 1.0, 1.0);
    // Everything is built around the hip joints, in fractions of stature,
    // and set on the ground afterwards.
    let mesh = &mut built;
    for (index, side) in [-1.0_f32, 1.0].into_iter().enumerate() {
        // Thigh, shin and foot.
        let hip = Vec3::new(side * 0.055, 0.0, 0.0);
        let knee = segment(
            mesh,
            height,
            hip,
            angles.hip[index],
            HIP - KNEE,
            [0.080, 0.085],
        );
        let shin = angles.hip[index] - angles.knee[index];
        let ankle = segment(mesh, height, knee, shin, KNEE - 0.040, [0.080, 0.085]);
        // A foot stays flat on the ground until the shin is nearly level,
        // as when kneeling: then it lies along the shin, instep down.
        let (center, turn) = if shin.abs() > 60.0 {
            let along = forward(shin);
            (
                ankle + along * Vec3::new(0.0, -0.075, 0.0),
                along * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            )
        } else {
            (ankle + Vec3::new(0.0, -0.020, 0.030), Quat::IDENTITY)
        };
        put(mesh, height, cube(), center, [0.080, 0.040, 0.150], turn);
    }

    // The trunk and all that it carries tips forward from the hips.
    let lean = Quat::from_rotation_x(angles.lean.to_radians());
    let carried = |x: f32, y: f32, z: f32| lean * Vec3::new(x, y, z);
    put(
        mesh,
        height,
        cube(),
        carried(0.0, 0.145, 0.0),
        [0.210, 0.290, 0.110],
        lean,
    );
    put(
        mesh,
        height,
        cube(),
        carried(0.0, 0.315, 0.0),
        [0.055, 0.060, 0.055],
        lean,
    );
    // Head, with a nose to show which way it faces.
    put(
        mesh,
        height,
        shapes::sphere(0.5, 24),
        carried(0.0, 0.405, 0.0),
        [0.090, 0.130, 0.110],
        lean,
    );
    put(
        mesh,
        height,
        cube(),
        carried(0.0, 0.395, 0.058),
        [0.014, 0.022, 0.016],
        lean,
    );
    for (index, side) in [-1.0_f32, 1.0].into_iter().enumerate() {
        let shoulder = carried(side * 0.129, 0.280, 0.0);
        let raised = angles.shoulder[index] - angles.lean;
        let elbow = segment(mesh, height, shoulder, raised, 0.175, [0.045, 0.055]);
        segment(
            mesh,
            height,
            elbow,
            raised + angles.elbow[index],
            0.175,
            [0.045, 0.055],
        );
    }

    // Lying is standing, laid on its back.
    let upright = pose != PoseName::Lying;
    let lay = if upright {
        Quat::IDENTITY
    } else {
        Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)
    };
    let mut lowest = f32::MAX;
    for vertex in mesh
        .primitives
        .iter_mut()
        .flat_map(|part| &mut part.vertices)
    {
        vertex.position = (lay * Vec3::from(vertex.position)).to_array();
        vertex.normal = (lay * Vec3::from(vertex.normal)).to_array();
        lowest = lowest.min(vertex.position[1]);
    }
    for vertex in mesh
        .primitives
        .iter_mut()
        .flat_map(|part| &mut part.vertices)
    {
        vertex.position[1] -= lowest;
    }
    let hip_rise = -lowest;
    let eye = lay * (carried(0.0, EYE - HIP, 0.0) * height) + Vec3::Y * hip_rise;
    Figure {
        mesh: built,
        hip_rise,
        lean: angles.lean.to_radians(),
        eye,
        upright,
    }
}

/// A standing figure `height` metres tall, with its feet around the origin
/// and facing along positive Z.
pub fn mesh(height: f32) -> Mesh {
    posed(height, PoseName::Standing, 0.0).mesh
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

    fn extent(mesh: &Mesh) -> (Vec3, Vec3) {
        mesh.primitives
            .iter()
            .flat_map(|primitive| &primitive.vertices)
            .map(|vertex| Vec3::from(vertex.position))
            .fold((Vec3::MAX, Vec3::MIN), |(low, high), point| {
                (low.min(point), high.max(point))
            })
    }

    const ALL: [PoseName; 8] = [
        PoseName::Standing,
        PoseName::Sitting,
        PoseName::SeatedAtTable,
        PoseName::Walking,
        PoseName::Running,
        PoseName::Crouching,
        PoseName::Kneeling,
        PoseName::Lying,
    ];

    #[test]
    fn every_pose_rests_on_the_ground_with_sound_surfaces() {
        for pose in ALL {
            for phase in [0.0, 0.2, 0.5, 0.9] {
                let figure = posed(1.7, pose, phase);
                let (low, high) = extent(&figure.mesh);
                assert!(low.y.abs() < 1e-5, "{pose:?} {low}");
                assert!(high.y <= 1.7 + 1e-3, "{pose:?} {high}");
                for vertex in figure
                    .mesh
                    .primitives
                    .iter()
                    .flat_map(|part| &part.vertices)
                {
                    let normal = Vec3::from(vertex.normal);
                    assert!((normal.length() - 1.0).abs() < 1e-3, "{pose:?} {normal}");
                }
            }
        }
    }

    #[test]
    fn poses_put_the_body_where_people_are() {
        let height = 1.7;
        let top = |pose| extent(&posed(height, pose, 0.0).mesh).1.y;
        // Standing is as before, and the eyes are where they should be.
        let standing = posed(height, PoseName::Standing, 0.0);
        assert!((standing.hip_rise - HIP * height).abs() < 1e-4);
        assert!((standing.eye - Vec3::new(0.0, EYE * height, 0.0)).length() < 1e-4);
        assert!((standing.part(height, CHEST).y - CHEST * height).abs() < 1e-4);
        assert!((standing.part(height, KNEE).y - KNEE * height).abs() < 1e-4);

        // Sitting: the hips are at knee height, on a seat about 48 cm up,
        // and the head about 1.3 m; the knees are out in front.
        let sitting = posed(height, PoseName::Sitting, 0.0);
        assert!(
            (sitting.hip_rise - KNEE * height).abs() < 0.01,
            "{}",
            sitting.hip_rise
        );
        assert!(
            (top(PoseName::Sitting) - 1.29).abs() < 0.03,
            "{}",
            top(PoseName::Sitting)
        );
        let (_, front) = extent(&sitting.mesh);
        assert!(front.z > 0.4, "{front}");
        assert!((sitting.eye.y - (sitting.hip_rise + (EYE - HIP) * height)).abs() < 1e-4);

        // Kneeling takes off the shins; crouching is lower still, and
        // forward.
        assert!((top(PoseName::Kneeling) - (1.0 - KNEE + 0.0425) * height).abs() < 0.02);
        let crouching = posed(height, PoseName::Crouching, 0.0);
        assert!(
            top(PoseName::Crouching) < 1.05,
            "{}",
            top(PoseName::Crouching)
        );
        assert!(crouching.eye.z > 0.2 && crouching.lean > 0.5);
        assert!(crouching.part(height, EYE).distance(crouching.eye) < 1e-4);

        // Lying is as long as the figure is tall and a foot high, face
        // up, with the hips where it stood and the head away from the
        // way it faces.
        let lying = posed(height, PoseName::Lying, 0.0);
        let (low, high) = extent(&lying.mesh);
        assert!(!lying.upright);
        assert!(
            high.y < 0.3 && (high.z - low.z - height).abs() < 0.05,
            "{low} {high}"
        );
        assert!(lying.eye.z < -0.6 && lying.eye.y < 0.2, "{}", lying.eye);
    }

    #[test]
    fn a_stride_swings_the_legs_in_turn() {
        let height = 1.7;
        // Where the feet are, front to back: the two feet are the parts
        // whose lowest point is on or near the ground.
        let reach = |pose, phase| {
            let figure = posed(height, pose, phase);
            let (low, high) = extent(&figure.mesh);
            (low.z, high.z, high.y)
        };
        // At the quarters of a walk the legs are spread a step apart (0.7 m
        // between the ankles, and a foot's length more)...
        let (back, front, _) = reach(PoseName::Walking, 0.25);
        let stride = front - back;
        assert!(stride > 0.8 && stride < 1.05, "{stride}");
        // ...and in between they pass each other.
        let (back, front, tall) = reach(PoseName::Walking, 0.0);
        assert!(front - back < 0.6, "{}", front - back);
        // The head rises as they pass and dips when they are spread.
        assert!(tall > reach(PoseName::Walking, 0.25).2);
        // Half a stride on is the same with the legs changed over.
        let mirror = reach(PoseName::Walking, 0.75);
        let quarter = reach(PoseName::Walking, 0.25);
        assert!((mirror.0 - quarter.0).abs() < 1e-4 && (mirror.1 - quarter.1).abs() < 1e-4);
        // Running reaches further and leans into it.
        let (back, front, _) = reach(PoseName::Running, 0.25);
        assert!(front - back > stride);
        assert!(posed(height, PoseName::Running, 0.25).lean > 0.1);
        assert_eq!(PoseName::Walking.step(), Some(0.41));
        assert_eq!(PoseName::Sitting.step(), None);
    }
}
