//! `corrode plan` and `corrode sheet`: a set drawn from above, and a page
//! for each shot with its still, its numbers and its plan.

use std::path::PathBuf;

use corrode_core::frame::Frame;
use corrode_core::render::Exposure;
use corrode_film::burnin::{draw_text, text_width};
use corrode_film::compare::{Fit, fitted};
use corrode_film::plan::{Drawing, PlanCamera, Side};
use corrode_film::project::{Project, ShotRef};
use corrode_film::query;
use corrode_film::solve::{Gate, ShotCamera};
use corrode_film::stage::Stage;
use serde::Serialize;

use crate::film::{self, Stages, Studio};
use crate::{PlanArgs, Report, SheetArgs, SideArg};

/// A shot's camera as the plan draws it: where it starts, where a move
/// takes it, and what it takes in as far as its subject.
fn plan_camera(
    project: &Project,
    entry: &ShotRef<'_>,
    stage: &Stage,
    camera: &ShotCamera,
) -> PlanCamera {
    let gate = Gate::of(project);
    let start = camera.at(project, entry.shot, stage, 0.0);
    let last = f64::from(entry.frames.saturating_sub(1));
    let end = camera
        .moves(entry.shot)
        .then(|| camera.at(project, entry.shot, stage, last).view(&gate));
    PlanCamera {
        label: entry.shot.id.clone(),
        start: start.view(&gate),
        end,
        aspect: gate.aspect as f32,
        reach_m: start.focus_m.map_or(3.0, |focus| focus as f32),
    }
}

#[derive(Serialize)]
pub struct PlanMade {
    file: String,
    set: String,
    /// The shots whose cameras are drawn.
    shots: Vec<String>,
    /// Width and height of what is drawn, in metres.
    size_m: [f32; 2],
    warnings: Vec<String>,
}

impl Report for PlanMade {
    fn print_text(&self) {
        println!(
            "Wrote {}: set \"{}\", {:.1} by {:.1} m, with {} camera{}.",
            self.file,
            self.set,
            self.size_m[0],
            self.size_m[1],
            self.shots.len(),
            if self.shots.len() == 1 { "" } else { "s" }
        );
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
    }

    fn pictures(&self) -> Vec<PathBuf> {
        if self.file.to_ascii_lowercase().ends_with(".png") {
            vec![PathBuf::from(&self.file)]
        } else {
            Vec::new()
        }
    }
}

