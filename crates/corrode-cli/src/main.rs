//! `corrode`: the command-line front end for Corrode 3D.
//!
//! Every command can print JSON with `--json`, so that agents can read the
//! result without parsing prose. On failure the JSON is an object with a
//! single `error` field and the exit code is 1.

/// As the standard `println!`, for every module here, but whoever reads the
/// output may stop early, as `head` does, without that being a crash.
macro_rules! println {
    ($($words:tt)*) => {
        $crate::print_line(format_args!($($words)*))
    };
}

mod continuity;
mod docs;
mod doctor;
mod film;
mod filmbacks;
mod fixtures;
mod inspect;
mod matchcam;
mod mcp;
mod notes;
mod patch;
mod reference;
mod refs;
mod render;
mod sheets;
mod update;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use corrode_core::time::FrameRate;
use serde::Serialize;

#[derive(Parser)]
#[command(
    name = "corrode",
    version,
    about = "Previsualisation renderer, driven by agents."
)]
struct Cli {
    /// Print the result as JSON.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show the version and what this build targets.
    Info,
    /// Check that this machine can render, and list its graphics adapters.
    Doctor,
    /// Describe what a glTF or USD file holds, without rendering it.
    Inspect {
        /// A glTF (.gltf, .glb) or USD (.usd, .usda, .usdc, .usdz) file.
        input: PathBuf,
    },
    /// Render a still picture of a glTF or USD file.
    Render(Box<RenderArgs>),
    /// List the film and sensor formats that `render --filmback` knows.
    Filmbacks,
    /// List the film lamps a light's "fixture" can name.
    Fixtures,
    /// Check a project file, and list its shots as they would be filmed.
    Validate {
        /// A project file.
        project: PathBuf,
    },
    /// Describe one shot of a project without rendering it: where the
    /// camera is, what is in the picture, focus and light. With --output,
    /// also render it.
    Shot(Box<ShotArgs>),
    /// Render every shot of a project in order, as numbered frames with
    /// the shot, lens and timecode written on them.
    Animatic(Box<AnimaticArgs>),
    /// Write a small example project to start from.
    Example {
        /// Where to write the project file.
        #[arg(short, long)]
        output: PathBuf,
        /// Replace the file if it is already there.
        #[arg(long)]
        force: bool,
    },
    /// Print the JSON Schema of the project format.
    Schema,
    /// Attach a picture or film to work from to a shot, a scene or the
    /// whole project.
    Attach(AttachArgs),
    /// Turn a shot list into shots of a project: storyboard sheets, a
    /// table, or the cuts of a film.
    #[command(subcommand)]
    Shotlist(ShotlistCommand),
    /// Take still frames from a film file, with a contact sheet. Needs
    /// ffmpeg.
    Frames(FramesArgs),
    /// Render a shot and put it next to its reference: side by side, one
    /// over the other, and where they differ.
    Compare(Box<CompareArgs>),
    /// Work out where a camera stood from marks on a picture
    ///
    /// The marks say where a few places in the picture are in the world:
    /// floor corners, a door frame, the foot and top of something of known
    /// height. At least four points are needed, or three with the lens
    /// known; an edge marked anywhere along it counts as one point. They
    /// are JSON, in a file or given as they are:
    ///
    ///   {"image": "still.jpg", "lens_mm": 35,
    ///    "points": [{"name": "door foot", "image": [412, 880], "world": [1, 0, -5]},
    ///               {"image": [960, 300], "object": "MARA", "world": [0, 1.7, 0]}],
    ///    "lines": [{"image": [[0, 700], [1900, 640]],
    ///               "world": [{"world": [0, 0, -5]}, {"world": [4, 0, -5]}]}]}
    ///
    /// "image" positions are pixels from the picture's top left. "world"
    /// is in metres; with "object" it is measured from where that object
    /// stands on the set. Leave "lens_mm" out to have it found.
    #[command(name = "match", verbatim_doc_comment)]
    Match(MatchArgs),
    /// Say where the sun is for a place, date and time, and how strong
    /// daylight is then
    Sun(SunArgs),
    /// Check that the shots of each scene cut together
    ///
    /// Looks for cameras that cross the 180-degree line between the two
    /// people a scene is about, singles whose eyelines will not meet,
    /// things that cross the picture one way in one shot and the other
    /// way in the next, and things and people that are not where, or
    /// how, the shot before left them.
    Continuity(continuity::ContinuityArgs),
    /// Change a project by a JSON Patch and say which shots it touches
    ///
    /// A patch is a list of operations (RFC 6902):
    ///   [{"op": "replace", "path": "/camera/lens_mm", "value": 50},
    ///    {"op": "add", "path": "/sets/diner/lights/-", "value": {...}},
    ///    {"op": "remove", "path": "/sets/diner/objects/@cup"}]
    /// with "op" one of add, remove, replace, move, copy or test. A step
    /// into a list is a number, - for the end, or @ and an id. All of the
    /// patch is applied or none of it, and a project that would not be
    /// sound is not written.
    #[command(verbatim_doc_comment)]
    Patch(patch::PatchArgs),
    /// Replace corrode and corrode-view with the latest release. Also
    /// `corrode --update`. Needs curl and tar
    #[command(long_flag = "update")]
    Update(update::UpdateArgs),
    /// Write the source of the documentation site, for mdbook to build
    #[command(hide = true)]
    DocsSite(docs::DocsArgs),
    /// List the notes given on a project's shots in the viewer, add one,
    /// or mark them as dealt with
    Notes(notes::NotesArgs),
    /// Draw a set from above, with its lights and its shots' cameras
    Plan(PlanArgs),
    /// Make a page for each shot: a still, its lens, stop, focus, camera
    /// height, tilt and distance to subject, and a plan of the set
    Sheet(SheetArgs),
    /// Serve these commands as tools over the Model Context Protocol, on
    /// standard input and output.
    Mcp,
}

