//! Commands that work on a project file: `validate`, `shot`, `animatic`,
//! `example` and `schema`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use corrode_core::color::Display;
use corrode_core::frame::Frame;
use corrode_core::gpu::{self, Gpu};
use corrode_core::grade::Encoding;
use corrode_core::render::{Exposure, PICTURE_FORMAT, RenderSettings, Renderer, ToneMapping};
use corrode_film::burnin::{self, BurnIn};
use corrode_film::project::{Project, Shot, ShotRef};
use corrode_film::query::{self, ShotReport};
use corrode_film::solve::{Gate, ShotCamera};
use corrode_film::stage::{self, Stage};
use serde::Serialize;

use crate::doctor::Adapter;
use crate::reference::{self, ReferenceUsed};
use crate::{AnimaticArgs, DisplayArg, LookArgs, Report, ShotArgs, ToneMappingArg};

/// Moments across the open shutter that are traced for motion blur.
const SHUTTER_STEPS: usize = 16;
/// The same for each frame of an animatic, where there are many frames.
const ANIMATIC_SHUTTER_STEPS: usize = 8;

/// A graphics device and a renderer that makes pictures in memory.
pub(crate) struct Studio {
    pub(crate) gpu: Gpu,
    pub(crate) renderer: Renderer,
}

impl Studio {
    pub(crate) fn open() -> Result<Self, String> {
        let instance = gpu::instance(None);
        let gpu = pollster::block_on(Gpu::new(&instance, None)).map_err(|error| {
            format!("{error}. Run `corrode doctor` to see what this machine offers.")
        })?;
        let renderer = Renderer::new(&gpu, PICTURE_FORMAT);
        Ok(Self { gpu, renderer })
    }
}

/// Read a project, turning its problems into one message.
pub(crate) fn load(path: &Path) -> Result<Project, String> {
    Project::load(path).map_err(|problems| match problems.as_slice() {
        [only] => format!("{}: {only}", path.display()),
        many => format!(
            "{} has {} problems:\n- {}",
            path.display(),
            many.len(),
            many.join("\n- ")
        ),
    })
}

/// The folder a project's model files are looked for in.
pub(crate) fn folder_of(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_owned(),
        _ => PathBuf::from("."),
    }
}

/// Builds each set the first time a shot needs it.
pub(crate) struct Stages<'a> {
    project: &'a Project,
    folder: PathBuf,
    built: HashMap<String, Stage>,
}

impl<'a> Stages<'a> {
    pub(crate) fn new(project: &'a Project, path: &Path) -> Self {
        Self {
            project,
            folder: folder_of(path),
            built: HashMap::new(),
        }
    }

    /// A set by its name, built if it has not been.
    pub(crate) fn set(&mut self, name: &str) -> Result<&mut Stage, String> {
        if !self.built.contains_key(name) {
            let set = self
                .project
                .sets
                .get(name)
                .ok_or_else(|| format!("there is no set \"{name}\""))?;
            let mut stage = Stage::build(set, &self.folder)
                .map_err(|error| format!("set \"{name}\": {error}"))?;
            stage.frames_per_second = self.project.frame_rate().as_f64();
            self.built.insert(name.to_owned(), stage);
        }
        Ok(self.built.get_mut(name).expect("the set was just built"))
    }

    /// The sets built so far, by name.
    pub(crate) fn built(&self) -> impl Iterator<Item = (&String, &Stage)> {
        self.built.iter()
    }

    /// The set a shot is filmed on, posed at the shot's first frame, with
    /// the shot's camera worked out.
    pub(crate) fn open(&mut self, entry: &ShotRef<'_>) -> Result<(&mut Stage, ShotCamera), String> {
        let name = &entry.scene.set;
        if !self.built.contains_key(name) {
            let set = &self.project.sets[name];
            let mut stage = Stage::build(set, &self.folder)
                .map_err(|error| format!("set \"{name}\": {error}"))?;
            stage.frames_per_second = self.project.frame_rate().as_f64();
            self.built.insert(name.clone(), stage);
        }
        let stage = self.built.get_mut(name).expect("the set was just built");
        stage.pose(entry.shot, 0.0);
        let camera = ShotCamera::resolve(self.project, entry.shot, stage)
            .map_err(|error| format!("{}: {error}", entry.location()))?;
        Ok((stage, camera))
    }
}

