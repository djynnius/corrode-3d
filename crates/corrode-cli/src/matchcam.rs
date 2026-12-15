//! `corrode match`: where the camera stood, from marks on a picture.

use std::path::PathBuf;

use corrode_core::frame::Frame;
use corrode_core::glam::{DVec2, DVec3};
use corrode_film::burnin::draw_text;
use corrode_film::matching::{self, Line, Marks, Point};
use corrode_film::solve::Gate;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::refs::Draft;
use crate::{MatchArgs, Report, film};

/// Where something is in the world: in metres, or at an object of the
/// set, or both (the object's place plus so much).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    #[serde(default)]
    world: Option<[f64; 3]>,
    #[serde(default)]
    object: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PointMark {
    #[serde(default)]
    name: String,
    /// Pixels from the picture's top left corner.
    image: [f64; 2],
    #[serde(flatten)]
    place: PlaceFields,
}

/// `world` and `object`, as they sit beside a point's other fields.
#[derive(Deserialize)]
struct PlaceFields {
    #[serde(default)]
    world: Option<[f64; 3]>,
    #[serde(default)]
    object: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LineMark {
    #[serde(default)]
    name: String,
    image: [[f64; 2]; 2],
    world: [Place; 2],
}

/// The marks file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MarksFile {
    /// The picture the marks were made on.
    #[serde(default)]
    image: Option<PathBuf>,
    /// Its size in pixels, if the picture itself is not given.
    #[serde(default)]
    size: Option<[f64; 2]>,
    /// The focal length, if it is known.
    #[serde(default)]
    lens_mm: Option<f64>,
    #[serde(default)]
    points: Vec<PointMark>,
    #[serde(default)]
    lines: Vec<LineMark>,
}

#[derive(Serialize)]
struct CameraFound {
    position: [f64; 3],
    look_at: [f64; 3],
    lens_mm: f64,
    /// Roll, as a shot's `dutch_deg`.
    dutch_deg: f64,
    /// Degrees the camera looks up, or down if negative.
    tilt_deg: f64,
    horizontal_fov_deg: f64,
    /// Height of the lens above the floor at 0.
    height_m: f64,
}

#[derive(Serialize)]
struct MarkFit {
    name: String,
    error_px: f64,
}

#[derive(Serialize)]
pub struct Matched {
    camera: CameraFound,
    /// How far the marks are from where this camera puts them.
    rms_px: f64,
    worst_px: f64,
    marks: Vec<MarkFit>,
    /// How far the camera would move if each mark were a pixel off.
    position_slack_m: Option<f64>,
    warnings: Vec<String>,
    /// The shot the camera was written to.
    applied_to: Option<String>,
    /// The picture with the marks drawn on it: green where they were
    /// made, red where this camera puts them.
    check: Option<String>,
}

impl Report for Matched {
    fn print_text(&self) {
        let camera = &self.camera;
        let [x, y, z] = camera.position;
        println!(
            "Camera at ({x:.3}, {y:.3}, {z:.3}), {:.1} mm lens ({:.1} degrees across), \
             tilted {:.1} degrees, rolled {:.1}.",
            camera.lens_mm, camera.horizontal_fov_deg, camera.tilt_deg, camera.dutch_deg
        );
        println!(
            "The marks are {:.1} pixels off on average, {:.1} at worst.",
            self.rms_px, self.worst_px
        );
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
        if let Some(shot) = &self.applied_to {
            println!("Wrote the camera to shot {shot}.");
        }
        if let Some(check) = &self.check {
            println!(
                "Wrote {check}: green is where each mark was made, red where the camera puts it."
            );
        }
    }

    fn pictures(&self) -> Vec<PathBuf> {
        self.check.iter().map(PathBuf::from).collect()
    }
}

fn rounded(value: f64, places: i32) -> f64 {
    let scale = 10_f64.powi(places);
    // Adding 0 turns a rounded -0 into 0.
    (value * scale).round() / scale + 0.0
}

/// A straight stroke, a few pixels wide.
fn stroke(frame: &mut Frame, from: DVec2, to: DVec2, color: [u8; 3], width: i64) {
    let steps = (to - from).length().ceil().max(1.0) as usize;
    for step in 0..=steps {
        let at = from.lerp(to, step as f64 / steps as f64);
        for dy in -width / 2..=width / 2 {
            for dx in -width / 2..=width / 2 {
                let (x, y) = (at.x.round() as i64 + dx, at.y.round() as i64 + dy);
                if x >= 0 && y >= 0 && x < i64::from(frame.width) && y < i64::from(frame.height) {
                    let index = (y as usize * frame.width as usize + x as usize) * 4;
                    frame.rgba[index..index + 3].copy_from_slice(&color);
                }
            }
        }
    }
}

const MADE: [u8; 3] = [40, 220, 70];
const FOUND: [u8; 3] = [240, 50, 40];

