//! What a camera is mounted on, and what that can and cannot do.

use corrode_core::glam::{Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::stage::Stage;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RigType {
    /// Sticks: the camera turns but stays where it is.
    Tripod,
    /// A dolly on straight, level track.
    Dolly,
    /// A crane or jib: the camera stays within reach of the arm.
    Crane,
    /// On the operator's shoulder: free to move at walking pace, and
    /// never quite still.
    Handheld,
    /// A drone: free to move, fast.
    Drone,
}

impl RigType {
    fn name(self) -> &'static str {
        match self {
            Self::Tripod => "tripod",
            Self::Dolly => "dolly",
            Self::Crane => "crane",
            Self::Handheld => "handheld",
            Self::Drone => "drone",
        }
    }
}

/// What a shot's camera is mounted on. The shot is checked against what
/// the rig can do, and anything it cannot is reported as a problem.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RigSpec {
    #[serde(rename = "type")]
    pub kind: RigType,
    /// Dolly: metres of track there are. Default 10.
    #[serde(default)]
    pub track_m: Option<f32>,
    /// Crane: how far the arm reaches from its pivot. Default 4.
    #[serde(default)]
    pub arm_m: Option<f32>,
    /// Crane: where the arm's pivot is. Left out, the move only has to
    /// fit within the arm's reach of some pivot.
    #[serde(default)]
    pub base: Option<[f32; 3]>,
    /// The fastest the camera may travel, in metres a second. Defaults:
    /// dolly 2, crane 2, handheld 3, drone 15.
    #[serde(default)]
    pub max_speed: Option<f32>,
    /// The lowest the lens may be above the ground, in metres.
    #[serde(default)]
    pub min_height: Option<f32>,
    /// The highest the lens may be above the ground, in metres.
    #[serde(default)]
    pub max_height: Option<f32>,
    /// Handheld: how unsteady the operator is. 1 is a careful operator
    /// standing still, 0 none at all, 3 running. Default 1.
    #[serde(default)]
    pub shake: Option<f32>,
}

impl RigSpec {
    /// What is wrong with the description itself.
    pub fn problem(&self) -> Option<String> {
        let name = self.kind.name();
        let only = |given: bool, field: &str, kind: RigType| {
            (given && self.kind != kind)
                .then(|| format!("\"{field}\" is for a {}, not a {name}", kind.name()))
        };
        if let Some(problem) = only(self.track_m.is_some(), "track_m", RigType::Dolly)
            .or_else(|| only(self.arm_m.is_some(), "arm_m", RigType::Crane))
            .or_else(|| only(self.base.is_some(), "base", RigType::Crane))
            .or_else(|| only(self.shake.is_some(), "shake", RigType::Handheld))
        {
            return Some(problem);
        }
        if self.kind == RigType::Tripod && self.max_speed.is_some() {
            return Some("a tripod does not travel, so it has no \"max_speed\"".into());
        }
        for (field, value) in [
            ("track_m", self.track_m),
            ("arm_m", self.arm_m),
            ("max_speed", self.max_speed),
            ("max_height", self.max_height),
        ] {
            if value.is_some_and(|value| !(value > 0.0 && value.is_finite())) {
                return Some(format!("\"{field}\" must be greater than 0"));
            }
        }
        if self
            .min_height
            .is_some_and(|value| !(value >= 0.0 && value.is_finite()))
        {
            return Some("\"min_height\" must be 0 or more".into());
        }
        let (low, high) = self.heights();
        if low > high {
            return Some(format!(
                "\"min_height\" ({low}) is above \"max_height\" ({high})"
            ));
        }
        if self
            .shake
            .is_some_and(|shake| !(0.0..=3.0).contains(&shake))
        {
            return Some("\"shake\" must be from 0 to 3".into());
        }
        None
    }

    /// The lowest and highest the lens can be, in metres.
    pub fn heights(&self) -> (f32, f32) {
        let (low, high) = match self.kind {
            RigType::Tripod => (0.2, 2.2),
            RigType::Dolly => (0.3, 2.5),
            RigType::Crane => (0.2, 1.5 + self.arm_m.unwrap_or(4.0)),
            RigType::Handheld => (0.2, 2.3),
            RigType::Drone => (0.3, 120.0),
        };
        (
            self.min_height.unwrap_or(low),
            self.max_height.unwrap_or(high),
        )
    }