#[derive(clap::Args)]
struct AttachArgs {
    /// A project file.
    project: PathBuf,

    /// A PNG or JPEG picture, or a film file.
    file: PathBuf,

    /// Attach to this shot. Without --shot or --scene, to the project.
    #[arg(long, conflicts_with = "scene")]
    shot: Option<String>,

    /// Attach to the scene of this name.
    #[arg(long)]
    scene: Option<String>,

    /// What the reference is for.
    #[arg(long, default_value = "")]
    notes: String,

    /// For a film file: the moment that matters, in seconds from its start.
    #[arg(long, value_name = "SECONDS", value_parser = not_negative)]
    time: Option<f64>,
}

#[derive(Subcommand)]
enum ShotlistCommand {
    /// Split storyboard sheets or photographed shot lists into panels,
    /// and make one shot for each, with the panel as its reference.
    Images(ShotlistImagesArgs),
    /// Read shots from a CSV or JSON table with headings such as shot,
    /// size, angle, lens, move, description and duration.
    Data(ShotlistDataArgs),
    /// Make one shot for each cut of a film, as long as the cut, with a
    /// frame of it as its reference. Needs ffmpeg.
    Video(ShotlistVideoArgs),
}

/// Where new shots go.
#[derive(clap::Args)]
struct SceneArgs {
    /// The scene to add the shots to, made if it is not there. Defaults
    /// to the project's last scene.
    #[arg(long)]
    scene: Option<String>,

    /// The set a new scene is filmed on. Needed only when the project
    /// has more than one.
    #[arg(long)]
    set: Option<String>,
}

#[derive(clap::Args)]
struct ShotlistImagesArgs {
    /// PNG or JPEG pictures of the sheets, in order.
    #[arg(required = true)]
    sheets: Vec<PathBuf>,

    /// The project to add the shots to, made if it is not there. Without
    /// it the sheets are only split into panels.
    #[arg(long)]
    project: Option<PathBuf>,

    #[command(flatten)]
    scene: SceneArgs,

