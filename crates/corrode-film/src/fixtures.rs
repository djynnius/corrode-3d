//! Film lamps known by name.
//!
//! These are classes of lamp with typical figures for the light that
//! leaves them, not any maker's measurements: lamps of the same class
//! differ by a third or more. For a particular lamp, give its `ies`
//! file, or its `candela` from the maker's sheet.

use crate::project::LightType;

/// A class of lamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fixture {
    /// Short name used in project files.
    pub id: &'static str,
    pub description: &'static str,
    pub kind: LightType,
    /// Light leaving the lamp, in lumens, at full.
    pub lumens: f32,
    /// Full width of the beam in degrees, for a spot.
    pub cone_deg: Option<f32>,
    /// Colour temperature.
    pub kelvin: f32,
    /// Electrical power drawn, in watts.
    pub watts: f32,
}

const fn spot(
    id: &'static str,
    description: &'static str,
    watts: f32,
    lumens: f32,
    cone_deg: f32,
    kelvin: f32,
) -> Fixture {
    Fixture {
        id,
        description,
        kind: LightType::Spot,
        lumens,
        cone_deg: Some(cone_deg),
        kelvin,
        watts,
    }
}

const fn bare(
    id: &'static str,
    description: &'static str,
    watts: f32,
    lumens: f32,
    kelvin: f32,
) -> Fixture {
    Fixture {
        id,
        description,
        kind: LightType::Point,
        lumens,
        cone_deg: None,
        kelvin,
        watts,
    }
}

/// Every built-in lamp. Fresnels are given at full flood; narrow
/// `cone_deg` to spot them, which makes the beam stronger.
pub const FIXTURES: &[Fixture] = &[
    spot(
        "fresnel-300",
        "Tungsten fresnel, 300 W, at flood",
        300.0,
        2000.0,
        50.0,
        3200.0,
    ),
    spot(
        "fresnel-650",
        "Tungsten fresnel, 650 W, at flood",
        650.0,
        4500.0,
        50.0,
        3200.0,
    ),
    spot(
        "fresnel-1k",
        "Tungsten fresnel, 1 kW, at flood",
        1000.0,
        7500.0,
        50.0,
        3200.0,
    ),
    spot(
        "fresnel-2k",
        "Tungsten fresnel, 2 kW, at flood",
        2000.0,
        15_000.0,
        50.0,
        3200.0,
    ),
    spot(
        "open-face-800",
        "Tungsten open face, 800 W (a redhead)",
        800.0,
        10_000.0,
        80.0,
        3200.0,
    ),
    spot(
        "open-face-2k",
        "Tungsten open face, 2 kW (a blonde)",
        2000.0,
        26_000.0,
        80.0,
        3200.0,
    ),
    spot(
        "hmi-575",
        "Daylight HMI fresnel, 575 W, at flood",
        575.0,
        14_000.0,
        50.0,
        5600.0,
    ),
    spot(
        "hmi-1200",
        "Daylight HMI fresnel, 1.2 kW, at flood",
        1200.0,
        32_000.0,
        50.0,
        5600.0,
    ),
    spot(
        "hmi-4k",
        "Daylight HMI fresnel, 4 kW, at flood",
        4000.0,
        110_000.0,
        50.0,
        5600.0,
    ),
    spot(
        "led-panel-1x1",
        "LED panel, one foot square",
        60.0,
        4300.0,
        110.0,
        5600.0,
    ),
    spot(
        "led-soft-2x1",
        "LED soft panel, two feet by one",
        450.0,
        34_000.0,
        115.0,
        5600.0,
    ),
    spot(
        "tube-bank-4ft",
        "Four 4-foot fluorescent or LED tubes in a bank",
        300.0,
        8000.0,
        120.0,
        5600.0,
    ),
    bare(
        "china-ball",
        "Paper lantern with a 150 W bulb",
        150.0,
        2000.0,
        2900.0,
    ),
    bare(
        "bulb-60",
        "Household bulb, 60 W tungsten or its LED equal",
        60.0,
        800.0,
        2700.0,
    ),
    bare(
        "bulb-100",
        "Household bulb, 100 W tungsten or its LED equal",
        100.0,
        1600.0,
        2700.0,
    ),
    bare("candle", "A candle flame", 0.0, 12.0, 1900.0),
];

/// Find a lamp by name.
pub fn find(id: &str) -> Result<&'static Fixture, String> {
    FIXTURES
        .iter()
        .find(|fixture| fixture.id == id)
        .ok_or_else(|| {
            let names: Vec<&str> = FIXTURES.iter().map(|fixture| fixture.id).collect();
            format!(
                "there is no fixture \"{id}\". Fixtures: {}.",
                names.join(", ")
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamps_are_listed_once_with_sound_figures() {
        for (index, fixture) in FIXTURES.iter().enumerate() {
            assert!(
                FIXTURES[..index].iter().all(|other| other.id != fixture.id),
                "{} is listed twice",
                fixture.id
            );
            assert!(fixture.lumens > 0.0 && (1500.0..=10_000.0).contains(&fixture.kelvin));
            assert_eq!(fixture.kind == LightType::Spot, fixture.cone_deg.is_some());
            // No lamp gives more light than the best there is for its power.
            if fixture.watts > 0.0 {
                assert!(fixture.lumens / fixture.watts < 120.0, "{}", fixture.id);
            }
        }
        assert_eq!(find("fresnel-1k").unwrap().kelvin, 3200.0);
        let problem = find("arc").unwrap_err();
        assert!(problem.contains("there is no fixture \"arc\". Fixtures: fresnel-300"));
    }
}