pub fn plan(args: &PlanArgs) -> Result<PlanMade, String> {
    let project = film::load(&args.project)?;
    let all = project.shots();
    let mut warnings = Vec::new();

    // Which set, and which shots on it.
    let chosen: Vec<&ShotRef<'_>> = if args.shot.is_empty() {
        let set = match (&args.set, project.sets.len()) {
            (Some(set), _) if project.sets.contains_key(set) => set.clone(),
            (Some(set), _) => {
                let names: Vec<&str> = project.sets.keys().map(String::as_str).collect();
                return Err(format!(
                    "there is no set \"{set}\". Sets: {}.",
                    names.join(", ")
                ));
            }
            (None, 1) => project.sets.keys().next().expect("there is one").clone(),
            (None, _) => {
                let names: Vec<&str> = project.sets.keys().map(String::as_str).collect();
                return Err(format!(
                    "say which set to draw with --set, or which shots with --shot. Sets: {}.",
                    names.join(", ")
                ));
            }
        };
        all.iter().filter(|entry| entry.scene.set == set).collect()
    } else {
        let mut chosen = Vec::new();
        for id in &args.shot {
            let entry = all
                .iter()
                .find(|entry| entry.shot.id == *id)
                .ok_or_else(|| project.shot(id).unwrap_err())?;
            chosen.push(entry);
        }
        if let Some(other) = chosen.iter().find(|e| e.scene.set != chosen[0].scene.set) {
            return Err(format!(
                "shots \"{}\" and \"{}\" are on different sets, so they cannot share a plan",
                chosen[0].shot.id, other.shot.id
            ));
        }
        chosen
    };
    let set = match (chosen.first(), &args.set) {
        (Some(entry), _) => entry.scene.set.clone(),
        (None, Some(set)) => set.clone(),
        (None, None) => project.sets.keys().next().cloned().unwrap_or_default(),
    };

    let mut stages = Stages::new(&project, &args.project);
    let mut cameras = Vec::new();
    let mut shots = Vec::new();
    for entry in &chosen {
        if entry.shot.is_stub() {
            warnings.push(format!(
                "shot \"{}\" is not blocked yet, so it has no camera to draw",
                entry.shot.id
            ));
            continue;
        }
        match stages.open(entry) {
            Ok((stage, camera)) => {
                cameras.push(plan_camera(&project, entry, stage, &camera));
                shots.push(entry.shot.id.clone());
            }
            Err(error) => warnings.push(error),
        }
    }
    // Drawn as the first shot has it, or as the set stands.
    let stage = match chosen.iter().find(|entry| !entry.shot.is_stub()) {
        Some(entry) => stages.open(entry)?.0,
        None => stages.set(&set)?,
    };
    warnings.extend(stage.warnings.iter().cloned());

    let side = match args.view {
        SideArg::Top => Side::Top,
        SideArg::Front => Side::Front,
        SideArg::Side => Side::Right,
    };
    let drawing = Drawing::of(stage, &cameras, side);
    let size = drawing.size_m();
    let is_svg = args
        .output
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
    let bytes = if is_svg {
        drawing.to_svg(args.width).into_bytes()
    } else {
        let height = ((args.width as f32 * size.y / size.x).round() as u32).clamp(1, 16_384);
        drawing
            .to_frame(args.width, height)
            .to_png()
            .map_err(|error| error.to_string())?
    };
    std::fs::write(&args.output, bytes)
        .map_err(|error| format!("could not write {}: {error}", args.output.display()))?;
    Ok(PlanMade {
        file: args.output.display().to_string(),
        set,
        shots,
        size_m: [size.x, size.y],
        warnings,
    })
}

// ---------------------------------------------------------------------------

/// What a shot sheet says about its shot, also given as data.
#[derive(Serialize)]
struct SheetMade {
    shot: String,
    file: String,
    lens_mm: Option<f64>,
    t_stop: Option<f64>,
    focus_m: Option<f64>,
    camera_height_m: Option<f32>,
    tilt_deg: Option<f32>,
    distance_to_subject_m: Option<f64>,
    size: Option<&'static str>,
    seconds: f64,
    problems: Vec<String>,
}

#[derive(Serialize)]
pub struct SheetsMade {
    folder: String,
    sheets: Vec<SheetMade>,
    adapter: Option<crate::doctor::Adapter>,
    warnings: Vec<String>,
}

impl Report for SheetsMade {
    fn print_text(&self) {
        for sheet in &self.sheets {
            println!("{:<6} {}", sheet.shot, sheet.file);
        }
        println!(
            "Wrote {} shot sheets to {}.",
            self.sheets.len(),
            self.folder
        );
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
    }

    fn pictures(&self) -> Vec<PathBuf> {
        self.sheets
            .iter()
            .map(|sheet| PathBuf::from(&sheet.file))
            .collect()
    }
}

const PAGE: [u8; 3] = [250, 250, 248];
const INK: [u8; 3] = [30, 32, 36];
const FAINT: [u8; 3] = [120, 122, 128];
const WRONG: [u8; 3] = [190, 60, 30];