    /// Folder for the panels. Defaults to `references` beside the project.
    #[arg(short, long, required_unless_present = "project")]
    output: Option<PathBuf>,

    /// Rows of panels on each sheet, when they cannot be found: the sheet
    /// is divided evenly.
    #[arg(long, requires = "columns", value_parser = clap::value_parser!(u32).range(1..=50))]
    rows: Option<u32>,

    /// Columns of panels on each sheet.
    #[arg(long, requires = "rows", value_parser = clap::value_parser!(u32).range(1..=50))]
    columns: Option<u32>,
}

#[derive(clap::Args)]
struct ShotlistDataArgs {
    /// A .csv or .json shot list.
    file: PathBuf,

    /// The project to add the shots to, made if it is not there.
    #[arg(long)]
    project: PathBuf,

    #[command(flatten)]
    scene: SceneArgs,
}

#[derive(clap::Args)]
struct ShotlistVideoArgs {
    /// A film file.
    video: PathBuf,

    /// The project to add the shots to, made if it is not there.
    #[arg(long)]
    project: PathBuf,

    #[command(flatten)]
    scene: SceneArgs,

    #[command(flatten)]
    cuts: CutArgs,
}

/// How cuts are told from movement within a shot.
#[derive(clap::Args)]
struct CutArgs {
    /// How much the picture must change from one frame to the next to
    /// count as a cut, from 0 to 1. Lower finds more cuts.
    #[arg(long, default_value_t = 0.3, value_parser = fraction)]
    threshold: f64,

    /// Cuts closer together than this are taken as one.
    #[arg(long, value_name = "SECONDS", default_value_t = 0.5, value_parser = not_negative)]
    min_seconds: f64,
}

#[derive(clap::Args)]
struct FramesArgs {
    /// A film file.
    video: PathBuf,

    /// Folder to write the frames into, as frame_0001.png onwards, with
    /// contact_sheet.png.
    #[arg(short, long)]
    output: PathBuf,

    /// Take a frame this often. Without --every or --cuts, twelve frames
    /// are taken, spread evenly.
    #[arg(long, value_name = "SECONDS", value_parser = positive, conflicts_with = "at_cuts")]
    every: Option<f64>,

    /// Take one frame from the middle of each shot between cuts.
    #[arg(long = "cuts")]
    at_cuts: bool,

    #[command(flatten)]
    cuts: CutArgs,

    /// Frames across the contact sheet.
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..=20))]
    columns: u32,
}

#[derive(Clone, Copy, ValueEnum)]
enum SideArg {
    /// From above, with the far end of the set at the top.
    Top,
    /// From the front, as an elevation.
    Front,
    /// From the right-hand side, as an elevation.
    Side,
}

#[derive(clap::Args)]
struct SunArgs {
    /// Degrees north of the equator; south is negative
    #[arg(long, allow_negative_numbers = true)]
    latitude: f64,
    /// Degrees east of Greenwich; west is negative
    #[arg(long, allow_negative_numbers = true)]
    longitude: f64,
    /// The day, as 2026-06-21
    #[arg(long)]
    date: String,
    /// Clock time there, as 17:30
    #[arg(long)]
    time: String,
    /// Hours the clock there is ahead of UTC
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    utc_offset: f64,
}

#[derive(clap::Args)]
struct PlanArgs {
    /// A project file
    project: PathBuf,
    /// Draw this shot's camera; may be given more than once. With none,
    /// every shot on the set is drawn
    #[arg(long)]
    shot: Vec<String>,
    /// The set to draw, when the project has more than one and no shot
    /// is named
    #[arg(long)]
    set: Option<String>,
    /// Where to look from
    #[arg(long, value_enum, default_value_t = SideArg::Top)]
    view: SideArg,
    /// The drawing: an SVG, or a PNG picture
    #[arg(short, long)]
    output: PathBuf,
    /// Width of the drawing in pixels
    #[arg(long, default_value_t = 1200, value_parser = clap::value_parser!(u32).range(64..=8192))]
    width: u32,
}