/// Reasons the named shots cannot be filmed as described, each headed
/// by its shot.
pub(crate) fn shot_problems(project: &Project, path: &Path, ids: &[String]) -> Vec<String> {
    let mut stages = Stages::new(project, path);
    let mut problems = Vec::new();
    for id in ids {
        let Ok(entry) = project.shot(id) else {
            continue;
        };
        if entry.shot.is_stub() {
            continue;
        }
        match stages.open(&entry) {
            Ok((_, camera)) => problems.extend(
                camera
                    .problems
                    .iter()
                    .map(|problem| format!("shot \"{id}\": {problem}")),
            ),
            Err(problem) => problems.push(problem),
        }
    }
    problems
}

/// Render the first frame of each named shot into a folder, with
/// everything sharp, and say what was written. Shots not yet blocked
/// are left out.
pub(crate) fn stills(
    project: &Project,
    path: &Path,
    ids: &[String],
    folder: &Path,
    height: u32,
) -> Result<Vec<String>, String> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("could not make {}: {error}", folder.display()))?;
    let mut studio = Studio::open()?;
    let encoding = studio.dress(project, path, None)?;
    let mut stages = Stages::new(project, path);
    let gate = Gate::of(project);
    let (width, height) = picture_size(project, None, Some(height));
    let mut written = Vec::new();
    for id in ids {
        let entry = project.shot(id)?;
        if entry.shot.is_stub() {
            continue;
        }
        let (stage, camera) = stages.open(&entry)?;
        let mut view = camera.at(project, entry.shot, stage, 0.0).view(&gate);
        view.lens = None;
        let exposure = query::exposure_settings(project, entry.shot)
            .map_or(Exposure::Relative, Exposure::Physical);
        let uploaded = studio.renderer.upload(&stage.scene);
        let frame = studio
            .renderer
            .render_frame(
                &uploaded,
                &view,
                &plain_settings(exposure, encoding),
                width,
                height,
            )
            .map_err(|error| error.to_string())?;
        let file = folder.join(crate::sheets::file_name(id));
        std::fs::write(&file, frame.to_png().map_err(|error| error.to_string())?)
            .map_err(|error| format!("could not write {}: {error}", file.display()))?;
        written.push(file.display().to_string());
    }
    Ok(written)
}

/// Settings for a quick still with everything sharp.
pub(crate) fn plain_settings(exposure: Exposure, encoding: Encoding) -> RenderSettings {
    RenderSettings {
        exposure,
        encoding,
        ..RenderSettings::default()
    }
}

impl Studio {
    /// Take up the show's colour pipeline: the command's encoding and
    /// LUT, or else the project's. Gives back the encoding to render with.
    pub(crate) fn dress(
        &mut self,
        project: &Project,
        path: &Path,
        look: Option<&LookArgs>,
    ) -> Result<Encoding, String> {
        let shows = project.look.as_ref();
        let lut = match look.and_then(|look| look.lut.clone()) {
            Some(file) => Some(file),
            None => shows
                .and_then(|look| look.lut.as_ref())
                .map(|name| folder_of(path).join(name)),
        };
        match lut {
            Some(file) => self.renderer.set_lut(Some(&crate::read_lut(&file)?)),
            None => self.renderer.set_lut(None),
        }
        Ok(look
            .and_then(|look| look.encoding)
            .map(|encoding| encoding.encoding())
            .or(shows.map(|look| look.encoding()))
            .unwrap_or_default())
    }
}

fn settings(
    look: &LookArgs,
    exposure: Exposure,
    encoding: Encoding,
    lens_samples: u32,
) -> RenderSettings {
    RenderSettings {
        exposure,
        encoding,
        exposure_stops: look.exposure,
        tone_mapping: match look.tone_mapping {
            ToneMappingArg::Aces => ToneMapping::Aces,
            ToneMappingArg::Neutral => ToneMapping::Neutral,
            ToneMappingArg::None => ToneMapping::None,
        },
        display: match look.display {
            DisplayArg::Srgb => Display::Srgb,
            DisplayArg::Rec709 => Display::Rec709,
        },
        shadows: !look.no_shadows,
        lens_samples,
    }
}

