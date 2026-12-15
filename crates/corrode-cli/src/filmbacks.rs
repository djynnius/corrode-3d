//! `corrode filmbacks`: the film and sensor formats known by name.

use corrode_film::filmbacks::{DEFAULT, FILMBACKS};
use serde::Serialize;

use crate::Report;

#[derive(Serialize)]
struct Entry {
    name: &'static str,
    description: &'static str,
    width_mm: f64,
    height_mm: f64,
    /// Whether this is the format used when none is asked for.
    default: bool,
}

#[derive(Serialize)]
pub struct Listing {
    filmbacks: Vec<Entry>,
}

impl Report for Listing {
    fn print_text(&self) {
        for entry in &self.filmbacks {
            println!(
                "{:<18} {:>6.2} x {:<6.2} mm  {}{}",
                entry.name,
                entry.width_mm,
                entry.height_mm,
                entry.description,
                if entry.default { " (default)" } else { "" }
            );
        }
        println!("Any other size can be given in millimetres, such as 27.99x19.22.");
    }
}

pub fn run() -> Listing {
    Listing {
        filmbacks: FILMBACKS
            .iter()
            .map(|entry| Entry {
                name: entry.id,
                description: entry.description,
                width_mm: entry.filmback.width_mm,
                height_mm: entry.filmback.height_mm,
                default: entry.id == DEFAULT,
            })
            .collect(),
    }
}
