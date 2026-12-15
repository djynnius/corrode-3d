//! Questions about a shot that can be answered without rendering it: where
//! the camera is, what is in the picture, what is sharp, and how brightly
//! the subject is lit.

use corrode_core::camera::{ExposureSettings, shutter_seconds};
use corrode_core::glam::{Vec3, Vec4};
use serde::Serialize;

use crate::project::{LightType, Project, Shot};
use crate::solve::{CameraState, Gate, ShotCamera, Subject};
use crate::stage::Stage;

/// How many points of each object are tested to see how much of it shows.
const SAMPLES: usize = 240;

#[derive(Clone, Debug, Serialize)]
pub struct CameraReport {
    pub position: [f32; 3],
    /// The way the camera looks, as a direction of length 1.
    pub looks_along: [f32; 3],
    /// Degrees above level; negative looks down.
    pub tilt_deg: f32,
    /// Degrees rolled clockwise, seen from behind.
    pub roll_deg: f32,
    pub focal_length_mm: f64,
    pub filmback_mm: [f64; 2],
    /// The part of the filmback the picture uses.
    pub picture_area_mm: [f64; 2],
    pub horizontal_fov_deg: f64,
    pub vertical_fov_deg: f64,
    /// How much the lens squeezes the picture sideways: 1 unless
    /// anamorphic.
    pub squeeze: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SubjectReport {
    pub id: String,
    /// From the lens to the subject's eyes, or to its middle if it is not
    /// a person.
    pub distance_m: f64,
    /// The shot size this amounts to.
    pub size: &'static str,
    /// The subject's whole height as a fraction of the picture's height;
    /// more than 1 means it does not all fit.
    pub height_in_picture: f64,
    /// Where its eyes or middle are in the picture, from [0, 0] at the top
    /// left to [1, 1] at the bottom right.
    pub at: [f32; 2],
    /// Whether it is within the depth of field. Absent when everything is
    /// sharp.
    pub in_focus: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FocusReport {
    pub distance_m: f64,
    pub f_stop: f64,
    /// The blur that still counts as sharp: the filmback's diagonal / 1500.
    pub circle_of_confusion_mm: f64,
    pub near_m: f64,
    /// Null means infinity.
    pub far_m: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LightReading {
    pub id: String,
    pub lux: f64,
}

/// Light falling on the subject, as an incident meter held at it and
/// pointed at the camera would read.
#[derive(Clone, Debug, Serialize)]
pub struct ExposureReport {
    pub at: String,
    pub incident_lux: f64,
    /// What each light adds. Lights that are blocked or face away add 0.
    pub lights: Vec<LightReading>,
    /// What the surroundings add.
    pub ambient_lux: f64,
    /// The light that adds most.
    pub key: Option<String>,
    /// The key light against everything else together.
    pub key_to_fill: Option<f64>,
    /// The light the camera's stop, shutter and ISO are right for. Absent
    /// without an ISO.
    pub metered_lux: Option<f64>,
    /// Stops the subject is over (positive) or under what the camera is
    /// set for.
    pub stops_over: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct InPicture {
    pub id: String,
    /// How much of the object is inside the edges of the picture, 0 to 1.
    pub in_picture: f32,
    /// Of that, how much is hidden behind other objects, 0 to 1.
    pub hidden: f32,
    /// The box around what is in front of the camera: left, top, right,
    /// bottom, with the picture running from 0 to 1 each way. Values
    /// outside that range are beyond its edges.
    pub bounds: Option<[f32; 4]>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ShotReport {
    pub shot: String,
    pub scene: String,
    pub set: String,
    /// The frame of the shot this describes, counting from 0.
    pub frame: u32,
    pub frames: u32,
    /// Timecode of this frame in the whole film.
    pub timecode: String,
    pub camera: CameraReport,
    pub subject: Option<SubjectReport>,
    pub focus: Option<FocusReport>,
    pub exposure: Option<ExposureReport>,
    pub objects: Vec<InPicture>,
    /// Reasons the shot cannot be filmed as described.
    pub problems: Vec<String>,
    /// Choices that were made where the description left them open.
    pub notes: Vec<String>,
}

/// The camera's exposure settings for a shot, if it has an ISO.
pub fn exposure_settings(project: &Project, shot: &Shot) -> Option<ExposureSettings> {
    Some(ExposureSettings {
        iso: shot.iso.or(project.camera.iso)?,
        t_stop: shot.t_stop.or(project.camera.t_stop)?,
        shutter_seconds: shutter_seconds(project.camera.shutter_angle, project.frame_rate()),
    })
}

/// How bright a colour is: the luminance of linear Rec.709.
fn luminance(color: [f32; 3]) -> f64 {
    0.2126 * f64::from(color[0]) + 0.7152 * f64::from(color[1]) + 0.0722 * f64::from(color[2])
}

pub(crate) fn camera_report(state: &CameraState, gate: &Gate) -> CameraReport {
    let forward = state.forward();
    let right = state.rotation * Vec3::X;
    // With no roll the camera's right is level. Roll is how far it dips.
    let level = forward.cross(Vec3::Y).normalize_or(Vec3::X);
    let roll = (-right.dot(level.cross(forward))).atan2(right.dot(level));
    CameraReport {
        position: state.position.to_array(),
        looks_along: forward.to_array(),
        tilt_deg: forward.y.clamp(-1.0, 1.0).asin().to_degrees(),
        roll_deg: roll.to_degrees(),
        focal_length_mm: state.focal_length_mm,
        filmback_mm: [gate.filmback.width_mm, gate.filmback.height_mm],
        picture_area_mm: [gate.area.width_mm, gate.area.height_mm],
        horizontal_fov_deg: (2.0 * (gate.width_seen_mm() / (2.0 * state.focal_length_mm)).atan())
            .to_degrees(),
        vertical_fov_deg: gate.area.vertical_fov_deg(state.focal_length_mm),
        squeeze: gate.squeeze,
    }
}

/// Describe a shot at one of its frames. The stage must be posed at that
/// frame.
pub fn report(
    project: &Project,
    entry: &crate::project::ShotRef<'_>,
    stage: &Stage,
    camera: &ShotCamera,
    frame: u32,
) -> ShotReport {
    let shot = entry.shot;
    let gate = Gate::of(project);
    let state = camera.at(project, shot, stage, f64::from(frame));
    let view = state.view(&gate);
    let clip_from_world = view.projection_matrix(gate.aspect as f32) * view.view_matrix();
    // Where a point lands in the picture, and whether it is in front of
    // the camera.
    let place = |point: Vec3| -> Option<[f32; 2]> {
        let clip = clip_from_world * Vec4::new(point.x, point.y, point.z, 1.0);
        (clip.w > 1e-4).then(|| [(clip.x / clip.w + 1.0) * 0.5, (1.0 - clip.y / clip.w) * 0.5])
    };

    let focus = state.focus().map(|focus| {
        let circle = gate.filmback.circle_of_confusion_mm();
        let (near_m, far_m) = focus.limits_m(circle);
        FocusReport {
            distance_m: focus.distance_m,
            f_stop: focus.f_stop,
            circle_of_confusion_mm: circle,
            near_m,
            far_m,
        }
    });

    let subject_index = camera.subject;
    let subject = subject_index.map(|index| {
        let subject = Subject::of(stage, index);
        let point = subject.focus_point();
        let along = f64::from((point - state.position).dot(state.forward()));
        let picture_height = gate.height_at(along, state.focal_length_mm);
        SubjectReport {
            id: stage.objects[index].id.clone(),
            distance_m: f64::from((point - state.position).length()),
            size: subject.size_in(picture_height).name(),
            height_in_picture: f64::from(subject.rise(1.0)) / picture_height,
            at: place(point).unwrap_or([f32::NAN; 2]),
            in_focus: focus
                .as_ref()
                .map(|focus| along >= focus.near_m && focus.far_m.is_none_or(|far| along <= far)),
        }
    });

    let exposure = subject_index.map(|index| {
        let subject = Subject::of(stage, index);
        let point = subject.focus_point();
        // The meter's flat receptor faces the camera, held upright.
        let towards = state.position - point;
        let normal = Vec3::new(towards.x, 0.0, towards.z).normalize_or(subject.facing);
        let mut lights = Vec::new();
        for light in &stage.lights {
            let (to_light, reach, strength) = match light.kind {
                LightType::Sun => (-light.direction, 1000.0, light.intensity),
                LightType::Point | LightType::Spot => {
                    let offset = light.position - point;
                    let distance = offset.length().max(1e-3);
                    let mut strength = light.intensity / (distance * distance);
                    if let Some((inner, outer)) = light.cone {
                        let along = (-offset / distance).dot(light.direction);
                        let fade = ((along - outer) / (inner - outer).max(1e-3)).clamp(0.0, 1.0);
                        strength *= fade * fade;
                    }
                    if let Some(profile) = &light.profile {
                        let along = (-offset / distance).dot(light.direction);
                        strength *= profile.at(along.clamp(-1.0, 1.0).acos());
                    }
                    (offset / distance, distance, strength)
                }
            };
            let facing = normal.dot(to_light).max(0.0);
            // Start just off the subject so that it does not shade itself.
            let blocked = stage
                .first_between(point, point + to_light * reach, &[index])
                .is_some();
            let lux = if blocked {
                0.0
            } else {
                f64::from(strength * facing) * luminance(light.color)
            };
            lights.push(LightReading {
                id: light.id.clone(),
                lux,
            });
        }
        // An upright surface gathers half the sky and half the ground.
        let surroundings = &stage.scene.environment;
        let gradient_lux = std::f64::consts::PI
            * (luminance(surroundings.sky) + luminance(surroundings.ground))
            * 0.5;
        // A panorama's light is read where the meter faces.
        let ambient_lux = match &stage.scene.sky_map {
            Some(map) => {
                let weights = corrode_core::color::acescg_luminance_weights().as_vec3();
                f64::from(map.irradiance(normal).dot(weights))
            }
            None => gradient_lux,
        };
        let from_lights: f64 = lights.iter().map(|light| light.lux).sum();
        let incident_lux = from_lights + ambient_lux;
        let key = lights
            .iter()
            .filter(|light| light.lux > 0.0)
            .max_by(|a, b| a.lux.total_cmp(&b.lux));
        let key_to_fill = key
            .map(|key| key.lux / (incident_lux - key.lux))
            .filter(|ratio| ratio.is_finite());
        let metered_lux = exposure_settings(project, shot).map(ExposureSettings::metered_lux);
        ExposureReport {
            at: stage.objects[index].id.clone(),
            incident_lux,
            key: key.map(|key| key.id.clone()),
            key_to_fill,
            lights,
            ambient_lux,
            metered_lux,
            stops_over: metered_lux
                .filter(|_| incident_lux > 0.0)
                .map(|metered| (incident_lux / metered).log2()),
        }
    });

    let objects = stage
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| {
            let points = object.sample_points(SAMPLES);
            let mut bounds: Option<[f32; 4]> = None;
            let (mut inside, mut hidden) = (0_u32, 0_u32);
            for point in &points {
                let Some([x, y]) = place(*point) else {
                    continue;
                };
                let b = bounds.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
                    inside += 1;
                    // Stop just short of the point, so that the surface it
                    // lies on does not count as hiding it.
                    let short = state.position + (*point - state.position) * 0.999;
                    if stage
                        .first_between(state.position, short, &[index])
                        .is_some()
                    {
                        hidden += 1;
                    }
                }
            }
            InPicture {
                id: object.id.clone(),
                in_picture: inside as f32 / points.len().max(1) as f32,
                hidden: if inside > 0 {
                    hidden as f32 / inside as f32
                } else {
                    0.0
                },
                bounds: bounds.filter(|_| inside > 0),
            }
        })
        .collect();

    ShotReport {
        shot: shot.id.clone(),
        scene: entry.scene.name.clone(),
        set: entry.scene.set.clone(),
        frame,
        frames: entry.frames,
        timecode: project.timecode(entry.start_frame + u64::from(frame)),
        camera: camera_report(&state, &gate),
        subject,
        focus,
        exposure,
        objects,
        problems: camera.problems.clone(),
        notes: camera.notes.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn report_of(objects: &str, lights: &str, camera: &str, shot: &str) -> ShotReport {
        let text = format!(
            r#"{{"corrode": 1, "name": "t", "picture": {{"width": 1920, "height": 1080}},
            "camera": {{"filmback": "full-frame", "lens_mm": 50 {camera}}},
            "sets": {{"s": {{
                "surroundings": {{"sky": [0, 0, 0], "ground": [0, 0, 0]}},
                "objects": [
                    {{"id": "floor", "type": "floor", "size": [40, 40]}},
                    {{"id": "MARA", "type": "figure", "height": 1.7}}
                    {objects}],
                "lights": [{lights}]}}}},
            "sequences": [{{"name": "a", "scenes": [{{"name": "1", "set": "s", "shots": [{shot}]}}]}}]}}"#
        );
        let project = Project::from_json(&text).unwrap_or_else(|problems| panic!("{problems:?}"));
        let entry = project.shots()[0];
        let mut stage = Stage::build(&project.sets["s"], Path::new(".")).unwrap();
        stage.pose(entry.shot, 0.0);
        let camera = ShotCamera::resolve(&project, entry.shot, &stage).unwrap();
        report(&project, &entry, &stage, &camera, 0)
    }

    const KEY: &str =
        r#"{"id": "key", "type": "point", "position": [0, 1.5912, 2], "candela": 400}"#;

    fn close(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn describes_the_camera_and_subject() {
        let report = report_of(
            "",
            KEY,
            "",
            r#"{"id": "7A", "subject": "MARA", "size": "medium", "angle": "high", "dutch_deg": 10}"#,
        );
        assert_eq!(report.shot, "7A");
        assert_eq!(report.timecode, "01:00:00:00");
        assert!(close(f64::from(report.camera.tilt_deg), -25.0, 1e-3));
        assert!(
            close(f64::from(report.camera.roll_deg), 10.0, 1e-3),
            "{}",
            report.camera.roll_deg
        );
        assert!(close(report.camera.horizontal_fov_deg, 39.5978, 1e-3));
        let subject = report.subject.unwrap();
        assert_eq!(subject.size, "medium");
        assert!(subject.height_in_picture > 1.0);
        assert!(subject.at[0] > 0.45 && subject.at[0] < 0.55);
        assert_eq!(subject.in_focus, None);
        assert!(report.focus.is_none());
    }

    #[test]
    fn depth_of_field_says_whether_the_subject_is_sharp() {
        let sharp = report_of(
            "",
            KEY,
            r#", "t_stop": 2.8"#,
            r#"{"id": "1", "subject": "MARA", "size": "medium"}"#,
        );
        let focus = sharp.focus.unwrap();
        let subject = sharp.subject.unwrap();
        assert!(close(focus.distance_m, subject.distance_m, 0.05));
        assert!(focus.near_m < focus.distance_m && focus.far_m.unwrap() > focus.distance_m);
        assert_eq!(subject.in_focus, Some(true));

        let soft = report_of(
            "",
            KEY,
            r#", "t_stop": 1.4"#,
            r#"{"id": "1", "subject": "MARA", "size": "medium", "focus": 8}"#,
        );
        assert_eq!(soft.subject.unwrap().in_focus, Some(false));
        assert!(close(soft.focus.unwrap().distance_m, 8.0, 1e-9));
    }

    #[test]
    fn meters_the_light_on_the_subject() {
        // 400 candela two metres in front of her eyes, at their height.
        let report = report_of(
            "",
            KEY,
            r#", "t_stop": 2.8, "iso": 800"#,
            r#"{"id": "1", "subject": "MARA", "size": "medium"}"#,
        );
        let exposure = report.exposure.unwrap();
        assert!(
            close(exposure.incident_lux, 100.0, 0.01),
            "{}",
            exposure.incident_lux
        );
        assert_eq!(exposure.key.as_deref(), Some("key"));
        assert_eq!(exposure.key_to_fill, None);
        // f/2.8 at 1/48 s and ISO 800 is right for 250 * 7.84 * 48 / 800 lux.
        assert!(close(exposure.metered_lux.unwrap(), 117.6, 1e-6));
        assert!(close(
            exposure.stops_over.unwrap(),
            (100.0_f64 / 117.6).log2(),
            1e-6
        ));
    }

    #[test]
    fn key_to_fill_and_shadows() {
        // A fill a quarter as bright as the key, from the other side at 60
        // degrees, where it lands at half strength: 8 to 1.
        let lights = format!(
            r#"{KEY}, {{"id": "fill", "type": "point", "position": [1.7320508, 1.5912, 1], "candela": 100}}"#
        );
        let report = report_of(
            "",
            &lights,
            "",
            r#"{"id": "1", "subject": "MARA", "size": "medium"}"#,
        );
        let exposure = report.exposure.unwrap();
        assert!(
            close(exposure.lights[1].lux, 12.5, 0.01),
            "{}",
            exposure.lights[1].lux
        );
        assert!(close(exposure.key_to_fill.unwrap(), 8.0, 0.01));

        // A flag between the key and her face leaves only the fill.
        let flag =
            r#", {"id": "flag", "type": "box", "size": [1, 1, 0.02], "position": [0, 1.1, 1.5]}"#;
        let report = report_of(
            flag,
            &lights,
            "",
            r#"{"id": "1", "subject": "MARA", "size": "medium", "side": "profile-left"}"#,
        );
        let exposure = report.exposure.unwrap();
        assert_eq!(exposure.lights[0].lux, 0.0);
        assert_eq!(exposure.key.as_deref(), Some("fill"));
    }

    #[test]
    fn a_spot_lights_only_inside_its_cone() {
        let spot = |aim: &str| {
            format!(
                r#"{{"id": "spot", "type": "spot", "position": [0, 1.5912, 2], "aim": {aim}, "candela": 400, "cone_deg": 40}}"#
            )
        };
        let shot = r#"{"id": "1", "subject": "MARA", "size": "medium"}"#;
        let on = report_of("", &spot("[0, 1.5912, 0]"), "", shot)
            .exposure
            .unwrap();
        assert!(close(on.incident_lux, 100.0, 0.01));
        let off = report_of("", &spot("[2, 1.5912, 0]"), "", shot)
            .exposure
            .unwrap();
        assert_eq!(off.incident_lux, 0.0);
        assert_eq!(off.key, None);
    }

    #[test]
    fn a_light_with_an_ies_file_is_metered_by_its_measured_spread() {
        // 1000 cd along the axis, falling evenly to nothing at 60 degrees.
        let lamp = "TILT=NONE\n1 -1 1 3 1 1 2 0 0 0\n1 1 0\n0 60 90\n0\n1000 0 0\n";
        let read = |name: &str| match name {
            "lamps/down.ies" => Ok(lamp.as_bytes().to_vec()),
            "lamps/bad.ies" => Ok(b"not a lamp".to_vec()),
            other => Err(format!("there is no {other}")),
        };
        let build = |light: &str| {
            let text = format!(
                r#"{{"corrode": 1, "name": "t", "picture": {{"width": 1920, "height": 1080}},
                "camera": {{"filmback": "full-frame", "lens_mm": 50}},
                "sets": {{"s": {{
                    "surroundings": {{"sky": [0, 0, 0], "ground": [0, 0, 0]}},
                    "objects": [
                        {{"id": "floor", "type": "floor", "size": [40, 40]}},
                        {{"id": "MARA", "type": "figure", "height": 1.7}}],
                    "lights": [{{"id": "lamp", "position": [0, 1.5912, 2], {light}}}]}}}},
                "sequences": [{{"name": "a", "scenes": [{{"name": "1", "set": "s", "shots": [
                    {{"id": "1", "subject": "MARA", "size": "medium"}}]}}]}}]}}"#
            );
            let project = Project::from_json(&text).map_err(|problems| problems.join("; "))?;
            let entry = project.shots()[0];
            let mut stage = Stage::build_from(&project.sets["s"], &read)?;
            stage.pose(entry.shot, 0.0);
            let camera = ShotCamera::resolve(&project, entry.shot, &stage).unwrap();
            let lux = report(&project, &entry, &stage, &camera, 0)
                .exposure
                .unwrap()
                .incident_lux;
            Ok::<f64, String>(lux)
        };
        let file = r#""ies": "lamps/down.ies""#;
        // On the axis, two metres off: 1000 / 4.
        let on = build(&format!(r#""type": "spot", "aim": [0, 1.5912, 0], {file}"#)).unwrap();
        assert!(close(on, 250.0, 0.01), "{on}");
        // Thirty degrees off the axis the lamp gives half as much.
        let aside = r#""aim": [1.1547, 1.5912, 0]"#;
        let off = build(&format!(r#""type": "point", {aside}, {file}"#)).unwrap();
        assert!(close(off, 125.0, 0.3), "{off}");
        // A peak can be given, or the whole output.
        let dimmed = build(&format!(
            r#""type": "point", {aside}, {file}, "candela": 400"#
        ));
        assert!(close(dimmed.unwrap(), 50.0, 0.15));
        let lumens = corrode_core::ies::Photometry::parse(lamp).unwrap().lumens();
        let doubled = build(&format!(
            r#""type": "point", {aside}, {file}, "lumens": {}"#,
            lumens * 2.0
        ));
        assert!(close(doubled.unwrap(), 250.0, 0.6));
        // With nowhere to aim it shines straight down, past her.
        let down = build(&format!(
            r#""type": "point", "aim": [0, 1.5912, 2], {file}"#
        ));
        assert_eq!(down.unwrap(), 0.0);

        for (light, expected) in [
            (
                r#""type": "point", "ies": "lamps/none.ies""#,
                "light \"lamp\": lamps/none.ies: there is no lamps/none.ies",
            ),
            (
                r#""type": "point", "ies": "lamps/bad.ies""#,
                "light \"lamp\": lamps/bad.ies: this is not an IES file",
            ),
            (
                r#""type": "sun", "lux": 5, "aim": [0, 0, 0], "ies": "lamps/down.ies""#,
                "a sun cannot take an \"ies\" file",
            ),
            (
                r#""type": "spot", "aim": [0, 0, 0], "cone_deg": 30, "ies": "lamps/down.ies""#,
                "give \"ies\" or \"cone_deg\", not both",
            ),
            (
                r#""type": "point", "candela": 0, "ies": "lamps/down.ies""#,
                "must be greater than 0",
            ),
        ] {
            let problem = build(light).unwrap_err();
            assert!(
                problem.contains(expected),
                "wanted {expected:?} in {problem:?}"
            );
        }
    }

    #[test]
    fn says_what_is_in_the_picture_and_what_is_hidden() {
        let objects = r#",
            {"id": "post", "type": "box", "size": [0.3, 2.5, 0.3], "position": [0, 0, -3]},
            {"id": "far", "type": "box", "size": [1, 1, 1], "position": [30, 0, 0]},
            {"id": "behind", "type": "box", "size": [1, 1, 1], "position": [0, 0, 20]}"#;
        let report = report_of(
            objects,
            KEY,
            "",
            r#"{"id": "1", "subject": "MARA", "size": "cowboy"}"#,
        );
        let find = |id: &str| {
            report
                .objects
                .iter()
                .find(|object| object.id == id)
                .unwrap()
        };

        // Her head and trunk are in the picture; her legs are cut off.
        let mara = find("MARA");
        assert!(
            mara.in_picture > 0.4 && mara.in_picture < 0.95,
            "{}",
            mara.in_picture
        );
        assert!(mara.hidden < 0.01);
        let [left, top, right, bottom] = mara.bounds.unwrap();
        assert!(left > 0.3 && right < 0.7 && top > 0.0 && top < 0.1 && bottom > 1.0);

        // The post stands right behind her, mostly covered.
        let post = find("post");
        assert!(post.in_picture > 0.3);
        assert!(post.hidden > 0.3, "{}", post.hidden);
        // Off to the side, and behind the camera.
        assert_eq!(find("far").in_picture, 0.0);
        assert_eq!(find("far").bounds, None);
        assert_eq!(find("behind").in_picture, 0.0);
        assert!(report.problems.is_empty());
    }
}
