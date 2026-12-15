//! Film concepts on top of the Corrode 3D engine: projects, sets and shots,
//! the shot grammar that turns film language into exact cameras, and the
//! questions that can be asked of a shot without rendering it.

pub mod animate;
pub mod burnin;
pub mod compare;
pub mod continuity;
pub mod edit;
pub mod figure;
pub mod filmbacks;
pub mod fixtures;
pub mod matching;
pub mod notes;
pub mod panels;
pub mod plan;
pub mod project;
pub mod query;
pub mod rig;
pub mod shotlist;
pub mod solve;
pub mod stage;

pub use corrode_core::camera::{ExposureSettings, Filmback, Focus};
pub use corrode_core::time::FrameRate;