pub fn run(args: &MatchArgs) -> Result<Matched, String> {
    let project = film::load(&args.project)?;
    let folder = film::folder_of(&args.project);

    // The marks: a file, or the JSON itself.
    let text = if args.marks.trim_start().starts_with('{') {
        args.marks.clone()
    } else {
        std::fs::read_to_string(&args.marks)
            .map_err(|error| format!("could not read {}: {error}", args.marks))?
    };
    let file: MarksFile =
        serde_json::from_str(&text).map_err(|error| format!("the marks are not right: {error}"))?;

    let shot = match &args.shot {
        Some(id) => Some(project.shot(id)?),
        None => None,
    };
    // The set the marks' objects are on.
    let set = match &shot {
        Some(entry) => project.sets.get(&entry.scene.set),
        None if project.sets.len() == 1 => project.sets.values().next(),
        None => None,
    };
    let place = |world: &Option<[f64; 3]>, object: &Option<String>, of: &str| {
        let mut at = DVec3::from(world.unwrap_or_default());
        match object {
            Some(id) => {
                let set = set.ok_or(
                    "to mark an object, say which shot this is for with --shot, \
                     so that its set is known",
                )?;
                let found = set.objects.iter().find(|object| object.id == *id);
                let object = found.ok_or_else(|| {
                    let ids: Vec<&str> = set.objects.iter().map(|o| o.id.as_str()).collect();
                    format!(
                        "{of}: there is no object \"{id}\" on the set. Objects: {}",
                        ids.join(", ")
                    )
                })?;
                at += DVec3::from(object.position.map(f64::from));
            }
            None if world.is_none() => {
                return Err(format!("{of}: give \"world\", \"object\", or both"));
            }
            None => {}
        }
        Ok(at)
    };

    // The picture: named in the marks, or the shot's first reference.
    let image = file.image.clone().or_else(|| {
        let entry = shot.as_ref()?;
        entry.shot.references.iter().find_map(|reference| {
            let name = reference.file.to_ascii_lowercase();
            [".png", ".jpg", ".jpeg"]
                .iter()
                .any(|end| name.ends_with(end))
                .then(|| PathBuf::from(&reference.file))
        })
    });
    let picture = match &image {
        Some(path) => {
            let path = if path.is_absolute() || path.is_file() {
                path.clone()
            } else {
                folder.join(path)
            };
            let bytes = std::fs::read(&path)
                .map_err(|error| format!("could not read {}: {error}", path.display()))?;
            Some(Frame::decode(&bytes).map_err(|error| format!("{}: {error}", path.display()))?)
        }
        None => None,
    };
    let (width, height) = match (&picture, file.size) {
        (Some(picture), _) => (f64::from(picture.width), f64::from(picture.height)),
        (None, Some([width, height])) => (width, height),
        (None, None) => {
            return Err(
                "the marks need the picture they were made on (\"image\") or its size \
                 in pixels (\"size\")"
                    .into(),
            );
        }
    };

    let gate = Gate::of(&project);
    let mut marks = Marks {
        width,
        height,
        known_width_over_focal: file.lens_mm.map(|lens| gate.width_seen_mm() / lens),
        ..Marks::default()
    };
    if file
        .lens_mm
        .is_some_and(|lens| lens.is_nan() || lens <= 0.0)
    {
        return Err("\"lens_mm\" must be more than 0".into());
    }
    let mut names = Vec::new();
    for (index, point) in file.points.iter().enumerate() {
        let of = format!("point {}", index + 1);
        marks.points.push(Point {
            image: DVec2::from(point.image),
            world: place(&point.place.world, &point.place.object, &of)?,
        });
        names.push(if point.name.is_empty() {
            of
        } else {
            point.name.clone()
        });
    }
    for (index, line) in file.lines.iter().enumerate() {
        let of = format!("line {}", index + 1);
        let [a, b] = &line.world;
        marks.lines.push(Line {
            image: line.image.map(DVec2::from),
            world: [
                place(&a.world, &a.object, &of)?,
                place(&b.world, &b.object, &of)?,
            ],
        });
        names.push(if line.name.is_empty() {
            of
        } else {
            line.name.clone()
        });
    }

    let found = matching::solve_camera(&marks)?;
    let pose = found.pose;
    let mut warnings = found.warnings.clone();
    // Name marks in warnings as the report does.
    if let Some(worst) = found.errors_px.iter().position(|e| *e == found.worst_px)
        && let Some(warning) = warnings
            .iter_mut()
            .find(|w| w.contains("The worst is mark"))
    {
        *warning = warning.replace(
            &format!("mark {}", worst + 1),
            &format!("\"{}\"", names[worst]),
        );
    }
    let shape = width / height;
    if (shape / gate.aspect - 1.0).abs() > 0.02 {
        warnings.push(format!(
            "the picture is {shape:.2} times as wide as it is high and the project's is {:.2}; \
             the lens is worked out as if the picture showed the project's full width",
            gate.aspect
        ));
    }
    let lens_mm = pose.focal_px / width * gate.width_seen_mm();
    if !(4.0..=2000.0).contains(&lens_mm) {
        warnings.push(format!(
            "a {lens_mm:.0} mm lens is not a likely one; check the marks, or give the lens"
        ));
    }

    // Look at a point as far off as the marks are.
    let middle = marks
        .points
        .iter()
        .map(|point| point.world)
        .chain(marks.lines.iter().flat_map(|line| line.world))
        .fold((DVec3::ZERO, 0.0), |(sum, count), at| {
            (sum + at, count + 1.0)
        });
    let depth = (middle.0 / middle.1 - pose.position)
        .dot(pose.forward())
        .max(0.5);
    let look_at = pose.position + pose.forward() * depth;
    let camera = CameraFound {
        position: pose.position.to_array().map(|v| rounded(v, 4)),
        look_at: look_at.to_array().map(|v| rounded(v, 4)),
        lens_mm: rounded(lens_mm, 2),
        dutch_deg: rounded(pose.roll_deg(), 2),
        tilt_deg: rounded(pose.tilt_deg(), 2),
        horizontal_fov_deg: rounded(2.0 * (width / 2.0 / pose.focal_px).atan().to_degrees(), 2),
        height_m: rounded(pose.position.y, 3),
    };

    // The picture with the marks on it, to check by eye.
    let check = match &args.output {
        Some(output) => {
            let mut sheet = picture
                .clone()
                .unwrap_or_else(|| Frame::filled(width as u32, height as u32, [60, 60, 64]));
            let scale = (sheet.width.max(sheet.height) / 700).max(1);
            let arm = f64::from(6 * scale);
            let thick = i64::from(scale);
            for (index, point) in marks.points.iter().enumerate() {
                let (at, _) = pose.project(point.world, width, height);
                let made = point.image;
                for (centre, color, turn) in [(made, MADE, 0.0), (at, FOUND, 1.0)] {
                    // A plus where it was marked, a cross where it is put.
                    let (a, b) = if turn == 0.0 {
                        (DVec2::new(arm, 0.0), DVec2::new(0.0, arm))
                    } else {
                        (DVec2::new(arm, arm) * 0.7, DVec2::new(arm, -arm) * 0.7)
                    };
                    stroke(&mut sheet, centre - a, centre + a, color, thick);
                    stroke(&mut sheet, centre - b, centre + b, color, thick);
                }
                draw_text(
                    &mut sheet,
                    (made.x + arm) as i64,
                    (made.y + arm * 0.5) as i64,
                    scale,
                    &(index + 1).to_string(),
                    MADE,
                );
            }
            for line in &marks.lines {
                stroke(&mut sheet, line.image[0], line.image[1], MADE, thick);
                let (a, depth_a) = pose.project(line.world[0], width, height);
                let (b, depth_b) = pose.project(line.world[1], width, height);
                if depth_a > 0.0 && depth_b > 0.0 {
                    stroke(&mut sheet, a, b, FOUND, thick);
                }
            }
            let png = sheet.to_png().map_err(|error| error.to_string())?;
            std::fs::write(output, png)
                .map_err(|error| format!("could not write {}: {error}", output.display()))?;
            Some(output.display().to_string())
        }
        None => None,
    };

    let mut applied_to = None;
    if args.apply {
        let id = args
            .shot
            .as_ref()
            .ok_or("--apply needs --shot, to say which shot gets the camera")?;
        let mut draft = Draft::open(&args.project, false)?;
        let shot = draft
            .shot(id)
            .ok_or_else(|| format!("there is no shot \"{id}\" in the project"))?;
        shot.insert(
            "camera".into(),
            json!({ "position": camera.position, "look_at": camera.look_at }),
        );
        shot.insert("lens_mm".into(), json!(camera.lens_mm));
        if camera.dutch_deg.abs() >= 0.05 {
            shot.insert("dutch_deg".into(), json!(camera.dutch_deg));
        } else {
            shot.remove("dutch_deg");
        }
        // The camera is placed now: what would have placed it is put
        // aside, and said so that nothing is lost unseen.
        let mut dropped = Vec::new();
        for field in [
            "size",
            "angle",
            "height",
            "side",
            "thirds",
            "headroom",
            "from",
            "foreground",
            "move",
        ] {
            if shot.remove(field).is_some() {
                dropped.push(field);
            }
        }
        if !dropped.is_empty() {
            warnings.push(format!(
                "shot {id} had these set, which place a camera themselves; they were removed \
                 in favour of the matched camera: {}",
                dropped.join(", ")
            ));
        }
        draft.save()?;
        applied_to = Some(id.clone());
    }

    Ok(Matched {
        camera,
        rms_px: rounded(found.rms_px, 2),
        worst_px: rounded(found.worst_px, 2),
        marks: names
            .into_iter()
            .zip(&found.errors_px)
            .map(|(name, error)| MarkFit {
                name,
                error_px: rounded(*error, 2),
            })
            .collect(),
        position_slack_m: found
            .position_slack_m
            .is_finite()
            .then(|| rounded(found.position_slack_m, 3)),
        warnings,
        applied_to,
        check,
    })
}