    /// The fastest the camera can travel, in metres a second.
    pub fn top_speed(&self) -> f32 {
        self.max_speed.unwrap_or(match self.kind {
            RigType::Tripod => 0.0,
            RigType::Dolly | RigType::Crane => 2.0,
            RigType::Handheld => 3.0,
            RigType::Drone => 15.0,
        })
    }

    /// How unsteady the camera is.
    pub fn shake(&self) -> f32 {
        match self.kind {
            RigType::Handheld => self.shake.unwrap_or(1.0),
            _ => 0.0,
        }
    }

    /// How the operator's unsteadiness moves the camera at a moment: an
    /// offset in metres in the camera's own space (right, up, back), and a
    /// small turn. The same shot always shakes the same way.
    pub fn unsteadiness(&self, shot: &str, seconds: f64) -> (Vec3, Quat) {
        let shake = self.shake();
        if shake <= 0.0 {
            return (Vec3::ZERO, Quat::IDENTITY);
        }
        // Breathing and footfalls, slow and large, down to a tremor,
        // quick and small.
        const RATES: [f64; 4] = [0.31, 0.83, 1.9, 3.7];
        let mut seed = shot.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        let mut wave = |scale: f64| {
            let mut sum = 0.0;
            for rate in RATES {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let phase = (seed >> 11) as f64 / (1_u64 << 53) as f64;
                sum += ((seconds * rate + phase) * std::f64::consts::TAU).sin() * RATES[0] / rate;
            }
            (sum * scale * f64::from(shake)) as f32
        };
        let offset = Vec3::new(wave(0.006), wave(0.006), wave(0.004));
        let turn = Quat::from_rotation_y(wave(0.25_f64.to_radians()))
            * Quat::from_rotation_x(wave(0.25_f64.to_radians()))
            * Quat::from_rotation_z(wave(0.12_f64.to_radians()));
        (offset, turn)
    }