#[derive(clap::Args)]
struct SheetArgs {
    /// A project file
    project: PathBuf,
    /// Make a sheet for this shot; may be given more than once. With
    /// none, every shot gets one
    #[arg(long)]
    shot: Vec<String>,
    /// Folder for the sheets, one PNG a shot, named by the shot
    #[arg(short, long)]
    output: PathBuf,
    /// Width of each sheet in pixels
    #[arg(long, default_value_t = 1800, value_parser = clap::value_parser!(u32).range(600..=8192))]
    width: u32,
}

#[derive(clap::Args)]
struct MatchArgs {
    /// The project the camera is for
    project: PathBuf,
    /// The marks: a JSON file, or the JSON itself
    marks: String,
    /// The shot the picture is of: its set gives the marks' objects, and
    /// its first reference is the picture if the marks name none
    #[arg(long)]
    shot: Option<String>,
    /// Write the camera found into the shot
    #[arg(long, requires = "shot")]
    apply: bool,
    /// Write the picture with the marks drawn on it, to check by eye
    #[arg(short, long)]
    output: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
enum FitArg {
    /// All of the reference, with bars where the shapes differ.
    Contain,
    /// The reference fills the picture and loses its edges.
    Cover,
    /// The reference is squeezed to the picture's shape.
    Stretch,
}

#[derive(clap::Args)]
struct CompareArgs {
    /// A project file.
    project: PathBuf,

    /// The shot's id.
    shot: String,

    /// Folder to write render.png, reference.png, side_by_side.png,
    /// overlay.png and difference.png into.
    #[arg(short, long)]
    output: PathBuf,

    /// Which reference to compare with: its place among the shot's
    /// references, counting from 0, or the path of any picture or film.
    #[arg(long = "with", value_name = "REFERENCE")]
    with: Option<String>,

    /// How a reference of another shape is fitted to the picture.
    #[arg(long, value_enum, default_value_t = FitArg::Contain)]
    fit: FitArg,

    /// How strongly the reference shows in overlay.png, from 0 to 1.
    #[arg(long, default_value_t = 0.5, value_parser = fraction)]
    opacity: f64,

    /// Which frame of the shot, counting from 0.
    #[arg(long, default_value_t = 0)]
    frame: u32,

    /// Width of the picture in pixels.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    width: Option<u32>,

    /// Height of the picture in pixels.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    height: Option<u32>,

    #[command(flatten)]
    look: LookArgs,

    #[command(flatten)]
    reference: ReferenceArgs,
}

/// Which renderer makes the picture.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum RendererArg {
    /// Quick, with direct light and one shadow-casting sun.
    Preview,
    /// Path traced: light bouncing between surfaces, shadows from every
    /// light, glowing surfaces that light the scene. Slower.
    Reference,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ExrBitsArg {
    #[value(name = "16")]
    Half,
    #[value(name = "32")]
    Float,
}

/// Choices for the reference renderer.
#[derive(clap::Args)]
struct ReferenceArgs {
    /// Which renderer makes the picture.
    #[arg(long, value_enum, default_value_t = RendererArg::Preview, help_heading = "Reference renderer")]
    renderer: RendererArg,

    /// Paths of light to follow through each pixel. More gives less noise
    /// and takes longer.
    #[arg(long, default_value_t = 256, value_parser = clap::value_parser!(u32).range(1..=1_000_000), help_heading = "Reference renderer")]
    samples: u32,

    /// Times light may bounce between surfaces. 0 gives only light
    /// straight from the lights.
    #[arg(long, default_value_t = 8, value_parser = clap::value_parser!(u32).range(0..=64), help_heading = "Reference renderer")]
    bounces: u32,

    /// The same seed gives the same picture; another gives other noise.
    #[arg(long, default_value_t = 0, help_heading = "Reference renderer")]
    seed: u32,

    /// Stop adding samples after this long and keep what there is.
    #[arg(long, value_name = "SECONDS", value_parser = positive, help_heading = "Reference renderer")]
    max_seconds: Option<f64>,

