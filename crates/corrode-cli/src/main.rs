//! `corrode`: the command-line front end for Corrode 3D.
//!
//! Every command can print JSON with `--json`, so that agents can read the
//! result without parsing prose. On failure the JSON is an object with a
//! single `error` field and the exit code is 1.

mod doctor;
mod inspect;
mod render;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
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
    Render(RenderArgs),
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

    /// Brightness adjustment in stops. Each stop doubles the light.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    exposure: f32,

    /// How bright light is fitted into the picture.
    #[arg(long, value_enum, default_value_t = ToneMappingArg::Neutral)]
    tone_mapping: ToneMappingArg,

    /// Do not cast shadows.
    #[arg(long)]
    no_shadows: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum ToneMappingArg {
    /// Colours stay true to their materials; highlights roll off to white.
    Neutral,
    /// No curve; anything brighter than white is clipped.
    None,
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
    }
}
