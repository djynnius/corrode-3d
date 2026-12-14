//! Corrode 3D engine.
//!
//! This crate has no windowing dependency and holds no global state. The
//! viewer and the command-line tool are separate crates built on top of it.

pub mod gpu;
pub mod time;

pub use wgpu;

/// Version of the engine, taken from the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
