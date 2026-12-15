//! Whether the shots of a scene will cut together: the 180-degree line,
//! eyelines, the way things move across the picture, and where things
//! are from one shot to the next.

use corrode_core::glam::Vec3;
use serde::Serialize;

use crate::figure::PoseName;
use crate::project::{Project, SceneEntry, Shot};
use crate::solve::{CameraState, ShotCamera};
use crate::stage::Stage;

/// Something that will not cut together.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Issue {
    /// `line`, `eyeline`, `direction`, `position` or `pose`.
    pub kind: &'static str,
    /// The two shots either side of the cut.
    pub shots: [String; 2],
    pub message: String,
}

/// Which side of the scene's line a shot's camera is on.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Side {
    pub shot: String,
    /// `left` or `right` of the line as seen from its first end looking
    /// to its second, or `on the line`: looking along it, or a cutaway
    /// to something else, which shows neither side.
    pub side: &'static str,
}

/// How a scene's shots sit together.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SceneContinuity {
    pub scene: String,
    /// The two objects the line of action runs between, if there is one.
    pub line: Option<[String; 2]>,
    pub sides: Vec<Side>,
    pub issues: Vec<Issue>,
    /// Shots left out, with the reason: not blocked yet, or impossible.
    pub skipped: Vec<String>,
}

/// A camera closer to the line than this many degrees is on it: looking
/// along it, as a point of view does, belongs to neither side.
const ON_THE_LINE_DEG: f32 = 8.0;
/// Things that are this much apart across a cut have jumped.
const JUMP_M: f32 = 0.05;

fn level(vector: Vec3) -> Vec3 {
    Vec3::new(vector.x, 0.0, vector.z)
}

/// +1 to the left of the way from `from` to `to`, -1 to the right, 0 on
/// the line.
fn side_of(from: Vec3, to: Vec3, camera: Vec3) -> i8 {
    let (along, out) = (level(to - from), level(camera - from));
    let (length, reach) = (along.length(), out.length());
    if length < 1e-3 || reach < 1e-3 {
        return 0;
    }
    // Seen from above with X to the right and Z towards the viewer.
    let turn = (along.z * out.x - along.x * out.z) / (length * reach);
    // How far off the line the camera is, as an angle from the nearer
    // end: a camera just behind one end, over a shoulder, is well to one
    // side though it is close to the line.
    let past = level(camera - to);
    let off = turn.abs().max(if past.length() > 1e-3 {
        ((along.z * past.x - along.x * past.z) / (length * past.length())).abs()
    } else {
        0.0
    });
    if off < ON_THE_LINE_DEG.to_radians().sin() {
        0
    } else if turn > 0.0 {
        1
    } else {
        -1
    }
}

fn name_of(side: i8) -> &'static str {
    match side {
        1 => "left",
        -1 => "right",
        _ => "on the line",
    }
}

/// Whether two poses can follow each other across a cut without anyone
/// having got up or sat down.
fn same_stance(a: PoseName, b: PoseName) -> bool {
    let on_feet = |pose| {
        matches!(
            pose,
            PoseName::Standing | PoseName::Walking | PoseName::Running
        )
    };
    let seated = |pose| matches!(pose, PoseName::Sitting | PoseName::SeatedAtTable);
    a == b || (on_feet(a) && on_feet(b)) || (seated(a) && seated(b))
}

/// What a shot comes to, for comparing with its neighbours.
struct Taken<'a> {
    shot: &'a Shot,
    start: CameraState,
    end: CameraState,
    /// Where everything is and how it holds itself, first and last.
    first: Vec<(Vec3, Option<PoseName>)>,
    last: Vec<(Vec3, Option<PoseName>)>,
}

fn snapshot(stage: &Stage) -> Vec<(Vec3, Option<PoseName>)> {
    stage
        .objects
        .iter()
        .map(|object| (object.position, object.posture.map(|posture| posture.pose)))
        .collect()
}