/// The size to render at: what was asked for, keeping the project's shape
/// when only one side is given.
fn picture_size(project: &Project, width: Option<u32>, height: Option<u32>) -> (u32, u32) {
    let (full_width, full_height) = (project.picture.width, project.picture.height);
    let scaled = |side: u32, from: u32, to: u32| {
        ((u64::from(side) * u64::from(to) + u64::from(from) / 2) / u64::from(from)).max(1) as u32
    };
    match (width, height) {
        (Some(width), Some(height)) => (width, height),
        (Some(width), None) => (width, scaled(width, full_width, full_height)),
        (None, Some(height)) => (scaled(height, full_height, full_width), height),
        (None, None) => (full_width, full_height),
    }
}

// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct ShotSummary {
    id: String,
    sequence: String,
    scene: String,
    set: String,
    /// Frame of the whole film at which the shot starts, counting from 0.
    first_frame: u64,
    frames: u32,
    timecode: String,
    /// The shot size this amounts to, when the shot has a subject.
    size: Option<&'static str>,
    lens_mm: Option<f64>,
    problems: Vec<String>,
    notes: Vec<String>,
}

#[derive(Serialize)]
pub struct Validation {
    /// Whether the project can be filmed as written.
    ok: bool,
    name: Option<String>,
    frame_rate: Option<String>,
    /// Length of the whole film.
    frames: u64,
    seconds: f64,
    shots: Vec<ShotSummary>,
    /// Everything wrong, each with where it is and what to do about it.
    problems: Vec<String>,
    warnings: Vec<String>,
}

impl Report for Validation {
    fn print_text(&self) {
        for shot in &self.shots {
            println!(
                "{:<8} {}  {:>4} frames  {:<16} {}",
                shot.id,
                shot.timecode,
                shot.frames,
                shot.size.unwrap_or("-"),
                shot.lens_mm
                    .map_or(String::new(), |lens| format!("{lens} mm")),
            );
            for note in &shot.notes {
                println!("         note: {note}");
            }
        }
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
        if self.ok {
            println!(
                "OK: {} shots, {} frames, {:.1} s.",
                self.shots.len(),
                self.frames,
                self.seconds
            );
        } else {
            println!("{} problems:", self.problems.len());
            for problem in &self.problems {
                println!("- {problem}");
            }
        }
    }

    fn succeeded(&self) -> bool {
        self.ok
    }
}

pub fn validate(path: &Path) -> Validation {
    let mut validation = Validation {
        ok: false,
        name: None,
        frame_rate: None,
        frames: 0,
        seconds: 0.0,
        shots: Vec::new(),
        problems: Vec::new(),
        warnings: Vec::new(),
    };
    let project = match Project::load(path) {
        Ok(project) => project,
        Err(problems) => {
            validation.problems = problems;
            return validation;
        }
    };
    let rate = project.frame_rate();
    validation.name = Some(project.name.clone());
    validation.frame_rate = Some(rate.to_string());

    let mut stages = Stages::new(&project, path);
    for entry in project.shots() {
        validation.frames = entry.start_frame + u64::from(entry.frames);
        let mut summary = ShotSummary {
            id: entry.shot.id.clone(),
            sequence: entry.sequence.name.clone(),
            scene: entry.scene.name.clone(),
            set: entry.scene.set.clone(),
            first_frame: entry.start_frame,
            frames: entry.frames,
            timecode: project.timecode(entry.start_frame),
            size: None,
            lens_mm: None,
            problems: Vec::new(),
            notes: Vec::new(),
        };
        match stages.open(&entry) {
            Ok((stage, camera)) => {
                let report = query::report(&project, &entry, stage, &camera, 0);
                summary.size = report.subject.as_ref().map(|subject| subject.size);
                summary.lens_mm = Some(report.camera.focal_length_mm);
                summary.notes = report.notes;
                for problem in report.problems {
                    validation
                        .problems
                        .push(format!("{}: {problem}", entry.location()));
                    summary.problems.push(problem);
                }
            }
            Err(error) => {
                summary.problems.push(error.clone());
                validation.problems.push(error);
            }
        }
        validation.shots.push(summary);
    }
    for (name, stage) in &stages.built {
        for warning in &stage.warnings {
            validation
                .warnings
                .push(format!("set \"{name}\": {warning}"));
        }
    }
    validation.warnings.sort();
    validation.seconds = rate.frame_start_seconds(validation.frames);
    validation.ok = validation.problems.is_empty();
    validation
}

// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct PictureMade {
    output: String,
    width: u32,
    height: u32,
    /// `preview` or `reference`.
    renderer: &'static str,
    /// What the reference renderer did, when it made the picture.
    reference: Option<ReferenceUsed>,
    /// Views averaged for depth of field by the preview renderer; 1 when
    /// everything is sharp.
    lens_samples: u32,
    adapter: Adapter,
    seconds: f64,
}

#[derive(Serialize)]
pub struct ShotResult {
    #[serde(flatten)]
    report: ShotReport,
    /// The still that was rendered, when one was asked for.
    picture: Option<PictureMade>,
    warnings: Vec<String>,
}

impl Report for ShotResult {
    fn print_text(&self) {
        let report = &self.report;
        let camera = &report.camera;
        println!(
            "Shot {} (scene {}, set {}), frame {} of {}, {}",
            report.shot, report.scene, report.set, report.frame, report.frames, report.timecode
        );
        println!(
            "Camera at [{:.2}, {:.2}, {:.2}], tilt {:.1} deg, {} mm, {:.1} deg across",
            camera.position[0],
            camera.position[1],
            camera.position[2],
            camera.tilt_deg,
            camera.focal_length_mm,
            camera.horizontal_fov_deg
        );
        if let Some(subject) = &report.subject {
            println!(
                "{}: {} at {:.2} m{}",
                subject.id,
                subject.size,
                subject.distance_m,
                match subject.in_focus {
                    Some(true) => ", in focus",
                    Some(false) => ", OUT OF FOCUS",
                    None => "",
                }
            );
        }
        if let Some(focus) = &report.focus {
            println!(
                "Focus {:.2} m at f/{}: sharp from {:.2} m to {}",
                focus.distance_m,
                focus.f_stop,
                focus.near_m,
                focus
                    .far_m
                    .map_or("infinity".into(), |far| format!("{far:.2} m"))
            );
        }
        if let Some(exposure) = &report.exposure {
            let stops = exposure.stops_over.map_or(String::new(), |stops| {
                format!(", {stops:+.1} stops from metered")
            });
            let ratio = exposure
                .key_to_fill
                .map_or(String::new(), |ratio| format!(", key to fill {ratio:.1}:1"));
            println!(
                "Light on {}: {:.0} lux{stops}{ratio}",
                exposure.at, exposure.incident_lux
            );
        }
        for object in &report.objects {
            if object.in_picture > 0.0 {
                println!(
                    "  {:<16} {:>3.0}% in picture, {:>3.0}% of that hidden",
                    object.id,
                    object.in_picture * 100.0,
                    object.hidden * 100.0
                );
            }
        }
        for note in &report.notes {
            println!("Note: {note}");
        }
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
        for problem in &report.problems {
            println!("PROBLEM: {problem}");
        }
        if let Some(picture) = &self.picture {
            println!(
                "Wrote {} ({}x{}) in {:.2} s on {}.",
                picture.output,
                picture.width,
                picture.height,
                picture.seconds,
                picture.adapter.name
            );
        }
    }

    fn succeeded(&self) -> bool {
        self.report.problems.is_empty()
    }

    fn pictures(&self) -> Vec<PathBuf> {
        self.picture
            .iter()
            .map(|picture| PathBuf::from(&picture.output))
            .filter(|path| !reference::is_exr(path))
            .collect()
    }
}