    /// Check a camera's path, one position for each frame, against what
    /// the rig can do. Gives problems, and notes on what the rig needs.
    /// Objects in `ignore` are not counted as in the way.
    pub fn check(
        &self,
        path: &[Vec3],
        frames_per_second: f64,
        stage: &Stage,
        ignore: &[usize],
    ) -> (Vec<String>, Vec<String>) {
        let (mut problems, mut notes) = (Vec::new(), Vec::new());
        let Some(&start) = path.first() else {
            return (problems, notes);
        };
        let name = self.kind.name();
        let travel: f32 = path.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
        let (fastest_at, fastest) = path
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]) * frames_per_second as f32)
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0, 0.0));

        let (low, high) = self.heights();
        let lowest = path.iter().map(|point| point.y).fold(f32::MAX, f32::min);
        let highest = path.iter().map(|point| point.y).fold(f32::MIN, f32::max);
        if lowest < low - 1e-3 {
            problems.push(format!(
                "the lens is {lowest:.2} m off the ground, and a {name} goes no lower than {low} m"
            ));
        }
        if highest > high + 1e-3 {
            problems.push(format!(
                "the lens is {highest:.2} m off the ground, and a {name} goes no higher than {high} m"
            ));
        }

        match self.kind {
            RigType::Tripod => {
                let strayed = path
                    .iter()
                    .map(|point| point.distance(start))
                    .fold(0.0, f32::max);
                if strayed > 0.01 {
                    problems.push(format!(
                        "the camera travels {strayed:.2} m, and a tripod stays where it is: pan or \
                         tilt instead, or put it on a dolly"
                    ));
                }
            }
            RigType::Dolly => {
                let track = self.track_m.unwrap_or(10.0);
                // The track runs from the start towards the farthest
                // point of the move.
                let level = |point: Vec3| Vec3::new(point.x, 0.0, point.z);
                let far = path
                    .iter()
                    .copied()
                    .max_by(|a, b| {
                        level(*a - start)
                            .length()
                            .total_cmp(&level(*b - start).length())
                    })
                    .unwrap_or(start);
                let along = level(far - start).normalize_or_zero();
                let (mut back, mut ahead, mut aside) = (0.0_f32, 0.0_f32, 0.0_f32);
                for point in path {
                    let offset = level(*point - start);
                    let run = offset.dot(along);
                    back = back.min(run);
                    ahead = ahead.max(run);
                    aside = aside.max((offset - along * run).length());
                }
                let needed = ahead - back;
                if needed > track + 1e-3 {
                    problems.push(format!(
                        "the move needs {needed:.2} m of track and there are {track} m"
                    ));
                }
                if aside > 0.05 {
                    problems.push(format!(
                        "the move bends {aside:.2} m off a straight line, and the track is straight"
                    ));
                }
                if highest - lowest > 0.02 {
                    problems.push(format!(
                        "the camera rises or falls {:.2} m, and a dolly keeps it level: use a crane",
                        highest - lowest
                    ));
                }
                if needed > 0.01 {
                    notes.push(format!(
                        "on a dolly: {needed:.2} m of track, at up to {fastest:.2} m/s"
                    ));
                }
            }
            RigType::Crane => {
                let arm = self.arm_m.unwrap_or(4.0);
                match self.base {
                    Some(base) => {
                        let base = Vec3::from(base);
                        let (frame, reach) = path
                            .iter()
                            .map(|point| point.distance(base))
                            .enumerate()
                            .max_by(|a, b| a.1.total_cmp(&b.1))
                            .unwrap_or((0, 0.0));
                        if reach > arm + 1e-3 {
                            problems.push(format!(
                                "at frame {frame} the camera is {reach:.2} m from the crane's \
                                 base, and its arm reaches {arm} m"
                            ));
                        }
                    }
                    None => {
                        // Any two points an arm can reach are no farther
                        // apart than twice its length.
                        let step = path.len().div_ceil(200).max(1);
                        let some: Vec<Vec3> = path.iter().copied().step_by(step).collect();
                        let mut widest = 0.0_f32;
                        for (index, a) in some.iter().enumerate() {
                            for b in &some[index + 1..] {
                                widest = widest.max(a.distance(*b));
                            }
                        }
                        if widest > 2.0 * arm + 1e-3 {
                            problems.push(format!(
                                "the move spans {widest:.2} m, more than a {arm} m arm can cover \
                                 from any one place"
                            ));
                        }
                    }
                }
                if travel > 0.01 {
                    notes.push(format!(
                        "on a crane: the camera travels {travel:.2} m, at up to {fastest:.2} m/s"
                    ));
                }
            }
            RigType::Handheld | RigType::Drone => {
                if travel > 0.01 {
                    notes.push(format!(
                        "{}: the camera travels {travel:.2} m, at up to {fastest:.2} m/s",
                        if self.kind == RigType::Drone {
                            "by drone"
                        } else {
                            "handheld"
                        }
                    ));
                }
            }
        }

        let limit = self.top_speed();
        if self.kind != RigType::Tripod && fastest > limit + 1e-3 {
            problems.push(format!(
                "at frame {fastest_at} the camera travels at {fastest:.2} m/s, and a {name} \
                 manages {limit} m/s: give the move more time or less distance"
            ));
        }

        // Nothing may be where the camera goes, or where its support
        // stands.
        let step = path.len().div_ceil(120).max(1);
        let mut through: Option<(usize, usize)> = None;
        let mut standing: Option<usize> = None;
        for (frame, point) in path.iter().enumerate().step_by(step) {
            // The first and last frames are checked with the framing.
            if through.is_none()
                && frame != 0
                && frame != path.len() - 1
                && let Some(object) = stage.containing(*point, ignore)
            {
                through = Some((frame, object));
            }
            if standing.is_none() && matches!(self.kind, RigType::Tripod | RigType::Dolly) {
                standing = [0.25, 0.5, 0.75].into_iter().find_map(|share| {
                    stage.containing(Vec3::new(point.x, point.y * share, point.z), &[])
                });
            }
        }
        if let Some((frame, object)) = through {
            problems.push(format!(
                "at frame {frame} the camera would be inside \"{}\"",
                stage.objects[object].id
            ));
        }
        if let Some(object) = standing {
            problems.push(format!(
                "the {name} would stand where \"{}\" is: there is no floor under the camera to \
                 put it on",
                stage.objects[object].id
            ));
        }
        (problems, notes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;
    use std::path::Path;

    fn rig(text: &str) -> RigSpec {
        serde_json::from_str(text).unwrap()
    }

    /// An empty floor with a counter one metre high at x = 3.
    fn stage() -> Stage {
        let text = r#"{"corrode": 1, "name": "t", "picture": {"width": 1920, "height": 1080},
            "sets": {"s": {"objects": [
                {"id": "floor", "type": "floor", "size": [60, 60]},
                {"id": "counter", "type": "box", "size": [1, 1, 1], "position": [3, 0, 0]}]}},
            "sequences": []}"#;
        let project = Project::from_json(text).unwrap();
        Stage::build(&project.sets["s"], Path::new(".")).unwrap()
    }

    /// A straight path between two points in so many frames.
    fn line(from: [f32; 3], to: [f32; 3], frames: usize) -> Vec<Vec3> {
        (0..frames)
            .map(|frame| Vec3::from(from).lerp(Vec3::from(to), frame as f32 / (frames - 1) as f32))
            .collect()
    }

    fn problems(rig: &RigSpec, path: &[Vec3]) -> String {
        rig.check(path, 24.0, &stage(), &[]).0.join("\n")
    }

    #[test]
    fn a_tripod_stays_put_and_within_its_height() {
        let tripod = rig(r#"{"type": "tripod"}"#);
        assert_eq!(
            problems(&tripod, &line([0.0, 1.5, 5.0], [0.0, 1.5, 5.0], 48)),
            ""
        );
        let moved = problems(&tripod, &line([0.0, 1.5, 5.0], [1.0, 1.5, 5.0], 48));
        assert!(
            moved.contains("travels 1.00 m, and a tripod stays where it is"),
            "{moved}"
        );
        let high = problems(&tripod, &[Vec3::new(0.0, 3.0, 5.0)]);
        assert!(high.contains("3.00 m off the ground, and a tripod goes no higher than 2.2 m"));
        let tall = rig(r#"{"type": "tripod", "max_height": 3.5}"#);
        assert_eq!(problems(&tall, &[Vec3::new(0.0, 3.0, 5.0)]), "");
        // Over the counter there is nowhere to stand it.
        let over = problems(&tripod, &[Vec3::new(3.0, 1.6, 0.0)]);
        assert!(
            over.contains("the tripod would stand where \"counter\" is"),
            "{over}"
        );
    }

    #[test]
    fn a_dolly_needs_track_enough_straight_level_and_time() {
        let dolly = rig(r#"{"type": "dolly", "track_m": 4}"#);
        // Three metres in two seconds: fine, and it says what it needs.
        let path = line([-1.0, 1.2, 5.0], [2.0, 1.2, 5.0], 49);
        let (found, notes) = dolly.check(&path, 24.0, &stage(), &[]);
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(notes, ["on a dolly: 3.00 m of track, at up to 1.50 m/s"]);
        // Six metres is more track than there is, and too fast.
        let long = problems(&dolly, &line([-3.0, 1.2, 5.0], [3.0, 1.2, 5.0], 49));
        assert!(
            long.contains("needs 6.00 m of track and there are 4 m"),
            "{long}"
        );
        assert!(
            long.contains("travels at 3.00 m/s, and a dolly manages 2 m/s"),
            "{long}"
        );
        // Out and back uses the same track twice.
        let mut there_and_back = line([0.0, 1.2, 5.0], [3.0, 1.2, 5.0], 49);
        there_and_back.extend(line([3.0, 1.2, 5.0], [0.0, 1.2, 5.0], 49));
        assert_eq!(problems(&dolly, &there_and_back), "");
        // A rise is a crane's work; a bend is not straight track.
        let rising = problems(&dolly, &line([0.0, 1.0, 5.0], [2.0, 1.8, 5.0], 49));
        assert!(rising.contains("rises or falls 0.80 m"), "{rising}");
        let mut bent = line([0.0, 1.2, 5.0], [2.0, 1.2, 5.0], 49);
        bent.extend(line([2.0, 1.2, 5.0], [2.0, 1.2, 7.5], 49));
        assert!(
            problems(&dolly, &bent).contains("bends"),
            "{}",
            problems(&dolly, &bent)
        );
    }

    #[test]
    fn a_crane_reaches_only_as_far_as_its_arm() {
        let crane = rig(r#"{"type": "crane", "arm_m": 3, "base": [0, 1.5, 6]}"#);
        let rise = line([0.0, 1.0, 4.0], [0.0, 4.0, 5.0], 97);
        assert_eq!(problems(&crane, &rise), "");
        let far = problems(&crane, &line([0.0, 1.0, 4.0], [0.0, 4.4, 3.5], 97));
        assert!(
            far.contains("from the crane's base, and its arm reaches 3 m"),
            "{far}"
        );
        // With no base given the move must fit some placing of the arm.
        let loose = rig(r#"{"type": "crane", "arm_m": 3}"#);
        assert_eq!(
            problems(&loose, &line([0.0, 1.0, 4.0], [0.0, 4.4, 3.5], 97)),
            ""
        );
        let wide = problems(&loose, &line([-4.0, 1.0, 4.0], [4.0, 3.0, 4.0], 193));
        assert!(wide.contains("more than a 3 m arm can cover"), "{wide}");
    }

    #[test]
    fn handheld_and_drones_go_anywhere_at_their_own_pace() {
        let handheld = rig(r#"{"type": "handheld"}"#);
        let walk = line([0.0, 1.6, 8.0], [3.0, 1.6, 4.0], 97);
        assert_eq!(problems(&handheld, &walk), "");
        let sprint = problems(&handheld, &line([0.0, 1.6, 20.0], [0.0, 1.6, 0.0], 49));
        assert!(sprint.contains("a handheld manages 3 m/s"), "{sprint}");
        let drone = rig(r#"{"type": "drone"}"#);
        assert_eq!(
            problems(&drone, &line([0.0, 10.0, 20.0], [0.0, 30.0, 0.0], 49)),
            ""
        );
        let low = problems(&drone, &line([0.0, 0.1, 20.0], [0.0, 0.1, 10.0], 49));
        assert!(low.contains("a drone goes no lower than 0.3 m"), "{low}");
        // Flying through the counter is noticed on the way, not only at
        // the ends.
        let through = problems(&drone, &line([0.0, 0.5, 0.0], [6.0, 0.5, 0.0], 49));
        assert!(
            through.contains("the camera would be inside \"counter\""),
            "{through}"
        );
    }

    #[test]
    fn a_handheld_camera_is_never_quite_still_but_always_the_same() {
        let handheld = rig(r#"{"type": "handheld"}"#);
        let (offset, turn) = handheld.unsteadiness("1A", 0.5);
        assert_eq!((offset, turn), handheld.unsteadiness("1A", 0.5));
        assert_ne!(offset, handheld.unsteadiness("1B", 0.5).0);
        // Small: a couple of centimetres and under a degree, however long
        // the shot runs; and smooth from frame to frame.
        let mut last = offset;
        let mut moved = 0.0_f32;
        for frame in 0..2400 {
            let (offset, turn) = handheld.unsteadiness("1A", f64::from(frame) / 24.0);
            assert!(offset.length() < 0.03, "{offset}");
            assert!(turn.to_axis_angle().1.to_degrees() < 1.0);
            if frame > 0 {
                assert!(offset.distance(last) < 0.004, "{}", offset.distance(last));
            }
            moved = moved.max(offset.length());
            last = offset;
        }
        assert!(moved > 0.004, "{moved}");
        // More shake is more of the same; none is none; other rigs have
        // none.
        let rough = rig(r#"{"type": "handheld", "shake": 3}"#);
        assert!((rough.unsteadiness("1A", 0.5).0 - offset * 3.0).length() < 1e-6);
        let steady = rig(r#"{"type": "handheld", "shake": 0}"#);
        assert_eq!(steady.unsteadiness("1A", 0.5), (Vec3::ZERO, Quat::IDENTITY));
        let dolly = rig(r#"{"type": "dolly"}"#);
        assert_eq!(dolly.unsteadiness("1A", 0.5).0, Vec3::ZERO);
    }

    #[test]
    fn descriptions_that_make_no_sense_are_refused() {
        for (text, expected) in [
            (
                r#"{"type": "tripod", "track_m": 3}"#,
                "\"track_m\" is for a dolly, not a tripod",
            ),
            (
                r#"{"type": "dolly", "arm_m": 3}"#,
                "\"arm_m\" is for a crane, not a dolly",
            ),
            (
                r#"{"type": "drone", "shake": 1}"#,
                "\"shake\" is for a handheld, not a drone",
            ),
            (
                r#"{"type": "tripod", "max_speed": 1}"#,
                "a tripod does not travel, so it has no \"max_speed\"",
            ),
            (
                r#"{"type": "dolly", "track_m": 0}"#,
                "\"track_m\" must be greater than 0",
            ),
            (
                r#"{"type": "handheld", "shake": 9}"#,
                "\"shake\" must be from 0 to 3",
            ),
            (
                r#"{"type": "dolly", "min_height": 3}"#,
                "\"min_height\" (3) is above \"max_height\" (2.5)",
            ),
        ] {
            assert_eq!(rig(text).problem().as_deref(), Some(expected));
        }
        assert_eq!(
            rig(r#"{"type": "crane", "arm_m": 9, "base": [0, 2, 0]}"#).problem(),
            None
        );
    }
}