    /// With an .exr output, also store depth, normals, base colour and
    /// object and material numbers; and for a shot, how far each pixel
    /// moves by the next frame.
    #[arg(long, help_heading = "Reference renderer")]
    passes: bool,

    /// With an .exr output, also store the picture each light makes on
    /// its own, and one for the surroundings and glowing surfaces. Each
    /// takes as long as the picture itself.
    #[arg(long, help_heading = "Reference renderer")]
    light_passes: bool,

    /// Bits for each colour value in an .exr output.
    #[arg(long, value_enum, default_value_t = ExrBitsArg::Half, help_heading = "Reference renderer")]
    exr_bits: ExrBitsArg,
}

/// Choices about how a picture looks.
#[derive(clap::Args)]
struct LookArgs {
    /// Brightness adjustment in stops. Each stop doubles the light.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    exposure: f32,

    /// How scene light is turned into a picture.
    #[arg(long, value_enum, default_value_t = ToneMappingArg::Aces)]
    tone_mapping: ToneMappingArg,

    /// The display the picture is meant for.
    #[arg(long, value_enum, default_value_t = DisplayArg::Srgb)]
    display: DisplayArg,

    /// Do not cast shadows.
    #[arg(long)]
    no_shadows: bool,

    /// What the picture is written as: for the display, or a camera's
    /// log recording with no tone curve. Defaults to the project's
    /// "look", or display.
    #[arg(long, value_enum)]
    encoding: Option<EncodingArg>,

    /// A .cube file with a 3D table to put the picture through after its
    /// encoding: a show LUT. Defaults to the project's "look".
    #[arg(long, value_name = "FILE")]
    lut: Option<PathBuf>,
}

#[derive(clap::Args)]
struct ShotArgs {
    /// A project file.
    project: PathBuf,

    /// The shot's id.
    shot: String,

    /// Which frame of the shot, counting from 0.
    #[arg(long, default_value_t = 0)]
    frame: u32,

    /// Render the frame to this file: a PNG, or with the reference
    /// renderer an EXR holding scene light.
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Width of the picture in pixels. Defaults to the project's, or to
    /// what keeps its shape when only --height is given.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    width: Option<u32>,

    /// Height of the picture in pixels.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    height: Option<u32>,

    /// How many points across the lens to render from for depth of field.
    #[arg(long, default_value_t = 64, value_parser = clap::value_parser!(u32).range(1..=4096))]
    dof_samples: u32,

    /// Blur what moves while the shutter is open, by the project's
    /// shutter angle.
    #[arg(long)]
    motion_blur: bool,

    #[command(flatten)]
    look: LookArgs,

    #[command(flatten)]
    reference: ReferenceArgs,
}

#[derive(clap::Args)]
struct AnimaticArgs {
    /// A project file.
    project: PathBuf,

    /// Folder to write the frames into, as frame_000000.png onwards.
    #[arg(short, long)]
    output: PathBuf,

    /// Also join the frames into a film file, such as animatic.mp4. Needs
    /// ffmpeg.
    #[arg(long)]
    video: Option<PathBuf>,

    /// Height of the pictures in pixels. The width keeps the project's
    /// shape.
    #[arg(long, default_value_t = 540, value_parser = clap::value_parser!(u32).range(16..))]
    height: u32,

    /// Points across the lens to render from for depth of field. The
    /// default of 1 leaves everything sharp, which is much faster.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=4096))]
    dof_samples: u32,

    /// Render the frames of this shot only, leaving the others in the
    /// folder as they are. May be given more than once. For after a
    /// change that `corrode patch` says did not move shots in time.
    #[arg(long)]
    shot: Vec<String>,

    /// Blur what moves while the shutter is open, by the project's
    /// shutter angle. Each frame of a moving shot is then rendered eight
    /// times over.
    #[arg(long)]
    motion_blur: bool,

    /// Leave the shot, lens and timecode off the pictures.
    #[arg(long)]
    no_burn_in: bool,