pub fn shot(args: &ShotArgs) -> Result<ShotResult, String> {
    let project = load(&args.project)?;
    let entry = project.shot(&args.shot)?;
    if args.frame >= entry.frames {
        return Err(format!(
            "shot \"{}\" has {} frames, numbered from 0, so there is no frame {}",
            entry.shot.id, entry.frames, args.frame
        ));
    }
    let mut stages = Stages::new(&project, &args.project);
    let (stage, camera) = stages.open(&entry)?;
    stage.pose(entry.shot, f64::from(args.frame));
    let report = query::report(&project, &entry, stage, &camera, args.frame);
    let mut warnings = stage.warnings.clone();

    let picture = match &args.output {
        Some(output) => {
            let started = Instant::now();
            let mut studio = Studio::open()?;
            let encoding = studio.dress(&project, &args.project, Some(&args.look))?;
            let (width, height) = picture_size(&project, args.width, args.height);
            let gate = Gate::of(&project);
            let state = camera.at(&project, entry.shot, stage, f64::from(args.frame));
            let view = state.view(&gate);
            let exposure = query::exposure_settings(&project, entry.shot)
                .map_or(Exposure::Relative, Exposure::Physical);
            let settings = settings(&args.look, exposure, encoding, args.dof_samples);
            let traced = if reference::wanted(&args.reference, output)? {
                // Moments across the time the shutter is open, each with
                // the set and the camera as they are then.
                let moving = stage::moves_objects(entry.shot);
                let count = if args.motion_blur && (moving || camera.moves(entry.shot)) {
                    SHUTTER_STEPS
                } else {
                    1
                };
                let open = project.camera.shutter_angle / 360.0;
                let mut scenes = Vec::new();
                let mut steps = Vec::new();
                for step in 0..count {
                    let time = f64::from(args.frame)
                        + open * (f64::from(step as u32) + 0.5) / f64::from(count as u32)
                        - if count > 1 { 0.0 } else { open * 0.5 };
                    if moving || scenes.is_empty() {
                        stage.pose(entry.shot, time);
                        scenes.push(stage.scene.clone());
                    }
                    let state = camera.at(&project, entry.shot, stage, time);
                    steps.push((scenes.len() - 1, state.view(&gate)));
                }
                // The set and the camera one frame on, for motion vectors.
                let later = (args.reference.passes).then(|| {
                    let next = f64::from(args.frame) + 1.0;
                    stage.pose(entry.shot, next);
                    let view = camera.at(&project, entry.shot, stage, next).view(&gate);
                    (stage.scene.clone(), view)
                });
                stage.pose(entry.shot, f64::from(args.frame));
                Some(reference::render(
                    &studio.gpu,
                    &studio.renderer,
                    &scenes,
                    &steps,
                    later.as_ref().map(|(scene, view)| (scene, view)),
                    &args.reference,
                    &settings,
                    (width, height),
                    output,
                    &mut warnings,
                )?)
            } else {
                let moving = stage::moves_objects(entry.shot) || camera.moves(entry.shot);
                let frame = if args.motion_blur && moving {
                    let shutter = Shutter {
                        project: &project,
                        shot: entry.shot,
                        camera: &camera,
                        gate: &gate,
                        settings: &settings,
                        size: (width, height),
                        steps: SHUTTER_STEPS,
                        sharp: false,
                    };
                    shutter.expose(&mut studio, stage, args.frame)?
                } else {
                    let uploaded = studio.renderer.upload(&stage.scene);
                    studio
                        .renderer
                        .render_frame(&uploaded, &view, &settings, width, height)
                        .map_err(|error| error.to_string())?
                };
                let png = frame.to_png().map_err(|error| error.to_string())?;
                std::fs::write(output, png)
                    .map_err(|error| format!("could not write {}: {error}", output.display()))?;
                None
            };
            Some(PictureMade {
                output: output.display().to_string(),
                width,
                height,
                renderer: if traced.is_some() {
                    "reference"
                } else {
                    "preview"
                },
                lens_samples: if traced.is_some() {
                    1
                } else if view.lens.is_some() {
                    args.dof_samples
                } else {
                    1
                },
                reference: traced,
                adapter: studio.gpu.summary().into(),
                seconds: started.elapsed().as_secs_f64(),
            })
        }
        None => None,
    };
    Ok(ShotResult {
        report,
        picture,
        warnings,
    })
}