/// Break text into lines of no more than `most` letters, at spaces.
fn wrapped(text: &str, most: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("there is always a line");
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > most {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

/// A file name for a shot: its id, with anything a file system might
/// mind replaced.
pub(crate) fn file_name(id: &str) -> String {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}.png")
}

pub fn sheets(args: &SheetArgs) -> Result<SheetsMade, String> {
    let project = film::load(&args.project)?;
    let all = project.shots();
    let chosen: Vec<&ShotRef<'_>> = if args.shot.is_empty() {
        all.iter().collect()
    } else {
        let mut chosen = Vec::new();
        for id in &args.shot {
            chosen.push(
                all.iter()
                    .find(|entry| entry.shot.id == *id)
                    .ok_or_else(|| project.shot(id).unwrap_err())?,
            );
        }
        chosen
    };
    if chosen.is_empty() {
        return Err("the project has no shots to make sheets of".into());
    }
    std::fs::create_dir_all(&args.output)
        .map_err(|error| format!("could not make {}: {error}", args.output.display()))?;

    let gate = Gate::of(&project);
    let width = args.width;
    let scale = (width / 900).max(1);
    let margin = 12 * scale;
    let line = 11 * scale;
    // The still takes three fifths of the width; the plan the rest.
    let still_width = (width - 3 * margin) * 3 / 5;
    let still_height = ((f64::from(still_width) / gate.aspect).round() as u32).max(1);
    let plan_width = width - 3 * margin - still_width;
    let top = 3 * margin + 7 * scale;

    let folder = film::folder_of(&args.project);
    let mut stages = Stages::new(&project, &args.project);
    let mut studio: Option<Studio> = None;
    let mut encoding = corrode_core::grade::Encoding::Display;
    let mut made = Vec::new();
    let mut warnings = Vec::new();
    for entry in chosen {
        let shot = entry.shot;
        let seconds = project
            .frame_rate()
            .frame_start_seconds(u64::from(entry.frames));
        let mut rows: Vec<(String, String)> = Vec::new();
        let mut problems = Vec::new();
        let mut data = SheetMade {
            shot: shot.id.clone(),
            file: args.output.join(file_name(&shot.id)).display().to_string(),
            lens_mm: None,
            t_stop: None,
            focus_m: None,
            camera_height_m: None,
            tilt_deg: None,
            distance_to_subject_m: None,
            size: None,
            seconds,
            problems: Vec::new(),
        };

        let (still, plan) = if shot.is_stub() {
            // Not blocked: its panel stands for the still, and the set
            // is drawn without a camera.
            let panel = shot.references.iter().find_map(|reference| {
                let bytes = std::fs::read(folder.join(&reference.file)).ok()?;
                Frame::decode(&bytes).ok()
            });
            let still = match &panel {
                Some(panel) => fitted(panel, still_width, still_height, Fit::Contain),
                None => Frame::filled(still_width, still_height, [40, 40, 44]),
            };
            problems.push("not blocked yet: it needs a subject or a camera".to_owned());
            let stage = stages.set(&entry.scene.set)?;
            (still, Drawing::of(stage, &[], Side::Top))
        } else {
            let (stage, camera) = stages.open(entry)?;
            let report = query::report(&project, entry, stage, &camera, 0);
            let state = camera.at(&project, shot, stage, 0.0);
            if studio.is_none() {
                let mut opened = Studio::open()?;
                encoding = opened.dress(&project, &args.project, None)?;
                studio = Some(opened);
            }
            let studio = studio.as_mut().expect("just opened");
            let exposure = query::exposure_settings(&project, shot)
                .map_or(Exposure::Relative, Exposure::Physical);
            let uploaded = studio.renderer.upload(&stage.scene);
            let still = studio
                .renderer
                .render_frame(
                    &uploaded,
                    &state.view(&gate),
                    &film::plain_settings(exposure, encoding),
                    still_width,
                    still_height,
                )
                .map_err(|error| error.to_string())?;
            let plan = Drawing::of(
                stage,
                &[plan_camera(&project, entry, stage, &camera)],
                Side::Top,
            );

            let stop = shot.t_stop.or(project.camera.t_stop);
            data.lens_mm = Some(report.camera.focal_length_mm);
            data.t_stop = stop;
            data.camera_height_m = Some(report.camera.position[1]);
            data.tilt_deg = Some(report.camera.tilt_deg);
            rows.push((
                "LENS".into(),
                if report.camera.squeeze > 1.0 {
                    format!(
                        "{} MM, {}X ANAMORPHIC",
                        report.camera.focal_length_mm, report.camera.squeeze
                    )
                } else {
                    format!("{} MM", report.camera.focal_length_mm)
                },
            ));
            rows.push((
                "STOP".into(),
                stop.map_or("-".into(), |stop| format!("T{stop}")),
            ));
            match &report.focus {
                Some(focus) => {
                    data.focus_m = Some(focus.distance_m);
                    let far = focus
                        .far_m
                        .map_or("INFINITY".into(), |far| format!("{far:.2} M"));
                    rows.push((
                        "FOCUS".into(),
                        format!(
                            "{:.2} M (SHARP {:.2} M TO {far})",
                            focus.distance_m, focus.near_m
                        ),
                    ));
                }
                None => rows.push(("FOCUS".into(), "EVERYTHING SHARP".into())),
            }
            rows.push((
                "CAMERA HEIGHT".into(),
                format!("{:.2} M", report.camera.position[1]),
            ));
            rows.push(("TILT".into(), format!("{:.1} DEG", report.camera.tilt_deg)));
            if report.camera.roll_deg.abs() >= 0.05 {
                rows.push(("ROLL".into(), format!("{:.1} DEG", report.camera.roll_deg)));
            }
            rows.push((
                "FIELD OF VIEW".into(),
                format!("{:.1} DEG ACROSS", report.camera.horizontal_fov_deg),
            ));
            if let Some(subject) = &report.subject {
                data.distance_to_subject_m = Some(subject.distance_m);
                data.size = Some(subject.size);
                rows.push((
                    "SUBJECT".into(),
                    format!("{}, {:.2} M FROM THE LENS", subject.id, subject.distance_m),
                ));
                rows.push(("SIZE".into(), subject.size.replace('-', " ")));
            }
            if let Some(a_move) = &shot.camera_move {
                let kind = serde_json::to_value(a_move.kind)
                    .ok()
                    .and_then(|kind| kind.as_str().map(|kind| kind.replace('-', " ")))
                    .unwrap_or_default();
                let amount = match (a_move.distance_m, a_move.angle_deg) {
                    (Some(metres), _) => format!(" {metres} M"),
                    (_, Some(degrees)) => format!(" {degrees} DEG"),
                    _ => String::new(),
                };
                rows.push(("MOVE".into(), format!("{kind}{amount}")));
            }
            if let Some(rig) = &shot.rig {
                let kind = serde_json::to_value(rig.kind)
                    .ok()
                    .and_then(|kind| kind.as_str().map(str::to_owned))
                    .unwrap_or_default();
                rows.push(("RIG".into(), kind));
            }
            if let Some(exposure) = &report.exposure {
                let mut light = format!("{:.0} LUX ON THE SUBJECT", exposure.incident_lux);
                if let Some(key) = &exposure.key {
                    light.push_str(&format!(", KEY {key}"));
                }
                if let Some(over) = exposure.stops_over {
                    light.push_str(&format!(", {over:+.1} STOPS"));
                }
                rows.push(("LIGHT".into(), light));
            }
            problems.extend(report.problems.iter().cloned());
            (still, plan)
        };
        rows.push((
            "LENGTH".into(),
            format!("{seconds:.2} S ({} FRAMES)", entry.frames),
        ));

        // How much room the words need.
        let label_width = rows
            .iter()
            .map(|(label, _)| text_width(label, scale))
            .max()
            .unwrap_or(0)
            + 2 * margin;
        let letters = ((width - 2 * margin) / (6 * scale)) as usize;
        let notes = if shot.notes.is_empty() {
            Vec::new()
        } else {
            wrapped(&shot.notes, letters)
        };
        let wrongs: Vec<String> = problems
            .iter()
            .flat_map(|problem| wrapped(problem, letters))
            .collect();
        let half = rows.len().div_ceil(2);
        let words_top = top + still_height + margin;
        let height = words_top
            + half as u32 * line
            + (notes.len() + wrongs.len()) as u32 * line
            + 3 * margin;

        let mut page = Frame::filled(width, height, PAGE);
        let heading = format!("{} / {} / SHOT {}", project.name, entry.scene.name, shot.id);
        draw_text(
            &mut page,
            i64::from(margin),
            i64::from(margin),
            2 * scale,
            &heading,
            INK,
        );
        let time = project.timecode(entry.start_frame);
        draw_text(
            &mut page,
            i64::from(width - margin - text_width(&time, scale)),
            i64::from(margin + 3 * scale),
            scale,
            &time,
            FAINT,
        );
        page.paste(&still, margin, top);
        page.paste(
            &plan.to_frame(plan_width, still_height),
            2 * margin + still_width,
            top,
        );
        for (index, (label, value)) in rows.iter().enumerate() {
            let column = (index / half) as u32;
            let x = margin + column * (width - 2 * margin) / 2;
            let y = words_top + (index % half) as u32 * line;
            draw_text(&mut page, i64::from(x), i64::from(y), scale, label, FAINT);
            draw_text(
                &mut page,
                i64::from(x + label_width),
                i64::from(y),
                scale,
                value,
                INK,
            );
        }
        let mut y = words_top + half as u32 * line + margin;
        for (lines, color) in [(&notes, INK), (&wrongs, WRONG)] {
            for text in lines {
                draw_text(
                    &mut page,
                    i64::from(margin),
                    i64::from(y),
                    scale,
                    text,
                    color,
                );
                y += line;
            }
        }

        let png = page.to_png().map_err(|error| error.to_string())?;
        std::fs::write(&data.file, png)
            .map_err(|error| format!("could not write {}: {error}", data.file))?;
        data.problems = problems;
        made.push(data);
    }
    for (name, stage) in stages.built() {
        for warning in &stage.warnings {
            warnings.push(format!("set \"{name}\": {warning}"));
        }
    }
    Ok(SheetsMade {
        folder: args.output.display().to_string(),
        sheets: made,
        adapter: studio.map(|studio| studio.gpu.summary().into()),
        warnings,
    })
}

// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct SunFound {
    /// Degrees clockwise from north.
    azimuth_deg: f64,
    /// Degrees above the horizon.
    elevation_deg: f64,
    /// Light from the sun on a surface facing it.
    sun_lux: f64,
    /// Light from the sky on level ground.
    sky_lux: f64,
    /// Linear Rec.709, with a luminance of 1.
    sun_color: [f32; 3],
    /// What to put in a set's surroundings for this daylight.
    surroundings: serde_json::Value,
}

impl Report for SunFound {
    fn print_text(&self) {
        if self.elevation_deg <= -0.8 {
            println!(
                "The sun is {:.1} degrees below the horizon, bearing {:.1}. The sky gives {:.1} lux.",
                -self.elevation_deg, self.azimuth_deg, self.sky_lux
            );
        } else {
            println!(
                "The sun is {:.1} degrees up, bearing {:.1} degrees from north. It gives {:.0} lux, \
                 and the sky {:.0} more on level ground.",
                self.elevation_deg, self.azimuth_deg, self.sun_lux, self.sky_lux
            );
        }
    }
}

pub fn sun(args: &crate::SunArgs) -> Result<SunFound, String> {
    let spec = corrode_film::project::SunSpec {
        latitude: Some(args.latitude),
        longitude: Some(args.longitude),
        date: Some(args.date.clone()),
        time: Some(args.time.clone()),
        utc_offset: args.utc_offset,
        ..Default::default()
    };
    let at = spec.position()?;
    let daylight = corrode_core::sun::clear_sky(at.elevation_deg);
    let round = |value: f64, places: i32| {
        let scale = 10_f64.powi(places);
        (value * scale).round() / scale
    };
    Ok(SunFound {
        azimuth_deg: round(at.azimuth_deg, 2),
        elevation_deg: round(at.elevation_deg, 2),
        sun_lux: round(daylight.sun_lux, 0),
        sky_lux: round(daylight.sky_lux, 1),
        sun_color: daylight.sun_color,
        surroundings: serde_json::json!({ "sun": {
            "latitude": args.latitude,
            "longitude": args.longitude,
            "date": args.date,
            "time": args.time,
            "utc_offset": args.utc_offset,
        }}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_wrap_at_spaces_and_names_become_files() {
        assert_eq!(
            wrapped("one two three four", 9),
            ["one two", "three", "four"]
        );
        assert_eq!(wrapped("", 9), [""]);
        assert_eq!(wrapped("unbreakable", 4), ["unbreakable"]);
        assert_eq!(file_name("12B"), "12B.png");
        assert_eq!(file_name("3/a b"), "3_a_b.png");
    }
}