/// Check the shots of one scene against each other. `stage` is the
/// scene's set; it is left posed at the last shot's last frame.
pub fn check_scene(project: &Project, scene: &SceneEntry, stage: &mut Stage) -> SceneContinuity {
    let mut found = SceneContinuity {
        scene: scene.name.clone(),
        line: scene.line.clone(),
        sides: Vec::new(),
        issues: Vec::new(),
        skipped: Vec::new(),
    };
    let mut taken = Vec::new();
    for shot in &scene.shots {
        if shot.is_stub() {
            found.skipped.push(format!("{}: not blocked yet", shot.id));
            continue;
        }
        stage.pose(shot, 0.0);
        let camera = match ShotCamera::resolve(project, shot, stage) {
            Ok(camera) => camera,
            Err(problem) => {
                found.skipped.push(format!("{}: {problem}", shot.id));
                continue;
            }
        };
        let start = camera.at(project, shot, stage, 0.0);
        let first = snapshot(stage);
        let last_frame = f64::from(project.shot_frames(shot).saturating_sub(1));
        stage.pose(shot, last_frame);
        let end = camera.at(project, shot, stage, last_frame);
        taken.push(Taken {
            shot,
            start,
            end,
            first,
            last: snapshot(stage),
        });
    }

    // The line runs between the two the scene is about: as the scene
    // says, or the first two people a shot puts together.
    let other_of = |shot: &Shot| {
        shot.with
            .clone()
            .or(shot.foreground.clone())
            .or(shot.from.clone())
    };
    if found.line.is_none() {
        found.line = taken
            .iter()
            .find_map(|taken| Some([taken.shot.subject.clone()?, other_of(taken.shot)?]));
    }
    let ends = found
        .line
        .as_ref()
        .and_then(|[one, other]| Some((stage.find(one)?, stage.find(other)?)));

    if let (Some((one, other)), Some([first_name, second_name])) = (ends, &found.line) {
        // The side the audience has been shown, and by which shot.
        let mut shown: Option<(i8, &Taken)> = None;
        for taken in &taken {
            let side_at = |places: &[(Vec3, Option<PoseName>)], camera: &CameraState| {
                // A point of view looks along the line from one end of it,
                // and a shot of something else alone, an insert of a prop,
                // is a cutaway: neither shows which side it was taken from.
                let cutaway = other_of(taken.shot).is_none()
                    && taken
                        .shot
                        .subject
                        .as_ref()
                        .is_some_and(|id| id != first_name && id != second_name);
                if taken.shot.from.is_some() || cutaway {
                    0
                } else {
                    side_of(places[one].0, places[other].0, camera.position)
                }
            };
            let (begins, finishes) = (
                side_at(&taken.first, &taken.start),
                side_at(&taken.last, &taken.end),
            );
            found.sides.push(Side {
                shot: taken.shot.id.clone(),
                side: name_of(begins),
            });
            if let Some((side, before)) = shown
                && begins != 0
                && begins != side
            {
                // Singles of the two ends are a matter of eyelines.
                let single = |shot: &Shot| {
                    other_of(shot).is_none()
                        && shot
                            .subject
                            .as_ref()
                            .is_some_and(|id| id == first_name || id == second_name)
                };
                let different = before.shot.subject != taken.shot.subject;
                let (kind, message) = if single(before.shot) && single(taken.shot) && different {
                    let looks = if side == 1 { "right" } else { "left" };
                    (
                        "eyeline",
                        format!(
                            "\"{}\" in shot \"{}\" and \"{}\" in shot \"{}\" both look screen \
                             {looks}, so their eyelines will not meet: the two cameras are on \
                             opposite sides of the line between them",
                            before.shot.subject.as_deref().unwrap_or_default(),
                            before.shot.id,
                            taken.shot.subject.as_deref().unwrap_or_default(),
                            taken.shot.id,
                        ),
                    )
                } else {
                    (
                        "line",
                        format!(
                            "shot \"{}\" is on the other side of the line between \
                             \"{first_name}\" and \"{second_name}\" from shot \"{}\", so they \
                             swap sides of the picture at the cut; move the camera to the {} of \
                             the line, or cut by way of a shot on the line",
                            taken.shot.id,
                            before.shot.id,
                            name_of(side),
                        ),
                    )
                };
                found.issues.push(Issue {
                    kind,
                    shots: [before.shot.id.clone(), taken.shot.id.clone()],
                    message,
                });
            }
            // A move that crosses the line carries the audience over.
            match (begins, finishes) {
                (_, side) if side != 0 => shown = Some((side, taken)),
                (side, _) if side != 0 => shown = Some((side, taken)),
                _ => {}
            }
        }
    }

    // The way something travels across the picture should not flip.
    let mut heading: Vec<Option<(f32, &Taken)>> = vec![None; stage.objects.len()];
    for taken in &taken {
        let Some(index) = taken.shot.subject.as_ref().and_then(|id| stage.find(id)) else {
            continue;
        };
        let gone = taken.last[index].0 - taken.first[index].0;
        let across = gone.dot(taken.start.rotation * Vec3::X);
        // Mostly towards or away from the lens reads as neither.
        if gone.length() < 0.3 || across.abs() < gone.length() * 0.3 {
            continue;
        }
        if let Some((was, before)) = heading[index]
            && was.signum() != across.signum()
        {
            let way = |across: f32| {
                if across > 0.0 {
                    "left to right"
                } else {
                    "right to left"
                }
            };
            found.issues.push(Issue {
                kind: "direction",
                shots: [before.shot.id.clone(), taken.shot.id.clone()],
                message: format!(
                    "\"{}\" crosses the picture {} in shot \"{}\" and {} in shot \"{}\", so it \
                     seems to turn back",
                    stage.objects[index].id,
                    way(was),
                    before.shot.id,
                    way(across),
                    taken.shot.id,
                ),
            });
        }
        heading[index] = Some((across, taken));
    }

    // Across each cut, things should be where they were left.
    for pair in taken.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        let shots = [before.shot.id.clone(), after.shot.id.clone()];
        for (index, object) in stage.objects.iter().enumerate() {
            let (left, left_pose) = before.last[index];
            let (found_at, found_pose) = after.first[index];
            let apart = left.distance(found_at);
            if apart > JUMP_M {
                found.issues.push(Issue {
                    kind: "position",
                    shots: shots.clone(),
                    message: format!(
                        "\"{}\" ends shot \"{}\" at [{:.2}, {:.2}, {:.2}] and starts shot \
                         \"{}\" at [{:.2}, {:.2}, {:.2}], {apart:.2} m away",
                        object.id,
                        before.shot.id,
                        left.x,
                        left.y,
                        left.z,
                        after.shot.id,
                        found_at.x,
                        found_at.y,
                        found_at.z,
                    ),
                });
            }
            if let (Some(left_pose), Some(found_pose)) = (left_pose, found_pose)
                && !same_stance(left_pose, found_pose)
            {
                let name = |pose: PoseName| {
                    serde_json::to_value(pose)
                        .ok()
                        .and_then(|value| value.as_str().map(str::to_owned))
                        .unwrap_or_default()
                };
                found.issues.push(Issue {
                    kind: "pose",
                    shots: shots.clone(),
                    message: format!(
                        "\"{}\" is {} at the end of shot \"{}\" and {} at the start of shot \
                         \"{}\"",
                        object.id,
                        name(left_pose),
                        before.shot.id,
                        name(found_pose),
                        after.shot.id,
                    ),
                });
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Two people facing each other along X, two metres apart, with a
    /// cup; and these shots, in one scene.
    fn check(scene: &str, shots: &str) -> SceneContinuity {
        let text = format!(
            r#"{{"corrode": 1, "name": "t", "picture": {{"width": 1920, "height": 1080}},
            "camera": {{"filmback": "full-frame", "lens_mm": 50}},
            "sets": {{"s": {{"objects": [
                {{"id": "floor", "type": "floor", "size": [40, 40]}},
                {{"id": "MARA", "type": "figure", "position": [-1, 0, 0], "rotation_deg": [0, 90, 0]}},
                {{"id": "JOE", "type": "figure", "position": [1, 0, 0], "rotation_deg": [0, -90, 0]}},
                {{"id": "cup", "type": "box", "size": [0.1, 0.1, 0.1], "position": [0, 0, 1]}}]}}}},
            "sequences": [{{"name": "a", "scenes": [
                {{"name": "1", "set": "s" {scene}, "shots": [{shots}]}}]}}]}}"#
        );
        let project = Project::from_json(&text).unwrap_or_else(|problems| panic!("{problems:?}"));
        let mut stage = Stage::build(&project.sets["s"], Path::new(".")).unwrap();
        check_scene(&project, &project.sequences[0].scenes[0], &mut stage)
    }

    /// A camera placed by hand, looking at the middle.
    fn from(id: &str, position: [f32; 3]) -> String {
        format!(
            r#"{{"id": "{id}", "camera": {{"position": {position:?}, "look_at": [0, 1.5, 0]}}}}"#
        )
    }

    #[test]
    fn says_which_side_of_the_line_each_camera_is_on() {
        // A two-shot sets the line; the over-the-shoulders stay on its
        // side; a camera on the far side crosses it.
        let two = r#"{"id": "A", "subject": "MARA", "with": "JOE", "size": "full"}"#;
        let over = |id: &str, of: &str, past: &str, thirds: &str| {
            format!(
                r#"{{"id": "{id}", "subject": "{of}", "foreground": "{past}",
                    "size": "medium-close-up", "thirds": "{thirds}"}}"#
            )
        };
        let found = check(
            "",
            &[
                two.to_owned(),
                over("B", "MARA", "JOE", "left"),
                over("C", "JOE", "MARA", "right"),
                from("D", [0.0, 1.5, -4.0]),
                from("E", [0.5, 1.5, 3.0]),
            ]
            .join(","),
        );
        assert_eq!(found.line, Some(["MARA".to_owned(), "JOE".to_owned()]));
        let sides: Vec<&str> = found.sides.iter().map(|side| side.side).collect();
        assert_eq!(sides[0], sides[1]);
        assert_eq!(sides[1], sides[2]);
        assert_ne!(sides[2], sides[3]);
        assert_eq!(sides[4], sides[0]);
        // D jumped the line, and E jumped back.
        let lines: Vec<&Issue> = found
            .issues
            .iter()
            .filter(|issue| issue.kind == "line")
            .collect();
        assert_eq!(lines.len(), 2, "{:?}", found.issues);
        assert_eq!(lines[0].shots, ["C".to_owned(), "D".to_owned()]);
        assert!(
            lines[0].message.contains("swap sides of the picture"),
            "{}",
            lines[0].message
        );
        assert_eq!(lines[1].shots, ["D".to_owned(), "E".to_owned()]);
    }

    #[test]
    fn cameras_on_the_line_and_moves_across_it_are_no_jump() {
        // A point of view and a head-on shot belong to neither side.
        let found = check(
            r#", "line": ["MARA", "JOE"]"#,
            &[
                from("A", [0.0, 1.5, 4.0]),
                r#"{"id": "B", "subject": "JOE", "from": "MARA"}"#.to_owned(),
                from("C", [-6.0, 1.5, 0.3]),
                from("D", [0.0, 1.5, 3.0]),
            ]
            .join(","),
        );
        let sides: Vec<&str> = found.sides.iter().map(|side| side.side).collect();
        assert_eq!(sides[1], "on the line");
        assert_eq!(sides[2], "on the line");
        assert_eq!(sides[0], sides[3]);
        assert!(found.issues.is_empty(), "{:?}", found.issues);

        // A camera that travels across the line in view takes the
        // audience with it: the next shot belongs on the new side.
        let across = r#"{"id": "B", "seconds": 4, "camera": {
            "position": {"keys": [{"frame": 0, "value": [0, 1.5, 4]},
                                  {"frame": 95, "value": [0, 1.5, -4]}]},
            "look_at": [0, 1.5, 0]}}"#;
        let found = check(
            r#", "line": ["MARA", "JOE"]"#,
            &[
                from("A", [0.5, 1.5, 4.0]),
                across.to_owned(),
                from("C", [0.5, 1.5, -3.0]),
            ]
            .join(","),
        );
        assert!(found.issues.is_empty(), "{:?}", found.issues);
        let found = check(
            r#", "line": ["MARA", "JOE"]"#,
            &[
                from("A", [0.5, 1.5, 4.0]),
                across.to_owned(),
                from("C", [0.5, 1.5, 3.0]),
            ]
            .join(","),
        );
        assert_eq!(found.issues.len(), 1);
        assert_eq!(found.issues[0].shots, ["B".to_owned(), "C".to_owned()]);
    }

    #[test]
    fn singles_from_opposite_sides_are_an_eyeline_that_will_not_meet() {
        let single = |id: &str, of: &str, side: &str| {
            format!(r#"{{"id": "{id}", "subject": "{of}", "size": "close-up", "side": "{side}"}}"#)
        };
        // MARA faces +X and JOE -X. Her left three-quarter and his right
        // are both on the +Z side of the line: they match.
        let found = check(
            r#", "line": ["MARA", "JOE"]"#,
            &[
                single("A", "MARA", "three-quarter-left"),
                single("B", "JOE", "three-quarter-right"),
            ]
            .join(","),
        );
        assert!(
            found.issues.is_empty(),
            "{:?} {:?}",
            found.issues,
            found.sides
        );
        let found = check(
            r#", "line": ["MARA", "JOE"]"#,
            &[
                single("A", "MARA", "three-quarter-left"),
                single("B", "JOE", "three-quarter-left"),
            ]
            .join(","),
        );
        assert_eq!(found.issues.len(), 1, "{:?}", found.issues);
        assert_eq!(found.issues[0].kind, "eyeline");
        assert!(
            found.issues[0]
                .message
                .contains("their eyelines will not meet")
        );
        // With no line said and no shot of the two together, there is
        // nothing to hold the shots against.
        let found = check(
            "",
            &[
                single("A", "MARA", "three-quarter-left"),
                single("B", "JOE", "three-quarter-left"),
            ]
            .join(","),
        );
        assert_eq!(found.line, None);
        assert!(found.issues.is_empty());
    }

    #[test]
    fn things_should_keep_going_the_same_way_and_stay_where_they_were_left() {
        let walk = |id: &str, camera_z: f32, from: f32, to: f32| {
            format!(
                r#"{{"id": "{id}", "subject": "MARA", "seconds": 3,
                    "camera": {{"position": [0, 1.5, {camera_z}], "look_at": [0, 1, 0]}},
                    "action": [{{"object": "MARA", "path":
                        {{"points": [[{from}, 0, 0], [{to}, 0, 0]], "speed": 1.2}}}}]}}"#
            )
        };
        // She walks +X. From the +Z side that is left to right; from the
        // -Z side it is right to left.
        let found = check(
            "",
            &[walk("A", 8.0, -4.0, -2.0), walk("B", -8.0, -2.0, 0.0)].join(","),
        );
        let kinds: Vec<&str> = found.issues.iter().map(|issue| issue.kind).collect();
        assert_eq!(kinds, ["direction"], "{:?}", found.issues);
        assert!(
            found.issues[0]
                .message
                .contains("left to right in shot \"A\" and right to left")
        );
        // From the same side it carries on, and she is where she was.
        let found = check(
            "",
            &[walk("A", 8.0, -4.0, -2.0), walk("B", 8.0, -2.0, 0.0)].join(","),
        );
        assert!(found.issues.is_empty(), "{:?}", found.issues);

        // Left two metres along, she is found back at the start; and
        // sitting, where she had been on her feet.
        let found = check(
            "",
            &[
                walk("A", 8.0, -4.0, -2.0),
                r#"{"id": "B", "subject": "MARA", "size": "medium", "side": "profile-left",
                    "action": [{"object": "MARA", "pose": "sitting"},
                               {"object": "cup", "position": [0, 0, 1.03]}]}"#
                    .to_owned(),
            ]
            .join(","),
        );
        let kinds: Vec<&str> = found.issues.iter().map(|issue| issue.kind).collect();
        assert_eq!(kinds, ["position", "pose"], "{:?}", found.issues);
        assert!(found.issues[0].message.contains(
            "\"MARA\" ends shot \"A\" at [-2.00, 0.00, 0.00] and starts shot \"B\" at [-1.00, \
             0.00, 0.00], 1.00 m away"
        ));
        assert!(
            found.issues[1]
                .message
                .contains("is standing at the end of shot \"A\" and sitting")
        );
        // Shots that cannot be worked out are left out, and said.
        let found = check(
            "",
            r#"{"id": "A"}, {"id": "B", "subject": "MARA", "foreground": "JOE"}"#,
        );
        assert_eq!(found.skipped.len(), 1);
        assert!(found.skipped[0].starts_with("A: not blocked yet"));
    }
}