/// The light a picture's value stands for, by the sRGB curve.
fn linear_from_encoded(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn encoded_from_linear(light: f32) -> u8 {
    let value = if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// What it takes to make one frame of a shot with the preview renderer
/// as a camera would: over the time its shutter is open.
struct Shutter<'a> {
    project: &'a Project,
    shot: &'a Shot,
    camera: &'a ShotCamera,
    gate: &'a Gate,
    settings: &'a RenderSettings,
    size: (u32, u32),
    /// How many moments of the open shutter to render.
    steps: usize,
    /// Leave depth of field out.
    sharp: bool,
}

impl Shutter<'_> {
    /// Render the moments and average their light. The stage is left
    /// posed at the frame.
    ///
    /// The pictures are averaged after they have been developed for the
    /// screen, so something moving that is bright enough to clip smears
    /// a little darker than film would have it. The reference renderer
    /// averages the light itself.
    fn expose(&self, studio: &mut Studio, stage: &mut Stage, frame: u32) -> Result<Frame, String> {
        let open = self.project.camera.shutter_angle / 360.0;
        let objects_move = stage::moves_objects(self.shot);
        let mut uploaded = None;
        let mut light: Vec<f32> = Vec::new();
        let mut first = None;
        for step in 0..self.steps {
            let time = f64::from(frame)
                + open * (f64::from(step as u32) + 0.5) / f64::from(self.steps as u32);
            if objects_move || uploaded.is_none() {
                stage.pose(self.shot, time);
                uploaded = Some(studio.renderer.upload(&stage.scene));
            }
            let mut view = self
                .camera
                .at(self.project, self.shot, stage, time)
                .view(self.gate);
            if self.sharp {
                view.lens = None;
            }
            let picture = studio
                .renderer
                .render_frame(
                    uploaded.as_ref().expect("uploaded above"),
                    &view,
                    self.settings,
                    self.size.0,
                    self.size.1,
                )
                .map_err(|error| error.to_string())?;
            light.resize(picture.rgba.len(), 0.0);
            for (sum, value) in light.iter_mut().zip(&picture.rgba) {
                *sum += linear_from_encoded(*value);
            }
            first.get_or_insert(picture);
        }
        stage.pose(self.shot, f64::from(frame));
        let mut picture = first.expect("there is at least one step");
        let steps = self.steps as f32;
        for (index, (value, sum)) in picture.rgba.iter_mut().zip(&light).enumerate() {
            if index % 4 != 3 {
                *value = encoded_from_linear(sum / steps);
            }
        }
        Ok(picture)
    }
}

// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct AnimaticShot {
    id: String,
    first_frame: u64,
    frames: u32,
    timecode: String,
    /// Pictures actually rendered: 1 when nothing in the shot moves.
    rendered: u32,
    problems: Vec<String>,
}

#[derive(Serialize)]
pub struct Animatic {
    /// Folder holding the frames, named `frame_000000.png` onwards.
    folder: String,
    /// The film file, when one was asked for.
    video: Option<String>,
    width: u32,
    height: u32,
    frame_rate: String,
    frames: u64,
    seconds: f64,
    shots: Vec<AnimaticShot>,
    adapter: Adapter,
    /// How long it took to make.
    render_seconds: f64,
    warnings: Vec<String>,
}

impl Report for Animatic {
    fn print_text(&self) {
        for shot in &self.shots {
            println!(
                "{:<8} {}  {:>4} frames",
                shot.id, shot.timecode, shot.frames
            );
            for problem in &shot.problems {
                println!("         PROBLEM: {problem}");
            }
        }
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
        println!(
            "Wrote {} frames ({}x{}, {:.1} s at {} fps) to {} in {:.1} s.",
            self.frames,
            self.width,
            self.height,
            self.seconds,
            self.frame_rate,
            self.folder,
            self.render_seconds
        );
        if let Some(video) = &self.video {
            println!("Wrote {video}.");
        }
    }
}

