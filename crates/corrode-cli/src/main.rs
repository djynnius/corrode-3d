//! `corrode`: the command-line front end for Corrode 3D.
//!
//! Every command can print JSON with `--json`, so that agents can read the
//! result without parsing prose. On failure the JSON is an object with a
//! single `error` field and the exit code is 1.

mod doctor;
mod film;
mod filmbacks;
mod inspect;
mod reference;
mod render;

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
    /// Describe what a glTF file holds, without rendering it.
    Inspect {
        /// A .gltf or .glb file.
        input: PathBuf,
    },
    /// Render a still picture of a glTF file.
    Render(Box<RenderArgs>),
    /// List the film and sensor formats that `render --filmback` knows.
    Filmbacks,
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
    /// object and material numbers.
    #[arg(long, help_heading = "Reference renderer")]
    passes: bool,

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

    /// With the reference renderer, blur what moves while the shutter is
    /// open.
    #[arg(long, help_heading = "Reference renderer")]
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

    /// Leave the shot, lens and timecode off the pictures.
    #[arg(long)]
    no_burn_in: bool,

    #[command(flatten)]
    look: LookArgs,
}

#[derive(clap::Args)]
struct RenderArgs {
    /// A .gltf or .glb file.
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
}

impl Report for Info {
    fn print_text(&self) {
        println!("corrode {} ({} {})", self.version, self.os, self.arch);
    }
}

fn print_json(value: &impl Serialize) {
    let text = serde_json::to_string_pretty(value).expect("results always serialise");
    println!("{text}");
}

fn finish(json: bool, result: Result<impl Report, String>) -> ExitCode {
    match result {
        Ok(report) => {
            if json {
                print_json(&report);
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
            if json {
                print_json(&Failure { error });
            } else {
                eprintln!("corrode: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;
    match cli.command {
        Command::Info => finish(
            json,
            Ok(Info {
                version: corrode_core::VERSION,
                os: std::env::consts::OS,
                arch: std::env::consts::ARCH,
            }),
        ),
        Command::Doctor => finish(json, Ok(doctor::run())),
        Command::Inspect { input } => finish(json, inspect::run(&input)),
        Command::Render(args) => finish(json, render::run(&args)),
        Command::Filmbacks => finish(json, Ok(filmbacks::run())),
        Command::Validate { project } => finish(json, Ok(film::validate(&project))),
        Command::Shot(args) => finish(json, film::shot(&args)),
        Command::Animatic(args) => finish(json, film::animatic(&args)),
        Command::Example { output, force } => finish(json, film::example(&output, force)),
        Command::Schema => finish(json, Ok(film::schema())),
    }
}