    #[command(flatten)]
    look: LookArgs,
}

#[derive(clap::Args)]
struct RenderArgs {
    /// A glTF (.gltf, .glb) or USD (.usd, .usda, .usdc, .usdz) file.
    #[arg(required_unless_present = "demo")]
    input: Option<PathBuf>,

    /// Render the small built-in scene instead of a file.
    #[arg(long, conflicts_with = "input")]
    demo: bool,

    /// Where to write the picture: a PNG file, or with the reference
    /// renderer an EXR file holding scene light.
    #[arg(short, long)]
    output: PathBuf,

    /// Width of the picture in pixels.
    #[arg(long, default_value_t = 1920, value_parser = clap::value_parser!(u32).range(1..))]
    width: u32,

    /// Height of the picture in pixels.
    #[arg(long, default_value_t = 1080, value_parser = clap::value_parser!(u32).range(1..))]
    height: u32,

    /// Camera to look through: its name, or its position in the list that
    /// `inspect` prints, counting from 0. Defaults to the first camera in
    /// the file, or a view of the whole scene if it has none.
    #[arg(long)]
    camera: Option<String>,

    /// Brightness adjustment in stops. Each stop doubles the light. With
    /// --iso this is exposure compensation on top of the camera settings.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    exposure: f32,

    /// How scene light is turned into a picture.
    #[arg(long, value_enum, default_value_t = ToneMappingArg::Aces)]
    tone_mapping: ToneMappingArg,

    /// The display the picture is meant for.
    #[arg(long, value_enum, default_value_t = DisplayArg::Srgb)]
    display: DisplayArg,

    /// Do not cast shadows.
    #[arg(long)]
    no_shadows: bool,

    /// What the picture is written as: for the display, or a camera's
    /// log recording with no tone curve.
    #[arg(long, value_enum, default_value_t = EncodingArg::Display)]
    encoding: EncodingArg,

    /// A .cube file with a 3D table to put the picture through after its
    /// encoding: a show LUT.
    #[arg(long, value_name = "FILE")]
    lut: Option<PathBuf>,

    /// Light the scene by a panorama of its surroundings: a Radiance
    /// .hdr file twice as wide as high, its middle facing along -Z.
    #[arg(long, value_name = "FILE")]
    hdri: Option<PathBuf>,

    /// Degrees to turn the panorama about the upright.
    #[arg(
        long,
        default_value_t = 0.0,
        allow_negative_numbers = true,
        requires = "hdri"
    )]
    hdri_turn: f32,

    /// What the panorama's light is multiplied by.
    #[arg(long, default_value_t = 1.0, requires = "hdri")]
    hdri_strength: f32,

    /// The camera's film or sensor format: a name from `corrode filmbacks`,
    /// or a size in millimetres such as 27.99x19.22.
    #[arg(long, default_value = corrode_film::filmbacks::DEFAULT, help_heading = "Camera")]
    filmback: String,

    /// Focal length of the lens in millimetres. Replaces the field of view
    /// of the scene's camera.
    #[arg(long, value_name = "MM", value_parser = positive, help_heading = "Camera")]
    focal_length: Option<f64>,

    /// Distance in metres from the lens to what is in focus. Together with
    /// a stop, this turns on depth of field.
    #[arg(long, value_name = "METRES", value_parser = positive, conflicts_with = "focus_on", help_heading = "Camera")]
    focus_distance: Option<f64>,

    /// Focus on the object with this name.
    #[arg(long, value_name = "NAME", help_heading = "Camera")]
    focus_on: Option<String>,

    /// The lens's f-stop, which sets depth of field. Defaults to --t-stop.
    #[arg(long, value_parser = positive, help_heading = "Camera")]
    f_stop: Option<f64>,

    /// The lens's T-stop, which sets exposure. Defaults to --f-stop.
    #[arg(long, value_parser = positive, help_heading = "Camera")]
    t_stop: Option<f64>,

    /// Sensor sensitivity. Giving this exposes the picture as a real camera
    /// would, from the stop, shutter and ISO, with lights in lux and candela.
    #[arg(long, value_parser = positive, help_heading = "Camera")]
    iso: Option<f64>,

    /// Shutter angle in degrees.
    #[arg(long, value_name = "DEGREES", default_value_t = 180.0, value_parser = shutter_angle, help_heading = "Camera")]
    shutter_angle: f64,

    /// Frames per second, such as 24, 23.976 or 30000/1001.
    #[arg(long, default_value = "24", value_parser = frame_rate, help_heading = "Camera")]
    fps: FrameRate,

    /// How many points across the lens to render from for depth of field.
    /// More gives smoother blur and takes longer.
    #[arg(long, default_value_t = 64, value_parser = clap::value_parser!(u32).range(1..=4096), help_heading = "Camera")]
    dof_samples: u32,

    #[command(flatten)]
    reference: ReferenceArgs,
}

