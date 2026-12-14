//! `corrode`: the command-line front end for Corrode 3D.
//!
//! Every command can print JSON with `--json`, so that agents can read the
//! result without parsing prose.

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use corrode_core::gpu::{self, AdapterSummary};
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
}

#[derive(Serialize)]
struct Info {
    version: &'static str,
    os: &'static str,
    arch: &'static str,
}

#[derive(Serialize)]
struct Adapter {
    name: String,
    backend: String,
    device_type: String,
    driver: String,
    driver_info: String,
}

impl From<AdapterSummary> for Adapter {
    fn from(summary: AdapterSummary) -> Self {
        Self {
            name: summary.name,
            backend: summary.backend,
            device_type: summary.device_type,
            driver: summary.driver,
            driver_info: summary.driver_info,
        }
    }
}

#[derive(Serialize)]
struct Doctor {
    /// True when a device could be opened for headless rendering.
    can_render: bool,
    /// The adapter headless rendering would use.
    selected: Option<Adapter>,
    /// Every adapter found on this machine.
    adapters: Vec<Adapter>,
    /// Why no device could be opened, when `can_render` is false.
    error: Option<String>,
}

fn info() -> Info {
    Info {
        version: corrode_core::VERSION,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    }
}

fn doctor() -> Doctor {
    let instance = gpu::instance(None);
    let adapters = pollster::block_on(gpu::adapters(&instance))
        .into_iter()
        .map(Adapter::from)
        .collect();
    match pollster::block_on(gpu::Gpu::new(&instance, None)) {
        Ok(device) => Doctor {
            can_render: true,
            selected: Some(device.summary().into()),
            adapters,
            error: None,
        },
        Err(error) => Doctor {
            can_render: false,
            selected: None,
            adapters,
            error: Some(error.to_string()),
        },
    }
}

fn print_json(value: &impl Serialize) {
    let text = serde_json::to_string_pretty(value).expect("results always serialise");
    println!("{text}");
}

fn describe(adapter: &Adapter) -> String {
    format!(
        "{} ({}, {})",
        adapter.name, adapter.backend, adapter.device_type
    )
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Info => {
            let info = info();
            if cli.json {
                print_json(&info);
            } else {
                println!("corrode {} ({} {})", info.version, info.os, info.arch);
            }
            ExitCode::SUCCESS
        }
        Command::Doctor => {
            let report = doctor();
            if cli.json {
                print_json(&report);
            } else {
                match (&report.selected, &report.error) {
                    (Some(adapter), _) => println!("Can render with {}.", describe(adapter)),
                    (None, Some(error)) => println!("Cannot render: {error}."),
                    (None, None) => println!("Cannot render."),
                }
                if report.adapters.is_empty() {
                    println!("No graphics adapters were found.");
                } else {
                    println!("Adapters found:");
                    for adapter in &report.adapters {
                        println!("  {}", describe(adapter));
                    }
                }
            }
            if report.can_render {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
