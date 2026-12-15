//! Corrode 3D from your own program.
//!
//! Four things do the work: a [`Scene`] holds what there is, a [`Camera`]
//! looks at it through a real lens, a [`Renderer`] makes pictures, and a
//! [`Film`] plays the shots of a Corrode project. The same four, with the
//! same methods, are there for JavaScript: see the package's `README`.
//!
//! ```no_run
//! use corrode_3d::{Camera, Material, Renderer, Scene, Settings};
//!
//! let mut scene = Scene::new();
//! let red = scene.add_material(Material {
//!     base_color: [0.8, 0.05, 0.05, 1.0],
//!     roughness: 0.3,
//!     ..Material::default()
//! });
//! scene.add_plane(10.0, 10.0, None);
//! let ball = scene.add_sphere(0.5, Some(red));
//! scene.set_position(ball, [0.0, 0.5, 0.0]);
//! let sun = scene.add_sun([1.0, 0.95, 0.9], 3.0);
//! scene.set_rotation(sun, [-50.0, 30.0, 0.0]);
//!
//! let camera = Camera::new([2.0, 1.5, 4.0], [0.0, 0.5, 0.0]).with_lens(50.0);
//! let mut renderer = Renderer::open()?;
//! let picture = renderer.render(&scene, &camera, &Settings::default(), 1280, 720)?;
//! std::fs::write("ball.png", picture.to_png().unwrap()).unwrap();
//! # Ok::<(), corrode_3d::Error>(())
//! ```
//!
//! Distances are in metres, Y is up, and things face along their own
//! negative Z axis, as in glTF. Colours are linear.
//!
//! For more than this offers, [`engine`] and [`film`] are the crates
//! beneath, and [`Scene::raw_mut`] gives the engine's own scene.

mod camera;
mod film_player;
#[cfg(target_arch = "wasm32")]
mod js;
mod renderer;
mod scene;

use std::fmt;

pub use camera::Camera;
pub use corrode_core as engine;
pub use corrode_core::camera::{ExposureSettings, Filmback};
pub use corrode_core::frame::Frame as Picture;
pub use corrode_core::grade::{Encoding, Lut};
pub use corrode_core::render::{Exposure, RenderSettings as Settings, ToneMapping};
pub use corrode_core::scene::{AlphaMode, Material};
pub use corrode_film as film;
pub use film_player::{Film, Shot};
pub use renderer::Renderer;
pub use scene::{Node, Scene};

/// Why something could not be done, in plain language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub(crate) String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub(crate) fn fail(error: impl fmt::Display) -> Error {
    Error(error.to_string())
}