fn not_negative(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(value) if value >= 0.0 && value.is_finite() => Ok(value),
        _ => Err("expected a number that is 0 or more".into()),
    }
}

fn fraction(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(value) if (0.0..=1.0).contains(&value) => Ok(value),
        _ => Err("expected a number from 0 to 1".into()),
    }
}

fn positive(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(value) if value > 0.0 && value.is_finite() => Ok(value),
        _ => Err("expected a number greater than 0".into()),
    }
}

fn shutter_angle(text: &str) -> Result<f64, String> {
    match positive(text) {
        Ok(value) if value <= 360.0 => Ok(value),
        _ => Err("expected an angle greater than 0 and at most 360 degrees".into()),
    }
}

fn frame_rate(text: &str) -> Result<FrameRate, String> {
    text.parse()
}

#[derive(Clone, Copy, ValueEnum)]
enum ToneMappingArg {
    /// The ACES 1.3 film look, as used across film and television.
    Aces,
    /// Colours stay true to their materials; highlights roll off to white.
    Neutral,
    /// No curve; anything brighter than white is clipped.
    None,
}

#[derive(Clone, Copy, ValueEnum)]
enum EncodingArg {
    /// Tone mapped and encoded for the display.
    Display,
    /// ACEScct, on the ACEScg primaries.
    Acescct,
    /// ARRI LogC3 at EI 800, on ARRI Wide Gamut 3.
    Logc3,
    /// ARRI LogC4, on ARRI Wide Gamut 4.
    Logc4,
    /// Sony S-Log3, on S-Gamut3.Cine.
    Slog3,
    /// RED Log3G10, on REDWideGamutRGB.
    Log3g10,
}

impl EncodingArg {
    fn encoding(self) -> corrode_core::grade::Encoding {
        use corrode_core::grade::Encoding;
        match self {
            Self::Display => Encoding::Display,
            Self::Acescct => Encoding::AcesCct,
            Self::Logc3 => Encoding::LogC3,
            Self::Logc4 => Encoding::LogC4,
            Self::Slog3 => Encoding::SLog3,
            Self::Log3g10 => Encoding::Log3G10,
        }
    }
}

/// Read a show LUT from a `.cube` file.
fn read_lut(path: &std::path::Path) -> Result<corrode_core::grade::Lut, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("could not read the LUT {}: {error}", path.display()))?;
    corrode_core::grade::Lut::parse(&text)
        .map_err(|problem| format!("the LUT {}: {problem}", path.display()))
}

#[derive(Clone, Copy, ValueEnum)]
enum DisplayArg {
    /// A computer monitor (sRGB).
    Srgb,
    /// An HD video monitor (Rec.709 with a 2.4 gamma).
    Rec709,
}

#[derive(Serialize)]
struct Info {
    version: &'static str,
    os: &'static str,
    arch: &'static str,
}

#[derive(Serialize)]
struct Failure {
    error: String,
}

/// What a command produced: something to print, in either form.
trait Report: Serialize {
    fn print_text(&self);

    /// Whether the command did what was asked.
    fn succeeded(&self) -> bool {
        true
    }

