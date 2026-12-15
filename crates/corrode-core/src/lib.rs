//! Corrode 3D engine.
//!
//! This crate has no windowing dependency and holds no global state. The
//! viewer and the command-line tool are separate crates built on top of it.
//!
//! Conventions: distances are in metres, the coordinate system is
//! right-handed with Y up, and cameras and lights look along their own
//! negative Z axis. These match glTF.

pub mod bvh;
pub mod camera;
pub mod color;
pub mod exr;
pub mod frame;
pub mod gltf_import;
pub mod gpu;
pub mod grade;
pub mod ies;
pub mod import;
pub mod motion;
pub mod render;
pub mod scene;
pub mod shapes;
pub mod sky;
pub mod sun;
pub mod time;
pub mod trace;
pub mod usd;

pub use glam;
pub use wgpu;

/// Version of the engine, taken from the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