/// Join the frames into a film with ffmpeg.
fn encode(folder: &Path, video: &Path, rate: &str, frames: u64) -> Result<(), String> {
    let result = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-framerate", rate, "-i"])
        .arg(folder.join("frame_%06d.png"))
        .args(["-frames:v", &frames.to_string(), "-pix_fmt", "yuv420p"])
        .arg(video)
        .output();
    match result {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(format!(
            "ffmpeg could not write {}: {}. The frames are in {}.",
            video.display(),
            String::from_utf8_lossy(&output.stderr).trim(),
            folder.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(format!(
            "--video needs ffmpeg, which was not found on this machine. The frames are in {}.",
            folder.display()
        )),
        Err(error) => Err(format!("could not run ffmpeg: {error}")),
    }
}

pub fn animatic(args: &AnimaticArgs) -> Result<Animatic, String> {
    let started = Instant::now();
    let project = load(&args.project)?;
    let shots = project.shots();
    if shots.is_empty() {
        return Err("the project has no shots, so there is nothing to cut together".into());
    }
    let (mut width, mut height) = picture_size(&project, None, Some(args.height));
    // Film files need even sizes.
    width += width % 2;
    height += height % 2;
    std::fs::create_dir_all(&args.output)
        .map_err(|error| format!("could not make {}: {error}", args.output.display()))?;

    let mut studio = Studio::open()?;
    let encoding = studio.dress(&project, &args.project, Some(&args.look))?;
    let gate = Gate::of(&project);
    let mut stages = Stages::new(&project, &args.project);
    let mut made = Vec::new();
    let mut warnings = Vec::new();

    for id in &args.shot {
        project.shot(id)?;
    }
    for entry in &shots {
        let shot = entry.shot;
        // Asked for some shots only: the frames of the rest are left as
        // they are in the folder.
        if !args.shot.is_empty() && !args.shot.contains(&shot.id) {
            continue;
        }
        if shot.is_stub() {
            // Not blocked yet: hold on its storyboard panel, or a blank
            // card, so that the cut still runs to length.
            let folder = folder_of(&args.project);
            let panel = shot.references.iter().find_map(|reference| {
                let bytes = std::fs::read(folder.join(&reference.file)).ok()?;
                Frame::decode(&bytes).ok()
            });
            let card = match &panel {
                Some(panel) => corrode_film::compare::fitted(
                    panel,
                    width,
                    height,
                    corrode_film::compare::Fit::Contain,
                ),
                None => Frame::filled(width, height, [40, 40, 44]),
            };
            for frame in 0..entry.frames {
                let number = entry.start_frame + u64::from(frame);
                let mut picture = card.clone();
                if !args.no_burn_in {
                    burnin::burn_in(
                        &mut picture,
                        &BurnIn {
                            top_left: format!("{} / SCENE {}", project.name, entry.scene.name),
                            top_right: entry.sequence.name.clone(),
                            bottom_left: format!("{}  NOT BLOCKED", shot.id),
                            bottom_right: format!("{}  F{number}", project.timecode(number)),
                        },
                    );
                }
                let file = args.output.join(format!("frame_{number:06}.png"));
                let png = picture.to_png().map_err(|error| error.to_string())?;
                std::fs::write(&file, png)
                    .map_err(|error| format!("could not write {}: {error}", file.display()))?;
            }
            let problem = if panel.is_some() {
                "not blocked yet; its reference stands in for it"
            } else {
                "not blocked yet; a blank card stands in for it"
            };
            warnings.push(format!("shot \"{}\": {problem}", shot.id));
            made.push(AnimaticShot {
                id: shot.id.clone(),
                first_frame: entry.start_frame,
                frames: entry.frames,
                timecode: project.timecode(entry.start_frame),
                rendered: 0,
                problems: vec![problem.to_owned()],
            });
            continue;
        }
        let (stage, camera) = stages.open(entry)?;
        let exposure =
            query::exposure_settings(&project, shot).map_or(Exposure::Relative, Exposure::Physical);
        let settings = settings(&args.look, exposure, encoding, args.dof_samples);
        let objects_move = stage::moves_objects(shot);
        let still = !objects_move && !camera.moves(shot);

        let mut uploaded = studio.renderer.upload(&stage.scene);
        let mut held: Option<Frame> = None;
        let mut rendered = 0;
        for frame in 0..entry.frames {
            let picture = match &held {
                Some(picture) if still => picture.clone(),
                _ => {
                    if objects_move {
                        stage.pose(shot, f64::from(frame));
                        uploaded = studio.renderer.upload(&stage.scene);
                    }
                    let state = camera.at(&project, shot, stage, f64::from(frame));
                    let mut view = state.view(&gate);
                    if args.dof_samples <= 1 {
                        view.lens = None;
                    }
                    rendered += 1;
                    let picture = if args.motion_blur {
                        let shutter = Shutter {
                            project: &project,
                            shot,
                            camera: &camera,
                            gate: &gate,
                            settings: &settings,
                            size: (width, height),
                            steps: ANIMATIC_SHUTTER_STEPS,
                            sharp: args.dof_samples <= 1,
                        };
                        shutter.expose(&mut studio, stage, frame)?
                    } else {
                        studio
                            .renderer
                            .render_frame(&uploaded, &view, &settings, width, height)
                            .map_err(|error| error.to_string())?
                    };
                    held.insert(picture).clone()
                }
            };
            let mut picture = picture;
            let number = entry.start_frame + u64::from(frame);
            if !args.no_burn_in {
                let stop = shot
                    .t_stop
                    .or(project.camera.t_stop)
                    .map_or(String::new(), |stop| format!(" T{stop}"));
                burnin::burn_in(
                    &mut picture,
                    &BurnIn {
                        top_left: format!("{} / SCENE {}", project.name, entry.scene.name),
                        top_right: entry.sequence.name.clone(),
                        bottom_left: format!("{}  {}MM{stop}", shot.id, camera.focal_length_mm),
                        bottom_right: format!("{}  F{number}", project.timecode(number)),
                    },
                );
            }
            let file = args.output.join(format!("frame_{number:06}.png"));
            let png = picture.to_png().map_err(|error| error.to_string())?;
            std::fs::write(&file, png)
                .map_err(|error| format!("could not write {}: {error}", file.display()))?;
        }
        made.push(AnimaticShot {
            id: shot.id.clone(),
            first_frame: entry.start_frame,
            frames: entry.frames,
            timecode: project.timecode(entry.start_frame),
            rendered,
            problems: camera.problems.clone(),
        });
        for problem in &camera.problems {
            warnings.push(format!("shot \"{}\": {problem}", shot.id));
        }
    }
    for (name, stage) in &stages.built {
        for warning in &stage.warnings {
            warnings.push(format!("set \"{name}\": {warning}"));
        }
    }

    let rate = project.frame_rate();
    let frames = shots
        .last()
        .map_or(0, |last| last.start_frame + u64::from(last.frames));
    if let Some(video) = &args.video {
        encode(&args.output, video, &rate.to_string(), frames)?;
    }
    Ok(Animatic {
        folder: args.output.display().to_string(),
        video: args.video.as_ref().map(|video| video.display().to_string()),
        width,
        height,
        frame_rate: rate.to_string(),
        frames,
        seconds: rate.frame_start_seconds(frames),
        shots: made,
        adapter: studio.gpu.summary().into(),
        render_seconds: started.elapsed().as_secs_f64(),
        warnings,
    })
}

// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct Written {
    output: String,
}

impl Report for Written {
    fn print_text(&self) {
        println!("Wrote {}.", self.output);
    }
}

/// Write the example project to a file, without replacing one that is
/// already there.
pub fn example(output: &Path, force: bool) -> Result<Written, String> {
    if output.exists() && !force {
        return Err(format!(
            "{} already exists; choose another name, or pass --force to replace it",
            output.display()
        ));
    }
    std::fs::write(output, corrode_film::project::EXAMPLE)
        .map_err(|error| format!("could not write {}: {error}", output.display()))?;
    Ok(Written {
        output: output.display().to_string(),
    })
}

/// The JSON Schema of the project format. It is JSON whether or not
/// `--json` was given.
#[derive(Serialize)]
#[serde(transparent)]
pub struct Schema(serde_json::Value);

impl Report for Schema {
    fn print_text(&self) {
        crate::print_json(&self.0);
    }
}

pub fn schema() -> Schema {
    Schema(Project::schema())
}