    /// Pictures the command made that are worth looking at.
    fn pictures(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// A report of any kind.
trait Done {
    fn value(&self) -> serde_json::Value;
    fn print_text(&self);
    fn succeeded(&self) -> bool;
    fn pictures(&self) -> Vec<PathBuf>;
}

impl<T: Report> Done for T {
    fn value(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("results always serialise")
    }

    fn print_text(&self) {
        Report::print_text(self);
    }

    fn succeeded(&self) -> bool {
        Report::succeeded(self)
    }

    fn pictures(&self) -> Vec<PathBuf> {
        Report::pictures(self)
    }
}

impl Report for Info {
    fn print_text(&self) {
        println!("corrode {} ({} {})", self.version, self.os, self.arch);
    }
}

/// Print a line. A reader that has gone away is not a failure, and the exit
/// code still says how the command went; anything else, such as a full disk
/// behind the output, is.
fn print_line(line: std::fmt::Arguments) {
    use std::io::{ErrorKind, Write};
    match writeln!(std::io::stdout(), "{line}") {
        Err(error) if error.kind() != ErrorKind::BrokenPipe => {
            eprintln!("corrode: could not print the result: {error}");
            std::process::exit(1);
        }
        _ => {}
    }
}

fn print_json(value: &impl Serialize) {
    let text = serde_json::to_string_pretty(value).expect("results always serialise");
    println!("{text}");
}

fn done(result: Result<impl Report + 'static, String>) -> Result<Box<dyn Done>, String> {
    result.map(|report| Box::new(report) as Box<dyn Done>)
}

/// Carry out a command. `mcp` is not one of these: it is the server that
/// runs the others.
fn run(command: Command) -> Result<Box<dyn Done>, String> {
    match command {
        Command::Info => done(Ok(Info {
            version: corrode_core::VERSION,
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        })),
        Command::Doctor => done(Ok(doctor::run())),
        Command::Inspect { input } => done(inspect::run(&input)),
        Command::Render(args) => done(render::run(&args)),
        Command::Filmbacks => done(Ok(filmbacks::run())),
        Command::Fixtures => done(Ok(fixtures::run())),
        Command::Validate { project } => done(Ok(film::validate(&project))),
        Command::Shot(args) => done(film::shot(&args)),
        Command::Animatic(args) => done(film::animatic(&args)),
        Command::Example { output, force } => done(film::example(&output, force)),
        Command::Schema => done(Ok(film::schema())),
        Command::Attach(args) => done(refs::attach(&args)),
        Command::Shotlist(ShotlistCommand::Images(args)) => done(refs::shotlist_images(&args)),
        Command::Shotlist(ShotlistCommand::Data(args)) => done(refs::shotlist_data(&args)),
        Command::Shotlist(ShotlistCommand::Video(args)) => done(refs::shotlist_video(&args)),
        Command::Frames(args) => done(refs::frames(&args)),
        Command::Compare(args) => done(refs::compare(*args)),
        Command::Match(args) => done(matchcam::run(&args)),
        Command::Sun(args) => done(sheets::sun(&args)),
        Command::Patch(args) => done(patch::run(&args)),
        Command::Update(args) => done(update::run(&args)),
        Command::DocsSite(args) => done(docs::run(&args)),
        Command::Notes(args) => done(notes::run(&args)),
        Command::Continuity(args) => done(continuity::run(&args)),
        Command::Plan(args) => done(sheets::plan(&args)),
        Command::Sheet(args) => done(sheets::sheets(&args)),
        Command::Mcp => Err("the tool server cannot be started from within itself".into()),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if matches!(cli.command, Command::Mcp) {
        return mcp::serve();
    }
    match run(cli.command) {
        Ok(report) => {
            if cli.json {
                print_json(&report.value());
            } else {
                report.print_text();
            }
            if report.succeeded() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            if cli.json {
                print_json(&Failure { error });
            } else {
                eprintln!("corrode: {error}");
            }
            ExitCode::FAILURE
        }
    }
}
