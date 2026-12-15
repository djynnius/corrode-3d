//! `corrode fixtures`: the film lamps known by name.

use corrode_film::fixtures::FIXTURES;
use corrode_film::project::LightType;
use serde::Serialize;

use crate::Report;

#[derive(Serialize)]
struct Entry {
    name: &'static str,
    description: &'static str,
    /// `spot` or `point`.
    kind: &'static str,
    lumens: f32,
    cone_deg: Option<f32>,
    kelvin: f32,
    watts: f32,
    /// Peak strength at full, in candela: lux at one metre.
    candela: f32,
}

#[derive(Serialize)]
pub struct Listing {
    fixtures: Vec<Entry>,
}

impl Report for Listing {
    fn print_text(&self) {
        for entry in &self.fixtures {
            let cone = entry
                .cone_deg
                .map_or("all round".to_owned(), |cone| format!("{cone:.0} deg"));
            println!(
                "{:<15} {:>7.0} lm {:>7.0} cd  {:>9}  {:>4.0} K  {}",
                entry.name, entry.lumens, entry.candela, cone, entry.kelvin, entry.description
            );
        }
        println!(
            "Typical figures for each class of lamp, not any maker's. Give \"dim\", \"cone_deg\", \
             \"kelvin\" or \"candela\" on a light to change them, or an \"ies\" file for a \
             particular lamp."
        );
    }
}

pub fn run() -> Listing {
    Listing {
        fixtures: FIXTURES
            .iter()
            .map(|fixture| {
                let solid_angle = match fixture.cone_deg {
                    Some(cone) => {
                        2.0 * std::f32::consts::PI * (1.0 - (cone * 0.5).to_radians().cos())
                    }
                    None => 4.0 * std::f32::consts::PI,
                };
                Entry {
                    name: fixture.id,
                    description: fixture.description,
                    kind: match fixture.kind {
                        LightType::Spot => "spot",
                        _ => "point",
                    },
                    lumens: fixture.lumens,
                    cone_deg: fixture.cone_deg,
                    kelvin: fixture.kelvin,
                    watts: fixture.watts,
                    candela: fixture.lumens / solid_angle,
                }
            })
            .collect(),
    }
}
