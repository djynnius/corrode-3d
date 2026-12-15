//! `corrode`: the command-line front end for Corrode 3D.
//!
//! Every command can print JSON with `--json`, so that agents can read the
//! result without parsing prose. On failure the JSON is an object with a
//! single `error` field and the exit code is 1.

mod doctor;
mod filmbacks;
mod inspect;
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
}

#[derive(clap::Args)]
struct RenderArgs {
    /// A .gltf or .glb file.
    #[arg(required_unless_present = "demo")]
    input: Option<PathBuf>,

    /// Render the small built-in scene instead of a file.
    #[arg(long, conflicts_with = "input")]
    demo: bool,

    /// Where to write the picture, as a PNG file.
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

/// Read a frame rate written as a whole number, a fraction, or one of the
/// usual decimal shorthands for the NTSC rates.
fn frame_rate(text: &str) -> Result<FrameRate, String> {
    let error = || "expected a frame rate such as 24, 23.976 or 30000/1001".to_string();
    let rate = match text.trim() {
        "23.976" | "23.98" => Some(FrameRate::FPS_23_976),
        "29.97" => Some(FrameRate::FPS_29_97),
        "59.94" => Some(FrameRate::FPS_59_94),
        other => match other.split_once('/') {
            Some((frames, seconds)) => FrameRate::new(
                frames.trim().parse().map_err(|_| error())?,
                seconds.trim().parse().map_err(|_| error())?,
            ),
            None => match other.parse::<u32>() {
                Ok(frames) => FrameRate::new(frames, 1),
                Err(_) => {
                    let value = positive(other).map_err(|_| error())?;
                    FrameRate::new((value * 1000.0).round() as u32, 1000)
                }
            },
        },
    };
    rate.ok_or_else(error)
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
    }
}
